# Port de Koda a Android: Arquitectura y Hoja de Ruta

Documento de referencia para la migración multiplataforma de **Koda** (`zuno-vlc`) hacia Android manteniendo una única base de código Rust + Slint compartida con Windows.

---

## 1. Entorno verificado en la máquina de desarrollo

Comprobado localmente antes de iniciar la Fase 2:
- **Rust**: `x86_64-pc-windows-msvc` (por añadir `aarch64-linux-android` y `cargo-ndk` en Fase 2B).
- **Java**: Eclipse Adoptium JDK 21 (`jdk-21.0.10.7-hotspot`).
- **Android SDK** (`%LOCALAPPDATA%\Android\Sdk`):
  - Platforms: `android-29`, `android-31`, `android-33`, `android-34`, `android-35`, `android-36`.
  - Build Tools: `33.0.1` .. `36.1.0`.
  - NDK: `26.3.11579264`, `27.0.12077973`, `27.1.12297006`.
  - CMake `3.22.1` / `4.1.2`, `adb.exe`, Android Emulator + imagen `android-36`.
- **Slint / Cargo.lock**: `slint 1.18.1` ya incluye en `Cargo.lock` las dependencias `android-activity 0.6.1`, `jni 0.22.4` y `ndk 0.9.0`.

---

## 2. Decisiones de arquitectura aprobadas

1. **Motor de audio en Android**: **libVLC para Android (`org.videolan.android:libvlc-all`)**.
   - Conserva la arquitectura de doble deck (`src/engine.rs`), gapless, crossfade y presets de ecualización.
   - `src/vlc.rs` carga `libvlc.so` directamente en plataformas no-Windows y trata los símbolos internos de `libvlccore` (`var_Create`, `var_SetChecked`, `vlc_list_children`) como **opcionales**:
     - En Windows (donde están exportados), mantiene todos los filtros en vivo sin cambios.
     - En Android **también están exportados**: comprobado con `llvm-nm -D --defined-only` sobre el `libvlc.so` de `libvlc-all:3.6.0` (`var_Create`, `var_SetChecked`, `vlc_list_children`, `vlc_list_release`). Todos los efectos (ecualizador, compresor, espacializador, ampliador, semitonos, X-Bass y volumen automático) funcionan en vivo igual que en Windows.
     - Si una versión futura los ocultara, el respaldo es la API pública del ecualizador (`libvlc_audio_equalizer_*` + `libvlc_media_player_set_equalizer`), que solo cubre el ecualizador (y X-Bass, que se aplica sobre él).
2. **Resolución de audio de YouTube en Android**: **NewPipeExtractor vía Kotlin/JNI** (en lugar de `yt-dlp.exe` + `node.exe`, prohibidos como subprocesos descargados en Android 10+).
   - RustyPipe (`online.rs`, búsqueda de canciones/artistas/álbumes/mixes/moods) sigue funcionando en Rust puro.
   - Para resolver la URL de audio de un `video_id`, Rust llamará por JNI a un extractor Kotlin basado en NewPipeExtractor.
3. **Reproducción en segundo plano**: **`MediaSessionService`** (AndroidX Media3 / Compat) en Kotlin con notificación multimedia y botones de pantalla de bloqueo/Bluetooth conectados por JNI a los comandos de `engine.rs`.
4. **Actualizaciones in-app**: **`PackageInstaller`** + `FileProvider` (`REQUEST_INSTALL_PACKAGES`) usando el bloque `"android"` de `latest.json` publicado por GitHub Actions.

---

## 3. Separación multiplataforma (Fase 2A)

### Features de Cargo (`Cargo.toml`)

