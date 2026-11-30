//! Folder browsing, VLC-style: drives → folders → audio files, with tags read lazily.

use std::path::{Path, PathBuf};
use std::time::Duration;

use lofty::file::{AudioFile, TaggedFileExt};
use lofty::tag::Accessor;

/// What VLC plays that people keep in music folders.
const AUDIO_EXTENSIONS: &[&str] = &[
    "mp3", "flac", "m4a", "aac", "ogg", "oga", "opus", "wav", "wma", "ape", "wv", "alac", "aiff", "aif", "mka",
    "mpc", "dsf", "dff", "ac3", "dts", "amr", "tta", "mid", "midi", "mod", "xm", "it", "s3m", "webm", "mp4",
];

pub fn is_audio(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| AUDIO_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()))
}

#[derive(Clone, Debug)]
pub struct Item {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Tags {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub duration: Option<Duration>,
}

/// `None` lists the drives.
pub fn list(dir: Option<&Path>) -> std::io::Result<Vec<Item>> {
    let Some(dir) = dir else {
        return Ok(drives());
    };
    let mut items: Vec<Item> = std::fs::read_dir(dir)?
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || name.starts_with('$') {
                return None;
            }
            let is_dir = entry.file_type().ok()?.is_dir();
            (is_dir || is_audio(&path)).then_some(Item { path, name, is_dir })
        })
        .collect();
    items.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| natural_key(&a.name).cmp(&natural_key(&b.name))));
    Ok(items)
}

fn drives() -> Vec<Item> {
    let mut items: Vec<Item> = Vec::new();
    if let Some(music) = dirs::audio_dir() {
        items.push(Item { name: "Música".into(), path: music, is_dir: true });
    }
    if let Some(downloads) = dirs::download_dir() {
        items.push(Item { name: "Descargas".into(), path: downloads, is_dir: true });
    }
    items.extend((b'A'..=b'Z').filter_map(|letter| {
        let root = PathBuf::from(format!("{}:\\", letter as char));
        root.exists().then(|| Item { name: format!("Unidad {}:", letter as char), path: root, is_dir: true })
    }));
    items
}

/// "Track 2" before "Track 10".
fn natural_key(name: &str) -> Vec<(u8, u64, String)> {
    let mut key = Vec::new();
    let mut digits = String::new();
    let mut text = String::new();
    let flush_text = |text: &mut String, key: &mut Vec<(u8, u64, String)>| {
        if !text.is_empty() {
            key.push((1, 0, std::mem::take(text).to_lowercase()));
        }
    };
    for ch in name.chars() {
        if ch.is_ascii_digit() {
            flush_text(&mut text, &mut key);
            digits.push(ch);
        } else {
            if !digits.is_empty() {
                key.push((0, digits.parse().unwrap_or(u64::MAX), String::new()));
                digits.clear();
            }
            text.push(ch);
        }
    }
    if !digits.is_empty() {
        key.push((0, digits.parse().unwrap_or(u64::MAX), String::new()));
    }
    flush_text(&mut text, &mut key);
    key
}

pub fn read_tags(path: &Path) -> Tags {
    let Ok(file) = lofty::read_from_path(path) else { return Tags::default() };
    let duration = Some(file.properties().duration()).filter(|d| !d.is_zero());
    let tag = file.primary_tag().or_else(|| file.first_tag());
    Tags {
        title: tag.and_then(|t| t.title().map(|s| s.into_owned())).filter(|s| !s.trim().is_empty()),
        artist: tag.and_then(|t| t.artist().map(|s| s.into_owned())).filter(|s| !s.trim().is_empty()),
        album: tag.and_then(|t| t.album().map(|s| s.into_owned())).filter(|s| !s.trim().is_empty()),
        duration,
    }
}

pub fn format_time(seconds: f64) -> String {
    let total = seconds.max(0.0) as u64;
    let (h, m, s) = (total / 3600, (total % 3600) / 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_sort_orders_numbers_numerically() {
        let mut names = vec!["Track 10.mp3", "track 2.mp3", "Track 1.mp3"];
        names.sort_by_key(|n| natural_key(n));
        assert_eq!(names, ["Track 1.mp3", "track 2.mp3", "Track 10.mp3"]);
    }

    #[test]
    fn recognises_audio_case_insensitively() {
        assert!(is_audio(Path::new("a/B.FLAC")));
        assert!(!is_audio(Path::new("cover.jpg")));
    }

    #[test]
    fn formats_times() {
        assert_eq!(format_time(65.4), "1:05");
        assert_eq!(format_time(3725.0), "1:02:05");
    }
}
