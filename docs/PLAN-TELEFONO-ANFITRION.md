# Un teléfono como anfitrión del control remoto

Análisis del 23 de diciembre de 2026, sobre el código de Koda 0.4.0 (sin publicar).

## Qué es

Hoy la música suena en el PC y un teléfono la controla. Ahora también podrá sonar en un teléfono
(por ejemplo, el que está conectado al altavoz) y controlarla desde otro.

- **Anfitrión**: el teléfono donde suena la música.
- **Mando**: el que la controla. Ve la canción, la carátula, la cola, la letra y los efectos, y pone
  música, igual que hoy con el PC.

No es escuchar juntos: el sonido sale solo del anfitrión. Eso es el Jam (`PLAN-JAM-RADIO.md`), que
aprovechará este trabajo, porque su primera fase también necesita teléfonos que hagan de anfitrión.

## Qué sirve ya

El servidor (`connect::start_server`), el cifrado, el PIN, las órdenes, las carátulas, la cola y la
sincronización no dependen de Windows. En Android solo falta poder encenderlos: el interruptor está
tras `if root.desktop`. Una canción guardada solo en el mando se busca por título y artista en el
anfitrión, como ya pasa con el PC.

## Qué falta

| # | Problema | Solución |
|---|---|---|
| 1 | **Android duerme a Koda.** En pausa y con la pantalla apagada congela la app, y el mando deja de llegar. Además, desde Android 12 una app en segundo plano no puede volver a mostrar su servicio de reproducción. | Mientras es anfitrión, el servicio sigue en marcha con su notificación («Este teléfono recibe el control», con «Dejar de compartir»), un `WifiLock` y un `WakeLock`. |
| 2 | **Batería.** Ese bloqueo gasta aunque no suene nada. | Se sueltan tras 15 minutos en pausa sin órdenes, y Koda lo avisa en la notificación. Apagado de fábrica. |
| 3 | **Volumen.** Koda en Android sigue el volumen del teléfono; el mando movería otro, y con el del teléfono a cero no se oiría nada. | En un anfitrión Android, el volumen remoto mueve el de música del sistema (0 a 100 %) y lee el real, también si alguien pulsa los botones. |
| 4 | **La IP cambia.** El vínculo guarda una dirección fija; un teléfono la cambia a menudo, y tras 5 fallos se corta. | Antes de rendirse, buscar por la red al mismo `host_id` y guardar la dirección nueva. También mejora el PC. |
| 5 | **Dos papeles a la vez.** Un anfitrión que además controla otro equipo reenviaría las órdenes; dos que se controlan entre sí harían un bucle. | Un solo papel. Encender uno apaga el otro, y el servidor rechaza órdenes mientras el equipo sea mando. |
| 6 | **Se encontraría a sí mismo.** La vía USB pregunta en el propio teléfono (`127.0.0.1`), donde ahora habría un servidor. | Descartar el `host_id` propio y no usar la vía USB si el anfitrión es un teléfono. |
| 7 | **Todos se llaman «Koda Android».** | Usar el nombre del modelo, editable. |
| 8 | **No aparece en la búsqueda** con la pantalla apagada: muchos teléfonos descartan esos mensajes. | `MulticastLock` mientras se muestra el PIN; después se conecta directo. |
| 9 | **Textos.** Unos 20 avisos dicen «tu PC». | Usar el nombre del anfitrión. |
| 10 | **Llamadas y otras apps** le quitan el sonido al anfitrión. | Ya se pausa; el mando mostrará por qué. |
| 11 | **Koda cerrada** desde aplicaciones recientes: la música vive en la app y se detiene. | El mando dice «Koda se cerró en …» en vez de un fallo de red. |

## Cómo se usa

En el teléfono, Ajustes › Control remoto empieza con una pregunta, no con dos formularios:

- **Controlar otro equipo** (lo de hoy).
- **Que controlen este teléfono**: un interruptor, el PIN grande y los dispositivos vinculados.

El mando ve juntos los PC y teléfonos encontrados, cada uno con su icono, toca uno y escribe el PIN.
Escribir la IP a mano queda en «No aparece».

**Sin Wi-Fi** también debería funcionar: un teléfono comparte su zona Wi-Fi y el otro se une. Koda ya
reconoce esa red; falta probarlo.

## Seguridad

Lo mismo que en el PC: apagado de fábrica, solo red local, PIN de 6 cifras con bloqueo tras 5 fallos
y todo cifrado. En un teléfono cambian dos cosas:

- Se lleva a redes ajenas (cafés, trabajo). El PIN solo se aceptará con esa pantalla abierta; fuera
  de ella, solo los ya vinculados.
- El archivo con las claves (`connect.json`) no debe ir en la copia de seguridad de Android.
  `backup_rules.xml` hoy no lo excluye. **Se corrige ya**, sin esperar a esta función.

## Fases

| Fase | Contenido | Tamaño |
|---|---|---|
| 1 | Anfitrión con Koda abierta: interruptor, PIN, un solo papel, nombre, volumen, textos (3, 5, 6, 7, 9) | M |
| 2 | Pantalla apagada: servicio, bloqueos, límite de 15 minutos, notificación (1, 2, 8, 10, 11) | M |
| 3 | Reencontrar al anfitrión si cambia de IP (4) | S |
| 4 | Un PC como mando de un teléfono | M |

Las fases 1 a 3 salen juntas: sin la 2, la función falla en cuanto se apaga la pantalla. La 4 no es
necesaria para lo pedido.

## Cómo se prueba

- Un teléfono y el PC, con una prueba en Rust que hace de mando: vincular, órdenes, cola, volumen.
- Pantalla apagada 1, 10 y 20 minutos, en pausa y sonando, midiendo la batería.
- **Con un segundo teléfono Android**: la prueba real, incluida la zona Wi-Fi. Mejor si es de otra
  marca, porque cada una duerme las apps a su manera.
