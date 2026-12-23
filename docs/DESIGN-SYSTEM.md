# Koda design system

Koda is a dark, quiet music player in the spirit of Apple Music: the artwork and the music are
the colour, the interface stays out of the way. This page is the rulebook. The values live in
[`ui/design.slint`](../ui/design.slint); components use the tokens, never literal values, so a
change there restyles the whole app.

## Principles

1. **Content first.** Covers carry the colour. Surfaces are near-black greys and stay that way.
2. **One accent.** Aqua by default, or the Windows accent, or the playing cover's most vivid
   colour (Ajustes > Apariencia). It marks what is active: the playing row, the selected tab,
   slider fills, the primary button. Nothing else is coloured.
3. **Motion explains, it never decorates.** Every animation answers "what changed?". Frequent
   actions (hover, press) are quick; shape changes (the island, sheets) use the iOS curve.
4. **Mobile first.** The phone layout is the base; wider windows add a sidebar and a full
   player bar. Every screen must work at 360 px wide.
5. **Never block the UI thread.** Disk walks, network, decoding and audio run on workers;
   the UI only receives results (see "Performance" below).

## Tokens

### Colour (`Theme`)

| Token | Value | Use |
| --- | --- | --- |
| `bg` | `#0e0e11` | Window background, tab bar |
| `surface` | `#16161a` | Content panel |
| `raised` | `#1e1e23` | Buttons, inputs, sheets |
| `hover` | `#26262c` | Hover plate |
| `line` | `#2a2a31` | Hairlines, slider tracks, inactive switch |
| `text` | `#ececef` | Primary text, icons |
| `muted` | `#9a9aa3` | Secondary text (artist, hints) |
| `faint` | `#7d7d87` | Tertiary text (labels, counts); 4.4:1 on `surface` |
| `danger` | `#f07a6a` | Errors, storage nearly full |
| `island` | `#050506` | Dynamic Island body |
| `island-edge` | `#ffffff17` | Island hairline |
| `island-track` | `#ffffff24` | Island progress track |
| `scrim` | `#00000099` | Behind sheets |
| `accent` / `on-accent` | set at runtime | Active state / text on it |

The accent is kept readable on dark backgrounds (`art::readable` clamps its lightness), and
`on-accent` is black or white by luminance.

### Spacing (`Space`), a 4 px grid

`xxs 2` · `xs 4` · `sm 8` · `md 12` · `lg 16` · `xl 20` · `xxl 24` · `xxxl 32`

Panels pad `xl` on desktop and `md` on phones. Rows in a list are separated by space, not lines.

### Radius (`Radius`)

`xs 4` (badges) · `sm 8` (nav items, swatches) · `md 12` (panels, covers in lists scale with
size) · `lg 16` · `xl 24` (sheets). Anything one line high (buttons, pills, switches, the island
at rest) is a full pill: `height / 2`.

### Type (`Font`), Geist & Geist Mono (`Font.mono`)

| Token | Size | Use |
| --- | --- | --- |
| `micro` | 10 | Tab bar labels, EQ band labels |
| `caption` | 11 | Times, section labels |
| `small` | 12 | Artist lines, hints |
| `footnote` | 13 | Island text |
| `body` | 14 | Default |
| `callout` | 15 | Island title, section titles |
| `headline` | 17 | Panel titles |
| `title` | 20 | Phone page titles, brand |
| `title-large` | 22 | Page titles |
| `display` | 28 | Album / artist header |

Weights: 400 body, 600 emphasis and selected, 700 titles, 800 the wordmark only.

### Motion (`Motion`)

| Token | Value | Use |
| --- | --- | --- |
| `instant` | 100 ms | Press feedback, exits |
| `fast` | 150 ms | Hover, colour changes |
| `base` | 200 ms | Fades, small state changes |
| `slow` | 260 ms | Layout changes (cover corner, storage bars) |
| `morph-in` / `morph-out` | 420 / 300 ms | Island and sheets opening / closing |
| `ease-out` | `cubic-bezier(0.23, 1, 0.32, 1)` | Entering, pressing |
| `ease-in-out` | `cubic-bezier(0.77, 0, 0.175, 1)` | Moving across the screen |
| `morph` | `cubic-bezier(0.32, 0.72, 0, 1)` | iOS sheet curve, close to a damped spring |

Rules: colour and hover use plain `ease`; nothing uses `ease-in`; exits are faster than
entrances; pressable things scale to 0.9-0.97; nothing starts from scale 0. Continuous motion
(spinning covers, scrolling titles, level meters) stops in "Modo rendimiento".

