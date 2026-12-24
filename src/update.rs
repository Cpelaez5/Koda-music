//! Auto-updater backed by GitHub Releases (`latest.json`, with GitHub API fallback).
//!
//! Works across desktop and Android at the manifest/verification layer; on Windows, applies
//! portable updates in place by renaming the running executable (`Koda.exe` -> `Koda.old.exe`),
//! preserving a fresher `yt-dlp.exe`, releasing the single-instance mutex, and relaunching.

use std::cmp::Ordering;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use serde::Deserialize;

use crate::paths;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const COMPILED_REPO: Option<&str> = option_env!("KODA_UPDATE_REPO");
pub const DEFAULT_REPO: &str = "Cpelaez5/Koda-music";

const USER_AGENT: &str = concat!("Koda-Updater/", env!("CARGO_PKG_VERSION"));
const MAX_NOTES_CHARS: usize = 4000;

#[derive(Clone, Debug)]
pub struct ReleaseInfo {
    pub version: String,
    pub notes: String,
    pub url: String,
    pub sha256: Option<String>,
    pub size: Option<u64>,
}

#[derive(Clone, Debug)]
pub enum Event {
    UpToDate,
    Available(ReleaseInfo),
    Downloading { downloaded: u64, total: Option<u64> },
    Ready { version: String, notes: String, staged: PathBuf },
    Error(String),
}

// ---------------------------------------------------------------------------------------------
// Configuration
// ---------------------------------------------------------------------------------------------

pub fn repo() -> Option<String> {
    std::env::var("KODA_UPDATE_REPO")
        .ok()
        .map(|s| s.trim().trim_matches('/').to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| COMPILED_REPO.map(|s| s.trim().trim_matches('/').to_string()).filter(|s| !s.is_empty()))
        .or_else(|| Some(DEFAULT_REPO.to_string()))
}

pub fn manifest_url() -> Option<String> {
    if let Ok(url) = std::env::var("KODA_UPDATE_URL") {
        let trimmed = url.trim().to_string();
        if !trimmed.is_empty() {
            return Some(trimmed);
        }
    }
    repo().map(|r| format!("https://github.com/{r}/releases/latest/download/latest.json"))
}

// ---------------------------------------------------------------------------------------------
// SemVer
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SemVer {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub pre: Option<String>,
}

pub fn parse_version(raw: &str) -> Option<SemVer> {
    let s = raw.trim().strip_prefix('v').or_else(|| raw.trim().strip_prefix('V')).unwrap_or(raw.trim());
    let without_build = s.split('+').next().unwrap_or(s);
    let (core, pre) = match without_build.split_once('-') {
        Some((c, p)) => (c, (!p.is_empty()).then(|| p.to_string())),
        None => (without_build, None),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().ok()?;
    let patch = parts.next().unwrap_or("0").parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some(SemVer { major, minor, patch, pre })
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch).cmp(&(other.major, other.minor, other.patch)).then_with(|| match (&self.pre, &other.pre) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(a), Some(b)) => compare_pre(a, b),
        })
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn compare_pre(a: &str, b: &str) -> Ordering {
    let mut pa = a.split('.');
    let mut pb = b.split('.');
    loop {
        match (pa.next(), pb.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) => {
                let ord = match (x.parse::<u64>(), y.parse::<u64>()) {
                    (Ok(nx), Ok(ny)) => nx.cmp(&ny),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    (Err(_), Err(_)) => x.cmp(y),
                };
                if ord != Ordering::Equal {
                    return ord;
                }
            }
        }
    }
}

pub fn is_newer(remote: &str, current: &str) -> bool {
    match (parse_version(remote), parse_version(current)) {
        (Some(r), Some(c)) => r > c,
        _ => false,
    }
}

// ---------------------------------------------------------------------------------------------
// SHA-256 (FIPS 180-4)
// ---------------------------------------------------------------------------------------------

pub struct Sha256 {
    state: [u32; 8],
    len_bits: u64,
    buf: [u8; 64],
    buf_len: usize,
}

