//! The evidence for sessions with several active cells (`cells_msg`), part of
//! `kjk net probes`: every new message and frame written and read again,
//! damaged bytes in every new reader, the actions that a host refuses, and the
//! game's client against a host that lies (`liar`).

mod crossings;
mod liar;
mod sends;
mod table;
pub(crate) mod viewer;
mod waits;

use std::collections::BTreeSet;
use std::panic::AssertUnwindSafe;
use std::thread;
use std::time::Instant;

use sim::action::{Action, HostOrder};
use sim::contacts::ContactLevel;
use sim::determinism as pinned;
use sim::module::ObjectKind;
use sim::{
    Announcement, CellFrame, CellId, CellKind, Command, DetQuat, FrameMotion, Joint, Level,
    MAX_ORIGIN_MM, Portal, PortalSpec, RigidXform, SimId, SimRng, SimWorld,
};

use super::cells_msg::{
    ActionRefusal, CellAction, CellActivate, CellCommands, CellConfirm, CellDeactivate, CellLoaded,
    CellNotice, CellPiece, CellPlace, CellPrepare, CellStay, Cells, Crossing, CrossingRun,
    MAX_CELLS, MAX_CROSSINGS, MAX_GATES, ROOM, UniversePart, admit_without_cell,
};
use super::contacts::SeatContacts;
use super::msg::{
    CommandRun, InstallRequest, MAX_COMMANDS, Message, Payload, cells_hold, read_cells_hold,
};
use super::probes::loaded_host;
use crate::NetTime;
use crate::codec::Check;
use crate::probes::{Probes, mutate, quietly};
use crate::wire::{MAX_TEXT, WireError, frame};

/// Random values of each kind that are written and read again.
const TRIPS: u64 = 100_000;
/// Damaged byte strings for each reader.
const DAMAGED: u64 = 10_000_000;

pub(crate) fn probes() -> Probes {
    let mut probes = Probes::default();
    round_trips(&mut probes);
    damaged_bytes(&mut probes);
    classic_in_cell_action(&mut probes);
    new_messages_in_a_classic_session(&mut probes);
    refused_actions(&mut probes);
    notices_of_a_cell(&mut probes);
    holds(&mut probes);
    longest_commands(&mut probes);
    crossings::probes(&mut probes);
    sends::probes(&mut probes);
    waits::probes(&mut probes);
    table::probes(&mut probes);
    liar::probes(&mut probes);
    super::client::pictures::probes::probes(&mut probes);
    probes
}

// ---------------------------------------------------------------------------
// Random values.

/// A number of a random length, so that varints of every length come up.
fn number(rng: &mut SimRng) -> u64 {
    let wide = u64::from(rng.next_u32()) << 32 | u64::from(rng.next_u32());
    wide >> rng.below(64)
}

fn number32(rng: &mut SimRng) -> u32 {
    rng.next_u32() >> rng.below(32)
}

fn signed(rng: &mut SimRng) -> i64 {
    (number(rng) as i64).wrapping_mul(if rng.below(2) == 0 { 1 } else { -1 })
}

fn yes(rng: &mut SimRng) -> bool {
    rng.below(2) == 0
}

fn text(rng: &mut SimRng) -> String {
    let letters = ['a', '_', '7', 'é', '漢'];
    let mut text = String::new();
    for _ in 0..rng.below(40) {
        text.push(letters[rng.below(letters.len() as u32) as usize]);
    }
    text
}

fn cell(rng: &mut SimRng) -> CellId {
    CellId(number32(rng))
}

fn epoch(rng: &mut SimRng) -> u16 {
    1 + rng.below(u32::from(u16::MAX)) as u16
}

/// `count` cells that differ.
fn cells(rng: &mut SimRng, count: usize) -> Vec<CellId> {
    let mut cells: Vec<CellId> = Vec::new();
    while cells.len() < count {
        let next = cell(rng);
        if !cells.contains(&next) {
            cells.push(next);
        }
    }
    cells
}

fn place(rng: &mut SimRng) -> CellPlace {
    match rng.below(4) {
        2 => CellPlace::Space {
            like: yes(rng).then(|| Box::new(with_files(rng))),
        },
        3 => CellPlace::Inside {
            ship: sim::InternId(number(rng)),
            like: yes(rng).then(|| Box::new(with_files(rng))),
        },
        _ => with_files(rng),
    }
}

