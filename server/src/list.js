// A list that several friends edit, each when they want. The apps seal every change with a key that
// is only in the invitation, so this only puts them in order: everyone applies the same changes in
// the same order and ends up with the same list. Now and then an app leaves the whole list, sealed
// too, so that nobody has to go through every change since the beginning.

import { DurableObject } from "cloudflare:workers";

const MAX_CHANGE = 64 * 1024;
/** Sealed and in base64. A row holds up to 2 MB. */
const MAX_WHOLE = 1536 * 1024;
const PAGE = 1024 * 1024;
const DAY = 24 * 60 * 60 * 1000;
const MAX_A_DAY = 2000;
/** Changes that no whole list covers yet. More are refused until an app leaves one. */
const MAX_LOOSE = 5000;
const LIST_FOR = 400 * DAY;

const HEX64 = /^[0-9a-f]{64}$/;
const BASE64 = /^[A-Za-z0-9+/]+={0,2}$/;

/** What is wrong is refused here, without waking (or creating) the list. */
export async function toList(request, env, address) {
	const no = new Response("No", { status: 403 });
	if (request.headers.has("Origin")) return no;
	if (!["GET", "POST", "PUT", "DELETE"].includes(request.method)) return new Response("What?", { status: 405 });
	const secret = request.headers.get("X-Koda-List") ?? "";
	if (!HEX64.test(secret) || (await sha256(secret)) !== address) return no;
	const who = request.headers.get("CF-Connecting-IP") ?? "";
	if (env.LISTS_PACE && !(await env.LISTS_PACE.limit({ key: who })).success) return new Response("Later", { status: 429 });

	const headers = {};
	const owner = request.headers.get("X-Koda-Owner");
	if (owner !== null) {
		if (!HEX64.test(owner)) return new Response("Owner?", { status: 400 });
		headers["X-Koda-Owner"] = await sha256(owner);
	}
	let body;
	if (request.method === "POST" || request.method === "PUT") {
		const max = request.method === "PUT" ? MAX_WHOLE : MAX_CHANGE;
		if (Number(request.headers.get("Content-Length") ?? 0) > max) return new Response("Too big", { status: 413 });
		body = await request.text();
		if (body.length > max) return new Response("Too big", { status: 413 });
		if (!BASE64.test(body)) return new Response("What?", { status: 400 });
	}
	if (request.method === "POST") {
		const once = request.headers.get("X-Koda-Once") ?? "";
		if (!/^[0-9a-f]{32}$/.test(once)) return new Response("Once?", { status: 400 });
		headers["X-Koda-Once"] = once;
	}
	return env.LISTS.getByName(address).fetch(new Request(request.url, { method: request.method, headers, body }));
}

export class List extends DurableObject {
	constructor(ctx, env) {
		super(ctx, env);
		this.sql = ctx.storage.sql;
	}

	built() {
		return this.sql.exec("SELECT 1 FROM sqlite_master WHERE name = 'changes'").toArray().length > 0;
	}

	async fetch(request) {
		const owner = request.headers.get("X-Koda-Owner");
		const now = Date.now();
		if (!this.built()) {
			// Only whoever makes the list, with its first whole, opens it.
			if (request.method !== "PUT" || !owner) return new Response("None", { status: 404 });
			const text = await request.text();
			this.ctx.storage.transactionSync(() => {
				this.sql.exec(`CREATE TABLE changes (n INTEGER PRIMARY KEY AUTOINCREMENT, once TEXT NOT NULL UNIQUE, d TEXT NOT NULL);
					CREATE TABLE wholes (n INTEGER PRIMARY KEY, d TEXT NOT NULL);
					CREATE TABLE facts (owner TEXT NOT NULL, day INTEGER NOT NULL, sent INTEGER NOT NULL);`);
				this.sql.exec("INSERT INTO facts VALUES (?, 0, 0)", owner);
				this.sql.exec("INSERT INTO wholes VALUES (0, ?)", text);
			});
			await this.ctx.storage.setAlarm(now + LIST_FOR);
			return Response.json({ last: 0 });
		}
		const facts = this.sql.exec("SELECT * FROM facts").one();
		if (request.method === "DELETE") {
			if (owner !== facts.owner) return new Response("No", { status: 403 });
			await this.ctx.storage.deleteAlarm();
			await this.ctx.storage.deleteAll();
			return new Response("Gone");
		}
		const query = new URL(request.url).searchParams;
		if (request.method === "GET") {
			await this.ctx.storage.setAlarm(now + LIST_FOR);
			return this.since(number(query.get("after")));
		}
		const text = await request.text();
		if (request.method === "PUT") return this.whole(number(query.get("upto")), text);
		return this.change(request.headers.get("X-Koda-Once"), text, facts, now);
	}

