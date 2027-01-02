//! The shape of a large ship or a station: many small boxes in a tree.
//!
//! [`BoxTree::bake`] makes the boxes from the triangles of a model, once, on the
//! computer of whoever makes the ship (`kjk bake collision`). The result is a
//! `*.kjkcol` file ([`BoxTree::write`], [`BoxTree::read`]). A game reads that file
//! and never needs the model for it, so a server without any pictures can run on
//! the same files. A box takes 12 bytes. A [`crate::Level`] of the same triangles
//! needs about twenty times as much, because it also answers for walking.
//!
//! The boxes are only the skin of the ship. Its hangars, its trenches and the
//! gaps between its decks stay open, and a small ship can fly into them. Nothing
//! is inside of the skin. A ship that moves fast does not jump through it,
//! because the tree is asked about the whole way of a sphere and not about its end.
//!
//! Everything here is in metres and along the axes of the ship. The caller turns
//! its places into them.

use crate::vector::{fmax, fmin};

/// The ending of the files.
pub const EXTENSION: &str = "kjkcol";
const MAGIC: &[u8; 4] = b"KJKC";
/// The version of the file. A file of another version is refused.
const FILE_VERSION: u32 = 1;
/// The bytes before the boxes.
const HEAD: usize = 4 + 4 + 4 + 12 + 12;
const BOX_BYTES: usize = 12;
/// The most boxes in a file. They take 12 MB.
pub const MOST_BOXES: usize = 1 << 20;
/// How many boxes, or groups of them, are in a group.
const GROUP: usize = 8;
/// The corners of a box are whole numbers from 0 to this one.
const FINEST: f64 = u16::MAX as f64;

type Point = [f64; 3];

/// A box by its corners in steps of the tree: the lowest one and the highest one.
type Packed = [u16; 6];

/// Many boxes, in groups of groups.
#[derive(Debug, Clone, PartialEq)]
pub struct BoxTree {
    least: [f32; 3],
    /// How long one step is along each axis, in metres.
    step: [f32; 3],
    boxes: Vec<Packed>,
    /// The boxes around every eight boxes, around every eight of those, and so
    /// on. The last list has one box.
    around: Vec<Vec<Packed>>,
}

/// Where a sphere on its way touches the tree.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Met {
    /// How much of the way it goes, from 0 to 1.
    pub fraction: f32,
    /// Which way the surface pushes the sphere. It has the length 1.
    pub normal: [f32; 3],
}

/// What a sphere does with one box.
#[derive(Debug, Clone, Copy)]
struct Hit {
    at: f64,
    normal: Point,
}

fn wide(point: [f32; 3]) -> Point {
    point.map(f64::from)
}

fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn least_of(a: f64, b: f64) -> f64 {
    if b < a { b } else { a }
}

fn most_of(a: f64, b: f64) -> f64 {
    if b > a { b } else { a }
}

/// From the nearest point of the box to `point`. It is zero inside of the box.
fn apart(least: Point, most: Point, point: Point) -> Point {
    std::array::from_fn(|axis| {
        if point[axis] < least[axis] {
            point[axis] - least[axis]
        } else if point[axis] > most[axis] {
            point[axis] - most[axis]
        } else {
            0.0
        }
    })
}

/// Where a ray enters a box that is `radius` larger on every side. The corners of
/// that box are not rounded, so this is never later than the sphere's own touch.
fn enters(least: Point, most: Point, from: Point, way: Point, radius: f64) -> Option<f64> {
    let (mut first, mut last) = (0.0_f64, 1.0_f64);
    for axis in 0..3 {
        let (low, high) = (least[axis] - radius, most[axis] + radius);
        if way[axis] == 0.0 {
            if from[axis] < low || from[axis] > high {
                return None;
            }
            continue;
        }
        let (a, b) = (
            (low - from[axis]) / way[axis],
            (high - from[axis]) / way[axis],
        );
        first = most_of(first, least_of(a, b));
        last = least_of(last, most_of(a, b));
    }
    (first <= last).then_some(first)
}

/// Where a point (`radius == 0`) starting outside a box enters it first.
fn meets_point(least: Point, most: Point, from: Point, way: Point) -> Option<Hit> {
    let (mut first, mut last) = (f64::NEG_INFINITY, 1.0_f64);
    let mut hit: Option<(usize, f64)> = None;
    for axis in 0..3 {
        if !from[axis].is_finite() || !way[axis].is_finite() {
            return None;
        }
        if way[axis] == 0.0 {
            if !(least[axis]..=most[axis]).contains(&from[axis]) {
                return None;
            }
            continue;
        }
        let (enter, exit, side) = if way[axis] > 0.0 {
            (
                (least[axis] - from[axis]) / way[axis],
                (most[axis] - from[axis]) / way[axis],
                -1.0,
            )
        } else {
            (
                (most[axis] - from[axis]) / way[axis],
                (least[axis] - from[axis]) / way[axis],
                1.0,
            )
        };
        if enter.is_nan() || exit.is_nan() || enter > exit {
            return None;
        }
        if enter > first {
            first = enter;
            hit = Some((axis, side));
        }
        last = least_of(last, exit);
    }
    let (axis, side) = hit?;
    if !(0.0..=last).contains(&first) {
        return None;
    }
    let mut normal = [0.0; 3];
    normal[axis] = side;
    Some(Hit {
        at: first + 0.0,
        normal,
    })
}

