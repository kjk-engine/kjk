//! Fights between two groups of ships with AI pilots, from the start to the end.
//!
//! No player and no game is there. The fights show how strong ships and pilots are, and what
//! the quick calculation of fights that no player sees has to come to
//! (`vehicle_api::skirmish`).

use std::sync::Arc;

use collision::BoxWorld;
use sim_core::math::dot;
use sim_core::universe::GravityField;
use sim_core::{CraftPos, InternId, Medium, PartInstanceId, SimId};
use sim_world::craft::{
    Cargo, CellPhysics, Choice, CraftHitLog, CraftPilot, CraftState, RigidState, Wing,
};
use vehicle_api::{VehicleCatalog, turned};

use crate::combat::sheet::factions;
use crate::input::TickInput;
use crate::motion::AnimTable;
use crate::world::{Level, SimWorld, StepReason, WorldConfig, craft_fleets};

/// The length of a tick, as in the game.
const TICK_MS: u32 = 8;

/// The fight is looked at once in so many ticks, which is a quarter of a second.
const LOOK_TICKS: u64 = 31;

/// How far apart the leaders of the two groups start, in metres.
pub const APART_M: f32 = 3_000.0;

/// How fast both groups fly at the start, in metres per second.
const START_M_S: f32 = 100.0;

/// A ship that flees has got away when every enemy is farther away than this, in metres.
pub const GONE_M: f32 = 10_000.0;

/// The ships of one side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Group {
    /// A vehicle or a loadout.
    pub ship: InternId,
    pub pilot: InternId,
    pub count: u8,
    pub cargo: Cargo,
}

/// What became of a ship.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Fate {
    #[default]
    Fights,
    /// It is out of action.
    Down,
    Fled,
    Surrendered,
}

/// A ship at the end of a fight.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ShipEnd {
    pub fate: Fate,
    /// The share of the hull that it has left.
    pub hull: f32,
    /// How long it took part, in seconds.
    pub until_s: f32,
    /// It has thrown its cargo away.
    pub has_dropped: bool,
    pub has_called: bool,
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
    /// Whether a pilot attacked the ship that fired.
    pub is_hunted: bool,
}

/// How a fight went.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Course {
    /// The side that still has ships in the fight when the other one has none.
    pub won: Option<usize>,
    pub seconds: f32,
    pub ships: [Vec<ShipEnd>; 2],
    pub strikes: Vec<Strike>,
    /// For how many seconds the ships of each side attacked somebody, all together: while
    /// nobody attacked them, and while somebody did.
    pub attacks_s: [[f32; 2]; 2],
}

struct Ship {
    id: SimId,
    points: i32,
    end: ShipEnd,
}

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
            end: ShipEnd {
                hull: 1.0,
                ..ShipEnd::default()
            },
        });
    }
    Ok(ships)
}

/// Lets two groups fight in open space for `most_s` seconds at most. Another `seed` gives
/// another course of the fight.
pub fn run(
    catalog: &Arc<VehicleCatalog>,
    groups: &[Group; 2],
    seed: u64,
    most_s: u32,
) -> Result<Course, String> {
    let anims = Arc::new(AnimTable::stand_in());
    let level = Level::new("fight", Arc::new(BoxWorld::new()), anims)
        .with_stage_plugins(Vec::new())
        .with_vehicles(Arc::clone(catalog));
    let config = WorldConfig {
        seed,
        ..WorldConfig::one_seat()
    };
    let mut world = SimWorld::new(config, level).map_err(|error| error.to_string())?;
    world.world.insert_resource(CellPhysics {
        gravity: GravityField::ZeroG,
        medium: Medium::Vacuum,
    });
    world.world.insert_resource(CraftHitLog::default());
    let mut sides = [
        enter(&mut world, catalog, &groups[0], 0)?,
        enter(&mut world, catalog, &groups[1], 1)?,
    ];
    let mut course = Course::default();
    let mut hunted: Vec<SimId> = Vec::new();
    let nobody = TickInput::default();
    let look_s = LOOK_TICKS as f32 * TICK_MS as f32 / 1_000.0;
    for tick in 1..=u64::from(most_s) * 1_000 / u64::from(TICK_MS) {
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
            course.strikes.push(Strike {
                at_ms,
                from,
                to,
                shield: vehicle.side_of(hit.at),
                damage: catalog
                    .shot(hit.shot.kind)
                    .map_or(0, |shot| shot.record.damage),
                is_hunted: hunted.contains(&hit.shot.shooter),
            });
        }
        if tick % LOOK_TICKS != 0 {
            continue;
        }
        course.seconds = at_ms as f32 / 1_000.0;
        let seen = look(&mut world, &sides);
        hunted = (seen.iter().flatten().flatten())
            .filter_map(|craft| craft.pilot?.target)
            .collect();
        let mut gone = Vec::new();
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
                end.has_dropped |= pilot.cargo == Cargo::Dropped;
                end.has_called |= pilot.has_called;
                if vehicle.is_disabled(Some(systems)) {
                    end.fate = Fate::Down;
                    continue;
                }
                match pilot.choice {
                    Choice::Surrender => end.fate = Fate::Surrendered,
                    Choice::Flee | Choice::DropCargo if is_clear(craft, &seen[1 - side]) => {
                        end.fate = Fate::Fled;
                        gone.push(ship.id);
                    }
                    _ => {}
                }
                if pilot.target.is_some() {
                    course.attacks_s[side][usize::from(hunted.contains(&ship.id))] += look_s;
                }
            }
        }
        for id in gone {
            craft_fleets::take(&mut world.world, id);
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
