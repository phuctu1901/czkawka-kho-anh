use std::{path::Path, time::Instant};

use tauri::http::{Request, StatusCode, header};

use super::*;
use crate::{
    library::Library,
    protocol,
    scan::tests::{FIXTURES, TestLibrary, jpeg_with_exif},
};

fn open_library(test: &TestLibrary) -> Library {
    Library::open(&test.dir.path().join("data"), &test.dir.path().join("cache")).unwrap()
}

fn get(library: &Library, uri: &str, range: Option<&str>) -> tauri::http::Response<Vec<u8>> {
    let mut builder = Request::builder().uri(uri);
    if let Some(range) = range {
        builder = builder.header(header::RANGE, range);
    }
    protocol::handle(library, &builder.body(Vec::new()).unwrap())
}

fn jpeg_size(bytes: &[u8]) -> (u32, u32) {
    let info = imagia::info(bytes).unwrap();
    assert_eq!(info.format, imagia::Format::Jpeg);
    (info.width, info.height)
}

#[test]
fn target_sizes() {
    assert_eq!(target_size(4032, 3024, Variant::Thumb), (480, 360));
    assert_eq!(target_size(3024, 4032, Variant::Thumb), (360, 480));
    assert_eq!(target_size(4032, 3024, Variant::Preview), (2048, 1536));
    assert_eq!(target_size(100, 80, Variant::Preview), (100, 80), "never enlarged");
    assert_eq!(
        target_size(12000, 1000, Variant::Thumb),
        (1440, 120),
        "panoramas are capped"
    );
}

#[test]
fn face_square_stays_inside_the_picture() {
    assert_eq!(face_square([10.0, 10.0, 30.0, 30.0], 100, 100, 100), Some((4, 4, 32)));
    assert_eq!(
        face_square([0.0, 0.0, 20.0, 20.0], 100, 50, 50),
        Some((0, 0, 16)),
        "scaled to the decoded size"
    );
    assert_eq!(face_square([0.0, 0.0, 90.0, 90.0], 100, 100, 60), Some((15, 0, 60)));
    assert_eq!(face_square([0.0, 0.0, 1.0, f32::NAN], 100, 100, 60), None);
}

#[test]
fn thumbnails_previews_and_broken_files() {
    let test = TestLibrary::new();
    test.write("exif.jpg", &jpeg_with_exif());
    test.copy_fixture("heic/small.heic", "small.heic");
    test.copy_fixture("heif_images/small_red.avif", "small.avif");
    test.write("broken.jpg", b"\xFF\xD8\xFF\xE0 definitely not a jpeg");
    test.scan();
    let library = open_library(&test);

    let exif = test.id_of("exif.jpg");
    let thumb = get(&library, &format!("kho://localhost/thumb/{exif}"), None);
    assert_eq!(thumb.status(), StatusCode::OK);
    assert_eq!(thumb.headers()[header::CONTENT_TYPE], "image/jpeg");
    assert_eq!(jpeg_size(thumb.body()), (25, 30), "orientation applied, never enlarged");
    let file = library.db.asset_file(exif).unwrap();
    assert!(library.cache.rendition_path(&file, Variant::Thumb).is_file());
    assert!(library.db.pending_thumbs().unwrap().iter().all(|job| job.id != exif));

    let heic = test.id_of("small.heic");
    let response = get(&library, &format!("kho://localhost/preview/{heic}"), None);
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(jpeg_size(response.body()), (96, 80));
    let avif = test.id_of("small.avif");
    assert_eq!(
        get(&library, &format!("kho://localhost/thumb/{avif}"), None).status(),
        StatusCode::OK
    );

    let broken = test.id_of("broken.jpg");
    assert_eq!(
        get(&library, &format!("kho://localhost/thumb/{broken}"), None).status(),
        StatusCode::NOT_FOUND
    );
    assert!(library.db.asset_detail(broken).unwrap().summary.broken);

    assert_eq!(
        get(&library, "kho://localhost/thumb/999", None).status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        get(&library, "kho://localhost/nothing/1", None).status(),
        StatusCode::NOT_FOUND
    );
}

#[test]
fn background_pass_makes_every_thumbnail() {
    let test = TestLibrary::new();
    test.copy_fixture("images/normal.jpg", "a.jpg");
    test.copy_fixture("images/rotated.jpg", "b.jpg");
    test.copy_fixture("heic/small.heic", "c.heic");
    let library = open_library(&test);
    library.run_index().unwrap();
    assert!(library.db.pending_thumbs().unwrap().is_empty());
    let status = library.index_status().unwrap();
    assert_eq!(status.asset_count, 3);
    assert!(status.last_indexed_at.is_some());
}

