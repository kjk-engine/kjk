//! Multi-cell universe coordinate frames, portals, and per-cell RNG (`PR 4.1a`).
//!
//! Placed in `sim_core` (`H12`) so `sim_world`, `combat_action`, `combat_rtwp`,
//! `sim`, and `game` all share one canonical coordinate definition with
//! zero dependency cycles.

use std::collections::BTreeMap;

use crate::quat::DetQuat;
use crate::wire::{ByteReader, DecodeError, Writer};
use crate::{CellId, CraftPos, OutOfLimits, SimId, SimRng, within};

/// The most cells that run for one player. These are the cells that the player is
/// sent, such as the room in which the character stands, the space around the ship
/// and an area behind an open door.
pub const CELLS_OF_A_PLAYER: u16 = 4;

/// The most cells that a universe can step at once. Each universe has its own
/// limit up to this one (`UniverseMode::MultiCell`), and saves it. It is what 64
/// players need ([`cells_for`]), and no universe has more of them.
pub const MAX_ACTIVE_CELLS: u16 = cells_for(64);

/// A game with few players can have so many active cells all the same. The areas
/// that the players have just left go on for some seconds.
const FEWEST_FOR_A_GAME: u16 = 16;

/// How many cells a game with `seats` players needs, so that there is a place for
/// everybody when all of them are alone and as far apart as they can be. One more
/// is for the area where the game begins, because it always runs.
pub const fn cells_for(seats: u8) -> u16 {
    let needed = seats as u16 * CELLS_OF_A_PLAYER + 1;
    if needed < FEWEST_FOR_A_GAME {
        FEWEST_FOR_A_GAME
    } else {
        needed
    }
}

/// How many cells a new universe steps at once when nobody asks for another
/// number. It is the same on every machine, because everybody in a session has
/// to step the same cells.
pub const DEFAULT_ACTIVE_CELLS: u16 = 3;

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

/// How many micrometres a millimetre has.
const UM_PER_MM: i128 = 1_000;

/// A place or a distance on three axes, in micrometres. All sums of the frame
/// layer are done in these whole numbers, so they are exact.
type Micrometres = [i128; 3];

/// `mm` millimetres and `um` micrometres more on each axis.
fn micrometres(mm: [i64; 3], um: [u16; 3]) -> Micrometres {
    std::array::from_fn(|axis| i128::from(mm[axis]) * UM_PER_MM + i128::from(um[axis]))
}

/// The whole millimetres of `all`, and the micrometres above them. There is no
/// answer when the millimetres do not fit into an `i64`.
fn millimetres(all: Micrometres) -> Option<([i64; 3], [u16; 3])> {
    let mut mm = [0; 3];
    for (whole, um) in mm.iter_mut().zip(all) {
        *whole = i64::try_from(um.div_euclid(UM_PER_MM)).ok()?;
    }
    Some((mm, all.map(|um| um.rem_euclid(UM_PER_MM) as u16)))
}

/// `v` turned by `rot`, to the nearest micrometre. No rotation is exact.
fn turned(rot: DetQuat, v: Micrometres) -> Micrometres {
    if rot == DetQuat::IDENTITY {
        return v;
    }
    rot.turn(v.map(|um| um as f64)).map(|um| um.round() as i128)
}

/// Checks the distance on each axis against `most`.
fn check_mm(what: &'static str, axes: [i64; 3], most: i64) -> Result<(), OutOfLimits> {
    (axes.into_iter()).try_for_each(|mm| within(what, mm, -most..=most).map(drop))
}

/// Checks that the micrometres on each axis are less than a millimetre.
fn check_um(what: &'static str, axes: [u16; 3]) -> Result<(), OutOfLimits> {
    (axes.into_iter()).try_for_each(|um| within(what, um, 0..=999).map(drop))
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
    MultiCell { max_active_cells: u16 },
}

