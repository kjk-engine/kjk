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

// --- Stand-ins for the Workers runtime -------------------------------------

// Tests set `clockMs` to move time; `null` is the real clock.
let clockMs = null;
const realDateNow = Date.now;
Date.now = () => clockMs ?? realDateNow();

const WS_OPEN = 1;
const WS_CLOSED = 3;

class FakeSocket {
  readyState = WS_OPEN;
  tags = [];
  sent = [];
  attachment = null;
  closedWith = null;
  send(message) {
    if (this.readyState !== WS_OPEN) throw new Error("socket is closed");
    this.sent.push(message);
  }
  close(code, reason) {
    if (this.readyState === WS_CLOSED) throw new Error("socket is already closed");
    this.readyState = WS_CLOSED;
    this.closedWith = { code, reason };
  }
  serializeAttachment(value) {
    this.attachment = structuredClone(value);
  }
  deserializeAttachment() {
    return this.attachment === null ? null : structuredClone(this.attachment);
  }
  messages() {
    return this.sent.map((m) => JSON.parse(m));
  }
}

globalThis.WebSocketPair = class {
  constructor() {
    this[0] = new FakeSocket();
    this[1] = new FakeSocket();
  }
};

// Node's Response refuses status 101, which a Worker returns for an upgrade.
const NativeResponse = globalThis.Response;
globalThis.Response = class extends NativeResponse {
  constructor(body, init) {
    if (init && init.status === 101) {
      super(null, { ...init, status: 200 });
      this.upgradeStatus = 101;
      this.webSocket = init.webSocket;
    } else {
      super(body, init);
    }
  }
  get status() {
    return this.upgradeStatus ?? super.status;
  }
};

class MemoryStorage {
  map = new Map();
  alarmAt = null;
  puts = 0;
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
    this.alarmAt = ts;
  }
  async getAlarm() {
    return this.alarmAt;
  }
  async deleteAlarm() {
    this.alarmAt = null;
  }
  async transaction(fn) {
    return await fn(this);
  }
}

function makeState(storage) {
  const sockets = [];
  return {
    storage,
    sockets,
    acceptWebSocket(ws, tags = []) {
      ws.tags = tags;
      sockets.push(ws);
    },
    getWebSockets(tag) {
      return sockets.filter((ws) => ws.readyState !== WS_CLOSED && (!tag || ws.tags.includes(tag)));
    },
  };
}