- `default = ["desktop", "voice", "visualizer"]`
- **`desktop`**: activa `slint/raw-window-handle-06`, `slint/unstable-winit-030`, `raw-window-handle`, `rfd`, `arboard`, `souvlaki`. Habilita `Island`, `MiniPlayer`, `Tray`, SMTC, drag-and-drop con winit, diálogos nativos y portapapeles de escritorio.
- **`voice`**: activa `whisper-rs` y `cpal`. El parser de intenciones puramente en Rust (`src/intent.rs`) se extrajo de `src/voice/` para que la búsqueda fonética (`phonetic`, `sound_alike`) siga compilando siempre sin arrastrar `whisper-rs` ni `.cargo/config.toml` AVX2/MSVC en Android.
- **`visualizer`**: activa `cpal` y `realfft` para la captura WASAPI loopback de Windows. Los tipos puros (`BANDS`, `WAVE`, `Snapshot`, `Beat`) permanecen compilables sin `visualizer`.

### Separación de interfaz (`ui/app.slint` vs `ui/desktop.slint`)

- **`ui/app.slint`**: contiene exclusivamente `AppWindow` y todos los componentes compartidos (portable a móvil y escritorio), más:
  - Propiedades de plataforma: `touch`, `desktop`, `voice-available`, `visualizer-available`.
  - Áreas seguras: `inset-top`, `inset-bottom`, `inset-left`, `inset-right` aplicados como padding del contenedor raíz.
  - Botón `⋯` en `TrackList` y corazones visibles sin hover cuando `touch == true`.
  - Callback `system-back() -> bool` para el botón/gesto Atrás de Android.
  - Ocultamiento condicional de pestañas/ajustes exclusivos de escritorio (*Isla dinámica*, *Pantalla completa*, *Asistente*, *Windows accent*, *Bandeja*).
- **`ui/desktop.slint`**: importa y re-exporta `AppWindow` y los tipos compartidos desde `app.slint`, y define `Island`, `MiniPlayer` y `Tray` (`SystemTrayIcon`, que no compila en Android).
- **`build.rs`**: compila `ui/desktop.slint` cuando `CARGO_FEATURE_DESKTOP` está activa y `ui/app.slint` cuando no lo está.

### Rutas (`src/paths.rs`)

Todos los archivos de configuración, caché y datos pasan por `paths::{config, cache, data, updates}()`. En Windows mantienen la ubicación exacta en `dirs::*::join("zuno-vlc")`; en Android recibirán `filesDir`/`cacheDir` mediante `paths::init_roots(...)` al iniciar `android_main`.

---

## 4. Invariantes y compilación en Android (Fase 2B)

### Puente Rust ↔ Kotlin (`src/android.rs` + `android/app/src/main/java/com/koda/player/`)

- **`Cargo.toml` y división `lib`/`bin`**: `[lib]` (`zuno_vlc`, `crate-type = ["rlib", "cdylib"]`) reside en `src/lib.rs` (expone `main_desktop`, `run_app` y `android_main`), mientras `src/main.rs` es un wrapper de escritorio y la feature `android` activa `slint/backend-android-activity-06`, `jni 0.22`, `ndk 0.9` y `rquickjs-sys/bindgen`.
- **TLS puro en Rust (`rustls`)**: `rustypipe` se configuró con `default-features = false, features = ["rustls-tls-webpki-roots"]` para evitar dependencias de OpenSSL al cruzar a `aarch64-linux-android`.
- **`MainActivity.kt` (`NativeActivity`)**: aplica edge-to-edge `WindowInsets` hacia Slint (`nativeSetInsets`), maneja el botón/gesto Atrás mediante `nativeOnBackPressed()` (con `moveTaskToBack(true)` como respaldo para seguir reproduciendo en segundo plano) y solicita permisos en tiempo de ejecución (`READ_MEDIA_AUDIO` / `READ_EXTERNAL_STORAGE` y `POST_NOTIFICATIONS`).
- **`KodaBridge.kt`**: inicializa y retiene un singleton `LibVLC` pasando `mInstance` a `vlc::init_from_raw`, resuelve audio de YouTube vía `YouTubeExtractor`, consulta carpetas de música en `MediaStore`/`Music`/`Downloads`, gestiona el portapapeles y lanza actualizaciones `.apk` mediante `FileProvider` + `REQUEST_INSTALL_PACKAGES`.
- **`YouTubeExtractor.kt`**: implementa `Downloader` de `NewPipeExtractor` (`v0.27.1`) con `OkHttp` + desugaring (`desugar_jdk_libs_nio:2.1.4`) y selecciona el stream `OPUS` o `M4A` de mayor bitrate que `src/youtube.rs` lee hacia `StreamBuffer`.
- **`KodaPlaybackService.kt`**: servicio en primer plano (`foregroundServiceType="mediaPlayback"`) con `MediaSessionCompat`, notificación `MediaStyle`, foco de audio y pausa automática al desconectar auriculares (`ACTION_AUDIO_BECOMING_NOISY`).

