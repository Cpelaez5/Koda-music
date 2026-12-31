// A list anyone with its link can open, follow and feed. It is public, so it is not sealed; that is
// why it keeps as little as possible: which songs (only YouTube's ids, the apps ask YouTube for the
// titles), who added each one and what people voted. The only words anyone can write are their name,
// and the name and description of the list, which are its owner's.

import { DurableObject } from "cloudflare:workers";

const DAY = 24 * 60 * 60 * 1000;
const LIST_FOR = 400 * DAY;
const MAX_BODY = 96 * 1024;
const MAX_IMAGE = 80 * 1024;
const MAX_SONGS = 10000;
const MAX_AT_ONCE = 50;
const PAGE = 1000;
/** What one person may do in a day. One connection may do twice as much: a family shares it. */
const ADDS = 100;
const VOTES = 500;
const MAX_MODS = 20;

const HEX64 = /^[0-9a-f]{64}$/;
const WHO = /^[0-9a-f]{16}$/;
const SONG = /^[\w-]{11}$/;
const IMAGE = /^\/9j\/[A-Za-z0-9+/]+={0,2}$/;

/** A song: here, waiting for whoever keeps the list, taken out by its author, with all its author's, or by whoever decides. */
const HERE = 0, WAITING = 1, OUT = 2, SWEPT = 3, TAKEN = 4;

/** What is wrong is refused here, without waking (or creating) the list. */
/** The picture of a list, for the page of its link: the only thing a web page may ask for. */
export async function toCover(request, env, address) {
	if (request.method !== "GET") return new Response("What?", { status: 405 });
	const ip = request.headers.get("CF-Connecting-IP") ?? "";
	if (env.LISTS_PACE && !(await env.LISTS_PACE.limit({ key: `open ${ip}` })).success) return new Response("Later", { status: 429 });
	return env.OPENS.getByName(address).fetch(new Request(request.url, { headers: { "X-Cover": "1" } }));
}

export async function toOpen(request, env, address) {
	if (request.headers.has("Origin")) return new Response("No", { status: 403 });
	if (!["GET", "POST", "PUT", "DELETE"].includes(request.method)) return new Response("What?", { status: 405 });
	const me = request.headers.get("X-Koda-Me") ?? "";
	if (!HEX64.test(me)) return new Response("Me?", { status: 400 });
	const ip = request.headers.get("CF-Connecting-IP") ?? "";
	if (env.LISTS_PACE && !(await env.LISTS_PACE.limit({ key: `open ${ip}` })).success) return new Response("Later", { status: 429 });
	// The address is the fingerprint of the owner's secret: nobody can take it, nor say that they are the owner.
	const secret = request.headers.get("X-Koda-Owner");
	const owner = secret !== null && HEX64.test(secret) && (await sha256(secret)).slice(0, 32) === address;
	if (secret !== null && !owner) return new Response("No", { status: 403 });
	if (["PUT", "DELETE"].includes(request.method) && !owner) return new Response("No", { status: 403 });
	const headers = {
		"X-Who": (await sha256(`${address} ${me}`)).slice(0, 16),
		// Never stored: only counts, in memory, what comes from one place.
		"X-From": (await sha256(`${address} ${ip}`)).slice(0, 16),
		"X-Owner": owner ? "1" : "",
	};
	let body;
	if (request.method === "POST" || request.method === "PUT") {
		if (Number(request.headers.get("Content-Length") ?? 0) > MAX_BODY) return new Response("Too big", { status: 413 });
		body = await request.text();
		if (body.length > MAX_BODY) return new Response("Too big", { status: 413 });
	}
	return env.OPENS.getByName(address).fetch(new Request(request.url, { method: request.method, headers, body }));
}

export class Open extends DurableObject {
	/** What each connection did today. */
	places = new Map();

	constructor(ctx, env) {
		super(ctx, env);
		this.sql = ctx.storage.sql;
	}

	built() {
		return this.sql.exec("SELECT 1 FROM sqlite_master WHERE name = 'facts'").toArray().length > 0;
	}

