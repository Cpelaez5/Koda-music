# Koda relay

The meeting point for listening together. It passes messages between the people of a room and keeps
the room's last state for latecomers. It never sees music, names or what is playing: the apps encrypt
everything with a key that is only in the invitation link (the part after `#`, which browsers and
apps never send). It does see how many people are in a room, their network address while connected,
and the size and time of the messages.

Runs on Cloudflare's free plan (one Durable Object per room or mailbox). Koda lets you use your own instead.

    npx wrangler dev            # on this computer, port 8787
    node test/room.mjs          # the tests, against it
    node test/box.mjs
    node test/copy.mjs
    node test/list.mjs
    node test/push.mjs          # starts its own
    npx wrangler deploy

## Protocol

`GET /room/<64 hex>` as a WebSocket, with the header `X-Koda-Me: <64 hex>`: a secret of the device.
The others only see its fingerprint, and coming back with it keeps the place. JSON text messages; `d`
is always encrypted.

| From the app | |
|---|---|
| `{t:"all", d}` | To everyone else (64 KB at most) |
| `{t:"to", p, d}` | To one person |
| `{t:"mods", p:[…]}` | Who opened the room only: up to 16 people who may also put someone out of a radio, but not each other nor its maker |
| `{t:"stay"}` | Who opened the room only: it is a radio. It waits 60 days empty instead of six hours, and nobody else can end it or put people out |
| `{t:"keep", d}` | Leader only: the state of the room, kept and sent to all (512 KB) |
| `{t:"time", c}` | What time is it? |
| `{t:"kick", p}`, `{t:"end"}` | Leader only |
| `ping` | Answered `pong` without waking the room |

| From the relay | |
|---|---|
| `{t:"hi", me, leader, people, now, kept}` | On arrival |
| `{t:"in"\|"out"\|"leader", p}` | Someone came, left, or leads now |
| `{t:"msg"\|"kept", p, d}` | From `p`, who cannot be faked |
| `{t:"time", c, now}` | Milliseconds |
| `{t:"again"}` | The same device connected again: this connection is over |

Closing codes: 4000 again, 4001 room ended, 4003 put out, 4008 too many messages. The leader is
whoever opened the room; while they are away, who has been there longest. 32 people at most. An empty
room is erased after six hours.

## Mailboxes

What friends send each other waits here, sealed with a key that only the two of them have. The relay
sees the address of the mailbox, which writing key was used, the size and the time; not who anyone
is, nor what they say.

A mailbox's address is the fingerprint of a secret of its owner, so nobody else can open it. Each
friend writes with a key of their own that the owner allowed; the relay only keeps its fingerprint.
Taking someone away is taking away their key, for good.

