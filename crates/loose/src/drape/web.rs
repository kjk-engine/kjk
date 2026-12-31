//! The skin between the two legs, for a skirt that asks for it with the rule `web`.
//!
//! A front flap of an open coat blows back between the legs of a character who runs. A leg then
//! comes down on its outer side, or the flap goes through the back of the coat. So there is a
//! surface from one thigh to the other, and one from shin to shin. Cloth that hangs in front of
//! the legs at rest does not get behind it, and cloth that hangs behind them does not get in
//! front. Around the outside of a leg, the cloth goes where it likes. Cloth that came to the
//! wrong side on that way goes home through the skin freely.
//!
//! No such skin exists on a real body. So it is there only while the body moves, or a coat would
//! come to rest on it after a high kick and hang in the air.

use glam::Vec3A;

use super::limb::Piece;
use super::solve::{Contact, SLACK};
use super::{Drape, LIMBS};

/// The skin between the legs in one step.
#[derive(Debug, Clone, Copy)]
pub(super) struct Web {
    /// Between the thighs and between the shins, at the start and at the end of the step: the
    /// upper and the lower end on the left leg, then the two on the right leg.
    was: [[Vec3A; 4]; 2],
    now: [[Vec3A; 4]; 2],
}

/// The place on the skin that is next to a sample.
struct Spot {
    /// How far it lies from the left leg to the right one, and down along the legs, from 0 to 1.
    across: f32,
    down: f32,
    on: Vec3A,
    /// The way to the front, of any length.
    normal: Vec3A,
    /// The way between the legs there, in metres.
    wide: f32,
    /// The square of the distance to the sample.
    far: f32,
}

/// What a sample knows about the skin from the last step.
#[derive(Debug, Clone, Copy)]
pub(super) struct Near {
    /// 0 between the thighs, 1 between the shins, and `u8::MAX` for a sample that has to search.
    piece: u8,
    /// The steps in which the sample is too far away to come close.
    rests: u8,
    /// Whether the sample is on the side where it hangs at rest.
    home: bool,
    place: [f32; 2],
}

impl Near {
    pub(super) const NOTHING: Near = Near {
        piece: u8::MAX,
        rests: 0,
        home: false,
        place: [0.5; 2],
    };
}

/// The steps toward the next place on the skin, for a sample that knows a place from the last
/// step and for one that has to search.
const TURNS: [u32; 2] = [2, 4];

/// How far a sample goes around a leg before it can come in on the other side, in metres.
const AROUND: f32 = 0.03;

/// A sample deeper than this on the wrong side stays there, in metres.
const LOST: f32 = 0.15;

/// The skin ends where the legs are closer to each other than this. Below the second number,
/// the samples also forget their sides. In metres.
const NARROW: [f32; 2] = [0.10, 0.06];

/// How long the skin stays after the last fast movement of the body, in seconds.
pub(super) const STAYS: f32 = 0.15;

/// A sample rests one step for each time that it is this far from the skin, in metres, and at
/// most `RESTS` steps.
const PER_STEP: f32 = 0.10;
const RESTS: f32 = 4.0;

fn on_web([a, b, c, d]: [Vec3A; 4], across: f32, down: f32) -> Vec3A {
    a.lerp(b, down).lerp(c.lerp(d, down), across)
}

impl Web {
    /// The skin between the lines through the middle of the two legs.
    pub(super) fn of(lines: &[Vec<Piece>; LIMBS - 1]) -> Option<Web> {
        let ([a, b, ..], [c, d, ..]) = (&lines[2][..], &lines[3][..]) else {
            return None;
        };
        let between = |get: fn(&Piece) -> [Vec3A; 2]| {
            [(a, c), (b, d)].map(|(left, right)| {
                let ([a, b], [c, d]) = (get(left), get(right));
                [a, b, c, d]
            })
        };
        Some(Web {
            was: between(|piece| piece.was),
            now: between(|piece| piece.now),
        })
    }

