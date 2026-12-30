//! Multi-cell universe coordinate frames, portals, and per-cell RNG (`PR 4.1a`).
//!
//! Placed in `sim_core` (`H12`) so `sim_world`, `combat_action`, `combat_rtwp`,
//! `sim`, and `game` all share one canonical coordinate definition with
//! zero dependency cycles.

use std::collections::BTreeMap;

use crate::{CellId, OutOfLimits, SimId, SimRng, within};

/// The most cells that a universe can step at once. Each universe has its own
/// limit up to this one (`UniverseMode::MultiCell`), and saves it.
pub const MAX_ACTIVE_CELLS: u8 = 16;

/// How many cells a new universe steps at once when nobody asks for another
/// number. It is the same on every machine, because everybody in a session has
/// to step the same cells.
pub const DEFAULT_ACTIVE_CELLS: u8 = 3;

/// The step by which a frame's origin moves (`Universe::rebase_frame`). It is
/// 1,016 m, which is exactly 40,000 sim units (inches).
pub const FRAME_STEP_MM: i64 = 1_016_000;

/// How far the origin of a cell can be from that of its parent on each axis. It
/// is 9 billion km, 60 times the way from the Earth to the Sun. An `f64` has
/// every millimetre up to here, and no sum of 16 frames overflows an `i64`.
pub const MAX_ORIGIN_MM: i64 = 1 << 53;

/// 127 millimetres are exactly 5 sim units, because an inch is 25.4 mm.
const MM_PER_5_UNITS: f64 = 127.0;
/// The two boxes of a portal have to be this far apart in sim units. Otherwise
/// the portal has no direction.
const LEAST_APART: f32 = 1.0;

/// Checks the distance on each axis against `most`.
fn check_mm(what: &'static str, axes: [i64; 3], most: i64) -> Result<(), OutOfLimits> {
    (axes.into_iter()).try_for_each(|mm| within(what, mm, -most..=most).map(drop))
}

/// Active universe simulation mode (`UniverseMode::SingleCell` is the default
/// for classic KOTOR/TSL campaigns and untagged third-party mods).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum UniverseMode {
    /// Classic single-cell fast path: zero multi-cell overhead.
    #[default]
    SingleCell,
    /// Opt-in multi-cell streaming universe with up to `max_active_cells`
    /// (`1..=MAX_ACTIVE_CELLS`) simultaneously active cells.
    MultiCell { max_active_cells: u8 },
}

impl UniverseMode {
    /// A universe with up to `max_active_cells` active cells.
    pub fn multi_cell(max_active_cells: u8) -> Result<Self, OutOfLimits> {
        Self::MultiCell { max_active_cells }.checked()
    }

    /// The mode itself, if its number of cells is from 1 to `MAX_ACTIVE_CELLS`.
    pub fn checked(self) -> Result<Self, OutOfLimits> {
        within(
            "the limit of active cells",
            self.max_active_cells(),
            1..=MAX_ACTIVE_CELLS,
        )?;
        Ok(self)
    }

    /// Whether `active` cells fit into a universe with this mode.
    pub fn check_active(self, active: usize) -> Result<(), OutOfLimits> {
        let most = usize::from(self.max_active_cells());
        within("the number of active cells", active, 1..=most).map(drop)
    }

    pub const fn is_multi_cell(self) -> bool {
        matches!(self, Self::MultiCell { .. })
    }

    pub const fn max_active_cells(self) -> u8 {
        match self {
            Self::SingleCell => 1,
            Self::MultiCell { max_active_cells } => max_active_cells,
        }
    }
}

/// Whom a script's `StartNewModule` moves. The numbers are saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum TransitionRule {
    /// Everybody in the universe, as in the KOTOR and TSL campaigns.
    #[default]
    Everybody = 0,
    /// Everybody in the cell of the script's caller. The others play on.
    CallersCell = 1,
}

