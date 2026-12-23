// The key of the room is after the "#", which the browser does not send to any server.
const code = location.hash.slice(1);
const $ = (id) => document.getElementById(id);
if (/^[\w-]{20,64}$/.test(code)) {
	if (/Android/i.test(navigator.userAgent)) {
		$("open").href = `koda://jam#${code}`;
		$("open").hidden = false;
		$("copy").classList.remove("main");
	}
	$("copy").addEventListener("click", async () => {
		try {
			await navigator.clipboard.writeText(`koda-jam#${code}`);
			$("copy").textContent = "Copiada. Pégala en el buscador de Koda";
		} catch {
			prompt("Copia la invitación:", `koda-jam#${code}`);
		}
	});
} else {
	$("title").textContent = "Esta invitación no está completa";
	$("text").textContent = "Le falta una parte del enlace. Pide a quien te invitó que la mande otra vez.";
	$("copy").hidden = true;
}
