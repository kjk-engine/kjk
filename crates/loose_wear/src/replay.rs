//! The robe solvers stepped again on a record of play (`KJK_LOOSE_RECORD`),
//! without the game, and counts of what goes wrong with the robe in each
//! frame (`kjk loose-replay`).
//!
//! Two game runs of the same moves never pose the body the same way, so
//! their recordings cannot weigh a small change to the solver. A record
//! holds the animated skeleton that the solvers read in each frame of one
//! run. Replayed, it gives the same counts every time, and every build of
//! the solvers meets the same strides.
//!
//! The body is skinned on the CPU as the game skins it, and the vertices
//! of a cloth sheet are put where the sheet draws them. A boot vertex is
//! one that the foot carries by half or more. A robe triangle is one with a
//! vertex that the moved bones carry by half or more. In a skirt that is
//! part of the legs mesh (`loose::Sheet::hangs`), the legs count as the
//! moved bones.
//!
//! There are four counts.
//!
//! - Boots through the robe's back. A boot vertex is through the robe's
//!   back when its leg passes through the robe, a ray from it toward the
//!   robe's back meets no robe triangle, and a ray toward the front meets
//!   one. The leg is the line from the hip to the knee, the ankle and the
//!   boot vertex. A boot whose leg leaves the robe by its open bottom is
//!   out of the robe, even where the robe streams along the leg past it in
//!   a kick or a roll. A boot below the hem meets nothing either way, and
//!   a boot inside the robe meets the robe both ways. A boot under a hem
//!   that flares up behind is seen under the robe, not through it, so the
//!   boot must meet no robe above it either. It must also meet no robe on
//!   one side at least, so that a camera beside the body would see it.
//!   The back is the robe's trailing side, away from the way the pelvis
//!   moves, as the side camera sees it. The rays run across
//!   the body's up axis, from the pelvis to the head. In a roll, where the
//!   body lies along the floor, a boot out of the robe's open bottom is
//!   then below the hem and does not count. A frame in which the pelvis
//!   hardly moves has no trailing side and counts nothing. A boot that the
//!   same rule finds through the robe as the model's own skin places it in
//!   that frame does not count. A KOTOR 1 Jedi robe is skinned to the legs
//!   like trousers, and in a back kick its boots already show through it
//!   as the original game draws it. For a robe with its own bones, such as
//!   pmbim, the skin places the robe with those bones at rest under their
//!   parents. That is how the original look shows in the acrobatics, whose
//!   Jedi Academy clips do not key the robe bones.
//! - Robe corners sunk in the body: the corners of robe triangles deeper
//!   than `SUNK_IN_LEG` in a leg's capsule, or than `SUNK_IN_TRUNK` of the
//!   radius in any other capsule.
//! - Crossings of the robe through itself: the robe's edges that pass
//!   through one of its triangles that does not share a corner with them.
//!   The vertices that rest at one place, such as the two sides of a seam
//!   in the texture, count as one corner.
//! - Frames with a thigh through the robe: frames in which the axis of a
//!   thigh's capsule, from the hip to the knee, passes through a triangle
//!   of the cloth sheet.
//!
//! A fifth count is the robe through the arms: the robe's edges that pass
//! through a triangle of an arm, and the arm's edges that pass through a
//! triangle of the robe, beyond those that cross at rest. Only the
//! crossings beyond those of the clips' own skin in the same frame count.
//! A cape thrown over Darth Nihilus's raised arm in his big jump went
//! through the arm.
//!
//! A sixth count is the cape held in front (`Held`): the frames in which
//! `HELD_POINTS` or more of a cape's free particles have stayed in front of
//! the chest for `HELD_FOR` or longer. Kept off the arms, Nihilus's cape
//! came forward over his shoulders in his big jump and stayed caught
//! around his arms in front of his chest for up to 2.7 s.
//!
//! A seventh count is the legs poking through the robe (`pokes::Pokes`):
//! the drawn leg and boot vertices that lie outside the robe while the
//! robe lies between them and the leg's bones, beyond those of the clips'
//! own skin in the same frame. Darth Revan's knee pads and armour plates
//! came through his leg robe in spots, while the cloth around them stayed
//! on top.
//!
//! Two measures of where the robe hangs come with them. The fall is how far
//! the robe's corners hang below the middle of the pelvis's capsule, on
//! average over the frames in which the body is upside down. The lift is
//! how far they are above it, on average and at the lowest, every tenth of
//! a second through the fall from heel record 1's high jump (`LIFT_FROM`
//! to `LIFT_TO`).
//!
//! With `Options::against`, the counts are also taken on the robe of an
//! export of another build (`--export`), such as v1 of robe physics
//! (https://github.com/kjk-engine/kjk/pull/736), frame by frame through the
//! same code. Both builds then meet the same body and the same capsules.
//!
//! The report also gives the solvers' mean time for one step of the body,
//! without the skinning and the counts.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;
use std::time::Instant;

use asset_odyssey::anim::AnimationIr;
use asset_odyssey::model::ModelIr;
use glam::{Mat4, Quat, Vec3};
use loose::{Frame, Puff};

use crate::load::Models;
use crate::model::Model;
use crate::skin::rest_of;
use crate::wearing::Wearing;

mod pokes;

pub struct Options<'a> {
    /// The body model the record moved.
    pub body: &'a str,
    pub record: &'a Path,
    /// Where to write each frame's game time and counts (CSV), if anywhere.
    pub frames: Option<&'a Path>,
    /// Where to write each frame's robe triangles, boot vertices, trailing
    /// side, up axis, solved points and capsules in the world (one JSON
    /// line a frame), if anywhere.
    pub dump: Option<&'a Path>,
    /// A folder to write every frame's skinned body into, twice: as the
    /// animation poses it, and with the solved robe (`export`).
    pub export: Option<&'a Path>,
    /// An export of another build of the same record to count the same way
    /// (`Against`).
    pub against: Option<&'a Path>,
}

/// How long the pelvis's speed is averaged over to find the robe's
/// trailing side (seconds).
const SMOOTHING: f32 = 0.1;
/// The least speed of the pelvis across its up axis that gives the robe a
/// trailing side (metres per second).
const LEAST_SPEED: f32 = 0.5;

/// The boot vertices through the robe's back in a frame from which the
/// frame counts as one where the boot shows.
const SHOWS_FROM: usize = 3;

/// How deep in a leg's capsule a corner of a robe triangle must be to count
/// as sunk in the body (metres).
const SUNK_IN_LEG: f32 = 0.03;
/// How deep in any other capsule, as a share of its radius from the axis.
/// Many robe vertices rest a little inside the trunk's capsules.
const SUNK_IN_TRUNK: f32 = 0.5;
/// The fewest sunk corners that make a frame count.
const SUNK_FROM: usize = 10;
/// The fewest crossings that make a frame count as tangled.
const CROSSED_FROM: usize = 10;

/// The capsules of the thighs, by their place in the body's list
/// (`loose::Cloth::capsules`).
const THIGHS: [usize; 2] = [8, 11];
const PELVIS: usize = 0;
/// How many of a cape's free particles in front of the chest make a frame
/// count as held (`Held`).
const HELD_POINTS: usize = 10;
/// How long a cape stays in front of the chest before it counts as held
/// (milliseconds). A cape thrown forward over the shoulders falls back
/// within this when nothing holds it.
const HELD_FOR: f64 = 500.0;
/// How far in front of the middle of the chest a particle counts as in
/// front of it (metres).
const HELD_AHEAD: f32 = 0.05;
/// The nodes at the top of each arm. An arm is every node under them.
const ARMS: [&str; 2] = ["lbicep_g", "rbicep_g"];
/// The span of game time of the lift (milliseconds).
const LIFT_FROM: f64 = 7900.0;
const LIFT_TO: f64 = 9200.0;
/// How near a tenth of a second a frame must be to give the lift (tenths
/// of a second, so 9 milliseconds).
const LIFT_NEAR: f64 = 0.09;
/// The body is upside down when its up axis points down by this much.
const UPSIDE_DOWN: f32 = -0.5;

/// One skinned mesh's vertices that the counts need.
struct Mesh {
    /// The joint matrices' rest inverses, one for each slot.
    binds: Vec<Mat4>,
    joints: Vec<usize>,
    /// Each boot vertex, by number, and the foot in `Model::feet` that
    /// carries it most.
    boots: Vec<(usize, usize)>,
    /// The robe's triangles: those with a robe vertex.
    triangles: Vec<[usize; 3]>,
    /// The share of each vertex that the moved bones carry.
    loose: Vec<f32>,
}

/// The solvers' substeps per second for the replay, from
/// `KJK_LOOSE_RATE`, to test a rate lower than the game's 240 for the
/// robes far from the camera.
fn replay_rate() -> Option<f32> {
    let rate = std::env::var("KJK_LOOSE_RATE").ok()?.parse::<f32>().ok()?;
    (rate > 0.0).then_some(rate)
}

/// The counts of one frame.
#[derive(Debug, Clone, Copy, Default)]
struct Counts {
    through: usize,
    sunk: usize,
    crossings: usize,
}

/// The counts of a whole record.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Totals {
    pub frames: usize,
    /// Frames with `SHOWS_FROM` or more boot vertices through the robe's
    /// back.
    pub shows: usize,
    pub through: usize,
    /// Frames with `SUNK_FROM` or more robe corners sunk in the body.
    pub sunk_frames: usize,
    pub sunk: usize,
    /// Frames with `CROSSED_FROM` or more crossings of the robe through
    /// itself.
    pub tangled_frames: usize,
    pub crossings: usize,
    pub most_crossings: usize,
}

impl Totals {
    fn add(&mut self, counts: Counts) {
        self.frames += 1;
        self.shows += usize::from(counts.through >= SHOWS_FROM);
        self.through += counts.through;
        self.sunk_frames += usize::from(counts.sunk >= SUNK_FROM);
        self.sunk += counts.sunk;
        self.tangled_frames += usize::from(counts.crossings >= CROSSED_FROM);
        self.crossings += counts.crossings;
        self.most_crossings = self.most_crossings.max(counts.crossings);
    }

    fn report(&self) -> String {
        format!(
            "{} frames, {} with {SHOWS_FROM} or more boot vertices through the robe's back, {} in all; {} with {SUNK_FROM} or more robe corners sunk in the body, {} in all; {} with {CROSSED_FROM} or more crossings of the robe through itself, {} in all, {} at most",
            self.frames,
            self.shows,
            self.through,
            self.sunk_frames,
            self.sunk,
            self.tangled_frames,
            self.crossings,
            self.most_crossings
        )
    }

    fn json(&self) -> serde_json::Value {
        serde_json::json!({
            "frames": self.frames,
            "boots": self.shows,
            "boot_vertices": self.through,
            "sunk": self.sunk_frames,
            "sunk_corners": self.sunk,
            "crossed": self.tangled_frames,
            "crossings": self.crossings,
            "most_crossings": self.most_crossings,
        })
    }
}

/// How far a drawn robe edge may stretch against its length in the
/// clips' own skin before `Report::stretched` counts it.
const STRETCHED: f32 = 2.0;

/// How far a robe vertex must newly stick out of the middle of its
/// neighbours, beyond the clips' own skin, for `Report::pops` to count it
/// (metres). It counts when it stuck out less than half as far in the
/// frame before. Revan's cape, drawn in his torso mesh behind his
/// shoulders, shot out and back in this way when its edges were kept
/// apart wider than the skin lays them.
const POPPED: f32 = 0.03;

/// The leg pixels left bare in a frame, of the four sides together, from
/// which `Report::bare` counts the frame: about 60 cm², a hand's width
/// of leg.
const BARE_FROM: usize = 15;
/// The fewest leg vertices poking through the robe that make a frame count.
const POKED_FROM: usize = 3;

/// The jolts the counts tell apart (m/s²): a frame whose robe shakes more
/// than these counts as a jolt.
const JOLT_LINES: [f64; 2] = [200.0, 400.0];

