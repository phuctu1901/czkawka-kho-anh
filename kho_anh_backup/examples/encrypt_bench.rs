//! Measures the single-pass encrypt + BLAKE3 + MD5 throughput on this machine.
//!
//! `cargo run --release -p kho_anh_backup --example encrypt_bench -- [size in MiB, default 1024]`
#![expect(clippy::print_stdout, reason = "benchmark report")]
#![expect(clippy::unwrap_used, reason = "benchmark tool, failures should abort")]

use std::{
    io::{self, Read},
    sync::atomic::AtomicBool,
    time::Instant,
};

use kho_anh_backup::{BackupKey, decrypt_stream, encrypt_stream};

/// Endless pseudo-random plaintext without holding it in memory.
struct Noise {
    remaining: u64,
    state: u64,
}

impl Read for Noise {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let len = buf.len().min(self.remaining as usize);
        for chunk in buf.get_mut(..len).unwrap_or_default().chunks_mut(8) {
            self.state ^= self.state << 13;
            self.state ^= self.state >> 7;
            self.state ^= self.state << 17;
            for (byte, value) in chunk.iter_mut().zip(self.state.to_le_bytes()) {
                *byte = value;
            }
        }
        self.remaining -= len as u64;
        Ok(len)
    }
}

/// The decrypt pass runs on at most this much, because its ciphertext is held in memory.
const DECRYPT_MIB: u64 = 256;

fn main() {
    let mib: u64 = std::env::args().nth(1).map_or(1024, |arg| arg.parse().unwrap());
    let size = mib << 20;
    let key = BackupKey::generate();
    let stop = AtomicBool::new(false);

    // The generator alone, to subtract its cost.
    let started = Instant::now();
    io::copy(
        &mut Noise {
            remaining: size,
            state: 1,
        },
        &mut io::sink(),
    )
    .unwrap();
    let generator = started.elapsed();

    let started = Instant::now();
    let outcome = encrypt_stream(
        &key,
        Noise {
            remaining: size,
            state: 1,
        },
        io::sink(),
        &stop,
    )
    .unwrap();
    let encrypt = started.elapsed().saturating_sub(generator);
    println!(
        "plaintext {mib} MiB, ciphertext overhead {} bytes",
        outcome.cipher_size - outcome.plain_size
    );
    println!(
        "encrypt + BLAKE3 + MD5: {:.0} MB/s ({:.2} s)",
        size as f64 / 1e6 / encrypt.as_secs_f64(),
        encrypt.as_secs_f64()
    );

    let decrypt_size = mib.min(DECRYPT_MIB) << 20;
    let mut ciphertext = Vec::new();
    let encrypted = encrypt_stream(
        &key,
        Noise {
            remaining: decrypt_size,
            state: 2,
        },
        &mut ciphertext,
        &stop,
    )
    .unwrap();
    let started = Instant::now();
    let decrypted = decrypt_stream(&key, ciphertext.as_slice(), io::sink(), &stop).unwrap();
    let decrypt = started.elapsed();
    assert_eq!(decrypted.plain_blake3, encrypted.plain_blake3);
    println!(
        "decrypt + BLAKE3:       {:.0} MB/s ({:.2} s for {} MiB)",
        decrypt_size as f64 / 1e6 / decrypt.as_secs_f64(),
        decrypt.as_secs_f64(),
        decrypt_size >> 20
    );
}
