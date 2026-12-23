# Koda: contexto técnico para el port a Android y la auto-actualización

> Documento de referencia para quien vaya a refactorizar Koda (crate `zuno-vlc`, Rust + Slint 1.18 +
> libVLC 3) para llevarlo a Android y añadirle actualización automática desde GitHub Releases en
> Windows y en Android. **No** describe `reference/zuno` (la app Tauri/React original).
>
> Escrito el 2026-11-29 a partir del código tal como está hoy. Cuando algo es una deducción y no
> está escrito en el código, se marca como *(inferido)*; cuando hay que comprobarlo antes de
> decidir, como *(verificar)*.
>
> Aviso sobre el resto de `docs/`: `architecture.md`, `backend.md` y `frontend.md` describen Zuno
> (Tauri + React), **no** Koda. `solarIcons.md` es documentación de una librería de iconos React.
> Lo vigente para Koda es este archivo, `DESIGN-SYSTEM.md` y `ROADMAP-vlc-fork.md`.

---

## 0. Resumen en 10 líneas

1. Un único binario Windows (`zuno-vlc.exe`, renombrado `Koda.exe` al empaquetar). Sin repositorio
   git todavía: **antes de cualquier refactor, `git init` y un commit de referencia**.
2. Todo el estado vive en un `App` dentro de un `thread_local!` del hilo de UI (`src/main.rs`), al
   que se entra siempre con `with_app(|app| …)`.
3. El audio es libVLC cargado en tiempo de ejecución (`libloading`), con dos "decks" en un hilo
   propio (`src/engine.rs`) para gapless y crossfade.
4. Los filtros en vivo (EQ, compresor, etc.) usan **símbolos internos de `libvlccore`**: esto es lo
   más frágil del port a Android.
5. YouTube: RustyPipe para buscar y navegar, **`yt-dlp.exe` como proceso hijo** para el audio. En
   Android no hay `yt-dlp.exe`: este es **el bloqueo principal** del port.
6. La voz (`src/voice/`) y el espectro (`src/spectrum.rs`) dependen de la captura WASAPI loopback
   (Windows). La voz, además, de whisper.cpp con AVX2 configurado en `.cargo/config.toml`.
7. La UI es un solo `ui/app.slint` (~4500 líneas) con cuatro ventanas: `AppWindow`, `Island`,
   `MiniPlayer` y `Tray`. El layout `tiny` (<600 px) ya es mobile-first, pero hay hover, clic
   derecho y atajos de teclado repartidos por toda la UI.
8. `vendor/i-slint-backend-winit` tiene dos parches, ambos con `#[cfg(target_os = "windows")]`. En
   Android no aplican: Slint usa allí otro backend.
9. Toda la persistencia va a `dirs::config_dir()/zuno-vlc`, `dirs::cache_dir()/zuno-vlc` y
   `dirs::data_local_dir()/zuno-vlc`. Los binarios externos se buscan junto al exe.
10. No hay versionado real: `Cargo.toml` dice `0.1.0`, nada lo muestra y `LEEME.txt` no tiene
    versión.

---

## 1. Arquitectura real

### 1.1 Mapa de módulos (`src/`)

| Módulo | Líneas | Responsabilidad | ¿Portable a Android? |
|---|---:|---|---|
| `main.rs` | ~6070 | Ajustes (`Settings`), `Track`, `View`, el `App` con toda la lógica de UI/dominio, el cableado de callbacks Slint y `main()`. | Mezcla (ver 1.4) |
| `engine.rs` | 464 | Reproductor de dos decks sobre libVLC en el hilo `zuno-engine`: `Command` entra y `Event` sale. Gapless, crossfade de potencia constante (cos/sin), precarga, generaciones. | Sí, si `vlc.rs` carga en Android |
| `vlc.rs` | 662 | Carga dinámica de `libvlc.dll` y `libvlccore.dll`, `Player`, medios por callbacks (`RandomAccess`), filtros en vivo vía `vlc_list_children`/`var_SetChecked`, `Effects`. | **No tal cual** (usa `libloading::os::windows`, `--aout=directsound` y rutas de Windows) |
| `youtube.rs` | 743 | Cliente RustyPipe (búsqueda), `yt-dlp` (resolución y descarga a stdout), `StreamBuffer`, caché de audio, guardado con ffmpeg + lofty, `downloads.json`. | Búsqueda sí; **audio no** (no hay yt-dlp) |
| `online.rs` | 440 | Páginas de YouTube Music: artistas, listas, mixes, géneros, moods, `Explore` (Inicio), con caché en disco y TTL. | Sí |
| `index.rs` | 341 | Escaneo de carpetas de música, lectura de etiquetas (lofty), agrupación por álbum/artista/género, caché `library.json` por ruta + mtime. | Sí (las rutas cambian, ver 4) |
| `library.rs` | 145 | Explorador de carpetas al estilo VLC (unidades → carpetas → audio). | Parcial: en Android no hay "unidades"; hace falta SAF/MediaStore |
| `art.rs` | 314 | Carátulas: embebidas, `cover.jpg`/`folder.jpg` o URL. Miniaturas PNG cacheadas en disco. | Sí |
| `lyrics.rs` | 282 | Letras: `.lrc` junto al archivo → etiquetas → caché → LRCLIB (exacta por duración y luego búsqueda ±2 s). | Sí |
| `stats.rs` | 317 | Historial `history.jsonl`: una línea por escucha (play a los 30 s o a la mitad) y resúmenes. | Sí |
| `playlists.rs` | 123 | Listas locales (`playlists.json`) con metadatos propios por ítem. | Sí |
| `follow.rs` | 82 | Artistas seguidos (`artists.json`) y caché de canales (`artist-channels.json`). | Sí |
| `visual.rs` | 127 | Director de escenas del visualizador (fija o "Automático"). | Sí |
| `scenes.rs` | 467 | Renderer GLSL (`shaders/*.glsl`) en el contexto GL de Slint con `glow`. Ya soporta GLES (`#version 100`). | Sí, con matices (ver 2.4) |
| `spectrum.rs` | 329 | Captura WASAPI loopback con cpal, FFT (realfft), 36 bandas, forma de onda de 256 muestras, VU y `Beat`. | **No** (no hay loopback en Android) |
| `voice/mod.rs` | 786 | Asistente: micrófono + loopback → 16 kHz → AEC → Vosk (palabra de activación) → Whisper → `intent`. | **No** sin rediseño (ver 2.5) |
| `voice/aec.rs` | 247 | Cancelador de eco MDF propio (Rust puro). | Sí (Rust puro) |
| `voice/vosk.rs` | 173 | `libvosk` por libloading (ya tiene `cfg(windows)` y `cfg(not(windows))`). | Sí, con `libvosk.so` |
| `voice/intent.rs` | 471 | Reglas en español: texto → `Intent`. `normalise`, `phonetic`, `sound_alike`. Rust puro con tests. | Sí |
| `platform.rs` | 769 | Ayudantes de Windows: pantallas, forma de ventana, temporizadores precisos, identidad AUMID, accesos del menú Inicio, teclas multimedia, papelera, explorador, acento, instancia única (mutex + named pipe), registro de tipos de archivo, `Hotkey`, `tool()`. Casi todo con stub `cfg(not(windows))`. | Los stubs compilan. `tool()` y `reveal_in_explorer` no tienen sentido en Android |
| `system_media.rs` | 83 | SMTC con souvlaki (necesita el HWND). | No. En Android hace falta `MediaSession` (Java/Kotlin) |
| `island.rs` | 121 | Geometría, forma y arrastre de la Isla Dinámica (ventana aparte). | No (es solo de escritorio) |
| `mini.rs` | 37 | Ventana del mini reproductor (Ctrl+M). | No |
| `brand.rs` | 126 | Logo dibujado por código (icono de ventana y bandeja en el color de acento). | Sí. En Android solo sirve para el icono de la notificación |

### 1.2 Estado global

- **`struct App`** (`src/main.rs:579`): unos 150 campos agrupados por comentarios: ventanas y
  timers, efectos (borrador), biblioteca, carpetas, YouTube, letras, scroll, voz, ducking, apertura
  desde el Explorador, escenas, estadísticas, páginas online, Inicio, pantalla actual, carátulas y
  reproducción.
- Vive en `thread_local! { static APP: RefCell<Option<App>> }` (`main.rs:746`). Se crea en
  `main()` (`main.rs:~5490`) y se destruye al salir del loop.
- **`with_app(f)`** (`main.rs:831`) es la **única** puerta al estado. Hace
  `try_borrow_mut()`: **una llamada anidada a `with_app` no hace nada, en silencio** (no entra en
  pánico). Esto es intencional: evita el pánico cuando Slint dispara un callback de forma síncrona
  mientras `App` ya está prestado. Pero también oculta bugs: si algo "no hace nada", lo primero es
  comprobar si se llamó desde dentro de otro `with_app`. Para salir del préstamo se usa
  `Timer::single_shot(…)` o `slint::invoke_from_event_loop(…)`.
- Con `ZUNO_UI_DEBUG`, `with_app` registra todo lo que bloquea la UI más de 16 ms
  (`ui-slow N ms main.rs:LINEA`).
- `SCENE` (`main.rs:5284`) es otro `thread_local` con el renderer GL, aparte de `App` porque se usa
  dentro del notificador de render de Slint.
- Estado global fuera del hilo de UI: `vlc::VLC` (`OnceLock<Result<Vlc>>`), `youtube::YT`
  (runtime tokio de 2 hilos + cliente RustyPipe) y `youtube::CACHE_LIMIT` (`AtomicU64`).

### 1.3 Loop de eventos, timers, hilos y comunicación con Slint

**Loop:** `slint::run_event_loop_until_quit()` (`main.rs:~6008`). Al cerrar la ventana principal
(`on_close_requested`), si `settings.background` está activo se oculta y sigue sonando en la
bandeja; si no, se sale del loop. Después del loop se sueltan el asistente y el hotkey, se cierra la
escucha en curso (`end_listen(true)`, escritura síncrona), se guardan los ajustes y se manda
`Command::Stop`.

