//! Minimal sans-IO RFC 5389 STUN and RFC 8656 TURN codec over UDP.
//!
//! Covers only what `kjk`'s join-code relay transport (`io::relay`) uses:
//! - STUN Binding (`0x0001` / `0x0101`) to learn our public `srflx` address;
//! - TURN Allocate (`0x0003`), Refresh (`0x0004`), CreatePermission (`0x0008`),
//!   and ChannelBind (`0x0009`) using the long-term credential mechanism
//!   (`USERNAME`, `REALM`, `NONCE`, HMAC-SHA1 `MESSAGE-INTEGRITY`);
//! - TURN `ChannelData` framing (4-byte header) and `Data` indications.
//!
//! Every decoder operates on `&[u8]` without panicking or allocating unbounded
//! memory.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use hmac::{Hmac, Mac};
use md5::{Digest as _, Md5};
use sha1::Sha1;

type HmacSha1 = Hmac<Sha1>;

/// RFC 5389 magic cookie (`0x2112A442`).
pub const MAGIC_COOKIE: u32 = 0x2112_A442;
const MAGIC_BYTES: [u8; 4] = MAGIC_COOKIE.to_be_bytes();

/// Minimum STUN message header length in bytes.
pub const HEADER_LEN: usize = 20;
/// TURN ChannelData header length in bytes (2-byte channel + 2-byte length).
pub const CHANNEL_DATA_HEADER_LEN: usize = 4;
/// Lowest valid TURN channel number (RFC 8656 §12).
pub const CHANNEL_MIN: u16 = 0x4000;
/// Highest valid TURN channel number (RFC 8656 §12).
pub const CHANNEL_MAX: u16 = 0x7FFF;

// STUN / TURN message types.
pub const BINDING_REQUEST: u16 = 0x0001;
pub const BINDING_SUCCESS: u16 = 0x0101;
pub const ALLOCATE_REQUEST: u16 = 0x0003;
pub const ALLOCATE_SUCCESS: u16 = 0x0103;
pub const ALLOCATE_ERROR: u16 = 0x0113;
pub const REFRESH_REQUEST: u16 = 0x0004;
pub const REFRESH_SUCCESS: u16 = 0x0104;
pub const REFRESH_ERROR: u16 = 0x0114;
pub const CREATE_PERMISSION_REQUEST: u16 = 0x0008;
pub const CREATE_PERMISSION_SUCCESS: u16 = 0x0108;
pub const CREATE_PERMISSION_ERROR: u16 = 0x0118;
pub const CHANNEL_BIND_REQUEST: u16 = 0x0009;
pub const CHANNEL_BIND_SUCCESS: u16 = 0x0109;
pub const CHANNEL_BIND_ERROR: u16 = 0x0119;
pub const DATA_INDICATION: u16 = 0x0017;

// STUN / TURN attribute types.
const ATTR_MAPPED_ADDRESS: u16 = 0x0001;
const ATTR_USERNAME: u16 = 0x0006;
const ATTR_MESSAGE_INTEGRITY: u16 = 0x0008;
const ATTR_ERROR_CODE: u16 = 0x0009;
const ATTR_CHANNEL_NUMBER: u16 = 0x000C;
const ATTR_LIFETIME: u16 = 0x000D;
const ATTR_XOR_PEER_ADDRESS: u16 = 0x0012;
const ATTR_DATA: u16 = 0x0013;
const ATTR_REALM: u16 = 0x0014;
const ATTR_NONCE: u16 = 0x0015;
const ATTR_XOR_RELAYED_ADDRESS: u16 = 0x0016;
const ATTR_REQUESTED_TRANSPORT: u16 = 0x0019;
const ATTR_XOR_MAPPED_ADDRESS: u16 = 0x0020;

const FAMILY_IPV4: u8 = 0x01;
const FAMILY_IPV6: u8 = 0x02;
const PROTO_UDP: u8 = 17;

/// Long-term TURN credentials (RFC 5389 §10.2 / RFC 8656).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthParams {
    pub username: String,
    pub password: String,
    pub realm: String,
    pub nonce: String,
}

