# `kjk-relay-signal` — $0 Cloudflare STUN Join-Code Signaling Worker

This Worker gives `kjk` short multiplayer join codes (`XXX-XXX`) with direct
peer-to-peer UDP NAT hole-punching and X25519 + ChaCha20-Poly1305 encryption.
Players find their public address through two free STUN servers,
`stun.cloudflare.com:3478` and `stun.l.google.com:19302` (`STUN_HOSTS` in
`wrangler.toml`).

- **$0.00 billing guarantee (Workers Free Plan):** No TURN server, no metered
  bandwidth, and no paid secrets. **Keep this Cloudflare account on the Workers
  Free Plan**, which hard-stops at 100,000 requests/day with zero overage
  billing. (Upgrading the account to Workers Paid removes the hard stop and
  bills usage without a cap.)
- **Zero gameplay traffic touches this Worker:** It only swaps STUN/LAN UDP
  candidates and ephemeral X25519 public keys.

## How a join works

1. The host creates a room (`POST /v1/rooms`) and publishes its public key and
   addresses (`PUT /v1/rooms/{code}/host`).
2. The host opens a WebSocket to its room (`GET /v1/rooms/{code}/host/ws`) and
   keeps it open for as long as it hosts. The room uses Cloudflare's WebSocket
   hibernation, so an idle room sleeps and Cloudflare bills no running time
   for it. The host pings every 25 seconds. Cloudflare answers those pings
   without waking the room.
3. A guest joins (`POST /v1/rooms/{code}/join`), gets the host's addresses, and
   posts its own (`POST /v1/rooms/{code}/guests/{id}/candidates`). The room
   sends the guest to the host over the WebSocket at that moment. Both sides
   then punch holes towards each other, and the guest waits up to 20 seconds
   for the host to answer.
4. The host asks STUN for its public address again every 20 seconds, which
   keeps its NAT's mapping open. When the address changes, the host sends the
   new list over the WebSocket. The room stores at most one change every 15
   seconds.
5. The host acknowledges each guest it received (`{"type":"ack","seq":N}`).
   After a dropped connection, the host reconnects with `?after=N` and gets
   only the guests it has not seen.

A room lives while its host is connected. A room whose host never connects is
deleted after 120 seconds. A room whose host disconnects is deleted 60 seconds
later unless the host reconnects. A host that leaves the lobby deletes its room
at once (`DELETE /v1/rooms/{code}`).

## Free plan limits

The Workers Free Plan allows 100,000 Worker requests, 100,000 Durable Object
requests and 100,000 SQLite rows written each day, and resets at 00:00 UTC.
Cloudflare counts a WebSocket upgrade as one request. It counts the messages
the host sends to the room at 20 messages per request, and does not count the
messages the room sends to the host or the answers to pings.

A lobby with one guest uses about 6 Worker requests, 12 to 16 Durable Object
requests and 13 to 16 rows written. That is about 6,000 such lobbies a day. A
lobby with two guests uses a little more, about 5,000 a day. A lobby that waits
with nobody joining uses nothing while it waits, however long it stays open.
- **Threat model & privacy:** Public keys are exchanged through this Worker
  without out-of-band fingerprint verification, so encryption protects against
  passive/active eavesdroppers on the network path, **not** a compromised
  signaling Worker. Joining a room also reveals the host's public IP and LAN IP
  candidate to anyone holding the room code (treat join codes like invites).

---

## Deploying to `relay.kjkengine.com`

```bash
cd services/relay-signal
npm install
npx wrangler login
npx wrangler deploy
curl https://relay.kjkengine.com/health
```

Expected response:
```json
{"ok":true,"mode":"stun-only","stun":"stun.cloudflare.com:3478","stun_servers":["stun.cloudflare.com:3478","stun.l.google.com:19302"]}
```

### Recommended Free Edge Protection (Cloudflare Dashboard)
1. **Free WAF Rate Limiting rule** on `kjkengine.com` → **Security → Security rules → Rate limiting rule**:
   - Match: **URI Path** starts with `/v1/rooms`
   - Limit: `40 requests per 10 seconds` → **Block** for `10 seconds` (stopped at Cloudflare's edge before invoking the Worker).
2. **Free WAF Custom rule** (blocks scanners/browsers missing the client header before invoking the Worker):
   - Match: Hostname equals `relay.kjkengine.com` AND URI Path starts with `/v1/` AND `http.request.headers["x-kjk-relay"][0] ne "1"` → **Block**.
3. `workers_dev = false` is set in `wrangler.toml` so attackers cannot bypass your zone WAF via `*.workers.dev`.

---

## Usage with `kjk`

`DEFAULT_RELAY_URL` in `crates/net/src/io/relay.rs` defaults to
`https://relay.kjkengine.com` (overridable via `KJK_RELAY_URL` or `--relay-url`):

```bash
kjk host --stage end_m01aa --relay    # prints e.g. join code: K7P-4MX
kjk join K7P-4MX                      # or code:K7P-4MX
```

## Local Development & Tests

```bash
node --test src/worker.test.mjs
npx wrangler dev --port 8787
```
