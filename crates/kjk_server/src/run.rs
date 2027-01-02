//! The processes of a server, and all of them in one ([`all`]).

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use net::handshake::{Credentials, JoinKey};
use net::io::{Clock, FineTimer, SocketConfig, Udp};
use net::session::msg::LevelRequest;
use net::session::server::{FOR_GOOD, Server, ServerConfig, ServerEvent};
use net::wire::{ClientModsSummary, PeerTarget};
use net::{NetTime, Transport};
use sim::interest::AddedInterest;
use sim::{PauseRule, Seat, TickRate, TransitionRule, Universe, UniverseLoadPolicy};
use universe_host::directory::{Ask, Member, Secret, Service};
use universe_host::ferry::Ferry;
use universe_host::handoff::{Folder, Handoffs};
use universe_host::keeper::{self, Keeper, Kept, Pace, Writer};
use universe_host::stepper::NoArea;
use universe_host::storage::{Database, Files};
use universe_host::{HostEvent, Landed, Passage, Recorder, UniverseHost};

use crate::{Program, Running, SavedLevels, Settings, World, replay};

/// The host waits at most so long for a packet.
const WAIT: Duration = Duration::from_micros(500);
/// The same refusal of a player is said again only after so long.
const SAYS_AGAIN_US: u64 = 10_000_000;
/// The host looks so often at what the directory said.
const LOOKS_EVERY_US: u64 = 100_000;
/// A process that waits for a universe looks so often whether it has it.
const WAITS: Duration = Duration::from_millis(50);
/// A process waits so long until the one that had the universe before gives the socket free.
const FREES: Duration = Duration::from_secs(60);
/// How long the players have to load the levels.
const LOAD_WAIT_US: u64 = 30_000_000;

/// A recording has so many seconds.
const RECORDS_S: u64 = 60;

/// Where a process says what happens.
pub type Say<'a> = &'a dyn Fn(&str);

/// Runs the directory and all universes of a server in this process until `stops`. When one of them
/// ends, the others stop too. Each universe is saved before it ends.
pub fn all(
    settings: &Settings,
    world: &(dyn World + Sync),
    stops: &AtomicBool,
    say: &(dyn Fn(&str) + Sync),
) -> Result<(), String> {
    /// Stops the others, also when the thread that has it panics.
    struct Last<'a>(&'a AtomicBool);
    impl Drop for Last<'_> {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Relaxed);
        }
    }
    std::thread::scope(|scope| {
        let service = scope.spawn(|| {
            let _last = Last(stops);
            directory(settings, stops, &|what| say(what))
        });
        let universes = (0..settings.universes.len() as u16).map(|nth| {
            scope.spawn(move || {
                let _last = Last(stops);
                universe(settings, world, nth, stops, &|what| say(what))
            })
        });
        let parts: Vec<_> = universes.collect();
        let mut done = Ok(());
        for part in parts.into_iter().chain([service]) {
            let ended = part.join();
            done = done.and(ended.unwrap_or_else(|_| Err("a part of the server broke".into())));
        }
        done
    })
}

/// Runs the directory until `stops`.
pub fn directory(settings: &Settings, stops: &AtomicBool, say: Say<'_>) -> Result<(), String> {
    let at = settings.directory;
    let service = Service::start(at, Secret::of(&settings.secret));
    let service = service.map_err(|why| format!("the directory cannot use {at}: {why}"))?;
    say(&format!("the directory waits at {}", service.address()));
    while !stops.load(Ordering::Relaxed) {
        std::thread::sleep(WAITS);
    }
    Ok(())
}

