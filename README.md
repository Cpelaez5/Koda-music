<div align="center">

<img src="ui/icons/koda.svg" width="88" height="88" alt="Logo de Koda" />

# Koda

**Reproductor de música nativo y *local-first* para Windows y Android, escrito en Rust.**  
Tu música y la música en línea en un solo lugar, gratis, sin cuenta obligatoria y sin rastreo. Escucha a la vez con quien quieras, esté donde esté.

[![Último Release](https://img.shields.io/github/v/release/Cpelaez5/Koda-music?style=flat-square&label=release&color=2dd4bf)](https://github.com/Cpelaez5/Koda-music/releases/latest)
[![Build Release](https://img.shields.io/github/actions/workflow/status/Cpelaez5/Koda-music/release.yml?style=flat-square&label=build)](https://github.com/Cpelaez5/Koda-music/actions/workflows/release.yml)
[![Licencia: GPL v3](https://img.shields.io/badge/licencia-GPL--3.0-2dd4bf?style=flat-square)](LICENSE)
[![Plataformas](https://img.shields.io/badge/plataformas-Windows%20x64%20%7C%20Android%20ARM64-19a08f?style=flat-square)](#descargas-e-instalación-rápida)
[![Stack](https://img.shields.io/badge/stack-Rust%20%2B%20Slint%20%2B%20libVLC-0f172a?style=flat-square)](#arquitectura)
[![Seguridad LAN](https://img.shields.io/badge/Koda%20Connect-ChaCha20--Poly1305%20E2E-14b8a6?style=flat-square)](docs/SECURITY-CONNECT.md)
[![Apoyar con Binance Pay](https://img.shields.io/badge/apoyar-Binance%20Pay-F0B90B?style=flat-square&logo=binance&logoColor=white)](#apoya-el-proyecto)

<p>
  <a href="https://koda-player.pages.dev"><strong>Web de Koda</strong></a>
  &nbsp;·&nbsp;
  <a href="https://koda-player.pages.dev/#videos"><strong>Vídeos y guías</strong></a>
  &nbsp;·&nbsp;
  <a href="https://github.com/Cpelaez5/Koda-music/releases/latest"><strong>Descargar para Windows (x64 Portable)</strong></a>
  &nbsp;·&nbsp;
  <a href="https://github.com/Cpelaez5/Koda-music/releases/latest"><strong>Descargar APK para Android (ARM64)</strong></a>
  &nbsp;·&nbsp;
  <a href="#funciones-principales"><strong>Funciones</strong></a>
  &nbsp;·&nbsp;
  <a href="#apoya-el-proyecto"><strong>Apoyar</strong></a>
  &nbsp;·&nbsp;
  <a href="#autor-y-créditos"><strong>Créditos</strong></a>
  &nbsp;·&nbsp;
  <a href="#uso-lícito-y-aviso-legal"><strong>Aviso legal</strong></a>
</p>

<br />

<img src="docs/screenshots/inicio.webp" width="100%" alt="Koda en Windows y en un teléfono Android" />

</div>

---

## Por qué Koda

Koda combina la inmediatez y ligereza de un reproductor de escritorio nativo (sin Electron, sin WebView y sin telemetría) con exploración musical online y una **aplicación nativa para Android** que comparte el mismo núcleo en Rust:

- **Arranque instantáneo y consumo mínimo**: interfaz nativa renderizada con **Slint 1.18** a altos fotogramas por segundo y binario portable en Windows con el runtime de C++ enlazado estáticamente (sin instalador).
- **Privacidad *local-first* sin cuentas obligatorias**: cero telemetría, cero rastreadores ocultos; tu biblioteca, favoritos, listas e historial se guardan únicamente en tus dispositivos, salvo que actives «Tu Koda».
- **Fácil desde el primer minuto**: una guía de cuatro pasos deja Koda a tu gusto la primera vez, y los ajustes están en siete secciones con un buscador que entiende tus palabras («batería», «no molestar», «audífonos»).
- **Tu Koda, para no perder nada**: si quieres, Koda guarda una copia de tus listas, estadísticas, artistas, ajustes y amigos para recuperarla en otro equipo. Se cifra antes de salir con una clave de 12 palabras que solo tienes tú: ni el servidor ni nadie más puede abrirla.
- **Escuchar juntos por internet**: una sala que se abre con un enlace o un código QR, sin registrarse, con reacciones y mensajes que flotan mientras suena la música. Todos oyen lo mismo a la vez y lo que viaja va cifrado de extremo a extremo.
- **Amigos, sin cuentas**: agrégalos con un enlace o un código QR, recomiéndales canciones, discos y listas, respóndeles con una reacción o unas palabras, e invítalos a tu sala. Lo que se mandan va cifrado de extremo a extremo y el servidor lo borra al entregarlo, o a los 30 días.
- **Compartir música con cualquiera**: canciones, álbumes, artistas y listas salen como enlace, código QR o imagen para tus estados. El enlace lleva todo dentro, así que el servidor de Koda no sabe qué compartes, y quien no tenga Koda puede abrirlo en YouTube Music.
- **Listas de la comunidad**: publica una lista y, con su enlace o su código QR, cualquiera puede seguirla, votar y añadir canciones. Las más votadas suben. Tú decides si revisas lo que añaden, quién te ayuda a moderar y quién se queda fuera. Son públicas: el servidor guarda su nombre, sus canciones y el nombre de quien añade.
- **Listas compartidas**: convierte una lista en una lista de todos con un enlace, un código QR o invitando a un amigo. Cada uno añade, quita y ordena canciones, y los cambios llegan a los demás aunque en ese momento no tuvieran conexión. Puedes sacar a alguien, cambiar la invitación o dejar de compartirla cuando quieras. Va cifrada: el servidor guarda la lista sin poder leerla.
- **Votos en la sala**: una flecha adelanta la canción que la gente quiere oír y la mitad de los presentes puede saltar la que suena. Quien dirige elige si decide solo, por votos o entre todos.
- **Avisos**: una campana en Inicio con las versiones nuevas y los discos nuevos de los artistas que sigues, y notificaciones del sistema que se ajustan o se apagan por tipo, sonido y horario.
- **Ecosistema conectado en tu propia red**: controla tu PC desde el móvil y fusiona tus listas, favoritos, artistas seguidos y estadísticas por Wi-Fi con cifrado autenticado **`ChaCha20-Poly1305`**, sin servidores intermedios ni nubes de terceros.

---

## Funciones principales

### 1. Biblioteca local ultrarrápida y paleta adaptativa

<p align="center">
  <img src="docs/screenshots/biblioteca.webp" width="100%" alt="Álbumes de la biblioteca de Koda" />
</p>

- **Formatos soportados**: `MP3`, `FLAC`, `Opus`, `M4A / AAC`, `OGG` y `WAV`, con lectura multihilo de metadatos y carátulas embebidas (`lofty`) y caché incremental en disco.
- **Organización inteligente**: vistas por **Canciones**, **Álbumes** (con agrupación automática de álbumes con artistas invitados), **Artistas**, **Géneros**, **Carpetas del sistema** y listas personalizadas.
- **Color vivo de portada**: Koda extrae el color dominante de la pista activa y adapta suavemente los acentos de la interfaz, el vinilo giratorio y los indicadores del sistema.
- **Integración nativa con Windows**: asociación opcional de archivos en el Explorador, arrastrar y soltar (*drag & drop*) directo a la cola, bandeja del sistema (*system tray*), controles multimedia globales (`SMTC`) e **Isla Dinámica** flotante con vúmetro espectral en tiempo real.

---

### 2. Descubrimiento musical, radio online y caché local

- **Canciones y vídeos por separado**: la búsqueda no los mezcla, un interruptor cambia de unos a otros y también puedes pegar un enlace.
- **Exploración y descubrimiento**: busca canciones, álbumes, artistas y listas públicas, explora lanzamientos, tendencias, estados de ánimo (*Concentración*, *Ejercicio*, *Energía*, *Fiesta*, *Gaming*…) y radios automáticas (`Mix de…`) compatibles con YouTube Music.
- **Reproducción con caché progresiva**: los flujos escuchados se almacenan temporalmente en caché local (con límite configurable en ajustes) para reproducirse de inmediato sin transferencias repetidas.
- **Guardado local con metadatos (Windows y Android)**:
  - Permite conservar pistas para escucha sin conexión (para contenido autorizado o con base legal aplicable) incrustando automáticamente **título, artista, álbum y carátula cuadrada `1200×1200`** (`lofty` / `ffmpeg`).
  - En **Windows** soporta exportación en `Opus`, `M4A` o `MP3`; en **Android** se integra con `MediaStore` (`Music/Koda`).

---

### 3. Pantalla Completa (Big Picture), Letras sincronizadas y Visualizadores GPU

<p align="center">
  <img src="docs/screenshots/pantalla-completa.webp" width="100%" alt="Letra sincronizada a pantalla completa sobre una escena de Koda" />
</p>

- **Letras sincronizadas y modo Karaoke**: lectura de archivos `.lrc` locales, etiquetas embebidas o búsqueda automática en `LRCLIB`, con resaltado en tiempo real, autodesplazamiento suave y ajuste fino de sincronía en vivo (`±0,25 s`).
- **14 escenas visuales OpenGL por GPU**: shaders reactivos al pulso de graves y al análisis FFT de 36 bandas en tiempo real, con un **Director visual automático** que encadena escenas según la dinámica musical.
- **Mini-reproductor (`Ctrl+M`)**: ventana compacta siempre visible para controlar tu música mientras trabajas o juegas.

---

### 4. Motor de audio de doble plato y rack DSP en tiempo real

<p align="center">
  <img src="docs/screenshots/efectos.webp" width="100%" alt="Panel de efectos de Koda, cada uno con su interruptor" />
</p>

- **Todo a la vista**: ocho efectos en una lista, cada uno con su interruptor y su resumen. Entra al detalle solo si quieres afinar, y guarda tus perfiles.
- **Doble plato sobre libVLC 3**: transición **sin pausas (*gapless*)** cuando el fundido está en `0 s` o **fundido cruzado (*crossfade*)** suave configurable de `1 s` a `12 s`.
- **Procesamiento DSP en vivo** (aplicado directamente sobre la salida de audio sin cortar la reproducción):
  - **EQ y X-Bass**: ecualizador gráfico de **10 bandas (`31 Hz – 16 kHz`)**, preamplificador, refuerzo de graves y *presets* acústicos.
  - **Dinámica y volumen automático**: compresor de rango dinámico con control de umbral, ataque, liberación, ganancia y *makeup*.
  - **Espacio**: espacializador acústico y ampliador de imagen estéreo (*stereo widener*).
  - **Tono y velocidad**: ajuste independiente de **semitonos** (manteniendo el tempo con `scaletempo_pitch` o estilo vinilo) y **velocidad (`0.5× – 2.0×`)**.

---

### 5. Escuchar juntos

<p align="center">
  <img src="docs/screenshots/juntos.webp" width="100%" alt="Una sala de Koda con dos personas" />
</p>

- **Crea una sala desde la cola**, o en el móvil desde el botón junto a reproducir, e invita con el menú de compartir del sistema, copiando el enlace o con un código QR. Quien entra no necesita cuenta.
- **Todos oyen lo mismo a la vez**, aunque estén en países distintos: cada Koda reproduce la canción por su cuenta y solo viajan la cola y el reloj. Koda no emite ni guarda audio.
- **Cada uno añade canciones**, y quien dirige decide si los demás pueden pausar y saltar. Al salir, tu cola te espera como estaba.
- **Cifrado de extremo a extremo** con `ChaCha20-Poly1305`: la clave viaja en la parte del enlace que nunca llega al servidor, que no puede leer nombres, canciones ni mensajes. Sí ve, como cualquier servidor, las direcciones IP que se conectan.

---

### 6. Aplicación nativa para Android (ARM64)

<p align="center">
  <img src="docs/screenshots/android.webp" width="100%" alt="Koda en Android" />
</p>

- **100 % nativa en Rust (`aarch64-linux-android`)**: comparte el mismo motor de biblioteca, listas, estadísticas, efectos, actualizador y Koda Connect que la versión de escritorio.
- **Experiencia táctil fluida**: navegación inferior adaptada a una mano, diseño *edge-to-edge* respetando *insets* del sistema, bloqueo direccional de gestos (`GestureLock`) para carruseles horizontales, toque simple inmediato y menú contextual por pulsación larga.
- **Reproducción en segundo plano**: servicio `MediaSession` en primer plano con notificación multimedia enriquecida, carátula y controles en pantalla de bloqueo y auriculares Bluetooth.

---

### 7. Koda Connect (Control Remoto + Sincronización LAN E2E), Estadísticas y Voz Offline

<p align="center">
  <img src="docs/screenshots/estadisticas.webp" width="100%" alt="Estadísticas de escucha de Koda" />
</p>

- **Koda Connect, control remoto y sincronización bidireccional por Wi-Fi**:
  - **Descubrimiento automático** en red local (`UDP multicast 239.255.75.79:41871`), escaneando el código QR del otro equipo o conexión directa por IP:puerto.
  - **Modo Control Remoto**: maneja desde Android la reproducción, pausa, salto de pista, posición, volumen, aleatorio y repetición de Koda en Windows con estado y carátula en vivo.
  - **Sincronización sin pérdidas**: fusiona de forma idempotente **Mis favoritos**, **listas de reproducción**, **artistas seguidos** e **historial/estadísticas de escucha** entre PC y móvil (eliminando rutas locales privadas para que cada dispositivo resuelva las pistas por huella de metadatos o identificador).
  - **Criptografía de extremo a extremo**: emparejamiento por **PIN aleatorio de 6 dígitos** + **`X25519` ECDH** + **`PBKDF2-HMAC-SHA256` (`210 000` iteraciones)** + **`HKDF-SHA256`** + **`ChaCha20-Poly1305` AEAD**, protección anti-replay y restricción estricta a redes privadas RFC1918/LAN. Documentado en [`docs/SECURITY-CONNECT.md`](docs/SECURITY-CONNECT.md).
- **Asistente de voz 100 % privado con `Whisper` (`whisper.cpp`)**:
  - Invócalo con un atajo global en Windows; Koda atenúa suavemente el volumen (*audio ducking*), transcribe tu voz **localmente en CPU (AVX2)** sin enviar audio a internet y resuelve búsquedas fonéticas en español e inglés.
- **Estadísticas locales reales**:
  - Contabiliza el tiempo efectivamente escuchado (descontando pausas y saltos), racha de días consecutivos y rankings por **Semana**, **Mes**, **Año** o **Siempre**.
- **Auto-actualizador integrado con verificación `SHA-256`**:
  - En **Windows** descarga el paquete diferencial (`update.zip`), valida su hash `SHA-256` y actualiza el ejecutable en sitio; en **Android** verifica el APK y abre el instalador nativo del sistema. Documentado en [`docs/UPDATES.md`](docs/UPDATES.md).

---

## Descargas e instalación rápida

Descarga la última versión compilada automáticamente por GitHub Actions desde **[Releases](https://github.com/Cpelaez5/Koda-music/releases/latest)**:

| Plataforma | Archivo en Releases | Uso recomendado |
| :--- | :--- | :--- |
| **Windows 10 / 11 (x64)** | `Koda-<versión>-windows-x64-portable.zip` | **Edición portable completa (sin instalador).** Descomprime la carpeta donde prefieras y ejecuta `Koda.exe`. |
| **Windows 10 / 11 (x64)** | `Koda-<versión>-windows-x64-update.zip` | Paquete diferencial usado por el actualizador interno de Koda. |
| **Android 8.0+ (ARM64)** | `Koda-<versión>-android-arm64.apk` | Descarga el APK en tu dispositivo Android (`arm64-v8a`) e instálalo. |
| **Integridad** | `SHA256SUMS.txt` / `latest.json` | Sumas criptográficas `SHA-256` y manifiesto de actualización. |

### Vincular Koda Windows y Android con Koda Connect
1. Conecta tu PC con Windows y tu teléfono Android a la **misma red Wi-Fi / LAN**.
2. En **Koda para Windows**, abre **Ajustes → Dispositivos**, activa **Permitir control remoto en red local** y consulta el **PIN de 6 dígitos**.
3. En **Koda para Android**, abre **Más → Ajustes → Dispositivos**, toca **Buscar en mi red**, introduce el PIN de 6 dígitos y pulsa **Vincular**.

---

## Atajos de teclado en Windows

| Atajo | Acción |
| :--- | :--- |
| `Espacio` | Reproducir / Pausar |
| `Ctrl + F` | Enfocar el buscador |
| `Ctrl + M` | Abrir / cerrar el Mini-reproductor flotante |
| `F11` | Entrar / salir de Pantalla Completa (*Big Picture*) |
| `Escape` | Cerrar paneles abiertos o salir de Pantalla Completa |
| `Teclas multimedia` | Reproducir/Pausar, Siguiente, Anterior y Detener globales |
| `Rueda del ratón` | Ajuste fino sobre volumen, progreso y deslizadores del EQ/DSP |

---

## Compilar desde el código fuente

### Requisitos previos
- **Rust stable** (`rustup` 1.80+).
- **Windows x64**: Visual Studio Build Tools (C++ workload + CMake para `whisper.cpp`) y VLC 3.x (64 bits) instalado o indicado con `-VlcDir`.
- **Android ARM64**: JDK 21, Android SDK (`platforms;android-35`, `build-tools;35.0.0`), Android NDK `27.1.12297006` y `cargo-ndk`.

### Comandos habituales (PowerShell)

```powershell
# Ejecutar Koda en modo desarrollo en Windows
.\dev.ps1

# Vista previa en vivo de Slint (recarga ui/*.slint al guardar)
.\dev.ps1 -Live

# Ejecutar la batería de pruebas unitarias e integración
cargo test
cargo test --no-default-features

# Generar carpeta portable dist\Koda + paquetes ZIP de release para Windows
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
│   ├── online.rs         # Exploración y búsqueda de catálogos online (RustyPipe / JNI)
│   ├── youtube.rs        # Caché progresiva de flujos, exportación local y etiquetado
│   ├── connect.rs        # Koda Connect: descubrimiento UDP, X25519+PBKDF2+ChaCha20-Poly1305 y fusión LAN
│   ├── jam.rs / room.rs / relay.rs  # Escuchar juntos: sala, reloj común y transporte cifrado
│   ├── friends.rs / post.rs / friends_ui.rs  # Amigos: claves y mensajes, buzón del relé, panel
│   ├── shared.rs / shared_ui.rs     # Listas compartidas: cambios, servidor y su pantalla
│   ├── community.rs / community_ui.rs # Listas de la comunidad y su pantalla
│   ├── share.rs / share_ui.rs       # Compartir fuera: enlaces, imagen y su pantalla
│   ├── update.rs         # Auto-actualizador GitHub Releases con validación SHA-256
│   ├── voice.rs          # Asistente de voz offline sobre whisper.cpp + coincidencia fonética
│   ├── visual.rs / scenes.rs / spectrum.rs  # Analizador FFT y 14 visualizadores OpenGL por GPU
│   ├── island.rs         # Isla Dinámica flotante con recorte geométrico en Windows
│   └── android.rs        # Puente JNI (MediaSession, AudioFocus, MediaStore, permisos e insets)
├── ui/
│   ├── design.slint      # Sistema de diseño (tokens de color, tipografía, radios y curvas)
│   ├── app.slint         # Interfaz compartida adaptable (escritorio y móvil)
│   └── desktop.slint     # Ventanas exclusivas de escritorio (Isla Dinámica, MiniPlayer y Bandeja)
├── android/              # Proyecto Gradle Kotlin (MainActivity, KodaPlaybackService, YouTubeExtractor)
├── server/               # Relé de las salas (Cloudflare Worker): reenvía mensajes que no puede leer
├── web/                  # Página de Koda
├── docs/                 # Documentación técnica (UPDATES.md, ANDROID-PORT.md, SECURITY-CONNECT.md)
├── DONATE.md             # Guía rápida y código QR para apoyar el proyecto
├── LICENSE               # Licencia GNU General Public License v3.0
└── LEGAL.md              # Aviso legal completo y política de uso lícito
```

---

## Apoya el proyecto

Koda es software libre (`GPL-3.0`), gratuito, sin anuncios ni telemetría. Si disfrutas usándolo en Windows o Android y quieres apoyar de forma voluntaria su mantenimiento y desarrollo continuo, puedes hacerlo mediante **Binance Pay** (`0 %` de comisión):

- **Binance UID / Pay ID** *(alias `CP445` — usa el botón de copiar a la derecha)*:

```text
712365146
```

<details>
  <summary><strong>Mostrar código QR de Binance Pay</strong> (escanear desde la app de Binance)</summary>
  <br />
  <p align="center">
    <img src="docs/binance-pay-qr.png" width="260" alt="Código QR de Binance Pay — CP445 (UID 712365146)" />
  </p>
</details>

*(También disponible directamente en [`DONATE.md`](DONATE.md)).*

---

## Autor y créditos

- **Creador y mantenedor**: **[@Cpelaez5](https://github.com/Cpelaez5)**

Koda es posible gracias al trabajo de los siguientes proyectos y comunidades de código abierto:

- **Interfaz gráfica y visualizadores**
  - [Slint](https://slint.dev/) — toolkit declarativo de interfaz nativa para escritorio y Android (`GPL-3.0`).
  - [glow](https://github.com/grovesNL/glow) — enlaces OpenGL en Rust para las escenas visuales por GPU (`MIT / Apache-2.0 / Zlib`).
- **Motor de audio, DSP, letras y reconocimiento de voz**
  - [libVLC / VideoLAN](https://www.videolan.org/vlc/libvlc.html) — motor multimedia y filtros DSP en tiempo real (`LGPL-2.1+`).
  - [cpal](https://github.com/RustAudio/cpal) y [realfft](https://github.com/HEnquist/realfft) — captura de audio de baja latencia y análisis espectral FFT (`Apache-2.0` / `MIT`).
  - [whisper.cpp](https://github.com/ggml-org/whisper.cpp) y [whisper-rs](https://codeberg.org/tazz4843/whisper-rs) — inferencia de voz local en el dispositivo (`MIT` / `Unlicense`).
  - [AutoEq](https://github.com/jaakkopasanen/AutoEq) por *Jaakko Pasanen* — perfiles de corrección de auriculares, con mediciones de oratory1990, Rtings, crinacle y otros (`MIT`).
  - [SongRec](https://github.com/marin-m/SongRec) (`GPL-3.0`) — documentación del formato de huella que usa «¿Qué está sonando?».
  - [LRCLIB](https://lrclib.net/) — base de datos abierta y comunitaria de letras sincronizadas.
  - [lofty](https://github.com/Serial-ATA/lofty-rs) y [FFmpeg](https://ffmpeg.org/) — lectura y escritura de metadatos de audio y carátulas (`MIT / Apache-2.0` y `LGPL / GPL`).
- **Exploración y extracción de flujos online**
  - [RustyPipe](https://codeberg.org/ThetaDev/rustypipe) — cliente InnerTube nativo en Rust (`GPL-3.0`).
  - [NewPipeExtractor](https://github.com/TeamNewPipe/NewPipeExtractor) por *TeamNewPipe* — extractor de flujos multimedia en Android (`GPL-3.0`).
  - [ZXing Android Embedded](https://github.com/journeyapps/zxing-android-embedded) por *JourneyApps* y [ZXing](https://github.com/zxing/zxing) — lector de códigos QR en Android (`Apache-2.0`).
  - [yt-dlp](https://github.com/yt-dlp/yt-dlp) — resolución de flujos multimedia en escritorio (`Unlicense`).
- **Criptografía, red e integración del sistema**
  - [ring](https://github.com/briansmith/ring) — primitivas criptográficas `X25519`, `PBKDF2`, `HKDF` y `ChaCha20-Poly1305` para *Koda Connect* (`Apache-2.0 / ISC`).
  - [bip39](https://github.com/rust-bitcoin/rust-bip39) (`CC0-1.0`) y [flate2](https://github.com/rust-lang/flate2-rs) (`MIT` / `Apache-2.0`) — las palabras de la clave y la compresión de «Tu Koda».
  - [souvlaki](https://github.com/Sinono3/souvlaki), [Tokio](https://tokio.rs/), [ureq](https://github.com/algesten/ureq), [OkHttp](https://square.github.io/okhttp/) y [AndroidX Media](https://developer.android.com/jetpack/androidx/releases/media) — controles multimedia del sistema y transporte asíncrono (`MIT` / `Apache-2.0`).

---

## Licencia

El código fuente de **Koda** se distribuye bajo la **[GNU General Public License v3.0 (`GPL-3.0-only`)](LICENSE)**.

- La licencia `GPL-3.0` cubre el código fuente escrito para este proyecto; **no** cubre marcas comerciales, servicios externos ni contenidos multimedia de terceros.
- Las herramientas y tiempos de ejecución independientes de terceros que interactúan con Koda o se empaquetan en la edición portable (`libVLC`, `FFmpeg`, `yt-dlp`, `Node.js`) permanecen sujetos a sus respectivas licencias originales.

---

## Uso lícito y aviso legal

- **Proyecto independiente y *local-first***: Koda se ejecuta localmente en tu dispositivo. Este proyecto no aloja, almacena, indexa ni distribuye archivos musicales ni opera ningún servicio de streaming, y **no está afiliado, respaldado ni conectado** con Google LLC, YouTube, VideoLAN ni con ningún proveedor de contenido o sello discográfico.
- **Derechos de terceros**: Las portadas, imágenes, letras y flujos accesibles desde fuentes externas provienen de dichos servicios bajo petición del usuario; todos los derechos pertenecen a sus respectivos titulares. La accesibilidad pública o las funciones técnicas de reproducción, caché, conversión o guardado local **no otorgan derechos ni licencias** sobre obras protegidas.
- **Política contra la piratería (*No-Piracy Policy*)**: Este proyecto no promueve ni respalda la piratería. El usuario es el único responsable de cumplir la legislación de derechos de autor aplicable en su país y los términos de servicio de cada plataforma externa, utilizando la reproducción, caché o guardado local únicamente cuando disponga de derecho o autorización legal para ello y apoyando a los artistas por canales oficiales.
- **Sin garantías**: Koda se distribuye *«tal cual» ("AS IS")*, sin garantías de ningún tipo, en la máxima medida permitida por la ley ([secciones 15 y 16 de la GPL-3.0](LICENSE)).

Consulta el aviso completo en **[`LEGAL.md`](LEGAL.md)**.

---

<div align="center">
  <sub>Hecho con Rust, Slint y libVLC · Licenciado bajo <a href="LICENSE">GPL-3.0</a> · <a href="LEGAL.md">Aviso legal</a> · <a href="DONATE.md">Apoyar</a> · <a href="https://github.com/Cpelaez5/Koda-music/releases">Releases</a> · <a href="https://github.com/Cpelaez5/Koda-music/issues">Issues</a></sub>
</div>