impl TransitionRule {
    /// Reserved for a rule that moves only the group of the script's caller,
    /// for when a cell can have several groups of players. No universe can move
    /// a group yet, so a save with this number is refused.
    pub const CALLERS_GROUP: u8 = 2;

    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Everybody),
            1 => Some(Self::CallersCell),
            // `CALLERS_GROUP`, and numbers without a meaning.
            _ => None,
        }
    }
}

/// A module that a script sent players to with `StartNewModule`. It waits until
/// the host moves them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleTransition {
    /// It moves everybody in this cell, or with `None` everybody in the
    /// universe.
    pub cell: Option<CellId>,
    pub module: String,
    /// The tag of the waypoint where they arrive.
    pub waypoint: String,
}

/// What kind of place a cell is. The numbers are saved. Number 4 is reserved
/// for the surface of a planet, which no build has yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum CellKind {
    /// An area of a KOTOR or TSL module.
    #[default]
    Module = 0,
    /// Open space, where crafts fly.
    Space = 1,
    /// The inside of a ship or a station.
    Interior = 2,
    /// The way between two places, such as hyperspace or an airlock.
    Transit = 3,
}

impl CellKind {
    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Module),
            1 => Some(Self::Space),
            2 => Some(Self::Interior),
            3 => Some(Self::Transit),
            _ => None,
        }
    }

    /// How time passes in a new cell of this kind.
    pub const fn time_rule(self) -> TimeRule {
        match self {
            Self::Module | Self::Interior => TimeRule::Story,
            Self::Space | Self::Transit => TimeRule::Shared,
        }
    }

    /// Whether the cell has walls and floors that stay where they were built,
    /// so that its origin cannot move.
    pub const fn has_static_level(self) -> bool {
        matches!(self, Self::Module | Self::Interior)
    }
}

/// What moves a frame's origin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum FrameMotion {
    /// Nothing does.
    #[default]
    Fixed,
    /// The origin follows `entity`, which is in `cell`. The inside of a ship
    /// follows the ship that flies in a space cell. `cell` is then also the
    /// frame's parent. When the entity is gone or dead, or its cell is stored,
    /// the frame stays where it is and becomes `Fixed`.
    Anchored { cell: CellId, entity: SimId },
}

/// How time passes in a cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum TimeRule {
    /// The cell stops for its own conversations and cutscenes.
    #[default]
    Story = 0,
    /// The cell never stops for a conversation or a cutscene.
    Shared = 1,
}

impl TimeRule {
    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Story),
            1 => Some(Self::Shared),
            _ => None,
        }
    }
}

/// Where a cell's own coordinates lie, seen from its parent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CellFrame {
    pub id: CellId,
    pub parent: Option<CellId>,
    pub kind: CellKind,
    /// Where the frame's origin is in the frame of `parent`, or in the
    /// universe when it has no parent, in millimetres.
    pub origin_mm: [i64; 3],
    /// Reserved fixed-point quaternion (`[x, y, z, w]` in Q2.30; identity = `[0, 0, 0, 1 << 30]`).
    pub rot_reserved: [i32; 4],
    pub motion: FrameMotion,
    pub time: TimeRule,
    /// How often the origin was moved (`Universe::rebase_frame`).
    pub rebase_count: u32,
    /// How far the origin was moved in all, in steps of `FRAME_STEP_MM`. A
    /// place kept from before a move is converted with it ([`FramePos`]).
    pub moved_steps: [i32; 3],
}

impl CellFrame {
    /// The frame of a module's area at the universe's origin.
    pub const fn root(id: CellId) -> Self {
        Self::at_mm(id, [0; 3])
    }

    /// The frame of a module's area with its origin at `origin_mm`.
    pub const fn at_mm(id: CellId, origin_mm: [i64; 3]) -> Self {
        Self {
            id,
            parent: None,
            kind: CellKind::Module,
            origin_mm,
            rot_reserved: [0, 0, 0, 1 << 30],
            motion: FrameMotion::Fixed,
            time: CellKind::Module.time_rule(),
            rebase_count: 0,
            moved_steps: [0; 3],
        }
    }

