//! Five measurements that the network format for several cells rests on.
//!
//! `kjk net crafts` counts the bytes of a battle with many ships.
//! `kjk net pilot` times the correction of a client that predicts in one
//! cell while a second cell is active, and through the doorway between them.
//! `kjk net snapshot-time` times each
//! step from a world's snapshot to the world that a client restores.
//! `kjk net host-time` times what a host with two cells does in a session.
//! `kjk net places` times a host whose players are all in different modules.
//!
//! The ships are made here, because the sim has none yet. The corrections are
//! timed in worlds from recordings, so they are real modules with creatures
//! that think and fight.

use std::collections::{BTreeMap, VecDeque};
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;

use net::codec;
use net::link::{Config, Link};
use net::netem::{Conditions, Shaper};
use net::probes::worked_us;
use net::session::correct_probes::{Corrected, Correction, Corrections};
use net::session::msg;
use net::{NetTime, Peer};
use serde_json::{Value, json};
use sim::{
    CellFrame, CellId, EntityPart, EntityState, Kind, Level, Parts, Portal, PortalSpec, Recording,
    Seat, SimId, SimRng, SimWorld, Snapshot, StepReason, TickInput,
};

use crate::sim_verbs::Installers;

/// A weak PC is taken to be this many times slower than this machine.
const WEAK_PC: f64 = 4.0;

// ---------------------------------------------------------------- crafts

const TICK_US: u64 = 8_000;
/// A snapshot is sent every this many ticks.
const SEND_EVERY: u64 = 2;
/// The bytes of IPv4 and UDP round each datagram.
const IP_UDP: usize = 28;
/// What one datagram takes of rows, before its headers.
const ROOM: usize = 1100;
const BLOCK_M: f32 = 16_000.0;
const NEAR_M: f32 = 8_000.0;
/// Ships that could touch the player's within this time are exact.
const TOUCH_S: f32 = 0.5;
const MOST_EXACT: usize = 9;
const FAR_EVERY: u64 = 12;
const EXACT_FRAME: u8 = 20;
const VIEW_FRAME: u8 = 21;

/// The rows of one datagram, with the number of the ship of each.
type SentRows = Vec<(u32, Arc<[u8]>)>;

/// The newest rows of one ship, with the number of the datagram of each.
type HeldRows = VecDeque<(u64, Arc<[u8]>)>;

struct Ship {
    at: [f32; 3],
    turn: [f32; 4],
    speed: f32,
    velocity: [f32; 3],
    spin: [f32; 3],
    goal: [f32; 3],
    left: u32,
    shields: [u16; 4],
}

fn normal<const N: usize>(v: [f32; N]) -> [f32; N] {
    let long = v.iter().map(|c| c * c).sum::<f32>().sqrt().max(1e-6);
    v.map(|c| c / long)
}

fn apart(a: &Ship, b: &Ship) -> f32 {
    (0..3).map(|i| (a.at[i] - b.at[i]).powi(2)).sum::<f32>().sqrt()
}

impl Ship {
    fn new(rng: &mut SimRng) -> Ship {
        let half = BLOCK_M * 0.5;
        Ship {
            at: [(); 3].map(|()| rng.range(-half, half)),
            turn: normal([(); 4].map(|()| rng.range(-1.0, 1.0))),
            speed: rng.range(60.0, 180.0),
            velocity: [0.0; 3],
            spin: [0.0; 3],
            goal: [0.0; 3],
            left: 0,
            shields: [40_000; 4],
        }
    }

    /// It turns at random and stays in the block.
    fn step(&mut self, rng: &mut SimRng) {
        let dt = TICK_US as f32 / 1e6;
        if self.left == 0 {
            self.goal = [(); 3].map(|()| rng.range(-1.6, 1.6));
            self.left = 30 + rng.next_u32() % 170;
        }
        self.left -= 1;
        for (spin, goal) in self.spin.iter_mut().zip(self.goal) {
            *spin += (goal - *spin) * 0.05;
        }
        let [w, x, y, z] = self.turn;
        let [a, b, c] = self.spin.map(|spin| spin * dt * 0.5);
        self.turn = normal([
            w - x * a - y * b - z * c,
            x + w * a + y * c - z * b,
            y + w * b - x * c + z * a,
            z + w * c + x * b - y * a,
        ]);
        let [w, x, y, z] = self.turn;
        let ahead = [
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y + w * z),
            2.0 * (x * z - w * y),
        ];
        let half = BLOCK_M * 0.5;
        for ((at, velocity), ahead) in self.at.iter_mut().zip(&mut self.velocity).zip(ahead) {
            *velocity += (ahead * self.speed - *velocity) * 0.03;
            *at = (*at + *velocity * dt + half).rem_euclid(BLOCK_M) - half;
        }
        if rng.unit() < 0.01 {
            self.shields[rng.next_u32() as usize % 4] = rng.next_u32() as u16;
        }
    }

    /// The 64 bytes that a client needs to predict the ship.
    fn row(&self) -> Arc<[u8]> {
        let mut out = Vec::with_capacity(64);
        let mut floats = |all: &[f32]| out.extend(all.iter().flat_map(|v| v.to_le_bytes()));
        floats(&self.at);
        let turn = self.turn.map(|part| (part * (1 << 30) as f32) as i32);
        out.extend(turn.iter().flat_map(|part| part.to_le_bytes()));
        let mut floats = |all: &[f32]| out.extend(all.iter().flat_map(|v| v.to_le_bytes()));
        floats(&self.velocity);
        floats(&self.spin);
        out.extend([200, 1, 2, 3]);
        out.extend(self.shields.iter().flat_map(|part| part.to_le_bytes()));
        out.into()
    }

    /// The 13 bytes that are enough to draw it: its place on a grid of 6 cm
    /// in the block, its turn in 32 bits, its speed and how hard it burns.
    fn seen(&self, out: &mut Vec<u8>) {
        let mut bits: u128 = 0;
        for at in self.at {
            let step = ((at / BLOCK_M + 0.5) * (1 << 18) as f32) as u128 & 0x3_ffff;
            bits = bits << 18 | step;
        }
        let most = (0..4)
            .max_by(|a, b| self.turn[*a].abs().total_cmp(&self.turn[*b].abs()))
            .unwrap_or(0);
        bits = bits << 2 | most as u128;
        for (i, part) in self.turn.iter().enumerate() {
            if i != most {
                let sign = if self.turn[most] < 0.0 { -1.0 } else { 1.0 };
                let step = ((part * sign / 1.4143 + 0.5) * 1023.0) as u128 & 0x3ff;
                bits = bits << 10 | step;
            }
        }
        bits = bits << 12 | (self.speed * 8.0) as u128 & 0xfff;
        bits = bits << 6 | 50;
        out.extend_from_slice(&bits.to_le_bytes()[..13]);
    }
}

