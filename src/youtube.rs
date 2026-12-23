//! YouTube Music: search through RustyPipe (Innertube in Rust), audio through yt-dlp.
//!
//! RustyPipe's stream extraction has not kept up with YouTube's player changes (its deobfuscator
//! fails), while yt-dlp is patched within days of every change. So yt-dlp only resolves and
//! downloads the audio, streaming it to stdout; Rust buffers it and VLC reads it through
//! callbacks while it is still arriving. Audio never touches a YouTube player: no ads.

use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use rustypipe::client::RustyPipe;

use crate::vlc::RandomAccess;

pub struct YouTube {
    pub(crate) runtime: tokio::runtime::Runtime,
    pub(crate) client: RustyPipe,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct YtTrack {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration: f64,
    pub thumbnail: Option<String>,
    /// The artist's YouTube Music channel, for "Ir al artista".
    #[serde(default)]
    pub artist_id: Option<String>,
}

static YT: OnceLock<Result<YouTube, String>> = OnceLock::new();

pub(crate) fn get() -> Result<&'static YouTube, String> {
    YT.get_or_init(|| {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        let storage = crate::paths::cache().join("rustypipe");
        let _ = std::fs::create_dir_all(&storage);
        // RustyPipe's cache holds the YouTube Music session once the user connects an account:
        // sealed by the OS (see `vault`), never as the plain JSON file RustyPipe writes by default.
        let _ = std::fs::remove_file(storage.join("rustypipe_cache.json"));
        let sealed = Box::new(VaultStorage(storage.join("rustypipe_cache.vault")));
        let client = RustyPipe::builder()
            .storage_dir(storage)
            .storage(sealed)
            // RustyPipe's error reports are plain JSON files: once signed in they could hold the
            // user's library. Koda doesn't send them anywhere, so they are not written at all.
            .no_reporter()
            .no_botguard()
            .build()
            .map_err(|e| e.to_string())?;
        Ok(YouTube { runtime, client })
    })
    .as_ref()
    .map_err(Clone::clone)
}

/// RustyPipe's cache, sealed at rest (it carries the account session).
struct VaultStorage(PathBuf);

impl rustypipe::cache::CacheStorage for VaultStorage {
    fn write(&self, data: &str) {
        crate::vault::write_file(&self.0, data.as_bytes());
    }

    fn read(&self) -> Option<String> {
        String::from_utf8(crate::vault::read_file(&self.0)?).ok()
    }
}

/// Music thumbnails are resizable via the URL: ask for one big enough for the grid.
pub(crate) fn upscale(url: &str) -> String {
    match url.rfind("=w") {
        Some(at) if url[at..].contains("-h") => format!("{}=w400-h400-l90-rj", &url[..at]),
        _ => url.to_string(),
    }
}

// ---------------------------------------------------------------------------------------------
// yt-dlp
// ---------------------------------------------------------------------------------------------

/// Where yt-dlp is kept: next to the exe (packaged), the app's bin folder, or PATH.
#[cfg(not(target_os = "android"))]
pub fn ytdlp_path() -> Option<PathBuf> {
    crate::platform::tool("yt-dlp.exe").or_else(|| {
        let local = crate::paths::data().join("bin").join("yt-dlp.exe");
        local.is_file().then_some(local)
    })
}

/// yt-dlp needs a JavaScript runtime for YouTube. A bundled or installed Deno is its default;
/// otherwise Node, passed with its exact path so a portable copy works without PATH.
#[cfg(not(target_os = "android"))]
fn js_runtime() -> Option<String> {
    crate::platform::tool("deno.exe")
        .map(|deno| format!("deno:{}", deno.display()))
        .or_else(|| crate::platform::tool("node.exe").map(|node| format!("node:{}", node.display())))
}

