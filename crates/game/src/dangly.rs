//! Danglymeshes (hair, flaps, capes, hoods, leaves) swaying as the games'
//! executables sway them (TSL's `PartDanglyMesh::Animate`; K1 has the same
//! class): each vertex is a damped spring pulled back to its rest place,
//! moved each frame by its mesh's travel and turn since the last one, so it
//! trails behind a walk and swings through a turn.
//!
//! Per frame, with the frame's time held to 12.5–35 ms: a mesh that jumped
//! more than 5 m (a module change, a teleport) snaps back to rest. Otherwise
//! each vertex whose constraint is not 0 is carried back by the travel (in
//! the last frame's node space) and turned with its velocity by the turn,
//! so it keeps its place in the world; its velocity gains the pull towards
//! rest (constraint × tightness × ½) less its damping (period × 1.5), and it
//! moves by it. It may stray at most `displacement × (1 − constraint/255)`
//! from rest along each axis, a box rather than a ball. A vertex with
//! constraint 0 is never moved (and one with 255 cannot stray): the data
//! pins roots that way. The data's displacements are small (2.5–3.5 cm for
//! most hair, flaps and hoods; Juhani's cloth 12.5 cm), and the executable
//! uses them unscaled, so the sway is subtle, as in the games.
//!
//! The frame's time is the game's: a held clock (`anim`, `record`) steps the
//! springs by what it moved and not at all while frozen [verify: whether
//! the executable steps them while the game is paused].
//!
//! The area's wind (`wind`) blows on each free vertex too: its push over
//! the frame at the node's place, in node space, × 20 × the vertex's own
//! reach, added before the box holds it. That is what moves the leaves of
//! the areas' trees.
//!
//! A camera resolving frames over time takes the sway's motion from each
//! slot's previous place, the sway being the mesh's own and no transform's.
//!
//! `KJK_DANGLY=off` holds every danglymesh at rest for the run, as a frozen
//! clock does, so a bench can weigh the sway against none.

use crate::shader_checks::load_internal_asset;
use asset_odyssey::model::DanglyIr;
use bevy::asset::{RenderAssetUsages, uuid_handle};
use bevy::mesh::{MeshVertexAttribute, MeshVertexBufferLayoutRef, VertexAttributeValues};
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::{
    RenderPipelineDescriptor, SpecializedMeshPipelineError, VertexFormat,
};
use bevy::render::renderer::RenderQueue;
use bevy::render::storage::{GpuShaderBuffer, ShaderBuffer};
use bevy::render::{ExtractSchedule, MainWorld, Render, RenderApp, RenderSystems};
use bevy::shader::ShaderDefVal;
use console::{AnimationTime, DumpDue, DumpFacts};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use crate::scene::game_to_bevy;
use crate::wind::Wind;

/// The frame's time is held within these (seconds).
const DT_MIN: f32 = 0.0125;
const DT_MAX: f32 = 0.035;
/// A jump further than this (metres) snaps every vertex back to rest.
const JUMP_M: f32 = 5.0;
/// The spring's pull per unit of constraint × tightness.
const PULL: f32 = 0.5;
/// The damping per unit of period.
const DAMPING: f32 = 1.5;
/// A constraint's full scale: at it a vertex cannot stray.
const CONSTRAINT_FULL: f32 = 255.0;
/// A vertex straying further than this along an axis is put back at rest.
const LOST: f32 = 1e10;
/// How fast the strong gust over the sand (`sand_gust`) blows at its height, in
/// metres a second.
const STRONG_MPS: f32 = 6.0;
/// The wind's push on a free vertex per metre it blows over the frame, in
/// units of the mesh's displacement.
const WIND_GAIN: f32 = 20.0;

pub const SWAY: Handle<ShaderBuffer> = uuid_handle!("6a2f9e41-3c87-4b5d-a1e0-9d74c2b8f356");

const SWAY_SHADER: Handle<Shader> = uuid_handle!("d41c7b93-5e28-4f0a-8c6d-2b9e7a1f3c58");

pub const SLOT: MeshVertexAttribute =
    MeshVertexAttribute::new("DanglySlot", 988_540_940, VertexFormat::Uint32);

