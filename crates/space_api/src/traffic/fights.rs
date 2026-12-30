//! Fights between groups of ships while no player is near.
//!
//! Raiders and patrols wait outside of a place. When an enemy comes past there, they may
//! attack it ([`TrafficRecord::meets`]). How the fight goes is worked out at once with
//! [`Skirmish`], and it follows from the ships and from a seed. So [`Traffic`] stores only
//! who fights and since when, and it works the fight out again when a player comes near in the
//! middle of it. The groups lose their ships and their cargo when the fight ends.
//!
//! In a gap, a fight is over at once, and the groups are busy for as long as it would have
//! taken. There, groups that are alike have only a few different fights ([`Meeting`]), so that
//! thirty days do not take long.

use std::sync::Arc;

use sim_core::rng::mix64;
use sim_core::wire::{ByteReader, DecodeError, Writer};
use sim_core::{InternId, SimRng, UniverseId};
use sim_world::craft::{Cargo, Choice};
use vehicle_api::skirmish::{Entrant, Fate, ShipEnd, Skirmish};

use super::{FleetShip, Skies, Stay, Traffic, TrafficDef, TrafficEvent, TrafficStep, WHOLE};
use crate::records::TrafficWork;

/// Two groups that are alike have so many different fights in the gaps.
const COURSES: u32 = 8;

/// The hulls of a group have one of so many states in the gaps.
const HULLS: u8 = 6;

/// So many times at most, a trader who flies to and fro in a gap comes past the same enemies.
const MOST_PASSES: u32 = 32;

/// The random numbers of a meeting are others than those of the trips.
const MEETS: u64 = 0x6d65_6574;

/// Another group that comes to help in a fight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Helper {
    pub fleet: UniverseId,
    /// The place of the side that it helps in [`Fight::sides`].
    pub side: usize,
    /// When it is there, in seconds since the start of the fight.
    pub at_s: u32,
}

/// Two groups that fight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fight {
    /// The body or the station near which they fight.
    pub place: InternId,
    /// Where it is, in millimetres from the middle of the place.
    pub at_mm: [i64; 3],
    pub began_ms: u64,
    /// How long it goes on.
    pub seconds: u32,
    /// Who attacks, and who is attacked.
    pub sides: [UniverseId; 2],
    /// Whether somebody is near whom a side can call.
    has_friends: [bool; 2],
    pub helper: Option<Helper>,
    seed: u64,
}

impl Fight {
    pub fn until_ms(&self) -> u64 {
        self.began_ms + u64::from(self.seconds) * 1_000
    }

    /// The groups that take part, each with its side.
    pub fn groups(&self) -> impl Iterator<Item = (UniverseId, usize)> + use<> {
        let helper = self.helper.map(|helper| (helper.fleet, helper.side));
        [(self.sides[0], 0), (self.sides[1], 1)]
            .into_iter()
            .chain(helper)
    }

    fn encode(&self, out: &mut Writer) {
        self.place.encode(out);
        for part in self.at_mm {
            out.u64(part as u64);
        }
        out.u64(self.began_ms);
        out.u32(self.seconds);
        for (side, has_friends) in self.sides.into_iter().zip(self.has_friends) {
            out.u64(side.0);
            out.u8(u8::from(has_friends));
        }
        out.u8(u8::from(self.helper.is_some()));
        if let Some(helper) = self.helper {
            out.u64(helper.fleet.0);
            out.u8(helper.side as u8);
            out.u32(helper.at_s);
        }
        out.u64(self.seed);
    }

    fn decode(input: &mut ByteReader<'_>) -> Result<Self, DecodeError> {
        let place = InternId::decode(input)?;
        let mut at_mm = [0; 3];
        for part in &mut at_mm {
            *part = input.u64()? as i64;
        }
        let (began_ms, seconds) = (input.u64()?, input.u32()?);
        let (mut sides, mut has_friends) = ([UniverseId::default(); 2], [false; 2]);
        for side in [0, 1] {
            sides[side] = UniverseId(input.u64()?);
            has_friends[side] = input.u8()? != 0;
        }
        let helper = match input.u8()? {
            0 => None,
            _ => Some(Helper {
                fleet: UniverseId(input.u64()?),
                side: usize::from(input.u8()? != 0),
                at_s: input.u32()?,
            }),
        };
        Ok(Self {
            place,
            at_mm,
            began_ms,
            seconds,
            sides,
            has_friends,
            helper,
            seed: input.u64()?,
        })
    }
}

