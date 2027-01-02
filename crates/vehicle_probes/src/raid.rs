//! The proof of a raid over a bad connection. Two players break into the ship of two others.
//! The crew of the ship leaves it in its escape pods, one from the seat of the pilot and one
//! on foot. The boarders then get back into their own pod and fly away.
//!
//! The players know only what their computers were sent. [`Rig`] compares every snapshot
//! that these rebuild with the host's own world, and it repeats the whole recording.

use std::sync::Arc;

use net::probes::Probes;
use sim::action::Action;
use sim::interest::AddedInterest;
use sim::probe::{Checks, check};
use sim::{Command, Seat, buttons};
use sim_core::SimId;
use sim_world::craft::{AttachSlot, vehicle_buttons};
use universe_host::probes::rig::{Begun, Levels, Rig};

use crate::crew::{Crew, Doing, FRAME_S, NO_STATION, ShipCells, Walk, craft_in, line, to};
use crate::docks::ABOARD;
use crate::forced::{BOARDER, MATE, OWNER, RAIDER, Raid, inside_of};
use crate::{CELL as SPACE, holding};

const PLAYERS: usize = 4;

/// Where the second player of the ship stands: between the two escape pods.
const AT_PODS: [f32; 2] = [6.4, -1.7];

/// Where one of the boarders looks around in the ship.
const LOOKS: [f32; 2] = [-2.0, 0.5];

/// The place in the ship beside the hole that the boarders made.
const AT_HOLE: [f32; 2] = [2.6, -1.6];

/// A player presses a key once in so many frames until it had an effect. The order can get
/// lost on its way.
const AGAIN: u32 = 250;

fn nth(seat: Seat) -> usize {
    usize::from(seat.0)
}

/// The craft and the seat in which the character `who` sits, by the host's world.
fn seat_of(crew: &Crew, who: SimId) -> Option<(SimId, u8)> {
    let own = craft_in(crew.rig.world(SPACE)?, who)?.attached.as_ref()?;
    match own.slot {
        AttachSlot::Seat(seat) => Some((own.parent, seat)),
        _ => None,
    }
}

/// Lets each player press the keys or ask for the action in `wants` until `is_done` says that
/// it had its effect. The answer is how many seconds it took.
fn until(
    crew: &mut Crew,
    what: &str,
    wants: impl Fn(usize) -> (Command, Option<Action>),
    is_done: impl Fn(&Crew, usize) -> bool,
) -> Result<f64, String> {
    let mut frame = 0_u32;
    crew.play(what, 20.0, |crew| {
        let presses = frame.is_multiple_of(AGAIN);
        frame += 1;
        Ok::<[Doing; PLAYERS], String>(std::array::from_fn(|player| {
            let is_done = is_done(crew, player);
            let (command, asks) = match presses && !is_done {
                true => wants(player),
                false => Default::default(),
            };
            Doing {
                command,
                asks,
                is_done,
            }
        }))
    })
}

fn gather() -> Result<(Crew, Begins), String> {
    let raid = Raid::with_mate(AT_PODS)?;
    let (ship, pod, who) = (raid.ship, raid.pod, raid.who);
    let mut universe = raid.drive.universe;
    // From now on nobody goes to a cell that their computer does not have yet.
    universe.set_portals_wait(true);
    let space = raid.drive.level;
    let levels: Levels = [SPACE, ABOARD]
        .map(|cell| (cell, inside_of(cell, &space)))
        .into();
    let mut rig = Rig::begin(Begun {
        seats: PLAYERS as u8,
        link: line(),
        universe,
        cells: ShipCells::new(&levels, ship, NO_STATION),
        levels: levels.clone(),
        added: AddedInterest::default(),
    });
    rig.gather(PLAYERS);
    rig.wait_for("everybody has space", |rig| {
        (0..PLAYERS as u8).all(|seat| rig.is_live(seat, SPACE))
    });
    let catalog = Arc::clone(space.vehicles());
    let crew = Crew::over(rig, catalog, levels, ship);
    Ok((crew, Begins { pod, who }))
}

/// The boarding pod and the characters of the players.
struct Begins {
    pod: SimId,
    who: [SimId; PLAYERS],
}

