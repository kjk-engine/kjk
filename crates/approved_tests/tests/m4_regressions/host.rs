//! A co-op host without a window, a renderer and a client: the server and the
//! loop of the crate `universe_host`.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use net::NetTime;
use net::session::cells_msg::CellPlace;
use net::session::msg::LevelRequest;
use net::session::probes::config_of;
use net::session::server::{CellAbout, Server};
use sim::interest::AddedInterest;
use sim::{CellId, Level, Seat, StepReason};
use universe_host::host::{CellChange, Cells, HostEvent, UniverseHost, Used};

use crate::{A, B, arenas, avatar, load, save, universe};

/// Every cell runs from the start.
struct Fixed;

impl Cells for Fixed {
    fn about(&mut self, cell: CellId) -> Option<CellAbout> {
        Some(CellAbout {
            place: CellPlace::Record(format!("arena {}", cell.0)),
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

    fn failed(&mut self, cell: CellId, error: &str) {
        panic!("cell {cell:?}: {error}");
    }
}

/// The host steps its universe in real time although nobody plays. It has the
/// same worlds as a universe that is stepped without a host, and the server
/// knows every tick.
#[test]
fn a_host_needs_no_window_and_no_client() {
    let level = Level::arena();
    for cells in [&[A][..], &[A, B]] {
        let mut universe = universe(&arenas(cells), 2);
        let mut plain = load(&save(&mut universe), &level);
        // The host does this with its own universe.
        plain.set_portals_wait(true);
        let mut server = Server::new(config_of(2), LevelRequest::Stage(level.id()));
        let mut now = NetTime(1_000_000);
        let added = AddedInterest::default();
        let mut host = UniverseHost::start(now, &mut server, universe, Box::new(Fixed), added);
        let mut ticks = 0;
        for _ in 0..500 {
            now = now.plus(2_000);
            let mut landed = host.turn(now, &mut server);
            landed.extend(host.wait(now, &mut server));
            for one in landed {
                let step = plain.step(one.tick, &one.input, one.msec, StepReason::Authority);
                assert_eq!(
                    one.stepped.step.universe_hash(),
                    step.universe_hash(),
                    "{cells:?}"
                );
                ticks += 1;
            }
        }
        // One second has 125 ticks.
        assert!((124..=126).contains(&ticks), "{cells:?}: {ticks} ticks");
        assert_eq!(server.newest_tick(), Some(host.tick()), "{cells:?}");
        assert_eq!(host.active(), &cells.iter().copied().collect(), "{cells:?}");
    }
}

/// The players are never sent cell B. The game stores it after tick 10.
struct StoresB(Arc<Mutex<Vec<String>>>);

impl Cells for StoresB {
    fn about(&mut self, _: CellId) -> Option<CellAbout> {
        None
    }

    fn choose(
        &mut self,
        tick: u64,
        _: &BTreeMap<CellId, Used>,
        _: &BTreeSet<CellId>,
    ) -> Vec<CellChange> {
        let now = tick == 10;
        now.then_some(CellChange::Store(B)).into_iter().collect()
    }

    fn failed(&mut self, cell: CellId, _: &str) {
        let told = format!("{cell:?} did not become active");
        self.0.lock().expect("one thread").push(told);
    }

    fn not_stored(&mut self, cell: CellId, _: &str) {
        let told = format!("{cell:?} was not stored");
        self.0.lock().expect("one thread").push(told);
    }
}

/// A character comes into cell B right before the host stores it. The host tells
/// the game that the cell was not stored, and not that it did not become active.
/// The cell runs on.
#[test]
fn a_refused_store_is_no_failed_activation() {
    let universe = universe(&arenas(&[A, B]), 2);
    let mut server = Server::new(config_of(2), LevelRequest::Stage(Level::arena().id()));
    let mut now = NetTime(1_000_000);
    let told = Arc::new(Mutex::new(Vec::new()));
    let (cells, added) = (Box::new(StoresB(told.clone())), AddedInterest::default());
    let mut host = UniverseHost::start(now, &mut server, universe, cells, added);
    while host.tick() < 20 {
        now = now.plus(8_000);
        host.turn(now, &mut server);
        host.wait(now, &mut server);
        // The host read the cells of the players after tick 8.
        if host.tick() == 9 {
            host.with_universe(now, &mut server, |universe| {
                let second = avatar(universe, Seat(1));
                assert!(universe.rehome_entity(second, A, B));
            });
        }
    }
    let events: Vec<HostEvent> = std::iter::from_fn(|| host.poll_event()).collect();
    assert!(
        matches!(events[..], [HostEvent::Failed { cell: B, .. }]),
        "{events:?}"
    );
    assert_eq!(*told.lock().unwrap(), [format!("{B:?} was not stored")]);
    assert_eq!(*host.active(), BTreeSet::from([A, B]));
}