/// A module or a record.
fn with_files(rng: &mut SimRng) -> CellPlace {
    match yes(rng) {
        true => CellPlace::Module(InstallRequest {
            game: text(rng),
            module: text(rng),
            arrival: text(rng),
            seats: rng.next_u32() as u8,
            players: rng.next_u32() as u8,
        }),
        false => CellPlace::Record(text(rng)),
    }
}

/// A place or a way of at most `most` millimetres on each axis.
fn within_mm(rng: &mut SimRng, most: i64) -> [i64; 3] {
    std::array::from_fn(|_| signed(rng) % (most + 1))
}

fn micrometres(rng: &mut SimRng) -> [u16; 3] {
    std::array::from_fn(|_| rng.below(1_000) as u16)
}

fn rotation(rng: &mut SimRng) -> DetQuat {
    DetQuat::nearest(std::array::from_fn(|_| f64::from(rng.range(-1.0, 1.0))))
}

fn frame(rng: &mut SimRng) -> CellFrame {
    let kinds = [
        CellKind::Module,
        CellKind::Space,
        CellKind::Interior,
        CellKind::Transit,
    ];
    let mut frame = CellFrame::at_mm(cell(rng), within_mm(rng, MAX_ORIGIN_MM))
        .of_kind(kinds[rng.below(4) as usize]);
    frame.origin_um = micrometres(rng);
    frame.rot = rotation(rng);
    if yes(rng) {
        frame.parent = Some(cell(rng));
        frame.motion = FrameMotion::Anchored {
            cell: cell(rng),
            entity: SimId(number32(rng)),
        };
    }
    frame.rebase_count = number32(rng);
    frame
}

fn portal(rng: &mut SimRng) -> Portal {
    let place =
        |rng: &mut SimRng| -> [f32; 3] { std::array::from_fn(|_| rng.range(-5000.0, 5000.0)) };
    let mut portal = Portal::new(PortalSpec {
        id: number32(rng),
        cell_a: cell(rng),
        cell_b: cell(rng),
        a_to_b_min_units: place(rng),
        a_to_b_max_units: place(rng),
        b_to_a_min_units: place(rng),
        b_to_a_max_units: place(rng),
        band_half_depth_units: rng.range(0.0, 200.0),
        open: yes(rng),
    });
    for rest in &mut portal.rest {
        *rest = RigidXform {
            delta_mm: within_mm(rng, 4 * MAX_ORIGIN_MM),
            delta_um: micrometres(rng),
            from: rotation(rng),
            to: rotation(rng),
        };
    }
    if portal.spec.id.is_multiple_of(2) {
        portal.joint = Joint::Opening;
    }
    portal
}

/// Portals as an activation has them, by rising number.
fn portals(rng: &mut SimRng) -> Vec<Portal> {
    let count = rng.below(MAX_GATES as u32 + 1);
    let mut portals: Vec<Portal> = (0..count).map(|_| portal(rng)).collect();
    portals.sort_by_key(|portal| portal.spec.id);
    portals
}

fn action(rng: &mut SimRng) -> Action {
    match rng.below(4) {
        0 => Action::TakeAll(number32(rng)),
        1 => Action::Lead(SimId(number32(rng))),
        2 => Action::Holster,
        _ => Action::Break,
    }
}

/// The announcement of a real install, with random numbers in it.
fn level(rng: &mut SimRng, sample: Option<&Announcement>) -> Option<Announcement> {
    let mut level = sample.filter(|_| yes(rng))?.clone();
    level.module = text(rng);
    level.tick = number(rng);
    level.seats = rng.next_u32() as u8;
    Some(level)
}

/// What the sensors of a player's craft have found.
fn contacts(rng: &mut SimRng) -> SeatContacts {
    let levels = [
        ContactLevel::Detected,
        ContactLevel::Identified,
        ContactLevel::Scanned,
    ];
    let craft = yes(rng).then(|| SimId(number32(rng)));
    let count = craft.map_or(0, |_| rng.below(5));
    let mut found: Vec<(SimId, ContactLevel)> = (0..count)
        .map(|_| (SimId(number32(rng)), levels[rng.below(3) as usize]))
        .collect();
    found.sort_unstable();
    found.dedup_by_key(|(id, _)| *id);
    SeatContacts {
        epoch: epoch(rng),
        craft,
        found,
    }
}

