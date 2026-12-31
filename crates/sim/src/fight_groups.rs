//! Fights between two groups of ships with AI pilots, from the start to the end.
//!
//! No player and no game is there. The fights show how strong ships and pilots are, and what
//! the quick calculation of fights that no player sees has to come to
//! (`vehicle_api::skirmish`).

use std::collections::BTreeMap;
use std::sync::Arc;

use collision::BoxWorld;
use sim_core::math::dot;
use sim_core::universe::GravityField;
use sim_core::{CraftPos, InternId, Medium, PartInstanceId, SimId};
use sim_world::craft::{
    Cargo, CellPhysics, Choice, CraftHitLog, CraftPilot, CraftState, RigidState, Wing,
};
use vehicle_api::skirmish::{APART_M, ATTACKS, BACK_S, GONE_M};
pub use vehicle_api::skirmish::{Attack, Fate, ShipEnd};
use vehicle_api::{Detail, VehicleCatalog, turned};

use crate::combat::sheet::factions;
use crate::input::TickInput;
use crate::motion::AnimTable;
use crate::world::{Level, SimWorld, StepReason, WorldConfig, craft_fleets};

/// The length of a tick, as in the game.
const TICK_MS: u32 = 8;

/// The fight is looked at once in so many ticks.
const LOOK_TICKS: u64 = rules::space::skirmish::LOOK_TICKS;

/// A ship that hits after this moment has turned around and come back.
const BACK_MS: u64 = BACK_S as u64 * 1_000;

/// How fast both groups fly at the start, in metres per second.
const START_M_S: f32 = rules::space::skirmish::START_M_S;

/// The ships of one side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Group {
    /// A vehicle or a loadout.
    pub ship: InternId,
    pub pilot: InternId,
    pub count: u8,
    pub cargo: Cargo,
}

/// How a fight is run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Terms {
    /// Another seed gives another course of the fight.
    pub seed: u64,
    /// A fight that is not over after so many seconds has no winner.
    pub most_s: u32,
    /// How closely all of the ships are simulated.
    pub detail: Detail,
}

/// A hit on a ship.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Strike {
    pub at_ms: u64,
    /// The side of the ship that fired, and its place in the group.
    pub from: (usize, usize),
    pub to: (usize, usize),
    /// The shield that was hit (`VehicleDef::side_of`).
    pub shield: usize,
    pub damage: u16,
    pub attack: Attack,
}

/// A ship picks another target, or none any longer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Aim {
    pub at_ms: u64,
    /// The side of the ship, and its place in the group.
    pub from: (usize, usize),
    pub to: Option<(usize, usize)>,
}

/// Whom the ships of a fight attack, and which of them flee.
#[derive(Debug, Default)]
struct Standing {
    /// The target of each ship, and when it began to attack it, in milliseconds.
    targets: BTreeMap<SimId, (SimId, u64)>,
    fleeing: Vec<SimId>,
}

impl Standing {
    fn of(
        crafts: &[Vec<Option<CraftState>>; 2],
        sides: &[Vec<Ship>; 2],
        before: &Self,
        at_ms: u64,
    ) -> Self {
        let mut own = Self::default();
        let all = sides.iter().flatten().zip(crafts.iter().flatten());
        for (ship, craft) in all {
            let Some(pilot) = craft.as_ref().and_then(|craft| craft.pilot) else {
                continue;
            };
            if let Some(target) = pilot.target {
                let known = before.targets.get(&ship.id);
                let began = known.filter(|(old, _)| *old == target);
                let began_ms = began.map_or(at_ms, |(_, began_ms)| *began_ms);
                own.targets.insert(ship.id, (target, began_ms));
            }
            if matches!(pilot.choice, Choice::Flee | Choice::DropCargo) {
                own.fleeing.push(ship.id);
            }
        }
        own
    }

    /// How the attack of `own` on `target` stands at `at_ms`.
    fn attack(&self, own: SimId, target: SimId, at_ms: u64) -> Attack {
        let aims = self.targets.get(&own);
        if aims.is_some_and(|(aim, _)| *aim != target) {
            return Attack::Beside;
        }
        if self.fleeing.contains(&target) {
            return Attack::Chase;
        }
        let ago = |from: SimId, on: SimId| {
            let known = self.targets.get(&from).filter(|(to, _)| *to == on);
            known.map(|(_, began_ms)| at_ms - began_ms)
        };
        if let Some(back_ms) = ago(target, own) {
            return Attack::mutual(ago(own, target).unwrap_or(0), back_ms);
        }
        let other = self.targets.get(&target).map(|(other, _)| *other);
        match other.is_some_and(|other| ago(other, target).is_some()) {
            true => Attack::Busy,
            false => Attack::Open,
        }
    }
}

/// How a fight went.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Course {
    /// The side that still has ships in the fight when the other one has none.
    pub won: Option<usize>,
    pub seconds: f32,
    pub ships: [Vec<ShipEnd>; 2],
    pub strikes: Vec<Strike>,
    pub aims: Vec<Aim>,
    /// For how many seconds the ships of each side attacked somebody, all together, for each
    /// [`Attack`]. The seconds of a ship count from its first hit after [`BACK_S`] on.
    pub attacks_s: [[f32; ATTACKS]; 2],
}