impl AuthParams {
    /// RFC 5389 §15.4 long-term credential key: `MD5(username ":" realm ":" password)`.
    pub fn long_term_key(&self) -> [u8; 16] {
        let mut hasher = Md5::new();
        hasher.update(self.username.as_bytes());
        hasher.update(b":");
        hasher.update(self.realm.as_bytes());
        hasher.update(b":");
        hasher.update(self.password.as_bytes());
        let out = hasher.finalize();
        let mut key = [0u8; 16];
        key.copy_from_slice(&out);
        key
    }
}

/// Errors decoding a STUN/TURN message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StunError {
    TooShort,
    BadHeader,
    Truncated,
}

impl fmt::Display for StunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StunError::TooShort => f.write_str("STUN message shorter than 20 bytes"),
            StunError::BadHeader => f.write_str("invalid STUN header or magic cookie"),
            StunError::Truncated => f.write_str("truncated STUN payload or attribute"),
        }
    }
}

/// Decoded STUN/TURN message with the attributes `io::relay` cares about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StunMessage {
    pub msg_type: u16,
    pub tx_id: [u8; 12],
    pub mapped_addr: Option<SocketAddr>,
    pub relayed_addr: Option<SocketAddr>,
    pub peer_addr: Option<SocketAddr>,
    pub data: Option<Vec<u8>>,
    pub realm: Option<String>,
    pub nonce: Option<String>,
    pub lifetime: Option<u32>,
    pub error_code: Option<(u16, String)>,
    pub channel_number: Option<u16>,
    pub username: Option<String>,
}

/// Returns true if `bytes` has a valid STUN header and magic cookie (RFC 5389 §6).
pub fn is_stun(bytes: &[u8]) -> bool {
    bytes.len() >= HEADER_LEN && (bytes[0] & 0xC0) == 0 && bytes[4..8] == MAGIC_BYTES
}

/// Returns true if `bytes` starts with a TURN ChannelData header (`0x4000..=0x7FFF`).
pub fn is_channel_data(bytes: &[u8]) -> bool {
    bytes.len() >= CHANNEL_DATA_HEADER_LEN && (0x40..=0x7F).contains(&bytes[0])
}

/// Frames `payload` as a TURN ChannelData UDP datagram (RFC 8656 §12.4).
pub fn encode_channel_data(channel: u16, payload: &[u8]) -> Option<Vec<u8>> {
    if !(CHANNEL_MIN..=CHANNEL_MAX).contains(&channel) {
        return None;
    }
    let len = u16::try_from(payload.len()).ok()?;
    let mut out = Vec::with_capacity(CHANNEL_DATA_HEADER_LEN + payload.len());
    out.extend_from_slice(&channel.to_be_bytes());
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(payload);
    Some(out)
}

/// Unwraps a TURN ChannelData UDP datagram into `(channel, payload)`.
pub fn decode_channel_data(bytes: &[u8]) -> Option<(u16, &[u8])> {
    if bytes.len() < CHANNEL_DATA_HEADER_LEN {
        return None;
    }
    let channel = u16::from_be_bytes([bytes[0], bytes[1]]);
    if !(CHANNEL_MIN..=CHANNEL_MAX).contains(&channel) {
        return None;
    }
    let len = usize::from(u16::from_be_bytes([bytes[2], bytes[3]]));
    let end = CHANNEL_DATA_HEADER_LEN.checked_add(len)?;
    if bytes.len() < end {
        return None;
    }
    Some((channel, &bytes[CHANNEL_DATA_HEADER_LEN..end]))
}

/// Encodes a STUN Binding Request.
pub fn encode_binding_request(tx_id: [u8; 12]) -> Vec<u8> {
    let builder = Builder::new(BINDING_REQUEST, tx_id);
    builder.finish(None)
}

