//! Checks of the sample projects in `samples/projects`: Frontier, Wayfarers, Gate Lanes and the mod
//! of Settlers. Settlers is a server with a program of its own, and that program has its own check.
//!
//! Each check plays a project as a player does. The players sit in ships, choose where to fly,
//! and use the screens of the project. Then the recording of it has to repeat every tick. No
//! check needs files of a game, so CI can run them.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use collision::{BoxWorld, Solid};
use sim::action::{Action, Goal, ScreenUse, TableRow, TravelOrder};
use sim::inventory::Catalog;
use sim::probe::{Checks, check};
use sim::{
    Beginning, Command, Level, NewCharacter, Origin, RuleBook, Seat, TickInput, TravelStep,
    Universe, UniverseRecording, WorldConfig, buttons,
};
use sim_core::campaign::{Owner, PurseId};
use sim_core::cold_cx::DeferredModEvent;
use sim_core::events::{fact, topics};
use sim_core::universe::{CellFrame, CellKind, GravityField};
use sim_core::{CraftPos, IdShare, InternId, Medium, SimId};
use sim_world::craft::{CraftPilot, CraftState, Order, vehicle_buttons};
use sim_world::notice::Notice;
use sim_world::object::Repute;
use sim_world::travel::Refusal;
use space_api::{HOUR_MS, TrafficStep};
use vehicle_api::VehicleCatalog;

use crate::boarding::stand_at;
use crate::customs::{catalogs_of, fit, with_factions_of};
use crate::docks::{AIRLOCK, level_of, port_of};
use crate::guns::{only_guns, put_as};
use crate::traffic::{Galaxy, OTHERS, RAIDERS};
use crate::{CELL, COURIER, Drive, TICK_MS, TICKS_A_SECOND, ground, holding};

const PROJECTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../samples/projects");
/// So many cells can run at once: one for each of six players and some for ships that are on
/// their way.
const CELLS: u16 = 14;
/// The players begin side by side, so many metres apart.
const APART_M: f32 = 80.0;
/// A ship begins so far from its station, in metres. A jump can begin 5 km away from a station.
const AWAY_M: [f64; 3] = [0.0, 0.0, 8_000.0];
/// A place in the ship where the seat of the pilot is in reach, in metres from its middle.
const BY_SEAT: [f32; 3] = [6.5, 0.6, -1.0];

fn id(name: &str) -> InternId {
    InternId::of(name)
}

/// The mods of a project, as the game opens them.
struct Project {
    mods: Vec<String>,
    stars: Arc<space_api::UniverseCatalog>,
    level: Level,
}

impl Project {
    /// The mods in `folders` of `samples/projects`, in load order.
    fn of(folders: &[&str]) -> Result<Self, String> {
        Self::among(folders, BoxWorld::new())
    }

    /// The same in a level with the ground and the walls `solids`.
    fn among(folders: &[&str], solids: BoxWorld) -> Result<Self, String> {
        let roots: Vec<PathBuf> = (folders.iter())
            .map(|folder| Path::new(PROJECTS).join(folder))
            .collect();
        let hooks = session::mod_hooks::opened(&roots, &RuleBook::defaults())?;
        let (mods, _) = crate::mods::opened(&roots)?;
        let (vehicles, stars) = catalogs_of(&roots)?;
        let stars = Arc::new(stars);
        let level = level_of("void", solids, &Arc::new(vehicles))
            .with_universe(Arc::clone(&stars))
            .with_factions(Repute::at_war([RAIDERS, OTHERS]))
            .with_scripts(sim::probe::library_of([], Catalog::new([])))
            .with_mods(Some(Arc::new(hooks)));
        Ok(Self {
            mods: mods.into_iter().map(|one| one.manifest.id).collect(),
            stars,
            level,
        })
    }
}

/// How a project is played.
#[derive(Debug, Clone, Copy)]
enum Host {
    /// As a game that has the characters of all players from the beginning.
    Game(u8),
    /// As a universe of a server, which begins without characters and has no window.
    Server(u8),
}

/// Players who play a project in space.
struct Play {
    drive: Drive,
    mods: Vec<String>,
    /// The characters of the players, by their seats.
    who: Vec<SimId>,
    recording: Option<UniverseRecording>,
    /// What the mods said and what they heard of the engine.
    heard: Vec<DeferredModEvent>,
    flights: Vec<(SimId, TravelStep)>,
    refused: Vec<Refusal>,
    /// The first call of a script that went wrong.
    fault: Option<String>,
}

impl Play {
    /// The players float beside each other, [`AWAY_M`] away from `place`.
    fn begin(project: &Project, place: &str, host: Host) -> Result<Self, String> {
        let mut frame = CellFrame::root(CELL).of_kind(CellKind::Space);
        (frame.gravity, frame.medium) = (GravityField::ZeroG, Medium::Vacuum);
        frame.origin_mm = AWAY_M.map(|part| (part * 1_000.0) as i64);
        Self::begin_in(project, frame, host, |universe| {
            universe.set_space_lives(true);
            universe.set_home_in_space(Some(Origin::At(id(place))));
            universe.set_space_traffic(true);
        })
    }

    /// The players stand beside each other on the ground of the level.
    fn begin_on_ground(project: &Project, host: Host) -> Result<Self, String> {
        Self::begin_in(project, CellFrame::root(CELL), host, |_| ())
    }

