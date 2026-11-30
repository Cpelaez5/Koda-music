//! Listening history: one line per listen in a local file (nothing leaves the computer), and
//! the summaries built from it (plays, time heard, top songs, artists and genres, streak).
//!
//! A listen counts as a play after 30 s or half the song, whichever comes first (as Last.fm and
//! Spotify do); leaving earlier is a skip. Time heard is the time the song actually sounded:
//! pauses and seeks add nothing.

use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::playlists::Item;

/// Seconds after which a listen counts (or half the song, when that is shorter).
pub const COUNT_AFTER: f64 = 30.0;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Listen {
    /// When it started, Unix seconds.
    pub t: u64,
    /// The song's key (as favourites: "y:<id>" or "f:<path>").
    pub k: String,
    pub title: String,
    pub artist: String,
    #[serde(default)]
    pub genre: String,
    /// Seconds actually heard.
    pub secs: f32,
    pub counted: bool,
    /// How to play it again (and find its cover).
    pub item: Item,
}

fn path() -> PathBuf {
    crate::paths::config().join("history.jsonl")
}

/// Appends a listen on a worker thread (never stalls playback or the UI), or right away when
/// the app is closing.
pub fn record(listen: Listen, wait: bool) {
    if wait {
        append(&listen);
    } else {
        std::thread::spawn(move || append(&listen));
    }
}

fn append(listen: &Listen) {
    let path = path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let (Ok(mut line), Ok(mut file)) = (serde_json::to_vec(listen), std::fs::OpenOptions::new().create(true).append(true).open(&path)) {
        line.push(b'\n');
        let _ = file.write_all(&line);
    }
}

/// Every listen on record (a line that does not parse is skipped, never fatal).
pub fn load() -> Vec<Listen> {
    std::fs::read_to_string(path())
        .map(|text| text.lines().filter_map(|line| serde_json::from_str(line).ok()).collect())
        .unwrap_or_default()
}

pub fn clear() {
    let _ = std::fs::remove_file(path());
}

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Per song: what the song's menu shows.
#[derive(Clone, Copy, Debug, Default)]
pub struct SongStats {
    pub plays: u32,
    pub secs: f64,
    pub last: u64,
}

impl SongStats {
    pub fn add(&mut self, listen: &Listen) {
        if listen.counted {
            self.plays += 1;
        }
        self.secs += listen.secs as f64;
        self.last = self.last.max(listen.t);
    }

    /// "12 veces · 41 min · ayer".
    pub fn line(&self, now: u64, offset: i64) -> String {
        if self.plays == 0 && self.secs < 60.0 {
            return String::new();
        }
        let times = match self.plays {
            1 => "1 vez".to_string(),
            n => format!("{n} veces"),
        };
        format!("{times} · {} · {}", duration(self.secs), when(self.last, now, offset))
    }
}

pub fn per_song(listens: &[Listen]) -> HashMap<String, SongStats> {
    let mut map: HashMap<String, SongStats> = HashMap::new();
    for listen in listens {
        map.entry(listen.k.clone()).or_default().add(listen);
    }
    map
}

/// "3 h 12 min", "41 min", "menos de 1 min".
pub fn duration(secs: f64) -> String {
    if secs < 60.0 {
        return "menos de 1 min".into();
    }
    let minutes = (secs / 60.0).round() as u64;
    match minutes {
        m if m < 60 => format!("{m} min"),
        m if m % 60 == 0 => format!("{} h", m / 60),
        m => format!("{} h {} min", m / 60, m % 60),
    }
}

/// The local day number of a Unix time (`offset`: local minus UTC, in seconds).
fn day(t: u64, offset: i64) -> i64 {
    (t as i64 + offset).div_euclid(86_400)
}

/// "hoy", "ayer", "hace 5 días", "hace 3 semanas", "hace 2 meses".
pub fn when(t: u64, now: u64, offset: i64) -> String {
    match day(now, offset) - day(t, offset) {
        i64::MIN..=0 => "hoy".into(),
        1 => "ayer".into(),
        d @ 2..=13 => format!("hace {d} días"),
        d @ 14..=59 => format!("hace {} semanas", d / 7),
        d @ 60..=729 => format!("hace {} meses", d / 30),
        d => format!("hace {} años", d / 365),
    }
}

