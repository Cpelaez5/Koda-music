//! Spotify playlists brought in by link, with no account.
//!
//! A public playlist's embed page (`open.spotify.com/embed/playlist/<id>`) carries its name and
//! songs (title, artists, length) as JSON. Koda only reads that: nothing is played from Spotify.
//! Each song is then found in the user's own music or on YouTube Music (see `online::match_song`).

use serde::Deserialize;

/// The playlist id from an open.spotify.com link (`/playlist/<id>`, also `/intl-es/playlist/…`)
/// or a `spotify:playlist:<id>` URI.
pub fn playlist_id(input: &str) -> Option<String> {
    let input = input.trim();
    let rest = if let Some(uri) = input.strip_prefix("spotify:playlist:") {
        uri
    } else {
        let at = input.find("open.spotify.com/")?;
        let path = &input[at + "open.spotify.com/".len()..];
        let at = path.find("playlist/")?;
        &path[at + "playlist/".len()..]
    };
    let id: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
    (id.len() == 22).then_some(id)
}

#[derive(Clone, Debug, PartialEq)]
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
}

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

/// The playlist in an embed page's HTML.
pub fn parse_embed(html: &str) -> Option<List> {
    const OPEN: &str = r#"<script id="__NEXT_DATA__" type="application/json">"#;
    let start = html.find(OPEN)? + OPEN.len();
    let end = start + html[start..].find("</script>")?;
    let data: NextData = serde_json::from_str(&html[start..end]).ok()?;
    let entity = data.props.page_props.state.data.entity;
    let songs = entity
        .track_list
        .into_iter()
        .filter(|t| !t.title.trim().is_empty())
        .map(|t| Song {
            title: t.title.trim().to_string(),
            // "Don Toliver,\u{a0}Tame Impala": the embed separates artists with a no-break space.
            artists: t.subtitle.split(',').map(|a| a.replace('\u{a0}', " ").trim().to_string()).filter(|a| !a.is_empty()).collect(),
            duration: t.duration as f64 / 1000.0,
        })
        .collect();
    Some(List { name: entity.name.trim().to_string(), songs })
}

/// Downloads and reads a public playlist (blocking: call it off the UI thread).
pub fn fetch(id: &str) -> Result<List, String> {
    let url = format!("https://open.spotify.com/embed/playlist/{id}");
    let html = ureq::get(&url)
        .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:140.0) Gecko/20100101 Firefox/140.0")
        .call()
        .map_err(|e| format!("No se pudo abrir la lista de Spotify: {e}"))?
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("No se pudo leer la lista de Spotify: {e}"))?;
    let list = parse_embed(&html).ok_or("Spotify no devolvió la lista (¿es pública?)")?;
    if list.songs.is_empty() {
        return Err("La lista de Spotify está vacía o es privada".into());
    }
    Ok(list)
}

#[cfg(test)]
mod tests {
    #[test]
    fn links_give_the_playlist_id() {
        let id = "37i9dQZF1DXcBWIGoYBM5M";
        assert_eq!(super::playlist_id(&format!("https://open.spotify.com/playlist/{id}?si=abc")).as_deref(), Some(id));
        assert_eq!(super::playlist_id(&format!("https://open.spotify.com/intl-es/playlist/{id}")).as_deref(), Some(id));
        assert_eq!(super::playlist_id(&format!("spotify:playlist:{id}")).as_deref(), Some(id));
        assert_eq!(super::playlist_id("https://music.youtube.com/playlist?list=PL123"), None);
        assert_eq!(super::playlist_id("https://open.spotify.com/album/37i9dQZF1DXcBWIGoYBM5M"), None);
    }

    #[test]
    fn the_embed_page_gives_the_songs() {
        let html = r#"<html><script id="__NEXT_DATA__" type="application/json">{"props":{"pageProps":{"state":{"data":{"entity":{"name":"Today’s Top Hits","trackList":[{"title":"VOGUE (feat. Tame Impala & FKA Twigs)","subtitle":"Don Toliver, Tame Impala, FKA twigs","duration":187906},{"title":"","subtitle":"x","duration":1}]}}}}}}</script></html>"#;
        let list = super::parse_embed(html).expect("parsed");
        assert_eq!(list.name, "Today’s Top Hits");
        assert_eq!(list.songs.len(), 1, "a song without a title is skipped");
        assert_eq!(list.songs[0].artists, vec!["Don Toliver", "Tame Impala", "FKA twigs"]);
        assert!((list.songs[0].duration - 187.906).abs() < 0.001);
        assert!(super::parse_embed("<html>no data</html>").is_none());
    }
}
