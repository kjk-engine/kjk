//! Players with the network client of the game, on a whole server. They know the records of
//! their own game, and make the levels from them as the game does (`server_port`).

use std::net::{Ipv4Addr, SocketAddr};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use collision::BoxWorld;
use net::handshake::{ClientModsSummary, Credentials, PeerTarget};
use net::io::{Clock, Udp};
use net::session::cells_msg::CellPlace;
use net::session::{Client, ClientConfig, ClientEvent, InstallRequest, LevelRequest};
use net::{NetTime, Peer, Transport};
use record::{ContentRecords, parse_record_toml};
use server_port::files::AreaFiles;
use sim::action::{Action, Goal, TravelOrder};
use sim::motion::AnimTable;
use sim::moves::view_angles;
use sim::{Command, Kind, Level, SimId, Snapshot, buttons};
use sim_core::InternId;
use sim_world::craft::AttachSlot;
use sim_world::engine::{Engine, EngineBuilder};
use space_api::{SpacePlugins, Spot};
use vehicle_api::VehicleModels;

use crate::probes::settings;
use crate::{Mods, Ports, Settings, run};

/// The time between two frames of a player's game.
const FRAME_US: u64 = 8_000;
/// The players ask again for what did not happen after so long.
const ASKS_EVERY_US: u64 = 500_000;
/// The game tries so long to join again.
const REJOIN_US: u64 = 45_000_000;

/// Areas of KOTOR 1 without its files. Each one is a flat field at the height of its landing
/// places, and it has the name of the real area.
struct MadeUp;

impl AreaFiles for MadeUp {
    fn has(&self, _: &str) -> bool {
        true
    }

    fn level(&self, request: &InstallRequest) -> Result<Level, String> {
        // The server goes on while an area is loaded, and this takes as long as a small one.
        std::thread::sleep(Duration::from_millis(300));
        let field = BoxWorld::floor(1_000.0, UNDERCITY_M, 1.0);
        let anims = Arc::new(AnimTable::stand_in());
        Ok(Level::new(&request.module, Arc::new(field), anims))
    }
}

/// The landing places in the undercity of Taris are so high.
const UNDERCITY_M: f32 = 3.0;

/// What the program `kjk` is built from, as far as it counts for the ports.
fn engine() -> &'static Engine {
    static ENGINE: OnceLock<Engine> = OnceLock::new();
    ENGINE.get_or_init(|| {
        let mut engine = EngineBuilder::new();
        let parts = [
            combat_builtin::register,
            faction_builtin::register,
            vehicle_builtin::register,
            space_builtin::register,
            space_kotor::register,
        ];
        for register in parts {
            register(&mut engine).expect("each part has its own name");
        }
        engine.build()
    })
}

/// The records of the game, with those of a mod that has the file `file`.
fn records(file: Option<&Path>) -> Result<ContentRecords, String> {
    let own = content_catalog::records_of(engine(), vfs::Game::Kotor1)?;
    let Some(file) = file else {
        return Ok(own);
    };
    let text = std::fs::read_to_string(file).map_err(|why| why.to_string())?;
    own.with(&[("a_mod".to_string(), parse_record_toml(&text, "a_mod")?)])
}

struct GamePlayer {
    client: Client,
    udp: Udp,
    server: SocketAddr,
    records: ContentRecords,
    frame_at: NetTime,
    asked_at: NetTime,
    walks: bool,
    /// Whether the player presses the key that leaves a seat.
    stands_up: bool,
    /// How far the closest ship in the cells around is from the middle of the player's own
    /// cell, in metres. In the room inside of a ship that is the own ship.
    ship_m: Option<f64>,
    /// Where the player is in the galaxy.
    spot: Option<Spot>,
    ended: Option<String>,
    /// The names of the levels that it made.
    made: Vec<String>,
}

