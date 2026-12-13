// Cloudflare Worker + SQLite Durable Objects signaling service for kjk
// join-code multiplayer (`crates/net/src/io/relay.rs`).
//
// This Worker NEVER handles gameplay traffic. It only:
// 1. Issues short join codes (`XXX-XXX`) backed by a per-room SQLite Durable Object.
// 2. Exchanges STUN/TURN UDP address candidates and ephemeral X25519 public keys.
// 3. Mints short-lived Cloudflare Realtime TURN credentials while keeping
//    `CF_TURN_KEY_ID` and `CF_TURN_API_TOKEN` private on Cloudflare.

export interface Env {
  RELAY_ROOM: DurableObjectNamespace;
  QUOTA_GUARD: DurableObjectNamespace;
  CF_TURN_KEY_ID?: string;
  CF_TURN_API_TOKEN?: string;
  STUN_HOST?: string;
  TURN_HOST?: string;
  TURN_TTL_SECONDS?: string;
  ROOM_TTL_SECONDS?: string;
  MAX_ROOMS_PER_IP_PER_HOUR?: string;
  MAX_JOINS_PER_IP_PER_HOUR?: string;
  MAX_GUESTS_PER_ROOM?: string;
  MAX_DAILY_TURN_MINTS?: string;
}

export interface Candidate {
  kind: "srflx" | "relay" | "host";
  addr: string;
}

export interface IceConfig {
  stun: string;
  turn: string | null;
  username: string | null;
  credential: string | null;
  ttl: number;
}

const CODE_ALPHABET = "23456789ABCDEFGHJKMNPQRSTUVWXYZ";
const MAX_CANDIDATES = 8;
const MAX_ADDR_LEN = 64;
const PUBKEY_HEX_LEN = 64;

function parsePositiveInt(raw: string | undefined, fallback: number): number {
  if (!raw) return fallback;
  const parsed = Number.parseInt(raw, 10);
  return Number.isFinite(parsed) && parsed > 0 ? parsed : fallback;
}

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: {
      "content-type": "application/json; charset=utf-8",
      "cache-control": "no-store",
    },
  });
}

function errorResponse(status: number, error: string): Response {
  return jsonResponse({ error }, status);
}

export function normalizeCode(raw: string): string | null {
  const cleaned = raw
    .trim()
    .replace(/^code:/i, "")
    .replace(/[\s-]+/g, "")
    .toUpperCase();
  if (cleaned.length !== 6) return null;
  for (const ch of cleaned) {
    if (!CODE_ALPHABET.includes(ch)) return null;
  }
  return `${cleaned.slice(0, 3)}-${cleaned.slice(3)}`;
}

function randomCode(): string {
  const bytes = new Uint8Array(6);
  crypto.getRandomValues(bytes);
  let out = "";
  for (let i = 0; i < 6; i++) {
    out += CODE_ALPHABET[bytes[i] % CODE_ALPHABET.length];
  }
  return `${out.slice(0, 3)}-${out.slice(3)}`;
}

function randomTokenHex(byteLen = 32): string {
  const bytes = new Uint8Array(byteLen);
  crypto.getRandomValues(bytes);
  let out = "";
  for (const b of bytes) {
    out += b.toString(16).padStart(2, "0");
  }
  return out;
}

function constantTimeEqual(a: string, b: string): boolean {
  if (a.length !== b.length) return false;
  let diff = 0;
  for (let i = 0; i < a.length; i++) {
    diff |= a.charCodeAt(i) ^ b.charCodeAt(i);
  }
  return diff === 0;
}

function bearerToken(request: Request): string | null {
  const header = request.headers.get("authorization");
  if (!header) return null;
  const match = header.match(/^Bearer\s+([0-9a-fA-F]{16,128})$/);
  return match ? match[1] : null;
}

function isValidPubkeyHex(value: unknown): value is string {
  return (
    typeof value === "string" &&
    value.length === PUBKEY_HEX_LEN &&
    /^[0-9a-fA-F]{64}$/.test(value)
  );
}

