//! Cached and disk-baked simulation geometry/timing bounds (`sim-bounds-v1`, Seam 10 / PR 4.0-pre).
//!
//! Eliminates `ResType::MDL` and `ResType::MDX` reads on warm `AreaCache` /
//! baked runs by caching every sim-side derivation from model files both in
//! memory (on `AreaCache`) and optionally in `Bakes::store` (`bake/{game}/sim-bounds-v1`):
//!
//! - Placeable rest-pose drawn boxes (`doors::drawn_boxes`)
//! - Door opening walkmesh swap time (`doors::door_open_ms`) & dual-opening flag (`ways`)
//! - Placeable transition clip durations (`doors::transitions`)
//! - Creature standing bulk (`sheets::Tables::standing`)
//! - Creature attack hit timing & melee set flag (`sheets::Tables::attacks`)
//! - Creature humanoid skeleton flag (`sheets::Tables::humanoid`)
//! - Dialogue camera model clip lengths (`library::camera_clips`)
//! - Body animation clip table (`library::body_clips`, in-memory alongside `clips-v1`)
//! - Minigame track splines & obstacle bounds (`minigame::rules`)

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, PoisonError};

use sim::module::Bulk;

use crate::Bakes;

/// Disk bake format tag under `bake/{game}/sim-bounds-v1`.
/// Bump `SIM_BOUNDS_VERSION` whenever any sim-bounds derivation changes (`H4`).
pub const SIM_BOUNDS_VERSION: u8 = 2;
const SIM_BOUNDS_KIND_SUFFIX: &str = "sim-bounds-v1";

/// Cached body animation clip durations keyed by `(appearance, clip)`.
pub(crate) type BodyClipTable = BTreeMap<(u16, u16), u32>;

/// Cached sim-side derivations from `MDL`/`MDX` resources held inside [`crate::AreaCache`].
#[derive(Default)]
pub(crate) struct SimBoundsCache {
    drawn: Mutex<HashMap<String, Arc<[Bulk]>>>,
    door_open: Mutex<HashMap<String, u16>>,
    door_opens_twice: Mutex<HashMap<String, bool>>,
    transitions: Mutex<HashMap<String, Vec<(u16, u32)>>>,
    standing_bulk: Mutex<HashMap<String, Option<Bulk>>>,
    attacks: Mutex<HashMap<String, (u16, bool)>>,
    humanoid: Mutex<HashMap<String, bool>>,
    camera_clips: Mutex<HashMap<String, Vec<(String, u32)>>>,
    body_clips: Mutex<HashMap<Vec<u8>, Arc<BodyClipTable>>>,
    minigame: Mutex<HashMap<(String, String, u32), sim::minigame::Rules>>,
}

/// Optional context pairing an in-memory [`SimBoundsCache`] with disk [`Bakes`].
#[derive(Clone, Copy)]
pub(crate) struct SimBoundsCtx<'a> {
    pub cache: &'a SimBoundsCache,
    pub bakes: Option<&'a Bakes>,
    pub game: &'a str,
    pub module: &'a str,
}

impl<'a> SimBoundsCtx<'a> {
    /// Builds a collision-free in-memory cache key scoped by derivation version,
    /// game, module, and active world digest (`H4`) so module-specific model
    /// overrides and K1/TSL installations never poison each other.
    fn scoped_key(&self, model: &str) -> String {
        let game = self.game.to_ascii_lowercase();
        let module = self.module.to_ascii_lowercase();
        let model = model.to_ascii_lowercase();
        match self.bakes {
            Some(b) => format!(
                "v{SIM_BOUNDS_VERSION}|{game}|{module}|{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}|{model}",
                b.world[0],
                b.world[1],
                b.world[2],
                b.world[3],
                b.world[4],
                b.world[5],
                b.world[6],
                b.world[7],
            ),
            None => format!("v{SIM_BOUNDS_VERSION}|{game}|{module}||{model}"),
        }
    }