/// What the battle cost, by class.
#[derive(Default)]
struct Bytes {
    exact: usize,
    seen: usize,
    shots: usize,
    events: usize,
    datagrams: usize,
    on_wire: usize,
}

struct Battle {
    ships: usize,
    seconds: u64,
    loss_ppm: u64,
    seed: u64,
    all_exact: bool,
    near_every: u64,
}

impl Battle {
    /// Plays the battle for one player. The rows go through the codec, a
    /// real link and a network that loses datagrams. Every row that arrives
    /// is rebuilt and compared.
    fn play(&self) -> Result<Bytes, String> {
        let mut rng = SimRng::new(self.seed, 1);
        let mut fleet: Vec<Ship> = (0..self.ships).map(|_| Ship::new(&mut rng)).collect();
        // The player is in the middle of a fight, not alone in the block.
        for ship in fleet.iter_mut().take(12) {
            ship.at = [(); 3].map(|()| rng.range(-400.0, 400.0));
        }
        let conditions = |seed| Conditions {
            delay_us: 50_000,
            jitter_us: 5_000,
            loss_ppm: self.loss_ppm,
            burst_milli: 2_000,
            seed,
            ..Conditions::default()
        };
        let (host, guest) = (Peer::Local(0), Peer::Local(1));
        let mut down = Shaper::new(conditions(self.seed), 1);
        let mut up = Shaper::new(conditions(self.seed + 1), 2);
        let mut server = Link::with_config(7, NetTime(0), Config::default());
        let mut client = Link::with_config(7, NetTime(0), Config::default());
        // For each id, the rows sent and not yet confirmed, and the newest
        // row that the player confirmed.
        let mut sent: BTreeMap<u64, SentRows> = BTreeMap::new();
        let mut confirmed: BTreeMap<u32, (u64, Arc<[u8]>)> = BTreeMap::new();
        let mut got: BTreeMap<u32, HeldRows> = BTreeMap::new();
        let mut bytes = Bytes::default();
        let mut wire = Vec::new();
        for tick in 1..=self.seconds * 1_000_000 / TICK_US {
            let now = NetTime(tick * TICK_US);
            for ship in &mut fleet {
                ship.step(&mut rng);
            }
            // The player's confirmations.
            while let Some(datagram) = up.pop_due(now) {
                let taken = server.receive(now, &datagram.bytes);
                if let Ok(received) = taken {
                    for frame in received.frames().filter(|frame| frame.kind == EXACT_FRAME) {
                        let Some(at) = frame.payload.first_chunk::<8>() else {
                            continue;
                        };
                        let of = u64::from_le_bytes(*at);
                        for (id, row) in sent.remove(&of).into_iter().flatten() {
                            let entry = confirmed.entry(id).or_insert((0, row.clone()));
                            if entry.0 < of {
                                *entry = (of, row);
                            }
                        }
                    }
                }
            }
            if tick.is_multiple_of(SEND_EVERY) {
                let number = tick / SEND_EVERY;
                self.shots(&mut rng, &mut server, &mut bytes)?;
                let exact = self.exact(&fleet);
                self.send_exact(
                    tick, &fleet, &exact, &confirmed, &mut sent, &mut server, &mut bytes,
                )?;
                if !self.all_exact {
                    self.send_seen(number, &fleet, &exact, &mut server, &mut bytes)?;
                }
            }
            loop {
                wire.clear();
                if !server.poll_transmit_into(now, &mut wire) {
                    break;
                }
                bytes.datagrams += 1;
                bytes.on_wire += wire.len();
                down.send(now, guest, &wire);
            }
            while let Some(datagram) = down.pop_due(now) {
                let mut arrived = Vec::new();
                if let Ok(received) = client.receive(now, &datagram.bytes) {
                    for frame in received.frames().filter(|frame| frame.kind == EXACT_FRAME) {
                        arrived.push(rebuild(frame.payload, &mut got)?);
                    }
                }
                for of in arrived {
                    client
                        .queue_unreliable(EXACT_FRAME, &of.to_le_bytes())
                        .map_err(|error| error.to_string())?;
                }
                client.take_messages();
            }
            loop {
                wire.clear();
                if !client.poll_transmit_into(now, &mut wire) {
                    break;
                }
                up.send(now, host, &wire);
            }
            // What is older than two seconds was lost.
            while let Some(first) = sent.first_entry()
                && first.key() + 250 * 1000 < tick * 1000
            {
                first.remove();
            }
        }
        Ok(bytes)
    }

