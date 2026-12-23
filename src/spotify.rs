//! Spotify playlists brought in by link, with no account.
//!
//! A public playlist's embed page (`open.spotify.com/embed/playlist/<id>`) carries its name and
//! its first 100 songs (title, artists, length) as JSON, plus the anonymous visitor token that
//! page uses. With it Koda asks for the whole list the way Spotify's own web player does. None of
//! that is a documented API, so it can change: when the long way fails, the first 100 are still
//! brought in and `List::total` / `List::partial` say so. Nothing is played from Spotify.
//! Each song is then found in the user's own music or on YouTube Music (see `online::match_songs`).

use std::collections::HashMap;
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// The playlist id from an open.spotify.com link (`/playlist/<id>`, also `/intl-es/playlist/…`)
/// or a `spotify:playlist:<id>` URI.
pub fn playlist_id(input: &str) -> Option<String> {
    let input = input.trim();
    // Phone keyboards capitalise what they take for the start of a sentence ("Https://Open.…"):
    // only the id is case-sensitive. ASCII lowercase keeps the byte positions.
    let lower = input.to_ascii_lowercase();
    let rest = if lower.starts_with("spotify:playlist:") {
        &input["spotify:playlist:".len()..]
    } else {
        let host = lower.find("open.spotify.com/")? + "open.spotify.com/".len();
        let at = host + lower[host..].find("playlist/")? + "playlist/".len();
        &input[at..]
    };
    let id: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
    (id.len() == 22).then_some(id)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Song {
    pub title: String,
    pub artists: Vec<String>,
    /// Seconds.
    pub duration: f64,
}

#[derive(Clone, Debug)]
pub struct List {
    pub name: String,
    pub songs: Vec<Song>,
    /// Songs the list has in Spotify, when known (`songs` can be fewer).
    pub total: Option<usize>,
    /// Only the first songs could be read.
    pub partial: bool,
}

/// A list being brought in, kept on disk until it is done (see `App::spotify_step`).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Job {
    /// Spotify's id of the list.
    pub id: String,
    /// The Koda playlist it fills, once it has songs.
    pub playlist: Option<u64>,
    pub name: String,
    pub songs: Vec<Song>,
    /// The first song not looked for yet.
    pub next: usize,
    pub found: usize,
    pub from_library: usize,
    pub total: usize,
    pub partial: bool,
}

impl Job {
    /// How it went, without hiding what is missing.
    pub fn summary(&self) -> String {
        if self.found == 0 {
            return format!("No se encontró ninguna canción de «{}»", self.name);
        }
        let mut text = format!("«{}» lista: {} de {} canciones", self.name, self.found, self.total);
        if self.from_library > 0 {
            text.push_str(&format!(" ({} de tu música)", self.from_library));
        }
        let lost = self.total.saturating_sub(self.found);
        if lost > 0 {
            text.push_str(&format!(" · {lost} sin encontrar"));
        }
        if self.partial {
            text.push_str(&format!(". Spotify solo dejó leer las primeras {}", self.songs.len()));
        }
        text
    }
}

fn job_path() -> std::path::PathBuf {
    crate::paths::config().join("spotify-import.json")
}

pub fn load_job() -> Option<Job> {
    serde_json::from_slice(&std::fs::read(job_path()).ok()?).ok()
}

pub fn save_job(job: Option<&Job>) {
    match job.map(serde_json::to_vec) {
        Some(Ok(json)) => {
            let _ = std::fs::write(job_path(), json);
        }
        _ => {
            let _ = std::fs::remove_file(job_path());
        }
    }
}

/// The most songs an embed page carries.
const EMBED_LIMIT: usize = 100;
/// Songs per request, for the list and for the songs' names.
const PAGE: usize = 5000;
const NAMES: usize = 500;
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:140.0) Gecko/20100101 Firefox/140.0";
const SERVICE: &str = "https://spclient.wg.spotify.com";

