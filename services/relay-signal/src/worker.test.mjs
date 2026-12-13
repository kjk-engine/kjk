import test from "node:test";
import assert from "node:assert/strict";
import { handleRequest, normalizeCode, QuotaGuard, RelayRoom } from "./index.ts";

class MemoryStorage {
  map = new Map();
  alarmAt = null;
  async get(key) {
    const val = this.map.get(key);
    return val === undefined ? undefined : structuredClone(val);
  }
  async put(key, value) {
    this.map.set(key, structuredClone(value));
  }
  async deleteAll() {
    this.map.clear();
  }
  async setAlarm(ts) {
    this.alarmAt = ts;
  }
}

function makeNamespace(Ctor) {
  const objects = new Map();
  return {
    idFromName(name) {
      return name;
    },
    get(id) {
      let instance = objects.get(id);
      if (!instance) {
        instance = new Ctor({ storage: new MemoryStorage() });
        objects.set(id, instance);
      }
      return {
        fetch(url, init) {
          return instance.fetch(new Request(url, init));
        },
      };
    },
  };
}

function makeEnv(overrides = {}) {
  return {
    RELAY_ROOM: makeNamespace(RelayRoom),
    QUOTA_GUARD: makeNamespace(QuotaGuard),
    CF_TURN_KEY_ID: "test-key-id",
    CF_TURN_API_TOKEN: "test-api-token",
    STUN_HOST: "stun.cloudflare.com:3478",
    TURN_HOST: "turn.cloudflare.com:3478",
    TURN_TTL_SECONDS: "14400",
    ROOM_TTL_SECONDS: "10800",
    MAX_ROOMS_PER_IP_PER_HOUR: "5",
    MAX_JOINS_PER_IP_PER_HOUR: "10",
    MAX_GUESTS_PER_ROOM: "4",
    MAX_DAILY_TURN_MINTS: "20",
    ...overrides,
  };
}

function mockTurnFetch() {
  let count = 0;
  return async (url, init) => {
    count += 1;
    assert.match(
      String(url),
      /rtc\.live\.cloudflare\.com\/v1\/turn\/keys\/test-key-id\/credentials\/generate-ice-servers$/
    );
    assert.equal(init.headers.authorization, "Bearer test-api-token");
    return new Response(
      JSON.stringify({
        iceServers: [
          {
            urls: ["stun:stun.cloudflare.com:3478", "stun:stun.cloudflare.com:53"],
          },
          {
            urls: [
              "turn:turn.cloudflare.com:3478?transport=udp",
              "turn:turn.cloudflare.com:53?transport=udp",
              "turn:turn.cloudflare.com:3478?transport=tcp",
            ],
            username: `user-${count}`,
            credential: `cred-${count}`,
          },
        ],
      }),
      { status: 201, headers: { "content-type": "application/json" } }
    );
  };
}

const HOST_PUBKEY = "a".repeat(64);
const GUEST_PUBKEY = "b".repeat(64);

test("normalizeCode strips prefix, dashes, whitespace, and rejects ambiguous chars", () => {
  assert.equal(normalizeCode("k7p-4mx"), "K7P-4MX");
  assert.equal(normalizeCode("code:k7p4mx"), "K7P-4MX");
  assert.equal(normalizeCode("  K7P 4MX "), "K7P-4MX");
  assert.equal(normalizeCode("O0I1L2"), null);
  assert.equal(normalizeCode("SHORT"), null);
});