/// Bevy's own locations end at 7.
pub const SLOT_LOCATION: u32 = 8;

pub const SLOT_BYTES: usize = 24;

/// The slot of a vertex that has none: a skinned vertex of a mesh whose
/// other vertices are cloth (`loose_parts::drape`). The shaders skin it.
pub const NO_SLOT: u32 = u32::MAX;

const SLOTS: u32 = 1 << 17;

/// The slots after the last of them hold the clock of the cloth that moves
/// in the wind (`cloth_wind`), and the wind's gusts.
pub(crate) const WIND_CLOCK_SLOT: u32 = SLOTS;
pub(crate) const WIND_SLOTS: u32 = 2;

/// The list of the moving parts of shared models follows (`moving_parts`).
pub(crate) const MOVING_FIRST_SLOT: u32 = WIND_CLOCK_SLOT + WIND_SLOTS;

static UPLOADED: AtomicU64 = AtomicU64::new(0);

pub struct DanglyPlugin;

impl Plugin for DanglyPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            sway.after(bevy::transform::TransformSystems::Propagate),
        )
        .add_systems(Last, (note_seen, free_slots));
        if let Some(render) = app.get_sub_app_mut(RenderApp) {
            render
                .init_resource::<SwayWrites>()
                .add_systems(ExtractSchedule, extract_writes)
                .add_systems(Render, write_sway.in_set(RenderSystems::PrepareResources));
        } else {
            app.add_systems(Last, forget_writes);
        }
    }
}

pub fn init_sway(app: &mut App) {
    load_internal_asset!(app, SWAY_SHADER, "sway.wesl", crate::shader_checks::wesl);
    let list = ShaderBuffer::with_size(
        ((MOVING_FIRST_SLOT + crate::moving_parts::SLOTS) as usize * SLOT_BYTES) as u64,
        RenderAssetUsages::RENDER_WORLD,
    );
    let _ = app
        .world_mut()
        .resource_mut::<Assets<ShaderBuffer>>()
        .insert(&SWAY, list);
    app.init_resource::<SwaySlots>();
}

/// Coordinate space of a `SwaySlots` run (`B7`): `Dangly` vertices live in
/// mesh-local space (unaffected by `RenderOrigin` rebases), while skinned cloth
/// (`drape.rs`) and skinned hair (`comb.rs`) store interleaved `(now, was)`
/// world-space positions (even slots) and world-space normals (odd slots).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SwaySpace {
    #[default]
    Local,
    World,
}

#[derive(Resource, Default)]
pub struct SwaySlots {
    end: u32,
    free: Vec<(u32, u32)>,
    held: HashMap<AssetId<Mesh>, (u32, u32)>,
    spaces: HashMap<AssetId<Mesh>, SwaySpace>,
    held_changed: bool,
    pending_world_shift: Vec3,
    runs: Vec<(u32, u32)>,
    bytes: Vec<u8>,
    refused: u32,
}

impl SwaySlots {
    pub(crate) fn take(&mut self, count: u32) -> Option<u32> {
        if let Some(at) = self.free.iter().position(|&(_, n)| n >= count) {
            let (first, n) = self.free[at];
            if n == count {
                self.free.remove(at);
            } else {
                self.free[at] = (first + count, n - count);
            }
            return Some(first);
        }
        let first = self.end;
        if first + count > SLOTS {
            if self.refused == 0 {
                warn!(
                    target: "dangly",
                    "the sway list is full: a danglymesh of {count} vertices stays at rest"
                );
            }
            self.refused += 1;
            return None;
        }
        self.end += count;
        Some(first)
    }

    fn give_back(&mut self, first: u32, count: u32) {
        let at = self.free.partition_point(|&(f, _)| f < first);
        self.free.insert(at, (first, count));
        if let Some(&(next, n)) = self.free.get(at + 1)
            && first + count == next
        {
            self.free[at].1 += n;
            self.free.remove(at + 1);
        }
        if at > 0 && self.free[at - 1].0 + self.free[at - 1].1 == first {
            self.free[at - 1].1 += self.free[at].1;
            self.free.remove(at);
        }
        if let Some(&(f, n)) = self.free.last()
            && f + n == self.end
        {
            self.end = f;
            self.free.pop();
        }
    }