#[derive(Deserialize)]
struct NextData {
    props: Props,
}
#[derive(Deserialize)]
struct Props {
    #[serde(rename = "pageProps")]
    page_props: PageProps,
}
#[derive(Deserialize)]
struct PageProps {
    state: State,
}
#[derive(Deserialize)]
struct State {
    data: Data,
    #[serde(default)]
    settings: PageSettings,
}
#[derive(Default, Deserialize)]
struct PageSettings {
    #[serde(default)]
    session: Session,
}
#[derive(Default, Deserialize)]
struct Session {
    #[serde(default, rename = "accessToken")]
    access_token: String,
}
#[derive(Deserialize)]
struct Data {
    entity: Entity,
}
#[derive(Deserialize)]
struct Entity {
    #[serde(default)]
    name: String,
    #[serde(default, rename = "trackList")]
    track_list: Vec<Track>,
    /// Who made a song (`artists`) or an album (`subtitle`).
    #[serde(default)]
    artists: Vec<Named>,
    #[serde(default)]
    subtitle: String,
    #[serde(default)]
    duration: u64,
}
#[derive(Deserialize)]
struct Named {
    #[serde(default)]
    name: String,
}
#[derive(Deserialize)]
struct Track {
    #[serde(default)]
    title: String,
    #[serde(default)]
    subtitle: String,
    #[serde(default)]
    duration: u64,
}

fn page_state(html: &str) -> Option<State> {
    const OPEN: &str = r#"<script id="__NEXT_DATA__" type="application/json">"#;
    let start = html.find(OPEN)? + OPEN.len();
    let end = start + html[start..].find("</script>")?;
    let data: NextData = serde_json::from_str(&html[start..end]).ok()?;
    Some(data.props.page_props.state)
}

/// Name, artists and length of a song, album or artist (`kind` is Spotify's own word). Blocking.
pub fn describe(kind: &str, id: &str) -> Result<Song, String> {
    let html = ureq::get(format!("https://open.spotify.com/embed/{kind}/{id}"))
        .header("User-Agent", USER_AGENT)
        .call()
        .map_err(|e| e.to_string())?
        .body_mut()
        .read_to_string()
        .map_err(|e| e.to_string())?;
    let entity = page_state(&html).ok_or("Spotify no respondió lo esperado")?.data.entity;
    let artists = if entity.artists.is_empty() { artist_names(&entity.subtitle) } else { entity.artists.into_iter().map(|a| a.name).collect() };
    Ok(Song { title: entity.name.trim().to_string(), artists, duration: entity.duration as f64 / 1000.0 })
}

/// "Don Toliver,\u{a0}Tame Impala": the embed separates artists with a no-break space.
fn artist_names(text: &str) -> Vec<String> {
    text.split(',').map(|a| a.replace('\u{a0}', " ").trim().to_string()).filter(|a| !a.is_empty()).collect()
}

/// The playlist in an embed page's HTML, and the page's anonymous token ("" if it has none).
fn parse_embed(html: &str) -> Option<(List, String)> {
    let state = page_state(html)?;
    let entity = state.data.entity;
    let songs: Vec<Song> = entity
        .track_list
        .into_iter()
        .filter(|t| !t.title.trim().is_empty())
        .map(|t| Song {
            title: t.title.trim().to_string(),
            artists: artist_names(&t.subtitle),
            duration: t.duration as f64 / 1000.0,
        })
        .collect();
    let partial = songs.len() >= EMBED_LIMIT;
    Some((List { name: entity.name.trim().to_string(), songs, total: None, partial }, state.settings.session.access_token))
}

/// Downloads and reads a public playlist (blocking: call it off the UI thread).
pub fn fetch(id: &str) -> Result<List, String> {
    let url = format!("https://open.spotify.com/embed/playlist/{id}");
    let html = ureq::get(&url)
        .header("User-Agent", USER_AGENT)
        .call()
        .map_err(|e| format!("No se pudo abrir la lista de Spotify: {e}"))?
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("No se pudo leer la lista de Spotify: {e}"))?;
    let (mut list, token) = parse_embed(&html).ok_or("Spotify no devolvió la lista (¿es pública?)")?;
    if list.songs.is_empty() {
        return Err("La lista de Spotify está vacía o es privada".into());
    }
    // A shorter list is already whole.
    if list.partial && !token.is_empty() {
        match whole_list(id, &token) {
            Ok((songs, total)) if songs.len() >= list.songs.len() => {
                // The few it can be short of are files local to someone's computer, or gone.
                list.partial = false;
                list.total = Some(total);
                list.songs = songs;
            }
            Ok(_) => {}
            Err(error) => crate::engine::debug!("spotify: whole list failed: {error}"),
        }
    }
    Ok(list)
}

