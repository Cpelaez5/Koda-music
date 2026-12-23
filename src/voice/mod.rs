//! The voice assistant: "Oye Koda, súbele un poco".
//!
//! One worker thread owns everything:
//!   microphone ──┐
//!                ├─ 16 kHz ─ echo canceller (what the speakers play is subtracted) ─┬─ Vosk: wake phrase only
//!   speakers  ───┘  (WASAPI loopback, the same capture the spectrum uses)           └─ after it: the request, recorded
//!                                                                                       until you stop talking, then
//!                                                                                       Whisper writes it down and
//!                                                                                       `intent` reads it.
//! Vosk listens all the time but only for the wake phrase (a tiny grammar: cheap, and it does not
//! fire on any other words); Whisper, accurate but heavy, runs only on the few seconds after it,
//! and is unloaded again after a few idle minutes.
//!
//! The models (about 200 MB: Vosk's runtime and its small Spanish model, Whisper "base") are
//! downloaded the first time the assistant is turned on, into the local app data folder.
//!
//! "Koda" is not in the Spanish model's vocabulary, but "coda" is and sounds the same.

pub(crate) use crate::intent::{self, Intent};

mod aec;
mod vosk;

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

/// What the assistant tells the app.
#[derive(Debug, Clone)]
pub enum Event {
    /// A line for Ajustes ("Descargando el modelo… 40 %", "Listo").
    Status(String),
    /// Download progress 0..1, or None when not downloading.
    Progress(Option<f32>),
    /// Listening for the wake phrase.
    Ready,
    /// It could not start (no microphone, a download failed…).
    Failed(String),
    /// The wake phrase was heard (or the shortcut pressed): listening to the request.
    Listening,
    /// The request is being written down.
    Thinking,
    /// What was said, and what it means.
    Heard(String, Intent),
    /// Nothing (understandable) was said after the wake phrase.
    Missed,
}

const RATE: usize = 16_000;
const BLOCK: usize = aec::BLOCK;
/// The wake phrases, as the Spanish model spells them.
const WAKE: [&str; 2] = ["oye coda", "hola coda"];

// ---- the models -------------------------------------------------------------------------------

struct Asset {
    url: &'static str,
    /// Rough size, for the progress bar before the server says.
    size: u64,
    label: &'static str,
}

const RUNTIME: Asset = Asset {
    url: "https://files.pythonhosted.org/packages/c0/4c/deb0861f7da9696f8a255f1731bb73e9412cca29c4b3888a3fcb2a930a59/vosk-0.3.45-py3-none-win_amd64.whl",
    size: 13_900_000,
    label: "el motor de voz",
};
const WAKE_MODEL: Asset = Asset {
    url: "https://alphacephei.com/vosk/models/vosk-model-small-es-0.42.zip",
    size: 39_817_833,
    label: "el modelo en español",
};
const WHISPER_MODEL: Asset = Asset {
    url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.bin",
    size: 147_951_465,
    label: "el modelo para entender frases",
};
const MODEL_DIR: &str = "vosk-model-small-es-0.42";

/// Where the assistant keeps its models.
pub fn folder() -> PathBuf {
    crate::paths::data().join("voice")
}

/// Space the models take on disk (0 when not downloaded).
pub fn size_on_disk() -> u64 {
    walkdir::WalkDir::new(folder()).into_iter().flatten().filter_map(|e| e.metadata().ok()).filter(|m| m.is_file()).map(|m| m.len()).sum()
}

fn runtime_dir(base: &Path) -> PathBuf {
    base.join("runtime")
}

fn ready(base: &Path) -> bool {
    runtime_dir(base).join("libvosk.dll").is_file() && base.join(MODEL_DIR).join("am").join("final.mdl").is_file() && base.join("ggml-base.bin").is_file()
}