struct Ship {
    id: SimId,
    points: i32,
    /// It flees, or it fled when it saw an enemy for the last time.
    flees: bool,
    /// It has turned around after the pass at the start and hit somebody.
    is_back: bool,
    /// The fight has gone on without it since this moment, in seconds.
    alone_s: f32,
    end: ShipEnd,
}

/// A ship that flees has also got away when it and its enemies have not seen each other for so
/// many seconds.
const UNSEEN_S: f32 = rules::space::skirmish::UNSEEN_S;

/// The ships of `group` on the side `side`, with the leader first.
fn enter(
    world: &mut SimWorld,
    catalog: &VehicleCatalog,
    group: &Group,
    side: usize,
) -> Result<Vec<Ship>, String> {
    let way = if side == 0 { -1.0 } else { 1.0 };
    let at = CraftPos::from_metres([f64::from(way * APART_M / 2.0), 0.0, 0.0]);
    let front = RigidState {
        vel: [-way * START_M_S, 0.0, 0.0],
        ..RigidState::at(
            at.ok_or("the place is out of reach")?,
            turned([90.0 + 90.0 * way, 0.0, 0.0]),
        )
    };
    let formation = InternId::of("kjk.vehicles:formation/arrowhead");
    let places = catalog.formation(formation).ok_or("no formation")?;
    let fitted = catalog.named(group.ship).ok_or("there is no such ship")?;
    let mut ships: Vec<Ship> = Vec::new();
    for slot in 0..group.count {
        let place = places.place(slot, &front).filter(|_| slot > 0);
        let body = place.map_or(front, |place| RigidState {
            vel: place.vel,
            ..RigidState::at(place.at, place.rot)
        });
        let new = PartInstanceId::default;
        let mut craft = catalog.craft_with(fitted, body, Medium::Vacuum, new);
        craft.pilot = Some(CraftPilot {
            wing: ships.first().map(|leader| Wing {
                leader: leader.id,
                slot,
                formation,
            }),
            party: side == 0,
            cargo: group.cargo,
            ..CraftPilot::new(group.pilot, factions::HOSTILE_1)
        });
        let id = world.spawn_craft(&craft).ok_or("no number is left")?;
        ships.push(Ship {
            id,
            points: fitted.0.record.hull_points,
            flees: false,
            is_back: false,
            alone_s: 0.0,
            end: ShipEnd {
                hull: 1.0,
                ..ShipEnd::default()
            },
        });
    }
    Ok(ships)
}

