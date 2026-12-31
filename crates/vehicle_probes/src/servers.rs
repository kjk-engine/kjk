//! Checks of whole sessions with two servers. A ship with two players jumps from the star
//! system of one server to that of the other one, and the players follow it.
//!
//! The hosts do all of this by themselves (`UniverseHost::sail_with`). The checks only play,
//! and connect a player whom a server sent away to the other server.

use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use net::session::cells_msg::CellPlace;
use net::session::server::{CellAbout, FOR_GOOD, SENT_AWAY_US};
use sim::action::{Action, Goal, TravelOrder};
use sim::interest::AddedInterest;
use sim::probe::{Checks, check};
use sim::{Beginning, Level, Origin, RuleBook, Universe, UniverseLoadPolicy, WorldConfig};
use sim_core::universe::{CellFrame, CellKind, GravityField};
use sim_core::{CellId, IdShare, Medium, SimId};
use universe_host::ferry::Ferry;
use universe_host::handoff::{Handoffs, Memory, Store};
use universe_host::host::{CellChange, Cells, Used};
use universe_host::keeper::{self, Keeper, Pace, Writer};
use universe_host::probes::rig::{Begun, Levels, Rig};
use universe_host::storage::{Database, InMemory};
use universe_host::{HostEvent, Passage};

use crate::docks::ABOARD;
use crate::travel::{DANTOOINE_SYSTEM, GUEST, PILOT, TATOO_SYSTEM, TATOOINE, Trip, id, level_for};
use crate::{CELL as SPACE, crew};

/// Both sessions run for so long, one after the other, in seconds.
const TURN_S: f64 = 0.002;

/// The store that both servers use.
type Disk = Arc<Mutex<Drive>>;

/// A disk that can stop to work.
#[derive(Default)]
struct Drive {
    files: Memory,
    is_broken: bool,
}

impl Store for Drive {
    fn put(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        match self.is_broken {
            true => Err("the disk is full".to_string()),
            false => self.files.put(name, bytes),
        }
    }

    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        self.files.get(name)
    }

    fn names(&self) -> Result<Vec<String>, String> {
        self.files.names()
    }

    fn remove(&mut self, name: &str) -> Result<(), String> {
        self.files.remove(name)
    }
}

/// The cells of a server: its part of space and the insides of the ships there. All of them
/// run all the time.
struct Sky {
    space: Level,
    /// The insides that came from the other server.
    came: Arc<Mutex<Levels>>,
    /// Whether the game has the insides of the ships that come.
    knows_ships: bool,
}

impl Cells for Sky {
    fn about(&mut self, cell: CellId) -> Option<CellAbout> {
        let place = match cell {
            SPACE => CellPlace::Space { like: None },
            _ => CellPlace::Record(self.level_of("")?.name().into()),
        };
        Some(CellAbout { place, level: None })
    }

    fn choose(
        &mut self,
        _: u64,
        _: &BTreeMap<CellId, Used>,
        _: &BTreeSet<CellId>,
    ) -> Vec<CellChange> {
        Vec::new()
    }

    fn level_of(&mut self, _: &str) -> Option<Level> {
        self.knows_ships.then(|| level_for(ABOARD, &self.space))
    }

    fn ship_came(&mut self, frame: CellFrame, _: &str) {
        let level = level_for(ABOARD, &self.space);
        if let Ok(mut came) = self.came.lock() {
            came.insert(frame.id, level);
        }
    }

    fn failed(&mut self, _: CellId, _: &str) {}
}

/// Two servers. The first one has Dantooine and the second one Tatooine.
struct Servers {
    rigs: Vec<Rig>,
    came: [Arc<Mutex<Levels>>; 2],
    disk: Disk,
    databases: [Arc<Mutex<InMemory>>; 2],
    ship: SimId,
    space: Level,
    /// Whether the second server can take the ship.
    knows_ships: bool,
    /// Whether the characters belong to their players for good.
    keeps_seats: bool,
}

