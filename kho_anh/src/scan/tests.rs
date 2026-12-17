use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use imagia::Value;

use super::*;
use crate::{
    db::Db,
    model::{AssetFilter, DateSource},
};

pub const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../czkawka_core/test_resources");

pub struct TestLibrary {
    pub dir: tempfile::TempDir,
    pub root: PathBuf,
    pub db: Db,
}

impl TestLibrary {
    pub fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("photos");
        fs::create_dir_all(&root).unwrap();
        let db = Db::open(&dir.path().join("data/library.db")).unwrap();
        db.set_roots(&[root.to_str().unwrap().to_string()]).unwrap();
        Self { dir, root, db }
    }

    pub fn copy_fixture(&self, fixture: &str, to: &str) -> PathBuf {
        let target = self.root.join(to);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::copy(Path::new(FIXTURES).join(fixture), &target).unwrap();
        target
    }

    pub fn write(&self, to: &str, bytes: &[u8]) -> PathBuf {
        let target = self.root.join(to);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(&target, bytes).unwrap();
        target
    }

    pub fn scan(&self) -> ScanSummary {
        scan(&self.db, &self.db.roots().unwrap(), &|_, _, _| {}).unwrap()
    }

    pub fn id_of(&self, relative: &str) -> i64 {
        let path = self.root.join(relative);
        self.db
            .with(|conn| {
                Ok(conn.query_row(
                    "SELECT id FROM assets WHERE path = ?",
                    [path.to_str().unwrap()],
                    |row| row.get(0),
                )?)
            })
            .unwrap()
    }

    pub fn count(&self) -> i64 {
        self.db
            .with(|conn| Ok(conn.query_row("SELECT count(*) FROM assets", [], |row| row.get(0))?))
            .unwrap()
    }
}

impl Default for TestLibrary {
    fn default() -> Self {
        Self::new()
    }
}

/// JPEG fixture with EXIF date, camera, GPS and a quarter-turn orientation written by imagia.
pub fn jpeg_with_exif() -> Vec<u8> {
    let bytes = fs::read(Path::new(FIXTURES).join("images/normal.jpg")).unwrap();
    imagia::edit_exif(&bytes, |exif| {
        exif.set("DateTimeOriginal", Value::Ascii("2021:07:04 09:08:07".into()))?;
        exif.set("Make", Value::Ascii("Apple".into()))?;
        exif.set("Model", Value::Ascii("iPhone 13".into()))?;
        exif.set("Orientation", Value::Short(vec![6]))?;
        exif.set("GPSLatitudeRef", Value::Ascii("N".into()))?;
        exif.set("GPSLatitude", Value::Rational(vec![(10, 1), (46, 1), (0, 1)]))?;
        exif.set("GPSLongitudeRef", Value::Ascii("E".into()))?;
        exif.set("GPSLongitude", Value::Rational(vec![(106, 1), (42, 1), (0, 1)]))?;
        Ok(())
    })
    .unwrap()
    .into_owned()
}

fn set_mtime(path: &Path, time: SystemTime) {
    fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(time)
        .unwrap();
}

#[test]
fn first_scan_reads_metadata() {
    let lib = TestLibrary::new();
    lib.copy_fixture("images/normal.jpg", "2019/plain.jpg");
    lib.copy_fixture("heic/small.heic", "misc/small.heic");
    lib.copy_fixture("heif_images/small_red.avif", "misc/IMG_20160209_161249.avif");
    lib.write("misc/exif.jpg", &jpeg_with_exif());
    lib.write("misc/notes.txt", b"not media");
    lib.write("misc/.hidden.jpg", b"hidden");

    let summary = lib.scan();
    assert_eq!(summary.added_or_changed, 4);
    assert_eq!(lib.count(), 4);

    let exif = lib.db.asset_detail(lib.id_of("misc/exif.jpg")).unwrap();
    assert_eq!(exif.summary.taken_at.as_deref(), Some("2021-07-04T09:08:07"));
    assert_eq!(exif.date_source, Some(DateSource::Exif));
    assert_eq!(
        (exif.make.as_deref(), exif.model.as_deref()),
        (Some("Apple"), Some("iPhone 13"))
    );
    assert_eq!(
        (exif.summary.width, exif.summary.height),
        (25, 30),
        "orientation 6 swaps the sides"
    );
    let (lat, lon) = (exif.latitude.unwrap(), exif.longitude.unwrap());
    assert!(
        (lat - 10.7667).abs() < 1e-3 && (lon - 106.7).abs() < 1e-3,
        "{lat} {lon}"
    );

    let named = lib.db.asset_detail(lib.id_of("misc/IMG_20160209_161249.avif")).unwrap();
    assert_eq!(named.summary.taken_at.as_deref(), Some("2016-02-09T16:12:49"));
    assert_eq!(named.date_source, Some(DateSource::FileName));

    let folder = lib.db.asset_detail(lib.id_of("2019/plain.jpg")).unwrap();
    assert_eq!(folder.summary.taken_at.as_deref(), Some("2019-01-01T00:00:00"));
    assert_eq!(folder.date_source, Some(DateSource::FolderName));
    assert_eq!((folder.summary.width, folder.summary.height), (30, 25));

    let heic = lib.db.asset_detail(lib.id_of("misc/small.heic")).unwrap();
    assert_eq!(heic.summary.taken_at, None);
    assert_eq!((heic.summary.width, heic.summary.height), (96, 80));
}

