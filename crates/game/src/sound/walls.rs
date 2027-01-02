//! What stands between a sound and the listener. Five lines go from the
//! listener's head to each sound, and how many of them a wall or a shut door blocks
//! says how much of the sound it hides (`audio::Way::wall`). A hidden sound can
//! still come round the wall, through an open doorway (`round`). kjk Studio
//! draws the same lines and the same way.

use std::collections::BTreeMap;

use audio::{Falloff, Way};
use bevy::math::Vec3;
use collision::nav::NavMesh;
use collision::{CollisionWorld, Contents, Extents};

use super::round::{Reached, Round, Rounds, TURNS, reached, turns};
use crate::doorway_walls::WallsBehind;
use crate::doorways::{SeenDoorway, Step};

/// Surfaces within this distance (metres) of a sound do not hide it: it lies
/// on them.
pub(super) const SKIN_M: f32 = 0.20;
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
/// How long (ms) a sound takes to be heard from another way: it covers two
/// thirds of it in this. Two ways round a pillar can be as long as each other.
const TURN_MS: f32 = 100.0;
/// A sound that no longer comes round is heard from its own place once it is
/// this near to it (a share of how far off it is, a metre at least).
const THERE: f32 = 0.02;
/// The most sounds already playing whose lines are drawn in one frame. One
/// that begins is always looked at first.
pub(super) const MOST_CHECKS: usize = 8;
/// A loop held within this distance (metres) of where one of its name was
/// held a frame ago is the same one, moving, if nobody says whose it is.
const SAME_LOOP_M: f32 = 2.0;

/// How high over the floor a listener's ear is (metres).
pub const EAR_M: f32 = 1.7;
/// The floor within this distance of a sound object (metres), and the most
/// spots of it, from which its open side is looked for (`open_side`).
const HOUSE_M: f32 = 12.0;
const MOST_SPOTS: usize = 40;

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

/// Where a sound object at `at` (metres) is open to the rooms round it, which is
/// where walls are looked for. Many stand inside a wall or over a ceiling, such
/// as vents and computer panels, and no spot of the `floor` near them sees them.
/// Such a one is open where the first of the solid things before it is nearest
/// to it. Any other is open where it stands.
pub fn open_side(
    world: &dyn CollisionWorld,
    floor: &NavMesh,
    (at, falloff): ([f32; 3], Falloff),
) -> [f32; 3] {
    let Falloff::Range { far, .. } = falloff else {
        return at;
    };
    let reach = (far * collision::UNIT).min(HOUSE_M);
    let mut spots: Vec<(f32, [f32; 3])> = (floor.middles_near(at, reach).into_iter())
        .map(|[x, y, z]| [x, y, z + EAR_M])
        .map(|spot| (moved(spot, at), spot))
        .filter(|(away, _)| *away <= reach)
        .collect();
    spots.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut nearest: Option<(f32, [f32; 3])> = None;
    for (_, spot) in spots.into_iter().take(MOST_SPOTS) {
        let end = end(world, spot, at);
        let gap = moved(end, at);
        if gap <= SKIN_M {
            return at;
        }
        if nearest.is_none_or(|(least, _)| gap < least) {
            nearest = Some((gap, end));
        }
    }
    nearest.map_or(at, |(_, side)| side)
}

/// How much of a sound its lines say is hidden, 0 to 1.
pub fn hidden(lines: &[Line; 5]) -> f32 {
    let blocked = lines.iter().filter(|line| !line.open).count();
    blocked as f32 / lines.len() as f32
}

/// How a sound comes to a listener who stands still, for whoever shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Heard {
    /// Where the ear is, and how far off the sound (metres).
    pub ear: [f32; 3],
    pub distance: f32,
    pub way: Way,
    pub lines: [Line; 5],
    /// The way it comes round a wall, if it does, and where it is then heard
    /// from (metres).
    pub round: Option<(Round, Vec3)>,
}

/// How a sound at `at` that falls off by `falloff` is heard by an ear at
/// `ear` (metres), as the game plays it, with the ways `rounds` from there.
/// Walls are looked for in front of `core` (`open_side`).
pub fn heard(
    world: &dyn CollisionWorld,
    ear: [f32; 3],
    (at, core, falloff): ([f32; 3], [f32; 3], Falloff),
    rounds: Option<&Rounds>,
) -> Heard {
    let lines = lines(world, ear, core);
    let hidden = match falloff {
        Falloff::Everywhere | Falloff::Unplaced => 0.0,
        _ => hidden(&lines),
    };
    let round = (rounds.filter(|_| hidden > 0.0)).and_then(|rounds| rounds.to(world, core));
    let (from, to) = (Vec3::from_array(ear), Vec3::from_array(at));
    let reached = reached(from, (to, falloff), hidden, round.as_ref());
    Heard {
        ear,
        distance: from.distance(to),
        way: reached.way,
        lines,
        round: round
            .zip(reached.round)
            .map(|(round, (way, long))| (round, from + way * long)),
    }
}