    /// The frame of a module's area with its origin at `origin_units`, in sim
    /// units, to the nearest millimetre. A multiple of 5 units is exact.
    pub fn at_units(id: CellId, origin_units: [i32; 3]) -> Self {
        Self::at_mm(
            id,
            origin_units.map(|units| (f64::from(units) * MM_PER_5_UNITS / 5.0).round() as i64),
        )
    }

    /// This frame as one of another kind, with the time rule of that kind.
    #[must_use]
    pub const fn of_kind(mut self, kind: CellKind) -> Self {
        self.kind = kind;
        self.time = kind.time_rule();
        self
    }

    /// The frame itself, if its origin is within [`MAX_ORIGIN_MM`].
    pub fn checked(self) -> Result<Self, OutOfLimits> {
        check_mm("the origin of a cell in mm", self.origin_mm, MAX_ORIGIN_MM)?;
        Ok(self)
    }

    /// Moves the origin by `steps` steps of `FRAME_STEP_MM` and returns the way
    /// from the old frame to the new one. The frame does not change when one of
    /// its numbers would no longer be within its limits.
    pub fn move_origin(&mut self, steps: [i32; 3]) -> Option<RigidXform> {
        let then = self.moved_steps;
        let mut moved = *self;
        for (axis, step) in steps.into_iter().enumerate() {
            let mm = i64::from(step) * FRAME_STEP_MM;
            moved.origin_mm[axis] = moved.origin_mm[axis].checked_add(mm)?;
            moved.moved_steps[axis] = moved.moved_steps[axis].checked_add(step)?;
        }
        moved.rebase_count = moved.rebase_count.wrapping_add(1);
        *self = moved.checked().ok()?;
        Some(self.since(then))
    }

    /// The way from this frame as it was when `moved_steps` was `then` to the
    /// frame as it is now.
    pub fn since(&self, then: [i32; 3]) -> RigidXform {
        RigidXform {
            delta_mm: std::array::from_fn(|axis| {
                (i64::from(then[axis]) - i64::from(self.moved_steps[axis])) * FRAME_STEP_MM
            }),
        }
    }
}

/// The way from the frame of one cell to that of another. It is the only place
/// where millimetres become sim units.
///
/// The sim keeps places as `f32`, so a place that goes to another frame and
/// back is rounded twice. It then differs by less than 0.05 mm while it is
/// within 1,664 m (65,536 units) of both origins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct RigidXform {
    /// The origin of the source frame, seen from the target frame.
    pub delta_mm: [i64; 3],
}

impl RigidXform {
    pub const IDENTITY: Self = Self { delta_mm: [0; 3] };

    /// The way of a point that was at `from` and is at `to`, in millimetres.
    /// There is none when the points are too far apart for an `i64`.
    pub fn between(from: [i64; 3], to: [i64; 3]) -> Option<Self> {
        let mut delta_mm = [0; 3];
        for (axis, delta) in delta_mm.iter_mut().enumerate() {
            *delta = to[axis].checked_sub(from[axis])?;
        }
        Some(Self { delta_mm })
    }

    /// The way back.
    #[must_use]
    pub const fn inverse(self) -> Self {
        let [x, y, z] = self.delta_mm;
        Self {
            delta_mm: [-x, -y, -z],
        }
    }

    /// This way, and then the way `next`.
    #[must_use]
    pub fn then(self, next: Self) -> Self {
        Self {
            delta_mm: std::array::from_fn(|axis| self.delta_mm[axis] + next.delta_mm[axis]),
        }
    }

    /// This way, and then the way `next`, when each number has a way back too.
    pub fn checked_then(self, next: Self) -> Option<Self> {
        let mut delta_mm = self.delta_mm;
        for (delta, more) in delta_mm.iter_mut().zip(next.delta_mm) {
            *delta = (delta.checked_add(more)).filter(|sum| sum.checked_neg().is_some())?;
        }
        Some(Self { delta_mm })
    }

