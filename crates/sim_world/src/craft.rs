//! Crafts: vehicles, ships, stations and everything else that has seats, flies
//! or drives.
//!
//! A craft is an entity with one or more of these components. A riding creature
//! has only [`Seats`], because it walks by itself. A gun emplacement has seats
//! and [`CraftSystems`], but no [`CraftBody`]. What a vehicle is like stands in
//! its record, which the crates above look up by its [`InternId`].

use bevy_ecs::prelude::{Component, Resource};
use sim_core::craft::{MOST_STAT_EFFECTS, STAT_EFFECTS_OF_MOD, Stat};
use sim_core::quat::cross;
use sim_core::wire::{ByteReader, DecodeError, Writer};
use sim_core::{
    CellFrame, CellKind, CraftPos, DetQuat, FrameForces, GravityField, InternId, Medium,
    PartInstanceId, Rebase, RigidXform, SimId,
};

use crate::travel::{Charts, Travel};

/// How many seats a vehicle has at most.
pub const MAX_SEATS: usize = 64;

/// How many parts a craft has fitted at most.
pub const MAX_PARTS: usize = 128;

/// The most pips of power that the engines, the shields, the weapons or the systems
/// of a craft can have.
pub const MOST_PIPS: u8 = 8;

/// How many bytes a handling model has for itself on each craft.
pub const MODEL_BYTES: usize = 64;

/// How many shots of crafts fly in one cell at most. A gun that would fire one
/// more waits.
pub const MAX_SHOTS: usize = 4_096;

/// How many guided missiles fly in one cell at most. A launcher that would fire
/// one more waits.
pub const MAX_MISSILES: usize = 128;

/// How many crafts one cell has at most. A snapshot with more is damaged.
pub const MAX_CRAFTS: usize = 4_096;

/// How things fall in a cell and what it is filled with. The universe takes both
/// from the frame of the cell before each tick, so no snapshot has them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Resource)]
pub struct CellPhysics {
    pub gravity: GravityField,
    pub medium: Medium,
    pub forces: Option<FrameForces>,
    /// Whether only the characters nearest to a player act in every tick. It is so in open
    /// space and inside of ships.
    pub slows_people: bool,
}

impl CellPhysics {
    /// The physics of the cell with the frame `frame`.
    pub fn of(frame: &CellFrame) -> Self {
        Self {
            gravity: frame.gravity,
            medium: frame.medium,
            forces: frame.forces,
            slows_people: matches!(frame.kind, CellKind::Space | CellKind::Interior),
        }
    }

    /// Whether a thing floats here on its own. On a moon without air there is a vacuum too, but
    /// everything falls there.
    pub fn is_open_space(&self) -> bool {
        self.medium == Medium::Vacuum && self.gravity == GravityField::ZeroG
    }

    /// What pulls at a character besides `full`, the gravity of the KOTOR games, in metres
    /// per second squared. The character is at `place`, in metres of the cell, and it moves
    /// with `velocity` there. The pull that comes from the movement of the cell is at most
    /// `most`. There is none in a cell where characters walk and fall as in the games.
    ///
    /// Characters stand on a floor with their feet down the cell's Z axis. So they do not
    /// notice the gravity of a planet that the cell lies beside, nor that there is none in
    /// open space.
    pub fn pull_on_people(
        &self,
        (place, velocity): ([f64; 3], [f32; 3]),
        full: f32,
        most: f32,
    ) -> Option<[f32; 3]> {
        let own = match self.gravity {
            GravityField::NORMAL | GravityField::ZeroG | GravityField::Radial { .. } => None,
            GravityField::Uniform { .. } | GravityField::Spin { .. } => {
                let [x, y, z] = self.gravity.pull(place, full);
                Some([x, y, z + full])
            }
        };
        let Some(forces) = self.forces else {
            return own;
        };
        let mut spin = forces.spin();
        // A wheel turns as fast as its gravity needs, whatever the ship around it does. That
        // gravity is the part of the centrifugal force which is in `own`.
        let wheel = self.gravity.spin_squared(full);
        if wheel > 0.0 {
            spin[0] = wheel.sqrt();
        }
        let away = cross(spin, cross(spin, place));
        let aside = cross(spin, velocity.map(f64::from));
        let known = [0.0, wheel * place[1], wheel * place[2]];
        let speeds_up = forces.acceleration();
        let felt: [f64; 3] = std::array::from_fn(|axis| {
            -speeds_up[axis] - away[axis] - 2.0 * aside[axis] - known[axis]
        });
        let strong = felt.iter().map(|part| part * part).sum::<f64>().sqrt();
        let share = if strong > f64::from(most) {
            f64::from(most) / strong
        } else {
            1.0
        };
        let own = own.unwrap_or([0.0; 3]);
        Some(std::array::from_fn(|axis| {
            own[axis] + (felt[axis] * share) as f32
        }))
    }
}

/// A rigid body in the frame of its cell, or in that of the craft that it is
/// attached to.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RigidState {
    pub pos: CraftPos,
    /// It turns a direction of the body into one of the frame. The body looks
    /// along its X axis, its left is Y and its top is Z.
    pub rot: DetQuat,
    /// Metres per second, along the axes of the frame.
    pub vel: [f32; 3],
    /// Radians per second about the body's own axes.
    pub spin: [f32; 3],
}

impl RigidState {
    /// A body that stands still at `pos`.
    pub fn at(pos: CraftPos, rot: DetQuat) -> Self {
        Self {
            pos,
            rot,
            ..Self::default()
        }
    }

    /// How fast the point `at` of the body moves, in metres per second along the
    /// axes of the frame. `at` is in metres from the middle of the body, along
    /// the body's own axes.
    pub fn velocity_at(&self, at: [f32; 3]) -> [f32; 3] {
        if self.spin == [0.0; 3] {
            return self.vel;
        }
        let around = cross(self.spin.map(f64::from), at.map(f64::from));
        let around = self.rot.turn_f32(around.map(|part| part as f32));
        std::array::from_fn(|axis| self.vel[axis] + around[axis])
    }

    /// The point `at` of the body, in metres of the frame. `at` is measured like
    /// that of [`Self::velocity_at`].
    pub fn point(&self, at: [f32; 3]) -> [f64; 3] {
        let (middle, turned) = (self.pos.metres(), self.rot.turn(at.map(f64::from)));
        std::array::from_fn(|axis| middle[axis] + turned[axis])
    }

    /// The velocity of the place `at`, in metres of the frame, which moves with the body, and
    /// the body's spin about axes that are turned by `rot` in the frame.
    pub fn moving_at(&self, at: [f64; 3], rot: DetQuat) -> ([f32; 3], [f32; 3]) {
        let middle = self.pos.metres();
        let way = std::array::from_fn(|axis| at[axis] - middle[axis]);
        let into = self.rot.inverse();
        let velocity = self.velocity_at(into.turn(way).map(|part| part as f32));
        let spin = rot.inverse().turn_f32(self.rot.turn_f32(self.spin));
        (velocity, spin)
    }

    /// Whether the body has a place in the frame that `way` leads to.
    pub fn reaches(&self, way: RigidXform) -> bool {
        way.apply_craft(self.pos).is_some()
    }

    /// The body on its way to where it is as `to`. A `share` of 0 is this one and
    /// one of 1 is `to`. The speeds are those of `to`, because a body gets its new
    /// speed before it moves.
    pub fn between(&self, to: &Self, share: f64) -> Self {
        if share >= 1.0 {
            return *to;
        }
        let way = to.pos.minus(self.pos).map(|part| f64::from(part) * share);
        Self {
            pos: self.pos.past(way).unwrap_or(self.pos),
            rot: self.rot.towards(to.rot, share),
            ..*to
        }
    }

    /// The body `local`, which is seen from this one, as the frame of this one
    /// sees it. None when it would be out of the reach of the frame.
    pub fn carry(&self, local: &Self) -> Option<Self> {
        let at = local.pos.metres_f32();
        let own = self.rot.turn_f32(local.vel);
        let around = self.velocity_at(at);
        let spin = local.rot.inverse().turn_f32(self.spin);
        Some(Self {
            pos: self.pos.past(self.rot.turn(local.pos.metres()))?,
            rot: self.rot.after(local.rot),
            vel: std::array::from_fn(|axis| around[axis] + own[axis]),
            spin: std::array::from_fn(|axis| spin[axis] + local.spin[axis]),
        })
    }