	async fetch(request) {
		if (request.headers.get("X-Cover") === "1") {
			const image = this.built() ? this.sql.exec("SELECT image FROM facts").one().image : "";
			if (!image) return new Response("None", { status: 404 });
			return new Response(Uint8Array.from(atob(image), (c) => c.charCodeAt(0)), {
				headers: { "Content-Type": "image/jpeg", "X-Content-Type-Options": "nosniff", "Content-Security-Policy": "default-src 'none'", "Cross-Origin-Resource-Policy": "cross-origin", "Cache-Control": "public, max-age=600" },
			});
		}
		const now = Date.now();
		const owner = request.headers.get("X-Owner") === "1";
		const who = request.headers.get("X-Who");
		if (!this.built()) {
			if (request.method !== "PUT") return new Response("None", { status: 404 });
			this.sql.exec(`CREATE TABLE facts (v INTEGER NOT NULL, name TEXT NOT NULL, about TEXT NOT NULL, image TEXT NOT NULL, asks INTEGER NOT NULL, owner TEXT NOT NULL, told INTEGER NOT NULL);
				CREATE TABLE songs (n INTEGER PRIMARY KEY AUTOINCREMENT, id TEXT NOT NULL UNIQUE, who TEXT NOT NULL, at INTEGER NOT NULL, state INTEGER NOT NULL, up INTEGER NOT NULL, down INTEGER NOT NULL, v INTEGER NOT NULL);
				CREATE INDEX by_v ON songs (v);
				CREATE TABLE votes (n INTEGER NOT NULL, who TEXT NOT NULL, vote INTEGER NOT NULL, PRIMARY KEY (n, who));
				CREATE TABLE people (who TEXT PRIMARY KEY, name TEXT NOT NULL, mod INTEGER NOT NULL, barred INTEGER NOT NULL, day INTEGER NOT NULL, added INTEGER NOT NULL, voted INTEGER NOT NULL, v INTEGER NOT NULL);`);
			this.sql.exec("INSERT INTO facts VALUES (0, '', '', '', 0, ?, 0)", who);
		}
		if (request.method === "DELETE") {
			await this.ctx.storage.deleteAlarm();
			await this.ctx.storage.deleteAll();
			return new Response("Gone");
		}
		await this.ctx.storage.setAlarm(now + LIST_FOR);
		if (request.method === "GET") return this.since(who, owner, new URL(request.url).searchParams);
		let asked;
		try {
			asked = JSON.parse(await request.text());
		} catch {
			return new Response("What?", { status: 400 });
		}
		if (asked === null || typeof asked !== "object" || Array.isArray(asked)) return new Response("What?", { status: 400 });
		const answer = this.ctx.storage.transactionSync(() => request.method === "PUT" ? this.named(asked) : this.act(asked, who, owner, request.headers.get("X-From"), now));
		return typeof answer === "number" ? new Response("No", { status: answer }) : Response.json(answer);
	}

	/** Each change has a number, so that everyone fetches only what is new. */
	next() {
		return this.sql.exec("UPDATE facts SET v = v + 1 RETURNING v").one().v;
	}

	named(asked) {
		const name = words(asked.name, 60);
		if (!name) return 400;
		const image = asked.image ?? this.sql.exec("SELECT image FROM facts").one().image;
		if (typeof image !== "string" || image.length > MAX_IMAGE || (image && !IMAGE.test(image))) return 400;
		const v = this.next();
		this.sql.exec("UPDATE facts SET name = ?, about = ?, image = ?, asks = ?, told = ?", name, words(asked.about, 200), image, asked.asks ? 1 : 0, v);
		return { v };
	}

	person(who) {
		return this.sql.exec("SELECT * FROM people WHERE who = ?", who).toArray()[0];
	}

