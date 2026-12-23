//! Links pasted in the search box: a song, album, artist or list from YouTube, Spotify, Apple Music
//! or Deezer becomes the same thing in Koda. Only ids read from the link travel, never the link.

use serde_json::Value;

use crate::{online, spotify};
use crate::online::Target;
use crate::youtube::{self, YtTrack};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Service {
    Spotify,
    Apple,
    Deezer,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Song,
    Album,
    Artist,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Link {
    /// A YouTube video, by its id.
    Video(String),
    YouTubeList(String),
    YouTubeAlbum(String),
    YouTubeArtist(String),
    SpotifyList(String),
    /// Something to look up by name. The last field is Apple's shop ("es").
    Other(Service, Kind, String, String),
    /// A link Koda can't read.
    Unknown,
}

/// What a link turned out to be.
pub enum Found {
    Song(YtTrack),
    Page(Target),
}

/// `None` when the text is not a link: then it is a search.
pub fn parse(text: &str) -> Option<Link> {
    let text = text.trim();
    // Phone keyboards may write "Https://": the host doesn't care, ids do.
    let lower = text.to_ascii_lowercase();
    if text.contains(char::is_whitespace) {
        return None;
    }
    if let Some(rest) = lower.strip_prefix("spotify:") {
        let mut parts = text[text.len() - rest.len()..].split(':');
        return Some(spotify_link(parts.next().unwrap_or(""), parts.next().unwrap_or("")));
    }
    let bare = lower.strip_prefix("https://").or_else(|| lower.strip_prefix("http://"));
    let (secure, rest) = (bare.is_some(), &text[text.len() - bare.unwrap_or(&lower).len()..]);
    let (address, query) = rest.split_once('?').unwrap_or((rest, ""));
    let address = address.split('#').next().unwrap_or("");
    let (host, path) = address.split_once('/').unwrap_or((address, ""));
    let host = host.to_ascii_lowercase();
    let host = host.trim_start_matches("www.").trim_start_matches("m.");
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    let param = |name: &str| query.split('#').next().unwrap_or("").split('&').find_map(|p| p.split_once('=').filter(|(k, _)| *k == name).map(|(_, v)| v));
    let video = |id: &str| if is_id(id) && id.len() == 11 { Link::Video(id.into()) } else { Link::Unknown };
    // The word before the id, wherever a language or a name was put in the path.
    let after = |word: &str| parts.iter().position(|p| *p == word).and_then(|i| parts.get(i + 1)).copied();
    Some(match host {
        "youtu.be" => video(parts.first().copied().unwrap_or("")),
        "youtube.com" | "music.youtube.com" => {
            if let Some(id) = param("v").or(after("shorts")).or(after("live")) {
                video(id)
            } else if let Some(id) = param("list").filter(|id| is_id(id)) {
                Link::YouTubeList(id.strip_prefix("VL").unwrap_or(id).into())
            } else if let Some(id) = after("channel").filter(|id| is_id(id)) {
                Link::YouTubeArtist(id.into())
            } else {
                match after("browse").filter(|id| is_id(id)) {
                    Some(id) if id.starts_with("MPREb_") => Link::YouTubeAlbum(id.into()),
                    Some(id) if id.starts_with("UC") => Link::YouTubeArtist(id.into()),
                    Some(id) if id.starts_with("VL") => Link::YouTubeList(id[2..].into()),
                    _ => Link::Unknown,
                }
            }
        }
        "open.spotify.com" => {
            let at = parts.len().saturating_sub(2);
            match parts[at..] {
                [kind, id] => spotify_link(kind, id),
                _ => Link::Unknown,
            }
        }
        "music.apple.com" | "itunes.apple.com" => {
            let shop = parts.first().filter(|p| p.len() == 2 && is_id(p)).copied().unwrap_or("us");
            let id = param("i").or(parts.last().copied()).unwrap_or("").trim_start_matches("id");
            let kind = if param("i").is_some() || parts.contains(&"song") {
                Some(Kind::Song)
            } else if parts.contains(&"album") {
                Some(Kind::Album)
            } else if parts.contains(&"artist") {
                Some(Kind::Artist)
            } else {
                None
            };
            match kind {
                Some(kind) if is_number(id) => Link::Other(Service::Apple, kind, id.into(), shop.to_ascii_lowercase()),
                _ => Link::Unknown,
            }
        }
        "deezer.com" => [("track", Kind::Song), ("album", Kind::Album), ("artist", Kind::Artist)]
            .into_iter()
            .find_map(|(word, kind)| after(word).filter(|id| is_number(id)).map(|id| Link::Other(Service::Deezer, kind, id.into(), String::new())))
            .unwrap_or(Link::Unknown),
        _ if secure => Link::Unknown,
        _ => return None,
    })
}

fn spotify_link(kind: &str, id: &str) -> Link {
    let kind = match kind {
        "playlist" => None,
        "track" => Some(Kind::Song),
        "album" => Some(Kind::Album),
        "artist" => Some(Kind::Artist),
        _ => return Link::Unknown,
    };
    if id.len() != 22 || !id.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Link::Unknown;
    }
    match kind {
        Some(kind) => Link::Other(Service::Spotify, kind, id.into(), String::new()),
        None => Link::SpotifyList(id.into()),
    }
}

