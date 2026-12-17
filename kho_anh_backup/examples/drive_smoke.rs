//! End-to-end check against the real Google Drive, to run once an OAuth client exists
//! (see `docs/GOOGLE_SETUP.md`).
//!
//! ```sh
//! KHO_ANH_GOOGLE_CLIENT_ID=... KHO_ANH_GOOGLE_CLIENT_SECRET=... \
//!   cargo run --release -p kho_anh_backup --example drive_smoke
//! ```
//!
//! Signs in through the browser, then in a throwaway folder "Kho Anh Backup Smoke Test":
//! 1. uploads a 5 MB random file, checks Drive's MD5, downloads it with a Range request and
//!    compares the bytes;
//! 2. uploads a second file in 1 MiB chunks throttled to 1 MB/s, cuts it off halfway, and resumes
//!    it from the session URI with a new client, checking that Drive kept the confirmed chunks
//!    and that only the missing bytes are sent;
//! 3. runs the backup engine on both files twice (second run must upload nothing) and restores
//!    them with only the recovery code, comparing BLAKE3.
//!
//! The refresh token and the backup key stay in memory; nothing touches the Keychain or the app's
//! data. Tokens and keys are never printed. Set `KHO_ANH_SMOKE_KEEP=1` to keep the Drive folder
//! for inspection (for example to decrypt an object by hand with the `age` CLI).
#![expect(clippy::print_stdout, reason = "interactive smoke test")]
#![expect(clippy::unwrap_used, reason = "smoke test, failures should abort")]

use std::{
    fs,
    io::Cursor,
    path::Path,
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant, UNIX_EPOCH},
};

use kho_anh_backup::{
    Authenticator, BackupEngine, BackupError, BackupKey, BackupOptions, DriveClient, Endpoints, MemorySecretStore,
    OAuthClient, RestoreEngine, RestoreOptions, RestoreSelection, SourceFile, UploadEvent, UploadRequest, UploadStatus,
};
use md5::{Digest, Md5};

const FOLDER: &str = "Kho Anh Backup Smoke Test";
const FILE_BYTES: usize = 5 * 1024 * 1024;
/// Small chunks for the interrupted upload, so two of them are confirmed before the cut.
const CHUNK_BYTES: u64 = 1024 * 1024;

fn random_bytes(len: usize) -> Vec<u8> {
    let mut bytes = vec![0_u8; len];
    rand::fill(bytes.as_mut_slice());
    bytes
}

fn md5_hex(data: &[u8]) -> String {
    Md5::digest(data)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<_>>()
        .concat()
}

fn sign_in(auth: &Authenticator) {
    let pending = auth.begin_sign_in().unwrap();
    println!(
        "Opening the browser for Google sign-in. If it does not open, visit:\n{}",
        pending.authorization_url()
    );
    // `open` hands the URL to the default browser; nothing is typed or clicked for the user.
    let _ = Command::new("open").arg(pending.authorization_url()).status();
    pending
        .complete(Duration::from_secs(300), &AtomicBool::new(false))
        .unwrap();
}

fn plain_upload_and_download(drive: &DriveClient, parent: &str, stop: &AtomicBool) {
    let data = random_bytes(FILE_BYTES);
    let request = UploadRequest {
        name: "smoke-plain.bin",
        parent,
        total: data.len() as u64,
        properties: &[],
    };
    let started = Instant::now();
    let file = drive.upload_bytes(&request, &data, &md5_hex(&data), stop).unwrap();
    println!(
        "1. uploaded 5 MB in {:.1} s, Drive MD5 matches",
        started.elapsed().as_secs_f64()
    );
    let downloaded = drive.download_bytes(&file.id, data.len() as u64, stop).unwrap();
    assert_eq!(downloaded, data, "downloaded bytes differ");
    let mut tail = Vec::new();
    drive
        .download(&file.id, 4_000_000, data.len() as u64, &mut tail, &mut |_| {}, stop)
        .unwrap();
    assert_eq!(tail, data.get(4_000_000..).unwrap(), "ranged download differs");
    println!("   downloaded and compared, including a Range request from byte 4000000");
}

fn interrupted_upload(drive: &DriveClient, fresh_client: &DriveClient, parent: &str) {
    let data = random_bytes(FILE_BYTES);
    let total = data.len() as u64;
    let request = UploadRequest {
        name: "smoke-resumed.bin",
        parent,
        total,
        properties: &[],
    };
    let never = AtomicBool::new(false);
    let session = drive.start_upload(&request, &never).unwrap();
    drive.throttle().set_limit(Some(1_000_000));
    let stop = AtomicBool::new(false);
    let mut sent = 0_u64;
    let started = Instant::now();
    let interrupted = drive.resume_upload(
        &session,
        &mut Cursor::new(&data),
        total,
        &mut |event| {
            if let UploadEvent::Sent(bytes) = event {
                sent += bytes;
                if sent >= total / 2 {
                    stop.store(true, Ordering::Relaxed);
                }
            }
        },
        &stop,
    );
    assert!(
        matches!(interrupted, Err(BackupError::Stopped)),
        "expected the upload to be cut off"
    );
    let elapsed = started.elapsed().as_secs_f64();
    println!(
        "2. throttled to 1 MB/s and cut off after {sent} bytes in {elapsed:.1} s ({:.2} MB/s)",
        sent as f64 / 1e6 / elapsed
    );
    drive.throttle().set_limit(None);

    let UploadStatus::Incomplete { next_offset } = fresh_client.upload_status(&session, total, &never).unwrap() else {
        panic!("Drive reports the interrupted upload as complete");
    };
    println!("   a new client asked the session URI: Drive holds {next_offset} bytes");
    assert!(next_offset >= 2 * CHUNK_BYTES, "Drive lost chunks it had confirmed");
    let mut resent = 0_u64;
    let file = fresh_client
        .resume_upload(
            &session,
            &mut Cursor::new(&data),
            total,
            &mut |event| {
                if let UploadEvent::Sent(bytes) = event {
                    resent += bytes;
                }
            },
            &never,
        )
        .unwrap();
    assert_eq!(
        file.md5_checksum.as_deref(),
        Some(md5_hex(&data).as_str()),
        "MD5 differs after resume"
    );
    assert_eq!(
        resent,
        total - next_offset,
        "the resume sent more than the missing bytes"
    );
    println!("   resumed: sent only the remaining {resent} bytes, Drive MD5 matches");
}