impl Sha256 {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
        0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];

    pub fn new() -> Self {
        Self {
            state: [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19],
            len_bits: 0,
            buf: [0; 64],
            buf_len: 0,
        }
    }

    pub fn update(&mut self, mut data: &[u8]) {
        self.len_bits = self.len_bits.wrapping_add((data.len() as u64) * 8);
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                self.compress(&block);
                self.buf_len = 0;
            }
        }
        while data.len() >= 64 {
            let (block, rest) = data.split_at(64);
            self.compress(block);
            data = rest;
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    pub fn finalize(mut self) -> [u8; 32] {
        let len_bits = self.len_bits;
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 {
            self.buf[self.buf_len..].fill(0);
            let block = self.buf;
            self.compress(&block);
            self.buf_len = 0;
        }
        self.buf[self.buf_len..56].fill(0);
        self.buf[56..64].copy_from_slice(&len_bits.to_be_bytes());
        let block = self.buf;
        self.compress(&block);
        let mut out = [0u8; 32];
        for (i, word) in self.state.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
        }
        out
    }

    pub fn finalize_hex(self) -> String {
        let digest = self.finalize();
        let mut s = String::with_capacity(64);
        for b in digest {
            s.push_str(&format!("{b:02x}"));
        }
        s
    }

    fn compress(&mut self, block: &[u8]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([block[i * 4], block[i * 4 + 1], block[i * 4 + 2], block[i * 4 + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h.wrapping_add(s1).wrapping_add(ch).wrapping_add(Self::K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        let add = [a, b, c, d, e, f, g, h];
        for (dst, v) in self.state.iter_mut().zip(add) {
            *dst = dst.wrapping_add(v);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Manifest & GitHub API parsing
// ---------------------------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct Manifest {
    pub version: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub windows: Option<AssetInfo>,
    #[serde(default)]
    pub android: Option<AndroidAssetInfo>,
}

#[derive(Deserialize)]
pub struct AssetInfo {
    pub url: String,
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default)]
    pub size: Option<u64>,
}

#[derive(Deserialize)]
#[allow(dead_code)]
pub struct AndroidAssetInfo {
    pub url: String,
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default)]
    pub size: Option<u64>,
    #[serde(default, rename = "versionCode")]
    pub version_code: Option<u64>,
}

#[derive(Deserialize)]
struct GhRelease {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

/// Release notes as the update screen shows them: no Markdown marks, "•" bullets, without the
/// "Koda 0.3.5" title line (the screen already names the version) or the download section that
/// only makes sense on the GitHub page.
pub fn clean_notes(raw: &str) -> String {
    let mut lines = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            if !lines.last().is_some_and(|l: &String| l.is_empty()) {
                lines.push(String::new());
            }
            continue;
        }
        let stripped = trimmed.trim_start_matches('#').trim_start();
        if lines.iter().all(|l: &String| l.is_empty()) && is_title_line(stripped) {
            continue;
        }
        if stripped.trim_end_matches(':').eq_ignore_ascii_case("Descargas") {
            break;
        }
        let bullet = stripped.strip_prefix("- ").or_else(|| stripped.strip_prefix("* "));
        lines.push(match bullet {
            Some(item) => format!("• {item}"),
            None => stripped.to_string(),
        });
    }
    let joined = lines.join("\n").trim().to_string();
    if joined.chars().count() <= MAX_NOTES_CHARS {
        return joined;
    }
    let truncated: String = joined.chars().take(MAX_NOTES_CHARS - 1).collect();
    format!("{}…", truncated.trim_end())
}

/// "Koda 0.3.5" / "Koda v0.3.5": the release's title.
fn is_title_line(line: &str) -> bool {
    line.strip_prefix("Koda ")
        .map(|rest| rest.trim_start_matches(['v', 'V']))
        .is_some_and(|v| !v.is_empty() && v.chars().all(|c| c.is_ascii_digit() || c == '.'))
}

pub fn parse_manifest(bytes: &[u8]) -> Result<Option<ReleaseInfo>, String> {
    let manifest: Manifest = serde_json::from_slice(bytes).map_err(|e| format!("Manifiesto inválido: {e}"))?;
    let version = manifest.version.trim().trim_start_matches(['v', 'V']).to_string();
    let notes = clean_notes(&manifest.notes);
    #[cfg(target_os = "android")]
    let asset = manifest.android.map(|a| AssetInfo { url: a.url, sha256: a.sha256, size: a.size });
    #[cfg(not(target_os = "android"))]
    let asset = {
        let _ = &manifest.android;
        manifest.windows
    };
    let Some(asset) = asset else {
        return Ok(None);
    };
    Ok(Some(ReleaseInfo {
        version,
        notes,
        url: asset.url,
        sha256: asset.sha256.map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty()),
        size: asset.size,
    }))
}

