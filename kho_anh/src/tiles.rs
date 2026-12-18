//! OpenStreetMap tile proxy for `kho://localhost/tile/<z>/<x>/<y>`: the webview's own requests may be refused
//! without a proper User-Agent, and tiles cached on disk keep the map working offline.

use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use crate::{library::NotFound, media::MediaCache};

const TILE_SERVER: &str = "https://tile.openstreetmap.org";
/// OpenStreetMap answers a "403 Access blocked" picture (with HTTP 200) to identifiers it dislikes; one that
/// mentioned offline use was blocked, so tiles cached under the old folder name are abandoned too.
const USER_AGENT: &str = "kho-anh-desktop/0.1 (macOS photo library app)";
const MAX_ZOOM: u32 = 19;
/// Tiles older than this are fetched again when online; the old copy is served when the fetch fails.
const REFRESH_AFTER: Duration = Duration::from_hours(720);
/// The tile usage policy allows at most two parallel downloads.
const DOWNLOAD_THREADS: usize = 2;

pub struct TileProxy {
    dir: PathBuf,
    agent: ureq::Agent,
    downloads: rayon::ThreadPool,
}

impl TileProxy {
    pub fn new(cache_dir: &Path) -> Result<Self, String> {
        let tls = ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::NativeTls)
            .build();
        let agent = ureq::Agent::config_builder()
            .tls_config(tls)
            .timeout_global(Some(Duration::from_secs(15)))
            .user_agent(USER_AGENT)
            .build()
            .into();
        let downloads = rayon::ThreadPoolBuilder::new()
            .num_threads(DOWNLOAD_THREADS)
            .thread_name(|i| format!("kho-tiles-{i}"))
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self {
            dir: cache_dir.join("map-tiles"),
            agent,
            downloads,
        })
    }

    pub fn tile_path(&self, z: u32, x: u32, y: u32) -> PathBuf {
        self.dir
            .join(z.to_string())
            .join(x.to_string())
            .join(format!("{y}.png"))
    }

    pub fn tile(&self, z: u32, x: u32, y: u32) -> Result<Vec<u8>, NotFound> {
        if !valid_tile(z, x, y) {
            return Err(NotFound);
        }
        let path = self.tile_path(z, x, y);
        let cached = MediaCache::read(&path);
        let fresh = fs::metadata(&path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|modified| SystemTime::now().duration_since(modified).ok())
            .is_some_and(|age| age < REFRESH_AFTER);
        if let Some(bytes) = &cached
            && fresh
        {
            return Ok(bytes.clone());
        }
        match self.downloads.install(|| self.download(z, x, y)) {
            Ok(bytes) => {
                if let Err(e) = MediaCache::write(&path, &bytes) {
                    log::warn!("Cannot cache map tile {z}/{x}/{y}: {e}");
                }
                Ok(bytes)
            }
            Err(e) => {
                log::debug!("Map tile {z}/{x}/{y} not downloaded: {e}");
                cached.ok_or(NotFound)
            }
        }
    }

    fn download(&self, z: u32, x: u32, y: u32) -> Result<Vec<u8>, ureq::Error> {
        let url = format!("{TILE_SERVER}/{z}/{x}/{y}.png");
        self.agent.get(&url).call()?.body_mut().read_to_vec()
    }
}

fn valid_tile(z: u32, x: u32, y: u32) -> bool {
    z <= MAX_ZOOM && x < (1 << z) && y < (1 << z)
}

/// `<z>/<x>/<y>` or `<z>/<x>/<y>.png`.
pub fn parse_tile_path(z: &str, x: &str, y: &str) -> Option<(u32, u32, u32)> {
    let y = y.strip_suffix(".png").unwrap_or(y);
    Some((z.parse().ok()?, x.parse().ok()?, y.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tile_coordinates() {
        assert_eq!(parse_tile_path("3", "4", "5.png"), Some((3, 4, 5)));
        assert_eq!(parse_tile_path("3", "4", "x"), None);
        assert!(valid_tile(0, 0, 0));
        assert!(!valid_tile(2, 4, 0));
        assert!(!valid_tile(20, 0, 0));
    }

    #[test]
    #[ignore = "needs the network"]
    fn downloads_and_caches_a_tile() {
        let dir = tempfile::tempdir().unwrap();
        let proxy = TileProxy::new(dir.path()).unwrap();
        let tile = proxy.tile(0, 0, 0).unwrap();
        assert!(tile.starts_with(b"\x89PNG"));
        assert!(proxy.tile_path(0, 0, 0).is_file());
    }

    #[test]
    fn cached_tiles_are_served_without_network() {
        let dir = tempfile::tempdir().unwrap();
        let proxy = TileProxy::new(dir.path()).unwrap();
        let path = proxy.tile_path(1, 1, 0);
        MediaCache::write(&path, b"png").unwrap();
        assert_eq!(proxy.tile(1, 1, 0).unwrap(), b"png");
        assert_eq!(proxy.tile(1, 2, 0), Err(NotFound));
    }
}