fn source_file(path: &Path, relative: &str) -> SourceFile {
    let metadata = fs::metadata(path).unwrap();
    SourceFile {
        absolute_path: path.to_owned(),
        relative_path: relative.to_owned(),
        size: metadata.len(),
        mtime_ns: metadata
            .modified()
            .unwrap()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos() as i64,
    }
}

fn backup_and_restore(drive: &Arc<DriveClient>, work: &Path, stop: &AtomicBool) {
    let library = work.join("library");
    fs::create_dir_all(library.join("2024")).unwrap();
    fs::write(library.join("2024/photo.bin"), random_bytes(FILE_BYTES)).unwrap();
    fs::write(library.join("note.txt"), "xin chào").unwrap();
    let files = [
        source_file(&library.join("2024/photo.bin"), "2024/photo.bin"),
        source_file(&library.join("note.txt"), "note.txt"),
    ];

    let key = BackupKey::generate();
    let mut options = BackupOptions::new(work.join("cache"));
    FOLDER.clone_into(&mut options.folder_name);
    let engine = BackupEngine::new(key.clone(), Arc::clone(drive), &work.join("state.sqlite"), options).unwrap();
    let first = engine.run(&files, &|_| {}, stop).unwrap();
    assert_eq!((first.uploaded, first.failed), (2, 0), "first backup run");
    let second = engine.run(&files, &|_| {}, stop).unwrap();
    assert_eq!(
        (second.uploaded, second.skipped),
        (0, 2),
        "second backup run must upload nothing"
    );
    println!("3. backup engine: 2 files uploaded, second run skipped both");

    // Restore knows only the recovery code, as on a new Mac.
    let restored_key = BackupKey::from_recovery_code(&key.recovery_code()).unwrap();
    let restore_options = RestoreOptions {
        folder_name: FOLDER.to_owned(),
        workers: 2,
    };
    let restorer = RestoreEngine::new(restored_key, Arc::clone(drive), restore_options);
    let manifest = restorer.fetch_manifest(stop).unwrap();
    let target = work.join("restored");
    let summary = restorer
        .restore(&manifest, &RestoreSelection::All, &target, &|_| {}, stop)
        .unwrap();
    assert_eq!(
        (summary.restored, summary.failed.len(), summary.conflicts.len()),
        (2, 0, 0),
        "restore"
    );
    for file in &files {
        let original = blake3::hash(&fs::read(&file.absolute_path).unwrap());
        let restored = blake3::hash(&fs::read(target.join(&file.relative_path)).unwrap());
        assert_eq!(original, restored, "{} differs after restore", file.relative_path);
    }
    println!("   restored from the manifest with the recovery code only, BLAKE3 matches");
}

fn main() {
    let client = OAuthClient {
        client_id: std::env::var("KHO_ANH_GOOGLE_CLIENT_ID").expect("set KHO_ANH_GOOGLE_CLIENT_ID"),
        client_secret: std::env::var("KHO_ANH_GOOGLE_CLIENT_SECRET").expect("set KHO_ANH_GOOGLE_CLIENT_SECRET"),
    };
    let secrets = Arc::new(MemorySecretStore::new());
    let auth = Arc::new(Authenticator::new(client.clone(), Endpoints::google(), secrets.clone()));
    sign_in(&auth);
    let drive = Arc::new(DriveClient::new(Arc::clone(&auth)));
    let stop = AtomicBool::new(false);

    let account = drive.about(&stop).unwrap();
    println!(
        "Signed in as {} (used {:?} of {:?} bytes)",
        account.email, account.used_bytes, account.limit_bytes
    );

    let work = std::env::temp_dir().join(format!("kho-anh-drive-smoke-{}", std::process::id()));
    fs::create_dir_all(&work).unwrap();
    let scratch_folder = drive
        .create_folder(&format!("{FOLDER} (raw)"), None, &[], &stop)
        .unwrap();

    plain_upload_and_download(&drive, &scratch_folder.id, &stop);
    // Same account, new client and token cache: all it shares with the first is the session URI.
    let fresh_auth = Arc::new(Authenticator::new(client, Endpoints::google(), secrets));
    let chunked = DriveClient::new(auth).with_chunk_bytes(CHUNK_BYTES);
    interrupted_upload(&chunked, &DriveClient::new(fresh_auth), &scratch_folder.id);
    backup_and_restore(&drive, &work, &stop);

    if std::env::var_os("KHO_ANH_SMOKE_KEEP").is_some() {
        println!(
            "Kept on Drive: \"{FOLDER}\" and \"{FOLDER} (raw)\"; local files in {}",
            work.display()
        );
    } else {
        drive.delete(&scratch_folder.id, &stop).unwrap();
        for folder in drive.find_by_property("khoAnhRole", "root", &stop).unwrap() {
            if folder.name == FOLDER {
                drive.delete(&folder.id, &stop).unwrap();
            }
        }
        fs::remove_dir_all(&work).unwrap();
        println!("Cleaned up the test folders on Drive and the local scratch directory.");
    }
    drive.authenticator().sign_out().unwrap();
    println!("All checks passed.");
}