    pub(crate) fn write(&mut self, first: u32, places: impl Iterator<Item = (Vec3, Vec3)>) {
        let from = self.bytes.len();
        for (now, was) in places {
            for value in now.to_array().into_iter().chain(was.to_array()) {
                self.bytes.extend_from_slice(&value.to_ne_bytes());
            }
        }
        let count = ((self.bytes.len() - from) / SLOT_BYTES) as u32;
        match self.runs.last_mut() {
            Some((last, n)) if *last + *n == first => *n += count,
            _ => self.runs.push((first, count)),
        }
    }

    /// Gives `count` slots from `first` back when `mesh` is removed, recording
    /// whether the slots store mesh-local (`SwaySpace::Local`) or world-space
    /// (`SwaySpace::World`, interleaved position/normal pairs) data (`B7`).
    pub(crate) fn hold_run_with_space(
        &mut self,
        mesh: AssetId<Mesh>,
        first: u32,
        count: u32,
        space: SwaySpace,
    ) {
        self.held.insert(mesh, (first, count));
        self.spaces.insert(mesh, space);
        self.held_changed = true;
    }

    /// Accumulates a `RenderOrigin` shift (`+D`, so world positions shift by `-D`)
    /// to apply to every `SwaySpace::World` run's even (position) slots in
    /// `SwayWrites::copy` during the next render extract (`B7`).
    pub fn shift_world_runs(&mut self, shift_bevy: Vec3) {
        self.pending_world_shift += shift_bevy;
    }

    #[cfg(feature = "probes")]
    pub fn probe_world_shift_even_only(
        shift_bevy: Vec3,
        pos_now: Vec3,
        pos_was: Vec3,
        normal: Vec3,
    ) -> (Vec3, Vec3, Vec3, Vec3) {
        let mut slots = SwaySlots::default();
        let mesh_id = AssetId::<Mesh>::default();
        let first = slots.take(2).expect("take 2 slots");
        slots.hold_run_with_space(mesh_id, first, 2, SwaySpace::World);
        let mut writes = SwayWrites::default();
        // Pre-populate writes.copy with (pos_now, pos_was) at slot 0 and (normal, normal) at slot 1.
        let mut buf = Vec::with_capacity(2 * SLOT_BYTES);
        for (a, b) in [(pos_now, pos_was), (normal, normal)] {
            for v in a.to_array().into_iter().chain(b.to_array()) {
                buf.extend_from_slice(&v.to_ne_bytes());
            }
        }
        writes.copy[0..2 * SLOT_BYTES].copy_from_slice(&buf);
        slots.shift_world_runs(shift_bevy);
        apply_pending_world_shift(&mut slots, &mut writes);
        let read_vec3 = |off: usize| {
            Vec3::new(
                f32::from_ne_bytes(writes.copy[off..off + 4].try_into().unwrap()),
                f32::from_ne_bytes(writes.copy[off + 4..off + 8].try_into().unwrap()),
                f32::from_ne_bytes(writes.copy[off + 8..off + 12].try_into().unwrap()),
            )
        };
        (
            read_vec3(0),
            read_vec3(12),
            read_vec3(SLOT_BYTES),
            read_vec3(SLOT_BYTES + 12),
        )
    }

    pub fn hold(&mut self, mesh: AssetId<Mesh>, slotted: &mut Slotted) {
        self.held
            .insert(mesh, (slotted.first, slotted.shown.len() as u32));
        self.spaces.insert(mesh, SwaySpace::Local);
        self.held_changed = true;
        slotted.mesh = mesh;
    }
}

pub struct Slotted {
    mesh: AssetId<Mesh>,
    first: u32,
    shown: Vec<Vec3>,
}

pub fn slot(mesh: &mut Mesh, slots: &mut SwaySlots) -> Option<Slotted> {
    let Some(VertexAttributeValues::Float32x3(positions)) =
        mesh.attribute(Mesh::ATTRIBUTE_POSITION)
    else {
        return None;
    };
    let shown: Vec<Vec3> = positions.iter().copied().map(Vec3::from_array).collect();
    let count = u32::try_from(shown.len()).ok()?;
    let first = slots.take(count)?;
    slots.write(first, shown.iter().map(|&at| (at, at)));
    mesh.insert_attribute(SLOT, (first..first + count).collect::<Vec<u32>>());
    Some(Slotted {
        mesh: AssetId::default(),
        first,
        shown,
    })
}

