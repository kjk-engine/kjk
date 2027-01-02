//! The evidence for the crafts that a player only sees (`drawn`), part of `kjk net probes`. The
//! ships of a fight fly in circles and fire. They go through the real encoder to one client that
//! loses packets, and what the client shows is compared with where the ships were.

use std::collections::BTreeMap;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;

use sim::craft::{CraftBody, CraftPilot, CraftShot, CraftState, RigidState};
use sim::interest::Drawn;
use sim::{
    CellFrame, CellId, CellKind, CraftPos, DetQuat, InternId, Level, SimId, SimRng, SimWorld,
    Snapshot, TickInput, WorldConfig,
};

use super::drawn::{Crafts, Tracks, Turns, choose, read};
use super::msg::{Payload, put_cell_seats};
use crate::codec::{
    CELL_RING, CellRebuilt, CellState, ClientRing, Pick, RowCache, encode_state, rebuild_state,
};
use crate::probes::{Probes, mutate, quietly};

const CELL: CellId = CellId(5);
const EPOCH: u16 = 1;
/// The number of the first ship. No other entity of the probes has such a high one.
const FIRST: u32 = 50_000_000;
/// How many of the ships go as they are, as in `sim::interest`.
const EXACT: u32 = 8;
/// A send goes in every second tick, 62.5 times in a second.
const TICKS: u64 = 2;
const SENDS_A_SECOND: f64 = 62.5;
/// The client's newest snapshot is at least so many ticks old when the host builds on it. That
/// is the way there and back with a delay of 128 ms.
const BACK: u64 = 16;
/// One of so many sends is lost.
const LOST: u32 = 20;
/// The bytes for these ships and their shots in a send over a fast link.
const ROOM: usize = 1_400;
/// How long a shot flies, in ticks.
const FLIES: u64 = 250;
/// Damaged lists of places that a client reads.
const DAMAGED: u64 = 1_000_000;

pub(crate) fn probes() -> Probes {
    let mut probes = Probes::default();
    // The limits of the design in thousands of bytes per second.
    for (ships, most) in [(64, 100.0), (300, 150.0)] {
        fight_of(&mut probes, ships, most);
    }
    little_room(&mut probes);
    damaged(&mut probes);
    probes
}

/// Where the ship `nth` is at the time `s`, in seconds.
fn ship_at(nth: u32, s: f64) -> RigidState {
    let nth = f64::from(nth);
    // One ship of eight is in another fight 12 km away.
    let is_far = nth % 8.0 == 7.0;
    let radius = 600.0 + 45.0 * (nth % 20.0) + if is_far { 900.0 } else { 0.0 };
    let speed = 120.0 + 10.0 * (nth % 12.0);
    let turn = speed / radius;
    let (sin, cos) = (turn * s + nth).sin_cos();
    let middle = [
        (nth * 37.0 % 50.0) * 60.0 - 1_500.0 + if is_far { 12_000.0 } else { 0.0 },
        (nth * 23.0 % 50.0) * 60.0 - 1_500.0,
        (nth * 11.0 % 20.0) * 40.0 - 400.0,
    ];
    let at = [
        middle[0] + radius * cos,
        middle[1] + radius * sin,
        middle[2] + 0.2 * radius * sin,
    ];
    let (half_sin, half_cos) = ((turn * s + nth) / 2.0 + std::f64::consts::FRAC_PI_4).sin_cos();
    RigidState {
        pos: CraftPos::from_metres(at).expect("the fight is small"),
        rot: DetQuat::about([0.0, 0.0, 1.0], half_sin, half_cos),
        vel: [-speed * sin, speed * cos, 0.2 * speed * cos].map(|part| part as f32),
        spin: [0.0, 0.0, turn as f32],
    }
}

fn seconds(tick: u64) -> f64 {
    tick as f64 * 0.008
}

fn id_of(nth: u32) -> SimId {
    SimId(FIRST + nth)
}

