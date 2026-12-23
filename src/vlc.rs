//! libVLC 3.x, loaded at runtime.
//!
//! Loaded with `libloading` rather than linked, so the app needs no VLC SDK to build and can use
//! either a bundled `vlc/` folder next to the exe or an installed VLC.
//!
//! VLC's audio filters (equalizer, compressor, spatializer, stereo_widen, scaletempo_pitch) read
//! their parameters from variables on the `audio output` object and register callbacks on them —
//! that is how VLC's own Qt "Effects and Filters" panel changes them live. libVLC's public API
//! does not expose that object, so this reaches it through libvlccore's exported
//! `vlc_list_children` / `var_SetChecked`, exactly as VLC's interfaces do. Values are also set on
//! the media player object, which the aout inherits from when it (re)creates the filters.

use std::ffi::{c_char, c_int, c_void, CStr, CString};
#[cfg(windows)]
use std::path::Path;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

#[cfg(windows)]
use libloading::os::windows::{Library, LOAD_WITH_ALTERED_SEARCH_PATH};
#[cfg(not(windows))]
use libloading::Library;
use serde::{Deserialize, Serialize};

type Raw = *mut c_void;

#[allow(dead_code)]
#[repr(C)]
#[derive(Clone, Copy)]
union VlcValue {
    i_int: i64,
    b_bool: bool,
    f_float: f32,
    psz_string: *const c_char,
    p_address: *mut c_void,
}

#[allow(dead_code)]
#[repr(C)]
struct VlcList {
    i_type: c_int,
    i_count: c_int,
    p_values: *mut VlcValue,
}

#[repr(C)]
struct AudioDevice {
    next: *mut AudioDevice,
    device: *mut c_char,
    description: *mut c_char,
}

type OpenCb = unsafe extern "C" fn(Raw, *mut Raw, *mut u64) -> c_int;
type ReadCb = unsafe extern "C" fn(Raw, *mut u8, usize) -> isize;
type SeekCb = unsafe extern "C" fn(Raw, u64) -> c_int;
type CloseCb = unsafe extern "C" fn(Raw);

type AudioSetupCb = unsafe extern "C" fn(*mut Raw, *mut c_char, *mut u32, *mut u32) -> c_int;
type AudioCleanupCb = unsafe extern "C" fn(Raw);
type AudioPlayCb = unsafe extern "C" fn(Raw, *const c_void, u32, i64);
type AudioPauseCb = unsafe extern "C" fn(Raw, i64);
type AudioResumeCb = unsafe extern "C" fn(Raw, i64);
type AudioFlushCb = unsafe extern "C" fn(Raw, i64);
type AudioDrainCb = unsafe extern "C" fn(Raw);

unsafe extern "C" fn amem_setup(
    opaque: *mut Raw,
    format: *mut c_char,
    rate: *mut u32,
    channels: *mut u32,
) -> c_int {
    if opaque.is_null() || (*opaque).is_null() || format.is_null() || rate.is_null() || channels.is_null() {
        return -1;
    }
    // VLC 3.0.x `amem` universally supports native endian `S16N` at the source's exact sample rate
    // with zero VLC audio filters or resamplers in the chain; `DeckAudioBridge` promotes immediately
    // to 32-bit/64-bit IEEE float for Koda DeepSound DSP and outputs `PCM_FLOAT` to AAudio / WASAPI.
    let s16n = b"S16N";
    for i in 0..4 {
        *format.add(i) = s16n[i] as c_char;
    }
    *channels = 2;
    let sr = (*rate).clamp(8_000, 192_000);
    *rate = sr;
    let bridge = &*((*opaque) as *const crate::audio_out::DeckAudioBridge);
    if bridge.on_setup(sr) { 0 } else { -1 }
}

unsafe extern "C" fn amem_cleanup(opaque: Raw) {
    if !opaque.is_null() {
        let bridge = &*(opaque as *const crate::audio_out::DeckAudioBridge);
        bridge.on_cleanup();
    }
}

unsafe extern "C" fn amem_play(opaque: Raw, samples: *const c_void, count: u32, _pts: i64) {
    if opaque.is_null() || samples.is_null() || count == 0 {
        return;
    }
    let bridge = &*(opaque as *const crate::audio_out::DeckAudioBridge);
    let pcm = std::slice::from_raw_parts(samples as *const i16, (count as usize).saturating_mul(2));
    bridge.shared.push_s16_stereo(pcm);
}

unsafe extern "C" fn amem_pause(opaque: Raw, _pts: i64) {
    if !opaque.is_null() {
        let bridge = &*(opaque as *const crate::audio_out::DeckAudioBridge);
        bridge.shared.paused.store(true, std::sync::atomic::Ordering::Release);
    }
}

unsafe extern "C" fn amem_resume(opaque: Raw, _pts: i64) {
    if !opaque.is_null() {
        let bridge = &*(opaque as *const crate::audio_out::DeckAudioBridge);
        bridge.shared.paused.store(false, std::sync::atomic::Ordering::Release);
    }
}

unsafe extern "C" fn amem_flush(opaque: Raw, _pts: i64) {
    if !opaque.is_null() {
        let bridge = &*(opaque as *const crate::audio_out::DeckAudioBridge);
        bridge.shared.request_flush();
    }
}

unsafe extern "C" fn amem_drain(opaque: Raw) {
    if !opaque.is_null() {
        let bridge = &*(opaque as *const crate::audio_out::DeckAudioBridge);
        bridge.shared.drain_wait();
    }
}
/// A byte source VLC reads through callbacks (e.g. a stream we download ourselves).
pub trait RandomAccess: Send + Sync {
    fn size(&self) -> u64;
    /// Blocking. Returns bytes read, 0 at end, or `None` on failure.
    fn read_at(&self, position: u64, buffer: &mut [u8]) -> Option<usize>;
    /// Unblocks any pending read; called before the player is stopped.
    fn cancel(&self) {}
}

struct CallbackCtx {
    source: std::sync::Arc<dyn RandomAccess>,
    position: std::sync::Mutex<u64>,
}

unsafe extern "C" fn cb_open(opaque: Raw, datap: *mut Raw, sizep: *mut u64) -> c_int {
    let ctx = &*(opaque as *const CallbackCtx);
    *datap = opaque;
    *sizep = ctx.source.size();
    if let Ok(mut position) = ctx.position.lock() {
        *position = 0;
    }
    0
}

unsafe extern "C" fn cb_read(opaque: Raw, buffer: *mut u8, len: usize) -> isize {
    let ctx = &*(opaque as *const CallbackCtx);
    let Ok(mut position) = ctx.position.lock() else { return -1 };
    let out = std::slice::from_raw_parts_mut(buffer, len);
    match ctx.source.read_at(*position, out) {
        Some(read) => {
            *position += read as u64;
            read as isize
        }
        None => -1,
    }
}

