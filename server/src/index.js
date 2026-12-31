// Koda's relay: passes messages between the people of a room and keeps the last state of the room
// for whoever arrives late. Everything inside a message is encrypted by the apps with a key that
// is only in the invitation link, so this server cannot read it. It also keeps a mailbox for each
// person who has friends: sealed messages wait there until they are fetched. And the copy of their
// Koda for whoever wants one (copy.js). The protocol is in
// README.md.

import { DurableObject } from "cloudflare:workers";
import { toCopy } from "./copy.js";
import { toList } from "./list.js";
import { toCover, toOpen } from "./open.js";
import { signer, wake } from "./push.js";

export { Signer } from "./push.js";
export { Copy } from "./copy.js";
export { List } from "./list.js";
export { Open } from "./open.js";

const MAX_PEOPLE = 32;
const MAX_MESSAGE = 64 * 1024;
const MAX_KEPT = 512 * 1024;
/** Messages a person may send in a burst, and how many come back every second. */
const BURST = 60;
const PER_SECOND = 5;
/** An empty room is forgotten after this long: time enough to come back from a power cut. */
const EMPTY_FOR = 6 * 60 * 60 * 1000;
/** A radio goes on by itself: whoever comes back finds it for this long. */
const RADIO_FOR = 60 * 24 * 60 * 60 * 1000;

const DAY = 24 * 60 * 60 * 1000;
/** Mail nobody fetched is erased after this long, and a device not seen for as long no longer counts. */
const MAIL_FOR = 30 * DAY;
/** A mailbox nobody opens is forgotten. The app builds it again when it comes back. */
const BOX_FOR = 180 * DAY;
const MAX_KEYS = 500;
const MAX_DEVICES = 8;
/** Waiting in a mailbox: in all, and from one friend. And what one friend may send in a day. */
const MAX_WAITING = 400;
const MAX_FROM_ONE = 60;
const MAX_A_DAY = 100;
/** A phone that was woken and has not come yet is not woken again for this long. */
const WAKE_AGAIN = 10 * 60 * 1000;

export default {
	async fetch(request, env) {
		const path = new URL(request.url).pathname;
		const box = path.match(/^\/box\/([0-9a-f]{32})$/)?.[1];
		if (box) return toBox(request, env, box);
		const copy = path.match(/^\/copy\/([0-9a-f]{64})$/)?.[1];
		if (copy) return toCopy(request, env, copy);
		const list = path.match(/^\/list\/([0-9a-f]{64})$/)?.[1];
		if (list) return toList(request, env, list);
		const open = path.match(/^\/open\/([0-9a-f]{32})$/)?.[1];
		if (open) return toOpen(request, env, open);
		const cover = path.match(/^\/open\/([0-9a-f]{32})\/cover$/)?.[1];
		if (cover) return toCover(request, env, cover);
		// The key with which the phones ask to be woken by this relay and by nobody else.
		if (path === "/push") return new Response(await signer(env).key());
		const room = path.match(/^\/room\/([0-9a-f]{64})$/)?.[1];
		if (!room) return new Response("Koda", { status: 404 });
		if (request.headers.get("Upgrade") !== "websocket") return new Response("WebSocket", { status: 426 });
		// The apps send no Origin; a web page always does. No page may use its visitors to get in.
		if (request.headers.has("Origin")) return new Response("No", { status: 403 });
		if (!/^[0-9a-f]{64}$/.test(request.headers.get("X-Koda-Me") ?? "")) return new Response("Me?", { status: 400 });
		return env.ROOMS.getByName(room).fetch(request);
	},
};

/** What is wrong is refused here, without waking (or creating) the mailbox. */
async function toBox(request, env, box) {
	if (request.headers.has("Origin")) return new Response("No", { status: 403 });
	if (request.method === "POST") {
		if (!HEX64.test(request.headers.get("X-Koda-Key") ?? "")) return new Response("Key?", { status: 400 });
		if (Number(request.headers.get("Content-Length") ?? 0) > MAX_MESSAGE) return new Response("Too big", { status: 413 });
		const text = await request.text();
		if (!text || text.length > MAX_MESSAGE || !BASE64.test(text)) return new Response("What?", { status: 400 });
		return env.BOXES.getByName(box).fetch(new Request(request.url, { method: "POST", headers: { "X-Koda-Key": request.headers.get("X-Koda-Key"), "X-Koda-Quiet": request.headers.get("X-Koda-Quiet") ?? "" }, body: text }));
	}
	if (request.headers.get("Upgrade") !== "websocket") return new Response("WebSocket", { status: 426 });
	const secret = request.headers.get("X-Koda-Box") ?? "";
	if (!HEX64.test(secret) || !/^[0-9a-f]{16}$/.test(request.headers.get("X-Koda-Device") ?? "")) return new Response("Me?", { status: 400 });
	// The address is the fingerprint of the secret: only its owner can open it.
	if ((await sha256(secret)).slice(0, 32) !== box) return new Response("No", { status: 403 });
	return env.BOXES.getByName(box).fetch(request);
}

