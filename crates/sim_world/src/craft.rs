//! Crafts: vehicles, ships, stations and everything else that has seats, flies
//! or drives.
//!
//! A craft is an entity with one or more of these components. A riding creature
//! has only [`Seats`], because it walks by itself. A gun emplacement has seats
//! and [`CraftSystems`], but no [`CraftBody`]. What a vehicle is like stands in
//! its record, which the crates above look up by its [`InternId`].

use bevy_ecs::prelude::{Component, Resource};
use sim_core::quat::cross;
use sim_core::wire::{ByteReader, DecodeError, Writer};
use sim_core::{
    CraftPos, DetQuat, GravityField, InternId, Medium, PartInstanceId, Rebase, RigidXform, SimId,
};

/// How many seats a vehicle has at most.
pub const MAX_SEATS: usize = 64;

/// How many parts a craft has fitted at most.
pub const MAX_PARTS: usize = 128;

/// How many bytes a handling model has for itself on each craft.
pub const MODEL_BYTES: usize = 64;

/// How many shots of crafts fly in one cell at most. A gun that would fire one
/// more waits.
pub const MAX_SHOTS: usize = 4_096;

/// How many crafts one cell has at most. A snapshot with more is damaged.
pub const MAX_CRAFTS: usize = 4_096;

/// How things fall in a cell and what it is filled with. The universe takes both
/// from the frame of the cell before each tick, so no snapshot has them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Resource)]
pub struct CellPhysics {
    pub gravity: GravityField,
    pub medium: Medium,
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
    pub const TARGET_LOCK: u16 = 1 << 4;
    pub const NEXT_TARGET: u16 = 1 << 5;
    pub const LANDING_GEAR: u16 = 1 << 6;
    pub const SPECIAL: u16 = 1 << 7;
    /// Four presets for the power, bits 8 to 11.
    pub const POWER: [u16; 4] = [1 << 8, 1 << 9, 1 << 10, 1 << 11];
    pub const JUMP: u16 = 1 << 12;
    /// Docks at the nearest port, or leaves the port. In [`ControlFrame`] it is
    /// set only in the tick in which the key went down.
    pub const DOCK: u16 = 1 << 13;
    pub const EJECT: u16 = 1 << 14;
}

impl ControlFrame {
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
        }
    }

    /// Whether the craft has a place in the frame that `way` leads to.
    pub fn reaches(&self, way: RigidXform) -> bool {
        way.apply_craft(self.body.pos).is_some()
    }

    fn encode(&self, out: &mut Writer) {
        self.class.encode(out);
        self.tuning.encode(out);
        self.body.encode(out);
        self.control.encode(out);
        self.contact.encode(out);
        out.bytes(&self.model);
    }

    fn decode(input: &mut ByteReader<'_>) -> Result<Self, DecodeError> {
        Ok(Self {
            class: InternId::decode(input)?,
            tuning: InternId::decode(input)?,
            body: RigidState::decode(input)?,
            control: ControlFrame::decode(input)?,
            contact: Contact::decode(input)?,
            model: input.array()?,
        })
    }
}

impl Rebase for CraftBody {
    fn rebase(&mut self, way: RigidXform) {
        self.body.rebase(way);
    }
}

/// The bits of [`SeatState::fires`].
pub mod triggers {
    /// The first group of guns of the seat.
    pub const FIRST: u8 = 1 << 0;
    /// The second group of guns of the seat.
    pub const SECOND: u8 = 1 << 1;
}

/// One seat of a vehicle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SeatState {
    pub occupant: Option<SimId>,
    /// Where a turret seat aims, pitch and yaw. A full turn has 65,536 steps.
    pub aim: [i16; 2],
    /// Which of its guns the seat fires now, as bits of [`triggers`].
    pub fires: u8,
    /// How long an animation of entering or leaving still takes.
    pub busy_ms: u16,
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
            out.u16(seat.busy_ms);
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
            seats.push(SeatState {
                occupant: decode_id(input)?,
                aim: [input.u16()? as i16, input.u16()? as i16],
                fires: input.u8()?,
                busy_ms: input.u16()?,
            });
        }
        Ok(Self(seats))
    }
}

