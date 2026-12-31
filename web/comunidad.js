// Which list it is comes after the "#", which the browser does not send to any server.
const [address, ...rest] = location.hash.slice(1).split("&");
const $ = (id) => document.getElementById(id);

if (/^[0-9a-f]{32}$/.test(address)) {
	const name = koda.text("t", 60);
	koda.kind("globe", "Lista de la comunidad");
	// These lists are public: their own picture, if they have one, is on Koda's server.
	koda.cover(`https://koda-relay.koda-music.workers.dev/open/${address}/cover`);
	if (name) $("title").textContent = name;
	$("open").href = `koda://comunidad#${address}`;
	$("open").hidden = false;
	// Still here a moment later: it did not open. How to go on shows by itself.
	$("open").addEventListener("click", () => {
		setTimeout(() => { if (document.visibilityState === "visible" && document.hasFocus()) $("help").open = true; }, 2500);
	});
	$("copy").addEventListener("click", async () => {
		try {
			await navigator.clipboard.writeText(`koda-comunidad#${address}`);
			$("copy").textContent = "Copiado. Pégalo en el buscador de Koda";
		} catch {
			prompt("Copia el enlace:", `koda-comunidad#${address}`);
		}
	});
} else {
	$("title").textContent = "Este enlace no está completo";
	$("text").textContent = "Le falta una parte. Pide que te lo manden otra vez.";
	$("help").hidden = true;
}
addEventListener("hashchange", () => location.reload());
