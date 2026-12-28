//! The shape of the land beyond an area (`distance_file::Land`), worked out
//! while the area loads. All places are in game space.
//!
//! The land is one grid of rings around the area's middle. Its rings lie
//! farther apart the farther away they are. It starts under the area's own
//! ground, takes that ground's height where it ends, and turns into the shapes
//! of the file from there.
//!
//! The grid has about a million triangles and is not drawn. Its slopes and
//! colours go into a picture (`Picture`), which the shader reads. The mesh
//! keeps only the triangles that its outline on the screen needs, and none
//! where no player can look (`Rings::outlined`).

use bevy::math::{Vec2, Vec3};
use distance::area::Area;
use distance::ground::{EYE_M, Grid, Ground, JUMP_EYE_M, Kind};
use kjk_game::distance_file::{Distance, Land, Shape, ShapeKind, Shared};

use crate::country::{self, Lie, River, Sight, Wall};

/// The columns of the grid all the way round, and the pieces its triangles
/// are cut into, so that those behind the camera are not drawn.
const COLUMNS: usize = 1920;
const PIECES: usize = 16;
/// How much wider each ring is than the one inside it, by how far away it is.
const RINGS_GROW: [(f32, f32); 4] = [
    (450.0, 1.018),
    (1900.0, 1.011),
    (4200.0, 1.0055),
    (f32::MAX, 1.020),
];
/// The columns that the simplified strip goes on past a whole turn, so that no
/// gap opens where its ends meet.
const LAPPED: usize = 8;
/// One pixel of a screen 1080 high through the game's camera, in radians.
pub const PIXEL: f32 = 0.00118;
/// How much a place may move toward the eye or away from it when triangles go,
/// against a move across the view. The outline does not show it, but the
/// picture of a cliff would slip.
const DEPTH_COUNTS: f32 = 0.35;
/// The metres between two places that the land takes a height from.
const ANCHOR_STEP_M: f32 = 3.0;
/// The land lies under the lowest ground within so many metres, because its
/// triangles are larger than the ground's.
const UNDER_M: f32 = 4.0;

#[derive(Default)]
pub struct Piece {
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    /// Stored levels, and how much of the place is rock.
    pub colours: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
    /// How much of the haze it takes, for a landmark and for what is built.
    pub haze: Option<f32>,
    /// The place in its pictures, for what is built.
    pub uvs: Vec<[f32; 2]>,
}

/// The land's slopes and colours, one row for each ring and one column for
/// each way round.
pub struct Picture {
    pub wide: u32,
    pub high: u32,
    /// Stored levels, and how much of the place is rock.
    pub colours: Vec<[u8; 4]>,
    /// The way its surface faces (game space). It always faces up.
    pub normals: Vec<Vec3>,
    /// The metres to the nearest water, below 0 in it.
    pub off: Vec<f32>,
    /// How much of the first sun gets past the hills, from 0 to 1.
    pub sun: Vec<f32>,
    pub heights: Vec<f32>,
    pub middle: Vec2,
    /// Where the rings start to grow at another rate: the radius, the ring,
    /// and the logarithm of the rate.
    pub bands: [[f32; 3]; 4],
}

pub struct Shaped {
    pub pieces: Vec<Piece>,
    pub picture: Picture,
    /// How far the outline strays at most, in pixels.
    pub strays_px: f32,
}

/// A place where the land has a given height.
struct Anchor {
    at: Vec2,
    z: f32,
}

pub struct Shaper<'a> {
    land: &'a Land,
    middle: Vec2,
    /// How far the edge stands from the middle.
    edge_m: f32,
    shared: Option<Shared>,
    hills: Vec<Hill>,
    rivers: Vec<River>,
    walls: Vec<Wall<'a>>,
}

/// A flat hill of rock under a landmark.
struct Hill {
    at: Vec2,
    z: f32,
    half_m: f32,
    colour: [f32; 3],
}

/// The land around `area`. `more` is ground beyond the area's own, which the
/// land joins as well.
pub fn shape(
    area: &Area,
    ground: &Ground,
    file: &Distance,
    wind: Option<Vec2>,
    more: &[[Vec3; 3]],
    sun: Option<Vec3>,
) -> Option<Shaped> {
    let land = file.land.as_ref()?;
    let shaper = Shaper::new(land, ground, file);
    let drawn = joined(raised(ground, wind), more);
    let middle = ground.middle();
    let anchors = anchors(area, ground, &drawn, file);
    let under = lowest(&drawn, UNDER_M);
    let outside = drawn.outside();
    let overlap = file.edge.overlap_m;
    let first = (anchors.iter())
        .map(|anchor| anchor.at.distance(middle))
        .fold(f32::MAX, f32::min);
    let first = (first - overlap * 1.5).max(20.0);
    let mut radii = vec![first];
    let mut bands: Vec<[f32; 3]> = Vec::new();
    while let Some(last) = radii.last().copied().filter(|last| *last < land.reach_m) {
        let grows =
            (RINGS_GROW.iter().find(|(to, _)| last < *to)).map_or(1.02, |(_, grows)| *grows);
        if bands.last().is_none_or(|band| band[2] != grows.ln()) {
            bands.push([last, (radii.len() - 1) as f32, grows.ln()]);
        }
        radii.push(last * grows);
    }
    let last = *bands.last()?;
    bands.resize(4, [f32::MAX, last[1], last[2]]);
    let hidden = |p: Vec2| {
        let way = p - middle;
        (land.hidden.iter()).any(|part| {
            way.length() < part.to_m && into_arc(part.arc, way.to_angle().to_degrees()) > 0.0
        })
    };
    let place = |p: Vec2| {
        // A hole in the area's ground belongs to the area.
        let in_hole = (drawn.index(p)).is_some_and(|i| drawn.values[i].is_nan() && !outside[i]);
        if hidden(p) || in_hole {
            return Place::none(p.extend(land.base_m));
        }
        one(&shaper, &under, &anchors, file, p)
    };
    let mut rings = Rings::new(&radii, middle, &place);
    if land.furrows > 0.0 {
        rings.furrow(land.furrows, land.seed.wrapping_add(900));
    }
    for sight in shaper.rivers.iter().filter_map(River::sight) {
        rings.lower(&sight);
    }
    let eyes = eyes(ground);
    let mut all_eyes = eyes.clone();
    if land.seen_from_m > 0.0 {
        let up = land.seen_from_m;
        all_eyes.extend(eyes.iter().step_by(4).map(|eye| *eye + Vec3::Z * up));
    }
    let seen = rings.seen(&all_eyes, &drawn);
    let near = eyes
        .iter()
        .map(|eye| eye.truncate().distance(middle))
        .fold(0.0, f32::max);
    let high = eyes.iter().map(|eye| eye.z).sum::<f32>() / eyes.len().max(1) as f32;
    let tufts = if land.cover.is_some_and(|cover| cover.tufts) {
        // A standing character's eyes, spread over the area.
        let stand = Vec3::Z * (JUMP_EYE_M + 1.0 - EYE_M);
        let eyes: Vec<Vec3> = eyes.iter().take(4).map(|eye| *eye - stand).collect();
        rings.tufts(&eyes, &drawn, land.seed.wrapping_add(700))
    } else {
        Vec::new()
    };
    let (pieces, strays) = rings.outlined(&seen, (near, high), land.triangles, &tufts);
    Some(Shaped {
        pieces,
        picture: rings.picture([bands[0], bands[1], bands[2], bands[3]], land, sun),
        strays_px: strays / PIXEL,
    })
}

