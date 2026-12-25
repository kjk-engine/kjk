//! What the sensors of a craft find.

use sim_core::SimId;
use sim_core::math::fmax;
use sim_world::contacts::{ContactLevel, SensorContact};
use sim_world::craft::RigidState;

use crate::{Chain, VehicleDef};

/// The numbers of the rulebook about sensors (`data/rules/vehicles.toml`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SensorNumbers {
    /// From this share of the range on, sensors know what they have found.
    pub identify_share: f32,
    /// From this share of the range on, sensors scan what they have found.
    pub scan_share: f32,
    /// How long a scan takes.
    pub scan_ms: u32,
    /// A contact is lost only when it is this many times the range away.
    pub keep_share: f32,
}

/// How far a craft sees and how easy it is to find, with its parts and its power
/// (`VehicleCatalog::senses`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Senses {
    /// How far its sensors reach, in metres. 0 stands for a craft without sensors.
    pub sensors_m: f32,
    /// From how many times as far away as usual others find it.
    pub signature: f32,
}

/// One look of a craft at another one.
#[derive(Clone, Copy)]
pub struct SensorLook<'a> {
    pub numbers: &'a SensorNumbers,
    /// The own craft and the other one.
    pub ids: [SimId; 2],
    pub own: (&'a VehicleDef, &'a RigidState),
    pub other: (&'a VehicleDef, &'a RigidState),
    /// The senses of the own craft and of the other one.
    pub senses: [Senses; 2],
    /// How far apart the two are, in metres.
    pub far_m: f32,
    /// Whether a planet or a station is between them.
    pub is_hidden: bool,
    /// How long ago the craft looked for the last time.
    pub since_ms: u32,
    /// What it knew after that.
    pub before: Option<SensorContact>,
    /// A player is on board of the own craft.
    pub has_player: bool,
}

/// What a craft knows of another one after a look.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Reading {
    pub level: ContactLevel,
    /// For how long the other craft has been scanned.
    pub scan_ms: u32,
}

/// Decides what the sensors of a craft find. Only the authority asks, about ten
/// times a second for each craft. The craft remembers for a while what it does not
/// see any more.
pub trait SensorRules: Send + Sync {
    /// How far the craft can find anything at all. The craft does not look at what
    /// is further away.
    fn reach_m(&self, [own, other]: [Senses; 2], numbers: &SensorNumbers) -> f32 {
        own.sensors_m * other.signature * numbers.keep_share
    }

    /// What the craft knows now. None stands for a craft that it does not see.
    fn read(&self, look: &SensorLook<'_>) -> Option<Reading>;
}

/// Changes what the sensors of crafts find. Mods can have such changes ([`crate::Chain`]).
///
/// The answer may follow only from the looks, because the game has to come to the same result
/// after a load.
pub trait SensorChange: Send + Sync {
    /// How many times as far as usual the engine looks for other crafts. It is not less than 1.
    /// What is farther away than [`SensorRules::reach_m`] says comes to [`Self::change`]
    /// without a reading.
    fn reach(&self) -> f32 {
        1.0
    }

    /// Changes `found`, which has a place for each of `looks`. There is time for `most` looks.
    /// The answer is the number of looks for which there was no time.
    fn change(&self, looks: &[SensorLook<'_>], found: &mut [Option<Reading>], most: usize)
    -> usize;
}

impl Chain<dyn SensorChange> {
    /// How many times as far as usual the engine looks for other crafts.
    pub fn reach(&self) -> f32 {
        (self.iter())
            .map(|one| one.does.reach())
            .fold(1.0, |most, next| fmax(most, next))
    }

    /// Lets the mods change what was found. A look concerns a mod with claims when it lists
    /// the vehicle of one of the two crafts. All mods together have time for `most` looks, and
    /// each of them gets the same share. `misses` gets the number of a mod and of the looks for
    /// which it had no time.
    pub fn change(
        &self,
        (looks, found): (&[SensorLook<'_>], &mut [Option<Reading>]),
        most: usize,
        mut misses: impl FnMut(u32, usize),
    ) {
        let share = self.share_of(most);
        self.each(
            (looks, found),
            |look, claimed| {
                let vehicles = [look.own.0.id, look.other.0.id];
                vehicles.iter().any(|id| claimed.contains(id))
            },
            |one, looks, found| {
                let missed = one.does.change(looks, found, share);
                if let Some(index) = one.mod_index
                    && missed > 0
                {
                    misses(index, missed);
                }
            },
        );
    }
}

/// The rules that come with kjk. The sensors find everything within their range
/// that nothing hides. The range counts from the middle of one craft to the middle
/// of the other one, times the other one's signature. Closer to it the sensors see
/// what it is, and still closer they scan it.
#[derive(Debug, Clone, Copy, Default)]
pub struct PlainSensors;

impl SensorRules for PlainSensors {
    fn read(&self, look: &SensorLook<'_>) -> Option<Reading> {
        let [own, other] = look.senses;
        let reach = own.sensors_m * other.signature;
        let edge = match look.before {
            Some(_) => reach * look.numbers.keep_share,
            None => reach,
        };
        if look.is_hidden || look.far_m > edge {
            return None;
        }
        let before = (look.before).map_or_else(Reading::default, |before| Reading {
            level: before.level,
            scan_ms: before.scan_ms,
        });
        let scan_ms = if look.far_m > reach * look.numbers.scan_share {
            0
        } else {
            before.scan_ms.saturating_add(look.since_ms)
        };
        let level = if scan_ms >= look.numbers.scan_ms {
            ContactLevel::Scanned
        } else if look.far_m <= reach * look.numbers.identify_share {
            ContactLevel::Identified
        } else {
            ContactLevel::Detected
        };
        Some(Reading {
            level: level.max(before.level),
            scan_ms: scan_ms.min(look.numbers.scan_ms),
        })
    }
}