function makeNamespace(Ctor, envRef) {
  const objects = new Map();
  const states = new Map();
  return {
    objects,
    states,
    storages: {
      get: (id) => states.get(id)?.storage,
    },
    idFromName(name) {
      return name;
    },
    get(id) {
      let instance = objects.get(id);
      if (!instance) {
        const state = makeState(new MemoryStorage());
        states.set(id, state);
        instance = new Ctor(state, envRef.env);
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
  const envRef = {};
  envRef.env = {
    RELAY_ROOM: makeNamespace(RelayRoom, envRef),
    QUOTA_GUARD: makeNamespace(QuotaGuard, envRef),
    STUN_HOSTS: "stun.cloudflare.com:3478,stun.l.google.com:19302",
    ROOM_TTL_SECONDS: "10800",
    MAX_ROOMS_PER_IP_PER_HOUR: "5",
    MAX_JOINS_PER_IP_PER_HOUR: "10",
    MAX_OPS_PER_IP_PER_HOUR: "100",
    MAX_GUESTS_PER_ROOM: "4",
    ...overrides,
  };
  return envRef.env;
}

// --- Client helpers ----------------------------------------------------------

const BASE = "https://relay.kjkengine.com";
const HOST_IP = "203.0.113.10";
const HOST_PUBKEY = "a".repeat(64);
const GUEST_PUBKEY = "b".repeat(64);
const HOST_CANDIDATES = [
  { kind: "srflx", addr: "203.0.113.10:50001" },
  { kind: "host", addr: "192.168.1.10:50001" },
];

function call(env, method, path, { ip = HOST_IP, token, body, headers = {} } = {}) {
  const init = {
    method,
    headers: {
      "x-kjk-relay": "1",
      "cf-connecting-ip": ip,
      ...(token ? { authorization: `Bearer ${token}` } : {}),
      ...(body !== undefined ? { "content-type": "application/json" } : {}),
      ...headers,
    },
  };
  if (body !== undefined) init.body = JSON.stringify(body);
  return handleRequest(new Request(`${BASE}${path}`, init), env);
}

async function createRoom(env, { ip = HOST_IP, candidates = HOST_CANDIDATES } = {}) {
  const res = await call(env, "POST", "/v1/rooms", { ip });
  assert.equal(res.status, 201);
  const room = await res.json();
  const put = await call(env, "PUT", `/v1/rooms/${room.code}/host`, {
    ip,
    token: room.host_token,
    body: { pubkey: HOST_PUBKEY, candidates },
  });
  assert.equal(put.status, 200);
  return room;
}

function connectHost(env, room, { after = 0, token = room.host_token, upgrade = true } = {}) {
  return call(env, "GET", `/v1/rooms/${room.code}/host/ws?after=${after}`, {
    token,
    headers: upgrade ? { upgrade: "websocket" } : {},
  });
}

/** The room's server-side host sockets, oldest first. */
function hostSockets(env, room) {
  return env.RELAY_ROOM.states.get(room.code).sockets;
}

function roomObject(env, room) {
  return env.RELAY_ROOM.objects.get(room.code);
}

function roomStorage(env, room) {
  return env.RELAY_ROOM.states.get(room.code).storage;
}

async function joinGuest(env, room, ip) {
  const res = await call(env, "POST", `/v1/rooms/${room.code}/join`, { ip });
  return { res, guest: res.status === 200 ? await res.json() : null };
}

function postCandidates(env, room, guest, ip, candidates = [{ kind: "srflx", addr: `${ip}:51234` }]) {
  return call(env, "POST", `/v1/rooms/${room.code}/guests/${guest.guest_id}/candidates`, {
    ip,
    token: guest.guest_token,
    body: { pubkey: GUEST_PUBKEY, candidates },
  });
}

async function readyGuest(env, room, ip) {
  const { guest } = await joinGuest(env, room, ip);
  assert.ok(guest, "join should succeed");
  const res = await postCandidates(env, room, guest, ip);
  assert.equal(res.status, 200);
  return guest;
}

function guestIds(socket) {
  return socket
    .messages()
    .filter((m) => m.type === "guest")
    .map((m) => m.guest_id);
}

// --- Tests -------------------------------------------------------------------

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

test("health and room creation list every STUN server, and API calls need the client header", async () => {
  const env = makeEnv();
  const noHeader = await handleRequest(new Request(`${BASE}/v1/rooms`, { method: "POST" }), env);
  assert.equal(noHeader.status, 403);

  const health = await handleRequest(new Request(`${BASE}/health`), env);
  assert.equal(health.status, 200);
  const healthBody = await health.json();
  assert.equal(healthBody.mode, "stun-only");
  assert.deepEqual(healthBody.stun_servers, ["stun.cloudflare.com:3478", "stun.l.google.com:19302"]);

  const created = await (await call(env, "POST", "/v1/rooms")).json();
  assert.equal(created.ice.stun, "stun.cloudflare.com:3478");
  assert.deepEqual(created.ice.stun_servers, ["stun.cloudflare.com:3478", "stun.l.google.com:19302"]);
  assert.equal(created.ice.turn, undefined);

  // With only the old single-server setting, that server is the whole list.
  const legacy = makeEnv({ STUN_HOSTS: undefined, STUN_HOST: "stun.example.com:3478" });
  const legacyRoom = await (await call(legacy, "POST", "/v1/rooms")).json();
  assert.deepEqual(legacyRoom.ice.stun_servers, ["stun.example.com:3478"]);
});

test("the host socket needs an upgrade, the host token and the host key", async () => {
  const env = makeEnv();
  const created = await (await call(env, "POST", "/v1/rooms")).json();

  // Before the host sends its key, the room is not ready for its socket.
  assert.equal((await connectHost(env, created)).status, 409);

  const put = await call(env, "PUT", `/v1/rooms/${created.code}/host`, {
    token: created.host_token,
    body: { pubkey: "0".repeat(64), candidates: [] },
  });
  assert.equal(put.status, 400, "an all-zero key is refused");
  await call(env, "PUT", `/v1/rooms/${created.code}/host`, {
    token: created.host_token,
    body: { pubkey: HOST_PUBKEY, candidates: HOST_CANDIDATES },
  });

  assert.equal((await connectHost(env, created, { upgrade: false })).status, 426);
  assert.equal((await connectHost(env, created, { token: "c".repeat(64) })).status, 403);
  assert.equal((await connectHost(env, { ...created, code: "ZZZ-ZZZ" })).status, 403);
  const ok = await connectHost(env, created);
  assert.equal(ok.status, 101);
  assert.ok(ok.webSocket, "the upgrade hands back the client end");
  assert.equal(hostSockets(env, created).length, 1);

  // The old polling route is gone.
  const poll = await call(env, "GET", `/v1/rooms/${created.code}/poll?after=0`, {
    token: created.host_token,
  });
  assert.equal(poll.status, 404);
});

test("a ready guest reaches the connected host at once, in the order guests became ready", async () => {
  const env = makeEnv();
  const room = await createRoom(env);
  assert.equal((await connectHost(env, room)).status, 101);
  const [socket] = hostSockets(env, room);

  const { guest: first } = await joinGuest(env, room, "203.0.113.20");
  const { guest: second } = await joinGuest(env, room, "203.0.113.21");
  assert.equal((await postCandidates(env, room, second, "203.0.113.21")).status, 200);
  assert.equal((await postCandidates(env, room, first, "203.0.113.20")).status, 200);

  const messages = socket.messages();
  assert.deepEqual(
    messages.map((m) => [m.guest_id, m.ready_seq]),
    [
      [2, 1],
      [1, 2],
    ]
  );
  assert.equal(messages[0].pubkey, GUEST_PUBKEY);
  assert.deepEqual(messages[0].candidates, [{ kind: "srflx", addr: "203.0.113.21:51234" }]);

  // The rate limit for host calls stays in memory.
  assert.equal(env.QUOTA_GUARD.storages.get(`ops:${HOST_IP}`).puts, 0);

  // An oversized body is refused.
  const hugeBody = new ReadableStream({
    start(controller) {
      controller.enqueue(new TextEncoder().encode("x".repeat(5000)));
      controller.close();
    },
  });
  const big = await handleRequest(
    new Request(`${BASE}/v1/rooms/${room.code}/host`, {
      method: "PUT",
      headers: {
        "x-kjk-relay": "1",
        authorization: `Bearer ${room.host_token}`,
        "content-type": "application/json",
      },
      body: hugeBody,
      duplex: "half",
    }),
    env
  );
  assert.equal(big.status, 400);
});

test("a host that connects or reconnects gets the guests it has not seen yet", async () => {
  const env = makeEnv();
  const room = await createRoom(env);

  // A guest ready before the host's socket is open waits in the backlog.
  await readyGuest(env, room, "203.0.113.20");
  assert.equal((await connectHost(env, room)).status, 101);
  const first = hostSockets(env, room)[0];
  assert.deepEqual(guestIds(first), [1]);

  await readyGuest(env, room, "203.0.113.21");
  assert.deepEqual(guestIds(first), [1, 2]);

  // A reconnect that saw guest 1 gets guest 2 again, and the older socket closes.
  assert.equal((await connectHost(env, room, { after: 1 })).status, 101);
  const second = hostSockets(env, room)[1];
  assert.deepEqual(guestIds(second), [2]);
  assert.equal(first.readyState, WS_CLOSED);
  assert.equal(first.closedWith.code, 1000);

  // The replaced socket's close does not start the room's reconnect wait.
  const storage = roomStorage(env, room);
  const alarmBefore = storage.alarmAt;
  await roomObject(env, room).webSocketClose(first, 1000, "replaced", true);
  assert.equal(storage.alarmAt, alarmBefore);
});

test("acknowledged guests are pruned, so a full room takes new guests again", async () => {
  const env = makeEnv({ MAX_GUESTS_PER_ROOM: "2" });
  const room = await createRoom(env, { ip: "203.0.113.50", candidates: [] });
  assert.equal((await connectHost(env, room)).status, 101);
  const [socket] = hostSockets(env, room);

  const { guest: g1 } = await joinGuest(env, room, "203.0.113.51");
  await joinGuest(env, room, "203.0.113.52");
  assert.equal((await joinGuest(env, room, "203.0.113.53")).res.status, 409);

  await postCandidates(env, room, g1, "203.0.113.51", []);
  assert.deepEqual(guestIds(socket), [1]);
  // Until the host acknowledges guest 1, the room is still full.
  assert.equal((await joinGuest(env, room, "203.0.113.53")).res.status, 409);

  const object = roomObject(env, room);
  await object.webSocketMessage(socket, JSON.stringify({ type: "ack", seq: 1 }));
  assert.equal((await joinGuest(env, room, "203.0.113.53")).res.status, 200);

  // A lower or malformed ack changes nothing.
  await object.webSocketMessage(socket, JSON.stringify({ type: "ack", seq: 0 }));
  await object.webSocketMessage(socket, "{not json");
  assert.equal(socket.deserializeAttachment().acked, 1);
});

test("the host can replace its candidates over the socket, at most once per 15 seconds", async () => {
  const env = makeEnv();
  const room = await createRoom(env);
  await connectHost(env, room);
  const [socket] = hostSockets(env, room);
  const object = roomObject(env, room);
  const storage = roomStorage(env, room);
  const update = (addr) =>
    object.webSocketMessage(
      socket,
      JSON.stringify({ type: "candidates", candidates: [{ kind: "srflx", addr }] })
    );
  const stored = () => storage.map.get("room").host_candidates.map((c) => c.addr);

  clockMs = 1_000_000_000;
  try {
    await update("203.0.113.10:60000");
    assert.deepEqual(stored(), ["203.0.113.10:60000"]);

    clockMs += 5_000;
    await update("203.0.113.10:60001");
    assert.deepEqual(stored(), ["203.0.113.10:60000"], "a second change within 15 s is ignored");

    clockMs += 15_000;
    await update("192.168.1.10:60002");
    assert.deepEqual(stored(), ["203.0.113.10:60000"], "a private srflx address is refused");

    await update("203.0.113.10:60003");
    assert.deepEqual(stored(), ["203.0.113.10:60003"]);

    // A message larger than any real update is ignored without being read.
    clockMs += 15_000;
    await object.webSocketMessage(socket, JSON.stringify({ type: "candidates", pad: "x".repeat(5000) }));
    assert.deepEqual(stored(), ["203.0.113.10:60003"]);

    // A guest who joins now gets the new address.
    const { guest } = await joinGuest(env, room, "203.0.113.20");
    assert.deepEqual(
      guest.host_candidates.map((c) => c.addr),
      ["203.0.113.10:60003"]
    );
  } finally {
    clockMs = null;
  }
});

test("a room lives while its host is connected and ends after its host leaves", async () => {
  const env = makeEnv({ ROOM_TTL_SECONDS: "10800" });
  const start = 2_000_000_000;
  clockMs = start * 1000;
  try {
    // A host that never connects loses its room after 120 seconds.
    const abandoned = await createRoom(env);
    assert.equal(roomStorage(env, abandoned).alarmAt, (start + 120) * 1000);
    clockMs = (start + 120) * 1000;
    await roomObject(env, abandoned).alarm();
    assert.equal((await joinGuest(env, abandoned, "203.0.113.20")).res.status, 404);
    assert.equal(roomStorage(env, abandoned).alarmAt, null);

    // A connected host's room is extended each time the alarm comes.
    clockMs = start * 1000;
    const room = await createRoom(env, { ip: "203.0.113.11" });
    await connectHost(env, room);
    const storage = roomStorage(env, room);
    assert.equal(storage.alarmAt, (start + 10800) * 1000);
    clockMs = (start + 10800) * 1000;
    await roomObject(env, room).alarm();
    assert.equal(storage.alarmAt, (start + 2 * 10800) * 1000);
    assert.equal((await joinGuest(env, room, "203.0.113.21")).res.status, 200);

    // When the host's socket closes, the room waits 60 seconds for it.
    const [socket] = hostSockets(env, room);
    socket.readyState = WS_CLOSED;
    await roomObject(env, room).webSocketClose(socket, 1006, "", false);
    const leftAt = start + 10800;
    assert.equal(storage.alarmAt, (leftAt + 60) * 1000);

    // A reconnect within that time keeps the room.
    clockMs = (leftAt + 30) * 1000;
    assert.equal((await connectHost(env, room)).status, 101);
    assert.equal(storage.alarmAt, (leftAt + 30 + 10800) * 1000);

    // After the host leaves for good, the alarm deletes the room.
    const reconnected = hostSockets(env, room)[1];
    reconnected.readyState = WS_CLOSED;
    await roomObject(env, room).webSocketClose(reconnected, 1006, "", false);
    clockMs = (leftAt + 30 + 60) * 1000;
    await roomObject(env, room).alarm();
    assert.equal((await joinGuest(env, room, "203.0.113.22")).res.status, 404);
  } finally {
    clockMs = null;
  }
});

test("deleting a room closes the host socket, and a late close does not bring the room back", async () => {
  const env = makeEnv();
  const room = await createRoom(env);
  await connectHost(env, room);
  const [socket] = hostSockets(env, room);

  const del = await call(env, "DELETE", `/v1/rooms/${room.code}`, { token: room.host_token });
  assert.equal(del.status, 200);
  assert.equal(socket.readyState, WS_CLOSED);
  const storage = roomStorage(env, room);
  assert.equal(storage.alarmAt, null);

  await roomObject(env, room).webSocketClose(socket, 1000, "closed", true);
  assert.equal(storage.alarmAt, null);
  assert.equal(storage.map.size, 0);
  assert.equal((await joinGuest(env, room, "203.0.113.20")).res.status, 404);
});

test("IPv6 /64 collapsing blocks rate-limit bypass across rotated host bits and sets Retry-After", async () => {
  const env = makeEnv({ MAX_ROOMS_PER_IP_PER_HOUR: "2" });
  for (let i = 1; i <= 2; i++) {
    const r = await call(env, "POST", "/v1/rooms", { ip: `2001:db8:1:2::${i}` });
    assert.equal(r.status, 201);
  }
  const blocked = await call(env, "POST", "/v1/rooms", { ip: "2001:db8:1:2:9999:aaaa::ff" });
  assert.equal(blocked.status, 429);
  assert.ok(Number(blocked.headers.get("retry-after")) > 0, "429 should include Retry-After");
});
