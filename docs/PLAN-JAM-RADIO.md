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

### 4.1 bis Cómo quedó hecha (0.4.9)

- Una radio es **una sala** (`room.rs`) con una emisora dentro (`station.rs`): nombre, quién la creó y
  hasta 300 canciones de una de sus listas. Votos, peticiones, reacciones y mensajes son los de la sala.
- Se rellena sola: siempre hay cuatro canciones por delante, mezcladas por vueltas, separando artistas.
- **Nadie dentro:** el servidor guarda el estado cifrado 60 días. Quien llega adelanta el reloj con la
  duración de cada canción y entra donde iría. El servidor no sabe qué suena.
- **Moderadores** (pedido el 31/12/2026): quien la creó nombra hasta 16 desde «Ver quién está». Saltan,
  ordenan, quitan canciones y sacan gente, pero no entre ellos, ni nombran a otros, ni cierran la radio.
- **Manda quien la creó**, aunque otra persona lleve el reloj mientras no está. Nadie puede pausarla ni
  moverla para los demás: la pausa es de cada uno.
- Las canciones que son archivos de quien la creó se buscan en YouTube Music en los demás equipos.
- Si su lista cambia, la radio la toma al volver a encenderla.
- Límite: la radio es del **equipo** donde se creó (su clave no va en la copia de «Tu Koda»).
- Cerrarla es para todos y para siempre: se pide dos veces.
- El enlace lleva `&r=1`. Un Koda anterior a la 0.4.9 la oye como una sala, pero no sabe rellenarla.
- Falta: cuñas, franjas horarias y directorio público.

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

**Estilo de las cuñas** (23 de diciembre de 2026, decidido escuchando las primeras):

- Solo «Koda Radio» o «Koda Music». Otra frase, solo si queda muy bien y sigue siendo rápida.
- El nombre va siempre al final: primero la música, y la voz cierra la cuña.
- Voz grave, cálida, cerca del micrófono (la de «Late nights sound better here»), de hombre y
  también de mujer. Nunca gritada ni en voz alta: la energía la pone la música.
- De 3 a 5 segundos. Suno las hace de 8 a 20: se recortan.
- Radio moderna con algo de electrónica. Sin rock.
- Cada cuña lleva su género y Koda elige la que pega con lo que suena.

En Suno, pestaña Speech, «Variety» apagado. El plan gratuito deja 7 descargas y hace esperar unos
minutos entre creaciones: se baja solo lo elegido. Estilo de voz común: «Radio ident, starts
with a short burst of (música), then the voice says the name at the very end and it stops. Warm soft
deep male (o low female) voice, close to the microphone, calm and confident, never shouting», y la
música de cada una:

| Género | Texto | Música |
|---|---|---|
| General (hombre y mujer) | Koda Radio. | energetic modern electronic music, punchy beat, synth whoosh |
| Dubstep | Koda Radio. | aggressive dubstep, short riser, growling wobble bass drop, glitch vocal chops |
| Electrónica | Koda Music. | festival EDM, fast riser, bass drop |
| Urbano y afrobeat | Koda Radio. | reggaeton beat with afrobeat percussion, log drum, bright guitar licks |
| Bandas sonoras | Koda Music. | epic cinematic trailer, braams, big drum hit |
| Lo-fi, jazz, baladas | Late nights sound better here. Koda Radio. | lo-fi mellow keys (hecha, gustó) |

Primeros guiones, descartados casi todos por largos o tranquilos:

**Guiones** (en inglés, por decisión del 23 de diciembre de 2026; algunas acaban en «Koda Music» o
«Koda Radio»). De 5 a 10 segundos. En Suno, modo personalizado, con el texto en la letra:

| Texto | Estilo |
|---|---|
| Your music. Your way. Koda Music. | radio jingle, warm analog synth, punchy, female voice |
| Turn it up. This is Koda Radio. | radio station ident, energetic, male announcer, riser and hit |
| All together now. Same song. Same second. Koda Radio. | group vocals, claps, uplifting pop jingle |
| No ads. No noise. Just music. Koda Radio. | minimal, deep bass, whispered female voice |
| Late nights sound better here. Koda Radio. | lo-fi, mellow keys, soft male voice |
| Good morning. Let's play something good. | bright acoustic guitar, cheerful female voice |
| Friends near, friends far. One playlist. Koda Music. | latin percussion, warm choir |
| You're listening to Koda Radio. | short sung station ID, vocal harmony, a cappella |
| Up next: something you'll love. | quick transition, funky bass, playful voice |
| Koda. | sonic logo, three notes, 3 seconds |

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

