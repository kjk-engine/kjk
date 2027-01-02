//! The vehicles, the parts and the ways to move of a game with its mods.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

use collision::box_tree::EXTENSION;
use collision::player::SOLE_Z;
use collision::{BoxTree, UNIT};
use record_types::{CatalogError, FieldError, FromRecord, Value, join, listed};
use sim_core::craft::{SEAT_CHANNELS, STAT_CHANGE, Stat};
use sim_core::math::{fmax, fmin};
use sim_core::{CraftPos, DetQuat, InternId, Medium, PartInstanceId, SimRng};
use sim_world::craft::{
    CraftBody, CraftState, CraftStats, CraftSystems, Load, MAX_PARTS, MAX_SEATS, RigidState,
    SeatState, Seats, SpaceObject,
};

use crate::by_id::ById;
use crate::chain::Chain;
use crate::choice::ChoiceModel;
use crate::damage::{DamageRules, PlainDamage};
use crate::detail::{DetailChange, DetailPolicy, NearestFirst};
use crate::docking::MOST_RAMPS;
use crate::encounter::EncounterDef;
use crate::fitting::{LoadoutDef, Misfit, PartNames, fitted};
use crate::guidance::MissileGuide;
use crate::handling::{HandlingModel, HookDef, ModelCost, ModelKey, Moving, VehicleModels};
use crate::hull::{Ball, HitBox};
use crate::inside::{Inside, MOST_IN_ALL, at_most};
use crate::mount::MountDef;
use crate::object::object;
use crate::on_parts::OnPart;
use crate::path::{MOST_PLACES_IN_ALL, PathDef};
use crate::pilot::PilotModel;
use crate::power::{ActiveDef, BALANCED, Channel, DELTAS, Effect, PartRules};
use crate::records::{
    AreaDoor, DAMAGE_TYPE, DUEL, DamageTypeRecord, DisabledBy, DisconnectPolicy, DuelRecord,
    ENCOUNTER, FORMATION, FURNITURE, FormationRecord, FurnitureRecord, GUIDANCE, GUNNER,
    GuidanceRecord, HANDLING, HardpointRecord, InsideArea, LOADOUT, MOUNT, ModelRecord, OBJECT,
    ObjectRecord, PART, PATH, PILOT, PartRecord, SHOT, SeatKind, SeatRecord, ShotRecord, TURRET,
    VEHICLE, VehicleRecord,
};
use crate::scripts;
use crate::sensors::{PlainSensors, SensorChange, SensorRules};
use crate::turret::{GunnerDef, REGULAR_GUNNER};
use crate::wheels::{WheelDef, in_line, wheels};

/// The channel that steers a craft.
const FLIGHT: &str = "flight";

/// The channel of a seat that gives orders to a ship which steers itself.
const HELM: &str = "helm";

/// The channel of a seat that repairs the parts of the vehicle.
const REPAIR: &str = "repair";

/// The channel that fires the guns of a craft. Its number is the group of guns.
const WEAPON: &str = "weapon";

/// The moments at which a part can make a sound (`PartRecord::audio`).
const SOUNDS: [&str; 4] = ["engine", "engine_loop", "active", "breaks"];

/// The moments at which a part can have an effect (`PartRecord::vfx`).
const EFFECTS: [&str; 3] = [ENGINE_TRAIL, BOOST_TRAIL, "active"];

/// The effect of an engine while the pilot gives thrust.
pub const ENGINE_TRAIL: &str = "engine_trail";

/// The effect of a part while the vehicle boosts.
pub const BOOST_TRAIL: &str = "boost_trail";

/// The kind of a hardpoint for a gun, and of a part that fires.
pub const GUN: &str = "weapon";

/// The kind of a hardpoint for an escape pod, and of the pod.
pub const POD: &str = "pod";

/// The kind of a hardpoint for a shield generator, and of the generator.
pub const SHIELD: &str = "shield";

/// The most damage types that the records of a game can have.
const MOST_DAMAGE_TYPES: usize = 32;

/// How far from the hull the exits of a seat are that has none in its record.
const STEP_OUT_M: f32 = 0.6;

/// The number of media, and thus of tunings that a vehicle can have.
const MEDIA: usize = 3;

/// The largest size of a part and of a hardpoint.
const MOST_SIZE: u8 = 5;

/// How far a shot can stray from where its gun points at most, in degrees.
pub const MOST_SPREAD: f32 = 45.0;

/// The most power that one part can make or use.
const MOST_POWER: i32 = 10_000;

/// How small the model of a part can be drawn, as a share of its size. It can be as
/// many times larger.
const LEAST_SCALE: f32 = 0.01;

/// How much faster and how much slower than usual a jump drive can be.
const LEAST_JUMP: f32 = 0.05;
const MOST_JUMP: f32 = 20.0;

/// The most heat that one part can make in a second, in percent of what it can take.
const MOST_HEAT_PER_S: f32 = 1_000.0;

/// The most boxes that a hull can have. Each shot is tested against all of them.
const MOST_HULL_BOXES: usize = 256;

/// The most files with baked shapes that a vehicle can have.
const MOST_SHAPE_FILES: usize = 64;

/// The most places where a character can stand after leaving a seat.
const MOST_EXITS: usize = 32;

/// How many spheres stand in for one box of a hull along one side at most.
const MOST_BUMPERS: usize = 8;

/// A seat, in the order of [`Seats`].
#[derive(Debug, Clone, PartialEq)]
pub struct SeatDef {
    /// The name of the seat in the record.
    pub name: String,
    pub record: SeatRecord,
    /// Whether it has the channel `flight`, and whether it has the channel `turret`.
    steers: bool,
    turns: bool,
    /// Whether it has the channel `repair`.
    repairs: bool,
    /// Whether it has the channel `helm` or `flight`.
    commands: bool,
    /// The numbers of its channels `weapon`.
    guns: Vec<u8>,
    /// Who fires the guns when an AI gunner does.
    pub(crate) gunner: InternId,
}

impl SeatDef {
    /// The names in the record are read only once, because every craft asks for them in
    /// every tick.
    pub(crate) fn new(name: String, record: SeatRecord) -> Self {
        let channels = || record.channels.iter().map(|own| named(own));
        let has = |channel: &str| channels().any(|(own, _)| own == channel);
        Self {
            name,
            steers: has(FLIGHT),
            turns: has(TURRET),
            repairs: has(REPAIR),
            commands: has(HELM) || has(FLIGHT),
            guns: (channels().filter(|(own, _)| *own == WEAPON))
                .map(|(_, group)| group)
                .collect(),
            gunner: InternId::of(record.crew.as_deref().unwrap_or(REGULAR_GUNNER)),
            record,
        }
    }

    /// Checks the fields that depend on each other.
    fn check(&self) -> Result<(), FieldError> {
        let path = join("seats", &self.name);
        let record = &self.record;
        for (field, name, ms) in [
            ("enter", &record.enter, record.enter_ms),
            ("leave", &record.leave, record.leave_ms),
        ] {
            if name.is_some() && ms == 0 {
                return Err(FieldError::new(
                    join(&path, field),
                    format!("the seat also needs `{field}_ms`, which says how long it takes"),
                ));
            }
        }
        if let Some(far_m) = record.remote_m {
            let problem = if record.kind != SeatKind::Operator {
                Some((
                    "kind",
                    "only an `operator` has a seat from a distance".to_string(),
                ))
            } else if far_m <= 0.0 {
                let says = format!("it is {far_m} and must be more than 0");
                Some(("remote_m", says))
            } else if record.enter_ms > 0 || record.leave_ms > 0 {
                let says = "the seat has `remote_m`, so nobody gets in or out";
                Some(("enter_ms", says.to_string()))
            } else if record.open {
                let says = "the seat has `remote_m`, so nobody sits in it";
                Some(("open", says.to_string()))
            } else {
                None
            };
            if let Some((field, says)) = problem {
                return Err(FieldError::new(join(&path, field), says));
            }
        }
        let grips = join(&path, "ik");
        for (field, long) in [
            ("hands", record.ik.hands.len()),
            ("hands_at", record.ik.hands_at.len()),
            ("feet", record.ik.feet.len()),
            ("feet_at", record.ik.feet_at.len()),
        ] {
            if long > 2 {
                return Err(FieldError::new(
                    join(&grips, field),
                    format!("it has {long} entries, and a character has 2 hands and 2 feet"),
                ));
            }
        }
        Ok(())
    }

    /// Whether the seat controls `channel`, such as `flight`. A channel can have
    /// a number, as in `weapon.0`. A mod has channels of its own, such as
    /// `my_mod:sensors`.
    pub fn controls(&self, channel: &str) -> bool {
        self.channels().any(|own| own == channel)
    }

    /// The names of its channels without their numbers.
    pub fn channels(&self) -> impl Iterator<Item = &str> {
        self.record.channels.iter().map(|own| named(own).0)
    }

    /// The groups of guns that the seat fires. The attack button is for the first
    /// one, and the button of the other attack is for the second one.
    pub fn guns(&self) -> impl Iterator<Item = u8> {
        self.guns.iter().copied()
    }

    /// Whether a character in the seat can steer the vehicle.
    pub fn steers(&self) -> bool {
        self.steers
    }

    /// Whether the seat turns the turrets that it fires.
    pub fn turns(&self) -> bool {
        self.turns
    }

    /// Whether a character has the seat from a distance and stays where it stands.
    pub fn is_remote(&self) -> bool {
        self.record.remote_m.is_some()
    }

    /// Whether somebody in the seat repairs the parts of the vehicle.
    pub fn repairs(&self) -> bool {
        self.repairs
    }

    /// Whether somebody in the seat can give an order to the ship, such as to keep one
    /// side to an enemy (`sim_world::craft::Helm`).
    pub fn commands(&self) -> bool {
        self.commands
    }

    /// How good the crew member without a body is who works in the seat while nobody sits
    /// there. `state` is the same seat of a vehicle in the game. `None` when there is no such
    /// crew member.
    pub fn crew(&self, state: &SeatState) -> Option<u8> {
        let of_record = self.record.crew_skill;
        let own = state.crew_skill.or(of_record);
        let is_there = self.record.crew.is_some() || state.gunner.is_some();
        own.or_else(|| is_there.then_some(0))
    }

    /// Whether nobody can enter the seat now. `state` is the same seat of a vehicle in the
    /// game. A mod or a script can lock and unlock it.
    pub fn is_locked(&self, state: &SeatState) -> bool {
        state.shut.unwrap_or(self.record.locked)
    }

    /// The script that decides whether a character can enter the seat.
    pub fn entry_check(&self) -> Option<&str> {
        self.record.check.as_deref()
    }

    /// Whether not everybody can take the seat when a new vehicle appears, because it is locked
    /// or because a script has to be asked first.
    pub fn is_guarded(&self) -> bool {
        self.record.locked || self.record.check.is_some()
    }

    /// Who can enter the seat.
    pub fn access(&self) -> Access<'_> {
        Access::of(&self.record.faction, &self.record.rank)
    }
}

/// Who can use a seat or a dock port.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access<'a> {
    Everybody,
    /// The members of the faction, and with a name of a rank only those who have at least
    /// this rank.
    Members(&'a str, Option<&'a str>),
}

impl<'a> Access<'a> {
    fn of(faction: &'a Option<String>, rank: &'a Option<String>) -> Self {
        (faction.as_deref()).map_or(Self::Everybody, |faction| {
            Self::Members(faction, rank.as_deref())
        })
    }
}

impl HardpointDef {
    /// Which ships can dock here, by the factions of the characters in their seats.
    pub fn access(&self) -> Access<'_> {
        Access::of(&self.record.faction, &self.record.rank)
    }
}

/// Checks that a seat or a dock port with a rank also names the faction.
fn rank_has_faction(
    path: &str,
    (faction, rank): (&Option<String>, &Option<String>),
) -> Result<(), FieldError> {
    match (faction, rank) {
        (None, Some(rank)) => Err(FieldError::new(
            join(path, "rank"),
            format!("`{rank}` is a rank of a faction, so the field `faction` is needed too"),
        )),
        _ => Ok(()),
    }
}

