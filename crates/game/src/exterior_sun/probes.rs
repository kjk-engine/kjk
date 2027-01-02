//! Checks of the sunlight in the rooms of ships.

use std::f32::consts::TAU;

use super::*;

/// How many ways to the star are looked at for each ship.
const WAYS: usize = 26;

/// The points on the floor of a room are so many metres apart.
const STEP_M: f32 = 0.6;

/// How much of the star `at` gets, as the shader works it out (`odyssey_exterior_sun.wesl`).
fn share(sun: &ExteriorSun, at: Vec3) -> f32 {
    let (way, source) = (sun.way.truncate(), sun.way.w);
    let inverse = sun.inverse.truncate();
    let mut lit = 0.0_f32;
    for window in &sun.windows[..sun.counts.x as usize] {
        let far = window.plane.w - window.plane.truncate().dot(at);
        if far <= 0.0 || far > window.middle.w {
            continue;
        }
        let off = (at + way * far - window.middle.truncate()).abs() - window.half_size.truncate();
        let off = off.max_element();
        let mut share = (0.5 - off / (2.0 * far.max(0.05) * source)).clamp(0.0, 1.0);
        let (first, count) = (window.list.x as usize, window.list.y as usize);
        for one in &sun.boxes[first..first + count] {
            share *= 1.0 - hidden(at, way, inverse, source, one);
        }
        lit = lit.max(share);
    }
    lit
}

/// How much of the star the box `one` hides from `at`.
fn hidden(at: Vec3, way: Vec3, inverse: Vec3, source: f32, one: &SunBox) -> f32 {
    let (start, half) = (at - one.middle.truncate(), one.half_size.truncate());
    if (start.abs() - half).max_element() < -0.002 {
        return 0.0;
    }
    let (a, c) = ((-half - start) * inverse, (half - start) * inverse);
    let (enter, leave) = (a.min(c).max_element(), a.max(c).min_element());
    if enter.max(leave) <= 0.01 {
        return 0.0;
    }
    if enter < leave {
        return 1.0;
    }
    let (first, last) = (leave.clamp(0.01, 1000.0), enter.clamp(0.01, 1000.0));
    let lit = [0.0, 0.5, 1.0].into_iter().fold(1.0_f32, |lit, part| {
        let t = first + (last - first) * part;
        let clear = ((start + way * t).abs() - half).max(Vec3::ZERO).length();
        lit.min(clear / (2.0 * t * source))
    });
    let lit = lit.clamp(0.0, 1.0);
    1.0 - lit * lit * (3.0 - 2.0 * lit)
}

/// Whether the middle of the star is seen from `at`. Every window and every box of the ship is
/// looked at.
fn sees(inside: &Inside, at: Vec3, way: Vec3) -> bool {
    let inverse = way.recip();
    let meets = |from: [f32; 3], to: [f32; 3]| {
        let (from, to) = (Vec3::from_array(from), Vec3::from_array(to));
        let is_in = at.cmpgt(from + 0.002).all() && at.cmplt(to - 0.002).all();
        let (a, c) = ((from - at) * inverse, (to - at) * inverse);
        let (enter, leave) = (a.min(c).max_element(), a.max(c).min_element());
        !is_in && enter < leave && leave > 0.01
    };
    let pieces = (inside.furniture.iter()).flat_map(|piece| &piece.solids);
    inside.windows.iter().any(|one| meets(one.from, one.to))
        && !inside.walls.iter().any(|one| meets(one.from, one.to))
        && !pieces.into_iter().any(|one| meets(one.from, one.to))
}

/// Ways to all sides, a little off the axes of the ship.
fn ways() -> impl Iterator<Item = Vec3> {
    (0..WAYS).map(|nth| {
        let high = 1.0 - 2.0 * (nth as f32 + 0.5) / WAYS as f32;
        let (sin, cos) = (nth as f32 * TAU * 0.381_966 + 0.1).sin_cos();
        let wide = (1.0 - high * high).sqrt();
        Vec3::new(wide * cos, wide * sin, high)
    })
}

/// The points on the floor and at the height of the eyes in every room.
fn points(inside: &Inside) -> Vec<Vec3> {
    let mut points = Vec::new();
    for air in &inside.air {
        let (from, to) = (Vec3::from_array(air.from), Vec3::from_array(air.to));
        let mut x = from.x + 0.05;
        while x < to.x {
            let mut y = from.y + 0.05;
            while y < to.y {
                points.push(Vec3::new(x, y, from.z));
                points.push(Vec3::new(x, y, (from.z + 1.6).min(to.z)));
                y += STEP_M;
            }
            x += STEP_M;
        }
    }
    points
}