/// A place in the galaxy.
fn spot(rng: &mut SimRng) -> sim::InGalaxy {
    let mut axes = || std::array::from_fn(|_| number(rng) as i64);
    let at = axes();
    let spot = match rng.below(3) {
        0 => None,
        1 => Some(space_api::Spot::Between(at)),
        _ => Some(space_api::Spot::In {
            system: sim::InternId(number(rng)),
            at_mm: at,
        }),
    };
    sim::InGalaxy {
        spot,
        rot: sim::DetQuat::nearest([0.0, 0.6, 0.0, 0.8]),
        galaxy_ms: number(rng),
    }
}

/// The crafts at the ports of a cell.
fn ports(rng: &mut SimRng) -> Vec<sim::CraftAtPort> {
    let mut crafts: Vec<sim::CraftAtPort> = (0..rng.below(5))
        .map(|_| {
            let entry = yes(rng).then(|| sim::PortEntry {
                class: sim::InternId(number(rng)),
                port: sim::InternId(number(rng)),
                seat: rng.below(254) as u8,
            });
            // Whoever is told how to get in does not sit in the craft.
            let mut hatch = (entry.is_none() && yes(rng)).then(|| portal(rng));
            if let Some(hatch) = &mut hatch {
                hatch.joint = Joint::Opening;
            }
            sim::CraftAtPort {
                craft: SimId(number32(rng)),
                entry,
                hatch,
            }
        })
        .collect();
    crafts.sort_unstable_by_key(|at| at.craft);
    crafts.dedup_by_key(|at| at.craft);
    crafts
}

/// A message that can be inside message 32: type 11, 12, 15, 24, 33, 34 or 35.
fn notice(rng: &mut SimRng) -> Message<'static> {
    match rng.below(7) {
        0 => Message::Screen(sim::notice::Screen::MessageBox {
            strref: number32(rng) as i32,
        }),
        1 => Message::Sound(sim::notice::Sound::new(number32(rng), "c_tach_bat1")),
        2 => Message::Explosion(sim::notice::Explosion::new(
            number32(rng),
            rng.next_u32() as u8,
            std::array::from_fn(|_| rng.range(-500.0, 500.0)),
        )),
        3 => Message::SeatContacts(contacts(rng)),
        4 => Message::SeatPlace(spot(rng)),
        5 => Message::SeatPorts(ports(rng)),
        _ => Message::ModNotices {
            tick: number(rng),
            epoch: epoch(rng),
            notices: (0..rng.below(4))
                .map(|_| sim::notice::ModNotice {
                    mod_index: rng.next_u32() as u16,
                    tag: rng.next_u32() as u16,
                    payload: text(rng).into_bytes(),
                })
                .collect(),
        },
    }
}

/// A message of one of the new kinds.
fn message(rng: &mut SimRng, sample: Option<&Announcement>) -> Message<'static> {
    let (cell, epoch) = (cell(rng), epoch(rng));
    match rng.below(6) {
        0 => Message::CellPrepare(CellPrepare {
            cell,
            urgent: yes(rng),
            place: place(rng),
        }),
        1 => Message::CellActivate(Box::new(CellActivate {
            cell,
            epoch,
            adopt: yes(rng),
            tick: number(rng),
            frame: frame(rng),
            portals: portals(rng),
            level: level(rng, sample),
        })),
        2 => Message::CellLoaded(CellLoaded {
            cell,
            epoch,
            tick: number(rng),
            check: Check(number(rng).to_le_bytes()),
        }),
        3 => Message::CellDeactivate(CellDeactivate {
            cell,
            epoch: yes(rng).then_some(epoch),
        }),
        4 => Message::CellNotice(CellNotice {
            cell,
            epoch,
            message: Box::new(notice(rng)),
        }),
        _ => Message::CellAction(CellAction {
            cell,
            epoch,
            object: yes(rng).then(|| SimId(number32(rng))),
            action: action(rng),
        }),
    }
}

fn universe(rng: &mut SimRng) -> UniversePart {
    let tick = number(rng);
    let mut gates: Vec<u32> = (0..rng.below(MAX_GATES as u32 + 1))
        .map(|_| number32(rng))
        .collect();
    gates.sort_unstable();
    gates.dedup();
    // Few enough that the longest ones fit.
    let mut entries: Vec<Crossing> = (0..rng.below(9))
        .map(|_| {
            let ends = cells(rng, 2);
            Crossing {
                tick: tick.saturating_sub(u64::from(rng.below(300))),
                source: ends[0],
                target: ends[1],
                entity: SimId(number32(rng)),
                portal: yes(rng).then(|| number32(rng)),
            }
        })
        .collect();
    entries.sort_by_key(|crossing| crossing.tick);
    UniversePart {
        tick,
        since_us: number(rng),
        every: rng.next_u32() as u8,
        time_ms: number(rng),
        gates,
        crossings: CrossingRun {
            first: match entries.is_empty() {
                true => 0,
                false => 1 + (number(rng) >> 1),
            },
            entries,
        },
    }
}

