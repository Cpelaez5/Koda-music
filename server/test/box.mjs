// node test/box.mjs [http://127.0.0.1:8787]: needs `npx wrangler dev` running.
import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";

const BASE = process.argv[2] ?? "http://127.0.0.1:8787";
const hex = (n) => randomBytes(n).toString("hex");
const sha = (text) => createHash("sha256").update(text).digest("hex");
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const address = (secret) => sha(secret).slice(0, 32);

const post = async (box, key, d = "aG9sYQ==", headers = {}) =>
	(await fetch(`${BASE}/box/${box}`, { method: "POST", headers: { "X-Koda-Key": key, ...headers }, body: d })).status;

/** Opens a mailbox and gathers what comes. */
async function open(secret, device = hex(8), headers = {}) {
	const ws = new WebSocket(`${BASE.replace("http", "ws")}/box/${address(secret)}`, { headers: { "X-Koda-Box": secret, "X-Koda-Device": device, ...headers } });
	const got = [];
	const me = { ws, got, closed: null, say: (m) => ws.send(JSON.stringify(m)), mail: () => got.filter((m) => m.t === "mail") };
	ws.onmessage = (e) => got.push(JSON.parse(e.data));
	ws.onerror = () => {};
	ws.onclose = (e) => (me.closed = e.code);
	me.until = async (what) => {
		for (let i = 0; i < 80; i++) {
			if (what()) return;
			await wait(50);
		}
		throw new Error(`nothing: ${JSON.stringify(got)} closed ${me.closed}`);
	};
	await me.until(() => got.some((m) => m.t === "hi") || me.closed);
	me.allow = async (key, once = 0) => {
		me.say({ t: "allow", k: [[sha(key), once]] });
		await wait(250);
	};
	return me;
}

const tests = {
	async "only the owner opens it, and nobody through a web page"() {
		const secret = hex(32);
		const other = new WebSocket(`${BASE.replace("http", "ws")}/box/${address(secret)}`, { headers: { "X-Koda-Box": hex(32), "X-Koda-Device": hex(8) } });
		assert.equal(await new Promise((r) => ((other.onopen = () => r("open")), (other.onerror = () => r("no")))), "no");
		assert.notEqual((await open(secret, hex(8), { Origin: "https://example.com" })).closed, null);
		assert.equal(await post(address(secret), hex(32), "aA==", { Origin: "https://example.com" }), 403);
	},
	async "only a key that was allowed writes, until it is taken away for good"() {
		const [secret, key] = [hex(32), hex(32)];
		assert.equal(await post(address(secret), key), 403);
		const ana = await open(secret);
		assert.equal(await post(address(secret), key), 403);
		await ana.allow(key);
		assert.equal(await post(address(secret), key), 204);
		await ana.until(() => ana.mail().length === 1);
		assert.equal(ana.mail()[0].k, sha(key));
		ana.say({ t: "deny", k: sha(key) });
		await wait(250);
		assert.equal(await post(address(secret), key), 403);
		await ana.allow(key);
		assert.equal(await post(address(secret), key), 403);
	},
	async "an invitation is for one, and has a date"() {
		const [secret, key, old] = [hex(32), hex(32), hex(32)];
		const ana = await open(secret);
		await ana.allow(key, Date.now() + 60_000);
		await ana.allow(old, Date.now() - 1000);
		assert.equal(await post(address(secret), old), 403);
		assert.equal(await post(address(secret), key), 204);
		assert.equal(await post(address(secret), key), 403);
	},
	async "mail waits, reaches every device and is then erased"() {
		const [secret, key, pc, phone] = [hex(32), hex(32), hex(8), hex(8)];
		let ana = await open(secret, pc);
		const onPhone = await open(secret, phone);
		await ana.allow(key);
		onPhone.ws.close();
		ana.ws.close();
		await wait(300);
		for (const d of ["AAAA", "BBBB"]) assert.equal(await post(address(secret), key, d), 204);
		ana = await open(secret, pc);
		await ana.until(() => ana.mail().length === 2);
		assert.deepEqual(ana.mail().map((m) => m.d), ["AAAA", "BBBB"]);
		ana.say({ t: "got", n: ana.mail()[1].n });
		await wait(250);
		// The phone was away: its mail is still there, and only then goes.
		const again = await open(secret, phone);
		await again.until(() => again.mail().length === 2);
		again.say({ t: "got", n: again.mail()[1].n });
		await wait(250);
		const fresh = await open(secret);
		await wait(300);
		assert.equal(fresh.mail().length, 0);
	},
	async "a note goes to the owner's other devices"() {
		const secret = hex(32);
		const [pc, phone] = [await open(secret), await open(secret)];
		pc.say({ t: "note", d: "Tk9UQQ==" });
		await phone.until(() => phone.mail().some((m) => m.k === "me" && m.d === "Tk9UQQ=="));
	},
	async "one friend cannot fill it, and rubbish does not get in"() {
		const [secret, key, other] = [hex(32), hex(32), hex(32)];
		const ana = await open(secret);
		await ana.allow(key);
		await ana.allow(other);
		assert.equal(await post(address(secret), key, "<script>"), 400);
		assert.equal(await post(address(secret), key, "A".repeat(70_000)), 413);
		const codes = [];
		for (let i = 0; i < 65; i++) codes.push(await post(address(secret), key));
		assert.equal(codes.filter((c) => c === 204).length, 60);
		assert.equal(codes.at(-1), 429);
		assert.equal(await post(address(secret), other), 204);
	},
};

const done = await Promise.allSettled(Object.entries(tests).map(async ([name, run]) => {
	try { await run(); console.log("ok  ", name); } catch (e) { console.log("FAIL", name, e.message); throw e; }
}));
process.exit(done.some((d) => d.status === "rejected") ? 1 : 0);