    /// The player's own ship, and the ships that could touch it soon.
    fn exact(&self, fleet: &[Ship]) -> Vec<usize> {
        if self.all_exact {
            return (0..fleet.len()).collect();
        }
        let own = &fleet[0];
        let mut near: Vec<(f32, usize)> = fleet
            .iter()
            .enumerate()
            .map(|(n, ship)| (apart(own, ship) - 30.0, n))
            .filter(|(far, n)| *n == 0 || *far < (own.speed + fleet[*n].speed) * TOUCH_S)
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        near.truncate(MOST_EXACT);
        near.into_iter().map(|(_, n)| n).collect()
    }

    fn shots(
        &self,
        rng: &mut SimRng,
        server: &mut Link,
        bytes: &mut Bytes,
    ) -> Result<(), String> {
        let step = SEND_EVERY as f32 * TICK_US as f32 / 1e6;
        let mut message = Vec::new();
        for ship in 0..self.ships {
            // Each ship fires 4 times a second for a third of the time.
            if rng.unit() < 4.0 / 3.0 * step {
                message.extend((ship as u16).to_le_bytes());
                message.extend((0..18).map(|_| rng.next_u32() as u8));
            }
        }
        bytes.shots += message.len();
        if rng.unit() < 20.0 * step {
            bytes.events += 24;
            message.extend((0..24).map(|_| rng.next_u32() as u8));
        }
        if !message.is_empty() {
            server
                .send_reliable(&message)
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    /// Each datagram stands alone: its rows against the rows of one tick
    /// that the player has confirmed, or whole.
    #[allow(clippy::too_many_arguments)]
    fn send_exact(
        &self,
        tick: u64,
        fleet: &[Ship],
        exact: &[usize],
        confirmed: &BTreeMap<u32, (u64, Arc<[u8]>)>,
        sent: &mut BTreeMap<u64, SentRows>,
        server: &mut Link,
        bytes: &mut Bytes,
    ) -> Result<(), String> {
        let mut by_base: BTreeMap<u64, Vec<usize>> = BTreeMap::new();
        for &n in exact {
            let base = confirmed.get(&(n as u32)).map_or(0, |(of, _)| *of);
            by_base.entry(base).or_default().push(n);
        }
        let mut part = 0u64;
        for (base, mut ships) in by_base {
            ships.sort_unstable();
            // Whole rows take 64 bytes each, so fewer of them fit.
            for some in ships.chunks(if base > 0 { 24 } else { 14 }) {
                let of = tick * 1000 + part;
                part += 1;
                let rows = |row: &dyn Fn(usize) -> Arc<[u8]>| Parts {
                    entities: some
                        .iter()
                        .map(|&n| EntityPart {
                            id: SimId(n as u32),
                            hot: row(n),
                            cold: Arc::from([]),
                            mods: Arc::from([]),
                        })
                        .collect(),
                    ..Parts::default()
                };
                let now = rows(&|n| fleet[n].row());
                let old = (base > 0).then(|| rows(&|n| confirmed[&(n as u32)].1.clone()));
                let mut delta = Vec::new();
                codec::encode(old.as_ref(), &now, &mut delta);
                let mut frame = Vec::new();
                frame.extend(of.to_le_bytes());
                frame.extend(base.to_le_bytes());
                frame.extend(codec::pack(&delta));
                bytes.exact += frame.len();
                let keep = now.entities.iter().map(|row| (row.id.0, row.hot.clone()));
                sent.insert(of, keep.collect());
                server
                    .queue_unreliable(EXACT_FRAME, &frame)
                    .map_err(|error| error.to_string())?;
            }
        }
        Ok(())
    }

    fn send_seen(
        &self,
        number: u64,
        fleet: &[Ship],
        exact: &[usize],
        server: &mut Link,
        bytes: &mut Bytes,
    ) -> Result<(), String> {
        const TARGET: usize = 1;
        let mut frame = Vec::new();
        let mut last = 0;
        for (n, ship) in fleet.iter().enumerate() {
            let every = match apart(&fleet[0], ship) {
                _ if n == TARGET => 1,
                far if far < NEAR_M => self.near_every,
                _ => FAR_EVERY,
            };
            if exact.contains(&n) || !(number + n as u64).is_multiple_of(every) {
                continue;
            }
            // The step from the last id, in one or two bytes.
            let step = n - last;
            last = n;
            if step >= 128 {
                frame.push((step & 127) as u8 | 128);
                frame.push((step >> 7) as u8);
            } else {
                frame.push(step as u8);
            }
            ship.seen(&mut frame);
            if frame.len() > ROOM - 15 {
                bytes.seen += frame.len();
                let full = std::mem::take(&mut frame);
                last = 0;
                server
                    .queue_unreliable(VIEW_FRAME, &full)
                    .map_err(|error| error.to_string())?;
            }
        }
        if !frame.is_empty() {
            bytes.seen += frame.len();
            server
                .queue_unreliable(VIEW_FRAME, &frame)
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }
}

/// The player's side: the rows of one datagram, rebuilt from the rows of
/// the datagram that it names.
fn rebuild(payload: &[u8], got: &mut BTreeMap<u32, HeldRows>) -> Result<u64, String> {
    let number = |at: usize| {
        let bytes = payload.get(at..at + 8).and_then(|part| part.first_chunk());
        bytes.copied().map(u64::from_le_bytes).ok_or("a short frame")
    };
    let (of, base) = (number(0)?, number(8)?);
    let delta = codec::unpack(&payload[16..]).map_err(|error| error.to_string())?;
    let mut old = Parts::default();
    if base > 0 {
        for (id, rows) in got.iter() {
            if let Some((_, row)) = rows.iter().find(|(at, _)| *at == base) {
                old.entities.push(EntityPart {
                    id: SimId(*id),
                    hot: row.clone(),
                    cold: Arc::from([]),
                    mods: Arc::from([]),
                });
            }
        }
    }
    let now = codec::decode((base > 0).then_some(&old), &delta).map_err(|e| e.to_string())?;
    for row in now.entities {
        let rows = got.entry(row.id.0).or_default();
        rows.push_back((of, row.hot));
        if rows.len() > 260 {
            rows.pop_front();
        }
    }
    Ok(of)
}

pub fn crafts(ships: &[usize], loss: &str, seconds: u64, seed: u64) -> ExitCode {
    let Some(loss_ppm) = loss
        .trim_end_matches('%')
        .parse::<f64>()
        .ok()
        .map(|percent| (percent * 10_000.0) as u64)
    else {
        eprintln!("--loss {loss}: a number of percent");
        return ExitCode::FAILURE;
    };
    let mut told = Vec::new();
    let mut good = true;
    outln!("KB a second for one player, {seconds} s, loss {loss}:");
    outln!("ships  variant       exact  drawn  shots  events  packets/s  total  with IP and UDP");
    for &count in ships {
        for (name, all_exact, near_every) in [
            ("classes", false, 3),
            ("near every 4", false, 4),
            ("all exact", true, 1),
        ] {
            let battle = Battle {
                ships: count,
                seconds,
                loss_ppm,
                seed,
                all_exact,
                near_every,
            };
            let bytes = match battle.play() {
                Ok(bytes) => bytes,
                Err(error) => {
                    eprintln!("{count} ships, {name}: {error}");
                    return ExitCode::FAILURE;
                }
            };
            let kb = |bytes: usize| bytes as f64 / 1000.0 / seconds as f64;
            let total = kb(bytes.on_wire);
            let whole = kb(bytes.on_wire + bytes.datagrams * IP_UDP);
            let packets = bytes.datagrams as f64 / seconds as f64;
            outln!(
                "{count:5}  {name:12} {:6.1} {:6.1} {:6.1} {:7.1} {packets:10.0} {total:6.1} {whole:16.1}",
                kb(bytes.exact),
                kb(bytes.seen),
                kb(bytes.shots),
                kb(bytes.events),
            );
            let most = if count <= 64 { 100.0 } else { 150.0 };
            if name == "classes" {
                good &= whole <= most;
            }
            told.push(json!({
                "ships": count, "variant": name, "exact": kb(bytes.exact), "drawn": kb(bytes.seen),
                "shots": kb(bytes.shots), "events": kb(bytes.events), "packets": packets,
                "total": total, "with_ip_and_udp": whole, "most": most,
            }));
        }
    }
    finish("net-crafts", good, json!({ "rows": told }))
}

// ------------------------------------------------- recordings as worlds

/// One module of a recording: its level, and what happened in it.
struct Played {
    level: Level,
    /// The input and the length of each tick, from the one after the first
    /// snapshot on.
    ticks: Vec<(TickInput, u32)>,
    snapshots: Vec<Snapshot>,
}

/// Plays a recording up to its first change of the module.
fn play(discovery: &vfs::Discovery, file: &Path, most: usize) -> Result<Played, String> {
    let bytes = std::fs::read(file).map_err(|error| error.to_string())?;
    let recording = Recording::decode_converting(&bytes).map_err(|error| error.to_string())?;
    let level = Installers::default().recording_level(discovery, &recording)?;
    let mut world = SimWorld::from_snapshot(&recording.start, level.clone())
        .map_err(|error| error.to_string())?;
    world.set_script_state(recording.script.clone());
    let first = recording.start.tick;
    let last = recording
        .installs
        .first()
        .map_or(u64::MAX, |install| install.tick);
    let mut played = Played {
        level,
        ticks: Vec::new(),
        snapshots: vec![recording.start.clone()],
    };
    for (number, tick) in (first + 1..).zip(&recording.ticks).take(most) {
        if number > last {
            break;
        }
        let snapshot = sim::step(&mut world, number, &tick.input, tick.msec, StepReason::Replay);
        played.ticks.push((tick.input.clone(), tick.msec));
        played.snapshots.push(snapshot);
    }
    Ok(played)
}

/// The middle and the slowest 1% of some times, in milliseconds.
fn times(mut all: Vec<f64>) -> (f64, f64) {
    all.sort_by(f64::total_cmp);
    let at = |part: f64| all[((all.len() as f64 * part) as usize).min(all.len() - 1)];
    (at(0.5), at(0.99))
}

/// How many milliseconds this thread worked on `work`.
fn timed<T>(work: impl FnOnce() -> T) -> (f64, T) {
    let start = worked_us();
    let out = std::hint::black_box(work());
    ((worked_us() - start) / 1000.0, out)
}

// ----------------------------------------------------------------- pilot

/// One ship as a rigid body with 12 thrusters, which the sim does not have
/// yet.
struct Rigid {
    at: [f32; 3],
    turn: [f32; 4],
    velocity: [f32; 3],
    spin: [f32; 3],
}

impl Rigid {
    fn step(&mut self, tick: u64) {
        let dt = TICK_US as f32 / 1e6;
        let (mut push, mut twist) = ([0.0f32; 3], [0.0f32; 3]);
        for n in 0..12u64 {
            let side = |k: u64| if n >> k & 1 == 0 { 1.0 } else { -1.0 };
            let place = [side(0) * 4.0, side(1) * 2.0, side(2)];
            let fires = ((tick + n * 7) as f32 * 0.03).sin().max(0.0) * 9.0;
            let way = [side(3) * fires, side(1) * fires * 0.3, side(2) * fires * 0.3];
            for i in 0..3 {
                push[i] += way[i];
                let (j, k) = ((i + 1) % 3, (i + 2) % 3);
                twist[i] += place[j] * way[k] - place[k] * way[j];
            }
        }
        for i in 0..3 {
            self.velocity[i] += push[i] * dt;
            self.spin[i] = (self.spin[i] + twist[i] * 0.02 * dt) * 0.999;
            self.at[i] += self.velocity[i] * dt;
        }
        let [w, x, y, z] = self.turn;
        let [a, b, c] = self.spin.map(|spin| spin * dt * 0.5);
        self.turn = normal([
            w - x * a - y * b - z * c,
            x + w * a + y * c - z * b,
            y + w * b - x * c + z * a,
            z + w * c + x * b - y * a,
        ]);
    }
}

/// The first player's body in a snapshot.
fn player_of(snapshot: &Snapshot) -> Option<(Seat, &EntityState)> {
    (snapshot.entities.iter()).find_map(|body| match body.kind {
        Kind::Avatar(seat) => Some((seat, body)),
        _ => None,
    })
}

/// Goes back to a snapshot of the whole cell and steps to where the client was,
/// as the client of a session with one cell does.
fn correct_all(
    world: &mut SimWorld,
    cell: &Played,
    base: usize,
    back: usize,
) -> Result<(), String> {
    let from = &cell.snapshots[base];
    world
        .restore_from(from, &cell.level)
        .map_err(|error| error.to_string())?;
    let ticks = (from.tick + 1..).zip(&cell.ticks[base..base + back]);
    for (tick, (input, msec)) in ticks {
        world.advance_only(tick, input, *msec, StepReason::Predict);
    }
    Ok(())
}

/// Half the size of the doorway that is put round the player's place, in sim
/// units.
const DOORWAY: f32 = 40.0;

/// The correction that begins `bases` ticks after the starts of the two
/// recordings. With `crosses`, the player goes through a doorway from the first
/// cell into the second one in the middle of the repeated ticks, and comes out
/// where the player of the second recording is.
fn correct_near(
    corrections: &mut Corrections,
    cells: &[Played; 2],
    bases: [usize; 2],
    back: usize,
    crosses: bool,
) -> Result<Corrected, String> {
    let [here, there] = [0, 1].map(|n| &cells[n].snapshots[bases[n]]);
    let middle = &cells[0].snapshots[bases[0] + back / 2];
    let (seat, body) = player_of(here).ok_or("no player in the first recording")?;
    let (_, goes) = player_of(middle).ok_or("the player of the first recording is gone")?;
    let (_, arrives) = player_of(there).ok_or("no player in the second recording")?;
    let mm = |axis: usize| f64::from(goes.position[axis] - arrives.position[axis]) * 1000.0;
    let origin = std::array::from_fn(|axis| mm(axis).round() as i64);
    let ids = [CellId(0), CellId(1)];
    let place = goes.player.as_ref().ok_or("the player has no body")?.origin;
    let gate = Portal::new(PortalSpec {
        id: 1,
        cell_a: ids[0],
        cell_b: ids[1],
        a_to_b_min_units: place.map(|at| at - DOORWAY),
        a_to_b_max_units: place.map(|at| at + DOORWAY),
        b_to_a_min_units: [0.0; 3],
        b_to_a_max_units: [0.0; 3],
        band_half_depth_units: DOORWAY,
        open: true,
    });
    let made = |snapshot: &Snapshot, frame| {
        codec::CellRebuilt::adopted(&codec::Rebuilt::of(snapshot.clone()), frame, None)
    };
    // Both cells are at the same tick, as in one session.
    let mut there = there.clone();
    there.tick = here.tick;
    let here_made = made(here, CellFrame::root(ids[0]));
    let there_made = made(&there, CellFrame::at_mm(ids[1], origin));
    let ticks = &cells[0].ticks[bases[0]..bases[0] + back];
    let ticks: Vec<TickInput> = ticks.iter().map(|(input, _)| input.clone()).collect();
    let plan = Correction {
        cells: [
            (&here_made, &cells[0].level),
            (&there_made, &cells[1].level),
        ],
        gate: crosses.then_some((gate, here.tick + back as u64 / 2)),
        seat,
        own: body.id,
        ticks: &ticks,
    };
    let made = corrections.make(&plan);
    made.ok_or_else(|| "a cell has no world for the player".into())
}

pub fn pilot(
    discovery: &vfs::Discovery,
    space: &Path,
    interior: &Path,
    ping_ms: u64,
    count: usize,
) -> ExitCode {
    // The ticks since the newest snapshot, and a margin of 8.
    let back = (ping_ms * 1000 / TICK_US + 8) as usize;
    let measured = || -> Result<Value, String> {
        let cells = [space, interior]
            .map(|file| play(discovery, file, 6000).map_err(|e| format!("{}: {e}", file.display())));
        let [space, interior] = cells;
        let cells = [space?, interior?];
        if cells.iter().any(|cell| cell.ticks.len() < back + 2) {
            return Err(format!("a recording has under {} ticks", back + 2));
        }
        let mut world = SimWorld::from_snapshot(&cells[0].snapshots[0], cells[0].level.clone())
            .map_err(|error| error.to_string())?;
        let mut spent: [Vec<f64>; 4] = Default::default();
        let mut ship = Rigid {
            at: [0.0; 3],
            turn: [1.0, 0.0, 0.0, 0.0],
            velocity: [0.0; 3],
            spin: [0.0; 3],
        };
        let mut corrections = Corrections::default();
        let (mut crossed, mut stepped) = (0, 0);
        for n in 0..count {
            let bases = cells
                .each_ref()
                .map(|cell| n * 7919 % (cell.ticks.len() - back));
            let (craft, ()) = timed(|| (0..back as u64).for_each(|tick| ship.step(tick)));
            let mut near = |crosses| correct_near(&mut corrections, &cells, bases, back, crosses);
            let stays = near(false)?;
            let goes = near(true)?;
            crossed += usize::from(goes.cell == Some(CellId(1)));
            stepped = stepped.max(stays.entities).max(goes.entities);
            let (whole, done) = timed(|| correct_all(&mut world, &cells[0], bases[0], back));
            done?;
            let all = [craft, stays.us / 1000.0, goes.us / 1000.0, whole];
            for (list, ms) in spent.iter_mut().zip(all) {
                list.push(ms);
            }
        }
        std::hint::black_box(&ship.at);
        let entities = cells.each_ref().map(|cell| {
            let all = cell.snapshots.iter().map(|snapshot| snapshot.entities.len());
            all.max().unwrap_or(0)
        });
        let [craft, stays, goes, whole] = spent.map(times);
        outln!(
            "{count} corrections of {back} ticks ({ping_ms} ms); at most {} and {} entities, of which the client steps at most {stepped}",
            entities[0],
            entities[1]
        );
        outln!("{crossed} of the {count} corrections through a doorway end in the second cell");
        for (name, (middle, slow)) in [
            ("in one cell", stays),
            ("through a doorway", goes),
            ("a craft instead", craft),
            ("with the whole cell", whole),
        ] {
            outln!(
                "{name:22} median {middle:7.3} ms, slowest 1% {slow:7.3} ms; on a weak PC {:7.2} and {:7.2}",
                middle * WEAK_PC,
                slow * WEAK_PC
            );
        }
        let is_fast = |(middle, slow): (f64, f64)| middle * WEAK_PC < 2.0 && slow * WEAK_PC < 4.0;
        Ok(json!({
            "ticks": back, "entities": entities, "stepped": stepped, "crossed": crossed,
            "one_cell_ms": stays, "doorway_ms": goes, "craft_ms": craft, "whole_cell_ms": whole,
            "good": is_fast(stays) && is_fast(goes) && crossed > 0,
        }))
    };
    match measured() {
        Ok(told) => finish("net-pilot", told["good"] == true, told),
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

// ---------------------------------------------------------- snapshot-time

/// The recording's cell with copies of its creatures on a grid, so that it
/// has `count` entities.
fn crowd(cell: &Snapshot, count: usize) -> Result<Snapshot, String> {
    let mut all = cell.clone();
    let thinks = |body: &&EntityState| {
        body.fighter.is_some() && body.sheet.is_some() && !matches!(body.kind, Kind::Avatar(_))
    };
    let models: Vec<EntityState> = cell.entities.iter().filter(thinks).cloned().collect();
    if models.is_empty() {
        return Err("the recording has no creature to copy".into());
    }
    all.entities.truncate(count);
    for n in 0..count.saturating_sub(all.entities.len()) {
        let mut body = models[n % models.len()];
        body.id = (all.take_id()).ok_or("the copies need more ids than there are")?;
        body.position[0] += (n % 70) as f32 * 20.0;
        body.position[1] += (n / 70) as f32 * 20.0;
        all.entities.push(body);
    }
    Ok(all)
}

/// The crowd `tick` ticks later. A third of the creatures has moved in every
/// tick, a third has changed only what seldom changes, and a third stands
/// still.
fn later(crowd: &Snapshot, tick: u64) -> Snapshot {
    let mut all = crowd.clone();
    all.tick += tick;
    for (n, body) in all.entities.iter_mut().enumerate() {
        match n % 3 {
            0 => body.position[0] += tick as f32 * 0.03,
            1 => body.sheet.iter_mut().for_each(|sheet| sheet.max_hp += tick as u16),
            _ => {}
        }
    }
    all
}

/// How long the rows of the recording's creatures are, and how many of them
/// are the same in the next tick.
fn still_rows(snapshots: &[Snapshot]) -> String {
    let (mut rows, mut same_hot, mut same_cold, mut bytes) = (0usize, 0usize, 0usize, [0usize; 2]);
    let mut last = BTreeMap::new();
    for snapshot in snapshots {
        let creatures = snapshot.entities.iter().filter(|body| body.sheet.is_some());
        let now: BTreeMap<u32, EntityPart> = creatures
            .map(|body| (body.id.0, Snapshot::record_parts(body)))
            .collect();
        for (id, row) in &now {
            let Some(before): Option<&EntityPart> = last.get(id) else {
                continue;
            };
            rows += 1;
            same_hot += usize::from(before.hot == row.hot);
            same_cold += usize::from(before.cold == row.cold);
            bytes[0] += row.hot.len();
            bytes[1] += row.cold.len();
        }
        last = now;
    }
    let part = |count: usize| count as f64 / rows.max(1) as f64;
    format!(
        "a creature's row has {:.0} bytes that change often and {:.0} that seldom change; \
         from one tick to the next {:.1}% and {:.1}% of them stay the same",
        part(bytes[0]),
        part(bytes[1]),
        100.0 * part(same_hot),
        100.0 * part(same_cold),
    )
}

/// How many bytes of a cell's differences are for the campaign's state. Every
/// cell of a player has that state, so a change of it is sent once for each
/// cell. The differences are those of a send in every fourth tick to a client
/// that confirmed the snapshot of 8 ticks before.
fn campaign_bytes(snapshots: &[Snapshot]) -> String {
    let (mut sends, mut all, mut without) = (0, 0, 0);
    for ticks in snapshots.windows(9).step_by(4) {
        let (old, now) = (&ticks[0], &ticks[8]);
        let base = old.split();
        let sent = |now: &Snapshot| {
            let mut exact = Vec::new();
            codec::encode(Some(&base), &now.split(), &mut exact);
            codec::pack(&exact).len()
        };
        sends += 1;
        all += sent(now);
        let mut quiet = now.clone();
        quiet.time_ms = old.time_ms;
        quiet.stash.clone_from(&old.stash);
        quiet.goods.clone_from(&old.goods);
        quiet.progress.clone_from(&old.progress);
        quiet.personas.clone_from(&old.personas);
        quiet.roster.clone_from(&old.roster);
        quiet.lost = old.lost;
        quiet.paused_by = old.paused_by;
        quiet.ready.clone_from(&old.ready);
        quiet.kept.clone_from(&old.kept);
        quiet.leading = old.leading;
        quiet.solo = old.solo;
        quiet.waiting.clone_from(&old.waiting);
        quiet.damage_taken = old.damage_taken;
        quiet.cheats.clone_from(&old.cheats);
        quiet.mod_kv.clone_from(&old.mod_kv);
        without += sent(&quiet);
    }
    format!(
        "{sends} differences of a cell have {all} bytes, and {} of them ({:.2}%) are the campaign's state",
        all - without,
        100.0 * (all - without) as f64 / all.max(1) as f64
    )
}

/// The first three steps in one form: the milliseconds to split a snapshot, to
/// encode it for one receiver and for eight, and to rebuild it, and the
/// snapshot that a client has then.
type Steps = Result<([f64; 4], Arc<Snapshot>), String>;
type TakesSteps<'a> = &'a dyn Fn(&Snapshot) -> Steps;

/// The three steps as a session with one active cell does them.
fn classic_steps(now: &Snapshot, old: &codec::Stepped) -> Steps {
    let (split, stepped) = timed(|| codec::Stepped::new(now));
    let encode = || {
        let mut frame = Vec::new();
        codec::encode_frame(1, &stepped, Some(old), &mut frame);
        frame
    };
    let (one, frame) = timed(encode);
    let (eight, _) = timed(|| (0..8).map(|_| encode().len()).sum::<usize>());
    let (join, rebuilt) = timed(|| codec::decode_frame(&frame, Some(old.parts())));
    let rebuilt = rebuilt.map_err(|error| error.to_string())?;
    Ok(([split, one, eight, join], rebuilt.snapshot))
}

/// The three steps as a session with several active cells does them. The
/// receivers have the same baseline, and a different row waits for each of
/// them. Their views are part of the encoding.
fn cell_steps(now: &Snapshot, old: &codec::CellRebuilt) -> Steps {
    let base = &old.state;
    let (split, state) =
        timed(|| codec::CellState::stepped(now, base.frame.clone(), Some(base)));
    let rows = state.parts.entities.len();
    let encode = |receivers: usize| {
        let views: Vec<codec::CellState> = (0..receivers)
            .map(|waits| {
                let picks: Vec<codec::Pick> = (0..rows)
                    .map(|at| match at == waits * 3 {
                        true => codec::Pick::Kept(at),
                        false => codec::Pick::Now(at),
                    })
                    .collect();
                state.view(Some(base), &picks, None)
            })
            .collect();
        let mut cache = codec::RowCache::default();
        let send = |view| {
            let mut out = Vec::new();
            codec::encode_state(view, Some(base), &mut cache, &mut out);
            out
        };
        let sent = views.iter().map(send).collect::<Vec<_>>();
        (views, sent)
    };
    let (one, _) = timed(|| encode(1));
    let (eight, (views, mut sent)) = timed(|| encode(8));
    let mut sent = sent.swap_remove(0);
    let none = TickInput::default();
    msg::put_cell_seats(&mut sent, &none, &none, None, views[0].waiting());
    let (join, rebuilt) = timed(|| {
        let read = msg::Payload::read_cell(1, now.tick, &sent).map_err(|error| error.to_string())?;
        let (_, waiting) = (read.read_behind(&none)).map_err(|error| error.to_string())?;
        codec::rebuild_state(old.frame.id.0, &read.header, read.packed, Some(old), &waiting)
            .map_err(|error| error.to_string())
    });
    Ok(([split, one, eight, join], rebuilt?.snapshot))
}

pub fn snapshot_time(
    discovery: &vfs::Discovery,
    recording: &Path,
    counts: &[usize],
    rounds: usize,
) -> ExitCode {
    const BACK: u64 = 16;
    let measured = || -> Result<(bool, Vec<Value>), String> {
        let mut good = true;
        let mut told = Vec::new();
        let cell = play(discovery, recording, 200)?;
        let base = cell.snapshots.last().ok_or("an empty recording")?;
        let level = &cell.level;
        let rows = still_rows(&cell.snapshots);
        outln!("{rows}");
        outln!("{}", campaign_bytes(&cell.snapshots));
        outln!("milliseconds, median (slowest 1%), with one active cell and with several");
        outln!(
            "entities  creatures  cells     1 split       2 encode      2 for eight   3 rebuild     4 restore     together"
        );
        for &count in counts {
            let crowd = crowd(base, count)?;
            let creatures = crowd.entities.iter().filter(|body| body.sheet.is_some()).count();
            let mut world = SimWorld::from_snapshot(&crowd, level.clone())
                .map_err(|error| error.to_string())?;
            let classic = codec::Stepped::new(&crowd);
            let frame = CellFrame::at_mm(CellId(0), [0; 3]);
            let several = codec::Rebuilt::of(crowd.clone());
            let several = codec::CellRebuilt::adopted(&several, frame, None);
            let one = |now: &Snapshot| classic_steps(now, &classic);
            let many = |now: &Snapshot| cell_steps(now, &several);
            let forms: [(&str, TakesSteps); 2] = [("one", &one), ("several", &many)];
            let mut spent: [[Vec<f64>; 6]; 2] = Default::default();
            for round in 0..rounds {
                let now = later(&crowd, BACK + round as u64 % 3);
                for ((_, steps), spent) in forms.iter().zip(&mut spent) {
                    let ([split, one, eight, join], rebuilt) = steps(&now)?;
                    let (restore, done) = timed(|| world.restore_from(&rebuilt, level));
                    done.map_err(|error| error.to_string())?;
                    let all = [split, one, eight, join, restore, split + one + join + restore];
                    for (list, ms) in spent.iter_mut().zip(all) {
                        list.push(ms);
                    }
                }
            }
            for ((form, _), spent) in forms.iter().zip(spent) {
                let spent = spent.map(times);
                let row: String = (spent.iter())
                    .map(|(middle, slow)| format!("{:14}", format!("{middle:.3} ({slow:.3})")))
                    .collect();
                outln!("{count:8}  {creatures:9}  {form:8}  {row}");
                let together = spent[5].0;
                if count == 1000 {
                    good = together < 1.0;
                }
                told.push(json!({
                    "entities": count, "creatures": creatures, "cells": form, "ms": spent,
                    "weak_pc_ms": together * WEAK_PC,
                }));
            }
        }
        Ok((good, told))
    };
    match measured() {
        Ok((good, rows)) => finish("net-snapshot-time", good, json!({ "rows": rows })),
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

// -------------------------------------------------------------- host-time

/// The encoding for 8 players takes at most so many times as long as for one,
/// or at most so many microseconds more. With few creatures the time for one
/// player is so short that only the difference matters.
const MOST_TIMES: f64 = 2.5;
const MOST_MORE_US: f64 = 100.0;

/// Plays two sessions for each number of creatures, one with a single player
/// and one with eight, and reports the times of the host.
pub fn host_time(creatures: &[u32]) -> ExitCode {
    outln!("microseconds, median (slowest 1%)");
    outln!("creatures  players  sends  step              interest          encoding");
    let mut good = true;
    let mut told = Vec::new();
    for &creatures in creatures {
        let both = universe_host::probes::PLAYERS
            .map(|players| universe_host::probes::host_time(creatures, players));
        for one in &both {
            let row: String = [one.step, one.interest, one.encode]
                .map(|[median, slow]| format!("{:18}", format!("{median:.0} ({slow:.0})")))
                .concat();
            outln!("{creatures:9}  {:7}  {:5}  {row}", one.players, one.sends);
            told.push(json!({
                "creatures": creatures, "players": one.players, "sends": one.sends,
                "step_us": one.step, "interest_us": one.interest, "encode_us": one.encode,
            }));
        }
        let [one, eight] = both.map(|one| one.encode[0]);
        outln!(
            "           the encoding for eight players takes {:.2} times as long, {:.0} us more",
            eight / one,
            eight - one
        );
        good &= eight <= one * MOST_TIMES || eight - one <= MOST_MORE_US;
    }
    finish("net-host-time", good, json!({ "rows": told }))
}

// ----------------------------------------------------------------- places

/// The slowest 1% of the ticks take less than a tick may last.
const MOST_TICK_US: f64 = 8_000.0;

/// Plays a session with one player in each of `modules`, and reports what the
/// host takes for a tick.
pub fn places(
    discovery: &vfs::Discovery,
    game: &str,
    modules: &[String],
    plan: &universe_host::probes::Plan,
) -> ExitCode {
    let planned = || -> Result<Vec<Level>, String> {
        let installer = Installers::default().get(discovery, game)?;
        let seats = modules.len() as u8;
        let level = |module: &String| {
            let request = installer.request(module, None, seats).with_players(1);
            Ok(installer.prepare(&request, false)?.plan.level)
        };
        modules.iter().map(level).collect()
    };
    let levels = match planned() {
        Ok(levels) => levels,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let took = universe_host::probes::places(&levels, plan);
    outln!("module      alive  fighting  entities");
    for (module, place) in modules.iter().zip(&took.places) {
        outln!(
            "{module:10}  {:5}  {:8}  {:8}",
            place.alive,
            place.fighting,
            place.entities
        );
    }
    let rows = [
        ("step", took.step),
        ("interest", took.interest),
        ("step and interest", took.tick),
        ("encoding of a send", took.encode),
    ];
    outln!("{} ticks, microseconds, median (slowest 1%)", took.ticks);
    for (name, [median, slow]) in rows {
        outln!("{name:18}  {median:6.0} ({slow:.0})");
    }
    outln!(
        "the slowest tick took {:.0}, {} ticks took over {MOST_TICK_US}, the session was {:.1} ms behind at most",
        took.slowest,
        took.over_8_ms,
        took.behind.as_secs_f64() * 1e3
    );
    for fault in &took.faults {
        outln!("fault: {fault}");
    }
    let good = took.tick[1] < MOST_TICK_US && took.faults.is_empty();
    let told = json!({
        "modules": modules, "ticks": took.ticks, "tick_us": took.tick,
        "slowest_us": took.slowest, "over_8_ms": took.over_8_ms, "faults": took.faults,
    });
    finish("net-places", good, told)
}

fn finish(kind: &str, good: bool, told: Value) -> ExitCode {
    outln!("{}", if good { "passed" } else { "the limit is not met" });
    crate::run_files::write_facts(json!({ "kind": kind, "good": good, "told": told }));
    if good {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