    fn disk_get(&self, tag: &str, model: &str) -> Option<Vec<u8>> {
        let bakes = self.bakes?;
        let model_lower = model.to_ascii_lowercase();
        let module_lower = self.module.to_ascii_lowercase();
        let key = store::Key::of(
            &format!("sim-bounds/v{SIM_BOUNDS_VERSION}/{tag}"),
            &[
                &bakes.world,
                self.game.as_bytes(),
                module_lower.as_bytes(),
                model_lower.as_bytes(),
            ],
        );
        let kind = format!("bake/{}/{SIM_BOUNDS_KIND_SUFFIX}", self.game);
        bakes.store.get(&kind, &key)
    }

    fn disk_put(&self, tag: &str, model: &str, bytes: &[u8]) {
        let Some(bakes) = self.bakes else {
            return;
        };
        let model_lower = model.to_ascii_lowercase();
        let module_lower = self.module.to_ascii_lowercase();
        let key = store::Key::of(
            &format!("sim-bounds/v{SIM_BOUNDS_VERSION}/{tag}"),
            &[
                &bakes.world,
                self.game.as_bytes(),
                module_lower.as_bytes(),
                model_lower.as_bytes(),
            ],
        );
        let kind = format!("bake/{}/{SIM_BOUNDS_KIND_SUFFIX}", self.game);
        let _ = bakes.store.put(&kind, &key, bytes);
    }