/// Where a sphere of `radius` on its way from `from` touches one box.
///
/// The square of the distance to a box is a quadratic function of the time
/// between two walls. So the way is cut at the walls, and each piece has one
/// equation.
///
/// A sphere that touches the box already is only kept from going in further.
fn meets(least: Point, most: Point, from: Point, way: Point, radius: f64) -> Option<Hit> {
    let reach = radius * radius;
    let begin = apart(least, most, from);
    let near = dot(begin, begin);
    if near <= reach {
        let normal = if near > 0.0 {
            begin.map(|part| part / near.sqrt())
        } else {
            way_out(least, most, from)
        };
        return (dot(way, normal) < 0.0).then_some(Hit { at: 0.0, normal });
    }
    if radius == 0.0 {
        return meets_point(least, most, from, way);
    }
    let mut cuts = [1.0_f64; 7];
    let mut count = 0;
    for axis in 0..3 {
        if way[axis] == 0.0 {
            continue;
        }
        for wall in [least[axis], most[axis]] {
            let at = (wall - from[axis]) / way[axis];
            if at > 0.0 && at < 1.0 {
                cuts[count] = at;
                count += 1;
            }
        }
    }
    cuts[..count].sort_unstable_by(f64::total_cmp);
    let mut begins = 0.0;
    for ends in cuts.into_iter().take(count + 1) {
        let middle = (begins + ends) * 0.5;
        let (mut a, mut b, mut c) = (0.0, 0.0, -reach);
        for axis in 0..3 {
            let at = from[axis] + way[axis] * middle;
            let wall = if at < least[axis] {
                least[axis]
            } else if at > most[axis] {
                most[axis]
            } else {
                continue;
            };
            let off = from[axis] - wall;
            a += way[axis] * way[axis];
            b += 2.0 * off * way[axis];
            c += off * off;
        }
        let touch = if (a * begins + b) * begins + c <= 0.0 {
            Some(begins)
        } else if a > 0.0 {
            let inside = b * b - 4.0 * a * c;
            (inside >= 0.0)
                .then(|| (-b - inside.sqrt()) / (2.0 * a))
                .filter(|at| (begins..=ends).contains(at))
        } else {
            None
        };
        if let Some(at) = touch {
            let place = std::array::from_fn(|axis| from[axis] + way[axis] * at);
            let out = apart(least, most, place);
            let long = dot(out, out).sqrt();
            let normal = if radius > 0.0 && long > 0.0 {
                out.map(|part| part / long)
            } else {
                side_met(least, most, place, way)
            };
            return Some(Hit { at, normal });
        }
        begins = ends;
    }
    None
}

/// The side of a box that a point without a size meets. `place` is on that side.
fn side_met(least: Point, most: Point, place: Point, way: Point) -> Point {
    let mut best = (f64::MAX, [0.0; 3]);
    for axis in 0..3 {
        let (wall, side) = if way[axis] > 0.0 {
            (least[axis], -1.0)
        } else if way[axis] < 0.0 {
            (most[axis], 1.0)
        } else {
            continue;
        };
        let away = (place[axis] - wall).abs();
        if away < best.0 {
            best = (away, [0.0; 3]);
            best.1[axis] = side;
        }
    }
    best.1
}

/// Where a sphere of `radius` on its way from `from` to `to` touches one box. The
/// middle of the box is 0, and `half` is half of its size. A sphere that touches
/// the box already is only kept from going in further.
pub fn meets_box(half: [f32; 3], from: [f32; 3], to: [f32; 3], radius: f32) -> Option<Met> {
    let (half, from, to) = (wide(half), wide(from), wide(to));
    let way = std::array::from_fn(|axis| to[axis] - from[axis]);
    let hit = meets(half.map(|part| -part), half, from, way, f64::from(radius))?;
    Some(Met {
        fraction: hit.at as f32,
        normal: hit.normal.map(|part| part as f32),
    })
}

/// The shortest way out of a box for a point inside of it.
fn way_out(least: Point, most: Point, point: Point) -> Point {
    let mut best = (f64::MAX, 0, 1.0);
    for axis in 0..3 {
        for (deep, side) in [
            (point[axis] - least[axis], -1.0),
            (most[axis] - point[axis], 1.0),
        ] {
            if deep < best.0 {
                best = (deep, axis, side);
            }
        }
    }
    let mut out = [0.0; 3];
    out[best.1] = best.2;
    out
}

/// The box around several boxes.
fn around(boxes: &[Packed]) -> Packed {
    let mut whole = [u16::MAX, u16::MAX, u16::MAX, 0, 0, 0];
    for one in boxes {
        for axis in 0..3 {
            whole[axis] = whole[axis].min(one[axis]);
            whole[axis + 3] = whole[axis + 3].max(one[axis + 3]);
        }
    }
    whole
}

impl BoxTree {
    fn of(least: [f32; 3], step: [f32; 3], boxes: Vec<Packed>) -> Self {
        let above = |below: &[Packed]| below.chunks(GROUP).map(around).collect::<Vec<_>>();
        let mut levels = vec![above(&boxes)];
        while let Some(below) = levels.last().filter(|below| below.len() > 1) {
            let next = above(below);
            levels.push(next);
        }
        Self {
            least,
            step,
            around: levels,
            boxes,
        }
    }

