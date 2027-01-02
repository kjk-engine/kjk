//! Crafts that a player only sees, in a session with several active cells.
//!
//! The host names them for each player (`sim::interest::CellInterest::drawn`). The player's
//! client never moves these crafts ahead, and the host decides every hit, so a rounded place is
//! enough. In a fight of 300 ships their exact bodies would need more than 1 MB/s.
//!
//! In the view of such a player the craft keeps the body that it has in the base
//! (`codec::CraftPick::Drawn`), so the difference has nothing about it, and the check still
//! covers what the client has. The craft's place goes behind the check:
//!
//! ```text
//! places = varint(count), then for each varint(gap) and 12 bytes
//! gap    = the place of the craft in the list of the view, from the one after the last
//! bytes  = 3 x 20 bits   how far it is from the kept body, in steps of 1/64 m
//!          32 bits       its rotation
//!          4 bits        how far its engines are open, and whether they boost
//! ```
//!
//! Behind the places come the shots of these crafts (`far_shots`). There are no bytes at all when
//! neither a place nor a shot goes.
//!
//! ```text
//! within 8 km     every 3rd send, 21 times in a second
//! farther away    every 12th send, 5 times in a second
//! the first 3     every send
//! ```
//!
//! What else a craft has, such as its shields, its hull and its seats, goes when it changed, at
//! most every `REST_SENDS` sends. The body itself goes only when the craft has stopped, when it
//! is too far from the kept body, and when it lands or docks.
//!
//! Each send has a limit for all of this (`Room`). When it is short, the crafts that have waited
//! longest for their time go first, so these crafts lose detail before anything else does. After
//! `MOST_SENDS` a craft goes even when there is no room.
//!
//! The client keeps the last place that it knows of each craft, how fast it was there, and how its
//! speed changed (`Tracks`). From this it works out where the craft is at each snapshot.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::sync::Arc;

use sim::craft::{CraftBody, CraftShot, CraftState, RigidState, vehicle_buttons};
use sim::interest::Drawn;
use sim::{DetQuat, EntityPart, Kind, SimId, Snapshot};

use super::far_shots::{Flying, Shots, Told};
use crate::codec::{CellRebuilt, CellState, CraftPick};
use crate::wire::{Reader, WireError, put_varint};

/// The bytes of a place without the number of its craft.
const PLACE: usize = 12;
/// How many steps of a place are one metre.
const STEPS_PER_M: f32 = 64.0;
/// The bits of a place on one axis, and the farthest that a craft can be from its kept body, in
/// steps. That is 8 km.
const AXIS_BITS: u32 = 20;
const MOST_STEPS: f32 = (1 << (AXIS_BITS - 1)) as f32 - 1.0;
/// The bits of each of the three numbers of a rotation.
const TURN_BITS: u32 = 10;
/// The highest number of the engines' lever in a place.
const MOST_LEVER: u8 = 7;

/// How many sends a craft waits for its place, near and far.
const NEAR_SENDS: u8 = 3;
const FAR_SENDS: u8 = 12;
/// How many sends the other components of a craft wait at least. That is half a second.
const REST_SENDS: u8 = 31;
/// The client can have the body of a craft from a keyframe that is older than what it moves a craft
/// on. So the first places of a craft go one send after the other, in case that one is lost.
const FIRST_PLACES: u8 = 3;
/// After so many sends a craft goes even when there is no room, and how many such crafts one send
/// has at most. That is one second.
const MOST_SENDS: u8 = 62;
const MOST_LATE: usize = 8;

/// In how many sends in a row a craft that a player only sees did not go, by rising number, and
/// the shots of these crafts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Turns {
    crafts: Vec<Turn>,
    shots: Shots,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Turn {
    id: SimId,
    /// Its place, and its other components.
    place: u8,
    rest: u8,
    /// How many of its first places (`FIRST_PLACES`) have still to go.
    first: u8,
}

