//! The hooks of mods for vehicles. A mod in WebAssembly has the same ones
//! (`mod_abi::vehicle`).

use std::sync::Arc;

pub use mod_abi::pilots::{MOST_PILOT_HOOKS, MOST_PLANS_OF_CALL, Plan, PlanRow, plan, plan_state};
pub use mod_abi::providers::{MOST_DETAILS_OF_TICK, MOST_LOOKS_OF_TICK};
pub use mod_abi::space::{MOST_NEW_OBJECTS, MOST_OBJECT_M_S, ShipFacts, under_way};
use mod_abi::vehicle as abi;
pub use mod_abi::vehicle::{
    ActionSeat, ContactFacts, CraftFacts, FACTION_PARTY, MOST_NEW_CRAFT_M, MOST_NEW_CRAFTS,
    MOST_PART_HOOKS, MOST_PARTS_OF_CALL, MOST_STAT_EFFECTS, MOST_STAT_MS, PART_MS, PART_MS_DEFAULT,
    PartFacts, PartRow, SEAT_CHANNELS, STAT_CHANGE, STAT_EFFECTS_OF_MOD, SeatFacts, contact_level,
    craft_state, order, part_state, seat_state,
};

use crate::cold_cx::ColdCx;
use crate::{CraftPos, DetQuat, InternId, SimId};

/// For how many hits in a tick the host asks the damage hook of one mod. The rest do what the
/// rules of the engine say.
pub const MOST_DAMAGE_CALLS: u32 = 32;

/// The most fuel that the damage hooks of all mods use in a tick. When it is used up, no mod is
/// asked any more in this tick, and the hits do what the rules of the engine say. A call that has
/// begun goes on to its end, so a tick can use a little more.
pub const MOST_FUEL_OF_HITS: u64 = 400_000;

/// The most fuel that the part hooks and the planners of all mods use in a tick. The parts come
/// first. Parts and pilots whose turn does not fit wait for their next one. A call that has begun
/// goes on to its end, so a tick can use a little more.
pub const MOST_FUEL_OF_CRAFTS: u64 = 400_000;

/// A hook with the mod that it belongs to.
pub struct ModHook<T: ?Sized> {
    pub mod_index: u32,
    pub mod_id: String,
    pub hook: Arc<T>,
}

impl<T: ?Sized> Clone for ModHook<T> {
    fn clone(&self) -> Self {
        Self {
            mod_index: self.mod_index,
            mod_id: self.mod_id.clone(),
            hook: Arc::clone(&self.hook),
        }
    }
}

impl<T: ?Sized> std::fmt::Debug for ModHook<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ModHook")
            .field("mod_index", &self.mod_index)
            .field("mod_id", &self.mod_id)
            .finish_non_exhaustive()
    }
}

/// A hit on a craft, with everything that it does by the rules of the engine. A hook can change
/// [`Self::shield`], [`Self::hull`] and [`Self::integrity`]. All three at 0 cancel the hit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CraftHarm {
    /// The craft that was hit.
    pub craft: SimId,
    /// The craft that fired.
    pub attacker: SimId,
    /// The character at the gun, if somebody is there.
    pub gunner: Option<SimId>,
    /// The record of the craft that was hit.
    pub vehicle: InternId,
    /// The record of the shot.
    pub weapon: InternId,
    /// The record of the kind of damage. It is [`InternId::NONE`] when the shot names none.
    pub damage_type: InternId,
    /// Which shield covers the place: 0 is the front, 1 the rear, 2 the left and 3 the right.
    pub side: u8,
    /// The place in the list of hardpoints of the part that was hit.
    pub part: Option<u8>,
    /// Where it was hit, in centimetres from the middle of the craft and along its axes.
    pub at_cm: [i32; 3],
    /// How many shots of the gun it stands for.
    pub shots: u8,
    /// The points of the shield, of the hull and of the part, in thousandths of a whole one,
    /// before the hit.
    pub shield_left: i32,
    pub hull_left: i32,
    pub part_left: u16,
    /// How many points the shield loses.
    pub shield: i32,
    /// How many points the hull loses.
    pub hull: i32,
    /// How many thousandths of its strength the part loses.
    pub integrity: u16,
}

impl CraftHarm {
    /// The same hit after a hook changed it. A hit takes no more than there is, and it gives
    /// nothing back.
    pub fn checked(self, changed: &Self) -> Self {
        Self {
            shield: changed.shield.clamp(0, self.shield_left.max(0)),
            hull: changed.hull.clamp(0, self.hull_left.max(0)),
            integrity: match self.part {
                Some(_) => changed.integrity.min(self.part_left),
                None => 0,
            },
            ..self
        }
    }

