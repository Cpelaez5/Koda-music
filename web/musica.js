// What is shared is after the "#", which the browser does not send to any server.
const [first, ...rest] = location.hash.slice(1).split("&");
const $ = (id) => document.getElementById(id);

/** A name in the link. Anyone can write one, so it is only ever shown as plain text. */
function named(key) {
	const part = rest.find((p) => p.startsWith(`${key}=`))?.slice(2) ?? "";
	if (!/^[\w-]{1,480}$/.test(part)) return "";
	try {
		const bytes = Uint8Array.from(atob(part.replace(/-/g, "+").replace(/_/g, "/")), (c) => c.charCodeAt(0));
		const name = new TextDecoder("utf-8", { fatal: true }).decode(bytes);
		return [...name.replace(/[\p{C}]/gu, "")].slice(0, 80).join("").trim();
	} catch {
		return "";
	}
}

/** Its page in YouTube Music, and what it is. Null when the link is cut or made up. */
function shared() {
	const [key, id = ""] = [first.slice(0, 1), first.slice(2)];
	if (first[1] !== "=" || !/^[\w-]+$/.test(id)) return null;
	const music = "https://music.youtube.com";
	if (key === "s") {
		const count = id.length / 11;
		if (!Number.isInteger(count) || count > 100) return null;
		if (count === 1) return { url: `${music}/watch?v=${id}`, text: "Te comparten una canción." };
		// YouTube makes a list on the spot, of fifty at most.
		return { url: `https://www.youtube.com/watch_videos?video_ids=${id.match(/.{11}/g).slice(0, 50).join(",")}`, text: `Te comparten una lista de ${count} canciones.`, label: count > 50 ? "Oír las 50 primeras en YouTube" : "Abrir en YouTube" };
	}
	if (id.length > 120) return null;
	if (key === "d") return { url: `${music}/browse/${id}`, text: "Te comparten un álbum." };
	if (key === "r") return { url: `${music}/channel/${id}`, text: "Te comparten un artista." };
	if (key === "l") return { url: `${music}/playlist?list=${id}`, text: "Te comparten una lista." };
	return null;
}

const it = shared();
if (it) {
	const [title, by] = [named("t"), named("a")];
	const link = `musica#${[first, ...rest.filter((p) => /^[ta]=[\w-]{1,480}$/.test(p))].join("&")}`;
	if (title) $("title").textContent = title;
	$("text").textContent = by ? `De ${by}. ${it.text}` : it.text;
	$("open").href = `koda://${link}`;
	$("other").href = it.url;
	if (it.label) $("other").textContent = it.label;
	$("open").hidden = $("other").hidden = false;
	// Still here a moment later: it did not open. How to go on shows by itself.
	$("open").addEventListener("click", () => {
		setTimeout(() => { if (document.visibilityState === "visible" && document.hasFocus()) $("help").open = true; }, 2500);
	});
	$("copy").addEventListener("click", async () => {
		try {
			await navigator.clipboard.writeText(`koda-${link}`);
			$("copy").textContent = "Copiado. Pégalo en el buscador de Koda";
		} catch {
			prompt("Copia el enlace:", `koda-${link}`);
		}
	});
} else {
	$("title").textContent = "Este enlace no está completo";
	$("text").textContent = "Le falta una parte. Pide que te lo manden otra vez.";
	$("help").hidden = true;
}
addEventListener("hashchange", () => location.reload());