### Tu perfil (pedido el 23 de diciembre de 2026)

- **Dónde:** Ajustes, arriba del todo: nombre y foto, o un icono si no se quiere foto. Es el mismo en
  las salas, con los amigos y en las listas públicas. El campo del nombre de la sala solo lo enseña.
- **Privado de serie:** vive en el equipo y sale solo al compartir algo o entrar en una sala.
- **Fotos** (perfil y listas): se recortan en cuadrado, se guardan de nuevo a 512 px como mucho y
  pierden los datos ocultos (lugar, fecha, cámara). Al recibir una de otra persona se comprueba el
  tamaño y se vuelve a dibujar; nunca se abre tal cual.
- **Listas públicas:** nombre, descripción e imagen propias. Sin imagen, mosaico de carátulas.
  Solo quien la creó cambia el nombre y la imagen; una imagen o un nombre denunciados se ocultan.

### Reacciones en vivo (pedido el 23 de diciembre de 2026)

Mientras suena una canción, cada persona puede reaccionar y todos ven subir el emoticono con el icono de quien lo mandó.

- **Dónde:** primero en «Escuchar juntos» y después en la Radio, con el mismo código. Se ven sobre la carátula, en la pantalla completa y en la cola; nunca encima de los botones ni de la letra.
- **Cómo se usa:** un botón con seis reacciones. Un toque manda una; mantener pulsado manda una ráfaga. Sin escribir y sin salir de la canción.
- **Cómo se ve:** el emoticono sube unos 2 segundos con una deriva suave y el icono de la persona al lado (su inicial mientras no haya foto). Si llegan muchas iguales se juntan en una más grande con el número, en lugar de llenar la pantalla. El visualizador da un pulso con cada ráfaga.
- **Momentos de la canción:** cada reacción lleva el segundo de la canción, no la hora. Al terminar se puede enseñar «lo que más gustó» sobre la barra de tiempo.
- **En la Radio, con mucha gente:** no se manda cada toque a todos. El servidor suma y reparte un resumen cada segundo, y se ven los iconos de unos pocos. Las cuentas van por emisora.
- **Servidor:** las salas ya reparten mensajes cifrados a todos (`all`) con un límite por persona, así que no hay que cambiarlo. Una versión sin reacciones las ignora. La Radio sí necesita la suma.
- **Abuso y privacidad:** solo un número de reacción de una lista fija (ni texto ni imágenes), como mucho 3 por segundo y persona, sin guardar nada en el servidor. Se pueden ocultar, y se apagan con «reducir movimiento».
- **Consumo:** como mucho 12 emoticonos a la vez, solo posición y opacidad, y nada en marcha cuando no hay ninguno. Hay que medirlo en el teléfono antes de darlo por bueno.
- **Dibujos:** propios o de un juego con licencia libre, incluidos en Koda, para que se vean igual en Windows y en Android.

Orden: salas (0.4.3, junto con la foto de perfil) → resumen por canción → Radio.

### Buzón y avisos (pedido el 23 de diciembre de 2026)

Un buzón dentro de Koda y avisos del sistema en Windows y Android. Ejemplo: «Lucía te recomienda una canción».

