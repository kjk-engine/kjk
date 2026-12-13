# `kjk-relay-signal` — Cloudflare Worker + Realtime TURN Signaling Service

This Worker gives `kjk` short multiplayer join codes (`XXX-XXX`) with direct UDP
NAT hole-punching (`stun.cloudflare.com:3478`) and automatic fallback to
Cloudflare Realtime TURN (`turn.cloudflare.com:3478`, **1,000 GB/month free**).

**Zero gameplay traffic passes through this Worker.** It only handles ~4–6 tiny
HTTP requests when a room is created or a player joins, and keeps your
Cloudflare TURN API token private.

---

## 5-Minute Provisioning & Deploy Checklist

### 1. Create a Cloudflare Realtime TURN Key
1. Open the [Cloudflare Dashboard](https://dash.cloudflare.com/) → **Realtime** (or **Calls**) → **TURN** → **Create TURN Key**.
2. Copy both values:
   - **TURN Key ID** (`CF_TURN_KEY_ID`)
   - **API Token** (`CF_TURN_API_TOKEN`)
3. *(Recommended)* Set a billing alert in Cloudflare Billing (e.g. at 800 GB/month; the first 1,000 GB/month of TURN egress is free, and $0.05/GB after).

### 2. Install Wrangler & Log In
```bash
cd services/relay-signal
npm install
npx wrangler login
```

### 3. Store the Two TURN Secrets on the Worker
```bash
npx wrangler secret put CF_TURN_KEY_ID
npx wrangler secret put CF_TURN_API_TOKEN
```

### 4. Deploy the Worker
```bash
npx wrangler deploy
```
Wrangler will print your Worker URL, e.g.:
`https://kjk-relay-signal.<your-subdomain>.workers.dev`

### 5. Verify It Works
```bash
curl https://relay.kjkengine.com/health
```
Expected response:
```json
{"ok":true,"turn_configured":true,"stun":"stun.cloudflare.com:3478"}
```

### 6. Use with `kjk`
`DEFAULT_RELAY_URL` in `crates/net/src/io/relay.rs` defaults to `https://relay.kjkengine.com`, so hosting/joining works out of the box (override with `KJK_RELAY_URL` or `--relay-url` if self-hosting):
- **Host & join with a room code:**
  ```bash
  kjk host --stage end_m01aa --relay
  # prints: join code: K7P-4MX (kjk join K7P-4MX)
  kjk join K7P-4MX
  ```
- **Force TURN relay (to test strict NAT fallback / hide IP):**
  ```bash
  kjk host --stage end_m01aa --relay --relay-only
  kjk join K7P-4MX --relay-only
  ```
- **Run the live end-to-end smoke test (Direct P2P + forced Cloudflare TURN):**
  ```bash
  cargo test -p approved_tests --test relay_e2e relay_live_cloudflare_production -- --ignored --nocapture
  ```

---

## Local Development & Tests

```bash
# Run unit tests (Node 24+, no npm install required):
node --test src/worker.test.mjs

# Run locally with Wrangler (works even without TURN secrets; falls back to STUN-only):
npx wrangler dev --port 8787
KJK_RELAY_URL=http://127.0.0.1:8787 kjk host --relay
```

## Guardrails Configured in `wrangler.toml`
- `MAX_ROOMS_PER_IP_PER_HOUR = "10"` — prevents room spam
- `MAX_JOINS_PER_IP_PER_HOUR = "30"` — prevents code brute-forcing
- `MAX_GUESTS_PER_ROOM = "16"` — caps join attempts per room
- `MAX_DAILY_TURN_MINTS = "2000"` — daily circuit breaker protecting the 1 TB/mo free tier
- `TURN_TTL_SECONDS = "14400"` — 4-hour temporary TURN credentials
- `ROOM_TTL_SECONDS = "10800"` — 3-hour room idle auto-cleanup via Durable Object alarms