	since(who, owner, query) {
		const after = Math.max(0, number(query.get("after")) ?? 0);
		const facts = this.sql.exec("SELECT * FROM facts").one();
		const me = this.person(who);
		const keeps = owner || Boolean(me?.mod);
		// Someone with a number from the future (the list was made again) starts over.
		const from = after > facts.v ? 0 : after;
		const songs = this.sql.exec("SELECT n, id, who, at, state, up, down, v FROM songs WHERE v > ? ORDER BY v LIMIT ?", from, PAGE + 1).toArray();
		const more = songs.length > PAGE;
		if (more) songs.pop();
		const upto = more ? songs[songs.length - 1].v : facts.v;
		// What waits is only seen by whoever added it and by whoever decides. For the rest, it is out.
		for (const s of songs) {
			if (s.state > OUT || (s.state === WAITING && !keeps && s.who !== who)) s.state = OUT;
			delete s.v;
		}
		const people = this.sql.exec("SELECT who, name, mod, barred FROM people WHERE v > ? AND v <= ? LIMIT 5000", from, upto).toArray();
		const mine = songs.length ? this.sql.exec("SELECT n, vote FROM votes WHERE who = ?", who).toArray() : [];
		const about = facts.told > from || from === 0 ? { name: facts.name, about: facts.about, image: facts.image, asks: Boolean(facts.asks), owner: facts.owner } : null;
		return Response.json({ v: upto, fresh: from === 0, more, me: who, role: owner ? 2 : me?.mod ? 1 : 0, barred: Boolean(me?.barred), about, songs, people, votes: mine });
	}

	/** Counts what someone does today. False: enough. */
	pace(me, from, what, count, max, now) {
		const day = Math.floor(now / DAY);
		if (this.today !== day) {
			this.today = day;
			this.places.clear();
		}
		const place = this.places.get(from) ?? { added: 0, voted: 0 };
		const before = me.day === day ? me[what] : 0;
		if (before + count > max || place[what] + count > max * 2) return false;
		place[what] += count;
		this.places.set(from, place);
		this.sql.exec("UPDATE people SET added = CASE WHEN day = ?1 THEN added ELSE 0 END, voted = CASE WHEN day = ?1 THEN voted ELSE 0 END, day = ?1 WHERE who = ?2", day, me.who);
		this.sql.exec(`UPDATE people SET ${what} = ${what} + ? WHERE who = ?`, count, me.who);
		return true;
	}

