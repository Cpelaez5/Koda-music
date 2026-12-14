//! YouTube Music browsing beyond song search: artists, playlists, albums, mixes and genre
//! playlists, through RustyPipe. Everything runs on the YouTube runtime and comes back through a
//! callback; artist pages are cached on disk for a few days, so an artist seen before opens at
//! once (and still opens offline).

use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rustypipe::model::{AlbumItem, AlbumType, ArtistItem, MusicPlaylistItem, Thumbnail, TrackItem};
use serde::{Deserialize, Serialize};

use crate::youtube::{self, YtTrack};

/// How long a cached artist page is trusted.
const ARTIST_TTL: Duration = Duration::from_secs(3 * 24 * 3600);

/// What a card opens.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Target {
    Artist(String),
    Playlist(String),
    Album(String),
    /// A mix: the radio id and whose it is ("Mix de CKay").
    Radio(String, String),
    /// A mix grown from one song: its video id and title.
    SongRadio(String, String),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Card {
    pub title: String,
    pub subtitle: String,
    pub thumbnail: Option<String>,
    pub target: Target,
}

#[derive(Clone, Debug, Default)]
pub struct SearchAll {
    pub tracks: Vec<YtTrack>,
    pub artists: Vec<Card>,
    pub playlists: Vec<Card>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ArtistPage {
    pub id: String,
    pub name: String,
    pub image: Option<String>,
    pub subscribers: Option<u64>,
    pub tracks: Vec<YtTrack>,
    pub albums: Vec<Card>,
    pub playlists: Vec<Card>,
    pub similar: Vec<Card>,
    pub radio_id: Option<String>,
    /// Seconds since the epoch, for the cache.
    #[serde(default)]
    pub fetched: u64,
}

#[derive(Clone, Debug, Default)]
pub struct OnlineList {
    pub name: String,
    pub subtitle: String,
    pub thumbnail: Option<String>,
    pub tracks: Vec<YtTrack>,
}

pub(crate) fn best(thumbnails: &[Thumbnail]) -> Option<String> {
    thumbnails.iter().max_by_key(|t| t.width).map(|t| youtube::upscale(&t.url))
}

pub fn track(track: TrackItem) -> YtTrack {
    YtTrack {
        thumbnail: best(&track.cover),
        artist: track.artists.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", "),
        artist_id: track.artists.iter().find_map(|a| a.id.clone()).or(track.artist_id.clone()),
        album: track.album.map(|a| a.name).unwrap_or_default(),
        duration: track.duration.unwrap_or(0) as f64,
        title: track.name,
        id: track.id,
    }
}

fn artist_card(artist: ArtistItem) -> Card {
    let subtitle = artist.subscriber_count.map(followers).unwrap_or_else(|| "Artista".into());
    Card { title: artist.name, subtitle, thumbnail: best(&artist.avatar), target: Target::Artist(artist.id) }
}

fn album_card(album: AlbumItem) -> Card {
    let kind = match album.album_type {
        AlbumType::Single => "Sencillo",
        AlbumType::Ep => "EP",
        _ => "Álbum",
    };
    let subtitle = match album.year {
        Some(year) => format!("{kind} · {year}"),
        None => kind.to_string(),
    };
    Card { title: album.name, subtitle, thumbnail: best(&album.cover), target: Target::Album(album.id) }
}

fn playlist_card(playlist: MusicPlaylistItem) -> Card {
    let owner = playlist.channel.as_ref().map(|c| c.name.clone()).unwrap_or_else(|| "YouTube Music".into());
    let subtitle = match playlist.track_count {
        Some(n) => format!("{owner} · {n} canciones"),
        None => owner,
    };
    Card { title: playlist.name, subtitle, thumbnail: best(&playlist.thumbnail), target: Target::Playlist(playlist.id) }
}

/// "4,4 M seguidores".
pub fn followers(count: u64) -> String {
    let short = match count {
        n if n >= 1_000_000 => format!("{:.1} M", n as f64 / 1e6).replace(".0 ", " ").replace('.', ","),
        n if n >= 1_000 => format!("{} K", n / 1_000),
        n => n.to_string(),
    };
    format!("{short} seguidores")
}

