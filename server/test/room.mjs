// node test/room.mjs [ws://127.0.0.1:8787]: needs `npx wrangler dev` running.
import assert from "node:assert/strict";
import { randomBytes } from "node:crypto";

const BASE = process.argv[2] ?? "ws://127.0.0.1:8787";
// Many networks drop part of a burst of new connections: far away they open one after another.
const FAR = !/127\.0\.0\.1|localhost/.test(BASE);
const secret = () => randomBytes(32).toString("hex");
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

function join(room, me = secret(), headers = {}) {
	const ws = new WebSocket(`${BASE}/room/${room}`, { headers: { "X-Koda-Me": me, ...headers } });
	const got = [];
	const wake = new Set();
	const person = { ws, me, got, closed: null, say: (m) => ws.send(JSON.stringify(m)) };
	const news = () => wake.forEach((f) => f());
	ws.onmessage = (e) => (got.push(e.data === "pong" ? { t: "pong" } : JSON.parse(e.data)), news());
	ws.onclose = (e) => ((person.closed = e.code), news());
	ws.onerror = () => {};
	person.next = (t) =>
		new Promise((ok, no) => {
			const late = setTimeout(() => no(new Error(`no "${t}"; got ${JSON.stringify(got)}`)), Number(process.env.KODA_WAIT ?? 4000));
			const look = () => {
				const i = got.findIndex((m) => m.t === t);
				if (i < 0 && !(t === "closed" && person.closed)) return;
				clearTimeout(late);
				wake.delete(look);
				ok(i < 0 ? person.closed : got.splice(i, 1)[0]);
			};
			wake.add(look);
			look();
		});
	return person;
}

