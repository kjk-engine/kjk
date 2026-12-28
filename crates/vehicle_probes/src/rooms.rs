//! Checks of the rooms that the universe makes inside of ships while they fly
//! (`sim::universe_insides`).
//!
//! Three players fly in two couriers. The two in the first ship leave their seats, although
//! nobody made a cell for the inside of this ship. They walk about in the room that the
//! record of the courier describes, see the other ship, and sit down again. The game is saved
//! and loaded while they stand in the room.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use collision::BoxWorld;
use net::session::cells_msg::CellPlace;
use net::session::server::CellAbout;
use sim::action::{Action, HelmOrder};
use sim::interest::AddedInterest;
use sim::probe::{Checks, check};
use sim::{
    Command, Level, PortalWaits, Seat, StepReason, TickInput, Universe, UniverseHead,
    UniverseLoadPolicy, is_inside,
};
use sim_core::universe::{CellFrame, CellKind, FrameMotion, GravityField};
use sim_core::{CellId, InternId, Medium, SimId};
use sim_world::craft::vehicle_buttons;
use universe_host::host::{CellChange, Cells, Used};
use universe_host::probes::rig::{Begun, Rig};

use crate::crew::{Crew, Doing, Goal, PILOT, StandUp, WALKER, Walk, craft_in, line, to};
use crate::docks::{FLOOR_M, level_of};
use crate::guns::put_as;
use crate::squadron::board;
use crate::{
    CELL as SPACE, COURIER, Drive, TICK_MS, TICKS_A_SECOND, holding, length, soles, vehicles,
};

const PLAYERS: usize = 3;
/// The player who flies the second ship.
const OTHER: usize = 2;

/// The most cells of the game.
const MOST_CELLS: u8 = 8;

/// The way of the second player: past the reactor to the shield generator and back to the
/// seats.
const TO_THE_REAR: [[f32; 2]; 2] = [[0.0, 1.6], [-3.6, 1.6]];
const TO_THE_SEATS: [[f32; 2]; 2] = [[0.0, 1.6], [5.4, -0.6]];

/// A game that only knows the cell in open space. The universe makes all others.
struct OnlySpace;

impl Cells for OnlySpace {
    fn about(&mut self, cell: CellId) -> Option<CellAbout> {
        (cell == SPACE).then_some(CellAbout {
            place: CellPlace::Space { like: None },
            level: None,
        })
    }

    fn choose(
        &mut self,
        _: u64,
        used: &BTreeMap<CellId, Used>,
        active: &BTreeSet<CellId>,
    ) -> Vec<CellChange> {
        // The host does not ask about cells that it does not have to run.
        debug_assert!(used.is_empty() && active.is_empty(), "{used:?} {active:?}");
        Vec::new()
    }

    fn failed(&mut self, _: CellId, _: &str) {}
}

fn empty_space() -> Result<Level, String> {
    let catalog = Arc::new(vehicles()?);
    Ok(level_of("void", BoxWorld::new(), &catalog))
}

/// A universe with `seats` players in `space` and at most `most` active cells.
fn drive_in(space: &Level, most: u8, seats: u8) -> Result<Drive, String> {
    let mut frame = CellFrame::root(SPACE).of_kind(CellKind::Space);
    (frame.gravity, frame.medium) = (GravityField::ZeroG, Medium::Vacuum);
    Drive::among_cells(most, space.clone(), frame, seats)
}

/// Two players in one courier and a third one in another courier, all in their seats.
fn gather() -> Result<(Crew, SimId), String> {
    let space = empty_space()?;
    let mut drive = drive_in(&space, MOST_CELLS, PLAYERS as u8)?;
    let other = board(&mut drive, Seat(OTHER as u8), 180.0)?;
    let from = soles(&drive.character()?);
    let at = [from[0] - 6.5, from[1] - 0.6, from[2] + 0.4];
    let ship = put_as(&mut drive, COURIER, at, (0.0, [0.0; 3]), |_| {})?;
    drive.craft = ship;
    let mut input = TickInput::default();
    for nth in [PILOT, WALKER] {
        let sit = Action::EnterSeat {
            vehicle: ship,
            seat: nth as u8,
        };
        input.act(Seat(nth as u8), sit);
    }
    drive.tick(&input);
    drive.universe.set_space_lives(true);
    drive.universe.set_portals_wait(true);
    let levels: BTreeMap<CellId, Level> = [(SPACE, space.clone())].into();
    let mut rig = Rig::begin(Begun {
        seats: PLAYERS as u8,
        link: line(),
        universe: drive.universe,
        levels: levels.clone(),
        cells: Box::new(OnlySpace),
        added: AddedInterest::default(),
    });
    // It checks a session that keeps its one cell.
    rig.mirror = None;
    rig.gather(PLAYERS);
    let catalog = Arc::clone(space.vehicles());
    Ok((Crew::over(rig, catalog, levels, ship), other))
}