impl UniverseMode {
    /// A universe with up to `max_active_cells` active cells.
    pub fn multi_cell(max_active_cells: u16) -> Result<Self, OutOfLimits> {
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

    pub const fn max_active_cells(self) -> u16 {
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
    /// The group of the script's caller. A player without a group counts as a group of one.
    CallersGroup = 2,
}

impl TransitionRule {
    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Everybody),
            1 => Some(Self::CallersCell),
            2 => Some(Self::CallersGroup),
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

    /// How things fall in a new cell of this kind.
    pub const fn gravity(self) -> GravityField {
        match self {
            Self::Module | Self::Interior | Self::Transit => GravityField::NORMAL,
            Self::Space => GravityField::ZeroG,
        }
    }

    /// What fills a new cell of this kind.
    pub const fn medium(self) -> Medium {
        match self {
            Self::Module | Self::Interior | Self::Transit => Medium::Air,
            Self::Space => Medium::Vacuum,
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

/// Which way things fall in a cell, and how hard. The strengths are in
/// thousandths of the gravity of the KOTOR games.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GravityField {
    /// Nothing falls.
    ZeroG,
    /// Everything falls down the cell's Z axis.
    Uniform { thousandths: u16 },
    /// Everything falls to the cell's origin, as on a planet. `thousandths` is
    /// the strength at `radius_m` from it.
    Radial { thousandths: u16, radius_m: u32 },
    /// Everything falls away from the cell's X axis, as in a wheel that spins.
    /// `thousandths` is the strength at `radius_m` from the axis.
    Spin { thousandths: u16, radius_m: u32 },
}

impl GravityField {
    /// The gravity of the KOTOR games.
    pub const NORMAL: Self = Self::Uniform { thousandths: 1_000 };

    /// How things fall at `place`, in metres of the cell. `full` is the gravity
    /// of the KOTOR games in metres per second squared.
    pub fn pull(self, place: [f64; 3], full: f32) -> [f32; 3] {
        let strong = |thousandths: u16| f64::from(full) * f64::from(thousandths) / 1_000.0;
        let pull = match self {
            Self::ZeroG => return [0.0; 3],
            Self::Uniform { thousandths } => [0.0, 0.0, -strong(thousandths)],
            Self::Radial {
                thousandths,
                radius_m,
            } => {
                let radius = f64::from(radius_m.max(1));
                let far = place.iter().map(|part| part * part).sum::<f64>().sqrt();
                // Inside the planet the pull gets weaker towards the middle.
                let share = if far < radius {
                    1.0 / radius
                } else {
                    radius * radius / (far * far * far)
                };
                place.map(|part| -part * share * strong(thousandths))
            }
            Self::Spin { .. } => {
                let share = self.spin_squared(full);
                [0.0, place[1] * share, place[2] * share]
            }
        };
        pull.map(|part| part as f32)
    }

    /// The square of the speed at which a wheel with this gravity turns about the
    /// cell's X axis, in radians per second. It is 0 for every other gravity.
    pub fn spin_squared(self, full: f32) -> f64 {
        match self {
            Self::Spin {
                thousandths,
                radius_m,
            } => f64::from(full) * f64::from(thousandths) / 1_000.0 / f64::from(radius_m.max(1)),
            _ => 0.0,
        }
    }
}

impl Default for GravityField {
    fn default() -> Self {
        Self::NORMAL
    }
}

/// How a frame moves, as the people in it feel it. A frame has this only when a
/// project wants its people to feel something. The universe works it out after
/// each tick from what the craft does that the frame follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct FrameForces {
    /// How fast the origin of the frame gets faster, in millimetres per second
    /// squared along the frame's own axes.
    pub speeds_up: [i32; 3],
    /// How fast the frame turns about its own axes, in millionths of a radian
    /// per second.
    pub turns: [i32; 3],
}

impl FrameForces {
    /// `speeds_up` is in metres per second squared, and `turns` is in radians per
    /// second.
    pub fn of(speeds_up: [f64; 3], turns: [f64; 3]) -> Self {
        Self {
            speeds_up: speeds_up.map(|part| (part * 1e3).round() as i32),
            turns: turns.map(|part| (part * 1e6).round() as i32),
        }
    }

    /// Metres per second squared.
    pub fn acceleration(&self) -> [f64; 3] {
        self.speeds_up.map(|part| f64::from(part) / 1e3)
    }

    /// Radians per second.
    pub fn spin(&self) -> [f64; 3] {
        self.turns.map(|part| f64::from(part) / 1e6)
    }
}

/// What fills a cell. A craft can fly through one of them and not through
/// another. The numbers are saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum Medium {
    #[default]
    Air = 0,
    Vacuum = 1,
    Water = 2,
}

impl Medium {
    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Air),
            1 => Some(Self::Vacuum),
            2 => Some(Self::Water),
            _ => None,
        }
    }
}

