//! Checks of the universe that `kjk net host-space` hosts. The level is the stage's own one
//! without the parts that come from a game.

use std::collections::BTreeMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use kjk_game::by_hand::Outfit;
use kjk_game::host_cells::{LoadedCell, LoadsCells};
use kjk_game::own_host::{self, Joins, OwnHost, PAD, Spec, begin};
use kjk_game::stage_cells::{self, StageCells};
use kjk_game::stream_loader::CellKey;
use kjk_game::{arena, installs, solo, space_arena, space_bodies};
use net::io::Udp;
use net::netem::Conditions;
use net::session::cells_msg::CellPlace;
use net::session::{Client, ClientConfig, ClientEvent};
use net::{NetTime, Peer, Transport};
use sim::action::{Action, Goal, TravelOrder};
use sim::combat::Sheet;
use sim::inventory::{Catalog, ItemFacts, slots};
use sim::motion::AnimTable;
use sim::notice::Notice;
use sim::probe::{Checks, check, library_of};
use sim::{
    CellId, CellKind, Command, InternId, Level, Origin, RuleBook, Seat, SimId, Snapshot,
    StepReason, TickInput, TravelStep, Universe, WorldConfig,
};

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
        .with_crafts(space_arena::crafts())
}

fn ports() -> Result<server_port::Ports, String> {
    installs::stage_ports_of(crate::engine())
}

/// The courier in `world`.
fn courier(world: &Snapshot) -> Option<SimId> {
    let courier = InternId::of(COURIER);
    let mut crafts = world.crafts.iter();
    crafts
        .find(|(_, craft)| craft.body.is_some_and(|body| body.class == courier))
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
        let sheet = Sheet::dev_jedi();
        let rules = Arc::new(RuleBook::defaults());
        let mut universe = begin((level, sheet), rules, 2, false)?;
        let mut cells = own_host::cells(sheet, &Vec::new());
        for seat in [PILOT, Seat(1)] {
            let new = cells.new_character(seat, &[PAD].into());
            let new = new.ok_or("the pad does not run")?;
            universe.add_character(seat, &new)?;
        }
        let pad = universe.cell_mut(PAD).ok_or("there is no pad")?;
        let ship = courier(&pad.snapshot()).ok_or("there is no courier")?;
        Ok(Self {
            universe,
            ship,
            tick: 0,
            told: Vec::new(),
        })
    }

    /// A tick with what the pilot does. The answer is what the pilot is told.
    fn step(&mut self, action: Option<Action>) -> Vec<Notice> {
        self.tick += 1;
        let mut input = TickInput::default();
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
    let craft = stage.universe.craft(vehicle).ok_or("no ship")?;
    if craft
        .seats
        .is_none_or(|seats| seats.0[0].occupant.is_none())
    {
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
    let records = content_catalog::records_of(engine, vfs::Game::Kotor2)?;
    installs::stage_ports_with(engine, records.with(&changes)?)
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
        "the stage is beside {}. A ship takes off from it in Frontier and prepares for a jump to Forge",
        says.join(" and ")
    ))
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
            let area = areas.iter().find(|area| area.site == site);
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

/// The player who hosts the space stage has a character before anybody joins, with the things that
/// a player of the arena has and those that the command line names.
fn outfit() -> Result<String, String> {
    const MEDPAC: &str = "medpac";
    let saber = ItemFacts {
        slots: 1 << slots::RIGHT_WEAPON,
        weapon: Sheet::dev_jedi().weapons[0],
        ..ItemFacts::plain(arena::SABER)
    };
    let things = Catalog::new([saber, ItemFacts::plain(MEDPAC)]);
    let level = level(&ports()?)
        .with_scripts(library_of([], things))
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
        (
            "the space stage in a project with a galaxy of its own",
            in_a_project(),
        ),
        ("the player who hosts the space stage has items", outfit()),
        ("a player alone flies to another planet", planet),
        ("a player alone lands in an area of a game", courtyard),
    ];
    match ports() {
        Ok(ports) => checks.extend(space_bodies::probes::probes(
            ports.stars(),
            space_arena::beside(),
        )),
        Err(why) => checks.push(("the records of the sky", Err(why))),
    }
    checks
}
