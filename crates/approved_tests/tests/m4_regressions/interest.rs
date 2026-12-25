//! Which cells a co-op player is sent, and from where the player sees them.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use collision::UNIT;
use sim::interest::{
    AddedInterest, CellInterest, Doors, MAX_ALWAYS, MAX_SEEN_CELLS, SeatInterest, Why,
};
use sim::{CellId, PortalSpec, Seat, SimId, Snapshot, StepReason, Universe, frame_xform};

use crate::waits::{doorway, ready};
use crate::{
    A, B, C, arenas, avatar, close, commoner, edit, frame, origin, portal, universe, universe_with,
};

fn snapshots(universe: &mut Universe) -> BTreeMap<CellId, Arc<Snapshot>> {
    (universe.active_cell_ids().into_iter())
        .map(|cell| (cell, Arc::new(crate::snapshot(universe, cell))))
        .collect()
}

fn interest(universe: &mut Universe, added: &AddedInterest) -> SeatInterest {
    let snapshots = snapshots(universe);
    Doors::of(universe).interest(Seat(0), &snapshots, added)
}

fn cells(interest: &SeatInterest) -> Vec<(CellId, Why)> {
    let cells = interest.cells.iter();
    cells.map(|cell| (cell.cell, cell.why)).collect()
}

/// A player is sent the cell of the character, and the cell behind a portal that
/// is open and at most 30 m away. The character waits for the cell when it stands
/// in the doorway or has walked on behind it.
#[test]
fn a_player_is_sent_the_cells_near_the_character() {
    // The doorway begins 105 units from the middle of A.
    let metres = |metres: f32| [105.0 - metres / UNIT, 0.0, 40.0];
    let home = (A, Why::Body);
    for (at, open, expected) in [
        (metres(1.0), true, vec![home, (B, Why::Portal)]),
        (metres(-0.2), true, vec![home, (B, Why::Portal)]),
        (metres(-4.0), true, vec![home, (B, Why::Portal)]),
        (metres(29.5), true, vec![home, (B, Why::Portal)]),
        (metres(30.5), true, vec![home]),
        (metres(1.0), false, vec![home]),
    ] {
        let mut universe = universe(&arenas(&[A, B]), 1);
        universe
            .add_portal(PortalSpec { open, ..portal() })
            .unwrap();
        let player = avatar(&mut universe, Seat(0));
        edit(&mut universe, A, |cell| *origin(cell, player) = at);
        let found = interest(&mut universe, &AddedInterest::default());
        assert_eq!(cells(&found), expected, "at {at:?}, open {open}");
        assert_eq!((found.seat, found.body), (Seat(0), Some(player)));
        assert!(found.hidden.is_empty());
        assert_eq!(found.cells[0].always, [player]);
        // The player sees both cells from the same place.
        let units = |metres: [f32; 3]| metres.map(|metres| metres / UNIT);
        assert!(close(units(found.cells[0].eye.at), at));
        if let Some(behind) = found.cells.get(1) {
            let way = frame_xform(universe.frames(), A, B).expect("known cells");
            assert!(close(units(behind.eye.at), way.apply_units(at)));
            assert_eq!(behind.waited_for, at[0] > 105.0);
        }
    }
}

/// Cells that the host adds. A craft and windows go before portals, nothing
/// comes twice, and there are never more than 4 cells. Only the cells for which
/// the character waits in a doorway go before the windows.
#[test]
fn a_host_adds_a_craft_and_windows() {
    let ids: Vec<CellId> = (0..7).map(CellId).collect();
    // Two cells are at the same place behind the same doorway.
    let place = |id, place| frame(id, if id == CellId(4) { 1 } else { place });
    let mut universe = universe_with(&arenas(&ids), 1, place);
    for (id, to) in [(1, B), (2, CellId(4))] {
        universe
            .add_portal(PortalSpec {
                id,
                cell_b: to,
                ..portal()
            })
            .unwrap();
    }
    let craft = commoner(&mut universe, C);
    let player = avatar(&mut universe, Seat(0));
    let (d, e) = (CellId(3), CellId(4));
    let home = (A, Why::Body);
    let window = |cell| (cell, Why::Window);
    let near = |cell| (cell, Why::Portal);
    for (waits, crafts, windows, expected) in [
        (false, vec![], vec![], vec![home, near(B), near(e)]),
        (
            false,
            vec![craft],
            vec![d],
            vec![home, (C, Why::Craft), window(d), near(B)],
        ),
        (
            false,
            vec![craft],
            vec![C, A, d, d, CellId(5), CellId(6)],
            vec![home, (C, Why::Craft), window(d), window(CellId(5))],
        ),
        // A craft that is gone has no cell.
        (
            false,
            vec![SimId(9_999)],
            vec![e],
            vec![home, window(e), near(B)],
        ),
        // The character waits for both of them.
        (
            true,
            vec![],
            vec![C, d, CellId(5)],
            vec![home, near(B), near(e), window(C)],
        ),
        (
            true,
            vec![craft],
            vec![d],
            vec![home, (C, Why::Craft), near(B), near(e)],
        ),
    ] {
        let x = if waits { 110.0 } else { 0.0 };
        edit(&mut universe, A, |cell| {
            *origin(cell, player) = [x, 0.0, 40.0]
        });
        let added = AddedInterest {
            crafts: crafts.iter().map(|craft| (Seat(0), *craft)).collect(),
            windows: [(Seat(0), windows)].into(),
            ..AddedInterest::default()
        };
        let found = interest(&mut universe, &added);
        assert_eq!(cells(&found), expected);
        assert!(found.cells.len() <= MAX_SEEN_CELLS);
        let is_right =
            |cell: &CellInterest| cell.waited_for == (waits && [B, e].contains(&cell.cell));
        assert!(found.cells.iter().all(is_right), "{found:?}");
    }
}

