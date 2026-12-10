# Plan Maestro de Evolución de Koda: Motor Acústico «DeepSound», Sincronización Multi-Cuenta y Minimalismo Configurable

> **Estado**: Documento de arquitectura, investigación comparativa y planificación UX/UI (sin cambios de código aún).  
> **Referencias analizadas**: [`LUC4N3X/Levyra-deepsound`](https://github.com/LUC4N3X/levyra-deepsound) · [`aarush-io/melo`](https://github.com/aarush-io/melo) · Base actual de Koda (`v0.2.1`, [`docs/DESIGN-SYSTEM.md`](DESIGN-SYSTEM.md)).  
> **Marcos de diseño aplicados**: *Emil Kowalski Design Engineering* · *Taste Design (Anti-Slop)* · *Impeccable (`Operate` & `Shape`)*.

---

## Resumen Ejecutivo

Koda parte de una ventaja arquitectónica que **ni Levyra ni Melo tienen**: un **único núcleo nativo en Rust + Slint** compartido entre **Windows x64** y **Android ARM64**, sin Electron, sin máquinas virtuales pesadas en escritorio y con sincronización LAN cifrada propia (*Koda Connect*).

- **De `Levyra-deepsound`** conviene adoptar y superar su **pipeline DSP psicoacústico y de transiciones** (aclarando primero que *DeepSound* **no es un códec de archivo**, sino una cadena de procesamiento de audio), lo que además **resuelve de raíz la distorsión actual de los efectos de audio en Koda Android**, sumando **AutoMix rítmico**, **SponsorBlock musical**, **letras sílaba a sílaba (`TTML`)**, **Radio mundial en vivo** y **Koda Jam**.
- **De `aarush-io/melo`** conviene adoptar su **modelo de biblioteca unificada desacoplada del motor de audio** (*Smart Resolver*: tus playlists de Spotify y YouTube Music conviven con tus FLAC locales en una sola cola), **salida Bit-Perfect para DACs**, **Speed Dial** en Inicio, **tarjetas de letras compartibles**, **Scrobbling (`ListenBrainz` / `Last.fm`)** y **Android Auto**.
- **ADN innegociable de rendimiento («Cero Grasa, Máxima Velocidad»)**: cada función nueva se diseña bajo un presupuesto estricto de **cero asignaciones en el hilo de audio**, **cero runtimes pesados (`0 MB` de WebView2/Electron/ONNX base)**, liberación automática de memoria gráfica en segundo plano y sincronización perezosa (*lazy/diferencial*), manteniendo el consumo de RAM y batería al mínimo sin sacrificar ninguna función ni comodidad.
- **Filosofía de interfaz**: resolver la tensión entre *máxima potencia configurable* y *minimalismo intuitivo* mediante **Revelación Progresiva en 3 Capas** (excelencia invisible de fábrica → controles humanos de 1 toque → vista *Estudio* desplegable en línea sin modales).

---

## Parte 1 — Análisis de `LUC4N3X/Levyra-deepsound` y el Motor «Koda DeepSound»

### 1.1 Aclaración técnica fundamental: ¿Es *DeepSound* un códec de audio?

**No.** *DeepSound* (el apellido histórico del repositorio `LUC4N3X/Levyra-deepsound`) **no es un códec de compresión o contenedor** como `FLAC`, `Opus`, `AAC` o `MP3`. De hecho, Levyra decodifica exactamente esos mismos formatos estándar apoyándose en `Media3 / ExoPlayer` en Android y en `libVLC` en escritorio.

Lo que hace especial a *Levyra-deepsound* es su **cadena de post-procesamiento acústico (DSP), normalización perceptual y mezcla inteligente** situada *después* del decodificador y *antes* del DAC:

1. **Ecualización Paramétrica (PEQ) con soporte *AutoEq*** (curvas de corrección específicas para miles de modelos de auriculares, en vez de solo barras fijas).
2. **Normalización de sonoridad perceptual (*Loudness Normalization* / `ReplayGain` / `LUFS`)** para igualar pistas locales dinámicas con masters online comprimidos sin destruir el rango dinámico.
3. **Procesamiento espacial binaural y refuerzo psicoacústico de subgraves**.
4. **AutoMix asistido por detección de *beats/downbeats*** (en Levyra implementado con *Beat This!* sobre *ONNX Runtime*).

### 1.2 Factibilidad para Koda: ¿Es buena idea? ¿Cómo lo superamos?

**Veredicto: Es una idea excelente y altamente factible (9/10), siempre que la implementemos en un grafo DSP propio en Rust en lugar de depender de los filtros internos de VLC.**

#### 1.2.1 Diagnóstico Real en Código: Por qué Android suena bien normalmente, pero suena muy mal al activar Efectos

Tras auditar [`src/vlc.rs`](../src/vlc.rs) y [`KodaBridge.kt`](../android/app/src/main/java/com/koda/player/KodaBridge.kt), el síntoma que observas en Android tiene una explicación técnica exacta:

- **Por qué en seco (efectos apagados) Android suena limpio ([`src/vlc.rs:306-318`](../src/vlc.rs#L306-L318))**: Koda fuerza explícitamente `--audio-resampler=soxr,any`, `--soxr-resampler-quality=3` y `--no-audio-time-stretch`. Eso evita el remuestreador por defecto de VLC (que producía *aliasing* agudo al convertir `44.1 kHz → 48 kHz` para Android `AudioTrack`) y apaga el filtro `scaletempo`.
- **Por qué el sonido se degrada severamente en Android apenas activas cualquier efecto**: confluyen **cinco fallos reales** en la ruta de filtros de VLC sobre Android:
  1. **Saturación digital dura (*Hard Digital Clipping*) por falta del limitador flotante de Windows**:
     - En **Windows**, el mezclador compartido de `WASAPI` trabaja en coma flotante (`Float32`) e incluye un limitador del sistema (`CAudioLimiter`) que amortigua picos por encima de `0 dBFS` antes de llegar al DAC, disimulando los excesos de ganancia de VLC.
     - En **Android (`android_audiotrack`)**, la salida hacia `PCM 16-bit` **no perdona ningún pico superior a `0 dBFS` (`1.0f`)**: recorta la onda en seco generando distorsión cuadrada audible al instante.
     - Con el EQ activo en `eq_preamp = +12.0 dB` (ganancia unidad del EQ de 1 paso de VLC en [`src/vlc.rs:733, 788`](../src/vlc.rs#L733)), basta subir bandas, elegir un preset (*Rock*, *Pop*, *Graves*) o sumar `X-Bass` (cuyos filtros adyacentes de `31/63/125 Hz` suman energía constructiva superando el margen fijo `BASS_HEADROOM_DB` de `10 dB`) sobre canciones modernas masterizadas a `0 dBFS` para saturar continuamente los graves y las voces.
  2. **`Compresor` y `Volumen automático (AGC)` disparan transitorios de `+7` a `+8.4 dBFS` ([`src/vlc.rs:791, 839-848`](../src/vlc.rs#L839-L848))**:
     - El compresor por defecto inyecta `makeup-gain = +7.0 dB` con `25 ms` de ataque, y el `AGC` al `50 %` inyecta **`+8.4 dB` de ganancia fija (`makeup`) con `20 ms` de ataque**. Durante esos primeros `20–25 ms`, cada golpe de bombo, caja o consonante pasa **sin comprimir pero amplificado `+8.4 dB` por encima del tope digital**, destrozando el audio en Android.
  3. **`Spatializer` (*Freeverb*) y `Stereo Widen` (retardo comb con bug de VLC 3)**:
     - `spatializer` ([`src/vlc.rs:793`](../src/vlc.rs#L793)) activa una reverb *Freeverb* enorme (`roomsize = 0.85`, `wet = 40 %`, `dry = 50 %`) que emborrona todo con eco metálico de baño y cuyos 8 filtros *comb* en paralelo vuelven a superar `0 dBFS`.
     - `stereo_widen` ([`src/vlc.rs:658-661, 795`](../src/vlc.rs#L658-L661)) aplica un retardo fijo de `20 ms` con realimentación `0.3` (efecto *flanger*/tubo hueco) y sufre un bug interno de memoria en VLC 3 documentado en el propio código.
  4. **`Pitch` (`scaletempo_pitch`, [`src/vlc.rs:870`](../src/vlc.rs#L870)) reactiva el artefacto WSOLA**:
     - Al activarlo, vuelve a insertar troceado temporal por ventanas solapadas (exactamente la fluctuación de fase que `--no-audio-time-stretch` había corregido en la línea 317).
  5. **`android.media.audiofx.Visualizer` fuerza el mezclador lento de AudioFlinger ([`KodaBridge.kt:112`](../android/app/src/main/java/com/koda/player/KodaBridge.kt#L112) + [`src/vlc.rs:384`](../src/vlc.rs#L384))**:
     - Al atar una sesión `audiotrack-session-id` al `Visualizer` del sistema Android, Android desactiva la vía rápida `FastMixer` de baja latencia y pasa el audio por la cadena de efectos de `AudioFlinger` (donde capas OEM como Dolby Atmos / MiSound / SoundAlive aplican compresión adicional agresiva cuando detectan niveles cercanos a `0 dBFS`). Además, mutar `"audio-filter"` en caliente sobre `aout` ([`src/vlc.rs:673-680`](../src/vlc.rs#L673-L680)) reconstruye los conversores de formato de VLC en mitad de la canción provocando chasquidos.

> **Cómo lo resuelve este plan al 100 %**:  
> 1. **Corrección estructural definitiva (`Koda DeepSound` en Rust)**: al procesar todo el DSP en coma flotante `f32`/`f64` dentro de Rust, reemplazar el AGC compresor por **normalización limpia `LUFS`**, cambiar *Freeverb* por **Crossfeed binaural real**, colocar un **Limitador *True-Peak* (`-1.0 dBTP`) con `1.5 ms` de *lookahead*** justo antes de entregar el PCM a Android, y alimentar el espectro desde nuestro propio *ring-buffer* en Rust (**eliminando por completo `android.media.audiofx.Visualizer`**), Android recuperará la ruta rápida `FastMixer`/`AAudio` y **jamás volverá a distorsionar aunque subas todos los graves al máximo**.  
> 2. **Mitigación inmediata si se toca `src/vlc.rs` antes del motor completo**: bajar automáticamente `eq_preamp` en función de la ganancia máxima positiva de las bandas (`auto-headroom`), eliminar el `makeup-gain` explosivo del AGC y no instanciar `Visualizer` en Android salvo cuando haya un visualizador abierto en pantalla.

#### 1.2.2 Otros límites estructurales actuales en [`src/vlc.rs`](../src/vlc.rs)
Además del problema acústico en Android, depender de los filtros internos de `libvlccore` presenta cuatro techos funcionales:
1. **EQ fijo de 10 bandas**: no permite elegir frecuencia exacta ni factor de ancho de banda `Q`, impidiendo cargar perfiles *AutoEq* reales para auriculares concretos.
2. **Espacializador antiguo**: el módulo `spatializer` de VLC se basa en una reverberación *Freeverb* que enturbia las voces, en vez de un *crossfeed* binaural limpio para auriculares.
3. **Sin limitador *True-Peak* ni medición `LUFS`**: subir bandas en el EQ o activar `X-Bass` carece de protección contra picos inter-muestra.
4. **Espectro dividido por plataforma**: `WASAPI loopback` en Windows ([`src/spectrum.rs`](../src/spectrum.rs)) captura *todo* el audio del PC (notificaciones, navegador) y `Visualizer` en Android degrada la sesión `AudioTrack`.

#### La solución «Amplificada» en Koda: Grafo DSP Nativo en Rust sobre PCM `f32`

En lugar de partir el motor en dos como Levyra (`ExoPlayer` en Android vs. `libVLC` en Windows), mantenemos a **libVLC como decodificador universal indestructible** (archivos, streams HTTP progresivos, Icecast, HLS, Opus, FLAC) pero interceptamos las muestras PCM decodificadas en coma flotante de 32 bits (`FL32`) mediante `libvlc_audio_set_callbacks` (o un nodo filtro unificado) hacia un nuevo módulo **`src/dsp/` en Rust puro** antes de salir a `WASAPI` / `AAudio` (o dejando bypass directo cuando se active *Bit-Perfect*).

```mermaid
flowchart LR
    subgraph Decodificacion["Doble Plato (src/engine.rs)"]
        D1["Deck Activo (libVLC)"]
        D2["Deck Standby (libVLC)"]
    end

    subgraph RustDSP["Nuevo Motor Koda DeepSound (src/dsp/ - Rust SIMD, 0 allocs)"]
        MIX["1. Mezclador AutoMix\n(Equal-Power + DJ Bass-Swap)"]
        LUFS["2. Sonoridad EBU R128\n(ReplayGain / -14 LUFS)"]
        PEQ["3. PEQ 16 Biquads\n(10-bandas UI + Perfiles AutoEq)"]
        BASS["4. Sub-Bass Psicoacústico\n(Armónicos + Corte DC 20 Hz)"]
        XFEED["5. Binaural Crossfeed\n& Mid/Side Width"]
        LIM["6. Lookahead True-Peak\nLimiter (-1.0 dBTP)"]
    end

    FFT["RingBuffer Lock-Free\n→ Analizador FFT 60/120 fps\n(Windows + Android unificados)"]
    DAC["Salida Nativa\nWASAPI (Win) / AAudio (Android)\no Modo Bit-Perfect Bypass"]

    D1 --> MIX
    D2 --> MIX
    MIX --> FFT
    MIX --> LUFS --> PEQ --> BASS --> XFEED --> LIM --> DAC
```

**Ventajas directas frente a Levyra y frente al Koda actual:**
- **100 % idéntico al bit en Windows y Android**: un solo código Rust sin duplicar filtros en Kotlin/Java.
- **Visualizadores y espectro puros**: el analizador FFT lee del *ring-buffer* interno de Koda (solo oye la música de Koda, cero sonidos de otras apps de Windows, funciona igual en Android y con auriculares Bluetooth).
- **Cero *clipping* garantizado**: el limitador *lookahead* de `1.5 ms` al final de la cadena protege cualquier combinación extrema de EQ + graves.

---

### 1.3 Especificación técnica de cada etapa de *Koda DeepSound*

| Etapa | Qué hace exactamente | Ventaja frente al filtro actual de VLC |
| :--- | :--- | :--- |
| **1. Normalización `LUFS` / `ReplayGain`** | Lee etiquetas `REPLAYGAIN_TRACK_GAIN` / `R128_TRACK_GAIN` (vía `lofty`) y metadatos `loudnessDb` de YouTube; si faltan, mide sonoridad integrada EBU R128 al vuelo hacia un objetivo de `-14 LUFS` (solo atenuación por defecto, o ganancia suave con limitador). | El AGC actual usa el compresor dinámico (altera la micro-dinámica de la canción). `LUFS` mantiene **intacta** la dinámica original del artista y solo nivela el volumen entre temas. |
| **2. PEQ de 64 bits internos + *AutoEq*** | Cascada de hasta 16 filtros biquad (`Peaking`, `LowShelf`, `HighShelf`, `Notch`) calculados con coeficientes `f64` (evita ruido de cuantización en subgraves `< 60 Hz`). Incluye buscador offline/descargable de perfiles **AutoEq** (Sony, Sennheiser, AirPods, KZ, Moondrop, Beyerdynamic…). | Corrige resonancias reales del auricular del usuario en 1 clic sin exigir conocimientos de ingeniería de sonido. |
| **3. Sub-Bass Psicoacústico** | En lugar de solo inflar `+10 dB` en `31–63 Hz` (que ahoga drivers pequeños o auriculares Bluetooth), genera armónicos pares suaves (`2ª` y `3ª` armónica controlada entre `70–160 Hz`) + filtro subsónico Butterworth `20 Hz`. | Graves profundos y audibles incluso en altavoces de portátil o *earbuds* compactos sin distorsionar el cono. |
| **4. Binaural Crossfeed + Mid/Side** | Modelo acústico tipo *Bauer / Meier*: mezcla una fracción filtrada (`< 700 Hz`) del canal izquierdo en el derecho con retardo interaural realista (`~300 µs`) + control limpio de apertura *Side* en agudos. | Sonido natural "fuera de la cabeza" (como monitores de estudio frente a ti), sin el eco metálico artificial de `spatializer` en VLC. |
| **5. True-Peak Lookahead Limiter** | Buffer circular de `1.5 ms` con liberación adaptativa suave (`50–150 ms`) fijado a `-1.0 dBTP` (`-0.3 dBFS`). | Elimina por completo la distorsión digital al combinar presets agresivos. |
| **6. Modo *Bit-Perfect* (cruzado con `melo`)** | Cuando el usuario activa *Salida Bit-Perfect* (y los efectos están apagados), puentea todo el DSP y abre el dispositivo a la frecuencia nativa del archivo (`44.1 / 48 / 96 / 192 kHz`). | Satisface al audiófilo con DAC USB externo en escritorio y Android (`USB Audio`). |

---

### 1.4 AutoMix Rítmico sin inflar el binario

En `Levyra-deepsound`, *AutoMix* ejecuta redes neuronales (*Beat This!*) sobre *ONNX Runtime* (~50–90 MB adicionales de binario y alto uso de RAM). Para Koda proponemos una arquitectura **escalonada en 2 niveles**:

1. **AutoMix Nativo en Rust (Incluido de serie, `< 150 KB` en el binario)**:
   - Aprovecha que [`src/engine.rs`](../src/engine.rs) **ya tiene dos platos (`Active` y `Standby`)** y que `Cargo.toml` **ya incluye `realfft`**.
   - Al precargar la siguiente canción en `Standby`:
     - **Smart Silence & Tail Trim**: escanea los últimos `18 s` de la pista saliente y los primeros `12 s` de la entrante para detectar caídas por debajo de `-40 dBFS`, iniciando la transición justo donde cae la música (sin 8 segundos de silencio muerto).
     - **Beat-Phase Alignment**: calcula la envolvente de flujo espectral en graves (`45–160 Hz`) de ambas colas para estimar BPM y alinear el arranque del plato `Standby` con el pulso fuerte (*beat*) del plato `Active` (si los BPM están dentro de `±8 %`, opcionalmente ajusta `rate` un imperceptible `1–3 %` durante los segundos de cruce y vuelve suavemente a `1.0×`).
     - **DJ Bass-Swap Crossfade**: durante la rampa de fundido, aplica un *High-Pass* progresivo (`20 Hz → 180 Hz`) a la pista que sale mientras entran los graves completos de la nueva. Así nunca chocan dos líneas de bajo a la vez.
2. **AutoMix IA opcional descargable bajo demanda (futuro)**:
   - Igual que Koda descarga los modelos `ggml` de **Whisper** solo si activas el asistente de voz en `Ajustes`, un modelo ligero de detección de estructura/voz puede descargarse opcionalmente sin penalizar jamás el peso base de `Koda.exe` o del `.apk`.

---

### 1.5 Qué más tomar de `LUC4N3X/Levyra-deepsound` (Amplificado para Koda)

| Función en Levyra | Estado hoy en Koda | Cómo lo amplificamos en Koda |
| :--- | :--- | :--- |
| **Letras `TTML` palabra por palabra (*BetterLyrics*)** | [`src/lyrics.rs`](../src/lyrics.rs) lee `.lrc` por línea (`LRCLIB` + tags + archivos). | Extender el parser a **Enhanced LRC (`<mm:ss.xx>palabra`) y `TTML`** (fuente `BetterLyrics` / Apple-style syllables) manteniendo `LRCLIB` como respaldo universal. Resaltado fluido por sílaba en *Big Picture* y panel lateral. |
| **SponsorBlock + DeArrow** | Reproduce el stream íntegro del video/audio de YouTube. | Consultar el endpoint k-anónimo de **SponsorBlock** (`sha256(video_id)[0..4]`, categoría `music_offtopic`) para **saltar automáticamente intros habladas, skits y silencios** de videoclips. En descargas locales, opción *"Recortar segmentos no musicales con ffmpeg"*. |
| **Radio en vivo + Radio infinita** | Radios de artista/canción de YouTube Music (`Target::Radio`). | 1) **Auto-Queue (Radio infinita)**: interruptor opcional en la cola para que, al terminar tu álbum o lista, Koda encadene pistas afines automáticamente. 2) **Emisoras FM/Online mundiales** vía API abierta `radio-browser.info` (cero claves, miles de radios que `libVLC` reproduce nativamente). |
| **Levyra Jam (escucha grupal en LAN)** | Koda ya tiene **`Koda Connect`** (`src/connect.rs`) con descubrimiento UDP y cifrado `ChaCha20-Poly1305`. | Añadir modo **«Modo Fiesta / Koda Jam»** sobre `connect.rs`: genera un PIN/QR de invitado con permisos restringidos (*solo ver qué suena y proponer canciones a la cola*, sin tocar tu biblioteca ni ajustes). |
| **Arranque instantáneo de streams (`< 50 ms`)** | `yt-dlp.exe` se invoca por proceso al abrir stream en Windows; en Android `NewPipeExtractor` vive en JVM. | Pre-resolver y pre-bufferear los primeros `256 KB` del tema `Standby` en [`src/youtube.rs`](../src/youtube.rs) cuando a la canción actual le falten `25 s`, más rotación automática de clientes (`IOS` / `ANDROID_VR` / `WEB_REMIX`) ante bloqueos `403`. |
| **Portadas en movimiento (*Animated Artwork*)** | Portada estática HD + vinilo giratorio + 13 escenas OpenGL. | Soporte opcional en *Big Picture* para bucles de portada animada (apagado automáticamente en *Modo rendimiento* o con batería baja en Android). |

---

## Parte 2 — Análisis de `aarush-io/melo`, Conexión de Cuentas y Sincronización de Playlists

### 2.1 Cómo funciona `aarush-io/melo` por dentro (la clave arquitectónica)

El mayor acierto de `aarush-io/melo` (evolución de *Spotifeur* + *Resona*) es **separar por completo el «Grafo de Biblioteca/Playlists» del «Motor de Audio»**:

1. **Spotify y YouTube Music actúan como proveedores de catálogo y listas**: al conectar tus cuentas, `melo` importa tus canciones guardadas, playlists, álbumes, artistas seguidos y mixes recomendados a una base de datos local unificada.
2. **El reproductor resuelve el audio al vuelo (*Audio Resolution Layer*)**: cuando pulsas *Play* sobre una canción proveniente de una playlist de Spotify, el motor no necesita el SDK propietario de reproducción de Spotify; busca la pista exacta (por `ISRC` o `Artista + Título + Duración`) en los motores de audio disponibles (archivos locales sin pérdida, caché local o motor de streaming de YouTube Music).

> **Advertencia crítica de seguridad de cuentas aprendida del ecosistema (`Spotifeur` / clientes mod)**:  
> Usar binarios modificados del cliente interno de reproducción de Spotify o abusar de cookies `sp_dc` en endpoints internos de streaming ha provocado **suspensiones de cuentas por parte de Spotify (2024–2026)**. En cambio, leer playlists mediante **OAuth 2.0 PKCE oficial (`Spotify Web API`)** o importar listas públicas tiene **riesgo cero de suspensión** y entrega metadatos perfectos (incluido el código `ISRC` oficial de grabación).

---

### 2.2 Arquitectura de Conexión de Cuentas y Sincronización para Koda

Diseñamos un sistema **100 % opcional** (Koda sigue funcionando sin ninguna cuenta, fiel a su principio *local-first*), organizado en adaptadores limpios bajo un futuro módulo `src/sync/`:

```mermaid
flowchart TD
    subgraph Cuentas["Conectores Opcionales (src/sync/)"]
        YTM["YouTube Music\n• Nivel 1: URL pública/no listada (sin login)\n• Nivel 2: Sesión InnerTube (SAPISIDHASH)"]
        SPO["Spotify\n• Nivel 1: URL pública / CSV Exportify (sin login)\n• Nivel 2: OAuth 2.0 PKCE Oficial (Web API)"]
        SCROB["Scrobblers Abiertos\n• ListenBrainz (Token)\n• Last.fm / Libre.fm"]
        M3U["Archivos Abiertos\n• Importar / Exportar M3U8"]
    end

    VAULT["Bóveda Nativa de Credenciales\n• Windows: DPAPI / Credential Manager\n• Android: Android Keystore AES-256-GCM"]
    DB["Biblioteca & Listas Unificadas Koda\n(playlists.json + sync_state.json)"]
    RES["Koda Smart Resolver\n(1º FLAC/Local por ISRC o Fingerprint\n→ 2º Caché Local → 3º Art Track Oficial ±3 s)"]

    YTM --> VAULT
    SPO --> VAULT
    SCROB --> VAULT
    YTM <--> DB
    SPO <--> DB
    M3U <--> DB
    DB --> RES
    RES -->|"Mismo historial limpio"| SCROB
```

#### A. Cómo sincronizar YouTube Music en Koda
1. **Modo Suscripción sin Cuenta (Fricción cero, riesgo cero)**:
   - Pegas el enlace de cualquier playlist pública o *No listada* de YouTube Music (`music.youtube.com/playlist?list=...`).
   - Koda la guarda como **Lista vinculada** y refresca automáticamente los temas añadidos desde tu cuenta oficial sin pedir jamás credenciales.
2. **Modo Cuenta Conectada (Sincronización bidireccional)**:
   - **Protocolo**: Autenticación InnerTube estándar mediante cookies de sesión (`SAPISID` / `__Secure-3PAPISID`) firmando cada petición con `Authorization: SAPISIDHASH <ts>_<sha1(ts + " " + SAPISID + " https://music.youtube.com")>`.
   - **Qué sincroniza**: *Tus «Me gusta»* (`LM`), playlists privadas creadas o guardadas, álbumes guardados, artistas suscritos y estantes personalizados de `Inicio`. Permite crear listas, añadir/quitar pistas y marcar ♥ reflejándolo en tu cuenta.
   - **Cómo iniciar sesión sin meter 150 MB de navegador en Windows**:
     - **En Android**: hoja limpia con el `WebView` nativo del sistema Android hacia `accounts.google.com`; en cuanto detecta la cookie `SAPISID` en `music.youtube.com`, guarda el token cifrado en `Android Keystore` y cierra el `WebView`.
     - **En Windows (Innovación exclusiva gracias a *Koda Connect*)**: botón **«Transferir sesión desde Koda Android»** — si tu móvil y PC ya están vinculados en LAN, el teléfono envía el token de sesión cifrado con **`ChaCha20-Poly1305`** a Windows en un clic, sin abrir WebViews ni escribir contraseñas en el PC (dejando además la opción manual de importar cabecera/cookies desde el navegador para quien solo use Windows).

#### B. Cómo sincronizar Spotify en Koda
1. **Modo Enlace / Archivo sin Cuenta (Instantáneo)**:
   - Pegar cualquier URL pública `open.spotify.com/playlist/...` o `album/...` (extracción de metadatos públicos/embed) o arrastrar un `.csv` de *Exportify* / `.m3u8`.
2. **Modo Cuenta Conectada (OAuth 2.0 Oficial con PKCE)**:
   - Abre el navegador predeterminado del usuario (`accounts.spotify.com/authorize` con `code_challenge` SHA-256 PKCE y callback loopback `http://127.0.0.1:<puerto>/callback` en Windows o `koda://auth/spotify` *Deep Link* en Android).
   - El usuario puede usar su propio `Client ID` gratuito de Spotify Developer (configurable en 30 segundos con guía paso a paso integrada, evitando cuotas compartidas bloqueadas para todos los usuarios — patrón estándar en herramientas FOSS como `spotdl` / `rclone`).
   - **Sincronización diferencial (`snapshot_id`)**: Spotify devuelve un `snapshot_id` por playlist; Koda solo descarga las listas que realmente cambiaron desde la última sincronización (tarda `< 300 ms`).

#### C. El «Koda Smart Resolver» (Cómo suena una canción de Spotify en Koda)
Cuando una playlist sincronizada de Spotify contiene pistas externas, Koda las resuelve en cascada (y guarda el resultado en caché `resolved_tracks.json` para que solo ocurra una vez):

1. **Coincidencia en tu Biblioteca Local (Prioridad Máxima)**:
   - Busca primero por código **`ISRC`** exacto en las etiquetas de tus archivos locales (`lofty` lee `TSRC` en ID3v2 / `----:com.apple.iTunes:ISRC` en MP4 / `ISRC` en Vorbis/FLAC).
   - Si el archivo local no tiene `ISRC`, usa la función **`fingerprint(artist, title)` que Koda ya tiene implementada en [`src/lib.rs`](../src/lib.rs)** validando `|duración_local - duración_spotify| <= 4 s`.
   - *Resultado*: ¡Si tienes ese álbum en `FLAC` en tu disco o teléfono, tu playlist de Spotify reproduce automáticamente tu `FLAC` local sin pérdida!
2. **Coincidencia Online de Alta Precisión (*Art Track Scoring*)**:
   - Si no está en local, consulta el catálogo online (`RustyPipe` / `NewPipeExtractor`) con una función de puntuación determinista:
     - `+50 pts` si es una pista de álbum oficial (*Audio / Art Track* con carátula cuadrada `1:1`, evitando videoclips con diálogos).
     - `+30 pts` si `|duración_candidato - duración_spotify| <= 2.0 s` (penalización fuerte si difiere `> 6 s`, descartando versiones *Extended*, *Live* o *Remix* equivocadas).
     - `+20 pts` por similitud exacta de artista principal y título limpio (`name_score`).
   - Menú contextual siempre incluye **«Elegir otra versión / Vincular archivo local»** por si el usuario prefiere manualmente una grabación específica (ej. *Live* o *Remaster*).

#### D. Resolución de conflictos y sincronización con *Koda Connect*
- Cada playlist en Koda pasa a tener un metadato opcional `origin`: `Local`, `YouTubeMusic { remote_id, writable }`, o `Spotify { remote_id, snapshot_id, writable }`.
- **Regla anti-pérdida de datos**: borrar una lista vinculada en Koda pregunta (en línea, con botón *Deshacer* tipo toast de 5 s) si deseas **«Solo quitar de Koda»** (por defecto, seguro) o **«Eliminar también de mi cuenta remota»**.

---

### 2.3 Otras funciones clave de `aarush-io/melo` para incorporar y amplificar en Koda

| Función en `melo` | Por qué encaja en Koda | Diseño «Amplificado» para Koda |
| :--- | :--- | :--- |
| **Speed Dial (Cuadrícula fijada en Inicio)** | Reduce a **1 toque** el acceso al 80 % de la música que escuchas a diario. | Estante compacto opcional arriba de `Inicio` (2×3 o 3×3 píldoras horizontales con portada + título).clic derecho / pulsación larga → *«Fijar en Inicio»*. Si no fijas nada, **no ocupa ni un píxel**. |
| **Omnisearch con filtro de fuente** | Evita saltar entre `Canciones` y `YouTube` para buscar lo mismo. | `Ctrl+F` busca instantáneamente en local; píldoras discretas bajo el buscador (`Todo` · `Local` · `Online` · `Listas`) permiten ampliar o acotar en 1 clic o con `Tab`. |
| **Tarjetas de Letras Compartibles** | Función viral y querida que cuesta muy poco código en Rust (`image` crate ya incluido). | En el panel de Letras, botón sutil *Compartir fragmento*: eliges hasta 4 líneas y Rust renderiza una tarjeta PNG de alta resolución con la portada, el color `art::vibrant_color` y tipografía limpia para copiar al portapapeles o compartir en Android (`Intent.ACTION_SEND`). |
| **Selector de Dispositivo / Salida DAC** | En [`src/vlc.rs:342`](../src/vlc.rs#L342) **ya existe `output_devices()`** y en [`src/engine.rs:67`](../src/engine.rs#L67) **ya existe `Command::Device`** sin conectar a la UI. | Conectarlo en `Ajustes > Reproducción > Dispositivo de salida` en Windows + interruptor *Modo directo (Bit-Perfect)* para DACs USB. |
| **Scrobbling (`ListenBrainz` + `Last.fm`)** | [`src/stats.rs`](../src/stats.rs) ya mide exactamente la regla oficial de scrobbling (`>= 30 s` o `>= 50 %` de tiempo real escuchado). | Cola asíncrona persistente (`pending_scrobbles.jsonl`): si escuchas música sin internet en un avión, envía los *scrobbles* acumulados apenas recuperes conexión. |
| **Android Auto + Widgets** | [`KodaPlaybackService.kt`](../android/app/src/main/java/com/koda/player/KodaPlaybackService.kt) ya gestiona `MediaSessionCompat`. | Exponer `MediaBrowserServiceCompat` (árbol: *Inicio / Favoritos / Listas / Descargas*) para coches con **Android Auto**, más un widget Android minimalista `4×1` con tinte de portada. |
| **Importar / Exportar `M3U8`** | Estándar universal pendiente en [`docs/ROADMAP-vlc-fork.md`](ROADMAP-vlc-fork.md#L42). | Importación con resolución relativa/absoluta de rutas + exportación de cualquier lista (comentando `#EXTYT:` / `#EXTSPOT:` en líneas extendidas para no perder pistas online al reimportar en Koda). |

---

## Parte 3 — Arquitectura de Diseño: Máxima Flexibilidad con Minimalismo Radical

Añadir un motor DSP de estudio y sincronización multi-cuenta arruinaría Koda si convirtiera la interfaz en un panel de avión lleno de interruptores, logos de colores y ventanas modales. Aplicando las directrices de **Emil Kowalski**, **Taste Design**, **Impeccable (`Operate`)** y el propio **[`docs/DESIGN-SYSTEM.md`](DESIGN-SYSTEM.md)** de Koda, establecemos las reglas inquebrantables de diseño:

### 3.1 El Modelo de «Revelación Progresiva en 3 Capas»

> *"Good defaults matter more than options. Ship beautiful out of the box. Most users never customize."* — **Emil Kowalski (Sonner Principles)**  
> *"The tool should disappear into the task. Consistency over surprise."* — **Impeccable (`Operate` Mode)**

```mermaid
flowchart TB
    L0["CAPA 0 — Excelencia Invisible (0 clics)\n• Sonoridad nivelada (-14 LUFS) + Limitador True-Peak activo\n• Smart Resolver prefiere tus FLAC locales automáticamente\n• Pre-buffering del siguiente tema (< 50 ms) + Salto SponsorBlock opcional"]
    L1["CAPA 1 — Superficie Minimalista (1 clic, lenguaje humano)\n• Efectos: 4 controles claros (Perfil Auriculares AutoEq, Graves, Espacio Binaural, AutoMix)\n• Inicio: Speed Dial limpio (solo aparece si fijas algo)\n• Cuentas: Conectar / Sincronizar en Ajustes > Cuentas"]
    L2["CAPA 2 — Modo Estudio / Experto (Despliegue inline, sin modales)\n• Conmutador 'Estudio' en Efectos abre curva PEQ interactiva de 16 nodos (Hz, dB, Q)\n• Parámetros finos de Crossfeed (µs/Hz), umbral AutoMix y Client ID propio"]

    L0 --> L1 --> L2
```

1. **Nada obligatorio al arrancar**: Cero pantallas de *onboarding* forzadas ni *popups* pidiendo conectar Spotify o YouTube. Koda abre directo a tu música en `< 200 ms`.
2. **Prohibido el "Modal como primera idea" (*Impeccable Operate Rule*)**:
   - Editar un nodo del PEQ, vincular una cuenta, resolver un conflicto de playlist o elegir otra versión de una canción ocurre **en línea (*inline expansion*) o en el panel lateral / hoja inferior (`Sheet`) existente**, jamás apilando diálogos modales encima de diálogos.
   - Acciones destructivas (quitar canción de lista sincronizada, desvincular lista) se ejecutan al instante con un **toast discreto con botón «Deshacer» (5 s)** o usan el patrón **mantener pulsado 1.5 s (*Hold-to-confirm* con `clip-path` lineal y retorno rápido `200 ms ease-out`)** de Emil Kowalski para revocar sesiones/borrar caché.

---

### 3.2 Reglas Visuales *Anti-Slop* (Taste Design + Koda Tokens)

1. **Bloqueo estricto de un solo acento (`COLOR CONSISTENCY LOCK`)**:
   - **Prohibido** pintar botones verdes `#1DB954` de Spotify junto a botones rojos `#FF0000` de YouTube y azules de Last.fm en las listas o en la barra lateral. Eso destruye el principio #1 y #2 de [`DESIGN-SYSTEM.md`](DESIGN-SYSTEM.md) (*"Covers carry the colour. One accent."*).
   - **Solución limpia**: el origen de una pista o lista (`Local`, `YouTube`, `Spotify`, `Radio`) se distingue únicamente por un **micro-icono monocromo de `12 px` en `Theme.faint` (`#63636b`)** con grosor de trazo uniforme, o una etiqueta `FLAC` / `OPUS` con borde `Theme.line` (`#2a2a31`). Solo el elemento actualmente sonando o seleccionado usa `Theme.accent`.
2. **Cero celdas o contenedores vacíos (`BENTO & EMPTY STATE DISCIPLINE`)**:
   - Si el usuario no ha fijado nada en *Speed Dial*, el estante no existe.
   - Si no ha conectado Spotify ni YouTube Music, la barra lateral sigue igual de limpia que hoy; no aparecen secciones vacías de *"Conecta tu Spotify aquí"*. Todo vive ordenadamente en **`Ajustes → Cuentas y listas`**.
3. **Una sola jerarquía tipográfica (`Operate Typography`)**:
   - Mantener la fuente nativa del sistema para toda la interfaz y reservar **`Font.mono`** estrictamente para datos numéricos tabulares: tiempos (`2:38`), frecuencias (`125 Hz`), ganancia (`-1.4 dB`, `-14.0 LUFS`), factor `Q` (`1.41`), `BPM` y tasas de muestreo (`96 kHz · 24-bit`). Así los números nunca bailan horizontalmente mientras arrastras un control.
4. **Ciclo completo de 5 estados en cada componente nuevo**:
   - *Skeleton* con la geometría exacta de las filas (nunca un spinner girando en mitad de una pantalla vacía) al cargar una playlist remota por primera vez.
   - *Cached / Offline*: las playlists sincronizadas guardan todos sus metadatos en disco (`playlists.json`), por lo que **abren en `0 ms` incluso sin internet**, atenuando al `45 %` de opacidad únicamente las pistas online que no estén en caché local.
   - *Inline Error*: si una cookie `SAPISID` de YouTube caduca tras meses, aparece una banda discreta de `36 px` arriba de esa lista (*"Sesión expirada · Reconectar"*) sin interrumpir la reproducción en curso.

---

### 3.3 Tabla de Decisiones de Interacción y Animación (Protocolo Emil Kowalski)

Aplicando el marco obligatorio *Before / After / Why* de `emil-design-eng` a las nuevas superficies de Koda:

| Antes (Enfoque ingenuo / habitual) | Después (Diseño Koda + Emil Kowalski) | Por qué |
| :--- | :--- | :--- |
| Animar `250 ms` la apertura de *Omnisearch* (`Ctrl+F`) o el cambio entre filtros `Todo / Local / Online` | **`0 ms` (instantáneo)** en acciones iniciadas por teclado y filtros de búsqueda frecuentes | Las acciones usadas decenas o cientos de veces al día nunca deben animarse; la animación añade latencia percibida (principio *Raycast*). |
| Mostrar 16 deslizadores + campos `Hz` y `Q` nada más abrir `Efectos` | Vista predeterminada con **4 controles semánticos** + buscador *AutoEq*; interruptor **`Estudio`** expande el lienzo PEQ sobre `Motion.morph` (`300 ms`) | Excelentes valores por defecto primero; la complejidad experta se revela solo a quien la pide (*Progressive Disclosure*). |
| Menús emergentes (*Elegir versión*, *Fijar en Speed Dial*) escalando desde el centro con `scale(0)` | Entrada desde **`scale(0.95)` + `opacity: 0`** en `150 ms Motion.ease-out` anclada al punto de origen del botón | Nada en el mundo físico aparece desde tamaño cero, y los *popovers* deben nacer desde el control que los invocó. |
| Diálogo modal "¿Estás seguro de eliminar esta playlist sincronizada?" | Eliminación optimista inmediata + **Toast inferior con botón «Deshacer» (5 s)**; acciones irreversibles con *Hold-to-confirm* (`1.5 s` lineal, suelta en `180 ms ease-out`) | Elimina fricción modal innecesaria y usa temporalidad asimétrica (lento al decidir, instantáneo al responder). |
| Cerrar hojas táctiles en Android (`Efectos`, `Cuentas`, `Letras`) solo al arrastrar más del 50 % de la altura | Cierre por **velocidad de gesto (`velocity > 0.11 px/ms`)** + amortiguación (*damping*) al arrastrar hacia arriba del tope | Un gesto rápido del pulgar debe bastar para cerrar, y los límites elásticos se sienten físicos en vez de rígidos. |
| Barras de progreso de sincronización o cambio brusco entre carátula normal y tarjeta de letras compartible | Transición de estado con micro-desenfoque puente y retroalimentación táctil `scale(0.97)` (`100 ms`) al pulsar | El micro-escala confirma la pulsación al instante y suaviza el relevo visual entre dos estados distintos. |

---

### 3.4 Organización Limpia de Ajustes (Cero Inflación de Pestañas)

En lugar de multiplicar pestañas en `Ajustes`, consolidamos todas las funciones nuevas dentro de la estructura actual con una sola sección nueva (**`Cuentas`**):

- **Reproducción**: Dispositivo de salida *(conectar `vlc::output_devices`)* · Salida *Bit-Perfect* · Sonoridad uniforme (`-14 LUFS`) · Crossfade / **AutoMix rítmico** · Saltar segmentos no musicales (*SponsorBlock*).
- **Efectos (Panel lateral / Hoja)**:
  - *Modo Simple*: Perfil *AutoEq* (buscador de modelo de auriculares) · Graves profundos (*Sub-Bass*) · Espacio binaural (*Crossfeed*) · Ecualizador 10 bandas.
  - *Modo Estudio* (toggle): Lienzo PEQ paramétrico interactivo + Importar/Exportar curva AutoEq + Limitador *True-Peak* con medidor de reducción de ganancia (`GR dB`).
- **Cuentas *(Nueva pestaña opcional)***:
  - *YouTube Music* (Conectar sesión / Transferir desde Koda Android / Suscribir URL).
  - *Spotify* (Conectar con OAuth PKCE / Importar URL o CSV).
  - *Scrobbling* (`ListenBrainz` token / `Last.fm`).
  - *Listas locales*: Importar / Exportar `M3U8`.
- **Control remoto (*Koda Connect*)**: Vincular dispositivos + interruptor **«Modo Fiesta (Koda Jam)»** con QR de invitados.

---

## Parte 4 — Arquitectura de Eficiencia Extrema: Ahorro de Recursos, Memoria y Batería («Cero Grasa, Máxima Velocidad»)

La identidad de Koda es ser **ultraligero, instantáneo y cómodo** tanto en un PC modesto como en un móvil Android con la pantalla apagada en el bolsillo. Ninguna mejora de `Levyra-deepsound` ni de `aarush-io/melo` puede romper esa promesa. Por ello, cada subsistema del plan está gobernado por **presupuestos duros de ingeniería**:

### 4.1 Presupuestos Cuantitativos Inquebrantables (SLAs de Rendimiento)

| Métrica | Objetivo estricto en Koda | Comparativa típica (Electron / Apps pesadas) |
| :--- | :--- | :--- |
| **Arranque en frío a biblioteca interactiva** | **`< 180 ms`** en Windows · **`< 350 ms`** en Android | `1,800 – 4,500 ms` |
| **RAM activa reproduciendo música** | **`< 45 – 60 MB`** en Windows · **`< 70 – 90 MB`** PSS en Android | `300 – 750 MB` |
| **RAM en segundo plano (minimizado a bandeja / pantalla apagada en Android)** | **`< 25 – 35 MB`** (liberación automática de cachés de texturas UI y OpenGL) | `180 – 400 MB` retenidos |
| **CPU del motor `Koda DeepSound` (48 kHz estéreo)** | **`0.00 %`** con efectos apagados (*hard bypass*) · **`< 0.4 %`** de 1 núcleo con las 6 etapas activas | `3 – 8 %` (cadenas pesadas / WebAudio / JVM) |
| **CPU / GPU de interfaz con pantalla apagada o minimizada** | **`0.00 %`** (suspensión total de FFT, shaders, marquesinas y timers de UI) | *Polling* constante de `1 – 3 %` |
| **Incremento total del binario tras Fases 4–7** | **`< 850 KB`** en total (`0 MB` de WebView2/CEF, `0 MB` de ONNX Runtime base) | `+60 a +180 MB` |

---

### 4.2 Seis Reglas Técnicas para Añadir Funciones con Coste Casi Cero en RAM y CPU

1. **Hilo de Audio *Zero-Allocation* y *Lock-Free* (`src/dsp/`)**:
   - Todos los buffers del grafo DSP (`16 biquads`, filtro `LUFS`, línea de retardo binaural de `300 µs`, *lookahead* de `1.5 ms` del limitador y *ring-buffer* FFT de `4 KB`) ocupan en total **`< 48 KB` preasignados una sola vez**.
   - **Prohibido** hacer `Vec::push`, `Box::new`, `String`, llamadas al sistema o `Mutex::lock` dentro del callback de audio. Cuando mueves un control de EQ en la interfaz, la UI escribe los nuevos coeficientes en una ranura atómica (*lock-free*) y el DSP interpola suavemente durante `5 ms` (cero chasquidos, cero bloqueos, velocidad instantánea).
   - **Bypass físico por etapa**: cualquier efecto desactivado ni siquiera recorre el buffer (`0` operaciones en coma flotante).

2. **Catálogo *AutoEq* Compactado en Binario (`18 KB` en vez de `15 MB` de JSON)**:
   - En lugar de cargar miles de archivos JSON en memoria al abrir la app, los **~300 modelos de auriculares más populares** se compilan en una tabla binaria estática (`include_bytes!`, *zero-copy* directo desde `.rodata`, **`~64 bytes` por perfil**: nombre + 10 nodos `[freq_u16, gain_i8, q_u8]`, total **`~18 KB` y `0 Bytes` de heap**).
   - Si el usuario busca un modelo exótico entre los +5,000 de AutoEq, se descarga bajo demanda solo ese perfil (`< 1 KB`) y se guarda en caché de disco.

3. **Playlists Grandes y *Smart Resolver* Perezoso (*Just-In-Time*, Cero Tormentas de Red)**:
   - Sincronizar una cuenta con **10,000 canciones en Spotify o YouTube Music** no debe consumir memoria ni batería:
     - **Sincronización diferencial**: usando `snapshot_id` (Spotify) y marcas de tiempo, las listas que no cambiaron desde la última vez hacen **0 peticiones adicionales y 0 re-asignaciones en memoria**.
     - **Resolución bajo demanda (`N` y `N+1`)**: al importar una lista de 2,000 canciones de Spotify, Koda **no** lanza 2,000 búsquedas en YouTube en segundo plano. Primero cruza instantáneamente en RAM contra tu índice local (`ISRC` / `fingerprint`, tarda `< 4 ms`), y para las pistas online **solo resuelve la que vas a escuchar ahora y precarga la siguiente (`Standby`)** cuando faltan `25 s`, guardando el ID resuelto en caché en disco (`~80 bytes` por canción) para que la próxima vez abra en `0 ms`.
     - **Virtualización de listas**: Slint solo mantiene instanciadas las ~14 filas visibles en pantalla, tenga la playlist 20 o 20,000 canciones.

4. **Poda Agresiva de Memoria Gráfica (`LRU` de Portadas + `onTrimMemory` / Bandeja)**:
   - El mayor gasto oculto de RAM en reproductores musicales son las carátulas decodificadas (`1000×1000 RGBA = 4 MB` por imagen).
   - Koda mantendrá **dos niveles estrictos**:
     - Miniaturas de filas/cuadrículas redimensionadas al tamaño real de visualización (`64×64` o `128×128 px` = `16–64 KB`) bajo un **caché `LRU` con techo duro** (`máx. 24 MB` en escritorio, `máx. 14 MB` en Android).
     - Solo **1 carátula HD completa** en RAM a la vez (la pista actualmente en reproducción para *Now Playing* / *Big Picture*).
   - **Modo Bolsillo / Bandeja**: cuando Koda se minimiza a la bandeja de Windows o Android llama a `onStop()` / `ComponentCallbacks2.onTrimMemory()`, Koda **vacía inmediatamente las texturas de UI de la RAM, detiene el cálculo FFT y duerme el contexto de visualizadores**, dejando vivo únicamente el motor ligero de audio. Al reabrir la ventana, las miniaturas visibles se recargan desde la caché de disco en `< 16 ms`.

5. **Eliminación del `Visualizer` de Android y `WASAPI Loopback` de Windows**:
   - Hoy Windows levanta un cliente extra de captura `WASAPI loopback` y Android levanta un hilo Java/JNI con `android.media.audiofx.Visualizer` incluso cuando solo estás escuchando música.
   - Con el *ring-buffer* interno de `Koda DeepSound`, un único `AtomicBool` (`spectrum_active`) controla si la UI tiene abierto un visualizador en ese instante: **si no estás mirando el espectro o la pantalla está apagada, el cálculo FFT simplemente no se ejecuta (`0 %` CPU)**.

6. **Cero *Polling* en Segundo Plano (Batería Intacta en Móvil y Portátil)**:
   - Ningún conector nuevo (`Spotify`, `YouTube Music`, `Scrobbling`, `SponsorBlock`, `Radio`) tendrá hilos haciendo *polling* cada X segundos:
     - `SponsorBlock`: 1 sola consulta HTTP ligera (`< 1 KB`, cacheada en disco) únicamente al abrir un tema online.
     - `Scrobbling`: escritura `append-only` de 1 línea en `pending_scrobbles.jsonl` al cumplir el 50 % de escucha y envío agrupado aprovechando la conexión ya abierta.
     - `Sincronización de listas`: disparada solo por evento (al abrir la vista de listas con *cooldown* inteligente, al tirar para refrescar o al editar una lista).

---

## Parte 5 — Modelo de Datos en Rust y Hoja de Ruta por Fases

### 5.1 Evolución limpia y retrocompatible de estructuras en Rust

1. **Pistas y Playlists ([`src/playlists.rs`](../src/playlists.rs))** — retrocompatible con `playlists.json` actual mediante `#[serde(default)]`:
   ```rust
   #[derive(Clone, Debug, Default, Serialize, Deserialize)]
   pub enum PlaylistOrigin {
       #[default]
       Local,
       YouTubeMusic { playlist_id: String, editable: bool, last_sync: u64 },
       Spotify { playlist_id: String, snapshot_id: String, editable: bool, last_sync: u64 },
       SubscribedUrl { url: String, last_sync: u64 },
   }

   // Nuevo variante en enum Item (convive con Item::Local e Item::YouTube existentes):
   Item::External {
       provider: ExternalProvider, // Spotify, etc.
       external_id: String,
       isrc: Option<String>,
       title: String,
       artist: String,
       album: String,
       duration: f64,
       thumbnail: Option<String>,
   }
   ```

2. **Fuentes del Motor de Audio ([`src/engine.rs`](../src/engine.rs))**:
   ```rust
   pub enum Source {
       File(PathBuf),
       YouTube { id: String, prefer_opus: bool, skip_segments: Vec<(f64, f64)> },
       LiveStream { url: String, title: String }, // Emisoras de Radio en vivo
       ExternalTrack { key: ExternalTrackKey },   // Resuelto en worker thread vía Smart Resolver
   }
   ```

3. **Grafo DSP ([`src/dsp/mod.rs`](../src/lib.rs))** — crate interno sin dependencias pesadas:
   - `src/dsp/biquad.rs` (filtros IIR de precisión `f64` y procesado por bloques `f32`, parser de perfiles paramétricos *AutoEq*).
   - `src/dsp/loudness.rs` (filtro de ponderación K ITU-R BS.1770-4 / EBU R128 en ~120 líneas de Rust).
   - `src/dsp/spatial.rs` (línea de retardo corta binaural *Crossfeed* + matriz *Mid/Side* + armónicos *Sub-Bass*).
   - `src/dsp/limiter.rs` (*Lookahead True-Peak Limiter* de `1.5 ms`).
   - `src/dsp/automix.rs` (*Tail trim* + alineación de fase de graves con `realfft` + *Bass-Swap*).

---

### 5.2 Hoja de Ruta Recomendada (Ordenada por Impacto vs. Complejidad)

| Fase | Nombre | Entregables concretos | Presupuesto binario y RAM |
| :--- | :--- | :--- | :--- |
| **Fase 4** | **Motor Acústico «Koda DeepSound», Arreglo Definitivo de Efectos en Android y Bit-Perfect** | 1. **Corrección total del audio con efectos en Android**: eliminar dependencia de filtros distorsionantes de VLC y de `android.media.audiofx.Visualizer` (`FastMixer` limpio).<br>2. Grafo DSP *zero-allocation* en Rust (`f32`/`f64`): `LUFS / ReplayGain` → `PEQ 16 nodos + tabla binaria AutoEq` → `Sub-Bass psicoacústico` → `Binaural Crossfeed` → `True-Peak Limiter (-1.0 dBTP)`.<br>3. Analizador FFT unificado por *ring-buffer* interno (solo calcula cuando es visible: `0 %` CPU en segundo plano).<br>4. Selector de dispositivo de salida (`vlc::output_devices`) en Windows + Modo *Bit-Perfect Bypass* para DACs USB.<br>5. Interfaz `Efectos` en 2 capas (*Simple* vs *Estudio* inline). | **`< 220 KB`** binario · **`< 48 KB`** RAM estática DSP · **`0 %` CPU** en bypass. |
| **Fase 5** | **Victorias Rápidas de UX, Listas sin Cuenta y Poda de Memoria (`melo` + `Levyra`)** | 1. Poda de RAM en segundo plano (`LRU` estricto de miniaturas + liberación `onTrimMemory` en Android y al minimizar a bandeja en Windows).<br>2. Importar/Exportar `M3U / M3U8` y CSV (*Exportify*) + suscripción sin cuenta a URLs públicas de playlists de YouTube Music y Spotify.<br>3. *Speed Dial* (fijar en `Inicio`) y *Omnisearch* con píldoras de alcance instantáneo (`0 ms`).<br>4. *SponsorBlock* (`music_offtopic`) k-anónimo y *Scrobbling* offline-first (`ListenBrainz` + `Last.fm`). | **`< 100 KB`** binario · **Reduce RAM actual en `-20 a -45 MB`** en segundo plano. |
| **Fase 6** | **AutoMix Rítmico Ligero, Letras `TTML` y Tarjetas Compartibles** | 1. Pre-resolución anticipada del *Standby Deck* (`< 50 ms` cambio de pista online).<br>2. *AutoMix Nativo* sin ONNX: recorte de silencios + alineación de pulso de graves con `realfft` + *DJ Bass-Swap Crossfade*.<br>3. Parser de letras sílaba a sílaba (`Enhanced LRC` / `TTML` *BetterLyrics*) + generador bajo demanda de **Tarjetas PNG compartibles**.<br>4. Directorio de Radio mundial en vivo (`Radio-Browser`) + *Auto-Queue* infinito. | **`< 200 KB`** binario (reutiliza `realfft` e `image`, libera buffer PNG tras exportar). |
| **Fase 7** | **Cuentas Conectadas, Smart Resolver Perezoso, Android Auto & Koda Jam** | 1. Bóveda segura nativa (`DPAPI` en Windows / `Android Keystore`).<br>2. Sincronización bidireccional de **YouTube Music** (`SAPISIDHASH` + transferencia de sesión 1-clic desde Koda Android a Windows por *Koda Connect*).<br>3. Sincronización diferencial (`snapshot_id`) de **Spotify** vía **OAuth 2.0 PKCE oficial** + *Koda Smart Resolver* perezoso (`ISRC` → FLAC local → Art Track oficial solo `N` y `N+1`).<br>4. *Koda Jam* (cola colaborativa en fiestas vía QR LAN) + **Android Auto** (`MediaBrowserServiceCompat`) y Widget Android. | **`< 300 KB`** binario (`0 MB` WebView2 en Windows, `0` tormentas de red). |

---

### 5.3 Decisiones Abiertas para Elegir Antes de Empezar a Implementar

Cuando decidas pasar de esta planificación al código, solo necesitaremos confirmar tres preferencias tuyas:

1. **Orden de arranque (ajustado a tu reporte de Android)**: He subido **«Koda DeepSound + Arreglo de Efectos en Android» a la Fase 4 (primera prioridad)** seguido de **Poda de RAM + Sincronización de Playlists**. ¿Te parece bien arrancar en ese orden cuando pasemos a implementar, o prefieres priorizar primero las playlists/cuentas aplicando en paralelo un *hotfix* rápido a los efectos actuales de Android?
2. **Enfoque de Spotify por defecto**: ¿Priorizamos **OAuth PKCE oficial + URLs públicas + *Smart Resolver* perezoso** (riesgo cero para la cuenta y mínimo consumo de RAM/red, priorizando tus FLAC locales y Art Tracks oficiales)?
3. **AutoEq de auriculares**: ¿Incluimos el paquete binario ultracompacto (`~18 KB`, `0 Bytes` de heap) con los **~300 auriculares más populares** offline + descarga bajo demanda del catálogo completo (+5,000 modelos)?

---

## Parte 6 — Revisión del 9 de diciembre: JetAudio+, Levyra y melo

Revisión hecha con Koda 0.2.1 + Fase 4 en el Redmi 15 4G, comparando con JetAudio+ instalado en el mismo teléfono y con el código de `LUC4N3X/levyra-deepsound` y `aarush-io/melo` (ambos GPL-3.0, como Koda).

### 6.1 Ya implementado

| Cambio | Detalle |
| :--- | :--- |
| **Semitonos con Signalsmith Stretch** | El WSOLA de la Fase 4 (ventanas de ~24 ms) dejaba un leve «parpadeo» audible con IEM + DAC. Ahora el tono lo cambia un *phase vocoder* con compensación de formantes (`third_party/signalsmith`, MIT, solo cabeceras, compilado por `build.rs` con una interfaz C escrita a mano: no hace falta libclang). Encender o apagar hace un fundido de 40 ms; mover los semitonos es continuo. |
| **Ambiente con presets (como JetAudio)** | Reverb nuevo: pre-retardo → difusor de 4 etapas × 8 canales → red de 8 retardos con matriz de Householder y amortiguación de agudos; el RT60 y el pre-retardo siguen al tamaño de la sala. Presets: Habitación, Club, Escenario, Cine, Sala de conciertos, Estadio, Catedral (`dsp::spatial::ROOM_PRESETS`) + «Intensidad». Mismos 5 valores guardados que antes: los perfiles existentes siguen funcionando. |
| **Panel de Efectos en 2 capas** | Se quitó «Estudio» de la cabecera (parecía afectar a todo el panel). Cada efecto muestra solo sus controles cotidianos; el resto queda bajo «Ajuste fino» (`Param.advanced`, `FineToggle`). El EQ paramétrico de 3 bandas vive dentro del «Ajuste fino» del ecualizador. Nombres en lenguaje llano: «Escena para auriculares», «Cruce entre oídos», «Calidez», «Volumen uniforme», «Graves profundos». |
| **Ajustes reorganizados** | «General» (lo cotidiano) primero; nueva pestaña **«Audio»** para audiófilos: dispositivo de salida, «Salida directa al DAC (Bit-Perfect)», Opus. |
| **Batería: reloj de 30 fps** | Las animaciones decorativas (títulos que se desplazan, barritas de «sonando», carátula giratoria, avance suave del progreso) usaban `animation-tick()`, que redibuja a la frecuencia de la pantalla (120 Hz): ~80 % de un núcleo solo por eso, incluso en pausa con un título largo. Ahora usan el global `Ticker`, avanzado a 30 fps solo mientras suena la música. |
| **Ajustes › Apariencia** | La cuadrícula de colores calculaba su altura con un ancho aún no resuelto y el último ajuste quedaba oculto bajo la barra del reproductor. |

### 6.2 Propuestas (pendientes de decidir)

| Idea | De dónde | Por qué encaja en Koda |
| :--- | :--- | :--- |
| **Perfiles de sonido por dispositivo** | Levyra (`SmartAudioProfiles`) | Cada salida (altavoz, cable, Bluetooth, DAC USB, coche) recuerda su propio perfil de efectos y Koda lo cambia solo al conectar. Ideal para IEM + DAC frente al altavoz del teléfono. Encaja con los perfiles que ya existen: solo falta asociarlos a la salida. |
| **Panel «Cadena de audio»** | melo (`AudioPipelineDialog`) | En la pestaña Audio: origen (códec, kHz, bits, kbps) → efectos activos → salida (AAudio/WASAPI, formato, kHz, latencia). Permite comprobar que el DAC recibe lo que debe. |
| **Insignia de calidad** | melo (`QualityBadge`) | «FLAC · 44,1 kHz · 943 kbps» / «Hi-Res» discreta junto al título de lo que suena. |
| **Salida USB directa al DAC en Android** | melo (`bitperfect/usb`) | Saltarse el mezclador de Android y hablar con el DAC por USB: verdadero bit-perfect y volumen del propio DAC. Trabajo grande; medir antes cuánto aporta frente a AAudio exclusivo. |
| **Escucha nocturna y timbre para dormir** | Levyra (`NightListening`, `SleepTimbre`) | Compresión suave + agudos atenuados a la hora de dormir, enlazable con el temporizador. |
| **Vistas del ecualizador** | melo (`EqualizerViewMode`) | Deslizadores / curva / ambos, para quien prefiere ver la curva completa. |
| **Modos de «Escena para auriculares»** | JetAudio (X-Wide 1-3) | Presets (Natural, Amplio, Íntimo) como en Ambiente, con la misma «Intensidad». |