/// The name of a channel and its number. `weapons.0` is the same as `weapon.0`,
/// and a channel without a number has the number 0. A channel of a mod never has
/// a number, because the ID of a mod can have a dot.
fn named(channel: &str) -> (&str, u8) {
    if channel.contains(':') {
        return (channel, 0);
    }
    let (name, number) = channel.split_once('.').unwrap_or((channel, "0"));
    let name = if name == "weapons" { WEAPON } else { name };
    (name, number.parse().unwrap_or(0))
}

/// Whether a seat can have this channel: one of the engine, or one of a mod.
fn is_channel(channel: &str) -> bool {
    let (name, _) = named(channel);
    let is_own = |name: &str| {
        let fits = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit() || b"._-".contains(&c);
        !name.is_empty() && name.bytes().all(fits)
    };
    match name.split_once(':') {
        Some((id, own)) => is_own(id) && is_own(own),
        None => SEAT_CHANNELS.contains(&name),
    }
}

/// A hardpoint, in the order of the record.
#[derive(Debug, Clone, PartialEq)]
pub struct HardpointDef {
    /// The name of the hardpoint in the record. The name of a place on a part begins with the
    /// name of the hardpoint of this part, as in `turret_top/left`.
    pub name: String,
    pub id: InternId,
    pub record: HardpointRecord,
    /// The part that the hardpoint is on. A hardpoint of the vehicle itself has none.
    pub on: Option<OnPart>,
}

/// A checked vehicle.
#[derive(Debug, Clone, PartialEq)]
pub struct VehicleDef {
    pub id: InternId,
    /// The id of the record as a text.
    pub name: String,
    pub record: VehicleRecord,
    pub seats: Vec<SeatDef>,
    pub hardpoints: Vec<HardpointDef>,
    /// The wheels, in the alphabetical order of their names.
    pub wheels: Vec<WheelDef>,
    /// Whether the wheels stand in one line, first across the vehicle and then
    /// along it. The wheels of a motorcycle stand in a line along it. Such wheels
    /// do not hold the vehicle upright.
    pub in_line: [bool; 2],
    /// The path that the vehicle follows, or none.
    pub path: InternId,
    tuning: [InternId; MEDIA],
    /// The corners of the box around the whole hull, in metres from the middle
    /// of the vehicle and along its axes.
    pub bounds: ([f32; 3], [f32; 3]),
    /// How far the middle is above level ground when the vehicle rests there. It
    /// is 0 for one that does not stand or float over the ground.
    pub rest_height: f32,
    /// The spheres that stand in for the hull when it runs into a level.
    pub bumpers: Vec<Bumper>,
    /// The boxes of the hull. Shots and other vehicles meet them.
    pub(crate) hull: Vec<HitBox>,
    /// The baked shape of a large vehicle. When there is one, shots and other
    /// vehicles meet it, and not `hull`.
    pub shapes: Vec<Arc<BoxTree>>,
    /// The boxes of the parts that a shot can hit, each with the place of its
    /// hardpoint in the list.
    pub(crate) targets: Vec<(usize, HitBox)>,
    /// How many of these boxes are places on parts.
    pub(crate) boxes_on_parts: usize,
    /// How far from the middle of the vehicle the furthest of these boxes goes,
    /// in metres.
    pub reach: f32,
    /// What a shot meets in the place of the hull while the craft has simple detail. Shots
    /// always meet the hull itself of a vehicle with a baked shape, and of one that is out of
    /// action only when its parts are destroyed.
    pub ball: Option<Ball>,
    /// What only a thing in space has that nobody flies.
    pub object: Option<ObjectRecord>,
    /// The rooms that characters walk about in, as boxes. A ship whose inside is an area of the
    /// game has none.
    pub inside: Option<Arc<Inside>>,
    /// For a ship whose inside is an area of the game: the ship as somebody in the area sees
    /// it, and the origin of the area as the ship sees it.
    pub(crate) area: Option<[RigidState; 2]>,
}

/// A sphere of a hull, in metres and along the axes of the vehicle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bumper {
    pub at: [f32; 3],
    pub radius: f32,
    /// The place in the same box of the hull that is nearest to the middle of the vehicle. The
    /// straight way from the middle to a sphere can leave the hull, as between the two front ends
    /// of a speeder bike. The way over this place does not leave the box.
    pub over: [f32; 3],
}

impl VehicleDef {
    /// What happens when the pilot loses the connection. `said` is the first byte of the
    /// component in `disconnect_by`, or 0.
    pub fn on_disconnect(&self, said: u8) -> DisconnectPolicy {
        match said {
            1 => DisconnectPolicy::Wait,
            2 => DisconnectPolicy::Ai,
            3 => DisconnectPolicy::Despawn,
            _ => self.record.on_disconnect,
        }
    }

    /// The area of the game that is the inside of this ship, if it is one.
    pub fn inside_area(&self) -> Option<&InsideArea> {
        self.record.inside.as_ref()?.area.as_ref()
    }

    /// The ship as somebody inside of it sees it. The middle of a room is the middle of its
    /// ship. An area of the game has its own origin.
    pub fn seen_inside(&self) -> RigidState {
        self.area.map_or_else(RigidState::default, |[ship, _]| ship)
    }

    /// The body that the cell inside of the ship moves with, when the ship has the body
    /// `body`. Its middle is the origin of the cell, and its axes are those of the cell.
    pub fn body_of_inside(&self, body: &RigidState) -> RigidState {
        let there = self.area.and_then(|[_, origin]| body.carry(&origin));
        there.unwrap_or(*body)
    }

    /// Where people come into the area inside of the ship who come through the hardpoint `name`.
    pub fn door_inside(&self, name: &str) -> Option<&AreaDoor> {
        self.inside_area()?.doors.get(name)
    }

    /// The handling record for `medium`. A vehicle that cannot move in it has
    /// none.
    pub fn tuning(&self, medium: Medium) -> InternId {
        self.tuning[medium as usize]
    }

    /// Whether a craft with this record and the body `body` is in space. Only the place
    /// where a craft is says this, but the state of the craft names the handling for it.
    pub fn is_in_space(&self, body: &CraftBody) -> bool {
        let own = self.tuning(Medium::Vacuum);
        own != InternId::NONE && body.tuning == own
    }

    /// Whether the vehicle cannot move in any medium, as a station.
    pub fn is_fixed(&self) -> bool {
        self.tuning.iter().all(|tuning| *tuning == InternId::NONE)
    }

    /// The seat that steers the vehicle now: the first one in the record's order
    /// that has somebody in it. The copilot thus takes over when the pilot
    /// leaves.
    pub fn steering(&self, seats: &Seats) -> Option<usize> {
        (self.seats.iter().zip(&seats.0))
            .position(|(seat, state)| seat.steers() && state.occupant.is_some())
    }

    /// The seat that an AI pilot flies from: the first one that steers.
    pub fn pilot_seat(&self) -> Option<usize> {
        self.seats.iter().position(SeatDef::steers)
    }

    /// Where a character can stand after it left the seat `nth`, in metres from
    /// the middle of the vehicle. After the exits of the record come the left
    /// side of the hull, the right side, the rear and the top. The exits in the
    /// record of a ship whose inside is an area are places in this area.
    pub fn exits(&self, nth: usize) -> Vec<[f32; 3]> {
        self.places_beside(nth, false)
    }

    /// The same places, and before the top the three sides once more at the height of the floor
    /// under the seat. A ship can float beside a platform that is higher than the lowest part of
    /// its hull, and then only these are free.
    pub fn ways_out(&self, nth: usize) -> Vec<[f32; 3]> {
        self.places_beside(nth, true)
    }

    /// The places of [`VehicleDef::exits`], or those of [`VehicleDef::ways_out`] when
    /// `to_platforms` is true.
    fn places_beside(&self, nth: usize, to_platforms: bool) -> Vec<[f32; 3]> {
        let Some(seat) = self.seats.get(nth) else {
            return Vec::new();
        };
        let ([x, y, z], (low, high)) = (seat.record.at, self.bounds);
        let mut places = match self.inside_area() {
            Some(_) => Vec::new(),
            None => seat.record.exits.clone(),
        };
        // Wheels and legs reach further down than the hull.
        let ground = fmin(low[2], -self.rest_height);
        let floor = to_platforms.then_some(z + SOLE_Z * UNIT);
        for height in [ground].into_iter().chain(floor) {
            places.extend([
                [x, high[1] + STEP_OUT_M, height],
                [x, low[1] - STEP_OUT_M, height],
                [low[0] - STEP_OUT_M, y, height],
            ]);
        }
        places.push([x, y, high[2]]);
        places
    }

    /// Where a character can stand inside of the vehicle after it left the seat
    /// `nth`: at the exits of the record, or else in the place of the seat.
    pub fn exits_inside(&self, nth: usize) -> Vec<[f32; 3]> {
        self.seats.get(nth).map_or_else(Vec::new, |seat| {
            [seat.record.exits.as_slice(), &[seat.record.at]].concat()
        })
    }

    /// The first seat that is free and not locked, and that a character `reaches`. `seats` are
    /// the seats of a vehicle with this record in the game.
    pub fn first_free(&self, seats: &Seats, reaches: impl Fn(usize) -> bool) -> Option<usize> {
        (self.seats.iter().zip(&seats.0))
            .enumerate()
            .find(|(nth, (seat, taken))| {
                taken.occupant.is_none() && !seat.is_locked(taken) && reaches(*nth)
            })
            .map(|(nth, _)| nth)
    }

    /// Whether a character at `from` is close enough to get into the seat `nth`: to
    /// the hull, to the seat or to one of its exits. `body` is where the vehicle is,
    /// and `reach` is in metres. A seat that is used from a distance has its own reach.
    pub fn in_reach(&self, nth: usize, body: &RigidState, from: [f32; 3], reach: f32) -> bool {
        if let Some(far_m) = self.seats.get(nth).and_then(|seat| seat.record.remote_m) {
            return is_close([[0.0; 3]], body, from, far_m);
        }
        let middle = body.pos.metres_f32();
        let way = std::array::from_fn(|axis| from[axis] - middle[axis]);
        if self.holds(body.rot.inverse().turn_f32(way), reach) {
            return true;
        }
        let seat = self.seats.get(nth).map(|seat| seat.record.at);
        let places = seat.into_iter().chain(self.exits(nth));
        is_close(places, body, from, reach)
    }

    /// The same for a character that is inside of the vehicle. Only the seat and
    /// its exits count there.
    pub fn in_reach_inside(
        &self,
        nth: usize,
        body: &RigidState,
        from: [f32; 3],
        reach: f32,
    ) -> bool {
        is_close(self.exits_inside(nth), body, from, reach)
    }

    /// The first seat of `kind`.
    pub fn seat_of(&self, kind: SeatKind) -> Option<usize> {
        self.seats.iter().position(|seat| seat.record.kind == kind)
    }
}

/// Whether one of `places` of a craft at `body` is within `reach` metres of `from`.
fn is_close(
    places: impl IntoIterator<Item = [f32; 3]>,
    body: &RigidState,
    from: [f32; 3],
    reach: f32,
) -> bool {
    places.into_iter().any(|place| {
        let place = body.point(place);
        let way: [f32; 3] = std::array::from_fn(|axis| place[axis] as f32 - from[axis]);
        way.iter().map(|part| part * part).sum::<f32>() <= reach * reach
    })
}

/// How many numbers of the vehicle one part changes by chance at most.
const MOST_ROLLS: usize = 4;

/// A checked part.
#[derive(Debug, Clone, PartialEq)]
pub struct PartDef {
    pub id: InternId,
    /// The id of the record as a text.
    pub name: String,
    pub record: PartRecord,
    /// What the part does when its key is pressed.
    pub active: Option<ActiveDef>,
    /// How hot the part gets in a second of work, in thousandths of what it can
    /// take.
    pub(crate) heat_per_s: u32,
    /// What it shares the power with.
    pub(crate) channel: Channel,
    /// How much power it makes when it is whole.
    pub(crate) output: u32,
    /// What it fires, if it is a gun.
    fires: Option<InternId>,
    /// The vehicle that somebody leaves the ship in, if it is an escape pod.
    pub pod: Option<InternId>,
    /// The function of a mod that works for it.
    pub hook: Option<HookDef>,
    /// What each part of this kind changes by chance, with the smallest and the largest change
    /// in thousandths.
    pub(crate) rolled: Vec<(Stat, [i16; 2])>,
}