    fn encode(&self, out: &mut Writer) {
        self.pos.encode(out);
        self.rot.encode(out);
        for value in self.vel.iter().chain(&self.spin) {
            out.f32(*value);
        }
    }

    fn decode(input: &mut ByteReader<'_>) -> Result<Self, DecodeError> {
        let (pos, rot) = (CraftPos::decode(input)?, DetQuat::decode(input)?);
        let at = input.at();
        let mut read = || Ok([input.f32()?, input.f32()?, input.f32()?]);
        let (vel, spin) = (read()?, read()?);
        if !vel.iter().chain(&spin).all(|value: &f32| value.is_finite()) {
            return Err(input.invalid("speed of a craft", at));
        }
        Ok(Self {
            pos,
            rot,
            vel,
            spin,
        })
    }
}

/// The body stays where it is and as it is turned when it would be out of the
/// reach of the new frame. Whoever moves a craft asks [`CraftBody::reaches`]
/// first.
impl Rebase for RigidState {
    fn rebase(&mut self, way: RigidXform) {
        let Some(pos) = way.apply_craft(self.pos) else {
            return;
        };
        self.pos = pos;
        if way.turns() {
            self.rot = way.rotation().after(self.rot);
            way.turn_kept(&mut self.vel);
        }
    }
}

/// What one seat asks of its craft in one tick. A player's keys and an AI pilot
/// both end up here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ControlFrame {
    /// Forward, right and up, from -127 to 127.
    pub translate: [i8; 3],
    /// The throttle lever, from 0 to 255.
    pub throttle: u8,
    /// The rates of pitch, yaw and roll, from -32,767 to 32,767. The nose goes
    /// up, to the left and over the right wing when they are positive.
    pub rotate: [i16; 3],
    /// Where the seat looks or aims, pitch and yaw. A full turn has 65,536
    /// steps.
    pub look: [i16; 2],
    /// Bits of [`vehicle_buttons`].
    pub buttons: u16,
}

/// The bits of [`ControlFrame::buttons`]. They are also bits 0 to 15 of
/// `Command::extra` while a character sits in a seat.
pub mod vehicle_buttons {
    pub const BOOST: u16 = 1 << 0;
    pub const BRAKE: u16 = 1 << 1;
    /// Flies without the flight assist while it is held.
    pub const ASSIST_OFF: u16 = 1 << 2;
    pub const COUNTERMEASURES: u16 = 1 << 3;
    /// Locks the missiles on the craft that is closest to where the launcher points, also when it
    /// is no enemy. It works once for each time it goes down.
    pub const TARGET_LOCK: u16 = 1 << 4;
    /// Locks the missiles on another craft in front of the launcher. It works once for each time it
    /// goes down.
    pub const NEXT_TARGET: u16 = 1 << 5;
    /// Puts the landing gear out while it is held. The ship then floats over the ground
    /// or the deck below it, and it can touch down there.
    pub const LANDING_GEAR: u16 = 1 << 6;
    pub const SPECIAL: u16 = 1 << 7;
    /// Four presets for the power, bits 8 to 11.
    pub const POWER: [u16; 4] = [1 << 8, 1 << 9, 1 << 10, 1 << 11];
    pub const JUMP: u16 = 1 << 12;
    /// Docks at the nearest port, or leaves the port. In [`ControlFrame`] it is
    /// set only in the tick in which the key went down.
    pub const DOCK: u16 = 1 << 13;
    /// Leaves the ship in an escape pod. It works on foot inside of a ship too, near a
    /// pod.
    pub const EJECT: u16 = 1 << 14;
    /// Uses the nearest object in space, such as a cargo capsule, or the one that the missiles
    /// are being locked on. It works once for each time it goes down.
    pub const USE_OBJECT: u16 = 1 << 15;
}

impl ControlFrame {
    /// Whether the pilot wants to fly away from where the craft stands.
    pub const fn takes_off(&self) -> bool {
        self.translate[0] != 0
            || self.translate[2] > 0
            || self.buttons & vehicle_buttons::BOOST != 0
    }

    fn encode(&self, out: &mut Writer) {
        for value in self.translate {
            out.u8(value as u8);
        }
        out.u8(self.throttle);
        for value in self.rotate.iter().chain(&self.look) {
            out.u16(*value as u16);
        }
        out.u16(self.buttons);
    }

    fn decode(input: &mut ByteReader<'_>) -> Result<Self, DecodeError> {
        let translate = [input.u8()?, input.u8()?, input.u8()?].map(|value| value as i8);
        let throttle = input.u8()?;
        let rotate = [input.u16()?, input.u16()?, input.u16()?].map(|value| value as i16);
        let look = [input.u16()?, input.u16()?].map(|value| value as i16);
        Ok(Self {
            translate,
            throttle,
            rotate,
            look,
            buttons: input.u16()?,
        })
    }
}

/// What a craft touches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Contact {
    #[default]
    Free,
    /// The ground of its cell carries it.
    Ground,
    /// It stands on the deck of another craft.
    TouchedDown(SimId),
    /// It is held at a dock port of another craft.
    Docked(SimId, u8),
}

impl Contact {
    /// The craft that carries or holds this one.
    pub const fn craft(self) -> Option<SimId> {
        match self {
            Self::Free | Self::Ground => None,
            Self::TouchedDown(craft) | Self::Docked(craft, _) => Some(craft),
        }
    }

    fn encode(self, out: &mut Writer) {
        match self {
            Self::Free => out.u8(0),
            Self::Ground => out.u8(1),
            Self::TouchedDown(craft) => {
                out.u8(2);
                out.u32(craft.0);
            }
            Self::Docked(craft, port) => {
                out.u8(3);
                out.u32(craft.0);
                out.u8(port);
            }
        }
    }

    fn decode(input: &mut ByteReader<'_>) -> Result<Self, DecodeError> {
        let at = input.at();
        Ok(match input.u8()? {
            0 => Self::Free,
            1 => Self::Ground,
            2 => Self::TouchedDown(SimId(input.u32()?)),
            3 => Self::Docked(SimId(input.u32()?), input.u8()?),
            _ => return Err(input.invalid("contact of a craft", at)),
        })
    }
}

/// The body of a craft that moves or that stands in space.
#[derive(Debug, Clone, Copy, PartialEq, Component)]
pub struct CraftBody {
    /// The vehicle's record.
    pub class: InternId,
    /// The record of its handling in the medium that it is in. None stands for a
    /// craft that nothing moves, such as a station.
    pub tuning: InternId,
    pub body: RigidState,
    pub control: ControlFrame,
    pub contact: Contact,
    /// What the handling model keeps from one tick to the next.
    pub model: [u8; MODEL_BYTES],
    /// The way from the frame in which the craft joined the path that it follows to the frame of
    /// its cell. The places of the path are in the first of them, also when the craft has gone to
    /// another cell. None for a craft that follows no path.
    pub rails: Option<RigidXform>,
}

impl CraftBody {
    /// A craft of `class` that stands still at `body`.
    pub const fn new(class: InternId, tuning: InternId, body: RigidState) -> Self {
        Self {
            class,
            tuning,
            body,
            control: ControlFrame {
                translate: [0; 3],
                throttle: 0,
                rotate: [0; 3],
                look: [0; 2],
                buttons: 0,
            },
            contact: Contact::Free,
            model: [0; MODEL_BYTES],
            rails: None,
        }
    }

    /// Whether the craft has a place in the frame that `way` leads to.
    pub fn reaches(&self, way: RigidXform) -> bool {
        self.body.reaches(way)
    }

    fn encode(&self, out: &mut Writer) {
        self.class.encode(out);
        self.tuning.encode(out);
        self.body.encode(out);
        self.control.encode(out);
        self.contact.encode(out);
        out.bytes(&self.model);
        out.u8(u8::from(self.rails.is_some()));
        if let Some(way) = self.rails {
            way.encode(out);
        }
    }

    fn decode(input: &mut ByteReader<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            class: InternId::decode(input)?,
            tuning: InternId::decode(input)?,
            body: RigidState::decode(input)?,
            control: ControlFrame::decode(input)?,
            contact: Contact::decode(input)?,
            model: input.array()?,
            rails: match input.u8()? {
                0 => None,
                _ => Some(RigidXform::decode(input)?),
            },
        })
    }
}

