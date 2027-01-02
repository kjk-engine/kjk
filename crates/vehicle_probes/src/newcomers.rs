//! A check of players who join a universe that began without any characters, as a universe of
//! a server does.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use net::handshake::Refusal;
use net::session::cells_msg::CellPlace;
use net::session::server::{CellAbout, RECONNECT_US};
use sim::interest::AddedInterest;
use sim::persona::Persona;
use sim::probe::{Checks, check};
use sim::{Beginning, Kind, Level, NewCharacter, RuleBook, Seat, SimId, Universe, WorldConfig};
use sim_core::universe::CellFrame;
use sim_core::{CellId, IdShare};
use universe_host::host::{CellChange, Cells, HostEvent, Used};
use universe_host::probes::rig::{Begun, Rig};

use crate::crew;
use crate::travel::Trip;

const AREA: CellId = CellId(0);
/// The players begin side by side, so many metres apart.
const APART_M: f32 = 2.0;
/// The name that every player of these sessions has.
const NAME: &str = "cells";
/// The name that the game gives to the third character.
const OWN_NAME: &str = "Ordo Venn";

/// What the character of a new player looks like. The third one has a name from the game. The
/// others have none, so the host gives them the names of their players.
fn face(seat: Seat) -> Persona {
    let name = if seat == Seat(2) { OWN_NAME } else { "" };
    Persona {
        seat,
        appearance: 100 + u16::from(seat.0),
        gender: 0,
        portrait: 20 + u16::from(seat.0),
        name: name.to_string(),
    }
}

/// A game with one area.
struct OneArea {
    /// How often a character was asked for that did not come at once.
    refusals: u32,
}

impl Cells for OneArea {
    fn about(&mut self, _: CellId) -> Option<CellAbout> {
        Some(CellAbout {
            place: CellPlace::Record("field".into()),
            level: None,
        })
    }

    fn choose(
        &mut self,
        _: u64,
        _: &BTreeMap<CellId, Used>,
        _: &BTreeSet<CellId>,
    ) -> Vec<CellChange> {
        Vec::new()
    }

    fn new_character(&mut self, seat: Seat, active: &BTreeSet<CellId>) -> Option<NewCharacter> {
        // The game is not ready the first time, and the second time it names a cell that
        // does not run.
        self.refusals += 1;
        let cell = match self.refusals {
            1 => return None,
            2 => CellId(77),
            _ => *active.first()?,
        };
        Some(NewCharacter {
            cell,
            at: [f32::from(seat.0) * APART_M, 0.0, 0.0],
            yaw: 90.0,
            sheet: WorldConfig::one_seat().sheet,
            persona: Some(face(seat)),
        })
    }

    fn failed(&mut self, _: CellId, _: &str) {}
}

fn begin(level: &Level) -> Result<Rig, String> {
    let mut universe = Universe::of_server(Beginning {
        share: IdShare { nth: 1, of: 2 },
        clock: (1_000, 8_000),
        max_active_cells: 4,
        seats: 3,
        root: CellFrame::root(AREA),
        level: level.clone(),
        config: WorldConfig::one_seat(),
        rules: Arc::new(RuleBook::defaults()),
    })?;
    universe.set_portals_wait(true);
    // With two levels, a session does not count as one with a single module.
    let levels = [AREA, CellId(77)].map(|cell| (cell, level.clone()));
    Ok(Rig::begin(Begun {
        seats: 3,
        link: crew::line(),
        universe,
        levels: levels.into(),
        cells: Box::new(OneArea { refusals: 0 }),
        added: AddedInterest::default(),
    }))
}

/// How many characters of players the area has.
fn characters(rig: &Rig) -> usize {
    let world = rig.world(AREA);
    world.map_or(0, |world| {
        let all = world.entities.iter();
        all.filter(|one| matches!(one.kind, Kind::Avatar(_)))
            .count()
    })
}

/// Whether each player sees the own character.
fn everybody_is_there(rig: &Rig) -> bool {
    let mut guests = rig.guests.iter();
    guests.all(|guest| guest.client.body().is_some())
}

