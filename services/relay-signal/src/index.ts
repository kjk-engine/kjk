// Cloudflare Worker + SQLite Durable Objects STUN-only signaling service for
// kjk join-code UDP hole-punching (`crates/net/src/io/relay.rs`).
//
// Zero TURN billing risk, zero gameplay traffic:
// 1. Issues short join codes (`XXX-XXX`) backed by a per-room SQLite Durable Object.
// 2. Exchanges STUN/LAN UDP address candidates and ephemeral X25519 public keys.
// 3. Uses HTTP long-polling (up to 25s) and lazy TTL writes (~1 SQLite write per
//    90 min) so hundreds of host-hours/day fit inside Cloudflare's $0 Free plan.

export interface Env {
  RELAY_ROOM: DurableObjectNamespace;
  QUOTA_GUARD: DurableObjectNamespace;
  STUN_HOST?: string;
  ROOM_TTL_SECONDS?: string;
  MAX_ROOMS_PER_IP_PER_HOUR?: string;
  MAX_JOINS_PER_IP_PER_HOUR?: string;
  MAX_OPS_PER_IP_PER_HOUR?: string;
  MAX_GUESTS_PER_ROOM?: string;
}

export interface Candidate {
  kind: "srflx" | "host";
  addr: string;
}

export interface IceConfig {
  stun: string;
}

const CODE_ALPHABET = "23456789ABCDEFGHJKMNPQRSTUVWXYZ";
const MAX_CANDIDATES = 8;
const MAX_BODY_BYTES = 4096;
const PUBKEY_HEX_LEN = 64;
const MAX_LONG_POLL_SECS = 25;
const REQUIRED_CLIENT_HEADER = "x-kjk-relay";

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