    /// The first cell has the frame `frame`. `change` comes before the first tick.
    fn begin_in(
        project: &Project,
        frame: CellFrame,
        host: Host,
        change: impl FnOnce(&mut Universe),
    ) -> Result<Self, String> {
        let level = project.level.clone();
        let (mut drive, seats) = match host {
            Host::Game(seats) => (Drive::among_cells(CELLS, level, frame, seats)?, seats),
            Host::Server(seats) => (on_server(level, frame, seats)?, seats),
        };
        change(&mut drive.universe);
        drive.universe.keep_mod_events(true);
        for seat in 0..seats {
            let at = [0.0, APART_M * f32::from(seat), 0.0];
            stand_at(&mut drive, Seat(seat), (CELL, at))?;
        }
        let snapshot = drive.snapshot()?;
        let who: Vec<SimId> = (0..seats)
            .filter_map(|seat| Some(snapshot.body(Seat(seat))?.id))
            .collect();
        if who.len() != usize::from(seats) {
            return Err(format!("only {} of {seats} players are there", who.len()));
        }
        let mut play = Self {
            drive,
            mods: project.mods.clone(),
            who,
            recording: None,
            heard: Vec::new(),
            flights: Vec::new(),
            refused: Vec::new(),
            fault: None,
        };
        play.wait(0.1);
        Ok(play)
    }

    /// Nobody does anything.
    fn idle(&self) -> TickInput {
        let mut input = TickInput::default();
        for (seat, _) in (0..).zip(&self.who) {
            input.insert(Seat(seat), Command::default());
        }
        input
    }

    fn tick(&mut self, input: &TickInput) {
        let step = self.drive.tick(input);
        let tick = self.drive.tick;
        if let Some(recording) = &mut self.recording {
            recording.push_tick(tick, TICK_MS, input.clone(), Vec::new(), &step);
        }
        let universe = &mut self.drive.universe;
        self.heard.extend(universe.take_mod_events());
        let flights = universe.last_travels().iter();
        self.flights
            .extend(flights.map(|event| (event.ship, event.what)));
        for cell in universe.active_cell_ids() {
            let Some(cell) = universe.cell_mut(cell) else {
                continue;
            };
            for (_, notice) in cell.take_notices() {
                if let Notice::CannotTravel(why) = notice {
                    self.refused.push(why);
                }
            }
            if self.fault.is_none() && tick.is_multiple_of(TICKS_A_SECOND) {
                let costs = cell.sim().mod_costs();
                let bad = costs.into_iter().find(|cost| cost.cost.faults > 0);
                let why = |cost: sim::events::ModCost| {
                    let why = cost.events.last_fault.unwrap_or_else(String::new);
                    format!("{}: {why}", cost.mod_id)
                };
                self.fault = bad.map(why);
            }
        }
    }

    fn wait(&mut self, seconds: f32) {
        let input = self.idle();
        for _ in 0..(seconds * TICKS_A_SECOND as f32) as u64 {
            self.tick(&input);
        }
    }

    /// The player `seat` gives `command` for so many ticks.
    fn gives(&mut self, seat: u8, command: Command, ticks: u64) {
        let mut input = self.idle();
        input.insert(Seat(seat), command);
        for _ in 0..ticks {
            self.tick(&input);
        }
    }

    /// The player `seat` does this in the own cell, as the client of a session with several
    /// cells sends it.
    fn acts(&mut self, seat: u8, action: Action) -> Result<(), String> {
        let cell = self.drive.universe.seat_cell(Seat(seat));
        let cell = cell.ok_or_else(|| format!("the player {seat} is in no cell"))?;
        let action = Box::new(action);
        let mut input = self.idle();
        input.act(Seat(seat), Action::InCell { cell, action });
        self.tick(&input);
        Ok(())
    }

    /// Runs until `is_over` and gives how many seconds that took.
    fn until(
        &mut self,
        what: &str,
        seconds: u64,
        mut is_over: impl FnMut(&mut Self) -> bool,
    ) -> Result<f32, String> {
        let input = self.idle();
        for tick in 0..seconds * TICKS_A_SECOND {
            if is_over(self) {
                return Ok(tick as f32 / TICKS_A_SECOND as f32);
            }
            self.tick(&input);
        }
        Err(self.failed(&format!("{what} did not happen in {seconds} seconds")))
    }

    /// Everything that helps to understand why a check failed.
    fn failed(&self, why: &str) -> String {
        const MOST: usize = 24;
        let (own, engine): (Vec<_>, Vec<_>) =
            self.heard.iter().partition(|event| self.is_own(event));
        let said = |events: &[&DeferredModEvent]| -> Vec<String> {
            let last = events.iter().skip(events.len().saturating_sub(MOST));
            last.map(|event| {
                let facts = String::from_utf8_lossy(&event.payload);
                let facts = facts.trim().replace('\n', " ");
                format!("{}: {} {facts}", event.tick, event.topic)
            })
            .collect()
        };
        format!(
            "{why}. It is tick {}. The flights: {:?}. The orders that were refused: {:?}. The mods said {:?}. The engine said {:?}. The first fault: {:?}",
            self.drive.tick,
            self.flights,
            self.refused,
            said(&own),
            said(&engine),
            self.fault
        )
    }

    /// Whether a mod of the project sent the event.
    fn is_own(&self, event: &DeferredModEvent) -> bool {
        let owner = event.topic.split('.').next();
        self.mods.iter().any(|name| Some(name.as_str()) == owner)
    }

    /// The mods hear that the player `seat` used `item`, as after a real use of it.
    fn uses(&mut self, seat: u8, item: &str) -> Result<(), String> {
        let cell = self.drive.universe.seat_cell(Seat(seat));
        let cell = cell.ok_or_else(|| format!("the player {seat} is in no cell"))?;
        let who = Some(self.who[usize::from(seat)]);
        let tick = self.drive.tick;
        let own = (self.drive.universe.cell_mut(cell)).ok_or("the cell does not run")?;
        let events = own.sim_mut().deferred_mod_events_mut();
        events.push(DeferredModEvent {
            emitter_mod_index: sim_core::events::ENGINE,
            emitter_priority: sim_core::events::ENGINE_PRIORITY,
            sequence: events.len() as u32,
            tick,
            cell,
            actors: [who, who],
            topic: topics::ITEM_USED.to_string(),
            payload: sim_core::events::facts(&[("item", item)]),
        });
        Ok(())
    }

    fn heard_of(&self, topic: &str) -> usize {
        (self.heard.iter())
            .filter(|event| event.topic == topic)
            .count()
    }