/// The levels of all cells that `universe` runs.
fn levels_of(universe: &Universe, space: &Level) -> Levels {
    // A universe from a save can have stored cells too.
    let stored = universe.stashed_cells().iter().map(|(cell, _)| *cell);
    let cells = universe.active_cell_ids().into_iter().chain(stored);
    let level = |cell: CellId| {
        let is_inside =
            (universe.frames().get(&cell)).is_some_and(|frame| frame.kind == CellKind::Interior);
        level_for(if is_inside { ABOARD } else { SPACE }, space)
    };
    let levels = cells.map(|cell| (cell, level(cell)));
    // With two levels from the beginning, a session does not count as one with a single
    // module.
    let first = [(ABOARD, level_for(ABOARD, space))];
    first.into_iter().chain(levels).collect()
}

fn address(nth: usize) -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], 4_000 + nth as u16))
}

/// The universe of the second server. Nobody is in it.
fn other_universe(first: &Universe, level: &Level) -> Result<Universe, String> {
    let mut root = CellFrame::root(SPACE).of_kind(CellKind::Space);
    (root.gravity, root.medium) = (GravityField::ZeroG, Medium::Vacuum);
    let clock = first.campaign().clock;
    let mut other = Universe::of_server(Beginning {
        share: IdShare { nth: 1, of: 2 },
        clock: (clock.tick, clock.time_ms),
        max_active_cells: 5,
        seats: 2,
        root,
        level: level.clone(),
        config: WorldConfig::one_seat(),
        rules: Arc::new(RuleBook::defaults()),
    })?;
    other.set_space_lives(true);
    other.set_home_in_space(Some(Origin::At(id(TATOOINE))));
    other.set_elsewhere(BTreeMap::from([(id(DANTOOINE_SYSTEM), 0)]));
    Ok(other)
}

impl Servers {
    /// The ship is far enough away from Dantooine to jump, and both players have joined.
    /// `knows_ships` says whether the second server can take the ship.
    fn begin(knows_ships: bool) -> Result<Self, String> {
        Self::begin_with(knows_ships, false)
    }

    /// The same. `keeps_seats` says whether the characters belong to their players for good, as
    /// on `kjk-server`.
    fn begin_with(knows_ships: bool, keeps_seats: bool) -> Result<Self, String> {
        let mut trip = Trip::new(true)?;
        trip.leaves_well()?;
        let (ship, level) = (trip.ship, trip.drive.level.clone());
        let mut own = trip.drive.universe;
        let share = IdShare { nth: 0, of: 2 };
        own.join_server(share).map_err(|why| why.to_string())?;
        own.set_elsewhere(BTreeMap::from([(id(TATOO_SYSTEM), 1)]));
        let other = other_universe(&own, &level)?;

        let mut servers = Self {
            rigs: Vec::new(),
            came: Default::default(),
            disk: Disk::default(),
            databases: Default::default(),
            ship,
            space: level,
            knows_ships,
            keeps_seats,
        };
        for (nth, universe) in [own, other].into_iter().enumerate() {
            let rig = servers.start(nth, universe)?;
            servers.rigs.push(rig);
        }
        servers.rigs[0].gather(2);
        servers.rigs[0].wait_for("everybody has the ship", |rig| {
            [PILOT, GUEST]
                .iter()
                .all(|seat| rig.is_live(seat.0, ABOARD))
        });
        // The second server had to wait meanwhile.
        let late_us = servers.rigs[0].now.since(servers.rigs[1].now);
        servers.rigs[1].run(late_us as f64 / 1e6);
        Ok(servers)
    }

