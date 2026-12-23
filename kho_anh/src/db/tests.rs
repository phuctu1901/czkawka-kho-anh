use rusqlite::params;

use super::*;
use crate::model::{AssetFilter, AssetKind, TimelineBucket};

struct TestDb {
    db: Db,
    _dir: tempfile::TempDir,
}

fn test_db() -> TestDb {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(&dir.path().join("library.db")).unwrap();
    TestDb { db, _dir: dir }
}

/// Inserts an asset row directly; returns its id.
fn insert(db: &Db, name: &str, taken_at: Option<&str>, source: Option<&str>, kind: AssetKind) -> i64 {
    db.with(|conn| {
        conn.execute(
            "INSERT INTO assets (path, folder, file_name, stem_key, ext, size, mtime, kind, width, height, taken_at, \
             date_source, search_text) VALUES (?1, '/lib', ?2, ?3, 'jpg', 10, 1, ?4, 40, 30, ?5, ?6, ?7)",
            params![
                format!("/lib/{name}"),
                name,
                name.to_lowercase(),
                kind.as_str(),
                taken_at,
                source,
                crate::search::fold(name)
            ],
        )?;
        Ok(conn.last_insert_rowid())
    })
    .unwrap()
}

fn ids(summaries: &[AssetSummary]) -> Vec<i64> {
    summaries.iter().map(|s| s.id).collect()
}

fn bucket(key: &str, count: i64) -> TimelineBucket {
    TimelineBucket {
        key: key.to_string(),
        count,
    }
}

#[test]
fn migrations_are_idempotent() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.db");
    drop(Db::open(&path).unwrap());
    let db = Db::open(&path).unwrap();
    let version: i64 = db
        .with(|conn| Ok(conn.pragma_query_value(None, "user_version", |row| row.get(0))?))
        .unwrap();
    assert_eq!(version, schema::MIGRATIONS.len() as i64);
    let mode: String = db
        .with(|conn| Ok(conn.pragma_query_value(None, "journal_mode", |row| row.get(0))?))
        .unwrap();
    assert_eq!(mode, "wal");
}

#[test]
fn timeline_buckets_newest_first_undated_last() {
    let t = test_db();
    let old = insert(
        &t.db,
        "a.jpg",
        Some("2019-03-01T10:00:00"),
        Some("exif"),
        AssetKind::Image,
    );
    let new1 = insert(
        &t.db,
        "b.jpg",
        Some("2023-05-02T10:00:00"),
        Some("exif"),
        AssetKind::Image,
    );
    let new2 = insert(
        &t.db,
        "c.jpg",
        Some("2023-05-20T08:00:00"),
        Some("exif"),
        AssetKind::Video,
    );
    let undated = insert(&t.db, "d.jpg", None, None, AssetKind::Image);
    let all = AssetFilter::default();
    assert_eq!(
        t.db.timeline_buckets(&all).unwrap(),
        vec![bucket("2023-05", 2), bucket("2019-03", 1), bucket("undated", 1)]
    );
    assert_eq!(ids(&t.db.bucket_assets("2023-05", &all).unwrap()), vec![new2, new1]);
    assert_eq!(ids(&t.db.bucket_assets("2019-03", &all).unwrap()), vec![old]);
    assert_eq!(ids(&t.db.bucket_assets("undated", &all).unwrap()), vec![undated]);
    t.db.bucket_assets("2023-5", &all).unwrap_err();

    let videos = AssetFilter {
        kind: Some(AssetKind::Video),
        ..AssetFilter::default()
    };
    assert_eq!(t.db.timeline_buckets(&videos).unwrap(), vec![bucket("2023-05", 1)]);
    let undated_only = AssetFilter {
        undated: Some(true),
        ..AssetFilter::default()
    };
    assert_eq!(
        t.db.timeline_buckets(&undated_only).unwrap(),
        vec![bucket("undated", 1)]
    );
}