unsafe extern "C" fn cb_seek(opaque: Raw, offset: u64) -> c_int {
    let ctx = &*(opaque as *const CallbackCtx);
    if let Ok(mut position) = ctx.position.lock() {
        *position = offset;
    }
    0
}

unsafe extern "C" fn cb_close(_opaque: Raw) {}

#[allow(dead_code)]
const VAR_BOOL: c_int = 0x0020;
#[allow(dead_code)]
const VAR_STRING: c_int = 0x0040;
#[allow(dead_code)]
const VAR_FLOAT: c_int = 0x0050;
#[cfg(target_os = "android")]
#[allow(dead_code)]
const VAR_INTEGER: c_int = 0x0030;

/// Android: the audio session Koda's players output into (the visualizer listens to it).
#[cfg(target_os = "android")]
static AUDIO_SESSION: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

#[cfg(target_os = "android")]
pub fn set_audio_session(id: i64) {
    AUDIO_SESSION.store(id.max(0), std::sync::atomic::Ordering::Relaxed);
}

macro_rules! api {
    ($($name:ident : fn($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        #[allow(non_snake_case)]
        struct Api { $($name: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)* }
        impl Api {
            unsafe fn load(core: Option<&Library>, lib: &Library) -> Result<Self, String> {
                Ok(Self { $($name: {
                    let symbol = concat!(stringify!($name), "\0").as_bytes();
                    let found = lib.get::<unsafe extern "C" fn($($arg),*) $(-> $ret)?>(symbol)
                        .or_else(|e| match core {
                            Some(core) => core.get(symbol),
                            None => Err(e),
                        })
                        .map_err(|e| format!("{}: {e}", stringify!($name)))?;
                    *found
                },)* })
            }
        }
    };
}

#[allow(non_snake_case, dead_code)]
struct CoreApi {
    var_Create: unsafe extern "C" fn(Raw, *const c_char, c_int) -> c_int,
    var_SetChecked: unsafe extern "C" fn(Raw, *const c_char, c_int, VlcValue) -> c_int,
    vlc_list_children: unsafe extern "C" fn(Raw) -> *mut VlcList,
    vlc_list_release: unsafe extern "C" fn(*mut VlcList),
}

impl CoreApi {
    unsafe fn try_load(core: Option<&Library>, lib: &Library) -> Option<Self> {
        let get = |name: &[u8]| -> Option<*const c_void> {
            lib.get::<*const c_void>(name)
                .ok()
                .map(|s| *s)
                .or_else(|| core.and_then(|c| c.get::<*const c_void>(name).ok().map(|s| *s)))
        };
        Some(Self {
            var_Create: std::mem::transmute(get(b"var_Create\0")?),
            var_SetChecked: std::mem::transmute(get(b"var_SetChecked\0")?),
            vlc_list_children: std::mem::transmute(get(b"vlc_list_children\0")?),
            vlc_list_release: std::mem::transmute(get(b"vlc_list_release\0")?),
        })
    }
}

api! {
    libvlc_new: fn(c_int, *const *const c_char) -> Raw;
    libvlc_errmsg: fn() -> *const c_char;
    libvlc_media_new_path: fn(Raw, *const c_char) -> Raw;
    libvlc_media_new_location: fn(Raw, *const c_char) -> Raw;
    libvlc_media_new_callbacks: fn(Raw, OpenCb, ReadCb, SeekCb, CloseCb, Raw) -> Raw;
    libvlc_media_add_option: fn(Raw, *const c_char);
    libvlc_media_release: fn(Raw);
    libvlc_media_player_new_from_media: fn(Raw) -> Raw;
    libvlc_media_player_release: fn(Raw);
    libvlc_media_player_play: fn(Raw) -> c_int;
    libvlc_media_player_set_pause: fn(Raw, c_int);
    libvlc_media_player_stop: fn(Raw);
    libvlc_media_player_get_state: fn(Raw) -> c_int;
    libvlc_media_player_get_time: fn(Raw) -> i64;
    libvlc_media_player_set_time: fn(Raw, i64);
    libvlc_media_player_get_length: fn(Raw) -> i64;
    libvlc_media_player_set_rate: fn(Raw, f32) -> c_int;
    libvlc_audio_set_volume: fn(Raw, c_int) -> c_int;
    libvlc_audio_get_volume: fn(Raw) -> c_int;
    libvlc_audio_output_device_enum: fn(Raw) -> *mut AudioDevice;
    libvlc_audio_output_device_list_release: fn(*mut AudioDevice);
    libvlc_audio_output_device_set: fn(Raw, *const c_char, *const c_char);
    libvlc_audio_equalizer_get_preset_count: fn() -> u32;
    libvlc_audio_equalizer_get_preset_name: fn(u32) -> *const c_char;
    libvlc_audio_equalizer_get_band_count: fn() -> u32;
    libvlc_audio_equalizer_get_band_frequency: fn(u32) -> f32;
    libvlc_audio_equalizer_new: fn() -> Raw;
    libvlc_audio_equalizer_new_from_preset: fn(u32) -> Raw;
    libvlc_audio_equalizer_get_preamp: fn(Raw) -> f32;
    libvlc_audio_equalizer_set_preamp: fn(Raw, f32) -> c_int;
    libvlc_audio_equalizer_get_amp_at_index: fn(Raw, u32) -> f32;
    libvlc_audio_equalizer_set_amp_at_index: fn(Raw, f32, u32) -> c_int;
    libvlc_audio_equalizer_release: fn(Raw);
    libvlc_media_player_set_equalizer: fn(Raw, Raw) -> c_int;
    libvlc_audio_set_callbacks: fn(Raw, AudioPlayCb, AudioPauseCb, AudioResumeCb, AudioFlushCb, AudioDrainCb, Raw);
    libvlc_audio_set_format_callbacks: fn(Raw, AudioSetupCb, AudioCleanupCb);
    libvlc_log_set_file: fn(Raw, Raw);
}

pub struct Vlc {
    api: Api,
    core_api: Option<CoreApi>,
    instance: Raw,
    _libs: (Option<Library>, Library),
}

// libVLC is thread-safe; the instance and player handles may be used from any thread.
unsafe impl Send for Vlc {}
unsafe impl Sync for Vlc {}

static VLC: OnceLock<Result<Vlc, String>> = OnceLock::new();
static RAW_INSTANCE: OnceLock<usize> = OnceLock::new();

/// Allows Android (which initialises `org.videolan.libvlc.LibVLC` on the JVM side) to supply
/// the native `libvlc_instance_t*` before the audio engine opens its first player.
#[allow(dead_code)]
pub fn init_from_raw(instance: *mut c_void) -> Result<(), String> {
    if instance.is_null() {
        return Err("Instancia libVLC nula".into());
    }
    let _ = RAW_INSTANCE.set(instance as usize);
    get().map(|_| ())
}

pub fn get() -> Result<&'static Vlc, String> {
    VLC.get_or_init(Vlc::load).as_ref().map_err(Clone::clone)
}

#[cfg(windows)]
fn candidate_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(dir) = std::env::var("ZUNO_VLC_DIR") {
        dirs.push(PathBuf::from(dir));
    }
    if let Some(exe_dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)) {
        dirs.push(exe_dir.join("vlc"));
    }
    for var in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Ok(base) = std::env::var(var) {
            dirs.push(PathBuf::from(base).join("VideoLAN").join("VLC"));
        }
    }
    dirs
}

