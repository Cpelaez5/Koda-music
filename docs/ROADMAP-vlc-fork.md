# Zuno VLC: hoja de ruta (experimental, uso personal)

Stack: **Rust + Slint** (interfaz nativa por GPU, sin navegador) + **libVLC 3** (motor y filtros de VLC)
+ **RustyPipe** (YouTube / YouTube Music en Rust). Zuno original queda en `reference/zuno` como consulta.

## Probar
- `cargo run` : compila y abre la app (debug, con consola de logs).
- Interfaz en vivo: `$env:SLINT_LIVE_PREVIEW=1; cargo run --features live` y edita `ui/app.slint`;
  la ventana se actualiza al guardar, sin recompilar.
- `cargo test` : pruebas unitarias.

## Fase 1: Motor VLC + música local  (hecho, primera versión)
- [x] libVLC cargado en tiempo de ejecución (VLC instalado o carpeta `vlc/` junto al exe).
- [x] Dos decks: precarga del siguiente tema, gapless, crossfade (motor listo, falta control en UI).
- [x] Filtros de VLC en vivo: ecualizador (18 presets de VLC), compresor, espacializador,
      ampliador estéreo, tono −12.0…+12.0 semitonos (`scaletempo_pitch`), velocidad.
- [x] Volumen hasta 200 %.
- [x] Explorador de carpetas estilo VLC (unidades, Música, Descargas), etiquetas en segundo plano.
- [x] Ajustes guardados (efectos, volumen, última carpeta).

## Fase 1b: Biblioteca y carátulas  (hecho)
- [x] Biblioteca automática por Canciones / Álbumes / Artistas / Géneros, con búsqueda.
- [x] Colaboraciones separadas en artistas; géneros unificados ("Hip-Hop" = "hip hop").
- [x] Carátulas incrustadas o cover.jpg/folder.jpg, con caché en disco.
- [x] Efectos: los controles aplican en vivo; Aplicar solo para encender/apagar; switch de semitonos.

## Fase 2: YouTube sin anuncios (RustyPipe)
- [x] Búsqueda de canciones en YouTube Music.
- [x] Audio vía yt-dlp (RustyPipe 0.11.4 ya no desofusca el reproductor actual de YouTube):
      yt-dlp escribe a stdout, Rust lo bufferiza y VLC lo lee por callbacks mientras llega.
- [ ] Reducir los ~10 s de espera del primer tema de YouTube (5 s extracción + 5 s primer byte).
- [ ] Autoactualizar yt-dlp (`yt-dlp -U`) al iniciar.
- [x] Interruptor "Opus" (on/off) frente a AAC.
- [ ] Descargas como archivos reales (.opus/.m4a) con etiquetas y carátula.

## Fase 3: Listas, cola y modos de VLC  (hecho)
- [x] Listas mixtas (local + YouTube) en disco, sin cuenta de Google (clic derecho > Añadir a lista).
- [x] Aleatorio, repetir todo / una, cola visible (Ctrl+L), reproducir a continuación, añadir a la cola.
- [x] Ordenar por título, artista, álbum, duración, año, archivo (asc/desc).
- [x] Menú contextual: ir al álbum/artista, abrir carpeta, copiar enlace/ruta, descargar (YouTube).
- [x] Caché de audio de YouTube (3 GB): lo ya escuchado suena al instante.
- [ ] Importar/exportar M3U/M3U8.

## Fase 4: Interfaz
- [x] Isla dinámica (sin marco, siempre visible, fuera de la barra de tareas), configurable.
- [x] Reproducción en segundo plano con icono en la bandeja (configurable).
- [x] Sistema de diseño (ui/design.slint, docs/DESIGN-SYSTEM.md) y diseño mobile-first: barra de
      pestañas, minirreproductor y hoja "Más" en anchos de teléfono.
- [x] Isla: geometría única, bordes suaves, arrastrable (opcional), fuera de barra de tareas/Alt+Tab,
      correcta en pantallas con escalado.
- [x] Fluidez: parche del backend winit de Slint (dibujo por temporizador de cuadros, sin vsync
      doble), medición de almacenamiento fuera del hilo de la interfaz.
- [x] Logo "K-nota" que sigue el color de énfasis (también en la ventana y la bandeja).
- [ ] Rediseño estilo YouTube Music / Apple Music / Spotify / Deezer: Inicio con estantes
      (recientes, álbumes, artistas, listas), reproductor flotante tipo Apple Music.
- [ ] Temas: oscuro, claro, liquid glass (Acrylic/Mica de Windows 11).
- [ ] Radio / mix a partir de una canción.
- [ ] Carátulas, cola visible, atajos de teclado multimedia, controles de Windows (SMTC).
- [ ] Control de crossfade y dispositivo de salida en ajustes.

## Fase 5: Biblioteca viva (orden de trabajo)
1. [x] Favoritos: corazón en cada canción (local y YouTube), lista automática "Mis favoritos"
   fijada arriba en Listas; no se borra, se vacía quitando corazones.
2. [x] YouTube: botón Descargar en cada resultado cuando el autoguardado está apagado, y el mismo
   menú contextual que las canciones locales.
3. [x] Búsqueda por artista (RustyPipe): página de artista con canciones más escuchadas, álbumes,
   sencillos, "Fans también escuchan", playlists donde aparece y un Mix; recomendaciones por
   género (género de la biblioteca local o de los artistas relacionados → playlists de ese
   género). Cualquier playlist se puede guardar como lista local (copia de canciones).
   Caché en disco con caducidad: abrir un artista ya visto es instantáneo.
   Hecho en `src/online.rs`: la búsqueda trae canciones, artistas y playlists a la vez; "Ir al
   artista" funciona en canciones de YouTube, y un artista local tiene "En YouTube Music".
   El género sale de las etiquetas locales del artista (sin categorías de YouTube como "Games").
4. Letras: LRCLIB (exacta + búsqueda, en paralelo), etiquetas USLT/SYLT y archivos .lrc junto
   a la canción; desfase por canción. Modo karaoke: letra sincronizada grande (también en Big
   Picture) + filtro "karaoke" de VLC opcional (quita la voz central).
5. [x] Estadísticas (encendidas por defecto, se apagan y borran en Ajustes → Reproducción): una reproducción cuenta tras 30 s o la mitad
   del tema. Eventos en un archivo local (~1 MB/año); semana, mes, año y total se calculan al
   abrir la vista, en segundo plano. Canciones, artistas y géneros más escuchados.
   Hecho en `src/stats.rs` (`history.jsonl`): tiempo real escuchado (pausas y saltos no suman),
   racha de días en hora local, y "Escuchada 12 veces · 41 min · ayer" en el menú de cada canción.
   Siguen: artistas favoritos y luego Inicio con "Porque te gusta…" (usa estas escuchas).
6. Inicio con estantes (Escuchado hace poco, Favoritos, Tus artistas, Mixes por género) usando
   1, 3 y 5.

## Para después
- Géneros mal diferenciados / mezclados en Zuno: revisar clasificación de géneros.
