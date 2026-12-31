// One screen for all the videos. Phones get the vertical cut. Without this file the links still open each video.
const film = document.querySelector(".film"), screen_ = film.querySelector("video"), song = document.querySelector("audio");
const rows = [...document.querySelectorAll("[data-video]")], small = matchMedia("(max-width:860px)");

const file = (name, kind) => `/video/${name}${small.matches ? "-v" : ""}.${kind}`;
// Until it starts, only the still and the big button; the browser's own bar would cover them.
screen_.controls = false;
screen_.poster = file("presentacion", "webp");

function show(name) {
	const row = rows.find((r) => r.dataset.video === name);
	for (const r of rows) r.toggleAttribute("aria-current", false);
	row.setAttribute("aria-current", "true");
	screen_.setAttribute("aria-label", row.querySelector("b").textContent);
	screen_.poster = file(name, "webp");
	screen_.src = file(name, "mp4");
	start();
}
function start() {
	screen_.controls = true;
	screen_.play().catch(() => {}); // a refused start leaves the controls in sight
}

film.querySelector("button").addEventListener("click", start);
for (const row of rows) row.addEventListener("click", (e) => {
	if (e.ctrlKey || e.metaKey || e.shiftKey) return;
	e.preventDefault();
	show(row.dataset.video);
	const { top, bottom } = film.getBoundingClientRect();
	if (top < 0 || bottom > innerHeight) film.scrollIntoView({ block: "center" });
});
for (const link of document.querySelectorAll("[data-watch]")) link.addEventListener("click", () => show(link.dataset.watch));

// The page plays music too: only one of the two sounds at a time.
screen_.addEventListener("play", () => { film.classList.add("on"); song.pause(); watching(true); });
song.addEventListener("play", () => screen_.pause());
// The page's own player would sit on the controls of the video.
const watching = (yes) => document.documentElement.classList.toggle("watching", yes);
for (const end of ["pause", "ended"]) screen_.addEventListener(end, () => watching(false));