#[test]
fn favorites_and_trash() {
    let t = test_db();
    let a = insert(
        &t.db,
        "a.jpg",
        Some("2023-05-02T10:00:00"),
        Some("exif"),
        AssetKind::Image,
    );
    let b = insert(
        &t.db,
        "b.jpg",
        Some("2023-05-03T10:00:00"),
        Some("exif"),
        AssetKind::Image,
    );
    t.db.set_favorite(&[a], true).unwrap();
    let favorites = AssetFilter {
        favorites: Some(true),
        ..AssetFilter::default()
    };
    assert_eq!(ids(&t.db.bucket_assets("2023-05", &favorites).unwrap()), vec![a]);
    assert!(t.db.asset_detail(a).unwrap().summary.favorite);

    t.db.trash_assets(&[a]).unwrap();
    let all = AssetFilter::default();
    assert_eq!(ids(&t.db.bucket_assets("2023-05", &all).unwrap()), vec![b]);
    let trash = AssetFilter {
        trashed: Some(true),
        ..AssetFilter::default()
    };
    assert_eq!(ids(&t.db.bucket_assets("2023-05", &trash).unwrap()), vec![a]);
    assert!(t.db.asset_detail(a).unwrap().trashed_at.is_some());
    assert_eq!(t.db.trashed_files(None).unwrap(), vec![(a, "/lib/a.jpg".to_string())]);
    assert_eq!(t.db.trashed_files(Some(&[b])).unwrap(), vec![]);

    t.db.restore_assets(&[a]).unwrap();
    assert_eq!(ids(&t.db.bucket_assets("2023-05", &all).unwrap()), vec![b, a]);
    assert!(t.db.trashed_files(None).unwrap().is_empty());
}

#[test]
fn trashing_a_live_photo_takes_its_video_along() {
    let t = test_db();
    let image = insert(
        &t.db,
        "IMG_1.HEIC",
        Some("2023-05-02T10:00:00"),
        Some("exif"),
        AssetKind::Image,
    );
    let video = insert(
        &t.db,
        "IMG_1.MOV",
        Some("2023-05-02T10:00:00"),
        Some("exif"),
        AssetKind::Video,
    );
    t.db.with(|conn| {
        conn.execute(
            "UPDATE assets SET live_photo_video_id = ?1 WHERE id = ?2",
            params![video, image],
        )?;
        conn.execute("UPDATE assets SET hidden_live_video = 1 WHERE id = ?1", [video])?;
        Ok(())
    })
    .unwrap();
    t.db.trash_assets(&[image]).unwrap();
    let mut trashed = t.db.trashed_files(None).unwrap();
    trashed.sort_unstable();
    assert_eq!(
        trashed.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
        vec![image, video]
    );
    t.db.delete_assets(&[image, video]).unwrap();
    t.db.asset_file(image).unwrap_err();
}

#[test]
fn albums() {
    let t = test_db();
    let a = insert(
        &t.db,
        "a.jpg",
        Some("2023-05-02T10:00:00"),
        Some("exif"),
        AssetKind::Image,
    );
    let b = insert(
        &t.db,
        "b.jpg",
        Some("2023-06-02T10:00:00"),
        Some("exif"),
        AssetKind::Image,
    );
    t.db.create_album("  ", &[]).unwrap_err();
    let album = t.db.create_album(" Đà Lạt ", &[a, b, 9999]).unwrap();
    assert_eq!(album.name, "Đà Lạt");
    assert_eq!(album.count, 2);
    assert_eq!(album.cover_id, Some(b), "newest photo is the default cover");

    let in_album = AssetFilter {
        album_id: Some(album.id),
        ..AssetFilter::default()
    };
    assert_eq!(t.db.timeline_buckets(&in_album).unwrap().len(), 2);
    t.db.remove_from_album(album.id, &[b]).unwrap();
    t.db.rename_album(album.id, "Hà Nội").unwrap();
    let listed = t.db.list_albums().unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(
        (listed[0].name.as_str(), listed[0].count, listed[0].cover_id),
        ("Hà Nội", 1, Some(a))
    );
    t.db.add_to_album(album.id, &[b, b]).unwrap();
    assert_eq!(t.db.album(album.id).unwrap().count, 2);
    let detail = t.db.asset_detail(a).unwrap();
    assert_eq!(detail.albums.len(), 1);
    assert!(t.db.add_to_album(4242, &[a]).is_err());

    t.db.trash_assets(&[b]).unwrap();
    assert_eq!(t.db.album(album.id).unwrap().count, 1, "trashed photos are not counted");
    t.db.delete_album(album.id).unwrap();
    assert!(t.db.list_albums().unwrap().is_empty());
    assert!(t.db.asset_file(a).is_ok(), "photos stay when the album goes");
}

