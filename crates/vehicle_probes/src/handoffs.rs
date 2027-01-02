//! Checks of ships and characters that go from one universe of a server to another.
//!
//! The server of these checks can stop at every moment at which something is written to its
//! disk. A universe that starts again has only its last save and what the disk has of the
//! ships on the way.

mod areas;
mod left_characters;

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use collision::BoxWorld;
use sim::Kind;
use sim::action::Action;
use sim::handoff::{Arrival, Handoff, HandoffId, HandoffRefused};
use sim::inventory::Item;
use sim::persona::Persona;
use sim::probe::{Checks, check};
use sim::{
    Beginning, CampaignState, Command, FIRST_OWN_CELL, Level, RecordedCellLifecycle, RuleBook,
    Seat, StepReason, TickInput, Universe, UniverseHead, UniverseLoadPolicy, UniverseRecording,
    WorldConfig, upright,
};
use sim_core::InternId;
use sim_core::campaign::{Owner, PurseId};
use sim_core::universe::{CellFrame, CellKind, GravityField};
use sim_core::{CellId, CraftPos, DetQuat, IdShare, Medium, PartInstanceId, SimId};
use sim_world::craft::{CraftState, FittedPart, RigidState};
use sim_world::travel::Travel;
use universe_host::handoff::{Crew, Failed, Folder, Handoffs, Memory, Store};
use universe_host::keeper::{self, Kept, Writer};
use universe_host::storage::{Claim, Commit, Database, DatabaseError, InMemory, Players};

use crate::docks::{ABOARD, GAP_M, INSIDE, Voyage, frame_of, level_at};
use crate::ship_areas::{DECK, HOLD, deck_named};
use crate::travel::{GUEST, PILOT, Trip, level_for};
use crate::{
    CELL as SPACE, COURIER, Drive, TICK_MS, TICKS_A_SECOND, ahead, length, soles, vehicles,
};

/// How many universes the server has.
const UNIVERSES: u16 = 3;

/// The inside of the ship in the second universe. It has another number there.
const THERE: CellId = CellId(7);

/// The inside of another ship, and the first of the cells that only take a place.
const INSIDE_OTHER: CellId = CellId(20);
/// They are behind those of the areas of ships.
const FIRST_FILLER: u32 = 24;

/// Where the ship arrives, in metres, and which way it looks then.
const ARRIVES_M: [f64; 3] = [120.0, -40.0, 15.0];
const TURNED_DEG: f32 = 90.0;

const NAME: &str = "Mira";
const XP: i32 = 4_321;
/// The number of the thing that the pilot carries.
const THING: u32 = 900;
/// The first number of those who have money and stay in their universes.
const STAYS: u32 = 900_000;

/// A lightsaber that `holder` has.
fn saber(holder: u32, slot: Option<u8>) -> Item {
    Item {
        template: "g_w_lghtsbr01".to_string(),
        holder,
        slot,
        stack: 1,
        charges: 0,
        droppable: true,
        plot: false,
        identified: true,
        infinite: false,
        non_equippable: false,
        upgrades: 5,
        fitted: Vec::new(),
    }
}

/// A disk that stops working when it has written so many times.
#[derive(Clone, Default)]
struct Meter {
    written: Rc<Cell<u32>>,
    fails_at: Rc<Cell<Option<u32>>>,
}

impl Meter {
    /// Counts one more time, which is an error when the disk does not work any longer.
    fn write(&self) -> Result<(), String> {
        let nth = self.written.get();
        self.written.set(nth + 1);
        match self.fails_at.get().is_some_and(|last| nth >= last) {
            true => Err("the disk does not work".to_string()),
            false => Ok(()),
        }
    }

    fn is_broken(&self) -> bool {
        (self.fails_at.get()).is_some_and(|last| self.written.get() > last)
    }
}

struct Disk {
    store: Box<dyn Store>,
    meter: Meter,
}

/// A database that fails with the disk. Every second time it has the commit nevertheless, and
/// only the answer is lost.
struct Faulty {
    database: Arc<Mutex<InMemory>>,
    fails: Arc<AtomicBool>,
    is_lost: bool,
}

impl Database for Faulty {
    fn claim(&mut self, universe: u16) -> Result<Claim, DatabaseError> {
        self.database.claim(universe)
    }

    fn commit(&mut self, commit: &Commit) -> Result<(), DatabaseError> {
        if self.fails.load(Ordering::Relaxed) {
            self.is_lost = !self.is_lost;
            if self.is_lost {
                self.database.commit(commit)?;
            }
            return Err(DatabaseError::Failed("the disk does not work".to_string()));
        }
        self.database.commit(commit)
    }
}

/// The database of a server, with what writes each of its universes.
struct Books {
    database: Arc<Mutex<InMemory>>,
    fails: Arc<AtomicBool>,
    writers: Vec<Writer>,
}

impl Books {
    /// The process of the universe `nth` starts, and reads its universe.
    fn open(&self, nth: usize) -> Result<(Writer, Option<UniverseHead>), String> {
        let mut database = Faulty {
            database: Arc::clone(&self.database),
            fails: Arc::clone(&self.fails),
            is_lost: false,
        };
        let claim = (database.claim(nth as u16)).map_err(|error| error.to_string())?;
        let loaded = keeper::load(&claim).map_err(|error| error.to_string())?;
        let (head, written) = loaded.unzip();
        let writer = Writer::new(Box::new(database), nth as u16, &claim, written);
        Ok((writer, head))
    }
}

impl Store for Disk {
    fn put(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        self.meter.write()?;
        self.store.put(name, bytes)
    }

    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        self.store.get(name)
    }

    fn names(&self) -> Result<Vec<String>, String> {
        self.store.names()
    }

    fn remove(&mut self, name: &str) -> Result<(), String> {
        self.meter.write()?;
        self.store.remove(name)
    }
}

