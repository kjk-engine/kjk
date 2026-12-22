//! The slider bank `mpfb_morphs/<prefix>.mpfbm`: what each slider and each
//! complete face does to the points, the bones and the face file of a body
//! and its head. `docs/HERO-CHARACTERS-PLAN.md` describes the file.
//!
//! `Bank` reads version 1 and version 2. `BankSum` holds the sum of all
//! channels at their present weights. When one slider moves, only the
//! channels whose weight changed are added again.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use asset_odyssey::face::{FaceFile, PARTS};
use serde::Deserialize;

use super::regions::{EYES, REGIONS, Regions};

const MAGIC_1: &[u8; 8] = b"MPFBM001";
const MAGIC_2: &[u8; 8] = b"MPFBM002";

/// One stored step of a normal's change.
const NORMAL_STEP: f32 = 2.0 / 127.0;

/// After this many additions, the sum is made anew, so that rounding errors
/// never grow.
const REBUILD_AFTER: usize = 4096;

/// Which of the two models a mesh or a bone belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum Side {
    Body,
    Head,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MeshSpec {
    pub(crate) is_head: bool,
    pub(crate) node_name: String,
    pub(crate) vert_count: u32,
}

/// How one channel moves the points of one mesh.
#[derive(Debug, Clone)]
pub(crate) struct MeshDelta {
    pub(crate) mesh_idx: u16,
    pub(crate) pos_scale: f32,
    pub(crate) indices: Vec<u32>,
    pub(crate) dpos: Vec<[i16; 3]>,
    pub(crate) dnrm: Vec<[i8; 3]>,
}

#[derive(Debug, Clone)]
pub(crate) struct Channel {
    /// Only messages and tests read it.
    #[allow(dead_code)]
    pub(crate) name: String,
    pub(crate) deltas: Vec<MeshDelta>,
}

/// One row of the slider panel.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Slider {
    pub(crate) id: String,
    pub(crate) label: String,
    pub(crate) tab: String,
    pub(crate) group: String,
    #[serde(default)]
    pub(crate) neg: Option<String>,
    #[serde(default)]
    pub(crate) pos: Option<String>,
    #[serde(default = "minus_one")]
    pub(crate) min: f32,
    #[serde(default = "one")]
    pub(crate) max: f32,
    #[serde(default)]
    pub(crate) default: f32,
}

fn minus_one() -> f32 {
    -1.0
}

fn one() -> f32 {
    1.0
}

/// A complete face that a character can start from.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Shape {
    pub(crate) id: String,
    pub(crate) label: String,
    pub(crate) channel: String,
    #[serde(default)]
    pub(crate) group: String,
}

/// A ready character of the bank: sliders, faces and a look.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Preset {
    pub(crate) id: String,
    pub(crate) label: String,
    #[serde(default)]
    pub(crate) group: String,
    #[serde(default)]
    pub(crate) values: BTreeMap<String, f32>,
    #[serde(default)]
    pub(crate) shapes: BTreeMap<String, f32>,
    #[serde(default)]
    pub(crate) look: serde_json::Map<String, serde_json::Value>,
    #[serde(default)]
    pub(crate) skin: Option<serde_json::Value>,
}

#[derive(Debug, Default, Deserialize)]
struct SkinPoints {
    ids: Vec<u32>,
    mesh: Vec<u16>,
    vertex: Vec<u32>,
}

#[derive(Debug, Deserialize)]
struct HeadSpace {
    hook: [f32; 3],
}

/// A guard as the file has it. It keeps sliders safe when several of them are
/// used together, such as a low brow and a full lid fold.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct GuardText {
    label: String,
    rows: Vec<GuardRowText>,
    add: BTreeMap<String, f32>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct GuardRowText {
    base: f32,
    of: BTreeMap<String, f32>,
}

