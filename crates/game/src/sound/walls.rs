//! What stands between a sound and the listener. Five lines go from the
//! listener to each sound, and how many of them a wall or a shut door blocks
//! says how much of the sound it hides (`audio::Way::wall`). kjk Studio draws
//! the same lines.

use std::collections::BTreeMap;

use audio::{Emitter, Falloff, Listener, Way};
use bevy::math::Vec3;
use collision::{CollisionWorld, Contents, Extents};

/// Surfaces within this distance (metres) of a sound do not hide it: it lies
/// on them.
const SKIN_M: f32 = 0.20;
/// How far round a sound (metres) the four outer lines go.
const AROUND_M: f32 = 1.0;
/// Where round it they go: turned so that no two of the five lie over each
/// other or at one height. Seen past a corner, the lines are then blocked
/// one after another. Straight up, down and to the sides, three of the five
/// were blocked at once.
const AROUND: [[f32; 2]; 4] = {
    const COS: f32 = 0.894_427_2;
    const SIN: f32 = 0.447_213_6;
    [[COS, SIN], [-SIN, COS], [-COS, -SIN], [SIN, -COS]]
};

/// How far (metres) the listener or a sound moves before its lines are drawn
/// again.
const STEP_M: f32 = 0.15;
/// How long (ms) a sound takes from fully in the clear to fully hidden.
const RAMP_MS: f32 = 300.0;
/// The most sounds already playing whose lines are drawn in one frame. One
/// that begins is always looked at first.
pub(super) const MOST_CHECKS: usize = 8;
/// A loop held within this distance (metres) of where one of its name was
/// held a frame ago is the same one, moving, if nobody says whose it is.
const SAME_LOOP_M: f32 = 2.0;

/// A line from the listener to a sound, or to a place beside it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Line {
    pub to: [f32; 3],
    pub open: bool,
}

/// Where a line from `from` towards `to` (metres) ends: at `to`, or at the
/// first solid thing on the way.
fn end(world: &dyn CollisionWorld, from: [f32; 3], to: [f32; 3]) -> [f32; 3] {
    world.trace(from, to, &Extents::POINT, Contents::SOLID).end
}

/// The five lines from the listener's ear to a sound (metres): one to the
/// sound and four round it. One that would end behind a wall beside the
/// sound ends at that wall, or a sound close to a wall would always be half
/// hidden. Of a sound just inside a wall, as many sound objects are, the
/// near side of the wall counts.
pub fn lines(world: &dyn CollisionWorld, ear: [f32; 3], at: [f32; 3]) -> [Line; 5] {
    let way = (Vec3::from_array(at) - Vec3::from_array(ear)).normalize_or(Vec3::X);
    let side = way.cross(Vec3::Z).normalize_or(Vec3::Y);
    let up = side.cross(way);
    let line = |to: [f32; 3]| {
        let reached = end(world, ear, to);
        let open = moved(reached, to) <= SKIN_M;
        (Line { to, open }, reached)
    };
    let (straight, reached) = line(at);
    let near_side = if straight.open { reached } else { at };
    let round = AROUND.map(|[along, over]| {
        let to = Vec3::from_array(near_side) + (side * along + up * over) * AROUND_M;
        line(end(world, near_side, to.to_array())).0
    });
    [straight, round[0], round[1], round[2], round[3]]
}

/// How much of a sound its lines say is hidden, 0 to 1.
pub fn hidden(lines: &[Line; 5]) -> f32 {
    let blocked = lines.iter().filter(|line| !line.open).count();
    blocked as f32 / lines.len() as f32
}

/// How a sound comes to a listener who stands still, for whoever shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Heard {
    /// How far off it is (metres).
    pub distance: f32,
    pub way: Way,
    pub lines: [Line; 5],
}

/// How a sound at `at` that falls off by `falloff` is heard by an ear at
/// `ear` (metres), as the game plays it.
pub fn heard(
    world: &dyn CollisionWorld,
    ear: [f32; 3],
    (at, falloff): ([f32; 3], Falloff),
) -> Heard {
    let listener = Listener {
        origin: Vec3::from_array(ear) / collision::UNIT,
        ..Listener::default()
    };
    let emitter = Emitter {
        at: Vec3::from_array(at) / collision::UNIT,
        entity: None,
        falloff,
    };
    let lines = lines(world, ear, at);
    let placed = audio::spatial::placed(&listener, &emitter);
    Heard {
        distance: moved(ear, at),
        way: Way {
            volume: audio::spatial::volume(&listener, &emitter),
            wall: if placed { hidden(&lines) } else { 0.0 },
        },
        lines,
    }
}