test("full room lifecycle: create -> host candidates -> join -> guest candidates -> poll -> delete", async () => {
  const env = makeEnv();
  const turnFetch = mockTurnFetch();

  // Health check
  const health = await handleRequest(new Request("https://relay.example/health"), env, turnFetch);
  assert.equal(health.status, 200);
  const healthBody = await health.json();
  assert.equal(healthBody.ok, true);
  assert.equal(healthBody.turn_configured, true);

  // Create room
  const createRes = await handleRequest(
    new Request("https://relay.example/v1/rooms", {
      method: "POST",
      headers: { "cf-connecting-ip": "203.0.113.10" },
    }),
    env,
    turnFetch
  );
  assert.equal(createRes.status, 201);
  const created = await createRes.json();
  assert.match(created.code, /^[23456789ABCDEFGHJKMNPQRSTUVWXYZ]{3}-[23456789ABCDEFGHJKMNPQRSTUVWXYZ]{3}$/);
  assert.equal(created.ice.turn, "turn.cloudflare.com:3478");
  assert.equal(created.ice.username, "user-1");

  // Join before host posts candidates -> 409
  const earlyJoin = await handleRequest(
    new Request(`https://relay.example/v1/rooms/${created.code}/join`, {
      method: "POST",
      headers: { "cf-connecting-ip": "203.0.113.20" },
    }),
    env,
    turnFetch
  );
  assert.equal(earlyJoin.status, 409);

  // Host uploads candidates & pubkey
  const hostPut = await handleRequest(
    new Request(`https://relay.example/v1/rooms/${created.code}/host`, {
      method: "PUT",
      headers: {
        authorization: `Bearer ${created.host_token}`,
        "content-type": "application/json",
      },
      body: JSON.stringify({
        pubkey: HOST_PUBKEY,
        candidates: [
          { kind: "srflx", addr: "203.0.113.10:50001" },
          { kind: "relay", addr: "198.51.100.1:40001" },
        ],
      }),
    }),
    env,
    turnFetch
  );
  assert.equal(hostPut.status, 200);

  // Guest joins using lowercase unhyphenated code
  const joinRes = await handleRequest(
    new Request(`https://relay.example/v1/rooms/${created.code.replace("-", "").toLowerCase()}/join`, {
      method: "POST",
      headers: { "cf-connecting-ip": "203.0.113.20" },
    }),
    env,
    turnFetch
  );
  assert.equal(joinRes.status, 200);
  const joined = await joinRes.json();
  assert.equal(joined.guest_id, 1);
  assert.equal(joined.host_pubkey, HOST_PUBKEY);
  assert.equal(joined.host_candidates.length, 2);
  assert.equal(joined.ice.username, "user-2");

  // Poll before guest posts candidates -> empty
  const pollEmpty = await handleRequest(
    new Request(`https://relay.example/v1/rooms/${created.code}/poll?after=0`, {
      headers: { authorization: `Bearer ${created.host_token}` },
    }),
    env,
    turnFetch
  );
  assert.equal(pollEmpty.status, 200);
  assert.deepEqual((await pollEmpty.json()).guests, []);

  // Guest submits candidates
  const guestPost = await handleRequest(
    new Request(`https://relay.example/v1/rooms/${created.code}/guests/1/candidates`, {
      method: "POST",
      headers: {
        authorization: `Bearer ${joined.guest_token}`,
        "content-type": "application/json",
      },
      body: JSON.stringify({
        pubkey: GUEST_PUBKEY,
        candidates: [{ kind: "srflx", addr: "203.0.113.20:51234" }],
      }),
    }),
    env,
    turnFetch
  );
  assert.equal(guestPost.status, 200);

  // Host polls and receives guest 1
  const pollHit = await handleRequest(
    new Request(`https://relay.example/v1/rooms/${created.code}/poll?after=0`, {
      headers: { authorization: `Bearer ${created.host_token}` },
    }),
    env,
    turnFetch
  );
  assert.equal(pollHit.status, 200);
  const pollBody = await pollHit.json();
  assert.equal(pollBody.guests.length, 1);
  assert.equal(pollBody.guests[0].guest_id, 1);
  assert.equal(pollBody.guests[0].pubkey, GUEST_PUBKEY);
  assert.equal(pollBody.guests[0].candidates[0].addr, "203.0.113.20:51234");

  // Delete room
  const delRes = await handleRequest(
    new Request(`https://relay.example/v1/rooms/${created.code}`, {
      method: "DELETE",
      headers: { authorization: `Bearer ${created.host_token}` },
    }),
    env,
    turnFetch
  );
  assert.equal(delRes.status, 200);

  // Subsequent join gets 404
  const afterDel = await handleRequest(
    new Request(`https://relay.example/v1/rooms/${created.code}/join`, {
      method: "POST",
      headers: { "cf-connecting-ip": "203.0.113.20" },
    }),
    env,
    turnFetch
  );
  assert.equal(afterDel.status, 404);
});

test("rate limits and daily TURN credential budget enforce caps", async () => {
  const env = makeEnv({ MAX_ROOMS_PER_IP_PER_HOUR: "2", MAX_DAILY_TURN_MINTS: "3" });
  const turnFetch = mockTurnFetch();

  for (let i = 0; i < 2; i++) {
    const r = await handleRequest(
      new Request("https://relay.example/v1/rooms", {
        method: "POST",
        headers: { "cf-connecting-ip": "198.51.100.5" },
      }),
      env,
      turnFetch
    );
    assert.equal(r.status, 201);
  }

  // 3rd room from same IP blocked by per-IP rate limit
  const blockedIp = await handleRequest(
    new Request("https://relay.example/v1/rooms", {
      method: "POST",
      headers: { "cf-connecting-ip": "198.51.100.5" },
    }),
    env,
    turnFetch
  );
  assert.equal(blockedIp.status, 429);

  // Another IP gets the 3rd TURN mint, then 4th hits daily budget
  const third = await handleRequest(
    new Request("https://relay.example/v1/rooms", {
      method: "POST",
      headers: { "cf-connecting-ip": "198.51.100.6" },
    }),
    env,
    turnFetch
  );
  assert.equal(third.status, 201);

  const overBudget = await handleRequest(
    new Request("https://relay.example/v1/rooms", {
      method: "POST",
      headers: { "cf-connecting-ip": "198.51.100.7" },
    }),
    env,
    turnFetch
  );
  assert.equal(overBudget.status, 503);
});