/// How much of the sim runs for a place. The numbers are saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum Tier {
    /// Everything runs in every tick, as in every active cell.
    #[default]
    Full = 0,
    /// Nothing has this tier. Ships outside of the cells need no rows that move, because the
    /// timetable of the traffic says where they are at each moment (docs/STAR-SYSTEMS.md).
    Coarse = 1,
    /// Stocks, traffic and fleets change once a second.
    Abstract = 2,
    /// Nothing runs.
    Dormant = 3,
}

impl Tier {
    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Full),
            1 => Some(Self::Coarse),
            2 => Some(Self::Abstract),
            3 => Some(Self::Dormant),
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
    /// universe when it has no parent, in whole millimetres.
    pub origin_mm: [i64; 3],
    /// How many micrometres the origin is above `origin_mm` on each axis, from
    /// 0 to 999. A frame that follows a craft needs them. Without them, who
    /// walks through the airlock of a ship is moved by more than a millimetre.
    pub origin_um: [u16; 3],
    /// It turns a direction of this frame into one of the parent's.
    pub rot: DetQuat,
    pub motion: FrameMotion,
    pub gravity: GravityField,
    /// What the people in the frame feel of its movement. In a frame without it
    /// they feel nothing, however the frame moves.
    pub forces: Option<FrameForces>,
    pub medium: Medium,
    pub tier: Tier,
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
            origin_um: [0; 3],
            rot: DetQuat::IDENTITY,
            motion: FrameMotion::Fixed,
            gravity: CellKind::Module.gravity(),
            forces: None,
            medium: CellKind::Module.medium(),
            tier: Tier::Full,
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

    /// This frame as one of another kind, with the time rule, the gravity and
    /// the medium of that kind.
    #[must_use]
    pub const fn of_kind(mut self, kind: CellKind) -> Self {
        self.kind = kind;
        self.time = kind.time_rule();
        self.gravity = kind.gravity();
        self.medium = kind.medium();
        self
    }

    /// The frame itself, if its origin is within [`MAX_ORIGIN_MM`] and has less
    /// than a millimetre in `origin_um`.
    pub fn checked(self) -> Result<Self, OutOfLimits> {
        check_mm("the origin of a cell in mm", self.origin_mm, MAX_ORIGIN_MM)?;
        check_um("the micrometres of the origin of a cell", self.origin_um)?;
        Ok(self)
    }

    /// This frame with its origin at the craft position `at` in the frame of its
    /// parent, turned by `rot`. There is none when that is too far away.
    pub fn at_craft(mut self, at: CraftPos, rot: DetQuat) -> Option<Self> {
        self.put_origin(at.micrometres())?;
        self.rot = rot;
        Some(self)
    }

    /// This frame with `parent` as its parent. `way` leads from this frame to the
    /// parent's. There is none when that is too far away.
    pub fn child_of(mut self, parent: CellId, way: RigidXform) -> Option<Self> {
        self.put_origin(turned(way.to.inverse(), way.delta()))?;
        (self.parent, self.rot) = (Some(parent), way.rotation());
        Some(self)
    }

    /// Puts the origin at `at`, in micrometres of the parent's frame. The frame
    /// does not change when that is too far away.
    fn put_origin(&mut self, at: Micrometres) -> Option<()> {
        let (origin_mm, origin_um) = millimetres(at)?;
        let there = Self {
            origin_mm,
            origin_um,
            ..*self
        };
        *self = there.checked().ok()?;
        Some(())
    }

    /// Moves the origin by `steps` steps of `FRAME_STEP_MM` along the frame's
    /// own axes and returns the way from the old frame to the new one. The frame
    /// does not change when one of its numbers would no longer be within its
    /// limits.
    pub fn move_origin(&mut self, steps: [i32; 3]) -> Option<RigidXform> {
        let then = self.moved_steps;
        let mut moved = *self;
        for (all, step) in moved.moved_steps.iter_mut().zip(steps) {
            *all = all.checked_add(step)?;
        }
        let by = micrometres(steps.map(|step| i64::from(step) * FRAME_STEP_MM), [0; 3]);
        moved.shift_origin(moved.rot, by)?;
        moved.rebase_count = moved.rebase_count.wrapping_add(1);
        *self = moved;
        Some(self.since(then))
    }

    /// Moves the origin by `by`, which is measured along axes that `rot` turns
    /// into the parent's.
    fn shift_origin(&mut self, rot: DetQuat, by: Micrometres) -> Option<()> {
        let (at, by) = (micrometres(self.origin_mm, self.origin_um), turned(rot, by));
        self.put_origin(std::array::from_fn(|axis| at[axis] + by[axis]))
    }

    /// Keeps this frame where it is when the origin of its parent moves along
    /// `way`. It does not change when that is too far away.
    pub fn follow_parent(&mut self, way: RigidXform) -> Option<()> {
        self.shift_origin(DetQuat::IDENTITY, way.delta())
    }

    /// The way from this frame as it was when `moved_steps` was `then` to the
    /// frame as it is now.
    pub fn since(&self, then: [i32; 3]) -> RigidXform {
        RigidXform::by_mm(std::array::from_fn(|axis| {
            (i64::from(then[axis]) - i64::from(self.moved_steps[axis])) * FRAME_STEP_MM
        }))
    }

    /// The way from this frame to its parent's.
    pub fn way_to_parent(&self) -> RigidXform {
        RigidXform {
            delta_mm: self.origin_mm,
            delta_um: self.origin_um,
            from: self.rot,
            to: DetQuat::IDENTITY,
        }
    }
}