fn cstring(text: &str) -> CString {
    CString::new(text.replace('\0', "")).unwrap_or_default()
}

impl Vlc {
    #[cfg(windows)]
    fn load() -> Result<Self, String> {
        let dir = candidate_dirs()
            .into_iter()
            .find(|dir| dir.join("libvlc.dll").is_file())
            .ok_or("No se encontró VLC. Instala VLC 3 (64 bits) o copia su carpeta en ./vlc")?;
        // VLC finds its plugins next to libvlccore, but the env var makes it explicit.
        std::env::set_var("VLC_PLUGIN_PATH", dir.join("plugins"));
        unsafe {
            let core = Library::load_with_flags(dir.join("libvlccore.dll"), LOAD_WITH_ALTERED_SEARCH_PATH)
                .map_err(|e| format!("libvlccore.dll: {e}"))?;
            let lib = Library::load_with_flags(dir.join("libvlc.dll"), LOAD_WITH_ALTERED_SEARCH_PATH)
                .map_err(|e| format!("libvlc.dll: {e}"))?;
            let api = Api::load(Some(&core), &lib)?;
            let core_api = CoreApi::try_load(Some(&core), &lib);
            let instance = if let Some(&raw) = RAW_INSTANCE.get() {
                raw as Raw
            } else {
                let args: Vec<CString> = ["--no-video", "--quiet", "--no-osd", "--http-reconnect", "--aout=directsound"]
                    .iter()
                    .map(|arg| cstring(arg))
                    .collect();
                let argv: Vec<*const c_char> = args.iter().map(|arg| arg.as_ptr()).collect();
                let instance = (api.libvlc_new)(argv.len() as c_int, argv.as_ptr());
                if instance.is_null() {
                    let msg = (api.libvlc_errmsg)();
                    let msg = if msg.is_null() { "desconocido".into() } else { CStr::from_ptr(msg).to_string_lossy().into_owned() };
                    return Err(format!("libVLC no pudo iniciar: {msg}"));
                }
                instance
            };
            Ok(Self { api, core_api, instance, _libs: (Some(core), lib) })
        }
    }

    #[cfg(not(windows))]
    fn load() -> Result<Self, String> {
        unsafe {
            let lib = ["libvlc.so", "libvlc.so.5", "libvlc.dylib"]
                .into_iter()
                .find_map(|name| Library::new(name).ok())
                .ok_or("No se pudo cargar libvlc")?;
            let api = Api::load(None, &lib)?;
            let core_api = CoreApi::try_load(None, &lib);
            // Koda's own instance, always: its options decide how the music sounds. (The
            // instance the Java LibVLC makes is not the one in use; options given there do
            // nothing.)
            let instance = {
                let args: Vec<CString> = [
                    "--no-video",
                    "--quiet",
                    "--no-osd",
                    "--http-reconnect",
                    // Android's AudioTrack output always resamples to the phone's rate (48 kHz).
                    // With no choice, VLC uses its "ugly" resampler (duplicates and drops
                    // samples): images up to +28 dB above 22 kHz and +10 dB at 16-20 kHz were
                    // measured on a 44.1 kHz FLAC, heard as harsh, metallic highs. soxr at high
                    // quality is what VLC's own Android app uses.
                    "--audio-resampler=soxr,any",
                    "--soxr-resampler-quality=3",
                    // Every track starts 75-117 ms off on Android's AudioTrack and VLC spends
                    // seconds correcting it. With time-stretch on, that correction runs through
                    // scaletempo (WSOLA: overlapping chunks), heard as a phasey, wobbly sound.
                    // Off, soxr does it. It comes back per player when the speed isn't 1x.
                    "--no-audio-time-stretch",
                ]
                    .iter()
                    .map(|arg| cstring(arg))
                    .collect();
                let argv: Vec<*const c_char> = args.iter().map(|arg| arg.as_ptr()).collect();
                let instance = (api.libvlc_new)(argv.len() as c_int, argv.as_ptr());
                if instance.is_null() {
                    let msg = (api.libvlc_errmsg)();
                    let msg = if msg.is_null() { "desconocido".into() } else { CStr::from_ptr(msg).to_string_lossy().into_owned() };
                    return Err(format!("libVLC no pudo iniciar: {msg}"));
                }
                instance
            };
            // Audio diagnostics on a phone: while files/vlc-log.txt exists, VLC's full log goes to
            // cache/vlc-run.log (`adb exec-out run-as com.koda.player cat cache/vlc-run.log`).
            #[cfg(target_os = "android")]
            if crate::paths::config().join("vlc-log.txt").exists() {
                extern "C" {
                    fn fopen(path: *const c_char, mode: *const c_char) -> Raw;
                    fn setvbuf(file: Raw, buf: *mut c_char, mode: c_int, size: usize) -> c_int;
                }
                let file = fopen(cstring(&crate::paths::cache().join("vlc-run.log").to_string_lossy()).as_ptr(), c"w".as_ptr());
                if !file.is_null() {
                    setvbuf(file, std::ptr::null_mut(), 2, 0); // unbuffered: nothing lost on exit
                    (api.libvlc_log_set_file)(instance, file);
                }
            }
            Ok(Self { api, core_api, instance, _libs: (None, lib) })
        }
    }