#[cfg(not(target_os = "android"))]
fn ytdlp_command() -> Result<Command, String> {
    let exe = ytdlp_path().ok_or("Falta yt-dlp.exe (colócalo junto a la app o en %LOCALAPPDATA%\\zuno-vlc\\bin)")?;
    let mut command = Command::new(exe);
    command.args(["--no-warnings", "--quiet", "--no-playlist"]);
    // UTF-8 output whatever the console code page: Koda reads it as UTF-8, and on Windows yt-dlp
    // otherwise prints in cp1252, which turned "DeBÍ TiRAR MáS FOToS" into "DeB� TiRAR M�S FOToS"
    // in the tags of saved songs.
    command.args(["--encoding", "utf-8"]).env("PYTHONIOENCODING", "utf-8").env("PYTHONUTF8", "1");
    if let Some(runtime) = js_runtime() {
        command.arg("--js-runtimes").arg(runtime);
    }
    // ffmpeg for yt-dlp too, when it is bundled rather than on PATH.
    if let Some(ffmpeg) = crate::platform::tool("ffmpeg.exe") {
        if let Some(dir) = ffmpeg.parent() {
            command.arg("--ffmpeg-location").arg(dir);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    Ok(command)
}

#[cfg(not(target_os = "android"))]
fn format_selector(prefer_opus: bool) -> &'static str {
    if prefer_opus {
        "bestaudio[acodec=opus]/bestaudio"
    } else {
        "bestaudio[ext=m4a]/bestaudio"
    }
}

// ---------------------------------------------------------------------------------------------
// Cache: a track that played once plays instantly afterwards
// ---------------------------------------------------------------------------------------------

/// Cache budget in bytes; 0 means no limit. Set from the settings.
static CACHE_LIMIT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(3 << 30);

pub fn set_cache_limit(bytes: u64) {
    CACHE_LIMIT.store(bytes, Ordering::Relaxed);
    std::thread::spawn(prune_cache);
}

fn cache_dir() -> PathBuf {
    crate::paths::cache().join("yt-audio")
}

fn cache_file(id: &str, prefer_opus: bool) -> PathBuf {
    let safe: String = id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
    cache_dir().join(format!("{safe}.{}", if prefer_opus { "webm" } else { "m4a" }))
}

/// The cached audio for this track, if it has been played (fully) before.
pub fn cached(id: &str, prefer_opus: bool) -> Option<PathBuf> {
    let path = cache_file(id, prefer_opus);
    path.is_file().then_some(path)
}

/// Keeps the cache under its limit by dropping the least recently written files.
pub fn prune_cache() {
    let limit = CACHE_LIMIT.load(Ordering::Relaxed);
    if limit == 0 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(cache_dir()) else { return };
    let mut files: Vec<(std::time::SystemTime, u64, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter_map(|e| {
            let meta = e.metadata().ok()?;
            Some((meta.modified().ok()?, meta.len(), e.path()))
        })
        .collect();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    files.sort();
    for (_, size, path) in files {
        if total <= limit {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total -= size;
        }
    }
}

/// Keeps yt-dlp current: YouTube changes often, so once a week it updates itself in the
/// background (a portable copy would otherwise go stale). Silent on failure.
pub fn update_ytdlp_weekly() {
    #[cfg(not(target_os = "android"))]
    std::thread::spawn(|| {
        let Some(exe) = ytdlp_path() else { return };
        let age = std::fs::metadata(&exe).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
        if age.is_some_and(|age| age < Duration::from_secs(7 * 24 * 3600)) {
            return;
        }
        let mut command = Command::new(&exe);
        command.arg("-U").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        let _ = hidden(&mut command).status();
        // Mark the check even when already current, so it is not retried at every start.
        if let Ok(file) = std::fs::File::options().write(true).open(&exe) {
            let _ = file.set_modified(std::time::SystemTime::now());
        }
    });
}

/// Bytes used by the app's caches (YouTube audio and artwork thumbnails).
pub fn cache_size() -> u64 {
    [cache_dir(), crate::art::cache_root()]
        .iter()
        .filter_map(|dir| std::fs::read_dir(dir).ok())
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|e| e.metadata().ok())
        .map(|m| m.len())
        .sum()
}

/// Empties both caches. Files in use are skipped, not an error.
pub fn clear_cache() {
    for dir in [cache_dir(), crate::art::cache_root()] {
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.filter_map(Result::ok) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}

fn safe_file_name(text: &str) -> String {
    text.chars()
        .map(|c| if r#"<>:"/\|?*"#.contains(c) || c.is_control() { '_' } else { c })
        .collect::<String>()
        .trim()
        .trim_end_matches('.')
        .to_string()
}

/// How a saved track is written to the music folder.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SaveFormat {
    /// Re-encoded with LAME (VBR ~245 kbps): plays everywhere, Explorer knows it.
    Mp3,
    /// AAC in MP4: copied as-is when the stream already is AAC.
    M4a,
    /// The original Opus stream, untouched (no quality loss).
    Opus,
}

impl SaveFormat {
    pub fn from_index(index: i32) -> Self {
        match index {
            1 => SaveFormat::M4a,
            2 => SaveFormat::Opus,
            _ => SaveFormat::Mp3,
        }
    }

    fn extension(self) -> &'static str {
        match self {
            SaveFormat::Mp3 => "mp3",
            SaveFormat::M4a => "m4a",
            SaveFormat::Opus => "opus",
        }
    }
}

pub struct SaveMeta {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub cover_url: Option<String>,
}

fn has_ffmpeg() -> bool {
    crate::platform::tool("ffmpeg.exe").is_some()
}

fn hidden(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command
}

/// Makes sure the track's audio is in the cache, downloading it if it never played.
pub fn ensure_cached(id: &str, prefer_opus: bool) -> Result<PathBuf, String> {
    #[cfg(target_os = "android")]
    {
        android_download(id, prefer_opus)
    }
    #[cfg(not(target_os = "android"))]
    match download(id, prefer_opus, None) {
        Err(error) if is_bot_check(&error) => download(id, prefer_opus, Some(FALLBACK_CLIENTS)).map_err(|e| explain(&e)),
        other => other.map_err(|e| explain(&e)),
    }
}

/// YouTube clients tried when the default ones are asked to "confirm you're not a bot". They
/// are checked separately, so one of them usually still answers.
#[cfg(not(target_os = "android"))]
const FALLBACK_CLIENTS: &str = "youtube:player_client=web_music,mweb,android_vr";

/// YouTube's temporary block after many requests in a row from one connection.
#[cfg(not(target_os = "android"))]
fn is_bot_check(error: &str) -> bool {
    error.contains("not a bot") || error.contains("Sign in to confirm")
}

/// yt-dlp's English errors, said plainly.
#[cfg(not(target_os = "android"))]
fn explain(error: &str) -> String {
    if is_bot_check(error) {
        "YouTube frenó las descargas desde tu conexión por un rato (pide verificar que no eres un bot). Vuelve a intentarlo en unos minutos".into()
    } else if error.contains("Video unavailable") || error.contains("not available") {
        "Esta canción no está disponible en YouTube".into()
    } else {
        error.trim_start_matches("ERROR: ").to_string()
    }
}

#[cfg(target_os = "android")]
fn android_download(id: &str, prefer_opus: bool) -> Result<PathBuf, String> {
    if let Some(path) = cached(id, prefer_opus) {
        return Ok(path);
    }
    let base = cache_file(id, prefer_opus);
    let (_ext, downloaded) = crate::android::download_youtube_audio(id, prefer_opus, &base)?;
    prune_cache();
    Ok(downloaded)
}

#[cfg(not(target_os = "android"))]
fn download(id: &str, prefer_opus: bool, clients: Option<&str>) -> Result<PathBuf, String> {
    if let Some(path) = cached(id, prefer_opus) {
        return Ok(path);
    }
    let target = cache_file(id, prefer_opus);
    if let Some(dir) = target.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let partial = target.with_extension("download");
    let mut command = ytdlp_command()?;
    if let Some(clients) = clients {
        command.arg("--extractor-args").arg(clients);
    }
    let output = command
        .args(["--no-part", "--force-overwrites", "-f", format_selector(prefer_opus), "-o"])
        .arg(&partial)
        .arg(format!("https://music.youtube.com/watch?v={id}"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() || !partial.is_file() {
        let _ = std::fs::remove_file(&partial);
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(stderr.lines().rev().find(|l| l.contains("ERROR")).unwrap_or("la descarga falló").to_string());
    }
    std::fs::rename(&partial, &target).map_err(|e| e.to_string())?;
    prune_cache();
    Ok(target)
}

/// Writes a cached track into `dest` as "Artist - Title.<format>" with tags and, for MP3/M4A,
/// the cover embedded. Waits up to `wait` for a still-filling cache (auto-save while playing).
/// Returns the new file, or `None` when it already exists or the cache never completed.
pub fn save_from_cache(
    id: &str,
    prefer_opus: bool,
    meta: &SaveMeta,
    dest: &std::path::Path,
    format: SaveFormat,
    wait: Duration,
) -> Result<Option<PathBuf>, String> {
    #[cfg(target_os = "android")]
    {
        let _ = dest;
        return android_save_to_library(id, prefer_opus, meta, format, wait);
    }

    #[cfg(not(target_os = "android"))]
    {
    let deadline = Instant::now() + wait;
    let source = loop {
        if let Some(path) = cached(id, prefer_opus) {
            break path;
        }
        if Instant::now() > deadline {
            return Ok(None);
        }
        std::thread::sleep(Duration::from_secs(2));
    };
    std::fs::create_dir_all(dest).map_err(|e| e.to_string())?;
    let stem = safe_file_name(&format!("{} - {}", meta.artist, meta.title));
    if !has_ffmpeg() {
        // Without ffmpeg the stream is kept as it came, with an extension players understand.
        let target = dest.join(format!("{stem}.{}", if prefer_opus { "webm" } else { "m4a" }));
        if target.exists() {
            return Ok(None);
        }
        std::fs::copy(&source, &target).map_err(|e| e.to_string())?;
        return Ok(Some(target));
    }
    let target = dest.join(format!("{stem}.{}", format.extension()));
    if target.exists() {
        return Ok(None);
    }

    // Audio only: ffmpeg converts (or copies) the stream; tags and cover are written by lofty
    // afterwards, the same way for every format.
    let mut command = Command::new(crate::platform::tool("ffmpeg.exe").ok_or("falta ffmpeg")?);
    command.args(["-v", "error", "-y", "-i"]).arg(&source).args(["-map", "0:a", "-vn", "-map_metadata", "-1"]);
    match format {
        SaveFormat::Mp3 => {
            command.args(["-c:a", "libmp3lame", "-q:a", "0"]);
        }
        SaveFormat::M4a if !prefer_opus => {
            command.args(["-c:a", "copy"]);
        }
        SaveFormat::M4a => {
            command.args(["-c:a", "aac", "-b:a", "256k"]);
        }
        SaveFormat::Opus => {
            command.args(["-c:a", "copy"]);
        }
    }
    command.arg(&target).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    if !hidden(&mut command).status().is_ok_and(|s| s.success()) {
        let _ = std::fs::remove_file(&target);
        return Err("ffmpeg no pudo guardar la canción".into());
    }

    let details = fetch_details(id);
    let cover = meta.cover_url.as_deref().and_then(fetch_cover);
    if let Err(error) = write_tags(&target, id, meta, &details, cover) {
        eprintln!("[koda] tags not written for {}: {error}", target.display());
    }
    Ok(Some(target))
    }
}

#[cfg(target_os = "android")]
fn android_save_to_library(
    id: &str,
    prefer_opus: bool,
    meta: &SaveMeta,
    format: SaveFormat,
    wait: Duration,
) -> Result<Option<PathBuf>, String> {
    // Auto-save waits for the stream currently playing to finish caching first.
    if !wait.is_zero() {
        let deadline = Instant::now() + wait;
        while cached(id, prefer_opus).is_none() {
            if Instant::now() > deadline {
                return Ok(None);
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    }

    let stem = safe_file_name(&format!("{} - {}", meta.artist, meta.title));
    let safe_id: String = id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
    let staging_dir = crate::paths::cache().join("save-staging");
    std::fs::create_dir_all(&staging_dir).map_err(|e| e.to_string())?;

    let want_opus = format == SaveFormat::Opus;
    let source = if let Some(existing) = cached(id, want_opus) {
        existing
    } else {
        android_download(id, want_opus)?
    };

    let is_m4a = source.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("m4a"));
    // MediaStore files `.webm` as video and refuses it among music ("Unsupported MIME type"):
    // Opus is copied into an Ogg `.opus` file instead (same audio, no re-encoding), which also
    // takes tags and a cover. Should that fail, the M4A stream is saved instead.
    let (staged, extension, mime) = if is_m4a {
        let staged = staging_dir.join(format!("{safe_id}.m4a"));
        std::fs::copy(&source, &staged).map_err(|e| e.to_string())?;
        (staged, "m4a", "audio/mp4")
    } else {
        let staged = staging_dir.join(format!("{safe_id}.opus"));
        match crate::opus_remux::remux_file(&source, &staged) {
            Ok(()) => (staged, "opus", "audio/ogg"),
            Err(error) => {
                eprintln!("[koda] opus remux failed for {id}: {error}; saving M4A");
                let _ = std::fs::remove_file(&staged);
                let m4a = match cached(id, false) {
                    Some(path) => path,
                    None => android_download(id, false)?,
                };
                let staged = staging_dir.join(format!("{safe_id}.m4a"));
                std::fs::copy(&m4a, &staged).map_err(|e| e.to_string())?;
                (staged, "m4a", "audio/mp4")
            }
        }
    };
    let cover = meta.cover_url.as_deref().and_then(fetch_cover);
    if let Err(error) = write_tags(&staged, id, meta, &Details::default(), cover) {
        eprintln!("[koda] android tags not written for {}: {error}", staged.display());
    }
    let saved = crate::android::save_to_music_library(&staged, &format!("{stem}.{extension}"), mime);
    let _ = std::fs::remove_file(&staged);
    saved.map(Some)
}

/// What YouTube Music knows beyond the search result. Every field is optional.
#[derive(Default, Debug)]
pub struct Details {
    pub year: Option<u32>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub track_number: Option<u32>,
    pub genre: Option<String>,
}

/// Asks yt-dlp for the release metadata (no download). Runs on a background thread.
#[cfg(not(target_os = "android"))]
fn fetch_details(id: &str) -> Details {
    let template = "%(release_year,release_date>%Y,upload_date>%Y)s\t%(album)s\t%(album_artist,album_artists.0,artist)s\t%(track_number)s\t%(genre)s";
    let Ok(mut command) = ytdlp_command() else { return Details::default() };
    let output = command
        .args(["--skip-download", "--print", template])
        .arg(format!("https://music.youtube.com/watch?v={id}"))
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    let Ok(output) = output else { return Details::default() };
    let line = String::from_utf8_lossy(&output.stdout);
    let fields: Vec<Option<String>> = line
        .trim()
        .split('\t')
        .map(|f| Some(f.trim().to_string()).filter(|v| !v.is_empty() && v != "NA"))
        .collect();
    let field = |i: usize| fields.get(i).cloned().flatten();
    Details {
        year: field(0).and_then(|y| y.get(..4).and_then(|y| y.parse().ok())),
        album: field(1),
        album_artist: field(2),
        track_number: field(3).and_then(|n| n.parse().ok()),
        genre: field(4),
    }
}

/// The square YouTube Music cover at 1200 px (thumbnail URLs are resizable), as JPEG bytes.
fn fetch_cover(url: &str) -> Option<Vec<u8>> {
    let big = match url.rfind("=w") {
        Some(at) => format!("{}=w1200-h1200-l90-rj", &url[..at]),
        None => url.to_string(),
    };
    let bytes = ureq::get(&big).call().or_else(|_| ureq::get(url).call()).ok()?.body_mut().read_to_vec().ok()?;
    // Normalised to JPEG: every tag format and every player understands it.
    let image = image::load_from_memory(&bytes).ok()?.to_rgb8();
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 92).encode_image(&image).ok()?;
    Some(jpeg)
}

fn write_tags(path: &std::path::Path, id: &str, meta: &SaveMeta, details: &Details, cover: Option<Vec<u8>>) -> Result<(), String> {
    use lofty::config::WriteOptions;
    use lofty::file::TaggedFileExt;
    use lofty::picture::{MimeType, Picture, PictureType};
    use lofty::prelude::{Accessor, ItemKey, TagExt};
    use lofty::tag::Tag;

    let mut file = lofty::read_from_path(path).map_err(|e| e.to_string())?;
    let tag_type = file.primary_tag_type();
    if file.primary_tag().is_none() {
        file.insert_tag(Tag::new(tag_type));
    }
    let tag = file.primary_tag_mut().ok_or("sin etiqueta")?;
    tag.set_title(meta.title.clone());
    tag.set_artist(meta.artist.clone());
    let album = details.album.clone().filter(|a| !a.is_empty()).unwrap_or_else(|| meta.album.clone());
    if !album.is_empty() {
        tag.set_album(album);
    }
    if let Some(album_artist) = &details.album_artist {
        tag.insert_text(ItemKey::AlbumArtist, album_artist.clone());
    }
    if let Some(year) = details.year {
        tag.insert_text(ItemKey::Year, year.to_string());
        tag.insert_text(ItemKey::RecordingDate, year.to_string());
    }
    if let Some(track) = details.track_number {
        tag.set_track(track);
    }
    if let Some(genre) = &details.genre {
        tag.set_genre(genre.clone());
    }
    tag.set_comment(format!("youtube:{id}"));
    if let Some(cover) = cover {
        tag.push_picture(Picture::unchecked(cover).pic_type(PictureType::CoverFront).mime_type(MimeType::Jpeg).build());
    }
    tag.save_to_path(path, WriteOptions::default()).map_err(|e| e.to_string())
}

/// Whether `text` is `damaged` with its lost letters (one U+FFFD each) back in place.
fn heals(damaged: &str, text: &str) -> bool {
    damaged.chars().count() == text.chars().count() && damaged.chars().zip(text.chars()).all(|(d, t)| d == '\u{fffd}' || d == t)
}

/// Koda before 0.3.2 lost accents when tagging what it saved ("DeB\u{fffd} TiRAR"). Asks YouTube
/// Music for the real names and rewrites those tags. Only touches files Koda saved itself (they
/// carry their YouTube id) and only the damaged fields. `false`: nothing changed.
pub fn repair_tags(path: &std::path::Path) -> bool {
    use lofty::config::WriteOptions;
    use lofty::file::TaggedFileExt;
    use lofty::prelude::{Accessor, ItemKey, TagExt};

    let Ok(mut file) = lofty::read_from_path(path) else { return false };
    let Some(tag) = file.primary_tag_mut() else { return false };
    let Some(id) = tag.comment().and_then(|c| c.strip_prefix("youtube:").map(|id| id.trim().to_string())) else { return false };
    let Ok(yt) = get() else { return false };
    let Ok(details) = yt.runtime.block_on(yt.client.query().music_details(&id)) else { return false };
    let real = crate::online::track(details.track);

    let lost = |text: Option<&str>| text.filter(|t| t.contains('\u{fffd}')).map(str::to_string);
    let mut changed = false;
    if lost(tag.title().as_deref()).is_some_and(|t| heals(&t, &real.title)) {
        tag.set_title(real.title.clone());
        changed = true;
    }
    if lost(tag.artist().as_deref()).is_some() && !real.artist.is_empty() {
        tag.set_artist(real.artist.clone());
        changed = true;
    }
    if lost(tag.album().as_deref()).is_some_and(|t| heals(&t, &real.album)) {
        tag.set_album(real.album.clone());
        changed = true;
    }
    if lost(tag.get_string(ItemKey::AlbumArtist)).is_some() && !real.artist.is_empty() {
        tag.insert_text(ItemKey::AlbumArtist, real.artist.clone());
        changed = true;
    }
    if !changed {
        return false;
    }
    // Written to a copy that then takes the file's place: a failure never damages the song.
    let Some(name) = path.file_name() else { return false };
    let copy = path.with_file_name(format!(".{}.tmp", name.to_string_lossy()));
    let done = std::fs::copy(path, &copy).is_ok() && tag.save_to_path(&copy, WriteOptions::default()).is_ok() && std::fs::rename(&copy, path).is_ok();
    if !done {
        let _ = std::fs::remove_file(&copy);
    }
    done
}

// ---------------------------------------------------------------------------------------------
// What Koda already saved: YouTube id -> file, so a search can mark (and play) local copies
// ---------------------------------------------------------------------------------------------

fn downloads_path() -> PathBuf {
    crate::paths::config().join("downloads.json")
}

pub fn load_downloads() -> std::collections::HashMap<String, PathBuf> {
    std::fs::read(downloads_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn save_downloads(map: &std::collections::HashMap<String, PathBuf>) {
    let path = downloads_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(json) = serde_json::to_vec_pretty(map) {
        let _ = std::fs::write(path, json);
    }
}

/// Starts streaming audio into a growing buffer VLC can read while it fills.
pub fn open(id: &str, prefer_opus: bool) -> Result<Arc<StreamBuffer>, String> {
    if let Some(head) = Head::open(id, prefer_opus) {
        return quick_open(id, prefer_opus, head);
    }
    #[cfg(target_os = "android")]
    {
        android_open(id, prefer_opus)
    }
    #[cfg(not(target_os = "android"))]
    match stream(id, prefer_opus, None) {
        Err(error) if is_bot_check(&error) => stream(id, prefer_opus, Some(FALLBACK_CLIENTS)).map_err(|e| explain(&e)),
        other => other.map_err(|e| explain(&e)),
    }
}

// ---------------------------------------------------------------------------------------------
// Quick start: the first minute straight from YouTube, the rest behind it
// ---------------------------------------------------------------------------------------------

/// YouTube gives the first ~1 MB of a song (45-65 s) to a plain request, in under a second; past
/// that it wants a token only yt-dlp / NewPipe know how to get, and they take 4 to 20 s. So the
/// music starts with that head while they fetch the rest. Both serve the same file (same format,
/// same size), and the bytes that overlap are compared before joining them.
struct Head {
    agent: ureq::Agent,
    url: String,
    user_agent: String,
    itag: u32,
    size: u64,
    first: ureq::BodyReader<'static>,
}

/// Size of each request of the head.
const HEAD_CHUNK: u64 = 256 << 10;

/// One `Range` request; only a real partial answer counts.
fn head_range(agent: &ureq::Agent, url: &str, user_agent: &str, start: u64, end: u64) -> Result<ureq::BodyReader<'static>, String> {
    let response = agent
        .get(url)
        .header("User-Agent", user_agent)
        .header("Range", &format!("bytes={start}-{end}"))
        .call()
        .map_err(|e| e.to_string())?;
    if response.status().as_u16() != 206 {
        return Err(format!("HTTP {}", response.status().as_u16()));
    }
    Ok(response.into_body().into_reader())
}

impl Head {
    /// `None` when YouTube doesn't offer it: the song then opens the slow way.
    fn open(id: &str, prefer_opus: bool) -> Option<Self> {
        use rustypipe::client::ClientType;
        let started = Instant::now();
        let yt = get().ok()?;
        let query = yt.client.query();
        let user_agent = query.user_agent(ClientType::Ios).into_owned();
        let player = yt
            .runtime
            .block_on(async { tokio::time::timeout(Duration::from_secs(5), query.player_from_client(id, ClientType::Ios)).await })
            .ok()?
            .map_err(|e| crate::engine::debug!("yt quick start unavailable for {id}: {e}"))
            .ok()?;
        let itag = if prefer_opus { 251 } else { 140 };
        let mut streams = player.audio_streams.iter().filter(|s| s.itag == itag);
        // Several of the same format are dubs: which one is the original is for yt-dlp to say.
        let (Some(stream), None) = (streams.next(), streams.next()) else { return None };
        if stream.drm_track_type.is_some() || stream.size == 0 {
            return None;
        }
        let agent: ureq::Agent = ureq::config::Config::builder()
            .timeout_connect(Some(Duration::from_secs(5)))
            .timeout_global(Some(Duration::from_secs(20)))
            .build()
            .into();
        let first = head_range(&agent, &stream.url, &user_agent, 0, HEAD_CHUNK.min(stream.size) - 1)
            .map_err(|e| crate::engine::debug!("yt quick start refused for {id}: {e}"))
            .ok()?;
        crate::engine::debug!("yt quick start for {id} in {} ms", started.elapsed().as_millis());
        Some(Self { agent, url: stream.url.clone(), user_agent, itag, size: stream.size, first })
    }
}

/// The head, then whatever `rest` opens. `rest` receives the bytes already served and returns a
/// reader placed right after them.
struct Spliced<F> {
    head: Option<Head>,
    served: Vec<u8>,
    rest: Option<F>,
    tail: Option<Box<dyn Read + Send>>,
    size: u64,
}

impl<F: FnOnce(&[u8]) -> Result<Box<dyn Read + Send>, String>> Read for Spliced<F> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        while let Some(head) = &mut self.head {
            // A dropped connection leaves off where it was: the next range starts there.
            if let Ok(n @ 1..) = head.first.read(buf) {
                self.served.extend_from_slice(&buf[..n]);
                return Ok(n);
            }
            let next = self.served.len() as u64;
            if next >= self.size {
                return Ok(0);
            }
            match head_range(&head.agent, &head.url, &head.user_agent, next, (next + HEAD_CHUNK).min(self.size) - 1) {
                Ok(body) => head.first = body,
                Err(_) => self.head = None,
            }
        }
        if let Some(rest) = self.rest.take() {
            crate::engine::debug!("yt head ends at {} KB of {} KB", self.served.len() >> 10, self.size >> 10);
            self.tail = Some(rest(&self.served).map_err(std::io::Error::other)?);
            self.served = Vec::new();
        }
        self.tail.as_mut().map_or(Ok(0), |tail| tail.read(buf))
    }
}

/// Reads past the bytes already served, making sure they are the same ones.
#[cfg(not(target_os = "android"))]
fn skip_served(source: &mut impl Read, served: &[u8]) -> Result<(), String> {
    let mut chunk = vec![0u8; 64 * 1024];
    let mut at = 0;
    while at < served.len() {
        let want = chunk.len().min(served.len() - at);
        source.read_exact(&mut chunk[..want]).map_err(|e| e.to_string())?;
        if chunk[..want] != served[at..at + want] {
            return Err("the rest is another file".into());
        }
        at += want;
    }
    Ok(())
}

fn quick_open(id: &str, prefer_opus: bool, head: Head) -> Result<Arc<StreamBuffer>, String> {
    let (size, itag) = (head.size, head.itag);
    let buffer = StreamBuffer::new(size, None, Some(cache_file(id, prefer_opus)));
    let (writer, owner, id) = (buffer.clone(), buffer.clone(), id.to_string());
    let rest = move |served: &[u8]| owner.open_rest(&id, itag, prefer_opus, served);
    let source = Spliced { head: Some(head), served: Vec::new(), rest: Some(rest), tail: None, size };
    std::thread::Builder::new()
        .name("zuno-yt-quick".into())
        .spawn(move || writer.fill_from(source))
        .map_err(|e| e.to_string())?;
    Ok(buffer)
}

/// Size of each HTTP `Range` request while streaming on Android. YouTube serves small ranges at
/// full speed (one long request is throttled to about playback speed), and each range gets its
/// own time limit, so a slow or briefly dropped connection never cuts a song short.
#[cfg(target_os = "android")]
const RANGE_CHUNK: u64 = 2 << 20;

/// Opens one `Range` request of the stream. Returns the body and the total size of the file
/// (from `Content-Range`, or `Content-Length` when the server ignored the range).
#[cfg(target_os = "android")]
fn open_range(agent: &ureq::Agent, url: &str, user_agent: &str, start: u64, end: u64) -> Result<(ureq::BodyReader<'static>, Option<u64>), String> {
    let response = agent
        .get(url)
        .header("User-Agent", user_agent)
        .header("Range", &format!("bytes={start}-{end}"))
        .call()
        .map_err(|e| format!("Error abriendo stream: {e}"))?;
    let header = |name: &str| response.headers().get(name).and_then(|v| v.to_str().ok()).map(str::to_string);
    let total = if response.status().as_u16() == 206 {
        // "bytes 0-2097151/3842910"
        header("content-range").and_then(|v| v.rsplit('/').next().and_then(|t| t.trim().parse::<u64>().ok()))
    } else if start == 0 {
        header("content-length").and_then(|v| v.parse::<u64>().ok())
    } else {
        return Err(format!("El servidor no aceptó continuar la descarga (HTTP {})", response.status().as_u16()));
    };
    Ok((response.into_body().into_reader(), total.filter(|&t| t > 0)))
}

/// Reads the stream as consecutive `Range` requests, retrying a failed range a couple of times.
#[cfg(target_os = "android")]
struct RangeReader {
    agent: ureq::Agent,
    url: String,
    user_agent: String,
    next: u64,
    total: u64,
    current: Option<ureq::BodyReader<'static>>,
}

#[cfg(target_os = "android")]
impl Read for RangeReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let mut retries = 0;
        loop {
            if let Some(body) = &mut self.current {
                match body.read(buf) {
                    // Size unknown: the one response was the whole file.
                    Ok(0) if self.total == u64::MAX => return Ok(0),
                    Ok(0) => self.current = None,
                    Ok(n) => {
                        self.next += n as u64;
                        return Ok(n);
                    }
                    // A dropped connection: ask again from where it stopped.
                    Err(error) if retries < 2 => {
                        crate::engine::debug!("yt range read failed at {}: {error}", self.next);
                        self.current = None;
                        retries += 1;
                    }
                    Err(error) => return Err(error),
                }
            }
            if self.next >= self.total {
                return Ok(0);
            }
            let end = (self.next + RANGE_CHUNK).min(self.total) - 1;
            match open_range(&self.agent, &self.url, &self.user_agent, self.next, end) {
                Ok((body, _)) => self.current = Some(body),
                Err(_) if retries < 2 => {
                    retries += 1;
                    std::thread::sleep(Duration::from_millis(500));
                }
                Err(error) => return Err(std::io::Error::other(error)),
            }
        }
    }
}

