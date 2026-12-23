// The page is Koda: a song plays, its cover gives the colour and the scene behind moves with it.
import { choose, drawable, mean, paint, step } from "/scene.js";
import { colours, read } from "/tags.js";

const $ = (s) => document.querySelector(s), all = (s) => [...document.querySelectorAll(s)];
const audio = $("audio"), say = $("[data-say]"), picks = $(".picks"), bar = $(".player i"), calm = matchMedia("(prefers-reduced-motion: reduce)");
const hex = (c) => [1, 3, 5].map((i) => parseInt(c.slice(i, i + 2), 16) / 255);
const css = (c) => `rgb(${c.map((v) => Math.round(v * 255)).join(" ")})`;
const SCENES = { Horizonte: "horizon", Orbe: "orb", Láseres: "lasers", Nebulosa: "nebula", Túnel: "tunnel", Caleidoscopio: "kaleido", Barras: "bars" };
const SONGS = {
	faro: { title: "Faro encendido", artist: "Marea Alta", scene: "Horizonte", tint: ["#5db4ea", "#ff7a59", "#ffd9a0"] },
	pista: { title: "Pista dos", artist: "Club Ámbar", scene: "Túnel", tint: ["#ffa938", "#ff6b3d", "#fff1d0"] },
	neon: { title: "Neón de invierno", artist: "Violeta Norte", scene: "Láseres", tint: ["#ff7dbb", "#7de2ff", "#a78bfa"] },
	tropico: { title: "Trópico", artist: "Palma Roja", scene: "Caleidoscopio", tint: ["#f9c74f", "#f4595b", "#43c78f"] },
};
for (const id in SONGS) Object.assign(SONGS[id], { id, src: `/songs/${id}.mp3`, cover: `/songs/${id}.webp`, tint: SONGS[id].tint.map(hex) });
let hide = 0;
function tell(words) {
	say.textContent = words;
	clearTimeout(hide);
	hide = setTimeout(() => { say.textContent = ""; }, 5000);
}
let now = null, own = null, urls = [];

// ---- the sound -------------------------------------------------------------------------------
let context, analyser, nodes;
const on = { bass: false, room: false, stage: false };

function wire() {
	context = new AudioContext();
	const gain = (value) => { const g = context.createGain(); g.gain.value = value; return g; };
	const bass = context.createBiquadFilter(), wet = gain(0), dry = gain(1), cross = gain(0), out = gain(1), guard = context.createDynamicsCompressor(), room = context.createConvolver();
	bass.type = "lowshelf";
	bass.frequency.value = 110;
	bass.gain.value = 0;
	guard.threshold.value = -3;
	guard.ratio.value = 12;
	// A room made of fading noise, different on each side.
	const secs = 2.1, echo = context.createBuffer(2, context.sampleRate * secs, context.sampleRate);
	for (const side of [0, 1]) echo.getChannelData(side).forEach((_, i, x) => { x[i] = (Math.random() * 2 - 1) * (1 - i / x.length) ** 3.2; });
	room.buffer = echo;
	// Each ear hears a little of the other side, later and duller, as with speakers.
	const split = context.createChannelSplitter(2), join = context.createChannelMerger(2);
	for (const side of [0, 1]) {
		const late = context.createDelay(0.02), dull = context.createBiquadFilter();
		late.delayTime.value = 0.011;
		dull.type = "lowpass";
		dull.frequency.value = 1500;
		split.connect(late, side);
		late.connect(dull).connect(join, 0, 1 - side);
	}
	analyser = context.createAnalyser();
	analyser.fftSize = 2048;
	analyser.smoothingTimeConstant = 0;
	analyser.data = { spectrum: new Float32Array(analyser.frequencyBinCount), wave: new Uint8Array(2048), rate: context.sampleRate, size: 2048 };
	context.createMediaElementSource(audio).connect(bass);
	bass.connect(dry).connect(out);
	bass.connect(room).connect(wet).connect(out);
	bass.connect(split);
	join.connect(cross).connect(out);
	out.connect(guard).connect(analyser).connect(context.destination);
	nodes = { bass, wet, dry, cross };
	tune();
}

function tune() {
	if (!nodes) return;
	const to = (param, value) => param.setTargetAtTime(value, context.currentTime, 0.06);
	to(nodes.bass.gain, on.bass ? 9 : 0);
	to(nodes.wet.gain, on.room ? 0.5 : 0);
	to(nodes.dry.gain, on.room || on.stage ? 0.8 : 1);
	to(nodes.cross.gain, on.stage ? 0.55 : 0);
}

