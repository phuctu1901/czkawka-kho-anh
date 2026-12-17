//! End-to-end checks against the real models and public test images.
//!
//! Ignored unless `KHO_ANH_ML_MODELS` points at a [`ModelStore`] directory at build time. Images come from
//! `KHO_ANH_ML_IMAGES` (default: `images` next to the model directory), named after their content: `beach.jpg`,
//! `cat.jpg`, `mountain.jpg`, `birthday_cake.jpg`, `wedding.jpg`, `pho.jpg`, `group.jpg`, `obama_1.jpg`,
//! `obama_2.jpg`, `merkel.jpg`, plus any distractors.

use std::path::PathBuf;

use kho_anh_ml::{
    Clip, DEFAULT_MAX_DISTANCE, FaceAnalyzer, FaceAssignment, ModelStore, RgbImage, cluster_faces, cosine_similarity,
};

struct Decoded {
    name: String,
    width: u32,
    height: u32,
    rgb: Vec<u8>,
}

impl Decoded {
    fn view(&self) -> RgbImage<'_> {
        RgbImage {
            width: self.width,
            height: self.height,
            data: &self.rgb,
        }
    }
}

fn models_dir() -> PathBuf {
    PathBuf::from(std::env::var("KHO_ANH_ML_MODELS").expect("KHO_ANH_ML_MODELS must be set at run time too"))
}

fn images_dir() -> PathBuf {
    std::env::var("KHO_ANH_ML_IMAGES").map_or_else(
        |_| models_dir().parent().expect("model dir has a parent").join("images"),
        PathBuf::from,
    )
}

fn decode(name: &str) -> Decoded {
    let image = imagia::decode_file(images_dir().join(name)).expect("test image decodes");
    let rgb = imagia::ops::to_8bit(&image).to_color(imagia::ColorType::Rgb);
    Decoded {
        name: name.to_string(),
        width: rgb.width(),
        height: rgb.height(),
        rgb: rgb.as_u8().expect("8-bit samples").to_vec(),
    }
}

fn decode_all() -> Vec<Decoded> {
    let mut names: Vec<String> = std::fs::read_dir(images_dir())
        .expect("image directory is readable")
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.ends_with(".jpg"))
        .collect();
    names.sort();
    names.iter().map(|name| decode(name)).collect()
}

#[cfg_attr(not(kho_anh_ml_models), ignore = "set KHO_ANH_ML_MODELS to the model directory")]
#[test]
fn clip_finds_the_right_image_for_vietnamese_and_english_queries() {
    let clip = Clip::load(&ModelStore::new(models_dir())).unwrap();
    assert_eq!(clip.dim(), 768);
    let images = decode_all();
    let views: Vec<RgbImage<'_>> = images.iter().map(Decoded::view).collect();
    let embeddings = clip.embed_images(&views).unwrap();
    for embedding in &embeddings {
        let norm: f32 = embedding.iter().map(|v| v * v).sum::<f32>().sqrt();
        assert!((norm - 1.0).abs() < 1e-4);
    }
    let queries = [
        ("bãi biển", "beach"),
        ("con mèo", "cat"),
        ("sinh nhật", "birthday_cake"),
        ("núi", "mountain"),
        ("đám cưới", "wedding"),
        ("ăn uống", "pho"),
        ("beach", "beach"),
        ("a cat", "cat"),
        ("birthday", "birthday_cake"),
        ("mountain", "mountain"),
        ("wedding", "wedding"),
        ("food", "pho"),
    ];
    for (query, expected) in queries {
        let text = clip.embed_text(query).unwrap();
        let best = embeddings
            .iter()
            .zip(&images)
            .max_by(|a, b| cosine_similarity(a.0, &text).total_cmp(&cosine_similarity(b.0, &text)))
            .unwrap();
        assert!(
            best.1.name.starts_with(expected),
            "{query:?} ranked {} first",
            best.1.name
        );
    }
}

#[cfg_attr(not(kho_anh_ml_models), ignore = "set KHO_ANH_ML_MODELS to the model directory")]
#[test]
fn faces_are_detected_and_the_same_person_matches() {
    let analyzer = FaceAnalyzer::load(&ModelStore::new(models_dir())).unwrap();
    let group = decode("group.jpg");
    let faces = analyzer.analyze(group.view()).unwrap();
    assert!(faces.len() >= 12, "only {} faces in the group photo", faces.len());
    for face in &faces {
        assert!(face.score >= 0.7);
        assert_eq!(face.embedding.len(), 512);
        let [x1, y1, x2, y2] = face.bbox;
        assert!(x1 < x2 && y1 < y2 && x2 <= group.width as f32 && y2 <= group.height as f32);
    }
    assert!(analyzer.analyze(decode("beach.jpg").view()).unwrap().is_empty());

    let largest = |name: &str| {
        let image = decode(name);
        let faces = analyzer.analyze(image.view()).unwrap();
        faces
            .into_iter()
            .max_by(|a, b| {
                let area = |f: &kho_anh_ml::DetectedFace| (f.bbox[2] - f.bbox[0]) * (f.bbox[3] - f.bbox[1]);
                area(a).total_cmp(&area(b))
            })
            .unwrap()
            .embedding
    };
    let (obama_1, obama_2, merkel) = (largest("obama_1.jpg"), largest("obama_2.jpg"), largest("merkel.jpg"));
    let same = cosine_similarity(&obama_1, &obama_2);
    let different = cosine_similarity(&obama_1, &merkel);
    assert!(same > 1.0 - DEFAULT_MAX_DISTANCE, "same person similarity {same}");
    assert!(different < 0.3, "different people similarity {different}");

    let people = [(1, obama_1)];
    assert_eq!(
        cluster_faces(&[obama_2, merkel], &people, DEFAULT_MAX_DISTANCE, 3),
        [FaceAssignment::Existing(1), FaceAssignment::Unassigned]
    );
}