/// How much a drawn robe shakes over a record. Each frame, each robe
/// triangle's centre is taken against the middle of the pelvis's capsule,
/// and its acceleration from three frames in a row. The frame's jolt is
/// the 90th percentile of those accelerations.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Jolt {
    /// The median of the frames' jolts (m/s²).
    pub median: f64,
    /// The frames with a jolt above each of `JOLT_LINES`.
    pub above: [usize; 2],
}

impl Jolt {
    fn of(jolts: &[f64]) -> Jolt {
        let mut sorted = jolts.to_vec();
        sorted.sort_by(f64::total_cmp);
        Jolt {
            median: match sorted.len() {
                0 => 0.0,
                n if n % 2 == 1 => sorted[n / 2],
                n => (sorted[n / 2 - 1] + sorted[n / 2]) / 2.0,
            },
            above: JOLT_LINES.map(|line| jolts.iter().filter(|&&jolt| jolt > line).count()),
        }
    }

    fn text(&self) -> String {
        format!(
            "median {:.0} m/s², {} frames above {}, {} above {}",
            self.median, self.above[0], JOLT_LINES[0], self.above[1], JOLT_LINES[1]
        )
    }

    fn json(&self) -> serde_json::Value {
        serde_json::json!({ "median": self.median, "above": self.above })
    }
}

/// The last two frames of a robe's triangle centres against the pelvis,
/// and each frame's jolt (`Jolt`). A reset forgets the frames, so that the
/// robe's jump to its new place is not taken for a jolt.
#[derive(Default)]
struct Jolts {
    was: Vec<(f64, Vec<Vec3>)>,
    jolts: Vec<f64>,
    /// The game time of the frame each jolt is the jolt of.
    at: Vec<f64>,
}

impl Jolts {
    /// The frame at game time `ms` (milliseconds) with the robe triangles
    /// `robe`, against the pelvis's middle `pelvis`.
    fn add(&mut self, ms: f64, robe: &[[Vec3; 3]], pelvis: Vec3) {
        let centres: Vec<Vec3> = (robe.iter())
            .map(|t| (t[0] + t[1] + t[2]) / 3.0 - pelvis)
            .collect();
        if let [(t0, c0), (t1, c1)] = &self.was[..]
            && c0.len() == centres.len()
            && c1.len() == centres.len()
        {
            let (h0, h1) = ((t1 - t0) / 1000.0, (ms - t1) / 1000.0);
            if h0 > 1e-4 && h1 > 1e-4 {
                let mut accelerations: Vec<f64> = (c0.iter().zip(c1).zip(&centres))
                    .map(|((&a, &b), &c)| {
                        let (a, b, c) = (a.as_dvec3(), b.as_dvec3(), c.as_dvec3());
                        (2.0 * ((c - b) / h1 - (b - a) / h0) / (h0 + h1)).length()
                    })
                    .collect();
                if !accelerations.is_empty() {
                    accelerations.sort_by(f64::total_cmp);
                    let rank = 0.9 * (accelerations.len() - 1) as f64;
                    let (low, share) = (rank.floor() as usize, rank.fract());
                    let high = (low + 1).min(accelerations.len() - 1);
                    self.jolts
                        .push(accelerations[low] * (1.0 - share) + accelerations[high] * share);
                    self.at.push(*t1);
                }
            }
        }
        if self.was.len() == 2 {
            self.was.remove(0);
        }
        self.was.push((ms, centres));
    }

    /// The jolt of the frame at game time `ms`, once the next frame has
    /// given it.
    fn of(&self, ms: f64) -> Option<f64> {
        (self.at.last() == Some(&ms)).then(|| self.jolts[self.jolts.len() - 1])
    }
}

/// A blast of air the replay adds to a record, a test aid, from
/// `KJK_LOOSE_BLAST="seconds,distance,speed,reach,front"`: at that game
/// time, from that far away along the world's +X axis from the body's root
/// at that time, blowing toward it, as `loose::Puff::Blast`.
struct TestBlast {
    from_ms: f64,
    distance: f32,
    speed: f32,
    reach: f32,
    front: f32,
    centre: Option<Vec3>,
}

impl TestBlast {
    fn from_env() -> Option<TestBlast> {
        let given: Vec<f32> = (std::env::var("KJK_LOOSE_BLAST").ok()?.split(','))
            .filter_map(|word| word.trim().parse().ok())
            .collect();
        let [seconds, distance, speed, reach, front] = given[..] else {
            return None;
        };
        Some(TestBlast {
            from_ms: f64::from(seconds) * 1000.0,
            distance,
            speed,
            reach,
            front,
            centre: None,
        })
    }

    /// The blast at game time `ms`, for a body whose root is at `root`.
    fn at(&mut self, ms: f64, root: Vec3) -> Option<Puff> {
        if ms < self.from_ms {
            return None;
        }
        let centre = *self.centre.get_or_insert(root + Vec3::X * self.distance);
        Some(Puff::Blast {
            centre,
            way: -Vec3::X,
            front: self.front,
            speed: self.speed,
            reach: self.reach,
            age: ((ms - self.from_ms) / 1000.0) as f32,
        })
    }
}

/// A body counts as still in a frame when its pelvis and head moved less
/// than this since the frame before (metres).
const STILL: f32 = 0.001;
/// A particle's move in a frame shorter than this is not counted as a turn
/// back by `Rest` (metres).
const REVERSAL_LEAST: f32 = 0.0005;

/// How much the cloth moves while the body stands still: the still frames,
/// the turns back of particles in them (a particle's move against the
/// pelvis that reverses the frame before's), and their moves in all.
#[derive(Default)]
struct Rest {
    was: Option<(Vec3, Vec3, Vec<Vec3>, Vec<Vec3>)>,
    frames: usize,
    seconds: f64,
    reversals: usize,
    moved: f64,
    particles: usize,
}

impl Rest {
    /// The frame `seconds` after the last, with the pelvis and head at
    /// `pelvis` and `head` and the cloth's particles at `points`. The
    /// frame's turns back.
    fn add(&mut self, seconds: f64, (pelvis, head): (Vec3, Vec3), points: &[Vec3]) -> usize {
        let local: Vec<Vec3> = points.iter().map(|&p| p - pelvis).collect();
        let mut turned = 0;
        let (was_pelvis, was_head, last, moves) = match self.was.take() {
            Some(was) => was,
            None => {
                self.was = Some((pelvis, head, local, Vec::new()));
                return 0;
            }
        };
        let now: Vec<Vec3> = match last.len() == local.len() {
            true => local.iter().zip(&last).map(|(a, b)| *a - *b).collect(),
            false => Vec::new(),
        };
        let still = pelvis.distance(was_pelvis) < STILL && head.distance(was_head) < STILL;
        if still && !now.is_empty() && seconds > 0.0 {
            self.frames += 1;
            self.seconds += seconds;
            self.particles = now.len();
            self.moved += now.iter().map(|d| f64::from(d.length())).sum::<f64>();
            if moves.len() == now.len() {
                turned = (now.iter().zip(&moves))
                    .filter(|(a, b)| {
                        a.length() > REVERSAL_LEAST
                            && b.length() > REVERSAL_LEAST
                            && a.dot(**b) < 0.0
                    })
                    .count();
                self.reversals += turned;
            }
        }
        self.was = Some((pelvis, head, local, if still { now } else { Vec::new() }));
        turned
    }

    /// The turns back a particle a second, and the mean move (mm/s).
    fn rates(&self) -> (f64, f64) {
        let per = |n: f64| n / (self.particles.max(1) as f64 * self.seconds.max(1e-9));
        (per(self.reversals as f64), per(self.moved) * 1000.0)
    }

    fn text(&self) -> String {
        let (turns, moved) = self.rates();
        format!(
            "at rest: {} still frames ({:.1} s), {turns:.2} turns back a particle a second, {moved:.1} mm/s mean move",
            self.frames, self.seconds,
        )
    }
}

/// What a replay found on one record.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Report {
    /// The body model's name.
    pub model: String,
    pub ours: Totals,
    /// The counts on the export of another build (`Options::against`).
    pub against: Option<Totals>,
    /// The cloth sheet's own count of its crossings through itself: the
    /// frames with `CROSSED_FROM` or more, and how many in all.
    pub sheet: Option<(usize, usize)>,
    /// The solvers' mean time for one step of the body (microseconds).
    pub step_us: f64,
    /// Frames with a thigh's axis through the cloth sheet.
    pub thigh: usize,
    /// Frames with `BARE_FROM` or more leg pixels that the robe leaves
    /// bare where the clips' own skin covers them, and those pixels in all
    /// (`pictures::bare_legs`).
    pub bare: (usize, usize),
    /// The same on the export of another build (`Options::against`).
    pub against_bare: Option<(usize, usize)>,
    /// How much the drawn robe shakes, this build's and the other build's
    /// (`Jolts`).
    pub jolts: (Jolt, Option<Jolt>),
    /// Frames with a drawn robe edge stretched more than `STRETCHED` times
    /// its length in the clips' own skin, and those edges in all.
    pub stretched: (usize, usize),
    /// Frames in which the robe and the arms pass through each other
    /// (`Arms`) more than in the clips' own skin, and those extra crossings
    /// in all. The second pair is the frames and the crossings in the
    /// clips' own skin.
    pub arms: [(usize, usize); 2],
    /// The frames in which a cape is held in front of the chest (`Held`),
    /// and the longest time it stayed there (seconds).
    pub held: (usize, f64),
    /// How much the drawn cloth shakes (`Jitter`): the shakes a drawn
    /// vertex a second, and the same for the clips' own skin.
    pub jitter: (f64, f64),
    /// Frames in which a robe vertex pops out of its neighbours
    /// (`Topology::sticking_out`), and those pops in all.
    pub pops: (usize, usize),
    /// Frames in which `POKED_FROM` or more drawn leg and boot vertices
    /// poke through the robe (`pokes::Pokes`) beyond those of the clips' own
    /// skin, and those vertices in all.
    pub poked: (usize, usize),
    /// How much the cloth moves while the body stands still (`Rest`).
    pub rest: String,
    /// The turns back a cloth particle a second while the body stands
    /// still (`Rest`).
    pub rest_turns: f64,
    /// How far the robe hangs below the pelvis on average while the body
    /// is upside down (metres), when it ever is.
    pub fall: Option<f64>,
    /// Each tenth of a second in the lift's span: the game time (seconds),
    /// and how far the robe is above the pelvis on average and at its
    /// lowest (metres).
    pub lift: Vec<(f64, f64, f64)>,
    /// The hair's counts, when the record holds a head with hair.
    pub hair: Option<HairCounts>,
}

/// How deep a free point of hair may sink in the body past the depth of
/// its skinned place before it counts (metres).
const HAIR_SUNK: f32 = 0.01;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct HairCounts {
    pub strands: usize,
    pub points: usize,
    /// Frames with a free point of hair sunk in the body more than
    /// `HAIR_SUNK` deeper than its skinned place, and those points in all.
    pub sunk: (usize, usize),
    /// How much the hair shakes (`Jolts`, on its points).
    pub jolts: Jolt,
    /// How much the hair moves while the body stands still (`Rest`, on its
    /// free points): the still frames, the turns back a point a second, and
    /// the mean move (mm/s). Both are 0 without a still frame.
    pub rest: (usize, f64, f64),
}

impl HairCounts {
    fn text(&self) -> String {
        format!(
            "hair: {} strands, {} points; {} frames with hair sunk in the body, {} points in all; jolts: {}; at rest: {} still frames, {:.2} turns back a point a second, {:.1} mm/s mean move",
            self.strands,
            self.points,
            self.sunk.0,
            self.sunk.1,
            self.jolts.text(),
            self.rest.0,
            self.rest.1,
            self.rest.2
        )
    }

    fn json(&self) -> serde_json::Value {
        serde_json::json!({
            "strands": self.strands,
            "points": self.points,
            "sunk": { "frames": self.sunk.0, "points": self.sunk.1 },
            "jolts": self.jolts.json(),
            "rest": { "frames": self.rest.0, "turns": self.rest.1, "move": self.rest.2 },
        })
    }
}

