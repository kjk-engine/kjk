//! A player with the game's own client, in virtual time.
//!
//! The client gets levels as the game would load them: some time after it
//! asked. It draws 125 frames in a second. What it rebuilds is compared with
//! the host's worlds (`Compared`).

use std::collections::BTreeMap;

use collision::UNIT;
use net::handshake::Refusal;
use net::netem::{Conditions, Shaper};
use net::probes::worked_us;
use net::session::client::cells::{CellView, Stage};
use net::session::client::{MAX_CATCH_UP, REBASE_EVERY_US, RebaseOn};
use net::session::probes::credentials;
use net::session::{Cause, Client, ClientConfig, ClientEvent, LevelRequest};
use net::{NetTime, Peer};
use sim::module::ObjectData;
use sim::{CellId, Command, Instances, Level, SimId, SimWorld, Snapshot};

use super::compared::{Compared, World};
use super::corrections::Corrections;
use super::craft;
use super::drawn::Drawn;
use super::rig::{FRAME_US, begins, steer};

/// The host, for every client.
const HOST: Peer = Peer::Local(0);

/// The link of a player in both directions.
pub struct Line {
    pub peer: Peer,
    up: Shaper,
    down: Shaper,
    /// The link lets nothing through.
    pub cut: bool,
}

impl Line {
    pub fn new(number: u32, link: Conditions) -> Line {
        let stream = u64::from(number) * 2;
        Line {
            peer: Peer::Local(number),
            up: Shaper::new(link, stream),
            down: Shaper::new(link, stream + 1),
            cut: false,
        }
    }

    pub fn send_up(&mut self, now: NetTime, bytes: &[u8]) {
        if !self.cut {
            self.up.send(now, self.peer, bytes);
        }
    }

    pub fn send_down(&mut self, now: NetTime, bytes: &[u8]) {
        if !self.cut {
            self.down.send(now, self.peer, bytes);
        }
    }

    /// The packets that reach the host now.
    pub fn at_host(&mut self, now: NetTime) -> Vec<Vec<u8>> {
        arrived(&mut self.up, now, self.cut)
    }

    /// The packets that reach the player now.
    pub fn at_player(&mut self, now: NetTime) -> Vec<Vec<u8>> {
        arrived(&mut self.down, now, self.cut)
    }
}

fn arrived(way: &mut Shaper, now: NetTime, cut: bool) -> Vec<Vec<u8>> {
    let packets = std::iter::from_fn(|| way.pop_due(now));
    packets
        .filter(|_| !cut)
        .map(|packet| packet.bytes)
        .collect()
}

/// A level that the player's disk reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Load {
    Until(NetTime),
    Done,
}

/// What a player's client had after a frame.
#[derive(Debug, Clone, Copy)]
pub struct Frame {
    /// The tick of the host's newest snapshot.
    pub host: u64,
    /// The newest tick that the client made a command for, and the command of
    /// the ticks that the frame added.
    pub ahead: u64,
    pub command: Command,
}

/// The commands that the player's client made, by tick. When its clock jumps, it
/// makes commands only for the last `MAX_CATCH_UP` ticks of the jump.
pub fn commands_of(log: &[Frame]) -> BTreeMap<u64, Command> {
    let pairs = log.windows(2);
    let made = pairs.flat_map(|pair| {
        let [before, now] = [pair[0].ahead, pair[1].ahead];
        let ticks = before.max(now.saturating_sub(MAX_CATCH_UP)) + 1..=now;
        ticks.map(|tick| (tick, pair[1].command))
    });
    made.collect()
}

