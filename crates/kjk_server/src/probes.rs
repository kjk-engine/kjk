//! Players for the checks of a whole server. They talk to its processes over UDP and know only
//! what those send them.

use std::collections::BTreeSet;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use net::io::{Clock, Udp};
use net::session::cells_client::{CellClient, Rings};
use net::{NetTime, Peer, Transport};
use server_port::cells::FIRST;
use sim::action::{Action, Call, CheatOrder, Goal, ScreenUse, TableRow, TravelOrder};
use sim::cheats::Rule;
use sim::moves::view_angles;
use sim::{CellId, Command, Kind, SimId, SimWorld, Snapshot, WorldConfig, buttons};
use sim_core::campaign::DefeatRule;
use sim_core::{CellKind, InternId};
use sim_world::craft::AttachSlot;
use universe_host::recorder::recordings;

use crate::{Ports, Settings, World as _, replay, run};

/// The time between two frames of a player's game.
const FRAME_US: u64 = 8_000;
/// The commands of a player are for so many ticks after the newest one that it knows.
const LEAD: u64 = 12;
/// A player who hears nothing for so long connects again.
const QUIET_US: u64 = 3_000_000;
/// The players ask again for what did not happen after so long.
const ASKS_EVERY_US: u64 = 500_000;

pub mod endurance;
mod processes;
pub mod programs;

pub use processes::{Processes, Role};

/// The settings of a server on this computer with two universes, whose ships travel fast. The
/// first one has Dantooine and the second one Tatooine.
pub fn settings(folder: &Path, seats: u8) -> Result<Settings, String> {
    let fast = r#"
schema = 1
record = "kjk.space:travel/hyperdrive"
[fields]
charge_s = 1
light_years_per_s = 100000
well_radii = 0.01
"#;
    std::fs::create_dir_all(folder).map_err(|why| why.to_string())?;
    std::fs::write(folder.join("fast.rec.toml"), fast).map_err(|why| why.to_string())?;
    // Free ports of this computer. Another program could take one before the server does, but
    // the system does not give the same port again soon.
    let free = || {
        let socket = std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0));
        socket.and_then(|socket| Ok(socket.local_addr()?.port()))
    };
    let ports: Result<Vec<u16>, _> = (0..3).map(|_| free()).collect();
    let ports = ports.map_err(|why| why.to_string())?;
    let text = format!(
        r#"
folder = "saves"
secret = "only for a check on this computer"
directory = "127.0.0.1:{}"
seats = {seats}
traffic = false
build = "session-probe"
records = ["fast.rec.toml"]
save_every_s = 1
recordings = 5

[[universes]]
planet = "kjk.space:body/dantooine"
systems = ["kjk.space:system/dantooine"]
listen = "127.0.0.1:{}"

[[universes]]
planet = "kjk.space:body/tatooine"
systems = ["kjk.space:system/tatooine"]
listen = "127.0.0.1:{}"
"#,
        ports[0], ports[1], ports[2]
    );
    let file = folder.join("server.toml");
    std::fs::write(&file, text).map_err(|why| why.to_string())?;
    Settings::read(&file)
}

/// A player with a plain client.
pub struct Player {
    client: CellClient,
    udp: Udp,
    /// The process that the player plays on.
    pub server: SocketAddr,
    /// The player walks in this direction, in degrees, or flies ahead.
    pub walks: Option<f32>,
    /// The player presses the key that leaves a seat in the next frame.
    gets_up: bool,
    heard: NetTime,
    /// The player does not connect again before this time.
    again_at: NetTime,
    frame_at: NetTime,
    asked_at: NetTime,
    /// The newest tick that the player knows, and when it came.
    newest: (u64, NetTime),
    /// How often the player was sent to another server, and connected again.
    pub moves: u32,
    /// How many of these times the character was on foot in the room of a ship.
    pub moves_on_foot: u32,
    pub returns: u32,
    /// The bytes of the connections before this one.
    received: usize,
    /// Why the last connection ended.
    pub told: String,
}