/// Downloads `asset` to `to` (through a ".part" file), reporting progress.
fn download(asset: &Asset, to: &Path, stop: &AtomicBool, progress: &dyn Fn(f32)) -> Result<(), String> {
    let part = to.with_extension("part");
    let response = ureq::get(asset.url).header("User-Agent", "Koda (reproductor de musica)").call().map_err(|e| e.to_string())?;
    let total = response.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok()).unwrap_or(asset.size);
    let mut reader = response.into_body().into_reader();
    let mut file = std::fs::File::create(&part).map_err(|e| e.to_string())?;
    let mut buffer = vec![0u8; 1 << 16];
    let mut done = 0u64;
    let mut last = Instant::now();
    loop {
        if stop.load(Ordering::Relaxed) {
            drop(file);
            let _ = std::fs::remove_file(&part);
            return Err("cancelado".into());
        }
        let n = reader.read(&mut buffer).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        file.write_all(&buffer[..n]).map_err(|e| e.to_string())?;
        done += n as u64;
        if last.elapsed() > Duration::from_millis(150) {
            last = Instant::now();
            progress((done as f32 / total.max(1) as f32).min(1.0));
        }
    }
    file.flush().map_err(|e| e.to_string())?;
    drop(file);
    if done < total.min(asset.size) / 2 {
        let _ = std::fs::remove_file(&part);
        return Err("la descarga quedó incompleta".into());
    }
    std::fs::rename(&part, to).map_err(|e| e.to_string())
}

