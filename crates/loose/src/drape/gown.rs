//! Skirts do not slide up a leg, and the pleats of long ones open.
//!
//! The hem of a long skirt is narrower than a stride. The hem of robe J is 1.4 m around, and
//! a running leg needs about 1.8 m. Real pleats open there. So the edges around the body may
//! grow in a long skirt until its pleats are open. A soft pull closes the pleats again, so the
//! outline at rest stays the same.
//!
//! Wool of this weight also does not fold up along its length. Without a rule for that, a
//! running leg gathers a long skirt above the knee, and a kneeling one gathers a short skirt
//! below the belt. So a free point keeps a part of its distance from the held point that it
//! hangs from.

use glam::{Vec3, Vec3A};

use super::Drape;
use super::cut::{Cut, Hangs, LIMBS};
use super::limb::smooth;
use super::pattern::{Pattern, RESTS};

/// The hem of a long skirt lies lower than this at rest, in metres above the soles.
const LONG: f32 = 0.35;

/// The width of open pleats, as a share of the width at rest.
const OPEN: f32 = 1.6;

/// The pleats are sewn together at the belt. They open fully from this far below it, in metres.
const SEWN: f32 = 0.35;

/// Points that hang closer than this to the belt get no strut, in metres.
const SHORT: f32 = 0.15;

/// The least distance between the two ends of a strut, as a share of the cloth between them.
/// The first number is for a skirt that hangs freely. In a high kick, the thigh leaves no more
/// room than that between the belt and the hem. The second one is for a skirt that reaches
/// the floor, where it spreads out.
const UNFOLDED: [f32; 2] = [0.45, 0.75];

/// The skirt begins to spread when the belt is as high above the floor as the cloth is long,
/// and it spreads fully below this share of that height.
const LOW: f32 = 0.6;

/// The same for a skirt that is not long. A thigh that comes up would gather it below the belt.
/// Such a skirt hardly folds up along its length. The first share is for points up to
/// `SEAM` below the belt, and the second one from `FREE` below it on, both in metres.
const SPREAD: [f32; 2] = [0.8, 0.7];
const SEAM: f32 = 0.06;
const FREE: f32 = 0.35;

/// When a thigh comes up to the trunk, as in a flip, the skirt goes down into the lap and up
/// again along the thigh. Its end is then close to the belt, so the struts of a skirt that is
/// not long give way. These are the cosines of the angle between the thigh and the way up along
/// the belt where they begin to do so and where they are gone.
const TUCK: [f32; 2] = [-0.2, 0.1];

/// How much of what is missing to this distance one pass gives back.
const STIFF: f32 = 0.5;

/// A free point of a skirt and the held point that it hangs from.
#[derive(Debug, Clone, Copy)]
pub(super) struct Strut {
    free: u16,
    held: u16,
    /// The length of the cloth between the two, in metres.
    long: f32,
    /// The least distance in a skirt that is not long, as a share of `long`.
    spread: Option<f32>,
}

/// Whether a guide with these points at rest is a long skirt.
fn long(cut: &Cut, guide: &[Vec3A], g: usize) -> bool {
    cut.skirt[g] && cut.hangs[g] == Hangs::Skirt && own(cut, g).any(|k| guide[k].z < LONG)
}

/// The points of a guide.
fn own(cut: &Cut, g: usize) -> std::ops::Range<usize> {
    usize::from(cut.first[g])..usize::from(cut.first[g + 1])
}