    /// The step from the source frame to the target frame in sim units.
    pub fn delta_units(self) -> [f64; 3] {
        self.delta_mm.map(|mm| mm as f64 * 5.0 / MM_PER_5_UNITS)
    }

    /// A point in sim units.
    pub fn apply_units(self, at: [f32; 3]) -> [f32; 3] {
        Self::moved(at, self.delta_units())
    }

    /// A height in sim units (`MotionState::takeoff_z`).
    pub fn apply_z_units(self, z: f32) -> f32 {
        self.apply_units([0.0, 0.0, z])[2]
    }

    /// A point in metres.
    pub fn apply_metres(self, at: [f32; 3]) -> [f32; 3] {
        Self::moved(at, self.delta_mm.map(|mm| mm as f64 / 1000.0))
    }

    /// Moves a place that is kept in sim units.
    pub fn move_units(self, at: &mut [f32; 3]) {
        *at = self.apply_units(*at);
    }

    /// Moves a place that is kept in metres.
    pub fn move_metres(self, at: &mut [f32; 3]) {
        *at = self.apply_metres(*at);
    }

    fn moved(at: [f32; 3], by: [f64; 3]) -> [f32; 3] {
        std::array::from_fn(|axis| (f64::from(at[axis]) + by[axis]) as f32)
    }
}

/// A value that stores places of one cell's frame.
///
/// Every struct of the sim with such a place either implements this or is
/// listed in `data/rules/not-places.txt` with the reason why it does not.
pub trait Rebase {
    /// Moves every place in this value along `way`, which leads to the frame
    /// that it belongs to from now on. Directions, speeds and distances stay.
    fn rebase(&mut self, way: RigidXform);
}

impl<T: Rebase> Rebase for Option<T> {
    fn rebase(&mut self, way: RigidXform) {
        if let Some(value) = self {
            value.rebase(way);
        }
    }
}

impl<T: Rebase> Rebase for [T] {
    fn rebase(&mut self, way: RigidXform) {
        for value in self {
            value.rebase(way);
        }
    }
}

/// A place in a cell that is still known after the cell's origin has moved. It
/// is for places that are kept outside of the cell, such as the picture's last
/// ticks and packets.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FramePos {
    pub cell: CellId,
    /// `CellFrame::moved_steps` of the cell when the place was taken.
    pub moved_steps: [i32; 3],
    /// The place in that frame, in metres.
    pub at: [f32; 3],
}

impl FramePos {
    /// The place `at`, in metres, in `frame` as it is now.
    pub fn new(frame: &CellFrame, at: [f32; 3]) -> Self {
        Self {
            cell: frame.id,
            moved_steps: frame.moved_steps,
            at,
        }
    }

    /// The same place in the frame of `cell` as it is now, in metres.
    pub fn seen_from(self, frames: &BTreeMap<CellId, CellFrame>, cell: CellId) -> Option<[f32; 3]> {
        let way = (frames.get(&self.cell)?)
            .since(self.moved_steps)
            .then(frame_xform(frames, self.cell, cell)?);
        Some(way.apply_metres(self.at))
    }
}

/// The frame of `cell`, then its parent's, and so on. It ends at the first
/// unknown cell, and after 16 frames, because parents can go in a circle.
pub fn frame_and_parents(
    frames: &BTreeMap<CellId, CellFrame>,
    cell: CellId,
) -> impl Iterator<Item = &CellFrame> {
    std::iter::successors(frames.get(&cell), |frame| frames.get(&frame.parent?)).take(16)
}

/// Where the origin of `cell` is in the universe, in millimetres. There is no
/// answer for an unknown cell or for one with 16 parents above it or more, as
/// in a circle.
pub fn world_origin_mm(frames: &BTreeMap<CellId, CellFrame>, cell: CellId) -> Option<[i64; 3]> {
    let mut origin = [0i64; 3];
    for frame in frame_and_parents(frames, cell) {
        for (sum, mm) in origin.iter_mut().zip(frame.origin_mm) {
            *sum = sum.checked_add(mm)?;
        }
        if frame.parent.is_none() {
            return Some(origin);
        }
    }
    None
}