impl PartDef {
    /// The model of the part for a camera that is `away_m` metres from the vehicle, by its place
    /// in `lods`. There is none when the camera is close enough for the usual model.
    pub fn lod_at(&self, away_m: f32) -> Option<usize> {
        self.record
            .lods
            .iter()
            .rposition(|lod| away_m >= lod.from_m)
    }

    /// How many numbers each part of this kind changes by chance, and which ones it can change.
    /// Each has the smallest and the largest change in thousandths.
    pub fn chances(&self) -> (usize, &[(Stat, [i16; 2])]) {
        (self.rolled.len().min(MOST_ROLLS), &self.rolled)
    }

    /// What the one part with the number `instance` changes, in thousandths. The number alone
    /// decides it, so the part keeps it for good and every computer finds the same. A part
    /// that has no number yet changes nothing.
    pub fn rolls(&self, instance: PartInstanceId) -> impl Iterator<Item = (Stat, i16)> {
        let mut dice = SimRng::new(instance.0, self.id.0);
        let mut left = self.rolled.len();
        let mut wanted = if instance == PartInstanceId::default() {
            0
        } else {
            left.min(MOST_ROLLS)
        };
        self.rolled.iter().filter_map(move |(stat, [low, high])| {
            // Each of those that are left is as likely as the others.
            let is_picked = wanted > 0 && dice.below(left as u32) < wanted as u32;
            left -= 1;
            if !is_picked {
                return None;
            }
            wanted -= 1;
            let steps = (i32::from(*high) - i32::from(*low)) as u32 + 1;
            Some((*stat, (i32::from(*low) + dice.below(steps) as i32) as i16))
        })
    }
}

/// A checked record of what a gun fires.
#[derive(Debug, Clone, PartialEq)]
pub struct ShotDef {
    pub id: InternId,
    /// The id of the record as a text.
    pub name: String,
    pub record: ShotRecord,
    damage_type: Option<InternId>,
    guidance: Option<InternId>,
}

/// What a gun does, with everything that its records name.
#[derive(Debug, Clone, Copy)]
pub struct Gun<'a> {
    pub interval_ms: u16,
    /// How far a shot can stray, in degrees.
    pub spread_deg: f32,
    pub shot: &'a ShotDef,
}

/// A checked handling record with its model.
#[derive(Clone)]
pub struct Tuning {
    pub id: InternId,
    /// The id of the record as a text.
    pub name: String,
    pub model: Arc<dyn HandlingModel>,
    /// In the order of the model's keys.
    pub numbers: Box<[f32]>,
}

impl fmt::Debug for Tuning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tuning")
            .field("name", &self.name)
            .field("model", &self.model.id())
            .field("numbers", &self.numbers)
            .finish()
    }
}

/// A checked record of an AI pilot with its model.
#[derive(Clone)]
pub struct PilotDef {
    pub id: InternId,
    /// The id of the record as a text.
    pub name: String,
    pub model: Arc<dyn PilotModel>,
    /// In the order of the model's keys.
    pub numbers: Box<[f32]>,
    /// The function of a mod that plans for the pilot.
    pub planner: Option<HookDef>,
    /// What chooses for the pilot instead of its model.
    pub choices: Option<Arc<dyn ChoiceModel>>,
}

impl fmt::Debug for PilotDef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PilotDef")
            .field("name", &self.name)
            .field("model", &self.model.id())
            .field("numbers", &self.numbers)
            .field("planner", &self.planner)
            .field("choices", &self.choices.as_ref().map(|model| model.id()))
            .finish()
    }
}

/// The files with baked collision, by the names that records use for them.
pub type Shapes = BTreeMap<String, Arc<BoxTree>>;

/// Reads files with baked collision. Each comes with the name that records use for
/// it. Every file that is broken is reported.
pub fn shapes<'a>(
    files: impl IntoIterator<Item = (&'a str, &'a [u8])>,
) -> Result<Shapes, Vec<CatalogError>> {
    let mut shapes = Shapes::new();
    let mut errors = Vec::new();
    for (name, file) in files {
        match BoxTree::read(file) {
            Ok(shape) => {
                shapes.insert(name.into(), Arc::new(shape));
            }
            Err(says) => errors.push(CatalogError {
                record: name.into(),
                field: FieldError::new("", says),
            }),
        }
    }
    if errors.is_empty() {
        Ok(shapes)
    } else {
        Err(errors)
    }
}

/// Every vehicle, part and tuning, by the number of its record.
#[derive(Debug, Clone, Default)]
pub struct VehicleCatalog {
    pub(crate) vehicles: ById<VehicleDef>,
    tunings: ById<Tuning>,
    pub(crate) parts: ById<PartDef>,
    pub(crate) loadouts: BTreeMap<InternId, LoadoutDef>,
    shots: ById<ShotDef>,
    damage_types: BTreeMap<InternId, DamageTypeRecord>,
    guidances: BTreeMap<InternId, GuidanceRecord>,
    pilots: BTreeMap<InternId, PilotDef>,
    gunners: BTreeMap<InternId, GunnerDef>,
    /// Each with the id of the record as a text.
    formations: BTreeMap<InternId, (String, FormationRecord)>,
    furniture: BTreeMap<InternId, FurnitureRecord>,
    encounters: BTreeMap<InternId, EncounterDef>,
    /// How well the ships hit each other: by the vehicle and the pilot that attack, by the
    /// vehicle that is attacked, and by its pilot, which is [`InternId::NONE`] when the record
    /// is for all of them. Each has the name of its record.
    duels: BTreeMap<[InternId; 4], (String, DuelRecord)>,
    /// The fight for each module that has one, by the name of the module in small
    /// letters.
    fought: BTreeMap<String, InternId>,
    paths: BTreeMap<InternId, PathDef>,
    pub(crate) mounts: BTreeMap<InternId, MountDef>,
    /// The mount for each creature, by the name of the creature's template in
    /// small letters.
    ridden: BTreeMap<String, InternId>,
    sensors: Sensors,
    details: Details,
    sensor_changes: Chain<dyn SensorChange>,
    detail_changes: Chain<dyn DetailChange>,
    damage: Damage,
    costs: Vec<ModelCost>,
    has_part_hooks: bool,
    /// Whether any part changes something by chance.
    pub(crate) has_rolls: bool,
    /// The hardpoint of the part below, for each place on a part.
    pub(crate) on_parts: BTreeMap<InternId, InternId>,
    has_planners: bool,
    has_scripts: bool,
    guides: Guides,
    /// The names of all hardpoints and seats, by their numbers.
    words: BTreeMap<InternId, String>,
}

/// What guides the missiles of each guidance record that names a guide.
#[derive(Clone, Default)]
struct Guides(BTreeMap<InternId, Arc<dyn MissileGuide>>);

impl fmt::Debug for Guides {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names = self.0.values().map(|guide| guide.id());
        f.debug_list().entries(names).finish()
    }
}

/// The sensor rules of a build.
#[derive(Clone)]
struct Sensors(Arc<dyn SensorRules>);

impl Default for Sensors {
    fn default() -> Self {
        Self(Arc::new(PlainSensors))
    }
}

impl fmt::Debug for Sensors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Sensors")
    }
}

/// The detail policy of a build.
#[derive(Clone)]
struct Details(Arc<dyn DetailPolicy>);

impl Default for Details {
    fn default() -> Self {
        Self(Arc::new(NearestFirst))
    }
}

impl fmt::Debug for Details {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Details")
    }
}

/// What hits do in a build.
#[derive(Clone)]
struct Damage(Arc<dyn DamageRules>);

impl Default for Damage {
    fn default() -> Self {
        Self(Arc::new(PlainDamage))
    }
}

impl fmt::Debug for Damage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Damage")
    }
}

impl VehicleCatalog {
    /// The colour that a craft with these parts is painted in. A destroyed part has no paint
    /// any more.
    pub fn paint(&self, systems: &CraftSystems) -> Option<[f32; 3]> {
        let mut whole = (systems.parts.iter()).filter(|part| part.integrity > 0);
        whole.find_map(|part| self.part(part.part)?.record.paint)
    }

    /// Whether a vehicle or an object has a script for an event.
    pub fn has_scripts(&self) -> bool {
        self.has_scripts
    }

    /// The names of all scripts for the events of vehicles and objects.
    pub fn scripts(&self) -> Vec<String> {
        let named = (self.vehicles()).flat_map(|vehicle| vehicle.record.scripts.values());
        let scripts: BTreeSet<&String> = named.collect();
        scripts.into_iter().cloned().collect()
    }