    /// A paused, silent player for `source`. See `Player` for the lifecycle.
    pub fn player(&'static self, source: &MediaSource, start_paused: bool) -> Result<Player, String> {
        unsafe {
            let mut callbacks: Option<Box<CallbackCtx>> = None;
            let media = match source {
                MediaSource::File(path) => {
                    (self.api.libvlc_media_new_path)(self.instance, cstring(&path.to_string_lossy()).as_ptr())
                }
                MediaSource::Url { url, .. } => (self.api.libvlc_media_new_location)(self.instance, cstring(url).as_ptr()),
                MediaSource::Stream(stream) => {
                    let ctx = Box::new(CallbackCtx { source: stream.clone(), position: std::sync::Mutex::new(0) });
                    let opaque = &*ctx as *const CallbackCtx as Raw;
                    callbacks = Some(ctx);
                    (self.api.libvlc_media_new_callbacks)(self.instance, cb_open, cb_read, cb_seek, cb_close, opaque)
                }
            };
            if media.is_null() {
                return Err("VLC no pudo abrir el medio".into());
            }
            if start_paused {
                (self.api.libvlc_media_add_option)(media, c":start-paused".as_ptr());
            }
            if let MediaSource::Url { user_agent: Some(agent), .. } = source {
                (self.api.libvlc_media_add_option)(media, cstring(&format!(":http-user-agent={agent}")).as_ptr());
            }
            let mp = (self.api.libvlc_media_player_new_from_media)(media);
            (self.api.libvlc_media_release)(media);
            if mp.is_null() {
                return Err("VLC no pudo crear el reproductor".into());
            }
            let bridge = crate::audio_out::DeckAudioBridge::new(Effects::default(), 1.0, false, None);
            if start_paused {
                bridge.shared.paused.store(true, std::sync::atomic::Ordering::Release);
            }
            let bridge_ptr = (&*bridge as *const crate::audio_out::DeckAudioBridge) as Raw;
            (self.api.libvlc_audio_set_format_callbacks)(mp, amem_setup, amem_cleanup);
            (self.api.libvlc_audio_set_callbacks)(
                mp,
                amem_play,
                amem_pause,
                amem_resume,
                amem_flush,
                amem_drain,
                bridge_ptr,
            );
            let player = Player {
                vlc: self,
                mp,
                applied: None,
                callbacks,
                audio_bridge: Some(bridge),
                clock: std::cell::RefCell::new(crate::audio_out::HeardClock::new()),
            };
            Ok(player)
        }
    }

    pub fn output_devices(&'static self) -> Vec<(String, String)> {
        let native = crate::audio_out::enumerate_output_devices();
        if !native.is_empty() {
            return native;
        }
        let Ok(probe) = self.player(&MediaSource::Url { url: "vlc://nop".into(), user_agent: None }, true) else {
            return Vec::new();
        };
        let mut devices = Vec::new();
        unsafe {
            let list = (self.api.libvlc_audio_output_device_enum)(probe.mp);
            let mut node = list;
            while !node.is_null() {
                let id = CStr::from_ptr((*node).device).to_string_lossy().into_owned();
                let name = CStr::from_ptr((*node).description).to_string_lossy().into_owned();
                devices.push((id, name));
                node = (*node).next;
            }
            if !list.is_null() {
                (self.api.libvlc_audio_output_device_list_release)(list);
            }
        }
        devices
    }

    /// VLC's own equalizer presets (names and values straight from libVLC).
    pub fn equalizer_presets(&self) -> Vec<EqPreset> {
        unsafe {
            (0..(self.api.libvlc_audio_equalizer_get_preset_count)())
                .filter_map(|index| {
                    let eq = (self.api.libvlc_audio_equalizer_new_from_preset)(index);
                    if eq.is_null() {
                        return None;
                    }
                    let english = CStr::from_ptr((self.api.libvlc_audio_equalizer_get_preset_name)(index)).to_string_lossy();
                    let name = preset_name_es(&english);
                    let mut bands = [0.0; EQ_BANDS];
                    for (band, value) in bands.iter_mut().enumerate() {
                        *value = (self.api.libvlc_audio_equalizer_get_amp_at_index)(eq, band as u32);
                    }
                    let preamp = (self.api.libvlc_audio_equalizer_get_preamp)(eq);
                    (self.api.libvlc_audio_equalizer_release)(eq);
                    Some(EqPreset { name, preamp, bands })
                })
                .collect()
        }
    }

    pub fn band_frequencies(&self) -> Vec<f32> {
        unsafe {
            (0..(self.api.libvlc_audio_equalizer_get_band_count)())
                .map(|band| (self.api.libvlc_audio_equalizer_get_band_frequency)(band))
                .collect()
        }
    }
}