/// A `CELLS` frame whose pieces are parts of `noise`.
fn snapshots<'a>(rng: &mut SimRng, noise: &'a [u8]) -> Cells<'a> {
    let count = rng.below(MAX_CELLS as u32 + 1) as usize;
    let pieces = (cells(rng, count).into_iter())
        .map(|cell| {
            let count = 1 + rng.below(16) as usize;
            let from = rng.below(noise.len() as u32 / 2) as usize;
            let len = 1 + rng.below(ROOM as u32) as usize;
            CellPiece {
                cell,
                epoch: epoch(rng),
                index: rng.below(count as u32) as usize,
                count,
                bytes: &noise[from..from + len],
            }
        })
        .collect();
    Cells {
        universe: universe(rng),
        pieces,
    }
}

fn command(rng: &mut SimRng) -> Command {
    Command {
        angles: std::array::from_fn(|_| rng.next_u32() as i16),
        forward: rng.next_u32() as i8,
        buttons: rng.next_u32() as u16,
        force: rng.next_u32() as u16,
        aim: std::array::from_fn(|_| rng.next_u32() as i8),
        ..Command::default()
    }
}

/// `count` commands for the ticks up to a random one.
fn run(rng: &mut SimRng, count: usize, command: impl Fn(&mut SimRng) -> Command) -> CommandRun {
    let mut run = CommandRun::default();
    let first = number(rng) >> 1;
    for at in 0..count as u64 {
        run.push(first + at, command(rng), rng.next_u32() as u16);
    }
    run
}

fn commands(rng: &mut SimRng) -> CellCommands {
    let count = rng.below(MAX_CELLS as u32 + 1) as usize;
    let confirms = (cells(rng, count).into_iter())
        .map(|cell| {
            let tick = yes(rng).then(|| number(rng) >> 1);
            CellConfirm {
                cell,
                epoch: epoch(rng),
                tick,
                mask: tick.map_or(0, |_| rng.next_u32() as u8),
            }
        })
        .collect();
    // The longest command needs less than 45 bytes, so 20 always fit.
    let count = rng.below(21) as usize;
    CellCommands {
        crossings: number(rng),
        confirms,
        cell: cell(rng),
        run: run(rng, count, command),
    }
}

// ---------------------------------------------------------------------------
// The checks.

/// What the readers are given: one row for each kind of bytes.
struct Kind {
    name: &'static str,
    /// Writes a random value, reads it, and says whether both are equal.
    trip: fn(&mut SimRng, &Sample) -> (Vec<u8>, bool),
    /// Reads any bytes. None when the reader refuses them. Otherwise whether
    /// the value is within the limits and survives being written and read.
    read: fn(&[u8]) -> Option<bool>,
}

/// What the random values are made from.
struct Sample {
    noise: Vec<u8>,
    announcement: Option<Announcement>,
}

impl Sample {
    fn new(rng: &mut SimRng) -> Sample {
        let ground = pinned::proving_ground();
        let announcement = SimWorld::new(pinned::Setup::pinned().world, Level::arena())
            .ok()
            .and_then(|mut world| world.install(ground.clone(), None).ok())
            .and_then(|after| Announcement::new(&ground, None, &after));
        Sample {
            noise: (0..4 * ROOM).map(|_| rng.next_u32() as u8).collect(),
            announcement,
        }
    }
}

/// Writes `value` and reads it again.
fn trip<'a, T: PartialEq>(
    value: &T,
    bytes: &'a [u8],
    read: impl Fn(&'a [u8]) -> Result<T, WireError>,
) -> bool {
    read(bytes).is_ok_and(|again| again == *value)
}

fn frame_bytes(put: impl Fn(&mut Vec<u8>)) -> Vec<u8> {
    let mut out = Vec::new();
    put(&mut out);
    out
}

fn small_texts(texts: &[&String]) -> bool {
    texts.iter().all(|text| text.len() <= MAX_TEXT)
}