/// Everybody and everything of the server, each with the universe that has it. What is on
/// the way is in the universe `ON_THE_WAY`.
type Census = BTreeMap<(&'static str, u32), Vec<u16>>;
const ON_THE_WAY: u16 = u16::MAX;

/// A ship, and those aboard, as far as it must be the same after a handoff.
#[derive(Debug, Clone, PartialEq)]
struct Look {
    parts: Vec<FittedPart>,
    hull: i32,
    pips: [u8; 4],
    /// Who sits in the ship, by the seat.
    sit: Vec<Option<SimId>>,
    /// Where the second player stands in it, in metres.
    stands: [f32; 3],
    hit_points: Vec<i32>,
    things: Vec<(u32, Item)>,
    xp: Option<i32>,
    name: Option<String>,
}

/// Several universes in one process, with a disk.
struct Server {
    all: Vec<Universe>,
    saves: Vec<Vec<u8>>,
    post: Handoffs<Disk>,
    meter: Meter,
    space: Level,
    tick: u64,
    ship: SimId,
    pilot: SimId,
    guest: SimId,
    /// Gives each inside that arrives a number of its own.
    next_inside: u32,
    /// Everybody and everything that must be there exactly once.
    known: BTreeSet<u32>,
    /// The items that are aboard the ship. The pilot is there too.
    things: Vec<u32>,
    /// Whether the inside of the ship is made of areas of the game.
    has_areas: bool,
    /// Without it a universe is saved as one file.
    books: Option<Books>,
}

/// The level of `cell`, by the name of its module.
fn levels(space: &Level) -> impl FnMut(CellId, &str) -> Level {
    |_, name| match name {
        "inside" => level_at(ABOARD, space, space.vehicles()),
        _ => deck_named(name).map_or_else(|| space.clone(), |deck| level_for(deck, space)),
    }
}

/// The level of `cell`, by its number.
fn level_by_number(cell: CellId, space: &Level) -> Level {
    match cell {
        SPACE => space.clone(),
        DECK | HOLD => level_for(cell, space),
        _ if cell.0 >= FIRST_OWN_CELL => space.clone(),
        _ => level_at(ABOARD, space, space.vehicles()),
    }
}

fn void(cell: CellId) -> CellFrame {
    let mut frame = CellFrame::root(cell).of_kind(CellKind::Space);
    (frame.gravity, frame.medium) = (GravityField::ZeroG, Medium::Vacuum);
    frame
}

/// The universe `nth` of a server, which begins empty.
fn empty(nth: u16, level: &Level, clock: (u64, u64)) -> Result<Universe, String> {
    Universe::of_server(Beginning {
        share: IdShare { nth, of: UNIVERSES },
        clock,
        max_active_cells: 6,
        seats: 2,
        root: void(SPACE),
        level: level.clone(),
        config: WorldConfig::one_seat(),
        rules: Arc::new(RuleBook::defaults()),
    })
}

/// The players who have a character in `universe`.
fn players(universe: &Universe) -> Vec<Seat> {
    let seats = (0..4).map(Seat);
    seats
        .filter(|seat| universe.seat_cell(*seat).is_some())
        .collect()
}

fn clock(universe: &Universe) -> (u64, u64) {
    let clock = universe.campaign().clock;
    (clock.tick, clock.time_ms)
}

fn body_of(universe: &mut Universe, seat: Seat) -> Option<SimId> {
    let cell = universe.seat_cell(seat)?;
    Some(universe.cell_mut(cell)?.snapshot().body(seat)?.id)
}

/// The money of everybody in `universe`.
fn purses(universe: &Universe) -> i64 {
    universe.campaign().scripts.mods.money.values().sum()
}

/// The purse of somebody who never goes anywhere, and the purse of a ship.
const fn stays(nth: usize) -> PurseId {
    purse(SimId(STAYS + nth as u32))
}

const fn purse(who: SimId) -> PurseId {
    PurseId {
        owner: Owner::Holder(who),
        currency: InternId(1),
    }
}

/// `amount` goes from one purse of `universe` to the other one, as far as it is there.
fn pays(universe: &mut Universe, from: PurseId, to: PurseId, amount: i64) {
    universe.change_kept(|campaign| {
        let mods = &mut campaign.scripts.mods;
        let paid = -mods.add(from, -amount);
        mods.add(to, paid);
    });
}

impl Server {
    /// A courier with a pilot and a guest aboard flies in the first of the universes.
    fn new(store: Box<dyn Store>) -> Result<Self, String> {
        Self::with(Trip::new(false)?, store)
    }

    /// The same with the courier in a jump.
    fn in_a_jump(store: Box<dyn Store>) -> Result<Self, String> {
        let mut trip = Trip::new(true)?;
        trip.enters_jump()?;
        Self::with(trip, store)
    }

    /// The ship of `trip` is in the first of the universes. The pilot has a name, some
    /// experience and a weapon, and the ship is damaged.
    fn with(trip: Trip, store: Box<dyn Store>) -> Result<Self, String> {
        let (ship, drive) = (trip.ship, trip.drive);
        let (mut first, space) = (drive.universe, drive.level);
        let mut other = |seat| body_of(&mut first, seat).ok_or("a player is gone");
        let (pilot, guest) = (other(PILOT)?, other(GUEST)?);
        let share = IdShare {
            nth: 0,
            of: UNIVERSES,
        };
        first.join_server(share).map_err(|why| why.to_string())?;
        let lives = first.space_lives();
        let cell = first.entity_cell(ship).ok_or("no ship")?;
        let cell = first.cell_mut(cell).ok_or("no cell")?;
        cell.sim_mut().change_craft(ship, |craft| {
            if let Some(systems) = &mut craft.systems {
                systems.hull -= 700;
                systems.pips = [7, 3, 3, 3];
                for part in &mut systems.parts {
                    part.integrity /= 2;
                }
            }
        });
        first.change_kept(|campaign| {
            let scripts = &mut campaign.scripts;
            scripts.xp.insert(pilot.0, XP);
            scripts.items.insert(THING, saber(pilot.0, Some(4)));
            let personas = Arc::make_mut(&mut campaign.personas);
            personas.retain(|own| own.seat != PILOT);
            personas.push(Persona {
                seat: PILOT,
                appearance: 91,
                gender: sim::persona::FEMALE,
                portrait: 12,
                name: NAME.to_string(),
            });
            personas.sort_by_key(|own| own.seat);
        });
        let now = clock(&first);
        let mut all = vec![first];
        for nth in 1..UNIVERSES {
            let mut other = empty(nth, &space, now)?;
            other.set_space_lives(lives);
            all.push(other);
        }
        let meter = Meter::default();
        let post = Handoffs::new(Disk {
            store,
            meter: meter.clone(),
        });
        let mut server = Self {
            saves: vec![Vec::new(); all.len()],
            all,
            post,
            meter,
            space,
            tick: now.0,
            ship,
            pilot,
            guest,
            next_inside: 40,
            known: BTreeSet::new(),
            things: vec![THING],
            has_areas: false,
            books: None,
        };
        server.run(1, |_| Vec::new());
        server.know();
        for nth in 0..server.all.len() {
            server.save(nth)?;
        }
        Ok(server)
    }

    /// The server as it was after its last saves, with another disk that has nothing yet.
    fn again(&self, store: Box<dyn Store>) -> Result<Self, String> {
        let meter = Meter::default();
        let post = Handoffs::new(Disk {
            store,
            meter: meter.clone(),
        });
        let mut server = Self {
            all: Vec::new(),
            saves: self.saves.clone(),
            post,
            meter,
            space: self.space.clone(),
            known: self.known.clone(),
            things: self.things.clone(),
            books: None,
            ..*self
        };
        for save in &server.saves {
            let head = UniverseHead::decode(save).map_err(|error| error.to_string())?;
            server.all.push(server.loaded(&head)?);
        }
        Ok(server)
    }

    fn loaded(&self, head: &UniverseHead) -> Result<Universe, String> {
        let level = |cell: CellId| level_by_number(cell, &self.space);
        let loaded = Universe::from_head(head, level, UniverseLoadPolicy::default());
        let mut universe = loaded.map_err(|error| error.to_string())?.universe;
        if self.has_areas {
            universe.set_moves_players(true);
        }
        Ok(universe)
    }

    /// Lets `ticks` go by in every universe. `play` is what the players do in one of them.
    fn run(&mut self, ticks: u64, play: impl Fn(usize) -> Vec<(Seat, Command)>) {
        for _ in 0..ticks {
            self.tick += 1;
            for (nth, universe) in self.all.iter_mut().enumerate() {
                // One that started again can be a tick ahead of the others.
                universe.catch_up(self.tick - 1, 0);
                let mut input = TickInput::default();
                for seat in players(universe) {
                    input.insert(seat, Command::default());
                }
                for (seat, command) in play(nth) {
                    input.insert(seat, command);
                }
                universe.step(self.tick, &input, TICK_MS, StepReason::Authority);
            }
        }
    }

    /// Writes a save of the universe `nth`, and tells the store about it.
    fn save(&mut self, nth: usize) -> Result<(), String> {
        let Some(books) = &mut self.books else {
            self.meter.write()?;
            self.saves[nth] = self.all[nth].to_head().encode();
            let marks = self.all[nth].handoffs();
            return (self.post.saved(marks)).map_err(|why| why.to_string());
        };
        let is_broken = self.meter.write().is_err();
        books.fails.store(is_broken, Ordering::Relaxed);
        match books.writers[nth].write(self.all[nth].checkpoint(), Players::default(), Vec::new()) {
            Kept::Written(entry) => (self.post.saved(&entry.handoffs)).map_err(|w| w.to_string()),
            Kept::Failed { why, .. } => Err(why),
            Kept::Superseded => Err("another process has the universe".to_string()),
        }
    }

    /// From now on the universes are written into a database.
    fn keeps_books(&mut self) -> Result<(), String> {
        let mut books = Books {
            database: Arc::default(),
            fails: Arc::default(),
            writers: Vec::new(),
        };
        for nth in 0..self.all.len() {
            let (writer, _) = books.open(nth)?;
            books.writers.push(writer);
        }
        self.books = Some(books);
        for nth in 0..self.all.len() {
            self.save(nth)?;
        }
        Ok(())
    }

    /// The process of the universe `nth` stops and starts again. The answer is who has no
    /// ship any longer.
    fn restart(&mut self, nth: usize) -> Result<Vec<SimId>, String> {
        let head = match &mut self.books {
            None => UniverseHead::decode(&self.saves[nth]).map_err(|error| error.to_string())?,
            Some(books) => {
                let (writer, head) = books.open(nth)?;
                books.writers[nth] = writer;
                head.ok_or("the database has no universe")?
            }
        };
        let mut universe = self.loaded(&head)?;
        universe.catch_up(self.tick, self.tick * u64::from(TICK_MS));
        let stranded = (self.post)
            .recover(&mut universe, &mut levels(&self.space))
            .map_err(|stuck| stuck.to_string())?;
        self.tick = self.tick.max(clock(&universe).0);
        self.all[nth] = universe;
        Ok(stranded)
    }

    fn send(&mut self, from: usize, to: usize, lead: SimId) -> Result<HandoffId, Failed> {
        let mut levels = levels(&self.space);
        (self.post).send(&mut self.all[from], lead, to as u16, &mut levels)
    }

    /// The same for a server with a database. The other universe sees the ship after the next
    /// save.
    fn hold(&mut self, from: usize, to: usize, lead: SimId) -> Result<HandoffId, Failed> {
        let old = &mut self.all[from];
        let handoff = old.hand_off(lead, to as u16)?;
        let Err(why) = self.post.hold_ship(&handoff, &Crew::new()) else {
            return Ok(handoff.id);
        };
        let mut levels = levels(&self.space);
        let inside = handoff.left.insides.first().copied();
        let level = |cell| levels(cell, if Some(cell) == inside { "inside" } else { "" });
        old.take_in(&handoff, &handoff.left, level)?;
        Err(why)
    }

    /// The money of everybody, also of those on the way.
    fn money(&self) -> Result<i64, String> {
        let mut all: i64 = self.all.iter().map(purses).sum();
        for (nth, universe) in (0..).zip(&self.all) {
            let text = |why: Failed| why.to_string();
            let mut open = self.post.waiting(universe).map_err(text)?;
            open.extend(self.post.declined(universe).map_err(text)?);
            for id in open {
                let ship = self.post.read(id).map_err(text)?;
                all += ship.money().values().sum::<i64>();
            }
            for id in self.post.held(nth).map_err(text)? {
                let ship = self.post.read_held(id).map_err(text)?;
                all += ship.money().values().sum::<i64>();
            }
        }
        Ok(all)
    }

    /// The handoff `id` arrives in the universe that it is for, a little beside the middle.
    fn receive(&mut self, id: HandoffId) -> Result<bool, Failed> {
        let handoff = self.post.read(id)?;
        let arrival = self.arrival_in(usize::from(id.to), &handoff)?;
        let mut levels = levels(&self.space);
        let new = &mut self.all[usize::from(id.to)];
        (self.post).receive(new, id, &arrival, &mut levels)
    }

    /// A place for `handoff` in the universe `nth`. A ship in a jump gets a cell of its own.
    fn arrival_in(&mut self, nth: usize, handoff: &Handoff) -> Result<Arrival, Failed> {
        let arrival = self.arrival(handoff);
        Ok(match handoff.travels {
            true => Arrival {
                insides: arrival.insides,
                ..self.all[nth].arrival_of(handoff)?
            },
            false => arrival,
        })
    }

    /// A place that nothing else has. The areas of the game have their own numbers.
    fn arrival(&mut self, handoff: &Handoff) -> Arrival {
        let insides = (handoff.insides())
            .map(|module| {
                deck_named(module).unwrap_or_else(|| {
                    self.next_inside += 1;
                    CellId(self.next_inside)
                })
            })
            .collect();
        let beside = f64::from(self.next_inside % 16) * 60.0;
        Arrival {
            cell: SPACE,
            at: CraftPos::from_metres([beside, 300.0, 0.0]).unwrap_or(handoff.left.at),
            rot: upright(TURNED_DEG),
            seats: handoff.left.seats.clone(),
            insides,
        }
    }

    /// The universe that `id` goes to does not want it.
    fn decline(&mut self, id: HandoffId) -> Result<(), Failed> {
        self.post.decline(&mut self.all[usize::from(id.to)], id)
    }

    fn take_back(&mut self, id: HandoffId) -> Result<bool, Failed> {
        let handoff = self.post.read(id)?;
        let old = &mut self.all[usize::from(id.from)];
        // The number of the inside can be in use again.
        let is_free = (handoff.left.insides.iter()).all(|cell| !old.frames().contains_key(cell));
        let elsewhere = match (is_free, handoff.travels) {
            (true, _) => None,
            (false, true) => Some(self.arrival_in(usize::from(id.from), &handoff)?),
            (false, false) => Some(Arrival {
                insides: self.arrival(&handoff).insides,
                ..handoff.left.clone()
            }),
        };
        let old = &mut self.all[usize::from(id.from)];
        let mut levels = levels(&self.space);
        (self.post).take_back(old, id, elsewhere.as_ref(), &mut levels)
    }

    /// Puts another courier with an inside into the universe `nth`. Nobody is aboard.
    fn adds_ship(&mut self, nth: usize) -> Result<SimId, String> {
        let vehicles = Arc::clone(self.space.vehicles());
        let def = vehicles.vehicle(InternId::of(COURIER));
        let def = def.ok_or("there is no courier")?;
        let at = CraftPos::from_metres([0.0, -300.0, 0.0]).ok_or("the place is out of reach")?;
        let body = RigidState::at(at, DetQuat::IDENTITY);
        let mut parts = 0;
        let craft = vehicles.new_craft(def, body, Medium::Vacuum, || {
            parts += 1;
            PartInstanceId(parts)
        });
        let universe = &mut self.all[nth];
        let ship = universe.spawn_craft_in_cell(SPACE, &craft);
        let ship = ship.ok_or("no number is left")?;
        let (frame, level) = (frame_of(INSIDE_OTHER, ship), self.space.clone());
        let level = level_at(ABOARD, &level, level.vehicles());
        universe.activate_cell(INSIDE_OTHER, frame, level, WorldConfig::one_seat())?;
        Ok(ship)
    }

    /// Lets the universe `nth` run as many cells as it can. The answer is one of the new ones,
    /// which nobody needs.
    fn fills(&mut self, nth: usize) -> Result<CellId, String> {
        let level = level_at(ABOARD, &self.space, self.space.vehicles());
        let universe = &mut self.all[nth];
        let most = usize::from(universe.mode().max_active_cells());
        let mut last = None;
        for cell in (FIRST_FILLER..).map(CellId) {
            if universe.active_cell_ids().len() >= most {
                break;
            }
            if universe.cell(cell).is_none() {
                let frame = CellFrame::root(cell);
                universe.activate_cell(cell, frame, level.clone(), WorldConfig::one_seat())?;
                last = Some(cell);
            }
        }
        last.ok_or("the universe is full already".to_string())
    }

    /// The universe that has `who`, or `ON_THE_WAY`.
    fn home_of(&mut self, who: SimId) -> Result<u16, String> {
        let census = self.census()?;
        let homes = census.get(&("one", who.0));
        homes.map(|homes| homes[0]).ok_or("it is lost".to_string())
    }

    /// Everything that is still on the way arrives where it can.
    fn finish(&mut self) -> Result<(), String> {
        self.run(1, |_| Vec::new());
        for nth in 0..self.all.len() {
            let text = |why: Failed| why.to_string();
            for id in self.post.waiting(&self.all[nth]).map_err(text)? {
                self.receive(id).map_err(text)?;
            }
            for id in self.post.declined(&self.all[nth]).map_err(text)? {
                self.take_back(id).map_err(text)?;
            }
        }
        Ok(())
    }

    /// From now on everybody who is there has to stay there.
    fn know(&mut self) {
        for universe in &mut self.all {
            for cell in universe.active_cell_ids() {
                let snapshot = universe.cell_mut(cell).map(|cell| cell.snapshot());
                let all = snapshot.iter().flat_map(|snapshot| &snapshot.entities);
                let all = all.filter(|entity| entity.kind != Kind::Wanderer);
                self.known.extend(all.map(|entity| entity.id.0));
            }
        }
    }

    /// Who and what is where. Something that is not exactly once anywhere is an error.
    fn census(&mut self) -> Result<Census, String> {
        let mut census = Census::new();
        for (nth, universe) in (0u16..).zip(&mut self.all) {
            for cell in universe.active_cell_ids() {
                let snapshot = universe.cell_mut(cell).ok_or("no cell")?.snapshot();
                // An area without a module gets creatures that come and go.
                let all = snapshot.entities.iter();
                for entity in all.filter(|entity| entity.kind != Kind::Wanderer) {
                    let found = census.entry(("one", entity.id.0)).or_default();
                    found.push(nth);
                }
            }
            for item in universe.campaign().scripts.items.keys() {
                census.entry(("a thing", *item)).or_default().push(nth);
            }
        }
        let mut under_way = Vec::new();
        for (nth, universe) in (0..).zip(&self.all) {
            let text = |why: Failed| why.to_string();
            for found in [self.post.waiting(universe), self.post.declined(universe)] {
                for id in found.map_err(text)? {
                    under_way.push(self.post.read(id).map_err(text)?);
                }
            }
            for id in self.post.held(nth).map_err(text)? {
                under_way.push(self.post.read_held(id).map_err(text)?);
            }
        }
        for handoff in under_way {
            for who in (handoff.everybody.iter()).filter(|who| self.known.contains(&who.0)) {
                let found = census.entry(("one", who.0)).or_default();
                found.push(ON_THE_WAY);
            }
            if handoff.everybody.contains(&self.pilot) {
                for thing in &self.things {
                    let found = census.entry(("a thing", *thing)).or_default();
                    found.push(ON_THE_WAY);
                }
            }
        }
        let twice = census.iter().find(|(_, homes)| homes.len() != 1);
        match twice {
            Some((what, homes)) => Err(format!("{what:?} is in the universes {homes:?}")),
            None => Ok(census),
        }
    }

    /// Whether the server has all of `before`, each exactly once.
    fn has_all(&mut self, before: &Census) -> Result<Census, String> {
        let now = self.census()?;
        let lost: Vec<_> = (before.keys())
            .filter(|one| !now.contains_key(one))
            .collect();
        let new: Vec<_> = (now.keys())
            .filter(|one| !before.contains_key(one))
            .collect();
        match lost.is_empty() && new.is_empty() {
            true => Ok(now),
            false => Err(format!("{lost:?} are lost, and {new:?} are new")),
        }
    }

    fn craft(&mut self, nth: usize) -> Result<CraftState, String> {
        self.all[nth].craft(self.ship).ok_or("no ship".to_string())
    }

    /// The ship in the universe `nth`, where the players have the seats `pilot` and `guest`.
    fn look(&mut self, nth: usize, [pilot, guest]: [Seat; 2]) -> Result<Look, String> {
        let craft = self.craft(nth)?;
        let (systems, seats) = (craft.systems, craft.seats);
        let (systems, seats) = (systems.ok_or("no systems")?, seats.ok_or("no seats")?);
        let universe = &mut self.all[nth];
        let mut hit_points = Vec::new();
        let mut stands = [f32::NAN; 3];
        for (seat, id) in [(pilot, self.pilot), (guest, self.guest)] {
            let cell = universe.seat_cell(seat).ok_or("a seat is empty")?;
            let snapshot = universe.cell_mut(cell).ok_or("no cell")?.snapshot();
            let body = snapshot.body(seat).ok_or("a player has no body")?;
            if body.id != id {
                return Err(format!("{seat:?} is {:?} and not {id:?}", body.id));
            }
            hit_points.push(body.fighter.as_ref().map_or(0, |own| own.hp));
            if seat == guest {
                stands = soles(&body.player.ok_or("the guest has no place")?);
            }
        }
        let campaign = universe.campaign();
        let things = campaign.scripts.items.held_by(self.pilot.0);
        Ok(Look {
            parts: systems.parts,
            hull: systems.hull,
            pips: systems.pips,
            sit: seats.0.iter().map(|seat| seat.occupant).collect(),
            stands,
            hit_points,
            things: things.map(|(id, item)| (id, item.clone())).collect(),
            xp: campaign.scripts.xp.get(&self.pilot.0).copied(),
            name: (campaign.personas.iter())
                .find(|own| own.seat == pilot)
                .map(|own| own.name.clone()),
        })
    }

    /// Where the ship is in its cell and how fast it is, in metres.
    fn moves(&mut self, nth: usize) -> Result<([f64; 3], [f32; 3]), String> {
        let body = self.craft(nth)?.body.ok_or("no ship")?.body;
        Ok((body.pos.metres(), body.vel))
    }
}

fn differs(what: &str, was: &Look, is: &Look) -> Result<(), String> {
    match was == is {
        true => Ok(()),
        false => Err(format!("{what} {is:?} instead of {was:?}")),
    }
}

/// A ship goes to another universe with its crew, flies there and comes back.
fn there_and_back(store: Box<dyn Store>) -> Result<String, String> {
    let text = |why: Failed| why.to_string();
    let mut server = Server::new(store)?;
    let before = server.census()?;
    server.run(2 * TICKS_A_SECOND, |_| vec![(PILOT, ahead(0.5))]);
    let own = [PILOT, GUEST];
    let was = server.look(0, own)?;
    let (_, speed) = server.moves(0)?;

    let ship = server.ship;
    let id = server.send(0, 1, ship).map_err(text)?;
    let left = [server.pilot, server.guest, ship].map(|who| server.all[0].entity_cell(who));
    let cells = server.all[0].active_cell_ids();
    if left != [None; 3] || cells != [SPACE] {
        return Err(format!("{left:?} are left, and the cells {cells:?}"));
    }
    server.has_all(&before)?;
    server.run(3, |_| Vec::new());
    let waits = server.post.waiting(&server.all[1]).map_err(text)?;
    let handoff = server.post.read(id).map_err(text)?;
    // The two players have the seats of each other there.
    let arrival = Arrival {
        cell: SPACE,
        at: CraftPos::from_metres(ARRIVES_M).ok_or("out of reach")?,
        rot: upright(TURNED_DEG),
        seats: BTreeMap::from([(PILOT, GUEST), (GUEST, PILOT)]),
        insides: vec![THERE],
    };
    let mut come = || {
        let mut levels = levels(&server.space);
        (server.post).receive(&mut server.all[1], id, &arrival, &mut levels)
    };
    let (first, second) = (come().map_err(text)?, come().map_err(text)?);
    let swapped = [GUEST, PILOT];
    differs("the ship has", &was, &server.look(1, swapped)?)?;
    let (at, vel) = server.moves(1)?;
    let off = length(std::array::from_fn(|axis| {
        (at[axis] - ARRIVES_M[axis]) as f32
    }));
    // It looked along the X axis, and it looks along the Y axis now.
    let turned = [-speed[1], speed[0], speed[2]];
    let slower = length(std::array::from_fn(|axis| vel[axis] - turned[axis]));
    server.has_all(&before)?;
    let flies = |nth| match nth {
        1 => vec![(GUEST, ahead(1.0))],
        _ => Vec::new(),
    };
    server.run(2 * TICKS_A_SECOND, flies);
    let flown = server.moves(1)?.0[1] - ARRIVES_M[1];
    differs(
        "after a flight there it has",
        &was,
        &server.look(1, swapped)?,
    )?;
    for nth in [0, 1] {
        server.save(nth)?;
    }
    let kept = server.post.store().names()?.len();

    let id = server.send(1, 0, ship).map_err(text)?;
    server.run(1, |_| Vec::new());
    let mut arrival = server.post.read(id).map_err(text)?.left;
    arrival.seats = BTreeMap::from([(GUEST, PILOT), (PILOT, GUEST)]);
    arrival.insides = vec![ABOARD];
    let mut levels = levels(&server.space);
    (server
        .post
        .receive(&mut server.all[0], id, &arrival, &mut levels))
    .map_err(text)?;
    drop(levels);
    server.run(1, |_| vec![(PILOT, ahead(1.0))]);
    differs("after its return it has", &was, &server.look(0, own)?)?;
    server.has_all(&before)?;
    for nth in [0, 1] {
        server.save(nth)?;
    }
    let kept = kept + server.post.store().names()?.len();
    check(
        waits == [id_of(0, 1)]
            && (first, second) == (true, false)
            && handoff.insides().eq(["inside"])
            && off < 0.001
            && slower < 0.01
            && flown > 50.0
            && kept == 0,
        format!(
            "the ship took {} with it in {} bytes. It arrived {:.4} m beside its place and {:.4} m/s too fast or too slow, and it flew {flown:.0} m there. The second time that it came changed nothing: {}. The disk keeps {kept} files afterwards",
            handoff.everybody.len() - 1,
            handoff.encode().len(),
            off,
            slower,
            !second,
        ),
    )
}

const fn id_of(from: u16, to: u16) -> HandoffId {
    HandoffId { from, to, nth: 0 }
}

/// The same with files in a folder. Files that are not whole are not read, and files of
/// somebody else stay.
fn in_a_folder() -> Result<String, String> {
    let at = std::env::temp_dir().join(format!("kjk_handoffs_{}", std::process::id()));
    let result = in_the_folder(&at);
    let _ = std::fs::remove_dir_all(&at);
    result
}

fn in_the_folder(at: &std::path::Path) -> Result<String, String> {
    let io = |why: std::io::Error| why.to_string();
    let text = |why: Failed| why.to_string();
    there_and_back(Box::new(Folder::open(at)?))?;
    let mut server = Server::new(Box::new(Folder::open(at)?))?;
    let before = server.census()?;
    // What a server that stopped can have left here, and a note of the owner.
    std::fs::write(at.join("0-1-5.ship.part"), b"half").map_err(io)?;
    std::fs::write(at.join("0-1-6.answer"), b"\0").map_err(io)?;
    std::fs::write(at.join("notes.txt"), b"mine").map_err(io)?;
    let ship = server.ship;
    let id = server.send(0, 1, ship).map_err(text)?;
    server.restart(0)?;
    server.restart(1)?;
    server.has_all(&before)?;
    let names = server.post.store().names()?;
    let file = at.join(format!("{id}.ship"));
    let whole = std::fs::read(&file).map_err(io)?;
    let mut broken = whole.clone();
    broken[whole.len() / 2] ^= 1;
    std::fs::write(&file, &broken).map_err(io)?;
    let refused = server.post.read(id).is_err();
    std::fs::write(&file, &whole).map_err(io)?;
    server.finish()?;
    server.has_all(&before)?;
    check(
        names == [format!("{id}.ship"), "notes.txt".to_string()] && refused,
        format!(
            "after a new start the folder has {names:?}. A damaged file was refused: {refused}"
        ),
    )
}

/// A character alone goes to another universe and walks on there.
fn on_foot() -> Result<String, String> {
    let text = |why: HandoffRefused| why.to_string();
    let area = Trip::area("field", crate::ground())?;
    let mut drive = Drive::among_cells(3, area.clone(), CellFrame::root(SPACE), 2)?;
    let share = IdShare { nth: 0, of: 2 };
    drive.universe.join_server(share).map_err(text)?;
    drive.run(Command::default(), 1.0);
    let mut there = Universe::of_server(Beginning {
        share: IdShare { nth: 1, of: 2 },
        clock: clock(&drive.universe),
        max_active_cells: 3,
        seats: 4,
        root: CellFrame::root(SPACE),
        level: area,
        config: WorldConfig::one_seat(),
        rules: Arc::new(RuleBook::defaults()),
    })?;
    let who = drive.player;
    let other = body_of(&mut drive.universe, GUEST).ok_or("the other one is gone")?;
    let handoff = drive.universe.hand_off(who, 1).map_err(text)?;
    let stays = drive.universe.entity_cell(other).is_some();
    let mut tick = drive.tick;
    let mut step = |there: &mut Universe, command: Command, ticks: u64| {
        for _ in 0..ticks {
            tick += 1;
            let mut input = TickInput::default();
            input.insert(Seat(3), command);
            there.step(tick, &input, TICK_MS, StepReason::Authority);
        }
    };
    let mut arrival = handoff.left.clone();
    let height = arrival.at.metres()[2];
    arrival.at = CraftPos::from_metres([-30.0, 10.0, height]).ok_or("out of reach")?;
    arrival.rot = upright(TURNED_DEG);
    arrival.seats = BTreeMap::from([(PILOT, Seat(3))]);
    let early = there.take_in(&handoff, &arrival, |_| unreachable!());
    step(&mut there, Command::default(), 1);
    there
        .take_in(&handoff, &arrival, |_| unreachable!())
        .map_err(text)?;
    let place = |there: &mut Universe| -> Result<[f32; 3], String> {
        let snapshot = there.cell_mut(SPACE).ok_or("no cell")?.snapshot();
        let body = snapshot.body(Seat(3)).ok_or("the player did not arrive")?;
        let state = body.player.ok_or("the player has no place")?;
        (body.id == who)
            .then_some(soles(&state))
            .ok_or("it is another one".into())
    };
    let came = place(&mut there)?;
    step(&mut there, Command::default(), TICKS_A_SECOND);
    let stood = place(&mut there)?;
    step(&mut there, ahead(1.0), TICKS_A_SECOND);
    let went = place(&mut there)?;
    let moved = length(std::array::from_fn(|axis| stood[axis] - came[axis]));
    let walked = length(std::array::from_fn(|axis| went[axis] - stood[axis]));
    check(
        stays
            && early == Err(HandoffRefused::Early)
            && length([came[0] + 30.0, came[1] - 10.0, came[2]]) < 0.05
            && moved < 0.05
            && walked > 1.0,
        format!(
            "the player came to ({:.2}, {:.2}, {:.2}) m, moved {moved:.3} m while they stood for a second, and walked {walked:.1} m. The other player stayed: {stays}",
            came[0], came[1], came[2]
        ),
    )
}

/// What cannot go or come changes nothing.
fn refuses() -> Result<String, String> {
    let mut wrong = Vec::new();
    let mut said = |what: &str, is: Option<HandoffRefused>, wanted: HandoffRefused| {
        if is.as_ref() != Some(&wanted) {
            wrong.push(format!("{what} was {is:?} and not {wanted:?}"));
        }
    };
    let mut server = Server::new(Box::new(Memory::default()))?;
    let (ship, pilot) = (server.ship, server.pilot);
    let hash = |server: &mut Server| server.all[0].to_head().encode();
    let was = hash(&mut server);
    for (what, lead, to, wanted) in [
        (
            "a universe that is not there",
            ship,
            3,
            HandoffRefused::OtherUniverse,
        ),
        ("the own universe", ship, 0, HandoffRefused::OtherUniverse),
        (
            "somebody who is not there",
            SimId(77_777),
            1,
            HandoffRefused::Gone(SimId(77_777)),
        ),
        ("a pilot without the ship", pilot, 1, HandoffRefused::Bound),
    ] {
        said(what, server.all[0].hand_off(lead, to).err(), wanted);
    }
    let same = hash(&mut server) == was;

    let id = server.send(0, 1, ship).map_err(|why| why.to_string())?;
    let handoff = server.post.read(id).map_err(|why| why.to_string())?;
    server.run(1, |_| Vec::new());
    let good = server.arrival(&handoff);
    let space = server.space.clone();
    let there = server.all[1].to_head().encode();
    for (what, change, wanted) in arrivals() {
        let mut bad = good.clone();
        change(&mut bad);
        let came = server.all[1].take_in(&handoff, &bad, |cell| levels(&space)(cell, "inside"));
        said(what, came.err(), wanted);
    }
    let came = server.all[2].take_in(&handoff, &good, |cell| levels(&space)(cell, "inside"));
    said(
        "another universe",
        came.err(),
        HandoffRefused::OtherUniverse,
    );
    let same = same && server.all[1].to_head().encode() == there;

    // The ship comes back when the disk does not work.
    let mut server = Server::new(Box::new(Memory::default()))?;
    let (before, own) = (server.census()?, [PILOT, GUEST]);
    let look = server.look(0, own)?;
    server.meter.fails_at.set(Some(server.meter.written.get()));
    let failed = matches!(server.send(0, 1, ship), Err(Failed::Store(_)));
    server.meter.fails_at.set(None);
    differs("after its return it has", &look, &server.look(0, own)?)?;
    server.has_all(&before)?;

    // A docked ship stays where it is.
    let drive = Drive::on_foot(BoxWorld::new(), vehicles()?, true)?;
    let mut voyage = Voyage::from_drive(drive, GAP_M, 0.0)?;
    voyage.dock()?;
    let share = IdShare { nth: 0, of: 2 };
    (voyage.drive.universe.join_server(share)).map_err(|why| why.to_string())?;
    let docked = voyage.drive.universe.hand_off(voyage.drive.craft, 1);
    said("a docked ship", docked.err(), HandoffRefused::Bound);
    check(
        wrong.is_empty() && same && failed,
        format!(
            "the universes stayed as they were: {same}. A ship came back from a disk that does not work: {failed}. {}",
            wrong.join(", ")
        ),
    )
}

/// Arrivals that are wrong, each with what is said to it.
#[expect(clippy::type_complexity, reason = "it is a table")]
fn arrivals() -> [(&'static str, fn(&mut Arrival), HandoffRefused); 5] {
    [
        (
            "a cell that is not there",
            |bad| bad.cell = INSIDE,
            HandoffRefused::NotActive(INSIDE),
        ),
        (
            "a seat that is not there",
            |bad| {
                bad.seats.insert(PILOT, Seat(9));
            },
            HandoffRefused::Seat(Seat(9)),
        ),
        (
            "two players in one seat",
            |bad| {
                bad.seats.insert(PILOT, GUEST);
            },
            HandoffRefused::Seat(GUEST),
        ),
        (
            "an inside with the number of open space",
            |bad| bad.insides = vec![SPACE],
            HandoffRefused::NoRoom,
        ),
        (
            "an inside without a number",
            |bad| bad.insides.clear(),
            HandoffRefused::NoRoom,
        ),
    ]
}

/// A ship goes to the second universe, is turned down on its way back, and comes back at the
/// second try. It ends at the first thing that does not work.
fn journey(server: &mut Server) -> Result<(), String> {
    let text = |why: Failed| why.to_string();
    let ship = server.ship;
    let wait = |server: &mut Server| server.run(1, |_| Vec::new());
    let id = server.send(0, 1, ship).map_err(text)?;
    wait(server);
    server.receive(id).map_err(text)?;
    wait(server);
    server.save(1)?;
    let id = server.send(1, 0, ship).map_err(text)?;
    wait(server);
    server.decline(id).map_err(text)?;
    server.save(0)?;
    server.take_back(id).map_err(text)?;
    wait(server);
    let id = server.send(1, 0, ship).map_err(text)?;
    wait(server);
    server.receive(id).map_err(text)?;
    wait(server);
    server.save(0)?;
    server.save(1)
}

/// The disk or a process stops at every place where something is written. In the server `first`
/// the ship flies among the others, or it is in a jump.
fn stops_anywhere(first: Server, is_in_jump: bool) -> Result<String, String> {
    let mut plain = first.again(Box::new(Memory::default()))?;
    let begins = plain.meter.written.get();
    journey(&mut plain)?;
    let steps = plain.meter.written.get() - begins;
    let mut homes = BTreeMap::<u16, u32>::new();
    let both: [&[usize]; 4] = [&[0, 1], &[0], &[1], &[]];
    for nth in 0..steps {
        for stopped in both {
            let at = |why: String| {
                format!("write {nth} of {steps} failed, and {stopped:?} started again: {why}")
            };
            let mut server = first.again(Box::new(Memory::default()))?;
            let before = server.census()?;
            server.meter.fails_at.set(Some(begins + nth));
            // It ends with an error when a file of the ship cannot be written. A disk that
            // cannot remove a file is no reason to end.
            let went = journey(&mut server);
            if !server.meter.is_broken() {
                return Err(at("the disk worked to the end".to_string()));
            }
            server.meter.fails_at.set(None);
            for nth in stopped {
                let stranded = server.restart(*nth).map_err(at)?;
                if !stranded.is_empty() {
                    return Err(at(format!("{stranded:?} have no ship")));
                }
            }
            let now = server.has_all(&before).map_err(at)?;
            *homes.entry(now[&("one", server.ship.0)][0]).or_default() += 1;
            server.finish().map_err(at)?;
            server.has_all(&before).map_err(at)?;
            let travels = |server: &mut Server| {
                let mut all = server.all.iter_mut();
                let ship = all.find_map(|one| one.craft(server.ship));
                ship.is_some_and(|ship| matches!(ship.travel, Some(Travel::Jump(_))))
            };
            if travels(&mut server) != is_in_jump {
                return Err(at("the ship has lost its way".to_string()));
            }
            // After new saves nothing is on the way, and a new start changes nothing.
            for _ in 0..2 {
                for nth in 0..server.all.len() {
                    server.save(nth).map_err(at)?;
                }
            }
            let left = server.post.store().names()?;
            for nth in 0..server.all.len() {
                server.restart(nth).map_err(at)?;
            }
            server.has_all(&before).map_err(at)?;
            if travels(&mut server) != is_in_jump {
                return Err(at("the ship loses its way after a new start".to_string()));
            }
            if !left.is_empty() {
                return Err(at(format!(
                    "{left:?} are left, and the journey was {went:?}"
                )));
            }
        }
    }
    let way = homes.remove(&ON_THE_WAY).unwrap_or(0);
    check(
        steps > 10 && way > 0 && homes.len() == 2,
        format!(
            "{steps} writes, each with 4 kinds of new starts. Everybody and everything was there exactly once each time. The ship was on its way {way} times and in the universes {homes:?} times"
        ),
    )
}

/// Numbers that are always the same.
pub(crate) struct Dice(pub u64);

impl Dice {
    pub fn below(&mut self, most: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % most as u64) as usize
    }
}

/// Three ships fly between three universes, whose processes stop again and again, until
/// `wanted` ships have arrived. The example `handoffs` does it more often than the check. With
/// `has_books` the universes are written into a database, and otherwise each into a file.
pub fn at_random(wanted: u32, has_books: bool) -> Result<String, String> {
    let mut server = Server::new(Box::new(Memory::default()))?;
    if has_books {
        server.keeps_books()?;
    }
    let mut ships = vec![server.ship];
    for nth in 1..3u8 {
        let craft = server.craft(0)?;
        let mut craft = CraftState {
            seats: None,
            ..craft
        };
        let catalog = Arc::clone(server.space.vehicles());
        let def = (catalog.vehicle(InternId::of(COURIER))).ok_or("no courier")?;
        craft.seats = catalog
            .new_craft(
                def,
                craft.body.ok_or("no body")?.body,
                Medium::Vacuum,
                sim_core::PartInstanceId::default,
            )
            .seats;
        if let Some(body) = &mut craft.body {
            let at = [0.0, 100.0 * f64::from(nth), 50.0];
            body.body.pos = CraftPos::from_metres(at).ok_or("out of reach")?;
        }
        for part in craft.systems.iter_mut().flat_map(|own| &mut own.parts) {
            part.instance = sim_core::PartInstanceId::default();
        }
        let ship = server.all[0].spawn_craft_in_cell(SPACE, &craft);
        ships.push(ship.ok_or("no number is left")?);
    }
    server.know();
    server.run(1, |_| Vec::new());
    for nth in 0..server.all.len() {
        let begins = |campaign: &mut CampaignState| {
            campaign.scripts.mods.add(stays(nth), 1_000);
        };
        server.all[nth].change_kept(begins);
        server.save(nth)?;
    }
    let before = server.census()?;
    let money = server.money()?;
    let mut dice = Dice(0x5EED_CAFE);
    let mut done = BTreeMap::<&str, u32>::new();
    let mut last = String::new();
    let mut nth = 0;
    while done.get("came").is_none_or(|came| *came < wanted) {
        nth += 1;
        if nth > 50 * wanted {
            return Err(format!("too few ships arrive: {done:?}"));
        }
        let at = |why: String| format!("thing {nth}, after {last}: {why}");
        let (one, other) = (dice.below(3), dice.below(2));
        let to = (one + 1 + other) % 3;
        let waits = server.post.waiting(&server.all[one]);
        let waits = waits.map_err(|why| at(why.to_string()))?;
        let declined = server.post.declined(&server.all[one]);
        let declined = declined.map_err(|why| at(why.to_string()))?;
        // Now and then the disk stops in the middle of it.
        let breaks = dice.below(6) == 0;
        if breaks {
            let written = server.meter.written.get();
            (server.meter.fails_at).set(Some(written + dice.below(3) as u32));
        }
        if has_books {
            // Somebody pays a ship, or a ship pays somebody.
            let (ship, amount) = (ships[dice.below(3)], dice.below(90) as i64);
            let universe = &mut server.all[one];
            if universe.entity_cell(ship).is_some() {
                let (own, other) = (purse(ship), stays(one));
                match dice.below(2) {
                    0 => pays(universe, own, other, amount),
                    _ => pays(universe, other, own, amount),
                }
            }
        }
        let what = match dice.below(10) {
            0..=2 => {
                let own = &server.all[one];
                let here = ships
                    .iter()
                    .filter(|ship| own.entity_cell(**ship).is_some());
                let here: Vec<SimId> = here.copied().collect();
                let ship = here.get(dice.below(here.len().max(1))).copied();
                let ship = ship.unwrap_or(ships[0]);
                let went = match has_books {
                    true => server.hold(one, to, ship),
                    false => server.send(one, to, ship),
                };
                if went.is_ok() { "sent" } else { "not sent" }
            }
            3..=5 => match waits.first() {
                Some(id) if server.receive(*id).is_ok() => "came",
                Some(_) => "did not come",
                None => "nothing came",
            },
            6 => match waits.last() {
                Some(id) if server.decline(*id).is_ok() => "turned down",
                _ => "nothing turned down",
            },
            7 => match declined.first() {
                Some(id) if server.take_back(*id).is_ok() => "taken back",
                _ => "nothing taken back",
            },
            _ if server.save(one).is_ok() => "saved",
            _ => "not saved",
        };
        let is_broken = server.meter.is_broken();
        server.meter.fails_at.set(None);
        if is_broken || dice.below(8) == 0 {
            let stops = 1 + dice.below(7);
            for nth in (0..3).filter(|nth| stops & (1 << nth) != 0) {
                server.restart(nth).map_err(at)?;
                *done.entry("new starts").or_default() += 1;
            }
        }
        server.has_all(&before).map_err(at)?;
        let now = server.money().map_err(at)?;
        if now != money {
            return Err(at(format!(
                "there is {now} of the money instead of {money}"
            )));
        }
        server.run(1 + dice.below(4) as u64, |_| Vec::new());
        *done.entry(what).or_default() += 1;
        last = format!("{one} to {to} {what}");
    }
    for _ in 0..2 {
        for nth in 0..server.all.len() {
            server.save(nth)?;
        }
        server.finish()?;
    }
    let now = server.has_all(&before)?;
    for _ in 0..2 {
        for nth in 0..3 {
            server.save(nth)?;
        }
    }
    let left = server.post.store().names()?.len();
    let homes: BTreeSet<u16> = ships.iter().map(|ship| now[&("one", ship.0)][0]).collect();
    check(
        left == 0 && !homes.contains(&ON_THE_WAY) && done["new starts"] > wanted / 2,
        format!(
            "{nth} things happened: {done:?}. Everybody and everything was there exactly once after each of them, and {left} files are left"
        ),
    )
}

/// Somebody was aboard at the time of the last save, got out, and the ship went without
/// them. After a new start they are where the ship was.
fn left_behind() -> Result<String, String> {
    let text = |why: Failed| why.to_string();
    let mut server = Server::new(Box::new(Memory::default()))?;
    let before = server.census()?;
    let (ship, guest) = (server.ship, server.guest);
    let first = &mut server.all[0];
    if !first.rehome_entity(guest, ABOARD, SPACE) {
        return Err("the guest does not get out".to_string());
    }
    let id = server.send(0, 1, ship).map_err(text)?;
    let stranded = server.restart(0)?;
    let is_out = server.all[0].entity_cell(guest) == Some(SPACE);
    server.has_all(&before)?;
    server.finish()?;
    let now = server.has_all(&before)?;
    let homes = [server.ship, server.pilot, guest].map(|who| now[&("one", who.0)][0]);
    check(
        stranded == [guest] && is_out && homes == [1, 1, 0] && !id.to_string().is_empty(),
        format!(
            "{stranded:?} is told to the host. The ship, its pilot and the guest are in the universes {homes:?}"
        ),
    )
}

/// The last save of a universe is full, and a ship came into a place that became free after
/// it. So there is no room for the ship when the universe starts again. It is on its way then,
/// and it comes when there is room. The place was that of a cell that closed or that of a ship
/// that left. The last ship comes back to the universe that it had left.
fn no_room_after_a_start() -> Result<String, String> {
    let text = |why: Failed| why.to_string();
    let mut server = Server::new(Box::new(Memory::default()))?;
    let other = server.adds_ship(1)?;
    server.know();
    let before = server.census()?;
    let mut homes = Vec::new();
    // Where the ship `who` is after a new start of the first universe, and at the end.
    let mut ends = |server: &mut Server, who: SimId, closes: Option<CellId>| {
        let stranded = server.restart(0)?;
        let first = server.home_of(who)?;
        server.has_all(&before)?;
        match closes {
            Some(cell) => server.all[0].demote_cell(cell)?,
            None => {
                let ship = server.ship;
                server.hold(0, 2, ship).map_err(text)?;
                server.save(0)?;
            }
        }
        server.finish()?;
        server.has_all(&before)?;
        homes.push([first, server.home_of(who)?]);
        for nth in 0..server.all.len() {
            server.save(nth)?;
        }
        match stranded.is_empty() {
            true => Ok(()),
            false => Err(format!("{stranded:?} have no ship")),
        }
    };
    let comes = |server: &mut Server, what: &str| {
        let id = server.hold(1, 0, other).map_err(text)?;
        server.run(1, |_| Vec::new());
        server.save(1)?;
        let came = server.receive(id);
        came.map_err(|why| format!("no room after {what}: {why}"))
    };

    let closes = server.fills(0)?;
    server.save(0)?;
    server.all[0].demote_cell(closes)?;
    comes(&mut server, "a cell closed")?;
    ends(&mut server, other, Some(closes)).map_err(|why| format!("a cell closed: {why}"))?;

    server.hold(0, 1, other).map_err(text)?;
    server.save(0)?;
    server.finish()?;
    server.fills(0)?;
    for nth in 0..server.all.len() {
        server.save(nth)?;
    }
    let ship = server.ship;
    server.hold(0, 2, ship).map_err(text)?;
    comes(&mut server, "a ship left")?;
    ends(&mut server, other, None).map_err(|why| format!("a ship left: {why}"))?;

    let id = server.hold(0, 1, other).map_err(text)?;
    let closes = server.fills(0)?;
    server.save(0)?;
    server.run(1, |_| Vec::new());
    server.decline(id).map_err(text)?;
    server.all[0].demote_cell(closes)?;
    server.take_back(id).map_err(text)?;
    ends(&mut server, other, Some(closes)).map_err(|why| format!("a ship came back: {why}"))?;

    let left = server.post.store().names()?;
    check(
        homes == [[ON_THE_WAY, 0]; 3] && left.is_empty(),
        format!(
            "after the new start and at the end the ship was in the universes {homes:?}, where {ON_THE_WAY} is on the way. Everybody and everything was there exactly once each time, and the files {left:?} are left"
        ),
    )
}

/// Both sides of a handoff are the same in a recording and after a load. `begins` makes the
/// server.
fn repeats(begins: impl Fn() -> Result<Server, String>) -> Result<String, String> {
    let play = |is_saved: bool, is_backwards: bool| -> Result<_, String> {
        let mut server = begins()?;
        let mut records: Vec<UniverseRecording> = (server.all.iter_mut().take(2))
            .map(UniverseRecording::start)
            .collect();
        let mut done: [Vec<RecordedCellLifecycle>; 2] = Default::default();
        let mut hashes = Vec::new();
        let ship = server.ship;
        let mut under_way: Option<HandoffId> = None;
        for tick in 0..400u64 {
            let text = |why: Failed| why.to_string();
            match tick {
                100 | 260 => {
                    let from = usize::from(tick == 260);
                    under_way = Some(server.send(from, 1 - from, ship).map_err(text)?);
                    let to = 1 - from as u16;
                    done[from].push(RecordedCellLifecycle::HandOff { lead: ship, to });
                }
                120 | 280 => {
                    let id = under_way.take().ok_or("nothing is on the way")?;
                    let handoff = server.post.read(id).map_err(text)?;
                    let to = usize::from(id.to);
                    let arrival = server.arrival_in(to, &handoff).map_err(text)?;
                    let new = &mut server.all[to];
                    let mut levels = levels(&server.space);
                    (server.post.receive(new, id, &arrival, &mut levels)).map_err(text)?;
                    done[usize::from(id.to)].push(RecordedCellLifecycle::TakeIn {
                        handoff: handoff.encode().into(),
                        arrival: Box::new(arrival),
                    });
                }
                50 | 110 | 200 | 270 | 350 if is_saved => {
                    for nth in 0..2 {
                        server.save(nth)?;
                        server.restart(nth)?;
                    }
                }
                _ => {}
            }
            server.tick += 1;
            for (nth, record) in records.iter_mut().enumerate() {
                let universe = &mut server.all[nth];
                let mut input = TickInput::default();
                for seat in players(universe) {
                    let command = if seat == PILOT {
                        ahead(0.7)
                    } else {
                        ahead(0.0)
                    };
                    input.insert(seat, command);
                }
                if tick == 180 && nth == 1 {
                    input.act(
                        GUEST,
                        Action::EnterSeat {
                            vehicle: ship,
                            seat: 1,
                        },
                    );
                }
                let (now, reason) = (server.tick, StepReason::Authority);
                let step = universe.step_with_order(now, &input, TICK_MS, reason, is_backwards);
                let done = std::mem::take(&mut done[nth]);
                hashes.push(step.universe_hash());
                record.push_tick(now, TICK_MS, input, done, &step);
            }
        }
        Ok((hashes, records, server.space))
    };
    let (plain, records, space) = play(false, false)?;
    let loaded = play(true, false)?.0 == plain;
    let backwards = play(false, true)?.0 == plain;
    let mut replayed = Vec::new();
    for record in &records {
        let record = UniverseRecording::decode(&record.encode()).map_err(|why| why.to_string())?;
        replayed.push(record.replay(|cell| level_by_number(cell, &space)));
    }
    let whys: Vec<_> = replayed
        .iter()
        .filter_map(|one| one.as_ref().err())
        .collect();
    check(
        loaded && backwards && whys.is_empty(),
        format!(
            "equal after a load in each part {loaded}, with the cells in the other order {backwards}, in the recordings of both universes {} {whys:?}",
            whys.is_empty()
        ),
    )
}

pub fn probes() -> Checks {
    let memory = || Box::new(Memory::default());
    let mut checks = vec![
        (
            "a ship goes to another universe and comes back",
            there_and_back(Box::new(Memory::default())),
        ),
        ("a character goes alone", on_foot()),
        ("what cannot go or come", refuses()),
        (
            "a server that stops anywhere",
            Server::new(memory()).and_then(|first| stops_anywhere(first, false)),
        ),
        (
            "a server that stops during a jump",
            Server::in_a_jump(memory()).and_then(|first| stops_anywhere(first, true)),
        ),
        ("ships and new starts at random", at_random(300, false)),
        ("ships, new starts and a database", at_random(300, true)),
        ("somebody who is left behind", left_behind()),
        (
            "characters whose seats a crew gets",
            left_characters::are_stored(),
        ),
        (
            "a universe that has room for one character of two",
            left_characters::both_or_none(),
        ),
        ("a start without room for a ship", no_room_after_a_start()),
        ("handoffs in a folder", in_a_folder()),
        (
            "handoffs that are saved and replayed",
            repeats(|| Server::new(memory())),
        ),
    ];
    checks.extend(areas::probes());
    checks
}
