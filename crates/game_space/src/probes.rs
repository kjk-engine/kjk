//! Checks of what is drawn in the sky of open space. They need no graphics card and no game data.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use bevy::math::{DQuat, DVec3, Quat, Vec3};
use bevy::tasks::{TaskPoolBuilder, block_on};
use kjk_game::hud_api::{DrawnCraft, DrawnCrafts};
use kjk_game::space_bodies::{Far, MODELS_M, Shown};
use kjk_game::space_sky::{Ball, Look, Point};
use sim::probe::{Checks, check};
use sim::{InternId, SimId};

use crate::sky::{self, Shape};
use crate::surfaces;

/// A planet with land, clouds and air.
fn planet() -> Ball {
    Ball {
        way: Vec3::X,
        away: 6.0,
        to_sun: Vec3::Z,
        turned: DQuat::IDENTITY,
        clouds: 0.0,
        seed: 4_711,
        color: Vec3::new(0.10, 0.25, 0.60),
        second_color: Vec3::new(0.55, 0.45, 0.20),
        air_color: Vec3::new(0.45, 0.65, 1.0),
        air: 0.02,
        giant: false,
        ring: None,
    }
}

/// Where a graphics card reads a cube texture in the direction `way`. This is the side and the
/// place on it from 0 to 1, as the rules of the graphics interfaces say it.
fn read_at(way: Vec3) -> (usize, f32, f32) {
    let far = way.abs();
    let (side, across, down, long) = if far.x >= far.y && far.x >= far.z {
        match way.x > 0.0 {
            true => (0, -way.z, -way.y, far.x),
            false => (1, way.z, -way.y, far.x),
        }
    } else if far.y >= far.z {
        match way.y > 0.0 {
            true => (2, way.x, way.z, far.y),
            false => (3, way.x, -way.z, far.y),
        }
    } else {
        match way.z > 0.0 {
            true => (4, way.x, -way.y, far.z),
            false => (5, -way.x, -way.y, far.z),
        }
    };
    (side, (across / long + 1.0) / 2.0, (down / long + 1.0) / 2.0)
}

/// Directions that are spread evenly over all sides.
fn directions(count: u32) -> impl Iterator<Item = Vec3> {
    (0..count).map(move |nth| {
        let up = 1.0 - 2.0 * (nth as f32 + 0.5) / count as f32;
        let around = nth as f32 * 2.399_963;
        let flat = (1.0 - up * up).sqrt();
        Vec3::new(flat * around.cos(), flat * around.sin(), up)
    })
}

/// The texture has the ground and the clouds of the planet in every direction.
fn textures() -> Result<String, String> {
    const SIDE: u32 = 128;
    let ball = planet();
    let faces: Vec<_> = (0..6)
        .map(|side| surfaces::paint(&ball, side, SIDE))
        .collect();
    let levels = faces.iter().map(Vec::len).collect::<Vec<_>>();
    let (mut sum, mut worst, mut clouds) = (0.0_f32, 0.0_f32, 0);
    let count = 4_000;
    for way in directions(count) {
        let (side, across, down) = read_at(way);
        let place = |share: f32| ((share * SIDE as f32) as u32).min(SIDE - 1);
        let first = ((place(down) * SIDE + place(across)) * 4) as usize;
        let read = |part: usize| f32::from(faces[side][0][first + part]) / 255.0;
        let ground = Vec3::new(read(0), read(1), read(2));
        let cover = ball.cloud_cover(way);
        clouds += usize::from(cover > 0.4);
        let off = (ground - ball.land(way)).abs().max_element();
        let off = off.max((read(3) - cover).abs());
        (sum, worst) = (sum + off, worst.max(off));
    }
    let mean = sum / count as f32;
    check(
        mean < 0.02 && clouds > 100 && levels == vec![8; 6],
        format!(
            "in {count} directions the texture is {mean:.4} off on average and {worst:.3} at \
             most, {clouds} of them have clouds, and the sides have {levels:?} levels"
        ),
    )
}

