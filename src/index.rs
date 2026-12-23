//! Local library: scans music folders, reads tags, and groups songs by album / artist / genre.
//!
//! The index is cached as JSON keyed by path + mtime, so startup shows the library immediately
//! and a rescan only re-reads files that changed.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use lofty::file::{AudioFile, TaggedFileExt};
use lofty::prelude::ItemKey;
use lofty::tag::Accessor;
use serde::{Deserialize, Serialize};

use crate::library::is_audio;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Song {
    pub path: PathBuf,
    pub mtime: u64,
    pub title: String,
    pub artist: String,
    pub album_artist: String,
    pub album: String,
    pub genre: String,
    pub year: Option<u32>,
    pub track: Option<u32>,
    pub disc: Option<u32>,
    pub duration: f64,
}

fn mtime(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs())
}

impl Song {
    pub fn read(path: &Path) -> Song {
        let mut song = Song { path: path.to_path_buf(), mtime: mtime(path), ..Default::default() };
        if let Ok(file) = lofty::read_from_path(path) {
            song.duration = file.properties().duration().as_secs_f64();
            if let Some(tag) = file.primary_tag().or_else(|| file.first_tag()) {
                let text = |value: Option<std::borrow::Cow<str>>| value.map(|v| v.trim().to_string()).unwrap_or_default();
                song.title = text(tag.title());
                song.artist = text(tag.artist());
                song.album = text(tag.album());
                song.genre = text(tag.genre());
                song.album_artist = tag.get_string(ItemKey::AlbumArtist).unwrap_or_default().trim().to_string();
                song.track = tag.track();
                song.disc = tag.disk();
                song.year = [ItemKey::Year, ItemKey::RecordingDate, ItemKey::OriginalReleaseDate]
                    .into_iter()
                    .filter_map(|key| tag.get_string(key))
                    .find_map(|value| value.get(..4).and_then(|y| y.parse().ok()));
            }
        }
        song
    }

    /// A letter was lost when its tags were written (see `youtube::repair_tags`).
    pub fn is_damaged(&self) -> bool {
        [&self.title, &self.artist, &self.album, &self.album_artist, &self.genre].iter().any(|t| t.contains('\u{fffd}'))
    }

    pub fn display_title(&self) -> String {
        if self.title.is_empty() {
            self.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
        } else {
            self.title.clone()
        }
    }

    pub fn display_artist(&self) -> &str {
        if self.artist.is_empty() { "Artista desconocido" } else { &self.artist }
    }

    /// Who the album belongs to: the album artist, else the first credited artist.
    pub fn owner(&self) -> String {
        if !self.album_artist.is_empty() {
            self.album_artist.clone()
        } else {
            split_artists(&self.artist).into_iter().next().unwrap_or_else(|| "Artista desconocido".into())
        }
    }

    /// Groups tracks of one release; also the artwork cache key.
    pub fn album_key(&self) -> String {
        if self.album.is_empty() {
            return format!("file:{}", self.path.display());
        }
        format!("{}\u{1f}{}", normalize(&self.owner()), normalize(&self.album))
    }

    pub fn artists(&self) -> Vec<String> {
        let mut names = split_artists(&self.artist);
        if !self.album_artist.is_empty() {
            for name in split_artists(&self.album_artist) {
                if !names.iter().any(|n| normalize(n) == normalize(&name)) {
                    names.push(name);
                }
            }
        }
        if names.is_empty() {
            names.push("Artista desconocido".into());
        }
        names
    }

    pub fn genres(&self) -> Vec<String> {
        let mut genres: Vec<String> = self
            .genre
            .split([';', '/', ',', '|', '\0'])
            .map(clean_genre)
            .filter(|g| !g.is_empty())
            .collect();
        let mut seen = std::collections::HashSet::new();
        genres.retain(|g| seen.insert(genre_key(g)));
        if genres.is_empty() {
            genres.push("Sin género".into());
        }
        genres
    }

    pub fn matches(&self, needle: &str) -> bool {
        needle.is_empty()
            || [&self.title, &self.artist, &self.album, &self.album_artist, &self.genre]
                .iter()
                .any(|field| field.to_lowercase().contains(needle))
            || (self.title.is_empty() && self.display_title().to_lowercase().contains(needle))
    }
}

pub fn normalize(text: &str) -> String {
    text.trim().to_lowercase()
}

