//! Sessions that are saved into a database while the players play.

use std::sync::{Arc, Mutex};

use net::probes::Probes;
use sim::{Universe, UniverseLoadPolicy};

use super::Session;
use super::rig::{Begun, Rig};
use super::sessions::{A, B, two_and_one};
use crate::host::HostEvent;
use crate::keeper::{self, Entry, Keeper, Kept, Pace, Writer};
use crate::storage::{Claim, Database, InMemory};

/// Every session of this file with its name.
pub const SESSIONS: &[Session] = &[
    ("a server that stops at once", stops),
    ("a universe that another process takes", superseded),
];

type Shared = Arc<Mutex<InMemory>>;

/// The commits of the session `rig` so far.
fn written(rig: &Rig) -> Vec<Entry> {
    let events = rig.host_events.iter();
    let entries = events.filter_map(|event| match event {
        HostEvent::Kept(Kept::Written(entry)) => Some((**entry).clone()),
        _ => None,
    });
    entries.collect()
}

/// Saves the session into `database`, and again after 2 seconds at the latest.
fn save_into(rig: &mut Rig, database: &Shared) -> Claim {
    let mut own = Arc::clone(database);
    let claim = own.claim(0).expect("it is in the memory");
    let loaded = keeper::load(&claim).expect("its own rows are good");
    let writer = Writer::new(Box::new(own), 0, &claim, loaded.map(|(_, known)| known));
    let pace = Pace {
        most: 250,
        ..Pace::default()
    };
    rig.save_with(Keeper::start(writer, pace));
    claim
}

fn stops(probes: &mut Probes) {
    let database = Shared::default();
    let setup = two_and_one(4, [12, 12, 6], Default::default());
    let levels = setup.levels();
    let mut rig = Rig::new(setup, |_| {});
    save_into(&mut rig, &database);
    rig.gather(4);
    rig.walk(0, B);
    rig.walk(1, B);
    rig.run(5.0);
    let kept = written(&rig);
    let joined = (kept.iter().flat_map(|entry| &entry.reasons))
        .filter(|reason| reason.what == "player.joined")
        .count();
    let last = kept.last().expect("it was saved").clone();
    let world = |cell| rig.world_at(cell, last.tick).cloned();
    let before = [world(A), world(B)];
    let homes: Vec<_> = (0..4).map(|seat| rig.home(seat)).collect();
    let tokens: Vec<_> = (rig.guests.iter())
        .map(|guest| (guest.client.seat, guest.client.token))
        .collect();
    let late = rig.host.tick() - last.tick;
    // Nobody stops this server in an orderly way. It is just gone.
    drop(rig);

    let claim = Arc::clone(&database).claim(0).expect("it is in the memory");
    let loaded = keeper::load(&claim).expect("the rows are good");
    let (head, _) = loaded.expect("there is a universe");
    let level = |cell| levels[&cell].clone();
    let loaded = Universe::from_head(&head, level, UniverseLoadPolicy::default());
    let mut universe = loaded.expect("the head is good").universe;
    // The host turns this on when it starts, and the recording begins before that.
    universe.set_portals_wait(true);
    let after = [A, B].map(|cell| universe.cell_mut(cell).map(|cell| cell.snapshot()));
    let same = before == after;
    probes.check(
        "a server that stops at once",
        "the database has the world of the last commit",
        same && joined == 4 && claim.guests.len() == 4,
        format!(
            "{} commits, the last one {late} ticks before the end, with {} seats, and {joined} came because somebody joined",
            kept.len(),
            claim.guests.len()
        ),
    );

    let setup = two_and_one(4, [12, 12, 6], Default::default());
    let mut rig = Rig::begin(Begun {
        seats: 4,
        link: setup.link,
        universe,
        levels,
        cells: setup.cells(),
        added: setup.added,
    });
    for guest in &claim.guests {
        let until = rig.now.plus(30_000_000);
        assert!(rig.server.reserve(guest.seat, guest.token, until));
    }
    // The last player comes first, so nobody gets a seat only because of the order.
    for (_, token) in tokens.iter().rev() {
        rig.join_with(*token);
        rig.run(0.5);
    }
    rig.wait_for("everybody plays again", |rig| {
        rig.guests.iter().all(|guest| guest.client.plays())
    });
    rig.guests.sort_by_key(|guest| guest.client.seat);
    rig.run(2.0);
    let again: Vec<_> = (rig.guests.iter())
        .map(|guest| (guest.client.seat, guest.client.token))
        .collect();
    let now: Vec<_> = (0..4).map(|seat| rig.home(seat)).collect();
    let seats: Vec<_> = again.iter().map(|(seat, _)| *seat).collect();
    rig.end(
        probes,
        "a server that stops at once",
        "every player has the same character again",
        again == tokens && now == homes,
        &format!("the seats are {seats:?}, in the cells {now:?} and before that in {homes:?}"),
    );
}

fn superseded(probes: &mut Probes) {
    let database = Shared::default();
    let mut rig = Rig::new(two_and_one(2, [3, 3, 3], Default::default()), |_| {});
    save_into(&mut rig, &database);
    rig.gather(2);
    rig.run(3.0);
    let before = written(&rig).len();
    let taken = Arc::clone(&database).claim(0).expect("it is in the memory");
    rig.run(4.0);
    let is_told =
        (rig.host_events.iter()).any(|event| matches!(event, HostEvent::Kept(Kept::Superseded)));
    let stopped = rig.host.tick();
    rig.run(1.0);
    let stands = rig.host.tick() == stopped;
    let after = written(&rig).len();
    let now = Arc::clone(&database).claim(0).expect("it is in the memory");
    probes.check(
        "a universe that another process takes",
        "it writes nothing more and stands still",
        before > 0 && is_told && stands && after == before && now.rows == taken.rows,
        format!(
            "{before} commits before and {after} after it, it is told {is_told}, and it stands still {stands}"
        ),
    );
}
