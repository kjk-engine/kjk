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
use std::hash::Hash;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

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

    /// The kind and key under which one model's derived value is stored on disk.
    fn disk_key(&self, bakes: &Bakes, tag: &str, model: &str) -> (String, store::Key) {
        let key = store::Key::of(
            &format!("sim-bounds/v{SIM_BOUNDS_VERSION}/{tag}"),
            &[
                &bakes.world,
                self.game.as_bytes(),
                self.module.to_ascii_lowercase().as_bytes(),
                model.to_ascii_lowercase().as_bytes(),
            ],
        );
        let kind = format!("bake/{}/{SIM_BOUNDS_KIND_SUFFIX}", self.game);
        (kind, key)
    }

    /// One model's derived value: from memory, else from disk, else from `build`.
    fn model_value<V: Clone>(
        &self,
        memory: &Mutex<HashMap<String, V>>,
        tag: &str,
        model: &str,
        decode: impl FnOnce(&[u8]) -> Option<V>,
        encode: impl FnOnce(&V) -> Vec<u8>,
        build: impl FnOnce() -> V,
    ) -> V {
        kept(memory, self.scoped_key(model), || {
            let Some(bakes) = self.bakes else {
                return build();
            };
            let (kind, key) = self.disk_key(bakes, tag, model);
            if let Some(value) = bakes.store.get(&kind, &key).and_then(|raw| decode(&raw)) {
                return value;
            }
            let value = build();
            let _ = bakes.store.put(&kind, &key, &encode(&value));
            value
        })
    }

    pub fn drawn_boxes(&self, model: &str, build: impl FnOnce() -> Arc<[Bulk]>) -> Arc<[Bulk]> {
        self.model_value(
            &self.cache.drawn,
            "drawn",
            model,
            |raw| decode_bulks(raw).map(Arc::from),
            |boxes| encode_bulks(boxes),
            build,
        )
    }

    pub fn door_open_ms(&self, model: &str, build: impl FnOnce() -> u16) -> u16 {
        self.model_value(
            &self.cache.door_open,
            "door-open",
            model,
            |raw| raw.try_into().ok().map(u16::from_le_bytes),
            |ms| ms.to_le_bytes().to_vec(),
            build,
        )
    }

    pub fn door_opens_twice(&self, model: &str, build: impl FnOnce() -> bool) -> bool {
        self.model_value(
            &self.cache.door_opens_twice,
            "door-twice",
            model,
            decode_flag,
            encode_flag,
            build,
        )
    }

    pub fn transitions(
        &self,
        model: &str,
        build: impl FnOnce() -> Vec<(u16, u32)>,
    ) -> Vec<(u16, u32)> {
        self.model_value(
            &self.cache.transitions,
            "transitions",
            model,
            decode_transitions,
            |clips| encode_transitions(clips),
            build,
        )
    }

    pub fn standing_bulk(&self, model: &str, build: impl FnOnce() -> Option<Bulk>) -> Option<Bulk> {
        self.model_value(
            &self.cache.standing_bulk,
            "standing",
            model,
            decode_opt_bulk,
            |bulk| encode_opt_bulk(*bulk),
            build,
        )
    }

    pub fn attacks(&self, model: &str, build: impl FnOnce() -> (u16, bool)) -> (u16, bool) {
        self.model_value(
            &self.cache.attacks,
            "attacks",
            model,
            |raw| match *raw {
                [low, high, melee] => Some((u16::from_le_bytes([low, high]), melee != 0)),
                _ => None,
            },
            |&(ms, melee)| {
                let [low, high] = ms.to_le_bytes();
                vec![low, high, u8::from(melee)]
            },
            build,
        )
    }

    pub fn humanoid(&self, model: &str, build: impl FnOnce() -> bool) -> bool {
        self.model_value(
            &self.cache.humanoid,
            "humanoid",
            model,
            decode_flag,
            encode_flag,
            build,
        )
    }

    pub fn camera_clips(
        &self,
        model: &str,
        build: impl FnOnce() -> Vec<(String, u32)>,
    ) -> Vec<(String, u32)> {
        self.model_value(
            &self.cache.camera_clips,
            "cam-clips",
            model,
            decode_cam_clips,
            |clips| encode_cam_clips(clips),
            build,
        )
    }

    pub fn body_clips(
        &self,
        table_key: &[u8],
        build: impl FnOnce() -> BodyClipTable,
    ) -> BodyClipTable {
        let mut scoped =
            Vec::with_capacity(self.game.len() + self.module.len() + table_key.len() + 4);
        scoped.push(SIM_BOUNDS_VERSION);
        scoped.extend_from_slice(self.game.as_bytes());
        scoped.push(0);
        scoped.extend_from_slice(self.module.as_bytes());
        scoped.push(0);
        scoped.extend_from_slice(table_key);
        let table = kept(&self.cache.body_clips, scoped, || Arc::new(build()));
        Arc::unwrap_or_clone(table)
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
        kept(&self.cache.minigame, key, build)
    }
}

/// The value that `memory` has under `key`, or the one that `make` returns.
///
/// A cancelled load reads empty data, so a value made during one is returned to
/// that load and never kept. The next load then makes it again from whole data.
fn kept<K: Eq + Hash, V: Clone>(
    memory: &Mutex<HashMap<K, V>>,
    key: K,
    make: impl FnOnce() -> V,
) -> V {
    if let Some(hit) = locked(memory).get(&key) {
        return hit.clone();
    }
    let value = make();
    if !rules::task_budget::is_tainted_or_cancelled() {
        locked(memory).insert(key, value.clone());
    }
    value
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl SimBoundsCache {
    pub fn clear(&self) {
        let SimBoundsCache {
            drawn,
            door_open,
            door_opens_twice,
            transitions,
            standing_bulk,
            attacks,
            humanoid,
            camera_clips,
            body_clips,
            minigame,
        } = self;
        locked(drawn).clear();
        locked(door_open).clear();
        locked(door_opens_twice).clear();
        locked(transitions).clear();
        locked(standing_bulk).clear();
        locked(attacks).clear();
        locked(humanoid).clear();
        locked(camera_clips).clear();
        locked(body_clips).clear();
        locked(minigame).clear();
    }
}

fn encode_flag(flag: &bool) -> Vec<u8> {
    vec![u8::from(*flag)]
}

fn decode_flag(raw: &[u8]) -> Option<bool> {
    match *raw {
        [flag] => Some(flag != 0),
        _ => None,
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
