//! A client that lies to the host. The game's rules are the host's, and nothing
//! that a client sends may crash the host, make it slow, or give the player what
//! the rules refuse.
//!
//! A hostile player is a plain client with a `Liar` beside it. The plain client
//! is honest, so it rebuilds everything that the host sends to the player. The
//! liar adds what an honest client never sends ([`TRICKS`]).

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use net::NetTime;
use net::codec::Check;
use net::probes::mutate;
use net::session::cells_client::{CellClient, ClientCell};
use net::session::cells_msg::{
    ActionRefusal, CellAction, CellCommands, CellConfirm, CellLoaded, admit_without_cell,
};
use net::session::msg::{CommandRun, Message};
use net::session::server::SEAT_BUFFER;
use net::wire::frame;
use sim::action::{Action, HostOrder};
use sim::brought::Brought;
use sim::inventory::{Item, ItemFacts};
use sim::probe::character::character;
use sim::wire::DecodeError;
use sim::{CellId, Command, SimId, SimRng, WorldConfig};

/// It lies in one of so many turns of the session, which are 2 ms apart.
const LIES_EVERY: u32 = 4;
/// It repeats and delays what it sent by at most so long.
const LATEST_US: u32 = 10_000_000;
/// How many of its last packets, and of its last messages, it remembers.
const KEPT: usize = 64;
/// The first byte of every action (`Action::to_bytes`) is under this. Some of the numbers under it
/// are no action.
const KINDS: u32 = 122;
/// An action that it makes up has at most so many bytes. The long ones ([`long_actions`]) have
/// more.
const LONGEST: usize = 1_024;
/// How many items the character has that it brings along, and how many bytes the row has that it
/// writes for a mod.
const ITEMS: usize = 40;
const ROW_BYTES: usize = 3_000;

/// What the liar may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lies {
    All,
    /// Only what the host has to refuse. The world must then be the same as
    /// without the lies.
    Refused,
}

pub struct Liar {
    rng: SimRng,
    lies: Lies,
    /// The newest packets of its client.
    packets: VecDeque<Vec<u8>>,
    /// The newest messages that it sent.
    messages: VecDeque<Vec<u8>>,
    /// The packets and the messages that go later.
    late_packets: Vec<(NetTime, Vec<u8>)>,
    late_messages: Vec<(NetTime, Vec<u8>)>,
    /// How often it did each trick.
    pub did: BTreeMap<&'static str, u32>,
    /// The first byte of each action that it sent, which says what it is.
    pub actions: BTreeSet<u8>,
    /// How many bytes the longest of them had.
    pub longest: usize,
    /// What `long_actions` makes, as bytes.
    long: Vec<Vec<u8>>,
}

/// What it has to do with in one turn.
struct Turn<'a> {
    now: NetTime,
    /// The tick that an honest client makes its next command for.
    tick: u64,
    client: &'a mut CellClient,
    packets: Vec<Vec<u8>>,
}

/// One kind of lie: its name, how often it is chosen, whether the host has to
/// refuse it, and what sends it.
type Trick = (&'static str, u32, bool, fn(&mut Liar, &mut Turn<'_>));

const TRICKS: &[Trick] = &[
    ("random packets", 100, true, Liar::random_packet),
    ("changed packets", 100, false, Liar::changed_packet),
    ("old packets", 100, true, Liar::old_packet),
    ("old messages", 100, true, Liar::old_message),
    ("reports of loaded cells", 150, true, Liar::loaded),
    ("actions of the host", 150, true, Liar::refused_action),
    ("actions", 100, false, Liar::action),
    ("300 actions at once", 2, false, Liar::many_actions),
    ("confirmations", 100, true, Liar::confirmation),
    ("impossible commands", 50, false, Liar::commands),
    (
        "commands for later ticks",
        50,
        true,
        Liar::commands_far_ahead,
    ),
    ("requests for keyframes", 200, true, Liar::keyframes),
    ("bytes that are no message", 1, false, Liar::noise),
];

