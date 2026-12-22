mod organize;

use std::{
    fs,
    path::Path,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use imagia::{ColorType, Encode, Image, Subsampling};
use kho_anh_ml::Backend;

use super::types::{BrokenFilter, CleanupOptions, CleanupStatus, CleanupTool, MatchedBy, SimilarGroup, Similarity};
use crate::{
    db::Db,
    library::Library,
    ml::MlEngine,
    scan::tests::{FIXTURES, TestLibrary},
};

fn open_library(test: &TestLibrary) -> Arc<Library> {
    let ml = MlEngine::new(test.dir.path().join("no-models"), Backend::Cpu);
    Arc::new(Library::open_with(&test.dir.path().join("data"), &test.dir.path().join("cache"), ml).unwrap())
}

fn wait_until_idle(library: &Library) -> CleanupStatus {
    let started = Instant::now();
    while library.cleanup_status().unwrap().running {
        assert!(
            started.elapsed() < Duration::from_secs(60),
            "the cleanup job never finished"
        );
        thread::sleep(Duration::from_millis(5));
    }
    library.cleanup_status().unwrap()
}

fn run(library: &Arc<Library>, tool: CleanupTool, similarity: Option<Similarity>) -> CleanupStatus {
    library.cleanup_start(tool, CleanupOptions { similarity }).unwrap();
    let status = wait_until_idle(library);
    assert_eq!(status.errors, Vec::<String>::new());
    status
}

/// Changes one asset row the way a scan or the user would.
fn set_column(db: &Db, id: i64, assignment: &str) {
    db.with(|conn| Ok(conn.execute(&format!("UPDATE assets SET {assignment} WHERE id = ?"), [id])?))
        .unwrap();
}

fn fixture(name: &str) -> Vec<u8> {
    fs::read(Path::new(FIXTURES).join(name)).unwrap()
}

/// A JPEG of a smooth pattern; `seed` changes the picture, `width` and `quality` only its encoding.
fn pattern_jpeg(seed: u32, width: u32, quality: u8) -> Vec<u8> {
    let height = width * 3 / 4;
    let mut pixels = Vec::with_capacity((width * height * 3) as usize);
    for y in 0..height {
        for x in 0..width {
            let (fx, fy) = (x as f32 / width as f32, y as f32 / height as f32);
            let wave = ((fx * (3 + seed) as f32 + fy * (seed * 5) as f32) * std::f32::consts::TAU).sin();
            let level = (127.0 + 120.0 * wave) as u8;
            pixels.extend([level, (fx * 255.0) as u8, 255 - level]);
        }
    }
    Image::from_u8(width, height, ColorType::Rgb, pixels)
        .unwrap()
        .encode(Encode::Jpeg {
            quality,
            subsampling: Subsampling::S420,
        })
        .unwrap()
}

#[test]
fn duplicates_are_grouped_by_content_and_follow_the_trash() {
    let test = TestLibrary::new();
    let original = fixture("images/normal.jpg");
    test.write("a/IMG_1.jpg", &original);
    test.write("b/IMG_1 (2).jpg", &original);
    test.write("c/0a1b2c3d-1111-2222-3333-444455556666.jpg", &original);
    let mut same_size = original.clone();
    *same_size.last_mut().unwrap() ^= 0xff;
    test.write("d/same-size.jpg", &same_size);
    test.copy_fixture("images/normal2.jpg", "d/other.jpg");
    test.scan();
    let library = open_library(&test);
    let statuses = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&statuses);
    library
        .cleanup
        .set_listener(Box::new(move |status| recorded.lock().unwrap().push(status.clone())));
    let (plain, copy, uuid) = (
        test.id_of("a/IMG_1.jpg"),
        test.id_of("b/IMG_1 (2).jpg"),
        test.id_of("c/0a1b2c3d-1111-2222-3333-444455556666.jpg"),
    );

    assert_eq!(library.cleanup_status().unwrap(), CleanupStatus::default());
    let status = run(&library, CleanupTool::Duplicates, None);
    assert!(status.finished_at.duplicates.is_some() && status.finished_at.similar.is_none());
    assert_eq!(
        (status.running, status.stage, status.skipped_offline),
        (false, "idle", 0)
    );
    let seen = statuses.lock().unwrap().clone();
    assert!(seen.iter().any(|status| {
        status.running
            && status.tool == Some(CleanupTool::Duplicates)
            && status.stage == "hashing"
            && (status.total, status.total_bytes) == (4, 4 * original.len() as u64)
    }));

    let page = library.duplicate_groups(0, 10).unwrap();
    assert_eq!((page.total, page.wasted_bytes), (1, 2 * original.len() as i64));
    let group = &page.groups[0];
    let mut ids: Vec<i64> = group.assets.iter().map(|asset| asset.summary.id).collect();
    ids.sort_unstable();
    assert_eq!(ids, [plain, copy, uuid]);
    assert_eq!(
        (group.size, group.wasted_bytes),
        (original.len() as i64, page.wasted_bytes)
    );
    // Same picture and size everywhere: the plain name wins over the copy and the generated name.
    assert_eq!(group.suggested_keep_id, plain);
    assert_eq!(
        library.cleanup_select_extras(CleanupTool::Duplicates).unwrap(),
        [copy, uuid]
    );
    assert_eq!(group.assets[0].file_name, "IMG_1.jpg");
    assert!(group.assets[0].path.ends_with("/a/IMG_1.jpg"));
    assert!(library.duplicate_groups(1, 10).unwrap().groups.is_empty());

    // An album or a favorite outranks the name.
    test.db.create_album("Trip", &[uuid]).unwrap();
    assert_eq!(
        library.duplicate_groups(0, 10).unwrap().groups[0].suggested_keep_id,
        uuid
    );
    assert_eq!(
        library.duplicate_groups(0, 10).unwrap().groups[0]
            .assets
            .iter()
            .map(|a| a.in_albums)
            .sum::<i64>(),
        1
    );

    // Trashed assets leave their group, and a group of one is not listed; restoring brings it back.
    test.db.trash_assets(&[copy]).unwrap();
    let page = library.duplicate_groups(0, 10).unwrap();
    assert_eq!(
        (page.total, page.wasted_bytes, page.groups[0].assets.len()),
        (1, original.len() as i64, 2)
    );
    test.db.trash_assets(&[plain]).unwrap();
    let page = library.duplicate_groups(0, 10).unwrap();
    assert_eq!((page.total, page.wasted_bytes, page.groups.len()), (0, 0, 0));
    assert!(
        library
            .cleanup_select_extras(CleanupTool::Duplicates)
            .unwrap()
            .is_empty()
    );
    test.db.restore_assets(&[copy, plain]).unwrap();
    assert_eq!(library.duplicate_groups(0, 10).unwrap().groups[0].assets.len(), 3);

    // Hashes are kept: a second run finds the group without reading the files again.
    fs::remove_file(test.root.join("a/IMG_1.jpg")).unwrap();
    statuses.lock().unwrap().clear();
    run(&library, CleanupTool::Duplicates, None);
    assert!(statuses.lock().unwrap().iter().all(|status| status.total == 0));
    assert_eq!(library.duplicate_groups(0, 10).unwrap().groups[0].assets.len(), 3);
}