#[test]
fn memories_by_year_newest_first() {
    let t = test_db();
    let y2020 = insert(
        &t.db,
        "a.jpg",
        Some("2020-12-17T10:00:00"),
        Some("exif"),
        AssetKind::Image,
    );
    let y2018a = insert(
        &t.db,
        "b.jpg",
        Some("2018-12-17T09:00:00"),
        Some("fileName"),
        AssetKind::Image,
    );
    let y2018b = insert(
        &t.db,
        "c.jpg",
        Some("2018-12-17T18:00:00"),
        Some("exif"),
        AssetKind::Image,
    );
    insert(
        &t.db,
        "today.jpg",
        Some("2026-12-17T10:00:00"),
        Some("exif"),
        AssetKind::Image,
    );
    insert(
        &t.db,
        "other-day.jpg",
        Some("2020-12-18T10:00:00"),
        Some("exif"),
        AssetKind::Image,
    );
    insert(
        &t.db,
        "folder-guess.jpg",
        Some("2019-12-17T00:00:00"),
        Some("folderName"),
        AssetKind::Image,
    );
    let memories = t.db.memories("2026-12-17").unwrap();
    assert_eq!(memories.len(), 2);
    assert_eq!((memories[0].year, memories[0].years_ago), (2020, 6));
    assert_eq!(ids(&memories[0].assets), vec![y2020]);
    assert_eq!((memories[1].year, memories[1].years_ago), (2018, 8));
    assert_eq!(ids(&memories[1].assets), vec![y2018b, y2018a]);
    t.db.memories("17/12/2026").unwrap_err();
}

#[test]
fn map_points_only_with_coordinates() {
    let t = test_db();
    let a = insert(
        &t.db,
        "a.jpg",
        Some("2023-05-02T10:00:00"),
        Some("exif"),
        AssetKind::Image,
    );
    insert(
        &t.db,
        "b.jpg",
        Some("2023-05-03T10:00:00"),
        Some("exif"),
        AssetKind::Image,
    );
    t.db.with(|conn| Ok(conn.execute("UPDATE assets SET lat = 10.77, lon = 106.7 WHERE id = ?", [a])?))
        .unwrap();
    let points = t.db.map_points(&AssetFilter::default()).unwrap();
    assert_eq!(
        points,
        vec![crate::model::MapPoint {
            id: a,
            lat: 10.77,
            lon: 106.7
        }]
    );
}

#[test]
fn search_by_name_camera_and_date() {
    let t = test_db();
    let a = insert(
        &t.db,
        "Đà Lạt sunrise.jpg",
        Some("2023-05-02T10:00:00"),
        Some("exif"),
        AssetKind::Image,
    );
    let b = insert(
        &t.db,
        "IMG_0002.jpg",
        Some("2021-04-03T10:00:00"),
        Some("exif"),
        AssetKind::Image,
    );
    let search = |q: &str| ids(&crate::search::search_text(&t.db, q, 50).unwrap());
    assert_eq!(search("da lat"), vec![a]);
    assert_eq!(search("tháng 5 2023"), vec![a]);
    assert_eq!(search("2021"), vec![b]);
    assert_eq!(search("2021-04"), vec![b]);
    assert_eq!(search("tháng 4"), vec![b]);
    assert_eq!(search("img"), vec![b]);
    assert!(search("   ").is_empty());
}

#[test]
fn people_and_faces() {
    let t = test_db();
    let a = insert(
        &t.db,
        "a.jpg",
        Some("2023-05-02T10:00:00"),
        Some("exif"),
        AssetKind::Image,
    );
    let b = insert(
        &t.db,
        "b.jpg",
        Some("2023-05-03T10:00:00"),
        Some("exif"),
        AssetKind::Image,
    );
    assert!(t.db.list_people(true).unwrap().is_empty());
    let (anh, binh, face_a) =
        t.db.with(|conn| {
            conn.execute("INSERT INTO people (name) VALUES ('Anh'), (NULL)", [])?;
            let face = |asset: i64, person: i64| -> rusqlite::Result<i64> {
                conn.execute(
                    "INSERT INTO faces (asset_id, person_id, x1, y1, x2, y2, score, embedding) \
                     VALUES (?1, ?2, 1, 2, 11, 12, 0.9, x'00000000')",
                    params![asset, person],
                )?;
                Ok(conn.last_insert_rowid())
            };
            let face_a = face(a, 1)?;
            face(b, 1)?;
            face(b, 2)?;
            Ok((1_i64, 2_i64, face_a))
        })
        .unwrap();
    let people = t.db.list_people(false).unwrap();
    assert_eq!(
        people.iter().map(|p| (p.id, p.face_count)).collect::<Vec<_>>(),
        vec![(anh, 2), (binh, 1)]
    );
    assert_eq!(people[0].cover_face_id, face_a);
    let with_anh = AssetFilter {
        person_id: Some(anh),
        ..AssetFilter::default()
    };
    assert_eq!(ids(&t.db.bucket_assets("2023-05", &with_anh).unwrap()), vec![b, a]);
    assert_eq!(t.db.asset_detail(a).unwrap().people[0].face_id, face_a);

    t.db.rename_person(binh, " Bình ").unwrap();
    t.db.set_person_hidden(binh, true).unwrap();
    assert_eq!(t.db.list_people(false).unwrap().len(), 1);
    assert_eq!(t.db.list_people(true).unwrap()[1].name.as_deref(), Some("Bình"));
    t.db.merge_people(anh, &[binh]).unwrap();
    let merged = t.db.list_people(true).unwrap();
    assert_eq!(
        merged.iter().map(|p| (p.id, p.face_count)).collect::<Vec<_>>(),
        vec![(anh, 3)]
    );
    assert!(t.db.rename_person(binh, "x").is_err());
    assert_eq!(t.db.face_crop(face_a).unwrap().bbox, [1.0, 2.0, 11.0, 12.0]);

    let ml = t.db.ml_counts(crate::ml::CLIP_MODEL).unwrap();
    assert_eq!(
        (ml.models_ready, ml.total, ml.clip_done, ml.faces_done),
        (false, 2, 0, 0)
    );
}