/// Encodes a TURN Allocate Request for UDP (`REQUESTED-TRANSPORT = 17`).
pub fn encode_allocate_request(tx_id: [u8; 12], auth: Option<&AuthParams>) -> Vec<u8> {
    let mut builder = Builder::new(ALLOCATE_REQUEST, tx_id);
    builder.attr(ATTR_REQUESTED_TRANSPORT, &[PROTO_UDP, 0, 0, 0]);
    builder.finish(auth)
}

/// Encodes a TURN Refresh Request with `lifetime_secs` (`0` deallocates).
pub fn encode_refresh_request(tx_id: [u8; 12], lifetime_secs: u32, auth: &AuthParams) -> Vec<u8> {
    let mut builder = Builder::new(REFRESH_REQUEST, tx_id);
    builder.attr(ATTR_LIFETIME, &lifetime_secs.to_be_bytes());
    builder.finish(Some(auth))
}

/// Encodes a TURN CreatePermission Request for `peer`.
pub fn encode_create_permission_request(
    tx_id: [u8; 12],
    peer: SocketAddr,
    auth: &AuthParams,
) -> Vec<u8> {
    let mut builder = Builder::new(CREATE_PERMISSION_REQUEST, tx_id);
    let encoded = encode_xor_addr(peer, tx_id);
    builder.attr(ATTR_XOR_PEER_ADDRESS, &encoded);
    builder.finish(Some(auth))
}

/// Encodes a TURN ChannelBind Request binding `channel` (`0x4000..=0x7FFF`) to `peer`.
pub fn encode_channel_bind_request(
    tx_id: [u8; 12],
    channel: u16,
    peer: SocketAddr,
    auth: &AuthParams,
) -> Vec<u8> {
    let mut builder = Builder::new(CHANNEL_BIND_REQUEST, tx_id);
    let mut chan_val = [0u8; 4];
    chan_val[0..2].copy_from_slice(&channel.to_be_bytes());
    builder.attr(ATTR_CHANNEL_NUMBER, &chan_val);
    let encoded = encode_xor_addr(peer, tx_id);
    builder.attr(ATTR_XOR_PEER_ADDRESS, &encoded);
    builder.finish(Some(auth))
}

/// Encodes a STUN Binding Success Response (used by in-process mock STUN/TURN tests).
pub fn encode_binding_success(tx_id: [u8; 12], mapped: SocketAddr) -> Vec<u8> {
    let mut builder = Builder::new(BINDING_SUCCESS, tx_id);
    let encoded = encode_xor_addr(mapped, tx_id);
    builder.attr(ATTR_XOR_MAPPED_ADDRESS, &encoded);
    builder.finish(None)
}

/// Encodes a TURN 401 Unauthorized error response with `realm` and `nonce`.
pub fn encode_error_401(msg_type: u16, tx_id: [u8; 12], realm: &str, nonce: &str) -> Vec<u8> {
    let mut builder = Builder::new(msg_type, tx_id);
    let mut err = vec![0, 0, 4, 1];
    err.extend_from_slice(b"Unauthorized");
    builder.attr(ATTR_ERROR_CODE, &err);
    builder.attr(ATTR_REALM, realm.as_bytes());
    builder.attr(ATTR_NONCE, nonce.as_bytes());
    builder.finish(None)
}

/// Encodes a TURN Allocate Success Response with relayed and mapped addresses and lifetime.
pub fn encode_allocate_success(
    tx_id: [u8; 12],
    relayed: SocketAddr,
    mapped: SocketAddr,
    lifetime_secs: u32,
) -> Vec<u8> {
    let mut builder = Builder::new(ALLOCATE_SUCCESS, tx_id);
    builder.attr(ATTR_XOR_RELAYED_ADDRESS, &encode_xor_addr(relayed, tx_id));
    builder.attr(ATTR_XOR_MAPPED_ADDRESS, &encode_xor_addr(mapped, tx_id));
    builder.attr(ATTR_LIFETIME, &lifetime_secs.to_be_bytes());
    builder.finish(None)
}

/// Encodes a TURN Refresh Success Response.
pub fn encode_refresh_success(tx_id: [u8; 12], lifetime_secs: u32) -> Vec<u8> {
    let mut builder = Builder::new(REFRESH_SUCCESS, tx_id);
    builder.attr(ATTR_LIFETIME, &lifetime_secs.to_be_bytes());
    builder.finish(None)
}