/// Runs the universe `nth` of the server until `stops`. When another process has it, this one
/// waits until that one has stopped.
///
/// It is an error when another process takes the universe, or when the universe breaks.
pub fn universe(
    settings: &Settings,
    world: &dyn World,
    nth: u16,
    stops: &AtomicBool,
    say: Say<'_>,
) -> Result<(), String> {
    let own = settings.universe(nth)?;
    let mut listener = Listener {
        program: world.program(nth)?,
        by_sensors: settings.hide_unknown_ships,
    };
    let _timer = FineTimer::start();
    let mut database = Files::open(settings.folder.join("database")).map_err(text)?;
    // The common clock goes on from the last tick of the whole server.
    let last = (0..settings.universes.len() as u16)
        .map(|nth| last_tick(&database, nth))
        .max();
    let mut process = [0; 8];
    getrandom::fill(&mut process).map_err(text)?;
    let ask = Ask {
        process: u64::from_le_bytes(process),
        universe: nth,
        address: own.address,
        tick: last.unwrap_or(0),
        runs: false,
    };
    let secret = Secret::of(&settings.secret);
    let member = Member::start(settings.directory, secret, ask).map_err(text)?;
    if !waits_for_universe(&member, stops, say) {
        return Ok(());
    }
    let started = Instant::now();
    let now = move || NetTime(started.elapsed().as_micros() as u64);
    let time: Clock = Arc::new(now);
    // The process that had the universe before saves it until it notices that it has lost it.
    let Some(mut udp) = opens(own.listen, &time, settings.seats, stops, say)? else {
        return Ok(());
    };

    let claim = database.claim(nth).map_err(text)?;
    for note in &claim.notes {
        say(note);
    }
    let folder = Folder::open(settings.folder.join("ships"))?;
    let mut handoffs = Handoffs::new(folder);
    let loaded = keeper::load(&claim).map_err(|why| format!("the save is damaged: {why:?}"))?;
    let rate = TickRate::default();
    let tick = member.known().tick().unwrap_or(ask.tick);
    let clock = (tick, rate.time_ms(tick));
    let mut saved = BTreeMap::new();
    let (mut universe, written) = match loaded {
        None => (world.begin(nth, clock)?, None),
        Some((head, written)) => {
            let levels = SavedLevels::new(world, nth, &head);
            let level = |cell| levels.of(cell, "");
            let policy = UniverseLoadPolicy::default();
            let loaded = Universe::from_head_with_rules(&head, level, policy, world.rules());
            let mut universe = levels.end(loaded.map_err(text))?.universe;
            saved = universe.characters();
            let mut level = |cell, module: &str| levels.of(cell, module);
            let stranded = handoffs.recover(&mut universe, &mut level);
            let stranded = levels.end(stranded.map_err(|stuck| {
                format!("the ship {:?} on its way is stuck: {}", stuck.id, stuck.why)
            }))?;
            if !stranded.is_empty() {
                say(&format!(
                    "a ship left without the characters {stranded:?}. They are where it was"
                ));
            }
            universe.catch_up(clock.0, clock.1);
            (universe, Some(written))
        }
    };
    // The save can be from a time when the settings had another number.
    (universe.set_most_cells(settings.cells)).map_err(text)?;
    world.settle(nth, &mut universe);
    // A door or a script that leads to another area brings the players there while everybody else
    // plays on.
    universe.set_moves_players(true);
    universe.set_transition_rule(who_leaves(&universe));
    universe.set_portals_wait(true);

    let mut server = server_of(settings, world, &universe)?;
    // A player without a character comes as a new one.
    let kept = handoffs.kept_seats(&universe, &saved, &claim.guests);
    for (seat, key) in kept.map_err(text)? {
        server.reserve(seat, key, FOR_GOOD);
    }
    let ferry = Ferry::start(handoffs, &universe).map_err(text)?;
    let added = AddedInterest {
        by_sensors: settings.hide_unknown_ships,
        ..AddedInterest::default()
    };
    let host = UniverseHost::start(now(), &mut server, universe, world.cells(nth), added);
    // A character belongs to the player who made it, also while this player is away.
    let mut host = host.keeping_seats(true);
    let writer = Writer::new(Box::new(database), nth, &claim, written);
    let pace = Pace {
        most: u64::from(settings.save_every_s) * u64::from(rate.hz()),
        ..Pace::default()
    };
    host.save_with(now(), &mut server, Keeper::start(writer, pace));
    host.sail_with(ferry, others(&member.known().servers, nth));
    let homes = (0..).zip(&settings.universes);
    let homes = homes.map(|(nth, universe)| (nth, universe.address));
    host.set_homes(others(&homes.collect(), nth));
    host.remember_gone(now(), &mut server, &claim.gone);
    say(&format!(
        "the universe {nth} runs from tick {}, and players connect to {}",
        host.tick(),
        own.address
    ));

    let mut recorder = match settings.recordings {
        0 => None,
        keeps => {
            let (folder, ticks) = (
                replay::folder(settings, nth),
                RECORDS_S * u64::from(rate.hz()),
            );
            Some(Recorder::start(folder, ticks, keeps.into()).map_err(text)?)
        }
    };
    let mut next_look = NetTime(0);
    let mut refusals = Refusals::default();
    let ended = loop {
        let time = now();
        while let Some(datagram) = Transport::recv(&mut udp) {
            server.receive(time, datagram.from, &datagram.bytes);
        }
        let mut landed = host.turn(time, &mut server);
        let has_read = listener.hear(&mut landed, time, &mut host, &mut server);
        if let Some(recorder) = &mut recorder {
            if has_read {
                recorder.begin_again();
            }
            record(
                recorder,
                landed,
                time,
                (&mut host, &mut server),
                &mut listener,
            );
            while let Some(why) = recorder.poll_trouble() {
                say(&format!("a recording was not written: {why}"));
            }
        }
        send(&mut server, &mut udp, time);
        for event in std::iter::from_fn(|| server.poll_event()) {
            say_server(&event, &mut refusals, time, say);
        }
        for event in std::iter::from_fn(|| host.poll_event()) {
            say_host(&event, say);
            match event {
                HostEvent::Notice { seat, notice, .. } => server.tell_notice(seat, notice),
                HostEvent::NoModule { module, seats } => {
                    let why = format!("This server does not have the area {module}.");
                    for seat in seats {
                        server.notice(seat, &why);
                    }
                }
                HostEvent::Ship {
                    what: Passage::NoArea(why),
                    ..
                } => {
                    let text = no_area(&why);
                    for seat in why.crew {
                        server.notice(seat, &text);
                    }
                }
                _ => {}
            }
        }
        if host.is_over() {
            break Err("the universe stands still".to_string());
        }
        if stops.load(Ordering::Relaxed) {
            break Ok(());
        }
        if time >= next_look {
            next_look = time.plus(LOOKS_EVERY_US);
            let known = member.known();
            if known.is_ours == Some(false) {
                break Err("another process has the universe".to_string());
            }
            host.set_addresses(others(&known.servers, nth));
            if let Some(tick) = known.tick() {
                host.follow(time, tick);
            }
            member.note_tick(host.tick());
        }
        udp.wait(WAIT);
    };
    let mut last = Vec::new();
    if ended.is_ok() {
        last = host.save_now(now(), &mut server);
        for event in std::iter::from_fn(|| host.poll_event()) {
            say_host(&event, say);
        }
    }
    let (_, landed) = host.stop(now(), &mut server);
    last.extend(landed);
    if let Some(program) = &mut listener.program {
        program.end(&last);
    }
    if let Some(recorder) = &mut recorder {
        recorder.note(last);
    }
    server.shutdown(now());
    send(&mut server, &mut udp, now());
    say(&format!("the universe {nth} has stopped"));
    ended
}

