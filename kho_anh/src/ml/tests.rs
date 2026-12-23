use std::path::{Path, PathBuf};

use kho_anh_ml::{Backend, FaceAssignment};

use super::{CLIP_MODEL, MlEngine, lock, top_k};
use crate::{
    db::{FaceRecord, MlResult},
    library::Library,
    scan::tests::TestLibrary,
};

fn open_library(test: &TestLibrary, models: &Path) -> Library {
    let ml = MlEngine::new(models.to_path_buf(), Backend::Cpu);
    Library::open_with(&test.dir.path().join("data"), &test.dir.path().join("cache"), ml).unwrap()
}

fn unit(seed: usize, dim: usize) -> Vec<f32> {
    let mut v = vec![0.0; dim];
    v[seed % dim] = 1.0;
    v
}

fn face(direction: &[f32], score: f32) -> FaceRecord {
    FaceRecord {
        bbox: [10.0, 10.0, 50.0, 60.0],
        score,
        embedding: direction.to_vec(),
    }
}

fn two_pictures(test: &TestLibrary) -> (i64, i64) {
    test.copy_fixture("images/normal.jpg", "a.jpg");
    test.copy_fixture("images/normal.jpg", "b.jpg");
    test.scan();
    (test.id_of("a.jpg"), test.id_of("b.jpg"))
}

#[test]
fn results_are_stored_per_model_and_counted() {
    let test = TestLibrary::new();
    let (a, b) = two_pictures(&test);
    assert_eq!(test.db.ml_pending(CLIP_MODEL).unwrap().len(), 2);

    let result = MlResult {
        asset_id: a,
        clip: Some(vec![0.25, -1.5, 3.0]),
        faces: Some(vec![face(&[1.0, 0.0], 0.9)]),
    };
    test.db.store_ml_results(CLIP_MODEL, &[result]).unwrap();
    let pending = test.db.ml_pending(CLIP_MODEL).unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].file.id, b);
    assert!(pending[0].needs_clip && pending[0].needs_faces);

    let counts = test.db.ml_counts(CLIP_MODEL).unwrap();
    assert_eq!((counts.clip_done, counts.faces_done, counts.total), (1, 1, 2));
    assert_eq!(
        test.db.clip_vectors(CLIP_MODEL).unwrap(),
        (vec![a], vec![0.25, -1.5, 3.0])
    );

    // Another model means the picture needs a new embedding but keeps its faces.
    let other = test.db.ml_pending("another-model").unwrap();
    let job = other.iter().find(|job| job.file.id == a).unwrap();
    assert!(job.needs_clip && !job.needs_faces);
    assert_eq!(test.db.ml_counts("another-model").unwrap().clip_done, 0);

    // Re-analysing replaces faces instead of adding to them.
    let again = MlResult {
        asset_id: a,
        clip: None,
        faces: Some(vec![face(&[0.0, 1.0], 0.8), face(&[1.0, 0.0], 0.7)]),
    };
    test.db.store_ml_results(CLIP_MODEL, &[again]).unwrap();
    assert_eq!(test.db.unassigned_faces().unwrap().len(), 2);
}

#[test]
fn clustering_creates_people_and_assigns_later_faces() {
    let test = TestLibrary::new();
    let (a, b) = two_pictures(&test);
    let library = open_library(&test, &test.dir.path().join("no-models"));
    let x = unit(0, 8);
    let y = unit(1, 8);
    let results = [
        MlResult {
            asset_id: a,
            clip: None,
            faces: Some(vec![face(&x, 0.8), face(&x, 0.95), face(&y, 0.9)]),
        },
        MlResult {
            asset_id: b,
            clip: None,
            faces: Some(vec![face(&x, 0.85)]),
        },
    ];
    test.db.store_ml_results(CLIP_MODEL, &results).unwrap();
    library.cluster_faces().unwrap();

    let people = test.db.list_people(false).unwrap();
    assert_eq!(people.len(), 1);
    assert_eq!(people[0].face_count, 3);
    let cover = test.db.face_crop(people[0].cover_face_id).unwrap();
    assert_eq!(cover.asset_id, a, "cover is the most confident face");
    // The lone face waits for more faces of the same person.
    assert_eq!(test.db.unassigned_faces().unwrap().len(), 1);

    // A new face close to the person joins it on the next round.
    let later = MlResult {
        asset_id: b,
        clip: None,
        faces: Some(vec![face(&x, 0.85), face(&x, 0.75)]),
    };
    test.db.store_ml_results(CLIP_MODEL, &[later]).unwrap();
    library.cluster_faces().unwrap();
    let people = test.db.list_people(false).unwrap();
    assert_eq!(people.len(), 1);
    assert_eq!(people[0].face_count, 4);
}