/// A guard with its channels found. The value of a row is its base plus the
/// sum of its channels' weights times their factors. The guard acts when a row
/// is below 0. The distance of the lowest row below 0, times the factors in
/// `add`, is then added to the weights of the channels in `add`.
#[derive(Debug, Clone)]
pub(crate) struct Guard {
    /// What the guard prevents. Only messages and tests read it.
    #[allow(dead_code)]
    pub(crate) label: String,
    rows: Vec<(f32, Vec<(usize, f32)>)>,
    add: Vec<(usize, f32)>,
}

impl Guard {
    /// How strongly the guard acts at the weights `weights`. 0 is not at all.
    pub(crate) fn strength(&self, weights: &[f32]) -> f32 {
        let lowest = (self.rows.iter())
            .map(|(base, of)| base + of.iter().map(|&(ci, x)| x * weights[ci]).sum::<f32>())
            .fold(0.0, f32::min);
        -lowest
    }
}

type NodeRows = BTreeMap<String, Vec<(String, String, f32, f32, f32)>>;

/// The text block at the end of a version 2 bank, as stored.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Extra {
    sliders: Vec<Slider>,
    shapes: Vec<Shape>,
    corrections: BTreeMap<String, (String, String)>,
    guards: Vec<GuardText>,
    bones: NodeRows,
    bind: NodeRows,
    face: BTreeMap<String, Vec<(u16, u16, f32)>>,
    face_scale: BTreeMap<String, f32>,
    driver_mix: Vec<(u16, u16, f32)>,
    presets: Vec<Preset>,
    skin_points: SkinPoints,
    head_space: Option<HeadSpace>,
}

/// What a channel does besides moving points.
#[derive(Debug, Clone, Default)]
struct ChannelExtra {
    /// Moves of bones at rest, by the number of the bone in `Bank::nodes`.
    bones: Vec<(u16, [f32; 3])>,
    /// The same moves in the space of the skinned mesh.
    binds: Vec<(u16, [f32; 3])>,
    face: Vec<(u16, u16, f32)>,
    face_scale: f32,
}

/// A slider bank in memory.
#[derive(Debug)]
pub(crate) struct Bank {
    pub(crate) version: u8,
    pub(crate) prefix: String,
    pub(crate) baked_macro: [f32; 8],
    pub(crate) meshes: Vec<MeshSpec>,
    pub(crate) channels: BTreeMap<String, usize>,
    pub(crate) channel_list: Vec<Channel>,
    pub(crate) sliders: Vec<Slider>,
    pub(crate) shapes: Vec<Shape>,
    /// The channel of each face in `shapes`.
    faces: Vec<usize>,
    pub(crate) presets: Vec<Preset>,
    /// Channel, and the two channels whose weights are multiplied for it.
    corrections: Vec<(usize, usize, usize)>,
    pub(crate) guards: Vec<Guard>,
    /// The bones that some channel moves.
    pub(crate) nodes: Vec<(Side, String)>,
    extras: Vec<ChannelExtra>,
    /// The numbers that turn face controls into drivers: a control, a column
    /// of `follow`, and the value.
    pub(crate) driver_mix: Vec<(u16, u16, f32)>,
    /// Where a point of the head model lies: the bank's mesh and its vertex.
    pub(crate) skin_points: HashMap<u32, (u16, u32)>,
    /// The place of the head model's root on the body, in metres.
    pub(crate) hook: Option<[f32; 3]>,
}

struct Cursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let slice = self
            .pos
            .checked_add(n)
            .and_then(|end| self.bytes.get(self.pos..end))
            .ok_or_else(|| {
                format!(
                    "slider bank truncated at byte {} (need {n}, len {})",
                    self.pos,
                    self.bytes.len()
                )
            })?;
        self.pos += n;
        Ok(slice)
    }

    /// `n` items of `N` bytes each.
    fn items<const N: usize>(&mut self, n: usize) -> Result<&'a [[u8; N]], String> {
        let bytes = n
            .checked_mul(N)
            .ok_or_else(|| "slider bank byte count overflow".to_string())?;
        Ok(self.take(bytes)?.as_chunks::<N>().0)
    }

    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, String> {
        Ok(u16::from_le_bytes(self.items::<2>(1)?[0]))
    }

    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.items::<4>(1)?[0]))
    }

    fn f32(&mut self) -> Result<f32, String> {
        Ok(f32::from_le_bytes(self.items::<4>(1)?[0]))
    }

    fn text(&mut self) -> Result<String, String> {
        let len = usize::from(self.u16()?);
        std::str::from_utf8(self.take(len)?)
            .map(str::to_string)
            .map_err(|e| format!("invalid UTF-8 in slider bank: {e}"))
    }
}

