// The lists of the community, against a relay: node test/open.mjs [http://127.0.0.1:8787]
import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";

const server = (process.argv[2] ?? "http://127.0.0.1:8787").replace(/^ws/, "http");
const hex = (n) => randomBytes(n).toString("hex");
const song = () => randomBytes(9).toString("base64url").slice(0, 11);
const made = () => {
	const owner = hex(32);
	return { owner, address: createHash("sha256").update(owner).digest("hex").slice(0, 32) };
};
let list = made();
const person = (extra = {}) => ({ "X-Koda-Me": hex(32), ...extra });
const ask = (method, who, body, query = "", to = list.address) => fetch(`${server}/open/${to}${query}`, { method, headers: who, body: body === undefined ? undefined : typeof body === "string" ? body : JSON.stringify(body) });
const status = async (...a) => (await ask(...a)).status;
const act = async (who, body) => {
	const r = await ask("POST", who, body);
	assert.equal(r.status, 200, JSON.stringify(body));
	return r.json();
};
const see = async (who, after = 0) => (await ask("GET", who, undefined, `?after=${after}`)).json();
const here = (page) => page.songs.filter((s) => s.state === 0).sort((a, b) => a.n - b.n).map((s) => s.id);

const boss = person({ "X-Koda-Owner": list.owner });
const [ana, luis, eva] = [person(), person(), person()];

// Nothing exists until its owner makes it, and nobody makes one at an address that is not theirs.
assert.equal(await status("GET", ana), 404);
assert.equal(await status("POST", ana, { do: "add", ids: [song()], name: "Ana" }), 404);
assert.equal(await status("PUT", ana, { name: "Mía" }), 403);
assert.equal(await status("PUT", person({ "X-Koda-Owner": hex(32) }), { name: "Mía" }), 403);
assert.equal(await status("PUT", boss, { name: "  " }), 400);
assert.equal(await status("PUT", boss, { name: "Verano\n\u202e2026 ", about: "Para la playa", image: "" }), 200);
let page = await see(ana);
assert.equal(page.about.name, "Verano 2026");
assert.deepEqual([page.role, (await see(boss)).role], [0, 2]);

// Its picture, for the page of its link, and nothing where there is none.
const cover = (to, init) => fetch(`${server}/open/${to}/cover`, init);
assert.equal((await cover(list.address)).status, 404);
assert.equal((await cover(made().address)).status, 404);
assert.equal((await cover("../room")).status, 404);
assert.equal((await cover(list.address, { method: "POST", body: "x" })).status, 405);
const jpeg = Buffer.concat([Buffer.from([0xff, 0xd8, 0xff, 0xe0]), randomBytes(200)]);
assert.equal(await status("PUT", boss, { name: "Verano 2026", about: "Para la playa", image: jpeg.toString("base64") }), 200);
const seen = await cover(list.address, { headers: { "X-Koda-Owner": list.owner } });
assert.equal(seen.headers.get("Content-Type"), "image/jpeg");
assert.deepEqual(Buffer.from(await seen.arrayBuffer()), jpeg);
assert.equal(await status("PUT", boss, { name: "Verano 2026", about: "Para la playa", image: "" }), 200);
assert.equal((await cover(list.address)).status, 404);

// Anyone feeds it. Nothing twice, and only what looks like a song.
const [a, b, c] = [song(), song(), song()];
assert.equal((await act(ana, { do: "add", ids: [a, b, a], name: "Ana" })).added, 2);
assert.equal((await act(luis, { do: "add", ids: [b, c], name: "Luis" })).added, 1);
for (const ids of [[], "x", [1], ["../../etc/p"], ["corto"], [`${a}<`], Array(51).fill(a), null]) assert.equal(await status("POST", ana, { do: "add", ids }), 400);
for (const bad of ["", "{", "null", "[]", "3", '{"do":"drop"}', '{"do":"__proto__"}', "x".repeat(99999)]) assert.ok((await status("POST", ana, bad)) >= 400);
page = await see(ana);
assert.deepEqual(here(page), [a, b, c]);
assert.deepEqual(page.people.map((p) => p.name).sort(), ["Ana", "Luis"]);

// Only what is new comes the next time.
const v = page.v;
assert.deepEqual((await see(ana, v)).songs, []);
const [na, nb, nc] = page.songs.map((s) => s.n);

// Votes: one each, that can be changed or taken back.
await act(ana, { do: "vote", n: nc, vote: 1 });
await act(ana, { do: "vote", n: nc, vote: 1 });
await act(eva, { do: "vote", n: nc, vote: -1, name: "Eva" });
page = await see(ana, v);
assert.deepEqual(page.songs.map((s) => [s.n, s.up, s.down]), [[nc, 1, 1]]);
assert.deepEqual(page.votes, [{ n: nc, vote: 1 }]);
await act(eva, { do: "vote", n: nc, vote: 0 });
assert.equal((await see(ana, v)).songs[0].down, 0);
for (const bad of [{ n: nc, vote: 5 }, { n: nc, vote: "1" }, { n: nc }]) assert.equal(await status("POST", ana, { do: "vote", ...bad }), 400);
assert.equal(await status("POST", ana, { do: "vote", n: 999, vote: 1 }), 404);