`GET /box/<32 hex>` as a WebSocket, with `X-Koda-Box: <64 hex>` (the secret) and
`X-Koda-Device: <16 hex>` (which of the owner's devices).

| From the app | |
|---|---|
| `{t:"allow", k:[[fingerprint, 0 \| until]]}` | These keys may write; with a date, once and until then (an invitation) |
| `{t:"deny", k}` | This one no longer; what it wrote is erased |
| `{t:"note", d}` | For the owner's other devices |
| `{t:"got", n}` | This device has everything up to `n` |
| `{t:"phone", k}` | Where Google can wake this phone; `""`, nowhere any more |

| From the relay | |
|---|---|
| `{t:"hi", now}`, `{t:"allowed"}` | |
| `{t:"mail", n, k, at, d}` | Message `n`, written with the key `k` (`"me"`: a note) |

`POST /box/<32 hex>` with `X-Koda-Key` and the sealed message (base64, 64 KB at most) leaves one:
204 kept, 403 that key may not write, 429 too many (100 a day and 60 waiting for each friend). With
`X-Koda-Quiet: 1` no phone is woken for it.

A message is erased when all the devices have it, or after 30 days. A mailbox nobody opens in 180
days is forgotten; the app builds it again when it comes back.

## Waking a phone

Android closes apps to save battery, and the only connection that stays is Google's. A phone that
wants to be told at once asks Google for an address that only this relay's key can use, and gives it
to its mailbox. When something arrives and the phone is not connected, the relay sends it an empty
web push: Google learns that this phone has something new, not from whom, nor what. Koda wakes up,
looks in the mailbox and opens it there. It is woken once, until it comes back.

`GET /push` is the public half of the key (VAPID, RFC 8292). The relay makes the pair by itself the
first time and keeps it: there is nothing to set up, and no account with Google. Turning the notices
off, or taking Koda off the phone, forgets the address.

## Copies

«Tu Koda» (`src/copy.js`, and `src/copy.rs` in the app): a person's lists, history, followed artists,
settings and friends, to have them back on another device.

- The app makes a key of 128 random bits and shows it as twelve words (BIP-39, Spanish) or as a code
  to scan. It never leaves the user's devices. Three things come from it, each by its own HMAC-SHA256:
  the key that seals the copy (ChaCha20-Poly1305), the secret that opens its place here, and from that
  secret its address (SHA-256). None of them gives away another, nor the key.
- `GET /copy/<address>`: the copies there are, `[{n, at, device}]`. `GET …?n=<n>`: one of them.
  `PUT`: a new one, base64, up to 6 MB. `DELETE`: all of them. Always with `X-Koda-Copy: <secret>`.
- `PUT` names its device with `X-Koda-Device`, a number that only tells this person's devices apart.
  Only one device keeps the copy; another gets `409` until it says `X-Koda-Take: 1`.
- The last copy of each day and device is kept, up to four, so a mistake can be undone and a device
  that takes over does not erase what the one before left. A copy
  that nobody renews nor reads in 400 days is erased.
- What this server can know: that someone has a copy, its size (rounded up to 32 KB by the app) and
  when it is renewed. Not what is in it, nor whose it is. It keeps no address of anyone.
- It could refuse to answer, or answer with an older copy. It cannot make one up or change one: the
  app would not open it.
- There is no way to recover a lost key. That is the price of nobody else being able to open it.

## Shared lists

A list that several friends edit (`src/list.js`, and `src/shared.rs` in the app).

- The invitation carries a key. From it come the one that seals and the secret that opens the list's
  place here; its address is the SHA-256 of that secret. Always `X-Koda-List: <secret>`.
- `PUT /list/<address>` with `X-Koda-Owner`: makes it, with the whole list sealed. Only its owner,
  with that same token, can `DELETE` it.
- `POST`, with `X-Koda-Once` (32 hex): one sealed change, up to 64 KB. The answer is its number. Sent
  again with the same `X-Koda-Once` it is not written twice.
- `GET ?after=<n>`: `{last, more, whole, changes}`. Everyone applies the same changes in the same
  order. `whole` comes only to whoever is too far behind, or has nothing yet.
- `PUT ?upto=<n>`: the whole list with the changes up to `n` in it. The one before and what came
  after it stay until the next one.
- Taking someone out means a new key and a new address for the rest: the old key stops being used.
- It is erased after 400 days without anyone reading it.

## Lists of the community

`src/open.js`. A public list that anyone with its link opens, follows and feeds. It is **not** sealed,
so it keeps little: YouTube's ids, who added each one, votes, names, and the name, description and
image (a small JPEG) that its owner gives it. The address is the first half of the SHA-256 of the
owner's secret, so nobody can take it. Every request says who asks with `X-Koda-Me`, a secret made
for that list alone; the others only see a mark derived from it. The owner adds `X-Koda-Owner`.

- `PUT /open/<address>` `{name, about, image, asks}`: makes it or changes it. Only its owner.
- `GET /open/<address>?after=<v>`: what is new since `v`. `more`: ask again from the last one.
- `POST /open/<address>` `{do, …}`: `add` (up to 50 `ids`), `vote` (`n`, 1, 0 or -1), `remove`, `allow`,
  `bar` and `unbar` (someone, with all they added), `mod` (only the owner), `name`.
- `DELETE /open/<address>`: for everyone. Only its owner.

One person adds up to 100 songs and votes 500 times a day, and one connection twice that; the address
of the connection is only counted in memory, hashed. A list nobody opens is erased after 400 days.
