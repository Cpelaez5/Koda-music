#[cfg(target_os = "android")]
mod android;
mod art;
mod audio_out;
#[cfg_attr(not(feature = "desktop"), allow(dead_code))]
mod backup;
mod brand;
mod community;
mod connect;
mod copy;
mod dsp;
mod engine;
mod follow;
mod friends;
mod host;
mod jam;
mod people;
mod post;
mod index;
mod intent;
#[cfg(feature = "desktop")]
mod island;
mod library;
mod links;
mod lyrics;
mod mail;
#[cfg(feature = "voice")]
mod voice;
#[cfg(feature = "desktop")]
mod mini;
mod online;
mod spotify;
// Only Android saves through it (Windows has ffmpeg); built everywhere so it is tested.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
mod opus_remux;
mod palette;
mod paths;
mod platform;
mod recap;
mod recognize;
mod relay;
mod room;
mod station;
mod recap_ui;
mod playlists;
mod scenes;
mod share;
mod shared;
mod spectrum;
mod skip;
mod smart;
mod sleep;
mod stats;
mod surprise;
#[cfg(feature = "desktop")]
mod system_media;
#[cfg(all(windows, feature = "desktop"))]
mod taskbar;
#[cfg(feature = "desktop")]
mod usb_bridge;
#[cfg(all(windows, feature = "desktop"))]
pub mod google_login;
mod update;
mod visual;
mod vlc;
mod vault;
mod youtube;
mod ytm;

use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use intent::{phonetic, sound_alike};

use serde::{Deserialize, Serialize};
#[cfg(feature = "desktop")]
use slint::CloseRequestResponse;
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, Timer, TimerMode, VecModel};

use art::ArtSource;
use engine::{Command, EngineHandle, Event, Source, TrackId};
use index::{normalize, Song};
use playlists::{Item, Playlist};
use vlc::{Effects, EqPreset, COMPRESSOR_VARS, SPATIALIZER_VARS, WIDEN_VARS};
use online::Target;
use youtube::YtTrack;

slint::include_modules!();

// ---------------------------------------------------------------------------------------------
// Settings
// ---------------------------------------------------------------------------------------------

/// How long «Ir al álbum» / «Ir al artista» wait for YouTube Music before staying on the library
/// page (it then offers the button instead, so the page does not change under the user).
const ONLINE_SWAP: Duration = Duration::from_millis(2500);

/// Where a headphone profile is in the list the user sees.
fn autoeq_row(profile: usize) -> i32 {
    dsp::autoeq::display_order().iter().position(|&i| i == profile).unwrap_or(0) as i32
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    effects: Effects,
    volume: f32,
    rate: f32,
    last_dir: Option<PathBuf>,
    library_roots: Vec<PathBuf>,
    prefer_opus: bool,
    shuffle: bool,
    /// 0 off, 1 all, 2 one (VLC's three repeat states).
    repeat: i32,
    crossfade: f32,
    background: bool,
    island: bool,
    island_position: i32,
    island_hide_idle: bool,
    /// The island can be dragged around (otherwise it stays at `island_position`).
    island_movable: bool,
    /// Where it was dragged to: window top-left in physical pixels.
    island_custom: Option<(i32, i32)>,
    /// Spectrum bars in Big Picture.
    spectrum: bool,
    /// Out-of-focus spectrum in Big Picture.
    spectrum_soft: bool,
    /// The Big Picture cover turns like a disc.
    spin_big: bool,
    /// "Órbita" animated wallpaper in Big Picture.
    orbit: bool,
    /// Big Picture hides progress, transport and up-next when the mouse rests.
    big_hide_controls: bool,
    /// ...and the cover and the title too: only the visualizer (and the lyrics) stay.
    big_hide_all: bool,
    /// Opening Koda: 0 offers «Sorpréndeme», 1 plays it right away, 2 neither.
    start_music: i32,
    /// Jump over the parts of a video that are not music (SponsorBlock).
    skip_talk: bool,
    /// Each output (speakers, headphones) keeps its own effects.
    sound_per_output: bool,
    output_sounds: HashMap<String, EffectProfile>,
    /// The output `effects` belongs to.
    last_output: String,
    /// Big Picture without the cover.
    big_hide_cover: bool,
    /// Keep a listening history (statistics and recommendations).
    stats: bool,
    /// The queue folded to a rail of covers.
    queue_compact: bool,
    /// Big Picture in a window (the simplified view) instead of full screen.
    big_windowed: bool,
    /// Big Picture shows the lyrics in place of what comes next.
    big_lyrics: bool,
    /// Big Picture: 0 classic, 1 centred.
    big_layout: i32,
    /// Big Picture with lyrics: 0 beside, 1 karaoke.
    big_lyrics_layout: i32,
    /// The voice assistant ("Oye Koda").
    voice: bool,
    /// The music goes down while it listens.
    voice_duck: bool,
    /// Ctrl+Alt+K listens without the wake phrase.
    voice_hotkey: bool,
    /// The microphone (empty: Windows' default).
    voice_mic: String,
    /// «¿Qué está sonando?» listens to the microphone (else to what the PC plays).
    recognize_mic: bool,
    /// Big Picture was on the last time: files opened from Explorer show in it again.
    last_big_picture: bool,
    /// Lyrics timing nudges, per song key (seconds; positive = the lyrics come earlier).
    lyrics_offsets: HashMap<String, f32>,
    /// Visualizer scene in Big Picture: 0 none, 1 automatic, 2 + scene (see `visual`).
    visualizer: i32,
    visualizer_soft: bool,
    /// Spectrum behind the open island.
    island_spectrum: bool,
    /// Where the mini player was left: window top-left in physical pixels.
    mini_position: Option<(i32, i32)>,
    /// Mini player side in logical pixels.
    mini_side: f32,
    sort_key: i32,
    sort_desc: bool,
    spin_covers: bool,
    spin_hole: bool,
    adaptive_accent: bool,
    performance_mode: bool,
    /// Follow the Windows accent colour instead of `accent_color`.
    windows_accent: bool,
    /// The step of the guided start, or `start_ui::DONE`.
    guide: i32,
    /// The app's accent as "#rrggbb".
    accent_color: String,
    auto_save_youtube: bool,
    /// 0 MP3, 1 M4A, 2 Opus.
    save_format: i32,
    /// Indices into `LIMITS`.
    cache_limit: i32,
    save_limit: i32,
    update_auto: bool,
    update_skipped: String,
    update_last_check: u64,
    /// The system's notices: all of them, by kind, with sound, without saying what on the lock
    /// screen, and none between two hours.
    notices: bool,
    notices_updates: bool,
    notices_albums: bool,
    notices_friends: bool,
    notices_rooms: bool,
    notices_sound: bool,
    notices_hide: bool,
    notices_quiet: bool,
    notices_from: i32,
    notices_to: i32,
    /// YouTube Music account: when its lists were last brought in (unix seconds), and the linked
    /// lists the user deleted from Koda (so a sync doesn't bring them back).
    ytm_last_sync: u64,
    ytm_hidden: Vec<String>,
    /// The account's lists as last read, for choosing which come into Koda.
    ytm_lists: Vec<YtmListInfo>,
    /// Koda Connect LAN remote control server (off by default).
    connect_enabled: bool,
    /// How the others see this person when they listen together (empty: the device).
    jam_name: String,
    /// The reactions of a room are not shown (nor sent from here).
    hide_reactions: bool,
    /// Developer option: also reach phones plugged in by USB (`adb reverse`, see `usb_bridge`).
    connect_usb: bool,
    /// Selected hardware audio output device name (empty = OS default).
    output_device: String,
    /// Audiophile Bit-Perfect bypass & native sample-rate mode.
    bit_perfect: bool,
    /// The user's own equalizer curve, kept while trying presets ("Personalizado" brings it back).
    eq_custom: Option<EqCurve>,
    /// Effect settings saved under a name ("Guardar como").
    effect_profiles: Vec<EffectProfile>,
    /// "Ir al álbum" / "Ir al artista" open the YouTube Music page when there is a connection
    /// (the library page otherwise, or when this is off).
    open_online: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct EqCurve {
    preamp: f32,
    bands: [f32; vlc::EQ_BANDS],
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
struct EffectProfile {
    name: String,
    effects: Effects,
    rate: f32,
}

impl Default for EffectProfile {
    fn default() -> Self {
        Self { name: String::new(), effects: Effects::default(), rate: 1.0 }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            effects: Effects::default(),
            volume: 100.0,
            rate: 1.0,
            last_dir: None,
            library_roots: dirs::audio_dir().into_iter().collect(),
            prefer_opus: true,
            open_online: true,
            shuffle: false,
            repeat: 0,
            crossfade: 0.0,
            background: false,
            island: true,
            island_position: 0,
            island_hide_idle: false,
            island_movable: false,
            island_custom: None,
            spectrum: true,
            spectrum_soft: false,
            spin_big: false,
            orbit: false,
            big_hide_controls: false,
            big_hide_all: false,
            start_music: 0,
            skip_talk: true,
            sound_per_output: false,
            output_sounds: HashMap::new(),
            last_output: String::new(),
            big_hide_cover: false,
            stats: true,
            queue_compact: false,
            big_windowed: false,
            big_lyrics: false,
            big_layout: 0,
            big_lyrics_layout: 0,
            voice: false,
            voice_duck: true,
            voice_hotkey: true,
            voice_mic: String::new(),
            recognize_mic: cfg!(target_os = "android"),
            last_big_picture: false,
            lyrics_offsets: HashMap::new(),
            visualizer: 0,
            visualizer_soft: false,
            island_spectrum: true,
            mini_position: None,
            mini_side: 280.0,
            sort_key: 0,
            sort_desc: false,
            spin_covers: false,
            spin_hole: true,
            adaptive_accent: false,
            // A modest PC or phone starts light; Ajustes can change it.
            performance_mode: platform::modest_device(),
            windows_accent: false,
            guide: start_ui::DONE,
            accent_color: "#2dd4bf".into(),
            auto_save_youtube: false,
            save_format: if cfg!(target_os = "android") { 1 } else { 0 },
            cache_limit: 3,
            save_limit: 6,
            update_auto: true,
            update_skipped: String::new(),
            update_last_check: 0,
            notices: true,
            notices_updates: true,
            notices_albums: true,
            notices_friends: true,
            notices_rooms: true,
            notices_sound: true,
            notices_hide: false,
            notices_quiet: false,
            notices_from: 22,
            notices_to: 8,
            ytm_last_sync: 0,
            ytm_hidden: Vec::new(),
            ytm_lists: Vec::new(),
            connect_enabled: false,
            jam_name: String::new(),
            hide_reactions: false,
            connect_usb: false,
            output_device: String::new(),
            bit_perfect: false,
            eq_custom: None,
            effect_profiles: Vec::new(),
        }
    }
}

/// Disk usage shown in Ajustes > Almacenamiento. Walking folders can take a while, so it is
/// measured on a worker thread and cached here.
#[derive(Clone, Copy, Default)]
struct StorageUsage {
    cache: u64,
    saved: u64,
    free: Option<u64>,
}

fn settings_path() -> PathBuf {
    paths::config().join("settings.json")
}

impl Settings {
    fn load() -> Self {
        let kept = std::fs::read(settings_path());
        let had_settings = kept.is_ok();
        let mut settings: Self = kept.ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        settings.guide = start_ui::first_step(had_settings, settings.guide);
        // "Fondo animado Órbita" is now the Órbita scene of the visualizer setting.
        if settings.orbit {
            if settings.visualizer == visual::NONE as i32 {
                settings.visualizer = visual::ORBIT as i32;
            }
            settings.orbit = false;
        }
        settings
    }

    fn save(&self) {
        let path = settings_path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(json) = serde_json::to_vec_pretty(self) {
            let _ = std::fs::write(path, json);
        }
    }
}

const SAVE_FORMATS: [&str; 3] = ["MP3 (compatible con todo)", "M4A (AAC)", "Opus (original, sin recomprimir)"];

/// Storage limits offered in settings, in bytes (0 = no limit).
const LIMITS: [(&str, u64); 7] = [
    ("500 MB", 500 << 20),
    ("1 GB", 1 << 30),
    ("2 GB", 2 << 30),
    ("3 GB", 3 << 30),
    ("5 GB", 5 << 30),
    ("10 GB", 10 << 30),
    ("Sin límite", 0),
];

fn limit_bytes(index: i32) -> u64 {
    LIMITS.get(index.max(0) as usize).map_or(0, |l| l.1)
}

const SORT_OPTIONS: [&str; 6] = ["Título", "Artista", "Álbum", "Duración", "Año", "Archivo"];

// ---------------------------------------------------------------------------------------------
// Model
// ---------------------------------------------------------------------------------------------

/// Anything that can sit in the queue.
#[derive(Clone)]
struct Track {
    source: Source,
    title: String,
    artist: String,
    album: String,
    duration: f64,
    year: Option<u32>,
    file: String,
    art_key: String,
    art: ArtSource,
    /// Library views this track belongs to (local tracks only).
    album_view: Option<String>,
    artist_view: Option<String>,
    /// The artist's YouTube Music channel (online tracks).
    artist_id: Option<String>,
    /// A YouTube track that already exists in the user's music (played from disk).
    downloaded: bool,
}

/// "artist|title" reduced to letters and digits, stripping non-musical decoration like
/// "(feat. …)", "(Official Video)" or "[2017 Remaster]" while strictly preserving musical version
/// qualifiers ("Remix", "Live", "Acoustic", "Instrumental", "Sped Up", "Slowed", "VIP", "Edit",
/// "Demo", "Extended Mix", etc.) across both bracketed `(...)`/`[...]` and hyphenated ` - ...`
/// notations so a Remix or Live recording never collides with the studio original.
pub(crate) fn fingerprint(artist: &str, title: &str) -> String {
    fn alnum_words(text: &str) -> Vec<String> {
        let mut words = Vec::new();
        let mut cur = String::new();
        for ch in text.to_lowercase().chars() {
            let ch = if ch == 'ı' { 'i' } else { ch };
            if ch.is_alphanumeric() {
                cur.push(ch);
            } else if !cur.is_empty() {
                words.push(std::mem::take(&mut cur));
            }
        }
        if !cur.is_empty() {
            words.push(cur);
        }
        words
    }

    const VERSION_KEYWORDS: &[&str] = &[
        "remix",
        "remezcla",
        "rmx",
        "rework",
        "vip",
        "bootleg",
        "mashup",
        "flip",
        "edit",
        "extended",
        "club",
        "dub",
        "live",
        "vivo",
        "directo",
        "direct",
        "unplugged",
        "acoustic",
        "acustico",
        "acústico",
        "acustica",
        "acústica",
        "acoustique",
        "instrumental",
        "instrumentale",
        "karaoke",
        "acapella",
        "cappella",
        "sped",
        "acelerado",
        "acelerada",
        "nightcore",
        "slowed",
        "ralentizado",
        "ralentizada",
        "reverb",
        "chopped",
        "screwed",
        "8d",
        "lofi",
        "boosted",
        "demo",
        "alternate",
        "stripped",
        "piano",
        "orchestral",
        "symphonic",
        "cover",
        "session",
        "mix",
    ];

    const NOISE_WORDS: &[&str] = &[
        "official",
        "oficial",
        "music",
        "video",
        "audio",
        "lyric",
        "lyrics",
        "visualizer",
        "hd",
        "hq",
        "4k",
        "mv",
        "explicit",
        "clean",
        "remaster",
        "remastered",
        "remasterizado",
        "remasterizada",
        "version",
        "versión",
        "versão",
        "edition",
    ];

    // Always slices `lower` directly (never `raw` with an index computed on `lower`),
    // avoiding UTF-8 byte-length mismatches on characters like Turkish `'İ'` or German `'ẞ'`.
    fn strip_feature_tail(raw: &str) -> String {
        let lower = raw.to_lowercase();
        let trimmed = lower.trim_start();
        for prefix in ["feat.", "feat ", "ft.", "ft ", "featuring ", "prod.", "prod "] {
            if trimmed.starts_with(prefix) {
                return String::new();
            }
        }
        let mut cut = lower.len();
        for marker in [" feat.", " feat ", " ft.", " ft ", " featuring ", " prod.", " prod by "] {
            if let Some(idx) = lower.find(marker) {
                cut = cut.min(idx);
            }
        }
        lower[..cut].to_string()
    }

    fn extract_version_tag(clause: &str) -> Option<String> {
        let cleaned = strip_feature_tail(clause);
        let mut words = alnum_words(&cleaned);
        // Handle clauses like `(feat. 6LACK Remix)` where a trailing version keyword sits after `feat.`:
        if words.is_empty() {
            let all_words = alnum_words(clause);
            words = all_words
                .into_iter()
                .filter(|w| VERSION_KEYWORDS.contains(&w.as_str()))
                .collect();
        }
        if words.is_empty() {
            return None;
        }
        // Standard original-recording labels are equivalent to the base track.
        let joined = words.join(" ");
        if matches!(
            joined.as_str(),
            "original mix"
                | "original version"
                | "album version"
                | "single version"
                | "explicit version"
                | "clean version"
                | "official version"
        ) {
            return None;
        }
        let has_version = words.iter().any(|w| VERSION_KEYWORDS.contains(&w.as_str()));
        if !has_version {
            return None;
        }
        let kept: String = words
            .into_iter()
            .filter(|w| !NOISE_WORDS.contains(&w.as_str()))
            .collect::<Vec<_>>()
            .join("");
        (!kept.is_empty()).then_some(kept)
    }

    fn is_pure_noise_or_feature(clause: &str) -> bool {
        let cleaned = strip_feature_tail(clause);
        if cleaned.trim().is_empty() && !clause.trim().is_empty() {
            return true;
        }
        let words = alnum_words(&cleaned);
        !words.is_empty()
            && words.iter().all(|w| {
                NOISE_WORDS.contains(&w.as_str())
                    || (w.len() == 4 && w.chars().all(|c| c.is_ascii_digit()))
            })
    }

    // 1. Separate outside text from `(...)` and `[...]` clauses.
    let mut base_raw = String::new();
    let mut clauses: Vec<String> = Vec::new();
    let mut cur_clause = String::new();
    let mut depth = 0i32;
    for ch in title.chars() {
        match ch {
            '(' | '[' => {
                if depth > 0 {
                    cur_clause.push(' ');
                }
                depth += 1;
            }
            ')' | ']' => {
                if depth > 0 {
                    depth -= 1;
                    if depth == 0 {
                        clauses.push(std::mem::take(&mut cur_clause));
                    } else {
                        cur_clause.push(' ');
                    }
                }
            }
            c => {
                if depth > 0 {
                    cur_clause.push(c);
                } else {
                    base_raw.push(c);
                }
            }
        }
    }
    if !cur_clause.trim().is_empty() {
        clauses.push(cur_clause);
    }

    // 2. Inspect hyphenated suffixes from the right (`Title - Remix`, `Title — 2017 Remastered`),
    // detaching `tail` ONLY when it is a musical version tag, feature credit, or remaster/noise tag
    // so titles like `"Amaarae - Disguise"` or `"Song - Part II"` never lose their actual song name!
    let mut base_part = base_raw.trim();
    loop {
        let mut stripped = false;
        for sep in [" - ", " — ", " – "] {
            if let Some((head, tail)) = base_part.rsplit_once(sep) {
                if !head.trim().is_empty()
                    && (extract_version_tag(tail).is_some() || is_pure_noise_or_feature(tail))
                {
                    clauses.insert(0, tail.to_string());
                    base_part = head.trim();
                    stripped = true;
                    break;
                }
            }
        }
        if !stripped {
            break;
        }
    }

    let base_clean: String = alnum_words(&strip_feature_tail(base_part)).join("");
    let mut versions: Vec<String> = Vec::new();
    for clause in &clauses {
        if let Some(tag) = extract_version_tag(clause) {
            if !versions.contains(&tag) {
                versions.push(tag);
            }
        }
    }

    let first_artist = index::split_artists(artist).into_iter().next().unwrap_or_default();
    let first_artist = first_artist.split(',').next().unwrap_or("");
    let artist_clean = alnum_words(first_artist).join("");
    if versions.is_empty() {
        format!("{artist_clean}|{base_clean}")
    } else {
        format!("{artist_clean}|{base_clean}~{}", versions.join("_"))
    }
}

impl Track {
    /// Any audio file (opened from Explorer): the library's entry when it has one, else its tags.
    fn from_path(path: &Path, known: &HashMap<PathBuf, &Song>) -> Self {
        if let Some(song) = known.get(path) {
            return Track::from_song(song);
        }
        let tags = library::read_tags(path);
        let stem = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        Track {
            source: Source::File(path.to_path_buf()),
            title: tags.title.unwrap_or(stem),
            artist: tags.artist.unwrap_or_default(),
            album: tags.album.unwrap_or_default(),
            duration: tags.duration.map_or(0.0, |d| d.as_secs_f64()),
            year: None,
            file: path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default(),
            art_key: format!("file:{}", path.display()),
            art: ArtSource::Song(path.to_path_buf()),
            album_view: None,
            artist_view: None,
            artist_id: None,
            downloaded: false,
        }
    }

    fn from_song(song: &Song) -> Self {
        Track {
            source: Source::File(song.path.clone()),
            title: song.display_title(),
            artist: song.display_artist().to_string(),
            album: song.album.clone(),
            duration: song.duration,
            year: song.year,
            file: song.path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default(),
            art_key: song.album_key(),
            art: ArtSource::Song(song.path.clone()),
            album_view: (!song.album.is_empty()).then(|| song.album_key()),
            artist_view: song.artists().first().map(|a| normalize(a)),
            artist_id: None,
            downloaded: false,
        }
    }

    fn from_yt(track: &YtTrack, prefer_opus: bool) -> Self {
        Track {
            source: Source::YouTube { id: track.id.clone(), prefer_opus },
            title: track.title.clone(),
            artist: track.artist.clone(),
            album: track.album.clone(),
            duration: track.duration,
            year: None,
            file: String::new(),
            art_key: format!("yt:{}", track.id),
            art: track.thumbnail.clone().map_or(ArtSource::Url(String::new()), ArtSource::Url),
            album_view: None,
            artist_view: None,
            artist_id: track.artist_id.clone(),
            downloaded: false,
        }
    }

    fn from_item(item: &Item, prefer_opus: bool, library: &HashMap<PathBuf, &Song>) -> Self {
        match item {
            Item::Local { path, title, artist, album, duration, art_key } => match library.get(path) {
                Some(song) => Track::from_song(song),
                None => Track {
                    source: Source::File(path.clone()),
                    title: title.clone(),
                    artist: artist.clone(),
                    album: album.clone(),
                    duration: *duration,
                    year: None,
                    file: path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default(),
                    art_key: art_key.clone(),
                    art: ArtSource::Song(path.clone()),
                    album_view: None,
                    artist_view: None,
                    artist_id: None,
                    downloaded: false,
                },
            },
            Item::YouTube { id, title, artist, album, duration, thumbnail } => Track::from_yt(
                &YtTrack {
                    id: id.clone(),
                    title: title.clone(),
                    artist: artist.clone(),
                    album: album.clone(),
                    duration: *duration,
                    thumbnail: thumbnail.clone(),
                    artist_id: None,
                },
                prefer_opus,
            ),
        }
    }

    fn to_item(&self) -> Item {
        match &self.source {
            Source::File(path) => Item::Local {
                path: path.clone(),
                title: self.title.clone(),
                artist: self.artist.clone(),
                album: self.album.clone(),
                duration: self.duration,
                art_key: self.art_key.clone(),
            },
            Source::YouTube { id, .. } => Item::YouTube {
                id: id.clone(),
                title: self.title.clone(),
                artist: self.artist.clone(),
                album: self.album.clone(),
                duration: self.duration,
                thumbnail: match &self.art {
                    ArtSource::Url(url) if !url.is_empty() => Some(url.clone()),
                    _ => None,
                },
            },
        }
    }

    fn same(&self, other: &Track) -> bool {
        match (&self.source, &other.source) {
            (Source::File(a), Source::File(b)) => a == b,
            (Source::YouTube { id: a, .. }, Source::YouTube { id: b, .. }) => a == b,
            _ => false,
        }
    }

    /// "Artist  ·  Album" for the now-playing line (just the artist when there is no album).
    fn byline(&self) -> String {
        if self.album.is_empty() || self.album == self.title {
            self.artist.clone()
        } else {
            format!("{}  ·  {}", self.artist, self.album)
        }
    }

    fn is_local(&self) -> bool {
        matches!(self.source, Source::File(_))
    }

    fn entry(&self, playing: bool, art: Option<Image>, show_album: bool) -> Entry {
        let detail = if !show_album || self.album.is_empty() {
            self.artist.clone()
        } else {
            format!("{}  ·  {}", self.artist, self.album)
        };
        Entry {
            name: self.title.as_str().into(),
            detail: detail.into(),
            duration: if self.duration > 0.0 { library::format_time(self.duration).into() } else { SharedString::new() },
            is_dir: false,
            playing,
            has_cover: art.is_some(),
            cover: art.unwrap_or_default(),
            local: self.is_local(),
            online: !self.is_local() || self.downloaded,
            downloaded: self.downloaded,
            favorite: false,
            stats: SharedString::new(),
            unavailable: false,
            votable: false,
            votes: 0,
            voted: false,
        }
    }
}

fn compare_text(a: &str, b: &str) -> Ordering {
    a.to_lowercase().cmp(&b.to_lowercase())
}

/// VLC-style column sort: title, artist, album, duration, year, file name.
fn sort_tracks(tracks: &mut [Track], key: i32, descending: bool) {
    tracks.sort_by(|a, b| {
        let order = match key {
            1 => compare_text(&a.artist, &b.artist).then_with(|| compare_text(&a.album, &b.album)),
            2 => compare_text(&a.album, &b.album).then_with(|| compare_text(&a.artist, &b.artist)),
            3 => a.duration.partial_cmp(&b.duration).unwrap_or(Ordering::Equal),
            4 => a.year.cmp(&b.year),
            5 => a.file.cmp(&b.file),
            _ => Ordering::Equal,
        }
        .then_with(|| compare_text(&a.title, &b.title));
        if descending { order.reverse() } else { order }
    });
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum View {
    Home,
    Songs,
    Albums,
    Artists,
    Genres,
    Folders,
    YouTube,
    Settings,
    Album(String),
    Artist(String),
    Genre(String),
    Playlist(u64),
    /// "Tus listas": every playlist as a grid, where lists are pinned to the side bar.
    Playlists,
    /// A list that makes itself ("Más escuchadas").
    Smart(smart::Kind),
    Stats,
    /// YouTube Music pages.
    OnlineArtist(String),
    OnlineList(Target),
    /// A YouTube Music mood or genre ("Relajarse", "Rock"): its id and name.
    Mood(String, String),
}

impl View {
    fn page(&self) -> &'static str {
        match self {
            View::Home => "home",
            View::Songs => "songs",
            View::Albums | View::Album(_) => "albums",
            View::Artists | View::Artist(_) => "artists",
            View::Genres | View::Genre(_) => "genres",
            View::Folders => "folders",
            View::YouTube => "youtube",
            View::Settings => "settings",
            View::Stats => "stats",
            View::Playlist(_) => "playlist",
            View::Playlists => "playlists",
            View::Smart(_) => "smart-list",
            View::OnlineArtist(_) => "online-artist",
            View::OnlineList(_) => "online-list",
            View::Mood(..) => "mood",
        }
    }

    fn is_online(&self) -> bool {
        matches!(self, View::YouTube | View::OnlineArtist(_) | View::OnlineList(_) | View::Mood(..))
    }

    /// Pages reached from Inicio (search results, a mood) that go back to it.
    fn has_back(&self) -> bool {
        matches!(self, View::YouTube | View::Mood(..))
    }

    /// What identifies an online page's data while it loads.
    fn online_key(&self) -> Option<String> {
        match self {
            View::OnlineArtist(id) => Some(format!("artist:{id}")),
            View::OnlineList(target) => Some(format!("{target:?}")),
            View::Mood(id, _) => Some(format!("mood:{id}")),
            _ => None,
        }
    }

    fn is_detail(&self) -> bool {
        matches!(self, View::Album(_) | View::Artist(_) | View::Genre(_) | View::Playlist(_) | View::Smart(_) | View::OnlineArtist(_) | View::OnlineList(_))
    }

    fn sortable(&self) -> bool {
        matches!(self, View::Songs | View::Folders | View::Artist(_) | View::Genre(_))
    }
}

enum Row {
    Dir(PathBuf),
    Track(usize),
}

/// What a card on Inicio does.
#[derive(Clone)]
enum HomeTarget {
    Recent(usize),
    Favorite(usize),
    Card(Target),
    /// A song of a YouTube Music list on the page (charts, quick picks): list, position.
    Online(usize, usize),
}

/// A home shelf before it reaches the screen: title, subtitle, cards, style, "Mostrar todo".
type HomeRow = (String, String, Vec<(online::Card, HomeTarget)>, i32, Option<View>);

/// A shelf card id for a followed artist known only from the library (no channel yet).
const LOCAL_ARTIST: &str = "local:";

/// The song sounding now, as the history will record it.
struct Listening {
    id: TrackId,
    key: String,
    track: Track,
    started: u64,
    /// Seconds actually heard (pauses and seeks add nothing).
    heard: f64,
    last: f64,
    duration: f64,
}

struct App {
    ui: slint::Weak<AppWindow>,
    #[cfg(feature = "desktop")]
    island: Island,
    #[cfg(feature = "desktop")]
    tray: Tray,
    engine: EngineHandle,
    settings: Settings,
    save_timer: Timer,
    notice_timer: Timer,
    #[cfg(feature = "desktop")]
    island_timer: Timer,
    /// Repaints a resting island now and then: with the music paused nothing else would, and
    /// whatever another window left on it stayed there.
    #[cfg(feature = "desktop")]
    island_heal: Timer,
    storage: StorageUsage,
    storage_busy: bool,
    /// The accent the window/tray icons were last drawn in.
    #[cfg(feature = "desktop")]
    brand_accent: std::cell::Cell<Option<(u8, u8, u8)>>,
    /// Accent on screen now, and the one it is blending to.
    accent_now: std::cell::Cell<Option<(u8, u8, u8)>>,
    accent_to: std::cell::Cell<Option<(u8, u8, u8)>>,
    accent_timer: Timer,
    #[cfg(feature = "desktop")]
    mini: MiniPlayer,
    #[cfg(feature = "desktop")]
    mini_open: bool,
    big_picture: bool,
    /// Art key whose full-size cover and backdrop Big Picture shows (or is loading).
    large_art_for: Option<String>,
    analyser: Option<spectrum::Spectrum>,
    /// Favourite songs, by key (see `song_key`), for an instant heart on every row.
    favorite_keys: HashSet<String>,
    /// Koda in Windows' media flyout, and the keyboard's media keys.
    #[cfg(feature = "desktop")]
    system_media: Option<system_media::SystemMedia>,
    /// Position last told to the system media controls.
    #[cfg(any(feature = "desktop", target_os = "android"))]
    system_media_position: f64,
    #[cfg(feature = "desktop")]
    last_media_action: Option<(String, std::time::Instant)>,
    /// A capture is being opened on a worker thread.
    analyser_starting: bool,
    spectrum_timer: Timer,
    spectrum_levels: [f32; spectrum::BANDS],
    beat: spectrum::Beat,
    spectrum_model: Rc<VecModel<f32>>,
    // effects as shown in the panel (applied and saved as they change)
    draft: Effects,
    draft_rate: f32,
    presets: Vec<EqPreset>,
    band_labels: Vec<String>,
    // library
    songs: Vec<Song>,
    scanning: bool,
    playlists: Vec<Playlist>,
    /// YouTube id -> file Koda saved, and the library's "artist|title" fingerprints.
    downloads: HashMap<String, PathBuf>,
    fingerprints: HashMap<String, Vec<(PathBuf, f64)>>,
    /// The YouTube id behind a downloaded result shown as a local file (for its menu).
    yt_ids: HashMap<PathBuf, String>,
    // folders
    dir: Option<PathBuf>,
    dir_items: Vec<library::Item>,
    folder_meta: HashMap<PathBuf, Song>,
    // youtube
    yt_results: Vec<YtTrack>,
    /// The same search among plain YouTube videos, and whether the page shows those.
    yt_videos: Vec<YtTrack>,
    yt_on_videos: bool,
    yt_busy: bool,
    /// Songs that failed to start one after another (stops the skipping at 2).
    failures_in_row: u32,
    // lyrics panel
    lyrics_open: bool,
    lyrics_for: Option<String>,
    lyrics: Option<lyrics::Lyrics>,
    lyrics_line: Option<usize>,
    /// Where each view's list was scrolled.
    scroll_memory: HashMap<String, f32>,
    // voice assistant
    #[cfg(feature = "voice")]
    assistant: Option<voice::Assistant>,
    #[cfg(feature = "voice")]
    voice_hotkey: Option<platform::Hotkey>,
    voice_ducked: bool,
    voice_unmute_to: Option<f32>,
    voice_seq: u64,
    /// When the last voice request was answered (its follow-up notices go to the capsule).
    voice_last: Option<Instant>,
    /// The music's level while the assistant listens (1 = as set), and its fade.
    duck_level: f32,
    duck_fade: Option<(f32, f32, Instant, Duration)>,
    duck_timer: Timer,
    /// Sleep timer (src/sleep.rs).
    sleep: Option<sleep::Sleep>,
    sleep_timer: Timer,
    /// Parts without music of the videos played (src/skip.rs), by YouTube id.
    skip_parts: HashMap<String, Vec<skip::Part>>,
    /// The user went back into a part: it plays this time.
    skip_allowed: Option<f64>,
    /// The stretch of the song that repeats: its start, and its end once marked.
    stretch: Option<(f64, Option<f64>)>,
    /// What each row of the Ctrl+K palette does.
    palette: Vec<palette::Do>,
    recognizer: recognize::Recognizer,
    /// Files from Explorer gathering into one list (see `open_paths`).
    pending_open: Vec<PathBuf>,
    pending_enqueue: bool,
    open_timer: Timer,
    // Visualizer scenes (GPU, see scenes.rs): which one, its palette, its clock
    director: visual::Director,
    scene_data: Vec<u8>,
    scene_palette: [[f32; 3]; 3],
    scene_palette_for: Option<String>,
    scene_cover: Vec<[f32; 3]>,
    scene_clock: std::time::Instant,
    scene_last: std::time::Instant,
    /// Distance the scenes have travelled: speed 0.5 in silence up to about 1.3 when loud.
    scene_travel: f32,
    // listening statistics
    listening: Option<Listening>,
    song_stats: HashMap<String, stats::SongStats>,
    smart_lists: Vec<(smart::Kind, Vec<Item>)>,
    /// Something was heard or added since they were worked out.
    smart_stale: bool,
    utc_offset: i64,
    /// A notice pressed outside Koda that has not arrived yet, and when.
    mail_pressed: Option<(String, Instant)>,
    stats_period: usize,
    /// «Tu año en Koda»: what can be told, and the show while it is on.
    recap_periods: Vec<recap::Period>,
    recap: Option<recap_ui::Show>,
    stats_tracks: Vec<Track>,
    stats_artist_names: Vec<String>,
    stats_songs: Rc<VecModel<StatRow>>,
    stats_artists: Rc<VecModel<StatRow>>,
    /// Covers still on their way: (list, row, art key); list 0 songs, 1 artists.
    stats_art: Vec<(u8, usize, String)>,
    yt_artists: Vec<online::Card>,
    yt_playlists: Vec<online::Card>,
    // YouTube Music pages seen this session: back and forth is instant.
    artist_pages: HashMap<String, online::ArtistPage>,
    /// Library album/artist pages and their YouTube Music pages, both ways, once looked up.
    online_twins: HashMap<View, View>,
    local_twins: HashMap<View, View>,
    online_lists: HashMap<Target, online::OnlineList>,
    artist_genres: HashMap<String, Option<String>>,
    genre_shelves: HashMap<String, Vec<online::Card>>,
    online_pending: HashSet<String>,
    online_failed: HashSet<String>,
    // The shelf row (tabs of cards) on online pages
    shelves: Vec<(String, Vec<online::Card>)>,
    shelf_tab: usize,
    shelf: Rc<VecModel<Card>>,
    shelf_art: Vec<Option<String>>,
    shelf_views: Vec<View>,
    shelf_cards: Vec<online::Card>,
    /// The art shown in a detail header, when it is not the first track's.
    header_key: Option<String>,
    /// Artists the user follows.
    followed: Vec<follow::Followed>,
    // Inicio
    home_stamp: Option<std::time::Instant>,
    home_recent: Vec<Track>,
    home_favorites: Vec<Track>,
    /// YouTube Music lists the home page shows as songs (charts, quick picks).
    home_online: Vec<Vec<Track>>,
    /// Moods, genres, new releases and charts (see online::Explore).
    explore: Option<online::Explore>,
    explore_loading: bool,
    mood_pages: HashMap<String, online::MoodPage>,
    home_top_artists: Vec<String>,
    artist_channels: HashMap<String, String>,
    home_models: Vec<Rc<VecModel<Card>>>,
    /// Inicio's rows on screen, and what each one shows: only the ones that change are touched.
    home_rows: Rc<VecModel<HomeShelf>>,
    home_marks: Vec<String>,
    home_timer: Timer,
    /// The recap's music: the pause between two songs, and the one that is to rise from silence.
    recap_timer: Timer,
    rising: Option<TrackId>,
    recap_left: Option<TrackId>,
    home_targets: Vec<Vec<HomeTarget>>,
    home_cards: Vec<Vec<online::Card>>,
    home_more: Vec<Option<View>>,
    home_art: Vec<(usize, usize, String)>,
    // current screen
    view: View,
    history: Vec<View>,
    search: String,
    tracks: Vec<Track>,
    rows: Vec<Row>,
    card_views: Vec<View>,
    row_art: Vec<Option<String>>,
    card_art: Vec<Option<String>>,
    entries: Rc<VecModel<Entry>>,
    cards: Rc<VecModel<Card>>,
    // artwork
    art: HashMap<String, Option<Image>>,
    art_lru: std::collections::VecDeque<String>,
    art_requested: HashSet<String>,
    art_tx: Sender<(String, ArtSource)>,
    // playback: `queue` never reorders (ids point into it); `order` is the play order
    queue: Vec<Track>,
    order: Vec<usize>,
    index: Option<usize>,
    ids: HashMap<TrackId, usize>,
    next_id: TrackId,
    queue_entries: Rc<VecModel<Entry>>,
    playing: bool,
    position: f64,
    duration: f64,
    // updates
    update_info: Option<update::ReleaseInfo>,
    update_staged: Option<(String, PathBuf)>,
    update_busy: bool,
    /// YouTube Music account: signing in or syncing right now, and whether a session is stored.
    ytm_busy: bool,
    ytm_connected: bool,
    /// What the last sync couldn't read, shown on the account card.
    ytm_problem: Option<String>,
    /// The last read of the account's lists, so turning one on doesn't need another read.
    ytm_cache: Vec<ytm::RemoteList>,
    update_manual: bool,
    // Koda Connect (remote control & LAN sync)
    connect_store: connect::ConnectStore,
    connect_server: Option<connect::ServerHandle>,
    connect_remote_active: bool,
    lists: shared_ui::Lists,
    commons: community_ui::Commons,
    jam: Option<jam_ui::Jam>,
    jam_timer: Timer,
    jam_serial: u64,
    /// An invitation waiting for a yes, and whether it is to a radio.
    jam_pending: Option<(relay::Invite, bool)>,
    /// Files of others in a room, looked for on YouTube Music.
    jam_found: HashMap<String, Option<YtTrack>>,
    jam_seeking: bool,
    radios: Vec<radio_ui::Radio>,
    /// The radio (its code) of each card, when the shelf shows them.
    shelf_radios: Vec<String>,
    /// «Compartir» outside Koda.
    outside: share_ui::Outside,
    /// The one the shelf says that sounds.
    radio_shown: String,
    /// A radio about to be closed for good, and when it was first asked.
    radio_asked: Option<(String, std::time::Instant)>,
    radio_closing: Option<relay::Relay>,
    mail: mail::Mailbox,
    pals: friends_ui::Pals,
    copies: copy_ui::Copies,
    /// Artists still to ask about in this round: name and channel.
    mail_asking: Vec<(String, String)>,
    /// The user's picture, and the small copy the others get.
    photo: Option<Image>,
    face: String,
    risen: Vec<jam_ui::Risen>,
    reactions: Rc<VecModel<Reaction>>,
    talks: Rc<VecModel<Talk>>,
    talk_ends: Vec<Instant>,
    reaction_id: i32,
    reaction_timer: Timer,
    started: Instant,
    connect_busy: bool,
    connect_poll_busy: bool,
    connect_poll_failures: u32,
    /// Koda is on screen (a phone only pairs then).
    in_front: bool,
    /// The last time this device was used from another one, and whether it is kept awake for it.
    host_used_at: Instant,
    #[cfg(target_os = "android")]
    host_awake: bool,
    #[cfg(target_os = "android")]
    host_timer: Timer,
    connect_poll_timer: Timer,
    /// PC side: `adb reverse` tunnels for phones plugged in by USB, while the server runs.
    #[cfg(feature = "desktop")]
    usb_bridge: Option<usb_bridge::UsbBridge>,
    /// Remote control: the PC's playback clock as last heard (position, when, playing, duration), the
    /// smoothed round trip of a poll, and the timer that moves the bar between polls.
    remote_clock: Option<(f64, Instant, bool, f64)>,
    remote_rtt: f64,
    remote_tick_timer: Timer,
    connect_hosts: Rc<VecModel<ConnectHost>>,
    connect_cover_url: Option<String>,
    /// Remote control: the PC's cover id for a song file of its own (no URL) and, once fetched
    /// with `GetCover`, its JPEG.
    connect_cover_key: Option<String>,
    /// A queue thumbnail is on its way (see `fetch_queue_cover`).
    queue_cover_busy: bool,
    connect_cover_jpeg: Option<Vec<u8>>,
    /// That cover as shown, for the accent colour.
    connect_cover_image: Option<Image>,
    /// PC side: the last cover served to the phone (key, base64 JPEG), so polls don't re-encode.
    served_cover: Option<(String, String)>,
    remote_effects_edited_at: Option<Instant>,
    remote_volume: f32,
    remote_volume_edited_at: Option<Instant>,
    remote_state_synced: bool,
    remote_eq_custom: Option<EqCurve>,
    last_remote_state: Option<connect::RemoteState>,
    remote_media_sig: String,
    remote_queue_art_keys: Vec<Option<String>>,
    import_busy: bool,
    /// The Spotify list coming in, and which run of the import its answers belong to.
    /// The pasted link being looked up.
    link_busy: Option<links::Link>,
    spotify_job: Option<spotify::Job>,
    spotify_run: u64,
    spotify_failures: u32,
    /// Since when, and how many songs, for the time left.
    spotify_pace: Option<(Instant, usize)>,
    output_device_ids: Vec<String>,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    /// The lyrics on screen when their words are timed. Apart from `APP`: the window asks for them
    /// while it draws, which can happen in the middle of an app update.
    static TIMED_LYRICS: RefCell<Option<lyrics::Lyrics>> = const { RefCell::new(None) };
}

static STARTED: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

/// ZUNO_UI_DEBUG, read once.
fn ui_debug() -> bool {
    static FLAG: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *FLAG.get_or_init(|| std::env::var_os("ZUNO_UI_DEBUG").is_some())
}

/// Frame statistics of one window, gathered by its rendering notifier (debug only).
#[derive(Default)]
struct FrameStats {
    frames: u32,
    max_gap: Duration,
    render_total: Duration,
    render_max: Duration,
    last_frame: Option<std::time::Instant>,
    render_start: Option<std::time::Instant>,
}

#[derive(Clone)]
struct FrameProbe(Rc<RefCell<FrameStats>>);

impl FrameProbe {
    fn take_report(&self) -> String {
        let mut stats = self.0.borrow_mut();
        let report = if stats.frames == 0 {
            "idle".to_string()
        } else {
            format!(
                "{} fr, gap max {} ms, render avg {:.1} max {:.1} ms",
                stats.frames,
                stats.max_gap.as_millis(),
                stats.render_total.as_secs_f64() * 1000.0 / stats.frames as f64,
                stats.render_max.as_secs_f64() * 1000.0
            )
        };
        let last_frame = stats.last_frame;
        *stats = FrameStats { last_frame, ..FrameStats::default() };
        report
    }
}

fn frame_probe(window: &slint::Window) -> FrameProbe {
    let probe = FrameProbe(Rc::default());
    let stats = probe.0.clone();
    let _ = window.set_rendering_notifier(move |state, _| {
        let now = std::time::Instant::now();
        let mut s = stats.borrow_mut();
        match state {
            slint::RenderingState::BeforeRendering => s.render_start = Some(now),
            slint::RenderingState::AfterRendering => {
                if let Some(start) = s.render_start.take() {
                    let took = now - start;
                    s.render_total += took;
                    s.render_max = s.render_max.max(took);
                }
                if let Some(previous) = s.last_frame.replace(now) {
                    s.max_gap = s.max_gap.max(now - previous);
                }
                s.frames += 1;
            }
            _ => {}
        }
    });
    probe
}

/// Debug trace with milliseconds since start (only with ZUNO_UI_DEBUG).
macro_rules! trace {
    ($($arg:tt)*) => {
        if ui_debug() {
            // Same clock as the engine's `debug!` lines, so the two can be read together.
            let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() % 100_000).unwrap_or(0);
            eprintln!("[ui {t:>5}] {}", format!($($arg)*));
        }
    };
}

mod jam_ui;
mod radio_ui;
mod mail_ui;
mod friends_ui;
mod copy_ui;
mod community_ui;
mod share_ui;
mod shared_ui;
mod settings_find;
mod start_ui;

/// The id the remote control uses for a PC-local cover: a hash of its art key, so the song's path
/// never leaves the PC.
fn remote_cover_key(art_key: &str) -> String {
    let hash = art_key.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
    format!("{hash:016x}")
}

/// The action of something dropped on the queue: "enqueue-at:<row>".
const DROP_AT: &str = "enqueue-at:";

fn drop_place(action: &str) -> usize {
    action.strip_prefix(DROP_AT).and_then(|at| at.parse().ok()).unwrap_or(usize::MAX)
}

/// Where the phone keeps the thumbnail for a `connect::RemoteQueueEntry::cover_key`.
fn queue_cover_art_key(key: &str) -> String {
    format!("remote-queue:{key}")
}

/// Runs `f` on the app state. With `ZUNO_UI_DEBUG` set, anything that holds the UI thread longer
/// than a frame (16 ms) is reported with the line that called it.
#[track_caller]
fn with_app(f: impl FnOnce(&mut App)) {
    let caller = std::panic::Location::caller();
    let started = std::time::Instant::now();
    APP.with(|app| {
        if let Ok(mut slot) = app.try_borrow_mut() {
            if let Some(app) = slot.as_mut() {
                f(app)
            }
        }
    });
    let elapsed = started.elapsed();
    if ui_debug() && elapsed.as_millis() >= 16 {
        trace!("ui-slow {} ms main.rs:{}", elapsed.as_millis(), caller.line());
    }
}

/// A wheel notch: a round value near 1/40 of the range (1, 0.5, 0.25, 0.1...).
fn nice_step(min: f32, max: f32) -> f32 {
    let raw = (max - min) / 40.0;
    let magnitude = 10f32.powf(raw.log10().floor());
    let normalized = raw / magnitude;
    let nice = if normalized < 1.5 { 1.0 } else if normalized < 3.5 { 2.5 } else if normalized < 7.5 { 5.0 } else { 10.0 };
    nice * magnitude
}

/// Plain-language help for each effect parameter, keyed by its label.
fn param_help(label: &str) -> &'static str {
    match label {
        "RMS/pico" => "Cómo mide el volumen: hacia 0 escucha el promedio (más suave y natural); hacia 1 reacciona a cada golpe fuerte.",
        "Ataque (ms)" => "Qué tan rápido empieza a actuar cuando la música sube. Bajo atrapa golpes rápidos como la batería; alto deja pasar el inicio de cada golpe.",
        "Liberación (ms)" => "Cuánto tarda en volver al volumen normal después de un pico. Muy bajo puede sonar a bombeo.",
        "Umbral (dB)" => "A partir de qué volumen empieza a actuar. Más negativo = actúa más seguido.",
        "Ratio" => "Cuánto reduce lo que pasa del umbral. 4 significa que lo que sobra queda en la cuarta parte. 1 no hace nada.",
        "Codo (dB)" => "Suavidad de la entrada en acción: alto = transición gradual y natural; bajo = más brusca.",
        "Ganancia (dB)" => "Sube el volumen general después de comprimir, para recuperar lo que se bajó.",
        "Tamaño de la sala" => "Más grande = el eco tarda más en apagarse y llega un poco más tarde, como en un recinto amplio.",
        "Amplitud del eco" => "Qué tan repartido se escucha el eco entre izquierda y derecha.",
        "Intensidad" => "Cuánto del efecto se mezcla con la música.",
        "Sonido original" => "Cuánto del sonido original, sin eco, se conserva.",
        "Calidez" => "Cuánto se apagan los agudos del eco: alto = sala cálida (cortinas, butacas); bajo = sala brillante (paredes duras).",
        "Profundidad (ms)" => "La pequeña diferencia de tiempo con la que cada oído escucha el lado contrario. Más alto = escena más ancha.",
        "Amplitud estéreo" => "Abre los instrumentos hacia los lados sin tocar los graves ni la voz central.",
        "Cruce entre oídos" => "Deja que cada oído escuche un poco del otro lado, como con altavoces: menos cansancio y el sonido sale de dentro de la cabeza.",
        "Mezcla con el original" => "Cuánto del efecto se mezcla con el sonido sin procesar.",
        "Preamplificador (dB)" => "Sube o baja todo antes del ecualizador. Si al subir bandas notas distorsión, baja el preamplificador.",
        "Semitonos" => "Cuántos semitonos subir (positivo) o bajar (negativo). 12 = una octava.",
        "Velocidad (x)" => "1 es normal. Más alto acelera, más bajo ralentiza, sin cambiar el tono.",
        _ => "",
    }
}

/// Controls tucked under «Ajuste fino»: the panel first shows only what most people reach for.
fn param_advanced(label: &str) -> bool {
    matches!(
        label,
        "RMS/pico"
            | "Ataque (ms)"
            | "Liberación (ms)"
            | "Codo (dB)"
            | "Ganancia (dB)"
            | "Tamaño de la sala"
            | "Amplitud del eco"
            | "Sonido original"
            | "Calidez"
            | "Profundidad (ms)"
            | "Mezcla con el original"
            | "Preamplificador (dB)"
    )
}

fn params(specs: &[(&str, &str, f32, f32)], values: &[f32]) -> ModelRc<Param> {
    params_with_step(specs, values, None)
}

fn params_with_step(specs: &[(&str, &str, f32, f32)], values: &[f32], step: Option<f32>) -> ModelRc<Param> {
    let rows: Vec<Param> = specs
        .iter()
        .zip(values)
        .map(|((_, label, min, max), value)| Param {
            label: (*label).into(),
            value: *value,
            min: *min,
            max: *max,
            step: step.unwrap_or_else(|| nice_step(*min, *max)),
            help: param_help(label).into(),
            advanced: param_advanced(label),
        })
        .collect();
    ModelRc::new(VecModel::from(rows))
}

fn strings(items: impl IntoIterator<Item = String>) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(items.into_iter().map(SharedString::from).collect::<Vec<_>>()))
}

fn band_label(hz: f32) -> String {
    if hz >= 1000.0 {
        format!("{}k", (hz / 100.0).round() / 10.0)
    } else {
        format!("{}", hz.round())
    }
}

/// One of the account's lists, as the account card shows it.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct YtmListInfo {
    id: String,
    name: String,
    count: usize,
    music: bool,
}

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// "hace 5 min", for things that happened `secs` ago.
fn ago(secs: u64) -> String {
    match secs {
        0..=59 => "hace un momento".into(),
        60..=3599 => format!("hace {} min", secs / 60),
        3600..=86_399 => format!("hace {} h", secs / 3600),
        _ => {
            let days = secs / 86_400;
            if days == 1 { "ayer".into() } else { format!("hace {days} días") }
        }
    }
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// What the player bar shows as the format of the current track.
fn format_badge(source: &Source) -> String {
    match source {
        Source::YouTube { prefer_opus: true, .. } => "OPUS".into(),
        Source::YouTube { .. } => "AAC".into(),
        Source::File(path) => path.extension().map(|e| e.to_string_lossy().to_uppercase()).unwrap_or_default(),
    }
}

/// "1.2 GB de 5 GB · 120 GB libres en el disco"
fn usage_text(used: u64, limit: u64, free: Option<u64>) -> String {
    let mut text = if limit == 0 { format!("{} usados, sin límite", format_bytes(used)) } else { format!("{} de {}", format_bytes(used), format_bytes(limit)) };
    if let Some(free) = free {
        text.push_str(&format!("  ·  {} libres en el disco", format_bytes(free)));
    }
    text
}

/// How full the bar is (0..1); -1 hides it when there is no limit.
fn fill(used: u64, limit: u64) -> f32 {
    if limit == 0 { -1.0 } else { (used as f64 / limit as f64).min(1.0) as f32 }
}

/// "#2dd4bf" / "2DD4BF" / "#2dd" -> (r, g, b).
fn parse_hex(text: &str) -> Option<(u8, u8, u8)> {
    let hex = text.trim().trim_start_matches('#');
    let hex: String = if hex.len() == 3 { hex.chars().flat_map(|c| [c, c]).collect() } else { hex.to_string() };
    if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    Some((byte(0)?, byte(2)?, byte(4)?))
}

fn to_hex((r, g, b): (u8, u8, u8)) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn format_bytes(bytes: u64) -> String {
    match bytes {
        b if b >= 1 << 30 => format!("{:.1} GB", b as f64 / (1u64 << 30) as f64),
        b if b >= 1 << 20 => format!("{:.0} MB", b as f64 / (1u64 << 20) as f64),
        b => format!("{} KB", b / 1024),
    }
}

/// The colour an album or artist page takes from its cover (grey when the cover has none).
fn header_tint(cover: &Image) -> slint::Color {
    let (r, g, b) = cover.to_rgba8().and_then(|p| art::vibrant_color(p.as_bytes())).unwrap_or((90, 90, 98));
    slint::Color::from_rgb_u8(r, g, b)
}

fn random_seed() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(7, |d| d.as_nanos() as u64) | 1
}

fn shuffle<T>(items: &mut [T]) {
    // xorshift seeded from the clock: plenty for a play order.
    let mut seed = random_seed();
    for i in (1..items.len()).rev() {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        items.swap(i, (seed % (i as u64 + 1)) as usize);
    }
}

impl App {
    fn ui(&self) -> Option<AppWindow> {
        self.ui.upgrade()
    }

    fn persist_soon(&mut self) {
        self.save_timer.start(TimerMode::SingleShot, Duration::from_millis(500), || with_app(|app| app.settings.save()));
    }

    fn notify(&mut self, text: String) {
        #[cfg(feature = "voice")]
        voice::debug_log(&format!("aviso: {text}"));
        // Right after a voice request, what follows (loading, playing, an error) shows where the
        // request was answered: the assistant's capsule.
        // (Not the background ones: a song saved from YouTube while it plays.)
        #[cfg(feature = "voice")]
        if self.voice_last.is_some_and(|t| t.elapsed() < Duration::from_secs(15)) && !text.starts_with("Guardada en tu música") {
            self.voice_feedback(3, text.clone());
        }
        if let Some(ui) = self.ui() {
            ui.set_notice(text.into());
        }
        self.notice_timer.start(TimerMode::SingleShot, Duration::from_secs(4), || {
            with_app(|app| {
                if let Some(ui) = app.ui() {
                    ui.set_notice(SharedString::new());
                }
            })
        });
    }

    // ---- artwork ---------------------------------------------------------------------------

    /// The cached image for `key`, requesting it in the background on first sight.
    fn art_for(&mut self, key: &str, source: &ArtSource) -> Option<Image> {
        if let Some(image) = self.art.get(key) {
            return image.clone();
        }
        if matches!(source, ArtSource::Url(url) if url.is_empty()) {
            return None;
        }
        if self.art_requested.insert(key.to_string()) {
            let _ = self.art_tx.send((key.to_string(), source.clone()));
        }
        None
    }

    fn art_arrived(&mut self, key: String, image: Option<Image>) {
        // Hard cap decoded cover buffers in RAM (`Cero Grasa`): keep <= 96 decoded `Image`s on Android,
        // <= 200 on Desktop via FIFO/LRU order while keeping 0-byte `None` negative-cache entries so
        // coverless files are never re-read from disk.
        const MAX_ART_ENTRIES: usize = if cfg!(target_os = "android") { 96 } else { 200 };
        if image.is_some() && !matches!(self.art.get(&key), Some(Some(_))) {
            if self.art_lru.len() >= MAX_ART_ENTRIES {
                let playing_key = self
                    .index
                    .and_then(|i| self.queue.get(i))
                    .map(|t| t.art_key.clone());
                let remote_now_key = self.connect_cover_url.as_ref().map(|u| format!("remote:{u}"));
                let is_protected = |cand: &str| -> bool {
                    Some(cand) == playing_key.as_deref()
                        || Some(cand) == remote_now_key.as_deref()
                        || Some(cand) == self.header_key.as_deref()
                };
                let pos = self
                    .art_lru
                    .iter()
                    .position(|cand| {
                        !is_protected(cand)
                            && !self.row_art.iter().take(20).any(|r| r.as_deref() == Some(cand.as_str()))
                            && !self.card_art.iter().take(20).any(|c| c.as_deref() == Some(cand.as_str()))
                    })
                    .or_else(|| self.art_lru.iter().position(|cand| !is_protected(cand)));
                if let Some(idx) = pos {
                    if let Some(evict) = self.art_lru.remove(idx) {
                        self.art.remove(&evict);
                        self.art_requested.remove(&evict);
                    }
                }
            }
            self.art_lru.push_back(key.clone());
        }
        self.art.insert(key.clone(), image.clone());
        let Some(image) = image else { return };
        self.recap_art(&key, &image);
        self.gift_art(&key, &image);
        self.recognizer_art(&key, Some(&image));
        if self.connect_remote_active
            && self
                .connect_cover_url
                .as_ref()
                .is_some_and(|u| format!("remote:{u}") == key)
        {
            if let Some(ui) = self.ui() {
                ui.set_now_cover(image.clone());
                ui.set_has_now_cover(true);
            }
            self.apply_accent();
        }
        for (row, row_key) in self.row_art.iter().enumerate() {
            if row_key.as_deref() == Some(key.as_str()) {
                if let Some(mut entry) = self.entries.row_data(row) {
                    entry.cover = image.clone();
                    entry.has_cover = true;
                    self.entries.set_row_data(row, entry);
                }
            }
        }
        for (row, card_key) in self.card_art.iter().enumerate() {
            if card_key.as_deref() == Some(key.as_str()) {
                if let Some(mut card) = self.cards.row_data(row) {
                    card.cover = image.clone();
                    card.has_cover = true;
                    self.cards.set_row_data(row, card);
                }
            }
        }
        if self.connect_remote_active {
            for (row, q_key) in self.remote_queue_art_keys.iter().enumerate() {
                if q_key.as_deref() == Some(key.as_str()) {
                    if let Some(mut entry) = self.queue_entries.row_data(row) {
                        entry.cover = image.clone();
                        entry.has_cover = true;
                        self.queue_entries.set_row_data(row, entry);
                    }
                }
            }
        } else {
            for (row, &index) in self.order.iter().enumerate() {
                if self.queue.get(index).is_some_and(|t| t.art_key == key) {
                    if let Some(mut entry) = self.queue_entries.row_data(row) {
                        entry.cover = image.clone();
                        entry.has_cover = true;
                        self.queue_entries.set_row_data(row, entry);
                    }
                }
            }
        }
        if self.index.and_then(|i| self.queue.get(i)).is_some_and(|t| t.art_key == key) {
            if let Some(ui) = self.ui() {
                ui.set_now_cover(image.clone());
                ui.set_has_now_cover(true);
            }
            #[cfg(feature = "desktop")]
            {
                self.island.set_cover(image.clone());
                self.island.set_has_cover(true);
                self.mini.set_cover(image.clone());
                self.mini.set_has_cover(true);
            }
            self.apply_accent();
            // Now there is a cover file to show in the system flyout.
            #[cfg(feature = "desktop")]
            self.update_system_media();
        }
        self.mail_art(&key);
        for (shelf, card, home_key) in &self.home_art {
            if *home_key == key {
                if let Some(model) = self.home_models.get(*shelf) {
                    if let Some(mut c) = model.row_data(*card) {
                        c.cover = image.clone();
                        c.has_cover = true;
                        model.set_row_data(*card, c);
                    }
                }
            }
        }
        for (list, row, stat_key) in &self.stats_art {
            if *stat_key == key {
                let model = if *list == 0 { &self.stats_songs } else { &self.stats_artists };
                if let Some(mut stat) = model.row_data(*row) {
                    stat.cover = image.clone();
                    stat.has_cover = true;
                    model.set_row_data(*row, stat);
                }
            }
        }
        for (row, shelf_key) in self.shelf_art.iter().enumerate() {
            if shelf_key.as_deref() == Some(key.as_str()) {
                if let Some(mut card) = self.shelf.row_data(row) {
                    card.cover = image.clone();
                    card.has_cover = true;
                    self.shelf.set_row_data(row, card);
                }
            }
        }
        if let Some(ui) = self.ui() {
            if self.view.is_detail() && self.header_key.as_deref() == Some(key.as_str()) {
                ui.set_header_tint(header_tint(&image));
                ui.set_header_cover(image);
                ui.set_has_header_cover(true);
            }
        }
    }

    // ---- effects ---------------------------------------------------------------------------

    fn push_effect_models(&self) {
        let Some(ui) = self.ui() else { return };
        let fx = &self.draft;
        let bands: Vec<Param> = self
            .band_labels
            .iter()
            .zip(fx.eq_bands)
            .map(|(label, value)| Param { label: label.as_str().into(), value, min: -20.0, max: 20.0, step: 0.5, help: SharedString::new(), advanced: false })
            .collect();
        ui.set_eq_bands(ModelRc::new(VecModel::from(bands)));
        ui.set_eq_preamp(params_with_step(&[("", "Preamplificador (dB)", -20.0, 20.0)], &[fx.eq_preamp], Some(0.5)));
        ui.set_eq_enabled(fx.eq_enabled);
        ui.set_autoeq_index(autoeq_row(fx.autoeq_index));
        ui.set_studio_mode(fx.studio_mode);
        let studio_params = |n: &vlc::StudioNode| {
            let specs = [
                ("", "Frecuencia (Hz)", 20.0, 18_000.0, 10.0),
                ("", "Ganancia (dB)", -18.0, 18.0, 0.5),
                ("", "Factor Q", 0.2, 10.0, 0.1),
            ];
            let vals = [n.freq_hz, n.gain_db, n.q];
            let vec: Vec<Param> = specs
                .iter()
                .zip(vals)
                .map(|((_, label, min, max, step), value)| Param {
                    label: (*label).into(),
                    value,
                    min: *min,
                    max: *max,
                    step: *step,
                    help: SharedString::new(),
                    advanced: false,
                })
                .collect();
            ModelRc::new(VecModel::from(vec))
        };
        ui.set_studio_node1(studio_params(&fx.studio_nodes[0]));
        ui.set_studio_node2(studio_params(&fx.studio_nodes[1]));
        ui.set_studio_node3(studio_params(&fx.studio_nodes[2]));
        self.refresh_limiter_status();
        ui.set_comp_enabled(fx.compressor_enabled);
        ui.set_comp_params(params(&COMPRESSOR_VARS, &fx.compressor));
        ui.set_spat_enabled(fx.spatializer_enabled);
        ui.set_spat_params(params(&SPATIALIZER_VARS, &fx.spatializer));
        ui.set_widen_enabled(fx.widen_enabled);
        ui.set_widen_params(params(&WIDEN_VARS, &fx.widen));
        ui.set_pitch_enabled(fx.pitch_enabled);
        ui.set_pitch_params(params_with_step(&[("", "Semitonos", -12.0, 12.0)], &[fx.pitch], Some(0.1)));
        ui.set_rate_params(params_with_step(&[("", "Velocidad (x)", 0.25, 4.0)], &[self.draft_rate], Some(0.05)));
        ui.set_bass_enabled(fx.bass_enabled);
        ui.set_bass_params(params_with_step(&[("", "Intensidad (%)", 0.0, 100.0)], &[fx.bass], Some(1.0)));
        ui.set_agc_enabled(fx.agc_enabled);
        ui.set_agc_params(params_with_step(&[("", "Intensidad (%)", 0.0, 100.0)], &[fx.agc], Some(1.0)));
        self.push_effect_choices();
    }

    /// The preset and profile pickers follow what is set: "Personalizado" when the curve is
    /// the user's own, a profile's name while the settings still match it.
    fn push_effect_choices(&self) {
        let Some(ui) = self.ui() else { return };
        let fx = &self.draft;
        let preset = self
            .presets
            .iter()
            .position(|p| (p.preamp - fx.eq_preamp).abs() < 0.05 && p.bands.iter().zip(fx.eq_bands).all(|(a, b)| (a - b).abs() < 0.05));
        ui.set_eq_preset_index(preset.map_or(0, |i| i as i32 + 1));
        // The room picker names the room while its character (everything but intensity) matches.
        let mut rooms = vec![SharedString::from("Personalizado")];
        rooms.extend(dsp::spatial::ROOM_PRESETS.iter().map(|(name, _)| SharedString::from(*name)));
        ui.set_room_presets(ModelRc::new(VecModel::from(rooms)));
        let room = dsp::spatial::ROOM_PRESETS
            .iter()
            .position(|(_, v)| [0, 1, 3, 4].iter().all(|&k| (v[k] - fx.spatializer[k]).abs() < 0.005));
        ui.set_room_preset_index(room.map_or(0, |i| i as i32 + 1));
        let mut names = vec![SharedString::from("Sin perfil")];
        names.extend(self.settings.effect_profiles.iter().map(|p| SharedString::from(p.name.as_str())));
        ui.set_effect_profiles(ModelRc::new(VecModel::from(names)));
        let profile = self
            .settings
            .effect_profiles
            .iter()
            .position(|p| p.effects.clone().clamped() == fx.clone().clamped() && (p.rate - self.draft_rate).abs() < 0.001);
        ui.set_effect_profile_index(profile.map_or(0, |i| i as i32 + 1));
        ui.set_rate_changed((self.draft_rate - 1.0).abs() > 0.004);
        ui.set_effects_status(strings(self.effects_status(preset, room).into_iter()));
    }

    /// One line per effect, in the order of the panel: what it is doing, or what it is for.
    fn effects_status(&self, preset: Option<usize>, room: Option<usize>) -> [String; 8] {
        let fx = &self.draft;
        let say = |on: bool, doing: String, purpose: &str| if on { doing } else { purpose.to_string() };
        let signed = |v: f32| format!("{}{}", if v > 0.0 { "+" } else { "" }, (v * 10.0).round() / 10.0);
        let curve = preset.and_then(|i| self.presets.get(i)).map_or("Tu propia curva".to_string(), |p| p.name.to_string());
        let place = room.map_or("A tu medida".to_string(), |i| dsp::spatial::ROOM_PRESETS[i].0.to_string());
        let rate = (self.draft_rate * 100.0).round() / 100.0;
        [
            say(fx.eq_enabled, curve, "Graves, medios y agudos a tu gusto"),
            say(fx.bass_enabled, format!("Intensidad {:.0} %", fx.bass), "Más cuerpo en los bajos"),
            say(fx.agc_enabled, format!("Intensidad {:.0} %", fx.agc), "Todas las canciones igual de fuertes"),
            say(fx.compressor_enabled, "Activado".into(), "Para oír bien donde hay ruido"),
            say(fx.widen_enabled, "Activada".into(), "Suena más natural y abierto"),
            say(fx.spatializer_enabled, place, "Como en una sala, un cine o un estadio"),
            say(fx.pitch_enabled, format!("{} semitonos", signed(fx.pitch)), "Más grave o más agudo, a la misma velocidad"),
            say((rate - 1.0).abs() > 0.004, format!("{rate} ×"), "Más lento o más rápido"),
        ]
    }

    fn refresh_limiter_status(&self) {
        let Some(ui) = self.ui() else { return };
        let vol = if self.connect_remote_active { self.remote_volume } else { self.settings.volume };
        let active_chain = self.draft.any_active() || (!self.settings.bit_perfect && vol > 100.0);
        let label = if !active_chain {
            "Limitador True-Peak en espera (bypass 0 % CPU)".to_string()
        } else if self.connect_remote_active {
            "Limitador True-Peak activo en el otro equipo (techo -0.8 dBTP)".to_string()
        } else {
            let gr = dsp::latest_limiter_gr_db();
            if gr < -0.1 {
                format!("Limitador True-Peak protegiendo ({gr:.1} dB GR · techo -0.8 dBTP)")
            } else {
                "Limitador True-Peak activo (techo -0.8 dBTP · 0.0 dB GR)".to_string()
            }
        };
        ui.set_limiter_status(label.into());
    }

    /// Effects apply and are saved as soon as they change.
    fn commit_effects(&mut self) {
        self.draft = self.draft.clone().clamped();
        self.draft_rate = self.draft_rate.clamp(0.25, 4.0);
        self.refresh_limiter_status();
        if self.connect_remote_active {
            self.push_effect_choices();
            if !self.remote_state_synced {
                return;
            }
            self.remote_effects_edited_at = Some(Instant::now());
            self.send_remote_cmd(connect::RemoteCmd::SetEffects {
                effects: self.draft.clone(),
                rate: self.draft_rate,
            });
            return;
        }
        if self.draft != self.settings.effects {
            self.settings.effects = self.draft.clone();
            self.engine.send(Command::Effects(self.settings.effects.clone()));
        }
        if self.draft_rate != self.settings.rate {
            self.settings.rate = self.draft_rate;
            // In a room the speed is what keeps everyone together.
            if self.jam.is_none() {
                self.engine.send(Command::Rate(self.settings.rate));
            }
        }
        self.persist_soon();
        self.push_effect_choices();
    }

    /// Asks which output is in use, off the UI thread, for the sound of each one.
    fn check_output(&self) {
        #[cfg(feature = "desktop")]
        if self.settings.sound_per_output {
            let chosen = self.settings.output_device.clone();
            std::thread::spawn(move || {
                let now = if chosen.is_empty() { audio_out::default_output_name() } else { Some(chosen) };
                let Some(now) = now else { return };
                let _ = slint::invoke_from_event_loop(move || with_app(|app| app.output_is(now)));
            });
        }
    }

    /// Another output took over: the effects stay with the one left, and the new one brings its own.
    #[cfg(feature = "desktop")]
    fn output_is(&mut self, now: String) {
        // While controlling another device, the effects on screen are that device's.
        if !self.settings.sound_per_output || self.settings.last_output == now || self.connect_remote_active {
            return;
        }
        let before = std::mem::replace(&mut self.settings.last_output, now.clone());
        if !before.is_empty() {
            let sound = EffectProfile { name: before.clone(), effects: self.settings.effects.clone(), rate: self.settings.rate };
            self.settings.output_sounds.insert(before, sound);
        }
        if let Some(sound) = self.settings.output_sounds.get(&now).cloned() {
            if sound.effects != self.settings.effects || sound.rate != self.settings.rate {
                self.draft = sound.effects;
                self.draft_rate = sound.rate;
                self.commit_effects();
                self.push_effect_models();
                self.notify(format!("Sonido de «{now}»"));
            }
        }
        self.persist_soon();
    }

    fn effect_toggled(&mut self, group: &str, on: bool) {
        let fx = &mut self.draft;
        match group {
            "eq" => fx.eq_enabled = on,
            "studio" => fx.studio_mode = on,
            "comp" => fx.compressor_enabled = on,
            "spat" => fx.spatializer_enabled = on,
            "widen" => fx.widen_enabled = on,
            "pitch" => fx.pitch_enabled = on,
            "bass" => fx.bass_enabled = on,
            "agc" => fx.agc_enabled = on,
            _ => return,
        }
        if let Some(ui) = self.ui() {
            match group {
                "eq" => ui.set_eq_enabled(on),
                "studio" => ui.set_studio_mode(on),
                "comp" => ui.set_comp_enabled(on),
                "spat" => ui.set_spat_enabled(on),
                "widen" => ui.set_widen_enabled(on),
                "bass" => ui.set_bass_enabled(on),
                "agc" => ui.set_agc_enabled(on),
                _ => ui.set_pitch_enabled(on),
            }
        }
        self.commit_effects();
    }

    fn apply_autoeq(&mut self, index: usize) {
        let clamped = index.min(dsp::autoeq::AUTOEQ_PROFILES.len().saturating_sub(1));
        if self.draft.autoeq_index == clamped {
            return;
        }
        self.draft.autoeq_index = clamped;
        if let Some(ui) = self.ui() {
            ui.set_autoeq_index(autoeq_row(clamped));
        }
        self.commit_effects();
        if clamped > 0 {
            self.notify(format!("AutoEq: {}", dsp::autoeq::AUTOEQ_PROFILES[clamped].name));
        }
    }

    fn step_pitch(&mut self, delta_or_zero: f32) {
        if delta_or_zero == 0.0 {
            self.draft.pitch = 0.0;
            self.draft.pitch_enabled = false;
        } else {
            let next = ((self.draft.pitch + delta_or_zero).clamp(-12.0, 12.0) * 10.0).round() / 10.0;
            self.draft.pitch = next;
            self.draft.pitch_enabled = next.abs() >= 0.05;
        }
        self.commit_effects();
        self.push_effect_models();
    }

    fn effect_changed(&mut self, group: &str, index: usize, value: f32) {
        let value = if group == "rate" {
            (value * 100.0).round() / 100.0
        } else if matches!(group, "studio1" | "studio2" | "studio3") && index == 0 {
            value.round()
        } else {
            (value * 10.0).round() / 10.0
        };
        let fx = &mut self.draft;
        let slot = match group {
            "eq" => fx.eq_bands.get_mut(index),
            "preamp" => Some(&mut fx.eq_preamp),
            "studio1" => match index {
                0 => Some(&mut fx.studio_nodes[0].freq_hz),
                1 => Some(&mut fx.studio_nodes[0].gain_db),
                2 => Some(&mut fx.studio_nodes[0].q),
                _ => None,
            },
            "studio2" => match index {
                0 => Some(&mut fx.studio_nodes[1].freq_hz),
                1 => Some(&mut fx.studio_nodes[1].gain_db),
                2 => Some(&mut fx.studio_nodes[1].q),
                _ => None,
            },
            "studio3" => match index {
                0 => Some(&mut fx.studio_nodes[2].freq_hz),
                1 => Some(&mut fx.studio_nodes[2].gain_db),
                2 => Some(&mut fx.studio_nodes[2].q),
                _ => None,
            },
            "comp" => fx.compressor.get_mut(index),
            "spat" => fx.spatializer.get_mut(index),
            "widen" => fx.widen.get_mut(index),
            "pitch" => Some(&mut fx.pitch),
            "bass" => Some(&mut fx.bass),
            "agc" => Some(&mut fx.agc),
            "rate" => Some(&mut self.draft_rate),
            _ => None,
        };
        let Some(slot) = slot else { return };
        if *slot == value {
            return;
        }
        *slot = value;
        // Auto-enable the corresponding section switch when the user actively moves a parameter slider.
        let mut switched: Option<(&str, bool)> = None;
        match group {
            "eq" | "preamp" if !self.draft.eq_enabled => {
                self.draft.eq_enabled = true;
                switched = Some(("eq", true));
            }
            "comp" if !self.draft.compressor_enabled => {
                self.draft.compressor_enabled = true;
                switched = Some(("comp", true));
            }
            "spat" if !self.draft.spatializer_enabled => {
                self.draft.spatializer_enabled = true;
                switched = Some(("spat", true));
            }
            "widen" if !self.draft.widen_enabled => {
                self.draft.widen_enabled = true;
                switched = Some(("widen", true));
            }
            "pitch" if value.abs() >= 0.05 && !self.draft.pitch_enabled => {
                self.draft.pitch_enabled = true;
                switched = Some(("pitch", true));
            }
            "bass" if value > 0.0 && !self.draft.bass_enabled => {
                self.draft.bass_enabled = true;
                switched = Some(("bass", true));
            }
            "agc" if value > 0.0 && !self.draft.agc_enabled => {
                self.draft.agc_enabled = true;
                switched = Some(("agc", true));
            }
            _ => {}
        }
        if group == "eq" || group == "preamp" {
            let curve = Some(EqCurve { preamp: self.draft.eq_preamp, bands: self.draft.eq_bands });
            if self.connect_remote_active {
                self.remote_eq_custom = curve;
            } else {
                self.settings.eq_custom = curve;
            }
        }
        if let Some(ui) = self.ui() {
            if let Some((sw, on)) = switched {
                match sw {
                    "eq" => ui.set_eq_enabled(on),
                    "comp" => ui.set_comp_enabled(on),
                    "spat" => ui.set_spat_enabled(on),
                    "widen" => ui.set_widen_enabled(on),
                    "pitch" => ui.set_pitch_enabled(on),
                    "bass" => ui.set_bass_enabled(on),
                    "agc" => ui.set_agc_enabled(on),
                    _ => {}
                }
            }
            let model = match group {
                "eq" => Some(ui.get_eq_bands()),
                "preamp" => Some(ui.get_eq_preamp()),
                "studio1" => Some(ui.get_studio_node1()),
                "studio2" => Some(ui.get_studio_node2()),
                "studio3" => Some(ui.get_studio_node3()),
                "comp" => Some(ui.get_comp_params()),
                "spat" => Some(ui.get_spat_params()),
                "widen" => Some(ui.get_widen_params()),
                "pitch" => Some(ui.get_pitch_params()),
                "rate" => Some(ui.get_rate_params()),
                "bass" => Some(ui.get_bass_params()),
                "agc" => Some(ui.get_agc_params()),
                _ => None,
            };
            if let Some(model) = model {
                let row = if matches!(group, "eq" | "comp" | "spat" | "widen" | "studio1" | "studio2" | "studio3") {
                    index
                } else {
                    0
                };
                if let Some(mut param) = model.row_data(row) {
                    if param.value != value {
                        param.value = value;
                        model.set_row_data(row, param);
                    }
                }
            }
        }
        self.commit_effects();
    }

    /// 0 is "Personalizado" (the user's own curve), then VLC's presets.
    fn apply_preset(&mut self, index: usize) {
        let custom_ref = if self.connect_remote_active {
            &self.remote_eq_custom
        } else {
            &self.settings.eq_custom
        };
        let curve = match index {
            0 => match custom_ref {
                Some(custom) => custom.clone(),
                None => return self.push_effect_choices(),
            },
            i => match self.presets.get(i - 1) {
                Some(preset) => EqCurve { preamp: preset.preamp, bands: preset.bands },
                None => return,
            },
        };
        // The first preset tried keeps the curve that was there (if it was a hand-made one).
        if index != 0 && !self.is_preset_curve() {
            let saved = Some(EqCurve { preamp: self.draft.eq_preamp, bands: self.draft.eq_bands });
            if self.connect_remote_active {
                if self.remote_eq_custom.is_none() {
                    self.remote_eq_custom = saved;
                }
            } else if self.settings.eq_custom.is_none() {
                self.settings.eq_custom = saved;
            }
        }
        self.draft.eq_bands = curve.bands;
        self.draft.eq_preamp = curve.preamp;
        self.draft.eq_enabled = true;
        self.commit_effects();
        self.push_effect_models();
    }

    fn is_preset_curve(&self) -> bool {
        let fx = &self.draft;
        let flat = fx.eq_bands.iter().all(|b| b.abs() < 0.05);
        flat || self.presets.iter().any(|p| p.bands.iter().zip(fx.eq_bands).all(|(a, b)| (a - b).abs() < 0.05))
    }

    /// «Ambiente»: 0 is "Personalizado" (keeps the user's own values), then the ready-made rooms.
    /// Picking a room turns the effect on; an intensity already chosen is kept, as on a hi-fi
    /// where the room selector and the level knob are separate.
    fn apply_room_preset(&mut self, index: usize) {
        let Some((_, room)) = index.checked_sub(1).and_then(|i| dsp::spatial::ROOM_PRESETS.get(i)) else {
            return self.push_effect_choices();
        };
        let mut values = *room;
        if self.draft.spatializer_enabled {
            values[2] = self.draft.spatializer[2];
        }
        self.draft.spatializer = values;
        self.draft.spatializer_enabled = true;
        self.commit_effects();
        self.push_effect_models();
    }

    /// 0 is "Sin perfil" (nothing to load), then the saved profiles.
    fn load_effect_profile(&mut self, index: usize) {
        let Some(profile) = index.checked_sub(1).and_then(|i| self.settings.effect_profiles.get(i)).cloned() else {
            return self.push_effect_choices();
        };
        self.draft = profile.effects;
        self.draft_rate = profile.rate;
        self.commit_effects();
        self.push_effect_models();
        self.notify(format!("Perfil «{}» cargado", profile.name));
    }

    fn save_effect_profile(&mut self, name: &str) {
        let name: String = name.trim().chars().filter(|c| !c.is_control()).take(40).collect();
        if name.is_empty() {
            return self.notify("Escribe un nombre para el perfil".into());
        }
        let profile = EffectProfile { name: name.clone(), effects: self.draft.clone().clamped(), rate: self.draft_rate };
        let profiles = &mut self.settings.effect_profiles;
        match profiles.iter_mut().find(|p| p.name.eq_ignore_ascii_case(&name)) {
            Some(existing) => *existing = profile,
            None => profiles.push(profile),
        }
        self.persist_soon();
        self.push_effect_choices();
        self.notify(format!("Perfil «{name}» guardado"));
    }

    fn delete_effect_profile(&mut self, index: usize) {
        let Some(i) = index.checked_sub(1).filter(|&i| i < self.settings.effect_profiles.len()) else { return };
        let removed = self.settings.effect_profiles.remove(i);
        self.persist_soon();
        self.push_effect_choices();
        self.notify(format!("Perfil «{}» eliminado", removed.name));
    }

    /// Every effect off and back to its default values (saved profiles and the custom curve stay).
    fn reset_effects(&mut self) {
        self.draft = Effects::default();
        self.draft_rate = 1.0;
        self.commit_effects();
        self.push_effect_models();
        self.notify("Efectos restablecidos".into());
    }

    // ---- settings, island, tray ------------------------------------------------------------

    fn push_settings(&self) {
        let Some(ui) = self.ui() else { return };
        ui.set_jam_name(self.settings.jam_name.as_str().into());
        self.push_mail_settings();
        #[cfg(target_os = "android")]
        self.phone_settings();
        let s = &self.settings;
        ui.set_set_background(s.background);
        ui.set_set_island(s.island);
        ui.set_set_island_hide_idle(s.island_hide_idle);
        ui.set_set_island_position(s.island_position);
        ui.set_set_crossfade(s.crossfade);
        ui.set_prefer_opus(s.prefer_opus);
        ui.set_open_online(s.open_online);
        ui.set_set_skip_talk(s.skip_talk);
        ui.set_set_sound_per_output(s.sound_per_output);
        ui.set_shuffle(s.shuffle);
        ui.set_repeat_mode(s.repeat);
        ui.set_sort_index(s.sort_key);
        ui.set_sort_descending(s.sort_desc);
        let roots: Vec<String> = s.library_roots.iter().map(|p| p.display().to_string()).collect();
        ui.set_library_roots(if roots.is_empty() { "Ninguna todavía".into() } else { roots.join("\n").into() });
        #[cfg(feature = "desktop")]
        {
            self.tray.set_island_on(s.island);
            self.island.global::<Perf>().set_low(s.performance_mode);
        }
        ui.global::<Spin>().set_enabled(s.spin_covers);
        ui.set_set_auto_save(s.auto_save_youtube);
        ui.set_set_adaptive_accent(s.adaptive_accent);
        ui.global::<Perf>().set_low(s.performance_mode);
        let base = parse_hex(&s.accent_color).unwrap_or((0x2d, 0xd4, 0xbf));
        ui.set_app_color(slint::Color::from_rgb_u8(base.0, base.1, base.2));
        ui.set_set_windows_accent(s.windows_accent);
        ui.set_set_save_format(s.save_format);
        ui.set_save_folder(self.save_folder().display().to_string().into());
        ui.set_cache_limit(s.cache_limit);
        ui.set_save_limit(s.save_limit);
        ui.set_set_island_movable(s.island_movable);
        ui.set_set_spectrum(s.spectrum);
        ui.set_set_spectrum_soft(s.spectrum_soft);
        ui.set_set_spin_big(s.spin_big);
        ui.set_set_orbit(s.orbit);
        ui.set_set_start_music(s.start_music);
        ui.set_home_surprise(s.start_music != 2);
        ui.set_set_big_rest(if s.big_hide_all { 2 } else { i32::from(s.big_hide_controls) });
        ui.set_set_big_cover(!s.big_hide_cover);
        ui.set_set_stats(s.stats);
        ui.set_queue_compact(s.queue_compact);
        ui.set_big_windowed(s.big_windowed);
        ui.set_big_lyrics(s.big_lyrics);
        ui.set_big_layout(s.big_layout);
        ui.set_big_lyrics_layout(s.big_lyrics_layout);
        ui.set_set_big_layout(s.big_layout);
        ui.set_set_voice(s.voice);
        ui.set_set_voice_duck(s.voice_duck);
        ui.set_set_voice_hotkey(s.voice_hotkey);
        ui.set_set_big_lyrics_layout(s.big_lyrics_layout);
        ui.set_set_visualizer(visual::choice_from_setting(s.visualizer.max(0) as usize) as i32);
        ui.set_set_visualizer_soft(s.visualizer_soft);
        ui.set_set_island_spectrum(s.island_spectrum);
        ui.set_set_update_auto(s.update_auto);
        ui.set_set_bit_perfect(s.bit_perfect);
        let dev_idx = if s.output_device.is_empty() {
            0
        } else {
            self.output_device_ids
                .iter()
                .position(|id| id == &s.output_device)
                .map_or(0, |i| i as i32 + 1)
        };
        ui.set_set_output_device(dev_idx);
        #[cfg(feature = "desktop")]
        {
            self.island.set_movable(s.island_movable);
            self.island.global::<Spin>().set_enabled(s.spin_covers);
            self.island.global::<Spin>().set_hole(s.spin_hole);
        }
        self.push_storage();
        self.push_connect();
        ui.global::<Spin>().set_hole(s.spin_hole);
    }

    fn push_storage(&self) {
        let Some(ui) = self.ui() else { return };
        let (usage, s) = (self.storage, &self.settings);
        let (cache_limit, saved_limit) = (limit_bytes(s.cache_limit), limit_bytes(s.save_limit));
        ui.set_cache_size(format_bytes(usage.cache).into());
        ui.set_cache_usage(usage_text(usage.cache, cache_limit, None).into());
        ui.set_cache_fill(fill(usage.cache, cache_limit));
        ui.set_save_usage(usage_text(usage.saved, saved_limit, usage.free).into());
        ui.set_save_fill(fill(usage.saved, saved_limit));
    }

    /// Measures the cache and the saved-music folder on a worker thread.
    fn refresh_storage(&mut self) {
        if self.storage_busy {
            return;
        }
        self.storage_busy = true;
        let folder = self.save_folder();
        std::thread::spawn(move || {
            let usage = StorageUsage { cache: youtube::cache_size(), saved: platform::folder_size(&folder), free: platform::free_space(&folder) };
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| {
                    app.storage = usage;
                    app.storage_busy = false;
                    app.push_storage();
                })
            });
        });
    }

    #[cfg(feature = "desktop")]
    fn island_placement(&self) -> island::Placement {
        island::Placement {
            preset: self.settings.island_position,
            custom: self.settings.island_custom.filter(|_| self.settings.island_movable),
        }
    }

    fn setting_bool(&mut self, key: &str, value: bool) {
        if self.mail_setting(key, value) {
            self.persist_soon();
            return self.push_mail_settings();
        }
        match key {
            "background" => {
                self.settings.background = value;
                #[cfg(feature = "desktop")]
                self.update_tray();
            }
            "island" => self.settings.island = value,
            "voice" => {
                #[cfg(feature = "voice")]
                return self.set_voice(value);
                #[cfg(not(feature = "voice"))]
                {
                    let _ = value;
                    return;
                }
            }
            "voice-duck" => {
                self.settings.voice_duck = value;
                if !value {
                    self.unduck();
                }
            }
            "voice-hotkey" => {
                self.settings.voice_hotkey = value;
                #[cfg(feature = "voice")]
                if self.settings.voice {
                    // Restart it so the shortcut follows.
                    self.assistant = None;
                    self.voice_hotkey = None;
                    self.start_voice();
                }
            }
            "island-hide-idle" => self.settings.island_hide_idle = value,
            "island-movable" => {
                self.settings.island_movable = value;
                // Fixed again: back to the chosen position.
                if !value {
                    self.settings.island_custom = None;
                }
                #[cfg(feature = "desktop")]
                {
                    self.island.set_movable(value);
                    island::place(&self.island, self.island_placement());
                }
            }
            "spin" => self.settings.spin_covers = value,
            "spin-hole" => self.settings.spin_hole = value,
            "windows-accent" => {
                self.settings.windows_accent = value;
                self.apply_accent();
            }
            "performance" => {
                self.settings.performance_mode = value;
                self.apply_accent();
                self.update_spectrum();
            }
            "spectrum" => {
                self.settings.spectrum = value;
                self.update_spectrum();
            }
            "spectrum-soft" => self.settings.spectrum_soft = value,
            "spin-big" => self.settings.spin_big = value,
            "orbit" => {
                self.settings.orbit = value;
                self.update_spectrum();
            }
            "big-cover" => self.settings.big_hide_cover = !value,
            "visualizer-soft" => {
                self.settings.visualizer_soft = value;
                self.update_spectrum();
            }
            "stats" => {
                self.settings.stats = value;
                if !value {
                    // What is playing now is not recorded either.
                    self.listening = None;
                }
                if self.view == View::Stats {
                    self.refresh_stats();
                }
            }
            "island-spectrum" => {
                self.settings.island_spectrum = value;
                self.update_spectrum();
            }
            "adaptive-accent" => {
                self.settings.adaptive_accent = value;
                self.apply_accent();
            }
            "auto-save" => self.settings.auto_save_youtube = value,
            "update-auto" => {
                self.settings.update_auto = value;
                self.push_mail_settings();
            }
            "connect-enabled" => self.connect_host(value),
            "connect-usb" => {
                self.settings.connect_usb = value;
                self.sync_connect_server();
            }
            "bit-perfect" => {
                self.settings.bit_perfect = value;
                self.engine.send(Command::BitPerfect(value));
                self.notify(if value {
                    "Modo Bit-Perfect activado (bypass directo cuando los efectos están apagados)".into()
                } else {
                    "Modo Bit-Perfect desactivado".into()
                });
            }
            "sound-per-output" => {
                self.settings.sound_per_output = value;
                self.settings.last_output.clear();
                self.check_output();
            }
            "skip-talk" => {
                self.settings.skip_talk = value;
                if let Some(track) = self.index.and_then(|i| self.queue.get(i)).cloned() {
                    self.ask_skip_parts(&track);
                }
            }
            "open-online" => {
                self.settings.open_online = value;
                self.persist_soon();
            }
            "opus" => {
                self.settings.prefer_opus = value;
                // Queued YouTube tracks switch format too, starting with the next one.
                for track in &mut self.queue {
                    if let Source::YouTube { prefer_opus, .. } = &mut track.source {
                        *prefer_opus = value;
                    }
                }
                if let Some(current) = self.index {
                    self.preload_after(current);
                }
                self.render();
            }
            _ => return,
        }
        #[cfg(feature = "desktop")]
        self.update_island();
        self.push_settings();
        self.persist_soon();
    }

    fn setting_int(&mut self, key: &str, value: i32) {
        if key == "notices-from" || key == "notices-to" {
            let hour = value.clamp(0, 23);
            *(if key == "notices-from" { &mut self.settings.notices_from } else { &mut self.settings.notices_to }) = hour;
            self.persist_soon();
            return self.push_mail_settings();
        }
        if key == "cache-limit" {
            self.settings.cache_limit = value;
            youtube::set_cache_limit(limit_bytes(value));
            self.persist_soon();
            self.push_settings();
            self.refresh_storage();
            return;
        }
        if key == "save-limit" {
            self.settings.save_limit = value;
            self.persist_soon();
            self.push_settings();
            return;
        }
        if key == "save-format" {
            self.settings.save_format = value.clamp(0, 2);
            self.persist_soon();
            return;
        }
        if key == "voice-mic" {
            #[cfg(feature = "voice")]
            {
                let microphones = voice::microphones();
                self.settings.voice_mic = if value <= 0 { String::new() } else { microphones.get(value as usize - 1).cloned().unwrap_or_default() };
                self.persist_soon();
                if self.settings.voice {
                    self.assistant = None;
                    self.voice_hotkey = None;
                    self.start_voice();
                }
            }
            return;
        }
        if key == "big-layout" || key == "big-lyrics-layout" {
            if key == "big-layout" {
                self.settings.big_layout = value.clamp(0, 1);
            } else {
                self.settings.big_lyrics_layout = value.clamp(0, 1);
            }
            self.persist_soon();
            self.push_settings();
            return;
        }
        if key == "start-music" {
            self.settings.start_music = value.clamp(0, 2);
            self.persist_soon();
            self.push_settings();
            return;
        }
        if key == "big-rest" {
            self.settings.big_hide_controls = value >= 1;
            self.settings.big_hide_all = value >= 2;
            self.persist_soon();
            self.push_settings();
            return;
        }
        if key == "visualizer" {
            // `value` is the position in the list (which leaves Órbita out on phones).
            self.settings.visualizer = visual::setting_from_choice(value.clamp(0, visual::choices() as i32 - 1) as usize) as i32;
            self.persist_soon();
            self.push_settings();
            self.update_spectrum();
            return;
        }
        if key == "island-position" {
            self.settings.island_position = value;
            // Choosing a position replaces wherever it was dragged to.
            self.settings.island_custom = None;
            #[cfg(feature = "desktop")]
            island::place(&self.island, self.island_placement());
            self.persist_soon();
            return;
        }
        if key == "output-device" {
            let chosen = if value <= 0 {
                None
            } else {
                self.output_device_ids.get((value - 1) as usize).cloned()
            };
            self.settings.output_device = chosen.clone().unwrap_or_default();
            self.engine.send(Command::Device(chosen.clone()));
            self.check_output();
            self.persist_soon();
            self.push_settings();
            let label = chosen.unwrap_or_else(|| "Predeterminado del sistema".into());
            self.notify(format!("Salida de audio: {label}"));
        }
    }

    fn setting_float(&mut self, key: &str, value: f32) {
        if key == "crossfade" && value != self.settings.crossfade {
            self.settings.crossfade = value;
            self.engine.send(Command::Crossfade(Duration::from_secs_f32(value)));
            self.persist_soon();
        }
    }

    // ---- YouTube Music account -------------------------------------------------------------

    fn ytm_push(&self) {
        let Some(ui) = self.ui() else { return };
        ui.set_ytm_connected(self.ytm_connected);
        ui.set_ytm_busy(self.ytm_busy);
        let linked = self.playlists.iter().filter(|p| p.origin.is_some()).count();
        let status = if self.ytm_busy {
            if self.ytm_connected { "Sincronizando tus listas…".to_string() } else { "Esperando a que inicies sesión en Google…".to_string() }
        } else if !self.ytm_connected {
            self.ytm_problem.clone().unwrap_or_default()
        } else if self.settings.ytm_last_sync == 0 {
            "Cuenta conectada".to_string()
        } else {
            format!("{} de YouTube Music · {}", count(linked, "lista", "listas"), ago(unix_now().saturating_sub(self.settings.ytm_last_sync)))
        };
        let rows: Vec<YtmList> = self
            .settings
            .ytm_lists
            .iter()
            .map(|l| YtmList {
                id: l.id.clone().into(),
                name: l.name.clone().into(),
                detail: if l.music {
                    count(l.count, "canción", "canciones")
                } else {
                    format!("{} · parece de vídeos", count(l.count, "vídeo", "vídeos"))
                }
                .into(),
                on: !self.settings.ytm_hidden.contains(&l.id),
            })
            .collect();
        ui.set_ytm_lists(ModelRc::new(VecModel::from(if self.ytm_connected { rows } else { Vec::new() })));
        let status = match self.ytm_problem.as_deref().filter(|_| !self.ytm_busy && self.ytm_connected) {
            Some(problem) => format!("{status}\nNo se pudo leer: {problem}"),
            None => status,
        };
        ui.set_ytm_status(status.into());
    }

    /// Opens Google's sign-in page (a window on Windows, a page on Android).
    fn ytm_connect(&mut self) {
        if self.ytm_busy {
            return;
        }
        self.ytm_busy = true;
        self.ytm_push();
        #[cfg(all(windows, feature = "desktop"))]
        std::thread::spawn(|| {
            let result = google_login::sign_in();
            let _ = slint::invoke_from_event_loop(move || with_app(|app| app.ytm_signed_in(result)));
        });
        #[cfg(target_os = "android")]
        android::start_google_sign_in();
        #[cfg(not(any(all(windows, feature = "desktop"), target_os = "android")))]
        self.ytm_signed_in(Err("Aquí no se puede iniciar sesión".into()));
    }

    /// The sign-in finished: `Some(cookie)` signed in, `None` cancelled.
    fn ytm_signed_in(&mut self, result: Result<Option<String>, String>) {
        match result {
            Ok(Some(cookie)) => ytm::connect(cookie, |result| {
                let _ = slint::invoke_from_event_loop(move || with_app(|app| app.ytm_connected_done(result)));
            }),
            Ok(None) => self.ytm_not_connected("No se completó el inicio de sesión. Al terminar con Google, esa ventana se cierra sola: no hace falta cerrarla.".into()),
            Err(error) => self.ytm_not_connected(error),
        }
    }

    /// Says why the account isn't connected, and leaves it written under the button.
    fn ytm_not_connected(&mut self, why: String) {
        self.ytm_busy = false;
        self.ytm_problem = Some(why.clone());
        self.ytm_push();
        self.notify(why);
    }

    fn ytm_connected_done(&mut self, result: Result<(), String>) {
        self.ytm_busy = false;
        match result {
            Ok(()) => {
                self.ytm_connected = true;
                self.ytm_problem = None;
                self.notify("Cuenta de YouTube Music conectada".into());
                self.ytm_sync(true);
            }
            Err(error) => return self.ytm_not_connected(format!("Google inició sesión, pero YouTube Music no aceptó la cuenta: {error}")),
        }
        self.ytm_push();
    }

    fn ytm_disconnect(&mut self) {
        if self.ytm_busy {
            return;
        }
        ytm::disconnect(|result| {
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| {
                    match result {
                        Ok(()) => {
                            app.ytm_connected = false;
                            app.settings.ytm_last_sync = 0;
                            app.persist_soon();
                            app.notify("Cuenta desconectada. Tus listas siguen en Koda".into());
                        }
                        Err(error) => app.notify(error),
                    }
                    app.ytm_push();
                })
            });
        });
    }

    /// The user chose whether one of the account's lists comes into Koda.
    fn ytm_list_toggled(&mut self, id: String, on: bool) {
        let name = self.settings.ytm_lists.iter().find(|l| l.id == id).map(|l| l.name.clone()).unwrap_or_default();
        let origin = playlists::Origin::YouTubeMusic { id: id.clone() };
        if on {
            self.settings.ytm_hidden.retain(|h| *h != id);
            if let Some(list) = self.ytm_cache.iter().find(|l| l.id == id).cloned() {
                let items = list
                    .tracks
                    .into_iter()
                    .map(|t| Item::YouTube { id: t.id, title: t.title, artist: t.artist, album: t.album, duration: t.duration, thumbnail: t.thumbnail })
                    .collect();
                playlists::merge_linked(&mut self.playlists, vec![playlists::LinkedList { origin, name: list.name, items, unavailable: Vec::new() }]);
                self.save_playlists();
                self.notify(format!("«{name}» ya está en tus listas"));
            } else {
                // Not read in this session yet: the next sync brings it.
                self.persist_soon();
                self.ytm_push();
                self.ytm_sync(false);
                return;
            }
        } else {
            if !self.settings.ytm_hidden.contains(&id) {
                self.settings.ytm_hidden.push(id.clone());
            }
            let removed: Vec<u64> = self.playlists.iter().filter(|p| p.origin.as_ref() == Some(&origin)).map(|p| p.id).collect();
            self.playlists.retain(|p| p.origin.as_ref() != Some(&origin));
            self.save_playlists();
            if matches!(self.view, View::Playlist(v) if removed.contains(&v)) {
                self.go(View::Songs);
            }
            self.notify(format!("«{name}» ya no se trae a Koda (sigue en tu cuenta)"));
        }
        self.persist_soon();
        self.ytm_push();
    }

    /// Brings the account's lists and liked songs in (`loud`: say so even when nothing changed).
    fn ytm_sync(&mut self, loud: bool) {
        if self.ytm_busy || !self.ytm_connected {
            return;
        }
        self.ytm_busy = true;
        self.ytm_push();
        ytm::fetch_library(move |result| {
            let _ = slint::invoke_from_event_loop(move || with_app(|app| app.ytm_synced(result, loud)));
        });
    }

    fn ytm_synced(&mut self, result: Result<ytm::Library, String>, loud: bool) {
        self.ytm_busy = false;
        let library = match result {
            Ok(library) => library,
            Err(error) if error == ytm::SIGNED_OUT => {
                self.ytm_connected = false;
                // That session is dead: nothing to keep.
                ytm::disconnect(|_| {});
                return self.ytm_not_connected(error);
            }
            Err(error) => {
                self.ytm_problem = Some(error.trim_start_matches("YouTube Music: ").to_string());
                self.ytm_push();
                self.notify("No se pudieron leer tus listas de YouTube Music".into());
                return;
            }
        };
        self.ytm_problem = (!library.problems.is_empty()).then(|| library.problems.join(" · "));
        let to_items = |tracks: Vec<youtube::YtTrack>| -> Vec<Item> {
            tracks
                .into_iter()
                .map(|t| Item::YouTube { id: t.id, title: t.title, artist: t.artist, album: t.album, duration: t.duration, thumbnail: t.thumbnail })
                .collect()
        };
        // Lists seen for the first time: music comes in, lists of videos wait for the user.
        let known: Vec<String> = self.settings.ytm_lists.iter().map(|l| l.id.clone()).collect();
        for list in library.lists.iter().filter(|l| !l.music && !known.contains(&l.id)) {
            if !self.settings.ytm_hidden.contains(&list.id) {
                self.settings.ytm_hidden.push(list.id.clone());
            }
        }
        let mut infos = Vec::new();
        if let Some(liked) = &library.liked {
            infos.push(YtmListInfo { id: ytm::LIKED_ID.into(), name: "Me gusta".into(), count: liked.len(), music: true });
        } else if let Some(old) = self.settings.ytm_lists.iter().find(|l| l.id == ytm::LIKED_ID) {
            infos.push(old.clone());
        }
        if !library.lists_read {
            infos.extend(self.settings.ytm_lists.iter().filter(|l| l.id != ytm::LIKED_ID).cloned());
        }
        infos.extend(library.lists.iter().map(|l| YtmListInfo { id: l.id.clone(), name: l.name.clone(), count: l.tracks.len(), music: l.music }));
        self.settings.ytm_lists = infos;
        self.ytm_cache = library.lists.clone();
        if let Some(liked) = &library.liked {
            self.ytm_cache.push(ytm::RemoteList {
                id: ytm::LIKED_ID.into(),
                name: "Me gusta en YouTube Music".into(),
                thumbnail: None,
                tracks: liked.clone(),
                music: true,
            });
        }
        let mut linked = Vec::new();
        if let Some(liked) = library.liked.filter(|l| !l.is_empty()) {
            if !self.settings.ytm_hidden.iter().any(|h| h == ytm::LIKED_ID) {
                linked.push(playlists::LinkedList {
                    origin: playlists::Origin::YouTubeMusic { id: ytm::LIKED_ID.into() },
                    name: "Me gusta en YouTube Music".into(),
                    items: to_items(liked),
                    unavailable: Vec::new(),
                });
            }
        }
        for list in library.lists.into_iter().filter(|l| !self.settings.ytm_hidden.contains(&l.id)) {
            linked.push(playlists::LinkedList {
                origin: playlists::Origin::YouTubeMusic { id: list.id },
                name: list.name,
                items: to_items(list.tracks),
                unavailable: Vec::new(),
            });
        }
        // YouTube Music leaves songs it took down out of what it lists. Ask which of the missing
        // ones are gone (they stay, marked) and which the user removed (they leave).
        const MAX_CHECKS: usize = 120;
        let mut unknown: Vec<String> = Vec::new();
        for list in &linked {
            if let Some(ours) = self.playlists.iter().find(|p| p.origin.as_ref() == Some(&list.origin)) {
                unknown.extend(playlists::missing_ids(&ours.items, &list.items).into_iter().filter(|id| !ours.unavailable.contains(id)));
            }
        }
        unknown.sort_unstable();
        unknown.dedup();
        unknown.truncate(MAX_CHECKS);
        if unknown.is_empty() {
            return self.ytm_merge(linked, HashMap::new(), loud);
        }
        self.ytm_busy = true;
        self.ytm_push();
        ytm::check_gone(unknown, move |checked| {
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| {
                    app.ytm_busy = false;
                    app.ytm_merge(linked, checked.unwrap_or_default(), loud);
                })
            });
        });
    }

    /// Puts the account's lists in Koda. `gone`: what `ytm::check_gone` found about missing songs;
    /// one it couldn't check stays, and is asked about again on the next sync.
    fn ytm_merge(&mut self, mut linked: Vec<playlists::LinkedList>, gone: HashMap<String, bool>, loud: bool) {
        for list in &mut linked {
            if let Some(ours) = self.playlists.iter().find(|p| p.origin.as_ref() == Some(&list.origin)) {
                let missing = playlists::missing_ids(&ours.items, &list.items);
                list.unavailable = missing.into_iter().filter(|id| ours.unavailable.contains(id) || gone.get(id) == Some(&true)).collect();
                list.items = playlists::with_kept(&ours.items, std::mem::take(&mut list.items), |id| gone.get(id) != Some(&false));
            }
        }
        let changes = playlists::merge_linked(&mut self.playlists, linked);
        self.settings.ytm_last_sync = unix_now();
        self.persist_soon();
        self.save_playlists();
        if matches!(self.view, View::Playlist(_)) {
            self.render();
        }
        self.ytm_push();
        let message = match (changes.added, changes.updated) {
            (0, 0) if loud => Some("Tus listas de YouTube Music ya estaban al día".to_string()),
            (0, 0) => None,
            (added, 0) => Some(format!("YouTube Music: {}", count(added, "lista nueva", "listas nuevas"))),
            (0, updated) => Some(format!("YouTube Music: {}", count(updated, "lista actualizada", "listas actualizadas"))),
            (added, updated) => Some(format!(
                "YouTube Music: {} y {}",
                count(added, "lista nueva", "listas nuevas"),
                count(updated, "actualizada", "actualizadas")
            )),
        };
        if let Some(message) = message {
            self.notify(message);
        }
    }

    // ---- auto-updates ----------------------------------------------------------------------

    fn check_updates(&mut self, silent: bool) {
        if self.update_busy {
            return;
        }
        self.update_busy = true;
        self.update_manual = !silent;
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        self.settings.update_last_check = now;
        self.persist_soon();
        if !silent {
            if let Some(ui) = self.ui() {
                ui.set_update_state(1);
                ui.set_update_error("".into());
            }
        }
        let skipped = if silent { self.settings.update_skipped.clone() } else { String::new() };
        update::check_async(silent, skipped, |event| {
            let _ = slint::invoke_from_event_loop(move || with_app(|app| app.on_update_event(event)));
        });
    }

    fn download_update(&mut self) {
        if self.update_busy {
            return;
        }
        let Some(info) = self.update_info.clone() else { return };
        self.update_busy = true;
        if let Some(ui) = self.ui() {
            ui.set_update_state(3);
            ui.set_update_progress(0.0);
            ui.set_update_error("".into());
        }
        update::download_and_stage_async(info, |event| {
            let _ = slint::invoke_from_event_loop(move || with_app(|app| app.on_update_event(event)));
        });
    }

    fn install_update(&mut self) {
        let Some((version, staged)) = self.update_staged.clone() else { return };
        self.settings.save();
        #[cfg(not(target_os = "android"))]
        {
            #[cfg(feature = "voice")]
            {
                self.assistant = None;
                self.voice_hotkey = None;
            }
            self.end_listen(true);
            self.engine.send(Command::Stop);
        }
        match update::apply_and_restart(&staged, &version) {
            Ok(()) => {
                #[cfg(not(target_os = "android"))]
                let _ = slint::quit_event_loop();
                #[cfg(target_os = "android")]
                self.notify("Abriendo el instalador de Koda...".into());
            }
            Err(error) => {
                if let Some(ui) = self.ui() {
                    ui.set_update_state(5);
                    ui.set_update_error(error.clone().into());
                }
                self.notify(error);
            }
        }
    }

    fn skip_update(&mut self, version: String) {
        self.settings.update_skipped = version;
        self.persist_soon();
        if let Some(ui) = self.ui() {
            ui.set_update_state(0);
        }
    }

    fn on_update_event(&mut self, event: update::Event) {
        match event {
            update::Event::UpToDate => {
                self.update_busy = false;
                if self.update_manual {
                    if let Some(ui) = self.ui() {
                        ui.set_update_state(6);
                        ui.set_update_error("".into());
                    }
                }
            }
            update::Event::Available(info) => {
                self.update_busy = false;
                self.settings.update_skipped.clear();
                self.persist_soon();
                if let Some(ui) = self.ui() {
                    ui.set_update_version(info.version.clone().into());
                    ui.set_update_notes(info.notes.clone().into());
                    ui.set_update_error("".into());
                    ui.set_update_state(2);
                }
                self.mail_version(&info.version, &info.notes);
                self.update_info = Some(info);
            }
            update::Event::Downloading { downloaded, total } => {
                if let Some(ui) = self.ui() {
                    let progress = total.filter(|&t| t > 0).map_or(-1.0, |t| (downloaded as f32 / t as f32).clamp(0.0, 1.0));
                    ui.set_update_progress(progress);
                }
            }
            update::Event::Ready { version, notes, staged } => {
                self.update_busy = false;
                self.update_staged = Some((version.clone(), staged));
                if let Some(ui) = self.ui() {
                    ui.set_update_version(version.into());
                    ui.set_update_notes(notes.into());
                    ui.set_update_progress(1.0);
                    ui.set_update_error("".into());
                    ui.set_update_state(4);
                }
            }
            update::Event::Error(error) => {
                self.update_busy = false;
                if let Some(ui) = self.ui() {
                    ui.set_update_state(5);
                    ui.set_update_error(error.clone().into());
                }
                self.notify(error);
            }
        }
    }

    #[cfg(feature = "desktop")]
    fn update_island(&self) {
        let visible = self.settings.island && !self.mini_open && !self.big_picture && !(self.settings.island_hide_idle && self.index.is_none());
        if visible {
            if self.island.window().is_visible() {
                return self.tray.set_island_on(self.settings.island);
            }
            let _ = self.island.show();
            island::place(&self.island, self.island_placement());
            // The window toolkit finishes showing the window on its next turn and rewrites the
            // window style then; apply ours (and the position, now with the final DPI) after it.
            Timer::single_shot(Duration::from_millis(60), || {
                with_app(|app| {
                    island::make_overlay(&app.island);
                    island::place(&app.island, app.island_placement());
                })
            });
        } else {
            let _ = self.island.hide();
        }
        self.tray.set_island_on(self.settings.island);
    }

    /// The accent: the brand aqua, or the playing cover's most vivid colour when enabled.
    fn apply_accent(&self) {
        let chosen = parse_hex(&self.settings.accent_color).unwrap_or((0x2d, 0xd4, 0xbf));
        let base = art::readable(if self.settings.windows_accent { platform::windows_accent().unwrap_or(chosen) } else { chosen });
        let cover_colour = || {
            // Remote control: the cover of what plays on the PC, not the phone's own song.
            let image = if self.connect_remote_active {
                match &self.connect_cover_url {
                    Some(url) => self.art.get(&format!("remote:{url}"))?.clone()?,
                    None => self.connect_cover_image.clone()?,
                }
            } else {
                let track = self.index.and_then(|i| self.queue.get(i))?;
                self.art.get(&track.art_key)?.clone()?
            };
            let pixels = image.to_rgba8()?;
            art::vibrant_color(pixels.as_bytes())
        };
        let adaptive = self.settings.adaptive_accent && !self.settings.performance_mode;
        let target = if adaptive { cover_colour().unwrap_or(base) } else { base };
        self.fade_accent_to(target);
    }

    /// Blends the accent to `target` over `Motion.crossfade` (700 ms) instead of switching:
    /// a new song's colour flows in with its cover. Instant the first time and in performance mode.
    fn fade_accent_to(&self, target: (u8, u8, u8)) {
        if self.accent_to.get() == Some(target) {
            return;
        }
        self.accent_to.set(Some(target));
        let Some(from) = self.accent_now.get().filter(|_| !self.settings.performance_mode) else {
            self.accent_timer.stop();
            return self.show_accent(target, true);
        };
        let start = std::time::Instant::now();
        self.accent_timer.start(TimerMode::Repeated, Duration::from_millis(16), move || {
            with_app(|app| {
                let t = (start.elapsed().as_secs_f32() / 0.7).min(1.0);
                // Ease in-out: no jump at either end.
                let eased = t * t * (3.0 - 2.0 * t);
                let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * eased).round() as u8;
                let colour = (mix(from.0, target.0), mix(from.1, target.1), mix(from.2, target.2));
                app.show_accent(colour, t >= 1.0);
                if t >= 1.0 {
                    app.accent_timer.stop();
                }
            })
        });
    }

    /// Puts an accent on screen in every window; `settled` also redraws the window and tray icons.
    fn show_accent(&self, (r, g, b): (u8, u8, u8), settled: bool) {
        self.accent_now.set(Some((r, g, b)));
        let accent = slint::Color::from_rgb_u8(r, g, b);
        let luminance = (0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32) / 255.0;
        let on_accent = if luminance > 0.5 {
            slint::Color::from_rgb_u8(0x0b, 0x0b, 0x0d)
        } else {
            slint::Color::from_rgb_u8(0xff, 0xff, 0xff)
        };
        if let Some(ui) = self.ui() {
            ui.global::<Theme>().set_accent(accent);
            ui.global::<Theme>().set_on_accent(on_accent);
            // Window and tray icons in the same colour, redrawn only when it changes.
            #[cfg(feature = "desktop")]
            if settled && self.brand_accent.replace(Some((r, g, b))) != Some((r, g, b)) {
                let pixels = brand::icon((r, g, b), 64);
                // Straight to winit: Slint only re-sends a window icon whose cache key changed,
                // and generated images have none, so after the first change it kept the old one.
                {
                    use slint::winit_030::{winit, WinitWindowAccessor};
                    let rgba = pixels.as_bytes().to_vec();
                    let _ = ui.window().with_winit_window(|window: &winit::window::Window| {
                        window.set_window_icon(winit::window::Icon::from_rgba(rgba, 64, 64).ok());
                    });
                }
                self.tray.set_app_icon(Image::from_rgba8(pixels));
            }
            #[cfg(not(feature = "desktop"))]
            let _ = settled;
        }
        #[cfg(feature = "desktop")]
        {
            self.island.global::<Theme>().set_accent(accent);
            self.island.global::<Theme>().set_on_accent(on_accent);
            self.mini.global::<Theme>().set_accent(accent);
            self.mini.global::<Theme>().set_on_accent(on_accent);
        }
    }

    fn set_app_color(&mut self, rgb: (u8, u8, u8)) {
        self.settings.accent_color = to_hex(rgb);
        self.persist_soon();
        self.push_settings();
        self.apply_accent();
    }

    #[cfg(feature = "desktop")]
    fn update_tray(&self) {
        if self.settings.background {
            let _ = self.tray.show();
        } else {
            let _ = self.tray.hide();
        }
    }

    fn show_main(&mut self) {
        #[cfg(feature = "desktop")]
        if self.mini_open {
            return self.close_mini();
        }
        if let Some(ui) = self.ui() {
            let _ = ui.show();
            ui.window().set_minimized(false);
        }
        self.update_spectrum();
        self.render();
        self.render_queue();
    }

    /// Releases decoded UI cover textures and sleeps FFT/shader timers when Koda moves to
    /// background (Android `onStop` / `onTrimMemory(level >= 20)` or Windows close-to-tray),
    /// shrinking background RAM by tens of megabytes while keeping audio playback uninterrupted.
    fn trim_memory(&mut self, level: i32) {
        // Ignore Android `TRIM_MEMORY_RUNNING_*` (5, 10, 15) hints fired while UI is actively visible.
        if level < 20 {
            return;
        }
        self.in_front = false;
        // Whatever was just sent has time to leave.
        #[cfg(target_os = "android")]
        Timer::single_shot(Duration::from_secs(60), || {
            with_app(|app| {
                if !app.in_front && !app.playing {
                    app.pals_rest();
                }
            })
        });
        let keep_local = self
            .index
            .and_then(|i| self.queue.get(i))
            .map(|t| t.art_key.clone());
        let keep_remote = self.connect_cover_url.as_ref().map(|u| format!("remote:{u}"));
        let mut preserved = Vec::new();
        for key in [keep_local, keep_remote].into_iter().flatten() {
            if let Some(val) = self.art.remove(&key) {
                preserved.push((key, val));
            }
        }
        self.art.clear();
        self.art_lru.clear();
        self.art_requested.clear();
        for (k, v) in preserved {
            if v.is_some() {
                self.art_lru.push_back(k.clone());
            }
            self.art_requested.insert(k.clone());
            self.art.insert(k, v);
        }
        self.large_art_for = None;
        #[cfg(target_os = "android")]
        {
            self.analyser = None;
            self.spectrum_timer.stop();
        }
        #[cfg(not(target_os = "android"))]
        if !self.big_picture {
            self.update_spectrum();
        }
    }

    #[allow(dead_code)]
    fn on_foreground(&mut self) {
        self.in_front = true;
        #[cfg(target_os = "android")]
        self.phone_settings();
        self.host_used();
        // What could not be looked for while nobody saw Koda.
        Timer::single_shot(Duration::from_secs(5), || with_app(App::mail_tick));
        self.pals_connect();
        self.update_spectrum();
        if self.big_picture && self.large_art_for.is_none() {
            self.load_large_art();
        }
        if self.art_lru.len() <= 2 {
            self.render();
            if !self.connect_remote_active {
                self.render_queue();
            }
        }
    }

    /// On a phone the queue, the effects, «Más» and Big Picture cover the whole screen: a new page
    /// (e.g. «Ir al álbum» from the queue) would open hidden under them, so they close first.
    /// On desktop they are side panels and stay.
    fn uncover(&mut self) {
        let Some(ui) = self.ui() else { return };
        if !ui.get_touch() {
            return;
        }
        ui.set_queue_open(false);
        ui.set_effects_open(false);
        ui.set_mail_open(false);
        ui.set_friends_open(false);
        ui.set_more_open(false);
        ui.set_link_open(false);
        if self.big_picture {
            self.set_big_picture(false);
        }
    }

    /// Android's Back button. Whatever covers the page closes first: a new screen of that kind has
    /// to be here too, or Back leaves Koda with it open.
    fn system_back(&mut self) -> bool {
        if self.start_on() {
            return self.start_back();
        }
        if self.recap.is_some() {
            self.close_recap();
            return true;
        }
        if let Some(ui) = self.ui() {
            if ui.global::<Hear>().get_state() != 0 {
                self.recognize_close();
                return true;
            }
        }
        // A panel opened from Big Picture shows over it: Back closes the panel first.
        if let Some(ui) = self.ui() {
            if ui.global::<Commons>().get_open() {
                ui.global::<Commons>().set_open(false);
                return true;
            }
            if ui.global::<Lists>().get_open() {
                ui.global::<Lists>().set_open(false);
                return true;
            }
            if ui.global::<Pals>().get_giving() {
                ui.global::<Pals>().set_giving(false);
                return true;
            }
            if ui.global::<Pals>().get_replying() || ui.global::<Live>().get_writing() {
                ui.global::<Pals>().set_replying(false);
                ui.global::<Live>().set_writing(false);
                return true;
            }
            if ui.get_tools_open() {
                ui.set_tools_open(false);
                return true;
            }
            if ui.get_link_open() {
                match ui.get_link_step() {
                    0 => ui.set_link_open(false),
                    2 => ui.set_link_step(1),
                    _ => ui.set_link_step(0),
                }
                return true;
            }
            if self.big_picture && ui.get_effects_open() && ui.get_effects_page() >= 0 {
                ui.set_effects_page(-1);
                return true;
            }
            if self.big_picture && (ui.get_effects_open() || ui.get_queue_open()) {
                ui.set_effects_open(false);
                ui.set_queue_open(false);
                return true;
            }
        }
        if self.big_picture {
            self.set_big_picture(false);
            return true;
        }
        if let Some(ui) = self.ui() {
            if ui.get_more_open() {
                ui.set_more_open(false);
                return true;
            }
            if ui.get_effects_open() {
                if ui.get_effects_page() >= 0 {
                    ui.set_effects_page(-1);
                } else {
                    ui.set_effects_open(false);
                }
                return true;
            }
            if ui.get_mail_open() {
                ui.set_mail_open(false);
                return true;
            }
            if ui.get_friends_open() {
                ui.set_friends_open(false);
                return true;
            }
            if ui.get_queue_open() {
                ui.set_queue_open(false);
                return true;
            }
            if ui.get_lyrics_open() {
                self.lyrics_toggled(false);
                return true;
            }
        }
        // Out of a section of «Ajustes», to the list of them.
        if let Some(ui) = self.ui().filter(|ui| ui.get_settings_inside()) {
            ui.set_settings_tab(-1);
            return true;
        }
        if !self.history.is_empty() {
            self.back();
            return true;
        }
        // Inside one of the music folders, up to the one that holds it.
        if self.view == View::Folders && self.dir.as_ref().is_some_and(|d| self.settings.library_roots.iter().any(|root| d != root && d.starts_with(root))) {
            self.back();
            return true;
        }
        // From any other tab, first to Inicio: only from there does Back leave Koda.
        if self.view != View::Home {
            self.go(View::Home);
            self.history.clear();
            return true;
        }
        false
    }

    /// What the phone's own settings say: the size of the text and whether notices may show.
    #[cfg(target_os = "android")]
    fn phone_settings(&self) {
        if let Some(ui) = self.ui() {
            // Beyond this the rows, whose height is fixed, would cut the text.
            ui.global::<Font>().set_scale(android::text_scale().clamp(0.9, 1.3));
            ui.set_notices_blocked(!android::notices_allowed());
        }
    }

    // ---- Big Picture, spectrum, mini player -------------------------------------------------

    fn set_big_picture(&mut self, on: bool) {
        let Some(ui) = self.ui() else { return };
        let has_remote_track = self.connect_remote_active
            && self
                .last_remote_state
                .as_ref()
                .is_some_and(|st| !st.title.is_empty() || !st.queue.is_empty());
        if on && self.index.is_none() && !has_remote_track {
            return self.notify("Reproduce algo para verlo en pantalla completa".into());
        }
        self.big_picture = on;
        if self.settings.last_big_picture != on {
            self.settings.last_big_picture = on;
            self.persist_soon();
        }
        ui.set_big_picture(on);
        ui.set_panel_from_big(false);
        // In a window it is the simplified view; otherwise it takes the screen.
        #[cfg(feature = "desktop")]
        ui.window().set_fullscreen(on && !self.settings.big_windowed);
        if on {
            self.load_large_art();
            self.push_up_next();
            if !self.connect_remote_active {
                self.ensure_lyrics();
            }
        }
        #[cfg(feature = "desktop")]
        self.update_island();
        self.update_spectrum();
    }

    /// Full-size cover and backdrop of the current track, decoded on a worker thread.
    fn load_large_art(&mut self) {
        let (art_key, art_source) = if self.connect_remote_active {
            if let (None, Some(key), Some(jpeg)) =
                (&self.connect_cover_url, self.connect_cover_key.clone(), self.connect_cover_jpeg.clone())
            {
                let key = format!("remote-file:{key}");
                if self.large_art_for.as_deref() == Some(key.as_str()) {
                    return;
                }
                self.large_art_for = Some(key.clone());
                std::thread::spawn(move || {
                    let large = art::large_from_bytes(&jpeg);
                    let _ = slint::invoke_from_event_loop(move || {
                        with_app(|app| {
                            if app.large_art_for.as_deref() == Some(key.as_str()) {
                                app.show_large_art(large);
                            }
                        })
                    });
                });
                return;
            }
            let Some(url) = self.connect_cover_url.clone().filter(|u| u.starts_with("https://")) else {
                if let Some(ui) = self.ui() {
                    ui.set_has_big_cover(false);
                    ui.set_has_backdrop(false);
                }
                return;
            };
            (format!("remote:{url}"), ArtSource::Url(url))
        } else {
            let Some(track) = self.index.and_then(|i| self.queue.get(i)).cloned() else { return };
            (track.art_key, track.art)
        };
        if self.large_art_for.as_deref() == Some(art_key.as_str()) {
            // Already loaded (or on its way, and then it reaches the mini player by itself).
            #[cfg(feature = "desktop")]
            if let Some(ui) = self.ui().filter(|ui| ui.get_has_big_cover()) {
                self.mini.set_cover(if ui.get_art_show_a() { ui.get_big_cover_a() } else { ui.get_big_cover_b() });
            }
            return;
        }
        self.large_art_for = Some(art_key.clone());
        let (key, source) = (art_key, art_source);
        std::thread::spawn(move || {
            let large = art::load_large(&source);
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| {
                    // Skipped meanwhile: a newer request owns the view.
                    if app.large_art_for.as_deref() == Some(key.as_str()) {
                        app.show_large_art(large);
                    }
                })
            });
        });
    }

    fn show_large_art(&mut self, large: Option<art::LargeArt>) {
        let Some(ui) = self.ui() else { return };
        ui.set_has_big_cover(large.is_some());
        ui.set_has_backdrop(large.is_some());
        let Some(large) = large else { return };
        let cover = Image::from_rgba8(large.cover);
        // The mini player is cover-sized too: the list thumbnail would look soft.
        #[cfg(feature = "desktop")]
        {
            self.mini.set_cover(cover.clone());
            self.mini.set_has_cover(true);
        }
        // Into the hidden layer, then flip: Big Picture cross-fades to it.
        let backdrop = Image::from_rgba8(large.backdrop);
        if ui.get_art_show_a() {
            ui.set_big_cover_b(cover);
            ui.set_backdrop_b(backdrop);
        } else {
            ui.set_big_cover_a(cover);
            ui.set_backdrop_a(backdrop);
        }
        ui.set_art_show_a(!ui.get_art_show_a());
    }

    /// Runs the audio capture only while the bars are on screen.
    fn update_spectrum(&mut self) {
        let on = self.settings.spectrum && !self.settings.performance_mode;
        #[cfg(feature = "desktop")]
        let in_island = on && self.settings.island_spectrum;
        #[cfg(not(feature = "desktop"))]
        let in_island = false;
        if let Some(ui) = self.ui() {
            ui.set_show_spectrum(on && self.big_picture);
        }
        #[cfg(feature = "desktop")]
        self.island.set_show_spectrum(in_island);
        let kind = self.visual_kind();
        if let Some(ui) = self.ui() {
            ui.set_scene_on(kind != visual::NONE);
        }
        if kind == visual::NONE {
            SCENE.with(|s| s.borrow_mut().frame = None);
        }
        #[cfg(feature = "desktop")]
        let island_open = self.island.get_open();
        #[cfg(not(feature = "desktop"))]
        let island_open = false;
        let wanted = (on && self.big_picture) || kind > 0 || (in_island && island_open);
        if !wanted {
            if let Some(analyser) = self.analyser.take() {
                // Closing the capture waits for its thread: not on the UI thread.
                std::thread::spawn(move || drop(analyser));
            }
            self.spectrum_timer.stop();
            self.spectrum_levels = [0.0; spectrum::BANDS];
            self.spectrum_frame_levels();
            return;
        }
        if self.analyser.is_some() || self.analyser_starting {
            return;
        }
        // Opening the audio device takes a moment: on a worker, so hovering the island stays smooth.
        self.analyser_starting = true;
        std::thread::spawn(|| {
            let started = spectrum::Spectrum::start();
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| {
                    app.analyser_starting = false;
                    match started {
                        Ok(analyser) => {
                            app.analyser = Some(analyser);
                            app.spectrum_timer.start(TimerMode::Repeated, Duration::from_millis(16), || with_app(App::spectrum_frame));
                            // Still wanted? (the island may have closed meanwhile)
                            app.update_spectrum();
                        }
                        Err(error) => {
                            if let Some(ui) = app.ui() {
                                ui.set_show_spectrum(false);
                            }
                            #[cfg(feature = "desktop")]
                            app.island.set_show_spectrum(false);
                            #[cfg(target_os = "android")]
                            if error == android::PERMISSION_NEEDED {
                                return app.notify(error);
                            }
                            if cfg!(any(feature = "visualizer", target_os = "android")) {
                                app.notify(format!("No se pudo leer el audio para el espectro: {error}"));
                            }
                        }
                    }
                })
            });
        });
    }

    fn spectrum_frame(&mut self) {
        let Some(analyser) = &self.analyser else { return };
        // Loopback hears every app: while Koda is paused, the bars rest instead of following,
        // say, a video in the browser.
        let snapshot = if self.playing { analyser.snapshot() } else { spectrum::Snapshot::SILENT };
        spectrum::ease(&mut self.spectrum_levels, &snapshot.levels);
        self.spectrum_frame_levels();
        let pulse = self.beat.step(&self.spectrum_levels);
        if let Some(ui) = self.ui() {
            ui.set_viz_bass(pulse.bass);
            ui.set_viz_energy(pulse.energy);
            ui.set_viz_kick(pulse.kick);
            ui.set_viz_phase(pulse.phase);
        }
        self.visual_frame(&snapshot, pulse);
    }

    /// The visualizer setting while Big Picture shows it (`visual::NONE` otherwise).
    fn visual_kind(&self) -> usize {
        if !self.big_picture || self.settings.performance_mode {
            return visual::NONE;
        }
        let setting = (self.settings.visualizer.max(0) as usize).min(visual::count() - 1);
        if visual::shown(setting) { setting } else { visual::NONE }
    }

    /// Prepares the next scene frame (drawn on the GPU just before the window paints).
    fn visual_frame(&mut self, snapshot: &spectrum::Snapshot, pulse: spectrum::Pulse) {
        let kind = self.visual_kind();
        if kind == visual::NONE {
            return;
        }
        let now = std::time::Instant::now();
        let dt = now.duration_since(self.scene_last).as_secs_f32().min(0.1);
        self.scene_last = now;
        let shot = self.director.step(kind, dt, pulse);

        // Colours from the cover (read once per cover), eased so a new song's colours flow in.
        let art_key = self.index.and_then(|i| self.queue.get(i)).map(|t| t.art_key.clone());
        if art_key != self.scene_palette_for {
            let pixels = art_key.as_ref().and_then(|k| self.art.get(k)).and_then(|i| i.as_ref()).and_then(|i| i.to_rgba8());
            if let Some(pixels) = pixels {
                self.scene_cover = art::palette(pixels.as_bytes());
                self.scene_palette_for = art_key;
            }
        }
        let accent = self.accent_now.get().unwrap_or((0x2d, 0xd4, 0xbf));
        let target = scenes::palette(&self.scene_cover, accent);
        for (colour, goal) in self.scene_palette.iter_mut().zip(target) {
            for (c, g) in colour.iter_mut().zip(goal) {
                *c += (g - *c) * (dt * 2.5).min(1.0);
            }
        }

        let bands = &self.spectrum_levels;
        let mean = |range: std::ops::Range<usize>| bands[range.clone()].iter().sum::<f32>() / range.len() as f32;
        scenes::fill_data(&mut self.scene_data, bands, &snapshot.wave);
        let frame = scenes::Frame {
            scene: shot.scene,
            previous: shot.previous.map(|(scene, _)| scene),
            time: self.scene_clock.elapsed().as_secs_f32() % 3600.0,
            travel: {
                self.scene_travel = (self.scene_travel + dt * (0.5 + 0.8 * pulse.energy)) % 3600.0;
                self.scene_travel
            },
            bass: pulse.bass,
            mid: mean(8..20),
            high: mean(24..spectrum::BANDS),
            energy: pulse.energy,
            kick: pulse.kick,
            soft: self.settings.visualizer_soft,
            colours: self.scene_palette,
            accent: [accent.0 as f32 / 255.0, accent.1 as f32 / 255.0, accent.2 as f32 / 255.0],
            data: self.scene_data.clone(),
        };
        SCENE.with(|s| s.borrow_mut().frame = Some(frame));
        if let Some(ui) = self.ui() {
            ui.set_scene_fading(shot.previous.is_some());
            ui.set_scene_mix(shot.previous.map_or(1.0, |(_, mix)| mix));
            ui.window().request_redraw();
        }
    }

    fn spectrum_frame_levels(&mut self) {
        // Mirrored: lows in the middle, highs at both edges.
        let bands = spectrum::BANDS;
        for row in 0..2 * bands {
            let band = if row < bands { bands - 1 - row } else { row - bands };
            let level = (self.spectrum_levels[band] * 100.0).round() / 100.0;
            if self.spectrum_model.row_data(row) != Some(level) {
                self.spectrum_model.set_row_data(row, level);
            }
        }
    }

    /// The next tracks in play order (up to 30, scrollable), for Big Picture.
    fn push_up_next(&self) {
        let Some(ui) = self.ui() else { return };
        if self.connect_remote_active {
            let cur = self
                .last_remote_state
                .as_ref()
                .and_then(|st| st.queue.iter().position(|e| e.playing));
            let total = self.queue_entries.row_count();
            let rows: Vec<Entry> = cur
                .map(|p| (p + 1..(p + 31).min(total)).filter_map(|row| self.queue_entries.row_data(row)).collect())
                .unwrap_or_default();
            ui.set_up_next(ModelRc::new(VecModel::from(rows)));
            return;
        }
        let position = self.index.and_then(|current| self.order.iter().position(|&i| i == current));
        let rows: Vec<Entry> = position
            .map(|p| (p + 1..(p + 31).min(self.order.len())).filter_map(|row| self.queue_entries.row_data(row)).collect())
            .unwrap_or_default();
        ui.set_up_next(ModelRc::new(VecModel::from(rows)));
    }

    fn play_up_next(&mut self, offset: usize) {
        if self.connect_remote_active {
            if let Some(cur) = self
                .last_remote_state
                .as_ref()
                .and_then(|st| st.queue.iter().position(|e| e.playing))
            {
                self.send_remote_cmd(connect::RemoteCmd::QueueActivate(cur + 1 + offset));
            }
            return;
        }
        let position = self.index.and_then(|current| self.order.iter().position(|&i| i == current));
        if let Some(&next) = position.and_then(|p| self.order.get(p + 1 + offset)) {
            self.play_index(next);
        }
    }

    #[cfg(feature = "desktop")]
    fn open_mini(&mut self) {
        if self.mini_open {
            return;
        }
        if self.big_picture {
            self.set_big_picture(false);
        }
        self.mini_open = true;
        self.load_large_art();
        self.mini.set_side(self.settings.mini_side);
        if let Some(ui) = self.ui() {
            self.mini.set_volume(ui.get_volume());
        }
        let _ = self.mini.show();
        mini::place(&self.mini, self.settings.mini_position);
        // Again once the window has its final DPI (see island placement).
        Timer::single_shot(Duration::from_millis(60), || {
            with_app(|app| {
                if app.mini_open {
                    mini::place(&app.mini, app.settings.mini_position);
                }
            })
        });
        if let Some(ui) = self.ui() {
            let _ = ui.hide();
        }
        self.update_island();
    }

    #[cfg(feature = "desktop")]
    fn close_mini(&mut self) {
        if !self.mini_open {
            return;
        }
        self.mini_open = false;
        let _ = self.mini.hide();
        if let Some(ui) = self.ui() {
            let _ = ui.show();
            ui.window().set_minimized(false);
        }
        self.update_island();
    }

    // ---- Windows media controls ------------------------------------------------------------

    #[cfg(any(feature = "desktop", target_os = "android"))]
    fn update_system_media(&mut self) {
        let Some(track) = self.index.and_then(|i| self.queue.get(i)).cloned() else { return };
        let cover = match &track.art {
            ArtSource::Url(url) if !url.is_empty() => Some(url.clone()),
            _ => art::cached_file(&track.art_key).map(|path| {
                #[cfg(target_os = "android")]
                {
                    path.to_string_lossy().into_owned()
                }
                #[cfg(not(target_os = "android"))]
                {
                    format!("file://{}", path.display())
                }
            }),
        };
        #[cfg(feature = "desktop")]
        {
            self.system_media_position = self.position;
            let (playing, position) = (self.playing, self.position);
            if let Some(media) = &mut self.system_media {
                media.now_playing(&track.title, &track.artist, &track.album, cover.as_deref(), track.duration);
                media.playback(playing, position);
            }
        }
        #[cfg(target_os = "android")]
        {
            android::update_media_session(
                &track.title,
                &track.artist,
                &track.album,
                (track.duration.max(0.0) * 1000.0) as i64,
                (self.position.max(0.0) * 1000.0) as i64,
                self.playing,
                cover.as_deref().unwrap_or(""),
            );
        }
    }

    #[cfg(feature = "desktop")]
    fn register_system_media(&mut self, attempts: u32) {
        let Some(ui) = self.ui() else { return };
        match system_media::SystemMedia::new(ui.window(), |action| {
            let _ = slint::invoke_from_event_loop(move || with_app(|app| app.media_action(action)));
        }) {
            Ok(media) => {
                trace!("smtc registered");
                self.system_media = Some(media);
                self.update_system_media();
            }
            Err(error) if attempts > 1 => {
                trace!("smtc not yet: {error}");
                Timer::single_shot(Duration::from_millis(500), move || with_app(|app| app.register_system_media(attempts - 1)));
            }
            Err(error) => trace!("smtc failed: {error}"),
        }
    }

    #[cfg(feature = "desktop")]
    fn media_action(&mut self, action: system_media::Action) {
        use system_media::Action;
        // A key press can arrive twice (hotkey and system media controls): act once.
        let now = std::time::Instant::now();
        let key = format!("{action:?}");
        if self.last_media_action.as_ref().is_some_and(|(last, at)| *last == key && now.duration_since(*at).as_millis() < 300) {
            return;
        }
        self.last_media_action = Some((key, now));
        match action {
            Action::Toggle => self.toggle_play(),
            Action::Play if !self.playing => self.toggle_play(),
            Action::Pause | Action::Stop if self.playing && self.jam_hold() => {}
            Action::Pause | Action::Stop if self.playing => self.engine.send(Command::Pause),
            Action::Play | Action::Pause | Action::Stop => {}
            Action::Next => self.next(),
            Action::Previous => self.previous(),
            Action::SeekTo(seconds) if self.jam_seeks(seconds) => {}
            Action::SeekTo(seconds) => self.engine.send(Command::Seek(seconds)),
            Action::SeekBy(seconds) => {
                let target = (self.position + seconds).clamp(0.0, self.duration.max(0.0));
                if !self.jam_seeks(target) {
                    self.engine.send(Command::Seek(target));
                }
            }
            Action::Raise => self.show_main(),
        }
    }

    // ---- navigation ------------------------------------------------------------------------

    fn go(&mut self, view: View) {
        if view != self.view {
            if let Some(ui) = self.ui() {
                ui.set_playlist_renaming(false);
                ui.set_arranging(false);
            }
            self.shelf_tab = 0;
            self.remember_scroll();
            self.uncover();
        }
        // Opening a page again retries it if it failed before.
        if let Some(key) = view.online_key() {
            self.online_failed.remove(&key);
        }
        if view.is_detail() || view.has_back() {
            if !(self.view.is_detail() || self.view.has_back()) || self.view != view {
                self.history.push(self.view.clone());
            }
        } else {
            self.history.clear();
            // Back to YouTube from an artist or list keeps the search that led there.
            if view.page() != self.view.page() && !(view == View::YouTube && self.view.is_online()) {
                self.search.clear();
            }
        }
        let changed = self.view != view;
        self.view = view;
        self.lists_look();
        self.commons_look();
        self.render();
        if changed {
            self.restore_scroll();
        }
    }

    fn back(&mut self) {
        // From ordering a list, back to the list.
        if let Some(ui) = self.ui().filter(|ui| ui.get_arranging()) {
            return ui.set_arranging(false);
        }
        if let Some(previous) = self.history.pop() {
            self.remember_scroll();
            self.view = previous;
            self.shelf_tab = 0;
            self.render();
            self.restore_scroll();
        } else if self.view == View::Folders {
            let parent = self.dir.as_ref().and_then(|d| d.parent().map(Path::to_path_buf));
            self.open_dir(parent);
        } else if self.view.is_detail() {
            self.go(View::Songs);
        }
    }

    fn open_dir(&mut self, dir: Option<PathBuf>) {
        self.remember_scroll();
        match library::list(dir.as_deref()) {
            Ok(items) => {
                self.dir = dir;
                self.dir_items = items;
                self.settings.last_dir = self.dir.clone();
                self.persist_soon();
                self.scan_folder_tags();
            }
            Err(error) => {
                self.notify(format!("No se puede abrir: {error}"));
                return;
            }
        }
        self.history.clear();
        self.view = View::Folders;
        self.render();
        self.restore_scroll();
    }

    fn group_list(&self, view: &View) -> Vec<index::Group> {
        match view {
            View::Albums | View::Album(_) => index::albums(&self.songs),
            View::Artists | View::Artist(_) => index::artists(&self.songs),
            _ => index::genres(&self.songs),
        }
    }

    fn library_map(&self) -> HashMap<PathBuf, &Song> {
        self.songs.iter().map(|s| (s.path.clone(), s)).collect()
    }

    /// The tracks a library view (album, artist, genre, playlist) contains, in play order.
    fn tracks_of(&self, view: &View) -> Vec<Track> {
        match view {
            View::Album(key) | View::Artist(key) | View::Genre(key) => self
                .group_list(view)
                .into_iter()
                .find(|g| &g.key == key)
                .map(|g| g.songs.iter().map(|&i| Track::from_song(&self.songs[i])).collect())
                .unwrap_or_default(),
            View::Playlist(id) => {
                let library = self.library_map();
                self.playlists
                    .iter()
                    .find(|p| p.id == *id)
                    .map(|p| p.items.iter().map(|item| self.track_for(item, &library)).collect())
                    .unwrap_or_default()
            }
            View::Smart(kind) => {
                let library = self.library_map();
                self.smart_items(*kind).iter().map(|item| self.track_for(item, &library)).collect()
            }
            _ => Vec::new(),
        }
    }

    /// How a song of a list plays here.
    fn track_for(&self, item: &Item, library: &HashMap<PathBuf, &Song>) -> Track {
        // A YouTube song the user already has plays from their file (and shows as saved) instead
        // of being fetched again.
        if let Item::YouTube { id, artist, title, duration, .. } = item {
            if let Some(path) = self.local_copy(id, artist, title, *duration) {
                let mut track = match library.get(&path) {
                    Some(song) => Track::from_song(song),
                    None => {
                        let mut track = Track::from_item(item, self.settings.prefer_opus, library);
                        track.source = Source::File(path);
                        track
                    }
                };
                track.downloaded = true;
                return track;
            }
        }
        let mut track = Track::from_item(item, self.settings.prefer_opus, library);
        // A file the user saved from YouTube shows as saved (✓) too.
        if let Item::Local { path, .. } = item {
            track.downloaded = self.yt_ids.contains_key(path) || self.downloads.values().any(|p| p == path);
        }
        track
    }

    // ---- lists that make themselves --------------------------------------------------------

    fn smart_items(&self, kind: smart::Kind) -> &[Item] {
        self.smart_lists.iter().find(|(k, _)| *k == kind).map_or(&[], |(_, items)| items)
    }

    /// Works them out again off the UI thread, if something was heard or added since.
    fn refresh_smart(&mut self) {
        if !std::mem::take(&mut self.smart_stale) {
            return;
        }
        let library: Vec<(PathBuf, u64, String, Item)> = self
            .songs
            .iter()
            .map(|song| {
                let track = Track::from_song(song);
                (song.path.clone(), song.mtime, self.song_key(&track.source), track.to_item())
            })
            .collect();
        std::thread::spawn(move || {
            let library = library
                .into_iter()
                .map(|(path, changed, key, item)| {
                    // When the file got here: copying a song keeps its old date of change.
                    let created = std::fs::metadata(&path).and_then(|m| m.created()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
                    smart::Owned { key, added: created.map_or(changed, |d| d.as_secs()), item }
                })
                .collect();
            let lists = smart::build(&stats::load(), library, stats::now());
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| {
                    app.smart_lists = lists;
                    if matches!(app.view, View::Playlists | View::Smart(_)) {
                        app.render();
                    }
                })
            });
        });
    }

    /// Keeps one of them as it is now, as a list of the user's.
    fn save_smart(&mut self, kind: smart::Kind) {
        let items = self.smart_items(kind).to_vec();
        if items.is_empty() {
            return;
        }
        let name = kind.name().to_string();
        self.playlists.push(Playlist { community: None, brought: None, shared: None, unavailable: Vec::new(), pinned: None, renamed: false, id: playlists::next_id(&self.playlists), name: name.clone(), items, origin: None });
        self.save_playlists();
        self.notify(format!("Copia de «{name}» guardada en tus listas"));
        self.render();
    }

    /// Rebuilds the visible list or grid for the current view.
    fn render(&mut self) {
        let Some(ui) = self.ui() else { return };
        let (sort_key, sort_desc) = (self.settings.sort_key, self.settings.sort_desc);
        self.tracks.clear();
        self.rows.clear();
        self.card_views.clear();
        let mut cards: Vec<(Card, Option<String>)> = Vec::new();
        let (mut title, mut subtitle, mut status) = (String::new(), String::new(), String::new());
        let (mut empty_title, mut empty_hint) = ("Nada por aquí".to_string(), String::new());
        let mut shelves: Vec<(String, Vec<online::Card>)> = Vec::new();
        let mut header: Option<(String, ArtSource)> = None;
        let mut list_title = String::new();
        let library_empty = self.songs.is_empty();
        if library_empty {
            empty_title = if self.scanning { "Leyendo tu música".into() } else { "Tu biblioteca está vacía".into() };
            empty_hint = "Añade una carpeta con música y se organizará sola por álbum, artista y género.".into();
        }

        match self.view.clone() {
            View::Songs => {
                title = "Canciones".into();
                let needle = self.search.to_lowercase();
                self.tracks = self.songs.iter().filter(|s| s.matches(&needle)).map(Track::from_song).collect();
                sort_tracks(&mut self.tracks, sort_key, sort_desc);
                status = count(self.tracks.len(), "canción", "canciones");
            }
            View::Albums | View::Artists | View::Genres => {
                if self.view == View::Artists && self.search.is_empty() {
                    shelves.push(("Tus artistas".into(), self.followed_cards()));
                }
                let needle = self.search.to_lowercase();
                let round = self.view == View::Artists;
                for group in self.group_list(&self.view).into_iter().filter(|g| {
                    needle.is_empty() || g.title.to_lowercase().contains(&needle) || g.subtitle.to_lowercase().contains(&needle)
                }) {
                    let song = &self.songs[group.cover];
                    let key = song.album_key();
                    let art = self.art_for(&key, &ArtSource::Song(song.path.clone()));
                    cards.push((
                        Card { title: group.title.into(), subtitle: group.subtitle.into(), has_cover: art.is_some(), cover: art.unwrap_or_default(), round, kind: SharedString::new(), on: false },
                        Some(key),
                    ));
                    self.card_views.push(match self.view {
                        View::Albums => View::Album(group.key),
                        View::Artists => View::Artist(group.key),
                        _ => View::Genre(group.key),
                    });
                }
                title = match self.view {
                    View::Albums => "Álbumes",
                    View::Artists => "Artistas",
                    _ => "Géneros",
                }
                .into();
                status = count(cards.len(), "elemento", "elementos");
            }
            View::Album(ref key) | View::Artist(ref key) | View::Genre(ref key) => {
                if let Some(group) = self.group_list(&self.view).into_iter().find(|g| &g.key == key) {
                    title = group.title;
                    subtitle = group.subtitle;
                }
                self.tracks = self.tracks_of(&self.view);
                if self.view.sortable() && sort_key != 0 {
                    sort_tracks(&mut self.tracks, sort_key, sort_desc);
                }
                if let View::Album(_) = self.view {
                    let minutes = 0.0 + self.tracks.iter().map(|t| t.duration).sum::<f64>() / 60.0; // 0.0 +: an empty sum is -0
                    subtitle = format!("{subtitle}  ·  {}  ·  {}", count(self.tracks.len(), "canción", "canciones"), stats::duration(minutes as f64 * 60.0));
                }
            }
            View::Playlist(id) => {
                self.tracks = self.tracks_of(&self.view);
                title = self.playlists.iter().find(|p| p.id == id).map(|p| p.name.clone()).unwrap_or_default();
                let minutes = 0.0 + self.tracks.iter().map(|t| t.duration).sum::<f64>() / 60.0; // 0.0 +: an empty sum is -0
                subtitle = format!("{}  ·  {}", count(self.tracks.len(), "canción", "canciones"), stats::duration(minutes as f64 * 60.0));
                if self.playlists.iter().any(|p| p.id == id && p.origin.is_some()) {
                    subtitle.push_str("  ·  De YouTube Music");
                } else if let Some(from) = self.playlists.iter().find(|p| p.id == id && matches!(p.kind(), "youtube" | "spotify")).and_then(|p| p.kind_name()) {
                    subtitle.push_str(&format!("  ·  Traída de {from}"));
                }
                if let Some(with) = self.list_says(id).or_else(|| self.common_says(id)) {
                    subtitle.push_str(&format!("  ·  {with}"));
                }
                header = self.common_cover(id);
                empty_title = "Esta lista está vacía".into();
                empty_hint = if cfg!(target_os = "android") {
                    "Toca los tres puntos de cualquier canción, del teléfono o de YouTube, y elige «Guardar en una lista»."
                } else {
                    "Haz clic derecho en cualquier canción, local o de YouTube, y elige «Guardar en una lista»."
                }
                .into();
                if let Some((title, hint)) = self.list_void(id).or_else(|| self.common_empty(id)) {
                    (empty_title, empty_hint) = (title, hint);
                }
            }
            View::Smart(kind) => {
                self.refresh_smart();
                self.tracks = self.tracks_of(&self.view);
                title = kind.name().into();
                subtitle = format!("{}  ·  {}", count(self.tracks.len(), "canción", "canciones"), kind.about());
                empty_title = "Todavía no hay canciones aquí".into();
                empty_hint = "Esta lista se llena sola mientras escuchas música.".into();
            }
            View::Playlists => {
                self.refresh_smart();
                title = "Tus listas".into();
                let needle = self.search.to_lowercase();
                let prefer_opus = self.settings.prefer_opus;
                let lists: Vec<(u64, String, usize, &'static str, Option<&'static str>, bool, Option<Track>)> = {
                    let library = self.library_map();
                    self.playlists
                        .iter()
                        .filter(|p| needle.is_empty() || p.name.to_lowercase().contains(&needle))
                        .map(|p| {
                            let first = p.items.first().map(|i| Track::from_item(i, prefer_opus, &library));
                            (p.id, p.name.clone(), p.items.len(), p.kind(), p.kind_name(), p.is_pinned(), first)
                        })
                        .collect()
                };
                for (id, name, songs, kind, from, pinned, first) in lists {
                    let songs = count(songs, "canción", "canciones");
                    let subtitle = from.map_or(songs.clone(), |from| format!("{songs} · {from}"));
                    let (art, key) = match (self.common_cover(id), &first) {
                        (Some((key, source)), _) => (self.art_for(&key, &source), Some(key)),
                        (None, Some(track)) => (self.art_for(&track.art_key, &track.art), Some(track.art_key.clone())),
                        (None, None) => (None, None),
                    };
                    cards.push((
                        Card { title: name.into(), subtitle: subtitle.into(), has_cover: art.is_some(), cover: art.unwrap_or_default(), round: false, kind: kind.into(), on: pinned },
                        key,
                    ));
                    self.card_views.push(View::Playlist(id));
                }
                status = count(cards.len(), "lista", "listas");
            }
            View::Folders => {
                title = match &self.dir {
                    Some(dir) => dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| dir.display().to_string()),
                    None => "Unidades".into(),
                };
                let items = self.dir_items.clone();
                for item in items.iter().filter(|i| i.is_dir) {
                    self.rows.push(Row::Dir(item.path.clone()));
                }
                for item in items.iter().filter(|i| !i.is_dir) {
                    let song = self.folder_meta.get(&item.path).cloned().unwrap_or_else(|| Song { path: item.path.clone(), ..Default::default() });
                    self.tracks.push(Track::from_song(&song));
                }
                if sort_key == 0 && !sort_desc {
                    // Default folder order is the file order (natural sort), like VLC.
                } else {
                    sort_tracks(&mut self.tracks, sort_key, sort_desc);
                }
                let songs = self.tracks.len();
                let folders = self.rows.len();
                self.rows.extend((0..songs).map(Row::Track));
                status = match (folders, songs) {
                    (0, 0) => String::new(),
                    (f, 0) => count(f, "carpeta", "carpetas"),
                    (0, s) => count(s, "canción", "canciones"),
                    (f, s) => format!("{}, {}", count(f, "carpeta", "carpetas"), count(s, "canción", "canciones")),
                };
                empty_title = "Esta carpeta no tiene música".into();
                empty_hint = "Sube un nivel con la flecha o usa Abrir carpeta.".into();
            }
            View::YouTube => {
                title = if self.search.is_empty() { "Buscar".into() } else { format!("«{}»", self.search) };
                let videos = self.yt_on_videos;
                let results = if videos { self.yt_videos.clone() } else { self.yt_results.clone() };
                self.tracks = results.iter().map(|t| self.yt_track(t)).collect();
                empty_title = "Busca en YouTube Music".into();
                empty_hint = "Escribe una canción o artista y pulsa Enter. Se reproduce con VLC, sin anuncios.".into();
                if !self.tracks.is_empty() {
                    status = count(self.tracks.len(), "resultado", "resultados");
                    list_title = if videos { "" } else { "Canciones" }.into();
                } else if !self.search.is_empty() && !self.yt_busy {
                    empty_title = if videos { "No hay vídeos con ese nombre" } else { "YouTube Music no tiene esa canción" }.into();
                    empty_hint = if videos { "Prueba con otras palabras o pega el enlace del vídeo." } else { "Mira en «Vídeos», o pega el enlace de YouTube en el buscador." }.into();
                }
                if !videos {
                    shelves = vec![("Artistas".into(), self.yt_artists.clone()), ("Playlists".into(), self.yt_playlists.clone())];
                }
            }
            View::OnlineArtist(ref id) => match self.artist_pages.get(id).cloned() {
                Some(page) => {
                    title = page.name.clone();
                    subtitle = page.subscribers.map(online::followers).unwrap_or_else(|| "Artista".into());
                    self.tracks = page.tracks.iter().map(|t| self.yt_track(t)).collect();
                    list_title = "Canciones populares".into();
                    header = page.image.clone().map(|url| (format!("u:{url}"), ArtSource::Url(url)));
                    shelves = vec![
                        ("Álbumes y sencillos".into(), page.albums.clone()),
                        ("Playlists".into(), page.playlists.clone()),
                        ("Fans también escuchan".into(), page.similar.clone()),
                    ];
                    // Playlists of the genre this artist has in the user's library.
                    if let Some(genre) = self.genre_of(&page.name) {
                        match self.genre_shelves.get(&genre) {
                            Some(cards) => shelves.push((format!("Más {genre}"), cards.clone())),
                            None => self.fetch_genre(genre),
                        }
                    }
                    empty_title = "Sin canciones populares".into();
                }
                None => self.online_placeholder(&mut empty_title, &mut empty_hint),
            },
            View::OnlineList(ref target) => match self.online_lists.get(target).cloned() {
                Some(list) => {
                    title = list.name.clone();
                    subtitle = list.subtitle.clone();
                    self.tracks = list.tracks.iter().map(|t| self.yt_track(t)).collect();
                    header = list.thumbnail.clone().map(|url| (format!("u:{url}"), ArtSource::Url(url)));
                    status = count(self.tracks.len(), "canción", "canciones");
                    empty_title = "Esta lista está vacía".into();
                }
                None => self.online_placeholder(&mut empty_title, &mut empty_hint),
            },
            View::Settings => {
                title = "Ajustes".into();
                self.push_settings();
                self.refresh_storage();
            }
            View::Stats => {
                title = "Estadísticas".into();
                self.refresh_stats();
                self.refresh_recap_periods();
            }
            View::Home => {
                title = self.greeting().into();
                self.render_home();
            }
            View::Mood(ref id, ref name) => {
                title = name.clone();
                self.render_mood(id.clone());
            }
        }
        if self.rows.is_empty() {
            self.rows = (0..self.tracks.len()).map(Row::Track).collect();
        }

        // Rows
        let playing = self.index.and_then(|i| self.queue.get(i)).cloned();
        let show_album = !matches!(self.view, View::Album(_));
        let mut entries = Vec::with_capacity(self.rows.len());
        let mut row_art = Vec::with_capacity(self.rows.len());
        let rows = std::mem::take(&mut self.rows);
        let unavailable: HashSet<String> = match self.view {
            View::Playlist(id) => self.playlists.iter().find(|p| p.id == id).map(|p| p.unavailable.iter().cloned().collect()).unwrap_or_default(),
            _ => HashSet::new(),
        };
        for row in &rows {
            match row {
                Row::Dir(path) => {
                    let name = self.dir_items.iter().find(|i| &i.path == path).map(|i| i.name.clone()).unwrap_or_default();
                    entries.push(Entry { name: name.into(), is_dir: true, ..Default::default() });
                    row_art.push(None);
                }
                Row::Track(i) => {
                    let track = self.tracks[*i].clone();
                    let art = self.art_for(&track.art_key, &track.art);
                    let is_playing = playing.as_ref().is_some_and(|p| p.same(&track));
                    let mut entry = track.entry(is_playing, art, show_album);
                    entry.favorite = self.is_favorite(&track);
                    entry.stats = self.stats_line(&track).into();
                    if let Some((votes, voted)) = self.common_votes(*i) {
                        (entry.votable, entry.votes, entry.voted) = (true, votes, voted);
                        if let Some(by) = self.common_by(*i) {
                            entry.detail = format!("{}  ·  {by}", entry.detail).into();
                        }
                    }
                    if matches!(&track.source, Source::YouTube { id, .. } if unavailable.contains(id)) {
                        entry.unavailable = true;
                        entry.detail = format!("No disponible en YouTube  ·  {}", entry.detail).into();
                    }
                    entries.push(entry);
                    row_art.push(Some(track.art_key.clone()));
                }
            }
        }
        self.rows = rows;
        self.entries.set_vec(entries);
        self.row_art = row_art;
        self.card_art = cards.iter().map(|(_, k)| k.clone()).collect();
        self.cards.set_vec(cards.into_iter().map(|(c, _)| c).collect::<Vec<_>>());

        let detail = self.view.is_detail();
        ui.set_page(self.view.page().into());
        ui.set_detail(detail);
        ui.set_grid_mode(matches!(self.view, View::Albums | View::Artists | View::Genres | View::Playlists));
        ui.set_view_title(title.into());
        ui.set_view_subtitle(subtitle.into());
        ui.set_status(if self.scanning && !library_empty { format!("{status}  ·  actualizando biblioteca") } else { status }.into());
        ui.set_empty_title(empty_title.into());
        ui.set_empty_hint(empty_hint.into());
        let loading = self.view.online_key().is_some_and(|k| self.online_pending.contains(&k));
        ui.set_busy((self.yt_busy && self.view == View::YouTube) || loading);
        ui.set_list_title(list_title.into());
        ui.set_following(self.following_index().is_some());
        ui.set_has_local(self.local_twin().is_some());
        self.shelves = shelves.into_iter().filter(|(_, cards)| !cards.is_empty()).collect();
        self.push_shelf();
        ui.set_searchable(!detail && !matches!(self.view, View::Folders | View::Settings | View::Stats | View::Mood(..)));
        ui.set_can_back(self.view.has_back());
        ui.set_sortable(self.view.sortable());
        ui.set_search_hint(match self.view {
            View::YouTube | View::Home => "Busca o pega un enlace",
            View::Playlists => "Buscar en tus listas",
            _ => "Buscar en tu biblioteca",
        }
        .into());
        ui.set_search_text(self.search.as_str().into());
        ui.set_search_side(match self.view {
            View::YouTube if !self.search.is_empty() => i32::from(self.yt_on_videos),
            _ => -1,
        });
        ui.set_action_label(match self.view {
            View::Folders => "Abrir carpeta",
            View::Playlists => "Nueva lista",
            View::YouTube | View::Settings | View::Stats | View::Home | View::Mood(..) => "",
            _ if detail => "",
            _ => "Añadir carpeta",
        }
        .into());
        ui.set_current_playlist(match self.view {
            View::Playlist(id) => self.playlists.iter().position(|p| p.id == id).map_or(-1, |i| i as i32),
            _ => -1,
        });
        let current = match self.view {
            View::Playlist(id) => self.playlists.iter().find(|p| p.id == id),
            _ => None,
        };
        ui.set_current_playlist_linked(current.is_some_and(Playlist::follows));
        if current.is_none() {
            ui.set_playlist_renaming(false);
        }
        if detail {
            let (key, art) = match header {
                Some((key, source)) => {
                    let art = self.art_for(&key, &source);
                    (Some(key), art)
                }
                None => match self.tracks.first().cloned() {
                    Some(t) => (Some(t.art_key.clone()), self.art_for(&t.art_key, &t.art)),
                    None => (None, None),
                },
            };
            self.header_key = key;
            ui.set_has_header_cover(art.is_some());
            if let Some(art) = &art {
                ui.set_header_tint(header_tint(art));
            }
            ui.set_header_cover(art.unwrap_or_default());
            ui.set_header_round(matches!(self.view, View::Artist(_) | View::OnlineArtist(_)));
        }
    }

    fn sort_changed(&mut self, key: i32, descending: bool) {
        self.settings.sort_key = key;
        self.settings.sort_desc = descending;
        self.persist_soon();
        self.push_settings();
        self.render();
    }

    fn action(&mut self) {
        match self.view {
            View::Playlists => {
                // A new list opens with its name ready to type.
                let index = self.new_playlist(Vec::new());
                self.go(View::Playlist(self.playlists[index].id));
                if let Some(ui) = self.ui() {
                    ui.set_playlist_renaming(true);
                }
            }
            View::Folders => {
                #[cfg(feature = "desktop")]
                if let Some(dir) = rfd::FileDialog::new().set_title("Abrir carpeta de música").pick_folder() {
                    self.open_dir(Some(dir));
                }
                #[cfg(target_os = "android")]
                {
                    if !android::has_audio_permission() {
                        android::request_storage_permission();
                        self.notify("Concede permiso de audio para explorar tus carpetas".into());
                    } else {
                        let dirs = android::music_dirs();
                        if let Some(dir) = dirs.into_iter().next() {
                            self.open_dir(Some(dir));
                        } else {
                            self.notify("No se encontraron carpetas de música accesibles".into());
                        }
                    }
                }
            }
            View::YouTube | View::Settings | View::Stats | View::Home => {}
            _ => self.add_library_folder(),
        }
    }

    fn add_library_folder(&mut self) {
        #[cfg(feature = "desktop")]
        if let Some(dir) = rfd::FileDialog::new().set_title("Añadir carpeta a la biblioteca").pick_folder() {
            if !self.settings.library_roots.contains(&dir) {
                self.settings.library_roots.push(dir);
                self.persist_soon();
            }
            self.push_settings();
            self.rescan();
        }
        #[cfg(target_os = "android")]
        {
            if !android::has_audio_permission() {
                android::request_storage_permission();
                self.notify("Concede permiso de audio para cargar tu música".into());
                return;
            }
            let dirs = android::music_dirs();
            if dirs.is_empty() {
                self.notify("No se encontraron carpetas de música en el dispositivo".into());
                return;
            }
            let mut added = false;
            for dir in dirs {
                if !self.settings.library_roots.contains(&dir) {
                    self.settings.library_roots.push(dir);
                    added = true;
                }
            }
            if added {
                self.persist_soon();
                self.push_settings();
                self.rescan();
            } else {
                self.rescan();
            }
        }
    }

    /// A link pasted in a search box: goes to what it points to; a song starts playing.
    fn open_link(&mut self, link: links::Link) {
        match link {
            links::Link::Unknown => return self.notify("No reconozco ese enlace. Valen los de YouTube, Spotify, Apple Music y Deezer".into()),
            links::Link::SpotifyList(id) => {
                self.go(View::Playlists);
                return self.import_spotify(id);
            }
            _ => {}
        }
        // Text filters run at every key: the same link is not opened twice at once.
        if self.link_busy.as_ref() == Some(&link) {
            return;
        }
        self.link_busy = Some(link.clone());
        self.notify("Buscando ese enlace…".into());
        links::resolve(link.clone(), move |found| {
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| {
                    // Another link, or a search, came after it.
                    if app.link_busy.as_ref() != Some(&link) {
                        return;
                    }
                    app.link_busy = None;
                    match found {
                        Ok(links::Found::Page(target)) => app.go(View::OnlineList(target)),
                        Ok(links::Found::Song(track)) => {
                            let library = app.library_map();
                            let item = Item::YouTube { id: track.id, title: track.title, artist: track.artist, album: track.album, duration: track.duration, thumbnail: track.thumbnail };
                            app.play_list(vec![Track::from_item(&item, app.settings.prefer_opus, &library)], 0, false);
                        }
                        Err(error) => app.notify(format!("No pude abrir el enlace: {error}")),
                    }
                })
            });
        });
    }

    fn search(&mut self, text: String) {
        if self.jam_invited(&text) {
            if let Some(ui) = self.ui() {
                ui.set_search_text(SharedString::new());
            }
            return;
        }
        if let Some(link) = links::parse(&text) {
            return self.open_link(link);
        }
        self.link_busy = None;
        // Inicio's search box: YouTube Music (and back to Inicio with the arrow).
        if self.view == View::Home {
            if text.trim().is_empty() {
                return;
            }
            self.go(View::YouTube);
        }
        self.search = text.trim().to_string();
        if self.view != View::YouTube {
            self.render();
            return;
        }
        if self.search.is_empty() {
            return;
        }
        self.yt_busy = true;
        self.yt_results.clear();
        self.yt_videos.clear();
        self.yt_on_videos = false;
        self.yt_artists.clear();
        self.yt_playlists.clear();
        self.shelf_tab = 0;
        self.render();
        online::search(self.search.clone(), |result| {
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| {
                    app.yt_busy = false;
                    match result {
                        Ok(found) => {
                            app.yt_results = found.tracks;
                            app.yt_videos = found.videos;
                            app.yt_on_videos = found.on_videos;
                            app.yt_artists = found.artists;
                            app.yt_playlists = found.playlists;
                        }
                        Err(error) => app.notify(format!("YouTube: {error}")),
                    }
                    if app.view == View::YouTube {
                        app.render();
                    }
                })
            });
        });
    }

    /// «Canciones» or «Vídeos», over the results.
    fn search_side(&mut self, videos: bool) {
        if self.yt_on_videos != videos {
            self.yt_on_videos = videos;
            self.render();
        }
    }

    // ---- library scanning ------------------------------------------------------------------

    fn rescan(&mut self) {
        if self.scanning {
            return;
        }
        #[cfg(target_os = "android")]
        if !android::has_audio_permission() {
            return;
        }
        self.scanning = true;
        self.start_push();
        self.render();
        let roots = self.settings.library_roots.clone();
        let known = self.songs.clone();
        std::thread::spawn(move || {
            let mut songs = index::scan(&roots, &known);
            index::save_cache(&songs);
            let damaged: Vec<PathBuf> = songs.iter().filter(|s| s.is_damaged()).map(|s| s.path.clone()).collect();
            let scanned = songs.clone();
            let _ = slint::invoke_from_event_loop(move || with_app(|app| app.library_scanned(scanned)));
            // Songs saved by Koda before 0.3.2 may have broken accents in their tags.
            let repaired: Vec<PathBuf> = damaged.into_iter().filter(|path| youtube::repair_tags(path)).collect();
            if repaired.is_empty() {
                return;
            }
            for song in songs.iter_mut().filter(|s| repaired.contains(&s.path)) {
                *song = Song::read(&song.path);
            }
            index::save_cache(&songs);
            let _ = slint::invoke_from_event_loop(move || with_app(|app| app.library_scanned(songs)));
        });
    }

    fn library_scanned(&mut self, songs: Vec<Song>) {
        self.songs = songs;
        self.smart_stale = true;
        self.scanning = false;
        self.start_push();
        self.rebuild_fingerprints();
        if !matches!(self.view, View::Folders | View::YouTube | View::Settings | View::Stats) {
            self.render();
        }
    }

    fn scan_folder_tags(&mut self) {
        let pending: Vec<PathBuf> = self
            .dir_items
            .iter()
            .filter(|i| !i.is_dir && !self.folder_meta.contains_key(&i.path))
            .map(|i| i.path.clone())
            .collect();
        if pending.is_empty() {
            return;
        }
        let wanted: HashSet<&PathBuf> = pending.iter().collect();
        let known: HashMap<PathBuf, Song> =
            self.songs.iter().filter(|s| wanted.contains(&s.path)).map(|s| (s.path.clone(), s.clone())).collect();
        self.folder_meta.extend(known);
        let pending: Vec<PathBuf> = pending.into_iter().filter(|p| !self.folder_meta.contains_key(p)).collect();
        std::thread::spawn(move || {
            for chunk in pending.chunks(32) {
                let batch: Vec<Song> = chunk.iter().map(|p| Song::read(p)).collect();
                let sent = slint::invoke_from_event_loop(move || {
                    with_app(|app| {
                        app.folder_meta.extend(batch.into_iter().map(|s| (s.path.clone(), s)));
                        if app.view == View::Folders {
                            app.render();
                        }
                    })
                });
                if sent.is_err() {
                    return;
                }
            }
        });
    }

    // ---- playlists -------------------------------------------------------------------------

    fn save_playlists(&mut self) {
        self.lists_edited();
        self.push_lists();
        self.push_commons();
        playlists::save(&self.playlists);
        if let Some(ui) = self.ui() {
            ui.set_playlist_names(strings(self.playlists.iter().map(|p| p.name.clone())));
            ui.global::<Mine>().set_lists(ui.get_playlist_names());
            ui.global::<Mine>().set_kinds(strings(self.playlists.iter().map(|p| p.kind().to_string())));
            let flags = |f: &dyn Fn(&Playlist) -> bool| ModelRc::new(VecModel::from(self.playlists.iter().map(f).collect::<Vec<bool>>()));
            ui.set_playlist_pinned(flags(&|p| p.is_pinned()));
            ui.set_playlist_linked(flags(&|p| p.follows()));
            let pinned: Vec<i32> = self
                .playlists
                .iter()
                .enumerate()
                .filter(|(i, p)| *i > 0 && p.is_pinned())
                .map(|(i, _)| i as i32)
                .collect();
            ui.set_pinned_lists(ModelRc::new(VecModel::from(pinned)));
        }
    }

    fn new_playlist(&mut self, items: Vec<Item>) -> usize {
        let playlist = Playlist { community: None, brought: None, shared: None, unavailable: Vec::new(), pinned: None, renamed: false, id: playlists::next_id(&self.playlists), name: playlists::next_name(&self.playlists), items, origin: None };
        self.playlists.push(playlist);
        self.save_playlists();
        self.playlists.len() - 1
    }

    fn add_to_playlist(&mut self, tracks: Vec<Track>, playlist: i32) {
        if tracks.is_empty() {
            return;
        }
        if usize::try_from(playlist).is_ok_and(|i| self.common_add(&tracks, i)) {
            return;
        }
        let items: Vec<Item> = tracks.iter().map(Track::to_item).collect();
        if let Some(name) = usize::try_from(playlist).ok().and_then(|i| self.playlists.get(i)).filter(|p| p.origin.is_some()).map(|p| p.name.clone()) {
            self.notify(format!("«{name}» se actualiza desde YouTube Music: añade las canciones allí o en otra lista"));
            return;
        }
        let index = match usize::try_from(playlist).ok().filter(|&i| i < self.playlists.len()) {
            Some(index) => {
                // What the list shows: a song of YouTube that is downloaded plays from its file.
                let (id, library) = (self.playlists[index].id, self.library_map());
                let shown: Vec<Item> = self.playlists[index].items.iter().map(|i| self.track_for(i, &library).to_item()).collect();
                drop(library);
                let list = &mut self.playlists[index];
                let before = list.items.len();
                for item in items {
                    if !list.items.iter().chain(&shown).any(|i| i.same(&item)) {
                        list.items.push(item);
                    }
                }
                let added = list.items.len() - before;
                if added == 0 {
                    let name = list.name.clone();
                    return self.notify(if tracks.len() == 1 { format!("Ya está en «{name}»") } else { format!("Ya están todas en «{name}»") });
                }
                self.save_playlists();
                let name = self.playlists[index].name.clone();
                self.notify(format!("{} a «{name}»", count(added, "canción añadida", "canciones añadidas")));
                if self.view == View::Playlist(id) {
                    self.render();
                }
                return;
            }
            None => self.new_playlist(items),
        };
        let name = self.playlists[index].name.clone();
        self.notify(format!("{} a «{name}»", count(tracks.len(), "canción añadida", "canciones añadidas")));
        if self.view == View::Playlist(self.playlists[index].id) {
            self.render();
        }
    }

    fn open_playlist(&mut self, index: usize) {
        if let Some(id) = self.playlists.get(index).map(|p| p.id) {
            self.history.clear();
            self.view = View::Playlist(id);
            self.search.clear();
            self.lists_look();
            self.commons_look();
            self.render();
        }
    }

    fn rename_playlist(&mut self, name: String) {
        let View::Playlist(id) = self.view else { return };
        if id == playlists::FAVORITES {
            return;
        }
        let name = name.trim().to_string();
        if name.is_empty() {
            return;
        }
        if let Some(list) = self.playlists.iter_mut().find(|p| p.id == id) {
            if list.name != name {
                list.name = name;
                // A list from YouTube Music keeps this name when it syncs.
                list.renamed = true;
            }
        }
        self.save_playlists();
        if let Some(ui) = self.ui() {
            ui.set_view_title(self.playlists.iter().find(|p| p.id == id).map(|p| p.name.clone()).unwrap_or_default().into());
        }
    }

    fn delete_playlist(&mut self) {
        let View::Playlist(id) = self.view else { return };
        self.delete_playlist_id(id);
    }

    /// Deletes a list (one from YouTube Music only leaves Koda: it stays in the account).
    fn delete_playlist_id(&mut self, id: u64) {
        if id == playlists::FAVORITES {
            return;
        }
        // Without its key nobody could ever close it: it would stay public for good.
        if self.common_own(id) {
            return self.common_ask_close(id);
        }
        let linked = self.playlists.iter().any(|p| p.id == id && p.origin.is_some());
        let name = self.playlists.iter().find(|p| p.id == id).map(|p| p.name.clone()).unwrap_or_default();
        // A linked list deleted here stays deleted: the next sync doesn't bring it back.
        if let Some(playlists::Origin::YouTubeMusic { id: remote }) = self.playlists.iter().find(|p| p.id == id).and_then(|p| p.origin.clone()) {
            if !self.settings.ytm_hidden.contains(&remote) {
                self.settings.ytm_hidden.push(remote);
                self.persist_soon();
            }
        }
        let shared = self.playlists.iter().any(|p| p.id == id && p.shared.is_some());
        self.list_leave(id);
        let common = self.playlists.iter().any(|p| p.id == id && p.community.is_some());
        self.common_leave(id);
        self.playlists.retain(|p| p.id != id);
        self.save_playlists();
        self.notify(if shared {
            format!("Saliste de «{name}»")
        } else if common {
            format!("Ya no sigues «{name}»")
        } else if linked {
            format!("«{name}» quitada de Koda (sigue en tu cuenta de YouTube Music)")
        } else {
            format!("Lista «{name}» eliminada")
        });
        if self.view == View::Playlist(id) {
            self.go(View::Playlists);
        } else if self.view == View::Playlists {
            self.render();
        }
    }

    /// One action on a list, from its ⋯ menu, its card in "Tus listas" or the side bar.
    fn playlist_command(&mut self, id: u64, action: &str) {
        let Some(name) = self.playlists.iter().find(|p| p.id == id).map(|p| p.name.clone()) else { return };
        match action {
            drop if drop.starts_with(DROP_AT) => {
                let tracks = self.tracks_of(&View::Playlist(id));
                if tracks.is_empty() {
                    return self.notify(format!("«{name}» está vacía"));
                }
                self.append_at(tracks, drop_place(drop));
            }
            "share-list" => self.list_sheet(id),
            "community" => self.common_sheet(id),
            "radio" => self.radio_make(id),
            "arrange" => {
                if let Some(ui) = self.ui() {
                    ui.set_arranging(true);
                }
            }
            "recommend" if self.common_share(id) => {}
            "recommend" => {
                let tracks = self.tracks_of(&View::Playlist(id));
                self.give_tracks(name, &tracks);
            }
            "play" | "shuffle" | "play-next" | "enqueue" => {
                let tracks = self.tracks_of(&View::Playlist(id));
                if tracks.is_empty() {
                    self.notify(format!("«{name}» está vacía"));
                    return;
                }
                match action {
                    "play" => self.play_list(tracks, 0, false),
                    "shuffle" => self.play_list(tracks, 0, true),
                    "play-next" => self.insert_next(tracks),
                    _ => self.append(tracks),
                }
            }
            "pin" | "unpin" => {
                let pin = action == "pin";
                if let Some(list) = self.playlists.iter_mut().find(|p| p.id == id) {
                    list.pinned = Some(pin);
                }
                self.save_playlists();
                if self.view == View::Playlists {
                    self.render();
                }
                // The phone has no side bar: pinned lists show in the "Más" menu.
                let place = if cfg!(target_os = "android") { "el menú Más" } else { "la barra lateral" };
                self.notify(if pin { format!("«{name}» está en {place}") } else { format!("«{name}» ya no está en {place}") });
            }
            "rename" if self.common_own(id) => self.common_edit(id),
            "rename" if self.common_of(id).is_some_and(|c| !c.gone) => self.notify("El nombre lo pone quien creó la lista".into()),
            "rename" if id != playlists::FAVORITES => {
                if self.view != View::Playlist(id) {
                    self.go(View::Playlist(id));
                }
                if let Some(ui) = self.ui() {
                    ui.set_playlist_renaming(true);
                }
            }
            "export" => self.export_playlist_m3u8(id),
            "delete" => self.delete_playlist_id(id),
            _ => {}
        }
    }

    /// The side bar's right-click menu: a list (`list:<index>`) or a library section.
    fn nav_action(&mut self, target: &str, action: &str) {
        if let Some(index) = target.strip_prefix("list:").and_then(|i| i.parse::<usize>().ok()) {
            if let Some(id) = self.playlists.get(index).map(|p| p.id) {
                self.playlist_command(id, action);
            }
            return;
        }
        match (target, action) {
            ("songs", "play" | "shuffle") => {
                let tracks: Vec<Track> = self.songs.iter().map(Track::from_song).collect();
                if tracks.is_empty() {
                    self.notify("Tu biblioteca está vacía".into());
                    return;
                }
                self.play_list(tracks, 0, action == "shuffle");
            }
            ("albums" | "artists" | "genres", "random") => {
                let view = match target {
                    "albums" => View::Albums,
                    "artists" => View::Artists,
                    _ => View::Genres,
                };
                let groups = self.group_list(&view);
                if groups.is_empty() {
                    self.notify("Tu biblioteca está vacía".into());
                    return;
                }
                let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos()).unwrap_or(0);
                let group = &groups[nanos as usize % groups.len()];
                let (key, title) = (group.key.clone(), group.title.clone());
                let detail = match target {
                    "albums" => View::Album(key),
                    "artists" => View::Artist(key),
                    _ => View::Genre(key),
                };
                let tracks = self.tracks_of(&detail);
                // An album plays in its order; an artist or a genre is better mixed.
                self.play_list(tracks, 0, target != "albums");
                self.notify(format!("Sonando: {title}"));
            }
            ("folders", "add-folder") => self.add_library_folder(),
            ("folders", "rescan") => self.rescan(),
            _ => {}
        }
    }

    // ---- favourites ------------------------------------------------------------------------

    /// One key per song whatever its form: a YouTube song and its saved copy are the same.
    fn song_key(&self, source: &Source) -> String {
        match source {
            Source::YouTube { id, .. } => format!("y:{id}"),
            Source::File(path) => match self.yt_ids.get(path).or_else(|| self.downloads.iter().find(|(_, p)| *p == path).map(|(id, _)| id)) {
                Some(id) => format!("y:{id}"),
                None => format!("f:{}", path.display().to_string().to_lowercase()),
            },
        }
    }

    fn item_key(&self, item: &Item) -> String {
        match item {
            Item::YouTube { id, .. } => format!("y:{id}"),
            Item::Local { path, .. } => self.song_key(&Source::File(path.clone())),
        }
    }

    /// A file's key by its path, whatever YouTube id it gets linked to later.
    fn path_key(path: &Path) -> String {
        format!("f:{}", path.display().to_string().to_lowercase())
    }

    /// Every key a favourite can be known by. A library file's key changes from its path
    /// (`f:…`) to its YouTube id (`y:…`) once a YouTube Music page links it (`yt_track`), so a
    /// set built before that link must still recognise it: both forms go in.
    fn refresh_favorites(&mut self) {
        let mut keys = HashSet::new();
        if let Some(favorites) = self.playlists.first() {
            for item in &favorites.items {
                keys.insert(self.item_key(item));
                match item {
                    Item::Local { path, .. } => {
                        keys.insert(Self::path_key(path));
                    }
                    Item::YouTube { id, .. } => {
                        if let Some(path) = self.downloads.get(id) {
                            keys.insert(Self::path_key(path));
                        }
                    }
                }
            }
        }
        self.favorite_keys = keys;
    }

    fn is_favorite(&self, track: &Track) -> bool {
        self.favorite_keys.contains(&self.song_key(&track.source))
            || matches!(&track.source, Source::File(path) if self.favorite_keys.contains(&Self::path_key(path)))
    }

    /// Hearts or un-hearts a song; the newest favourite goes first in Mis favoritos.
    fn toggle_favorite(&mut self, track: &Track) {
        let key = self.song_key(&track.source);
        let file_key = match &track.source {
            Source::File(path) => Some(Self::path_key(path)),
            Source::YouTube { .. } => None,
        };
        let liked = !self.is_favorite(track);
        let item = track.to_item();
        // Each favourite by its current key and, for files, by its path (see `refresh_favorites`).
        let keys: Vec<(String, Option<String>)> = self.playlists[0]
            .items
            .iter()
            .map(|i| {
                let by_path = match i {
                    Item::Local { path, .. } => Some(Self::path_key(path)),
                    Item::YouTube { .. } => None,
                };
                (self.item_key(i), by_path)
            })
            .collect();
        let favorites = &mut self.playlists[0];
        if liked {
            favorites.items.insert(0, item);
        } else {
            let mut index = 0;
            favorites.items.retain(|_| {
                let (current, by_path) = &keys[index];
                let same = *current == key || (by_path.is_some() && *by_path == file_key);
                index += 1;
                !same
            });
        }
        self.save_playlists();
        self.refresh_favorites();
        self.notify(if liked { format!("«{}» en Mis favoritos", track.title) } else { format!("«{}» quitada de Mis favoritos", track.title) });
        if self.view == View::Playlist(playlists::FAVORITES) {
            self.render();
        } else {
            // Just the hearts: no full re-render.
            for row in 0..self.entries.row_count() {
                let Some(Row::Track(i)) = self.rows.get(row) else { continue };
                let Some(mut entry) = self.entries.row_data(row) else { continue };
                let favorite = self.is_favorite(&self.tracks[*i]);
                if entry.favorite != favorite {
                    entry.favorite = favorite;
                    self.entries.set_row_data(row, entry);
                }
            }
        }
        self.push_now_favorite();
    }

    fn push_now_favorite(&self) {
        let Some(ui) = self.ui() else { return };
        let track = self.index.and_then(|i| self.queue.get(i));
        ui.set_has_now(track.is_some());
        ui.set_now_favorite(track.is_some_and(|t| self.is_favorite(t)));
    }

    // ---- context menus ---------------------------------------------------------------------

    fn row_track(&self, row: usize) -> Option<Track> {
        match self.rows.get(row)? {
            Row::Track(i) => self.tracks.get(*i).cloned(),
            Row::Dir(_) => None,
        }
    }

    fn row_action(&mut self, row: usize, action: &str) {
        if self.common_row(row, action) {
            return;
        }
        if let View::Playlist(id) = self.view {
            let to = match action {
                "move-up" => row.checked_sub(1),
                "move-down" => Some(row + 1),
                _ => action.strip_prefix("place:").and_then(|to| to.parse().ok()),
            };
            if let Some(to) = to {
                return self.playlist_move(id, row, to);
            }
            if action == "remove" {
                return self.playlist_remove(id, row);
            }
        }
        let Some(track) = self.row_track(row) else { return };
        self.track_action(track, action);
    }

    /// The song in this row leaves the list. By its place: the same song may be there twice, and
    /// what is known of it (its length, whether it is downloaded) may not be what the list has.
    fn playlist_remove(&mut self, id: u64, row: usize) {
        let Some(list) = self.playlists.iter_mut().find(|p| p.id == id) else { return };
        if list.origin.is_some() {
            return self.notify("Esta lista se actualiza desde YouTube Music: quita la canción allí".into());
        }
        if row < list.items.len() {
            list.items.remove(row);
            self.save_playlists();
            self.render();
        }
    }

    /// A song of a list takes another place.
    fn playlist_move(&mut self, id: u64, from: usize, to: usize) {
        // The order of a list that comes from YouTube Music is the one it has there.
        let Some(list) = self.playlists.iter_mut().find(|p| p.id == id && !p.follows()) else { return };
        if from == to || from.max(to) >= list.items.len() {
            return;
        }
        let item = list.items.remove(from);
        list.items.insert(to, item);
        self.save_playlists();
        self.render();
    }

    /// What a song's menu does (a list row or a song card on Inicio).
    fn track_action(&mut self, track: Track, action: &str) {
        match action {
            "mix" => self.song_mix(&track),
            "recommend" => self.give_track(&track),
            "trash" | "delete" => {
                if let Source::File(path) = &track.source {
                    self.remove_file(path.clone(), action == "trash");
                }
            }
            "play-next" => self.insert_next(vec![track]),
            "enqueue" => self.append(vec![track]),
            other if other.starts_with("to-list:") => {
                self.add_to_playlist(vec![track], other[8..].parse().unwrap_or(-1));
            }
            // Dropped on the queue (desktop drag and drop): appended, then moved where it landed.
            other if other.starts_with(DROP_AT) => {
                self.append_at(vec![track], drop_place(other));
            }
            "go-album" => {
                // Songs that came from YouTube Music have no library album link even when they play
                // from a saved copy: find the copy's album, else the album on YouTube Music.
                let library_album = track.album_view.clone().or_else(|| match &track.source {
                    Source::File(path) => self.songs.iter().find(|s| &s.path == path && !s.album.is_empty()).map(|s| s.album_key()),
                    Source::YouTube { .. } => None,
                });
                match library_album {
                    Some(key) => self.open_with_online(View::Album(key)),
                    None => self.open_album_online(&track),
                }
            }
            "go-artist" => {
                if let Some(key) = track.artist_view {
                    self.open_with_online(View::Artist(key));
                } else if let Some(id) = track.artist_id {
                    self.go(View::OnlineArtist(id));
                } else if let Some(name) = track.artist.split(", ").next().filter(|n| !n.is_empty()) {
                    self.open_artist_named(name.to_string());
                }
            }
            "open-folder" => {
                if let Source::File(path) = &track.source {
                    platform::reveal_in_explorer(path);
                }
            }
            "copy" => {
                let text = match &track.source {
                    Source::File(path) if track.downloaded => match self.yt_ids.get(path) {
                        Some(id) => format!("https://music.youtube.com/watch?v={id}"),
                        None => path.display().to_string(),
                    },
                    Source::File(path) => path.display().to_string(),
                    Source::YouTube { id, .. } => format!("https://music.youtube.com/watch?v={id}"),
                };
                #[cfg(feature = "desktop")]
                match arboard::Clipboard::new().and_then(|mut c| c.set_text(text)) {
                    Ok(()) => self.notify("Copiado al portapapeles".into()),
                    Err(error) => self.notify(format!("No se pudo copiar: {error}")),
                }
                #[cfg(target_os = "android")]
                match android::copy_to_clipboard(&text) {
                    Ok(()) => self.notify("Copiado al portapapeles".into()),
                    Err(error) => self.notify(format!("No se pudo copiar: {error}")),
                }
                #[cfg(all(not(feature = "desktop"), not(target_os = "android")))]
                let _ = text;
            }
            "download" => self.download(track),
            "favorite" => self.toggle_favorite(&track),
            _ => {}
        }
    }

    // ---- Inicio ------------------------------------------------------------------------------

    /// Reads what Inicio needs from the history (recent songs, most heard artists) in the
    /// background, at most every half minute.
    fn refresh_home_data(&mut self) {
        if self.home_stamp.is_some_and(|t| t.elapsed() < Duration::from_secs(30)) {
            return;
        }
        self.home_stamp = Some(std::time::Instant::now());
        let offset = self.utc_offset;
        std::thread::spawn(move || {
            let listens = stats::load();
            let mut seen = HashSet::new();
            let recent: Vec<Item> = listens.iter().rev().filter(|l| seen.insert(l.k.clone())).take(12).map(|l| l.item.clone()).collect();
            let summary = stats::summarize(&listens, 30, stats::now(), offset, index::split_artists);
            let top: Vec<String> = summary.artists.into_iter().take(4).map(|a| a.title).collect();
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| {
                    let library = app.library_map();
                    let prefer_opus = app.settings.prefer_opus;
                    let tracks = recent.iter().map(|item| Track::from_item(item, prefer_opus, &library)).collect();
                    drop(library);
                    app.home_recent = tracks;
                    app.home_top_artists = top;
                    app.home_soon();
                })
            });
        });
    }

    /// Something Inicio was waiting for arrived. Answers come in bursts: one rebuild for all.
    fn home_soon(&mut self) {
        if self.view != View::Home || self.home_timer.running() {
            return;
        }
        self.home_timer.start(TimerMode::SingleShot, Duration::from_millis(120), || {
            with_app(|app| {
                if app.view == View::Home {
                    app.render();
                }
            })
        });
    }

    /// The artists recommendations start from: followed ones, then the most heard this month.
    /// Their order turns daily, so Inicio is not the same every day.
    fn home_seeds(&mut self) -> Vec<(String, String)> {
        let mut seeds: Vec<(String, String)> = self.followed.iter().filter_map(|f| f.channel.clone().map(|c| (f.name.clone(), c))).collect();
        for name in self.home_top_artists.clone() {
            let key = normalize(&name);
            if seeds.iter().any(|(n, _)| normalize(n) == key) {
                continue;
            }
            match self.artist_channels.get(&key) {
                Some(channel) if !channel.is_empty() => seeds.push((name, channel.clone())),
                Some(_) => {} // looked up before: not on YouTube Music
                None => self.find_channel(name),
            }
        }
        if !seeds.is_empty() {
            let day = ((stats::now() as i64 + self.utc_offset) / 86_400) as usize;
            let turn = day % seeds.len();
            seeds.rotate_left(turn);
        }
        seeds.truncate(4);
        seeds
    }

    /// Looks an artist name up on YouTube Music once (remembered on disk, misses too).
    fn find_channel(&mut self, name: String) {
        if !self.online_pending.insert(format!("channel:{name}")) {
            return;
        }
        online::find_artist(name.clone(), move |result| {
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| {
                    app.online_pending.remove(&format!("channel:{name}"));
                    let Ok(found) = result else { return };
                    app.artist_channels.insert(normalize(&name), found.map(|(id, _)| id).unwrap_or_default());
                    follow::save_channels(&app.artist_channels);
                    app.home_soon();
                })
            });
        });
    }

    /// An artist page needed by Inicio (from the disk cache when fresh).
    fn fetch_artist_page(&mut self, id: &str) {
        let key = format!("artist:{id}");
        if self.online_failed.contains(&key) || !self.online_pending.insert(key.clone()) {
            return;
        }
        let id = id.to_string();
        online::artist_for_home(id.clone(), move |result| {
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| {
                    app.online_pending.remove(&key);
                    match result {
                        Ok(page) => {
                            app.artist_pages.insert(id, page);
                        }
                        Err(_) => {
                            app.online_failed.insert(key);
                        }
                    }
                    app.home_soon();
                })
            });
        });
    }

    /// Builds Inicio's rows: featured mixes, recently played, followed artists, "Porque te gusta
    /// …" rows, discoveries and favourites.
    fn render_home(&mut self) {
        self.refresh_home_data();
        // (title, subtitle, cards, style, "Mostrar todo" target)
        let mut rows: Vec<(String, String, Vec<(online::Card, HomeTarget)>, i32, Option<View>)> = Vec::new();
        let song_card = |t: &Track| online::Card {
            title: t.title.clone(),
            subtitle: t.artist.clone(),
            thumbnail: None,
            target: Target::Album(String::new()),
        };

        let seeds = self.home_seeds();
        let followed_keys: HashSet<String> = self.followed.iter().map(|f| normalize(&f.name)).collect();
        let mut mixes: Vec<(online::Card, HomeTarget)> = Vec::new();
        let mut because: Vec<(String, Vec<(online::Card, HomeTarget)>)> = Vec::new();
        let mut shared: HashMap<String, (online::Card, Vec<String>)> = HashMap::new();
        let mut order: Vec<String> = Vec::new();
        for (name, channel) in &seeds {
            let Some(page) = self.artist_pages.get(channel).cloned() else {
                self.fetch_artist_page(channel);
                continue;
            };
            if let Some(radio) = page.radio_id.clone() {
                let with: Vec<&str> = page.similar.iter().take(3).map(|a| a.title.as_str()).collect();
                mixes.push((
                    online::Card {
                        title: format!("Mix de {}", page.name),
                        subtitle: if with.is_empty() { "Sus canciones y otras parecidas".into() } else { format!("Con {}", with.join(", ")) },
                        thumbnail: page.image.clone().or_else(|| page.tracks.first().and_then(|t| t.thumbnail.clone())),
                        target: Target::Radio(radio.clone(), page.name.clone()),
                    },
                    HomeTarget::Card(Target::Radio(radio, page.name.clone())),
                ));
            }
            let mut cards = Vec::new();
            for artist in page.similar.iter().filter(|a| !followed_keys.contains(&normalize(&a.title))) {
                if let Target::Artist(id) = &artist.target {
                    let entry = shared.entry(id.clone()).or_insert_with(|| {
                        order.push(id.clone());
                        (artist.clone(), Vec::new())
                    });
                    entry.1.push(name.clone());
                }
                if cards.len() < 12 {
                    cards.push((artist.clone(), HomeTarget::Card(artist.target.clone())));
                }
            }
            if !cards.is_empty() {
                because.push((name.clone(), cards));
            }
        }

        self.home_online.clear();
        self.ensure_explore();
        // Quick picks: the first mix's songs, as YouTube Music opens its home.
        let quick = mixes.first().map(|(card, _)| card.target.clone());
        if !mixes.is_empty() {
            rows.push(("Para ti".into(), String::new(), mixes, 2, None));
        }
        if let Some(target) = quick {
            match self.online_lists.get(&target).cloned() {
                Some(list) => {
                    let tracks: Vec<Track> = list.tracks.iter().take(18).map(|t| self.yt_track(t)).collect();
                    if !tracks.is_empty() {
                        let n = self.home_online.len();
                        let cards = tracks.iter().enumerate().map(|(i, t)| (song_card(t), HomeTarget::Online(n, i))).collect();
                        self.home_online.push(tracks);
                        rows.push(("Selección rápida".into(), "Canciones para empezar, a tu gusto".into(), cards, 1, None));
                    }
                }
                None => self.fetch_home_list(target),
            }
        }
        if !self.home_recent.is_empty() {
            let cards = self.home_recent.iter().enumerate().map(|(i, t)| (song_card(t), HomeTarget::Recent(i))).collect();
            rows.push(("Escuchado hace poco".into(), String::new(), cards, 1, Some(View::Stats)));
        }
        let followed = self.followed_cards();
        if !followed.is_empty() {
            let cards = followed.into_iter().map(|c| (c.clone(), HomeTarget::Card(c.target))).collect();
            rows.push(("Tus artistas".into(), String::new(), cards, 0, Some(View::Artists)));
        }
        let explore = self.explore.clone().unwrap_or_default();
        let online_songs = |app: &mut App, title: &str, subtitle: &str, list: &[youtube::YtTrack], rows: &mut Vec<HomeRow>| {
            let tracks: Vec<Track> = list.iter().map(|t| app.yt_track(t)).collect();
            if tracks.is_empty() {
                return;
            }
            let n = app.home_online.len();
            let cards = tracks
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    let card = online::Card { title: t.title.clone(), subtitle: t.artist.clone(), thumbnail: None, target: Target::Album(String::new()) };
                    (card, HomeTarget::Online(n, i))
                })
                .collect();
            app.home_online.push(tracks);
            rows.push((title.into(), subtitle.into(), cards, 1, None));
        };
        online_songs(self, "Lo más escuchado", "Las canciones del momento en YouTube Music", &explore.top, &mut rows);
        let discover: Vec<(online::Card, HomeTarget)> = order
            .iter()
            .filter_map(|id| shared.get(id))
            .filter(|(_, by)| by.len() >= 2)
            .map(|(card, by)| {
                let mut card = card.clone();
                card.subtitle = format!("Por {}", by.join(" y "));
                (card.clone(), HomeTarget::Card(card.target))
            })
            .take(12)
            .collect();
        if !discover.is_empty() {
            rows.push(("Descubre".into(), "Artistas a los que te llevan varios de tus favoritos".into(), discover, 0, None));
        }
        for (name, cards) in because {
            rows.push((format!("Porque te gusta {name}"), "Artistas parecidos".into(), cards, 0, None));
        }
        if !explore.new_albums.is_empty() {
            let cards = explore.new_albums.iter().map(|c| (c.clone(), HomeTarget::Card(c.target.clone()))).collect();
            rows.push(("Lanzamientos".into(), "Álbumes y sencillos nuevos".into(), cards, 0, None));
        }
        online_songs(self, "En tendencia", "Lo que más está creciendo", &explore.trending, &mut rows);
        if !explore.artists.is_empty() {
            let cards = explore.artists.iter().map(|c| (c.clone(), HomeTarget::Card(c.target.clone()))).collect();
            rows.push(("Artistas en tendencia".into(), String::new(), cards, 0, None));
        }
        let favorites = self.tracks_of(&View::Playlist(playlists::FAVORITES));
        if !favorites.is_empty() {
            let cards = favorites.iter().take(12).enumerate().map(|(i, t)| (song_card(t), HomeTarget::Favorite(i))).collect();
            rows.push(("Mis favoritos".into(), String::new(), cards, 1, Some(View::Playlist(playlists::FAVORITES))));
        }
        self.home_favorites = favorites;

        let hint = if rows.len() <= 1 && self.followed.is_empty() {
            "Sigue artistas (botón Seguir en su página) o escucha un rato: aquí aparecerán tus recientes, mixes y artistas que te pueden gustar."
        } else {
            ""
        };
        self.show_home_rows(rows, hint);
        // The mood chips on top and the genre tiles at the bottom.
        if let Some(ui) = self.ui() {
            let chip = |m: &online::Mood| MoodChip {
                name: m.name.as_str().into(),
                color: slint::Color::from_argb_encoded(m.color | 0xFF00_0000),
            };
            ui.set_home_moods(ModelRc::new(VecModel::from(explore.moods.iter().map(chip).collect::<Vec<_>>())));
            ui.set_home_genres(ModelRc::new(VecModel::from(explore.genres.iter().map(chip).collect::<Vec<_>>())));
        }
    }

    /// Shelves of cards to the screen (Inicio, a mood's page): covers come from the cache (or
    /// arrive later).
    fn show_home_rows(&mut self, rows: Vec<HomeRow>, hint: &str) {
        let count = rows.len();
        let before = std::mem::take(&mut self.home_models);
        self.home_marks.resize(before.len(), String::new());
        self.home_targets.clear();
        self.home_cards.clear();
        self.home_more.clear();
        self.home_art.clear();
        for (s, (title, subtitle, cards, style, more)) in rows.into_iter().enumerate() {
            let mut models = Vec::with_capacity(cards.len());
            let mut targets = Vec::with_capacity(cards.len());
            let mut infos = Vec::with_capacity(cards.len());
            for (i, (card, target)) in cards.into_iter().enumerate() {
                let song = match &target {
                    HomeTarget::Recent(n) => self.home_recent.get(*n).cloned(),
                    HomeTarget::Favorite(n) => self.home_favorites.get(*n).cloned(),
                    HomeTarget::Online(list, n) => self.home_online.get(*list).and_then(|l| l.get(*n)).cloned(),
                    HomeTarget::Card(_) => None,
                };
                // Featured cards use the artist's wide picture, at a wide size.
                let (key, source) = match (&song, &card.thumbnail) {
                    (Some(t), _) => (Some(t.art_key.clone()), Some(t.art.clone())),
                    (None, Some(url)) if style == 2 => (Some(format!("w:{url}")), Some(ArtSource::Url(url.clone()))),
                    (None, Some(url)) => (Some(format!("u:{url}")), Some(ArtSource::Url(url.clone()))),
                    _ => (None, None),
                };
                let art = match (&key, &source) {
                    (Some(key), Some(source)) => self.art_for(key, source),
                    _ => None,
                };
                if let (None, Some(key)) = (&art, key) {
                    self.home_art.push((s, i, key));
                }
                let (kind, on) = match (&song, &card.target) {
                    (Some(t), _) => ("song", self.is_favorite(t)),
                    (None, Target::Artist(id)) => ("artist", self.is_followed(&card.title, id)),
                    _ => ("list", false),
                };
                models.push(Card {
                    title: card.title.as_str().into(),
                    subtitle: card.subtitle.as_str().into(),
                    has_cover: art.is_some(),
                    cover: art.unwrap_or_default(),
                    round: kind == "artist",
                    kind: kind.into(),
                    on,
                });
                targets.push(target);
                infos.push(card);
            }
            // The same row as before stays as it is: building its cards again is what costs.
            let mark = format!("{title}|{subtitle}|{style}|{}|{}", more.is_some(), models.iter().map(|m| format!("{}|{}|{}|{}|", m.title, m.subtitle, m.kind, m.on)).collect::<String>());
            let same = before.get(s).filter(|_| self.home_marks[s] == mark);
            let model = match same {
                Some(model) => {
                    for (i, card) in models.into_iter().enumerate() {
                        if card.has_cover && model.row_data(i).is_some_and(|old| !old.has_cover) {
                            model.set_row_data(i, card);
                        }
                    }
                    model.clone()
                }
                None => {
                    let model = Rc::new(VecModel::from(models));
                    let shelf = HomeShelf { title: title.into(), subtitle: subtitle.into(), cards: ModelRc::from(model.clone()), style, more: more.is_some() };
                    if s < self.home_rows.row_count() {
                        self.home_rows.set_row_data(s, shelf);
                        self.home_marks[s] = mark;
                    } else {
                        self.home_rows.push(shelf);
                        self.home_marks.push(mark);
                    }
                    model
                }
            };
            self.home_models.push(model);
            self.home_targets.push(targets);
            self.home_cards.push(infos);
            self.home_more.push(more);
        }
        let Some(ui) = self.ui() else { return };
        ui.set_home_hint(hint.into());
        while self.home_rows.row_count() > count {
            self.home_rows.remove(self.home_rows.row_count() - 1);
        }
        self.home_marks.truncate(count);
    }

    /// Moods, genres, new releases and charts: from the disk at once, then fresh when stale.
    fn ensure_explore(&mut self) {
        if self.explore.is_none() {
            if let Some((explore, fresh)) = online::cached_explore() {
                self.explore = Some(explore);
                if fresh {
                    return;
                }
            }
        } else if self.explore.as_ref().is_some_and(|e| stats::now().saturating_sub(e.fetched) < 12 * 3600) {
            return;
        }
        if self.explore_loading {
            return;
        }
        self.explore_loading = true;
        online::explore(|result| {
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| {
                    app.explore_loading = false;
                    if let Ok(explore) = result {
                        app.explore = Some(explore);
                        app.home_soon();
                    }
                })
            });
        });
    }

    /// A YouTube Music list the home page shows as songs, fetched once.
    fn fetch_home_list(&mut self, target: Target) {
        let key = format!("home:{target:?}");
        if self.online_failed.contains(&key) || !self.online_pending.insert(key.clone()) {
            return;
        }
        online::list_for_home(target.clone(), move |result| {
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| {
                    app.online_pending.remove(&key);
                    match result {
                        Ok(list) => {
                            app.online_lists.insert(target, list);
                            app.home_soon();
                        }
                        Err(_) => {
                            app.online_failed.insert(key);
                        }
                    }
                })
            });
        });
    }

    /// A mood's or genre's page: its sections of playlists, as shelves.
    fn render_mood(&mut self, id: String) {
        self.home_online.clear();
        if let Some(ui) = self.ui() {
            ui.set_home_moods(ModelRc::default());
            ui.set_home_genres(ModelRc::default());
        }
        match self.mood_pages.get(&id).cloned() {
            Some(page) => {
                let rows: Vec<HomeRow> = page
                    .sections
                    .into_iter()
                    .map(|(name, cards)| (name, String::new(), cards.into_iter().map(|c| (c.clone(), HomeTarget::Card(c.target))).collect(), 0, None))
                    .collect();
                self.show_home_rows(rows, "");
            }
            None => {
                self.show_home_rows(Vec::new(), "");
                let key = format!("mood:{id}");
                if self.online_failed.contains(&key) || !self.online_pending.insert(key.clone()) {
                    return;
                }
                online::mood(id.clone(), move |result| {
                    let _ = slint::invoke_from_event_loop(move || {
                        with_app(|app| {
                            app.online_pending.remove(&key);
                            match result {
                                Ok(page) => {
                                    app.mood_pages.insert(id.clone(), page);
                                }
                                Err(error) => {
                                    app.online_failed.insert(key);
                                    app.notify(format!("YouTube: {error}"));
                                }
                            }
                            if matches!(&app.view, View::Mood(current, _) if *current == id) {
                                app.render();
                            }
                        })
                    });
                });
            }
        }
    }

    /// A mood chip (or genre tile) of Inicio.
    fn open_mood(&mut self, index: usize, genre: bool) {
        let Some(explore) = &self.explore else { return };
        let list = if genre { &explore.genres } else { &explore.moods };
        if let Some(mood) = list.get(index).cloned() {
            self.go(View::Mood(mood.id, mood.name));
        }
    }

    fn home_action(&mut self, shelf: usize, card: usize, action: &str) {
        let Some(target) = self.home_targets.get(shelf).and_then(|row| row.get(card)).cloned() else { return };
        match target {
            // "Reproducir" on a song plays it with the rest of its row, like a click.
            HomeTarget::Recent(_) | HomeTarget::Favorite(_) | HomeTarget::Online(..) if action == "play" => self.home_activate(shelf, card),
            HomeTarget::Online(list, i) => {
                if let Some(track) = self.home_online.get(list).and_then(|l| l.get(i)).cloned() {
                    self.track_action(track, action);
                }
            }
            HomeTarget::Recent(i) => {
                if let Some(track) = self.home_recent.get(i).cloned() {
                    self.track_action(track, action);
                }
            }
            HomeTarget::Favorite(i) => {
                if let Some(track) = self.home_favorites.get(i).cloned() {
                    self.track_action(track, action);
                }
            }
            HomeTarget::Card(target) => {
                let info = self.home_cards.get(shelf).and_then(|row| row.get(card)).cloned();
                self.card_target_action(target, info, action);
            }
        }
    }

    fn home_more(&mut self, shelf: usize) {
        if let Some(Some(view)) = self.home_more.get(shelf).cloned() {
            self.go(view);
        }
    }

    // ---- actions on online cards ------------------------------------------------------------

    fn shelf_action(&mut self, index: usize, action: &str) {
        if !self.shelf_radios.is_empty() {
            return self.radio_action(index, action);
        }
        if let Some(View::Smart(kind)) = self.shelf_views.get(index).cloned() {
            let tracks = self.tracks_of(&View::Smart(kind));
            return match action {
                "open" => self.go(View::Smart(kind)),
                "play" => self.play_list(tracks, 0, false),
                "shuffle" => self.play_list(tracks, 0, true),
                "play-next" => self.insert_next(tracks),
                "enqueue" => self.append(tracks),
                "save" => self.save_smart(kind),
                "recommend" => self.give_tracks(kind.name().to_string(), &tracks),
                other if other.starts_with(DROP_AT) => self.append_at(tracks, drop_place(other)),
                _ => {}
            };
        }
        let Some(card) = self.shelf_cards.get(index).cloned() else { return };
        self.card_target_action(card.target.clone(), Some(card), action);
    }

    /// What a card's menu or play button does.
    fn card_target_action(&mut self, target: Target, card: Option<online::Card>, action: &str) {
        match (action, &target) {
            ("open", Target::Artist(id)) => match id.strip_prefix(LOCAL_ARTIST) {
                Some(key) => self.go(View::Artist(key.to_string())),
                None => self.go(View::OnlineArtist(id.clone())),
            },
            ("open", _) => self.go(View::OnlineList(target)),
            ("follow", Target::Artist(id)) => {
                let Some(card) = card else { return };
                let channel = (!id.starts_with(LOCAL_ARTIST)).then(|| id.clone());
                self.set_follow(card.title, channel, card.thumbnail);
                self.render();
            }
            ("mix", Target::Artist(id)) => {
                if let Some(key) = id.strip_prefix(LOCAL_ARTIST) {
                    let name = card.map(|c| c.title).unwrap_or_else(|| key.to_string());
                    return self.artist_mix_by_name(name);
                }
                self.artist_mix(id.clone());
            }
            ("copy", _) => {
                let link = match &target {
                    Target::Artist(id) => format!("https://music.youtube.com/channel/{id}"),
                    Target::Playlist(id) | Target::Radio(id, _) => format!("https://music.youtube.com/playlist?list={id}"),
                    Target::Album(id) => format!("https://music.youtube.com/browse/{id}"),
                    Target::SongRadio(id, _) => format!("https://music.youtube.com/watch?v={id}&list=RDAMVM{id}"),
                    Target::Shared(ids, name) => share::parse(&format!("musica#s={ids}")).and_then(|g| match g { share::Gift::Songs { ids, by, .. } => share::Gift::Songs { ids, name: name.clone(), by }.link(), _ => None }).unwrap_or_default(),
                };
                #[cfg(feature = "desktop")]
                match arboard::Clipboard::new().and_then(|mut c| c.set_text(link)) {
                    Ok(()) => self.notify("Enlace copiado".into()),
                    Err(error) => self.notify(format!("No se pudo copiar: {error}")),
                }
                #[cfg(target_os = "android")]
                match android::copy_to_clipboard(&link) {
                    Ok(()) => self.notify("Enlace copiado".into()),
                    Err(error) => self.notify(format!("No se pudo copiar: {error}")),
                }
                #[cfg(all(not(feature = "desktop"), not(target_os = "android")))]
                let _ = link;
            }
            ("recommend", _) => self.give_target(target, card),
            (_, Target::Artist(_)) => {}
            _ => self.with_list(target, action.to_string()),
        }
    }

    /// Plays an artist's Mix (their page first, if it was not seen yet).
    fn artist_mix(&mut self, channel: String) {
        if let Some(page) = self.artist_pages.get(&channel) {
            match page.radio_id.clone() {
                Some(radio) => {
                    let name = page.name.clone();
                    self.with_list(Target::Radio(radio, name), "play".into());
                }
                None => self.notify("Este artista no tiene Mix".into()),
            }
            return;
        }
        online::artist(channel.clone(), move |result| {
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| match result {
                    Ok(page) => {
                        app.artist_pages.insert(channel.clone(), page);
                        app.artist_mix(channel);
                    }
                    Err(error) => app.notify(format!("YouTube: {error}")),
                })
            });
        });
    }

    fn artist_mix_by_name(&mut self, name: String) {
        online::find_artist(name.clone(), move |result| {
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| match result {
                    Ok(Some((id, _))) => app.artist_mix(id),
                    Ok(None) => app.notify(format!("No encontré a {name} en YouTube Music")),
                    Err(error) => app.notify(format!("YouTube: {error}")),
                })
            });
        });
    }

    /// Does `action` (play, shuffle, play-next, enqueue, save) with an online list's songs,
    /// fetching the list first when needed.
    fn with_list(&mut self, target: Target, action: String) {
        if let Some(list) = self.online_lists.get(&target).cloned() {
            let tracks: Vec<Track> = list.tracks.iter().map(|t| self.yt_track(t)).collect();
            match action.as_str() {
                "play" => {
                    self.play_list(tracks, 0, false);
                    self.notify(format!("Reproduciendo «{}»", list.name));
                }
                "shuffle" => self.play_list(tracks, 0, true),
                "play-next" => self.insert_next(tracks),
                "enqueue" => self.append(tracks),
                other if other.starts_with(DROP_AT) => self.append_at(tracks, drop_place(other)),
                "save" => self.save_online_list(&target),
                _ => {}
            }
            return;
        }
        self.notify("Cargando de YouTube Music…".into());
        online::list(target.clone(), move |result| {
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| match result {
                    Ok(list) => {
                        app.online_lists.insert(target.clone(), list);
                        app.with_list(target, action);
                    }
                    Err(error) => app.notify(format!("YouTube: {error}")),
                })
            });
        });
    }

    /// A mix built from one song (YouTube Music's "Comenzar mix"). A song only on disk is
    /// looked up on YouTube first.
    fn song_mix(&mut self, track: &Track) {
        let id = match &track.source {
            Source::YouTube { id, .. } => Some(id.clone()),
            Source::File(path) => self.yt_ids.get(path).cloned(),
        };
        let title = track.title.clone();
        if let Some(id) = id {
            return self.with_list(Target::SongRadio(id, title), "play".into());
        }
        self.notify(format!("Buscando «{title}» en YouTube Music…"));
        online::search(format!("{} {}", track.artist, track.title), move |result| {
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| match result.map(|found| found.tracks.into_iter().next()) {
                    Ok(Some(first)) => app.with_list(Target::SongRadio(first.id, title), "play".into()),
                    Ok(None) => app.notify(format!("No encontré «{title}» en YouTube Music")),
                    Err(error) => app.notify(format!("YouTube: {error}")),
                })
            });
        });
    }

    fn home_activate(&mut self, shelf: usize, card: usize) {
        let Some(target) = self.home_targets.get(shelf).and_then(|row| row.get(card)).cloned() else { return };
        match target {
            HomeTarget::Recent(i) => {
                let tracks = self.home_recent.clone();
                self.play_list(tracks, i, false);
            }
            HomeTarget::Favorite(i) => {
                let tracks = self.home_favorites.clone();
                self.play_list(tracks, i, false);
            }
            HomeTarget::Card(Target::Artist(id)) => match id.strip_prefix(LOCAL_ARTIST) {
                Some(key) => self.go(View::Artist(key.to_string())),
                None => self.go(View::OnlineArtist(id)),
            },
            HomeTarget::Card(target) => self.go(View::OnlineList(target)),
            HomeTarget::Online(list, i) => {
                if let Some(tracks) = self.home_online.get(list).cloned() {
                    self.play_list(tracks, i, false);
                }
            }
        }
    }

    /// "Buenos días" / "Buenas tardes" / "Buenas noches", by the local clock.
    /// Plays something that fits the hour, without asking anything.
    fn surprise(&mut self) {
        let favorites: Vec<Track> = self.tracks_of(&View::Playlist(playlists::FAVORITES));
        let library: Vec<Track> = self.songs.iter().map(Track::from_song).collect();
        let keyed = |tracks: &[Track]| -> Vec<surprise::Keyed> { tracks.iter().map(|t| (self.song_key(&t.source), t.artist.clone(), t.to_item())).collect() };
        let (favorites, library) = (keyed(&favorites), keyed(&library));
        let offset = self.utc_offset;
        std::thread::spawn(move || {
            let mut seed = random_seed() | 1;
            let rank = move || {
                // xorshift64*
                seed ^= seed >> 12;
                seed ^= seed << 25;
                seed ^= seed >> 27;
                (seed.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
            };
            let items = surprise::pick(&stats::load(), favorites, library, stats::now(), offset, rank);
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| {
                    if items.is_empty() {
                        return app.notify("Aún no hay música para elegir. Busca una canción o añade una carpeta".into());
                    }
                    let library = app.library_map();
                    let tracks = items.iter().map(|i| Track::from_item(i, app.settings.prefer_opus, &library)).collect();
                    app.play_list(tracks, 0, false);
                })
            });
        });
    }

    fn greeting(&self) -> &'static str {
        let hour = ((stats::now() as i64 + self.utc_offset).rem_euclid(86_400)) / 3600;
        match hour {
            5..=11 => "Buenos días",
            12..=18 => "Buenas tardes",
            _ => "Buenas noches",
        }
    }

    // ---- listening statistics --------------------------------------------------------------

    /// A track started sounding: the previous listen is recorded and this one begins.
    fn begin_listen(&mut self, id: TrackId, duration: f64) {
        self.end_listen(false);
        if !self.settings.stats {
            return;
        }
        let Some(track) = self.ids.get(&id).and_then(|&i| self.queue.get(i)).cloned() else { return };
        self.listening = Some(Listening {
            id,
            key: self.song_key(&track.source),
            duration: if duration > 0.0 { duration } else { track.duration },
            track,
            started: stats::now(),
            heard: 0.0,
            last: 0.0,
        });
    }

    fn listen_progress(&mut self, id: TrackId, position: f64, duration: f64) {
        let Some(listen) = self.listening.as_mut().filter(|l| l.id == id) else { return };
        // Normal playback moves a fraction of a second per tick; a seek jumps and counts nothing.
        let step = position - listen.last;
        if step > 0.0 && step <= 2.0 {
            listen.heard += step;
        }
        listen.last = position;
        if duration > 0.0 {
            listen.duration = duration;
        }
    }

    /// Records the current listen (a second or more), counted as a play after 30 s or half.
    fn end_listen(&mut self, wait: bool) {
        let Some(listen) = self.listening.take() else { return };
        if listen.heard < 1.0 {
            return;
        }
        let needed = if listen.duration > 0.0 { stats::COUNT_AFTER.min(listen.duration * 0.5) } else { stats::COUNT_AFTER };
        let genre = match &listen.track.source {
            Source::File(path) => self.songs.iter().find(|s| &s.path == path).map(|s| s.genre.clone()).unwrap_or_default(),
            Source::YouTube { .. } => String::new(),
        };
        let record = stats::Listen {
            t: listen.started,
            k: listen.key.clone(),
            title: listen.track.title.clone(),
            artist: listen.track.artist.clone(),
            genre,
            secs: listen.heard as f32,
            counted: listen.heard >= needed,
            item: listen.track.to_item(),
        };
        self.song_stats.entry(listen.key).or_default().add(&record);
        self.home_stamp = None;
        self.smart_stale = true;
        stats::record(record, wait);
    }

    /// "12 veces · 41 min · ayer" for a row's menu.
    fn stats_line(&self, track: &Track) -> String {
        if self.song_stats.is_empty() {
            return String::new();
        }
        self.song_stats.get(&self.song_key(&track.source)).map(|s| s.line(stats::now(), self.utc_offset)).unwrap_or_default()
    }

    /// Recomputes the statistics view in the background (the whole history is read each time:
    /// a year of heavy listening is about a megabyte).
    fn refresh_stats(&mut self) {
        let Some(ui) = self.ui() else { return };
        ui.set_stats_period(self.stats_period as i32);
        if !self.settings.stats {
            return;
        }
        ui.set_stats_loading(true);
        let days = stats::PERIODS[self.stats_period].1;
        let offset = self.utc_offset;
        std::thread::spawn(move || {
            let summary = stats::summarize(&stats::load(), days, stats::now(), offset, index::split_artists);
            let _ = slint::invoke_from_event_loop(move || with_app(|app| app.show_stats(summary)));
        });
    }

    fn show_stats(&mut self, summary: stats::Summary) {
        let Some(ui) = self.ui() else { return };
        ui.set_stats_loading(false);
        ui.set_stats_tiles(strings([
            stats::duration(summary.secs).replace("menos de 1 min", "0 min"),
            summary.plays.to_string(),
            summary.songs.to_string(),
            summary.streak.to_string(),
        ]));
        let library = self.library_map();
        let prefer_opus = self.settings.prefer_opus;
        let tracks: Vec<Option<Track>> = summary
            .tracks
            .iter()
            .chain(&summary.artists)
            .map(|top| top.item.as_ref().map(|item| Track::from_item(item, prefer_opus, &library)))
            .collect();
        drop(library);
        let value = |top: &stats::Top| {
            let times = match top.plays {
                1 => "1 vez".to_string(),
                n => format!("{n} veces"),
            };
            format!("{times} · {}", stats::duration(top.secs))
        };
        let share = |top: &stats::Top, first: Option<&stats::Top>| match first {
            Some(first) if first.plays > 0 => top.plays as f32 / first.plays as f32,
            Some(first) if first.secs > 0.0 => (top.secs / first.secs) as f32,
            _ => 0.0,
        };
        self.stats_art.clear();
        self.stats_tracks.clear();
        let mut songs = Vec::new();
        for (row, top) in summary.tracks.iter().enumerate() {
            let track = tracks[row].clone();
            let art = track.as_ref().and_then(|t| self.art_for(&t.art_key, &t.art));
            if let (None, Some(t)) = (&art, &track) {
                self.stats_art.push((0, row, t.art_key.clone()));
            }
            songs.push(StatRow {
                title: top.title.as_str().into(),
                subtitle: top.subtitle.as_str().into(),
                value: value(top).into(),
                has_cover: art.is_some(),
                cover: art.unwrap_or_default(),
                share: share(top, summary.tracks.first()),
                round: false,
            });
            if let Some(track) = track {
                self.stats_tracks.push(track);
            }
        }
        let mut artists = Vec::new();
        for (row, top) in summary.artists.iter().enumerate() {
            let track = tracks[summary.tracks.len() + row].clone();
            let art = track.as_ref().and_then(|t| self.art_for(&t.art_key, &t.art));
            if let (None, Some(t)) = (&art, &track) {
                self.stats_art.push((1, row, t.art_key.clone()));
            }
            artists.push(StatRow {
                title: top.title.as_str().into(),
                subtitle: top.subtitle.as_str().into(),
                value: value(top).into(),
                has_cover: art.is_some(),
                cover: art.unwrap_or_default(),
                share: share(top, summary.artists.first()),
                round: true,
            });
        }
        self.stats_artist_names = summary.artists.iter().map(|a| a.title.clone()).collect();
        let genres: Vec<StatRow> = summary
            .genres
            .iter()
            .map(|top| StatRow {
                title: top.title.as_str().into(),
                subtitle: SharedString::new(),
                value: value(top).into(),
                cover: Image::default(),
                has_cover: false,
                share: share(top, summary.genres.first()),
                round: false,
            })
            .collect();
        self.stats_songs.set_vec(songs);
        self.stats_artists.set_vec(artists);
        ui.set_stats_genres(ModelRc::new(VecModel::from(genres)));
    }

    /// An artist from the statistics: their library page, or YouTube Music when not in it.
    fn open_stats_artist(&mut self, row: usize) {
        let Some(name) = self.stats_artist_names.get(row).cloned() else { return };
        let key = normalize(&name);
        if self.group_list(&View::Artists).iter().any(|g| g.key == key) {
            self.go(View::Artist(key));
        } else {
            self.open_artist_named(name);
        }
    }

    // ---- files from Explorer ----------------------------------------------------------------------

    /// What a later launch of Koda sent (see platform::first_instance): files to open, or "show".
    fn instance_message(&mut self, message: String) {
        let mut lines = message.lines();
        let kind = lines.next().unwrap_or("show").to_string();
        if kind == "link" {
            let link = lines.next().unwrap_or_default().to_string();
            self.show_main();
            if let Some(ui) = self.ui() {
                platform::bring_to_front(ui.window());
            }
            if !self.jam_invited(&link) {
                self.notify("Esta invitación no está completa. Pide que te la manden otra vez".into());
            }
            return;
        }
        let paths: Vec<PathBuf> = lines.map(PathBuf::from).filter(|p| p.exists()).collect();
        if !self.big_picture {
            self.show_main();
        }
        if let Some(ui) = self.ui() {
            platform::bring_to_front(ui.window());
        }
        if !paths.is_empty() {
            self.open_paths(paths, kind == "enqueue");
        }
    }

    /// Files (or folders) from Explorer: a double click, "Abrir con", "Añadir a la cola de Koda" or
    /// dropped on the window. With several selected, Explorer starts Koda once per file, so they
    /// gather for a moment into one list.
    fn open_paths(&mut self, paths: Vec<PathBuf>, enqueue: bool) {
        let mut files = Vec::new();
        for path in paths {
            if path.is_dir() {
                let mut inside: Vec<PathBuf> = walkdir::WalkDir::new(&path).into_iter().flatten().map(|e| e.into_path()).filter(|p| library::is_audio(p)).collect();
                inside.sort();
                files.extend(inside);
            } else if library::is_audio(&path) {
                files.push(path);
            }
        }
        if files.is_empty() {
            return self.notify("No es un archivo de audio".into());
        }
        if self.pending_open.is_empty() {
            self.pending_enqueue = enqueue;
        }
        self.pending_open.extend(files);
        self.open_timer.start(TimerMode::SingleShot, Duration::from_millis(450), || with_app(|app| app.flush_open()));
    }

    fn flush_open(&mut self) {
        let paths = std::mem::take(&mut self.pending_open);
        if paths.is_empty() {
            return;
        }
        let known = self.library_map();
        let tracks: Vec<Track> = paths.iter().map(|p| Track::from_path(p, &known)).collect();
        drop(known);
        let count = tracks.len();
        if self.pending_enqueue && self.index.is_some() {
            self.append(tracks);
            return self.notify(if count == 1 { "Añadida a la cola".into() } else { format!("{count} canciones añadidas a la cola") });
        }
        // Like VLC: the list is just what was opened.
        self.play_list(tracks, 0, false);
        // In the mode Koda was left in: Big Picture (in its window or full screen), or the
        // normal window with the queue showing.
        if self.settings.last_big_picture {
            Timer::single_shot(Duration::from_millis(500), || with_app(|app| app.set_big_picture(true)));
        } else if let Some(ui) = self.ui() {
            if !ui.get_queue_open() {
                ui.set_queue_open(true);
            }
        }
    }

    // ---- voice assistant -----------------------------------------------------------------------

    #[cfg(feature = "voice")]
    fn set_voice(&mut self, on: bool) {
        self.settings.voice = on;
        self.persist_soon();
        if on {
            self.start_voice();
        } else {
            self.assistant = None;
            self.voice_hotkey = None;
            self.unduck();
            self.voice_feedback(0, String::new());
            if let Some(ui) = self.ui() {
                ui.set_voice_status(SharedString::new());
                ui.set_voice_progress(-1.0);
            }
        }
        self.push_settings();
    }

    #[cfg(feature = "voice")]
    fn start_voice(&mut self) {
        let microphones = voice::microphones();
        let microphone = if self.settings.voice_mic.is_empty() || !microphones.contains(&self.settings.voice_mic) { String::new() } else { self.settings.voice_mic.clone() };
        if let Some(ui) = self.ui() {
            let mut names = vec!["Predeterminado de Windows".to_string()];
            names.extend(microphones.iter().cloned());
            let index = microphones.iter().position(|m| *m == microphone).map_or(0, |i| i + 1);
            ui.set_voice_mics(strings(names));
            ui.set_set_voice_mic(index as i32);
            ui.set_voice_status("Preparando…".into());
        }
        let assistant = voice::Assistant::start(microphone, |event| {
            let _ = slint::invoke_from_event_loop(move || with_app(|app| app.voice_event(event)));
        });
        assistant.set_vocabulary(self.voice_vocabulary());
        self.assistant = Some(assistant);
        self.voice_hotkey = if self.settings.voice_hotkey {
            platform::Hotkey::register(|| {
                let _ = slint::invoke_from_event_loop(|| {
                    with_app(|app| {
                        if let Some(assistant) = &app.assistant {
                            assistant.listen_now();
                        }
                    })
                });
            })
        } else {
            None
        };
    }

    /// Artist names Whisper should expect, the ones listened to most first (plays weigh more
    /// than songs owned; followed artists count too): it spells them right then.
    #[cfg(feature = "voice")]
    fn voice_vocabulary(&self) -> String {
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for song in &self.songs {
            let plays = self.song_stats.get(&self.song_key(&Source::File(song.path.clone()))).map_or(0, |s| s.plays as usize);
            for artist in song.artist.split([',', '&']) {
                let artist = artist.trim();
                if !artist.is_empty() {
                    *counts.entry(artist).or_default() += 1 + 3 * plays;
                }
            }
        }
        for followed in &self.followed {
            *counts.entry(followed.name.as_str()).or_default() += 50;
        }
        let mut list: Vec<(&str, usize)> = counts.into_iter().collect();
        list.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        list.into_iter().take(40).map(|(name, _)| name).collect::<Vec<_>>().join(", ")
    }

    #[cfg(feature = "voice")]
    fn voice_event(&mut self, event: voice::Event) {
        if self.assistant.is_none() {
            return;
        }
        let Some(ui) = self.ui() else { return };
        match event {
            voice::Event::Status(text) => ui.set_voice_status(text.into()),
            voice::Event::Progress(progress) => ui.set_voice_progress(progress.unwrap_or(-1.0)),
            voice::Event::Ready => {
                let hint = if self.settings.voice_hotkey { " (o pulsa Ctrl+Alt+K)" } else { "" };
                ui.set_voice_status(format!("Listo: di «Oye Koda» y lo que quieras{hint}.").into());
                ui.set_voice_size(format_size(voice::size_on_disk()).into());
            }
            voice::Event::Failed(error) => {
                ui.set_voice_status(error.into());
                ui.set_voice_progress(-1.0);
                self.unduck();
                self.voice_feedback(0, String::new());
                // Turned off and on again (or a restart) tries again.
                self.assistant = None;
                self.voice_hotkey = None;
            }
            voice::Event::Listening => {
                self.duck();
                self.voice_feedback(1, "Te escucho…".into());
            }
            voice::Event::Thinking => self.voice_feedback(2, "Un momento…".into()),
            voice::Event::Heard(text, intent) => {
                self.unduck();
                // Heard in conversation (no "Koda" in what was said, and no sense either): quietly
                // nothing, rather than "No entendí" in the middle of a chat.
                if matches!(intent, voice::Intent::Unknown(_)) && !intent::calls_koda(&text) {
                    voice::debug_log("ignorado: no llamaba a Koda");
                    return self.voice_feedback(0, String::new());
                }
                voice::debug_log(&format!("orden: {intent:?}"));
                self.voice_last = Some(Instant::now());
                let reply = self.voice_do(intent, &text);
                voice::debug_log(&format!("respuesta: {reply}"));
                self.voice_feedback(3, reply);
            }
            voice::Event::Missed => {
                self.unduck();
                self.voice_feedback(3, "No te escuché".into());
            }
        }
    }

    /// The capsule in the window and in the island: 0 hidden, 1 listening, 2 thinking, 3 answer.
    #[cfg(feature = "voice")]
    fn voice_feedback(&mut self, state: i32, text: String) {
        self.voice_seq += 1;
        if let Some(ui) = self.ui() {
            ui.set_voice_state(state);
            ui.set_voice_text(text.as_str().into());
        }
        #[cfg(feature = "desktop")]
        {
            self.island.set_voice_state(state);
            self.island.set_voice_text(text.into());
        }
        #[cfg(not(feature = "desktop"))]
        let _ = text;
        if state == 3 {
            let seq = self.voice_seq;
            Timer::single_shot(Duration::from_millis(2800), move || {
                with_app(|app| {
                    if app.voice_seq == seq {
                        app.voice_feedback(0, String::new());
                    }
                })
            });
        }
    }

    fn output_volume(&self, volume: f32) -> f32 {
        if std::env::var_os("ZUNO_MUTE").is_some() {
            0.0
        } else {
            volume / 100.0
        }
    }

    /// The music goes down while the assistant listens (Ajustes), and back up after: a smooth
    /// fade both ways (down in 0.4 s to 35 %, up a little slower), never a jump.
    fn duck(&mut self) {
        if !self.settings.voice_duck || self.voice_ducked {
            return;
        }
        self.voice_ducked = true;
        self.fade_music(0.35, 400);
    }

    fn unduck(&mut self) {
        if self.voice_ducked {
            self.voice_ducked = false;
            self.fade_music(1.0, 800);
        }
    }

    fn fade_music(&mut self, target: f32, millis: u64) {
        self.duck_fade = Some((self.duck_level, target, Instant::now(), Duration::from_millis(millis)));
        if !self.duck_timer.running() {
            self.duck_timer.start(TimerMode::Repeated, Duration::from_millis(16), || with_app(|app| app.fade_step()));
        }
    }

    fn fade_step(&mut self) {
        let Some((from, to, started, length)) = self.duck_fade else {
            self.duck_timer.stop();
            return;
        };
        let t = (started.elapsed().as_secs_f32() / length.as_secs_f32()).min(1.0);
        // Ease in and out.
        let eased = t * t * (3.0 - 2.0 * t);
        self.duck_level = from + (to - from) * eased;
        self.engine.send(Command::Volume(self.output_volume(self.settings.volume) * self.duck_level));
        if t >= 1.0 {
            self.duck_fade = None;
            self.duck_timer.stop();
        }
    }

    fn set_volume(&mut self, volume: f32) {
        if self.connect_remote_active {
            let v = volume.clamp(0.0, 200.0).round();
            self.remote_volume = v;
            self.remote_volume_edited_at = Some(Instant::now());
            if let Some(ui) = self.ui() {
                ui.set_volume(v);
            }
            #[cfg(target_os = "android")]
            android::set_remote_volume_state(true, v as i32);
            self.send_remote_cmd(connect::RemoteCmd::Volume(v));
            return;
        }
        let volume = volume.clamp(0.0, 200.0).round();
        self.settings.volume = volume;
        self.engine.send(Command::Volume(self.output_volume(volume) * self.duck_level));
        if let Some(ui) = self.ui() {
            ui.set_volume(volume);
        }
        self.refresh_limiter_status();
        self.persist_soon();
    }

    /// Does what was asked; returns the answer to show.
    #[cfg(feature = "voice")]
    fn voice_do(&mut self, intent: voice::Intent, text: &str) -> String {
        use voice::Intent as I;
        let current = self.index.and_then(|i| self.queue.get(i)).cloned();
        match intent {
            I::VolumeUp(step) => {
                self.set_volume(self.settings.volume + step);
                format!("Volumen {:.0} %", self.settings.volume)
            }
            I::VolumeDown(step) => {
                self.set_volume(self.settings.volume - step);
                format!("Volumen {:.0} %", self.settings.volume)
            }
            I::VolumeSet(volume) => {
                self.set_volume(volume);
                format!("Volumen {:.0} %", self.settings.volume)
            }
            I::Mute => {
                if self.settings.volume > 0.0 {
                    self.voice_unmute_to = Some(self.settings.volume);
                }
                self.set_volume(0.0);
                "Silencio".into()
            }
            I::Unmute => {
                let volume = self.voice_unmute_to.take().unwrap_or(60.0);
                self.set_volume(volume);
                format!("Volumen {volume:.0} %")
            }
            I::Next => {
                self.next();
                "Siguiente canción".into()
            }
            I::Previous => {
                self.previous();
                "Canción anterior".into()
            }
            I::Pause => {
                if self.playing && !self.jam_toggles() {
                    self.engine.send(Command::Pause);
                }
                "En pausa".into()
            }
            I::Resume => {
                if !self.playing {
                    self.toggle_play();
                }
                "Reproduciendo".into()
            }
            I::Restart => {
                self.engine.send(Command::Seek(0.0));
                "Desde el principio".into()
            }
            I::Like | I::Unlike => {
                let want = matches!(intent, I::Like);
                let Some(track) = current else { return "No suena nada".into() };
                if self.is_favorite(&track) != want {
                    self.toggle_favorite(&track);
                }
                if want { "Guardada en Mis favoritos".into() } else { "Quitada de Mis favoritos".into() }
            }
            I::Shuffle => {
                let said = intent::normalise(text);
                let off = ["desactiv", "quita", "apaga", "sin "].iter().any(|w| said.contains(w));
                let on = !off && ["activ", "pon ", "enciende", "mezcla"].iter().any(|w| said.contains(w));
                if (off && self.settings.shuffle) || (on && !self.settings.shuffle) || (!on && !off) {
                    self.toggle_shuffle();
                }
                if self.settings.shuffle { "Aleatorio activado".into() } else { "Aleatorio desactivado".into() }
            }
            I::Repeat => {
                let said = intent::normalise(text);
                let off = ["desactiv", "quita", "apaga", "sin "].iter().any(|w| said.contains(w));
                // "Repite esta", "en bucle": this song; "repite la lista": the list; off: no repeat.
                let wanted = if off {
                    0
                } else if said.contains("lista") || said.contains("todo") {
                    1
                } else {
                    2
                };
                for _ in 0..3 {
                    if self.settings.repeat == wanted {
                        break;
                    }
                    self.cycle_repeat();
                }
                match self.settings.repeat {
                    1 => "Repetir la lista".into(),
                    2 => "Repetir esta canción".into(),
                    _ => "Sin repetir".into(),
                }
            }
            I::Lyrics => {
                if self.big_picture {
                    self.settings.big_lyrics = !self.settings.big_lyrics;
                    self.persist_soon();
                    self.push_settings();
                    self.ensure_lyrics();
                } else {
                    let open = !self.lyrics_open;
                    if let Some(ui) = self.ui() {
                        ui.set_lyrics_open(open);
                    }
                    self.lyrics_toggled(open);
                }
                "Letra".into()
            }
            I::FullScreen => {
                // "Pantalla completa" means the whole screen, even if Big Picture was last left
                // in its window ("big picture" / "modo cine" keep that choice).
                let said = intent::normalise(text);
                let whole = said.contains("pantalla completa") || said.contains("full screen") || said.contains("fullscreen");
                if whole && self.settings.big_windowed {
                    self.settings.big_windowed = false;
                    self.persist_soon();
                    self.push_settings();
                }
                if self.big_picture {
                    if let Some(ui) = self.ui() {
                        ui.window().set_fullscreen(!self.settings.big_windowed);
                    }
                } else {
                    self.set_big_picture(true);
                }
                "Pantalla completa".into()
            }
            I::ExitFullScreen => {
                self.set_big_picture(false);
                "Vista normal".into()
            }
            I::WhatsPlaying => match current {
                Some(track) => format!("Suena «{}» de {}", track.title, track.artist),
                None => "No suena nada".into(),
            },
            I::Play(query) => self.voice_play(&query),
            I::PlayFavorites => {
                let tracks = self.tracks_of(&View::Playlist(playlists::FAVORITES));
                if tracks.is_empty() {
                    return "Aún no tienes favoritos".into();
                }
                self.play_list(tracks, 0, true);
                "Tus favoritos, en aleatorio".into()
            }
            I::PlayLibrary => {
                if self.songs.is_empty() {
                    return "Tu biblioteca está vacía".into();
                }
                let tracks: Vec<Track> = self.songs.iter().map(Track::from_song).collect();
                self.play_list(tracks, 0, true);
                "Tu música, en aleatorio".into()
            }
            I::Mix(query) => {
                if query.is_empty() {
                    let Some(track) = current else { return "No suena nada".into() };
                    self.song_mix(&track);
                    format!("Mix de «{}»", track.title)
                } else {
                    // A misheard name ("deathpilly lex") snaps to the artist it sounds like.
                    let name = self.sounds_like_artist(&intent::normalise(&query)).unwrap_or(query);
                    self.artist_mix_by_name(name.clone());
                    format!("Mix de {name}")
                }
            }
            I::Unknown(heard) => {
                // Just a name ("Foster The People"): that artist, if it is one of the library's.
                match self.sounds_like_artist(&heard).filter(|_| !heard.is_empty() && heard.split(' ').count() <= 5) {
                    Some(name) if similarity(&heard, &intent::normalise(&name)) >= 0.6 => self.voice_play(&name),
                    _ => {
                        // "…por lo que, Don Bidon, de A$AP Rocky": the end of what was said may name
                        // a song of the library clearly enough.
                        let words: Vec<&str> = heard.split(' ').collect();
                        // An artist at the end ("…homba pix the foster the people"): theirs, or
                        // their mix when a word sounds like one ("mix", "pix", "miks").
                        let artist = (0..words.len().min(6)).find_map(|k| {
                            let tail = words[k..].join(" ");
                            let tail = tail.strip_prefix("the ").or_else(|| tail.strip_prefix("de ")).unwrap_or(&tail).to_string();
                            self.sounds_like_artist(&tail).filter(|name| similarity(&tail, &intent::normalise(name)) >= 0.85)
                        });
                        if let Some(name) = artist {
                            let mixish = words.iter().any(|w| matches!(*w, "mix" | "pix" | "miks" | "mics" | "mis" | "radio"));
                            return if mixish {
                                self.artist_mix_by_name(name.clone());
                                format!("Mix de {name}")
                            } else {
                                self.voice_play(&name)
                            };
                        }
                        let found = (0..words.len().min(6))
                            .filter_map(|k| self.best_song(&spoken(&words[k..].join(" "))))
                            .max_by(|a, b| a.0.total_cmp(&b.0))
                            .filter(|(score, _)| *score >= 0.9);
                        match found {
                            Some((_, index)) => {
                                let tracks: Vec<Track> = self.songs.iter().map(Track::from_song).collect();
                                let title = self.songs[index].title.clone();
                                self.play_list(tracks, index, false);
                                format!("Reproduciendo «{title}»")
                            }
                            None => format!("No entendí «{}»", text.trim().trim_end_matches('.')),
                        }
                    }
                }
            }
        }
    }

    /// The library (or followed) artist a heard name sounds like, if one is close enough.
    fn sounds_like_artist(&self, heard: &str) -> Option<String> {
        let heard_sound = phonetic(heard);
        let mut best: Option<(f32, String)> = None;
        let names = self
            .songs
            .iter()
            .flat_map(|s| s.artist.split([',', '&']).map(|a| a.trim().to_string()).collect::<Vec<_>>())
            .chain(self.followed.iter().map(|f| f.name.clone()));
        for name in names {
            let normal = intent::normalise(&name);
            let score = similarity(heard, &normal).max(sound_alike(&heard_sound, &phonetic(&normal)));
            if best.as_ref().is_none_or(|(b, _)| score > *b) {
                best = Some((score, name));
            }
        }
        best.filter(|(score, _)| *score >= 0.6).map(|(_, name)| name)
    }

    /// "Pon Easier de 5 Seconds of Summer", "pon algo de Coldplay": the library first (a song by
    /// its title, or everything by an artist), then YouTube Music.
    /// The library song a spoken name means: "100 drums de amaarae" (100DRUM), "don bidon de a$ap
    /// rocky" (Don't Be Dumb). A strong title wins even if the artist came out wrong.
    fn best_song(&self, q: &str) -> Option<(f32, usize)> {
        let split = q.rsplit_once(" de ").or_else(|| q.rsplit_once(" the "));
        let mut best: Option<(f32, usize)> = None;
        for (i, song) in self.songs.iter().enumerate() {
            // Each part counts: "DON'T BE DUMB / TRIP BABY", "AIR FORCE (BLACK DEMARCO)".
            let mut parts: Vec<String> = song.title.split(['/', '|', '(', ')']).map(|p| bare_title(&intent::normalise(p))).filter(|p| !p.is_empty()).collect();
            parts.push(bare_title(&intent::normalise(&song.title)));
            let mut song_best = 0.0f32;
            for title in &parts {
            let title = title.as_str();
            let score = match split {
                Some((t, a)) => {
                    let artist = intent::normalise(&song.artist);
                    let by_title = name_score(t, title);
                    (0.6 * by_title + 0.4 * name_score(a, &artist)).max(0.9 * by_title).max(name_score(q, title))
                }
                None => {
                    // No "de": "100 drums amaray" may still be the title then the artist, split
                    // anywhere, or both run together.
                    let artist = intent::normalise(&song.artist);
                    let words: Vec<&str> = q.split(' ').collect();
                    let mut score = name_score(q, title).max(0.9 * name_score(q, &format!("{title} {artist}")));
                    for k in 1..words.len() {
                        let (t, a) = (words[..k].join(" "), words[k..].join(" "));
                        let by_title = name_score(&t, title);
                        score = score.max(0.6 * by_title + 0.4 * name_score(&a, &artist));
                    }
                    score
                }
            };
            song_best = song_best.max(score);
            }
            if best.is_none_or(|(b, _)| song_best > b) {
                best = Some((song_best, i));
            }
        }
        best
    }

    #[cfg(feature = "voice")]
    fn voice_play(&mut self, query: &str) -> String {
        // "ánbum", "albun": "álbum" misheard.
        let q = spoken(&intent::normalise(query))
            .split(' ')
            .map(|w| if matches!(w, "anbum" | "albun" | "ambum" | "albo" | "abum") { "album" } else { w })
            .collect::<Vec<_>>()
            .join(" ");
        // "el álbum Sacred Hearts Club (de Foster The People)": an album of the library, matched by
        // its words or by how it sounds ("sacrite herz" ≈ "sacred hearts"), played in order.
        if let Some(rest) = ["el album de ", "album de ", "el album ", "album ", "el disco de ", "disco de ", "el disco "].iter().find_map(|p| q.strip_prefix(p)) {
            // The artist, when the library knows them, comes out of the album's name whatever joins
            // them ("sacred hair snoop the foster the people"); else the last "de" / "the".
            let known = self
                .songs
                .iter()
                .flat_map(|s| s.artist.split([',', '&']).map(|a| intent::normalise(a.trim())).collect::<Vec<_>>())
                .filter(|a| a.len() >= 4 && rest.contains(a.as_str()))
                .max_by_key(|a| a.len());
            let (album_q, artist_q) = match known {
                Some(artist) => {
                    let album = rest.replace(&artist, " ");
                    let album = album.trim().trim_end_matches(" de").trim_end_matches(" the").trim_end_matches(" del").trim().to_string();
                    (album, Some(artist))
                }
                None => match rest.rsplit_once(" de ").or_else(|| rest.rsplit_once(" the ")) {
                    Some((album, artist)) => (album.to_string(), Some(artist.to_string())),
                    None => (rest.to_string(), None),
                },
            };
            let mut best: Option<(f32, usize)> = None;
            for (i, song) in self.songs.iter().enumerate() {
                if song.album.is_empty() {
                    continue;
                }
                let album = intent::normalise(&song.album);
                let bare = bare_title(&album);
                let mut score = name_score(&album_q, &bare).max(part_of(&album_q, &album));
                if let Some(artist) = &artist_q {
                    let by = intent::normalise(&song.artist);
                    score = (0.75 * score + 0.25 * name_score(artist, &by)).max(0.9 * score);
                }
                if best.is_none_or(|(b, _)| score > b) {
                    best = Some((score, i));
                }
            }
            if let Some((_, index)) = best.filter(|(score, _)| *score >= 0.6) {
                let song = &self.songs[index];
                let name = song.album.clone();
                // A soundtrack split in singles ("X (from GTAVI: The Album)"): every song whose
                // album names it.
                let part = album_q.replace(' ', "");
                let many: Vec<Track> = if part.len() >= 4 {
                    self.songs.iter().filter(|s| intent::normalise(&s.album).replace(' ', "").contains(&part)).map(Track::from_song).collect()
                } else {
                    Vec::new()
                };
                if many.len() > 1 {
                    self.play_list(many, 0, false);
                    return format!("Reproduciendo «{}»", album_q.to_uppercase());
                }
                let tracks = self.tracks_of(&View::Album(song.album_key()));
                if !tracks.is_empty() {
                    self.play_list(tracks, 0, false);
                    return format!("Reproduciendo el álbum «{name}»");
                }
            }
            // Not owned: the album itself from YouTube Music (whole, in order), not a mix.
            let wanted = match &artist_q {
                Some(artist) => format!("{album_q} {artist}"),
                None => album_q.clone(),
            };
            let shown = album_q.clone();
            online::search_album(wanted, move |result| {
                let _ = slint::invoke_from_event_loop(move || {
                    with_app(|app| match result {
                        Ok(Some(card)) => {
                            app.voice_feedback(3, format!("Álbum «{}»", card.title));
                            app.with_list(card.target, "play".into());
                        }
                        Ok(None) => app.voice_feedback(3, format!("No encontré el álbum «{shown}»")),
                        Err(_) => app.voice_feedback(3, "YouTube Music no respondió".into()),
                    })
                });
            });
            return format!("Buscando el álbum «{album_q}»…");
        }
        let (title_q, artist_q) = match q.rsplit_once(" de ") {
            Some((title, artist)) => (title.to_string(), Some(artist.to_string())),
            None => (q.clone(), None),
        };
        // An artist on its own: everything by them, shuffled.
        let by_artist: Vec<usize> = self
            .songs
            .iter()
            .enumerate()
            .filter(|(_, s)| artist_q.is_none() && s.artist.split([',', '&']).any(|a| similarity(&q, &intent::normalise(a)) >= 0.85))
            .map(|(i, _)| i)
            .collect();
        let _ = &title_q;
        // An artist of the library named in the request ("don bidon a$ap rocky don bidon"): look
        // only among their songs, where a looser likeness is enough.
        let mut named: Option<(String, Vec<usize>)> = None;
        for song in &self.songs {
            for artist in song.artist.split([',', '&']) {
                let normal = intent::normalise(artist.trim());
                if normal.len() >= 4 && q.contains(&normal) && named.as_ref().is_none_or(|(n, _)| normal.len() > n.len()) {
                    named = Some((normal, Vec::new()));
                }
            }
        }
        if let Some((artist, _)) = named {
            let rest = q.replace(&artist, " ");
            // Words once each, without the joining "de" / "the".
            let mut seen = HashSet::new();
            let rest: Vec<&str> = rest.split(' ').filter(|w| !w.is_empty() && !matches!(*w, "de" | "the" | "del") && seen.insert(*w)).collect();
            let rest = rest.join(" ");
            let mut best: Option<(f32, usize)> = None;
            for (i, song) in self.songs.iter().enumerate() {
                if !song.artist.split([',', '&']).any(|a| intent::normalise(a.trim()) == artist) {
                    continue;
                }
                for part in song.title.split(['/', '|', '(', ')']) {
                    let score = name_score(&rest, &bare_title(&intent::normalise(part)));
                    if best.is_none_or(|(b, _)| score > b) {
                        best = Some((score, i));
                    }
                }
            }
            if let Some((_, index)) = best.filter(|(score, _)| *score >= 0.55 && !rest.is_empty()) {
                let tracks: Vec<Track> = self.songs.iter().map(Track::from_song).collect();
                let title = self.songs[index].title.clone();
                self.play_list(tracks, index, false);
                return format!("Reproduciendo «{title}»");
            }
        }
        let best = self.best_song(&q);
        if let Some((score, index)) = best.filter(|(s, _)| *s >= 0.78) {
            if by_artist.is_empty() || score >= 0.95 {
                let tracks: Vec<Track> = self.songs.iter().map(Track::from_song).collect();
                let song = &self.songs[index];
                let answer = format!("Reproduciendo «{}»", song.title);
                self.play_list(tracks, index, false);
                return answer;
            }
        }
        if !by_artist.is_empty() {
            let name = self.songs[by_artist[0]].artist.split([',', '&']).find(|a| similarity(&q, &intent::normalise(a)) >= 0.85).unwrap_or(query).trim().to_string();
            let tracks: Vec<Track> = by_artist.iter().map(|&i| Track::from_song(&self.songs[i])).collect();
            self.play_list(tracks, 0, true);
            return format!("Reproduciendo a {name}");
        }
        // Misheard? An English name said in Spanish ("escrímic" for Skrillex) still sounds like
        // one of the library's artists.
        if artist_q.is_none() {
            let heard = phonetic(&q);
            let mut best: Option<(f32, &str)> = None;
            for song in &self.songs {
                for artist in song.artist.split([',', '&']) {
                    let artist = artist.trim();
                    let score = sound_alike(&heard, &phonetic(&intent::normalise(artist)));
                    if best.is_none_or(|(b, _)| score > b) {
                        best = Some((score, artist));
                    }
                }
            }
            if let Some((_, artist)) = best.filter(|(score, _)| *score >= 0.6) {
                let name = artist.to_string();
                let wanted = intent::normalise(&name);
                let tracks: Vec<Track> = self
                    .songs
                    .iter()
                    .filter(|s| s.artist.split([',', '&']).any(|a| intent::normalise(a) == wanted))
                    .map(Track::from_song)
                    .collect();
                if !tracks.is_empty() {
                    self.play_list(tracks, 0, true);
                    return format!("Reproduciendo a {name}");
                }
            }
        }
        // Not in the library: YouTube Music, as a radio that starts with it.
        let shown = query.to_string();
        online::search(query.to_string(), move |result| {
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| match result.map(|found| found.tracks.into_iter().next()) {
                    Ok(Some(first)) => {
                        // The song asked for plays at once; its mix follows it.
                        let title = first.title.clone();
                        let id = first.id.clone();
                        let track = app.yt_track(&first);
                        app.play_list(vec![track], 0, false);
                        app.voice_feedback(3, format!("Reproduciendo «{title}»"));
                        online::list(Target::SongRadio(id.clone(), title), move |result| {
                            let _ = slint::invoke_from_event_loop(move || {
                                with_app(|app| {
                                    if let Ok(list) = result {
                                        let rest: Vec<Track> = list.tracks.iter().filter(|t| t.id != id).map(|t| app.yt_track(t)).collect();
                                        app.append(rest);
                                    }
                                })
                            });
                        });
                    }
                    Ok(None) => app.voice_feedback(3, format!("No encontré «{shown}»")),
                    Err(_) => app.voice_feedback(3, "YouTube Music no respondió".into()),
                })
            });
        });
        format!("Buscando «{query}»…")
    }

    // ---- the queue panel ---------------------------------------------------------------------

    fn remote_queue_track(&mut self, row: usize) -> Option<Track> {
        let entry = self.last_remote_state.as_ref()?.queue.get(row)?.clone();
        if let Some(id) = &entry.yt_id {
            let yt = YtTrack {
                id: id.clone(),
                title: entry.title.clone(),
                artist: entry.artist.clone(),
                album: entry.album.clone(),
                duration: entry.duration,
                thumbnail: entry.cover_url.clone(),
                artist_id: None,
            };
            return Some(self.yt_track(&yt));
        }
        if let Some(path) = self.match_fingerprint_path(&entry.artist, &entry.title, entry.duration) {
            let known = self.library_map();
            return Some(Track::from_path(&path, &known));
        }
        None
    }

    /// A queue row's menu: "a continuación" and "quitar" move or drop it in the queue itself;
    /// everything else is the song's own menu.
    fn queue_action(&mut self, row: usize, action: &str) {
        if action == "vote" {
            return self.jam_votes(row);
        }
        // «Subir» / «Bajar» one place (menu alternative to dragging; also on the remote queue).
        if matches!(action, "move-up" | "move-down") {
            let to = if action == "move-up" { row.checked_sub(1) } else { Some(row + 1) };
            if let Some(to) = to {
                self.queue_move(row, to);
            }
            return;
        }
        if self.connect_remote_active {
            match action {
                "play-next" => {
                    self.send_remote_cmd(connect::RemoteCmd::QueuePlayNext(row));
                    self.notify(format!("Movida a continuación en {}", self.there()));
                }
                "remove-queue" => {
                    self.send_remote_cmd(connect::RemoteCmd::QueueRemove(row));
                }
                other => {
                    if let Some(track) = self.remote_queue_track(row) {
                        self.track_action(track, other);
                    } else if other == "copy" {
                        if let Some(e) = self.last_remote_state.as_ref().and_then(|st| st.queue.get(row)) {
                            let label = format!("{} - {}", e.artist, e.title);
                            #[cfg(feature = "desktop")]
                            if arboard::Clipboard::new().and_then(|mut c| c.set_text(label)).is_ok() {
                                self.notify("Copiado al portapapeles".into());
                            }
                            #[cfg(target_os = "android")]
                            if android::copy_to_clipboard(&label).is_ok() {
                                self.notify("Copiado al portapapeles".into());
                            }
                            #[cfg(all(not(feature = "desktop"), not(target_os = "android")))]
                            let _ = label;
                        }
                    } else {
                        self.notify(format!("Esta canción solo está en {}. Sincroniza o descárgala para usar esta opción aquí", self.there()));
                    }
                }
            }
            return;
        }
        match action {
            "play-next" if self.jam_plays_next(row) => return,
            "remove-queue" if self.jam_removes(row) => return,
            _ => {}
        }
        let Some(&index) = self.order.get(row) else { return };
        match action {
            "play-next" => {
                let Some(current) = self.index else { return };
                let Some(at) = self.order.iter().position(|&i| i == current) else { return };
                if row == at {
                    return;
                }
                let item = self.order.remove(row);
                let at = self.order.iter().position(|&i| i == current).unwrap_or(0);
                self.order.insert(at + 1, item);
                self.queue_changed();
                self.notify("Sonará a continuación".into());
            }
            "remove-queue" => {
                if Some(index) == self.index {
                    return;
                }
                self.order.remove(row);
                self.queue_changed();
            }
            _ => {
                if let Some(track) = self.queue.get(index).cloned() {
                    self.track_action(track, action);
                }
            }
        }
    }

    /// A row dragged to a new place in the queue.
    fn queue_move(&mut self, from: usize, to: usize) {
        if self.connect_remote_active {
            if from != to {
                self.send_remote_cmd(connect::RemoteCmd::QueueMove { from, to });
            }
            return;
        }
        if self.jam_moves(from, to) || from >= self.order.len() || to >= self.order.len() || from == to {
            return;
        }
        let item = self.order.remove(from);
        self.order.insert(to, item);
        // Only that row moves: a new model would shift the list under the pointer.
        if self.queue_entries.row_count() == self.order.len() {
            let entry = self.queue_entries.remove(from);
            self.queue_entries.insert(to, entry);
            self.push_queue_at();
            self.push_up_next();
        } else {
            self.render_queue();
        }
        if let Some(current) = self.index {
            self.preload_after(current);
        }
    }

    fn queue_clear(&mut self) {
        if self.connect_remote_active {
            self.send_remote_cmd(connect::RemoteCmd::QueueClear);
            self.notify(format!("Cola vaciada en {}", self.there()));
            return;
        }
        if self.jam_says_no("Vaciar la cola") {
            return;
        }
        if let Some(current) = self.index {
            self.order.retain(|&i| i == current);
            self.queue_changed();
            self.notify("Cola vaciada (queda la canción actual)".into());
        } else {
            self.queue.clear();
            self.order.clear();
            self.render_queue();
        }
    }

    fn queue_changed(&mut self) {
        self.render_queue();
        if let Some(current) = self.index {
            self.preload_after(current);
        }
    }

    fn queue_to_playlist(&mut self, row: usize, playlist: i32) {
        if self.connect_remote_active {
            if let Some(track) = self.remote_queue_track(row) {
                self.add_to_playlist(vec![track], playlist);
            } else {
                self.notify(format!("Usa «Sincronizar ahora» para traer las listas de {}", self.there()));
            }
            return;
        }
        if let Some(track) = self.order.get(row).and_then(|&i| self.queue.get(i)).cloned() {
            self.add_to_playlist(vec![track], playlist);
        }
    }

    // ---- lyrics ------------------------------------------------------------------------------

    fn lyrics_toggled(&mut self, open: bool) {
        self.lyrics_open = open;
        if open {
            self.ensure_lyrics();
        }
    }

    /// Looks up the playing song's lyrics when the panel is open and they are not loaded yet.
    fn ensure_lyrics(&mut self) {
        let shown = self.lyrics_open || (self.big_picture && self.settings.big_lyrics);
        if !shown {
            return;
        }
        if self.connect_remote_active {
            return self.ensure_remote_lyrics();
        }
        let Some(track) = self.index.and_then(|i| self.queue.get(i)).cloned() else {
            if let Some(ui) = self.ui() {
                ui.set_lyrics_lines(ModelRc::default());
                ui.set_lyrics_status("Reproduce algo para ver su letra.".into());
                ui.set_lyrics_source(SharedString::new());
                ui.set_lyrics_synced(false);
            }
            return;
        };
        let key = self.song_key(&track.source);
        if self.lyrics_for.as_deref() == Some(key.as_str()) {
            return;
        }
        self.lyrics_for = Some(key.clone());
        self.lyrics = None;
        self.lyrics_line = None;
        if let Some(ui) = self.ui() {
            ui.set_lyrics_lines(ModelRc::default());
            ui.set_lyrics_current(-1);
            ui.set_lyrics_synced(false);
            ui.set_lyrics_source(SharedString::new());
            ui.set_lyrics_status("Buscando la letra…".into());
        }
        let query = lyrics::Query {
            title: track.title.clone(),
            artist: track.artist.clone(),
            album: track.album.clone(),
            duration: track.duration,
            file: match &track.source {
                Source::File(path) => Some(path.clone()),
                Source::YouTube { .. } => None,
            },
            key: key.clone(),
        };
        lyrics::fetch(query, move |found| {
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| {
                    if app.lyrics_for.as_deref() != Some(key.as_str()) {
                        return; // the song changed meanwhile
                    }
                    app.show_lyrics(found);
                })
            });
        });
    }

    /// Remote control: the lyrics of what plays on the PC (looked up here, like any song).
    fn ensure_remote_lyrics(&mut self) {
        let Some(st) = self.last_remote_state.clone().filter(|st| st.duration > 0.0) else {
            if let Some(ui) = self.ui() {
                ui.set_lyrics_lines(ModelRc::default());
                ui.set_lyrics_status(format!("Reproduce algo en {} para ver su letra.", self.there()).into());
                ui.set_lyrics_source(SharedString::new());
                ui.set_lyrics_synced(false);
            }
            return;
        };
        // The PC sends "Artist  ·  Album" as the artist line.
        let artist = st.artist.split("  ·  ").next().unwrap_or_default().to_string();
        let key = format!("remote:{}\u{1f}{}", st.title, artist);
        if self.lyrics_for.as_deref() == Some(key.as_str()) {
            return;
        }
        self.lyrics_for = Some(key.clone());
        self.lyrics = None;
        self.lyrics_line = None;
        if let Some(ui) = self.ui() {
            ui.set_lyrics_lines(ModelRc::default());
            ui.set_lyrics_current(-1);
            ui.set_lyrics_synced(false);
            ui.set_lyrics_source(SharedString::new());
            ui.set_lyrics_status("Buscando la letra…".into());
        }
        let query = lyrics::Query { title: st.title, artist, album: st.album, duration: st.duration, file: None, key: key.clone() };
        lyrics::fetch(query, move |found| {
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| {
                    if app.lyrics_for.as_deref() != Some(key.as_str()) {
                        return;
                    }
                    app.show_lyrics(found);
                })
            });
        });
    }

    fn show_lyrics(&mut self, found: Option<lyrics::Lyrics>) {
        let Some(ui) = self.ui() else { return };
        match &found {
            Some(lyrics) => {
                let lines: Vec<LyricLine> = lyrics
                    .lines
                    .iter()
                    .enumerate()
                    .map(|(i, (time, text))| {
                        // Sung through by the next line, or sooner when an instrumental gap
                        // follows (about a syllable every 90 ms, at least two seconds).
                        let next = lyrics.lines.get(i + 1).map_or(time + 6.0, |l| l.0);
                        let sung = (text.chars().count() as f64 * 0.09).max(2.0);
                        let end = next.min(time + sung).max(time + 0.3);
                        LyricLine { text: text.as_str().into(), time: *time as f32, end: end as f32 }
                    })
                    .collect();
                ui.set_lyrics_lines(ModelRc::new(VecModel::from(lines)));
                ui.set_lyrics_synced(lyrics.synced);
                ui.set_lyrics_source(lyrics.source.as_str().into());
                ui.set_lyrics_status(if lyrics.synced { SharedString::new() } else { "Esta letra no está sincronizada.".into() });
            }
            None => {
                ui.set_lyrics_lines(ModelRc::default());
                ui.set_lyrics_synced(false);
                ui.set_lyrics_source(SharedString::new());
                ui.set_lyrics_status("No encontré la letra de esta canción.".into());
            }
        }
        TIMED_LYRICS.with(|timed| *timed.borrow_mut() = found.clone().filter(|l| !l.words.is_empty()));
        self.lyrics = found;
        self.lyrics_line = None;
        self.push_lyrics_offset();
        self.lyrics_progress(self.position);
    }

    /// The line being sung, from the playback position (and this song's timing nudge).
    fn lyrics_progress(&mut self, position: f64) {
        let Some(lyrics) = &self.lyrics else { return };
        let offset = self.lyrics_for.as_ref().and_then(|k| self.settings.lyrics_offsets.get(k)).copied().unwrap_or(0.0) as f64;
        let line = lyrics.line_at(position + offset);
        if let Some(ui) = self.ui() {
            ui.set_lyrics_time((position + offset) as f32);
        }
        if line != self.lyrics_line {
            self.lyrics_line = line;
            if let Some(ui) = self.ui() {
                ui.set_lyrics_current(line.map_or(-1, |l| l as i32));
            }
        }
    }

    /// Moves this song's lyrics earlier or later (remembered for the song).
    fn lyrics_nudge(&mut self, step: f32) {
        let Some(key) = self.lyrics_for.clone() else { return };
        let offset = self.settings.lyrics_offsets.entry(key.clone()).or_insert(0.0);
        *offset = ((*offset + step) * 4.0).round() / 4.0;
        if *offset == 0.0 {
            self.settings.lyrics_offsets.remove(&key);
        }
        self.persist_soon();
        self.push_lyrics_offset();
        self.lyrics_progress(self.position);
    }

    fn push_lyrics_offset(&self) {
        let offset = self.lyrics_for.as_ref().and_then(|k| self.settings.lyrics_offsets.get(k)).copied().unwrap_or(0.0);
        if let Some(ui) = self.ui() {
            ui.set_lyrics_offset(if offset == 0.0 { "0 s".into() } else { format!("{offset:+.2} s").replace('.', ",").into() });
        }
    }

    // ---- scroll memory ------------------------------------------------------------------------

    /// Each view (and each album, artist, list, folder) remembers where its list was scrolled.
    fn view_key(&self, view: &View) -> String {
        match view {
            View::Album(k) => format!("album:{k}"),
            View::Artist(k) => format!("artist:{k}"),
            View::Genre(k) => format!("genre:{k}"),
            View::Playlist(id) => format!("playlist:{id}"),
            View::Smart(kind) => format!("smart:{kind:?}"),
            View::OnlineArtist(id) => format!("online-artist:{id}"),
            View::OnlineList(target) => format!("online-list:{target:?}"),
            View::Folders => format!("folders:{}", self.dir.as_ref().map(|d| d.display().to_string()).unwrap_or_default()),
            other => other.page().to_string(),
        }
    }

    fn remember_scroll(&mut self) {
        let Some(ui) = self.ui() else { return };
        let key = self.view_key(&self.view);
        // Never a positive offset (caught mid-bounce): restored, it would leave a gap above the list.
        self.scroll_memory.insert(key, ui.get_list_scroll().min(0.0));
    }

    fn restore_scroll(&self) {
        let Some(ui) = self.ui() else { return };
        let saved = self.scroll_memory.get(&self.view_key(&self.view)).copied().unwrap_or(0.0).min(0.0);
        ui.set_list_scroll(saved);
        // Once the new list has laid out (a new list starts at the top), put it back again.
        if saved != 0.0 {
            Timer::single_shot(Duration::from_millis(30), move || {
                with_app(|app| {
                    if let Some(ui) = app.ui() {
                        ui.set_list_scroll(saved);
                    }
                })
            });
        }
    }

    // ---- removing files -----------------------------------------------------------------------

    /// "Enviar a la papelera" (recoverable) or "Eliminar del disco…" (asks first).
    fn remove_file(&mut self, path: PathBuf, to_bin: bool) {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        #[cfg(feature = "desktop")]
        if !to_bin {
            let answer = rfd::MessageDialog::new()
                .set_level(rfd::MessageLevel::Warning)
                .set_title("Eliminar del disco")
                .set_description(format!("¿Eliminar «{name}» del disco?\n\n{}\n\nNo va a la papelera: no se puede deshacer.", path.display()))
                .set_buttons(rfd::MessageButtons::OkCancel)
                .show();
            if !matches!(answer, rfd::MessageDialogResult::Ok) {
                return;
            }
        }
        #[cfg(not(feature = "desktop"))]
        let _ = name;
        // A song that is playing is held open by the player: move on first.
        let playing = self.index.and_then(|i| self.queue.get(i)).is_some_and(|t| matches!(&t.source, Source::File(p) if *p == path));
        if playing {
            self.next();
        }
        std::thread::spawn(move || {
            // The player lets go of the file a moment after it stops.
            let mut result = Err(String::new());
            for _ in 0..12 {
                result = if to_bin { platform::recycle(&path) } else { std::fs::remove_file(&path).map_err(|e| e.to_string()) };
                if result.is_ok() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(250));
            }
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| match result {
                    Ok(()) => {
                        app.songs.retain(|s| s.path != path);
                        app.dir_items.retain(|i| i.path != path);
                        app.render();
                        app.notify(if to_bin { format!("«{name}» se envió a la papelera") } else { format!("«{name}» se eliminó") });
                    }
                    Err(error) => app.notify(format!("No se pudo eliminar «{name}»: {error}")),
                })
            });
        });
    }

    // ---- YouTube Music pages ---------------------------------------------------------------

    /// Fills the shelf row with the selected tab's cards (only that row is ever built).
    fn push_shelf(&mut self) {
        self.shelf_radios.clear();
        let Some(ui) = self.ui() else { return };
        if self.view == View::Playlists {
            return self.push_smart_shelf(&ui);
        }
        let tab = self.shelf_tab.min(self.shelves.len().saturating_sub(1));
        ui.set_shelf_tabs(strings(self.shelves.iter().map(|(name, _)| name.clone())));
        ui.set_shelf_tab(tab as i32);
        let cards = self.shelves.get(tab).map(|(_, cards)| cards.clone()).unwrap_or_default();
        let mut models = Vec::with_capacity(cards.len());
        self.shelf_art.clear();
        self.shelf_views.clear();
        self.shelf_cards.clear();
        for card in cards {
            let key = card.thumbnail.as_ref().map(|url| format!("u:{url}"));
            let art = match (&key, &card.thumbnail) {
                (Some(key), Some(url)) => self.art_for(key, &ArtSource::Url(url.clone())),
                _ => None,
            };
            let (kind, on) = match &card.target {
                Target::Artist(id) => ("artist", self.is_followed(&card.title, id)),
                _ => ("list", false),
            };
            models.push(Card {
                title: card.title.as_str().into(),
                subtitle: card.subtitle.as_str().into(),
                has_cover: art.is_some(),
                cover: art.unwrap_or_default(),
                round: kind == "artist",
                kind: kind.into(),
                on,
            });
            self.shelf_cards.push(card.clone());
            self.shelf_art.push(key);
            self.shelf_views.push(match card.target {
                Target::Artist(id) => match id.strip_prefix(LOCAL_ARTIST) {
                    Some(key) => View::Artist(key.to_string()),
                    None => View::OnlineArtist(id),
                },
                target => View::OnlineList(target),
            });
        }
        self.shelf.set_vec(models);
    }

    /// The automatic lists, above the user's own.
    fn push_smart_shelf(&mut self, ui: &AppWindow) {
        self.shelf_art.clear();
        self.shelf_views.clear();
        self.shelf_cards.clear();
        let needle = self.search.to_lowercase();
        let lists: Vec<(smart::Kind, usize, Option<Track>)> = {
            let library = self.library_map();
            self.smart_lists
                .iter()
                .filter(|(kind, _)| kind.name().to_lowercase().contains(&needle))
                .map(|(kind, items)| (*kind, items.len(), items.first().map(|item| self.track_for(item, &library))))
                .collect()
        };
        let mut models = Vec::with_capacity(lists.len());
        for (kind, songs, first) in lists {
            let art = first.as_ref().and_then(|t| self.art_for(&t.art_key, &t.art));
            models.push(Card {
                title: kind.name().into(),
                subtitle: count(songs, "canción", "canciones").into(),
                has_cover: art.is_some(),
                cover: art.unwrap_or_default(),
                round: false,
                kind: "list".into(),
                on: false,
            });
            self.shelf_art.push(first.map(|t| t.art_key));
            self.shelf_views.push(View::Smart(kind));
        }
        // The radios have a tab of their own; without automatic lists it is the only one.
        let radios = usize::from(!models.is_empty());
        let mut tabs = Vec::from_iter((radios == 1).then(|| "Automáticas".to_string()));
        if !self.radios.is_empty() {
            tabs.push("Radios".into());
            if self.shelf_tab >= radios {
                self.shelf_art.clear();
                self.shelf_views.clear();
                models = self.radio_cards();
            }
        }
        ui.set_shelf_tab(self.shelf_tab.min(tabs.len().saturating_sub(1)) as i32);
        ui.set_shelf_tabs(strings(tabs.into_iter()));
        self.shelf.set_vec(models);
    }

    fn shelf_tab_changed(&mut self, tab: usize) {
        self.shelf_tab = tab;
        self.push_shelf();
    }

    /// While an online page loads (or after it failed): starts the request, sets the message.
    fn online_placeholder(&mut self, empty_title: &mut String, empty_hint: &mut String) {
        let view = self.view.clone();
        let Some(key) = view.online_key() else { return };
        if self.online_failed.contains(&key) {
            *empty_title = "No se pudo cargar".into();
            *empty_hint = "Revisa tu conexión y vuelve a abrirlo.".into();
            return;
        }
        if !self.online_pending.insert(key.clone()) {
            return;
        }
        let finish = move |app: &mut App, error: Option<String>| {
            app.online_pending.remove(&key);
            if let Some(error) = error {
                app.online_failed.insert(key);
                app.notify(format!("YouTube: {error}"));
            }
            if app.view == view {
                app.render();
            }
        };
        match self.view.clone() {
            View::OnlineArtist(id) => online::artist(id.clone(), move |result| {
                let _ = slint::invoke_from_event_loop(move || {
                    with_app(|app| match result {
                        Ok(page) => {
                            app.artist_pages.insert(id, page);
                            finish(app, None);
                        }
                        Err(error) => finish(app, Some(error)),
                    })
                });
            }),
            View::OnlineList(target) => online::list(target.clone(), move |result| {
                let _ = slint::invoke_from_event_loop(move || {
                    with_app(|app| match result {
                        Ok(list) => {
                            app.online_lists.insert(target, list);
                            finish(app, None);
                        }
                        Err(error) => finish(app, Some(error)),
                    })
                });
            }),
            _ => {}
        }
    }

    /// The genre an artist has most in the user's library, if any.
    fn genre_of(&mut self, artist: &str) -> Option<String> {
        let wanted = normalize(artist);
        if let Some(genre) = self.artist_genres.get(&wanted) {
            return genre.clone();
        }
        // Files saved from YouTube can carry the video's category as their genre: not a genre.
        const CATEGORIES: [&str; 14] = [
            "music", "games", "gaming", "entertainment", "people & blogs", "film & animation", "comedy",
            "education", "howto & style", "sports", "travel & events", "news & politics", "science & technology", "other",
        ];
        let mut counts: HashMap<String, usize> = HashMap::new();
        for song in &self.songs {
            if song.artists().iter().any(|a| normalize(a) == wanted) {
                for genre in song.genres().into_iter().filter(|g| !CATEGORIES.contains(&g.to_lowercase().as_str())) {
                    *counts.entry(genre).or_default() += 1;
                }
            }
        }
        let genre = counts.into_iter().max_by_key(|(_, n)| *n).map(|(genre, _)| genre);
        self.artist_genres.insert(wanted, genre.clone());
        genre
    }

    fn fetch_genre(&mut self, genre: String) {
        if !self.online_pending.insert(format!("genre:{genre}")) {
            return;
        }
        online::genre_playlists(genre.clone(), move |result| {
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| {
                    app.online_pending.remove(&format!("genre:{genre}"));
                    // A failure just leaves the shelf out (never retried in a loop).
                    app.genre_shelves.insert(genre, result.unwrap_or_default());
                    if matches!(app.view, View::OnlineArtist(_)) {
                        app.render();
                    }
                })
            });
        });
    }

    /// "Ir al álbum" / "Ir al artista": the library page at once; with a connection (and the
    /// setting on) its YouTube Music page takes its place if it is found within `ONLINE_SWAP`.
    fn open_with_online(&mut self, local: View) {
        self.go(local.clone());
        if self.settings.open_online {
            self.find_online_twin(local, false);
        }
    }

    /// The YouTube Music page of a library album or artist. `asked`: from the «En YouTube Music»
    /// button (always goes there, and says so when it is not found); otherwise only replaces the
    /// library page if that is still on screen and the answer came quickly.
    fn find_online_twin(&mut self, local: View, asked: bool) {
        if let Some(online) = self.online_twins.get(&local).cloned() {
            if asked || self.view == local {
                self.replace_view(online);
            }
            return;
        }
        let group = self.group_list(&local).into_iter().find(|g| match &local {
            View::Album(key) | View::Artist(key) => &g.key == key,
            _ => false,
        });
        let Some(group) = group else { return };
        let started = Instant::now();
        let is_album = matches!(local, View::Album(_));
        let finish = move |found: Result<Option<View>, String>, label: String| {
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| match found {
                    Ok(Some(online)) => {
                        app.online_twins.insert(local.clone(), online.clone());
                        app.local_twins.insert(online.clone(), local.clone());
                        if app.view == local && (asked || started.elapsed() < ONLINE_SWAP) {
                            app.replace_view(online);
                        } else if app.view == local {
                            app.render();
                        }
                    }
                    Ok(None) if asked => app.notify(format!("No encontré {label} en YouTube Music")),
                    Err(_) if asked => app.notify("Sin conexión con YouTube Music".into()),
                    _ => {}
                })
            });
        };
        match is_album {
            true => {
                let artist = group
                    .songs
                    .first()
                    .and_then(|&i| self.songs.get(i))
                    .map(|s| if s.album_artist.is_empty() { s.artist.clone() } else { s.album_artist.clone() })
                    .unwrap_or_default();
                let artist = index::split_artists(&artist).into_iter().next().unwrap_or(artist);
                let title = group.title.clone();
                if asked {
                    self.notify(format!("Buscando «{title}» en YouTube Music…"));
                }
                online::find_album(artist, title.clone(), move |r| {
                    finish(r.map(|id| id.map(|id| View::OnlineList(Target::Album(id)))), format!("el álbum «{title}»"))
                });
            }
            false => {
                let name = group.title.clone();
                if asked {
                    self.notify(format!("Buscando a {name} en YouTube Music…"));
                }
                online::find_artist_exact(name.clone(), move |r| finish(r.map(|id| id.map(View::OnlineArtist)), format!("a {name}")));
            }
        }
    }

    /// Switches what is on screen without a new step in the history (the same album or artist,
    /// shown from the library or from YouTube Music): Back still leads to where you came from.
    fn replace_view(&mut self, view: View) {
        if view == self.view {
            return;
        }
        self.remember_scroll();
        self.view = view;
        self.shelf_tab = 0;
        self.render();
        self.restore_scroll();
    }

    /// The library page of what is on screen in YouTube Music, if the library has it.
    fn local_twin(&self) -> Option<View> {
        if let Some(local) = self.local_twins.get(&self.view) {
            return Some(local.clone());
        }
        match &self.view {
            View::OnlineArtist(id) => {
                let name = normalize(&self.artist_pages.get(id)?.name);
                index::artists(&self.songs).into_iter().find(|g| normalize(&g.title) == name).map(|g| View::Artist(g.key))
            }
            _ => None,
        }
    }

    /// The YouTube Music album of a song that has none in the library.
    fn open_album_online(&mut self, track: &Track) {
        if track.album.trim().is_empty() {
            return self.notify("Esta canción no tiene álbum".into());
        }
        let artist = index::split_artists(&track.artist).into_iter().next().unwrap_or_else(|| track.artist.clone());
        let album = track.album.clone();
        self.notify(format!("Buscando «{album}» en YouTube Music…"));
        online::find_album(artist, album.clone(), move |result| {
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| match result {
                    Ok(Some(id)) => app.go(View::OnlineList(Target::Album(id))),
                    Ok(None) => app.notify(format!("No encontré el álbum «{album}» en YouTube Music")),
                    Err(_) => app.notify("Sin conexión con YouTube Music".into()),
                })
            });
        });
    }

    /// Opens the YouTube Music page of the artist best matching `name`.
    fn open_artist_named(&mut self, name: String) {
        self.notify(format!("Buscando a {name} en YouTube Music…"));
        online::find_artist(name.clone(), move |result| {
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| match result {
                    Ok(Some((id, _))) => app.go(View::OnlineArtist(id)),
                    Ok(None) => app.notify(format!("No encontré a {name} en YouTube Music")),
                    Err(error) => app.notify(format!("YouTube: {error}")),
                })
            });
        });
    }

    fn online_action(&mut self, action: &str) {
        match (action, self.view.clone()) {
            ("mix", View::OnlineArtist(id)) => {
                let Some(page) = self.artist_pages.get(&id) else { return };
                match page.radio_id.clone() {
                    Some(radio) => {
                        let name = page.name.clone();
                        self.go(View::OnlineList(Target::Radio(radio, name)));
                    }
                    None => self.notify("Este artista no tiene Mix".into()),
                }
            }
            ("save", View::OnlineList(target)) => self.save_online_list(&target),
            ("save", View::Smart(kind)) => self.save_smart(kind),
            ("download-all", View::OnlineList(target)) => self.download_online_list(&target),
            ("follow", _) => self.toggle_follow(),
            ("recommend", View::Smart(kind)) => {
                let tracks = self.tracks_of(&View::Smart(kind));
                self.give_tracks(kind.name().to_string(), &tracks);
            }
            ("recommend", View::OnlineArtist(id)) => self.give_target(Target::Artist(id), None),
            ("recommend", View::OnlineList(target)) => self.give_target(target, None),
            ("artist-online", local @ View::Artist(_)) | ("album-online", local @ View::Album(_)) => {
                self.find_online_twin(local, true);
            }
            ("local", _) => {
                if let Some(local) = self.local_twin() {
                    self.replace_view(local);
                }
            }
            _ => {}
        }
    }

    /// The artist on screen (library or YouTube Music): name, channel and picture, if any.
    fn artist_on_screen(&self) -> Option<(String, Option<String>, Option<String>)> {
        match &self.view {
            View::OnlineArtist(id) => self.artist_pages.get(id).map(|p| (p.name.clone(), Some(id.clone()), p.image.clone())),
            View::Artist(key) => self.group_list(&self.view).into_iter().find(|g| &g.key == key).map(|g| (g.title, None, None)),
            _ => None,
        }
    }

    /// Where the artist on screen is in the followed list.
    fn following_index(&self) -> Option<usize> {
        match &self.view {
            View::OnlineArtist(id) => {
                let name = self.artist_pages.get(id).map(|p| normalize(&p.name)).unwrap_or_default();
                follow::position(&self.followed, Some(id), &name, normalize)
            }
            View::Artist(key) => follow::position(&self.followed, None, key, normalize),
            _ => None,
        }
    }

    fn toggle_follow(&mut self) {
        let Some((name, channel, image)) = self.artist_on_screen() else { return };
        self.set_follow(name, channel, image);
    }

    fn is_followed(&self, name: &str, id: &str) -> bool {
        let channel = (!id.starts_with(LOCAL_ARTIST)).then_some(id);
        follow::position(&self.followed, channel, &normalize(name), normalize).is_some()
    }

    /// Follows the artist, or stops following them.
    fn set_follow(&mut self, name: String, channel: Option<String>, image: Option<String>) {
        match follow::position(&self.followed, channel.as_deref(), &normalize(&name), normalize) {
            Some(index) => {
                self.followed.remove(index);
                self.notify(format!("Dejaste de seguir a {name}"));
            }
            None => {
                let known = channel.is_some();
                self.followed.insert(0, follow::Followed { name: name.clone(), channel, image, since: stats::now() });
                self.notify(format!("Sigues a {name}"));
                // From the library: find the artist on YouTube Music once, for recommendations
                // and a picture.
                if !known {
                    online::find_artist(name.clone(), move |result| {
                        let _ = slint::invoke_from_event_loop(move || {
                            with_app(|app| {
                                if let Ok(Some((id, avatar))) = result {
                                    let key = normalize(&name);
                                    if let Some(entry) = app.followed.iter_mut().find(|f| normalize(&f.name) == key && f.channel.is_none()) {
                                        entry.channel = Some(id);
                                        entry.image = avatar;
                                        follow::save(&app.followed);
                                    }
                                }
                            })
                        });
                    });
                }
            }
        }
        follow::save(&self.followed);
        if let Some(ui) = self.ui() {
            ui.set_following(self.following_index().is_some());
        }
    }

    /// Followed artists as round shelf cards.
    fn followed_cards(&self) -> Vec<online::Card> {
        self.followed
            .iter()
            .map(|f| online::Card {
                title: f.name.clone(),
                subtitle: "Siguiendo".into(),
                thumbnail: f.image.clone(),
                target: Target::Artist(match &f.channel {
                    Some(id) => id.clone(),
                    None => format!("{LOCAL_ARTIST}{}", normalize(&f.name)),
                }),
            })
            .collect()
    }

    /// Keeps an online playlist, album or mix as one of the user's lists.
    fn save_online_list(&mut self, target: &Target) {
        let Some(list) = self.online_lists.get(target).cloned() else { return };
        let prefer_opus = self.settings.prefer_opus;
        let items: Vec<Item> = list.tracks.iter().map(|t| Track::from_yt(t, prefer_opus).to_item()).collect();
        // Someone's list may be called like one of mine and be another.
        let name = if matches!(target, Target::Shared(..)) { playlists::name_for(&self.playlists, &list.name, &items) } else { self.playlists.iter().all(|p| p.name != list.name).then(|| list.name.clone()) };
        let Some(name) = name else { return self.notify(format!("«{}» ya está en tus listas", list.name)) };
        self.playlists.push(Playlist { community: None, brought: None, shared: None, unavailable: Vec::new(), pinned: None, renamed: false, id: playlists::next_id(&self.playlists), name: name.clone(), items, origin: None });
        self.save_playlists();
        self.notify(format!("«{name}» guardada en tus listas"));
    }

    fn card_action(&mut self, card: usize, action: &str) {
        let Some(view) = self.card_views.get(card).cloned() else { return };
        if let View::Playlist(id) = view {
            return self.playlist_command(id, action);
        }
        let tracks = self.tracks_of(&view);
        match action {
            "play" => self.play_list(tracks, 0, false),
            "shuffle" => self.play_list(tracks, 0, true),
            "play-next" => self.insert_next(tracks),
            "enqueue" => self.append(tracks),
            "recommend" => {
                let name = match (&view, tracks.first()) {
                    (View::Album(_), Some(first)) => first.album.clone(),
                    (View::Artist(_), Some(first)) => first.artist.clone(),
                    _ => "Música".into(),
                };
                self.give_tracks(name, &tracks);
            }
            other if other.starts_with(DROP_AT) => self.append_at(tracks, drop_place(other)),
            _ => {}
        }
    }

    /// Where music that comes from the app is kept: a subfolder of the first library folder,
    /// so it is indexed but stays apart from the rest.
    fn save_folder(&self) -> PathBuf {
        self.settings
            .library_roots
            .first()
            .cloned()
            .or_else(dirs::audio_dir)
            .unwrap_or_else(std::env::temp_dir)
            .join("Koda")
    }

    fn rebuild_fingerprints(&mut self) {
        let mut map: HashMap<String, Vec<(PathBuf, f64)>> = HashMap::new();
        for s in self.songs.iter().filter(|s| !s.title.is_empty()) {
            map.entry(fingerprint(&s.artist, &s.title))
                .or_default()
                .push((s.path.clone(), s.duration));
        }
        self.fingerprints = map;
        self.downloads.retain(|_, path| path.is_file());
    }

    fn match_fingerprint_path(&self, artist: &str, title: &str, expected_duration: f64) -> Option<PathBuf> {
        let candidates = self.fingerprints.get(&fingerprint(artist, title))?;
        if expected_duration > 0.0 {
            // Prefer the closest duration within a 10 s tolerance so extended/short edits with
            // identical bare tags never collide with a different-length version.
            candidates
                .iter()
                .filter(|(p, dur)| p.is_file() && (*dur <= 0.0 || (*dur - expected_duration).abs() <= 10.0))
                .min_by(|(_, a), (_, b)| {
                    let da = if *a > 0.0 { (*a - expected_duration).abs() } else { 5.0 };
                    let db = if *b > 0.0 { (*b - expected_duration).abs() } else { 5.0 };
                    da.total_cmp(&db)
                })
                .map(|(p, _)| p.clone())
        } else {
            candidates.iter().find(|(p, _)| p.is_file()).map(|(p, _)| p.clone())
        }
    }

    /// The user's own copy of a YouTube track, if there is one: what Koda saved (exact), or a
    /// library file with the same artist, version-aware title, and compatible duration.
    fn local_copy(&self, id: &str, artist: &str, title: &str, expected_duration: f64) -> Option<PathBuf> {
        self.downloads
            .get(id)
            .filter(|p| p.is_file())
            .cloned()
            .or_else(|| self.match_fingerprint_path(artist, title, expected_duration))
    }

    /// A YouTube result as a track: played from disk (instantly, offline) when already saved.
    fn yt_track(&mut self, result: &YtTrack) -> Track {
        let mut track = Track::from_yt(result, self.settings.prefer_opus);
        if let Some(path) = self.local_copy(&result.id, &result.artist, &result.title, result.duration) {
            self.yt_ids.entry(path.clone()).or_insert_with(|| result.id.clone());
            track.source = Source::File(path);
            track.downloaded = true;
        }
        track
    }

    fn clear_cache(&mut self) {
        youtube::clear_cache();
        self.art.clear();
        self.art_requested.clear();
        self.push_settings();
        self.refresh_storage();
        self.notify("Caché borrada".into());
    }

    /// With auto-save on, a YouTube track is copied into the save folder once its audio has
    /// fully arrived in the cache (no second download).
    fn auto_save(&mut self, track: &Track) {
        if !self.settings.auto_save_youtube {
            return;
        }
        // Saved music is the user's: never deleted to make room, auto-save just stops.
        // The last measured size: walking the folder here would stall every track start.
        let limit = limit_bytes(self.settings.save_limit);
        if limit > 0 && self.storage.saved >= limit {
            self.notify(format!("La música guardada llegó a su límite de {}: no se guardará más automáticamente", format_bytes(limit)));
            return;
        }
        self.save_youtube(track, false);
    }

    /// Saves a YouTube track into the music folder in the chosen format, unless the user
    /// already has it. `explicit` (the Descargar menu) downloads it if it never played.
    fn save_youtube(&mut self, track: &Track, explicit: bool) {
        let Source::YouTube { id, prefer_opus } = track.source.clone() else {
            if explicit && track.downloaded {
                self.notify(format!("«{}» ya está en tu música", track.title));
            }
            return;
        };
        if let Some(path) = self.local_copy(&id, &track.artist, &track.title, track.duration) {
            if explicit {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                self.notify(format!("Ya está en tu música: {name}"));
            }
            return;
        }
        let meta = youtube::SaveMeta {
            title: track.title.clone(),
            artist: track.artist.clone(),
            album: track.album.clone(),
            cover_url: match &track.art {
                ArtSource::Url(url) if !url.is_empty() => Some(url.clone()),
                _ => None,
            },
        };
        let (dest, format) = (self.save_folder(), youtube::SaveFormat::from_index(self.settings.save_format));
        if explicit {
            self.notify(format!("Descargando «{}»…", meta.title));
        }
        std::thread::spawn(move || {
            let result = if explicit {
                #[cfg(target_os = "android")]
                {
                    youtube::save_from_cache(&id, prefer_opus, &meta, &dest, format, Duration::ZERO)
                }
                #[cfg(not(target_os = "android"))]
                youtube::ensure_cached(&id, prefer_opus).and_then(|_| {
                    youtube::save_from_cache(&id, prefer_opus, &meta, &dest, format, Duration::ZERO)
                })
            } else {
                youtube::save_from_cache(&id, prefer_opus, &meta, &dest, format, Duration::from_secs(15 * 60))
            };
            let title = meta.title.clone();
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| match result {
                    Ok(Some(path)) => {
                        app.downloads.insert(id, path);
                        youtube::save_downloads(&app.downloads);
                        app.notify(format!("Guardada en tu música: «{title}»"));
                        app.rescan();
                        app.refresh_storage();
                    }
                    Ok(None) => {}
                    Err(error) => {
                        if explicit {
                            app.notify(format!("No se pudo descargar «{title}»: {error}"));
                        }
                    }
                })
            });
        });
    }

    fn download(&mut self, track: Track) {
        self.save_youtube(&track, true);
    }

    fn download_online_list(&mut self, target: &Target) {
        let Some(list) = self.online_lists.get(target).cloned() else { return };
        let prefer_opus = self.settings.prefer_opus;
        let mut jobs = Vec::new();
        for yt in &list.tracks {
            if self.local_copy(&yt.id, &yt.artist, &yt.title, yt.duration).is_none() {
                let meta = youtube::SaveMeta {
                    title: yt.title.clone(),
                    artist: yt.artist.clone(),
                    album: yt.album.clone(),
                    cover_url: yt.thumbnail.clone().filter(|u| !u.is_empty()),
                };
                jobs.push((yt.id.clone(), prefer_opus, meta));
            }
        }
        if jobs.is_empty() {
            self.notify("Todas las canciones de esta lista ya están en tu música".into());
            return;
        }
        let total = jobs.len();
        let (dest, format) = (self.save_folder(), youtube::SaveFormat::from_index(self.settings.save_format));
        self.notify(format!("Descargando {total} canciones…"));
        std::thread::spawn(move || {
            let mut saved_count = 0usize;
            let mut failed_count = 0usize;
            for (idx, (id, prefer_opus, meta)) in jobs.into_iter().enumerate() {
                let title = meta.title.clone();
                let step = idx + 1;
                let _ = slint::invoke_from_event_loop(move || {
                    with_app(|app| app.notify(format!("Descargando ({step}/{total}): «{title}»…")));
                });
                let result = {
                    #[cfg(target_os = "android")]
                    {
                        youtube::save_from_cache(&id, prefer_opus, &meta, &dest, format, Duration::ZERO)
                    }
                    #[cfg(not(target_os = "android"))]
                    youtube::ensure_cached(&id, prefer_opus).and_then(|_| {
                        youtube::save_from_cache(&id, prefer_opus, &meta, &dest, format, Duration::ZERO)
                    })
                };
                match result {
                    Ok(Some(path)) => {
                        saved_count += 1;
                        let _ = slint::invoke_from_event_loop(move || {
                            with_app(|app| {
                                app.downloads.insert(id, path);
                                youtube::save_downloads(&app.downloads);
                            });
                        });
                    }
                    Ok(None) => {}
                    Err(_) => failed_count += 1,
                }
            }
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| {
                    if saved_count > 0 {
                        app.rescan();
                        app.refresh_storage();
                    }
                    let msg = if failed_count == 0 {
                        format!("Guardadas {saved_count} canciones en tu música")
                    } else {
                        format!("Guardadas {saved_count} de {total} canciones ({failed_count} fallaron)")
                    };
                    app.notify(msg);
                });
            });
        });
    }

    // ---- queue and play order --------------------------------------------------------------

    /// Play order starting at `start`: shuffled after it when shuffle is on.
    fn rebuild_order(&mut self, start: usize) {
        let mut rest: Vec<usize> = (0..self.queue.len()).filter(|&i| i != start).collect();
        if self.settings.shuffle {
            shuffle(&mut rest);
            self.order = std::iter::once(start).chain(rest).collect();
        } else {
            self.order = (0..self.queue.len()).collect();
        }
        self.render_queue();
    }

    fn render_queue(&mut self) {
        let current = self.index;
        let mut entries = Vec::with_capacity(self.order.len());
        for &index in &self.order.clone() {
            let track = self.queue[index].clone();
            let art = self.art_for(&track.art_key, &track.art);
            let mut entry = track.entry(current == Some(index), art, true);
            // In a room by votes, those of the songs that still wait.
            if let Some((votes, voted)) = self.jam_votes_of(index) {
                (entry.votable, entry.votes, entry.voted) = (true, votes, voted);
            }
            entries.push(entry);
        }
        self.queue_entries.set_vec(entries);
        self.push_queue_at();
        self.push_up_next();
    }

    /// Tells the queue panel which row is playing (it opens there).
    fn push_queue_at(&self) {
        let row = self.queue_entries.iter().position(|entry| entry.playing);
        if let Some(ui) = self.ui() {
            ui.set_queue_at(row.map_or(-1, |row| row as i32));
        }
    }

    /// The track after `index` in play order. `user` skips ignore "repeat one".
    fn after(&self, index: usize, user: bool) -> Option<usize> {
        if self.settings.repeat == 2 && !user && !self.sleeps_after_list() {
            return Some(index);
        }
        let position = self.order.iter().position(|&i| i == index)?;
        match self.order.get(position + 1) {
            Some(&next) => Some(next),
            None if self.settings.repeat != 0 => self.order.first().copied(),
            None => None,
        }
    }

    fn before(&self, index: usize) -> Option<usize> {
        let position = self.order.iter().position(|&i| i == index)?;
        match position.checked_sub(1) {
            Some(p) => self.order.get(p).copied(),
            None if self.settings.repeat != 0 => self.order.last().copied(),
            None => None,
        }
    }

    fn track_to_remote_spec(&self, track: &Track) -> connect::RemoteTrackSpec {
        let yt_id = match &track.source {
            Source::YouTube { id, .. } => Some(id.clone()),
            Source::File(path) => self.yt_ids.get(path).cloned().or_else(|| {
                self.downloads.iter().find(|(_, p)| *p == path).map(|(id, _)| id.clone())
            }),
        };
        let thumbnail = match &track.art {
            ArtSource::Url(u) if !u.is_empty() => Some(u.clone()),
            _ => None,
        };
        connect::RemoteTrackSpec {
            yt_id,
            title: track.title.clone(),
            artist: track.artist.clone(),
            album: track.album.clone(),
            duration: track.duration,
            thumbnail,
        }
    }

    fn resolve_remote_spec(&mut self, spec: connect::RemoteTrackSpec) -> Option<Track> {
        let spec = spec.sanitized()?;
        if let Some(id) = spec.yt_id {
            let yt = YtTrack {
                id,
                title: spec.title,
                artist: spec.artist,
                album: spec.album,
                duration: spec.duration,
                thumbnail: spec.thumbnail,
                artist_id: None,
            };
            Some(self.yt_track(&yt))
        } else if let Some(local_path) = self.match_fingerprint_path(&spec.artist, &spec.title, spec.duration) {
            let library = self.library_map();
            let item = Item::Local {
                path: local_path,
                title: spec.title,
                artist: spec.artist,
                album: spec.album,
                duration: spec.duration,
                art_key: String::new(),
            };
            let t = Track::from_item(&item, self.settings.prefer_opus, &library);
            drop(library);
            Some(t)
        } else {
            None
        }
    }

    fn play_list(&mut self, tracks: Vec<Track>, start: usize, shuffled: bool) {
        if tracks.is_empty() {
            return;
        }
        if self.connect_remote_active {
            let bounded_start = start.min(tracks.len() - 1);
            // Send a window of up to 250 tracks centered around `start` so tapping a track in an
            // album or playlist transfers the whole listening queue to the PC cleanly.
            let win_from = bounded_start.saturating_sub(40);
            let win_to = (win_from + 250).min(tracks.len());
            let rel_start = bounded_start - win_from;
            let specs: Vec<connect::RemoteTrackSpec> = tracks[win_from..win_to]
                .iter()
                .map(|t| self.track_to_remote_spec(t))
                .collect();
            let chosen_title = tracks[bounded_start].title.clone();
            self.notify(format!("Suena en {}: «{chosen_title}»", self.there()));
            self.send_remote_cmd(connect::RemoteCmd::PlayTracks {
                tracks: specs,
                start: rel_start,
                shuffled,
            });
            return;
        }
        if self.jam_adds(&tracks[start.min(tracks.len() - 1)..], false) {
            return;
        }
        // The user chose something new: a fresh start for the failure count.
        self.failures_in_row = 0;
        self.queue = tracks;
        let start = if shuffled {
            self.settings.shuffle = true;
            self.push_settings();
            (random_seed() % self.queue.len() as u64) as usize
        } else {
            start.min(self.queue.len() - 1)
        };
        self.rebuild_order(start);
        self.play_index(start);
    }

    /// "Reproducir a continuación": right after what is playing.
    fn insert_next(&mut self, tracks: Vec<Track>) {
        if tracks.is_empty() {
            return;
        }
        if self.connect_remote_active {
            let n = tracks.len().min(150);
            let specs: Vec<connect::RemoteTrackSpec> = tracks
                .iter()
                .take(150)
                .map(|t| self.track_to_remote_spec(t))
                .collect();
            self.send_remote_cmd(connect::RemoteCmd::EnqueueTracks {
                mode: connect::EnqueueMode::PlayNext,
                tracks: specs,
            });
            self.notify(format!("{} a continuación en {}", count(n, "canción", "canciones"), self.there()));
            return;
        }
        if self.jam_adds(&tracks, true) {
            return;
        }
        let Some(current) = self.index else {
            return self.play_list(tracks, 0, false);
        };
        let first_new = self.queue.len();
        self.queue.extend(tracks);
        let position = self.order.iter().position(|&i| i == current).map_or(self.order.len(), |p| p + 1);
        let new: Vec<usize> = (first_new..self.queue.len()).collect();
        let n = new.len();
        self.order.splice(position..position, new);
        self.render_queue();
        self.preload_after(current);
        self.notify(format!("{} a continuación", count(n, "canción", "canciones")));
    }

    /// Adds songs dropped on the queue at the place they were dropped.
    fn append_at(&mut self, tracks: Vec<Track>, at: usize) {
        let before = self.order.len();
        let had_queue = self.index.is_some();
        self.append(tracks);
        if had_queue && !self.connect_remote_active && self.jam.is_none() && at < before {
            let dropped = self.order.split_off(before);
            self.order.splice(at..at, dropped);
            self.queue_changed();
        }
    }

    fn append(&mut self, tracks: Vec<Track>) {
        if tracks.is_empty() {
            return;
        }
        if self.connect_remote_active {
            let n = tracks.len().min(150);
            let specs: Vec<connect::RemoteTrackSpec> = tracks
                .iter()
                .take(150)
                .map(|t| self.track_to_remote_spec(t))
                .collect();
            self.send_remote_cmd(connect::RemoteCmd::EnqueueTracks {
                mode: connect::EnqueueMode::AddToQueue,
                tracks: specs,
            });
            self.notify(format!("{} a la cola de {}", count(n, "canción añadida", "canciones añadidas"), self.there()));
            return;
        }
        if self.jam_adds(&tracks, false) {
            return;
        }
        if self.index.is_none() {
            return self.play_list(tracks, 0, false);
        }
        let first_new = self.queue.len();
        let n = tracks.len();
        self.queue.extend(tracks);
        self.order.extend(first_new..self.queue.len());
        self.render_queue();
        if let Some(current) = self.index {
            self.preload_after(current);
        }
        self.notify(format!("{} en la cola", count(n, "canción añadida", "canciones añadidas")));
    }

    fn toggle_shuffle(&mut self) {
        if self.connect_remote_active {
            self.send_remote_cmd(connect::RemoteCmd::ToggleShuffle);
            return;
        }
        if self.jam_says_no("Aleatorio") {
            return;
        }
        self.settings.shuffle = !self.settings.shuffle;
        if let Some(current) = self.index {
            self.rebuild_order(current);
            self.preload_after(current);
        }
        self.push_settings();
        self.persist_soon();
    }

    fn cycle_repeat(&mut self) {
        if self.connect_remote_active {
            self.send_remote_cmd(connect::RemoteCmd::CycleRepeat);
            return;
        }
        if self.jam_says_no("Repetir") {
            return;
        }
        self.settings.repeat = (self.settings.repeat + 1) % 3;
        if let Some(current) = self.index {
            self.preload_after(current);
        }
        self.push_settings();
        self.persist_soon();
        let label = ["Repetir: desactivado", "Repetir: toda la cola", "Repetir: una canción"][self.settings.repeat as usize];
        self.notify(label.into());
    }

    // ---- playback --------------------------------------------------------------------------

    fn activate_row(&mut self, row: usize) {
        match self.rows.get(row) {
            Some(Row::Dir(path)) => {
                let path = path.clone();
                self.open_dir(Some(path));
            }
            Some(Row::Track(i)) => {
                let (tracks, start) = (self.tracks.clone(), *i);
                // In a room, only that song: nobody wants the whole album of each.
                if self.jam_adds(&tracks[start..=start], false) {
                    return;
                }
                self.play_list(tracks, start, false);
            }
            None => {}
        }
    }

    fn play_all(&mut self, shuffled: bool) {
        let tracks = self.tracks.clone();
        self.play_list(tracks, 0, shuffled);
    }

    fn new_id(&mut self, index: usize) -> TrackId {
        self.next_id += 1;
        self.ids.insert(self.next_id, index);
        self.next_id
    }

    fn play_index(&mut self, index: usize) {
        let Some(track) = self.queue.get(index).cloned() else { return };
        trace!("play {}", track.title);
        let id = self.new_id(index);
        let loading = matches!(&track.source, Source::YouTube { id, prefer_opus } if youtube::cached(id, *prefer_opus).is_none());
        self.engine.send(Command::Load { id, source: track.source, autoplay: true, start_at: 0.0 });
        self.set_current(index);
        if loading {
            if let Some(ui) = self.ui() {
                ui.set_now_artist("Preparando audio de YouTube…".into());
            }
        }
    }

    /// Nothing is playing, nor waiting to.
    fn show_nothing(&mut self) {
        if self.big_picture {
            self.set_big_picture(false);
        }
        if let Some(ui) = self.ui() {
            ui.set_has_now(false);
            ui.set_has_now_cover(false);
            ui.set_now_title("Nada en reproducción".into());
            ui.set_now_artist("Elige una canción para empezar".into());
            ui.set_now_badge(SharedString::new());
            ui.set_position(0.0);
            ui.set_duration(1.0);
            ui.set_position_text("0:00".into());
            ui.set_duration_text("0:00".into());
        }
        #[cfg(feature = "desktop")]
        {
            self.mini.set_track_title("Nada en reproducción".into());
            self.mini.set_track_artist(SharedString::new());
            self.mini.set_has_cover(false);
            self.island.set_track_title("Nada en reproducción".into());
            self.island.set_track_artist(SharedString::new());
            self.island.set_has_cover(false);
            self.update_island();
        }
        for row in 0..self.entries.row_count() {
            if let Some(mut entry) = self.entries.row_data(row).filter(|e| e.playing) {
                entry.playing = false;
                self.entries.set_row_data(row, entry);
            }
        }
    }

    fn set_current(&mut self, index: usize) {
        self.index = Some(index);
        // A new song: its lyrics (if the panel shows them).
        self.lyrics_for = None;
        self.lyrics = None;
        self.lyrics_line = None;
        let Some(track) = self.queue.get(index).cloned() else { return };
        let art = self.art_for(&track.art_key, &track.art);
        self.duration = track.duration;
        self.position = 0.0;
        if let Some(ui) = self.ui() {
            ui.set_now_title(track.title.as_str().into());
            ui.set_now_badge(format_badge(&track.source).into());
            ui.set_now_artist(track.byline().into());
            ui.set_has_now_cover(art.is_some());
            ui.set_now_cover(art.clone().unwrap_or_default());
            ui.set_error_text(SharedString::new());
            ui.set_duration(track.duration.max(1.0) as f32);
            ui.set_duration_text(library::format_time(track.duration).into());
            ui.set_position(0.0);
            ui.set_position_text("0:00".into());
        }
        #[cfg(feature = "desktop")]
        {
            self.mini.set_track_title(track.title.as_str().into());
            self.mini.set_track_artist(track.byline().into());
            self.mini.set_has_cover(art.is_some());
            self.mini.set_cover(art.clone().unwrap_or_default());
            self.mini.set_progress(0.0);
            self.island.set_track_title(track.title.as_str().into());
            self.island.set_track_artist(track.byline().into());
            self.island.set_has_cover(art.is_some());
            self.island.set_cover(art.unwrap_or_default());
            self.island.set_progress(0.0);
            self.island.set_elapsed("0:00".into());
            self.island.set_remaining(library::format_time(self.duration.max(0.0)).into());
            self.update_island();
        }
        #[cfg(not(feature = "desktop"))]
        let _ = art;
        self.apply_accent();
        #[cfg(feature = "desktop")]
        let want_large = self.big_picture || self.mini_open;
        #[cfg(not(feature = "desktop"))]
        let want_large = self.big_picture;
        if want_large {
            self.load_large_art();
        }
        self.push_up_next();
        #[cfg(any(feature = "desktop", target_os = "android"))]
        self.update_system_media();
        self.push_now_favorite();
        // Only the playing flag changes: update rows in place instead of re-rendering.
        for row in 0..self.entries.row_count() {
            let Some(Row::Track(i)) = self.rows.get(row) else { continue };
            let Some(mut entry) = self.entries.row_data(row) else { continue };
            let playing = self.tracks[*i].same(&track);
            if entry.playing != playing {
                entry.playing = playing;
                self.entries.set_row_data(row, entry);
            }
        }
        for (row, &queued) in self.order.iter().enumerate() {
            if let Some(mut entry) = self.queue_entries.row_data(row) {
                let playing = queued == index;
                if entry.playing != playing {
                    entry.playing = playing;
                    self.queue_entries.set_row_data(row, entry);
                }
            }
        }
        self.push_queue_at();
    }

    fn preload_after(&mut self, index: usize) {
        if self.sleeps_after_song() || self.jam.is_some() {
            return self.engine.send(Command::ClearPreload);
        }
        match self.after(index, false).and_then(|next| self.queue.get(next).cloned().map(|t| (next, t))) {
            Some((next, track)) => {
                self.engine.send(Command::ClearPreload);
                let id = self.new_id(next);
                self.engine.send(Command::Preload { id, source: track.source });
            }
            None => self.engine.send(Command::ClearPreload),
        }
    }

    fn on_event(&mut self, event: Event) {
        if self.recap_takes(&event) {
            return;
        }
        let Some(ui) = self.ui() else { return };
        match event {
            Event::Started { id, duration } => {
                self.failures_in_row = 0;
                self.begin_listen(id, duration);
                trace!("started id={id}");
                if let Some(&index) = self.ids.get(&id) {
                    if self.index != Some(index) {
                        self.set_current(index);
                    }
                    if let Some(track) = self.queue.get(index).cloned() {
                        ui.set_now_artist(track.byline().into());
                        self.auto_save(&track);
                        self.ask_skip_parts(&track);
                    }
                    self.preload_after(index);
                }
                self.jam_ready();
                // After `set_current`, which forgets the lyrics of the song before: when one song
                // led to the next by itself, asking first left the new one without lyrics.
                self.ensure_lyrics();
                if duration > 0.0 {
                    self.duration = duration;
                    ui.set_duration(duration as f32);
                    ui.set_duration_text(library::format_time(duration).into());
                }
                ui.set_position(0.0);
                ui.set_position_text("0:00".into());
            }
            Event::Position { id, position, duration } => {
                self.listen_progress(id, position, duration);
                self.jam_heard(position);
                self.skip_talk(position);
                self.repeat_stretch(position);
                self.lyrics_progress(position);
                self.position = position;
                // Each change draws the window again. Nobody sees it while it is hidden, and only
                // the lyrics and Big Picture need more than a few a second.
                let closely = ui.get_lyrics_open() || self.big_picture;
                let shown = ui.get_position() as f64;
                if ui.get_awake() && (closely || (position - shown).abs() >= 0.25 || duration as f32 != ui.get_duration()) {
                    ui.set_position(position as f32);
                    ui.set_position_text(library::format_time(position).into());
                }
                if duration > 0.0 {
                    self.duration = duration;
                    ui.set_duration(duration as f32);
                    ui.set_duration_text(library::format_time(duration).into());
                }
                if self.duration > 0.0 {
                    #[cfg(feature = "desktop")]
                    {
                        if self.island.get_open() {
                            self.island.set_progress((position / self.duration) as f32);
                        }
                        if self.mini_open {
                            self.mini.set_progress((position / self.duration) as f32);
                        }
                        // The flyout's timeline: now and then, and after a jump.
                        if (position - self.system_media_position).abs() > 5.0 {
                            self.system_media_position = position;
                            let playing = self.playing;
                            if let Some(media) = &mut self.system_media {
                                media.playback(playing, position);
                            }
                        }
                        self.island.set_elapsed(library::format_time(position).into());
                        self.island.set_remaining(library::format_time((self.duration - position).max(0.0)).into());
                    }
                    #[cfg(target_os = "android")]
                    if (position - self.system_media_position).abs() > 5.0 {
                        self.system_media_position = position;
                        self.update_system_media();
                    }
                }
            }
            Event::Playing(playing) => {
                self.playing = playing;
                if self.connect_server.is_some() {
                    self.host_used();
                }
                ui.set_playing(playing);
                #[cfg(feature = "desktop")]
                {
                    self.island.set_playing(playing);
                    self.mini.set_playing(playing);
                    let position = self.position;
                    if let Some(media) = &mut self.system_media {
                        media.playback(playing, position);
                    }
                    self.island.global::<Spin>().set_playing(playing);
                    self.tray.set_playing(playing);
                }
                #[cfg(target_os = "android")]
                {
                    self.system_media_position = self.position;
                    self.update_system_media();
                }
                ui.global::<Spin>().set_playing(playing);
            }
            Event::Finished { .. } => {
                self.end_listen(false);
                if youtube::take_stream_cut() {
                    self.notify("YouTube cortó la canción antes de terminar. Vuelve a intentarlo en un momento".into());
                }
                ui.set_position(0.0);
                if self.sleeps_after_song() {
                    return self.sleep_now();
                }
                if self.jam_finished() {
                    return;
                }
                // Nothing was preloaded (e.g. the next one failed): continue if the order allows.
                if let Some(next) = self.index.and_then(|i| self.after(i, false)) {
                    self.play_index(next);
                }
            }
            Event::Error { id, message } => {
                if let Some(&index) = self.ids.get(&id) {
                    // (The next song failing to get ready says nothing about this one.)
                    if Some(index) == self.index {
                        ui.set_error_text(message.as_str().into());
                        if self.jam_failed(&message) {
                            return;
                        }
                        // Skip a song that fails, but not a whole mix in a row: when YouTube is
                        // blocking, every skip asks again and keeps the block going.
                        self.failures_in_row += 1;
                        if self.failures_in_row >= 2 {
                            self.notify(message);
                            self.engine.send(Command::Stop);
                        } else if let Some(next) = self.after(index, true).filter(|&n| n != index) {
                            self.play_index(next);
                        }
                    }
                }
            }
        }
    }

    /// Looks up the parts without music of a video, once each.
    fn ask_skip_parts(&mut self, track: &Track) {
        self.skip_allowed = None;
        self.stretch = None;
        self.push_stretch();
        let Source::YouTube { id, .. } = &track.source else { return };
        if !self.settings.skip_talk || self.skip_parts.contains_key(id) {
            return;
        }
        let (id, duration) = (id.clone(), track.duration);
        std::thread::spawn(move || {
            let Some(parts) = skip::fetch(&id, duration) else { return };
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| {
                    app.skip_parts.insert(id, parts);
                })
            });
        });
    }

    fn skip_talk(&mut self, position: f64) {
        if !self.settings.skip_talk || self.jam.is_some() {
            return;
        }
        let Some(Source::YouTube { id, .. }) = self.index.and_then(|i| self.queue.get(i)).map(|t| &t.source) else { return };
        let Some(to) = self.skip_parts.get(id).and_then(|parts| skip::jump(parts, position)) else { return };
        // Dragged back into it on purpose: let it play until it is over.
        if self.skip_allowed == Some(to) || (position + 1.5 < self.position) {
            self.skip_allowed = Some(to);
            return;
        }
        self.skip_allowed = Some(to);
        // An ending without music: straight to the next song.
        match self.index.and_then(|i| self.after(i, false)) {
            Some(next) if to >= self.duration - 1.0 && !self.sleeps_after_song() => self.play_index(next),
            _ => self.engine.send(Command::Seek(to.min((self.duration - 0.2).max(0.0)))),
        }
    }

    /// One button, three presses: here it starts, here it ends, enough.
    fn mark_stretch(&mut self) {
        if self.index.is_none() || self.connect_remote_active || self.jam_says_no("Repetir un tramo") {
            return;
        }
        self.stretch = match self.stretch {
            None => Some((self.position, None)),
            // Too short to be on purpose (or marked backwards): the start moves here.
            Some((start, None)) if self.position < start + 1.0 => Some((self.position, None)),
            Some((start, None)) => {
                self.engine.send(Command::Seek(start));
                Some((start, Some(self.position)))
            }
            Some(_) => None,
        };
        self.push_stretch();
    }

    fn push_stretch(&self) {
        let Some(ui) = self.ui() else { return };
        let (text, label) = match self.stretch {
            None => (String::new(), "Marcar inicio"),
            Some((start, None)) => (format!("Desde {}", library::format_time(start)), "Marcar final"),
            Some((start, Some(end))) => (format!("Tramo {} – {}", library::format_time(start), library::format_time(end)), "Quitar"),
        };
        let at = |seconds: f64| if self.duration > 0.0 { (seconds / self.duration).clamp(0.0, 1.0) as f32 } else { -1.0 };
        ui.set_stretch_from(self.stretch.map_or(-1.0, |(start, _)| at(start)));
        ui.set_stretch_to(self.stretch.and_then(|(_, end)| end).map_or(-1.0, at));
        ui.set_stretch_text(text.into());
        ui.set_stretch_label(label.into());
    }

    fn repeat_stretch(&mut self, position: f64) {
        if let Some((start, Some(end))) = self.stretch {
            // The very end of a song would jump to the next one first.
            let end = if self.duration > 1.0 { end.min(self.duration - 0.6) } else { end };
            // Moved further on by hand: that is not reaching the end of the stretch.
            if position >= end && position < end + 2.0 {
                self.engine.send(Command::Seek(start));
            }
        }
    }

    fn toggle_play(&mut self) {
        if self.connect_remote_active {
            self.send_remote_cmd(connect::RemoteCmd::TogglePlay);
            return;
        }
        if self.jam_toggles() {
            return;
        }
        if self.index.is_some() {
            self.engine.send(Command::Toggle);
        } else {
            self.play_all(false);
        }
    }

    fn next(&mut self) {
        if self.connect_remote_active {
            self.send_remote_cmd(connect::RemoteCmd::Next);
            return;
        }
        if self.jam_skips() {
            return;
        }
        self.failures_in_row = 0;
        if let Some(next) = self.index.and_then(|i| self.after(i, true)) {
            self.play_index(next);
        }
    }

    fn previous(&mut self) {
        if self.connect_remote_active {
            self.send_remote_cmd(connect::RemoteCmd::Previous);
            return;
        }
        if self.jam_seeks(0.0) {
            return;
        }
        let Some(index) = self.index else { return };
        if self.position < 3.0 {
            if let Some(previous) = self.before(index) {
                return self.play_index(previous);
            }
        }
        self.engine.send(Command::Seek(0.0));
    }

    // ---- Koda Connect (secure LAN remote control & sync) -----------------------------------

    fn push_connect(&self) {
        let Some(ui) = self.ui() else { return };
        let store = self
            .connect_server
            .as_ref()
            .map(|s| s.snapshot_store())
            .unwrap_or_else(|| self.connect_store.clone());

        ui.set_set_connect_enabled(self.settings.connect_enabled);
        ui.set_set_connect_usb(self.settings.connect_usb);
        let port = self.connect_server.as_ref().map_or(connect::DEFAULT_TCP_PORT, |s| s.port());
        let lan = connect::local_lan_ip();
        self.push_pair_code(&ui, lan.map(|ip| format!("{ip}:{port}")), &store.pin);
        let ip = lan.map(|v| v.to_string()).unwrap_or_else(|| "127.0.0.1".into());
        #[allow(unused_mut)]
        let mut where_ = format!("{ip}:{port}");
        #[cfg(feature = "desktop")]
        if let Some(phones) = self.usb_bridge.as_ref().map(|b| b.phones()).filter(|p| !p.is_empty()) {
            where_.push_str(&format!(" · por USB: {}", phones.join(", ")));
        }
        ui.set_connect_local_addr(where_.into());
        ui.set_connect_pin(store.pin.into());

        let peers_text = match store.peers.len() {
            0 => "Ningún dispositivo vinculado todavía".to_string(),
            1 => format!("1 dispositivo vinculado ({})", store.peers[0].device_name),
            n => {
                let mut names: Vec<&str> = store.peers.iter().rev().map(|p| p.device_name.as_str()).collect();
                names.dedup();
                let more = if names.len() > 3 { "…" } else { "" };
                names.truncate(3);
                format!("{n} dispositivos vinculados ({}{more})", names.join(", "))
            }
        };
        ui.set_connect_peers_text(peers_text.into());

        if let Some(target) = &store.target {
            ui.set_connect_paired_name(target.host_name.clone().into());
            ui.set_connect_paired_addr(target.addr.clone().into());
            ui.set_connect_paired_phone(target.phone);
        } else {
            ui.set_connect_paired_name(SharedString::new());
            ui.set_connect_paired_addr(SharedString::new());
        }
        ui.set_connect_remote_active(self.connect_remote_active);
        ui.set_connect_busy(self.connect_busy);
    }

    fn sync_connect_server(&mut self) {
        if !self.settings.connect_enabled {
            self.connect_server = None;
            self.host_keep();
            #[cfg(feature = "desktop")]
            {
                self.usb_bridge = None;
            }
            self.push_connect();
            return;
        }
        if self.connect_server.is_some() {
            self.sync_usb_bridge();
            self.push_connect();
            return;
        }
        let store = self.connect_store.clone();
        let handler: connect::AppRpcHandler = std::sync::Arc::new(|req| {
            let (tx, rx) = std::sync::mpsc::sync_channel(1);
            let dispatched = slint::invoke_from_event_loop(move || {
                let resp = APP
                    // try_borrow_mut: a busy app answers "ocupada" instead of panicking the UI thread.
                    .with(|cell| cell.try_borrow_mut().ok().and_then(|mut slot| slot.as_mut().map(|app| app.handle_connect_rpc(req))))
                    .unwrap_or_else(|| connect::RpcResponse::Error("Aplicación ocupada".into()));
                let _ = tx.send(resp);
            });
            if dispatched.is_err() {
                return connect::RpcResponse::Error("Bucle de eventos no disponible".into());
            }
            rx.recv_timeout(Duration::from_secs(8))
                .unwrap_or_else(|_| connect::RpcResponse::Error("El otro equipo tarda demasiado en responder".into()))
        });
        let may_pair: connect::PairGate = std::sync::Arc::new(|| {
            if cfg!(not(target_os = "android")) {
                return true;
            }
            let (tx, rx) = std::sync::mpsc::sync_channel(1);
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| {
                    let _ = tx.send(app.pin_on_screen());
                })
            });
            rx.recv_timeout(Duration::from_secs(2)).unwrap_or(false)
        });
        match connect::start_server(store, connect::DEFAULT_TCP_PORT, handler, may_pair) {
            Ok(srv) => {
                self.connect_server = Some(srv);
                self.host_used();
                self.sync_usb_bridge();
                self.push_connect();
            }
            Err(err) => {
                self.settings.connect_enabled = false;
                self.persist_soon();
                self.push_connect();
                self.notify(format!("Koda Connect: {err}"));
            }
        }
    }

    /// The USB tunnels run while the server does and the developer option is on.
    fn sync_usb_bridge(&mut self) {
        #[cfg(feature = "desktop")]
        {
            let port = self.connect_server.as_ref().map(|s| s.port()).filter(|_| self.settings.connect_usb);
            match port {
                Some(port) if self.usb_bridge.is_none() => {
                    self.usb_bridge = usb_bridge::UsbBridge::start(port, || {
                        let _ = slint::invoke_from_event_loop(|| with_app(|app| app.push_connect()));
                    });
                    if self.usb_bridge.is_none() {
                        self.notify("No se encontró adb en este PC: instala Android platform-tools para usar el cable USB".into());
                    }
                }
                None => self.usb_bridge = None,
                _ => {}
            }
        }
    }

    fn remote_state_snapshot(&self) -> connect::RemoteState {
        let track = self.index.and_then(|i| self.queue.get(i));
        let cover_url = track.and_then(|t| match &t.art {
            ArtSource::Url(u) if u.starts_with("https://") => Some(u.clone()),
            _ => None,
        });
        // Cap serialized queue snapshot to 200 items so LAN polls stay tiny (`< 16 KB`).
        let queue: Vec<connect::RemoteQueueEntry> = self
            .order
            .iter()
            .take(200)
            .filter_map(|&idx| {
                let t = self.queue.get(idx)?;
                let yt_id = match &t.source {
                    Source::YouTube { id, .. } => Some(id.clone()),
                    Source::File(p) => self.yt_ids.get(p).cloned(),
                };
                let cover = match &t.art {
                    ArtSource::Url(u) if u.starts_with("https://") => Some(u.clone()),
                    _ => None,
                };
                Some(connect::RemoteQueueEntry {
                    title: t.title.clone(),
                    artist: t.artist.clone(),
                    album: t.album.clone(),
                    duration: t.duration,
                    playing: self.index == Some(idx),
                    yt_id,
                    cover_key: match &t.art {
                        ArtSource::Song(_) => Some(remote_cover_key(&t.art_key)),
                        _ => None,
                    },
                    cover_url: cover,
                })
            })
            .collect();
        let cover_key = track.and_then(|t| match &t.art {
            ArtSource::Song(_) if cover_url.is_none() => Some(remote_cover_key(&t.art_key)),
            _ => None,
        });
        connect::RemoteState {
            host_name: self.connect_store.host_name.clone(),
            title: track.map(|t| t.title.clone()).unwrap_or_else(|| "Nada en reproducción".into()),
            artist: track.map(|t| t.byline()).unwrap_or_else(|| "Elige una canción".into()),
            album: track.map(|t| t.album.clone()).unwrap_or_default(),
            cover_url,
            cover_key,
            playing: self.playing,
            position: self.position.max(0.0),
            duration: self.duration.max(0.0),
            #[cfg(target_os = "android")]
            volume: android::music_volume(),
            #[cfg(not(target_os = "android"))]
            volume: self.settings.volume,
            shuffle: self.settings.shuffle,
            repeat_mode: self.settings.repeat,
            effects: Some(self.settings.effects.clone()),
            rate: self.settings.rate,
            queue,
        }
    }

    fn handle_connect_rpc(&mut self, req: connect::RpcRequest) -> connect::RpcResponse {
        if let Some(srv) = &self.connect_server {
            self.connect_store = srv.snapshot_store();
            self.push_connect();
        }
        match req {
            connect::RpcRequest::GetState => connect::RpcResponse::State(self.remote_state_snapshot()),
            connect::RpcRequest::GetCover => {
                let Some(track) = self.index.and_then(|i| self.queue.get(i)) else {
                    return connect::RpcResponse::Error("Nada en reproducción".into());
                };
                let ArtSource::Song(path) = &track.art else {
                    return connect::RpcResponse::Error("Sin carátula local".into());
                };
                let key = remote_cover_key(&track.art_key);
                if let Some((served, b64)) = &self.served_cover {
                    if *served == key {
                        return connect::RpcResponse::Cover { key, jpeg_b64: b64.clone() };
                    }
                }
                match art::cover_jpeg(path, 640) {
                    Some(jpeg) => {
                        use base64::Engine as _;
                        let b64 = base64::engine::general_purpose::STANDARD.encode(jpeg);
                        self.served_cover = Some((key.clone(), b64.clone()));
                        connect::RpcResponse::Cover { key, jpeg_b64: b64 }
                    }
                    None => connect::RpcResponse::Error("Sin carátula".into()),
                }
            }
            connect::RpcRequest::Friends { ticket, book } => self.pals_asked(ticket, *book),
            connect::RpcRequest::GetQueueCover(key) => {
                let found = self.order.iter().take(200).filter_map(|&i| self.queue.get(i)).find_map(|t| match &t.art {
                    ArtSource::Song(path) if remote_cover_key(&t.art_key) == key => Some((t.art_key.clone(), path.clone())),
                    _ => None,
                });
                // The list's thumbnail is already on disk most of the time.
                let bytes = found.and_then(|(art_key, path)| {
                    art::cached_file(&art_key).and_then(|f| std::fs::read(f).ok()).or_else(|| art::cover_jpeg(&path, art::SIZE))
                });
                match bytes {
                    Some(bytes) => {
                        use base64::Engine as _;
                        connect::RpcResponse::Cover { key, jpeg_b64: base64::engine::general_purpose::STANDARD.encode(bytes) }
                    }
                    None => connect::RpcResponse::Error("Sin carátula".into()),
                }
            }
            connect::RpcRequest::Command(cmd) => {
                if self.connect_remote_active {
                    return connect::RpcResponse::Error("Ese equipo está controlando otro".into());
                }
                self.host_used();
                match cmd {
                    connect::RemoteCmd::TogglePlay => self.toggle_play(),
                    connect::RemoteCmd::Play => {
                        if !self.playing {
                            self.toggle_play();
                        }
                    }
                    connect::RemoteCmd::Pause => {
                        if self.playing && !self.jam_toggles() {
                            self.engine.send(Command::Pause);
                        }
                    }
                    connect::RemoteCmd::Next => self.next(),
                    connect::RemoteCmd::Previous => self.previous(),
                    connect::RemoteCmd::Seek(s) if self.jam_seeks(s) => {}
                    connect::RemoteCmd::Seek(s) => self.engine.send(Command::Seek(s)),
                    // The volume of a phone is the phone's, the one its buttons move.
                    #[cfg(target_os = "android")]
                    connect::RemoteCmd::Volume(v) => android::set_music_volume(v),
                    #[cfg(not(target_os = "android"))]
                    connect::RemoteCmd::Volume(v) => {
                        let v = v.clamp(0.0, 200.0).round();
                        self.settings.volume = v;
                        self.engine.send(Command::Volume(self.output_volume(v) * self.duck_level));
                        if let Some(ui) = self.ui() {
                            ui.set_volume(v);
                        }
                        self.refresh_limiter_status();
                        self.persist_soon();
                    }
                    connect::RemoteCmd::ToggleShuffle => self.toggle_shuffle(),
                    connect::RemoteCmd::CycleRepeat => self.cycle_repeat(),
                    connect::RemoteCmd::PlayTrack { yt_id, title, artist, album, duration, thumbnail } => {
                        if let Some(id) = yt_id {
                            let yt = YtTrack {
                                id,
                                title,
                                artist,
                                album,
                                duration,
                                thumbnail,
                                artist_id: None,
                            };
                            let t = self.yt_track(&yt);
                            self.play_list(vec![t], 0, false);
                        } else if let Some(local_path) = self.match_fingerprint_path(&artist, &title, duration) {
                            let library = self.library_map();
                            let item = Item::Local {
                                path: local_path,
                                title,
                                artist,
                                album,
                                duration,
                                art_key: String::new(),
                            };
                            let t = Track::from_item(&item, self.settings.prefer_opus, &library);
                            drop(library);
                            self.play_list(vec![t], 0, false);
                        } else {
                            let query = format!("{artist} {title}").trim().to_string();
                            if !query.is_empty() {
                                online::search(query, |res| {
                                    if let Ok(found) = res {
                                        if let Some(first) = found.tracks.into_iter().next() {
                                            let _ = slint::invoke_from_event_loop(move || {
                                                with_app(|app| {
                                                    let t = app.yt_track(&first);
                                                    app.play_list(vec![t], 0, false);
                                                });
                                            });
                                        }
                                    }
                                });
                            }
                        }
                    }
                    connect::RemoteCmd::PlayTracks { tracks, start, shuffled } => {
                        let mut resolved = Vec::new();
                        let mut picked_local = 0usize;
                        for (i, raw) in tracks.into_iter().take(250).enumerate() {
                            if let Some(t) = self.resolve_remote_spec(raw) {
                                if i < start {
                                    picked_local += 1;
                                }
                                resolved.push(t);
                            }
                        }
                        if !resolved.is_empty() {
                            self.play_list(resolved, picked_local, shuffled);
                        }
                    }
                    connect::RemoteCmd::EnqueueTracks { mode, tracks } => {
                        let mut resolved = Vec::new();
                        for raw in tracks.into_iter().take(150) {
                            if let Some(t) = self.resolve_remote_spec(raw) {
                                resolved.push(t);
                            }
                        }
                        if !resolved.is_empty() {
                            match mode {
                                connect::EnqueueMode::PlayNext => self.insert_next(resolved),
                                connect::EnqueueMode::AddToQueue => self.append(resolved),
                            }
                        }
                    }
                    connect::RemoteCmd::QueueActivate(row) => {
                        if let Some(&idx) = self.order.get(row) {
                            self.play_index(idx);
                        }
                    }
                    connect::RemoteCmd::QueueRemove(row) => {
                        self.queue_action(row, "remove-queue");
                    }
                    connect::RemoteCmd::QueuePlayNext(row) => {
                        self.queue_action(row, "play-next");
                    }
                    connect::RemoteCmd::QueueMove { from, to } => {
                        self.queue_move(from, to);
                    }
                    connect::RemoteCmd::QueueClear => {
                        self.queue_clear();
                    }
                    connect::RemoteCmd::SetEffects { effects, rate } => {
                        let fx = effects.clamped();
                        let r = (rate.clamp(0.25, 4.0) * 100.0).round() / 100.0;
                        self.draft = fx.clone();
                        self.draft_rate = r;
                        if !self.is_preset_curve() {
                            self.settings.eq_custom = Some(EqCurve { preamp: fx.eq_preamp, bands: fx.eq_bands });
                        }
                        self.settings.effects = fx.clone();
                        self.settings.rate = r;
                        self.engine.send(Command::Effects(fx));
                        if self.jam.is_none() {
                            self.engine.send(Command::Rate(r));
                        }
                        self.push_effect_models();
                        self.persist_soon();
                    }
                }
                connect::RpcResponse::Ack(self.remote_state_snapshot())
            }
            connect::RpcRequest::Sync(incoming) => {
                let summary = self.merge_sync_bundle(incoming);
                let merged = self.export_sync_bundle();
                connect::RpcResponse::Synced { bundle: merged, summary }
            }
        }
    }

    fn export_sync_bundle(&self) -> connect::SyncBundle {
        connect::sanitize_bundle(connect::SyncBundle {
            playlists: self.playlists.clone(),
            followed: self.followed.clone(),
            listens: stats::load(),
        })
    }

    fn resolve_synced_item(&self, item: Item) -> Item {
        match item {
            Item::Local { title, artist, album, duration, art_key, .. } => {
                let resolved_path = self
                    .match_fingerprint_path(&artist, &title, duration)
                    .unwrap_or_default();
                let resolved_art = if art_key.is_empty() && !album.is_empty() {
                    format!("{}\u{1f}{}", normalize(&artist), normalize(&album))
                } else {
                    art_key
                };
                Item::Local {
                    path: resolved_path,
                    title,
                    artist,
                    album,
                    duration,
                    art_key: resolved_art,
                }
            }
            yt @ Item::YouTube { .. } => yt,
        }
    }

    fn item_sync_key(item: &Item) -> String {
        match item {
            Item::YouTube { id, .. } => format!("y:{id}"),
            Item::Local { artist, title, .. } => format!("fp:{}", fingerprint(artist, title)),
        }
    }

    fn merge_sync_bundle(&mut self, incoming: connect::SyncBundle) -> connect::SyncCounts {
        let incoming = connect::sanitize_bundle(incoming);
        let mut counts = connect::SyncCounts::default();

        // 1. Merge playlists ("Mis favoritos" id=0 first, others matched by case-insensitive name).
        playlists::with_favorites(&mut self.playlists);
        for remote_pl in incoming.playlists {
            let is_fav = remote_pl.id == playlists::FAVORITES
                || remote_pl.name.trim().eq_ignore_ascii_case(playlists::FAVORITES_NAME);
            let target_idx = if is_fav {
                Some(0)
            } else if remote_pl.community.is_some() {
                self.playlists.iter().position(|p| p.community == remote_pl.community)
            } else {
                self.playlists
                    .iter()
                    .enumerate()
                    .skip(1)
                    .find(|(_, p)| p.community.is_none() && p.name.trim().eq_ignore_ascii_case(remote_pl.name.trim()))
                    .map(|(i, _)| i)
            };

            let idx = match target_idx {
                Some(i) => i,
                None if !remote_pl.name.trim().is_empty() => {
                    let id = playlists::next_id(&self.playlists);
                    self.playlists.push(Playlist {
                        unavailable: Vec::new(),
                        pinned: None,
                        renamed: false,
                        id,
                        name: remote_pl.name.trim().to_string(),
                        items: Vec::new(),
                        origin: remote_pl.origin.clone(),
                        shared: None,
                        community: remote_pl.community.clone(),
                        brought: remote_pl.brought,
                    });
                    counts.playlists += 1;
                    self.playlists.len() - 1
                }
                None => continue,
            };

            // What friends took out of a shared list must not come back from an older one.
            if self.playlists[idx].shared.is_some() || (target_idx.is_some() && self.playlists[idx].community.is_some()) {
                continue;
            }

            let mut existing_keys: HashSet<String> =
                self.playlists[idx].items.iter().map(Self::item_sync_key).collect();
            for raw_item in remote_pl.items {
                let resolved = self.resolve_synced_item(raw_item);
                let key = Self::item_sync_key(&resolved);
                if existing_keys.insert(key) {
                    self.playlists[idx].items.push(resolved);
                    if is_fav {
                        counts.favorites += 1;
                    }
                }
            }
        }
        self.save_playlists();
        self.refresh_favorites();

        // 2. Merge followed artists.
        for rf in incoming.followed {
            let pos = follow::position(&self.followed, rf.channel.as_deref(), &normalize(&rf.name), normalize);
            match pos {
                Some(i) => {
                    if self.followed[i].channel.is_none() && rf.channel.is_some() {
                        self.followed[i].channel = rf.channel;
                    }
                    if self.followed[i].image.is_none() && rf.image.is_some() {
                        self.followed[i].image = rf.image;
                    }
                }
                None => {
                    self.followed.push(rf);
                    counts.artists += 1;
                }
            }
        }
        follow::save(&self.followed);

        // 3. Merge listening history (`history.jsonl`), resolving local song keys when present.
        let resolved_listens: Vec<stats::Listen> = incoming
            .listens
            .into_iter()
            .map(|mut l| {
                l.item = self.resolve_synced_item(l.item);
                if let Item::Local { path, .. } = &l.item {
                    if !path.as_os_str().is_empty() {
                        l.k = format!("f:{}", path.to_string_lossy().to_lowercase());
                    }
                }
                l
            })
            .collect();
        let (added_listens, _) = stats::merge_and_save(&resolved_listens);
        counts.listens = added_listens;
        if added_listens > 0 {
            self.song_stats = stats::per_song(&stats::load());
            self.home_stamp = None;
        }
        if self.view == View::Stats {
            self.refresh_stats();
        } else {
            self.render();
        }
        counts
    }

    fn connect_rotate_pin(&mut self) {
        if let Some(srv) = &self.connect_server {
            self.connect_store.pin = srv.rotate_pin();
        } else {
            self.connect_store.rotate_pin();
        }
        self.push_connect();
        self.notify("Nuevo PIN de vinculación generado".into());
    }

    fn connect_revoke(&mut self) {
        if let Some(srv) = &self.connect_server {
            self.connect_store = srv.revoke_all();
        } else {
            self.connect_store.revoke_all_peers();
        }
        self.push_connect();
        self.notify("Dispositivos desvinculados y PIN renovado".into());
    }

    fn connect_discover(&mut self) {
        if self.connect_busy {
            return;
        }
        self.connect_busy = true;
        self.push_connect();
        let own = self.connect_store.host_id.clone();
        std::thread::spawn(move || {
            let found = connect::discover_hosts(&own);
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| {
                    app.connect_busy = false;
                    let rows: Vec<ConnectHost> = found
                        .iter()
                        .map(|h| ConnectHost {
                            name: h.host_name.clone().into(),
                            addr: h.addr.clone().into(),
                            phone: h.phone,
                        })
                        .collect();
                    if let Some(first) = found.first() {
                        if let Some(ui) = app.ui() {
                            if ui.get_connect_addr_input().trim().is_empty() {
                                ui.set_connect_addr_input(first.addr.clone().into());
                            }
                        }
                    }
                    let n = rows.len();
                    app.connect_hosts.set_vec(rows);
                    app.push_connect();
                    // The sheet says it in its place, and a notice would cover its main button.
                    if app.ui().is_some_and(|ui| ui.get_link_open()) {
                    } else if n == 0 {
                        app.notify("No encontré ningún equipo. Comprueba que Koda esté abierto allí con el control remoto activado, y en la misma red".into());
                    } else {
                        app.notify(count(n, "equipo encontrado", "equipos encontrados"));
                    }
                });
            });
        });
    }

    fn connect_pair(&mut self, addr: String, pin: String) {
        if self.connect_busy {
            return;
        }
        self.connect_busy = true;
        self.push_connect();
        let dev_name = connect::default_device_name();
        std::thread::spawn(move || {
            let res = connect::pair_with_host(&addr, &pin, &dev_name);
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| {
                    app.connect_busy = false;
                    match res {
                        Ok(target) => {
                            let host = target.host_name.clone();
                            app.connect_store.target = Some(target);
                            app.connect_store.save();
                            app.push_pals();
                            if let Some(ui) = app.ui() {
                                ui.set_connect_pin_input(SharedString::new());
                            }
                            app.connect_set_remote(true);
                            app.notify(format!("Vinculado de forma segura con {host}"));
                        }
                        Err(err) => {
                            app.push_connect();
                            app.notify(err);
                        }
                    }
                });
            });
        });
    }

    fn connect_unpair(&mut self) {
        self.connect_set_remote(false);
        self.connect_store.target = None;
        self.connect_store.save();
        self.push_connect();
        self.push_pals();
        self.notify("Equipo desvinculado".into());
    }

    fn connect_set_remote(&mut self, active: bool) {
        if active && self.connect_store.target.is_none() {
            self.notify("Primero vincula el otro equipo con su PIN".into());
            self.push_connect();
            return;
        }
        // One role at a time (see host.rs).
        if active && self.settings.connect_enabled {
            self.connect_host(false);
        }
        if active {
            self.jam_leave();
        }
        self.connect_remote_active = active;
        self.connect_poll_failures = 0;
        self.remote_effects_edited_at = None;
        self.remote_volume_edited_at = None;
        self.remote_state_synced = false;
        self.remote_media_sig.clear();
        if active {
            self.remote_volume = self.settings.volume;
            self.remote_eq_custom = None;
            // Pause local audio on the phone while controlling the PC.
            if self.playing {
                self.engine.send(Command::Pause);
            }
            #[cfg(target_os = "android")]
            android::set_remote_volume_state(true, self.remote_volume.round() as i32);
            self.poll_remote_state();
            self.connect_poll_timer.start(TimerMode::Repeated, Duration::from_millis(800), || {
                with_app(App::poll_remote_state);
            });
        } else {
            self.connect_poll_timer.stop();
            self.remote_tick_timer.stop();
            self.remote_clock = None;
            self.remote_rtt = 0.0;
            self.connect_cover_url = None;
            self.connect_cover_key = None;
            self.connect_cover_jpeg = None;
            self.connect_cover_image = None;
            self.last_remote_state = None;
            self.lyrics_for = None;
            self.remote_eq_custom = None;
            self.remote_queue_art_keys.clear();
            #[cfg(target_os = "android")]
            android::set_remote_volume_state(false, self.settings.volume.round() as i32);
            // Restore phone's own local EQ/Effects, transport state, volume, and active track immediately.
            self.draft = self.settings.effects.clone();
            self.draft_rate = self.settings.rate;
            self.push_effect_models();
            self.push_settings();
            if let Some(ui) = self.ui() {
                ui.set_volume(self.settings.volume);
                ui.set_playing(self.playing);
                ui.global::<Spin>().set_playing(self.playing);
                ui.set_shuffle(self.settings.shuffle);
                ui.set_repeat_mode(self.settings.repeat);
            }
            if let Some(local_idx) = self.index {
                self.set_current(local_idx);
                if let Some(ui) = self.ui() {
                    ui.set_position(self.position as f32);
                    ui.set_duration(self.duration.max(1.0) as f32);
                    ui.set_position_text(library::format_time(self.position).into());
                    ui.set_duration_text(library::format_time(self.duration).into());
                }
            } else {
                self.show_nothing();
            }
            self.render_queue();
            #[cfg(any(feature = "desktop", target_os = "android"))]
            self.update_system_media();
        }
        self.push_connect();
    }

    #[allow(dead_code)]
    fn remote_volume_step(&mut self, delta: f32) {
        if !self.connect_remote_active {
            return;
        }
        let next = (self.remote_volume + delta).clamp(0.0, 200.0).round();
        self.remote_volume_set(next);
    }

    #[allow(dead_code)]
    fn remote_volume_set(&mut self, volume: f32) {
        if !self.connect_remote_active {
            return;
        }
        let v = volume.clamp(0.0, 200.0).round();
        self.remote_volume = v;
        self.remote_volume_edited_at = Some(Instant::now());
        if let Some(ui) = self.ui() {
            ui.set_volume(v);
        }
        #[cfg(target_os = "android")]
        android::set_remote_volume_state(true, v as i32);
        self.notify(format!("Volumen de {}: {v:.0} %", self.there()));
        self.send_remote_cmd(connect::RemoteCmd::Volume(v));
    }

    fn send_remote_cmd(&mut self, cmd: connect::RemoteCmd) {
        let Some(target) = self.connect_store.target.clone() else {
            self.connect_set_remote(false);
            return;
        };
        connect::enqueue_rpc(
            target,
            connect::RpcRequest::Command(cmd),
            Duration::from_secs(5),
            move |res| {
                let _ = slint::invoke_from_event_loop(move || {
                    with_app(|app| {
                        if !app.connect_remote_active {
                            return;
                        }
                        match res {
                            Ok(connect::RpcResponse::Ack(st)) | Ok(connect::RpcResponse::State(st)) => {
                                app.connect_poll_failures = 0;
                                app.apply_remote_state(st);
                            }
                            Ok(_) => {}
                            Err(err) => app.notify(format!("Control remoto: {err}")),
                        }
                    });
                });
            },
        );
    }

    fn poll_remote_state(&mut self) {
        if !self.connect_remote_active || self.connect_poll_busy {
            return;
        }
        let Some(target) = self.connect_store.target.clone() else {
            self.connect_set_remote(false);
            return;
        };
        self.connect_poll_busy = true;
        let sent = Instant::now();
        connect::enqueue_rpc(
            target,
            connect::RpcRequest::GetState,
            Duration::from_millis(2200),
            move |res| {
                let rtt = sent.elapsed().as_secs_f64();
                let _ = slint::invoke_from_event_loop(move || {
                    with_app(|app| {
                        app.connect_poll_busy = false;
                        if !app.connect_remote_active {
                            return;
                        }
                        match res {
                            Ok(connect::RpcResponse::State(st)) => {
                                app.connect_poll_failures = 0;
                                // Smoothed, so one slow answer doesn't shift the clock.
                                app.remote_rtt = if app.remote_rtt == 0.0 { rtt } else { app.remote_rtt * 0.7 + rtt * 0.3 };
                                app.apply_remote_state(st);
                            }
                            Ok(_) => {}
                            Err(_) => {
                                app.connect_poll_failures += 1;
                                if app.connect_poll_failures == 3 {
                                    app.find_host_again();
                                }
                                if app.connect_poll_failures >= 8 {
                                    app.connect_set_remote(false);
                                    app.notify(format!("Se perdió la conexión con {}", app.there()));
                                }
                            }
                        }
                    });
                });
            },
        );
    }

    /// Asks the PC for the current song's cover (a file of its own, so there is no URL to load).
    fn fetch_remote_cover(&mut self, key: String) {
        let Some(target) = self.connect_store.target.clone() else { return };
        connect::enqueue_rpc(target, connect::RpcRequest::GetCover, Duration::from_secs(6), move |res| {
            let jpeg = match res {
                Ok(connect::RpcResponse::Cover { key: got, jpeg_b64 }) if got == key => {
                    use base64::Engine as _;
                    base64::engine::general_purpose::STANDARD.decode(jpeg_b64).ok()
                }
                _ => None,
            };
            let Some(jpeg) = jpeg else { return };
            // Decoded here, off the UI thread.
            let Some(thumb) = image::load_from_memory(&jpeg).ok().map(|img| {
                img.resize_to_fill(art::SIZE, art::SIZE, image::imageops::FilterType::Triangle).to_rgba8()
            }) else {
                return;
            };
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| {
                    if !app.connect_remote_active || app.connect_cover_key.as_deref() != Some(key.as_str()) {
                        return;
                    }
                    app.connect_cover_jpeg = Some(jpeg);
                    let buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(thumb.as_raw(), thumb.width(), thumb.height());
                    let image = Image::from_rgba8(buf);
                    app.connect_cover_image = Some(image.clone());
                    if let Some(ui) = app.ui() {
                        ui.set_now_cover(image);
                        ui.set_has_now_cover(true);
                    }
                    app.apply_accent();
                    if app.big_picture {
                        app.load_large_art();
                    }
                })
            });
        });
    }

    /// Asks the PC for the next missing cover of the queue (songs that only the PC has), one at a
    /// time and only around the playing song, so controls never wait behind pictures.
    fn fetch_queue_cover(&mut self) {
        if self.queue_cover_busy || !self.connect_remote_active {
            return;
        }
        let Some(st) = &self.last_remote_state else { return };
        let playing = st.queue.iter().position(|e| e.playing).unwrap_or(0);
        let Some(key) = st
            .queue
            .iter()
            .skip(playing.saturating_sub(4))
            .take(30)
            .filter(|e| e.cover_url.is_none())
            .filter_map(|e| e.cover_key.clone())
            .find(|key| !self.art.contains_key(&queue_cover_art_key(key)))
        else {
            return;
        };
        let Some(target) = self.connect_store.target.clone() else { return };
        self.queue_cover_busy = true;
        connect::enqueue_rpc(target, connect::RpcRequest::GetQueueCover(key.clone()), Duration::from_secs(4), move |res| {
            // Decoded here, off the UI thread. `Ok(None)`: that song has no cover.
            let thumb = match res {
                Ok(connect::RpcResponse::Cover { key: got, jpeg_b64 }) if got == key => {
                    use base64::Engine as _;
                    Ok(base64::engine::general_purpose::STANDARD
                        .decode(jpeg_b64)
                        .ok()
                        .and_then(|bytes| image::load_from_memory(&bytes).ok())
                        .map(|img| img.resize_to_fill(art::SIZE, art::SIZE, image::imageops::FilterType::Triangle).to_rgba8()))
                }
                Ok(_) => Ok(None),
                Err(_) => Err(()),
            };
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| {
                    app.queue_cover_busy = false;
                    // The connection failed: the next poll asks again.
                    let Ok(thumb) = thumb else { return };
                    let image = thumb.map(|t| {
                        Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(t.as_raw(), t.width(), t.height()))
                    });
                    app.art_arrived(queue_cover_art_key(&key), image);
                    app.fetch_queue_cover();
                })
            });
        });
    }

    /// The PC's position as of now, moving on from the last poll while it plays.
    fn remote_position_now(&self) -> Option<f64> {
        let (base, at, playing, duration) = self.remote_clock?;
        let pos = if playing { base + at.elapsed().as_secs_f64() } else { base };
        Some(if duration > 0.0 { pos.min(duration) } else { pos })
    }

    /// A poll's position: half the round trip has passed since the PC read it. Small differences
    /// keep the running clock (no jitter); a real change (a seek, a pause, a new song) jumps.
    fn remote_clock_heard(&mut self, position: f64, playing: bool, duration: f64) {
        let heard = if playing { position + self.remote_rtt / 2.0 } else { position };
        let keep = playing
            && matches!(self.remote_clock, Some((_, _, true, d)) if d == duration)
            && self.remote_position_now().is_some_and(|now| (now - heard).abs() < 0.25);
        if !keep {
            self.remote_clock = Some((heard, Instant::now(), playing, duration));
        }
        self.show_remote_position();
        if playing && !self.remote_tick_timer.running() {
            self.remote_tick_timer.start(TimerMode::Repeated, Duration::from_millis(250), || {
                with_app(App::show_remote_position);
            });
        } else if !playing {
            self.remote_tick_timer.stop();
        }
    }

    fn show_remote_position(&mut self) {
        if !self.connect_remote_active {
            self.remote_tick_timer.stop();
            return;
        }
        let (Some(pos), Some(ui)) = (self.remote_position_now(), self.ui()) else { return };
        ui.set_position(pos as f32);
        ui.set_position_text(library::format_time(pos).into());
        self.lyrics_progress(pos);
    }

    fn apply_remote_state(&mut self, st: connect::RemoteState) {
        let Some(ui) = self.ui() else { return };
        self.remote_state_synced = true;
        ui.set_now_title(st.title.clone().into());
        ui.set_now_artist(st.artist.clone().into());
        ui.set_playing(st.playing);
        ui.global::<Spin>().set_playing(st.playing);
        ui.set_duration(st.duration.max(1.0) as f32);
        ui.set_duration_text(library::format_time(st.duration).into());
        self.remote_clock_heard(st.position, st.playing, st.duration.max(0.0));
        let idle_from_vol = self
            .remote_volume_edited_at
            .is_none_or(|t| t.elapsed() > Duration::from_millis(1200));
        if idle_from_vol {
            let prev_rounded = self.remote_volume.round() as i32;
            let new_rounded = st.volume.round() as i32;
            self.remote_volume = st.volume;
            ui.set_volume(st.volume);
            #[cfg(target_os = "android")]
            if prev_rounded != new_rounded {
                android::set_remote_volume_state(true, new_rounded);
            }
            #[cfg(not(target_os = "android"))]
            let _ = (prev_rounded, new_rounded);
        }
        ui.set_shuffle(st.shuffle);
        ui.set_repeat_mode(st.repeat_mode);
        ui.set_has_now(!st.title.is_empty() || !st.queue.is_empty());

        #[cfg(target_os = "android")]
        {
            let sig = format!(
                "{}|{}|{}|{}|{}",
                st.title,
                st.artist,
                st.playing,
                st.cover_url.as_deref().unwrap_or(""),
                (st.position as i64) / 10
            );
            if sig != self.remote_media_sig {
                self.remote_media_sig = sig;
                android::update_media_session(
                    if st.title.is_empty() { "Koda · Control remoto" } else { &st.title },
                    &st.artist,
                    &st.album,
                    (st.duration.max(0.0) * 1000.0) as i64,
                    (st.position.max(0.0) * 1000.0) as i64,
                    st.playing,
                    st.cover_url.as_deref().unwrap_or(""),
                );
            }
        }

        // Sync PC's live EQ/AutoEq/Semitones/Speed into the Effects drawer unless the user just
        // moved a slider in the last 1.4 seconds.
        let idle_from_edit = self
            .remote_effects_edited_at
            .is_none_or(|t| t.elapsed() > Duration::from_millis(1400));
        if idle_from_edit {
            if let Some(remote_fx) = st.effects.clone() {
                let clamped = remote_fx.clamped();
                let r = (st.rate.clamp(0.25, 4.0) * 100.0).round() / 100.0;
                if self.draft != clamped || (self.draft_rate - r).abs() > 0.005 {
                    self.draft = clamped;
                    self.draft_rate = r;
                    if !self.is_preset_curve() && self.remote_eq_custom.is_none() {
                        self.remote_eq_custom = Some(EqCurve {
                            preamp: self.draft.eq_preamp,
                            bands: self.draft.eq_bands,
                        });
                    }
                    self.push_effect_models();
                }
            }
        }

        // Sync PC's live Playback Queue into the Cola drawer.
        let mut q_entries = Vec::with_capacity(st.queue.len());
        let mut q_keys = Vec::with_capacity(st.queue.len());
        for item in &st.queue {
            let (art, key_opt) = match &item.cover_url {
                Some(url) if url.starts_with("https://") => {
                    let k = format!("remote:{url}");
                    let img = self.art_for(&k, &ArtSource::Url(url.clone()));
                    (img, Some(k))
                }
                _ => match &item.cover_key {
                    Some(key) => {
                        let k = queue_cover_art_key(key);
                        (self.art.get(&k).cloned().flatten(), Some(k))
                    }
                    None => (None, None),
                },
            };
            q_keys.push(key_opt);
            let subtitle = if item.album.is_empty() {
                item.artist.clone()
            } else if item.artist.is_empty() {
                item.album.clone()
            } else {
                format!("{}  ·  {}", item.artist, item.album)
            };
            q_entries.push(Entry {
                name: item.title.clone().into(),
                detail: subtitle.into(),
                duration: library::format_time(item.duration).into(),
                is_dir: false,
                playing: item.playing,
                cover: art.clone().unwrap_or_default(),
                has_cover: art.is_some(),
                local: item.yt_id.is_none(),
                online: item.yt_id.is_some(),
                downloaded: false,
                favorite: false,
                stats: SharedString::new(),
                unavailable: false,
                ..Default::default()
            });
        }
        self.remote_queue_art_keys = q_keys;
        // Polled every 800 ms: replacing the model would rebuild every row (and close a row's
        // open menu), so rows only change where the PC's queue did.
        if self.queue_entries.row_count() == q_entries.len() {
            for (row, entry) in q_entries.into_iter().enumerate() {
                if self.queue_entries.row_data(row).as_ref() != Some(&entry) {
                    self.queue_entries.set_row_data(row, entry);
                }
            }
        } else {
            self.queue_entries.set_vec(q_entries);
        }
        self.push_queue_at();

        let cover_changed = st.cover_url != self.connect_cover_url || st.cover_key != self.connect_cover_key;
        if cover_changed {
            self.connect_cover_url = st.cover_url.clone();
            self.connect_cover_key = st.cover_key.clone();
            self.connect_cover_jpeg = None;
            self.connect_cover_image = None;
            if let Some(key) = st.cover_key.clone().filter(|_| st.cover_url.is_none()) {
                ui.set_has_now_cover(false);
                self.fetch_remote_cover(key);
            } else if let Some(url) = st.cover_url.clone() {
                let key = format!("remote:{url}");
                if let Some(img) = self.art_for(&key, &ArtSource::Url(url)) {
                    ui.set_now_cover(img);
                    ui.set_has_now_cover(true);
                } else {
                    ui.set_has_now_cover(false);
                }
            } else {
                ui.set_has_now_cover(false);
            }
        } else if let Some(url) = &self.connect_cover_url.clone() {
            let key = format!("remote:{url}");
            if let Some(img) = self.art_for(&key, &ArtSource::Url(url.clone())) {
                ui.set_now_cover(img);
                ui.set_has_now_cover(true);
            }
        }
        let song_changed = self
            .last_remote_state
            .as_ref()
            .is_none_or(|old| old.title != st.title || old.artist != st.artist);
        self.last_remote_state = Some(st);
        self.fetch_queue_cover();
        if song_changed {
            self.ensure_lyrics();
            self.apply_accent();
        }
        if self.big_picture {
            if cover_changed {
                self.load_large_art();
            }
            self.push_up_next();
        }
    }

    fn export_current_playlist_m3u8(&mut self) {
        let View::Playlist(id) = self.view else { return };
        self.export_playlist_m3u8(id);
    }

    /// Saves (or brings back) a copy of lists, history and settings.
    fn backup(&mut self, restore: bool) {
        #[cfg(feature = "desktop")]
        {
            let dialog = rfd::FileDialog::new().add_filter("Copia de Koda", &["koda"]);
            if restore {
                let Some(file) = dialog.set_title("Restaurar una copia").pick_file() else { return };
                self.notify(match backup::prepare(&paths::config(), &file) {
                    Ok(()) => "Copia lista: ocupará el lugar de lo actual la próxima vez que abras Koda".into(),
                    Err(error) => format!("No se pudo restaurar: {error}"),
                });
                return;
            }
            let Some(file) = dialog.set_title("Guardar una copia").set_file_name("Mi Koda.koda").save_file() else { return };
            self.settings.save();
            self.notify(match backup::save(&paths::config(), &file) {
                Ok(()) => "Copia guardada".into(),
                Err(error) => format!("No se pudo guardar la copia: {error}"),
            });
        }
        #[cfg(not(feature = "desktop"))]
        let _ = restore;
    }

    fn export_playlist_m3u8(&mut self, id: u64) {
        let Some(pl) = self.playlists.iter().find(|p| p.id == id).cloned() else { return };
        let m3u8 = playlists::export_m3u8(&pl);
        #[cfg(feature = "desktop")]
        {
            let default_name = format!("{}.m3u8", pl.name.trim().replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "_"));
            if let Some(dest) = rfd::FileDialog::new()
                .set_title("Exportar lista M3U8")
                .set_file_name(&default_name)
                .add_filter("Lista M3U8", &["m3u8", "m3u"])
                .save_file()
            {
                match std::fs::write(&dest, m3u8) {
                    Ok(()) => self.notify(format!("Lista exportada: {}", dest.display())),
                    Err(e) => self.notify(format!("No se pudo guardar M3U8: {e}")),
                }
            }
        }
        #[cfg(not(feature = "desktop"))]
        {
            let _ = m3u8;
        }
    }

    fn import_playlist_from_file(&mut self) {
        #[cfg(feature = "desktop")]
        {
            let Some(file) = rfd::FileDialog::new()
                .set_title("Importar lista M3U / M3U8")
                .add_filter("Listas M3U", &["m3u8", "m3u"])
                .pick_file()
            else {
                return;
            };
            let Ok(content) = std::fs::read_to_string(&file) else {
                self.notify("No se pudo leer el archivo M3U (verifica codificación UTF-8)".into());
                return;
            };
            let base = file.parent();
            let (title, raw_items) = playlists::import_m3u8(&content, base);
            if raw_items.is_empty() {
                self.notify("La lista M3U no contiene pistas válidas".into());
                return;
            }
            let fallback_name = file
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| playlists::next_name(&self.playlists));
            let name = title.unwrap_or(fallback_name);
            let id = playlists::next_id(&self.playlists);
            let count_items = raw_items.len();
            let resolved: Vec<Item> = raw_items
                .into_iter()
                .map(|it| match it {
                    Item::Local { path, title, artist, album, duration, art_key } => {
                        if path.is_file() {
                            let tags = library::read_tags(&path);
                            Item::Local {
                                path,
                                title: tags.title.filter(|s| !s.is_empty()).unwrap_or(title),
                                artist: tags.artist.filter(|s| !s.is_empty()).unwrap_or(artist),
                                album: tags.album.filter(|s| !s.is_empty()).unwrap_or(album),
                                duration: tags.duration.map_or(duration, |d| d.as_secs_f64()),
                                art_key,
                            }
                        } else {
                            self.resolve_synced_item(Item::Local { path, title, artist, album, duration, art_key })
                        }
                    }
                    yt => yt,
                })
                .collect();
            self.playlists.push(Playlist { community: None, brought: None, shared: None, unavailable: Vec::new(), pinned: None, renamed: false, id, name: name.clone(), items: resolved, origin: None });
            self.save_playlists();
            let idx = self.playlists.len() - 1;
            self.open_playlist(idx);
            self.notify(format!("Lista «{name}» importada ({count_items} canciones)"));
        }
    }

    fn set_import_busy(&mut self, busy: bool) {
        self.import_busy = busy;
        if let Some(ui) = self.ui() {
            ui.set_import_busy(busy);
        }
    }

    /// A public Spotify playlist: its songs from your music first, the rest from YouTube Music.
    /// The list appears with its first songs and fills up while Koda is used; a long one
    /// (thousands of songs take minutes) goes on where it was if Koda is closed meanwhile.
    fn import_spotify(&mut self, id: String) {
        self.set_import_busy(true);
        if let Some(job) = spotify::load_job().filter(|job| job.id == id) {
            self.notify(format!("Sigo trayendo «{}» donde quedó", job.name));
            return self.start_spotify_job(job);
        }
        self.notify("Leyendo la lista de Spotify…".into());
        self.push_import_status("Leyendo la lista de Spotify…".into());
        std::thread::spawn(move || {
            let result = spotify::fetch(&id);
            let _ = slint::invoke_from_event_loop(move || with_app(|app| app.spotify_fetched(id, result)));
        });
    }

    fn push_import_status(&self, text: String) {
        if let Some(ui) = self.ui() {
            ui.set_import_status(text.into());
            ui.set_import_stoppable(self.spotify_job.is_some());
        }
    }

    fn spotify_fetched(&mut self, id: String, result: Result<spotify::List, String>) {
        let list = match result {
            Ok(list) => list,
            Err(error) => {
                self.set_import_busy(false);
                self.push_import_status(error.clone());
                return self.notify(error);
            }
        };
        if let Some(ui) = self.ui() {
            ui.set_import_url_input(SharedString::new());
        }
        self.notify(format!("«{}»: {}. Puedes seguir usando Koda mientras se llena", list.name, count(list.songs.len(), "canción", "canciones")));
        let name = if list.name.is_empty() { playlists::next_name(&self.playlists) } else { list.name };
        let total = list.total.unwrap_or(list.songs.len());
        self.start_spotify_job(spotify::Job { id, playlist: None, name, songs: list.songs, next: 0, found: 0, from_library: 0, total, partial: list.partial });
    }

    fn start_spotify_job(&mut self, job: spotify::Job) {
        self.set_import_busy(true);
        spotify::save_job(Some(&job));
        self.spotify_job = Some(job);
        self.spotify_run += 1;
        self.spotify_failures = 0;
        self.spotify_pace = Some((Instant::now(), 0));
        self.spotify_step(self.spotify_run);
    }

    /// Looks for the next few songs. `run` tells a waiting step that the import was stopped.
    fn spotify_step(&mut self, run: u64) {
        if run != self.spotify_run {
            return;
        }
        let Some(job) = &self.spotify_job else { return };
        // The user deleted the list while it was filling: enough.
        if job.playlist.is_some_and(|id| !self.playlists.iter().any(|p| p.id == id)) {
            return self.stop_spotify_import();
        }
        if job.next >= job.songs.len() {
            return self.finish_spotify_import();
        }
        // Few at first, so the list shows up at once.
        let size = if job.next == 0 { 24 } else { 60 };
        let songs: Vec<spotify::Song> = job.songs[job.next..].iter().take(size).cloned().collect();
        let mut status = format!("«{}»: {} de {}", job.name, job.next, job.songs.len());
        if let Some((since, done)) = self.spotify_pace.filter(|(_, done)| *done >= 60) {
            let left = since.elapsed().as_secs_f64() / done as f64 * (job.songs.len() - job.next) as f64;
            status.push_str(&if left < 60.0 { " · queda menos de un minuto".to_string() } else { format!(" · quedan unos {} min", (left / 60.0).ceil() as u64) });
        }
        self.push_import_status(status);
        // Songs already in the library play from the user's files.
        let local: Vec<Option<Item>> = songs.iter().map(|song| self.library_item_for(song)).collect();
        let wanted: Vec<spotify::Song> = songs.iter().zip(&local).filter(|(_, item)| item.is_none()).map(|(song, _)| song.clone()).collect();
        online::match_songs(wanted, move |result| {
            let _ = slint::invoke_from_event_loop(move || with_app(|app| app.spotify_matched(run, songs, local, result)));
        });
    }

    /// A Spotify song's file in the library: same artist (any of them), title and about the same
    /// length.
    fn library_item_for(&self, song: &spotify::Song) -> Option<Item> {
        let title = song.title.as_str();
        // Without what a "(feat. X)" adds; a remix without its "(X Remix)" would be the original.
        let base = if online::is_version(title) { title } else { title.split(" (").next().unwrap_or(title) };
        let path = song
            .artists
            .iter()
            .chain(std::iter::once(&song.artists.join(", ")))
            .find_map(|artist| {
                self.match_fingerprint_path(artist, title, song.duration).or_else(|| self.match_fingerprint_path(artist, base, song.duration))
            })?;
        let library = self.library_map();
        library.get(&path).map(|s| Track::from_song(s).to_item())
    }

    fn spotify_matched(&mut self, run: u64, songs: Vec<spotify::Song>, local: Vec<Option<Item>>, result: Result<Vec<Option<youtube::YtTrack>>, String>) {
        if run != self.spotify_run {
            return;
        }
        let Some(mut job) = self.spotify_job.take() else { return };
        let found = match result {
            Ok(found) => found,
            Err(error) => {
                trace!("spotify import: {error}");
                self.spotify_failures += 1;
                let wait = 30 * u64::from(self.spotify_failures);
                let name = job.name.clone();
                self.spotify_job = Some(job);
                if self.spotify_failures <= 4 {
                    self.push_import_status(format!("«{name}»: YouTube Music no responde, vuelvo a intentarlo en {wait} s"));
                    Timer::single_shot(Duration::from_secs(wait), move || with_app(|app| app.spotify_step(run)));
                } else {
                    // Kept on disk: it goes on when Koda opens again or the link is pasted again.
                    self.spotify_job = None;
                    self.spotify_run += 1;
                    self.set_import_busy(false);
                    self.push_import_status(format!("«{name}» quedó en pausa: YouTube Music no responde. Sigue sola al volver a abrir Koda, o pega otra vez su enlace."));
                    self.notify(format!("«{name}» quedó en pausa: YouTube Music no responde"));
                }
                return;
            }
        };
        self.spotify_failures = 0;
        let mut found = found.into_iter();
        let mut items = Vec::new();
        for (song, local) in songs.iter().zip(local) {
            if let Some(item) = local {
                job.from_library += 1;
                items.push(item);
            } else if let Some(t) = found.next().flatten() {
                items.push(Item::YouTube {
                    id: t.id,
                    title: song.title.clone(),
                    artist: song.artists.join(", "),
                    album: t.album,
                    duration: if song.duration > 0.0 { song.duration } else { t.duration },
                    thumbnail: t.thumbnail,
                });
            }
        }
        job.next += songs.len();
        job.found += items.len();
        if let Some((_, done)) = &mut self.spotify_pace {
            *done += songs.len();
        }
        if !items.is_empty() {
            match job.playlist {
                Some(id) => {
                    if let Some(list) = self.playlists.iter_mut().find(|p| p.id == id) {
                        list.items.extend(items);
                        self.save_playlists();
                        if matches!(self.view, View::Playlist(v) if v == id) {
                            self.render();
                        }
                    }
                }
                None => {
                    let id = playlists::next_id(&self.playlists);
                    self.playlists.push(Playlist { community: None, brought: Some(playlists::Service::Spotify), shared: None, unavailable: Vec::new(), pinned: None, renamed: false, id, name: job.name.clone(), items, origin: None });
                    job.playlist = Some(id);
                    self.save_playlists();
                    self.open_playlist(self.playlists.len() - 1);
                }
            }
        }
        spotify::save_job(Some(&job));
        self.spotify_job = Some(job);
        self.spotify_step(run);
    }

    fn finish_spotify_import(&mut self) {
        let Some(job) = self.spotify_job.take() else { return };
        self.spotify_run += 1;
        spotify::save_job(None);
        self.set_import_busy(false);
        let message = job.summary();
        self.push_import_status(message.clone());
        self.notify(message);
    }

    /// The user's "Detener" (or the list was deleted): what came in stays.
    fn stop_spotify_import(&mut self) {
        let Some(job) = self.spotify_job.take() else { return };
        self.spotify_run += 1;
        spotify::save_job(None);
        self.set_import_busy(false);
        self.push_import_status(format!("Importación detenida: {} de «{}»", count(job.found, "canción", "canciones"), job.name));
    }

    fn import_playlist_from_url(&mut self, raw_url: String) {
        if self.import_busy {
            return;
        }
        let trimmed = raw_url.trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        if let Some(id) = spotify::playlist_id(&trimmed) {
            return self.import_spotify(id);
        }
        let Some(list_id) = playlists::extract_youtube_playlist_id(&trimmed) else {
            // Under the button, where it stays: a notice is cut on a phone and gone in seconds.
            self.push_import_status("Ese enlace no es de una lista. Vale uno de YouTube Music (…/playlist?list=…) o de Spotify (open.spotify.com/playlist/…).".into());
            return;
        };
        self.import_busy = true;
        if let Some(ui) = self.ui() {
            ui.set_import_busy(true);
        }
        self.push_import_status("Leyendo la lista de YouTube Music…".into());
        online::list(Target::Playlist(list_id), move |res| {
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| {
                    app.import_busy = false;
                    if let Some(ui) = app.ui() {
                        ui.set_import_busy(false);
                    }
                    match res {
                        Ok(list) => {
                            if list.tracks.is_empty() {
                                app.push_import_status("Esa lista está vacía o es privada. Hazla pública o «No listada» y prueba otra vez.".into());
                                return;
                            }
                            let name = if list.name.trim().is_empty() {
                                playlists::next_name(&app.playlists)
                            } else {
                                list.name.trim().to_string()
                            };
                            let items: Vec<Item> = list
                                .tracks
                                .iter()
                                .map(|yt| Item::YouTube {
                                    id: yt.id.clone(),
                                    title: yt.title.clone(),
                                    artist: yt.artist.clone(),
                                    album: yt.album.clone(),
                                    duration: yt.duration,
                                    thumbnail: yt.thumbnail.clone(),
                                })
                                .collect();
                            let n = items.len();
                            let id = playlists::next_id(&app.playlists);
                            app.playlists.push(Playlist { community: None, brought: Some(playlists::Service::YouTube), shared: None, unavailable: Vec::new(), pinned: None, renamed: false, id, name: name.clone(), items, origin: None });
                            app.save_playlists();
                            app.push_import_status(String::new());
                            if let Some(ui) = app.ui() {
                                ui.set_import_url_input(SharedString::new());
                            }
                            let idx = app.playlists.len() - 1;
                            app.open_playlist(idx);
                            app.notify(format!("Playlist «{name}» importada ({n} canciones)"));
                        }
                        Err(err) => app.push_import_status(format!("No se pudo importar la lista: {err}")),
                    }
                });
            });
        });
    }

    fn connect_sync(&mut self) {
        if self.connect_busy {
            return;
        }
        let Some(target) = self.connect_store.target.clone() else {
            self.notify("Primero vincula el otro equipo para sincronizar".into());
            return;
        };
        self.connect_busy = true;
        self.push_connect();
        let outgoing = self.export_sync_bundle();
        std::thread::spawn(move || {
            let res = connect::send_rpc(&target, connect::RpcRequest::Sync(outgoing), Duration::from_secs(20));
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| {
                    app.connect_busy = false;
                    match res {
                        Ok(connect::RpcResponse::Synced { bundle, summary: pc_added }) => {
                            let local_added = app.merge_sync_bundle(bundle);
                            app.push_connect();
                            let favs = pc_added.favorites + local_added.favorites;
                            let lists = pc_added.playlists + local_added.playlists;
                            let plays = pc_added.listens + local_added.listens;
                            app.notify(format!(
                                "Sincronización completa ({favs} fav · {lists} listas · {plays} escuchas nuevas)"
                            ));
                        }
                        Ok(_) => app.push_connect(),
                        Err(err) => {
                            app.push_connect();
                            app.notify(format!("No se pudo sincronizar: {err}"));
                        }
                    }
                });
            });
        });
    }
}

/// The GPU scene renderer lives with the window's OpenGL context; the app hands it each frame.
struct SceneState {
    renderer: Option<scenes::Renderer>,
    frame: Option<scenes::Frame>,
    /// Render size factor (0.25..1) that keeps the scene fluid on the GPU at hand: it drops while
    /// frames come slower than ~40 per second and creeps back up while there is room.
    quality: f32,
    last_frame: Option<std::time::Instant>,
    /// Smoothed time between frames, in seconds.
    frame_time: f32,
    /// When `quality` last changed (changes are spaced out: each one resizes the textures).
    adjusted: Option<std::time::Instant>,
}

impl Default for SceneState {
    fn default() -> Self {
        // Full size to start; it only drops if this GPU cannot keep up.
        let quality = 1.0;
        Self { renderer: None, frame: None, quality, last_frame: None, frame_time: 0.0, adjusted: None }
    }
}

impl SceneState {
    fn adapt(&mut self) {
        let now = std::time::Instant::now();
        if let Some(last) = self.last_frame.replace(now) {
            let dt = now.duration_since(last).as_secs_f32();
            // A pause (window hidden, nothing playing) is not a slow frame.
            if dt < 0.5 {
                self.frame_time = if self.frame_time == 0.0 { dt } else { self.frame_time * 0.9 + dt * 0.1 };
            }
        }
        if self.adjusted.is_some_and(|at| at.elapsed().as_millis() < 400) {
            return;
        }
        // Phones keep at least 0.7: below that the scene looks pixelated, which is worse than a
        // few frames less.
        let floor = if cfg!(target_os = "android") { 0.7 } else { 0.4 };
        let quality = if self.frame_time > 1.0 / 40.0 {
            (self.quality * 0.85).max(floor)
        } else if self.frame_time > 0.0 && self.frame_time < 1.0 / 55.0 {
            (self.quality * 1.05).min(1.0)
        } else {
            self.quality
        };
        if quality != self.quality {
            self.quality = quality;
            self.adjusted = Some(now);
        }
    }
}

thread_local! {
    static SCENE: RefCell<SceneState> = RefCell::default();
}

/// Draws the visualizer scene into its texture right before Slint paints each frame, in Slint's
/// own OpenGL context, and puts the texture on screen as an image.
fn install_scenes(ui: &AppWindow) {
    let weak = ui.as_weak();
    let result = ui.window().set_rendering_notifier(move |state, api| match state {
        slint::RenderingState::RenderingSetup => {
            if let slint::GraphicsAPI::NativeOpenGL { get_proc_address } = api {
                let gl = unsafe { glow::Context::from_loader_function_cstr(|name| get_proc_address(name)) };
                let renderer = unsafe { scenes::Renderer::new(gl) };
                if let Err(error) = &renderer {
                    engine::debug!("scenes unavailable: {error}");
                }
                SCENE.with(|s| s.borrow_mut().renderer = renderer.ok());
            }
        }
        slint::RenderingState::BeforeRendering => {
            let Some(ui) = weak.upgrade() else { return };
            SCENE.with(|s| {
                let s = &mut *s.borrow_mut();
                if s.frame.is_none() || s.renderer.is_none() {
                    s.last_frame = None;
                    return;
                }
                s.adapt();
                let quality = s.quality;
                let (Some(frame), Some(renderer)) = (&s.frame, s.renderer.as_mut()) else { return };
                // Sharp: up to 1920 px wide (beyond that the eye can't tell, the GPU can);
                // soft: about a third, which the stretch blurs.
                let size = ui.window().size();
                // A phone has a laptop's pixel count but far less GPU: about a megapixel there.
                let pixels = size.width.max(1) as f32 * size.height.max(1) as f32;
                let budget = if cfg!(target_os = "android") { (1_000_000.0 / pixels).sqrt() } else { 1.0 };
                let scale = if frame.soft { 0.35 } else { (1920.0 / size.width.max(1) as f32).min(1.0).min(budget) } * quality;
                let (width, height) = ((size.width as f32 * scale) as u32, (size.height as f32 * scale) as u32);
                let Some(output) = (unsafe { renderer.render(frame, width, height) }) else { return };
                let image = |texture| unsafe {
                    slint::BorrowedOpenGLTextureBuilder::new_gl_2d_rgba_texture(texture, output.size.into())
                        .origin(slint::BorrowedOpenGLTextureOrigin::BottomLeft)
                        .build()
                };
                ui.set_scene_a(image(output.texture));
                if let Some(previous) = output.previous {
                    ui.set_scene_b(image(previous));
                }
            });
        }
        slint::RenderingState::RenderingTeardown => SCENE.with(|s| *s.borrow_mut() = SceneState::default()),
        _ => {}
    });
    if result.is_err() {
        engine::debug!("this renderer has no OpenGL: no visualizer scenes");
    }
}

fn spawn_art_worker() -> Sender<(String, ArtSource)> {
    // A few workers: online pages ask for dozens of covers at once, and one download at a time
    // left shelves grey for seconds.
    let (tx, rx) = std::sync::mpsc::channel::<(String, ArtSource)>();
    let rx = std::sync::Arc::new(std::sync::Mutex::new(rx));
    for n in 0..4 {
        let rx = rx.clone();
        std::thread::Builder::new()
            .name(format!("zuno-art-{n}"))
            .spawn(move || loop {
                let Ok((key, source)) = rx.lock().map_err(|_| ()).and_then(|r| r.recv().map_err(|_| ())) else { return };
                let pixels = art::load(&key, &source);
                if slint::invoke_from_event_loop(move || {
                    with_app(|app| app.art_arrived(key, pixels.map(Image::from_rgba8)));
                })
                .is_err()
                {
                    return;
                }
            })
            .expect("art thread");
    }
    tx
}

/// How much of `query`'s words `candidate` has (0..1): every query word found (whole, or as the
/// start of a longer word) counts, and covering more of the candidate scores a little higher.
fn similarity(query: &str, candidate: &str) -> f32 {
    let q: Vec<&str> = query.split(' ').filter(|w| !w.is_empty()).collect();
    let c: Vec<&str> = candidate.split(' ').filter(|w| !w.is_empty()).collect();
    if q.is_empty() || c.is_empty() {
        return 0.0;
    }
    // The same word, or one the start of the other ("seconds" / "second").
    let alike = |a: &str, b: &str| a == b || (a.len() >= 4 && b.starts_with(a)) || (b.len() >= 4 && a.starts_with(b));
    let found = q.iter().filter(|w| c.iter().any(|t| alike(w, t))).count();
    let covered = c.iter().filter(|t| q.iter().any(|w| alike(w, t))).count();
    let share = found as f32 / q.len() as f32;
    share * (0.8 + 0.2 * covered as f32 / c.len() as f32)
}

/// How well a heard name matches a real one: by its words, or by its sound with the spaces out
/// ("100 drums" ≈ "100drum", "don bidon" ≈ "dont be dumb").
fn name_score(heard: &str, real: &str) -> f32 {
    let compact = |s: &str| phonetic(&s.replace(' ', ""));
    similarity(heard, real).max(sound_alike(&compact(heard), &compact(real)))
}

/// An album named by a part of its name ("gta vi" in "last thing you need from gtavi the album").
fn part_of(heard: &str, real: &str) -> f32 {
    let (h, r) = (heard.replace(' ', ""), real.replace(' ', ""));
    if h.len() >= 4 && r.contains(&h) { 0.9 } else { 0.0 }
}

/// A title without its guests ("blur feat foster the people" → "blur"): a guest's name is not
/// the song's.
fn bare_title(title: &str) -> String {
    [" feat ", " ft ", " featuring ", " with "].iter().fold(title.to_string(), |t, cut| t.split(cut).next().unwrap_or(&t).trim().to_string())
}

/// What is said for what is written: "cien" → "100", "gta" → "grand theft auto".
fn spoken(query: &str) -> String {
    query
        .split(' ')
        .map(|w| match w {
            "cien" => "100",
            "mil" => "1000",
            "6" => "vi",
            other => other,
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// "212 MB".
fn format_size(bytes: u64) -> String {
    if bytes >= 1 << 30 {
        format!("{:.1} GB", bytes as f64 / (1u64 << 30) as f64).replace('.', ",")
    } else {
        format!("{} MB", bytes >> 20)
    }
}

pub fn main_desktop() -> Result<(), slint::PlatformError> {
    // Context menus drawn by Slint instead of Windows' native ones: a native menu runs its own
    // modal loop, which froze Koda's window (progress, spinning cover) while it was open and ate
    // the mouse release. Must be set before the backend starts (read by the vendored winit
    // backend, `muda::is_disabled`); only context menus are affected, not the tray menu.
    #[cfg(windows)]
    std::env::set_var("SLINT_NO_MUDA", "1");
    // Files from Explorer ("Koda.exe file.mp3", or "--enqueue" for "Añadir a la cola de Koda").
    let args: Vec<String> = std::env::args().skip(1).collect();
    let enqueue = args.iter().any(|a| a == "--enqueue");
    let mut updated_to: Option<String> = None;
    let mut file_args = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == "--updated" {
            updated_to = Some(iter.next().cloned().unwrap_or_default());
        } else if let Some(ver) = arg.strip_prefix("--updated=") {
            updated_to = Some(ver.to_string());
        } else if !arg.starts_with("--") {
            file_args.push(arg);
        }
    }
    // An invitation from the browser. It comes from outside: nothing else on that line counts.
    let link = args.iter().find(|a| a.get(..5).is_some_and(|s| s.eq_ignore_ascii_case("koda:")));
    if link.is_some() {
        updated_to = None;
        file_args.clear();
    }
    let launch_files: Vec<PathBuf> = file_args.into_iter().map(PathBuf::from).filter(|p| p.exists()).collect();
    let message = if let Some(link) = link {
        format!("link\n{link}")
    } else if launch_files.is_empty() {
        "show".to_string()
    } else {
        let kind = if enqueue { "enqueue" } else { "open" };
        std::iter::once(kind.to_string()).chain(launch_files.iter().map(|p| p.display().to_string())).collect::<Vec<_>>().join("\n")
    };
    // Koda is already running: it gets the files (or comes to the front) and this launch ends.
    // When relaunched after an update, give the exiting process a few seconds to release its mutex.
    let wait = if updated_to.is_some() { Duration::from_secs(4) } else { Duration::ZERO };
    if !platform::wait_first_instance(&message, wait) {
        return Ok(());
    }
    if let Some(link) = link.cloned() {
        jam_ui::wait_with(link);
    }
    update::cleanup_old_files();
    platform::register_file_types();
    platform::precise_timers();
    // Before any window: Windows names Koda by this (media flyout, taskbar).
    platform::register_identity(include_bytes!("../ui/icons/koda-256.png"));
    // ...and finds that name through a Start menu shortcut with the same ID.
    platform::ensure_start_menu_shortcut();
    // Menus dark like the rest of the app.
    platform::dark_menus();
    run_app(launch_files, enqueue, updated_to)
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: slint::android::AndroidApp) {
    // The test app («Koda (prueba)») tells what it does in logcat; nobody can set these there.
    #[cfg(debug_assertions)]
    {
        std::env::set_var("ZUNO_DEBUG", "1");
        std::env::set_var("ZUNO_UI_DEBUG", "1");
    }
    android::init_runtime(&app);
    if slint::android::init(app).is_err() {
        return;
    }
    update::cleanup_old_files();
    let _ = run_app(Vec::new(), false, None);
}

pub fn run_app(launch_files: Vec<PathBuf>, _enqueue: bool, updated_to: Option<String>) -> Result<(), slint::PlatformError> {
    let ui = AppWindow::new()?;
    #[cfg(feature = "desktop")]
    let island = Island::new()?;
    #[cfg(feature = "desktop")]
    let mini = MiniPlayer::new()?;
    #[cfg(feature = "desktop")]
    let tray = Tray::new()?;
    backup::apply(&paths::config());
    let mut settings = Settings::load();
    // Same values the engine will use (old saved values are migrated by clamped()).
    settings.effects = settings.effects.clone().clamped();

    let weak = ui.as_weak();
    let engine = engine::spawn(move |event| {
        let _ = weak.upgrade_in_event_loop(move |_| with_app(|app| app.on_event(event)));
    });
    // ZUNO_MUTE (testing aid): play silently.
    let volume = if std::env::var_os("ZUNO_MUTE").is_some() { 0.0 } else { settings.volume / 100.0 };
    engine.send(Command::Volume(volume));
    engine.send(Command::Rate(settings.rate));
    engine.send(Command::Effects(settings.effects.clone()));
    engine.send(Command::BitPerfect(settings.bit_perfect));
    if !settings.output_device.is_empty() {
        engine.send(Command::Device(Some(settings.output_device.clone())));
    }
    engine.send(Command::Crossfade(Duration::from_secs_f32(settings.crossfade)));

    let detected_devices = audio_out::enumerate_output_devices();
    let output_device_ids: Vec<String> = detected_devices.iter().map(|(id, _)| id.clone()).collect();
    ui.set_output_devices(strings(
        std::iter::once("Predeterminado del sistema".to_string())
            .chain(detected_devices.into_iter().map(|(_, name)| name)),
    ));
    ui.set_autoeq_profiles(strings(
        dsp::autoeq::display_order().into_iter().map(|i| dsp::autoeq::AUTOEQ_PROFILES[i].name.to_string()),
    ));

    let (presets, band_labels) = match vlc::get() {
        Ok(vlc) => (vlc.equalizer_presets(), vlc.band_frequencies().into_iter().map(band_label).collect()),
        Err(error) => {
            ui.set_error_text(error.into());
            (Vec::new(), ["60", "170", "310", "600", "1k", "3k", "6k", "12k", "14k", "16k"].map(String::from).to_vec())
        }
    };
    ui.set_eq_presets(strings(std::iter::once("Personalizado".to_string()).chain(presets.iter().map(|p| p.name.clone()))));
    ui.set_app_version(update::VERSION.into());
    ui.set_desktop(cfg!(feature = "desktop"));
    ui.set_touch(cfg!(target_os = "android"));
    ui.global::<Device>().set_touch(cfg!(target_os = "android"));
    #[cfg(target_os = "android")]
    {
        let (t, b, l, r) = android::current_insets();
        ui.set_inset_top(t);
        ui.set_inset_bottom(b);
        ui.set_inset_left(l);
        ui.set_inset_right(r);
    }
    ui.set_voice_available(cfg!(feature = "voice"));
    ui.set_visualizer_available(cfg!(any(feature = "visualizer", target_os = "android")));
    ui.set_volume(settings.volume);
    ui.set_sort_options(strings(SORT_OPTIONS.map(String::from)));
    #[cfg(feature = "desktop")]
    ui.set_island_positions(strings(island::POSITIONS.map(String::from)));
    ui.set_save_formats(strings(SAVE_FORMATS.map(String::from)));
    ui.set_limit_options(strings(LIMITS.map(|l| l.0.to_string())));
    youtube::set_cache_limit(limit_bytes(settings.cache_limit));

    let entries = Rc::new(VecModel::<Entry>::default());
    let cards = Rc::new(VecModel::<Card>::default());
    let shelf = Rc::new(VecModel::<Card>::default());
    ui.set_shelf(ModelRc::from(shelf.clone()));
    let stats_songs = Rc::new(VecModel::<StatRow>::default());
    let stats_artists = Rc::new(VecModel::<StatRow>::default());
    ui.set_stats_songs(ModelRc::from(stats_songs.clone()));
    ui.set_stats_artists(ModelRc::from(stats_artists.clone()));
    ui.set_stats_periods(strings(stats::PERIODS.iter().map(|p| p.0.to_string())));
    ui.set_visualizer_names(strings(visual::names()));
    let queue_entries = Rc::new(VecModel::<Entry>::default());
    let connect_hosts = Rc::new(VecModel::<ConnectHost>::default());
    ui.set_connect_hosts(ModelRc::from(connect_hosts.clone()));
    ui.set_entries(ModelRc::from(entries.clone()));
    ui.set_cards(ModelRc::from(cards.clone()));
    ui.set_queue_entries(ModelRc::from(queue_entries.clone()));
    let spectrum_model = Rc::new(VecModel::from(vec![0.0f32; 2 * spectrum::BANDS]));
    install_scenes(&ui);
    ui.set_spectrum(ModelRc::from(spectrum_model.clone()));
    #[cfg(feature = "desktop")]
    island.set_levels(ModelRc::from(spectrum_model.clone()));
    #[cfg(not(target_os = "android"))]
    let start_dir = settings.last_dir.clone().filter(|d| d.is_dir()).or_else(dirs::audio_dir);
    #[cfg(target_os = "android")]
    let start_dir = settings.last_dir.clone().filter(|d| d.is_dir()).or_else(|| android::music_dirs().into_iter().next());

    APP.with(|app| {
        *app.borrow_mut() = Some(App {
            ui: ui.as_weak(),
            #[cfg(feature = "desktop")]
            island: island.clone_strong(),
            #[cfg(feature = "desktop")]
            tray: tray.clone_strong(),
            engine,
            draft: settings.effects.clone(),
            draft_rate: settings.rate,
            settings,
            save_timer: Timer::default(),
            notice_timer: Timer::default(),
            #[cfg(feature = "desktop")]
            island_timer: Timer::default(),
            #[cfg(feature = "desktop")]
            island_heal: {
                let timer = Timer::default();
                timer.start(TimerMode::Repeated, Duration::from_secs(1), || {
                    with_app(|app| {
                        if !app.playing && app.island.window().is_visible() {
                            app.island.window().request_redraw();
                        }
                    })
                });
                timer
            },
            storage: StorageUsage::default(),
            storage_busy: false,
            #[cfg(feature = "desktop")]
            brand_accent: std::cell::Cell::new(None),
            accent_now: std::cell::Cell::new(None),
            accent_to: std::cell::Cell::new(None),
            accent_timer: Timer::default(),
            #[cfg(feature = "desktop")]
            mini: mini.clone_strong(),
            #[cfg(feature = "desktop")]
            mini_open: false,
            big_picture: false,
            large_art_for: None,
            analyser: None,
            #[cfg(feature = "desktop")]
            system_media: None,
            favorite_keys: HashSet::new(),
            #[cfg(any(feature = "desktop", target_os = "android"))]
            system_media_position: 0.0,
            #[cfg(feature = "desktop")]
            last_media_action: None,
            analyser_starting: false,
            spectrum_timer: Timer::default(),
            spectrum_levels: [0.0; spectrum::BANDS],
            beat: spectrum::Beat::default(),
            spectrum_model: spectrum_model.clone(),
            presets,
            band_labels,
            songs: index::load_cache(),
            scanning: false,
            playlists: playlists::load(),
            downloads: youtube::load_downloads(),
            fingerprints: HashMap::new(),
            yt_ids: HashMap::new(),
            dir: start_dir,
            dir_items: Vec::new(),
            folder_meta: HashMap::new(),
            yt_results: Vec::new(),
            yt_videos: Vec::new(),
            yt_on_videos: false,
            yt_busy: false,
            failures_in_row: 0,
            lyrics_open: false,
            lyrics_for: None,
            lyrics: None,
            lyrics_line: None,
            scroll_memory: HashMap::new(),
            #[cfg(feature = "voice")]
            assistant: None,
            #[cfg(feature = "voice")]
            voice_hotkey: None,
            voice_ducked: false,
            voice_unmute_to: None,
            voice_seq: 0,
            voice_last: None,
            duck_level: 1.0,
            duck_fade: None,
            duck_timer: Timer::default(),
            sleep: None,
            sleep_timer: Timer::default(),
            skip_parts: HashMap::new(),
            skip_allowed: None,
            stretch: None,
            palette: Vec::new(),
            recognizer: Default::default(),
            pending_open: Vec::new(),
            pending_enqueue: false,
            open_timer: Timer::default(),
            director: visual::Director::default(),
            scene_data: Vec::new(),
            scene_palette: scenes::colours((0x2d, 0xd4, 0xbf)),
            scene_palette_for: None,
            scene_cover: Vec::new(),
            scene_clock: std::time::Instant::now(),
            scene_last: std::time::Instant::now(),
            scene_travel: 0.0,
            listening: None,
            song_stats: HashMap::new(),
            smart_lists: Vec::new(),
            smart_stale: true,
            utc_offset: platform::utc_offset(),
            mail_pressed: None,
            stats_period: 0,
            recap_periods: Vec::new(),
            recap: None,
            stats_tracks: Vec::new(),
            stats_artist_names: Vec::new(),
            stats_songs,
            stats_artists,
            stats_art: Vec::new(),
            yt_artists: Vec::new(),
            yt_playlists: Vec::new(),
            artist_pages: HashMap::new(),
            online_twins: HashMap::new(),
            local_twins: HashMap::new(),
            online_lists: HashMap::new(),
            artist_genres: HashMap::new(),
            genre_shelves: HashMap::new(),
            online_pending: HashSet::new(),
            online_failed: HashSet::new(),
            shelves: Vec::new(),
            shelf_tab: 0,
            shelf,
            shelf_art: Vec::new(),
            shelf_views: Vec::new(),
            shelf_cards: Vec::new(),
            header_key: None,
            followed: follow::load(),
            home_stamp: None,
            home_recent: Vec::new(),
            home_online: Vec::new(),
            explore: None,
            explore_loading: false,
            mood_pages: HashMap::new(),
            home_favorites: Vec::new(),
            home_top_artists: Vec::new(),
            artist_channels: follow::load_channels(),
            home_models: Vec::new(),
            home_rows: Rc::new(VecModel::default()),
            home_marks: Vec::new(),
            home_timer: Timer::default(),
            recap_timer: Timer::default(),
            rising: None,
            recap_left: None,
            home_targets: Vec::new(),
            home_cards: Vec::new(),
            home_more: Vec::new(),
            home_art: Vec::new(),
            view: View::Home,
            history: Vec::new(),
            search: String::new(),
            tracks: Vec::new(),
            rows: Vec::new(),
            card_views: Vec::new(),
            row_art: Vec::new(),
            card_art: Vec::new(),
            entries,
            cards,
            art: HashMap::new(),
            art_lru: std::collections::VecDeque::new(),
            art_requested: HashSet::new(),
            art_tx: spawn_art_worker(),
            queue: Vec::new(),
            order: Vec::new(),
            index: None,
            ids: HashMap::new(),
            next_id: 0,
            queue_entries,
            playing: false,
            position: 0.0,
            duration: 0.0,
            update_info: None,
            update_staged: None,
            update_busy: false,
            ytm_busy: false,
            ytm_connected: false,
            ytm_problem: None,
            ytm_cache: Vec::new(),
            update_manual: false,
            connect_store: connect::ConnectStore::load(),
            connect_server: None,
            connect_remote_active: false,
            lists: Default::default(),
            commons: Default::default(),
            jam: None,
            jam_timer: Timer::default(),
            jam_serial: 0,
            jam_pending: None,
            jam_found: HashMap::new(),
            jam_seeking: false,
            radios: Vec::new(),
            shelf_radios: Vec::new(),
            outside: Default::default(),
            radio_shown: String::new(),
            radio_asked: None,
            radio_closing: None,
            mail: mail::Mailbox::load(),
            pals: Default::default(),
            copies: Default::default(),
            mail_asking: Vec::new(),
            photo: None,
            face: String::new(),
            risen: Vec::new(),
            reactions: Rc::new(VecModel::default()),
            talks: Rc::new(VecModel::default()),
            talk_ends: Vec::new(),
            reaction_id: 0,
            reaction_timer: Timer::default(),
            started: Instant::now(),
            connect_busy: false,
            connect_poll_busy: false,
            connect_poll_failures: 0,
            in_front: true,
            host_used_at: Instant::now(),
            #[cfg(target_os = "android")]
            host_awake: false,
            #[cfg(target_os = "android")]
            host_timer: Timer::default(),
            connect_poll_timer: Timer::default(),
            #[cfg(feature = "desktop")]
            usb_bridge: None,
            remote_clock: None,
            remote_rtt: 0.0,
            remote_tick_timer: Timer::default(),
            connect_hosts,
            connect_cover_url: None,
            connect_cover_key: None,
            queue_cover_busy: false,
            connect_cover_jpeg: None,
            connect_cover_image: None,
            served_cover: None,
            remote_effects_edited_at: None,
            remote_volume: 100.0,
            remote_volume_edited_at: None,
            remote_state_synced: false,
            remote_eq_custom: None,
            last_remote_state: None,
            remote_media_sig: String::new(),
            remote_queue_art_keys: Vec::new(),
            import_busy: false,
            link_busy: None,
            spotify_job: None,
            spotify_run: 0,
            spotify_failures: 0,
            spotify_pace: None,
            output_device_ids,
        })
    });

    // ---- main window ----
    ui.global::<Karaoke>().on_sung(|line, time| {
        TIMED_LYRICS.with(|timed| timed.borrow().as_ref().and_then(|l| l.sung(line.max(0) as usize, time as f64))).unwrap_or(-1.0)
    });
    ui.global::<Initial>().on_of(|name| name.trim().chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default().into());
    ui.on_navigate(|page| with_app(|app| {
        trace!("nav {page}");
        let view = match page.as_str() {
            "home" => View::Home,
            "albums" => View::Albums,
            "playlists" => View::Playlists,
            "artists" => View::Artists,
            "genres" => View::Genres,
            "youtube" => View::YouTube,
            "settings" => View::Settings,
            "stats" => View::Stats,
            "folders" => {
                let dir = app.dir.clone();
                app.open_dir(dir);
                return;
            }
            _ => View::Songs,
        };
        app.go(view);
    }));
    ui.on_back(|| with_app(App::back));
    ui.on_action(|| with_app(App::action));
    ui.on_search(|text| with_app(|app| app.search(text.to_string())));
    ui.on_search_side_changed(|side| with_app(|app| app.search_side(side == 1)));
    ui.on_activate(|row| with_app(|app| app.activate_row(row as usize)));
    ui.on_activate_card(|i| with_app(|app| {
        if let Some(view) = app.card_views.get(i as usize).cloned() {
            app.go(view);
        }
    }));
    ui.on_play_all(|shuffled| with_app(|app| app.play_all(shuffled)));
    ui.on_opus_toggled(|on| with_app(|app| app.setting_bool("opus", on)));
    ui.on_toggle_play(|| with_app(App::toggle_play));
    ui.on_next(|| with_app(App::next));
    ui.on_previous(|| with_app(App::previous));
    ui.on_seek(|seconds| with_app(|app| {
        if app.connect_remote_active {
            app.send_remote_cmd(connect::RemoteCmd::Seek(seconds as f64));
        } else if !app.jam_seeks(seconds as f64) {
            app.engine.send(Command::Seek(seconds as f64));
        }
    }));
    ui.on_volume_changed(|volume| with_app(|app| {
        app.set_volume(volume);
    }));
    ui.global::<Sound>().on_changed(|volume| with_app(|app| app.set_volume(volume)));
    let hear = ui.global::<Hear>();
    with_app(|app| {
        if let Some(ui) = app.ui() {
            ui.set_home_shelves(ModelRc::from(app.home_rows.clone()));
        }
    });
    hear.on_listen(|mic| with_app(|app| app.recognize(mic)));
    hear.on_open(|| with_app(|app| app.recognize(app.settings.recognize_mic)));
    hear.on_close(|| with_app(App::recognize_close));
    hear.on_action(|action| with_app(|app| app.recognize_action(&action)));
    ui.on_effect_toggled(|group, on| with_app(|app| app.effect_toggled(&group, on)));
    ui.on_effect_changed(|group, index, value| with_app(|app| app.effect_changed(&group, index as usize, value)));
    ui.on_eq_preset(|index| with_app(|app| app.apply_preset(index.max(0) as usize)));
    ui.on_room_preset(|index| with_app(|app| app.apply_room_preset(index.max(0) as usize)));
    ui.on_autoeq_selected(|index| with_app(|app| app.apply_autoeq(dsp::autoeq::display_order().get(index.max(0) as usize).copied().unwrap_or(0))));
    ui.on_pitch_step(|step| with_app(|app| app.step_pitch(step)));
    ui.on_effects_profile(|index| with_app(|app| app.load_effect_profile(index.max(0) as usize)));
    ui.on_effects_save_profile(|name| with_app(|app| app.save_effect_profile(&name)));
    ui.on_effects_delete_profile(|index| with_app(|app| app.delete_effect_profile(index.max(0) as usize)));
    ui.on_effects_reset(|| with_app(App::reset_effects));
    ui.on_sort_changed(|key, descending| with_app(|app| app.sort_changed(key, descending)));
    ui.on_toggle_shuffle(|| with_app(App::toggle_shuffle));
    ui.on_cycle_repeat(|| with_app(App::cycle_repeat));
    ui.on_queue_activate(|row| with_app(|app| {
        if app.connect_remote_active {
            app.send_remote_cmd(connect::RemoteCmd::QueueActivate(row.max(0) as usize));
            return;
        }
        if app.jam_plays(row.max(0) as usize) {
            return;
        }
        if let Some(&index) = app.order.get(row as usize) {
            app.play_index(index);
        }
    }));
    ui.on_queue_action(|row, action| with_app(|app| app.queue_action(row.max(0) as usize, &action)));
    ui.on_queue_clear(|| with_app(App::queue_clear));
    ui.on_jam_start(|| with_app(App::jam_start));
    let live = ui.global::<Live>();
    live.on_react(|kind| with_app(|app| app.jam_react(kind)));
    live.on_talk(|text| with_app(|app| app.jam_talk(&text)));
    live.on_choose_photo(|| with_app(App::choose_photo));
    live.on_remove_photo(|| with_app(App::remove_photo));
    live.on_shown_changed(|on| with_app(|app| app.show_reactions(on)));
    with_app(|app| {
        live.set_reactions(app.reactions.clone().into());
        live.set_talks(app.talks.clone().into());
        live.set_shown(!app.settings.hide_reactions);
        app.load_photo();
    });
    ui.on_jam_join(|text| with_app(|app| app.jam_join(&text)));
    ui.on_jam_leave(|| with_app(App::jam_leave));
    ui.on_jam_end(|| with_app(App::jam_end));
    ui.global::<Live>().on_person(|who, action| with_app(|app| app.jam_person(&who, &action)));
    ui.on_jam_invite(|| with_app(App::jam_invite));
    ui.on_jam_share(|| with_app(App::jam_share));
    ui.on_jam_show_qr(|| with_app(|app| app.jam_qr()));
    ui.on_jam_answer(|yes| with_app(|app| app.jam_answer(yes)));
    // Koda was opened by an invitation.
    #[cfg(target_os = "android")]
    Timer::single_shot(Duration::from_millis(800), android::open_waiting_link);
    // Tests: two copies of Koda in the same room without going through the clipboard.
    if cfg!(debug_assertions) {
        if let Ok(code) = std::env::var("KODA_JAM") {
            Timer::single_shot(Duration::from_secs(3), move || with_app(|app| app.jam_join(&code)));
        }
    }
    Timer::single_shot(Duration::from_millis(700), || with_app(App::jam_opened_with));
    ui.on_jam_scan(|| {
        #[cfg(target_os = "android")]
        with_app(|app| {
            if let Err(error) = android::scan_qr() {
                app.notify(error);
            }
        });
    });
    ui.on_mail_action(|id, action| with_app(|app| app.mail_action(&id, &action)));
    ui.on_mail_seen(|| with_app(App::mail_seen));
    ui.on_mail_shown(|| with_app(App::push_mail));
    ui.on_mail_clear(|| with_app(App::mail_clear));
    let pals = ui.global::<Pals>();
    pals.on_act(|id, action| with_app(|app| app.pals_action(&id, &action)));
    pals.on_pick(|id| with_app(|app| app.give_pick(&id)));
    pals.on_send(|note| with_app(|app| app.give_send(&note)));
    pals.on_cancel(|| with_app(App::give_close));
    pals.on_outside(|how| with_app(|app| app.share_out(&how)));
    pals.on_reply(|kind, text| with_app(|app| app.reply_send(kind, &text)));
    pals.on_copy(|password| with_app(|app| app.pals_copy(&password)));
    pals.on_restore(|text, password| with_app(|app| app.pals_restore(&text, &password)));
    ui.on_jam_ask_friend(|| with_app(App::give_room));
    let safe = ui.global::<Safe>();
    safe.on_start(|| with_app(App::copy_start));
    safe.on_show(|on| with_app(|app| app.copy_show(on)));
    safe.on_safe(|| with_app(App::copy_safe));
    safe.on_send(|take| with_app(|app| app.copy_send(true, take)));
    safe.on_stop(|| with_app(App::copy_stop));
    safe.on_find(|text| with_app(|app| app.copy_find(&text)));
    safe.on_forget_found(|| with_app(App::copy_forget_found));
    safe.on_restore(|i| with_app(|app| app.copy_restore(i as usize)));
    Timer::single_shot(Duration::from_millis(1800), || with_app(App::copy_load));
    with_app(App::radios_load);
    with_app(App::start_load);
    ui.global::<SettingsFind>().on_search(|text| with_app(|app| app.settings_search(&text)));
    Timer::single_shot(Duration::from_millis(1600), || with_app(App::lists_load));
    Timer::single_shot(Duration::from_millis(1900), || with_app(App::commons_load));
    ui.global::<Commons>().on_act(|id, action| with_app(|app| app.commons_action(&id, &action)));
    ui.global::<Lists>().on_act(|id, action| with_app(|app| app.lists_action(&id, &action)));
    Timer::single_shot(Duration::from_millis(1500), || with_app(App::pals_load));
    ui.on_jam_rename(|name| with_app(|app| app.jam_rename(&name)));
    ui.on_jam_decides(|mode| with_app(|app| app.jam_rules(mode)));
    ui.on_export_playlist(|| with_app(App::export_current_playlist_m3u8));
    ui.on_import_playlist_file(|| with_app(App::import_playlist_from_file));
    ui.on_import_stop(|| with_app(App::stop_spotify_import));
    ui.on_import_playlist_url(|url| with_app(|app| app.import_playlist_from_url(url.to_string())));
    ui.on_queue_to_playlist(|row, playlist| with_app(|app| app.queue_to_playlist(row.max(0) as usize, playlist)));
    ui.on_queue_move(|from, to| with_app(|app| app.queue_move(from.max(0) as usize, to.max(0) as usize)));
    ui.on_toggle_queue_compact(|| with_app(|app| {
        app.settings.queue_compact = !app.settings.queue_compact;
        app.persist_soon();
        app.push_settings();
    }));
    ui.on_lyrics_toggled(|open| with_app(|app| app.lyrics_toggled(open)));
    ui.on_home_mood(|index, genre| with_app(|app| app.open_mood(index.max(0) as usize, genre)));
    ui.on_big_lyrics_toggled(|on| with_app(|app| {
        app.settings.big_lyrics = on;
        app.persist_soon();
        app.push_settings();
        app.ensure_lyrics();
    }));
    ui.on_big_toggle_window(|| with_app(|app| {
        app.settings.big_windowed = !app.settings.big_windowed;
        app.persist_soon();
        app.push_settings();
        if app.big_picture {
            if let Some(ui) = app.ui() {
                ui.window().set_fullscreen(!app.settings.big_windowed);
            }
        }
    }));
    ui.on_lyrics_nudge(|step| with_app(|app| app.lyrics_nudge(step)));
    ui.on_setting_bool(|key, value| with_app(|app| app.setting_bool(&key, value)));
    #[cfg(target_os = "android")]
    ui.on_fast_scroll_zone(|top, bottom| {
        with_app(|app| {
            let Some(ui) = app.ui() else { return };
            let scale = ui.window().scale_factor();
            // Overlapping the page margin a little: fingers land on the handle's left too.
            android::set_scroll_handle_zone((top * scale) as i32, (bottom * scale) as i32, (56.0 * scale) as i32);
        })
    });
    ui.on_setting_int(|key, value| with_app(|app| app.setting_int(&key, value)));
    ui.on_setting_float(|key, value| with_app(|app| app.setting_float(&key, value)));
    ui.on_add_library_folder(|| with_app(App::add_library_folder));
    ui.on_rescan(|| with_app(|app| {
        #[cfg(target_os = "android")]
        if !android::has_audio_permission() {
            android::request_storage_permission();
            app.notify("Concede permiso de audio para cargar tu música".into());
            return;
        }
        app.rescan();
    }));
    ui.on_clear_cache(|| with_app(App::clear_cache));
    ui.on_check_updates(|| with_app(|app| app.check_updates(false)));
    ui.on_ytm_connect(|| with_app(App::ytm_connect));
    ui.on_ytm_disconnect(|| with_app(App::ytm_disconnect));
    ui.on_ytm_sync(|| with_app(|app| app.ytm_sync(true)));
    ui.on_ytm_list_toggled(|id, on| with_app(|app| app.ytm_list_toggled(id.to_string(), on)));
    ui.on_download_update(|| with_app(App::download_update));
    ui.on_install_update(|| with_app(App::install_update));
    ui.on_skip_update(|ver| with_app(|app| app.skip_update(ver.to_string())));
    ui.on_set_app_color(|color| with_app(|app| app.set_app_color((color.red(), color.green(), color.blue()))));
    ui.on_connect_rotate_pin(|| with_app(App::connect_rotate_pin));
    ui.on_connect_revoke(|| with_app(App::connect_revoke));
    ui.on_connect_discover(|| with_app(App::connect_discover));
    ui.on_connect_pair(|addr, pin| with_app(|app| app.connect_pair(addr.to_string(), pin.to_string())));
    ui.on_connect_unpair(|| with_app(App::connect_unpair));
    ui.on_connect_set_remote(|on| with_app(|app| app.connect_set_remote(on)));
    ui.on_connect_sync(|| with_app(App::connect_sync));
    // Following the Windows accent: pick up a change made in Windows settings within seconds,
    // and refresh True-Peak Limiter telemetry while Studio PEQ is open.
    let accent_watch = Timer::default();
    let mail_watch = Timer::default();
    mail_watch.start(TimerMode::Repeated, Duration::from_secs(15 * 60), || with_app(App::mail_tick));
    accent_watch.start(TimerMode::Repeated, Duration::from_millis(500), || {
        with_app(|app| {
            if let Some(ui) = app.ui() {
                // Nothing to animate for nobody (it cost as much CPU as an open window).
                #[cfg(feature = "desktop")]
                {
                    use slint::winit_030::WinitWindowAccessor;
                    ui.set_awake(ui.window().is_visible() && !ui.window().is_minimized());
                    ui.set_focused(ui.window().with_winit_window(|w| w.has_focus()).unwrap_or(true));
                }
                if ui.get_effects_open() && ui.get_studio_mode() {
                    app.refresh_limiter_status();
                }
            }
            if app.settings.windows_accent {
                app.apply_accent();
            }
        })
    });
    ui.on_open_playlist(|i| with_app(|app| app.open_playlist(i as usize)));
    ui.on_new_playlist(|| with_app(|app| {
        let index = app.new_playlist(Vec::new());
        app.open_playlist(index);
    }));
    ui.on_rename_playlist(|name| with_app(|app| app.rename_playlist(name.to_string())));
    ui.on_delete_playlist(|| with_app(App::delete_playlist));
    ui.on_nav_action(|target, action| with_app(|app| app.nav_action(&target, &action)));
    ui.on_row_action(|row, action| with_app(|app| app.row_action(row as usize, &action)));
    ui.on_row_to_playlist(|row, list| with_app(|app| {
        let tracks = app.row_track(row as usize).into_iter().collect();
        app.add_to_playlist(tracks, list);
    }));
    ui.on_card_action(|card, action| with_app(|app| app.card_action(card as usize, &action)));
    ui.on_shelf_tab_changed(|tab| with_app(|app| app.shelf_tab_changed(tab.max(0) as usize)));
    ui.on_activate_shelf(|i| with_app(|app| {
        if !app.shelf_radios.is_empty() {
            app.radio_action(i as usize, "open");
        } else if let Some(view) = app.shelf_views.get(i as usize).cloned() {
            app.go(view);
        }
    }));
    ui.on_online_action(|action| with_app(|app| app.online_action(&action)));
    ui.on_cycle_visualizer(|step| with_app(|app| {
        // Through the scenes only (skipping "none"), wrapping around.
        let count = visual::choices() as i32;
        let current = visual::choice_from_setting(app.visual_kind()) as i32;
        let next = (current - 1 + step).rem_euclid(count - 1) + 1;
        app.setting_int("visualizer", next);
    }));
    ui.on_home_activate(|shelf, card| with_app(|app| app.home_activate(shelf.max(0) as usize, card.max(0) as usize)));
    ui.on_home_action(|shelf, card, action| with_app(|app| app.home_action(shelf.max(0) as usize, card.max(0) as usize, &action)));
    ui.on_home_more(|shelf| with_app(|app| app.home_more(shelf.max(0) as usize)));
    ui.on_shelf_action(|card, action| with_app(|app| app.shelf_action(card.max(0) as usize, &action)));
    ui.on_palette_search(|text| with_app(|app| app.palette_search(&text)));
    ui.on_palette_run(|i| with_app(|app| app.palette_run(i as usize)));
    ui.on_mark_stretch(|| with_app(|app| app.mark_stretch()));
    ui.on_sleep_changed(|choice| with_app(|app| app.set_sleep(choice)));
    ui.on_surprise(|| with_app(App::surprise));
    ui.on_recap_show(|i| with_app(|app| app.open_recap(i.max(0) as usize)));
    ui.on_recap_step(|by| with_app(|app| app.recap_step(by)));
    ui.on_recap_go_lap(|lap| with_app(|app| app.recap_lap(lap.max(0) as usize)));
    ui.on_recap_pick(|i| with_app(|app| app.recap_pick(i)));
    ui.on_recap_play(|i| with_app(|app| app.recap_play(i.max(0) as usize)));
    ui.on_recap_close(|| with_app(App::close_recap));
    ui.on_recap_save_list(|| with_app(App::recap_save_list));
    ui.on_recap_save_image(|| with_app(App::recap_save_image));
    ui.on_stats_period_changed(|period| with_app(|app| {
        app.stats_period = (period.max(0) as usize).min(stats::PERIODS.len() - 1);
        app.refresh_stats();
    }));
    ui.on_stats_play(|i| with_app(|app| {
        let tracks = app.stats_tracks.clone();
        app.play_list(tracks, i.max(0) as usize, false);
    }));
    ui.on_stats_artist(|i| with_app(|app| app.open_stats_artist(i.max(0) as usize)));
    ui.on_backup(|restore| with_app(|app| app.backup(restore)));
    ui.on_clear_history(|| with_app(|app| {
        stats::clear();
        app.song_stats.clear();
        app.smart_stale = true;
        app.notify("Historial de escucha borrado".into());
        app.render();
    }));
    ui.on_card_to_playlist(|card, list| with_app(|app| {
        if let Some(view) = app.card_views.get(card as usize).cloned() {
            let tracks = app.tracks_of(&view);
            app.add_to_playlist(tracks, list);
        }
    }));

    // Closing: keep playing in the tray when background playback is on, otherwise quit.
    #[cfg(feature = "desktop")]
    ui.window().on_close_requested(|| {
        let mut background = false;
        with_app(|app| {
            background = app.settings.background;
            if background {
                app.trim_memory(20);
            }
        });
        if !background {
            let _ = slint::quit_event_loop();
        }
        CloseRequestResponse::HideWindow
    });

    ui.on_system_back(|| {
        let mut handled = false;
        with_app(|app| handled = app.system_back());
        handled
    });

    // ---- island ----
    #[cfg(feature = "desktop")]
    {
        island.on_toggle_play(|| with_app(App::toggle_play));
        island.on_next(|| with_app(App::next));
        island.on_previous(|| with_app(App::previous));
        island.on_open_app(|| with_app(|app| app.show_main()));
        // Grow the clickable shape at once when opening; shrink it once the closing animation is done.
        island.on_open_changed(|open| with_app(|app| {
            // Cheap when the style is intact; restores it if the toolkit rewrote it.
            platform::make_tool_window(app.island.window());
            app.update_spectrum();
            if open {
                app.island_timer.stop();
                island::shape(&app.island, true);
            } else {
                app.island_timer.start(TimerMode::SingleShot, Duration::from_millis(320), || {
                    with_app(|app| {
                        if !app.island.get_open() {
                            island::shape(&app.island, false);
                        }
                    })
                });
            }
        }));
        island.on_drag_by(|dx, dy| with_app(|app| {
            trace!("island drag by {dx:.0},{dy:.0}");
            island::drag_by(&app.island, dx, dy)
        }));
        island.on_drag_ended(|| with_app(|app| {
            trace!("island drag ended");
            app.settings.island_custom = Some(island::end_drag(&app.island));
            app.persist_soon();
        }));
    }

    // ---- Big Picture and mini player ----
    ui.on_toggle_big_picture(|| with_app(|app| {
        let on = !app.big_picture;
        app.set_big_picture(on);
    }));
    #[cfg(feature = "desktop")]
    ui.on_mini_player(|| with_app(App::open_mini));
    ui.on_toggle_now_favorite(|| with_app(|app| {
        if app.connect_remote_active {
            if let Some(cur_row) = app
                .last_remote_state
                .as_ref()
                .and_then(|st| st.queue.iter().position(|e| e.playing))
            {
                if let Some(track) = app.remote_queue_track(cur_row) {
                    app.toggle_favorite(&track);
                }
            }
            return;
        }
        if let Some(track) = app.index.and_then(|i| app.queue.get(i)).cloned() {
            app.toggle_favorite(&track);
        }
    }));
    ui.on_play_up_next(|i| with_app(|app| app.play_up_next(i.max(0) as usize)));
    #[cfg(feature = "desktop")]
    {
        mini.on_toggle_play(|| with_app(App::toggle_play));
        mini.on_next(|| with_app(App::next));
        mini.on_volume_changed(|volume| with_app(|app| app.set_volume(volume)));
        mini.on_previous(|| with_app(App::previous));
        mini.on_restore(|| with_app(App::close_mini));
        mini.on_drag_by(|dx, dy| with_app(|app| mini::drag_by(&app.mini, dx, dy)));
        // Resized: remember the size and keep the grown window on screen.
        mini.on_resized(|| with_app(|app| {
            app.settings.mini_side = app.mini.get_side();
            app.settings.mini_position = Some(mini::position(&app.mini));
            mini::place(&app.mini, app.settings.mini_position);
            app.persist_soon();
        }));
        mini.on_drag_ended(|| with_app(|app| {
            app.settings.mini_position = Some(mini::position(&app.mini));
            app.persist_soon();
        }));

        // ---- tray ----
        tray.on_show_app(|| with_app(|app| app.show_main()));
        tray.on_toggle_play(|| with_app(App::toggle_play));
        tray.on_next(|| with_app(App::next));
        tray.on_previous(|| with_app(App::previous));
        tray.on_toggle_island(|| with_app(|app| {
            let on = !app.settings.island;
            app.setting_bool("island", on);
        }));
        tray.on_quit(|| {
            let _ = slint::quit_event_loop();
        });
    }

    // Headphones plugged in: Windows moves the sound there without telling.
    let output_watch = Timer::default();
    output_watch.start(TimerMode::Repeated, Duration::from_secs(4), || with_app(|app| app.check_output()));

    // With ZUNO_UI_DEBUG: report every time the UI thread stops answering for more than 50 ms,
    // whatever the cause (our code, layout, rendering).
    let stall_watch = Timer::default();
    let frame_report = Timer::default();
    #[cfg(feature = "desktop")]
    if ui_debug() {
        let loop_max = Rc::new(std::cell::Cell::new(Duration::ZERO));
        let last = std::cell::Cell::new(std::time::Instant::now());
        let max = loop_max.clone();
        // Frames per window every 2 s: how many, the longest gap between two, and render time.
        let main_frames = frame_probe(ui.window());
        let island_frames = frame_probe(island.window());
        let (main_probe, island_probe) = (main_frames.clone(), island_frames.clone());
        stall_watch.start(TimerMode::Repeated, Duration::from_millis(10), move || {
            let now = std::time::Instant::now();
            let gap = now - last.replace(now);
            max.set(max.get().max(gap));
            if gap.as_millis() > 50 {
                // Where the stall began relative to each window's last finished frame: a stall
                // starting right after a frame is the buffer swap waiting on the display.
                let start = now - gap;
                let after = |probe: &FrameProbe| match probe.0.borrow().last_frame {
                    Some(t) if t <= now => format!("{:+} ms", t.saturating_duration_since(start).as_millis() as i64 - start.saturating_duration_since(t).as_millis() as i64),
                    _ => "-".into(),
                };
                trace!("ui-stall {} ms (last frame end vs stall start: main {}, island {})", gap.as_millis(), after(&main_probe), after(&island_probe));
            }
        });
        frame_report.start(TimerMode::Repeated, Duration::from_secs(2), move || {
            trace!(
                "frames main {} | island {} | loop max gap {} ms",
                main_frames.take_report(),
                island_frames.take_report(),
                loop_max.replace(Duration::ZERO).as_millis()
            );
        });
    }
    #[cfg(not(feature = "desktop"))]
    let _ = (&stall_watch, &frame_report);

    // Testing aid: ZUNO_WINDOW_SIZE=400x820 opens the window at that logical size.
    if let Some((w, h)) = std::env::var("ZUNO_WINDOW_SIZE").ok().and_then(|v| {
        let (w, h) = v.split_once('x')?;
        Some((w.trim().parse::<f32>().ok()?, h.trim().parse::<f32>().ok()?))
    }) {
        ui.window().set_size(slint::LogicalSize::new(w, h));
    }
    ui.show()?;
    youtube::update_ytdlp_weekly();
    // The native window only exists once the event loop runs: register with the system media
    // controls a moment later.
    #[cfg(feature = "desktop")]
    {
        Timer::single_shot(Duration::from_millis(300), || with_app(|app| app.register_system_media(10)));
        let window = ui.as_weak();
        Timer::single_shot(Duration::from_millis(50), move || {
            if let Some(ui) = window.upgrade() {
                let bg = ui.global::<Theme>().get_bg();
                platform::blend_title_bar(ui.window(), (bg.red(), bg.green(), bg.blue()));
            }
        });
        platform::listen_media_keys(|key| {
            use system_media::Action;
            let action = match key {
                platform::MediaKey::PlayPause => Action::Toggle,
                platform::MediaKey::Next => Action::Next,
                platform::MediaKey::Previous => Action::Previous,
                platform::MediaKey::Stop => Action::Stop,
            };
            let _ = slint::invoke_from_event_loop(move || with_app(|app| app.media_action(action)));
        });
    }
    with_app(|app| {
        app.rebuild_fingerprints();
        app.refresh_favorites();
        app.save_playlists();
        app.sync_connect_server();
        app.push_settings();
        app.apply_accent();
        app.refresh_storage();
        app.push_effect_models();
        app.render();
        app.rescan();
        #[cfg(feature = "desktop")]
        {
            app.update_island();
            app.update_tray();
        }
        #[cfg(feature = "voice")]
        if app.settings.voice {
            app.start_voice();
        }
        if !launch_files.is_empty() {
            app.open_paths(launch_files.clone(), false);
        }
        app.push_sleep();
        // «Tu 2026» on Inicio, in December and January.
        app.refresh_recap_periods();
        // Ajustes > Al abrir Koda > Poner música (once the library is in; a file opened wins).
        if app.settings.start_music == 1 && !app.start_on() && launch_files.is_empty() {
            Timer::single_shot(Duration::from_millis(2500), || {
                with_app(|app| {
                    if !app.playing && !app.connect_remote_active {
                        app.surprise();
                    }
                })
            });
        }
        // Testing aid: start playing the library at once.
        if std::env::var_os("ZUNO_AUTOPLAY").is_some() {
            app.go(View::Songs);
            app.play_all(false);
            // ZUNO_AUTOPLAY=big / =big_window / =mini also opens Big Picture / the mini player once it plays.
            let mode = std::env::var("ZUNO_AUTOPLAY").unwrap_or_default();
            if mode == "big" || mode == "big_window" || mode == "mini" {
                Timer::single_shot(Duration::from_secs(3), move || {
                    with_app(|app| {
                        if mode == "big" || mode == "big_window" {
                            app.set_big_picture(true);
                            #[cfg(feature = "desktop")]
                            if mode == "big_window" {
                                if let Some(ui) = app.ui() {
                                    ui.window().set_fullscreen(false);
                                }
                            }
                        } else {
                            #[cfg(feature = "desktop")]
                            app.open_mini();
                        }
                    })
                });
            }
        }
        std::thread::spawn(|| {
            let per_song = stats::per_song(&stats::load());
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| {
                    app.song_stats = per_song;
                    match app.view {
                        View::Settings | View::Stats => {}
                        // Drawn a moment ago: together with whatever else is arriving.
                        View::Home => app.home_soon(),
                        _ => app.render(),
                    }
                })
            });
        });
        // For testing: ZUNO_OPEN=yt:<query> opens a YouTube Music search, or view:<page> opens a view.
        if let Ok(open_cmd) = std::env::var("ZUNO_OPEN") {
            if let Some(query) = open_cmd.strip_prefix("yt:") {
                app.go(View::YouTube);
                app.search(query.to_string());
            } else if let Some(page) = open_cmd.strip_prefix("view:") {
                let page = page.to_string();
                Timer::single_shot(Duration::from_millis(1200), move || {
                    with_app(|app| match page.as_str() {
                        "home" => app.go(View::Home),
                        "albums" => app.go(View::Albums),
                        "artists" => app.go(View::Artists),
                        "stats" => app.go(View::Stats),
                        "settings" => app.go(View::Settings),
                        "effects" => {
                            if let Some(ui) = app.ui() {
                                ui.set_effects_open(true);
                            }
                        }
                        "lyrics" => {
                            if let Some(ui) = app.ui() {
                                ui.set_lyrics_open(true);
                            }
                            app.lyrics_toggled(true);
                        }
                        _ => {}
                    })
                });
            }
        }
        if let Some(ver) = updated_to {
            let shown = if ver.is_empty() { update::VERSION.to_string() } else { ver };
            app.notify(format!("Koda se actualizó a v{shown}"));
        }
        app.mail.updated(|version| update::is_newer(version, update::VERSION));
        app.push_mail();
        if app.settings.update_auto && std::env::var_os("KODA_UPDATE_URL").is_some() {
            app.settings.update_last_check = 0;
        }
        Timer::single_shot(Duration::from_secs(20), || with_app(App::mail_tick));
        #[cfg(all(windows, feature = "desktop"))]
        std::thread::spawn(google_login::remove_stale_profiles);
        // A Spotify list that was still coming in when Koda closed goes on.
        Timer::single_shot(Duration::from_secs(8), || {
            with_app(|app| {
                if !app.import_busy {
                    if let Some(job) = spotify::load_job() {
                        app.start_spotify_job(job);
                    }
                }
            })
        });
        // A connected YouTube Music account brings its lists in again twice a day.
        Timer::single_shot(Duration::from_secs(6), || {
            with_app(|app| {
                app.ytm_connected = ytm::connected();
                app.ytm_push();
                let now = unix_now();
                if app.ytm_connected && now.saturating_sub(app.settings.ytm_last_sync) >= 12 * 3600 {
                    app.ytm_sync(false);
                }
            })
        });
        #[cfg(target_os = "android")]
        {
            android::request_insets_refresh();
            Timer::single_shot(Duration::from_millis(350), || android::request_insets_refresh());
            Timer::single_shot(Duration::from_millis(1000), || android::request_insets_refresh());
            if !android::has_audio_permission() {
                // The guided start asks when it has said what for.
                if !app.start_on() {
                    Timer::single_shot(Duration::from_millis(450), || android::request_storage_permission());
                }
            } else {
                let dirs = android::music_dirs();
                let mut added = false;
                for dir in dirs {
                    if !app.settings.library_roots.contains(&dir) {
                        app.settings.library_roots.push(dir);
                        added = true;
                    }
                }
                if added {
                    app.persist_soon();
                    app.push_settings();
                }
                if app.songs.is_empty() && !app.settings.library_roots.is_empty() {
                    app.rescan();
                }
            }
        }
    });

    // Later launches (another double click in Explorer) hand their files to this one.
    platform::listen_for_instances(|message| {
        let _ = slint::invoke_from_event_loop(move || with_app(|app| app.instance_message(message)));
    });
    // Files dropped on the window go to the queue, as in VLC.
    #[cfg(feature = "desktop")]
    {
        use slint::winit_030::winit::event::WindowEvent;
        use slint::winit_030::{EventResult, WinitWindowAccessor};
        ui.window().on_winit_window_event(|_, event| {
            match event {
                WindowEvent::HoveredFile(_) => {
                    let _ = slint::invoke_from_event_loop(|| with_app(|app| app.ui().map_or((), |ui| ui.set_drop_hover(true))));
                }
                WindowEvent::HoveredFileCancelled => {
                    let _ = slint::invoke_from_event_loop(|| with_app(|app| app.ui().map_or((), |ui| ui.set_drop_hover(false))));
                }
                WindowEvent::DroppedFile(path) => {
                    let path = path.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        with_app(|app| {
                            if let Some(ui) = app.ui() {
                                ui.set_drop_hover(false);
                            }
                            app.open_paths(vec![path], true);
                        })
                    });
                }
                _ => {}
            }
            EventResult::Propagate
        });
    }
    ui.on_make_default(|| with_app(|app| {
        platform::open_default_apps();
        app.notify("En Windows, elige Koda para cada tipo de archivo de audio".into());
    }));

    let result = slint::run_event_loop_until_quit();
    with_app(|app| {
        #[cfg(feature = "voice")]
        {
            app.assistant = None;
            app.voice_hotkey = None;
        }
        app.end_listen(true);
        app.settings.save();
        app.engine.send(Command::Stop);
    });
    // Android: the activity is gone and the music with it; so is its notification.
    #[cfg(target_os = "android")]
    android::stop_playback_service();
    result
}

#[cfg(test)]
mod ago_tests {
    #[test]
    fn times_read_naturally() {
        assert_eq!(super::ago(5), "hace un momento");
        assert_eq!(super::ago(300), "hace 5 min");
        assert_eq!(super::ago(7200), "hace 2 h");
        assert_eq!(super::ago(90_000), "ayer");
        assert_eq!(super::ago(3 * 86_400), "hace 3 días");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spoken_names_find_their_songs() {
        assert!(name_score(&spoken("100 drums"), "100drum") >= 0.8, "{}", name_score("100 drums", "100drum"));
        assert!(name_score(&spoken("cien drum"), "100drum") >= 0.8);
        assert!(name_score("don bidon", "dont be dumb") >= 0.6, "{}", name_score("don bidon", "dont be dumb"));
        assert!(name_score("sacrite herz club", "sacred hearts club") >= 0.6, "{}", name_score("sacrite herz club", "sacred hearts club"));
        assert!(name_score("easier", "hot soup") < 0.5);
        assert!(part_of(&spoken("gta 6"), "last thing you need from gtavi the album") >= 0.85);
        assert!(name_score("the foster the people", &bare_title("blur feat foster the people")) < 0.85);
        assert!(name_score("conna brisa", "con la brisa") >= 0.78, "{}", name_score("conna brisa", "con la brisa"));
        let together = 0.9 * name_score("100 drums amaray", "100drum amaarae");
        assert!(together >= 0.78, "{together}");
    }

    #[test]
    fn misheard_names_sound_alike() {
        let alike = |a: &str, b: &str| sound_alike(&phonetic(a), &phonetic(b));
        assert!(alike("escrimic", "skrillex") >= 0.6, "{}", alike("escrimic", "skrillex"));
        assert!(alike("de weekend", "the weeknd") >= 0.6, "{}", alike("de weekend", "the weeknd"));
        assert!(alike("coldplay", "skrillex") < 0.6);
        assert!(alike("amarae", "amaarae") >= 0.8);
    }

    #[test]
    fn wheel_steps_are_round_numbers() {
        let close = |a: f32, b: f32| (a - b).abs() < 1e-4;
        assert!(close(nice_step(-20.0, 20.0), 1.0));
        assert!(close(nice_step(0.0, 1.0), 0.025));
        assert!(close(nice_step(0.0, 24.0), 0.5));
    }

    #[test]
    fn hex_colours_parse_both_ways() {
        assert_eq!(parse_hex("#2DD4BF"), Some((0x2d, 0xd4, 0xbf)));
        assert_eq!(parse_hex("f80"), Some((0xff, 0x88, 0x00)));
        assert_eq!(parse_hex("#12345"), None);
        assert_eq!(parse_hex("#zzzzzz"), None);
        assert_eq!(to_hex((0x2d, 0xd4, 0xbf)), "#2dd4bf");
    }

    #[test]
    fn fingerprints_ignore_features_and_decoration() {
        assert_eq!(fingerprint("Foster The People", "Sit Next to Me"), fingerprint("Foster the People", "Sit Next To Me (Official Audio)"));
        assert_eq!(fingerprint("Foster The People", "Sit Next to Me"), fingerprint("Foster The People", "Sit Next to Me [2017 Remastered]"));
        assert_eq!(fingerprint("Rocky & Tokischa", "FLACKITO JODYE (feat. Tokischa)"), fingerprint("Rocky", "Flackito Jodye"));
        assert_ne!(fingerprint("Coldplay", "Clocks"), fingerprint("Coldplay", "Yellow"));
    }

    #[test]
    fn fingerprints_distinguish_remixes_and_versions() {
        // Exact user-reported case: Amaarae - "Disguise" vs "Disguise (Remix) (feat. 6LACK)"
        let orig = fingerprint("Amaarae", "Disguise");
        let remix_feat = fingerprint("Amaarae", "Disguise (Remix) (feat. 6LACK)");
        let remix_dash = fingerprint("Amaarae, 6LACK", "Disguise - Remix");
        let named_remix = fingerprint("Amaarae", "Disguise (6LACK Remix)");
        assert_ne!(orig, remix_feat, "original must never collide with Remix");
        assert_eq!(remix_feat, remix_dash, "parenthesized and hyphenated Remix match each other");
        assert_ne!(orig, named_remix);
        assert_ne!(remix_feat, named_remix, "distinct named remixes stay distinct");

        // Other common versions must stay distinct from the studio original:
        let base = fingerprint("Dua Lipa", "Levitating");
        for variant in [
            "Levitating (Acoustic)",
            "Levitating (Live at the Grammys)",
            "Levitating (Instrumental)",
            "Levitating (Sped Up)",
            "Levitating (Slowed + Reverb)",
            "Levitating (Club Mix)",
            "Levitating (Radio Edit)",
            "Levitating (Demo)",
        ] {
            assert_ne!(base, fingerprint("Dua Lipa", variant), "{variant} collided with studio original");
        }
        // While Original Mix / Album Version / Official Video still match the studio original:
        assert_eq!(base, fingerprint("Dua Lipa", "Levitating (Original Mix)"));
        assert_eq!(base, fingerprint("Dua Lipa", "Levitating (Official Music Video)"));

        // Adversarial Unicode UTF-8 byte-length expansions/contractions (`'İ'`, `'ẞ'`):
        assert_eq!(
            fingerprint("Sezen Aksu", "İSTANBUL HATIRASI (feat. Tarkan)"),
            fingerprint("Sezen Aksu", "İstanbul Hatırası")
        );
        assert_ne!(
            fingerprint("Rammstein", "GROẞE CAFÉ"),
            fingerprint("Rammstein", "GROẞE CAFÉ (Remix)")
        );

        // Adversarial hyphenated titles ("Artist - Song", "Part II", "Pts. 1-5") must NEVER truncate:
        assert_ne!(
            fingerprint("Amaarae", "Amaarae - Disguise"),
            fingerprint("Amaarae", "Amaarae - Co-Star")
        );
        assert_ne!(
            fingerprint("JAY-Z", "Empire State of Mind"),
            fingerprint("JAY-Z", "Empire State of Mind - Part II")
        );
        assert_ne!(
            fingerprint("Pink Floyd", "Shine On You Crazy Diamond - Pts. 1-5"),
            fingerprint("Pink Floyd", "Shine On You Crazy Diamond - Pts. 6-9")
        );

        // Adversarial multi-language & `(feat. X Remix)` version qualifiers:
        assert_ne!(
            fingerprint("Juanes", "La Camisa Negra"),
            fingerprint("Juanes", "La Camisa Negra (Versión Acústica)")
        );
        assert_ne!(
            fingerprint("Juanes", "La Camisa Negra"),
            fingerprint("Juanes", "La Camisa Negra (Remezcla)")
        );
        assert_ne!(
            fingerprint("Juanes", "La Camisa Negra"),
            fingerprint("Juanes", "La Camisa Negra (En Directo)")
        );
        assert_ne!(
            orig,
            fingerprint("Amaarae", "Disguise (feat. 6LACK Remix)"),
            "`(feat. 6LACK Remix)` must preserve trailing Remix tag"
        );
    }
}