function sanitizeCandidates(raw: unknown): Candidate[] | null {
  if (!Array.isArray(raw) || raw.length > MAX_CANDIDATES) return null;
  const out: Candidate[] = [];
  for (const item of raw) {
    if (!item || typeof item !== "object") return null;
    const rec = item as Record<string, unknown>;
    const kind = rec.kind;
    const addr = rec.addr;
    if (kind !== "srflx" && kind !== "relay" && kind !== "host") return null;
    if (
      typeof addr !== "string" ||
      addr.length < 3 ||
      addr.length > MAX_ADDR_LEN ||
      /[\s\r\n]/.test(addr)
    ) {
      return null;
    }
    out.push({ kind, addr });
  }
  return out;
}

function clientIp(request: Request): string {
  return (
    request.headers.get("cf-connecting-ip") ||
    request.headers.get("x-forwarded-for")?.split(",")[0]?.trim() ||
    "127.0.0.1"
  );
}

async function checkQuota(
  env: Env,
  bucket: string,
  limit: number,
  windowSeconds: number
): Promise<boolean> {
  const id = env.QUOTA_GUARD.idFromName(bucket);
  const stub = env.QUOTA_GUARD.get(id);
  const res = await stub.fetch("https://quota.internal/consume", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ bucket, limit, window_seconds: windowSeconds }),
  });
  return res.ok;
}