    fn craft(&mut self, craft: SimId) -> Result<CraftState, String> {
        let state = self.drive.universe.craft(craft);
        state.ok_or_else(|| format!("{craft:?} is gone"))
    }

    /// The player `seat` stands beside the seat of the pilot and sits down.
    fn boards(&mut self, seat: u8, ship: SimId) -> Result<(), String> {
        let body = self.craft(ship)?.body.ok_or("the ship has no body")?.body;
        let at = body.point(BY_SEAT).map(|metres| metres as f32);
        stand_at(&mut self.drive, Seat(seat), (CELL, at))?;
        let who = self.who[usize::from(seat)];
        let (vehicle, pilot) = (ship, 0);
        self.acts(
            seat,
            Action::EnterSeat {
                vehicle,
                seat: pilot,
            },
        )?;
        self.until("a player sits down", 5, |play| {
            let state = play.drive.universe.craft(ship);
            let seats = state.and_then(|state| state.seats);
            seats.is_some_and(|seats| seats.0[0].occupant == Some(who) && !seats.0[0].is_busy())
        })?;
        Ok(())
    }

    fn opens(&mut self, seat: u8, screen: &str) -> Result<(), String> {
        let screen = screen.to_string();
        let used = Box::new(ScreenUse::Opened { screen });
        self.acts(seat, Action::UseScreen(used))
    }

    /// The player `seat` uses a button twice in the same tick. The own game of a player does not
    /// send that, but a changed one can.
    fn presses_twice(&mut self, seat: u8, control: &str) -> Result<(), String> {
        let cell = self.drive.universe.seat_cell(Seat(seat));
        let cell = cell.ok_or_else(|| format!("the player {seat} is in no cell"))?;
        let mut input = self.idle();
        for _ in 0..2 {
            let action = Box::new(Action::UseScreen(Box::new(ScreenUse::Press {
                control: control.to_string(),
                row: None,
                number: 0,
            })));
            input.act(Seat(seat), Action::InCell { cell, action });
        }
        self.tick(&input);
        Ok(())
    }

    /// The player `seat` uses a button, with the row `key` of the table `jobs` chosen.
    fn presses(&mut self, seat: u8, control: &str, key: Option<i64>) -> Result<(), String> {
        let row = key.map(|key| TableRow {
            table: "jobs".to_string(),
            key,
        });
        let used = Box::new(ScreenUse::Press {
            control: control.to_string(),
            row,
            number: 0,
        });
        self.acts(seat, Action::UseScreen(used))
    }

    /// Waits for a trade that needs an approval and says yes to it, as the program of the project
    /// does.
    fn approves(&mut self, what: &str) -> Result<(), String> {
        self.until(what, 5, |play| {
            !play.drive.universe.held_trades().is_empty()
        })?;
        let held = self.drive.universe.held_trades();
        let numbers: Vec<u64> = held.keys().copied().collect();
        let mut input = self.idle();
        for number in numbers {
            let refusal = None;
            input.act(Seat(0), Action::AnswerTrade { number, refusal });
        }
        self.tick(&input);
        Ok(())
    }

    /// Orders the ship of the player `seat` to go there. The answer is why it does not go.
    fn orders(&mut self, seat: u8, goal: Goal) -> Result<Option<Refusal>, String> {
        let before = self.refused.len();
        self.acts(seat, Action::OrderTravel(TravelOrder::Go(goal)))?;
        Ok(self.refused.get(before).copied())
    }

    /// The same for an order that nothing forbids.
    fn goes(&mut self, seat: u8, goal: Goal) -> Result<(), String> {
        match self.orders(seat, goal)? {
            None => Ok(()),
            Some(why) => Err(self.failed(&format!("the ship does not go to {goal:?}: {why:?}"))),
        }
    }

    /// Whether the last flight of `ship` ended at `place`.
    fn is_at(&self, ship: SimId, place: InternId) -> bool {
        let last = self.flights.iter().rev().find(|(of, _)| *of == ship);
        last.is_some_and(|(_, what)| {
            *what == TravelStep::Ended(Some(place)) || *what == TravelStep::Exited(place)
        })
    }

    /// The ship of the player `seat` flies through its star system to `place`.
    fn cruises(&mut self, seat: u8, ship: SimId, place: &str) -> Result<f32, String> {
        self.goes(seat, Goal::Cruise(Some(id(place))))?;
        let what = format!("the flight to {place}");
        self.until(&what, 300, |play| play.is_at(ship, id(place)))
    }

    /// How many objects are at the point of interest `place`, and how far the nearest one is from
    /// `ship`, in metres.
    fn capsules(&mut self, ship: SimId, place: &str) -> Result<(usize, f64), String> {
        let there = self.drive.universe.encounter_objects();
        let objects: Vec<SimId> = there
            .filter(|(at, _)| *at == id(place))
            .map(|(_, object)| object)
            .collect();
        let own = self.craft(ship)?.body.ok_or("the ship has no body")?;
        let own = own.body.pos.metres();
        let mut nearest = f64::INFINITY;
        for object in &objects {
            let body = self.craft(*object)?.body.ok_or("an object has no body")?;
            let at = body.body.pos.metres();
            let far = (0..3)
                .map(|axis| (at[axis] - own[axis]).powi(2))
                .sum::<f64>()
                .sqrt();
            nearest = nearest.min(far);
        }
        Ok((objects.len(), nearest))
    }

    /// The ship of the player `seat` jumps to `goal` and comes out at `place`. When something
    /// pulls it out of its jump on the way, the pilot jumps again.
    fn jumps(&mut self, seat: u8, ship: SimId, (goal, place): (&str, &str)) -> Result<(), String> {
        let what = format!("the jump to {place}");
        for _ in 0..5 {
            self.goes(seat, Goal::Jump(id(goal)))?;
            let begun = self.flights.len();
            let is_out = |play: &Self| {
                let new = play.flights[begun..].iter().filter(|(of, _)| *of == ship);
                let mut steps = new.map(|(_, what)| *what);
                steps.any(|what| matches!(what, TravelStep::Interdicted(_)))
            };
            self.until(&what, 200, |play| {
                play.is_at(ship, id(place)) || is_out(play)
            })?;
            if self.is_at(ship, id(place)) {
                return Ok(());
            }
            self.wait(1.0);
        }
        Err(self.failed(&format!("{what} was stopped five times")))
    }

