//! Checks of ships whose journey ends in a universe of another server.
//!
//! Each star system or area can be in a process of its own. A ship that jumps to a star
//! system of another process goes there while it is in hyperspace, and one that lands or takes
//! off goes there on its way between space and the area. The journey has to be the same as in
//! one universe that has both places.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use sim::action::Action;
use sim::probe::{Checks, check};
use sim::{
    Beginning, Command, Level, Origin, RecordedCellLifecycle, RuleBook, Seat, StepReason,
    TickInput, TravelStep, Universe, UniverseHead, UniverseLoadPolicy, UniverseRecording,
    WorldConfig,
};
use sim_core::universe::{CellFrame, CellKind, GravityField};
use sim_core::{CellId, IdShare, InternId, Medium};
use sim_world::craft::Presence;
use sim_world::travel::{Goal, Travel};
use universe_host::handoff::{Handoffs, Memory};

use crate::docks::ABOARD;
use crate::landing::SITE;
use crate::travel::{
    DANTOOINE, DANTOOINE_KM, DANTOOINE_SYSTEM, FIELD, GUEST, LANE, PILOT, TATOO_SYSTEM, TATOOINE,
    TATOOINE_KM, Trip, id, level_for,
};
use crate::{CELL as SPACE, TICK_MS, TICKS_A_SECOND, ahead};

/// The ship is in no universe for so many ticks.
const GAP: u64 = 12;

/// The universe that does not have the ship.
struct Side {
    universe: Universe,
    record: UniverseRecording,
    done: Vec<RecordedCellLifecycle>,
}

impl Side {
    fn step(&mut self, tick: u64) {
        let input = TickInput::default();
        let step = (self.universe).step(tick, &input, TICK_MS, StepReason::Authority);
        let done = std::mem::take(&mut self.done);
        self.record.push_tick(tick, TICK_MS, input, done, &step);
    }
}

/// A trip through the universes of two servers. Without the other one, the first universe has
/// every place.
struct Servers {
    trip: Trip,
    other: Option<Rc<RefCell<Side>>>,
    post: Handoffs<Memory>,
    /// Both universes are saved and loaded at each change.
    is_saved: bool,
}

/// What the second universe begins with.
struct Second {
    root: CellFrame,
    level: Level,
    /// What the middle of its first cell is.
    home: InternId,
    /// The place that it has, and the one of the first universe.
    places: [InternId; 2],
}

impl Servers {
    fn alone(trip: Trip) -> Self {
        Self {
            trip,
            other: None,
            post: Handoffs::new(Memory::default()),
            is_saved: false,
        }
    }

    fn two(mut trip: Trip, second: Second) -> Result<Self, String> {
        let own = &mut trip.drive.universe;
        let share = |nth| IdShare { nth, of: 2 };
        own.join_server(share(0)).map_err(|why| why.to_string())?;
        own.set_elsewhere(BTreeMap::from([(second.places[0], 1)]));
        let clock = own.campaign().clock;
        let mut other = Universe::of_server(Beginning {
            share: share(1),
            clock: (clock.tick, clock.time_ms),
            max_active_cells: 5,
            seats: 2,
            root: second.root,
            level: second.level,
            config: WorldConfig::one_seat(),
            rules: Arc::new(RuleBook::defaults()),
        })?;
        other.set_space_lives(true);
        other.set_home_in_space(Some(Origin::At(second.home)));
        other.set_elsewhere(BTreeMap::from([(second.places[1], 0)]));
        trip.recording = Some(UniverseRecording::start(&mut trip.drive.universe));
        let side = Rc::new(RefCell::new(Side {
            record: UniverseRecording::start(&mut other),
            universe: other,
            done: Vec::new(),
        }));
        let steps = Rc::clone(&side);
        trip.after = Some(Box::new(move |universe, _| {
            steps.borrow_mut().step(universe.campaign().clock.tick);
            Ok(())
        }));
        Ok(Self {
            other: Some(side),
            ..Self::alone(trip)
        })
    }

    /// Two universes, of which the second one has Tatooine.
    fn to_tatooine(trip: Trip) -> Result<Self, String> {
        let mut root = CellFrame::root(SPACE).of_kind(CellKind::Space);
        (root.gravity, root.medium) = (GravityField::ZeroG, Medium::Vacuum);
        let level = trip.drive.level.clone();
        let second = Second {
            root,
            level,
            home: id(TATOOINE),
            places: [TATOO_SYSTEM, DANTOOINE_SYSTEM].map(id),
        };
        Self::two(trip, second)
    }

