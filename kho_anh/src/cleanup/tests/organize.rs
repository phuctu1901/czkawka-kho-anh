use std::{fs, path::Path, sync::atomic::Ordering};

use super::{fixture, open_library, set_column, wait_until_idle};
use crate::{
    cleanup::types::{OrganizeLayout, OrganizeOptions, OrganizePlan},
    media::Variant,
    scan::tests::{TestLibrary, jpeg_with_exif},
};

const UNDATED: &str = "Chưa rõ ngày";

fn options(layout: OrganizeLayout, include_videos: bool) -> OrganizeOptions {
    OrganizeOptions {
        layout,
        root: None,
        undated_folder: UNDATED.to_string(),
        include_videos,
    }
}

fn path_of(test: &TestLibrary, id: i64) -> String {
    let path = test.db.asset_detail(id).unwrap().path;
    path.strip_prefix(&format!("{}/", test.root.display()))
        .unwrap()
        .to_string()
}

fn exists(test: &TestLibrary, relative: &str) -> bool {
    test.root.join(relative).is_file()
}

#[test]
fn organize_moves_files_keeps_rows_and_can_be_undone() {
    let test = TestLibrary::new();
    let picture = fixture("images/normal.jpg");
    test.write("inbox/IMG_20210704_090807.jpg", &picture);
    test.write("inbox/exif.jpg", &jpeg_with_exif());
    test.copy_fixture("images/normal2.jpg", "other/IMG_20210704_090807.jpg");
    test.write("2021/07/IMG_20210705_101010.jpg", &picture);
    test.write("dup/IMG_20210705_101010.jpg", &picture);
    test.copy_fixture("images/rotated.jpg", "misc/noname.jpg");
    test.copy_fixture("heic/small.heic", "inbox/IMG_20220101_000000.heic");
    test.write("inbox/IMG_20220101_000000.mov", b"the moving half of a Live Photo");
    test.write("inbox/VID_20200202_101010.mp4", b"a video that stays");
    test.write("inbox/IMG_20190101_000000.jpg", &fixture("images/normal2.jpg"));
    test.write("inbox/IMG_20180101_000000.jpg", &fixture("images/rotated.jpg"));
    test.scan();
    let library = open_library(&test);
    library.pregenerate_thumbs().unwrap();
    let id = |relative: &str| test.id_of(relative);
    let named = id("inbox/IMG_20210704_090807.jpg");
    let exif = id("inbox/exif.jpg");
    let clash = id("other/IMG_20210704_090807.jpg");
    let in_place = id("2021/07/IMG_20210705_101010.jpg");
    let twin = id("dup/IMG_20210705_101010.jpg");
    let undated = id("misc/noname.jpg");
    let live = id("inbox/IMG_20220101_000000.heic");
    let live_video = id("inbox/IMG_20220101_000000.mov");
    let video = id("inbox/VID_20200202_101010.mp4");
    let offline = id("inbox/IMG_20190101_000000.jpg");
    let trashed = id("inbox/IMG_20180101_000000.jpg");
    set_column(&test.db, offline, "offline = 1");
    test.db.trash_assets(&[trashed]).unwrap();
    test.db.set_favorite(&[named], true).unwrap();
    let album = test.db.create_album("Hè", &[named, live]).unwrap();
    assert_eq!(
        test.db.asset_detail(live).unwrap().summary.live_photo_video_id,
        Some(live_video)
    );
    let thumb_before = library
        .cache
        .rendition_path(&test.db.asset_file(named).unwrap(), Variant::Thumb);
    assert!(thumb_before.is_file());

    assert!(
        library
            .organize_apply()
            .unwrap_err()
            .to_string()
            .contains("Chưa có kế hoạch")
    );
    assert_eq!(library.organize_last_plan().unwrap(), None);
    library
        .organize_plan(&options(OrganizeLayout::YearMonth, false))
        .unwrap();
    let bad_folder = OrganizeOptions {
        undated_folder: "../out".to_string(),
        ..options(OrganizeLayout::YearMonth, false)
    };
    assert!(
        library
            .organize_plan(&bad_folder)
            .unwrap_err()
            .to_string()
            .contains("không hợp lệ")
    );
    let foreign_root = OrganizeOptions {
        root: Some("/somewhere/else".to_string()),
        ..options(OrganizeLayout::YearMonth, false)
    };
    assert!(
        library
            .organize_plan(&foreign_root)
            .unwrap_err()
            .to_string()
            .contains("thư mục thư viện")
    );

    // Planning touches nothing. The twin has the same size as the file holding its name, but no hash is known
    // yet, so it is planned with a numbered name and compared when the plan is applied.
    let plan = library
        .organize_plan(&options(OrganizeLayout::YearMonth, false))
        .unwrap();
    assert_eq!(
        plan,
        OrganizePlan {
            to_move: 7,
            already_in_place: 1,
            undated: 1,
            conflicts_renamed: 2,
            bytes: plan.bytes,
            identical_skipped: 0,
        }
    );
    assert!(exists(&test, "inbox/exif.jpg") && !test.root.join(".photo-organizer").exists());
    // The plan is remembered by its options and follows the index: a newly opened app shows it again.
    let reopened = open_library(&test);
    let last = reopened.organize_last_plan().unwrap().unwrap();
    assert_eq!((last.plan, last.options.undated_folder.as_str()), (plan, UNDATED));
    assert_eq!(reopened.organize_plan_items(0, 100).len(), 7);
    drop(reopened);
    let items = library.organize_plan_items(0, 100);
    assert_eq!(items.len(), 7);
    assert_eq!(library.organize_plan_items(5, 100).len(), 2);
    let target = |asset: i64| {
        let item = items.iter().find(|item| item.id == asset).unwrap();
        item.to
            .strip_prefix(&format!("{}/", test.root.display()))
            .unwrap()
            .to_string()
    };
    assert_eq!(target(named), "2021/07/IMG_20210704_090807.jpg");
    assert_eq!(target(clash), "2021/07/IMG_20210704_090807 (2).jpg");
    assert_eq!(target(exif), "2021/07/exif.jpg");
    assert_eq!(target(twin), "2021/07/IMG_20210705_101010 (2).jpg");
    assert_eq!(target(undated), format!("{UNDATED}/noname.jpg"));
    assert_eq!(target(live), "2022/01/IMG_20220101_000000.heic");
    assert_eq!(target(live_video), "2022/01/IMG_20220101_000000.mov");
    assert_eq!(
        items
            .iter()
            .find(|item| item.id == exif)
            .unwrap()
            .date_source
            .as_deref(),
        Some("exif")
    );
    assert!(
        items
            .iter()
            .all(|item| ![video, offline, trashed, in_place].contains(&item.id))
    );

    // Not while a scan runs.
    library.running.store(true, Ordering::Release);
    assert!(
        library
            .organize_apply()
            .unwrap_err()
            .to_string()
            .contains("Đang quét thư viện")
    );
    library.running.store(false, Ordering::Release);
    assert!(!library.cleanup_status().unwrap().running);

    library.organize_apply().unwrap();
    let status = wait_until_idle(&library);
    assert_eq!(status.errors, Vec::<String>::new());
    assert!(status.finished_at.organize.is_some() && !status.stopped && status.last_error.is_none());
    assert!(!library.cleanup.organizing());
    assert_eq!(library.organize_last_plan().unwrap(), None);

    assert_eq!(path_of(&test, named), "2021/07/IMG_20210704_090807.jpg");
    assert_eq!(path_of(&test, clash), "2021/07/IMG_20210704_090807 (2).jpg");
    assert_eq!(path_of(&test, exif), "2021/07/exif.jpg");
    assert_eq!(path_of(&test, undated), format!("{UNDATED}/noname.jpg"));
    assert_eq!(path_of(&test, live), "2022/01/IMG_20220101_000000.heic");
    assert_eq!(path_of(&test, live_video), "2022/01/IMG_20220101_000000.mov");
    // The identical copy stays, and so do the video, the offline and the trashed file.
    assert_eq!(path_of(&test, twin), "dup/IMG_20210705_101010.jpg");
    assert_eq!(path_of(&test, video), "inbox/VID_20200202_101010.mp4");
    assert_eq!(path_of(&test, offline), "inbox/IMG_20190101_000000.jpg");
    assert_eq!(path_of(&test, trashed), "inbox/IMG_20180101_000000.jpg");
    for asset in [
        named, clash, exif, undated, live, live_video, twin, video, offline, trashed, in_place,
    ] {
        assert!(exists(&test, &path_of(&test, asset)), "{}", path_of(&test, asset));
    }
    assert!(!exists(&test, "inbox/exif.jpg") && !exists(&test, "other/IMG_20210704_090807.jpg"));
    assert_eq!(
        fs::read(test.root.join("2021/07/IMG_20210704_090807.jpg")).unwrap(),
        picture
    );

    // Everything attached to the rows survived, and the cached thumbnail is still the one in use.
    let detail = test.db.asset_detail(named).unwrap();
    assert!(detail.summary.favorite);
    assert_eq!(detail.albums.iter().map(|a| a.id).collect::<Vec<_>>(), [album.id]);
    assert_eq!(detail.file_name, "IMG_20210704_090807.jpg");
    assert_eq!(
        library
            .cache
            .rendition_path(&test.db.asset_file(named).unwrap(), Variant::Thumb),
        thumb_before
    );
    assert_eq!(
        test.db.asset_detail(live).unwrap().summary.live_photo_video_id,
        Some(live_video)
    );
    assert_eq!(
        library
            .search("2021 07 exif", 10)
            .unwrap()
            .iter()
            .map(|a| a.id)
            .collect::<Vec<_>>(),
        [exif]
    );
    // A scan agrees with the index: nothing new, nothing gone, the pair still a pair.
    set_column(&test.db, offline, "offline = 0");
    let summary = test.scan();
    assert_eq!((summary.added_or_changed, summary.removed), (0, 0));
    assert_eq!(test.id_of("2021/07/exif.jpg"), exif);
    assert_eq!(
        test.db.asset_detail(live).unwrap().summary.live_photo_video_id,
        Some(live_video)
    );

    let history = library.organize_history().unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(
        (history[0].moved, history[0].undone, history[0].root.as_str()),
        (6, false, test.root.to_str().unwrap())
    );
    assert!(history[0].started_at.starts_with("20") && history[0].started_at.len() == 19);
    assert!(Path::new(&history[0].root).join(".photo-organizer").is_dir());

    assert!(
        library
            .organize_undo(1)
            .unwrap_err()
            .to_string()
            .contains("lần sắp xếp #1")
    );
    let undone = library.organize_undo(history[0].id).unwrap();
    assert_eq!((undone.moved, undone.errors), (6, Vec::new()));
    assert_eq!(path_of(&test, named), "inbox/IMG_20210704_090807.jpg");
    assert_eq!(path_of(&test, clash), "other/IMG_20210704_090807.jpg");
    assert_eq!(path_of(&test, live_video), "inbox/IMG_20220101_000000.mov");
    assert_eq!(path_of(&test, undated), "misc/noname.jpg");
    assert!(exists(&test, "inbox/exif.jpg") && exists(&test, "misc/noname.jpg"));
    assert!(!test.root.join("2022").exists() && !test.root.join(UNDATED).exists());
    assert!(exists(&test, "2021/07/IMG_20210705_101010.jpg"));
    assert!(test.db.asset_detail(named).unwrap().summary.favorite);
    let history = library.organize_history().unwrap();
    assert!(history[0].undone);
    library.organize_undo(history[0].id).unwrap_err();
    let summary = test.scan();
    assert_eq!((summary.added_or_changed, summary.removed), (0, 0));
    assert!(!library.cleanup_status().unwrap().running);
}