/// Opens the best stream YouTube actually serves. A link can be refused (403) or missing (404)
/// while another format works, and all of them can be stale: then they are asked for again.
#[cfg(target_os = "android")]
fn first_range(agent: &ureq::Agent, id: &str, prefer_opus: bool) -> Result<(String, String, ureq::BodyReader<'static>, Option<u64>), String> {
    let mut last = String::new();
    for attempt in 0..3 {
        if attempt > 0 {
            std::thread::sleep(Duration::from_millis(700 * attempt));
        }
        let streams = match crate::android::resolve_youtube_audio(id, prefer_opus) {
            Ok(streams) => streams,
            Err(error) => {
                last = error;
                continue;
            }
        };
        for (user_agent, url) in streams.into_iter().take(4) {
            match open_range(agent, &url, &user_agent, 0, RANGE_CHUNK - 1) {
                Ok((body, total)) => return Ok((url, user_agent, body, total)),
                Err(error) => {
                    crate::engine::debug!("yt stream refused for {id}: {error}");
                    last = error;
                }
            }
        }
    }
    // The codes mean nothing to who is listening.
    Err(if last.contains("http status") { "YouTube no entregó esta canción. Vuelve a intentarlo en un momento, o prueba otra versión".into() } else { last })
}

#[cfg(target_os = "android")]
fn android_open(id: &str, prefer_opus: bool) -> Result<Arc<StreamBuffer>, String> {
    // Per request, not per song: every range is a separate request.
    let agent: ureq::Agent = ureq::config::Config::builder()
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_global(Some(Duration::from_secs(90)))
        .build()
        .into();
    let (url, user_agent, first, total) = first_range(&agent, id, prefer_opus)?;
    let size = total.unwrap_or(u64::MAX);
    let reader = RangeReader { agent, url, user_agent, next: 0, total: size, current: Some(first) };
    let buffer = StreamBuffer::new(size, None, Some(cache_file(id, prefer_opus)));
    let writer = buffer.clone();
    std::thread::Builder::new()
        .name("zuno-yt-android".into())
        .spawn(move || writer.fill_from(reader))
        .map_err(|e| e.to_string())?;
    Ok(buffer)
}

