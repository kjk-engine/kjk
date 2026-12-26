//! Long skirts: their pleats open, and they do not slide up a leg.
//!
//! The hem of a long skirt is narrower than a stride. The hem of robe J is 1.4 m around, and
//! a running leg needs about 1.8 m. Real pleats open there. So the edges around the body may
//! grow in a long skirt until its pleats are open. A soft pull closes the pleats again, so the
//! outline at rest stays the same.
//!
//! Wool of this weight also does not fold up along its length. Without a rule for that, a
//! running leg gathers the whole skirt above the knee. So a free point keeps a part of its
//! distance from the held point that it hangs from.

use glam::{Vec3, Vec3A};

use super::cut::{Cut, Hangs};
use super::limb::smooth;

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

/// How much of what is missing to this distance one pass gives back.
const STIFF: f32 = 0.5;

/// A free point of a long skirt and the held point that it hangs from.
#[derive(Debug, Clone, Copy)]
pub(super) struct Strut {
    free: u16,
    held: u16,
    /// The length of the cloth between the two, in metres.
    long: f32,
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

/// The struts of each guide. Only long skirts have some.
pub(super) fn struts(cut: &Cut, guide: &[Vec3A], hang: &[f32]) -> Vec<Vec<Strut>> {
    (0..cut.hangs.len())
        .map(|g| {
            let points = own(cut, g).filter(|_| long(cut, guide, g));
            points
                .filter(|&k| hang[k] > SHORT)
                .map(|k| Strut {
                    free: k as u16,
                    held: cut.root[k],
                    long: hang[k],
                })
                .collect()
        })
        .collect()
}

/// Moves the points that came too close to their held points away from them. `floor` is the
/// height of the floor.
pub(super) fn hold_out(struts: &[Strut], place: &mut [Vec3A], floor: f32) {
    let [hung, laid] = UNFOLDED;
    for strut in struts {
        let (free, held) = (usize::from(strut.free), place[usize::from(strut.held)]);
        let way = place[free] - held;
        let far = way.length();
        if far >= laid * strut.long {
            continue;
        }
        let low = smooth((1.0 - (held.z - floor) / strut.long) / (1.0 - LOW));
        let least = strut.long * (hung + (laid - hung) * low);
        if far < least {
            place[free] += way.normalize_or(Vec3A::NEG_Z) * ((least - far) * STIFF);
        }
    }
}