impl Rebase for CraftBody {
    fn rebase(&mut self, way: RigidXform) {
        self.body.rebase(way);
        self.rails = self.rails.and_then(|had| had.then(way));
    }
}

/// The bits of [`SeatState::fires`].
pub mod triggers {
    /// The first group of guns of the seat.
    pub const FIRST: u8 = 1 << 0;
    /// The second group of guns of the seat.
    pub const SECOND: u8 = 1 << 1;
    /// The seat wants to lock its missiles on the target that is closest to where the launcher
    /// points. It is set only in the tick in which the key went down.
    pub const LOCK: u8 = 1 << 2;
    /// How many groups of guns a seat has a button for.
    pub const GROUPS: usize = 2;
    /// The engines, the shields, the weapons and the systems get power before the
    /// others, or no longer do. Each is set only in the tick in which its key went
    /// down.
    pub const POWER: [u8; 4] = [1 << 3, 1 << 4, 1 << 5, 1 << 6];
    /// The seat wants to lock its missiles on another target. It is set only in
    /// the tick in which the key went down.
    pub const NEXT: u8 = 1 << 7;
}

/// Whether a player plays the character in a seat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Presence {
    /// No player has played it since it sat down.
    #[default]
    Never,
    Here,
    /// The player lost the connection so many milliseconds ago.
    Away(u32),
}

impl Presence {
    fn encode(self, out: &mut Writer) {
        out.u32(match self {
            Self::Never => 0,
            Self::Here => 1,
            Self::Away(for_ms) => for_ms.saturating_add(2),
        });
    }

    fn decode(input: &mut ByteReader<'_>) -> Result<Self, DecodeError> {
        Ok(match input.u32()? {
            0 => Self::Never,
            1 => Self::Here,
            more => Self::Away(more - 2),
        })
    }
}

/// One seat of a vehicle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SeatState {
    pub occupant: Option<SimId>,
    /// Where the turrets of the seat point, up and to the left from the front of the
    /// vehicle. A full turn has 65,536 steps.
    pub aim: [i16; 2],
    /// Which of its guns the seat fires now, as bits of [`triggers`].
    pub fires: u8,
    /// The craft that the missiles of the seat are being locked on.
    pub lock: Option<SimId>,
    /// For how long that has been going on. The record of the missile says how
    /// long it takes.
    pub lock_ms: u16,
    /// The hardpoint of that craft that the player aims at. Without one it is the whole craft.
    pub part: Option<InternId>,
    /// How long the animation of entering or leaving still takes. The seat controls nothing
    /// until then.
    pub busy_ms: u16,
    /// The character gets out, to the exit with this number. It leaves the seat when `busy_ms`
    /// is over.
    pub leaving: Option<u8>,
    /// The craft that the AI gunner of the seat fires at.
    pub prey: Option<SimId>,
    /// How far this gunner aims past it, to the left and up.
    pub error: [i16; 2],
    pub player: Presence,
    /// How good the crew member without a body is, when a mod or a script said so. Otherwise the
    /// record of the seat says it.
    pub crew_skill: Option<u8>,
    /// Whether the seat is locked, when a mod or a script said so. Otherwise the record of the
    /// seat says it.
    pub shut: Option<bool>,
    /// The record of the gunner who fires the guns of the seat, when a mod or a script said so.
    /// Otherwise the record of the seat says it.
    pub gunner: Option<InternId>,
}

/// The bit beside the lock of a seat that says that the record of a gunner follows. Seats from
/// before there was one do not have it.
const HAS_GUNNER: u8 = 1 << 2;

/// The bit in the same place that says that the hardpoint follows that the player aims at.
const HAS_PART: u8 = 1 << 3;

impl SeatState {
    /// Whether the character in the seat gets in or out, so that the seat controls nothing.
    pub const fn is_busy(&self) -> bool {
        self.busy_ms > 0
    }

    /// Puts `who` into the seat, or empties it. Getting in takes `busy_ms`.
    pub fn seat(&mut self, who: Option<SimId>, busy_ms: u16) {
        self.occupant = who;
        self.busy_ms = busy_ms;
        self.leaving = None;
        self.player = Presence::Never;
    }
}

/// The seats of a vehicle or of a riding creature, in the order of its record.
#[derive(Debug, Clone, PartialEq, Eq, Default, Component)]
pub struct Seats(pub Vec<SeatState>);

impl Seats {
    /// The seat that `character` sits in.
    pub fn of(&self, character: SimId) -> Option<u8> {
        (self.0.iter())
            .position(|seat| seat.occupant == Some(character))
            .and_then(|seat| u8::try_from(seat).ok())
    }

    fn encode(&self, out: &mut Writer) {
        out.u8(self.0.len().min(MAX_SEATS) as u8);
        for seat in self.0.iter().take(MAX_SEATS) {
            encode_id(seat.occupant, out);
            for value in seat.aim {
                out.u16(value as u16);
            }
            out.u8(seat.fires);
            encode_id(seat.lock, out);
            out.u16(seat.lock_ms);
            out.u16(seat.busy_ms);
            // 0 stands for a character that stays.
            out.u16(seat.leaving.map_or(0, |exit| u16::from(exit) + 1));
            encode_id(seat.prey, out);
            for value in seat.error {
                out.u16(value as u16);
            }
            seat.player.encode(out);
            // 0 stands for what the record says.
            out.u16(seat.crew_skill.map_or(0, |skill| u16::from(skill) + 1));
            let shut = seat.shut.map_or(0, |is_shut| 1 + u8::from(is_shut));
            let gunner = seat.gunner.map_or(0, |_| HAS_GUNNER);
            let part = seat.part.map_or(0, |_| HAS_PART);
            out.u8(shut | gunner | part);
            if let Some(gunner) = seat.gunner {
                gunner.encode(out);
            }
            if let Some(part) = seat.part {
                part.encode(out);
            }
        }
    }

    fn decode(input: &mut ByteReader<'_>) -> Result<Self, DecodeError> {
        let at = input.at();
        let count = usize::from(input.u8()?);
        if count > MAX_SEATS {
            return Err(input.invalid("number of seats", at));
        }
        let mut seats = Vec::with_capacity(count);
        for _ in 0..count {
            let mut seat = SeatState {
                occupant: decode_id(input)?,
                aim: [input.u16()? as i16, input.u16()? as i16],
                fires: input.u8()?,
                lock: decode_id(input)?,
                lock_ms: input.u16()?,
                part: None,
                busy_ms: input.u16()?,
                leaving: byte_or_none(input, "exit of a seat")?,
                prey: decode_id(input)?,
                error: [input.u16()? as i16, input.u16()? as i16],
                player: Presence::decode(input)?,
                crew_skill: byte_or_none(input, "skill of a crew")?,
                shut: None,
                gunner: None,
            };
            let at = input.at();
            let more = input.u8()?;
            seat.shut = match more & !(HAS_GUNNER | HAS_PART) {
                0 => None,
                1 => Some(false),
                2 => Some(true),
                _ => return Err(input.invalid("lock of a seat", at)),
            };
            if more & HAS_GUNNER != 0 {
                seat.gunner = Some(InternId::decode(input)?);
            }
            if more & HAS_PART != 0 {
                seat.part = Some(InternId::decode(input)?);
            }
            seats.push(seat);
        }
        Ok(Self(seats))
    }
}

/// A number that is one too large, or 0 when there is none. `what` is its name in an error.
fn byte_or_none(input: &mut ByteReader<'_>, what: &'static str) -> Result<Option<u8>, DecodeError> {
    let at = input.at();
    let Some(number) = input.u16()?.checked_sub(1) else {
        return Ok(None);
    };
    let number = u8::try_from(number).map_err(|_| input.invalid(what, at))?;
    Ok(Some(number))
}

/// How an entity rides in the frame of another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttachSlot {
    /// It sits in this seat.
    Seat(u8),
    /// It is held by this dock port of its own. [`Contact::Docked`] has the port
    /// of the other craft.
    Dock(u8),
    /// The same, but the other craft holds it by force. Only that craft can let it go.
    Held(u8),
    /// It stands inside.
    Interior,
    /// It has touched down on the outside of the other craft ([`Contact::TouchedDown`]).
    Deck,
    /// It has this seat from a distance and stays where it stands. The craft does not take it
    /// along.
    Remote(u8),
}