impl Bank {
    pub(crate) fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        let mut cur = Cursor { bytes, pos: 0 };
        let magic = cur.take(8)?;
        let version = match magic {
            m if m == MAGIC_1 => 1,
            m if m == MAGIC_2 => 2,
            _ => return Err(format!("bad slider bank magic: {magic:?}")),
        };
        let prefix = cur.text()?;
        let mut baked_macro = [0.0f32; 8];
        for slot in &mut baked_macro {
            *slot = cur.f32()?;
        }
        // The base's race and offsets are of no use here, because the sliders
        // start from the base.
        for _ in 0..3 {
            cur.f32()?;
        }
        for _ in 0..cur.u16()? {
            cur.text()?;
            cur.f32()?;
        }
        let mut meshes = Vec::new();
        for _ in 0..cur.u16()? {
            meshes.push(MeshSpec {
                is_head: cur.u8()? != 0,
                node_name: cur.text()?,
                vert_count: cur.u32()?,
            });
        }
        let mut channels = BTreeMap::new();
        let mut channel_list = Vec::new();
        for ci in 0..usize::from(cur.u16()?) {
            let name = cur.text()?;
            let mut deltas = Vec::new();
            for _ in 0..cur.u16()? {
                deltas.push(read_delta(&mut cur, &name, &meshes)?);
            }
            channels.insert(name.clone(), ci);
            channel_list.push(Channel { name, deltas });
        }
        let extra: Extra = if version >= 2 {
            let len = cur.u32()? as usize;
            serde_json::from_slice(cur.take(len)?)
                .map_err(|e| format!("slider bank {prefix}: {e}"))?
        } else {
            Extra::default()
        };
        let mut bank = Self {
            version,
            prefix,
            baked_macro,
            meshes,
            channels,
            channel_list,
            sliders: Vec::new(),
            shapes: Vec::new(),
            faces: Vec::new(),
            presets: Vec::new(),
            corrections: Vec::new(),
            guards: Vec::new(),
            nodes: Vec::new(),
            extras: Vec::new(),
            driver_mix: Vec::new(),
            skin_points: HashMap::new(),
            hook: None,
        };
        bank.take_extra(extra)?;
        Ok(bank)
    }

    /// Sorts the text block into tables by the numbers of channels and bones.
    fn take_extra(&mut self, extra: Extra) -> Result<(), String> {
        let count = self.channel_list.len();
        self.extras = vec![ChannelExtra::default(); count];
        let mut node_at: HashMap<(Side, String), u16> = HashMap::new();
        for (rows, bind) in [(extra.bones, false), (extra.bind, true)] {
            for (channel, moves) in rows {
                let Some(&ci) = self.channels.get(&channel) else {
                    continue;
                };
                for (side, node, x, y, z) in moves {
                    let side = match side.as_str() {
                        "body" => Side::Body,
                        "head" => Side::Head,
                        other => return Err(format!("slider bank: unknown model {other:?}")),
                    };
                    let key = (side, node.to_ascii_lowercase());
                    let next = node_at.len() as u16;
                    let id = *node_at.entry(key.clone()).or_insert_with(|| {
                        self.nodes.push(key);
                        next
                    });
                    let list = if bind {
                        &mut self.extras[ci].binds
                    } else {
                        &mut self.extras[ci].bones
                    };
                    list.push((id, [x, y, z]));
                }
            }
        }
        for (channel, rows) in extra.face {
            if let Some(&ci) = self.channels.get(&channel) {
                self.extras[ci].face = rows;
            }
        }
        for (channel, scale) in extra.face_scale {
            if let Some(&ci) = self.channels.get(&channel) {
                self.extras[ci].face_scale = scale;
            }
        }
        for (channel, (a, b)) in &extra.corrections {
            let find = |name: &String| self.channels.get(name).copied();
            if let (Some(c), Some(a), Some(b)) = (find(channel), find(a), find(b)) {
                self.corrections.push((c, a, b));
            }
        }
        // A channel that the bank does not have always has the weight 0.
        let found = |list: BTreeMap<String, f32>| -> Vec<(usize, f32)> {
            (list.into_iter())
                .filter_map(|(name, x)| Some((*self.channels.get(&name)?, x)))
                .collect()
        };
        self.guards = (extra.guards.into_iter())
            .map(|guard| Guard {
                label: guard.label,
                rows: (guard.rows.into_iter())
                    .map(|row| (row.base, found(row.of)))
                    .collect(),
                add: found(guard.add),
            })
            .collect();
        let has = |name: &Option<String>| {
            name.as_ref()
                .is_some_and(|name| self.channels.contains_key(name))
        };
        self.sliders = extra.sliders;
        self.sliders.retain(|s| has(&s.neg) || has(&s.pos));
        self.shapes = extra.shapes;
        self.shapes
            .retain(|s| self.channels.contains_key(&s.channel));
        self.faces = (self.shapes.iter())
            .map(|s| self.channels[&s.channel])
            .collect();
        self.presets = extra.presets;
        self.driver_mix = extra.driver_mix;
        let points = extra.skin_points;
        if points.ids.len() != points.mesh.len() || points.ids.len() != points.vertex.len() {
            return Err("slider bank: the lists of skin_points differ in length".into());
        }
        for ((id, mesh), vertex) in points.ids.into_iter().zip(points.mesh).zip(points.vertex) {
            let fits = self
                .meshes
                .get(usize::from(mesh))
                .is_some_and(|m| vertex < m.vert_count);
            if !fits {
                return Err(format!(
                    "slider bank: skin point {id} lies outside its mesh"
                ));
            }
            self.skin_points.insert(id, (mesh, vertex));
        }
        self.hook = extra.head_space.map(|space| space.hook);
        Ok(())
    }

    pub(crate) fn slider(&self, id: &str) -> Option<&Slider> {
        self.sliders.iter().find(|s| s.id.eq_ignore_ascii_case(id))
    }

    pub(crate) fn shape(&self, id: &str) -> Option<&Shape> {
        self.shapes.iter().find(|s| s.id.eq_ignore_ascii_case(id))
    }

    /// Makes `out` hold the weight of every channel for the sliders in
    /// `values`, the whole faces in `shapes`, the faces for single regions in
    /// `regions` (region, then face and weight), and `named` channels. After
    /// the channels, `out` has one number for each region of each face: how
    /// much more of the face the region has than the rest of the head.
    pub(crate) fn weights(
        &self,
        values: &BTreeMap<String, f32>,
        shapes: &BTreeMap<String, f32>,
        regions: &BTreeMap<String, BTreeMap<String, f32>>,
        named: &[(&str, f32)],
        out: &mut Vec<f32>,
    ) {
        out.clear();
        out.resize(self.weight_count(), 0.0);
        let mut add = |name: &str, weight: f32| {
            if let Some(&ci) = self.channels.get(name) {
                out[ci] += weight;
            }
        };
        for slider in &self.sliders {
            let value = values.get(&slider.id).copied().unwrap_or(slider.default);
            let (name, weight) = if value >= 0.0 {
                (&slider.pos, value)
            } else {
                (&slider.neg, -value)
            };
            if weight != 0.0
                && let Some(name) = name
            {
                add(name, weight);
            }
        }
        for (name, weight) in named {
            add(name, *weight);
        }
        let mut eyes = Vec::new();
        for (at, (shape, &channel)) in self.shapes.iter().zip(&self.faces).enumerate() {
            let whole = shapes.get(&shape.id).copied().unwrap_or(0.0);
            out[channel] += whole;
            for (k, region) in REGIONS.iter().enumerate() {
                // A region that has faces of its own takes no part of the mix
                // of whole faces.
                let Some(own) = regions.get(*region).filter(|faces| !faces.is_empty()) else {
                    continue;
                };
                let more = own.get(&shape.id).copied().unwrap_or(0.0) - whole;
                out[self.region_at(at, k)] = more;
                if k == EYES && more != 0.0 {
                    eyes.push((channel, more));
                }
            }
        }
        for &(channel, a, b) in &self.corrections {
            out[channel] = out[a] * out[b];
        }
        for guard in &self.guards {
            // The guards watch the eyes, which may have a face of their own.
            for &(channel, more) in &eyes {
                out[channel] += more;
            }
            let strength = guard.strength(out);
            for &(channel, more) in &eyes {
                out[channel] -= more;
            }
            if strength > 0.0 {
                for &(channel, x) in &guard.add {
                    out[channel] += x * strength;
                }
            }
        }
    }

    /// How many weights `weights` makes.
    fn weight_count(&self) -> usize {
        self.channel_list.len() + self.shapes.len() * REGIONS.len()
    }

    /// The number of the weight that a region of a face has.
    fn region_at(&self, shape: usize, region: usize) -> usize {
        self.channel_list.len() + shape * REGIONS.len() + region
    }

    /// The channel of a weight, and the region that the weight is for. A
    /// weight without a region is for the whole channel.
    fn weight_at(&self, at: usize) -> (usize, Option<usize>) {
        match at.checked_sub(self.channel_list.len()) {
            None => (at, None),
            Some(at) => (self.faces[at / REGIONS.len()], Some(at % REGIONS.len())),
        }
    }

    /// The bytes of memory that the bank's numbers take.
    pub(crate) fn bytes(&self) -> usize {
        self.channel_list
            .iter()
            .flat_map(|c| &c.deltas)
            .map(|d| d.indices.len() * 4 + d.dpos.len() * 6 + d.dnrm.len() * 3)
            .sum::<usize>()
            + self
                .extras
                .iter()
                .map(|e| (e.bones.len() + e.binds.len()) * 16 + e.face.len() * 8)
                .sum::<usize>()
    }
}

