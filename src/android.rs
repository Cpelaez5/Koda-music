//! Android runtime bridge (JNI): LibVLC instance handoff, NewPipeExtractor audio URLs,
//! MediaSession foreground service updates, MediaStore directories, WindowInsets, Back button,
//! and PackageInstaller / FileProvider APK updates.

use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Mutex, OnceLock};
use std::time::Duration;

use jni::objects::{JByteArray, JClass, JObject, JString, JValue, JValueOwned, Reference as _};
use jni::refs::Global;
use jni::sys::{jboolean, jfloat, jint, jlong, JNI_FALSE, JNI_TRUE};
use jni::vm::JavaVM;
use jni::{jni_sig, jni_str, Env, EnvUnowned};

use crate::engine::Command;
use crate::{paths, vlc, with_app};

struct BridgeState {
    vm: JavaVM,
    bridge_class: Global<JClass<'static>>,
    activity: Global<JObject<'static>>,
}

static STATE: OnceLock<BridgeState> = OnceLock::new();
static LAST_INSETS: Mutex<(f32, f32, f32, f32)> = Mutex::new((0.0, 0.0, 0.0, 0.0));
static LAST_MEDIA: Mutex<Option<(String, String, String, i64, i64, bool, String)>> = Mutex::new(None);

fn store_insets(top: f32, bottom: f32, left: f32, right: f32) {
    if let Ok(mut guard) = LAST_INSETS.lock() {
        *guard = (top.max(0.0), bottom.max(0.0), left.max(0.0), right.max(0.0));
    }
}

pub fn current_insets() -> (f32, f32, f32, f32) {
    LAST_INSETS.lock().map(|g| *g).unwrap_or((0.0, 0.0, 0.0, 0.0))
}

fn jstring_from_val(env: &Env<'_>, val: JValueOwned<'_>) -> Result<String, String> {
    match val {
        JValueOwned::Object(obj) => {
            if obj.is_null() {
                return Ok(String::new());
            }
            let cast = env.as_cast::<JString>(&obj).map_err(|e| format!("JNI string cast: {e}"))?;
            cast.try_to_string(env).map_err(|e| format!("JNI string read: {e}"))
        }
        other => Err(format!("Tipo JNI inesperado: {}", other.type_name())),
    }
}

/// Initializes paths, Kotlin `KodaBridge`, and the shared `LibVLC` instance at app startup.
pub fn init_runtime(app: &slint::android::AndroidApp) {
    let fallback_root = app.internal_data_path().unwrap_or_else(|| PathBuf::from("/data/user/0/com.koda.player/files"));
    let fallback_cache = fallback_root.join("cache");

    let vm_ptr = app.vm_as_ptr();
    let act_ptr = app.activity_as_ptr();
    if vm_ptr.is_null() || act_ptr.is_null() {
        let _ = paths::init_roots(fallback_root.clone(), fallback_cache, fallback_root);
        return;
    }

    let vm = unsafe { JavaVM::from_raw(vm_ptr.cast()) };
    let init_res: Result<(), jni::errors::Error> = vm.attach_current_thread(|env| {
        let act_local = ManuallyDrop::new(unsafe { JObject::from_raw(env, act_ptr.cast()) });
        let activity = env.new_global_ref(&*act_local)?;

        let loader_val = env.call_method(
            activity.as_ref(),
            jni_str!("getClassLoader"),
            jni_sig!("()Ljava/lang/ClassLoader;"),
            &[],
        )?;
        let JValueOwned::Object(loader_obj) = loader_val else {
            return Err(jni::errors::Error::NullPtr("getClassLoader"));
        };
        let cls_name = JString::from_str(env, "com.koda.player.KodaBridge")?;
        let cls_val = env.call_method(
            &loader_obj,
            jni_str!("loadClass"),
            jni_sig!("(Ljava/lang/String;)Ljava/lang/Class;"),
            &[JValue::Object(cls_name.as_ref())],
        )?;
        let JValueOwned::Object(cls_obj) = cls_val else {
            return Err(jni::errors::Error::NullPtr("loadClass KodaBridge"));
        };
        let bridge_local = unsafe { JClass::kind_from_raw(cls_obj.into_raw()) };
        let bridge_class = env.new_global_ref(&bridge_local)?;

        let info_val = env.call_static_method(
            &bridge_class,
            jni_str!("initApp"),
            jni_sig!("(Landroid/app/Activity;)Ljava/lang/String;"),
            &[JValue::Object(activity.as_ref())],
        )?;
        if let Ok(info) = jstring_from_val(env, info_val) {
            let mut lines = info.lines();
            let files_dir = lines.next().filter(|s| !s.is_empty()).map(PathBuf::from);
            let cache_dir = lines.next().filter(|s| !s.is_empty()).map(PathBuf::from);
            let vlc_ptr = lines.next().and_then(|s| s.trim().parse::<usize>().ok()).unwrap_or(0);
            let inset_line = lines.next();
            if let Some(session) = lines.next().and_then(|s| s.trim().parse::<i64>().ok()) {
                vlc::set_audio_session(session);
            }
            if let Some(inset_line) = inset_line {
                let parts: Vec<f32> = inset_line
                    .split(',')
                    .filter_map(|s| s.trim().parse::<f32>().ok())
                    .collect();
                if parts.len() == 4 {
                    store_insets(parts[0], parts[1], parts[2], parts[3]);
                }
            }
            if let (Some(files), Some(cache)) = (files_dir, cache_dir) {
                let _ = paths::init_roots(files.clone(), cache, files);
            }
            if vlc_ptr != 0 {
                let _ = vlc::init_from_raw(vlc_ptr as *mut c_void);
            }
        }

        let _ = STATE.set(BridgeState {
            vm: vm.clone(),
            bridge_class,
            activity,
        });
        Ok(())
    });
    let _ = init_res;
    let _ = paths::init_roots(fallback_root.clone(), fallback_cache, fallback_root);
}