impl AttachSlot {
    /// The dock port of its own that holds a craft.
    pub const fn port(self) -> Option<u8> {
        match self {
            Self::Dock(port) | Self::Held(port) => Some(port),
            Self::Seat(_) | Self::Interior | Self::Deck | Self::Remote(_) => None,
        }
    }

    /// The seat that it has, in the craft or from a distance.
    pub const fn seat(self) -> Option<u8> {
        match self {
            Self::Seat(seat) | Self::Remote(seat) => Some(seat),
            Self::Dock(_) | Self::Held(_) | Self::Interior | Self::Deck => None,
        }
    }
}

/// An entity that rides in the frame of another entity.
#[derive(Debug, Clone, Copy, PartialEq, Component)]
pub struct Attached {
    pub parent: SimId,
    pub slot: AttachSlot,
    /// Where it is, seen from the parent.
    pub local: RigidState,
}

impl Attached {
    fn encode(&self, out: &mut Writer) {
        out.u32(self.parent.0);
        let (tag, number) = match self.slot {
            AttachSlot::Seat(seat) => (0, seat),
            AttachSlot::Dock(port) => (1, port),
            AttachSlot::Interior => (2, 0),
            AttachSlot::Held(port) => (3, port),
            AttachSlot::Deck => (4, 0),
            AttachSlot::Remote(seat) => (5, seat),
        };
        out.u8(tag);
        out.u8(number);
        self.local.encode(out);
    }

    fn decode(input: &mut ByteReader<'_>) -> Result<Self, DecodeError> {
        let parent = SimId(input.u32()?);
        let at = input.at();
        let slot = match (input.u8()?, input.u8()?) {
            (0, seat) => AttachSlot::Seat(seat),
            (1, port) => AttachSlot::Dock(port),
            (3, port) => AttachSlot::Held(port),
            (2, 0) => AttachSlot::Interior,
            (4, 0) => AttachSlot::Deck,
            (5, seat) => AttachSlot::Remote(seat),
            _ => return Err(input.invalid("slot of an attached entity", at)),
        };
        Ok(Self {
            parent,
            slot,
            local: RigidState::decode(input)?,
        })
    }
}

/// The tow line of a craft holds another craft.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Component)]
pub struct Tow {
    /// The craft at the end of the line.
    pub craft: SimId,
}

impl Tow {
    fn encode(self, out: &mut Writer) {
        out.u32(self.craft.0);
    }

    fn decode(input: &mut ByteReader<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            craft: SimId(input.u32()?),
        })
    }
}

/// A part in a hardpoint of a craft.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FittedPart {
    /// The number of this one part, which it keeps for good. A mod keeps its own
    /// data about the part under it.
    pub instance: PartInstanceId,
    /// The name of the hardpoint in the vehicle's record.
    pub hardpoint: InternId,
    /// The part's record.
    pub part: InternId,
    /// How whole it is, in thousandths.
    pub integrity: u16,
    /// Its heat, in thousandths of what it can take.
    pub heat: u16,
    /// How long until its effect or its gun is ready again. While an effect lasts,
    /// the rest of its time is part of this number.
    pub wait_ms: u16,
    /// Whether it is switched on.
    pub on: bool,
    /// It got too hot and does not work until it has cooled down.
    pub hot: bool,
}

/// A change of a number of a craft that a mod asked for. Its time is over at a moment of the
/// simulation's clock, so nothing about it changes from tick to tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct StatEffect {
    /// The mod's id.
    pub of: InternId,
    /// The mod's own number for the effect.
    pub key: u32,
    pub stat: Stat,
    /// By how many thousandths the number is higher.
    pub by: i16,
    pub until_ms: u64,
}

impl StatEffect {
    /// Whether `other` takes the place of this one.
    fn is_same(&self, other: &Self) -> bool {
        (self.of, self.key, self.stat) == (other.of, other.key, other.stat)
    }
}

/// The parts of a craft and the state of its power, shields and hull.
#[derive(Debug, Clone, PartialEq, Eq, Default, Component)]
pub struct CraftSystems {
    /// In the order of their hardpoints in the record.
    pub parts: Vec<FittedPart>,
    /// How much of the power goes to the engines, the shields, the weapons and the
    /// systems, from 0 to [`MOST_PIPS`] each.
    pub pips: [u8; 4],
    /// The hull's points that are left.
    pub hull: i32,
    /// The points of each shield. A fighter has a front and a rear one, and a
    /// capital ship has four.
    pub shields: [i32; 4],
    /// How long each shield still waits after a hit until it charges.
    pub shield_wait_ms: [u16; 4],
    /// For how long nobody has needed the craft any more, because it is out of action or
    /// empty. It counts only for a craft that breaks up after some time.
    pub spent_ms: u32,
    /// The craft whose shot put it out of action last.
    pub felled_by: Option<SimId>,
    /// How many of its crew without a body have left it in escape pods since it was put out
    /// of action.
    pub crew_gone: u8,
    /// What mods change about its numbers, sorted.
    pub effects: Vec<StatEffect>,
}

impl CraftSystems {
    /// The value of [`Self::spent_ms`] of a craft that was a wreck already when it came into
    /// its cell. Such a craft does not break up.
    pub const OLD_WRECK: u32 = u32::MAX;

    /// How many times as large as usual the mods make a number of the craft. The effects of all
    /// of them add up.
    pub fn times(&self, stat: Stat) -> f32 {
        // Without any mass a craft would speed up without end.
        const LEAST: i32 = 100;
        const MOST: i32 = 10_000;
        if self.effects.is_empty() {
            return 1.0;
        }
        let effects = self.effects.iter().filter(|own| own.stat.covers(stat));
        let by: i32 = effects.map(|own| i32::from(own.by)).sum();
        let least = match stat {
            Stat::Mass | Stat::JumpTime => LEAST,
            _ => 0,
        };
        (1_000 + by).clamp(least, MOST) as f32 / 1_000.0
    }

    /// Puts `effect` in the place of the one that the mod had with the same key and number. An
    /// effect that changes nothing only ends that one. It is false when the craft has too many
    /// effects. Each mod can always have [`STAT_EFFECTS_OF_MOD`] of them. A mod with fewer pushes
    /// out one of the mod with the most.
    pub fn tune(&mut self, effect: StatEffect) -> bool {
        self.effects.retain(|own| !own.is_same(&effect));
        if effect.by == 0 {
            return true;
        }
        if self.effects.len() >= MOST_STAT_EFFECTS {
            let count = |of: InternId| self.effects.iter().filter(|own| own.of == of).count();
            let most = (self.effects.iter().map(|own| own.of))
                .max_by_key(|of| (count(*of), *of))
                .filter(|of| count(*of) > STAT_EFFECTS_OF_MOD);
            let Some(most) = most.filter(|_| count(effect.of) < STAT_EFFECTS_OF_MOD) else {
                return false;
            };
            // The list is sorted, so this is the one with the highest key.
            if let Some(at) = self.effects.iter().rposition(|own| own.of == most) {
                self.effects.remove(at);
            }
        }
        let at = self.effects.partition_point(|own| *own < effect);
        self.effects.insert(at, effect);
        true
    }

    /// Ends the effects whose time is over. Returns whether there were any.
    pub fn end_effects(&mut self, now_ms: u64) -> bool {
        let before = self.effects.len();
        self.effects.retain(|own| own.until_ms > now_ms);
        self.effects.len() != before
    }

    fn encode(&self, out: &mut Writer) {
        out.u8(self.parts.len().min(MAX_PARTS) as u8);
        for part in self.parts.iter().take(MAX_PARTS) {
            out.u64(part.instance.0);
            part.hardpoint.encode(out);
            part.part.encode(out);
            for value in [part.integrity, part.heat, part.wait_ms] {
                out.u16(value);
            }
            out.u8(u8::from(part.on) | u8::from(part.hot) << 1);
        }
        for pips in self.pips {
            out.u8(pips);
        }
        for points in [self.hull].iter().chain(&self.shields) {
            out.u32(*points as u32);
        }
        for wait_ms in self.shield_wait_ms {
            out.u16(wait_ms);
        }
        out.u32(self.spent_ms);
        // An object that does not exist has the highest number.
        out.u32(self.felled_by.map_or(u32::MAX, |id| id.0));
        out.u8(self.crew_gone);
        out.u8(self.effects.len().min(MOST_STAT_EFFECTS) as u8);
        for effect in self.effects.iter().take(MOST_STAT_EFFECTS) {
            effect.of.encode(out);
            out.u32(effect.key);
            out.u8(effect.stat as u8);
            out.u16(effect.by as u16);
            out.u64(effect.until_ms);
        }
    }

