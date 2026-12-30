//! Checks of ships that come to a server whose seats have the characters of players who are gone.

use sim::{NewCharacter, Seat};

use super::*;

/// The characters in the stored cells of `universe`.
fn stored_in(universe: &Universe) -> Result<Vec<SimId>, String> {
    let mut stored = Vec::new();
    for entry in universe.stashed_cells().values() {
        let state = entry.decompress().map_err(|why| why.to_string())?;
        stored.extend(state.snapshot.entities.iter().map(|one| one.id));
    }
    Ok(stored)
}

/// Every seat of the second server has the character of a player who is gone. The crew of a ship
/// gets these seats all the same, also after the server has started again.
fn takes_the_seats_of_others() -> Result<String, String> {
    let mut servers = Servers::begin(true)?;
    servers.jump();
    servers.until("the ship leaves", 30.0, |servers| {
        !servers.passages(0).is_empty()
    })?;
    let mut left: Vec<SimId> = servers.rigs[1].change(|universe| {
        let new = |seat: &Seat| NewCharacter {
            cell: SPACE,
            at: [0.0, 40.0 * f32::from(seat.0), 0.0],
            yaw: 0.0,
            sheet: WorldConfig::one_seat().sheet,
        };
        let add = |seat: Seat| universe.add_character(seat, &new(&seat));
        [PILOT, GUEST]
            .into_iter()
            .map(add)
            .collect::<Result<_, _>>()
    })?;
    let there_s = servers.until("the players are on the other server", 60.0, |servers| {
        servers.players(1) == 2 && servers.rigs[0].guests.is_empty()
    })?;
    servers.until("both servers forget the handoff", 10.0, |servers| {
        servers.files() == 0
    })?;
    let came = servers.passages(1);
    let (is_right, detail) = servers.judge();
    let lost = servers.restart(1)?;
    servers.until("the players are back after a restart", 20.0, |servers| {
        servers.players(1) == 2
    })?;
    let mut stored = servers.rigs[1].change(|universe| stored_in(universe))?;
    (left.sort_unstable(), stored.sort_unstable());
    check(
        is_right
            && matches!(came[..], [Passage::Arrived { .. }])
            && stored == left
            && servers.is_in_jump(1).is_some(),
        format!(
            "both players were on the second server {there_s:.2} s after the ship had left, and again after a restart that lost {lost} ticks. The characters {left:?} had their seats before, and {stored:?} are stored. {detail}"
        ),
    )
}

pub(super) fn probes() -> Checks {
    vec![(
        "two servers and seats whose players are gone",
        takes_the_seats_of_others(),
    )]
}