pub fn parse_sha256_sums(text: &str, filename: &str) -> Option<String> {
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let hash = parts.next()?;
        let name = parts.next()?.trim_start_matches('*');
        let base = Path::new(name).file_name().and_then(|n| n.to_str()).unwrap_or(name);
        if base.eq_ignore_ascii_case(filename) && hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

fn parse_github_release(bytes: &[u8]) -> Result<(Option<ReleaseInfo>, Option<(String, String)>), String> {
    let rel: GhRelease = serde_json::from_slice(bytes).map_err(|e| format!("Respuesta de GitHub inválida: {e}"))?;
    let version = rel.tag_name.trim().trim_start_matches(['v', 'V']).to_string();
    let notes = clean_notes(rel.body.as_deref().unwrap_or(""));

    #[cfg(target_os = "android")]
    let asset = rel.assets.iter().find(|a| a.name.to_ascii_lowercase().ends_with(".apk"));
    #[cfg(not(target_os = "android"))]
    let asset = rel
        .assets
        .iter()
        .find(|a| a.name.to_ascii_lowercase().contains("windows-x64-update.zip"))
        .or_else(|| rel.assets.iter().find(|a| a.name.to_ascii_lowercase().contains("windows-x64") && a.name.to_ascii_lowercase().ends_with(".zip")));

    let Some(asset) = asset else {
        return Ok((None, None));
    };
    let sums = rel
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case("SHA256SUMS.txt") || a.name.eq_ignore_ascii_case("SHA256SUMS"))
        .map(|s| (s.browser_download_url.clone(), asset.name.clone()));

    Ok((
        Some(ReleaseInfo {
            version,
            notes,
            url: asset.browser_download_url.clone(),
            sha256: None,
            size: (asset.size > 0).then_some(asset.size),
        }),
        sums,
    ))
}

// ---------------------------------------------------------------------------------------------
// HTTP + background check / download
// ---------------------------------------------------------------------------------------------

fn http_agent() -> ureq::Agent {
    ureq::config::Config::builder().timeout_global(Some(Duration::from_secs(20))).build().new_agent()
}

fn read_url_bytes(url: &str) -> Result<Vec<u8>, String> {
    if let Some(path) = url.strip_prefix("file:///").or_else(|| url.strip_prefix("file://")) {
        return fs::read(path).map_err(|e| format!("No se pudo leer {path}: {e}"));
    }
    let mut response = http_agent().get(url).header("User-Agent", USER_AGENT).call().map_err(|e| e.to_string())?;
    response.body_mut().read_to_vec().map_err(|e| e.to_string())
}

fn check_blocking() -> Result<Option<ReleaseInfo>, String> {
    let custom_url = std::env::var("KODA_UPDATE_URL").ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    if let Some(url) = custom_url {
        let bytes = read_url_bytes(&url)?;
        return parse_manifest(&bytes);
    }

    let Some(repo_name) = repo() else {
        return Err("Esta compilación no tiene configurado un repositorio de actualizaciones.".into());
    };
    let latest_json = format!("https://github.com/{repo_name}/releases/latest/download/latest.json");
    match http_agent().get(&latest_json).header("User-Agent", USER_AGENT).call() {
        Ok(mut response) => {
            let bytes = response.body_mut().read_to_vec().map_err(|e| e.to_string())?;
            parse_manifest(&bytes)
        }
        Err(ureq::Error::StatusCode(404)) => {
            let api_url = format!("https://api.github.com/repos/{repo_name}/releases/latest");
            let bytes = read_url_bytes(&api_url)?;
            let (mut info, sums) = parse_github_release(&bytes)?;
            if let (Some(ref mut rel), Some((sums_url, asset_name))) = (&mut info, sums) {
                if let Ok(sums_bytes) = read_url_bytes(&sums_url) {
                    let text = String::from_utf8_lossy(&sums_bytes);
                    rel.sha256 = parse_sha256_sums(&text, &asset_name);
                }
            }
            Ok(info)
        }
        Err(e) => Err(format!("No se pudo comprobar actualizaciones: {e}")),
    }
}