/// A player with the game's client.
pub struct Player {
    pub client: Client,
    pub line: Line,
    /// Where the character goes to, in sim units along x from the beginning of
    /// the first cell. None: it stands.
    pub goal: Option<f32>,
    /// What the player does besides walking.
    pub held: Command,
    pub seen: Compared,
    pub drawn: Drawn,
    pub corrections: Corrections,
    /// The player flies a craft with its view, and its character stands.
    pub flies: bool,
    /// The keys and the mouse of the player, if a check steers the character itself.
    pub steers: Option<Command>,
    /// What the client had after each frame, if a session needs it.
    pub log: Option<Vec<Frame>>,
    pub levels: BTreeMap<CellId, Level>,
    /// Creatures, and what the client has to know of them wherever they are.
    pub known: Vec<(SimId, ObjectData)>,
    /// In how many snapshots of each cell the client had them.
    pub found: BTreeMap<(CellId, SimId), u32>,
    /// How long the player's disk needs for the level of a cell.
    pub load_us: u64,
    /// The player has no level for this cell.
    pub lacks: Option<CellId>,
    loads: BTreeMap<CellId, Load>,
    /// The first cell of the module that the host installs.
    pub installs: Option<CellId>,
    pub events: Vec<(NetTime, ClientEvent)>,
    pub ended: Option<Refusal>,
    frame_at: NetTime,
    on_threads: bool,
    /// How long the client's calls worked since its last frame, in microseconds
    /// (`worked_us`).
    busy_us: f64,
    /// The same for each frame.
    pub frames_us: Vec<f64>,
}

impl Player {
    pub fn connect(
        now: NetTime,
        number: u32,
        link: Conditions,
        levels: BTreeMap<CellId, Level>,
        config: ClientConfig,
    ) -> Player {
        let on_threads = config.rebase_on == RebaseOn::Thread;
        let client = Client::connect(credentials("player"), HOST, number.into(), now, config);
        Player {
            on_threads,
            client: client.expect("a probe's handshake"),
            line: Line::new(number, link),
            goal: None,
            held: Command::default(),
            seen: Compared::new(1),
            drawn: Drawn::default(),
            corrections: Corrections::default(),
            flies: false,
            steers: None,
            log: None,
            levels,
            known: Vec::new(),
            found: BTreeMap::new(),
            load_us: 0,
            lacks: None,
            loads: BTreeMap::new(),
            installs: None,
            events: Vec::new(),
            ended: None,
            frame_at: now,
            busy_us: 0.0,
            frames_us: Vec::new(),
        }
    }

    /// The configuration of the game's client. The commands do not follow from
    /// the host's packets alone, so a session is another one in each run.
    pub fn on_threads() -> ClientConfig {
        ClientConfig {
            rebase_on: RebaseOn::Thread,
            ..Player::config()
        }
    }

    /// The configuration of the game's client, but everything happens in the
    /// call that causes it, so a session is the same in each run.
    pub fn config() -> ClientConfig {
        ClientConfig {
            audit: true,
            rebase_on: RebaseOn::Caller,
            rebase_every_us: REBASE_EVERY_US,
            ..ClientConfig::default()
        }
    }

