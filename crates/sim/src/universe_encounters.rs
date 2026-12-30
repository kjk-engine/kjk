//! Ships that are at a point of interest when a player comes there.
//!
//! The first player who comes to such a place sets a scene there. The star systems say which
//! ships belong to it ([`space_api::EncounterProvider`]). They can be damaged, attack each
//! other or drift out of action. The ships become crafts when a player is close to one of
//! them, and they are taken away when all players are far away again. The scene keeps where
//! they were and how much of their hulls was left. A ship that was destroyed, that got away
//! or that a player took is gone for good.
//!
//! While no player is near, nothing moves in a scene. Enemies who are there still fight. Such a
//! fight is worked out at once, like one of the traffic ([`FarFight`]), and the ships have what
//! is left of them when it ends or when a player comes back in the middle of it.
//!
//! All of this happens once a second, together with the traffic (`universe_traffic`), and only in
//! a game that has traffic.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use rules::RuleBook;
use sim_core::rng::mix64;
use sim_core::{CellId, DetQuat, InternId, Medium, PartInstanceId, SimId};
use sim_world::craft::{Cargo, Choice, CraftPilot, RigidState, Wing};
use space_api::{HOUR_MS, Skies, Visit};
use vehicle_api::records::{EncounterGroup, EncounterSide};
use vehicle_api::skirmish::{CombatProfile, Entrant, Fate, Skirmish};
use vehicle_api::{PartRules, check_groups};

use crate::combat::sheet::factions;
use crate::universe::Universe;
use crate::universe_space::{Place, within};
use crate::universe_traffic::{Watcher, between, moved, signature_of, stays};
use crate::universe_travel::Origin;
use crate::wire::{DecodeError, Reader, Writer};
use crate::world::craft_docks;
use crate::world::craft_fleets::{self, Coming, Seen};

/// A whole hull has so many thousandths.
const WHOLE: u16 = 1_000;

/// The group of all objects at a place that nobody flies ([`Ship::is_object`]).
const OBJECTS: u8 = u8::MAX;

/// A ship of a scene, or an object that nobody flies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Ship {
    /// The record of the vehicle, the loadout or the object.
    ship: InternId,
    /// An object has none.
    pilot: InternId,
    formation: InternId,
    /// The number of its group, and its own number in the group.
    group: u8,
    nth: u8,
    faction: u8,
    /// It has the same enemies as the players.
    party: bool,
    /// The group that it attacks.
    attacks: Option<u8>,
    /// The group at whose ships it is docked, until it has left its port.
    docked_at: Option<u8>,
    /// From when on it is there, in the time of the galaxy.
    from_ms: u64,
    /// Where it was when no player was near any more, in millimetres from the middle of the
    /// place, along the axes of the star system.
    at: Place,
    rot: DetQuat,
    /// How much of its hull is left, in thousandths. A ship that is out of action has 0.
    hull: u16,
    has_given_up: bool,
    /// The craft that it is while a player is near, and the cell of the craft.
    craft: Option<(SimId, CellId)>,
}

/// The ships and objects at one point of interest.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Scene {
    /// How often it was set.
    times: u32,
    /// When a player was at the place for the last time, in the time of the galaxy.
    seen_ms: u64,
    ships: Vec<Ship>,
    /// The fight that goes on there without a player.
    fight: Option<FarFight>,
    /// When the ships look for enemies again while no player is near, in the time of the galaxy.
    /// They do it when the last player has left, after a fight, and when others come.
    looks_ms: Option<u64>,
}

/// A fight at a point of interest that goes on while no player is near.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct FarFight {
    began_ms: u64,
    /// How long it goes on.
    seconds: u32,
    seed: u64,
    /// The ships of both sides in the order in which they come: the place in the list of the
    /// scene, and in which second the ship comes.
    sides: [Vec<(u8, u32)>; 2],
}