const KINDS: [Kind; 3] = [
    Kind {
        name: "messages 26 to 28 and 30 to 32",
        trip: |rng, sample| {
            let message = message(rng, sample.announcement.as_ref());
            let bytes = message.to_bytes();
            let same = trip(&message, &bytes, Message::decode);
            (bytes, same)
        },
        read: |bytes| {
            let message = Message::decode(bytes).ok()?;
            let small = match &message {
                Message::CellPrepare(prepare) => match prepare.place.files() {
                    Some(CellPlace::Module(request)) => {
                        small_texts(&[&request.game, &request.module, &request.arrival])
                    }
                    Some(CellPlace::Record(key)) => small_texts(&[key]),
                    Some(CellPlace::Space { .. } | CellPlace::Inside { .. }) | None => true,
                },
                Message::CellActivate(activate) => activate.portals.len() <= MAX_GATES,
                Message::CellNotice(notice) => can_be_inside(&notice.message),
                _ => true,
            };
            // A portal can have a place that is not equal to itself.
            let portals = matches!(&message, Message::CellActivate(a) if !a.portals.is_empty());
            let again = message.to_bytes();
            Some(small && (portals || trip(&message, &again, Message::decode)))
        },
    },
    Kind {
        name: "CELLS",
        trip: |rng, sample| {
            let cells = snapshots(rng, &sample.noise);
            let bytes = frame_bytes(|out| cells.put(out));
            let same = trip(&cells, &bytes, Cells::read);
            (bytes, same)
        },
        read: |bytes| {
            let cells = Cells::read(bytes).ok()?;
            let small = cells.universe.gates.len() <= MAX_GATES
                && cells.universe.crossings.entries.len() <= MAX_CROSSINGS
                && cells.pieces.len() <= MAX_CELLS
                && cells.pieces.iter().all(|piece| piece.bytes.len() <= ROOM);
            let again = frame_bytes(|out| cells.put(out));
            Some(small && again == bytes)
        },
    },
    Kind {
        name: "CELL_COMMANDS",
        trip: |rng, _| {
            let commands = commands(rng);
            let bytes = frame_bytes(|out| commands.put(out));
            let same = trip(&commands, &bytes, CellCommands::read);
            (bytes, same)
        },
        read: |bytes| {
            let commands = CellCommands::read(bytes).ok()?;
            let small = commands.confirms.len() <= MAX_CELLS && commands.run.len() <= MAX_COMMANDS;
            let again = frame_bytes(|out| commands.put(out));
            Some(small && (bytes.len() > ROOM || again == bytes))
        },
    },
];

fn round_trips(probes: &mut Probes) {
    let mut rng = SimRng::new(61, 0x6365_6c6c);
    let sample = Sample::new(&mut rng);
    for kind in &KINDS {
        let mut longest = 0;
        let wrong = (0..TRIPS)
            .filter(|_| {
                let (bytes, same) = (kind.trip)(&mut rng, &sample);
                longest = longest.max(bytes.len());
                !same
            })
            .count();
        probes.check(
            &format!("cells: {} read back", kind.name),
            "random values, written and read again, are equal",
            wrong == 0,
            format!("{wrong} of {TRIPS} differ, the longest has {longest} bytes"),
        );
    }
    probes.check(
        "cells: a level in an activation",
        "the random activations contain the announcement of a real install",
        sample.announcement.is_some(),
        format!("made: {}", sample.announcement.is_some()),
    );
}

/// What damaged bytes did in one reader.
#[derive(Default)]
struct Damage {
    accepted: u64,
    panics: u64,
    wrong: u64,
}

fn damaged_bytes(probes: &mut Probes) {
    let started = Instant::now();
    let found: Vec<Damage> = thread::scope(|scope| {
        let readers: Vec<_> = KINDS
            .iter()
            .enumerate()
            .map(|(index, kind)| scope.spawn(move || damage(kind, index as u64, DAMAGED)))
            .collect();
        (readers.into_iter())
            .map(|reader| {
                reader.join().unwrap_or(Damage {
                    panics: 1,
                    ..Damage::default()
                })
            })
            .collect()
    });
    for (kind, found) in KINDS.iter().zip(&found) {
        probes.check(
            &format!("cells: damaged bytes in {}", kind.name),
            "no reader panics, and what a reader accepts is within the limits and can be written and read again",
            found.panics == 0 && found.wrong == 0 && found.accepted > 0,
            format!(
                "{DAMAGED} inputs, {} accepted, {} panics, {} outside the limits",
                found.accepted, found.panics, found.wrong
            ),
        );
    }
    probes.measure(
        "cells.damaged.seconds",
        started.elapsed().as_secs_f64(),
        "s",
    );
}