    /// The place next to `p`, from the place `start` on.
    #[inline]
    fn spot(&self, piece: usize, p: Vec3A, [mut u, mut v]: [f32; 2], turns: u32) -> Spot {
        let [a, b, c, d] = self.now[piece];
        // The surface is a + v * left + u * (top + v * twist).
        let (left, right, top) = (b - a, d - c, c - a);
        let (twist, gap) = (right - left, p - a);
        for _ in 0..turns {
            let (su, sv) = (top + twist * v, left + twist * u);
            let gap = gap - left * v - su * u;
            let (uu, vv, uv) = (su.length_squared(), sv.length_squared(), su.dot(sv));
            let per = 1.0 / (uu * vv - uv * uv).max(1e-3 * uu * vv + 1e-9);
            let (gu, gv) = (gap.dot(su), gap.dot(sv));
            u = (u + (gu * vv - gv * uv) * per).clamp(-1.0, 2.0);
            v = (v + (gv * uu - gu * uv) * per).clamp(-1.0, 2.0);
        }
        let v = if piece == 0 { v.min(1.0) } else { v.max(0.0) };
        let (su, sv) = (top + twist * v, left + twist * u);
        let on = a + left * v + su * u;
        Spot {
            across: u,
            down: v,
            on,
            normal: su.cross(sv),
            wide: su.length(),
            far: p.distance_squared(on),
        }
    }

    /// The piece and the place next to `p`.
    fn nearest(&self, p: Vec3A, last: Near) -> (usize, Spot) {
        let known = usize::from(last.piece);
        if known >= self.now.len() {
            let [upper, lower] = [0, 1].map(|piece| self.spot(piece, p, last.place, TURNS[1]));
            return if upper.far <= lower.far {
                (0, upper)
            } else {
                (1, lower)
            };
        }
        let spot = self.spot(known, p, last.place, TURNS[0]);
        // Beyond the knees, the other piece may be closer.
        let (ends, start) = if known == 0 {
            (spot.down > 0.95, 0.1)
        } else {
            (spot.down < 0.05, 0.9)
        };
        if ends {
            let other = self.spot(1 - known, p, [spot.across, start], TURNS[0]);
            if other.far < spot.far {
                return (1 - known, other);
            }
        }
        (known, spot)
    }
}

impl Drape {
    /// Keeps a sample on its side of the skin between the legs. `front` is 1 for a sample that
    /// hangs in front of the legs at rest, and -1 for one behind them.
    pub(super) fn touch_web(
        &mut self,
        web: &Web,
        (s, thick, front): (usize, f32, f32),
        (was, p): (Vec3A, Vec3A),
        base: &Contact,
    ) {
        let near = &mut self.near_web[s];
        if near.rests > 0 {
            near.rests -= 1;
            return;
        }
        let (piece, spot) = web.nearest(p, *near);
        // A place beside the skin is at least as far away as the leg there.
        let beside = (spot.across - spot.across.clamp(0.0, 1.0)).abs() * spot.wide;
        near.rests = ((spot.far + beside * beside).sqrt() / PER_STEP).min(RESTS) as u8;
        near.piece = piece as u8;
        near.place = [spot.across, spot.down];
        if beside > AROUND || piece == 1 && spot.down > 1.1 || spot.wide < NARROW[1] {
            near.home = false;
            return;
        }
        let normal = spot.normal.normalize_or_zero() * front;
        let height = (p - spot.on).dot(normal);
        near.home = height >= 0.0 || near.home && height > -LOST;
        let ends = beside > 0.0 || piece == 1 && spot.down >= 1.0 || spot.wide < NARROW[0];
        if !near.home || ends || height > thick + SLACK {
            return;
        }
        let slid = spot.on - on_web(web.was[piece], spot.across, spot.down);
        let contact = Contact {
            normal,
            from: was + slid,
            plane: spot.on.dot(normal) + thick,
            grip: 0.0,
            ..*base
        };
        self.contacts
            .push(contact.gently(self.wool.out * self.haste));
    }
}
