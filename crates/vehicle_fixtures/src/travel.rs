//! What the checks in `vehicle_probes::travel` and in other crates begin with.

use crate::CELL as SPACE;
use crate::COURIER;
use crate::Drive;
use crate::TICK_MS;
use crate::TICKS_A_SECOND;
use crate::ahead;
use crate::boarding::stand_at;
use crate::boarding::stand_in;
use crate::checked;
use crate::crew::turn_to;
use crate::docks::ABOARD;
use crate::docks::STATION;
use crate::docks::frame_of;
use crate::docks::level_at;
use crate::docks::level_of;
use crate::guns::WHOLE;
use crate::guns::put;
use crate::guns::put_as;
use crate::soles;
use crate::traffic;
use collision::BoxWorld;
use record::{ContentRecords, parse_record_toml};
use sim::action::{Action, Goal, TravelOrder};
use sim::hooks::ModHooks;
use sim::probe::check;
use sim::{
    Command, FIRST_OWN_CELL, Level, Origin, RecordedCellLifecycle, Seat, SnapshotHash, StepReason,
    TickInput, TravelStep, Universe, UniverseHead, UniverseLoadPolicy, UniverseRecording,
    UniverseStep, WorldConfig,
};
use sim_core::quat::DVec3;
use sim_core::universe::{CellFrame, CellKind, GravityField};
use sim_core::{CellId, CraftPos, DetQuat, InternId, Medium, PartInstanceId, SimId};
use sim_world::craft::{CraftSystems, RigidState};
use sim_world::engine::EngineBuilder;
use sim_world::input::VehicleAxes;
use sim_world::notice::Notice;
use sim_world::object::Repute;
use sim_world::travel::{Refusal, Travel};
use space_api::{Arrival, GeneratedGalaxies, SpacePlugins, UniverseCatalog};
use std::sync::Arc;
use vehicle_api::apart;

pub const PILOT: Seat = Seat(0);

/// The second player walks about in the ship.
pub const GUEST: Seat = Seat(1);

/// Where the second player stands in the ship, in metres from its middle.
pub const GUEST_AT: [f32; 2] = [1.0, 0.0];

/// The first player begins beside the seat of the pilot.
pub const PILOT_AT: [f32; 2] = [6.0, 0.6];

/// The cell of the area where the ship lands.
pub const FIELD: CellId = CellId(20);

pub const DANTOOINE: &str = "kjk.space:body/dantooine";

pub const TATOOINE: &str = "kjk.space:body/tatooine";

pub const TATOO: &str = "kjk.space:body/tatoo_1";

pub const TATOO_SYSTEM: &str = "kjk.space:system/tatooine";

pub const LANE: &str = "probe.lane:lane/dantooine_tatooine";

/// The radius of Dantooine, in kilometres.
pub const DANTOOINE_KM: f64 = 4_915.0;

pub const TATOOINE_KM: f64 = 5_232.0;

/// How high above Dantooine the ship begins, in kilometres. Ships come out a little higher
/// than this when they arrive there.
pub const START_KM: f64 = 480.0;

/// How far from the surface a jump can begin, in radii of the planet.
pub const WELL_RADII: f64 = 0.5;

/// A lane whose pirates miss nobody.
pub const PIRATES: &str = r#"
schema = 1

[[records]]
record = "probe.lane:lane/dantooine_tatooine"
[records.fields]
from = "kjk.space:system/dantooine"
to = "kjk.space:system/tatooine"
danger_thousandths = 1000
ambush = "probe.lane:encounter/pirates"

[[records]]
record = "probe.lane:encounter/pirates"
[records.fields.groups.first]
ship = "kjk.vehicles:vehicle/courier"
pilot = "kjk.vehicles:pilot/regular"
count = 2
at_m = [2500.0, 0.0, 300.0]
[records.fields.groups.late]
ship = "kjk.vehicles:vehicle/courier"
pilot = "kjk.vehicles:pilot/regular"
at_m = [-2500.0, 0.0, 300.0]
facing_deg = 0.0
after_s = 4.0
"#;

pub fn id(name: &str) -> InternId {
    InternId::of(name)
}

/// The vehicles and the star systems of these checks. Those of the landings are among them
/// ([`crate::landing`]).
pub fn catalogs() -> Result<(vehicle_api::VehicleCatalog, UniverseCatalog), String> {
    catalogs_and(&[])
}

/// The same with the files `more`.
pub fn catalogs_and(
    more: &[(&str, &str)],
) -> Result<(vehicle_api::VehicleCatalog, UniverseCatalog), String> {
    let mut own = vec![
        ("lane.rec.toml", PIRATES),
        ("sites.rec.toml", crate::landing::SITES),
        ("stairs.rec.toml", crate::ramps::STAIRS),
    ];
    own.extend(more);
    catalogs_with("probe.lane", &own)
}

/// The vehicles and the star systems of kjk and of KOTOR together with the files `own` of a mod.
pub fn catalogs_with(
    mod_id: &str,
    own: &[(&str, &str)],
) -> Result<(vehicle_api::VehicleCatalog, UniverseCatalog), String> {
    catalogs_of(vfs::Game::Kotor1, mod_id, own)
}

