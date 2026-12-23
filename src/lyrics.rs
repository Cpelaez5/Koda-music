//! Song lyrics, synced when possible (as Zuno does), looked for in this order:
//!   1. a `.lrc` file next to the song (same name);
//!   2. lyrics embedded in the file's tags;
//!   3. the disk cache of earlier lookups;
//!   4. LRCLIB (lrclib.net, free and open): the exact match by title, artist, album and duration,
//!      then a search that keeps the closest duration (within 2 s, the gap at which a different
//!      master's words start landing a line off). Synced lyrics win over plain ones from any of
//!      these results.
//! A lookup runs on a worker thread and hands the result back through a callback.
//!
//! Only answers are cached: lyrics found, or LRCLIB saying it has none (retried after
//! `MISS_DAYS`, as its catalogue grows). A lookup that failed because the phone was offline or
//! the server did not answer is not remembered, so the next play tries again.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Lyrics {
    /// (start in seconds, text). For plain lyrics every time is 0.
    pub lines: Vec<(f64, String)>,
    pub synced: bool,
    /// Where they came from, for the panel ("LRCLIB", "Archivo .lrc", "Etiquetas del archivo").
    pub source: String,
    /// When each word of each line is sung (as many as `lines`), or empty when nobody timed them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<Vec<Word>>,
    /// Word timing was asked for: lyrics cached before Koda knew about it are looked up again.
    #[serde(default)]
    pub asked_words: bool,
}

/// A sung word: when it starts and ends, and how much of its line (0-1) is sung by its end.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Word {
    pub start: f64,
    pub end: f64,
    pub upto: f32,
}

impl Lyrics {
    /// How much of a line (0-1) has been sung at `time`; `None` without word timing.
    pub fn sung(&self, line: usize, time: f64) -> Option<f32> {
        let words = self.words.get(line).filter(|w| !w.is_empty())?;
        let mut done = 0.0;
        for word in words {
            if time < word.start {
                break;
            }
            if time < word.end {
                return Some(done + (word.upto - done) * ((time - word.start) / (word.end - word.start)) as f32);
            }
            done = word.upto;
        }
        Some(done)
    }

    /// The line sounding at `time` (synced lyrics only).
    pub fn line_at(&self, time: f64) -> Option<usize> {
        if !self.synced || self.lines.is_empty() {
            return None;
        }
        let after = self.lines.partition_point(|(start, _)| *start <= time);
        after.checked_sub(1)
    }
}

/// What a lookup needs to know about the song.
#[derive(Clone, Debug)]
pub struct Query {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration: f64,
    pub file: Option<PathBuf>,
    /// Cache key (the song's key, as favourites use).
    pub key: String,
}

/// Parses LRC text: `[mm:ss.xx]` stamps (several per line allowed), an `[offset:±ms]` tag, and
/// metadata tags ignored. Returns plain lines (time 0) when there are no stamps.
pub fn parse(text: &str) -> Lyrics {
    let mut offset = 0.0;
    let mut lines = Vec::new();
    let mut plain = Vec::new();
    for raw in text.lines() {
        let mut rest = raw.trim();
        let mut stamps = Vec::new();
        while let Some(stripped) = rest.strip_prefix('[') {
            let Some(end) = stripped.find(']') else { break };
            let tag = &stripped[..end];
            rest = stripped[end + 1..].trim_start();
            if let Some(value) = tag.strip_prefix("offset:") {
                offset = value.trim().parse::<f64>().unwrap_or(0.0) / 1000.0;
            } else if let Some(time) = stamp(tag) {
                stamps.push(time);
            }
        }
        if stamps.is_empty() {
            if !raw.trim().starts_with('[') {
                plain.push(raw.trim().to_string());
            }
            continue;
        }
        for time in stamps {
            lines.push((time, rest.to_string()));
        }
    }
    if lines.is_empty() {
        // Plain text: drop leading/trailing blank lines, keep the blank lines between verses.
        while plain.first().is_some_and(|l| l.is_empty()) {
            plain.remove(0);
        }
        while plain.last().is_some_and(|l| l.is_empty()) {
            plain.pop();
        }
        return Lyrics { lines: plain.into_iter().map(|l| (0.0, l)).collect(), ..Default::default() };
    }
    // A positive offset means the lyrics come earlier.
    for line in &mut lines {
        line.0 = (line.0 - offset).max(0.0);
    }
    lines.sort_by(|a, b| a.0.total_cmp(&b.0));
    Lyrics { lines, synced: true, ..Default::default() }
}