    /// One turn of the player's loop.
    pub fn turn(&mut self, now: NetTime, past: &BTreeMap<CellId, World>) {
        for bytes in self.line.at_player(now) {
            self.timed(|client| client.receive(now, HOST, &bytes));
        }
        self.load(now);
        if now >= self.frame_at {
            self.frame_at = now.plus(FRAME_US);
            let seat = self.client.seat();
            let mut command = if self.flies {
                craft::stick(now.0 / FRAME_US)
            } else {
                steer(seat, self.goal, self.place(), self.held)
            };
            // A grab turns the character's view, and the game's camera follows.
            let body = self.client.predicted().zip(seat);
            let body = body.and_then(|(world, seat)| world.body(seat)?.player.as_ref());
            if let Some(steers) = self.steers {
                command = steers;
            } else if let Some(body) = body.filter(|_| !self.flies) {
                let offset = body.view_offset.into_iter();
                for (angle, offset) in command.angles.iter_mut().zip(offset) {
                    *angle = angle.wrapping_sub(offset);
                }
            }
            // A session runs faster than the threads would in the game. Every
            // second frame finds them at whatever they do then.
            if self.on_threads && (now.0 / FRAME_US).is_multiple_of(2) {
                self.client.wait_for_threads(now);
            }
            let begun = worked_us();
            let frame = self.client.frame(now, command);
            self.busy_us += worked_us() - begun;
            if let Some((frame, seat)) = frame.zip(seat) {
                self.drawn.look(&frame, past);
                self.drawn.look_at_doorways(&frame);
                self.drawn.look_at_own(&frame, past, seat);
                self.corrections.look(&mut self.client, past);
                let host = self.client.authority().map(|newest| newest.tick);
                let ahead = self.client.next_tick().map(|next| next - 1);
                if let Some((log, (host, ahead))) = self.log.as_mut().zip(host.zip(ahead)) {
                    log.push(Frame {
                        host,
                        ahead,
                        command,
                    });
                }
            }
            self.timed(|client| drop(client.take_snapshots()));
            self.frames_us.push(std::mem::take(&mut self.busy_us));
        }
        self.compare(past);
        while let Some((_, bytes)) = self.timed(|client| client.poll_transmit(now)) {
            self.line.send_up(now, &bytes);
        }
    }

    /// Calls the client, and adds the time that it took to that of the frame.
    fn timed<R>(&mut self, call: impl FnOnce(&mut Client) -> R) -> R {
        let begun = worked_us();
        let result = call(&mut self.client);
        self.busy_us += worked_us() - begun;
        result
    }

    /// Hands over the levels that the client asked for.
    fn load(&mut self, now: NetTime) {
        while let Some(event) = self.client.poll_event() {
            match &event {
                ClientEvent::NeedLevel(request) => {
                    let level = self.levels.values().find(|level| is_for(request, level));
                    self.client.provide_level(now, or_why(level));
                }
                ClientEvent::NeedCell { cell, .. } => {
                    let until = Load::Until(now.plus(self.load_us));
                    self.loads.entry(*cell).or_insert(until);
                }
                ClientEvent::CellLeft { cell } => {
                    self.loads.remove(cell);
                }
                ClientEvent::Ended(why) => self.ended = Some(why.clone()),
                _ => {}
            }
            self.events.push((now, event));
        }
        if self.client.awaits_level()
            && let Some(cell) = self.installs.take()
        {
            let level = self.levels[&cell].clone();
            self.client.provide_level(now, Ok(level));
        }
        for (cell, load) in &mut self.loads {
            if matches!(load, Load::Until(until) if *until <= now) {
                *load = Load::Done;
                let level = (self.levels.get(cell)).filter(|_| self.lacks != Some(*cell));
                self.client.provide_cell(now, *cell, or_why(level));
            }
        }
        // The game loads a cell again after its character left it, so it needs
        // the place of the first one too.
        let mut cells = self.client.cells().into_iter();
        if cells.any(|view| !self.loads.contains_key(&view.cell)) {
            self.seen.fault("a cell whose place the host did not name");
        }
    }

    fn compare(&mut self, past: &BTreeMap<CellId, World>) {
        for made in self.client.take_cell_audit() {
            let rebuilt = self.client.cell_snapshot(made.cell, made.tick);
            (self.seen).look(self.client.seat(), made.cell, rebuilt, past, None);
            if let Some((rebuilt, seat)) = rebuilt.zip(self.client.seat()) {
                self.corrections.look_around(rebuilt, seat);
            }
            if let Some(rebuilt) = rebuilt.filter(|_| !self.known.is_empty()) {
                let level = &self.levels[&made.cell];
                match right_facts(level, &rebuilt.snapshot, &self.known) {
                    Ok(here) => {
                        for id in here {
                            *self.found.entry((made.cell, id)).or_default() += 1;
                        }
                    }
                    Err(why) => self.seen.fault(&why),
                }
            }
        }
        self.seen.compared += self.client.take_audit().len() as u32;
    }

