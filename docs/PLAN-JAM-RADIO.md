# Koda Jam y Koda Radio: plan

Escuchar juntos y montar una emisora entre amigos. Este documento decide cómo funciona, qué hace
falta y en qué orden se construye. No hay código todavía.

## 1. Qué es, en dos frases

- **Jam**: una sala con una cola común. Entras con un enlace, todos añaden canciones y todos oyen lo
  mismo a la vez.
- **Radio**: una sala que sigue un horario. Pones la emisora y te incorporas a lo que está sonando,
  como al encender una radio, aunque quien la creó no esté conectado.

Comparten casi todo. La diferencia es quién decide qué suena: en el Jam, la cola; en la Radio, el reloj.

## 2. La decisión principal: nadie emite audio

Cada Koda reproduce la canción desde su propia fuente (YouTube Music o sus archivos). Por la red solo
viajan datos: qué canción, en qué segundo, quién la añadió. Así lo hace también Aeri («Listen together»).

| | Solo datos (elegido) | Retransmitir el audio |
|---|---|---|
| Coste | Casi nulo | Ancho de banda por cada oyente |
| Calidad | La de cada equipo, con sus efectos | Recomprimida |
| Derechos | Koda no redistribuye música | Emitir música a terceros exige licencias |
| Límite | La canción debe estar disponible para cada persona | Ninguno |

La excepción son las cuñas: son archivos propios y cortos, y esos sí se envían.

**Si alguien no puede oír una canción** (bloqueada en su país o solo en el disco de otra persona),
Koda busca la misma grabación. Si no existe, avisa «No disponible para ti» y espera en silencio a la
siguiente. Nunca pone otra cosa ni se adelanta.

## 3. Jam

**Empezar.** Botón «Escuchar juntos» en la cola → Koda crea la sala y copia el enlace. Quien lo recibe
lo abre, o pega el código en el buscador, y ya está dentro. Sin cuentas: solo un nombre.

**Dentro.** La cola de siempre, con la inicial de quien añadió cada canción. No es una pantalla nueva.

| Ajuste de la sala | De serie | Otras opciones |
|---|---|---|
| Quién añade | Todos | Solo el anfitrión |
| Quién pausa, salta y ordena | Solo el anfitrión | Todos, o por votación |
| Turnos | Se intercalan las personas | Por orden de llegada |
| Canciones en espera por persona | 5 | De 1 a sin límite |

**Si el anfitrión se va**, otra persona toma el relevo; la sala no se corta. **La lista queda**: al
terminar se puede guardar como lista normal. También habrá **listas compartidas** que se editan entre
varios sin estar escuchando a la vez.

## 4. Radio

### 4.1 Cómo consigue sonar igual para todos

La programación es una lista con duraciones y una hora de inicio. Con la hora del servidor, cada Koda
calcula qué toca en este momento y en qué segundo va. Consecuencias:

- No hace falta que nadie tenga Koda abierto: la emisora sigue.
- Quien llega tarde entra por la mitad de la canción.
- El servidor no trabaja mientras suena; solo entrega el horario y avisa de los cambios.

### 4.2 Programar sin complicarse

- **Automática (de serie).** Eliges una o varias listas y Koda hace el resto: mezcla, no repite
  artista en una hora ni canción en tres, y pone una cuña cada cuatro canciones.
- **Por franjas (opcional).** Una parrilla semanal: «Mañanas» de 7 a 11 con una lista, «Viernes noche»
  con otra. Cada franja tiene nombre, listas, cuñas y energía.
- **Peticiones.** Los oyentes piden una canción y entra en el siguiente hueco. Se puede apagar.
- **En directo.** Quien dirige toma el control, reordena y vuelve al horario cuando quiera.

### 4.3 Lo que hace que parezca una radio

- Fundidos y **cuñas sobre la introducción**: la música baja, suena la voz y vuelve a subir.
- Señal horaria y «Estás escuchando…» en los cambios de franja.
- **Voz de locución** con la hora y el título anterior. Puede hacerla la voz del propio sistema, sin
  internet ni coste. Más adelante, notas de voz de los amigos entre canciones.

## 5. Cuñas y Suno

**Tres orígenes, un mismo formato** (hasta 30 segundos, volumen igualado, Opus):