/// `drawn` with the triangles of `more` laid in where it has nothing.
fn joined(drawn: Grid, more: &[[Vec3; 3]]) -> Grid {
    if more.is_empty() {
        return drawn;
    }
    let corners = || more.iter().flatten().map(|corner| corner.truncate());
    let far = drawn.low + Vec2::new(drawn.wide as f32, drawn.high as f32) * drawn.cell;
    // A whole number of cells to the old corner keeps the old cells whole.
    let out = ((drawn.low - corners().fold(drawn.low, Vec2::min)) / drawn.cell).ceil() + 1.0;
    let mut all = Grid::new(
        drawn.low - out * drawn.cell,
        corners().fold(far, Vec2::max) + drawn.cell,
        drawn.cell,
    );
    for triangle in more {
        all.lay(*triangle);
    }
    for (i, z) in drawn.values.iter().enumerate().filter(|(_, z)| !z.is_nan()) {
        if let Some(there) = all.index(drawn.middle(i)) {
            all.values[there] = *z;
        }
    }
    all
}

/// The metres from water at which a place counts as far from any.
const NO_WATER_M: f32 = 1000.0;

/// A place of the land.
#[derive(Clone, Copy)]
struct Place {
    at: Vec3,
    /// Stored levels, and how much of the place is rock.
    colour: [f32; 4],
    /// Whether it is part of the land.
    there: bool,
    /// The metres to the nearest water, below 0 in it.
    off: f32,
    /// The metres to the area's own ground.
    near: f32,
    /// How much of the place has the colour of its shape, and not the cover's.
    own: f32,
    /// The colour of its bare earth.
    earth: [f32; 3],
    /// How much riper its grass is than the rest.
    ripe: f32,
}

impl Place {
    fn none(at: Vec3) -> Place {
        Place {
            at,
            colour: [0.0; 4],
            there: false,
            off: NO_WATER_M,
            near: 0.0,
            own: 0.0,
            earth: [0.0; 3],
            ripe: 0.0,
        }
    }
}

/// The camera's places at the top of the highest Force Jump, spread over the
/// area.
fn eyes(ground: &Ground) -> Vec<Vec3> {
    const MOST: usize = 72;
    let all = &ground.stands;
    let mut eyes: Vec<Vec3> = Vec::new();
    let mut gaps = vec![f32::MAX; all.len()];
    let mut next = 0;
    while eyes.len() < MOST.min(all.len()) {
        let eye = all[next];
        eyes.push(eye + Vec3::Z * (JUMP_EYE_M + 1.0));
        for (gap, at) in gaps.iter_mut().zip(all) {
            *gap = gap.min(at.distance(eye));
        }
        next = (gaps.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1))).map_or(0, |(i, _)| i);
    }
    eyes
}

fn threads() -> usize {
    std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .min(8)
}

/// The land in full: a place for each column of each ring.
struct Rings<'a> {
    radii: &'a [f32],
    middle: Vec2,
    places: Vec<Place>,
}