fn read_delta(cur: &mut Cursor, channel: &str, meshes: &[MeshSpec]) -> Result<MeshDelta, String> {
    let mesh_idx = cur.u16()?;
    let Some(mesh) = meshes.get(usize::from(mesh_idx)) else {
        return Err(format!(
            "slider bank channel '{channel}' references out-of-range mesh {mesh_idx}/{}",
            meshes.len()
        ));
    };
    let pos_scale = cur.f32()?;
    let n = cur.u32()? as usize;
    let indices: Vec<u32> = cur
        .items::<4>(n)?
        .iter()
        .map(|&b| u32::from_le_bytes(b))
        .collect();
    if indices.iter().any(|&i| i >= mesh.vert_count) {
        return Err(format!(
            "slider bank channel '{channel}' moves a point that {} does not have",
            mesh.node_name
        ));
    }
    let dpos = cur
        .items::<6>(n)?
        .iter()
        .map(|b| [0, 2, 4].map(|at| i16::from_le_bytes([b[at], b[at + 1]])))
        .collect();
    let dnrm = cur
        .items::<3>(n)?
        .iter()
        .map(|b| b.map(|x| x as i8))
        .collect();
    Ok(MeshDelta {
        mesh_idx,
        pos_scale,
        indices,
        dpos,
        dnrm,
    })
}

