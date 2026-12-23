//! Checks of baked collision (`*.kjkcol`): the shape of a large ship or a station as
//! a tree of boxes. A ship flies into the hangar of a station, and shots go in too.

use std::sync::Arc;
use std::time::Instant;

use collision::{BoxTree, BoxWorld};
use record::{ContentFiles, ContentRecords, parse_record_toml};
use sim::Command;
use sim::probe::{Checks, check};

use crate::guns::{Fight, WHOLE};
use crate::{COURIER, Drive, checked, length};

type Point = [f32; 3];
type Triangle = [Point; 3];

/// A station with a hangar. Its hull boxes have no hangar, as those of a station
/// without a baked shape.
const DOCKYARD: &str = r#"
schema = 1

[[records]]
record = "probe.dockyard:vehicle/dockyard"
[records.fields]
name = "Dockyard"
mass_kg = 9000000
hull = [{ at = [0.0, 0.0, 0.0], half = [60.0, 30.0, 20.0] }]
hull_points = 60000
"#;

/// The line that gives the station its baked shape.
const SHAPED: &str = "collision = [\"probe.dockyard:collision/dockyard\"]\n";
const YARD: &str = "probe.dockyard:vehicle/dockyard";

/// Half of the station's size in metres.
const HALF: Point = [60.0, 30.0, 20.0];
/// Half of the opening of its hangar, from side to side and from the floor to the
/// ceiling. The opening is in the wall towards the ships.
const OPENING: [f32; 2] = [20.0, 10.0];
/// The back wall of the hangar, in metres from the middle of the station.
const BACK: f32 = 30.0;

/// How far the front of the station is from the ship's middle at the start.
const AWAY: f32 = 200.0;
/// How far the nose of the courier is from its middle.
const NOSE: f32 = 9.0;

/// Numbers that look random and are the same on each computer.
struct Numbers(u64);

impl Numbers {
    /// From 0 to 1.
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mixed = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((mixed ^ (mixed >> 31)) >> 40) as f32 / (1_u64 << 24) as f32
    }

    /// A place up to `far` metres from the middle along each axis.
    fn place(&mut self, far: f32) -> Point {
        std::array::from_fn(|_| (self.next() * 2.0 - 1.0) * far)
    }
}

/// Two triangles for the corners of a flat piece, one after the other around it.
fn plate(corners: [Point; 4]) -> [Triangle; 2] {
    let [a, b, c, d] = corners;
    [[a, b, c], [a, c, d]]
}

/// A rectangle across the axis `across` at the height `at`, from `low` to `high`
/// along the other two.
fn wall(across: usize, at: f32, low: [f32; 2], high: [f32; 2]) -> [Triangle; 2] {
    let corner = |u: f32, v: f32| {
        let mut place = [0.0; 3];
        place[across] = at;
        place[(across + 1) % 3] = u;
        place[(across + 2) % 3] = v;
        place
    };
    plate([
        corner(low[0], low[1]),
        corner(high[0], low[1]),
        corner(high[0], high[1]),
        corner(low[0], high[1]),
    ])
}

/// The station: its outside, the hangar, and a slanted roof over it.
fn dockyard() -> Vec<Triangle> {
    let [x, y, z] = HALF;
    let [side, up] = OPENING;
    let walls = [
        // The front with the opening in it.
        wall(0, -x, [-y, up], [y, z]),
        wall(0, -x, [-y, -z], [y, -up]),
        wall(0, -x, [-y, -up], [-side, up]),
        wall(0, -x, [side, -up], [y, up]),
        // The other sides.
        wall(0, x, [-y, -z], [y, z]),
        wall(1, -y, [-z, -x], [z, x]),
        wall(1, y, [-z, -x], [z, x]),
        wall(2, -z, [-x, -y], [x, y]),
        wall(2, z, [-x, -y], [x, y]),
        // The hangar.
        wall(0, BACK, [-side, -up], [side, up]),
        wall(1, -side, [-up, -x], [up, BACK]),
        wall(1, side, [-up, -x], [up, BACK]),
        wall(2, -up, [-x, -side], [BACK, side]),
        wall(2, up, [-x, -side], [BACK, side]),
        // The roof.
        plate([
            [-x, -y, z],
            [x, -y, z],
            [x, 0.0, z + 12.0],
            [-x, 0.0, z + 12.0],
        ]),
        plate([
            [-x, y, z],
            [x, y, z],
            [x, 0.0, z + 12.0],
            [-x, 0.0, z + 12.0],
        ]),
    ];
    walls.concat()
}