    /// How many boxes there are.
    pub fn len(&self) -> usize {
        self.boxes.len()
    }

    /// Whether there is no box. Neither a file nor a model gives such a tree.
    pub fn is_empty(&self) -> bool {
        self.boxes.is_empty()
    }

    fn corners(&self, packed: &Packed) -> (Point, Point) {
        let corner = |first: usize| {
            std::array::from_fn(|axis| {
                f64::from(self.least[axis])
                    + f64::from(self.step[axis]) * f64::from(packed[first + axis])
            })
        };
        (corner(0), corner(3))
    }

    /// The lowest and the highest corner of all boxes together.
    pub fn bounds(&self) -> ([f32; 3], [f32; 3]) {
        let root = self
            .around
            .last()
            .and_then(|top| top.first())
            .copied()
            .unwrap_or_else(|| around(&self.boxes));
        let (least, most) = self.corners(&root);
        (least.map(|part| part as f32), most.map(|part| part as f32))
    }

    /// The corners of every box, in the order of the file.
    pub fn boxes(&self) -> impl Iterator<Item = ([f32; 3], [f32; 3])> {
        self.boxes.iter().map(|packed| {
            let (least, most) = self.corners(packed);
            (least.map(|part| part as f32), most.map(|part| part as f32))
        })
    }

    /// Looks at the boxes in every group that `goes_in` lets through. `goes_in`
    /// is asked again for each box, right before `look` gets it.
    fn walk<S>(
        &self,
        state: &mut S,
        goes_in: impl Fn(&S, Point, Point) -> bool,
        mut look: impl FnMut(&mut S, Point, Point),
    ) {
        // A list has eight entries for each level at most, and a tree of the
        // most boxes has seven levels.
        let mut waiting: Vec<(usize, usize)> = Vec::with_capacity(GROUP * 8);
        waiting.push((self.around.len(), 0));
        while let Some((level, at)) = waiting.pop() {
            if level == 0 {
                let (least, most) = self.corners(&self.boxes[at]);
                if goes_in(state, least, most) {
                    look(state, least, most);
                }
                continue;
            }
            let (least, most) = self.corners(&self.around[level - 1][at]);
            if !goes_in(state, least, most) {
                continue;
            }
            let below = match level {
                1 => self.boxes.len(),
                _ => self.around[level - 2].len(),
            };
            let first = at * GROUP;
            // The first one of the group is looked at first.
            waiting.extend(
                (first..(first + GROUP).min(below))
                    .rev()
                    .map(|at| (level - 1, at)),
            );
        }
    }

    /// Where a sphere of `radius` on its way from `from` to `to` touches a box
    /// first. A sphere that touches one already is only kept from going in
    /// further.
    pub fn sweep(&self, from: [f32; 3], to: [f32; 3], radius: f32) -> Option<Met> {
        let (from, to, radius) = (wide(from), wide(to), f64::from(radius));
        let way: Point = std::array::from_fn(|axis| to[axis] - from[axis]);
        let mut first: Option<Hit> = None;
        self.walk(
            &mut first,
            |first, least, most| {
                enters(least, most, from, way, radius)
                    .is_some_and(|at| first.is_none_or(|first| at < first.at))
            },
            |first, least, most| {
                if let Some(hit) = meets(least, most, from, way, radius)
                    && first.is_none_or(|first| hit.at < first.at)
                {
                    *first = Some(hit);
                }
            },
        );
        first.map(|hit| Met {
            fraction: hit.at as f32,
            normal: hit.normal.map(|part| part as f32),
        })
    }

    /// Whether a box is less than `radius` away from `at`.
    pub fn touches(&self, at: [f32; 3], radius: f32) -> bool {
        let (at, radius) = (wide(at), f64::from(radius));
        let mut found = false;
        self.walk(
            &mut found,
            |found, least, most| {
                let out = apart(least, most, at);
                !found && dot(out, out) < radius * radius
            },
            |found, _, _| *found = true,
        );
        found
    }

    /// The file with this tree.
    pub fn write(&self) -> Vec<u8> {
        let mut file = Vec::with_capacity(HEAD + self.boxes.len() * BOX_BYTES);
        file.extend_from_slice(MAGIC);
        file.extend_from_slice(&FILE_VERSION.to_le_bytes());
        file.extend_from_slice(&(self.boxes.len() as u32).to_le_bytes());
        for number in self.least.iter().chain(&self.step) {
            file.extend_from_slice(&number.to_le_bytes());
        }
        for corner in self.boxes.iter().flatten() {
            file.extend_from_slice(&corner.to_le_bytes());
        }
        file
    }

