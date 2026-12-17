# kho_anh_ml

On-device ML for Kho Ảnh, no Tauri dependency: multilingual CLIP smart search (`Clip`) and faces (`FaceAnalyzer`, `cluster_faces`), mirroring Immich's machine-learning service with ONNX Runtime (`ort`, CoreML EP on macOS). The public API takes decoded `RgbImage`s; it never decodes files.

- Models are pinned in `src/manifest.rs` (Hugging Face revision, size, SHA-256); `ModelStore` downloads them.
- Preprocessing must match Immich exactly; check `docs/ARCHITECTURE.md` before touching `preprocess.rs`, `clip.rs` or `face/`.
- Model tests run only when `KHO_ANH_ML_MODELS` points at a model directory at build time (see `build.rs`); otherwise they are ignored.
- Benchmark: `cargo run --release -p kho_anh_ml --example bench -- <models> <images> <cpu|coreml> [clip|faces|all]`.

Workspace rules: `../CLAUDE.md`.