fn damage(kind: &Kind, stream: u64, count: u64) -> Damage {
    let mut rng = SimRng::new(62, stream);
    let sample = Sample::new(&mut rng);
    let corpus: Vec<Vec<u8>> = (0..200).map(|_| (kind.trip)(&mut rng, &sample).0).collect();
    let mut found = Damage::default();
    let mut bytes = Vec::new();
    for at in 0..count {
        // Every tenth input is random from its first byte.
        if at % 10 == 0 {
            let len = rng.below(200) as usize;
            bytes.clear();
            bytes.extend((0..len).map(|_| rng.next_u32() as u8));
        } else {
            mutate(&mut rng, &corpus, &mut bytes);
        }
        match quietly(AssertUnwindSafe(|| (kind.read)(&bytes))) {
            Ok(None) => {}
            Ok(Some(good)) => {
                found.accepted += 1;
                found.wrong += u64::from(!good);
            }
            Err(_) => found.panics += 1,
        }
    }
    found
}

/// Message 7 has no cell, so it must not contain one either. `Action::route`
/// returns the named cell before it looks at the inner action, and a client
/// could otherwise act in any active cell.
fn classic_in_cell_action(probes: &mut Probes) {
    let taken = loaded_host().map(|(mut server, mut hand, _)| {
        let plain = Action::TakeAll(3);
        for action in [plain.clone().in_cell(CellId(2)), plain] {
            hand.send(&mut server, NetTime(0), &Message::Action(action));
        }
        let connected = server.stats().connections.len();
        (server.actions(), connected)
    });
    probes.check(
        "cells: an action for a named cell in message 7",
        "the host refuses it, takes the next action without a cell, and keeps the player",
        taken.as_ref().is_some_and(|(actions, connected)| {
            *connected == 1 && matches!(actions[..], [(_, Action::TakeAll(3))])
        }),
        format!("{taken:?}"),
    );
}

/// A host with one active cell hears 3,000 of the new messages, and the new
/// frames that fit in a datagram.
fn new_messages_in_a_classic_session(probes: &mut Probes) {
    let mut rng = SimRng::new(68, 1);
    let sample = Sample::new(&mut rng);
    let heard = loaded_host().map(|(mut server, mut hand, _)| {
        let mut now = NetTime(0);
        let mut frames = 0;
        for _ in 0..3_000 {
            now = now.plus(2_000);
            let message = message(&mut rng, sample.announcement.as_ref());
            hand.send(&mut server, now, &message);
            let cells = snapshots(&mut rng, &sample.noise);
            let commands = commands(&mut rng);
            let cells = frame_bytes(|out| cells.put(out));
            let commands = frame_bytes(|out| commands.put(out));
            for (kind, bytes) in [(frame::CELLS, cells), (frame::CELL_COMMANDS, commands)] {
                frames += u32::from(bytes.len() <= ROOM);
                hand.send_frame(&mut server, now, kind, &bytes);
            }
        }
        let taken = server.actions();
        hand.send(&mut server, now, &Message::Action(Action::TakeAll(3)));
        let connected = server.stats().connections.len();
        (frames, taken, server.actions(), connected)
    });
    probes.check(
        "cells: the new messages in a session with one active cell",
        "the host takes no action from them, keeps the player, and still takes the player's next action",
        heard.as_ref().is_some_and(|(frames, taken, next, connected)| {
            *frames > 3_000 && taken.is_empty() && *connected == 1 && matches!(next[..], [(_, Action::TakeAll(3))])
        }),
        format!("frames, actions taken, the next action, players: {heard:?}"),
    );
}