/// LRCLIB's `lyricsfile` (YAML) when it times every word. Only its small, regular shape is read:
/// `lines:` of `text`, `start_ms`, `end_ms` and `words:`, themselves `text` and `start_ms`.
pub fn parse_words(file: &str) -> Option<Lyrics> {
    /// (text, start, end) in milliseconds, and its words.
    #[derive(Default)]
    struct Line {
        text: String,
        start: f64,
        end: f64,
        words: Vec<(String, f64)>,
    }
    let mut lines: Vec<Line> = Vec::new();
    let mut inside = false;
    // Where a long text continues on the next row of the file.
    let mut open = false;
    for raw in file.lines() {
        let trimmed = raw.trim();
        if !raw.starts_with([' ', '-']) && !trimmed.is_empty() {
            inside = trimmed == "lines:";
            continue;
        }
        if !inside || trimmed.is_empty() {
            continue;
        }
        let word = raw.starts_with(' ');
        if let Some(text) = trimmed.strip_prefix("- text:") {
            let text = scalar(text.trim());
            if word {
                lines.last_mut()?.words.push((text, 0.0));
            } else {
                lines.push(Line { text, ..Default::default() });
            }
            open = true;
            continue;
        }
        let line = lines.last_mut()?;
        let number = |key: &str| trimmed.strip_prefix(key).and_then(|v| v.trim().parse::<f64>().ok());
        if let Some(ms) = number("start_ms:") {
            match line.words.last_mut() {
                Some(last) => last.1 = ms,
                None => line.start = ms,
            }
        } else if let Some(ms) = number("end_ms:") {
            // Of the line, unless a word already came (words only need their start).
            if line.words.is_empty() {
                line.end = ms;
            }
        } else if open && !trimmed.ends_with(':') {
            // A folded text: the words carry it whole anyway.
            line.text = format!("{} {}", line.text, scalar(trimmed));
            continue;
        }
        open = false;
    }
    lines.retain(|l| l.start > 0.0 || !l.text.is_empty());
    if !lines.iter().any(|l| l.words.len() > 1) {
        return None;
    }
    let mut lyrics = Lyrics { synced: true, ..Default::default() };
    for line in lines {
        let text = if line.words.is_empty() { line.text } else { line.words.iter().map(|w| w.0.as_str()).collect::<String>().trim_end().to_string() };
        let total = text.chars().count().max(1) as f32;
        let mut sung = 0;
        let mut words = Vec::with_capacity(line.words.len());
        for (i, (word, start)) in line.words.iter().enumerate() {
            sung += word.chars().count();
            let next = line.words.get(i + 1).map_or(line.end, |w| w.1);
            let start = start / 1000.0;
            words.push(Word { start, end: (next / 1000.0).max(start + 0.05), upto: (sung as f32 / total).min(1.0) });
        }
        lyrics.lines.push((line.start / 1000.0, text));
        lyrics.words.push(words);
    }
    Some(lyrics)
}

/// A YAML text: plain, 'single' or "double" quoted.
fn scalar(text: &str) -> String {
    if let Some(inner) = text.strip_prefix('\'').and_then(|t| t.strip_suffix('\'')) {
        return inner.replace("''", "'");
    }
    if text.starts_with('"') && text.ends_with('"') && text.len() > 1 {
        // The same escapes as JSON, as LRCLIB writes them.
        return serde_json::from_str(text).unwrap_or_else(|_| text.trim_matches('"').to_string());
    }
    text.to_string()
}

/// "mm:ss", "mm:ss.xx" or "mm:ss:xx" to seconds.
fn stamp(tag: &str) -> Option<f64> {
    let (minutes, seconds) = tag.split_once(':')?;
    let minutes: f64 = minutes.trim().parse().ok()?;
    let seconds: f64 = seconds.trim().replacen(':', ".", 1).parse().ok()?;
    Some(minutes * 60.0 + seconds)
}