pub enum MediaSource {
    File(PathBuf),
    Url { url: String, user_agent: Option<String> },
    Stream(std::sync::Arc<dyn RandomAccess>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Idle,
    Opening,
    Playing,
    Paused,
    Stopped,
    Ended,
    Error,
}

/// One libVLC media player. Not `Clone`; dropping it stops and releases it (which can block
/// briefly, so owners drop it off the audio thread).
pub struct Player {
    vlc: &'static Vlc,
    mp: Raw,
    applied: Option<Effects>,
    /// Kept alive until VLC has released the media that points at it.
    callbacks: Option<Box<CallbackCtx>>,
    /// Pure-Rust Koda DeepSound DSP & native Float32 output sink (`AAudio` / `WASAPI`).
    audio_bridge: Option<Box<crate::audio_out::DeckAudioBridge>>,
    clock: std::cell::RefCell<crate::audio_out::HeardClock>,
}

unsafe impl Send for Player {}

impl Drop for Player {
    fn drop(&mut self) {
        // 1. Unblock any pending PCM ring-buffer push or drain wait BEFORE asking VLC to stop,
        //    preventing any deadlock while VLC joins its decoder thread.
        if let Some(bridge) = &self.audio_bridge {
            bridge.shared.stopped.store(true, std::sync::atomic::Ordering::Release);
            bridge.shared.request_flush();
        }
        if let Some(ctx) = &self.callbacks {
            ctx.source.cancel();
        }
        unsafe {
            (self.vlc.api.libvlc_media_player_stop)(self.mp);
            (self.vlc.api.libvlc_media_player_release)(self.mp);
        }
        // 2. Now that VLC can never invoke `amem_*` callbacks again, close the hardware sink.
        if let Some(bridge) = self.audio_bridge.take() {
            bridge.shutdown();
        }
        self.callbacks.take();
    }
}

impl Player {
    pub fn play(&self) -> bool {
        if let Some(bridge) = &self.audio_bridge {
            bridge.shared.paused.store(false, std::sync::atomic::Ordering::Release);
            bridge.ensure_sink_open();
        }
        unsafe { (self.vlc.api.libvlc_media_player_play)(self.mp) == 0 }
    }
    pub fn set_paused(&self, paused: bool) {
        if let Some(bridge) = &self.audio_bridge {
            bridge.shared.paused.store(paused, std::sync::atomic::Ordering::Release);
            if !paused {
                bridge.ensure_sink_open();
            }
        }
        unsafe { (self.vlc.api.libvlc_media_player_set_pause)(self.mp, paused as c_int) }
    }
    pub fn close_audio_sink(&self) {
        if let Some(bridge) = &self.audio_bridge {
            bridge.shared.paused.store(true, std::sync::atomic::Ordering::Release);
            bridge.close_sink();
        }
    }
    pub fn state(&self) -> State {
        match unsafe { (self.vlc.api.libvlc_media_player_get_state)(self.mp) } {
            1 | 2 => State::Opening,
            3 => State::Playing,
            4 => State::Paused,
            5 => State::Stopped,
            6 => State::Ended,
            7 => State::Error,
            _ => State::Idle,
        }
    }
    /// What is being heard now, by the audio that came out (see `HeardClock`). Lyrics and the
    /// progress bar follow this.
    pub fn time_sec(&self) -> f64 {
        let decoded = unsafe { (self.vlc.api.libvlc_media_player_get_time)(self.mp).max(0) as f64 / 1000.0 };
        let Some(bridge) = &self.audio_bridge else { return decoded };
        let reported = (decoded - bridge.shared.buffered_seconds()).max(0.0);
        let (heard, flushed) = bridge.shared.heard_seconds();
        let here = self.clock.borrow_mut().at(heard, flushed, reported);
        crate::engine::debug!("CLK {reported:.3} {here:.3}");
        here
    }
    pub fn length_sec(&self) -> f64 {
        unsafe { (self.vlc.api.libvlc_media_player_get_length)(self.mp).max(0) as f64 / 1000.0 }
    }
    pub fn seek(&self, seconds: f64) {
        if let Some(bridge) = &self.audio_bridge {
            bridge.shared.request_flush();
            self.clock.borrow_mut().jumped(seconds.max(0.0));
        }
        unsafe { (self.vlc.api.libvlc_media_player_set_time)(self.mp, (seconds.max(0.0) * 1000.0) as i64) }
    }
    pub fn set_rate(&self, rate: f32) {
        /// Audio VLC holds between its speed filter and Koda's output (measured).
        const VLC_QUEUE: f64 = 0.07;
        if let Some(bridge) = &self.audio_bridge {
            self.clock.borrow_mut().set_rate(rate as f64, bridge.shared.heard_seconds().0, bridge.shared.buffered_seconds() + VLC_QUEUE);
        }
        #[cfg(target_os = "android")]
        if let Some(core) = &self.vlc.core_api {
            unsafe {
                (core.var_Create)(self.mp, c"audio-time-stretch".as_ptr(), VAR_BOOL);
                (core.var_SetChecked)(self.mp, c"audio-time-stretch".as_ptr(), VAR_BOOL, VlcValue { b_bool: (rate - 1.0).abs() > 0.001 });
            }
        }
        unsafe { (self.vlc.api.libvlc_media_player_set_rate)(self.mp, rate) };
    }
    /// `gain` 0.0…2.0 — smoothed in `DspChain` before the `-0.8 dBTP` True-Peak Limiter.
    pub fn set_volume(&self, gain: f32) {
        let g = gain.clamp(0.0, 2.0);
        if let Some(bridge) = &self.audio_bridge {
            bridge.shared.volume_bits.store(g.to_bits(), std::sync::atomic::Ordering::Release);
        }
    }
    #[allow(dead_code)]
    pub fn volume_percent(&self) -> i32 {
        if let Some(bridge) = &self.audio_bridge {
            let g = f32::from_bits(bridge.shared.volume_bits.load(std::sync::atomic::Ordering::Relaxed));
            return (g * 100.0).round() as i32;
        }
        unsafe { (self.vlc.api.libvlc_audio_get_volume)(self.mp) }
    }
    pub fn set_device(&self, id: Option<&str>) {
        if let Some(bridge) = &self.audio_bridge {
            let next = id.map(str::to_string).filter(|s| !s.is_empty());
            let changed = if let Ok(mut guard) = bridge.shared.device_name.lock() {
                if *guard != next {
                    *guard = next;
                    true
                } else {
                    false
                }
            } else {
                false
            };
            if changed {
                bridge.reopen_if_active();
            }
        }
    }
    pub fn set_bit_perfect(&self, enabled: bool) {
        if let Some(bridge) = &self.audio_bridge {
            let prev = bridge.shared.bit_perfect.swap(enabled, std::sync::atomic::Ordering::AcqRel);
            if prev != enabled {
                bridge.reopen_if_active();
            }
        }
    }

    /// Opens the media and waits until VLC is ready. With `start_paused` (VLC's own
    /// `:start-paused`) the input stops at 0 before any audio is output, so a later unpause starts
    /// from the very first sample; otherwise playback simply starts.
    pub fn open(&self, start_paused: bool, timeout: Duration) -> Result<(), String> {
        let started = if start_paused {
            if let Some(bridge) = &self.audio_bridge {
                bridge.shared.paused.store(true, std::sync::atomic::Ordering::Release);
            }
            unsafe { (self.vlc.api.libvlc_media_player_play)(self.mp) == 0 }
        } else {
            self.play()
        };
        if !started {
            return Err("VLC no pudo iniciar la reproducción".into());
        }
        let deadline = Instant::now() + timeout;
        loop {
            match self.state() {
                State::Error => return Err("VLC no pudo reproducir este archivo".into()),
                State::Ended => return Err("El archivo terminó antes de empezar".into()),
                State::Paused if start_paused => break,
                State::Playing if !start_paused => break,
                // Older builds may report Playing first; pause right there, before output starts.
                State::Playing => {
                    self.set_paused(true);
                    break;
                }
                _ if Instant::now() > deadline => return Err("Tiempo de espera agotado al abrir".into()),
                _ => std::thread::sleep(Duration::from_millis(2)),
            }
        }
        let until = Instant::now() + Duration::from_millis(300);
        while self.length_sec() <= 0.0 && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(())
    }