#[test]
fn rescan_only_reads_changed_files() {
    let lib = TestLibrary::new();
    let changing = lib.copy_fixture("images/normal.jpg", "a.jpg");
    lib.copy_fixture("images/normal2.jpg", "b.jpg");
    lib.scan();
    let id = lib.id_of("a.jpg");
    lib.db.set_favorite(&[id], true).unwrap();

    let summary = lib.scan();
    assert_eq!((summary.added_or_changed, summary.unchanged), (0, 2));

    fs::write(&changing, jpeg_with_exif()).unwrap();
    set_mtime(&changing, SystemTime::now() + Duration::from_secs(5));
    let summary = lib.scan();
    assert_eq!((summary.added_or_changed, summary.unchanged), (1, 1));
    assert_eq!(lib.id_of("a.jpg"), id, "an edited file keeps its id");
    let detail = lib.db.asset_detail(id).unwrap();
    assert!(detail.summary.favorite, "and its favorite flag");
    assert_eq!(detail.make.as_deref(), Some("Apple"));
}

#[test]
fn deleted_files_go_but_an_unplugged_drive_keeps_its_rows() {
    let lib = TestLibrary::new();
    let gone = lib.copy_fixture("images/normal.jpg", "a.jpg");
    lib.copy_fixture("images/normal2.jpg", "b.jpg");
    lib.scan();
    fs::remove_file(gone).unwrap();
    let summary = lib.scan();
    assert_eq!(summary.removed, 1);
    assert_eq!(lib.count(), 1);

    let b = lib.id_of("b.jpg");
    let unplugged = lib.dir.path().join("unplugged");
    fs::rename(&lib.root, &unplugged).unwrap();
    let summary = lib.scan();
    assert_eq!((summary.removed, summary.offline), (0, 1));
    assert!(lib.db.asset_detail(b).unwrap().summary.offline);

    fs::rename(&unplugged, &lib.root).unwrap();
    lib.scan();
    assert!(!lib.db.asset_detail(b).unwrap().summary.offline);
    assert_eq!(lib.id_of("b.jpg"), b);
}

#[test]
fn removed_root_drops_its_rows() {
    let lib = TestLibrary::new();
    lib.copy_fixture("images/normal.jpg", "a.jpg");
    lib.scan();
    lib.db.set_roots(&[]).unwrap();
    lib.scan();
    assert_eq!(lib.count(), 0);
}

#[test]
fn live_photos_pair_and_hide_their_video() {
    let lib = TestLibrary::new();
    lib.copy_fixture("heic/small.heic", "IMG_0001.HEIC");
    lib.write("IMG_0001.MOV", b"not a real movie");
    lib.write("other.mov", b"not a real movie");
    lib.scan();
    let image = lib.id_of("IMG_0001.HEIC");
    let video = lib.id_of("IMG_0001.MOV");
    let other = lib.id_of("other.mov");
    let undated = lib.db.bucket_assets("undated", &AssetFilter::default()).unwrap();
    let shown: Vec<i64> = undated.iter().map(|a| a.id).collect();
    assert!(shown.contains(&image) && shown.contains(&other) && !shown.contains(&video));
    let summary = undated.iter().find(|a| a.id == image).unwrap();
    assert_eq!(summary.live_photo_video_id, Some(video));

    fs::remove_file(lib.root.join("IMG_0001.HEIC")).unwrap();
    lib.scan();
    let shown = lib.db.bucket_assets("undated", &AssetFilter::default()).unwrap();
    assert!(shown.iter().any(|a| a.id == video), "an orphaned video shows up again");
}

#[test]
fn kinds_by_extension() {
    assert_eq!(kind_of(Path::new("a.HEIC")), Some(AssetKind::Image));
    assert_eq!(kind_of(Path::new("a.dng")), Some(AssetKind::Image));
    assert_eq!(kind_of(Path::new("a.MOV")), Some(AssetKind::Video));
    assert_eq!(kind_of(Path::new("a.mkv")), Some(AssetKind::Video));
    assert_eq!(kind_of(Path::new("a.ico")), None);
    assert_eq!(kind_of(Path::new("a.aae")), None);
}
