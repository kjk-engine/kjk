//! Where the characters' shadows fall on the ground, worked out ahead of the
//! shader.
//!
//! The shader traces a character's shadow at every pixel near the character.
//! In a crowd nearly all of that work finds nothing: a lamp over a street
//! throws a person's shadow two or three metres, and one way. So each frame
//! the shadows are first laid out on plans of the ground, squares of cells
//! seen from above. The cells grow with the distance from the camera, so near
//! ones follow the shadows closely.
//!
//! The coarse plan (`Plan::near`) says which characters a pixel may be near.
//! It leaves out no character that the shader would find by itself.
//!
//! The fine plan (`FinePlan`) lists, for each cell, which characters shade
//! it under which lamps. It has only the lamps that matter most where a
//! character stands (`strongest`). In a living area it takes the place of the
//! coarse one. The rooms with baked light read the lamps and the characters
//! from it (`odyssey_ground_shade.wesl`). Everything else only reads from it
//! which characters to trace (`odyssey_casters.wesl`'s `casters_planned`).

use bevy::prelude::*;
use bevy::render::render_resource::ShaderType;
use bevy::tasks::{ComputeTaskPool, ParallelSlice, TaskPool};

use crate::fp_hands::smoothstep;
use crate::lights::VIS_ROOMS;
use crate::shade_limbs::{Above, Beam, Limbs};
use crate::shadows::CASTERS;

/// How many cells the coarse and the fine plan have along each side.
pub const COARSE: usize = 32;
pub const FINE: usize = 192;

/// How many pairs of a lamp and a character all of the cells list together.
pub const PAIRS: usize = 32768;

/// How many pairs one task works out.
const PAIRS_AT_ONCE: usize = 4;

/// How a cell of the fine plan is packed: the bits of the place where its
/// pairs start, of how many they are, and how many steps to a metre the
/// height in the bits above them has.
const START_BITS: u32 = 15;
const COUNT_BITS: u32 = 6;
const HEIGHT_BITS: u32 = 32 - START_BITS - COUNT_BITS;
const HEIGHT_STEPS: f32 = 16.0;

/// The plans reach at least this far from their middle (metres). Round a
/// single character the cells would otherwise be so small that one long
/// shadow filled the whole list.
const LEAST_HALF: f32 = 24.0;

/// This far from the camera (metres) the cells are twice as wide as at it
/// (`odyssey_casters.wesl`'s `STRETCH`).
const STRETCH: f32 = 12.0;

/// How many lamps the pairs of one frame name. The places after them stand
/// for other things: a body that touches the ground, and the two suns.
pub const LAMPS: usize = 61;
const TOUCHES: u16 = 61;
const SUNS: [u16; 2] = [62, 63];

/// A pair's strength is stored in this many steps for each whole.
const STRENGTH: f32 = 16.0;

/// The most that a character's shadows are strengthened for the lamps that
/// are left out, as `odyssey_fitted_lights.wesl`'s `FITTED_REST`.
const REST: f32 = 2.0;

/// How far below a character's floor the fine plan follows its shadows
/// (metres). The shader lets them fade out by there
/// (`odyssey_ground_shade.wesl`'s `LEDGE`).
const LEDGE: f32 = 0.5;

/// The lights' sources as the shader has them, metres and radians across
/// their half (`odyssey_fitted_lights.wesl`'s `FITTED_SOURCE` and
/// `odyssey_shadows.wesl`'s `LEAST_SOURCE` and `SUN_SOURCE`).
const SOURCE: f32 = 0.16;
const LEAST_SOURCE: f32 = 0.08;
const SUN_SOURCE: f32 = 0.03;

/// A pair names the capsules that shade the ground within this height of the
/// ground under the character's feet (metres). Most pixels near a character
/// show that ground (`odyssey_ground_shade.wesl`'s `LEVEL`).
const LEVEL: f32 = 0.1;

/// How near a body must be to a surface to darken it by its touch
/// (`odyssey_shadows.wesl`'s `CONTACT_REACH`).
const CONTACT_REACH: f32 = 0.35;

/// The longest strip of light that is taken as one point (metres). A longer
/// one is cut up.
const POINT: f32 = 0.5;

/// How far away a sun stands (metres). Its shadows then run side by side.
const SUN_AWAY: f32 = 500.0;

/// At most this many lamps shade the ground from one character, and only
/// those that give this share or more of the light where it stands.
const MOST: usize = 3;
const LEAST_SHARE: f32 = 0.1;

