// Cloudflare Worker + SQLite Durable Objects STUN-only signaling service for
// kjk join-code UDP hole-punching (`crates/net/src/io/relay.rs`).
//
// Zero TURN billing risk, zero gameplay traffic:
// 1. Issues short join codes (`XXX-XXX`) backed by a per-room SQLite Durable Object.
// 2. Exchanges STUN/LAN UDP address candidates and ephemeral X25519 public keys.
// 3. The host keeps one WebSocket open to its room (the hibernation API), and the
//    room sends each guest to the host the moment the guest is ready. An idle
//    room hibernates: Cloudflare bills no duration for it, and protocol pings
//    are answered without waking it. This keeps the service within Cloudflare's
//    Workers Free Plan ($0 hard-stopped daily limits).
// 4. A room lives while its host is connected. It is deleted 120 seconds after
//    it is created if the host never connects, and 60 seconds after the host's
//    connection closes if the host does not reconnect.

export interface Env {
  RELAY_ROOM: DurableObjectNamespace;
  QUOTA_GUARD: DurableObjectNamespace;
  STUN_HOSTS?: string;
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
  /** The first STUN server, kept for clients that read one server. */
  stun: string;
  /** Every STUN server a client should ask, in order. */
  stun_servers: string[];
}

const CODE_ALPHABET = "23456789ABCDEFGHJKMNPQRSTUVWXYZ";
const MAX_CANDIDATES = 8;
const MAX_BODY_BYTES = 4096;
const PUBKEY_HEX_LEN = 64;
const UNREADY_GUEST_TTL_SECS = 30;
const MAX_LIFETIME_JOINS_PER_ROOM = 256;
const REQUIRED_CLIENT_HEADER = "x-kjk-relay";
const DEFAULT_STUN_SERVERS = ["stun.cloudflare.com:3478", "stun.l.google.com:19302"];
/** How long a new room waits for its host's WebSocket before it is deleted. */
const HOST_CONNECT_GRACE_SECS = 120;
/** How long a room waits for its host to reconnect after the host's WebSocket closes. */
const HOST_RECONNECT_GRACE_SECS = 60;
/** The least time between two candidate updates from one host connection. */
const CANDIDATE_UPDATE_MIN_SECS = 15;
/** `WebSocket.OPEN`, spelled out so the tests need no WebSocket global. */
const WS_OPEN = 1;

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

function errorResponse(status: number, error: string, retryAfterSeconds?: number): Response {
  const headers: Record<string, string> = {
    "content-type": "application/json; charset=utf-8",
    "cache-control": "no-store",
  };
  if (retryAfterSeconds !== undefined && retryAfterSeconds > 0) {
    headers["retry-after"] = String(Math.ceil(retryAfterSeconds));
  }
  return new Response(JSON.stringify({ error }), { status, headers });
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
    if (!Number.isFinite(declared) || declared < 0 || declared > MAX_BODY_BYTES) return null;
  }
  let bytes: Uint8Array;
  if (request.body) {
    const reader = request.body.getReader();
    const chunks: Uint8Array[] = [];
    let total = 0;
    try {
      for (;;) {
        const { done, value } = await reader.read();
        if (done) break;
        if (!value) continue;
        total += value.byteLength;
        if (total > MAX_BODY_BYTES) {
          await reader.cancel().catch(() => {});
          return null;
        }
        chunks.push(value);
      }
    } catch {
      return null;
    }
    bytes = new Uint8Array(total);
    let offset = 0;
    for (const chunk of chunks) {
      bytes.set(chunk, offset);
      offset += chunk.byteLength;
    }
  } else {
    try {
      const buf = await request.arrayBuffer();
      if (buf.byteLength > MAX_BODY_BYTES) return null;
      bytes = new Uint8Array(buf);
    } catch {
      return null;
    }
  }
  let text: string;
  try {
    text = new TextDecoder("utf-8", { fatal: true, ignoreBOM: false }).decode(bytes);
  } catch {
    return null;
  }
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
  windowSeconds: number,
  persist: boolean
): Promise<{ ok: boolean; retryAfter?: number }> {
  const id = env.QUOTA_GUARD.idFromName(bucket);
  const stub = env.QUOTA_GUARD.get(id);
  const res = await stub.fetch("https://quota.internal/consume", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ bucket, limit, window_seconds: windowSeconds, persist }),
  });
  if (res.ok) return { ok: true };
  const retryRaw = res.headers.get("retry-after");
  const retryParsed = retryRaw ? Number.parseInt(retryRaw, 10) : NaN;
  return {
    ok: false,
    retryAfter: Number.isFinite(retryParsed) && retryParsed > 0 ? retryParsed : undefined,
  };
}

