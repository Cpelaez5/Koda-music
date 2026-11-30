//! Followed artists: the user's favourite artists, local or from YouTube Music. One artist is one
//! entry whichever side it was followed from: matched by YouTube Music channel or by name.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Followed {
    pub name: String,
    /// YouTube Music channel, once known (an artist followed from the library is looked up).
    #[serde(default)]
    pub channel: Option<String>,
    #[serde(default)]
    pub image: Option<String>,
    /// Unix seconds.
    #[serde(default)]
    pub since: u64,
}

fn path() -> PathBuf {
    dirs::config_dir().unwrap_or_else(std::env::temp_dir).join("zuno-vlc").join("artists.json")
}

pub fn load() -> Vec<Followed> {
    std::fs::read(path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn save(list: &[Followed]) {
    let path = path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(json) = serde_json::to_vec_pretty(list) {
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
}

/// YouTube Music channels found for artist names (normalized name → channel), so an artist is
/// looked up once, not every time Inicio is built.
pub fn load_channels() -> std::collections::HashMap<String, String> {
    std::fs::read(channels_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn save_channels(channels: &std::collections::HashMap<String, String>) {
    if let Ok(json) = serde_json::to_vec(channels) {
        let _ = std::fs::write(channels_path(), json);
    }
}

fn channels_path() -> PathBuf {
    path().with_file_name("artist-channels.json")
}

/// The entry for an artist, by channel or by (normalized) name.
pub fn position(list: &[Followed], channel: Option<&str>, name_key: &str, normalize: impl Fn(&str) -> String) -> Option<usize> {
    list.iter().position(|f| (channel.is_some() && f.channel.as_deref() == channel) || normalize(&f.name) == name_key)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn norm(s: &str) -> String {
        s.to_lowercase()
    }

    #[test]
    fn one_artist_by_channel_or_name() {
        let list = vec![
            Followed { name: "CKay".into(), channel: Some("UC1".into()), image: None, since: 0 },
            Followed { name: "Burna Boy".into(), channel: None, image: None, since: 0 },
        ];
        assert_eq!(position(&list, Some("UC1"), "whatever", norm), Some(0));
        assert_eq!(position(&list, None, "ckay", norm), Some(0), "the library's CKay is the same");
        assert_eq!(position(&list, Some("UC9"), "burna boy", norm), Some(1));
        assert_eq!(position(&list, Some("UC9"), "wizkid", norm), None);
    }
}