    /// Whether the hit does nothing.
    pub fn is_cancelled(&self) -> bool {
        self.shield == 0 && self.hull == 0 && self.integrity == 0
    }
}

/// Changes what hits do to crafts. The host asks it on the authority only, for each hit on a
/// craft that has a component of the mod, and at most [`MOST_DAMAGE_CALLS`] times in a tick. All
/// mods together have [`MOST_FUEL_OF_HITS`].
/// The hooks of several mods work one after the other in the load order, and each one receives
/// what the one before it left.
pub trait CraftDamageHook: Send + Sync {
    /// Changes `harm`. When it fails, the hit does what it did before this hook, and everything
    /// that the hook changed through `cx` is undone.
    fn on_damage(&self, harm: &mut CraftHarm, cx: &mut ColdCx<'_>) -> Result<(), String>;
}

/// The number by which a mod knows one of its part hooks, handling models and other named
/// things.
pub const fn hook_number(name: &str) -> u32 {
    mod_abi::interop::method(name)
}

/// Does the work of parts whose records name a hook of the mod. The host asks it on the
/// authority only. A part has a turn every few ticks, and one more in the tick in which its
/// effect begins or ends. All parts of a mod that have a turn in a tick come in one call. When
/// there are more than [`MOST_PARTS_OF_CALL`], they come in several ones.
pub trait PartHook: Send + Sync {
    /// Everything that the hook changes goes through `cx`. When it fails, all of that is undone.
    fn on_parts(&self, parts: &[PartRow], cx: &mut ColdCx<'_>) -> Result<(), String>;
}

/// Plans for the AI pilots whose records name a planner of the mod. The host asks it on the
/// authority only. A pilot has a turn every few ticks while it flies its craft. All pilots of a
/// mod that have a turn in a tick come in one call. When there are more than
/// [`MOST_PLANS_OF_CALL`], they come in several ones.
pub trait PlanHook: Send + Sync {
    /// Writes what each of `pilots` does until its next turn to the same place of `plans`. Every
    /// plan is [`Plan::AS_TOLD`] at the start. Everything else that the hook changes goes through
    /// `cx`. When it fails, all of that is undone, and the pilots carry out their orders.
    fn on_plans(
        &self,
        pilots: &[PlanRow],
        plans: &mut [Plan],
        cx: &mut ColdCx<'_>,
    ) -> Result<(), String>;
}

/// What the hooks of a mod for vehicles or for characters missed, and what went wrong with them. It is for the log
/// and for the view of the mods' costs, so it is in no snapshot and in no save.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CraftTally {
    /// What had to be left out because it was too much for one tick: turns of parts and of
    /// pilots ([`MOST_FUEL_OF_CRAFTS`]), hits ([`MOST_FUEL_OF_HITS`]), looks of sensors, and
    /// crafts in a large battle. For characters it counts those that were left out in a tick
    /// (`crate::interact::MOST_FUEL_OF_ACTORS`).
    pub missed: u64,
    /// The calls that failed. Everything that such a call did was undone.
    pub faults: u64,
    /// What the last failed call said.
    pub last_fault: Option<String>,
}

impl CraftTally {
    pub fn fault(&mut self, why: String) {
        self.faults += 1;
        self.last_fault = Some(why);
    }
}

/// A number of a craft that mods can change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum Stat {
    Mass = abi::stat::MASS as u8,
    /// How fast the craft speeds up forward.
    Accel = abi::stat::ACCEL as u8,
    Brake = abi::stat::BRAKE as u8,
    LeftAccel = abi::stat::LEFT_ACCEL as u8,
    RightAccel = abi::stat::RIGHT_ACCEL as u8,
    UpAccel = abi::stat::UP_ACCEL as u8,
    DownAccel = abi::stat::DOWN_ACCEL as u8,
    /// How fast it turns.
    Pitch = abi::stat::PITCH as u8,
    Yaw = abi::stat::YAW as u8,
    Roll = abi::stat::ROLL as u8,
    TopSpeed = abi::stat::TOP_SPEED as u8,
    BoostSpeed = abi::stat::BOOST_SPEED as u8,
    /// The most points of each shield.
    Shield = abi::stat::SHIELD as u8,
    /// How fast the shields get their points back.
    ShieldRecharge = abi::stat::SHIELD_RECHARGE as u8,
    /// How far the craft's own sensors reach.
    Sensors = abi::stat::SENSORS as u8,
    /// How far others find the craft.
    Signature = abi::stat::SIGNATURE as u8,
    /// How long the jump drive charges.
    JumpTime = abi::stat::JUMP_TIME as u8,
    /// All six ways to speed up at once.
    Thrust = abi::stat::THRUST as u8,
    /// All three ways to turn at once.
    Turn = abi::stat::TURN as u8,
    /// How far the shots of the guns stray.
    Spread = abi::stat::SPREAD as u8,
}