    /// The credits of the group, and those of each player.
    fn credits(&self) -> Result<(i32, Vec<i64>), String> {
        let universe = &self.drive.universe;
        let cell = universe.seat_cell(Seat(0)).ok_or("nobody is there")?;
        let state = (universe.cell_script_state(cell)).ok_or("the cell has no state")?;
        let own = |who: &SimId| state.money(PurseId::credits_of(Owner::Holder(*who)));
        Ok((state.gold, self.who.iter().map(own).collect()))
    }

    /// Puts a craft into the first cell after `change` had its way with it. This is what the
    /// check does and no player, so it has to come before [`Self::records`].
    fn put(
        &mut self,
        vehicle: &str,
        (at, yaw): ([f32; 3], f32),
        change: impl FnOnce(&VehicleCatalog, &mut CraftState),
    ) -> Result<SimId, String> {
        let catalog = Arc::clone(self.drive.level.vehicles());
        put_as(&mut self.drive, vehicle, at, (yaw, [0.0; 3]), |craft| {
            change(&catalog, craft);
        })
    }

    /// From here on everything is recorded.
    fn records(&mut self) {
        self.recording = Some(UniverseRecording::start(&mut self.drive.universe));
    }

    /// Whether no script went wrong and the recording repeats every tick.
    fn repeats(&mut self) -> Result<String, String> {
        if let Some(fault) = &self.fault {
            return Err(self.failed(&format!("a script went wrong: {fault}")));
        }
        let recording = self.recording.take().ok_or("there is no recording")?;
        let level = self.drive.level.clone();
        (UniverseRecording::decode(&recording.encode()))
            .map_err(|error| error.to_string())?
            .replay(|_| level.clone())?;
        Ok(format!(
            "The recording repeats all {} ticks",
            recording.ticks.len()
        ))
    }
}

/// The same place in a universe of a server. Its players come after it has begun.
fn on_server(level: Level, frame: CellFrame, seats: u8) -> Result<Drive, String> {
    let mut universe = Universe::of_server(Beginning {
        share: IdShare { nth: 0, of: 1 },
        clock: (0, 0),
        max_active_cells: CELLS,
        seats,
        root: frame,
        level: level.clone(),
        config: WorldConfig::one_seat(),
        rules: Arc::new(RuleBook::defaults()),
    })?;
    let mut player = None;
    for seat in 0..seats {
        let new = NewCharacter {
            cell: CELL,
            at: [0.0, APART_M * f32::from(seat), 0.0],
            yaw: 0.0,
            sheet: WorldConfig::one_seat().sheet,
            persona: None,
        };
        let who = universe.add_character(Seat(seat), &new)?;
        player = player.or(Some(who));
    }
    Ok(Drive {
        universe,
        level,
        player: player.ok_or("a server without players")?,
        craft: SimId(u32::MAX),
        tick: 0,
        lag_ms: 0,
        hashes: Vec::new(),
    })
}

const PATHFINDER: &str = "frontier:vehicle/pathfinder";
const HAVEN: &str = "frontier:station/haven_dock";
const FORGE: &str = "frontier:station/forge_yard";
const EMBER: &str = "frontier:station/ember_rest";

/// The player takes the job `job` at Haven Dock.
fn takes_job(play: &mut Play, job: i64) -> Result<(), String> {
    play.opens(0, "frontier:board")?;
    let (table, first, rows) = ("jobs".to_string(), 0, 10);
    let asks = Box::new(ScreenUse::Ask { table, first, rows });
    play.acts(0, Action::UseScreen(asks))?;
    play.presses(0, "BTN_TAKE", Some(job))?;
    play.until("the job", 2, |play| play.heard_of("frontier.job.taken") > 0)?;
    Ok(())
}

/// The player carries medicine to the next star. The star behind that one is too far for the
/// usual jump drive, and a ship with a better one jumps there.
fn frontier_jobs() -> Result<String, String> {
    let project = Project::of(&["frontier"])?;
    let mut play = Play::begin(&project, HAVEN, Host::Game(1))?;
    let ship = play.put(PATHFINDER, ([20.0, 0.0, 0.0], 0.0), |_, _| {})?;
    play.boards(0, ship)?;
    play.records();
    let too_far = play.orders(0, Goal::Jump(id(EMBER)))?;
    // The job from Forge Yard is not to be had here.
    play.opens(0, "frontier:board")?;
    play.presses(0, "BTN_TAKE", Some(2))?;
    play.wait(0.5);
    let elsewhere = play.heard_of("frontier.job.taken");
    takes_job(&mut play, 0)?;
    play.jumps(0, ship, (FORGE, FORGE))?;
    play.until("the pay", 2, |play| play.heard_of("frontier.job.done") > 0)?;
    play.wait(0.5);
    let (first, _) = play.credits()?;
    let said = play.repeats()?;

    let mut far = Play::begin(&project, HAVEN, Host::Game(1))?;
    let ship = far.put(PATHFINDER, ([20.0, 0.0, 0.0], 0.0), |catalog, craft| {
        fit(catalog, craft, "frontier:loadout/explorer");
    })?;
    far.boards(0, ship)?;
    far.records();
    takes_job(&mut far, 1)?;
    far.jumps(0, ship, (EMBER, EMBER))?;
    far.until("the pay", 2, |play| play.heard_of("frontier.job.done") > 0)?;
    far.wait(0.5);
    let (second, _) = far.credits()?;
    far.repeats()?;
    check(
        too_far == Some(Refusal::NoWay) && elsewhere == 0 && first == 900 && second == 2_600,
        format!(
            "a jump of 14 light years was refused with {too_far:?}, and the job at Forge brought {first} credits. A ship with the better drive made that jump and earned {second} credits. {elsewhere} jobs of another station were given out. {said}"
        ),
    )
}