#[test]
fn known_identical_content_is_left_alone_and_layouts_differ() {
    let test = TestLibrary::new();
    let picture = fixture("images/normal.jpg");
    test.write("2021/07/04/IMG_20210704_090807.jpg", &picture);
    test.write("dup/IMG_20210704_090807.jpg", &picture);
    test.write("Hà Giang 2015/scan.jpg", &fixture("images/normal2.jpg"));
    test.write("clips/VID_20200202_101010.mp4", b"a video");
    test.scan();
    let library = open_library(&test);
    let hash = blake3_hex(&picture);
    let root = test.root.to_str().unwrap();
    let hashes = ["2021/07/04", "dup"].map(|folder| (format!("{root}/{folder}/IMG_20210704_090807.jpg"), hash.clone()));
    test.db.set_blake3(&hashes).unwrap();

    let plan = library
        .organize_plan(&options(OrganizeLayout::YearMonthDay, true))
        .unwrap();
    assert_eq!((plan.to_move, plan.already_in_place, plan.identical_skipped), (2, 1, 1));
    assert_eq!((plan.undated, plan.conflicts_renamed), (0, 0));
    let targets: Vec<String> = library
        .organize_plan_items(0, 10)
        .into_iter()
        .map(|item| item.to.strip_prefix(&format!("{root}/")).unwrap().to_string())
        .collect();
    // A year from a folder name has no month: the file goes to the year folder.
    assert_eq!(targets, ["2015/scan.jpg", "2020/02/02/VID_20200202_101010.mp4"]);

    let by_year = library.organize_plan(&options(OrganizeLayout::Year, true)).unwrap();
    assert_eq!((by_year.to_move, by_year.already_in_place), (4, 0));
    let targets: Vec<String> = library
        .organize_plan_items(0, 10)
        .into_iter()
        .map(|item| item.to.strip_prefix(&format!("{root}/")).unwrap().to_string())
        .collect();
    assert_eq!(
        targets,
        [
            "2021/IMG_20210704_090807.jpg",
            "2015/scan.jpg",
            "2020/VID_20200202_101010.mp4",
            "2021/IMG_20210704_090807 (2).jpg"
        ]
    );
}