**Patrón de comunicación:**
- UI → Rust: `ui.on_xxx(|…| with_app(|app| app.metodo(…)))`. Cerca de 70 callbacks en
  `AppWindow`, más los de `Island`, `MiniPlayer` y `Tray`.
- Rust → UI: `ui.set_xxx(…)` (unas 140 propiedades `in`/`in-out` en `AppWindow`) y modelos
  `Rc<VecModel<…>>` guardados en `App`: `entries`, `cards`, `queue_entries`, `shelf`,
  `stats_songs`, `stats_artists`, `spectrum_model`, `home_models` y otros. **La UI nunca lee el
  estado de Rust; Rust empuja.** Funciones de empuje principales: `render()`, `push_settings()`,
  `render_queue()`, `render_home()`, `push_effect_models()` y `update_island()`.
- Hilos → UI: siempre con `slint::invoke_from_event_loop(move || with_app(…))` o con
  `weak.upgrade_in_event_loop`. `slint::Image` **no es `Send`**: los workers devuelven píxeles
  (`SharedPixelBuffer`) y la `Image` se crea en el hilo de UI (ver `spawn_art_worker`,
  `main.rs:5333`).

**Timers (todos `slint::Timer`, hilo de UI):**

| Timer | Dónde | Qué hace |
|---|---|---|
| `save_timer` | `persist_soon()` | Guarda `settings.json` 500 ms después del último cambio (debounce) |
| `notice_timer` | `notify()` | Borra el aviso a los 4 s |
| `island_timer` | `on_open_changed` | Recalcula la forma de la isla 320 ms después de cerrarse |
| `accent_timer` | `fade_accent_to()` | Fundido del color de acento |
| `accent_watch` | `main()` | Cada 3 s consulta el acento de Windows |
| `spectrum_timer` | `update_spectrum()` | 16 ms: `spectrum_frame()` (bandas, beat, escenas) mientras hay visualizador |
| `duck_timer` | `fade_music()` | Pasos del ducking de voz (smoothstep) |
| `open_timer` | `open_paths()` | Agrupa los archivos que llegan desde el Explorador en una sola lista |
| `stall_watch` / `frame_report` | `main()` | Solo con `ZUNO_UI_DEBUG`: bloqueos >50 ms y fps por ventana |
| single-shots | varios | `register_system_media(10)` a los 300 ms, `ZUNO_AUTOPLAY`, etc. |

**Hilos de fondo:**

| Hilo | Origen | Notas |
|---|---|---|
| `zuno-engine` | `engine::spawn` | Bucle de `Command` con tick de 100 ms y pasos de fade de 20 ms |
| prepare (1 por pista) | `Engine::prepare` | Abre el `Player`, que puede esperar a la red (YouTube) |
| discard | `engine::discard` | **Soltar un `Player` de VLC espera a su hilo de entrada: nunca en el hilo del engine ni en el de UI** |
| `zuno-ytdlp` | `youtube::stream` | Copia el stdout de yt-dlp en el `StreamBuffer` |
| tokio (2 workers) | `youtube::get` | RustyPipe / `online.rs` |
| `zuno-art-0..3` | `spawn_art_worker` | 4 workers de carátulas (con uno solo, los estantes tardaban segundos) |
| captura cpal | `spectrum::Spectrum::start` | Abrir y cerrar la captura también se hace fuera del hilo de UI |
| asistente + `koda-whisper-load` | `voice::Assistant::start` | Un hilo dueño de todo el pipeline; Whisper se precarga al detectar la palabra de activación |
| hotkey | `platform::Hotkey::register` | Bucle de mensajes propio (`RegisterHotKey`); `Drop` envía `WM_QUIT` |
| teclas multimedia | `platform::listen_media_keys` | Hook de Windows |
| named pipe | `platform::listen_for_instances` | Recibe `open`/`enqueue`/`show` de las instancias nuevas |
| varios `thread::spawn` | `main.rs` (12 en total) | Escaneo, tamaño de almacenamiento, carga de estadísticas, `prune_cache`, `update_ytdlp_weekly`, etc. |

**Navegación:** `enum View` (`main.rs:478`), `go(view)` y `back()` con la pila `history`.
`View::page()` es el string que recibe la UI (`"home"`, `"songs"`, `"mood"`…) y del que dependen
los menús contextuales y las pestañas. `View::YouTube` ya no es una pestaña: son los resultados de
la búsqueda que se lanza desde Inicio (`has_back()`).

**Cola:** `queue: Vec<Track>` **nunca se reordena** (los `TrackId` del engine apuntan a sus
índices vía `ids`). `order: Vec<usize>` es el orden de reproducción (aleatorio, arrastrar para
mover). `index` es la posición actual dentro de `queue`. Cualquier refactor de la cola debe
mantener las tres estructuras sincronizadas (`queue_move`, `insert_next`, `append` y
`rebuild_order`).

### 1.4 Qué es dominio portable y qué está acoplado al escritorio

**Portable (lógica pura o casi):**
- `Settings` (salvo los campos de isla y mini), `Track` y sus conversiones (`from_song`, `from_yt`,
  `from_item`, `to_item`, `fingerprint`, `same`), `sort_tracks`, `View`, `HomeTarget`, `Listening`.
- Cola y reproducción: `play_list`, `insert_next`, `append`, `toggle_shuffle`, `cycle_repeat`,
  `after`, `before`, `play_index`, `set_current`, `preload_after` y `on_event`.
- Biblioteca, listas, favoritos, seguidos, estadísticas, letras (`ensure_lyrics`, `show_lyrics`,
  `lyrics_progress`, `lyrics_nudge`) y la memoria de scroll.
- Inicio y online: `render_home`, `show_home_rows`, `ensure_explore`, `render_mood`, `with_list`,
  `artist_mix*`, `fetch_artist_page`, etc.
- Voz en su parte de dominio: `voice_do`, `voice_play`, `best_song`, `sounds_like_artist`,
  `similarity`, `name_score`, `part_of`, `bare_title`, `spoken`, más todo `voice/intent.rs`.
- Helpers (`format_bytes`, `nice_step`, `parse_hex` y similares).

**Acoplado a Windows o al escritorio:**

| Acoplamiento | Dónde |
|---|---|
| Isla Dinámica | campo `island`, `update_island`, `island_placement`, `on_open_changed`/`drag_*`, `island.rs`, `platform::{set_window_shape, make_tool_window, work_area_near}` |
| Mini reproductor | `mini`, `open_mini`/`close_mini`, `mini.rs`, Ctrl+M |
| Bandeja | `tray` (`Tray inherits SystemTrayIcon`), `update_tray`, `on_close_requested` + `background` |
| Instancia única y Explorador | `platform::first_instance`, `listen_for_instances`, `register_file_types`, `open_default_apps`, `instance_message`, `open_paths`/`flush_open`, argumentos `--enqueue` |
| Arrastrar archivos | `on_winit_window_event` (`DroppedFile`/`HoveredFile`, API `unstable-winit-030`) |
| Hotkey Ctrl+Alt+K | `platform::Hotkey`, campo `voice_hotkey` |
| SMTC y teclas multimedia | `system_media.rs`, `register_system_media`, `media_action`, `platform::listen_media_keys` |
| Diálogos de archivo | `rfd::FileDialog` (`action`, `add_library_folder`), `rfd::MessageDialog` (`remove_file`) |
| Papelera y "Abrir ubicación" | `platform::recycle`, `reveal_in_explorer` |
| Portapapeles | `arboard` (copiar ruta o enlace) |
| Acento de Windows | `platform::windows_accent`, `accent_watch` |
| Identidad y accesos directos | `register_identity`, `ensure_start_menu_shortcut`, `dark_menus`, `precise_timers` |
| Big Picture en ventana o a pantalla completa | `set_big_picture`, `big_windowed`; en Android todo es "pantalla completa" |
| Binarios externos | `platform::tool("yt-dlp.exe" / "ffmpeg.exe" / "node.exe" / "deno.exe")` |

---

## 2. Invariantes y hacks críticos

### 2.1 `vendor/i-slint-backend-winit` (Slint 1.18.1 con 2 parches)

Se inyecta con `[patch.crates-io] i-slint-backend-winit = { path = "vendor/…" }`. Los dos cambios
llevan el comentario `// Koda patch`:

1. **`frame_throttle.rs` → `redraw_now`**: en Windows dibuja directamente (`adapter.draw()`) en el
   tick del `TimerBasedFrameThrottle`, en vez de `request_redraw()`. Motivo: `request_redraw` se
   convierte en `WM_PAINT`, que Windows solo entrega con la cola vacía y a una ventana a la vez. Con
   dos ventanas animando (la app y la isla siempre visible), la isla ganaba siempre y la ventana
   principal llegó a pasar ~0,9 s sin un frame.
2. **`renderer/femtovg/glcontext.rs`**: `SwapInterval::DontWait` en Windows (vsync desactivado).
   DWM ya sincroniza las ventanas con la pantalla; esperar vsync encima bloqueaba el hilo de UI
   hasta un frame por ventana, una tras otra. El ritmo lo marca el throttle por timer.

**En Android:** ambos parches son `#[cfg(target_os = "windows")]`. Además, Slint en Android no usa
este crate: usa `i-slint-backend-android-activity` (feature `backend-android-activity-06`), con
su propio loop y renderer. **No afectan a Android y no hay que portarlos.**

**Riesgos:**
- Al subir de Slint hay que volver a vendorizar la versión **exacta** (el vendor fija
  `=1.18.1`) y reaplicar los parches. Si no, Cargo da error de versión, o vuelven los tirones con
  dos ventanas.
- Se puede comprobar con `ZUNO_UI_DEBUG=1` (`frames main … | island … | loop max gap`). Ver la
  memoria `reference-slint-windows-perf`.
- Las features `unstable-winit-030` y `raw-window-handle-06` de `slint` se usan para soltar
  archivos y para el HWND (SMTC). En Android hay que dejarlas fuera, o tras `cfg`.

### 2.2 `src/vlc.rs` y `src/engine.rs`

**Carga** (`Vlc::load`, `vlc.rs:195`):
- Busca `libvlc.dll` en este orden: `ZUNO_VLC_DIR` → `<exe>/vlc` → `%ProgramFiles%\VideoLAN\VLC` →
  `%ProgramFiles(x86)%\…`.