// Unbiased rejection sampling over 31-char alphabet (31 * 8 = 248).
function randomCode(): string {
  const limit = 248;
  const buf = new Uint8Array(16);
  let out = "";
  while (out.length < 6) {
    crypto.getRandomValues(buf);
    for (const b of buf) {
      if (b < limit) {
        out += CODE_ALPHABET[b % CODE_ALPHABET.length];
        if (out.length === 6) break;
      }
    }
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
  const match = header.match(/^Bearer\s+([0-9a-fA-F]{64})$/);
  return match ? match[1] : null;
}

function isValidPubkeyHex(value: unknown): value is string {
  return (
    typeof value === "string" &&
    value.length === PUBKEY_HEX_LEN &&
    /^[0-9a-fA-F]{64}$/.test(value) &&
    !/^0{64}$/.test(value)
  );
}

// Normalizes IPv4 verbatim and collapses IPv6 addresses to their /64 prefix
// so a single IPv6 host cannot rotate the low 64 bits to bypass rate limits.
export function normalizeClientIp(raw: string | null): string {
  if (!raw) return "127.0.0.1";
  const ip = raw.trim().toLowerCase();
  if (!ip.includes(":")) {
    return ip || "127.0.0.1";
  }
  const expanded = expandIpv6(ip);
  if (!expanded) return ip;
  return `${expanded.slice(0, 4).join(":")}::/64`;
}

function expandIpv6(ip: string): string[] | null {
  const noZone = ip.split("%")[0];
  const halves = noZone.split("::");
  if (halves.length > 2) return null;
  const left = halves[0] ? halves[0].split(":") : [];
  const right = halves.length === 2 && halves[1] ? halves[1].split(":") : [];
  if (halves.length === 1 && left.length !== 8) return null;
  const missing = 8 - (left.length + right.length);
  if (missing < 0) return null;
  const full = [...left, ...Array<string>(missing).fill("0"), ...right];
  if (full.length !== 8) return null;
  const out: string[] = [];
  for (const h of full) {
    if (!/^[0-9a-f]{1,4}$/.test(h)) return null;
    out.push(h.padStart(4, "0"));
  }
  return out;
}

function parseIpv4(host: string): [number, number, number, number] | null {
  const parts = host.split(".");
  if (parts.length !== 4) return null;
  const nums: number[] = [];
  for (const p of parts) {
    if (!/^\d{1,3}$/.test(p)) return null;
    const n = Number.parseInt(p, 10);
    if (n < 0 || n > 255) return null;
    nums.push(n);
  }
  return [nums[0], nums[1], nums[2], nums[3]];
}

function isDisallowedIpv4(octets: [number, number, number, number], kind: "srflx" | "host"): boolean {
  const [a, b] = octets;
  // Unspecified (0.0.0.0/8), broadcast (255.255.255.255), multicast/reserved (>=224), link-local (169.254/16).
  if (a === 0 || a >= 224 || (a === 169 && b === 254)) return true;
  if (kind === "srflx") {
    // Reject loopback, RFC1918 private, and CGNAT on public srflx candidates.
    if (
      a === 127 ||
      a === 10 ||
      (a === 172 && b >= 16 && b <= 31) ||
      (a === 192 && b === 168) ||
      (a === 100 && b >= 64 && b <= 127)
    ) {
      return true;
    }
  }
  return false;
}

function isDisallowedIpv6(groups: string[], kind: "srflx" | "host"): boolean {
  const first = Number.parseInt(groups[0], 16);
  const allZero = groups.every((g) => g === "0000");
  const isLoopback = groups.slice(0, 7).every((g) => g === "0000") && groups[7] === "0001";
  // Unspecified (::), multicast (ff00::/8), link-local (fe80::/10).
  if (allZero || (first & 0xff00) === 0xff00 || (first & 0xffc0) === 0xfe80) return true;
  if (kind === "srflx") {
    // Reject loopback (::1) and unique-local (fc00::/7).
    if (isLoopback || (first & 0xfe00) === 0xfc00) return true;
  }
  return false;
}

export function validateCandidateAddr(addr: string, kind: "srflx" | "host"): boolean {
  if (addr.length < 7 || addr.length > 64 || /[\s\r\n]/.test(addr)) return false;
  let host: string;
  let portStr: string;
  if (addr.startsWith("[")) {
    const close = addr.indexOf("]:");
    if (close < 0) return false;
    host = addr.slice(1, close);
    portStr = addr.slice(close + 2);
  } else {
    const colon = addr.lastIndexOf(":");
    if (colon < 0 || addr.indexOf(":") !== colon) return false;
    host = addr.slice(0, colon);
    portStr = addr.slice(colon + 1);
  }
  if (!/^\d{1,5}$/.test(portStr)) return false;
  const port = Number.parseInt(portStr, 10);
  if (port < 1024 || port > 65535) return false;

  if (host.includes(":")) {
    const groups = expandIpv6(host.toLowerCase());
    if (!groups) return false;
    return !isDisallowedIpv6(groups, kind);
  }
  const octets = parseIpv4(host);
  if (!octets) return false;
  return !isDisallowedIpv4(octets, kind);
}

function sanitizeCandidates(raw: unknown): Candidate[] | null {
  if (!Array.isArray(raw) || raw.length > MAX_CANDIDATES) return null;
  const out: Candidate[] = [];
  for (const item of raw) {
    if (!item || typeof item !== "object") return null;
    const rec = item as Record<string, unknown>;
    const kind = rec.kind;
    const addr = rec.addr;
    if (kind !== "srflx" && kind !== "host") return null;
    if (typeof addr !== "string" || !validateCandidateAddr(addr, kind)) return null;
    out.push({ kind, addr });
  }
  return out;
}

async function readBoundedJson(request: Request): Promise<Record<string, unknown> | null> {
  const lenHeader = request.headers.get("content-length");
  if (lenHeader) {
    const declared = Number.parseInt(lenHeader, 10);
    if (!Number.isFinite(declared) || declared > MAX_BODY_BYTES) return null;
  }
  let text: string;
  try {
    text = await request.text();
  } catch {
    return null;
  }
  if (text.length > MAX_BODY_BYTES) return null;
  try {
    const parsed = JSON.parse(text);
    return parsed && typeof parsed === "object" ? (parsed as Record<string, unknown>) : null;
  } catch {
    return null;
  }
}

function clientIp(request: Request): string {
  return normalizeClientIp(request.headers.get("cf-connecting-ip"));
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

function stunIceConfig(env: Env): IceConfig {
  return { stun: env.STUN_HOST || "stun.cloudflare.com:3478" };
}

export async function handleRequest(request: Request, env: Env): Promise<Response> {
  const url = new URL(request.url);
  const path = url.pathname.replace(/\/+$/, "") || "/";
  const method = request.method.toUpperCase();

  if (method === "GET" && path === "/health") {
    return jsonResponse({
      ok: true,
      mode: "stun-only",
      stun: env.STUN_HOST || "stun.cloudflare.com:3478",
    });
  }

  // Require custom header on all API routes to block drive-by browser no-cors requests.
  if (request.headers.get(REQUIRED_CLIENT_HEADER) !== "1") {
    return errorResponse(403, "missing required client header");
  }

  const ip = clientIp(request);

  if (method === "POST" && path === "/v1/rooms") {
    const maxRooms = parsePositiveInt(env.MAX_ROOMS_PER_IP_PER_HOUR, 10);
    if (!(await checkQuota(env, `create:${ip}`, maxRooms, 3600))) {
      return errorResponse(429, "too many rooms created from this address; try again later");
    }

    const roomTtl = parsePositiveInt(env.ROOM_TTL_SECONDS, 10800);
    const hostToken = randomTokenHex(32);

    for (let attempt = 0; attempt < 5; attempt++) {
      const code = randomCode();
      const stub = env.RELAY_ROOM.get(env.RELAY_ROOM.idFromName(code));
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
          ice: stunIceConfig(env),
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

  let decodedCode: string;
  try {
    decodedCode = decodeURIComponent(roomMatch[1]);
  } catch {
    return errorResponse(400, "invalid room code encoding");
  }
  const code = normalizeCode(decodedCode);
  if (!code) {
    return errorResponse(400, "invalid room code");
  }
  const rest = roomMatch[2] || "";

  if (method === "POST" && rest === "join") {
    const maxJoins = parsePositiveInt(env.MAX_JOINS_PER_IP_PER_HOUR, 30);
    if (!(await checkQuota(env, `join:${ip}`, maxJoins, 3600))) {
      return errorResponse(429, "too many join attempts from this address; try again later");
    }

    const roomStub = env.RELAY_ROOM.get(env.RELAY_ROOM.idFromName(code));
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

    const roomData = (await joinRes.json()) as Record<string, unknown>;
    return jsonResponse({
      ...roomData,
      code,
      ice: stunIceConfig(env),
    });
  }

  // All remaining routes require a 64-hex bearer token AND per-IP rate limiting
  // BEFORE waking any RelayRoom Durable Object.
  const token = bearerToken(request);
  if (!token) {
    return errorResponse(401, "missing or malformed bearer token");
  }
  const maxOps = parsePositiveInt(env.MAX_OPS_PER_IP_PER_HOUR, 600);
  if (!(await checkQuota(env, `ops:${ip}`, maxOps, 3600))) {
    return errorResponse(429, "too many relay requests from this address; try again later");
  }

  const roomStub = env.RELAY_ROOM.get(env.RELAY_ROOM.idFromName(code));

  if (method === "PUT" && rest === "host") {
    const body = await readBoundedJson(request);
    if (!body) return errorResponse(400, "invalid or oversized json");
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

  const guestCandMatch = rest.match(/^guests\/([0-9]+)\/candidates$/);
  if (method === "POST" && guestCandMatch) {
    const guestId = Number.parseInt(guestCandMatch[1], 10);
    if (!Number.isSafeInteger(guestId) || guestId <= 0) {
      return errorResponse(400, "invalid guest id");
    }
    const body = await readBoundedJson(request);
    if (!body) return errorResponse(400, "invalid or oversized json");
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
    const afterRaw = url.searchParams.get("after") || "0";
    const after = Number.parseInt(afterRaw, 10);
    if (!Number.isSafeInteger(after) || after < 0) {
      return errorResponse(400, "invalid after cursor");
    }
    const waitRaw = url.searchParams.get("wait") || "0";
    const waitParsed = Number.parseInt(waitRaw, 10);
    const waitSeconds =
      Number.isFinite(waitParsed) && waitParsed > 0
        ? Math.min(waitParsed, MAX_LONG_POLL_SECS)
        : 0;
    const roomTtl = parsePositiveInt(env.ROOM_TTL_SECONDS, 10800);
    return roomStub.fetch("https://room.internal/poll", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({
        host_token: token,
        after,
        wait_seconds: waitSeconds,
        ttl_seconds: roomTtl,
      }),
    });
  }

  if (method === "DELETE" && rest === "") {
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
  private cachedRoom: RoomRecord | null | undefined = undefined;
  private cachedGuests = new Map<number, GuestRecord>();
  private pollWaiters: Array<() => void> = [];

  constructor(state: DurableObjectState) {
    this.storage = state.storage;
  }

  private wakeWaiters(): void {
    const list = this.pollWaiters;
    this.pollWaiters = [];
    for (const wake of list) wake();
  }

  private async loadRoom(now: number): Promise<RoomRecord | null> {
    if (this.cachedRoom === undefined) {
      const stored = await this.storage.get<RoomRecord>("room");
      this.cachedRoom = stored ?? null;
    }
    if (this.cachedRoom && this.cachedRoom.expires_at <= now) {
      await this.storage.deleteAll();
      this.cachedRoom = null;
      this.cachedGuests.clear();
      this.wakeWaiters();
    }
    return this.cachedRoom;
  }

  private async loadGuest(guestId: number): Promise<GuestRecord | null> {
    const cached = this.cachedGuests.get(guestId);
    if (cached) return cached;
    const stored = await this.storage.get<GuestRecord>(`guest:${guestId}`);
    if (stored) {
      this.cachedGuests.set(guestId, stored);
      return stored;
    }
    return null;
  }

  private async readyGuestsAfter(room: RoomRecord, after: number) {
    const guests: Array<{ guest_id: number; pubkey: string; candidates: Candidate[] }> = [];
    for (let id = after + 1; id < room.next_guest_id; id++) {
      const guest = await this.loadGuest(id);
      if (guest && guest.ready && guest.pubkey) {
        guests.push({
          guest_id: guest.guest_id,
          pubkey: guest.pubkey,
          candidates: guest.candidates,
        });
      }
    }
    return guests;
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
      const existing = await this.loadRoom(now);
      if (existing && existing.expires_at > now) {
        return errorResponse(409, "room code already active");
      }
      const record: RoomRecord = {
        code: body.code,
        host_token: body.host_token,
        host_pubkey: null,
        host_candidates: [],
        expires_at: now + body.ttl_seconds,
        next_guest_id: 1,
      };
      const created = await this.storage.transaction(async (txn) => {
        const prev = await txn.get<RoomRecord>("room");
        if (prev && prev.expires_at > now) {
          return false;
        }
        if (prev && prev.next_guest_id > 1) {
          const oldKeys: string[] = [];
          for (let id = 1; id < prev.next_guest_id; id++) {
            oldKeys.push(`guest:${id}`);
          }
          await txn.delete(oldKeys);
        }
        await txn.put("room", record);
        await txn.setAlarm((record.expires_at + 60) * 1000);
        return true;
      });
      if (!created) {
        return errorResponse(409, "room code already active");
      }
      this.cachedRoom = record;
      this.cachedGuests.clear();
      return jsonResponse({ ok: true }, 201);
    }

    const room = await this.loadRoom(now);
    if (!room) {
      // Uniform 404/403 on auth-protected routes is handled below; /join returns 404.
      if (url.pathname === "/join") {
        return errorResponse(404, "room not found or expired");
      }
      return errorResponse(403, "invalid room or token");
    }

    if (url.pathname === "/host") {
      const body = (await request.json()) as {
        host_token: string;
        pubkey: string;
        candidates: Candidate[];
        ttl_seconds: number;
      };
      if (!constantTimeEqual(room.host_token, body.host_token)) {
        return errorResponse(403, "invalid room or token");
      }
      room.host_pubkey = body.pubkey;
      room.host_candidates = body.candidates;
      room.expires_at = now + body.ttl_seconds;
      await this.storage.transaction(async (txn) => {
        await txn.put("room", room);
        await txn.setAlarm((room.expires_at + 60) * 1000);
      });
      this.cachedRoom = room;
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
      await this.storage.transaction(async (txn) => {
        await txn.put("room", room);
        await txn.put(`guest:${guestId}`, guest);
      });
      this.cachedRoom = room;
      this.cachedGuests.set(guestId, guest);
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
      const guest = await this.loadGuest(body.guest_id);
      if (!guest || !constantTimeEqual(guest.guest_token, body.guest_token)) {
        return errorResponse(403, "invalid room or token");
      }
      guest.pubkey = body.pubkey;
      guest.candidates = body.candidates;
      guest.ready = true;
      await this.storage.put(`guest:${body.guest_id}`, guest);
      this.cachedGuests.set(body.guest_id, guest);
      this.wakeWaiters();
      return jsonResponse({ ok: true });
    }

    if (url.pathname === "/poll") {
      const body = (await request.json()) as {
        host_token: string;
        after: number;
        wait_seconds: number;
        ttl_seconds: number;
      };
      if (!constantTimeEqual(room.host_token, body.host_token)) {
        return errorResponse(403, "invalid room or token");
      }

      // Only extend persisted TTL when less than half remains (~1 write / 90 min).
      if (room.expires_at - now < Math.floor(body.ttl_seconds / 2)) {
        room.expires_at = now + body.ttl_seconds;
        await this.storage.transaction(async (txn) => {
          await txn.put("room", room);
          await txn.setAlarm((room.expires_at + 60) * 1000);
        });
        this.cachedRoom = room;
      }

      let guests = await this.readyGuestsAfter(room, body.after);
      if (guests.length === 0 && body.wait_seconds > 0) {
        await new Promise<void>((resolve) => {
          const timer = setTimeout(() => {
            this.pollWaiters = this.pollWaiters.filter((fn) => fn !== onWake);
            resolve();
          }, body.wait_seconds * 1000);
          const onWake = () => {
            clearTimeout(timer);
            resolve();
          };
          this.pollWaiters.push(onWake);
        });
        const current = await this.loadRoom(Math.floor(Date.now() / 1000));
        guests = current ? await this.readyGuestsAfter(current, body.after) : [];
      }

      const nowAfter = Math.floor(Date.now() / 1000);
      return jsonResponse({
        guests,
        expires_in: Math.max(0, room.expires_at - nowAfter),
      });
    }

    if (url.pathname === "/delete") {
      const body = (await request.json()) as { host_token: string };
      if (!constantTimeEqual(room.host_token, body.host_token)) {
        return errorResponse(403, "invalid room or token");
      }
      await this.storage.deleteAll();
      this.cachedRoom = null;
      this.cachedGuests.clear();
      this.wakeWaiters();
      return jsonResponse({ ok: true });
    }

    return errorResponse(404, "not found");
  }

  async alarm(): Promise<void> {
    const now = Math.floor(Date.now() / 1000);
    const room = await this.loadRoom(now);
    if (!room || room.expires_at <= now) {
      await this.storage.deleteAll();
      this.cachedRoom = null;
      this.cachedGuests.clear();
      this.wakeWaiters();
    }
  }
}

interface QuotaState {
  window_start: number;
  count: number;
}

export class QuotaGuard {
  private storage: DurableObjectStorage;
  private cached: QuotaState | null | undefined = undefined;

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
    if (this.cached === undefined) {
      this.cached = (await this.storage.get<QuotaState>("state")) ?? null;
    }

    let state: QuotaState;
    let isNewWindow = false;
    if (!this.cached || now - this.cached.window_start >= body.window_seconds) {
      state = { window_start: now, count: 0 };
      isNewWindow = true;
    } else {
      state = { ...this.cached };
    }

    if (state.count >= body.limit) {
      return errorResponse(429, "quota exceeded");
    }

    state.count += 1;
    await this.storage.transaction(async (txn) => {
      await txn.put("state", state);
      if (isNewWindow) {
        await txn.setAlarm((state.window_start + body.window_seconds + 60) * 1000);
      }
    });
    this.cached = state;
    return jsonResponse({ ok: true, remaining: body.limit - state.count });
  }

  async alarm(): Promise<void> {
    await this.storage.deleteAll();
    this.cached = null;
  }
}

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    return handleRequest(request, env);
  },
};