/// Runs a query on the YouTube runtime; a panic inside RustyPipe becomes an error.
pub(crate) fn run<T: Send + 'static>(
    work: impl std::future::Future<Output = Result<T, String>> + Send + 'static,
    done: impl FnOnce(Result<T, String>) + Send + 'static,
) {
    let yt = match youtube::get() {
        Ok(yt) => yt,
        Err(error) => return done(Err(error)),
    };
    yt.runtime.spawn(async move {
        let result = tokio::spawn(work).await.unwrap_or_else(|_| Err("YouTube no respondió, inténtalo de nuevo".into()));
        done(result);
    });
}

/// Songs, artists and playlists for a query, fetched at the same time.
pub fn search(text: String, done: impl FnOnce(Result<SearchAll, String>) + Send + 'static) {
    run(
        async move {
            let yt = youtube::get()?;
            let query = yt.client.query();
            let (tracks, artists, playlists) = tokio::join!(
                query.music_search_tracks(&text),
                query.music_search_artists(&text),
                query.music_search_playlists(&text, false),
            );
            Ok(SearchAll {
                tracks: tracks.map_err(|e| e.to_string())?.items.items.into_iter().map(track).collect(),
                artists: artists.map(|r| r.items.items.into_iter().take(10).map(artist_card).collect()).unwrap_or_default(),
                playlists: playlists.map(|r| r.items.items.into_iter().take(12).map(playlist_card).collect()).unwrap_or_default(),
            })
        },
        done,
    );
}

fn cache_file(id: &str) -> PathBuf {
    let safe: String = id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
    crate::paths::cache().join("online").join(format!("artist-{safe}.json"))
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// A cached artist page, if fresh enough.
pub fn cached_artist(id: &str) -> Option<ArtistPage> {
    let page: ArtistPage = serde_json::from_slice(&std::fs::read(cache_file(id)).ok()?).ok()?;
    (now().saturating_sub(page.fetched) < ARTIST_TTL.as_secs()).then_some(page)
}

/// An artist's page (from the cache when fresh).
pub fn artist(id: String, done: impl FnOnce(Result<ArtistPage, String>) + Send + 'static) {
    if let Some(page) = cached_artist(&id) {
        return done(Ok(page));
    }
    run(
        async move {
            let yt = youtube::get()?;
            let artist = yt.client.query().music_artist(&id, false).await.map_err(|e| e.to_string())?;
            let page = ArtistPage {
                id: artist.id,
                name: artist.name,
                image: best(&artist.header_image),
                subscribers: artist.subscriber_count,
                tracks: artist.tracks.into_iter().map(track).collect(),
                albums: artist.albums.into_iter().map(album_card).collect(),
                playlists: artist.playlists.into_iter().map(playlist_card).collect(),
                similar: artist.similar_artists.into_iter().map(artist_card).collect(),
                radio_id: artist.radio_id,
                fetched: now(),
            };
            let file = cache_file(&id);
            if let Some(dir) = file.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if let Ok(json) = serde_json::to_vec(&page) {
                let _ = std::fs::write(file, json);
            }
            Ok(page)
        },
        done,
    );
}

/// YouTube Music playlists for a genre (e.g. "Indie Rock").
pub fn genre_playlists(genre: String, done: impl FnOnce(Result<Vec<Card>, String>) + Send + 'static) {
    run(
        async move {
            let yt = youtube::get()?;
            let found = yt.client.query().music_search_playlists(&genre, false).await.map_err(|e| e.to_string())?;
            Ok(found.items.items.into_iter().take(12).map(playlist_card).collect())
        },
        done,
    );
}

/// A playlist's or album's tracks.
pub fn list(target: Target, done: impl FnOnce(Result<OnlineList, String>) + Send + 'static) {
    run(
        async move {
            let yt = youtube::get()?;
            let query = yt.client.query();
            match target {
                Target::Playlist(id) => {
                    let list = query.music_playlist(&id).await.map_err(|e| e.to_string())?;
                    let owner = list.channel.map(|c| c.name).unwrap_or_else(|| "YouTube Music".into());
                    Ok(OnlineList {
                        subtitle: owner,
                        name: list.name,
                        thumbnail: best(&list.thumbnail),
                        tracks: list.tracks.items.into_iter().map(track).collect(),
                    })
                }
                Target::Album(id) => {
                    let album = query.music_album(&id).await.map_err(|e| e.to_string())?;
                    let artists = album.artists.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", ");
                    let subtitle = match album.year {
                        Some(year) => format!("{artists} · {year}"),
                        None => artists,
                    };
                    let cover = best(&album.cover);
                    Ok(OnlineList {
                        subtitle,
                        name: album.name,
                        tracks: album
                            .tracks
                            .into_iter()
                            .map(track)
                            .map(|mut t| {
                                // Album tracks often come without their own cover.
                                if t.thumbnail.is_none() {
                                    t.thumbnail = cover.clone();
                                }
                                t
                            })
                            .collect(),
                        thumbnail: cover,
                    })
                }
                Target::Radio(id, artist) => {
                    let tracks = query.music_radio(&id).await.map_err(|e| e.to_string())?;
                    let tracks: Vec<YtTrack> = tracks.items.into_iter().map(track).collect();
                    Ok(OnlineList {
                        name: format!("Mix de {artist}"),
                        subtitle: "Sus canciones y otras parecidas, de YouTube Music".into(),
                        thumbnail: tracks.first().and_then(|t| t.thumbnail.clone()),
                        tracks,
                    })
                }
                Target::SongRadio(id, title) => {
                    let tracks = query.music_radio_track(&id).await.map_err(|e| e.to_string())?;
                    let tracks: Vec<YtTrack> = tracks.items.into_iter().map(track).collect();
                    Ok(OnlineList {
                        name: format!("Mix: {title}"),
                        subtitle: "Canciones parecidas, de YouTube Music".into(),
                        thumbnail: tracks.first().and_then(|t| t.thumbnail.clone()),
                        tracks,
                    })
                }
                Target::Artist(_) => Err("No es una lista".into()),
            }
        },
        done,
    );
}

