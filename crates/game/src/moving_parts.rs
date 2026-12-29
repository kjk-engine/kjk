//! Parts of a shared model that move by themselves (`shared_model`), such as
//! the turning head of a moisture vaporator. `shared/<name>.toml`, beside the
//! model's `.glb`, says which of its meshes move and how:
//!
//! ```toml
//! [[move]]
//! name = "head"              # placements use this name
//! meshes = ["head", "rim"]   # the meshes of the .glb that move together
//! kind = "turn"              # or "swing", "slide", "blink"
//! pivot = [0.0, 0.0, 2.1]    # metres, in the model's own space
//! axis = [0.0, 0.0, 1.0]
//! speed = 12.0               # degrees a second
//! ```
//!
//! `docs/SHARED-MODELS.md` lists every key. The movement is drawn only. The
//! simulation, the collision and saved games do not know of it.
//!
//! Where a part stands depends on the animation clock alone, never on the
//! frame before. One system (`pose_all`) works out each part's place now and
//! in the frame before, and writes both in a short list on the graphics card.
//! The vertex shader (`game_render`'s `moving_part.wesl`) places the part's
//! corners by them, so no entity moves and the motion vectors are exact. The
//! list lies behind the sway list in the same buffer, since the vertex stage
//! has no buffer slot left on Metal (`material::OdysseyBound`).
//!
//! The rays (`ray_structures`) leave the moving parts out. The light bake
//! sees them where they rest.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};

use asset_odyssey::model::Matrix;
use bevy::camera::primitives::Aabb;
use bevy::math::{DAffine3, DQuat, DVec3};
use bevy::mesh::{MeshVertexAttribute, MeshVertexBufferLayoutRef};
use bevy::prelude::*;
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::{
    RenderPipelineDescriptor, SpecializedMeshPipelineError, VertexFormat,
};
use bevy::render::renderer::RenderQueue;
use bevy::render::storage::GpuShaderBuffer;
use bevy::render::{Extract, ExtractSchedule, Render, RenderApp, RenderSystems};
use bevy::shader::ShaderDefVal;
use console::AnimationTime;
use serde::Deserialize;

use crate::dangly::{MOVING_FIRST_SLOT, SLOT_BYTES, SWAY};

/// The most parts that move at once.
const MOST_PARTS: u32 = 512;
/// The slots of one part: its three axes and its place, each now and in the
/// frame before. As in `moving_part.wesl`.
const PART_SLOTS: u32 = 4;
/// The length of the parts' list.
pub(crate) const SLOTS: u32 = MOST_PARTS * PART_SLOTS;

/// A clock that jumps further than this between two frames, in seconds, was
/// set anew. The parts then show no motion for that frame.
pub(crate) const JUMP_S: f64 = 0.5;

pub const PART: MeshVertexAttribute =
    MeshVertexAttribute::new("MovingPart", 988_540_943, VertexFormat::Uint32);
/// A location of its own, after those of `dangly` and `cloth_wind`. Bevy
/// tells the pipelines of one material key apart by their vertex layout, not
/// by their shader. A moving part laid out as a danglymesh would share its
/// pipeline, and the first of the two would choose the shader of both.
const PART_LOCATION: u32 = 10;
/// The arms of a tree (`limb_sway`) have one of their own for the same reason.
const LIMB_LOCATION: u32 = 11;

/// `shared/<name>.toml`.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MovesFile {
    #[serde(default, rename = "move")]
    moves: Vec<MoveEntry>,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Turn,
    Swing,
    Slide,
    Blink,
}

/// The end of a movement, from the resting place.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(untagged)]
enum End {
    Degrees(f64),
    Metres([f64; 3]),
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MoveEntry {
    name: String,
    meshes: Vec<String>,
    kind: Kind,
    /// The movement that carries this one.
    on: Option<String>,
    pivot: Option<[f64; 3]>,
    axis: Option<[f64; 3]>,
    from: Option<End>,
    to: Option<End>,
    speed: Option<f64>,
    step: Option<f64>,
    pause: Option<f64>,
    #[serde(default)]
    offset: f64,
    lit: Option<f64>,
    dark: Option<f64>,
}

/// What a placement changes of one movement.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    #[serde(default)]
    pub off: bool,
    /// Times the model's speed.
    #[serde(default = "one")]
    pub speed: f64,
    /// Seconds ahead.
    #[serde(default)]
    pub offset: f64,
}