    fn decode_effects(input: &mut ByteReader<'_>) -> Result<Vec<StatEffect>, DecodeError> {
        let at = input.at();
        let count = usize::from(input.u8()?);
        if count > MOST_STAT_EFFECTS {
            return Err(input.invalid("number of effects", at));
        }
        let mut effects = Vec::with_capacity(count);
        for _ in 0..count {
            let (of, key) = (InternId::decode(input)?, input.u32()?);
            let at = input.at();
            let stat = Stat::of(u32::from(input.u8()?));
            effects.push(StatEffect {
                of,
                key,
                stat: stat.ok_or_else(|| input.invalid("number of a craft", at))?,
                by: input.u16()? as i16,
                until_ms: input.u64()?,
            });
        }
        if !effects.is_sorted() {
            return Err(input.invalid("order of effects", at));
        }
        Ok(effects)
    }

    fn decode(input: &mut ByteReader<'_>) -> Result<Self, DecodeError> {
        let at = input.at();
        let count = usize::from(input.u8()?);
        if count > MAX_PARTS {
            return Err(input.invalid("number of parts", at));
        }
        let mut parts = Vec::with_capacity(count);
        for _ in 0..count {
            let (instance, hardpoint, part) = (
                PartInstanceId(input.u64()?),
                InternId::decode(input)?,
                InternId::decode(input)?,
            );
            let (integrity, heat, wait_ms) = (input.u16()?, input.u16()?, input.u16()?);
            let at = input.at();
            let flags = input.u8()?;
            if flags > 3 {
                return Err(input.invalid("state of a part", at));
            }
            parts.push(FittedPart {
                instance,
                hardpoint,
                part,
                integrity,
                heat,
                wait_ms,
                on: flags & 1 != 0,
                hot: flags & 2 != 0,
            });
        }
        let at = input.at();
        let pips: [u8; 4] = input.array()?;
        if pips.iter().any(|pips| *pips > MOST_PIPS) {
            return Err(input.invalid("power of a craft", at));
        }
        let hull = input.u32()? as i32;
        let shields = [input.u32()?, input.u32()?, input.u32()?, input.u32()?];
        Ok(Self {
            parts,
            pips,
            hull,
            shields: shields.map(|points| points as i32),
            shield_wait_ms: [input.u16()?, input.u16()?, input.u16()?, input.u16()?],
            spent_ms: input.u32()?,
            felled_by: Some(input.u32()?).filter(|id| *id != u32::MAX).map(SimId),
            crew_gone: input.u8()?,
            effects: Self::decode_effects(input)?,
        })
    }
}

/// What changes a craft besides its parts and its damage: who flies it, and what it carries.
/// Only the authority knows both. A client finds the numbers in the snapshot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Load {
    /// How many times as fast as usual the craft turns, because of its pilot.
    pub crew: f32,
    /// How heavy its cargo is.
    pub cargo_kg: f32,
}

impl Default for Load {
    fn default() -> Self {
        Self {
            crew: 1.0,
            cargo_kg: 0.0,
        }
    }
}

/// What a craft can do now, with its parts, its crew and its damage. The
/// authority works it out, and every client gets it, so a client that predicts
/// its own craft has the same numbers.
#[derive(Debug, Clone, Copy, PartialEq, Component)]
pub struct CraftStats {
    pub mass_kg: f32,
    /// How fast it speeds up forward, back, left, right, up and down, in m/s².
    pub thrust: [f32; 6],
    /// How fast it pitches, yaws and rolls at most, in radians per second.
    pub turn: [f32; 3],
    /// How fast the engines turn the nose up and to the left by themselves at full
    /// thrust, in radians per second. They do that when the engines on one side do
    /// less work than those on the other. It is zero while all engines work alike.
    pub pull: [f32; 2],
    /// Metres per second.
    pub top_speed: f32,
    pub boost_speed: f32,
    /// The part of all this that comes from the crew and the cargo.
    pub load: Load,
}

impl CraftStats {
    const NUMBERS: usize = 16;

    fn numbers(&self) -> [f32; Self::NUMBERS] {
        let [forward, back, left, right, up, down] = self.thrust;
        let [pitch, yaw, roll] = self.turn;
        let [pulls_up, pulls_left] = self.pull;
        [
            self.mass_kg,
            forward,
            back,
            left,
            right,
            up,
            down,
            pitch,
            yaw,
            roll,
            pulls_up,
            pulls_left,
            self.top_speed,
            self.boost_speed,
            self.load.crew,
            self.load.cargo_kg,
        ]
    }

    fn encode(&self, out: &mut Writer) {
        for number in self.numbers() {
            out.f32(number);
        }
    }

    fn decode(input: &mut ByteReader<'_>) -> Result<Self, DecodeError> {
        let at = input.at();
        let mut numbers = [0.0_f32; Self::NUMBERS];
        for number in &mut numbers {
            *number = input.f32()?;
        }
        if !numbers.iter().all(|number| number.is_finite()) {
            return Err(input.invalid("numbers of a craft", at));
        }
        let [
            mass_kg,
            forward,
            back,
            left,
            right,
            up,
            down,
            pitch,
            yaw,
            roll,
            pulls_up,
            pulls_left,
            top_speed,
            boost_speed,
            crew,
            cargo_kg,
        ] = numbers;
        Ok(Self {
            mass_kg,
            thrust: [forward, back, left, right, up, down],
            turn: [pitch, yaw, roll],
            pull: [pulls_up, pulls_left],
            top_speed,
            boost_speed,
            load: Load { crew, cargo_kg },
        })
    }
}

/// The place of a craft in a squad.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wing {
    /// The craft that leads the squad. A player can steer it.
    pub leader: SimId,
    /// Which place of the formation the craft has. The leader has 0.
    pub slot: u8,
    /// The record of the formation.
    pub formation: InternId,
}

impl Wing {
    fn encode(&self, out: &mut Writer) {
        out.u32(self.leader.0);
        out.u8(self.slot);
        self.formation.encode(out);
    }

    fn decode(input: &mut ByteReader<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            leader: SimId(input.u32()?),
            slot: input.u8()?,
            formation: InternId::decode(input)?,
        })
    }
}

/// A place out of the reach of the new frame stays as it is.
impl Rebase for Order {
    fn rebase(&mut self, way: RigidXform) {
        if let Self::Hold(place) | Self::Go(place) = self
            && let Some(there) = way.apply_craft(*place)
        {
            *place = there;
        }
    }
}

/// What an AI pilot was told to do.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Order {
    /// It attacks the enemies that it finds.
    #[default]
    Free,
    /// It keeps its place in the squad and attacks nobody.
    Follow,
    /// It attacks this craft and nobody else.
    Attack(SimId),
    /// It goes to this place, stays there and attacks nobody.
    Hold(CraftPos),
    /// It goes to this place, and it attacks the enemies that it finds on its way.
    Go(CraftPos),
}

impl Order {
    /// Whether the pilot looks for enemies.
    pub fn is_free(&self) -> bool {
        matches!(self, Self::Free | Self::Go(_))
    }

    /// The place that the pilot was sent to.
    pub fn place(&self) -> Option<CraftPos> {
        match self {
            Self::Hold(place) | Self::Go(place) => Some(*place),
            Self::Free | Self::Follow | Self::Attack(_) => None,
        }
    }

    /// The same order with another place. An order without a place becomes [`Self::Go`].
    pub fn sent_to(&self, place: CraftPos) -> Self {
        match self {
            Self::Hold(_) => Self::Hold(place),
            _ => Self::Go(place),
        }
    }
}

impl Order {
    fn encode(&self, out: &mut Writer) {
        match self {
            Self::Free => out.u8(0),
            Self::Follow => out.u8(1),
            Self::Attack(craft) => {
                out.u8(2);
                out.u32(craft.0);
            }
            Self::Hold(place) => {
                out.u8(3);
                place.encode(out);
            }
            Self::Go(place) => {
                out.u8(4);
                place.encode(out);
            }
        }
    }