/// Two players join and then a third one. Each gets a character of its own. One of them loses
/// the connection and comes back to the same character.
fn new_players() -> Result<String, String> {
    let level = Trip::area("field", crate::ground())?;
    let mut rig = begin(&level)?;
    let nobody = characters(&rig);
    rig.gather(2);
    let two_s = rig.wait_for("two characters", |rig| {
        everybody_is_there(rig) && characters(rig) == 2
    });
    rig.gather(1);
    rig.wait_for("three characters", |rig| {
        everybody_is_there(rig) && characters(rig) == 3
    });
    let id = |rig: &Rig| Some(rig.world(AREA)?.body(Seat(1))?.id);
    let before = id(&rig);
    let old = rig.let_go(1);
    // The server only gives a seat back when nothing came from the old connection for a while.
    rig.run(5.0);
    rig.join_with(old.client.token);
    rig.wait_for("the player is back", everybody_is_there);
    rig.run(1.0);
    let is_same = before.is_some() && before == id(&rig);
    let after = characters(&rig);
    // Who has no name gets the one with which the player joined.
    let named = |seat: Seat| {
        let mut one = face(seat);
        if one.name.is_empty() {
            one.name = NAME.to_string();
        }
        one
    };
    let faces: Vec<Persona> = (0..3).map(Seat).map(named).collect();
    let have_faces = (rig.world(AREA)).is_some_and(|world| *world.personas == faces);
    let mut judged = rig.judge();
    // The host said once that a character could not come, and tried again.
    let faults = judged.faults.len();
    (judged.faults).retain(|fault| !fault.contains("the cell 77 does not run"));
    let was_told = faults == judged.faults.len() + 1;
    check(
        nobody == 0
            && is_same
            && was_told
            && have_faces
            && after == 3
            && judged.faults.is_empty()
            && judged.differ.is_empty()
            && judged.compared > 0,
        format!(
            "the first two players had their characters {two_s:.2} s after they played. A third one came later. The player who came back has the same character: {is_same}. The world has their faces and names: {have_faces}. There are {after} characters. {judged}"
        ),
    )
}

/// The number of the character of the player in `seat`.
fn character(rig: &Rig, seat: Seat) -> Option<SimId> {
    Some(rig.world(AREA)?.body(seat)?.id)
}

/// A server without a host with three seats. A player who leaves on purpose keeps the seat and the
/// character, so a new player gets others. When no seat is left, new players are refused for a
/// minute. After that, the next one gets the seat of the player who left.
fn players_who_left() -> Result<String, String> {
    let level = Trip::area("field", crate::ground())?;
    let mut rig = begin(&level)?;
    rig.server.without_host();
    rig.host = rig.host.keeping_seats(true);
    rig.gather(2);
    rig.wait_for("two characters", |rig| {
        everybody_is_there(rig) && characters(rig) == 2
    });
    let own = character(&rig, Seat(0));
    rig.leave(0);
    let token = rig.let_go(0).client.token;
    rig.run(2.0);

    let new = rig.join();
    rig.wait_for("a character for the new player", |rig| {
        everybody_is_there(rig) && characters(rig) == 3
    });
    let of_new = rig.guests[new].client.seat;
    let late = rig.join();
    rig.run(5.0);
    let refused = rig.let_go(late).client.ended;

    rig.join_with(token);
    rig.wait_for("the player is back", everybody_is_there);
    let back = rig.guests.len() - 1;
    let of_back = rig.guests[back].client.seat;
    let is_same = own.is_some() && own == character(&rig, Seat(0));

    rig.leave(back);
    rig.let_go(back);
    rig.run(RECONNECT_US as f64 / 1e6 + 1.0);
    let next = rig.join();
    rig.wait_for("a new player in the kept seat", everybody_is_there);
    let of_next = rig.guests[next].client.seat;
    let is_opened = |event: &&HostEvent| matches!(event, HostEvent::SeatOpened { seat: Seat(0) });
    let opened = rig.host_events.iter().filter(is_opened).count();
    let after = characters(&rig);
    let mut judged = rig.judge();
    (judged.faults).retain(|fault| !fault.contains("the cell 77 does not run"));
    check(
        of_new == Some(Seat(2))
            && matches!(refused, Some(Refusal::Full { .. }))
            && of_back == Some(Seat(0))
            && is_same
            && of_next == Some(Seat(0))
            && opened == 1
            && after == 3
            && judged.faults.is_empty()
            && judged.differ.is_empty(),
        format!(
            "a new player got {of_new:?}, and the next one was told {refused:?}. The player who had left came back into {of_back:?} with the same character: {is_same}. A minute after this player left again, a new one got {of_next:?}, and the host said {opened} times that the seat is open. There are {after} characters. {judged}"
        ),
    )
}

pub fn probes() -> Checks {
    vec![
        ("new players of a server", new_players()),
        ("players who left a server", players_who_left()),
    ]
}