/// The sum of a bank's channels at their present weights.
#[derive(Debug, Default)]
pub(crate) struct BankSum {
    weights: Vec<f32>,
    regions: Arc<Regions>,
    /// For each mesh of the bank, how far each point and each normal moved.
    pub(crate) pos: Vec<Vec<[f32; 3]>>,
    pub(crate) nrm: Vec<Vec<[f32; 3]>>,
    /// Whether a mesh changed since `take_changes`.
    changed: Vec<bool>,
    nodes_changed: bool,
    /// For each bone in `Bank::nodes`, the sum of its moves.
    pub(crate) bones: Vec<[f32; 3]>,
    pub(crate) binds: Vec<[f32; 3]>,
    /// How many channels were added since the sum was made anew.
    added: usize,
}

/// What a change of weights touched.
#[derive(Debug, Default, Clone)]
pub(crate) struct Changes {
    pub(crate) meshes: Vec<bool>,
    pub(crate) nodes: bool,
    /// How many channels were added again.
    pub(crate) channels: usize,
}

impl Changes {
    /// Everything counts as changed.
    pub(crate) fn all(bank: &Bank) -> Self {
        Self {
            meshes: vec![true; bank.meshes.len()],
            nodes: true,
            channels: 0,
        }
    }
}

impl BankSum {
    pub(crate) fn new(bank: &Bank, regions: Arc<Regions>) -> Self {
        let empty = |_: &MeshSpec| Vec::new();
        Self {
            weights: vec![0.0; bank.weight_count()],
            regions,
            pos: bank.meshes.iter().map(empty).collect(),
            nrm: bank.meshes.iter().map(empty).collect(),
            changed: vec![false; bank.meshes.len()],
            nodes_changed: false,
            bones: vec![[0.0; 3]; bank.nodes.len()],
            binds: vec![[0.0; 3]; bank.nodes.len()],
            added: 0,
        }
    }