/// The same with the star systems of `game`.
pub fn catalogs_of(
    game: vfs::Game,
    mod_id: &str,
    own: &[(&str, &str)],
) -> Result<(vehicle_api::VehicleCatalog, UniverseCatalog), String> {
    let mut records: ContentRecords = crate::builtin()?.records()?;
    records.add(space_builtin::records()?)?;
    records.add(space_kotor::records(game)?)?;
    let mut all = Vec::new();
    for (file, text) in own {
        all.extend(parse_record_toml(text, file).map_err(|error| error.to_string())?);
    }
    let records = records.with(&[(mod_id.to_string(), all)])?;
    let vehicles = checked(&records)?;
    let mut engine = EngineBuilder::new();
    space_builtin::register(&mut engine).map_err(|error| error.to_string())?;
    let plugins = SpacePlugins::of(&engine.build());
    let kept = GeneratedGalaxies::default();
    let universe = space_builtin::catalog(&records, &vehicles, &plugins, &kept)
        .map_err(|problems| record::list_problems(&problems))?;
    Ok((vehicles, universe))
}

/// Two players in a courier beside a station above Dantooine. One of them flies it, and the
/// other one stands in it.
pub struct Trip {
    pub drive: Drive,
    pub catalog: Arc<UniverseCatalog>,
    pub ship: SimId,
    pub pilot: SimId,
    /// What happened to the ship, each with the time in seconds.
    pub told: Vec<(f32, TravelStep)>,
    pub refused: Vec<Refusal>,
    /// What each player was told.
    pub heard: Vec<(Seat, Notice)>,
    /// Where the second player stands in the ship.
    pub stood: Option<[f32; 3]>,
    /// How far that place was ever from there, in metres.
    pub moved: f32,
    /// The cells that the ship was in.
    pub homes: Vec<CellId>,
    pub recording: Option<UniverseRecording>,
    /// What the host did with its cells since the last tick.
    pub lifecycle: Vec<RecordedCellLifecycle>,
    pub backwards: bool,
    pub hash: SnapshotHash,
    /// Looks at the universe after each tick.
    pub after: Option<Watch>,
    /// The level of each cell besides open space.
    pub levels: LevelFor,
}

/// The level of a cell. The other level is that of open space.
pub type LevelFor = fn(CellId, &Level) -> Level;

pub type Watch = Box<dyn FnMut(&mut Universe, &UniverseStep) -> Result<(), String>>;

/// The level of `cell`. The ship begins in `space`.
pub fn level_for(cell: CellId, space: &Level) -> Level {
    match cell {
        FIELD => crate::landing::field(space),
        crate::ports::HALL => crate::ports::hall(space),
        crate::passages::LOUNGE => crate::passages::lounge(space),
        crate::ship_areas::DECK | crate::ship_areas::HOLD => crate::ship_areas::deck(space, cell),
        _ => level_at(cell, space, space.vehicles()),
    }
}

impl Trip {
    pub fn new(lives: bool) -> Result<Self, String> {
        Self::with_mods(lives, None)
    }

    /// The same in a game with `mods`.
    pub fn with_mods(lives: bool, mods: Option<Arc<dyn ModHooks>>) -> Result<Self, String> {
        let (drive, universe, ship) = Self::begin_near_dantooine(catalogs()?, mods)?;
        Self::with(drive, universe, (ship, DANTOOINE), lives)
    }

    /// The same with the inside [`crate::ship_areas::DECKS`]. The first player flies the ship, and
    /// the second one stands in the deck.
    pub fn with_decks() -> Result<Self, String> {
        let decks = format!("schema = 1\n{}", crate::ship_areas::DECKS);
        let catalogs = catalogs_and(&[("decks.rec.toml", &decks)])?;
        let (drive, universe, ship) = Self::begin_near_dantooine(catalogs, None)?;
        Self::over(drive, universe, (ship, DANTOOINE), true).goes_into_deck()
    }

    /// Two players beside a courier above Dantooine, with a station near it.
    pub fn begin_near_dantooine(
        (vehicles, universe): (vehicle_api::VehicleCatalog, UniverseCatalog),
        mods: Option<Arc<dyn ModHooks>>,
    ) -> Result<(Drive, Arc<UniverseCatalog>, SimId), String> {
        let (vehicles, universe) = (Arc::new(vehicles), Arc::new(universe));
        let void = level_of("void", BoxWorld::new(), &vehicles);
        let void = void.with_universe(Arc::clone(&universe)).with_mods(mods);
        let mut frame = CellFrame::root(SPACE).of_kind(CellKind::Space);
        (frame.gravity, frame.medium) = (GravityField::ZeroG, Medium::Vacuum);
        frame.origin_mm[0] = ((DANTOOINE_KM + START_KM) * 1.0e6) as i64;
        let mut drive = Drive::among_cells(5, void, frame, 2)?;
        let from = soles(&drive.character()?);
        let at = [from[0] - 6.5, from[1] - 0.6, from[2] + 1.0];
        let ship = put_as(&mut drive, COURIER, at, (0.0, [0.0; 3]), |_| {})?;
        let beside = [at[0], at[1] + 400.0, at[2]];
        put(&mut drive, STATION, beside, (0.0, [0.0; 3]), (WHOLE, None))?;
        Ok((drive, universe, ship))
    }