/// How many free points of the strands in `view` sink in its capsules more
/// than `HAIR_SUNK` deeper than their skinned places.
fn hair_sunk(view: &loose::View) -> usize {
    let depth = |p: Vec3| {
        (view.capsules.iter())
            .map(|&([a, b], radius, _)| radius - p.distance(ragdoll::closest_on_segment(p, a, b)))
            .fold(0.0f32, f32::max)
    };
    (view.positions.iter().zip(&view.targets).zip(&view.parents))
        .filter(|((_, _), parent)| parent.is_some())
        .filter(|((at, target), _)| depth(**at) > depth(**target) + HAIR_SUNK)
        .count()
}

impl Report {
    /// The report as `kjk loose-replay` prints it.
    pub fn text(&self) -> String {
        let mut report = format!(
            "{}: {}; the solvers took {:.1} µs a step",
            self.model,
            self.ours.report(),
            self.step_us
        );
        if let Some((tangled, crossings)) = self.sheet {
            let _ = write!(
                report,
                "\nthe sheet alone: {tangled} frames with {CROSSED_FROM} or more crossings through itself, {crossings} in all"
            );
        }
        if let Some(against) = &self.against {
            let _ = write!(report, "\nagainst: {}", against.report());
        }
        let _ = write!(
            report,
            "\n{} frames with a thigh through the sheet; {} frames with {BARE_FROM} or more leg pixels left bare, {} in all",
            self.thigh, self.bare.0, self.bare.1
        );
        if let Some((frames, pixels)) = self.against_bare {
            let _ = write!(report, "; against: {frames} frames, {pixels} in all");
        }
        let _ = write!(
            report,
            "\n{} frames with robe edges stretched more than {STRETCHED} times, {} in all",
            self.stretched.0, self.stretched.1
        );
        let _ = write!(
            report,
            "\n{} frames with the robe through an arm more than in the clips' own skin, {} more crossings in all; the skin: {} frames, {} crossings",
            self.arms[0].0, self.arms[0].1, self.arms[1].0, self.arms[1].1
        );
        let _ = write!(
            report,
            "\n{} frames with the cape held in front of the chest, the longest for {:.2} s",
            self.held.0, self.held.1
        );
        let _ = write!(
            report,
            "\nthe drawn cloth shakes {:.3} times a vertex a second, the clips' own skin {:.3}",
            self.jitter.0, self.jitter.1
        );
        let _ = write!(
            report,
            "\n{} frames with a robe vertex popping out more than {:.0} cm from its neighbours, {} pops in all",
            self.pops.0,
            POPPED * 100.0,
            self.pops.1
        );
        let _ = write!(
            report,
            "\n{} frames with {POKED_FROM} or more leg vertices poking through the robe beyond the clips' own skin, {} in all",
            self.poked.0, self.poked.1
        );
        let _ = write!(report, "\n{}", self.rest);
        let _ = write!(report, "\njolts: {}", self.jolts.0.text());
        if let Some(theirs) = &self.jolts.1 {
            let _ = write!(report, "; against: {}", theirs.text());
        }
        if let Some(fall) = self.fall {
            let _ = write!(
                report,
                "; upside down, the robe hangs {fall:+.2} m below the pelvis"
            );
        }
        if let Some(hair) = &self.hair {
            let _ = write!(report, "\n{}", hair.text());
        }
        report
    }

    pub fn json(&self) -> serde_json::Value {
        serde_json::json!({
            "model": self.model,
            "ours": self.ours.json(),
            "against": self.against.as_ref().map(Totals::json),
            "sheet": self.sheet.map(|(frames, crossings)| serde_json::json!({ "crossed": frames, "crossings": crossings })),
            "step_us": self.step_us,
            "thigh": self.thigh,
            "bare": { "frames": self.bare.0, "pixels": self.bare.1 },
            "against_bare": self.against_bare.map(|(frames, pixels)| serde_json::json!({ "frames": frames, "pixels": pixels })),
            "stretched": { "frames": self.stretched.0, "edges": self.stretched.1 },
            "arms": (self.arms.iter())
                .map(|(frames, crossings)| serde_json::json!({ "frames": frames, "crossings": crossings }))
                .collect::<Vec<_>>(),
            "held": { "frames": self.held.0, "longest": self.held.1 },
            "jitter": self.jitter.0,
            "skin_jitter": self.jitter.1,
            "pops": { "frames": self.pops.0, "pops": self.pops.1 },
            "poked": { "frames": self.poked.0, "vertices": self.poked.1 },
            "rest_turns": self.rest_turns,
            "jolts": self.jolts.0.json(),
            "against_jolts": self.jolts.1.as_ref().map(Jolt::json),
            "fall": self.fall,
            "lift": (self.lift.iter())
                .map(|&(at, mean, lowest)| serde_json::json!({ "s": at, "mean": mean, "lowest": lowest }))
                .collect::<Vec<_>>(),
            "hair": self.hair.as_ref().map(HairCounts::json),
        })
    }
}

/// One frame of a replay, as `replay_with` shows it to its caller.
pub struct Seen<'a> {
    /// The game time (milliseconds).
    pub ms: f64,
    pub ir: &'a ModelIr,
    pub pelvis: usize,
    /// Each node's matrix in the world after the solvers.
    pub world: &'a [Mat4],
    /// The share of each vertex of each skinned mesh that the moved bones
    /// carry. A mesh that is not skinned has an empty list.
    pub loose: &'a [Vec<f32>],
    /// Each skinned mesh's vertices in the world, with the solved robe,
    /// one list for each mesh of `ir`. A mesh that is not skinned has an
    /// empty list.
    pub solved: &'a [Vec<Vec3>],
    /// The same as the clips pose them.
    pub animated: &'a [Vec<Vec3>],
    /// The same of the build that `Options::against` exported, in the
    /// frames it has.
    pub against: Option<&'a [Vec<Vec3>]>,
    /// The hair's strands in the world, each link as its two ends.
    pub hair: &'a [[Vec3; 2]],
    /// The leg vertices poking through the solved robe (`pokes::Pokes`),
    /// each with its cause, by its place in `pokes::Cause`.
    pub pokes: &'a [(Vec3, usize)],
}

/// A body model and the clips of its supermodel chain, read once and
/// replayed on as many records as wanted.
pub struct Worn {
    pub ir: ModelIr,
    pub clips: Vec<AnimationIr>,
    /// The head model hung on the body, whose hair the record moves.
    pub head: Option<ModelIr>,
    pub game: vfs::Game,
}

impl Worn {
    /// Body model `name` of `models`, with the head model `head` hung on it.
    pub fn read(models: &mut Models, name: &str, head: Option<&str>) -> Result<Worn, String> {
        let ir = (models.get(name)?)
            .ok_or(format!("{name}.mdl: not found"))?
            .clone();
        let clips = models.chain_clips(&ir)?;
        let head = match head {
            Some(head) => Some(
                (models.get(head)?)
                    .ok_or(format!("{head}.mdl: not found"))?
                    .clone(),
            ),
            None => None,
        };
        Ok(Worn {
            ir,
            clips,
            head,
            game: models.game,
        })
    }
}

/// Steps the solvers of `options.body` on the record and counts, in each
/// frame, what goes wrong with the robe.
pub fn replay(models: &mut Models, options: &Options) -> Result<Report, String> {
    let head = crate::record::head_of(options.record, options.body)?;
    replay_with(
        &Worn::read(models, options.body, head.as_deref())?,
        options,
        |_| {},
    )
}