impl GamePlayer {
    fn new(
        server: SocketAddr,
        clock: Clock,
        nonce: u64,
        records: ContentRecords,
    ) -> Result<Self, String> {
        let credentials = Credentials {
            build: "session-probe".to_string(),
            rules_edition: rules::DEFAULTS.handshake_edition(),
            combat_modes: combat_builtin::combat_modes().mode_versions(),
            sync_capable: false,
            games: Vec::new(),
            name: "a player".to_string(),
            reconnect: None,
            client_mods: ClientModsSummary::default(),
            target: PeerTarget::current(),
        };
        let config = ClientConfig {
            rejoin_us: REJOIN_US,
            ..ClientConfig::default()
        };
        let now = clock();
        let client = Client::connect(credentials, Peer::Addr(server), nonce, now, config);
        let own = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
        Ok(Self {
            client: client.map_err(|why| why.to_string())?,
            udp: Udp::bind(own, clock).map_err(|why| why.to_string())?,
            server,
            records,
            frame_at: now,
            asked_at: now,
            walks: false,
            stands_up: false,
            ship_m: None,
            spot: None,
            ended: None,
            made: Vec::new(),
        })
    }

    fn port(&mut self, name: &str) -> Result<Level, String> {
        let content = server_port::Content {
            records: self.records.clone(),
            vehicles: &engine()
                .registry::<VehicleModels>()
                .cloned()
                .unwrap_or_else(VehicleModels::default),
            space: &SpacePlugins::of(engine()),
            area: None,
        };
        self.made.push(name.to_string());
        let level = server_port::port_of(content, name, Arc::new(AnimTable::stand_in()));
        let level = level.map_err(|why| why.to_string())?;
        Ok(level
            .with_combat_modes(combat_builtin::combat_modes())
            .with_stage_plugins(combat_builtin::stage_plugins())
            .with_odyssey_only(true))
    }

    fn level(&mut self, place: &CellPlace) -> Result<Level, String> {
        match place {
            CellPlace::Record(name) => self.port(name),
            CellPlace::Module(request) => {
                self.made.push(request.module.clone());
                let level = MadeUp.level(request)?;
                Ok(level
                    .with_combat_modes(combat_builtin::combat_modes())
                    .with_stage_plugins(combat_builtin::stage_plugins())
                    .with_odyssey_only(true))
            }
            CellPlace::Space { like: Some(like) } => Ok(self.level(like)?.as_open_space()),
            CellPlace::Inside {
                ship,
                like: Some(like),
            } => (self.level(like)?.inside_of(*ship))
                .ok_or_else(|| format!("the ship {ship:?} has no room")),
            other => Err(format!("no game can load {other:?}")),
        }
    }

    fn turn(&mut self, now: NetTime) {
        while let Some(datagram) = Transport::recv(&mut self.udp) {
            self.client.receive(now, datagram.from, &datagram.bytes);
        }
        while let Some(event) = self.client.poll_event() {
            match event {
                ClientEvent::NeedLevel(LevelRequest::Stage(id)) => {
                    let level = self.port(&id.name);
                    self.client.provide_level(now, level);
                }
                ClientEvent::NeedCell { cell, place, .. } => {
                    let level = self.level(&place);
                    self.client.provide_cell(now, cell, level);
                }
                ClientEvent::Place(place) => self.spot = place.spot,
                ClientEvent::Moved { to, .. } => self.server = to,
                ClientEvent::Ended(why) => self.ended = Some(why.to_string()),
                _ => {}
            }
        }
        if now >= self.frame_at {
            self.frame_at = now.plus(FRAME_US);
            let command = Command {
                angles: view_angles(0.0, 90.0),
                forward: if self.walks { 127 } else { 0 },
                buttons: if self.stands_up { buttons::USE } else { 0 },
                ..Command::default()
            };
            self.stands_up = false;
            let frame = self.client.frame(now, command);
            let around = frame.map_or(&[][..], |frame| frame.cells);
            let ships = around.iter().flat_map(|picture| {
                let crafts = picture.shown.current().crafts.iter();
                crafts.filter_map(|(_, craft)| {
                    let at = picture.way.apply_craft(craft.body?.body.pos)?.metres();
                    Some(at.iter().map(|part| part * part).sum::<f64>().sqrt())
                })
            });
            self.ship_m = ships.min_by(f64::total_cmp);
        }
        while let Some((to, bytes)) = self.client.poll_transmit(now) {
            Transport::send(&mut self.udp, to, &bytes);
        }
    }