#[test]
fn assignments_pick_highest_score_cover_per_new_cluster() {
    let test = TestLibrary::new();
    let (a, _) = two_pictures(&test);
    let faces = vec![face(&[1.0], 0.7), face(&[1.0], 0.99), face(&[1.0], 0.8)];
    test.db
        .store_ml_results(
            CLIP_MODEL,
            &[MlResult {
                asset_id: a,
                clip: None,
                faces: Some(faces),
            }],
        )
        .unwrap();
    let ids: Vec<(i64, f32)> = test
        .db
        .unassigned_faces()
        .unwrap()
        .into_iter()
        .map(|(id, s, _)| (id, s))
        .collect();
    let assignments = [
        FaceAssignment::NewCluster(0),
        FaceAssignment::NewCluster(0),
        FaceAssignment::Unassigned,
    ];
    assert_eq!(test.db.apply_face_assignments(&ids, &assignments).unwrap(), 1);
    let people = test.db.list_people(true).unwrap();
    assert_eq!(people[0].cover_face_id, ids[1].0);
    assert_eq!(people[0].face_count, 2);
}

#[test]
fn search_falls_back_to_text_without_models() {
    let test = TestLibrary::new();
    test.copy_fixture("images/normal.jpg", "Đà Lạt/hoa.jpg");
    test.copy_fixture("images/normal.jpg", "Huế/song.jpg");
    test.scan();
    let library = open_library(&test, &test.dir.path().join("no-models"));
    let found = library.search("da lat", 50).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].id, test.id_of("Đà Lạt/hoa.jpg"));

    let status = library.ml.status(&test.db).unwrap();
    assert!(!status.models_ready && !status.running && !status.downloading);
    assert_eq!(status.total, 2);
    assert!(status.total_bytes > 1_000_000_000);
}

#[test]
fn top_k_keeps_best_scores_in_order() {
    let ranked = vec![(1, 0.1), (2, 0.9), (3, 0.5), (4, 0.7)];
    assert_eq!(top_k(ranked.clone(), 2), vec![(2, 0.9), (4, 0.7)]);
    assert_eq!(top_k(ranked, 10).len(), 4);
    assert!(top_k(Vec::new(), 3).is_empty());
}

/// A models folder whose files have the right sizes and no content: "ready" as far as the app can tell, and
/// an error as soon as anything tries to load one.
fn hollow_models(test: &TestLibrary) -> PathBuf {
    let dir = test.dir.path().join("hollow-models");
    for file in kho_anh_ml::ModelStore::new(dir.clone()).missing_files() {
        let path = dir.join(&file.model).join(&file.path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::File::create(&path).unwrap().set_len(file.size).unwrap();
    }
    dir
}

/// The image models take minutes to load on `CoreML`: a start of the app with nothing new must not touch them.
#[test]
fn models_are_loaded_only_when_there_is_something_to_analyse() {
    let test = TestLibrary::new();
    let (a, b) = two_pictures(&test);
    let library = open_library(&test, &hollow_models(&test));
    assert!(library.ml.models_ready());
    let done = |asset_id| MlResult {
        asset_id,
        clip: Some(vec![1.0, 0.0]),
        faces: Some(Vec::new()),
    };
    test.db.store_ml_results(CLIP_MODEL, &[done(a), done(b)]).unwrap();

    library.run_ml().unwrap();
    assert!(lock(&library.ml.clip).is_none() && lock(&library.ml.faces).is_none());
    assert!(!library.ml.status(&test.db).unwrap().preparing);

    // One picture without results: now the models are wanted, and the hollow files cannot be loaded.
    test.copy_fixture("images/normal.jpg", "new.jpg");
    test.scan();
    assert!(library.run_ml().is_err());
}

/// How long the first smart search of a session takes with the real models: only the text model is loaded.
#[test]
#[cfg_attr(not(kho_anh_ml_models), ignore = "needs KHO_ANH_ML_MODELS")]
#[expect(clippy::print_stderr, reason = "timings for the report")]
fn the_first_search_loads_only_the_text_model() {
    let test = TestLibrary::new();
    let (a, _) = two_pictures(&test);
    let library = open_library(&test, &models_dir());
    let dim = 768;
    let stored = MlResult {
        asset_id: a,
        clip: Some(unit(1, dim)),
        faces: Some(Vec::new()),
    };
    test.db.store_ml_results(CLIP_MODEL, &[stored]).unwrap();
    let started = std::time::Instant::now();
    let found = library.search("bãi biển lúc hoàng hôn", 10).unwrap();
    let first = started.elapsed();
    let started = std::time::Instant::now();
    library.search("con mèo", 10).unwrap();
    eprintln!("first search {first:?}, next search {:?}", started.elapsed());
    assert_eq!(found.len(), 1);
    assert!(lock(&library.ml.clip).is_some(), "smart search ran");
    assert!(first < std::time::Duration::from_secs(20), "{first:?}");
}

fn models_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("KHO_ANH_ML_MODELS").expect("KHO_ANH_ML_MODELS points at downloaded models"))
}