function extractUdpTurnHost(urls: string[], fallback: string): string {
  for (const url of urls) {
    const match = url.match(/^turns?:([^/?#]+)(?:\?.*)?$/i);
    if (match && !url.toLowerCase().includes("transport=tcp")) {
      return match[1];
    }
  }
  return fallback;
}

async function mintIceConfig(
  env: Env,
  fetcher: typeof fetch = fetch
): Promise<{ ok: true; ice: IceConfig } | { ok: false; status: number; error: string }> {
  const stun = env.STUN_HOST || "stun.cloudflare.com:3478";
  const defaultTurn = env.TURN_HOST || "turn.cloudflare.com:3478";
  const ttl = parsePositiveInt(env.TURN_TTL_SECONDS, 14400);

  if (!env.CF_TURN_KEY_ID || !env.CF_TURN_API_TOKEN) {
    return {
      ok: true,
      ice: { stun, turn: null, username: null, credential: null, ttl },
    };
  }

  const today = new Date().toISOString().slice(0, 10);
  const dailyLimit = parsePositiveInt(env.MAX_DAILY_TURN_MINTS, 2000);
  const withinBudget = await checkQuota(env, `turn-budget:${today}`, dailyLimit, 86400);
  if (!withinBudget) {
    return {
      ok: false,
      status: 503,
      error: "daily relay credential budget reached; try direct IP or Steam",
    };
  }

  const url = `https://rtc.live.cloudflare.com/v1/turn/keys/${encodeURIComponent(
    env.CF_TURN_KEY_ID
  )}/credentials/generate-ice-servers`;
  const resp = await fetcher(url, {
    method: "POST",
    headers: {
      authorization: `Bearer ${env.CF_TURN_API_TOKEN}`,
      "content-type": "application/json",
    },
    body: JSON.stringify({ ttl }),
  });

  if (!resp.ok) {
    return {
      ok: false,
      status: 502,
      error: `Cloudflare TURN credential request failed (${resp.status})`,
    };
  }

  const payload = (await resp.json()) as {
    iceServers?:
      | { urls?: string[] | string; username?: string; credential?: string }
      | Array<{ urls?: string[] | string; username?: string; credential?: string }>;
  };

  const entry = Array.isArray(payload.iceServers)
    ? payload.iceServers.find((s) => s.username && s.credential) || payload.iceServers[0]
    : payload.iceServers;

  if (!entry || !entry.username || !entry.credential) {
    return {
      ok: false,
      status: 502,
      error: "Cloudflare TURN response missing username or credential",
    };
  }

  const urls = Array.isArray(entry.urls)
    ? entry.urls
    : typeof entry.urls === "string"
      ? [entry.urls]
      : [];
  const turn = extractUdpTurnHost(urls, defaultTurn);

  return {
    ok: true,
    ice: {
      stun,
      turn,
      username: entry.username,
      credential: entry.credential,
      ttl,
    },
  };
}

export async function handleRequest(
  request: Request,
  env: Env,
  turnFetcher: typeof fetch = fetch
): Promise<Response> {
  const url = new URL(request.url);
  const path = url.pathname.replace(/\/+$/, "") || "/";
  const method = request.method.toUpperCase();

  if (method === "GET" && path === "/health") {
    return jsonResponse({
      ok: true,
      turn_configured: Boolean(env.CF_TURN_KEY_ID && env.CF_TURN_API_TOKEN),
      stun: env.STUN_HOST || "stun.cloudflare.com:3478",
    });
  }

  if (method === "POST" && path === "/v1/rooms") {
    const ip = clientIp(request);
    const maxRooms = parsePositiveInt(env.MAX_ROOMS_PER_IP_PER_HOUR, 10);
    if (!(await checkQuota(env, `create:${ip}`, maxRooms, 3600))) {
      return errorResponse(429, "too many rooms created from this address; try again later");
    }

    const iceResult = await mintIceConfig(env, turnFetcher);
    if (!iceResult.ok) {
      return errorResponse(iceResult.status, iceResult.error);
    }

    const roomTtl = parsePositiveInt(env.ROOM_TTL_SECONDS, 10800);
    const hostToken = randomTokenHex(32);

    // Retry a few times in the extremely unlikely event of a code collision.
    for (let attempt = 0; attempt < 5; attempt++) {
      const code = randomCode();
      const id = env.RELAY_ROOM.idFromName(code);
      const stub = env.RELAY_ROOM.get(id);
      const created = await stub.fetch("https://room.internal/create", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({
          code,
          host_token: hostToken,
          ttl_seconds: roomTtl,
        }),
      });
      if (created.status === 409) continue;
      if (!created.ok) {
        return errorResponse(500, "failed to create room");
      }
      return jsonResponse(
        {
          code,
          host_token: hostToken,
          expires_in: roomTtl,
          ice: iceResult.ice,
        },
        201
      );
    }

    return errorResponse(503, "could not allocate a free room code; try again");
  }

  const roomMatch = path.match(/^\/v1\/rooms\/([^/]+)(?:\/(.*))?$/);
  if (!roomMatch) {
    return errorResponse(404, "not found");
  }

  const code = normalizeCode(decodeURIComponent(roomMatch[1]));
  if (!code) {
    return errorResponse(400, "invalid room code");
  }
  const rest = roomMatch[2] || "";
  const roomStub = env.RELAY_ROOM.get(env.RELAY_ROOM.idFromName(code));

  if (method === "PUT" && rest === "host") {
    const token = bearerToken(request);
    if (!token) return errorResponse(401, "missing host bearer token");
    let body: { pubkey?: unknown; candidates?: unknown };
    try {
      body = (await request.json()) as { pubkey?: unknown; candidates?: unknown };
    } catch {
      return errorResponse(400, "invalid json");
    }
    if (!isValidPubkeyHex(body.pubkey)) {
      return errorResponse(400, "invalid host public key");
    }
    const candidates = sanitizeCandidates(body.candidates);
    if (!candidates) {
      return errorResponse(400, "invalid host candidates");
    }
    const roomTtl = parsePositiveInt(env.ROOM_TTL_SECONDS, 10800);
    return roomStub.fetch("https://room.internal/host", {
      method: "PUT",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({
        host_token: token,
        pubkey: body.pubkey.toLowerCase(),
        candidates,
        ttl_seconds: roomTtl,
      }),
    });
  }

  if (method === "POST" && rest === "join") {
    const ip = clientIp(request);
    const maxJoins = parsePositiveInt(env.MAX_JOINS_PER_IP_PER_HOUR, 30);
    if (!(await checkQuota(env, `join:${ip}`, maxJoins, 3600))) {
      return errorResponse(429, "too many join attempts from this address; try again later");
    }

    const maxGuests = parsePositiveInt(env.MAX_GUESTS_PER_ROOM, 16);
    const joinRes = await roomStub.fetch("https://room.internal/join", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({
        guest_token: randomTokenHex(32),
        max_guests: maxGuests,
      }),
    });
    if (!joinRes.ok) {
      return joinRes;
    }

    const iceResult = await mintIceConfig(env, turnFetcher);
    if (!iceResult.ok) {
      return errorResponse(iceResult.status, iceResult.error);
    }

    const roomData = (await joinRes.json()) as Record<string, unknown>;
    return jsonResponse({
      ...roomData,
      code,
      ice: iceResult.ice,
    });
  }

  const guestCandMatch = rest.match(/^guests\/([0-9]+)\/candidates$/);
  if (method === "POST" && guestCandMatch) {
    const token = bearerToken(request);
    if (!token) return errorResponse(401, "missing guest bearer token");
    const guestId = Number.parseInt(guestCandMatch[1], 10);
    if (!Number.isSafeInteger(guestId) || guestId <= 0) {
      return errorResponse(400, "invalid guest id");
    }
    let body: { pubkey?: unknown; candidates?: unknown };
    try {
      body = (await request.json()) as { pubkey?: unknown; candidates?: unknown };
    } catch {
      return errorResponse(400, "invalid json");
    }
    if (!isValidPubkeyHex(body.pubkey)) {
      return errorResponse(400, "invalid guest public key");
    }
    const candidates = sanitizeCandidates(body.candidates);
    if (!candidates) {
      return errorResponse(400, "invalid guest candidates");
    }
    return roomStub.fetch("https://room.internal/guest-candidates", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({
        guest_id: guestId,
        guest_token: token,
        pubkey: body.pubkey.toLowerCase(),
        candidates,
      }),
    });
  }

  if (method === "GET" && rest === "poll") {
    const token = bearerToken(request);
    if (!token) return errorResponse(401, "missing host bearer token");
    const afterRaw = url.searchParams.get("after") || "0";
    const after = Number.parseInt(afterRaw, 10);
    if (!Number.isSafeInteger(after) || after < 0) {
      return errorResponse(400, "invalid after cursor");
    }
    const roomTtl = parsePositiveInt(env.ROOM_TTL_SECONDS, 10800);
    return roomStub.fetch("https://room.internal/poll", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ host_token: token, after, ttl_seconds: roomTtl }),
    });
  }

  if (method === "DELETE" && rest === "") {
    const token = bearerToken(request);
    if (!token) return errorResponse(401, "missing host bearer token");
    return roomStub.fetch("https://room.internal/delete", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ host_token: token }),
    });
  }

  return errorResponse(404, "not found");
}