/// The player shoots a pirate down and gets the bounty once.
fn frontier_bounty() -> Result<String, String> {
    let project = Project::of(&["frontier"])?;
    let mut play = Play::begin(&project, HAVEN, Host::Game(1))?;
    let ship = play.put(COURIER, ([20.0, 0.0, 0.0], 0.0), only_guns)?;
    let pirate = play.put(COURIER, ([220.0, 0.0, 0.0], 180.0), |catalog, craft| {
        only_guns(catalog, craft);
        if let Some(systems) = &mut craft.systems {
            systems.hull = 20;
        }
        craft.pilot = Some(CraftPilot::new(id("kjk.vehicles:pilot/raider"), RAIDERS));
    })?;
    play.boards(0, ship)?;
    let fires = Command {
        buttons: buttons::ATTACK,
        ..Command::default()
    };
    let mut tries = 0;
    while play.heard_of("frontier.bounty") == 0 && tries < 20 {
        tries += 1;
        in_front(&mut play, ship, (pirate, 200.0))?;
        play.gives(0, fires, TICKS_A_SECOND / 2);
    }
    play.gives(0, fires, TICKS_A_SECOND);
    let (credits, _) = play.credits()?;
    let bounties = play.heard_of("frontier.bounty");
    if credits != 400 || bounties != 1 || play.fault.is_some() {
        return Err(play.failed(&format!("{bounties} bounties, and {credits} credits")));
    }
    Ok(format!(
        "a pirate was out of action after {tries} tries, and the player has {credits} credits"
    ))
}

/// Puts `other` so many metres in front of `ship`.
fn in_front(play: &mut Play, ship: SimId, (other, away_m): (SimId, f32)) -> Result<(), String> {
    let body = play.craft(ship)?.body.ok_or("the ship has no body")?.body;
    let at = CraftPos::from_metres(body.point([away_m, 0.0, 0.0]));
    let at = at.ok_or("the place is out of reach")?;
    let universe = &mut play.drive.universe;
    let cell = universe.entity_cell(ship).ok_or("the ship is in no cell")?;
    let cell = universe.cell_mut(cell).ok_or("the cell does not run")?;
    cell.sim_mut().change_craft(other, |craft| {
        if let Some(body) = &mut craft.body {
            body.body.pos = at;
        }
    });
    Ok(())
}

const LANTERN_HOUSE: &str = "wayfarers:station/lantern_house";
/// The places to find in Wayfarers, and what finding them is worth.
const FINDS: [(&str, i64); 3] = [
    ("wayfarers:poi/silent_freighter", 300),
    ("wayfarers:poi/raider_camp", 500),
    ("wayfarers:poi/drifting_cargo", 200),
];

/// The capsules are at most this far away when a flight to them ends, in metres.
const SEEN_M: f64 = 5_000.0;

/// Wayfarers with the session rules in `rules`. Every player has called the own ship and sits in
/// it.
fn wayfarers(rules: &str, host: Host) -> Result<(Play, Vec<SimId>), String> {
    let project = Project::of(&["wayfarers", &format!("wayfarers/rules/{rules}")])?;
    let mut play = Play::begin(&project, LANTERN_HOUSE, host)?;
    let who = play.who.clone();
    let seats: Vec<u8> = (0..).zip(&who).map(|(seat, _)| seat).collect();
    for seat in &seats {
        play.opens(*seat, "wayfarers:garage")?;
        play.presses_twice(*seat, "BTN_CALL")?;
    }
    let count = who.len();
    play.until("a ship for every player", 5, |play| {
        play.heard_of(topics::VEHICLE_CREATED) == count
    })?;
    // Nobody gets a second ship.
    play.presses(0, "BTN_CALL", None)?;
    play.wait(1.0);
    let created = (play.heard.iter()).filter(|event| event.topic == topics::VEHICLE_CREATED);
    let created: Vec<(String, SimId)> = created
        .filter_map(|event| {
            let key = fact(&event.payload, "key")?;
            Some((key.to_string(), event.actors[0]?))
        })
        .collect();
    let ships: Vec<SimId> = (who.iter())
        .filter_map(|own| {
            let key = own.0.to_string();
            created.iter().find(|(of, _)| *of == key).map(|(_, id)| *id)
        })
        .collect();
    if created.len() != count || ships.len() != count {
        return Err(play.failed(&format!(
            "{count} players have the ships {created:?}, and one of each is right"
        )));
    }
    for (seat, ship) in seats.iter().zip(&ships) {
        play.boards(*seat, *ship)?;
    }
    play.records();
    Ok((play, ships))
}

/// A player on foot calls the own ship on a landing pad in space, where a ship is in front of the
/// player already. The new ship stands on the pad beside the player.
fn wayfarers_pad() -> Result<String, String> {
    let pad = BoxWorld::new().with(Solid::level([-10.0, -40.0, -1.5], [60.0, 40.0, 0.0]));
    let project = Project::among(&["wayfarers", "wayfarers/rules/alone"], pad)?;
    let mut play = Play::begin(&project, LANTERN_HOUSE, Host::Game(1))?;
    play.put(COURIER, ([16.0, 0.0, 3.0], 0.0), |_, _| {})?;
    play.opens(0, "wayfarers:garage")?;
    play.presses(0, "BTN_CALL", None)?;
    play.until("the ship comes", 5, |play| {
        play.heard_of(topics::VEHICLE_CREATED) == 1
    })?;
    let came = |event: &&DeferredModEvent| event.topic == topics::VEHICLE_CREATED;
    let ship = play
        .heard
        .iter()
        .find(came)
        .and_then(|event| event.actors[0]);
    let ship = ship.ok_or("the event has no ship")?;
    let body = play.craft(ship)?.body.ok_or("the ship has no body")?.body;
    let [x, y, z] = body.pos.metres_f32();
    if x.abs() > 1.0 || (y - 20.0).abs() > 1.0 || !(1.0..4.0).contains(&z) || play.fault.is_some() {
        return Err(play.failed(&format!(
            "the ship came to {x:.1}, {y:.1}, {z:.1} and not to the pad on the left"
        )));
    }
    Ok(format!(
        "a ship was in front of the player, so the own ship stands on the pad {y:.0} m to the left, with its middle {z:.1} m above the pad"
    ))
}