impl Rings<'_> {
    fn new<'a>(
        radii: &'a [f32],
        middle: Vec2,
        place: &(impl Fn(Vec2) -> Place + Sync),
    ) -> Rings<'a> {
        let mut places: Vec<Place> = vec![Place::none(Vec3::ZERO); radii.len() * COLUMNS];
        // Short runs of rings, as those with rock take longest.
        let next = std::sync::Mutex::new(places.chunks_mut(COLUMNS * 4).enumerate());
        std::thread::scope(|scope| {
            for _ in 0..threads() {
                scope.spawn(|| {
                    while let Some((n, part)) = next.lock().ok().and_then(|mut next| next.next()) {
                        for (i, there) in part.iter_mut().enumerate() {
                            let i = n * COLUMNS * 4 + i;
                            let turn =
                                (i % COLUMNS) as f32 / COLUMNS as f32 * std::f32::consts::TAU;
                            *there = place(middle + Vec2::from_angle(turn) * radii[i / COLUMNS]);
                        }
                    }
                });
            }
        });
        Rings {
            radii,
            middle,
            places,
        }
    }

    fn get(&self, ring: usize, column: usize) -> &Place {
        &self.places[ring.min(self.radii.len() - 1) * COLUMNS + column % COLUMNS]
    }

    fn normal(&self, ring: usize, column: usize) -> Vec3 {
        let along = self.get(ring, column + 1).at - self.get(ring, column + COLUMNS - 1).at;
        let out = self.get(ring + 1, column).at - self.get(ring.saturating_sub(1), column).at;
        let up = out.cross(along).normalize_or(Vec3::Z);
        if up.z < 0.0 { -up } else { up }
    }

    /// The light that is left in a hollow, which sees less of the sky than a
    /// crest does.
    fn open(&self, ring: usize, column: usize) -> f32 {
        const BESIDE: usize = COLUMNS / 240;
        let here = self.get(ring, column).at;
        let all = [
            self.get(ring + 4, column).at,
            self.get(ring.saturating_sub(4), column).at,
            self.get(ring, column + BESIDE).at,
            self.get(ring, column + COLUMNS - BESIDE).at,
        ];
        let away = all.iter().map(|b| b.distance(here)).sum::<f32>() / 4.0;
        let above = all.iter().map(|b| b.z - here.z).sum::<f32>() / 4.0;
        1.0 - (above / away.max(1.0) * 1.6).clamp(-0.06, 0.34)
    }

    /// Lets the rain run down the slopes.
    fn furrow(&mut self, deep: f32, seed: u32) {
        // The metres between two furrows, and from where to where each size
        // is seen.
        const SIZES: [(f32, [f32; 2]); 3] = [
            (62.0, [0.0, 2600.0]),
            (150.0, [0.0, 6000.0]),
            (430.0, [1500.0, f32::MAX]),
        ];
        let one = |i: usize| {
            let place = &self.places[i];
            let (ring, column) = (i / COLUMNS, i % COLUMNS);
            if !place.there || place.near <= 40.0 {
                return 0.0;
            }
            let normal = self.normal(ring, column);
            let lean = normal.truncate() / normal.z.max(0.2);
            let free = smooth((place.near - 40.0) / 120.0)
                * smooth((place.off - 12.0) / 90.0)
                * (1.0 - place.colour[3].clamp(0.0, 1.0));
            let steep = smooth((lean.length() - 0.02) / 0.22);
            let radius = self.radii[ring];
            let mut down = 0.0;
            for (n, (wide, [from, to])) in SIZES.iter().enumerate() {
                let shown = smooth((radius - from) / 500.0 + if *from <= 0.0 { 1.0 } else { 0.0 })
                    * smooth((to - radius) / 800.0);
                if shown > 0.0 {
                    let furrow =
                        country::furrows(place.at.truncate(), lean, *wide, seed + 5 * n as u32);
                    down += shown * wide * 0.038 * (furrow - 0.5);
                }
            }
            down * free * steep * deep
        };
        let mut moves = vec![0.0_f32; self.places.len()];
        let next = std::sync::Mutex::new(moves.chunks_mut(COLUMNS * 4).enumerate());
        std::thread::scope(|scope| {
            for _ in 0..threads() {
                scope.spawn(|| {
                    while let Some((n, part)) = next.lock().ok().and_then(|mut next| next.next()) {
                        for (i, by) in part.iter_mut().enumerate() {
                            *by = one(n * COLUMNS * 4 + i);
                        }
                    }
                });
            }
        });
        drop(next);
        for (place, by) in self.places.iter_mut().zip(moves) {
            place.at.z += by;
        }
    }

    /// Lowers what hides a river's bends.
    fn lower(&mut self, sight: &Sight) {
        for place in &mut self.places {
            if !place.there || place.off <= 0.0 || place.near <= 0.0 {
                continue;
            }
            if let Some(most) = sight.most(place.at.truncate()) {
                // The level's own ground keeps its edge. A bank keeps the height
                // of its water, or the river would stand on a step of mud.
                let share = smooth(place.near / 60.0) * smooth(place.off / 90.0);
                place.at.z += (place.at.z.min(most) - place.at.z) * share;
            }
        }
    }

    /// The land's height at a place between the grid's own.
    fn height(&self, from_middle: Vec2) -> f32 {
        let radius = from_middle.length();
        let out = self.ring_of(radius).max(1);
        let (low, high) = (self.radii[out - 1], self.radii[out]);
        let t = ((radius - low) / (high - low)).clamp(0.0, 1.0);
        let turn = from_middle.to_angle().rem_euclid(std::f32::consts::TAU);
        let column = turn / std::f32::consts::TAU * COLUMNS as f32;
        let (first, s) = (column as usize, column.fract());
        let along = |ring: usize| {
            let (a, b) = (self.get(ring, first).at.z, self.get(ring, first + 1).at.z);
            a + (b - a) * s
        };
        along(out - 1) + (along(out) - along(out - 1)) * t
    }

    /// How far a place lies over what is round it at `reach` metres, as a
    /// slope. Over 0 on a crest.
    fn over(&self, ring: usize, column: usize, reach: f32) -> f32 {
        let here = self.get(ring, column).at;
        let radius = self.radii[ring];
        let beside = ((reach / radius / std::f32::consts::TAU * COLUMNS as f32) as usize)
            .clamp(1, COLUMNS / 4);
        let out = self.ring_of(radius + reach).max(ring + 1);
        let inward = self.ring_of((radius - reach).max(self.radii[0]));
        let around = [
            self.get(out, column),
            self.get(inward.min(ring.saturating_sub(1)), column),
            self.get(ring, column + beside),
            self.get(ring, column + COLUMNS - beside),
        ];
        let (mut sum, mut away) = (0.0, 0.0);
        for place in around {
            sum += here.z - place.at.z;
            away += place.at.truncate().distance(here.truncate());
        }
        sum / away.max(1.0)
    }

    fn ring_of(&self, radius: f32) -> usize {
        (self.radii.partition_point(|r| *r < radius)).min(self.radii.len() - 1)
    }

    /// How much of a sun that stands toward `way` gets past the hills to each
    /// place. A hill's shadow is softer the farther it falls.
    fn sunlit(&self, way: Vec3) -> Vec<f32> {
        let flat = way.truncate().length().max(0.01);
        let (toward, climbs) = (way.truncate() / flat, way.z / flat);
        let top = (self.places.iter())
            .filter(|place| place.there)
            .map(|place| place.at.z)
            .fold(f32::MIN, f32::max);
        let one = |i: usize| {
            let from = self.places[i].at;
            let mut open = 1.0_f32;
            let mut away = 10.0;
            while open > 0.0 {
                let ray = from.z + 0.5 + climbs * away;
                if ray > top || away > 6000.0 {
                    break;
                }
                let way = from.truncate() + toward * away - self.middle;
                let radius = way.length();
                if radius > self.radii[self.radii.len() - 1] {
                    break;
                }
                if radius > self.radii[0] {
                    let z = self.height(way);
                    open = open.min(smooth((ray - z) / (1.0 + away * 0.022) * 0.5 + 0.5));
                }
                away *= 1.05;
            }
            open
        };
        let mut sun = vec![1.0; self.places.len()];
        let next = std::sync::Mutex::new(sun.chunks_mut(COLUMNS * 4).enumerate());
        std::thread::scope(|scope| {
            for _ in 0..threads() {
                scope.spawn(|| {
                    while let Some((n, part)) = next.lock().ok().and_then(|mut next| next.next()) {
                        for (i, open) in part.iter_mut().enumerate() {
                            *open = one(n * COLUMNS * 4 + i);
                        }
                    }
                });
            }
        });
        drop(next);
        sun
    }

    fn picture(&self, bands: [[f32; 3]; 4], land: &Land, sun: Option<Vec3>) -> Picture {
        let mut colours = Vec::with_capacity(self.places.len());
        let mut normals = Vec::with_capacity(self.places.len());
        for ring in 0..self.radii.len() {
            for column in 0..COLUMNS {
                let place = self.get(ring, column);
                let [mut r, mut g, mut b, rock] = place.colour;
                let normal = self.normal(ring, column);
                if let Some(cover) = &land.cover {
                    let lie = Lie {
                        over: self.over(ring, column, 28.0),
                        over_wide: 0.5
                            * (self.over(ring, column, 90.0) + self.over(ring, column, 190.0)),
                        sunny: sun.map_or(0.0, |sun| {
                            let way = sun.truncate().normalize_or_zero();
                            normal.truncate().dot(way).clamp(-0.5, 0.5)
                        }),
                        off: place.off,
                        near_m: place.near,
                        ripe: place.ripe,
                    };
                    let grown = country::grass(cover, place.at.truncate(), &lie, land.seed);
                    let of_shape = [r, g, b];
                    [r, g, b] = std::array::from_fn(|i| {
                        let grown = grown[i] + (of_shape[i] - grown[i]) * place.own;
                        grown + (place.earth[i] - grown) * rock.clamp(0.0, 1.0)
                    });
                }
                let open = self.open(ring, column);
                colours.push(
                    [r * open, g * open, b * open, rock]
                        .map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8),
                );
                normals.push(normal);
            }
        }
        Picture {
            wide: COLUMNS as u32,
            high: self.radii.len() as u32,
            colours,
            normals,
            off: self.places.iter().map(|place| place.off).collect(),
            heights: self.places.iter().map(|place| place.at.z).collect(),
            sun: match sun.filter(|sun| land.cover.is_some() && sun.z > 0.01) {
                Some(sun) => self.sunlit(sun),
                None => vec![1.0; self.places.len()],
            },
            middle: self.middle,
            bands,
        }
    }

    /// Which places some eye sees over the land and the area's own ground,
    /// with those beside them.
    fn seen(&self, eyes: &[Vec3], drawn: &Grid) -> Vec<bool> {
        const WAYS: usize = 1440;
        // A place counts as seen while it lies this little under the line
        // of sight (radians).
        const UNDER: f32 = 0.003;
        let rings = self.radii.len();
        let marks: Vec<Vec<bool>> = std::thread::scope(|scope| {
            let share = eyes.len().div_ceil(8).max(1);
            let all: Vec<_> = (eyes.chunks(share))
                .map(|eyes| {
                    scope.spawn(move || {
                        let mut seen = vec![false; rings * COLUMNS];
                        for eye in eyes {
                            for way in 0..WAYS {
                                self.look(*eye, way as f32 / WAYS as f32, UNDER, drawn, &mut seen);
                            }
                        }
                        seen
                    })
                })
                .collect();
            all.into_iter()
                .filter_map(|part| part.join().ok())
                .collect()
        });
        let any = |ring: usize, column: usize| {
            marks
                .iter()
                .any(|marks| marks[ring * COLUMNS + column % COLUMNS])
        };
        let seen: Vec<bool> = (0..rings * COLUMNS)
            .map(|i| any(i / COLUMNS, i % COLUMNS))
            .collect();
        // The eyes are samples. Between two of them a gap in the near cliffs
        // can show a little more, so a wide margin stays round what they see.
        const ASIDE: usize = 44;
        const DEEP: usize = 9;
        let mut wide = vec![false; rings * COLUMNS];
        for ring in 0..rings {
            let row = &seen[ring * COLUMNS..(ring + 1) * COLUMNS];
            let mut last = usize::MAX;
            for step in 0..2 * COLUMNS + ASIDE {
                if row[step % COLUMNS] {
                    last = step;
                }
                // The middle of a window that ends at `step`.
                if last != usize::MAX && step >= COLUMNS && step - last <= 2 * ASIDE {
                    wide[ring * COLUMNS + (step - ASIDE) % COLUMNS] = true;
                }
            }
        }
        (0..rings * COLUMNS)
            .map(|i| {
                let (ring, column) = (i / COLUMNS, i % COLUMNS);
                (ring.saturating_sub(DEEP)..(ring + DEEP + 1).min(rings))
                    .any(|ring| wide[ring * COLUMNS + column])
            })
            .collect()
    }

    /// Marks what `eye` sees one way, from its feet to the land's end.
    fn look(&self, eye: Vec3, turn: f32, under: f32, drawn: &Grid, seen: &mut [bool]) {
        let way = Vec2::from_angle(turn * std::f32::consts::TAU);
        let (mut away, mut top) = (4.0_f32, f32::MIN);
        let mut ring = 0;
        loop {
            let at = eye.truncate() + way * away;
            let from_middle = at - self.middle;
            let radius = from_middle.length();
            if radius > self.radii[self.radii.len() - 1] {
                return;
            }
            while ring + 1 < self.radii.len() && self.radii[ring + 1] <= radius {
                ring += 1;
            }
            while ring > 0 && self.radii[ring] > radius {
                ring -= 1;
            }
            let turned = from_middle.to_angle().rem_euclid(std::f32::consts::TAU);
            let column = (turned / std::f32::consts::TAU * COLUMNS as f32) as usize % COLUMNS;
            let i = ring * COLUMNS + column;
            let there = self.places[i];
            let height =
                (drawn.at(at)).or((there.there && radius >= self.radii[0]).then_some(there.at.z));
            if let Some(height) = height {
                let slope = (height - eye.z) / away;
                if slope >= top - under {
                    seen[i] = true;
                }
                top = top.max(slope);
            }
            away += (away * 0.006).max(2.0);
        }
    }

    /// Blades of grass that stand on the crests which an eye sees against what
    /// lies behind them. Each is one triangle that faces the eye.
    fn tufts(&self, eyes: &[Vec3], drawn: &Grid, seed: u32) -> Vec<[Vec3; 3]> {
        // The pixels between two blades, and from where to where they stand.
        const APART_PX: f32 = 1.7;
        const FROM_M: f32 = 90.0;
        const TO_M: f32 = 1300.0;
        let mut tufts = Vec::new();
        for (n, eye) in eyes.iter().enumerate() {
            let ways = (std::f32::consts::TAU / (APART_PX * PIXEL)) as usize;
            for way in 0..ways {
                let any = |k: u32| {
                    noise(
                        Vec2::new(way as f32 + 0.001, n as f32 * 17.0 + 0.001),
                        seed.wrapping_add(k),
                    )
                };
                let turn = (way as f32 + any(1)) * APART_PX * PIXEL;
                let along = Vec2::from_angle(turn);
                let (mut away, mut top) = (4.0_f32, f32::MIN);
                let mut crest: Option<(f32, f32)> = None;
                while away < TO_M {
                    let at = eye.truncate() + along * away;
                    let from_middle = at - self.middle;
                    let own = drawn.at(at);
                    let height = own
                        .or((from_middle.length() > self.radii[0])
                            .then(|| self.height(from_middle)));
                    if let Some(height) = height {
                        let slope = (height - eye.z) / away;
                        if slope >= top {
                            top = slope;
                            crest = own.is_none().then_some((away, height));
                        } else if slope < top - 1.5 * PIXEL
                            && let Some((far, z)) = crest.take()
                            && far > FROM_M
                        {
                            let foot = eye.truncate() + along * far;
                            let off = self.get(
                                self.ring_of((foot - self.middle).length()),
                                ((foot - self.middle)
                                    .to_angle()
                                    .rem_euclid(std::f32::consts::TAU)
                                    / std::f32::consts::TAU
                                    * COLUMNS as f32) as usize,
                            );
                            // Grass stands in clumps, with gaps between them.
                            let clump = noise(foot / 7.0, seed + 9);
                            if off.off > 2.0 && off.colour[3] < 0.3 && clump > 0.22 {
                                let pixel = far * PIXEL;
                                let high = (0.55 + 0.9 * clump) * (0.45 + 0.9 * any(2));
                                let high = high.max(pixel * (0.6 + 2.0 * any(3) * clump));
                                let half = along.perp() * (0.10 + 0.10 * any(4)).max(0.75 * pixel);
                                let leans = along.perp() * (any(5) - 0.35) * high * 0.7;
                                let z = z - 0.25 * high;
                                tufts.push([
                                    (foot + half).extend(z),
                                    (foot + leans).extend(z + 1.25 * high),
                                    (foot - half).extend(z),
                                ]);
                            }
                        }
                    }
                    away += (away * 0.008).max(1.5);
                }
            }
        }
        tufts
    }

    /// The land as few triangles that keep its outline from where a player can
    /// be: `near` is how far the eyes stand from the middle, and how high.
    /// Also how far the outline strays, in radians.
    fn outlined(
        &self,
        seen: &[bool],
        (near, high): (f32, f32),
        most: usize,
        tufts: &[[Vec3; 3]],
    ) -> (Vec<Piece>, f32) {
        let rings = self.radii.len();
        let wide = COLUMNS + LAPPED + 1;
        // The strip as an eye in the middle sees it: how far round, how far
        // away, and how high over the horizon. An error is then an angle.
        let mut spread: Vec<[f32; 3]> = Vec::with_capacity(rings * wide);
        for (ring, radius) in self.radii.iter().enumerate() {
            let away = (radius - 0.7 * near).max(60.0);
            for column in 0..wide {
                let z = self.get(ring, column).at.z;
                spread.push([
                    column as f32 / COLUMNS as f32 * std::f32::consts::TAU,
                    radius.ln() * DEPTH_COUNTS,
                    (z - high) / away,
                ]);
            }
        }
        let mut indices: Vec<u32> = Vec::new();
        for ring in 0..rings - 1 {
            for column in 0..wide - 1 {
                let corners = [
                    (ring, column),
                    (ring + 1, column),
                    (ring + 1, column + 1),
                    (ring, column + 1),
                ];
                let there = corners.iter().all(|(r, c)| self.get(*r, *c).there);
                if there && corners.iter().any(|(r, c)| seen[r * COLUMNS + c % COLUMNS]) {
                    let [a, b, c, d] = corners.map(|(r, c)| (r * wide + c) as u32);
                    indices.extend([a, b, c, a, c, d]);
                }
            }
        }
        bevy::log::debug!(
            "far land: {} places, {} of them land and {} seen, {} triangles in full",
            self.places.len(),
            self.places.iter().filter(|place| place.there).count(),
            seen.iter().filter(|seen| **seen).count(),
            indices.len() / 3
        );
        let options = meshopt::SimplifyOptions::ErrorAbsolute;
        let mut strays = 0.0;
        let lean = meshopt::simplify_decoder(
            &indices,
            &spread,
            3,
            0.7 * PIXEL,
            options,
            Some(&mut strays),
        );
        let lean = if lean.len() > most * 3 {
            meshopt::simplify_decoder(&indices, &spread, most * 3, 1.0, options, Some(&mut strays))
        } else {
            lean
        };
        let mut pieces: Vec<Piece> = (0..PIECES).map(|_| Piece::default()).collect();
        let mut of: Vec<std::collections::HashMap<u32, u32>> = vec![Default::default(); PIECES];
        for corners in lean.as_chunks::<3>().0 {
            let column = corners.iter().map(|i| *i as usize % wide).sum::<usize>() / 3 % COLUMNS;
            let n = column * PIECES / COLUMNS;
            for corner in corners {
                let piece = &mut pieces[n];
                let i = *of[n].entry(*corner).or_insert_with(|| {
                    let (ring, column) = (*corner as usize / wide, *corner as usize % wide);
                    let Place { at, colour, .. } = *self.get(ring, column);
                    piece.positions.push(at);
                    piece.normals.push(self.normal(ring, column));
                    piece.colours.push(colour);
                    piece.positions.len() as u32 - 1
                });
                piece.indices.push(i);
            }
        }
        for tuft in tufts {
            let way = tuft[0].truncate() - self.middle;
            let turn = way.to_angle().rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU;
            let piece = &mut pieces[((turn * PIECES as f32) as usize).min(PIECES - 1)];
            for corner in tuft {
                piece.indices.push(piece.positions.len() as u32);
                piece.positions.push(*corner);
                piece.normals.push(Vec3::Z);
                piece.colours.push([0.0; 4]);
            }
        }
        pieces.retain(|piece| !piece.indices.is_empty());
        (pieces, strays)
    }
}

