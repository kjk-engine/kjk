//! The ground and the clouds of the planets and moons as cube textures.
//!
//! The colour of a texel is the ground, and its alpha says how thick the clouds are over it. A
//! planet gets a texture of one texel for each side at once. Threads beside the game paint a
//! larger one while the planet is seen larger. They paint one planet at a time.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use asset_odyssey::texture::{Encoding, TextureFacts, TextureIr};
use bevy::prelude::*;
use bevy::tasks::futures_lite::future::yield_now;
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on, poll_once};
use kjk_game::space_sky::Ball;
use sim::InternId;

/// The smallest and the largest side of a painted texture, in texels.
const SIDES: [u32; 2] = [64, 1_024];

/// The planet is seen with so many texels of the screen for each unit of the tangent of half its
/// angle. A screen with 1,440 lines has about this many.
const SCREEN: f32 = 2_500.0;

/// The levels of one side of a cube, the largest first. Each has four bytes for a texel.
type Levels = Vec<Vec<u8>>;

struct Surface {
    side: u32,
    image: Handle<Image>,
}

/// A texture that is painted now.
struct Job {
    of: InternId,
    side: u32,
    faces: Vec<Task<Levels>>,
    done: Vec<Levels>,
}

/// The textures of the planets that are in the sky.
#[derive(Default)]
pub struct Surfaces {
    known: BTreeMap<InternId, Surface>,
    job: Option<Job>,
}

/// The side of the texture that a planet needs which is seen `half` wide, as a tangent. Its texels
/// are as small as those of the screen.
fn wanted(half: f32) -> u32 {
    let [least, most] = SIDES;
    // A side of the cube covers a quarter of the way around the planet.
    let texels = (half * SCREEN).clamp(1.0, most as f32) as u32;
    texels.next_power_of_two().clamp(least, most)
}

/// The direction from the middle of the cube to a texel. `side` is one of the six sides in the
/// order of the graphics card, and `across` and `down` go from -1 to 1.
pub fn way(side: usize, across: f32, down: f32) -> Vec3 {
    let way = match side {
        0 => Vec3::new(1.0, -down, -across),
        1 => Vec3::new(-1.0, -down, across),
        2 => Vec3::new(across, 1.0, down),
        3 => Vec3::new(across, -1.0, -down),
        4 => Vec3::new(across, -down, 1.0),
        _ => Vec3::new(-across, -down, -1.0),
    };
    way.normalize()
}

/// One side of the cube with `texels` texels along each edge, and its smaller levels.
pub fn paint(ball: &Ball, side: usize, texels: u32) -> Levels {
    let lines = (0..texels).flat_map(|y| line(ball, side, (y, texels)));
    with_smaller(lines.collect(), texels)
}

/// The same as [`paint`], for a thread beside the game. A large side takes long, and the game reads
/// the models of its ships with the same few threads. So each line of the side makes room for the
/// work that waits.
pub async fn paint_beside(ball: Arc<Ball>, side: usize, texels: u32) -> Levels {
    let mut level = Vec::with_capacity((texels * texels * 4) as usize);
    for y in 0..texels {
        level.extend(line(&ball, side, (y, texels)));
        yield_now().await;
    }
    with_smaller(level, texels)
}

/// The line `y` of one side of the cube with `texels` lines, from the top.
fn line(ball: &Ball, side: usize, (y, texels): (u32, u32)) -> Vec<u8> {
    let share = |texel: u32| (texel as f32 + 0.5) / texels as f32 * 2.0 - 1.0;
    let byte = |part: f32| (part.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    let texel = |x: u32| {
        let own = way(side, share(x), share(y));
        let [red, green, blue] = ball.land(own).to_array().map(byte);
        [red, green, blue, byte(ball.cloud_cover(own))]
    };
    (0..texels).flat_map(texel).collect()
}

/// The largest level of a side with `texels` texels along each edge, and the smaller ones.
fn with_smaller(level: Vec<u8>, texels: u32) -> Levels {
    let (mut levels, mut width) = (vec![level], texels as usize);
    while width > 1 {
        let smaller = halved(&levels[levels.len() - 1], width);
        levels.push(smaller);
        width /= 2;
    }
    levels
}

/// A picture with half as many texels along each edge.
fn halved(level: &[u8], width: usize) -> Vec<u8> {
    let half = width / 2;
    let mut smaller = Vec::with_capacity(half * half * 4);
    for (y, x) in (0..half).flat_map(|y| (0..half).map(move |x| (y, x))) {
        for part in 0..4 {
            let at = |down: usize, across: usize| {
                u16::from(level[((y * 2 + down) * width + x * 2 + across) * 4 + part])
            };
            smaller.push(((at(0, 0) + at(0, 1) + at(1, 0) + at(1, 1) + 2) / 4) as u8);
        }
    }
    smaller
}

/// The cube with the sides `faces`.
fn cube(faces: Vec<Levels>, side: u32) -> TextureIr {
    TextureIr {
        width: side,
        height: side,
        encoding: Encoding::Rgba8,
        mips: Vec::new(),
        cube: true,
        frames: 1,
        facts: TextureFacts {
            clamp: true,
            ..TextureFacts::default()
        },
        faces,
        frame_mips: Vec::new(),
    }
}

impl Surfaces {
    /// The texture of the planet `id`, which is seen `half` wide. A planet that is new here gets one
    /// texel for each side.
    pub fn of(&mut self, id: InternId, ball: &Ball, images: &mut Assets<Image>) -> Handle<Image> {
        let make = || {
            let faces = (0..6).map(|side| paint(ball, side, 1)).collect();
            Surface {
                side: 1,
                image: images.add(kjk_game::scene::upload(&cube(faces, 1))),
            }
        };
        self.known.entry(id).or_insert_with(make).image.clone()
    }

    /// Takes a texture that is ready, and has the next one painted. `planets` are those that are in
    /// the sky, each with half of its width as a tangent.
    pub fn work(&mut self, planets: &[(InternId, &Ball, f32)], images: &mut Assets<Image>) {
        if let Some(job) = &mut self.job {
            while let Some(task) = job.faces.first_mut() {
                let Some(levels) = block_on(poll_once(task)) else {
                    return;
                };
                job.done.push(levels);
                drop(job.faces.remove(0));
            }
        }
        if let Some(job) = self.job.take()
            && let Some(surface) = self.known.get_mut(&job.of)
        {
            let picture = kjk_game::scene::upload(&cube(job.done, job.side));
            *surface = Surface {
                side: job.side,
                image: images.add(picture),
            };
        }
        let seen: BTreeSet<InternId> = planets.iter().map(|(id, ..)| *id).collect();
        self.known.retain(|id, _| seen.contains(id));
        let has = |id: &InternId| self.known.get(id).map_or(0, |surface| surface.side);
        // The planet whose texels are the largest on the screen comes first.
        let coarse = |(id, _, half): &&(InternId, &Ball, f32)| half / has(id).max(1) as f32;
        let next = (planets.iter())
            .filter(|(id, _, half)| wanted(*half) > has(id))
            .max_by(|one, other| coarse(one).total_cmp(&coarse(other)));
        let Some((id, ball, half)) = next else {
            return;
        };
        let side = wanted(*half);
        let ball = Arc::new(Ball::clone(ball));
        let face = |face: usize| {
            let ball = Arc::clone(&ball);
            AsyncComputeTaskPool::get().spawn(paint_beside(ball, face, side))
        };
        self.job = Some(Job {
            of: *id,
            side,
            faces: (0..6).map(face).collect(),
            done: Vec::new(),
        });
    }
}