/// Every rule for an action of a client in the cell form, one action that
/// breaks each, and one that breaks none.
fn refused_actions(probes: &mut Probes) {
    use ActionRefusal as Refusal;
    let now = CellStay {
        epoch: 7,
        loaded: true,
    };
    let coming = CellStay {
        loaded: false,
        ..now
    };
    let take = || Action::TakeAll(3);
    let wrapped = || take().in_cell(CellId(2));
    let ready = || Action::CellReady {
        cell: CellId(2),
        ready: true,
    };
    let of_host = || {
        Action::Host(Box::new(HostOrder::Component {
            of: SimId(1),
            mod_id: "a_mod".to_string(),
            component: "rank".to_string(),
            bytes: None,
        }))
    };
    let told = |epoch, action| CellAction::new(CellId(2), epoch, action, None);
    // In the cell is an object with the number that `take` names.
    let mut there = sends::Running::new(2, 4).world.snapshot();
    there.entities[1].kind = sim::Kind::Object(ObjectKind::Placeable, 3);
    let seen = CellAction::new(CellId(2), 7, take(), Some(&there));
    let another = CellAction {
        object: Some(SimId(u32::MAX)),
        ..seen.clone()
    };
    let named = seen.object == Some(there.entities[1].id);
    let of_a_cell = [
        (told(7, take()), Some(now), true, Ok(wrapped())),
        (seen, Some(now), true, Ok(wrapped())),
        (another, Some(now), true, Err(Refusal::Object)),
        (told(7, take()), None, true, Err(Refusal::Cell)),
        (told(6, take()), Some(now), true, Err(Refusal::Epoch)),
        (told(7, take()), Some(coming), true, Err(Refusal::NotLoaded)),
        (told(7, wrapped()), Some(now), true, Err(Refusal::Nested)),
        (told(7, ready()), Some(now), true, Err(Refusal::HostOnly)),
        (told(7, of_host()), Some(now), true, Err(Refusal::HostOnly)),
        (
            told(7, Action::Break),
            Some(now),
            true,
            Err(Refusal::Universe),
        ),
        (told(7, take()), Some(now), false, Err(Refusal::Full)),
    ];
    let without_cell = [
        (Action::Break, true, Ok(())),
        (take(), true, Err(Refusal::OneCell)),
        (wrapped(), true, Err(Refusal::Nested)),
        (ready(), true, Err(Refusal::HostOnly)),
        (of_host(), true, Err(Refusal::HostOnly)),
        (Action::Break, false, Ok(())),
        (take(), false, Ok(())),
        (wrapped(), false, Err(Refusal::Nested)),
        (ready(), false, Err(Refusal::HostOnly)),
        (of_host(), false, Err(Refusal::HostOnly)),
    ];
    let judged = format!(
        "{} actions in message 31 and {} in message 7 were judged right",
        of_a_cell.len(),
        without_cell.len()
    );
    let mut wrong = Vec::new();
    for (action, stay, room, expected) in of_a_cell {
        let found = action.clone().admit(stay, Some(&there), room);
        if found != expected {
            wrong.push(format!("{action:?}: {found:?}, not {expected:?}"));
        }
    }
    for (action, cell_form, expected) in without_cell {
        let found = admit_without_cell(&action, cell_form);
        if found != expected {
            wrong.push(format!(
                "{action:?} in message 7: {found:?}, not {expected:?}"
            ));
        }
    }
    probes.check(
        "cells: actions that the host refuses",
        "message 31 with an old epoch, an unknown cell, a cell that is not loaded, a cell inside the action, an action for the universe, another object than the one that the player saw, or too many waiting ones is refused, and nothing reaches the universe; message 7 takes only actions for the universe in the cell form; no client may say that a cell is ready",
        wrong.is_empty() && named,
        match wrong.is_empty() {
            true => format!("{judged}; the client names the object: {named}"),
            false => wrong.join("; "),
        },
    );
}

fn can_be_inside(message: &Message<'_>) -> bool {
    matches!(
        message,
        Message::Screen(_)
            | Message::Sound(_)
            | Message::Explosion(_)
            | Message::ModNotices { .. }
            | Message::SeatContacts(_)
            | Message::SeatPlace(_)
            | Message::SeatPorts(_)
    )
}

/// Message 32: which client takes the message inside, and which messages
/// cannot be inside.
fn notices_of_a_cell(probes: &mut Probes) {
    let mut rng = SimRng::new(73, 1);
    let wrap = |message: Message<'static>| CellNotice {
        cell: CellId(2),
        epoch: 7,
        message: Box::new(message),
    };
    let mut wrong = BTreeSet::new();
    for _ in 0..200 {
        let message = notice(&mut rng);
        let bytes = Message::CellNotice(wrap(message.clone())).to_bytes();
        // The type, the cell and the epoch need 4 bytes. Then comes the
        // message in its classic form.
        if bytes[4..] != message.to_bytes() {
            wrong.insert("another form inside");
        }
        for (active, taken) in [(Some(7), true), (Some(6), false), (None, false)] {
            let read = match Message::decode(&bytes) {
                Ok(Message::CellNotice(read)) => read.admit(active),
                _ => None,
            };
            if read != taken.then(|| message.clone()) {
                wrong.insert("not taken or dropped by the epoch");
            }
        }
    }
    // A message 32 with the bytes of another message inside, and one that
    // has 100,000 others in it.
    let head = Message::CellNotice(wrap(notice(&mut rng))).to_bytes()[..4].to_vec();
    let mut refused: Vec<Vec<u8>> = [
        Message::Start,
        Message::Notice("over here".into()),
        Message::Action(Action::Break),
        Message::CellNotice(wrap(notice(&mut rng))),
    ]
    .map(|message| [&head[..], &message.to_bytes()].concat())
    .into();
    refused.extend([head.clone(), head.repeat(100_000)]);
    let taken = (refused.iter())
        .filter(|bytes| Message::decode(bytes).is_ok())
        .count();
    probes.check(
        "cells: a sound, a screen, an explosion, a mod's notice or a craft's contacts in a cell",
        "message 32 has the classic message inside; a client takes it only while it has the cell with the same epoch; no other message can be inside",
        wrong.is_empty() && taken == 0,
        format!(
            "200 messages, wrong: {wrong:?}, {taken} of {} others were read",
            refused.len()
        ),
    );
}