/// Encodes an empty TURN success response (CreatePermission / ChannelBind).
pub fn encode_empty_success(msg_type: u16, tx_id: [u8; 12]) -> Vec<u8> {
    Builder::new(msg_type, tx_id).finish(None)
}

/// Encodes a TURN Data Indication delivering `data` from `peer`.
pub fn encode_data_indication(tx_id: [u8; 12], peer: SocketAddr, data: &[u8]) -> Vec<u8> {
    let mut builder = Builder::new(DATA_INDICATION, tx_id);
    builder.attr(ATTR_XOR_PEER_ADDRESS, &encode_xor_addr(peer, tx_id));
    builder.attr(ATTR_DATA, data);
    builder.finish(None)
}

/// Decodes a STUN or TURN message.
pub fn decode_message(bytes: &[u8]) -> Result<StunMessage, StunError> {
    if bytes.len() < HEADER_LEN {
        return Err(StunError::TooShort);
    }
    if (bytes[0] & 0xC0) != 0 || bytes[4..8] != MAGIC_BYTES {
        return Err(StunError::BadHeader);
    }
    let msg_type = u16::from_be_bytes([bytes[0], bytes[1]]);
    let body_len = usize::from(u16::from_be_bytes([bytes[2], bytes[3]]));
    if !body_len.is_multiple_of(4) {
        return Err(StunError::BadHeader);
    }
    let end = HEADER_LEN
        .checked_add(body_len)
        .ok_or(StunError::Truncated)?;
    if bytes.len() < end {
        return Err(StunError::Truncated);
    }
    let mut tx_id = [0u8; 12];
    tx_id.copy_from_slice(&bytes[8..20]);

    let mut msg = StunMessage {
        msg_type,
        tx_id,
        mapped_addr: None,
        relayed_addr: None,
        peer_addr: None,
        data: None,
        realm: None,
        nonce: None,
        lifetime: None,
        error_code: None,
        channel_number: None,
        username: None,
    };

    let mut plain_mapped = None;
    let mut cursor = HEADER_LEN;
    while cursor < end {
        if end - cursor < 4 {
            return Err(StunError::Truncated);
        }
        let attr_type = u16::from_be_bytes([bytes[cursor], bytes[cursor + 1]]);
        let attr_len = usize::from(u16::from_be_bytes([bytes[cursor + 2], bytes[cursor + 3]]));
        cursor += 4;
        let val_end = cursor.checked_add(attr_len).ok_or(StunError::Truncated)?;
        if val_end > end {
            return Err(StunError::Truncated);
        }
        let val = &bytes[cursor..val_end];
        let pad = (4 - (attr_len % 4)) % 4;
        cursor = val_end.checked_add(pad).ok_or(StunError::Truncated)?;
        if cursor > end {
            return Err(StunError::Truncated);
        }

        match attr_type {
            ATTR_XOR_MAPPED_ADDRESS => {
                if let Some(addr) = decode_xor_addr(val, tx_id) {
                    msg.mapped_addr = Some(addr);
                }
            }
            ATTR_MAPPED_ADDRESS => {
                if let Some(addr) = decode_plain_addr(val) {
                    plain_mapped = Some(addr);
                }
            }
            ATTR_XOR_RELAYED_ADDRESS => {
                if let Some(addr) = decode_xor_addr(val, tx_id) {
                    msg.relayed_addr = Some(addr);
                }
            }
            ATTR_XOR_PEER_ADDRESS => {
                if let Some(addr) = decode_xor_addr(val, tx_id) {
                    msg.peer_addr = Some(addr);
                }
            }
            ATTR_DATA => {
                msg.data = Some(val.to_vec());
            }
            ATTR_REALM => {
                if let Ok(text) = std::str::from_utf8(val) {
                    msg.realm = Some(text.to_string());
                }
            }
            ATTR_NONCE => {
                if let Ok(text) = std::str::from_utf8(val) {
                    msg.nonce = Some(text.to_string());
                }
            }
            ATTR_USERNAME => {
                if let Ok(text) = std::str::from_utf8(val) {
                    msg.username = Some(text.to_string());
                }
            }
            ATTR_LIFETIME if val.len() == 4 => {
                msg.lifetime = Some(u32::from_be_bytes([val[0], val[1], val[2], val[3]]));
            }
            ATTR_CHANNEL_NUMBER if val.len() == 4 => {
                msg.channel_number = Some(u16::from_be_bytes([val[0], val[1]]));
            }
            ATTR_ERROR_CODE if val.len() >= 4 => {
                let class = u16::from(val[2] & 0x07);
                let number = u16::from(val[3]);
                let code = class * 100 + number;
                let reason = String::from_utf8_lossy(&val[4..]).into_owned();
                msg.error_code = Some((code, reason));
            }
            _ => {}
        }
    }

    if msg.mapped_addr.is_none() {
        msg.mapped_addr = plain_mapped;
    }

    Ok(msg)
}