fn with_bridge<T>(
    f: impl FnOnce(&mut Env<'_>, &JClass<'static>, &JObject<'static>) -> Result<T, String>,
) -> Result<T, String> {
    let state = STATE.get().ok_or_else(|| "Android bridge no inicializado".to_string())?;
    let outer: Result<Result<T, String>, jni::errors::Error> =
        state.vm.attach_current_thread(|env| Ok(f(env, state.bridge_class.as_ref(), state.activity.as_ref())));
    match outer {
        Ok(inner) => inner,
        Err(err) => Err(format!("JNI attach: {err}")),
    }
}

/// Woken with Koda closed there is no activity, only Kotlin's side: enough to open what is sealed.
static ALONE: OnceLock<(JavaVM, Global<JClass<'static>>)> = OnceLock::new();

/// Seals (`seal`) or opens bytes with the Android Keystore key (see `vault`). Base64 across JNI.
pub fn vault(input: &[u8], seal: bool) -> Option<Vec<u8>> {
    use base64::Engine as _;
    let b64 = base64::engine::general_purpose::STANDARD;
    let encoded = b64.encode(input);
    let ask = |env: &mut Env<'_>, bridge: &JClass<'static>| -> Result<String, String> {
        let arg = JString::from_str(env, &encoded).map_err(|e| e.to_string())?;
        let val = env
            .call_static_method(
                bridge,
                if seal { jni_str!("vaultSeal") } else { jni_str!("vaultOpen") },
                jni_sig!("(Ljava/lang/String;)Ljava/lang/String;"),
                &[JValue::Object(arg.as_ref())],
            )
            .map_err(|e| e.to_string())?;
        jstring_from_val(env, val)
    };
    let out = match (STATE.get(), ALONE.get()) {
        (None, Some((vm, bridge))) => vm.attach_current_thread(|env| Ok::<_, jni::errors::Error>(ask(env, bridge.as_ref()))).ok()?,
        _ => with_bridge(|env, bridge, _| ask(env, bridge)),
    }
    .ok()?;
    (!out.is_empty()).then(|| b64.decode(out).ok()).flatten()
}

/// Resolves a YouTube song's audio streams, best first, as `(user_agent, stream_url)` pairs
/// through Kotlin's `NewPipeExtractor`. Never empty.
pub fn resolve_youtube_audio(video_id: &str, prefer_opus: bool) -> Result<Vec<(String, String)>, String> {
    with_bridge(|env, bridge, _| {
        let id = JString::from_str(env, video_id).map_err(|e| e.to_string())?;
        let val = env
            .call_static_method(
                bridge,
                jni_str!("resolveYouTubeAudio"),
                jni_sig!("(Ljava/lang/String;Z)Ljava/lang/String;"),
                &[JValue::Object(id.as_ref()), JValue::Bool(if prefer_opus { JNI_TRUE } else { JNI_FALSE })],
            )
            .map_err(|e| format!("Error llamando a NewPipeExtractor: {e}"))?;
        let res = jstring_from_val(env, val)?;
        if let Some(payload) = res.strip_prefix("OK:") {
            let streams: Vec<(String, String)> = payload
                .lines()
                .filter_map(|line| line.split_once('\t'))
                .filter(|(_, url)| !url.is_empty())
                .map(|(ua, url)| (ua.to_string(), url.to_string()))
                .collect();
            if !streams.is_empty() {
                return Ok(streams);
            }
        }
        Err(res.strip_prefix("ERR:").unwrap_or(&res).to_string())
    })
}

/// Downloads a YouTube audio stream via Kotlin's chunked `OkHttpClient` with client-matched `User-Agent`
/// and automatic stream fallback. Returns `(extension, saved_path)`.
pub fn download_youtube_audio(video_id: &str, prefer_opus: bool, dest_base: &Path) -> Result<(String, PathBuf), String> {
    with_bridge(|env, bridge, _| {
        let id = JString::from_str(env, video_id).map_err(|e| e.to_string())?;
        let dest = JString::from_str(env, dest_base.to_string_lossy().as_ref()).map_err(|e| e.to_string())?;
        let val = env
            .call_static_method(
                bridge,
                jni_str!("downloadYouTubeAudio"),
                jni_sig!("(Ljava/lang/String;ZLjava/lang/String;)Ljava/lang/String;"),
                &[
                    JValue::Object(id.as_ref()),
                    JValue::Bool(if prefer_opus { JNI_TRUE } else { JNI_FALSE }),
                    JValue::Object(dest.as_ref()),
                ],
            )
            .map_err(|e| format!("Error descargando con NewPipeExtractor: {e}"))?;
        let res = jstring_from_val(env, val)?;
        if let Some(payload) = res.strip_prefix("OK:") {
            if let Some((ext, path)) = payload.split_once('\t') {
                if !path.is_empty() {
                    return Ok((ext.to_string(), PathBuf::from(path)));
                }
            }
        }
        Err(res.strip_prefix("ERR:").unwrap_or(&res).to_string())
    })
}

/// Updates Android's `MediaSessionService` notification and lock-screen metadata (throttled on position ticks).
pub fn update_media_session(
    title: &str,
    artist: &str,
    album: &str,
    duration_ms: i64,
    position_ms: i64,
    playing: bool,
    art: &str,
) {
    if let Ok(mut guard) = LAST_MEDIA.lock() {
        if let Some((lt, la, lal, ldur, lpos, lplay, lart)) = guard.as_ref() {
            if lt == title
                && la == artist
                && lal == album
                && *lplay == playing
                && lart == art
                && (ldur - duration_ms).abs() < 1000
                && (lpos - position_ms).abs() < 5000
            {
                return;
            }
        }
        *guard = Some((
            title.to_string(),
            artist.to_string(),
            album.to_string(),
            duration_ms,
            position_ms,
            playing,
            art.to_string(),
        ));
    }
    let _ = with_bridge(|env, bridge, _| {
        let j_title = JString::from_str(env, title).map_err(|e| e.to_string())?;
        let j_artist = JString::from_str(env, artist).map_err(|e| e.to_string())?;
        let j_album = JString::from_str(env, album).map_err(|e| e.to_string())?;
        let j_art = JString::from_str(env, art).map_err(|e| e.to_string())?;
        env.call_static_method(
            bridge,
            jni_str!("updatePlayback"),
            jni_sig!("(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;JJZLjava/lang/String;)V"),
            &[
                JValue::Object(j_title.as_ref()),
                JValue::Object(j_artist.as_ref()),
                JValue::Object(j_album.as_ref()),
                JValue::Long(duration_ms),
                JValue::Long(position_ms),
                JValue::Bool(if playing { JNI_TRUE } else { JNI_FALSE }),
                JValue::Object(j_art.as_ref()),
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    });
}

/// Routes hardware Volume Up / Volume Down keys (foreground & lock-screen MediaSession) to
/// Koda Connect PC volume whenever Remote Control mode is active.
pub fn set_remote_volume_state(active: bool, volume_pct: i32) {
    let _ = with_bridge(|env, bridge, _| {
        env.call_static_method(
            bridge,
            jni_str!("setRemoteVolumeState"),
            jni_sig!("(ZI)V"),
            &[
                JValue::Bool(if active { JNI_TRUE } else { JNI_FALSE }),
                JValue::Int(volume_pct.clamp(0, 150)),
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    });
}

/// Keeps the phone awake and reachable (or lets it sleep) while another Koda may control it.
pub fn set_hosting(active: bool) {
    let _ = with_bridge(|env, bridge, _| {
        env.call_static_method(bridge, jni_str!("setHosting"), jni_sig!("(Z)V"), &[JValue::Bool(if active { JNI_TRUE } else { JNI_FALSE })])
            .map_err(|e| e.to_string())?;
        Ok(())
    });
}

/// The phone's own music volume, 0 to 100.
pub fn music_volume() -> f32 {
    with_bridge(|env, bridge, _| {
        let val = env.call_static_method(bridge, jni_str!("musicVolume"), jni_sig!("()I"), &[]).map_err(|e| e.to_string())?;
        match val {
            JValueOwned::Int(percent) => Ok(percent as f32),
            _ => Err("musicVolume".into()),
        }
    })
    .unwrap_or(100.0)
}

pub fn set_music_volume(percent: f32) {
    let _ = with_bridge(|env, bridge, _| {
        env.call_static_method(bridge, jni_str!("setMusicVolume"), jni_sig!("(I)V"), &[JValue::Int(percent.round() as i32)]).map_err(|e| e.to_string())?;
        Ok(())
    });
}

/// What the user calls this phone.
pub fn device_name() -> Option<String> {
    with_bridge(|env, bridge, _| {
        let val = env.call_static_method(bridge, jni_str!("deviceName"), jni_sig!("()Ljava/lang/String;"), &[]).map_err(|e| e.to_string())?;
        jstring_from_val(env, val)
    })
    .ok()
}

/// Keeps Android's back gesture off the fast-scroll handle: the band `top..bottom` (physical px)
/// on the right edge, or none when `bottom <= top`.
pub fn set_scroll_handle_zone(top: i32, bottom: i32, width: i32) {
    static LAST: Mutex<(i32, i32)> = Mutex::new((0, 0));
    if let Ok(mut last) = LAST.lock() {
        // While it moves, whole steps only: one call per frame would flood the UI thread.
        let hidden = bottom <= top;
        if (hidden && last.1 <= last.0) || (!hidden && (last.0 - top).abs() < 24 && (last.1 - bottom).abs() < 24) {
            return;
        }
        *last = if hidden { (0, 0) } else { (top, bottom) };
    }
    let _ = with_bridge(|env, bridge, _| {
        env.call_static_method(
            bridge,
            jni_str!("setScrollHandleZone"),
            jni_sig!("(III)V"),
            &[JValue::Int(top), JValue::Int(bottom), JValue::Int(width)],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    });
}

/// Discovers readable music directories via `MediaStore` / public Music & Download folders.
pub fn music_dirs() -> Vec<PathBuf> {
    with_bridge(|env, bridge, _| {
        let val = env
            .call_static_method(
                bridge,
                jni_str!("getMusicDirs"),
                jni_sig!("()Ljava/lang/String;"),
                &[],
            )
            .map_err(|e| e.to_string())?;
        let raw = jstring_from_val(env, val)?;
        Ok(raw
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .collect())
    })
    .unwrap_or_default()
}

pub fn has_audio_permission() -> bool {
    with_bridge(|env, bridge, _| {
        let val = env
            .call_static_method(bridge, jni_str!("hasAudioPermission"), jni_sig!("()Z"), &[])
            .map_err(|e| e.to_string())?;
        Ok(matches!(val, JValueOwned::Bool(ok) if ok == JNI_TRUE))
    })
    .unwrap_or(false)
}

pub fn notices_allowed() -> bool {
    with_bridge(|env, bridge, _| {
        let val = env.call_static_method(bridge, jni_str!("noticesAllowed"), jni_sig!("()Z"), &[]).map_err(|e| e.to_string())?;
        Ok(matches!(val, JValueOwned::Bool(ok) if ok == JNI_TRUE))
    })
    .unwrap_or(true)
}

pub fn open_notice_settings() {
    let _ = with_bridge(|env, bridge, _| {
        env.call_static_method(bridge, jni_str!("openNoticeSettings"), jni_sig!("()V"), &[]).map_err(|e| e.to_string())?;
        Ok(())
    });
}

/// The text size chosen in the phone's settings.
pub fn text_scale() -> f32 {
    with_bridge(|env, bridge, _| {
        let val = env.call_static_method(bridge, jni_str!("textScale"), jni_sig!("()F"), &[]).map_err(|e| e.to_string())?;
        Ok(if let JValueOwned::Float(scale) = val { scale } else { 1.0 })
    })
    .unwrap_or(1.0)
}

pub fn request_storage_permission() {
    let _ = with_bridge(|env, bridge, _| {
        env.call_static_method(bridge, jni_str!("requestAudioPermission"), jni_sig!("()V"), &[])
            .map_err(|e| e.to_string())?;
        Ok(())
    });
}

/// Asks only for what is about to be used: to read the music, to show notices, or both.
pub fn request_permissions(music: bool, notices: bool) {
    let flag = |on: bool| JValue::Bool(if on { JNI_TRUE } else { JNI_FALSE });
    let _ = with_bridge(|env, bridge, _| {
        env.call_static_method(bridge, jni_str!("requestPermissions"), jni_sig!("(ZZ)V"), &[flag(music), flag(notices)])
            .map_err(|e| e.to_string())?;
        Ok(())
    });
}

pub fn request_insets_refresh() {
    let _ = with_bridge(|env, bridge, _| {
        env.call_static_method(bridge, jni_str!("requestInsetsRefresh"), jni_sig!("()V"), &[])
            .map_err(|e| e.to_string())?;
        Ok(())
    });
}

pub fn copy_to_clipboard(text: &str) -> Result<(), String> {
    with_bridge(|env, bridge, _| {
        let j_text = JString::from_str(env, text).map_err(|e| e.to_string())?;
        let val = env
            .call_static_method(
                bridge,
                jni_str!("copyToClipboard"),
                jni_sig!("(Ljava/lang/String;)Z"),
                &[JValue::Object(j_text.as_ref())],
            )
            .map_err(|e| e.to_string())?;
        match val {
            JValueOwned::Bool(ok) if ok == JNI_TRUE => Ok(()),
            _ => Err("El sistema rechazó copiar al portapapeles".into()),
        }
    })
}

/// The system's picture chooser. The answer comes to `nativeOnPicture`; no permission is needed.
pub fn pick_picture() -> Result<(), String> {
    with_bridge(|env, bridge, _| {
        match env.call_static_method(bridge, jni_str!("pickPicture"), jni_sig!("()Z"), &[]).map_err(|e| e.to_string())? {
            JValueOwned::Bool(ok) if ok == JNI_TRUE => Ok(()),
            _ => Err("No se pudo abrir la galería".into()),
        }
    })
}

/// Koda's own QR reader. What it reads comes back through `nativeOpenLink`, after `SCANNED`.
pub fn scan_qr() -> Result<(), String> {
    with_bridge(|env, bridge, _| {
        match env.call_static_method(bridge, jni_str!("scanQr"), jni_sig!("()Z"), &[]).map_err(|e| e.to_string())? {
            JValueOwned::Bool(ok) if ok == JNI_TRUE => Ok(()),
            _ => Err("No se pudo abrir la cámara".into()),
        }
    })
}

fn call_with_text(method: &'static jni::strings::JNIStr, text: &str) -> Result<(), String> {
    with_bridge(|env, bridge, _| {
        let j_text = JString::from_str(env, text).map_err(|e| e.to_string())?;
        env.call_static_method(bridge, method, jni_sig!("(Ljava/lang/String;)V"), &[JValue::Object(j_text.as_ref())]).map(|_| ()).map_err(|e| e.to_string())
    })
}

/// A notice of the system, unless Koda is on screen.
pub fn post_notice(id: &str, place: &str, kind: &str, title: &str, text: &str) {
    let _ = call_with_text(jni_str!("postNotice"), &serde_json::json!({"id": id, "place": place, "kind": kind, "title": title, "text": text}).to_string());
}

/// How the notices are, and whether to look for new versions once a day with Koda closed.
pub fn notice_settings(watch: bool, sound: bool, hide: bool, (from, to): (i32, i32)) {
    let _ = call_with_text(jni_str!("noticeSettings"), &serde_json::json!({"watch": watch, "sound": sound, "hide": hide, "from": from, "to": to}).to_string());
}

/// Asks Google where it can wake this phone, for the relay with this key. It answers to `nativeOnPhone`.
pub fn ask_phone(key: &str) {
    let _ = call_with_text(jni_str!("askPhone"), key);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_koda_player_KodaBridge_nativeOnPhone<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    token: JString<'caller>,
) {
    let _ = unowned_env.with_env(|env| -> Result<(), jni::errors::Error> {
        let token = token.try_to_string(env)?;
        let _ = slint::invoke_from_event_loop(move || with_app(|app| app.phone_got(token)));
        Ok(())
    });
}

/// Google woke the phone. Blocks a few seconds, not on the main thread. Returns the notices to show as a JSON
/// list; empty when Koda is there and shows them itself, "?" when it could not look.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_koda_player_KodaBridge_nativeWoken<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    class: JClass<'caller>,
    files: JString<'caller>,
    cache: JString<'caller>,
) -> jni::sys::jstring {
    let (heard, app) = mpsc::channel();
    let _ = slint::invoke_from_event_loop(move || {
        with_app(|app| {
            app.pals_woken();
            let _ = heard.send(());
        })
    });
    let here = app.recv_timeout(Duration::from_secs(2)).is_ok();
    unowned_env
        .with_env(|env| -> Result<jni::sys::jstring, jni::errors::Error> {
            let answer = if here {
                // The system lets it work while this lasts.
                std::thread::sleep(Duration::from_secs(6));
                String::new()
            } else {
                let (files, cache) = (PathBuf::from(files.try_to_string(env)?), PathBuf::from(cache.try_to_string(env)?));
                let _ = paths::init_roots(files.clone(), cache, files);
                if ALONE.get().is_none() {
                    // SAFETY: a local reference to the class this method was called on.
                    let class = unsafe { JClass::kind_from_raw(class.into_raw()) };
                    let _ = ALONE.set((env.get_java_vm()?, env.new_global_ref(&class)?));
                }
                crate::friends_ui::look().unwrap_or_else(|| "?".into())
            };
            Ok(JString::from_str(env, answer)?.into_raw())
        })
        .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

/// Before the id of a notice that was pressed.
const NOTICE: &str = "notice:";

/// Before what the reader found: whoever scans it already means to go in.
const SCANNED: &str = "scan:";

/// The system's "share with" sheet.
pub fn share_text(text: &str) -> Result<(), String> {
    with_bridge(|env, bridge, _| {
        let j_text = JString::from_str(env, text).map_err(|e| e.to_string())?;
        let val = env
            .call_static_method(
                bridge,
                jni_str!("shareText"),
                jni_sig!("(Ljava/lang/String;)Z"),
                &[JValue::Object(j_text.as_ref())],
            )
            .map_err(|e| e.to_string())?;
        match val {
            JValueOwned::Bool(ok) if ok == JNI_TRUE => Ok(()),
            _ => Err("No se pudo abrir el menú de compartir".into()),
        }
    })
}

/// The same sheet with a picture; the text goes along for the apps that take it.
pub fn share_picture(file: &Path, text: &str) -> Result<(), String> {
    with_bridge(|env, bridge, _| {
        let j_file = JString::from_str(env, file.to_string_lossy().as_ref()).map_err(|e| e.to_string())?;
        let j_text = JString::from_str(env, text).map_err(|e| e.to_string())?;
        let val = env
            .call_static_method(
                bridge,
                jni_str!("sharePicture"),
                jni_sig!("(Ljava/lang/String;Ljava/lang/String;)Z"),
                &[JValue::Object(j_file.as_ref()), JValue::Object(j_text.as_ref())],
            )
            .map_err(|e| e.to_string())?;
        match val {
            JValueOwned::Bool(ok) if ok == JNI_TRUE => Ok(()),
            _ => Err("no se pudo abrir el menú de compartir".into()),
        }
    })
}

pub fn save_to_music_library(staged_path: &Path, display_name: &str, mime_type: &str) -> Result<PathBuf, String> {
    with_bridge(|env, bridge, _| {
        let j_src = JString::from_str(env, staged_path.to_string_lossy().as_ref()).map_err(|e| e.to_string())?;
        let j_name = JString::from_str(env, display_name).map_err(|e| e.to_string())?;
        let j_mime = JString::from_str(env, mime_type).map_err(|e| e.to_string())?;
        let val = env
            .call_static_method(
                bridge,
                jni_str!("saveToMusicLibrary"),
                jni_sig!("(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;"),
                &[
                    JValue::Object(j_src.as_ref()),
                    JValue::Object(j_name.as_ref()),
                    JValue::Object(j_mime.as_ref()),
                ],
            )
            .map_err(|e| format!("Error guardando en MediaStore: {e}"))?;
        let res = jstring_from_val(env, val)?;
        if let Some(path) = res.strip_prefix("OK:") {
            if !path.is_empty() {
                return Ok(PathBuf::from(path));
            }
        }
        Err(res.strip_prefix("ERR:").unwrap_or(&res).to_string())
    })
}

/// Puts a picture in the gallery (Pictures/Koda).
pub fn save_picture(staged_path: &Path, display_name: &str) -> Result<(), String> {
    with_bridge(|env, bridge, _| {
        let j_src = JString::from_str(env, staged_path.to_string_lossy().as_ref()).map_err(|e| e.to_string())?;
        let j_name = JString::from_str(env, display_name).map_err(|e| e.to_string())?;
        let val = env
            .call_static_method(
                bridge,
                jni_str!("savePicture"),
                jni_sig!("(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;"),
                &[JValue::Object(j_src.as_ref()), JValue::Object(j_name.as_ref())],
            )
            .map_err(|e| e.to_string())?;
        let res = jstring_from_val(env, val)?;
        if res == "OK" { Ok(()) } else { Err(res) }
    })
}

/// Starts Android's `Visualizer` on Koda's audio session. Returns `(sample rate, capture size)`.
/// Without the microphone permission (Android requires it for any Visualizer) it asks for it and
/// fails; granting it calls `nativeOnVisualizerPermission`, which retries.
pub fn visualizer_start() -> Result<(u32, usize), String> {
    with_bridge(|env, bridge, _| {
        let val = env
            .call_static_method(bridge, jni_str!("visualizerStart"), jni_sig!("()Ljava/lang/String;"), &[])
            .map_err(|e| format!("Visualizador: {e}"))?;
        let res = jstring_from_val(env, val)?;
        if let Some(payload) = res.strip_prefix("OK:") {
            let mut parts = payload.split(',').map(|p| p.trim().parse::<u32>().unwrap_or(0));
            let rate = parts.next().unwrap_or(0);
            let size = parts.next().unwrap_or(0) as usize;
            if rate > 0 && size > 0 {
                return Ok((rate, size));
            }
        }
        if res == "PERMISSION" {
            return Err(PERMISSION_NEEDED.into());
        }
        Err(res.strip_prefix("ERR:").unwrap_or(&res).to_string())
    })
}

/// What the visualizer says while Android's microphone permission is missing.
pub const PERMISSION_NEEDED: &str = "Android pide el permiso de micrófono para el visualizador: Koda solo lee el sonido que él mismo reproduce, no graba nada";

pub fn visualizer_stop() {
    let _ = with_bridge(|env, bridge, _| {
        env.call_static_method(bridge, jni_str!("visualizerStop"), jni_sig!("()V"), &[]).map_err(|e| e.to_string())?;
        Ok(())
    });
}

/// Opens the microphone at 16 kHz mono (`recognize`). Fails with "PERMISSION" after asking for it.
pub fn mic_start() -> Result<(), String> {
    with_bridge(|env, bridge, _| {
        let val = env.call_static_method(bridge, jni_str!("micStart"), jni_sig!("()Ljava/lang/String;"), &[]).map_err(|e| e.to_string())?;
        let res = jstring_from_val(env, val)?;
        if res == "OK" { Ok(()) } else { Err(res) }
    })
}

/// What the microphone heard since the last time.
pub fn mic_read(out: &mut Vec<f32>) {
    let _ = with_bridge(|env, bridge, _| {
        let val = env.call_static_method(bridge, jni_str!("micRead"), jni_sig!("()[B"), &[]).map_err(|e| e.to_string())?;
        let JValueOwned::Object(obj) = val else { return Ok(()) };
        if obj.is_null() {
            return Ok(());
        }
        let array = env.as_cast::<JByteArray>(&obj).map_err(|e| e.to_string())?;
        let bytes = env.convert_byte_array(&*array).map_err(|e| e.to_string())?;
        out.extend(bytes.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0));
        Ok(())
    });
}

pub fn mic_stop() {
    let _ = with_bridge(|env, bridge, _| {
        env.call_static_method(bridge, jni_str!("micStop"), jni_sig!("()V"), &[]).map_err(|e| e.to_string())?;
        Ok(())
    });
}

/// The latest waveform of Koda's audio (8-bit unsigned PCM from Android), as -1..1 into `out`.
pub fn visualizer_waveform(out: &mut Vec<f32>) -> bool {
    with_bridge(|env, bridge, _| {
        let val = env
            .call_static_method(bridge, jni_str!("visualizerWaveform"), jni_sig!("()[B"), &[])
            .map_err(|e| e.to_string())?;
        let JValueOwned::Object(obj) = val else { return Ok(false) };
        if obj.is_null() {
            return Ok(false);
        }
        let array = env.as_cast::<JByteArray>(&obj).map_err(|e| e.to_string())?;
        let bytes = env.convert_byte_array(&*array).map_err(|e| e.to_string())?;
        out.clear();
        out.extend(bytes.iter().map(|&b| (b as f32 - 128.0) / 128.0));
        Ok(true)
    })
    .unwrap_or(false)
}

pub fn install_apk(apk_path: &Path) -> Result<String, String> {
    with_bridge(|env, bridge, _| {
        let j_path = JString::from_str(env, apk_path.to_string_lossy().as_ref()).map_err(|e| e.to_string())?;
        let val = env
            .call_static_method(
                bridge,
                jni_str!("installApk"),
                jni_sig!("(Ljava/lang/String;)Ljava/lang/String;"),
                &[JValue::Object(j_path.as_ref())],
            )
            .map_err(|e| format!("No se pudo abrir el instalador APK: {e}"))?;
        let status = jstring_from_val(env, val)?;
        if status == "OK" {
            Ok(String::new())
        } else if let Some(msg) = status.strip_prefix("PERMISSION:") {
            Err(msg.to_string())
        } else {
            Err(status.strip_prefix("ERR:").unwrap_or(&status).to_string())
        }
    })
}

// ---------------------------------------------------------------------------------------------
// Kotlin -> Rust JNI callbacks (`com.koda.player.KodaBridge`)
// ---------------------------------------------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_koda_player_KodaBridge_nativeSetInsets<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    top: jfloat,
    bottom: jfloat,
    left: jfloat,
    right: jfloat,
) {
    store_insets(top, bottom, left, right);
    let _ = unowned_env.with_env(|_| -> Result<(), jni::errors::Error> {
        let _ = slint::invoke_from_event_loop(move || {
            with_app(|app| {
                if let Some(ui) = app.ui() {
                    ui.set_inset_top(top.max(0.0));
                    ui.set_inset_bottom(bottom.max(0.0));
                    ui.set_inset_left(left.max(0.0));
                    ui.set_inset_right(right.max(0.0));
                }
            });
        });
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_koda_player_KodaBridge_nativeMediaAction<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    code: jint,
) {
    let _ = unowned_env.with_env(|_| -> Result<(), jni::errors::Error> {
        let _ = slint::invoke_from_event_loop(move || {
            with_app(|app| match code {
                0 => app.toggle_play(),
                1 => {
                    if app.connect_remote_active {
                        app.send_remote_cmd(crate::connect::RemoteCmd::Play);
                    } else if !app.playing {
                        app.toggle_play();
                    }
                }
                2 => {
                    if app.connect_remote_active {
                        app.send_remote_cmd(crate::connect::RemoteCmd::Pause);
                    } else if app.playing && !app.jam_hold() {
                        app.engine.send(Command::Pause);
                    }
                }
                3 => app.next(),
                4 => app.previous(),
                5 => {
                    if app.connect_remote_active {
                        app.send_remote_cmd(crate::connect::RemoteCmd::Pause);
                    } else {
                        app.jam_leave();
                        app.engine.send(Command::Stop);
                    }
                }
                // «Dejar de compartir», in the notification.
                6 => app.connect_host(false),
                _ => {}
            });
        });
        Ok(())
    });
}

/// The picture chosen in the gallery, copied to Koda's cache (empty: it could not be read).
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_koda_player_KodaBridge_nativeOnPicture<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    path: JString<'caller>,
) {
    let _ = unowned_env.with_env(|env| -> Result<(), jni::errors::Error> {
        let path = path.try_to_string(env)?;
        let _ = slint::invoke_from_event_loop(move || {
            with_app(|app| {
                if path.is_empty() {
                    app.notify("No se pudo leer esa imagen".into());
                } else {
                    app.photo_chosen(PathBuf::from(path), true);
                }
            })
        });
        Ok(())
    });
}

/// A link that opened Koda, until the app is there to answer it.
static LINK: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

pub fn open_waiting_link() {
    with_app(|app| {
        if let Some(link) = LINK.lock().ok().and_then(|mut l| l.take()) {
            if let Some(id) = link.strip_prefix(NOTICE) {
                return app.mail_answered(id, "open");
            }
            match link.strip_prefix(SCANNED) {
                Some(code) => app.scanned(code),
                None if app.jam_invited(&link) => {}
                None => app.notify("Esta invitación no está completa. Pide que te la manden otra vez".into()),
            }
        }
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_koda_player_KodaBridge_nativeOpenLink<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    link: JString<'caller>,
) {
    let _ = unowned_env.with_env(|env| -> Result<(), jni::errors::Error> {
        let link = link.try_to_string(env)?;
        if let Ok(mut waiting) = LINK.lock() {
            *waiting = Some(link);
        }
        let _ = slint::invoke_from_event_loop(open_waiting_link);
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_koda_player_KodaBridge_nativeMediaSeek<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    position_ms: jlong,
) {
    let _ = unowned_env.with_env(|_| -> Result<(), jni::errors::Error> {
        let seconds = (position_ms.max(0) as f64) / 1000.0;
        let _ = slint::invoke_from_event_loop(move || {
            with_app(|app| {
                if app.connect_remote_active {
                    app.send_remote_cmd(crate::connect::RemoteCmd::Seek(seconds));
                } else if !app.jam_seeks(seconds) {
                    app.engine.send(Command::Seek(seconds));
                }
            });
        });
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_koda_player_KodaBridge_nativeOnBackPressed<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
) -> jboolean {
    let outcome = unowned_env.with_env(|_| -> Result<jboolean, jni::errors::Error> {
        let (tx, rx) = mpsc::sync_channel(1);
        // Calls `App::system_back` directly: going through `ui.invoke_system_back()` from inside
        // `with_app` would re-enter `with_app` in the Slint handler, which is a silent no-op, so
        // Back always reported "unhandled" and sent Koda to the background.
        let dispatched = slint::invoke_from_event_loop(move || {
            let mut handled = false;
            with_app(|app| handled = app.system_back());
            let _ = tx.send(handled);
        });
        if dispatched.is_err() {
            return Ok(JNI_FALSE);
        }
        let handled = rx.recv_timeout(Duration::from_millis(500)).unwrap_or(false);
        Ok(if handled { JNI_TRUE } else { JNI_FALSE })
    });
    outcome.resolve::<jni::errors::LogErrorAndDefault>()
}

/// The microphone permission was just granted: open the visualizer if it is still wanted.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_koda_player_KodaBridge_nativeOnVisualizerPermission<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
) {
    let _ = unowned_env.with_env(|_| -> Result<(), jni::errors::Error> {
        let _ = slint::invoke_from_event_loop(|| with_app(|app| {
            app.update_spectrum();
            app.recognize_retry();
        }));
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_koda_player_KodaBridge_nativeOnLibraryPermissionGranted<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
) {
    let _ = unowned_env.with_env(|_| -> Result<(), jni::errors::Error> {
        let _ = slint::invoke_from_event_loop(|| {
            with_app(|app| {
                let dirs = music_dirs();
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
                if app.dir.is_none() {
                    app.dir = app.settings.library_roots.first().cloned();
                }
                app.rescan();
            });
        });
        Ok(())
    });
}

/// The interface ended (see `KodaBridge.stopPlaybackService`).
pub fn stop_playback_service() {
    let _ = with_bridge(|env, bridge, _| {
        env.call_static_method(bridge, jni_str!("stopPlaybackService"), jni_sig!("()V"), &[]).map_err(|e| e.to_string())?;
        Ok(())
    });
}

/// Opens Google's sign-in page for YouTube Music; the answer comes back through
/// `nativeOnGoogleSignIn`.
pub fn start_google_sign_in() {
    let _ = with_bridge(|env, bridge, _| {
        env.call_static_method(bridge, jni_str!("startGoogleSignIn"), jni_sig!("()V"), &[]).map_err(|e| e.to_string())?;
        Ok(())
    });
}

/// The session cookies of a finished sign-in ("" when it was cancelled). They go straight on to
/// be checked and sealed; they are never logged.
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_koda_player_KodaBridge_nativeOnGoogleSignIn<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    cookie: JString<'caller>,
) {
    let _ = unowned_env.with_env(|env| -> Result<(), jni::errors::Error> {
        let cookie = cookie.try_to_string(env).unwrap_or_default();
        let _ = slint::invoke_from_event_loop(move || {
            let result = match cookie.strip_prefix("ERR:") {
                Some(error) => Err(error.to_string()),
                None => Ok(Some(cookie).filter(|c| !c.is_empty())),
            };
            with_app(|app| app.ytm_signed_in(result));
        });
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_koda_player_KodaBridge_nativeOnRemoteVolumeStep<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    delta_pct: jint,
) {
    let _ = unowned_env.with_env(|_| -> Result<(), jni::errors::Error> {
        let delta = delta_pct as f32;
        let _ = slint::invoke_from_event_loop(move || {
            with_app(|app| app.remote_volume_step(delta));
        });
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_koda_player_KodaBridge_nativeOnRemoteVolumeSet<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    volume_pct: jint,
) {
    let _ = unowned_env.with_env(|_| -> Result<(), jni::errors::Error> {
        let vol = volume_pct as f32;
        let _ = slint::invoke_from_event_loop(move || {
            with_app(|app| app.remote_volume_set(vol));
        });
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_koda_player_KodaBridge_nativeOnTrimMemory<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    level: jint,
) {
    let _ = unowned_env.with_env(|_| -> Result<(), jni::errors::Error> {
        let lvl = level as i32;
        let _ = slint::invoke_from_event_loop(move || {
            with_app(|app| app.trim_memory(lvl));
        });
        Ok(())
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_koda_player_KodaBridge_nativeOnResume<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
) {
    let _ = unowned_env.with_env(|_| -> Result<(), jni::errors::Error> {
        let _ = slint::invoke_from_event_loop(move || {
            with_app(|app| app.on_foreground());
        });
        Ok(())
    });
}
