//! The shots of ships that a player only sees (`drawn`), in a session with several active cells.
//!
//! The 300 ships of a large fight fire 400 shots in a second. A new shot in the state of a cell
//! goes with each send until the client has confirmed one of them. That takes about 8 sends, so
//! these shots alone would need more than 100 KB/s. The host decides every hit, so a rounded
//! place is enough for the shots of a ship that the player only sees.
//!
//! The player's state of the cell leaves these shots out. Each of them goes twice, behind the
//! places of the ships. The client adds them to what it shows (`Flying`):
//!
//! ```text
//! shots = varint(kinds), then for each kind 8 bytes, varint(count) and the shots of the kind
//! shot  = 2 bytes       its number
//!         varint        the place of its shooter in the list of the view
//!         1 byte        its gun
//!         varint        how long ago it was fired, in milliseconds
//!         14 bytes      3 x 20 bits  where it was fired from, from the shooter's body in the
//!                                    view, in steps of 1/64 m
//!                       3 x 17 bits  its speed, in steps of 1/16 m/s
//!                       1 bit        whether the next two are there
//!         varint, 1 byte             how far behind the host its gunner was, in milliseconds,
//!                                    and how many shots it stands for
//! there = 2 bytes, bits              which shots are still there, from the number of the oldest
//!                                    one on. It is the rest of the bytes, and it can be missing
//! ```
//!
//! A shot goes in the first send after it was fired and once more a little later, in case that
//! the first one was lost. The client is told which shots are still there when one of them has
//! ended, at most in every second send, and now and then without that.
//!
//! A shot stays in the way in which it went first. When the ship of a shot comes close while the
//! shot flies, only its next shots are in the state.

use std::collections::BTreeMap;

use sim::craft::{CraftShot, MAX_SHOTS};
use sim::{CraftPos, InternId, Rebase, RigidXform, SimId, Snapshot};

use crate::wire::{Reader, WireError, put_varint};

/// How many steps of the place of a shot are one metre, and how many of its speed are 1 m/s.
const PLACE_STEPS: f64 = 64.0;
const SPEED_STEPS: f64 = 16.0;
const PLACE_BITS: u32 = 20;
const SPEED_BITS: u32 = 17;
/// The bytes of a place with a speed, and the fewest and about the most of a whole shot.
const FLIGHT: usize = 14;
const LEAST_BYTES: usize = 2 + 1 + 1 + 1 + FLIGHT;
const MOST_BYTES: usize = LEAST_BYTES + 4;
/// The bytes for a kind of shot.
const KIND_BYTES: usize = 9;

/// After so many sends a shot goes for the second time.
const AGAIN: u8 = 4;
/// So often the client is told which shots are there after one has ended.
const REPEATS: u8 = 3;
/// The sends between that, after a shot has ended and without that.
const ENDED_SENDS: u8 = 2;
const QUIET_SENDS: u8 = 16;
/// A client forgets a shot after so many milliseconds, when it never heard that it has ended.
const MOST_MS: u64 = 60_000;

/// Who fired a shot, with which gun, and when. No two shots have the same.
type Name = (SimId, u8, u64);

const fn name(shot: &CraftShot) -> Name {
    (shot.shooter, shot.gun, shot.start_ms)
}

/// How a shot goes to the player.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    /// It is in the state of the cell.
    Exact,
    Apart(Apart),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Apart {
    number: u16,
    /// How often it went, and how many sends ago for the last time.
    went: u8,
    sends: u8,
}

impl Apart {
    const fn is_due(self) -> bool {
        self.went == 0 || self.went == 1 && self.sends >= AGAIN
    }
}

/// The shots of one cell as they go to one player.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Shots {
    /// The shots of the last send. None when all of them were in the state.
    known: Option<BTreeMap<Name, Way>>,
    /// The number of the next shot.
    next: u16,
    /// How often the client still has to be told which shots are there.
    owed: u8,
    sends: u8,
}

impl Shots {
    fn apart(&self) -> impl Iterator<Item = Apart> {
        let ways = self.known.iter().flat_map(BTreeMap::values);
        ways.filter_map(|way| match way {
            Way::Exact => None,
            Way::Apart(apart) => Some(*apart),
        })
    }