#[derive(Deserialize)]
struct Contents {
    #[serde(default)]
    length: usize,
    #[serde(default)]
    contents: Items,
}
#[derive(Default, Deserialize)]
struct Items {
    #[serde(default)]
    items: Vec<Uri>,
}
#[derive(Deserialize)]
struct Uri {
    uri: String,
}

/// A request that waits and tries again when Spotify is busy.
fn patiently(mut request: impl FnMut() -> Result<Vec<u8>, ureq::Error>) -> Result<Vec<u8>, String> {
    let mut wait = Duration::from_secs(2);
    for _ in 0..3 {
        match request() {
            Err(ureq::Error::StatusCode(code)) if (400..500).contains(&code) && code != 429 => return Err(format!("HTTP {code}")),
            Err(_) => std::thread::sleep(wait),
            Ok(body) => return Ok(body),
        }
        wait *= 3;
    }
    request().map_err(|e| e.to_string())
}

/// Every song of a public list, in order, and how many entries it has (podcast episodes and
/// files local to someone's computer have no song to look for).
fn whole_list(id: &str, token: &str) -> Result<(Vec<Song>, usize), String> {
    let auth = format!("Bearer {token}");
    let mut uris: Vec<String> = Vec::new();
    let total = loop {
        let url = format!("{SERVICE}/playlist/v2/playlist/{id}?from={}&length={PAGE}", uris.len());
        let body = patiently(|| {
            ureq::get(&url)
                .header("User-Agent", USER_AGENT)
                .header("Accept", "application/json")
                .header("Authorization", &auth)
                .call()?
                .body_mut()
                .read_to_vec()
        })?;
        let page: Contents = serde_json::from_slice(&body).map_err(|e| e.to_string())?;
        let got = page.contents.items.len();
        uris.extend(page.contents.items.into_iter().map(|i| i.uri));
        if got == 0 || uris.len() >= page.length {
            break page.length;
        }
    };
    let tracks: Vec<&String> = uris.iter().filter(|u| u.starts_with("spotify:track:")).collect();
    let mut songs: HashMap<String, Song> = HashMap::new();
    for chunk in tracks.chunks(NAMES) {
        let request = wire::names_request(chunk);
        let body = patiently(|| {
            ureq::post(&format!("{SERVICE}/extended-metadata/v0/extended-metadata"))
                .header("User-Agent", USER_AGENT)
                .header("Accept", "application/x-protobuf")
                .header("Content-Type", "application/x-protobuf")
                .header("Authorization", &auth)
                .send(&request[..])?
                .body_mut()
                .read_to_vec()
        })?;
        songs.extend(wire::names_response(&body));
    }
    Ok((tracks.iter().filter_map(|uri| songs.get(*uri).cloned()).collect(), total))
}

/// The few protobuf messages the song names travel in.
mod wire {
    use super::Song;

    /// "Track" among the kinds of metadata.
    const TRACK_V4: u64 = 10;

    fn varint(out: &mut Vec<u8>, mut n: u64) {
        while n >= 0x80 {
            out.push(n as u8 | 0x80);
            n >>= 7;
        }
        out.push(n as u8);
    }

    fn bytes(out: &mut Vec<u8>, field: u64, value: &[u8]) {
        varint(out, field << 3 | 2);
        varint(out, value.len() as u64);
        out.extend_from_slice(value);
    }