const tests = {
	async "messages, state for latecomers and time"() {
		const room = secret();
		const ana = join(room);
		const hi = await ana.next("hi");
		assert.equal(hi.leader, hi.me);
		assert.equal(hi.kept, null);
		ana.say({ t: "keep", d: "queue-1" });
		const luis = join(room);
		const his = await luis.next("hi");
		assert.equal((await ana.next("in")).p, his.me);
		assert.equal(his.kept, "queue-1");
		assert.deepEqual(his.people, [hi.me, his.me]);
		luis.say({ t: "all", d: "hello" });
		assert.deepEqual(await ana.next("msg"), { t: "msg", p: his.me, d: "hello" });
		ana.say({ t: "to", p: his.me, d: "only you" });
		assert.equal((await luis.next("msg")).d, "only you");
		luis.say({ t: "time", c: 5 });
		const time = await luis.next("time");
		assert.ok(time.c === 5 && Math.abs(time.now - Date.now()) < 5000);
		luis.ws.send("ping");
		await luis.next("pong");
		// Only the leader sets the state.
		luis.say({ t: "keep", d: "mine" });
		await wait(200);
		assert.equal((await (join(room)).next("hi")).kept, "queue-1");
	},
	async "the room goes on without its owner, who gets it back"() {
		const room = secret();
		const ana = join(room);
		const a = (await ana.next("hi")).me;
		await ana.next("leader");
		const luis = join(room);
		const l = (await luis.next("hi")).me;
		ana.ws.close();
		assert.equal((await luis.next("out")).p, a);
		assert.equal((await luis.next("leader")).p, l);
		luis.say({ t: "keep", d: "goes on" });
		await wait(100);
		const back = join(room, ana.me);
		const hi = await back.next("hi");
		assert.deepEqual([hi.me, hi.leader, hi.kept], [a, a, "goes on"]);
		assert.equal((await luis.next("leader")).p, a);
	},
	async "a second connection of the same person replaces the first"() {
		const room = secret();
		const ana = join(room);
		await ana.next("hi");
		const luis = join(room);
		await luis.next("hi");
		const again = join(room, luis.me);
		assert.equal((await again.next("hi")).people.length, 2);
		await luis.next("again");
		await wait(200);
		assert.equal(ana.got.filter((m) => m.t === "out").length, 0);
	},
	async "put out and ended"() {
		const room = secret();
		const ana = join(room);
		await ana.next("hi");
		const luis = join(room);
		const l = (await luis.next("hi")).me;
		luis.say({ t: "kick", p: "whoever" });
		ana.say({ t: "kick", p: l });
		assert.equal(await luis.next("closed"), 4003);
		assert.equal((await ana.next("out")).p, l);
		assert.ok(await join(room, luis.me).next("closed"));
		ana.say({ t: "keep", d: "x" });
		ana.say({ t: "end" });
		assert.equal(await ana.next("closed"), 4001);
		assert.equal((await join(room).next("hi")).kept, null);
	},
	async "a radio belongs to its maker"() {
		const room = secret();
		const ana = join(room);
		await ana.next("hi");
		ana.say({ t: "keep", d: "radio" });
		ana.say({ t: "stay" });
		const luis = join(room);
		const l = (await luis.next("hi")).me;
		const eva = join(room);
		const e = (await eva.next("hi")).me;
		ana.ws.close();
		assert.equal((await luis.next("leader")).p, l);
		// Leading while she is away: he keeps it going, but cannot close it or put anyone out.
		luis.say({ t: "kick", p: e });
		luis.say({ t: "end" });
		luis.say({ t: "stay" });
		luis.say({ t: "keep", d: "goes on" });
		assert.equal((await eva.next("kept")).d, "goes on");
		assert.deepEqual([eva.closed, luis.closed], [null, null]);
		const back = join(room, ana.me);
		assert.equal((await back.next("hi")).kept, "goes on");
		back.say({ t: "end" });
		assert.equal(await luis.next("closed"), 4001);
	},
	async "a radio's maker names who helps"() {
		const room = secret();
		const ana = join(room);
		const a = (await ana.next("hi")).me;
		ana.say({ t: "stay" });
		const luis = join(room);
		const l = (await luis.next("hi")).me;
		const eva = join(room);
		const e = (await eva.next("hi")).me;
		const sol = join(room);
		const s = (await sol.next("hi")).me;
		// As every Koda does: a connection that has said nothing is slow to hear that it is closed.
		sol.say({ t: "time", c: 1 });
		await sol.next("time");
		// Nobody names themselves.
		luis.say({ t: "mods", p: [l] });
		luis.say({ t: "kick", p: s });
		ana.say({ t: "mods", p: [l, e] });
		ana.say({ t: "to", p: l, d: "ready" });
		assert.equal((await luis.next("msg")).d, "ready");
		assert.equal(sol.closed, null);
		luis.say({ t: "kick", p: a });
		luis.say({ t: "kick", p: e });
		luis.say({ t: "end" });
		luis.say({ t: "kick", p: s });
		assert.equal(await sol.next("closed"), 4003);
		assert.deepEqual([ana.closed, eva.closed, luis.closed], [null, null, null]);
		ana.say({ t: "mods", p: [e] });
		ana.say({ t: "to", p: l, d: "over" });
		assert.equal((await luis.next("msg")).d, "over");
		luis.say({ t: "kick", p: a });
		ana.say({ t: "kick", p: l });
		assert.equal(await luis.next("closed"), 4003);
	},
	async "strangers and floods stay out"() {
		assert.ok(await join("short").next("closed"));
		assert.ok(await join(secret(), "not-a-secret").next("closed"));
		assert.ok(await join(secret(), secret(), { Origin: "https://example.com" }).next("closed"));
		const room = secret();
		const ana = join(room);
		await ana.next("hi");
		ana.ws.send("{nonsense");
		ana.say(null);
		for (let i = 0; i < 90; i++) ana.say({ t: "all", d: "x" });
		assert.equal(await ana.next("closed"), 4008);
	},
	async "no more than 32"() {
		const room = secret();
		const all = [];
		for (let i = 0; i < 32; i++) {
			all.push(join(room));
			if (FAR) await wait(80);
		}
		await Promise.all(all.map((p) => p.next("hi")));
		assert.ok(await join(room).next("closed"));
		all.forEach((p) => p.ws.close());
	},
};

let failed = 0;
let turn = Promise.resolve();
await Promise.all(
	Object.entries(tests).map(([name, run]) =>
		(turn = (FAR ? turn : Promise.resolve()).then(run).then(
			() => console.log("ok  ", name),
			(e) => (failed++, console.log("FAIL", name, "\n    ", e.message)),
		)),
	),
);
process.exit(failed ? 1 : 0);