/// The program of a project, if there is one.
struct Listener {
    program: Option<Box<dyn Program>>,
    /// The setting `hide_unknown_ships`.
    by_sensors: bool,
}

impl Listener {
    /// Tells the program what the host has finished. While it reads the universe, more ticks can
    /// end. They come behind the others in `landed`, and the program hears of them too. The
    /// answer is whether it has read the universe.
    fn hear(
        &mut self,
        landed: &mut Vec<Landed>,
        now: NetTime,
        host: &mut UniverseHost,
        server: &mut Server,
    ) -> bool {
        let Some(program) = &mut self.program else {
            return false;
        };
        let mut run = Running {
            host,
            server,
            now,
            by_sensors: self.by_sensors,
            landed: Vec::new(),
            has_read: false,
        };
        let mut heard = 0;
        while heard < landed.len() {
            program.after(&landed[heard..], &mut run);
            heard = landed.len();
            landed.append(&mut run.landed);
        }
        run.has_read
    }
}

/// Gives the recorder the ticks that the host has finished, and a copy of the universe when
/// the next recording begins. The host can finish more ticks before the copy, and `listener`
/// hears of them.
fn record(
    recorder: &mut Recorder,
    landed: Vec<Landed>,
    now: NetTime,
    (host, server): (&mut UniverseHost, &mut Server),
    listener: &mut Listener,
) {
    let tick = landed.last().map_or(host.tick(), |last| last.tick);
    recorder.note(landed);
    if recorder.wants(tick) {
        let (copy, mut landed) = host.with_universe(now, server, Universe::checkpoint);
        let before = landed.len();
        let has_read = listener.hear(&mut landed, now, host, server);
        // These ended after the copy was made.
        let later = landed.split_off(before);
        recorder.note(landed);
        if let Some(copy) = copy {
            recorder.begin(copy);
        }
        recorder.note(later);
        if has_read {
            recorder.begin_again();
        }
    }
}