/// The YouTube Music channel of the artist best matching `name`.
/// Its channel id and picture.
pub fn find_artist(name: String, done: impl FnOnce(Result<Option<(String, Option<String>)>, String>) + Send + 'static) {
    run(
        async move {
            let yt = youtube::get()?;
            let found = yt.client.query().music_search_artists(&name).await.map_err(|e| e.to_string())?;
            Ok(found.items.items.into_iter().next().map(|a| (a.id, best(&a.avatar))))
        },
        done,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follower_counts_read_naturally() {
        assert_eq!(followers(4_400_000), "4,4 M seguidores");
        assert_eq!(followers(2_000_000), "2 M seguidores");
        assert_eq!(followers(12_500), "12 K seguidores");
        assert_eq!(followers(900), "900 seguidores");
    }
}

/// Title or name reduced to letters and digits ("Dancin (feat. Luvli) [Krono Remix]" and
/// "Dancin (feat. Luvli) (Krono Remix)" match).
fn simplify(text: &str) -> String {
    text.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

fn same_name(a: &str, b: &str) -> bool {
    let (a, b) = (simplify(a), simplify(b));
    !a.is_empty() && !b.is_empty() && (a == b || (a.len().min(b.len()) >= 4 && (a.starts_with(&b) || b.starts_with(&a))))
}

/// The YouTube Music song that is this song from another service (a Spotify playlist), if a
/// search finds one that clearly is: same artist, same title and about the same length.
pub fn match_songs(songs: Vec<crate::spotify::Song>, done: impl FnOnce(Result<Vec<Option<YtTrack>>, String>) + Send + 'static) {
    run(
        async move {
            let yt = youtube::get()?;
            let mut found = Vec::with_capacity(songs.len());
            // A few searches at a time: fast, without hammering YouTube.
            for chunk in songs.chunks(6) {
                let handles: Vec<_> = chunk
                    .iter()
                    .cloned()
                    .map(|song| {
                        let query = yt.client.query();
                        tokio::spawn(async move {
                            let artist = song.artists.first().cloned().unwrap_or_default();
                            let text = format!("{artist} {}", base_title(&song.title));
                            let results = query.music_search_tracks(&text).await.ok()?;
                            results
                                .items
                                .items
                                .into_iter()
                                .take(6)
                                .map(track)
                                .map(|t| (song_score(&song, &t), t))
                                .filter(|(score, _)| *score >= 60)
                                .max_by_key(|(score, _)| *score)
                                .map(|(_, t)| t)
                        })
                    })
                    .collect();
                for handle in handles {
                    found.push(handle.await.ok().flatten());
                }
            }
            Ok(found)
        },
        done,
    );
}

/// A title without what versions add: "VOGUE (feat. X)" and "VOGUE - Remastered" are "VOGUE".
fn base_title(title: &str) -> &str {
    let cut = [" (", " [", " - "].iter().filter_map(|sep| title.find(sep)).min().unwrap_or(title.len());
    title[..cut].trim()
}

/// Words that make a different recording of the same song.
fn version_words(title: &str) -> Vec<&'static str> {
    let lower = title.to_lowercase();
    ["remix", "live", "en vivo", "acoustic", "acústic", "instrumental", "sped up", "slowed", "karaoke", "cover"]
        .into_iter()
        .filter(|w| lower.contains(w))
        .collect()
}

/// How surely `candidate` is `song` (60 and up: it is).
fn song_score(song: &crate::spotify::Song, candidate: &YtTrack) -> i32 {
    let mut score = 0;
    let names: Vec<&str> = candidate.artist.split([',', '&']).map(str::trim).filter(|n| !n.is_empty()).collect();
    if song.artists.iter().any(|a| names.iter().any(|n| same_name(n, a))) {
        score += 40;
    } else {
        score -= 40;
    }
    if simplify(&song.title) == simplify(&candidate.title) {
        score += 40;
    } else if simplify(base_title(&song.title)) == simplify(base_title(&candidate.title)) {
        score += 25;
    } else {
        score -= 50;
    }
    if song.duration > 0.0 && candidate.duration > 0.0 {
        let diff = (song.duration - candidate.duration).abs();
        score += if diff <= 3.0 { 20 } else if diff <= 10.0 { 5 } else if diff > 20.0 { -30 } else { 0 };
    }
    if version_words(&song.title) != version_words(&candidate.title) {
        score -= 25;
    }
    score
}

#[cfg(test)]
mod match_tests {
    use super::*;

    fn yt(title: &str, artist: &str, duration: f64) -> YtTrack {
        YtTrack { id: "x".into(), title: title.into(), artist: artist.into(), album: String::new(), duration, thumbnail: None, artist_id: None }
    }

    #[test]
    fn the_same_recording_wins_and_others_lose() {
        let song = crate::spotify::Song { title: "VOGUE (feat. Tame Impala & FKA Twigs)".into(), artists: vec!["Don Toliver".into(), "Tame Impala".into()], duration: 187.9 };
        assert!(song_score(&song, &yt("VOGUE (feat. Tame Impala & FKA twigs)", "Don Toliver, Tame Impala, FKA twigs", 188.0)) >= 60);
        assert!(song_score(&song, &yt("VOGUE", "Don Toliver", 190.0)) >= 60, "the base title is enough");
        assert!(song_score(&song, &yt("VOGUE (Remix)", "Don Toliver", 230.0)) < 60, "a remix is another recording");
        assert!(song_score(&song, &yt("Vogue", "Madonna", 316.0)) < 60, "another artist's song");
        assert!(song_score(&song, &yt("Lose My Mind", "Don Toliver", 187.0)) < 60, "another song of the artist");
        assert_eq!(base_title("Blinding Lights - Remastered 2020"), "Blinding Lights");
    }
}

/// The YouTube Music album that is this library album (same title, and the artist among its
/// artists), if there is one. Unlike `search_album`, a near miss is "no".
pub fn find_album(artist: String, album: String, done: impl FnOnce(Result<Option<String>, String>) + Send + 'static) {
    run(
        async move {
            let yt = youtube::get()?;
            let found = yt.client.query().music_search_albums(&format!("{artist} {album}")).await.map_err(|e| e.to_string())?;
            let artist_ok = |names: &[String]| artist.trim().is_empty() || names.iter().any(|n| same_name(n, &artist));
            Ok(found
                .items
                .items
                .into_iter()
                .take(10)
                .find(|a| same_name(&a.name, &album) && artist_ok(&a.artists.iter().map(|x| x.name.clone()).collect::<Vec<_>>()))
                .map(|a| a.id))
        },
        done,
    );
}

/// The YouTube Music artist with exactly this name (not just the first result), if any.
pub fn find_artist_exact(name: String, done: impl FnOnce(Result<Option<String>, String>) + Send + 'static) {
    run(
        async move {
            let yt = youtube::get()?;
            let found = yt.client.query().music_search_artists(&name).await.map_err(|e| e.to_string())?;
            Ok(found.items.items.into_iter().take(5).find(|a| same_name(&a.name, &name)).map(|a| a.id))
        },
        done,
    );
}

/// The album a spoken request names ("Sacred Hearts Club Foster The People"), if YouTube Music
/// has one.
pub fn search_album(query: String, done: impl FnOnce(Result<Option<Card>, String>) + Send + 'static) {
    run(
        async move {
            let yt = youtube::get()?;
            let found = yt.client.query().music_search_albums(&query).await.map_err(|e| e.to_string())?;
            Ok(found.items.items.into_iter().next().map(album_card))
        },
        done,
    );
}

// ---- Explore: moods, genres, new releases, charts ------------------------------------------------

/// How long Explore (charts, new releases) and mood pages are trusted.
const EXPLORE_TTL: Duration = Duration::from_secs(12 * 3600);

/// A mood ("Relajarse", "Fiesta") or genre ("Rock", "Reggaetón") of YouTube Music.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Mood {
    pub id: String,
    pub name: String,
    /// 0xAARRGGBB, the colour YouTube Music gives its button.
    pub color: u32,
}