#[cfg(not(target_os = "android"))]
fn stream(id: &str, prefer_opus: bool, clients: Option<&str>) -> Result<Arc<StreamBuffer>, String> {
    let size_file = std::env::temp_dir().join(format!("zuno-vlc-size-{id}-{}.txt", std::process::id()));
    let _ = std::fs::remove_file(&size_file);
    let mut command = ytdlp_command()?;
    if let Some(clients) = clients {
        command.arg("--extractor-args").arg(clients);
    }
    let mut child = command
        .args(["--no-part", "--no-simulate", "-f", format_selector(prefer_opus)])
        .arg("--print-to-file")
        .arg("%(filesize,filesize_approx)s")
        .arg(&size_file)
        .args(["-o", "-"])
        .arg(format!("https://music.youtube.com/watch?v={id}"))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("No se pudo iniciar yt-dlp: {e}"))?;

    let deadline = Instant::now() + Duration::from_secs(40);
    let size = loop {
        if let Some(size) = std::fs::read_to_string(&size_file).ok().and_then(|s| s.trim().parse::<f64>().ok()) {
            break size as u64;
        }
        if let Ok(Some(_)) = child.try_wait() {
            // Bytes, read leniently: on Windows yt-dlp writes in the console's code page, so a
            // "you’re" made a UTF-8 read fail and come back empty: the bot check went unseen
            // (no retry with other clients) and only "no entregó el audio" was shown.
            let mut raw = Vec::new();
            if let Some(mut err) = child.stderr.take() {
                let _ = err.read_to_end(&mut raw);
            }
            let stderr = String::from_utf8_lossy(&raw);
            let reason = stderr.lines().rev().find(|l| l.contains("ERROR")).unwrap_or("YouTube no entregó el audio");
            return Err(reason.trim_start_matches("ERROR: ").to_string());
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            return Err("YouTube tardó demasiado en responder".into());
        }
        std::thread::sleep(Duration::from_millis(40));
    };
    let _ = std::fs::remove_file(&size_file);

    let stdout = child.stdout.take().ok_or("yt-dlp sin salida")?;
    let buffer = StreamBuffer::new(size, Some(child), Some(cache_file(id, prefer_opus)));
    let writer = buffer.clone();
    std::thread::Builder::new()
        .name("zuno-ytdlp".into())
        .spawn(move || writer.fill_from(stdout))
        .map_err(|e| e.to_string())?;
    Ok(buffer)
}