impl Player {
    fn new(server: SocketAddr, clock: Clock, nonce: u64) -> Result<Self, String> {
        let now = clock();
        let own = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
        Ok(Self {
            client: client(now, nonce, None),
            udp: Udp::bind(own, clock).map_err(|why| why.to_string())?,
            server,
            walks: None,
            gets_up: false,
            heard: now,
            again_at: now,
            frame_at: now,
            asked_at: now,
            newest: (0, now),
            moves: 0,
            moves_on_foot: 0,
            returns: 0,
            received: 0,
            told: String::new(),
        })
    }

    fn turn(&mut self, now: NetTime, nonce: u64) {
        while let Some(datagram) = Transport::recv(&mut self.udp) {
            if datagram.from == Peer::Addr(self.server) {
                self.heard = now;
                self.client.receive(now, &datagram.bytes);
            }
        }
        let moved = self.client.moved;
        let is_lost = now.since(self.heard) > QUIET_US || self.client.ended.is_some();
        if moved.is_some() || is_lost && now >= self.again_at {
            self.again_at = now.plus(ASKS_EVERY_US);
            if let Some(why) = &self.client.ended {
                self.told = why.to_string();
            }
            match moved {
                Some(to) => {
                    self.server = to;
                    self.moves += 1;
                    self.moves_on_foot += u32::from(self.is_in_room());
                }
                None => self.returns += 1,
            }
            self.received += self.client.received;
            self.client = client(now, nonce, self.client.token);
            (self.heard, self.newest) = (now, (0, now));
        }
        if now >= self.frame_at {
            self.frame_at = now.plus(FRAME_US);
            self.client.take_made();
            let newest = self.world().map_or(0, |(_, world)| world.tick);
            if newest > self.newest.0 {
                self.newest = (newest, now);
            }
            let (tick, since) = self.newest;
            let tick = tick + now.since(since) / FRAME_US + LEAD;
            self.client.frame(now, tick, self.command());
            self.gets_up = false;
        }
        while let Some(bytes) = self.client.poll_transmit(now) {
            Transport::send(&mut self.udp, Peer::Addr(self.server), &bytes);
        }
    }

    fn command(&self) -> Command {
        let forward = if self.walks.is_some() { 127 } else { 0 };
        let buttons = if self.gets_up { buttons::USE } else { 0 };
        Command {
            angles: view_angles(0.0, self.walks.unwrap_or(90.0)),
            forward,
            buttons,
            ..Command::default()
        }
    }

    /// The newest world with the player's character, and its cell. A server with one cell does
    /// not name it.
    fn world(&self) -> Option<(Option<CellId>, &Snapshot)> {
        if !self.client.switched {
            return Some((None, self.client.newest_classic()?));
        }
        let home = self.client.home()?;
        let newest = self.client.cells.cells.get(&home)?.ring.newest()?;
        Some((Some(home), &newest.shown))
    }

    /// The number of the player's character.
    pub fn character(&self) -> Option<SimId> {
        let (_, world) = self.world()?;
        Some(world.body(self.client.seat?)?.id)
    }

    /// Whether the character is in an area, and not in space.
    pub fn is_in_port(&self) -> bool {
        let first = CellId(0);
        (self.world()).is_some_and(|(cell, _)| cell.unwrap_or(first) == first)
            && self.character().is_some()
    }

    /// The ship in which the character has a seat.
    pub fn ship(&self) -> Option<SimId> {
        let (own, (_, world)) = (self.character()?, self.world()?);
        let (_, craft) = world.crafts.iter().find(|(id, _)| *id == own)?;
        let attached = craft.attached.as_ref()?;
        matches!(attached.slot, AttachSlot::Seat(_)).then_some(attached.parent)
    }