fn craft(nth: u32, ships: u32, tick: u64) -> CraftState {
    let mut body = CraftBody::new(
        InternId::of("probe:vehicle/ship"),
        InternId::of("probe:tuning/ship"),
        ship_at(nth, seconds(tick)),
    );
    body.control.translate[0] = 100;
    // A handling model writes its own numbers in every tick.
    let mut model = SimRng::new(tick, u64::from(nth));
    for group in body.model[..16].as_chunks_mut::<4>().0 {
        *group = model.next_u32().to_le_bytes();
    }
    // Every ship looks for another target after 4 seconds.
    let looks = (tick / 500) as u32 + nth;
    let pilot = CraftPilot {
        target: Some(id_of((nth + 1 + looks % 7) % ships)),
        ..CraftPilot::new(InternId::of("probe:pilot/regular"), 1)
    };
    CraftState {
        body: Some(body),
        pilot: Some(pilot),
        ..CraftState::default()
    }
}

/// The shots in the air. A ship fires 4 times in a second for a third of the time, which is about
/// 85 shots in a second with 64 ships.
fn shots(ships: u32, tick: u64) -> Vec<CraftShot> {
    let mut shots = Vec::new();
    for then in tick.saturating_sub(FLIES)..=tick {
        for nth in 0..ships {
            let own = then + u64::from(nth) * 7;
            if own % 31 != 0 || own / 31 % 12 >= 4 {
                continue;
            }
            let ship = ship_at(nth, seconds(then));
            shots.push(CraftShot {
                kind: InternId::of("probe:shot/laser"),
                shooter: id_of(nth),
                gun: 1 + (own / 31 % 2) as u8,
                gunner: None,
                from: ship.pos,
                vel: ship.vel.map(|part| part * 6.0),
                start_ms: then * 8,
                lag_ms: 0,
                count: 1,
            });
        }
    }
    shots
}

/// Puts `ships` ships that fight into `snapshot`, with their shots.
pub(crate) fn fight(snapshot: &mut Snapshot, ships: u32) {
    let tick = snapshot.tick;
    snapshot.crafts = (0..ships)
        .map(|nth| (id_of(nth), craft(nth, ships, tick)))
        .collect();
    snapshot.shots = shots(ships, tick);
}

/// What the player only sees of `ships` ships.
fn only_seen(snapshot: &Snapshot) -> Vec<Drawn> {
    let others = snapshot
        .crafts
        .iter()
        .filter(|(id, _)| id.0 >= FIRST + EXACT);
    others
        .map(|(id, craft)| Drawn {
            id: *id,
            is_far: place(craft).iter().any(|way| way.abs() > 8_000.0),
        })
        .collect()
}

fn place(craft: &CraftState) -> [f64; 3] {
    craft.body.map_or([0.0; 3], |craft| craft.body.pos.metres())
}

/// A host and one client.
struct Line {
    world: Snapshot,
    frame: Arc<[u8]>,
    views: BTreeMap<u64, CellState>,
    last: Option<CellState>,
    turns: Turns,
    ring: ClientRing<CellRebuilt>,
    tracks: Tracks,
}

/// One send. The bytes of the places are a part of the bytes.
struct Sent {
    bytes: usize,
    places: usize,
    real: Snapshot,
    drawn: Vec<Drawn>,
    /// None when the send was lost.
    made: Option<CellRebuilt>,
}

impl Line {
    fn new() -> Line {
        let world = SimWorld::new(WorldConfig::one_seat(), Level::arena());
        let frame = CellFrame::root(CELL).of_kind(CellKind::Space);
        Line {
            world: world.expect("the arena").snapshot(),
            frame: sim::cell_frame_bytes(&frame).into(),
            views: BTreeMap::new(),
            last: None,
            turns: Turns::default(),
            ring: ClientRing::new(EPOCH, CELL_RING),
            tracks: Tracks::default(),
        }
    }