// ---------------------------------------------------------------------------------------------
// Growing buffer read by VLC
// ---------------------------------------------------------------------------------------------

/// A song stopped arriving halfway: it will end early.
static STREAM_CUT: AtomicBool = AtomicBool::new(false);

/// Whether a song was cut short since the last time this was asked.
pub fn take_stream_cut() -> bool {
    STREAM_CUT.swap(false, Ordering::Relaxed)
}

pub struct StreamBuffer {
    size: u64,
    state: Mutex<Body>,
    ready: Condvar,
    cancelled: AtomicBool,
    child: Mutex<Option<Child>>,
    cache_to: Option<PathBuf>,
}

#[derive(Default)]
struct Body {
    bytes: Vec<u8>,
    done: bool,
}

impl StreamBuffer {
    fn new(size: u64, child: Option<Child>, cache_to: Option<PathBuf>) -> Arc<Self> {
        let initial = if size == u64::MAX { 256 * 1024 } else { size.min(16 << 20) as usize };
        Arc::new(Self {
            size,
            state: Mutex::new(Body { bytes: Vec::with_capacity(initial), done: false }),
            ready: Condvar::new(),
            cancelled: AtomicBool::new(false),
            child: Mutex::new(child),
            cache_to,
        })
    }

    /// What follows the head, through yt-dlp.
    #[cfg(not(target_os = "android"))]
    fn open_rest(&self, id: &str, itag: u32, prefer_opus: bool, served: &[u8]) -> Result<Box<dyn Read + Send>, String> {
        let mut last = String::new();
        for clients in [None, Some(FALLBACK_CLIENTS)] {
            let mut command = ytdlp_command()?;
            if let Some(clients) = clients {
                command.arg("--extractor-args").arg(clients);
            }
            let mut child = command
                .args(["--no-part", "-f", &format!("{itag}/{}", format_selector(prefer_opus)), "-o", "-"])
                .arg(format!("https://music.youtube.com/watch?v={id}"))
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| format!("No se pudo iniciar yt-dlp: {e}"))?;
            let mut stdout = child.stdout.take().ok_or("yt-dlp sin salida")?;
            // Where `cancel` finds it. It may have run while this one was starting.
            if let Some(mut old) = self.child.lock().ok().and_then(|mut slot| slot.replace(child)) {
                let _ = old.kill();
                let _ = old.wait();
            }
            if self.cancelled.load(Ordering::Relaxed) {
                self.cancel();
                return Err("cancelled".into());
            }
            match skip_served(&mut stdout, served) {
                Ok(()) => return Ok(Box::new(stdout)),
                Err(error) => last = error,
            }
        }
        Err(last)
    }

    /// What follows the head, through NewPipe's links.
    #[cfg(target_os = "android")]
    fn open_rest(&self, id: &str, itag: u32, prefer_opus: bool, served: &[u8]) -> Result<Box<dyn Read + Send>, String> {
        let agent: ureq::Agent = ureq::config::Config::builder()
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_global(Some(Duration::from_secs(90)))
            .build()
            .into();
        // The last bytes served are asked for again, to see that this is the same file.
        let from = served.len().saturating_sub(4096);
        let mut last = String::from("the rest is another file");
        for attempt in 0..3 {
            if self.cancelled.load(Ordering::Relaxed) {
                return Err("cancelled".into());
            }
            std::thread::sleep(Duration::from_millis(700 * attempt));
            let streams = match crate::android::resolve_youtube_audio(id, prefer_opus) {
                Ok(streams) => streams,
                Err(error) => {
                    last = error;
                    continue;
                }
            };
            for (user_agent, url) in streams.into_iter().filter(|(_, url)| url.contains(&format!("itag={itag}&")) || url.ends_with(&format!("itag={itag}"))) {
                match open_range(&agent, &url, &user_agent, from as u64, (from as u64 + RANGE_CHUNK).min(self.size) - 1) {
                    Ok((mut body, Some(total))) if total == self.size => {
                        let mut again = vec![0u8; served.len() - from];
                        if body.read_exact(&mut again).is_ok() && again == served[from..] {
                            let next = served.len() as u64;
                            return Ok(Box::new(RangeReader { agent, url, user_agent, next, total, current: Some(body) }));
                        }
                    }
                    Ok(_) => {}
                    Err(error) => last = error,
                }
            }
        }
        Err(last)
    }

    fn fill_from(&self, mut source: impl Read) {
        let mut chunk = vec![0u8; 64 * 1024];
        let mut read_failed = false;
        loop {
            if self.cancelled.load(Ordering::Relaxed) {
                break;
            }
            let read = match source.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => n,
                Err(error) => {
                    crate::engine::debug!("yt download failed: {error}");
                    read_failed = true;
                    break;
                }
            };
            let Ok(mut body) = self.state.lock() else { return };
            let before = body.bytes.len() >> 20;
            body.bytes.extend_from_slice(&chunk[..read]);
            if body.bytes.len() >> 20 != before {
                crate::engine::debug!("yt buffer {} MiB / {} MiB", body.bytes.len() >> 20, self.size >> 20);
            }
            drop(body);
            self.ready.notify_all();
        }
        if let Ok(mut body) = self.state.lock() {
            body.done = true;
            crate::engine::debug!("yt download finished: {} of {} bytes", body.bytes.len(), self.size);
        }
        self.ready.notify_all();
        if read_failed && !self.cancelled.load(Ordering::Relaxed) {
            STREAM_CUT.store(true, Ordering::Relaxed);
        }
        let finished = !read_failed
            && match self.child.lock().ok().and_then(|mut c| c.take()) {
                Some(mut child) => child.wait().is_ok_and(|status| status.success()),
                // No yt-dlp process to vouch for it (Android): the size the server announced is
                // the proof that nothing is missing.
                None => self.size == u64::MAX || self.state.lock().is_ok_and(|body| body.bytes.len() as u64 == self.size),
            };
        // Only a complete, cleanly finished download is worth keeping.
        if finished && !self.cancelled.load(Ordering::Relaxed) {
            if let (Some(path), Ok(body)) = (&self.cache_to, self.state.lock()) {
                if !body.bytes.is_empty() {
                    if let Some(dir) = path.parent() {
                        let _ = std::fs::create_dir_all(dir);
                    }
                    let tmp = path.with_extension("part");
                    if std::fs::write(&tmp, &body.bytes).is_ok() && std::fs::rename(&tmp, path).is_ok() {
                        drop(body);
                        prune_cache();
                    }
                }
            }
        }
    }

    /// The whole file once it has fully arrived (what a download saves).
    #[allow(dead_code)]
    pub fn complete_bytes(&self) -> Option<Vec<u8>> {
        let body = self.state.lock().ok()?;
        (body.done && !body.bytes.is_empty()).then(|| body.bytes.clone())
    }
}