/// Gives the edges of the long skirts the lengths that they have with open pleats. `hang` is
/// the length of the cloth above each point. The answer is the length of each edge with closed
/// pleats, as a share of its new length.
pub(super) fn open(cut: &Cut, guide: &[Vec3A], hang: &[f32], edges: &mut [f32]) -> Vec<f32> {
    let mut closed = vec![1.0; edges.len()];
    for g in (0..cut.hangs.len()).filter(|&g| long(cut, guide, g)) {
        let own = own(cut, g);
        for (k, edge) in cut.edges.iter().enumerate() {
            let (a, b) = (usize::from(edge.a), usize::from(edge.b));
            if !own.contains(&a) {
                continue;
            }
            let down = 0.5 * (hang[a] + hang[b]);
            let open = 1.0 + (OPEN - 1.0) * smooth(down / SEWN);
            let way = guide[b] - guide[a];
            let wide = Vec3::new(way.x * open, way.y * open, way.z).length();
            closed[k] = way.length() / wide;
            edges[k] = wide;
        }
    }
    closed
}

/// The struts of each guide. Only skirts have some.
pub(super) fn struts(cut: &Cut, guide: &[Vec3A], hang: &[f32]) -> Vec<Vec<Strut>> {
    (0..cut.hangs.len())
        .map(|g| {
            if !(cut.skirt[g] && cut.hangs[g] == Hangs::Skirt) {
                return Vec::new();
            }
            let long = long(cut, guide, g);
            let shortest = if long { SHORT } else { 0.01 };
            (own(cut, g).filter(|&k| cut.held[k] < 1.0 && hang[k] > shortest))
                .map(|k| Strut {
                    free: k as u16,
                    held: cut.root[k],
                    long: hang[k],
                    spread: (!long).then(|| {
                        let [seam, free] = SPREAD;
                        seam + (free - seam) * smooth((hang[k] - SEAM) / (FREE - SEAM))
                    }),
                })
                .collect()
        })
        .collect()
}

/// Moves the points that came too close to their held points away from them. `floor` is the
/// height of the floor.
/// `lap` is the result of `Drape::lap`.
pub(super) fn hold_out(struts: &[Strut], place: &mut [Vec3A], floor: f32, lap: f32) {
    let [hung, laid] = UNFOLDED;
    for strut in struts {
        let (free, held) = (usize::from(strut.free), place[usize::from(strut.held)]);
        let way = place[free] - held;
        let far = way.length();
        let share = if let Some(spread) = strut.spread {
            spread * (1.0 - lap)
        } else if far >= laid * strut.long {
            continue;
        } else {
            let low = smooth((1.0 - (held.z - floor) / strut.long) / (1.0 - LOW));
            hung + (laid - hung) * low
        };
        let least = strut.long * share;
        if far < least {
            place[free] += way.normalize_or(Vec3A::NEG_Z) * ((least - far) * STIFF);
        }
    }
}

impl Drape {
    /// How far a thigh has come up to the trunk, from 0 to 1. `guide` is the skirt.
    pub(super) fn lap(&self, cut: &Cut, guide: usize) -> f32 {
        let belt = own(cut, guide).find(|&k| cut.held[k] >= 1.0);
        let up = belt.map_or(Vec3A::Z, |k| self.borne[k] * Vec3A::Z);
        let [begins, ends] = TUCK;
        (self.lines[2..LIMBS - 1].iter())
            .filter_map(|leg| leg.first())
            .map(|thigh| smooth((thigh.along.dot(up) - begins) / (ends - begins)))
            .fold(0.0, f32::max)
    }

    /// `lap` for each guide that asks for `Guide::lap`, and 0 for the others.
    pub(super) fn laps(&self, pattern: &Pattern) -> Vec<f32> {
        (pattern.laps.iter().enumerate())
            .map(|(guide, &asks)| {
                if asks {
                    self.lap(&pattern.cut, guide)
                } else {
                    0.0
                }
            })
            .collect()
    }
}

/// The room of a drawn point next to the body. At rest the point may lie below a part of the
/// surface that was raised for another pose, and then `room` is less than `RESTS`. When a thigh
/// has come up to the trunk, the body fills the raised surface, and the point has to come out of
/// it. `lap` is how far the thigh has come up.
#[inline]
pub(super) fn keeps_out(room: f32, lap: f32) -> f32 {
    room + lap * (RESTS - room).max(0.0)
}
