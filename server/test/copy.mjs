// The copies, against a relay: node test/copy.mjs [http://127.0.0.1:8787]
import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";

const server = (process.argv[2] ?? "http://127.0.0.1:8787").replace(/^ws/, "http");
const hex = (n) => randomBytes(n).toString("hex");
const print = (t) => createHash("sha256").update(t).digest("hex");
const secret = hex(32);
const [phone, other] = [hex(8), hex(8)];
const ask = (method, { key = secret, at = print(secret), query = "", headers = {}, body } = {}) =>
	fetch(`${server}/copy/${at}${query}`, { method, headers: { "X-Koda-Copy": key, ...headers }, body });
const put = (body, device = phone, more = {}) => ask("PUT", { headers: { "X-Koda-Device": device, ...more }, body });
const status = async (promise) => (await promise).status;

assert.equal(await status(ask("GET")), 404, "nothing yet");
const big = randomBytes(1_900_000).toString("base64");
assert.equal(await status(put(big)), 200);
let list = await (await ask("GET")).json();
assert.equal(list.length, 1);
assert.equal(list[0].device, phone);
assert.equal(await (await ask("GET", { query: `?n=${list[0].n}` })).text(), big, "it comes back whole");

// Another device does not write over it by accident.
assert.equal(await status(put("QUJD", other)), 409);
assert.equal(await (await ask("GET", { query: `?n=${list[0].n}` })).text(), big);
assert.equal(await status(put("QUJD", other, { "X-Koda-Take": "1" })), 200);
assert.equal(await status(put("QUJD")), 409, "now the first one is the other");
list = await (await ask("GET")).json();
assert.deepEqual(list.map((c) => c.device), [other, phone], "what the one before left is still there");
assert.equal(await (await ask("GET", { query: `?n=${list[1].n}` })).text(), big);
assert.equal(await status(put("QUJD", other)), 200);
list = await (await ask("GET")).json();
assert.equal(list.length, 2, "only the last one of each day and device");
assert.equal(await (await ask("GET", { query: `?n=${list[0].n}` })).text(), "QUJD");

// Devices that take over again and again leave only the last four.
for (let i = 0; i < 5; i++) assert.equal(await status(put("QUJD", hex(8), { "X-Koda-Take": "1" })), 200);
assert.equal((await (await ask("GET")).json()).length, 4);
assert.equal(await status(put("QUJD", other, { "X-Koda-Take": "1" })), 200);

// Without the secret there is nothing to do.
const thief = hex(32);
for (const method of ["GET", "PUT", "DELETE"]) {
	assert.equal(await status(ask(method, { key: thief, headers: { "X-Koda-Device": other }, body: method === "PUT" ? "QUJD" : undefined })), 403, method);
	assert.equal(await status(ask(method, { key: "", body: method === "PUT" ? "QUJD" : undefined })), 403, method);
}
assert.equal(await status(ask("GET", { headers: { Origin: "https://example.com" } })), 403, "no web page");
assert.equal(await status(ask("POST", { body: "QUJD" })), 405);
assert.equal(await status(put("not base64!", other)), 400);
assert.equal(await status(put("", other)), 400);
assert.equal(await status(put("QUJD", "x")), 400);
assert.equal(await status(put("A".repeat(6 * 1024 * 1024 + 4), other)), 413);
assert.equal(await status(ask("GET", { query: "?n=9999" })), 404);
assert.equal(await status(ask("GET", { query: "?n=1%20OR%201" })), 404);

assert.equal(await status(ask("DELETE")), 200);
assert.equal(await status(ask("GET")), 404, "erased");
console.log("copies: ok");