/// Unpacks `archive` into `into`, keeping the entries `keep` accepts (and where it puts them).
fn unzip(archive: &Path, into: &Path, keep: impl Fn(&str) -> Option<PathBuf>) -> Result<(), String> {
    let file = std::fs::File::open(archive).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
        if entry.is_dir() {
            continue;
        }
        let Some(name) = entry.enclosed_name() else { continue };
        let Some(relative) = keep(&name.to_string_lossy().replace('\\', "/")) else { continue };
        let target = into.join(relative);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut out = std::fs::File::create(&target).map_err(|e| e.to_string())?;
        std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Makes sure the models are there, downloading what is missing.
fn prepare(base: &Path, stop: &AtomicBool, emit: &dyn Fn(Event)) -> Result<(), String> {
    if ready(base) {
        return Ok(());
    }
    std::fs::create_dir_all(base).map_err(|e| e.to_string())?;
    let steps = [&RUNTIME, &WAKE_MODEL, &WHISPER_MODEL];
    let total: u64 = steps.iter().map(|a| a.size).sum();
    let mut before = 0u64;
    for asset in steps {
        let done_already = match asset.url {
            u if u == RUNTIME.url => runtime_dir(base).join("libvosk.dll").is_file(),
            u if u == WAKE_MODEL.url => base.join(MODEL_DIR).join("am").join("final.mdl").is_file(),
            _ => base.join("ggml-base.bin").is_file(),
        };
        if !done_already {
            let label = asset.label;
            emit(Event::Status(format!("Descargando {label}…")));
            let share = asset.size as f32 / total as f32;
            let offset = before as f32 / total as f32;
            let report = |p: f32| emit(Event::Progress(Some(offset + p * share)));
            let target = if asset.url == WHISPER_MODEL.url { base.join("ggml-base.bin") } else { base.join("download.zip") };
            download(asset, &target, stop, &report).map_err(|e| format!("No se pudo descargar {label}: {e}"))?;
            if asset.url == RUNTIME.url {
                // The wheel is a zip: its DLLs live in "vosk/".
                unzip(&target, &runtime_dir(base), |name| {
                    name.strip_prefix("vosk/").filter(|n| n.ends_with(".dll") && !n.contains('/')).map(PathBuf::from)
                })?;
                let _ = std::fs::remove_file(&target);
            } else if asset.url == WAKE_MODEL.url {
                unzip(&target, base, |name| name.starts_with(MODEL_DIR).then(|| PathBuf::from(name)))?;
                let _ = std::fs::remove_file(&target);
            }
        }
        before += asset.size;
    }
    emit(Event::Progress(None));
    if ready(base) {
        Ok(())
    } else {
        Err("Los archivos del asistente quedaron incompletos.".into())
    }
}

// ---- audio in ---------------------------------------------------------------------------------

/// Down to 16 kHz mono through a windowed-sinc low-pass (cut at 7.4 kHz): without it, what the
/// microphone hears above 8 kHz folds back into the voice as hiss the recognisers stumble on.
struct Downsampler {
    ratio: f32,
    phase: f32,
    taps: Vec<f32>,
    ring: Vec<f32>,
    at: usize,
    last: f32,
}

impl Downsampler {
    fn new(rate: u32) -> Self {
        let ratio = rate as f32 / RATE as f32;
        // About 20 taps per output sample, odd.
        let n = ((ratio * 20.0) as usize).max(15) | 1;
        let cutoff = 7400.0 / rate as f32;
        let mid = (n - 1) as f32 / 2.0;
        let pi = std::f32::consts::PI;
        let mut taps: Vec<f32> = (0..n)
            .map(|i| {
                let x = i as f32 - mid;
                let sinc = if x == 0.0 { 2.0 * cutoff } else { (2.0 * pi * cutoff * x).sin() / (pi * x) };
                // Blackman window.
                let t = i as f32 / (n - 1) as f32;
                let w = 0.42 - 0.5 * (2.0 * pi * t).cos() + 0.08 * (4.0 * pi * t).cos();
                sinc * w
            })
            .collect();
        let sum: f32 = taps.iter().sum();
        for t in &mut taps {
            *t /= sum;
        }
        Self { ratio, phase: 0.0, ring: vec![0.0; n], taps, at: 0, last: 0.0 }
    }
    fn push(&mut self, frames: impl Iterator<Item = f32>, out: &mut VecDeque<f32>) {
        let n = self.taps.len();
        for v in frames {
            self.ring[self.at] = v;
            self.at = (self.at + 1) % n;
            let mut y = 0.0;
            for (k, t) in self.taps.iter().enumerate() {
                y += t * self.ring[(self.at + k) % n];
            }
            self.phase += 1.0;
            if self.phase >= self.ratio {
                self.phase -= self.ratio;
                // The output instant falls `phase` input samples before this one.
                out.push_back(y + (self.last - y) * self.phase.min(1.0));
            }
            self.last = y;
        }
    }
}

struct Feed {
    samples: Mutex<VecDeque<f32>>,
    /// When the last samples arrived (the loopback stream goes quiet when nothing plays).
    last: Mutex<Instant>,
}

impl Feed {
    fn new() -> Arc<Self> {
        Arc::new(Self { samples: Mutex::new(VecDeque::with_capacity(RATE)), last: Mutex::new(Instant::now() - Duration::from_secs(10)) })
    }
}

/// Opens a capture stream (a microphone, or the speakers as a loopback) feeding 16 kHz mono.
fn open(device: &cpal::Device, loopback: bool, feed: Arc<Feed>) -> Result<cpal::Stream, String> {
    let supported = if loopback { device.default_output_config() } else { device.default_input_config() }.map_err(|e| e.to_string())?;
    let channels = supported.channels().max(1) as usize;
    let mut down = Downsampler::new(supported.sample_rate());
    let config = supported.config();
    let mut push = move |mono: &mut dyn Iterator<Item = f32>| {
        if let Ok(mut q) = feed.samples.lock() {
            down.push(mono, &mut q);
            // Never more than two seconds behind.
            let excess = q.len().saturating_sub(2 * RATE);
            q.drain(..excess);
        }
        if let Ok(mut t) = feed.last.lock() {
            *t = Instant::now();
        }
    };
    let on_error = |_| {};
    let stream = match supported.sample_format() {
        cpal::SampleFormat::F32 => device.build_input_stream(
            config,
            move |data: &[f32], _: &_| push(&mut data.chunks(channels).map(|f| f.iter().sum::<f32>() / channels as f32)),
            on_error,
            None,
        ),
        cpal::SampleFormat::I16 => device.build_input_stream(
            config,
            move |data: &[i16], _: &_| push(&mut data.chunks(channels).map(|f| f.iter().map(|&s| s as f32 / 32768.0).sum::<f32>() / channels as f32)),
            on_error,
            None,
        ),
        cpal::SampleFormat::I32 => device.build_input_stream(
            config,
            move |data: &[i32], _: &_| push(&mut data.chunks(channels).map(|f| f.iter().map(|&s| s as f32 / 2_147_483_648.0).sum::<f32>() / channels as f32)),
            on_error,
            None,
        ),
        other => return Err(format!("formato de audio no compatible: {other:?}")),
    }
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(stream)
}

/// A few seconds of listening for `recognize`: the microphone, or what the PC plays.
pub struct Ear {
    _stream: cpal::Stream,
    feed: Arc<Feed>,
}

impl Ear {
    pub fn open(mic: bool, name: &str) -> Result<Self, String> {
        let device = if mic { microphone(name) } else { cpal::default_host().default_output_device() };
        let device = device.ok_or(if mic { "No encuentro ningún micrófono." } else { "No encuentro la salida de audio." })?;
        let feed = Feed::new();
        let stream = open(&device, !mic, feed.clone())
            .map_err(|_| if mic { "Windows no me deja usar el micrófono." } else { "No puedo oír lo que suena en este equipo." })?;
        Ok(Self { _stream: stream, feed })
    }

    pub fn read(&mut self, into: &mut Vec<f32>) {
        if let Ok(mut samples) = self.feed.samples.lock() {
            into.extend(samples.drain(..));
        }
    }
}

/// The microphones Windows offers (for Ajustes).
pub fn microphones() -> Vec<String> {
    cpal::default_host().input_devices().map(|list| list.filter_map(|d| d.description().ok().map(|d| d.name().to_string())).collect()).unwrap_or_default()
}

fn microphone(name: &str) -> Option<cpal::Device> {
    let host = cpal::default_host();
    if !name.is_empty() {
        if let Ok(mut list) = host.input_devices() {
            if let Some(found) = list.find(|d| d.description().ok().is_some_and(|desc| desc.name() == name)) {
                return Some(found);
            }
        }
    }
    host.default_input_device()
}

// ---- the assistant ----------------------------------------------------------------------------

struct Shared {
    stop: AtomicBool,
    listen_now: AtomicBool,
    /// Words Whisper should expect (artists in the library), set by the app.
    vocabulary: Mutex<String>,
}

pub struct Assistant {
    shared: Arc<Shared>,
}

impl Drop for Assistant {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
    }
}