fn cache_file(key: &str) -> PathBuf {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in key.bytes() {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    crate::paths::cache().join("lyrics").join(format!("{hash:016x}.json"))
}

/// Looks the lyrics up on a worker thread; `done` gets them (or None when nothing was found).
pub fn fetch(query: Query, done: impl FnOnce(Option<Lyrics>) + Send + 'static) {
    std::thread::Builder::new()
        .name("zuno-lyrics".into())
        .spawn(move || done(find(&query)))
        .map(|_| ())
        .unwrap_or(());
}

fn find(query: &Query) -> Option<Lyrics> {
    // Synced lyrics win wherever they are; the file's plain lyrics are the fallback.
    let mut plain = None;
    if let Some(file) = &query.file {
        for found in [beside(file), embedded(file)].into_iter().flatten() {
            if found.synced {
                return Some(found);
            }
            plain = plain.or(Some(found));
        }
    }
    let online = online(query);
    match (online, plain) {
        (Some(found), _) if found.synced => Some(found),
        (_, Some(plain)) => Some(plain),
        (online, None) => online,
    }
}

/// How long "LRCLIB has no lyrics for this song" is trusted before asking again.
const MISS_DAYS: u64 = 7;

/// What the disk cache holds for a song.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Cached {
    Found(Lyrics),
    /// LRCLIB had nothing (Unix seconds of that answer).
    Missing { missing_since: u64 },
}

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// The disk cache, then LRCLIB. Only real answers are cached (see the module notes).
fn online(query: &Query) -> Option<Lyrics> {
    let cache = cache_file(&query.key);
    let mut old = None;
    // Older Koda versions stored `null` for any miss, network failures included: those are
    // simply looked up again.
    match std::fs::read(&cache).ok().and_then(|b| serde_json::from_slice::<Cached>(&b).ok()) {
        Some(Cached::Found(lyrics)) if lyrics.asked_words || !lyrics.synced => return Some(lyrics),
        // From before word timing: asked again once, and kept if there is no answer.
        Some(Cached::Found(lyrics)) => old = Some(lyrics),
        Some(Cached::Missing { missing_since }) if now_secs().saturating_sub(missing_since) < MISS_DAYS * 86_400 => return None,
        _ => {}
    }
    let Ok(found) = lrclib(query) else {
        return old; // offline or no answer: try again next time
    };
    let found = found.or(old).map(|lyrics| Lyrics { asked_words: true, ..lyrics });
    let entry = match &found {
        Some(lyrics) => Cached::Found(lyrics.clone()),
        None => Cached::Missing { missing_since: now_secs() },
    };
    if let Some(dir) = cache.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(json) = serde_json::to_vec(&entry) {
        let _ = std::fs::write(&cache, json);
    }
    found
}

fn beside(file: &Path) -> Option<Lyrics> {
    let text = std::fs::read_to_string(file.with_extension("lrc")).ok()?;
    let mut lyrics = parse(&text);
    lyrics.source = "Archivo .lrc".into();
    (!lyrics.lines.is_empty()).then_some(lyrics)
}

fn embedded(file: &Path) -> Option<Lyrics> {
    use lofty::prelude::{ItemKey, TaggedFileExt};
    let tagged = lofty::read_from_path(file).ok()?;
    let text = tagged.tags().iter().find_map(|tag| {
        tag.get_string(ItemKey::Lyrics).or_else(|| tag.get_string(ItemKey::UnsyncLyrics)).map(str::to_string)
    })?;
    let mut lyrics = parse(&text);
    lyrics.source = "Etiquetas del archivo".into();
    (!lyrics.lines.is_empty()).then_some(lyrics)
}

#[derive(Deserialize)]
struct Record {
    #[serde(default)]
    duration: Option<f64>,
    #[serde(rename = "syncedLyrics", default)]
    synced: Option<String>,
    #[serde(rename = "plainLyrics", default)]
    plain: Option<String>,
    #[serde(rename = "hasWordSync", default)]
    timed_words: bool,
    #[serde(rename = "lyricsfile", default)]
    file: Option<String>,
}

