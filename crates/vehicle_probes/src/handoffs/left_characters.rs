//! Checks of ships that come into a universe whose seats have the characters of players who are
//! gone.

use sim::NewCharacter;

use super::*;

/// How often the ship comes. Each time both seats have a character.
const TIMES: u32 = 3;
/// What each of these characters has.
const MONEY: i64 = 100;

fn add_character(universe: &mut Universe, seat: Seat) -> Result<SimId, String> {
    let new = NewCharacter {
        cell: SPACE,
        at: [0.0, 40.0 * f32::from(seat.0), 0.0],
        yaw: 0.0,
        sheet: WorldConfig::one_seat().sheet,
        persona: None,
    };
    universe.add_character(seat, &new)
}

/// A ship comes again and again, and each time it stores two characters. The universe keeps as
/// many of them as it has seats, with everything that they have.
pub(super) fn are_stored() -> Result<String, String> {
    let mut server = Server::in_a_jump(Box::new(Memory::default()))?;
    let (ship, own) = (server.ship, [server.pilot]);
    let text = |why: HandoffRefused| why.to_string();
    let mut left = Vec::new();
    let mut here = true;
    for time in 0..TIMES {
        for seat in [PILOT, GUEST] {
            let who = add_character(&mut server.all[1], seat)?;
            server.all[1].change_kept(|campaign| {
                campaign.scripts.mods.add(purse(who), MONEY);
            });
            left.push(who);
        }
        for (from, to) in [(0, 1), (1, 0)] {
            let handoff = (server.all[from].hand_off(ship, to as u16)).map_err(text)?;
            server.run(1, |_| Vec::new());
            let seats = handoff.left.seats.clone();
            let arrival = Arrival {
                insides: server.arrival(&handoff).insides,
                ..(server.all[to].arrival_with(&handoff, seats)).map_err(text)?
            };
            {
                let mut levels = levels(&server.space);
                (server.all[to].take_in(&handoff, &arrival, |cell| levels(cell, "inside")))
                    .map_err(|why| format!("the universe {to} at the time {time}: {why}"))?;
            }
            server.run(2, |_| Vec::new());
            here &= body_of(&mut server.all[to], PILOT) == Some(own[0]);
        }
    }
    let mut stored = Vec::new();
    for entry in server.all[1].stashed_cells().values() {
        let state = entry.decompress().map_err(|why| why.to_string())?;
        stored.extend(state.snapshot.entities.iter().map(|one| one.id));
    }
    let kept = &left[left.len() - 2..];
    let money = |who: &SimId| {
        let mods = &server.all[1].campaign().scripts.mods;
        mods.money.get(&purse(*who)).copied().unwrap_or(0)
    };
    let has: i64 = kept.iter().map(money).sum();
    let all: i64 = left.iter().map(money).sum();
    let head = server.all[1].to_head();
    let same = server.loaded(&head)?.to_head().encode() == head.encode();
    check(
        here && stored == kept && has == 2 * MONEY && all == has && same,
        format!(
            "the pilot had the own character each time: {here}. {} characters made way, and {stored:?} are stored with {has} credits. The others have {} credits. A save of the universe loads as it was: {same}",
            left.len(),
            all - has
        ),
    )
}

/// Two characters have the seats of the crew, and the universe has the number of one more cell. It
/// cannot store both of them, so it refuses the ship and is as it was before. Then the ship comes
/// with other numbers.
pub(super) fn both_or_none() -> Result<String, String> {
    let mut server = Server::in_a_jump(Box::new(Memory::default()))?;
    let ship = server.ship;
    let text = |why: HandoffRefused| why.to_string();
    for seat in [PILOT, GUEST] {
        add_character(&mut server.all[1], seat)?;
    }
    let handoff = (server.all[0].hand_off(ship, 1)).map_err(text)?;
    server.run(1, |_| Vec::new());
    let seats = handoff.left.seats.clone();
    let arrival = Arrival {
        insides: server.arrival(&handoff).insides,
        ..(server.all[1].arrival_with(&handoff, seats)).map_err(text)?
    };
    let last = Arrival {
        cell: CellId(u32::MAX - 2),
        insides: vec![CellId(u32::MAX - 1)],
        ..arrival.clone()
    };
    let mut levels = levels(&server.space);
    let other = &mut server.all[1];
    // A number that was given out and given back can differ. Nobody has it.
    let state = |universe: &mut Universe| {
        let mut head = universe.to_head();
        head.id_allocator = Default::default();
        head.active_cells.clear();
        let cells = universe.active_cell_ids().into_iter();
        let worlds: Vec<_> = cells
            .map(|cell| universe.cell_mut(cell).map(|world| world.snapshot()))
            .collect();
        (
            universe.characters(),
            universe.stashed_cells().len(),
            head.encode(),
            worlds,
        )
    };
    let before = state(other);
    let refused = other.take_in(&handoff, &last, |cell| levels(cell, "inside"));
    let after = state(other);
    let same = [
        before.0 == after.0,
        before.1 == after.1,
        before.2 == after.2,
        before.3 == after.3,
    ];
    let took = other.take_in(&handoff, &arrival, |cell| levels(cell, "inside"));
    let stored = other.stashed_cells().len();
    check(
        refused == Err(HandoffRefused::NoRoom)
            && same == [true; 4]
            && took == Ok(true)
            && stored == before.1 + 2,
        format!(
            "without numbers for both cells the ship gets the answer {refused:?}. The universe then has the same characters, the same number of stored cells, the same save without its cells, and the same cells: {same:?}. With other numbers the answer is {took:?}, and {} characters are stored",
            stored - before.1
        ),
    )
}