/// How much of a lamp's light reaches a surface that faces away from it
/// (`odyssey_bindings.wesl`'s `COMBAT_WRAP`).
const WRAP: f32 = 0.3;

/// Where a lamp gives less light than this it shades nothing. The shader lets
/// its shadows fade out by there (`odyssey_ground_shade.wesl`'s `FAINT`).
const FAINT: f32 = 0.03;

/// A lamp that throws shadows on the ground, in Bevy world space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lamp {
    pub at: Vec3,
    /// From its middle to one end. It is zero for a round lamp.
    pub half: Vec3,
    /// How far it shines (metres).
    pub radius: f32,
    /// How bright it is at most, when it flickers.
    pub bright: f32,
    /// The way it shines, and how narrow. It shines all round at 0.
    pub aim: Vec4,
    /// The lamp as the shader reads it (`fitted_lights::grid`'s two words).
    pub packed: [UVec4; 2],
}

/// The way toward each of the area's two suns that shines on a character.
pub type SunsOn = [Option<Vec3>; 2];

/// The area's fitted lights (`game_render`'s `fitted_lights`).
#[derive(Resource, Default)]
pub struct Lamps(pub Vec<Lamp>);

/// A character as the plans see it: an upright cylinder.
#[derive(Clone, Copy, Debug)]
pub struct Body {
    pub centre: Vec3,
    /// How far from its centre its shadows are traced.
    pub reach: f32,
    /// How far it reaches from the upright line through its centre.
    pub breadth: f32,
    /// How high it reaches, and the floor under it.
    pub top: f32,
    pub floor: f32,
    /// How high the ground under its feet is. The floor is never higher.
    pub level: f32,
    /// A bit for each room whose lamps do not shine where it stands
    /// (`GpuCaster::unseen`).
    pub unseen: UVec4,
}

/// A square of the ground, cut into cells that grow away from its middle.
#[derive(Clone, Debug)]
struct Square {
    middle: Vec2,
    /// How many cells one `STRETCH` more of the way takes.
    scale: f32,
    /// How far from the middle each cell along a side lies, and half its
    /// width (metres).
    cells: Vec<Vec2>,
}

/// Where a shadow lies, seen from above: two circles on the ground, each with
/// its radius in z. The shadow covers every circle between them.
#[derive(Clone, Copy, Debug)]
struct Spread {
    from: Vec3,
    to: Vec3,
    /// The light that throws it. The touch of a body has none.
    light: Option<Light>,
    /// The ground that a part of a strip of light shines on.
    band: Option<Band>,
}

/// The ground beside a part of a strip of light. The shader takes the point of
/// the strip nearest to what it lights, so no other ground sees that part.
#[derive(Clone, Copy, Debug)]
struct Band {
    /// The strip's middle and the way it runs, seen from above.
    at: Vec2,
    run: Vec2,
    /// Where the part begins and ends along it (metres).
    from: f32,
    to: f32,
}

impl Band {
    /// Whether the ground within `slack` metres of `at` may lie beside it.
    fn meets(&self, at: Vec2, slack: f32) -> bool {
        let along = (at - self.at).dot(self.run);
        along + slack > self.from && along - slack < self.to
    }
}

/// Where the light of a shadow is from the body.
#[derive(Clone, Copy, Debug)]
struct Light {
    at: Vec3,
    /// How far from there it shines on anything.
    reach: f32,
    /// How high it hangs over the body's top (metres).
    over: f32,
    /// How far the body's near and far sides are from under it (metres).
    beside: f32,
    beyond: f32,
}

impl Light {
    /// The highest that it shines on anything over the ground within `slack`
    /// metres of `at`, or `None` where it does not reach at all.
    fn highest(&self, at: Vec2, slack: f32) -> Option<f32> {
        let away = (at.distance(self.at.xz()) - slack).max(0.0);
        let up2 = self.reach * self.reach - away * away;
        (up2 > 0.0).then(|| self.at.y + up2.sqrt())
    }

    /// How steeply the shadow of `body` ends `past` metres behind it
    /// (radians, less than 0 when it goes up).
    ///
    /// It ends at the line from the light over the body's top. The light's
    /// width turns that line up by a small angle.
    fn down(&self, body: &Body, past: f32) -> f32 {
        let far = past + body.top - body.floor + LEDGE;
        let side = if self.over > 0.0 {
            self.beyond
        } else {
            self.beside
        };
        self.over.atan2(side) - soft(body, far) / self.over.hypot(self.beside)
    }
}

