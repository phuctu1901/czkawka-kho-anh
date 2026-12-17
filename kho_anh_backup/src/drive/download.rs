//! Ranged downloads that continue where a part file ends.

use std::{
    io::{Read, Write},
    sync::atomic::{AtomicBool, Ordering},
};

use super::client::DriveClient;
use crate::error::{BackupError, Result};

const PIECE_BYTES: usize = 64 * 1024;

impl DriveClient {
    /// Appends bytes `offset..total` of a file's content to `output`. Interrupted transfers are
    /// retried from the last byte written, so `output` never receives a byte twice.
    /// `on_bytes` is called with the size of every piece written.
    pub fn download<W: Write>(
        &self,
        file_id: &str,
        offset: u64,
        total: u64,
        output: &mut W,
        on_bytes: &mut dyn FnMut(u64),
        stop: &AtomicBool,
    ) -> Result<()> {
        let url = format!("{}/files/{file_id}", self.endpoints.api_base);
        let mut position = offset;
        let mut failures = 0;
        while position < total {
            let range = format!("bytes={position}-");
            let response = self.execute(stop, &[], |agent, bearer| {
                agent
                    .get(&url)
                    .query("alt", "media")
                    .header("Authorization", bearer)
                    .header("Range", &range)
                    .call()
            })?;
            let status = response.status().as_u16();
            if status != 206 && !(status == 200 && position == 0) {
                return Err(BackupError::Protocol(format!(
                    "download from offset {position} answered HTTP {status}"
                )));
            }
            let before = position;
            let outcome = self.copy_body(
                response.into_body().into_reader(),
                total,
                &mut position,
                output,
                on_bytes,
                stop,
            );
            match outcome {
                Ok(()) if position >= total => return Ok(()),
                Err(error @ (BackupError::Stopped | BackupError::Io { .. })) => return Err(error),
                Ok(()) | Err(_) => {
                    if position > before {
                        failures = 0;
                    }
                    let error = BackupError::Network(format!("download ended at byte {position} of {total}"));
                    self.back_off(failures, None, error, stop)?;
                    failures += 1;
                }
            }
        }
        Ok(())
    }

    /// Copies a response body to `output`, advancing `position`. A read error is `Network`
    /// (retryable by the caller), a write error is `Io`.
    fn copy_body<W: Write>(
        &self,
        mut body: impl Read,
        total: u64,
        position: &mut u64,
        output: &mut W,
        on_bytes: &mut dyn FnMut(u64),
        stop: &AtomicBool,
    ) -> Result<()> {
        let mut buffer = vec![0_u8; PIECE_BYTES];
        while *position < total {
            if stop.load(Ordering::Relaxed) {
                return Err(BackupError::Stopped);
            }
            let wanted = self
                .throttle
                .piece_size(PIECE_BYTES)
                .min((total - *position).min(PIECE_BYTES as u64) as usize);
            let piece = buffer.get_mut(..wanted).unwrap_or_default();
            let read = match body.read(piece) {
                Ok(0) => return Ok(()),
                Ok(read) => read,
                Err(_) if stop.load(Ordering::Relaxed) => return Err(BackupError::Stopped),
                Err(error) => return Err(BackupError::Network(error.to_string())),
            };
            output
                .write_all(piece.get(..read).unwrap_or_default())
                .map_err(BackupError::io("write downloaded data"))?;
            *position += read as u64;
            on_bytes(read as u64);
            if !self.throttle.consume(read as u64, stop) {
                return Err(BackupError::Stopped);
            }
        }
        Ok(())
    }

    /// Downloads a small file (manifest) into memory.
    pub fn download_bytes(&self, file_id: &str, size: u64, stop: &AtomicBool) -> Result<Vec<u8>> {
        let mut bytes = Vec::with_capacity(size.min(256 << 20) as usize);
        self.download(file_id, 0, size, &mut bytes, &mut |_| {}, stop)?;
        Ok(bytes)
    }
}