/// The way from the frame of one cell to that of another. It is the only place
/// where millimetres become sim units.
///
/// `from` turns a direction of the source frame and `to` one of the target frame
/// into the axes that `delta_mm` is measured on. Those belong to a frame that
/// both are in. So the way back has the same numbers, and nothing is rounded
/// when a way is turned round.
///
/// The sim keeps places as `f32`, so a place that goes to another frame and
/// back is rounded twice. It then differs by less than 0.05 mm while it is
/// within 1,664 m (65,536 units) of both origins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct RigidXform {
    /// The origin of the source frame, seen from that of the target frame, in
    /// whole millimetres.
    pub delta_mm: [i64; 3],
    /// How many micrometres it is above `delta_mm` on each axis, from 0 to 999.
    pub delta_um: [u16; 3],
    pub from: DetQuat,
    pub to: DetQuat,
}

impl RigidXform {
    pub const IDENTITY: Self = Self::by_mm([0; 3]);

    /// A way that moves everything by `delta_mm` and turns nothing.
    pub const fn by_mm(delta_mm: [i64; 3]) -> Self {
        Self {
            delta_mm,
            delta_um: [0; 3],
            from: DetQuat::IDENTITY,
            to: DetQuat::IDENTITY,
        }
    }

    fn of(delta: Micrometres, from: DetQuat, to: DetQuat) -> Option<Self> {
        let (delta_mm, delta_um) = millimetres(delta)?;
        Some(Self {
            delta_mm,
            delta_um,
            from,
            to,
        })
    }

    fn delta(self) -> Micrometres {
        micrometres(self.delta_mm, self.delta_um)
    }

    /// The way back.
    #[must_use]
    pub fn inverse(self) -> Self {
        // A number that has a way back does not leave the `i64`. The origins of
        // frames and the ways of portals are far within it.
        Self::of(self.delta().map(|um| -um), self.to, self.from).unwrap_or(Self::IDENTITY)
    }

    /// This way, and then the way `next`. There is none when it is too long for
    /// an `i64` in millimetres.
    pub fn then(self, next: Self) -> Option<Self> {
        // From the axes that this way is measured on to those of the next.
        let turn = match next.from == self.to {
            true => DetQuat::IDENTITY,
            false => next.from.after(self.to.inverse()),
        };
        let (first, more) = (turned(turn, self.delta()), next.delta());
        let sum = std::array::from_fn(|axis| first[axis] + more[axis]);
        Self::of(sum, turn.after(self.from), next.to)
    }

    pub fn encode(self, out: &mut Writer) {
        for mm in self.delta_mm {
            out.u64(mm as u64);
        }
        for um in self.delta_um {
            out.u16(um);
        }
        self.from.encode(out);
        self.to.encode(out);
    }