    /// Updates Koda DeepSound DSP parameters atomically on the live hardware audio stream
    /// (`< 10 ms` latency, zero VLC filter-chain rebuild dropouts).
    pub fn apply_effects(&mut self, effects: &Effects) {
        let clamped = effects.clone().clamped();
        if self.applied.as_ref() == Some(&clamped) {
            return;
        }
        if let Some(bridge) = &self.audio_bridge {
            bridge.shared.set_effects(clamped.clone());
        }
        self.applied = Some(clamped);
    }
}

// ---------------------------------------------------------------------------------------------
// Effects (names, ranges and defaults are VLC's own)
// ---------------------------------------------------------------------------------------------

pub const EQ_BANDS: usize = 10;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EqPreset {
    pub name: String,
    pub preamp: f32,
    pub bands: [f32; EQ_BANDS],
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StudioNode {
    pub freq_hz: f32,
    pub gain_db: f32,
    pub q: f32,
}

impl Default for StudioNode {
    fn default() -> Self {
        Self {
            freq_hz: 1000.0,
            gain_db: 0.0,
            q: 1.4,
        }
    }
}

pub fn default_studio_nodes() -> [StudioNode; 3] {
    [
        StudioNode { freq_hz: 120.0, gain_db: 0.0, q: 1.2 },
        StudioNode { freq_hz: 2500.0, gain_db: 0.0, q: 1.8 },
        StudioNode { freq_hz: 8500.0, gain_db: 0.0, q: 1.5 },
    ]
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Effects {
    pub eq_enabled: bool,
    pub eq_preamp: f32,
    pub eq_bands: [f32; EQ_BANDS],
    /// AutoEq headphone target compensation index (`0` = none).
    pub autoeq_index: usize,
    /// Inline Studio parametric PEQ expansion toggle.
    pub studio_mode: bool,
    /// 3 fine-tunable parametric peaking nodes (`Hz`, `dB`, `Q`) active when `eq_enabled && studio_mode`.
    #[serde(default = "default_studio_nodes")]
    pub studio_nodes: [StudioNode; 3],
    pub compressor_enabled: bool,
    pub compressor: [f32; 7],
    pub spatializer_enabled: bool,
    pub spatializer: [f32; 5],
    pub widen_enabled: bool,
    pub widen: [f32; 4],
    pub pitch_enabled: bool,
    /// Semitones, −12.0…+12.0 (Koda DeepSound Studio Kaiser-sinc + COLA WSOLA).
    pub pitch: f32,
    /// X-Bass: psychoacoustic sub-bass + low shelf, 0…100 %.
    pub bass_enabled: bool,
    pub bass: f32,
    /// Perceptual loudness normalizer (EBU R128 LUFS), 0…100 %.
    pub agc_enabled: bool,
    pub agc: f32,
}

/// How X-Bass lifts each equalizer band (31 Hz … 16 kHz) at full strength, in parts of
/// `BASS_MAX_DB`: a shelf that fades out by 500 Hz so voices stay clean.
const BASS_SHAPE: [f32; EQ_BANDS] = [1.0, 0.9, 0.6, 0.25, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
const BASS_MAX_DB: f32 = 12.0;
/// Preamp taken off at full X-Bass so the boosted lows don't clip (most of the boost: music is
/// mastered close to full scale, and clipped bass is heard as distortion).
const BASS_HEADROOM_DB: f32 = 10.0;
/// VLC's equalizer scales its input by 0.25: a 12 dB preamp is unity gain.
pub const EQ_UNITY_PREAMP: f32 = 12.0;

/// VLC's preset names, in Spanish.
fn preset_name_es(english: &str) -> String {
    match english {
        "Flat" => "Plano",
        "Classical" => "Clásica",
        "Club" => "Club",
        "Dance" => "Dance",
        "Full bass" => "Graves al máximo",
        "Full bass and treble" => "Graves y agudos",
        "Full treble" => "Agudos al máximo",
        "Headphones" => "Audífonos",
        "Large Hall" => "Sala grande",
        "Live" => "En vivo",
        "Party" => "Fiesta",
        "Pop" => "Pop",
        "Reggae" => "Reggae",
        "Rock" => "Rock",
        "Ska" => "Ska",
        "Soft" => "Suave",
        "Soft rock" => "Rock suave",
        "Techno" => "Techno",
        other => return other.to_string(),
    }
    .to_string()
}

pub const COMPRESSOR_VARS: [(&str, &str, f32, f32); 7] = [
    ("compressor-rms-peak", "RMS/pico", 0.0, 1.0),
    ("compressor-attack", "Ataque (ms)", 1.5, 400.0),
    ("compressor-release", "Liberación (ms)", 2.0, 800.0),
    ("compressor-threshold", "Umbral (dB)", -30.0, 0.0),
    ("compressor-ratio", "Ratio", 1.0, 20.0),
    ("compressor-knee", "Codo (dB)", 1.0, 10.0),
    ("compressor-makeup-gain", "Ganancia (dB)", 0.0, 24.0),
];
/// «Ambiente» default before the room presets (see `Effects::clamped`).
const OLD_DEFAULT_ROOM: [f32; 5] = [0.85, 1.0, 0.4, 0.5, 0.5];
pub const SPATIALIZER_VARS: [(&str, &str, f32, f32); 5] = [
    ("spatializer-roomsize", "Tamaño de la sala", 0.0, 1.1),
    ("spatializer-width", "Amplitud del eco", 0.0, 1.0),
    ("spatializer-wet", "Intensidad", 0.0, 1.0),
    ("spatializer-dry", "Sonido original", 0.0, 1.0),
    ("spatializer-damp", "Calidez", 0.0, 1.0),
];
pub const WIDEN_VARS: [(&str, &str, f32, f32); 4] = [
    ("stereowiden-delay", "Profundidad (ms)", 1.0, 100.0),
    ("stereowiden-feedback", "Amplitud estéreo", 0.0, 0.9),
    ("stereowiden-crossfeed", "Cruce entre oídos", 0.0, 0.8),
    ("stereowiden-dry-mix", "Mezcla con el original", 0.0, 1.0),
];

impl Default for Effects {
    fn default() -> Self {
        Self {
            eq_enabled: false,
            eq_preamp: 12.0,
            eq_bands: [0.0; EQ_BANDS],
            autoeq_index: 0,
            studio_mode: false,
            studio_nodes: default_studio_nodes(),
            compressor_enabled: false,
            compressor: [0.2, 25.0, 100.0, -11.0, 4.0, 5.0, 7.0],
            spatializer_enabled: false,
            spatializer: crate::dsp::spatial::ROOM_PRESETS[0].1,
            widen_enabled: false,
            widen: [20.0, 0.3, 0.3, 0.8],
            pitch_enabled: false,
            pitch: 0.0,
            bass_enabled: false,
            bass: 50.0,
            agc_enabled: false,
            agc: 50.0,
        }
    }
}

impl Effects {
    pub fn any_active(&self) -> bool {
        self.autoeq_index > 0
            || self.eq_enabled
            || (self.studio_mode && self.studio_nodes.iter().any(|n| n.gain_db.abs() >= 0.05))
            || (self.bass_enabled && self.bass > 0.0)
            || (self.agc_enabled && self.agc > 0.0)
            || self.compressor_enabled
            || self.spatializer_enabled
            || self.widen_enabled
            || (self.pitch_enabled && self.pitch.abs() >= 0.02)
    }

    pub fn clamped(mut self) -> Self {
        // The old default room (tuned for the previous, much shorter reverb) would now be a
        // ~3 s hall: settings that still hold it get «Habitación», the closest in character.
        if self.spatializer == OLD_DEFAULT_ROOM {
            self.spatializer = crate::dsp::spatial::ROOM_PRESETS[0].1;
        }
        self.eq_preamp = self.eq_preamp.clamp(-20.0, 20.0);
        self.eq_bands.iter_mut().for_each(|b| *b = b.clamp(-20.0, 20.0));
        self.autoeq_index = self.autoeq_index.min(crate::dsp::autoeq::AUTOEQ_PROFILES.len().saturating_sub(1));
        for node in &mut self.studio_nodes {
            node.freq_hz = node.freq_hz.clamp(20.0, 20_000.0).round();
            node.gain_db = ((node.gain_db.clamp(-18.0, 18.0)) * 10.0).round() / 10.0;
            node.q = ((node.q.clamp(0.2, 12.0)) * 100.0).round() / 100.0;
        }
        let clamp = |values: &mut [f32], specs: &[(&str, &str, f32, f32)]| {
            for (value, (_, _, min, max)) in values.iter_mut().zip(specs) {
                *value = value.clamp(*min, *max);
            }
        };
        clamp(&mut self.compressor, &COMPRESSOR_VARS);
        clamp(&mut self.spatializer, &SPATIALIZER_VARS);
        clamp(&mut self.widen, &WIDEN_VARS);
        // Semitones in tenths (1.1, 1.2…): one decimal, no more.
        self.pitch = (self.pitch.clamp(-12.0, 12.0) * 10.0).round() / 10.0;
        self.bass = self.bass.clamp(0.0, 100.0);
        self.agc = self.agc.clamp(0.0, 100.0);
        self
    }

    /// What VLC actually gets: X-Bass folded into the equalizer and the automatic volume into
    /// the compressor (the user's own EQ curve and compressor settings stay untouched).
    pub fn effective(&self) -> Effects {
        let mut fx = self.clone().clamped();
        if fx.bass_enabled && fx.bass > 0.0 {
            let strength = fx.bass / 100.0;
            let (mut bands, preamp) = if fx.eq_enabled { (fx.eq_bands, fx.eq_preamp) } else { ([0.0; EQ_BANDS], EQ_UNITY_PREAMP) };
            for (gain, shape) in bands.iter_mut().zip(BASS_SHAPE) {
                *gain = (*gain + BASS_MAX_DB * strength * shape).clamp(-20.0, 20.0);
            }
            fx.eq_bands = bands;
            fx.eq_preamp = (preamp - BASS_HEADROOM_DB * strength).clamp(-20.0, 20.0);
            fx.eq_enabled = true;
        }
        if fx.agc_enabled {
            let strength = fx.agc / 100.0;
            // Gentle (−12 dB, 2:1) to firm (−30 dB, 8:1), RMS-detected, with makeup gain that
            // brings the levelled music back up to about where it was.
            let threshold = -12.0 - 18.0 * strength;
            let ratio = 2.0 + 6.0 * strength;
            let makeup = (-threshold * (1.0 - 1.0 / ratio) * 0.5).clamp(0.0, 24.0);
            fx.compressor = [0.0, 20.0, 350.0, threshold, ratio, 6.0, makeup];
            fx.compressor_enabled = true;
        }
        // Only what reaches VLC matters for "did anything change".
        fx.bass_enabled = false;
        fx.agc_enabled = false;
        fx
    }

    fn filter_chain(&self) -> String {
        let mut chain = Vec::new();
        if self.eq_enabled {
            chain.push("equalizer");
        }
        if self.compressor_enabled {
            chain.push("compressor");
        }
        if self.widen_enabled {
            chain.push("stereo_widen");
        }
        if self.spatializer_enabled {
            chain.push("spatializer");
        }
        if self.pitch_enabled {
            chain.push("scaletempo_pitch");
        }
        chain.join(":")
    }

    fn eq_bands_string(&self) -> String {
        self.eq_bands.iter().map(|gain| format!("{gain:.1} ")).collect()
    }

    fn float_vars(&self) -> Vec<(&'static str, f32)> {
        let mut vars = vec![("equalizer-preamp", self.eq_preamp), ("pitch-shift", self.pitch)];
        vars.extend(COMPRESSOR_VARS.iter().zip(self.compressor).map(|((name, ..), v)| (*name, v)));
        vars.extend(SPATIALIZER_VARS.iter().zip(self.spatializer).map(|((name, ..), v)| (*name, v)));
        vars.extend(WIDEN_VARS.iter().zip(self.widen).map(|((name, ..), v)| (*name, v)));
        vars
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Hypothesis check: does a second player's volume leak into the first one?
    /// `cargo test -- --ignored volume_isolation --nocapture`
    /// Songs with a beep each second (tone 400 + 50 Hz per second, KODA_BEEPS=folder): what is
    /// heard against what the clock says, from the start and after each jump.
    #[test]
    #[ignore = "plays sound"]
    fn the_clock_matches_what_is_heard() {
        let mut worst = 0.0f64;
        let mut files: Vec<_> = std::fs::read_dir(std::env::var("KODA_BEEPS").unwrap()).unwrap().map(|f| f.unwrap().path()).collect();
        files.sort();
        for file in files {
            let vlc = get().unwrap();
            let player = vlc.player(&MediaSource::File(file.clone()), false).unwrap();
            player.set_volume(0.0);
            player.open(false, Duration::from_secs(10)).unwrap();
            let shared = player.audio_bridge.as_ref().unwrap().shared.clone();
            for (part, (jump, rate)) in [(None, 1.0), (Some(33.4), 1.0), (Some(12.7), 1.0), (None, 1.5), (Some(40.2), 1.0)].into_iter().enumerate() {
                crate::audio_out::TAP.lock().unwrap().clear();
                if rate != 1.0 || part == 4 {
                    player.set_rate(rate);
                }
                if let Some(to) = jump {
                    player.seek(to);
                }
                let mut clock = Vec::new();
                for _ in 0..50 {
                    std::thread::sleep(Duration::from_millis(100));
                    let here = player.time_sec();
                    clock.push((shared.heard_seconds().0, here));
                }
                // Beeps heard: when each one started, and which second its tone says it is.
                let pieces = std::mem::take(&mut *crate::audio_out::TAP.lock().unwrap());
                let sound: Vec<(f64, f32)> = pieces.iter().flat_map(|(at, r, s)| s.iter().enumerate().map(move |(i, v)| (at + i as f64 / *r as f64, *v))).collect();
                let hz = pieces.last().map_or(48_000, |p| p.1) as usize;
                let (mut i, mut gaps) = (0, Vec::new());
                while i + hz / 10 < sound.len() {
                    if sound[i].1.abs() < 0.05 {
                        i += 1;
                        continue;
                    }
                    let beep = &sound[i..i + hz / 20];
                    let turns = beep.windows(2).filter(|w| (w[0].1 < 0.0) != (w[1].1 < 0.0)).count();
                    let second = ((turns as f64 * 10.0 - 400.0) / 50.0).round();
                    let at = sound[i].0;
                    // What the clock said around then.
                    if let Some(near) = clock.iter().min_by(|a, b| (a.0 - at).abs().total_cmp(&(b.0 - at).abs())).filter(|n| (n.0 - at).abs() < 0.2) {
                        gaps.push(((near.1 + (at - near.0) * rate as f64 - second) * 1000.0).round());
                    }
                    i += hz / 2;
                }
                let kept = gaps.iter().skip(1).fold(0.0f64, |m, g| m.max(g.abs()));
                // A FLAC without a seek table may land up to half a second off. In an Ogg Opus file VLC
                // is a steady 73 ms ahead from the first second (the same audio in WebM is not), and
                // the speed change adds its own.
                let limit = match file.extension().and_then(|e| e.to_str()) {
                    Some("flac") => 500.0,
                    Some("opus") => 150.0,
                    _ => 100.0,
                };
                worst = worst.max(kept / limit);
                println!("{} part {part}: clock minus heard, ms: {gaps:?}", file.file_name().unwrap().to_string_lossy());
            }
        }
        assert!(worst < 1.0, "worst: {worst} times its limit");
    }

    #[test]
    #[ignore]
    fn volume_isolation() {
        let songs: Vec<PathBuf> = dirs::audio_dir()
            .map(|d| walkdir::WalkDir::new(d).into_iter().filter_map(Result::ok).filter(|e| crate::library::is_audio(e.path())).take(2).map(|e| e.into_path()).collect())
            .unwrap_or_default();
        let vlc = get().unwrap();
        let a = vlc.player(&MediaSource::File(songs[0].clone()), false).unwrap();
        a.set_volume(0.8);
        a.open(false, Duration::from_secs(5)).unwrap();
        std::thread::sleep(Duration::from_millis(800));
        println!("A playing, A volume = {}", a.volume_percent());
        let b = vlc.player(&MediaSource::File(songs[1].clone()), true).unwrap();
        b.set_volume(0.0);
        b.open(true, Duration::from_secs(5)).unwrap();
        std::thread::sleep(Duration::from_millis(800));
        println!("B prerolled at 0: A volume = {}, B volume = {}", a.volume_percent(), b.volume_percent());
        b.set_volume(0.3);
        std::thread::sleep(Duration::from_millis(500));
        println!("B set to 30: A volume = {}, B volume = {}", a.volume_percent(), b.volume_percent());
    }

    #[test]
    fn chain_lists_only_enabled_filters_in_order() {
        let mut fx = Effects::default();
        assert_eq!(fx.filter_chain(), "");
        fx.eq_enabled = true;
        fx.spatializer_enabled = true;
        fx.pitch_enabled = true;
        fx.pitch = -3.5;
        assert_eq!(fx.filter_chain(), "equalizer:spatializer:scaletempo_pitch");
    }

    #[test]
    fn clamping_uses_vlc_ranges() {
        let mut fx = Effects::default();
        fx.pitch = 40.0;
        fx.compressor[4] = 0.0;
        let fx = fx.clamped();
        assert_eq!(fx.pitch, 12.0);
        assert_eq!(fx.compressor[4], 1.0);
    }

    #[test]
    fn xbass_lifts_the_lows_through_the_equalizer() {
        // Equalizer off: X-Bass alone turns VLC's equalizer on, from unity gain.
        let mut fx = Effects { bass_enabled: true, bass: 100.0, ..Effects::default() };
        let out = fx.effective();
        assert!(out.eq_enabled);
        assert_eq!(out.eq_bands[0], BASS_MAX_DB);
        assert!(out.eq_bands[4..].iter().all(|&gain| gain == 0.0), "voices and highs untouched");
        assert_eq!(out.eq_preamp, EQ_UNITY_PREAMP - BASS_HEADROOM_DB);
        assert_eq!(out.filter_chain(), "equalizer");

        // Equalizer on: the boost goes on top of the user's own curve, which stays as it was.
        fx.eq_enabled = true;
        fx.eq_bands[0] = 3.0;
        fx.eq_bands[9] = -4.0;
        fx.eq_preamp = 10.0;
        fx.bass = 50.0;
        let out = fx.effective();
        assert_eq!(out.eq_bands[0], 3.0 + BASS_MAX_DB * 0.5);
        assert_eq!(out.eq_bands[9], -4.0);
        assert_eq!(out.eq_preamp, 10.0 - BASS_HEADROOM_DB * 0.5);
        assert_eq!(fx.eq_bands[0], 3.0);
    }

    #[test]
    fn automatic_volume_drives_the_compressor_without_touching_its_settings() {
        let mut fx = Effects { agc_enabled: true, agc: 100.0, ..Effects::default() };
        fx.compressor[4] = 13.0;
        let out = fx.effective();
        assert!(out.compressor_enabled);
        assert_eq!(out.compressor[3], -30.0);
        assert_eq!(out.compressor[4], 8.0);
        assert!(out.compressor[6] > 0.0, "makeup gain brings the level back up");
        assert_eq!(fx.compressor[4], 13.0, "the user's compressor is kept for later");
        assert_eq!(out.filter_chain(), "compressor");

        // Off: nothing reaches VLC, and the result compares equal to a plain default.
        let off = Effects { agc: 80.0, bass: 10.0, ..Effects::default() }.effective();
        assert_eq!(off.filter_chain(), "");
        assert_eq!(off.float_vars(), Effects::default().effective().float_vars());
    }

    #[test]
    fn settings_saved_before_the_new_effects_still_load() {
        let old = r#"{"eq_enabled":true,"eq_preamp":4.0,"eq_bands":[7.2,5.6,0,-7.2,-4.8,1.6,8,11.2,12,12],
            "compressor_enabled":false,"compressor":[0.2,25,100,-11,4,5,7],"spatializer_enabled":false,
            "spatializer":[0.85,1,0.4,0.5,0.5],"widen_enabled":false,"widen":[22.5,0.3,0.3,0.8],
            "pitch_enabled":false,"pitch":-3.0}"#;
        let fx: Effects = serde_json::from_str(old).unwrap();
        assert!(fx.eq_enabled);
        assert_eq!(fx.eq_bands[0], 7.2);
        assert!(!fx.bass_enabled && !fx.agc_enabled);
        assert_eq!(fx.bass, 50.0);
    }

    #[test]
    fn preset_names_are_in_spanish() {
        assert_eq!(preset_name_es("Full bass and treble"), "Graves y agudos");
        assert_eq!(preset_name_es("Headphones"), "Audífonos");
        assert_eq!(preset_name_es("Something new"), "Something new");
    }
}