const AGENT: &str = "Koda (reproductor de musica de escritorio)";

/// The network failed or LRCLIB did not answer: nothing is known about this song yet.
struct Unreachable;

/// `Ok(None)` means LRCLIB answered and has no lyrics for the song.
fn lrclib(query: &Query) -> Result<Option<Lyrics>, Unreachable> {
    let title = clean(&query.title);
    let artist = query.artist.split([',', '&']).next().unwrap_or(&query.artist).trim().to_string();
    if title.is_empty() || artist.is_empty() {
        return Ok(None);
    }
    let agent: ureq::Agent = ureq::config::Config::builder()
        .timeout_global(Some(std::time::Duration::from_secs(12)))
        .build()
        .into();
    // `Ok(None)` for "not found" (404), `Err` when there was no proper answer.
    let get = |url: &str, params: &[(&str, String)]| -> Result<Option<String>, Unreachable> {
        let mut request = agent.get(url).header("User-Agent", AGENT);
        for (k, v) in params {
            request = request.query(*k, v);
        }
        match request.call() {
            Ok(mut response) => response.body_mut().read_to_string().map(Some).map_err(|_| Unreachable),
            Err(ureq::Error::StatusCode(404)) => Ok(None),
            Err(_) => Err(Unreachable),
        }
    };
    let to_lyrics = |record: Record| -> Option<Lyrics> {
        if let Some(mut lyrics) = record.file.filter(|_| record.timed_words).as_deref().and_then(parse_words) {
            lyrics.source = "LRCLIB".into();
            return Some(lyrics);
        }
        let (text, synced) = match (record.synced.filter(|s| !s.trim().is_empty()), record.plain.filter(|s| !s.trim().is_empty())) {
            (Some(s), _) => (s, true),
            (None, Some(p)) => (p, false),
            _ => return None,
        };
        let mut lyrics = parse(&text);
        lyrics.synced &= synced;
        lyrics.source = "LRCLIB".into();
        (!lyrics.lines.is_empty()).then_some(lyrics)
    };
    // The exact match. Plain-only is kept as a fallback: another entry may be synced.
    let mut plain = None;
    if query.duration > 0.0 {
        let params = [
            ("track_name", title.clone()),
            ("artist_name", artist.clone()),
            ("album_name", query.album.clone()),
            ("duration", format!("{}", query.duration.round() as i64)),
        ];
        let exact = get("https://lrclib.net/api/get", &params)?;
        match exact.and_then(|b| serde_json::from_str::<Record>(&b).ok()).and_then(to_lyrics) {
            Some(found) if !found.words.is_empty() => return Ok(Some(found)),
            // Another entry of the same song may time the words.
            found => plain = found,
        }
    }
    // A search: synced first, closest duration, within 2 s when the duration is known.
    let Some(body) = get("https://lrclib.net/api/search", &[("track_name", title), ("artist_name", artist)])? else {
        return Ok(plain);
    };
    let Ok(mut records) = serde_json::from_str::<Vec<Record>>(&body) else {
        return Ok(plain);
    };
    let delta = |r: &Record| match (r.duration, query.duration > 0.0) {
        (Some(d), true) => (d - query.duration).abs(),
        _ => 0.0,
    };
    records.retain(|r| delta(r) <= 2.0);
    records.sort_by(|a, b| {
        let synced = |r: &Record| r.synced.as_ref().is_some_and(|s| !s.trim().is_empty());
        synced(b).cmp(&synced(a)).then(b.timed_words.cmp(&a.timed_words)).then(delta(a).total_cmp(&delta(b)))
    });
    let best = records.into_iter().find_map(to_lyrics);
    Ok(match best {
        // The exact match stays unless the other one knows more: words, or at least lines.
        Some(found) if plain.as_ref().is_none_or(|p| !found.words.is_empty() || (found.synced && !p.synced)) => Some(found),
        _ => plain,
    })
}