    /// Starts the server `nth` with `universe`. The seats of its players are kept.
    fn start(&self, nth: usize, mut universe: Universe) -> Result<Rig, String> {
        universe.set_portals_wait(true);
        let handoffs = Handoffs::new(Arc::clone(&self.disk));
        let mut kept = Vec::new();
        let mut database = Arc::clone(&self.databases[nth]);
        let claim = database.claim(nth as u16).map_err(|why| why.to_string())?;
        // Those who left with a ship have no character here.
        let guests = claim.guests.iter();
        let guests = guests.filter(|guest| universe.seat_cell(guest.seat).is_some());
        kept.extend(guests.map(|guest| (guest.seat, guest.key)));
        kept.extend(handoffs.arrived(&universe).map_err(|why| why.to_string())?);
        let ferry = Ferry::start(handoffs, &universe).map_err(|why| why.to_string())?;
        let mut rig = Rig::begin(Begun {
            seats: 2,
            link: crew::line(),
            levels: levels_of(&universe, &self.space),
            universe,
            cells: Box::new(Sky {
                space: self.space.clone(),
                came: Arc::clone(&self.came[nth]),
                knows_ships: self.knows_ships || nth == 0,
            }),
            added: AddedInterest::default(),
        });
        if self.keeps_seats {
            rig.server.without_host();
            rig.host = rig.host.keeping_seats(true);
        }
        for (seat, key) in kept {
            let until = match self.keeps_seats {
                true => FOR_GOOD,
                false => rig.now.plus(30_000_000),
            };
            if !rig.server.reserve(seat, key, until) {
                return Err(format!("{seat:?} is not free after the start"));
            }
        }
        let addresses = BTreeMap::from([(1 - nth as u16, address(1 - nth))]);
        rig.host.sail_with(ferry, addresses);
        rig.remember_gone(&claim.gone);
        let known = keeper::load(&claim).map_err(|why| why.to_string())?;
        let known = known.map(|(_, known)| known);
        let writer = Writer::new(Box::new(database), nth as u16, &claim, known);
        let pace = Pace {
            most: 125,
            ..Pace::default()
        };
        rig.save_with(Keeper::start(writer, pace));
        Ok(rig)
    }

    /// The server `nth` stops at once and starts again from its last save. Its players try to
    /// come back. The answer is how many ticks are lost.
    fn restart(&mut self, nth: usize) -> Result<u64, String> {
        let old = self.rigs.remove(nth);
        let tick = old.host.tick();
        let tokens: Vec<_> = old.guests.iter().map(|one| one.client.token).collect();
        drop(old);
        let mut database = Arc::clone(&self.databases[nth]);
        let claim = database.claim(nth as u16);
        let claim = claim.map_err(|why| why.to_string())?;
        let loaded = keeper::load(&claim).map_err(|why| why.to_string())?;
        let (head, _) = loaded.ok_or("the server was never saved")?;
        let space = self.space.clone();
        let level = |cell| {
            let kind = head.frames.get(&cell).map(|frame| frame.kind);
            let is_inside = kind == Some(CellKind::Interior);
            level_for(if is_inside { ABOARD } else { SPACE }, &space)
        };
        let loaded = Universe::from_head(&head, level, UniverseLoadPolicy::default());
        let mut universe = loaded.map_err(|why| why.to_string())?.universe;
        let other = [TATOO_SYSTEM, DANTOOINE_SYSTEM][nth];
        universe.set_elsewhere(BTreeMap::from([(id(other), 1 - nth as u16)]));
        let lost = tick.saturating_sub(universe.campaign().clock.tick);
        let mut handoffs = Handoffs::new(Arc::clone(&self.disk));
        // Only the inside of the ship comes with a handoff.
        let mut levels = |_: CellId, _: &str| level_for(ABOARD, &space);
        let stranded = handoffs.recover(&mut universe, &mut levels);
        if !stranded.map_err(|why| why.to_string())?.is_empty() {
            return Err("somebody was left behind".to_string());
        }
        let mut rig = self.start(nth, universe)?;
        for token in tokens {
            rig.join_with(token);
        }
        self.rigs.insert(nth, rig);
        Ok(lost)
    }

    fn jump(&mut self) {
        let order = TravelOrder::Go(Goal::Jump(id(TATOO_SYSTEM)));
        let pilot = &mut self.rigs[0].guests[usize::from(PILOT.0)];
        pilot.client.act(Action::OrderTravel(order));
    }