    /// Two universes, of which the second one has the area on the ground of Dantooine.
    fn to_the_field(trip: Trip) -> Result<Self, String> {
        let second = Second {
            root: CellFrame::root(FIELD),
            level: level_for(FIELD, &trip.drive.level),
            home: id(DANTOOINE),
            places: [SITE, DANTOOINE_SYSTEM].map(id),
        };
        Self::two(trip, second)
    }

    /// The host sees that the ship leaves for the other universe, and hands it off. After
    /// some ticks it is there. In one universe the ship flies on.
    fn hands_over(&mut self) -> Result<(), String> {
        let trip = &mut self.trip;
        let Some(other) = &self.other else {
            return trip.fly(Command::default(), GAP as f32 / TICKS_A_SECOND as f32);
        };
        let level = trip.drive.level.clone();
        let mut levels = |cell: CellId, _: &str| level_for(cell, &level);
        let own = &mut trip.drive.universe;
        let bound = own.bound_elsewhere();
        let [(lead, to)] = bound[..] else {
            return Err(format!("{bound:?} leave for the other universe"));
        };
        let sent = self.post.send(own, lead, to, &mut levels);
        let sent = sent.map_err(|why| why.to_string())?;
        (trip.lifecycle).push(RecordedCellLifecycle::HandOff { lead, to });
        if own.entity_cell(lead).is_some() || !own.bound_elsewhere().is_empty() {
            return Err("the ship is still in the old universe".to_string());
        }
        let mut other = other.borrow_mut();
        for _ in 0..GAP {
            trip.drive.tick += 1;
            let (tick, input) = (trip.drive.tick, TickInput::default());
            let own = &mut trip.drive.universe;
            let step = own.step(tick, &input, TICK_MS, StepReason::Authority);
            let done = std::mem::take(&mut trip.lifecycle);
            let recording = trip.recording.as_mut().ok_or("no recording")?;
            recording.push_tick(tick, TICK_MS, input, done, &step);
            other.step(tick);
        }
        let handoff = self.post.read(sent).map_err(|why| why.to_string())?;
        let mut arrival = (other.universe.arrival_of(&handoff)).map_err(|why| why.to_string())?;
        arrival.insides = vec![ABOARD];
        let came = (self.post).receive(&mut other.universe, sent, &arrival, &mut levels);
        if !came.map_err(|why| why.to_string())? {
            return Err("the ship had come before".to_string());
        }
        other.done.push(RecordedCellLifecycle::TakeIn {
            handoff: handoff.encode().into(),
            arrival: Box::new(arrival),
        });
        std::mem::swap(&mut other.universe, &mut trip.drive.universe);
        std::mem::swap(&mut other.done, &mut trip.lifecycle);
        let recording = trip.recording.as_mut().ok_or("no recording")?;
        std::mem::swap(&mut other.record, recording);
        if self.is_saved {
            trip.reload()?;
            let head = UniverseHead::decode(&other.universe.to_head().encode());
            let head = head.map_err(|error| error.to_string())?;
            let levels = |cell| level_for(cell, &level);
            let loaded = Universe::from_head(&head, levels, UniverseLoadPolicy::default());
            other.universe = loaded.map_err(|error| error.to_string())?.universe;
        }
        Ok(())
    }

    /// Replays what happened in each universe.
    fn replays(&mut self) -> Result<(), String> {
        let level = self.trip.drive.level.clone();
        let own = self.trip.recording.take().ok_or("no recording")?;
        let other = self.other.as_ref().ok_or("no other universe")?.borrow();
        for record in [&own, &other.record] {
            let record = UniverseRecording::decode(&record.encode());
            let record = record.map_err(|error| error.to_string())?;
            record.replay(|cell| level_for(cell, &level))?;
        }
        Ok(())
    }

    fn steps(&self) -> String {
        let steps = self.trip.told.iter();
        let steps: Vec<String> = steps
            .map(|(at, what)| format!("{what:?} at {at:.2} s"))
            .collect();
        steps.join(", ")
    }
}