pub fn slot_attribute(
    descriptor: &mut RenderPipelineDescriptor,
    layout: &MeshVertexBufferLayoutRef,
) -> Result<bool, SpecializedMeshPipelineError> {
    if descriptor.vertex.shader_defs.contains(&"SKINNED".into()) || !layout.0.contains(SLOT) {
        return Ok(false);
    }
    let slot = layout
        .0
        .get_layout(&[SLOT.at_shader_location(SLOT_LOCATION)])?;
    if let Some(buffer) = descriptor.vertex.buffers.first_mut() {
        buffer.attributes.extend(slot.attributes);
    }
    descriptor
        .vertex
        .shader_defs
        .push(ShaderDefVal::UInt("DANGLY_SLOT".into(), SLOT_LOCATION));
    Ok(true)
}

/// The slot attribute of a skinned mesh whose vertices are partly cloth
/// (`loose_parts::drape`), read by `cloth.wesl`.
pub fn cloth_attribute(
    descriptor: &mut RenderPipelineDescriptor,
    layout: &MeshVertexBufferLayoutRef,
) -> Result<bool, SpecializedMeshPipelineError> {
    if !descriptor.vertex.shader_defs.contains(&"SKINNED".into()) || !layout.0.contains(SLOT) {
        return Ok(false);
    }
    let slot = layout
        .0
        .get_layout(&[SLOT.at_shader_location(SLOT_LOCATION)])?;
    if let Some(buffer) = descriptor.vertex.buffers.first_mut() {
        buffer.attributes.extend(slot.attributes);
    }
    descriptor
        .vertex
        .shader_defs
        .push(ShaderDefVal::UInt("CLOTH_SLOT".into(), SLOT_LOCATION));
    Ok(true)
}

fn free_slots(mut events: MessageReader<AssetEvent<Mesh>>, mut slots: ResMut<SwaySlots>) {
    for event in events.read() {
        if let AssetEvent::Removed { id } = event
            && let Some((first, count)) = slots.held.remove(id)
        {
            slots.spaces.remove(id);
            slots.give_back(first, count);
            slots.held_changed = true;
        }
    }
}

#[derive(Resource)]
pub struct SwayWrites {
    copy: Vec<u8>,
    changed: Option<(usize, usize)>,
    held: HashMap<AssetId<Mesh>, (u32, u32)>,
    sent: bool,
}

impl Default for SwayWrites {
    fn default() -> SwayWrites {
        SwayWrites {
            copy: vec![0; SLOTS as usize * SLOT_BYTES],
            changed: None,
            held: HashMap::default(),
            sent: false,
        }
    }
}

impl SwayWrites {
    pub fn run_of(&self, mesh: AssetId<Mesh>) -> Option<(u32, u32)> {
        self.held.get(&mesh).copied()
    }

    pub fn sent(&self) -> bool {
        self.sent
    }
}

fn apply_pending_world_shift(slots: &mut SwaySlots, writes: &mut SwayWrites) {
    let world_shift = std::mem::take(&mut slots.pending_world_shift);
    if world_shift == Vec3::ZERO {
        return;
    }
    // Shift ONLY even position slots (`2*k`: `now` bytes `0..12`, `was`
    // bytes `12..24`) of `SwaySpace::World` runs BEFORE copying this
    // frame's new writes. Odd slots (`2*k + 1`) store unit normals and
    // MUST NOT be translated (`B7`).
    let shift = world_shift.to_array();
    for (mesh, &(first, count)) in &slots.held {
        if slots.spaces.get(mesh).copied().unwrap_or(SwaySpace::Local) != SwaySpace::World {
            continue;
        }
        let pairs = count / 2;
        if pairs == 0 {
            continue;
        }
        let run_start = first as usize * SLOT_BYTES;
        let run_end = (first + count) as usize * SLOT_BYTES;
        if run_end > writes.copy.len() {
            continue;
        }
        for k in 0..pairs {
            let slot_off = (first + 2 * k) as usize * SLOT_BYTES;
            for half in 0..2 {
                let base = slot_off + half * 12;
                for (axis, delta) in shift.iter().enumerate() {
                    let at = base + axis * 4;
                    let val =
                        f32::from_ne_bytes(writes.copy[at..at + 4].try_into().expect("4 bytes"));
                    writes.copy[at..at + 4].copy_from_slice(&(val - delta).to_ne_bytes());
                }
            }
        }
        writes.changed = Some(match writes.changed {
            Some((low, high)) => (low.min(run_start), high.max(run_end)),
            None => (run_start, run_end),
        });
    }
}

