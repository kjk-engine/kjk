//! Takes the sliding out of planted feet. Clips from the web and motion
//! capture often slide a foot that stands, by up to 10 cm in one step.

use body_motion::pose::Joint;
use glam::Vec3;

use crate::human::{Human, Limbs};

/// A foot stands while its lowest point is this near to the floor (metres)
/// and slower than this over it (metres each second).
const LOW: f32 = 0.03;
const SLOW: f32 = 0.55;
/// It stands for at least this long (seconds).
const SHORT: f32 = 0.06;
/// A point this much higher than the lowest one bears little (metres).
const BEARS: f32 = 0.008;
/// The most a foot is moved (metres).
const FARTHEST: f32 = 0.10;

/// How far each foot has to move in every frame, in the clip's own space,
/// so that it does not slide while it stands. The floor is at `ground` under
/// the skeleton at rest and at `floor_at` in the frames. `size` turns the
/// clip's lengths into metres.
pub fn plant(
    frames: &[Vec<Joint>],
    rest: &[Joint],
    human: &Human,
    (ground, floor_at): (f32, f32),
    (size, step, looped): (f32, f32, bool),
) -> [Vec<Vec3>; 2] {
    let count = frames.len();
    let still = || vec![Vec3::ZERO; count];
    if count < 3 || step <= 0.0 {
        return [still(), still()];
    }
    let feet = [0, 1].map(|s| Foot::of(&human.sides[s], frames, rest, (ground, floor_at), size));
    // The floor runs under a character that walks in one place.
    let mut speeds: Vec<Vec3> = feet
        .iter()
        .flat_map(|foot| {
            (1..count)
                .filter(|&i| foot.low[i].max(foot.low[i - 1]) < LOW)
                .map(|i| foot.way[i])
        })
        .collect();
    let mut middle = |axis: usize| {
        speeds.sort_by(|a, b| a[axis].total_cmp(&b[axis]));
        speeds.get(speeds.len() / 2).map_or(0.0, |v| v[axis])
    };
    let floor = Vec3::new(middle(0), middle(1), 0.0);
    feet.map(|foot| {
        foot.moved(floor, step, looped)
            .into_iter()
            .map(|m| m / size)
            .collect()
    })
}

/// The lowest points of a foot from frame to frame, in metres.
struct Foot {
    /// How high the lowest is.
    low: Vec<f32>,
    /// How far what bears the foot went since the frame before.
    way: Vec<Vec3>,
}

impl Foot {
    fn of(
        limbs: &Limbs,
        frames: &[Vec<Joint>],
        rest: &[Joint],
        (ground, floor): (f32, f32),
        size: f32,
    ) -> Foot {
        let ankle = rest[limbs.foot];
        let ball = limbs
            .toe
            .map_or(ankle.at + Vec3::Y * 0.13 / size, |t| rest[t].at);
        // The heel is behind the ankle by a third of the way to the ball.
        let heel = ankle.at - (ball - ankle.at) * 0.3;
        let own = [heel, ball].map(|p| ankle.turn.inverse() * (p.with_z(ground) - ankle.at));
        let seen: Vec<[Vec3; 2]> = frames
            .iter()
            .map(|f| own.map(|p| (f[limbs.foot].point(p) - Vec3::Z * floor) * size))
            .collect();
        let low = seen.iter().map(|p| p[0].z.min(p[1].z)).collect();
        let mut way = vec![Vec3::ZERO; frames.len()];
        for i in 1..frames.len() {
            let high = [0, 1].map(|k| seen[i][k].z.max(seen[i - 1][k].z));
            let shares = high.map(|h| (-(h - high[0].min(high[1])) / BEARS).exp());
            let sum = shares[0] + shares[1];
            way[i] = [0, 1]
                .iter()
                .map(|&k| (seen[i][k] - seen[i - 1][k]) * shares[k] / sum)
                .sum::<Vec3>()
                .with_z(0.0);
        }
        Foot { low, way }
    }

    /// How far the foot has to move in every frame.
    fn moved(&self, floor: Vec3, step: f32, looped: bool) -> Vec<Vec3> {
        let count = self.low.len();
        let slid: Vec<Vec3> = self.way.iter().map(|w| *w - floor).collect();
        let stands = |i: usize| {
            let slow = |i: usize| i == 0 || i >= count || slid[i].length() < SLOW * step;
            self.low[i] < LOW && slow(i) && slow(i + 1)
        };
        // The times when the foot stands, and what takes its sliding back.
        let mut spans: Vec<(usize, Vec<Vec3>)> = Vec::new();
        let mut i = 0;
        while i < count {
            let from = i;
            while i < count && stands(i) {
                i += 1;
            }
            if i > from && (i - from) as f32 * step >= SHORT {
                let mut back = vec![Vec3::ZERO; i - from];
                for k in 1..back.len() {
                    back[k] = back[k - 1] - slid[from + k];
                }
                let mean = back.iter().sum::<Vec3>() / back.len() as f32;
                back.iter_mut().for_each(|b| *b -= mean);
                spans.push((from, back));
            }
            i = i.max(from + 1);
        }
        let ends = |spans: &[(usize, Vec<Vec3>)]| {
            let last = spans.last().map(|(from, back)| from + back.len());
            spans.first().map(|s| s.0) == Some(0) && last == Some(count) && spans.len() > 1
        };
        // A step that goes on over the end of a loop is one step.
        if looped && ends(&spans) {
            let first = spans[0].1[0];
            if let Some((_, back)) = spans.last_mut() {
                let by = first - back[back.len() - 1];
                back.iter_mut().for_each(|b| *b += by);
            }
        }
        let mut moved = vec![Vec3::ZERO; count];
        for (from, back) in &spans {
            moved[*from..from + back.len()].copy_from_slice(back);
        }
        // Between two steps the foot goes from the one to the other.
        let mut gaps: Vec<(usize, usize, Vec3, Vec3)> = Vec::new();
        for pair in spans.windows(2) {
            let end = pair[0].0 + pair[0].1.len();
            gaps.push((end, pair[1].0, pair[0].1[pair[0].1.len() - 1], pair[1].1[0]));
        }
        let mut fill = |from: usize, to: usize, a: Vec3, b: Vec3, (at, long): (usize, usize)| {
            for (i, moved) in moved[from..to].iter_mut().enumerate() {
                let t = (i + at) as f32 / long.max(1) as f32;
                *moved = a.lerp(b, t * t * (3.0 - 2.0 * t));
            }
        };
        for (from, to, a, b) in gaps {
            fill(from, to, a, b, (1, to - from + 1));
        }
        if let (Some(first), Some(last)) = (spans.first(), spans.last()) {
            let (head, end) = (first.0, last.0 + last.1.len());
            let (a, b) = (last.1[last.1.len() - 1], first.1[0]);
            let tail = count - end;
            if looped {
                fill(end, count, a, b, (1, tail + head + 1));
                fill(0, head, a, b, (tail + 1, tail + head + 1));
            } else {
                fill(0, head, b, b, (0, 1));
                fill(end, count, a, a, (0, 1));
            }
        }
        moved
            .into_iter()
            .map(|m| m.clamp_length_max(FARTHEST))
            .collect()
    }
}