const HEX64 = /^[0-9a-f]{64}$/;
const BASE64 = /^[A-Za-z0-9+/]+={0,2}$/;
const PHONE = /^[\w:-]{20,1024}$/;

/**
 * A person's mailbox. Each friend writes with a key of their own that the owner allowed, so taking
 * someone's key away is enough to stop them. Every device of the owner fetches the whole mail.
 */
export class Box extends DurableObject {
	allowance = new Map();

	constructor(ctx, env) {
		super(ctx, env);
		this.sql = ctx.storage.sql;
		ctx.setWebSocketAutoResponse(new WebSocketRequestResponsePair("ping", "pong"));
	}

	/** Writing to an address nobody opened must not leave anything stored. */
	exists() {
		return this.sql.exec("SELECT 1 FROM sqlite_master WHERE name = 'mail'").toArray().length > 0;
	}

	async fetch(request) {
		return request.method === "POST" ? this.post(request) : this.open(request);
	}

	async open(request) {
		if (!this.exists()) {
			this.sql.exec(`CREATE TABLE mail (n INTEGER PRIMARY KEY AUTOINCREMENT, k TEXT NOT NULL, at INTEGER NOT NULL, d TEXT NOT NULL);
				CREATE TABLE keys (k TEXT PRIMARY KEY, once INTEGER NOT NULL, gone INTEGER NOT NULL, day INTEGER NOT NULL, sent INTEGER NOT NULL);
				CREATE TABLE devices (id TEXT PRIMARY KEY, got INTEGER NOT NULL, seen INTEGER NOT NULL);`);
		}
		// Where to wake the phones that asked for it.
		this.sql.exec("CREATE TABLE IF NOT EXISTS phones (id TEXT PRIMARY KEY, token TEXT NOT NULL, at INTEGER NOT NULL)");
		const id = request.headers.get("X-Koda-Device");
		const now = Date.now();
		this.sql.exec("INSERT INTO devices VALUES (?, 0, ?) ON CONFLICT (id) DO UPDATE SET seen = excluded.seen", id, now);
		this.sql.exec("DELETE FROM devices WHERE id NOT IN (SELECT id FROM devices ORDER BY seen DESC LIMIT ?)", MAX_DEVICES);
		this.sql.exec("DELETE FROM phones WHERE id NOT IN (SELECT id FROM devices)");
		await this.ctx.storage.setAlarm(now + DAY);

		const [client, server] = Object.values(new WebSocketPair());
		for (const ws of this.ctx.getWebSockets(id)) this.drop(ws, 4000, "again");
		this.ctx.acceptWebSocket(server, [id]);
		server.serializeAttachment({ id });
		send(server, { t: "hi", now });
		const { got } = this.sql.exec("SELECT got FROM devices WHERE id = ?", id).one();
		for (const m of this.sql.exec("SELECT n, k, at, d FROM mail WHERE n > ? ORDER BY n", got)) send(server, { t: "mail", ...m });
		return new Response(null, { status: 101, webSocket: client });
	}

	async post(request) {
		const no = new Response("No", { status: 403 });
		if (!this.exists()) return no;
		const k = await sha256(request.headers.get("X-Koda-Key"));
		const key = this.sql.exec("SELECT * FROM keys WHERE k = ? AND gone = 0", k).toArray()[0];
		const now = Date.now();
		// An invitation: for one person and until a date.
		if (!key || (key.once && key.once < now)) return no;
		const day = Math.floor(now / DAY);
		const sent = key.day === day ? key.sent : 0;
		const waiting = this.sql.exec("SELECT COUNT(*) AS all_, COALESCE(SUM(k = ?), 0) AS one FROM mail", k).one();
		if (sent >= MAX_A_DAY || waiting.all_ >= MAX_WAITING || waiting.one >= MAX_FROM_ONE) return new Response("Later", { status: 429 });
		this.sql.exec("UPDATE keys SET day = ?, sent = ?, gone = ? WHERE k = ?", day, sent + 1, key.once ? 1 : 0, k);
		this.add(k, await request.text(), now);
		// A change of name or picture wakes nobody.
		if (request.headers.get("X-Koda-Quiet") !== "1") this.ctx.waitUntil(this.wake(now));
		return new Response(null, { status: 204 });
	}