    /// Whether the client has no shots but those of its state, as far as the host knows.
    pub(super) fn is_idle(&self) -> bool {
        self.owed == 0 && self.apart().next().is_none()
    }

    /// All shots go in the state from now on. Tells the client to forget the others.
    pub(super) fn end(&mut self, out: &mut Vec<u8>) {
        if self.apart().next().is_some() {
            self.owed = REPEATS;
        }
        self.known = None;
        if self.owed > 0 {
            self.owed -= 1;
            put_varint(out, 0);
            out.extend(self.next.to_le_bytes());
        }
    }

    /// Sorts the shots `now` of a send. Those of the ships that the player only `sees` do not go
    /// in the state. Returns the places of the others in the list, or None when all of them go in
    /// the state.
    pub(super) fn sort(
        &mut self,
        now: &[CraftShot],
        sees: impl Fn(SimId) -> bool,
    ) -> Option<Vec<usize>> {
        self.sends = self.sends.wrapping_add(1);
        let mut before = self.known.take();
        let mut known = BTreeMap::new();
        let mut exact = Vec::new();
        for (at, shot) in now.iter().take(MAX_SHOTS).enumerate() {
            let way = match before.as_mut().map(|before| before.remove(&name(shot))) {
                Some(Some(Way::Apart(apart))) => Way::Apart(Apart {
                    sends: apart.sends.saturating_add(1),
                    ..apart
                }),
                Some(None) if sees(shot.shooter) && has_room(shot.vel) => {
                    let number = self.next;
                    self.next = number.wrapping_add(1);
                    Way::Apart(Apart {
                        number,
                        went: 0,
                        sends: 0,
                    })
                }
                _ => Way::Exact,
            };
            if way == Way::Exact {
                exact.push(at);
            }
            known.insert(name(shot), way);
        }
        // What is left has ended.
        let mut ended = before.iter().flat_map(BTreeMap::values);
        if ended.any(|way| matches!(way, Way::Apart(apart) if apart.went > 0)) {
            self.owed = REPEATS;
        }
        self.known = Some(known);
        (exact.len() < now.len()).then_some(exact)
    }

    /// Whether the client is told in this send which shots are there.
    fn tells(&self) -> bool {
        self.owed > 0 && self.sends.is_multiple_of(ENDED_SENDS)
            || self.sends.is_multiple_of(QUIET_SENDS) && self.apart().next().is_some()
    }

    /// The number of the oldest shot, and a bit for each number from it on.
    fn there(&self) -> (u16, Vec<u8>) {
        let back = |apart: Apart| self.next.wrapping_sub(apart.number);
        let most = self.apart().map(back).max().unwrap_or(0);
        let first = self.next.wrapping_sub(most);
        let mut bits = vec![0; usize::from(most).div_ceil(8)];
        for apart in self.apart() {
            let at = usize::from(apart.number.wrapping_sub(first));
            bits[at / 8] |= 1 << (at % 8);
        }
        (first, bits)
    }

    /// About how many bytes `write` needs in this send.
    pub(super) fn wants(&self) -> usize {
        let due = self.apart().filter(|apart| apart.is_due()).count();
        let there = if self.tells() {
            self.there().1.len()
        } else {
            0
        };
        match due {
            0 if there == 0 => 0,
            _ => due * MOST_BYTES + 2 * KIND_BYTES + 3 + there,
        }
    }