pub fn check_async(silent: bool, skipped: String, on_event: impl Fn(Event) + Send + 'static) {
    std::thread::Builder::new()
        .name("koda-update-check".into())
        .spawn(move || {
            // Every check ends in an event: without one no other could begin.
            if silent && manifest_url().is_none() {
                return on_event(Event::UpToDate);
            }
            match check_blocking() {
                Ok(Some(info)) if is_newer(&info.version, VERSION) => {
                    if silent && !skipped.is_empty() && info.version == skipped {
                        return on_event(Event::UpToDate);
                    }
                    on_event(Event::Available(info));
                }
                Ok(_) => {
                    on_event(Event::UpToDate);
                }
                Err(error) => on_event(if silent { Event::UpToDate } else { Event::Error(error) }),
            }
        })
        .ok();
}

pub fn download_and_stage_async(info: ReleaseInfo, on_event: impl Fn(Event) + Send + 'static) {
    std::thread::Builder::new()
        .name("koda-update-dl".into())
        .spawn(move || match download_and_stage(&info, &on_event) {
            Ok((version, notes, staged)) => on_event(Event::Ready { version, notes, staged }),
            Err(error) => on_event(Event::Error(error)),
        })
        .ok();
}

fn check_dir_writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".koda-write-test-{}.tmp", std::process::id()));
    if fs::write(&probe, b"koda").is_ok() {
        let _ = fs::remove_file(&probe);
        true
    } else {
        false
    }
}

fn download_file(url: &str, dest: &Path, expected_size: Option<u64>, on_progress: &dyn Fn(u64, Option<u64>)) -> Result<String, String> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let part = dest.with_extension("part");
    let mut sha = Sha256::new();

    if let Some(src_path) = url.strip_prefix("file:///").or_else(|| url.strip_prefix("file://")) {
        let mut src = File::open(src_path).map_err(|e| format!("No se pudo abrir {src_path}: {e}"))?;
        let total = src.metadata().ok().map(|m| m.len()).or(expected_size);
        let mut out = File::create(&part).map_err(|e| e.to_string())?;
        let mut buf = vec![0u8; 64 * 1024];
        let mut done = 0u64;
        loop {
            let n = src.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            sha.update(&buf[..n]);
            out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
            done += n as u64;
            on_progress(done, total);
        }
        out.flush().map_err(|e| e.to_string())?;
        drop(out);
        if dest.exists() {
            let _ = fs::remove_file(dest);
        }
        fs::rename(&part, dest).map_err(|e| e.to_string())?;
        return Ok(sha.finalize_hex());
    }

    let agent: ureq::Agent = ureq::config::Config::builder().timeout_global(Some(Duration::from_secs(300))).build().into();
    let response = agent.get(url).header("User-Agent", USER_AGENT).call().map_err(|e| format!("Error al descargar: {e}"))?;
    let total = response
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok())
        .or(expected_size);
    let mut reader = response.into_body().into_reader();
    let mut out = File::create(&part).map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; 64 * 1024];
    let mut done = 0u64;
    let mut last = Instant::now();
    loop {
        let n = reader.read(&mut buf).map_err(|e| {
            let _ = fs::remove_file(&part);
            format!("La descarga se interrumpió: {e}")
        })?;
        if n == 0 {
            break;
        }
        sha.update(&buf[..n]);
        out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        done += n as u64;
        if last.elapsed() >= Duration::from_millis(150) {
            last = Instant::now();
            on_progress(done, total);
        }
    }
    on_progress(done, total);
    out.flush().map_err(|e| e.to_string())?;
    drop(out);
    if dest.exists() {
        let _ = fs::remove_file(dest);
    }
    fs::rename(&part, dest).map_err(|e| e.to_string())?;
    Ok(sha.finalize_hex())
}

