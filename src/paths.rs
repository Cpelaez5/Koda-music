//! Centralised config, cache and data directories (`zuno-vlc` on desktop, injected on mobile).

use std::path::PathBuf;
use std::sync::OnceLock;

struct Roots {
    config: PathBuf,
    cache: PathBuf,
    data: PathBuf,
}

static ROOTS: OnceLock<Roots> = OnceLock::new();

/// Sets explicit directories once at startup (used by platforms without XDG / `dirs` support, such
/// as Android). Returns `Err` if already initialised.
#[allow(dead_code)]
pub fn init_roots(config: PathBuf, cache: PathBuf, data: PathBuf) -> Result<(), String> {
    ROOTS.set(Roots { config, cache, data }).map_err(|_| "paths::init_roots ya fue llamado".to_string())
}

/// Koda opens once per folder of data: "" for the user's own, something else for each test folder.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn instance() -> String {
    use std::hash::{Hash, Hasher};
    test_home().map_or(String::new(), |home| {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        home.hash(&mut hasher);
        format!(".{:x}", hasher.finish())
    })
}

/// Debug builds only: `KODA_HOME=<folder>` keeps everything (settings, lists, history, caches) in
/// that folder, so trying things out never touches the user's own data.
fn test_home() -> Option<PathBuf> {
    cfg!(debug_assertions).then(|| std::env::var_os("KODA_HOME")).flatten().map(PathBuf::from)
}

pub fn config() -> PathBuf {
    if let Some(roots) = ROOTS.get() {
        return roots.config.clone();
    }
    if let Some(home) = test_home() {
        return home.join("config").join("zuno-vlc");
    }
    dirs::config_dir().unwrap_or_else(std::env::temp_dir).join("zuno-vlc")
}

pub fn cache() -> PathBuf {
    if let Some(roots) = ROOTS.get() {
        return roots.cache.clone();
    }
    if let Some(home) = test_home() {
        return home.join("cache").join("zuno-vlc");
    }
    dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join("zuno-vlc")
}

pub fn data() -> PathBuf {
    if let Some(roots) = ROOTS.get() {
        return roots.data.clone();
    }
    if let Some(home) = test_home() {
        return home.join("data").join("zuno-vlc");
    }
    dirs::data_local_dir().unwrap_or_else(std::env::temp_dir).join("zuno-vlc")
}

pub fn updates() -> PathBuf {
    cache().join("updates")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_roots_end_in_zuno_vlc() {
        assert_eq!(config().file_name().and_then(|n| n.to_str()), Some("zuno-vlc"));
        assert_eq!(cache().file_name().and_then(|n| n.to_str()), Some("zuno-vlc"));
        assert_eq!(data().file_name().and_then(|n| n.to_str()), Some("zuno-vlc"));
        assert_eq!(updates().file_name().and_then(|n| n.to_str()), Some("updates"));
        assert_eq!(updates().parent().map(PathBuf::from), Some(cache()));
    }
}