### Breakpoints (`Breakpoint`)

| Width | Layout |
| --- | --- |
| < 600 (`phone`) | Bottom tab bar (Inicio, Biblioteca, Listas, Más), mini player as a card with a seekable progress line, "Más" sheet for the rest, queue and effects as full screens |
| 600-900 (`tablet`) | Icon sidebar, full player bar, icon-only action button |
| ≥ 900 | Labelled sidebar, side panels for queue and effects |

## Components

- **IconButton / Button / Pill / Switch / KSlider**: one height per kind (36 / 36 / 32 / 22 / 22 desktop · 32 touch),
  pill-shaped, accent only when active or primary.
- **Field / Picker** (`ui/controls.slint`): text field and option list in pill shape. Never the
  system's `LineEdit` / `ComboBox`, which are square.
- **Toast**: what just happened, in a light pill over the page. Nothing moves to make room.
- **Cover**: rounded square; a disc (with optional spindle hole) when "Carátula giratoria" is on.
- **Marquee**: one line that pauses, scrolls to the end, pauses, and returns. Never wraps.
- **TabItem**: icon over a micro label, accent when selected, slight press scale.
- **Sheet** (phone "Más"): slides up on `morph`, grabber on top, `xl` top corners, scrim behind;
  tapping the scrim closes it.
- **Dynamic Island**: see below.

## Navigation

Few entries, each with one meaning: **Inicio** (what to play), **Biblioteca** (your music, five
views as pills: Canciones, Álbumes, Artistas, Géneros, Carpetas; it reopens on the last one),
**Listas**, and Estadísticas and Ajustes at the bottom. Efectos, Cola and Letra belong to what is
playing, so they live in the player bar. The room this frees goes to the user's pinned lists.

## Pages

- Page titles use `display`; an album, artist or list uses `hero` and a 196 px cover, over a wash
  of the cover's own colour (`header-tint`) that fades into `surface` within 420 px.
- No labels in capitals above a title, no coloured side bars on tiles.
- Inicio opens with one filled button, «Sorpréndeme», and then the moods: whoever does not want
  to choose has one tap, whoever does has a row.

## Loading, feedback and space

- **Volume is always one gesture away**: slider when there is room, otherwise `VolumeButton` (popup
  slider, wheel over it); Ctrl+↑/↓ and M everywhere. All of them share the `Sound` global.
- **`Skeleton`** draws the shape of what is coming (rows, cards, shelves, lyrics). Never a spinner
  over an empty page. Covers fade in; ones already in memory just show.
- **Folding header**: scrolling a list down turns its header into a cover, title, shuffle and play in
  the top bar. It gives a small window twice the rows.
- **`CardGrid`** scrolls its strip (Automáticas, Tus artistas) with the grid. Nothing above a list may
  change height while it scrolls: it fights the wheel and flickers.
- **Dropping on the queue**: closed, its place at the right edge offers «A continuación» and «Al
  final»; compact, it takes and reorders songs like the full one.
- **`HearCard`** (¿Qué está sonando?): rings that open with the sound prove it hears something. The
  name shows as soon as it is known; the buttons wait for the song.

## Player bar

92 px. The transport sits over its progress in the middle (36 % of the width, 300-600 px); the
song is on the left and queue, lyrics, effects, Big Picture, mini player and volume on the right,
which leave in that order of importance when there is no room.

## Tu año en Koda (`ui/recap.slint`)

The one place where Koda performs. Full window, one idea per scene, type up to 112 px, the colour
of the cover that sounds (`tint`, its most vivid colour lifted to be readable). It moves on by
itself; a tap goes on, a tap on the left third goes back, holding pauses, and questions wait.
Contents rise 14 px and fade in with 60-90 ms between them. Text always sits on the dark scrim.

## Dynamic Island

A separate always-on-top window that looks and behaves like Apple's:

- **Resting** (296 × 38): cover, title, level meter. Near black with a hairline edge.
- **Open** (380 × 150): cover, title, artist · album, level meter, elapsed / remaining with a
  thin white progress line, and bare previous / play / next glyphs.
- **Hover intent**: opens after 140 ms on the pill (passing over it does nothing), closes 220 ms
  after leaving; a click opens it at once. Growing takes 420 ms on the `morph` curve, shrinking
  300 ms; the contents cross-fade so the old state is gone before the new one settles.
- **Shape**: the window is cut to the pill (plus 1.5 px for the anti-aliased edge), so clicks
  around it reach the app underneath.
- **Placement**: four presets, or anywhere when "Moverla con el mouse" is on (dragging starts
  after 4 px, works across screens, stays inside the work area). In the lower half of a screen
  it grows upwards.