- Pone `VLC_PLUGIN_PATH=<dir>/plugins` y carga **primero `libvlccore.dll`**, luego `libvlc.dll`,
  con `LOAD_WITH_ALTERED_SEARCH_PATH` (de `libloading::os::windows`, **solo compila en Windows**).
- Cada símbolo se busca primero en `libvlc` y luego en `libvlccore` (macro `Api::load`).
- `libvlc_new` con `--no-video --quiet --no-osd --http-reconnect --aout=directsound`.
  - *(inferido)* DirectSound se fuerza para que cada `Player` tenga **su propio volumen**: con
    WASAPI, `libvlc_audio_set_volume` actúa sobre la sesión compartida y el crossfade entre dos
    decks dejaría de funcionar. El test ignorado `vlc::tests::volume_isolation` existe justo para
    comprobar si el volumen de un player se filtra al otro. **No quitarlo en Windows sin repetir
    ese test.**

**Medios** (`MediaSource`): `File` (`media_new_path`), `Url` (con `:http-user-agent`) y
`Stream(Arc<dyn RandomAccess>)` vía `libvlc_media_new_callbacks`:
- `cb_open`, `cb_read` y `cb_seek` reciben un `CallbackCtx { source, position: Mutex<u64> }`
  dentro de un `Box`. El `Player` lo guarda en `callbacks` **hasta después** de
  `media_player_release`, porque VLC aún puede leer de él.
- `Drop for Player` llama primero a `source.cancel()`, que despierta a un `read_at` bloqueado y
  mata yt-dlp; después `stop` y `release`. Si se cambia el orden, el hilo de VLC se queda colgado
  en `read_at`.
- `read_at` bloquea con `Condvar` (esperas de 200 ms) hasta que llegan bytes; `Some(0)` es EOF y
  `None` es error o cancelación.

**`Player::open`**:
- `:start-paused` y espera activa (2 ms) hasta `Paused` o `Playing`; si una versión antigua
  reporta `Playing` primero, se pausa ahí mismo. Timeout de 20 s (`OPEN_TIMEOUT`).
- Después espera hasta 300 ms a que `length` sea mayor que 0.
- Gracias a esto, una pista precargada empieza **exactamente en su primera muestra** al quitar la
  pausa: es la base del gapless.

**Doble deck** (`engine.rs`):
- `active` y `standby`. `Preload` prepara el standby en pausa y en silencio.
- Al terminar la pista (`Ended`/`Error` en `tick`): `hand_over(Duration::ZERO)`, que quita la pausa
  al standby (gapless). Si no hay standby, se emite `Finished`.
- Crossfade: cuando `remaining <= crossfade`, `hand_over(remaining.max(0.2))`. `advance_fade`
  aplica `volume·cos(θ)` al saliente y `volume·sin(θ)` al entrante, en pasos de 20 ms (potencia
  constante).
- **Generaciones** (`generation: [u64; 2]`): cada `prepare` incrementa la del slot. Un `Prepared`
  con una generación vieja se descarta y su player se suelta en otro hilo. Así, pulsar "siguiente"
  varias veces seguidas no deja reproducir una pista vieja.
- `Load` detiene **en ese momento** lo que suena, sin esperar a que la nueva esté lista (YouTube
  tarda segundos).
- `want_playing` (la intención del usuario) sobrevive a un `Load` en curso: pausar mientras carga
  anula el autoplay.
- Al preparar, si la pista ya está en la caché de YouTube se usa `MediaSource::File`; si no,
  `youtube::open` → `Stream` (`Source::resolve`).
