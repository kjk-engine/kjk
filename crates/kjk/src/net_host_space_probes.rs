//! Checks of the universe that `kjk net host-space` hosts. The level is the stage's own one
//! without the parts that come from a game.

use std::collections::{BTreeMap, BTreeSet};
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use kjk_game::by_hand::Outfit;
use kjk_game::host_cells::{LoadedCell, LoadsCells};
use kjk_game::own_host::{self, Joins, OwnHost, PAD, Spec, begin};
use kjk_game::stage_cells::{self, StageCells};
use kjk_game::stream_loader::CellKey;
use kjk_game::{
    arena, console_view, installs, net_join, own_host_probes, solo, space_arena, space_bodies,
};
use net::io::Udp;
use net::netem::Conditions;
use net::session::cells_msg::CellPlace;
use net::session::{Client, ClientConfig, ClientEvent};
use net::{NetTime, Peer, Transport};
use sim::action::{Action, CheatOrder, Goal, TravelOrder};
use sim::cheats::Rule;
use sim::combat::Sheet;
use sim::inventory::{Catalog, ItemFacts, slots};
use sim::motion::AnimTable;
use sim::notice::Notice;
use sim::probe::{Checks, check, library_of};
use sim::{
    CellId, CellKind, Command, InternId, Level, Origin, RuleBook, Seat, SimId, Snapshot,
    StepReason, TickInput, TravelStep, Universe, WorldConfig, buttons,
};
use universe_host::host::{CellChange, Cells};

const PILOT: Seat = Seat(0);
const COURIER: &str = "kjk.vehicles:vehicle/courier";
/// The planet that the station of the space stage goes round.
const PRIME: &str = "kjk.space:body/halvane_prime";
const DANTOOINE: &str = "kjk.space:body/dantooine";
/// The area of KOTOR where ships can land.
const COURTYARD: &str = "kjk.space:site/dantooine_courtyard";
const OPEN_SPACE: &str = "open space";

/// The stage as a level, without a picture and without the files of a game.
fn level(ports: &server_port::Ports) -> Level {
    let (solids, anims) = (space_arena::collision(), AnimTable::stand_in());
    Level::new(space_arena::NAME, Arc::new(solids), Arc::new(anims))
        .with_stage_plugins(Vec::new())
        .with_nav(Arc::new(space_arena::nav()))
        .with_vehicles(Arc::clone(ports.vehicles()))
        .with_universe(Arc::clone(ports.stars()))
        .with_kind(CellKind::Space)
        .with_crafts(space_arena::crafts_in(ports.stars(), ports.vehicles()))
}

fn ports() -> Result<server_port::Ports, String> {
    installs::stage_ports_of(crate::engine())
}

/// The courier in `world`.
fn courier(world: &Snapshot) -> Option<SimId> {
    ship_in(world, InternId::of(COURIER))
}

/// The ship of the class `class` in `world`.
fn ship_in(world: &Snapshot, class: InternId) -> Option<SimId> {
    let mut crafts = world.crafts.iter();
    crafts
        .find(|(_, craft)| craft.body.is_some_and(|body| body.class == class))
        .map(|(id, _)| *id)
}

struct Stage {
    universe: Universe,
    ship: SimId,
    tick: u64,
    told: Vec<TravelStep>,
}

impl Stage {
    fn new() -> Result<Self, String> {
        Self::among(&ports()?)
    }

    fn among(ports: &server_port::Ports) -> Result<Self, String> {
        let level = level(ports);
        // The stage names the ship beside the pad first and the station second.
        let first = level
            .crafts()
            .first()
            .ok_or("the stage has no ship")?
            .vehicle;
        let sheet = Sheet::dev_jedi();
        let rules = Arc::new(RuleBook::defaults());
        let mut universe = begin((level, sheet), rules, 2, false)?;
        let mut cells = own_host::cells(sheet, &Vec::new());
        for seat in [PILOT, Seat(1)] {
            let new = cells.new_character(seat, &[PAD].into());
            let new = new.ok_or("the pad does not run")?;
            universe.add_character(seat, &new)?;
        }
        Self::with_ship(universe, first)
    }

    /// The stage in `universe`, before its first tick.
    fn of(universe: Universe) -> Result<Self, String> {
        Self::with_ship(universe, InternId::of(COURIER))
    }

    /// The same when the ship beside the pad is of the class `class`.
    fn with_ship(mut universe: Universe, class: InternId) -> Result<Self, String> {
        let pad = universe.cell_mut(PAD).ok_or("there is no pad")?;
        let ship = ship_in(&pad.snapshot(), class).ok_or("the ship beside the pad is gone")?;
        Ok(Self {
            universe,
            ship,
            tick: 0,
            told: Vec::new(),
        })
    }