fn images_dir() -> PathBuf {
    PathBuf::from(
        std::env::var_os("KHO_ANH_ML_IMAGES")
            .expect("KHO_ANH_ML_IMAGES points at test photos (beach, cat, obama_1..3)"),
    )
}

/// Full job on real photos: embeddings for all, Obama's three portraits become one person, face boxes are in
/// full-size pixels, smart search finds the scene, `/face/<id>` serves a crop.
#[test]
#[cfg_attr(not(kho_anh_ml_models), ignore = "needs KHO_ANH_ML_MODELS and KHO_ANH_ML_IMAGES")]
#[expect(clippy::print_stderr, reason = "throughput and cluster sizes for the report")]
fn analyses_real_photos() {
    let test = TestLibrary::new();
    let images = images_dir();
    let mut names: Vec<String> = std::fs::read_dir(&images)
        .unwrap()
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.ends_with(".jpg"))
        .collect();
    names.sort();
    for name in &names {
        std::fs::copy(images.join(name), test.root.join(name)).unwrap();
    }
    test.scan();
    let library = open_library(&test, &models_dir());
    assert!(library.ml.models_ready());

    let started = std::time::Instant::now();
    library.run_ml().unwrap();
    let elapsed = started.elapsed();
    eprintln!("{} photos analysed in {elapsed:?}", names.len());

    let status = library.ml.status(&test.db).unwrap();
    assert_eq!(status.total, names.len() as i64);
    assert_eq!((status.clip_done, status.faces_done), (status.total, status.total));
    assert!(test.db.ml_pending(CLIP_MODEL).unwrap().is_empty());

    let obama: Vec<i64> = ["obama_1.jpg", "obama_2.jpg", "obama_3.jpg"]
        .iter()
        .map(|n| test.id_of(n))
        .collect();
    let people = test.db.list_people(false).unwrap();
    let person = people
        .iter()
        .find(|p| {
            let detail = |id: i64| test.db.asset_detail(id).unwrap().people.iter().any(|ap| ap.id == p.id);
            obama.iter().all(|&id| detail(id))
        })
        .expect("one person holds all three Obama portraits");
    eprintln!("people: {:?}", people.iter().map(|p| p.face_count).collect::<Vec<_>>());

    // obama_3 is 1280x1742, decoded at 1440 px long side: boxes must be scaled back to full size.
    let crop = test.db.face_crop(person.cover_face_id).unwrap();
    let file = test.db.asset_file(crop.asset_id).unwrap();
    let [x1, y1, x2, y2] = crop.bbox;
    assert!(x1 >= 0.0 && y1 >= 0.0 && x2 <= file.width as f32 + 1.0 && y2 <= file.height as f32 + 1.0);
    let (full, _) = crate::media::decode_rgb(&file, 4096).unwrap();
    let analyzer =
        kho_anh_ml::FaceAnalyzer::load_with(&kho_anh_ml::ModelStore::new(models_dir()), Backend::Cpu).unwrap();
    let direct = analyzer
        .analyze(kho_anh_ml::RgbImage {
            width: full.width(),
            height: full.height(),
            data: full.as_u8().unwrap(),
        })
        .unwrap();
    let tolerance = file.width as f32 * 0.03;
    assert!(
        direct
            .iter()
            .any(|f| f.bbox.iter().zip(crop.bbox).all(|(a, b)| (a - b).abs() < tolerance)),
        "stored box {:?} matches a full-size detection {:?}",
        crop.bbox,
        direct.iter().map(|f| f.bbox).collect::<Vec<_>>()
    );

    for (query, expected) in [
        ("bãi biển", "beach.jpg"),
        ("con mèo", "cat.jpg"),
        ("a dog", "x_dog.jpg"),
        ("bát phở", "pho.jpg"),
    ] {
        let found = library.search(query, 3).unwrap();
        assert_eq!(found.first().map(|a| a.id), Some(test.id_of(expected)), "query {query}");
    }
    // Trashed pictures never come back from search.
    test.db.trash_assets(&[test.id_of("beach.jpg")]).unwrap();
    let found = library.search("bãi biển", 30).unwrap();
    assert!(found.iter().all(|a| a.id != test.id_of("beach.jpg")));

    let response = crate::protocol::handle(
        &library,
        &tauri::http::Request::builder()
            .uri(format!("kho://localhost/face/{}", crop.face_id))
            .body(Vec::new())
            .unwrap(),
    );
    assert_eq!(response.status(), tauri::http::StatusCode::OK);

    // A second run has nothing left to do.
    let started = std::time::Instant::now();
    library.run_ml().unwrap();
    assert!(started.elapsed() < elapsed);
}
