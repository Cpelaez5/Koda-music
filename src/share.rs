//! Music in a link, for anyone, with Koda or without it. The link carries the whole thing after the
//! `#`, which browsers send to nobody: neither Koda's page nor its server learn what is shared.

use std::time::Duration;

use base64::engine::{Engine, general_purpose::URL_SAFE_NO_PAD as B64_URL};
use serde_json::{Value, json};

use crate::connect::sanitize_str;
use crate::online::Target;
use crate::youtube::YtTrack;

const LINK: &str = "https://koda-player.pages.dev/musica#";
/// What every way of writing it has: the link, `koda://musica#` and `koda-musica#`.
const MARK: &str = "musica#";
pub const MAX_SONGS: usize = 100;
/// Longer than this, a phone's camera no longer reads the code.
pub const MAX_QR: usize = 520;
/// Requests for one list, however many of its songs are gone.
const MAX_ASKS: usize = 40;

#[derive(Clone, Debug, PartialEq)]
pub enum Gift {
    /// An album, an artist or a playlist of YouTube Music, and its name.
    Page(Target, String),
    /// One song, or someone's own list. `by` is whose the song is.
    Songs { ids: Vec<String>, name: String, by: String },
}

fn word(id: &str) -> bool {
    !id.is_empty() && id.len() <= 120 && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
}

pub fn is_song(id: &str) -> bool {
    id.len() == 11 && word(id)
}

/// What the page of a link shows of it: its name and a song whose picture is its cover. After the `#`
/// as well, so no server sees it.
pub fn dress(name: &str, song: Option<&str>) -> String {
    let name = sanitize_str(name, 60);
    let mut text = if name.trim().is_empty() { String::new() } else { format!("&t={}", B64_URL.encode(name.trim())) };
    if let Some(id) = song.filter(|id| is_song(id)) {
        text.push_str(&format!("&c={id}"));
    }
    text
}

/// The same for a picture of YouTube Music (an album, an artist), by its name there.
pub fn dress_picture(url: &str) -> String {
    let Some(name) = url.strip_prefix("https://lh3.googleusercontent.com/") else { return String::new() };
    let name = name.split('=').next().unwrap_or_default();
    if (20..=300).contains(&name.len()) && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_') { format!("&g={name}") } else { String::new() }
}

impl Gift {
    pub fn link(&self) -> Option<String> {
        let text = |key: &str, text: &str| {
            let text = sanitize_str(text, 80);
            if text.is_empty() { text } else { format!("&{key}={}", B64_URL.encode(text)) }
        };
        let code = match self {
            Self::Page(target, name) => {
                let (key, id) = match target {
                    Target::Album(id) => ("d", id),
                    Target::Artist(id) => ("r", id),
                    Target::Playlist(id) => ("l", id),
                    _ => return None,
                };
                word(id).then(|| format!("{key}={id}{}", text("t", name)))?
            }
            Self::Songs { ids, name, by } => {
                if ids.is_empty() || ids.len() > MAX_SONGS || !ids.iter().all(|id| is_song(id)) {
                    return None;
                }
                format!("s={}{}{}", ids.concat(), text("t", name), text("a", by))
            }
        };
        Some(format!("{LINK}{code}"))
    }

    /// What it opens.
    pub fn target(self) -> Target {
        match self {
            Self::Page(target, _) => target,
            Self::Songs { ids, name, .. } => Target::Shared(ids.concat(), name),
        }
    }
}

/// Alone, or inside the whole message it came in.
pub fn has_link(text: &str) -> bool {
    text.contains(MARK)
}