    /// A tick with what the pilot does. The answer is what the pilot is told.
    fn step(&mut self, action: Option<Action>) -> Vec<Notice> {
        self.step_with(Command::default(), action)
    }

    /// The same with the keys that the pilot holds.
    fn step_with(&mut self, command: Command, action: Option<Action>) -> Vec<Notice> {
        self.tick += 1;
        let mut input = TickInput::default();
        input.insert(PILOT, command);
        if let Some(action) = action {
            input.act(PILOT, action);
        }
        let _ = (self.universe).step(self.tick, &input, 8, StepReason::Authority);
        let travels = self.universe.last_travels().iter();
        self.told.extend(
            travels
                .filter(|event| event.ship == self.ship)
                .map(|event| event.what),
        );
        let cells = self.universe.active_cell_ids();
        let mut told = Vec::new();
        for cell in cells {
            let notices = self.universe.cell_mut(cell).map(|cell| cell.take_notices());
            told.extend(notices.into_iter().flatten().map(|(_, notice)| notice));
        }
        told
    }

    /// Whether somebody sits at the helm of the courier.
    fn is_seated(&mut self) -> Result<bool, String> {
        let craft = self.universe.craft(self.ship).ok_or("no ship")?;
        Ok((craft.seats).is_some_and(|seats| seats.0[0].occupant.is_some()))
    }

    fn goes(&mut self, goal: Goal) -> Result<(), String> {
        let cell = self.universe.seat_cell(PILOT).ok_or("no pilot")?;
        let action = Box::new(Action::OrderTravel(TravelOrder::Go(goal)));
        let told = self.step(Some(Action::InCell { cell, action }));
        let refusal = (told.iter()).find(|told| matches!(told, Notice::CannotTravel(_)));
        refusal.map_or(Ok(()), |why| Err(format!("{goal:?}: {why:?}")))
    }

    fn until(&mut self, wanted: TravelStep, seconds: u32) -> Result<(), String> {
        for _ in 0..seconds * 125 {
            if self.told.contains(&wanted) {
                return Ok(());
            }
            self.step(None);
        }
        Err(format!("no {wanted:?} in {seconds} s: {:?}", self.told))
    }

    fn place(&mut self) -> Result<(CellId, [f64; 3]), String> {
        let cell = self.universe.entity_cell(self.ship).ok_or("no ship")?;
        let craft = self.universe.craft(self.ship).ok_or("no ship")?;
        Ok((cell, craft.body.ok_or("no ship")?.body.pos.metres()))
    }
}

/// A player gets into the courier beside the pad, takes off, and lands on the field. The
/// other player stays on the pad.
fn there_and_back() -> Result<String, String> {
    let mut stage = Stage::new()?;
    for _ in 0..125 {
        stage.step(None);
    }
    let vehicle = stage.ship;
    stage.step(Some(Action::EnterSeat { vehicle, seat: 0 }));
    if !stage.is_seated()? {
        return Err("nobody sits at the helm".to_string());
    }
    let (_, parked) = stage.place()?;
    stage.goes(Goal::Launch)?;
    let site = InternId::of(space_arena::SITE);
    let of = space_arena::beside();
    stage.until(TravelStep::Launched(site), 20)?;
    stage.until(TravelStep::Risen(of), 20)?;
    let (home, _) = stage.place()?;
    let space = stage
        .universe
        .place_in_space(home)
        .map(|(origin, _)| origin);
    stage.goes(Goal::Land(site))?;
    stage.until(TravelStep::Landed(site), 30)?;
    for _ in 0..125 {
        stage.step(None);
    }
    let (back, at) = stage.place()?;
    let [x, y] = space_arena::LANDINGS[0].map(f64::from);
    let off_m = (at[0] - x).hypot(at[1] - y);
    let stayed = stage.universe.seat_cell(Seat(1)) == Some(PAD);
    let came = stage.universe.seat_cell(PILOT) == Some(PAD);
    check(
        parked[0].abs() < 0.1
            && home != PAD
            && space == Some(Origin::At(of))
            && back == PAD
            && off_m < 0.5
            && (0.5..6.0).contains(&at[2])
            && stayed
            && came,
        format!(
            "the courier stood at {parked:.2?}, came out in {home:?} at {space:?}, and stands at {at:.2?} in {back:?}, {off_m:.2} m beside its place. The pilot is back {came}, and the other player stayed {stayed}"
        ),
    )
}