    pub fn drawn_boxes(&self, model: &str, build: impl FnOnce() -> Arc<[Bulk]>) -> Arc<[Bulk]> {
        let key = self.scoped_key(model);
        if let Some(hit) = self
            .cache
            .drawn
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&key)
        {
            return Arc::clone(hit);
        }
        if let Some(bytes) = self.disk_get("drawn", model)
            && let Some(decoded) = decode_bulks(&bytes)
        {
            let arc: Arc<[Bulk]> = Arc::from(decoded);
            self.cache
                .drawn
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(key, Arc::clone(&arc));
            return arc;
        }
        let val = build();
        self.disk_put("drawn", model, &encode_bulks(&val));
        self.cache
            .drawn
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key, Arc::clone(&val));
        val
    }

    pub fn door_open_ms(&self, model: &str, build: impl FnOnce() -> u16) -> u16 {
        let key = self.scoped_key(model);
        if let Some(&hit) = self
            .cache
            .door_open
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&key)
        {
            return hit;
        }
        if let Some(bytes) = self.disk_get("door-open", model)
            && let Ok(arr) = <[u8; 2]>::try_from(bytes.as_slice())
        {
            let val = u16::from_le_bytes(arr);
            self.cache
                .door_open
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(key, val);
            return val;
        }
        let val = build();
        self.disk_put("door-open", model, &val.to_le_bytes());
        self.cache
            .door_open
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key, val);
        val
    }

    pub fn door_opens_twice(&self, model: &str, build: impl FnOnce() -> bool) -> bool {
        let key = self.scoped_key(model);
        if let Some(&hit) = self
            .cache
            .door_opens_twice
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&key)
        {
            return hit;
        }
        if let Some(bytes) = self.disk_get("door-twice", model)
            && bytes.len() == 1
        {
            let val = bytes[0] != 0;
            self.cache
                .door_opens_twice
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(key, val);
            return val;
        }
        let val = build();
        self.disk_put("door-twice", model, &[u8::from(val)]);
        self.cache
            .door_opens_twice
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key, val);
        val
    }

    pub fn transitions(
        &self,
        model: &str,
        build: impl FnOnce() -> Vec<(u16, u32)>,
    ) -> Vec<(u16, u32)> {
        let key = self.scoped_key(model);
        if let Some(hit) = self
            .cache
            .transitions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&key)
        {
            return hit.clone();
        }
        if let Some(bytes) = self.disk_get("transitions", model)
            && let Some(decoded) = decode_transitions(&bytes)
        {
            self.cache
                .transitions
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(key, decoded.clone());
            return decoded;
        }
        let val = build();
        self.disk_put("transitions", model, &encode_transitions(&val));
        self.cache
            .transitions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key, val.clone());
        val
    }

    pub fn standing_bulk(&self, model: &str, build: impl FnOnce() -> Option<Bulk>) -> Option<Bulk> {
        let key = self.scoped_key(model);
        if let Some(&hit) = self
            .cache
            .standing_bulk
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&key)
        {
            return hit;
        }
        if let Some(bytes) = self.disk_get("standing", model)
            && let Some(decoded) = decode_opt_bulk(&bytes)
        {
            self.cache
                .standing_bulk
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(key, decoded);
            return decoded;
        }
        let val = build();
        self.disk_put("standing", model, &encode_opt_bulk(val));
        self.cache
            .standing_bulk
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key, val);
        val
    }

    pub fn attacks(&self, model: &str, build: impl FnOnce() -> (u16, bool)) -> (u16, bool) {
        let key = self.scoped_key(model);
        if let Some(&hit) = self
            .cache
            .attacks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&key)
        {
            return hit;
        }
        if let Some(bytes) = self.disk_get("attacks", model)
            && bytes.len() == 3
        {
            let val = (u16::from_le_bytes([bytes[0], bytes[1]]), bytes[2] != 0);
            self.cache
                .attacks
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(key, val);
            return val;
        }
        let val = build();
        let mut raw = [0u8; 3];
        raw[..2].copy_from_slice(&val.0.to_le_bytes());
        raw[2] = u8::from(val.1);
        self.disk_put("attacks", model, &raw);
        self.cache
            .attacks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key, val);
        val
    }

    pub fn humanoid(&self, model: &str, build: impl FnOnce() -> bool) -> bool {
        let key = self.scoped_key(model);
        if let Some(&hit) = self
            .cache
            .humanoid
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&key)
        {
            return hit;
        }
        if let Some(bytes) = self.disk_get("humanoid", model)
            && bytes.len() == 1
        {
            let val = bytes[0] != 0;
            self.cache
                .humanoid
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(key, val);
            return val;
        }
        let val = build();
        self.disk_put("humanoid", model, &[u8::from(val)]);
        self.cache
            .humanoid
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key, val);
        val
    }

    pub fn camera_clips(
        &self,
        model: &str,
        build: impl FnOnce() -> Vec<(String, u32)>,
    ) -> Vec<(String, u32)> {
        let key = self.scoped_key(model);
        if let Some(hit) = self
            .cache
            .camera_clips
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&key)
        {
            return hit.clone();
        }
        if let Some(bytes) = self.disk_get("cam-clips", model)
            && let Some(decoded) = decode_cam_clips(&bytes)
        {
            self.cache
                .camera_clips
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(key, decoded.clone());
            return decoded;
        }
        let val = build();
        self.disk_put("cam-clips", model, &encode_cam_clips(&val));
        self.cache
            .camera_clips
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key, val.clone());
        val
    }

    pub fn body_clips(
        &self,
        table_key: &[u8],
        build: impl FnOnce() -> BTreeMap<(u16, u16), u32>,
    ) -> BTreeMap<(u16, u16), u32> {
        let mut scoped =
            Vec::with_capacity(self.game.len() + self.module.len() + table_key.len() + 4);
        scoped.push(SIM_BOUNDS_VERSION);
        scoped.extend_from_slice(self.game.as_bytes());
        scoped.push(0);
        scoped.extend_from_slice(self.module.as_bytes());
        scoped.push(0);
        scoped.extend_from_slice(table_key);
        if let Some(hit) = self
            .cache
            .body_clips
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&scoped)
        {
            return (**hit).clone();
        }
        let val = build();
        self.cache
            .body_clips
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(scoped, Arc::new(val.clone()));
        val
    }

    pub fn minigame(
        &self,
        module: &str,
        per_player_hp: u32,
        build: impl FnOnce() -> sim::minigame::Rules,
    ) -> sim::minigame::Rules {
        let key = (
            self.game.to_ascii_lowercase(),
            module.to_ascii_lowercase(),
            per_player_hp,
        );
        if let Some(hit) = self
            .cache
            .minigame
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&key)
        {
            return hit.clone();
        }
        let val = build();
        self.cache
            .minigame
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key, val.clone());
        val
    }
}

impl SimBoundsCache {
    pub fn clear(&self) {
        self.drawn
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        self.door_open
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        self.door_opens_twice
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        self.transitions
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        self.standing_bulk
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        self.attacks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        self.humanoid
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        self.camera_clips
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        self.body_clips
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        self.minigame
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }
}

fn encode_bulk(b: &Bulk, out: &mut Vec<u8>) {
    for v in b.min.iter().chain(&b.max) {
        out.extend_from_slice(&v.to_bits().to_le_bytes());
    }
}