impl FarFight {
    fn until_ms(&self) -> u64 {
        self.began_ms + u64::from(self.seconds) * 1_000
    }

    /// Lets the fight go on for `seconds` or to its end.
    fn play(&self, skies: Skies<'_>, ships: &[Ship], seconds: u32) -> Skirmish {
        let mut known = BTreeMap::new();
        let mut coming = |side: usize, second: u32| -> Vec<Entrant> {
            let new = self.sides[side].iter().filter(|(_, at_s)| *at_s == second);
            new.filter_map(|(nth, _)| {
                let ship = ships.get(usize::from(*nth))?;
                let profile = known
                    .entry((ship.ship, ship.pilot))
                    .or_insert_with(|| ship.profile(skies));
                Some(Entrant {
                    profile: profile.clone()?,
                    hull: f32::from(ship.hull) / f32::from(WHOLE),
                    cargo: Cargo::None,
                })
            })
            .collect()
        };
        let first = [coming(0, 0), coming(1, 0)];
        let (vehicles, rules) = (skies.vehicles, skies.fights.skirmish);
        let mut course = Skirmish::new(vehicles, rules, [&first[0], &first[1]], self.seed);
        while !course.is_over() && course.seconds() < seconds {
            course.step(vehicles, [false; 2]);
            for side in [0, 1] {
                let new = coming(side, course.seconds());
                if !new.is_empty() {
                    course.join(vehicles, side, &new);
                }
            }
        }
        course
    }

    fn encode(&self, out: &mut Writer) {
        out.u64(self.began_ms);
        out.u32(self.seconds);
        out.u64(self.seed);
        for side in &self.sides {
            out.u8(side.len() as u8);
            for (nth, at_s) in side {
                out.u8(*nth);
                out.u32(*at_s);
            }
        }
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let mut own = Self {
            began_ms: input.u64()?,
            seconds: input.u32()?,
            seed: input.u64()?,
            ..Self::default()
        };
        for side in &mut own.sides {
            for _ in 0..input.u8()? {
                side.push((input.u8()?, input.u32()?));
            }
        }
        Ok(own)
    }
}

impl Scene {
    /// What happens without a player until `now_ms`. After a long time several fights can follow
    /// each other.
    fn go_on(&mut self, skies: Skies<'_>, place: InternId, now_ms: u64) {
        if self.ships.iter().any(|ship| ship.craft.is_some()) {
            return;
        }
        loop {
            if let Some(fight) = &self.fight {
                if now_ms < fight.until_ms() {
                    return;
                }
                self.settle(skies, now_ms);
            } else if let Some(at_ms) = self.looks_ms.filter(|at_ms| *at_ms <= now_ms) {
                self.look(skies, place, at_ms);
            } else {
                return;
            }
        }
    }

    /// The ships look for enemies at `now_ms`, and a fight begins when there are some.
    fn look(&mut self, skies: Skies<'_>, place: InternId, now_ms: u64) {
        let later = self.ships.iter().map(|ship| ship.from_ms);
        self.looks_ms = later.filter(|from_ms| *from_ms > now_ms).min();
        let Some(sides) = sides_of(skies, &self.ships, now_ms) else {
            return;
        };
        let seed = mix64(mix64(skies.seed ^ place.0) ^ u64::from(self.times)) ^ mix64(now_ms);
        let mut fight = FarFight {
            began_ms: now_ms,
            seconds: 0,
            seed,
            sides,
        };
        let course = fight.play(skies, &self.ships, skies.fights.longest_s);
        fight.seconds = course.seconds().max(1);
        self.fight = Some(fight);
    }