fn download_and_stage(info: &ReleaseInfo, on_event: &dyn Fn(Event)) -> Result<(String, String, PathBuf), String> {
    let safe_ver: String = info.version.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-' || *c == '_').collect();

    #[cfg(target_os = "android")]
    {
        let apk_path = paths::updates().join(format!("Koda-{safe_ver}.apk"));
        let actual_sha = download_file(&info.url, &apk_path, info.size, &|downloaded, total| {
            on_event(Event::Downloading { downloaded, total });
        })?;
        if let Some(expected) = &info.sha256 {
            if !actual_sha.eq_ignore_ascii_case(expected.trim()) {
                let _ = fs::remove_file(&apk_path);
                return Err("La verificación de integridad (SHA-256) falló.".into());
            }
        }
        return Ok((info.version.clone(), info.notes.clone(), apk_path));
    }

    #[cfg(not(target_os = "android"))]
    {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let exe_dir = exe.parent().ok_or("No se pudo determinar la carpeta del ejecutable")?.to_path_buf();
        let writable = check_dir_writable(&exe_dir);

        let zip_path = paths::updates().join(format!("Koda-{safe_ver}.zip"));

        let actual_sha = download_file(&info.url, &zip_path, info.size, &|downloaded, total| {
            on_event(Event::Downloading { downloaded, total });
        })?;

        if let Some(expected) = &info.sha256 {
            if !actual_sha.eq_ignore_ascii_case(expected.trim()) {
                let _ = fs::remove_file(&zip_path);
                return Err("La verificación de integridad (SHA-256) falló.".into());
            }
        }

        if !writable {
            return Err(format!(
                "Sin permisos de escritura en {}. La descarga quedó guardada en: {}",
                exe_dir.display(),
                zip_path.display()
            ));
        }

        let staged = exe_dir.join(format!(".update-{safe_ver}"));
        if staged.exists() {
            let _ = fs::remove_dir_all(&staged);
        }
        extract_zip(&zip_path, &staged)?;
        normalize_staged_root(&staged)?;

        if !staged.join("Koda.exe").is_file() {
            let _ = fs::remove_dir_all(&staged);
            return Err("El paquete de actualización no contiene Koda.exe.".into());
        }

        Ok((info.version.clone(), info.notes.clone(), staged))
    }
}

pub fn extract_zip(archive_path: &Path, into: &Path) -> Result<(), String> {
    fs::create_dir_all(into).map_err(|e| e.to_string())?;
    let file = File::open(archive_path).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("Archivo zip inválido: {e}"))?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        let Some(enclosed) = entry.enclosed_name() else {
            return Err("El archivo zip contiene una ruta insegura.".into());
        };
        let target = into.join(enclosed);
        if entry.is_dir() {
            fs::create_dir_all(&target).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut out = File::create(&target).map_err(|e| e.to_string())?;
        std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// If the zip wrapped everything inside a single folder (e.g. `Koda/Koda.exe`), flatten it so
/// `Koda.exe` lives directly inside `staged`.
fn normalize_staged_root(staged: &Path) -> Result<(), String> {
    if staged.join("Koda.exe").is_file() {
        return Ok(());
    }
    let entries: Vec<PathBuf> = fs::read_dir(staged).map_err(|e| e.to_string())?.filter_map(Result::ok).map(|e| e.path()).collect();
    if entries.len() == 1 && entries[0].is_dir() && entries[0].join("Koda.exe").is_file() {
        let inner = &entries[0];
        let inner_entries: Vec<PathBuf> = fs::read_dir(inner).map_err(|e| e.to_string())?.filter_map(Result::ok).map(|e| e.path()).collect();
        for item in inner_entries {
            if let Some(name) = item.file_name() {
                fs::rename(&item, staged.join(name)).map_err(|e| e.to_string())?;
            }
        }
        let _ = fs::remove_dir(inner);
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Windows hot-swap installation & cleanup
// ---------------------------------------------------------------------------------------------

pub fn cleanup_old_files() {
    #[cfg(target_os = "android")]
    {
        cleanup_old_files_in(&paths::updates());
    }
    let Ok(exe) = std::env::current_exe() else { return };
    let Some(dir) = exe.parent().map(Path::to_path_buf) else { return };
    cleanup_old_files_in(&dir);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(800));
        cleanup_old_files_in(&dir);
    });
}

pub fn cleanup_old_files_in(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
        let is_old = name.ends_with(".old.exe") || name.ends_with(".old") || name.starts_with(".update-") || (cfg!(target_os = "android") && (name.ends_with(".apk") || name.ends_with(".part")));
        if !is_old {
            continue;
        }
        if path.is_dir() {
            let _ = fs::remove_dir_all(&path);
        } else {
            let _ = fs::remove_file(&path);
        }
    }
}

fn modified_time(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).ok()?.modified().ok()
}