    /// Reads and checks `records`, which are the ids and the merged fields. The
    /// records of other kinds are left out. Every wrong record is reported, and
    /// not only the first one.
    pub fn build<'a>(
        records: impl IntoIterator<Item = (&'a str, &'a Value)>,
        models: &VehicleModels,
        shapes: &Shapes,
    ) -> Result<Self, Vec<CatalogError>> {
        let mut catalog = Self::default();
        if let Some(sensors) = &models.sensors {
            catalog.sensors = Sensors(Arc::clone(sensors));
        }
        if let Some(details) = &models.details {
            catalog.details = Details(Arc::clone(details));
        }
        if let Some(damage) = &models.damage {
            catalog.damage = Damage(Arc::clone(damage));
        }
        catalog.sensor_changes.clone_from(&models.sensor_changes);
        catalog.detail_changes.clone_from(&models.detail_changes);
        catalog.costs.clone_from(&models.costs);
        let mut errors = Vec::new();
        let mut names: BTreeMap<InternId, &str> = BTreeMap::new();
        let mut wrong = BTreeSet::new();
        let mut path_places = 0;
        for (name, value) in records {
            let kind = (name.split_once(':'))
                .and_then(|(_, path)| path.split_once('/'))
                .map_or("", |(kind, _)| kind);
            let id = InternId::of(name);
            if let Some(other) = names.insert(id, name).filter(|other| *other != name) {
                errors.push(CatalogError {
                    record: name.to_string(),
                    field: FieldError::new(
                        "",
                        format!("its name gets the same number as `{other}`. Give it another name"),
                    ),
                });
                continue;
            }
            let read = match kind {
                VEHICLE => vehicle(id, name, value, shapes).map(|vehicle| {
                    catalog.vehicles.insert(id, vehicle);
                }),
                OBJECT => object(id, name, value, shapes).map(|object| {
                    catalog.vehicles.insert(id, object);
                }),
                HANDLING => tuning(id, name, value, models).map(|tuning| {
                    catalog.tunings.insert(id, tuning);
                }),
                PART => part(id, name, value, &models.part_hooks).map(|part| {
                    catalog.parts.insert(id, part);
                }),
                PILOT => pilot(id, name, value, models).map(|pilot| {
                    catalog.pilots.insert(id, pilot);
                }),
                GUNNER => GunnerDef::read(id, name, value, &models.policies).map(|gunner| {
                    catalog.gunners.insert(id, gunner);
                }),
                FORMATION => FormationRecord::checked(value).map(|formation| {
                    catalog.formations.insert(id, (name.to_string(), formation));
                }),
                FURNITURE => FurnitureRecord::read(value, "").and_then(|piece| {
                    piece.check()?;
                    catalog.furniture.insert(id, piece);
                    Ok(())
                }),
                ENCOUNTER => EncounterDef::read(id, name, value).map(|encounter| {
                    catalog.encounters.insert(id, encounter);
                }),
                DUEL => (DuelRecord::read(value, "")).and_then(|duel| catalog.add_duel(name, duel)),
                SHOT => shot(id, name, value).map(|shot| {
                    catalog.shots.insert(id, shot);
                }),
                DAMAGE_TYPE => DamageTypeRecord::read(value, "").map(|kind| {
                    catalog.damage_types.insert(id, kind);
                }),
                GUIDANCE => GuidanceRecord::checked(value).and_then(|guidance| {
                    if let Some(name) = &guidance.guide {
                        let guide =
                            function_of("guide", "guide of missiles", name, &models.guides)?;
                        catalog.guides.0.insert(id, Arc::clone(guide));
                    }
                    catalog.guidances.insert(id, guidance);
                    Ok(())
                }),
                PATH => PathDef::read(id, name, value).and_then(|path| {
                    path_places += path.places();
                    if path_places > MOST_PLACES_IN_ALL {
                        let says = format!(
                            "with this one, the curves of all paths have {path_places} places, and they can have {MOST_PLACES_IN_ALL} together"
                        );
                        return Err(FieldError::new("points", says));
                    }
                    catalog.paths.insert(id, path);
                    Ok(())
                }),
                LOADOUT => LoadoutDef::read(id, name, value).map(|loadout| {
                    catalog.loadouts.insert(id, loadout);
                }),
                MOUNT => MountDef::read(id, name, value).map(|mount| {
                    catalog.mounts.insert(id, mount);
                }),
                _ => Ok(()),
            };
            if let Err(field) = read {
                wrong.insert(id);
                errors.push(CatalogError {
                    record: name.to_string(),
                    field,
                });
            }
        }
        catalog.vehicles.settle();
        catalog.tunings.settle();
        catalog.parts.settle();
        catalog.has_part_hooks = catalog.parts.values().any(|part| part.hook.is_some());
        catalog.has_rolls = catalog.parts.values().any(|part| !part.rolled.is_empty());
        catalog.has_planners = (catalog.pilots.values()).any(|pilot| pilot.planner.is_some());
        catalog.shots.settle();
        if catalog.damage_types.len() > MOST_DAMAGE_TYPES {
            let last = (names.iter())
                .filter(|(id, _)| catalog.damage_types.contains_key(id))
                .map(|(_, name)| *name)
                .max();
            errors.push(CatalogError {
                record: last.unwrap_or("").to_string(),
                field: FieldError::new(
                    "",
                    format!(
                        "there are {} damage types, and a game can have {MOST_DAMAGE_TYPES}",
                        catalog.damage_types.len()
                    ),
                ),
            });
        }
        errors.extend(catalog.name_the_ridden());
        errors.extend(catalog.name_the_fought());
        errors.extend(catalog.furnish(&wrong));
        errors.extend(catalog.grow(&wrong));
        errors.extend(catalog.loose_ends(&wrong));
        if errors.is_empty() {
            catalog.find_rest_heights();
            catalog.gather_words();
            catalog.has_scripts = !catalog.scripts().is_empty();
            Ok(catalog)
        } else {
            errors.sort_by(|a, b| a.record.cmp(&b.record));
            Err(errors)
        }
    }

    fn add_duel(&mut self, name: &str, duel: DuelRecord) -> Result<(), FieldError> {
        let all = [
            ("pass", &duel.pass),
            ("open", &duel.open),
            ("busy", &duel.busy),
            ("held", &duel.held),
            ("late", &duel.late),
            ("duel", &duel.duel),
            ("chase", &duel.chase),
            ("beside", &duel.beside),
        ];
        for (kind, hits) in all {
            let Some(hits) = hits else { continue };
            let wrong = |field: &str, says: String| Err(FieldError::new(join(kind, field), says));
            if !(0.0..=1_000_000.0).contains(&hits.points) {
                let says = format!("it is {}, and it must be 0 to 1000000", hits.points);
                return wrong("points", says);
            }
            if !(1.0..=1_000_000.0).contains(&hits.hit) {
                let says = format!("it is {}, and it must be 1 to 1000000", hits.hit);
                return wrong("hit", says);
            }
            if !(hits.runs.iter()).all(|size| (hits.hit..=1_000_000.0).contains(size)) {
                let says = format!(
                    "it is {:?}, and a run takes away at least the points of one hit, which \
                     are {}, and at most 1000000",
                    hits.runs, hits.hit
                );
                return wrong("runs", says);
            }
            if !(hits.lasts.iter()).all(|time| (0.0..=1_000.0).contains(time)) {
                let says = format!("it is {:?}, and each time must be 0 to 1000", hits.lasts);
                return wrong("lasts", says);
            }
        }
        let times = [
            ("turn_s", duel.turn_s, 0.0),
            ("meet_s", duel.meet_s, 0.0),
            ("keeps_s", duel.keeps_s, 1.0),
        ];
        for (field, time, least) in times {
            if !(least..=100_000.0).contains(&time) {
                let says = format!("it is {time}, and it must be {least} to 100000");
                return Err(FieldError::new(field, says));
            }
        }
        let [ship, pilot, target] =
            [&duel.ship, &duel.pilot, &duel.target].map(|name| InternId::of(name));
        let against = duel.against.as_deref().map_or(InternId::NONE, InternId::of);
        let key = [ship, pilot, target, against];
        let known = self.duels.insert(key, (name.to_string(), duel));
        known.map_or(Ok(()), |(other, _)| {
            let says = format!("`{other}` has the same ships and the same pilots");
            Err(FieldError::new("ship", says))
        })
    }

    /// How well a vehicle with a pilot hits another one, when a record says so. Each of the two
    /// is a vehicle and its pilot. A record that names the pilot of the target counts before one
    /// that names none.
    pub fn duel(
        &self,
        (ship, pilot): (InternId, InternId),
        (target, against): (InternId, InternId),
    ) -> Option<&DuelRecord> {
        let of = |against: InternId| self.duels.get(&[ship, pilot, target, against]);
        let (_, duel) = of(against).or_else(|| of(InternId::NONE))?;
        Some(duel)
    }

    /// The pilots of the vehicle `ship` for whom a record says how well they hit the vehicle
    /// `target`, whoever flies that one.
    pub fn duelists(
        &self,
        ship: InternId,
        target: InternId,
    ) -> impl Iterator<Item = InternId> + '_ {
        let (first, last) = (InternId(0), InternId(u64::MAX));
        let of_ship = self
            .duels
            .range([ship, first, first, first]..=[ship, last, last, last]);
        let of_target =
            of_ship.filter(move |(ends, _)| ends[2] == target && ends[3] == InternId::NONE);
        of_target.map(|(ends, _)| ends[1])
    }

    fn find_rest_heights(&mut self) {
        for vehicle in self.vehicles.values_mut() {
            let tuning = self.tunings.get(vehicle.tuning(Medium::Air));
            let height =
                tuning.and_then(|tuning| tuning.model.rest_height(&tuning.numbers, vehicle));
            vehicle.rest_height = height.unwrap_or(0.0);
        }
    }

    /// Makes the rooms inside of the ships. The records in `faulty` are left out, because each
    /// of them has a message of its own already.
    fn furnish(&mut self, faulty: &BTreeSet<InternId>) -> Vec<CatalogError> {
        let mut errors = Vec::new();
        let mut in_all = 0;
        for vehicle in self.vehicles.values_mut() {
            let room = vehicle.record.inside.as_ref();
            let Some(record) = room.filter(|inside| inside.area.is_none()) else {
                continue;
            };
            let built = record.build(&self.furniture, |id| faulty.contains(&id));
            in_all += built.as_ref().map_or(0, Inside::size);
            match built {
                Ok(_) if in_all > MOST_IN_ALL => {
                    let says = format!(
                        "with this one, the insides of all ships have {in_all} boxes and shapes, and they can have {MOST_IN_ALL} together"
                    );
                    errors.push(CatalogError {
                        record: vehicle.name.clone(),
                        field: FieldError::new("inside", says),
                    });
                    break;
                }
                Ok(inside) => vehicle.inside = Some(Arc::new(inside)),
                Err(field) => errors.push(CatalogError {
                    record: vehicle.name.clone(),
                    field,
                }),
            }
        }
        errors
    }

    /// Finds the mount of each creature. A creature can have only one.
    fn name_the_ridden(&mut self) -> Vec<CatalogError> {
        let mut errors = Vec::new();
        for (id, mount) in &self.mounts {
            for creature in &mount.record.creatures {
                let creature = creature.trim().to_ascii_lowercase();
                let before = self.ridden.insert(creature.clone(), *id);
                if let Some(other) = before.and_then(|other| self.mounts.get(&other)) {
                    errors.push(CatalogError {
                        record: mount.seats.name.clone(),
                        field: FieldError::new(
                            "creatures",
                            format!("`{creature}` is in `{}` already", other.seats.name),
                        ),
                    });
                }
            }
        }
        errors
    }

    /// Finds the fight of each module. A module can have only one.
    fn name_the_fought(&mut self) -> Vec<CatalogError> {
        let mut errors = Vec::new();
        for (id, encounter) in &self.encounters {
            for module in &encounter.record.replaces {
                let module = module.trim().to_ascii_lowercase();
                let before = self.fought.insert(module.clone(), *id);
                let other = before.filter(|other| other != id);
                if let Some(other) = other.and_then(|other| self.encounters.get(&other)) {
                    errors.push(CatalogError {
                        record: encounter.name.clone(),
                        field: FieldError::new(
                            "replaces",
                            format!("`{module}` is in `{}` already", other.name),
                        ),
                    });
                }
            }
        }
        errors
    }

    /// The names in vehicles that lead to no record, and the parts that do not
    /// fit. The records in `faulty` exist and are left out, because each of them
    /// has a message of its own already.
    fn loose_ends(&self, faulty: &BTreeSet<InternId>) -> Vec<CatalogError> {
        let mut errors = Vec::new();
        let there = |id: InternId, known: bool| known || faulty.contains(&id);
        // Whether the part that does not fit is one of the records with a mistake.
        let is_faulty = |parts: &PartNames, misfit: &Misfit| {
            let part = parts.get(&misfit.hardpoint).map(|part| InternId::of(part));
            part.is_some_and(|part| faulty.contains(&part))
        };
        for part in self.parts.values() {
            if let (Some(id), Some(pod)) = (part.pod, &part.record.pod) {
                let vehicle = self.vehicles.get(id);
                let says = match vehicle {
                    None if faulty.contains(&id) => None,
                    None => Some(format!("there is no vehicle record `{pod}`")),
                    Some(vehicle) if vehicle.seats.is_empty() => {
                        Some(format!("`{pod}` has no seat for anybody"))
                    }
                    Some(_) => None,
                };
                errors.extend(says.map(|says| CatalogError {
                    record: part.name.clone(),
                    field: FieldError::new("pod", says),
                }));
            }
            let Some(gun) = &part.record.gun else {
                continue;
            };
            let id = InternId::of(&gun.shot);
            if !there(id, self.shots.contains_key(id)) {
                errors.push(CatalogError {
                    record: part.name.clone(),
                    field: FieldError::new(
                        "gun.shot",
                        format!("there is no shot record `{}`", gun.shot),
                    ),
                });
            }
        }
        for shot in self.shots.values() {
            let mut wrong = |field: &str, says: String| {
                errors.push(CatalogError {
                    record: shot.name.clone(),
                    field: FieldError::new(field, says),
                });
            };
            if let Some(kind) = &shot.record.damage_type {
                let id = InternId::of(kind);
                if !there(id, self.damage_types.contains_key(&id)) {
                    wrong(
                        "damage_type",
                        format!("there is no damage type record `{kind}`"),
                    );
                }
            }
            if let Some(guidance) = &shot.record.guidance {
                let id = InternId::of(guidance);
                if !there(id, self.guidances.contains_key(&id)) {
                    wrong(
                        "guidance",
                        format!("there is no guidance record `{guidance}`"),
                    );
                }
            }
        }
        for ([ship, pilot, target, against], (name, duel)) in &self.duels {
            let other = (duel.against.as_ref()).map(|text| ("against", "pilot", *against, text));
            let names = [
                ("ship", "vehicle", *ship, &duel.ship),
                ("pilot", "pilot", *pilot, &duel.pilot),
                ("target", "vehicle", *target, &duel.target),
            ];
            for (field, kind, id, text) in names.into_iter().chain(other) {
                let is_known = match kind {
                    "pilot" => self.pilots.contains_key(&id),
                    _ => self.vehicles.contains_key(id),
                };
                if !there(id, is_known) {
                    errors.push(CatalogError {
                        record: name.clone(),
                        field: FieldError::new(
                            field,
                            format!("there is no {kind} record `{text}`"),
                        ),
                    });
                }
            }
        }
        for vehicle in self.vehicles.values() {
            let mut wrong = |path: String, says: String| {
                errors.push(CatalogError {
                    record: vehicle.name.clone(),
                    field: FieldError::new(path, says),
                });
            };
            for (_, medium, name) in vehicle.record.tuning.of_media() {
                let Some(name) = name else { continue };
                let id = InternId::of(name);
                match self.tunings.get(id) {
                    None if faulty.contains(&id) => {}
                    None => wrong(
                        format!("tuning.{medium}"),
                        format!("there is no handling record `{name}`"),
                    ),
                    Some(tuning) => {
                        if let Err((field, says)) = tuning.model.fits(vehicle) {
                            wrong(field.into(), says);
                        }
                    }
                }
            }
            if let Some(name) = &vehicle.record.path
                && !there(vehicle.path, self.paths.contains_key(&vehicle.path))
            {
                wrong("path".into(), format!("there is no path record `{name}`"));
            }
            let pilots = [
                ("autopilot", &vehicle.record.autopilot),
                ("helmsman", &vehicle.record.helmsman),
            ];
            for (field, name) in pilots {
                let Some(name) = name else { continue };
                let id = InternId::of(name);
                if !there(id, self.pilots.contains_key(&id)) {
                    wrong(field.into(), format!("there is no pilot record `{name}`"));
                }
            }
            if let Some(name) = &vehicle.record.adrift {
                let id = InternId::of(name);
                let object = self.vehicle(id).filter(|object| object.object.is_some());
                if !there(id, object.is_some_and(|object| !object.seats.is_empty())) {
                    let says = format!("there is no object record `{name}` with a seat");
                    wrong("adrift".into(), says);
                }
            }
            for misfit in self.misfits(vehicle, &vehicle.record.loadout) {
                if !is_faulty(&vehicle.record.loadout, &misfit) {
                    wrong(place_of("loadout", &misfit), misfit.says);
                }
            }
        }
        for mount in self.mounts.values() {
            for misfit in self.misfits(&mount.seats, &mount.record.loadout) {
                if !is_faulty(&mount.record.loadout, &misfit) {
                    errors.push(CatalogError {
                        record: mount.seats.name.clone(),
                        field: FieldError::new(place_of("loadout", &misfit), misfit.says),
                    });
                }
            }
        }
        for vehicle in self.with_seats() {
            for seat in &vehicle.seats {
                let Some(name) = &seat.record.crew else {
                    continue;
                };
                let id = InternId::of(name);
                if !there(id, self.gunners.contains_key(&id)) {
                    errors.push(CatalogError {
                        record: vehicle.name.clone(),
                        field: FieldError::new(
                            join(&join("seats", &seat.name), "crew"),
                            format!("there is no gunner record `{name}`"),
                        ),
                    });
                }
            }
        }
        for encounter in self.encounters.values() {
            let loose = encounter.loose_ends(self, |id| faulty.contains(&id));
            errors.extend(loose.into_iter().map(|field| CatalogError {
                record: encounter.name.clone(),
                field,
            }));
        }
        for loadout in self.loadouts.values() {
            let mut wrong = |path: String, says: String| {
                errors.push(CatalogError {
                    record: loadout.name.clone(),
                    field: FieldError::new(path, says),
                });
            };
            let Some(vehicle) = self.vehicle(loadout.vehicle) else {
                if !faulty.contains(&loadout.vehicle) {
                    let name = &loadout.record.vehicle;
                    wrong(
                        "vehicle".into(),
                        format!("there is no vehicle record `{name}`"),
                    );
                }
                continue;
            };
            if vehicle.object.is_some() {
                let says = format!("`{}` is an object, which has no parts", vehicle.name);
                wrong("vehicle".into(), says);
            }
            for misfit in self.misfits(vehicle, &loadout.record.parts) {
                if !is_faulty(&loadout.record.parts, &misfit) {
                    wrong(place_of("parts", &misfit), misfit.says);
                }
            }
        }
        errors
    }

    pub fn is_empty(&self) -> bool {
        self.vehicles.is_empty()
            && self.tunings.is_empty()
            && self.parts.is_empty()
            && self.mounts.is_empty()
    }

    /// The mount with the record `id`.
    pub fn mount(&self, id: InternId) -> Option<&MountDef> {
        self.mounts.get(&id)
    }

    /// Whether a part has a function of a mod.
    pub fn has_part_hooks(&self) -> bool {
        self.has_part_hooks
    }

    /// Whether a function of a mod plans for some AI pilots.
    pub fn has_planners(&self) -> bool {
        self.has_planners
    }

    /// What guides the missiles of `shot` instead of the engine, with the number of their
    /// guidance record.
    pub fn guide(&self, shot: &ShotDef) -> Option<(InternId, &Arc<dyn MissileGuide>)> {
        let id = shot.guidance?;
        Some((id, self.guides.0.get(&id)?))
    }

    /// Whether something guides missiles instead of the engine.
    pub fn has_guides(&self) -> bool {
        !self.guides.0.is_empty()
    }

    /// The mount that a creature with the template `creature` is.
    pub fn mount_of(&self, creature: &str) -> Option<&MountDef> {
        if self.ridden.is_empty() {
            return None;
        }
        let known = self.ridden.get(creature);
        self.mount(*known.or_else(|| self.ridden.get(&creature.trim().to_ascii_lowercase()))?)
    }

    pub fn mounts(&self) -> impl Iterator<Item = &MountDef> {
        self.mounts.values()
    }

    /// The templates of all creatures that can be ridden. One of them can come into any area with
    /// its rider.
    pub fn ridden(&self) -> impl Iterator<Item = String> {
        self.ridden.keys().cloned()
    }

    /// Whether the keys for left and right turn a craft with this body. Those of
    /// a ship push it to the side.
    pub fn side_keys_turn(&self, body: &CraftBody) -> bool {
        self.mounts.contains_key(&body.class)
            || (self.tuning(body.tuning)).is_some_and(|tuning| tuning.model.side_keys_turn())
    }

    /// Whether a craft with this body flies, so that it can steer itself.
    pub fn flies(&self, body: &CraftBody) -> bool {
        (self.tuning(body.tuning)).is_some_and(|tuning| tuning.model.flies())
    }

    /// What the part `id` fires, if it is a gun.
    pub fn gun(&self, id: InternId) -> Option<Gun<'_>> {
        let part = self.part(id)?;
        let gun = part.record.gun.as_ref()?;
        Some(Gun {
            interval_ms: gun.interval_ms,
            spread_deg: gun.spread_deg,
            shot: self.shot(part.fires?)?,
        })
    }

    /// What the sensors of the crafts find.
    pub fn sensors(&self) -> &dyn SensorRules {
        &*self.sensors.0
    }

    /// Which crafts of a large battle keep full detail.
    pub fn details(&self) -> &dyn DetailPolicy {
        &*self.details.0
    }

    /// The mods that change what the sensors of the crafts find.
    pub fn sensor_changes(&self) -> &Chain<dyn SensorChange> {
        &self.sensor_changes
    }

    /// The mods that change which crafts keep full detail.
    pub fn detail_changes(&self) -> &Chain<dyn DetailChange> {
        &self.detail_changes
    }

    /// What the models of mods cost.
    pub fn costs(&self) -> &[ModelCost] {
        &self.costs
    }

    /// What hits do to the crafts.
    pub fn damage(&self) -> &dyn DamageRules {
        &*self.damage.0
    }

    pub fn pilot(&self, id: InternId) -> Option<&PilotDef> {
        self.pilots.get(&id)
    }

    pub fn pilots(&self) -> impl Iterator<Item = &PilotDef> {
        self.pilots.values()
    }

    pub fn gunner(&self, id: InternId) -> Option<&GunnerDef> {
        self.gunners.get(&id)
    }

    /// The gunner who fires the guns of the seat `nth` when no player does. `state` is the same
    /// seat of a vehicle in the game. A mod or a script can choose another gunner for it.
    pub fn gunner_in(
        &self,
        vehicle: &VehicleDef,
        (nth, state): (usize, &SeatState),
    ) -> Option<&GunnerDef> {
        let of_record = vehicle.seats.get(nth)?.gunner;
        let chosen = state.gunner.and_then(|own| self.gunner(own));
        chosen.or_else(|| self.gunner(of_record))
    }

    pub fn formation(&self, id: InternId) -> Option<&FormationRecord> {
        self.formations.get(&id).map(|(_, formation)| formation)
    }

    /// The id of a record as a text, if it is a vehicle, a loadout, a pilot or a formation.
    pub fn name_of(&self, id: InternId) -> Option<&str> {
        let vehicle = self.vehicle(id).map(|vehicle| &vehicle.name);
        let name = (vehicle)
            .or_else(|| self.loadouts.get(&id).map(|loadout| &loadout.name))
            .or_else(|| self.pilots.get(&id).map(|pilot| &pilot.name))
            .or_else(|| self.formations.get(&id).map(|(name, _)| name));
        name.map(String::as_str)
    }

    fn gather_words(&mut self) {
        let mounts = self.mounts.values().map(|mount| &mount.seats);
        for vehicle in self.vehicles.values().chain(mounts) {
            let hardpoints = vehicle
                .hardpoints
                .iter()
                .map(|point| (point.id, &point.name));
            let seats = (vehicle.seats.iter()).map(|seat| (InternId::of(&seat.name), &seat.name));
            for (id, name) in hardpoints.chain(seats) {
                let word = self.words.entry(id);
                word.or_insert_with(|| name.clone());
            }
        }
    }

    /// The name of a hardpoint or a seat.
    pub fn word(&self, id: InternId) -> Option<&str> {
        self.words.get(&id).map(String::as_str)
    }

    /// The fights between ships, by rising id.
    pub fn encounters(&self) -> impl Iterator<Item = &EncounterDef> {
        self.encounters.values()
    }

    pub fn encounter(&self, id: InternId) -> Option<&EncounterDef> {
        self.encounters.get(&id)
    }

    /// The fight between ships that takes the place of the turret fight of `module`.
    pub fn encounter_in(&self, module: &str) -> Option<&EncounterDef> {
        if self.fought.is_empty() {
            return None;
        }
        self.encounters
            .get(self.fought.get(&module.to_ascii_lowercase())?)
    }

    pub fn shot(&self, id: InternId) -> Option<&ShotDef> {
        self.shots.get(id)
    }

    /// The kind of damage that `shot` does.
    pub fn damage_type(&self, shot: &ShotDef) -> Option<&DamageTypeRecord> {
        self.damage_types.get(&shot.damage_type?)
    }

    /// How `shot` follows a target, if it is a guided missile.
    pub fn guidance(&self, shot: &ShotDef) -> Option<&GuidanceRecord> {
        self.guidances.get(&shot.guidance?)
    }

    /// The vehicle with the record `id`. A mount is one too, with seats and
    /// without a hull.
    pub fn vehicle(&self, id: InternId) -> Option<&VehicleDef> {
        (self.vehicles.get(id)).or_else(|| self.mount(id).map(|mount| &mount.seats))
    }

    pub fn tuning(&self, id: InternId) -> Option<&Tuning> {
        self.tunings.get(id)
    }

    /// The escape pods that a craft with the record `vehicle` still has, in the order of
    /// the record: the place of each one on the craft, and the vehicle that it becomes.
    pub fn pods_left<'a>(
        &'a self,
        vehicle: &'a VehicleDef,
        systems: &CraftSystems,
    ) -> impl Iterator<Item = (&'a HardpointDef, &'a VehicleDef)> {
        vehicle.hardpoints.iter().filter_map(|hardpoint| {
            let mut fitted = systems.parts.iter();
            let part = fitted.find(|part| part.hardpoint == hardpoint.id)?;
            let pod = self.part(part.part)?.pod.filter(|_| part.integrity > 0)?;
            Some((hardpoint, self.vehicle(pod)?))
        })
    }

    pub fn part(&self, id: InternId) -> Option<&PartDef> {
        self.parts.get(id)
    }

    /// Every part, by the number of its record.
    pub fn parts(&self) -> impl Iterator<Item = &PartDef> {
        self.parts.values()
    }

    pub fn loadout(&self, id: InternId) -> Option<&LoadoutDef> {
        self.loadouts.get(&id)
    }

    /// Every set of parts that has a record of its own.
    pub fn loadouts(&self) -> impl Iterator<Item = &LoadoutDef> {
        self.loadouts.values()
    }

    /// The path that `vehicle` follows.
    pub fn path(&self, vehicle: &VehicleDef) -> Option<&PathDef> {
        self.paths.get(&vehicle.path)
    }

    /// Every vehicle, without the mounts.
    pub fn vehicles(&self) -> impl Iterator<Item = &VehicleDef> {
        self.vehicles.values()
    }

    /// Every vehicle, and then every mount in the form that vehicles have. All of them have seats.
    pub fn with_seats(&self) -> impl Iterator<Item = &VehicleDef> {
        let mounts = self.mounts.values().map(|mount| &mount.seats);
        self.vehicles.values().chain(mounts)
    }

    /// The seats and the dock ports that only members of a faction can use, whose faction or
    /// rank does not exist. `has_rank` says whether a faction has a rank with this name. Without
    /// a name it says whether the faction exists.
    pub fn unknown_factions(
        &self,
        has_rank: impl Fn(&str, Option<&str>) -> bool,
    ) -> Vec<CatalogError> {
        let mut errors = Vec::new();
        for vehicle in self.with_seats() {
            let seats =
                (vehicle.seats.iter()).map(|seat| (join("seats", &seat.name), seat.access()));
            let ports = (vehicle.hardpoints.iter())
                .map(|port| (join("hardpoints", &port.name), port.access()));
            for (path, access) in seats.chain(ports) {
                let Access::Members(faction, rank) = access else {
                    continue;
                };
                let (field, says) = match rank {
                    _ if !has_rank(faction, None) => {
                        ("faction", format!("there is no faction record `{faction}`"))
                    }
                    Some(rank) if !has_rank(faction, Some(rank)) => (
                        "rank",
                        format!("the faction `{faction}` has no rank `{rank}`"),
                    ),
                    _ => continue,
                };
                errors.push(CatalogError {
                    record: vehicle.name.clone(),
                    field: FieldError::new(join(&path, field), says),
                });
            }
        }
        errors
    }

    /// The seats with an animation of a mod that does not exist, as their pose or for getting in or
    /// out. `has` says whether there is an animation with this id. The name of an animation of the
    /// game has no colon.
    pub fn unknown_animations(&self, has: impl Fn(&str) -> bool) -> Vec<CatalogError> {
        let mut errors = Vec::new();
        for vehicle in self.with_seats() {
            for seat in &vehicle.seats {
                let SeatRecord {
                    pose, enter, leave, ..
                } = &seat.record;
                for (field, name) in [("pose", pose), ("enter", enter), ("leave", leave)] {
                    let Some(name) = name.as_ref().filter(|name| name.contains(':')) else {
                        continue;
                    };
                    if !has(name) {
                        errors.push(CatalogError {
                            record: vehicle.name.clone(),
                            field: FieldError::new(
                                join(&join("seats", &seat.name), field),
                                format!("there is no animation record `{name}`"),
                            ),
                        });
                    }
                }
            }
        }
        errors
    }

    /// A new `vehicle` that stands still at `body`, with nobody in it and the
    /// parts of its record. `number` gives each part its permanent number.
    pub fn new_craft(
        &self,
        vehicle: &VehicleDef,
        body: RigidState,
        medium: Medium,
        number: impl FnMut() -> PartInstanceId,
    ) -> CraftState {
        self.craft_with((vehicle, &vehicle.record.loadout), body, medium, number)
    }

    /// [`Self::new_craft`] with other parts. They have to fit
    /// ([`Self::misfits`]).
    pub fn craft_with(
        &self,
        (vehicle, parts): (&VehicleDef, &PartNames),
        body: RigidState,
        medium: Medium,
        number: impl FnMut() -> PartInstanceId,
    ) -> CraftState {
        let parts = fitted(vehicle, parts, number);
        let has_systems = vehicle.record.hull_points > 0 || !vehicle.hardpoints.is_empty();
        let systems = has_systems.then(|| {
            let mut systems = CraftSystems {
                parts,
                hull: vehicle.record.hull_points,
                pips: BALANCED,
                ..CraftSystems::default()
            };
            let points = self.shield(&systems, &PartRules::default()).points;
            systems.shields[..vehicle.sides()].fill(points);
            systems
        });
        let seats: Vec<SeatState> = (0..vehicle.seats.len())
            .map(|nth| SeatState {
                aim: vehicle.first_aim(nth),
                ..SeatState::default()
            })
            .collect();
        let mut state = CraftState {
            body: Some(CraftBody::new(vehicle.id, vehicle.tuning(medium), body)),
            seats: (!seats.is_empty()).then_some(Seats(seats)),
            systems,
            stats: None,
            attached: None,
            pilot: None,
            missile: None,
            helm: None,
            travel: None,
            charts: None,
            tow: None,
            route: None,
            object: vehicle.object.as_ref().map(|_| SpaceObject::default()),
        };
        let body = state.body.as_ref();
        state.stats = body.and_then(|body| {
            let systems = state.systems.as_ref();
            self.stats(body, systems, Load::default(), &PartRules::default())
        });
        state
    }

    /// What moves on a craft with this body besides the body itself.
    pub fn moving(&self, body: &CraftBody) -> Moving {
        let known = self.vehicle(body.class).zip(self.tuning(body.tuning));
        known.map_or_else(Moving::default, |(vehicle, tuning)| {
            tuning.model.moving(body, &tuning.numbers, vehicle)
        })
    }

    /// What a craft with this body and these parts can do now: the numbers of its
    /// tuning, changed by its parts, its crew and its cargo. A craft without a tuning has
    /// none.
    pub fn stats(
        &self,
        body: &CraftBody,
        systems: Option<&CraftSystems>,
        load: Load,
        rules: &PartRules,
    ) -> Option<CraftStats> {
        let (vehicle, stats) = match self.mount(body.class) {
            Some(mount) => (&mount.seats, mount.stats()),
            None => {
                let (vehicle, tuning) = (self.vehicle(body.class)?, self.tuning(body.tuning)?);
                (vehicle, tuning.model.stats(&tuning.numbers, vehicle))
            }
        };
        let stats = CraftStats { load, ..stats };
        let changes =
            |systems: &&CraftSystems| !systems.parts.is_empty() || !systems.effects.is_empty();
        Some(match systems.filter(changes) {
            Some(systems) => self.tuned(vehicle, stats, systems, rules),
            None if load == Load::default() => stats,
            None => self.tuned(vehicle, stats, &CraftSystems::default(), rules),
        })
    }
}