/// The records of the sample project in the folder `$folder`.
macro_rules! project {
    ($folder:literal, $($file:literal),+) => {
        [$(include_str!(concat!(
            "../../../samples/projects/", $folder, "/records/", $file, ".rec.toml"
        ))),+]
    };
}

/// The star systems and ports of KOTOR 2 with the records `texts` of the project `project`.
fn ports_of(project: &str, texts: &[&str]) -> Result<server_port::Ports, String> {
    let engine = crate::engine();
    let mut changes = Vec::new();
    for text in texts {
        changes.push((
            project.to_string(),
            record::parse_record_toml(text, project)?,
        ));
    }
    let game = vfs::Game::Kotor2;
    let records = content_catalog::records_of(engine, game)?;
    installs::stage_ports_with(engine, game, records.with(&changes)?)
}

/// A ship takes off from the space stage with the star systems of KOTOR, and with those of
/// KOTOR 2.
fn leaves_in_both_games() -> Result<String, String> {
    let engine = crate::engine();
    let mut said = Vec::new();
    for game in [vfs::Game::Kotor1, vfs::Game::Kotor2] {
        let records = content_catalog::records_of(engine, game)?;
        let ports = installs::stage_ports_with(engine, game, records)
            .map_err(|why| format!("{game:?}: {why}"))?;
        let mut stage = Stage::among(&ports)?;
        for _ in 0..125 {
            stage.step(None);
        }
        let vehicle = stage.ship;
        stage.step(Some(Action::EnterSeat { vehicle, seat: 0 }));
        stage.goes(Goal::Launch)?;
        let beside = space_arena::beside_in(ports.stars());
        (stage.until(TravelStep::Risen(beside), 40)).map_err(|why| format!("{game:?}: {why}"))?;
        said.push(format!("{game:?} with {} ports", ports.planets().len()));
    }
    Ok(format!("a ship took off in {}", said.join(" and in ")))
}

/// The galaxies of two sample projects replace the one of kjk. The stage is then beside the
/// station where the players of the project begin. A ship takes off from it in Frontier, and it
/// may jump to another star system of the project.
fn in_a_project() -> Result<String, String> {
    let frontier = project!("frontier", "stars", "ship", "trade");
    let gate_lanes = project!("gatelanes", "sectors", "ships", "goods");
    let gates = ports_of("gatelanes", &gate_lanes)?;
    let stars = ports_of("frontier", &frontier)?;
    let mut says = Vec::new();
    for (ports, wanted) in [
        (&gates, "gatelanes:station/ore_belt_factory"),
        (&stars, "frontier:station/haven_dock"),
    ] {
        let beside = space_arena::station_in(ports.stars());
        let of = space_arena::beside_in(ports.stars());
        let has_sky = space_arena::in_the_sky(ports.stars()).is_some();
        if beside != Some(wanted) || of != InternId::of(wanted) || !has_sky {
            return Err(format!(
                "the stage is beside {beside:?} and not beside {wanted}, sky {has_sky}"
            ));
        }
        says.push(wanted);
    }
    let mut stage = Stage::among(&stars)?;
    let pad = stage.universe.cell_mut(PAD).ok_or("there is no pad")?;
    let pathfinder = InternId::of("frontier:vehicle/pathfinder");
    if ship_in(&pad.snapshot(), pathfinder) != Some(stage.ship) {
        return Err("the Pathfinder does not wait beside the pad in Frontier".into());
    }
    for _ in 0..125 {
        stage.step(None);
    }
    let vehicle = stage.ship;
    stage.step(Some(Action::EnterSeat { vehicle, seat: 0 }));
    stage.goes(Goal::Launch)?;
    let haven = InternId::of("frontier:station/haven_dock");
    stage.until(TravelStep::Risen(haven), 40)?;
    let forge = InternId::of("frontier:system/forge");
    stage.goes(Goal::Jump(forge))?;
    Ok(format!(
        "the stage is beside {}. The Pathfinder takes off from it in Frontier and prepares for a jump to Forge",
        says.join(" and ")
    ))
}