#[test]
fn offline_assets_are_skipped_and_counted() {
    let test = TestLibrary::new();
    let original = fixture("images/normal.jpg");
    test.write("a/IMG_1.jpg", &original);
    test.write("b/IMG_1.jpg", &original);
    test.write("c/IMG_1.jpg", &original);
    test.scan();
    let library = open_library(&test);
    let offline = test.id_of("c/IMG_1.jpg");
    set_column(&test.db, offline, "offline = 1");

    let status = run(&library, CleanupTool::Duplicates, None);
    assert_eq!(status.skipped_offline, 1);
    let page = library.duplicate_groups(0, 10).unwrap();
    assert_eq!(page.groups[0].assets.len(), 2);
    assert!(page.groups[0].assets.iter().all(|asset| asset.summary.id != offline));

    // An unplugged drive the index has not noticed yet counts as offline too.
    fs::rename(&test.root, test.dir.path().join("unplugged")).unwrap();
    for tool in [CleanupTool::Duplicates, CleanupTool::Similar, CleanupTool::Broken] {
        assert_eq!(run(&library, tool, None).skipped_offline, 3, "{tool:?}");
    }
    assert_eq!(library.duplicate_groups(0, 10).unwrap().total, 0);
}

#[test]
fn similar_pictures_are_grouped_from_thumbnails() {
    let test = TestLibrary::new();
    test.write("a/big.jpg", &pattern_jpeg(1, 800, 92));
    test.write("b/small.jpg", &pattern_jpeg(1, 480, 60));
    test.write("c/different.jpg", &pattern_jpeg(4, 800, 92));
    test.scan();
    let library = open_library(&test);
    let (big, small, different) = (
        test.id_of("a/big.jpg"),
        test.id_of("b/small.jpg"),
        test.id_of("c/different.jpg"),
    );
    let stored_hashes = || -> i64 {
        test.db
            .with(|conn| Ok(conn.query_row("SELECT count(*) FROM asset_phash", [], |row| row.get(0))?))
            .unwrap()
    };

    // No thumbnail is cached yet: they are made from the originals.
    let status = run(&library, CleanupTool::Similar, Some(Similarity::Normal));
    assert!(status.finished_at.similar.is_some());
    assert_eq!(stored_hashes(), 3);
    let page = library.similar_groups(0, 10).unwrap();
    assert_eq!(page.total, 1);
    let group = &page.groups[0];
    let mut ids: Vec<i64> = group.assets.iter().map(|asset| asset.asset.summary.id).collect();
    ids.sort_unstable();
    assert_eq!(ids, [big, small]);
    assert!(group.assets.iter().all(|asset| asset.distance <= 5));
    // The larger picture is the one to keep.
    assert_eq!(group.suggested_keep_id, big);
    assert_eq!(library.cleanup_select_extras(CleanupTool::Similar).unwrap(), [small]);
    let json = serde_json::to_value(group).unwrap();
    assert_eq!(json["suggestedKeepId"], big);
    assert!(json["assets"][0]["distance"].is_u64() && json["assets"][0]["fileName"].is_string());
    assert!(json["assets"][0]["id"].is_i64() && json["assets"][0]["inAlbums"].is_i64());

    // The next run hashes the thumbnails now in the cache, and only for pictures without a stored hash.
    test.db
        .with(|conn| Ok(conn.execute("DELETE FROM asset_phash WHERE asset_id = ?", [small])?))
        .unwrap();
    run(&library, CleanupTool::Similar, Some(Similarity::Loose));
    assert_eq!(stored_hashes(), 3);
    let page = library.similar_groups(0, 10).unwrap();
    assert_eq!((page.total, page.groups[0].assets.len()), (1, 2));
    assert!(
        page.groups[0]
            .assets
            .iter()
            .all(|asset| asset.asset.summary.id != different)
    );

    // A dismissed group stays hidden when the same pictures are grouped again, and comes back when the group
    // changes.
    let group_id = page.groups[0].id;
    library
        .cleanup_ignore_group(CleanupTool::Duplicates, group_id)
        .unwrap_err();
    library.cleanup_ignore_group(CleanupTool::Similar, group_id).unwrap();
    assert_eq!(library.similar_groups(0, 10).unwrap().total, 0);
    assert!(library.cleanup_select_extras(CleanupTool::Similar).unwrap().is_empty());
    run(&library, CleanupTool::Similar, Some(Similarity::Normal));
    assert_eq!(library.similar_groups(0, 10).unwrap().total, 0);
    ignored_groups_are_listed_and_come_back(&library, &page.groups[0]);
    test.write("d/small-again.jpg", &pattern_jpeg(1, 480, 75));
    test.scan();
    run(&library, CleanupTool::Similar, Some(Similarity::Normal));
    let page = library.similar_groups(0, 10).unwrap();
    assert_eq!((page.total, page.groups[0].assets.len()), (1, 3));

    // The last picture of a group cannot be trashed from here.
    let all: Vec<i64> = page.groups[0]
        .assets
        .iter()
        .map(|asset| asset.asset.summary.id)
        .collect();
    let error = library
        .cleanup_trash(CleanupTool::Similar, &all)
        .unwrap_err()
        .to_string();
    assert!(error.contains("ít nhất một ảnh"), "{error}");
    assert_eq!(library.similar_groups(0, 10).unwrap().groups[0].assets.len(), 3);
    library.cleanup_trash(CleanupTool::Similar, &all[1..]).unwrap();
    assert_eq!(library.similar_groups(0, 10).unwrap().total, 0);
    test.db.restore_assets(&all).unwrap();

    test.db.trash_assets(&[small]).unwrap();
    run(&library, CleanupTool::Similar, Some(Similarity::Normal));
    assert_eq!(library.similar_groups(0, 10).unwrap().groups[0].assets.len(), 2);
}