### Compilación local del APK

```powershell
.\scripts\build-android.ps1            # Debug APK -> android\app\build\outputs\apk\debug\app-debug.apk
.\scripts\build-android.ps1 -Release   # Release APK (usa ANDROID_KEYSTORE_* si están definidos)
```

Invariantes importantes que resuelve `scripts/build-android.ps1` (y `.github/workflows/release.yml`):
1. **`.cargo/config.toml`**: sus variables `[env]` solo se aplican si no existen ya en el entorno (hacer `unset` no las desactiva: cargo las vuelve a poner). `GGML_*`/`CMAKE_*` no afectan a Android (whisper.cpp no se compila); `LIBCLANG_PATH` sí: en Windows apunta a `tools/libclang` (correcto) y en el CI de Linux se **define** con el libclang del runner antes de `cargo ndk -t arm64-v8a -P 26`.
2. **`ANDROID_JAR` explícito**: `cargo ndk -P 26` exporta `ANDROID_PLATFORM=26`; definir `ANDROID_JAR` apuntando a `platforms/android-35/android.jar` permite compilar `i-slint-backend-android-activity` sin instalar el SDK platform 26.
3. **`rquickjs-sys/bindgen`**: requiere `CLANG_PATH` y `C_INCLUDE_PATH` apuntando a Clang 18 del NDK (`lib/clang/18/include`) para localizar `<stdbool.h>` al generar bindings para `aarch64-linux-android`.
4. **Parches de `vendor/i-slint-backend-winit`**: están acotados a Windows (`#[cfg(target_os = "windows")]`) y no aplican en `android-activity`.
5. **Descargas Opus en Android**: MediaStore trata `.webm` como video y lo rechaza en la colección de música ("Unsupported MIME type"). `src/opus_remux.rs` copia los paquetes Opus de WebM a Ogg (`.opus`, `audio/ogg`) sin recodificar (PCM idéntico al original, `DiscardPadding` respetado) y lofty escribe etiquetas y carátula. Si el reempaquetado fallara, se guarda la versión M4A.
6. **Calidad de audio: `--audio-resampler=soxr,any` + `--soxr-resampler-quality=3`** en el `libvlc_new` de `src/vlc.rs` (la instancia que usa Koda es la de Rust; las opciones del `LibVLC` de Java no le llegan). La salida AudioTrack de VLC siempre remuestrea a 48 kHz y, sin indicarlo, libVLC usa `ugly` (duplica/descarta muestras). Medido sobre un FLAC de 44,1 kHz con el log de VLC y una captura de su salida: con `ugly`, +5 dB (12–16 kHz), +10 dB (16–20 kHz) y +28 dB (>22 kHz) de imágenes; con soxr HQ, ±0,00 dB hasta 20,5 kHz. soxr tiene prioridad 0 en VLC: nunca se elige solo.
7. **Salida de audio propia (Koda DeepSound, desde 0.3.0)**: VLC ya no saca el sonido. Entrega PCM por `amem` (`libvlc_audio_set_callbacks`) a `src/audio_out.rs`, que lo pasa por la cadena DSP de Rust (`src/dsp/`) y lo reproduce con AAudio en float a la frecuencia del archivo (WASAPI vía `cpal` en Windows). Por eso los efectos de VLC y sus problemas en Android (remuestreador `ugly`, `scaletempo`) ya no intervienen. Los semitonos usan Signalsmith Stretch (`third_party/signalsmith`, MIT, compilado por `build.rs` con `cc`, libc++ estática en Android). **Sincronía**: VLC decodifica por delante de lo que suena; el búfer de salida se limita a 0,5 s (`BUFFER_SECONDS`) y `Player::time_sec` resta lo encolado más el retardo del DSP, así letras y progreso siguen lo que se oye. Diagnóstico de VLC: con `files/vlc-log.txt` presente, el log va a `cache/vlc-run.log`.
8. **Visualizador en Android**: el espectro sale del propio callback de salida (`spectrum::push_pcm_interleaved`), solo mientras hay un visualizador en pantalla: no necesita `RECORD_AUDIO` ni `android.media.audiofx.Visualizer`. Órbita no se ofrece en Android (≈18 fps en gama media) y el modo automático nunca pasa por ella; las demás escenas usan resolución adaptativa con mínimo 0,7.
9. **JSON sin BOM**: todo archivo de estado (`settings.json`, `playlists.json`) debe escribirse siempre en UTF-8 sin BOM.

