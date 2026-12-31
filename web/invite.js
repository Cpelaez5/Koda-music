// What every page of a link shares: reading its parts, its cover and the icon that says what it is.
// All of it comes after the "#", which the browser does not send to any server. Anyone can write a
// link, so names are only ever shown as plain text and pictures come from three known places.
window.koda = (() => {
	const parts = location.hash.slice(1).split("&");
	const $ = (id) => document.getElementById(id);
	const raw = (key) => parts.slice(1).find((p) => p.startsWith(`${key}=`))?.slice(key.length + 1) ?? "";

	function text(key, max) {
		const part = raw(key);
		if (!/^[\w-]{1,480}$/.test(part)) return "";
		try {
			const bytes = Uint8Array.from(atob(part.replace(/-/g, "+").replace(/_/g, "/")), (c) => c.charCodeAt(0));
			const name = new TextDecoder("utf-8", { fatal: true }).decode(bytes);
			return [...name.replace(/[\p{C}]/gu, "")].slice(0, max).join("").trim();
		} catch {
			return "";
		}
	}

	/** Its icon and its name, together: `icon` is one of /icons. */
	function kind(icon, name) {
		$("kind").firstElementChild.style.setProperty("--icon", `url(/icons/${icon}.svg)`);
		$("kind").lastElementChild.textContent = name;
		$("kind").hidden = false;
	}

	/** The first of these pictures that loads. Without any, the page stays as it was. */
	function cover(first, song) {
		const id = song ?? raw("c");
		const art = raw("g");
		const from = [first];
		if (/^[\w-]{20,300}$/.test(art)) from.push(`https://lh3.googleusercontent.com/${art}=w500-h500-l90-rj`);
		// The big one is not there for every video.
		if (/^[\w-]{11}$/.test(id)) from.push(`https://i.ytimg.com/vi/${id}/hq720.jpg`, `https://i.ytimg.com/vi/${id}/mqdefault.jpg`);
		const left = from.filter(Boolean);
		const [image, who] = [$("cover"), $("cover").parentElement];
		const next = () => {
			const url = left.shift();
			who.classList.toggle("has-cover", Boolean(url));
			image.hidden = !url;
			if (url) image.src = url;
		};
		image.addEventListener("error", next);
		// Where YouTube has no picture it answers with a grey one, 120 pixels wide.
		image.addEventListener("load", () => (image.naturalWidth <= 120 ? next() : image.classList.add("in")));
		next();
	}

	return { text, kind, cover, raw };
})();