#[test]
fn broken_pictures_find_their_good_copies() {
    let test = TestLibrary::new();
    let good = fixture("images/normal.jpg");
    let garbage = |len: usize| -> Vec<u8> { (0..len).map(|i| (i * 31 % 251) as u8).collect() };
    // Cut in the middle of its header, and three files that never were pictures.
    test.write("a/cut.jpg", &good[..200]);
    test.write("a/IMG_2.jpg", &garbage(good.len()));
    test.write("a/IMG_3.jpg", &garbage(500));
    test.write("a/x9.jpg", &garbage(fixture("images/rotated.jpg").len()));
    test.write("b/IMG_2.jpg", &good);
    test.copy_fixture("images/normal2.jpg", "b/IMG_3 (2).jpg");
    test.copy_fixture("images/rotated.jpg", "b/rotated.jpg");
    test.scan();
    let library = open_library(&test);
    library.pregenerate_thumbs().unwrap();

    let status = run(&library, CleanupTool::Broken, None);
    assert!(status.finished_at.broken.is_some());
    let page = library.broken_items(0, 10, None).unwrap();
    assert_eq!((page.total, page.with_good_copy, page.items.len()), (4, 3, 4));
    assert!(
        page.items
            .iter()
            .all(|item| item.asset.summary.broken && !item.error.is_empty())
    );
    let copy_of = |name: &str| {
        let item = page.items.iter().find(|item| item.asset.file_name == name).unwrap();
        item.good_copy.clone()
    };
    let same = copy_of("IMG_2.jpg").unwrap();
    assert_eq!((same.matched_by, same.reliable), (MatchedBy::NameAndSize, true));
    assert_eq!(same.asset_id, Some(test.id_of("b/IMG_2.jpg")));
    assert!(same.path.ends_with("/b/IMG_2.jpg"));
    let named = copy_of("IMG_3.jpg").unwrap();
    assert_eq!((named.matched_by, named.reliable), (MatchedBy::Name, true));
    assert_eq!(named.asset_id, Some(test.id_of("b/IMG_3 (2).jpg")));
    let sized = copy_of("x9.jpg").unwrap();
    assert_eq!((sized.matched_by, sized.reliable), (MatchedBy::Size, false));
    assert_eq!(copy_of("cut.jpg"), None);
    // With a good copy first.
    assert_eq!(page.items[3].asset.file_name, "cut.jpg");
    assert_eq!(library.broken_items(3, 10, None).unwrap().items.len(), 1);
    assert_eq!(
        library.cleanup_select_extras(CleanupTool::Broken).unwrap(),
        [test.id_of("a/IMG_2.jpg"), test.id_of("a/IMG_3.jpg")]
    );
    let with = library.broken_items(0, 10, Some(BrokenFilter::WithGoodCopy)).unwrap();
    assert_eq!((with.total, with.with_good_copy, with.items.len()), (4, 3, 3));
    let without = library
        .broken_items(0, 10, Some(BrokenFilter::WithoutGoodCopy))
        .unwrap();
    assert_eq!(
        without
            .items
            .iter()
            .map(|item| item.asset.file_name.as_str())
            .collect::<Vec<_>>(),
        ["cut.jpg"]
    );
    let json = serde_json::to_value(&page.items[0]).unwrap();
    assert!(json["asset"]["id"].is_i64() && json["goodCopy"]["matchedBy"].is_string());

    // A trashed good copy is no good copy; a trashed broken picture is not listed.
    test.db.trash_assets(&[test.id_of("b/IMG_2.jpg")]).unwrap();
    let page = library.broken_items(0, 10, None).unwrap();
    assert_eq!((page.total, page.with_good_copy), (4, 2));
    test.db.trash_assets(&[test.id_of("a/cut.jpg")]).unwrap();
    assert_eq!(library.broken_items(0, 10, None).unwrap().total, 3);
}

