# Análisis de repositorios y propuestas para Koda

Revisión del 23 de diciembre de 2026. Amplía `PLAN-DEEPSOUND-AND-SYNC.md`, que ya cubre a fondo
Levyra y melo (sonido, cuentas y sincronización). Aquí van las **funciones**: qué hace cada
proyecto, qué le falta a Koda y cómo hacerlo mejor sin llenarla de botones.

**Licencias.** Los proyectos son GPL-3.0. Se toman ideas, no código. Zuno exige además un CLA.

**La regla para aceptar una idea.** Debe cumplir las tres condiciones:

1. Funciona bien sin configurarla (el usuario casual no se entera de que existe un ajuste).
2. Quien quiera afinarla encuentra el detalle en un solo sitio (Ajustes o Efectos).
3. No añade un botón fijo a la pantalla principal, salvo que se use a diario.

## 1. Qué aporta cada proyecto

| Proyecto | Lo que mejor hace | Lo que no conviene copiar |
|---|---|---|
| **Aeri** (`grapedjuice/ytm-rs`) | Reconocer canciones, saltar partes sin música, letra palabra por palabra, paleta Ctrl+K, poco consumo | Muchas opciones visibles a la vez; temas por archivo de texto |
| **melo** | Color de la carátula detrás de cada página, calidad según wifi o datos, tarjetas con la letra | Vídeos en bucle: gastan batería y datos |
| **Levyra** | Resumen de escucha, copia de seguridad, perfil de sonido por salida, despertador suave | Decenas de tarjetas de funciones en Inicio |
| **Glassy** | Saltar silencios, saltar lo que no te gusta, controles en la barra de tareas | Sistema de plugins: complica y abre la puerta a fallos |
| **Zuno** | Letra con clic para saltar y ajuste de tiempo, atajos reconfigurables, tema claro | Pestañas de navegador dentro de una app de música |
| **VLC** | Abre cualquier formato, lee mientras descarga, marcadores, repetición A-B, normalización | Preferencias con cientos de casillas |

## 2. Lo que Koda ya tiene

Colas con arrastre, gapless y fundido, efectos propios (DeepSound), bit-perfect, letra sincronizada
con clic y ajuste de tiempo, control remoto, isla y minirreproductor, sincronización con YouTube
Music, importar listas de Spotify, estadísticas y asistente de voz.

## 3. Propuestas, por orden

Esfuerzo: **S** (horas), **M** (un día), **L** (varios días).

### Se hacen primero

| # | Función | Origen | Cómo queda en Koda | Esfuerzo |
|---|---|---|---|---|
| 1 | **Inicio instantáneo en línea** | VLC | El primer minuto se pide directamente a YouTube (menos de 1 s) y yt-dlp trae el resto por detrás. Sin ajustes | S |
| 2 | **Resumen anual** | Spotify, YouTube Music | Ver la parte 4 | L |
| 3 | **Letra palabra por palabra** | Aeri, Levyra | Automática cuando la fuente trae tiempos por palabra; si no, sigue como hoy | M |
| 4 | **Tarjeta de ánimo en Inicio** | Idea de un usuario | Saludo con nombre y 4 o 5 ánimos; «Sorpréndeme». Preguntar / automático / apagado | M |
| 5 | **Temporizador para dormir** | Levyra, VLC | En el menú «…» del reproductor: 15, 30, 60 min o «al terminar la canción», con bajada suave | S |
| 6 | **Saltar partes sin música** | Aeri (SponsorBlock) | Activado para vídeos de YouTube; un aviso breve con «Deshacer» | M |
| 7 | **Pegar enlaces en el buscador** | Aeri | Un enlace de Spotify, Apple Music o YouTube se resuelve a la canción y suena | M |
| 8 | **Reconocer canciones** | Aeri (Shazam) | Un micrófono en el buscador: «¿Qué está sonando?». Avisa de que envía una huella, no el audio | L |

### Después