/// Which level the sounds are in: one being played, by its two counts
/// (`SceneSwap`), or one that stands still. While that one is known here, no
/// other is made in its place in memory.
pub enum Within {
    Playing([u64; 2]),
    Standing(std::sync::Weak<super::Standing>),
}

/// What the lines go through: a level being played, or one that stands still
/// in kjk Studio.
pub(super) enum Before<'a> {
    Playing(&'a sim::Level),
    Standing(&'a collision::Level),
}

/// Where the listener is (metres), what the lines go through, and the ways
/// round it. The lines and the ways go from the `ear`, which is the controlled
/// character's in play. How far off a sound is and from which side it comes goes
/// by the `eye`, the camera, as for any sound.
pub(super) struct Hearing<'a> {
    pub level: Before<'a>,
    pub doors: Option<&'a [u8]>,
    pub rounds: Option<Rounds<'a>>,
    pub ear: [f32; 3],
    pub eye: [f32; 3],
    pub behind: Doorways<'a>,
}

/// The doorways into other cells, for the sounds that are made there.
#[derive(Clone, Copy, Default)]
pub(super) struct Doorways<'a> {
    pub open: Option<&'a WallsBehind>,
    pub shut: &'a [SeenDoorway],
}

/// The doors behind one doorway as they stand. The doorway itself can be shut.
#[derive(PartialEq)]
struct DoorsBehind {
    portal: u32,
    is_shut: bool,
    doors: Option<Vec<u8>>,
}

impl Doorways<'_> {
    fn doors(&self) -> Vec<DoorsBehind> {
        let open = self.open.iter().flat_map(|open| open.iter());
        let open = open.map(|behind| DoorsBehind {
            portal: behind.doorway().portal,
            is_shut: false,
            doors: behind.walls().1.map(<[u8]>::to_vec),
        });
        let shut = self.shut.iter().map(|doorway| DoorsBehind {
            portal: doorway.portal,
            is_shut: true,
            doors: None,
        });
        open.chain(shut).collect()
    }
}

/// How much of a sound is hidden, and the way round.
type Drawing = (f32, Option<Round>);

