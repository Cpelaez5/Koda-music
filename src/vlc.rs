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

#[repr(C)]
#[derive(Clone, Copy)]
union VlcValue {
    i_int: i64,
    b_bool: bool,
    f_float: f32,
    psz_string: *const c_char,
    p_address: *mut c_void,
}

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

const VAR_BOOL: c_int = 0x0020;
const VAR_STRING: c_int = 0x0040;
const VAR_FLOAT: c_int = 0x0050;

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

#[allow(non_snake_case)]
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
            let instance = if let Some(&raw) = RAW_INSTANCE.get() {
                raw as Raw
            } else {
                let args: Vec<CString> = ["--no-video", "--quiet", "--no-osd", "--http-reconnect"]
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
            let player = Player { vlc: self, mp, applied_chain: String::new(), callbacks };
            player.declare_effect_vars();
            Ok(player)
        }
    }

    pub fn output_devices(&'static self) -> Vec<(String, String)> {
        // Enumeration needs a player; a throwaway one never opens the device.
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
                    let name = CStr::from_ptr((self.api.libvlc_audio_equalizer_get_preset_name)(index))
                        .to_string_lossy()
                        .into_owned();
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
    applied_chain: String,
    /// Kept alive until VLC has released the media that points at it.
    callbacks: Option<Box<CallbackCtx>>,
}

unsafe impl Send for Player {}

impl Drop for Player {
    fn drop(&mut self) {
        if let Some(ctx) = &self.callbacks {
            ctx.source.cancel();
        }
        unsafe {
            (self.vlc.api.libvlc_media_player_stop)(self.mp);
            (self.vlc.api.libvlc_media_player_release)(self.mp);
        }
        self.callbacks.take();
    }
}