/// The way from the frame of `src` to that of `dst`. The sim and the client's
/// picture both call it, so they cannot disagree.
pub fn frame_xform(
    frames: &BTreeMap<CellId, CellFrame>,
    src: CellId,
    dst: CellId,
) -> Option<RigidXform> {
    if src == dst {
        return Some(RigidXform::IDENTITY);
    }
    RigidXform::between(world_origin_mm(frames, dst)?, world_origin_mm(frames, src)?)
}

/// Bidirectional seam portal connecting two active cells (`PR 4.1a` + `B5`).
#[derive(Debug, Clone, PartialEq)]
pub struct PortalSpec {
    pub id: u32,
    pub cell_a: CellId,
    pub cell_b: CellId,
    /// Crossing AABB in `cell_a`'s local sim units (`[min, max]`): when an entity in
    /// `cell_a` enters this box moving toward `cell_b`, it crosses to `cell_b`.
    pub a_to_b_min_units: [f32; 3],
    pub a_to_b_max_units: [f32; 3],
    /// Crossing AABB in `cell_b`'s local sim units (`[min, max]`): when an entity in
    /// `cell_b` enters this box moving toward `cell_a`, it crosses to `cell_a`.
    pub b_to_a_min_units: [f32; 3],
    pub b_to_a_max_units: [f32; 3],
    /// Seam engagement band half-depth in sim units (`B5`: ~4 m = ~157.5 units) around
    /// the portal plane where JA melee locks/grapples/grips pin to `band_owner()`.
    pub band_half_depth_units: f32,
    /// Whether the portal is currently open (passable).
    pub open: bool,
}

impl PortalSpec {
    /// Deterministic single-authority melee band owner cell (`B5`): lowest `CellId`
    /// sharing this portal seam.
    pub const fn band_owner(&self) -> CellId {
        if self.cell_a.0 <= self.cell_b.0 {
            self.cell_a
        } else {
            self.cell_b
        }
    }
}

/// A portal in a universe. Its boxes stay as they were given. How far each has
/// moved since stands beside them in whole millimetres, so a box that moves
/// often is never rounded more than once.
#[derive(Debug, Clone, PartialEq)]
pub struct Portal {
    pub spec: PortalSpec,
    /// How far the box in `cell_a` and the one in `cell_b` have moved.
    pub moved: [RigidXform; 2],
}

/// The box of a [`Portal`] in one of its two cells.
struct PortalSide {
    min: [f32; 3],
    max: [f32; 3],
    moved: RigidXform,
    /// The cell on the other side.
    other: CellId,
}

impl Portal {
    pub const fn new(spec: PortalSpec) -> Self {
        Self {
            spec,
            moved: [RigidXform::IDENTITY; 2],
        }
    }

    /// The portal itself, if its boxes are within [`MAX_ORIGIN_MM`] of the
    /// origins of their cells and have not moved further than an origin can.
    pub fn checked(self) -> Result<Self, OutOfLimits> {
        let PortalSpec {
            a_to_b_min_units,
            a_to_b_max_units,
            b_to_a_min_units,
            b_to_a_max_units,
            band_half_depth_units,
            ..
        } = self.spec;
        let boxes = [
            a_to_b_min_units,
            a_to_b_max_units,
            b_to_a_min_units,
            b_to_a_max_units,
            [band_half_depth_units; 3],
        ];
        let most = MAX_ORIGIN_MM as f64 * 5.0 / MM_PER_5_UNITS;
        for units in boxes.into_iter().flatten().map(f64::from) {
            within("a number of a portal in sim units", units, -most..=most)?;
        }
        for moved in self.moved {
            // From one end to the other, and as far again when the origin of
            // the cell itself was moved.
            let most = 4 * MAX_ORIGIN_MM;
            check_mm("the way of a portal in mm", moved.delta_mm, most)?;
        }
        Ok(self)
    }