	last() {
		return this.sql.exec("SELECT MAX(COALESCE((SELECT MAX(n) FROM changes), 0), (SELECT MAX(n) FROM wholes)) AS n").one().n;
	}

	/** What came after `after`. When that is no longer here (or it is the first time), the last whole
	 * list and what came after it. `more`: it did not fit, ask again from the last one. */
	since(after) {
		const whole = this.sql.exec("SELECT n, d FROM wholes ORDER BY n DESC LIMIT 1").one();
		const last = this.last();
		const first = this.sql.exec("SELECT MIN(n) AS n FROM changes").one().n;
		const kept = after !== null && after <= last && (after === last || (first !== null && first <= after + 1));
		const from = kept ? after : whole.n;
		const changes = [];
		let size = 0;
		let more = false;
		for (const c of this.sql.exec("SELECT n, d FROM changes WHERE n > ? ORDER BY n", from)) {
			size += c.d.length;
			if (changes.length && size > PAGE) {
				more = true;
				break;
			}
			changes.push(c);
		}
		return Response.json({ last, more, whole: kept ? null : whole, changes });
	}

	async change(once, text, facts, now) {
		// The same change sent again, because its answer was lost on the way.
		const again = this.sql.exec("SELECT n FROM changes WHERE once = ?", once).toArray()[0];
		if (again) return Response.json({ n: again.n });
		const day = Math.floor(now / DAY);
		const sent = facts.day === day ? facts.sent + 1 : 1;
		const loose = this.sql.exec("SELECT COUNT(*) AS c FROM changes WHERE n > (SELECT MAX(n) FROM wholes)").one().c;
		if (sent > MAX_A_DAY || loose >= MAX_LOOSE) return new Response("Later", { status: 429 });
		const n = this.ctx.storage.transactionSync(() => {
			this.sql.exec("UPDATE facts SET day = ?, sent = ?", day, sent);
			return this.sql.exec("INSERT INTO changes (once, d) VALUES (?, ?) RETURNING n", once, text).one().n;
		});
		await this.ctx.storage.setAlarm(now + LIST_FOR);
		return Response.json({ n });
	}

	/** The one before and the changes since it stay: a wrong whole list can still be put right. */
	whole(upto, text) {
		const before = this.sql.exec("SELECT MAX(n) AS n FROM wholes").one().n;
		if (upto === null || upto <= before || upto > this.last()) return new Response("Old", { status: 409 });
		this.ctx.storage.transactionSync(() => {
			this.sql.exec("INSERT INTO wholes VALUES (?, ?)", upto, text);
			this.sql.exec("DELETE FROM wholes WHERE n < ?", before);
			this.sql.exec("DELETE FROM changes WHERE n <= ?", before);
		});
		return Response.json({ last: this.last() });
	}

	async alarm() {
		await this.ctx.storage.deleteAll();
	}
}

function number(text) {
	return /^\d{1,15}$/.test(text ?? "") ? Number(text) : null;
}

async function sha256(text) {
	const hash = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text));
	return [...new Uint8Array(hash)].map((b) => b.toString(16).padStart(2, "0")).join("");
}