impl RandomAccess for StreamBuffer {
    fn size(&self) -> u64 {
        self.size
    }

    fn read_at(&self, position: u64, buffer: &mut [u8]) -> Option<usize> {
        let mut body = self.state.lock().ok()?;
        loop {
            if self.cancelled.load(Ordering::Relaxed) {
                return None;
            }
            let available = body.bytes.len() as u64;
            if available > position {
                let n = buffer.len().min((available - position) as usize);
                buffer[..n].copy_from_slice(&body.bytes[position as usize..position as usize + n]);
                return Some(n);
            }
            // Finished (or the size was only approximate): that is the end of the file.
            if body.done || position >= self.size {
                return Some(0);
            }
            crate::engine::debug!("yt read waiting at {position} (have {available}, size {})", self.size);
            body = self.ready.wait_timeout(body, Duration::from_millis(200)).ok()?.0;
        }
    }

    fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
        if let Ok(mut child) = self.child.lock() {
            if let Some(child) = child.as_mut() {
                let _ = child.kill();
            }
        }
        self.ready.notify_all();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn lost_letters_match_the_real_name() {
        assert!(super::heals("DeB\u{fffd} TiRAR M\u{fffd}S FOToS", "DeBÍ TiRAR MáS FOToS"));
        assert!(!super::heals("DeB\u{fffd} TiRAR", "DeBÍ TiRAR MáS FOToS"));
        assert!(!super::heals("Caf\u{fffd}", "Cafe con leche"));
    }