interface RoomRecord {
  code: string;
  host_token: string;
  host_pubkey: string | null;
  host_candidates: Candidate[];
  expires_at: number;
  next_guest_id: number;
}

interface GuestRecord {
  guest_id: number;
  guest_token: string;
  pubkey: string | null;
  candidates: Candidate[];
  ready: boolean;
}

export class RelayRoom {
  private storage: DurableObjectStorage;

  constructor(state: DurableObjectState) {
    this.storage = state.storage;
  }

  async fetch(request: Request): Promise<Response> {
    const url = new URL(request.url);
    const now = Math.floor(Date.now() / 1000);

    if (url.pathname === "/create") {
      const body = (await request.json()) as {
        code: string;
        host_token: string;
        ttl_seconds: number;
      };
      const existing = await this.storage.get<RoomRecord>("room");
      if (existing && existing.expires_at > now) {
        return errorResponse(409, "room code already active");
      }
      await this.storage.deleteAll();
      const record: RoomRecord = {
        code: body.code,
        host_token: body.host_token,
        host_pubkey: null,
        host_candidates: [],
        expires_at: now + body.ttl_seconds,
        next_guest_id: 1,
      };
      await this.storage.put("room", record);
      await this.storage.setAlarm((record.expires_at + 60) * 1000);
      return jsonResponse({ ok: true }, 201);
    }

    const room = await this.storage.get<RoomRecord>("room");
    if (!room || room.expires_at <= now) {
      if (room) await this.storage.deleteAll();
      return errorResponse(404, "room not found or expired");
    }

    if (url.pathname === "/host") {
      const body = (await request.json()) as {
        host_token: string;
        pubkey: string;
        candidates: Candidate[];
        ttl_seconds: number;
      };
      if (!constantTimeEqual(room.host_token, body.host_token)) {
        return errorResponse(403, "invalid host token");
      }
      room.host_pubkey = body.pubkey;
      room.host_candidates = body.candidates;
      room.expires_at = now + body.ttl_seconds;
      await this.storage.put("room", room);
      await this.storage.setAlarm((room.expires_at + 60) * 1000);
      return jsonResponse({ ok: true });
    }

    if (url.pathname === "/join") {
      const body = (await request.json()) as {
        guest_token: string;
        max_guests: number;
      };
      if (!room.host_pubkey) {
        return errorResponse(409, "host is still initializing; retry shortly");
      }
      if (room.next_guest_id > body.max_guests) {
        return errorResponse(429, "room has reached its join attempt limit");
      }
      const guestId = room.next_guest_id;
      room.next_guest_id += 1;
      const guest: GuestRecord = {
        guest_id: guestId,
        guest_token: body.guest_token,
        pubkey: null,
        candidates: [],
        ready: false,
      };
      await this.storage.put("room", room);
      await this.storage.put(`guest:${guestId}`, guest);
      return jsonResponse({
        guest_id: guestId,
        guest_token: body.guest_token,
        host_pubkey: room.host_pubkey,
        host_candidates: room.host_candidates,
      });
    }

    if (url.pathname === "/guest-candidates") {
      const body = (await request.json()) as {
        guest_id: number;
        guest_token: string;
        pubkey: string;
        candidates: Candidate[];
      };
      const guest = await this.storage.get<GuestRecord>(`guest:${body.guest_id}`);
      if (!guest || !constantTimeEqual(guest.guest_token, body.guest_token)) {
        return errorResponse(403, "invalid guest token");
      }
      guest.pubkey = body.pubkey;
      guest.candidates = body.candidates;
      guest.ready = true;
      await this.storage.put(`guest:${body.guest_id}`, guest);
      return jsonResponse({ ok: true });
    }

    if (url.pathname === "/poll") {
      const body = (await request.json()) as {
        host_token: string;
        after: number;
        ttl_seconds: number;
      };
      if (!constantTimeEqual(room.host_token, body.host_token)) {
        return errorResponse(403, "invalid host token");
      }
      room.expires_at = now + body.ttl_seconds;
      await this.storage.put("room", room);
      await this.storage.setAlarm((room.expires_at + 60) * 1000);

      const guests: Array<{ guest_id: number; pubkey: string; candidates: Candidate[] }> = [];
      for (let id = body.after + 1; id < room.next_guest_id; id++) {
        const guest = await this.storage.get<GuestRecord>(`guest:${id}`);
        if (guest && guest.ready && guest.pubkey) {
          guests.push({
            guest_id: guest.guest_id,
            pubkey: guest.pubkey,
            candidates: guest.candidates,
          });
        }
      }
      return jsonResponse({
        guests,
        expires_in: Math.max(0, room.expires_at - now),
      });
    }

    if (url.pathname === "/delete") {
      const body = (await request.json()) as { host_token: string };
      if (!constantTimeEqual(room.host_token, body.host_token)) {
        return errorResponse(403, "invalid host token");
      }
      await this.storage.deleteAll();
      return jsonResponse({ ok: true });
    }

    return errorResponse(404, "not found");
  }

