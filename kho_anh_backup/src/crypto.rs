//! Streaming age v1 encryption and decryption with the hashes the backup needs, in one pass.

use std::{
    io::{self, BufReader, BufWriter, Read, Write},
    iter,
    sync::atomic::{AtomicBool, Ordering},
};

use md5::{Digest, Md5};

use crate::{
    error::{BackupError, Result},
    keys::BackupKey,
};

const COPY_BUFFER_BYTES: usize = 1 << 20;
const OUTPUT_BUFFER_BYTES: usize = 1 << 18;

/// What one encryption pass learned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EncryptOutcome {
    pub plain_size: u64,
    pub plain_blake3: blake3::Hash,
    pub cipher_size: u64,
    /// Lowercase hex, the form Drive reports as `md5Checksum`.
    pub cipher_md5: String,
}

/// What one decryption pass learned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecryptOutcome {
    pub plain_size: u64,
    pub plain_blake3: blake3::Hash,
}

/// Counts and MD5-hashes everything written through it.
struct Md5Writer<W> {
    inner: W,
    md5: Md5,
    written: u64,
}

impl<W: Write> Write for Md5Writer<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let written = self.inner.write(buf)?;
        self.md5.update(buf.get(..written).unwrap_or(buf));
        self.written += written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut text, byte| {
            // Writing to a String cannot fail.
            let _ = write!(text, "{byte:02x}");
            text
        })
}

fn stopped_or(stop: &AtomicBool, error: BackupError) -> BackupError {
    if stop.load(Ordering::Relaxed) {
        BackupError::Stopped
    } else {
        error
    }
}