    /// The fight is over at `now_ms`, or it is broken off then. What happened to the ships until
    /// then stays.
    fn settle(&mut self, skies: Skies<'_>, now_ms: u64) {
        let Some(fight) = self.fight.take() else {
            return;
        };
        let seconds = now_ms.saturating_sub(fight.began_ms) / 1_000;
        let seconds = u32::try_from(seconds).map_or(fight.seconds, |own| own.min(fight.seconds));
        let course = fight.play(skies, &self.ships, seconds);
        // After a load the record of a ship or of its pilot can be gone. That ship took no part.
        let fought: BTreeSet<u8> = (0..=u8::MAX)
            .zip(&self.ships)
            .filter(|(_, ship)| ship.profile(skies).is_some())
            .map(|(nth, _)| nth)
            .collect();
        let mut fled = BTreeSet::new();
        for (side, own) in fight.sides.iter().enumerate() {
            let own = own.iter().filter(|(nth, _)| fought.contains(nth));
            for ((nth, _), end) in own.zip(course.ships(side)) {
                let Some(ship) = self.ships.get_mut(usize::from(*nth)) else {
                    continue;
                };
                let hull = (end.hull * f32::from(WHOLE)).round();
                ship.hull = hull.clamp(1.0, f32::from(WHOLE)) as u16;
                match end.fate {
                    Fate::Fights => {}
                    Fate::Down => ship.hull = 0,
                    Fate::Surrendered => ship.has_given_up = true,
                    Fate::Fled => {
                        fled.insert(*nth);
                    }
                }
            }
        }
        let mut nth = 0;
        self.ships.retain(|_| {
            nth += 1;
            !fled.contains(&(nth - 1))
        });
        // The winners can have other enemies there. After a fight without a winner nothing
        // happens until somebody else comes.
        if course.winner().is_some() {
            self.looks_ms = Some(fight.until_ms().min(now_ms));
        }
    }
}

/// Who fights whom among `ships` at `now_ms` when no player is near. The first two groups that
/// are enemies begin, and everybody who is an enemy of only one of them helps the other one. That
/// goes for those who come later, too.
fn sides_of(skies: Skies<'_>, ships: &[Ship], now_ms: u64) -> Option<[Vec<(u8, u32)>; 2]> {
    // The ships whose crews can fight, by their groups.
    let mut groups: BTreeMap<u8, Vec<(u8, u32)>> = BTreeMap::new();
    for (nth, ship) in ships.iter().enumerate() {
        let Ok(nth) = u8::try_from(nth) else {
            break;
        };
        if ship.flies() && ship.profile(skies).is_some() {
            let late_s = ship.from_ms.saturating_sub(now_ms).div_ceil(1_000);
            let late_s = u32::try_from(late_s).unwrap_or(u32::MAX);
            groups.entry(ship.group).or_default().push((nth, late_s));
        }
    }
    let one_of = |group: u8| groups.get(&group).map(|own| &ships[usize::from(own[0].0)]);
    let are_enemies = |a: u8, b: u8| {
        let (Some(one), Some(other)) = (one_of(a), one_of(b)) else {
            return false;
        };
        one.attacks == Some(b)
            || other.attacks == Some(a)
            || (one.party, one.faction) != (other.party, other.faction)
                && (skies.at_war)(one.side(), other.side())
    };
    let is_there = |group: &u8| groups[group].iter().any(|(_, late_s)| *late_s == 0);
    let there: Vec<u8> = groups.keys().copied().filter(is_there).collect();
    let pairs = there
        .iter()
        .flat_map(|a| there.iter().map(move |b| (*a, *b)));
    let (one, other) = pairs
        .into_iter()
        .find(|(a, b)| a < b && are_enemies(*a, *b))?;
    let mut sides: [Vec<(u8, u32)>; 2] = [Vec::new(), Vec::new()];
    for (group, own) in &groups {
        let side = match (are_enemies(*group, other), are_enemies(*group, one)) {
            _ if *group == one => 0,
            _ if *group == other => 1,
            (true, false) => 0,
            (false, true) => 1,
            _ => continue,
        };
        sides[side].extend(own);
    }
    for side in &mut sides {
        side.sort_by_key(|(nth, late_s)| (*late_s, *nth));
    }
    Some(sides)
}