impl Liar {
    pub const TRICKS: usize = TRICKS.len();

    pub fn new(seed: u64, lies: Lies) -> Liar {
        Liar {
            rng: SimRng::new(seed, 0x6c69_6172),
            lies,
            packets: VecDeque::new(),
            messages: VecDeque::new(),
            late_packets: Vec::new(),
            late_messages: Vec::new(),
            did: BTreeMap::new(),
            actions: BTreeSet::new(),
            longest: 0,
            long: long_actions().iter().map(Action::to_bytes).collect(),
        }
    }

    /// The packets of this turn. `tick` is the one that an honest client makes
    /// its next command for.
    pub fn packets(&mut self, now: NetTime, tick: u64, client: &mut CellClient) -> Vec<Vec<u8>> {
        let mut turn = Turn {
            now,
            tick,
            client,
            packets: due(&mut self.late_packets, now),
        };
        for message in due(&mut self.late_messages, now) {
            turn.client.offer_bytes(&message);
        }
        // The packets of the plain client go first. A lie in the same packet
        // could hide the client's own commands.
        let holds_back = turn.client.switched && self.lies == Lies::All;
        while let Some(bytes) = turn.client.poll_transmit(now) {
            keep(&mut self.packets, bytes.clone());
            if holds_back && self.rng.below(100) == 0 {
                self.later(now, bytes);
            } else {
                turn.packets.push(bytes);
            }
        }
        if turn.client.switched && self.rng.below(LIES_EVERY) == 0 {
            let (name, .., lie) = self.choose();
            *self.did.entry(name).or_default() += 1;
            lie(self, &mut turn);
            let lies = std::iter::from_fn(|| turn.client.poll_transmit(now));
            turn.packets.extend(lies);
        }
        turn.packets
    }