/// The shader finds the same light with its short lists as a look at every wall of the ship does.
/// No point gets light through a wall. At the edges of a shadow, a few points are darker than they
/// should be.
fn through_windows() -> Result<String, String> {
    let drive = vehicle_fixtures::Drive::flying()?;
    let mut lines = Vec::new();
    let mut is_right = true;
    for vehicle in drive.catalog().vehicles() {
        let Some(inside) = &vehicle.inside else {
            continue;
        };
        let points = points(inside);
        let (mut lit, mut leaks, mut lost, mut most) = (0, 0, 0, 0);
        let mut sides = 0;
        for way in ways() {
            let sun = shining(inside, way);
            let way = sun.way.truncate();
            let used: u32 = (sun.windows.iter()).map(|window| window.list.y).sum();
            most = most.max(used);
            let mut has_light = false;
            for at in &points {
                let (share, sees) = (share(&sun, *at), sees(inside, *at, way));
                lit += usize::from(sees);
                has_light |= sees;
                leaks += usize::from(!sees && share > 0.95);
                lost += usize::from(sees && share < 0.05);
            }
            sides += usize::from(has_light);
        }
        let looks = points.len() * WAYS;
        is_right &= leaks == 0 && lost * 20 <= lit && sides >= 10 && most < BOXES as u32;
        lines.push(format!(
            "{} gets light from {sides} of {WAYS} sides at {lit} of {looks} points, with at most {most} boxes in the lists. {lost} points of them are dark in the shader, and {leaks} others are lit",
            vehicle.name
        ));
    }
    sim::probe::check(is_right && lines.len() == 4, lines.join(". "))
}

/// A room with a window of 1 m in its front wall, over a floor at -1 m. The window is 1.5 m above
/// the floor. `crate_at` is the middle of a box of 0.4 m on the floor.
fn room(crate_at: Option<[f32; 2]>) -> Inside {
    let slab = |from: [f32; 3], to: [f32; 3]| vehicle_api::records::RoomBox {
        from,
        to,
        color: None,
    };
    let mut walls = vec![
        slab([2.0, -3.0, -1.0], [2.2, 3.0, 0.0]),
        slab([2.0, -3.0, 1.0], [2.2, 3.0, 2.0]),
        slab([2.0, -3.0, 0.0], [2.2, -0.5, 1.0]),
        slab([2.0, 0.5, 0.0], [2.2, 3.0, 1.0]),
    ];
    walls.extend(crate_at.map(|[x, y]| slab([x - 0.2, y - 0.2, -1.0], [x + 0.2, y + 0.2, -0.6])));
    Inside {
        walls,
        windows: vec![slab([2.09, -0.5, 0.0], [2.11, 0.5, 1.0])],
        ..Inside::default()
    }
}

/// While the ship turns, the patch of light moves over the floor as the star goes round. A box in
/// the light throws a shadow behind it.
fn moves() -> Result<String, String> {
    let floor = || (0..60).flat_map(|x| (0..80).map(move |y| (x as f32, y as f32)));
    let points: Vec<Vec3> = floor()
        .map(|(x, y)| Vec3::new(x * 0.05 - 1.0, y * 0.05 - 2.0, -1.0))
        .collect();
    let mut lines = Vec::new();
    let mut is_right = true;
    for degrees in [-30.0_f32, -15.0, 0.0, 15.0, 30.0] {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let way = Vec3::new(cos, sin, 1.0);
        let sun = shining(&room(None), way);
        let (sum, lit) = points.iter().fold((Vec3::ZERO, 0.0), |(sum, lit), at| {
            let share = share(&sun, *at);
            (sum + *at * share, lit + share)
        });
        // The thickness of the wall takes a little of the light away at the edges.
        let (middle, awaited) = (sum / lit, Vec3::new(2.1, 0.0, 0.5) - way * 1.5);
        let away = middle.truncate().distance(awaited.truncate());
        is_right &= lit > 100.0 && away < 0.2;
        lines.push(format!(
            "at {degrees} degrees its middle is at {:.2}, {:.2} m",
            middle.x, middle.y
        ));
    }
    let ahead = shining(&room(Some([0.9, 0.0])), Vec3::new(1.0, 0.0, 1.0));
    let [behind, beside] = [Vec3::new(0.55, 0.0, -1.0), Vec3::new(0.55, 0.35, -1.0)];
    let shades = [behind, beside].map(|at| share(&ahead, at));
    is_right &= shades[0] < 0.05 && shades[1] > 0.95;
    lines.push(format!(
        "behind a box {:.2} of the light is left, and beside it {:.2}",
        shades[0], shades[1]
    ));
    let back = shining(&room(None), Vec3::new(-1.0, 0.0, 1.0));
    let most = (points.iter()).fold(0.0_f32, |most, at| most.max(share(&back, *at)));
    is_right &= most == 0.0;
    sim::probe::check(is_right, lines.join(". "))
}

pub fn probes() -> sim::probe::Checks {
    vec![
        ("the star shines through the windows", through_windows()),
        ("the light moves as the ship turns", moves()),
    ]
}
