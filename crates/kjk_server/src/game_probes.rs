//! Players with the network client of the game, on a whole server. They know the records of
//! their own game, and make the levels from them as the game does (`server_port`).

use std::net::{Ipv4Addr, SocketAddr};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use collision::BoxWorld;
use net::handshake::{ClientModsSummary, Credentials, PeerTarget, Refusal};
use net::io::{Clock, Udp};
use net::session::cells_msg::CellPlace;
use net::session::{Client, ClientConfig, ClientEvent, InstallRequest, LevelRequest};
use net::{NetTime, Peer, Transport};
use record::{ContentRecords, parse_record_toml};
use server_port::files::AreaFiles;
use sim::action::{Action, Goal, TravelOrder};
use sim::module::{Link, ModuleData, ObjectData, ObjectKind, Placement};
use sim::motion::AnimTable;
use sim::moves::view_angles;
use sim::{Command, Kind, Level, SimId, Snapshot, buttons};
use sim_core::InternId;
use sim_world::craft::AttachSlot;
use sim_world::engine::Engine;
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
/// A player stays away so long. The server ends an area earlier in which nobody is.
const AWAY: Duration = Duration::from_secs(13);

/// Areas of KOTOR 1 without its files. Each one is a flat field at the height of its landing
/// places, and it has the name of the real area. The ways out of the undercity lead into the
/// sewers, where no ship can land. In the sewers one way leads to an area that the server does not
/// have, and the next one leads back to the ship.
struct MadeUp;

/// Two areas of Taris.
const UNDERCITY: &str = "tar_m04aa";
const SEWERS: &str = "tar_m05aa";
/// No game has this area.
const NOWHERE: &str = "tar_m99aa";
/// The names of the places where the players arrive in the two areas.
const TO_SHIP: &str = "to_the_ship";
const TO_SEWERS: &str = "to_the_sewers";

/// A trigger that leads to the place `tag` of the area `module`. It goes from one of the `corners`
/// to the other one, in metres.
fn way_out(corners: [[f32; 2]; 2], module: &str, tag: &str) -> ObjectData {
    let [[left, near], [right, far]] = corners;
    let (wide, deep) = (right - left, far - near);
    ObjectData {
        link: Some(Link {
            module: module.to_string(),
            tag: tag.to_string(),
            destination: None,
        }),
        geometry: vec![
            [0.0; 3],
            [wide, 0.0, 0.0],
            [wide, deep, 0.0],
            [0.0, deep, 0.0],
        ],
        ..ObjectData::bare(ObjectKind::Trigger, module, [left, near, UNDERCITY_M])
    }
}

/// A place where players arrive, with the name `tag`. They look along the second axis.
fn arrival(tag: &str, [x, y]: [f32; 2]) -> ObjectData {
    ObjectData {
        yaw: 90.0,
        ..ObjectData::bare(ObjectKind::Waypoint, tag, [x, y, UNDERCITY_M])
    }
}

/// What is in the area `module`.
fn objects(module: &str) -> Vec<ObjectData> {
    match module {
        // The ship lands at (284, 229) and looks along the first axis. Its ramp is on its left
        // side. Whoever comes back is in front of the ramp, and the way out is behind them.
        UNDERCITY => vec![
            arrival(TO_SHIP, [284.0 + AIRLOCK_M, 236.0]),
            way_out([[262.0, 240.0], [306.0, 250.0]], SEWERS, TO_SEWERS),
        ],
        SEWERS => vec![
            arrival(TO_SEWERS, [0.0, 0.0]),
            way_out([[-5.0, 4.0], [5.0, 6.0]], NOWHERE, ""),
            way_out([[-5.0, 12.0], [5.0, 20.0]], UNDERCITY, TO_SHIP),
        ],
        _ => Vec::new(),
    }
}

impl AreaFiles for MadeUp {
    fn has(&self, module: &str) -> bool {
        module != NOWHERE
    }

    fn modules(&self) -> Vec<String> {
        vec![UNDERCITY.to_string(), SEWERS.to_string()]
    }

    fn level(&self, request: &InstallRequest) -> Result<Level, String> {
        // What reads the areas of KOTOR asks for these too. It panics when the server has not said
        // which parts it has.
        let _ = sim::default_stage_plugins();
        // The server goes on while an area is loaded, and this takes as long as a small one.
        std::thread::sleep(Duration::from_millis(300));
        let field = BoxWorld::floor(1_000.0, UNDERCITY_M, 1.0);
        let anims = Arc::new(AnimTable::stand_in());
        let level = Level::new(&request.module, Arc::new(field), anims);
        let ground = sim::determinism::proving_ground();
        let ground = ground.module().ok_or("the ground of the probes is gone")?;
        let objects = objects(&request.module).into_iter();
        Ok(level.with_module(ModuleData {
            name: request.module.clone(),
            area: request.module.clone(),
            placements: objects.map(Placement::Own).collect(),
            ..ModuleData::clone(ground)
        }))
    }
}