/// The crafts of one cell for one player's send.
pub struct Crafts<'a> {
    pub now: &'a [EntityPart],
    pub base: Option<&'a CellState>,
    /// The crafts that the player only sees, by rising number.
    pub drawn: &'a [Drawn],
    /// All shots of the cell, and its time.
    pub shots: &'a [CraftShot],
    pub time_ms: u64,
    pub turns: &'a mut Turns,
}

/// What a player is sent of the crafts of a cell.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Chosen {
    /// One for each craft, or none when all of them go as they are.
    pub picks: Vec<CraftPick>,
    /// The places in the list of the shots that go in the state, or None when all of them do.
    pub shots: Option<Vec<usize>>,
    /// The places of the crafts that are only seen, and their shots, as they go to the client.
    pub places: Vec<u8>,
}

/// How a craft that a player only sees could go now.
struct Candidate {
    at: usize,
    /// How many times the craft has waited longer than it should. It is in 64th parts.
    late: u32,
    bytes: usize,
    must: bool,
    /// The bytes of its place, when that is due.
    place: Option<[u8; PLACE]>,
    /// What goes of the craft itself.
    pick: CraftPick,
}

/// Chooses what goes of each craft. `room` are the most bytes for the crafts that the player only
/// sees. What was used is taken from it. The shots of these crafts get at most half of it.
pub fn choose(crafts: Crafts<'_>, room: &mut usize) -> Chosen {
    let Crafts {
        now,
        base,
        drawn,
        shots,
        time_ms,
        turns,
    } = crafts;
    let earlier = std::mem::take(&mut turns.crafts);
    let is_idle = drawn.is_empty() && turns.shots.is_idle();
    let Some(base) = base.filter(|_| !is_idle) else {
        let mut told = Vec::new();
        turns.shots.end(&mut told);
        return Chosen {
            places: behind(Vec::new(), &told),
            ..Chosen::default()
        };
    };
    let row_of = |id: SimId| now.binary_search_by_key(&id, |row| row.id).ok();
    let exact_shots = turns.shots.sort(shots, |id| {
        drawn.binary_search_by_key(&id, |craft| craft.id).is_ok() && row_of(id).is_some()
    });
    let for_shots = turns.shots.wants().min(*room / 2);
    *room -= for_shots;
    let mut earlier = earlier.into_iter().peekable();
    let mut drawn = drawn.iter().peekable();
    let mut picks = vec![CraftPick::Now; now.len()];
    let mut waiting: Vec<Candidate> = Vec::new();
    let places = sim::places(&base.parts.crafts, now.iter().map(|row| row.id));
    for ((at, row), had) in now.iter().enumerate().zip(places) {
        while drawn.next_if(|craft| craft.id < row.id).is_some() {}
        while earlier.next_if(|turn| turn.id < row.id).is_some() {}
        let (Some(craft), Some(had)) = (drawn.next_if(|craft| craft.id == row.id), had) else {
            continue;
        };
        let before = &base.parts.crafts[had];
        let body = body_of(row, before);
        if body == Body::Goes {
            continue;
        }
        let mut turn = (earlier.next_if(|turn| turn.id == row.id)).unwrap_or(Turn {
            id: row.id,
            place: FAR_SENDS,
            rest: 0,
            first: FIRST_PLACES,
        });
        turn.place = turn.place.saturating_add(1);
        turn.rest = turn.rest.saturating_add(1);
        let every = if craft.is_far { FAR_SENDS } else { NEAR_SENDS };
        let place = match body {
            Body::Flies(place) if turn.place >= every => Some(place),
            _ => None,
        };
        let is_changed = row.cold != before.cold || body == Body::Changed;
        let rest = turn.rest >= REST_SENDS && is_changed;
        if place.is_some() || rest {
            let late = |sends: u8, every: u8| u32::from(sends) * 64 / u32::from(every);
            let by_place = place.map_or(0, |_| late(turn.place, every));
            let by_rest = if rest { late(turn.rest, REST_SENDS) } else { 0 };
            waiting.push(Candidate {
                at,
                late: by_place.max(by_rest),
                bytes: place.map_or(0, |_| PLACE + 1)
                    + if rest { changed_bytes(before, row) } else { 0 },
                must: (place.is_some() && turn.place >= MOST_SENDS)
                    || (rest && turn.rest >= 2 * MOST_SENDS),
                place,
                pick: match body {
                    Body::Changed if rest => CraftPick::Now,
                    _ => CraftPick::Drawn { had, rest },
                },
            });
        }
        picks[at] = CraftPick::Drawn { had, rest: false };
        turns.crafts.push(turn);
    }
    waiting.sort_unstable_by_key(|craft| (Reverse(craft.must), Reverse(craft.late), craft.at));
    let mut late = 0;
    let mut go: Vec<(usize, [u8; PLACE])> = Vec::new();
    for craft in waiting {
        let goes_late = craft.must && late < MOST_LATE;
        if craft.bytes > *room && !goes_late {
            continue;
        }
        late += usize::from(craft.must);
        *room = room.saturating_sub(craft.bytes);
        if let Ok(turn) = (turns.crafts).binary_search_by_key(&now[craft.at].id, |turn| turn.id) {
            let turn = &mut turns.crafts[turn];
            if craft.place.is_some() {
                turn.first = turn.first.saturating_sub(1);
                turn.place = if turn.first > 0 { FAR_SENDS } else { 0 };
            }
            if !matches!(craft.pick, CraftPick::Drawn { rest: false, .. }) {
                turn.rest = 0;
            }
        }
        picks[craft.at] = craft.pick;
        go.extend(craft.place.map(|place| (craft.at, place)));
    }
    go.sort_unstable_by_key(|(at, _)| *at);
    // A shot goes from the body that its shooter has in the view.
    let body = |id: SimId| {
        let at = row_of(id)?;
        let row = match picks[at] {
            CraftPick::Drawn { had, .. } => &base.parts.crafts[had],
            CraftPick::Now => &now[at],
        };
        let body = CraftState::read_moving(&row.hot).ok().flatten()?;
        Some((at, body.body.pos))
    };
    let mut told = Vec::new();
    (turns.shots).write((shots, time_ms), body, for_shots, &mut told);
    *room += for_shots.saturating_sub(told.len());
    Chosen {
        picks,
        shots: exact_shots,
        places: behind(written(&go), &told),
    }
}