    /// Reads a file and checks everything in it.
    pub fn read(file: &[u8]) -> Result<Self, String> {
        let head = file.get(..HEAD).filter(|head| &head[..4] == MAGIC);
        let head = head.ok_or("this is no file with baked collision (*.kjkcol)")?;
        let word = |at: usize| [head[at], head[at + 1], head[at + 2], head[at + 3]];
        let version = u32::from_le_bytes(word(4));
        if version != FILE_VERSION {
            return Err(format!(
                "the file has version {version}, and this program reads version {FILE_VERSION}. Bake it again with `kjk bake collision`"
            ));
        }
        let count = u32::from_le_bytes(word(8)) as usize;
        if count == 0 || count > MOST_BOXES {
            return Err(format!(
                "the file has {count} boxes. It can have 1 to {MOST_BOXES}"
            ));
        }
        let boxes = &file[HEAD..];
        if boxes.len() != count * BOX_BYTES {
            return Err(format!(
                "the file has {} bytes after its head, and its {count} boxes need {}",
                boxes.len(),
                count * BOX_BYTES
            ));
        }
        let least: [f32; 3] = std::array::from_fn(|axis| f32::from_le_bytes(word(12 + axis * 4)));
        let step: [f32; 3] = std::array::from_fn(|axis| f32::from_le_bytes(word(24 + axis * 4)));
        let is_wrong = |number: &f32| !number.is_finite() || number.abs() > FURTHEST;
        if least.iter().any(is_wrong) || step.iter().any(|step| is_wrong(step) || *step < 0.0) {
            return Err("the size of the file's boxes is wrong".into());
        }
        let boxes: Vec<Packed> = (boxes.as_chunks::<BOX_BYTES>().0.iter())
            .map(|one| {
                std::array::from_fn(|corner| {
                    u16::from_le_bytes([one[corner * 2], one[corner * 2 + 1]])
                })
            })
            .collect();
        if let Some(at) =
            (boxes.iter()).position(|one| (0..3).any(|axis| one[axis] > one[axis + 3]))
        {
            return Err(format!("box {at} of the file is turned inside out"));
        }
        Ok(Self::of(least, step, boxes))
    }
}

/// The furthest that a corner can be from the middle of the ship, in metres. A
/// cell of space is not larger.
const FURTHEST: f32 = 131_072.0;

// ---------------------------------------------------------------------------
// Baking.

/// A box before it is packed.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Loose {
    least: [f32; 3],
    most: [f32; 3],
}

impl Loose {
    fn of(corners: &[[f32; 3]; 3]) -> Self {
        let [a, b, c] = corners;
        Self {
            least: std::array::from_fn(|axis| fmin(fmin(a[axis], b[axis]), c[axis])),
            most: std::array::from_fn(|axis| fmax(fmax(a[axis], b[axis]), c[axis])),
        }
    }

    fn with(self, other: Self) -> Self {
        Self {
            least: std::array::from_fn(|axis| fmin(self.least[axis], other.least[axis])),
            most: std::array::from_fn(|axis| fmax(self.most[axis], other.most[axis])),
        }
    }

    fn holds(&self, other: &Self) -> bool {
        (0..3).all(|axis| {
            self.least[axis] <= other.least[axis] && self.most[axis] >= other.most[axis]
        })
    }

    fn middle(&self, axis: usize) -> f32 {
        self.least[axis] + self.most[axis]
    }

    /// The box that is exactly both together, when there is one. Both have the
    /// same two sides then, and they touch along the third one.
    fn joined(&self, other: &Self) -> Option<Self> {
        if self.holds(other) {
            return Some(*self);
        }
        if other.holds(self) {
            return Some(*other);
        }
        let differs = |axis: usize| {
            self.least[axis] != other.least[axis] || self.most[axis] != other.most[axis]
        };
        let mut along = (0..3).filter(|axis| differs(*axis));
        let axis = along.next().filter(|_| along.next().is_none())?;
        (self.least[axis] <= other.most[axis] && other.least[axis] <= self.most[axis])
            .then(|| self.with(*other))
    }

    /// A number for every order of boxes, so that the same model always gives
    /// the same file.
    fn order(&self) -> [u32; 6] {
        // Two floats compare like these numbers.
        let key = |number: f32| {
            let bits = number.to_bits();
            if bits >> 31 == 1 {
                !bits
            } else {
                bits | 1 << 31
            }
        };
        let [a, b, c] = self.least.map(key);
        let [d, e, f] = self.most.map(key);
        [a, b, c, d, e, f]
    }
}

impl BoxTree {
    /// Covers the triangles of a model with boxes. No place on a triangle is
    /// outside of all boxes, and no place in a box is further than `error` metres
    /// from the triangle that it is for.
    ///
    /// A flat side along the axes of the ship becomes one box. A slanted side
    /// becomes many small ones, so a small `error` makes a large file. More than
    /// `most` boxes are refused, and `most` is at most [`MOST_BOXES`].
    pub fn bake(triangles: &[[[f32; 3]; 3]], error: f32, most: usize) -> Result<Self, String> {
        let most = most.min(MOST_BOXES);
        if !(error > 0.0 && error.is_finite()) {
            return Err("the error has to be more than 0 metres".into());
        }
        let is_wrong = |number: &f32| !number.is_finite() || number.abs() > FURTHEST;
        if triangles.iter().flatten().flatten().any(is_wrong) {
            return Err(format!(
                "a corner of the model is further than {FURTHEST} m from its middle"
            ));
        }
        // A zero can be negative, and two such corners have to be the same.
        let triangles: Vec<[[f32; 3]; 3]> = (triangles.iter())
            .map(|corners| corners.map(|corner| corner.map(|part| part + 0.0)))
            .collect();
        let mut boxes = Vec::new();
        let mut rest = flat_sides(&triangles, &mut boxes);
        while let Some(corners) = rest.pop() {
            let whole = Loose::of(&corners);
            if !is_near(&corners, &whole, error)
                && let Some(parts) = halves(&corners)
            {
                rest.extend(parts);
            } else {
                boxes.push(whole);
            }
            if boxes.len().saturating_add(rest.len()) > most * 4 {
                return Err(too_many(error, most));
            }
        }
        join(&mut boxes);
        if boxes.is_empty() {
            return Err("the model has no triangles".into());
        }
        if boxes.len() > most {
            return Err(too_many(error, most));
        }
        arrange(&mut boxes);
        Ok(Self::packed(&boxes))
    }