| # | Función | Origen | Cómo queda en Koda | Esfuerzo |
|---|---|---|---|---|
| 9 | Perfil de sonido por salida | Levyra | Koda recuerda los efectos de cada auricular o altavoz y cambia solo | M |
| 10 | Copia de seguridad | Levyra | Un archivo con listas, historial y ajustes; nunca las sesiones | S |
| 11 | Paleta de comandos (Ctrl+K) | Aeri | Buscar canción, página o ajuste desde cualquier sitio | M |
| 12 | Repetición A-B | VLC, Levyra | En el menú «…»: útil para practicar una parte | S |
| 13 | Botones en la barra de tareas | Glassy | Anterior, pausa y siguiente en la miniatura de Windows | S |
| 14 | Saltar silencios | Glassy | En Ajustes › Audio, apagado de serie: cambia cómo suena un disco | M |
| 15 | Versión del álbum en vez del videoclip | Aeri | Si hay grabación de estudio, suena esa; el menú permite cambiar | M |
| 16 | Calidad según la red | melo | Android: alta con wifi, ahorro con datos | S |
| 17 | Chromecast | VLC | Desde el selector de salida. libVLC ya sabe emitir | L |
| 18 | Tema claro y atajos editables | Zuno | En Ajustes › Apariencia | M |
| 19 | Escuchar juntos | melo, Aeri | Sobre Koda Connect, en la misma red | L |
| 20 | Quitar la voz (karaoke) | Aeri | En Efectos; exige un modelo grande, así que se descarga aparte | L |
| 21 | Last.fm y Discord | Zuno, Aeri | En Cuentas, apagados de serie | M |

### Descartadas

- **Plugins de terceros**: fallos y riesgos de seguridad difíciles de explicar a un usuario casual.
- **Vídeos en bucle en la carátula**: mucho consumo para un adorno.
- **Pestañas**: el botón Atrás y la cola ya resuelven lo mismo.

### Añadido: listas automáticas (de jetAudio+)

jetAudio+ abre «Lista Repr» con cinco listas fijas: agregado recientemente, recientemente
reproducido, más reproducidos, favoritos y reproduciendo ahora.

| jetAudio+ | Koda |
|---|---|
| Se ven también las vacías («0 canciones») | Solo aparece la que tiene algo |
| Iconos iguales | La carátula de su primera canción |
| Solo archivos del teléfono | También lo que suena de YouTube Music |
| «Más reproducidos» lista todo (419) | Las 100 primeras, con al menos dos escuchas |
| Favoritos y «reproduciendo ahora» son otra lista más | Ya son «Mis favoritos» y la cola |
| — | **Olvidadas**: sonaron cuatro veces o más y llevan un mes sin volver |
| — | **Sin escuchar**: de la biblioteca, aún sin estrenar |

Un salto no cuenta como escucha. Se calculan al abrir «Tus listas» y no se guardan; «Guardar una
copia» convierte la de hoy en una lista normal. Código: `src/smart.rs`.

## 4. El resumen anual

### 4.1 Cómo lo hacen los demás

**Spotify Wrapped 2026.** Minutos y tops de canciones, artistas, álbumes, géneros y listas. Añade
la primera canción del año, un «estado» entre seis según repitas o descubras, un título de libro
sobre tu año, tarjetas coleccionables de artistas, un viaje por años anteriores, la edad musical (la
adivinas antes de verla), tocar un género para oírlo, el recorrido de tus tres canciones, un «gemelo
musical» y una fiesta con amigos que dura 24 horas. Cada cifra abre su desglose por meses. Pide al
menos 30 canciones y cinco artistas.

**YouTube Music Recap 2026.** Tarjetas de canciones, artistas, géneros y podcasts, algunas de
rascar para descubrir. Preguntas a una IA sobre tu año, lista con lo más oído y «lista de regalo»
con envoltorio y mensaje. Pide 10 horas de música entre el 1 de enero y el 15 de noviembre.
También tiene resúmenes por temporada.

**Qué se critica.** La edición 2024 de Spotify se recuerda como sosa: pantallas parecidas, sin foco
y sin los géneros ni las etiquetas de personalidad que la gente esperaba. También se critica la
presión de publicar los gustos propios.