/// `places` with what goes of the shots behind them.
fn behind(mut places: Vec<u8>, shots: &[u8]) -> Vec<u8> {
    if places.is_empty() && !shots.is_empty() {
        put_varint(&mut places, 0);
    }
    places.extend_from_slice(shots);
    places
}

fn written(go: &[(usize, [u8; PLACE])]) -> Vec<u8> {
    if go.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(1 + go.len() * (PLACE + 1));
    put_varint(&mut out, go.len() as u64);
    let mut next = 0;
    for (at, place) in go {
        put_varint(&mut out, (at - next) as u64);
        out.extend_from_slice(place);
        next = at + 1;
    }
    out
}

/// What a player who only sees a craft needs to know of its body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Body {
    /// The body itself.
    Goes,
    /// Nothing. The craft stands where the kept body is.
    Stands,
    /// The same, but something else about the body is new, such as its controls.
    Changed,
    /// Its place from the kept body.
    Flies([u8; PLACE]),
}

/// What there is to tell of the body of `row`, when the player has the one in `before`.
fn body_of(row: &EntityPart, before: &EntityPart) -> Body {
    let body = |row: &EntityPart| CraftState::read_moving(&row.hot).ok().flatten();
    // The number of the entity comes first, and then which components it has.
    let has = |row: &EntityPart| row.hot.get(4..6).map(<[u8]>::to_vec);
    let (Some(now), Some(old)) = (body(row), body(before)) else {
        return Body::Goes;
    };
    let facts = |body: &CraftBody| (body.class, body.tuning, body.contact, body.rails);
    if has(row) != has(before) || facts(&now) != facts(&old) {
        return Body::Goes;
    }
    if row.hot == before.hot {
        return Body::Stands;
    }
    let is_still = now.body.vel == [0.0; 3] && now.body.spin == [0.0; 3];
    match (is_still, now.body == old.body) {
        (true, true) => Body::Changed,
        (true, false) => Body::Goes,
        (false, _) => place_of(&now, &old).map_or(Body::Goes, Body::Flies),
    }
}