/// The scenes that players have come to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Scenes(BTreeMap<InternId, Scene>);

impl Scenes {
    pub(crate) fn encode(&self, out: &mut Writer) {
        out.u32(self.0.len() as u32);
        for (place, scene) in &self.0 {
            place.encode(out);
            out.u32(scene.times);
            out.u64(scene.seen_ms);
            out.u32(scene.ships.len() as u32);
            for ship in &scene.ships {
                ship.encode(out);
            }
            out.u8(u8::from(scene.fight.is_some()) | u8::from(scene.looks_ms.is_some()) << 1);
            if let Some(fight) = &scene.fight {
                fight.encode(out);
            }
            if let Some(looks_ms) = scene.looks_ms {
                out.u64(looks_ms);
            }
        }
    }

    pub(crate) fn decode(input: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let mut own = Self::default();
        for _ in 0..input.u32()? {
            let place = InternId::decode(input)?;
            let mut scene = Scene {
                times: input.u32()?,
                seen_ms: input.u64()?,
                ..Scene::default()
            };
            for _ in 0..input.u32()? {
                scene.ships.push(Ship::decode(input)?);
            }
            let has = input.u8()?;
            if has & 1 != 0 {
                scene.fight = Some(FarFight::decode(input)?);
            }
            if has & 2 != 0 {
                scene.looks_ms = Some(input.u64()?);
            }
            own.0.insert(place, scene);
        }
        Ok(own)
    }

    /// The cells of all ships of the scenes that are crafts now.
    pub(crate) fn cells(&self) -> impl Iterator<Item = CellId> {
        let ships = self.0.values().flat_map(|scene| &scene.ships);
        let ships = ships.filter(|ship| !ship.is_object());
        ships.filter_map(|ship| ship.craft.map(|(_, cell)| cell))
    }
}

impl Ship {
    fn encode(&self, out: &mut Writer) {
        for id in [self.ship, self.pilot, self.formation] {
            id.encode(out);
        }
        for part in [self.group, self.nth, self.faction] {
            out.u8(part);
        }
        let is = [
            self.party,
            self.has_given_up,
            self.attacks.is_some(),
            self.craft.is_some(),
            self.docked_at.is_some(),
        ];
        out.u8((is.iter().enumerate()).fold(0, |bits, (nth, is)| bits | u8::from(*is) << nth));
        out.u8(self.attacks.unwrap_or(0));
        if let Some(group) = self.docked_at {
            out.u8(group);
        }
        out.u64(self.from_ms);
        for part in self.at {
            out.u64(part as u64);
        }
        self.rot.encode(out);
        out.u16(self.hull);
        let (craft, cell) = self.craft.unwrap_or((SimId(0), CellId(0)));
        out.u32(craft.0);
        out.u32(cell.0);
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let [ship, pilot, formation] = [
            InternId::decode(input)?,
            InternId::decode(input)?,
            InternId::decode(input)?,
        ];
        let [group, nth, faction, bits, attacks] = [
            input.u8()?,
            input.u8()?,
            input.u8()?,
            input.u8()?,
            input.u8()?,
        ];
        let is = |nth: u8| bits & 1 << nth != 0;
        let docked_at = if is(4) { Some(input.u8()?) } else { None };
        Ok(Self {
            ship,
            pilot,
            formation,
            group,
            nth,
            faction,
            party: is(0),
            has_given_up: is(1),
            attacks: is(2).then_some(attacks),
            docked_at,
            from_ms: input.u64()?,
            at: [
                input.u64()? as i64,
                input.u64()? as i64,
                input.u64()? as i64,
            ],
            rot: DetQuat::decode(input)?,
            hull: input.u16()?,
            craft: {
                let craft = (SimId(input.u32()?), CellId(input.u32()?));
                is(3).then_some(craft)
            },
        })
    }