/// A landmark's triangles, without those that show less than half a pixel
/// from `away` metres. Its faces stay flat, so that rock looks cut.
pub fn lighter(positions: &[Vec3], indices: &[u32], away: f32) -> Vec<[Vec3; 3]> {
    let mut places: Vec<[f32; 3]> = Vec::new();
    let mut of = std::collections::HashMap::new();
    let joined: Vec<u32> = (indices.iter())
        .map(|i| {
            let at = positions[*i as usize];
            let key = (at * 50.0).round().as_ivec3();
            *of.entry(key).or_insert_with(|| {
                places.push(at.to_array());
                places.len() as u32 - 1
            })
        })
        .collect();
    let options = meshopt::SimplifyOptions::ErrorAbsolute | meshopt::SimplifyOptions::Prune;
    let lean = meshopt::simplify_decoder(&joined, &places, 3, 0.5 * PIXEL * away, options, None);
    let corner = |i: u32| Vec3::from_array(places[i as usize]);
    (lean.as_chunks::<3>().0.iter())
        .map(|corners| corners.map(corner))
        .collect()
}

fn one(shaper: &Shaper, under: &Grid, anchors: &[Anchor], file: &Distance, p: Vec2) -> Place {
    let mut near = f32::MAX;
    let (mut sum, mut weights) = (0.0, 0.0);
    for anchor in anchors {
        let d2 = anchor.at.distance_squared(p).max(0.01);
        near = near.min(d2);
        let weight = 1.0 / (d2 * d2);
        sum += anchor.z * weight;
        weights += weight;
    }
    let near = near.sqrt();
    let held = sum / weights;
    if let Some(z) = under.at(p) {
        // Under the area's own ground, deeper the farther inside.
        let z = z - 0.25 - 0.08 * near;
        let [r, g, b] = shaper.land.colour;
        return Place {
            at: p.extend(z),
            colour: [r, g, b, 0.0],
            there: near < file.edge.overlap_m,
            off: shaper.shape(p).off,
            near: 0.0,
            own: 0.0,
            earth: [r, g, b],
            ripe: 0.0,
        };
    }
    let made = shaper.shape(p);
    let t = smooth(near / file.edge.blend_m.max(1.0));
    Place {
        at: p.extend(held + (made.z - held) * t),
        colour: made.colour,
        there: true,
        off: made.off,
        near,
        own: made.own,
        earth: made.earth,
        ripe: made.ripe,
    }
}