/// A ship in the middle of a fight.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fighter {
    /// Its group, its side, and its place in the group.
    pub fleet: UniverseId,
    pub side: usize,
    pub nth: usize,
    pub end: ShipEnd,
    pub cargo: Cargo,
    pub choice: Choice,
    /// The place of the ship that it attacks in the list of all ships of the fight.
    pub target: Option<usize>,
}

/// How a fight ends for the ships of both sides, in the order in which they came.
type Ends = [Vec<ShipEnd>; 2];

/// What counts of a group in a fight of a gap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct Party {
    /// The record of the kind `traffic`.
    of: InternId,
    ships: u8,
    /// How whole the hull of the weakest ship is, from 1 to [`HULLS`], and those of the others
    /// on average.
    hulls: [u8; 2],
    has_cargo: bool,
}

impl Party {
    fn of(fleet: &super::Fleet) -> Self {
        let hulls = || fleet.ships.iter().map(|ship| u32::from(ship.hull));
        let (weakest, sum) = (hulls().min().unwrap_or(0), hulls().sum::<u32>());
        let others = (fleet.ships.len() as u32).saturating_sub(1).max(1);
        Self {
            of: fleet.of,
            ships: u8::try_from(fleet.ships.len()).unwrap_or(u8::MAX),
            hulls: [weakest, (sum - weakest) / others].map(|hull| {
                let most = u32::from(HULLS);
                (hull * most).div_ceil(u32::from(WHOLE)).clamp(1, most) as u8
            }),
            has_cargo: fleet.cargo.is_some(),
        }
    }

    /// The hull of a ship as a share. The weakest one is the first.
    fn hull(&self, nth: usize) -> f32 {
        f32::from(self.hulls[usize::from(nth > 0)]) / f32::from(HULLS)
    }

    fn entrants(&self, skies: Skies<'_>) -> Option<Vec<Entrant>> {
        let def = skies.catalog.traffic_of(self.of)?;
        let profile = def.profile.as_ref()?;
        let ships = (0..usize::from(self.ships)).map(|nth| Entrant {
            profile: Arc::clone(profile),
            hull: self.hull(nth),
            cargo: cargo_of(def, self.has_cargo),
        });
        Some(ships.collect())
    }

    fn number(&self) -> u64 {
        let state = [
            self.ships,
            self.hulls[0],
            self.hulls[1],
            u8::from(self.has_cargo),
        ];
        mix64(self.of.0 ^ u64::from(u32::from_le_bytes(state)))
    }

    /// The ships lose the same share of their hulls as those of the party.
    fn scale(&self, ships: &[FleetShip], ends: &mut [ShipEnd]) {
        let weakest = (0..ships.len()).min_by_key(|nth| ships[*nth].hull);
        let weakest = weakest.unwrap_or(0);
        if weakest < ends.len() {
            ends.swap(0, weakest);
        }
        for (nth, (ship, end)) in ships.iter().zip(ends).enumerate() {
            let before = if nth == weakest { 0 } else { 1 };
            end.hull *= f32::from(ship.hull) / f32::from(WHOLE) / self.hull(before);
        }
    }
}

/// What counts in a fight of a gap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) struct Meeting {
    /// The attackers and the others.
    sides: [Party; 2],
    /// Who comes when a side calls.
    friends: [Option<Party>; 2],
    /// Which one of the [`COURSES`] it is.
    nth: u8,
}

impl Meeting {
    fn seed(&self) -> u64 {
        let friends = self
            .friends
            .map(|friend| friend.map_or(0, |friend| friend.number()));
        let sides = self.sides.map(|side| side.number());
        (sides.into_iter().chain(friends))
            .fold(u64::from(self.nth), |seed, number| mix64(seed ^ number))
    }