    /// Repairs a copy of a damaged file: `KODA_FILE=<copy> cargo test --lib repairs_a -- --ignored`.
    #[test]
    #[ignore]
    fn repairs_a_damaged_file() {
        let path = std::path::PathBuf::from(std::env::var("KODA_FILE").unwrap());
        println!("before {:?}", crate::index::Song::read(&path));
        assert!(super::repair_tags(&path));
        let after = crate::index::Song::read(&path);
        println!("after {after:?}");
        assert!(!after.is_damaged());
    }

    /// Can RustyPipe get the audio when yt-dlp is bot-checked?
    /// `KODA_YT_ID=<id> cargo test --lib -- --ignored rustypipe_player --nocapture`
    #[test]
    #[ignore]
    fn rustypipe_player() {
        let id = std::env::var("KODA_YT_ID").unwrap();
        let yt = super::get().unwrap();
        let player = yt.runtime.block_on(yt.client.query().player(&id));
        match player {
            Ok(p) => {
                for a in p.audio_streams.iter().take(4) {
                    println!("{:?} {} kbps {} bytes", a.format, a.bitrate / 1000, a.size);
                }
                let best = p.audio_streams.iter().max_by_key(|a| a.bitrate).expect("no audio");
                let resp = ureq::get(&best.url).header("Range", "bytes=0-65535").call();
                println!("GET range -> {:?}", resp.map(|r| r.status()));
            }
            Err(e) => println!("player error: {e}"),
        }
    }