    fn choose(&mut self) -> &'static Trick {
        let may = |trick: &&Trick| self.lies == Lies::All || trick.2;
        let all: u32 = TRICKS.iter().filter(may).map(|trick| trick.1).sum();
        let mut at = self.rng.below(all);
        let mut tricks = TRICKS.iter().filter(may);
        let chosen = tricks.find(|trick| {
            let is_it = at < trick.1;
            at = at.saturating_sub(trick.1);
            is_it
        });
        chosen.expect("the number is under the sum")
    }

    fn later(&mut self, now: NetTime, packet: Vec<u8>) {
        let at = now.plus(self.rng.below(LATEST_US).into());
        self.late_packets.push((at, packet));
    }

    fn send(&mut self, turn: &mut Turn<'_>, message: &Message<'_>) {
        let bytes = message.to_bytes();
        turn.client.offer_bytes(&bytes);
        keep(&mut self.messages, bytes);
    }

    fn send_action(&mut self, turn: &mut Turn<'_>, message: &Message<'_>) {
        if let Message::Action(action) | Message::CellAction(CellAction { action, .. }) = message {
            let bytes = action.to_bytes();
            self.actions.extend(bytes.first());
            self.longest = self.longest.max(bytes.len());
        }
        self.send(turn, message);
    }

    // -----------------------------------------------------------------
    // The tricks.

    fn random_packet(&mut self, turn: &mut Turn<'_>) {
        turn.packets.push(self.any_bytes(1_200));
    }

    fn changed_packet(&mut self, turn: &mut Turn<'_>) {
        let mut bytes = Vec::new();
        if !self.packets.is_empty() {
            mutate(&mut self.rng, self.packets.make_contiguous(), &mut bytes);
        }
        turn.packets.push(bytes);
    }

    fn old_packet(&mut self, turn: &mut Turn<'_>) {
        if let Some(bytes) = any_of(&mut self.rng, self.packets.iter()) {
            let bytes = bytes.clone();
            self.later(turn.now, bytes);
        }
    }

    /// Sends a message again up to 10 seconds later. The cell can have left the
    /// player's set by then, or have come back.
    fn old_message(&mut self, turn: &mut Turn<'_>) {
        let right = turn.client.cells.cells.iter().filter_map(right_report);
        for report in right.filter(|report| turn.client.loads.sends(report.cell)) {
            keep(&mut self.messages, Message::CellLoaded(report).to_bytes());
        }
        if let Some(bytes) = any_of(&mut self.rng, self.messages.iter()) {
            let at = turn.now.plus(self.rng.below(LATEST_US).into());
            self.late_messages.push((at, bytes.clone()));
        }
    }

    /// Says that a cell is loaded that the client does not have, or has with
    /// another tick, epoch or check.
    fn loaded(&mut self, turn: &mut Turn<'_>) {
        let (cell, epoch) = self.any_stay();
        let mut report = CellLoaded {
            cell,
            epoch,
            tick: self.near(turn.tick),
            check: Check(std::array::from_fn(|_| self.rng.next_u32() as u8)),
        };
        let cells = turn.client.cells.cells.iter();
        let own = any_of(&mut self.rng, cells).and_then(right_report);
        if let Some(right) = own {
            match self.rng.below(4) {
                0 => report = CellLoaded { epoch, ..right },
                1 => report.check = right.check,
                2 => report = CellLoaded { cell, ..right },
                _ => {}
            }
            if report == right {
                report.check.0[0] ^= 1;
            }
        }
        self.send(turn, &Message::CellLoaded(report));
    }

    /// Orders what only the host may order, what the message is not for, or
    /// something in a cell that nobody has.
    fn refused_action(&mut self, turn: &mut Turn<'_>) {
        let action = self.any_action();
        if self.rng.below(2) == 0 && admit_without_cell(&action, true).is_err() {
            return self.send_action(turn, &Message::Action(action));
        }
        let (mut cell, epoch) = self.any_stay();
        if is_of_one_cell(&action) {
            cell = CellId(5 + self.rng.below(100));
        }
        let object = (self.rng.below(4) == 0).then(|| SimId(self.rng.below(100)));
        let asked = CellAction {
            cell,
            epoch,
            object,
            action,
        };
        self.send_action(turn, &Message::CellAction(asked));
    }

    /// Asks for anything in a cell that the client has, or in the universe.
    fn action(&mut self, turn: &mut Turn<'_>) {
        let action = self.any_action();
        if !is_of_one_cell(&action) {
            return self.send_action(turn, &Message::Action(action));
        }
        let cells = turn.client.cells.cells.iter();
        let Some((cell, there)) = any_of(&mut self.rng, cells) else {
            return;
        };
        let newest = there.ring.newest().map(|made| &*made.snapshot);
        let mut asked = CellAction::new(*cell, there.ring.epoch(), action, newest);
        if self.rng.below(4) == 0 {
            asked.object = Some(SimId(self.rng.below(100)));
        }
        self.send_action(turn, &Message::CellAction(asked));
    }

    fn many_actions(&mut self, turn: &mut Turn<'_>) {
        for _ in 0..300 {
            self.action(turn);
        }
    }

    /// Confirms ticks and crossings that the client does not have.
    fn confirmation(&mut self, turn: &mut Turn<'_>) {
        let confirms = (0..self.rng.below(5)).map(|_| {
            let (cell, epoch) = self.any_stay();
            CellConfirm {
                cell,
                epoch,
                tick: Some(self.near(turn.tick)),
                mask: self.rng.next_u32() as u8,
            }
        });
        let confirms = confirms.collect();
        self.send_commands(turn, confirms, CommandRun::default());
    }

    /// Has values that no player's hands make, for the next ticks.
    fn commands(&mut self, turn: &mut Turn<'_>) {
        let from = (turn.tick + u64::from(self.rng.below(60))).saturating_sub(20);
        let mut run = CommandRun::default();
        for tick in from..=from + u64::from(self.rng.below(12)) {
            run.push(tick, self.any_command(), self.rng.next_u32() as u16);
        }
        self.send_commands(turn, Vec::new(), run);
    }

    fn commands_far_ahead(&mut self, turn: &mut Turn<'_>) {
        let next = turn.tick + SEAT_BUFFER as u64;
        let tick = match self.rng.below(4) {
            0 => u64::MAX,
            1 => next + u64::from(self.rng.next_u32()),
            _ => next + u64::from(self.rng.below(200)),
        };
        let mut run = CommandRun::default();
        run.push(tick, self.any_command(), 0);
        self.send_commands(turn, Vec::new(), run);
    }

    /// Says that the client has no snapshot of any cell.
    fn keyframes(&mut self, turn: &mut Turn<'_>) {
        let cells = turn.client.cells.cells.iter();
        let nothing = cells.map(|(cell, there)| CellConfirm {
            cell: *cell,
            epoch: there.ring.epoch(),
            tick: None,
            mask: 0,
        });
        let nothing = nothing.collect();
        self.send_commands(turn, nothing, CommandRun::default());
        if self.rng.below(4) == 0 {
            self.send(turn, &Message::Resync);
        }
    }

    /// The host may end the connection for this.
    fn noise(&mut self, turn: &mut Turn<'_>) {
        let bytes = self.any_bytes(300);
        match self.rng.below(3) {
            0 => drop(turn.client.offer_bytes(&bytes)),
            1 => turn.client.send_frame(frame::CELL_COMMANDS, &bytes),
            _ => turn.client.send_frame(self.rng.below(10) as u8, &bytes),
        }
    }

    fn send_commands(&mut self, turn: &mut Turn<'_>, confirms: Vec<CellConfirm>, run: CommandRun) {
        let commands = CellCommands {
            crossings: self.rng.next_u32().into(),
            confirms,
            cell: self.any_stay().0,
            run,
        };
        let mut bytes = Vec::new();
        commands.put(&mut bytes);
        turn.client.send_frame(frame::CELL_COMMANDS, &bytes);
    }

    // -----------------------------------------------------------------
    // Random values.

    /// A tick near `tick`, or one that is far away.
    fn near(&mut self, tick: u64) -> u64 {
        match self.rng.below(8) {
            0 => self.rng.next_u32().into(),
            _ => (tick + u64::from(self.rng.below(400))).saturating_sub(300),
        }
    }

    /// A cell and an epoch that a client can have, or not. Epoch 0 is no epoch,
    /// so a message with it cannot be read.
    fn any_stay(&mut self) -> (CellId, u16) {
        let cell = match self.rng.below(8) {
            0 => self.rng.next_u32(),
            near => near % 5,
        };
        (CellId(cell), 1 + self.rng.below(5) as u16)
    }

    fn any_bytes(&mut self, most: u32) -> Vec<u8> {
        let count = self.rng.below(most);
        (0..count).map(|_| self.rng.next_u32() as u8).collect()
    }

    /// An action of any kind. Most of its numbers are small, as those of real
    /// things are.
    fn any_action(&mut self) -> Action {
        loop {
            let action = match self.rng.below(16) {
                0 => self.long_action(),
                _ => self.short_action(),
            };
            if let Some(action) = action {
                return action;
            }
        }
    }

    /// An action whose bytes it makes up. None: no program writes such bytes.
    fn short_action(&mut self) -> Option<Action> {
        let mut bytes = vec![self.rng.below(KINDS) as u8];
        loop {
            match Action::from_bytes(&bytes) {
                Ok(action) => return Some(action),
                Err(DecodeError::Truncated { needed, .. }) if needed <= LONGEST => {
                    while bytes.len() < needed {
                        bytes.push(match self.rng.below(8) {
                            0 => self.rng.next_u32() as u8,
                            1..=3 => self.rng.below(24) as u8,
                            _ => 0,
                        });
                    }
                }
                Err(_) => return None,
            }
        }
    }

    /// One of the long actions with up to 4 other bytes. None: nobody can read it any more.
    fn long_action(&mut self) -> Option<Action> {
        let mut bytes = any_of(&mut self.rng, self.long.iter())?.clone();
        for _ in 0..self.rng.below(5) {
            let at = self.rng.below(bytes.len() as u32) as usize;
            bytes[at] = self.rng.next_u32() as u8;
        }
        Action::from_bytes(&bytes).ok()
    }

    fn any_command(&mut self) -> Command {
        let mut number = || self.rng.next_u32();
        Command {
            angles: [number() as i16, number() as i16, number() as i16],
            forward: number() as i8,
            right: number() as i8,
            up: number() as i8,
            buttons: number() as u16,
            weapon: number() as u8,
            force: number() as u16 % 256,
            reply: number() as u8,
            aim: [number() as i8, number() as i8, number() as i8],
            holds: number() as u16,
            extra: number().into(),
            vehicle_axes: sim::VehicleAxes(number()),
        }
    }
}