/// One player goes from place to place. The credits belong to the group.
fn wayfarers_alone() -> Result<String, String> {
    let (mut play, ships) = wayfarers("alone", Host::Game(1))?;
    let [freighter, camp, cargo] = FINDS.map(|(place, _)| place);
    // A place counts only once. The freighter comes a second time before the cargo, which is the
    // farthest of the three.
    for place in [freighter, camp, freighter, cargo] {
        play.cruises(0, ships[0], place)?;
        play.wait(1.0);
    }
    let (count, nearest_m) = play.capsules(ships[0], cargo)?;
    if count != 4 || nearest_m > SEEN_M {
        return Err(play.failed(&format!(
            "{count} capsules are at the Drifting Cargo and not 4, and the nearest is {nearest_m:.0} m away"
        )));
    }
    let (group, own) = play.credits()?;
    if group != 1_000 || own != [0] {
        return Err(play.failed(&format!(
            "the group has {group} credits and not 1000, and the character has {own:?} of its own"
        )));
    }
    Ok(format!(
        "the player found three places, the nearest of four capsules was {nearest_m:.0} m away, and the group has {group} credits. {}",
        play.repeats()?
    ))
}

/// Six players go to six places at the same time, and one of these is in another star system.
/// Everybody has only what the own character has earned.
fn wayfarers_apart(rules: &str, host: Host) -> Result<String, String> {
    let (mut play, ships) = wayfarers(rules, host)?;
    let [freighter, camp, cargo] = FINDS.map(|(place, _)| place);
    let system = "kjk.space:system/halvane";
    let cruise = |place: &str| Goal::Cruise(Some(id(place)));
    let goals = [
        cruise(freighter),
        cruise(camp),
        cruise(cargo),
        cruise("wayfarers:body/wick"),
        cruise("wayfarers:body/tallow"),
        Goal::Jump(id(system)),
    ];
    let halvane = (play.drive.level.universe()).arrival_at(id(system));
    let halvane = halvane.ok_or("there is no Halvane")?;
    for (seat, goal) in (0..).zip(goals) {
        play.goes(seat, goal)?;
    }
    let ends = goals.map(|goal| match goal {
        Goal::Cruise(Some(place)) => place,
        _ => halvane,
    });
    let took_s = play.until("the flights of six players", 300, |play| {
        ships
            .iter()
            .zip(&ends)
            .all(|(ship, end)| play.is_at(*ship, *end))
    })?;
    play.wait(1.0);
    let universe = &play.drive.universe;
    let mut cells: Vec<_> = (0..6)
        .filter_map(|seat| universe.seat_cell(Seat(seat)))
        .collect();
    cells.sort_unstable();
    cells.dedup();
    let (group, own) = play.credits()?;
    if group != 0 || own != [300, 500, 200, 0, 0, 0] || cells.len() != 6 {
        return Err(play.failed(&format!(
            "the players are in {} cells and not in 6. The group has {group} credits, and the characters have {own:?}",
            cells.len()
        )));
    }
    Ok(format!(
        "after {took_s:.0} s the six players were in 6 cells and had {own:?} credits. {}",
        play.repeats()?
    ))
}

/// A player docks at a ship that is out of action and gets what is aboard, once.
fn wayfarers_wreck() -> Result<String, String> {
    let project = Project::of(&["wayfarers", "wayfarers/rules/alone"])?;
    let mut play = Play::begin(&project, LANTERN_HOUSE, Host::Game(1))?;
    let catalog = Arc::clone(play.drive.level.vehicles());
    // The airlock of the courier is on the left side, and that of the wreck is at the nose.
    let ship = play.put(COURIER, ([20.0, 0.0, 0.0], 90.0), |_, _| {})?;
    let wreck = play.put(
        "wayfarers:vehicle/barge",
        ([-20.0, 0.0, 0.0], 0.0),
        |_, craft| {
            if let Some(systems) = &mut craft.systems {
                systems.hull = 0;
            }
        },
    )?;
    play.boards(0, ship)?;
    let body = |play: &mut Play, id| {
        play.craft(id)?
            .body
            .ok_or("the ship has no body".to_string())
    };
    let own = body(&mut play, ship)?;
    let (own_port, out) = port_of(&catalog, &own, AIRLOCK)?;
    let other = body(&mut play, wreck)?;
    let (their_port, _) = port_of(&catalog, &other, AIRLOCK)?;
    let middle = other.body.pos.metres();
    let at = CraftPos::from_metres(std::array::from_fn(|axis| {
        own_port[axis] + 1.5 * out[axis] + middle[axis] - their_port[axis]
    }));
    let at = at.ok_or("the place is out of reach")?;
    let cell = (play.drive.universe.cell_mut(CELL)).ok_or("the cell does not run")?;
    cell.sim_mut().change_craft(wreck, |craft| {
        if let Some(body) = &mut craft.body {
            body.body.pos = at;
        }
    });
    let docks = holding(Command::default(), vehicle_buttons::DOCK);
    play.gives(0, docks, 1);
    play.until("the dock", 20, |play| play.heard_of("wayfarers.earned") > 0)?;
    play.wait(1.0);
    // The same key lets go of the wreck, and then the ship docks a second time.
    play.gives(0, docks, 1);
    play.wait(0.2);
    play.gives(0, docks, 1);
    play.wait(5.0);
    let granted = play.heard_of(topics::SPACE_DOCK_GRANTED);
    let (credits, _) = play.credits()?;
    if credits != 600 || play.fault.is_some() {
        return Err(play.failed(&format!("the group has {credits} credits and not 600")));
    }
    Ok(format!(
        "the ship docked {granted} times, and the group has {credits} credits"
    ))
}

