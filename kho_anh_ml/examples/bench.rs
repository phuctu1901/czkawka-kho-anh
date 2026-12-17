//! Measures load time, latency and retrieval quality on a folder of test images.
//!
//! `cargo run --release -p kho_anh_ml --example bench -- <models dir> <images dir> <cpu|coreml> [clip|faces|all]`
//!
//! Image files are named after their content (`beach.jpg`, `cat.jpg`, `x_dog.jpg`, ...); a query is correct when
//! the best-ranked file name starts with the expected prefix.
#![expect(clippy::print_stdout, reason = "benchmark report")]
#![expect(clippy::unwrap_used, reason = "benchmark tool, failures should abort")]
#![expect(clippy::indexing_slicing, reason = "benchmark tool, failures should abort")]

use std::{path::Path, time::Instant};

use kho_anh_ml::{Backend, Clip, FaceAnalyzer, ModelStore, RgbImage, cosine_similarity};

const QUERIES: &[(&str, &str)] = &[
    ("bãi biển", "beach"),
    ("con mèo", "cat"),
    ("sinh nhật", "birthday_cake"),
    ("núi", "mountain"),
    ("đám cưới", "wedding"),
    ("ăn uống", "pho"),
    ("bánh sinh nhật", "birthday_cake"),
    ("hồ nước trên núi", "lake"),
    ("nhóm bạn chụp ảnh chung", "group"),
    ("bai bien", "beach"),
    ("con cho", "x_dog"),
    ("con chó", "x_dog"),
    ("thành phố về đêm", "x_city_night"),
    ("hoa hướng dương", "x_sunflower"),
    ("xe máy trên đường phố", "x_hanoi_traffic"),
    ("ô tô", "x_car"),
    ("bể bơi", "x_pool"),
    ("bóng đá", "x_football"),
    ("vịnh Hạ Long", "x_halong_bay"),
    ("phở", "pho"),
    ("beach", "beach"),
    ("a cat", "cat"),
    ("birthday", "birthday_cake"),
    ("mountain", "mountain"),
    ("wedding", "wedding"),
    ("food", "pho"),
    ("a dog", "x_dog"),
    ("city at night", "x_city_night"),
    ("group photo", "group"),
    ("swimming pool", "x_pool"),
];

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

fn decode_dir(dir: &Path) -> Vec<Decoded> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.ends_with(".jpg"))
        .collect();
    names.sort();
    names
        .into_iter()
        .map(|name| {
            let image = imagia::decode_file(dir.join(&name)).unwrap();
            let rgb = imagia::ops::to_8bit(&image).to_color(imagia::ColorType::Rgb);
            Decoded {
                width: rgb.width(),
                height: rgb.height(),
                rgb: rgb.as_u8().unwrap().to_vec(),
                name,
            }
        })
        .collect()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (models, images, backend) = (Path::new(&args[1]), Path::new(&args[2]), &args[3]);
    let backend = if backend == "coreml" {
        Backend::CoreMl
    } else {
        Backend::Cpu
    };
    let what = args.get(4).map_or("all", String::as_str);
    let store = ModelStore::new(models);
    let decoded = decode_dir(images);
    println!("backend {backend:?}, {} images", decoded.len());
    if what != "faces" {
        bench_clip(&store, backend, &decoded);
    }
    if what != "clip" {
        bench_faces(&store, backend, &decoded);
    }
}