fn one() -> f64 {
    1.0
}

/// How a part moves, in one space, in radians and metres.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    /// About `axis` through `pivot`. It stops for `pause` seconds after each
    /// `step`, or never without one.
    Turn { pivot: DVec3, axis: DVec3, speed: f64, step: Option<f64>, pause: f64 },
    Swing { pivot: DVec3, axis: DVec3, from: f64, to: f64, travel_s: f64, pause: f64 },
    Slide { from: DVec3, to: DVec3, travel_s: f64, pause: f64 },
    Blink { lit: f64, dark: f64 },
}

/// One movement at one placement.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Movement {
    way: Way,
    /// Times the clock's speed, and seconds ahead of it.
    rate: f64,
    ahead: f64,
}

/// The movements of one part, from the one that carries the others to its
/// own.
#[derive(Clone, Debug, PartialEq)]
pub struct Moves(Vec<Movement>);

/// Starts and stops softly between 0 and 1.
fn soft(share: f64) -> f64 {
    let share = share.clamp(0.0, 1.0);
    share * share * (3.0 - 2.0 * share)
}

/// How far a part that goes there and back is from its first end, from 0 to
/// 1, `time` seconds in.
fn there_and_back(time: f64, travel_s: f64, pause: f64) -> f64 {
    let leg = travel_s + pause;
    let at = time.rem_euclid(2.0 * leg);
    match at < leg {
        true => soft(at / travel_s),
        false => 1.0 - soft((at - leg) / travel_s),
    }
}

fn about(pivot: DVec3, axis: DVec3, angle: f64) -> DAffine3 {
    let turn = DQuat::from_axis_angle(axis, angle);
    DAffine3::from_rotation_translation(turn, pivot - turn * pivot)
}

impl Movement {
    /// Where it takes the part `seconds` into the clock, or `None` while a
    /// lamp is dark.
    fn pose(&self, seconds: f64) -> Option<DAffine3> {
        let time = seconds * self.rate + self.ahead;
        Some(match self.way {
            Way::Turn { pivot, axis, speed, step, pause } => {
                let angle = match step {
                    None => (time * speed).rem_euclid(std::f64::consts::TAU),
                    Some(step) => {
                        let travel_s = step / speed.abs();
                        let beat = travel_s + pause;
                        let whole = (time / beat).floor();
                        let share = soft((time - whole * beat) / travel_s);
                        ((whole + share) * step * speed.signum()).rem_euclid(std::f64::consts::TAU)
                    }
                };
                about(pivot, axis, angle)
            }
            Way::Swing { pivot, axis, from, to, travel_s, pause } => {
                about(pivot, axis, from + (to - from) * there_and_back(time, travel_s, pause))
            }
            Way::Slide { from, to, travel_s, pause } => {
                DAffine3::from_translation(from.lerp(to, there_and_back(time, travel_s, pause)))
            }
            Way::Blink { lit, dark } => {
                if time.rem_euclid(lit + dark) >= lit {
                    return None;
                }
                DAffine3::IDENTITY
            }
        })
    }

    /// The same movement in the space that `to` takes the model's into. `to`
    /// turns, moves and resizes alike in all directions.
    fn in_space(self, to: &Matrix) -> Movement {
        let linear = |v: DVec3| {
            DVec3::from_array([0, 1, 2].map(|r| (0..3).map(|c| f64::from(to[r][c]) * v[c]).sum()))
        };
        let point = |p: DVec3| linear(p) + DVec3::from_array([0, 1, 2].map(|r| f64::from(to[r][3])));
        let axis_of = |axis: DVec3| linear(axis).normalize_or(DVec3::Z);
        let way = match self.way {
            Way::Turn { pivot, axis, speed, step, pause } => {
                Way::Turn { pivot: point(pivot), axis: axis_of(axis), speed, step, pause }
            }
            Way::Swing { pivot, axis, from, to, travel_s, pause } => {
                Way::Swing { pivot: point(pivot), axis: axis_of(axis), from, to, travel_s, pause }
            }
            Way::Slide { from, to, travel_s, pause } => {
                Way::Slide { from: linear(from), to: linear(to), travel_s, pause }
            }
            Way::Blink { .. } => self.way,
        };
        Movement { way, ..self }
    }