/// A long ship with a round hull of `rings` times `around` pieces.
fn battlecruiser(half: Point, rings: usize, around: usize) -> Vec<Triangle> {
    let corner = |ring: usize, nth: usize| -> Point {
        let along = ring as f32 / rings as f32 * 2.0 - 1.0;
        let wide = (1.0 - along * along).max(0.0).sqrt();
        let (sin, cos) =
            collision::trig::sin_cos_deg((nth % around) as f32 * 360.0 / around as f32);
        // The decks stand out a little.
        let deck = if ring % 4 < 2 { 1.0 } else { 0.97 };
        [
            half[0] * along,
            half[1] * wide * cos * deck,
            half[2] * wide * sin * deck,
        ]
    };
    let mut found = Vec::new();
    for ring in 0..rings {
        for nth in 0..around {
            found.extend(plate([
                corner(ring, nth),
                corner(ring + 1, nth),
                corner(ring + 1, nth + 1),
                corner(ring, nth + 1),
            ]));
        }
    }
    found
}

fn minus(a: Point, b: Point) -> Point {
    std::array::from_fn(|axis| a[axis] - b[axis])
}

fn plus(a: Point, b: Point, share: f32) -> Point {
    std::array::from_fn(|axis| a[axis] + b[axis] * share)
}

fn dot(a: Point, b: Point) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// How far `at` is from a box.
fn from_box(at: Point, (least, most): (Point, Point)) -> f32 {
    length(std::array::from_fn(|axis| {
        (least[axis] - at[axis]).max(at[axis] - most[axis]).max(0.0)
    }))
}

/// How far `at` is from a triangle, found by a search in the triangle. It is a
/// different way from the one that the baking uses.
fn from_triangle(at: Point, [a, b, c]: Triangle) -> f32 {
    let (ab, ac) = (minus(b, a), minus(c, a));
    let place = |u: f32, v: f32| plus(plus(a, ab, u), ac, v);
    let away = |u: f32, v: f32| length(minus(place(u, v), at));
    // The distance has one lowest place in the triangle, so the search along `u`
    // of the best `v` finds it.
    let best = |u: f32| -> f32 {
        let from = minus(at, plus(a, ab, u));
        let v = (dot(from, ac) / dot(ac, ac)).clamp(0.0, 1.0 - u);
        away(u, v)
    };
    let (mut low, mut high) = (0.0_f32, 1.0_f32);
    for _ in 0..40 {
        let (one, two) = (low + (high - low) / 3.0, high - (high - low) / 3.0);
        if best(one) < best(two) {
            high = two;
        } else {
            low = one;
        }
    }
    best((low + high) * 0.5)
}

/// Every place of the model is in a box, and no corner of a box is further from
/// the model than the error.
fn covers() -> Result<String, String> {
    const ERROR: f32 = 0.4;
    // The rounding to the steps of the file adds up to one step along each axis.
    const ROUNDING: f32 = 0.005;
    const PLACES: usize = 40;
    let model = dockyard();
    let tree = BoxTree::bake(&model, ERROR, usize::MAX)?;
    let mut numbers = Numbers(1);
    let mut open = 0;
    for [a, b, c] in &model {
        for _ in 0..PLACES {
            let (mut u, mut v) = (numbers.next(), numbers.next());
            if u + v > 1.0 {
                (u, v) = (1.0 - u, 1.0 - v);
            }
            let place = plus(plus(*a, minus(*b, *a), u), minus(*c, *a), v);
            open += usize::from(!tree.touches(place, 1e-4));
        }
    }
    let mut furthest = 0.0_f32;
    for (least, most) in tree.boxes() {
        for corner in 0..8 {
            let at = std::array::from_fn(|axis| {
                if corner >> axis & 1 == 0 {
                    least[axis]
                } else {
                    most[axis]
                }
            });
            let nearest = (model.iter())
                .map(|triangle| from_triangle(at, *triangle))
                .fold(f32::INFINITY, f32::min);
            furthest = furthest.max(nearest);
        }
    }
    check(
        open == 0 && furthest <= ERROR + ROUNDING && tree.len() > 100,
        format!(
            "{} boxes for {} triangles. {open} of {} places of the model are outside of all boxes, and the furthest corner of a box is {furthest:.3} m from the model with {ERROR} m allowed",
            tree.len(),
            model.len(),
            model.len() * PLACES,
        ),
    )
}