    fn decode(input: &mut ByteReader<'_>) -> Result<Self, DecodeError> {
        let at = input.at();
        Ok(match input.u8()? {
            0 => Self::Free,
            1 => Self::Follow,
            2 => Self::Attack(SimId(input.u32()?)),
            3 => Self::Hold(CraftPos::decode(input)?),
            4 => Self::Go(CraftPos::decode(input)?),
            _ => return Err(input.invalid("order of a pilot", at)),
        })
    }
}

/// The places that an AI pilot flies to after the one of its order, one after the other.
#[derive(Debug, Clone, PartialEq, Component)]
pub struct Route {
    /// The order that the pilot has while it flies along the route. With any other order the route
    /// is over.
    pub order: Order,
    /// The next place comes first. There is at least one.
    pub places: Vec<CraftPos>,
}

impl Route {
    fn encode(&self, out: &mut Writer) {
        self.order.encode(out);
        let count = u8::try_from(self.places.len()).unwrap_or(u8::MAX);
        out.u8(count);
        for place in &self.places[..usize::from(count)] {
            place.encode(out);
        }
    }

    fn decode(input: &mut ByteReader<'_>) -> Result<Self, DecodeError> {
        let order = Order::decode(input)?;
        let count = input.u8()?;
        let places = (0..count).map(|_| CraftPos::decode(input));
        Ok(Self {
            order,
            places: places.collect::<Result<_, _>>()?,
        })
    }
}

/// A place out of the reach of the new frame stays as it is.
impl Rebase for Route {
    fn rebase(&mut self, way: RigidXform) {
        self.order.rebase(way);
        for place in &mut self.places {
            if let Some(there) = way.apply_craft(*place) {
                *place = there;
            }
        }
    }
}

/// What an AI pilot does about a fight as a whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum Choice {
    /// It attacks its enemies.
    #[default]
    Fight = 0,
    /// It gets away from them.
    Flee = 1,
    /// It leaves them its cargo and gets away.
    DropCargo = 2,
    /// It stops and does not fire any more. Nobody attacks it then.
    Surrender = 3,
    /// It asks its friends to come, and goes on with the fight.
    CallForHelp = 4,
}

impl Choice {
    pub const ALL: [Self; 5] = [
        Self::Fight,
        Self::Flee,
        Self::DropCargo,
        Self::Surrender,
        Self::CallForHelp,
    ];
}

/// The goods in a craft, as far as its pilot cares about them in a fight.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum Cargo {
    #[default]
    None = 0,
    /// Goods that others may want to have.
    Own = 1,
    /// It threw its goods away, and nobody has seen to them yet.
    Dropped = 2,
    /// Goods that it took from somebody else.
    Loot = 3,
}

impl Cargo {
    const ALL: [Self; 4] = [Self::None, Self::Own, Self::Dropped, Self::Loot];
}

/// An AI pilot of a craft. It flies the craft whenever no player steers it. The
/// pilot can be a character in the pilot's seat, or somebody who is there only in
/// name.
#[derive(Debug, Clone, Copy, PartialEq, Default, Component)]
pub struct CraftPilot {
    /// The record of the pilot.
    pub skill: InternId,
    /// The faction that the craft fights for: a row of `repute.2da`.
    pub faction: u8,
    /// The craft fights for the party of the players. Its faction does not matter
    /// then.
    pub party: bool,
    /// It flies only until the player comes back who lost the connection.
    pub stands_in: bool,
    pub wing: Option<Wing>,
    /// What somebody told it to do.
    pub order: Order,
    /// What the planner of a mod wants it to do instead (`sim_core::craft::PlanHook`).
    pub planned: Option<Order>,
    /// The craft that it attacks.
    pub target: Option<SimId>,
    /// What it does now. The pilot's model gives the numbers their meaning.
    pub mode: u8,
    /// When it does something else at the latest.
    pub until_ms: u64,
    /// When it looked at its target for the last time.
    pub seen_ms: u64,
    /// Where the target was then.
    pub place: CraftPos,
    /// How fast the target was then, in metres per second.
    pub vel: [f32; 3],
    /// How its speed changed since the look before, in metres per second squared.
    pub accel: [f32; 3],
    /// The place that it flies to when it gets away.
    pub away: CraftPos,
    /// How far it aims past the target, to the left and up. A full turn has
    /// 65,536 steps.
    pub error: [i16; 2],
    /// What it does about the fight as a whole.
    pub choice: Choice,
    /// It has called for help in this fight.
    pub has_called: bool,
    pub cargo: Cargo,
}

impl CraftPilot {
    /// A pilot who has not seen anybody yet.
    pub fn new(skill: InternId, faction: u8) -> Self {
        Self {
            skill,
            faction,
            ..Self::default()
        }
    }

    fn encode(&self, out: &mut Writer) {
        self.skill.encode(out);
        out.u8(self.faction);
        let flags = [
            self.party,
            self.stands_in,
            self.wing.is_some(),
            self.has_called,
            self.planned.is_some(),
        ];
        out.u8((flags.iter().enumerate()).fold(0, |all, (bit, is)| all | u8::from(*is) << bit));
        if let Some(wing) = &self.wing {
            wing.encode(out);
        }
        self.order.encode(out);
        if let Some(planned) = &self.planned {
            planned.encode(out);
        }
        encode_id(self.target, out);
        out.u8(self.mode);
        out.u64(self.until_ms);
        out.u64(self.seen_ms);
        self.place.encode(out);
        for value in self.vel.iter().chain(&self.accel) {
            out.f32(*value);
        }
        self.away.encode(out);
        for value in self.error {
            out.u16(value as u16);
        }
        out.u8(self.choice as u8);
        out.u8(self.cargo as u8);
    }

    fn decode(input: &mut ByteReader<'_>) -> Result<Self, DecodeError> {
        let (skill, faction) = (InternId::decode(input)?, input.u8()?);
        let at = input.at();
        let flags = input.u8()?;
        if flags >= 1 << 5 {
            return Err(input.invalid("flags of a pilot", at));
        }
        let wing = (flags & 1 << 2 != 0).then(|| Wing::decode(input));
        let (wing, order) = (wing.transpose()?, Order::decode(input)?);
        let planned = (flags & 1 << 4 != 0).then(|| Order::decode(input));
        let planned = planned.transpose()?;
        let (target, mode) = (decode_id(input)?, input.u8()?);
        let (until_ms, seen_ms) = (input.u64()?, input.u64()?);
        let (place, at) = (CraftPos::decode(input)?, input.at());
        let vel = [input.f32()?, input.f32()?, input.f32()?];
        let accel = [input.f32()?, input.f32()?, input.f32()?];
        if !vel.iter().chain(&accel).all(|value| value.is_finite()) {
            return Err(input.invalid("speed of a pilot's target", at));
        }
        Ok(Self {
            skill,
            faction,
            party: flags & 1 != 0,
            stands_in: flags & 1 << 1 != 0,
            wing,
            order,
            planned,
            target,
            mode,
            until_ms,
            seen_ms,
            place,
            vel,
            accel,
            away: CraftPos::decode(input)?,
            error: [input.u16()? as i16, input.u16()? as i16],
            has_called: flags & 1 << 3 != 0,
            choice: {
                let at = input.at();
                let code = usize::from(input.u8()?);
                (Choice::ALL.get(code).copied())
                    .ok_or_else(|| input.invalid("choice of a pilot", at))?
            },
            cargo: {
                let at = input.at();
                let code = usize::from(input.u8()?);
                (Cargo::ALL.get(code).copied()).ok_or_else(|| input.invalid("cargo", at))?
            },
        })
    }
}

/// A place out of the reach of the new frame stays as it is. The pilot looks
/// again soon.
impl Rebase for CraftPilot {
    fn rebase(&mut self, way: RigidXform) {
        self.order.rebase(way);
        self.planned.rebase(way);
        for place in [&mut self.place, &mut self.away] {
            if let Some(there) = way.apply_craft(*place) {
                *place = there;
            }
        }
        way.turn_kept(&mut self.vel);
        way.turn_kept(&mut self.accel);
    }
}

/// Which side of a ship points at something.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HelmSide {
    #[default]
    Front = 0,
    Left = 1,
    Right = 2,
    Rear = 3,
}

impl HelmSide {
    pub const ALL: [Self; 4] = [Self::Front, Self::Left, Self::Right, Self::Rear];

    pub fn encode(self, out: &mut Writer) {
        out.u8(self as u8);
    }

    pub fn decode(input: &mut ByteReader<'_>) -> Result<Self, DecodeError> {
        let at = input.at();
        let code = usize::from(input.u8()?);
        (Self::ALL.get(code).copied()).ok_or_else(|| input.invalid("side of a ship", at))
    }
}

