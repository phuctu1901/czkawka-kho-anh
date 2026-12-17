//! Downloads the face models (~190 MB) from Hugging Face, cancelling once to exercise resume.
//!
//! `KHO_ANH_ML_MODELS=<dir with the CLIP model> cargo test -p kho_anh_ml --test download -- --ignored`

use std::{
    cell::Cell,
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
};

use kho_anh_ml::{MlError, ModelStore};

#[test]
#[ignore = "downloads about 190 MB from Hugging Face"]
fn download_resumes_after_cancel_and_verifies() {
    let seed = PathBuf::from(std::env::var("KHO_ANH_ML_MODELS").expect("KHO_ANH_ML_MODELS must hold the CLIP model"));
    let root = std::env::temp_dir().join(format!("kho_anh_ml_download_{}", std::process::id()));
    let store = ModelStore::new(&root);
    // Seed the big CLIP files so only the face models are fetched.
    for file in store.missing_files().iter().filter(|file| file.model != "buffalo_l") {
        let target = root.join(&file.model).join(&file.path);
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::hard_link(seed.join(&file.model).join(&file.path), &target).unwrap();
    }
    let missing = store.missing_files();
    assert_eq!(
        missing.iter().map(|file| file.path.as_str()).collect::<Vec<_>>(),
        ["detection/model.onnx", "recognition/model.onnx"]
    );

    let stop = AtomicBool::new(false);
    let result = store.download(
        &|done, _| {
            if done > 8 << 20 {
                stop.store(true, Ordering::Relaxed);
            }
        },
        &stop,
    );
    assert!(matches!(result, Err(MlError::Cancelled)), "{result:?}");
    let resumed_from: u64 = store.missing_files().iter().map(|file| file.downloaded).sum();
    assert!(resumed_from > 0, "partial download kept");

    stop.store(false, Ordering::Relaxed);
    let last = Cell::new((0, 0));
    store.download(&|done, total| last.set((done, total)), &stop).unwrap();
    assert!(store.missing_files().is_empty());
    let (done, total) = last.get();
    assert_eq!(done, total);
    std::fs::remove_dir_all(&root).unwrap();
}
