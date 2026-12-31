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
use net::wire::GameFingerprint;
use net::{NetTime, Peer, Transport};
use record::{ContentRecords, parse_record_toml};
use rules::RuleBook;
use server_port::files::AreaFiles;
use sim::action::{Action, Goal, TravelOrder};
use sim::hooks::ModHooks;
use sim::module::{Link, ModuleData, ObjectData, ObjectKind, Placement};
use sim::motion::AnimTable;
use sim::moves::view_angles;
use sim::{Command, Kind, Level, SimId, Snapshot, buttons};
use sim_core::InternId;
use sim_world::craft::AttachSlot;
use sim_world::engine::Engine;
use space_api::{SpacePlugins, Spot, UniverseCatalog};
use vehicle_api::VehicleModels;

use crate::probes::settings;
use crate::{Mods, Ports, Settings, run};

mod mods;

pub use mods::{a_server_has_the_mods_of_its_settings, friends_play_a_sample_project};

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
        [UNDERCITY, SEWERS, IN_HAWK].map(str::to_string).into()
    }

    fn level(&self, request: &InstallRequest) -> Result<Level, String> {
        // What reads the areas of KOTOR asks for these too. It panics when the server has not said
        // which parts it has.
        let _ = sim::default_stage_plugins();
        // The server goes on while an area is loaded, and this takes as long as a small one.
        std::thread::sleep(Duration::from_millis(300));
        let floor = match &*request.module {
            IN_HAWK => IN_HAWK_M,
            _ => UNDERCITY_M,
        };
        let field = BoxWorld::floor(1_000.0, floor, 1.0);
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

/// The Ebon Hawk, the area inside of it, and the height of its floor.
const HAWK: &str = "kjk.space:vehicle/ebon_hawk";
const IN_HAWK: &str = "ebo_m12aa";
const IN_HAWK_M: f32 = 1.8;
/// A place in front of its ramp in the port, and one behind the upper end of the ramp.
const HAWK_RAMP: [f32; 2] = [3.0, 1.5];
const HAWK_ABOVE: [f32; 2] = [3.0, 10.0];
/// How often a player goes up the ramp until the server has loaded the area.
const HAWK_TRIES: u32 = 4;
/// A place in the area on the way to the helm. The straight way from the upper end of the ramp to
/// the helm leads back to the ramp.
const HAWK_HALL: [f32; 2] = [60.0, 43.0];
/// A place beside the seat of the pilot in the area.
const HAWK_HELM: [f32; 2] = [51.6, 78.0];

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

/// The mods of a player's game beside their records.
#[derive(Clone)]
struct OwnMods {
    game: vfs::Game,
    hooks: Option<Arc<dyn ModHooks>>,
    rules: Arc<RuleBook>,
    /// What the game says about them when it connects.
    says: Vec<GameFingerprint>,
}

impl Default for OwnMods {
    fn default() -> Self {
        Self {
            game: vfs::Game::Kotor1,
            hooks: None,
            rules: Arc::new(RuleBook::defaults()),
            says: Vec::new(),
        }
    }
}

/// A connection to `server`. `token` belongs to the place that the player had there before.
fn client(
    server: SocketAddr,
    nonce: u64,
    token: Option<u64>,
    mods: &OwnMods,
    now: NetTime,
) -> Result<Client, String> {
    let credentials = Credentials {
        build: "session-probe".to_string(),
        rules_edition: mods.rules.handshake_edition(),
        combat_modes: combat_builtin::combat_modes().mode_versions(),
        sync_capable: false,
        games: mods.says.clone(),
        name: "a player".to_string(),
        reconnect: token,
        client_mods: ClientModsSummary::default(),
        target: PeerTarget::current(),
    };
    let config = ClientConfig {
        rejoin_us: REJOIN_US,
        rules: Arc::clone(&mods.rules),
        ..ClientConfig::default()
    };
    let client = Client::connect(credentials, Peer::Addr(server), nonce, now, config);
    client.map_err(|why| why.to_string())
}

struct GamePlayer {
    client: Client,
    udp: Udp,
    server: SocketAddr,
    records: ContentRecords,
    mods: OwnMods,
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
    /// The star systems of its records, once it has made a port.
    stars: Option<Arc<UniverseCatalog>>,
    /// Whether the next order is to land ([`Self::lands`]).
    is_near: bool,
}

impl GamePlayer {
    fn new(
        server: SocketAddr,
        clock: Clock,
        nonce: u64,
        records: ContentRecords,
    ) -> Result<Self, String> {
        Self::with_mods(server, clock, nonce, (records, OwnMods::default()))
    }

    fn with_mods(
        server: SocketAddr,
        clock: Clock,
        nonce: u64,
        (records, mods): (ContentRecords, OwnMods),
    ) -> Result<Self, String> {
        let now = clock();
        let client = client(server, nonce, None, &mods, now)?;
        let own = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
        Ok(Self {
            client,
            udp: Udp::bind(own, clock).map_err(|why| why.to_string())?,
            server,
            records,
            mods,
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
            stars: None,
            is_near: false,
        })
    }

    /// Leaves the server, stays away for a while and joins again with the token of the seat.
    fn stays_away(&mut self, clock: &Clock, nonce: u64) -> Result<(), String> {
        let token = self.client.token().ok_or("the player has no token")?;
        self.client.leave(clock(), Refusal::Left);
        self.turn(clock());
        std::thread::sleep(AWAY);
        // What came for the old connection is of no use for the new one.
        while Transport::recv(&mut self.udp).is_some() {}
        self.client = client(self.server, nonce, Some(token), &self.mods, clock())?;
        self.ended = None;
        Ok(())
    }

    /// Connects to the server again, which has stopped and started. The answer comes from the
    /// player's place on it.
    fn comes_back(&mut self, clock: &Clock, nonce: u64) -> Result<(), String> {
        let token = self.client.token();
        self.client = client(self.server, nonce, token, &self.mods, clock())?;
        self.made.clear();
        self.ended = None;
        Ok(())
    }

    /// Calls `makes` with the records of this game and with what the program knows of them.
    fn with_content<T>(&self, makes: impl FnOnce(server_port::Content<'_>) -> T) -> T {
        let vehicles = engine().registry::<VehicleModels>().cloned();
        makes(server_port::Content {
            game: self.mods.game,
            records: self.records.clone(),
            vehicles: &vehicles.unwrap_or_else(VehicleModels::default),
            space: &SpacePlugins::of(engine()),
            area: None,
        })
    }

    fn port(&mut self, name: &str) -> Result<Level, String> {
        self.made.push(name.to_string());
        let anims = Arc::new(AnimTable::stand_in());
        let level = self.with_content(|content| server_port::port_of(content, name, anims));
        let level = level.map_err(|why| why.to_string())?;
        self.stars = Some(Arc::clone(level.universe()));
        // The characters of this server have the items and the classes of the game.
        let level = match server_port::has_tables(name) {
            true => {
                level.with_tables_of(&MadeUp.level(&server_port::files::tables(self.mods.game))?)
            }
            false => level,
        };
        Ok(level
            .with_combat_modes(combat_builtin::combat_modes())
            .with_stage_plugins(combat_builtin::stage_plugins())
            .with_odyssey_only(true)
            .with_mods(self.mods.hooks.clone()))
    }

    fn level(&mut self, place: &CellPlace) -> Result<Level, String> {
        match place {
            CellPlace::Record(name) => self.port(name),
            CellPlace::Module(request) => {
                self.made.push(request.module.clone());
                // The areas of a game have the vehicles of its records too. The room of a ship that
                // stands in an area is made from the level of the area.
                let anims = Arc::new(AnimTable::stand_in());
                let ports =
                    self.with_content(|content| server_port::Ports::beside_areas(content, anims))?;
                let level = ports.with_records(MadeUp.level(request)?);
                Ok(level
                    .with_combat_modes(combat_builtin::combat_modes())
                    .with_stage_plugins(combat_builtin::stage_plugins())
                    .with_odyssey_only(true)
                    .with_mods(self.mods.hooks.clone()))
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
                    // The universe makes only open space and the rooms of ships by itself. A drawn
                    // game shows whatever the server says, also a port around the helm.
                    let is_own = cell.0 >= sim::FIRST_OWN_CELL;
                    if is_own && matches!(place, CellPlace::Record(_)) {
                        self.ended = Some(format!("the server says that {cell:?} is {place:?}"));
                    }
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
        self.stays_away(clock, 3)?;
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
        // The undercity is stored with the ship and its room while nobody is there.
        let came = Instant::now();
        self.until(("a while in the sewers", 30), clock, waits, |_| {
            came.elapsed() > AWAY
        })?;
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

    /// The star systems of the records and those that the charts of the ships around name. The
    /// views of the game know the same ones.
    fn charted(&self) -> Option<Arc<UniverseCatalog>> {
        let stars = self.stars.as_ref()?;
        let charted = stars.charted(self.world()?.charts().as_ref());
        Some(charted.unwrap_or_else(|| Arc::clone(stars)))
    }

    /// The closest star system of a generator from `home` that has a planet with a port, the
    /// planet, and the record of the port.
    fn unknown_planet(&self, home: InternId) -> Option<[InternId; 3]> {
        let (own, stars) = (self.stars.as_ref()?, self.charted()?);
        let sites = stars.landable().filter_map(|site| {
            let system = stars.place(site.of)?.system;
            let is_new = own.system(system).is_none() && server_port::is_made(&site.area);
            let far = stars.light_years(home, system).filter(|_| is_new)?;
            Some((far, [system, site.of, site.id]))
        });
        let closest = sites.min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        closest.map(|(_, goal)| goal)
    }

    /// Flies to the planet `body` in the same star system and lands at `site` there.
    fn lands(&mut self, now: NetTime, body: InternId, site: InternId) {
        if now < self.asked_at || self.is_going() {
            return;
        }
        // Only a ship that is near the planet can land.
        let goal = match self.is_near {
            true => Goal::Land(site),
            false => Goal::Cruise(Some(body)),
        };
        self.is_near = !self.is_near;
        self.travels(now, goal);
    }

    /// Boards a ship, flies to a planet that a generator made, and lands there. The answer is the
    /// name of the port, and what happened.
    fn lands_on_an_unknown_planet(
        &mut self,
        clock: &Clock,
        home: InternId,
    ) -> Result<(String, String), String> {
        let flies = |goal: Goal| move |own: &mut Self, now| own.travels(now, goal);
        self.until(("in a ship", 30), clock, Self::boards, |own| {
            own.ship().is_some()
        })?;
        self.until(("in space", 40), clock, flies(Goal::Launch), |own| {
            own.character().is_some() && !own.is_in_port()
        })?;
        let knows = |own: &Self| own.unknown_planet(home).is_some();
        self.until(("near unknown systems", 10), clock, |_, _| (), knows)?;
        let goal = self.unknown_planet(home);
        let [system, body, site] = goal.ok_or("no planet of a generator is near")?;
        let is_there = |spot| matches!(spot, Spot::In { system: at, .. } if at == system);
        self.until(
            ("at the unknown star", 60),
            clock,
            flies(Goal::Jump(system)),
            |own| own.spot.is_some_and(is_there) && own.ship().is_some() && !own.is_going(),
        )?;
        let landed = self.until(
            ("in the port there", 180),
            clock,
            |own, now| own.lands(now, body, site),
            |own| own.is_in_port() && own.ship().is_some(),
        )?;
        let name = self.made.last().cloned().ok_or("the game made no level")?;
        let stars = self.charted().ok_or("the game has no star systems")?;
        let is_right = stars.landable_in(&name).map(|own| own.id) == Some(site);
        let of = |place: Option<&String>| place.cloned().unwrap_or_else(String::new);
        let system = of(stars.system(system).map(|system| &system.name));
        let body = of(stars.place(body).map(|place| &place.name));
        match is_right && server_port::is_made(&name) {
            true => Ok((
                name,
                format!("landed on {body} in the system {system} {landed:.1} s after the jump"),
            )),
            false => Err(format!(
                "the ship is in {name} instead of the port of {body}"
            )),
        }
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

    /// Whether the character stands in the area inside of the Ebon Hawk.
    fn is_in_hawk(&self) -> bool {
        self.ship().is_none()
            && (self.world().and_then(|world| world.place.as_ref()))
                .is_some_and(|place| place.module.eq_ignore_ascii_case(IN_HAWK))
    }

    /// Walks to `to` in the cell where the character is. The walk is also over when the character
    /// has gone into another area.
    fn goes_to(&mut self, clock: &Clock, to: [f32; 2]) -> Result<(), String> {
        let was_in_hawk = self.is_in_hawk();
        let way = |own: &Self| {
            let at = own.stands_at()?;
            Some([0, 1].map(|axis| to[axis] - at[axis]))
        };
        let walks = |own: &mut Self, _| {
            let ahead = way(own);
            own.walks = ahead.is_some();
            if let Some([along, beside]) = ahead {
                own.yaw_deg = beside.atan2(along).to_degrees();
            }
        };
        self.until(("on the way to a place", 40), clock, walks, |own| {
            let is_there = way(own).is_some_and(|way| way[0].hypot(way[1]) < 0.4);
            is_there || own.is_in_hawk() != was_in_hawk
        })?;
        self.walks = false;
        Ok(())
    }

    /// Walks from the start of the port over the ramp into the Ebon Hawk, and to its helm.
    fn boards_hawk(&mut self, clock: &Clock) -> Result<SimId, String> {
        let only_ship = |own: &Self| {
            let mut all = own.world()?.entities.iter();
            Some(all.find(|one| one.kind == Kind::Craft)?.id)
        };
        let sees = |own: &Self| own.character().is_some() && only_ship(own).is_some();
        self.until(("a ship in the port", 30), clock, |_, _| (), sees)?;
        let vehicle = only_ship(self).ok_or("no ship is in the port")?;
        // The ramp leads into the area only after the server has loaded it. Whoever comes earlier
        // walks on under the ship, and tries it again.
        for _ in 0..HAWK_TRIES {
            self.goes_to(clock, HAWK_RAMP)?;
            let begun = Instant::now();
            let waits = |own: &mut Self, _| own.walks = false;
            self.until(("in front of the ramp", 5), clock, waits, |_| {
                begun.elapsed() > Duration::from_secs(3)
            })?;
            self.goes_to(clock, HAWK_ABOVE)?;
            if self.is_in_hawk() {
                break;
            }
        }
        if !self.is_in_hawk() {
            return Err(format!("the ramp led nowhere, at {:?}", self.stands_at()));
        }
        self.goes_to(clock, HAWK_HALL)?;
        self.goes_to(clock, HAWK_HELM)?;
        let sits = |own: &mut Self, now| own.ask(now, Action::EnterSeat { vehicle, seat: 0 });
        self.until(("at the helm in the port", 20), clock, sits, |own| {
            own.ship().is_some()
        })?;
        self.walks = false;
        Ok(vehicle)
    }

    /// Takes the Ebon Hawk into space and orders a jump to the other universe. Then the player
    /// stands up, and is in the area inside of the ship while it changes the server. After that the
    /// player walks and takes the helm again.
    fn crosses_in_hawk(&mut self, clock: &Clock, settings: &Settings) -> Result<String, String> {
        let (there, system) = (&settings.universes[1], &settings.universes[1].systems[0]);
        let flies = |goal: Goal| move |own: &mut Self, now| own.travels(now, goal);
        let vehicle = self.boards_hawk(clock)?;
        let (own, ship) = (self.character(), self.ship());
        self.until(("in space", 40), clock, flies(Goal::Launch), |own| {
            own.character().is_some() && !own.is_in_port() && !own.is_going()
        })?;
        self.until(("in the area", 30), clock, Self::gets_up, Self::is_in_hawk)?;
        let helm = |own: &mut Self, now| own.ask(now, Action::EnterSeat { vehicle, seat: 0 });
        self.until(("at the helm", 20), clock, helm, |own| own.ship() == ship)?;
        let jump = Goal::Jump(InternId::of(system));
        self.until(("before the jump", 20), clock, flies(jump), Self::is_going)?;
        self.until(
            ("up before the jump", 20),
            clock,
            Self::gets_up,
            Self::is_in_hawk,
        )?;
        let from = self.stands_at().ok_or("the player has no place")?;
        if self.server == there.address {
            return Err("the ship was faster than the player".to_string());
        }
        let crossed = self.until(
            ("in the area on the other server", 60),
            clock,
            |_, _| (),
            |own| own.server == there.address && own.is_in_hawk(),
        )?;
        let to = self.stands_at().ok_or("the player has no place there")?;
        let far = |one: [f32; 3], other: [f32; 3]| (one[0] - other[0]).hypot(one[1] - other[1]);
        let moved = far(from, to);
        let begun = Instant::now();
        let walks = |own: &mut Self, _| own.walks = begun.elapsed() < Duration::from_millis(500);
        self.until(("a second on foot", 5), clock, walks, |_| {
            begun.elapsed() > Duration::from_secs(1)
        })?;
        self.walks = false;
        let walked = (self.stands_at()).map_or(0.0, |now| far(to, now));
        if moved > 0.1 || walked < 0.5 || !self.is_in_hawk() || self.character() != own {
            return Err(format!(
                "the player {own:?} was moved by {moved} m, walked {walked} m and is {:?} now",
                self.character()
            ));
        }
        self.until(("at the helm there", 20), clock, helm, |own| {
            own.ship() == ship
        })?;
        Ok(format!(
            "stood in {IN_HAWK} on the other server {crossed:.1} s after standing up, was moved by {moved:.3} m, walked {walked:.1} m there and took the helm of the same ship. The levels: {:?}",
            self.made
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
    with_server(&settings, &world, || plays(&settings, &clock))
}

/// The ships in the ports are Ebon Hawks. A player stands in the area inside of one while it jumps to
/// the other universe of the server. The area is made up ([`MadeUp`]). The recordings of both
/// universes replay.
pub fn an_area_flies_along(folder: &Path) -> Result<String, String> {
    let _ = settings(folder, 4)?;
    let file = folder.join("server.toml");
    let failed = |why: std::io::Error| why.to_string();
    let text = std::fs::read_to_string(&file).map_err(failed)?;
    std::fs::write(&file, format!("ship = \"{HAWK}\"\nships = 1\n{text}")).map_err(failed)?;
    let settings = Settings::read(&file)?;
    let world = Ports::with_files(
        &settings,
        Mods::default(),
        Some(&|_, _| Ok(Arc::new(MadeUp))),
    )?;
    let started = Instant::now();
    let clock: Clock = Arc::new(move || NetTime(started.elapsed().as_micros() as u64 + 1));
    let own = records(settings.records.first().map(|file| &**file))?;
    let mut player = GamePlayer::new(settings.universes[0].address, Arc::clone(&clock), 1, own)?;
    let told = with_server(&settings, &world, || {
        player.crosses_in_hawk(&clock, &settings)
    })?;
    // The complete recordings are the same. A recording of one cell alone does not know the others.
    // Here the pilot stands inside while the ship flies through the space around it on the second
    // server, and most of the ticks that need another cell are of that space.
    let replayed = crate::probes::replay_with(&settings, &world, 10)?;
    Ok(format!("{told}. {replayed}"))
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

/// A player flies from Halvane to a star system that a generator makes, and lands on a planet
/// there. The game makes the same port as the server. The server stops and starts again, and the
/// ship still stands there. It takes off again. The recordings replay.
pub fn a_ship_lands_in_a_generated_system(folder: &Path) -> Result<String, String> {
    let _ = settings(folder, 4)?;
    let file = folder.join("server.toml");
    let failed = |why: std::io::Error| why.to_string();
    let text = std::fs::read_to_string(&file).map_err(failed)?;
    let text = text
        .replace("body/dantooine", "body/halvane_prime")
        .replace("system/dantooine", "system/halvane");
    std::fs::write(&file, text).map_err(failed)?;
    let fast = r#"
schema = 1
record = "kjk.space:travel/hyperdrive"
[fields]
charge_s = 1
light_years_per_s = 100000
well_radii = 0.01
cruise_charge_s = 1
cruise_share_per_s = 1
"#;
    std::fs::write(folder.join("fast.rec.toml"), fast).map_err(failed)?;
    let mut settings = Settings::read(&file)?;
    settings.universes.truncate(1);
    let world = Ports::new(&settings)?;
    let started = Instant::now();
    let clock: Clock = Arc::new(move || NetTime(started.elapsed().as_micros() as u64 + 1));
    let server = settings.universes[0].address;
    let own = records(settings.records.first().map(|file| &**file))?;
    let mut player = GamePlayer::new(server, Arc::clone(&clock), 1, own)?;
    let landed = with_server(&settings, &world, || {
        player.lands_on_an_unknown_planet(&clock, InternId::of("kjk.space:system/halvane"))
    })?;
    let (port, told) = landed;
    let before = (player.character(), player.ship());
    let away = with_server(&settings, &world, || {
        player.comes_back(&clock, 2)?;
        let is_back = |own: &GamePlayer| own.character().is_some();
        player.until(("back", 60), &clock, |_, _| (), is_back)?;
        let after = (player.character(), player.ship());
        if before != after || !player.made.contains(&port) {
            let made = &player.made;
            return Err(format!("{before:?} came back as {after:?} in {made:?}"));
        }
        let launch = |own: &mut GamePlayer, now| own.travels(now, Goal::Launch);
        player.until(("in space again", 40), &clock, launch, |own| {
            own.character().is_some() && !own.is_in_port()
        })
    })?;
    let replayed = crate::probes::replay_all(&settings, &world)?;
    Ok(format!(
        "{told} in the port {port}, and was there after a new start. In space again after {away:.1} s. {replayed}"
    ))
}

/// Runs the whole server while `plays` runs.
pub(crate) fn with_server<T>(
    settings: &Settings,
    world: &Ports,
    plays: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    let stops = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let server = scope.spawn(|| run::all(settings, world, &stops, &|what| eprintln!("{what}")));
        let played = plays();
        stops.store(true, Ordering::Relaxed);
        server.join().map_err(|_| "the server panicked")??;
        played
    })
}