/// The flight from Dantooine to Tatooine. Pirates pull the ship out of its first jump.
fn flies(servers: &mut Servers) -> Result<(), String> {
    servers.trip.enters_jump()?;
    servers.hands_over()?;
    let trip = &mut servers.trip;
    trip.until_told(60.0, TravelStep::Interdicted(Some(id(LANE))))?;
    trip.fly(Command::default(), 3.0)?;
    trip.goes(Goal::Jump(id(TATOOINE)))?;
    trip.until_told(10.0, TravelStep::Entered(id(TATOOINE)))?;
    if !trip.drive.universe.bound_elsewhere().is_empty() {
        return Err("the ship has to leave its universe again".to_string());
    }
    trip.until_told(120.0, TravelStep::Exited(id(TATOOINE)))?;
    trip.fly(Command::default(), 1.0)?;
    trip.is_steered()
}

/// A jump to a star system that is on another server is the same as one to a star system of
/// the own server.
fn a_jump() -> Result<String, String> {
    let play = |is_split: bool, is_saved: bool, is_backwards: bool| {
        let trip = Trip::new(true)?;
        let mut servers = match is_split {
            true => Servers::to_tatooine(trip)?,
            false => Servers::alone(trip),
        };
        servers.is_saved = is_saved;
        servers.trip.backwards = is_backwards;
        flies(&mut servers)?;
        Ok::<_, String>(servers)
    };
    let mut one = play(false, false, false)?;
    let mut two = play(true, false, false)?;
    let is_same = one.trip.told == two.trip.told;
    let high_km = [&mut one, &mut two].map(|servers| servers.trip.above(TATOOINE, TATOOINE_KM));
    let [alone_km, high_km] = high_km;
    let (alone_km, high_km) = (alone_km?, high_km?);
    let there = two.trip.drive.universe.share().nth;
    let saved = play(true, true, false)?.trip.hash == two.trip.hash;
    let backwards = play(true, false, true)?.trip.hash == two.trip.hash;
    let replayed = two.replays();
    check(
        is_same
            && there == 1
            && (alone_km - high_km).abs() < 0.01
            && two.trip.moved < 0.003
            && saved
            && backwards
            && replayed.is_ok(),
        format!(
            "{}. The same as with one server: {is_same}, {:.4} km nearer to the planet. The player inside of the ship moved by at most {:.2} mm. Equal after a load of both universes {saved}, with the cells in the other order {backwards}, in both recordings {replayed:?}",
            two.steps(),
            alone_km - high_km,
            two.trip.moved * 1_000.0
        ),
    )
}

/// A ship lands in an area that is on another server, and takes off from there.
fn a_landing() -> Result<String, String> {
    let mut servers = Servers::to_the_field(Trip::new(true)?)?;
    let site = id(SITE);
    servers.trip.goes(Goal::Land(site))?;
    let wanted = servers.trip.drive.universe.wanted_sites();
    (servers.trip).until_told(10.0, TravelStep::Descending(site))?;
    servers.hands_over()?;
    let trip = &mut servers.trip;
    trip.until_told(15.0, TravelStep::Landed(site))?;
    trip.fly(Command::default(), 2.0)?;
    let area = trip.drive.universe.entity_cell(trip.ship);
    let area = (trip.drive.universe.share().nth, area);
    trip.fly(ahead(1.0), 2.0)?;
    trip.fly(ahead(-1.0), 1.0)?;
    trip.goes(Goal::Launch)?;
    trip.until_told(15.0, TravelStep::Launched(site))?;
    servers.hands_over()?;
    let trip = &mut servers.trip;
    trip.until_told(15.0, TravelStep::Risen(id(DANTOOINE)))?;
    trip.fly(Command::default(), 1.0)?;
    trip.is_steered()?;
    let high_km = trip.above(DANTOOINE, DANTOOINE_KM)?;
    let (back, moved) = (trip.drive.universe.share().nth, trip.moved);
    let replayed = servers.replays();
    check(
        wanted.is_empty()
            && area == (1, Some(FIELD))
            && back == 0
            && (high_km - DANTOOINE_KM / 10.0).abs() < 5.0
            && moved < 0.003
            && replayed.is_ok(),
        format!(
            "{}. It stood in {area:?}, and came out {high_km:.1} km above the planet in the universe {back}. The first host was asked for the areas {wanted:?}. Equal in both recordings {replayed:?}",
            servers.steps()
        ),
    )
}

