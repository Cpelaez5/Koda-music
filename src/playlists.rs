//! Local playlists: stored on disk, no account. Items can be local files or YouTube tracks and
//! keep their own metadata, so a list still reads correctly offline or after a file moves.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Playlist {
    pub id: u64,
    pub name: String,
    pub items: Vec<Item>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Item {
    Local {
        path: PathBuf,
        title: String,
        artist: String,
        album: String,
        duration: f64,
        art_key: String,
    },
    YouTube {
        id: String,
        title: String,
        artist: String,
        album: String,
        duration: f64,
        thumbnail: Option<String>,
    },
}

/// "Mis favoritos": always present, always first, filled with the heart. Never renamed or
/// deleted. (Other lists get ids from 1.)
pub const FAVORITES: u64 = 0;
pub const FAVORITES_NAME: &str = "Mis favoritos";

fn path() -> PathBuf {
    crate::paths::config().join("playlists.json")
}

pub fn load() -> Vec<Playlist> {
    let mut lists: Vec<Playlist> = std::fs::read(path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    with_favorites(&mut lists);
    lists
}

/// Puts "Mis favoritos" first, creating it when missing.
pub fn with_favorites(lists: &mut Vec<Playlist>) {
    let favorites = match lists.iter().position(|p| p.id == FAVORITES) {
        Some(index) => lists.remove(index),
        None => Playlist { id: FAVORITES, name: FAVORITES_NAME.into(), items: Vec::new() },
    };
    lists.insert(0, Playlist { name: FAVORITES_NAME.into(), ..favorites });
}

pub fn save(playlists: &[Playlist]) {
    let path = path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(json) = serde_json::to_vec_pretty(playlists) {
        // Written beside and renamed, so a crash mid-write never loses every list.
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
}

/// "Lista 1", "Lista 2"… the first name not taken.
pub fn next_name(playlists: &[Playlist]) -> String {
    (1..)
        .map(|n| format!("Lista {n}"))
        .find(|name| !playlists.iter().any(|p| &p.name == name))
        .unwrap_or_else(|| "Lista".into())
}

pub fn next_id(playlists: &[Playlist]) -> u64 {
    playlists.iter().map(|p| p.id).max().unwrap_or(0) + 1
}

/// Renders a playlist as UTF-8 Extended M3U (`.m3u8`), preserving YouTube tracks with `#KODA-YT:`
/// metadata lines and standard `https://music.youtube.com/watch?v=...` URLs so both external
/// players (VLC, mpv, Melo) and Koda itself can re-import every local and online track cleanly.
pub fn export_m3u8(playlist: &Playlist) -> String {
    let mut out = String::from("#EXTM3U\n");
    let clean_name = playlist.name.replace(['\r', '\n'], " ").trim().to_string();
    if !clean_name.is_empty() {
        out.push_str(&format!("#PLAYLIST:{clean_name}\n"));
    }
    for item in &playlist.items {
        match item {
            Item::Local {
                path,
                title,
                artist,
                duration,
                ..
            } => {
                let secs = duration.round() as i64;
                let label = if artist.trim().is_empty() {
                    title.replace(['\r', '\n'], " ")
                } else {
                    format!("{} - {}", artist.replace(['\r', '\n'], " "), title.replace(['\r', '\n'], " "))
                };
                out.push_str(&format!("#EXTINF:{secs},{label}\n"));
                out.push_str(&format!("{}\n", path.display()));
            }
            Item::YouTube {
                id,
                title,
                artist,
                album,
                duration,
                thumbnail,
            } => {
                let secs = duration.round() as i64;
                let clean = |s: &str| s.replace(['\t', '\r', '\n'], " ");
                let label = if artist.trim().is_empty() {
                    clean(title)
                } else {
                    format!("{} - {}", clean(artist), clean(title))
                };
                out.push_str(&format!("#EXTINF:{secs},{label}\n"));
                out.push_str(&format!(
                    "#KODA-YT:{}\t{}\t{}\t{}\t{:.1}\t{}\n",
                    clean(id),
                    clean(artist),
                    clean(title),
                    clean(album),
                    duration,
                    thumbnail.as_deref().map(clean).unwrap_or_default()
                ));
                out.push_str(&format!("https://music.youtube.com/watch?v={}\n", clean(id)));
            }
        }
    }
    out
}

/// Parses an `.m3u` / `.m3u8` playlist file into an optional `#PLAYLIST:` title and `Vec<Item>`,
/// resolving relative local paths against `base_dir` and recognizing YouTube / YouTube Music URLs.
pub fn import_m3u8(content: &str, base_dir: Option<&std::path::Path>) -> (Option<String>, Vec<Item>) {
    let text = content.strip_prefix('\u{feff}').unwrap_or(content);
    let mut playlist_title: Option<String> = None;
    let mut pending_extinf: Option<(f64, String, String)> = None;
    let mut pending_yt: Option<Item> = None;
    let mut items = Vec::new();

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.eq_ignore_ascii_case("#EXTM3U") {
            continue;
        }
        if let Some(name) = line.strip_prefix("#PLAYLIST:") {
            let trimmed = name.trim();
            if !trimmed.is_empty() {
                playlist_title = Some(trimmed.to_string());
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("#EXTINF:") {
            if let Some((dur_str, disp)) = rest.split_once(',') {
                let dur = dur_str
                    .split_whitespace()
                    .next()
                    .and_then(|s| s.parse::<f64>().ok())
                    .unwrap_or(0.0)
                    .max(0.0);
                let (artist, title) = match disp.split_once(" - ") {
                    Some((a, t)) => (a.trim().to_string(), t.trim().to_string()),
                    None => (String::new(), disp.trim().to_string()),
                };
                pending_extinf = Some((dur, artist, title));
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("#KODA-YT:") {
            let parts: Vec<&str> = rest.split('\t').collect();
            if parts.len() >= 3 && crate::connect::is_valid_yt_id(parts[0].trim()) {
                let id = parts[0].trim().to_string();
                let artist = parts[1].trim().to_string();
                let title = parts[2].trim().to_string();
                let album = parts.get(3).copied().unwrap_or("").trim().to_string();
                let duration = parts
                    .get(4)
                    .and_then(|s| s.trim().parse::<f64>().ok())
                    .unwrap_or(0.0)
                    .max(0.0);
                let thumbnail = parts
                    .get(5)
                    .map(|s| s.trim().to_string())
                    .filter(|s| s.starts_with("https://"));
                pending_yt = Some(Item::YouTube {
                    id,
                    title,
                    artist,
                    album,
                    duration,
                    thumbnail,
                });
            }
            continue;
        }
        if line.starts_with('#') {
            continue;
        }

        let ext = pending_extinf.take();
        if let Some(yt_item) = pending_yt.take() {
            items.push(yt_item);
            continue;
        }

        if let Some(yt_id) = extract_youtube_video_id(line) {
            let (duration, artist, title) =
                ext.unwrap_or_else(|| (0.0, String::new(), format!("YouTube ({yt_id})")));
            items.push(Item::YouTube {
                id: yt_id,
                title,
                artist,
                album: String::new(),
                duration,
                thumbnail: None,
            });
            continue;
        }

        let raw_path = line.strip_prefix("file:///").or_else(|| line.strip_prefix("file://")).unwrap_or(line);
        let candidate = PathBuf::from(raw_path);
        let full_path = if candidate.is_absolute() {
            candidate
        } else if let Some(base) = base_dir {
            base.join(candidate)
        } else {
            candidate
        };
        let fallback_title = full_path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| line.to_string());
        let (duration, artist, title) = ext.unwrap_or((0.0, String::new(), fallback_title));
        items.push(Item::Local {
            path: full_path,
            title,
            artist,
            album: String::new(),
            duration,
            art_key: String::new(),
        });
    }

    (playlist_title, items)
}

fn extract_youtube_video_id(url: &str) -> Option<String> {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return None;
    }
    if let Some(idx) = url.find("v=") {
        let rest = &url[idx + 2..];
        let id = rest.split(['&', '#', '/', '?']).next().unwrap_or("");
        if crate::connect::is_valid_yt_id(id) {
            return Some(id.to_string());
        }
    }
    if let Some(idx) = url.find("youtu.be/") {
        let rest = &url[idx + 9..];
        let id = rest.split(['&', '#', '/', '?']).next().unwrap_or("");
        if crate::connect::is_valid_yt_id(id) {
            return Some(id.to_string());
        }
    }
    None
}

/// Extracts a YouTube / YouTube Music playlist ID (`PL...`, `OLAK5uy_...`, `RDCLAK5uy_...`) from a URL or ID.
pub fn extract_youtube_playlist_id(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    let raw_id = if let Some(idx) = trimmed.find("list=") {
        trimmed[idx + 5..].split(['&', '#', ' ', '/']).next().unwrap_or("")
    } else if !trimmed.contains('/') && !trimmed.contains(' ') && trimmed.len() >= 10 {
        trimmed
    } else {
        return None;
    };
    let clean = raw_id.strip_prefix("VL").unwrap_or(raw_id);
    ((10..=120).contains(&clean.len())
        && clean
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'))
    .then(|| clean.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_round_trip_through_json() {
        let list = Playlist {
            id: 1,
            name: "Mix".into(),
            items: vec![
                Item::Local { path: "a.mp3".into(), title: "A".into(), artist: "X".into(), album: String::new(), duration: 3.0, art_key: "k".into() },
                Item::YouTube { id: "abc".into(), title: "B".into(), artist: "Y".into(), album: String::new(), duration: 4.0, thumbnail: None },
            ],
        };
        let json = serde_json::to_string(&list).unwrap();
        let back: Playlist = serde_json::from_str(&json).unwrap();
        assert_eq!(back.items, list.items);
        assert!(json.contains("\"kind\":\"youtube\""));
    }

    #[test]
    fn favourites_come_first_and_stay() {
        let mut lists = vec![Playlist { id: 3, name: "Mix".into(), items: vec![] }];
        with_favorites(&mut lists);
        assert_eq!(lists[0].id, FAVORITES);
        assert_eq!(lists[1].id, 3);
        with_favorites(&mut lists);
        assert_eq!(lists.len(), 2, "never duplicated");
        assert_eq!(next_id(&lists), 4);
    }

    #[test]
    fn names_do_not_collide() {
        let lists = vec![Playlist { id: 1, name: "Lista 1".into(), items: vec![] }];
        assert_eq!(next_name(&lists), "Lista 2");
        assert_eq!(next_id(&lists), 2);
    }

    #[test]
    fn m3u8_round_trips_local_and_youtube_tracks() {
        let pl = Playlist {
            id: 2,
            name: "Viaje Nocturno".into(),
            items: vec![
                Item::Local {
                    path: PathBuf::from("C:/Music/Amaarae - Disguise.flac"),
                    title: "Disguise".into(),
                    artist: "Amaarae".into(),
                    album: "Fountain Baby".into(),
                    duration: 170.0,
                    art_key: String::new(),
                },
                Item::YouTube {
                    id: "JseJETvMtHY".into(),
                    title: "Disguise (Remix) (feat. 6LACK)".into(),
                    artist: "Amaarae".into(),
                    album: "roses are red".into(),
                    duration: 171.0,
                    thumbnail: Some("https://i.ytimg.com/vi/JseJETvMtHY/hqdefault.jpg".into()),
                },
            ],
        };
        let exported = export_m3u8(&pl);
        let (title, parsed) = import_m3u8(&exported, None);
        assert_eq!(title.as_deref(), Some("Viaje Nocturno"));
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[1], pl.items[1]);
        assert_eq!(
            extract_youtube_playlist_id("https://music.youtube.com/playlist?list=PL1234567890abcdef&si=xyz"),
            Some("PL1234567890abcdef".into())
        );
    }
}