    fn side(&self, cell: CellId) -> Option<PortalSide> {
        let spec = &self.spec;
        let [a, b] = self.moved;
        if cell == spec.cell_a {
            Some(PortalSide {
                min: spec.a_to_b_min_units,
                max: spec.a_to_b_max_units,
                moved: a,
                other: spec.cell_b,
            })
        } else if cell == spec.cell_b {
            Some(PortalSide {
                min: spec.b_to_a_min_units,
                max: spec.b_to_a_max_units,
                moved: b,
                other: spec.cell_a,
            })
        } else {
            None
        }
    }

    /// Whether `at` in `cell` is at most `pad` units outside of the portal's
    /// box there, and the cell on the other side.
    fn reached(&self, cell: CellId, at: [f32; 3], pad: f32) -> Option<CellId> {
        let side = self.side(cell).filter(|_| self.spec.open)?;
        let at = side.moved.inverse().apply_units(at);
        let inside =
            |axis: usize| at[axis] >= side.min[axis] - pad && at[axis] <= side.max[axis] + pad;
        (0..3).all(inside).then_some(side.other)
    }

    /// Whether the portal leads into and out of `cell`.
    pub fn joins(&self, cell: CellId) -> bool {
        [self.spec.cell_a, self.spec.cell_b].contains(&cell)
    }

    /// The cell on the other side, for one of the portal's two cells.
    pub fn other_side(&self, cell: CellId) -> Option<CellId> {
        Some(self.side(cell)?.other)
    }

    /// Moves the portal's box in `cell` along `way`. It is in the cell `to`
    /// from now on, which is another one when the ship with this portal in its
    /// hull has flown there.
    pub fn move_box(&mut self, cell: CellId, to: CellId, way: RigidXform) {
        for (side, moved) in [&mut self.spec.cell_a, &mut self.spec.cell_b]
            .into_iter()
            .zip(&mut self.moved)
        {
            if *side == cell {
                *side = to;
                *moved = moved.then(way);
            }
        }
    }

    /// The portal as a host tells it to a client. How far each box moved with a
    /// frame is left out, because the client knows the frames. So the answer
    /// stays the same while a ship flies with the portal in its hull and while
    /// the origin of a cell moves.
    pub fn at_rest(&self, frames: &BTreeMap<CellId, CellFrame>) -> Option<Self> {
        self.with_moved(|moved, side| {
            RigidXform::between(ridden(frames, side).delta_mm, moved.delta_mm)
        })
    }

    /// The portal that a host told with [`Portal::at_rest`], where it is in
    /// `frames`. There is no answer when one of its two cells is unknown, or
    /// when a number does not fit.
    pub fn placed(&self, frames: &BTreeMap<CellId, CellFrame>) -> Option<Self> {
        let known = [self.spec.cell_a, self.spec.cell_b].map(|cell| frames.contains_key(&cell));
        (known == [true; 2]).then_some(())?;
        self.with_moved(|moved, side| moved.checked_then(ridden(frames, side)))
    }

    /// This portal with other ways of its two boxes. `way` is asked with the way
    /// of a box, the cell that the box is in and the cell on the other side.
    fn with_moved(
        &self,
        way: impl Fn(RigidXform, [CellId; 2]) -> Option<RigidXform>,
    ) -> Option<Self> {
        let PortalSpec { cell_a, cell_b, .. } = self.spec;
        let [a, b] = self.moved;
        Some(Self {
            spec: self.spec.clone(),
            moved: [way(a, [cell_a, cell_b])?, way(b, [cell_b, cell_a])?],
        })
    }