/// Copies `input` to `output`, feeding BLAKE3 with the copied bytes. Returns their count.
fn copy_hashing(
    input: &mut dyn Read,
    output: &mut dyn Write,
    hasher: &mut blake3::Hasher,
    stop: &AtomicBool,
) -> io::Result<u64> {
    let mut buffer = vec![0_u8; COPY_BUFFER_BYTES];
    let mut total = 0_u64;
    loop {
        if stop.load(Ordering::Relaxed) {
            return Err(io::Error::other("stopped"));
        }
        let read = match input.read(&mut buffer) {
            Ok(0) => return Ok(total),
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        let chunk = buffer.get(..read).unwrap_or(&buffer);
        hasher.update(chunk);
        output.write_all(chunk)?;
        total += read as u64;
    }
}

/// Encrypts `input` to the key's recipient in the standard age v1 binary format, streaming.
///
/// The output decrypts with `age -d -i <file holding the recovery code>`.
pub fn encrypt_stream<R: Read, W: Write>(
    key: &BackupKey,
    mut input: R,
    output: W,
    stop: &AtomicBool,
) -> Result<EncryptOutcome> {
    let encrypt_error = |error: io::Error| BackupError::Encrypt(error.to_string());
    let encryptor = age::Encryptor::with_recipients(iter::once(key.recipient() as &dyn age::Recipient))
        .map_err(|error| BackupError::Encrypt(error.to_string()))?;
    let sink = Md5Writer {
        inner: BufWriter::with_capacity(OUTPUT_BUFFER_BYTES, output),
        md5: Md5::new(),
        written: 0,
    };
    let mut writer = encryptor.wrap_output(sink).map_err(encrypt_error)?;
    let mut hasher = blake3::Hasher::new();
    let plain_size = copy_hashing(&mut input, &mut writer, &mut hasher, stop)
        .map_err(|error| stopped_or(stop, encrypt_error(error)))?;
    let mut sink = writer.finish().map_err(encrypt_error)?;
    sink.flush().map_err(encrypt_error)?;
    Ok(EncryptOutcome {
        plain_size,
        plain_blake3: hasher.finalize(),
        cipher_size: sink.written,
        cipher_md5: hex(&sink.md5.finalize()),
    })
}

/// Decrypts an age v1 stream produced for this key. Truncated or tampered input is an error.
pub fn decrypt_stream<R: Read, W: Write>(
    key: &BackupKey,
    input: R,
    output: W,
    stop: &AtomicBool,
) -> Result<DecryptOutcome> {
    let decrypt_error = |error: io::Error| BackupError::Decrypt(error.to_string());
    let decryptor = age::Decryptor::new_buffered(BufReader::with_capacity(OUTPUT_BUFFER_BYTES, input))
        .map_err(|error| BackupError::Decrypt(error.to_string()))?;
    let mut reader = decryptor
        .decrypt(iter::once(key.identity() as &dyn age::Identity))
        .map_err(|error| BackupError::Decrypt(error.to_string()))?;
    let mut output = BufWriter::with_capacity(OUTPUT_BUFFER_BYTES, output);
    let mut hasher = blake3::Hasher::new();
    let plain_size = copy_hashing(&mut reader, &mut output, &mut hasher, stop)
        .map_err(|error| stopped_or(stop, decrypt_error(error)))?;
    output.flush().map_err(decrypt_error)?;
    Ok(DecryptOutcome {
        plain_size,
        plain_blake3: hasher.finalize(),
    })
}

/// Encrypts a small in-memory document (manifest).
pub fn encrypt_bytes(key: &BackupKey, plaintext: &[u8]) -> Result<(Vec<u8>, EncryptOutcome)> {
    let mut ciphertext = Vec::with_capacity(plaintext.len() + 512);
    let outcome = encrypt_stream(key, plaintext, &mut ciphertext, &AtomicBool::new(false))?;
    Ok((ciphertext, outcome))
}

/// Decrypts a small in-memory document (manifest).
pub fn decrypt_bytes(key: &BackupKey, ciphertext: &[u8]) -> Result<Vec<u8>> {
    let mut plaintext = Vec::with_capacity(ciphertext.len());
    decrypt_stream(key, ciphertext, &mut plaintext, &AtomicBool::new(false))?;
    Ok(plaintext)
}

#[cfg(test)]
mod tests {
    use super::*;

    const AGE_CHUNK: usize = 64 * 1024;

    fn pattern(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i.wrapping_mul(31) ^ (i >> 8)) as u8).collect()
    }

    fn round_trip(len: usize) {
        let key = BackupKey::generate();
        let plain = pattern(len);
        let (cipher, outcome) = encrypt_bytes(&key, &plain).unwrap();
        assert_eq!(outcome.plain_size, len as u64);
        assert_eq!(outcome.plain_blake3, blake3::hash(&plain));
        assert_eq!(outcome.cipher_size, cipher.len() as u64);
        assert_eq!(outcome.cipher_md5, hex(&Md5::digest(&cipher)));
        assert!(cipher.starts_with(b"age-encryption.org/v1\n-> X25519 "));

        let mut decrypted = Vec::new();
        let decrypted_outcome =
            decrypt_stream(&key, cipher.as_slice(), &mut decrypted, &AtomicBool::new(false)).unwrap();
        assert_eq!(decrypted, plain, "length {len}");
        assert_eq!(decrypted_outcome.plain_size, len as u64);
        assert_eq!(decrypted_outcome.plain_blake3, outcome.plain_blake3);
    }

    #[test]
    fn round_trip_empty_file() {
        round_trip(0);
    }

    #[test]
    fn round_trip_around_age_chunk_boundaries() {
        for len in [
            1,
            AGE_CHUNK - 1,
            AGE_CHUNK,
            AGE_CHUNK + 1,
            2 * AGE_CHUNK,
            3 * AGE_CHUNK + 17,
        ] {
            round_trip(len);
        }
    }

    #[test]
    fn round_trip_larger_than_the_copy_buffer() {
        round_trip(COPY_BUFFER_BYTES * 2 + 12345);
    }

    #[test]
    fn ciphertext_is_randomized_and_hides_plaintext() {
        let key = BackupKey::generate();
        let plain = vec![b'A'; 4096];
        let (first, _) = encrypt_bytes(&key, &plain).unwrap();
        let (second, _) = encrypt_bytes(&key, &plain).unwrap();
        assert_ne!(first, second);
        assert!(!first.windows(16).any(|window| window == [b'A'; 16]));
    }

    #[test]
    fn wrong_key_truncation_and_tampering_fail() {
        let key = BackupKey::generate();
        let plain = pattern(AGE_CHUNK + 100);
        let (cipher, _) = encrypt_bytes(&key, &plain).unwrap();

        assert!(matches!(
            decrypt_bytes(&BackupKey::generate(), &cipher),
            Err(BackupError::Decrypt(_))
        ));

        let truncated = &cipher[..cipher.len() - 50];
        assert!(matches!(decrypt_bytes(&key, truncated), Err(BackupError::Decrypt(_))));
        let whole_chunk_only = &cipher[..cipher.len() - 116];
        assert!(
            decrypt_bytes(&key, whole_chunk_only).is_err(),
            "dropping the final chunk must be detected"
        );

        let mut tampered = cipher.clone();
        let index = tampered.len() - 10;
        tampered[index] ^= 1;
        assert!(matches!(decrypt_bytes(&key, &tampered), Err(BackupError::Decrypt(_))));
    }

    #[test]
    fn stop_flag_aborts() {
        let key = BackupKey::generate();
        let stop = AtomicBool::new(true);
        let result = encrypt_stream(&key, pattern(10).as_slice(), Vec::new(), &stop);
        assert!(matches!(result, Err(BackupError::Stopped)));
    }

    #[test]
    fn hex_is_lowercase_and_padded() {
        assert_eq!(hex(&[0x00, 0x0f, 0xa0, 0xff]), "000fa0ff");
    }
}
