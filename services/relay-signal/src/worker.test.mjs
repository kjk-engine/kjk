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

test("full STUN-only lifecycle with zero-write polls and immediate long-poll wakeup", async () => {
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

  // Verify polling performs ZERO SQLite writes while plenty of TTL remains
  const roomStorage = env.RELAY_ROOM.storages.get(created.code);
  const putsBeforePoll = roomStorage.puts;
  const poll0 = await handleRequest(
    new Request(`https://relay.kjkengine.com/v1/rooms/${created.code}/poll?after=0`, {
      headers: { ...CLIENT_HEADERS, authorization: `Bearer ${created.host_token}` },
    }),
    env
  );
  assert.equal(poll0.status, 200);
  assert.equal(roomStorage.puts, putsBeforePoll, "poll should not rewrite room while TTL is fresh");

  // Start a 5s long-poll, then have a guest join + post candidates 25ms later -> wakes immediately!
  const tStart = Date.now();
  const longPollPromise = handleRequest(
    new Request(`https://relay.kjkengine.com/v1/rooms/${created.code}/poll?after=0&wait=5`, {
      headers: { ...CLIENT_HEADERS, authorization: `Bearer ${created.host_token}` },
    }),
    env
  );

  await new Promise((r) => setTimeout(r, 25));
  const joinRes = await handleRequest(
    new Request(`https://relay.kjkengine.com/v1/rooms/${created.code}/join`, {
      method: "POST",
      headers: { ...CLIENT_HEADERS, "cf-connecting-ip": "203.0.113.20" },
    }),
    env
  );
  assert.equal(joinRes.status, 200);
  const joined = await joinRes.json();

  const candRes = await handleRequest(
    new Request(`https://relay.kjkengine.com/v1/rooms/${created.code}/guests/1/candidates`, {
      method: "POST",
      headers: {
        ...CLIENT_HEADERS,
        authorization: `Bearer ${joined.guest_token}`,
        "content-type": "application/json",
      },
      body: JSON.stringify({
        pubkey: GUEST_PUBKEY,
        candidates: [{ kind: "srflx", addr: "203.0.113.20:51234" }],
      }),
    }),
    env
  );
  assert.equal(candRes.status, 200);

  const pollRes = await longPollPromise;
  const elapsedMs = Date.now() - tStart;
  assert.equal(pollRes.status, 200);
  const pollBody = await pollRes.json();
  assert.equal(pollBody.guests.length, 1);
  assert.equal(pollBody.guests[0].guest_id, 1);
  assert.ok(elapsedMs < 1500, `long-poll should wake immediately, took ${elapsedMs}ms`);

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

test("IPv6 /64 collapsing blocks rate-limit bypass across rotated host bits", async () => {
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
});