#[test]
fn original_files_with_ranges() {
    let test = TestLibrary::new();
    let path = test.copy_fixture("heic/small.heic", "small.heic");
    test.scan();
    let library = open_library(&test);
    let bytes = std::fs::read(&path).unwrap();
    let size = bytes.len();

    let whole = get(&library, "kho://localhost/original/1", None);
    assert_eq!(whole.status(), StatusCode::OK);
    assert_eq!(whole.headers()[header::CONTENT_TYPE], "image/heic");
    assert_eq!(whole.headers()[header::ACCEPT_RANGES], "bytes");
    assert_eq!(whole.body(), &bytes);

    let part = get(&library, "kho://localhost/original/1", Some("bytes=10-19"));
    assert_eq!(part.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        part.headers()[header::CONTENT_RANGE],
        format!("bytes 10-19/{size}").as_str()
    );
    assert_eq!(part.body().as_slice(), bytes.get(10..20).unwrap());

    let tail = get(&library, "kho://localhost/original/1", Some("bytes=-5"));
    assert_eq!(tail.body().as_slice(), bytes.get(size - 5..).unwrap());
    let open_ended = get(&library, "kho://localhost/original/1", Some("bytes=100-"));
    assert_eq!(open_ended.body().as_slice(), bytes.get(100..).unwrap());

    let beyond = get(&library, "kho://localhost/original/1", Some(&format!("bytes={size}-")));
    assert_eq!(beyond.status(), StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(
        beyond.headers()[header::CONTENT_RANGE],
        format!("bytes */{size}").as_str()
    );
}

#[test]
fn range_parsing() {
    assert_eq!(protocol::parse_range("bytes=0-1", 100), Some((0, 1)));
    assert_eq!(protocol::parse_range("bytes=50-", 100), Some((50, 99)));
    assert_eq!(protocol::parse_range("bytes=-10", 100), Some((90, 99)));
    assert_eq!(protocol::parse_range("bytes=90-500", 100), Some((90, 99)));
    assert_eq!(protocol::parse_range("bytes=0-1, 5-6", 100), Some((0, 1)));
    assert_eq!(
        protocol::parse_range("bytes=0-", 100 * 1024 * 1024),
        Some((0, 8 * 1024 * 1024 - 1))
    );
    assert_eq!(protocol::parse_range("bytes=100-", 100), None);
    assert_eq!(protocol::parse_range("bytes=5-1", 100), None);
    assert_eq!(protocol::parse_range("items=0-1", 100), None);
}

#[test]
fn content_types() {
    let types =
        ["a.HEIC", "a.heif", "a.MOV", "a.mp4", "a.jpg", "a.png", "a.xyz"].map(|p| protocol::content_type(Path::new(p)));
    assert_eq!(
        types,
        [
            "image/heic",
            "image/heif",
            "video/quicktime",
            "video/mp4",
            "image/jpeg",
            "image/png",
            "application/octet-stream"
        ]
    );
}

#[test]
fn face_crops() {
    let test = TestLibrary::new();
    test.copy_fixture("heic/small.heic", "small.heic");
    test.scan();
    let library = open_library(&test);
    library
        .db
        .with(|conn| {
            conn.execute(
                "INSERT INTO faces (asset_id, x1, y1, x2, y2, score, embedding) VALUES (1, 30, 20, 60, 50, 0.9, x'00')",
                [],
            )?;
            Ok(())
        })
        .unwrap();
    let face = get(&library, "kho://localhost/face/1", None);
    assert_eq!(face.status(), StatusCode::OK);
    assert_eq!(jpeg_size(face.body()), (48, 48));
    assert_eq!(
        get(&library, "kho://localhost/face/2", None).status(),
        StatusCode::NOT_FOUND
    );
}

#[test]
fn emptying_the_trash_keeps_files_it_cannot_reach() {
    let test = TestLibrary::new();
    let path = test.copy_fixture("images/normal.jpg", "a.jpg");
    test.scan();
    let library = open_library(&test);
    library.db.trash_assets(&[1]).unwrap();
    std::fs::remove_file(path).unwrap();
    let result = library.empty_trash(None).unwrap();
    assert_eq!(result.moved, 0);
    assert_eq!(result.errors.len(), 1);
    assert!(
        library.db.asset_file(1).is_ok(),
        "the row stays until the file is really moved"
    );
}

/// Decode speed of `ImageIO` against imagia. `KHO_ANH_BENCH_DIR` may point at a folder of larger samples.
#[test]
#[ignore = "benchmark, run with --ignored --nocapture"]
#[expect(clippy::print_stdout, reason = "benchmark output")]
fn decode_speed() {
    let dir = std::env::var("KHO_ANH_BENCH_DIR").unwrap_or_else(|_| format!("{FIXTURES}/images"));
    let mut files: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).collect();
    files.push(Path::new(FIXTURES).join("heic/small.heic"));
    files.sort();
    for path in files {
        let size = image_dimensions(&path).unwrap_or((0, 0));
        let bound = target_size(size.0, size.1, Variant::Thumb);
        let bound = bound.0.max(bound.1).max(1);
        let rounds = 10;
        let time = |decode: &dyn Fn() -> Option<Image>| {
            let started = Instant::now();
            for _ in 0..rounds {
                assert!(decode().is_some(), "{path:?}");
            }
            started.elapsed() / rounds
        };
        let image_io = time(&|| apple_image::decode(&path, Some(bound)));
        let imagia = time(&|| fallback::decode_image(&path, Some(bound)).map(|(image, _)| image));
        println!(
            "{:<28} {:>5}x{:<5} ImageIO {:>9.2?}  imagia {:>9.2?}",
            path.file_name().unwrap().to_string_lossy(),
            size.0,
            size.1,
            image_io,
            imagia
        );
    }
}