/// The landing places in the undercity of Taris are so high.
const UNDERCITY_M: f32 = 3.0;

/// The players look along the second axis of a cell when they have no reason to look elsewhere.
const AHEAD_DEG: f32 = 90.0;
/// How far the airlock of the courier is in front of the middle of the ship, in metres. The ramp
/// begins there, on the left side.
const AIRLOCK_M: f32 = 3.0;

/// What the program `kjk` is built from (`kjk::engine`).
fn engine() -> &'static Engine {
    static ENGINE: OnceLock<Engine> = OnceLock::new();
    ENGINE.get_or_init(|| crate::engine(&[]).expect("each part has its own name"))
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
    /// Where the player looks and walks to, in degrees from the first axis of the cell.
    yaw_deg: f32,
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
    /// What the server told the player.
    told: Vec<String>,
}

impl GamePlayer {
    fn new(
        server: SocketAddr,
        clock: Clock,
        nonce: u64,
        records: ContentRecords,
    ) -> Result<Self, String> {
        let now = clock();
        let own = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
        Ok(Self {
            client: Self::joins(server, now, nonce, None)?,
            udp: Udp::bind(own, clock).map_err(|why| why.to_string())?,
            server,
            records,
            frame_at: now,
            asked_at: now,
            walks: false,
            yaw_deg: AHEAD_DEG,
            stands_up: false,
            ship_m: None,
            spot: None,
            ended: None,
            made: Vec::new(),
            told: Vec::new(),
        })
    }

    /// A client that joins `server`. With the token `reconnect` it wants the seat that it had.
    fn joins(
        server: SocketAddr,
        now: NetTime,
        nonce: u64,
        reconnect: Option<u64>,
    ) -> Result<Client, String> {
        let credentials = Credentials {
            build: "session-probe".to_string(),
            rules_edition: rules::DEFAULTS.handshake_edition(),
            combat_modes: combat_builtin::combat_modes().mode_versions(),
            sync_capable: false,
            games: Vec::new(),
            name: "a player".to_string(),
            reconnect,
            client_mods: ClientModsSummary::default(),
            target: PeerTarget::current(),
        };
        let config = ClientConfig {
            rejoin_us: REJOIN_US,
            ..ClientConfig::default()
        };
        let client = Client::connect(credentials, Peer::Addr(server), nonce, now, config);
        client.map_err(|why| why.to_string())
    }

