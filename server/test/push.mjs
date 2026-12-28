// node test/push.mjs: starts its own `wrangler dev`, with a made-up Google.
import assert from "node:assert/strict";
import { spawn, execSync } from "node:child_process";
import { createHash, createPublicKey, createVerify, randomBytes } from "node:crypto";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";

const hex = (n) => randomBytes(n).toString("hex");
const sha = (text) => createHash("sha256").update(text).digest("hex");
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

const [sent, gone] = [[], new Set()];
const google = createServer(async (request, response) => {
	let body = "";
	for await (const part of request) body += part;
	const phone = request.url.replace("/fcm/send/", "");
	sent.push({ phone, headers: request.headers, body });
	response.statusCode = gone.has(phone) ? 410 : 201;
	response.end();
}).listen(0, "127.0.0.1");
await new Promise((r) => google.once("listening", r));

const PORT = 8790;
const dir = mkdtempSync(join(tmpdir(), "koda-push-"));
writeFileSync(join(dir, "env"), `PUSH_URL=http://127.0.0.1:${google.address().port}\n`);
const relay = spawn(`npx --yes wrangler dev --port ${PORT} --env-file "${join(dir, "env")}" --persist-to "${join(dir, "state")}"`, { shell: true, stdio: "ignore" });

const open = async (secret, device) => {
	const ws = new WebSocket(`ws://127.0.0.1:${PORT}/box/${sha(secret).slice(0, 32)}`, { headers: { "X-Koda-Box": secret, "X-Koda-Device": device } });
	await new Promise((r, no) => ((ws.onmessage = r), (ws.onerror = no)));
	const say = async (m) => (ws.send(JSON.stringify(m)), await wait(200));
	const close = async () => (ws.close(), await wait(300));
	return { say, close };
};
const post = async (secret, key, headers = {}) => {
	const { status } = await fetch(`http://127.0.0.1:${PORT}/box/${sha(secret).slice(0, 32)}`, { method: "POST", headers: { "X-Koda-Key": key, ...headers }, body: "aG9sYQ==" });
	assert.equal(status, 204);
	await wait(400);
};
/** A mailbox with one phone, already away. */
const phone = async () => {
	const [secret, key, device, token] = [hex(32), hex(32), hex(8), `${hex(11)}:${hex(60)}`];
	const here = await open(secret, device);
	await here.say({ t: "allow", k: [[sha(key), 0]] });
	await here.say({ t: "phone", k: token });
	sent.length = 0;
	return { secret, key, device, token, here };
};

const tests = {
	async "a phone that is away is woken, and Google learns nothing else"() {
		const { secret, key, token, here } = await phone();
		await here.close();
		await post(secret, key);
		assert.equal(sent.length, 1);
		assert.equal(sent[0].phone, token);
		assert.equal(sent[0].body, "");
		assert.equal(sent[0].headers.urgency, "high");
		assert.ok(!JSON.stringify(sent[0]).includes(sha(secret).slice(0, 32)) && !JSON.stringify(sent[0]).includes(sha(key)));

		const [, jwt, k] = sent[0].headers.authorization.match(/^vapid t=(\S+), k=(\S+)$/);
		assert.equal(k, await (await fetch(`http://127.0.0.1:${PORT}/push`)).text());
		const raw = Buffer.from(k, "base64url");
		assert.equal(raw.length, 65);
		const [x, y] = [raw.subarray(1, 33), raw.subarray(33)].map((n) => n.toString("base64url"));
		const open = createPublicKey({ format: "jwk", key: { kty: "EC", crv: "P-256", x, y } });
		const [head, claims, signature] = jwt.split(".");
		assert.ok(createVerify("SHA256").update(`${head}.${claims}`).verify({ key: open, dsaEncoding: "ieee-p1363" }, signature, "base64url"));
		const { aud, exp } = JSON.parse(Buffer.from(claims, "base64url"));
		assert.equal(aud, "https://fcm.googleapis.com");
		assert.ok(exp * 1000 > Date.now() && exp * 1000 < Date.now() + 24 * 3600_000);
	},
	async "whoever is here is not woken, nor is anyone for what makes no notice"() {
		const { secret, key, here } = await phone();
		await post(secret, key);
		await here.close();
		await post(secret, key, { "X-Koda-Quiet": "1" });
		assert.equal(sent.length, 0);
	},
	async "it is woken once until it comes back"() {
		const { secret, key, device, here } = await phone();
		await here.close();
		await post(secret, key);
		await post(secret, key);
		assert.equal(sent.length, 1);
		await (await open(secret, device)).close();
		await post(secret, key);
		assert.equal(sent.length, 2);
	},
	async "notices turned off, or Koda uninstalled: its address is forgotten"() {
		const off = await phone();
		await off.here.say({ t: "phone", k: "" });
		await off.here.close();
		await post(off.secret, off.key);
		assert.equal(sent.length, 0);

		const left = await phone();
		gone.add(left.token);
		await left.here.close();
		await post(left.secret, left.key);
		assert.equal(sent.length, 1);
		await (await open(left.secret, left.device)).close();
		await post(left.secret, left.key);
		assert.equal(sent.length, 1);
	},
};

let failed = 0;
try {
	for (let i = 0; ; i++) {
		if (await fetch(`http://127.0.0.1:${PORT}/`).then(() => true, () => false)) break;
		if (i > 80) throw new Error("wrangler dev did not start");
		await wait(500);
	}
	for (const [name, test] of Object.entries(tests)) {
		await test().then(() => console.log("ok  ", name), (e) => (failed++, console.log("FAIL", name, e)));
	}
} finally {
	if (process.platform === "win32") execSync(`taskkill /PID ${relay.pid} /T /F`, { stdio: "ignore" });
	else relay.kill();
	google.close();
	await wait(500);
	rmSync(dir, { recursive: true, force: true, maxRetries: 5, retryDelay: 300 });
}
process.exit(failed ? 1 : 0);