impl Hearing<'_> {
    /// What `of` says of the level as it stands.
    fn world<T>(&self, of: impl FnOnce(&dyn CollisionWorld) -> T) -> T {
        match (&self.level, self.doors) {
            (Before::Playing(level), doors) => level.with_unremembered(doors, |world| of(world)),
            (Before::Standing(level), Some(doors)) => of(&level.with_states(doors).unremembered()),
            (Before::Standing(level), None) => of(&level.stated().unremembered()),
        }
    }

    /// How much of the sound at `place` is hidden, and the way round.
    ///
    /// The sound of somebody in another cell comes through the doorway. Nobody says of a sound
    /// without an owner, such as the one of a bolt that hits a wall, in which cell it is. It comes
    /// the way on which less of it is hidden.
    fn draw(&self, place: &Place) -> Drawing {
        let at = place.core;
        if let Some(portal) = place.behind {
            return self.through(portal, at);
        }
        let own = self.draw_here(at);
        let is_heard_less = own.0 > 0.0;
        let open = self.behind.open.iter().flat_map(|open| open.iter());
        (open.map(|behind| behind.doorway()))
            .filter(|doorway| is_heard_less && doorway.is_beyond(Vec3::from_array(at)))
            .map(|doorway| self.through(doorway.portal, at))
            .fold(
                own,
                |least, other| {
                    if other.0 < least.0 { other } else { least }
                },
            )
    }

    /// The same for a sound in the cell of the listener.
    fn draw_here(&self, at: [f32; 3]) -> Drawing {
        self.world(|world| {
            let hidden = hidden(&lines(world, self.ear, at));
            let rounds = self.rounds.as_ref().filter(|_| hidden > 0.0);
            (hidden, rounds.and_then(|rounds| rounds.to(world, at)))
        })
    }

    /// The same for a sound at `at` (metres) behind the doorway `portal`.
    ///
    /// The lines go from the ear to the opening through this cell, and from the opening to the
    /// sound through the other one. A sound beside the straight line through the opening comes
    /// round its edge. A shut door hides the sound like a wall, and the sound comes from the door.
    fn through(&self, portal: u32, at: [f32; 3]) -> Drawing {
        let (ear, sound) = (Vec3::from_array(self.ear), Vec3::from_array(at));
        let open = self.behind.open.and_then(|open| open.get(portal));
        let shut = self.behind.shut.iter().find(|shut| shut.portal == portal);
        let Some(doorway) = open.map(|open| open.doorway()).or(shut) else {
            return (1.0, None);
        };
        let (opening, beside) = doorway.nearest_in_opening(ear, sound);
        let through = Vec3::from(doorway.at.matrix3.x_axis) * SKIN_M;
        let (hidden_here, round) = self.draw_here((opening - through).to_array());
        let hidden_there = open.map_or(1.0, |open| {
            let (level, doors) = open.walls();
            let [from, to] = [opening + through, sound].map(|at| open.there_metres(at));
            level.with_unremembered(doors, |world| hidden(&lines(world, from, to)))
        });
        let is_beside = (beside / AROUND_M).min(1.0);
        let in_clear = (1.0 - hidden_here) * (1.0 - hidden_there) * (1.0 - is_beside);
        // Nobody looks for a way round the walls of the other cell. A sound behind one of them is
        // as dull as behind a wall.
        let without_way = if round.is_none() { hidden_here } else { 0.0 };
        let mut points = round.map_or_else(|| vec![opening], |round| round.points);
        points.push(sound);
        let turned = turns(ear, &points) + (hidden_there + without_way) * TURNS;
        let round = Round {
            points,
            turns: turned,
        };
        (1.0 - in_clear, Some(round))
    }

    /// Where a sound object is open (`open_side`); where it stands with no floor.
    fn open_side(&self, (at, falloff): ([f32; 3], Falloff)) -> [f32; 3] {
        let floor = self.rounds.as_ref().map(Rounds::mesh);
        floor.map_or(at, |floor| {
            self.world(|world| open_side(world, floor, (at, falloff)))
        })
    }

    /// How much of a sound at `at` (metres) is hidden.
    #[cfg(feature = "probes")]
    pub fn hides(&self, at: [f32; 3]) -> f32 {
        self.draw_here(at).0
    }

    /// How a sound that begins now is heard.
    pub fn begins(&self, place: Place) -> Reach {
        let mut hidden = Hidden::new(Reach::default());
        hidden.draw(self, &place, 0);
        hidden.arrive(Vec3::from_array(self.eye), place);
        hidden.now
    }
}

/// How a sound is heard at one moment: how much of it a wall hides
/// (`Way::wall`), and where it is heard from (metres) when it comes round.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Reach {
    pub wall: f32,
    pub heard_at: Option<Vec3>,
}

/// Where a sound is and where the lines to it go (metres), and how it falls
/// off. `behind` is the doorway behind which its owner is.
#[derive(Debug, Clone, Copy)]
pub(super) struct Place {
    pub at: [f32; 3],
    pub core: [f32; 3],
    pub falloff: Falloff,
    pub behind: Option<u32>,
}

/// A sound already playing: its number in the mixer, where it is, and how it
/// was heard last.
#[derive(Debug, Clone, Copy)]
pub(super) struct Playing {
    pub id: u64,
    pub place: Place,
    pub reach: Reach,
}

/// A loop held this frame: its name, whose it is (if anyone's), whether that is
/// the player, whose own no wall hides, where it is, and whether a wall can come
/// before it now (it has a place in the world, within earshot).
#[derive(Debug, Clone, Copy)]
pub(super) struct Held<'a> {
    pub name: &'a str,
    pub who: Option<u64>,
    pub own: bool,
    pub place: Place,
    pub heard: bool,
}

/// How one sound is heard, on the way to what its lines last said.
struct Hidden {
    now: Reach,
    /// How much of it the lines said is hidden, and the way round.
    hidden: f32,
    round: Option<Round>,
    /// From where, to where and with which doors its lines were last drawn.
    drawn: Option<Drawn>,
    /// Since which frame they are due to be drawn again.
    due: Option<u64>,
    /// Where the sound itself was in the last frame (metres).
    stood: Option<Vec3>,
}