/// The drawn ground, with the sand raised as the spawner raises it.
fn raised(ground: &Ground, wind: Option<Vec2>) -> Grid {
    let drawn = &ground.drawn;
    let mut values = drawn.values.clone();
    if let Some(flow) = wind.map(Vec2::normalize_or_zero) {
        let away = from_walk(ground);
        for (i, value) in values.iter_mut().enumerate() {
            let t = ((away[i] - 2.5) / 3.5).clamp(0.0, 1.0);
            *value += kjk_game::dunes::plain_rise(flow, drawn.middle(i)) * t * t * (3.0 - 2.0 * t);
        }
    }
    Grid {
        low: drawn.low,
        cell: drawn.cell,
        wide: drawn.wide,
        high: drawn.high,
        values,
    }
}

/// The metres from each cell of the drawn ground to anything walkable.
fn from_walk(ground: &Ground) -> Vec<f32> {
    let drawn = &ground.drawn;
    let (wide, high) = (drawn.wide, drawn.high);
    let mut away: Vec<f32> = (0..drawn.values.len())
        .map(|i| {
            if ground.walk_grid.at(drawn.middle(i)).is_some() {
                0.0
            } else {
                f32::MAX
            }
        })
        .collect();
    let (straight, slant) = (drawn.cell, drawn.cell * std::f32::consts::SQRT_2);
    for back in [false, true] {
        for n in 0..away.len() {
            let i = if back { away.len() - 1 - n } else { n };
            let (x, y) = (i % wide, i / wide);
            let mut take = |dx: i32, dy: i32, step: f32| {
                let (dx, dy) = if back { (-dx, -dy) } else { (dx, dy) };
                let (x, y) = (x as i32 + dx, y as i32 + dy);
                if x >= 0 && y >= 0 && (x as usize) < wide && (y as usize) < high {
                    away[i] = away[i].min(away[y as usize * wide + x as usize] + step);
                }
            };
            take(-1, 0, straight);
            take(0, -1, straight);
            take(-1, -1, slant);
            take(1, -1, slant);
        }
    }
    away
}

/// The lowest height of `grid` within `reach` metres of each cell that has
/// one.
fn lowest(grid: &Grid, reach: f32) -> Grid {
    let reach = (reach / grid.cell).ceil() as usize;
    let (wide, high) = (grid.wide, grid.high);
    let pass = |from: &[f32], along_x: bool| -> Vec<f32> {
        (0..from.len())
            .map(|i| {
                let (x, y) = (i % wide, i / wide);
                let (at, end) = if along_x { (x, wide) } else { (y, high) };
                (at.saturating_sub(reach)..(at + reach + 1).min(end))
                    .map(|n| {
                        if along_x {
                            from[y * wide + n]
                        } else {
                            from[n * wide + x]
                        }
                    })
                    .fold(f32::NAN, f32::min)
            })
            .collect()
    };
    let low = pass(&pass(&grid.values, true), false);
    let values =
        (low.iter().zip(&grid.values)).map(|(low, own)| if own.is_nan() { *own } else { *low });
    Grid {
        low: grid.low,
        cell: grid.cell,
        wide,
        high,
        values: values.collect(),
    }
}

/// The end of the area's ground, and the ground under the kept models.
fn anchors(area: &Area, ground: &Ground, drawn: &Grid, file: &Distance) -> Vec<Anchor> {
    let mut kept = Grid::new(
        drawn.low,
        drawn.low + Vec2::new(drawn.wide as f32, drawn.high as f32) * drawn.cell,
        drawn.cell,
    );
    for (room, kinds) in area.rooms.iter().zip(&ground.kinds) {
        let Some(keep) = file
            .keep
            .iter()
            .find(|k| k.room.eq_ignore_ascii_case(&room.name))
        else {
            continue;
        };
        for (mesh, _) in (room.meshes.iter().zip(kinds)).filter(|(_, kind)| **kind == Kind::Thing) {
            for triangle in &mesh.triangles {
                for corner in triangle.map(|c| c.with_z(keep.ground_m)) {
                    if let Some(i) = kept.index(corner.truncate()) {
                        kept.values[i] = corner.z;
                    }
                }
                kept.lay(triangle.map(|corner| corner.with_z(keep.ground_m)));
            }
        }
    }
    let mut anchors: Vec<Anchor> = Vec::new();
    let mut taken = std::collections::HashSet::new();
    let mut add = |at: Vec2, z: f32| {
        let cell = (at / ANCHOR_STEP_M).floor().as_ivec2();
        if taken.insert(cell) {
            anchors.push(Anchor { at, z });
        }
    };
    for i in drawn.rim_cells() {
        add(drawn.middle(i), drawn.values[i]);
    }
    for (i, z) in kept.values.iter().enumerate() {
        if !z.is_nan() && drawn.values[i].is_nan() {
            add(kept.middle(i), *z);
        }
    }
    anchors
}