/// About how many bytes the change of a craft without its place needs.
fn changed_bytes(before: &EntityPart, now: &EntityPart) -> usize {
    let (before, now) = (&before.cold, &now.cold);
    if before.len() != now.len() {
        return now.len();
    }
    let groups = before.chunks(8).zip(now.chunks(8));
    let changed = groups.map(|(before, now)| {
        let bytes = before.iter().zip(now).filter(|(a, b)| a != b).count();
        bytes + usize::from(bytes > 0)
    });
    now.len().div_ceil(64) + changed.sum::<usize>()
}

/// The place of `now` from the body `kept`. There is none when it is too far away.
fn place_of(now: &CraftBody, kept: &CraftBody) -> Option<[u8; PLACE]> {
    let way = (now.body.pos.minus(kept.body.pos)).map(|metres| (metres * STEPS_PER_M).round());
    if !way.iter().all(|steps| steps.abs() <= MOST_STEPS) {
        return None;
    }
    let mut bits = 0u128;
    let mut filled = 0;
    let mut put = |value: u32, count: u32| {
        bits |= u128::from(value & ((1u64 << count) - 1) as u32) << filled;
        filled += count;
    };
    for steps in way {
        put(steps as i32 as u32, AXIS_BITS);
    }
    put(packed_turn(now.body.rot), 32);
    let lever = now.control.translate[0].unsigned_abs() >> 4;
    put(u32::from(lever.min(MOST_LEVER)), 3);
    put(
        u32::from(now.control.buttons & vehicle_buttons::BOOST != 0),
        1,
    );
    let mut bytes = [0; PLACE];
    bytes.copy_from_slice(&bits.to_le_bytes()[..PLACE]);
    Some(bytes)
}

/// The three smaller numbers of a rotation, and which one is left out.
fn packed_turn(rot: DetQuat) -> u32 {
    let q = rot.unit();
    let largest = (1..4).fold(0, |most, at| {
        if q[at].abs() > q[most].abs() {
            at
        } else {
            most
        }
    });
    let sign = if q[largest] < 0.0 { -1.0 } else { 1.0 };
    let most = f64::from((1 << (TURN_BITS - 1)) - 1);
    let others = (0..4).filter(|at| *at != largest);
    others.fold(largest as u32, |bits, at| {
        // None of the smaller ones is larger than the square root of a half.
        let part = (q[at] * sign * std::f64::consts::SQRT_2 * most).round();
        let part = part.clamp(-most, most) as i32 as u32;
        bits << TURN_BITS | part & ((1 << TURN_BITS) - 1)
    })
}

fn unpacked_turn(bits: u32) -> DetQuat {
    let largest = (bits >> (3 * TURN_BITS)) as usize;
    let most = f64::from((1 << (TURN_BITS - 1)) - 1);
    let mut q = [0.0; 4];
    let mut squares = 0.0;
    for (nth, at) in (0..4).filter(|at| *at != largest).enumerate() {
        let shift = (2 - nth as u32) * TURN_BITS;
        // The highest of the bits is the sign.
        let part = ((bits >> shift) << (32 - TURN_BITS)) as i32 >> (32 - TURN_BITS);
        q[at] = f64::from(part) / most * std::f64::consts::FRAC_1_SQRT_2;
        squares += q[at] * q[at];
    }
    q[largest] = (1.0 - squares).max(0.0).sqrt();
    DetQuat::nearest(q)
}

/// The place of a craft that a client was sent.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    /// The craft's place in the list of the view.
    at: usize,
    /// How far it is from the kept body, in metres.
    way: [f64; 3],
    rot: DetQuat,
    lever: u8,
    boosts: bool,
}

/// What a client was sent beside the state of a cell.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Places {
    crafts: Vec<Place>,
    shots: Told,
}

