//! Checks of two servers and a ship whose inside is made of areas of the game
//! ([`crate::ship_areas`]). The pilot flies it, and the second player stands in the deck. The first
//! server asks the other one whether it has these areas before the ship leaves.

use universe_host::stepper::NoArea;

use super::*;
use crate::ahead;

/// What the second server has.
#[derive(Clone, Copy, PartialEq)]
enum Other {
    /// Everything that the ship needs.
    Ready,
    /// It does not have the areas of the ship.
    Lacks,
    /// The deck runs there already.
    Taken,
}

fn begin(what: Other) -> Result<Servers, String> {
    let knows = what != Other::Lacks;
    Servers::begin_from(Trip::with_decks()?, (knows, false, true), |first, level| {
        let mut other = other_universe(first, level, false)?;
        if what == Other::Taken {
            let (frame, deck) = (CellFrame::root(DECK), level_for(DECK, level));
            other.activate_cell(DECK, frame, deck, WorldConfig::one_seat())?;
        }
        Ok(other)
    })
}

/// The player on the server `nth` who is in the deck, by the number of the client, and where they
/// stand.
fn in_deck(servers: &Servers, nth: usize) -> Option<(usize, [f32; 3])> {
    let rig = &servers.rigs[nth];
    let mut guests = rig.guests.iter().enumerate();
    guests.find_map(|(at, guest)| {
        let seat = guest.client.seat?;
        let body = rig.world(rig.home(seat.0).filter(|home| *home == DECK)?)?;
        Some((at, body.body(seat)?.position))
    })
}

fn apart(one: [f32; 3], other: [f32; 3]) -> f32 {
    crate::length(std::array::from_fn(|axis| one[axis] - other[axis]))
}

fn all_files(servers: &Servers) -> Result<Vec<String>, String> {
    servers.disk.names()
}

/// The areas go along with the ship, and both players go on in it.
fn a_crew_and_its_areas() -> Result<String, String> {
    let mut servers = begin(Other::Ready)?;
    let before = servers.characters(0);
    let (_, stood) = in_deck(&servers, 0).ok_or("nobody is in the deck")?;
    servers.jump();
    let left_s = servers.until("the ship leaves", 30.0, |servers| {
        !servers.passages(0).is_empty()
    })?;
    let there_s = servers.until("the players are on the other server", 30.0, |servers| {
        servers.players(1) == 2 && servers.rigs[0].guests.is_empty()
    })?;
    let after = servers.characters(1);
    let (guest, stands) = in_deck(&servers, 1).ok_or("nobody is in the deck any more")?;
    let has = |nth: usize| {
        let active = servers.rigs[nth].host.active();
        [DECK, HOLD].map(|deck| active.contains(&deck))
    };
    let (first_has, second_has) = (has(0), has(1));
    servers.rigs[1].guests[guest].steers = Some(ahead(1.0));
    let from = servers.rigs[1].now.plus(1_000_000);
    servers.until("a second is over", 5.0, |servers| {
        servers.rigs[1].now >= from
    })?;
    servers.rigs[1].guests[guest].steers = None;
    let (_, walked_to) = in_deck(&servers, 1).ok_or("the player left the deck")?;
    servers.until("both servers forget the handoff", 10.0, |servers| {
        all_files(servers).is_ok_and(|files| files.is_empty())
    })?;
    let (moved, walked) = (apart(stands, stood), apart(walked_to, stands));
    let (is_right, detail) = servers.judge();
    check(
        is_right
            && after == before
            && moved < 0.1
            && walked > 1.0
            && first_has == [false; 2]
            && second_has == [true; 2]
            && servers.is_in_jump(0).is_none(),
        format!(
            "the ship left {left_s:.1} s after the order, and both players had it again {there_s:.2} s later, with the characters {after:?}. The player in the deck was moved by {moved:.3} m and then walked {walked:.1} m. The first server has the deck and the hold: {first_has:?}. The second one has them: {second_has:?}. No file is left. {detail}"
        ),
    )
}

/// The second server cannot take the areas. The ship ends its journey before it leaves, and the
/// host says why.
fn a_ship_that_stays(what: Other) -> Result<String, String> {
    let mut servers = begin(what)?;
    let before = servers.characters(0);
    let (_, stood) = in_deck(&servers, 0).ok_or("nobody is in the deck")?;
    servers.jump();
    let said_s = servers.until("the host says no", 30.0, |servers| {
        !servers.passages(0).is_empty()
    })?;
    let said = servers.passages(0);
    let ended_s = servers.until("the journey is over", 10.0, |servers| {
        servers.is_in_jump(0) == Some(false) && all_files(servers).is_ok_and(|all| all.is_empty())
    })?;
    let (_, stands) = in_deck(&servers, 0).ok_or("nobody is in the deck any more")?;
    let stays = servers.characters(0) == before && servers.players(0) == 2;
    let is_right_answer = match &said[..] {
        [
            Passage::NoArea(NoArea {
                to,
                module,
                is_taken,
                crew,
            }),
        ] => {
            let is_known = match what {
                Other::Taken => module == "deck",
                _ => module == "deck" || module == "hold",
            };
            *to == 1 && is_known && *is_taken == (what == Other::Taken) && crew.len() == 2
        }
        _ => false,
    };
    let came = servers.passages(1);
    let (is_right, detail) = servers.judge();
    check(
        is_right && is_right_answer && stays && came.is_empty() && apart(stands, stood) < 0.1,
        format!(
            "{said_s:.1} s after the order the host said {said:?}, and the journey was over {ended_s:.1} s later. Both players kept their characters: {stays}. {detail}"
        ),
    )
}

pub(super) fn probes() -> Checks {
    vec![
        (
            "two servers and the areas inside of a ship",
            a_crew_and_its_areas(),
        ),
        (
            "two servers and an area that one of them lacks",
            a_ship_that_stays(Other::Lacks),
        ),
        (
            "two servers and an area that both have",
            a_ship_that_stays(Other::Taken),
        ),
        (
            "two servers, areas and a stop before the save",
            begin(Other::Ready).and_then(a_stop_before_the_save),
        ),
        (
            "two servers, areas and a stop after the answer",
            begin(Other::Ready).and_then(|servers| a_server_that_stops(servers, true)),
        ),
        (
            "two servers, areas and a stop before the answer",
            begin(Other::Ready).and_then(|servers| a_server_that_stops(servers, false)),
        ),
    ]
}