/// Actions that random bytes almost never are: a character that a guest brings along, and what
/// only the program of a server may order.
fn long_actions() -> Vec<Action> {
    let made = character("Mira");
    let names: Vec<String> = (0..ITEMS).map(|nth| format!("item_{nth:02}")).collect();
    let item = |template: &String| Item {
        template: template.clone(),
        holder: 0,
        slot: None,
        stack: 1,
        charges: 0,
        droppable: true,
        plot: false,
        identified: true,
        infinite: false,
        non_equippable: false,
        upgrades: 0,
        fitted: Vec::new(),
    };
    let known = |template: &String| (template.clone(), ItemFacts::plain(template));
    let brought = Brought {
        persona: made.persona.clone(),
        sheet: WorldConfig::one_seat().sheet,
        career: vec![(0, 3)],
        unspent: 2,
        xp: 3_500,
        credits: i32::MAX,
        items: names.iter().map(item).collect(),
        known: names.iter().map(known).collect(),
    };
    let row = HostOrder::Component {
        of: SimId(1),
        mod_id: "a.mod".into(),
        component: "row".into(),
        bytes: Some(vec![7; ROW_BYTES]),
    };
    let craft = HostOrder::Craft {
        key: 1,
        state: vec![0; ROW_BYTES],
    };
    vec![
        Action::BringCharacter(Box::new(brought)),
        Action::MakeCharacter(Box::new(made)),
        Action::Host(Box::new(row)),
        Action::Host(Box::new(craft)),
    ]
}