fn extract_writes(mut main: ResMut<MainWorld>, mut writes: ResMut<SwayWrites>) {
    let Some(mut slots) = main.get_resource_mut::<SwaySlots>() else {
        return;
    };
    let slots = &mut *slots;
    if std::mem::take(&mut slots.held_changed) {
        writes.held.clone_from(&slots.held);
    }
    apply_pending_world_shift(slots, &mut writes);
    let mut from = 0;
    for &(first, count) in &slots.runs {
        let to = from + count as usize * SLOT_BYTES;
        let at = first as usize * SLOT_BYTES;
        let end = at + (to - from);
        writes.copy[at..end].copy_from_slice(&slots.bytes[from..to]);
        writes.changed = Some(match writes.changed {
            Some((low, high)) => (low.min(at), high.max(end)),
            None => (at, end),
        });
        from = to;
    }
    slots.runs.clear();
    slots.bytes.clear();
}

pub fn forget_writes(mut slots: ResMut<SwaySlots>) {
    slots.runs.clear();
    slots.bytes.clear();
}

fn write_sway(
    lists: Res<RenderAssets<GpuShaderBuffer>>,
    queue: Res<RenderQueue>,
    mut writes: ResMut<SwayWrites>,
) {
    writes.sent = false;
    let Some((low, high)) = writes.changed else {
        return;
    };
    let Some(list) = lists.get(SWAY.id()) else {
        return;
    };
    queue.write_buffer(&list.buffer, low as u64, &writes.copy[low..high]);
    UPLOADED.store((high - low) as u64, Ordering::Relaxed);
    writes.changed = None;
    writes.sent = true;
}

/// A drawn danglymesh's spring and where its vertices are now, on its mesh's
/// entity.
#[derive(Component)]
pub struct Dangly {
    displacement: f32,
    tightness: f32,
    period: f32,
    constraints: Vec<f32>,
    rest: Vec<Vec3>,
    at: Vec<Vec3>,
    velocity: Vec<Vec3>,
    /// The node's world place and turn last frame; `None` before the first.
    last: Option<(Vec3, Quat)>,
    /// Whether a camera saw the mesh last frame (`note_seen`).
    seen: bool,
    moving: bool,
    mesh: AssetId<Mesh>,
    first: u32,
    shown: Vec<Vec3>,
    /// Whether the robe and cape solver draws the mesh instead
    /// (`loose_parts::comb`). The sway then leaves it alone.
    solved: bool,
}

impl Dangly {
    /// Latest local-space animated vertex positions (for baking into a sliced mesh).
    pub fn shown(&self) -> &[Vec3] {
        &self.shown
    }

    pub fn new(ir: &DanglyIr, Slotted { mesh, first, shown }: Slotted) -> Dangly {
        let rest: Vec<Vec3> = ir.rest.iter().copied().map(Vec3::from_array).collect();
        Dangly {
            displacement: ir.displacement,
            tightness: ir.tightness,
            period: ir.period,
            constraints: ir.constraints.clone(),
            at: rest.clone(),
            velocity: vec![Vec3::ZERO; rest.len()],
            rest,
            last: None,
            seen: true,
            moving: false,
            mesh,
            first,
            shown,
            solved: false,
        }
    }

    /// The first of its slots in the sway list, and its number of vertices.
    pub(crate) fn slots(&self) -> (u32, usize) {
        (self.first, self.rest.len())
    }

    /// Whether the mesh shows the vertex buffer that its slots are for.
    pub(crate) fn shown_in(&self, mesh: AssetId<Mesh>) -> bool {
        mesh == self.mesh
    }