    /// Whether the character walks about in the room inside of a ship.
    pub fn is_in_room(&self) -> bool {
        let home = self.client.home();
        let cell = home.and_then(|home| self.client.cells.cells.get(&home));
        let newest = cell.and_then(|cell| cell.ring.newest());
        newest.is_some_and(|newest| newest.frame.kind == CellKind::Interior)
    }

    /// Presses the key that leaves a seat, but not much more often than twice in a second.
    pub fn stands_up(&mut self, now: NetTime) {
        if now >= self.asked_at {
            self.asked_at = now.plus(ASKS_EVERY_US);
            self.gets_up = true;
        }
    }

    /// How many ships and how many characters of players are in the cell.
    pub fn sees(&self) -> (usize, usize) {
        let entities = || {
            self.world()
                .into_iter()
                .flat_map(|(_, world)| &world.entities)
        };
        let ships = entities().filter(|one| one.kind == Kind::Craft);
        let players = entities().filter(|one| matches!(one.kind, Kind::Avatar(_)));
        (ships.count(), players.count())
    }

    /// The ship that is closest to the character.
    fn closest_ship(&self) -> Option<SimId> {
        let (_, world) = self.world()?;
        let own = world.body(self.client.seat?)?.position;
        let far = |at: [f32; 3]| (at[0] - own[0]).hypot(at[1] - own[1]);
        let ships = world.entities.iter();
        let ships = ships.filter(|one| one.kind == Kind::Craft);
        let closest = ships.min_by(|a, b| far(a.position).total_cmp(&far(b.position)));
        closest.map(|ship| ship.id)
    }

    /// Asks for `action`, but not much more often than twice in a second.
    fn ask(&mut self, now: NetTime, action: Action) {
        if now >= self.asked_at {
            self.asked_at = now.plus(ASKS_EVERY_US);
            self.client.act(action);
        }
    }

    /// Takes the seat `seat` of the closest ship.
    pub fn boards(&mut self, now: NetTime, seat: u8) {
        if let Some(vehicle) = self.closest_ship() {
            self.ask(now, Action::EnterSeat { vehicle, seat });
        }
    }

    /// Opens the screen `screen` of a mod, such as `my-mod:market`. The host forgets it when the
    /// player goes to another universe.
    pub fn opens(&mut self, screen: &str) {
        let screen = screen.to_string();
        self.uses(ScreenUse::Opened { screen });
    }

    /// Presses the button `control` of the open screen, with the row and the number that the
    /// player chose.
    pub fn presses(&mut self, control: &str, row: Option<TableRow>, number: i32) {
        let control = control.to_string();
        self.uses(ScreenUse::Press {
            control,
            row,
            number,
        });
    }

    fn uses(&mut self, used: ScreenUse) {
        self.client.act(Action::UseScreen(Box::new(used)));
    }

    /// Does what nobody can do on a server: allows cheats, makes a ship with one, and pauses the
    /// game for everybody.
    fn plays_the_host(&mut self) {
        let ship = Call {
            vehicle: InternId::of("kjk.vehicles:vehicle/courier"),
            pilot: None,
            count: 1,
            is_ally: true,
        };
        for action in [
            Action::Cheat(CheatOrder::Policy(Rule::All)),
            Action::Cheat(CheatOrder::Vehicle(ship)),
            Action::Break,
        ] {
            self.client.act(action);
        }
    }

    /// Orders a journey, unless the ship is on one or charges for it. A new order begins the
    /// charge again.
    pub fn travels(&mut self, now: NetTime, goal: Goal) {
        let ship = self.ship();
        let is_going = self.world().is_some_and(|(_, world)| {
            let mut crafts = world.crafts.iter();
            crafts.any(|(id, craft)| Some(*id) == ship && craft.travel.is_some())
        });
        if !is_going {
            self.ask(now, Action::OrderTravel(TravelOrder::Go(goal)));
        }
    }

    /// The newest tick that the player knows, and how many bytes came.
    pub fn progress(&self) -> (u64, usize) {
        (self.newest.0, self.received + self.client.received)
    }