/// The time windows of the statistics view.
pub const PERIODS: [(&str, u64); 4] = [("Semana", 7), ("Mes", 30), ("Año", 365), ("Siempre", 0)];

#[derive(Clone, Debug, Default)]
pub struct Top {
    pub title: String,
    pub subtitle: String,
    pub plays: u32,
    pub secs: f64,
    /// A song to play or take the cover from (for artists: their most heard).
    pub item: Option<Item>,
}

#[derive(Clone, Debug, Default)]
pub struct Summary {
    pub plays: u32,
    pub secs: f64,
    pub songs: usize,
    /// Days in a row, up to today (or yesterday), with at least one play.
    pub streak: u32,
    pub tracks: Vec<Top>,
    pub artists: Vec<Top>,
    pub genres: Vec<Top>,
}

/// Totals and top lists for listens in the last `days` days (0: all time).
pub fn summarize(listens: &[Listen], days: u64, now: u64, offset: i64, split_artists: impl Fn(&str) -> Vec<String>) -> Summary {
    let since = if days == 0 { 0 } else { now.saturating_sub(days * 86_400) };
    let mut summary = Summary::default();
    let mut tracks: HashMap<&str, Top> = HashMap::new();
    let mut artists: HashMap<String, (Top, HashMap<&str, f64>)> = HashMap::new();
    let mut genres: HashMap<String, Top> = HashMap::new();
    for listen in listens.iter().filter(|l| l.t >= since) {
        let plays = listen.counted as u32;
        let secs = listen.secs as f64;
        summary.plays += plays;
        summary.secs += secs;
        let top = tracks.entry(listen.k.as_str()).or_insert_with(|| Top {
            title: listen.title.clone(),
            subtitle: listen.artist.clone(),
            item: Some(listen.item.clone()),
            ..Default::default()
        });
        top.plays += plays;
        top.secs += secs;
        for name in split_artists(&listen.artist) {
            let key = name.to_lowercase();
            let (top, songs) = artists.entry(key).or_insert_with(|| (Top { title: name, ..Default::default() }, HashMap::new()));
            top.plays += plays;
            top.secs += secs;
            *songs.entry(listen.k.as_str()).or_default() += secs;
            if top.item.is_none() {
                top.item = Some(listen.item.clone());
            }
        }
        if let Some(genre) = listen.genre.split([';', '/', ',', '|']).map(str::trim).find(|g| !g.is_empty()) {
            let top = genres.entry(genre.to_lowercase()).or_insert_with(|| Top { title: genre.to_string(), ..Default::default() });
            top.plays += plays;
            top.secs += secs;
        }
    }
    summary.songs = tracks.values().filter(|t| t.plays > 0).count();

    // Streak: consecutive local days with a play, ending today (or yesterday: today may not have
    // started yet).
    let mut days_played: Vec<i64> = listens.iter().filter(|l| l.counted).map(|l| day(l.t, offset)).collect();
    days_played.sort_unstable();
    days_played.dedup();
    let today = day(now, offset);
    let mut expected = if days_played.last() == Some(&today) { today } else { today - 1 };
    for &d in days_played.iter().rev() {
        if d == expected {
            summary.streak += 1;
            expected -= 1;
        } else if d < expected {
            break;
        }
    }

    let rank = |mut list: Vec<Top>, n: usize| {
        list.retain(|t| t.plays > 0 || t.secs >= 60.0);
        list.sort_by(|a, b| b.plays.cmp(&a.plays).then(b.secs.total_cmp(&a.secs)).then_with(|| a.title.cmp(&b.title)));
        list.truncate(n);
        list
    };
    summary.tracks = rank(tracks.into_values().collect(), 10);
    let artist_tops = artists
        .into_values()
        .map(|(mut top, songs)| {
            top.subtitle = match songs.len() {
                1 => "1 canción".into(),
                n => format!("{n} canciones"),
            };
            top
        })
        .collect();
    summary.artists = rank(artist_tops, 8);
    summary.genres = rank(genres.into_values().collect(), 6);
    summary
}