    /// Both servers run until `is_so`. A player who was sent away joins the other server.
    fn until(
        &mut self,
        what: &str,
        seconds: f64,
        is_so: impl Fn(&Self) -> bool,
    ) -> Result<f64, String> {
        let turns = (seconds / TURN_S) as u32;
        for turn in 0..turns {
            for rig in &mut self.rigs {
                rig.run(TURN_S);
            }
            for nth in 0..2 {
                let guests = &self.rigs[nth].guests;
                let Some(at) = guests.iter().position(|one| one.client.moved.is_some()) else {
                    continue;
                };
                let old = self.rigs[nth].let_go(at);
                let to = (0..2).find(|nth| old.client.moved == Some(address(*nth)));
                let to = to.ok_or("the server has a wrong address")?;
                let wrong = (&old.seen.faults, &old.client.cells.errors);
                if !(wrong.0.is_empty() && wrong.1.is_empty()) {
                    return Err(format!("wrong on the old server: {wrong:?}"));
                }
                self.rigs[to].join_with(old.client.token);
            }
            for (rig, came) in self.rigs.iter_mut().zip(&self.came) {
                let mut came = came.lock().map_err(|_| "a server panicked")?;
                for (cell, level) in std::mem::take(&mut *came) {
                    rig.learn(cell, level);
                }
            }
            if is_so(self) {
                return Ok(f64::from(turn) * TURN_S);
            }
        }
        Err(format!(
            "not within {seconds} s: {what}. {:?} {:?}, wrong {:?}",
            self.passages(0),
            self.passages(1),
            self.rigs.iter().map(Rig::faults).collect::<Vec<_>>()
        ))
    }

    fn passages(&self, nth: usize) -> Vec<Passage> {
        let events = self.rigs[nth].host_events.iter();
        let passages = events.filter_map(|event| match event {
            HostEvent::Ship { what, .. } => Some(what.clone()),
            _ => None,
        });
        passages.collect()
    }

    /// How many players have a character on the server `nth` and see it.
    fn players(&self, nth: usize) -> usize {
        let rig = &self.rigs[nth];
        let guests = rig.guests.iter().filter(|guest| {
            let seat = guest.client.seat;
            seat.is_some_and(|seat| rig.home(seat.0).is_some())
                && guest.client.home().is_some()
                && guest.client.home() == seat.and_then(|seat| rig.home(seat.0))
        });
        guests.count()
    }

    /// The jump of the ship, as the server `nth` has it.
    fn is_in_jump(&self, nth: usize) -> Option<bool> {
        let rig = &self.rigs[nth];
        let cells = rig.host.active().iter();
        let mut ships = cells.filter_map(|cell| crew::craft_in(rig.world(*cell)?, self.ship));
        ships.next().map(|ship| ship.travel.is_some())
    }

    fn files(&self) -> usize {
        let names = self.disk.names();
        names.map_or(usize::MAX, |names| names.len())
    }

    /// Whether a file of a handoff has this ending.
    fn has_file(&self, ending: &str) -> bool {
        let names = self.disk.names();
        names.is_ok_and(|names| names.iter().any(|name| name.ends_with(ending)))
    }

    /// Checks both sessions, as `Rig::end` does it.
    fn judge(&self) -> (bool, String) {
        let judged: Vec<_> = self.rigs.iter().map(Rig::judge).collect();
        let is_right = (judged.iter())
            .all(|judged| judged.faults.is_empty() && judged.differ.is_empty())
            && judged.iter().any(|judged| judged.compared > 0);
        (is_right, format!("{}; {}", judged[0], judged[1]))
    }
}

/// The hosts hand the ship over, and both players follow it.
fn a_crew_follows() -> Result<String, String> {
    let mut servers = Servers::begin(true)?;
    servers.jump();
    let left_s = servers.until("the ship leaves", 30.0, |servers| {
        !servers.passages(0).is_empty()
    })?;
    let there_s = servers.until("the players are on the other server", 30.0, |servers| {
        servers.players(1) == 2 && servers.rigs[0].guests.is_empty()
    })?;
    let was_in_jump = servers.is_in_jump(1);
    let tokens = servers.rigs[1].guests.iter().map(|one| one.client.seat);
    let seats: BTreeSet<_> = tokens.flatten().collect();
    let out_s = servers.until("the ship comes out of its jump", 200.0, |servers| {
        servers.is_in_jump(1) == Some(false)
    })?;
    // Each universe is saved once more, so both know that the ship is on the second server.
    servers.until("both servers forget the handoff", 10.0, |servers| {
        servers.files() == 0
    })?;
    let lives = servers.players(1);
    let gone = servers.is_in_jump(0).is_none();
    let commits = servers.databases.iter().map(|one| {
        let claim = Arc::clone(one).claim(0);
        claim.map_or(0, |claim| claim.rows.len())
    });
    let commits: usize = commits.sum();
    let (is_right, detail) = servers.judge();
    // Only when the ship comes to a cell or leaves it does the cell need the others.
    let cells = servers.rigs.iter().map(Rig::judge_cells);
    let (mut ticks, mut missing, mut wrong) = (0, 0, Vec::new());
    for (had, less, found) in cells {
        ticks += had;
        missing += less;
        wrong.extend(found);
    }
    check(
        missing <= 6
            && wrong.is_empty()
            && is_right
            && was_in_jump == Some(true)
            && seats.len() == 2
            && lives == 2
            && gone,
        format!(
            "the ship left {left_s:.1} s after the order, and both players had it again {there_s:.2} s later, in a jump {was_in_jump:?}, in the seats {seats:?}. It came out of the jump {out_s:.1} s after that with {lives} players. It is gone from the first server: {gone}. {commits} rows are saved. {detail}. The recordings of single cells have all but {missing} of {ticks} ticks, wrong: {wrong:?}"
        ),
    )
}

