use std::{
    io::Cursor,
    sync::atomic::{AtomicBool, Ordering},
    time::Instant,
};

use kho_anh_backup::{BackupError, DriveFile, UploadEvent, UploadRequest, UploadStatus};

use crate::{Harness, KIB, NEVER, content, fast_retry, md5_hex};

fn folder(harness: &Harness) -> String {
    harness.drive.create_folder("uploads", None, &[], &NEVER).unwrap().id
}

fn request(parent: &str, total: usize) -> UploadRequest<'_> {
    UploadRequest {
        name: "blob.age",
        parent,
        total: total as u64,
        properties: &[("khoAnhRole", "object")],
    }
}

fn upload(harness: &Harness, session: &str, data: &[u8]) -> kho_anh_backup::Result<DriveFile> {
    harness
        .drive
        .resume_upload(session, &mut Cursor::new(data), data.len() as u64, &mut |_| {}, &NEVER)
}

#[test]
fn chunked_upload_reports_drive_md5() {
    let harness = Harness::new();
    let parent = folder(&harness);
    let data = content(1, 900 * KIB + 123);
    let session = harness
        .drive
        .start_upload(&request(&parent, data.len()), &NEVER)
        .unwrap();
    assert_eq!(
        harness
            .drive
            .upload_status(&session, data.len() as u64, &NEVER)
            .unwrap(),
        UploadStatus::Incomplete { next_offset: 0 }
    );

    let mut committed = Vec::new();
    let mut sent = 0;
    let file = harness
        .drive
        .resume_upload(
            &session,
            &mut Cursor::new(&data),
            data.len() as u64,
            &mut |event| match event {
                UploadEvent::Sent(bytes) => sent += bytes,
                UploadEvent::Committed(offset) => committed.push(offset),
            },
            &NEVER,
        )
        .unwrap();
    assert_eq!(file.md5_checksum.as_deref(), Some(md5_hex(&data).as_str()));
    assert_eq!(file.size, Some(data.len() as u64));
    assert_eq!(sent, data.len() as u64);
    assert_eq!(committed, [0, 256 * KIB as u64, 512 * KIB as u64, 768 * KIB as u64]);
    assert_eq!(harness.fake.file(&file.id).unwrap().data, data);
    assert_eq!(
        harness
            .drive
            .upload_status(&session, data.len() as u64, &NEVER)
            .unwrap(),
        UploadStatus::Complete(file)
    );
}

#[test]
fn network_loss_mid_chunk_resumes_from_the_confirmed_offset() {
    let harness = Harness::with_policy(fast_retry(6), 1024 * KIB as u64);
    let parent = folder(&harness);
    let data = content(2, 3 * 1024 * KIB + 77);
    let session = harness
        .drive
        .start_upload(&request(&parent, data.len()), &NEVER)
        .unwrap();
    // Second chunk: the connection dies after 700 KiB, Drive keeps 512 KiB of it.
    let mut chunk_number = 0;
    let mut committed = Vec::new();
    let file = harness
        .drive
        .resume_upload(
            &session,
            &mut Cursor::new(&data),
            data.len() as u64,
            &mut |event| {
                if let UploadEvent::Committed(offset) = event {
                    committed.push(offset);
                    chunk_number += 1;
                    if chunk_number == 2 {
                        harness.fake.cut_next_upload_after(700 * KIB as u64);
                    }
                }
            },
            &NEVER,
        )
        .unwrap();
    assert_eq!(
        harness.fake.file(&file.id).unwrap().data,
        data,
        "no byte lost or duplicated"
    );
    let mib = 1024 * KIB as u64;
    assert_eq!(committed, [0, mib, mib + 512 * KIB as u64, 2 * mib + 512 * KIB as u64]);
    // Only the 188 KiB Drive had not persisted were sent twice.
    assert_eq!(
        harness.fake.upload_bytes_received(),
        data.len() as u64 + 188 * KIB as u64
    );
    assert_eq!(
        harness.fake.count("POST", "/upload/"),
        1,
        "one session, never restarted"
    );
}