	/** The phones that are not here now. */
	async wake(now) {
		if (!this.sql.exec("SELECT 1 FROM sqlite_master WHERE name = 'phones'").toArray().length) return;
		const here = new Set(this.ctx.getWebSockets().map((ws) => ws.deserializeAttachment()?.id));
		const away = this.sql
			.exec("SELECT id, token FROM phones JOIN devices USING (id) WHERE at <= seen OR at < ?", now - WAKE_AGAIN)
			.toArray()
			.filter(({ id }) => !here.has(id));
		for (const { id } of away) this.sql.exec("UPDATE phones SET at = ? WHERE id = ?", now, id);
		await Promise.all(
			away.map(async ({ id, token }) => {
				if (!(await wake(this.env, token))) this.sql.exec("DELETE FROM phones WHERE id = ? AND token = ?", id, token);
			}),
		);
	}

	add(k, d, at) {
		const { n } = this.sql.exec("INSERT INTO mail (k, at, d) VALUES (?, ?, ?) RETURNING n", k, at, d).one();
		const text = JSON.stringify({ t: "mail", n, k, at, d });
		for (const ws of this.ctx.getWebSockets()) if (ws.deserializeAttachment()?.id) send(ws, text);
	}

	async webSocketMessage(ws, text) {
		const id = ws.deserializeAttachment()?.id;
		if (!id || ws.readyState !== WebSocket.OPEN) return;
		if (typeof text !== "string" || !may(this.allowance, ws)) return this.drop(ws, 4008, "too much");
		let m;
		try {
			m = JSON.parse(text);
		} catch {
			return;
		}
		switch (m?.t) {
			// Lets keys write: pairs of the key's fingerprint and 0, or until when an invitation is
			// good. A key taken away never comes back, however late another device asks for it.
			case "allow":
				if (Array.isArray(m.k) && m.k.length <= MAX_KEYS) {
					let left = MAX_KEYS - this.sql.exec("SELECT COUNT(*) AS c FROM keys WHERE gone = 0").one().c;
					for (const [k, once] of m.k.filter(Array.isArray)) {
						if (!HEX64.test(k) || !Number.isSafeInteger(once) || once < 0) continue;
						if (left <= 0) break;
						left -= this.sql.exec("INSERT INTO keys VALUES (?, ?, 0, 0, 0) ON CONFLICT (k) DO NOTHING", k, once).rowsWritten ? 1 : 0;
					}
					send(ws, { t: "allowed" });
				}
				return;
			case "deny":
				if (HEX64.test(m.k)) {
					this.sql.exec("INSERT INTO keys VALUES (?, 0, 1, 0, 0) ON CONFLICT (k) DO UPDATE SET gone = 1", m.k);
					this.sql.exec("DELETE FROM mail WHERE k = ?", m.k);
				}
				return;
			// For the owner's other devices.
			case "note":
				if (typeof m.d === "string" && m.d.length <= MAX_MESSAGE && BASE64.test(m.d)) {
					if (this.sql.exec("SELECT COUNT(*) AS c FROM mail WHERE k = 'me'").one().c >= MAX_WAITING) {
						this.sql.exec("DELETE FROM mail WHERE n = (SELECT MIN(n) FROM mail WHERE k = 'me')");
					}
					this.add("me", m.d, Date.now());
				}
				return;
			// Where to wake this device when it is not here; empty, nowhere any more.
			case "phone":
				if (m.k === "") this.sql.exec("DELETE FROM phones WHERE id = ?", id);
				else if (typeof m.k === "string" && PHONE.test(m.k)) {
					this.sql.exec("INSERT INTO phones VALUES (?, ?, 0) ON CONFLICT (id) DO UPDATE SET token = excluded.token", id, m.k);
				}
				return;
			case "got":
				if (Number.isSafeInteger(m.n) && m.n > 0) {
					this.sql.exec("UPDATE devices SET got = MAX(got, ?), seen = ? WHERE id = ?", m.n, Date.now(), id);
					this.tidy(Date.now());
				}
		}
	}