/// A pilot sees the cell of the craft from the craft, also when the character is
/// in the same cell. The craft is always sent.
#[test]
fn a_pilot_sees_from_the_craft() {
    for cell in [A, C] {
        let mut universe = universe(&arenas(&[A, B, C]), 1);
        let player = avatar(&mut universe, Seat(0));
        let craft = commoner(&mut universe, cell);
        let added = AddedInterest {
            crafts: [(Seat(0), craft)].into(),
            ..AddedInterest::default()
        };
        let found = interest(&mut universe, &added);
        let seen = found.cells.iter().find(|one| one.cell == cell);
        let seen = seen.expect("the player is sent the cell of the craft");
        let snapshot = crate::snapshot(&mut universe, cell);
        assert!(close(
            seen.eye.at,
            snapshot.get(craft).expect("it is there").position
        ));
        let own = (cell == A).then_some(player);
        assert!(
            seen.always
                .iter()
                .copied()
                .eq(own.into_iter().chain([craft]))
        );
    }
}

/// Every entity that is always sent is named in its own cell, up to 16 in each,
/// with the player's own body first. The body cannot be hidden from its player.
#[test]
fn a_host_names_entities() {
    let mut universe = doorway(false, 1);
    let player = avatar(&mut universe, Seat(0));
    let mut spawn =
        |cell, count| -> Vec<SimId> { (0..count).map(|_| commoner(&mut universe, cell)).collect() };
    let (here, there) = (spawn(A, 20), spawn(B, 2));
    let named: BTreeSet<SimId> = here.iter().chain(&there).copied().collect();
    let secret = Arc::new(BTreeSet::from([player, here[0]]));
    let added = AddedInterest {
        always: [(Seat(0), named)].into(),
        hidden: [(Seat(0), secret), (Seat(1), Arc::default())].into(),
        ..AddedInterest::default()
    };
    let found = interest(&mut universe, &added);
    let [a, b] = &found.cells[..] else {
        panic!("two cells, not {:?}", cells(&found));
    };
    assert_eq!(a.always.len(), MAX_ALWAYS);
    assert_eq!(
        (a.always[0], &a.always[1..]),
        (player, &here[..MAX_ALWAYS - 1])
    );
    assert_eq!(b.always, there);
    assert_eq!(*found.hidden, BTreeSet::from([here[0]]));
}

/// The portals that a client may let its character go through before the host
/// says so.
#[test]
fn a_gate_is_open_only_when_the_character_can_go() {
    for (waits, is_ready, open, enemy, gates) in [
        (false, false, true, false, vec![1]),
        (true, true, true, false, vec![1]),
        (true, false, true, false, vec![]),
        (true, true, false, false, vec![]),
        (false, false, true, true, vec![]),
    ] {
        let mut universe = doorway(waits, 1);
        if !open {
            universe = crate::universe(&arenas(&[A, B]), 1);
            universe
                .add_portal(PortalSpec { open, ..portal() })
                .unwrap();
        }
        universe.step(1, &ready(B, is_ready), 8, StepReason::Authority);
        if enemy {
            commoner(&mut universe, A);
        }
        let snapshots = snapshots(&mut universe);
        let found = Doors::of(&universe).gates(Seat(0), &snapshots);
        assert_eq!(found, gates, "{waits} {is_ready} {open} {enemy}");
    }
}