    /// How the fight goes.
    fn course(&self, skies: Skies<'_>) -> Option<Course> {
        let sides = [
            self.sides[0].entrants(skies)?,
            self.sides[1].entrants(skies)?,
        ];
        let vehicles = skies.vehicles;
        let rules = skies.fights;
        let mut fight = Skirmish::new(
            vehicles,
            rules.skirmish,
            [&sides[0], &sides[1]],
            self.seed(),
        );
        let has_friends = self.friends.map(|friend| friend.is_some());
        let (mut helps, mut has_come) = (None::<(usize, u32)>, None);
        while !fight.is_over() && fight.seconds() < rules.longest_s {
            if let Some((side, _)) = helps.filter(|(_, at_s)| *at_s == fight.seconds()) {
                let ships = self.friends[side].and_then(|friend| friend.entrants(skies));
                fight.join(vehicles, side, &ships.unwrap_or_else(Vec::new));
                has_come = Some(side);
            }
            let called = fight.step(vehicles, has_friends);
            helps = helps.or_else(|| {
                let side = (0..2).find(|side| called[*side] && has_friends[*side])?;
                Some((side, fight.seconds() + rules.help_s))
            });
        }
        Some(Course {
            ends: [0, 1].map(|side| fight.ships(side).copied().collect()),
            seconds: fight.seconds(),
            has_come,
        })
    }
}

/// How a fight of a gap ends, and how many seconds it takes.
#[derive(Debug, Clone)]
pub(super) struct Course {
    ends: Ends,
    seconds: u32,
    /// The side whose friends came to help.
    has_come: Option<usize>,
}

/// The fights of the gaps that were worked out already. Never iterated.
pub(super) type Known = super::TwoGen<Meeting, Course>;

/// What the ships of a group have on board.
fn cargo_of(def: &TrafficDef, has_cargo: bool) -> Cargo {
    match (has_cargo, def.record.does) {
        (false, _) => Cargo::None,
        (true, TrafficWork::Raid) => Cargo::Loot,
        (true, _) => Cargo::Own,
    }
}

fn thousandths(hull: f32) -> u16 {
    (hull * f32::from(WHOLE))
        .round()
        .clamp(1.0, f32::from(WHOLE)) as u16
}

impl Traffic {
    /// The fights that go on now, each with the number of the group that attacks.
    pub fn fights(&self) -> impl Iterator<Item = (UniverseId, &Fight)> {
        self.fights.iter().map(|(id, fight)| (*id, fight))
    }

    /// The fight in which the group `id` takes part, and its number.
    pub fn fight_of(&self, id: UniverseId) -> Option<(UniverseId, &Fight)> {
        let key = self.fleets.get(&id)?.fight?;
        Some((key, self.fights.get(&key)?))
    }

    /// The ships of a group as they go into a fight.
    fn entrants(&self, skies: Skies<'_>, id: UniverseId) -> Option<Vec<Entrant>> {
        let fleet = self.fleets.get(&id)?;
        let def = skies.catalog.traffic_of(fleet.of)?;
        let profile = def.profile.as_ref()?;
        let cargo = cargo_of(def, fleet.cargo.is_some());
        let ships = fleet.ships.iter().map(|ship| Entrant {
            profile: Arc::clone(profile),
            hull: f32::from(ship.hull) / f32::from(WHOLE),
            cargo,
        });
        Some(ships.collect())
    }

    /// Lets the fight go on for `seconds` or to its end. `friends` are the groups that a side
    /// can call. The answer has who came. When it is known already who comes, nobody else
    /// does.
    fn play(
        &self,
        skies: Skies<'_>,
        fight: &Fight,
        friends: Option<[Option<UniverseId>; 2]>,
        seconds: u32,
    ) -> Option<(Skirmish, Option<Helper>)> {
        let vehicles = skies.vehicles;
        let left = self.entrants(skies, fight.sides[0])?;
        let right = self.entrants(skies, fight.sides[1])?;
        let mut course =
            Skirmish::new(vehicles, skies.fights.skirmish, [&left, &right], fight.seed);
        let mut helper = fight.helper;
        let mut has_come = None;
        while !course.is_over() && course.seconds() < seconds {
            if let Some(helper) = helper.filter(|helper| helper.at_s == course.seconds()) {
                let ships = self.entrants(skies, helper.fleet).unwrap_or_else(Vec::new);
                course.join(vehicles, helper.side, &ships);
                has_come = Some(helper);
            }
            let called = course.step(vehicles, fight.has_friends);
            let Some(friends) = friends.filter(|_| helper.is_none()) else {
                continue;
            };
            helper = [0, 1].into_iter().find_map(|side: usize| {
                Some(Helper {
                    fleet: friends[side].filter(|_| called[side])?,
                    side,
                    at_s: course.seconds() + skies.fights.help_s,
                })
            });
        }
        Some((course, has_come))
    }