/// The field of a record that a part which does not fit is in.
fn place_of(field: &str, misfit: &Misfit) -> String {
    if misfit.hardpoint.is_empty() {
        field.into()
    } else {
        join(field, &misfit.hardpoint)
    }
}

fn vehicle(
    id: InternId,
    name: &str,
    value: &Value,
    shapes: &Shapes,
) -> Result<VehicleDef, FieldError> {
    let mut record = VehicleRecord::read(value, "")?;
    scripts::check(&mut record.scripts, &scripts::OF_VEHICLES)?;
    crate::workshop::check(&record)?;
    crate::outside::check(&record.outside)?;
    shaped(id, name, record, shapes)
}

/// Checks `record` and finds its baked shapes.
pub(crate) fn shaped(
    id: InternId,
    name: &str,
    record: VehicleRecord,
    shapes: &Shapes,
) -> Result<VehicleDef, FieldError> {
    let mut own = Vec::new();
    at_most(
        "collision",
        "files",
        record.collision.len(),
        MOST_SHAPE_FILES,
    )?;
    for (at, file) in record.collision.iter().enumerate() {
        let shape = shapes.get(file).ok_or_else(|| {
            FieldError::new(
                format!("collision[{at}]"),
                format!(
                    "there is no file `{file}`. `my_mod:collision/station` is the file `collision/station.{EXTENSION}` of the mod `my_mod`"
                ),
            )
        })?;
        own.push(shape.clone());
    }
    let bounds = bounds(&record, &own);
    let mut vehicle = with_seats(id, name, record, bounds)?;
    for shape in &own {
        let (least, most) = shape.bounds();
        let far: [f32; 3] = std::array::from_fn(|axis| fmax(most[axis], -least[axis]));
        let far = (far[0] * far[0] + far[1] * far[1] + far[2] * far[2]).sqrt();
        vehicle.reach = fmax(vehicle.reach, far);
    }
    if !own.is_empty() {
        vehicle.ball = None;
    }
    vehicle.shapes = own;
    Ok(vehicle)
}