    /// The robe and cape solver draws the mesh from now on.
    pub(crate) fn hold(&mut self) {
        self.solved = true;
    }

    /// Shifts cached previous world position by `-shift_bevy` on a `RenderOrigin`
    /// rebase so `JUMP_M` does not false-trigger a snap-to-rest (`B7`). Local-space
    /// `at` and `shown` vertices are unaffected.
    pub fn shift_origin(&mut self, shift_bevy: Vec3) {
        if let Some((last_place, _)) = &mut self.last {
            *last_place -= shift_bevy;
        }
    }

    #[cfg(feature = "probes")]
    pub fn step_for_probe(&mut self, pose: (Vec3, Quat, Vec3), dt: f32, wind: Vec3) -> Vec3 {
        self.step(pose, dt, wind);
        self.at.get(1).copied().unwrap_or(Vec3::ZERO)
    }

    /// The sway draws the mesh again, from its rest.
    pub(crate) fn release(&mut self) {
        self.solved = false;
        self.at.clone_from(&self.rest);
        self.velocity.fill(Vec3::ZERO);
        self.last = None;
        self.moving = true;
    }

    /// One frame of `dt` seconds (held within `DT_MIN`..`DT_MAX`) with the
    /// node at `place`, `turn` (world), its scale `scale`, and the wind
    /// blowing `wind` (world, metres over the frame): whether any vertex
    /// moved.
    fn step(&mut self, (place, turn, scale): (Vec3, Quat, Vec3), dt: f32, wind: Vec3) -> bool {
        let (last_place, last_turn) = self.last.unwrap_or((place, turn));
        self.last = Some((place, turn));
        if place.distance(last_place) > JUMP_M {
            let moved = self.at != self.rest;
            self.at.clone_from(&self.rest);
            return moved;
        }
        // The travel in the last frame's node space, backwards (what the
        // vertices lag by), and the turn from that frame's space to this.
        let travel = (last_turn.inverse() * (last_place - place)) / scale;
        let turned = turn.inverse() * last_turn;
        let wind = (turn.inverse() * wind) / scale * WIND_GAIN;
        let pull = self.tightness * PULL * dt;
        let damping = self.period * DAMPING * dt;
        let mut moved = false;
        for (i, &constraint) in self.constraints.iter().enumerate() {
            if constraint == 0.0 {
                continue;
            }
            let rest = self.rest[i];
            let vertex = turned * (self.at[i] + travel);
            let velocity = turned * self.velocity[i];
            let velocity = velocity + (rest - vertex) * constraint * pull - velocity * damping;
            self.velocity[i] = velocity;
            let free = 1.0 - constraint / CONSTRAINT_FULL;
            let offset = vertex + velocity * dt + wind * (free * self.displacement) - rest;
            let at = if offset.cmpgt(Vec3::splat(LOST)).any()
                || offset.cmplt(Vec3::splat(-LOST)).any()
            {
                rest
            } else {
                let reach = self.displacement * free;
                rest + offset.map(|axis| {
                    if axis > reach {
                        reach
                    } else if axis < -reach {
                        -reach
                    } else {
                        axis
                    }
                })
            };
            moved |= at != self.at[i];
            self.at[i] = at;
        }
        moved
    }
}

/// A constraint below 0 lets a vertex stray further than the displacement.
pub fn reach(ir: &DanglyIr) -> f32 {
    let free = ir
        .constraints
        .iter()
        .filter(|&&constraint| constraint != 0.0)
        .map(|constraint| (1.0 - constraint / CONSTRAINT_FULL).abs())
        .fold(1.0, f32::max);
    (ir.displacement * free).abs()
}

fn swaying() -> bool {
    static WANTED: OnceLock<bool> = OnceLock::new();
    *WANTED.get_or_init(|| std::env::var("KJK_DANGLY").as_deref() != Ok("off"))
}

/// What `sway` did over the run, for the dumps.
#[derive(Default)]
struct SwayTotals {
    ms: f64,
    frames: u64,
    stepped: u64,
    vertices: u64,
}