    /// The group `id` comes past `place` so many times. The answer is an enemy who waits
    /// there and attacks it.
    fn meet(
        &mut self,
        skies: Skies<'_>,
        id: UniverseId,
        (place, passes): (InternId, u32),
        at_ms: u64,
    ) -> Option<UniverseId> {
        let fleet = self.fleets.get(&id)?;
        if fleet.is_real || fleet.fight.is_some() || fleet.ships.is_empty() {
            return None;
        }
        let waiting = self.outside.get(&place)?;
        if waiting.is_empty() {
            return None;
        }
        let own = skies.catalog.traffic_of(fleet.of)?;
        own.profile.as_ref()?;
        let (faction, fleet_seed, fleet_steps) = (own.record.faction, fleet.seed, fleet.steps);
        let mut enemies = std::mem::take(&mut self.plans.scratch.enemies);
        enemies.clear();
        for &other in waiting {
            if other == id {
                continue;
            }
            let Some(enemy) = self.fleets.get(&other) else {
                continue;
            };
            if enemy.busy_until_ms > at_ms
                || enemy.ships.iter().any(|ship| ship.hull < skies.fights.fit)
            {
                continue;
            }
            let Some(def) = skies.catalog.traffic_of(enemy.of) else {
                continue;
            };
            // Raiders bring their loot away before they attack somebody else.
            let has_loot = def.record.does == TrafficWork::Raid && enemy.cargo.is_some();
            if def.profile.is_some() && !has_loot && (skies.at_war)(def.record.faction, faction) {
                enemies.push((other, def.record.meets));
            }
        }
        let count = u32::try_from(enemies.len()).ok().filter(|count| *count > 0);
        let found = count.and_then(|count| {
            let seed = mix64(skies.seed ^ fleet_seed) ^ mix64(place.0 ^ MEETS);
            let mut dice = SimRng::new(seed, u64::from(fleet_steps));
            let (enemy, chance) = enemies[dice.below(count) as usize];
            let is_met = (0..passes.min(MOST_PASSES)).any(|_| dice.unit() < chance);
            is_met.then_some(enemy)
        });
        self.plans.scratch.enemies = enemies;
        found
    }

    /// The group `id` comes past `place`, and an enemy there may attack it. The answer is
    /// whether it did. In a gap the fight is over at once.
    pub(super) fn pass(
        &mut self,
        skies: Skies<'_>,
        id: UniverseId,
        (place, passes): (InternId, u32),
        (at_ms, is_gap): (u64, bool),
        told: &mut Vec<TrafficEvent>,
    ) -> bool {
        if self.outside.is_empty() {
            return false;
        }
        let Some(enemy) = self.meet(skies, id, (place, passes), at_ms) else {
            return false;
        };
        if is_gap {
            self.fight_at_once(skies, [enemy, id], (place, at_ms), told);
            return true;
        }
        let from_m = self.waiting(skies.catalog, enemy, place, at_ms);
        let at_mm = from_m.map(|at| at.map(|part| (part * 1_000.0).round() as i64));
        at_mm.is_some_and(|at_mm| self.attack(skies, [enemy, id], (place, at_mm), at_ms, told))
    }