/// The room of `ship` that the computer of `player` has.
fn room_of(rig: &Rig, player: usize, ship: SimId) -> Option<CellId> {
    let cells = &rig.guests[player].client.cells.cells;
    let is_room = |frame: &CellFrame| matches!(frame.motion, FrameMotion::Anchored { entity, .. } if entity == ship);
    cells.iter().find_map(|(cell, had)| {
        let newest = had.ring.newest()?;
        is_room(&newest.frame).then_some(*cell)
    })
}

/// What `player` does while the others wait.
fn only(player: usize, doing: Doing) -> [Doing; PLAYERS] {
    let is_done = doing.is_done;
    let mut one = Some(doing);
    std::array::from_fn(|nth| match nth == player {
        true => one.take().unwrap_or_else(Doing::default),
        false => Doing {
            is_done,
            ..Doing::default()
        },
    })
}

fn walks(crew: &mut Crew, what: &str, way: &[[f32; 2]]) -> Result<f64, String> {
    let goals: Vec<Goal> = way.iter().map(|at| to(*at)).collect();
    let mut walk = Walk::of(WALKER, &goals);
    crew.play(what, 40.0, |crew| {
        Ok::<_, String>(only(WALKER, walk.next(crew)))
    })
}

/// The first two players leave their seats. Both are in `room` after that.
fn stand_up(crew: &mut Crew, room: CellId) -> Result<f64, String> {
    let mut each = [PILOT, WALKER].map(|nth| StandUp::into(nth, room));
    crew.play("standing up", 20.0, |crew| {
        let mut doing: [Doing; PLAYERS] = std::array::from_fn(|_| Doing::done());
        for (doing, one) in doing.iter_mut().zip(&mut each) {
            *doing = one.next(crew);
        }
        Ok::<_, String>(doing)
    })
}

/// The first two players sit down in the seats that they had.
fn sit_down(crew: &mut Crew) -> Result<f64, String> {
    let ship = crew.ship;
    let mut frame = 0_u32;
    crew.play("sitting down", 20.0, |crew| {
        frame += 1;
        let doing: [Doing; PLAYERS] = std::array::from_fn(|nth| {
            let sits = nth == OTHER || crew.own(nth).is_some_and(|own| own.cell == SPACE);
            let sit = Action::EnterSeat {
                vehicle: ship,
                seat: nth as u8,
            };
            Doing {
                asks: (!sits && frame % 250 == 1).then_some(sit),
                is_done: sits,
                ..Doing::default()
            }
        });
        Ok::<_, String>(doing)
    })
}