/// Reads what `choose` wrote into `Chosen::places`.
pub fn read(bytes: &[u8]) -> Result<Places, WireError> {
    let what = "places of crafts";
    if bytes.is_empty() {
        return Ok(Places::default());
    }
    let mut input = Reader::new(bytes);
    let count = input.count(what, sim::craft::MAX_CRAFTS)?;
    if count > input.remaining() / (PLACE + 1) {
        return Err(WireError::Invalid { what });
    }
    let mut next = 0usize;
    let mut places = Vec::with_capacity(count);
    for _ in 0..count {
        let at = next + input.count(what, sim::craft::MAX_CRAFTS)?;
        let mut whole = [0; 16];
        whole[..PLACE].copy_from_slice(input.take(PLACE, what)?);
        let bits = u128::from_le_bytes(whole);
        let way = [0, 1, 2].map(|axis| {
            let steps = (bits >> (axis * AXIS_BITS)) as u32;
            let steps = (steps << (32 - AXIS_BITS)) as i32 >> (32 - AXIS_BITS);
            f64::from(steps) / f64::from(STEPS_PER_M)
        });
        let after = 3 * AXIS_BITS;
        places.push(Place {
            at,
            way,
            rot: unpacked_turn((bits >> after) as u32),
            lever: (bits >> (after + 32)) as u8 & MOST_LEVER,
            boosts: bits >> (after + 35) & 1 != 0,
        });
        next = at + 1;
    }
    Ok(Places {
        crafts: places,
        shots: Told::read(&mut input)?,
    })
}

/// How long a client moves a craft on when it hears nothing of it, in milliseconds.
const MOST_AHEAD_MS: i64 = 1_500;
/// Two places that are closer in time do not tell how fast a craft is, because each is rounded.
const LEAST_APART_MS: u64 = 40;
/// A craft goes on to change its speed for so many times the time between its last two places. With
/// 2 this covers one lost place.
const PUSH_TIMES: i64 = 2;

const NO_CRAFT: WireError = WireError::Invalid {
    what: "place of no craft",
};

/// The crafts of one cell as a client knows them.
#[derive(Debug, Clone, Default)]
pub struct Tracks {
    /// The tick of the newest snapshot, and `CellFrame::moved_steps` of the cell then.
    tick: u64,
    moved_steps: [i32; 3],
    known: BTreeMap<SimId, Track>,
    shots: Flying,
}

/// Where a craft was when the client heard of its place for the last time.
#[derive(Debug, Clone, Copy)]
struct Track {
    time_ms: u64,
    body: RigidState,
    /// The engines, when the place is a rounded one.
    engines: Option<(u8, bool)>,
    /// How its speed changed until then, in m/s each second, and for how many milliseconds it goes
    /// on to do so.
    push: [f64; 3],
    push_ms: i64,
    from: Earlier,
}

/// The place from which the next one of a craft tells how fast it is.
#[derive(Debug, Clone, Copy)]
struct Earlier {
    time_ms: u64,
    body: RigidState,
    /// A speed that the craft had, and how many seconds before `time_ms` that was. There is none
    /// when the client does not know it.
    speed: Option<([f64; 3], f64)>,
}

impl Track {
    /// A craft with the body `body` at `time_ms`, of which nothing else is known.
    fn new(time_ms: u64, body: RigidState) -> Track {
        Track {
            time_ms,
            body,
            engines: None,
            push: [0.0; 3],
            push_ms: 0,
            from: Earlier {
                time_ms,
                body,
                speed: None,
            },
        }
    }

    /// The same, when `body` is the one that the craft had at `time_ms`, with its speed.
    fn exact(time_ms: u64, body: RigidState) -> Track {
        let mut track = Track::new(time_ms, body);
        track.from.speed = Some((body.vel.map(f64::from), 0.0));
        track
    }