fn not_negative(field: &str, number: f32) -> Result<(), FieldError> {
    if number >= 0.0 {
        return Ok(());
    }
    Err(FieldError::new(
        field,
        format!("it is {number} and cannot be less than 0"),
    ))
}

/// Checks `record`. `bounds` is the box around the vehicle.
pub(crate) fn with_seats(
    id: InternId,
    name: &str,
    record: VehicleRecord,
    bounds: ([f32; 3], [f32; 3]),
) -> Result<VehicleDef, FieldError> {
    let positive = |path: &str, value: f32| {
        (value > 0.0)
            .then_some(())
            .ok_or_else(|| FieldError::new(path, format!("it is {value} and must be more than 0")))
    };
    positive("mass_kg", record.mass_kg)?;
    at_most("hull", "boxes", record.hull.len(), MOST_HULL_BOXES)?;
    for (at, hull) in record.hull.iter().enumerate() {
        for half in hull.half {
            positive(&format!("hull[{at}].half"), half)?;
        }
    }
    for (field, number) in [
        ("sensors_m", record.sensors_m),
        ("signature", record.signature),
    ] {
        not_negative(field, number)?;
    }
    if let Some(inside) = &record.inside {
        inside.check()?;
    }
    if record.hull_points < 0 {
        return Err(FieldError::new(
            "hull_points",
            "a hull cannot have fewer than 0 points",
        ));
    }
    let least = record.least_hull_points;
    if least < 0 || least > record.hull_points {
        return Err(FieldError::new(
            "least_hull_points",
            "it cannot be less than 0 or more than `hull_points`",
        ));
    }
    if least > 0 && record.disabled_by == DisabledBy::Parts {
        return Err(FieldError::new(
            "least_hull_points",
            "`disabled_by` is `parts`, so the vehicle would still be put out of action",
        ));
    }
    let mut seats: Vec<SeatDef> = (record.seats.iter())
        .map(|(name, seat)| SeatDef::new(name.clone(), seat.clone()))
        .collect();
    for seat in &seats {
        seat.check()?;
        let path = join(&join("seats", &seat.name), "exits");
        at_most(&path, "places", seat.record.exits.len(), MOST_EXITS)?;
        if seat.is_remote() && record.inside.is_some() {
            return Err(FieldError::new(
                join(&join("seats", &seat.name), "remote_m"),
                "the vehicle has an `inside`, and such a vehicle cannot have a seat from a distance",
            ));
        }
    }
    seats.sort_by(|a, b| (a.record.order, &a.name).cmp(&(b.record.order, &b.name)));
    if seats.len() > MAX_SEATS {
        return Err(FieldError::new(
            "seats",
            format!(
                "the vehicle has {} seats, and it can have {MAX_SEATS}",
                seats.len()
            ),
        ));
    }
    let mut hardpoints: Vec<HardpointDef> = (record.hardpoints.iter())
        .map(|(name, hardpoint)| HardpointDef {
            name: name.clone(),
            id: InternId::of(name),
            record: hardpoint.clone(),
            on: None,
        })
        .collect();
    hardpoints.sort_by(|a, b| (a.record.order, &a.name).cmp(&(b.record.order, &b.name)));
    if hardpoints.len() > MAX_PARTS {
        return Err(FieldError::new(
            "hardpoints",
            format!(
                "the vehicle has {} hardpoints, and it can have {MAX_PARTS}",
                hardpoints.len()
            ),
        ));
    }
    if let Some(most) = record.max_mass_kg {
        positive("max_mass_kg", most)?;
    }
    if record.breaks_up_empty && record.breaks_up_ms.is_none() {
        return Err(FieldError::new(
            "breaks_up_empty",
            "the vehicle also needs `breaks_up_ms`, which says how long it stays",
        ));
    }
    for hardpoint in &hardpoints {
        let path = join("hardpoints", &hardpoint.name);
        size(hardpoint.record.size, &path)?;
        for half in hardpoint.record.half.iter().flatten() {
            positive(&join(&path, "half"), *half)?;
        }
        if hardpoint.name.contains('/') {
            return Err(FieldError::new(
                path,
                "the name cannot have a `/`, because that stands for a place on a part",
            ));
        }
        if hardpoint.record.kinds.is_empty() {
            return Err(FieldError::new(
                join(&path, "kinds"),
                "the hardpoint takes no part, because the list is empty",
            ));
        }
        if hardpoint.record.door_at.is_some() && !hardpoint.is_ramp() {
            return Err(FieldError::new(
                join(&path, "door_at"),
                "only a hardpoint of the kind `ramp` has a door inside of the vehicle",
            ));
        }
        if hardpoint.record.enter_at.is_some() && !hardpoint.is_for(POD) {
            return Err(FieldError::new(
                join(&path, "enter_at"),
                "only a hardpoint of the kind `pod` has an escape pod to get into",
            ));
        }
        if hardpoint.record.breaches && !hardpoint.is_dock() {
            return Err(FieldError::new(
                join(&path, "breaches"),
                "only a hardpoint of the kind `dock` breaks through the hull of another vehicle",
            ));
        }
        if let Some(name) = &hardpoint.record.shut_by {
            let says = match crate::docking::component(name) {
                _ if !hardpoint.is_port() => {
                    "only a hardpoint of the kind `dock` or `breach` has a doorway to another vehicle"
                }
                None => {
                    "it is the ID of a mod and the name of its component, such as `my_mod:hatch`"
                }
                Some(_) => "",
            };
            if !says.is_empty() {
                return Err(FieldError::new(join(&path, "shut_by"), says));
            }
        }
        rank_has_faction(&path, (&hardpoint.record.faction, &hardpoint.record.rank))?;
        if hardpoint.record.faction.is_some() && !hardpoint.is_dock() {
            return Err(FieldError::new(
                join(&path, "faction"),
                "only a hardpoint of the kind `dock` asks who a ship belongs to",
            ));
        }
    }
    let inside = (record.inside.as_ref()).and_then(|inside| inside.area.as_ref());
    for (name, door) in inside.iter().flat_map(|area| &area.doors) {
        let path = join("inside.area.doors", name);
        let mut ways = hardpoints.iter().filter(|h| h.is_port() || h.is_ramp());
        let Some(way) = ways.find(|hardpoint| hardpoint.name == *name) else {
            return Err(FieldError::new(
                path,
                "the vehicle has no hardpoint of the kind `dock`, `breach` or `ramp` with this name",
            ));
        };
        if way.is_ramp() && door.module.is_some() {
            return Err(FieldError::new(
                join(&path, "module"),
                "a ramp leads into the area `module` of the inside",
            ));
        }
    }
    let area = (inside.and_then(InsideArea::ship)).and_then(|ship| {
        let origin = ship.rot.inverse().turn(ship.pos.metres()).map(|part| -part);
        let origin = CraftPos::from_metres(origin)?;
        Some([ship, RigidState::at(origin, ship.rot.inverse())])
    });
    let ramps = hardpoints.iter().filter(|h| h.is_ramp()).count();
    if ramps > MOST_RAMPS {
        return Err(FieldError::new(
            "hardpoints",
            format!("the vehicle has {ramps} ramps, and it can have {MOST_RAMPS}"),
        ));
    }
    for hardpoint in &hardpoints {
        if let Some(arc) = &hardpoint.record.arc {
            let path = join(&join("hardpoints", &hardpoint.name), "arc");
            (arc.checked()).map_err(|(field, says)| FieldError::new(join(&path, field), says))?;
        }
    }
    for seat in &seats {
        let path = join("seats", &seat.name);
        if let Some(channel) = seat.record.channels.iter().find(|own| !is_channel(own)) {
            let own = SEAT_CHANNELS.map(|own| format!("`{own}`")).join(", ");
            return Err(FieldError::new(
                join(&path, "channels"),
                format!(
                    "there is no channel `{channel}`. The engine has {own}. The channel of a mod \
                     begins with the ID of the mod, such as `my_mod:sensors`, and has only small \
                     letters"
                ),
            ));
        }
        let groups: Vec<u8> = seat.guns().collect();
        let mut fired = hardpoints
            .iter()
            .filter(|h| groups.contains(&h.record.group));
        if seat.controls(TURRET) && !fired.any(|hardpoint| hardpoint.record.arc.is_some()) {
            return Err(FieldError::new(
                join(&path, "channels"),
                "the seat has the channel `turret`, so one of the hardpoints whose guns it fires needs an `arc`",
            ));
        }
        if seat.record.crew.is_some() && groups.is_empty() {
            return Err(FieldError::new(
                join(&path, "crew"),
                "a gunner needs guns, and the seat has no channel such as `weapon.0`",
            ));
        }
        if seat.record.crew.is_some() && seat.steers() {
            return Err(FieldError::new(
                join(&path, "crew"),
                "the seat has the channel `flight`, and an AI pilot fires the guns of such a seat",
            ));
        }
        rank_has_faction(&path, (&seat.record.faction, &seat.record.rank))?;
        let has_work = seat.repairs() || !groups.is_empty() && !seat.steers();
        if seat.record.crew_skill.is_some() && !has_work {
            return Err(FieldError::new(
                join(&path, "crew_skill"),
                "a crew member without a body can fire guns and repair. The seat needs the channel `repair`, or a channel such as `weapon.0` without the channel `flight`",
            ));
        }
    }
    if (record.disconnect_by.as_deref())
        .is_some_and(|name| crate::docking::component(name).is_none())
    {
        return Err(FieldError::new(
            "disconnect_by",
            "it is the ID of a mod and the name of its component, such as `my_mod:away`",
        ));
    }
    if record.on_disconnect == DisconnectPolicy::Ai && record.autopilot.is_none() {
        return Err(FieldError::new(
            "autopilot",
            "`on_disconnect` is `ai`, so the vehicle needs the name of a pilot record here",
        ));
    }
    let can_break = |hardpoint: &HardpointDef| {
        hardpoint.record.required && hardpoint.record.half.is_some() && !hardpoint.is_way()
    };
    let needed = hardpoints.iter().filter(|h| h.record.required);
    if record.disabled_by == DisabledBy::Parts
        && (needed.clone().next().is_none() || !needed.clone().all(can_break))
    {
        return Err(FieldError::new(
            "disabled_by",
            "it is `parts`, so the vehicle needs hardpoints with `required = true`, and each of \
             them needs `half`, because a shot has to be able to hit the part",
        ));
    }
    let mut tuning = [InternId::NONE; MEDIA];
    for (medium, _, name) in record.tuning.of_media() {
        tuning[medium as usize] = name.map_or(InternId::NONE, InternId::of);
    }
    let hull: Vec<HitBox> = (record.hull.iter())
        .map(|hull| HitBox::new(hull.at, hull.half, hull.turn_deg))
        .collect();
    let targets: Vec<(usize, HitBox)> = (hardpoints.iter().enumerate())
        .filter(|(_, hardpoint)| !hardpoint.is_way())
        .filter_map(|(nth, hardpoint)| {
            let HardpointRecord { at, turn_deg, .. } = hardpoint.record;
            Some((nth, HitBox::new(at, hardpoint.record.half?, turn_deg)))
        })
        .collect();
    let wheels = wheels(&record)?;
    let reach = (hull.iter())
        .chain(targets.iter().map(|(_, target)| target))
        .fold(0.0, |reach, target| fmax(reach, target.reach()));
    let boxes = || hull.iter().chain(targets.iter().map(|(_, target)| target));
    let ball = (record.disabled_by != DisabledBy::Parts)
        .then(|| Ball::around(boxes))
        .flatten();
    Ok(VehicleDef {
        id,
        name: name.to_string(),
        seats,
        hardpoints,
        in_line: in_line(&wheels),
        wheels,
        path: record.path.as_deref().map_or(InternId::NONE, InternId::of),
        tuning,
        bounds,
        rest_height: 0.0,
        bumpers: bumpers(&record),
        hull,
        shapes: Vec::new(),
        targets,
        boxes_on_parts: 0,
        reach,
        ball,
        object: None,
        inside: None,
        area,
        record,
    })
}