/// "Pharrell Williams & Swae Lee feat. Rauw" → three artists. Commas are left alone on purpose:
/// too many real names contain one ("Tyler, The Creator").
pub fn split_artists(text: &str) -> Vec<String> {
    let mut parts = vec![text.to_string()];
    for separator in [";", " / ", " & ", " feat. ", " feat ", " ft. ", " ft ", " featuring ", " Feat. ", " Ft. ", " FEAT. "] {
        parts = parts.iter().flat_map(|p| p.split(separator).map(str::to_string).collect::<Vec<_>>()).collect();
    }
    parts.into_iter().map(|p| p.trim().trim_matches(['(', ')']).trim().to_string()).filter(|p| !p.is_empty()).collect()
}

/// ID3v1 numeric genres and stray decoration.
fn clean_genre(raw: &str) -> String {
    let raw = raw.trim().trim_matches(['(', ')', '[', ']']).trim();
    if let Ok(number) = raw.parse::<usize>() {
        return ID3_GENRES.get(number).map(|g| g.to_string()).unwrap_or_default();
    }
    raw.to_string()
}

/// "Hip-Hop", "hip hop" and "HipHop" are one genre.
pub fn genre_key(genre: &str) -> String {
    let key: String = genre.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect();
    match key.as_str() {
        "rap" | "hiphoprap" | "raphiphop" => "hiphop".into(),
        "rnb" | "randb" | "rhythmandblues" => "rb".into(),
        "reggaeton" | "regueton" | "reguetón" => "reggaeton".into(),
        _ => key,
    }
}

const ID3_GENRES: [&str; 80] = [
    "Blues", "Classic Rock", "Country", "Dance", "Disco", "Funk", "Grunge", "Hip-Hop", "Jazz", "Metal", "New Age",
    "Oldies", "Other", "Pop", "R&B", "Rap", "Reggae", "Rock", "Techno", "Industrial", "Alternative", "Ska",
    "Death Metal", "Pranks", "Soundtrack", "Euro-Techno", "Ambient", "Trip-Hop", "Vocal", "Jazz+Funk", "Fusion",
    "Trance", "Classical", "Instrumental", "Acid", "House", "Game", "Sound Clip", "Gospel", "Noise",
    "Alternative Rock", "Bass", "Soul", "Punk", "Space", "Meditative", "Instrumental Pop", "Instrumental Rock",
    "Ethnic", "Gothic", "Darkwave", "Techno-Industrial", "Electronic", "Pop-Folk", "Eurodance", "Dream",
    "Southern Rock", "Comedy", "Cult", "Gangsta", "Top 40", "Christian Rap", "Pop/Funk", "Jungle",
    "Native American", "Cabaret", "New Wave", "Psychedelic", "Rave", "Showtunes", "Trailer", "Lo-Fi", "Tribal",
    "Acid Punk", "Acid Jazz", "Polka", "Retro", "Musical", "Rock & Roll", "Hard Rock",
];

// ---------------------------------------------------------------------------------------------
// Scanning and cache
// ---------------------------------------------------------------------------------------------

fn cache_path() -> PathBuf {
    crate::paths::cache().join("library.json")
}

