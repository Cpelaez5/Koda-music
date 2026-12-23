// Koda's relay: passes messages between the people of a room and keeps the last state of the room
// for whoever arrives late. Everything inside a message is encrypted by the apps with a key that
// is only in the invitation link, so this server cannot read it. The protocol is in README.md.

import { DurableObject } from "cloudflare:workers";

const MAX_PEOPLE = 32;
const MAX_MESSAGE = 64 * 1024;
const MAX_KEPT = 512 * 1024;
/** Messages a person may send in a burst, and how many come back every second. */
const BURST = 60;
const PER_SECOND = 5;
/** An empty room is forgotten after this long: time enough to come back from a power cut. */
const EMPTY_FOR = 6 * 60 * 60 * 1000;

export default {
	async fetch(request, env) {
		const room = new URL(request.url).pathname.match(/^\/room\/([0-9a-f]{64})$/)?.[1];
		if (!room) return new Response("Koda", { status: 404 });
		if (request.headers.get("Upgrade") !== "websocket") return new Response("WebSocket", { status: 426 });
		// The apps send no Origin; a web page always does. No page may use its visitors to get in.
		if (request.headers.has("Origin")) return new Response("No", { status: 403 });
		if (!/^[0-9a-f]{64}$/.test(request.headers.get("X-Koda-Me") ?? "")) return new Response("Me?", { status: 400 });
		return env.ROOMS.getByName(room).fetch(request);
	},
};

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
		if (typeof text !== "string" || !this.may(ws)) return this.drop(ws, 4008, "too much");
		let m;
		try {
			m = JSON.parse(text);
		} catch {
			return;
		}
		const data = typeof m?.d === "string" ? m.d : null;
		const leads = async () => (await this.leader(this.people())) === from;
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
				if (typeof m.p === "string" && m.p !== from && (await leads())) {
					const out = (await this.ctx.storage.get("out")) ?? [];
					if (!out.includes(m.p)) await this.ctx.storage.put("out", [...out, m.p].slice(-200));
					for (const p of this.people()) if (p.id === m.p) await this.gone(p.ws, 4003, "out");
				}
				return;
			case "end":
				if (await leads()) {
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
		else if (await this.ctx.storage.get("owner")) await this.ctx.storage.setAlarm(Date.now() + EMPTY_FOR);
	}

	tell(message, except) {
		const text = JSON.stringify(message);
		for (const { ws } of this.people()) if (ws !== except) send(ws, text);
	}

	may(ws) {
		const now = Date.now();
		const { left, at } = this.allowance.get(ws) ?? { left: BURST, at: now };
		const have = Math.min(BURST, left + ((now - at) / 1000) * PER_SECOND);
		this.allowance.set(ws, { left: have - 1, at: now });
		return have >= 1;
	}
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