    /// The world of `tick` goes to the client.
    fn send(&mut self, ships: u32, tick: u64, room: usize, is_lost: bool) -> Result<Sent, String> {
        let mut real = self.world.clone();
        (real.tick, real.time_ms) = (tick, tick * 8);
        fight(&mut real, ships);
        let now = CellState::stepped(&real, self.frame.clone(), self.last.as_ref());
        self.last = Some(now.clone());
        let drawn = only_seen(&real);
        let known = tick.saturating_sub(BACK);
        let base = self.ring.around(known).0.map(|made| made.state.tick);
        let base = base.and_then(|tick| self.views.get(&tick));
        let mut left = room;
        let crafts = Crafts {
            now: &now.parts.crafts,
            base,
            drawn: &drawn,
            shots: &real.shots,
            time_ms: real.time_ms,
            turns: &mut self.turns,
        };
        let chosen = choose(crafts, &mut left);
        let rows: Vec<Pick> = (0..now.parts.entities.len()).map(Pick::Now).collect();
        let some = (&chosen.picks[..], chosen.shots.as_deref());
        let view = now.view_drawn(base, &rows, some, None);
        let mut bytes = Vec::new();
        encode_state(&view, base, &mut RowCache::default(), &mut bytes);
        let nobody = TickInput::default();
        put_cell_seats(
            &mut bytes,
            &nobody,
            &nobody,
            None,
            view.waiting(),
            &chosen.places,
        );
        let made = match is_lost {
            true => None,
            false => Some(self.receive(tick, &bytes)?),
        };
        if made
            .as_ref()
            .is_some_and(|made| made.state.parts != view.parts)
        {
            return Err(format!("another state in tick {tick}"));
        }
        self.views.insert(tick, view);
        self.views.retain(|at, _| at + 200 > tick);
        Ok(Sent {
            bytes: bytes.len(),
            places: chosen.places.len(),
            real,
            drawn,
            made,
        })
    }

    fn receive(&mut self, tick: u64, bytes: &[u8]) -> Result<CellRebuilt, String> {
        let wrong = |why: &dyn std::fmt::Debug| format!("tick {tick}: {why:?}");
        let payload = Payload::read_cell(EPOCH, tick, bytes).map_err(|why| wrong(&why))?;
        let (_, waiting, places) =
            (payload.read_all(&TickInput::default())).map_err(|why| wrong(&why))?;
        let places = read(places).map_err(|why| wrong(&why))?;
        let base = payload.header.baseline.and_then(|tick| self.ring.get(tick));
        let base = base.cloned();
        let (header, packed) = (&payload.header, payload.packed);
        let mut made = rebuild_state(CELL.0, header, packed, base.as_ref(), &waiting)
            .map_err(|why| wrong(&why))?;
        self.tracks =
            (self.tracks.follow(&mut made, base.as_ref(), &places)).map_err(|why| wrong(&why))?;
        let made = self.ring.keep_cell(made).map_err(|why| wrong(&why))?;
        Ok(made.clone())
    }
}

/// How far the ships that a client shows are from the real ones.
#[derive(Default)]
struct Off {
    /// The most metres of a ship that is near and of one that is far.
    most_m: [f64; 2],
    sum_m: f64,
    count: u32,
    /// The most that a ship is turned away from the real one, in radians.
    most_turn: f64,
    /// Ships that go as they are and were not the host's own.
    not_exact: u32,
    /// Snapshots whose part for the prediction has other ships than the client shows.
    predicts_others: u32,
    shots: ShotsOff,
}

/// How the shots that a client shows differ from the real ones.
#[derive(Default)]
struct ShotsOff {
    /// The shots of ships that the player only sees, over all snapshots, and how many of them
    /// the client did not show although they were in the air for `LATE_MS`.
    count: u32,
    missing: u32,
    /// Shots that the client still showed `LATE_MS` after their end.
    ghosts: u32,
    /// The most metres between a shot and the real one.
    most_m: f64,
}

/// By then the client was sent a new shot twice, and was told several times of one that ended.
const LATE_MS: u64 = 250;

impl ShotsOff {
    /// `is_seen` says whether the player only sees a ship. Returns how many of the other ships'
    /// shots are not as the host has them.
    fn look(&mut self, shown: &Snapshot, real: &Snapshot, is_seen: impl Fn(SimId) -> bool) -> u32 {
        let name = |shot: &CraftShot| (shot.shooter, shot.gun, shot.start_ms);
        let by_name = |world: &Snapshot| -> BTreeMap<_, CraftShot> {
            world.shots.iter().map(|shot| (name(shot), *shot)).collect()
        };
        let (shown, there) = (by_name(shown), by_name(real));
        let now = real.time_ms;
        let mut not_exact = 0;
        for (name, shot) in &there {
            let found = shown.get(name);
            if !is_seen(shot.shooter) {
                not_exact += u32::from(found != Some(shot));
                continue;
            }
            self.count += 1;
            let Some(found) = found else {
                self.missing += u32::from(shot.start_ms + LATE_MS < now);
                continue;
            };
            if let (Some(a), Some(b)) = (found.at(now), shot.at(now)) {
                let way = a.minus(b).map(f64::from);
                let off = way.iter().map(|part| part * part).sum::<f64>().sqrt();
                self.most_m = self.most_m.max(off);
            }
        }
        let ended = |shot: &&CraftShot| shot.start_ms + FLIES * 8 + LATE_MS < now;
        self.ghosts += shown.values().filter(ended).count() as u32;
        not_exact
    }

