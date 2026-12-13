# `kjk-relay-signal` — $0 Cloudflare STUN Join-Code Signaling Worker

This Worker gives `kjk` short multiplayer join codes (`XXX-XXX`) with direct
peer-to-peer UDP NAT hole-punching (`stun.cloudflare.com:3478`, free and
unlimited) and end-to-end X25519 + ChaCha20-Poly1305 encryption.

- **$0.00 billing guarantee:** No TURN server, no metered bandwidth, no secrets
  required. Runs on **Cloudflare Workers Free Plan**, which hard-stops at
  100,000 requests/day with zero overage billing.
- **Zero gameplay traffic touches this Worker:** It only swaps STUN/LAN UDP
  candidates and X25519 public keys during room setup, using 20-second HTTP
  long-polling and ~1 SQLite write per 90 minutes per active room.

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

### Recommended Free Edge Protection (1 click in Cloudflare Dashboard)
1. **If you previously created a TURN app or TURN secrets:** delete the TURN
   app in Cloudflare Dashboard → **Realtime → TURN Server** and remove any old
   secrets (`npx wrangler secret delete CF_TURN_KEY_ID` / `CF_TURN_API_TOKEN`).
2. **Add a Free WAF Rate Limiting rule** on `kjkengine.com` → **Security → WAF → Rate limiting rules**:
   - Match: Hostname equals `relay.kjkengine.com`
   - Limit: e.g. `30 requests per 10 seconds` → **Block** (stopped at Cloudflare's edge before invoking the Worker).
   - `workers_dev = false` is set in `wrangler.toml` so attackers cannot bypass your zone WAF via `*.workers.dev`.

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