impl Stat {
    /// Each at the place of its number.
    pub const ALL: [Self; abi::stat::NAMES.len()] = [
        Self::Mass,
        Self::Accel,
        Self::Brake,
        Self::LeftAccel,
        Self::RightAccel,
        Self::UpAccel,
        Self::DownAccel,
        Self::Pitch,
        Self::Yaw,
        Self::Roll,
        Self::TopSpeed,
        Self::BoostSpeed,
        Self::Shield,
        Self::ShieldRecharge,
        Self::Sensors,
        Self::Signature,
        Self::JumpTime,
        Self::Thrust,
        Self::Turn,
        Self::Spread,
    ];

    /// The ways to speed up, in the order of `CraftStats::thrust`.
    pub const OF_THRUST: [Self; 6] = [
        Self::Accel,
        Self::Brake,
        Self::LeftAccel,
        Self::RightAccel,
        Self::UpAccel,
        Self::DownAccel,
    ];

    /// The ways to turn, in the order of `CraftStats::turn`.
    pub const OF_TURN: [Self; 3] = [Self::Pitch, Self::Yaw, Self::Roll];

    pub fn of(number: u32) -> Option<Self> {
        Self::ALL.get(usize::try_from(number).ok()?).copied()
    }

    /// The number with this name in a script.
    pub fn named(name: &str) -> Option<Self> {
        let at = abi::stat::NAMES.iter().position(|own| *own == name)?;
        Some(Self::ALL[at])
    }

    pub const fn name(self) -> &'static str {
        abi::stat::NAMES[self as usize]
    }

    /// Whether an effect on this number changes `other` too.
    pub fn covers(self, other: Self) -> bool {
        self == other
            || self == Self::Thrust && Self::OF_THRUST.contains(&other)
            || self == Self::Turn && Self::OF_TURN.contains(&other)
    }
}

/// The heaviest cargo of a craft, in kilograms. A single-precision number has every whole
/// kilogram up to about this mass.
pub const MOST_CARGO_KG: u32 = 16_000_000;

/// What a mod wants to change about a craft. It happens at the end of the tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CraftRequest {
    /// Changes a number of the craft by `by` thousandths for `for_ms` milliseconds. An effect
    /// of the same mod with the same `key` and `stat` ends. When one of the two numbers is 0, no
    /// new one begins.
    Tune {
        craft: SimId,
        key: u32,
        stat: Stat,
        by: i32,
        for_ms: u32,
    },
    /// Gives the hull `points` back, or takes them when they are below 0.
    Hull { craft: SimId, points: i32 },
    /// The part in the hardpoint has `integrity` thousandths of its strength from now on.
    Part {
        craft: SimId,
        hardpoint: InternId,
        integrity: u32,
    },
    /// Switches the part in the hardpoint on or off.
    Switch {
        craft: SimId,
        hardpoint: InternId,
        is_on: bool,
    },
    /// Puts a new part into the hardpoint. [`InternId::NONE`] leaves it empty.
    Refit {
        craft: SimId,
        hardpoint: InternId,
        part: InternId,
    },
    /// Gives the craft an AI pilot with the record `pilot`. [`InternId::NONE`] takes the AI pilot
    /// away.
    Pilot {
        craft: SimId,
        pilot: InternId,
        camp: Camp,
    },
    /// Tells the AI pilot what to do.
    Order { craft: SimId, order: PilotOrder },
    /// Creates a craft.
    Create(NewCraft),
    /// Creates an object in space.
    CreateObject(NewObject),
    /// Removes a craft that the same mod created.
    Remove { craft: SimId },
    /// Puts the character `who` into a seat. [`InternId::NONE`] is the first free one.
    Seat {
        craft: SimId,
        who: SimId,
        seat: InternId,
    },
    /// Lets a character out of its seat.
    Unseat { who: SimId },
    /// Says how good the crew member without a body in a seat is. With `None` it is what the
    /// record of the seat says.
    CrewSkill {
        craft: SimId,
        seat: InternId,
        skill: Option<u8>,
    },
    /// Says who fires the guns of a seat while no player does: a record of the kind `gunner`.
    /// With [`InternId::NONE`] it is what the record of the seat says.
    Gunner {
        craft: SimId,
        seat: InternId,
        gunner: InternId,
    },
    /// Locks a seat, or unlocks it, whatever its record says.
    SeatLock {
        craft: SimId,
        seat: InternId,
        shut: bool,
    },
    /// The cargo of the craft has this mass from now on, in kilograms.
    Cargo { craft: SimId, kg: u32 },
    /// Asks for a dock port, as the pilot's key does.
    Dock { craft: SimId },
    /// Leaves the dock port.
    Undock { craft: SimId },
    /// Sends the craft to another place in space, or into an area.
    Travel { craft: SimId, journey: Journey },
}