/// Lets two groups fight in open space.
pub fn run(
    catalog: &Arc<VehicleCatalog>,
    groups: &[Group; 2],
    terms: Terms,
) -> Result<Course, String> {
    let anims = Arc::new(AnimTable::stand_in());
    let level = Level::new("fight", Arc::new(BoxWorld::new()), anims)
        .with_stage_plugins(Vec::new())
        .with_vehicles(Arc::clone(catalog));
    let config = WorldConfig {
        seed: terms.seed,
        ..WorldConfig::one_seat()
    };
    let mut world = SimWorld::new(config, level).map_err(|error| error.to_string())?;
    world.world.insert_resource(CellPhysics {
        gravity: GravityField::ZeroG,
        medium: Medium::Vacuum,
        forces: None,
        slows_people: false,
    });
    world.world.insert_resource(CraftHitLog::default());
    if terms.detail == Detail::Simple {
        // No player is there, so nobody has full detail.
        let mut rules = world.rules().clone();
        rules.vehicles.detail.crafts = 0;
        world.set_rules(Arc::new(rules));
    }
    let mut sides = [
        enter(&mut world, catalog, &groups[0], 0)?,
        enter(&mut world, catalog, &groups[1], 1)?,
    ];
    let mut course = Course::default();
    let mut standing = Standing::default();
    let nobody = TickInput::default();
    let look_s = LOOK_TICKS as f32 * TICK_MS as f32 / 1_000.0;
    for tick in 1..=u64::from(terms.most_s) * 1_000 / u64::from(TICK_MS) {
        world.advance_only(tick, &nobody, TICK_MS, StepReason::Authority);
        let at_ms = tick * u64::from(TICK_MS);
        let hits = std::mem::take(&mut world.world.resource_mut::<CraftHitLog>().0);
        for hit in hits {
            let find = |id: SimId| {
                (sides.iter().enumerate()).find_map(|(side, ships)| {
                    Some((side, ships.iter().position(|ship| ship.id == id)?))
                })
            };
            let (Some(from), Some(to)) = (find(hit.shot.shooter), find(hit.craft)) else {
                continue;
            };
            let Some((vehicle, _)) = catalog.named(groups[to.0].ship) else {
                continue;
            };
            sides[from.0][from.1].is_back |= at_ms > BACK_MS;
            course.strikes.push(Strike {
                at_ms,
                from,
                to,
                shield: vehicle.side_of(hit.at),
                damage: catalog.shot(hit.shot.kind).map_or(0, |shot| {
                    (shot.record.damage).saturating_mul(u16::from(hit.shot.count))
                }),
                attack: standing.attack(hit.shot.shooter, hit.craft, at_ms),
            });
        }
        if tick % LOOK_TICKS != 0 {
            continue;
        }
        course.seconds = at_ms as f32 / 1_000.0;
        let seen = look(&mut world, &sides);
        let now = Standing::of(&seen, &sides, &standing, at_ms);
        let before = std::mem::replace(&mut standing, now);
        for (side, ships) in sides.iter().enumerate() {
            for (nth, ship) in ships.iter().enumerate() {
                let target = standing.targets.get(&ship.id).map(|(target, _)| *target);
                if target == before.targets.get(&ship.id).map(|(target, _)| *target) {
                    continue;
                }
                let nth_foe = |id: SimId| sides[1 - side].iter().position(|foe| foe.id == id);
                course.aims.push(Aim {
                    at_ms,
                    from: (side, nth),
                    to: target.and_then(nth_foe).map(|foe| (1 - side, foe)),
                });
            }
        }
        // The sides whose enemies threw cargo away just now.
        let mut takes = [false; 2];
        let mut gone = Vec::new();
        let left = [0, 1].map(|side: usize| {
            let there = sides[side].iter();
            there.filter(|ship| ship.end.fate == Fate::Fights).count()
        });
        for side in [0, 1] {
            for nth in 0..sides[side].len() {
                let ship = &mut sides[side][nth];
                if ship.end.fate != Fate::Fights {
                    continue;
                }
                let craft = seen[side][nth].as_ref().ok_or("a ship is gone")?;
                let systems = craft.systems.as_ref().ok_or("the ship has no systems")?;
                let pilot = craft.pilot.ok_or("the ship has no pilot")?;
                let vehicle = (craft.body.and_then(|body| catalog.vehicle(body.class)))
                    .ok_or("there is no such ship")?;
                let end = &mut ship.end;
                end.hull = systems.hull.max(0) as f32 / ship.points.max(1) as f32;
                end.until_s = course.seconds;
                if pilot.cargo == Cargo::Dropped && !end.has_dropped {
                    (end.has_dropped, takes[1 - side]) = (true, true);
                }
                end.has_called |= pilot.has_called;
                if vehicle.is_disabled(Some(systems)) {
                    end.fate = Fate::Down;
                    continue;
                }
                let is_attacked = standing.targets.values().any(|(on, _)| *on == ship.id);
                if pilot.target.is_some() || is_attacked {
                    ship.alone_s = course.seconds;
                }
                match pilot.choice {
                    Choice::Surrender => end.fate = Fate::Surrendered,
                    Choice::Flee | Choice::DropCargo => ship.flees = true,
                    _ if pilot.target.is_some() => ship.flees = false,
                    _ => {}
                }
                let is_unseen = course.seconds - ship.alone_s > UNSEEN_S;
                if end.fate == Fate::Fights
                    && ship.flees
                    && (is_unseen || is_clear(craft, &seen[1 - side]))
                {
                    end.fate = Fate::Fled;
                    gone.push(ship.id);
                }
                if let Some(target) = pilot.target.filter(|_| ship.is_back) {
                    let attack = standing.attack(ship.id, target, at_ms);
                    course.attacks_s[side][attack as usize] += look_s;
                    if left[1 - side] > 1 {
                        course.attacks_s[side][Attack::Beside as usize] += look_s;
                    }
                }
            }
        }
        for id in gone {
            craft_fleets::take(&mut world.world, id);
        }
        // Whoever threw cargo away loses it to the other side, as in the traffic of a galaxy.
        for (ships, _) in sides.iter().zip(takes).filter(|(_, takes)| *takes) {
            for ship in ships.iter().filter(|ship| ship.end.fate == Fate::Fights) {
                craft_fleets::load(&mut world.world, ship.id, Cargo::Loot);
            }
        }
        let there = [0, 1]
            .map(|side: usize| (sides[side].iter()).any(|ship| ship.end.fate == Fate::Fights));
        if there != [true, true] {
            course.won = there.iter().position(|is_there| *is_there);
            break;
        }
    }
    course.ships = sides.map(|ships| ships.into_iter().map(|ship| ship.end).collect());
    Ok(course)
}

/// What both sides look like now. A ship that has fled is not there any longer.
fn look(world: &mut SimWorld, sides: &[Vec<Ship>; 2]) -> [Vec<Option<CraftState>>; 2] {
    [0, 1].map(|side: usize| {
        (sides[side].iter())
            .map(|ship| match ship.end.fate {
                Fate::Fled => None,
                _ => world.craft(ship.id),
            })
            .collect()
    })
}

/// Whether every one of `enemies` is so far from `craft` that it has got away.
fn is_clear(craft: &CraftState, enemies: &[Option<CraftState>]) -> bool {
    let place = |craft: &CraftState| craft.body.map(|craft| craft.body.pos);
    let Some(own) = place(craft) else {
        return false;
    };
    enemies.iter().flatten().filter_map(place).all(|other| {
        let way = own.minus(other);
        dot(way, way) > GONE_M * GONE_M
    })
}
