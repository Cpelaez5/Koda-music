// What the invitation opens with and who sends it are after the "#", which the browser does not send to any server.
const [code, ...rest] = location.hash.slice(1).split("&");
const $ = (id) => document.getElementById(id);

/** The name in the link. Anyone can write one, so it is only ever shown as plain text. */
function inviter() {
	const part = rest.find((p) => p.startsWith("n="))?.slice(2) ?? "";
	if (!/^[\w-]{1,200}$/.test(part)) return "";
	try {
		const bytes = Uint8Array.from(atob(part.replace(/-/g, "+").replace(/_/g, "/")), (c) => c.charCodeAt(0));
		const name = new TextDecoder("utf-8", { fatal: true }).decode(bytes);
		return [...name.replace(/[\p{C}]/gu, "")].slice(0, 32).join("").trim();
	} catch {
		return "";
	}
}

if (/^[\w-]{86}$/.test(code)) {
	const name = inviter();
	const link = `amigo#${[code, ...rest.filter((p) => /^n=[\w-]{1,200}$/.test(p))].join("&")}`;
	if (name) {
		$("title").textContent = `${name} te invita a ser amigos en Koda`;
		$("face").textContent = [...name][0].toUpperCase();
		$("face").hidden = false;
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