/// How wide the soft edge of the shadow of `body` is on a point `far` metres
/// behind it, at the body (metres).
fn soft(body: &Body, far: f32) -> f32 {
    SOURCE.max(LEAST_SOURCE * far) + LEAST_SOURCE * body.breadth
}

impl Spread {
    /// The ground round `body`, `past` metres farther than it reaches.
    fn round(body: &Body, past: f32) -> Spread {
        let circle = body.centre.xz().extend(body.breadth + past);
        Spread {
            from: circle,
            to: circle,
            light: None,
            band: None,
        }
    }

    /// How high the ground within `slack` metres of `at`, `away` metres from the
    /// middle of `body` or more, is shaded. It is `None` where no light of the
    /// spread falls.
    fn shaded(&self, body: &Body, at: Vec2, slack: f32, away: f32) -> Option<f32> {
        if self.band.is_some_and(|band| !band.meets(at, slack)) {
            return None;
        }
        let highest = self
            .light
            .map_or(Some(f32::MAX), |light| light.highest(at, slack))?;
        Some(self.height(body, away).min(highest))
    }

    /// No point higher than this is shaded `away` metres from the middle of
    /// `body`.
    fn height(&self, body: &Body, away: f32) -> f32 {
        let Some(light) = self.light else {
            return body.top + CONTACT_REACH;
        };
        let past = (away - body.breadth).max(0.0);
        let down = light.down(body, past);
        let from = body.top + light.over;
        if down > 0.0 {
            let line = from - down.tan() * (light.beside + past);
            let far = past + body.top - body.floor + LEDGE;
            line.min(body.top + soft(body, far) / down.cos())
        } else {
            from + (-down).min(STEEPEST).tan() * (light.beyond + past)
        }
    }
}

/// The steepest that a shadow is followed upward (radians).
const STEEPEST: f32 = 1.5;

impl Square {
    /// The ground under the sphere `all`, as seen from `eye`.
    fn new(all: Vec4, eye: Vec3, side: usize) -> Square {
        let off = (eye.xz() - all.xz()).clamp_length_max(all.w);
        let half = (off.abs().max_element() + all.w).max(LEAST_HALF);
        let scale = side as f32 / 2.0 / (half / STRETCH).ln_1p();
        let edge = |cell: usize| {
            let from_middle = cell as f32 - side as f32 / 2.0;
            STRETCH * (from_middle.abs() / scale).exp_m1() * from_middle.signum()
        };
        Square {
            middle: all.xz() + off,
            scale,
            cells: (0..side)
                .map(|cell| {
                    let (low, high) = (edge(cell), edge(cell + 1));
                    Vec2::new(low + high, high - low) / 2.0
                })
                .collect(),
        }
    }

    /// The middle of the cell `index`, and how far its corners are from there
    /// (metres).
    fn cell(&self, index: usize) -> (Vec2, f32) {
        let side = self.cells.len();
        let (x, y) = (self.cells[index % side], self.cells[index / side]);
        (self.middle + Vec2::new(x.x, y.x), x.y.hypot(y.y))
    }

    /// How many cells from the square's corner `at` lies.
    fn place(&self, at: Vec2) -> Vec2 {
        let off = at - self.middle;
        let cells = off.abs().map(|off| (off / STRETCH).ln_1p() * self.scale);
        self.cells.len() as f32 / 2.0 + cells * off.signum()
    }