/// The way of a sphere ends where it first touches one of the boxes. All boxes are
/// looked at one by one for that.
fn exact() -> Result<String, String> {
    const WAYS: usize = 3_000;
    const NEAR: f32 = 2e-3;
    let tree = BoxTree::bake(&dockyard(), 0.6, usize::MAX)?;
    let boxes: Vec<(Point, Point)> = tree.boxes().collect();
    let away = |at: Point| {
        (boxes.iter())
            .map(|one| from_box(at, *one))
            .fold(f32::INFINITY, f32::min)
    };
    let mut numbers = Numbers(2);
    let (mut met, mut free, mut skipped) = (0, 0, 0);
    for nth in 0..WAYS {
        let from = numbers.place(90.0);
        // Long ways to a place in the station, and short ones to anywhere.
        let to = if nth % 2 == 0 {
            numbers.place(40.0)
        } else {
            plus(from, numbers.place(1.0), 6.0)
        };
        let radius = if nth % 5 == 0 {
            0.0
        } else {
            numbers.next() * 4.0
        };
        if away(from) <= radius {
            skipped += 1;
            continue;
        }
        let found = tree.sweep(from, to, radius);
        let way = minus(to, from);
        let last = found.map_or(1.0, |met| met.fraction);
        for step in 0..=60 {
            let at = plus(from, way, last * step as f32 / 60.0);
            if away(at) < radius - NEAR {
                return Err(format!(
                    "a sphere of {radius} m from {from:?} to {to:?} goes through a box"
                ));
            }
        }
        let Some(found) = found else {
            free += 1;
            continue;
        };
        let gap = away(plus(from, way, found.fraction)) - radius;
        let against = dot(found.normal, way);
        if gap > NEAR || against > 0.0 || (length(found.normal) - 1.0).abs() > 1e-3 {
            return Err(format!(
                "a sphere of {radius} m from {from:?} to {to:?} stops {gap} m before the boxes with the normal {:?}",
                found.normal
            ));
        }
        met += 1;
    }
    check(
        met > WAYS / 5 && free > WAYS / 20,
        format!(
            "{met} spheres stop at the first of {} boxes, {free} meet none, and {skipped} began in one",
            boxes.len()
        ),
    )
}

/// A sphere that already touches a box is free to go away from it.
fn lets_go() -> Result<String, String> {
    let tree = BoxTree::bake(&wall(0, 0.0, [-5.0, -5.0], [5.0, 5.0]), 0.1, usize::MAX)?;
    let at = [-0.5, 0.0, 0.0];
    let away = tree.sweep(at, [-3.0, 0.0, 0.0], 1.0);
    let along = tree.sweep(at, [-0.5, 3.0, 0.0], 1.0);
    let into = tree.sweep(at, [3.0, 0.0, 0.0], 1.0);
    check(
        away.is_none()
            && along.is_none()
            && into.is_some_and(|met| met.fraction == 0.0 && met.normal == [-1.0, 0.0, 0.0]),
        format!("away {away:?}, along {along:?}, into {into:?}"),
    )
}