struct Drawn {
    ear: [f32; 3],
    at: [f32; 3],
    doors: u32,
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

/// How each sound is heard, eased over `RAMP_MS`.
#[derive(Default)]
pub(super) struct Walls {
    playing: BTreeMap<u64, Hidden>,
    /// By name: several may hold a loop of one name.
    loops: BTreeMap<String, Vec<HeldLoop>>,
    /// The loops numbered so far.
    numbered: u64,
    frame: u64,
    last_ms: Option<f64>,
    /// The doors' states, those shut to a way round, and how often either has
    /// changed.
    doors: Option<Vec<u8>>,
    shut: std::collections::BTreeSet<u32>,
    doors_changed: u32,
    /// The same for the doorways into other cells.
    doors_behind: Vec<DoorsBehind>,
    /// Where each sound object of a level is open (`open_side`), by where it
    /// stands (centimetres), and which level that is.
    sides: BTreeMap<[i32; 3], [f32; 3]>,
    level: Option<Within>,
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

    /// The character went through a doorway. Every sound is heard from the same place in the world
    /// as before.
    pub fn move_along(&mut self, step: &Step) {
        let place = |at: [f32; 3]| step.place(Vec3::from_array(at)).to_array();
        for held in self.loops.values_mut().flatten() {
            held.at = place(held.at);
            held.hidden.move_along(step);
        }
        for hidden in self.playing.values_mut() {
            hidden.move_along(step);
        }
    }

    /// The sounds are in `level` from now on.
    pub fn enter(&mut self, level: Option<Within>) {
        let same = match (&self.level, &level) {
            (Some(Within::Playing(was)), Some(Within::Playing(now))) => was == now,
            (Some(Within::Standing(was)), Some(Within::Standing(now))) => was.ptr_eq(now),
            (None, None) => true,
            _ => false,
        };
        if !same {
            self.level = level;
            self.sides.clear();
        }
    }

    /// Where a sound object at `at` (metres) is open (`open_side`), worked out
    /// once.
    pub fn side(&mut self, hearing: &Hearing, at: [f32; 3], falloff: Falloff) -> [f32; 3] {
        let place = at.map(|along| (along * 100.0).round() as i32);
        let side = || hearing.open_side((at, falloff));
        *self.sides.entry(place).or_insert_with(side)
    }