    /// Whether it is a thing that nobody flies, such as a cargo capsule.
    fn is_object(&self) -> bool {
        self.pilot == InternId::NONE
    }

    /// Whether somebody is on board who can still act.
    fn has_crew(&self) -> bool {
        self.hull > 0 && !self.is_object()
    }

    /// Whether it can fly and fight.
    fn flies(&self) -> bool {
        self.has_crew() && !self.has_given_up
    }

    /// The faction whose enemies it has. Those of the players have the enemies of the players.
    fn side(&self) -> u8 {
        match self.party {
            true => factions::PLAYER,
            false => self.faction,
        }
    }

    /// What it can do in a fight. There is no answer for a ship that cannot be damaged.
    fn profile(&self, skies: Skies<'_>) -> Option<Arc<CombatProfile>> {
        let fitted = skies.vehicles.named(self.ship)?;
        let (still, new) = (RigidState::default(), PartInstanceId::default);
        let ship = (skies.vehicles).craft_with(fitted, still, Medium::Vacuum, new);
        (skies
            .vehicles
            .profile(&ship, self.pilot, &PartRules::default()))
        .map(Arc::new)
    }
}

/// The objects at the place of `visit` when its scene is set.
fn objects_of(visit: &Visit<'_>) -> impl Iterator<Item = Ship> {
    let placed = visit.poi.record.placed_objects(visit.seed);
    let from_ms = visit.galaxy_ms;
    (placed.into_iter().enumerate()).map(move |(nth, placed)| Ship {
        ship: placed.object,
        pilot: InternId::NONE,
        formation: InternId::NONE,
        group: OBJECTS,
        nth: nth as u8,
        faction: factions::NEUTRAL,
        party: false,
        attacks: None,
        docked_at: None,
        from_ms,
        at: moved([0; 3], placed.at.metres()),
        rot: placed.rot,
        hull: 1_000,
        has_given_up: false,
        craft: None,
    })
}

/// The ships of `groups` when their scene is set at `now_ms`. Ships and pilots without a
/// record are left out, and a scene with a mistake in its numbers is empty.
fn ships_of(skies: Skies<'_>, groups: &BTreeMap<String, EncounterGroup>, now_ms: u64) -> Vec<Ship> {
    if check_groups(groups).is_err() {
        return Vec::new();
    }
    let number = |name: &String| groups.keys().position(|other| other == name);
    let mut ships = Vec::new();
    for (group, own) in groups.values().enumerate() {
        let formation = InternId::of(&own.formation);
        let (ship, pilot) = (InternId::of(&own.ship), InternId::of(&own.pilot));
        let is_ship =
            (skies.vehicles.named(ship)).is_some_and(|(vehicle, _)| vehicle.object.is_none());
        if !is_ship || skies.vehicles.pilot(pilot).is_none() {
            continue;
        }
        let middle = RigidState::default();
        let places = skies.vehicles.formation(formation);
        let Some(front) = own.place(&middle) else {
            continue;
        };
        for nth in 0..own.count {
            let place = places
                .filter(|_| nth > 0)
                .and_then(|places| places.place(nth, &front));
            let (at, rot) = place.map_or((front.pos, front.rot), |place| (place.at, place.rot));
            ships.push(Ship {
                ship,
                pilot,
                formation,
                group: group as u8,
                nth,
                faction: own.faction.unwrap_or(factions::HOSTILE_1),
                party: own.side == EncounterSide::Ally,
                attacks: (own.attacks.as_ref())
                    .and_then(number)
                    .map(|other| other as u8),
                docked_at: (own.docked_at.as_ref())
                    .and_then(number)
                    .map(|other| other as u8),
                from_ms: now_ms + own.after_ms(),
                at: moved([0; 3], at.metres()),
                rot,
                hull: own.hull_of(nth),
                has_given_up: false,
                craft: None,
            });
        }
    }
    ships
}

