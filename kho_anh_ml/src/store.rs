use std::{
    fmt::Write as _,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use sha2::{Digest, Sha256};

use crate::{
    error::MlError,
    manifest::{MANIFEST, ManifestEntry},
};

const CHUNK_SIZE: usize = 1 << 20;
const PART_SUFFIX: &str = "part";

/// A model file that is not on disk yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelFile {
    /// Model name, also the sub-directory under the store root (e.g. `buffalo_l`).
    pub model: String,
    /// Path inside the model directory (e.g. `detection/model.onnx`).
    pub path: String,
    /// Download URL, pinned to a Hugging Face revision.
    pub url: String,
    /// Final size in bytes.
    pub size: u64,
    /// Bytes already present in a resumable partial download.
    pub downloaded: u64,
}

/// Directory holding the downloaded models, laid out as `<root>/<model>/<path>`.
///
/// The app uses `~/Library/Application Support/vn.khoanh.app/models`.
#[derive(Debug, Clone)]
pub struct ModelStore {
    root: PathBuf,
}

impl ModelStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { root: dir.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Files that still have to be downloaded; a file counts as present when its size matches the manifest
    /// (its SHA-256 was verified when it was downloaded).
    pub fn missing_files(&self) -> Vec<ModelFile> {
        MANIFEST
            .iter()
            .filter(|entry| file_size(&self.entry_path(entry)) != Some(entry.size))
            .map(|entry| ModelFile {
                model: entry.repo.to_string(),
                path: entry.path.to_string(),
                url: entry.url(),
                size: entry.size,
                downloaded: file_size(&part_path(&self.entry_path(entry))).map_or(0, |size| size.min(entry.size)),
            })
            .collect()
    }

    /// Total size in bytes of every model file, downloaded or not.
    pub fn total_size() -> u64 {
        MANIFEST.iter().map(|entry| entry.size).sum()
    }

    /// Downloads every missing file.
    ///
    /// Resumes partial downloads (`*.part` files, HTTP range requests), verifies size and SHA-256, then renames
    /// into place atomically. `progress(done, total)` reports bytes over all files of this call, including bytes
    /// resumed from earlier attempts. Setting `stop` aborts with [`MlError::Cancelled`] and keeps the partial file.
    pub fn download(&self, progress: &dyn Fn(u64, u64), stop: &AtomicBool) -> Result<(), MlError> {
        let missing: Vec<&ManifestEntry> = MANIFEST
            .iter()
            .filter(|entry| file_size(&self.entry_path(entry)) != Some(entry.size))
            .collect();
        let total: u64 = missing.iter().map(|entry| entry.size).sum();
        let agent = http_agent();
        let mut finished = 0;
        for entry in missing {
            let target = self.entry_path(entry);
            download_entry(&agent, entry, &target, stop, &|done| progress(finished + done, total))?;
            finished += entry.size;
            progress(finished, total);
        }
        Ok(())
    }

    /// Path of a model file; errors when it is missing so loaders can point at [`ModelStore::download`].
    pub(crate) fn require(&self, model: &str, path: &str) -> Result<PathBuf, MlError> {
        let file = self.root.join(model).join(path);
        if file.is_file() {
            Ok(file)
        } else {
            Err(MlError::MissingModel(file))
        }
    }

    /// Directory for compiled `CoreML` models, so they are not recompiled on every launch.
    pub(crate) fn coreml_cache_dir(&self, model: &str, part: &str) -> PathBuf {
        self.root.join("coreml-cache").join(model).join(part)
    }

    fn entry_path(&self, entry: &ManifestEntry) -> PathBuf {
        self.root.join(entry.repo).join(entry.path)
    }
}

fn http_agent() -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_connect(Some(Duration::from_secs(30)))
        .timeout_recv_body(None)
        .user_agent(concat!("kho_anh_ml/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

fn file_size(path: &Path) -> Option<u64> {
    fs::metadata(path)
        .ok()
        .filter(fs::Metadata::is_file)
        .map(|meta| meta.len())
}

fn part_path(target: &Path) -> PathBuf {
    let mut name = target.file_name().unwrap_or_default().to_os_string();
    name.push(".");
    name.push(PART_SUFFIX);
    target.with_file_name(name)
}

fn download_entry(
    agent: &ureq::Agent,
    entry: &ManifestEntry,
    target: &Path,
    stop: &AtomicBool,
    progress: &dyn Fn(u64),
) -> Result<(), MlError> {
    let part = part_path(target);
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|e| MlError::io(parent, e))?;
    }
    let mut offset = file_size(&part).unwrap_or(0);
    if offset > entry.size {
        fs::remove_file(&part).map_err(|e| MlError::io(&part, e))?;
        offset = 0;
    }
    if offset < entry.size {
        fetch_into(agent, entry, &part, offset, stop, progress)?;
    }
    if let Err(error) = verify(&part, entry) {
        // A corrupt partial file can never succeed on resume, so start over next time.
        fs::remove_file(&part).map_err(|e| MlError::io(&part, e))?;
        return Err(error);
    }
    fs::rename(&part, target).map_err(|e| MlError::io(target, e))?;
    log::info!("downloaded {}/{} ({} bytes)", entry.repo, entry.path, entry.size);
    Ok(())
}