/// A planet that is seen large is painted by the same threads that read the models of the ships.
/// Other work that comes later does not wait until the painting is done.
fn painting_waits() -> Result<String, String> {
    const SIDE: u32 = 512;
    let pool = TaskPoolBuilder::new().num_threads(1).build();
    let ball = Arc::new(planet());
    let done = Arc::new(AtomicBool::new(false));
    let begun = Instant::now();
    let painted = pool.spawn({
        let (ball, done) = (Arc::clone(&ball), Arc::clone(&done));
        async move {
            let levels = surfaces::paint_beside(ball, 0, SIDE).await;
            done.store(true, Ordering::Relaxed);
            levels
        }
    });
    let was_done = block_on(pool.spawn(async move { done.load(Ordering::Relaxed) }));
    let waited = begun.elapsed();
    let painted = block_on(painted);
    let whole = begun.elapsed();
    let is_same = painted == surfaces::paint(&ball, 0, SIDE);
    check(
        !was_done && is_same,
        format!(
            "other work waited {} ms for the only thread, and one side of a planet with {SIDE} \
             texels along each edge was painted after {} ms. It is the same as without other work: \
             {is_same}",
            waited.as_millis(),
            whole.as_millis()
        ),
    )
}

/// The camera draws the bodies from far to near and the far ships at last, wherever they are in
/// its view.
fn order() -> Result<String, String> {
    // The largest difference that two places in the sky can have when the camera sorts them.
    let across = Shape::Cube.place(Vec3::ZERO, Vec3::X).scale.x * 2.0;
    let places = std::iter::once(None).chain((0..20).map(Some));
    let biases: Vec<f32> = places.map(sky::bias).collect();
    let is_sorted = biases.windows(2).all(|two| two[1] + across < two[0]);
    check(
        is_sorted && biases[0] < -MODELS_M,
        format!(
            "far ships are drawn after the nearest body, and each of {} bodies after the next one",
            biases.len() - 1
        ),
    )
}

/// The square of a body faces the camera and is as wide as the body needs.
fn squares() -> Result<String, String> {
    let eye = Vec3::new(120.0, -40.0, 900.0);
    let half = 0.3;
    let mut worst = 0.0_f32;
    for way in directions(500) {
        let place = Shape::Square(half).place(eye, way);
        for corner in [Vec3::new(1.0, 1.0, 0.0), Vec3::new(-1.0, 1.0, 0.0)] {
            // Both corners at the ends of a diagonal are as far from the middle of the view.
            for corner in [corner, -corner] {
                let to = place.transform_point(corner) - eye;
                let along = to.dot(way);
                let aside = (to / along - way).length();
                worst = worst.max((aside - half * 2.0_f32.sqrt()).abs());
            }
        }
    }
    check(
        worst < 1e-3,
        format!("the corners of a square in 500 directions are at most {worst:.5} off"),
    )
}

/// A far ship is seen as large as at its real distance.
fn far_ships() -> Result<String, String> {
    let (near, far) = (Far::of(100.0, 17_000.0), Far::of(100.0, 27_000.0));
    let tiny = Far::of(100.0, 50_000.0);
    let is_same = |far: Far, distance: f32| match far {
        // The ship and its distance shrink by the same factor.
        Far::Model(share) => distance * share <= MODELS_M * 1.001 && share <= 1.0,
        Far::Tiny => false,
    };
    check(
        near == Far::Model(1.0) && is_same(far, 27_000.0) && tiny == Far::Tiny,
        format!("a ship of 100 m is {near:?} at 17 km, {far:?} at 27 km and {tiny:?} at 50 km"),
    )
}

/// A station whose ship is in the cell is not a point of light too.
fn stations() -> Result<String, String> {
    let class = InternId::of("probe/station");
    let station = |name: &str| Shown {
        id: InternId::of(name),
        look: Look::Station {
            vehicle: class,
            point: Point {
                way: Vec3::X,
                wide: 0.002,
                light: Vec3::ONE,
            },
        },
    };
    let bodies = [station("near"), station("far")];
    let mut crafts = DrawnCrafts::default();
    let before = sky::without_ships(&bodies, &crafts).len();
    let craft = DrawnCraft {
        class,
        at: Vec3::ZERO,
        exact: DVec3::ZERO,
        rot: Quat::IDENTITY,
        vel: Vec3::ZERO,
        moving: Default::default(),
        aims: Vec::new(),
    };
    crafts.0.insert(SimId(1), craft);
    let left = sky::without_ships(&bodies, &crafts);
    let is_far = left.len() == 1 && left[0].id == InternId::of("far");
    check(
        before == 2 && is_far,
        format!(
            "{before} stations are points of light, and {} beside the ship of the nearest one",
            left.len()
        ),
    )
}

pub fn probes() -> Checks {
    vec![
        (
            "the texture of a planet has its ground everywhere",
            textures(),
        ),
        (
            "ships do not wait for the painting of a planet",
            painting_waits(),
        ),
        ("a nearer body is drawn in front of a farther one", order()),
        ("the square of a body faces the camera", squares()),
        (
            "a far ship is as large as at its real distance",
            far_ships(),
        ),
        ("a station with a ship is no point of light", stations()),
    ]
}