    /// Writes what goes of the shots `now` in this send, with at most `room` bytes. `time_ms` is
    /// the time of the cell. `body` has the place of a ship in the list of the view, and where
    /// its body is there. Writes nothing when there is nothing to say.
    pub(super) fn write(
        &mut self,
        (now, time_ms): (&[CraftShot], u64),
        body: impl Fn(SimId) -> Option<(usize, CraftPos)>,
        room: usize,
        out: &mut Vec<u8>,
    ) {
        let mut left = room.saturating_sub(3);
        let there = (self.tells().then(|| self.there())).filter(|(_, bits)| bits.len() <= left);
        if let Some((_, bits)) = &there {
            left -= bits.len();
        }
        let mut kinds: BTreeMap<InternId, (u64, Vec<u8>)> = BTreeMap::new();
        if let Some(known) = &mut self.known {
            // The shots that never went come first, and then the older ones.
            for went in [0, 1] {
                for shot in now {
                    let Some(Way::Apart(apart)) = known.get_mut(&name(shot)) else {
                        continue;
                    };
                    if apart.went != went || !apart.is_due() {
                        continue;
                    }
                    let Some(bytes) = body(shot.shooter)
                        .and_then(|(at, from)| written(shot, apart.number, (at, from), time_ms))
                    else {
                        continue;
                    };
                    let is_new = !kinds.contains_key(&shot.kind);
                    let needs = bytes.len() + if is_new { KIND_BYTES } else { 0 };
                    if needs > left {
                        break;
                    }
                    left -= needs;
                    apart.went += 1;
                    apart.sends = 0;
                    let (count, all) = kinds.entry(shot.kind).or_default();
                    *count += 1;
                    all.extend(bytes);
                }
            }
        }
        if kinds.is_empty() && there.is_none() {
            return;
        }
        put_varint(out, kinds.len() as u64);
        for (kind, (count, shots)) in kinds {
            out.extend(kind.0.to_le_bytes());
            put_varint(out, count);
            out.extend(shots);
        }
        if let Some((first, bits)) = there {
            self.owed = self.owed.saturating_sub(1);
            out.extend(first.to_le_bytes());
            out.extend(bits);
        }
    }
}

const fn most_steps(bits: u32) -> f64 {
    ((1u32 << (bits - 1)) - 1) as f64
}

/// Whether a speed has room in a rounded shot.
fn has_room(vel: [f32; 3]) -> bool {
    let most = most_steps(SPEED_BITS) / SPEED_STEPS;
    vel.iter().all(|part| f64::from(part.abs()) < most)
}

/// The bytes of `shot`. `from` is where the body of its shooter is in the view, and `at` its place
/// in the list. There are none when the shot was fired too far away from there.
fn written(
    shot: &CraftShot,
    number: u16,
    (at, from): (usize, CraftPos),
    time_ms: u64,
) -> Option<Vec<u8>> {
    let way = shot
        .from
        .minus(from)
        .map(|part| f64::from(part) * PLACE_STEPS);
    let vel = shot.vel.map(|part| f64::from(part) * SPEED_STEPS);
    let mut bits = 0u128;
    let mut filled = 0;
    let parts = way.map(|part| (part, PLACE_BITS)).into_iter();
    for (part, count) in parts.chain(vel.map(|part| (part, SPEED_BITS))) {
        let steps = part.round();
        if steps.abs() > most_steps(count) {
            return None;
        }
        bits |= u128::from(steps as i32 as u32 & ((1 << count) - 1)) << filled;
        filled += count;
    }
    let is_plain = shot.lag_ms == 0 && shot.count == 1;
    bits |= u128::from(!is_plain) << filled;
    let mut out = Vec::with_capacity(MOST_BYTES);
    out.extend(number.to_le_bytes());
    put_varint(&mut out, at as u64);
    out.push(shot.gun);
    put_varint(&mut out, time_ms.checked_sub(shot.start_ms)?);
    out.extend_from_slice(&bits.to_le_bytes()[..FLIGHT]);
    if !is_plain {
        put_varint(&mut out, u64::from(shot.lag_ms));
        out.push(shot.count);
    }
    Some(out)
}

/// A shot that a client was sent beside the state.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Fired {
    number: u16,
    kind: InternId,
    /// The place of its shooter in the list of the view.
    at: usize,
    gun: u8,
    age_ms: u64,
    way: [f64; 3],
    vel: [f32; 3],
    lag_ms: u16,
    count: u8,
}

/// What a client was told of these shots.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Told {
    fired: Vec<Fired>,
    /// The number of the oldest shot that is still there, and a bit for each from it on.
    there: Option<(u16, Vec<u8>)>,
}

impl Told {
    pub(super) fn is_empty(&self) -> bool {
        self.fired.is_empty() && self.there.is_none()
    }

