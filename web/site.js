// The versions come from GitHub, so the page never goes out of date. Everything works without it.
const el = (tag, text) => Object.assign(document.createElement(tag), text === undefined ? {} : { textContent: text });

function notes(markdown) {
	const box = el("div");
	box.className = "notes";
	let list;
	for (const line of markdown.split(/\r?\n/)) {
		const plain = line.replace(/[*`]/g, "").trim();
		if (/^## Descargas/.test(plain) || /^Full Changelog/.test(plain)) break;
		if (/^#+ /.test(plain)) { box.append(el("h4", plain.replace(/^#+ /, ""))); list = null; }
		else if (/^- /.test(plain)) { if (!list) box.append((list = el("ul"))); list.append(el("li", plain.slice(2))); }
		else if (plain) { box.append(el("p", plain)); list = null; }
	}
	return box;
}

const day = new Intl.DateTimeFormat("es", { dateStyle: "long" });
fetch("https://api.github.com/repos/Cpelaez5/Koda-music/releases?per_page=6")
	.then((r) => (r.ok ? r.json() : Promise.reject()))
	.then((all) => {
		const versions = all.filter((v) => !v.draft && !v.prerelease);
		if (!versions.length) return;
		const file = (end) => versions[0].assets.find((a) => a.name.endsWith(end));
		for (const [kind, end] of [["windows", "windows-x64-portable.zip"], ["android", ".apk"]]) {
			const asset = file(end);
			if (asset) for (const a of document.querySelectorAll(`[data-get=${kind}]`)) a.href = asset.browser_download_url;
		}
		document.getElementById("version").textContent = `Versión ${versions[0].tag_name.replace(/^v/, "")}. Windows 10 y 11 de 64 bits, Android 8 o posterior.`;
		document.getElementById("log").replaceChildren(...versions.map((v, i) => {
			const item = el("details"), head = el("summary", `Koda ${v.tag_name.replace(/^v/, "")}`);
			const time = el("time", day.format(new Date(v.published_at)));
			time.dateTime = v.published_at;
			head.append(time);
			item.open = i === 0;
			item.append(head, notes(v.body ?? ""));
			return item;
		}), Object.assign(el("p"), { className: "small more", innerHTML: '<a href="https://github.com/Cpelaez5/Koda-music/releases">Todas las versiones</a>' }));
	})
	.then(() => globalThis.ScrollTrigger?.refresh())
	.catch(() => {});