/// What the home page shows from YouTube Music beyond the user's own taste.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Explore {
    pub moods: Vec<Mood>,
    pub genres: Vec<Mood>,
    pub new_albums: Vec<Card>,
    pub top: Vec<YtTrack>,
    pub trending: Vec<YtTrack>,
    pub artists: Vec<Card>,
    #[serde(default)]
    pub fetched: u64,
}

fn cache_named(name: &str) -> PathBuf {
    let safe: String = name.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
    crate::paths::cache().join("online").join(format!("{safe}.json"))
}

fn save_named<T: Serialize>(name: &str, value: &T) {
    let file = cache_named(name);
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(json) = serde_json::to_vec(value) {
        let _ = std::fs::write(file, json);
    }
}

/// The last Explore fetched, even if old (the page shows it while a fresh one loads), and
/// whether it is still fresh.
pub fn cached_explore() -> Option<(Explore, bool)> {
    let explore: Explore = serde_json::from_slice(&std::fs::read(cache_named("explore-es")).ok()?).ok()?;
    let fresh = now().saturating_sub(explore.fetched) < EXPLORE_TTL.as_secs();
    Some((explore, fresh))
}

pub fn explore(done: impl FnOnce(Result<Explore, String>) + Send + 'static) {
    run(
        async move {
            let yt = youtube::get()?;
            // Mood and genre names in Spanish (Latin America).
            let query = yt.client.query().lang(rustypipe::param::Language::Es419);
            let (genres, albums, charts) = tokio::join!(query.music_genres(), query.music_new_albums(), query.music_charts(None));
            let genres = genres.map_err(|e| e.to_string())?;
            let mood = |g: &rustypipe::model::MusicGenreItem| Mood { id: g.id.clone(), name: g.name.clone(), color: g.color };
            let mut explore = Explore {
                moods: genres.iter().filter(|g| g.is_mood).map(mood).collect(),
                genres: genres.iter().filter(|g| !g.is_mood).map(mood).collect(),
                new_albums: albums.map(|a| a.into_iter().take(16).map(album_card).collect()).unwrap_or_default(),
                fetched: now(),
                ..Default::default()
            };
            if let Ok(charts) = charts {
                explore.top = charts.top_tracks.into_iter().take(24).map(track).collect();
                explore.trending = charts.trending_tracks.into_iter().take(24).map(track).collect();
                explore.artists = charts.artists.into_iter().take(16).map(artist_card).collect();
            }
            save_named("explore-es", &explore);
            Ok(explore)
        },
        done,
    );
}

/// A mood's or genre's page: its sections of playlists.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MoodPage {
    pub name: String,
    pub sections: Vec<(String, Vec<Card>)>,
    #[serde(default)]
    pub fetched: u64,
}

pub fn mood(id: String, done: impl FnOnce(Result<MoodPage, String>) + Send + 'static) {
    let name = format!("mood-es-{id}");
    if let Some(page) = std::fs::read(cache_named(&name)).ok().and_then(|b| serde_json::from_slice::<MoodPage>(&b).ok()) {
        if now().saturating_sub(page.fetched) < EXPLORE_TTL.as_secs() {
            return done(Ok(page));
        }
    }
    run(
        async move {
            let yt = youtube::get()?;
            let genre = yt.client.query().lang(rustypipe::param::Language::Es419).music_genre(&id).await.map_err(|e| e.to_string())?;
            let page = MoodPage {
                name: genre.name,
                sections: genre
                    .sections
                    .into_iter()
                    .filter(|s| !s.playlists.is_empty())
                    .map(|s| (s.name, s.playlists.into_iter().map(playlist_card).collect()))
                    .collect(),
                fetched: now(),
            };
            save_named(&name, &page);
            Ok(page)
        },
        done,
    );
}