/// Written by anyone: ids are only letters, and names only text to show.
pub fn parse(text: &str) -> Option<Gift> {
    let code = text[text.find(MARK)? + MARK.len()..].split_whitespace().next()?;
    let (first, rest) = code.split_once('&').unwrap_or((code, ""));
    let named = |key: &str| {
        let found = rest.split('&').find_map(|part| part.split_once('=').filter(|(k, _)| *k == key)).map(|(_, v)| v).filter(|v| v.len() <= 480);
        let bytes = found.and_then(|v| B64_URL.decode(v).ok()).and_then(|b| String::from_utf8(b).ok());
        sanitize_str(&bytes.unwrap_or_default(), 80)
    };
    let (key, id) = first.split_once('=')?;
    if key == "s" {
        let ids = split(id)?;
        let name = Some(named("t")).filter(|n| !n.is_empty()).unwrap_or_else(|| "Música compartida".into());
        return Some(Gift::Songs { ids, name, by: named("a") });
    }
    if !word(id) {
        return None;
    }
    let target = match key {
        "d" => Target::Album(id.into()),
        "r" => Target::Artist(id.into()),
        "l" => Target::Playlist(id.into()),
        _ => return None,
    };
    Some(Gift::Page(target, named("t")))
}

/// Ids one after another, eleven letters each.
fn split(ids: &str) -> Option<Vec<String>> {
    if ids.is_empty() || !ids.is_ascii() || ids.len() % 11 != 0 || ids.len() / 11 > MAX_SONGS {
        return None;
    }
    let ids: Vec<String> = ids.as_bytes().chunks(11).map(|c| String::from_utf8_lossy(c).into_owned()).collect();
    ids.iter().all(|id| is_song(id)).then_some(ids)
}

/// The songs behind a link, in order. Those YouTube no longer has are left out.
pub fn songs(ids: &str) -> Result<Vec<YtTrack>, String> {
    let ids = split(ids).ok_or("el enlace no está completo")?;
    let found = gather(ids, ask)?;
    if found.is_empty() { Err("estas canciones ya no están".into()) } else { Ok(found) }
}

/// The same for a few ids. None may be left.
pub fn look_up(ids: &[String]) -> Result<Vec<YtTrack>, String> {
    gather(ids.iter().filter(|id| is_song(id)).take(MAX_SONGS).cloned().collect(), ask)
}

/// One missing song makes YouTube refuse them all: then each half is asked for on its own.
fn gather(ids: Vec<String>, mut ask: impl FnMut(&[String]) -> Result<Option<Vec<YtTrack>>, String>) -> Result<Vec<YtTrack>, String> {
    let (mut found, mut waiting) = (Vec::new(), vec![ids]);
    for _ in 0..MAX_ASKS {
        let Some(mut part) = waiting.pop() else { break };
        match ask(&part)? {
            Some(songs) => found.extend(songs),
            None if part.len() > 1 => {
                let second = part.split_off(part.len() / 2);
                waiting.push(second);
                waiting.push(part);
            }
            None => {}
        }
    }
    Ok(found)
}

fn ask(ids: &[String]) -> Result<Option<Vec<YtTrack>>, String> {
    let body = json!({
        "context": { "client": { "clientName": "WEB_REMIX", "clientVersion": "1.20260101.01.00", "hl": "es", "gl": "US" } },
        "videoIds": ids,
    });
    let sent = ureq::post("https://music.youtube.com/youtubei/v1/music/get_queue?prettyPrint=false")
        .config()
        .timeout_global(Some(Duration::from_secs(20)))
        .build()
        .header("Content-Type", "application/json")
        .header("Origin", "https://music.youtube.com")
        .send(body.to_string());
    let text = match sent {
        Ok(mut answer) => answer.body_mut().read_to_string().map_err(|e| e.to_string())?,
        // One that is gone answers 404 among others, and 500 on its own.
        Err(ureq::Error::StatusCode(404)) => return Ok(None),
        Err(ureq::Error::StatusCode(500)) if ids.len() == 1 => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };
    let page: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    Ok(Some(read(&page)))
}

fn read(page: &Value) -> Vec<YtTrack> {
    page["queueDatas"].as_array().into_iter().flatten().filter_map(|entry| song(&entry["content"])).collect()
}