    pub fn decode(input: &mut ByteReader<'_>) -> Result<Self, DecodeError> {
        let mut delta_mm = [0; 3];
        for mm in &mut delta_mm {
            *mm = input.u64()? as i64;
        }
        let at = input.at();
        let mut delta_um = [0; 3];
        for um in &mut delta_um {
            *um = input.u16()?;
        }
        if delta_um.iter().any(|um| *um > 999) {
            return Err(input.invalid("micrometres of a way", at));
        }
        Ok(Self {
            delta_mm,
            delta_um,
            from: DetQuat::decode(input)?,
            to: DetQuat::decode(input)?,
        })
    }

    /// The rotation from the axes of the source frame to those of the target
    /// frame.
    pub fn rotation(self) -> DetQuat {
        if self.from == self.to {
            return DetQuat::IDENTITY;
        }
        self.to.inverse().after(self.from)
    }

    /// Whether the two frames have different axes, so that directions change
    /// between them.
    pub fn turns(self) -> bool {
        self.from != self.to
    }

    /// The step from the source frame to the target frame in sim units, on the
    /// axes that `delta_mm` is measured on.
    pub fn delta_units(self) -> [f64; 3] {
        self.delta_in_mm().map(|mm| mm * 5.0 / MM_PER_5_UNITS)
    }

    fn delta_in_mm(self) -> [f64; 3] {
        std::array::from_fn(|axis| {
            self.delta_mm[axis] as f64 + f64::from(self.delta_um[axis]) / 1_000.0
        })
    }

    /// A point in sim units.
    pub fn apply_units(self, at: [f32; 3]) -> [f32; 3] {
        self.moved(at, self.delta_units())
    }

    /// A height in sim units above the point `at` (`MotionState::takeoff_z`).
    /// `at` is where the point was in the source frame. Its own height does not
    /// count.
    pub fn apply_z_units(self, at: [f32; 3], z: f32) -> f32 {
        self.apply_units([at[0], at[1], z])[2]
    }

    /// A point in metres.
    pub fn apply_metres(self, at: [f32; 3]) -> [f32; 3] {
        self.moved(at, self.delta_in_mm().map(|mm| mm / 1000.0))
    }

    /// The place of a craft. There is none when it would be out of the reach of
    /// a cell. A way that turns nothing and moves by whole steps of a frame's
    /// origin is exact.
    pub fn apply_craft(self, at: CraftPos) -> Option<CraftPos> {
        if self.from == DetQuat::IDENTITY && self.to == DetQuat::IDENTITY {
            return at.moved_um(self.delta());
        }
        let (at, by) = (self.from.turn(at.metres()), self.delta_in_mm());
        let there = std::array::from_fn(|axis| at[axis] + by[axis] / 1_000.0);
        CraftPos::from_metres(self.to.inverse().turn(there))
    }

    /// A direction, a velocity or the way between two points. It has the same
    /// length and the same bits when the frames have the same axes.
    pub fn turn(self, direction: [f32; 3]) -> [f32; 3] {
        self.rotation().turn_f32(direction)
    }

    /// The smallest box around `corners`, which are the lowest and the highest
    /// corner of a box in sim units.
    pub fn enclose_units(self, corners: [[f32; 3]; 2]) -> [[f32; 3]; 2] {
        if !self.turns() {
            return corners.map(|corner| self.apply_units(corner));
        }
        let all = (0..8usize).map(|corner| {
            self.apply_units(std::array::from_fn(|axis| {
                corners[corner >> axis & 1][axis]
            }))
        });
        all.map(|at| [at; 2])
            .reduce(|[low, high], [at, _]| {
                [
                    std::array::from_fn(|axis| crate::math::fmin(low[axis], at[axis])),
                    std::array::from_fn(|axis| crate::math::fmax(high[axis], at[axis])),
                ]
            })
            .unwrap_or(corners)
    }

    /// Moves a place that is kept in sim units.
    pub fn move_units(self, at: &mut [f32; 3]) {
        *at = self.apply_units(*at);
    }

    /// Moves a place that is kept in metres.
    pub fn move_metres(self, at: &mut [f32; 3]) {
        *at = self.apply_metres(*at);
    }

    /// Turns a direction or a velocity that is kept.
    pub fn turn_kept(self, direction: &mut [f32; 3]) {
        *direction = self.turn(*direction);
    }