/// Whether a camera saw each danglymesh this frame, for `sway` next frame
/// (its own frame's is not known until after it has run).
fn note_seen(mut danglies: Query<(&mut Dangly, &ViewVisibility)>) {
    for (mut dangly, seen) in &mut danglies {
        dangly.seen = seen.get();
    }
}

/// Each danglymesh one frame on, its slots written when a vertex moved.
/// A danglymesh whose entity now shows another mesh is left alone.
#[allow(clippy::too_many_arguments)]
fn sway(
    time: Res<Time>,
    mut slots: ResMut<SwaySlots>,
    mut danglies: Query<(&mut Dangly, &GlobalTransform, &Mesh3d)>,
    (mut facts, dump_due): (ResMut<DumpFacts>, Res<DumpDue>),
    (held, mut last_held): (Res<AnimationTime>, Local<Option<f32>>),
    wind: Res<Wind>,
    origin: Option<Res<crate::scene::RenderOrigin>>,
    mut totals: Local<SwayTotals>,
) {
    let started = Instant::now();
    // A held clock (`anim`, `record`) steps by what it moved, and a frozen
    // one not at all, so a recorded frame is the same on every run.
    let dt = match (held.0, std::mem::replace(&mut *last_held, held.0)) {
        (Some(now), Some(last)) => now - last,
        (Some(_), None) => 0.0,
        (None, _) => time.delta_secs(),
    };
    let mut moved = 0;
    let mut vertices = 0;
    let strong = crate::sand_gust::at(time.elapsed_secs_wrapped());
    if dt <= 0.0 || !swaying() {
        for (mut dangly, _, mesh) in &mut danglies {
            if mesh.id() == dangly.mesh && !dangly.solved && std::mem::take(&mut dangly.moving) {
                slots.write(dangly.first, dangly.shown.iter().map(|&at| (at, at)));
            }
        }
    } else {
        let dt = dt.clamp(DT_MIN, DT_MAX);
        for (mut dangly, global, mesh) in &mut danglies {
            if mesh.id() != dangly.mesh || dangly.solved {
                continue;
            }
            let (scale, turn, place) = global.to_scale_rotation_translation();
            // One the camera did not see last frame holds still (its place
            // kept, so it does not lurch when it is seen again). A windy
            // area's leaves would otherwise write every mesh every frame
            // [verify: whether the executable animates parts it does not
            // draw].
            if !dangly.seen {
                dangly.last = Some((place, turn));
                continue;
            }
            let at = crate::scene::to_game_world(place, origin.as_deref());
            // The strong gust over the sand pulls at it in waves.
            let strong = strong.map_or(Vec3::ZERO, |(gust, seconds)| {
                let beat = 0.72 + 0.28 * (seconds * 9.0 + at.x * 3.0).sin();
                let beat = beat * (0.3 + 0.9 * gust.surge(at.truncate(), seconds));
                (gust.wind * (gust.strength(at.truncate(), seconds) * beat * STRONG_MPS)).extend(0.0)
            });
            let blowing = game_to_bevy() * (wind.at(at, dt) + strong * dt);
            let stepped = dangly.step((place, turn, scale), dt, blowing);
            if !stepped && !dangly.moving {
                continue;
            }
            dangly.moving = stepped;
            moved += usize::from(stepped);
            let Dangly {
                first, at, shown, ..
            } = &mut *dangly;
            if stepped {
                vertices += at.len();
                slots.write(*first, at.iter().copied().zip(shown.iter().copied()));
                shown.clone_from(at);
            } else {
                slots.write(*first, shown.iter().map(|&at| (at, at)));
            }
        }
    }
    totals.ms += started.elapsed().as_secs_f64() * 1000.0;
    totals.frames += 1;
    totals.stepped += moved as u64;
    totals.vertices += vertices as u64;
    if dump_due.0 {
        let farthest = danglies
            .iter()
            .flat_map(|(dangly, ..)| {
                dangly
                    .at
                    .iter()
                    .zip(&dangly.rest)
                    .map(|(at, rest)| at.distance(*rest))
            })
            .fold(0.0, f32::max);
        facts.0.insert(
            "dangly".into(),
            serde_json::json!({
                "meshes": danglies.iter().len(),
                "moved": moved,
                "farthest_m": farthest,
                "runs": slots.runs.len(),
                "written_bytes": slots.bytes.len(),
                "uploaded_bytes": UPLOADED.load(Ordering::Relaxed),
                "refused": slots.refused,
                "vertices": danglies.iter().map(|(dangly, ..)| dangly.at.len()).sum::<usize>(),
                "sway_ms_sum": totals.ms,
                "sway_frames": totals.frames,
                "stepped_sum": totals.stepped,
                "stepped_vertices_sum": totals.vertices,
            }),
        );
    }
}

