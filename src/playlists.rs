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
    dirs::config_dir().unwrap_or_else(std::env::temp_dir).join("zuno-vlc").join("playlists.json")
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
}