/// For whom a craft fights.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Camp {
    /// For the party of the players.
    Party,
    /// For a faction, which is a row of `repute.2da`.
    Faction(u8),
}

impl Camp {
    /// The camp with this number: a row of `repute.2da` or [`FACTION_PARTY`].
    pub fn of(number: u32) -> Option<Self> {
        match number {
            FACTION_PARTY => Some(Self::Party),
            row => u8::try_from(row).ok().map(Self::Faction),
        }
    }
}

/// What a mod tells an AI pilot to do. The places are in the frame of the craft's cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PilotOrder {
    /// It attacks the enemies that it finds.
    Free,
    /// It keeps its place in the squad of this craft, or in its own squad, and attacks nobody.
    Follow(Option<SimId>),
    /// It attacks this craft and nobody else.
    Attack(SimId),
    /// It goes to this place, or stays where it is, and attacks nobody.
    Hold(Option<CraftPos>),
    /// It goes to this place, and it attacks the enemies that it finds on its way.
    Go(CraftPos),
    /// It goes to this place after the places that it was sent to before.
    Then(CraftPos),
}

impl PilotOrder {
    /// The order with the number `order` of `mod_abi::vehicle::order`. `target` and `at` are what
    /// the mod gave with it.
    pub fn of(order: u32, target: Option<SimId>, at: Option<[f32; 3]>) -> Result<Self, String> {
        let place = |at: [f32; 3]| {
            CraftPos::from_metres(at.map(f64::from))
                .ok_or_else(|| "the place is too far from the origin of the cell".to_string())
        };
        let needs = |what: &str| format!("this order needs {what}");
        Ok(match order {
            abi::order::FREE => Self::Free,
            abi::order::FOLLOW => Self::Follow(target),
            abi::order::ATTACK => Self::Attack(target.ok_or_else(|| needs("a vehicle"))?),
            abi::order::HOLD => Self::Hold(at.map(place).transpose()?),
            abi::order::GO => Self::Go(place(at.ok_or_else(|| needs("a place"))?)?),
            abi::order::THEN => Self::Then(place(at.ok_or_else(|| needs("a place"))?)?),
            other => return Err(format!("there is no order {other}")),
        })
    }

    /// The number of the order that scripts call `name`.
    pub fn number(name: &str) -> Option<u32> {
        let at = abi::order::NAMES.iter().position(|own| *own == name)?;
        u32::try_from(at).ok()
    }
}

/// The number and the place of something new that are known before it is created. A script of
/// KOTOR gets the object at once and names a place in its area, so it needs both. A mod gets
/// neither of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Exact {
    pub id: SimId,
    /// In the frame of the cell in which it is created.
    pub at: CraftPos,
    pub turn: DetQuat,
}

/// A craft that a mod creates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewCraft {
    /// The record of a vehicle or of a loadout.
    pub vehicle: InternId,
    /// The record of its AI pilot, and for whom it fights.
    pub pilot: Option<(InternId, Camp)>,
    /// The craft or the character near which it appears.
    pub near: SimId,
    /// The mod's own number for it.
    pub key: u32,
    /// How far it is turned to the left from the direction of `near`, in hundredths of a degree.
    pub turn: i32,
    /// Where it appears, in centimetres from `near` and along its axes.
    pub at_cm: [i32; 3],
    /// With it, `turn` and `at_cm` count for nothing.
    pub exact: Option<Exact>,
}