    /// The same two players in a courier that is `away_m` metres away from the middle of
    /// `place`, in the star systems of `catalogs`. Ships fly there on their own.
    pub fn in_traffic(
        catalogs: (vehicle_api::VehicleCatalog, UniverseCatalog),
        place: &str,
        away_m: [f64; 3],
    ) -> Result<Self, String> {
        Self::in_traffic_with(catalogs, (place, away_m), |level| level)
    }

    /// The same with what `change` does to the level.
    pub fn in_traffic_with(
        catalogs: (vehicle_api::VehicleCatalog, UniverseCatalog),
        (place, away_m): (&str, [f64; 3]),
        change: impl FnOnce(Level) -> Level,
    ) -> Result<Self, String> {
        let (drive, universe, ship) = Self::begin_in_traffic(catalogs, away_m, change)?;
        Self::with(drive, universe, (ship, place), true)
    }

    /// Two players beside a courier in open space, where ships fly on their own.
    pub fn begin_in_traffic(
        (vehicles, universe): (vehicle_api::VehicleCatalog, UniverseCatalog),
        away_m: [f64; 3],
        change: impl FnOnce(Level) -> Level,
    ) -> Result<(Drive, Arc<UniverseCatalog>, SimId), String> {
        let (vehicles, universe) = (Arc::new(vehicles), Arc::new(universe));
        let void = level_of("void", BoxWorld::new(), &vehicles);
        // Raiders and everybody else are at war, and both leave the players alone.
        let repute = Repute::at_war([traffic::RAIDERS, traffic::OTHERS]);
        let void = change(
            void.with_universe(Arc::clone(&universe))
                .with_factions(repute),
        );
        let mut frame = CellFrame::root(SPACE).of_kind(CellKind::Space);
        (frame.gravity, frame.medium) = (GravityField::ZeroG, Medium::Vacuum);
        frame.origin_mm = away_m.map(|part| (part * 1_000.0) as i64);
        let mut drive = Drive::among_cells(5, void, frame, 2)?;
        let from = soles(&drive.character()?);
        let at = [from[0] - 6.5, from[1] - 0.6, from[2] + 1.0];
        let ship = put_as(&mut drive, COURIER, at, (0.0, [0.0; 3]), |_| {})?;
        drive.universe.set_space_traffic(true);
        Ok((drive, universe, ship))
    }

    /// The area `name` with the walls and the ground `solids`, and with the vehicles and the
    /// star systems of these checks.
    pub fn area(name: &str, solids: BoxWorld) -> Result<Level, String> {
        let (vehicles, universe) = catalogs()?;
        let level = level_of(name, solids, &Arc::new(vehicles));
        Ok(level.with_universe(Arc::new(universe)))
    }

    /// The same two players in a courier that stands in the area `name`. No cell is in space
    /// at the beginning.
    pub fn in_area(name: &str) -> Result<Self, String> {
        Self::in_level(Self::area(name, crate::ground())?)
    }

    /// The same in the area `area`.
    pub fn in_level(area: Level) -> Result<Self, String> {
        let universe = Arc::clone(area.universe());
        let mut drive = Drive::among_cells(5, area, CellFrame::root(SPACE), 2)?;
        let ship = put_as(
            &mut drive,
            COURIER,
            [20.0, 0.0, 3.0],
            (0.0, [0.0; 3]),
            |_| {},
        )?;
        Self::with(drive, universe, (ship, DANTOOINE), true)
    }

    pub fn with(
        drive: Drive,
        universe: Arc<UniverseCatalog>,
        (ship, home): (SimId, &str),
        lives: bool,
    ) -> Result<Self, String> {
        Self::with_levels(drive, universe, (ship, home), (lives, level_for))
    }

    /// The same with the levels that `levels` says.
    pub fn with_levels(
        drive: Drive,
        universe: Arc<UniverseCatalog>,
        (ship, home): (SimId, &str),
        (lives, levels): (bool, LevelFor),
    ) -> Result<Self, String> {
        let mut trip = Self::over(drive, universe, (ship, home), lives);
        trip.levels = levels;
        let drive = &mut trip.drive;
        let inside = levels(ABOARD, &drive.level);
        let (frame, config) = (frame_of(ABOARD, ship), WorldConfig::one_seat());
        (drive.universe).activate_cell(ABOARD, frame, inside, config)?;
        stand_in(&mut trip.drive, GUEST, GUEST_AT)?;
        stand_in(&mut trip.drive, PILOT, PILOT_AT)?;
        let mut input = TickInput::default();
        let (vehicle, seat) = (ship, 0);
        input.act(PILOT, Action::EnterSeat { vehicle, seat });
        trip.tick(&input)?;
        trip.fly(Command::default(), 1.0)?;
        trip.stood = Some(trip.guest()?);
        Ok(trip)
    }