/// A player leaves the game on the second server and comes back a good minute later. This player
/// only knows the address of the first server, which has started again meanwhile. It still sends
/// the player to the character on the second server.
fn a_player_comes_back_late() -> Result<String, String> {
    let mut servers = Servers::begin_with(true, true)?;
    servers.jump();
    servers.until("the players are on the other server", 60.0, |servers| {
        servers.players(1) == 2 && servers.rigs[0].guests.is_empty()
    })?;
    let seat = servers.rigs[1].guests[0].client.seat;
    let seat = seat.ok_or("the first player has no seat")?;
    let character = |servers: &Servers| {
        let rig = &servers.rigs[1];
        Some(rig.world(rig.home(seat.0)?)?.body(seat)?.id)
    };
    let before = character(&servers);
    servers.rigs[1].leave(0);
    let token = servers.rigs[1].let_go(0).client.token;
    let until = servers.rigs[0].now.plus(SENT_AWAY_US + 5_000_000);
    servers.until("a good minute is over", 90.0, |servers| {
        servers.rigs[0].now >= until && servers.files() == 0
    })?;
    servers.restart(0)?;
    servers.rigs[0].join_with(token);
    let back_s = servers.until("the player is back", 30.0, |servers| {
        servers.players(1) == 2 && servers.rigs[0].guests.is_empty()
    })?;
    let has_new = servers.rigs[0].home(0).is_some() || servers.rigs[0].home(1).is_some();
    let is_same = before.is_some() && before == character(&servers);
    let (is_right, detail) = servers.judge();
    check(
        is_right && is_same && !has_new,
        format!(
            "the first server sent the player to the second one, and the player had the character {back_s:.2} s later. It is the same character: {is_same}. The first server made a new one: {has_new}. {detail}"
        ),
    )
}

/// The second server cannot take the ship, so it comes back to its players, who stayed.
fn a_ship_comes_back() -> Result<String, String> {
    let mut servers = Servers::begin(false)?;
    servers.jump();
    let back_s = servers.until("the ship is back", 60.0, |servers| {
        servers.passages(0).contains(&Passage::Returned)
    })?;
    let seen_s = servers.until("the players see the ship again", 10.0, |servers| {
        servers.players(0) == 2
    })?;
    let was_told = matches!(servers.passages(1)[..], [Passage::TurnedDown { .. }]);
    let (is_right, detail) = servers.judge();
    check(
        is_right && was_told && servers.rigs[1].guests.is_empty(),
        format!(
            "the ship was back {back_s:.1} s after the order, and the players saw it {seen_s:.2} s later. {detail}"
        ),
    )
}