    /// Where the player sees its character in the first cell's units along x
    /// and y.
    pub fn place(&self) -> Option<[f32; 2]> {
        let body = self.client.predicted()?.body(self.client.seat()?)?;
        let begins = begins(self.client.home_cell().unwrap_or(CellId::ROOT));
        let at = body.position;
        Some([begins + at[0] / UNIT, at[1] / UNIT])
    }

    /// The client's record of `cell`.
    pub fn cell(&self, cell: CellId) -> Option<CellView> {
        let mut cells = self.client.cells().into_iter();
        cells.find(|view| view.cell == cell)
    }

    pub fn is_ready(&self, cell: CellId) -> bool {
        self.cell(cell)
            .is_some_and(|view| view.stage == Stage::Ready)
    }

    /// How often something of this kind happened.
    pub fn count(&self, is_it: impl Fn(&ClientEvent) -> bool) -> usize {
        self.events.iter().filter(|(_, event)| is_it(event)).count()
    }

    /// What was wrong for this player, in words.
    pub fn faults(&self) -> Vec<String> {
        let stats = self.client.stats();
        let counts = [
            ("a snapshot with another check", stats.check_failures),
            ("a malformed message", stats.malformed),
            ("a rewind that failed", stats.rewinds_failed),
        ];
        let counts = counts.map(|(what, times)| (what.to_string(), times));
        let seen = self.seen.faults.iter();
        let seen = seen.map(|(what, times)| (what.clone(), u64::from(*times)));
        let drawn = self.drawn.faults.iter();
        let drawn = drawn.map(|(what, times)| ((*what).to_string(), u64::from(*times)));
        let mut found: Vec<String> = (counts.into_iter().chain(seen).chain(drawn))
            .filter(|(_, times)| *times > 0)
            .map(|(what, times)| format!("{what} ({times} times)"))
            .collect();
        found.extend(self.ended.iter().map(|why| format!("it ended: {why:?}")));
        found
    }

    /// How often the prediction differed from the host, by cause.
    pub fn mismatches(&self) -> String {
        let stats = self.client.stats();
        let causes = Cause::ALL.iter().zip(stats.by_cause);
        let causes: Vec<String> = causes
            .filter(|(_, times)| *times > 0)
            .map(|(cause, times)| format!("{times} {}", cause.name()))
            .collect();
        format!("{} of {} {causes:?}", stats.mismatches, stats.compared)
    }
}

/// Builds a world from `snapshot` as the game does, and compares what it knows
/// of its creatures with `known`. Returns those of them that are in it.
fn right_facts(
    level: &Level,
    snapshot: &Snapshot,
    known: &[(SimId, ObjectData)],
) -> Result<Vec<SimId>, String> {
    let mut world = SimWorld::from_snapshot(snapshot, level.clone())
        .map_err(|why| format!("no world from a snapshot: {why}"))?;
    let made = world.snapshot();
    let table = Instances::in_snapshot(level, &made);
    let here = known.iter().filter_map(|(id, known)| {
        let entity = made.get(*id)?;
        let facts = table.of_entity(entity);
        let is_known = facts.is_some_and(|facts| {
            let of = |facts: &ObjectData| (facts.name.clone(), facts.body, facts.faction);
            of(facts) == of(known)
        });
        Some(match is_known {
            true => Ok(*id),
            false => Err(format!("other facts of {}", known.name)),
        })
    });
    here.collect()
}

/// Whether the host asks for `level`.
fn is_for(request: &LevelRequest, level: &Level) -> bool {
    match request {
        LevelRequest::Stage(id) => id.check(level).is_ok(),
        LevelRequest::Module(announcement) => announcement.check_all(level).is_empty(),
    }
}

fn or_why(level: Option<&Level>) -> Result<Level, String> {
    level.cloned().ok_or_else(|| "no such level".into())
}