    /// The box round the box from `low` to `high` wherever this takes it.
    fn swept(&self, (low, high): (DVec3, DVec3)) -> (DVec3, DVec3) {
        match self.way {
            Way::Blink { .. } => (low, high),
            Way::Slide { from, to, .. } => (low + from.min(to), high + from.max(to)),
            Way::Turn { pivot, axis, .. } | Way::Swing { pivot, axis, .. } => {
                // The whole circle of each of the box's corners.
                let mut out = (DVec3::MAX, DVec3::MIN);
                for n in 0..8 {
                    let corner = DVec3::select(
                        BVec3::new(n & 1 != 0, n & 2 != 0, n & 4 != 0),
                        high,
                        low,
                    ) - pivot;
                    let along = axis * corner.dot(axis);
                    let reach = (DVec3::ONE - axis * axis).max(DVec3::ZERO).map(f64::sqrt)
                        * (corner - along).length();
                    out = (out.0.min(pivot + along - reach), out.1.max(pivot + along + reach));
                }
                out
            }
        }
    }
}

impl Moves {
    fn pose(&self, seconds: f64) -> Option<DAffine3> {
        self.0.iter().try_fold(DAffine3::IDENTITY, |carried, movement| Some(carried * movement.pose(seconds)?))
    }

    /// The part's movements in the space that `to` takes the model's into.
    pub(crate) fn in_space(&self, to: &Matrix) -> Moves {
        Moves(self.0.iter().map(|movement| movement.in_space(to)).collect())
    }

    /// The box round `positions` wherever the part goes.
    pub fn bounds(&self, positions: &[[f32; 3]]) -> Option<Aabb> {
        let around = Aabb::enclosing(positions.iter().map(|&p| Vec3::from_array(p)))?;
        let rest = (Vec3::from(around.min()).as_dvec3(), Vec3::from(around.max()).as_dvec3());
        let (low, high) = self.0.iter().rev().fold(rest, |held, movement| movement.swept(held));
        Some(Aabb::from_min_max(low.as_vec3(), high.as_vec3()))
    }
}

impl MovesFile {
    pub fn parse(bytes: &[u8]) -> Result<MovesFile, String> {
        let text = std::str::from_utf8(bytes).map_err(|_| "it is not UTF-8 text".to_string())?;
        let file: MovesFile = toml::from_str(text).map_err(|why| why.to_string())?;
        let mut names = HashSet::new();
        let mut meshes = HashSet::new();
        for entry in &file.moves {
            let refuse = |why: &str| -> Result<MovesFile, String> { Err(format!("the movement {}: {why}", entry.name)) };
            if !names.insert(entry.name.as_str()) {
                return refuse("another movement has the same name");
            }
            if entry.meshes.is_empty() {
                return refuse("it names no mesh");
            }
            if let Some(mesh) = entry.meshes.iter().find(|mesh| !meshes.insert(mesh.as_str())) {
                return refuse(&format!("the mesh {mesh} is named twice. A part that rides on another one says so with `on`"));
            }
            if let Err(why) = entry.way() {
                return refuse(&why);
            }
            file.chain(entry)?;
        }
        Ok(file)
    }

    /// `entry` and the movements that carry it, the outermost first.
    fn chain<'a>(&'a self, entry: &'a MoveEntry) -> Result<Vec<&'a MoveEntry>, String> {
        let mut chain = vec![entry];
        let mut at = entry;
        while let Some(on) = &at.on {
            at = (self.moves.iter().find(|other| other.name == *on))
                .ok_or_else(|| format!("the movement {}: there is no movement {on} to ride on", at.name))?;
            if chain.len() > self.moves.len() {
                return Err(format!("the movement {} rides on itself", entry.name));
            }
            chain.push(at);
        }
        chain.reverse();
        Ok(chain)
    }

    /// Every mesh that a movement names.
    pub(crate) fn meshes(&self) -> impl Iterator<Item = &str> {
        self.moves.iter().flat_map(|entry| entry.meshes.iter().map(String::as_str))
    }