/// The title without "(feat. …)", "[Remastered]", " - Live" and the like.
fn clean(title: &str) -> String {
    let mut out = String::new();
    let mut depth = 0;
    for c in title.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = (depth - 1).max(0),
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    let out = out.split(" - ").next().unwrap_or(&out).trim().to_string();
    if out.is_empty() { title.trim().to_string() } else { out }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synced_lines_with_offset_and_repeats() {
        let lyrics = parse("[ti:Song]\n[offset:500]\n[00:10.50]Hello\n[00:05.00][00:20.00]Again\n");
        assert!(lyrics.synced);
        assert_eq!(lyrics.lines.len(), 3);
        assert_eq!(lyrics.lines[0], (4.5, "Again".to_string()));
        assert_eq!(lyrics.lines[1], (10.0, "Hello".to_string()));
        assert_eq!(lyrics.line_at(3.0), None);
        assert_eq!(lyrics.line_at(11.0), Some(1));
        assert_eq!(lyrics.line_at(99.0), Some(2));
    }

    #[test]
    fn words_fill_the_line_as_they_are_sung() {
        let file = "version: '1.0'\nmetadata:\n  title: X\nlines:\n- text: Look at stars\n  start_ms: 1000\n  end_ms: 4000\n  words:\n  - text: 'Look '\n    start_ms: 1000\n  - text: 'at '\n    start_ms: 2000\n  - text: stars\n    start_ms: 3000\n- text: ''\n  start_ms: 5000\n  end_ms: 6000\n- text: 'It''s true'\n  start_ms: 7000\n  end_ms: 8000\nplain: |\n  Look at stars\n";
        let lyrics = parse_words(file).expect("timed words");
        assert_eq!(lyrics.lines.iter().map(|l| (l.0, l.1.as_str())).collect::<Vec<_>>(), [(1.0, "Look at stars"), (5.0, ""), (7.0, "It's true")]);
        assert_eq!(lyrics.sung(0, 0.5), Some(0.0));
        assert!((lyrics.sung(0, 1.5).unwrap() - 2.5 / 13.0).abs() < 1e-3);
        assert!((lyrics.sung(0, 2.0).unwrap() - 5.0 / 13.0).abs() < 1e-3);
        assert_eq!(lyrics.sung(0, 9.0), Some(1.0));
        assert_eq!(lyrics.sung(2, 7.5), None, "a line without words fills at its own pace");
        assert!(parse_words("lines:\n- text: Only lines\n  start_ms: 10\n  end_ms: 20\n").is_none());
    }

    #[test]
    fn plain_text_stays_plain() {
        let lyrics = parse("\nFirst line\n\nSecond verse\n\n");
        assert!(!lyrics.synced);
        assert_eq!(lyrics.lines.iter().map(|l| l.1.as_str()).collect::<Vec<_>>(), ["First line", "", "Second verse"]);
        assert_eq!(lyrics.line_at(10.0), None);
    }

    #[test]
    #[ignore = "network"]
    fn lrclib_finds_wasted_eyes() {
        let q = Query { title: "Wasted Eyes".into(), artist: "Amaarae".into(), album: "Fountain Baby".into(), duration: 148.611, file: None, key: "t".into() };
        let found = lrclib(&q).ok().flatten();
        println!("{:?}", found.as_ref().map(|l| (l.synced, l.lines.len())));
        assert!(found.is_some_and(|l| l.synced));
    }

    #[test]
    fn cache_entries_round_trip_and_old_misses_are_retried() {
        let found = Cached::Found(parse("[00:01.00]Hi"));
        let json = serde_json::to_vec(&found).unwrap();
        assert!(matches!(serde_json::from_slice::<Cached>(&json), Ok(Cached::Found(l)) if l.synced));
        let miss = serde_json::to_vec(&Cached::Missing { missing_since: 5 }).unwrap();
        assert!(matches!(serde_json::from_slice::<Cached>(&miss), Ok(Cached::Missing { missing_since: 5 })));
        // What Koda 0.2 wrote for every miss, network failures included.
        assert!(serde_json::from_slice::<Cached>(b"null").is_err());
    }

    #[test]
    fn titles_are_cleaned_for_the_search() {
        assert_eq!(clean("Shroom Clouds (feat. reggie & Jeremih)"), "Shroom Clouds");
        assert_eq!(clean("Take on Me - 2017 Remaster"), "Take on Me");
        assert_eq!(clean("(Intro)"), "(Intro)");
    }
}