/// The box around every box of the hull, also when these are turned. A vehicle
/// without a hull has the box around its shapes, and one without these has a box
/// of one metre.
fn bounds(record: &VehicleRecord, shapes: &[Arc<BoxTree>]) -> ([f32; 3], [f32; 3]) {
    let mut found: Option<([f32; 3], [f32; 3])> = None;
    let whole = |found: Option<([f32; 3], [f32; 3])>, (least, most): ([f32; 3], [f32; 3])| {
        Some(match found {
            None => (least, most),
            Some((low, high)) => (
                std::array::from_fn(|axis| fmin(low[axis], least[axis])),
                std::array::from_fn(|axis| fmax(high[axis], most[axis])),
            ),
        })
    };
    if record.hull.is_empty() {
        found = shapes
            .iter()
            .fold(None, |found, shape| whole(found, shape.bounds()));
    }
    for hull in &record.hull {
        let turn = turned(hull.turn_deg);
        // How far each of the three half sides of the turned box goes along the axes.
        let sides: [[f32; 3]; 3] = std::array::from_fn(|side| {
            let mut half = [0.0; 3];
            half[side] = hull.half[side];
            turn.turn_f32(half)
        });
        let reach: [f32; 3] =
            std::array::from_fn(|axis| sides.iter().map(|side| side[axis].abs()).sum());
        let least: [f32; 3] = std::array::from_fn(|axis| hull.at[axis] - reach[axis]);
        let most: [f32; 3] = std::array::from_fn(|axis| hull.at[axis] + reach[axis]);
        found = whole(found, (least, most));
    }
    found.unwrap_or(([-0.5; 3], [0.5; 3]))
}

/// Fills every box of the hull with spheres. They are as wide as the thinnest
/// side of the box, so a long bike gets a row of them and a flat ship a layer.
fn bumpers(record: &VehicleRecord) -> Vec<Bumper> {
    let mut found = Vec::new();
    for hull in &record.hull {
        let radius = fmin(fmin(hull.half[0], hull.half[1]), hull.half[2]);
        let count = hull.half.map(|half| {
            let needed = half / radius;
            let whole = needed as usize;
            (whole + usize::from(needed > whole as f32)).clamp(1, MOST_BUMPERS)
        });
        let turn = turned(hull.turn_deg);
        let middle = turn.inverse().turn_f32(hull.at.map(|at| -at));
        let nearest = turn.turn_f32(std::array::from_fn(|axis| {
            let room = hull.half[axis] - radius;
            fmax(fmin(middle[axis], room), -room)
        }));
        let over = std::array::from_fn(|axis| hull.at[axis] + nearest[axis]);
        for number in 0..count[0] * count[1] * count[2] {
            let place = [
                number % count[0],
                number / count[0] % count[1],
                number / count[0] / count[1],
            ];
            let inside: [f32; 3] = std::array::from_fn(|axis| {
                if count[axis] == 1 {
                    return 0.0;
                }
                let share = place[axis] as f32 / (count[axis] - 1) as f32;
                (2.0 * share - 1.0) * (hull.half[axis] - radius)
            });
            let inside = turn.turn_f32(inside);
            found.push(Bumper {
                at: std::array::from_fn(|axis| hull.at[axis] + inside[axis]),
                radius,
                over,
            });
        }
    }
    found
}

/// The rotation by these yaw, pitch and roll angles in degrees. A positive pitch
/// raises the nose, and a positive roll lowers the right side.
pub fn turned(degrees: [f32; 3]) -> DetQuat {
    let half = |axis: usize, about: [f64; 3]| {
        let (sin, cos) = collision::trig::sin_cos_deg(degrees[axis] * 0.5);
        DetQuat::about(about, f64::from(sin), f64::from(cos))
    };
    if degrees == [0.0; 3] {
        return DetQuat::IDENTITY;
    }
    half(0, [0.0, 0.0, 1.0])
        .after(half(1, [0.0, -1.0, 0.0]))
        .after(half(2, [1.0, 0.0, 0.0]))
}

/// Where a model stands on its vehicle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelPlace {
    /// Its origin, in metres from the middle of the vehicle.
    pub at: [f32; 3],
    pub turn: DetQuat,
}

impl ModelPlace {
    /// A place of the model, along the axes of the vehicle.
    pub fn of(&self, corner: [f32; 3]) -> [f32; 3] {
        let turned = self.turn.turn_f32(corner);
        std::array::from_fn(|axis| self.at[axis] + turned[axis])
    }
}