fn song(content: &Value) -> Option<YtTrack> {
    let plain = &content["playlistPanelVideoRenderer"];
    let song = if plain.is_object() { plain } else { &content["playlistPanelVideoWrapperRenderer"]["primaryRenderer"]["playlistPanelVideoRenderer"] };
    let id = song["videoId"].as_str().filter(|id| is_song(id))?;
    let title = song["title"]["runs"][0]["text"].as_str()?;
    // "Queen • A Night at the Opera • 1975", or views where a video has no album.
    let (mut artist, mut artist_id, mut album, mut part) = (String::new(), None, String::new(), 0);
    for run in song["longBylineText"]["runs"].as_array().into_iter().flatten() {
        let text = run["text"].as_str().unwrap_or_default();
        let page = run["navigationEndpoint"]["browseEndpoint"]["browseId"].as_str().unwrap_or_default();
        if text.trim() == "•" {
            part += 1;
        } else if part == 0 {
            artist.push_str(text);
            if artist_id.is_none() && page.starts_with("UC") {
                artist_id = Some(page.to_string());
            }
        } else if page.starts_with("MPREb_") {
            album = text.into();
        }
    }
    let length = song["lengthText"]["runs"][0]["text"].as_str().unwrap_or_default();
    let duration = length.split(':').try_fold(0.0, |sum, n| n.parse::<f64>().ok().map(|n| sum * 60.0 + n)).unwrap_or(0.0);
    let thumbnail = song["thumbnail"]["thumbnails"].as_array().and_then(|t| t.last()).and_then(|t| t["url"].as_str()).map(str::to_string);
    Some(YtTrack { id: id.into(), title: title.into(), artist, album, duration, thumbnail, artist_id })
}