impl NewCraft {
    /// `turn_deg` in degrees and `at` in metres as whole numbers. `None` when one of them is no
    /// number or too large.
    pub fn whole(turn_deg: f32, at: [f32; 3]) -> Option<(i32, [i32; 3])> {
        let is_right = turn_deg.abs() <= 360.0 && at.iter().all(|m| m.abs() <= MOST_NEW_CRAFT_M);
        let hundredths = |value: f32| (f64::from(value) * 100.0).round() as i32;
        is_right.then(|| (hundredths(turn_deg), at.map(hundredths)))
    }
}

/// An object in space that a mod creates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewObject {
    /// The record of the object.
    pub object: InternId,
    /// The craft or the character near which it appears.
    pub near: SimId,
    /// The mod's own number for it.
    pub key: u32,
    /// Where it appears, in centimetres from `near` and along its axes.
    pub at_cm: [i32; 3],
    /// How it drifts, in centimetres per second along the axes of the cell.
    pub vel_cm_s: [i32; 3],
    /// Yaw, pitch and roll from the direction of `near`, in hundredths of a degree.
    pub turn: [i32; 3],
    /// How long it stays. Without a time it stays for as long as its record says.
    pub stays_ms: Option<u32>,
    /// With it, `at_cm` and `turn` count for nothing.
    pub exact: Option<Exact>,
}

impl NewObject {
    /// The numbers that a mod gave as whole ones. `None` when one of them is no number or too
    /// large.
    pub fn of(new: &mod_abi::space::NewObject) -> Option<Self> {
        let within = |values: &[f32; 3], most: f32| values.iter().all(|value| value.abs() <= most);
        let is_right = within(&new.at, MOST_NEW_CRAFT_M)
            && within(&new.vel, MOST_OBJECT_M_S)
            && within(&new.turn_deg, 360.0);
        let hundredths = |value: f32| (f64::from(value) * 100.0).round() as i32;
        is_right.then(|| Self {
            object: InternId(new.object),
            near: SimId(new.near),
            key: new.key,
            at_cm: new.at.map(hundredths),
            vel_cm_s: new.vel.map(hundredths),
            turn: new.turn_deg.map(hundredths),
            stays_ms: (new.stays_ms != 0).then_some(new.stays_ms),
            exact: None,
        })
    }
}

/// How a craft travels (`mod_abi::space::journey`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Journey {
    Stop,
    /// To a place of its star system, or without one to where it points.
    Cruise(Option<InternId>),
    /// To another star system.
    Jump(InternId),
    /// To the landing place of an area.
    Land(InternId),
    Launch,
}

impl Journey {
    /// The journey with the number `how`. `place` is [`InternId::NONE`] when the mod gave none.
    pub fn of(how: u32, place: InternId) -> Result<Self, String> {
        use mod_abi::space::journey;
        let place = (place != InternId::NONE).then_some(place);
        let needed = || place.ok_or_else(|| "this journey needs a place".to_string());
        Ok(match how {
            journey::STOP => Self::Stop,
            journey::CRUISE => Self::Cruise(place),
            journey::JUMP => Self::Jump(needed()?),
            journey::LAND => Self::Land(needed()?),
            journey::LAUNCH => Self::Launch,
            other => return Err(format!("there is no journey {other}")),
        })
    }

    /// The number of the journey that scripts call `name`.
    pub fn number(name: &str) -> Option<u32> {
        let names = &mod_abi::space::journey::NAMES;
        u32::try_from(names.iter().position(|own| *own == name)?).ok()
    }
}

impl CraftRequest {
    /// The request for a new skill of a crew member, as a mod or a script writes it. -1 stands
    /// for what the record of the seat says.
    pub fn crew_skill(craft: SimId, seat: InternId, skill: i64) -> Result<Self, String> {
        let skill = match skill {
            -1 => None,
            skill => Some(u8::try_from(skill).map_err(|_| {
                format!("the skill of a crew goes from 0 to 255, or it is -1, not {skill}")
            })?),
        };
        Ok(Self::CrewSkill { craft, seat, skill })
    }

    /// The request for the mass of a cargo, as a mod or a script writes it.
    pub fn cargo(craft: SimId, kg: i64) -> Result<Self, String> {
        let known = u32::try_from(kg).ok().filter(|kg| *kg <= MOST_CARGO_KG);
        let kg = known.ok_or_else(|| {
            format!("the mass of a cargo goes from 0 to {MOST_CARGO_KG} kg, and this is {kg}")
        })?;
        Ok(Self::Cargo { craft, kg })
    }

