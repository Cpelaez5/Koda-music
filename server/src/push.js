// Wakes a phone whose Koda is closed, with a web push (RFC 8030 and 8292) through Google, which is
// who can reach an Android phone at any time. It goes empty: Google learns that this phone has
// something new and nothing else, not from whom, nor what.

import { DurableObject } from "cloudflare:workers";

const GOOGLE = "https://fcm.googleapis.com";
const HOUR = 60 * 60 * 1000;
const P256 = { name: "ECDSA", namedCurve: "P-256" };

const b64url = (bytes) => btoa(String.fromCharCode(...new Uint8Array(bytes))).replace(/=/g, "").replace(/\+/g, "-").replace(/\//g, "_");
const text = (value) => new TextEncoder().encode(value);

/**
 * The key this relay proves who it is with. There is one of these for the whole relay; it makes the
 * key the first time and only lets out its public half, which the phones ask to be woken by.
 */
export class Signer extends DurableObject {
	async pair() {
		this.made ??= this.ctx.blockConcurrencyWhile(async () => {
			let jwk = await this.ctx.storage.get("key");
			if (!jwk) {
				const { privateKey } = await crypto.subtle.generateKey(P256, true, ["sign", "verify"]);
				jwk = await crypto.subtle.exportKey("jwk", privateKey);
				await this.ctx.storage.put("key", jwk);
			}
			const { kty, crv, x, y } = jwk;
			const open = await crypto.subtle.importKey("jwk", { kty, crv, x, y }, P256, true, ["verify"]);
			return { secret: await crypto.subtle.importKey("jwk", jwk, P256, false, ["sign"]), key: b64url(await crypto.subtle.exportKey("raw", open)) };
		});
		return this.made;
	}

	async key() {
		return (await this.pair()).key;
	}

	/** What Google asks for with each push, good for half a day. */
	async pass() {
		const { secret, key } = await this.pair();
		const claims = { aud: GOOGLE, exp: Math.floor((Date.now() + 12 * HOUR) / 1000), sub: "https://koda-player.pages.dev" };
		const unsigned = `${b64url(text(JSON.stringify({ typ: "JWT", alg: "ES256" })))}.${b64url(text(JSON.stringify(claims)))}`;
		const signature = await crypto.subtle.sign({ name: "ECDSA", hash: "SHA-256" }, secret, text(unsigned));
		return `vapid t=${unsigned}.${b64url(signature)}, k=${key}`;
	}
}

export const signer = (env) => env.SIGNER.getByName("relay");

let pass = { value: "", until: 0 };

/**
 * `false`: Google no longer knows that phone, or not by this key, so its address must be forgotten.
 * Anything else that goes wrong only means that the notice will wait until Koda is opened.
 */
export async function wake(env, phone) {
	try {
		if (pass.until < Date.now()) pass = { value: await signer(env).pass(), until: Date.now() + 10 * HOUR };
		// The time to live: three days, for a phone that is off. One waiting is enough (Topic).
		const headers = { Authorization: pass.value, TTL: "259200", Urgency: "high", Topic: "mail" };
		const answer = await fetch(`${env.PUSH_URL ?? GOOGLE}/fcm/send/${phone}`, { method: "POST", headers });
		await answer.body?.cancel();
		return ![403, 404, 410].includes(answer.status);
	} catch {
		return true;
	}
}