fn fetch_into(
    agent: &ureq::Agent,
    entry: &ManifestEntry,
    part: &Path,
    offset: u64,
    stop: &AtomicBool,
    progress: &dyn Fn(u64),
) -> Result<(), MlError> {
    let url = entry.url();
    let download_error = |message: String| MlError::Download {
        url: url.clone(),
        message,
    };
    let mut request = agent.get(&url);
    if offset > 0 {
        request = request.header("Range", format!("bytes={offset}-"));
    }
    let response = request.call().map_err(|e| download_error(e.to_string()))?;
    // A server that ignores the range sends the whole file with 200, so restart from zero.
    let resumed = offset > 0 && response.status().as_u16() == 206;
    let mut written = if resumed { offset } else { 0 };
    let mut file = OpenOptions::new()
        .create(true)
        .write(true)
        .append(resumed)
        .truncate(!resumed)
        .open(part)
        .map_err(|e| MlError::io(part, e))?;
    let mut reader = response.into_body().into_reader();
    let mut buffer = vec![0_u8; CHUNK_SIZE];
    loop {
        if stop.load(Ordering::Relaxed) {
            file.flush().map_err(|e| MlError::io(part, e))?;
            return Err(MlError::Cancelled);
        }
        let read = reader.read(&mut buffer).map_err(|e| download_error(e.to_string()))?;
        let Some(chunk) = buffer.get(..read).filter(|chunk| !chunk.is_empty()) else {
            break;
        };
        file.write_all(chunk).map_err(|e| MlError::io(part, e))?;
        written += read as u64;
        if written > entry.size {
            return Err(download_error(format!("server sent more than {} bytes", entry.size)));
        }
        progress(written);
    }
    file.sync_all().map_err(|e| MlError::io(part, e))
}

fn verify(path: &Path, entry: &ManifestEntry) -> Result<(), MlError> {
    let size = file_size(path).unwrap_or(0);
    if size != entry.size {
        return Err(MlError::SizeMismatch {
            path: path.to_path_buf(),
            expected: entry.size,
            actual: size,
        });
    }
    let actual = sha256_file(path)?;
    if actual != entry.sha256 {
        return Err(MlError::HashMismatch {
            path: path.to_path_buf(),
            expected: entry.sha256.to_string(),
            actual,
        });
    }
    Ok(())
}

fn sha256_file(path: &Path) -> Result<String, MlError> {
    let mut file = File::open(path).map_err(|e| MlError::io(path, e))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; CHUNK_SIZE];
    loop {
        let read = file.read(&mut buffer).map_err(|e| MlError::io(path, e))?;
        match buffer.get(..read) {
            Some(chunk) if !chunk.is_empty() => hasher.update(chunk),
            _ => break,
        }
    }
    Ok(hasher
        .finalize()
        .iter()
        .fold(String::with_capacity(64), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}"); // Writing to a String cannot fail.
            hex
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn part_path_appends_suffix() {
        assert_eq!(
            part_path(Path::new("/m/visual/model.onnx")),
            PathBuf::from("/m/visual/model.onnx.part")
        );
    }

    #[test]
    fn empty_store_reports_every_file_missing() {
        let store = ModelStore::new("/nonexistent/kho_anh_ml_test");
        let missing = store.missing_files();
        assert_eq!(missing.len(), MANIFEST.len());
        assert_eq!(
            missing.iter().map(|file| file.size).sum::<u64>(),
            ModelStore::total_size()
        );
        assert!(
            missing
                .iter()
                .all(|file| file.downloaded == 0 && file.url.starts_with("https://huggingface.co/"))
        );
    }

    #[test]
    fn sha256_of_known_content() {
        let dir = std::env::temp_dir().join(format!("kho_anh_ml_sha_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("abc.txt");
        fs::write(&path, b"abc").unwrap();
        assert_eq!(
            sha256_file(&path).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        fs::remove_dir_all(&dir).unwrap();
    }
}
