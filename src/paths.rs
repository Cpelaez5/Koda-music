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

pub fn config() -> PathBuf {
    if let Some(roots) = ROOTS.get() {
        return roots.config.clone();
    }
    dirs::config_dir().unwrap_or_else(std::env::temp_dir).join("zuno-vlc")
}

pub fn cache() -> PathBuf {
    if let Some(roots) = ROOTS.get() {
        return roots.cache.clone();
    }
    dirs::cache_dir().unwrap_or_else(std::env::temp_dir).join("zuno-vlc")
}

pub fn data() -> PathBuf {
    if let Some(roots) = ROOTS.get() {
        return roots.data.clone();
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
