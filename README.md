<div align="center">

<img src="ui/icons/koda.svg" width="88" height="88" alt="Logo de Koda" />

# Koda

**Reproductor de música nativo para Windows y Android, escrito en Rust.**  
Tu biblioteca local, YouTube Music sin anuncios, motor DSP de doble plato, letras karaoke, visualizadores GPU, asistente de voz offline y control remoto / sincronización LAN cifrada de extremo a extremo.

[![Último Release](https://img.shields.io/github/v/release/Cpelaez5/Koda-music?style=flat-square&label=release&color=2dd4bf)](https://github.com/Cpelaez5/Koda-music/releases/latest)
[![Build Release](https://img.shields.io/github/actions/workflow/status/Cpelaez5/Koda-music/release.yml?style=flat-square&label=build)](https://github.com/Cpelaez5/Koda-music/actions/workflows/release.yml)
[![Plataformas](https://img.shields.io/badge/plataformas-Windows%20x64%20%7C%20Android%20ARM64-19a08f?style=flat-square)](#descargas)
[![Stack](https://img.shields.io/badge/stack-Rust%20%2B%20Slint%20%2B%20libVLC-0f172a?style=flat-square)](#arquitectura)
[![Seguridad LAN](https://img.shields.io/badge/Koda%20Connect-ChaCha20--Poly1305%20E2E-14b8a6?style=flat-square)](docs/SECURITY-CONNECT.md)

<p>
  <a href="https://github.com/Cpelaez5/Koda-music/releases/latest"><strong>Descargar para Windows (x64 Portable)</strong></a>
  &nbsp;·&nbsp;
  <a href="https://github.com/Cpelaez5/Koda-music/releases/latest"><strong>Descargar APK para Android (ARM64)</strong></a>
  &nbsp;·&nbsp;
  <a href="#funciones-principales"><strong>Explorar funciones</strong></a>
</p>

<br />

<img src="docs/screenshots/hero-desktop.png" width="100%" alt="Koda en Windows con Isla Dinámica flotante, mixes personalizados y paleta dinámica" />

</div>

---

## Por qué Koda

Koda combina la inmediatez y ligereza de un reproductor de escritorio nativo (sin Electron, sin WebView y sin telemetría) con el catálogo completo de **YouTube Music** y una **aplicación nativa para Android** que comparte el mismo núcleo en Rust:

- **Arranque instantáneo y consumo mínimo**: interfaz nativa renderizada con **Slint 1.18** a altos fotogramas por segundo y binario portable en Windows con el runtime de C++ enlazado estáticamente (no requiere instalar nada).
- **Cero anuncios, cero cuentas obligatorias**: busca, reproduce en streaming con caché local o descarga canciones y mixes completos con etiquetas y carátula en alta definición.
- **Ecosistema conectado en tu propia red**: controla tu PC desde el móvil y fusiona tus favoritos, listas, artistas seguidos y estadísticas por Wi-Fi con cifrado autenticado **`ChaCha20-Poly1305`**, sin servidores externos ni nubes de terceros.

---

## Funciones principales

### 1. Biblioteca local ultrarrápida y paleta adaptativa
- **Formatos soportados**: `MP3`, `FLAC`, `Opus`, `M4A / AAC`, `OGG` y `WAV`, con lectura multihilo de metadatos y carátulas embebidas (`lofty`) y caché incremental en disco.
- **Organización inteligente**: vistas por **Canciones**, **Álbumes** (con agrupación automática de álbumes con artistas invitados), **Artistas**, **Géneros**, **Carpetas del sistema** y listas personalizadas.
- **Color vivo de portada**: Koda extrae el color dominante de la canción en reproducción y adapta suavemente los acentos de la interfaz, el vinilo giratorio y los indicadores del sistema.
- **Integración nativa con Windows**: asociación opcional de archivos en el Explorador, arrastrar y soltar (*drag & drop*) directo a la cola, bandeja del sistema (*system tray*), controles multimedia globales (`SMTC`) e **Isla Dinámica** flotante con vúmetro espectral en tiempo real.

---

### 2. YouTube Music integrado sin anuncios + Descargas con metadatos

<p align="center">
  <img src="docs/screenshots/youtube-music.png" width="100%" alt="Búsqueda integrada de YouTube Music en Koda con artistas, canciones y descarga directa" />
</p>

- **Catálogo completo integrado**: explora lanzamientos, tendencias, estados de ánimo (*Concentración*, *Ejercicio*, *Energía*, *Fiesta*, *Gaming*…), radios automáticas (`Mix de…`), discografías de artistas y playlists públicas.
- **Streaming con caché progresiva**: las pistas escuchadas se guardan automáticamente en caché local (con límite configurable) para sonar al instante y sin re-descargar en próximas escuchas.
- **Descarga directa en 1 toque (Windows y Android)**:
  - Guarda cualquier canción o usa **«Descargar todo»** en álbumes, mixes y playlists.
  - Incrusta automáticamente **título, artista, álbum y carátula cuadrada `1200×1200`** (`lofty` / `ffmpeg`).
  - En **Windows** permite elegir formato (`Opus`, `M4A` o `MP3`); en **Android** publica directamente en `Music/Koda` mediante `MediaStore` con descargas multifragmento (`HTTP Range`) de máxima velocidad.

---

### 3. Pantalla Completa (Big Picture), Karaoke sílaba a sílaba y Visualizadores GPU

<p align="center">
  <img src="docs/screenshots/big-picture.png" width="100%" alt="Modo Pantalla Completa de Koda con letras sincronizadas estilo Karaoke, espectro y cola siguiente" />
</p>

- **Letras sincronizadas y modo Karaoke**: descarga automática de letras sincronizadas con resaltado palabra/sílaba en tiempo real, autodesplazamiento suave y compensación manual en vivo (`±0,25 s`).
- **13 escenas visuales OpenGL por GPU**: shaders reactivos al pulso de graves y al análisis FFT de 24 bandas en tiempo real, con un **Director visual automático** que encadena escenas según la energía de la canción.
- **Mini-reproductor (`Ctrl+M`)**: ventana compacta siempre visible para controlar tu música mientras trabajas o juegas.

---

### 4. Motor de audio de doble plato y rack DSP en tiempo real

<p align="center">
  <img src="docs/screenshots/audio-effects.png" width="100%" alt="Biblioteca de canciones junto al panel de Efectos con ecualizador de 10 bandas, preamplificador, dinámica, espacio y tono" />
</p>

- **Doble plato sobre libVLC 3**: transición **sin pausas (*gapless*)** cuando el fundido está en `0 s` o **fundido cruzado (*crossfade*)** suave configurable de `1 s` a `12 s`.
- **Procesamiento DSP en vivo** (aplicado directamente sobre el objeto de salida de audio sin reiniciar ni cortar la pista):
  - **EQ**: ecualizador gráfico de **10 bandas (`31 Hz – 16 kHz`)**, preamplificador y todos los *presets* clásicos de VLC.
  - **Dinámica**: compresor de rango dinámico con control de umbral, ataque, liberación, ganancia y *makeup*.
  - **Espacio**: espacializador acústico y ampliador de imagen estéreo (*stereo widener*).
  - **Tono y velocidad**: ajuste independiente de **semitonos** (manteniendo el tempo con `scaletempo_pitch` o estilo vinilo) y **velocidad (`0.5× – 2.0×`)**.

---

### 5. Aplicación nativa para Android (ARM64)

<p align="center">
  <img src="docs/screenshots/android-showcase.png" width="100%" alt="Koda para Android mostrando Inicio, Biblioteca local de canciones con mini-reproductor y Mix de YouTube Music" />
</p>

- **100 % nativa en Rust (`aarch64-linux-android`)**: comparte el mismo motor de biblioteca, listas, estadísticas, efectos, actualizador y Koda Connect que la versión de escritorio.
- **Experiencia táctil cuidada al detalle**: navegación inferior adaptada a una mano, diseño *edge-to-edge* respetando *insets* del sistema, bloqueo direccional de gestos (`GestureLock`) para carruseles horizontales fluidos, toque simple inmediato y menú contextual por pulsación larga.
- **Reproducción en segundo plano real**: servicio `MediaSession` en primer plano con notificación multimedia enriquecida, carátula y controles en pantalla de bloqueo y auriculares Bluetooth.

---

### 6. Koda Connect (Control Remoto + Sincronización LAN E2E), Estadísticas y Voz Offline

<p align="center">
  <img src="docs/screenshots/stats-and-settings.png" width="100%" alt="Estadísticas de escucha detalladas y panel de Ajustes con Koda Connect, Isla Dinámica, Asistente y Actualizaciones" />
</p>

- **Koda Connect — Control remoto y sincronización bidireccional por Wi-Fi**:
  - **Descubrimiento automático** en red local (`UDP multicast 239.255.75.79:41871`) o conexión directa por IP:puerto.
  - **Modo Control Remoto**: maneja desde tu Android la reproducción, pausa, salto de pista, posición, volumen, aleatorio y repetición de Koda en Windows con estado y carátula en vivo.
  - **Sincronización inteligente sin pérdidas**: fusiona de forma idempotente **Mis favoritos**, **listas de reproducción**, **artistas seguidos** e **historial/estadísticas de escucha** entre PC y móvil (con eliminación automática de rutas locales privadas para que cada equipo resuelva sus pistas por huella acústica/metadatos o YouTube ID).
  - **Criptografía de extremo a extremo**: emparejamiento por **PIN aleatorio de 6 dígitos** + intercambio **`X25519` ECDH** + **`PBKDF2-HMAC-SHA256` (`210 000` iteraciones)** + **`HKDF-SHA256`** + transporte cifrado **`ChaCha20-Poly1305` AEAD**, números de secuencia anti-replay, límite de tasa por IP y bloqueo estricto de tráfico fuera de subredes privadas RFC1918/LAN y peticiones de navegadores (`Sec-Fetch-*` / `Origin` anti-CSRF). Más detalles en [`docs/SECURITY-CONNECT.md`](docs/SECURITY-CONNECT.md).
- **Asistente de voz 100 % privado con `Whisper` (`whisper.cpp`)**:
  - Invócalo con un atajo global en Windows; Koda atenúa suavemente el volumen (*audio ducking*), transcribe tu voz **localmente en CPU (AVX2)** sin subir nada a internet y entiende búsquedas fonéticas aproximadas en español e inglés.
- **Estadísticas locales reales**:
  - Mide el tiempo efectivamente escuchado (pausas y saltos no inflan tus métricas), racha de días consecutivos y rankings de canciones y artistas por **Semana**, **Mes**, **Año** o **Siempre**.
- **Auto-actualizador integrado con verificación `SHA-256`**:
  - En **Windows** descarga solo el paquete diferencial (`update.zip`), comprueba su hash `SHA-256` y reemplaza el ejecutable en caliente; en **Android** descarga el APK verificado y abre el instalador nativo del sistema. Documentado en [`docs/UPDATES.md`](docs/UPDATES.md).

---

## Descargas e instalación rápida

Descarga siempre la última versión compilada automáticamente por GitHub Actions desde la página de **[Releases](https://github.com/Cpelaez5/Koda-music/releases/latest)**:

| Plataforma | Archivo en Releases | Uso recomendado |
| :--- | :--- | :--- |
| **Windows 10 / 11 (x64)** | `Koda-<versión>-windows-x64-portable.zip` | **Instalación completa sin instalador.** Descomprime la carpeta donde quieras (p. ej. `C:\Programas\Koda`) y abre `Koda.exe`. Incluye `libVLC`, `yt-dlp`, `node` y `ffmpeg`. |
| **Windows 10 / 11 (x64)** | `Koda-<versión>-windows-x64-update.zip` | Paquete ligero usado automáticamente por el actualizador interno de Koda. |
| **Android 8.0+ (ARM64)** | `Koda-<versión>-android-arm64.apk` | Copia o descarga el APK en tu teléfono Android (`arm64-v8a`), ábrelo e instálalo. |
| **Sumas de verificación** | `SHA256SUMS.txt` / `latest.json` | Hashes criptográficos `SHA-256` de cada artefacto y manifiesto de auto-actualización. |

### Cómo vincular Koda Windows y Android con Koda Connect
1. Conecta tu PC con Windows y tu teléfono Android a la **misma red Wi-Fi / LAN**.
2. En **Koda para Windows**, ve a **Ajustes → Control remoto**, activa **Permitir conexiones en red local** y observa el **PIN de 6 dígitos** mostrado en pantalla.
3. En **Koda para Android**, ve a **Más → Ajustes → Control remoto**, pulsa **Buscar en mi red**, escribe el PIN de 6 dígitos y toca **Vincular** en tu PC. A partir de ahí puedes activar el **Control remoto en vivo** o pulsar **Sincronizar ahora** con un solo toque.

---

## Atajos de teclado en Windows

| Atajo | Acción |
| :--- | :--- |
| `Espacio` | Reproducir / Pausar |
| `Ctrl + F` | Enfocar el buscador (biblioteca o YouTube Music) |
| `Ctrl + M` | Abrir / cerrar el Mini-reproductor flotante |
| `F11` | Entrar / salir de Pantalla Completa (*Big Picture*) |
| `Escape` | Cerrar paneles abiertos o salir de Pantalla Completa |
| `Teclas multimedia` | Reproducir/Pausar, Siguiente, Anterior y Detener globales |
| `Rueda del ratón` | Ajuste fino directo sobre volumen, progreso y deslizadores del EQ/DSP |

---

## Compilar desde el código fuente

### Requisitos previos
- **Rust stable** (`rustup` 1.80+).
- **Windows x64**: Visual Studio Build Tools (C++ workload + CMake para `whisper.cpp`) y VLC 3.x (64 bits) instalado o pasado mediante `-VlcDir`.
- **Android ARM64**: JDK 21, Android SDK (`platforms;android-35`, `build-tools;35.0.0`), Android NDK `27.1.12297006` y `cargo-ndk` (`cargo install cargo-ndk`).

### Comandos habituales (PowerShell)

```powershell
# Ejecutar Koda en modo desarrollo en Windows
.\dev.ps1

# Ejecutar en modo vista previa en vivo de Slint (recarga ui/*.slint al guardar)
.\dev.ps1 -Live

# Ejecutar toda la suite de tests (escritorio + núcleo portable + criptografía Koda Connect)
cargo test
cargo test --no-default-features

# Generar carpeta portable completa dist\Koda + paquetes ZIP de release para Windows
.\package.ps1 -Portable

# Compilar librería nativa Rust ARM64 + empaquetar APK de Android
.\scripts\build-android.ps1
```

---

## Arquitectura

```text
ymusic-vlc-app/
├── src/
│   ├── lib.rs            # Estado central, biblioteca, cola, letras, estadísticas y coordinación UI
│   ├── engine.rs         # Motor de audio de doble plato (gapless, crossfade y comandos asíncronos)
│   ├── vlc.rs            # Carga dinámica de libVLC 3 y control en vivo de variables DSP/EQ
│   ├── online.rs         # Integración con YouTube Music (RustyPipe en escritorio / JNI en Android)
│   ├── youtube.rs        # Caché de streaming progresivo, descargas y etiquetado con carátula 1200px
│   ├── connect.rs        # Koda Connect: descubrimiento UDP, X25519+PBKDF2+ChaCha20-Poly1305 y fusión LAN
│   ├── update.rs         # Auto-actualizador GitHub Releases con validación SHA-256 (Windows y Android)
│   ├── voice.rs          # Asistente de voz offline sobre whisper.cpp + coincidencia fonética
│   ├── visual.rs / scenes.rs / spectrum.rs  # Analizador FFT y 13 visualizadores OpenGL por GPU
│   ├── island.rs         # Isla Dinámica flotante con recorte geométrico en Windows
│   └── android.rs        # Puente JNI (MediaSession, AudioFocus, MediaStore, permisos e insets)
├── ui/
│   ├── design.slint      # Sistema de diseño (tokens de color, tipografía, radios y curvas de animación)
│   ├── app.slint         # Interfaz compartida adaptable (escritorio y táctil móvil)
│   └── desktop.slint     # Ventanas exclusivas de escritorio (Isla Dinámica, MiniPlayer y Bandeja)
├── android/              # Proyecto Gradle Kotlin (MainActivity, KodaPlaybackService, YouTubeExtractor)
└── docs/
    ├── UPDATES.md          # Diseño y flujo de auto-actualización y releases
    ├── ANDROID-PORT.md     # Arquitectura del port nativo a Android ARM64
    └── SECURITY-CONNECT.md # Modelo de amenazas y protocolo criptográfico de Koda Connect
```

---

<div align="center">
  <sub>Hecho con Rust, Slint y libVLC · <a href="https://github.com/Cpelaez5/Koda-music/releases">Releases</a> · <a href="https://github.com/Cpelaez5/Koda-music/issues">Reportar un problema</a></sub>
</div>
