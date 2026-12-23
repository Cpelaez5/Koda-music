//! The user's YouTube Music account, optional: Koda works the same without one.
//!
//! Signing in happens on Google's own page (a WebView on Android, a separate WebView2 window on
//! Windows: see `login`). Koda never sees the password; it keeps only the session cookies, which
//! RustyPipe stores in its cache sealed by the OS (`youtube::VaultStorage`). Requests are signed
//! with them only for the user's library: searching and playback stay anonymous.
//!
//! The library is read, not written: the account's playlists and liked songs become Koda
//! playlists that follow the account ("linked" lists, `playlists::Origin`).

use std::collections::HashMap;

use crate::online;
use crate::youtube::{self, YtTrack};

use rustypipe::client::ClientType;

/// Big lists are read up to this many songs (YouTube pages them 100 at a time).
const MAX_TRACKS: usize = 5_000;
const MAX_LISTS: usize = 200;

/// The account's "Liked music" list.
pub const LIKED_ID: &str = "LM";
/// `fetch_library`'s error when Google ended the session.
pub const SIGNED_OUT: &str = "Google cerró la sesión de este equipo. Vuelve a conectar tu cuenta; tus listas siguen en Koda";
/// Lists that are not music collections ("Episodes for later").
const SKIPPED_IDS: &[&str] = &[LIKED_ID, "SE"];