    /// How far `at` in `cell` is from the portal's box there, in sim units. It
    /// is 0 inside of the box.
    pub fn distance(&self, cell: CellId, at: [f32; 3]) -> Option<f32> {
        let side = self.side(cell)?;
        let at = side.moved.inverse().apply_units(at);
        let outside: [f32; 3] = std::array::from_fn(|axis| {
            crate::math::fmax(
                crate::math::fmax(side.min[axis] - at[axis], at[axis] - side.max[axis]),
                0.0,
            )
        });
        Some(crate::math::length(outside))
    }

    /// The middle of the portal's box in `cell` as it is now, in sim units.
    pub fn middle(&self, cell: CellId) -> Option<[f32; 3]> {
        let PortalSide {
            min, max, moved, ..
        } = self.side(cell)?;
        Some(moved.apply_units(std::array::from_fn(|axis| 0.5 * (min[axis] + max[axis]))))
    }

    /// Returns `Some(dst_cell)` when `pos_units` inside `src_cell` lies within this
    /// open portal's crossing volume.
    pub fn crossing_target(&self, src_cell: CellId, pos_units: [f32; 3]) -> Option<CellId> {
        self.reached(src_cell, pos_units, 0.0)
    }

    /// The point of the portal's box in `cell` that is nearest to `at`, in sim
    /// units.
    pub fn nearest(&self, cell: CellId, at: [f32; 3]) -> Option<[f32; 3]> {
        let side = self.side(cell)?;
        let at = side.moved.inverse().apply_units(at);
        let inside = |axis: usize| {
            let below = crate::math::fmax(at[axis], side.min[axis]);
            crate::math::fmin(below, side.max[axis])
        };
        Some(side.moved.apply_units(std::array::from_fn(inside)))
    }

    /// The axis on which someone who comes from `cell` goes through the portal,
    /// and whether the numbers on it grow on the way. The way goes from the box
    /// in the other cell to the one in `cell`, on the axis on which the two
    /// overlap least. None when they are at the same place on it.
    pub fn way_through(
        &self,
        frames: &BTreeMap<CellId, CellFrame>,
        cell: CellId,
    ) -> Option<(usize, bool)> {
        let (axis, ahead) = self.way_between(frames, cell)?;
        (ahead.abs() >= LEAST_APART).then_some((axis, ahead > 0.0))
    }

    /// Returns an error when the two boxes are at the same place, so nobody who
    /// comes from either cell goes through. Nothing is known of a portal to a
    /// cell without a frame.
    pub fn check_direction(&self, frames: &BTreeMap<CellId, CellFrame>) -> Result<(), OutOfLimits> {
        if let Some((_, ahead)) = self.way_between(frames, self.spec.cell_a) {
            within(
                "the distance between the two boxes of a portal",
                ahead.abs(),
                LEAST_APART..=f32::MAX,
            )?;
        }
        Ok(())
    }

    /// The axis of [`Portal::way_through`], and how far the middle of the box in
    /// `cell` is ahead of the middle of the other one there, in sim units.
    fn way_between(
        &self,
        frames: &BTreeMap<CellId, CellFrame>,
        cell: CellId,
    ) -> Option<(usize, f32)> {
        let ends = |side: PortalSide| [side.min, side.max].map(|end| side.moved.apply_units(end));
        let side = self.side(cell)?;
        let way = frame_xform(frames, side.other, cell)?;
        let entry = ends(self.side(side.other)?).map(|end| way.apply_units(end));
        let exit = ends(side);
        // How far the boxes are apart on each axis, and how far the exit's
        // middle is ahead of the entry's.
        let gap = |axis: usize| {
            crate::math::fmax(
                exit[0][axis] - entry[1][axis],
                entry[0][axis] - exit[1][axis],
            )
        };
        let axis = (1..3).fold(0, |best, axis| match gap(axis) > gap(best) {
            true => axis,
            false => best,
        });
        let ahead = 0.5 * (exit[0][axis] + exit[1][axis] - entry[0][axis] - entry[1][axis]);
        Some((axis, ahead))
    }