/// Verifies `MESSAGE-INTEGRITY` (HMAC-SHA1) on a STUN/TURN request using `auth`.
pub fn verify_message_integrity(bytes: &[u8], auth: &AuthParams) -> bool {
    if bytes.len() < HEADER_LEN || (bytes[0] & 0xC0) != 0 || bytes[4..8] != MAGIC_BYTES {
        return false;
    }
    let body_len = usize::from(u16::from_be_bytes([bytes[2], bytes[3]]));
    let end = match HEADER_LEN.checked_add(body_len) {
        Some(end) if end <= bytes.len() && body_len.is_multiple_of(4) => end,
        _ => return false,
    };

    let mut cursor = HEADER_LEN;
    while cursor + 4 <= end {
        let attr_type = u16::from_be_bytes([bytes[cursor], bytes[cursor + 1]]);
        let attr_len = usize::from(u16::from_be_bytes([bytes[cursor + 2], bytes[cursor + 3]]));
        let val_start = cursor + 4;
        let Some(val_end) = val_start.checked_add(attr_len) else {
            return false;
        };
        if val_end > end {
            return false;
        }
        if attr_type == ATTR_MESSAGE_INTEGRITY {
            if attr_len != 20 {
                return false;
            }
            let expected_tag = &bytes[val_start..val_end];
            let mut prefix = bytes[..cursor].to_vec();
            let adjusted_len = (val_end - HEADER_LEN) as u16;
            prefix[2..4].copy_from_slice(&adjusted_len.to_be_bytes());
            let key = auth.long_term_key();
            let Ok(mut mac) = HmacSha1::new_from_slice(&key) else {
                return false;
            };
            mac.update(&prefix);
            return mac.verify_slice(expected_tag).is_ok();
        }
        let pad = (4 - (attr_len % 4)) % 4;
        cursor = match val_end.checked_add(pad) {
            Some(next) if next <= end => next,
            _ => return false,
        };
    }
    false
}

struct Builder {
    buf: Vec<u8>,
}

impl Builder {
    fn new(msg_type: u16, tx_id: [u8; 12]) -> Self {
        let mut buf = Vec::with_capacity(128);
        buf.extend_from_slice(&msg_type.to_be_bytes());
        buf.extend_from_slice(&0u16.to_be_bytes());
        buf.extend_from_slice(&MAGIC_BYTES);
        buf.extend_from_slice(&tx_id);
        Self { buf }
    }

    fn attr(&mut self, attr_type: u16, value: &[u8]) {
        self.buf.extend_from_slice(&attr_type.to_be_bytes());
        let len = u16::try_from(value.len()).unwrap_or(u16::MAX);
        self.buf.extend_from_slice(&len.to_be_bytes());
        self.buf.extend_from_slice(&value[..usize::from(len)]);
        let pad = (4 - (usize::from(len) % 4)) % 4;
        for _ in 0..pad {
            self.buf.push(0);
        }
    }