    /// Calls `mark` for each cell that meets `spread` and the ground that the
    /// shadows of `body` are traced to. It also gets how high the cell is
    /// shaded.
    fn cover(&self, spread: &Spread, body: &Body, mut mark: impl FnMut(usize, f32)) {
        let (from, to) = (spread.from, spread.to);
        let way = to.truncate() - from.truncate();
        let length = way.length();
        let way = way / length.max(1e-6);
        let grows = (to.z - from.z) / length.max(1e-6);
        // How far ahead of a point beside the line the circle that reaches
        // it best has its centre, for each metre beside the line.
        let ahead = if grows.abs() < 0.999 {
            grows / (1.0 - grows * grows).sqrt()
        } else {
            1e6 * grows.signum()
        };
        let middle = body.centre.xz();
        let low = (from.truncate() - from.z).min(to.truncate() - to.z);
        let high = (from.truncate() + from.z).max(to.truncate() + to.z);
        let (low, high) = (low.max(middle - body.reach), high.min(middle + body.reach));
        let last = Vec2::splat(self.cells.len() as f32 - 1.0);
        let cell_of = |at: Vec2| self.place(at).clamp(Vec2::ZERO, last).as_uvec2();
        let (low, high) = (cell_of(low - ROUNDING), cell_of(high + ROUNDING));
        for row in low.y as usize..=high.y as usize {
            for column in low.x as usize..=high.x as usize {
                let (x, y) = (self.cells[column], self.cells[row]);
                let cell = self.middle + Vec2::new(x.x, y.x);
                // A cell is taken as a circle around it.
                let slack = x.y.hypot(y.y) + ROUNDING;
                let off = cell - from.truncate();
                let along = off.dot(way);
                let beside = off.perp_dot(way).abs();
                let at = (along + beside * ahead).clamp(0.0, length);
                let apart2 = (along - at) * (along - at) + beside * beside;
                let near = from.z + grows * at + slack;
                let away = cell.distance(middle) - slack;
                if apart2 < near * near
                    && away < body.reach
                    && let Some(height) = spread.shaded(body, cell, slack, away)
                {
                    mark(row * self.cells.len() + column, height);
                }
            }
        }
    }
}

/// How far the shader may place a point off from where this places it
/// (metres).
const ROUNDING: f32 = 0.01;

/// The plans of one frame.
pub struct Plan {
    coarse: Square,
    fine: Square,
    /// For each cell of the coarse plan, a bit for each character that is
    /// near enough to shade something over it, and in y a bit for each one
    /// that a fight's light may shade it from.
    pub near: Box<[UVec2; COARSE * COARSE]>,
    /// The height that the fine cells' heights are counted from.
    base: f32,
}

/// The lists of the fine plan, as the shader reads them
/// (`odyssey_bindings.wesl`'s `FinePlan`).
#[derive(Clone, Debug, PartialEq, ShaderType)]
pub struct FinePlan {
    /// For each cell, where its pairs start in `pairs`, how many they are, and
    /// how high over the plan's `base` they shade anything (`START_BITS`).
    pub cells: [u32; FINE * FINE],
    /// The pairs. The lowest 6 bits of each are the lamp, or `TOUCHES` or one
    /// of `SUNS`. The next 5 are the character, and the next 5 the strength of
    /// the shadow in `STRENGTH`s. The last 16 are the capsules that shade the
    /// character's own ground there (`LEVEL`).
    pub pairs: [u32; PAIRS],
    /// What each of `pairs` shades over the ground, as on a wall: the lowest 16
    /// bits are the capsules that shade anything there, and those above them
    /// how high over `base` they do (`HEIGHT_STEPS`).
    pub over: [u32; PAIRS],
    /// The lamps that the pairs name.
    pub lamps: [[UVec4; 2]; LAMPS],
    /// How high the ground under each character's feet is (`Body::level`).
    pub levels: [f32; CASTERS],
}

impl Default for FinePlan {
    fn default() -> FinePlan {
        FinePlan {
            cells: [0; FINE * FINE],
            pairs: [0; PAIRS],
            over: [0; PAIRS],
            lamps: [[UVec4::ZERO; 2]; LAMPS],
            levels: [0.0; CASTERS],
        }
    }
}

/// What throws a shadow, or that a body only touches the ground.
#[derive(Clone, Copy)]
enum By<'a> {
    Touch,
    Sun(Vec3),
    Lamp(&'a Lamp),
}