/// The second server takes the ship and loses its universe before it has saved that. The next
/// process has the universe already when the answer of the old one gets to the disk, and it
/// cannot take the ship. So the ship comes back, and its players have never been sent away.
fn an_answer_without_a_save() -> Result<String, String> {
    let mut servers = Servers::begin(true)?;
    let set = |servers: &Servers, is_broken| match servers.disk.lock() {
        Ok(mut disk) => {
            disk.is_broken = is_broken;
            Ok(())
        }
        Err(_) => Err("a server panicked"),
    };
    servers.jump();
    servers.until("the other server can see the ship", 30.0, |servers| {
        servers.has_file(".ship")
    })?;
    set(&servers, true)?;
    servers.until("the ship arrives", 10.0, |servers| {
        !servers.passages(1).is_empty()
    })?;
    servers.knows_ships = false;
    servers.restart(1)?;
    set(&servers, false)?;
    let mut late = Handoffs::new(Arc::clone(&servers.disk));
    let id = *(late.all().map_err(|why| why.to_string())?.first()).ok_or("no ship is there")?;
    let left = late.read(id).map_err(|why| why.to_string())?.left;
    (late.store_taken(id, &left)).map_err(|why| why.to_string())?;
    let back_s = servers.until("the ship is back", 60.0, |servers| {
        servers.passages(0).contains(&Passage::Returned)
    })?;
    let seen_s = servers.until("the players see the ship again", 10.0, |servers| {
        servers.players(0) == 2
    })?;
    let was_told = matches!(servers.passages(1)[..], [Passage::TurnedDown { .. }]);
    let (is_right, detail) = servers.judge();
    check(
        is_right && was_told && servers.rigs[1].guests.is_empty(),
        format!(
            "the ship was back {back_s:.1} s after the late answer, and the players saw it {seen_s:.2} s later. {detail}"
        ),
    )
}

/// The disk does not work when the ship leaves. It comes back at once, and it leaves when the
/// disk works again.
fn a_broken_disk() -> Result<String, String> {
    let mut servers = Servers::begin(true)?;
    let set = |servers: &Servers, is_broken| {
        if let Ok(mut disk) = servers.disk.lock() {
            disk.is_broken = is_broken;
        }
    };
    set(&servers, true);
    servers.jump();
    servers.until("the ship is back", 30.0, |servers| {
        servers.passages(0).contains(&Passage::Returned)
    })?;
    let is_told = (servers.rigs[0].host_events.iter())
        .any(|event| matches!(event, HostEvent::NoStore { .. }));
    servers.until("the players see the ship again", 10.0, |servers| {
        servers.players(0) == 2
    })?;
    set(&servers, false);
    let after_s = servers.until("the players are on the other server", 30.0, |servers| {
        servers.players(1) == 2 && servers.rigs[0].guests.is_empty()
    })?;
    let (is_right, detail) = servers.judge();
    check(
        is_right && is_told,
        format!(
            "the host said that the disk does not work: {is_told}. The players were on the other server {after_s:.1} s after the disk worked again. {detail}"
        ),
    )
}

/// The second server stops when the ship has just arrived. With `is_answered`, its answer is
/// on the disk already.
fn a_server_that_stops(is_answered: bool) -> Result<String, String> {
    let mut servers = Servers::begin(true)?;
    servers.jump();
    servers.until("the ship leaves", 30.0, |servers| {
        !servers.passages(0).is_empty()
    })?;
    servers.until("the other server can see the ship", 10.0, |servers| {
        servers.has_file(".ship")
    })?;
    servers
        .disk
        .lock()
        .map_err(|_| "a server panicked")?
        .is_broken = !is_answered;
    servers.until("the ship arrives", 10.0, |servers| {
        !servers.passages(1).is_empty()
    })?;
    let lost = servers.restart(1)?;
    let answers = servers.files() - 1;
    servers
        .disk
        .lock()
        .map_err(|_| "a server panicked")?
        .is_broken = false;
    let has_ship = servers.rigs[1].host.active().len() > 1;
    let there_s = servers.until("the players are on the other server", 30.0, |servers| {
        servers.players(1) == 2 && servers.rigs[0].guests.is_empty()
    })?;
    let guests = servers.rigs[1].guests.iter();
    let seats: BTreeSet<_> = guests.filter_map(|one| one.client.seat).collect();
    servers.until("both servers forget the handoff", 10.0, |servers| {
        servers.files() == 0
    })?;
    let gone = servers.is_in_jump(0).is_none();
    let there = servers.is_in_jump(1) == Some(true);
    let (is_right, detail) = servers.judge();
    check(
        is_right
            && lost > 0
            && answers == usize::from(is_answered)
            && has_ship == is_answered
            && seats.len() == 2
            && gone
            && there,
        format!(
            "the second server lost {lost} ticks, and {answers} answers were on the disk. It began with the ship: {has_ship}. Both players had the ship again {there_s:.2} s later, in the seats {seats:?}. The ship is on the first server {}, and on the second one {there}. {detail}",
            !gone
        ),
    )
}

