// The shared lists, against a relay: node test/list.mjs [http://127.0.0.1:8787]
import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";

const server = (process.argv[2] ?? "http://127.0.0.1:8787").replace(/^ws/, "http");
const hex = (n) => randomBytes(n).toString("hex");
const b64 = (t) => Buffer.from(t).toString("base64");
const [secret, owner] = [hex(32), hex(32)];
const address = createHash("sha256").update(secret).digest("hex");
const ask = (method, query = "", headers = {}, body) => fetch(`${server}/list/${address}${query}`, { method, headers: { "X-Koda-List": secret, ...headers }, body });
const status = async (p) => (await p).status;
const say = async (text, once = hex(16)) => (await ask("POST", "", { "X-Koda-Once": once }, b64(text))).json();
const since = async (after) => (await ask("GET", after === undefined ? "" : `?after=${after}`)).json();
const said = (answer) => answer.changes.map((c) => Buffer.from(c.d, "base64").toString());

// Nothing exists until its owner makes it.
assert.equal(await status(ask("GET")), 404);
assert.equal(await status(ask("POST", "", { "X-Koda-Once": hex(16) }, "QUJD")), 404);
assert.equal(await status(ask("PUT", "?upto=1", {}, "QUJD")), 404);
assert.equal(await status(ask("PUT", "", { "X-Koda-Owner": owner }, b64("whole 0"))), 200);

// Made again, because the answer was lost: it stays as it was, whoever asks.
assert.equal(await status(ask("PUT", "", { "X-Koda-Owner": owner }, b64("other"))), 409);
assert.equal(await status(ask("PUT", "", { "X-Koda-Owner": hex(32) }, b64("other"))), 409);
assert.equal(Buffer.from((await since()).whole.d, "base64").toString(), "whole 0");

// Several at once: all of them get a place, and everyone sees the same order.
await Promise.all(Array.from({ length: 12 }, (_, i) => say(`c${i}`)));
const [a, b] = [await since(), await since()];
assert.deepEqual(a, b);
assert.deepEqual(a.changes.map((c) => c.n), Array.from({ length: 12 }, (_, i) => i + 1));
assert.equal(Buffer.from(a.whole.d, "base64").toString(), "whole 0");
const once = hex(16);
assert.deepEqual(await say("twice", once), { n: 13 });
assert.deepEqual(await say("twice", once), { n: 13 }, "sent again, written once");
assert.deepEqual(said(await since(12)), ["twice"]);
assert.deepEqual(await since(13), { last: 13, more: false, whole: null, changes: [] });

// A whole list takes the place of what it covers, and the one before still counts for whoever is behind.
assert.equal(await status(ask("PUT", "?upto=99", {}, b64("x"))), 409, "it covers what does not exist");
assert.equal(await status(ask("PUT", "?upto=13", {}, b64("whole 13"))), 200);
assert.equal(await status(ask("PUT", "?upto=13", {}, b64("x"))), 409);
assert.equal(await status(ask("PUT", "?upto=5", {}, b64("x"))), 409);
await say("c14");
assert.deepEqual(said(await since(12)), ["twice", "c14"]);
assert.equal(await status(ask("PUT", "?upto=14", {}, b64("whole 14"))), 200);
const late = await since(3);
assert.equal(Buffer.from(late.whole.d, "base64").toString(), "whole 14", "too far behind: from the whole one");
assert.deepEqual(late.changes, []);
assert.deepEqual(await say("c15"), { n: 15 }, "numbers never come back");
assert.equal((await since(999)).whole.n, 14, "ahead of everyone: from the whole one");

// More than fits in one answer comes in parts.
const big = randomBytes(45_000).toString("base64");
for (let i = 0; i < 20; i++) assert.equal(await status(ask("POST", "", { "X-Koda-Once": hex(16) }, big)), 200);
let at = 15, got = 0, parts = 0;
for (let more = true; more; parts++) {
	const part = await since(at);
	({ more } = part);
	got += part.changes.length;
	at = part.changes.at(-1).n;
}
assert.deepEqual([got, at, parts > 1], [20, 35, true]);

// What is not allowed.
for (const method of ["GET", "POST", "PUT", "DELETE"]) {
	const body = ["POST", "PUT"].includes(method) ? "QUJD" : undefined;
	assert.equal(await status(ask(method, "", { "X-Koda-List": hex(32), "X-Koda-Once": hex(16) }, body)), 403, method);
	assert.equal(await status(ask(method, "", { Origin: "https://example.com", "X-Koda-Once": hex(16) }, body)), 403, method);
}
assert.equal(await status(ask("POST", "", {}, "QUJD")), 400);
assert.equal(await status(ask("POST", "", { "X-Koda-Once": hex(16) }, "no base64!")), 400);
assert.equal(await status(ask("POST", "", { "X-Koda-Once": hex(16) }, "A".repeat(65_540))), 413);
assert.equal(await status(ask("PATCH", "", {}, "QUJD")), 405);
assert.equal(await status(ask("DELETE")), 403, "a guest does not erase it");
assert.equal(await status(ask("DELETE", "", { "X-Koda-Owner": hex(32) })), 403);
assert.equal((await since(35)).last, 35, "still there");
assert.equal(await status(ask("DELETE", "", { "X-Koda-Owner": owner })), 200);
assert.equal(await status(ask("GET")), 404);
console.log("lists: ok");