    /// Two sends of a shot can both be lost.
    fn is_right(&self) -> bool {
        self.count > 0 && self.missing * 50 < self.count && self.ghosts == 0 && self.most_m < 0.5
    }
}

impl Off {
    fn look(&mut self, sent: &Sent) {
        let Some(made) = &sent.made else { return };
        for ((id, shown), (_, real)) in made.shown.crafts.iter().zip(&sent.real.crafts) {
            let seen = sent.drawn.binary_search_by_key(id, |craft| craft.id);
            let Ok(at) = seen else {
                self.not_exact += u32::from(shown != real);
                continue;
            };
            let [a, b] = [place(shown), place(real)];
            let way: f64 = (0..3).map(|axis| (a[axis] - b[axis]).powi(2)).sum();
            let most = &mut self.most_m[usize::from(sent.drawn[at].is_far)];
            *most = most.max(way.sqrt());
            self.sum_m += way.sqrt();
            self.count += 1;
            if let (Some(shown), Some(real)) = (&shown.body, &real.body) {
                self.most_turn = self.most_turn.max(shown.body.rot.apart(real.body.rot));
            }
        }
        let is_seen = |id| sent.drawn.iter().any(|craft| craft.id == id);
        self.not_exact += self.shots.look(&made.shown, &sent.real, is_seen);
        let near = made.near(None, Some([0.0; 3]), made.frame.moved_steps);
        self.predicts_others += u32::from(near.crafts != made.shown.crafts);
    }

    fn is_right(&self, most_m: [f64; 2]) -> bool {
        self.most_m[0] < most_m[0]
            && self.most_m[1] < most_m[1]
            && self.most_turn < 0.2
            && self.not_exact == 0
            && self.predicts_others == 0
            && self.count > 0
    }

    fn said(&self) -> String {
        format!(
            "a ship was {:.2} m off on average, at most {:.2} m within 8 km and {:.2} m farther away, and turned by at most {:.1} degrees; exact ships and shots that differed: {}; predictions with other ships: {}; of {} shots of the other ships {} were missing, {} were there after their end, and a shot was at most {:.2} m off",
            self.sum_m / f64::from(self.count.max(1)),
            self.most_m[0],
            self.most_m[1],
            self.most_turn.to_degrees(),
            self.not_exact,
            self.predicts_others,
            self.shots.count,
            self.shots.missing,
            self.shots.ghosts,
            self.shots.most_m
        )
    }
}

/// `ships` ships fight for 8 seconds. `most` is the limit in KB/s.
fn fight_of(probes: &mut Probes, ships: u32, most: f64) {
    let mut rng = SimRng::new(76, u64::from(ships));
    let mut line = Line::new();
    let mut off = Off::default();
    let (mut bytes, mut places, mut sends, mut fired) = (0, 0, 0u32, 0);
    let mut wrong = None;
    for send in 0..500u64 {
        // The shots of the first two seconds fill the air. They do not count.
        let tick = FLIES + send * TICKS;
        let is_lost = send > 20 && rng.below(LOST) == 0;
        match line.send(ships, tick, ROOM, is_lost) {
            Ok(sent) => {
                // The first ones are keyframes.
                if send >= 40 {
                    bytes += sent.bytes;
                    places += sent.places;
                    sends += 1;
                    let is_new = |shot: &&CraftShot| shot.start_ms + 16 > sent.real.time_ms;
                    fired += sent.real.shots.iter().filter(is_new).count();
                    off.look(&sent);
                }
            }
            Err(why) => {
                wrong = Some(why);
                break;
            }
        }
    }
    let a_second = |count: usize| count as f64 * SENDS_A_SECOND / f64::from(sends.max(1));
    let rate = a_second(bytes) / 1_000.0;
    probes.measure(&format!("far ships: {ships} ships"), rate, "KB/s");
    probes.check(
        &format!("far ships: a fight of {ships} ships"),
        &format!("less than {most:.0} KB/s for one player with 5% loss, and no ship that the player only sees is far from its real place, and neither are its shots"),
        wrong.is_none() && rate < most && off.is_right([4.0, 12.0]) && off.shots.is_right(),
        format!(
            "{rate:.1} KB/s, {:.1} of them for places, with {:.0} shots in a second; {}; wrong: {wrong:?}",
            a_second(places) / 1_000.0,
            a_second(fired),
            off.said()
        ),
    );
}

