# Koda relay

The meeting point for listening together. It passes messages between the people of a room and keeps
the room's last state for latecomers. It never sees music, names or what is playing: the apps encrypt
everything with a key that is only in the invitation link (the part after `#`, which browsers and
apps never send). It does see how many people are in a room, their network address while connected,
and the size and time of the messages.

Runs on Cloudflare's free plan (one Durable Object per room). Koda lets you use your own instead.

    npx wrangler dev            # on this computer, port 8787
    node test/room.mjs          # the tests, against it
    npx wrangler deploy

## Protocol

`GET /room/<64 hex>` as a WebSocket, with the header `X-Koda-Me: <64 hex>`: a secret of the device.
The others only see its fingerprint, and coming back with it keeps the place. JSON text messages; `d`
is always encrypted.

| From the app | |
|---|---|
| `{t:"all", d}` | To everyone else (64 KB at most) |
| `{t:"to", p, d}` | To one person |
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