/// `replay` on the body `worn`, with each frame shown to `seen` after its
/// counts.
pub fn replay_with(
    worn: &Worn,
    options: &Options,
    mut seen: impl FnMut(&Seen),
) -> Result<Report, String> {
    crate::model::tune();
    let ir = &worn.ir;
    let steps = crate::record::read(options.record)?;
    let clips: Vec<&AnimationIr> = worn.clips.iter().collect();
    let model = Model::new(ir, worn.head.as_ref(), &clips, Some(worn.game))
        .ok_or(format!("{}: no robe solver", ir.name))?;
    let head_nodes = model.head_nodes().unwrap_or(0);
    let rest = rest_of(ir);
    let parents: Vec<Option<usize>> = rest.iter().map(|(parent, ..)| *parent).collect();
    let leg_nodes: Vec<[usize; 3]> = (model.feet.iter())
        .map(|&foot| {
            let knee = parents[foot].unwrap_or(foot);
            [parents[knee].unwrap_or(knee), knee, foot]
        })
        .collect();
    let mut hangs: Vec<&[Option<f32>]> = vec![&[]; ir.meshes.len()];
    if let Some(sheet) = model.sheet() {
        for (&mesh, list) in sheet.meshes.iter().zip(&sheet.hangs) {
            hangs[mesh] = list;
        }
    }
    let legs: Vec<usize> = leg_nodes.iter().flatten().copied().collect();
    let meshes = meshes(ir, (model.bones(), &model.feet), (&hangs, &legs));
    let loose: Vec<Vec<f32>> = (meshes.iter())
        .map(|mesh| mesh.as_ref().map_or(Vec::new(), |mesh| mesh.loose.clone()))
        .collect();
    let rest_locals: Vec<Frame> = (rest.iter())
        .map(|&(_, translation, rotation)| Frame::new(translation, rotation))
        .collect();
    let rest_world = world_of(&parents, &rest_locals, Frame::IDENTITY);
    let topology = Topology::new(ir, &meshes, &rest_world);
    let arm_nodes: Vec<usize> = (0..parents.len())
        .filter(|&node| {
            std::iter::successors(Some(node), |&n| parents[n])
                .any(|n| (ARMS.iter()).any(|arm| ir.nodes[n].name.eq_ignore_ascii_case(arm)))
        })
        .collect();
    let arm_mesh = Arms::new(ir, (&meshes, &topology), &arm_nodes, &rest_world);
    let leg_trees: Vec<Vec<usize>> = (leg_nodes.iter())
        .map(|&[hip, ..]| {
            (0..parents.len())
                .filter(|&node| {
                    std::iter::successors(Some(node), |&n| parents[n]).any(|n| n == hip)
                })
                .collect()
        })
        .collect();
    let mut rest_at = Vec::new();
    skin_meshes(ir, &meshes, &rest_world, &mut rest_at);
    let rest_lines: Vec<[Vec3; 3]> = (leg_nodes.iter())
        .map(|nodes| nodes.map(|node| rest_world[node].w_axis.truncate()))
        .collect();
    let leg_vertices = pokes::Pokes::new(
        ir,
        (&meshes, &topology),
        &leg_trees,
        (&rest_at, &rest_lines),
    );
    let pelvis = ir
        .node_index(asset_odyssey::hooks::PELVIS)
        .ok_or("no pelvis")?;
    let head = (ir.node_index(asset_odyssey::hooks::HEAD_HOOK))
        .or_else(|| ir.node_index(asset_odyssey::hooks::HEAD))
        .ok_or("no head hook and no head")?;
    let mut dump = match options.dump {
        Some(path) => Some(std::io::BufWriter::new(
            std::fs::File::create(path).map_err(|why| format!("{}: {why}", path.display()))?,
        )),
        None => None,
    };
    let mut export = match options.export {
        Some(dir) => Some(Export::new(dir, ir, &meshes)?),
        None => None,
    };
    let mut against = match options.against {
        Some(dir) => Some(Against::read(dir, ir, &meshes)?),
        None => None,
    };
    let mut wearing = Wearing::new(&model);
    let mut test_blast = TestBlast::from_env();
    if let Some(rate) = replay_rate() {
        wearing.set_rate(rate);
    }
    let mut body = None;
    let mut csv = String::from(
        "ms,through,sunk,crossings,bare,jolt_before,skinned_crossings,stretched,turned,against_through,against_sunk,against_crossings,thigh,sheet,hair_sunk,arms,skinned_arms,in_front,jitter,pops\n",
    );
    let (mut ours, mut theirs) = (Totals::default(), Totals::default());
    let (mut stepped, mut solving) = (0usize, 0.0f64);
    let (mut sheet_tangled, mut sheet_crossings) = (0usize, 0usize);
    let (mut thigh, mut falls, mut lift) = (0usize, Vec::new(), Vec::new());
    let mut bare = (0usize, 0usize);
    let mut their_bare = (0usize, 0usize);
    let mut stretched = (0usize, 0usize);
    let (mut pops, mut sticking) = ((0usize, 0usize), Vec::new());
    let mut arms = [(0usize, 0usize); 2];
    let mut poked = (0usize, 0usize);
    let mut held = Held::default();
    let mut jitter = Jitter::default();
    let mut skin_jitter = Jitter::default();
    let mut rest = Rest::default();
    let mut their_rest = Rest::default();
    // `KJK_REST_WINDOWS="3.2-4.0,11.2-12.0"` measures the rest only in these
    // spans of game time (seconds), a test aid.
    let rest_windows: Vec<(f64, f64)> = (std::env::var("KJK_REST_WINDOWS")
        .unwrap_or(String::new()))
    .split(',')
    .filter_map(|span| {
        let (from, to) = span.split_once('-')?;
        Some((from.trim().parse().ok()?, to.trim().parse().ok()?))
    })
    .collect();
    let mut rest_ms: Option<f64> = None;
    let (mut jolts, mut their_jolts) = (Jolts::default(), Jolts::default());
    let mut locals = Vec::new();
    let mut last_ms = None;
    let (mut moving, mut heading) = (None, Vec3::ZERO);
    let mut animated_at: Vec<Vec<Vec3>> = Vec::new();
    let mut hair_links: Vec<[Vec3; 2]> = Vec::new();
    let mut hair = HairCounts::default();
    let mut hair_jolts = Jolts::default();
    let mut hair_rest = Rest::default();
    let mut solved_at: Vec<Vec<Vec3>> = Vec::new();
    // How the cloth draws each vertex of each mesh: P a particle, F a
    // follower, S by its skin, - not by the cloth, and its hang share when
    // it is in a legs skirt. A debugging aid for `KJK_POKES_EACH`.
    let mut drawn_as: Vec<Vec<(char, Option<f32>)>> = (ir.meshes.iter())
        .map(|m| vec![('-', None); m.positions.len()])
        .collect();
    let mut particle_of: Vec<Vec<Option<usize>>> = (ir.meshes.iter())
        .map(|m| vec![None; m.positions.len()])
        .collect();
    if let (Some(sheet), Some(cloth)) = (model.sheet(), wearing.cloth.as_ref()) {
        for (index, &mesh) in sheet.meshes.iter().enumerate() {
            for (&v, particle) in
                (sheet.pattern.drawn_of(index).iter()).zip(cloth.drawn_particles(index))
            {
                particle_of[mesh][v as usize] = particle;
            }
        }
    }
    if let Some(sheet) = model.sheet() {
        for (index, &mesh) in sheet.meshes.iter().enumerate() {
            for (&v, kind) in
                (sheet.pattern.drawn_of(index).iter()).zip(sheet.pattern.drawn_kinds(index))
            {
                drawn_as[mesh][v as usize].0 = kind;
            }
            for (v, hang) in sheet.hangs[index].iter().enumerate() {
                drawn_as[mesh][v].1 = *hang;
            }
        }
    }
    for step in &steps {
        if step.model != model.name {
            continue;
        }
        if *body.get_or_insert(step.body) != step.body {
            continue;
        }
        let frame = |n: &[f32]| {
            Frame::new(
                Vec3::new(n[0], n[1], n[2]),
                Quat::from_xyzw(n[3], n[4], n[5], n[6]),
            )
        };
        let placed = frame(&step.root);
        locals.clear();
        locals.extend(step.locals.as_chunks::<7>().0.iter().map(|n| frame(n)));
        if locals.len() > parents.len() && !step.v2 {
            locals.truncate(parents.len());
        }
        if step.head != model.head && head_nodes > 0 {
            return Err(format!(
                "a step of the record wears the head {:?}, and the replay hung {:?}",
                step.head, model.head
            ));
        }
        if locals.len() > parents.len() && head_nodes == 0 {
            locals.truncate(parents.len());
        }
        if locals.len() != parents.len() + head_nodes {
            return Err(format!(
                "the record has {} nodes and {} has {} with its head's",
                locals.len(),
                ir.name,
                parents.len() + head_nodes
            ));
        }
        if let Some(wind) = step.wind {
            wearing.set_wind(Vec3::from_array(wind));
        }
        let mut puffs = step.puffs.clone();
        if let Some(blast) = &mut test_blast {
            puffs.extend(blast.at(step.ms, Vec3::new(step.root[0], step.root[1], step.root[2])));
        }
        wearing.set_puffs(&puffs);
        let animated = world_of(&parents, &locals[..parents.len()], placed);
        let started = Instant::now();
        if step.dt.is_none() {
            jolts.was.clear();
            their_jolts.was.clear();
            hair_jolts.was.clear();
        }
        wearing.step_locals(step.dt, (placed, step.floor, step.risen), &mut locals);
        solving += started.elapsed().as_secs_f64();
        stepped += 1;
        let world = world_of(&parents, &locals[..parents.len()], placed);
        let pelvis_at = world[pelvis].w_axis.truncate();
        let ms = step.ms;
        if let Some((at, then)) = moving.replace((pelvis_at, ms))
            && ms > then
        {
            let velocity = (pelvis_at - at) / ((ms - then) / 1000.0) as f32;
            let share = (((ms - then) / 1000.0) as f32 / SMOOTHING).min(1.0);
            heading = heading.lerp(velocity, share);
        }
        let previous_ms = last_ms;
        if last_ms.replace(ms) == Some(ms) {
            continue;
        }
        skin_meshes(ir, &meshes, &world, &mut solved_at);
        skin_meshes(ir, &meshes, &animated, &mut animated_at);
        if let (Some(cloth), Some(sheet)) = (&wearing.cloth, model.sheet()) {
            for (index, &mesh) in sheet.meshes.iter().enumerate() {
                let Some(at) = solved_at.get_mut(mesh) else {
                    continue;
                };
                let drawn = cloth.drawn_of(index);
                for (&vertex, &(place, _)) in sheet.pattern.drawn_of(index).iter().zip(drawn) {
                    if let Some(slot) = at.get_mut(vertex as usize) {
                        *slot = place;
                    }
                }
            }
        }
        let jittered = match (&wearing.cloth, model.sheet()) {
            (Some(_), Some(sheet)) => {
                let to_pelvis = world[pelvis].inverse();
                let from_pelvis = animated[pelvis].inverse();
                let (mut drawn, mut skin) = (Vec::new(), Vec::new());
                for (index, &mesh) in sheet.meshes.iter().enumerate() {
                    let (Some(now), Some(then)) = (solved_at.get(mesh), animated_at.get(mesh))
                    else {
                        continue;
                    };
                    for &v in sheet.pattern.drawn_of(index) {
                        let v = v as usize;
                        let (Some(a), Some(b)) = (now.get(v), then.get(v)) else {
                            continue;
                        };
                        drawn.push(to_pelvis.transform_point3(*a));
                        skin.push(from_pelvis.transform_point3(*b));
                    }
                }
                let since = previous_ms.map_or(0.0, |was| (ms - was) / 1000.0);
                skin_jitter.add(since, &skin);
                jitter.add(since, &drawn)
            }
            _ => 0,
        };
        if let Some(export) = export.as_mut() {
            let up = (world[head].w_axis - world[pelvis].w_axis).truncate();
            export.frame(&meshes, (&animated_at, &solved_at), (ms, pelvis_at, up))?;
        }
        let up = (world[head].w_axis - world[pelvis].w_axis)
            .truncate()
            .normalize_or(Vec3::Z);
        let across = heading - up * heading.dot(up);
        let back = -across.normalize_or_zero();
        let moving_across = across.length() >= LEAST_SPEED;
        let capsules: Vec<([Vec3; 2], f32, bool)> = match (&wearing.cloth, &wearing.solver) {
            (Some(cloth), _) => cloth.capsules().collect(),
            (None, Some(solver)) => {
                let view = solver.view();
                (view.capsules.iter())
                    .map(|(ends, radius, leg)| (ends.map(|p| view.anchor.point(p)), *radius, *leg))
                    .collect()
            }
            (None, None) => Vec::new(),
        };
        let boots = boots_of(&meshes, &solved_at);
        let legs: Vec<[Vec3; 3]> = (leg_nodes.iter())
            .map(|nodes| nodes.map(|node| world[node].w_axis.truncate()))
            .collect();
        let skinned_through = match moving_across {
            true => through(&topology.robe(&animated_at), &boots, &legs, (back, up)),
            false => Vec::new(),
        };
        let count = |at: &[Vec<Vec3>]| {
            let robe = topology.robe(at);
            Counts {
                through: match moving_across {
                    true => (through(&robe, &boots, &legs, (back, up)).iter())
                        .zip(&skinned_through)
                        .filter(|&(&now, &own)| now && !own)
                        .count(),
                    false => 0,
                },
                sunk: sunk(&robe, &capsules),
                crossings: topology.crossings(at),
            }
        };
        let points: Vec<Vec3> = match (&wearing.cloth, &wearing.solver) {
            (Some(cloth), _) => cloth.particles().map(|(p, _)| p).collect(),
            (None, Some(solver)) => {
                let view = solver.view();
                (view.positions.iter())
                    .map(|p| view.anchor.point(*p))
                    .collect()
            }
            (None, None) => Vec::new(),
        };
        let head_at = world[head].w_axis.truncate();
        let since = rest_ms.replace(ms).map_or(0.0, |was| (ms - was) / 1000.0);
        let in_window = rest_windows.is_empty()
            || (rest_windows.iter()).any(|&(from, to)| (from..to).contains(&(ms / 1000.0)));
        let centres = |at: &[Vec<Vec3>]| -> Vec<Vec3> {
            (topology.robe(at).iter())
                .map(|t| (t[0] + t[1] + t[2]) / 3.0)
                .collect()
        };
        let turned = match in_window {
            true => rest.add(since, (pelvis_at, head_at), &centres(&solved_at)),
            false => {
                rest.was = None;
                0
            }
        };
        let sheet: &[[u32; 3]] = wearing
            .cloth
            .as_ref()
            .map_or(&[], |cloth| cloth.triangles());
        let thigh_now = thigh_through(&points, sheet, &capsules);
        thigh += usize::from(thigh_now);
        let robe = topology.robe(&solved_at);
        if let Some(&([a, b], ..)) = capsules.get(PELVIS) {
            jolts.add(ms, &robe, (a + b) / 2.0);
            let middle = (f64::from(a.z) + f64::from(b.z)) / 2.0;
            let heights = || robe.iter().flatten().map(|p| f64::from(p.z));
            let corners = (robe.len() * 3) as f64;
            if up.z <= UPSIDE_DOWN && corners > 0.0 {
                falls.push(heights().map(|z| middle - z).sum::<f64>() / corners);
            }
            let tenths = ms / 100.0;
            if (LIFT_FROM..=LIFT_TO).contains(&ms)
                && (tenths - tenths.round()).abs() < LIFT_NEAR
                && corners > 0.0
            {
                let mean = heights().sum::<f64>() / corners - middle;
                let lowest = heights().fold(f64::MAX, f64::min) - middle;
                lift.push((ms / 1000.0, mean, lowest));
            }
        }
        if let Some(file) = dump.as_mut() {
            use std::io::Write;
            let (free, skinned): (Vec<bool>, Vec<[f32; 3]>) = match &wearing.cloth {
                Some(cloth) => (
                    cloth.particles().map(|(_, free)| free).collect(),
                    cloth.skinned_places().map(|p| p.to_array()).collect(),
                ),
                None => Default::default(),
            };
            let hangs: Vec<(f32, bool)> = (wearing.cloth.iter())
                .flat_map(|cloth| cloth.hangs())
                .collect();
            let line = serde_json::json!({
                "ms": ms,
                "free": free,
                "skinned": skinned,
                "hangs": hangs,
                "back": back.to_array(),
                "up": up.to_array(),
                "boots": boots.iter().map(|(p, _)| p.to_array()).collect::<Vec<_>>(),
                "robe": (robe.iter())
                    .map(|t| t.map(|p| p.to_array()))
                    .collect::<Vec<_>>(),
                "skinned_robe": (topology.robe(&animated_at).iter())
                    .map(|t| t.map(|p| p.to_array()))
                    .collect::<Vec<_>>(),
                "points": points.iter().map(|p| p.to_array()).collect::<Vec<_>>(),
                "sheet": sheet,
                "capsules": (capsules.iter())
                    .map(|(ends, radius, leg)| (ends[0].to_array(), ends[1].to_array(), radius, leg))
                    .collect::<Vec<_>>(),
                "cape": wearing.cloth.as_ref().map(|cloth| cloth.capes().to_vec()),
                "drawn": wearing.cloth.as_ref().map(|cloth| (cloth.drawn_capsules())
                    .map(|(ends, radius, limb)| (ends[0].to_array(), ends[1].to_array(), radius, format!("{limb:?}")))
                    .collect::<Vec<_>>()),
            });
            writeln!(file, "{line}").map_err(|why| format!("the dump: {why}"))?;
        }
        let mine = count(&solved_at);
        // `KJK_CROSS_PAIRS="13.2-14.2"` prints, for each frame in that span
        // of game time (seconds), the robe's crossings by the meshes of the
        // edge and the triangle and how the cloth draws their vertices: P a
        // particle, F a follower, S by its skin, - not by the cloth.
        if let Ok(span) = std::env::var("KJK_CROSS_PAIRS")
            && let Some((from, to)) = span.split_once('-')
            && (from.parse::<f64>().unwrap_or(0.0)..=to.parse::<f64>().unwrap_or(0.0))
                .contains(&(ms / 1000.0))
        {
            let mut kinds: Vec<Vec<char>> = ir
                .meshes
                .iter()
                .map(|m| vec!['-'; m.positions.len()])
                .collect();
            if let (Some(sheet), Some(_)) = (model.sheet(), &wearing.cloth) {
                for (index, &mesh) in sheet.meshes.iter().enumerate() {
                    for (&v, kind) in sheet
                        .pattern
                        .drawn_of(index)
                        .iter()
                        .zip(sheet.pattern.drawn_kinds(index))
                    {
                        kinds[mesh][v as usize] = kind;
                    }
                }
            }
            for (label, at) in [("ours", &solved_at), ("skin", &animated_at)] {
                let mut pairs: BTreeMap<(String, String), usize> = BTreeMap::new();
                for (e, t) in topology.crossing(at) {
                    if topology.at_rest.contains(&(e, t)) {
                        continue;
                    }
                    let name = |mesh: usize| ir.nodes[ir.meshes[mesh].node].name.clone();
                    let edge = topology.edges[e].1[0];
                    let (tm, tv) = topology.triangles[t];
                    let kind = |m: usize, v: usize| kinds[m][v];
                    let mut ek = [kind(edge[0].0, edge[0].1), kind(edge[1].0, edge[1].1)];
                    ek.sort();
                    let mut tk = tv.map(|v| kind(tm, v));
                    tk.sort();
                    let what = format!(
                        "{}:{}{}/{}:{}",
                        name(edge[0].0),
                        ek[0],
                        ek[1],
                        name(tm),
                        tk.iter().collect::<String>()
                    );
                    *pairs.entry((what, String::new())).or_default() += 1;
                }
                eprintln!("pairs {label} {:.2} {pairs:?}", ms / 1000.0);
            }
        }
        ours.add(mine);
        let sheet_now = wearing.cloth.as_ref().map(|cloth| cloth.crossings());
        if let Some(crossings) = sheet_now {
            sheet_tangled += usize::from(crossings >= CROSSED_FROM);
            sheet_crossings += crossings;
        }
        let theirs_at = match against.as_mut() {
            Some(against) => against.at(ms),
            None => None,
        };
        match (in_window, theirs_at) {
            (true, Some(theirs)) => {
                their_rest.add(since, (pelvis_at, head_at), &centres(theirs));
            }
            _ => their_rest.was = None,
        }
        let other = theirs_at.map(count);
        if let (Some(theirs), Some(&([a, b], ..))) = (theirs_at, capsules.get(PELVIS)) {
            their_jolts.add(ms, &topology.robe(theirs), (a + b) / 2.0);
        }
        if let Some(other) = other {
            theirs.add(other);
        }
        hair_links.clear();
        let mut hair_now = 0;
        if let Some(tress) = &wearing.tress {
            let view = tress.solver().view();
            let world_at = |p: Vec3| view.anchor.point(p);
            hair_links.extend((view.parents.iter().enumerate()).filter_map(|(k, parent)| {
                Some([
                    world_at(view.positions[(*parent)?]),
                    world_at(view.positions[k]),
                ])
            }));
            let sunk = hair_sunk(&view);
            hair_now = sunk;
            hair.sunk.0 += usize::from(sunk > 0);
            hair.sunk.1 += sunk;
            let points: Vec<[Vec3; 3]> =
                (view.positions.iter()).map(|&p| [world_at(p); 3]).collect();
            hair_jolts.add(ms, &points, pelvis_at);
            // A strand's root is pinned to the head, so only the free points
            // count.
            let points: Vec<Vec3> = (points.iter().zip(&view.parents))
                .filter(|(_, parent)| parent.is_some())
                .map(|(p, _)| p[0])
                .collect();
            match in_window {
                true => {
                    hair_rest.add(since, (pelvis_at, head_at), &points);
                }
                false => hair_rest.was = None,
            }
        }
        let poking = leg_vertices.poking(&topology, &solved_at, &legs);
        let skin_poking: std::collections::BTreeSet<(usize, usize)> =
            (leg_vertices.poking(&topology, &animated_at, &legs).iter())
                .map(|poke| (poke.mesh, poke.vertex))
                .collect();
        let poking: Vec<&pokes::Poke> = (poking.iter())
            .filter(|poke| !skin_poking.contains(&(poke.mesh, poke.vertex)))
            .collect();
        poked.0 += usize::from(poking.len() >= POKED_FROM);
        poked.1 += poking.len();
        let hold = |mesh: usize, vertex: usize, seen: Vec3| {
            let cloth = wearing.cloth.as_ref()?;
            let particle = (*particle_of.get(mesh)?.get(vertex)?)?;
            cloth.leg_hold(particle, seen)
        };
        let causes: Vec<pokes::Cause> = (poking.iter())
            .map(|poke| {
                let leg = leg_vertices.leg_of(poke.mesh, poke.vertex).unwrap_or(0);
                pokes::cause(&topology, &animated_at, &legs[leg], poke, hold)
            })
            .collect();
        // `KJK_POKES_EACH=1` prints each leg vertex poking through the robe
        // as "POKE seconds mesh vertex capsule out from_line cause corners",
        // where the capsule is the nearest to it, out is how far it lies
        // outside that capsule (metres), and the corners are those of the
        // robe triangle it comes through, drawn as `drawn_as` says, with L
        // and its hang share for a corner in a legs skirt, and its leg hold
        // (`loose::Cloth::leg_hold`) as fitted/contact/now/distance/vertex.
        if std::env::var("KJK_POKES_EACH").is_ok() {
            let capsule_names: Vec<&str> = (wearing.cloth.iter())
                .flat_map(|cloth| cloth.capsule_names())
                .collect();
            for (poke, cause) in poking.iter().zip(&causes) {
                let gap = |&([a, b], radius, _): &([Vec3; 2], f32, bool)| {
                    poke.at.distance(ragdoll::closest_on_segment(poke.at, a, b)) - radius
                };
                let nearest = (0..capsules.len())
                    .min_by(|&a, &b| gap(&capsules[a]).total_cmp(&gap(&capsules[b])));
                let (name, out) = nearest.map_or(("none", 0.0), |k| {
                    (
                        capsule_names.get(k).copied().unwrap_or("?"),
                        gap(&capsules[k]),
                    )
                });
                let mesh = &ir.nodes[ir.meshes[poke.mesh].node].name;
                let (tm, corners) = topology.triangles[poke.triangle];
                let corners: String = (corners.iter())
                    .map(|&v| {
                        let (kind, hang) = drawn_as[tm][v];
                        let held = hold(tm, v, poke.at).map_or(String::new(), |h| {
                            format!(
                                ":{:.3}/{:.3}/{:.3}/{:.3}/{:.3}",
                                h[0], h[1], h[2], h[3], h[4]
                            )
                        });
                        let kind =
                            hang.map_or(kind.to_string(), |hang| format!("{kind}L{hang:.2}"));
                        format!("{kind}{held}")
                    })
                    .collect::<Vec<_>>()
                    .join(",");
                eprintln!(
                    "POKE {:.2} {mesh} {} {} {out:.3} {:.3} {cause:?} {} {corners}",
                    ms / 1000.0,
                    poke.vertex,
                    name.replace(' ', "_"),
                    poke.at.distance(poke.on_line),
                    ir.nodes[ir.meshes[tm].node].name
                );
            }
        }
        let poke_points: Vec<(Vec3, usize)> = (poking.iter().zip(&causes))
            .map(|(poke, &cause)| (poke.at, cause as usize))
            .collect();
        let frame = Seen {
            ms,
            ir,
            pelvis,
            world: &world,
            loose: &loose,
            solved: &solved_at,
            animated: &animated_at,
            against: theirs_at,
            hair: &hair_links,
            pokes: &poke_points,
        };
        let in_front = (wearing.cloth.as_ref()).map_or(0, in_front);
        held.see(ms, in_front);
        let torn = topology.stretched(&solved_at, &animated_at);
        stretched.0 += usize::from(torn > 0);
        stretched.1 += torn;
        let out = topology.sticking_out(&solved_at, &animated_at);
        let mut popped = 0;
        if sticking.len() == out.len() {
            for (k, (&now, &was)) in out.iter().zip(&sticking).enumerate() {
                if now > POPPED && was < POPPED / 2.0 {
                    popped += 1;
                    // `KJK_POPS_EACH=1` prints each pop as "POP seconds mesh
                    // vertex metres", to find where the cloth pops.
                    if std::env::var("KJK_POPS_EACH").is_ok() {
                        let ((m, v), _) = topology.neighbours[k];
                        let mesh = &ir.nodes[ir.meshes[m].node].name;
                        eprintln!("POP {:.2} {mesh} {v} {now:.3}", ms / 1000.0);
                    }
                }
            }
        }
        sticking = out;
        pops.0 += usize::from(popped > 0);
        pops.1 += popped;
        let clipped = [&solved_at, &animated_at].map(|at| arm_mesh.clipped(&topology, at));
        let more = clipped[0].saturating_sub(clipped[1]);
        for (sum, now) in arms.iter_mut().zip([more, clipped[1]]) {
            sum.0 += usize::from(now > 0);
            sum.1 += now;
        }
        let (pixels, theirs) = crate::pictures::bare_legs(&frame);
        bare.0 += usize::from(pixels >= BARE_FROM);
        bare.1 += pixels;
        if let Some(theirs) = theirs {
            their_bare.0 += usize::from(theirs >= BARE_FROM);
            their_bare.1 += theirs;
        }
        seen(&frame);
        let other = other.map_or(",,".into(), |c| {
            format!("{},{},{}", c.through, c.sunk, c.crossings)
        });
        let _ = writeln!(
            csv,
            "{ms:.2},{},{},{},{pixels},{:.0},{},{torn},{turned},{other},{},{},{hair_now},{},{},{in_front},{jittered},{popped}",
            mine.through,
            mine.sunk,
            mine.crossings,
            previous_ms.and_then(|at| jolts.of(at)).unwrap_or(0.0),
            match options.frames {
                Some(_) => topology.crossings(&animated_at),
                None => 0,
            },
            u8::from(thigh_now),
            sheet_now.unwrap_or(0),
            clipped[0],
            clipped[1]
        );
    }
    // `KJK_JITTER_EACH=<file>` writes each drawn vertex's shakes in all, as
    // "mesh vertex kind shakes x y z bones" lines, to find where the cloth
    // shakes. The place is the vertex's at rest, and the bones are those
    // that carry more than 5% of it.
    if let (Ok(path), Some(sheet), Some(cloth)) = (
        std::env::var("KJK_JITTER_EACH"),
        model.sheet(),
        wearing.cloth.as_ref(),
    ) {
        let mut lines = String::new();
        let mut shakes = jitter.each.iter();
        for (index, &mesh) in sheet.meshes.iter().enumerate() {
            let name = &ir.nodes[ir.meshes[mesh].node].name;
            let kinds = cloth.pattern().drawn_kinds(index);
            for (&vertex, kind) in sheet.pattern.drawn_of(index).iter().zip(kinds) {
                let m = &ir.meshes[mesh];
                let at = crate::skin::to_mat4(&ir.nodes[m.node].world)
                    .transform_point3(glam::Vec3::from(m.positions[vertex as usize]));
                let bones = m.skin.as_ref().map_or(String::new(), |skin| {
                    let (j, w) = (
                        &skin.vertex_joints[vertex as usize],
                        &skin.vertex_weights[vertex as usize],
                    );
                    (j.iter().zip(w.iter()))
                        .filter(|(_, w)| **w > 0.05)
                        .map(|(j, w)| {
                            format!("{}:{:.2}", ir.nodes[skin.joints[*j as usize]].name, w)
                        })
                        .collect::<Vec<_>>()
                        .join(",")
                });
                let _ = writeln!(
                    lines,
                    "{name} {vertex} {kind} {} {:.3} {:.3} {:.3} {bones}",
                    shakes.next().unwrap_or(&0),
                    at.x,
                    at.y,
                    at.z
                );
            }
        }
        std::fs::write(&path, lines).map_err(|why| format!("{path}: {why}"))?;
    }
    if let Some(path) = options.frames {
        std::fs::write(path, csv).map_err(|why| format!("{}: {why}", path.display()))?;
    }
    Ok(Report {
        model: ir.name.clone(),
        ours,
        against: options.against.map(|_| theirs),
        sheet: (wearing.cloth.as_ref()).map(|_| (sheet_tangled, sheet_crossings)),
        step_us: solving * 1e6 / stepped.max(1) as f64,
        thigh,
        bare,
        against_bare: options.against.map(|_| their_bare),
        stretched,
        pops,
        poked,
        arms,
        held: (held.frames, held.longest / 1000.0),
        jitter: (jitter.rate(), skin_jitter.rate()),
        rest: match options.against {
            Some(_) => format!("{}; against: {}", rest.text(), their_rest.text()),
            None => rest.text(),
        },
        rest_turns: rest.rates().0,
        jolts: (
            Jolt::of(&jolts.jolts),
            options.against.map(|_| Jolt::of(&their_jolts.jolts)),
        ),
        fall: (!falls.is_empty()).then(|| falls.iter().sum::<f64>() / falls.len() as f64),
        lift,
        hair: (wearing.tress.as_ref()).map(|tress| HairCounts {
            strands: tress.shape().strands(),
            points: tress.len(),
            jolts: Jolt::of(&hair_jolts.jolts),
            rest: {
                let (turns, moved) = hair_rest.rates();
                (hair_rest.frames, turns, moved)
            },
            ..hair
        }),
    })
}