fn is_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 120 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn is_number(id: &str) -> bool {
    !id.is_empty() && id.len() <= 20 && id.chars().all(|c| c.is_ascii_digit())
}

/// Name, artists and seconds of something in another service.
fn describe(service: Service, kind: Kind, id: &str, shop: &str) -> Result<spotify::Song, String> {
    let json = |url: String| -> Result<Value, String> {
        let text = ureq::get(&url).call().map_err(|e| e.to_string())?.body_mut().read_to_string().map_err(|e| e.to_string())?;
        serde_json::from_str(&text).map_err(|e| e.to_string())
    };
    let song = match service {
        Service::Spotify => {
            let word = match kind {
                Kind::Song => "track",
                Kind::Album => "album",
                Kind::Artist => "artist",
            };
            spotify::describe(word, id)?
        }
        Service::Apple => apple(&json(format!("https://itunes.apple.com/lookup?id={id}&country={shop}"))?, kind),
        Service::Deezer => {
            let word = match kind {
                Kind::Song => "track",
                Kind::Album => "album",
                Kind::Artist => "artist",
            };
            deezer(&json(format!("https://api.deezer.com/{word}/{id}"))?, kind)
        }
    };
    if song.title.is_empty() { Err("ese enlace no tiene nada público".into()) } else { Ok(song) }
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or("").trim().to_string()
}

fn apple(answer: &Value, kind: Kind) -> spotify::Song {
    let item = &answer["results"][0];
    let title = text(&item[match kind {
        Kind::Song => "trackName",
        Kind::Album => "collectionName",
        Kind::Artist => "artistName",
    }]);
    // The shop adds what kind of record it is; YouTube Music doesn't.
    let title = title.trim_end_matches(" - Single").trim_end_matches(" - EP").to_string();
    spotify::Song { title, artists: vec![text(&item["artistName"])], duration: item["trackTimeMillis"].as_f64().unwrap_or(0.0) / 1000.0 }
}

fn deezer(answer: &Value, kind: Kind) -> spotify::Song {
    let title = text(&answer[if kind == Kind::Artist { "name" } else { "title" }]);
    let duration = if kind == Kind::Song { answer["duration"].as_f64().unwrap_or(0.0) } else { 0.0 };
    spotify::Song { title, artists: vec![text(&answer["artist"]["name"])], duration }
}

/// Finds in YouTube Music what the link points to (not for `SpotifyList` nor `Unknown`).
pub fn resolve(link: Link, done: impl FnOnce(Result<Found, String>) + Send + 'static) {
    std::thread::spawn(move || {
        let page = |target| Ok(Found::Page(target));
        done(match link {
            Link::Video(id) => video(&id).map(Found::Song),
            Link::YouTubeList(id) => page(Target::Playlist(id)),
            Link::YouTubeAlbum(id) => page(Target::Album(id)),
            Link::YouTubeArtist(id) => page(Target::Artist(id)),
            Link::Other(service, kind, id, shop) => describe(service, kind, &id, &shop).and_then(|song| look_up(song, kind)),
            Link::SpotifyList(_) | Link::Unknown => Err("no reconozco ese enlace".into()),
        });
    });
}

fn video(id: &str) -> Result<YtTrack, String> {
    let yt = youtube::get()?;
    let details = yt.runtime.block_on(yt.client.query().music_details(id)).map_err(|e| e.to_string())?;
    Ok(online::track(details.track))
}