/// Merges incoming listens into disk history without duplicates (matched by `(t, k)`),
/// sorted chronologically, and written atomically via `.tmp` rename. Returns `(added, total)`.
pub fn merge_and_save(incoming: &[Listen]) -> (usize, usize) {
    let mut existing = load();
    let mut seen: std::collections::HashSet<(u64, String)> =
        existing.iter().map(|l| (l.t, l.k.clone())).collect();
    let mut added = 0usize;
    for l in incoming {
        if l.t == 0 || l.k.is_empty() || !l.secs.is_finite() || l.secs < 0.0 || l.secs > 86_400.0 {
            continue;
        }
        if seen.insert((l.t, l.k.clone())) {
            existing.push(l.clone());
            added += 1;
        }
    }
    if added > 0 {
        existing.sort_by_key(|l| l.t);
        let p = path();
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let tmp = p.with_extension("jsonl.tmp");
        if let Ok(mut file) = std::fs::File::create(&tmp) {
            let mut ok = true;
            for l in &existing {
                if let Ok(mut line) = serde_json::to_vec(l) {
                    line.push(b'\n');
                    if file.write_all(&line).is_err() {
                        ok = false;
                        break;
                    }
                }
            }
            drop(file);
            if ok {
                let _ = std::fs::rename(&tmp, &p);
            } else {
                let _ = std::fs::remove_file(&tmp);
            }
        }
    }
    (added, existing.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listen(t: u64, k: &str, artist: &str, genre: &str, secs: f32, counted: bool) -> Listen {
        Listen {
            t,
            k: k.into(),
            title: k.to_uppercase(),
            artist: artist.into(),
            genre: genre.into(),
            secs,
            counted,
            item: Item::YouTube { id: k.into(), title: k.into(), artist: artist.into(), album: String::new(), duration: 200.0, thumbnail: None },
        }
    }

    fn split(text: &str) -> Vec<String> {
        text.split(" & ").map(str::to_string).collect()
    }

    #[test]
    fn plays_time_and_ranking() {
        let now = 100 * 86_400;
        let listens = vec![
            listen(now - 100, "a", "X", "Pop", 200.0, true),
            listen(now - 200, "a", "X", "Pop", 180.0, true),
            listen(now - 300, "b", "X & Y", "Rock", 100.0, true),
            listen(now - 400, "c", "Z", "", 10.0, false),
            listen(now - 40 * 86_400, "d", "W", "Jazz", 300.0, true),
        ];
        let week = summarize(&listens, 7, now, 0, split);
        assert_eq!(week.plays, 3);
        assert!((week.secs - 490.0).abs() < 0.1);
        assert_eq!(week.songs, 2);
        assert_eq!(week.tracks[0].title, "A");
        assert_eq!(week.tracks[0].plays, 2);
        assert_eq!(week.artists[0].title, "X");
        assert_eq!(week.artists[0].plays, 3);
        assert_eq!(week.artists[0].subtitle, "2 canciones");
        assert_eq!(week.genres[0].title, "Pop");
        assert!(week.tracks.iter().all(|t| t.title != "C"), "a skip alone is not a top song");
        let all = summarize(&listens, 0, now, 0, split);
        assert_eq!(all.plays, 4);
    }

    #[test]
    fn streak_counts_days_in_a_row() {
        let today = 50 * 86_400 + 3600;
        let listens = vec![
            listen(today, "a", "X", "", 60.0, true),
            listen(today - 86_400, "a", "X", "", 60.0, true),
            listen(today - 2 * 86_400, "a", "X", "", 60.0, true),
            listen(today - 4 * 86_400, "a", "X", "", 60.0, true),
        ];
        assert_eq!(summarize(&listens, 0, today, 0, split).streak, 3);
        // Nothing yet today: yesterday's run still stands.
        assert_eq!(summarize(&listens[1..], 0, today, 0, split).streak, 2);
    }

    #[test]
    fn readable_lines() {
        assert_eq!(duration(30.0), "menos de 1 min");
        assert_eq!(duration(41.0 * 60.0), "41 min");
        assert_eq!(duration(3.0 * 3600.0 + 12.0 * 60.0), "3 h 12 min");
        let now = 10 * 86_400 + 12 * 3600; // midday, so a minute ago is still today
        assert_eq!(when(now - 60, now, 0), "hoy");
        assert_eq!(when(now - 86_400, now, 0), "ayer");
        assert_eq!(when(now - 5 * 86_400, now, 0), "hace 5 días");
        let stats = SongStats { plays: 12, secs: 41.0 * 60.0, last: now - 86_400 };
        assert_eq!(stats.line(now, 0), "12 veces · 41 min · ayer");
    }
}