    /// Reads what `Shots::write` or `Shots::end` wrote, up to the end of `input`.
    pub(super) fn read(input: &mut Reader<'_>) -> Result<Told, WireError> {
        let what = "shots of crafts";
        let mut told = Told::default();
        if input.remaining() == 0 {
            return Ok(told);
        }
        for _ in 0..input.count(what, MAX_SHOTS)? {
            let kind = InternId(input.u64(what)?);
            let count = input.count(what, MAX_SHOTS)?;
            if count > input.remaining() / LEAST_BYTES {
                return Err(WireError::Invalid { what });
            }
            for _ in 0..count {
                told.fired.push(Fired::read(kind, input)?);
            }
        }
        if input.remaining() > 0 {
            let first = input.u16(what)?;
            told.there = Some((first, input.rest().to_vec()));
        }
        Ok(told)
    }

    /// Whether the shot `number` is still there.
    fn has(&self, number: u16) -> bool {
        self.there.as_ref().is_none_or(|(first, bits)| {
            let at = usize::from(number.wrapping_sub(*first));
            bits.get(at / 8)
                .is_some_and(|bits| bits >> (at % 8) & 1 != 0)
        })
    }
}

impl Fired {
    fn read(kind: InternId, input: &mut Reader<'_>) -> Result<Fired, WireError> {
        let what = "shots of crafts";
        let number = input.u16(what)?;
        let at = input.count(what, sim::craft::MAX_CRAFTS)?;
        let gun = input.u8(what)?;
        let age_ms = input.varint(what)?;
        let mut whole = [0; 16];
        whole[..FLIGHT].copy_from_slice(input.take(FLIGHT, what)?);
        let mut bits = u128::from_le_bytes(whole);
        let mut part = |count: u32| {
            let steps = (bits as u32) << (32 - count);
            bits >>= count;
            f64::from(steps as i32 >> (32 - count))
        };
        let way = [PLACE_BITS; 3].map(|count| part(count) / PLACE_STEPS);
        let vel = [SPEED_BITS; 3].map(|count| (part(count) / SPEED_STEPS) as f32);
        let (lag_ms, count) = match bits & 1 {
            0 => (0, 1),
            _ => {
                let lag = u16::try_from(input.varint(what)?);
                let lag = lag.map_err(|_| WireError::Invalid { what })?;
                (lag, input.u8(what)?.max(1))
            }
        };
        Ok(Fired {
            number,
            kind,
            at,
            gun,
            age_ms,
            way,
            vel,
            lag_ms,
            count,
        })
    }
}

/// The shots that a client has beside its state of a cell, each with its number.
#[derive(Debug, Clone, Default)]
pub(super) struct Flying(Vec<(u16, CraftShot)>);

impl Flying {
    /// The shots after the snapshot `now`, which came with `told`. `way` leads from the frame that
    /// the cell had until then to the one of the snapshot. There is None when the shooter of a
    /// shot is not in the snapshot.
    pub(super) fn after(&self, way: RigidXform, now: &Snapshot, told: &Told) -> Option<Flying> {
        let mut all = self.0.clone();
        if way != RigidXform::IDENTITY {
            all.iter_mut().for_each(|(_, shot)| shot.rebase(way));
        }
        for fired in &told.fired {
            let (shooter, craft) = now.crafts.get(fired.at)?;
            let from = craft.body.as_ref()?.body.pos.past(fired.way);
            let is_known = all.iter().any(|(number, _)| *number == fired.number);
            let Some(from) = from.filter(|_| !is_known && all.len() < MAX_SHOTS) else {
                continue;
            };
            let shot = CraftShot {
                kind: fired.kind,
                shooter: *shooter,
                gun: fired.gun,
                gunner: None,
                from,
                vel: fired.vel,
                start_ms: now.time_ms.saturating_sub(fired.age_ms),
                lag_ms: fired.lag_ms,
                count: fired.count,
            };
            all.push((fired.number, shot));
        }
        if !all.is_empty() {
            // A shot that is in the state now comes from there.
            let exact: Vec<Name> = now.shots.iter().map(name).collect();
            all.retain(|(number, shot)| {
                told.has(*number)
                    && now.time_ms < shot.start_ms.saturating_add(MOST_MS)
                    && !exact.contains(&name(shot))
            });
        }
        Some(Flying(all))
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Adds the shots to `shots`.
    pub(super) fn add_to(&self, shots: &mut Vec<CraftShot>) {
        let room = MAX_SHOTS.saturating_sub(shots.len());
        shots.extend(self.0.iter().take(room).map(|(_, shot)| *shot));
    }
}