    /// The quick start joins into the same file yt-dlp gives:
    /// `KODA_IDS=a,b cargo test --lib quick_start -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn quick_start_gives_the_whole_file() {
        use crate::vlc::RandomAccess;
        for id in std::env::var("KODA_IDS").unwrap().split(',') {
            let started = std::time::Instant::now();
            let head = super::Head::open(id, true).expect("no head");
            let buffer = super::quick_open(id, true, head).unwrap();
            let mut byte = [0u8; 4096];
            assert!(buffer.read_at(0, &mut byte).unwrap() > 0);
            let first = started.elapsed();
            while !buffer.state.lock().unwrap().done {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            let bytes = buffer.complete_bytes().unwrap();
            println!("{id}: first byte {:.1}s, whole {:.1}s, {} of {} bytes", first.as_secs_f32(), started.elapsed().as_secs_f32(), bytes.len(), buffer.size());
            assert_eq!(bytes.len() as u64, buffer.size());
        }
    }

    #[test]
    fn the_rest_must_be_the_same_file() {
        let mut source: &[u8] = b"abcdef";
        assert!(super::skip_served(&mut source, b"abc").is_ok());
        assert_eq!(source, b"def");
        assert!(super::skip_served(&mut &b"abXdef"[..], b"abc").is_err());
        assert!(super::skip_served(&mut &b"ab"[..], b"abc").is_err());
    }

    /// Live network check: `cargo test -- --ignored youtube_live --nocapture`.
    #[test]
    #[ignore]
    fn youtube_live_search_and_play() {
        let (tx, rx) = std::sync::mpsc::channel();
        crate::online::search("Coldplay Adventure of a Lifetime".into(), move |r| tx.send(r.map(|f| f.tracks)).unwrap());
        let tracks = rx.recv().unwrap().expect("search failed");
        println!("first: {} - {} ({})", tracks[0].artist, tracks[0].title, tracks[0].id);
        for opus in [true, false] {
            let started = std::time::Instant::now();
            let stream = super::open(&tracks[0].id, opus).expect("yt-dlp failed");
            let vlc = crate::vlc::get().expect("vlc");
            let player = vlc.player(&crate::vlc::MediaSource::Stream(stream), true).expect("player");
            player.open(true, std::time::Duration::from_secs(30)).expect("VLC could not open the stream");
            println!("opus={opus}: ready to play in {:.1}s, length={}s", started.elapsed().as_secs_f32(), player.length_sec());
        }
    }
}

#[cfg(test)]
mod save_tests {
    /// `cargo test -- --ignored save_live --nocapture`: download, save as MP3 and Opus, read back.
    #[test]
    #[ignore]
    fn save_live_with_tags_and_cover() {
        use lofty::file::TaggedFileExt;
        use lofty::prelude::{Accessor, ItemKey};
        let (tx, rx) = std::sync::mpsc::channel();
        crate::online::search("Foster The People Sit Next to Me".into(), move |r| tx.send(r.map(|f| f.tracks)).unwrap());
        let track = rx.recv().unwrap().unwrap().remove(0);
        super::ensure_cached(&track.id, true).expect("cache");
        let dest = std::env::temp_dir().join("koda-save-test");
        let _ = std::fs::remove_dir_all(&dest);
        let meta = super::SaveMeta { title: track.title.clone(), artist: track.artist.clone(), album: track.album.clone(), cover_url: track.thumbnail.clone() };
        for format in [super::SaveFormat::Mp3, super::SaveFormat::Opus] {
            let path = super::save_from_cache(&track.id, true, &meta, &dest, format, std::time::Duration::ZERO).expect("save").expect("new file");
            let file = lofty::read_from_path(&path).expect("read back");
            let tag = file.primary_tag().expect("tag");
            println!(
                "{:?}: {} | title={:?} artist={:?} album={:?} album_artist={:?} year={:?} track={:?} genre={:?} pictures={} ({} bytes)",
                format,
                path.file_name().unwrap().to_string_lossy(),
                tag.title(),
                tag.artist(),
                tag.album(),
                tag.get_string(ItemKey::AlbumArtist),
                tag.get_string(ItemKey::Year),
                tag.track(),
                tag.genre(),
                tag.pictures().len(),
                tag.pictures().first().map_or(0, |p| p.data().len()),
            );
        }
    }
}