/// Where a ship flies that has an order for its helm.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Course {
    /// It turns like this and flies on.
    Heading(DetQuat),
    /// It stays `far_m` metres away from the craft `to`, and `side` points there.
    Keep {
        to: SimId,
        side: HelmSide,
        far_m: u16,
    },
}

/// The order that a ship carries out by itself. Somebody at the helm gave it, and it
/// holds until somebody steers by hand again.
#[derive(Debug, Clone, Copy, PartialEq, Component)]
pub struct Helm {
    pub course: Course,
    /// How fast the ship flies, as a share of its top speed. 255 is all of it.
    pub speed: u8,
    /// Whether nobody touched the controls for a moment since the order came. Only then
    /// moving them ends the order. A player who is far away from the host still steered for
    /// a while after giving it.
    pub is_let_go: bool,
}

impl Helm {
    /// The craft that the order is about.
    pub fn target(&self) -> Option<SimId> {
        match self.course {
            Course::Heading(_) => None,
            Course::Keep { to, .. } => Some(to),
        }
    }

    fn encode(&self, out: &mut Writer) {
        match self.course {
            Course::Heading(turn) => {
                out.u8(0);
                turn.encode(out);
            }
            Course::Keep { to, side, far_m } => {
                out.u8(1);
                out.u32(to.0);
                side.encode(out);
                out.u16(far_m);
            }
        }
        out.u8(self.speed);
        out.u8(u8::from(self.is_let_go));
    }

    fn decode(input: &mut ByteReader<'_>) -> Result<Self, DecodeError> {
        let at = input.at();
        let course = match input.u8()? {
            0 => Course::Heading(DetQuat::decode(input)?),
            1 => Course::Keep {
                to: SimId(input.u32()?),
                side: HelmSide::decode(input)?,
                far_m: input.u16()?,
            },
            _ => return Err(input.invalid("order for a helm", at)),
        };
        Ok(Self {
            course,
            speed: input.u8()?,
            is_let_go: input.u8()? != 0,
        })
    }
}

impl Rebase for Helm {
    fn rebase(&mut self, way: RigidXform) {
        if let Course::Heading(turn) = &mut self.course
            && way.turns()
        {
            *turn = way.rotation().after(*turn);
        }
    }
}

/// A guided missile. It is an entity with a [`CraftBody`] whose class is the record
/// of the shot. It turns on its way, so nobody can work out from its start where it
/// is, as with a [`CraftShot`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Component)]
pub struct CraftMissile {
    /// The craft that fired.
    pub shooter: SimId,
    /// Which part of the craft is the launcher.
    pub gun: u8,
    /// Who fired it.
    pub gunner: Option<SimId>,
    /// The craft that it follows. Without one it flies straight on.
    pub target: Option<SimId>,
    /// The hardpoint of that craft that it flies to. Without one it is the middle of the craft.
    pub part: Option<InternId>,
    /// The time of the cell at which it was fired.
    pub start_ms: u64,
}

impl CraftMissile {
    fn encode(&self, out: &mut Writer) {
        out.u32(self.shooter.0);
        out.u8(self.gun);
        encode_id(self.gunner, out);
        encode_id(self.target, out);
        self.part.unwrap_or(InternId::NONE).encode(out);
        out.u64(self.start_ms);
    }

    fn decode(input: &mut ByteReader<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            shooter: SimId(input.u32()?),
            gun: input.u8()?,
            gunner: decode_id(input)?,
            target: decode_id(input)?,
            part: Some(InternId::decode(input)?).filter(|part| *part != InternId::NONE),
            start_ms: input.u64()?,
        })
    }
}

/// What a thing in space has that nobody flies, such as a cargo capsule or a mine. It is a craft
/// without engines, and its record is of the kind `object`. Somebody who drifts in space sits in one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Component)]
pub struct SpaceObject {
    /// The time of the cell at which it disappears. It is 0 until the first tick of the object,
    /// and [`Self::FOR_GOOD`] when the object stays.
    pub until_ms: u64,
    /// The ship that is close enough to an object that works by itself, such as a mine. The
    /// object does not do its work for that ship again while it stays close.
    pub near: Option<SimId>,
}

impl SpaceObject {
    /// [`Self::until_ms`] of an object that stays.
    pub const FOR_GOOD: u64 = u64::MAX;

    fn encode(&self, out: &mut Writer) {
        out.u64(self.until_ms);
        encode_id(self.near, out);
    }

    fn decode(input: &mut ByteReader<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            until_ms: input.u64()?,
            near: decode_id(input)?,
        })
    }
}

/// What a snapshot has of one entity's craft components.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CraftState {
    pub body: Option<CraftBody>,
    pub seats: Option<Seats>,
    pub systems: Option<CraftSystems>,
    pub stats: Option<CraftStats>,
    pub attached: Option<Attached>,
    pub pilot: Option<CraftPilot>,
    pub missile: Option<CraftMissile>,
    pub helm: Option<Helm>,
    pub travel: Option<Travel>,
    pub object: Option<SpaceObject>,
    pub charts: Option<Charts>,
    pub tow: Option<Tow>,
    pub route: Option<Route>,
}

impl CraftState {
    /// Whether the entity has none of the components.
    pub fn is_none(&self) -> bool {
        *self == Self::default()
    }

    /// Whether something in it tells that it carries goods.
    pub fn has_goods(&self) -> bool {
        (self.pilot).is_some_and(|pilot| matches!(pilot.cargo, Cargo::Own | Cargo::Loot))
            || (self.stats).is_some_and(|stats| stats.load.cargo_kg > 0.0)
    }

    /// Takes out what tells that it carries goods. A heavy craft still speeds up more slowly.
    pub fn hide_goods(&mut self) {
        if let Some(pilot) = &mut self.pilot
            && matches!(pilot.cargo, Cargo::Own | Cargo::Loot)
        {
            pilot.cargo = Cargo::None;
        }
        if let Some(stats) = &mut self.stats {
            stats.mass_kg -= stats.load.cargo_kg;
            stats.load.cargo_kg = 0.0;
        }
    }

    /// A list by rising entity number. It is left out of a snapshot that has no
    /// crafts, but for its count.
    pub fn encode_list(list: &[(SimId, Self)], out: &mut Writer) {
        let count = list.len().min(MAX_CRAFTS);
        out.u16(count as u16);
        for (id, state) in &list[..count] {
            state.encode_moving(*id, out);
            state.encode_rest(out);
        }
    }

    /// The first part of an entry of [`Self::encode_list`]: the entity's number, which
    /// components it has, and its body. In a craft that flies all of it changes in every tick.
    pub fn encode_moving(&self, id: SimId, out: &mut Writer) {
        out.u32(id.0);
        let has = [
            self.body.is_some(),
            self.seats.is_some(),
            self.systems.is_some(),
            self.stats.is_some(),
            self.attached.is_some(),
            self.pilot.is_some(),
            self.missile.is_some(),
            self.helm.is_some(),
            self.travel.is_some(),
            self.object.is_some(),
            self.charts.is_some(),
            self.tow.is_some(),
            self.route.is_some(),
        ];
        out.u16((has.iter().enumerate()).fold(0, |mask, (bit, has)| mask | u16::from(*has) << bit));
        if let Some(body) = &self.body {
            body.encode(out);
        }
    }

    /// The body in what [`Self::encode_moving`] wrote, if the entity has one.
    pub fn read_moving(bytes: &[u8]) -> Result<Option<CraftBody>, DecodeError> {
        let mut input = ByteReader::new("body of a craft", bytes);
        input.u32()?;
        let has_body = input.u16()? & 1 != 0;
        has_body.then(|| CraftBody::decode(&mut input)).transpose()
    }

    pub fn decode_list(input: &mut ByteReader<'_>) -> Result<Vec<(SimId, Self)>, DecodeError> {
        let at = input.at();
        let count = usize::from(input.u16()?);
        if count > MAX_CRAFTS {
            return Err(input.invalid("number of crafts", at));
        }
        let mut list: Vec<(SimId, Self)> = Vec::new();
        for _ in 0..count {
            let at = input.at();
            let id = SimId(input.u32()?);
            if list.last().is_some_and(|(last, _)| *last >= id) {
                return Err(input.invalid("order of crafts", at));
            }
            list.push((id, Self::decode(input)?));
        }
        Ok(list)
    }