    /// What was wrong with the packets of the server.
    pub fn errors(&self) -> Vec<String> {
        let errors = self.client.cells.errors.iter();
        errors
            .map(|(what, count)| format!("{what}: {count}"))
            .collect()
    }
}

fn client(now: NetTime, nonce: u64, token: Option<u64>) -> CellClient {
    let modes = combat_builtin::combat_modes().mode_versions();
    let rules = (rules::DEFAULTS.handshake_edition(), modes);
    let mut client = CellClient::connect_with_rules(now, nonce, token, rules);
    client.rings = Rings::SHORT;
    client
}

/// All players of a check.
pub struct Players {
    pub all: Vec<Player>,
    clock: Clock,
    nonce: u64,
}

impl Default for Players {
    fn default() -> Self {
        let started = Instant::now();
        Self {
            all: Vec::new(),
            clock: Arc::new(move || NetTime(started.elapsed().as_micros() as u64 + 1)),
            nonce: 1,
        }
    }
}

impl Players {
    pub fn now(&self) -> NetTime {
        (self.clock)()
    }

    pub fn join(&mut self, server: SocketAddr, count: usize) -> Result<(), String> {
        for _ in 0..count {
            self.nonce += 1;
            let new = Player::new(server, Arc::clone(&self.clock), self.nonce)?;
            self.all.push(new);
        }
        Ok(())
    }