    /// A trip in `ship`, for players who are not aboard yet.
    pub fn over(
        mut drive: Drive,
        universe: Arc<UniverseCatalog>,
        (ship, home): (SimId, &str),
        lives: bool,
    ) -> Self {
        drive.universe.set_space_lives(lives);
        (drive.universe).set_home_in_space(Some(Origin::At(id(home))));
        drive.craft = ship;
        let pilot = drive.player;
        Self {
            drive,
            catalog: universe,
            ship,
            pilot,
            told: Vec::new(),
            refused: Vec::new(),
            heard: Vec::new(),
            stood: None,
            moved: 0.0,
            homes: Vec::new(),
            recording: None,
            lifecycle: Vec::new(),
            backwards: false,
            hash: SnapshotHash([0; 32]),
            after: None,
            levels: level_for,
        }
    }

    pub fn tick(&mut self, input: &TickInput) -> Result<UniverseStep, String> {
        let step = if self.backwards {
            self.drive.tick += 1;
            let (tick, reason) = (self.drive.tick, StepReason::Authority);
            (self.drive.universe).step_with_order(tick, input, TICK_MS, reason, true)
        } else {
            self.drive.tick(input)
        };
        self.hash = step.universe_hash();
        if let Some(recording) = &mut self.recording {
            let tick = self.drive.tick;
            let done = std::mem::take(&mut self.lifecycle);
            recording.push_tick(tick, TICK_MS, input.clone(), done, &step);
        }
        let now = self.drive.tick as f32 / TICKS_A_SECOND as f32;
        let universe = &mut self.drive.universe;
        if let Some(after) = &mut self.after {
            after(universe, &step)?;
        }
        for event in universe.last_travels() {
            if event.ship == self.ship {
                self.told.push((now, event.what));
            }
        }
        for cell in universe.active_cell_ids() {
            let told = universe.cell_mut(cell).map(|cell| cell.take_notices());
            for (seat, notice) in told.into_iter().flatten() {
                if let Notice::CannotTravel(why) = notice {
                    self.refused.push(why);
                }
                self.heard.push((seat, notice));
            }
        }
        let home = (universe.entity_cell(self.ship)).ok_or("the ship is in no cell")?;
        if self.homes.last() != Some(&home) {
            self.homes.push(home);
        }
        if let Some(stood) = self.stood {
            let now = self.guest()?;
            let off = crate::length(std::array::from_fn(|axis| now[axis] - stood[axis]));
            self.moved = self.moved.max(off);
            self.is_steered()?;
        }
        Ok(step)
    }

    /// Whether the first player still sits in the pilot's seat.
    pub fn is_steered(&mut self) -> Result<(), String> {
        let craft = self.drive.universe.craft(self.ship).ok_or("no ship")?;
        let pilot = craft.seats.and_then(|seats| seats.0[0].occupant);
        match pilot == Some(self.pilot) {
            true => Ok(()),
            false => Err(format!("{pilot:?} flies the ship")),
        }
    }

    /// Where the second player stands in the ship, in metres.
    pub fn guest(&mut self) -> Result<[f32; 3], String> {
        let cell = self.drive.universe.cell_mut(ABOARD).ok_or("no inside")?;
        let state = cell.snapshot().body(GUEST).and_then(|body| body.player);
        Ok(soles(&state.ok_or("the second player is not in the ship")?))
    }

    pub fn fly(&mut self, command: Command, seconds: f32) -> Result<(), String> {
        let mut input = TickInput::default();
        input.insert(PILOT, command);
        for _ in 0..(seconds * TICKS_A_SECOND as f32) as u64 {
            self.tick(&input)?;
        }
        Ok(())
    }

    /// Gives an order. The answer is why the ship does not go.
    pub fn order(&mut self, order: TravelOrder) -> Result<Option<Refusal>, String> {
        let before = self.refused.len();
        let mut input = TickInput::default();
        // As the client of a session with several cells sends it.
        let cell = (self.drive.universe.seat_cell(PILOT)).ok_or("the pilot is in no cell")?;
        let action = Box::new(Action::OrderTravel(order));
        input.act(PILOT, Action::InCell { cell, action });
        self.tick(&input)?;
        Ok(self.refused.get(before).copied())
    }

    /// The pilot orders `goal` and stops it again, 30 times in each tick of 3 seconds. The answer
    /// is how many cells were active before it, at most meanwhile, and 1.5 s after it.
    pub fn changes_its_mind(&mut self, goal: Goal) -> Result<[usize; 3], String> {
        let cell = (self.drive.universe.seat_cell(PILOT)).ok_or("the pilot is in no cell")?;
        let mut input = TickInput::default();
        for order in [TravelOrder::Go(goal), TravelOrder::Stop].repeat(30) {
            let action = Box::new(Action::OrderTravel(order));
            input.act(PILOT, Action::InCell { cell, action });
        }
        let count = |trip: &Self| trip.drive.universe.active_cell_ids().len();
        let (before, heard) = (count(self), self.refused.len());
        let mut most = before;
        for _ in 0..3 * TICKS_A_SECOND {
            self.tick(&input)?;
            most = most.max(count(self));
        }
        if let Some(why) = self.refused.get(heard) {
            return Err(format!("an order was refused: {why:?}, with {most} cells"));
        }
        self.fly(Command::default(), 1.5)?;
        Ok([before, most, count(self)])
    }