- `apply_effects` se llama otra vez cuando el aout ya existe ("push the parameters onto the live
  filters").

**Filtros en vivo** (`Player::apply_effects`, `vlc.rs:470`). Las funciones internas que se usan:
- `var_Create(mp, name, type)`: declara en el media player las variables `equalizer-vlcfreqs`
  (bool) y todas las float (`declare_effect_vars`), para que el aout las herede al crear los
  filtros.
- `var_SetChecked(obj, name, VAR_FLOAT|VAR_STRING, value)`: fija el valor. Si el objeto es el aout,
  dispara los callbacks del filtro, y el filtro se reajusta sin reconstruirse.
- `vlc_list_children(mp)` / `vlc_list_release`: lista los hijos del player para encontrar el
  `audio output`. **Hack de ABI**: lee `*(object as *const *const c_char)` asumiendo que
  `vlc_common_members.object_type` es el primer campo de todo objeto VLC. Es cierto en VLC 3.x;
  **no está garantizado en 4.x**.
- La cadena `audio-filter` (`equalizer:compressor:stereo_widen:spatializer:scaletempo_pitch`, solo
  los activos y en ese orden) se fija en el player y, **solo si cambió**, en el aout (esto
  reconstruye la cadena, como las casillas del panel de VLC). Mover un slider no reconstruye nada.
- Variables: `equalizer-preamp`, `equalizer-bands` (string `"g1 g2 … "`), `pitch-shift`
  (−12…+12 semitonos, para `scaletempo_pitch`) y las listas `COMPRESSOR_VARS` (7),
  `SPATIALIZER_VARS` (5) y `WIDEN_VARS` (4) con los rangos de VLC (`Effects::clamped`).
- Presets de EQ y frecuencias: con la API **pública** (`libvlc_audio_equalizer_*`).

**Qué pasaría en Android con `libvlc.so`** *(verificar antes de decidir)*:
- `libvlc-android` (paquete `org.videolan.android:libvlc-all`) entrega `libvlc.so` con el core y
  los plugins enlazados **estáticamente** (no existe `libvlccore.so` ni carpeta `plugins/`). Por
  tanto `Vlc::load` debe cargar un único `.so`, sin `VLC_PLUGIN_PATH`.
- Es probable que `var_SetChecked`, `var_Create` y `vlc_list_children` **no estén exportados**
  (ocultos por visibilidad o por script de versión). Se comprueba con
  `llvm-nm -D --defined-only libvlc.so | grep -E "var_SetChecked|vlc_list_children|var_Create"`.
- Si no están exportados:
  - EQ: hay API pública en VLC 3 (`libvlc_audio_equalizer_new`, `libvlc_audio_equalizer_set_amp_at_index`,
    `libvlc_media_player_set_equalizer`), en vivo y sin hacks.
  - Compresor, espacializador, widen y pitch: solo con `:audio-filter=…` y variables como opciones
    del medio (`libvlc_media_add_option`) **al abrir**. Cambiarlos implica reabrir la pista y
    hacer seek, o compilar libVLC propio exportando esos símbolos.
  - En la UI de Android, la opción más honesta es "EQ en vivo, el resto se aplica en la siguiente
    canción".
- `--aout=directsound` no existe en Android: hay que usar `--aout=opensles` o `aaudio`, o no
  pasarlo. El volumen por player con OpenSL o AAudio *(verificar)* debería ser independiente;
  repetir `volume_isolation`.
- libVLC en Android necesita normalmente `JavaVM` y contexto inicializados (`libvlcjni` llama a
  `libvlc_new` desde Java). Llamarlo puramente desde Rust sin la capa JNI de VLC *(verificar)*
  puede fallar para salidas basadas en AudioTrack. La alternativa es inicializar con la clase Java
  `LibVLC` y obtener el puntero nativo.
- Archivos: en Android 10+ los archivos de la biblioteca se leen mejor por `content://` URIs
  (SAF/MediaStore). Lo natural es abrirlos como `MediaSource::Stream` con un `RandomAccess` sobre un
  file descriptor (`ParcelFileDescriptor`), lo que reutiliza el camino de callbacks actual.

### 2.3 `src/youtube.rs` y `src/online.rs`

**Por qué RustyPipe + yt-dlp:** la extracción de streams de RustyPipe 0.11 falla con el reproductor
actual de YouTube (su desofuscador no se mantiene al día), mientras que yt-dlp se parchea en días.
- RustyPipe (Innertube en Rust) hace **todo menos el audio**: búsqueda, artistas, álbumes, listas,
  mixes (`SongRadio`), géneros y moods (`music_genres`, `music_genre`), novedades, charts.
  - Cliente construido con `.no_botguard()`.
  - `storage_dir` en `cache_dir()/zuno-vlc/rustypipe` (guarda visitor data y caché de
    desofuscación).
  - Los moods se piden con `.lang(Language::Es419)` para tener nombres en español.
- yt-dlp **solo resuelve y descarga el audio**. Sin reproductor de YouTube no hay anuncios.

**Streaming en memoria** (`youtube::stream`):
1. Se lanza `yt-dlp --no-warnings --quiet --no-playlist --no-part --no-simulate -f <selector>
   --print-to-file "%(filesize,filesize_approx)s" <tmp>/zuno-vlc-size-<id>-<pid>.txt -o -
   https://music.youtube.com/watch?v=<id>`.
   - Selector: `bestaudio[acodec=opus]/bestaudio` si `prefer_opus`; si no,
     `bestaudio[ext=m4a]/bestaudio`.
   - Si existen, se añaden `--js-runtimes deno:<ruta>` o `node:<ruta>` y `--ffmpeg-location`.
   - En Windows se usa `CREATE_NO_WINDOW`.
2. Se hace polling (40 ms, hasta 40 s) del archivo lateral para conocer el **tamaño** antes de
   leer: VLC necesita `size` para poder hacer seek dentro del stream. Si yt-dlp termina antes, se
   devuelve la última línea `ERROR` de stderr.
3. `StreamBuffer`:
   - `Vec<u8>` creciente (reserva hasta 64 MiB), `Mutex` + `Condvar`; el hilo `zuno-ytdlp` copia
     en trozos de 64 KiB.
   - VLC lee con `read_at`, que bloquea hasta que hay datos.
   - `filesize_approx` puede no ser exacto: EOF real es `done || position >= size`.
4. Solo una descarga **completa, terminada con éxito y no cancelada** se guarda en la caché, como
   `<id>.webm` o `.m4a`: se escribe primero un `.part` y luego se renombra. Después corre
   `prune_cache()`.

**Caché de audio:**
- Carpeta `cache_dir()/zuno-vlc/yt-audio`.
- Límite `CACHE_LIMIT`: 3 GiB por defecto (`3 << 30`); en Ajustes, `LIMITS[settings.cache_limit]`,
  donde 0 significa sin límite.
- `prune_cache` borra por mtime más antiguo. `cached(id, opus)` decide si se reproduce como
  archivo. `cache_size()` y `clear_cache()` incluyen también la caché de carátulas.

**Contra los bloqueos de bot:**
- Si stderr contiene `"not a bot"` o `"Sign in to confirm"` (`is_bot_check`), se reintenta **una
  vez** con `--extractor-args youtube:player_client=web_music,mweb,android_vr`
  (`FALLBACK_CLIENTS`). Esos clientes se comprueban por separado y alguno suele responder.
- `explain()` traduce el error al español ("YouTube frenó las descargas…").
- yt-dlp necesita **un runtime de JavaScript** para los retos de YouTube. Por eso se empaqueta
  `node.exe`, o se usa Deno si está.
- `--no-part` evita archivos `.part` de yt-dlp; el control del archivo parcial lo lleva Koda.
- *(inferido)* Lanzar muchas resoluciones en paralelo provoca el bot-check. Hoy solo se resuelve
  la pista actual y la precarga de la siguiente; no añadir prefetch agresivo.

**Auto-actualización de yt-dlp** (`update_ytdlp_weekly`, se llama en `main.rs:5908`):
- Si el mtime de `yt-dlp.exe` tiene más de 7 días, ejecuta `yt-dlp -U` y **toca el mtime** aunque
  ya estuviera al día, para no repetirlo en cada arranque. Es silenciosa si falla.
- Ojo: si `Koda.exe` está en una carpeta sin permiso de escritura (Program Files), `-U` falla en
  silencio. Es relevante para el actualizador nuevo, ver 5.

**Guardar canciones** (`save_youtube` → `ensure_cached` → `save_from_cache`):
- Asegura el archivo en la caché (la misma descarga, con fallback) y lo convierte con
  `ffmpeg.exe`: MP3, M4A/AAC, u Opus sin recomprimir (`SAVE_FORMATS`).
- Sin ffmpeg, guarda el stream tal cual con una extensión que los reproductores entienden.
- Las etiquetas y la carátula las escribe **lofty** (`write_tags`), no ffmpeg. Los metadatos de
  lanzamiento salen de `yt-dlp --skip-download --print …` (`fetch_details`); la carátula se
  descarga con ureq, con `upscale()` del URL.
- Se guarda en `save_folder()` = `<primera raíz de biblioteca o Música>/Koda`. El mapa id→archivo
  va en `downloads.json`; `fingerprints` ("artista|título") evita duplicar lo que ya existe en
  local.

**`online.rs`:**
- Todo corre en el runtime de RustyPipe y vuelve por callback.
- Cachés JSON en `cache_dir()/zuno-vlc/online/`:
  - páginas de artista: TTL de 3 días (`ARTIST_TTL`);
  - `explore-es.json` y `mood-es-<id>.json`: TTL de 12 h (`EXPLORE_TTL`).
- Una página caducada se muestra igual y se refresca después: **funciona sin conexión**.

**Android:**
- RustyPipe compila para `aarch64-linux-android`. tokio y rustls no dan problemas *(verificar
  ureq/rustls con NDK)*.
- **yt-dlp no**: es Python y necesita un runtime de JS. Opciones, de mejor a peor:
  1. Volver a probar la extracción de streams de RustyPipe (versión más nueva). Si funciona, es la
     solución nativa: `MediaSource::Url` o un `Stream` hecho con ureq.
  2. Incrustar Python con Chaquopy y yt-dlp como dependencia pip, llamándolo por JNI. Pesa
     (~30–50 MB) y aun así falta un runtime de JS para los retos (QuickJS o el JS de Android
     WebView *(verificar soporte en yt-dlp)*).
  3. NewPipeExtractor (Java) por JNI: es lo que usan NewPipe y Zuno móvil; está mantenido y no
     necesita JS externo.
- Mientras no exista una de estas, **en Android solo funciona la música local**.

### 2.4 `src/scenes.rs` y `src/spectrum.rs`

**Integración GL** (`install_scenes`, `main.rs:5290`):
- `ui.window().set_rendering_notifier`:
  - `RenderingSetup`: con `GraphicsAPI::NativeOpenGL { get_proc_address }` se crea
    `glow::Context::from_loader_function_cstr` y `scenes::Renderer::new(gl)`.
  - `BeforeRendering`: si hay `Frame` y renderer, se dibuja la escena en una textura propia (como
    mucho 1920 px de ancho; en modo "soft", el 35 %). Se publica con
    `BorrowedOpenGLTextureBuilder::new_gl_2d_rgba_texture(...).origin(BottomLeft)` en
    `scene_a`/`scene_b` (fundido entre escenas).
  - `RenderingTeardown`: suelta todo.
- El renderer guarda y **restaura el estado GL** que Slint espera (`SavedState::take/restore`,
  `scenes.rs:295`). Si se olvida algún bind, Slint pinta mal la UI: hay que restaurar todo lo que
  se toque.
- Cada escena es `shaders/<nombre>.glsl` más `common.glsl`, y se compila la primera vez que se
  muestra. Las escenas con estela usan dos texturas que se alternan.
- Por frame se suben 2 KB: textura de 256×2 RGBA con espectro y forma de onda (`fill_data`), más
  uniforms como `u_travel` (la "velocidad" según el volumen). Ver la memoria `reference-gpu-scenes`.
- `glow = "0.18"` debe coincidir con la versión que usa Slint.

**OpenGL ES:**
- `Renderer::new` lee `gl.version().is_embedded`. Con ES, el encabezado es
  `#version 100\nprecision highp float;`; en escritorio, `#version 120`.
- Los shaders están escritos en el subconjunto común (GLSL 1.20 / ESSL 1.00).
- En Android, el backend android-activity de Slint usa femtovg sobre EGL/GLES, así que
  `NativeOpenGL` debería existir *(verificar que `set_rendering_notifier` entrega
  `NativeOpenGL` con ese backend)*.
- Puntos a revisar en ESSL 1.00:
  - texturas que no son potencia de 2 con `REPEAT` o mipmaps (no permitido);
  - `highp` en fragment shaders (opcional en ES 2.0; casi todos los móviles actuales lo soportan);
  - lectura de la textura previa como `RGBA8`;
  - ojo con `vertex_array` (los VAOs no existen en ES 2.0; el código ya los maneja según
    `vertex_arrays`).

**Espectro** (`spectrum.rs`):
- `Spectrum::start()` abre `default_output_device()` como **entrada** (WASAPI loopback de cpal,
  solo en Windows) en f32, i16 o i32.
- Análisis por FFT cada ~21 ms en el hilo de captura: 36 bandas log entre `LOW_HZ` y `HIGH_HZ`,
  256 muestras de onda y VU por canal.
- El hilo de UI lee `snapshot()` cada 16 ms (`spectrum_frame`), suaviza con `ease` y calcula
  `Beat::step` (el pulso de la Órbita).
- **Solo corre mientras hay un visualizador en pantalla** (`update_spectrum`) y nunca con
  `performance_mode`. Abrir y cerrar se hace fuera del hilo de UI.
- El loopback oye **toda la mezcla del sistema** (otras apps también).

**Android:** no hay loopback. Alternativas:
- (a) `android.media.audiofx.Visualizer` sobre el audio session id de VLC: da FFT y forma de onda,
  pero pide `RECORD_AUDIO` y hay que obtener el session id.
- (b) Pedir PCM a VLC con un filtro "visual" o `libvlc_audio_set_callbacks`. Ojo: los callbacks
  **sustituyen** la salida de audio, así que habría que reproducir uno mismo con AAudio; demasiado
  invasivo.
- (c) Desactivar espectro y escenas reactivas en Android y dejar las escenas con `u_travel`
  constante.

Recomendación: (c) primero y (a) después. La interfaz debería ser un trait `AudioTap` con el
`Snapshot` actual como salida, para que `spectrum.rs` sea solo la implementación de Windows.

### 2.5 `src/voice/`

**Arquitectura** (un hilo dueño de todo, `voice/mod.rs::run`):
- **Captura:** micrófono (cpal; `settings.voice_mic` vacío significa el predeterminado) + speakers
  (`default_output_device` como loopback, **solo Windows**). Las dos señales se bajan a 16 kHz con
  `Downsampler` (FIR windowed-sinc Blackman, corte 7,4 kHz) y van a `Feed { samples: Mutex<VecDeque<f32>>, last }`.
- **Emparejado:** bloques de 256 muestras de mic y far. Se espera al far salvo que lleve más de
  250 ms en silencio; si el far acumula más de 10 bloques, se descarta lo atrasado.
- **AEC** (`aec.rs`):
  - MDF de 16 particiones × 256 (≈256 ms), con el paso óptimo de Valin.
  - Guarda: la salida nunca es más fuerte que la entrada, y el filtro se resetea tras 20 bloques
    malos.
  - Sin supresión no lineal, a propósito: el reconocedor necesita la voz intacta.
  - Se descartaron aec3 0.4 y sonora 0.3 (puertos de WebRTC AEC3) porque comían la voz.
- **Puerta y Vosk:** a Vosk solo se le pasa audio cuando `level > max(noise·2.5, 0.0018)`, con
  0,5 s de lead y ~1 s de hangover.
  - Gramática `["oye coda","hola coda","[unk]"]` ("koda" no está en el vocabulario; "coda" sí).
  - Reglas de confianza por palabra (`set_words`): frase con "coda" ≥0,6, o "coda" suelto ≥0,9.
- **Petición:** al despertar se emite `Listening`, se precarga Whisper en un hilo y se toma 1 s de
  prefill.
  - El final se detecta con un pico adaptativo: 1,2 s de silencio después de más de 1,5 s, o un
    máximo de 9 s. Se abandona tras 4 s sin voz.
  - `follow_up`: una palabra de activación sola vuelve a escuchar una vez.
- **Whisper** (`transcribe`):
  - `whisper-rs 0.16` (whisper.cpp 1.8.3), `ggml-base.bin` f16.
  - Greedy, `language es`, hilos = paralelismo disponible acotado a 2–8, `audio_ctx` según la
    duración del clip, `temperature_inc 0.2`, `max_tokens 48`.
  - Prompt inicial: "Koda, reproductor de música. " + artistas de la biblioteca ponderados por
    reproducciones (`set_vocabulary`).
  - `without_loops()` limpia repeticiones. Se descarga de memoria tras unos minutos sin uso. Se
    probó `small q5_1`: 18,7 s por clip, demasiado lento.
- **Intent** (`intent.rs`): reglas sobre texto normalizado y tolerantes a errores de Whisper. Las
  ejecutan `App::voice_do` y `App::voice_play` en `main.rs`. Tiene tests.
- **Ducking** (`duck`, `unduck`, `fade_music`):
  - Baja a 0,35 en 400 ms y vuelve a 1,0 en 800 ms, con smoothstep.
  - `set_volume()` multiplica por `duck_level`.
- **Modelos** (descargados al activar, en `data_local_dir()/zuno-vlc/voice`):
  - `runtime/` (`libvosk.dll`, `libgcc_s_seh-1.dll`, `libstdc++-6.dll`, `libwinpthread-1.dll`,
    ≈52 MB, sacados del wheel PyPI `vosk-0.3.45-py3-none-win_amd64`);
  - `vosk-model-small-es-0.42` (≈58 MB, de alphacephei.com: la organización de GitHub da 404);
  - `ggml-base.bin` (≈142 MB, de Hugging Face `ggerganov/whisper.cpp`).
- **Diagnóstico** con `ZUNO_DEBUG`: `%TEMP%\koda-voice.log`, `koda-voice-mic.wav`,
  `koda-voice-out.wav` y `koda-voice-request-N.wav`.

**Dependencias de Windows y x86:**
- `.cargo/config.toml [env]`:
  - `LIBCLANG_PATH=tools/libclang` (el `libclang.dll` del wheel PyPI `libclang` 18.1.1);
  - `GGML_NATIVE=OFF`, `GGML_AVX/AVX2/FMA/F16C=ON`;
  - `CMAKE_MSVC_RUNTIME_LIBRARY=MultiThreaded`, `CMP0091=NEW`, `CMAKE_C/CXX_FLAGS_RELEASE="/MT /O2 /Ob2 /DNDEBUG"`.
- Esto es obligatorio porque Koda usa `+crt-static` (`[target.x86_64-pc-windows-msvc]`); sin `/MT`
  aparecen errores de enlace `__imp_…`.
- Al cambiar estas variables hay que hacer `cargo clean -p whisper-rs-sys`.
- La ruta de build de MSBuild no puede ser larga: si `whisper-rs-sys` falla en un directorio
  profundo, usar un `CARGO_TARGET_DIR` corto.
- En ejecución, `voice/mod.rs:391` comprueba `is_x86_feature_detected!("avx2")` (solo en x86_64)
  y no arranca si falta.
- **Problema para ARM64/Android:** las variables `[env]` de `.cargo/config.toml` se aplican a
  **todos los targets**. `GGML_AVX2=ON` y las flags `/MT` romperían o desoptimizarían el build de
  aarch64. `[env]` no admite cfg por target, así que la solución es:
  - mover esas variables a un `build.rs` de un crate `koda-voice` que las fije **solo** cuando
    `CARGO_CFG_TARGET_ARCH == x86_64 && TARGET_ENV == msvc`; o
  - usar un `--config` distinto por target desde scripts de build (`package.ps1` y el script de
    Android).

**Aislar la voz bajo una feature:**

```toml
[features]
default = ["voice", "visualizer", "desktop"]
voice = ["dep:whisper-rs", "dep:zip"]   # zip solo lo usa voice::prepare
```

- `mod voice;` pasa a `#[cfg(feature = "voice")] mod voice;`. Pero `voice::intent` es Rust puro y
  `main.rs` usa `phonetic`/`sound_alike` fuera de la voz (`best_song` y similares): hay que **sacar
  `intent.rs` a un módulo siempre compilado** (p. ej. `src/speech_match.rs` o el crate de dominio).
- Campos de `App` (`assistant`, `voice_hotkey`) y métodos (`set_voice`, `start_voice`,
  `voice_event`, `voice_vocabulary`): tras `cfg`, o mejor detrás de un trait `VoiceBackend` con una
  implementación nula.
- En la UI se ocultan la pestaña "Asistente" y la cápsula con una propiedad `voice-available:
  bool`.
- Para Android (fase posterior):
  - whisper.cpp compila con NEON (`GGML_NATIVE=OFF` y nada de AVX);
  - Vosk tiene `libvosk.so` para Android (AAR oficial);
  - el AEC propio sirve, pero **falta la señal far**. Mejor usar el AEC del sistema
    (`AudioSource.VOICE_COMMUNICATION` o `AcousticEchoCanceler` sobre la sesión del micro), o
    alimentar el far con el PCM que se envía a la salida si algún día Koda reproduce él mismo.
  - pide `RECORD_AUDIO` y un servicio en primer plano de tipo `microphone` para escuchar con la
    pantalla apagada.

---

## 3. UI en Slint

### 3.1 Archivos

- `ui/design.slint` (115 líneas): globals `Theme`, `Space`, `Radius`, `Font`, `Motion`,
  `Breakpoint` (`phone` 600 px, `tablet` 900 px, `min-content` 420 px, `wide-with-panel` 1280 px) y
  `Perf.low`. Es la referencia de diseño (ver `DESIGN-SYSTEM.md`).
- `ui/orbit.slint`: el componente `Orbit` en Slint puro. **Código muerto en la práctica**: se
  muestra con `if root.orbit`, pero `Settings::load` fuerza `orbit = false` (la Órbita es ahora la
  escena GPU `shaders/orbit.glsl`). Se puede borrar junto con `settings.orbit`, salvo la migración
  en `Settings::load`.
- `ui/app.slint` (~4540 líneas) exporta `AppWindow` (2927), `Island` (4092), `MiniPlayer` (4343) y
  `Tray inherits SystemTrayIcon` (4512). El estilo es `fluent-dark` (`build.rs`) y hay fuentes
  propias (Geist) en `ui/fonts`.

### 3.2 Estado del layout móvil (`tiny`)

`AppWindow.update-layout()` (`app.slint:~3170`) calcula:
- `tiny = width < Breakpoint.phone`;
- `compact` = tablet, o un panel abierto que no cabe;
- `sidebar` = 0 / 64 / 228 px;
- `panel-fills`: en tiny, la cola, los efectos y la letra ocupan todo el contenido.

Ya funciona en `tiny` (probado con `ZUNO_WINDOW_SIZE=400x820`):
- barra de pestañas inferior (`TabItem`: Inicio, Canciones, Artistas, … y "Más" como hoja);
- mini reproductor inferior en lugar de la barra de reproducción;
- cabeceras más pequeñas y botones solo con icono;
- rejillas con tiles más pequeños y estantes de Inicio estrechos (`narrow`);
- cola, efectos y letra a pantalla completa (`panel-fills`);
- Big Picture tiene diseño estrecho (`narrow: width < Breakpoint.tablet`, la letra sustituye a la
  portada).

Sigue asumiendo escritorio:

| Área | Problema en táctil | Dónde |
|---|---|---|
| Menús contextuales | `ContextMenuArea` en filas de canción (`TrackList`), tarjetas, cola y Inicio. En táctil no hay clic derecho; Slint abre `ContextMenuArea` con pulsación larga solo en algunas plataformas *(verificar en android-activity)*. Hace falta un botón "⋯" visible por fila en `tiny`, que llame al mismo menú | `app.slint:695, 770, 835, 904` |
| Elementos que solo aparecen con hover | Corazón de la fila (`opacity: favorite \|\| row.has-hover …`), botón play sobre portadas y hero (`touch.has-hover \|\| hero-play.has-hover`), info de ajustes | `:685`, `:949`, `:457` y otros |
| Teclado | `FocusScope` global: Ctrl+←/→, Ctrl+L, Ctrl+M, F11, Esc y ←/→ en Big Picture; nudge de la letra con flechas | `:3233-3242`, `:343` |
| Rueda y Shift | Sliders con paso fino con Shift y `scroll-event` | `:433` |
| Arrastrar en la cola | Reordenar con `pointer-event` y `MouseCursor.grabbing`; hace falta una zona de agarre explícita y umbral de pulsación larga | `UpNextList` / cola |
| Ventanas múltiples | `Island`, `MiniPlayer` y `Tray` son `Window` o `SystemTrayIcon` aparte: **no deben instanciarse en Android** | `main()` |
| Big Picture | Botones "ventana / pantalla completa", "mini" y "cerrar"; Esc/F11. En Android debería ser la vista "Reproduciendo" a pantalla completa | `BigPicture` |
| Ajustes | Pestañas "Isla dinámica" (2), "Pantalla completa" (5, ventana o pantalla completa), "Abrir archivos de audio con Koda" (Reproducción) y "Elegir en Windows" no aplican. "Biblioteca" (4) usa `rfd` para elegir carpeta | `SettingsView`, `:1990-1996` |
| Arrastrar archivos | Overlay `drop-hover` | `AppWindow` |

### 3.3 Propiedades y callbacks nuevos que harían falta

**Actualización (Windows y Android), en `AppWindow` y en Ajustes (nueva fila en "Reproducción" o
pestaña "Acerca de"):**

```slint
// Estado: 0 nada, 1 buscando, 2 disponible, 3 descargando, 4 lista para instalar, 5 error, 6 al día
in property <int> update-state;
in property <string> app-version;          // "1.4.0", mostrado siempre en Ajustes
in property <string> update-version;       // "1.5.0"
in property <string> update-notes;         // cuerpo del release (markdown recortado a texto)
in property <float> update-progress;       // 0..1, -1 indeterminado
in property <string> update-error;
in property <bool> update-auto;            // ajuste: buscar al iniciar
callback check-updates();
callback install-update();                 // Windows: reinicia; Android: abre el instalador
callback skip-update(string);              // no volver a avisar de esta versión
callback setting-bool("update-auto", bool) // reutiliza el canal genérico existente
```

Banner: reutilizar `notice` o crear un `UpdateBanner` encima de la barra de reproducción (en
`tiny`, encima del mini reproductor) con "Nueva versión 1.5.0 · Actualizar".

**Android:**

```slint
in property <length> inset-top;     // status bar / notch
in property <length> inset-bottom;  // barra de gestos
in property <length> inset-left;
in property <length> inset-right;
in property <bool> touch;           // sin hover: muestra botones "⋯" y corazones siempre
in property <bool> desktop;         // oculta Isla, mini, bandeja, "Elegir en Windows", ventana/pantalla completa
in property <bool> voice-available;
in property <bool> visualizer-available;
callback system-back() -> bool;     // true si la UI lo consumió (cerrar hoja/menú/panel/Big Picture)
callback request-permission(string); // "audio", "microphone", "notifications"
in property <string> permission-needed; // pantalla vacía de biblioteca: "Permite el acceso a tu música"
callback pick-library-folder();     // SAF: ACTION_OPEN_DOCUMENT_TREE
```

- **Botón atrás:** `system-back` debe cerrar, en orden: menú contextual → hoja "Más" → panel (cola,
  efectos, letra) → Big Picture → `back()` del historial (`App::back`). Si no queda nada, devuelve
  false y Android cierra o minimiza. Slint entrega el botón atrás de Android como evento de tecla
  *(verificar en 1.18 si es `Key.Back` o si hay que interceptarlo en android-activity)*.
- **Insets:** si la versión de Slint no los expone en `Window` *(verificar)*, se leen en Rust con
  `android-activity` (`WindowInsets` vía JNI) y se inyectan. Se aplican como padding del contenedor
  raíz y de la barra de pestañas.
- **Permisos:** `READ_MEDIA_AUDIO` (Android 13+) o `READ_EXTERNAL_STORAGE` (≤12), `INTERNET`,
  `RECORD_AUDIO` (voz o visualizer), `POST_NOTIFICATIONS`, `FOREGROUND_SERVICE` +
  `FOREGROUND_SERVICE_MEDIA_PLAYBACK`, `WAKE_LOCK` y `REQUEST_INSTALL_PACKAGES` (actualizador).
- **Reproducción en segundo plano:** una `NativeActivity` de Slint **no basta**. Hace falta un
  `MediaSessionService` (o `MediaBrowserServiceCompat`) en Kotlin/Java con notificación multimedia.
  Es el equivalente a `system_media.rs` y a la bandeja: el servicio llama a Rust por JNI
  (toggle/next/previous/seek) y Rust le empuja los metadatos. Sin esto, Android mata el proceso al
  apagar la pantalla.

---

## 4. Persistencia, rutas y empaquetado

### 4.1 Todo lo que Koda lee y escribe

La carpeta se sigue llamando **`zuno-vlc`** por compatibilidad. **No renombrarla** sin migrar.

| Archivo / carpeta | Ruta (Windows) | Función que la resuelve | Formato |
|---|---|---|---|
| Ajustes | `%APPDATA%\zuno-vlc\settings.json` | `main.rs::settings_path` (`dirs::config_dir`) | JSON `#[serde(default)]` |
| Listas | `%APPDATA%\zuno-vlc\playlists.json` | `playlists.rs:42` | JSON |
| Favoritos | dentro de `playlists.json`: la lista con `id == playlists::FAVORITES` (0), "Mis favoritos", siempre en `playlists[0]` (`with_favorites` la garantiza); en memoria, `favorite_keys` | `playlists.rs:38-60`, `main.rs::refresh_favorites` | JSON |
| Historial | `%APPDATA%\zuno-vlc\history.jsonl` | `stats.rs:37` | una escucha JSON por línea, append |
| Artistas seguidos | `%APPDATA%\zuno-vlc\artists.json` | `follow.rs:22` | JSON |
| Canales conocidos | `%APPDATA%\zuno-vlc\artist-channels.json` | `follow.rs:55` | JSON |
| Descargas de YouTube | `%APPDATA%\zuno-vlc\downloads.json` | `youtube.rs:489` | JSON id→ruta |
| Marca del acceso del menú Inicio | `%APPDATA%\zuno-vlc\shortcut.txt` | `platform.rs:391` | texto |
| Índice de la biblioteca | `%LOCALAPPDATA%\zuno-vlc\library.json` | `index.rs:183` (`dirs::cache_dir`) | JSON por ruta + mtime |
| Carátulas | `%LOCALAPPDATA%\zuno-vlc\art\` | `art.rs:16` | PNG |
| Letras | `%LOCALAPPDATA%\zuno-vlc\lyrics\<hash>.json` | `lyrics.rs:107` | JSON |
| Audio de YouTube | `%LOCALAPPDATA%\zuno-vlc\yt-audio\<id>.webm` o `.m4a` | `youtube.rs:125` | binario |
| RustyPipe | `%LOCALAPPDATA%\zuno-vlc\rustypipe\` | `youtube.rs:46` | lo gestiona RustyPipe |
| Páginas online | `%LOCALAPPDATA%\zuno-vlc\online\artist-*.json`, `explore-es.json`, `mood-es-*.json` | `online.rs:159, 356` | JSON con `fetched` |
| Modelos de voz | `%LOCALAPPDATA%\zuno-vlc\voice\` (`runtime\`, `vosk-model-small-es-0.42\`, `ggml-base.bin`) | `voice/mod.rs:89` (`dirs::data_local_dir`) | binarios |
| Icono de identidad | `%LOCALAPPDATA%\zuno-vlc\koda.png` | `platform.rs:191` | PNG |
| Marca de tipos de archivo | `%LOCALAPPDATA%\zuno-vlc\file-types.txt` (`"2\|<exe>"`) | `platform.rs:712` | texto |
| yt-dlp instalado aparte | `%LOCALAPPDATA%\zuno-vlc\bin\yt-dlp.exe` | `youtube::ytdlp_path` | exe |
| Canciones guardadas | `<primera raíz de biblioteca o Música>\Koda\` | `App::save_folder` | MP3/M4A/Opus |
| Temporales | `%TEMP%\zuno-vlc-size-<id>-<pid>.txt`, `koda-voice*.wav/log` | `youtube::stream`, `voice` | texto / wav |
| Registro | `HKCU\Software\Classes\Koda.Audio`, `…\Applications\Koda.exe`, `HKCU\Software\Koda\Capabilities`, `RegisteredApplications` | `platform::register_file_types` | registro |

**Junto al exe** (`platform::tool`: `<exe>\<nombre>`, luego `<exe>\tools\<nombre>`, luego `PATH`):
`yt-dlp.exe`, `tools\ffmpeg.exe`, `tools\node.exe`, `deno.exe`. VLC en `<exe>\vlc\`
(`vlc::candidate_dirs`).

**Android:** `dirs` en Android devuelve `None` para casi todo (no hay `$HOME` ni XDG). El patrón
actual, `dirs::config_dir().unwrap_or_else(std::env::temp_dir)`, terminaría en un temporal que el
sistema borra. Hay que **centralizar todas las rutas** en un módulo `paths` con tres funciones
(`config()`, `cache()` y `data()`) que en Android usen `AndroidApp::internal_data_path()` y la caché
del contexto (JNI `getCacheDir`). Hoy hay 13 sitios que repiten `.join("zuno-vlc")`: es el refactor
más barato y de menor riesgo, y conviene hacerlo **antes** que el resto.

### 4.2 `package.ps1`

- Compila con `cmd /c "cargo build --release"`: PowerShell 5.1 convierte los warnings de cargo en
  stderr en errores. El perfil release usa `lto`, `codegen-units=1`, `strip` y `opt-level=3`, con
  CRT estático, así que no necesita el Visual C++ Redistributable.
- Construye en `dist\.build-<fecha>` y solo al final mueve a `dist\Koda`. **Si Koda se está
  ejecutando desde `dist\Koda`, no lo toca** y deja la versión nueva en la carpeta de staging
  (borrar archivos bajo un Koda en marcha lo rompe).
- **Normal:** solo `Koda.exe`, que usa VLC, yt-dlp, Node y ffmpeg del sistema.
- **`-Portable`** (lo que se distribuye):

| Componente | Origen | Peso aprox. |
|---|---|---:|
| `Koda.exe` | `target\release\zuno-vlc.exe` (incluye whisper.cpp estático) | 41 MB |
| `vlc\` | `%ProgramFiles%\VideoLAN\VLC`: `libvlc.dll`, `libvlccore.dll` y plugins de `access, audio_filter, audio_mixer, audio_output, codec, demux, keystore, logger, meta_engine, misc, packetizer, stream_extractor, stream_filter`, sin codecs de vídeo (x264/x265/vpx/aom/dav1d…). Después `vlc-cache-gen.exe` regenera la caché de plugins | 71 MB |
| `yt-dlp.exe` | copia de `%LOCALAPPDATA%\zuno-vlc\bin` o la última de GitHub | 23 MB |
| `tools\node.exe` | Node del sistema o `node-v22.11.0-win-x64.zip` | 86 MB |
| `tools\ffmpeg.exe` | `ffmpeg-release-essentials.zip` de gyan.dev | 101 MB |
| `LEEME.txt` | generado por el script (UTF-8) | — |
| **Total** | `dist\Koda` ≈ 319 MB; `dist\Koda-portable.zip` ≈ 140 MB | |

  Las descargas se cachean en `%LOCALAPPDATA%\koda-build`. Los modelos de voz **no** se empaquetan
  (~250 MB): se descargan al activar el asistente.

**Versionado actual:**
- No existe. `Cargo.toml` sigue en `0.1.0`, nada usa `env!("CARGO_PKG_VERSION")`, `build.rs` no
  graba versión en los recursos (solo `ProductName`, `FileDescription` y `CompanyName`), y ni
  `LEEME.txt` ni la UI la muestran.
- **No hay repositorio git** (`.gitignore` existe, pero no hay `.git`).

Requisitos para el actualizador:
1. `git init` y un repo en GitHub. Revisar `.gitignore`: `target/`, `dist/`, `tools/libclang/`
   (pesa) y `reference/` (es otro proyecto).
2. Versión semver en `Cargo.toml` como única fuente: `env!("CARGO_PKG_VERSION")` en Rust, la
   propiedad `app-version` en la UI y `FileVersion`/`ProductVersion` con winresource en `build.rs`.
3. `package.ps1` debe poner la versión en el nombre del zip (`Koda-<ver>-windows-x64.zip`), generar
   `SHA256SUMS` y escribir la versión en `LEEME.txt`.

---

## 5. Gotchas, deuda técnica y recomendaciones

### 5.1 Cosas frágiles y bugs ya resueltos que pueden volver

1. **Codificación.**
   - `src/engine.rs` empieza con BOM y tiene mojibake en comentarios (`â€”`, `â€¦`).
   - **Nunca editar fuentes con PowerShell `Set-Content`/`Out-File`**: estropean los acentos. Usar
     el Edit del editor o Python con `encoding='utf-8'` y `newline=''`.
   - **Si `settings.json` se escribe con BOM, Koda carga los valores por defecto en silencio**
     (`serde_json` falla y `unwrap_or_default`). Pasó durante las pruebas. Cualquier script o
     instalador que toque los JSON debe escribir UTF-8 **sin** BOM.
2. **Cualquier error de lectura borra los ajustes.** `Settings::load` hace `.ok()…unwrap_or_default()`:
   un campo con un tipo incompatible tras un refactor reinicia **todos** los ajustes. Al
   renombrar o cambiar el tipo de un campo, usar `#[serde(alias = …)]` o migrar, como ya se hace
   con `orbit` → `visualizer`. Añadir campos es seguro gracias a `#[serde(default)]`.
3. **`with_app` reentrante no hace nada** (1.2). Al partir `main.rs`, no convertir llamadas
   diferidas en llamadas directas.
4. **El volumen se salta el ducking.** `on_volume_changed` (`main.rs:~5630`) envía
   `Command::Volume(volume / 100.0)` directamente, sin pasar por `App::set_volume` (`main.rs:3739`,
   que aplica `output_volume()` y multiplica por `duck_level`). Si el usuario mueve el volumen mientras el asistente escucha, la música salta
   al nivel completo. Hay que unificarlo en `set_volume`.
5. **Soltar un `Player` en el hilo equivocado** congela la UI o el engine (detener VLC espera a su
   hilo de entrada). Siempre con `discard`.
6. **Orden en `Drop for Player`**: primero `cancel()` y luego `stop`/`release` (2.2).
7. **Generaciones del engine**: si se quita el contador, pulsar "siguiente" rápido hace sonar
   pistas viejas.
8. **El pipeline de stderr de yt-dlp**: el código lee stderr solo cuando el proceso termina. Si
   alguna vez se usa un `--verbose`, el pipe se puede llenar y bloquear a yt-dlp. Mantener
   `--quiet --no-warnings`.
9. **La caché solo acepta descargas completas.** Si se toca `fill_from`, conservar las tres
   condiciones (`finished && !cancelled && !empty`) y el paso `.part` → `rename`. Si no, se cachean
   archivos truncados que luego "se cortan" para siempre.
10. **Rutas de whisper-rs-sys**: ver 2.5 (ruta larga de MSBuild, libclang, `/MT`, `cargo clean -p`
    después de cambiar `[env]`).
11. **El exe se bloquea mientras corre** (y a veces Defender lo bloquea un momento): hay que cerrar
    `zuno-vlc`/`Koda` antes de recompilar o empaquetar. `dev.ps1` lo hace.
12. **"Abrir ubicación"** usa `explorer` con `raw_arg("/select,\"ruta\"")`. Con `arg()` normal,
    Rust reescapa las comillas y Explorer abre Documentos (bug ya corregido).
13. **Explorador e instancia única**:
    - el mutex `Local\Koda.SingleInstance` y el pipe `\\.\pipe\Koda.Open.<usuario>`;
    - `AllowSetForegroundWindow(ASFW_ANY)` en la instancia que envía, o la ventana no pasa al
      frente;
    - `open_timer` agrupa varios archivos seleccionados en una sola lista;
    - `register_file_types` solo se reescribe si cambia la marca `"2|<exe>"`: si se mueve el exe,
      se vuelve a registrar.
14. **Cosas de la voz que dependen del idioma**:
    - "koda" no está en el vocabulario de Vosk (se usa "coda");
    - "quita" no debe tratarse como palabra de activación (`sound_alike(…, "kuda") >= 0.75`);
    - "pon mi música favorita" significa PlayFavorites, no Like.

    Los tests de `intent.rs` y `main.rs::tests` cubren estos casos: **ejecutar `cargo test` en cada
    paso del refactor** (hoy pasan 43; hay 4 ignorados que necesitan red o VLC).
15. **Tamaño del build de depuración**: `[profile.dev] debug = "line-tables-only"`. Con debug info
    completa, el código que genera Slint hacía crecer `target/` decenas de GB.
16. **Isla Dinámica + winit**: con dos ventanas, sin los parches de 2.1 vuelven los tirones.

### 5.2 Código muerto o a medio terminar

- `ui/orbit.slint` y `Settings.orbit` / `set-orbit`: ya no se usan (solo queda la migración).
- `Settings.spectrum_soft`, `spin_big` y `spectrum`: se guardan y algunos se leen poco. Comprobar
  cuáles muestra hoy la UI antes de borrarlos.
- `#[allow(dead_code)]`: `vlc::Player::volume_percent`, `youtube::StreamBuffer::complete_bytes` y
  uno en `voice/vosk.rs:161`.
- `View::YouTube` ya no es una pestaña (es "resultados de búsqueda desde Inicio"). Su nombre
  confunde.
- La documentación antigua de Zuno en `docs/` (ver el aviso al inicio).
- Arrastrar archivos desde el Explorador **no se ha probado de punta a punta** (no se pudo
  simular).
- `platform::reveal_in_explorer` y `open_default_apps` no tienen `cfg`: compilan en otros SO, pero
  lanzan `explorer` y `ms-settings:`.

### 5.3 Auto-actualización desde GitHub Releases (diseño recomendado)

Común a las dos plataformas:
- Un módulo `update.rs` en el crate compartido:
  - `GET https://api.github.com/repos/<owner>/<repo>/releases/latest` con ureq, sin token y con
    `User-Agent: Koda-Updater`;
  - comparar `tag_name` (`v1.5.0`) con `CARGO_PKG_VERSION` usando semver;
  - elegir el asset por nombre: `Koda-<ver>-windows-x64.zip` o `Koda-<ver>-android-arm64.apk`;
  - descargar en streaming con progreso a `cache()/updates/`;
  - **verificar el SHA-256** contra `SHA256SUMS` del mismo release;
  - comprobar al iniciar como mucho cada 24 h, siempre en un hilo, y respetar `skip-update`.
- Las notas del release van a `update-notes`.

**Windows:**
- Un exe en uso no se puede sobrescribir, pero **sí renombrar**. Flujo:
  1. descomprimir el zip en `<exe_dir>\.update-<ver>\`;
  2. mostrar "Lista para instalar" (`update-state = 4`);
  3. al pulsar "Reiniciar", o al salir:
     - renombrar `Koda.exe` → `Koda.old.exe`, y `vlc\` → `vlc.old\` si cambia;
     - mover lo nuevo a su sitio y relanzar `Koda.exe --updated`;
     - salir.
  4. Al arrancar, borrar `*.old*` y `.update-*`.
- Si `exe_dir` no tiene permiso de escritura (Program Files), descargar y avisar de que hay que
  descomprimir manualmente. Alternativa: un instalador en el futuro.
- La instancia única (mutex) debe liberarse **antes** de relanzar; si no, la nueva instancia le
  pasa el mensaje a la vieja y termina. Hay que soltar el mutex y salir del loop primero, o lanzar
  la nueva con un flag que espere a que el mutex quede libre.
- `yt-dlp.exe` se sigue actualizando solo (`-U`): el actualizador **no** debe sobrescribirlo con
  una versión más vieja del zip. Conservarlo si es más reciente (mtime o `--version`).
- Mantener el mismo nombre de carpeta y de exe, para que el registro (`file-types.txt`) y los
  accesos directos sigan valiendo.

**Android:**
- APK firmado siempre con **la misma clave**: si cambia, Android rechaza la actualización. Hay que
  guardar el keystore fuera del repo.
- Flujo:
  1. descargar a `getCacheDir()/updates`;
  2. `PackageInstaller` (sesión), o `Intent.ACTION_VIEW` con `FileProvider` y
     `application/vnd.android.package-archive`;
  3. pedir `REQUEST_INSTALL_PACKAGES` y comprobar `canRequestPackageInstalls()`. Si no está
     permitido, abrir `Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES`.
- Todo esto es JNI y conviene meterlo en la misma capa Kotlin que el `MediaSessionService`.
- `versionCode` debe crecer en cada release: derivarlo de semver (p. ej. `1_05_00`).

### 5.4 Cómo dividir `src/main.rs` (recomendación)

Objetivo: un crate de librería compartido y dos "hosts" finos, con pasos pequeños y verificables
(compilar, ejecutar `cargo test` y una prueba manual por paso).

```
koda/                         (workspace)
├─ crates/koda-core/          lib, sin Slint ni Windows: puro dominio, con tests
│   ├─ paths.rs               ← NUEVO: config/cache/data por plataforma (4.1)
│   ├─ settings.rs            Settings + migraciones (sin campos de isla/mini → DesktopSettings aparte, con serde flatten)
│   ├─ track.rs               Track, fingerprint, sort_tracks
│   ├─ queue.rs               queue/order/index/ids + after/before/shuffle/repeat (testeable sin UI)
│   ├─ matching.rs            similarity, name_score, part_of, bare_title, spoken + voice/intent.rs
│   ├─ index.rs  library.rs  playlists.rs  follow.rs  stats.rs  lyrics.rs  art.rs
│   ├─ online.rs  youtube/    (búsqueda RustyPipe siempre; resolver de audio detrás de un trait)
│   └─ update.rs              GitHub Releases (5.3)
├─ crates/koda-audio/         engine.rs + vlc.rs (loader con cfg windows/android), trait AudioTap
├─ crates/koda-voice/         (feature) voice/ sin intent; build.rs con las vars de whisper solo para x86_64-msvc
├─ crates/koda-ui/            lib: ui/*.slint + App (lo que hoy es `impl App`) + trait Platform
│   └─ platform.rs            trait Platform { file_dialog, recycle, reveal, clipboard, accent, media_session, keep_awake, request_permission, … }
├─ apps/desktop/              bin Koda.exe: main() actual, Island, MiniPlayer, Tray, SMTC, hotkey, instancia única, winit drop,
│                             platform_windows.rs (el platform.rs de hoy), vendor/ patch
└─ apps/android/              cdylib `android_main(app: AndroidApp)` + proyecto Gradle (MediaSessionService, PackageInstaller, permisos)
```

Orden recomendado, de menor a mayor riesgo:
1. `git init`, commit y anotar los 43 tests verdes como base.
2. Crear `paths.rs` y sustituir los 13 `dirs::…join("zuno-vlc")` **sin cambiar ninguna ruta** en
   Windows.
3. Mover a módulos propios (todavía en el mismo crate) lo que no toca `App`: `Track`, `matching`
   (con `intent.rs` fuera de `voice/`), helpers y `Settings`. Ejecutar `cargo test`.
4. Extraer la cola a `queue.rs` como struct propio con tests unitarios nuevos (shuffle, repeat,
   move e insert-next). Es la lógica que más se rompe al refactorizar.
5. Añadir las features `voice`, `visualizer` y `desktop` y los `cfg` en `main.rs`. Comprobar que
   `cargo build --no-default-features` compila en Windows.
6. Crear el trait `Platform` y hacer que `App` lo reciba (`Box<dyn Platform>`). Mover a la
   implementación de escritorio isla, mini, bandeja, SMTC, rfd, arboard, recycle, reveal, accent y
   hotkey.
7. Partir la UI: `ui/app.slint` con `AppWindow` (portable) y `ui/desktop.slint` con `Island`,
   `MiniPlayer` y `Tray` (`SystemTrayIcon` no debe compilarse para Android). Dos
   `slint_build::compile` según el target.
8. Convertir en workspace (`koda-core`, `koda-audio`, `koda-ui`, `apps/desktop`). En este punto el
   comportamiento en Windows debe ser idéntico; el `[patch.crates-io]` va en el `Cargo.toml` del
   workspace.
9. `apps/android`: primero solo música local con VLC (resolver la carga de `libvlc.so`, 2.2), luego
   `MediaSessionService`, luego el actualizador, luego YouTube (2.3), y la voz y el visualizador al
   final.

Reglas durante el refactor:
- No cambiar los nombres de los campos de `Settings` (o usar `alias`).
- No tocar las rutas en Windows.
- No reescribir `engine.rs`, `vlc.rs` ni `voice/aec.rs` "de paso".
- Cada paso debe dejar `cargo test` verde y Koda abriendo y reproduciendo (local y YouTube).
- Hacer backup y restaurar `settings.json`, `playlists.json` e `history.jsonl` del usuario antes de
  probar.

### 5.4 b Listas de Spotify (desde 0.3.10)

- `spotify::fetch`: la página embed da el nombre, 100 canciones y un token anónimo; con él,
  `spclient.wg.spotify.com/playlist/v2` da todas las URIs (páginas de 5000) y
  `extended-metadata` (protobuf, 500 por petición) los títulos. No es una API documentada: si
  falla, quedan las 100 primeras y `List::partial` lo dice en el mensaje final.
- `App::spotify_step` busca de 60 en 60 y va llenando la lista. El trabajo vive en
  `spotify-import.json` (config) y sigue solo al reabrir Koda; «Detener» lo borra.
- Comprobaciones con red: `cargo test --lib a_long_list -- --ignored --nocapture` y
  `KODA_SPOTIFY=<id> cargo test --lib real_songs -- --ignored --nocapture`.
- `AUTOEQ_PROFILES`: añadir siempre al final (se guarda la posición); el orden que ve el usuario
  sale de `display_order`.

### 5.4 c Novedades de 0.4.0

- **Inicio inmediato** (`youtube.rs`, `Head`/`Spliced`): el cliente iOS da el primer megabyte (unos
  50 s de música) en ~1 s; yt-dlp o NewPipe traen el resto del mismo itag y se comprueba que los
  bytes coinciden antes de empalmar. Si algo falla, queda el camino anterior.
- **Letra palabra por palabra** (`lyrics.rs`): campo `lyricsfile` de LRCLIB; `Karaoke.sung` da el avance.
- **Tu año en Koda**: `recap.rs` (cálculo puro), `recap_ui.rs` (escenas, sonido, imagen con resvg),
  `ui/recap.slint`. Mientras está abierto, `recap_takes` desvía los eventos del motor: sus
  fragmentos no cuentan como escuchas ni mueven la cola, y al cerrar vuelve lo que sonaba.
- **Sorpréndeme** (`surprise.rs`): 3 de cada 5 de lo habitual a esa hora, 1 favorita, 1 sin oír.
- **Temporizador** (`sleep.rs`), al pie de la cola. «Al terminar la canción» quita la precarga.
- **¿Qué está sonando?** (`recognize/`): `shazam.rs` hace la huella (16 kHz mono, FFT de 2048 cada
  128 muestras, picos en cuatro bandas) y pregunta a los 3, 5, 8 y 12 s. Dirección y formato no son
  públicos: pueden dejar de funcionar. Solo sale la huella, con identificadores nuevos cada vez y sin
  ubicación. En Windows escucha el equipo (WASAPI) o el micrófono; en Android, `KodaMic.kt`. Koda se
  pausa mientras escucha. `KODA_HEAR` + prueba `names_real_songs` la comprueba con canciones.
- **Reloj de lo que se oye** (`audio_out.rs`, `HeardClock`): la posición sale de las muestras que ya
  sonaron, no del reloj de VLC, que solo se renueva cada segundo. La letra depende de él.
- **Inicio** (`render_home`): enseña lo guardado al momento aunque esté caducado
  (`artist_for_home`, `list_for_home`) y lo renueva por detrás; `home_soon` junta las respuestas y
  `show_home_rows` solo toca las filas que cambian. `HomeView.built` crea las filas de una en una.
- **Música del resumen** (`recap_change`): misma canción, sigue; otra, baja, cambia y sube.
- **Isla**: con la música en pausa se repinta una vez por segundo (`island_heal`), porque Windows
  puede dejar en ella restos de otra ventana. El fallo no se logró reproducir.
- **Equipos modestos** (`platform::modest_device`): dos núcleos o menos de 4,3 GB arrancan en modo
  rendimiento.
- **Partes sin música** (`skip.rs`): SponsorBlock por prefijo de hash de 4 caracteres.
- **Listas automáticas** (`smart.rs`, `View::Smart`): se calculan aparte del hilo de la interfaz cuando
  `smart_stale` (algo se escuchó o se añadió) y se ven en el estante sobre «Tus listas».
- **Enlaces en el buscador** (`links.rs`): YouTube, Spotify, Apple Music y Deezer. Solo viaja el id leído.
- **Paleta Ctrl+K** (`palette.rs`), **repetir un tramo** (`mark_stretch`, en la cola) y **botones en la
  barra de tareas** (`taskbar.rs`, `ITaskbarList3` por su vtable).
- **Copia de seguridad** (`backup.rs`): nunca lleva `connect.json`. Lo restaurado espera en
  `restaurar.koda` y se aplica al arrancar, antes de leer nada.
- **Sonido por salida** (`output_is`): cada 4 s se mira la salida en uso, solo con el ajuste activo.
- **Animación según se vea la ventana**: propiedades `awake`, `focused` y `beat` en `app.slint`.

### 5.4 d Un teléfono como anfitrión (desde 0.4.1)

- `src/host.rs`: papeles, tiempo despierto y reencuentro. Un equipo tiene un solo papel: activar «Permitir que lo controlen» apaga el modo de control, y al revés.
- `connect::start_server` recibe un `PairGate`. En Android solo deja vincular con Koda delante y Ajustes › Control remoto abierto. Los ya vinculados no dependen de eso.
- `phone` viaja en el anuncio y en las credenciales (`#[serde(default)]`, así que las versiones viejas siguen valiendo). A un teléfono no se intenta llegar por el túnel USB, y quien es anfitrión tampoco lo usa (`HOSTING`): su puerto local es su propio servidor.
- Android: `KodaBridge.setHosting` hace que `KodaPlaybackService` mantenga WakeLock, WifiLock y MulticastLock con un aviso. `host_keep` los suelta tras 15 min en pausa y sin órdenes; se recuperan al abrir Koda.
- El volumen remoto de un teléfono es el del sistema (`setMusicVolume`, 0 a 100), no `settings.volume`.
- Si fallan 3 consultas, `find_host_again` busca el mismo `host_id` en la red; a las 8 se da por perdido.
- Prueba con un teléfono real y el PC como mando: `drives_a_phone` (ignorada; `KODA_PIN`, `KODA_WATCH`).

### 5.5 Variables de entorno de diagnóstico (útiles en el refactor)

| Variable | Efecto |
|---|---|
| `ZUNO_DEBUG` | Trazas del engine, yt-dlp y voz (`%TEMP%\koda-voice.log` y WAVs) |
| `ZUNO_UI_DEBUG` | `ui-slow`, `ui-stall` y fps por ventana |
| `ZUNO_MUTE` | Reproduce en silencio |
| `ZUNO_AUTOPLAY` (`=big`, `=mini`) | Reproduce la biblioteca al arrancar y abre Big Picture o el mini |
| `ZUNO_OPEN=yt:<consulta>` | Abre una búsqueda de YouTube Music |
| `ZUNO_WINDOW_SIZE=400x820` | Tamaño lógico de la ventana (sirve para probar el layout `tiny`) |
| `ZUNO_VLC_DIR` | Carpeta de VLC alternativa |
| `SLINT_LIVE_PREVIEW=1` + `--features live` | Recarga `ui/*.slint` en caliente (`dev.ps1 -Live`) |