// ---- what plays ------------------------------------------------------------------------------
async function scene(name) {
	for (const b of picks.children) {
		b.setAttribute("aria-checked", b.textContent === name);
		b.tabIndex = b.textContent === name ? 0 : -1;
	}
	await choose(SCENES[name]).then(wake, () => { tell("Tu navegador no puede dibujar esta escena. Prueba con otra."); });
}

function put(song, at = 0) {
	const fresh = now !== song;
	now = song;
	if (fresh) {
		tell("");
		audio.src = song.src;
		if (song.scene) scene(song.scene);
		document.documentElement.style.setProperty("--accent", css(song.tint[0]));
		paint(...song.tint);
		for (const e of all("[data-title]")) e.textContent = song.title;
		for (const e of all("[data-artist]")) e.textContent = song.artist;
		for (const e of all("[data-cover]")) e.src = song.cover;
		for (const e of all("[data-song]")) e.setAttribute("aria-pressed", e.dataset.song === song.id);
		if (navigator.mediaSession) navigator.mediaSession.metadata = new MediaMetadata({ title: song.title, artist: song.artist });
	}
	if (at) jump(song, at);
	else if (fresh) audio.currentTime = 0;
	return play();
}

/// Some servers cannot hand out the middle of a file: then the whole song is brought first.
async function jump(song, at) {
	const can = audio.seekable;
	if (!can.length || can.end(can.length - 1) < at) {
		song.whole ??= fetch(song.src).then((r) => r.blob()).then(URL.createObjectURL);
		const whole = await song.whole;
		if (now !== song) return;
		if (audio.src !== whole) audio.src = whole;
	}
	audio.currentTime = at;
	if (audio.paused) play();
}

function play() {
	if (!now) return put(SONGS.faro);
	document.documentElement.classList.add("live");
	if (!context) wire();
	context.resume();
	return audio.play().then(() => true, (e) => {
		if (e.name !== "AbortError") tell(now.id === "own" ? "Tu navegador no sabe abrir ese archivo. Prueba con un MP3." : "No se pudo reproducir. Inténtalo otra vez.");
		return false;
	});
}

async function mine(file) {
	if (!file) return;
	if (!/^(audio|video)\//.test(file.type) && !/\.(mp3|m4a|aac|flac|ogg|opus|wav|webm)$/i.test(file.name)) {
		tell("Eso no parece una canción. Prueba con un MP3, M4A, FLAC, OGG o WAV.");
		return;
	}
	tell("Abriendo tu canción…");
	const about = await read(file);
	const tint = about.cover && await colours(about.cover).catch(() => null);
	const old = urls;
	urls = [URL.createObjectURL(file), ...(tint ? [URL.createObjectURL(about.cover)] : [])];
	own = { id: "own", title: about.title, artist: about.artist, src: urls[0], cover: urls[1] ?? "/koda.svg", tint: tint ?? ["#2dd4bf", "#4d8ce6", "#80cc73"].map(hex) };
	const before = now;
	if (!await put(own)) {
		urls.forEach(URL.revokeObjectURL);
		urls = old;
		if (before) put(before);
		return;
	}
	old.forEach(URL.revokeObjectURL);
	const tile = $("[data-own]");
	tile.style.backgroundImage = `url("${own.cover}")`;
	tile.classList.add("full");
	for (const b of tile.querySelectorAll("b")) b.textContent = own.title;
	tile.querySelector("small").textContent = "Toca para cambiarla";
	tell(`Suena «${own.title}». Solo está abierta aquí, en tu navegador.`);
}

const toggle = () => (audio.paused ? play() : audio.pause());
for (const b of all("[data-play]")) b.addEventListener("click", toggle);
for (const b of all("[data-song]")) b.addEventListener("click", () => (now === SONGS[b.dataset.song] ? toggle() : put(SONGS[b.dataset.song])));
for (const input of all("[data-file]")) input.addEventListener("change", () => { mine(input.files[0]); input.value = ""; });
const state = () => {
	document.documentElement.classList.toggle("playing", !audio.paused);
	for (const b of all("[data-play]")) b.setAttribute("aria-label", audio.paused ? "Reproducir" : "Pausar");
	wake();
};
audio.addEventListener("play", state);
audio.addEventListener("pause", state);

// A song dropped anywhere on the page.
let over = 0;
const files = (e) => e.dataTransfer?.types.includes("Files");
addEventListener("dragenter", (e) => { if (files(e)) { over++; document.body.classList.add("dropping"); } });
addEventListener("dragleave", (e) => { if (files(e) && --over <= 0) { over = 0; document.body.classList.remove("dropping"); } });
addEventListener("dragover", (e) => { if (files(e)) { e.preventDefault(); e.dataTransfer.dropEffect = "copy"; } });
addEventListener("drop", (e) => {
	if (!files(e)) return;
	e.preventDefault();
	over = 0;
	document.body.classList.remove("dropping");
	mine(e.dataTransfer.files[0]);
});