    /// Where the craft is at `time_ms`.
    fn at(&self, time_ms: u64) -> RigidState {
        let ahead = i64::try_from(time_ms).unwrap_or(0) - i64::try_from(self.time_ms).unwrap_or(0);
        // Even a turn of nothing can change the last bit of the rotation.
        if ahead == 0 {
            return self.body;
        }
        let seconds = |ms: i64| ahead.clamp(-ms, ms) as f64 / 1_000.0;
        let (flown, pushed) = (seconds(MOST_AHEAD_MS), seconds(self.push_ms));
        let RigidState {
            pos,
            rot,
            vel,
            spin,
        } = self.body;
        let vel = vel.map(f64::from);
        let way = std::array::from_fn(|axis| {
            vel[axis] * flown + self.push[axis] * pushed * (flown - 0.5 * pushed)
        });
        RigidState {
            pos: pos.past(way).unwrap_or(pos),
            rot: rot.turned(spin.map(f64::from), flown),
            vel: std::array::from_fn(|axis| (vel[axis] + self.push[axis] * pushed) as f32),
            spin,
        }
    }

    /// The craft at a rounded place, with the speed that leads there from the earlier one.
    fn next(&self, time_ms: u64, body: RigidState, engines: (u8, bool)) -> Track {
        let RigidState { vel, spin, .. } = self.at(time_ms);
        let body = RigidState { vel, spin, ..body };
        let from = &self.from;
        let apart = time_ms.saturating_sub(from.time_ms);
        let mut next = Track::new(time_ms, body);
        next.engines = Some(engines);
        if apart < LEAST_APART_MS {
            let since = i64::try_from(time_ms.saturating_sub(self.time_ms)).unwrap_or(i64::MAX);
            next.push = self.push;
            next.push_ms = self.push_ms.saturating_sub(since).max(0);
            next.from = self.from;
        } else if apart <= MOST_AHEAD_MS as u64 {
            let seconds = apart as f64 / 1_000.0;
            // The craft had about this speed in the middle between the two places.
            let speed = (body.pos.minus(from.body.pos)).map(|way| f64::from(way) / seconds);
            if let Some((before, ago)) = from.speed {
                let since = 0.5 * seconds + ago;
                next.push = std::array::from_fn(|axis| (speed[axis] - before[axis]) / since);
                next.push_ms = PUSH_TIMES * apart as i64;
            }
            next.body.vel =
                std::array::from_fn(|axis| (speed[axis] + next.push[axis] * 0.5 * seconds) as f32);
            next.body.spin =
                turn_between(from.body.rot, body.rot).map(|turn| (turn / seconds) as f32);
            next.from.speed = Some((speed, 0.5 * seconds));
        }
        next
    }
}

/// The turn from one rotation to another about the axes of the body, in radians.
fn turn_between(from: DetQuat, to: DetQuat) -> [f64; 3] {
    let [x, y, z, w] = from.inverse().after(to).unit();
    let sign = if w < 0.0 { -1.0 } else { 1.0 };
    let sine = (x * x + y * y + z * z).sqrt();
    let half = sine.atan2(w.abs());
    let share = if sine > 1e-9 { 2.0 * half / sine } else { 2.0 };
    [x, y, z].map(|part| part * sign * share)
}

impl Tracks {
    /// The crafts as `snapshot` has them, of which the client knows all bodies.
    pub fn of(snapshot: &Snapshot, moved_steps: [i32; 3]) -> Tracks {
        let track = |craft: &CraftState| Some(Track::exact(snapshot.time_ms, craft.body?.body));
        Tracks {
            tick: snapshot.tick,
            moved_steps,
            known: (snapshot.crafts.iter())
                .filter_map(|(id, craft)| Some((*id, track(craft)?)))
                .collect(),
            shots: Flying::default(),
        }
    }