impl Assistant {
    /// Starts it (downloading the models first if needed). `emit` is called from its thread.
    pub fn start(microphone: String, emit: impl Fn(Event) + Send + Sync + 'static) -> Self {
        let shared = Arc::new(Shared { stop: AtomicBool::new(false), listen_now: AtomicBool::new(false), vocabulary: Mutex::new(String::new()) });
        let worker = shared.clone();
        let _ = std::thread::Builder::new().name("koda-voice".into()).spawn(move || {
            if let Err(error) = run(&worker, &microphone, &emit) {
                if !worker.stop.load(Ordering::Relaxed) {
                    emit(Event::Progress(None));
                    emit(Event::Failed(error));
                }
            }
        });
        Self { shared }
    }

    /// The keyboard shortcut: listen to a request without the wake phrase.
    pub fn listen_now(&self) {
        self.shared.listen_now.store(true, Ordering::Relaxed);
    }

    pub fn set_vocabulary(&self, words: String) {
        if let Ok(mut v) = self.shared.vocabulary.lock() {
            *v = words;
        }
    }
}

enum Phase {
    /// Waiting for the wake phrase.
    Idle,
    /// Recording the request.
    Request { audio: Vec<f32>, started: Instant, spoke: bool, quiet: Duration, peak: f32 },
}