fn text(why: impl ToString) -> String {
    why.to_string()
}

/// Opens the socket at `listen` for the players. The process that had the universe before can
/// still have it, for example when it stood still for some seconds. It ends when it notices that
/// it has lost the universe, and this process waits for that. There is no socket when this
/// process has to stop before.
fn opens(
    listen: SocketAddr,
    time: &Clock,
    seats: u8,
    stops: &AtomicBool,
    say: Say<'_>,
) -> Result<Option<Udp>, String> {
    let begun = Instant::now();
    let mut has_said = false;
    while !stops.load(Ordering::Relaxed) {
        let why = match Udp::bind_with(listen, Arc::clone(time), SocketConfig::host(seats)) {
            Ok(udp) => return Ok(Some(udp)),
            Err(why) => why,
        };
        if why.kind() != ErrorKind::AddrInUse || begun.elapsed() > FREES {
            return Err(format!("players cannot connect to {listen}: {why}"));
        }
        if !has_said {
            say(&format!(
                "another process still uses {listen}. This one waits for it"
            ));
            has_said = true;
        }
        std::thread::sleep(WAITS);
    }
    Ok(None)
}

/// The tick of the last save of the universe `nth`.
fn last_tick(database: &Files, nth: u16) -> u64 {
    let saved = database.look(nth, None).ok();
    let head = saved.and_then(|saved| keeper::load(&saved).ok().flatten());
    head.map_or(0, |(head, _)| head.tick)
}

/// Waits until the directory gives this process the universe. The answer is false when the
/// process has to stop before.
fn waits_for_universe(member: &Member, stops: &AtomicBool, say: Say<'_>) -> bool {
    let mut said = String::new();
    while !stops.load(Ordering::Relaxed) {
        let known = member.known();
        let what = match (known.is_ours, known.trouble) {
            (Some(true), _) => return true,
            (_, Some(why)) => format!("the directory does not answer: {why}"),
            (Some(false), None) => {
                "another process has the universe. This one waits until it stops".to_string()
            }
            (None, None) => String::new(),
        };
        if what != said && !what.is_empty() {
            say(&what);
        }
        said = what;
        std::thread::sleep(WAITS);
    }
    false
}

fn others(servers: &BTreeMap<u16, SocketAddr>, own: u16) -> BTreeMap<u16, SocketAddr> {
    let others = servers.iter().filter(|(nth, _)| **nth != own);
    others.map(|(nth, address)| (*nth, *address)).collect()
}

fn server_of(
    settings: &Settings,
    world: &dyn World,
    universe: &Universe,
) -> Result<Server, String> {
    let mut secret = [0; 32];
    getrandom::fill(&mut secret).map_err(text)?;
    let first = universe.cell(universe.primary_cell());
    let first = first.ok_or("the first cell of the universe does not run")?;
    // A server with more than 4 players sends every fourth tick, and it does not wait for
    // the slowest fifth of them.
    let rules = first.sim().level().session_rules();
    let seats = (settings.seats).min(rules.most_seats(settings.seats));
    let is_crowd = seats > 4;
    let config = ServerConfig {
        seats,
        rate: TickRate::default(),
        every: if is_crowd { 4 } else { 2 },
        link: net::link::Config::default(),
        load_wait_us: LOAD_WAIT_US,
        secret,
        join_key: settings.password.as_deref().map(JoinKey::new),
        credentials: Credentials {
            build: settings.build.clone(),
            rules_edition: world.rules().handshake_edition(),
            combat_modes: first.sim().level().combat_modes().mode_versions(),
            sync_capable: false,
            games: world.mods().into_iter().collect(),
            name: "server".to_string(),
            reconnect: None,
            client_mods: ClientModsSummary::default(),
            target: PeerTarget::current(),
        },
        stances: Vec::new(),
        collision: 1,
        quorum_percent: if is_crowd { 80 } else { 100 },
    };
    let level = LevelRequest::Stage(first.sim().level().id());
    // The players need no Jedi Academy.
    let mut server = Server::new(config, level).with_ja_assets(false);
    if settings.player_kb_s > 0 {
        let most = u64::from(settings.player_kb_s) * 1_000;
        for seat in 0..seats {
            server.set_highest_rate(Seat(seat), Some(most));
        }
    }
    // The world runs on nobody's computer, so nobody is the host who could pause it. Without a
    // project the players do not know each other, and one of them could stop the game for all.
    let has_project = first.sim().level().mods().is_some();
    server.set_pause_rule(match rules.pause {
        PauseRule::Anyone if has_project => PauseRule::Anyone,
        _ => PauseRule::Nobody,
    });
    server.refuse_waits();
    server.without_host();
    Ok(server)
}