const FERRY: &str = "settlers:vehicle/ferry";

/// A settler calls the speeder twice in the same moment. Later the settler buys an engine and
/// changes from the seat of the pilot to that of a passenger. The ship loses its systems before the
/// trade is approved, so the settler gets the credits back. The check approves the trades instead
/// of the project's program. A speeder needs air, so all of this happens on the ground.
fn settlers_refund() -> Result<String, String> {
    /// The place of the pilot, and that of the first passenger.
    const SEATS: [u8; 2] = [0, 2];
    const FOLDER: &str = "settlers/mod";
    let mut project = Project::among(&[FOLDER], ground())?;
    project.level = with_factions_of(project.level, &[Path::new(PROJECTS).join(FOLDER)])?;
    let mut play = Play::begin_on_ground(&project, Host::Server(1))?;
    let ship = play.put(FERRY, ([20.0, 0.0, 3.0], 0.0), |_, _| {})?;
    play.opens(0, "settlers:datapad")?;
    play.approves("the first credits")?;
    play.wait(0.2);
    let first = play.credits()?.1[0];
    play.presses_twice(0, "BTN_CALL")?;
    play.wait(1.0);
    let created = |event: &&DeferredModEvent| {
        event.topic == topics::VEHICLE_CREATED && fact(&event.payload, "mod") == Some("settlers")
    };
    let speeders = play.heard.iter().filter(created).count();
    play.boards(0, ship)?;
    play.presses(0, "BTN_ENGINE", None)?;
    play.until("the trade waits", 5, |play| {
        !play.drive.universe.held_trades().is_empty()
    })?;
    let reserved = play.credits()?.1[0];
    let (vehicle, seat) = (ship, SEATS[1]);
    play.acts(0, Action::EnterSeat { vehicle, seat })?;
    let who = play.who[0];
    play.until("the pilot becomes a passenger", 5, |play| {
        let seats = play.drive.universe.craft(ship);
        let seats = seats.and_then(|state| state.seats);
        seats.is_some_and(|seats| {
            SEATS.map(|nth| seats.0[usize::from(nth)].occupant) == [None, Some(who)]
        })
    })?;
    let cell = (play.drive.universe.entity_cell(ship)).ok_or("the ship is in no cell")?;
    let cell = (play.drive.universe.cell_mut(cell)).ok_or("the cell does not run")?;
    // Nothing can be built into a ship without systems.
    cell.sim_mut()
        .change_craft(ship, |craft| craft.systems = None);
    play.approves("the engine")?;
    play.approves("the credits for the engine")?;
    play.wait(0.2);
    let last = play.credits()?.1[0];
    let seen = [first, reserved, last];
    if seen != [1_000, 400, 1_000] || speeders != 1 || play.fault.is_some() {
        return Err(play.failed(&format!(
            "the settler had {seen:?} credits and not [1000, 400, 1000], and {speeders} speeders came"
        )));
    }
    Ok(format!(
        "one speeder came, and the settler had {seen:?} credits before the engine was paid, while the trade waited, and after it did not fit"
    ))
}

/// The remote control of a settler calls the speeder, and another item does not.
fn settlers_remote() -> Result<String, String> {
    const FOLDER: &str = "settlers/mod";
    let mut project = Project::among(&[FOLDER], ground())?;
    project.level = with_factions_of(project.level, &[Path::new(PROJECTS).join(FOLDER)])?;
    let mut play = Play::begin_on_ground(&project, Host::Server(1))?;
    let mut came = Vec::new();
    for item in ["g_i_medeqpmnt01", "settlers_remote", "settlers_remote"] {
        play.uses(0, item)?;
        play.wait(1.0);
        let created = |event: &&DeferredModEvent| {
            let owner = fact(&event.payload, "mod");
            event.topic == topics::VEHICLE_CREATED && owner == Some("settlers")
        };
        came.push(play.heard.iter().filter(created).count());
    }
    if came != [0, 1, 1] || play.fault.is_some() {
        return Err(play.failed(&format!(
            "after each of the three items {came:?} speeders came"
        )));
    }
    Ok("a medical kit called no speeder, the remote control called one, and a second use brought no second one".into())
}

const MINE: &str = "gatelanes:station/ore_belt_factory";

/// A ship can only jump at a gate, and it comes out of the gate at the other end.
fn gates() -> Result<String, String> {
    let project = Project::of(&["gatelanes"])?;
    let mut play = Play::begin(&project, MINE, Host::Game(1))?;
    let ship = play.put(COURIER, ([20.0, 0.0, 0.0], 0.0), |_, _| {})?;
    play.boards(0, ship)?;
    play.records();
    let foundry = "gatelanes:system/foundry";
    let too_early = play.orders(0, Goal::Jump(id(foundry)))?;
    play.cruises(0, ship, "gatelanes:station/ore_belt_to_foundry")?;
    // The gate leads to Foundry only.
    let no_lane = play.orders(0, Goal::Jump(id("gatelanes:system/harbour")))?;
    play.jumps(0, ship, (foundry, "gatelanes:station/foundry_to_ore_belt"))?;
    play.wait(1.0);
    let said = play.repeats()?;
    check(
        too_early == Some(Refusal::NoWay) && no_lane == Some(Refusal::NoWay),
        format!(
            "a jump beside the mine was refused with {too_early:?}, and one to a sector without a gate here with {no_lane:?}. The ship flew to the gate and came out of the gate at the other end. {said}"
        ),
    )
}