- **Qué llega al buzón:** recomendaciones de amigos (canción, álbum, artista o lista, con una nota corta opcional), invitaciones a salas, solicitudes de amistad, cambios en listas compartidas, disco nuevo de un artista que sigues y versión nueva de Koda.
- **Dónde está:** una campana con el número de avisos sin leer en Inicio, junto a la búsqueda. En el PC se abre como panel; en el teléfono, a pantalla completa.
- **Cada aviso se usa ahí mismo:** carátula, quién y cuándo, con Reproducir, Añadir a la cola y Guardar. Se puede responder con una reacción, y a quien recomendó le llega «A Ana le gustó».
- **Recomendar:** «Recomendar a…» en el menú de una canción, álbum, artista o lista; se eligen uno o varios amigos.
- **Dos partes separadas:** el buzón es local y vale desde el primer día (discos nuevos, versiones, avisos perdidos). Lo de otras personas necesita la fase de Amigos.
- **Servidor:** un buzón por persona en el relé. Guarda mensajes cifrados que solo abre su destinatario, los borra al entregarlos o a los 30 días y solo acepta los de amigos ya aceptados.
- **Windows:** aviso del sistema con Koda abierta o en la bandeja. Cerrada del todo no recibe nada: se ve al abrirla. Opción «Iniciar con Windows», apagada de serie.
- **Android, sin Google:** Koda mira el buzón de vez en cuando. El sistema no permite hacerlo más a menudo que cada 15 minutos y puede retrasarlo para ahorrar batería.
- **Android, al momento:** con «web push» (24 de diciembre de 2026; antes se pensó en Firebase, pero su biblioteca es cerrada y Koda es GPL). El teléfono pide a los servicios de Google una dirección que solo puede usar la clave del relé, y el relé le manda un aviso vacío. Google solo sabe «hay algo nuevo», nunca quién ni qué; Koda lo descarga y lo descifra en el teléfono. Sin cuenta, claves ni proyecto que configurar. En los teléfonos sin servicios de Google, los avisos llegan al abrir Koda.
- **Versión nueva de Koda** (pedido el 23 de diciembre de 2026, Windows y Android): aviso del sistema con lo principal de la versión y los botones «Actualizar» y «Más tarde», uno por versión; queda en el buzón con todas las novedades. Nunca actualiza sola ni corta la música. Windows: con Koda abierta o en la bandeja. Android: una comprobación al día aunque esté cerrada; pulsar abre la pantalla de actualización y el sistema pide confirmar la instalación.
- **Configurable** (pedido el 23 de diciembre de 2026), en Ajustes › Notificaciones: un interruptor general y, debajo, uno por tipo (versiones nuevas, recomendaciones, invitaciones, amistad, discos nuevos), sonido, horario de silencio y ocultar el contenido en la pantalla bloqueada. Apagado de verdad: sin comprobaciones en segundo plano y con el teléfono dado de baja en el relé. El buzón sigue guardando todo, sin avisar. En Android, un canal del sistema por tipo, para que también se puedan cambiar desde los ajustes del teléfono.
- **Sin molestar:** un interruptor por tipo, horario de silencio, varios avisos del mismo amigo en uno solo y ninguno mientras Koda está a la vista. Permiso de Android pedido al activar los avisos, no al abrir la app. En la pantalla bloqueada, opción de ocultar el contenido.
- **Abuso:** solo amigos, límite por día y persona, silenciar y bloquear. La nota se trata como texto desconocido y sin enlaces.

Orden: buzón local con avisos del sistema → amigos → recomendaciones e invitaciones → entrega al momento en Android.

### Amigos (0.4.5)

Hecho: agregar por enlace o QR, comprobar la identidad, recomendar canciones, discos, artistas y listas,
invitar a salas, silenciar, quitar, los mismos amigos en los dispositivos vinculados y copia con
contraseña. Código en `src/friends.rs` (claves y mensajes, sin red ni ventana), `src/post.rs` (el buzón
del relé) y `src/friends_ui.rs`; el protocolo del relé, en `server/README.md`.

- **Identidad:** una clave X25519 que se crea la primera vez y se guarda cifrada por el sistema. No hay
  cuentas: la dirección del buzón es la huella de un secreto de su dueño.
- **Agregar:** el enlace lleva un secreto de un solo uso, la dirección y la clave pública de quien invita,
  detrás del `#`. Quien responde manda su nombre, foto y clave cifrados; quien invitó acepta. Si alguien
  se hiciera con el enlace, saldría como una solicitud que nadie esperaba.
- **Los números de comprobación** salen de las dos claves: iguales en los dos lados solo si no hay nadie en medio.
- **Mensajes:** ChaCha20-Poly1305 con una clave por pareja; cada uno dice de quién y para quién es. Los
  repetidos y los de hace más de un mes se descartan.
- **Responder** (pedido el 24 de diciembre de 2026): lo recomendado se contesta desde la campana con una de
  las seis reacciones o con hasta 140 letras; la respuesta también se puede responder.
- **Mensajes en la sala** (pedido el mismo día): el botón de la carita también deja escribir. El mensaje sale
  sobre el reproductor con la foto de quien lo manda, tres a la vez como mucho y el tiempo justo de leerlo;
  no queda guardado. Cuatro seguidos y luego uno cada dos segundos por persona. El mismo interruptor oculta
  reacciones y mensajes. La Radio usará lo mismo, con moderación de quien emite.