    /// The craft or the character in whose cell it happens.
    pub const fn about(&self) -> SimId {
        match self {
            Self::Tune { craft, .. }
            | Self::Hull { craft, .. }
            | Self::Part { craft, .. }
            | Self::Switch { craft, .. }
            | Self::Refit { craft, .. }
            | Self::Pilot { craft, .. }
            | Self::Order { craft, .. }
            | Self::Remove { craft }
            | Self::Seat { craft, .. }
            | Self::CrewSkill { craft, .. }
            | Self::Gunner { craft, .. }
            | Self::SeatLock { craft, .. }
            | Self::Cargo { craft, .. }
            | Self::Dock { craft }
            | Self::Undock { craft }
            | Self::Travel { craft, .. } => *craft,
            Self::Create(new) => new.near,
            Self::CreateObject(new) => new.near,
            Self::Unseat { who } => *who,
        }
    }

    /// The number of the new craft, when it is known already.
    pub fn exact(&self) -> Option<SimId> {
        let exact = match self {
            Self::Create(new) => new.exact,
            Self::CreateObject(new) => new.exact,
            _ => None,
        };
        exact.map(|exact| exact.id)
    }

    /// The word for it in the event `change.refused`.
    pub const fn word(&self) -> &'static str {
        match self {
            Self::Tune { .. } => "stat",
            Self::Hull { .. } => "hull",
            Self::Part { .. } => "part",
            Self::Switch { .. } => "switch",
            Self::Refit { .. } => "refit",
            Self::Pilot { .. } => "pilot",
            Self::Order { .. } => "order",
            Self::Create(_) => "create",
            Self::CreateObject(_) => "create_object",
            Self::Remove { .. } => "remove",
            Self::Seat { .. } => "seat",
            Self::Unseat { .. } => "unseat",
            Self::CrewSkill { .. } => "crew_skill",
            Self::Gunner { .. } => "gunner",
            Self::SeatLock { .. } => "lock",
            Self::Cargo { .. } => "cargo",
            Self::Dock { .. } => "dock",
            Self::Undock { .. } => "undock",
            Self::Travel { .. } => "travel",
        }
    }

    /// The mod's own number for it, if it has one.
    pub const fn key(&self) -> Option<u32> {
        match self {
            Self::Tune { key, .. } => Some(*key),
            Self::Create(new) => Some(new.key),
            Self::CreateObject(new) => Some(new.key),
            _ => None,
        }
    }

    /// Whether the numbers are within what the engine allows.
    pub fn check(&self) -> Result<(), String> {
        match self {
            Self::Tune { by, for_ms, .. } => {
                let [least, most] = STAT_CHANGE;
                if !(least..=most).contains(by) {
                    return Err(format!(
                        "a change of {by} thousandths is not possible. It goes from {least} to {most}"
                    ));
                }
                if *for_ms > MOST_STAT_MS {
                    return Err(format!(
                        "an effect cannot last {for_ms} ms. The longest time is {MOST_STAT_MS} ms"
                    ));
                }
            }
            Self::Part { integrity, .. } if *integrity > 1_000 => {
                return Err(format!(
                    "a part cannot have {integrity} thousandths of its strength. A whole one has 1000"
                ));
            }
            _ => {}
        }
        Ok(())
    }
}

/// What a hook can read of the crafts. The places are in metres from the origin of the craft's
/// cell.
pub trait Crafts {
    /// The crafts with a higher number than `after`, by rising number, `most` of them at most.
    /// With 0 the list begins with the first craft. On a server that one can have the number 0.
    fn list(&self, after: u32, most: usize) -> Vec<SimId>;
    /// What is known of a craft. `None` when there is no such craft.
    fn craft(&self, craft: SimId) -> Option<CraftFacts>;
    /// The mass of the craft's cargo, in kilograms. `None` when there is no such craft.
    fn cargo(&self, craft: SimId) -> Option<u32>;
    fn parts(&self, craft: SimId) -> &[PartFacts];
    fn seats(&self, craft: SimId) -> &[SeatFacts];
    /// What the craft's sensors know of others, by rising number.
    fn contacts(&self, craft: SimId) -> &[ContactFacts];
    /// Where a ship is in the galaxy. `None` when there is no such craft, or when nobody knows
    /// where its cell is.
    fn ship(&self, craft: SimId) -> Option<ShipFacts>;
    /// The name of which `number` is the number: that of the record of a craft here, of a part, of
    /// a hardpoint, of a seat, of a star system or of a place in one.
    fn name(&self, number: u64) -> Option<String>;
}