    /// The group `sides[0]` attacks the group `sides[1]` near a place. The answer is whether
    /// there is a fight now.
    pub fn attack(
        &mut self,
        skies: Skies<'_>,
        sides: [UniverseId; 2],
        (place, at_mm): (InternId, [i64; 3]),
        at_ms: u64,
        told: &mut Vec<TrafficEvent>,
    ) -> bool {
        let Some([own, other]) = self.both(sides) else {
            return false;
        };
        let seed = mix64(skies.seed ^ own.seed ^ mix64(other.seed)) ^ mix64(at_ms);
        let friends = [0, 1].map(|side: usize| self.friend(skies, sides, side, place));
        let mut fight = Fight {
            place,
            at_mm,
            began_ms: at_ms,
            seconds: 0,
            sides,
            has_friends: friends.map(|friend| friend.is_some()),
            helper: None,
            seed,
        };
        let longest_s = skies.fights.longest_s;
        let Some((course, helper)) = self.play(skies, &fight, Some(friends), longest_s) else {
            return false;
        };
        (fight.seconds, fight.helper) = (course.seconds().max(1), helper);
        let (key, until_ms) = (sides[0], fight.until_ms());
        for (id, _) in fight.groups() {
            self.change(id, |fleet| {
                fleet.fight = Some(key);
                // Nothing else happens to them until the fight is over. Whoever was about to
                // arrive is late, and so is everybody whose way has only begun.
                match &mut fleet.stay {
                    Stay::At { until_ms: own, .. } => *own = (*own).max(until_ms),
                    Stay::Way { until_ms: own, .. } => *own += until_ms - at_ms,
                }
            });
        }
        self.put_fight(key, fight);
        told.push(TrafficEvent {
            fleet: key,
            at_ms,
            what: TrafficStep::Attacked(sides[1]),
        });
        true
    }

    fn both(&self, sides: [UniverseId; 2]) -> Option<[&super::Fleet; 2]> {
        let [a, b] = sides.map(|id| self.fleets.get(&id));
        let both = [a?, b?];
        (both.iter())
            .all(|fleet| fleet.fight.is_none() && !fleet.is_real && !fleet.ships.is_empty())
            .then_some(both)
    }

    /// A group that waits near `place` and would help the side `side` of a fight.
    fn friend(
        &self,
        skies: Skies<'_>,
        sides: [UniverseId; 2],
        side: usize,
        place: InternId,
    ) -> Option<UniverseId> {
        let waiting = self.outside.get(&place)?;
        let faction = |id: UniverseId| {
            let def = skies.catalog.traffic_of(self.fleets.get(&id)?.of)?;
            def.profile.as_ref().map(|_| def.record.faction)
        };
        let (own, enemy) = (faction(sides[side])?, faction(sides[1 - side])?);
        waiting
            .iter()
            .copied()
            .filter(|id| *id != sides[side] && *id != sides[1 - side])
            .find(|id| {
                faction(*id).is_some_and(|other| {
                    (skies.at_war)(other, enemy) && !(skies.at_war)(other, own)
                })
            })
    }

    pub(super) fn put_fight(&mut self, key: UniverseId, fight: Fight) {
        self.due.insert((fight.until_ms(), key));
        self.print ^= print_fight(key, &fight);
        self.fights.insert(key, fight);
    }

    fn take_fight(&mut self, key: UniverseId) -> Option<Fight> {
        let fight = self.fights.remove(&key)?;
        self.due.remove(&(fight.until_ms(), key));
        self.print ^= print_fight(key, &fight);
        Some(fight)
    }

    /// The fight with the number `key` is over at `at_ms`, or it is broken off then. What
    /// happened to the ships until then stays.
    pub fn end_fight(
        &mut self,
        skies: Skies<'_>,
        key: UniverseId,
        at_ms: u64,
        told: &mut Vec<TrafficEvent>,
    ) {
        let Some(fight) = self.fights.get(&key).copied() else {
            return;
        };
        let seconds = at_ms.saturating_sub(fight.began_ms) / 1_000;
        let seconds = u32::try_from(seconds).unwrap_or(u32::MAX);
        let course = self.play(skies, &fight, None, seconds.min(fight.seconds));
        self.take_fight(key);
        let mut from = [0; 2];
        let mut groups = Vec::new();
        for (id, side) in fight.groups() {
            let count = self.fleets.get(&id).map_or(0, |fleet| fleet.ships.len());
            let is_there = fight
                .helper
                .is_none_or(|helper| helper.fleet != id || seconds > helper.at_s);
            if is_there {
                groups.push((id, side, from[side]..from[side] + count));
                from[side] += count;
            }
            self.change(id, |fleet| fleet.fight = None);
        }
        if let Some((course, _)) = course {
            let ends = [0, 1].map(|side| course.ships(side).copied().collect::<Vec<_>>());
            self.settle(skies, &groups, &ends, at_ms, told);
        }
    }