impl By<'_> {
    /// Which of `limbs` shade the ground within `slack` metres of `at`.
    fn hidden_by(self, limbs: &Limbs, at: Vec3, slack: f32) -> u32 {
        match self {
            By::Touch => limbs.touching(at, slack, CONTACT_REACH),
            By::Sun(toward) => limbs.hiding(
                at,
                slack,
                &Beam {
                    toward,
                    distance: f32::MAX,
                    source: SUN_SOURCE,
                },
            ),
            By::Lamp(lamp) => {
                let way = lamp.way(at);
                let distance = way.length().max(1e-3);
                let nearest = (distance - 2.0 * slack).max(1e-3);
                limbs.hiding(
                    at,
                    slack,
                    &Beam {
                        toward: way / distance,
                        distance,
                        source: (SOURCE / nearest).clamp(LEAST_SOURCE, 1.0),
                    },
                )
            }
        }
    }

    /// Which of `limbs` shade anything over the ground within `slack` metres of
    /// `at`, and how high they do at most. Nothing under `low` or over `high`
    /// matters.
    fn hidden_over(self, limbs: &Limbs, at: Vec2, slack: f32, low: f32, high: f32) -> (u32, f32) {
        let (height, way, least) = match self {
            By::Touch => return limbs.touching_over(at, slack, CONTACT_REACH),
            By::Sun(toward) => {
                let way = toward * (SUN_OVER / toward.xz().length().max(1e-6));
                (way.y, way.xz(), SUN_SOURCE)
            }
            By::Lamp(lamp) => {
                let way = lamp.way(at.xxy().with_y(lamp.at.y));
                (lamp.at.y, way.xz(), LEAST_SOURCE)
            }
        };
        let (toward, distance) = way.normalize_and_length();
        let nearest = distance - 2.0 * slack;
        // The nearest point of a strip that does not hang level lies elsewhere
        // for each height.
        let tilts = matches!(self, By::Lamp(lamp) if lamp.half.y.abs() > OVERHEAD);
        if nearest < OVERHEAD || tilts {
            return (u32::MAX, high);
        }
        let rise = (height - low).abs().max((height - high).abs());
        let steep = (rise / nearest).hypot(1.0);
        limbs.hiding_over(
            at,
            slack,
            &Above {
                toward,
                distance,
                height,
                source: (SOURCE / nearest).max(least * steep),
                steep,
                low,
            },
        )
    }
}

/// A light no farther than this from over a point (metres) shines straight down
/// on it, so its shadows are not told apart from above.
const OVERHEAD: f32 = 0.1;

/// How far away a sun is seen from above (metres).
const SUN_OVER: f32 = 1e5;

/// A cell that a pair shades.
struct Mark {
    cell: u32,
    /// How high it does.
    height: f32,
    /// The pair's words there (`FinePlan::pairs` and `FinePlan::over`).
    limbs: u32,
    over: u32,
}

/// One character under one lamp.
struct Pair<'a> {
    lamp: u16,
    by: By<'a>,
    slot: usize,
    strength: f32,
    /// How much it matters, for when there are too many.
    weight: f32,
    spreads: Vec<Spread>,
}

impl Plan {
    /// The plans of the ground under the sphere `all`, for a camera at `eye`.
    /// The coarse one has `bodies`.
    pub fn new(all: Vec4, eye: Vec3, bodies: &[Body]) -> Plan {
        let mut plan = Plan {
            coarse: Square::new(all, eye, COARSE),
            fine: Square::new(all, eye, FINE),
            near: Box::new([UVec2::ZERO; COARSE * COARSE]),
            base: (bodies.iter())
                .map(|body| body.floor - LEDGE)
                .fold(f32::MAX, f32::min),
        };
        for (slot, body) in bodies.iter().enumerate() {
            let near = Spread::round(body, body.reach - body.breadth);
            (plan.coarse).cover(&near, body, |cell, _| plan.near[cell].x |= 1 << slot);
        }
        plan
    }

    /// Adds to the coarse plan where the character `slot` may shade something
    /// from a fight's light at `at`, which shines `reach` far and lies `slack`
    /// metres from there at most.
    pub fn fight(&mut self, slot: usize, body: &Body, at: Vec3, slack: f32, reach: f32) {
        if let Some(spread) = body.shadow(at, slack, reach) {
            (self.coarse).cover(&spread, body, |cell, _| self.near[cell].y |= 1 << slot);
        }
    }

    /// The two plans' middle (Bevy's x and z), the fine one's scale, and the
    /// height that its cells' heights are counted from.
    pub fn frame(&self) -> Vec4 {
        self.fine.middle.extend(self.fine.scale).extend(self.base)
    }