    /// The cell on the other side, for a place in `cell` behind the portal's box
    /// there. A character can come there when a fight or its player's client
    /// kept it in `cell` while it walked through the box.
    ///
    /// Behind is the direction of `way_through`. The place can be twice the half
    /// depth of the seam band behind the box, and as far to each side of it. So
    /// whoever leaves the band in the wrong cell still goes over, also when it
    /// turned to the side behind the doorway. The caller looks whether a wall is
    /// between.
    pub fn passed(
        &self,
        frames: &BTreeMap<CellId, CellFrame>,
        cell: CellId,
        at: [f32; 3],
    ) -> Option<CellId> {
        let side = self.side(cell).filter(|_| self.spec.open)?;
        let (axis, grows) = self.way_through(frames, cell)?;
        let at = side.moved.inverse().apply_units(at);
        let depth = match grows {
            true => at[axis] - side.max[axis],
            false => side.min[axis] - at[axis],
        };
        let far = 2.0 * self.spec.band_half_depth_units;
        let mut beside = (0..3).filter(|other| *other != axis);
        let is_behind = depth > 0.0
            && depth <= far
            && beside
                .all(|other| (side.min[other] - far..=side.max[other] + far).contains(&at[other]));
        is_behind.then_some(side.other)
    }

    /// Returns `true` when `pos_units` in `cell` lies within the expanded melee seam band
    /// (`band_half_depth_units` around the crossing box).
    pub fn in_seam_band(&self, cell: CellId, pos_units: [f32; 3]) -> bool {
        let pad = crate::math::fmax(self.spec.band_half_depth_units, 0.0);
        self.reached(cell, pos_units, pad).is_some()
    }
}

/// How far the box of a portal has moved with the frames. The box is in `cell`,
/// and the portal leads to `other`. When `other` is the inside of a ship that is
/// in `cell`, the box moves with the ship. Otherwise it moves with the origin of
/// `cell`.
fn ridden(frames: &BTreeMap<CellId, CellFrame>, [cell, other]: [CellId; 2]) -> RigidXform {
    let aboard = frames.get(&other).filter(|frame| {
        frame.parent == Some(cell) && matches!(frame.motion, FrameMotion::Anchored { .. })
    });
    match (aboard, frames.get(&cell)) {
        (Some(ship), _) => RigidXform {
            delta_mm: ship.origin_mm,
        },
        (None, Some(frame)) => frame.since([0; 3]),
        (None, None) => RigidXform::IDENTITY,
    }
}

/// One entity scheduled to migrate from `source_cell` to `target_cell` in Step 4.
///
/// Sorted strictly by `(target_cell, source_cell, sim_id)` for deterministic,
/// insertion-order-independent migration (`S10`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CrossingEntry {
    pub target_cell: CellId,
    pub source_cell: CellId,
    pub sim_id: SimId,
    pub portal_id: u32,
}

/// Derives deterministic independent `(shared, authority)` [`SimRng`] streams for a
/// newly visited cell from `(universe_seed, cell_id)` (`M8` / `S14`).
///
/// Once created, a cell's `Streams` are persisted across stashing & re-entry so
/// revisiting a cell continues its RNG sequence rather than re-seeding identical rolls.
pub fn derive_cell_rng_streams(universe_seed: u64, cell_id: CellId) -> (SimRng, SimRng) {
    // Domain-separated SplitMix64 mixer (zero external deps in `sim_core`).
    const fn mix64(mut x: u64) -> u64 {
        x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        x ^ (x >> 31)
    }
    let domain = 0x6b6a_6b5f_6365_6c6cu64; // "kjk_cell"
    let base = mix64(universe_seed ^ domain)
        ^ mix64(u64::from(cell_id.0).wrapping_mul(0x517c_c1b7_2722_0a95));
    let shared_seed = mix64(base ^ 0xA5A5_5A5A_1234_5678);
    let auth_seed = mix64(base ^ 0x5A5A_A5A5_8765_4321);
    (SimRng::new(shared_seed, 0), SimRng::new(auth_seed, 1))
}