/// The link has room for only a few of the ships, or for none.
fn little_room(probes: &mut Probes) {
    const SHIPS: u32 = 64;
    let mut said = Vec::new();
    let mut is_right = true;
    for room in [0, 100, ROOM] {
        let mut line = Line::new();
        let mut off = Off::default();
        // How many sends each ship waited for its place, and the most.
        let mut waited: BTreeMap<SimId, u32> = BTreeMap::new();
        let (mut longest, mut most_bytes, mut wrong) = (0, 0, None);
        for send in 0..400u64 {
            let sent = match line.send(SHIPS, FLIES + send * TICKS, room, false) {
                Ok(sent) => sent,
                Err(why) => {
                    wrong = Some(why);
                    break;
                }
            };
            if send < 40 {
                continue;
            }
            most_bytes = most_bytes.max(sent.places);
            off.look(&sent);
            let Some(made) = &sent.made else { continue };
            for craft in &sent.drawn {
                let at = made
                    .shown
                    .crafts
                    .binary_search_by_key(&craft.id, |(id, _)| *id);
                let is_new = at.is_ok_and(|at| {
                    let [a, b] = [&made.shown, &sent.real].map(|world| place(&world.crafts[at].1));
                    (0..3).all(|axis| (a[axis] - b[axis]).abs() <= 0.5 / 64.0 + 1e-3)
                });
                let waited = waited.entry(craft.id).or_default();
                *waited = if is_new { 0 } else { *waited + 1 };
                longest = longest.max(*waited);
            }
        }
        // Without room at most 8 ships go in a send, and each after one second. Shots get no more
        // than half of the room.
        let fits = most_bytes <= room.max(room / 2 + 8 * 13) + 1;
        let shots = if room == ROOM {
            off.shots.is_right()
        } else {
            off.shots.ghosts == 0
        };
        is_right &= wrong.is_none() && off.not_exact == 0 && fits && longest <= 75 && shots;
        said.push(format!(
            "{room} bytes: at most {most_bytes} bytes of places, a ship waited {longest} sends at most, {}, wrong: {wrong:?}",
            off.said()
        ));
    }
    probes.check(
        "far ships: a link with little room",
        "the ships that the player only sees get fewer places, each of them still about once in a second, and the other ships stay exact",
        is_right,
        said.join("; "),
    );
}

/// A client reads damaged places.
fn damaged(probes: &mut Probes) {
    let mut line = Line::new();
    let mut found = None;
    for send in 0..60u64 {
        let tracks = line.tracks.clone();
        let Ok(sent) = line.send(64, FLIES + send * TICKS, ROOM, false) else {
            break;
        };
        if let Some(made) = sent.made.filter(|_| sent.places > 200) {
            found = Some((made, tracks));
        }
    }
    let mut rng = SimRng::new(77, 0);
    let (mut panics, mut taken) = (0, 0);
    if let Some((made, tracks)) = &found {
        // Two places by hand: the first ship that is only seen, and the third one after it.
        let mut right = vec![2, EXACT as u8];
        right.extend([7; 12]);
        right.push(2);
        right.extend([9; 12]);
        // The same with a shot of the first of these ships, and with the numbers of the shots that
        // are still there.
        let mut shots = right.clone();
        shots.push(1);
        shots.extend([5; 8]);
        shots.extend([1, 3, 0, EXACT as u8, 1, 16]);
        shots.extend([7; 14]);
        shots.extend([2, 0, 6]);
        let corpus = [right, shots];
        let mut bytes = Vec::new();
        for _ in 0..DAMAGED {
            mutate(&mut rng, &corpus, &mut bytes);
            let follow = AssertUnwindSafe(|| {
                let places = read(&bytes).ok()?;
                let mut made = made.clone();
                tracks.follow(&mut made, None, &places).ok()
            });
            match quietly(follow) {
                Ok(done) => taken += u32::from(done.is_some()),
                Err(_) => panics += 1,
            }
        }
    }
    probes.check(
        "far ships: damaged places",
        "a client never panics",
        found.is_some() && panics == 0 && taken > 0,
        format!("{DAMAGED} inputs, {taken} read, {panics} panics"),
    );
}