    /// Lays out the fine plan: `bodies`, of `limbs` each, under `lamps`. Each
    /// is also under those of the two suns that see it, which lie that way in
    /// `suns`.
    pub fn shade(
        &self,
        bodies: &[Body],
        limbs: &[Limbs],
        lamps: &[Lamp],
        suns: &[SunsOn],
    ) -> Box<FinePlan> {
        let half = self.fine.cells.last().map_or(0.0, |last| last.x + last.y);
        let near: Vec<&Lamp> = (lamps.iter())
            .filter(|lamp| {
                let off = (lamp.at.xz() - self.fine.middle).abs() - half;
                off.max_element() < lamp.radius + lamp.half.length()
            })
            .collect();
        let mut slots: Vec<usize> = Vec::new();
        let mut pairs: Vec<Pair> = Vec::new();
        for (slot, (body, &suns)) in bodies.iter().zip(suns).enumerate() {
            pairs.push(Pair {
                lamp: TOUCHES,
                by: By::Touch,
                slot,
                strength: 1.0,
                weight: f32::MAX,
                spreads: vec![Spread::round(body, CONTACT_REACH)],
            });
            for (lamp, way) in SUNS.into_iter().zip(suns) {
                let Some(way) = way.filter(|way| way.y > 0.0) else {
                    continue;
                };
                let at = body.centre + way * SUN_AWAY;
                pairs.push(Pair {
                    lamp,
                    by: By::Sun(way),
                    slot,
                    strength: 1.0,
                    weight: f32::MAX,
                    spreads: body.shadow(at, 0.0, f32::MAX).into_iter().collect(),
                });
            }
            for (index, strength, weight) in strongest(&near, body) {
                let lamp = near[index];
                let named = slots.iter().position(|&other| other == index);
                // The lamps of the characters nearest the camera come first.
                let named = match named {
                    Some(named) => named,
                    None if slots.len() < LAMPS => {
                        slots.push(index);
                        slots.len() - 1
                    }
                    None => continue,
                };
                pairs.push(Pair {
                    lamp: named as u16,
                    by: By::Lamp(lamp),
                    slot,
                    strength,
                    weight,
                    spreads: lamp.spreads(body).collect(),
                });
            }
        }
        let mut plan = self.lists(pairs, bodies, limbs);
        for (to, index) in plan.lamps.iter_mut().zip(slots) {
            *to = near[index].packed;
        }
        for (to, body) in plan.levels.iter_mut().zip(bodies) {
            *to = body.level;
        }
        plan
    }

    /// The cells' lists. The pairs of one lamp lie together in each.
    fn lists(&self, mut pairs: Vec<Pair>, bodies: &[Body], limbs: &[Limbs]) -> Box<FinePlan> {
        // The strongest come first, so the weakest are left out when there
        // are too many.
        pairs.sort_by(|a, b| b.weight.total_cmp(&a.weight));
        // This takes most of the plan's time, and no pair needs another one.
        let pool = ComputeTaskPool::get_or_init(TaskPool::new);
        let marked = pairs.par_chunk_map(pool, PAIRS_AT_ONCE, |_, pairs| {
            (pairs.iter())
                .map(|pair| self.marks(pair, &bodies[pair.slot], &limbs[pair.slot]))
                .collect::<Vec<_>>()
        });
        let mut room = PAIRS;
        let mut kept: Vec<(&Pair, Vec<Mark>)> = Vec::with_capacity(pairs.len());
        for (pair, marks) in pairs.iter().zip(marked.into_iter().flatten()) {
            let Some(left) = room.checked_sub(marks.len()) else {
                break;
            };
            room = left;
            kept.push((pair, marks));
        }
        // The touches and the suns come first. A cell with too many pairs then
        // leaves out lamps.
        kept.sort_by_key(|(pair, _)| (pair.lamp < TOUCHES, pair.lamp));
        let mut heights = vec![f32::MIN; FINE * FINE];
        let mut counts = vec![0u32; FINE * FINE];
        for mark in kept.iter().flat_map(|(_, marks)| marks) {
            counts[mark.cell as usize] += 1;
            heights[mark.cell as usize] = heights[mark.cell as usize].max(mark.height);
        }
        let mut plan = Box::<FinePlan>::default();
        let mut start = 0;
        for ((list, count), height) in plan.cells.iter_mut().zip(&mut counts).zip(heights) {
            if *count == 0 {
                continue;
            }
            let height = steps_over(self.base, height, HEIGHT_BITS);
            let listed = (*count).min((1 << COUNT_BITS) - 1);
            *list = start | listed << START_BITS | height << (START_BITS + COUNT_BITS);
            // From here on `counts` holds where the cell's next pair goes.
            start += std::mem::replace(count, start);
        }
        for (pair, marks) in kept {
            let strength = (pair.strength * STRENGTH).round().clamp(0.0, 31.0) as u32;
            let word = u32::from(pair.lamp) | (pair.slot as u32) << 6 | strength << 11;
            for mark in marks {
                let to = counts[mark.cell as usize] as usize;
                counts[mark.cell as usize] += 1;
                plan.pairs[to] = word | mark.limbs;
                plan.over[to] = mark.over;
            }
        }
        plan
    }