pub(crate) fn look_up(song: spotify::Song, kind: Kind) -> Result<Found, String> {
    let (send, receive) = std::sync::mpsc::channel();
    let name = song.title.clone();
    let artist = song.artists.first().cloned().unwrap_or_default();
    match kind {
        Kind::Song => online::match_songs(vec![song], move |r| {
            let _ = send.send(r.map(|mut found| found.pop().flatten().map(Found::Song)));
        }),
        Kind::Album => online::find_album(artist, song.title, move |r| {
            let _ = send.send(r.map(|id| id.map(|id| Found::Page(Target::Album(id)))));
        }),
        Kind::Artist => online::find_artist_exact(song.title, move |r| {
            let _ = send.send(r.map(|id| id.map(|id| Found::Page(Target::Artist(id)))));
        }),
    }
    receive.recv().map_err(|e| e.to_string())??.ok_or(format!("«{name}» no está en YouTube Music"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_are_told_from_searches() {
        let other = |s, k, id: &str, shop: &str| Some(Link::Other(s, k, id.into(), shop.into()));
        assert_eq!(parse("daft punk discovery"), None);
        assert_eq!(parse("AC/DC"), None);
        assert_eq!(parse("m.A.A.d"), None);
        assert_eq!(parse("https://youtu.be/dQw4w9WgXcQ?si=abc"), Some(Link::Video("dQw4w9WgXcQ".into())));
        assert_eq!(parse("Https://music.youtube.com/watch?v=dQw4w9WgXcQ&list=RDAMVM"), Some(Link::Video("dQw4w9WgXcQ".into())));
        assert_eq!(parse("youtube.com/shorts/dQw4w9WgXcQ"), Some(Link::Video("dQw4w9WgXcQ".into())));
        assert_eq!(parse("https://music.youtube.com/playlist?list=PLabcdefghijk"), Some(Link::YouTubeList("PLabcdefghijk".into())));
        assert_eq!(parse("https://music.youtube.com/browse/MPREb_abc123"), Some(Link::YouTubeAlbum("MPREb_abc123".into())));
        assert_eq!(parse("https://open.spotify.com/intl-es/track/4cOdK2wGLETKBW3PvgPWqT?si=1"), other(Service::Spotify, Kind::Song, "4cOdK2wGLETKBW3PvgPWqT", ""));
        assert_eq!(parse("spotify:album:6N9PS4QXF1D0OWPk0Sxtb4"), other(Service::Spotify, Kind::Album, "6N9PS4QXF1D0OWPk0Sxtb4", ""));
        assert_eq!(parse("https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M"), Some(Link::SpotifyList("37i9dQZF1DXcBWIGoYBM5M".into())));
        assert_eq!(parse("https://music.apple.com/us/album/x/1559523357?i=1559523359&uo=4"), other(Service::Apple, Kind::Song, "1559523359", "us"));
        assert_eq!(parse("https://music.apple.com/ve/album/3-originals/1559523357"), other(Service::Apple, Kind::Album, "1559523357", "ve"));
        assert_eq!(parse("https://www.deezer.com/es/track/3135556"), other(Service::Deezer, Kind::Song, "3135556", ""));
        assert_eq!(parse("https://example.com/x"), Some(Link::Unknown));
        assert_eq!(parse("https://open.spotify.com/"), Some(Link::Unknown));
        assert_eq!(parse("https://youtu.be/../../etc"), Some(Link::Unknown));
    }

    #[test]
    #[ignore = "needs the network"]
    fn songs_from_other_services_are_found() {
        for link in ["https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT", "https://music.apple.com/us/album/x/1559523357?i=1559523359", "https://www.deezer.com/track/3135556", "https://youtu.be/dQw4w9WgXcQ"] {
            let (send, receive) = std::sync::mpsc::channel();
            resolve(parse(link).unwrap(), move |r| drop(send.send(r)));
            match receive.recv().unwrap() {
                Ok(Found::Song(track)) => println!("{link}: {} - {} ({})", track.artist, track.title, track.duration),
                Ok(Found::Page(_)) => panic!("{link}: a page"),
                Err(error) => panic!("{link}: {error}"),
            }
        }
        let (send, receive) = std::sync::mpsc::channel();
        resolve(parse("https://open.spotify.com/album/6N9PS4QXF1D0OWPk0Sxtb4").unwrap(), move |r| drop(send.send(r)));
        assert!(matches!(receive.recv().unwrap(), Ok(Found::Page(Target::Album(_)))));
    }
}