    /// The groups of a fight get what is left of their ships, and the cargo that was thrown
    /// away goes to the raiders of the other side.
    fn settle(
        &mut self,
        skies: Skies<'_>,
        groups: &[(UniverseId, usize, std::ops::Range<usize>)],
        ends: &Ends,
        at_ms: u64,
        told: &mut Vec<TrafficEvent>,
    ) {
        let mut loot = Vec::new();
        for (id, side, ships) in groups {
            let id = *id;
            // A saved fight can go on with other records. The group that came to help then has no
            // ships in it when its record is gone, or when the fight is over before it comes.
            let Some(ends) = ends[*side].get(ships.clone()) else {
                continue;
            };
            self.change(id, |fleet| {
                for (ship, end) in fleet.ships.iter_mut().zip(ends) {
                    ship.hull = thousandths(end.hull);
                }
            });
            let mut tell = |what| {
                told.push(TrafficEvent {
                    fleet: id,
                    at_ms,
                    what,
                });
            };
            // From the last one on, so that the places of the others stay the same.
            for (nth, end) in ends.iter().enumerate().rev() {
                let gives = end.has_dropped || end.fate == Fate::Surrendered;
                if let Some((good, units)) = gives.then(|| self.drop_cargo(id, nth)).flatten() {
                    tell(TrafficStep::Dropped { good, units });
                    loot.push((id, *side, (good, units)));
                }
                if end.fate == Fate::Surrendered {
                    tell(TrafficStep::Surrendered);
                }
                if matches!(end.fate, Fate::Down | Fate::Surrendered)
                    && let Some(event) = self.lose_at(skies, id, (nth, gives), at_ms)
                {
                    tell(event.what);
                }
            }
        }
        for (from, side, (good, units)) in loot {
            let raiders = groups.iter().filter(|(_, other, _)| *other != side);
            let took = raiders.map(|(id, ..)| *id).find_map(|id| {
                let fleet = self.fleets.get(&id)?;
                let raids = |def: &TrafficDef| def.record.does == TrafficWork::Raid;
                (skies.catalog.traffic_of(fleet.of)).filter(|def| raids(def))?;
                let units = self.take_cargo(skies, id, (good, units));
                (units > 0).then_some((id, units))
            });
            if let Some((fleet, units)) = took {
                let what = TrafficStep::Took { from, good, units };
                told.push(TrafficEvent { fleet, at_ms, what });
            }
        }
    }

    /// A fight in a gap near `place`. It is over at once, and the groups lose the time that it
    /// takes.
    fn fight_at_once(
        &mut self,
        skies: Skies<'_>,
        sides: [UniverseId; 2],
        (place, at_ms): (InternId, u64),
        told: &mut Vec<TrafficEvent>,
    ) {
        let Some(both) = self.both(sides) else {
            return;
        };
        let seed = mix64(skies.seed ^ both[0].seed ^ mix64(both[1].seed)) ^ mix64(at_ms);
        let friends = [0, 1].map(|side: usize| self.friend(skies, sides, side, place));
        let party = |id: UniverseId| {
            let fleet = self.fleets.get(&id)?;
            (fleet.busy_until_ms <= at_ms).then(|| Party::of(fleet))
        };
        let meeting = Meeting {
            sides: both.map(Party::of),
            friends: friends.map(|friend| friend.and_then(party)),
            nth: SimRng::new(seed, 0).below(COURSES) as u8,
        };
        self.plans.use_catalog(skies.catalog);
        let known = self.plans.fights.get(&meeting).cloned();
        let Some(mut course) = known.or_else(|| {
            let course = meeting.course(skies)?;
            Some(self.plans.fights.insert_and_get(meeting, course).clone())
        }) else {
            return;
        };
        told.push(TrafficEvent {
            fleet: sides[0],
            at_ms,
            what: TrafficStep::Attacked(sides[1]),
        });
        let busy_ms = u64::from(course.seconds) * 1_000;
        let helper = course
            .has_come
            .and_then(|side| Some((friends[side]?, side)));
        let mut from = [0; 2];
        let mut groups = Vec::new();
        let all = [(sides[0], 0), (sides[1], 1)].into_iter().chain(helper);
        for (nth, (id, side)) in all.enumerate() {
            let party = match nth {
                0 | 1 => Some(meeting.sides[side]),
                _ => meeting.friends[side],
            };
            let (Some(fleet), Some(party)) = (self.fleets.get(&id), party) else {
                continue;
            };
            let ships = from[side]..from[side] + fleet.ships.len();
            from[side] = ships.end;
            party.scale(&fleet.ships, &mut course.ends[side][ships.clone()]);
            groups.push((id, side, ships));
            self.change(id, |fleet| {
                fleet.busy_until_ms = at_ms + busy_ms;
                // Who waits there has the time for it, and whoever comes past is late.
                match &mut fleet.stay {
                    Stay::At { until_ms, .. } if nth != 1 => {
                        *until_ms = (*until_ms).max(at_ms + busy_ms);
                    }
                    Stay::At { until_ms, .. } | Stay::Way { until_ms, .. } => *until_ms += busy_ms,
                }
            });
        }
        self.settle(skies, &groups, &course.ends, at_ms, told);
    }

