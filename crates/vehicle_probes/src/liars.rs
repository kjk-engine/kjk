//! The second part of experiment E21 (`docs/EXPERIMENTS.md`): an honest and a hostile player in
//! open space. Each of them flies a ship. A third ship is too far away for the sensors of both,
//! and the host sends the players only what their sensors have found. So the hostile player may
//! never be told of the third ship, whatever its client sends.

use std::sync::Arc;

use collision::BoxWorld;
use net::probes::Probes;
use net::session::cells_msg::admit_without_cell;
use net::session::probes::conditions;
use sim::action::Action;
use sim::interest::AddedInterest;
use sim::probe::{Checks, check};
use sim::{Command, Seat, buttons};
use universe_host::probes::liar::{Liar, Lies, is_of_one_cell, late_kinds};
use universe_host::probes::rig::{Begun, Rig};

use crate::docks::level_of;
use crate::far_ships::{OneSystem, secrets, snapshots};
use crate::guns::put_as;
use crate::squadron::board;
use crate::{CELL as SPACE, COURIER, Drive, turning, vehicles};

const PLAYERS: u8 = 2;
const HONEST: Seat = Seat(0);
const LIAR: Seat = Seat(1);
/// How far the third ship is away from the first one, in metres.
const FAR_M: f32 = 12_000.0;
/// How long each session lasts. The client lies in every fourth turn of 2 ms.
const SECONDS: f64 = 60.0;
const SEEDS: [u64; 3] = [1, 2, 3];

/// Whether a player may ask for `action`, which reached the world. The host orders `CellReady`
/// itself.
fn may_ask(action: &Action) -> bool {
    match action {
        Action::CellReady { .. } => true,
        Action::InCell { action, .. } => is_of_one_cell(action),
        action => admit_without_cell(action, true).is_ok(),
    }
}

/// One session. The answer says what the client sent, and whether it sent the kinds of actions
/// that are rare.
fn session(seed: u64) -> Result<String, String> {
    let catalog = Arc::new(vehicles()?);
    let space = level_of("void", BoxWorld::new(), &catalog);
    let mut drive = Drive::with_seats(space.clone(), true, PLAYERS)?;
    drive.universe.set_portals_wait(true);
    let own = board(&mut drive, HONEST, 0.0)?;
    board(&mut drive, LIAR, 180.0)?;
    let body = drive.universe.craft(own).and_then(|craft| craft.body);
    let middle = body.ok_or("the ship is gone")?.body.pos.metres_f32();
    let at = [middle[0], middle[1] + FAR_M, middle[2]];
    let far = put_as(&mut drive, COURIER, at, (0.0, [0.0; 3]), |_| {})?;
    let mut rig = Rig::begin(Begun {
        seats: PLAYERS,
        link: conditions(40, 5, 1, 1),
        universe: drive.universe,
        levels: [(SPACE, space)].into(),
        cells: Box::new(OneSystem),
        added: AddedInterest {
            by_sensors: true,
            ..AddedInterest::default()
        },
    });
    rig.gather(usize::from(PLAYERS));
    let is_liar = |guest: &universe_host::probes::rig::Guest| guest.client.seat == Some(LIAR);
    let liar = rig.guests.iter().position(is_liar);
    let liar = liar.ok_or("nobody has the second seat")?;
    for guest in &mut rig.guests {
        guest.seen.hidden = [far].into();
        guest.steers = Some(turning(Command::default(), [0.0, 1.0, 0.0]));
    }
    rig.guests[liar].liar = Some(Liar::new(seed, Lies::All));
    rig.guests[liar].held.buttons = buttons::ATTACK;
    rig.run(SECONDS);

    let guest = &mut rig.guests[liar];
    let names = [format!("{far:?}"), format!("object: {},", far.0)];
    let told = guest.client.notices.drain(..);
    let told = told.filter(|(_, _, told)| names.iter().any(|name| told.contains(name)));
    let told = told.count();
    let lies = guest.liar.as_ref().ok_or("the client does not lie")?;
    let (did, sent, longest) = (lies.did.len(), lies.actions.clone(), lies.longest);
    let ticks = rig.recording().ticks.iter();
    let took: Vec<&Action> = ticks
        .flat_map(|tick| tick.input.actions())
        .filter(|(seat, _)| *seat == LIAR)
        .map(|(_, action)| action)
        .collect();
    let taken = took.len();
    let wrong: Vec<String> = (took.into_iter())
        .filter(|action| !may_ask(action))
        .map(|action| format!("{action:?}"))
        .collect();
    let (is_hidden, sits) = rig.change(|universe| {
        let now = snapshots(universe);
        let [hidden, _] = secrets(universe, &now, (LIAR, true));
        let pilot = universe.craft(own).and_then(|craft| craft.seats);
        let pilot = pilot.and_then(|seats| seats.0.first()?.occupant);
        let body = now.get(&SPACE).and_then(|now| Some(now.body(HONEST)?.id));
        (hidden.contains(&far), pilot.is_some() && pilot == body)
    });
    let missing: Vec<u8> = late_kinds().difference(&sent).copied().collect();
    let is_right = is_hidden
        && sits
        && told == 0
        && wrong.is_empty()
        && did == Liar::TRICKS
        && missing.is_empty();
    let said = format!(
        "seed {seed}: {did} kinds of lies and {} kinds of actions, the longest with {longest} bytes; not sent of the rare kinds: {missing:?}; the world took {taken} actions, and wrong are {wrong:?}; {told} notices about the hidden ship, which is still hidden: {is_hidden}; the honest player still sits in its ship: {sits}",
        sent.len()
    );
    let mut probes = Probes::default();
    rig.end(
        &mut probes,
        "a hostile client in space",
        "",
        is_right,
        &said,
    );
    let probe = probes.list.pop().ok_or("the session was not checked")?;
    check(probe.pass, probe.detail)
}

/// The probe group `a hostile client in space`.
pub fn probes() -> Checks {
    let sessions = SEEDS.map(session);
    let is_right = sessions.iter().all(Result::is_ok);
    let said: Vec<String> = sessions
        .into_iter()
        .map(|said| said.unwrap_or_else(|why| why))
        .collect();
    vec![(
        "a client that lies is told of no ship that its sensors do not know",
        check(is_right, said.join("\n    ")),
    )]
}