	/** What every device has is not needed any more; nor is what is too old. */
	tidy(now) {
		const { got } = this.sql.exec("SELECT COALESCE(MIN(got), 0) AS got FROM devices WHERE seen > ?", now - MAIL_FOR).one();
		this.sql.exec("DELETE FROM mail WHERE n <= ? OR at < ?", got, now - MAIL_FOR);
	}

	async alarm() {
		if (!this.exists()) return;
		const now = Date.now();
		// A device that stays connected for days is still there.
		for (const ws of this.ctx.getWebSockets()) {
			const id = ws.deserializeAttachment()?.id;
			if (id) this.sql.exec("UPDATE devices SET seen = ? WHERE id = ?", now, id);
		}
		const { seen } = this.sql.exec("SELECT COALESCE(MAX(seen), 0) AS seen FROM devices").one();
		if (seen < now - BOX_FOR) return this.ctx.storage.deleteAll();
		this.tidy(now);
		this.sql.exec("DELETE FROM keys WHERE once > 0 AND once < ?", now - MAIL_FOR);
		// Every day while there is something to erase; now and then otherwise.
		const waiting = this.sql.exec("SELECT COUNT(*) AS c FROM mail").one().c;
		await this.ctx.storage.setAlarm(now + (waiting ? DAY : MAIL_FOR));
	}

	async webSocketClose(ws) {
		this.drop(ws, 1000, "bye");
	}

	async webSocketError(ws) {
		this.drop(ws, 1011, "error");
	}

	drop(ws, code, reason) {
		ws.serializeAttachment(null);
		this.allowance.delete(ws);
		try {
			ws.close(code, reason);
		} catch {
			// Already closed.
		}
	}
}

export class Room extends DurableObject {
	/** How much each connection may still send. Lost when the room sleeps, which is fine. */
	allowance = new Map();

	constructor(ctx, env) {
		super(ctx, env);
		ctx.setWebSocketAutoResponse(new WebSocketRequestResponsePair("ping", "pong"));
	}

	async fetch(request) {
		// Who this is, for the others: a fingerprint of the secret, so nobody can take their place.
		const id = (await sha256(request.headers.get("X-Koda-Me"))).slice(0, 16);
		const { storage } = this.ctx;
		if ((await storage.get("out"))?.includes(id)) return new Response("Out", { status: 403 });
		const before = this.people();
		const again = before.filter((p) => p.id === id);
		if (!again.length && before.length >= MAX_PEOPLE) return new Response("Full", { status: 409 });

		if (!(await storage.get("owner"))) await storage.put("owner", id);
		await storage.deleteAlarm();

		const [client, server] = Object.values(new WebSocketPair());
		this.ctx.acceptWebSocket(server);
		// Coming back after losing the network keeps the place.
		server.serializeAttachment({ id, since: again[0]?.since ?? Date.now() });
		for (const { ws } of again) {
			// Said too: the close itself may take seconds to get there.
			send(ws, { t: "again" });
			this.drop(ws, 4000, "again");
		}

		const people = this.people();
		const leader = await this.leader(people);
		send(server, { t: "hi", me: id, leader, people: people.map((p) => p.id), now: Date.now(), kept: (await storage.get("kept")) ?? null });
		if (!again.length) this.tell({ t: "in", p: id }, server);
		await this.announceLeader(leader);
		return new Response(null, { status: 101, webSocket: client });
	}