/// Whether the axis of a thigh's capsule, of `capsules`, passes through a
/// triangle `sheet` of the cloth's particles `points`. The test runs in
/// double precision on the numbers as the dump writes them, the way the
/// count was first made in Python, so that it gives the same counts.
fn thigh_through(points: &[Vec3], sheet: &[[u32; 3]], capsules: &[([Vec3; 2], f32, bool)]) -> bool {
    use glam::DVec3;
    if sheet.is_empty() {
        return false;
    }
    let written = |p: Vec3| {
        DVec3::from_array(
            (p.to_array()).map(|v| v.to_string().parse::<f64>().unwrap_or(f64::from(v))),
        )
    };
    let points: Vec<DVec3> = points.iter().map(|&p| written(p)).collect();
    THIGHS.iter().any(|&capsule| {
        let Some(&([a, b], ..)) = capsules.get(capsule) else {
            return false;
        };
        let (p, q) = (written(a), written(b));
        sheet.iter().any(|t| {
            let [a, b, c] = t.map(|v| points[v as usize]);
            let normal = (b - a).cross(c - a);
            let (dp, dq) = ((p - a).dot(normal), (q - a).dot(normal));
            if dp * dq > 0.0 || dp == dq {
                return false;
            }
            let hit = p + (q - p) * (dp / (dp - dq));
            let (ab, ac, ah) = (b - a, c - a, hit - a);
            let (d00, d01, d11) = (ab.dot(ab), ab.dot(ac), ac.dot(ac));
            let (d20, d21) = (ah.dot(ab), ah.dot(ac));
            let denominator = d00 * d11 - d01 * d01;
            if denominator.abs() < 1e-12 {
                return false;
            }
            let v = (d11 * d20 - d01 * d21) / denominator;
            let w = (d00 * d21 - d01 * d20) / denominator;
            v >= 0.0 && w >= 0.0 && v + w <= 1.0
        })
    })
}

