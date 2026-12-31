// What the invitation opens with and who sends it are after the "#", which the browser does not send to any server.
const [code, ...rest] = location.hash.slice(1).split("&");
const $ = (id) => document.getElementById(id);

if (/^[\w-]{43}$/.test(code)) {
	const [name, title] = [koda.text("n", 32), koda.text("t", 60)];
	koda.kind("users", "Lista compartida");
	koda.cover();
	const link = `lista#${[code, ...rest.filter((p) => /^n=[\w-]{1,200}$/.test(p))].join("&")}`;
	if (name) {
		$("title").textContent = `${name} te invita a una lista en Koda`;
		$("face").textContent = [...name][0].toUpperCase();
		$("face").hidden = false;
	}
	if (title) {
		$("title").textContent = title;
		if (name) $("text").textContent = `${name} te invita a esta lista. ${$("text").textContent}`;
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