	async webSocketMessage(ws, text) {
		const from = ws.deserializeAttachment()?.id;
		if (!from || ws.readyState !== WebSocket.OPEN) return;
		if (typeof text !== "string" || !may(this.allowance, ws)) return this.drop(ws, 4008, "too much");
		let m;
		try {
			m = JSON.parse(text);
		} catch {
			return;
		}
		const data = typeof m?.d === "string" ? m.d : null;
		// A radio belongs to whoever made it: those who listen keep its state, nothing else.
		const owns = async () => (await this.ctx.storage.get("owner")) === from;
		const leads = async () => (await this.leader(this.people())) === from;
		const rules = async () => (await leads()) && (!(await this.ctx.storage.get("stay")) || (await owns()));
		// Those the maker of a radio named put out whoever listens, but not each other nor the maker.
		const helps = async (who) => {
			const mods = (await this.ctx.storage.get("mods")) ?? [];
			return mods.includes(from) && !mods.includes(who) && who !== (await this.ctx.storage.get("owner"));
		};
		switch (m?.t) {
			case "time":
				if (Number.isFinite(m.c)) send(ws, { t: "time", c: m.c, now: Date.now() });
				return;
			case "all":
				if (data !== null && data.length <= MAX_MESSAGE) this.tell({ t: "msg", p: from, d: data }, ws);
				return;
			case "to":
				if (data !== null && data.length <= MAX_MESSAGE) {
					for (const p of this.people()) if (p.id === m.p) send(p.ws, { t: "msg", p: from, d: data });
				}
				return;
			case "keep":
				if (data !== null && data.length <= MAX_KEPT && (await leads())) {
					await this.ctx.storage.put("kept", data);
					this.tell({ t: "kept", p: from, d: data }, ws);
				}
				return;
			case "kick":
				if (typeof m.p === "string" && m.p !== from && ((await rules()) || (await helps(m.p)))) {
					const out = (await this.ctx.storage.get("out")) ?? [];
					if (!out.includes(m.p)) await this.ctx.storage.put("out", [...out, m.p].slice(-200));
					for (const p of this.people()) if (p.id === m.p) await this.gone(p.ws, 4003, "out");
				}
				return;
			case "mods":
				if (Array.isArray(m.p) && m.p.length <= 16 && m.p.every((p) => typeof p === "string" && p.length <= 64) && (await owns())) {
					await this.ctx.storage.put("mods", m.p);
				}
				return;
			case "stay":
				if (await owns()) await this.ctx.storage.put("stay", true);
				return;
			case "end":
				if (await rules()) {
					for (const p of this.people()) this.drop(p.ws, 4001, "end");
					await this.ctx.storage.deleteAlarm();
					await this.ctx.storage.deleteAll();
				}
		}
	}

	async webSocketClose(ws) {
		await this.gone(ws, 1000, "bye");
	}

	async webSocketError(ws) {
		await this.gone(ws, 1011, "error");
	}

	async alarm() {
		if (!this.people().length) await this.ctx.storage.deleteAll();
	}

	/** Those here, by order of arrival. */
	people() {
		return this.ctx
			.getWebSockets()
			.map((ws) => ({ ws, ...ws.deserializeAttachment() }))
			.filter((p) => p.id && p.ws.readyState === WebSocket.OPEN)
			.sort((a, b) => a.since - b.since || (a.id < b.id ? -1 : 1));
	}

	/** Who opened the room; while they are away, whoever has been here longest. */
	async leader(people) {
		const owner = await this.ctx.storage.get("owner");
		return people.find((p) => p.id === owner)?.id ?? people[0]?.id ?? null;
	}

	async announceLeader(leader) {
		if (leader && leader !== (await this.ctx.storage.get("leader"))) {
			await this.ctx.storage.put("leader", leader);
			this.tell({ t: "leader", p: leader });
		}
	}

	/** Closes a connection without counting it as someone leaving. */
	drop(ws, code, reason) {
		ws.serializeAttachment(null);
		this.allowance.delete(ws);
		try {
			ws.close(code, reason);
		} catch {
			// Already closed.
		}
	}

	async gone(ws, code, reason) {
		const id = ws.deserializeAttachment()?.id;
		this.drop(ws, code, reason);
		if (!id) return;
		this.tell({ t: "out", p: id });
		const people = this.people();
		if (people.length) await this.announceLeader(await this.leader(people));
		else if (await this.ctx.storage.get("owner")) await this.ctx.storage.setAlarm(Date.now() + ((await this.ctx.storage.get("stay")) ? RADIO_FOR : EMPTY_FOR));
	}

	tell(message, except) {
		const text = JSON.stringify(message);
		for (const { ws } of this.people()) if (ws !== except) send(ws, text);
	}

}

function may(allowance, ws) {
	const now = Date.now();
	const { left, at } = allowance.get(ws) ?? { left: BURST, at: now };
	const have = Math.min(BURST, left + ((now - at) / 1000) * PER_SECOND);
	allowance.set(ws, { left: have - 1, at: now });
	return have >= 1;
}

function send(ws, message) {
	try {
		ws.send(typeof message === "string" ? message : JSON.stringify(message));
	} catch {
		// Closed in between: its own event tells the others.
	}
}

async function sha256(text) {
	const hash = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text));
	return [...new Uint8Array(hash)].map((b) => b.toString(16).padStart(2, "0")).join("");
}