pub fn load_cache() -> Vec<Song> {
    std::fs::read(cache_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn save_cache(songs: &[Song]) {
    let path = cache_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(json) = serde_json::to_vec(songs) {
        let _ = std::fs::write(path, json);
    }
}

/// Walks `roots`, reusing `known` entries whose mtime is unchanged. Tags are read on a few
/// threads: it is mostly disk-bound, and a cold scan of thousands of files should take seconds.
pub fn scan(roots: &[PathBuf], known: &[Song]) -> Vec<Song> {
    let known: HashMap<&Path, &Song> = known.iter().map(|s| (s.path.as_path(), s)).collect();
    let mut files: Vec<PathBuf> = roots
        .iter()
        .flat_map(|root| walkdir::WalkDir::new(root).follow_links(true).into_iter().filter_map(Result::ok))
        .filter(|e| e.file_type().is_file() && is_audio(e.path()))
        .map(|e| e.into_path())
        .collect();
    files.sort();
    files.dedup();

    let (reuse, fresh): (Vec<_>, Vec<_>) =
        files.into_iter().partition(|path| known.get(path.as_path()).is_some_and(|s| s.mtime == mtime(path)));
    let mut songs: Vec<Song> = reuse.iter().map(|p| known[p.as_path()].clone()).collect();

    let workers = std::thread::available_parallelism().map_or(4, |n| n.get().min(8));
    let chunk = fresh.len().div_ceil(workers).max(1);
    std::thread::scope(|scope| {
        let handles: Vec<_> = fresh
            .chunks(chunk)
            .map(|paths| scope.spawn(move || paths.iter().map(|p| Song::read(p)).collect::<Vec<_>>()))
            .collect();
        for handle in handles {
            songs.extend(handle.join().unwrap_or_default());
        }
    });
    songs.sort_by(|a, b| a.path.cmp(&b.path));
    songs
}

// ---------------------------------------------------------------------------------------------
// Grouping
// ---------------------------------------------------------------------------------------------

pub struct Group {
    pub key: String,
    pub title: String,
    pub subtitle: String,
    /// Indices into the song list, already in play order.
    pub songs: Vec<usize>,
    /// Song whose artwork represents the group.
    pub cover: usize,
}

fn sort_album_tracks(songs: &[Song], indices: &mut [usize]) {
    indices.sort_by(|&a, &b| {
        let (a, b) = (&songs[a], &songs[b]);
        (a.disc.unwrap_or(1), a.track.unwrap_or(u32::MAX), a.display_title().to_lowercase())
            .cmp(&(b.disc.unwrap_or(1), b.track.unwrap_or(u32::MAX), b.display_title().to_lowercase()))
    });
}

pub fn albums(songs: &[Song]) -> Vec<Group> {
    let mut map: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, song) in songs.iter().enumerate().filter(|(_, s)| !s.album.is_empty()) {
        map.entry(song.album_key()).or_default().push(i);
    }
    let mut groups: Vec<Group> = map
        .into_iter()
        .map(|(key, mut indices)| {
            sort_album_tracks(songs, &mut indices);
            let first = &songs[indices[0]];
            let year = indices.iter().find_map(|&i| songs[i].year);
            let subtitle = match year {
                Some(year) => format!("{}  ·  {year}", first.owner()),
                None => first.owner(),
            };
            Group { key, title: first.album.clone(), subtitle, cover: indices[0], songs: indices }
        })
        .collect();
    groups.sort_by_key(|g| (normalize(&g.subtitle), normalize(&g.title)));
    groups
}

fn grouped_by(songs: &[Song], names: impl Fn(&Song) -> Vec<String>, key: impl Fn(&str) -> String) -> Vec<Group> {
    let mut map: BTreeMap<String, (HashMap<String, usize>, Vec<usize>)> = BTreeMap::new();
    for (i, song) in songs.iter().enumerate() {
        for name in names(song) {
            let entry = map.entry(key(&name)).or_default();
            *entry.0.entry(name).or_default() += 1;
            entry.1.push(i);
        }
    }
    map.into_iter()
        .map(|(key, (spellings, mut indices))| {
            // The spelling most files agree on is the one shown.
            let title = spellings.into_iter().max_by_key(|(_, n)| *n).map(|(s, _)| s).unwrap_or_default();
            indices.sort_by_key(|&i| (normalize(&songs[i].album), songs[i].disc, songs[i].track, songs[i].display_title()));
            let albums = indices.iter().map(|&i| songs[i].album_key()).collect::<std::collections::HashSet<_>>().len();
            let song_count = indices.len();
            let subtitle = format!(
                "{song_count} {}  ·  {albums} {}",
                if song_count == 1 { "canción" } else { "canciones" },
                if albums == 1 { "álbum" } else { "álbumes" }
            );
            Group { key, title, subtitle, cover: indices[0], songs: indices }
        })
        .collect()
}

pub fn artists(songs: &[Song]) -> Vec<Group> {
    grouped_by(songs, Song::artists, normalize)
}

pub fn genres(songs: &[Song]) -> Vec<Group> {
    let mut groups = grouped_by(songs, Song::genres, genre_key);
    groups.sort_by_key(|g| std::cmp::Reverse(g.songs.len()));
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_collaborations() {
        assert_eq!(split_artists("Pharrell Williams & Swae Lee & Rauw Alejandro"), ["Pharrell Williams", "Swae Lee", "Rauw Alejandro"]);
        assert_eq!(split_artists("Jon Z feat. Almighty"), ["Jon Z", "Almighty"]);
        assert_eq!(split_artists("Tyler, The Creator"), ["Tyler, The Creator"]);
    }

    #[test]
    fn unifies_genre_spellings() {
        assert_eq!(genre_key("Hip-Hop"), genre_key("hip hop"));
        assert_eq!(genre_key("R&B"), genre_key("RnB"));
        let song = Song { genre: "Pop; Latin/(13)".into(), ..Default::default() };
        assert_eq!(song.genres(), ["Pop", "Latin"]);
    }

    #[test]
    fn groups_albums_in_track_order() {
        let song = |title: &str, track| Song {
            title: title.into(),
            album: "Toxicity".into(),
            artist: "System of A Down".into(),
            track: Some(track),
            path: PathBuf::from(title),
            ..Default::default()
        };
        let songs = vec![song("Aerials", 14), song("Prison Song", 1)];
        let albums = albums(&songs);
        assert_eq!(albums.len(), 1);
        assert_eq!(albums[0].songs, [1, 0]);
    }
}