	act(asked, who, owner, from, now) {
		let me = this.person(who);
		if (me?.barred && !owner) return 403;
		const keeps = owner || Boolean(me?.mod);
		if (["add", "vote", "name"].includes(asked.do)) {
			const name = words(asked.name, 32);
			if (!me) {
				this.sql.exec("INSERT INTO people VALUES (?, ?, 0, 0, 0, 0, 0, ?)", who, name, this.next());
				me = this.person(who);
			} else if (name && name !== me.name) this.sql.exec("UPDATE people SET name = ?, v = ? WHERE who = ?", name, this.next(), who);
		}
		switch (asked.do) {
			case "name":
				return {};
			case "add": {
				const ids = asked.ids;
				if (!Array.isArray(ids) || !ids.length || ids.length > MAX_AT_ONCE || !ids.every((id) => typeof id === "string" && SONG.test(id))) return 400;
				const asks = this.sql.exec("SELECT asks FROM facts").one().asks && !keeps;
				const here = this.sql.exec("SELECT COUNT(*) AS c FROM songs").one().c;
				if (here + ids.length > MAX_SONGS) return 507;
				if (!this.pace(me, from, "added", ids.length, keeps ? ADDS * 20 : ADDS, now)) return 429;
				let added = 0;
				for (const id of new Set(ids)) {
					const old = this.sql.exec("SELECT n, state, who FROM songs WHERE id = ?", id).toArray()[0];
					// What was taken out by whoever decides only comes back through them, or through whoever took their own out.
					if (old && (old.state === HERE || old.state === WAITING || !(keeps || (old.state === OUT && old.who === who)))) continue;
					const state = asks ? WAITING : HERE;
					if (old) this.sql.exec("UPDATE songs SET state = ?, who = ?, at = ?, v = ? WHERE n = ?", state, who, now, this.next(), old.n);
					else this.sql.exec("INSERT INTO songs (id, who, at, state, up, down, v) VALUES (?, ?, ?, ?, 0, 0, ?)", id, who, now, state, this.next());
					added++;
				}
				return { added, waiting: Boolean(asks) };
			}
			case "vote": {
				const n = number(String(asked.n));
				if (![-1, 0, 1].includes(asked.vote)) return 400;
				const song = this.sql.exec("SELECT n, state FROM songs WHERE n = ?", n ?? -1).toArray()[0];
				if (!song || song.state !== HERE) return 404;
				if (!this.pace(me, from, "voted", 1, VOTES, now)) return 429;
				if (asked.vote) this.sql.exec("INSERT INTO votes VALUES (?, ?, ?) ON CONFLICT (n, who) DO UPDATE SET vote = excluded.vote", n, who, asked.vote);
				else this.sql.exec("DELETE FROM votes WHERE n = ? AND who = ?", n, who);
				this.sql.exec("UPDATE songs SET up = (SELECT COUNT(*) FROM votes WHERE n = ?1 AND vote = 1), down = (SELECT COUNT(*) FROM votes WHERE n = ?1 AND vote = -1), v = ?2 WHERE n = ?1", n, this.next());
				return {};
			}
			case "remove":
			case "allow": {
				const song = this.sql.exec("SELECT n, who, state FROM songs WHERE n = ?", number(String(asked.n)) ?? -1).toArray()[0];
				if (!song) return 404;
				const allows = asked.do === "allow";
				if (!keeps && (allows || song.who !== who)) return 403;
				// Taken out by whoever decides: its author cannot put it back.
				const state = allows ? HERE : song.who === who ? OUT : TAKEN;
				this.sql.exec("UPDATE songs SET state = ?, v = ? WHERE n = ?", state, this.next(), song.n);
				return {};
			}
			case "bar":
			case "unbar": {
				if (!keeps || !WHO.test(asked.who ?? "")) return keeps ? 400 : 403;
				const them = this.person(asked.who);
				if (!them) return 404;
				const chief = this.sql.exec("SELECT owner FROM facts").one().owner;
				if (them.who === chief || them.who === who || (them.mod && !owner)) return 403;
				const bars = asked.do === "bar";
				this.sql.exec("UPDATE people SET barred = ?, mod = 0, v = ? WHERE who = ?", bars ? 1 : 0, this.next(), them.who);
				// Everything they added goes with them, and comes back if it was a mistake.
				// Each with its own number: a page never ends in the middle of one.
				for (const { n } of this.sql.exec("SELECT n FROM songs WHERE who = ? AND state IN (?, ?)", them.who, bars ? HERE : SWEPT, bars ? WAITING : SWEPT).toArray()) {
					this.sql.exec("UPDATE songs SET state = ?, v = ? WHERE n = ?", bars ? SWEPT : HERE, this.next(), n);
				}
				// Their votes no longer count.
				if (bars) {
					const voted = this.sql.exec("SELECT n FROM votes WHERE who = ?", them.who).toArray();
					this.sql.exec("DELETE FROM votes WHERE who = ?", them.who);
					for (const { n } of voted) this.sql.exec("UPDATE songs SET up = (SELECT COUNT(*) FROM votes WHERE n = ?1 AND vote = 1), down = (SELECT COUNT(*) FROM votes WHERE n = ?1 AND vote = -1), v = ?2 WHERE n = ?1", n, this.next());
				}
				return {};
			}
			case "mod": {
				if (!owner) return 403;
				const them = WHO.test(asked.who ?? "") && this.person(asked.who);
				if (!them || them.barred) return 404;
				if (asked.on && this.sql.exec("SELECT COUNT(*) AS c FROM people WHERE mod = 1").one().c >= MAX_MODS) return 507;
				this.sql.exec("UPDATE people SET mod = ?, v = ? WHERE who = ?", asked.on ? 1 : 0, this.next(), them.who);
				return {};
			}
			default:
				return 400;
		}
	}

	async alarm() {
		await this.ctx.storage.deleteAll();
	}
}

/** One line, without marks that change how the rest of the screen reads. */
function words(text, max) {
	if (typeof text !== "string") return "";
	return [...text.replace(/[\p{C}\p{Zl}\p{Zp}]/gu, " ").replace(/\s+/g, " ").trim()].slice(0, max).join("").trim();
}

function number(text) {
	return /^\d{1,15}$/.test(text ?? "") ? Number(text) : null;
}

async function sha256(text) {
	const hash = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text));
	return [...new Uint8Array(hash)].map((b) => b.toString(16).padStart(2, "0")).join("");
}