    /// Plays until `is_so`. `acts` does something for the players before each turn.
    pub fn until(
        &mut self,
        what: &str,
        seconds: u64,
        mut acts: impl FnMut(&mut [Player], NetTime),
        is_so: impl Fn(&[Player]) -> bool,
    ) -> Result<f64, String> {
        let begun = Instant::now();
        while !is_so(&self.all) {
            if begun.elapsed() > Duration::from_secs(seconds) {
                let places: Vec<String> = (self.all.iter().take(4))
                    .map(|one| {
                        let (port, ship) = (one.server.port(), one.ship());
                        let notices = one.client.notices.iter().rev();
                        let notices =
                            notices.filter(|(_, _, what)| !what.starts_with("SeatContacts"));
                        let notices = notices.take(3);
                        format!(
                            "at {port} in {:?}, ship {ship:?}, ended {:?}, told {:?}",
                            one.client.body(),
                            one.told,
                            notices.collect::<Vec<_>>()
                        )
                    })
                    .collect();
                return Err(format!("not within {seconds} s: {what}. {places:#?}"));
            }
            let now = self.now();
            acts(&mut self.all, now);
            for player in &mut self.all {
                self.nonce += 1;
                player.turn(now, self.nonce);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(begun.elapsed().as_secs_f64())
    }

    /// The first two players board a ship, fly it from the port of the first universe to that of
    /// the second one, and land there. The answer says how long the parts took.
    pub fn cross(&mut self, settings: &Settings) -> Result<String, String> {
        let there = settings.universes[1].address;
        let walks = |players: &mut [Player], now| {
            for (seat, player) in (0..).zip(players.iter_mut().take(2)) {
                player.walks = player.ship().is_none().then_some(90.0);
                player.boards(now, seat);
            }
        };
        let both = |is_so: fn(&Player) -> bool| {
            move |players: &[Player]| players.iter().take(2).all(is_so)
        };
        let boarded = self.until("both are in the ship", 20, walks, |players| {
            let ship = players[0].ship();
            ship.is_some() && players[1].ship() == ship
        })?;
        let crew: Vec<_> = self.all[..2].iter().map(Player::character).collect();
        let ship = self.all[0].ship();
        let flies = |goal: Goal| {
            move |players: &mut [Player], now| {
                players[0].walks = None;
                players[0].travels(now, goal);
            }
        };
        let rose = self.until(
            "the ship is in space",
            40,
            flies(Goal::Launch),
            both(|one| !one.is_in_port() && one.character().is_some()),
        )?;
        let system = InternId::of(&settings.universes[1].systems[0]);
        let crossed = self.until(
            "both are on the other server",
            60,
            flies(Goal::Jump(system)),
            |players| {
                let mut crew = players.iter().take(2);
                crew.all(|one| one.server == there && one.ship().is_some())
            },
        )?;
        let landed = self.until(
            "the ship stands in the other port",
            60,
            flies(Goal::Land(server_port::site(&settings.universes[1].planet))),
            both(|one| one.is_in_port() && one.ship().is_some()),
        )?;
        let same = crew
            == (self.all[..2].iter())
                .map(Player::character)
                .collect::<Vec<_>>()
            && self.all[..2].iter().all(|one| one.ship() == ship);
        if !same {
            return Err("another ship or another crew came".to_string());
        }
        Ok(format!(
            "boarded in {boarded:.1} s, in space {rose:.1} s later, on the other server {crossed:.1} s later, landed {landed:.1} s later"
        ))
    }
}

/// The processes of a server as threads. Two players fly from one universe to the other, where
/// a third one is. That one tries what only a host could do. Then all processes stop and start
/// again, and everybody is where they were.
pub fn a_crew_flies_to_another_server(folder: &Path) -> Result<String, String> {
    let settings = settings(folder, 4)?;
    let world = Ports::new(&settings)?;
    let mut players = Players::default();
    let mut told = Vec::new();
    for part in 0..2 {
        let stops = AtomicBool::new(false);
        let done = std::thread::scope(|scope| {
            let (settings, world, stops) = (&settings, &world, &stops);
            let say = |what: &str| eprintln!("{what}");
            let directory = scope.spawn(move || run::directory(settings, stops, &say));
            let servers = [0, 1]
                .map(|nth| scope.spawn(move || run::universe(settings, world, nth, stops, &say)));
            let played = match part {
                0 => fly_and_land(&mut players, settings),
                _ => come_back(&mut players),
            };
            stops.store(true, Ordering::Relaxed);
            for thread in servers.into_iter().chain([directory]) {
                thread.join().map_err(|_| "a process panicked")??;
            }
            played
        })?;
        told.push(done);
    }
    told.push(replay_all(&settings, &world)?);
    let errors: Vec<_> = players.all.iter().flat_map(Player::errors).collect();
    match errors.is_empty() {
        true => Ok(told.join(". ")),
        false => Err(format!("{told:?}, wrong packets: {errors:?}")),
    }
}

/// Replays all recordings of the server, and those of each cell alone.
pub fn replay_all(settings: &Settings, world: &Ports) -> Result<String, String> {
    let (mut files, mut bytes, mut ticks, mut of_cells, mut missing) = (0, 0, 0, 0, 0);
    for nth in 0..settings.universes.len() as u16 {
        let folder = replay::folder(settings, nth);
        for file in recordings(&folder).map_err(|why| why.to_string())? {
            let named = |why| format!("{}: {why}", file.display());
            files += 1;
            bytes += std::fs::metadata(&file).map_or(0, |about| about.len());
            ticks += replay::whole(world, nth, &file).map_err(named)?;
            for (cell, had) in replay::cells(&file)? {
                let cut = replay::cell(world, nth, &file, cell, &folder.join("cells"));
                let cut = cut.map_err(named)?;
                for part in &cut.files {
                    replay::whole(world, nth, part).map_err(named)?;
                }
                if cut.ticks + cut.missing.len() != had {
                    return Err(named(format!("the cell {} had {had} ticks", cell.0)));
                }
                of_cells += had;
                missing += cut.missing.len();
            }
        }
    }
    match files >= settings.universes.len() && missing * 100 < of_cells {
        true => Ok(format!(
            "{files} recordings with {ticks} ticks and {} KiB replay, and those of single cells have all but {missing} of {of_cells} ticks",
            bytes / 1024
        )),
        false => Err(format!(
            "{files} recordings, and {missing} of {of_cells} ticks need other cells"
        )),
    }
}

/// Runs `kjk-server audit` for the recording of the server with the most events, with each of the
/// options that choose a part of the list or its place. `program` is `kjk-server`, and `file` has
/// the settings.
pub fn audit_with_options(
    program: &Path,
    file: &Path,
    settings: &Settings,
) -> Result<String, String> {
    let run = |nth: u16, recording: &Path, options: &[&str]| {
        let mut command = std::process::Command::new(program);
        command.arg("audit").arg(nth.to_string());
        command.args([recording, file]).args(options);
        let done = command.output().map_err(|why| why.to_string())?;
        let said = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
        match done.status.success() {
            true => Ok(said(&done.stdout)),
            false => Err(format!("audit {options:?}: {}", said(&done.stderr))),
        }
    };
    let mut most = (0, 0, PathBuf::new(), String::new());
    for nth in 0..settings.universes.len() as u16 {
        for recording in
            recordings(&replay::folder(settings, nth)).map_err(|why| why.to_string())?
        {
            let list = run(nth, &recording, &["--json"])?;
            if list.lines().count() > most.0 {
                most = (list.lines().count(), nth, recording, list);
            }
        }
    }
    let (events, nth, recording, list) = most;
    let line = list.lines().nth(events / 2).ok_or("no event at all")?;
    let tick = line.strip_prefix("{\"tick\":");
    let tick = tick.and_then(|rest| rest.split(',').next()?.parse::<u64>().ok());
    let tick = tick.ok_or_else(|| format!("no tick in {line}"))?;
    let of = |options: &[&str]| run(nth, &recording, options);
    let before = of(&["--to-tick", &tick.to_string(), "--json"])?;
    let after = of(&["--from-tick", &(tick + 1).to_string(), "--json"])?;
    if before + after.as_str() != list {
        return Err(format!("the list is another one when it is cut at {tick}"));
    }
    let counts = of(&["--count"])?;
    let counts = (counts.lines()).map(|line| line.split_whitespace().next()?.parse::<usize>().ok());
    let counted: Option<usize> = counts.sum();
    if counted != Some(events) {
        return Err(format!("{counted:?} events are counted, not {events}"));
    }
    let into = settings.folder.join("audit.jsonl");
    let shown = of(&["--json", "--out", &into.display().to_string()])?;
    let written = std::fs::read_to_string(&into).map_err(|why| why.to_string())?;
    if !shown.is_empty() || written != list {
        return Err(format!("{} does not have the list", into.display()));
    }
    Ok(format!("{events} events, cut, counted and in a file"))
}

fn fly_and_land(players: &mut Players, settings: &Settings) -> Result<String, String> {
    let [first, second] = [0, 1].map(|nth: usize| settings.universes[nth].address);
    players.join(first, 2)?;
    players.join(second, 1)?;
    players.until(
        "everybody has a character",
        60,
        |_, _| {},
        |players| players.iter().all(|one| one.character().is_some()),
    )?;
    // The third player is the first one in the other universe. The game goes on all the same,
    // and there is no other ship later.
    players.all[2].plays_the_host();
    let told = players.cross(settings)?;
    let sees = players.all[2].sees();
    // The four ships of the port, the one that came, and three players.
    players.until(
        "the third player sees them",
        10,
        |_, _| {},
        |players| players[2].sees() == (5, 3),
    )?;
    let moves: Vec<u32> = players.all.iter().map(|one| one.moves).collect();
    match moves[..] == [1, 1, 0] {
        true => Ok(told),
        false => Err(format!(
            "the players moved {moves:?} times, and see {sees:?}"
        )),
    }
}

/// The players come back after all processes stopped.
fn come_back(players: &mut Players) -> Result<String, String> {
    let before: BTreeSet<_> = players.all.iter().map(Player::character).collect();
    let returns: Vec<u32> = players.all.iter().map(|one| one.returns).collect();
    let took = players.until(
        "everybody is back",
        60,
        |_, _| {},
        |players| {
            let mut all = players.iter().zip(&returns);
            all.all(|(one, before)| one.returns > *before && one.character().is_some())
        },
    )?;
    let after: BTreeSet<_> = players.all.iter().map(Player::character).collect();
    let sees = players.all[2].sees();
    match before == after && sees == (5, 3) {
        true => Ok(format!("back {took:.1} s after a new start")),
        false => Err(format!(
            "{before:?} came back as {after:?}, and see {sees:?}"
        )),
    }
}

/// Wrong settings are refused, and the answer names the setting.
///
/// # Panics
/// When one is not.
pub fn settings_say_what_is_wrong() {
    let right = r#"
folder = "saves"
secret = "sixteen letters!"
directory = "127.0.0.1:7400"

[[universes]]
planet = "kjk.space:body/dantooine"
systems = ["kjk.space:system/dantooine"]
listen = "127.0.0.1:7401"
"#;
    let read = |text: &str| Settings::parse(text, Path::new("server"));
    let settings = read(right).expect("the right settings");
    assert_eq!(settings.folder, Path::new("server").join("saves"));
    assert_eq!((settings.seats, settings.cells), (32, 16));
    assert_eq!(settings.player_kb_s, 0, "no limit without the setting");
    assert!(
        !settings.hide_unknown_ships,
        "every ship without the setting"
    );
    assert_eq!(settings.universes[0].address, settings.universes[0].listen);
    let world = Ports::new(&settings).expect("the world of the right settings");
    let port = world.level_of(0, FIRST, None, "").expect("the first port");
    let port = SimWorld::new(WorldConfig::one_seat(), port).expect("a world in the port");
    let defeat = port.hooks().session.defeat;
    assert_eq!(defeat, DefeatRule::SafePlace, "no player can load a save");

    let second = &right[right.find("[[universes]]").expect("a universe")..];
    let cases = [
        (right.replace("sixteen", "ten"), "`secret`"),
        (right.replace("folder", "folders"), "folder"),
        (format!("seats = 65\n{right}"), "`seats`"),
        (format!("cells = 17\n{right}"), "`cells`"),
        (format!("player_kb_s = -1\n{right}"), "`player_kb_s`"),
        // The network does not go below its own lowest limit.
        (
            format!("player_kb_s = 9\n{right}"),
            "`player_kb_s` has to be 0 or a number from 10 to 100000",
        ),
        (format!("seat = 5\n{right}"), "`seat`"),
        (format!("{right}{second}"), "two universes"),
        (right.replace("127.0.0.1:7401", "0.0.0.0:7401"), "`address`"),
        (right.replace(":7400", ""), "`directory`"),
        (right[..right.len() - second.len()].to_string(), "universes"),
    ];
    for (text, names) in cases {
        let why = read(&text).expect_err(names);
        assert!(why.contains(names), "{why:?} does not name {names}");
    }
    let slowest = format!("player_kb_s = 10\n{right}");
    let slowest = read(&slowest).expect("the lowest limit");
    assert_eq!(slowest.player_kb_s, 10);
    let one_game = format!("kotor1 = \"one\"\n{right}");
    let why = read(&one_game).expect_err("KOTOR 2 is missing");
    assert!(why.contains("`kotor2`"), "{why}");
    let games = format!("kotor1 = \"no such folder\"\nkotor2 = \"two\"\n{right}");
    let games = read(&games).expect("the folders are checked with the world");
    let why = Ports::new(&games).err().expect("no such folder");
    assert!(why.contains("no such folder"), "{why}");
    let nowhere = right.replace("body/dantooine", "body/nowhere");
    let nowhere = read(&nowhere).expect("the names are checked with the world");
    let why = Ports::new(&nowhere).err().expect("no such planet");
    assert!(why.contains("body/nowhere"), "{why}");
}