    /// Takes the snapshot `made`, which was built on `base` and came with `places`. Its crafts are
    /// put where they are at its tick, and the shots of the crafts that the player only sees are
    /// added (`CellRebuilt::shown`). Returns what the client knows then. The places and the shots
    /// have to be of crafts that the snapshot has.
    pub fn follow(
        &self,
        made: &mut CellRebuilt,
        base: Option<&CellRebuilt>,
        Places {
            crafts: places,
            shots: told,
        }: &Places,
    ) -> Result<Tracks, WireError> {
        let snapshot = made.snapshot.clone();
        if snapshot.crafts.is_empty() && places.is_empty() && told.is_empty() {
            return Ok(Tracks::default());
        }
        let time_ms = snapshot.time_ms;
        let is_late = snapshot.tick < self.tick;
        let same_frame = self.moved_steps == made.frame.moved_steps;
        let rows = &made.state.parts.crafts;
        let old_rows = base.map_or(&[][..], |base| &base.state.parts.crafts);
        let mut had = sim::places(old_rows, rows.iter().map(|row| row.id));
        let mut places = places.iter().peekable();
        let mut known = BTreeMap::new();
        let mut moved: Vec<Shown> = Vec::new();
        for (at, (id, craft)) in snapshot.crafts.iter().enumerate() {
            let had = had.next().flatten();
            let place = places.next_if(|place| place.at == at);
            let Some(body) = craft.body.map(|craft| craft.body) else {
                if place.is_some() {
                    return Err(NO_CRAFT);
                }
                continue;
            };
            let exact = Track::exact(time_ms, body);
            let kept = had.filter(|&had| old_rows[had].hot == rows[at].hot);
            let before = (self.known.get(id)).filter(|_| same_frame);
            let track = match (place, kept, before) {
                (Some(place), _, before) => {
                    let there = RigidState {
                        pos: body.pos.past(place.way).unwrap_or(body.pos),
                        rot: place.rot,
                        ..body
                    };
                    let engines = (place.lever, place.boosts);
                    match before {
                        Some(before) => before.next(time_ms, there, engines),
                        None => Track {
                            engines: Some(engines),
                            ..Track::new(time_ms, there)
                        },
                    }
                }
                (None, Some(_), Some(before)) => *before,
                // What the client knew before the first snapshot of this form.
                (None, Some(_), None) => {
                    Track::new(base.map_or(time_ms, |base| base.snapshot.time_ms), body)
                }
                (None, None, _) => exact,
            };
            let there = track.at(time_ms);
            if there != body || track.engines.is_some() {
                moved.push((at, there, track.engines));
            }
            known.insert(*id, track);
        }
        if places.next().is_some() {
            return Err(NO_CRAFT);
        }
        // A snapshot without a base has all shots.
        let none = Flying::default();
        let had = if base.is_some() { &self.shots } else { &none };
        let way = made.frame.since(self.moved_steps);
        let shots = had.after(way, &snapshot, told).ok_or(NO_CRAFT)?;
        if !moved.is_empty() || !shots.is_empty() {
            let mut shown = put(&snapshot, &moved);
            shots.add_to(&mut shown.shots);
            made.shown = Arc::new(shown);
        }
        // What came late is older than what the client knows.
        Ok(match is_late {
            true => self.clone(),
            false => Tracks {
                tick: snapshot.tick,
                moved_steps: made.frame.moved_steps,
                known,
                shots,
            },
        })
    }
}

/// A craft that is shown at another place: its place in the list, its body and its engines.
type Shown = (usize, RigidState, Option<(u8, bool)>);

/// `snapshot` with some of its crafts at other places.
fn put(snapshot: &Snapshot, moved: &[Shown]) -> Snapshot {
    let mut shown = snapshot.clone();
    for (at, there, engines) in moved {
        let (id, craft) = &mut shown.crafts[*at];
        let Some(body) = &mut craft.body else {
            continue;
        };
        body.body = *there;
        if let Some((lever, boosts)) = engines {
            let forward = lever * (i8::MAX as u8 / MOST_LEVER);
            body.control.translate[0] = forward as i8;
            body.control.buttons &= !vehicle_buttons::BOOST;
            body.control.buttons |= u16::from(*boosts) * vehicle_buttons::BOOST;
        }
        let entity = (shown.entities).binary_search_by_key(id, |entity| entity.id);
        if let Ok(entity) = entity.map(|at| &mut shown.entities[at])
            && entity.kind == Kind::Craft
        {
            entity.position = there.pos.metres_f32();
            entity.velocity = there.vel;
        }
    }
    shown
}