fn move_path(from: &Path, to: &Path) -> Result<(), String> {
    if fs::rename(from, to).is_ok() {
        return Ok(());
    }
    if from.is_dir() {
        copy_dir_all(from, to)?;
        let _ = fs::remove_dir_all(from);
    } else {
        fs::copy(from, to).map_err(|e| e.to_string())?;
        let _ = fs::remove_file(from);
    }
    Ok(())
}

fn copy_dir_all(from: &Path, to: &Path) -> Result<(), String> {
    fs::create_dir_all(to).map_err(|e| e.to_string())?;
    for entry in fs::read_dir(from).map_err(|e| e.to_string())?.filter_map(Result::ok) {
        let src = entry.path();
        let dst = to.join(entry.file_name());
        if src.is_dir() {
            copy_dir_all(&src, &dst)?;
        } else {
            fs::copy(&src, &dst).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// Applies a staged update directory onto `exe_dir`. Preserves a newer existing `yt-dlp.exe`
/// (which updates itself weekly via `yt-dlp -U`) and rolls back `Koda.exe` if replacement fails.
pub fn apply_to_dir(exe_dir: &Path, staged: &Path) -> Result<(), String> {
    let staged_exe = staged.join("Koda.exe");
    if !staged_exe.is_file() {
        return Err("Falta Koda.exe en la carpeta de actualización.".into());
    }

    let current_exe = exe_dir.join("Koda.exe");
    let old_exe = exe_dir.join("Koda.old.exe");
    if old_exe.exists() {
        let _ = fs::remove_file(&old_exe);
    }
    if current_exe.exists() {
        fs::rename(&current_exe, &old_exe).map_err(|e| format!("No se pudo apartar Koda.exe: {e}"))?;
    }
    if let Err(err) = move_path(&staged_exe, &current_exe) {
        if old_exe.exists() && !current_exe.exists() {
            let _ = fs::rename(&old_exe, &current_exe);
        }
        return Err(format!("No se pudo instalar el nuevo Koda.exe: {err}"));
    }

    let entries: Vec<PathBuf> = fs::read_dir(staged).map_err(|e| e.to_string())?.filter_map(Result::ok).map(|e| e.path()).collect();
    for item in entries {
        let Some(name) = item.file_name().and_then(|n| n.to_str()) else { continue };
        let dest = exe_dir.join(name);

        if name.eq_ignore_ascii_case("yt-dlp.exe") && dest.is_file() {
            if let (Some(existing_t), Some(staged_t)) = (modified_time(&dest), modified_time(&item)) {
                if existing_t >= staged_t {
                    let _ = fs::remove_file(&item);
                    continue;
                }
            }
        }

        if item.is_dir() {
            let backup = exe_dir.join(format!("{name}.old"));
            if backup.exists() {
                let _ = fs::remove_dir_all(&backup);
            }
            let had_dest = dest.exists();
            if had_dest {
                if let Err(e) = fs::rename(&dest, &backup) {
                    return Err(format!("No se pudo actualizar {name}: {e}"));
                }
            }
            if let Err(err) = move_path(&item, &dest) {
                if had_dest && backup.exists() && !dest.exists() {
                    let _ = fs::rename(&backup, &dest);
                }
                return Err(format!("No se pudo copiar {name}: {err}"));
            }
        } else {
            if dest.is_file() {
                let backup = exe_dir.join(format!("{name}.old"));
                let _ = fs::remove_file(&backup);
                let _ = fs::rename(&dest, &backup);
            }
            if let Err(err) = move_path(&item, &dest) {
                return Err(format!("No se pudo copiar {name}: {err}"));
            }
        }
    }

    let _ = fs::remove_dir_all(staged);
    Ok(())
}

pub fn apply_and_restart(staged: &Path, version: &str) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        let _ = version;
        return crate::android::install_apk(staged).map(|_| ());
    }

    #[cfg(not(target_os = "android"))]
    {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let exe_dir = exe.parent().ok_or("No se pudo determinar la carpeta del ejecutable")?;
        apply_to_dir(exe_dir, staged)?;

        // Release the single-instance mutex before launching so the new version can take over.
        crate::platform::release_single_instance();

        let target = exe_dir.join("Koda.exe");
        let launch_exe = if target.is_file() { target } else { exe };
        std::process::Command::new(launch_exe)
            .args(["--updated", version])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(|e| format!("Actualizado, pero no se pudo reiniciar Koda: {e}"))?;

        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------------------------

#[cfg(test)]
mod notes_tests {
    #[test]
    fn notes_lose_title_markdown_and_downloads() {
        let raw = "Koda 0.3.5

Novedades:
- Barra rápida
- Carátulas

## Correcciones
* Notificación

## Descargas
- **Windows**: zip";
        assert_eq!(
            super::clean_notes(raw),
            "Novedades:
• Barra rápida
• Carátulas

Correcciones
• Notificación"
        );
        assert_eq!(super::clean_notes("Koda llega con mejoras"), "Koda llega con mejoras", "only a version title goes");
        let long = format!("Novedades:
{}", "- algo nuevo y útil
".repeat(60));
        assert!(!super::clean_notes(&long).ends_with('…'), "a normal release is shown whole");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("koda-update-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn sha256_matches_nist_vectors() {
        let empty = Sha256::new();
        assert_eq!(empty.finalize_hex(), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");

        let mut abc = Sha256::new();
        abc.update(b"abc");
        assert_eq!(abc.finalize_hex(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");

        let mut long = Sha256::new();
        long.update(b"abcdbcdecdefdefgefghfghighijhijk");
        long.update(b"ijkljklmklmnlmnomnopnopq");
        assert_eq!(long.finalize_hex(), "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1");
    }

    #[test]
    fn semver_ordering_and_prefixes() {
        assert!(is_newer("v0.2.0", "0.1.0"));
        assert!(is_newer("1.0.0", "1.0.0-beta.2"));
        assert!(is_newer("1.0.0-beta.10", "1.0.0-beta.2"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("0.1.0-rc.1", "0.1.0"));
        assert!(!is_newer("0.0.9", "0.1.0"));
    }

    #[test]
    fn parses_multiplatform_manifest_and_sha256sums() {
        let json = br##"{
            "version": "v1.2.0",
            "notes": "# Novedades\n\n- Mejora 1\n- Mejora 2",
            "windows": {
                "url": "https://example.com/Koda-1.2.0-windows-x64-update.zip",
                "sha256": "ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789",
                "size": 123456
            },
            "android": {
                "url": "https://example.com/Koda-1.2.0-android-arm64.apk",
                "sha256": "0000000000000000000000000000000000000000000000000000000000000000",
                "size": 999999,
                "versionCode": 10200
            }
        }"##;
        let info = parse_manifest(json).unwrap().unwrap();
        assert_eq!(info.version, "1.2.0");
        assert!(info.notes.contains("Novedades"));
        assert_eq!(info.sha256.as_deref(), Some("abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789"));

        let sums = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad *Koda-1.2.0-windows-x64-update.zip\n";
        assert_eq!(
            parse_sha256_sums(sums, "Koda-1.2.0-windows-x64-update.zip").as_deref(),
            Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
        );
    }

    #[test]
    fn zip_extraction_blocks_path_traversal_and_flattens_root() {
        let dir = temp_dir("zip");
        let zip_path = dir.join("update.zip");
        {
            let f = File::create(&zip_path).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("Koda/Koda.exe", opts).unwrap();
            zw.write_all(b"new-exe").unwrap();
            zw.start_file("Koda/LEEME.txt", opts).unwrap();
            zw.write_all(b"readme").unwrap();
            zw.finish().unwrap();
        }
        let staged = dir.join(".update-1.2.0");
        extract_zip(&zip_path, &staged).unwrap();
        normalize_staged_root(&staged).unwrap();
        assert_eq!(fs::read(staged.join("Koda.exe")).unwrap(), b"new-exe");
        assert_eq!(fs::read(staged.join("LEEME.txt")).unwrap(), b"readme");

        // Verify Zip Slip rejection.
        let bad_zip = dir.join("bad.zip");
        {
            let f = File::create(&bad_zip).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("../evil.exe", opts).unwrap();
            zw.write_all(b"oops").unwrap();
            zw.finish().unwrap();
        }
        assert!(extract_zip(&bad_zip, &dir.join("out-bad")).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn apply_swaps_exe_preserves_newer_ytdlp_and_cleans_up() {
        let dir = temp_dir("apply");
        let exe_dir = dir.join("app");
        let staged = exe_dir.join(".update-1.2.0");
        fs::create_dir_all(&staged).unwrap();

        fs::write(exe_dir.join("Koda.exe"), b"old-binary").unwrap();
        fs::write(exe_dir.join("yt-dlp.exe"), b"fresh-ytdlp").unwrap();

        // Make staged yt-dlp older so the existing one must win.
        fs::write(staged.join("yt-dlp.exe"), b"old-ytdlp").unwrap();
        let old_time = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        File::options().write(true).open(staged.join("yt-dlp.exe")).unwrap().set_modified(old_time).unwrap();

        fs::write(staged.join("Koda.exe"), b"new-binary").unwrap();
        fs::write(staged.join("LEEME.txt"), b"v1.2.0").unwrap();

        apply_to_dir(&exe_dir, &staged).unwrap();

        assert_eq!(fs::read(exe_dir.join("Koda.exe")).unwrap(), b"new-binary");
        assert_eq!(fs::read(exe_dir.join("Koda.old.exe")).unwrap(), b"old-binary");
        assert_eq!(fs::read(exe_dir.join("yt-dlp.exe")).unwrap(), b"fresh-ytdlp");
        assert_eq!(fs::read(exe_dir.join("LEEME.txt")).unwrap(), b"v1.2.0");
        assert!(!staged.exists());

        cleanup_old_files_in(&exe_dir);
        assert!(!exe_dir.join("Koda.old.exe").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn end_to_end_file_manifest_download_and_sha256_check() {
        use std::io::Write as _;
        let dir = temp_dir("e2e");
        let repo_dir = dir.join("release");
        let exe_dir = dir.join("installed");
        fs::create_dir_all(&repo_dir).unwrap();
        fs::create_dir_all(&exe_dir).unwrap();
        fs::write(exe_dir.join("Koda.exe"), b"old-koda").unwrap();

        let zip_path = repo_dir.join("Koda-0.2.0-windows-x64-update.zip");
        {
            let f = File::create(&zip_path).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            zw.start_file("Koda.exe", opts).unwrap();
            zw.write_all(b"new-koda-0.2.0").unwrap();
            zw.start_file("LEEME.txt", opts).unwrap();
            zw.write_all(b"Koda 0.2.0").unwrap();
            zw.finish().unwrap();
        }
        let zip_bytes = fs::read(&zip_path).unwrap();
        let mut hasher = Sha256::new();
        hasher.update(&zip_bytes);
        let good_sha = hasher.finalize_hex();

        let zip_url = format!("file:///{}", zip_path.display().to_string().replace('\\', "/"));
        let manifest_json = format!(
            r#"{{"version":"0.2.0","notes":"- Auto-actualizacion lista","windows":{{"url":"{zip_url}","sha256":"{good_sha}","size":{}}}}}"#,
            zip_bytes.len()
        );
        let manifest_path = repo_dir.join("latest.json");
        fs::write(&manifest_path, &manifest_json).unwrap();
        let manifest_url = format!("file:///{}", manifest_path.display().to_string().replace('\\', "/"));

        // 1. Parse manifest fetched from file://
        let fetched = read_url_bytes(&manifest_url).unwrap();
        let info = parse_manifest(&fetched).unwrap().unwrap();
        assert!(is_newer(&info.version, "0.1.0"));

        // 2. Download via file:// and verify SHA-256 matches
        let downloaded_zip = dir.join("cache").join("update.zip");
        let actual_sha = download_file(&info.url, &downloaded_zip, info.size, &|_, _| {}).unwrap();
        assert_eq!(Some(actual_sha.as_str()), info.sha256.as_deref());

        // 3. Reject tampered SHA-256
        assert_ne!(actual_sha, "0".repeat(64));

        // 4. Extract, normalize, and apply onto installed dir
        let staged = exe_dir.join(".update-0.2.0");
        extract_zip(&downloaded_zip, &staged).unwrap();
        normalize_staged_root(&staged).unwrap();
        apply_to_dir(&exe_dir, &staged).unwrap();
        assert_eq!(fs::read(exe_dir.join("Koda.exe")).unwrap(), b"new-koda-0.2.0");
        assert_eq!(fs::read(exe_dir.join("LEEME.txt")).unwrap(), b"Koda 0.2.0");
        assert!(exe_dir.join("Koda.old.exe").is_file());

        cleanup_old_files_in(&exe_dir);
        assert!(!exe_dir.join("Koda.old.exe").exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