**Los huecos.** Ocurre una vez al año, deja fuera el final de diciembre, no cuenta la música local,
los datos están en sus servidores y casi todo es mirar, no jugar.

### 4.2 «Tu año en Koda»

La ventaja de Koda: el historial está en el equipo, incluye archivos locales y YouTube, y sabe qué
canción suena. El resumen **toca la música del usuario mientras la cuenta**.

- **Cuando quieras.** Mes, temporada o año, desde Estadísticas. En diciembre, además, una tarjeta en
  Inicio que se puede quitar.
- **Hasta hoy.** Se calcula al abrirlo; el 31 de diciembre también cuenta.
- **Privado.** No sale nada del equipo. Compartir es guardar una imagen, y el usuario elige cuál.
- **Suena tu música.** Cada escena arranca un fragmento de la canción de la que habla, con el fundido
  de Koda, y el color sale de su carátula.
- **Se juega.** Tres momentos interactivos, no doce pantallas para mirar.
- **Se puede saltar.** Toque o flechas para avanzar; mantener pulsado para pausar; barra con las
  escenas. Con las animaciones reducidas, solo fundidos.

| Escena | Qué cuenta | Qué se hace |
|---|---|---|
| 1. Obertura | La primera canción del periodo, que empieza a sonar | — |
| 2. Tu tiempo | Minutos, traducidos a algo cercano («11 días sin parar») | — |
| 3. **¿Cuál fue?** | Suenan tres fragmentos; uno es tu canción número 1 | Adivinar por el oído |
| 4. El podio | Tus cinco canciones, cada una con el día en que la descubriste | Tocar para oírla |
| 5. Carrera de artistas | Tus cinco artistas adelantándose mes a mes | Arrastrar por los meses |
| 6. Tu reloj | Un disco de 24 horas: a qué hora escuchas y qué suena en cada franja | Girar el disco |
| 7. **Verdadero o falso** | Tres datos curiosos reales («Un martes oíste 14 veces la misma») | Responder |
| 8. Tu personaje | Uno de ocho perfiles, según cuatro medidas que se muestran | Ver el porqué |
| 9. La joya | Una canción que oíste mucho durante unos días y olvidaste | Volver a ponerla |
| 10. Cierre | Póster con el resumen y lista «Lo mejor de tu 2026» | Guardar imagen, guardar lista |

**Personaje.** Cuatro medidas entre 0 y 1: descubrir o repetir, pocos artistas o muchos, día o
noche, constancia o rachas. Koda enseña los números que lo deciden: nada de magia ni horóscopo.

**Con pocos datos.** Cada escena declara cuánto necesita y desaparece si no llega. Con menos de 30
canciones se ofrece el resumen del mes. Si el historial empieza a mitad de año, se dice («desde el
22 de noviembre»): nunca se presenta un mes como si fuera un año.

**Coste.** Todo sale de `history.jsonl` en una pasada. Las escenas se crean de una en una.

### 4.3 Más adelante

- **Duelo entre dos**: comparar resúmenes entre dos teléfonos o PC con Koda Connect, en la misma red.
- **Máquina del tiempo**: con un segundo año de datos, qué cambió.

## 5. Fuentes

- [Spotify Wrapped 2026, 9to5Mac](https://9to5mac.com/2026/12/02/spotify-wrapped-2026/)
- [Novedades de Wrapped 2026, Android Headlines](https://androidheadlines.com/2026/12/spotify-wrapped-2026-new-features.html)
- [Wrapped 2025, sala de prensa de Spotify](https://newsroom.spotify.com/2025-12-03/2025-wrapped-user-experience/)
- [YouTube Music Recap 2026, Canaltech](https://canaltech.com.br/apps/youtube-music-recap-veja-como-acessar-sua-retrospectiva-de-2026/)
- [Guía de Audfree](https://www.audfree.com/youtube-music/find-youtube-music-recap.html) (de terceros: algunos detalles sin confirmar)
- [Qué falló en 2024, UX Collective](https://uxdesign.cc/whats-happened-to-spotify-wrapped-cdfc32bf56a7)