    fn moved(self, at: [f32; 3], by: [f64; 3]) -> [f32; 3] {
        let at = self.from.turn(at.map(f64::from));
        let there = std::array::from_fn(|axis| at[axis] + by[axis]);
        self.to.inverse().turn(there).map(|part| part as f32)
    }
}

/// A value that stores places of one cell's frame.
///
/// Every struct of the sim with such a place either implements this or is
/// listed in `data/rules/not-places.txt` with the reason why it does not.
pub trait Rebase {
    /// Moves every place in this value along `way`, which leads to the frame
    /// that it belongs to from now on. Directions and velocities turn with the
    /// axes of the two frames ([`RigidXform::turn`]). Distances stay.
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
            .then(frame_xform(frames, self.cell, cell)?)?;
        Some(way.apply_metres(self.at))
    }
}

/// How many frames can be above another one. The cell inside of a fighter that
/// stands in the hangar of a ship has three.
pub const MOST_FRAMES_ABOVE: usize = 4;

/// The frame of `cell`, then its parent's, and so on. It ends at the first
/// unknown cell, and after 16 frames, because parents can go in a circle.
pub fn frame_and_parents(
    frames: &BTreeMap<CellId, CellFrame>,
    cell: CellId,
) -> impl Iterator<Item = &CellFrame> {
    std::iter::successors(frames.get(&cell), |frame| frames.get(&frame.parent?)).take(16)
}

/// Whether a frame without a parent is above `cell`, or `cell` has none itself.
/// This is not so for an unknown cell or for one with 16 parents above it or
/// more, as in a circle.
fn has_root(frames: &BTreeMap<CellId, CellFrame>, cell: CellId) -> bool {
    frame_and_parents(frames, cell).any(|frame| frame.parent.is_none())
}

/// The way from the frame of `cell` to that of `top`, which is one of its
/// parents, or to the universe.
fn way_up(
    frames: &BTreeMap<CellId, CellFrame>,
    cell: CellId,
    top: Option<CellId>,
) -> Option<RigidXform> {
    (frame_and_parents(frames, cell).take_while(|frame| Some(frame.id) != top))
        .try_fold(RigidXform::IDENTITY, |way, frame| {
            way.then(frame.way_to_parent())
        })
}

/// Where the origin of `cell` is in the universe, in millimetres.
pub fn world_origin_mm(frames: &BTreeMap<CellId, CellFrame>, cell: CellId) -> Option<[i64; 3]> {
    has_root(frames, cell).then_some(())?;
    Some(way_up(frames, cell, None)?.delta_mm)
}

/// The way from the frame of `src` to that of `dst`. The sim and the client's
/// picture both call it, so they cannot disagree.
///
/// It leads over the nearest frame that both are in. The inside of a ship and
/// the ship's hull are thus compared where the ship is, and not at the far end
/// of the universe, where a rotation would be rounded much more.
pub fn frame_xform(
    frames: &BTreeMap<CellId, CellFrame>,
    src: CellId,
    dst: CellId,
) -> Option<RigidXform> {
    if src == dst {
        return Some(RigidXform::IDENTITY);
    }
    (has_root(frames, src) && has_root(frames, dst)).then_some(())?;
    let shared = (frame_and_parents(frames, src).map(|frame| frame.id))
        .find(|id| frame_and_parents(frames, dst).any(|frame| frame.id == *id));
    way_up(frames, src, shared)?.then(way_up(frames, dst, shared)?.inverse())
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

/// What tells how the places on the two sides of a portal lie to each other. The numbers are
/// saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum Joint {
    /// The frames of the two cells do. Both cells are where the portal is.
    #[default]
    Frames = 0,
    /// The portal itself does. One of its cells is at another place in the universe, such as an
    /// area of the game behind the port of a station. Both boxes are given along the axes of
    /// the same opening, and its X axis leads out of the cell that the box is in. So two ports
    /// of a station can lead into the same area.
    Opening = 1,
}

impl Joint {
    pub const fn from_u8(raw: u8) -> Option<Self> {
        match raw {
            0 => Some(Self::Frames),
            1 => Some(Self::Opening),
            _ => None,
        }
    }
}

/// The way from the axes of an opening, as somebody in one cell sees it, to its axes for
/// somebody in the other cell. Each of them looks out of the own cell along the X axis.
pub fn half_turn() -> RigidXform {
    RigidXform {
        from: DetQuat::about([0.0, 0.0, 1.0], 1.0, 0.0),
        ..RigidXform::IDENTITY
    }
}