/// How an entity rides in the frame of another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttachSlot {
    /// It sits in this seat.
    Seat(u8),
    /// It is held by this dock port of its own. [`Contact::Docked`] has the port
    /// of the other craft.
    Dock(u8),
    /// It stands inside.
    Interior,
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
            (2, 0) => AttachSlot::Interior,
            _ => return Err(input.invalid("slot of an attached entity", at)),
        };
        Ok(Self {
            parent,
            slot,
            local: RigidState::decode(input)?,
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
    /// How long until its effect or its gun is ready again.
    pub wait_ms: u16,
    /// Whether it is switched on.
    pub on: bool,
}

/// The parts of a craft and the state of its power, shields and hull.
#[derive(Debug, Clone, PartialEq, Eq, Default, Component)]
pub struct CraftSystems {
    /// In the order of their hardpoints in the record.
    pub parts: Vec<FittedPart>,
    /// How much power goes to the engines, the shields, the weapons and the
    /// systems, from 0 to 8.
    pub pips: [u8; 4],
    /// The hull's points that are left.
    pub hull: i32,
    /// The points of each shield. A fighter has a front and a rear one, and a
    /// capital ship has four.
    pub shields: [i32; 4],
}

impl CraftSystems {
    fn encode(&self, out: &mut Writer) {
        out.u8(self.parts.len().min(MAX_PARTS) as u8);
        for part in self.parts.iter().take(MAX_PARTS) {
            out.u64(part.instance.0);
            part.hardpoint.encode(out);
            part.part.encode(out);
            for value in [part.integrity, part.heat, part.wait_ms] {
                out.u16(value);
            }
            out.u8(u8::from(part.on));
        }
        for pips in self.pips {
            out.u8(pips);
        }
        for points in [self.hull].iter().chain(&self.shields) {
            out.u32(*points as u32);
        }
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
            parts.push(FittedPart {
                instance,
                hardpoint,
                part,
                integrity,
                heat,
                wait_ms,
                on: decode_flag(input)?,
            });
        }
        let pips = input.array()?;
        let hull = input.u32()? as i32;
        let shields = [input.u32()?, input.u32()?, input.u32()?, input.u32()?];
        Ok(Self {
            parts,
            pips,
            hull,
            shields: shields.map(|points| points as i32),
        })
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
    /// Metres per second.
    pub top_speed: f32,
    pub boost_speed: f32,
}

impl CraftStats {
    const NUMBERS: usize = 12;

    fn numbers(&self) -> [f32; Self::NUMBERS] {
        let [forward, back, left, right, up, down] = self.thrust;
        let [pitch, yaw, roll] = self.turn;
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
            self.top_speed,
            self.boost_speed,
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
            top_speed,
            boost_speed,
        ] = numbers;
        Ok(Self {
            mass_kg,
            thrust: [forward, back, left, right, up, down],
            turn: [pitch, yaw, roll],
            top_speed,
            boost_speed,
        })
    }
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
    }

    fn decode(input: &mut ByteReader<'_>) -> Result<Self, DecodeError> {
        let (skill, faction) = (InternId::decode(input)?, input.u8()?);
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
            target,
            mode,
            until_ms,
            seen_ms,
            place,
            vel,
            accel,
            away: CraftPos::decode(input)?,
            error: [input.u16()? as i16, input.u16()? as i16],
        })
    }
}

/// A place out of the reach of the new frame stays as it is. The pilot looks
/// again soon.
impl Rebase for CraftPilot {
    fn rebase(&mut self, way: RigidXform) {
        for place in [&mut self.place, &mut self.away] {
            if let Some(there) = way.apply_craft(*place) {
                *place = there;
            }
        }
        way.turn_kept(&mut self.vel);
        way.turn_kept(&mut self.accel);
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
}

impl CraftState {
    /// Whether the entity has none of the components.
    pub fn is_none(&self) -> bool {
        *self == Self::default()
    }

    /// A list by rising entity number. It is left out of a snapshot that has no
    /// crafts, but for its count.
    pub fn encode_list(list: &[(SimId, Self)], out: &mut Writer) {
        let count = list.len().min(MAX_CRAFTS);
        out.u16(count as u16);
        for (id, state) in &list[..count] {
            out.u32(id.0);
            state.encode(out);
        }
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

    fn encode(&self, out: &mut Writer) {
        let has = [
            self.body.is_some(),
            self.seats.is_some(),
            self.systems.is_some(),
            self.stats.is_some(),
            self.attached.is_some(),
            self.pilot.is_some(),
        ];
        out.u8((has.iter().enumerate()).fold(0, |mask, (bit, has)| mask | u8::from(*has) << bit));
        if let Some(body) = &self.body {
            body.encode(out);
        }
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
    }

    fn decode(input: &mut ByteReader<'_>) -> Result<Self, DecodeError> {
        let at = input.at();
        let mask = input.u8()?;
        if mask == 0 || mask >= 1 << 6 {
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
        })
    }
}

/// Where an attached entity is seen from its parent, and that does not change.
impl Rebase for CraftState {
    fn rebase(&mut self, way: RigidXform) {
        self.body.rebase(way);
        self.pilot.rebase(way);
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
    /// Where it was at `start_ms`.
    pub from: CraftPos,
    /// Metres per second, along the axes of the frame.
    pub vel: [f32; 3],
    /// The time of the cell at which it was fired.
    pub start_ms: u64,
}

impl CraftShot {
    /// Where the shot is at the time `at_ms`. There is no such place out of the
    /// reach of the cell.
    pub fn at(&self, at_ms: u64) -> Option<CraftPos> {
        let flown = u32::try_from(at_ms.saturating_sub(self.start_ms)).ok()?;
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
    /// The place of the part that was hit in the list of the craft's hardpoints.
    pub part: Option<usize>,
    pub shot: CraftShot,
}

/// The hits of one tick on crafts. `Stage::CombatVehicleWeapons` finds them and
/// `Stage::HitVehicles` takes them, so none is left between two ticks.
#[derive(Debug, Clone, PartialEq, Default, Resource)]
pub struct CraftHits(pub Vec<CraftHit>);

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