- **Overlay**: no taskbar button, not in Alt+Tab, never takes the focus.
- The geometry is defined once, in the `Island` component; Rust reads it from there.

## Big Picture (F11, or click the cover)

Full screen, for listening from across the room:

- **Backdrop**: the cover shrunk to 40 px, blurred and stretched, under a dark gradient that
  falls to `bg` at the bottom. Made in Rust (`art::load_large`), since the toolkit has no blur.
- **Wide**: cover (up to 58 % of the height) on the left; on the right the title in `hero`
  (44 px, tight), "artist · album", progress with mono times, transport with a 72 px play
  button, and the next three tracks. **Narrow**: everything stacked and centred, like Now
  Playing on a phone.
- Window buttons (mini player, exit) and the pointer rest after 3 s without moving the mouse.
- Keys: Esc / F11 exit, Space play/pause, ← → previous/next. Double-click exits.
- The island hides while Big Picture is open.

- **Song change**: cover and backdrop cross-fade (two layers, `Motion.crossfade` 700 ms; the
  cover in half that), and the accent blends to the new colour over the same 700 ms in every
  window. Not a separate setting: it is the default, and Modo rendimiento turns it off with the
  other ambient motion.
- Options live in their own tab, Ajustes > Pantalla completa: spectrum, out-of-focus spectrum,
  spinning disc (the spindle hole follows Apariencia).

### Spectrum (optional, Ajustes > Pantalla completa)

Koda's level meter at screen width: pill bars in the accent (a 25 %→95 % alpha gradient),
mirrored around the centre (lows in the middle, highs at the edges), 22 % of the height.
Levels come from WASAPI loopback (`spectrum.rs`): 36 log-spaced bands from 40 Hz to 16 kHz,
quick to rise and slow to fall. It only captures while visible (opened on a worker thread), is
off in Modo rendimiento, and rests while Koda is paused (loopback hears every app).

**Out of focus** (`soft`): there is no blur in the toolkit, so it is built from light: a wide
haze layer (3.2× pitch, 16 % alpha) and a core layer (1.6× pitch, 42 %), both fading out
upwards. The open Dynamic Island always shows it this way, behind its controls.

### Órbita (visualizer style)

The cover as a round disc (56 % of the box) inside a slowly turning system: a radial spectrum
growing out of the disc (lows at the bottom, highs at the top, resting as a ring of dots), a ring
of 60 ticks turning the other way, three thin rings tumbling in depth (a circle squashed on one
axis reads as a 3D turn) and an accent glow that breathes with the bass. Hypnotic, slow, a little
mysterious; about 125 simple shapes per frame. "Difuminado" widens and fades everything.

### Resting

After 3 s without input the pointer and the window buttons hide. Optionally (off by default)
progress, transport and up-next fade too, while the title slides to the vertical centre
(600 ms ease-in-out out, 250 ms back). Any click, drag or scroll on the controls or the list
counts as input, not only moving the mouse. Up-next rows fade towards the list's edges rather
than being cut (a gradient overlay could not match a backdrop that changes with every cover).

## System integration

Koda registers with Windows' media controls (SMTC, `system_media.rs`): it shows in the volume /
media flyout and on the lock screen with title, artist, album and cover, and the keyboard's media
keys (play/pause, next, previous, stop) and the flyout's buttons and timeline control it.

## Mini player (Ctrl+M)

A cover-only square that always stays on top, 180-560 px (corner grip or Ctrl + wheel;
remembered with its position). Hovering shows a dark gradient, title, artist, bare transport
glyphs and the way back; the 3 px progress line in the accent is always visible. Drag it from
anywhere; double-click, Esc or the arrows button go back to Koda. The island hides meanwhile.

## Performance

The interface is meant to run at the display's refresh rate with both windows animating:

- Slint's winit backend is patched (`vendor/i-slint-backend-winit`, "Koda patch") so every window
  draws on its own frame timer. Windows hands out `WM_PAINT` to one window at a time, and the
  always-on-top island kept starving the main window (gaps up to 0.9 s were measured; now under
  30 ms). Buffer swaps no longer wait for vsync on top of the compositor.
- Koda asks for 1 ms timer resolution while running, for even frame pacing.
- Disk-size measurements (cache, saved music), cover decoding, scanning, YouTube and audio run
  on worker threads.
- `ZUNO_UI_DEBUG=1` prints frames per window, the longest gap and render times every 2 s, plus
  every UI-thread stall over 50 ms and every handler over 16 ms.