    fn world(&self) -> Option<&Snapshot> {
        self.client.authority()
    }

    fn character(&self) -> Option<SimId> {
        Some(self.world()?.body(self.client.seat()?)?.id)
    }

    fn ship(&self) -> Option<SimId> {
        let own = self.character()?;
        let (_, craft) = self.world()?.crafts.iter().find(|(id, _)| *id == own)?;
        let attached = craft.attached.as_ref()?;
        matches!(attached.slot, AttachSlot::Seat(_)).then_some(attached.parent)
    }

    fn is_in_port(&self) -> bool {
        let is_in_space = |cell: sim::CellId| cell.0 >= sim::FIRST_OWN_CELL;
        self.character().is_some() && !self.client.home_cell().is_some_and(is_in_space)
    }

    /// Whether the character stands in the room inside of a ship that flies.
    fn is_in_room(&self) -> bool {
        self.character().is_some() && self.ship().is_none() && !self.is_in_port()
    }

    /// Where the character is in its cell.
    fn stands_at(&self) -> Option<[f32; 3]> {
        Some(self.world()?.body(self.client.seat()?)?.position)
    }

    fn ask(&mut self, now: NetTime, action: Action) {
        if now >= self.asked_at {
            self.asked_at = now.plus(ASKS_EVERY_US);
            self.client.act(action);
        }
    }

    /// Walks to the closest ship and takes its helm.
    fn boards(&mut self, now: NetTime) {
        self.walks = self.ship().is_none();
        let closest = self
            .world()
            .zip(self.client.seat())
            .and_then(|(world, seat)| {
                let own = world.body(seat)?.position;
                let far = |at: [f32; 3]| (at[0] - own[0]).hypot(at[1] - own[1]);
                let ships = (world.entities.iter()).filter(|one| one.kind == Kind::Craft);
                let closest = ships.min_by(|a, b| far(a.position).total_cmp(&far(b.position)));
                closest.map(|ship| ship.id)
            });
        if let Some(vehicle) = closest {
            self.ask(now, Action::EnterSeat { vehicle, seat: 0 });
        }
    }

    fn is_going(&self) -> bool {
        let ship = self.ship();
        self.world().is_some_and(|world| {
            let mut crafts = world.crafts.iter();
            crafts.any(|(id, craft)| Some(*id) == ship && craft.travel.is_some())
        })
    }

    fn travels(&mut self, now: NetTime, goal: Goal) {
        self.walks = false;
        if !self.is_going() {
            self.ask(now, Action::OrderTravel(TravelOrder::Go(goal)));
        }
    }