    /// Whether the client of the player `seat` should load `cell`, because the player comes there.
    pub fn is_coming(&self, seat: Seat, cell: CellId) -> bool {
        (self.drive.universe.coming_cells(seat)).any(|coming| coming == cell)
    }

    /// The client of the player `seat` has loaded `cell`.
    pub fn has_loaded(&mut self, seat: Seat, cell: CellId) -> Result<(), String> {
        let mut input = TickInput::default();
        input.act(seat, Action::CellReady { cell, ready: true });
        self.tick(&input).map(|_| ())
    }

    /// The pilot orders `goal`. While the ship charges for it, the guest comes on board from the
    /// cell `outside`, or gets out of the ship and goes there. The ship has to wait for the
    /// client of a guest who is on board, and not for that of one who is not.
    pub fn changes_its_crew(
        &mut self,
        goal: Goal,
        outside: CellId,
        comes: bool,
    ) -> Result<String, String> {
        const BESIDE: [f32; 3] = [-30.0, 30.0, 0.1];
        self.stood = None;
        self.drive.universe.set_portals_wait(true);
        if comes {
            stand_at(&mut self.drive, GUEST, (outside, BESIDE))?;
        }
        self.fly(Command::default(), 0.5)?;
        self.goes(goal)?;
        let Some(Travel::Charging { until_ms, .. }) = self.travel()? else {
            return Err("the ship does not charge".to_string());
        };
        let berth = self.drive.universe.coming_cells(PILOT).next();
        let berth = berth.ok_or("the ship has no cell for its way")?;
        self.has_loaded(PILOT, berth)?;
        let before = self.is_coming(GUEST, berth);
        match comes {
            true => stand_in(&mut self.drive, GUEST, GUEST_AT)?,
            false => stand_at(&mut self.drive, GUEST, (outside, BESIDE))?,
        }
        self.fly(Command::default(), 1.1)?;
        let after = self.is_coming(GUEST, berth);
        // The limit of the wait is 30 seconds.
        let now_ms = self.drive.universe.campaign().clock.time_ms;
        let rest_s = until_ms.saturating_sub(now_ms) as f32 / 1_000.0;
        self.fly(Command::default(), rest_s + 5.0)?;
        let waits = matches!(self.travel()?, Some(Travel::Charging { .. }));
        self.has_loaded(GUEST, berth)?;
        self.fly(Command::default(), 0.1)?;
        let leaves = !matches!(self.travel()?, Some(Travel::Charging { .. }));
        check(
            before != comes && after == comes && waits == comes && leaves,
            format!(
                "the guest comes on board: {comes}. Their computer was to load the cell of the way before that: {before}, and after it: {after}. 5 s after the charge the ship waited for them: {waits}. It left when their computer had the cell: {leaves}"
            ),
        )
    }

    /// The same for an order that nothing forbids.
    pub fn goes(&mut self, goal: Goal) -> Result<(), String> {
        match self.order(TravelOrder::Go(goal))? {
            None => Ok(()),
            Some(why) => Err(format!("the ship does not go to {goal:?}: {why:?}")),
        }
    }

    /// Flies until `is_over` or for at most `seconds`.
    pub fn until(
        &mut self,
        command: Command,
        seconds: f32,
        mut is_over: impl FnMut(&mut Self) -> Result<bool, String>,
    ) -> Result<(), String> {
        let mut input = TickInput::default();
        input.insert(PILOT, command);
        for _ in 0..(seconds * TICKS_A_SECOND as f32) as u64 {
            if is_over(self)? {
                return Ok(());
            }
            self.tick(&input)?;
        }
        Err(format!("nothing happened in {seconds} s: {:?}", self.told))
    }

    /// Flies until the newest news of the ship are `wanted`. More than one thing can happen in
    /// the same tick.
    pub fn until_told(&mut self, seconds: f32, wanted: TravelStep) -> Result<(), String> {
        self.until(Command::default(), seconds, |trip| {
            let newest = trip.told.last().map(|(at, _)| *at);
            let mut of_tick = (trip.told.iter().rev()).take_while(|(at, _)| Some(*at) == newest);
            Ok(of_tick.any(|(_, what)| *what == wanted))
        })
    }

    pub fn travel(&mut self) -> Result<Option<Travel>, String> {
        let craft = self.drive.universe.craft(self.ship).ok_or("no ship")?;
        Ok(craft.travel)
    }