/// The payload of a hold in both forms, and the reader of each form.
fn holds(probes: &mut Probes) {
    let classic = loaded_host().map(|(_, _, snapshot)| {
        let stepped = crate::codec::Stepped::new(&snapshot);
        let nobody = sim::TickInput::default();
        let mut frame = Vec::new();
        crate::codec::encode_frame(1, &stepped, None, &mut frame);
        let mut payload = Vec::new();
        super::msg::put_payload_head(&mut payload, 0, 2);
        super::msg::put_payload_body(&mut payload, &frame, &nobody, &nobody);
        payload
    });
    let ticks = (0..64).map(|bit| u64::MAX >> bit).chain(0..1_000);
    let (mut same, mut mixed) = (true, 0);
    for tick in ticks {
        let payload = cells_hold(tick);
        same &= read_cells_hold(&payload) == Ok(tick);
        mixed += u32::from(Payload::read(&payload).is_ok());
        mixed += u32::from(read_cells_hold(&[&payload[..], &[0]].concat()).is_ok());
    }
    let own = classic
        .as_ref()
        .is_some_and(|payload| Payload::read(payload).is_ok());
    let other = classic
        .as_ref()
        .is_some_and(|payload| read_cells_hold(payload).is_ok());
    probes.check(
        "cells: the two forms of a hold",
        "a client in the cell form reads the tick and refuses a classic hold, and a classic client refuses the tick alone",
        same && own && !other && mixed == 0,
        format!("ticks read back: {same}, a classic hold read by the classic reader: {own}, by the other one: {other}, {mixed} ticks read by the classic reader"),
    );
}

/// 48 commands in which every field changes need more than one datagram.
fn longest_commands(probes: &mut Probes) {
    let mut rng = SimRng::new(63, 1);
    let everything = |rng: &mut SimRng| Command {
        right: rng.next_u32() as i8,
        up: rng.next_u32() as i8,
        weapon: rng.next_u32() as u8,
        reply: rng.next_u32() as u8,
        holds: rng.next_u32() as u16,
        extra: u64::from(rng.next_u32()) << 32 | u64::from(rng.next_u32()),
        ..command(rng)
    };
    let sent = CellCommands {
        crossings: u64::MAX,
        confirms: (0..MAX_CELLS as u32)
            .map(|at| CellConfirm {
                cell: CellId(u32::MAX - at),
                epoch: u16::MAX,
                tick: Some(1 << 62),
                mask: u8::MAX,
            })
            .collect(),
        cell: CellId(u32::MAX),
        run: run(&mut rng, MAX_COMMANDS, everything),
    };
    let bytes = frame_bytes(|out| sent.put(out));
    let read = CellCommands::read(&bytes).ok();
    let came = read.as_ref().map_or(0, |read| read.run.len());
    let newest = |commands: &CellCommands| {
        let skip = commands.run.len() - came;
        let list = commands.run.iter().skip(skip);
        list.map(|(tick, command, lag)| (tick, *command, lag))
            .collect::<Vec<_>>()
    };
    probes.check(
        "cells: the longest commands frame",
        "4 cells and 48 commands with every field changed go in one datagram, without the oldest commands",
        bytes.len() <= ROOM
            && came >= 20
            && read.as_ref().is_some_and(|read| {
                read.confirms == sent.confirms && newest(read) == newest(&sent)
            }),
        format!(
            "{} of {ROOM} bytes, the newest {came} of {MAX_COMMANDS} commands",
            bytes.len()
        ),
    );
}