/// A file is read as it was written, and a broken one is refused.
fn files() -> Result<String, String> {
    let tree = BoxTree::bake(&dockyard(), 1.0, usize::MAX)?;
    let file = tree.write();
    if BoxTree::read(&file)? != tree {
        return Err("the file gives another shape".into());
    }
    let short = (0..file.len()).filter(|end| BoxTree::read(&file[..*end]).is_ok());
    let short = short.count();
    // A byte of another value is refused or gives a shape that still answers.
    let mut numbers = Numbers(3);
    let mut refused = 0;
    for nth in 0..2_000 {
        let mut broken = file.clone();
        let at = if nth < 1_000 {
            nth % 36
        } else {
            (numbers.next() * (file.len() - 1) as f32) as usize
        };
        broken[at] = broken[at].wrapping_add(1 + (numbers.next() * 254.0) as u8);
        match BoxTree::read(&broken) {
            Ok(tree) => {
                tree.sweep([-300.0, 0.0, 0.0], [300.0, 1.0, 2.0], 1.0);
                tree.touches([0.0; 3], 5.0);
            }
            Err(_) => refused += 1,
        }
    }
    let flat = BoxTree::bake(&[[[0.0; 3]; 3]], 0.1, usize::MAX).map(|tree| tree.len());
    let wrong = [
        BoxTree::bake(&[], 0.1, usize::MAX).is_err(),
        BoxTree::bake(&dockyard(), 0.0, usize::MAX).is_err(),
        BoxTree::bake(&[[[f32::NAN; 3]; 3]], 0.1, usize::MAX).is_err(),
        BoxTree::bake(&dockyard(), 0.05, 1_000).is_err(),
    ];
    check(
        short == 0 && refused > 500 && wrong == [true; 4] && flat == Ok(1),
        format!(
            "{} bytes for {} boxes. {short} cut files are read, {refused} of 2000 changed ones are refused, and the wrong models are refused: {wrong:?}",
            file.len(),
            tree.len()
        ),
    )
}

/// The shape of a ship of 1,600 m is small enough for a server, and a ship that
/// flies along it takes little time.
fn large() -> Result<String, String> {
    const WAYS: usize = 20_000;
    let model = battlecruiser([800.0, 140.0, 90.0], 290, 300);
    let begun = Instant::now();
    let tree = BoxTree::bake(&model, 2.0, usize::MAX)?;
    let baked = begun.elapsed().as_secs_f32();
    let bytes = tree.write().len();
    let mut numbers = Numbers(4);
    let ways: Vec<(Point, Point)> = (0..WAYS)
        .map(|_| {
            let along = numbers.next() * 1_500.0 - 750.0;
            let from = [
                along,
                numbers.next() * 340.0 - 170.0,
                numbers.next() * 240.0 - 120.0,
            ];
            // The way of a ship in one tick, at 500 m/s.
            (from, plus(from, numbers.place(1.0), 4.0))
        })
        .collect();
    let begun = Instant::now();
    let met = (ways.iter())
        .filter(|(from, to)| tree.sweep(*from, *to, 3.0).is_some())
        .count();
    let each = begun.elapsed().as_secs_f64() * 1e6 / WAYS as f64;
    check(
        each < 20.0 && met > 0 && bytes < 4_000_000,
        format!(
            "{} triangles became {} boxes in {baked:.1} s. The file has {:.2} MB. A sphere takes {each:.2} µs, and {met} of {WAYS} meet the hull",
            model.len(),
            tree.len(),
            bytes as f64 / 1e6,
        ),
    )
}

/// The records of the station with its file. `shaped` says whether the record names
/// the file.
fn records(shaped: bool, file: Option<Vec<u8>>) -> Result<ContentRecords, String> {
    let text = if shaped {
        DOCKYARD.to_string() + SHAPED
    } else {
        DOCKYARD.to_string()
    };
    let own = parse_record_toml(&text, "dockyard.rec.toml")?;
    let name = "probe.dockyard:collision/dockyard".to_string();
    let files: ContentFiles = (file.into_iter())
        .map(|file| (name.clone(), file.into()))
        .collect();
    let records = vehicle_builtin::records()?.with(&[("probe.dockyard".to_string(), own)])?;
    Ok(records.with_files(files))
}

/// The player's ship in front of the station. `up` is how much higher the ship is
/// than the middle of the station.
fn before_yard(shaped: bool, up: f32) -> Result<(Fight, sim_core::SimId, Point), String> {
    let file = BoxTree::bake(&dockyard(), 0.2, usize::MAX)?.write();
    let catalog = checked(&records(shaped, Some(file))?)?;
    let drive = Drive::on_foot(BoxWorld::new(), catalog, true)?;
    let mut fight = Fight::with(drive, WHOLE)?;
    let at = [AWAY + HALF[0], 0.0, -up];
    let yard = fight.target(YARD, at, 0.0, [0.0; 3])?;
    let middle = plus(fight.middle()?, at, 1.0);
    Ok((fight, yard, middle))
}