/// A picture for a status, 1080 × 1920: the cover, what it is, and a code to open it.
pub fn picture(title: &str, by: &str, link: &str, cover: Option<&str>, backdrop: Option<&str>) -> String {
    use crate::recap_ui::{escape, fit};
    let mut body = String::new();
    if let Some(data) = backdrop {
        body.push_str(&format!(r#"<image href="data:image/png;base64,{data}" x="-420" y="0" width="1920" height="1920" preserveAspectRatio="xMidYMid slice" opacity="0.8"/>"#));
    }
    body.push_str(r#"<rect width="1080" height="1920" fill="url(#shade)"/>"#);
    if let Some(data) = cover {
        body.push_str(&format!(r#"<image href="data:image/png;base64,{data}" x="80" y="220" width="920" height="920" clip-path="url(#round)"/>"#));
    } else {
        body.push_str(r##"<rect x="80" y="220" width="920" height="920" rx="40" fill="#ffffff" fill-opacity="0.05"/><g transform="translate(348 488) scale(1.5)" opacity="0.5"><rect x="100" y="58" width="26" height="118" rx="13" fill="#2dd4bf"/><ellipse cx="84" cy="178" rx="34" ry="26" transform="rotate(-24 84 178)" fill="#2dd4bf"/><path d="M122 136L184 70M134 126L188 188" fill="none" stroke="#2dd4bf" stroke-width="26" stroke-linecap="round"/></g>"##);
    }
    let mut text = |x: i32, y: i32, size: i32, weight: i32, opacity: f32, content: &str| {
        let tight = if size >= 60 { -(size as f32) * 0.03 } else { 0.0 };
        body.push_str(&format!(r##"<text x="{x}" y="{y}" font-family="Geist" font-size="{size}" font-weight="{weight}" letter-spacing="{tight}" fill="#ececef" fill-opacity="{opacity}">{content}</text>"##));
    };
    let lines = two_lines(title, 21);
    for (i, line) in lines.iter().enumerate() {
        text(80, 1270 + i as i32 * 92, 84, 700, 1.0, &escape(line));
    }
    text(80, 1270 + (lines.len() as i32 - 1) * 92 + 76, 46, 400, 0.8, &fit(by, 36));
    let code = (link.len() <= MAX_QR).then(|| qrcodegen::QrCode::encode_text(link, qrcodegen::QrCodeEcc::Medium).ok()).flatten();
    if let Some(code) = &code {
        text(400, 1700, 46, 600, 1.0, "Escanéalo y escucha");
        text(400, 1758, 36, 400, 0.8, "En Koda o en YouTube Music");
        let mut squares = String::new();
        for y in 0..code.size() {
            for x in 0..code.size() {
                if code.get_module(x, y) {
                    squares.push_str(&format!("M{x} {y}h1v1h-1z"));
                }
            }
        }
        let scale = 240.0 / code.size() as f32;
        body.push_str(&format!(r##"<rect x="80" y="1570" width="280" height="280" rx="28" fill="#ffffff"/><path transform="translate(100 1590) scale({scale})" d="{squares}" fill="#0e0e11" shape-rendering="crispEdges"/>"##));
    }
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="1080" height="1920"><defs><linearGradient id="shade" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#0e0e11" stop-opacity="0.35"/><stop offset="0.5" stop-color="#0e0e11" stop-opacity="0.55"/><stop offset="1" stop-color="#0e0e11" stop-opacity="0.92"/></linearGradient><linearGradient id="mark" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#65e3bd"/><stop offset="1" stop-color="#19a08f"/></linearGradient><clipPath id="round"><rect x="80" y="220" width="920" height="920" rx="40"/></clipPath></defs><rect width="1080" height="1920" fill="#0e0e11"/>{body}<g transform="translate(80 90) scale(0.3125)"><rect width="256" height="256" rx="58" fill="url(#mark)"/><g fill="#ffffff"><rect x="100" y="58" width="26" height="118" rx="13"/><ellipse cx="84" cy="178" rx="34" ry="26" transform="rotate(-24 84 178)"/></g><path d="M122 136L184 70M134 126L188 188" fill="none" stroke="#ffffff" stroke-width="26" stroke-linecap="round"/></g><text x="184" y="147" font-family="Geist" font-size="48" font-weight="600" fill="#ececef">Koda</text></svg>"##
    )
}

/// At most two lines of `max` letters, broken between words where it can be.
fn two_lines(text: &str, max: usize) -> Vec<String> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let letters: Vec<char> = text.chars().collect();
    if letters.len() <= max {
        return vec![text];
    }
    let cut = letters[..=max].iter().rposition(|c| *c == ' ').filter(|i| *i > 0).unwrap_or(max);
    let first = letters[..cut].iter().collect();
    let rest = letters[cut..].iter().collect::<String>().trim_start().to_string();
    let second = if rest.chars().count() > max { format!("{}…", rest.chars().take(max - 1).collect::<String>().trim_end()) } else { rest };
    vec![first, second]
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "dQw4w9WgXcQ";
    const B: &str = "fJ9rUzIMcZQ";

    #[test]
    fn a_link_wears_only_a_clean_name_and_a_known_picture() {
        assert_eq!(dress("", None), "");
        assert_eq!(dress(" \u{202e}\n ", Some("../../etc")), dress("", None));
        assert_eq!(dress("Ñu", Some(A)), format!("&t={}&c={A}", B64_URL.encode("Ñu")));
        let long = dress(&"á".repeat(500), None);
        assert!(long.len() <= 3 + 160, "{}", long.len());
        let art = "a-B_9".repeat(10);
        assert_eq!(dress_picture(&format!("https://lh3.googleusercontent.com/{art}=w120-h120-l90-rj")), format!("&g={art}"));
        for bad in ["https://otro.example/aaaaaaaaaaaaaaaaaaaaaaaaaa", "https://lh3.googleusercontent.com/a/b?c=d&e", "https://lh3.googleusercontent.com/corto", "file:///C:/x.jpg", ""] {
            assert_eq!(dress_picture(bad), "", "{bad}");
        }
        // Koda still reads a link dressed like this.
        let link = Gift::Page(Target::Album("MPREb_x".into()), "Disco".into()).link().unwrap();
        assert_eq!(parse(&format!("{link}&g={art}")), parse(&link));
    }

    fn list(ids: &[&str]) -> Gift {
        Gift::Songs { ids: ids.iter().map(|s| s.to_string()).collect(), name: "Viaje al sur ñ 🎧".into(), by: String::new() }
    }

    fn track(id: &str) -> YtTrack {
        YtTrack { id: id.into(), title: id.into(), artist: String::new(), album: String::new(), duration: 1.0, thumbnail: None, artist_id: None }
    }

    #[test]
    fn what_is_shared_comes_back_the_same() {
        let song = Gift::Songs { ids: vec![A.into()], name: "Never Gonna Give You Up".into(), by: "Rick Astley".into() };
        let album = Gift::Page(Target::Album("MPREb_abc-12".into()), "Clásicos & más".into());
        for gift in [song, album, list(&[A, B]), Gift::Page(Target::Artist("UCxyz".into()), "Queen".into()), Gift::Page(Target::Playlist("PL12".into()), String::new())] {
            let link = gift.link().unwrap();
            assert_eq!(parse(&link), Some(gift.clone()));
            assert_eq!(parse(&format!("Escucha esto: {link} ¡ya!")), Some(gift.clone()));
            assert_eq!(parse(&link.replace(LINK, "koda://musica#")), Some(gift.clone()));
            assert_eq!(parse(&link.replace(LINK, "koda-musica#")), Some(gift));
        }
    }

    #[test]
    fn nothing_but_ids_gets_in() {
        let many = A.repeat(MAX_SONGS + 1);
        for bad in ["", "s=", "s=corto", "s=../../etc/p", "s=dQw4w9WgXc%", "s=áéíóúáéíóú", "d=../x", "d=", "l=a/b", "r=<script>", "x=abc", "d", "=abc", "&&&", &format!("s={A}x"), &format!("s={many}")] {
            assert_eq!(parse(&format!("koda://musica#{bad}")), None, "{bad}");
        }
        // Names that lie, break or never end are only text, or nothing.
        let name = |raw: &[u8]| parse(&format!("koda://musica#s={A}&t={}", B64_URL.encode(raw)));
        let read = |raw: &[u8]| match name(raw) { Some(Gift::Songs { name, .. }) => name, _ => panic!() };
        assert_eq!(read(b"a\n\0b"), "ab");
        assert_eq!(read(&[0xff, 0xfe]), "Música compartida");
        assert!(read("x".repeat(200).as_bytes()).chars().count() <= 80);
        assert_eq!(read("x".repeat(9000).as_bytes()), "Música compartida");
    }

    #[test]
    fn only_what_others_can_open_is_shared() {
        assert_eq!(list(&[]).link(), None);
        assert_eq!(list(&["archivo.mp3"]).link().is_some(), false);
        assert_eq!(list(&[A; MAX_SONGS + 1]).link(), None);
        assert_eq!(Gift::Page(Target::Radio("RDx".into(), "Queen".into()), String::new()).link(), None);
        // A friend's page kept only in this Koda.
        assert_eq!(Gift::Page(Target::Artist("local:queen".into()), String::new()).link(), None);
        assert!(list(&[A; MAX_SONGS]).link().unwrap().len() < 1400);
        assert!(list(&[A; 30]).link().unwrap().len() <= MAX_QR);
    }

    #[test]
    fn songs_that_are_gone_do_not_take_the_rest() {
        let ids: Vec<String> = (0..100).map(|i| format!("{i:011}")).collect();
        let gone = [&ids[0], &ids[41], &ids[99]];
        let mut asks = 0;
        let found = gather(ids.clone(), |part| {
            asks += 1;
            Ok((!part.iter().any(|id| gone.contains(&id))).then(|| part.iter().map(|id| track(id)).collect()))
        }).unwrap();
        let expected: Vec<&String> = ids.iter().filter(|id| !gone.contains(id)).collect();
        assert_eq!(found.iter().map(|t| &t.id).collect::<Vec<_>>(), expected);
        assert!(asks <= MAX_ASKS, "{asks}");
        // All gone: it gives up instead of asking for ever.
        let mut asks = 0;
        assert!(gather(ids, |_| { asks += 1; Ok(None) }).unwrap().is_empty());
        assert_eq!(asks, MAX_ASKS);
    }

    #[test]
    fn a_song_is_read_with_its_artist_and_album() {
        let run = |text: &str, id: &str| json!({ "text": text, "navigationEndpoint": { "browseEndpoint": { "browseId": id } } });
        let song = json!({ "videoId": A, "title": { "runs": [{ "text": "Uno" }] }, "lengthText": { "runs": [{ "text": "1:02:03" }] },
            "longBylineText": { "runs": [run("Ana", "UC1"), { "text": " y " }, run("Luis", "UC2"), { "text": " • " }, run("Disco", "MPREb_1"), { "text": " • " }, { "text": "1999" }] },
            "thumbnail": { "thumbnails": [{ "url": "https://a/1" }, { "url": "https://a/2" }] } });
        let page = json!({ "queueDatas": [{ "content": { "playlistPanelVideoRenderer": song } }, { "content": { "playlistPanelVideoWrapperRenderer": { "primaryRenderer": { "playlistPanelVideoRenderer": song } } } }, { "content": {} }, 3] });
        let found = read(&page);
        assert_eq!(found.len(), 2);
        let first = &found[0];
        assert_eq!((first.artist.as_str(), first.album.as_str(), first.duration, first.artist_id.as_deref()), ("Ana y Luis", "Disco", 3723.0, Some("UC1")));
        assert_eq!(first.thumbnail.as_deref(), Some("https://a/2"));
        assert!(read(&json!({})).is_empty());
    }

    #[test]
    fn a_long_title_takes_two_lines() {
        assert_eq!(two_lines("Corta", 10), ["Corta"]);
        assert_eq!(two_lines("Una canción de verdad larga", 12), ["Una canción", "de verdad l…"]);
        assert_eq!(two_lines(&"ñ".repeat(30), 12), ["ñ".repeat(12), format!("{}…", "ñ".repeat(11))]);
    }

    #[test]
    fn the_picture_is_drawn_and_its_code_can_be_seen() {
        let link = Gift::Songs { ids: vec![A.into()], name: "Tom & Jerry <3 en la ciudad que no duerme".into(), by: "Ñandú".into() }.link().unwrap();
        let png = crate::recap_ui::paint(&picture("Tom & Jerry <3 en la ciudad que no duerme", "Ñandú", &link, None, None)).unwrap();
        let image = image::load_from_memory(&png).unwrap().to_luma8();
        assert_eq!(image.dimensions(), (1080, 1920));
        // White margin, then the dark corner of the code.
        assert!(image.get_pixel(90, 1700).0[0] > 240 && image.get_pixel(103, 1593).0[0] < 40);
        if let Ok(to) = std::env::var("KODA_PICTURE") {
            std::fs::write(to, png).unwrap();
        }
    }

    /// `cargo test share -- --ignored`
    #[test]
    #[ignore = "asks YouTube Music"]
    fn real_songs_come_with_one_gone() {
        let found = songs(&format!("{A}xxxxxxxxxxx{B}")).unwrap();
        assert_eq!(found.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), [A, B]);
        assert_eq!((found[0].artist.as_str(), found[0].duration), ("Rick Astley", 214.0));
    }
}