#[test]
fn persisted_session_uri_resumes_after_a_restart() {
    let harness = Harness::new();
    let parent = folder(&harness);
    let data = content(3, 1024 * KIB + 5);
    let session = harness
        .drive
        .start_upload(&request(&parent, data.len()), &NEVER)
        .unwrap();

    let stop = AtomicBool::new(false);
    let interrupted = harness.drive.resume_upload(
        &session,
        &mut Cursor::new(&data),
        data.len() as u64,
        &mut |event| {
            if event == UploadEvent::Committed(512 * KIB as u64) {
                stop.store(true, Ordering::Relaxed);
            }
        },
        &stop,
    );
    assert!(matches!(interrupted, Err(BackupError::Stopped)));
    assert!(
        harness.fake.objects().is_empty(),
        "an unfinished session leaves nothing on Drive"
    );

    // A new process knows only the session URI.
    let restarted = harness.new_client(fast_retry(6), 256 * KIB as u64);
    assert_eq!(
        restarted.upload_status(&session, data.len() as u64, &NEVER).unwrap(),
        UploadStatus::Incomplete {
            next_offset: 512 * KIB as u64
        }
    );
    let file = restarted
        .resume_upload(
            &session,
            &mut Cursor::new(&data),
            data.len() as u64,
            &mut |_| {},
            &NEVER,
        )
        .unwrap();
    assert_eq!(harness.fake.file(&file.id).unwrap().data, data);
    assert_eq!(
        harness.fake.upload_bytes_received(),
        data.len() as u64,
        "nothing was uploaded twice"
    );
    assert_eq!(harness.fake.objects().len(), 1);
}

#[test]
fn server_errors_and_rate_limits_are_retried_with_backoff() {
    let harness = Harness::new();
    let parent = folder(&harness);
    let data = content(4, 600 * KIB);
    harness.fake.fail_next("POST", "/upload/", 503, "backendError", 2);
    let session = harness
        .drive
        .start_upload(&request(&parent, data.len()), &NEVER)
        .unwrap();
    assert_eq!(harness.fake.count("POST", "/upload/"), 3);

    harness.fake.fail_next("PUT", "/upload/", 500, "internalError", 1);
    harness.fake.fail_next("PUT", "/upload/", 429, "rateLimitExceeded", 1);
    harness
        .fake
        .fail_next("PUT", "/upload/", 403, "userRateLimitExceeded", 1);
    let file = upload(&harness, &session, &data).unwrap();
    assert_eq!(harness.fake.file(&file.id).unwrap().data, data);

    harness.fake.fail_next("GET", "/about", 502, "badGateway", 3);
    assert_eq!(harness.drive.about(&NEVER).unwrap().email, "owner@example.com");
    assert_eq!(harness.fake.count("GET", "/about"), 4);
}

#[test]
fn retries_give_up_and_permanent_errors_are_not_retried() {
    let harness = Harness::with_policy(fast_retry(3), 256 * KIB as u64);
    harness.fake.fail_next("GET", "/about", 503, "backendError", 10);
    assert!(matches!(
        harness.drive.about(&NEVER),
        Err(BackupError::Http { status: 503, .. })
    ));
    assert_eq!(harness.fake.count("GET", "/about"), 3);

    harness.fake.lock().faults.clear();
    harness
        .fake
        .fail_next("GET", "/about", 403, "insufficientPermissions", 10);
    let denied = harness.drive.about(&NEVER);
    assert!(
        matches!(denied, Err(BackupError::Http { status: 403, reason: Some(reason), .. }) if reason == "insufficientPermissions")
    );
    assert_eq!(harness.fake.count("GET", "/about"), 4, "one attempt only");

    harness.fake.lock().faults.clear();
    let parent = folder(&harness);
    harness
        .fake
        .fail_next("POST", "/upload/", 403, "storageQuotaExceeded", 1);
    assert!(matches!(
        harness.drive.start_upload(&request(&parent, 10), &NEVER),
        Err(BackupError::QuotaExceeded)
    ));
}

#[test]
fn expired_session_is_reported() {
    let harness = Harness::new();
    let parent = folder(&harness);
    let data = content(5, 300 * KIB);
    let session = harness
        .drive
        .start_upload(&request(&parent, data.len()), &NEVER)
        .unwrap();
    harness.fake.expire_sessions();
    assert!(matches!(
        upload(&harness, &session, &data),
        Err(BackupError::SessionExpired)
    ));
}

#[test]
fn md5_mismatch_is_detected() {
    let harness = Harness::new();
    let parent = folder(&harness);
    let data = content(6, 100 * KIB);
    harness.fake.corrupt_next_upload();
    let result = harness
        .drive
        .upload_bytes(&request(&parent, data.len()), &data, &md5_hex(&data), &NEVER);
    assert!(matches!(result, Err(BackupError::ChecksumMismatch { .. })));
    let intact = harness
        .drive
        .upload_bytes(&request(&parent, data.len()), &data, &md5_hex(&data), &NEVER)
        .unwrap();
    assert_eq!(intact.md5_checksum.unwrap(), md5_hex(&data));
}