/// The place of a model by the record's `model_at` and `model_turn_deg`. The front
/// of the games' models is their Y axis, and that of a vehicle is its X axis.
pub fn model_place(at: [f32; 3], turn_deg: [f32; 3]) -> ModelPlace {
    let half = 0.5_f64.sqrt();
    let front = DetQuat::nearest([0.0, 0.0, -half, half]);
    ModelPlace {
        at,
        turn: turned(turn_deg).after(front),
    }
}

pub(crate) fn size(size: u8, path: &str) -> Result<(), FieldError> {
    if (1..=MOST_SIZE).contains(&size) {
        Ok(())
    } else {
        Err(FieldError::new(
            join(path, "size"),
            format!("it is {size}, and a size goes from 1 to {MOST_SIZE}"),
        ))
    }
}

/// What a part of `record` changes by chance.
fn rolled(record: &PartRecord) -> Result<Vec<(Stat, [i16; 2])>, FieldError> {
    let [least, most] = STAT_CHANGE;
    (record.rolled.iter())
        .map(|(name, [low, high])| {
            let at = join("rolled", name);
            let stat = Stat::named(name).ok_or_else(|| {
                let names: Vec<&str> = Stat::ALL.map(Stat::name).to_vec();
                let says = format!("there is no such number. The names are {}", listed(&names));
                FieldError::new(at.clone(), says)
            })?;
            if low > high || *low < least || *high > most {
                let says = format!(
                    "it goes from {low} to {high}. The first number is the smaller one, and both are from {least} to {most}"
                );
                return Err(FieldError::new(at, says));
            }
            Ok((stat, [*low as i16, *high as i16]))
        })
        .collect()
}

fn part(
    id: InternId,
    name: &str,
    value: &Value,
    hooks: &BTreeMap<String, HookDef>,
) -> Result<PartDef, FieldError> {
    let record = PartRecord::read(value, "")?;
    size(record.size, "")?;
    if let Some(name) = (record.tuning_deltas.keys()).find(|name| !DELTAS.contains(&name.as_str()))
    {
        return Err(FieldError::new(
            join("tuning_deltas", name),
            format!("there is no such number. The names are {}", listed(&DELTAS)),
        ));
    }
    if let Some(name) = (record.audio.keys()).find(|name| !SOUNDS.contains(&name.as_str())) {
        return Err(FieldError::new(
            join("audio", name),
            format!("there is no such moment. The names are {}", listed(&SOUNDS)),
        ));
    }
    if let Some(name) = (record.vfx.keys()).find(|name| !EFFECTS.contains(&name.as_str())) {
        return Err(FieldError::new(
            join("vfx", name),
            format!(
                "there is no such moment. The names are {}",
                listed(&EFFECTS)
            ),
        ));
    }
    if record.vfx.contains_key("active") && record.active.is_none() {
        return Err(FieldError::new(
            "vfx.active",
            "the part has no `active`, so nothing begins with its key",
        ));
    }
    for (field, colour) in [("paint", record.paint), ("glow", record.glow)] {
        if colour.is_some_and(|parts| parts.iter().any(|part| !(0.0..=1.0).contains(part))) {
            return Err(FieldError::new(
                field,
                "each of the three numbers goes from 0 to 1",
            ));
        }
    }
    let mut last_m = 0.0;
    for (nth, lod) in record.lods.iter().enumerate() {
        if lod.from_m <= last_m {
            let says = format!("it is {}, and it must be more than {last_m}", lod.from_m);
            return Err(FieldError::new(format!("lods[{nth}].from_m"), says));
        }
        last_m = lod.from_m;
    }
    let rolled = rolled(&record)?;
    crate::on_parts::check(&record)?;
    if record.gun.is_some() && record.kind != GUN {
        return Err(FieldError::new(
            "kind",
            format!(
                "it is `{}`, and a part with a gun has the kind `{GUN}`",
                record.kind
            ),
        ));
    }
    if let Some(shield) = &record.shield {
        if record.kind != SHIELD {
            return Err(FieldError::new(
                "kind",
                format!(
                    "it is `{}`, and a part with a shield has the kind `{SHIELD}`",
                    record.kind
                ),
            ));
        }
        if shield.points <= 0 {
            return Err(FieldError::new(
                "shield.points",
                format!("it is {} and must be more than 0", shield.points),
            ));
        }
    }
    if record.gun.as_ref().is_some_and(|gun| gun.interval_ms == 0) {
        return Err(FieldError::new(
            "gun.interval_ms",
            "it is 0, and a gun needs time between two shots",
        ));
    }
    if let Some(gun) =
        (record.gun.as_ref()).filter(|gun| !(0.0..=MOST_SPREAD).contains(&gun.spread_deg))
    {
        let says = format!(
            "it is {}, and it goes from 0 to {MOST_SPREAD}",
            gun.spread_deg
        );
        return Err(FieldError::new("gun.spread_deg", says));
    }
    for (field, number) in [
        ("power_draw", record.power_draw),
        ("power_output", record.power_output),
    ] {
        if !(0..=MOST_POWER).contains(&number) {
            return Err(FieldError::new(
                field,
                format!("it is {number}, and it goes from 0 to {MOST_POWER}"),
            ));
        }
    }
    if record.pod.is_some() != (record.kind == POD) {
        return Err(FieldError::new(
            "pod",
            format!("a part of the kind `{POD}` needs this field, and no other part has it"),
        ));
    }
    if let Some(times) = record.jump_drive
        && !(LEAST_JUMP..=MOST_JUMP).contains(&times)
    {
        return Err(FieldError::new(
            "jump_drive",
            format!("it is {times}, and it goes from {LEAST_JUMP} to {MOST_JUMP}"),
        ));
    }
    if !(LEAST_SCALE..=1.0 / LEAST_SCALE).contains(&record.model_scale) {
        return Err(FieldError::new(
            "model_scale",
            format!(
                "it is {}, and it goes from {LEAST_SCALE} to {}",
                record.model_scale,
                1.0 / LEAST_SCALE
            ),
        ));
    }
    if !(0.0..=MOST_HEAT_PER_S).contains(&record.heat_per_s) {
        return Err(FieldError::new(
            "heat_per_s",
            format!(
                "it is {}, and it goes from 0 to {MOST_HEAT_PER_S}",
                record.heat_per_s
            ),
        ));
    }
    let active = match &record.active {
        Some(_) if record.gun.is_some() => {
            return Err(FieldError::new(
                "active",
                "a gun cannot have an effect too. Make a part of its own for the effect",
            ));
        }
        Some(active) => Some(
            ActiveDef::checked(active)
                .map_err(|(field, says)| FieldError::new(join("active", field), says))?,
        ),
        None => None,
    };
    let hook = match &record.hook {
        Some(name) => Some(function_of("hook", "part function", name, hooks)?.clone()),
        None => None,
    };
    if hook.is_none() && active.is_some_and(|active| active.effect == Effect::Hook) {
        return Err(FieldError::new(
            "hook",
            "the effect `hook` does what a function of a mod says, and the part names none here",
        ));
    }
    Ok(PartDef {
        id,
        name: name.to_string(),
        active,
        hook,
        // From percent to thousandths.
        heat_per_s: (record.heat_per_s * 10.0) as u32,
        channel: Channel::of(&record.kind),
        output: u32::try_from(record.power_output).unwrap_or(0),
        fires: record.gun.as_ref().map(|gun| InternId::of(&gun.shot)),
        pod: record.pod.as_deref().map(InternId::of),
        rolled,
        record,
    })
}

fn shot(id: InternId, name: &str, value: &Value) -> Result<ShotDef, FieldError> {
    let record = ShotRecord::read(value, "")?;
    for (field, number) in [
        ("speed_m_s", record.speed_m_s),
        ("life_ms", record.life_ms as f32),
    ] {
        if number <= 0.0 {
            return Err(FieldError::new(
                field,
                format!("it is {number} and must be more than 0"),
            ));
        }
    }
    // A shot can be as thin as a line. With less than that it would make every box that it
    // meets smaller.
    for (field, number) in [
        ("radius_m", record.radius_m),
        ("length_m", record.length_m),
        ("width_m", record.width_m),
    ] {
        not_negative(field, number)?;
    }
    let named = |name: &Option<String>| name.as_ref().map(|name| InternId::of(name));
    Ok(ShotDef {
        id,
        name: name.to_string(),
        damage_type: named(&record.damage_type),
        guidance: named(&record.guidance),
        record,
    })
}

fn tuning(
    id: InternId,
    name: &str,
    value: &Value,
    models: &VehicleModels,
) -> Result<Tuning, FieldError> {
    let (record, models) = (ModelRecord::read(value, "")?, &models.handling);
    let model = (models.get(&record.model))
        .ok_or_else(|| no_model("handling", &record, models.ids().collect()))?;
    let numbers = numbers(&record, model.keys())?;
    (model.check(&numbers)).map_err(|(key, says)| FieldError::new(key, says))?;
    Ok(Tuning {
        id,
        name: name.to_string(),
        model: Arc::clone(model),
        numbers: numbers.into(),
    })
}

fn pilot(
    id: InternId,
    name: &str,
    value: &Value,
    models: &VehicleModels,
) -> Result<PilotDef, FieldError> {
    let mut record = ModelRecord::read(value, "")?;
    // Every other field belongs to the model.
    let mut take = |field: &str| {
        let value = record.numbers.remove(field);
        value.map(|value| String::read(&value, field)).transpose()
    };
    let planner = take("planner")?
        .map(|name| function_of("planner", "planner", &name, &models.planners).cloned())
        .transpose()?;
    let choices = take("choices")?
        .map(|name| function_of("choices", "choice of pilots", &name, &models.choices).cloned())
        .transpose()?;
    let models = &models.pilots;
    let model = (models.get(&record.model))
        .ok_or_else(|| no_model("pilot", &record, models.ids().collect()))?;
    let numbers = numbers(&record, model.keys())?;
    (model.check(&numbers)).map_err(|(key, says)| FieldError::new(key, says))?;
    Ok(PilotDef {
        id,
        name: name.to_string(),
        model: Arc::clone(model),
        numbers: numbers.into(),
        planner,
        choices,
    })
}

/// The function with the name `name` that the field `field` of a record names. `what` says what
/// kind of function it is.
fn function_of<'a, T>(
    field: &str,
    what: &str,
    name: &str,
    known: &'a BTreeMap<String, T>,
) -> Result<&'a T, FieldError> {
    known.get(name).ok_or_else(|| {
        let names: Vec<&str> = known.keys().map(String::as_str).collect();
        let says = match names.is_empty() {
            true => "No mod here has such a function".to_string(),
            false => format!("The names are {}", listed(&names)),
        };
        FieldError::new(field, format!("there is no {what} `{name}`. {says}"))
    })
}

fn no_model(kind: &str, record: &ModelRecord, ids: Vec<&str>) -> FieldError {
    FieldError::new(
        "model",
        format!(
            "there is no {kind} model `{}`. The models are {}",
            record.model,
            listed(&ids)
        ),
    )
}

/// The numbers of `record`, in the order of `keys`. A number that is missing, has another
/// name or is out of its range is an error.
pub fn numbers(record: &ModelRecord, keys: &[ModelKey]) -> Result<Vec<f32>, FieldError> {
    let known: Vec<&str> = keys.iter().map(|key| key.name).collect();
    let table = record.numbers.clone().into_iter().collect();
    record_types::only(&table, &known, "")?;
    let mut numbers = Vec::with_capacity(keys.len());
    for key in keys {
        let number = match (record.numbers.get(key.name), key.default) {
            (Some(value), _) if !key.words.is_empty() => {
                record_types::word(value, key.words, key.name)? as f32
            }
            (Some(value), _) => f32::read(value, key.name)?,
            (None, Some(default)) => default,
            (None, None) => {
                return Err(FieldError::new(
                    key.name,
                    format!(
                        "the model `{}` needs this number. {}",
                        record.model, key.summary
                    ),
                ));
            }
        };
        if number < key.least || number > key.most {
            return Err(FieldError::new(
                key.name,
                format!(
                    "it is {number}, and it can be from {} to {}",
                    key.least, key.most
                ),
            ));
        }
        numbers.push(number);
    }
    Ok(numbers)
}
