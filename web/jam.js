// The key of the room and who invites are after the "#", which the browser does not send to any server.
const [code, ...rest] = location.hash.slice(1).split("&");
const $ = (id) => document.getElementById(id);

if (/^[\w-]{20,64}$/.test(code)) {
	const name = koda.text("n", 32);
	const radio = koda.raw("r") === "1";
	const link = `jam#${[code, ...rest.filter((p) => /^(r=1|n=[\w-]{1,200})$/.test(p))].join("&")}`;
	koda.kind(radio ? "radio" : "users", radio ? "Radio" : "Escuchar juntos");
	koda.cover();
	if (name) {
		$("title").textContent = radio ? `${name} te invita a su radio` : `${name} te invita a escuchar música`;
		$("face").textContent = [...name][0].toUpperCase();
		$("face").hidden = false;
	}
	if (radio) {
		const title = koda.text("t", 60);
		if (title) $("title").textContent = title;
		else if (!name) $("title").textContent = "Te invitan a una radio";
		$("text").textContent = `${title && name ? `${name} te invita a su radio. ` : ""}Ábrela en Koda y oye lo mismo que los demás, a la vez.`;
	}
	$("open").href = `koda://${link}`;
	$("open").hidden = false;
	// Still here a moment later: it did not open. How to go on shows by itself.
	$("open").addEventListener("click", () => {
		setTimeout(() => { if (document.visibilityState === "visible" && document.hasFocus()) $("help").open = true; }, 2500);
	});
	$("copy").addEventListener("click", async () => {
		try {
			await navigator.clipboard.writeText(`koda-${link}`);
			$("copy").textContent = "Copiada. Pégala en el buscador de Koda";
		} catch {
			prompt("Copia la invitación:", `koda-${link}`);
		}
	});
} else {
	$("title").textContent = "Esta invitación no está completa";
	$("text").textContent = "Le falta una parte del enlace. Pide a quien te invitó que la mande otra vez.";
	$("help").hidden = true;
}