    /// Which place the ship's zone belongs to, and how far the ship is from there, in
    /// kilometres. During a fast flight it is measured from `from`.
    pub fn seen_from(&mut self, from: &str) -> Result<[f64; 3], String> {
        let galaxy_ms = self.drive.universe.galaxy_ms();
        let middle = |name: &str| self.catalog.place_mm(id(name), galaxy_ms);
        let from = middle(from).ok_or("no such place")?;
        let at: [i64; 3] = if let Some(Travel::Cruise(cruise)) = self.travel()? {
            cruise.at_mm
        } else {
            let universe = &mut self.drive.universe;
            let cell = universe.entity_cell(self.ship).ok_or("no ship")?;
            let (origin, rel) = (universe.place_in_space(cell)).ok_or("the ship is nowhere")?;
            let rot = universe.frames()[&cell].rot;
            let body = universe.craft(self.ship).and_then(|craft| craft.body);
            let own = rot.turn(body.ok_or("no ship")?.body.pos.metres());
            let of = match origin {
                Origin::At(place) => (self.catalog.place_mm(place, galaxy_ms)).ok_or("no place")?,
                Origin::In { at_mm, .. } => at_mm,
                Origin::Between(_) => return Err("the ship is between the stars".into()),
            };
            std::array::from_fn(|axis| of[axis] + rel[axis] + (own[axis] * 1_000.0) as i64)
        };
        Ok(std::array::from_fn(|axis| {
            (at[axis] - from[axis]) as f64 / 1.0e6
        }))
    }

    /// The pilot turns the nose to the place `to` and flies there with full speed until
    /// `is_over`.
    pub fn flies_toward(
        &mut self,
        to: &str,
        seconds: f32,
        mut is_over: impl FnMut(&mut Self) -> Result<bool, String>,
    ) -> Result<(), String> {
        for _ in 0..(seconds * TICKS_A_SECOND as f32) as u64 {
            if is_over(self)? {
                return Ok(());
            }
            let way = self.seen_from(to)?.map(|part| -part);
            let universe = &mut self.drive.universe;
            let cell = universe.entity_cell(self.ship).ok_or("no ship")?;
            let back = universe.frames()[&cell].rot.inverse();
            let body = universe.craft(self.ship).and_then(|craft| craft.body);
            let own = body.ok_or("no ship")?.body.rot;
            let turn = turn_to(own, back.turn(way), own.turn([0.0, 0.0, 1.0]));
            let mut input = TickInput::default();
            input.insert(
                PILOT,
                Command {
                    vehicle_axes: VehicleAxes::new(turn),
                    ..ahead(1.0)
                },
            );
            self.tick(&input)?;
        }
        Err(format!("nothing happened in {seconds} s: {:?}", self.told))
    }

    /// How high the ship is above a body with the radius `radius_km`.
    pub fn above(&mut self, body: &str, radius_km: f64) -> Result<f64, String> {
        Ok(long(self.seen_from(body)?) - radius_km)
    }

    /// Which way the nose points, along the axes of the star system.
    pub fn nose(&mut self) -> Result<[f32; 3], String> {
        let universe = &mut self.drive.universe;
        let cell = universe.entity_cell(self.ship).ok_or("no ship")?;
        let rot = universe.frames()[&cell].rot;
        let body = universe.craft(self.ship).and_then(|craft| craft.body);
        let nose = body.ok_or("no ship")?.body.rot.turn([1.0, 0.0, 0.0]);
        Ok(rot.turn(nose).map(|part| part as f32))
    }

    /// How many AI ships in the cell of the ship have it as their target, and how many
    /// there are.
    pub fn enemies(&mut self) -> Result<[usize; 2], String> {
        let universe = &mut self.drive.universe;
        let cell = universe.entity_cell(self.ship).ok_or("no ship")?;
        let snapshot = universe.cell_mut(cell).ok_or("no cell")?.snapshot();
        let pilots = (snapshot.crafts.iter()).filter_map(|(_, craft)| craft.pilot);
        let own = self.ship;
        let mut found = [0; 2];
        for pilot in pilots {
            found[0] += usize::from(pilot.target == Some(own));
            found[1] += 1;
        }
        Ok(found)
    }

    /// Changes the systems of the ship.
    pub fn change(&mut self, by: impl FnOnce(&mut CraftSystems)) -> Result<(), String> {
        let universe = &mut self.drive.universe;
        let cell = universe.entity_cell(self.ship).ok_or("no ship")?;
        let cell = universe.cell_mut(cell).ok_or("no cell")?;
        cell.sim_mut().change_craft(self.ship, |craft| {
            if let Some(systems) = &mut craft.systems {
                by(systems);
            }
        });
        Ok(())
    }

    /// The universe as it is after a save and a load.
    pub fn reload(&mut self) -> Result<(), String> {
        let head = self.drive.universe.to_head();
        let head = UniverseHead::decode(&head.encode()).map_err(|error| error.to_string())?;
        let level = self.drive.level.clone();
        let levels = |cell| (self.levels)(cell, &level);
        self.drive.universe = Universe::from_head(&head, levels, UniverseLoadPolicy::default())
            .map_err(|error| error.to_string())?
            .universe;
        Ok(())
    }

