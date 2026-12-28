// The copy of a person's Koda, to have it back on another device. The app seals it with a key that
// never comes here, so this only sees a block of bytes, when it came and which device sent it.

import { DurableObject } from "cloudflare:workers";

/** Sealed and in base64. A row holds up to 2 MB, so it is kept in pieces. */
const MAX_COPY = 6 * 1024 * 1024;
const PIECE = 1024 * 1024;
const DAY = 24 * 60 * 60 * 1000;
/** The last one of each day and device, this many: a mistake today does not erase yesterday, nor does a
 * device that takes over erase what the one before left. */
const KEPT = 4;
const MAX_A_DAY = 40;
/** A copy nobody renews nor reads is erased after this long. */
const COPY_FOR = 400 * DAY;

const HEX64 = /^[0-9a-f]{64}$/;
const BASE64 = /^[A-Za-z0-9+/]+={0,2}$/;

/** What is wrong is refused here, without waking (or creating) the copy. */
export async function toCopy(request, env, address) {
	if (request.headers.has("Origin")) return new Response("No", { status: 403 });
	if (!["GET", "PUT", "DELETE"].includes(request.method)) return new Response("What?", { status: 405 });
	const secret = request.headers.get("X-Koda-Copy") ?? "";
	// The address is the fingerprint of the secret: only its owner can read, write or erase.
	if (!HEX64.test(secret) || (await sha256(secret)) !== address) return new Response("No", { status: 403 });
	// Only to count, and it is not kept.
	const who = request.headers.get("CF-Connecting-IP") ?? "";
	if (env.COPIES_PACE && !(await env.COPIES_PACE.limit({ key: who })).success) return new Response("Later", { status: 429 });

	const headers = {};
	let body;
	if (request.method === "PUT") {
		const device = request.headers.get("X-Koda-Device") ?? "";
		if (!/^[0-9a-f]{16}$/.test(device)) return new Response("Device?", { status: 400 });
		if (Number(request.headers.get("Content-Length") ?? 0) > MAX_COPY) return new Response("Too big", { status: 413 });
		body = await request.text();
		if (body.length > MAX_COPY) return new Response("Too big", { status: 413 });
		if (!BASE64.test(body)) return new Response("What?", { status: 400 });
		headers["X-Koda-Device"] = device;
		headers["X-Koda-Take"] = request.headers.get("X-Koda-Take") === "1" ? "1" : "0";
	}
	return env.COPIES.getByName(address).fetch(new Request(request.url, { method: request.method, headers, body }));
}

export class Copy extends DurableObject {
	constructor(ctx, env) {
		super(ctx, env);
		this.sql = ctx.storage.sql;
	}

	/** Only once there is something to keep: asking for a copy that does not exist leaves nothing behind. */
	build() {
		this.sql.exec("CREATE TABLE IF NOT EXISTS copies (n INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL, device TEXT NOT NULL)");
		this.sql.exec("CREATE TABLE IF NOT EXISTS pieces (n INTEGER NOT NULL, i INTEGER NOT NULL, d TEXT NOT NULL, PRIMARY KEY (n, i))");
	}

	built() {
		return this.sql.exec("SELECT 1 FROM sqlite_master WHERE name = 'copies'").toArray().length > 0;
	}

	async fetch(request) {
		if (request.method === "PUT") return this.keep(request);
		if (request.method === "DELETE") {
			await this.ctx.storage.deleteAlarm();
			await this.ctx.storage.deleteAll();
			return new Response("Gone");
		}
		const copies = this.built() ? this.sql.exec("SELECT n, at, device FROM copies ORDER BY n DESC").toArray() : [];
		if (!copies.length) return new Response("None", { status: 404 });
		await this.ctx.storage.setAlarm(Date.now() + COPY_FOR);
		const which = new URL(request.url).searchParams.get("n");
		if (which === null) return Response.json(copies);
		const copy = copies.find((c) => String(c.n) === which);
		if (!copy) return new Response("None", { status: 404 });
		const pieces = this.sql.exec("SELECT d FROM pieces WHERE n = ? ORDER BY i", copy.n).toArray();
		return new Response(pieces.map((p) => p.d).join(""));
	}

	async keep(request) {
		const device = request.headers.get("X-Koda-Device");
		const text = await request.text();
		const now = Date.now();
		const today = this.built() ? this.sql.exec("SELECT n, at, device FROM copies ORDER BY n DESC").toArray() : [];
		// One device keeps the copy. Another one has to say that it takes it over, or two would erase each other's.
		if (today.length && today[0].device !== device && request.headers.get("X-Koda-Take") !== "1") return new Response("Other", { status: 409 });
		const pace = (await this.ctx.storage.get("pace")) ?? { day: 0, times: 0 };
		const day = Math.floor(now / DAY);
		const times = pace.day === day ? pace.times + 1 : 1;
		if (times > MAX_A_DAY) return new Response("Later", { status: 429 });

		// All of it or nothing: a cut never leaves half a copy, nor takes away the one before.
		const n = this.ctx.storage.transactionSync(() => {
			this.build();
			const { n } = this.sql.exec("INSERT INTO copies (at, device) VALUES (?, ?) RETURNING n", now, device).one();
			for (let i = 0; i * PIECE < text.length; i++) this.sql.exec("INSERT INTO pieces (n, i, d) VALUES (?, ?, ?)", n, i, text.slice(i * PIECE, (i + 1) * PIECE));
			const kept = new Set();
			for (const copy of this.sql.exec("SELECT n, at, device FROM copies ORDER BY n DESC").toArray()) {
				const its = `${Math.floor(copy.at / DAY)} ${copy.device}`;
				if (kept.has(its) || kept.size >= KEPT) {
					this.sql.exec("DELETE FROM pieces WHERE n = ?", copy.n);
					this.sql.exec("DELETE FROM copies WHERE n = ?", copy.n);
				} else kept.add(its);
			}
			return n;
		});
		await this.ctx.storage.put("pace", { day, times });
		await this.ctx.storage.setAlarm(now + COPY_FOR);
		return Response.json({ n, at: now });
	}

	async alarm() {
		await this.ctx.storage.deleteAll();
	}
}

async function sha256(text) {
	const hash = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text));
	return [...new Uint8Array(hash)].map((b) => b.toString(16).padStart(2, "0")).join("");
}