/// Each node's matrix in the world, with the model placed at `placed`.
fn world_of(parents: &[Option<usize>], locals: &[Frame], placed: Frame) -> Vec<Mat4> {
    walked(parents, locals)
        .iter()
        .map(|f| {
            let f = placed.then(*f);
            Mat4::from_rotation_translation(f.rotation, f.translation)
        })
        .collect()
}

/// Every vertex of each measured mesh of `ir` placed by the nodes at
/// `world`, into `at`, one list for each of `ir`'s meshes. A mesh that is
/// not measured gets an empty list.
fn skin_meshes(ir: &ModelIr, meshes: &[Option<Mesh>], world: &[Mat4], at: &mut Vec<Vec<Vec3>>) {
    at.resize_with(ir.meshes.len(), Vec::new);
    for ((mesh, ir_mesh), at) in meshes.iter().zip(&ir.meshes).zip(at.iter_mut()) {
        at.clear();
        let Some(mesh) = mesh else { continue };
        let skin = ir_mesh.skin.as_ref().expect("a measured mesh is skinned");
        let joint: Vec<Mat4> = (mesh.joints.iter().zip(&mesh.binds))
            .map(|(&node, bind)| world[node] * *bind)
            .collect();
        at.extend((0..ir_mesh.positions.len()).map(|vertex| {
            let mut placed = Mat4::ZERO;
            for (&slot, &weight) in skin.vertex_joints[vertex]
                .iter()
                .zip(&skin.vertex_weights[vertex])
            {
                if let Some(m) = joint.get(usize::from(slot)) {
                    placed += *m * weight;
                }
            }
            placed.transform_point3(Vec3::from_array(ir_mesh.positions[vertex]))
        }));
    }
}

/// The boot vertices of `meshes` where `at` places them, each with its
/// foot.
fn boots_of(meshes: &[Option<Mesh>], at: &[Vec<Vec3>]) -> Vec<(Vec3, usize)> {
    (meshes.iter().zip(at))
        .filter_map(|(mesh, at)| Some((mesh.as_ref()?, at)))
        .flat_map(|(mesh, at)| {
            (mesh.boots.iter()).filter_map(|&(v, foot)| Some((*at.get(v)?, foot)))
        })
        .collect()
}

/// How many corners of the robe's triangles `robe` are sunk in the
/// capsules `capsules`.
fn sunk(robe: &[[Vec3; 3]], capsules: &[([Vec3; 2], f32, bool)]) -> usize {
    (robe.iter().flatten())
        .filter(|&&p| {
            capsules.iter().any(|&([a, b], radius, leg)| {
                let from_axis = p.distance(ragdoll::closest_on_segment(p, a, b));
                match leg {
                    true => from_axis < radius - SUNK_IN_LEG,
                    false => from_axis < radius * SUNK_IN_TRUNK,
                }
            })
        })
        .count()
}

/// A welded edge of the robe: its two welded corners, and its ends in
/// every mesh with a triangle on it, as (mesh, vertex) pairs. The meshes
/// are drawn apart, so each copy can stretch.
type Edge = ([u32; 2], Vec<[(usize, usize); 2]>);

/// A robe vertex of one mesh, as (mesh, vertex), and the vertices of the
/// same mesh that share an edge with it.
type Around = ((usize, usize), Vec<(usize, usize)>);

/// The robe's triangles of every measured mesh, with their corners welded
/// where they rest at one place, and their edges.
struct Topology {
    /// Each robe triangle: its mesh, and its three vertices.
    triangles: Vec<(usize, [usize; 3])>,
    /// Each triangle's corners, welded.
    corners: Vec<[u32; 3]>,
    edges: Vec<Edge>,
    /// Each robe vertex of each mesh, with its neighbours.
    neighbours: Vec<Around>,
    /// The edges and triangles, by number, that cross already at rest. The
    /// robe's panels overlap at rest, so these are not counted.
    at_rest: std::collections::BTreeSet<(usize, usize)>,
}

impl Topology {
    /// The robe of `meshes`, welded where the nodes at rest, `world`,
    /// place its vertices within 0.1 mm of each other.
    fn new(ir: &ModelIr, meshes: &[Option<Mesh>], world: &[Mat4]) -> Topology {
        let mut at = Vec::new();
        skin_meshes(ir, meshes, world, &mut at);
        let mut keys: BTreeMap<[i64; 3], u32> = BTreeMap::new();
        let mut weld = |p: Vec3| {
            let key = p.to_array().map(|v| (v * 1e4).round() as i64);
            let next = keys.len() as u32;
            *keys.entry(key).or_insert(next)
        };
        let mut triangles = Vec::new();
        let mut corners = Vec::new();
        let mut edges: BTreeMap<[u32; 2], Vec<[(usize, usize); 2]>> = BTreeMap::new();
        for (index, mesh) in meshes.iter().enumerate() {
            let Some(mesh) = mesh else { continue };
            for &t in &mesh.triangles {
                let welded = t.map(|v| weld(at[index][v]));
                if welded[0] == welded[1] || welded[1] == welded[2] || welded[0] == welded[2] {
                    continue;
                }
                triangles.push((index, t));
                corners.push(welded);
                for k in 0..3 {
                    let (a, b) = ((welded[k], t[k]), (welded[(k + 1) % 3], t[(k + 1) % 3]));
                    let (a, b) = if a.0 < b.0 { (a, b) } else { (b, a) };
                    let copies = edges.entry([a.0, b.0]).or_default();
                    let copy = [(index, a.1), (index, b.1)];
                    if !copies.contains(&copy) {
                        copies.push(copy);
                    }
                }
            }
        }
        let mut around: BTreeMap<(usize, usize), Vec<(usize, usize)>> = BTreeMap::new();
        for copies in edges.values() {
            for &[a, b] in copies {
                for (from, to) in [(a, b), (b, a)] {
                    let next = around.entry(from).or_default();
                    if !next.contains(&to) {
                        next.push(to);
                    }
                }
            }
        }
        let mut topology = Topology {
            triangles,
            corners,
            edges: edges.into_iter().collect(),
            neighbours: around.into_iter().collect(),
            at_rest: Default::default(),
        };
        topology.at_rest = topology.crossing(&at).collect();
        topology
    }

    /// The robe's triangles where `at` places them.
    fn robe(&self, at: &[Vec<Vec3>]) -> Vec<[Vec3; 3]> {
        (self.triangles.iter())
            .map(|&(mesh, t)| t.map(|v| at[mesh][v]))
            .collect()
    }

    /// How far each robe vertex sticks out of the middle of its neighbours
    /// where `at` places them, beyond how far it does where `skin` places
    /// them, in the order of `neighbours` (metres).
    fn sticking_out(&self, at: &[Vec<Vec3>], skin: &[Vec<Vec3>]) -> Vec<f32> {
        let off =
            |places: &[Vec<Vec3>], (mesh, vertex): (usize, usize), around: &[(usize, usize)]| {
                let middle = (around.iter()).map(|&(m, v)| places[m][v]).sum::<Vec3>()
                    / around.len().max(1) as f32;
                places[mesh][vertex] - middle
            };
        (self.neighbours.iter())
            .map(|&(vertex, ref around)| {
                off(at, vertex, around).distance(off(skin, vertex, around))
            })
            .collect()
    }