fn decode_bulk(bytes: &mut &[u8]) -> Option<Bulk> {
    if bytes.len() < 24 {
        return None;
    }
    let mut v = [0.0f32; 6];
    for slot in &mut v {
        let (head, rest) = bytes.split_first_chunk::<4>()?;
        *slot = f32::from_bits(u32::from_le_bytes(*head));
        *bytes = rest;
    }
    Some(Bulk {
        min: [v[0], v[1], v[2]],
        max: [v[3], v[4], v[5]],
    })
}

fn encode_bulks(bulks: &[Bulk]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + bulks.len() * 24);
    out.extend_from_slice(
        &u32::try_from(bulks.len())
            .expect("bulks fit u32")
            .to_le_bytes(),
    );
    for b in bulks {
        encode_bulk(b, &mut out);
    }
    out
}

fn decode_bulks(mut bytes: &[u8]) -> Option<Vec<Bulk>> {
    let (head, rest) = bytes.split_first_chunk::<4>()?;
    bytes = rest;
    let n = usize::try_from(u32::from_le_bytes(*head)).ok()?;
    let mut out = Vec::with_capacity(n.min(64));
    for _ in 0..n {
        out.push(decode_bulk(&mut bytes)?);
    }
    bytes.is_empty().then_some(out)
}

fn encode_opt_bulk(bulk: Option<Bulk>) -> Vec<u8> {
    let mut out = Vec::with_capacity(25);
    match bulk {
        None => out.push(0),
        Some(b) => {
            out.push(1);
            encode_bulk(&b, &mut out);
        }
    }
    out
}

fn decode_opt_bulk(mut bytes: &[u8]) -> Option<Option<Bulk>> {
    let (&tag, rest) = bytes.split_first()?;
    bytes = rest;
    let val = match tag {
        0 => None,
        1 => Some(decode_bulk(&mut bytes)?),
        _ => return None,
    };
    bytes.is_empty().then_some(val)
}

fn encode_transitions(items: &[(u16, u32)]) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + items.len() * 6);
    out.extend_from_slice(
        &u32::try_from(items.len())
            .expect("transitions fit u32")
            .to_le_bytes(),
    );
    for &(anim, ms) in items {
        out.extend_from_slice(&anim.to_le_bytes());
        out.extend_from_slice(&ms.to_le_bytes());
    }
    out
}

fn decode_transitions(mut bytes: &[u8]) -> Option<Vec<(u16, u32)>> {
    let (head, rest) = bytes.split_first_chunk::<4>()?;
    bytes = rest;
    let n = usize::try_from(u32::from_le_bytes(*head)).ok()?;
    let mut out = Vec::with_capacity(n.min(64));
    for _ in 0..n {
        let (a, rest) = bytes.split_first_chunk::<2>()?;
        let (m, rest) = rest.split_first_chunk::<4>()?;
        bytes = rest;
        out.push((u16::from_le_bytes(*a), u32::from_le_bytes(*m)));
    }
    bytes.is_empty().then_some(out)
}

fn encode_cam_clips(items: &[(String, u32)]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(
        &u32::try_from(items.len())
            .expect("cam clips fit u32")
            .to_le_bytes(),
    );
    for (name, ms) in items {
        out.extend_from_slice(
            &u32::try_from(name.len())
                .expect("name fits u32")
                .to_le_bytes(),
        );
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&ms.to_le_bytes());
    }
    out
}

fn decode_cam_clips(mut bytes: &[u8]) -> Option<Vec<(String, u32)>> {
    let (head, rest) = bytes.split_first_chunk::<4>()?;
    bytes = rest;
    let n = usize::try_from(u32::from_le_bytes(*head)).ok()?;
    let mut out = Vec::with_capacity(n.min(64));
    for _ in 0..n {
        let (len_b, rest) = bytes.split_first_chunk::<4>()?;
        let len = usize::try_from(u32::from_le_bytes(*len_b)).ok()?;
        let (raw, rest) = rest.split_at_checked(len)?;
        let (ms_b, rest) = rest.split_first_chunk::<4>()?;
        bytes = rest;
        let name = std::str::from_utf8(raw).ok()?.to_string();
        out.push((name, u32::from_le_bytes(*ms_b)));
    }
    bytes.is_empty().then_some(out)
}
