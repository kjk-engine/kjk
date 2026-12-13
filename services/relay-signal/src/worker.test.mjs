import test from "node:test";
import assert from "node:assert/strict";
import {
  handleRequest,
  normalizeClientIp,
  normalizeCode,
  QuotaGuard,
  RelayRoom,
  validateCandidateAddr,
} from "./index.ts";

class MemoryStorage {
  map = new Map();
  alarmAt = null;
  puts = 0;
  alarms = 0;
  async get(key) {
    const val = this.map.get(key);
    return val === undefined ? undefined : structuredClone(val);
  }
  async put(key, value) {
    this.puts += 1;
    this.map.set(key, structuredClone(value));
  }
  async delete(keyOrKeys) {
    if (Array.isArray(keyOrKeys)) {
      let count = 0;
      for (const k of keyOrKeys) {
        if (this.map.delete(k)) count += 1;
      }
      return count;
    }
    return this.map.delete(keyOrKeys);
  }
  async deleteAll() {
    this.map.clear();
  }
  async setAlarm(ts) {
    this.alarms += 1;
    this.alarmAt = ts;
  }
  async transaction(fn) {
    return await fn(this);
  }
}

function makeNamespace(Ctor) {
  const objects = new Map();
  const storages = new Map();
  return {
    storages,
    idFromName(name) {
      return name;
    },
    get(id) {
      let instance = objects.get(id);
      if (!instance) {
        const storage = new MemoryStorage();
        storages.set(id, storage);
        instance = new Ctor({ storage });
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
    STUN_HOST: "stun.cloudflare.com:3478",
    ROOM_TTL_SECONDS: "10800",
    MAX_ROOMS_PER_IP_PER_HOUR: "5",
    MAX_JOINS_PER_IP_PER_HOUR: "10",
    MAX_OPS_PER_IP_PER_HOUR: "100",
    MAX_GUESTS_PER_ROOM: "4",
    ...overrides,
  };
}

const CLIENT_HEADERS = { "x-kjk-relay": "1" };
const HOST_PUBKEY = "a".repeat(64);
const GUEST_PUBKEY = "b".repeat(64);

test("normalizeCode and normalizeClientIp handle codes and IPv6 /64 collapsing", () => {
  assert.equal(normalizeCode("k7p-4mx"), "K7P-4MX");
  assert.equal(normalizeCode("code:k7p4mx"), "K7P-4MX");
  assert.equal(normalizeCode("O0I1L2"), null);
  assert.equal(normalizeClientIp("2001:db8:abcd:1234::1"), "2001:0db8:abcd:1234::/64");
  assert.equal(normalizeClientIp("2001:db8:abcd:1234:ffff:ffff:ffff:9999"), "2001:0db8:abcd:1234::/64");
  assert.equal(normalizeClientIp("203.0.113.10"), "203.0.113.10");
});

test("validateCandidateAddr rejects privileged ports, broadcast/multicast, and private srflx", () => {
  assert.equal(validateCandidateAddr("203.0.113.10:50001", "srflx"), true);
  assert.equal(validateCandidateAddr("192.168.1.5:50001", "host"), true);
  assert.equal(validateCandidateAddr("192.168.1.5:50001", "srflx"), false);
  assert.equal(validateCandidateAddr("127.0.0.1:50001", "srflx"), false);
  assert.equal(validateCandidateAddr("203.0.113.10:53", "srflx"), false);
  assert.equal(validateCandidateAddr("255.255.255.255:5000", "host"), false);
  assert.equal(validateCandidateAddr("169.254.1.1:5000", "host"), false);
  assert.equal(validateCandidateAddr("224.0.0.1:5000", "host"), false);
});

test("full STUN-only lifecycle with zero-write polls and out-of-order concurrent guests", async () => {
  const env = makeEnv();

  // Missing custom client header rejected before hitting DOs
  const noHeader = await handleRequest(
    new Request("https://relay.kjkengine.com/v1/rooms", { method: "POST" }),
    env
  );
  assert.equal(noHeader.status, 403);

  // Health check works without custom header
  const health = await handleRequest(new Request("https://relay.kjkengine.com/health"), env);
  assert.equal(health.status, 200);
  const healthBody = await health.json();
  assert.equal(healthBody.ok, true);
  assert.equal(healthBody.mode, "stun-only");

  // Create room
  const createRes = await handleRequest(
    new Request("https://relay.kjkengine.com/v1/rooms", {
      method: "POST",
      headers: { ...CLIENT_HEADERS, "cf-connecting-ip": "203.0.113.10" },
    }),
    env
  );
  assert.equal(createRes.status, 201);
  const created = await createRes.json();
  assert.equal(created.ice.stun, "stun.cloudflare.com:3478");
  assert.equal(created.ice.turn, undefined);

  // Host uploads candidates (rejects all-zero pubkey first)
  const badKey = await handleRequest(
    new Request(`https://relay.kjkengine.com/v1/rooms/${created.code}/host`, {
      method: "PUT",
      headers: {
        ...CLIENT_HEADERS,
        authorization: `Bearer ${created.host_token}`,
        "content-type": "application/json",
      },
      body: JSON.stringify({ pubkey: "0".repeat(64), candidates: [] }),
    }),
    env
  );
  assert.equal(badKey.status, 400);

  const hostPut = await handleRequest(
    new Request(`https://relay.kjkengine.com/v1/rooms/${created.code}/host`, {
      method: "PUT",
      headers: {
        ...CLIENT_HEADERS,
        authorization: `Bearer ${created.host_token}`,
        "content-type": "application/json",
      },
      body: JSON.stringify({
        pubkey: HOST_PUBKEY,
        candidates: [
          { kind: "srflx", addr: "203.0.113.10:50001" },
          { kind: "host", addr: "192.168.1.10:50001" },
        ],
      }),
    }),
    env
  );
  assert.equal(hostPut.status, 200);

  // Verify polling performs ZERO SQLite writes in BOTH RelayRoom and QuotaGuard
  const roomStorage = env.RELAY_ROOM.storages.get(created.code);
  const putsBeforePoll = roomStorage.puts;
  const poll0 = await handleRequest(
    new Request(`https://relay.kjkengine.com/v1/rooms/${created.code}/poll?after=0`, {
      headers: {
        ...CLIENT_HEADERS,
        "cf-connecting-ip": "203.0.113.10",
        authorization: `Bearer ${created.host_token}`,
      },
    }),
    env
  );
  assert.equal(poll0.status, 200);
  const poll0Body = await poll0.json();
  assert.equal(poll0Body.cursor, 0);
  assert.equal(roomStorage.puts, putsBeforePoll, "poll should not rewrite room while TTL is fresh");
  const opsQuotaStorage = env.QUOTA_GUARD.storages.get("ops:203.0.113.10");
  assert.equal(opsQuotaStorage.puts, 0, "ops quota must stay in memory with zero SQLite writes");

  // Concurrent joins completing out of order: guest 1 joins, guest 2 joins & becomes ready first.
  const join1Res = await handleRequest(
    new Request(`https://relay.kjkengine.com/v1/rooms/${created.code}/join`, {
      method: "POST",
      headers: { ...CLIENT_HEADERS, "cf-connecting-ip": "203.0.113.20" },
    }),
    env
  );
  assert.equal(join1Res.status, 200);
  const joined1 = await join1Res.json();
  assert.equal(joined1.guest_id, 1);

  const join2Res = await handleRequest(
    new Request(`https://relay.kjkengine.com/v1/rooms/${created.code}/join`, {
      method: "POST",
      headers: { ...CLIENT_HEADERS, "cf-connecting-ip": "203.0.113.21" },
    }),
    env
  );
  assert.equal(join2Res.status, 200);
  const joined2 = await join2Res.json();
  assert.equal(joined2.guest_id, 2);

  // Guest 2 posts candidates BEFORE guest 1
  const cand2Res = await handleRequest(
    new Request(`https://relay.kjkengine.com/v1/rooms/${created.code}/guests/2/candidates`, {
      method: "POST",
      headers: {
        ...CLIENT_HEADERS,
        "cf-connecting-ip": "203.0.113.21",
        authorization: `Bearer ${joined2.guest_token}`,
        "content-type": "application/json",
      },
      body: JSON.stringify({
        pubkey: "c".repeat(64),
        candidates: [{ kind: "srflx", addr: "203.0.113.21:51235" }],
      }),
    }),
    env
  );
  assert.equal(cand2Res.status, 200);

  // Host polls with after=0 -> gets guest 2 with ready_seq=1, cursor=1
  const poll1Res = await handleRequest(
    new Request(`https://relay.kjkengine.com/v1/rooms/${created.code}/poll?after=0`, {
      headers: {
        ...CLIENT_HEADERS,
        "cf-connecting-ip": "203.0.113.10",
        authorization: `Bearer ${created.host_token}`,
      },
    }),
    env
  );
  assert.equal(poll1Res.status, 200);
  const poll1Body = await poll1Res.json();
  assert.equal(poll1Body.guests.length, 1);
  assert.equal(poll1Body.guests[0].guest_id, 2);
  assert.equal(poll1Body.guests[0].ready_seq, 1);
  assert.equal(poll1Body.cursor, 1);

  // Now guest 1 posts candidates -> gets ready_seq=2; host polling with after=1 MUST receive guest 1!
  const cand1Res = await handleRequest(
    new Request(`https://relay.kjkengine.com/v1/rooms/${created.code}/guests/1/candidates`, {
      method: "POST",
      headers: {
        ...CLIENT_HEADERS,
        "cf-connecting-ip": "203.0.113.20",
        authorization: `Bearer ${joined1.guest_token}`,
        "content-type": "application/json",
      },
      body: JSON.stringify({
        pubkey: GUEST_PUBKEY,
        candidates: [{ kind: "srflx", addr: "203.0.113.20:51234" }],
      }),
    }),
    env
  );
  assert.equal(cand1Res.status, 200);

  const poll2Res = await handleRequest(
    new Request(`https://relay.kjkengine.com/v1/rooms/${created.code}/poll?after=1`, {
      headers: {
        ...CLIENT_HEADERS,
        "cf-connecting-ip": "203.0.113.10",
        authorization: `Bearer ${created.host_token}`,
      },
    }),
    env
  );
  assert.equal(poll2Res.status, 200);
  const poll2Body = await poll2Res.json();
  assert.equal(poll2Body.guests.length, 1);
  assert.equal(poll2Body.guests[0].guest_id, 1);
  assert.equal(poll2Body.guests[0].ready_seq, 2);
  assert.equal(poll2Body.cursor, 2);

  // Oversized JSON body without Content-Length is rejected
  const hugeBody = new ReadableStream({
    start(controller) {
      controller.enqueue(new TextEncoder().encode("x".repeat(5000)));
      controller.close();
    },
  });
  const bigRes = await handleRequest(
    new Request(`https://relay.kjkengine.com/v1/rooms/${created.code}/host`, {
      method: "PUT",
      headers: {
        ...CLIENT_HEADERS,
        "cf-connecting-ip": "203.0.113.10",
        authorization: `Bearer ${created.host_token}`,
        "content-type": "application/json",
      },
      body: hugeBody,
      duplex: "half",
    }),
    env
  );
  assert.equal(bigRes.status, 400);

  // Delete room
  const delRes = await handleRequest(
    new Request(`https://relay.kjkengine.com/v1/rooms/${created.code}`, {
      method: "DELETE",
      headers: { ...CLIENT_HEADERS, authorization: `Bearer ${created.host_token}` },
    }),
    env
  );
  assert.equal(delRes.status, 200);
});

test("room full returns 409 and delivered guests are pruned on later joins", async () => {
  const env = makeEnv({ MAX_GUESTS_PER_ROOM: "2" });
  const created = await (
    await handleRequest(
      new Request("https://relay.kjkengine.com/v1/rooms", {
        method: "POST",
        headers: { ...CLIENT_HEADERS, "cf-connecting-ip": "203.0.113.50" },
      }),
      env
    )
  ).json();
  await handleRequest(
    new Request(`https://relay.kjkengine.com/v1/rooms/${created.code}/host`, {
      method: "PUT",
      headers: {
        ...CLIENT_HEADERS,
        "cf-connecting-ip": "203.0.113.50",
        authorization: `Bearer ${created.host_token}`,
        "content-type": "application/json",
      },
      body: JSON.stringify({ pubkey: HOST_PUBKEY, candidates: [] }),
    }),
    env
  );

  // Fill 2 pending guest slots -> 3rd returns 409 Conflict ("room is full")
  const g1 = await (
    await handleRequest(
      new Request(`https://relay.kjkengine.com/v1/rooms/${created.code}/join`, {
        method: "POST",
        headers: { ...CLIENT_HEADERS, "cf-connecting-ip": "203.0.113.51" },
      }),
      env
    )
  ).json();
  await handleRequest(
    new Request(`https://relay.kjkengine.com/v1/rooms/${created.code}/join`, {
      method: "POST",
      headers: { ...CLIENT_HEADERS, "cf-connecting-ip": "203.0.113.52" },
    }),
    env
  );
  const fullRes = await handleRequest(
    new Request(`https://relay.kjkengine.com/v1/rooms/${created.code}/join`, {
      method: "POST",
      headers: { ...CLIENT_HEADERS, "cf-connecting-ip": "203.0.113.53" },
    }),
    env
  );
  assert.equal(fullRes.status, 409);

  // Guest 1 posts candidates, host polls & advances cursor -> guest 1 is delivered & prunable!
  await handleRequest(
    new Request(`https://relay.kjkengine.com/v1/rooms/${created.code}/guests/${g1.guest_id}/candidates`, {
      method: "POST",
      headers: {
        ...CLIENT_HEADERS,
        "cf-connecting-ip": "203.0.113.51",
        authorization: `Bearer ${g1.guest_token}`,
        "content-type": "application/json",
      },
      body: JSON.stringify({ pubkey: GUEST_PUBKEY, candidates: [] }),
    }),
    env
  );
  const p1 = await (
    await handleRequest(
      new Request(`https://relay.kjkengine.com/v1/rooms/${created.code}/poll?after=0`, {
        headers: {
          ...CLIENT_HEADERS,
          "cf-connecting-ip": "203.0.113.50",
          authorization: `Bearer ${created.host_token}`,
        },
      }),
      env
    )
  ).json();
  assert.equal(p1.cursor, 1);
  // Host acknowledges cursor=1 on next poll
  await handleRequest(
    new Request(`https://relay.kjkengine.com/v1/rooms/${created.code}/poll?after=1`, {
      headers: {
        ...CLIENT_HEADERS,
        "cf-connecting-ip": "203.0.113.50",
        authorization: `Bearer ${created.host_token}`,
      },
    }),
    env
  );
  // Now another join succeeds because guest 1 was already delivered!
  const retryJoin = await handleRequest(
    new Request(`https://relay.kjkengine.com/v1/rooms/${created.code}/join`, {
      method: "POST",
      headers: { ...CLIENT_HEADERS, "cf-connecting-ip": "203.0.113.53" },
    }),
    env
  );
  assert.equal(retryJoin.status, 200);
});

test("IPv6 /64 collapsing blocks rate-limit bypass across rotated host bits and sets Retry-After", async () => {
  const env = makeEnv({ MAX_ROOMS_PER_IP_PER_HOUR: "2" });
  for (let i = 1; i <= 2; i++) {
    const r = await handleRequest(
      new Request("https://relay.kjkengine.com/v1/rooms", {
        method: "POST",
        headers: { ...CLIENT_HEADERS, "cf-connecting-ip": `2001:db8:1:2::${i}` },
      }),
      env
    );
    assert.equal(r.status, 201);
  }
  const blocked = await handleRequest(
    new Request("https://relay.kjkengine.com/v1/rooms", {
      method: "POST",
      headers: { ...CLIENT_HEADERS, "cf-connecting-ip": "2001:db8:1:2:9999:aaaa::ff" },
    }),
    env
  );
  assert.equal(blocked.status, 429);
  assert.ok(Number(blocked.headers.get("retry-after")) > 0, "429 should include Retry-After");
});