    /// How many of the robe's edges `at` stretches to more than
    /// `STRETCHED` times their length in `against`, or past 2 cm for an edge
    /// shorter than 1 cm. A garment's inner side drawn away from its outer
    /// side stretches the edges between them so. An edge counts once when
    /// any of its copies stretches.
    fn stretched(&self, at: &[Vec<Vec3>], against: &[Vec<Vec3>]) -> usize {
        (self.edges.iter())
            .filter(|(_, copies)| {
                copies.iter().any(|&[(ma, va), (mb, vb)]| {
                    let now = at[ma][va].distance(at[mb][vb]);
                    let was = against[ma][va].distance(against[mb][vb]);
                    now > STRETCHED * was.max(0.01)
                })
            })
            .count()
    }

    /// How many of the robe's edges pass through one of its triangles that
    /// shares no corner with them, where `at` places them, beyond those
    /// that cross at rest.
    fn crossings(&self, at: &[Vec<Vec3>]) -> usize {
        self.crossing(at)
            .filter(|pair| !self.at_rest.contains(pair))
            .count()
    }

    /// Each edge and triangle, by number, where the edge passes through
    /// the triangle and shares no corner with it, where `at` places them.
    fn crossing(&self, at: &[Vec<Vec3>]) -> impl Iterator<Item = (usize, usize)> {
        let robe = self.robe(at);
        let boxes: Vec<(Vec3, Vec3)> = (robe.iter())
            .map(|&[a, b, c]| (a.min(b).min(c), a.max(b).max(c)))
            .collect();
        let mut found = Vec::new();
        for (e, (ends, copies)) in self.edges.iter().enumerate() {
            let [(ma, va), (mb, vb)] = copies[0];
            let (p, q) = (at[ma][va], at[mb][vb]);
            let (low, high) = (p.min(q), p.max(q));
            for (t, ((triangle, corners), &(box_low, box_high))) in
                robe.iter().zip(&self.corners).zip(&boxes).enumerate()
            {
                if corners.contains(&ends[0])
                    || corners.contains(&ends[1])
                    || high.cmplt(box_low).any()
                    || low.cmpgt(box_high).any()
                {
                    continue;
                }
                if crosses(p, q, triangle) {
                    found.push((e, t));
                }
            }
        }
        found.into_iter()
    }
}

/// How many of the cape's free particles of `cloth` lie in front of the
/// chest, `HELD_AHEAD` or more ahead of its middle, and above the middle of
/// the pelvis. The front is square to the chest's axis and to the way from
/// the pelvis up to the chest, on the side away from the cape's skinned
/// places, which hang behind.
fn in_front(cloth: &loose::Cloth) -> usize {
    let trunk: Vec<[Vec3; 2]> = (cloth.drawn_capsules())
        .filter(|(_, _, limb)| *limb == loose::Limb::Trunk)
        .map(|(ends, _, _)| ends)
        .collect();
    let (Some(pelvis), Some(chest)) = (trunk.first(), trunk.last()) else {
        return 0;
    };
    let middle = |ends: &[Vec3; 2]| (ends[0] + ends[1]) / 2.0;
    let (low, high) = (middle(pelvis), middle(chest));
    let up = (high - low).normalize_or_zero();
    let mut ahead = (chest[1] - chest[0]).cross(up).normalize_or_zero();
    let capes = cloth.capes();
    let behind: f32 = (cloth.skinned_places().zip(&capes))
        .filter(|&(_, &cape)| cape)
        .map(|(at, _)| (at - high).dot(ahead))
        .sum();
    if behind > 0.0 {
        ahead = -ahead;
    }
    (cloth.particles().zip(&capes))
        .filter(|&((at, free), &cape)| {
            free && cape && (at - high).dot(ahead) > HELD_AHEAD && (at - low).dot(up) > 0.0
        })
        .count()
}

/// A drawn vertex's move against the pelvis in a frame shorter than this
/// is not counted by `Jitter` (metres). `KJK_JITTER_LEAST` changes it.
const JITTER_LEAST: f32 = 0.002;

/// How much the drawn cloth shakes: a vertex shakes in a frame when its
/// move against the pelvis turns back against the frame before's, which
/// also turned back against the one before it. A swing turns back once at
/// each end, and a shake turns back every frame.
#[derive(Default)]
struct Jitter {
    /// Each drawn vertex's place against the pelvis, its last move, and
    /// whether that move turned back.
    was: Vec<(Vec3, Vec3, bool)>,
    /// The shakes of each drawn vertex in all.
    each: Vec<usize>,
    shakes: usize,
    seconds: f64,
}

impl Jitter {
    /// The frame `seconds` after the last, with the drawn vertices `at`
    /// these places against the pelvis. The frame's shakes.
    fn add(&mut self, seconds: f64, at: &[Vec3]) -> usize {
        if self.was.len() != at.len() {
            self.was = at.iter().map(|&o| (o, Vec3::ZERO, false)).collect();
            self.each = vec![0; at.len()];
            return 0;
        }
        let least = std::env::var("KJK_JITTER_LEAST")
            .ok()
            .and_then(|m| m.parse().ok())
            .unwrap_or(JITTER_LEAST);
        let mut shook = 0;
        for ((was, &now), each) in self.was.iter_mut().zip(at).zip(&mut self.each) {
            let moved = now - was.0;
            let turned = moved.length() > least && was.1.length() > least && moved.dot(was.1) < 0.0;
            if turned && was.2 {
                shook += 1;
                *each += 1;
            }
            *was = (now, moved, turned);
        }
        self.shakes += shook;
        self.seconds += seconds;
        shook
    }

    /// The shakes a drawn vertex a second.
    fn rate(&self) -> f64 {
        self.shakes as f64 / (self.each.len().max(1) as f64 * self.seconds.max(1e-9))
    }
}

/// The frames in which a cape stays in front of the chest. A frame counts
/// once `HELD_POINTS` or more of its particles have been in front
/// (`in_front`) for `HELD_FOR` without a break.
#[derive(Default)]
struct Held {
    /// When the cape came in front, while it stays there (milliseconds).
    since: Option<f64>,
    frames: usize,
    /// The longest time in front (milliseconds).
    longest: f64,
}

impl Held {
    fn see(&mut self, ms: f64, in_front: usize) {
        if in_front < HELD_POINTS {
            self.since = None;
            return;
        }
        let since = *self.since.get_or_insert(ms);
        self.frames += usize::from(ms - since >= HELD_FOR);
        self.longest = self.longest.max(ms - since);
    }
}

/// The arms' triangles of every measured mesh: those whose three vertices
/// the arms' bones carry by half or more and the moved bones by less than
/// half. A cape thrown over a shoulder must pass around the arm, not
/// through it.
struct Arms {
    /// Each arm triangle: its mesh, and its three vertices.
    triangles: Vec<(usize, [usize; 3])>,
    /// Each arm edge: its mesh, and its two vertices.
    edges: Vec<(usize, [usize; 2])>,
    /// The robe's edges and arm triangles, and the arm edges and robe
    /// triangles, by number, that cross already at rest.
    at_rest: std::collections::BTreeSet<(bool, usize, usize)>,
}

impl Arms {
    /// The arms of `meshes`, under the nodes `arms` of `ir`. `world` places
    /// the nodes at rest.
    fn new(
        ir: &ModelIr,
        (meshes, topology): (&[Option<Mesh>], &Topology),
        arms: &[usize],
        world: &[Mat4],
    ) -> Arms {
        let mut triangles = Vec::new();
        let mut edges = std::collections::BTreeSet::new();
        for (index, (mesh, ir_mesh)) in meshes.iter().zip(&ir.meshes).enumerate() {
            let (Some(mesh), Some(skin)) = (mesh, ir_mesh.skin.as_ref()) else {
                continue;
            };
            let arm = |v: usize| {
                let carried = (skin.vertex_joints[v].iter().zip(&skin.vertex_weights[v]))
                    .filter(|&(&slot, _)| {
                        (skin.joints.get(usize::from(slot))).is_some_and(|node| arms.contains(node))
                    })
                    .map(|(_, &weight)| weight)
                    .sum::<f32>();
                carried >= 0.5 && mesh.loose[v] < 0.5
            };
            for t in ir_mesh.indices.as_chunks::<3>().0 {
                let t = t.map(|v| v as usize);
                if !t.iter().all(|&v| arm(v)) {
                    continue;
                }
                triangles.push((index, t));
                for k in 0..3 {
                    let (a, b) = (t[k], t[(k + 1) % 3]);
                    edges.insert((index, [a.min(b), a.max(b)]));
                }
            }
        }
        let mut arms = Arms {
            triangles,
            edges: edges.into_iter().collect(),
            at_rest: Default::default(),
        };
        let mut at = Vec::new();
        skin_meshes(ir, meshes, world, &mut at);
        arms.at_rest = arms.crossing(topology, &at).collect();
        arms
    }

    /// How many robe edges pass through an arm triangle, and arm edges
    /// through a robe triangle, where `at` places them, beyond those that
    /// cross at rest.
    fn clipped(&self, topology: &Topology, at: &[Vec<Vec3>]) -> usize {
        self.crossing(topology, at)
            .filter(|pair| !self.at_rest.contains(pair))
            .count()
    }

    /// Each crossing between the robe and the arms where `at` places them:
    /// false with a robe edge and an arm triangle, true with an arm edge
    /// and a robe triangle. An edge and a triangle that share a vertex
    /// only touch.
    fn crossing(
        &self,
        topology: &Topology,
        at: &[Vec<Vec3>],
    ) -> impl Iterator<Item = (bool, usize, usize)> {
        let boxed = |t: &[Vec3; 3]| (t[0].min(t[1]).min(t[2]), t[0].max(t[1]).max(t[2]));
        let apart = |(p, q): (Vec3, Vec3), (low, high): (Vec3, Vec3)| {
            p.min(q).cmpgt(high).any() || p.max(q).cmplt(low).any()
        };
        let arms: Vec<[Vec3; 3]> = (self.triangles.iter())
            .map(|&(mesh, t)| t.map(|v| at[mesh][v]))
            .collect();
        let robe = topology.robe(at);
        let mut found = Vec::new();
        if arms.is_empty() || robe.is_empty() {
            return found.into_iter();
        }
        let (arm_box, robe_box) = (
            arms.iter()
                .map(boxed)
                .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1))),
            robe.iter()
                .map(boxed)
                .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1))),
        );
        let (Some(arm_box), Some(robe_box)) = (arm_box, robe_box) else {
            return found.into_iter();
        };
        let arm_boxes: Vec<_> = arms.iter().map(boxed).collect();
        for (e, (_, copies)) in topology.edges.iter().enumerate() {
            let [(ma, va), (mb, vb)] = copies[0];
            let edge = (at[ma][va], at[mb][vb]);
            if apart(edge, arm_box) {
                continue;
            }
            for (t, (triangle, &bounds)) in arms.iter().zip(&arm_boxes).enumerate() {
                let (mesh, corners) = self.triangles[t];
                let shared =
                    (ma == mesh && corners.contains(&va)) || (mb == mesh && corners.contains(&vb));
                if !shared && !apart(edge, bounds) && crosses(edge.0, edge.1, triangle) {
                    found.push((false, e, t));
                }
            }
        }
        let robe_boxes: Vec<_> = robe.iter().map(boxed).collect();
        for (e, &(mesh, [a, b])) in self.edges.iter().enumerate() {
            let edge = (at[mesh][a], at[mesh][b]);
            if apart(edge, robe_box) {
                continue;
            }
            for (t, (triangle, &bounds)) in robe.iter().zip(&robe_boxes).enumerate() {
                let (robe_mesh, corners) = topology.triangles[t];
                let shared = robe_mesh == mesh && (corners.contains(&a) || corners.contains(&b));
                if !shared && !apart(edge, bounds) && crosses(edge.0, edge.1, triangle) {
                    found.push((true, e, t));
                }
            }
        }
        found.into_iter()
    }
}