    /// The cells that `pair` shades, a character of `limbs` with its lamp.
    fn marks(&self, pair: &Pair, body: &Body, limbs: &Limbs) -> Vec<Mark> {
        let mut parts: Vec<(u32, f32)> = Vec::new();
        for spread in &pair.spreads {
            (self.fine).cover(spread, body, |cell, height| {
                parts.push((cell as u32, height));
            });
        }
        // The parts of a strip's shadow lie over each other.
        if pair.spreads.len() > 1 {
            parts.sort_unstable_by(|a, b| (a.0.cmp(&b.0)).then(b.1.total_cmp(&a.1)));
            parts.dedup_by_key(|&mut (cell, _)| cell);
        }
        let marks = parts.into_iter().filter_map(|(cell, high)| {
            let (at, slack) = self.fine.cell(cell as usize);
            let (slack, low) = (slack + ROUNDING, body.floor - LEDGE);
            let (over, height) = pair.by.hidden_over(limbs, at, slack, low, high);
            (over != 0).then(|| {
                let level = at.xxy().with_y(body.level);
                let hidden = pair.by.hidden_by(limbs, level, slack.hypot(LEVEL));
                let height = height.min(high);
                Mark {
                    cell,
                    height,
                    limbs: hidden << 16,
                    over: over & 0xffff | steps_over(self.base, height, 16) << 16,
                }
            })
        });
        marks.collect()
    }
}

/// How many steps `height` lies over `base`, no fewer (`HEIGHT_STEPS`), in this
/// many `bits`.
fn steps_over(base: f32, height: f32, bits: u32) -> u32 {
    let steps = ((height - base) * HEIGHT_STEPS).ceil();
    steps.clamp(0.0, (1 << bits) as f32 - 1.0) as u32
}

/// The lamps of `near` that matter most to where `body` stands: the place of
/// each, how strong its shadow is, and how much light it gives there.
///
/// A lamp fades out of the list as it grows weaker than the others, so no
/// shadow comes or goes at once while the body walks. The light of the lamps
/// left out is spread over the shadows of the rest, so that a hall with many
/// lamps shows a shadow too.
fn strongest(near: &[&Lamp], body: &Body) -> Vec<(usize, f32, f32)> {
    let feet = body.centre.with_y(body.floor + 0.05);
    let mut found: Vec<(usize, f32)> = (near.iter().enumerate())
        .filter(|(_, lamp)| lamp.reaches(body.unseen))
        .map(|(index, lamp)| (index, lamp.light_at(feet)))
        .filter(|&(_, light)| light > 0.0)
        .collect();
    let all: f32 = found.iter().map(|&(_, light)| light).sum();
    found.sort_by(|a, b| b.1.total_cmp(&a.1));
    let next = found.get(MOST).map_or(0.0, |&(_, light)| light);
    let least = (0.9 * next).max(all * LEAST_SHARE);
    found.truncate(MOST);
    let kept = |light: f32| ((light - least) / (0.2 * least).max(1e-9)).clamp(0.0, 1.0);
    let named: f32 = (found.iter()).map(|&(_, light)| light * kept(light)).sum();
    let rest = (all / named.max(1e-9)).clamp(1.0, REST);
    (found.into_iter())
        .map(|(index, light)| (index, kept(light) * rest, light))
        .filter(|&(_, strength, _)| strength > 0.5 / STRENGTH)
        .collect()
}

impl Lamp {
    /// Whether the lamp shines into a room that sees no light of the rooms
    /// `unseen`, as `odyssey_fitted_lights.wesl`'s `fitted_reaches`.
    fn reaches(&self, unseen: UVec4) -> bool {
        let room = (self.packed[1].w >> 24) as usize;
        room >= VIS_ROOMS || unseen[room / 32] & (1 << (room % 32)) == 0
    }

    /// The way from `at` to the point of the lamp nearest to it.
    fn way(&self, at: Vec3) -> Vec3 {
        let away = self.at - at;
        let half = self.half.length();
        let run = self.half / half.max(1e-6);
        away + run * (-away.dot(run)).clamp(-half, half)
    }