/// The game is saved while two players are in `room`. It goes on in the same way after it was
/// loaded, and one of the two walks about in it.
fn saves(crew: &mut Crew, room: CellId) -> Result<(), String> {
    let load = |bytes: &[u8]| {
        let head = UniverseHead::decode(bytes).map_err(|error| error.to_string())?;
        let space = empty_space()?;
        let level = |_| space.clone();
        let loaded = Universe::from_head(&head, level, UniverseLoadPolicy::default());
        let universe = loaded.map_err(|error| error.to_string())?.universe;
        Ok::<_, String>((universe, head.tick))
    };
    // A loaded game does not know which cells the players' computers have, so it does not wait
    // at doorways before a host tells it to.
    let bytes = crew.rig.change(|universe| {
        let mut head = universe.to_head();
        head.waits = PortalWaits::default();
        head.encode()
    });
    let (mut one, mut tick) = load(&bytes)?;
    if one.to_head().encode() != bytes {
        return Err("a loaded game is not the same as the saved one".to_string());
    }
    let mut input = TickInput::default();
    let ahead = Command {
        forward: 127,
        ..Command::default()
    };
    input.insert(Seat(WALKER as u8), ahead);
    let mut walks = |games: &mut [&mut Universe], seconds: u64| {
        for _ in 0..seconds * TICKS_A_SECOND {
            tick += 1;
            let steps = (games.iter_mut())
                .map(|game| game.step(tick, &input, TICK_MS, StepReason::Authority));
            let hashes: Vec<_> = steps.map(|step| step.universe_hash()).collect();
            if hashes.iter().any(|hash| *hash != hashes[0]) {
                return Err(format!("the loaded game differs in tick {tick}"));
            }
        }
        Ok(())
    };
    walks(&mut [&mut one], 1)?;
    let (mut other, _) = load(&one.to_head().encode())?;
    walks(&mut [&mut one, &mut other], 5)?;
    let is_there = |nth: usize| other.seat_cell(Seat(nth as u8)) == Some(room);
    if !other.rooms().contains_key(&room) || ![PILOT, WALKER].into_iter().all(is_there) {
        return Err("the players of the loaded game are not in the room".to_string());
    }
    Ok(())
}

/// Two players walk about in a ship that nobody made an inside for.
fn plays() -> Result<String, String> {
    let (mut crew, other) = gather()?;
    let ship = crew.ship;
    let mut wrong: Vec<String> = Vec::new();
    let mut expect = |what: &str, is_so: bool| {
        if !is_so {
            wrong.push(what.to_string());
        }
    };
    // The ship flies on by itself while nobody sits in it.
    let mut order = Some(Action::OrderHelm(HelmOrder::Course { speed: 200 }));
    crew.play("the order to fly on", 1.0, |_| {
        let doing = Doing {
            is_done: order.is_none(),
            asks: order.take(),
            ..Doing::default()
        };
        Ok::<_, String>(only(PILOT, doing))
    })?;
    let has_both = |rig: &Rig| {
        let own = [PILOT, WALKER].iter().all(|nth| {
            let room = room_of(rig, *nth, ship);
            room.is_some_and(|room| rig.is_live(*nth as u8, room))
        });
        own && room_of(rig, OTHER, other).is_some()
    };
    let made_s = crew.rig.wait_for("each ship has a room", has_both);
    let room = room_of(&crew.rig, PILOT, ship).ok_or("the ship has no room")?;
    // The host sends differences to a keyframe before the players' computers have it.
    crew.rig.run(1.0);
    for guest in &mut crew.rig.guests {
        guest.client.cells.errors.remove("no baseline");
    }
    let up_s = stand_up(&mut crew, room)?;
    let place = |crew: &Crew| crew.own(WALKER).map(|own| own.at);
    walks(&mut crew, "the way to the rear", &TO_THE_REAR)?;
    let there = place(&crew).ok_or("the second player is gone")?;
    expect(
        "the second player stands on the floor",
        (there[2] - FLOOR_M).abs() < 0.03,
    );
    let sees = |crew: &Crew, id: SimId| {
        let space = crew.sees(WALKER, SPACE);
        space.is_some_and(|space| craft_in(space, id).is_some())
    };
    expect(
        "the second player sees the other ship from the room",
        sees(&crew, other) && sees(&crew, ship),
    );
    let speed = |crew: &Crew| {
        let world = crew.rig.world(SPACE);
        let body = world.and_then(|world| craft_in(world, ship)?.body);
        body.map_or(0.0, |body| length(body.body.vel))
    };
    let fast = speed(&crew);
    expect("the ship flies on alone", fast > 50.0);

    saves(&mut crew, room)?;

    // The left wall is 2.6 m from the middle of the ship, and the window in it holds too.
    let mut walk = Walk::of(WALKER, &[to([0.7, 5.0])]);
    let into_the_window = crew.play("the way through a window", 6.0, |crew| {
        Ok::<_, String>(only(WALKER, walk.next(crew)))
    });
    let at_window = place(&crew).ok_or("the second player fell out of the ship")?;
    expect(
        "nobody gets through a window",
        into_the_window.is_err() && at_window[1] < 2.6 && at_window[1] > 1.5,
    );
    walks(&mut crew, "the way to the seats", &TO_THE_SEATS)?;
    let down_s = sit_down(&mut crew)?;

    // The room is not in use now, but its players are still aboard.
    crew.rig.run(3.0);
    expect(
        "the room is still there for two players in their seats",
        crew.rig.host.active().contains(&room),
    );
    let judged = crew.rig.judge();
    if !judged.is_right() {
        wrong.extend(judged.faults);
        wrong.extend(judged.differ);
    }
    check(
        wrong.is_empty(),
        format!(
            "Each ship had a room after {made_s:.1} s. Two players stood up in {up_s:.1} s while the ship flew at {fast:.0} m/s, and they sat down again in {down_s:.1} s. Wrong: {wrong:?}"
        ),
    )
}