/// A portal in a universe. Its boxes stay as they were given. Where each is now
/// stands beside them, so a box that moves often is never rounded more than
/// once.
#[derive(Debug, Clone, PartialEq)]
pub struct Portal {
    pub spec: PortalSpec,
    /// How the places on both sides lie to each other ([`Portal::way`]).
    pub joint: Joint,
    /// The way of the box in `cell_a` and of the one in `cell_b` to where they
    /// rest. A box in the hull of a ship rests in the frame of the ship's
    /// inside, and any other in the frame of its cell as it was at first. These
    /// ways do not change while the ship flies and turns, so they are saved, and
    /// a host tells them to its clients.
    pub rest: [RigidXform; 2],
    /// The way of the two boxes to where they are now in their cells. It follows
    /// from `rest` and the frames ([`Portal::ride`]).
    moved: [RigidXform; 2],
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
            joint: Joint::Frames,
            rest: [RigidXform::IDENTITY; 2],
            moved: [RigidXform::IDENTITY; 2],
        }
    }

    /// The way from the frame of `cell` to that of the cell on the other side, as somebody goes
    /// who walks through. It is none for a cell that the portal does not lead out of.
    ///
    /// Whatever goes through a portal, looks through it or measures through it has to ask this,
    /// and not the frames. A cell can be at another place in the universe than its opening.
    pub fn way(&self, frames: &BTreeMap<CellId, CellFrame>, cell: CellId) -> Option<RigidXform> {
        let other = self.other_side(cell)?;
        match self.joint {
            Joint::Frames => frame_xform(frames, cell, other),
            Joint::Opening => self.own_way(cell),
        }
    }

    /// The same way when the portal itself says it ([`Joint::Opening`]), and nothing when the
    /// frames do.
    pub fn own_way(&self, cell: CellId) -> Option<RigidXform> {
        self.way_through_opening(self.moved, cell)
    }

    /// The same for a portal that a host told ([`Portal::at_rest`]). The way leads between the
    /// two frames as they were before their origins ever moved.
    pub fn own_way_at_rest(&self, cell: CellId) -> Option<RigidXform> {
        self.way_through_opening(self.rest, cell)
    }

    fn way_through_opening(&self, [a, b]: [RigidXform; 2], cell: CellId) -> Option<RigidXform> {
        self.other_side(cell)
            .filter(|_| self.joint == Joint::Opening)?;
        let way = a.inverse().then(half_turn())?.then(b)?;
        Some(match cell == self.spec.cell_a {
            true => way,
            false => way.inverse(),
        })
    }

    /// The way from the axes in which the portal's box in `cell` was given to those of the cell.
    pub fn axes(&self, cell: CellId) -> Option<RigidXform> {
        Some(self.side(cell)?.moved)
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
        for way in self.rest {
            // From one end to the other, and as far again when the origin of
            // the cell itself was moved.
            let most = 4 * MAX_ORIGIN_MM;
            check_mm("the way of a portal in mm", way.delta_mm, most)?;
            check_um("the micrometres of the way of a portal", way.delta_um)?;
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

    /// Whether the two boxes are the same doorway, so that people on one side see and
    /// fight those on the other. A portal whose band has no depth leads to a door at
    /// another place, such as the ramp of a ship that is not in its inside.
    pub fn is_seamless(&self) -> bool {
        self.spec.band_half_depth_units > 0.0
    }

    /// Whether the portal leads into and out of `cell`.
    pub fn joins(&self, cell: CellId) -> bool {
        [self.spec.cell_a, self.spec.cell_b].contains(&cell)
    }

    /// The cell on the other side, for one of the portal's two cells.
    pub fn other_side(&self, cell: CellId) -> Option<CellId> {
        Some(self.side(cell)?.other)
    }

    /// The portal's box in `cell` is in the cell `to` from now on, because the
    /// ship with this portal in its hull has flown there.
    pub fn go_along(&mut self, cell: CellId, to: CellId) {
        for side in [&mut self.spec.cell_a, &mut self.spec.cell_b] {
            if *side == cell {
                *side = to;
            }
        }
    }

    /// The portal's box in `cell` stays where it is in the universe, and is in the
    /// cell `to` from now on. `way` leads from the frame of `cell` to that of
    /// `to`. There is no answer, and the portal is of no use any longer, when a
    /// number does not fit.
    pub fn hand_over(
        &mut self,
        (cell, to): (CellId, CellId),
        way: RigidXform,
        frames: &BTreeMap<CellId, CellFrame>,
    ) -> Option<()> {
        for (side, moved) in [self.spec.cell_a, self.spec.cell_b]
            .into_iter()
            .zip(&mut self.moved)
        {
            if side == cell {
                *moved = moved.then(way)?;
            }
        }
        self.go_along(cell, to);
        self.settle(frames)
    }

    /// Puts the two boxes where they belong in `frames`: a box in the hull of a
    /// ship at the ship, and any other where it was in the universe. Without an
    /// answer nothing changes. That is so when a number does not fit.
    pub fn ride(&mut self, frames: &BTreeMap<CellId, CellFrame>) -> Option<()> {
        let [a, b] = self.sides().map(|side| ridden(frames, side));
        let [rest_a, rest_b] = self.rest;
        self.moved = [rest_a.then(a)?, rest_b.then(b)?];
        Some(())
    }

    /// Lets the two boxes stay where they are now, and works out anew where they
    /// rest in `frames`. This is for a portal that was just added, for a ship
    /// that begins to move and for one that nothing moves any longer.
    pub fn settle(&mut self, frames: &BTreeMap<CellId, CellFrame>) -> Option<()> {
        let [a, b] = self.sides().map(|side| ridden(frames, side).inverse());
        let [now_a, now_b] = self.moved;
        self.rest = [now_a.then(a)?, now_b.then(b)?];
        self.ride(frames)
    }

    /// The portal as a host tells it to a client. It does not say where the
    /// boxes are now, because the client knows the frames. So the answer stays
    /// the same while a ship flies with the portal in its hull and while the
    /// origin of a cell moves. There is no answer when one of its two cells is
    /// unknown.
    pub fn at_rest(&self, frames: &BTreeMap<CellId, CellFrame>) -> Option<Self> {
        self.is_known(frames).then(|| Self {
            spec: self.spec.clone(),
            joint: self.joint,
            rest: self.rest,
            moved: [RigidXform::IDENTITY; 2],
        })
    }

    fn is_known(&self, frames: &BTreeMap<CellId, CellFrame>) -> bool {
        [self.spec.cell_a, self.spec.cell_b]
            .iter()
            .all(|cell| frames.contains_key(cell))
    }

    /// The portal that a host told with [`Portal::at_rest`], where it is in
    /// `frames`. There is no answer when one of its two cells is unknown, or
    /// when a number does not fit.
    pub fn placed(&self, frames: &BTreeMap<CellId, CellFrame>) -> Option<Self> {
        self.is_known(frames).then_some(())?;
        let mut placed = self.clone();
        placed.ride(frames)?;
        Some(placed)
    }

    /// For each box the cell that it is in and the cell on the other side.
    const fn sides(&self) -> [[CellId; 2]; 2] {
        let PortalSpec { cell_a, cell_b, .. } = self.spec;
        [[cell_a, cell_b], [cell_b, cell_a]]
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
    /// and whether the numbers on it grow on the way. It is an axis of the
    /// portal's box in `cell`, as the box was given. The way goes from the box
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
        let side = self.side(cell)?;
        let from = self.side(side.other)?;
        let way = (from.moved)
            .then(self.way(frames, side.other)?)?
            .then(side.moved.inverse())?;
        let entry = way.enclose_units([from.min, from.max]);
        let exit = [side.min, side.max];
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

/// The way of a portal's box from where it rests to its place in `cell`. The
/// portal leads to `other`. When `other` is the inside of a ship that is in
/// `cell`, the box moves and turns with the ship. Otherwise it moves with the
/// origin of `cell`.
fn ridden(frames: &BTreeMap<CellId, CellFrame>, [cell, other]: [CellId; 2]) -> RigidXform {
    let aboard = frames.get(&other).filter(|frame| {
        frame.parent == Some(cell) && matches!(frame.motion, FrameMotion::Anchored { .. })
    });
    match (aboard, frames.get(&cell)) {
        (Some(ship), _) => ship.way_to_parent(),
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