    fn finish(mut self, auth: Option<&AuthParams>) -> Vec<u8> {
        if let Some(auth) = auth {
            self.attr(ATTR_USERNAME, auth.username.as_bytes());
            self.attr(ATTR_REALM, auth.realm.as_bytes());
            self.attr(ATTR_NONCE, auth.nonce.as_bytes());

            // RFC 5389 §15.4: length field includes the MESSAGE-INTEGRITY attribute itself (24 bytes).
            let len_with_mi = (self.buf.len() - HEADER_LEN + 24) as u16;
            self.buf[2..4].copy_from_slice(&len_with_mi.to_be_bytes());

            let key = auth.long_term_key();
            if let Ok(mut mac) = HmacSha1::new_from_slice(&key) {
                mac.update(&self.buf);
                let tag = mac.finalize().into_bytes();
                self.attr(ATTR_MESSAGE_INTEGRITY, &tag);
            }
        }
        let body_len = (self.buf.len() - HEADER_LEN) as u16;
        self.buf[2..4].copy_from_slice(&body_len.to_be_bytes());
        self.buf
    }
}

fn encode_xor_addr(addr: SocketAddr, tx_id: [u8; 12]) -> Vec<u8> {
    let xport = addr.port() ^ ((MAGIC_COOKIE >> 16) as u16);
    match addr.ip() {
        IpAddr::V4(v4) => {
            let mut out = Vec::with_capacity(8);
            out.push(0);
            out.push(FAMILY_IPV4);
            out.extend_from_slice(&xport.to_be_bytes());
            let octets = v4.octets();
            for i in 0..4 {
                out.push(octets[i] ^ MAGIC_BYTES[i]);
            }
            out
        }
        IpAddr::V6(v6) => {
            let mut out = Vec::with_capacity(20);
            out.push(0);
            out.push(FAMILY_IPV6);
            out.extend_from_slice(&xport.to_be_bytes());
            let octets = v6.octets();
            let mut mask = [0u8; 16];
            mask[0..4].copy_from_slice(&MAGIC_BYTES);
            mask[4..16].copy_from_slice(&tx_id);
            for i in 0..16 {
                out.push(octets[i] ^ mask[i]);
            }
            out
        }
    }
}

fn decode_xor_addr(val: &[u8], tx_id: [u8; 12]) -> Option<SocketAddr> {
    if val.len() < 4 {
        return None;
    }
    let family = val[1];
    let xport = u16::from_be_bytes([val[2], val[3]]);
    let port = xport ^ ((MAGIC_COOKIE >> 16) as u16);
    match family {
        FAMILY_IPV4 if val.len() == 8 => {
            let mut ip = [0u8; 4];
            for i in 0..4 {
                ip[i] = val[4 + i] ^ MAGIC_BYTES[i];
            }
            Some(SocketAddr::new(IpAddr::V4(Ipv4Addr::from(ip)), port))
        }
        FAMILY_IPV6 if val.len() == 20 => {
            let mut mask = [0u8; 16];
            mask[0..4].copy_from_slice(&MAGIC_BYTES);
            mask[4..16].copy_from_slice(&tx_id);
            let mut ip = [0u8; 16];
            for i in 0..16 {
                ip[i] = val[4 + i] ^ mask[i];
            }
            Some(SocketAddr::new(IpAddr::V6(Ipv6Addr::from(ip)), port))
        }
        _ => None,
    }
}

fn decode_plain_addr(val: &[u8]) -> Option<SocketAddr> {
    if val.len() < 4 {
        return None;
    }
    let family = val[1];
    let port = u16::from_be_bytes([val[2], val[3]]);
    match family {
        FAMILY_IPV4 if val.len() == 8 => {
            let ip = Ipv4Addr::new(val[4], val[5], val[6], val[7]);
            Some(SocketAddr::new(IpAddr::V4(ip), port))
        }
        FAMILY_IPV6 if val.len() == 20 => {
            let mut octets = [0u8; 16];
            octets.copy_from_slice(&val[4..20]);
            Some(SocketAddr::new(IpAddr::V6(Ipv6Addr::from(octets)), port))
        }
        _ => None,
    }
}