/// The rooms of `universe`, and how many cells are active.
fn count(universe: &Universe) -> (usize, usize) {
    (universe.rooms().len(), universe.active_cell_ids().len())
}

fn ships_with_rooms(universe: &Universe) -> BTreeSet<SimId> {
    let rooms = universe.rooms();
    let motions = rooms.keys().map(|room| universe.frames()[room].motion);
    let ship = |motion| match motion {
        FrameMotion::Anchored { entity, .. } => Some(entity),
        FrameMotion::Fixed => None,
    };
    motions.filter_map(ship).collect()
}

/// Every player has a ship, but only some of the ships can have a room, because the other
/// cells of a game need places too. A room ends when no player is aboard of its ship.
fn shares_the_cells() -> Result<String, String> {
    const SHIPS: u8 = 4;
    let mut drive = drive_in(&empty_space()?, 6, SHIPS)?;
    let mut ships = Vec::new();
    for seat in 0..SHIPS {
        ships.push(board(&mut drive, Seat(seat), 90.0 * f32::from(seat))?);
    }
    let before = count(&drive.universe);
    drive.universe.set_space_lives(true);
    let wait = |drive: &mut Drive, seconds: u64| {
        for _ in 0..seconds * TICKS_A_SECOND {
            drive.tick(&TickInput::default());
        }
    };
    wait(&mut drive, 3);
    let flying = count(&drive.universe);
    let names: BTreeSet<String> = (drive.universe.rooms().keys())
        .filter_map(|room| Some(drive.universe.cell(*room)?.sim().level().name().to_string()))
        .collect();
    let of_couriers = drive
        .universe
        .rooms()
        .values()
        .all(|class| *class == InternId::of(COURIER));
    // The players in the ships with rooms leave in escape pods.
    let with_room = ships_with_rooms(&drive.universe);
    let mut leave = TickInput::default();
    for (seat, ship) in (0..).zip(&ships) {
        if with_room.contains(ship) {
            let command = holding(Command::default(), vehicle_buttons::EJECT);
            leave.insert(Seat(seat), command);
        }
    }
    drive.tick(&leave);
    wait(&mut drive, 3);
    let after = ships_with_rooms(&drive.universe);
    let is_new = after.is_disjoint(&with_room) && after.len() == 1;
    let mut strangers = 0;
    for room in drive.universe.rooms().into_keys() {
        let room = drive.universe.cell_mut(room).ok_or("a room is gone")?;
        strangers += room.snapshot().entities.len();
    }
    check(
        before == (0, 1)
            && flying == (3, 4)
            && names.len() == 1
            && names.iter().all(|name| is_inside(name))
            && of_couriers
            && is_new
            && strangers == 0,
        format!(
            "In a game with 6 cells, {} of {SHIPS} ships had a room, and {} cells ran. After their players had left in escape pods, only the last ship had a room: {is_new}. There were {strangers} creatures in it",
            flying.0, flying.1
        ),
    )
}

pub fn probes() -> Checks {
    let mut checks: Checks = vec![
        ("two players walk about in a ship that flies", plays()),
        ("the rooms of ships share the cells", shares_the_cells()),
    ];
    checks.extend(crate::forces::probes());
    checks
}
