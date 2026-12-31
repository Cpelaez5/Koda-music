//! Local playlists: stored on disk, no account. Items can be local files or YouTube tracks and
//! keep their own metadata, so a list still reads correctly offline or after a file moves.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Playlist {
    pub id: u64,
    pub name: String,
    pub items: Vec<Item>,
    /// Set on lists that follow an account (see `merge_linked`): Koda refreshes them from there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
    /// Shown in the side bar. `None`: the default (see `is_pinned`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned: Option<bool>,
    /// The user named it: a sync keeps that name (a linked list still follows its songs).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub renamed: bool,
    /// YouTube ids of songs the account no longer lists because YouTube took them down (or closed
    /// them in this country): they stay in the list, marked, instead of vanishing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unavailable: Vec<String>,
    /// Edited with friends: the mark of its record (see `shared_ui`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared: Option<String>,
    /// Of the community: its address (see `community_ui`). Koda refreshes it from there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub community: Option<String>,
    /// Copied once from another service, and the user's own since then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brought: Option<Service>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Service {
    YouTube,
    Spotify,
}

impl Playlist {
    /// Which icon it carries (`Marks` in the UI), and its card's menu.
    pub fn kind(&self) -> &'static str {
        match self {
            _ if self.id == FAVORITES => "favorites",
            Playlist { community: Some(_), .. } => "community",
            Playlist { shared: Some(_), .. } => "shared",
            Playlist { origin: Some(_), .. } => "ytlist",
            Playlist { brought: Some(Service::YouTube), .. } => "youtube",
            Playlist { brought: Some(Service::Spotify), .. } => "spotify",
            _ => "mylist",
        }
    }

    /// The same in words, next to the icon.
    pub fn kind_name(&self) -> Option<&'static str> {
        match self.kind() {
            "community" => Some("Comunidad"),
            "shared" => Some("Compartida"),
            "ytlist" | "youtube" => Some("YouTube Music"),
            "spotify" => Some("Spotify"),
            _ => None,
        }
    }

    /// It fills itself from somewhere else: its songs are not put in order nor taken out here.
    pub fn follows(&self) -> bool {
        self.origin.is_some() || self.community.is_some()
    }

    /// In the side bar: "Mis favoritos" always; the user's own lists unless unpinned; lists that
    /// come from an account only when pinned (an account can bring many).
    pub fn is_pinned(&self) -> bool {
        self.id == FAVORITES || self.pinned.unwrap_or(self.origin.is_none())
    }
}

/// Where a linked list comes from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "service", rename_all = "lowercase")]
pub enum Origin {
    /// A YouTube Music playlist of the signed-in account (`ytm::LIKED_ID` for its liked songs).
    YouTubeMusic { id: String },
}

/// A list as the account has it now (see `merge_linked`).
pub struct LinkedList {
    pub origin: Origin,
    pub name: String,
    pub items: Vec<Item>,
    /// See `Playlist::unavailable`.
    pub unavailable: Vec<String>,
}

/// YouTube ids `ours` has and `theirs` doesn't.
pub fn missing_ids(ours: &[Item], theirs: &[Item]) -> Vec<String> {
    let listed: std::collections::HashSet<&str> = theirs.iter().filter_map(Item::youtube_id).collect();
    ours.iter().filter_map(Item::youtube_id).filter(|id| !listed.contains(id)).map(str::to_string).collect()
}

/// The account's songs plus the ones from `ours` that `keep` says, each after the song it followed.
pub fn with_kept(ours: &[Item], theirs: Vec<Item>, keep: impl Fn(&str) -> bool) -> Vec<Item> {
    let missing: std::collections::HashSet<String> = missing_ids(ours, &theirs).into_iter().collect();
    let mut merged = theirs;
    let mut previous: Option<&str> = None;
    for item in ours {
        let Some(id) = item.youtube_id() else { continue };
        if missing.contains(id) {
            if !keep(id) {
                continue;
            }
            let at = previous.and_then(|p| merged.iter().position(|m| m.youtube_id() == Some(p))).map_or(0, |i| i + 1);
            merged.insert(at, item.clone());
        }
        previous = Some(id);
    }
    merged
}

