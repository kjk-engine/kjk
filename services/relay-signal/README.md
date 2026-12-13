# `kjk-relay-signal` — $0 Cloudflare STUN Join-Code Signaling Worker

This Worker gives `kjk` short multiplayer join codes (`XXX-XXX`) with direct
peer-to-peer UDP NAT hole-punching (`stun.cloudflare.com:3478`, free and
unlimited) and X25519 + ChaCha20-Poly1305 encryption.

- **$0.00 billing guarantee (Workers Free Plan):** No TURN server, no metered
  bandwidth, and no paid secrets. **Keep this Cloudflare account on the Workers
  Free Plan**, which hard-stops at 100,000 requests/day with zero overage
  billing. (Upgrading the account to Workers Paid removes the hard stop and
  bills usage without a cap.)
- **Zero gameplay traffic touches this Worker:** It only swaps STUN/LAN UDP
  candidates and ephemeral X25519 public keys. Hosts use instant short-polls
  with adaptive backoff (`1.5s -> 5s -> 15s`, and a 60s heartbeat while all
  seats are active so room TTL extends and dropped guests can reconnect), zero
  Durable Object wall-clock sleep, in-memory `ops` rate
  limiting, and lazy room TTL writes (~1 SQLite write per 90 minutes).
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
{"ok":true,"mode":"stun-only","stun":"stun.cloudflare.com:3478"}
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