fn run(shared: &Shared, microphone_name: &str, emit: &dyn Fn(Event)) -> Result<(), String> {
    #[cfg(target_arch = "x86_64")]
    if !std::arch::is_x86_feature_detected!("avx2") {
        return Err("Este procesador no tiene AVX2, que el asistente necesita para entender frases.".into());
    }
    let base = folder();
    prepare(&base, &shared.stop, emit)?;
    if shared.stop.load(Ordering::Relaxed) {
        return Ok(());
    }
    emit(Event::Status("Cargando…".into()));
    let engine = vosk::Vosk::load(&runtime_dir(&base), false)?;
    let model = engine.model(&base.join(MODEL_DIR))?;
    let mut grammar: Vec<&str> = WAKE.to_vec();
    grammar.push("[unk]");
    let mut wake = model.recognizer(RATE as f32, &grammar)?;

    let mic_device = microphone(microphone_name).ok_or("No encontré ningún micrófono.")?;
    let mic = Feed::new();
    let far = Feed::new();
    let _mic_stream = open(&mic_device, false, mic.clone()).map_err(|e| format!("No se pudo abrir el micrófono: {e}"))?;
    if let Ok(config) = mic_device.default_input_config() {
        debug_log(&format!(
            "micrófono: {} — {} Hz, {} canales, {:?}",
            mic_device.description().map(|d| d.name().to_string()).unwrap_or_default(),
            config.sample_rate(),
            config.channels(),
            config.sample_format()
        ));
    }
    // Without the speakers' signal there is no echo cancelling, but it still works (quieter rooms).
    let _far_stream = cpal::default_host().default_output_device().and_then(|d| open(&d, true, far.clone()).ok());

    let mut canceller = aec::EchoCanceller::new();
    let mut whisper: Option<(whisper_rs::WhisperContext, Instant)> = None;
    // Whisper loads (from disk, ~150 MB) while the request is being said, not after it.
    let mut whisper_loading: Option<std::thread::JoinHandle<Result<whisper_rs::WhisperContext, String>>> = None;
    let preload = |base: &Path| {
        let path = base.join("ggml-base.bin");
        std::thread::Builder::new()
            .name("koda-whisper-load".into())
            .spawn(move || {
                whisper_rs::WhisperContext::new_with_params(&path, whisper_rs::WhisperContextParameters::default())
                    .map_err(|e| format!("No se pudo cargar el modelo de voz: {e}"))
            })
            .ok()
    };
    whisper_rs::install_logging_hooks();

    let mut phase = Phase::Idle;
    // The last second of cleaned audio: a request may start right on the heels of the wake phrase.
    let mut recent: VecDeque<f32> = VecDeque::with_capacity(RATE);
    let mut near = vec![0.0f32; BLOCK];
    let mut far_block = vec![0.0f32; BLOCK];
    let mut out = vec![0.0f32; BLOCK];
    let mut pcm = vec![0i16; BLOCK];
    let mut noise = 0.002f32;
    let mut blocks = 0u64;
    // Vosk only hears sound that may be a voice (and a second after it): silence costs nothing.
    let mut open_for = 0u32;
    let mut fed = false;
    // Listening again after a bare "Hola Koda" (once, not forever).
    let mut follow_up = false;
    let debug = std::env::var_os("ZUNO_DEBUG").is_some();
    let (mut peak_mic, mut peak_out, mut peak_far) = (0.0f32, 0.0f32, 0.0f32);
    // ZUNO_DEBUG: the last 6 s as heard (raw microphone and after the echo canceller).
    let mut debug_raw: VecDeque<f32> = VecDeque::new();
    let mut debug_out: VecDeque<f32> = VecDeque::new();
    emit(Event::Status("Listo".into()));
    emit(Event::Ready);

    while !shared.stop.load(Ordering::Relaxed) {
        // Whisper goes after a few quiet minutes (it is the big one).
        if whisper.as_ref().is_some_and(|(_, used)| used.elapsed() > Duration::from_secs(180)) {
            whisper = None;
        }
        if shared.listen_now.swap(false, Ordering::Relaxed) && matches!(phase, Phase::Idle) {
            emit(Event::Listening);
            if whisper.is_none() && whisper_loading.is_none() {
                whisper_loading = preload(&base);
            }
            phase = Phase::Request { audio: Vec::with_capacity(8 * RATE), started: Instant::now(), spoke: false, quiet: Duration::ZERO, peak: 0.0 };
        }

        // Pair a block of microphone with the same moment of the speakers.
        let paired = {
            let mut m = mic.samples.lock().map_err(|_| "audio")?;
            if m.len() < BLOCK {
                false
            } else {
                let mut f = far.samples.lock().map_err(|_| "audio")?;
                let far_quiet = far.last.lock().map(|t| t.elapsed() > Duration::from_millis(250)).unwrap_or(true);
                if f.len() >= BLOCK {
                    for (d, s) in far_block.iter_mut().zip(f.drain(..BLOCK)) {
                        *d = s;
                    }
                    // A long lag means the streams slipped: start the pairing over.
                    if f.len() > 10 * BLOCK {
                        let excess = f.len() - 2 * BLOCK;
                        f.drain(..excess);
                    }
                } else if far_quiet {
                    far_block.fill(0.0);
                } else {
                    // The speakers' samples are a moment late: wait for them.
                    drop(f);
                    drop(m);
                    std::thread::sleep(Duration::from_millis(4));
                    continue;
                }
                for (d, s) in near.iter_mut().zip(m.drain(..BLOCK)) {
                    *d = s;
                }
                true
            }
        };
        if !paired {
            std::thread::sleep(Duration::from_millis(8));
            continue;
        }
        blocks += 1;
        canceller.process(&far_block, &near, &mut out);
        let level = (out.iter().map(|v| v * v).sum::<f32>() / BLOCK as f32).sqrt();
        // ZUNO_DEBUG: every ~3 s, how the microphone sounds.
        if debug {
            debug_raw.extend(near.iter().copied());
            debug_out.extend(out.iter().copied());
            let excess = debug_raw.len().saturating_sub(6 * RATE);
            debug_raw.drain(..excess);
            let excess = debug_out.len().saturating_sub(6 * RATE);
            debug_out.drain(..excess);
            let mic_level = (near.iter().map(|v| v * v).sum::<f32>() / BLOCK as f32).sqrt();
            let far_level = (far_block.iter().map(|v| v * v).sum::<f32>() / BLOCK as f32).sqrt();
            peak_mic = peak_mic.max(mic_level);
            peak_out = peak_out.max(level);
            peak_far = peak_far.max(far_level);
            if blocks % 190 == 0 {
                debug_log(&format!(
                    "estado: mic pico {:.4}  tras eco pico {:.4}  parlantes pico {:.4}  ruido {:.4}  ERLE {:.1} dB  vosk {}",
                    peak_mic, peak_out, peak_far, noise, canceller.erle, if open_for > 0 { "escuchando" } else { "en reposo" }
                ));
                peak_mic = 0.0;
                peak_out = 0.0;
                peak_far = 0.0;
            }
        }

        match &mut phase {
            Phase::Idle => {
                // The room's own noise level (quiet moments), for telling speech apart later.
                noise = if level < noise { 0.9 * noise + 0.1 * level } else { 0.999 * noise + 0.001 * level };
                recent.extend(out.iter().copied());
                let excess = recent.len().saturating_sub(RATE);
                recent.drain(..excess);
                if level > (noise * 2.5).max(0.0018) {
                    // Open, with the last half second (the start of a word comes before it is loud).
                    if open_for == 0 && !fed {
                        let lead: Vec<i16> = recent.iter().rev().take(RATE / 2).rev().map(|v| (v.clamp(-1.0, 1.0) * 32767.0) as i16).collect();
                        let _ = wake.feed(&lead);
                    }
                    open_for = 62;
                } else {
                    open_for = open_for.saturating_sub(1);
                }
                let mut heard = None;
                wake.words.clear();
                if open_for > 0 {
                    for (p, v) in pcm.iter_mut().zip(&out) {
                        *p = (v.clamp(-1.0, 1.0) * 32767.0) as i16;
                    }
                    fed = true;
                    heard = wake.feed(&pcm);
                    // The partial result fires while the phrase is still being said (every ~128 ms).
                    if heard.is_none() && blocks % 8 == 0 {
                        let partial = wake.partial();
                        if WAKE.iter().any(|w| partial.contains(w)) {
                            heard = Some(partial);
                        }
                    }
                } else if fed {
                    // The sound ended: what was it?
                    fed = false;
                    if debug {
                        write_wav(&std::env::temp_dir().join("koda-voice-mic.wav"), debug_raw.iter().copied());
                        write_wav(&std::env::temp_dir().join("koda-voice-out.wav"), debug_out.iter().copied());
                    }
                    let last = wake.finish();
                    wake.reset();
                    if !last.is_empty() {
                        heard = Some(last);
                    }
                }
                if let Some(text) = &heard {
                    debug_log(&format!("vosk: {text}"));
                }
                if let Some(text) = heard {
                    // Final results come with each word's confidence: conversation that merely
                    // sounds like it ("toda", "cola") scores low.
                    let coda = wake.words.iter().find(|(w, _)| w == "coda").map(|(_, c)| *c);
                    if debug && !wake.words.is_empty() {
                        debug_log(&format!("  confianza: {:?}", wake.words));
                    }
                    let phrase = WAKE.iter().any(|w| text.contains(w));
                    // A phrase seen in a partial result has no confidence yet: it is taken as is.
                    let sure_phrase = phrase && coda.is_none_or(|c| c >= 0.6);
                    // "Koda" on its own (a soft "oye" can go unheard): only as the whole utterance
                    // and only when Vosk is quite sure.
                    // ("Koda, Koda": the surest of the two counts.)
                    let surest = wake.words.iter().filter(|(w, _)| w == "coda").map(|(_, c)| *c).fold(0.0f32, f32::max);
                    let alone = matches!(text.trim(), "coda" | "[unk] coda" | "coda coda") && surest >= 0.9;
                    let _ = coda;
                    if sure_phrase || alone {
                        wake.reset();
                        fed = false;
                        open_for = 0;
                        emit(Event::Listening);
            if whisper.is_none() && whisper_loading.is_none() {
                whisper_loading = preload(&base);
            }
                        // Keep the last second: the wake phrase itself (Whisper confirms it) and
                        // "Oye Koda, súbele" said in one breath.
                        let keep = recent.len().saturating_sub(RATE);
                        let audio: Vec<f32> = recent.iter().skip(keep).copied().collect();
                        phase = Phase::Request { audio, started: Instant::now(), spoke: false, quiet: Duration::ZERO, peak: 0.0 };
                    }
                }
            }
            Phase::Request { audio, started, spoke, quiet, peak } => {
                audio.extend_from_slice(&out);
                // Speech against this voice's own loudness: soft syllables of a quiet microphone
                // still count, so a sentence is not cut in the middle.
                *peak = peak.max(level);
                let speech = level > (noise * 2.0).max(0.0025).max(*peak * 0.12);
                if speech {
                    *spoke = true;
                    *quiet = Duration::ZERO;
                } else {
                    *quiet += Duration::from_millis(16);
                }
                let elapsed = started.elapsed();
                let finished = (*spoke && *quiet > Duration::from_millis(1200) && elapsed > Duration::from_millis(1500)) || elapsed > Duration::from_secs(9);
                let gave_up = !*spoke && elapsed > Duration::from_secs(4);
                if gave_up {
                    follow_up = false;
                    emit(Event::Missed);
                    phase = Phase::Idle;
                } else if finished {
                    emit(Event::Thinking);
                    let audio = std::mem::take(audio);
                    phase = Phase::Idle;
                    if debug {
                        // Every request kept apart (koda-voice-request-N.wav), to compare models.
                        let n = std::fs::read_dir(std::env::temp_dir()).map(|d| d.flatten().filter(|e| e.file_name().to_string_lossy().starts_with("koda-voice-request-")).count()).unwrap_or(0);
                        write_wav(&std::env::temp_dir().join(format!("koda-voice-request-{n}.wav")), audio.iter().copied());
                    }
                    // The model loading since the wake phrase: ready by now (or nearly).
                    if whisper.is_none() {
                        if let Some(handle) = whisper_loading.take() {
                            if let Ok(Ok(ctx)) = handle.join() {
                                whisper = Some((ctx, Instant::now()));
                            }
                        }
                    }
                    let started = Instant::now();
                    let text = transcribe(&base, &mut whisper, &audio, &shared.vocabulary.lock().map(|v| v.clone()).unwrap_or_default());
                    debug_log(&format!("whisper ({:.1} s de audio, {:.2} s): {:?}", audio.len() as f32 / RATE as f32, started.elapsed().as_secs_f32(), text));
                    match text {
                        Ok(text) if !text.trim().is_empty() => {
                            let intent = intent::parse(&text);
                            if matches!(&intent, Intent::Unknown(rest) if rest.is_empty()) && !follow_up {
                                // Only "Hola Koda": the request comes after a pause. Listen on.
                                debug_log("solo la palabra de activación: sigo escuchando");
                                emit(Event::Listening);
            if whisper.is_none() && whisper_loading.is_none() {
                whisper_loading = preload(&base);
            }
                                follow_up = true;
                                phase = Phase::Request { audio: Vec::with_capacity(8 * RATE), started: Instant::now(), spoke: false, quiet: Duration::ZERO, peak: 0.0 };
                            } else {
                                follow_up = false;
                                emit(Event::Heard(text, intent));
                            }
                        }
                        Ok(_) => {
                            follow_up = false;
                            emit(Event::Missed)
                        }
                        Err(error) => emit(Event::Failed(error)),
                    }
                    // What came in while Whisper worked is stale: start fresh.
                    if let Ok(mut m) = mic.samples.lock() {
                        m.clear();
                    }
                    if let Ok(mut f) = far.samples.lock() {
                        f.clear();
                    }
                    recent.clear();
                    wake.reset();
                }
            }
        }
    }
    Ok(())
}

