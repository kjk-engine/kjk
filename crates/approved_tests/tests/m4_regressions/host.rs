//! A co-op host without a window, a renderer and a client: the server and the
//! loop of the crate `universe_host`.

use std::collections::{BTreeMap, BTreeSet};

use net::NetTime;
use net::session::cells_msg::CellPlace;
use net::session::msg::LevelRequest;
use net::session::probes::config_of;
use net::session::server::{CellAbout, Server};
use sim::interest::AddedInterest;
use sim::{CellId, Level, StepReason};
use universe_host::host::{CellChange, Cells, UniverseHost, Used};

use crate::{A, B, arenas, load, save, universe};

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
        universe.set_portals_wait(true);
        let mut plain = load(&save(&mut universe), &level);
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
                    one.stepped.step.universe_hash, step.universe_hash,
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