/// Flies ahead for some seconds. Where the ship's nose is then along the station,
/// in metres from its middle.
fn flies_at(shaped: bool, up: f32) -> Result<f32, String> {
    let (mut fight, _, middle) = before_yard(shaped, up)?;
    let ahead = Command {
        forward: 127,
        ..Command::default()
    };
    let mut furthest = f32::NEG_INFINITY;
    for _ in 0..8 * crate::TICKS_A_SECOND {
        fight.drive.step(ahead, None);
        furthest = furthest.max(fight.middle()?[0] - middle[0] + NOSE);
    }
    Ok(furthest)
}

/// A ship flies through the opening and stops at the back wall of the hangar. Above
/// the opening it stops at the front wall, and so it does where the station has only
/// its boxes.
fn hangar() -> Result<String, String> {
    const NEAR: f32 = 0.5;
    let inside = flies_at(true, 0.0)?;
    let above = flies_at(true, 15.0)?;
    let boxes = flies_at(false, 0.0)?;
    let is_at = |nose: f32, wall: f32| (nose - wall).abs() < NEAR;
    check(
        is_at(inside, BACK) && is_at(above, -HALF[0]) && is_at(boxes, -HALF[0]),
        format!(
            "the nose came to {inside:.2} m in the hangar with its back wall at {BACK} m, to {above:.2} m above the opening and to {boxes:.2} m at a station of boxes, with the front wall at {} m",
            -HALF[0]
        ),
    )
}

/// Shots go through the opening and hit a ship in the hangar. A station of boxes
/// takes them all.
fn shots() -> Result<String, String> {
    let fired_at = |shaped: bool, along: f32| -> Result<(i32, i32), String> {
        let (mut fight, yard, middle) = before_yard(shaped, 0.0)?;
        let own = fight.middle()?;
        let at = plus(minus(middle, own), [along, 0.0, 0.0], 1.0);
        let parked = fight.target(COURIER, at, 0.0, [0.0; 3])?;
        let (whole, solid) = (fight.hull(parked)?, fight.hull(yard)?);
        fight.fire(crate::TICKS_A_SECOND)?;
        fight.wait(1.0);
        Ok((whole - fight.hull(parked)?, solid - fight.hull(yard)?))
    };
    let inside = fired_at(true, 0.0)?;
    let behind = fired_at(true, 100.0)?;
    let boxes = fired_at(false, 0.0)?;
    check(
        inside.0 > 0
            && inside.1 == 0
            && behind.0 == 0
            && behind.1 > 0
            && boxes.0 == 0
            && boxes.1 > 0,
        format!(
            "the ship and the station lost {inside:?} points with the ship in the hangar, {behind:?} with the ship behind the station and {boxes:?} at a station of boxes"
        ),
    )
}

/// A record whose file is missing or broken is refused, and the text names it.
fn refused() -> Result<String, String> {
    let missing = checked(&records(true, None)?).map(|_| ());
    let broken = checked(&records(true, Some(b"KJKC".to_vec()))?).map(|_| ());
    let name = "collision/dockyard";
    let named =
        |found: &Result<(), String>| (found.as_ref()).is_err_and(|says| says.contains(name));
    check(
        named(&missing) && named(&broken),
        format!("missing: {missing:?}; broken: {broken:?}"),
    )
}

/// Two bakings of the same model give the same file.
fn same_again() -> Result<String, String> {
    let bake = || BoxTree::bake(&dockyard(), 0.2, usize::MAX).map(|tree| Arc::new(tree.write()));
    let (one, two) = (bake()?, bake()?);
    check(one == two, format!("{} bytes each", one.len()))
}

/// The probe group `baked shapes`.
pub fn probes() -> Checks {
    vec![
        ("the boxes cover the model and stay near it", covers()),
        ("a sphere stops at the first box", exact()),
        ("a sphere that touches a box can leave it", lets_go()),
        (
            "a file with a shape survives and a broken one is refused",
            files(),
        ),
        ("the same model gives the same file", same_again()),
        ("the shape of a battlecruiser", large()),
        ("a ship flies into a hangar", hangar()),
        ("shots go into a hangar", shots()),
        ("a record names a file that is not there", refused()),
    ]
}