#[test]
fn one_cleanup_job_at_a_time_and_it_can_be_stopped() {
    let test = TestLibrary::new();
    let library = open_library(&test);
    assert!(
        library
            .cleanup_start(CleanupTool::Organize, CleanupOptions::default())
            .unwrap_err()
            .to_string()
            .contains("xem trước")
    );
    library.begin_cleanup(CleanupTool::Similar, "hashing").unwrap();
    let error = library
        .cleanup_start(CleanupTool::Duplicates, CleanupOptions::default())
        .unwrap_err();
    assert!(error.to_string().contains("công cụ dọn dẹp khác"), "{error}");
    library.cleanup.request_stop();
    assert!(library.cleanup.stopping());
    // A stopped job leaves no "finished at".
    library.end_cleanup(CleanupTool::Similar, &Ok(()), true);
    let status = library.cleanup_status().unwrap();
    assert!(!status.running && status.stopped && status.finished_at.similar.is_none());
    assert_eq!(status.last_error, None);
    run(&library, CleanupTool::Duplicates, None);
}

/// With one similar group dismissed (`dismissed`, as it was listed before): it is listed as ignored in the shape
/// of the group list, survives a new run, and un-ignoring brings it back for good. Leaves it dismissed again.
fn ignored_groups_are_listed_and_come_back(library: &Arc<Library>, dismissed: &SimilarGroup) {
    use crate::cleanup::types::IgnoredGroups;

    let ignored_similar = || match library.cleanup_ignored_groups(CleanupTool::Similar).unwrap() {
        IgnoredGroups::Similar(page) => page,
        IgnoredGroups::Duplicates(_) => panic!("asked for similar groups"),
    };
    let page = ignored_similar();
    assert_eq!(page.total, 1);
    assert_eq!(page.groups[0].assets, dismissed.assets);
    assert_eq!(page.groups[0].suggested_keep_id, dismissed.suggested_keep_id);
    let json = serde_json::to_value(library.cleanup_ignored_groups(CleanupTool::Similar).unwrap()).unwrap();
    assert_eq!(json["total"], 1);
    assert!(json["groups"][0]["assets"][0]["distance"].is_i64() && json.get("wastedBytes").is_none());
    let duplicates = serde_json::to_value(library.cleanup_ignored_groups(CleanupTool::Duplicates).unwrap()).unwrap();
    assert_eq!(
        (&duplicates["total"], &duplicates["wastedBytes"]),
        (&0.into(), &0.into())
    );
    library.cleanup_ignored_groups(CleanupTool::Broken).unwrap_err();

    // Only a group of that tool can be brought back.
    let group_id = page.groups[0].id;
    library
        .cleanup_unignore_group(CleanupTool::Duplicates, group_id)
        .unwrap_err();
    library
        .cleanup_unignore_group(CleanupTool::Similar, group_id + 1000)
        .unwrap_err();
    library.cleanup_unignore_group(CleanupTool::Similar, group_id).unwrap();
    assert_eq!(ignored_similar().total, 0);
    let listed = library.similar_groups(0, 10).unwrap();
    assert_eq!((listed.total, listed.groups[0].id), (1, group_id));

    // It stays listed after the next run, which rebuilds the groups from scratch.
    run(library, CleanupTool::Similar, Some(Similarity::Normal));
    let listed = library.similar_groups(0, 10).unwrap();
    assert_eq!(listed.total, 1);
    assert_eq!(ignored_similar().total, 0);

    library
        .cleanup_ignore_group(CleanupTool::Similar, listed.groups[0].id)
        .unwrap();
    assert_eq!(
        (ignored_similar().total, library.similar_groups(0, 10).unwrap().total),
        (1, 0)
    );
    // A trashed member takes the group out of the ignored list too: one picture is not a group.
    let member = dismissed.assets[0].asset.summary.id;
    library.db.trash_assets(&[member]).unwrap();
    assert_eq!(ignored_similar().total, 0);
    library.db.restore_assets(&[member]).unwrap();
    assert_eq!(ignored_similar().total, 1);
}