/// The first bytes of the actions that a hostile client has to send in every experiment, because
/// they came after the others: a character that a guest brings along, an order of the server's
/// program, an answer about a trade between two players, and giving up when beaten.
pub fn late_kinds() -> BTreeSet<u8> {
    let answer = Action::AnswerAgreement {
        accept: true,
        number: None,
    };
    let kinds = long_actions().into_iter().chain([answer, Action::GiveUp]);
    kinds
        .filter_map(|action| action.to_bytes().first().copied())
        .collect()
}

/// Whether a client may ask for `action` in a cell that it has. Otherwise it is
/// for the host alone, or for the whole universe.
pub fn is_of_one_cell(action: &Action) -> bool {
    admit_without_cell(action, true) == Err(ActionRefusal::OneCell)
}

/// What the client of `cell` says when it has loaded it.
fn right_report((cell, there): (&CellId, &ClientCell)) -> Option<CellLoaded> {
    let newest = &there.ring.newest()?.state;
    Some(CellLoaded {
        cell: *cell,
        epoch: there.ring.epoch(),
        tick: newest.tick,
        check: newest.check,
    })
}

/// Takes what is due out of `late`.
fn due(late: &mut Vec<(NetTime, Vec<u8>)>, now: NetTime) -> Vec<Vec<u8>> {
    let due = late.extract_if(.., |(at, _)| *at <= now);
    due.map(|(_, bytes)| bytes).collect()
}

fn keep(kept: &mut VecDeque<Vec<u8>>, bytes: Vec<u8>) {
    if kept.len() == KEPT {
        kept.pop_front();
    }
    kept.push_back(bytes);
}

fn any_of<T>(rng: &mut SimRng, mut all: impl ExactSizeIterator<Item = T>) -> Option<T> {
    let count = all.len().max(1) as u32;
    all.nth(rng.below(count) as usize)
}
