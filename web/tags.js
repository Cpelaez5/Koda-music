// What a visitor's own song says about itself: title, artist and cover. Read here, in the browser.
// Sizes inside a file are never trusted: everything stays within what was read.
const MOST = 12 << 20;
const text = (bytes, code = "utf-8") => new TextDecoder(code).decode(bytes).replace(/\0+/g, " ").trim();
const image = (bytes) => {
	const kind = bytes[0] === 0xff && bytes[1] === 0xd8 ? "image/jpeg" : bytes[0] === 0x89 && bytes[1] === 0x50 ? "image/png" : text(bytes.subarray(8, 12)) === "WEBP" ? "image/webp" : "";
	return kind && new Blob([bytes], { type: kind });
};

function id3(b, view, found) {
	const four = (i) => (b[i] & 127) << 21 | (b[i + 1] & 127) << 14 | (b[i + 2] & 127) << 7 | b[i + 3] & 127;
	const version = b[3], end = Math.min(b.length, 10 + four(6));
	if (version < 3) return;
	for (let at = 10; at + 10 < end;) {
		const name = text(b.subarray(at, at + 4)), size = version === 4 ? four(at + 4) : view.getUint32(at + 4);
		const body = b.subarray(at + 10, Math.min(end, at + 10 + size));
		if (!/^[A-Z0-9]{4}$/.test(name) || size < 1) break;
		if (name === "TIT2" || name === "TPE1") found[name === "TIT2" ? "title" : "artist"] = text(body.subarray(1), ["windows-1252", "utf-16", "utf-16be", "utf-8"][body[0]]);
		if (name === "APIC" && !found.cover) for (let i = 1; i < Math.min(body.length - 4, 600); i++) {
			const start = body.subarray(i);
			if (start[0] === 0xff && start[1] === 0xd8 && start[2] === 0xff || start[0] === 0x89 && start[1] === 0x50 && start[2] === 0x4e) { found.cover = image(start); break; }
		}
		at += 10 + size;
	}
}

function flac(b, view, found) {
	for (let at = 4, last = false; !last && at + 4 < b.length;) {
		const kind = b[at] & 127, size = view.getUint32(at) & 0xffffff, body = b.subarray(at + 4, at + 4 + size), v = new DataView(body.buffer, body.byteOffset, body.length);
		last = b[at] > 127;
		if (kind === 4) {
			let i = 4 + v.getUint32(0, true);
			for (let n = Math.min(200, v.getUint32(i, true)), k = 0; k < n && i + 8 < body.length; k++) {
				const long = v.getUint32(i += 4, true), [key, ...rest] = text(body.subarray(i + 4, i + 4 + long)).split("=");
				i += long;
				if (/^(title|artist)$/i.test(key)) found[key.toLowerCase()] = rest.join("=");
			}
		} else if (kind === 6 && !found.cover) {
			let i = 8 + v.getUint32(4);
			i += 4 + v.getUint32(i) + 16;
			found.cover = image(body.subarray(i + 4, i + 4 + v.getUint32(i)));
		}
		at += 4 + size;
	}
}

function mp4(b, view, found, from = 0, to = b.length, parent = "") {
	for (let at = from; at + 8 <= to;) {
		const size = view.getUint32(at), name = text(b.subarray(at + 4, at + 8), "windows-1252"), end = Math.min(to, at + size);
		if (size < 8) break;
		if (["moov", "udta", "meta", "ilst", "covr", "©nam", "©ART"].includes(name)) mp4(b, view, found, at + (name === "meta" ? 12 : 8), end, name);
		else if (name === "data") {
			const body = b.subarray(at + 16, end);
			if (parent === "covr") found.cover ||= image(body);
			else found[parent === "©nam" ? "title" : "artist"] = text(body);
		}
		at += size;
	}
}

export async function read(file) {
	const found = { title: file.name.replace(/\.[^.]+$/, ""), artist: "Tu canción", cover: null };
	try {
		const b = new Uint8Array(await file.slice(0, MOST).arrayBuffer()), view = new DataView(b.buffer), start = text(b.subarray(0, 4));
		if (start.startsWith("ID3")) id3(b, view, found);
		else if (start === "fLaC") flac(b, view, found);
		else if (text(b.subarray(4, 8)) === "ftyp") mp4(b, view, found);
	} catch { /* A broken tag: the file's name is enough. */ }
	return { title: found.title.slice(0, 120), artist: found.artist.slice(0, 120), cover: found.cover };
}

/// The three liveliest colours of a cover, as light as Koda needs them over its dark surfaces.
export async function colours(cover) {
	const small = new OffscreenCanvas(32, 32).getContext("2d");
	small.drawImage(await createImageBitmap(cover), 0, 0, 32, 32);
	const { data } = small.getImageData(0, 0, 32, 32), hues = Array.from({ length: 12 }, () => [0, 0, 0, 0]);
	for (let i = 0; i < data.length; i += 4) {
		const [r, g, b] = [data[i] / 255, data[i + 1] / 255, data[i + 2] / 255], top = Math.max(r, g, b), span = top - Math.min(r, g, b);
		if (span < 0.12) continue;
		const h = (top === r ? (g - b) / span + 6 : top === g ? (b - r) / span + 2 : (r - g) / span + 4) % 6, w = span * top, slot = hues[Math.floor(h * 2) % 12];
		slot[0] += w; slot[1] += h * 60 * w; slot[2] += (span / top) * w;
	}
	const best = hues.filter((s) => s[0] > 1).sort((a, b) => b[0] - a[0]).slice(0, 3).map((s) => [s[1] / s[0], Math.min(0.9, Math.max(0.5, s[2] / s[0]))]);
	if (!best.length) return null;
	while (best.length < 3) best.push([(best[0][0] + 40 * best.length) % 360, best[0][1]]);
	return best.map(([h, s]) => {
		const l = 0.68, a = s * Math.min(l, 1 - l), f = (n) => l - a * Math.max(-1, Math.min((n + h / 30) % 12 - 3, 9 - (n + h / 30) % 12, 1));
		return [f(0), f(8), f(4)];
	});
}