    /// The ship flies away from Dantooine until it can jump, and enters its jump to Tatooine.
    pub fn enters_jump(&mut self) -> Result<(), String> {
        self.leaves_well()?;
        self.goes(Goal::Jump(id(TATOO_SYSTEM)))?;
        self.until_told(15.0, TravelStep::Entered(id(TATOOINE)))
    }

    /// Flies so far away from Dantooine that a jump can begin.
    pub fn leaves_well(&mut self) -> Result<(), String> {
        self.goes(Goal::Cruise(None))?;
        let well_km = DANTOOINE_KM * WELL_RADII;
        self.until(ahead(1.0), 60.0, |trip| {
            Ok(trip.above(DANTOOINE, DANTOOINE_KM)? > well_km * 1.2)
        })?;
        self.order(TravelOrder::Stop).map(drop)
    }

    /// The flight of the proof without a look at it.
    pub fn flies_to_tatooine(&mut self) -> Result<(), String> {
        self.journey_to_tatooine(|_| Ok(())).map(drop)
    }

    /// The flight of the proof. `between` runs in the middle of each part.
    pub fn journey_to_tatooine(
        &mut self,
        between: impl Fn(&mut Self) -> Result<(), String>,
    ) -> Result<Flight, String> {
        let jump = Goal::Jump(id(TATOO_SYSTEM));
        let too_close = self.order(TravelOrder::Go(jump))?;
        // Straight away from the planet until the ship can jump.
        self.goes(Goal::Cruise(None))?;
        self.fly(ahead(1.0), 2.0)?;
        between(self)?;
        let well_km = DANTOOINE_KM * WELL_RADII;
        let at_well = |trip: &mut Self| Ok(trip.above(DANTOOINE, DANTOOINE_KM)? > well_km * 1.2);
        self.until(ahead(1.0), 30.0, |trip| {
            Ok(trip.above(DANTOOINE, DANTOOINE_KM)? > well_km / 2.0)
        })?;
        between(self)?;
        self.until(ahead(1.0), 30.0, at_well)?;
        self.order(TravelOrder::Stop)?;
        let left_km = self.above(DANTOOINE, DANTOOINE_KM)?;

        self.goes(jump)?;
        self.fly(ahead(1.0), 3.0)?;
        between(self)?;
        self.until_told(10.0, TravelStep::Entered(id(TATOOINE)))?;
        self.fly(Command::default(), 8.0)?;
        between(self)?;
        self.until_told(60.0, TravelStep::Interdicted(Some(id(LANE))))?;
        self.fly(Command::default(), 3.0)?;
        between(self)?;
        self.fly(Command::default(), 3.0)?;
        let enemies = self.enemies()?;

        // The pirates fire while the drive charges.
        self.goes(Goal::Jump(id(TATOOINE)))?;
        self.until_told(10.0, TravelStep::Entered(id(TATOOINE)))?;
        let alone = self.enemies()?[1] == 0;
        self.fly(Command::default(), 30.0)?;
        between(self)?;
        self.until_told(90.0, TravelStep::Exited(id(TATOOINE)))?;
        self.fly(Command::default(), 1.0)?;
        Ok(Flight {
            too_close,
            left_km,
            enemies,
            alone,
        })
    }
}

/// What was seen on the flight of the proof.
pub struct Flight {
    pub too_close: Option<Refusal>,
    pub left_km: f64,
    /// The pirates that aim at the ship, and all of them.
    pub enemies: [usize; 2],
    /// Whether nobody came along into the second jump.
    pub alone: bool,
}

pub fn long(way: [f64; 3]) -> f64 {
    way.iter().map(|part| part * part).sum::<f64>().sqrt()
}