    /// Leaves the server, stays away for a while and joins again with the token of the seat.
    fn comes_back(&mut self, clock: &Clock, nonce: u64) -> Result<(), String> {
        let token = self.client.token().ok_or("the player has no token")?;
        self.client.leave(clock(), Refusal::Left);
        self.turn(clock());
        std::thread::sleep(AWAY);
        // What came for the old connection is of no use for the new one.
        while Transport::recv(&mut self.udp).is_some() {}
        self.client = Self::joins(self.server, clock(), nonce, Some(token))?;
        self.ended = None;
        Ok(())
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
        // The characters of this server have the items and the classes of the game.
        let level = match server_port::has_tables(name) {
            true => level.with_tables_of(&MadeUp.level(&server_port::files::tables())?),
            false => level,
        };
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
                ClientEvent::Notice(text) => self.told.push(text),
                ClientEvent::Told(notice) => self.told.push(format!("{notice:?}")),
                ClientEvent::Ended(why) => self.ended = Some(why.to_string()),
                _ => {}
            }
        }
        if now >= self.frame_at {
            self.frame_at = now.plus(FRAME_US);
            // What a seat or a doorway added to the view is not a part of the command.
            let own = self.client.seat();
            let own = own.and_then(|seat| self.client.authority()?.body(seat)?.player);
            let mut angles = view_angles(0.0, self.yaw_deg);
            angles[1] = angles[1].wrapping_sub(own.map_or(0, |own| own.view_offset[1]));
            let command = Command {
                angles,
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

    /// Whether the character stands in the room inside of a ship.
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

    /// Turns to the closest ship, walks there and takes its helm. The ship has not flown yet.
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
                let ship = closest?;
                let way = [0, 1].map(|axis| ship.position[axis] - own[axis]);
                Some((ship.id, way[1].atan2(way[0]).to_degrees()))
            });
        if let Some((vehicle, yaw_deg)) = closest {
            self.yaw_deg = yaw_deg;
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
                    "not within {seconds} s: {what}. On {}, in the cell {:?} at {:?}, in the ship {:?}, made {:?}, told {:?}, ended {:?}",
                    self.server,
                    self.client.home_cell(),
                    self.stands_at(),
                    self.ship(),
                    self.made,
                    self.told,
                    self.ended
                ));
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(begun.elapsed().as_secs_f64())
    }

    /// Presses the key that leaves a seat now and then.
    fn gets_up(&mut self, now: NetTime) {
        if now >= self.asked_at {
            self.asked_at = now.plus(ASKS_EVERY_US);
            self.stands_up = true;
        }
    }

    /// Walks from the seats of the courier to its airlock, and over the ramp to the ground.
    fn leaves_over_ramp(&mut self) {
        let ahead = (self.stands_at()).map_or(0.0, |at| AIRLOCK_M - at[0]);
        self.walks = true;
        self.yaw_deg = match ahead {
            ..-0.3 => 180.0,
            0.3.. => 0.0,
            _ => AHEAD_DEG,
        };
    }

    /// Walks from the foot of the ramp into `ship` and takes its helm. A ship that has flown has a
    /// room inside, and nobody comes to its seats in another way.
    fn boards_over_ramp(&mut self, now: NetTime, ship: SimId) {
        self.walks = self.ship().is_none();
        let is_in_room = self.is_in_room();
        let beside = (self.stands_at()).map_or(0.0, |at| at[1]);
        self.yaw_deg = match is_in_room && beside < 0.8 {
            true => 0.0,
            false => -AHEAD_DEG,
        };
        if is_in_room {
            let (vehicle, seat) = (ship, 0);
            self.ask(now, Action::EnterSeat { vehicle, seat });
        }
    }

    /// Leaves the ship in the undercity and walks into the sewers. From there it walks on through
    /// the way to an area that the server does not have, and then back to the ship. Before it
    /// leaves the ship, it is away from the server for so long that an empty area ends.
    fn goes_through_doors(&mut self, clock: &Clock) -> Result<f64, String> {
        let begun = Instant::now();
        let landed = self.client.home_cell();
        let ship = self.ship().ok_or("the player is in no ship")?;
        self.until(
            ("on foot in the ship", 20),
            clock,
            Self::gets_up,
            Self::is_in_room,
        )?;
        self.comes_back(clock, 3)?;
        let waits = |own: &mut Self, _| own.walks = false;
        self.until(("in the ship again", 30), clock, waits, Self::is_in_room)?;
        let over_ramp = |own: &mut Self, _| own.leaves_over_ramp();
        self.until(("beside the ship", 20), clock, over_ramp, Self::is_in_port)?;
        if self.client.home_cell() != landed {
            return Err("the ramp does not lead to the place where the ship is".to_string());
        }
        let ahead = |own: &mut Self, _| {
            own.walks = true;
            own.yaw_deg = AHEAD_DEG;
        };
        self.until(("in the sewers", 40), clock, ahead, |own| {
            own.character().is_some() && own.client.home_cell() != landed
        })?;
        if !self.made.iter().any(|made| made == SEWERS) {
            return Err(format!("the player went to {:?}", self.made));
        }
        self.until(("back in the undercity", 40), clock, ahead, |own| {
            own.character().is_some() && own.client.home_cell() == landed
        })?;
        if !self.told.iter().any(|text| text.contains(NOWHERE)) {
            return Err(format!(
                "the player heard nothing of the missing area, only {:?}",
                self.told
            ));
        }
        let boards = |own: &mut Self, now| own.boards_over_ramp(now, ship);
        // The helm is in the area, and the player was in the room of the ship before.
        self.until(("at the helm again", 30), clock, boards, |own| {
            own.ship() == Some(ship) && own.is_in_port()
        })?;
        self.walks = false;
        Ok(begun.elapsed().as_secs_f64())
    }

    /// Flies to a planet that no universe names. It lands in its port and takes off again, and
    /// then it does the same with the area `area` of the game. In the area it also goes through
    /// the doors.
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
            if is_area {
                let seconds = self.goes_through_doors(clock)?;
                eprintln!("through the doors and back in {seconds:.1} s");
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
        let stood = self.until(
            ("on foot in the ship", 20),
            clock,
            Self::gets_up,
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
        let undercity = ("kjk.space:site/taris_undercity", UNDERCITY);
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
    let world = Ports::with_files(
        &settings,
        Mods::default(),
        Some(&|_, _| Ok(Arc::new(MadeUp))),
    )?;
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