impl Player {
    pub fn play(&self) -> bool {
        unsafe { (self.vlc.api.libvlc_media_player_play)(self.mp) == 0 }
    }
    pub fn set_paused(&self, paused: bool) {
        unsafe { (self.vlc.api.libvlc_media_player_set_pause)(self.mp, paused as c_int) }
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
    pub fn time_sec(&self) -> f64 {
        unsafe { (self.vlc.api.libvlc_media_player_get_time)(self.mp).max(0) as f64 / 1000.0 }
    }
    pub fn length_sec(&self) -> f64 {
        unsafe { (self.vlc.api.libvlc_media_player_get_length)(self.mp).max(0) as f64 / 1000.0 }
    }
    pub fn seek(&self, seconds: f64) {
        unsafe { (self.vlc.api.libvlc_media_player_set_time)(self.mp, (seconds.max(0.0) * 1000.0) as i64) }
    }
    pub fn set_rate(&self, rate: f32) {
        unsafe { (self.vlc.api.libvlc_media_player_set_rate)(self.mp, rate) };
    }
    /// `gain` 0.0…2.0 — VLC amplifies up to 200 %.
    pub fn set_volume(&self, gain: f32) {
        let percent = (gain.clamp(0.0, 2.0) * 100.0).round() as c_int;
        unsafe { (self.vlc.api.libvlc_audio_set_volume)(self.mp, percent) };
    }
    /// What VLC reports the output volume is, in percent (-1 when there is no output yet).
    #[allow(dead_code)]
    pub fn volume_percent(&self) -> i32 {
        unsafe { (self.vlc.api.libvlc_audio_get_volume)(self.mp) }
    }
    pub fn set_device(&self, id: Option<&str>) {
        let id = cstring(id.unwrap_or(""));
        unsafe { (self.vlc.api.libvlc_audio_output_device_set)(self.mp, std::ptr::null(), id.as_ptr()) }
    }

    /// Opens the media and waits until VLC is ready. With `start_paused` (VLC's own
    /// `:start-paused`) the input stops at 0 before any audio is output, so a later unpause starts
    /// from the very first sample; otherwise playback simply starts.
    pub fn open(&self, start_paused: bool, timeout: Duration) -> Result<(), String> {
        if !self.play() {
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

    fn declare_effect_vars(&self) {
        let Some(core) = &self.vlc.core_api else { return };
        unsafe {
            (core.var_Create)(self.mp, c"equalizer-vlcfreqs".as_ptr(), VAR_BOOL);
            for (name, _) in Effects::default().float_vars() {
                (core.var_Create)(self.mp, cstring(name).as_ptr(), VAR_FLOAT);
            }
        }
    }

    unsafe fn set_float(&self, object: Raw, name: &str, value: f32) {
        let Some(core) = &self.vlc.core_api else { return };
        let name = cstring(name);
        (core.var_SetChecked)(object, name.as_ptr(), VAR_FLOAT, VlcValue { f_float: value });
    }

    unsafe fn set_string(&self, object: Raw, name: &str, value: &str) {
        let Some(core) = &self.vlc.core_api else { return };
        let (name, value) = (cstring(name), cstring(value));
        (core.var_SetChecked)(object, name.as_ptr(), VAR_STRING, VlcValue { psz_string: value.as_ptr() });
    }

    /// The live `audio output` child of this player, if it has been created yet.
    unsafe fn with_aout(&self, apply: impl FnOnce(Raw)) {
        let Some(core) = &self.vlc.core_api else { return };
        let list = (core.vlc_list_children)(self.mp);
        if list.is_null() {
            return;
        }
        let children = std::slice::from_raw_parts((*list).p_values, (*list).i_count.max(0) as usize);
        let aout = children.iter().map(|value| value.p_address).find(|&object| {
            // `vlc_common_members.object_type` is the first field of every VLC object.
            let kind = *(object as *const *const c_char);
            !kind.is_null() && CStr::from_ptr(kind).to_bytes() == b"audio output"
        });
        if let Some(aout) = aout {
            apply(aout);
        }
        (core.vlc_list_release)(list);
    }

    /// Pushes every effect parameter. Moving a slider retunes the running filter in place; only
    /// switching an effect on or off rebuilds VLC's filter chain (as VLC's own checkboxes do).
    /// When `libvlccore` internal symbols are unavailable (e.g. Android `libvlc.so`), falls back to
    /// the public VLC 3 equalizer API (`libvlc_media_player_set_equalizer`).
    pub fn apply_effects(&mut self, effects: &Effects) {
        if self.vlc.core_api.is_none() {
            unsafe {
                if effects.eq_enabled {
                    let eq = (self.vlc.api.libvlc_audio_equalizer_new)();
                    if !eq.is_null() {
                        (self.vlc.api.libvlc_audio_equalizer_set_preamp)(eq, effects.eq_preamp);
                        for (band, &amp) in effects.eq_bands.iter().enumerate() {
                            (self.vlc.api.libvlc_audio_equalizer_set_amp_at_index)(eq, amp, band as u32);
                        }
                        (self.vlc.api.libvlc_media_player_set_equalizer)(self.mp, eq);
                        (self.vlc.api.libvlc_audio_equalizer_release)(eq);
                    }
                } else {
                    (self.vlc.api.libvlc_media_player_set_equalizer)(self.mp, std::ptr::null_mut());
                }
            }
            return;
        }
        let chain = effects.filter_chain();
        let bands = effects.eq_bands_string();
        unsafe {
            let objects = |player: &Self, target: Raw| {
                for (name, value) in effects.float_vars() {
                    player.set_float(target, name, value);
                }
                player.set_string(target, "equalizer-bands", &bands);
            };
            objects(self, self.mp);
            self.set_string(self.mp, "audio-filter", &chain);
            let rebuild = chain != self.applied_chain;
            self.with_aout(|aout| {
                objects(self, aout);
                if rebuild {
                    self.set_string(aout, "audio-filter", &chain);
                }
            });
        }
        self.applied_chain = chain;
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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Effects {
    pub eq_enabled: bool,
    pub eq_preamp: f32,
    pub eq_bands: [f32; EQ_BANDS],
    pub compressor_enabled: bool,
    pub compressor: [f32; 7],
    pub spatializer_enabled: bool,
    pub spatializer: [f32; 5],
    pub widen_enabled: bool,
    pub widen: [f32; 4],
    pub pitch_enabled: bool,
    /// Semitones, −12.0…+12.0 (`scaletempo_pitch`).
    pub pitch: f32,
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
pub const SPATIALIZER_VARS: [(&str, &str, f32, f32); 5] = [
    ("spatializer-roomsize", "Tamaño", 0.0, 1.1),
    ("spatializer-width", "Anchura", 0.0, 1.0),
    ("spatializer-wet", "Húmedo", 0.0, 1.0),
    ("spatializer-dry", "Seco", 0.0, 1.0),
    ("spatializer-damp", "Amortiguación", 0.0, 1.0),
];
pub const WIDEN_VARS: [(&str, &str, f32, f32); 4] = [
    ("stereowiden-delay", "Retardo (ms)", 1.0, 100.0),
    ("stereowiden-feedback", "Realimentación", 0.0, 0.9),
    ("stereowiden-crossfeed", "Crossfeed", 0.0, 0.8),
    ("stereowiden-dry-mix", "Mezcla seca", 0.0, 1.0),
];

impl Default for Effects {
    fn default() -> Self {
        Self {
            eq_enabled: false,
            eq_preamp: 12.0,
            eq_bands: [0.0; EQ_BANDS],
            compressor_enabled: false,
            compressor: [0.2, 25.0, 100.0, -11.0, 4.0, 5.0, 7.0],
            spatializer_enabled: false,
            spatializer: [0.85, 1.0, 0.4, 0.5, 0.5],
            widen_enabled: false,
            widen: [20.0, 0.3, 0.3, 0.8],
            pitch_enabled: false,
            pitch: 0.0,
        }
    }
}

impl Effects {
    pub fn clamped(mut self) -> Self {
        self.eq_preamp = self.eq_preamp.clamp(-20.0, 20.0);
        self.eq_bands.iter_mut().for_each(|b| *b = b.clamp(-20.0, 20.0));
        let clamp = |values: &mut [f32], specs: &[(&str, &str, f32, f32)]| {
            for (value, (_, _, min, max)) in values.iter_mut().zip(specs) {
                *value = value.clamp(*min, *max);
            }
        };
        clamp(&mut self.compressor, &COMPRESSOR_VARS);
        clamp(&mut self.spatializer, &SPATIALIZER_VARS);
        clamp(&mut self.widen, &WIDEN_VARS);
        self.pitch = self.pitch.clamp(-12.0, 12.0);
        self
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
}