#[test]
fn nothing_else_touches_the_library_while_it_is_organized() {
    let test = TestLibrary::new();
    test.copy_fixture("images/normal.jpg", "inbox/IMG_20210704_090807.jpg");
    test.scan();
    let library = open_library(&test);
    library.begin_organize("moving").unwrap();
    assert!(library.cleanup.organizing());

    library.start_index();
    assert!(!library.running.load(Ordering::Acquire));
    library.start_ml();
    assert!(!library.ml.is_running());
    let error = library.start_import("phone".to_string(), None).unwrap_err().to_string();
    assert!(error.contains("iPhone") || error.contains("sắp xếp"), "{error}");
    assert!(!library.phone.is_running());
    library.organize_plan(&options(OrganizeLayout::Year, true)).unwrap();
    let error = library.organize_apply().unwrap_err().to_string();
    assert!(error.contains("công cụ dọn dẹp khác"), "{error}");

    library.end_cleanup(crate::cleanup::types::CleanupTool::Organize, &Ok(()), false);
    assert!(!library.cleanup.organizing());
    library.organize_apply().unwrap();
    wait_until_idle(&library);
    assert!(test.root.join("2021/IMG_20210704_090807.jpg").is_file());
}

fn blake3_hex(bytes: &[u8]) -> String {
    use std::sync::{Arc, atomic::AtomicU64};

    use czkawka_core::{
        common::model::HashType,
        tools::duplicate::{DuplicateEntry, hash_calculation},
    };

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("file");
    fs::write(&path, bytes).unwrap();
    let entry = DuplicateEntry {
        path,
        size: bytes.len() as u64,
        ..DuplicateEntry::default()
    };
    let mut buffer = vec![0; 4096];
    hash_calculation(
        &mut buffer,
        &entry,
        HashType::Blake3,
        &Arc::new(AtomicU64::new(0)),
        &Arc::default(),
    )
    .unwrap()
    .unwrap()
}