    /// The movements of each mesh at one placement, in the model's space.
    /// `None` for a mesh that is not drawn there, a lamp that is off. A mesh
    /// whose movements are all off has none, but it is still drawn as a part
    /// that moves, so that it takes the same light as on the other copies.
    /// `ahead` is how many seconds
    /// the placement is ahead of the clock.
    pub(crate) fn at_placement(
        &self,
        still: bool,
        changes: &HashMap<String, Change>,
        ahead: f64,
    ) -> Result<HashMap<String, Option<Arc<Moves>>>, String> {
        if let Some(name) = changes.keys().find(|name| self.moves.iter().all(|entry| entry.name != **name)) {
            return Err(format!("the model has no movement {name}"));
        }
        let mut out = HashMap::new();
        for entry in &self.moves {
            let mut moves = Vec::new();
            let mut dark = false;
            for link in self.chain(entry)? {
                let change = changes.get(&link.name);
                if still || change.is_some_and(|change| change.off) {
                    dark |= link.kind == Kind::Blink;
                    continue;
                }
                moves.push(Movement {
                    way: link.way()?,
                    rate: change.map_or(1.0, |change| change.speed),
                    ahead: ahead + link.offset + change.map_or(0.0, |change| change.offset),
                });
            }
            let moves = (!dark).then(|| Arc::new(Moves(moves)));
            out.extend(entry.meshes.iter().map(|mesh| (mesh.clone(), moves.clone())));
        }
        Ok(out)
    }
}

impl MoveEntry {
    /// Refuses a key that this kind of movement does not read.
    fn only(&self, allowed: &[&str]) -> Result<(), String> {
        let given = [
            ("pivot", self.pivot.is_some()),
            ("axis", self.axis.is_some()),
            ("from", self.from.is_some()),
            ("to", self.to.is_some()),
            ("speed", self.speed.is_some()),
            ("step", self.step.is_some()),
            ("pause", self.pause.is_some()),
            ("lit", self.lit.is_some()),
            ("dark", self.dark.is_some()),
        ];
        match given.iter().find(|(key, given)| *given && !allowed.contains(key)) {
            Some((key, _)) => Err(format!("this kind of movement has no {key}")),
            None => Ok(()),
        }
    }

    fn way(&self) -> Result<Way, String> {
        let needs = |key: &str| format!("it needs {key}");
        let vector = |given: Option<[f64; 3]>, key: &str| {
            let v = DVec3::from_array(given.ok_or_else(|| needs(key))?);
            v.is_finite().then_some(v).ok_or_else(|| format!("{key} is not a number"))
        };
        let axis = || {
            vector(self.axis, "an axis")?.try_normalize().ok_or_else(|| "its axis has no length".to_string())
        };
        let over_zero = |given: Option<f64>, key: &str| {
            let v = given.ok_or_else(|| needs(key))?;
            (v.is_finite() && v > 0.0).then_some(v).ok_or_else(|| format!("{key} is not over 0"))
        };
        if !self.offset.is_finite() {
            return Err("offset is not a number".into());
        }
        let pause = self.pause.unwrap_or(0.0);
        if !pause.is_finite() || pause < 0.0 {
            return Err("pause is under 0".into());
        }
        match self.kind {
            Kind::Turn => {
                self.only(&["pivot", "axis", "speed", "step", "pause"])?;
                let speed = self.speed.ok_or_else(|| needs("a speed"))?.to_radians();
                if !speed.is_finite() || speed == 0.0 {
                    return Err("speed is 0".into());
                }
                let step = self.step.map(|step| over_zero(Some(step), "step")).transpose()?;
                if step.is_none() && pause > 0.0 {
                    return Err("a turn with a pause needs a step".into());
                }
                Ok(Way::Turn {
                    pivot: vector(self.pivot, "a pivot")?,
                    axis: axis()?,
                    speed,
                    step: step.map(f64::to_radians),
                    pause,
                })
            }
            Kind::Swing => {
                self.only(&["pivot", "axis", "from", "to", "speed", "pause"])?;
                let (Some(End::Degrees(from)), Some(End::Degrees(to))) = (self.from, self.to) else {
                    return Err("a swing needs from and to in degrees".into());
                };
                let speed = over_zero(self.speed, "speed")?;
                let travel_s = (to - from).abs() / speed;
                if !travel_s.is_finite() || travel_s <= 0.0 {
                    return Err("from and to are the same".into());
                }
                Ok(Way::Swing {
                    pivot: vector(self.pivot, "a pivot")?,
                    axis: axis()?,
                    from: from.to_radians(),
                    to: to.to_radians(),
                    travel_s,
                    pause,
                })
            }
            Kind::Slide => {
                self.only(&["from", "to", "speed", "pause"])?;
                let (Some(End::Metres(from)), Some(End::Metres(to))) = (self.from, self.to) else {
                    return Err("a slide needs from and to as [x, y, z] in metres".into());
                };
                let (from, to) = (DVec3::from_array(from), DVec3::from_array(to));
                let travel_s = from.distance(to) / over_zero(self.speed, "speed")?;
                if !travel_s.is_finite() || travel_s <= 0.0 {
                    return Err("from and to are the same".into());
                }
                Ok(Way::Slide { from, to, travel_s, pause })
            }
            Kind::Blink => {
                self.only(&["lit", "dark"])?;
                Ok(Way::Blink { lit: over_zero(self.lit, "lit")?, dark: over_zero(self.dark, "dark")? })
            }
        }
    }
}

