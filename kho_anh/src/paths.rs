use std::{env, path::PathBuf};

pub const APP_ID: &str = "vn.khoanh.app";

fn home() -> PathBuf {
    env::home_dir().unwrap_or_else(env::temp_dir)
}

/// Database location; `KHO_ANH_DATA_DIR` overrides it (tests, smoke runs).
pub fn data_dir() -> PathBuf {
    if let Some(dir) = env::var_os("KHO_ANH_DATA_DIR") {
        return PathBuf::from(dir);
    }
    if cfg!(target_os = "macos") {
        home().join("Library/Application Support").join(APP_ID)
    } else {
        home().join(".local/share").join(APP_ID)
    }
}

/// Thumbnail cache location; `KHO_ANH_CACHE_DIR` overrides it.
pub fn cache_dir() -> PathBuf {
    if let Some(dir) = env::var_os("KHO_ANH_CACHE_DIR") {
        return PathBuf::from(dir);
    }
    if cfg!(target_os = "macos") {
        home().join("Library/Caches").join(APP_ID)
    } else {
        home().join(".cache").join(APP_ID)
    }
}

/// AI model files (about 1.7 GB), `<data dir>/models`; `KHO_ANH_MODELS_DIR` overrides it.
pub fn models_dir(data_dir: &std::path::Path) -> PathBuf {
    env::var_os("KHO_ANH_MODELS_DIR").map_or_else(|| data_dir.join("models"), PathBuf::from)
}