/// What a sync changed, for the message the user reads.
#[derive(Debug, Default, PartialEq)]
pub struct LinkedChanges {
    pub added: usize,
    pub updated: usize,
}

/// The share of `theirs` that `ours` already has (by song).
fn overlap(ours: &[Item], theirs: &[Item]) -> f64 {
    if theirs.is_empty() {
        return 0.0;
    }
    let shared = theirs.iter().filter(|item| ours.contains(item)).count();
    shared as f64 / theirs.len() as f64
}

/// Brings the account's lists into Koda: a list seen before gets the account's name and songs, a
/// new one is created. Nothing is ever deleted: a list removed from the account stays in Koda,
/// and the user's own lists are not touched.
pub fn merge_linked(lists: &mut Vec<Playlist>, remote: Vec<LinkedList>) -> LinkedChanges {
    let mut changes = LinkedChanges::default();
    for linked in remote {
        // A Koda version that didn't know about linked lists saved them without their link: the
        // same list (same name, mostly the same songs) is adopted again rather than duplicated.
        if !lists.iter().any(|p| p.origin.as_ref() == Some(&linked.origin)) {
            if let Some(lost) = lists.iter_mut().find(|p| p.origin.is_none() && p.id != FAVORITES && p.name == linked.name && overlap(&p.items, &linked.items) >= 0.5) {
                lost.origin = Some(linked.origin.clone());
            }
        }
        match lists.iter_mut().find(|p| p.origin.as_ref() == Some(&linked.origin)) {
            Some(existing) => {
                // A list the user renamed keeps their name; its songs still follow the account.
                let name_changed = !existing.renamed && existing.name != linked.name;
                if name_changed || existing.items != linked.items || existing.unavailable != linked.unavailable {
                    if name_changed {
                        existing.name = linked.name;
                    }
                    existing.items = linked.items;
                    existing.unavailable = linked.unavailable;
                    changes.updated += 1;
                }
            }
            None => {
                let id = next_id(lists);
                lists.push(Playlist { community: None, brought: None, shared: None, unavailable: linked.unavailable, pinned: None, renamed: false, id, name: linked.name, items: linked.items, origin: Some(linked.origin) });
                changes.added += 1;
            }
        }
    }
    changes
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

impl Item {
    /// The same song, whatever is known of it now (a length measured again, another cover).
    pub fn same(&self, other: &Item) -> bool {
        match (self, other) {
            (Item::Local { path: a, .. }, Item::Local { path: b, .. }) => a == b,
            (Item::YouTube { id: a, .. }, Item::YouTube { id: b, .. }) => a == b,
            _ => false,
        }
    }

    pub fn youtube_id(&self) -> Option<&str> {
        match self {
            Item::YouTube { id, .. } => Some(id),
            Item::Local { .. } => None,
        }
    }
}

/// "Mis favoritos": always present, always first, filled with the heart. Never renamed or
/// deleted. (Other lists get ids from 1.)
pub const FAVORITES: u64 = 0;
pub const FAVORITES_NAME: &str = "Mis favoritos";

fn path() -> PathBuf {
    crate::paths::config().join("playlists.json")
}

pub fn load() -> Vec<Playlist> {
    let path = path();
    let mut lists = Vec::new();
    if let Ok(text) = std::fs::read(&path) {
        let whole;
        (lists, whole) = read(&text);
        if !whole {
            // The next save would write over it: what could not be read stays beside.
            let _ = std::fs::copy(&path, path.with_extension("damaged.json"));
        }
    }
    with_favorites(&mut lists);
    lists
}

/// The lists in this text, and whether it could all be read: a song nobody understands takes
/// neither its list nor the others with it.
fn read(text: &[u8]) -> (Vec<Playlist>, bool) {
    if let Ok(lists) = serde_json::from_slice(text) {
        return (lists, true);
    }
    let Ok(lists) = serde_json::from_slice::<Vec<serde_json::Value>>(text) else { return (Vec::new(), false) };
    let sound = |mut list: serde_json::Value| {
        if let Some(items) = list.get_mut("items").and_then(|i| i.as_array_mut()) {
            items.retain(|i| Item::deserialize(i).is_ok());
        }
        serde_json::from_value(list).ok()
    };
    (lists.into_iter().filter_map(sound).collect(), false)
}

/// Puts "Mis favoritos" first, creating it when missing.
pub fn with_favorites(lists: &mut Vec<Playlist>) {
    let favorites = match lists.iter().position(|p| p.id == FAVORITES) {
        Some(index) => lists.remove(index),
        None => Playlist { community: None, brought: None, shared: None, unavailable: Vec::new(), pinned: None, renamed: false, id: FAVORITES, name: FAVORITES_NAME.into(), items: Vec::new(), origin: None },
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
    // Phone keyboards may capitalise parts of a link; only the id is case-sensitive.
    let raw_id = if let Some(idx) = trimmed.to_ascii_lowercase().find("list=") {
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

/// What to call a list that came from someone: like theirs, or with a number when one of mine is
/// called so. `None`: the same list was already saved.
pub fn name_for(mine: &[Playlist], name: &str, items: &[Item]) -> Option<String> {
    let numbered = |n: usize| if n == 1 { name.to_string() } else { format!("{name} ({n})") };
    for n in 1.. {
        let called = numbered(n);
        match mine.iter().find(|p| p.name == called) {
            None => return Some(called),
            // Not the whole song: the address of its cover changes from one day to another.
            Some(p) if p.items.iter().map(crate::shared::mark).eq(items.iter().map(crate::shared::mark)) => return None,
            Some(_) => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_list_says_where_it_comes_from() {
        let list = |more: &str| serde_json::from_str::<Playlist>(&format!(r#"{{"id":7,"name":"Mix","items":[]{more}}}"#)).unwrap();
        for (more, kind, name) in [
            ("", "mylist", None),
            (r#","brought":"spotify""#, "spotify", Some("Spotify")),
            (r#","brought":"youtube""#, "youtube", Some("YouTube Music")),
            (r#","origin":{"service":"youtubemusic","id":"PL1"}"#, "ytlist", Some("YouTube Music")),
            (r#","shared":"m""#, "shared", Some("Compartida")),
            // What it is now comes before where its songs came from.
            (r#","brought":"spotify","community":"a""#, "community", Some("Comunidad")),
        ] {
            let list = list(more);
            assert_eq!((list.kind(), list.kind_name()), (kind, name), "{more}");
            let again: Playlist = serde_json::from_str(&serde_json::to_string(&list).unwrap()).unwrap();
            assert_eq!(again.kind(), kind);
        }
        let mut own = list("");
        own.id = FAVORITES;
        assert_eq!(own.kind(), "favorites");
    }

    #[test]
    fn a_list_from_someone_is_saved_once_and_never_over_mine() {
        let song = |n: u32| Item::Local { path: format!("{n}.mp3").into(), title: n.to_string(), artist: String::new(), album: String::new(), duration: 1.0, art_key: String::new() };
        let list = |name: &str, items: Vec<Item>| Playlist { community: None, brought: None, shared: None, unavailable: Vec::new(), pinned: None, renamed: false, id: 1, name: name.into(), items, origin: None };
        let mut mine = vec![list("Viaje", vec![song(1)])];
        assert_eq!(name_for(&mine, "Playa", &[song(1)]).as_deref(), Some("Playa"));
        assert_eq!(name_for(&mine, "Viaje", &[song(1)]), None);
        assert_eq!(name_for(&mine, "Viaje", &[song(2)]).as_deref(), Some("Viaje (2)"));
        mine.push(list("Viaje (2)", vec![song(2)]));
        assert_eq!(name_for(&mine, "Viaje", &[song(2)]), None);
        assert_eq!(name_for(&mine, "Viaje", &[song(3)]).as_deref(), Some("Viaje (3)"));
    }

    #[test]
    fn what_cannot_be_read_takes_nothing_else_with_it() {
        let song = |kind: &str| format!(r#"{{"kind":"{kind}","path":"a.mp3","title":"a","artist":"b","album":"c","duration":1.0,"art_key":""}}"#);
        let text = format!(r#"[{{"id":0,"name":"F","items":[{},{}]}},{{"name":3}},{{"id":2,"name":"G","items":[]}}]"#, song("local"), song("tape"));
        let (lists, whole) = read(text.as_bytes());
        assert!(!whole);
        assert_eq!(lists.iter().map(|l| (l.id, l.items.len())).collect::<Vec<_>>(), [(0, 1), (2, 0)]);
        assert!(matches!(read(br#"[{"id":0,"na"#), (l, false) if l.is_empty()));
        assert!(matches!(read(b"[]"), (l, true) if l.is_empty()));
    }

    #[test]
    fn linked_lists_follow_the_account_and_never_delete() {
        use super::{merge_linked, LinkedChanges, LinkedList, Origin};
        let yt = |id: &str| Item::YouTube { id: id.into(), title: id.into(), artist: "A".into(), album: String::new(), duration: 1.0, thumbnail: None };
        let origin = |id: &str| Origin::YouTubeMusic { id: id.into() };
        let mut lists = vec![
            Playlist { community: None, brought: None, shared: None, unavailable: Vec::new(), pinned: None, renamed: false, id: 0, name: "Mis favoritos".into(), items: vec![yt("fav")], origin: None },
            Playlist { community: None, brought: None, shared: None, unavailable: Vec::new(), pinned: None, renamed: false, id: 1, name: "Mía".into(), items: vec![yt("x")], origin: None },
            Playlist { community: None, brought: None, shared: None, unavailable: Vec::new(), pinned: None, renamed: false, id: 2, name: "Viaje".into(), items: vec![yt("a")], origin: Some(origin("PL1")) },
            Playlist { community: None, brought: None, shared: None, unavailable: Vec::new(), pinned: None, renamed: false, id: 3, name: "Borrada en la cuenta".into(), items: vec![yt("z")], origin: Some(origin("PLgone")) },
        ];
        let changes = merge_linked(
            &mut lists,
            vec![
                LinkedList { origin: origin("PL1"), unavailable: Vec::new(), name: "Viaje 2026".into(), items: vec![yt("a"), yt("b")] },
                LinkedList { origin: origin("LM"), unavailable: Vec::new(), name: "Me gusta".into(), items: vec![yt("c")] },
            ],
        );
        assert_eq!(changes, LinkedChanges { added: 1, updated: 1 });
        assert_eq!(lists.len(), 5, "nothing deleted, one added");
        assert_eq!(lists[2].name, "Viaje 2026");
        assert_eq!(lists[2].items.len(), 2);
        assert_eq!(lists[2].id, 2, "a linked list keeps its Koda id");
        assert_eq!(lists[1].items, vec![yt("x")], "the user's own list is untouched");
        assert_eq!(lists[3].name, "Borrada en la cuenta", "a list gone from the account stays");
        assert_eq!(lists[4].origin, Some(origin("LM")));
        assert_eq!(lists[4].id, 4);

        let again = merge_linked(&mut lists, vec![LinkedList { origin: origin("PL1"), unavailable: Vec::new(), name: "Viaje 2026".into(), items: vec![yt("a"), yt("b")] }]);
        assert_eq!(again, LinkedChanges::default(), "an unchanged account changes nothing");

        // Renamed in Koda: the name stays, the songs follow, and there is still one list.
        lists[2].name = "Mi viaje".into();
        lists[2].renamed = true;
        let renamed = merge_linked(&mut lists, vec![LinkedList { origin: origin("PL1"), unavailable: Vec::new(), name: "Viaje 2026".into(), items: vec![yt("a"), yt("b"), yt("c")] }]);
        assert_eq!(renamed, LinkedChanges { added: 0, updated: 1 });
        assert_eq!(lists[2].name, "Mi viaje");
        assert_eq!(lists[2].items.len(), 3);
        assert_eq!(lists.iter().filter(|p| p.origin == Some(origin("PL1"))).count(), 1, "no duplicate");
        assert!(!lists[2].is_pinned(), "account lists start out of the side bar");
        assert!(lists[1].is_pinned() && lists[0].is_pinned(), "own lists and favourites are in it");

        // Saved by an older Koda without its link: adopted again, not duplicated. A list of the
        // user's own with the same name but other songs is left alone.
        let mut stripped = vec![
            Playlist { community: None, brought: None, shared: None, unavailable: Vec::new(), pinned: None, renamed: false, id: 1, name: "Viaje".into(), items: vec![yt("a"), yt("b"), yt("c")], origin: None },
            Playlist { community: None, brought: None, shared: None, unavailable: Vec::new(), pinned: None, renamed: false, id: 2, name: "Fiesta".into(), items: vec![yt("p")], origin: None },
        ];
        let adopted = merge_linked(
            &mut stripped,
            vec![
                LinkedList { origin: origin("PLv"), unavailable: Vec::new(), name: "Viaje".into(), items: vec![yt("a"), yt("b"), yt("c"), yt("d")] },
                LinkedList { origin: origin("PLf"), unavailable: Vec::new(), name: "Fiesta".into(), items: vec![yt("q"), yt("r")] },
            ],
        );
        assert_eq!(stripped.len(), 3, "Viaje adopted, Fiesta (other songs) gets its own list");
        assert_eq!(stripped[0].origin, Some(origin("PLv")));
        assert_eq!(stripped[0].items.len(), 4);
        assert_eq!(stripped[1].origin, None, "the user's own Fiesta is untouched");
        assert_eq!(adopted, LinkedChanges { added: 1, updated: 1 });

        let json = serde_json::to_string(&lists).unwrap();
        let back: Vec<Playlist> = serde_json::from_str(&json).unwrap();
        assert_eq!(back[2].origin, Some(origin("PL1")));
        let old: Vec<Playlist> = serde_json::from_str(r#"[{"id":1,"name":"Antigua","items":[]}]"#).unwrap();
        assert_eq!(old[0].origin, None, "lists saved before keep loading");
    }

    #[test]
    fn songs_youtube_took_down_stay_in_their_place() {
        let yt = |id: &str| Item::YouTube { id: id.into(), title: id.into(), artist: "A".into(), album: String::new(), duration: 1.0, thumbnail: None };
        let ids = |items: &[Item]| items.iter().filter_map(Item::youtube_id).collect::<Vec<_>>().join("");
        let ours = [yt("a"), yt("b"), yt("c"), yt("d"), yt("e")];
        // New song "n"; "b" and "c" are gone from YouTube, "e" was removed by the user.
        let theirs = vec![yt("n"), yt("a"), yt("d")];
        assert_eq!(missing_ids(&ours, &theirs), ["b", "c", "e"]);
        assert_eq!(ids(&with_kept(&ours, theirs.clone(), |id| id != "e")), "nabcd");
        assert_eq!(ids(&with_kept(&ours, theirs, |_| false)), "nad");
        assert_eq!(ids(&with_kept(&ours, vec![yt("e")], |id| id == "a")), "ae", "the first one stays first");
    }

    #[test]
    fn items_round_trip_through_json() {
        let list = Playlist {
            community: None,
            brought: None,
            unavailable: Vec::new(),
            pinned: None,
            renamed: false,
            id: 1,
            origin: None,
            shared: None,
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
        let mut lists = vec![Playlist { community: None, brought: None, shared: None, unavailable: Vec::new(), pinned: None, renamed: false, id: 3, name: "Mix".into(), items: vec![], origin: None }];
        with_favorites(&mut lists);
        assert_eq!(lists[0].id, FAVORITES);
        assert_eq!(lists[1].id, 3);
        with_favorites(&mut lists);
        assert_eq!(lists.len(), 2, "never duplicated");
        assert_eq!(next_id(&lists), 4);
    }

    #[test]
    fn names_do_not_collide() {
        let lists = vec![Playlist { community: None, brought: None, shared: None, unavailable: Vec::new(), pinned: None, renamed: false, id: 1, name: "Lista 1".into(), items: vec![], origin: None }];
        assert_eq!(next_name(&lists), "Lista 2");
        assert_eq!(next_id(&lists), 2);
    }

    #[test]
    fn m3u8_round_trips_local_and_youtube_tracks() {
        let pl = Playlist {
            community: None,
            brought: None,
            unavailable: Vec::new(),
            pinned: None,
            renamed: false,
            id: 2,
            origin: None,
            shared: None,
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