impl Change {
    pub(crate) fn check(&self) -> Result<(), String> {
        if !self.speed.is_finite() || self.speed <= 0.0 {
            return Err("a movement's speed is not over 0. `off = true` stops it".into());
        }
        if !self.offset.is_finite() {
            return Err("a movement's offset is not a number".into());
        }
        Ok(())
    }
}

/// How many seconds the copy of a model that stands at `at` is ahead of the
/// clock, so that no two copies move in step.
pub(crate) fn ahead_at(at: [f64; 3]) -> f64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    // To the millimetre, so that rounding in a tool changes nothing.
    for byte in at.iter().flat_map(|v| ((v * 1000.0).round() as i64).to_le_bytes()) {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    }
    hash ^= hash >> 33;
    (hash.wrapping_mul(0xff51_afd7_ed55_8ccd) >> 44) as f64 / 1024.0
}

static FREE: Mutex<(u32, Vec<u32>)> = Mutex::new((0, Vec::new()));

/// A part's number in the list on the graphics card, given back when the
/// last of the part's meshes is gone.
#[derive(Debug)]
pub struct Number(u32);

impl Number {
    /// `None` when the list is full.
    pub fn take() -> Option<Arc<Number>> {
        let mut free = FREE.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(number) = free.1.pop() {
            return Some(Arc::new(Number(number)));
        }
        if free.0 >= MOST_PARTS {
            warn!("moving parts: more than {MOST_PARTS} parts move, so one stands still");
            return None;
        }
        free.0 += 1;
        Some(Arc::new(Number(free.0 - 1)))
    }

    pub(crate) fn index(&self) -> u32 {
        self.0
    }

    /// Gives every corner of `mesh` the part's number.
    pub fn insert(&self, mesh: &mut Mesh) {
        mesh.insert_attribute(PART, vec![self.0; mesh.count_vertices()]);
    }
}

impl Drop for Number {
    fn drop(&mut self) {
        FREE.lock().unwrap_or_else(PoisonError::into_inner).1.push(self.0);
    }
}

/// A drawn part that moves, on its full mesh. Its lighter versions have the
/// same number.
#[derive(Component)]
pub struct MovingPart {
    pub number: Arc<Number>,
    pub moves: Arc<Moves>,
}

/// Reads the part's number into the pipeline of a mesh that has one, and
/// tells the shader where the list starts. False for any other mesh.
pub fn attributes(
    descriptor: &mut RenderPipelineDescriptor,
    layout: &MeshVertexBufferLayoutRef,
) -> Result<bool, SpecializedMeshPipelineError> {
    let (attribute, location) = if layout.0.contains(PART) {
        (PART, PART_LOCATION)
    } else if layout.0.contains(crate::limb_sway::LIMB) {
        descriptor.vertex.shader_defs.push("LIMBS".into());
        (crate::limb_sway::LIMB, LIMB_LOCATION)
    } else {
        return Ok(false);
    };
    let own = layout.0.get_layout(&[attribute.at_shader_location(location)])?;
    if let Some(buffer) = descriptor.vertex.buffers.first_mut() {
        buffer.attributes.extend(own.attributes);
    }
    descriptor.vertex.shader_defs.extend([
        ShaderDefVal::UInt("MOVING_PART".into(), location),
        ShaderDefVal::UInt("MOVING_FIRST".into(), MOVING_FIRST_SLOT),
    ]);
    Ok(true)
}