/// What the lines go through: a level being played, or one that stands still
/// in kjk Studio.
pub(super) enum Before<'a> {
    Playing(&'a sim::Level),
    Standing(&'a collision::Level),
}

/// Where the listener is and what the lines go through.
pub(super) struct Hearing<'a> {
    pub level: Before<'a>,
    pub doors: Option<&'a [u8]>,
    pub ear: [f32; 3],
}

impl Hearing<'_> {
    /// How much of a sound at `at` (metres) is hidden.
    pub fn hides(&self, at: [f32; 3]) -> f32 {
        let hidden = |world: &dyn CollisionWorld| hidden(&lines(world, self.ear, at));
        match (&self.level, self.doors) {
            (Before::Playing(level), doors) => level.with_unremembered(doors, hidden),
            (Before::Standing(level), Some(doors)) => {
                hidden(&level.with_states(doors).unremembered())
            }
            (Before::Standing(level), None) => hidden(&level.stated().unremembered()),
        }
    }
}

/// A sound already playing: its number in the mixer, where the lines go to
/// (metres), and how much of it is hidden.
#[derive(Debug, Clone, Copy)]
pub(super) struct Playing {
    pub id: u64,
    pub at: [f32; 3],
    pub wall: f32,
}

/// A loop held this frame: its name, whose it is (if anyone's), where it is
/// and where the lines to it go (metres), and whether a wall can come before
/// it now (it has a place in the world, within earshot).
#[derive(Debug, Clone, Copy)]
pub(super) struct Held<'a> {
    pub name: &'a str,
    pub who: Option<u64>,
    pub at: [f32; 3],
    pub core: [f32; 3],
    pub heard: bool,
}

/// How much of one sound is hidden, on the way to what its lines last said.
struct Hidden {
    now: f32,
    to: f32,
    /// From where, to where and with which doors its lines were last drawn.
    drawn: Option<Drawn>,
    /// Since which frame they are due to be drawn again.
    due: Option<u64>,
}

struct Drawn {
    ear: [f32; 3],
    at: [f32; 3],
    doors: u32,
}

impl Hidden {
    fn new(wall: f32) -> Hidden {
        Hidden {
            now: wall,
            to: wall,
            drawn: None,
            due: None,
        }
    }
}

struct HeldLoop {
    /// Its number, no other loop's (`audio::Holder::id`).
    id: u64,
    who: Option<u64>,
    at: [f32; 3],
    hidden: Hidden,
    /// The frame it was last held in.
    frame: u64,
}

/// How much of each sound is hidden, eased over `RAMP_MS`.
#[derive(Default)]
pub(super) struct Walls {
    playing: BTreeMap<u64, Hidden>,
    /// By name: several may hold a loop of one name.
    loops: BTreeMap<String, Vec<HeldLoop>>,
    /// The loops numbered so far.
    numbered: u64,
    frame: u64,
    last_ms: Option<f64>,
    /// The doors' states, and how often they have changed.
    doors: Option<Vec<u8>>,
    doors_changed: u32,
    /// The most sounds already playing that were looked at in one frame, and
    /// the longest one waited for it (frames).
    pub most: usize,
    pub waited: u64,
}

fn moved(from: [f32; 3], to: [f32; 3]) -> f32 {
    Vec3::from_array(from).distance(Vec3::from_array(to))
}

impl Walls {
    /// Forgets every sound (a new session).
    pub fn clear(&mut self) {
        *self = Walls::default();
    }