impl Universe {
    /// The ships at the points of interest that are crafts now, each with the point of
    /// interest that it belongs to.
    pub fn encounter_crafts(&self) -> impl Iterator<Item = (InternId, SimId)> {
        self.in_scenes(false)
    }

    /// The same for the objects at the points of interest that nobody flies.
    pub fn encounter_objects(&self) -> impl Iterator<Item = (InternId, SimId)> {
        self.in_scenes(true)
    }

    fn in_scenes(&self, objects: bool) -> impl Iterator<Item = (InternId, SimId)> {
        self.space.scenes.0.iter().flat_map(move |(place, scene)| {
            let ships = scene.ships.iter();
            let ships = ships.filter(move |ship| ship.is_object() == objects);
            let crafts = ships.filter_map(|ship| ship.craft);
            crafts.map(|(id, _)| (*place, id))
        })
    }

    /// How many ships are left at the point of interest `place`, with those that are out of
    /// action. There is no number when no player was ever there.
    pub fn encounter_ships(&self, place: InternId) -> Option<usize> {
        let ships = &self.space.scenes.0.get(&place)?.ships;
        Some(ships.iter().filter(|ship| !ship.is_object()).count())
    }

    /// The part of a second in which the scenes are set, shown and kept.
    pub(crate) fn play_scenes(&mut self, (skies, now_ms): (Skies<'_>, u64), watchers: &[Watcher]) {
        let mut scenes = std::mem::take(&mut self.space.scenes);
        // The records of the place can be gone. Its crafts are like all others then. A place
        // in a system of a generator is unknown only as long as nobody is near.
        let own = |place: InternId| skies.catalog.poi(place).is_some();
        (scenes.0).retain(|place, _| skies.catalog.grows() || own(*place));
        let rules = self.rules();
        let ids: BTreeSet<SimId> = (scenes.0.values().flat_map(|scene| &scene.ships))
            .filter_map(|ship| ship.craft.map(|(id, _)| id))
            .collect();
        let seen = self.look_at(&ids);
        for scene in scenes.0.values_mut() {
            self.keep((scene, now_ms), &seen, (watchers, &rules));
        }
        let mut visited: BTreeMap<InternId, Vec<Watcher>> = BTreeMap::new();
        for watcher in watchers {
            let Some(catalog) = self.sky(watcher.cell).map(|sky| sky.catalog) else {
                continue;
            };
            let poi = match watcher.origin {
                Origin::At(place) => catalog.poi(place),
                _ => None,
            };
            let radius_m = poi.map(|poi| (poi.record.radius_km * 1_000.0) as f32);
            if let (Some(poi), Some(radius_m)) = (poi, radius_m)
                && within(watcher.at, watcher.middle, radius_m)
            {
                visited.entry(poi.id).or_default().push(*watcher);
            }
        }
        for (place, watchers) in visited {
            let sky = watchers.first().and_then(|one| self.sky(one.cell));
            let Some(catalog) = sky.map(|sky| sky.catalog) else {
                continue;
            };
            let Some(poi) = catalog.poi(place) else {
                continue;
            };
            let scene = scenes.0.entry(place).or_default();
            let away_ms = now_ms.saturating_sub(scene.seen_ms);
            let again = poi.record.again_h.is_some_and(|hours| {
                away_ms as f64 >= f64::from(hours) * HOUR_MS as f64
                    && scene.ships.iter().all(|ship| ship.craft.is_none())
            });
            if scene.times == 0 || again {
                let visit = Visit {
                    catalog: &catalog,
                    vehicles: skies.vehicles,
                    poi,
                    galaxy_ms: now_ms,
                    times: scene.times,
                    seed: mix64(mix64(skies.seed ^ place.0) ^ u64::from(scene.times)),
                };
                let groups = catalog.encounters().create(&visit);
                scene.ships = ships_of(skies, &groups.unwrap_or_else(BTreeMap::new), now_ms);
                scene.ships.extend(objects_of(&visit));
                scene.times = scene.times.saturating_add(1);
                (scene.fight, scene.looks_ms) = (None, None);
            }
            scene.seen_ms = now_ms;
            // The universe does not have the scenes at the moment, so it does not count their ships.
            let real: Vec<CellId> = scenes.cells().collect();
            let scene = scenes.0.entry(place).or_default();
            self.show(scene, (skies, now_ms), (&watchers, &real));
        }
        for (place, scene) in &mut scenes.0 {
            scene.go_on(skies, *place, now_ms);
        }
        self.space.scenes = scenes;
    }

    /// Notes what happened to the crafts of a scene. When no player is near to one of them,
    /// they are taken away.
    fn keep(
        &mut self,
        (scene, now_ms): (&mut Scene, u64),
        seen: &BTreeMap<SimId, (CellId, Seen)>,
        (watchers, rules): (&[Watcher], &RuleBook),
    ) {
        let is_far = |own: &Self, cell: CellId, craft: &Seen| {
            let frame = own.frames().get(&cell);
            let at = frame.map(|frame| crate::universe_space::place(frame, craft.at));
            at.is_none_or(|at| !stays(watchers, (at, craft.signature), rules))
        };
        let (mut is_near, mut is_held) = (false, false);
        let was_real = scene.ships.iter().any(|ship| ship.craft.is_some());
        let mut ships = std::mem::take(&mut scene.ships);
        ships.retain_mut(|ship| {
            let Some((id, cell)) = ship.craft else {
                return true;
            };
            let Some((home, craft)) = seen.get(&id) else {
                // It is in a stored cell, or it does not exist any more.
                is_held |= self.is_stored(cell);
                return self.is_stored(cell);
            };
            // An object breaks up as soon as it is out of action.
            if craft.is_taken || craft.is_out && ship.is_object() {
                return false;
            }
            let is_away = is_far(self, *home, craft);
            if craft.flees && is_away && !craft.is_bound {
                self.take_ship(*home, id);
                return false;
            }
            ship.craft = Some((id, *home));
            ship.hull = if craft.is_out { 0 } else { craft.hull };
            ship.has_given_up = craft.has_given_up;
            if !craft.is_bound {
                ship.docked_at = None;
            }
            is_near |= !is_away;
            is_held |= craft.is_bound;
            true
        });
        if !is_near && !is_held {
            for ship in &mut ships {
                let Some((id, cell)) = ship.craft.take() else {
                    continue;
                };
                if let (Some((_, craft)), Some(frame), Some((_, middle))) =
                    (seen.get(&id), self.frames().get(&cell), self.zone_at(cell))
                {
                    let at = crate::universe_space::place(frame, craft.at);
                    ship.at = std::array::from_fn(|axis| at[axis] - middle[axis]);
                    ship.rot = frame.rot.after(craft.rot);
                }
                self.take_ship(cell, id);
            }
            if was_real {
                // Who fought until now goes on with it.
                scene.looks_ms = Some(now_ms);
            }
        }
        scene.ships = ships;
    }

    /// Makes the ships of a scene real when one of `watchers`, who are at its place, is near
    /// to one of them. `real` has the cell of each ship of all scenes that is real already.
    fn show(
        &mut self,
        scene: &mut Scene,
        (skies, now_ms): (Skies<'_>, u64),
        (watchers, real): (&[Watcher], &[CellId]),
    ) {
        let rules = self.rules();
        let most = rules.space.traffic.most as usize;
        let is_due = |ship: &Ship| ship.craft.is_none() && ship.from_ms <= now_ms;
        let there = scene.ships.iter().find_map(|ship| ship.craft);
        let there = there.and_then(|(_, cell)| {
            let own = watchers.iter().find(|watcher| watcher.cell == cell);
            Some((cell, own?.middle))
        });
        let nearest = |scene: &Scene| {
            let ways = watchers.iter().flat_map(|watcher| {
                let ships = scene.ships.iter().filter(|ship| is_due(ship));
                ships.filter_map(|ship| {
                    let at = std::array::from_fn(|axis| watcher.middle[axis] + ship.at[axis]);
                    let far = between(watcher.at, at);
                    let near_m = watcher.range_m(signature_of(skies, ship.ship), &rules)[0];
                    let is_near = far <= f64::from(near_m);
                    is_near.then_some((far, watcher.cell, watcher.middle))
                })
            });
            let nearest = ways.reduce(|a, b| if b.0 < a.0 { b } else { a });
            nearest.map(|(_, cell, middle)| (cell, middle))
        };
        if there.is_none() && scene.fight.is_some() && nearest(scene).is_some() {
            // The player comes in the middle of a fight, or a moment after somebody got away.
            scene.settle(skies, now_ms);
            scene.looks_ms = Some(now_ms);
        }
        let Some((cell, middle)) = there.or_else(|| nearest(scene)) else {
            return;
        };
        let scenes = real.iter().filter(|own| **own == cell);
        let mut count = self.guests_in(cell) + scenes.count();
        let mut new = Vec::new();
        for nth in 0..scene.ships.len() {
            let ship = scene.ships[nth];
            if !is_due(&ship) {
                continue;
            }
            if count >= most && !ship.is_object() {
                continue;
            }
            let leader = scene.ships.iter().find_map(|other| {
                let is_mate = other.group == ship.group && other.flies();
                other.craft.filter(|_| is_mate).map(|(id, _)| id)
            });
            let at = std::array::from_fn(|axis| middle[axis] + ship.at[axis]);
            let Some((pos, turn)) = self.place_in_cell(cell, at) else {
                continue;
            };
            let pilot = CraftPilot {
                party: ship.party,
                wing: leader.map(|leader| Wing {
                    leader,
                    slot: ship.nth,
                    formation: ship.formation,
                }),
                choice: match ship.has_given_up {
                    true => Choice::Surrender,
                    false => Choice::Fight,
                },
                cargo: Cargo::None,
                ..CraftPilot::new(ship.pilot, ship.faction)
            };
            let coming = Coming {
                ship: ship.ship,
                body: RigidState::at(pos, turn.after(ship.rot)),
                hull: ship.hull,
                pilot: ship.has_crew().then_some(pilot),
            };
            if let Some(id) = self.put_ship(cell, &coming) {
                scene.ships[nth].craft = Some((id, cell));
                new.push(nth);
                count += usize::from(!ship.is_object());
            }
        }
        for nth in &new {
            let ship = scene.ships[*nth];
            let (Some(group), Some((id, _)), true) = (ship.docked_at, ship.craft, ship.flies())
            else {
                continue;
            };
            let carriers: Vec<SimId> = (scene.ships.iter())
                .filter(|other| other.group == group && other.hull > 0)
                .filter_map(|other| other.craft.map(|(id, _)| id))
                .collect();
            if let Some(cell) = self.cell_mut(cell) {
                craft_docks::berth(&mut cell.sim_mut().world, &[id], &carriers);
            }
        }
        for nth in new {
            let ship = scene.ships[nth];
            let (Some(group), Some((id, _)), true) = (ship.attacks, ship.craft, ship.flies())
            else {
                continue;
            };
            let them: Vec<SimId> = (scene.ships.iter())
                .filter(|other| other.group == group && other.flies())
                .filter_map(|other| other.craft.map(|(id, _)| id))
                .collect();
            if let (false, Some(cell)) = (them.is_empty(), self.cell_mut(cell)) {
                let target = them[usize::from(ship.nth) % them.len()];
                craft_fleets::aim(&mut cell.sim_mut().world, id, target);
            }
        }
    }
}
