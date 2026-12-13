//! Minimal sans-IO RFC 5389 STUN Binding codec over UDP.
//!
//! Used by `io::relay` to discover our server-reflexive (`srflx`) public
//! `IP:port` from `stun.cloudflare.com:3478` so two players can UDP hole-punch
//! directly to each other without port forwarding or TURN relays.
//!
//! Every decoder operates on `&[u8]` without panicking or allocating unbounded
//! memory.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

/// RFC 5389 magic cookie (`0x2112A442`).
pub const MAGIC_COOKIE: u32 = 0x2112_A442;
const MAGIC_BYTES: [u8; 4] = MAGIC_COOKIE.to_be_bytes();

/// STUN message header length in bytes.
pub const HEADER_LEN: usize = 20;

pub const BINDING_REQUEST: u16 = 0x0001;
pub const BINDING_SUCCESS: u16 = 0x0101;

const ATTR_MAPPED_ADDRESS: u16 = 0x0001;
const ATTR_XOR_MAPPED_ADDRESS: u16 = 0x0020;

const FAMILY_IPV4: u8 = 0x01;
const FAMILY_IPV6: u8 = 0x02;

/// Errors decoding a STUN message.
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

/// Decoded STUN Binding message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StunMessage {
    pub msg_type: u16,
    pub tx_id: [u8; 12],
    pub mapped_addr: Option<SocketAddr>,
}

/// Returns true if `bytes` has a valid STUN header and magic cookie (RFC 5389 §6).
pub fn is_stun(bytes: &[u8]) -> bool {
    bytes.len() >= HEADER_LEN && (bytes[0] & 0xC0) == 0 && bytes[4..8] == MAGIC_BYTES
}

/// Encodes a 20-byte STUN Binding Request.
pub fn encode_binding_request(tx_id: [u8; 12]) -> [u8; HEADER_LEN] {
    let mut out = [0u8; HEADER_LEN];
    out[0..2].copy_from_slice(&BINDING_REQUEST.to_be_bytes());
    out[4..8].copy_from_slice(&MAGIC_BYTES);
    out[8..20].copy_from_slice(&tx_id);
    out
}

/// Encodes a STUN Binding Success Response containing `XOR-MAPPED-ADDRESS`.
pub fn encode_binding_success(tx_id: [u8; 12], mapped: SocketAddr) -> Vec<u8> {
    let attr_val = encode_xor_addr(mapped, tx_id);
    let body_len = (4 + attr_val.len()) as u16;
    let mut out = Vec::with_capacity(HEADER_LEN + usize::from(body_len));
    out.extend_from_slice(&BINDING_SUCCESS.to_be_bytes());
    out.extend_from_slice(&body_len.to_be_bytes());
    out.extend_from_slice(&MAGIC_BYTES);
    out.extend_from_slice(&tx_id);
    out.extend_from_slice(&ATTR_XOR_MAPPED_ADDRESS.to_be_bytes());
    out.extend_from_slice(&(attr_val.len() as u16).to_be_bytes());
    out.extend_from_slice(&attr_val);
    out
}

/// Decodes a STUN Binding message.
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

    let mut xor_mapped = None;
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
            ATTR_XOR_MAPPED_ADDRESS if xor_mapped.is_none() => {
                xor_mapped = decode_xor_addr(val, tx_id);
            }
            ATTR_MAPPED_ADDRESS if plain_mapped.is_none() => {
                plain_mapped = decode_plain_addr(val);
            }
            _ => {}
        }
    }

    Ok(StunMessage {
        msg_type,
        tx_id,
        mapped_addr: xor_mapped.or(plain_mapped),
    })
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