/// A player flies from Dantooine to Tatooine and is pulled out of the jump.
pub fn proof() -> Result<String, String> {
    let mut trip = Trip::new(true)?;
    let flight = trip.journey_to_tatooine(|_| Ok(()))?;
    let high_km = trip.above(TATOOINE, TATOOINE_KM)?;
    let to_planet = trip.seen_from(TATOOINE)?.map(|part| -part as f32);
    let to_sun = trip.seen_from(TATOO)?.map(|part| -part as f32);
    let nose_deg = apart(trip.nose()?, to_planet);
    // The planet is in front of the ship, and the sun is behind it.
    let sun_deg = apart(trip.nose()?, to_sun);
    let travel = trip.travel()?;
    let steps: Vec<String> = (trip.told.iter())
        .map(|(at, what)| format!("{what:?} at {at:.1} s"))
        .collect();
    let dead = trip
        .drive
        .universe
        .craft(trip.ship)
        .and_then(|craft| craft.systems);
    let hull = dead.map(|systems| systems.hull);
    let shape: Vec<std::mem::Discriminant<TravelStep>> = (trip.told.iter())
        .map(|(_, what)| std::mem::discriminant(what))
        .collect();
    let (dantooine, tatooine) = (id(DANTOOINE), id(TATOOINE));
    let wanted = [
        TravelStep::Charging(Goal::Cruise(None)),
        TravelStep::Started(None),
        TravelStep::Ended(Some(dantooine)),
        TravelStep::Charging(Goal::Jump(tatooine)),
        TravelStep::Entered(tatooine),
        TravelStep::Interdicted(Some(id(LANE))),
        TravelStep::Charging(Goal::Jump(tatooine)),
        TravelStep::Entered(tatooine),
        TravelStep::Exited(tatooine),
    ];
    let is_right = trip.told.iter().map(|(_, what)| *what).eq(wanted)
        && shape.len() == wanted.len()
        && flight.too_close == Some(Refusal::TooClose(dantooine))
        && flight.left_km > DANTOOINE_KM * WELL_RADII
        && flight.enemies[0] >= 2
        && flight.enemies[1] == 3
        && flight.alone
        && travel.is_none()
        && (high_km - TATOOINE_KM / 10.0).abs() < 5.0
        && nose_deg < 5.0
        && sun_deg > 170.0
        && trip.moved < 0.003
        && trip.homes.len() == 3
        && trip.homes[1..].iter().all(|home| home.0 >= FIRST_OWN_CELL);
    check(
        is_right,
        format!(
            "{}. A jump {START_KM:.0} km above Dantooine was refused with {:?}, and the ship jumped {:.0} km above it. {} of {} pirates aimed at it, and none came along: {}. It has {hull:?} points of its hull. It came out {high_km:.1} km above Tatooine with its nose {nose_deg:.1} degrees beside the planet and {sun_deg:.1} degrees away from the sun. Its cells were {:?}. The player inside of it moved by at most {:.2} mm",
            steps.join(", "),
            flight.too_close,
            flight.left_km,
            flight.enemies[0],
            flight.enemies[1],
            flight.alone,
            trip.homes,
            trip.moved * 1_000.0
        ),
    )
}

impl Trip {
    /// A mod ends what the ship does.
    pub fn interrupt(&mut self) -> Result<(), String> {
        let ship = self.ship;
        if !self.drive.universe.interrupt_travel(ship) {
            return Err("the ship does not travel".to_string());
        }
        (self.lifecycle).push(RecordedCellLifecycle::InterruptTravel { ship });
        self.fly(Command::default(), 0.1)
    }
}

impl Trip {
    /// The place where a ship comes out that arrives at `to`, in millimetres from the middle of
    /// `to`, and the direction in which that is.
    pub fn way_out(&self, to: InternId) -> Result<([i64; 3], DVec3), String> {
        let (catalog, galaxy_ms) = (&self.catalog, self.drive.universe.galaxy_ms());
        let system = catalog.place(to).ok_or("no such place")?.system;
        let rules = catalog.travel_in(system).ok_or("no travel rules")?;
        let way = catalog.way_out(to, galaxy_ms).ok_or("no way out")?;
        let far_m = rules.arrives_m(&Arrival {
            catalog,
            ship: id(COURIER),
            galaxy_ms,
            at: to,
            ships_there: 0,
            most_ships: usize::MAX,
        });
        let far_mm = catalog.radius_mm(to) as f64 + far_m * 1_000.0;
        Ok((way.map(|part| (part * far_mm).round() as i64), way))
    }

    /// Puts couriers into a new cell `cell`, close to where a ship comes out that arrives at `to`.
    /// `places` are in metres from there.
    pub fn crowd(
        &mut self,
        to: InternId,
        cell: CellId,
        places: impl IntoIterator<Item = [f64; 3]>,
    ) -> Result<Vec<SimId>, String> {
        let (out, _) = self.way_out(to)?;
        let drive = &mut self.drive;
        let planet = drive.universe.space_zone(Origin::At(to));
        let mut frame = CellFrame::root(cell).of_kind(CellKind::Space);
        (frame.gravity, frame.medium) = (GravityField::ZeroG, Medium::Vacuum);
        frame.origin_mm = std::array::from_fn(|axis| planet[axis] + out[axis]);
        let level = level_for(cell, &drive.level);
        (drive.universe).activate_cell(cell, frame, level, WorldConfig::one_seat())?;
        let vehicles = Arc::clone(drive.level.vehicles());
        let def = vehicles.vehicle(id(COURIER)).ok_or("there is no courier")?;
        let mut all = Vec::new();
        for at in places {
            let at = CraftPos::from_metres(at).ok_or("the place is out of reach")?;
            let body = RigidState::at(at, DetQuat::IDENTITY);
            let craft = vehicles.new_craft(def, body, Medium::Vacuum, PartInstanceId::default);
            let new = drive.universe.spawn_craft_in_cell(cell, &craft);
            all.push(new.ok_or("no number is left")?);
        }
        Ok(all)
    }

    /// So many ships can be at a place before others wait.
    pub fn set_room(&mut self, most_ships: u32) -> Result<(), String> {
        let universe = &mut self.drive.universe;
        for cell in universe.active_cell_ids() {
            let cell = universe.cell_mut(cell).ok_or("no cell")?;
            let mut rules = cell.sim().rules().clone();
            rules.space.travel.most_ships = most_ships;
            cell.sim_mut().set_rules(Arc::new(rules));
        }
        Ok(())
    }
}