fn bench_clip(store: &ModelStore, backend: Backend, decoded: &[Decoded]) {
    let start = Instant::now();
    let clip = Clip::load_with(store, backend).unwrap();
    println!(
        "clip load (text model) {:.0} ms ({}, dim {})",
        ms(start),
        clip.model_name(),
        clip.dim()
    );
    let start = Instant::now();
    clip.load_image_model().unwrap();
    println!("clip image model load {:.0} ms", ms(start));

    let start = Instant::now();
    clip.embed_image(decoded[0].view()).unwrap();
    println!("clip first image {:.0} ms", ms(start));
    let start = Instant::now();
    let embeddings: Vec<Vec<f32>> = decoded.iter().map(|d| clip.embed_image(d.view()).unwrap()).collect();
    println!("clip embed_image {:.1} ms/image", ms(start) / decoded.len() as f64);
    let views: Vec<RgbImage<'_>> = decoded.iter().map(Decoded::view).collect();
    let start = Instant::now();
    let batched = clip.embed_images(&views).unwrap();
    println!("clip embed_images {:.1} ms/image", ms(start) / decoded.len() as f64);
    let drift = embeddings
        .iter()
        .zip(&batched)
        .map(|(a, b)| 1.0 - cosine_similarity(a, b))
        .fold(0.0, f32::max);
    println!("clip batch vs single max distance {drift:.2e}");
    let best: Vec<f64> = decoded
        .iter()
        .map(|d| best_of(|| drop(clip.embed_image(d.view()).unwrap())))
        .collect();
    println!(
        "clip embed_image best-of-{RUNS}: median {:.1} ms, mean {:.1} ms",
        median(&best),
        mean(&best)
    );

    let start = Instant::now();
    clip.embed_text("warm up").unwrap();
    println!("clip first query {:.0} ms", ms(start));
    let start = Instant::now();
    let mut correct = 0;
    println!("| query | expected | rank | top-1 | score |");
    for (query, expected) in QUERIES {
        let text = clip.embed_text(query).unwrap();
        let mut ranked: Vec<(f32, &str)> = embeddings
            .iter()
            .zip(decoded)
            .map(|(e, d)| (cosine_similarity(e, &text), d.name.as_str()))
            .collect();
        ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
        let rank = ranked.iter().position(|(_, name)| name.starts_with(expected)).unwrap() + 1;
        correct += usize::from(rank == 1);
        println!(
            "| {query} | {expected} | {rank} | {} | {:.3} |",
            ranked[0].1, ranked[0].0
        );
    }
    println!(
        "clip queries {:.1} ms/query, top-1 {correct}/{}",
        ms(start) / QUERIES.len() as f64,
        QUERIES.len()
    );
    let best: Vec<f64> = QUERIES
        .iter()
        .map(|(q, _)| best_of(|| drop(clip.embed_text(q).unwrap())))
        .collect();
    println!(
        "clip embed_text best-of-{RUNS}: median {:.1} ms, mean {:.1} ms",
        median(&best),
        mean(&best)
    );

    if let Ok(dump) = std::env::var("KHO_ANH_ML_DUMP") {
        let rows: Vec<String> = embeddings.iter().map(|e| format!("{e:?}")).collect();
        std::fs::write(dump, format!("[{}]", rows.join(","))).unwrap();
    }
}

fn bench_faces(store: &ModelStore, backend: Backend, decoded: &[Decoded]) {
    let start = Instant::now();
    let analyzer = FaceAnalyzer::load_with(store, backend).unwrap();
    println!("faces load {:.0} ms", ms(start));
    let start = Instant::now();
    analyzer.analyze(decoded[0].view()).unwrap();
    println!("faces first image {:.0} ms", ms(start));

    let mut total_ms = 0.0;
    let mut portraits = Vec::new();
    for image in decoded {
        let faces = analyzer.analyze(image.view()).unwrap();
        let elapsed = best_of(|| drop(analyzer.analyze(image.view()).unwrap()));
        total_ms += elapsed;
        println!(
            "faces {:<22} {:>2} faces {:>6.1} ms (best of {RUNS})",
            image.name,
            faces.len(),
            elapsed
        );
        if image.name.starts_with("obama") || image.name.starts_with("merkel") {
            let largest = faces
                .iter()
                .max_by(|a, b| area(a.bbox).total_cmp(&area(b.bbox)))
                .unwrap();
            portraits.push((image.name.clone(), largest.embedding.clone()));
        }
    }
    println!("faces analyze {:.1} ms/image", total_ms / decoded.len() as f64);
    for (i, (name_a, a)) in portraits.iter().enumerate() {
        for (name_b, b) in portraits.iter().skip(i + 1) {
            println!("similarity {name_a} ~ {name_b}: {:.3}", cosine_similarity(a, b));
        }
    }
}

fn area([x1, y1, x2, y2]: [f32; 4]) -> f32 {
    (x2 - x1) * (y2 - y1)
}

const RUNS: usize = 3;

fn best_of(mut run: impl FnMut()) -> f64 {
    (0..RUNS)
        .map(|_| {
            let start = Instant::now();
            run();
            ms(start)
        })
        .fold(f64::INFINITY, f64::min)
}

fn median(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted[sorted.len() / 2]
}

fn mean(values: &[f64]) -> f64 {
    values.iter().sum::<f64>() / values.len() as f64
}

fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}