    /// The second part of an entry of [`Self::encode_list`]: every component but the body.
    pub fn encode_rest(&self, out: &mut Writer) {
        if let Some(seats) = &self.seats {
            seats.encode(out);
        }
        if let Some(systems) = &self.systems {
            systems.encode(out);
        }
        if let Some(stats) = &self.stats {
            stats.encode(out);
        }
        if let Some(attached) = &self.attached {
            attached.encode(out);
        }
        if let Some(pilot) = &self.pilot {
            pilot.encode(out);
        }
        if let Some(missile) = &self.missile {
            missile.encode(out);
        }
        if let Some(helm) = &self.helm {
            helm.encode(out);
        }
        if let Some(travel) = &self.travel {
            travel.encode(out);
        }
        if let Some(object) = &self.object {
            object.encode(out);
        }
        if let Some(charts) = &self.charts {
            charts.encode(out);
        }
        if let Some(tow) = self.tow {
            tow.encode(out);
        }
        if let Some(route) = &self.route {
            route.encode(out);
        }
    }

    fn decode(input: &mut ByteReader<'_>) -> Result<Self, DecodeError> {
        let at = input.at();
        let mask = input.u16()?;
        if mask == 0 || mask >> 13 != 0 {
            return Err(input.invalid("parts of a craft", at));
        }
        let has = |bit: u8| mask & 1 << bit != 0;
        Ok(Self {
            body: has(0).then(|| CraftBody::decode(input)).transpose()?,
            seats: has(1).then(|| Seats::decode(input)).transpose()?,
            systems: has(2).then(|| CraftSystems::decode(input)).transpose()?,
            stats: has(3).then(|| CraftStats::decode(input)).transpose()?,
            attached: has(4).then(|| Attached::decode(input)).transpose()?,
            pilot: has(5).then(|| CraftPilot::decode(input)).transpose()?,
            missile: has(6).then(|| CraftMissile::decode(input)).transpose()?,
            helm: has(7).then(|| Helm::decode(input)).transpose()?,
            travel: has(8).then(|| Travel::decode(input)).transpose()?,
            object: has(9).then(|| SpaceObject::decode(input)).transpose()?,
            charts: has(10).then(|| Charts::decode(input)).transpose()?,
            tow: has(11).then(|| Tow::decode(input)).transpose()?,
            route: has(12).then(|| Route::decode(input)).transpose()?,
        })
    }
}

/// Where an attached entity is seen from its parent, and that does not change.
impl Rebase for CraftState {
    fn rebase(&mut self, way: RigidXform) {
        self.body.rebase(way);
        self.pilot.rebase(way);
        self.helm.rebase(way);
        self.route.rebase(way);
    }
}

/// A shot from the gun of a craft. It is no entity. It flies straight on, so
/// these numbers never change, and everybody works out from them where it is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CraftShot {
    /// The record of the shot.
    pub kind: InternId,
    /// The craft that fired.
    pub shooter: SimId,
    /// Which part of the craft is the gun. A gun fires once in a tick at most, so
    /// a shot has its name from the craft, the gun and the time.
    pub gun: u8,
    /// Who fired the gun of the craft.
    pub gunner: Option<SimId>,
    /// Where it was at [`Self::from_ms`].
    pub from: CraftPos,
    /// Metres per second, along the axes of the frame.
    pub vel: [f32; 3],
    /// The time of the cell at which it was fired.
    pub start_ms: u64,
    /// How far behind the host the gunner saw the others then, in milliseconds.
    /// The shot flies as if it had been fired that much earlier. The gunner then
    /// sees it hit what the host says that it hits.
    pub lag_ms: u16,
    /// How many shots of the gun it stands for. Each of them does its damage. In a large
    /// battle, a craft that no player sees well fires several shots as one.
    pub count: u8,
}

impl CraftShot {
    /// How many bytes [`Self::encode_list`] writes for each shot.
    pub const BYTES: usize = 56;

    /// The time from which on the shot flies.
    pub fn from_ms(&self) -> u64 {
        self.start_ms.saturating_sub(u64::from(self.lag_ms))
    }

    /// Where the shot is at the time `at_ms`. There is no such place out of the
    /// reach of the cell.
    pub fn at(&self, at_ms: u64) -> Option<CraftPos> {
        let flown = u32::try_from(at_ms.saturating_sub(self.from_ms())).ok()?;
        self.from.moved(self.vel, flown)
    }

    /// Whether the shot has a place in the frame that `way` leads to.
    pub fn reaches(&self, way: RigidXform) -> bool {
        way.apply_craft(self.from).is_some()
    }

    fn encode(&self, out: &mut Writer) {
        self.kind.encode(out);
        out.u32(self.shooter.0);
        out.u8(self.gun);
        encode_id(self.gunner, out);
        self.from.encode(out);
        for value in self.vel {
            out.f32(value);
        }
        out.u64(self.start_ms);
        out.u16(self.lag_ms);
        out.u8(self.count);
    }

    fn decode(input: &mut ByteReader<'_>) -> Result<Self, DecodeError> {
        let (kind, shooter) = (InternId::decode(input)?, SimId(input.u32()?));
        let gun = input.u8()?;
        let (gunner, from) = (decode_id(input)?, CraftPos::decode(input)?);
        let at = input.at();
        let vel = [input.f32()?, input.f32()?, input.f32()?];
        if !vel.iter().all(|value| value.is_finite()) {
            return Err(input.invalid("speed of a shot", at));
        }
        Ok(Self {
            kind,
            shooter,
            gun,
            gunner,
            from,
            vel,
            start_ms: input.u64()?,
            lag_ms: input.u16()?,
            count: input.u8()?.max(1),
        })
    }

    pub fn encode_list(list: &[Self], out: &mut Writer) {
        let count = list.len().min(MAX_SHOTS);
        out.u16(count as u16);
        for shot in &list[..count] {
            shot.encode(out);
        }
    }

    pub fn decode_list(input: &mut ByteReader<'_>) -> Result<Vec<Self>, DecodeError> {
        let at = input.at();
        let count = usize::from(input.u16()?);
        if count > MAX_SHOTS {
            return Err(input.invalid("number of shots", at));
        }
        (0..count).map(|_| Self::decode(input)).collect()
    }
}

/// The shot stays where it is when it would be out of the reach of the new frame.
/// Whoever moves shots asks [`CraftShot::reaches`] first.
impl Rebase for CraftShot {
    fn rebase(&mut self, way: RigidXform) {
        if let Some(from) = way.apply_craft(self.from) {
            self.from = from;
        }
        way.turn_kept(&mut self.vel);
    }
}

/// A shot that hit a craft in this tick.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CraftHit {
    /// The craft that was hit.
    pub craft: SimId,
    /// Where it was hit, in metres from its middle and along its axes.
    pub at: [f32; 3],
    /// The place of the part that was hit in the list of the craft's hardpoints.
    pub part: Option<usize>,
    pub shot: CraftShot,
}

/// The hits of one tick on crafts. `Stage::CombatVehicleWeapons` finds them and
/// `Stage::HitVehicles` takes them, so none is left between two ticks.
#[derive(Debug, Clone, PartialEq, Default, Resource)]
pub struct CraftHits(pub Vec<CraftHit>);

/// The hits of the last tick, for whoever measures a fight. A world has this list only when
/// somebody has put it there, and it is in no snapshot and no save.
#[derive(Debug, Clone, PartialEq, Default, Resource)]
pub struct CraftHitLog(pub Vec<CraftHit>);

/// The shots of crafts that fly in a cell, in the order in which they were
/// fired.
#[derive(Debug, Clone, PartialEq, Default, Resource)]
pub struct CraftShots(pub Vec<CraftShot>);

fn encode_id(id: Option<SimId>, out: &mut Writer) {
    out.u8(u8::from(id.is_some()));
    out.u32(id.map_or(0, |id| id.0));
}

fn decode_id(input: &mut ByteReader<'_>) -> Result<Option<SimId>, DecodeError> {
    let (is_some, id) = (decode_flag(input)?, input.u32()?);
    Ok(is_some.then_some(SimId(id)))
}

fn decode_flag(input: &mut ByteReader<'_>) -> Result<bool, DecodeError> {
    let at = input.at();
    match input.u8()? {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(input.invalid("flag of a craft", at)),
    }
}