function stunServers(env: Env): string[] {
  const listed = (env.STUN_HOSTS || "")
    .split(",")
    .map((s) => s.trim())
    .filter((s) => s.length > 0);
  if (listed.length > 0) return listed;
  if (env.STUN_HOST) return [env.STUN_HOST];
  return DEFAULT_STUN_SERVERS;
}

function stunIceConfig(env: Env): IceConfig {
  const servers = stunServers(env);
  return { stun: servers[0], stun_servers: servers };
}

function roomTtlSeconds(env: Env): number {
  return parsePositiveInt(env.ROOM_TTL_SECONDS, 10800);
}

export async function handleRequest(request: Request, env: Env): Promise<Response> {
  const url = new URL(request.url);
  const path = url.pathname.replace(/\/+$/, "") || "/";
  const method = request.method.toUpperCase();

  if (method === "GET" && path === "/health") {
    const ice = stunIceConfig(env);
    return jsonResponse({
      ok: true,
      mode: "stun-only",
      stun: ice.stun,
      stun_servers: ice.stun_servers,
    });
  }

  // Require custom header on all API routes to block drive-by browser no-cors requests.
  if (request.headers.get(REQUIRED_CLIENT_HEADER) !== "1") {
    return errorResponse(403, "missing required client header");
  }

  const ip = clientIp(request);

  if (method === "POST" && path === "/v1/rooms") {
    const maxRooms = parsePositiveInt(env.MAX_ROOMS_PER_IP_PER_HOUR, 10);
    const quota = await checkQuota(env, `create:${ip}`, maxRooms, 3600, true);
    if (!quota.ok) {
      return errorResponse(
        429,
        "too many rooms created from this address; try again later",
        quota.retryAfter
      );
    }

    const roomTtl = roomTtlSeconds(env);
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
    const quota = await checkQuota(env, `join:${ip}`, maxJoins, 3600, true);
    if (!quota.ok) {
      return errorResponse(
        429,
        "too many join attempts from this address; try again later",
        quota.retryAfter
      );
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
  // BEFORE waking any RelayRoom Durable Object. `ops` buckets stay in memory, so
  // they write nothing to SQLite.
  const token = bearerToken(request);
  if (!token) {
    return errorResponse(401, "missing or malformed bearer token");
  }
  const maxOps = parsePositiveInt(env.MAX_OPS_PER_IP_PER_HOUR, 1200);
  const opsQuota = await checkQuota(env, `ops:${ip}`, maxOps, 3600, false);
  if (!opsQuota.ok) {
    return errorResponse(
      429,
      "too many relay requests from this address; try again later",
      opsQuota.retryAfter
    );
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
    return roomStub.fetch("https://room.internal/host", {
      method: "PUT",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({
        host_token: token,
        pubkey: body.pubkey.toLowerCase(),
        candidates,
      }),
    });
  }

  // The host's WebSocket. The request goes to the room unchanged, so the
  // upgrade headers reach it.
  if (method === "GET" && rest === "host/ws") {
    if ((request.headers.get("upgrade") || "").toLowerCase() !== "websocket") {
      return errorResponse(426, "expected a websocket upgrade");
    }
    const afterRaw = url.searchParams.get("after") || "0";
    const after = Number.parseInt(afterRaw, 10);
    if (!Number.isSafeInteger(after) || after < 0) {
      return errorResponse(400, "invalid after cursor");
    }
    return roomStub.fetch(
      new Request(`https://room.internal/host-ws?after=${after}`, {
        method: "GET",
        headers: request.headers,
      })
    );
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
  /** When the room is deleted (Unix seconds), unless its host is connected then. */
  expires_at: number;
  next_guest_id: number;
  next_ready_seq: number;
  active_guest_ids: number[];
}

interface GuestRecord {
  guest_id: number;
  guest_token: string;
  pubkey: string | null;
  candidates: Candidate[];
  ready: boolean;
  ready_seq: number;
  created_at: number;
}

/** A ready guest, as the host receives it. */
interface WireGuest {
  guest_id: number;
  ready_seq: number;
  pubkey: string;
  candidates: Candidate[];
}

/** What a host socket keeps across hibernation (`serializeAttachment`). */
interface HostAttachment {
  /** The highest guest `ready_seq` this host connection acknowledged. */
  acked: number;
  /** When this connection last changed the host's candidates (Unix seconds). */
  candidates_at: number;
}

function guestMessage(guest: WireGuest): string {
  return JSON.stringify({ type: "guest", ...guest });
}

function readAttachment(ws: WebSocket): HostAttachment {
  let raw: Partial<HostAttachment> | null = null;
  try {
    raw = ws.deserializeAttachment() as Partial<HostAttachment> | null;
  } catch {
    // A closed socket has no attachment left.
  }
  const acked = raw?.acked;
  const candidatesAt = raw?.candidates_at;
  return {
    acked: typeof acked === "number" && Number.isSafeInteger(acked) && acked > 0 ? acked : 0,
    candidates_at: typeof candidatesAt === "number" && Number.isFinite(candidatesAt) ? candidatesAt : 0,
  };
}

function closeQuietly(ws: WebSocket, reason: string): void {
  try {
    ws.close(1000, reason);
  } catch {
    // Already closed.
  }
}

export class RelayRoom {
  private state: DurableObjectState;
  private storage: DurableObjectStorage;
  private env: Env;
  private cachedRoom: RoomRecord | null | undefined = undefined;
  private cachedGuests = new Map<number, GuestRecord>();
  // The highest sequence acknowledged on host connections that have closed.
  // An open connection keeps its own in its attachment, which survives
  // hibernation.
  private ackedSeq = 0;

  constructor(state: DurableObjectState, env: Env) {
    this.state = state;
    this.storage = state.storage;
    this.env = env;
  }

  /** The room's open host sockets. A closing socket no longer counts. */
  private hostSockets(except?: WebSocket): WebSocket[] {
    return this.state
      .getWebSockets("host")
      .filter((ws) => ws !== except && ws.readyState === WS_OPEN);
  }

  /** The highest guest `ready_seq` the host has acknowledged. */
  private currentAckedSeq(): number {
    let acked = this.ackedSeq;
    for (const ws of this.state.getWebSockets("host")) {
      acked = Math.max(acked, readAttachment(ws).acked);
    }
    return acked;
  }

  private async deleteRoom(): Promise<void> {
    for (const ws of this.state.getWebSockets()) {
      closeQuietly(ws, "room closed");
    }
    await this.storage.deleteAll();
    await this.storage.deleteAlarm();
    this.cachedRoom = null;
    this.cachedGuests.clear();
    this.ackedSeq = 0;
  }

  /** Moves the room's end to `expiresAt` and its alarm to `alarmAt` (Unix seconds). */
  private async setExpiry(room: RoomRecord, expiresAt: number, alarmAt: number): Promise<void> {
    room.expires_at = expiresAt;
    await this.storage.transaction(async (txn) => {
      await txn.put("room", room);
      await txn.setAlarm(alarmAt * 1000);
    });
    this.cachedRoom = room;
  }

  private async loadRoom(now: number): Promise<RoomRecord | null> {
    if (this.cachedRoom === undefined) {
      const stored = await this.storage.get<RoomRecord>("room");
      if (stored) {
        // Backfill fields for rooms persisted before schema additions.
        if (!Number.isFinite(stored.next_ready_seq) || stored.next_ready_seq < 1) {
          stored.next_ready_seq = 1;
        }
        if (!Array.isArray(stored.active_guest_ids)) {
          stored.active_guest_ids = [];
          for (let id = 1; id < stored.next_guest_id; id++) {
            stored.active_guest_ids.push(id);
          }
        }
      }
      this.cachedRoom = stored ?? null;
    }
    // A room past its end is gone, unless its host is still connected (the
    // alarm that moves the end has not run yet).
    if (this.cachedRoom && this.cachedRoom.expires_at <= now && this.hostSockets().length === 0) {
      await this.deleteRoom();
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

  private async readyGuestsAfter(room: RoomRecord, after: number): Promise<WireGuest[]> {
    const guests: WireGuest[] = [];
    for (const id of room.active_guest_ids) {
      const guest = await this.loadGuest(id);
      if (guest && guest.ready && guest.pubkey && guest.ready_seq > after) {
        guests.push({
          guest_id: guest.guest_id,
          ready_seq: guest.ready_seq,
          pubkey: guest.pubkey,
          candidates: guest.candidates,
        });
      }
    }
    guests.sort((a, b) => a.ready_seq - b.ready_seq);
    return guests;
  }

  async fetch(request: Request): Promise<Response> {
    const url = new URL(request.url);
    const now = Math.floor(Date.now() / 1000);

    if (url.pathname === "/create") {
      const body = (await request.json()) as {
        code: string;
        host_token: string;
      };
      const existing = await this.loadRoom(now);
      if (existing) {
        return errorResponse(409, "room code already active");
      }
      const record: RoomRecord = {
        code: body.code,
        host_token: body.host_token,
        host_pubkey: null,
        host_candidates: [],
        expires_at: now + HOST_CONNECT_GRACE_SECS,
        next_guest_id: 1,
        next_ready_seq: 1,
        active_guest_ids: [],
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
        await txn.setAlarm(record.expires_at * 1000);
        return true;
      });
      if (!created) {
        return errorResponse(409, "room code already active");
      }
      this.cachedRoom = record;
      this.cachedGuests.clear();
      this.ackedSeq = 0;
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
      };
      if (!constantTimeEqual(room.host_token, body.host_token)) {
        return errorResponse(403, "invalid room or token");
      }
      room.host_pubkey = body.pubkey;
      room.host_candidates = body.candidates;
      await this.storage.put("room", room);
      this.cachedRoom = room;
      return jsonResponse({ ok: true });
    }

    if (url.pathname === "/host-ws") {
      const token = bearerToken(request);
      if (!token || !constantTimeEqual(room.host_token, token)) {
        return errorResponse(403, "invalid room or token");
      }
      if (!room.host_pubkey) {
        return errorResponse(409, "host is still initializing; retry shortly");
      }
      if ((request.headers.get("upgrade") || "").toLowerCase() !== "websocket") {
        return errorResponse(426, "expected a websocket upgrade");
      }
      const after = Number.parseInt(url.searchParams.get("after") || "0", 10);
      if (!Number.isSafeInteger(after) || after < 0) {
        return errorResponse(400, "invalid after cursor");
      }

      // The room lives while its host is connected. The alarm moves the end
      // again when it comes, so a connection writes at most once every half
      // period.
      const ttl = roomTtlSeconds(this.env);
      if (room.expires_at < now + Math.floor(ttl / 2)) {
        await this.setExpiry(room, now + ttl + HOST_CONNECT_GRACE_SECS, now + ttl);
      }
      const acked = Math.max(this.currentAckedSeq(), after);
      const backlog = await this.readyGuestsAfter(room, after);

      // Nothing is awaited from here to the response, so no guest can become
      // ready between reading the backlog and accepting the socket.
      const older = this.state.getWebSockets("host");
      const pair = new WebSocketPair();
      const client = pair[0];
      const server = pair[1];
      this.state.acceptWebSocket(server, ["host"]);
      const attachment: HostAttachment = { acked, candidates_at: 0 };
      server.serializeAttachment(attachment);
      this.ackedSeq = Math.max(this.ackedSeq, acked);
      for (const guest of backlog) {
        server.send(guestMessage(guest));
      }
      for (const ws of older) {
        closeQuietly(ws, "replaced by a newer host connection");
      }
      return new Response(null, { status: 101, webSocket: client });
    }

    if (url.pathname === "/join") {
      const body = (await request.json()) as {
        guest_token: string;
        max_guests: number;
      };
      if (!room.host_pubkey) {
        return errorResponse(409, "host is still initializing; retry shortly");
      }
      if (room.next_guest_id > MAX_LIFETIME_JOINS_PER_ROOM) {
        return errorResponse(409, "room is closed to new joins");
      }

      // Prune expired unready guests (>30s) and already-delivered guests so a
      // griefer or long session with reconnects cannot permanently wedge the room.
      const acked = this.currentAckedSeq();
      const keptIds: number[] = [];
      const expiredIds: number[] = [];
      for (const id of room.active_guest_ids) {
        const g = await this.loadGuest(id);
        if (!g) continue;
        const expiredUnready = !g.ready && now - g.created_at > UNREADY_GUEST_TTL_SECS;
        const delivered = g.ready && g.ready_seq > 0 && g.ready_seq <= acked;
        if (expiredUnready || delivered) {
          expiredIds.push(id);
        } else {
          keptIds.push(id);
        }
      }

      if (keptIds.length >= body.max_guests) {
        return errorResponse(409, "room is full");
      }

      const guestId = room.next_guest_id;
      room.next_guest_id += 1;
      keptIds.push(guestId);
      room.active_guest_ids = keptIds;

      const guest: GuestRecord = {
        guest_id: guestId,
        guest_token: body.guest_token,
        pubkey: null,
        candidates: [],
        ready: false,
        ready_seq: 0,
        created_at: now,
      };
      await this.storage.transaction(async (txn) => {
        if (expiredIds.length > 0) {
          await txn.delete(expiredIds.map((id) => `guest:${id}`));
        }
        await txn.put("room", room);
        await txn.put(`guest:${guestId}`, guest);
      });
      for (const id of expiredIds) {
        this.cachedGuests.delete(id);
      }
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
      if (!guest.ready && now - guest.created_at > UNREADY_GUEST_TTL_SECS) {
        return errorResponse(403, "join slot expired; retry joining");
      }
      guest.pubkey = body.pubkey;
      guest.candidates = body.candidates;
      guest.ready = true;
      guest.ready_seq = room.next_ready_seq;
      room.next_ready_seq += 1;
      await this.storage.transaction(async (txn) => {
        await txn.put("room", room);
        await txn.put(`guest:${body.guest_id}`, guest);
      });
      this.cachedRoom = room;
      this.cachedGuests.set(body.guest_id, guest);

      // The host hears about the guest at once. A host that is reconnecting
      // gets the guest in the backlog of its next connection.
      const message = guestMessage({
        guest_id: guest.guest_id,
        ready_seq: guest.ready_seq,
        pubkey: body.pubkey,
        candidates: body.candidates,
      });
      for (const ws of this.hostSockets()) {
        try {
          ws.send(message);
        } catch {
          // The socket closed meanwhile.
        }
      }
      return jsonResponse({ ok: true });
    }

    if (url.pathname === "/delete") {
      const body = (await request.json()) as { host_token: string };
      if (!constantTimeEqual(room.host_token, body.host_token)) {
        return errorResponse(403, "invalid room or token");
      }
      await this.deleteRoom();
      return jsonResponse({ ok: true });
    }

    return errorResponse(404, "not found");
  }

  /**
   * Messages from the host: `{"type":"ack","seq":N}` acknowledges guests up to
   * `ready_seq` N, and `{"type":"candidates","candidates":[...]}` replaces the
   * host's candidates after its public address changed.
   */
  async webSocketMessage(ws: WebSocket, message: string | ArrayBuffer): Promise<void> {
    if (typeof message !== "string" || message.length > MAX_BODY_BYTES) return;
    let parsed: Record<string, unknown>;
    try {
      const value: unknown = JSON.parse(message);
      if (!value || typeof value !== "object") return;
      parsed = value as Record<string, unknown>;
    } catch {
      return;
    }
    const attachment = readAttachment(ws);

    if (parsed.type === "ack") {
      const seq = parsed.seq;
      if (typeof seq === "number" && Number.isSafeInteger(seq) && seq > attachment.acked) {
        attachment.acked = seq;
        ws.serializeAttachment(attachment);
      }
      return;
    }

    if (parsed.type === "candidates") {
      const candidates = sanitizeCandidates(parsed.candidates);
      if (!candidates) return;
      const now = Math.floor(Date.now() / 1000);
      // A host changes its address rarely. Many changes in a row would only
      // use up the daily limit on storage writes.
      if (now - attachment.candidates_at < CANDIDATE_UPDATE_MIN_SECS) return;
      const room = await this.loadRoom(now);
      if (!room || JSON.stringify(room.host_candidates) === JSON.stringify(candidates)) return;
      room.host_candidates = candidates;
      await this.storage.put("room", room);
      this.cachedRoom = room;
      attachment.candidates_at = now;
      ws.serializeAttachment(attachment);
    }
  }

  async webSocketClose(ws: WebSocket): Promise<void> {
    closeQuietly(ws, "closed");
    await this.hostLeft(ws);
  }

  async webSocketError(ws: WebSocket): Promise<void> {
    await this.hostLeft(ws);
  }

  /**
   * The host's connection `ws` closed. The room waits
   * `HOST_RECONNECT_GRACE_SECS` for the host to reconnect, unless the room is
   * already deleted or the host already has a newer connection.
   */
  private async hostLeft(ws: WebSocket): Promise<void> {
    this.ackedSeq = Math.max(this.ackedSeq, readAttachment(ws).acked);
    const now = Math.floor(Date.now() / 1000);
    const room = await this.loadRoom(now);
    if (!room || this.hostSockets(ws).length > 0) return;
    const end = now + HOST_RECONNECT_GRACE_SECS;
    await this.setExpiry(room, end, end);
  }

  async alarm(): Promise<void> {
    const now = Math.floor(Date.now() / 1000);
    const room =
      this.cachedRoom ?? (await this.storage.get<RoomRecord>("room")) ?? null;
    this.cachedRoom = room;
    if (!room) {
      await this.deleteRoom();
      return;
    }
    if (this.hostSockets().length > 0) {
      const ttl = roomTtlSeconds(this.env);
      await this.setExpiry(room, now + ttl + HOST_CONNECT_GRACE_SECS, now + ttl);
      return;
    }
    if (room.expires_at > now) {
      await this.storage.setAlarm(room.expires_at * 1000);
      return;
    }
    await this.deleteRoom();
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
      persist?: boolean;
    };
    const persist = body.persist !== false;
    const now = Math.floor(Date.now() / 1000);
    if (this.cached === undefined) {
      this.cached = persist ? ((await this.storage.get<QuotaState>("state")) ?? null) : null;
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
      const retryAfter = Math.max(1, state.window_start + body.window_seconds - now);
      return errorResponse(429, "quota exceeded", retryAfter);
    }

    state.count += 1;
    if (persist) {
      await this.storage.transaction(async (txn) => {
        await txn.put("state", state);
        if (isNewWindow) {
          await txn.setAlarm((state.window_start + body.window_seconds + 60) * 1000);
        }
      });
    }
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