impl<'a> Shaper<'a> {
    pub fn new(land: &'a Land, ground: &Ground, file: &Distance) -> Shaper<'a> {
        let shared = land.shared;
        let own = ground.middle();
        let sum: f32 = ground
            .rim
            .iter()
            .map(|rim| rim.truncate().distance(own))
            .sum();
        let middle = shared.map_or(own, |shared| Vec2::from_array(shared.middle));
        Shaper {
            land,
            middle,
            edge_m: shared.map_or(sum / ground.rim.len().max(1) as f32, |shared| shared.edge_m),
            shared,
            hills: (file.landmarks.iter())
                .filter_map(|mark| {
                    let [high, wide] = mark.hill_m?;
                    Some(Hill {
                        at: middle + Vec2::from_angle(mark.bearing.to_radians()) * mark.distance_m,
                        z: land.base_m + high,
                        half_m: wide * 0.5,
                        colour: mark.colour,
                    })
                })
                .collect(),
            rivers: River::all(land, middle),
            walls: Wall::all(land, middle),
        }
    }

    /// The place of a landmark, and how far its area is turned (degrees).
    pub fn foot(&self, bearing: f32, distance_m: f32) -> (Vec2, f32) {
        let foot = self.middle + Vec2::from_angle(bearing.to_radians()) * distance_m;
        self.shared.map_or((foot, 0.0), |shared| {
            let [from, to] = [shared.from, shared.to].map(|p| Vec3::from_array(p).truncate());
            let turned = Vec2::from_angle(shared.turn.to_radians()).rotate(foot - from);
            (to + turned, shared.turn)
        })
    }

    /// The land's height and colour where nothing holds it.
    pub fn at(&self, p: Vec2) -> (f32, [f32; 4]) {
        let made = self.shape(p);
        (made.z, made.colour)
    }

    /// The standing stones on the cliffs, and their waterfalls.
    pub fn on_cliffs(&self) -> Vec<Piece> {
        let mut pieces = Vec::new();
        for (n, wall) in self.walls.iter().enumerate() {
            let cliff = wall.cliff;
            let any = |i: usize, k: u32| {
                let at = Vec2::new(i as f32 * 3.7 + 0.5, k as f32 + 0.5);
                noise(at, self.land.seed.wrapping_add(800 + n as u32))
            };
            let mut stones = Piece::default();
            for i in 0..cliff.stones {
                // They stand in a loose group near the edge.
                let from_middle = i as f32 - (cliff.stones as f32 - 1.0) * 0.5;
                let along = (from_middle * 1.7 + 1.6 * (any(i, 0) - 0.5)) * cliff.stone_m;
                let foot = wall.place(
                    along - 0.16 * cliff.wide_m,
                    cliff.stone_m * (1.9 + 1.4 * any(i, 1)),
                );
                let high = cliff.stone_m * (0.62 + 0.75 * any(i, 2));
                let z = self.shape(foot).z - 0.12 * high;
                let half = high * (0.15 + 0.08 * any(i, 3));
                let turn = Vec2::from_angle(6.0 * any(i, 4));
                let leans = turn * high * 0.10 * (any(i, 5) - 0.3);
                // Five corners below, narrower ones above, and a slanted top.
                const CORNERS: usize = 5;
                let ring = |up: f32, wide: f32| -> [Vec3; CORNERS] {
                    std::array::from_fn(|k| {
                        let way = Vec2::from_angle(k as f32 / CORNERS as f32 * 6.283);
                        let slant = if up > 0.9 { 0.10 * way.x } else { 0.0 };
                        let at = turn.rotate(way * Vec2::new(1.0, 0.6)) * half * wide + leans * up;
                        (foot + at).extend(z + high * (up + slant))
                    })
                };
                let rings = [ring(0.0, 1.0), ring(0.55, 0.95), ring(1.0, 0.55)];
                let mut lay = |a: Vec3, b: Vec3, c: Vec3| {
                    let first = stones.positions.len() as u32;
                    let face = (b - a).cross(c - a).normalize_or(Vec3::Z);
                    stones.positions.extend([a, b, c]);
                    stones.normals.extend([face; 3]);
                    stones.colours.extend([[0.34, 0.33, 0.29, 0.02]; 3]);
                    stones.indices.extend([first, first + 1, first + 2]);
                };
                for pair in rings.windows(2) {
                    for k in 0..CORNERS {
                        let next = (k + 1) % CORNERS;
                        lay(pair[0][k], pair[0][next], pair[1][next]);
                        lay(pair[0][k], pair[1][next], pair[1][k]);
                    }
                }
                for k in 1..CORNERS - 1 {
                    lay(rings[2][0], rings[2][k], rings[2][k + 1]);
                }
            }
            if !stones.indices.is_empty() {
                stones.haze = Some(1.0);
                pieces.push(stones);
            }
            if cliff.fall_m > 0.0 {
                pieces.push(self.fall(wall));
            }
        }
        pieces
    }

    /// The water that falls from the top of `wall` to its foot. The alpha of
    /// its colour is over 1, and the red is how far down a place is.
    fn fall(&self, wall: &Wall) -> Piece {
        const ROWS: usize = 12;
        let along = wall.fall_along();
        let top = self.shape(wall.place(along, 34.0)).z;
        let foot = self.shape(wall.place(along, -60.0)).z;
        let mut piece = Piece {
            haze: Some(1.0),
            ..Default::default()
        };
        for row in 0..=ROWS {
            let down = row as f32 / ROWS as f32;
            // It leaves the edge in a curve, and gets wider as it falls.
            let out = 22.0 - 34.0 * down.sqrt();
            let half = wall.cliff.fall_m * (0.46 + 0.10 * down);
            for side in [-1.0, 1.0] {
                let ragged = 0.9 + 0.2 * noise(Vec2::new(down * 5.0, side + 1.5), 77);
                let at = wall.place(along, out) + wall.right * side * half * ragged;
                (piece.positions).push(at.extend(top + 1.0 + (foot - top - 1.0) * down));
                piece.normals.push(Vec3::Z);
                piece.colours.push([down, side * 0.5 + 0.5, 0.0, 2.0]);
            }
            if row > 0 {
                let i = 2 * row as u32;
                piece.indices.extend([i - 2, i - 1, i, i - 1, i + 1, i]);
            }
        }
        piece
    }

    fn shape(&self, p: Vec2) -> Made {
        // The shapes are those of the area that the land belongs to.
        let p = self.shared.map_or(p, |shared| {
            let [from, to] = [shared.from, shared.to].map(|p| Vec3::from_array(p).truncate());
            from + Vec2::from_angle(-shared.turn.to_radians()).rotate(p - to)
        });
        let from_edge = p.distance(self.middle) - self.edge_m;
        // No shape starts or ends on a circle.
        let from_edge = from_edge * (1.0 + 0.5 * (noise(p / 1300.0, self.land.seed + 57) - 0.5));
        let way = p - self.middle;
        let bearing =
            way.to_angle().to_degrees() + 7.0 * (noise(p / 420.0, self.land.seed + 58) - 0.5);
        let seed = self.land.seed;
        // The plain itself rolls a little.
        let base = self.land.base_m + country::rise(&self.land.rise, from_edge);
        let mut z = base + 6.0 * (noise(p / 900.0, seed) - 0.5);
        let mut colour = self.land.colour;
        let mut own = 0.0;
        let (mut stone_here, mut rock) = (0.0_f32, 0.0_f32);
        for (n, shape) in self.land.shapes.iter().enumerate() {
            let [from, to] = shape.from_m;
            if matches!(shape.kind, ShapeKind::Ridges | ShapeKind::Buttes) {
                let mut inside = from_edge - from;
                if to < self.land.reach_m {
                    inside = inside.min(to - from_edge);
                }
                if let Some(arc) = shape.arc {
                    inside = inside.min(into_arc(arc, bearing).to_radians() * way.length());
                }
                for gap in &shape.gaps {
                    inside = inside.min(-into_arc(*gap, bearing).to_radians() * way.length());
                }
                let seed = seed.wrapping_add(17 * (n as u32 + 1));
                let (height, stone) = match shape.kind {
                    ShapeKind::Ridges => wall(shape, p, seed, inside),
                    _ => buttes(shape, p, seed, inside),
                };
                if height > rock {
                    rock = height;
                    stone_here = stone;
                    if let Some(own) = shape.colour {
                        colour = std::array::from_fn(|i| colour[i] + (own[i] - colour[i]) * stone);
                    }
                }
                continue;
            }
            let grow = ((to - from) * 0.15).min(400.0);
            let here =
                smooth((from_edge - from) / grow.max(1.0) + if from <= 0.0 { 1.0 } else { 0.0 })
                    * smooth(
                        (to - from_edge) / grow.max(1.0)
                            + if to >= self.land.reach_m { 1.0 } else { 0.0 },
                    )
                    * shape
                        .arc
                        .map_or(1.0, |arc| smooth(into_arc(arc, bearing) / 5.0));
            if here <= 0.0 {
                continue;
            }
            let seed = seed.wrapping_add(17 * (n as u32 + 1));
            if shape.kind == ShapeKind::Hills {
                let wide = (shape.length_m[0] + shape.length_m[1]) * 0.5;
                let there = covered(shape.cover, p / (wide * 2.0), seed + 5);
                let mut free = 1.0;
                for gap in &shape.gaps {
                    free *= 1.0 - smooth(into_arc(*gap, bearing) / 9.0);
                }
                z += country::hills(shape, p, seed) * here * there * free;
                if let Some(tint) = shape.colour {
                    let share = here * there * free;
                    own += (1.0 - own) * share;
                    colour = std::array::from_fn(|i| colour[i] + (tint[i] - colour[i]) * share);
                }
                continue;
            }
            let share = if shape.kind == ShapeKind::Dunes {
                let (height, sand) = dunes(shape, p, seed);
                z += here * height;
                sand * here
            } else {
                let length = (shape.length_m[0] + shape.length_m[1]) * 0.5;
                let flat = covered(shape.cover, p / length, seed) * here;
                z += (base - z) * flat * 0.9;
                flat
            };
            if let Some(tint) = shape.colour {
                colour = std::array::from_fn(|i| colour[i] + (tint[i] - colour[i]) * share);
            }
        }
        let mut ripe = 0.0;
        for (n, mound) in self.land.mounds.iter().enumerate() {
            let high = country::mound(mound, p, seed.wrapping_add(600 + 10 * n as u32));
            if high > 0.0 {
                // It joins what is there without a crease.
                let own_z = base + high;
                let soft = 0.12 * mound.height_m;
                let over = ((own_z - z) / soft).clamp(-1.0, 1.0);
                let joined = z.max(own_z) + soft * 0.25 * (1.0 - over.abs()).powi(2);
                z = z + (joined - z) * smooth(high / (0.15 * mound.height_m));
                ripe += (mound.ripe - ripe) * smooth(high / (0.35 * mound.height_m));
            }
        }
        z += rock;
        for hill in &self.hills {
            let ragged = 0.8 + 0.4 * noise(p / (hill.half_m * 0.3), seed + 91);
            let on =
                smooth((hill.half_m * 1.5 * ragged - p.distance(hill.at)) / (hill.half_m * 0.4));
            z += (hill.z.max(z) - z) * on;
            stone_here = stone_here.max(on);
            colour = std::array::from_fn(|i| colour[i] + (hill.colour[i] - colour[i]) * on);
        }
        let mut off = NO_WATER_M;
        for river in &self.rivers {
            if let Some(cut) = river.cut(p, z) {
                z = cut.z;
                off = off.min(cut.off);
                stone_here = if cut.off <= 0.0 {
                    0.0
                } else {
                    stone_here.max(cut.earth)
                };
            }
        }
        let mut earth = self.land.cover.map_or(colour, |cover| cover.earth);
        for wall in &self.walls {
            let (high, bare) = wall.at(p);
            if high > 0.0 && off > 0.0 {
                let own_z = base + high * smooth(off / 40.0);
                if own_z > z {
                    stone_here = bare * smooth((own_z - z) / 6.0);
                    earth = wall.cliff.colour;
                    z = own_z;
                }
            }
        }
        let [r, g, b] = colour;
        Made {
            earth,
            ripe,
            z,
            colour: [r, g, b, stone_here],
            off,
            own,
        }
    }
}

/// The land at a place where nothing holds it.
struct Made {
    z: f32,
    colour: [f32; 4],
    /// The metres to the nearest water, below 0 in it.
    off: f32,
    /// How much of it has the colour of its shape under a cover.
    own: f32,
    /// The colour of its bare earth.
    earth: [f32; 3],
    /// How much riper its grass is than the rest.
    ripe: f32,
}

/// The degrees from `bearing` to the nearer end of an arc, below 0 outside it.
fn into_arc([from, to]: [f32; 2], bearing: f32) -> f32 {
    let wide = (to - from).rem_euclid(360.0);
    let into = (bearing - from).rem_euclid(360.0);
    if into <= wide {
        into.min(wide - into)
    } else {
        -(into - wide).min(360.0 - into)
    }
}

/// Where a shape with `cover` stands, from 0 to 1.
fn covered(cover: f32, p: Vec2, seed: u32) -> f32 {
    if cover >= 1.0 {
        return 1.0;
    }
    // The noise keeps mostly to its middle, so its share of the land is
    // stretched to match `cover`.
    let field = noise(p, seed) * 0.7 + noise(p * 2.3, seed + 1) * 0.3;
    smooth((field - (0.76 - 0.52 * cover)) / 0.14)
}

/// Dunes across the wind: a gentle back, a sharp crest that wanders and
/// ends, and a steep lee face. No two stand equally high. Also how much of
/// the place is its sand.
fn dunes(shape: &Shape, p: Vec2, seed: u32) -> (f32, f32) {
    let flow = Vec2::from_array(shape.wind).normalize_or(Vec2::X);
    let length = (shape.length_m[0] + shape.length_m[1]) * 0.5;
    let uneven = (shape.length_m[1] - shape.length_m[0]) / length;
    let here = covered(shape.cover, p / (length * 4.5), seed + 5);
    if here <= 0.0 {
        return (0.0, 0.0);
    }
    let across = flow.perp_dot(p);
    let run = flow.dot(p)
        + length * (0.7 + 1.1 * uneven) * (noise(p / (length * 2.6), seed) - 0.5) * 2.0
        + length * 0.30 * (noise(p / (length * 0.9), seed + 1) - 0.5) * 2.0;
    let row = (run / length).floor();
    let phase = run / length - row;
    const CREST: f32 = 0.87;
    let ridge = if phase < CREST {
        let t = phase / CREST;
        t * t * (1.6 - 0.6 * t)
    } else {
        ((1.0 - phase) / (1.0 - CREST)).powf(1.15)
    };
    // A row's height rises and falls along it, so its crest breaks up into
    // single dunes. Both rows beside a trough reach 0 there.
    let along = noise(Vec2::new(across / (length * 1.3), row * 7.31), seed + 2);
    let along = smooth((along - 0.22) / 0.5);
    let tall = noise(p / (length * 3.1), seed + 3);
    let height = shape.height_m[0] + (shape.height_m[1] - shape.height_m[0]) * tall;
    let there = along * here;
    (
        height * ridge * there,
        smooth(ridge * 3.0) * smooth(there * 2.5),
    )
}

/// 0 along the lines of a net about `across` wide, up to 1 between them.
fn net(p: Vec2, across: f32, seed: u32) -> f32 {
    ((noise(p / across, seed) - 0.5).abs() * 3.2).min(1.0)
}

/// How far gullies cut back a rock's edge at `p`, in metres.
fn gullies(p: Vec2, seed: u32) -> f32 {
    let deep = |across: f32, seed: u32| (1.0 - net(p, across, seed)).powi(3);
    34.0 * deep(120.0, seed) + 17.0 * deep(56.0, seed + 1) + 7.0 * deep(27.0, seed + 2)
}

/// The height of flat-topped rock `into` metres from its foot, and how much
/// of the place is bare rock. First comes a slope of fallen rock, `slope_m`
/// wide, then a cliff, a ledge, and a second cliff up to the cap.
fn profile(p: Vec2, into: f32, slope_m: f32, high: f32, seed: u32) -> (f32, f32) {
    if into <= 0.0 {
        return (0.0, 0.0);
    }
    let fallen = 0.26 + 0.26 * noise(p / 260.0, seed);
    let ledge_at = 0.70 + 0.10 * noise(p / 190.0, seed + 1);
    let ledge_m = 6.0 + 26.0 * noise(p / 150.0, seed + 2);
    let up = into / slope_m;
    if up < 1.0 {
        let sand = noise(p / 74.0, seed + 3) * 0.45 + noise(p / 23.0, seed + 4) * 0.25;
        return (high * fallen * up.powf(1.3), smooth((up - sand) / 0.30));
    }
    let on = into - slope_m;
    let lower = (ledge_at - fallen) * smooth(on / 17.0);
    let upper = (1.0 - ledge_at) * smooth((on - 17.0 - ledge_m) / 12.0);
    (high * (fallen + lower + upper), 1.0)
}

/// The height of the cap: level as a whole, with steps and notches in it.
fn cap(shape: &Shape, p: Vec2, seed: u32) -> f32 {
    let [low, high] = shape.height_m;
    let step = |across: f32, from: f32, seed: u32| smooth((noise(p / across, seed) - from) / 0.03);
    let level = 0.35 * step(1500.0, 0.42, seed) + 0.65 * step(620.0, 0.36, seed + 1);
    low + (high - low) * level
        - 9.0 * step(230.0, 0.62, seed + 2)
        - 5.0 * step(96.0, 0.60, seed + 3)
        + 3.0 * (noise(p / 41.0, seed + 4) - 0.5)
}

/// A wall of rock from `inside` metres 0 on, that rain has cut into bays,
/// headlands and canyons.
fn wall(shape: &Shape, p: Vec2, seed: u32, inside: f32) -> (f32, f32) {
    if inside < -900.0 {
        return (0.0, 0.0);
    }
    let sway = |across: f32, most: f32, seed: u32| most * (noise(p / across, seed) - 0.5) * 2.0;
    let edge = inside
        + sway(1500.0, 480.0, seed)
        + sway(560.0, 250.0, seed + 1)
        + sway(210.0, 90.0, seed + 2)
        + sway(80.0, 26.0, seed + 3);
    // Canyons get narrower the farther they reach into the rock.
    let apart = (shape.length_m[0] + shape.length_m[1]) * 0.5;
    let open = 1.0 - shape.cover;
    let narrow = 1.0 - 0.65 * smooth(inside / 1900.0);
    let canyon = |across: f32, wide: f32, seed: u32| {
        (noise(p / across, seed) - 0.5).abs() * across * 1.5 - wide * narrow
    };
    let edge = edge
        .min(canyon(apart, 70.0 + 520.0 * open, seed + 4))
        .min(canyon(apart * 0.43, 26.0 + 190.0 * open, seed + 5));
    if edge <= 0.0 {
        return (0.0, 0.0);
    }
    let slope = 90.0 + 120.0 * noise(p / 430.0, seed + 6);
    profile(
        p,
        edge - gullies(p, seed + 7),
        slope,
        cap(shape, p, seed + 20),
        seed + 30,
    )
}

/// Single blocks and towers that have come loose from such a wall.
fn buttes(shape: &Shape, p: Vec2, seed: u32, inside: f32) -> (f32, f32) {
    if inside < 0.0 {
        return (0.0, 0.0);
    }
    let [narrow, wide] = shape.length_m;
    let cell_m = wide * 2.2;
    let cell = (p / cell_m).floor();
    let mut most = (0.0, 0.0);
    for i in 0..9 {
        let cell = cell + Vec2::new((i % 3) as f32 - 1.0, (i / 3) as f32 - 1.0);
        let any = |n: u32| noise(cell + 0.001, seed + 40 + n);
        if any(0) > shape.cover {
            continue;
        }
        let half = (narrow + (wide - narrow) * any(1).powi(2)) * 0.5;
        let way = p - (cell + 0.3 + 0.4 * Vec2::new(any(2), any(3))) * cell_m;
        let turned =
            Vec2::from_angle(any(4) * 3.1).rotate(way) * Vec2::new(1.0, 0.65 + 0.7 * any(5));
        let ragged = 0.62 + 0.76 * noise(p / (half * 0.8), seed + 50);
        let into = half * ragged - turned.length();
        if into <= 0.0 {
            continue;
        }
        let [low, high] = shape.height_m;
        let tall = low + (high - low) * any(6);
        let cut = gullies(p, seed + 7) * (half / 160.0).min(0.6);
        let made = profile(p, into - cut, half * 0.42, tall, seed + 60);
        if made.0 > most.0 {
            most = made;
        }
    }
    most
}

pub fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A smooth field of random numbers from 0 to 1, one for each unit.
pub fn noise(p: Vec2, seed: u32) -> f32 {
    let cell = p.floor();
    let t = p - cell;
    let t = t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let (x, y) = (cell.x as i32, cell.y as i32);
    let at = |dx: i32, dy: i32| {
        let mut h = (x + dx) as u32;
        h = h.wrapping_mul(0x9e37_79b1) ^ ((y + dy) as u32).wrapping_mul(0x85eb_ca77);
        h ^= seed.wrapping_mul(0xc2b2_ae3d);
        h = (h ^ (h >> 15)).wrapping_mul(0x2c1b_3c6d);
        h = (h ^ (h >> 12)).wrapping_mul(0x297a_2d39);
        (h ^ (h >> 15)) as f32 / u32::MAX as f32
    };
    let low = at(0, 0) + (at(1, 0) - at(0, 0)) * t.x;
    let high = at(0, 1) + (at(1, 1) - at(0, 1)) * t.x;
    low + (high - low) * t.y
}