#[test]
fn download_continues_with_range_after_connection_loss() {
    let harness = Harness::new();
    let parent = folder(&harness);
    let data = content(7, 700 * KIB + 9);
    let file = harness
        .drive
        .upload_bytes(&request(&parent, data.len()), &data, &md5_hex(&data), &NEVER)
        .unwrap();

    harness.fake.cut_next_download_after(200 * KIB);
    let mut received = Vec::new();
    let mut counted = 0;
    harness
        .drive
        .download(
            &file.id,
            0,
            data.len() as u64,
            &mut received,
            &mut |bytes| counted += bytes,
            &NEVER,
        )
        .unwrap();
    assert_eq!(received, data);
    assert_eq!(counted, data.len() as u64);
    let ranges: Vec<String> = harness
        .fake
        .lock()
        .log
        .iter()
        .filter(|entry| entry.contains("range="))
        .cloned()
        .collect();
    assert_eq!(ranges.len(), 2);
    assert!(ranges[0].ends_with("range=bytes=0-"));
    assert!(
        ranges[1].ends_with(&format!("range=bytes={}-", 200 * KIB)),
        "{ranges:?}"
    );

    // Continuing a part file: only the missing tail is requested.
    let mut tail = Vec::new();
    harness
        .drive
        .download(
            &file.id,
            500 * KIB as u64,
            data.len() as u64,
            &mut tail,
            &mut |_| {},
            &NEVER,
        )
        .unwrap();
    assert_eq!(tail, data[500 * KIB..]);
}

#[test]
fn listings_follow_pagination_and_skip_trash() {
    let harness = Harness::new();
    let parent = folder(&harness);
    let mut ids = Vec::new();
    for index in 0..5 {
        let data = content(index, 10);
        let named = UploadRequest {
            name: &format!("f{index}"),
            ..request(&parent, data.len())
        };
        ids.push(
            harness
                .drive
                .upload_bytes(&named, &data, &md5_hex(&data), &NEVER)
                .unwrap()
                .id,
        );
    }
    harness.fake.set_list_page_size(2);
    harness.drive.trash(&ids[1], &NEVER).unwrap();
    harness.drive.delete(&ids[2], &NEVER).unwrap();
    harness.drive.delete(&ids[2], &NEVER).unwrap();
    let names: Vec<String> = harness
        .drive
        .list_children(&parent, &NEVER)
        .unwrap()
        .into_iter()
        .map(|file| file.name)
        .collect();
    assert_eq!(names, ["f0", "f3", "f4"]);
    assert_eq!(harness.drive.find_child(&parent, "f3", &NEVER).unwrap().len(), 1);
    assert_eq!(
        harness
            .drive
            .find_by_property("khoAnhRole", "object", &NEVER)
            .unwrap()
            .len(),
        3
    );
    assert_eq!(harness.drive.metadata(&ids[2], &NEVER).unwrap(), None);
    assert!(harness.drive.metadata(&ids[1], &NEVER).unwrap().unwrap().trashed);
}

#[test]
fn bandwidth_limit_slows_uploads_and_downloads() {
    let harness = Harness::new();
    let parent = folder(&harness);
    let data = content(8, 300 * KIB);
    harness.drive.throttle().set_limit(Some(400 * KIB as u64));
    let started = Instant::now();
    let file = harness
        .drive
        .upload_bytes(&request(&parent, data.len()), &data, &md5_hex(&data), &NEVER)
        .unwrap();
    let upload_time = started.elapsed();
    // 300 KiB at 400 KiB/s is 0.75 s, minus the 0.25 s burst allowance.
    assert!(upload_time.as_millis() >= 400, "{upload_time:?}");

    let started = Instant::now();
    harness
        .drive
        .download_bytes(&file.id, data.len() as u64, &NEVER)
        .unwrap();
    assert!(started.elapsed().as_millis() >= 400);

    harness.drive.throttle().set_limit(None);
    let started = Instant::now();
    harness
        .drive
        .download_bytes(&file.id, data.len() as u64, &NEVER)
        .unwrap();
    assert!(started.elapsed().as_millis() < 400);
}