    /// Packs the boxes into steps. A box only gets larger by that.
    fn packed(boxes: &[Loose]) -> Self {
        let whole = boxes[1..]
            .iter()
            .fold(boxes[0], |whole, one| whole.with(*one));
        let step: [f32; 3] = std::array::from_fn(|axis| {
            let long = f64::from(whole.most[axis]) - f64::from(whole.least[axis]);
            // A little longer, so that the highest corner is never one step short.
            (long / FINEST * (1.0 + 1e-6)) as f32
        });
        let pack = |axis: usize, corner: f32, up: bool| -> u16 {
            if step[axis] <= 0.0 {
                return 0;
            }
            let steps = (f64::from(corner) - f64::from(whole.least[axis])) / f64::from(step[axis]);
            let steps = if up { steps.ceil() } else { steps.floor() };
            steps.clamp(0.0, FINEST) as u16
        };
        let boxes = (boxes.iter())
            .map(|one| {
                let mut packed = [0; 6];
                for axis in 0..3 {
                    packed[axis] = pack(axis, one.least[axis], false);
                    packed[axis + 3] = pack(axis, one.most[axis], true);
                }
                packed
            })
            .collect();
        Self::of(whole.least, step, boxes)
    }
}

fn too_many(error: f32, most: usize) -> String {
    format!(
        "the model needs more than {most} boxes at an error of {error} m. Take a larger error, or a simpler model"
    )
}

/// Takes the pairs of triangles that are a rectangle along the axes together, and
/// returns the triangles that are left.
fn flat_sides(triangles: &[[[f32; 3]; 3]], boxes: &mut Vec<Loose>) -> Vec<[[f32; 3]; 3]> {
    let mut rest = Vec::with_capacity(triangles.len());
    // The box of each triangle that is half of a rectangle, the corner of the
    // rectangle that it does not have, and its number.
    let mut flat: Vec<(Loose, usize, usize)> = Vec::new();
    for (at, corners) in triangles.iter().enumerate() {
        let whole = Loose::of(corners);
        match missing(corners, &whole) {
            Some(corner) => flat.push((whole, corner, at)),
            None => rest.push(*corners),
        }
    }
    flat.sort_unstable_by_key(|(whole, corner, at)| (whole.order(), *corner, *at));
    for same in flat.chunk_by(|a, b| a.0 == b.0) {
        // Two halves fill the rectangle when their missing corners are opposite.
        let has = |corner: usize| same.iter().any(|(_, own, _)| *own == corner);
        if (has(0) && has(3)) || (has(1) && has(2)) {
            boxes.push(same[0].0);
        } else {
            rest.extend(same.iter().map(|(_, _, at)| triangles[*at]));
        }
    }
    rest
}

/// The corner of a flat box that a triangle does not have. A triangle that is not
/// half of its box has none. The number has one bit for each long side.
fn missing(corners: &[[f32; 3]; 3], whole: &Loose) -> Option<usize> {
    let mut long = (0..3).filter(|axis| whole.least[*axis] < whole.most[*axis]);
    let (one, two) = (long.next()?, long.next()?);
    if long.next().is_some() {
        return None;
    }
    let mut found = [false; 4];
    for corner in corners {
        let mut number = 0;
        for (bit, axis) in [one, two].into_iter().enumerate() {
            if corner[axis] == whole.most[axis] {
                number |= 1 << bit;
            } else if corner[axis] != whole.least[axis] {
                return None;
            }
        }
        found[number] = true;
    }
    let mut lost = (0..4).filter(|number| !found[*number]);
    lost.next().filter(|_| lost.next().is_none())
}

/// Whether every corner of the box is within `error` of the triangle.
fn is_near(corners: &[[f32; 3]; 3], whole: &Loose, error: f32) -> bool {
    let triangle = corners.map(wide);
    let error = f64::from(error);
    (0..8).all(|corner| {
        let at: Point = std::array::from_fn(|axis| {
            f64::from(match corner >> axis & 1 {
                0 => whole.least[axis],
                _ => whole.most[axis],
            })
        });
        from_triangle(&triangle, at) <= error * error
    })
}

