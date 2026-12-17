# kho_anh_ml architecture

In-process port of Immich's machine-learning service (smart search + faces) on ONNX Runtime. The crate never decodes
image files and never touches the network outside `ModelStore::download`.

## Modules

| File | Role |
|------|------|
| `manifest.rs` | Pinned files: Hugging Face repo, revision, size, SHA-256 |
| `store.rs` | `ModelStore`: `<root>/<model>/<path>` layout, `missing_files`, resumable verified download |
| `runtime.rs` | `Backend`, the process-wide ORT environment, `SharedSession` (session behind a mutex) |
| `preprocess.rs` | Squash resize, letterbox, affine warp, HWC u8 to CHW f32 |
| `clip.rs` | `Clip`: image and text embeddings, Immich's text cleaning and tokenization |
| `face/` | `FaceAnalyzer`: SCRFD decode + NMS (`detect.rs`), landmark alignment (`align.rs`), ArcFace embedding |
| `cluster.rs` | `cluster_faces`: nearest person centroid, then DBSCAN over the rest |

## Models

- CLIP: `immich-app/ViT-B-16-SigLIP2__webli` (768-d). Multilingual Gemma tokenizer, no language token, works for
  Vietnamese with or without diacritics and for English. Chosen over `nllb-clip-base-siglip__v1` and
  `XLM-Roberta-Base-ViT-B-32__laion5b_s13b_b90k` on retrieval quality, size and speed (measurements in the
  integration report and Immich's per-language recall tables).
- Faces: `immich-app/buffalo_l`: `det_10g` SCRFD detector, `w600k_r50` ArcFace recognizer (512-d).

Files are fetched from `https://huggingface.co/immich-app/<model>/resolve/<revision>/<path>` with the revision
pinned, so the SHA-256 in the manifest stays valid when Immich updates `main`. Changing a model means updating the
manifest; `Clip::model_name` changes with it and the app must re-embed.

## Preprocessing (must match Immich)

- CLIP image: `preprocess_cfg.json` says `squash` to 224x224, bicubic, mean/std 0.5. Implemented with
  `fast_image_resize` Catmull-Rom convolution (Pillow's bicubic kernel); embeddings agree with Immich's
  PIL + onnxruntime pipeline at cosine >= 0.9997 on the test set.
- CLIP text: `clean_text` (collapse whitespace; `canonicalize` drops ASCII punctuation and lowercases), pad with
  `<pad>` and truncate to `context_length` 64, `int32` ids. Token ids are tested against Python `tokenizers`.
- Detection: letterbox into a 640x640 black canvas anchored top-left (bilinear convolution resize, antialiased
  unlike `cv2.resize`), `(x - 127.5) / 128`, RGB CHW. Nine heads: scores, box distances and landmark offsets for
  strides 8/16/32, two anchors per cell. Score threshold 0.7, NMS IoU 0.4, coordinates scaled back by the letterbox
  factor.
- Recognition: similarity transform (closed-form least squares, equal to Umeyama for 2D) from the 5 landmarks to the
  ArcFace 112x112 template, bilinear warp with black border, `(x - 127.5) / 127.5`, batched up to 16 faces,
  L2-normalized.

## Clustering

`cluster_faces(new_faces, people, max_distance = 0.5, min_faces = 3)`: a face joins the person whose centroid is
closest when the cosine distance is below `max_distance`; remaining faces run DBSCAN (eps `max_distance`, min points
`min_faces` counting the face itself). Unassigned faces should be passed again with the next batch, which is how
Immich's deferred faces eventually join a person. Pairwise comparison is O(n^2) over unassigned faces, parallel with
rayon.

## Concurrency

`Clip` and `FaceAnalyzer` are `Send + Sync`. Each ONNX session sits in a `Mutex` because `ort::Session::run` needs
`&mut self`; ORT parallelizes inside an operator, so one inference at a time per model is the efficient shape.
Preprocessing (resize, warp) runs outside the lock, so callers on a rayon pool overlap decode and preprocessing with
inference.

## Backends

`Backend::default()` is `CoreMl` on macOS, `Cpu` elsewhere; CPU and `CoreML` embeddings are identical (cosine
1.00000), so the backend can change without re-embedding.

- CLIP text model: always CPU. `CoreML` saves ~25 ms per query but needs over a minute to load the 1.1 GB graph.
- CLIP image model: loaded lazily on the first `embed_image` (or `load_image_model`). On `CoreML` it is ~5x faster
  per image than CPU but its load takes tens of seconds even with the compiled model cached in
  `<models>/coreml-cache` (minutes the very first time), so search never waits for it.
- Faces: `CoreML` loads in about 2 s and runs 3-8x faster than CPU. The recognizer has a dynamic batch dimension;
  `CoreML` specializes each new batch size once per process (up to ~1.5 s the first time a size is seen).
- `ort` registers `CoreML` automatically on macOS unless told otherwise, so every session sets
  `AutoDevicePolicy::PreferCPU` (explicit `CoreML` registration still wins) and intra-op threads to the core count.