#[test]
fn settings_roundtrip() {
    let t = test_db();
    assert!(t.db.roots().unwrap().is_empty());
    t.db.set_roots(&["/Volumes/Photos".to_string()]).unwrap();
    assert_eq!(t.db.roots().unwrap(), vec!["/Volumes/Photos".to_string()]);
    assert_eq!(t.db.last_indexed_at().unwrap(), None);
    t.db.set_last_indexed_at("2026-12-17T10:00:00").unwrap();
    assert_eq!(t.db.last_indexed_at().unwrap().as_deref(), Some("2026-12-17T10:00:00"));
}

/// A database written by the version before the import existed: two migrations applied, no `blake3` column.
#[test]
fn database_without_blake3_is_upgraded_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.db");
    let old = rusqlite::Connection::open(&path).unwrap();
    for sql in schema::MIGRATIONS.iter().take(2) {
        old.execute_batch(sql).unwrap();
    }
    old.pragma_update(None, "user_version", 2).unwrap();
    old.execute(
        "INSERT INTO assets (path, folder, file_name, stem_key, ext, size, mtime, kind, taken_at) \
         VALUES ('/lib/IMG_0001.HEIC', '/lib', 'IMG_0001.HEIC', 'img_0001', 'heic', 10, 1, 'image', '2024-03-05T10:00:00')",
        [],
    )
    .unwrap();
    old.execute("INSERT INTO settings (key, value) VALUES ('roots', '[\"/lib\"]')", [])
        .unwrap();
    drop(old);

    let db = Db::open(&path).unwrap();
    let version: usize = db
        .with(|conn| Ok(conn.pragma_query_value(None, "user_version", |row| row.get(0))?))
        .unwrap();
    assert_eq!(version, schema::MIGRATIONS.len());
    assert_eq!(db.roots().unwrap(), ["/lib"]);
    assert_eq!(db.visible_asset_count().unwrap(), 1);
    let hash: Option<String> = db
        .with(|conn| Ok(conn.query_row("SELECT blake3 FROM assets", [], |row| row.get(0))?))
        .unwrap();
    assert_eq!(hash, None);
    db.set_blake3(&[("/lib/IMG_0001.HEIC".to_string(), "abcd".to_string())])
        .unwrap();
    assert!(db.has_blake3("abcd").unwrap());
}

#[test]
fn import_lookups_match_name_date_and_hash() {
    let t = test_db();
    insert(
        &t.db,
        "IMG_0001.HEIC",
        Some("2024-03-05T10:00:00"),
        Some("exif"),
        AssetKind::Image,
    );
    assert!(t.db.has_name_size("img_0001.heic", 10).unwrap());
    assert!(!t.db.has_name_size("img_0001.heic", 11).unwrap());
    assert!(!t.db.has_name_size("img_0002.heic", 10).unwrap());
    assert!(t.db.has_date_size("2024-03-05T10:00:00", 10).unwrap());
    assert!(!t.db.has_date_size("2024-03-05T10:00:01", 10).unwrap());
    assert!(!t.db.has_date_size("2024-03-05T10:00:00", 11).unwrap());
    assert!(!t.db.has_blake3("abcd").unwrap());
    t.db.set_blake3(&[("/lib/IMG_0001.HEIC".to_string(), "abcd".to_string())])
        .unwrap();
    assert!(t.db.has_blake3("abcd").unwrap());
    assert_eq!(t.db.ids_of_paths(&["/lib/IMG_0001.HEIC".to_string()]).unwrap().len(), 1);
}