fn send(server: &mut Server, udp: &mut Udp, now: NetTime) {
    while let Some(job) = server.poll_encode_job(now) {
        server.finish_encode(now, job.run());
    }
    while let Some((to, bytes)) = server.poll_transmit(now) {
        Transport::send(udp, to, &bytes);
    }
}

/// The last refusal that was said. A game that tries again and again is refused many times in a
/// second, and the same line would fill the whole log.
#[derive(Default)]
struct Refusals {
    said: String,
    at: NetTime,
}

impl Refusals {
    fn say(&mut self, now: NetTime, what: String, say: Say<'_>) {
        if what != self.said || now.since(self.at) >= SAYS_AGAIN_US {
            say(&what);
            (self.said, self.at) = (what, now);
        }
    }
}

fn say_server(event: &ServerEvent, refusals: &mut Refusals, now: NetTime, say: Say<'_>) {
    match event {
        ServerEvent::Joined { seat, name, .. } => {
            say(&format!(
                "the player {name:?} joined in the seat {}",
                seat.0
            ));
        }
        ServerEvent::Left { seat, why, .. } => {
            say(&format!("the player in the seat {} left: {why}", seat.0));
        }
        ServerEvent::Refused { refusal, .. } => {
            refusals.say(now, format!("a player was refused: {refusal}"), say);
        }
        _ => {}
    }
}

/// Whom a door or a script that leads to another area brings there. A project says it with
/// `[session] new_module`. The players of a server do not know each other, so nobody ever takes
/// all of them along. Only the caller's group goes then.
fn who_leaves(universe: &Universe) -> TransitionRule {
    let first = universe.cell(universe.primary_cell());
    let rule = first.map(|cell| cell.sim().level().session_rules().new_module);
    match rule {
        Some(TransitionRule::CallersCell) => TransitionRule::CallersCell,
        _ => TransitionRule::CallersGroup,
    }
}

/// Why a ship does not go to another star system, for the players on board.
fn no_area(why: &NoArea) -> String {
    let module = &why.module;
    match why.is_taken {
        true => format!(
            "The ship stays here. Another ship with the same rooms (area {module}) is already in the part of the galaxy where you want to go."
        ),
        false => format!(
            "The ship stays here. The server for that star system does not have the area {module}, which is inside of this ship."
        ),
    }
}

fn say_host(event: &HostEvent, say: Say<'_>) {
    match event {
        HostEvent::Failed { cell, error } => say(&format!("cell {}: {error}", cell.0)),
        HostEvent::Kept(Kept::Failed { why, .. }) => {
            say(&format!("the universe was not saved: {why}"));
        }
        HostEvent::Kept(Kept::Superseded) => say("another process has the universe now"),
        HostEvent::Ship { ship, what } => say(&format!("the ship {}: {what:?}", ship.0)),
        HostEvent::NoStore { error } => {
            say(&format!("the folder with the ships does not work: {error}"));
        }
        HostEvent::NoModule { module, .. } => {
            say(&format!(
                "the area {module} does not load, so nobody goes there"
            ));
        }
        HostEvent::SeatOpened { seat } => say(&format!(
            "all seats are taken, so the next new player gets the seat {} and its character",
            seat.0
        )),
        _ => {}
    }
}