    /// How each of `playing` and each of `loops` is heard at `now_ms`, in
    /// their order, each loop with its number. With no `hearing` (no level, no
    /// camera) nothing is hidden.
    pub fn step(
        &mut self,
        hearing: Option<&Hearing>,
        (now_ms, jumped): (f64, bool),
        playing: &[Playing],
        loops: &[Held],
    ) -> (Vec<Reach>, Vec<(u64, Reach)>) {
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
                same[place].hidden = Hidden::new(Reach::default());
                (same[place].id, Reach::default())
            });
            return (vec![Reach::default(); playing.len()], held.collect());
        };
        let eye = Vec3::from_array(hearing.eye);
        let passed = match self.last_ms {
            Some(last) if !jumped && now_ms >= last => (now_ms - last) as f32,
            _ => f32::INFINITY,
        };
        self.last_ms = Some(now_ms);
        if self.doors.as_deref() != hearing.doors {
            self.doors = hearing.doors.map(<[u8]>::to_vec);
            self.doors_changed += 1;
        }
        if let Some(shut) = hearing.rounds.as_ref().map(Rounds::shut)
            && self.shut != *shut
        {
            self.shut.clone_from(shut);
            self.doors_changed += 1;
        }
        let behind = hearing.behind.doors();
        if self.doors_behind != behind {
            self.doors_behind = behind;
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
            let new = || Hidden::new(sound.reach);
            let hidden = self.playing.entry(sound.id).or_insert_with(new);
            look(hidden, sound.place.core, Which::Playing(at));
        }
        for (at, (held, &place)) in loops.iter().zip(&places).enumerate() {
            let same = self.loops.get_mut(held.name).expect("placed above");
            let hidden = &mut same[place].hidden;
            if held.own {
                // It may have been someone else's until now.
                *hidden = Hidden::new(Reach::default());
                continue;
            }
            if !held.heard {
                continue;
            }
            if hidden.drawn.is_none() {
                // It begins now.
                hidden.draw(hearing, &held.place, doors);
                hidden.arrive(eye, held.place);
            } else {
                look(hidden, held.place.core, Which::Held(at));
            }
        }

        due.sort_by_key(|(since, _)| *since);
        due.truncate(MOST_CHECKS);
        self.most = self.most.max(due.len());
        for (since, which) in due {
            self.waited = self.waited.max(frame - since);
            let (hidden, place) = match which {
                Which::Playing(at) => (self.playing.get_mut(&playing[at].id), &playing[at].place),
                Which::Held(at) => (
                    (self.loops.get_mut(loops[at].name)).map(|same| &mut same[places[at]].hidden),
                    &loops[at].place,
                ),
            };
            (hidden.expect("looked at above")).draw(hearing, place, doors);
        }

        let walls = playing.iter().map(|sound| {
            let hidden = self.playing.get_mut(&sound.id).expect("put in above");
            hidden.ease(eye, sound.place, passed)
        });
        let walls = walls.collect();
        let held = (loops.iter().zip(places)).map(|(held, place)| {
            let same = self.loops.get_mut(held.name).expect("placed above");
            let reach = same[place].hidden.ease(eye, held.place, passed);
            (same[place].id, reach)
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
            .map(|(place, was)| (place, moved(was.at, held.place.at)))
            .filter(|(_, away)| held.who.is_some() || *away <= SAME_LOOP_M)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(place, _)| place)
            .unwrap_or_else(|| {
                self.numbered += 1;
                same.push(HeldLoop {
                    id: self.numbered,
                    who: held.who,
                    at: held.place.at,
                    hidden: Hidden::new(Reach::default()),
                    frame: self.frame,
                });
                same.len() - 1
            });
        same[place].at = held.place.at;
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
    fn new(now: Reach) -> Hidden {
        Hidden {
            now,
            hidden: now.wall,
            round: None,
            drawn: None,
            due: None,
            stood: None,
        }
    }

    /// Draws its lines, and looks for the way round.
    fn draw(&mut self, hearing: &Hearing, place: &Place, doors: u32) {
        (self.hidden, self.round) = hearing.draw(place);
        self.due = None;
        self.drawn = Some(Drawn {
            ear: hearing.ear,
            at: place.core,
            doors,
        });
    }

    /// The character went through a doorway. The lines are drawn again, because the walls around
    /// the listener are other ones now.
    fn move_along(&mut self, step: &Step) {
        let place = |at: Vec3| step.place(at);
        self.now.heard_at = self.now.heard_at.map(place);
        self.stood = self.stood.map(place);
        for point in self.round.iter_mut().flat_map(|round| &mut round.points) {
            *point = place(*point);
        }
        if let Some(drawn) = &mut self.drawn {
            drawn.doors = u32::MAX;
        }
    }

    /// What its lines say of it for an ear at `ear` (metres).
    fn reached(&self, ear: Vec3, place: Place) -> Reached {
        let at = (Vec3::from_array(place.at), place.falloff);
        reached(ear, at, self.hidden, self.round.as_ref())
    }

    /// Heard at once as its lines say.
    fn arrive(&mut self, ear: Vec3, place: Place) {
        let to = self.reached(ear, place);
        self.now = Reach {
            wall: to.way.wall,
            heard_at: to.round.map(|(from, long)| ear + from * long),
        };
    }

    /// Moves on to what its lines say, `passed` ms after the last time.
    fn ease(&mut self, ear: Vec3, place: Place, passed: f32) -> Reach {
        if self.drawn.is_none() {
            return self.now;
        }
        let own = Vec3::from_array(place.at);
        let stood = self.stood.replace(own).unwrap_or(own);
        if passed == f32::INFINITY {
            self.arrive(ear, place);
            return self.now;
        }
        let to = self.reached(ear, place);
        let by = passed / RAMP_MS;
        self.now.wall += (to.way.wall - self.now.wall).clamp(-by, by);
        if to.round.is_none()
            && let Some(at) = &mut self.now.heard_at
        {
            // On the way back to the sound it goes along with it. It would trail
            // behind one that runs with the listener for as long as both run.
            *at += own - stood;
        }
        self.now.heard_at = match (self.now.heard_at, to.round) {
            (None, None) => None,
            (now, to) => {
                // Turned and moved off apart: straight from one side to the
                // other the sound would pass through the listener.
                let (goes, away) =
                    to.unwrap_or(((own - ear).normalize_or_zero(), ear.distance(own)));
                let now = now.unwrap_or(own);
                let part = 1.0 - (-passed / TURN_MS).exp();
                let was = (now - ear).normalize_or(goes);
                let from = (was + (goes - was) * part).normalize_or(goes);
                let far = ear.distance(now);
                let far = far + (away - far) * part;
                let heard_at = ear + from * far;
                let there = to.is_none() && heard_at.distance(own) <= THERE * away.max(1.0);
                (!there).then_some(heard_at)
            }
        };
        self.now
    }
}