/// A player gets into the courier beside the pad and leaves the seat again. The courier floats, and
/// the pad is higher than the lowest part of its hull.
fn gets_out() -> Result<String, String> {
    let mut stage = Stage::of(hosted()?)?;
    for _ in 0..125 {
        stage.step(None);
    }
    let vehicle = stage.ship;
    stage.step(Some(Action::EnterSeat { vehicle, seat: 0 }));
    let sat = stage.is_seated()?;
    let press = Command {
        buttons: buttons::USE,
        ..Command::default()
    };
    stage.step_with(press, None);
    for _ in 0..125 {
        stage.step(None);
    }
    let sits = stage.is_seated()?;
    let pad = stage.universe.cell_mut(PAD).ok_or("there is no pad")?;
    let world = pad.snapshot();
    let body = world.body(PILOT).ok_or("there is no player")?;
    let at = (body.player).ok_or("the player has no place")?;
    let far_m = (0..2)
        .map(|axis| (at.origin[axis] * collision::UNIT - space_arena::SPAWN[axis]).powi(2))
        .sum::<f32>()
        .sqrt();
    check(
        sat && !sits && at.ground.is_some() && far_m < 5.0,
        format!(
            "in the seat {sat}, after leaving it {sits}, {far_m:.1} m from the place where the player begins, on the ground {}",
            at.ground.is_some()
        ),
    )
}

/// Every landing place is on the field, and a character can walk there from the pad.
fn places() -> Result<String, String> {
    let nav = space_arena::nav();
    let mut wrong = Vec::new();
    for [x, y] in space_arena::LANDINGS {
        if nav
            .route(space_arena::SPAWN, [x, y, 0.0], false, &|_| true)
            .is_none()
        {
            wrong.push([x, y]);
        }
    }
    check(
        wrong.is_empty(),
        format!("landing places without a way from the pad: {wrong:?}"),
    )
}

/// Loads a field for each area of a game, because the checks have no files of one.
struct Fields {
    level: Level,
    asked: Vec<CellId>,
}

impl LoadsCells for Fields {
    fn begin(&mut self, cell: CellId, _: &CellKey) {
        self.asked.push(cell);
    }

    fn cancel(&mut self, cell: CellId) {
        self.asked.retain(|asked| *asked != cell);
    }

    fn finished(&mut self) -> Vec<(CellId, Result<LoadedCell, String>)> {
        let field = |cell| {
            let loaded = LoadedCell {
                level: self.level.clone(),
                config: WorldConfig::one_seat(),
                digest: self.level.id().digest,
            };
            (cell, Ok(loaded))
        };
        self.asked.drain(..).map(field).collect()
    }
}

/// The game of one player, which has the host in the same program.
struct Alone {
    goals: Goals,
    client: Client,
    /// The space stage and the ports, by their names.
    levels: BTreeMap<String, Level>,
    /// Where each cell is that the player was in, in this order.
    been: Vec<String>,
    places: BTreeMap<CellId, String>,
    ended: Option<String>,
}

impl Alone {
    /// The level of the area `name`.
    fn level(&self, name: &str) -> Result<Level, String> {
        let known = self.levels.get(name).cloned();
        known.ok_or_else(|| format!("there is no {name}"))
    }

    fn hear(&mut self, now: NetTime, event: ClientEvent) {
        match event {
            ClientEvent::NeedLevel(_) => {
                self.places.insert(PAD, space_arena::NAME.into());
                let level = self.level(space_arena::NAME);
                self.client.provide_level(now, level);
            }
            ClientEvent::NeedCell { cell, place, .. } => {
                let level_like = |like: &Option<Box<CellPlace>>| match like.as_deref() {
                    Some(CellPlace::Record(name)) => self.level(name),
                    Some(CellPlace::Module(request)) => self.level(&request.module),
                    _ => Err("a place that is like nothing".into()),
                };
                let (name, level) = match &place {
                    CellPlace::Record(name) => (name.clone(), self.level(name)),
                    CellPlace::Space { like } => (
                        "open space".into(),
                        level_like(like).map(|level| level.as_open_space()),
                    ),
                    CellPlace::Inside { ship, like } => {
                        let level = level_like(like).and_then(|level| {
                            let room = level.inside_of(*ship);
                            room.ok_or_else(|| "a ship without a room".to_string())
                        });
                        ("the room of the ship".into(), level)
                    }
                    CellPlace::Module(request) => {
                        (request.module.clone(), self.level(&request.module))
                    }
                };
                self.places.insert(cell, name);
                self.client.provide_cell(now, cell, level);
            }
            ClientEvent::Ended(why) => self.ended = Some(why.to_string()),
            _ => {}
        }
    }