- **Quitar a alguien** anula su llave en el relé, que rechaza lo que mande; no se le avisa.
- **Los mismos amigos en otro dispositivo** se piden desde el que controla y se aceptan en el otro: estar
  vinculado para manejar la música no basta, porque la clave permite escribir en nombre de la persona.
- **Sin conexión** lo que se manda espera en el dispositivo hasta 7 días.

Falta: aviso al momento en Android con Koda cerrada (web push), «Qué estoy
escuchando» y cambiar la clave de una pareja cada cierto tiempo.

### Invitaciones: abrir, escanear y responder (pedido el 23 de diciembre de 2026)

**En la 0.4.3**

- **Página de la invitación:** muestra quién invita (nombre e inicial) junto al logo de Koda. El nombre va detrás del `#`, igual que la clave: ningún servidor lo ve. Cualquiera puede escribir un nombre en un enlace, así que solo se enseña como texto y no demuestra nada.
- **«Abrir en Koda»** abre la app en Windows y en Android con `koda://jam#…`. Si no se abre, a los pocos segundos la página enseña cómo seguir (copiar la invitación o descargar Koda).
- **Nunca se entra solo:** Koda pregunta antes, porque entrar enseña tu nombre a los demás.
- **«Escanear código QR»** dentro de Koda en Android. Funciona sin los servicios de Google y pide la cámara solo la primera vez. Quien escanea ya ha decidido entrar, así que no se le vuelve a preguntar.

**La foto de quien invita** no cabe en un QR ni en un enlace cómodo, y para que la página la pidiera al servidor el navegador tendría que entrar en la sala. Queda para cuando haya amigos: Koda ya tendrá la foto de quien conoces y la enseñará en la tarjeta y en el aviso.

**Avisos de invitación (con los amigos):** foto y nombre, con «Entrar» y «Ahora no» en el propio aviso. «Entrar» lleva directo a la sala, sin página ni enlace.

### Votos en la sala y en la Radio (pedido el 23 de diciembre de 2026)

Hoy en una sala cualquiera puede añadir canciones y las personas se turnan; mover, saltar y pausar es
de quien dirige, o de todos si lo permite. Falta el punto medio: que el grupo decida.

- **Un solo gesto:** cada canción que espera en la cola tiene una flecha con su número de votos. Un
  toque vota y otro lo retira. Sin votos en contra: crean mal ambiente entre amigos.
- **El orden sale de los votos:** más votos, antes suena; con los mismos votos se respetan los turnos de
  ahora. La que suena y la siguiente no se mueven, para que la siguiente se pueda preparar.
- **Añadir es votar:** una canción nueva entra con el voto de quien la pide; pedir una que ya está en la
  cola le suma un voto en vez de duplicarla.
- **Saltar:** si la mitad de los presentes lo pide, se salta. Se ve «2 de 3». Quien se va deja de contar.
- **Quien dirige elige** en el menú de la sala quién ordena la cola: «Solo yo», «Por votos» o «Todos».
  Siempre puede mover, quitar o saltar sin votar.
- **En la Radio** la programación manda: se piden canciones a una lista aparte, la gente la vota y la
  emisora toma la más votada en los huecos de peticiones. Quien emite puede aprobar antes cada petición,
  y hay un límite de peticiones por persona.
- **Trampas:** cuenta un voto por persona de la sala, que lleva quien dirige; en una emisora pública hará
  falta además un límite en el relé, porque sin cuentas alguien puede entrar varias veces.
- **Compatibilidad:** una Koda anterior no entiende los votos; en una sala mixta ve el orden que resulta,
  pero no puede votar.

Hecho en la 0.4.4: votos en la cola y para saltar, en la sala (`room.rs`). Con dos personas basta un voto
para saltar (la mitad). Las peticiones llegan junto con la Radio.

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

## Compartir (pedido el 23/12/2026)

- Salas y listas (también las públicas) se comparten con un botón **Compartir** y con un **QR**.
- Android: la hoja de compartir del sistema (WhatsApp, Telegram, correo…). Windows: el
  menú de compartir del sistema; si no lo hay, se copia. Para las salas ya está hecho (`jam_share`).
- El QR necesita una dirección web: la cámara del teléfono no abre un código suelto. Llevará a la
  página de Koda, que abre la app o enseña cómo instalarla. La clave va detrás del `#`, que el
  navegador no envía a ningún servidor.