    /// All ships of a fight as they are at `at_ms`, also those that are out of action.
    pub fn fighters(&self, skies: Skies<'_>, key: UniverseId, at_ms: u64) -> Vec<Fighter> {
        let Some(fight) = self.fights.get(&key) else {
            return Vec::new();
        };
        let seconds = at_ms.saturating_sub(fight.began_ms) / 1_000;
        let seconds = u32::try_from(seconds).unwrap_or(u32::MAX);
        let Some((course, helper)) = self.play(skies, fight, None, seconds.min(fight.seconds))
        else {
            return Vec::new();
        };
        let first = [0, course.ships(0).count()];
        let mut all = Vec::new();
        for side in [0, 1] {
            let mut left = course.ships(side).copied().enumerate();
            for (id, own) in fight.groups().filter(|(_, own)| *own == side) {
                if fight.helper.is_some_and(|one| one.fleet == id) && helper.is_none() {
                    continue;
                }
                let count = self.fleets.get(&id).map_or(0, |fleet| fleet.ships.len());
                for nth in 0..count {
                    let Some((at, end)) = left.next() else { break };
                    let target = course.target(side, at);
                    all.push(Fighter {
                        fleet: id,
                        side: own,
                        nth,
                        end,
                        cargo: course.cargo(side, at),
                        choice: course.choice(side, at),
                        target: target.map(|foe| first[1 - side] + foe),
                    });
                }
            }
        }
        all
    }

    pub(super) fn encode_fights(&self, out: &mut Writer) {
        out.u32(self.fights.len() as u32);
        for (key, fight) in &self.fights {
            out.u64(key.0);
            fight.encode(out);
        }
    }

    pub(super) fn decode_fights(&mut self, input: &mut ByteReader<'_>) -> Result<(), DecodeError> {
        for _ in 0..input.u32()? {
            let key = UniverseId(input.u64()?);
            let fight = Fight::decode(input)?;
            self.put_fight(key, fight);
        }
        Ok(())
    }
}

fn print_fight(key: UniverseId, fight: &Fight) -> u64 {
    let mut print = super::fold_print(2, key.0);
    print = super::fold_print(print, fight.place.0);
    for part in fight.at_mm {
        print = super::fold_print(print, part as u64);
    }
    print = super::fold_print(print, fight.began_ms);
    let flags = u64::from(fight.has_friends[0])
        | (u64::from(fight.has_friends[1]) << 1)
        | (u64::from(fight.helper.is_some()) << 2);
    print = super::fold_print(print, (u64::from(fight.seconds) << 32) | flags);
    print = super::fold_print(print, fight.sides[0].0);
    print = super::fold_print(print, fight.sides[1].0);
    if let Some(helper) = fight.helper {
        print = super::fold_print(print, helper.fleet.0);
        print = super::fold_print(
            print,
            (u64::from(helper.at_s) << 8) | u64::from(helper.side != 0),
        );
    }
    super::fold_print(print, fight.seed)
}