/// The spring without an app: a still mesh stays at rest, a walk leaves a
/// tip behind with its root pinned, a turn swings the tip within its box,
/// and a jump snaps it back.
#[cfg(feature = "probes")]
pub fn probes() -> crate::probe_kit::Checks {
    use crate::probe_kit::check;
    // A root pinned (constraint 0), a tip that may stray almost 1 m along
    // each axis (displacement 1, constraint 1).
    let tail = || {
        let ir = DanglyIr {
            displacement: 1.0,
            tightness: 10.0,
            period: 2.0,
            constraints: vec![0.0, 1.0],
            rest: vec![[0.0, 0.0, 0.0], [0.0, -1.0, 0.0]],
        };
        let shown = ir.rest.iter().copied().map(Vec3::from_array).collect();
        Dangly::new(
            &ir,
            Slotted {
                mesh: AssetId::default(),
                first: 0,
                shown,
            },
        )
    };
    let at = |place: Vec3, turn: Quat| (place, turn, Vec3::ONE);
    let still = at(Vec3::ZERO, Quat::IDENTITY);
    let dt = 0.02;

    let mut dangly = tail();
    let moved = (0..10).any(|_| dangly.step(still, dt, Vec3::ZERO));
    let rests = check(
        !moved && dangly.at == dangly.rest,
        format!("{:?}", dangly.at),
    );

    let mut dangly = tail();
    dangly.step(still, dt, Vec3::ZERO);
    for n in 1..=5 {
        dangly.step(at(Vec3::X * 0.1 * n as f32, Quat::IDENTITY), dt, Vec3::ZERO);
    }
    let trails = check(
        dangly.at[0] == dangly.rest[0] && dangly.at[1].x < -0.1,
        format!("root {:?}, tip {:?}", dangly.at[0], dangly.at[1]),
    );

    let mut dangly = tail();
    dangly.step(still, dt, Vec3::ZERO);
    dangly.step(
        at(
            Vec3::ZERO,
            Quat::from_rotation_z(std::f32::consts::FRAC_PI_2),
        ),
        dt,
        Vec3::ZERO,
    );
    let offset = dangly.at[1] - dangly.rest[1];
    let reach = 1.0 - 1.0 / CONSTRAINT_FULL;
    let swings = check(
        offset.x.abs() > 0.5 && offset.abs().max_element() <= reach + 1e-6,
        format!("tip off rest by {offset:?}, reach {reach}"),
    );

    let mut dangly = tail();
    dangly.step(still, dt, Vec3::ZERO);
    dangly.step(at(Vec3::X * 0.5, Quat::IDENTITY), dt, Vec3::ZERO);
    let strayed = dangly.at != dangly.rest;
    dangly.step(at(Vec3::X * 10.0, Quat::IDENTITY), dt, Vec3::ZERO);
    let snaps = check(
        strayed && dangly.at == dangly.rest,
        format!("strayed {strayed}, then {:?}", dangly.at),
    );

    // A standing mesh in a wind along +X leans its tip downwind, its root
    // pinned, the tip within its box.
    let mut dangly = tail();
    for _ in 0..20 {
        dangly.step(still, dt, Vec3::X * 0.02);
    }
    let lean = dangly.at[1] - dangly.rest[1];
    let leans = check(
        dangly.at[0] == dangly.rest[0] && lean.x > 0.05 && lean.x <= reach + 1e-6,
        format!("tip off rest by {lean:?}"),
    );

    let mut checks = crate::wind::probes();
    checks.extend([
        ("dangly_still_rests", rests),
        ("dangly_wind_leans", leans),
        ("dangly_walk_trails", trails),
        ("dangly_turn_swings_in_box", swings),
        ("dangly_jump_snaps", snaps),
    ]);
    checks
}