    /// Asks for the name, artists and length of these tracks (`spotify:track:…`).
    pub fn names_request(uris: &[&String]) -> Vec<u8> {
        let mut header = Vec::new();
        bytes(&mut header, 1, b"US");
        bytes(&mut header, 2, b"free");
        let mut out = Vec::new();
        bytes(&mut out, 1, &header);
        let mut kind = Vec::new();
        varint(&mut kind, 1 << 3);
        varint(&mut kind, TRACK_V4);
        let mut seen = std::collections::HashSet::new();
        for uri in uris.iter().filter(|u| seen.insert(u.as_str())) {
            let mut entity = Vec::new();
            bytes(&mut entity, 1, uri.as_bytes());
            bytes(&mut entity, 2, &kind);
            bytes(&mut out, 2, &entity);
        }
        out
    }

    enum Value<'a> {
        Number(u64),
        Bytes(&'a [u8]),
    }

    fn read_varint(data: &mut &[u8]) -> Option<u64> {
        let mut n = 0u64;
        for shift in (0..64).step_by(7) {
            let (&byte, rest) = data.split_first()?;
            *data = rest;
            n |= u64::from(byte & 0x7f) << shift;
            if byte < 0x80 {
                return Some(n);
            }
        }
        None
    }

    fn take<'a>(data: &mut &'a [u8], len: usize) -> Option<&'a [u8]> {
        let (value, rest) = data.split_at_checked(len)?;
        *data = rest;
        Some(value)
    }

    /// The fields of a message; it stops quietly at anything malformed.
    fn fields(mut data: &[u8]) -> impl Iterator<Item = (u64, Value<'_>)> {
        std::iter::from_fn(move || {
            let key = read_varint(&mut data)?;
            let value = match key & 7 {
                0 => Value::Number(read_varint(&mut data)?),
                1 => Value::Bytes(take(&mut data, 8)?),
                2 => {
                    let len = usize::try_from(read_varint(&mut data)?).ok()?;
                    Value::Bytes(take(&mut data, len)?)
                }
                5 => Value::Bytes(take(&mut data, 4)?),
                _ => return None,
            };
            Some((key >> 3, value))
        })
    }

    fn field(data: &[u8], wanted: u64) -> Option<&[u8]> {
        fields(data).find_map(|(n, v)| match v {
            Value::Bytes(b) if n == wanted => Some(b),
            _ => None,
        })
    }

    fn text(data: &[u8], wanted: u64) -> Option<String> {
        field(data, wanted).map(|b| String::from_utf8_lossy(b).trim().to_string()).filter(|t| !t.is_empty())
    }

    fn song(track: &[u8]) -> Option<Song> {
        let mut artists = Vec::new();
        let mut duration = 0.0;
        for (n, value) in fields(track) {
            match (n, value) {
                (4, Value::Bytes(artist)) => artists.extend(text(artist, 2)),
                // Zigzag-encoded milliseconds.
                (7, Value::Number(ms)) => duration = (ms >> 1) as f64 / 1000.0,
                _ => {}
            }
        }
        Some(Song { title: text(track, 2)?, artists, duration })
    }

    /// The songs in the answer, by their uri. One without a name (gone from Spotify) is left out.
    pub fn names_response(body: &[u8]) -> Vec<(String, Song)> {
        let mut out = Vec::new();
        for (n, list) in fields(body) {
            let Value::Bytes(list) = list else { continue };
            if n != 2 {
                continue;
            }
            for (n, entity) in fields(list) {
                let Value::Bytes(entity) = entity else { continue };
                if n != 3 {
                    continue;
                }
                // The entity carries an `Any`, and that one the track.
                let found = field(entity, 3).and_then(|any| field(any, 2)).and_then(song);
                if let (Some(uri), Some(song)) = (text(entity, 2), found) {
                    out.push((uri, song));
                }
            }
        }
        out
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn names_come_back_by_uri() {
            let mut artist = Vec::new();
            bytes(&mut artist, 2, "Rosalía".as_bytes());
            let mut track = Vec::new();
            bytes(&mut track, 2, b"MALAMENTE");
            bytes(&mut track, 4, &artist);
            varint(&mut track, 7 << 3);
            varint(&mut track, 150_000 << 1);
            let mut any = Vec::new();
            bytes(&mut any, 1, b"type");
            bytes(&mut any, 2, &track);
            let mut entity = Vec::new();
            bytes(&mut entity, 2, b"spotify:track:1");
            bytes(&mut entity, 3, &any);
            let mut list = Vec::new();
            bytes(&mut list, 3, &entity);
            let mut body = Vec::new();
            bytes(&mut body, 2, &list);
            let songs = names_response(&body);
            assert_eq!(songs, vec![("spotify:track:1".to_string(), Song { title: "MALAMENTE".into(), artists: vec!["Rosalía".into()], duration: 150.0 })]);
            // Cut short or garbage: fewer songs, never a panic.
            for end in 0..body.len() {
                names_response(&body[..end]);
            }
            names_response(&[0xff; 40]);
        }

        #[test]
        fn a_repeated_song_is_asked_once() {
            let (a, b) = ("spotify:track:a".to_string(), "spotify:track:b".to_string());
            assert_eq!(names_request(&[&a, &b, &a]), names_request(&[&a, &b]));
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn links_give_the_playlist_id() {
        let id = "37i9dQZF1DXcBWIGoYBM5M";
        assert_eq!(super::playlist_id(&format!("https://open.spotify.com/playlist/{id}?si=abc")).as_deref(), Some(id));
        assert_eq!(super::playlist_id(&format!("https://open.spotify.com/intl-es/playlist/{id}")).as_deref(), Some(id));
        assert_eq!(super::playlist_id(&format!("spotify:playlist:{id}")).as_deref(), Some(id));
        assert_eq!(super::playlist_id(&format!("Https://Open.spotify.com/Playlist/{id}")).as_deref(), Some(id));
        assert_eq!(super::playlist_id("https://music.youtube.com/playlist?list=PL123"), None);
        assert_eq!(super::playlist_id("https://open.spotify.com/album/37i9dQZF1DXcBWIGoYBM5M"), None);
    }

    #[test]
    fn the_summary_says_what_is_missing() {
        let song = super::Song { title: "a".into(), artists: vec![], duration: 1.0 };
        let mut job = super::Job { id: String::new(), playlist: None, name: "X".into(), songs: vec![song; 100], next: 100, found: 90, from_library: 0, total: 103, partial: false };
        assert_eq!(job.summary(), "«X» lista: 90 de 103 canciones · 13 sin encontrar");
        (job.total, job.partial) = (100, true);
        assert_eq!(job.summary(), "«X» lista: 90 de 100 canciones · 10 sin encontrar. Spotify solo dejó leer las primeras 100");
    }

    #[test]
    fn the_embed_page_gives_the_songs() {
        let html = r#"<html><script id="__NEXT_DATA__" type="application/json">{"props":{"pageProps":{"state":{"data":{"entity":{"name":"Today’s Top Hits","trackList":[{"title":"VOGUE (feat. Tame Impala & FKA Twigs)","subtitle":"Don Toliver, Tame Impala, FKA twigs","duration":187906},{"title":"","subtitle":"x","duration":1}]}}}}}}</script></html>"#;
        let (list, token) = super::parse_embed(html).expect("parsed");
        assert_eq!(token, "", "a page without a session still gives its songs");
        assert!(!list.partial);
        assert_eq!(list.name, "Today’s Top Hits");
        assert_eq!(list.songs.len(), 1, "a song without a title is skipped");
        assert_eq!(list.songs[0].artists, vec!["Don Toliver", "Tame Impala", "FKA twigs"]);
        assert!((list.songs[0].duration - 187.906).abs() < 0.001);
        assert!(super::parse_embed("<html>no data</html>").is_none());
    }

    /// Asks Spotify for a real list: `cargo test --lib spotify -- --ignored --nocapture`.
    #[test]
    #[ignore = "usa la red"]
    fn a_long_list_comes_whole() {
        let list = super::fetch("37i9dQZF1DX5Ejj0EkURtP").expect("fetched");
        println!("{}: {} de {:?}", list.name, list.songs.len(), list.total);
        assert!(list.songs.len() > 100 && !list.partial);
        assert!(list.songs.iter().all(|s| !s.artists.is_empty() && s.duration > 0.0));
    }
}