1. **De Koda**: un paquete incluido en la aplicación (sintonía, ráfagas, hora en punto).
2. **Propias**: arrastras un audio o grabas la voz.
3. **Con texto**: escribes «Radio Koda, la que nunca duerme» y la voz del sistema lo dice sobre una base.

**Las cuñas de Suno vienen ya hechas.** Se crean una vez en su web, se descargan y se incluyen en
Koda como un sonido más. No hace falta API, cuenta ni internet para usarlas, y quien instala Koda no
sabe ni que existe Suno.

Lo único que hay que cuidar es **con qué plan se crean** (condiciones vigentes desde el 3 de
septiembre de 2026):

- Plan gratuito: solo uso personal y no comercial. Sirve para probar entre nosotros, no para
  repartirlas con Koda.
- Plan de pago: se pueden explotar las **descargadas** por la vía oficial, dentro del cupo mensual.
  Los remixes quedan fuera.
- Las condiciones no hablan de incluirlas en una aplicación de código abierto. Conviene preguntarlo a
  Suno antes de publicarlas, y guardar la factura y las condiciones de ese día.

Las cuñas van en su propia carpeta con su licencia aparte, para no mezclarlas con la GPL del código.

**Guiones para probar** (estilo: *radio jingle, warm analog synth, punchy, female voice in Spanish, 8 seconds*):

- «Koda. Tu música, a tu manera.»
- «Son las en punto en Radio Koda.»
- «Todos a la vez. La misma canción. Koda.»
- «Seguimos. Sin anuncios. Koda.»

## 6. Sincronía

Koda ya tiene la pieza difícil: el reloj nuevo que mide lo que **de verdad se está oyendo**.

- Cada Koda mide su diferencia con la hora del servidor al entrar y luego cada pocos minutos.
- Desvío menor de 40 ms: nada. Entre 40 ms y 1 s: se corrige variando la velocidad un 1 %, que no se
  nota. Más de 1 s: salto.
- La canción siguiente se prepara antes y arranca a una hora acordada, no «cuando esté lista».
- En la sala se desactivan la velocidad y saltar partes; tono, ecualizador y efectos siguen siendo de
  cada persona.
- **Objetivo:** menos de 100 ms entre equipos por cable. Con Bluetooth, un ajuste de retraso guardado
  por salida, porque cada auricular añade el suyo.

## 7. Qué hace falta

### Servidor

Un relé muy pequeño, un objeto por sala. Propuesta: **Cloudflare Durable Objects**, plan gratuito.

| Límite gratuito | Qué supone |
|---|---|
| 100 000 solicitudes al día; 20 mensajes recibidos cuentan como una | Una sala de 10 personas con 2 mensajes por minuto cada una gasta unas 60 por hora |
| Los mensajes enviados no cuentan | Repartir a los oyentes es gratis |
| 13 000 GB-s al día; una sala dormida no gasta | Hay que usar la hibernación desde el principio |
| 5 GB de almacenamiento | Sobra para horarios y cuñas cortas |

Al pasar el límite, las salas fallan hasta las 00:00 UTC. Koda debe decirlo claro y permitir otro
servidor en Ajustes: el código del relé será abierto.

### Seguridad y privacidad

- **La sala va cifrada de extremo a extremo.** La clave viaja en la parte del enlace que nunca se
  envía al servidor. El relé solo ve cuántas personas hay y el tamaño de los mensajes. Es mejor que
  el ejemplo, cuyo relé recibe la cola y los nombres.
- Lo que llega de otras personas se trata como dato desconocido: tamaños máximos, solo identificadores
  válidos, y nunca rutas de archivos ni direcciones web.
- El anfitrión puede expulsar y cambiar el enlace. Las salas se borran al terminar.
- Las emisoras son privadas, por enlace. Un directorio público exigiría moderación: no entra.

### De ti

1. Una cuenta de Cloudflare (gratis) para el relé.
2. Las cuñas de Suno descargadas (WAV o MP3) y con qué plan las creaste. Entre 8 y 12 bastan para empezar.
3. Nombre de la emisora y tono: ¿serio, gamberro, nostálgico?
4. Dos o tres personas con Koda para probar.

## 8. Orden de trabajo