/// The square of the distance from `at` to a triangle.
fn from_triangle([a, b, c]: &[Point; 3], at: Point) -> f64 {
    let sub = |p: &Point, q: &Point| -> Point { std::array::from_fn(|axis| p[axis] - q[axis]) };
    let to_side = |p: &Point, q: &Point| {
        let (along, off) = (sub(q, p), sub(&at, p));
        let long = dot(along, along);
        let share = if long > 0.0 {
            (dot(off, along) / long).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let off: Point = std::array::from_fn(|axis| off[axis] - along[axis] * share);
        dot(off, off)
    };
    let sides = [to_side(a, b), to_side(b, c), to_side(c, a)];
    let nearest = sides.into_iter().fold(f64::MAX, least_of);
    let (u, v, w) = (sub(b, a), sub(c, a), sub(&at, a));
    let (uu, uv, vv, wu, wv) = (dot(u, u), dot(u, v), dot(v, v), dot(w, u), dot(w, v));
    let whole = uu * vv - uv * uv;
    if whole <= 0.0 {
        return nearest;
    }
    let (s, t) = ((vv * wu - uv * wv) / whole, (uu * wv - uv * wu) / whole);
    if s < 0.0 || t < 0.0 || s + t > 1.0 {
        return nearest;
    }
    let off: Point = std::array::from_fn(|axis| w[axis] - u[axis] * s - v[axis] * t);
    dot(off, off)
}

/// The two halves of a triangle, cut in the middle of its longest side.
/// Returns `None` when the midpoint rounds back to either endpoint in `f32`.
fn halves(corners: &[[f32; 3]; 3]) -> Option<[[[f32; 3]; 3]; 2]> {
    let long = |from: usize, to: usize| {
        let way: Point = std::array::from_fn(|axis| {
            f64::from(corners[to][axis]) - f64::from(corners[from][axis])
        });
        dot(way, way)
    };
    let sides = [long(0, 1), long(1, 2), long(2, 0)];
    let first = (1..3).fold(
        0,
        |best, at| if sides[at] > sides[best] { at } else { best },
    );
    let (a, b, c) = (
        corners[first],
        corners[(first + 1) % 3],
        corners[(first + 2) % 3],
    );
    let middle: [f32; 3] =
        std::array::from_fn(|axis| ((f64::from(a[axis]) + f64::from(b[axis])) * 0.5) as f32 + 0.0);
    if middle == a || middle == b {
        return None;
    }
    Some([[a, middle, c], [middle, b, c]])
}

/// Puts boxes together that are exactly one box, until none are left.
fn join(boxes: &mut Vec<Loose>) {
    loop {
        let before = boxes.len();
        // Boxes that can be put together along an axis are side by side when they
        // are sorted by the other two axes first.
        for axis in 0..3 {
            let (one, two) = ((axis + 1) % 3, (axis + 2) % 3);
            boxes.sort_unstable_by_key(|own| {
                let key = own.order();
                [
                    key[one],
                    key[one + 3],
                    key[two],
                    key[two + 3],
                    key[axis],
                    key[axis + 3],
                ]
            });
            boxes.dedup_by(|next, kept| match kept.joined(next) {
                Some(both) => {
                    *kept = both;
                    true
                }
                None => false,
            });
        }
        if boxes.len() == before {
            return;
        }
    }
}

/// Brings the boxes into an order in which every group is close together.
fn arrange(boxes: &mut [Loose]) {
    if boxes.len() <= GROUP {
        return;
    }
    // How many boxes one group of the highest level has.
    let mut full = GROUP;
    while full * GROUP < boxes.len() {
        full *= GROUP;
    }
    let half = boxes.len().div_ceil(full) / 2 * full;
    let whole = boxes[1..]
        .iter()
        .fold(boxes[0], |whole, one| whole.with(*one));
    let long = |axis: usize| whole.most[axis] - whole.least[axis];
    let axis = (1..3).fold(0, |best, at| if long(at) > long(best) { at } else { best });
    boxes.select_nth_unstable_by(half, |a, b| {
        (a.middle(axis).total_cmp(&b.middle(axis))).then_with(|| a.order().cmp(&b.order()))
    });
    let (low, high) = boxes.split_at_mut(half);
    arrange(low);
    arrange(high);
}

#[cfg(feature = "probes")]
pub mod probes {
    use super::*;

    fn flat_wall(across: usize, at: f32, low: [f32; 2], high: [f32; 2]) -> [[[f32; 3]; 3]; 2] {
        let corner = |u: f32, v: f32| {
            let mut place = [0.0; 3];
            place[across] = at;
            place[(across + 1) % 3] = u;
            place[(across + 2) % 3] = v;
            place
        };
        let a = corner(low[0], low[1]);
        let b = corner(high[0], low[1]);
        let c = corner(high[0], high[1]);
        let d = corner(low[0], high[1]);
        [[a, b, c], [a, c, d]]
    }

    fn next_unit(state: &mut u64) -> f32 {
        *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mixed = (*state ^ (*state >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((mixed ^ (mixed >> 31)) >> 40) as f32 / (1_u64 << 24) as f32
    }

    pub fn zero_radius_sweep_hits_flat_faces_without_tunneling() {
        let wall_x = 0.39_f32;
        let wall = BoxTree::bake(&flat_wall(0, wall_x, [-5.0, -5.0], [5.0, 5.0]), 0.1, 64)
            .expect("flat wall bakes");
        assert_eq!(wall.len(), 1);

        // Exact reproducer where quadratic discriminant previously rounded negative.
        let from_x = -1.037_f32;
        let way_x = 3.713_f32;
        let to_x = from_x + way_x;
        let expected_t = ((f64::from(wall_x) - f64::from(from_x))
            / (f64::from(to_x) - f64::from(from_x))) as f32;
        let met = wall
            .sweep([from_x, 0.0, 0.0], [to_x, 0.0, 0.0], 0.0)
            .expect("zero-radius ray must hit flat X wall");
        assert_eq!(met.normal, [-1.0, 0.0, 0.0]);
        assert!(
            (met.fraction - expected_t).abs() < 1e-6,
            "got {}, expected {expected_t}",
            met.fraction
        );

        // Sweep 240 varied straight and angled rays across zero-thickness walls on all 3 axes.
        let mut rng = 0x1234_5678_9abc_def0_u64;
        for axis in 0..3 {
            let plane = match axis {
                0 => 0.39_f32,
                1 => -1.73_f32,
                _ => 2.17_f32,
            };
            let tree = BoxTree::bake(
                &flat_wall(axis, plane, [-10.0, -10.0], [10.0, 10.0]),
                0.1,
                64,
            )
            .expect("axis flat wall bakes");
            assert_eq!(tree.len(), 1);
            let u_axis = (axis + 1) % 3;
            let v_axis = (axis + 2) % 3;
            for nth in 0..80 {
                let sign = if nth % 2 == 0 { 1.0_f32 } else { -1.0_f32 };
                let before = 0.25 + next_unit(&mut rng) * 4.5;
                let after = 0.25 + next_unit(&mut rng) * 4.5;
                let mut from = [0.0_f32; 3];
                let mut to = [0.0_f32; 3];
                from[axis] = plane - sign * before;
                to[axis] = plane + sign * after;
                from[u_axis] = (next_unit(&mut rng) * 2.0 - 1.0) * 6.0;
                to[u_axis] = (next_unit(&mut rng) * 2.0 - 1.0) * 6.0;
                from[v_axis] = (next_unit(&mut rng) * 2.0 - 1.0) * 6.0;
                to[v_axis] = (next_unit(&mut rng) * 2.0 - 1.0) * 6.0;

                let met = tree.sweep(from, to, 0.0).unwrap_or_else(|| {
                    panic!("missed ray {nth} on axis {axis}: {from:?} -> {to:?}")
                });
                let want_t = ((f64::from(plane) - f64::from(from[axis]))
                    / (f64::from(to[axis]) - f64::from(from[axis])))
                    as f32;
                let mut want_normal = [0.0_f32; 3];
                want_normal[axis] = -sign;
                assert_eq!(met.normal, want_normal);
                assert!(
                    (met.fraction - want_t).abs() < 1e-5,
                    "axis {axis} ray {nth}: got {}, expected {want_t}",
                    met.fraction
                );
            }
        }
    }

    pub fn zero_radius_sweep_edge_cases() {
        let wall = BoxTree::bake(&flat_wall(0, 0.39, [-5.0, -5.0], [5.0, 5.0]), 0.1, 64)
            .expect("flat wall bakes");

        // Parallel ray lying on the slab plane entering from outside Y.
        let parallel_in = wall
            .sweep([0.39, -10.0, 0.0], [0.39, 10.0, 0.0], 0.0)
            .expect("parallel ray on slab plane should enter at Y = -5");
        assert_eq!(parallel_in.normal, [0.0, -1.0, 0.0]);
        assert!((parallel_in.fraction - 0.25).abs() < 1e-6);

        let parallel_rev = wall
            .sweep([0.39, 10.0, 0.0], [0.39, -10.0, 0.0], 0.0)
            .expect("reverse parallel ray on slab plane should enter at Y = 5");
        assert_eq!(parallel_rev.normal, [0.0, 1.0, 0.0]);
        assert!((parallel_rev.fraction - 0.25).abs() < 1e-6);

        // Parallel ray off the slab plane misses.
        assert!(
            wall.sweep([0.40, -10.0, 0.0], [0.40, 10.0, 0.0], 0.0)
                .is_none()
        );
        // Parallel ray on the slab plane stopping short misses.
        assert!(
            wall.sweep([0.39, -10.0, 0.0], [0.39, -6.0, 0.0], 0.0)
                .is_none()
        );
        // Parallel ray starting on the flat wall slides freely along it.
        assert!(
            wall.sweep([0.39, 0.0, 0.0], [0.39, 2.0, 0.0], 0.0)
                .is_none()
        );

        // Touching exactly at t = 1.
        let at_end = wall
            .sweep([-1.0, 0.0, 0.0], [0.39, 0.0, 0.0], 0.0)
            .expect("ray ending on flat wall should hit at t = 1");
        assert_eq!(at_end.normal, [-1.0, 0.0, 0.0]);
        assert!((at_end.fraction - 1.0).abs() < 1e-6);

        // Zero-length rays outside and on the wall.
        assert!(
            wall.sweep([-2.0, 0.0, 0.0], [-2.0, 0.0, 0.0], 0.0)
                .is_none()
        );
        assert!(
            wall.sweep([0.39, 0.0, 0.0], [0.39, 0.0, 0.0], 0.0)
                .is_none()
        );

        // Thick box via `meets_box`: starting on face and inside box, touching at t = 0 and t = 1.
        let half = [1.0, 1.0, 1.0];
        let into = meets_box(half, [-1.0, 0.0, 0.0], [1.0, 0.0, 0.0], 0.0)
            .expect("moving into box from -X face should hit at t = 0");
        assert_eq!(into.fraction, 0.0);
        assert_eq!(into.normal, [-1.0, 0.0, 0.0]);
        assert!(meets_box(half, [-1.0, 0.0, 0.0], [-2.0, 0.0, 0.0], 0.0).is_none());
        assert!(meets_box(half, [-1.0, 0.0, 0.0], [-1.0, 0.5, 0.0], 0.0).is_none());
        let deeper = meets_box(half, [0.5, 0.0, 0.0], [-0.5, 0.0, 0.0], 0.0)
            .expect("moving deeper inside box should hit at t = 0");
        assert_eq!(deeper.fraction, 0.0);
        assert_eq!(deeper.normal, [1.0, 0.0, 0.0]);
        assert!(meets_box(half, [0.5, 0.0, 0.0], [2.0, 0.0, 0.0], 0.0).is_none());
        assert!(meets_box(half, [0.5, 0.0, 0.0], [0.5, 0.0, 0.0], 0.0).is_none());
        let touch_end = meets_box(half, [3.0, 0.0, 0.0], [1.0, 0.0, 0.0], 0.0)
            .expect("ray ending on +X face should hit at t = 1");
        assert_eq!(touch_end.fraction, 1.0);
        assert_eq!(touch_end.normal, [1.0, 0.0, 0.0]);

        // Non-finite rays (±Inf moving away or toward, and NaN) must never produce phantom hits.
        assert!(meets_box(half, [2.0, 0.0, 0.0], [f32::INFINITY, 0.0, 0.0], 0.0).is_none());
        assert!(meets_box(half, [-2.0, 0.0, 0.0], [f32::NEG_INFINITY, 0.0, 0.0], 0.0).is_none());
        assert!(meets_box(half, [-2.0, 0.0, 0.0], [f32::INFINITY, 0.0, 0.0], 0.0).is_none());
        assert!(meets_box(half, [2.0, 0.0, 0.0], [f32::NEG_INFINITY, 0.0, 0.0], 0.0).is_none());
        assert!(meets_box(half, [f32::INFINITY, 0.0, 0.0], [0.0, 0.0, 0.0], 0.0).is_none());
        assert!(meets_box(half, [2.0, 0.0, 0.0], [f32::NAN, 0.0, 0.0], 0.0).is_none());
        assert!(meets_box(half, [f32::NAN, 0.0, 0.0], [0.0, 0.0, 0.0], 0.0).is_none());
        assert!(
            wall.sweep([2.0, 0.0, 0.0], [f32::INFINITY, 0.0, 0.0], 0.0)
                .is_none()
        );
        assert!(
            wall.sweep([-2.0, 0.0, 0.0], [f32::NEG_INFINITY, 0.0, 0.0], 0.0)
                .is_none()
        );
        assert!(
            wall.sweep([-2.0, 0.0, 0.0], [f32::NAN, 0.0, 0.0], 0.0)
                .is_none()
        );

        // Interior ray with subnormal perpendicular `way` (`enter = -Inf, exit = +Inf`) still hits.
        let subnormal = meets_point(
            [-1.0, -1.0, -1.0],
            [1.0, 1.0, 1.0],
            [-2.0, 0.0, 0.0],
            [4.0, 1e-320, 0.0],
        )
        .expect("interior ray with subnormal perpendicular way should hit");
        assert!((subnormal.at - 0.25).abs() < 1e-12);
        assert_eq!(subnormal.normal, [-1.0, 0.0, 0.0]);
    }

    pub fn bake_terminates_at_large_coords_with_tiny_error() {
        // At 100_000.0, 1 f32 ULP is 0.0078125 m, far larger than error = 1e-6.
        let base = 100_000.0_f32;
        let small = [[
            [base, base, base],
            [base + 0.1, base + 0.1, base],
            [base, base + 0.1, base + 0.1],
        ]];
        let tree = BoxTree::bake(&small, 1e-6, 4_096)
            .expect("small slanted triangle at large coords should terminate cleanly");
        assert!(!tree.is_empty());
        for corner in small[0] {
            assert!(tree.touches(corner, 1e-3));
        }

        // Larger slanted triangle with tiny error and tight box budget errors out without OOM.
        let large = [[
            [base, base, base],
            [base + 50.0, base + 50.0, base],
            [base, base + 50.0, base + 50.0],
        ]];
        assert!(BoxTree::bake(&large, 1e-6, 64).is_err());
    }

    pub fn bounds_matches_all_boxes() {
        let slanted = [[[0.0, 0.0, 0.0], [10.0, 8.0, 2.0], [2.0, 10.0, 6.0]]];
        let tree = BoxTree::bake(&slanted, 0.5, MOST_BOXES).expect("slanted triangle bakes");
        assert!(tree.len() > GROUP * GROUP);
        assert!(tree.around.len() >= 3);

        let mut low = [f32::INFINITY; 3];
        let mut high = [f32::NEG_INFINITY; 3];
        for (least, most) in tree.boxes() {
            for axis in 0..3 {
                low[axis] = fmin(low[axis], least[axis]);
                high[axis] = fmax(high[axis], most[axis]);
            }
        }
        assert_eq!(tree.bounds(), (low, high));

        let single = BoxTree::bake(&flat_wall(2, -3.5, [-2.0, -4.0], [6.0, 8.0]), 0.1, 16)
            .expect("single wall bakes");
        assert_eq!(single.len(), 1);
        assert_eq!(single.bounds(), single.boxes().next().expect("one box"));
    }
}