/// The factories work for two days, because traders bring what they need. The two days pass hour
/// by hour, and once more in one step as after a break of the game. The step tells nothing of the
/// trades that are more than an hour ago, so only the hours count what the traders bring.
fn factories() -> Result<String, String> {
    const HOURS: u64 = 48;
    let project = Project::of(&["gatelanes"])?;
    let vehicles = Arc::clone(project.level.vehicles());
    let mut galaxy = Galaxy::over(vehicles, Arc::clone(&project.stars));
    galaxy.touch("gatelanes:system/ore_belt", 0);
    let mut after_break = galaxy.clone();
    for hour in 1..=HOURS {
        galaxy.to(hour * HOUR_MS);
    }
    after_break.to(HOURS * HOUR_MS);
    let mut empty = Vec::new();
    let mut needs = Vec::new();
    for market in project.stars.markets() {
        for shelf in &market.shelves {
            let good = project.stars.good(shelf.good);
            let good = good.map_or("something", |good| good.name.as_str());
            if shelf.per_hour >= 0 {
                continue;
            }
            needs.push((market.at, shelf.good));
            let stocks = [&galaxy, &after_break].map(|own| own.stock_of(market.at, shelf.good));
            if stocks.iter().any(|stock| *stock < 1.0) {
                empty.push(format!("{good}: {stocks:?}"));
            }
        }
    }
    let sold = |(place, wanted): &(InternId, InternId)| {
        let steps = galaxy.told.iter().map(|event| event.what);
        steps.fold(0, |sum, what| match what {
            TrafficStep::Traded {
                at,
                good,
                units,
                sold: true,
                ..
            } if at == *place && good == *wanted => sum + units,
            _ => sum,
        })
    };
    let brought: Vec<u32> = needs.iter().map(sold).collect();
    check(
        needs.len() == 9 && empty.is_empty() && brought.iter().all(|units| *units > 0),
        format!(
            "in {HOURS} hours traders brought {brought:?} units for the {} needs of the four factories. These shelves are empty, hour by hour or after a break: {empty:?}",
            needs.len()
        ),
    )
}

/// A carrier launches its fighters once when somebody attacks it, and they attack that ship.
fn carrier() -> Result<String, String> {
    let project = Project::of(&["gatelanes"])?;
    let mut play = Play::begin(&project, MINE, Host::Game(1))?;
    let ship = play.put(COURIER, ([20.0, 0.0, 0.0], 0.0), only_guns)?;
    let carrier = play.put(
        "gatelanes:vehicle/carrier",
        ([620.0, 0.0, 0.0], 90.0),
        |catalog, craft| {
            only_guns(catalog, craft);
            craft.pilot = Some(CraftPilot::new(id("kjk.vehicles:pilot/captain"), OTHERS));
        },
    )?;
    play.boards(0, ship)?;
    let fires = Command {
        buttons: buttons::ATTACK,
        ..Command::default()
    };
    let launched = "gatelanes.launched";
    let mut tries = 0;
    while play.heard_of(launched) == 0 && tries < 20 {
        tries += 1;
        in_front(&mut play, ship, (carrier, 400.0))?;
        play.gives(0, fires, TICKS_A_SECOND / 2);
    }
    play.wait(0.5);
    let cell = (play.drive.universe.entity_cell(carrier)).ok_or("the carrier is gone")?;
    let cell = (play.drive.universe.cell_mut(cell)).ok_or("the cell does not run")?;
    let crafts = cell.snapshot().crafts;
    let fighter = id("kjk.vehicles:pilot/regular");
    let pilots = crafts.iter().filter_map(|(_, craft)| craft.pilot);
    let fighters: Vec<CraftPilot> = pilots.filter(|pilot| pilot.skill == fighter).collect();
    let is_right = |pilot: &CraftPilot| {
        pilot.order == Order::Attack(ship) && pilot.faction == OTHERS && !pilot.party
    };
    let after = fighters.iter().filter(|pilot| is_right(pilot)).count();
    in_front(&mut play, ship, (carrier, 400.0))?;
    play.gives(0, fires, TICKS_A_SECOND);
    let times = play.heard_of(launched);
    if fighters.len() != 4 || after != 4 || times != 1 || play.fault.is_some() {
        return Err(play.failed(&format!(
            "there are {} fighters, {after} of them attack the player, and the carrier launched {times} times",
            fighters.len()
        )));
    }
    Ok(format!(
        "after {tries} tries the carrier launched {} fighters, and all of them attack the player's ship. It launched {times} time",
        fighters.len()
    ))
}

/// The ships of each project dock at every other ship whose port takes them, and the other ships
/// dock at them.
fn ships_dock() -> Result<String, String> {
    let folders = ["frontier", "gatelanes", "settlers/mod", "wayfarers"];
    let of = |folder| Ok(catalogs_of(&[Path::new(PROJECTS).join(folder)])?.0);
    let catalogs: Vec<VehicleCatalog> = (folders.into_iter())
        .map(of)
        .collect::<Result<_, String>>()?;
    crate::dock_pairs::pairs_with(catalogs, |ship| !ship.name.starts_with("kjk"))
}

/// The checks whose names have one of the words in `only`, or all of them without a word.
pub fn probes(only: &[String]) -> Checks {
    type Run = fn() -> Result<String, String>;
    let all: [(&'static str, Run); 13] = [
        ("frontier jobs", frontier_jobs),
        ("frontier bounty", frontier_bounty),
        ("wayfarers on a landing pad", wayfarers_pad),
        ("wayfarers alone", wayfarers_alone),
        ("wayfarers with six players", || {
            wayfarers_apart("together", Host::Game(6))
        }),
        ("wayfarers on a server without a window", || {
            wayfarers_apart("server", Host::Server(6))
        }),
        ("wayfarers wreck", wayfarers_wreck),
        ("settlers refund", settlers_refund),
        ("settlers remote control", settlers_remote),
        ("gate lanes gates", gates),
        ("gate lanes factories", factories),
        ("gate lanes carrier", carrier),
        ("ships of the projects dock", ships_dock),
    ];
    let is_known = |word: &str| all.iter().any(|(name, _)| name.contains(word));
    if let Err(why) = sim::probe::all_fit(only, is_known) {
        return vec![("the words that choose checks", Err(why))];
    }
    let is_wanted = |name: &str| only.is_empty() || only.iter().any(|word| name.contains(word));
    (all.into_iter())
        .filter(|(name, _)| is_wanted(name))
        .map(|(name, run)| (name, run()))
        .collect()
}
