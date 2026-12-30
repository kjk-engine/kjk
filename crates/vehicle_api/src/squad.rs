//! Squads: which craft attacks whom, and where each one flies.
//!
//! A craft in a squad has a [`sim_world::craft::Wing`], which names the leader and a
//! place in a formation. The leader can be an AI pilot or a player.

use record_types::{FieldError, FromRecord, Value};
use sim_core::math::{Vec3, dot, fmax};
use sim_core::{CraftPos, DetQuat, SimId};
use sim_world::craft::{Helm, RigidState};

use crate::records::FormationRecord;

/// How many places a formation can have besides that of its leader.
const MOST_PLACES: usize = 63;

/// The place of a craft in its formation at one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub at: CraftPos,
    /// How fast the place moves, in metres per second.
    pub vel: Vec3,
    /// How the craft should be turned there.
    pub rot: DetQuat,
}

/// Whom an AI pilot may attack.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Targets {
    /// The pilot decides.
    #[default]
    Own,
    /// This craft and nobody else.
    Only(SimId),
    Nobody,
}

/// What the squad, the players on the bridge and the orders tell an AI pilot.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Orders {
    pub targets: Targets,
    /// Where the craft flies while it attacks nobody.
    pub place: Option<Place>,
    /// Which place of the formation the craft has. Crafts that attack the same enemy
    /// come from different sides.
    pub slot: u8,
    /// The order for the helm that the pilot carries out. Only a pilot who stands in for
    /// a player has one.
    pub helm: Option<Helm>,
}

/// A craft of a squad.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Member {
    pub id: SimId,
    pub at: CraftPos,
    /// Whom it attacks now.
    pub target: Option<SimId>,
}

/// An enemy that somebody in the squad has found.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Foe {
    pub id: SimId,
    pub at: CraftPos,
}

impl FormationRecord {
    /// Reads and checks a record.
    pub(crate) fn checked(value: &Value) -> Result<Self, FieldError> {
        let record = Self::read(value, "")?;
        let wrong = |field: &str, says: String| Err(FieldError::new(field, says));
        if record.places.is_empty() || record.places.len() > MOST_PLACES {
            return wrong(
                "places",
                format!(
                    "the formation has {} places besides that of the leader, and it can have 1 to {MOST_PLACES}",
                    record.places.len()
                ),
            );
        }
        if record.attackers == 0 {
            return wrong("attackers", "it is 0 and must be more than 0".into());
        }
        if record.row_m < 0.0 {
            return wrong(
                "row_m",
                format!("it is {} and cannot be less than 0", record.row_m),
            );
        }
        if record.engage_m <= 0.0 {
            return wrong(
                "engage_m",
                format!("it is {} and must be more than 0", record.engage_m),
            );
        }
        Ok(record)
    }

    /// Where the craft with the place `slot` flies when the leader is at `leader`. A
    /// squad that is larger than its formation uses the same places again, further
    /// behind.
    pub fn place(&self, slot: u8, leader: &RigidState) -> Option<Place> {
        let nth = usize::from(slot.checked_sub(1)?);
        let count = self.places.len();
        let [x, y, z] = *self.places.get(nth % count.max(1))?;
        let row = (nth / count) as f32;
        let deep = self
            .places
            .iter()
            .fold(0.0, |deep, place| fmax(deep, -place[0]));
        let way = leader.rot.turn_f32([x - row * (deep + self.row_m), y, z]);
        Some(Place {
            at: leader.pos.past(way.map(f64::from))?,
            vel: leader.vel,
            rot: leader.rot,
        })
    }
}

/// Whom each of `members` attacks. They are in the order of their places, and the
/// first ones choose first.
///
/// At most `attackers` crafts attack the same enemy while there are others. A craft
/// keeps its target as long as this holds, and else it takes the nearest enemy with
/// the fewest attackers.
pub fn share_out(members: &[Member], foes: &[Foe], attackers: u8) -> Vec<Option<SimId>> {
    let mut load: Vec<u8> = vec![0; foes.len()];
    let mut chosen: Vec<Option<usize>> = (members.iter())
        .map(|member| {
            let at = foes.iter().position(|foe| Some(foe.id) == member.target)?;
            if load[at] >= attackers {
                return None;
            }
            load[at] += 1;
            Some(at)
        })
        .collect();
    for (member, chosen) in members.iter().zip(&mut chosen) {
        if chosen.is_some() {
            continue;
        }
        let mut best: Option<(u8, f32, usize)> = None;
        for (at, foe) in foes.iter().enumerate() {
            let way = foe.at.minus(member.at);
            let (busy, far) = (load[at] / attackers, dot(way, way));
            let is_better =
                best.is_none_or(|(than, further, _)| busy < than || busy == than && far < further);
            if is_better {
                best = Some((busy, far, at));
            }
        }
        if let Some((.., at)) = best {
            load[at] = load[at].saturating_add(1);
            *chosen = Some(at);
        }
    }
    (chosen.into_iter()).map(|at| Some(foes[at?].id)).collect()
}