/// 16 kHz mono 16-bit WAV (diagnostics).
fn write_wav(path: &Path, samples: impl Iterator<Item = f32>) {
    let pcm: Vec<i16> = samples.map(|v| (v.clamp(-1.0, 1.0) * 32767.0) as i16).collect();
    let data = (pcm.len() * 2) as u32;
    let mut bytes = Vec::with_capacity(44 + data as usize);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&(RATE as u32).to_le_bytes());
    bytes.extend_from_slice(&(RATE as u32 * 2).to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data.to_le_bytes());
    for v in pcm {
        bytes.extend_from_slice(&v.to_le_bytes());
    }
    let _ = std::fs::write(path, bytes);
}

/// With ZUNO_DEBUG set: what the assistant heard, in %TEMP%\koda-voice.log.
pub fn debug_log(line: &str) {
    if std::env::var_os("ZUNO_DEBUG").is_none() {
        return;
    }
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(std::env::temp_dir().join("koda-voice.log")) {
        let _ = writeln!(file, "{line}");
    }
}

fn transcribe(base: &Path, whisper: &mut Option<(whisper_rs::WhisperContext, Instant)>, audio: &[f32], vocabulary: &str) -> Result<String, String> {
    use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};
    if whisper.is_none() {
        let path = base.join("ggml-base.bin");
        let ctx = WhisperContext::new_with_params(&path, WhisperContextParameters::default()).map_err(|e| format!("No se pudo cargar el modelo de voz: {e}"))?;
        *whisper = Some((ctx, Instant::now()));
    }
    let (ctx, used) = whisper.as_mut().unwrap();
    *used = Instant::now();
    // A clip shorter than a second is padded (Whisper does poorly on very short audio).
    let mut clip = audio.to_vec();
    if clip.len() < RATE {
        clip.resize(RATE, 0.0);
    }
    // Loud enough: the request may be soft once the music is ducked.
    let peak = clip.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    if peak > 1e-4 && peak < 0.5 {
        let gain = (0.5 / peak).min(8.0);
        for v in &mut clip {
            *v *= gain;
        }
    }
    let mut state = ctx.create_state().map_err(|e| e.to_string())?;
    let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    params.set_language(Some("es"));
    params.set_n_threads(std::thread::available_parallelism().map(|n| n.get().clamp(2, 8) as i32).unwrap_or(4));
    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_special(false);
    params.set_print_timestamps(false);
    params.set_no_context(true);
    params.set_single_segment(true);
    params.set_suppress_nst(true);
    // Retries at higher temperatures only when the first pass goes wrong (Whisper's own check
    // catches a phrase repeating in a loop).
    params.set_temperature_inc(0.2);
    // Only the part of the 30 s window the clip fills (50 frames a second), and a cap on the
    // words (a stuck model can repeat a phrase forever).
    params.set_audio_ctx(((clip.len() as f32 / RATE as f32 * 50.0) as i32 + 64).min(1500));
    params.set_max_tokens(48);
    let prompt = if vocabulary.is_empty() { "Koda, reproductor de música.".to_string() } else { format!("Koda, reproductor de música. {vocabulary}") };
    params.set_initial_prompt(&prompt);
    state.full(params, &clip).map_err(|e| e.to_string())?;
    let text: String = state.as_iter().map(|s| s.to_str_lossy().map(|t| t.into_owned()).unwrap_or_default()).collect();
    Ok(without_loops(text.trim()))
}

/// "Conloca, Conloca, Conloca…" → "Conloca": a phrase repeated over and over is said once.
fn without_loops(text: &str) -> String {
    let parts: Vec<&str> = text.split([',', '.']).map(str::trim).filter(|p| !p.is_empty()).collect();
    let mut kept: Vec<&str> = Vec::new();
    for part in parts {
        let seen = kept.iter().filter(|k| k.eq_ignore_ascii_case(part)).count();
        if seen < 1 {
            kept.push(part);
        }
    }
    kept.join(", ")
}