/// The ship stays in hyperspace until its players are connected to the other server, but not
/// for ever. When it comes out without them, it is as if they had lost the connection until
/// their computers have loaded the place.
fn waits() -> Result<String, String> {
    let has_player = |trip: &mut Trip| -> Result<bool, String> {
        let ship = trip.drive.universe.craft(trip.ship);
        let seats = ship.and_then(|ship| ship.seats).ok_or("the ship is gone")?;
        Ok(seats.0.iter().any(|seat| seat.player == Presence::Here))
    };
    let flight = |ready_after_s: Option<f32>| {
        let mut servers = Servers::to_tatooine(Trip::new(true)?)?;
        if let Some(other) = &servers.other {
            let universe = &mut other.borrow_mut().universe;
            universe.set_portals_wait(true);
        }
        servers.trip.enters_jump()?;
        servers.hands_over()?;
        let trip = &mut servers.trip;
        let now = |trip: &Trip| trip.drive.universe.campaign().clock.time_ms;
        let Some(Travel::Jump(jump)) = trip.travel()? else {
            return Err("the ship is in no jump".to_string());
        };
        let has_loaded = |trip: &mut Trip| -> Result<(), String> {
            let mut input = TickInput::default();
            for seat in [PILOT, GUEST] {
                let cells = [
                    ABOARD,
                    trip.drive.universe.entity_cell(trip.ship).ok_or("no")?,
                ];
                for cell in cells {
                    input.act(seat, Action::CellReady { cell, ready: true });
                }
            }
            trip.tick(&input).map(|_| ())
        };
        if let Some(seconds) = ready_after_s {
            trip.fly(Command::default(), seconds)?;
            has_loaded(trip)?;
        }
        let ready_ms = now(trip);
        trip.until_told(200.0, TravelStep::Interdicted(Some(id(LANE))))?;
        let told_ms = now(trip);
        trip.fly(Command::default(), 0.1)?;
        let at_first = has_player(trip)?;
        has_loaded(trip)?;
        trip.fly(Command::default(), 0.1)?;
        let steered = [at_first, has_player(trip)?];
        Ok((ready_ms, told_ms, jump, steered))
    };
    // The pirates wait in the middle of the way.
    let (ready_ms, told_ms, jump, usual) = flight(Some(70.0))?;
    let after_ms = told_ms - ready_ms;
    let is_late = ready_ms > (jump.since_ms + jump.until_ms) / 2;
    let (_, never_ms, jump, late) = flight(None)?;
    let over_ms = never_ms.saturating_sub(jump.until_ms);
    let most_ms = RuleBook::defaults().space.cells.handoff_wait_ms;
    check(
        is_late
            && after_ms <= 100
            && over_ms >= most_ms
            && over_ms < most_ms + 100
            && usual == [true; 2]
            && late == [false, true],
        format!(
            "the pirates came {after_ms} ms after the players were there, although their place on the way was behind the ship already: {is_late}. Without the players they came {:.1} s after the end of the jump. The players steered the ship before they had loaded the place, and after that: {late:?}. When they were there in time: {usual:?}",
            over_ms as f64 / 1_000.0
        ),
    )
}

/// Two players in two seats of the ship keep the numbers of their seats when they can.
fn seats() -> Result<String, String> {
    let mut servers = Servers::to_tatooine(Trip::new(true)?)?;
    servers.trip.enters_jump()?;
    servers.hands_over()?;
    let own = &mut servers.trip.drive.universe;
    let homes = [PILOT, GUEST].map(|seat| own.seat_cell(seat).is_some());
    let none = own.seat_cell(Seat(2));
    let cells = own.active_cell_ids().len();
    // The cell of the ship, its inside and the first cell of the universe.
    check(
        homes == [true; 2] && none.is_none() && cells == 3,
        format!("the players are in their seats {homes:?}, and the universe has {cells} cells"),
    )
}

pub fn probes() -> Checks {
    let mut checks = vec![
        ("a jump to another server", a_jump()),
        ("a landing on another server", a_landing()),
        ("a ship waits for its players", waits()),
        ("the seats of the players", seats()),
    ];
    checks.extend(crate::servers::probes());
    checks
}