### Firma de APKs para GitHub Releases

Para que la auto-actualización in-app en Android pueda reemplazar versiones anteriores sin desinstalar, firma los releases con un keystore permanente:

```powershell
keytool -genkey -v -keystore koda-release.keystore -alias koda -keyalg RSA -keysize 2048 -validity 10000
```

Configura en GitHub (*Settings → Secrets and variables → Actions*):
- `ANDROID_KEYSTORE_BASE64`: archivo `.keystore` codificado en base64.
- `ANDROID_KEYSTORE_PASSWORD`: contraseña del keystore.
- `ANDROID_KEY_ALIAS`: alias (p. ej. `koda`).
- `ANDROID_KEY_PASSWORD`: contraseña de la clave.

---

## 5. Checklist de fases

- [x] **Fase 1**: Git + `paths.rs` + `update.rs` (Windows in-place + `latest.json` multiplataforma) + `package.ps1` + `.github/workflows/release.yml`.
- [x] **Fase 2A**: `docs/UPDATES.md` + `docs/ANDROID-PORT.md`, extraer `src/intent.rs`, modularizar `Cargo.toml` (`desktop`/`voice`/`visualizer`), separar `ui/desktop.slint`, hacer `src/vlc.rs` compatible con `libvlc.so`, y aislar `src/lib.rs` / `src/platform.rs` / `src/spectrum.rs` para compilar `--no-default-features` y Windows por defecto.
- [x] **Fase 2B**: División `src/lib.rs` + `src/main.rs`, `src/android.rs` (puente JNI), integración en `youtube.rs` / `update.rs` / `lib.rs`, proyecto `android/` completo (`LibVLC`, `NewPipeExtractor`, `KodaPlaybackService`, `FileProvider`, wrapper Gradle 8.12), `scripts/build-android.ps1` (APK debug `41.43 MB` con `libzuno_vlc.so`, `libvlc.so`, `libvlcjni.so`, `libc++_shared.so`) y workflow CI de 3 jobs en `.github/workflows/release.yml`.
- [x] **Fase 3 (Koda Connect + Pulido Móvil)**: Descargas en Android vía `MediaStore` con chunks HTTP `Range` y etiquetas/carátula embebida (`lofty`), corrección de `AudioFocus` en `KodaPlaybackService`, bloqueo direccional de gestos (`PageScroll` + `GestureLock`), y módulo `src/connect.rs` para control remoto y sincronización LAN cifrada extremo a extremo (`ChaCha20-Poly1305` + `X25519` + `PBKDF2`, documentado en [SECURITY-CONNECT.md](./SECURITY-CONNECT.md)).