  async alarm(): Promise<void> {
    const now = Math.floor(Date.now() / 1000);
    const room = await this.storage.get<RoomRecord>("room");
    if (!room || room.expires_at <= now) {
      await this.storage.deleteAll();
    }
  }
}

interface QuotaState {
  window_start: number;
  count: number;
}

export class QuotaGuard {
  private storage: DurableObjectStorage;

  constructor(state: DurableObjectState) {
    this.storage = state.storage;
  }

  async fetch(request: Request): Promise<Response> {
    const body = (await request.json()) as {
      bucket: string;
      limit: number;
      window_seconds: number;
    };
    const now = Math.floor(Date.now() / 1000);
    const existing = await this.storage.get<QuotaState>("state");
    let state: QuotaState;
    if (!existing || now - existing.window_start >= body.window_seconds) {
      state = { window_start: now, count: 0 };
    } else {
      state = existing;
    }

    if (state.count >= body.limit) {
      return errorResponse(429, "quota exceeded");
    }

    state.count += 1;
    await this.storage.put("state", state);
    await this.storage.setAlarm((state.window_start + body.window_seconds + 60) * 1000);
    return jsonResponse({ ok: true, remaining: body.limit - state.count });
  }

  async alarm(): Promise<void> {
    await this.storage.deleteAll();
  }
}

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    return handleRequest(request, env);
  },
};