/// The parts' list as the graphics card reads it, up to the highest number
/// in use.
#[derive(Resource, Clone, Default)]
pub struct Places {
    bytes: Vec<u8>,
    /// Counts the changes.
    version: u64,
}

impl Places {
    fn put(&mut self, number: &Number, slots: &[u8]) {
        let at = number.0 as usize * slots.len();
        if self.bytes.len() < at + slots.len() {
            self.bytes.resize(at + slots.len(), 0);
        }
        if self.bytes[at..at + slots.len()] != *slots {
            self.bytes[at..at + slots.len()].copy_from_slice(slots);
            self.version += 1;
        }
    }

    /// The turn of a tree's arm about `pivot`, now and in the frame before
    /// (`limb_sway`), in the part's first two slots.
    pub(crate) fn put_limb(&mut self, number: &Number, pivot: Vec3, now: Vec3, was: Vec3) {
        let mut slots = [0; PART_SLOTS as usize * SLOT_BYTES];
        let numbers = [now, was, pivot, pivot].into_iter().flat_map(|v| v.to_array());
        for (to, value) in slots.as_chunks_mut::<4>().0.iter_mut().zip(numbers) {
            *to = value.to_ne_bytes();
        }
        self.put(number, &slots);
    }
}

/// The four slots of a part that stands at `now`, and at `was` in the frame
/// before. A dark lamp has no size, so nothing of it is drawn.
fn slots(now: Option<DAffine3>, was: Option<DAffine3>) -> [u8; PART_SLOTS as usize * SLOT_BYTES] {
    let dark = DAffine3 { matrix3: bevy::math::DMat3::ZERO, translation: DVec3::ZERO };
    // A lamp that has just come on did not move.
    let was = was.or(now).unwrap_or(dark).to_cols_array_2d();
    let now = now.unwrap_or(dark).to_cols_array_2d();
    let mut out = [0; PART_SLOTS as usize * SLOT_BYTES];
    let numbers = now.iter().zip(&was).flat_map(|(now, was)| now.iter().chain(was));
    for (to, value) in out.as_chunks_mut::<4>().0.iter_mut().zip(numbers) {
        *to = (*value as f32).to_ne_bytes();
    }
    out
}

/// Works out where every part is, now and in the frame before. It does
/// nothing where no part moves, and nothing more while the clock stands
/// still.
fn pose_all(
    parts: Query<&MovingPart>,
    fresh: Query<(), Added<MovingPart>>,
    (time, held): (Res<Time>, Res<AnimationTime>),
    mut last: Local<Option<(f64, f64)>>,
    mut places: ResMut<Places>,
) {
    if parts.is_empty() {
        return;
    }
    let now = held.0.map_or_else(|| time.elapsed_secs_f64(), f64::from);
    let was = last.map_or(now, |(now, _)| now);
    let was = if (now - was).abs() > JUMP_S { now } else { was };
    if last.replace((now, was)) == Some((now, was)) && fresh.is_empty() {
        return;
    }
    let places = &mut *places;
    for part in &parts {
        places.put(&part.number, &slots(part.moves.pose(now), part.moves.pose(was)));
    }
}

fn extract(places: Extract<Option<Res<Places>>>, mut held: ResMut<Places>) {
    if let Some(places) = places.as_deref()
        && places.version != held.version
    {
        held.bytes.clone_from(&places.bytes);
        held.version = places.version;
    }
}

fn write(
    places: Res<Places>,
    lists: Res<RenderAssets<GpuShaderBuffer>>,
    queue: Res<RenderQueue>,
    mut written: Local<u64>,
) {
    if places.version == *written {
        return;
    }
    if let Some(list) = lists.get(SWAY.id()) {
        let at = u64::from(MOVING_FIRST_SLOT) * SLOT_BYTES as u64;
        queue.write_buffer(&list.buffer, at, &places.bytes);
        *written = places.version;
    }
}

pub struct MovingPartsPlugin;

impl Plugin for MovingPartsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Places>()
            .init_resource::<crate::limb_sway::LimbTurns>()
            .add_systems(Update, crate::limb_sway::sway)
            .add_systems(PostUpdate, pose_all);
        if let Some(render) = app.get_sub_app_mut(RenderApp) {
            render
                .init_resource::<Places>()
                .add_systems(ExtractSchedule, extract)
                .add_systems(Render, write.in_set(RenderSystems::PrepareResources));
        }
    }
}