    /// How much light the lamp gives a floor at `at`, by the shader's rules
    /// (`odyssey_fitted_lights.wesl`'s `fitted_lights`).
    fn light_at(&self, at: Vec3) -> f32 {
        let way = self.way(at);
        let edge = way.length_squared() / (self.radius * self.radius);
        if edge >= 1.0 {
            return 0.0;
        }
        let toward = way.normalize_or_zero();
        let cone = if self.aim.w > 0.0 {
            let out = -self.aim.truncate().dot(toward);
            0.33 + 0.67 * smoothstep(self.aim.w - 0.5, self.aim.w + 0.1, out)
        } else {
            1.0
        };
        let faces = WRAP + (1.0 - WRAP) * toward.y.max(0.0);
        self.bright * falloff(edge) * cone * faces
    }

    /// How far the lamp gives anything as much light as `FAINT` (metres).
    fn shades(&self) -> f32 {
        let (mut near, mut far) = (0.0, 1.0);
        // Its light only grows weaker with the distance.
        for _ in 0..10 {
            let middle: f32 = (near + far) / 2.0;
            if self.bright * falloff(middle * middle) > FAINT {
                near = middle;
            } else {
                far = middle;
            }
        }
        self.radius * far
    }

    /// Where the lamp throws the shadow of `body`. A strip's shadow is cut up
    /// (`POINT`).
    fn spreads(self, body: &Body) -> impl Iterator<Item = Spread> {
        let (half, reach) = (self.half.length(), self.shades());
        let parts = (2.0 * half / POINT).ceil().max(1.0);
        let run = self.half.normalize_or_zero();
        // How far a point's height may move the nearest point of a strip that
        // does not hang level.
        let tilt = run.y.abs() * (self.at.y - body.floor).abs().max(self.radius);
        (0..parts as usize).filter_map(move |part| {
            let end = |part: usize| (2.0 * part as f32 / parts - 1.0) * half;
            let (from, to) = (end(part), end(part + 1));
            let at = self.at + run * (from + to) / 2.0;
            let mut spread = body.shadow(at, (to - from) / 2.0, reach)?;
            let last = part + 1 == parts as usize;
            spread.band = (parts > 1.0).then_some(Band {
                at: self.at.xz(),
                run: run.xz(),
                from: if part == 0 { f32::MIN } else { from - tilt },
                to: if last { f32::MAX } else { to + tilt },
            });
            Some(spread)
        })
    }
}

/// `odyssey_bindings.wesl`'s `FIGHT_CORE`.
const FIGHT_CORE: f32 = 0.45;

/// `odyssey_fitted_lights.wesl`'s `fitted_ray`: how much of a lamp's light
/// arrives, by the square of the distance as a share of its radius.
fn falloff(edge: f32) -> f32 {
    let window = 1.0 - edge * edge;
    window * window / (1.0 + edge / (FIGHT_CORE * FIGHT_CORE))
}

impl Body {
    /// Where the body's shadow lies under a light at `at` that shines `reach`
    /// far. The light may be `slack` metres from `at`.
    ///
    /// A point in the shadow lies on a line from the light past the body. It
    /// is `past` times as far behind the body as the body is from the light.
    /// A lamp over the body's head ends its shadow on the floor. One lower
    /// than its head throws it as far as the light or the shadows reach.
    fn shadow(&self, at: Vec3, slack: f32, reach: f32) -> Option<Spread> {
        let away = self.centre - at;
        let apart = away.xz().length();
        let nearest = (apart - self.breadth - slack).max(0.05);
        if nearest >= reach {
            return None;
        }
        let light = Light {
            at,
            reach: reach + slack,
            over: at.y - slack - self.top,
            beside: nearest,
            beyond: apart + self.breadth + slack,
        };
        let mut past = (reach / nearest - 1.0).min((self.reach + self.breadth) / nearest);
        // The soft edge grows with the length of the shadow, so its end is
        // found by steps from the farthest.
        for _ in 0..3 {
            let metres = (past * light.beyond).min(self.reach);
            let drop = light.down(self, metres).max(0.0).tan() * light.beyond;
            let height = self.top + light.over - self.floor + LEDGE;
            past = past.min((height / drop.max(1e-6) - 1.0).max(0.0));
        }
        // The shadow's edge is soft, wider the farther it falls: half as wide
        // as the source seen from the point, at the body.
        let distance = away.length();
        let soft = (SOURCE * past / (1.0 + past)).max(LEAST_SOURCE * past * distance);
        let radius =
            (self.breadth + soft + LEAST_SOURCE * self.breadth) * (1.0 + past) + slack * past;
        let to = self.centre.xz() + away.xz() * past;
        Some(Spread {
            from: self.centre.xz().extend(self.breadth),
            to: to.extend(radius),
            light: Some(light),
            band: None,
        })
    }
}