// ---- effects ---------------------------------------------------------------------------------
for (const b of all("[data-effect]")) b.addEventListener("click", () => {
	on[b.dataset.effect] = !on[b.dataset.effect];
	b.setAttribute("aria-checked", on[b.dataset.effect]);
	tune();
	if (on[b.dataset.effect] && audio.paused) play();
});
$("[data-speed]").addEventListener("input", (e) => {
	audio.playbackRate = audio.defaultPlaybackRate = +e.target.value;
	$("[data-speed-now]").textContent = `${e.target.value.replace(".", ",")}×`;
});

// ---- lyrics: written for this song, in time with its bars -------------------------------------
const BAR = 240 / 112;
const WORDS = [[2, "Dejé la luz encendida"], [4, "por si vuelves a pasar"], [6, "La noche viene tranquila"], [8, "y el mar no quiere hablar"], [10, "Cuento las olas despacio"], [12, "una por cada ciudad"], [14, "donde dijimos mañana"], [16, "y mañana es un lugar"], [18, "Faro encendido"], [20, "dime que sí"], [22, "todo el camino"], [24, "termina aquí"], [26, "Si la marea lo encuentra"], [28, "lo volveré a dibujar"]];
const sheet = $(".words ol");
const lines = WORDS.map(([bar, words]) => {
	const item = document.createElement("li"), button = document.createElement("button"), span = document.createElement("span");
	span.textContent = words;
	button.type = "button";
	button.append(span);
	button.addEventListener("click", () => put(SONGS.faro, bar * BAR + 0.01));
	item.append(button);
	sheet.append(item);
	return { item, span, at: bar * BAR };
});
let line = -1;
function sing() {
	const time = now === SONGS.faro ? audio.currentTime : -1, is = lines.findLastIndex((l) => time >= l.at);
	if (is !== line) {
		lines[line]?.item.removeAttribute("aria-current");
		lines.forEach((l, i) => { l.span.style.removeProperty("--sung"); l.item.classList.toggle("past", i < is); });
		lines[line = is]?.item.setAttribute("aria-current", "true");
		const to = lines[Math.max(0, is)].item;
		sheet.style.transform = `translateY(${sheet.parentElement.clientHeight * 0.36 - to.offsetTop - to.offsetHeight / 2}px)`;
	}
	if (is >= 0) lines[is].span.style.setProperty("--sung", `${Math.min(100, ((time - lines[is].at) / (BAR * 1.45)) * 100)}%`);
}

// ---- drawing: only what is on screen, and only while something moves ---------------------------
const views = new Map(all(".open").map((e) => [e, false]));
let running = 0, last = 0, skip = false;
function frame(t) {
	const seen = [...views.values()].some(Boolean), sounding = !audio.paused, idle = !sounding && !calm.matches;
	running = 0;
	if (document.hidden || (!seen && !sounding)) return;
	if (sounding || (seen && (idle || mean() > 0.02))) running = requestAnimationFrame(frame);
	// Breathing without music needs half the frames.
	skip = !sounding && !skip;
	if (skip) return;
	const dt = Math.min(0.1, (t - last) / 1000);
	last = t;
	let sound = null;
	if (sounding && analyser) {
		sound = analyser.data;
		analyser.getFloatFrequencyData(sound.spectrum);
		analyser.getByteTimeDomainData(sound.wave);
	}
	if (seen && drawable) step(dt, sound, idle);
	if (sounding) {
		if (audio.duration) bar.style.transform = `scaleX(${audio.currentTime / audio.duration})`;
		sing();
	}
}
function wake() {
	if (running) return;
	last = performance.now();
	running = requestAnimationFrame(frame);
}
// The player offers the download once the first buttons are out of sight.
new IntersectionObserver(([e]) => document.documentElement.classList.toggle("past", !e.isIntersecting)).observe($(".cta"));
const watch = new IntersectionObserver((seen) => {
	for (const e of seen) views.set(e.target, e.isIntersecting);
	wake();
});
views.forEach((_, e) => watch.observe(e));
document.addEventListener("visibilitychange", wake);
addEventListener("resize", () => { line = -2; sing(); wake(); });

for (const name in SCENES) {
	const b = document.createElement("button");
	b.type = "button";
	b.textContent = name;
	b.setAttribute("role", "radio");
	b.addEventListener("click", () => scene(name));
	picks.append(b);
}
picks.addEventListener("keydown", (e) => {
	const way = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key];
	if (!way) return;
	e.preventDefault();
	const each = [...picks.children], next = each[(each.indexOf(document.activeElement) + way + each.length) % each.length];
	next.focus();
	next.click();
});
if (drawable) scene("Horizonte");
else picks.hidden = true;
line = -2;
sing();