    /// Flies from the pad to the planet, down to its area, and back into space. An order that
    /// cannot be carried out is refused, so both orders in space are given in turns.
    fn fly(&mut self, turn: u32) {
        let Some((vehicle, is_going)) = self.client.authority().and_then(|world| {
            let ship = courier(world)?;
            let is_going = |(id, craft): &(SimId, sim::craft::CraftState)| {
                *id == ship && craft.travel.is_some()
            };
            Some((ship, world.crafts.iter().any(is_going)))
        }) else {
            return;
        };
        if is_going {
            return;
        }
        let goal = match (self.been.len(), turn % 2) {
            (0 | 1, _) => {
                self.client.act(Action::EnterSeat { vehicle, seat: 0 });
                Goal::Launch
            }
            (3, _) => Goal::Launch,
            (_, 0) => Goal::Land(self.goals.site),
            (_, _) => self.goals.way,
        };
        self.client.act(Action::OrderTravel(TravelOrder::Go(goal)));
    }
}

/// Where a player flies, and the name of the area there.
#[derive(Clone)]
struct Goals {
    /// How the ship gets near the planet.
    way: Goal,
    site: InternId,
    area: String,
}

/// The network client of one player joins the host in the same program, takes the helm of the
/// courier, flies to another planet, lands there and takes off again. The host ends with the
/// session. The planet is Halvane Prime with its port, or Dantooine with the `courtyard` of
/// KOTOR. The jump to Dantooine takes most of a minute.
fn alone(courtyard: bool) -> Result<String, String> {
    let (ports, sheet) = (ports()?, Sheet::dev_jedi());
    let areas = stage_cells::areas(ports.stars(), space_arena::NAME);
    let goals = match courtyard {
        true => {
            let site = InternId::of(COURTYARD);
            let area = areas.iter().find(|area| area.site == Some(site));
            Goals {
                way: Goal::Jump(InternId::of(DANTOOINE)),
                site,
                area: area.ok_or("no landing in the courtyard")?.module.clone(),
            }
        }
        false => Goals {
            way: Goal::Cruise(Some(InternId::of(PRIME))),
            site: server_port::site(PRIME),
            area: ports.level(PRIME).name().to_string(),
        },
    };
    let ground = collision::BoxWorld::floor(server_port::GROUND_M, 2.6, server_port::THICK_M);
    let anims = Arc::new(AnimTable::stand_in());
    let field = Level::new(&goals.area, Arc::new(ground), anims)
        .with_stage_plugins(Vec::new())
        .with_vehicles(Arc::clone(ports.vehicles()))
        .with_universe(Arc::clone(ports.stars()));
    let pad = level(&ports);
    let rules = Arc::new(RuleBook::defaults());
    let modes = crate::builtin_combat_modes();
    let spec = Spec {
        joins: Joins::Nobody,
        sheet,
        conditions: Conditions::default(),
        profile: None,
        combat_modes: &modes,
        status: &|_| {},
    };
    let who = |name: &str| solo::credentials_with_rules(name, Vec::new(), &rules);
    let server = own_host::server(&pad, &spec.joins, 1, who("host"));
    let universe = begin((pad.clone(), sheet), Arc::clone(&rules), 1, false)?;
    let planets = ports.planets().iter();
    let planets: own_host::Ports = planets
        .map(|planet| {
            let level = ports.level(planet).with_stage_plugins(Vec::new());
            (server_port::site(planet), level)
        })
        .collect();
    let loader = Fields {
        level: field.clone(),
        asked: Vec::new(),
    };
    let key = Box::new(|module: &str| CellKey::module(vfs::Game::Kotor1, module));
    let cells = own_host::cells(sheet, &planets);
    let cells = StageCells::with_loader(cells, &areas, ("k1", key), Box::new(loader));
    let mut host = Some(OwnHost::run(universe, server, Box::new(cells), &spec)?);

    let clock = solo::clock();
    let own = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
    let mut udp = Udp::bind(own, clock).map_err(|why| why.to_string())?;
    let address = host.as_ref().map(OwnHost::address);
    let address = Peer::Addr(address.ok_or("no host")?);
    let config = ClientConfig::default();
    let client = Client::connect(who("player"), address, 7, solo::now(), config);
    let levels = planets.into_iter().map(|(_, level)| level);
    let own = courtyard.then_some(field);
    let levels = levels.chain([pad.clone()]).chain(own);
    let way = [space_arena::NAME, OPEN_SPACE, &goals.area, OPEN_SPACE].map(str::to_string);
    let mut player = Alone {
        goals,
        client: client.map_err(|why| why.to_string())?,
        levels: levels
            .map(|level| (level.name().to_string(), level))
            .collect(),
        been: Vec::new(),
        places: BTreeMap::new(),
        ended: None,
    };
    let begun = Instant::now();
    let mut ticks = 0;
    for turn in 0u32.. {
        let now = solo::now();
        while let Some(datagram) = Transport::recv(&mut udp) {
            let bytes = &datagram.bytes;
            player.client.receive(now, datagram.from, bytes);
        }
        while let Some(event) = player.client.poll_event() {
            player.hear(now, event);
        }
        let home = player.client.home_cell();
        let place = home.and_then(|home| player.places.get(&home)).cloned();
        if let Some(place) = place.filter(|place| player.been.last() != Some(place)) {
            player.been.push(place);
        }
        if turn.is_multiple_of(250) {
            player.fly(turn / 250);
        }
        player.client.frame(now, Command::default());
        ticks = (player.client.authority()).map_or(ticks, |world| world.tick);
        while let Some((to, bytes)) = player.client.poll_transmit(now) {
            Transport::send(&mut udp, to, &bytes);
        }
        let is_done = player.been == way;
        if is_done {
            host = None;
        }
        if player.ended.is_some() || begun.elapsed() > Duration::from_secs(150) {
            let is_right = is_done && host.is_none() && player.ended.is_some();
            let took = begun.elapsed().as_secs_f32();
            let (been, ended) = (&player.been, &player.ended);
            return check(
                is_right,
                format!(
                    "the player was in {been:?} within {took:.0} s, in which the world took {ticks} ticks. Then: {ended:?}"
                ),
            );
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    Err("no turn is left".to_string())
}

/// Somebody stands in the room of a ship at a port of a station. The stage, the space around the
/// ship and the room run already, and the area behind the port gets a place too.
fn area_for_who_stands() -> Result<String, String> {
    let ports = ports()?;
    let areas = stage_cells::areas(ports.stars(), space_arena::NAME);
    let site = InternId::of(COURTYARD);
    let area = areas.iter().find(|area| area.site == Some(site));
    let area = area.ok_or("no area for the port")?.clone();
    let loader = Fields {
        level: level(&ports),
        asked: Vec::new(),
    };
    let key = Box::new(|module: &str| CellKey::module(vfs::Game::Kotor1, module));
    let own = own_host::cells(Sheet::dev_jedi(), &Vec::new());
    let mut cells = StageCells::with_loader(own, &areas, ("k1", key), Box::new(loader));
    let (used, active) = (BTreeMap::new(), BTreeSet::from([PAD]));
    // The universe itself runs the space and the room.
    let living = 2;
    let begins = (1..=10).find(|tick| {
        cells.active_budget(living, usize::from(sim::MAX_ACTIVE_CELLS));
        cells.sites_wanted(&[(site, area.module.clone())]);
        let changes = cells.choose(*tick, &used, &active);
        let mut changes = changes.iter();
        changes.any(|change| matches!(change, CellChange::Activate(new) if new.cell == area.cell))
    });
    check(
        begins.is_some(),
        format!("the area behind the port begins after this many ticks: {begins:?}"),
    )
}

const MEDPAC: &str = "medpac";

/// The space stage with a player who hosts it. The player has a character before anybody joins, with
/// the things that a player of the arena has, three medpacs and 250 credits.
fn hosted() -> Result<Universe, String> {
    let saber = ItemFacts {
        slots: 1 << slots::RIGHT_WEAPON,
        weapon: Sheet::dev_jedi().weapons[0],
        ..ItemFacts::plain(arena::SABER)
    };
    let medpac = ItemFacts {
        stacking: 99,
        ..ItemFacts::plain(MEDPAC)
    };
    // The console and the inventory work only in an area with a module, which this stage has too.
    let ground = sim::determinism::proving_ground();
    let mut module = (**ground.module().ok_or("the ground has no module")?).clone();
    module.placements.clear();
    module.entry = space_arena::entry();
    let level = level(&ports()?)
        .with_module(module)
        .with_scripts(library_of([], Catalog::new([saber, medpac])))
        .with_arena(space_arena::rules());
    let sheet = Sheet::dev_jedi();
    let mut universe = begin((level, sheet), Arc::new(RuleBook::defaults()), 2, false)?;
    let items = [(MEDPAC.to_string(), 3)];
    let outfit = Outfit {
        gold: Some(250),
        items: &items,
        ..Outfit::default()
    };
    let mut cells = own_host::cells(sheet, &Vec::new());
    own_host::move_in(&mut universe, &mut *cells, outfit)?;
    Ok(universe)
}

/// The host takes off from the space stage. In space the host sees the same things and credits as on
/// the pad, and can still cheat.
fn things_in_space() -> Result<String, String> {
    let mut stage = Stage::of(hosted()?)?;
    for _ in 0..125 {
        stage.step(None);
    }
    let shown = |stage: &mut Stage| {
        let home = stage.universe.seat_cell(PILOT).ok_or("no pilot")?;
        let cell = stage.universe.cell_mut(home).ok_or("no pilot")?;
        let world = cell.snapshot();
        let mut had: Vec<(String, u16, Option<u8>)> = (world.goods.items.iter())
            .map(|(_, item)| (item.template.clone(), item.stack, item.slot))
            .collect();
        had.sort();
        Ok::<_, String>((home, had, world.goods.credits(PILOT), world.cheats.rule))
    };
    stage.step(Some(Action::Cheat(CheatOrder::Policy(Rule::Host))));
    let (on_pad, had, gold, _) = shown(&mut stage)?;
    let vehicle = stage.ship;
    stage.step(Some(Action::EnterSeat { vehicle, seat: 0 }));
    if !stage.is_seated()? {
        return Err("nobody sits at the helm".to_string());
    }
    stage.goes(Goal::Launch)?;
    stage.until(TravelStep::Risen(space_arena::beside()), 40)?;
    // The first tick in another cell gathers the items.
    stage.step(None);
    let (in_space, has, credits, rule) = shown(&mut stage)?;
    let template = MEDPAC.to_string();
    let told = stage.step(Some(Action::Cheat(CheatOrder::Item { template, count: 2 })));
    stage.step(Some(Action::Cheat(CheatOrder::Credits(100))));
    stage.step(None);
    let (_, more, richer, _) = shown(&mut stage)?;
    let cell = stage.universe.cell_mut(in_space).ok_or("no cell")?;
    let dump = kjk_game::dumped_loot(cell.sim().level().clone(), cell.snapshot())?;
    check(
        on_pad == PAD
            && in_space != PAD
            && had.contains(&(MEDPAC.to_string(), 3, None))
            && gold == 250
            && (&has, credits) == (&had, gold)
            && rule == Rule::Host
            && more.contains(&(MEDPAC.to_string(), 5, None))
            && richer == 350
            && dump["gold"] == 350,
        format!(
            "on the pad {had:?} and {gold} credits, in {in_space:?} {has:?} and {credits} credits with the cheats {rule:?}. After an order of two more medpacs and 100 credits {more:?} and {richer} credits, told {told:?}. A dump tells of {} credits",
            dump["gold"]
        ),
    )
}

/// The game of the player who plays the space stage alone asks its own host for the rule of the
/// cheats, as it does in a game of KOTOR.
fn asks_for_cheats() -> Result<String, String> {
    plays_alone(console_view::probes::asks_its_own_host)
}

/// The game of the player who plays the space stage alone, with the host in the same program.
fn plays_alone(
    plays: impl FnOnce(net_join::Joining, Level, Snapshot) -> Result<String, String>,
) -> Result<String, String> {
    let (ports, sheet) = (ports()?, Sheet::dev_jedi());
    let pad = level(&ports);
    let rules = Arc::new(RuleBook::defaults());
    let modes = crate::builtin_combat_modes();
    let spec = Spec {
        joins: Joins::Nobody,
        sheet,
        conditions: Conditions::default(),
        profile: None,
        combat_modes: &modes,
        status: &|_| {},
    };
    let who = |name: &str| solo::credentials_with_rules(name, Vec::new(), &rules);
    let server = own_host::server(&pad, &spec.joins, 1, who("host"));
    let mut universe = begin((pad.clone(), sheet), Arc::clone(&rules), 1, false)?;
    let start = universe.cell_mut(PAD).ok_or("there is no pad")?.snapshot();
    let cells = own_host::cells(sheet, &Vec::new());
    let host = OwnHost::run(universe, server, cells, &spec)?;
    let mut joining = net_join::connect_with_rules(
        Peer::Addr(host.address()),
        who("player"),
        None,
        Conditions::default(),
        false,
        Arc::clone(&rules),
    )?;
    joining.own_host = Some(host);
    plays(joining, pad, start)
}

/// Mods that change only what a player sees are off where players fight each other, but a player who
/// is alone there may use them.
fn view_mods() -> Result<String, String> {
    let level = level(&ports()?).with_friendly_fire(sim::combat::FriendlyFire::Full);
    let others = |allow_client_mods| Joins::Players {
        seats: 2,
        address: SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
        password: None,
        steam: false,
        relay: false,
        relay_url: None,
        allow_client_mods,
        hides_ships: true,
    };
    let may = [
        Joins::Nobody,
        others(None),
        others(Some(true)),
        others(Some(false)),
    ]
    .map(|joins| joins.allow_client_mods(&level));
    check(
        may == [true, false, true, false],
        format!(
            "alone {}, with other players {}, and as the host wants {:?}",
            may[0],
            may[1],
            &may[2..]
        ),
    )
}

/// A host sends the players only the ships that their sensors have found, unless the setting says
/// something else. A player who is alone gets every ship.
fn hides_ships() -> Result<String, String> {
    let others = |setting| Joins::Players {
        seats: 2,
        address: SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
        password: None,
        steam: false,
        relay: false,
        relay_url: None,
        allow_client_mods: None,
        hides_ships: own_host::says_to_hide(setting),
    };
    let hides = [
        Joins::Nobody,
        others(None),
        others(Some("true")),
        others(Some("false")),
    ]
    .map(|joins| joins.added_interest().by_sensors);
    check(
        hides == [false, true, true, false],
        format!(
            "alone {}, with other players {}, and with the setting on and off {:?}",
            hides[0],
            hides[1],
            &hides[2..]
        ),
    )
}

/// The player who hosts the space stage has a character before anybody joins, with the things that
/// a player of the arena has and those that the command line names.
fn outfit() -> Result<String, String> {
    let mut universe = hosted()?;
    for tick in 1..=30 {
        let _ = universe.step(tick, &TickInput::default(), 8, StepReason::Authority);
    }
    let host = universe.seat_cell(PILOT);
    let pad = universe.cell(PAD).ok_or("there is no pad")?.sim();
    let state = pad.script_state();
    let had: Vec<(&str, u16, Option<u8>)> = (state.items.values())
        .map(|item| (item.template.as_str(), item.stack, item.slot))
        .collect();
    let has = |wanted| had.contains(&wanted);
    check(
        host == Some(PAD)
            && universe.seat_cell(Seat(1)).is_none()
            && state.gold == 250
            && has((MEDPAC, 3, None))
            && has((arena::SABER, 1, Some(slots::RIGHT_WEAPON))),
        format!(
            "after 30 ticks the player who hosts is in {host:?} with {} credits and {had:?}",
            state.gold
        ),
    )
}

pub fn probes() -> Checks {
    // The flights take their time, so both of them go on at once.
    let (planet, courtyard) = std::thread::scope(|scope| {
        let flights = [false, true].map(|courtyard| scope.spawn(move || alone(courtyard)));
        let flights = flights.map(|flight| {
            let landed = flight.join();
            landed.unwrap_or_else(|_| Err("the flight panicked".to_string()))
        });
        let [planet, courtyard] = flights;
        (planet, courtyard)
    });
    let mut checks = vec![
        (
            "a ship leaves the space stage and lands on it",
            there_and_back(),
        ),
        ("the landing places of the space stage", places()),
        ("the player who hosts the space stage has items", outfit()),
        (
            "the items and the cheats of a player who takes off",
            things_in_space(),
        ),
        (
            "a player alone on the space stage may cheat",
            asks_for_cheats(),
        ),
        (
            "the view mods of a player alone on the space stage",
            view_mods(),
        ),
        ("getting out of a ship beside the pad", gets_out()),
        ("a player alone flies to another planet", planet),
        ("a player alone lands in an area of a game", courtyard),
    ];
    match ports() {
        Ok(ports) => {
            checks.extend(space_bodies::probes::probes(
                ports.stars(),
                space_arena::beside(),
            ));
            checks.push((
                "the console knows every place that a ship can fly to",
                console_view::probes::knows_the_places(ports.stars()),
            ));
        }
        Err(why) => checks.push(("the records of the sky", Err(why))),
    }
    checks
}

/// The probe group `areas of the space stage`. An approved test counts the checks of the group
/// `space stage`, so new checks of the stage go in here.
pub fn areas() -> Checks {
    vec![
        (
            "a ship leaves the space stage in both games",
            leaves_in_both_games(),
        ),
        (
            "the space stage in a project with a galaxy of its own",
            in_a_project(),
        ),
        (
            "an area behind a port for somebody who stands in the ship",
            area_for_who_stands(),
        ),
        (
            "the recordings of a player alone on the space stage",
            plays_alone(own_host_probes::leaves_recordings),
        ),
        (
            "the players of a hosted game get only the ships that were found",
            hides_ships(),
        ),
    ]
}