    /// Moves the sum to the weights `next` by adding only what differs.
    pub(crate) fn set(&mut self, bank: &Bank, next: &[f32]) -> Changes {
        let mut channels = 0;
        if self.added > REBUILD_AFTER {
            self.zero(bank);
        }
        for (at, &weight) in next.iter().enumerate() {
            let step = weight - self.weights[at];
            if step == 0.0 {
                continue;
            }
            self.weights[at] = weight;
            self.add(bank, bank.weight_at(at), step);
            channels += 1;
        }
        self.added += channels;
        let changes = Changes {
            meshes: self.changed.clone(),
            nodes: self.nodes_changed,
            channels,
        };
        self.changed.fill(false);
        self.nodes_changed = false;
        changes
    }

    fn zero(&mut self, bank: &Bank) {
        self.weights.fill(0.0);
        for (mesh, rows) in self.pos.iter_mut().zip(&mut self.nrm).enumerate() {
            let moved = !rows.0.is_empty();
            rows.0.fill([0.0; 3]);
            rows.1.fill([0.0; 3]);
            self.changed[mesh] |= moved;
        }
        self.bones = vec![[0.0; 3]; bank.nodes.len()];
        self.binds = vec![[0.0; 3]; bank.nodes.len()];
        self.nodes_changed = true;
        self.added = 0;
    }