    /// How much of each of `playing` and of each of `loops` is hidden at
    /// `now_ms`, in their order, each loop with its number. With no `hearing`
    /// (no level, no camera) nothing is hidden.
    pub fn step(
        &mut self,
        hearing: Option<&Hearing>,
        (now_ms, jumped): (f64, bool),
        playing: &[Playing],
        loops: &[Held],
    ) -> (Vec<f32>, Vec<(u64, f32)>) {
        self.frame += 1;
        let frame = self.frame;
        // Those not held in the last frame have ended.
        self.loops.retain(|_, same| {
            same.retain(|held| held.frame + 1 == frame);
            !same.is_empty()
        });
        let places: Vec<usize> = loops.iter().map(|held| self.place(held)).collect();
        let Some(hearing) = hearing else {
            self.playing.clear();
            self.last_ms = None;
            let held = (loops.iter().zip(places)).map(|(held, place)| {
                let same = self.loops.get_mut(held.name).expect("placed above");
                same[place].hidden = Hidden::new(0.0);
                (same[place].id, 0.0)
            });
            return (vec![0.0; playing.len()], held.collect());
        };
        let by = match self.last_ms {
            Some(last) if !jumped && now_ms >= last => (now_ms - last) as f32 / RAMP_MS,
            _ => 1.0,
        };
        self.last_ms = Some(now_ms);
        if self.doors.as_deref() != hearing.doors {
            self.doors = hearing.doors.map(<[u8]>::to_vec);
            self.doors_changed += 1;
        }
        let doors = self.doors_changed;

        // Who is who, and the sounds whose lines are due, with since when.
        let mut due: Vec<(u64, Which)> = Vec::new();
        let mut look = |hidden: &mut Hidden, at: [f32; 3], which: Which| {
            let still = hidden.drawn.as_ref().is_some_and(|drawn| {
                drawn.doors == doors
                    && moved(drawn.ear, hearing.ear) < STEP_M
                    && moved(drawn.at, at) < STEP_M
            });
            if still {
                hidden.due = None;
            } else {
                due.push((*hidden.due.get_or_insert(frame), which));
            }
        };
        self.playing
            .retain(|id, _| playing.iter().any(|sound| sound.id == *id));
        for (at, sound) in playing.iter().enumerate() {
            let new = || Hidden::new(sound.wall);
            let hidden = self.playing.entry(sound.id).or_insert_with(new);
            look(hidden, sound.at, Which::Playing(at));
        }
        for (at, (held, &place)) in loops.iter().zip(&places).enumerate() {
            let same = self.loops.get_mut(held.name).expect("placed above");
            let hidden = &mut same[place].hidden;
            if !held.heard {
                continue;
            }
            if hidden.drawn.is_none() {
                // It begins now.
                hidden.draw(hearing, held.core, doors);
                hidden.now = hidden.to;
            } else {
                look(hidden, held.core, Which::Held(at));
            }
        }

        due.sort_by_key(|(since, _)| *since);
        due.truncate(MOST_CHECKS);
        self.most = self.most.max(due.len());
        for (since, which) in due {
            self.waited = self.waited.max(frame - since);
            let (hidden, at) = match which {
                Which::Playing(at) => (self.playing.get_mut(&playing[at].id), playing[at].at),
                Which::Held(at) => (
                    (self.loops.get_mut(loops[at].name)).map(|same| &mut same[places[at]].hidden),
                    loops[at].core,
                ),
            };
            (hidden.expect("looked at above")).draw(hearing, at, doors);
        }

        let walls = playing.iter().map(|sound| {
            let hidden = self.playing.get_mut(&sound.id).expect("put in above");
            hidden.ease(by)
        });
        let walls = walls.collect();
        let held = (loops.iter().zip(places)).map(|(held, place)| {
            let same = self.loops.get_mut(held.name).expect("placed above");
            (same[place].id, same[place].hidden.ease(by))
        });
        (walls, held.collect())
    }

    /// Which of the loops of its name `held` is, as its place among them. It
    /// is the one of the same owner, or, with no owner, the nearest one.
    fn place(&mut self, held: &Held) -> usize {
        if !self.loops.contains_key(held.name) {
            self.loops.insert(held.name.to_string(), Vec::new());
        }
        let same = self.loops.get_mut(held.name).expect("just put in");
        let place = (same.iter().enumerate())
            .filter(|(_, was)| was.frame != self.frame && was.who == held.who)
            .map(|(place, was)| (place, moved(was.at, held.at)))
            .filter(|(_, away)| held.who.is_some() || *away <= SAME_LOOP_M)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(place, _)| place)
            .unwrap_or_else(|| {
                self.numbered += 1;
                same.push(HeldLoop {
                    id: self.numbered,
                    who: held.who,
                    at: held.at,
                    hidden: Hidden::new(0.0),
                    frame: self.frame,
                });
                same.len() - 1
            });
        same[place].at = held.at;
        same[place].frame = self.frame;
        place
    }
}

/// One of the sounds given to `Walls::step`, by its place there.
enum Which {
    Playing(usize),
    Held(usize),
}

impl Hidden {
    /// Draws its lines.
    fn draw(&mut self, hearing: &Hearing, at: [f32; 3], doors: u32) {
        self.to = hearing.hides(at);
        self.due = None;
        self.drawn = Some(Drawn {
            ear: hearing.ear,
            at,
            doors,
        });
    }

    /// Moves on by at most `by` to what its lines said.
    fn ease(&mut self, by: f32) -> f32 {
        self.now += (self.to - self.now).clamp(-by, by);
        self.now
    }
}