/// Whether the segment `p`..`q` passes through the triangle `t`.
fn crosses(p: Vec3, q: Vec3, t: &[Vec3; 3]) -> bool {
    let [a, b, c] = *t;
    let normal = (b - a).cross(c - a);
    let (dp, dq) = ((p - a).dot(normal), (q - a).dot(normal));
    if dp * dq > 0.0 || dp == dq {
        return false;
    }
    let hit = p + (q - p) * (dp / (dp - dq));
    let (ab, ac, ah) = (b - a, c - a, hit - a);
    let (d00, d01, d11) = (ab.dot(ab), ab.dot(ac), ac.dot(ac));
    let (d20, d21) = (ah.dot(ab), ah.dot(ac));
    let denominator = d00 * d11 - d01 * d01;
    if denominator.abs() < 1e-12 {
        return false;
    }
    let v = (d11 * d20 - d01 * d21) / denominator;
    let w = (d00 * d21 - d01 * d20) / denominator;
    v >= 0.0 && w >= 0.0 && v + w <= 1.0
}

/// An export of another build of the same record (`Export`), read for the
/// counts: each frame's game time and the solved robe's vertices.
struct Against {
    /// Each frame's game time, and its first float in `floats`.
    frames: Vec<(f64, usize)>,
    floats: Vec<f32>,
    /// Each measured mesh of the model, and its vertex count, in the
    /// export's order.
    meshes: Vec<(usize, usize)>,
    next: usize,
    at: Vec<Vec<Vec3>>,
}

impl Against {
    /// The export in `dir`. It must hold the same meshes as `meshes`.
    fn read(dir: &Path, ir: &ModelIr, meshes: &[Option<Mesh>]) -> Result<Against, String> {
        let text = std::fs::read_to_string(dir.join("mesh.json"))
            .map_err(|why| format!("{}: {why}", dir.join("mesh.json").display()))?;
        let json: serde_json::Value =
            serde_json::from_str(&text).map_err(|why| format!("mesh.json: {why}"))?;
        let listed: Vec<(usize, usize)> = (json["meshes"].as_array().into_iter().flatten())
            .map(|m| {
                (
                    m["node"].as_u64().unwrap_or(0) as usize,
                    m["vertices"].as_u64().unwrap_or(0) as usize,
                )
            })
            .collect();
        let ours: Vec<(usize, usize)> = (meshes.iter().zip(&ir.meshes).enumerate())
            .filter(|(_, (mesh, _))| mesh.is_some())
            .map(|(index, (_, ir_mesh))| (index, ir_mesh.positions.len()))
            .collect();
        let nodes: Vec<(usize, usize)> = (ours.iter())
            .map(|&(index, count)| (ir.meshes[index].node, count))
            .collect();
        if listed != nodes {
            return Err(format!(
                "the export's meshes {listed:?} are not the model's {nodes:?}"
            ));
        }
        let bytes = std::fs::read(dir.join("frames.bin"))
            .map_err(|why| format!("{}: {why}", dir.join("frames.bin").display()))?;
        let floats: Vec<f32> = (bytes.as_chunks::<4>().0.iter())
            .map(|b| f32::from_le_bytes(*b))
            .collect();
        let per_frame = 7 + ours.iter().map(|&(_, count)| 6 * count).sum::<usize>();
        let frames = (0..floats.len() / per_frame)
            .map(|k| (f64::from(floats[k * per_frame]), k * per_frame))
            .collect();
        Ok(Against {
            frames,
            floats,
            meshes: ours,
            next: 0,
            at: vec![Vec::new(); ir.meshes.len()],
        })
    }

    /// The solved robe's vertices of the frame at game time `ms`, one list
    /// for each mesh of the model, or `None` when the export has no such
    /// frame. The frames are asked for in order.
    fn at(&mut self, ms: f64) -> Option<&[Vec<Vec3>]> {
        while self
            .frames
            .get(self.next)
            .is_some_and(|&(at, _)| at < ms - 0.5)
        {
            self.next += 1;
        }
        let &(at, first) = self.frames.get(self.next)?;
        if (at - ms).abs() > 0.5 {
            return None;
        }
        let mut cursor = first + 7;
        for &(index, count) in &self.meshes {
            let solved = cursor + 3 * count;
            self.at[index].clear();
            self.at[index].extend(
                self.floats[solved..solved + 3 * count]
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .map(|p| Vec3::from_array(*p)),
            );
            cursor += 6 * count;
        }
        Some(&self.at)
    }
}

/// The skinned body written for an offline renderer or cloth solver
/// (`Options::export`). `mesh.json` holds each skinned mesh's triangles and
/// each vertex's share on the moved bones. `frames.bin` holds, for each
/// frame, its game time in milliseconds, the pelvis, the body's up axis,
/// then each mesh's vertices as the animation poses them and as the solved
/// robe has them, all as little-endian 32-bit floats.
struct Export {
    file: std::io::BufWriter<std::fs::File>,
}

impl Export {
    fn new(dir: &Path, ir: &ModelIr, meshes: &[Option<Mesh>]) -> Result<Export, String> {
        std::fs::create_dir_all(dir).map_err(|why| format!("{}: {why}", dir.display()))?;
        let list: Vec<serde_json::Value> = (meshes.iter().zip(&ir.meshes))
            .filter_map(|(mesh, ir_mesh)| {
                let mesh = mesh.as_ref()?;
                Some(serde_json::json!({
                    "node": ir_mesh.node,
                    "texture": ir_mesh.texture,
                    "vertices": ir_mesh.positions.len(),
                    "triangles": ir_mesh.indices.as_chunks::<3>().0,
                    "loose": mesh.loose,
                    "uvs": ir_mesh.uv1,
                }))
            })
            .collect();
        let json = serde_json::json!({ "model": ir.name, "meshes": list });
        std::fs::write(dir.join("mesh.json"), json.to_string())
            .map_err(|why| format!("mesh.json: {why}"))?;
        let file = std::fs::File::create(dir.join("frames.bin"))
            .map_err(|why| format!("frames.bin: {why}"))?;
        Ok(Export {
            file: std::io::BufWriter::new(file),
        })
    }

    fn frame(
        &mut self,
        meshes: &[Option<Mesh>],
        (animated, solved): (&[Vec<Vec3>], &[Vec<Vec3>]),
        (ms, pelvis, up): (f64, Vec3, Vec3),
    ) -> Result<(), String> {
        use std::io::Write;
        let mut out: Vec<f32> = vec![ms as f32];
        out.extend(pelvis.to_array());
        out.extend(up.to_array());
        for (index, mesh) in meshes.iter().enumerate() {
            if mesh.is_none() {
                continue;
            }
            for at in [animated, solved] {
                out.extend(at[index].iter().flat_map(|p| p.to_array()));
            }
        }
        let bytes: Vec<u8> = out.iter().flat_map(|f| f.to_le_bytes()).collect();
        self.file
            .write_all(&bytes)
            .map_err(|why| format!("frames.bin: {why}"))
    }
}

/// Each node's frame in model space, from each node's frame in its
/// parent's.
fn walked(parents: &[Option<usize>], locals: &[Frame]) -> Vec<Frame> {
    let mut frames: Vec<Frame> = Vec::with_capacity(locals.len());
    for (node, &local) in locals.iter().enumerate() {
        let frame = match parents[node] {
            Some(parent) => frames[parent].then(local),
            None => local,
        };
        frames.push(frame);
    }
    frames
}

/// The robe and boot vertices of each skinned mesh of `ir`: those that the
/// moved bones `moved` carry by half or more, and of the others those that the
/// feet `feet` carry by half or more. A vertex that `hangs` marks in its
/// mesh counts the legs `legs` as moved bones.
fn meshes(
    ir: &ModelIr,
    (moved, feet): (&[(usize, Frame)], &[usize]),
    (hangs, legs): (&[&[Option<f32>]], &[usize]),
) -> Vec<Option<Mesh>> {
    (ir.meshes.iter().zip(hangs))
        .map(|(mesh, hangs)| {
            let skin = mesh.skin.as_ref()?;
            let bones: Vec<usize> = moved.iter().map(|&(node, _)| node).collect();
            let with_legs: Vec<usize> = bones.iter().chain(legs).copied().collect();
            let moved = |v: usize| match hangs.get(v) {
                Some(Some(_)) => with_legs.as_slice(),
                _ => bones.as_slice(),
            };
            let share = |vertex: usize, nodes: &[usize]| {
                let (Some(slots), Some(weights)) = (
                    skin.vertex_joints.get(vertex),
                    skin.vertex_weights.get(vertex),
                ) else {
                    return 0.0;
                };
                (slots.iter().zip(weights))
                    .filter(|&(&slot, _)| {
                        (skin.joints.get(usize::from(slot)))
                            .is_some_and(|node| nodes.contains(node))
                    })
                    .map(|(_, &weight)| weight)
                    .sum::<f32>()
            };
            let robe: Vec<usize> = (0..mesh.positions.len())
                .filter(|&v| share(v, moved(v)) >= 0.5)
                .collect();
            let boots: Vec<(usize, usize)> = (0..mesh.positions.len())
                .filter(|&v| share(v, moved(v)) < 0.5 && share(v, feet) >= 0.5)
                .filter_map(|v| {
                    let foot = (0..feet.len()).max_by(|&a, &b| {
                        share(v, &feet[a..=a]).total_cmp(&share(v, &feet[b..=b]))
                    })?;
                    Some((v, foot))
                })
                .collect();
            let triangles = (mesh.indices.as_chunks::<3>().0.iter())
                .map(|t| t.map(|v| v as usize))
                .filter(|t| t.iter().any(|v| robe.binary_search(v).is_ok()))
                .collect();
            Some(Mesh {
                binds: (skin.inverse_binds.iter())
                    .map(crate::skin::to_mat4)
                    .collect(),
                joints: skin.joints.clone(),
                boots,
                triangles,
                loose: (0..mesh.positions.len())
                    .map(|v| share(v, moved(v)))
                    .collect(),
            })
        })
        .collect()
}

/// Whether each of the boot vertices `boots` is through the back of the
/// robe `robe`, with the back toward `back` and the body's up axis `up`.
/// Each boot's foot has its leg in `legs`: the hip, the knee and the ankle.
fn through(
    robe: &[[Vec3; 3]],
    boots: &[(Vec3, usize)],
    legs: &[[Vec3; 3]],
    (back, up): (Vec3, Vec3),
) -> Vec<bool> {
    let meets = |from: Vec3, way: Vec3| robe.iter().any(|t| ray_meets(from, way, t));
    let pierces = |p: Vec3, q: Vec3| robe.iter().any(|t| crosses(p, q, t));
    let pierced: Vec<bool> = (legs.iter())
        .map(|[hip, knee, ankle]| pierces(*hip, *knee) || pierces(*knee, *ankle))
        .collect();
    let side = up.cross(back);
    (boots.iter())
        .map(|&(p, foot)| {
            let Some(leg) = legs.get(foot) else {
                return false;
            };
            (pierced[foot] || pierces(leg[2], p))
                && !meets(p, back)
                && meets(p, -back)
                && !meets(p, up)
                && (!meets(p, side) || !meets(p, -side))
        })
        .collect()
}

/// Whether the ray from `from` toward `way` meets the triangle `t`.
fn ray_meets(from: Vec3, way: Vec3, t: &[Vec3; 3]) -> bool {
    let (e1, e2) = (t[1] - t[0], t[2] - t[0]);
    let p = way.cross(e2);
    let det = e1.dot(p);
    if det.abs() < 1e-9 {
        return false;
    }
    let inv = 1.0 / det;
    let s = from - t[0];
    let u = s.dot(p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return false;
    }
    let q = s.cross(e1);
    let v = way.dot(q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return false;
    }
    e2.dot(q) * inv > 0.0
}