/// The first server stops when the ship has just left and no save knows it yet. Then the ship
/// has never left, and it does so once more.
fn a_stop_before_the_save() -> Result<String, String> {
    let mut servers = Servers::begin(true)?;
    servers.jump();
    servers.until("the ship waits for the save", 30.0, |servers| {
        servers.has_file(".held")
    })?;
    let lost = servers.restart(0)?;
    let (files, has_ship) = (servers.files(), servers.rigs[0].host.active().len() > 1);
    let there_s = servers.until("the players are on the other server", 60.0, |servers| {
        servers.players(1) == 2 && servers.rigs[0].guests.is_empty()
    })?;
    servers.until("both servers forget the handoff", 10.0, |servers| {
        servers.files() == 0
    })?;
    let gone = servers.is_in_jump(0).is_none();
    let there = servers.is_in_jump(1) == Some(true);
    let (is_right, detail) = servers.judge();
    check(
        is_right && files == 0 && has_ship && gone && there,
        format!(
            "the first server lost {lost} ticks and had the ship again: {has_ship}. {files} files of it were left. Both players were on the other server {there_s:.2} s later. {detail}"
        ),
    )
}

/// The first server stops before its players hear where their ship is, and both servers have
/// forgotten the handoff already. The players come back to the first server, and it still knows
/// where they belong.
fn a_stop_before_the_players_know() -> Result<String, String> {
    let mut servers = Servers::begin(true)?;
    servers.jump();
    servers.until("the ship leaves", 30.0, |servers| {
        !servers.passages(0).is_empty()
    })?;
    for guest in &mut servers.rigs[0].guests {
        guest.line.cut = true;
    }
    servers.until("both servers forget the handoff", 20.0, |servers| {
        servers.files() == 0 && !servers.passages(1).is_empty()
    })?;
    // Their old seats can be those of other players in the next moment.
    let claim = Arc::clone(&servers.databases[0]).claim(0);
    let claim = claim.map_err(|why| why.to_string())?;
    let both = claim.guests.iter();
    let both = both.filter(|guest| claim.gone.iter().any(|gone| gone.key == guest.key));
    let (both, gone) = (both.count(), claim.gone.len());
    servers.restart(0)?;
    let there_s = servers.until("the players are on the other server", 30.0, |servers| {
        servers.players(1) == 2 && servers.rigs[0].guests.is_empty()
    })?;
    let new = servers.rigs[0].home(0).is_some() || servers.rigs[0].home(1).is_some();
    let (is_right, detail) = servers.judge();
    check(
        is_right && !new && gone == 2 && both == 0,
        format!(
            "the save has {gone} players who left, and {both} of them still have a seat in it. Both players had their ship again {there_s:.2} s after the first server started again, and nobody got a new character there: {}. {detail}",
            !new
        ),
    )
}

/// A server stops at each moment in which a ship can be lost or doubled.
pub fn stops() -> Checks {
    vec![
        (
            "two servers and a stop before the save",
            a_stop_before_the_save(),
        ),
        (
            "two servers and a stop before the players know",
            a_stop_before_the_players_know(),
        ),
        (
            "two servers and a stop after the answer",
            a_server_that_stops(true),
        ),
        (
            "two servers and a stop before the answer",
            a_server_that_stops(false),
        ),
        (
            "two servers and an answer without a save",
            an_answer_without_a_save(),
        ),
    ]
}

pub fn probes() -> Checks {
    let mut checks = stops();
    checks.extend([
        (
            "two servers and a crew that follows its ship",
            a_crew_follows(),
        ),
        (
            "two servers and a ship that is turned down",
            a_ship_comes_back(),
        ),
        ("two servers and a broken disk", a_broken_disk()),
        (
            "two servers and a player who comes back late",
            a_player_comes_back_late(),
        ),
    ]);
    checks
}