// Each one takes out their own; not anybody else's. And they may put it back.
assert.equal(await status("POST", ana, { do: "remove", n: nc }), 403);
await act(ana, { do: "remove", n: na });
assert.deepEqual(here(await see(luis)), [b, c]);
assert.equal((await act(luis, { do: "add", ids: [a] })).added, 0);
assert.equal((await act(ana, { do: "add", ids: [a] })).added, 1);

// What the owner takes out does not come back by itself.
await act(boss, { do: "remove", n: nb });
assert.equal((await act(ana, { do: "add", ids: [b] })).added, 0);
assert.deepEqual(here(await see(luis)), [a, c]);

// Moderators: only the owner names them, and they cannot touch each other.
const who = Object.fromEntries((await see(boss)).people.map((p) => [p.name, p.who]));
assert.equal(await status("POST", ana, { do: "mod", who: who.Luis, on: true }), 403);
assert.equal(await status("POST", ana, { do: "bar", who: who.Luis }), 403);
await act(boss, { do: "mod", who: who.Ana, on: true });
await act(boss, { do: "mod", who: who.Eva, on: true });
assert.equal((await see(ana)).role, 1);
assert.equal(await status("POST", ana, { do: "mod", who: who.Luis, on: true }), 403);
assert.equal(await status("POST", ana, { do: "bar", who: who.Eva }), 403);
assert.equal(await status("POST", ana, { do: "bar", who: who.Ana }), 403);
assert.equal(await status("PUT", ana, { name: "Tomada" }), 403);
assert.equal(await status("DELETE", ana), 403);

// Someone who spoils it goes out with all they did; if it was a mistake, it comes back.
await act(luis, { do: "vote", n: na, vote: -1 });
await act(ana, { do: "bar", who: who.Luis });
page = await see(eva);
assert.deepEqual(here(page), [a]);
assert.equal(page.songs.find((s) => s.n === na).down, 0);
assert.equal(await status("POST", luis, { do: "add", ids: [song()] }), 403);
assert.equal((await see(luis)).barred, true);
await act(ana, { do: "unbar", who: who.Luis });
assert.deepEqual(here(await see(eva)), [a, c]);

// With approval, a new one is only seen by its author and by whoever decides.
await act(luis, { do: "name", name: "Luis" });
assert.equal(await status("PUT", boss, { name: "Verano 2026", asks: true, image: "/9j/AAAA" }), 200);
const d = song();
assert.equal((await act(luis, { do: "add", ids: [d] })).waiting, true);
const waits = (page) => page.songs.find((s) => s.id === d)?.state;
assert.deepEqual([waits(await see(luis)), waits(await see(person())), waits(await see(ana)), waits(await see(boss))], [1, 2, 1, 1]);
assert.equal(await status("POST", luis, { do: "allow", n: 4 }), 403);
await act(ana, { do: "allow", n: (await see(ana)).songs.find((s) => s.id === d).n });
assert.equal(waits(await see(person())), 0);

// An image is a JPEG and small. A new name keeps it.
for (const image of ["<svg>", "iVBORw0KGgo", `/9j/${"A".repeat(90000)}`, 5]) assert.ok((await status("PUT", boss, { name: "x", image })) >= 400);
assert.equal(await status("PUT", boss, { name: "Verano" }), 200);
assert.equal((await see(ana)).about.image, "/9j/AAAA");

// Web pages stay out, and nobody passes for someone without saying who they are.
assert.equal(await status("GET", { ...ana, Origin: "https://example.com" }), 403);
assert.equal(await status("GET", {}), 400);
assert.equal(await status("GET", ana, undefined, "?after=-1"), 200);
assert.equal((await see(ana, 999999)).fresh, true);

// A day's work for one person; and changing identity does not double it for ever.
let got = 0;
const pest = person();
while ((await status("POST", pest, { do: "add", ids: Array.from({ length: 50 }, song), name: "x" })) === 200) got += 50;
assert.ok(got <= 100, `${got}`);
for (let i = 0; i < 6; i++) if ((await status("POST", person(), { do: "add", ids: Array.from({ length: 50 }, song) })) === 200) got += 50;
assert.ok(got < 200, `${got}`);

// Many songs come in pages, without losing or repeating any, also after sweeping someone.
list = made();
const chief = person({ "X-Koda-Owner": list.owner });
await ask("PUT", chief, { name: "Larga" });
const all = Array.from({ length: 1250 }, song);
for (let i = 0; i < all.length; i += 50) await act(chief, { do: "add", ids: all.slice(i, i + 50) });
const read = async (after = 0) => {
	const got = [];
	let p;
	do {
		p = await see(ana, after);
		got.push(...p.songs);
		after = p.v;
	} while (p.more);
	return got;
};
assert.deepEqual((await read()).map((s) => s.id), all);

assert.equal(await status("DELETE", chief), 200);
assert.equal(await status("GET", ana), 404);
console.log("ok open");
process.exit(0);
