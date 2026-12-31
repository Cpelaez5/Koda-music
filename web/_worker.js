// Cloudflare Pages always answers with the whole file. Players ask for pieces: without them a video
// cannot be moved forward, and Safari does not play it at all. _routes.json sends only media here.
export function piece(header, size) {
	const m = /^bytes=(\d*)-(\d*)$/.exec(header ?? "");
	if (!m || (!m[1] && !m[2])) return null; // not one simple range: the whole file is a valid answer
	const from = m[1] ? +m[1] : Math.max(0, size - m[2]);
	const to = m[1] && m[2] ? Math.min(+m[2], size - 1) : size - 1;
	if (m[1] && m[2] && +m[2] < +m[1]) return null;
	return from < size && (m[1] || +m[2] > 0) ? { from, to } : "outside";
}

export default {
	async fetch(request, env) {
		const answer = await env.ASSETS.fetch(request);
		if (answer.status !== 200) return answer;
		const headers = new Headers(answer.headers);
		headers.set("Accept-Ranges", "bytes");
		const range = request.headers.get("Range"), same = request.headers.get("If-Range");
		if (request.method !== "GET" || !range || (same && same !== headers.get("ETag"))) return new Response(answer.body, { headers });
		const all = await answer.arrayBuffer(), part = piece(range, all.byteLength);
		if (!part) return new Response(all, { headers });
		if (part === "outside") {
			headers.set("Content-Range", `bytes */${all.byteLength}`);
			headers.delete("Content-Length");
			return new Response(null, { status: 416, headers });
		}
		headers.set("Content-Range", `bytes ${part.from}-${part.to}/${all.byteLength}`);
		headers.set("Content-Length", part.to - part.from + 1);
		return new Response(all.slice(part.from, part.to + 1), { status: 206, headers });
	},
};