#[derive(Clone, Debug, Default)]
pub struct RemoteList {
    pub id: String,
    pub name: String,
    pub thumbnail: Option<String>,
    pub tracks: Vec<YtTrack>,
    /// Read as a YouTube Music list. `false`: only the plain YouTube view could read it, which
    /// is how lists of videos (talks, courses…) show up, so it starts out not brought in.
    pub music: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Library {
    /// `None` when they couldn't be read (the linked list then stays as it was).
    pub liked: Option<Vec<YtTrack>>,
    pub lists: Vec<RemoteList>,
    /// `false`: the account's lists couldn't be read (`lists` is empty, not the account).
    pub lists_read: bool,
    /// What couldn't be read, for the account card: one part failing doesn't stop the rest.
    pub problems: Vec<String>,
}

/// Whether an account session is stored (it may still have expired: `fetch_library` tells).
pub fn connected() -> bool {
    youtube::get().is_ok_and(|yt| yt.client.query().auth_enabled(ClientType::DesktopMusic))
}

/// Checks the session cookies from the sign-in page with YouTube and keeps them.
pub fn connect(cookie: String, done: impl FnOnce(Result<(), String>) + Send + 'static) {
    online::run(
        async move {
            let yt = youtube::get()?;
            yt.client.user_auth_set_cookie(cookie).await.map_err(|e| friendly(&e.to_string()))
        },
        done,
    );
}

/// Forgets the session (on this device).
pub fn disconnect(done: impl FnOnce(Result<(), String>) + Send + 'static) {
    online::run(
        async move {
            let yt = youtube::get()?;
            match yt.client.user_auth_remove_cookie().await {
                Ok(()) => Ok(()),
                // Nothing stored is what we wanted anyway.
                Err(rustypipe::error::Error::Auth(rustypipe::error::AuthError::NoLogin)) => Ok(()),
                Err(e) => Err(e.to_string()),
            }
        },
        done,
    );
}

/// Of songs the account stopped listing, whether each is gone from YouTube (`true`) or still there,
/// so the user removed it (`false`). Ids that couldn't be checked are left out.
pub fn check_gone(ids: Vec<String>, done: impl FnOnce(Result<HashMap<String, bool>, String>) + Send + 'static) {
    online::run(
        async move {
            let yt = youtube::get()?;
            let mut found = HashMap::new();
            // A few at a time: many at once look like a robot to YouTube.
            for chunk in ids.chunks(4) {
                let checks: Vec<_> = chunk
                    .iter()
                    .cloned()
                    .map(|id| {
                        let query = yt.client.query();
                        tokio::spawn(async move {
                            let gone = is_gone(&query.player(&id).await.map(|_| ()));
                            (id, gone)
                        })
                    })
                    .collect();
                for check in checks {
                    if let Ok((id, Some(gone))) = check.await {
                        found.insert(id, gone);
                    }
                }
            }
            Ok(found)
        },
        done,
    );
}

fn is_gone(played: &Result<(), rustypipe::error::Error>) -> Option<bool> {
    use rustypipe::error::{Error, ExtractionError, UnavailabilityReason as Why};
    match played {
        Ok(()) => Some(false),
        Err(Error::Extraction(ExtractionError::Unavailable { reason, .. })) => match reason {
            Why::Deleted | Why::Geoblocked | Why::Private | Why::Unplayable => Some(true),
            Why::AgeRestricted | Why::Paid | Why::Premium | Why::MembersOnly => Some(false),
            // About this connection, not about the song.
            _ => None,
        },
        Err(Error::Extraction(ExtractionError::NotFound { .. })) => Some(true),
        // It answered with a player RustyPipe can't read further: the song is there.
        Err(Error::Extraction(ExtractionError::Deobfuscation(_))) => Some(false),
        Err(_) => None,
    }
}

/// Reads the account's liked songs and its playlists, with their songs.
pub fn fetch_library(done: impl FnOnce(Result<Library, String>) + Send + 'static) {
    online::run(
        async move {
            let yt = youtube::get()?;
            let query = yt.client.query().authenticated();
            let mut problems = Vec::new();

            let liked = match query.music_liked_tracks().await {
                Ok(mut liked) => {
                    // A later page failing still leaves the songs read so far.
                    if let Err(e) = liked.tracks.extend_limit(&query, MAX_TRACKS).await {
                        problems.push(format!("«Me gusta» (incompleto): {e}"));
                    }
                    Some(liked.tracks.items.into_iter().map(online::track).collect())
                }
                Err(e) => {
                    problems.push(format!("«Me gusta»: {e}"));
                    None
                }
            };

            let saved = match query.music_saved_playlists().await {
                Ok(mut saved) => {
                    // With a short collection YouTube still offers a "next page" that comes back
                    // empty (RustyPipe: missing field `items`): only a long one can be cut short.
                    let first_page = saved.items.len();
                    if let Err(e) = saved.extend_limit(&query, MAX_LISTS).await {
                        if first_page >= 20 {
                            problems.push(format!("Tus listas (incompleto): {e}"));
                        }
                    }
                    Some(saved.items)
                }
                Err(e) => {
                    problems.push(format!("Tus listas: {e}"));
                    None
                }
            };
            // Google can end a session on its own. YouTube Music then answers as to a stranger
            // (an odd page, no lists) instead of saying so: ask it plainly.
            if liked.is_none() || saved.as_ref().is_none_or(|s| s.is_empty()) {
                if let Err(rustypipe::error::Error::Auth(_)) = yt.client.user_auth_check_cookie().await {
                    return Err(SIGNED_OUT.into());
                }
            }
            if liked.is_none() && saved.is_none() {
                return Err(friendly(&problems.join(" · ")));
            }

            let lists_read = saved.is_some();
            let mut lists = Vec::new();
            let mut failed = 0;
            for item in saved.unwrap_or_default().into_iter().filter(|p| !SKIPPED_IDS.contains(&p.id.as_str())) {
                // One list that fails (removed meanwhile, region-locked, or RustyPipe giving up on
                // a page it can't parse) doesn't stop the rest: each is read in its own task.
                let (q, anon, id) = (query.clone(), yt.client.query(), item.id.clone());
                let read = match tokio::spawn(async move { read_list(&anon, &q, &id).await }).await {
                    Ok(read) => read,
                    Err(join) => Err(match join.try_into_panic() {
                        Ok(payload) => {
                            let why = payload
                                .downcast_ref::<&str>()
                                .map(|s| s.to_string())
                                .or_else(|| payload.downcast_ref::<String>().cloned())
                                .unwrap_or_default();
                            if why.contains("visitor data") {
                                "YouTube no dejó leerla".to_string()
                            } else {
                                format!("no se pudo leer ({why})")
                            }
                        }
                        Err(_) => "lectura cancelada".into(),
                    }),
                };
                match read {
                    Ok((name, thumbnail, tracks, music)) => lists.push(RemoteList {
                        thumbnail: thumbnail.or_else(|| online::best(&item.thumbnail)),
                        name,
                        id: item.id,
                        tracks,
                        music,
                    }),
                    Err(e) => {
                        failed += 1;
                        if failed == 1 {
                            problems.push(format!("«{}»: {e}", item.name));
                        }
                    }
                }
            }
            if failed > 1 {
                problems.push(format!("y {} listas más", failed - 1));
            }
            Ok(Library { liked, lists, lists_read, problems })
        },
        done,
    );
}

/// One playlist's name, cover, songs, and whether it is music.
///
/// Read in this order:
/// 1. As anyone sees it (`anon`): public and unlisted lists, with YouTube Music's albums and
///    artists. This is how "import by link" reads them. Signed in, YouTube Music shows the
///    owner's lists with an editable header that RustyPipe 0.11 can't read ("playlist without
///    header or album items"), so the session is not used for them.
/// 2. Signed in: private lists, when YouTube Music shows them a way RustyPipe reads.
/// 3. The plain YouTube view, signed in: private lists of any kind, the uploader as the artist.
async fn read_list(
    anon: &rustypipe::client::RustyPipeQuery,
    query: &rustypipe::client::RustyPipeQuery,
    id: &str,
) -> Result<(String, Option<String>, Vec<YtTrack>, bool), String> {
    let mut first_error = None;
    for q in [anon, query] {
        match q.music_playlist(id).await {
            Ok(mut list) => {
                let _ = list.tracks.extend_limit(q, MAX_TRACKS).await;
                let tracks: Vec<YtTrack> = list.tracks.items.into_iter().map(online::track).collect();
                let music = looks_like_music(&tracks, true);
                return Ok((list.name, online::best(&list.thumbnail), tracks, music));
            }
            Err(e) => {
                first_error.get_or_insert(e.to_string());
            }
        }
    }
    let mut list = query.playlist(id).await.map_err(|e| format!("{} / {e}", first_error.unwrap_or_default()))?;
    let _ = list.videos.extend_limit(query, MAX_TRACKS).await;
    let tracks: Vec<YtTrack> = list.videos.items.into_iter().map(video_track).collect();
    let music = looks_like_music(&tracks, false);
    Ok((list.name, online::best(&list.thumbnail), tracks, music))
}

/// Whether a list read through the plain YouTube view is music (a user's own list of songs and
/// music videos) rather than videos (a course, talks). The user can always switch it; this only
/// picks the starting point.
///
/// A song: from an artist's channel ("Artist - Topic"), or with music words in its title or
/// channel ("Official Audio", "ft.", "soundtrack", "lofi", "Music to Study"…), or a short
/// "Artist - Song". A lesson or a talk has none of that.
///
/// `from_music`: read through YouTube Music, where every video carries its uploader's channel
/// as the artist, so a channel id says nothing; a song there has an album instead.
fn looks_like_music(tracks: &[YtTrack], from_music: bool) -> bool {
    if tracks.is_empty() {
        return false;
    }
    let songlike = tracks
        .iter()
        .filter(|t| if from_music { !t.album.is_empty() || is_songlike(&YtTrack { artist_id: None, ..(*t).clone() }) } else { is_songlike(t) })
        .count();
    songlike * 2 >= tracks.len()
}

fn is_songlike(track: &YtTrack) -> bool {
    // Words that say "music" in a title or a channel name. Long study mixes and soundtracks are
    // music too, so these count whatever the length.
    const WORDS: &[&str] = &[
        "music", "música", "musica", "song", "songs", "canción", "cancion", "canciones", "soundtrack", "ost",
        "remix", "lofi", "beats", "mix", "playlist", "vevo", "topic", "lyrics", "lyric", "letra", "visualizer",
        "videoclip", "ft", "feat", "acoustic", "acústico", "live", "vivo", "cover", "instrumental", "piano", "symphony",
        "orchestra", "orquesta",
    ];
    const PHRASES: &[&str] = &["official audio", "official video", "audio oficial", "video oficial", "en vivo"];
    if track.artist_id.is_some() {
        return true;
    }
    let text = format!("{} {}", track.title, track.artist).to_lowercase();
    let words: Vec<&str> = text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    if words.iter().any(|w| WORDS.contains(w)) || PHRASES.iter().any(|p| text.contains(p)) {
        return true;
    }
    // "Artist - Song", a few minutes long: a song with plain titles. A lesson runs longer.
    track.duration > 0.0 && track.duration <= 8.0 * 60.0 && track.title.contains(" - ")
}

/// A song from the plain YouTube view of a list: the uploader stands in for the artist
/// ("Artist - Topic" channels are the artist's own).
fn video_track(video: rustypipe::model::VideoItem) -> YtTrack {
    let channel = video.channel;
    let artist = channel.as_ref().map(|c| c.name.trim_end_matches(" - Topic").to_string()).unwrap_or_default();
    YtTrack {
        thumbnail: online::best(&video.thumbnail),
        artist_id: channel.filter(|c| c.name.ends_with(" - Topic")).map(|c| c.id),
        album: String::new(),
        duration: video.duration.unwrap_or(0) as f64,
        title: video.name,
        artist,
        id: video.id,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn lists_of_videos_are_not_taken_for_music() {
        let track = |artist_id: Option<&str>| crate::youtube::YtTrack {
            id: "x".into(),
            title: "t".into(),
            artist: "a".into(),
            album: String::new(),
            duration: 1.0,
            thumbnail: None,
            artist_id: artist_id.map(str::to_string),
        };
        assert!(super::looks_like_music(&[track(Some("UC1")), track(Some("UC2")), track(None)], false));
        assert!(!super::looks_like_music(&[track(None), track(None), track(Some("UC1"))], false), "a course with one song");
        assert!(!super::looks_like_music(&[], false));

        let video = |title: &str, channel: &str, minutes: f64| crate::youtube::YtTrack {
            id: "x".into(),
            title: title.into(),
            artist: channel.into(),
            album: String::new(),
            duration: minutes * 60.0,
            thumbnail: None,
            artist_id: None,
        };
        let music = [
            video("Bad Bunny - DtMF (Official Video)", "Bad Bunny", 4.0),
            video("Shakira - Hips Don't Lie", "shakiraVEVO", 3.7),
            video("Donkey Kong Music to Study and Relax", "Sink's VGM", 70.8),
            video("Tití Me Preguntó (Letra)", "Lyrics Latinas", 4.1),
        ];
        assert!(super::looks_like_music(&music, false), "music videos from artists' channels");
        let course = [
            video("Curso de Rust desde cero - Parte 1", "MoureDev", 95.0),
            video("Qué es un puntero", "Programación ATS", 14.0),
            video("Git en 10 minutos", "Fazt", 10.0),
            video("Aprende Docker", "Pelado Nerd", 60.0),
        ];
        assert!(!super::looks_like_music(&course, false), "a course is videos");
        // The user's own "musica" list: long study mixes, epic music, soundtracks.
        let mixes = [
            video("Beethoven Like You've Never Heard Before", "Epic Music World", 10.7),
            video("Not Donkey Kong Country Cool & Calming Music + Rainstorm", "thebes", 87.2),
            video("Amaarae - 100DRUM (Official Audio)", "Amaarae", 3.8),
            video("Invisible by Duran Duran Ft. Big Boss", "Aussie", 3.4),
        ];
        assert!(super::looks_like_music(&mixes, false), "study mixes are music");

        // Through YouTube Music every video has its channel as the artist: that alone isn't music.
        let with_channel = |mut t: crate::youtube::YtTrack| {
            t.artist_id = Some("UCchannel".into());
            t
        };
        let course_ytm: Vec<_> = course.iter().cloned().map(with_channel).collect();
        assert!(!super::looks_like_music(&course_ytm, true), "a course read through YouTube Music");
        let mut album_song = with_channel(video("DtMF", "Bad Bunny", 4.0));
        album_song.album = "DeBÍ TiRAR MáS FOToS".into();
        assert!(super::looks_like_music(&[album_song.clone(), album_song], true), "songs have albums");
    }

    /// `KODA_IDS=a,b,c cargo test --lib gone_from -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn gone_from_youtube() {
        let ids = std::env::var("KODA_IDS").unwrap().split(',').map(str::to_string).collect::<Vec<_>>();
        let total = ids.len();
        let (tx, rx) = std::sync::mpsc::channel();
        super::check_gone(ids, move |r| tx.send(r).unwrap());
        let found = rx.recv().unwrap().unwrap();
        println!("{total} asked: {} gone, {} there, {} unknown", found.values().filter(|g| **g).count(), found.values().filter(|g| !**g).count(), total - found.len());
        println!("{found:?}");
    }
}

/// What the user reads when YouTube refuses: an expired session needs a new sign-in.
fn friendly(error: &str) -> String {
    let lower = error.to_lowercase();
    if lower.contains("not logged in") || lower.contains("login") || lower.contains("401") || lower.contains("403") {
        "La sesión de YouTube Music caducó: vuelve a conectar tu cuenta".into()
    } else {
        format!("YouTube Music: {error}")
    }
}