| Fase | Qué se puede hacer al terminar | Necesita | Tamaño |
|---|---|---|---|
| 1. Por internet | Jam con enlace entre personas de distintos países, cifrado, relevo de anfitrión | Relé | L |
| 2. Amigos | Agregar por enlace o QR, invitar desde Koda, quién está conectado (propuesta, por confirmar) | Relé | M |
| 3. Listas compartidas | Editar una lista entre varios, en momentos distintos | Fase 2 | M |
| 4. Radio automática | Emisora desde tus listas, con cuñas y fundidos | Fase 1 | L |
| 5. Radio por franjas | Parrilla semanal, peticiones, directo | Fase 4 | L |
| 6. Extras | Locución, notas de voz, estadísticas de la emisora | Fase 5 | M |

El Jam va directo por internet: el uso real es con familia y amigos en otros países. La red de casa
queda solo como banco de pruebas de la sincronía. La distancia no la estropea, porque cada equipo
arranca a una hora acordada; lo que varía con el país es qué canciones están disponibles.

**Cada fase se da por buena si** dos equipos pasan 30 minutos a menos de 100 ms, uno pierde la red
20 segundos y se reincorpora solo, y nadie necesita instrucciones para entrar.

### Compartir fuera del Jam (pedido el 23 de diciembre de 2026)

- **Canción o lista a un amigo**: «Compartir» en el menú de siempre. A un amigo le llega dentro de
  Koda; a cualquiera, un enlace a la web de Koda que abre la app, o muestra el título y la descarga.
- **Estados y redes**: Koda crea una imagen vertical con la carátula, sus colores y el enlace, y abre
  el menú de compartir del teléfono (WhatsApp, Instagram…). La persona decide y publica; Koda nunca
  publica solo. En Windows: copiar o guardar la imagen.
- **Discord** (solo Windows, apagado de serie): canción, artista y tiempo en el perfil. Va por la
  conexión local de Discord, sin contraseña. Necesita el identificador de una aplicación gratuita
  creada en el portal de Discord. Se oculta en pausa y tiene modo privado. Discord para Android no
  ofrece esa conexión local.
- **Qué escucho ahora** para los amigos: el mismo interruptor de privacidad, apagado de serie.

### Listas de la comunidad (pedido y aprobado el 23 de diciembre de 2026)

- Una lista pública que cualquiera con Koda puede abrir, seguir y alimentar. Sin tope de personas.
- **No va cifrada**: es pública. Solo guarda identificadores y títulos de canciones de YouTube Music
  y el nombre de quien añadió; nunca archivos locales, imágenes ni textos libres largos.
- Contra el abuso: sin duplicados, ritmo máximo por identidad y por conexión, votos que ordenan y
  esconden lo rechazado, historial para deshacer lo que hizo una persona, moderadores y denuncias.
- Quien la crea elige: añade cualquiera, o con aprobación.
- Primero por enlace. El directorio para descubrirlas, después: exige a alguien que atienda denuncias.
- Se reparte por páginas y se guarda en cada equipo, para no gastar el límite diario gratuito.

## 9. Riesgos

- **YouTube cambia algo** y una canción falla para una parte de la sala: se reintenta con otra copia
  de la misma grabación antes de rendirse.
- **Versiones con distinta duración**: en la sala viaja el identificador exacto, no solo el nombre.
- **Android en segundo plano**: la sala vive en el servicio de reproducción, no en la pantalla.
- **Uso público**: poner la emisora en un local o abrirla a desconocidos puede exigir licencias de
  música. Koda lo presenta como escucha entre personas invitadas.

## 10. Fuentes

- Suno: [condiciones](https://suno.com/terms) (leídas en parte: la página es muy larga),
  [estudio de una API](https://musicbusinessworldwide.com/suno-explores-developer-api-seeking-apps-that-unlock-experiences-generative-music-makes-possible-for-the-first-time),
  [programa de socios](https://www.digitalmusicnews.com/2026/07/03/suno-is-opening-an-api-partner-program/)
- Cloudflare: [precios de Durable Objects](https://developers.cloudflare.com/durable-objects/platform/pricing/)
- Aeri (`grapedjuice/ytm-rs`): relé, anfitrión con autoridad y límite por invitado, como idea