    /// Plays until `is_so`, and does `acts` in each turn.
    fn until(
        &mut self,
        (what, seconds): (&str, u64),
        clock: &Clock,
        acts: impl Fn(&mut Self, NetTime),
        is_so: impl Fn(&Self) -> bool,
    ) -> Result<f64, String> {
        let begun = Instant::now();
        while !is_so(self) {
            let now = clock();
            acts(self, now);
            self.turn(now);
            if begun.elapsed() > Duration::from_secs(seconds) || self.ended.is_some() {
                return Err(format!(
                    "not within {seconds} s: {what}. On {}, in the cell {:?}, in the ship {:?}, made {:?}, ended {:?}",
                    self.server,
                    self.client.home_cell(),
                    self.ship(),
                    self.made,
                    self.ended
                ));
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(begun.elapsed().as_secs_f64())
    }

    /// Flies to a planet that no universe names. It lands in its port and takes off again, and
    /// then it does the same with the area `area` of the game.
    fn visits(
        &mut self,
        clock: &Clock,
        (planet, system): (&str, &str),
        (area, module): (&str, &str),
    ) -> Result<f64, String> {
        let begun = Instant::now();
        let flies = |goal: Goal| move |own: &mut Self, now| own.travels(now, goal);
        let jump = Goal::Jump(InternId::of(system));
        let away = |own: &Self| {
            let is_there =
                |spot| matches!(spot, Spot::In { system: at, .. } if at == InternId::of(system));
            own.spot.is_some_and(is_there) && own.ship().is_some() && !own.is_going()
        };
        self.until(("at the other star", 60), clock, flies(jump), away)?;
        for (what, site) in [
            ("in the port there", server_port::site(planet)),
            ("in the area of the game there", InternId::of(area)),
        ] {
            let land = Goal::Land(site);
            self.until((what, 60), clock, flies(land), |own| {
                own.is_in_port() && own.ship().is_some()
            })?;
            let is_area = (self.client.home_cell())
                .is_some_and(|cell| cell.0 >= server_port::cells::FIRST_AREA);
            if is_area != (site == InternId::of(area)) {
                return Err(format!("the ship is not {what}"));
            }
            self.until(("in space again", 40), clock, flies(Goal::Launch), |own| {
                own.character().is_some() && !own.is_in_port()
            })?;
        }
        if !self.made.iter().any(|made| made == module) {
            return Err(format!("the game never loaded the area {module}"));
        }
        Ok(begun.elapsed().as_secs_f64())
    }

    /// Stands up in flight, walks through the room inside of the ship, looks where the ship is
    /// and sits down again.
    fn walks_in_flight(&mut self, clock: &Clock) -> Result<String, String> {
        let ship = self.ship().ok_or("the player is in no ship")?;
        let gets_up = |own: &mut Self, now: NetTime| {
            if now >= own.asked_at {
                own.asked_at = now.plus(ASKS_EVERY_US);
                own.stands_up = true;
            }
        };
        let stood = self.until(
            ("on foot in the ship", 20),
            clock,
            gets_up,
            Self::is_in_room,
        )?;
        let from = self.stands_at().ok_or("the player has no character")?;
        let begun = Instant::now();
        let is_over = |own: &Self| {
            let has_ship = own.ship_m.is_some_and(|away| away < 0.01);
            begun.elapsed() > Duration::from_secs(1) && has_ship
        };
        let walks = |own: &mut Self, _| own.walks = begun.elapsed() < Duration::from_millis(500);
        self.until(("the own ship around the room", 20), clock, walks, is_over)?;
        self.walks = false;
        let to = self.stands_at().filter(|_| self.is_in_room());
        let to = to.ok_or("the player left the room")?;
        let steps = (to[0] - from[0]).hypot(to[1] - from[1]);
        if steps < 0.5 || (to[2] - from[2]).abs() > 0.3 {
            return Err(format!(
                "the player went from {from:?} to {to:?} in the ship"
            ));
        }
        let sits = |own: &mut Self, now| {
            let (vehicle, seat) = (ship, 0);
            own.ask(now, Action::EnterSeat { vehicle, seat });
        };
        let sat = self.until(("at the helm again", 20), clock, sits, |own| {
            own.ship() == Some(ship)
        })?;
        Ok(format!(
            "stood up in {stood:.1} s, walked {steps:.1} m and sat down in {sat:.1} s"
        ))
    }

    /// Flies from the port of the first universe to that of the second one.
    fn crosses(&mut self, clock: &Clock, settings: &Settings) -> Result<String, String> {
        let (there, system) = (&settings.universes[1], &settings.universes[1].systems[0]);
        let flies = |goal: Goal| move |own: &mut Self, now| own.travels(now, goal);
        let boarded = self.until(("in a ship", 30), clock, Self::boards, |own| {
            own.ship().is_some()
        })?;
        let ship = self.ship();
        let rose = self.until(("in space", 40), clock, flies(Goal::Launch), |own| {
            own.character().is_some() && !own.is_in_port()
        })?;
        let walked = self.walks_in_flight(clock)?;
        let taris = ("kjk.space:body/taris", "kjk.space:system/taris");
        let undercity = ("kjk.space:site/taris_undercity", "tar_m04aa");
        let visited = self.visits(clock, taris, undercity)?;
        let jump = Goal::Jump(InternId::of(system));
        let crossed = self.until(("on the other server", 60), clock, flies(jump), |own| {
            own.server == there.address && own.ship().is_some()
        })?;
        let land = Goal::Land(server_port::site(&there.planet));
        let landed = self.until(("in the other port", 60), clock, flies(land), |own| {
            own.is_in_port() && own.ship().is_some()
        })?;
        if self.ship() != ship {
            return Err("another ship came".to_string());
        }
        // The game predicts the ship on the ground of the new port as the server moves it.
        self.client.take_corrections();
        let begun = Instant::now();
        let _ = self.until(
            ("a second", 5),
            clock,
            |_, _| (),
            |_| begun.elapsed() > Duration::from_secs(1),
        )?;
        let wrong = self.client.take_corrections();
        let most = wrong.iter().map(|one| one.metres).fold(0.0, f32::max);
        if most > 0.25 {
            return Err(format!("the ship on the ground jumped {most} m"));
        }
        Ok(format!(
            "boarded in {boarded:.1} s, in space {rose:.1} s later, {walked}, in the port and in an area of another planet and away again {visited:.1} s later, on the other server {crossed:.1} s later, landed {landed:.1} s later, at most {most:.3} m corrected in the port. The levels: {:?}",
            self.made
        ))
    }
}

/// A player with the game's client flies to the other universe of a server, and walks about in
/// the ship on the way. The ship lands in an area of the game too, which this check makes up
/// ([`MadeUp`]). Another player, whose game does not have the mod of the server, is
/// told so and cannot join.
pub fn the_game_plays_on_a_server(folder: &Path) -> Result<String, String> {
    let settings = settings(folder, 4)?;
    let world = Ports::with_files(&settings, Mods::default(), Some(&|_| Ok(Arc::new(MadeUp))))?;
    let started = Instant::now();
    let clock: Clock = Arc::new(move || NetTime(started.elapsed().as_micros() as u64 + 1));
    let stops = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let (settings, world, stops) = (&settings, &world, &stops);
        let say = |what: &str| eprintln!("{what}");
        let directory = scope.spawn(move || run::directory(settings, stops, &say));
        let servers =
            [0, 1].map(|nth| scope.spawn(move || run::universe(settings, world, nth, stops, &say)));
        let played = plays(settings, &clock);
        stops.store(true, Ordering::Relaxed);
        for thread in servers.into_iter().chain([directory]) {
            thread.join().map_err(|_| "a process panicked")??;
        }
        played
    })
}

fn plays(settings: &Settings, clock: &Clock) -> Result<String, String> {
    let server = settings.universes[0].address;
    let with_mod = records(settings.records.first().map(|file| &**file))?;
    let mut player = GamePlayer::new(server, Arc::clone(clock), 1, with_mod)?;
    let told = player.crosses(clock, settings)?;
    let mut other = GamePlayer::new(server, Arc::clone(clock), 2, records(None)?)?;
    let refused = other.until(
        ("the other player plays", 20),
        clock,
        |_, _| (),
        |own| own.character().is_some(),
    );
    let why = server_port::PortError::OtherRecords.to_string();
    match refused {
        Err(says) if says.contains(&why) => Ok(told),
        other => Err(format!("a game with other records: {other:?}")),
    }
}