fn plays() -> Result<String, String> {
    let (mut crew, Begins { pod, who }) = gather()?;
    let ship = crew.ship;
    let mut wrong: Vec<String> = Vec::new();
    let mut expect = |what: &str, is_so: bool| {
        if !is_so {
            wrong.push(what.to_string());
        }
    };
    let key = |button| holding(Command::default(), button);
    let is_joined = |crew: &Crew| {
        let world = crew.rig.world(SPACE);
        let state = world.and_then(|world| craft_in(world, pod)?.attached.as_ref());
        state.is_some_and(|on| on.parent == ship)
    };

    // The boarders dock, break through the hull and get up from their seats.
    let docks = |player| match player == nth(RAIDER) {
        true => (key(vehicle_buttons::DOCK), None),
        false => Default::default(),
    };
    until(&mut crew, "the docking", docks, |crew, _| is_joined(crew))?;
    let is_boarder = |player| player == nth(RAIDER) || player == nth(BOARDER);
    let leaves = |player| match is_boarder(player) {
        true => {
            let buttons = buttons::USE;
            let command = Command {
                buttons,
                ..Command::default()
            };
            (command, None)
        }
        false => Default::default(),
    };
    let is_in = |crew: &Crew, player: usize| {
        !is_boarder(player) || (crew.own(player)).is_some_and(|own| own.cell == ABOARD)
    };
    let in_s = until(&mut crew, "the way in", leaves, is_in)?;
    let mut looks = Walk::of(nth(BOARDER), &[to(LOOKS)]);
    crew.play("the look around", 20.0, |crew| {
        Ok::<[Doing; PLAYERS], String>(std::array::from_fn(|player| match player == nth(BOARDER) {
            true => looks.next(crew),
            false => Doing::done(),
        }))
    })?;

    // The crew of the ship leaves it.
    let ejects = |player| match is_boarder(player) {
        true => Default::default(),
        false => (key(vehicle_buttons::EJECT), None),
    };
    let own_pod = |crew: &Crew, player: usize| {
        let sits = seat_of(crew, who[player]).map(|(craft, _)| craft);
        sits.filter(|craft| ![ship, pod].contains(craft))
    };
    let is_out = |crew: &Crew, player: usize| {
        let knows = crew.own(player).is_some_and(|own| own.cell == SPACE);
        is_boarder(player) || knows && own_pod(crew, player).is_some()
    };
    let out_s = until(&mut crew, "the escape", ejects, is_out)?;
    let pods = [OWNER, MATE].map(|seat| own_pod(&crew, nth(seat)));
    expect("both got into the same pod", pods[0] != pods[1]);

    // The boarders go back to their pod and leave the empty ship.
    let mut returns = Walk::of(nth(BOARDER), &[to(AT_HOLE)]);
    crew.play("the walk back", 20.0, |crew| {
        Ok::<[Doing; PLAYERS], String>(std::array::from_fn(|player| match player == nth(BOARDER) {
            true => returns.next(crew),
            false => Doing::done(),
        }))
    })?;
    let sits = |player: usize| match is_boarder(player) {
        true => {
            let (vehicle, seat) = (pod, player as u8);
            let asks = Action::EnterSeat { vehicle, seat };
            (Command::default(), Some(asks))
        }
        false => Default::default(),
    };
    let is_back =
        |crew: &Crew, player: usize| !is_boarder(player) || seat_of(crew, who[player]).is_some();
    let back_s = until(&mut crew, "the way back", sits, is_back)?;
    until(&mut crew, "the way off", docks, |crew, _| !is_joined(crew))?;
    // The inside of the ship is stored, because nobody is in it any more. The computers of the
    // players keep a cell for five seconds after they left it.
    crew.rig.run(8.0);
    let running: Vec<u32> = crew.rig.host.active().iter().map(|cell| cell.0).collect();
    expect("the inside still runs", running == [SPACE.0]);
    let seats: Vec<_> = (who.iter()).map(|who| seat_of(&crew, *who)).collect();
    expect(
        "somebody has no seat",
        seats.iter().all(|seat| seat.is_some()),
    );
    let ticks = crew.rig.host.tick() as f64 * FRAME_S;

    let detail = format!(
        "the boarders were in the ship {in_s:.1} s after they had docked. The crew was in its two pods {out_s:.1} s after it pressed the key, and the boarders were back in theirs after {back_s:.1} s. The game took {ticks:.0} s. In the end the cells {running:?} run. Not right: {wrong:?}",
    );
    let mut probes = Probes::default();
    let pass = wrong.is_empty();
    (crew.rig).end(&mut probes, "a raid", "", pass, &detail);
    let probe = probes.list.pop().ok_or("the session was not checked")?;
    check(probe.pass, probe.detail)
}

pub fn probes() -> Checks {
    vec![(
        "boarders break in and the crew escapes over a bad connection",
        plays(),
    )]
}