    /// Adds `step` times a channel, for the whole head or for one region.
    fn add(&mut self, bank: &Bank, (channel, region): (usize, Option<usize>), step: f32) {
        let regions = Arc::clone(&self.regions);
        if region.is_some() && regions.is_empty() {
            return;
        }
        for delta in &bank.channel_list[channel].deltas {
            let mesh = usize::from(delta.mesh_idx);
            let count = bank.meshes[mesh].vert_count as usize;
            let (pos, nrm) = (&mut self.pos[mesh], &mut self.nrm[mesh]);
            if pos.is_empty() {
                pos.resize(count, [0.0; 3]);
                nrm.resize(count, [0.0; 3]);
            }
            let shares = region.map(|region| (region, &regions.points[mesh]));
            for ((&at, dp), dn) in delta.indices.iter().zip(&delta.dpos).zip(&delta.dnrm) {
                let at = at as usize;
                let step = match shares {
                    None => step,
                    Some((region, points)) => {
                        step * points.get(at).map_or(0.0, |share| share[region])
                    }
                };
                let (ps, ns) = (delta.pos_scale * step, NORMAL_STEP * step);
                let (p, n) = (&mut pos[at], &mut nrm[at]);
                for axis in 0..3 {
                    p[axis] += f32::from(dp[axis]) * ps;
                    n[axis] += f32::from(dn[axis]) * ns;
                }
            }
            self.changed[mesh] = true;
        }
        let extra = &bank.extras[channel];
        for (rows, sums) in [
            (&extra.bones, &mut self.bones),
            (&extra.binds, &mut self.binds),
        ] {
            for &(node, d) in rows {
                let node = usize::from(node);
                let step = step * region.map_or(1.0, |region| regions.nodes[node][region]);
                for axis in 0..3 {
                    sums[node][axis] += d[axis] * step;
                }
                self.nodes_changed = true;
            }
        }
        // The face file changes together with the face's bones.
        self.nodes_changed |= extra.face_scale != 0.0 || !extra.face.is_empty();
    }

    /// The change of the face file's `control` matrix, by row and column, and
    /// the factor of all face movements.
    fn face(&self, bank: &Bank) -> (BTreeMap<(u16, u16), f32>, f32) {
        let mut rows: BTreeMap<(u16, u16), f32> = BTreeMap::new();
        let mut scale = 1.0;
        for (at, &weight) in self.weights.iter().enumerate() {
            if weight == 0.0 {
                continue;
            }
            let (channel, region) = bank.weight_at(at);
            let extra = &bank.extras[channel];
            if region.is_none() {
                scale += extra.face_scale * weight;
            }
            for &(row, column, value) in &extra.face {
                let share = region.map_or(1.0, |region| {
                    let bone = self.regions.bones.get(usize::from(row) / PARTS);
                    bone.map_or(0.0, |share| share[region])
                });
                *rows.entry((row, column)).or_insert(0.0) += value * weight * share;
            }
        }
        (rows, scale)
    }

    /// The face file `base` as the changed face needs it, so that the lids
    /// still close and the eyes still turn in their place.
    pub(crate) fn face_file(&self, bank: &Bank, base: &FaceFile) -> FaceFile {
        let mut file = base.clone();
        let (rows, scale) = self.face(bank);
        let count = file.rows();
        let columns = file.controls.len();
        let mut change = vec![0.0f32; file.control.len()];
        for ((row, column), value) in rows {
            let (row, column) = (usize::from(row), usize::from(column));
            if row < count && column < columns {
                change[column * count + row] = value;
            }
        }
        for (x, change) in file.control.iter_mut().zip(&change) {
            *x = (*x + change) * scale;
        }
        // The drivers move the face through the controls, so their numbers
        // change by the same mix.
        for &(control, driver, value) in &bank.driver_mix {
            let (from, to) = (usize::from(control) * count, usize::from(driver) * count);
            let (Some(from), Some(to)) = (
                change.get(from..from + count),
                file.follow.get_mut(to..to + count),
            ) else {
                continue;
            };
            for (x, change) in to.iter_mut().zip(from) {
                *x += change * value;
            }
        }
        file.follow.iter_mut().for_each(|x| *x *= scale);
        file
    }

    /// The move of a point of the head model, or none for a point that the
    /// packed head does not have.
    pub(crate) fn point(&self, bank: &Bank, id: u32) -> Option<[f32; 3]> {
        let &(mesh, vertex) = bank.skin_points.get(&id)?;
        Some(
            self.pos[usize::from(mesh)]
                .get(vertex as usize)
                .copied()
                .unwrap_or([0.0; 3]),
        )
    }

    pub(crate) fn bytes(&self) -> usize {
        self.pos.iter().map(|rows| rows.len() * 24).sum::<usize>() + self.regions.bytes()
    }
}
