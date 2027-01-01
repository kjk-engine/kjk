//! What a player sees of a fault: the share of the garment's picture in which
//! something from below shows through the loose cloth.
//!
//! Each frame is drawn from four sides and from two raised places, about 256
//! dots high, with the triangles that the game draws. A leg that comes out of
//! the open front of a skirt also lies in front of the skirt in some views, and
//! that is no fault. So a spot counts only where the two surfaces cross each
//! other at its rim.

use glam::{Vec2, Vec3};
use image::{Rgb, RgbImage};
use loose::drape::Prop;

use crate::cast::Cast;
use crate::measure::COLOURS;
use crate::overlap::Overlap;
use crate::sheets::{Leaves, Sheets, Wrong};
use crate::surface;

/// The size of a dot in metres. A person of 1.8 m is about 230 dots high.
pub const DOT: f32 = 2.0 / 256.0;

/// The width and the height of a picture in dots.
pub const SIZE: usize = 336;

/// The largest share of the garment's picture that may show something else. More than this is a
/// fault, and a fault lasts as long as the frames in a row that have it.
pub const LIMIT: f32 = 0.001;

/// A fault that lasts less than this may be larger, in seconds. `cloth_check.py` has the limit.
pub const BRIEF: f64 = 0.1;

/// Something that lies farther in front of the cloth than this did not come
/// through it at this dot, in metres.
const NEAR: f32 = 0.12;

/// Two dots next to each other show the same surface when their depths differ
/// by less than this, in metres.
pub const SAME: f32 = 0.030;

/// Cloth between an arm or a weapon and the body has no room when the two are closer to
/// each other than this, in metres. The arm then sinks into the cloth there.
const PRESSED: f32 = 0.010;

/// Cloth this deep below the floor is hidden by it, in metres.
const SUNK: f32 = 0.0015;

/// The height of the floor in the clips, in metres. Some landings put a part of the body
/// itself below it.
const GROUND: f32 = 0.0;

/// The ways from the body to the viewer: four sides, two raised ones, and then the four
/// directions between the sides. The first `SQUARE` of them count alone too, because a fault
/// that shows from the front counts less when more views look at something else.
const SQUARE: usize = 6;
fn views() -> [Vec3; 10] {
    let raised = |x: f32, y: f32| Vec3::new(x, y, 1.0).normalize();
    let between = |x: f32, y: f32| Vec3::new(x, y, 0.0).normalize();
    [
        Vec3::Y,
        Vec3::X,
        Vec3::NEG_Y,
        Vec3::NEG_X,
        raised(0.9, 0.9),
        raised(-0.9, -0.9),
        between(1.0, 1.0),
        between(1.0, -1.0),
        between(-1.0, -1.0),
        between(-1.0, 1.0),
    ]
}

/// What a triangle belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The skin or a garment that the body alone carries: the trunk, the arms
    /// and the legs, as in `loose::drape`. The second number has a bit for each guide that it
    /// lies on top of, as a belt under a coat lies on top of the skirt.
    Body(u8, u8),
    /// The outer side of a loose part, by the number of its guide.
    Outer(u8),
    /// The lining of a loose part.
    Lining(u8),
    /// Something that lies on top of the cloth, such as a belt.
    Above,
}

/// One mesh of the picture.
pub struct Mesh {
    /// Its place in the list of posed meshes.
    pub mesh: usize,
    pub triangles: Vec<([u32; 3], Kind)>,
    /// Whether it belongs to the garment.
    pub garment: bool,
}

/// The loose parts of a garment, as the measure needs them.
pub struct Eyes {
    pub meshes: Vec<Mesh>,
    /// For each guide, the arm that goes through it. 0 for all others.
    pub arm: Vec<u8>,
    /// For each guide, the guides that lie below it.
    pub over: Vec<Vec<u8>>,
    /// Whether each guide hangs around the hips, below the chest (`BEYOND`).
    skirt: Vec<bool>,
    /// For each mesh, whether each of its triangles is loose cloth with a belt on top of it.
    under: Vec<Vec<bool>>,
    pub sheets: Sheets,
    overlap: Overlap,
}

/// The dots of some views together.
#[derive(Debug, Clone, Copy, Default)]
struct Dots {
    /// The dots with a fault, and the dots of the garment.
    faults: usize,
    garment: usize,
    /// The dots with a fault above the floor when the body beyond the upper edge of a skirt
    /// counts as an arm does (`Look::second`).
    second: usize,
    /// The dots with cloth over a belt (`Look::over_belt`).
    belt: usize,
    /// The dots with a fault where the skin that shows lies below the floor. The floor hides
    /// this skin in the game.
    hidden: usize,
    /// The dots with an inner side outside, those with a sheet that comes through its cover,
    /// and those of them without a fault from below.
    inner: usize,
    sheets: usize,
    more: usize,
    /// All dots with an inner side outside, also where nobody sees it.
    any_inner: usize,
    /// The dots where the cloth comes through itself (`Look::folds`).
    folds: usize,
}

impl Dots {
    fn part(&self, dots: usize) -> f32 {
        dots as f32 / self.garment.max(1) as f32
    }
}

/// What one frame shows.
#[derive(Debug, Clone, Default)]
pub struct Look {
    /// What the first `SQUARE` views see, and what all views see. The larger share counts.
    dots: [Dots; 2],
    /// The largest connected spot, in dots.
    pub spot: usize,
    /// The view with the most faults.
    pub view: usize,
    /// What shows through there.
    pub what: String,
    /// The dots with a fault by what shows there and by how far it lies in front of the
    /// cloth (`GAPS`).
    pub sorts: Sorts,
    /// The spots with the view that shows them.
    spots: Vec<(usize, Spot)>,
}

/// Connected dots with a fault.
#[derive(Debug, Clone)]
struct Spot {
    /// The guide, and what shows there.
    guide: usize,
    what: u16,
    /// The dots that no other spot has.
    dots: Vec<u32>,
    /// Where the cloth and the other thing cross each other at the edge of the spot.
    places: Vec<Vec3>,
}

/// The depths of the faults, in metres: up to 5 mm, 10 mm, 20 mm, 45 mm, and more.
const GAPS: [f32; 4] = [0.005, 0.010, 0.020, 0.045];

/// For the trunk, the arms, the legs, a weapon, the floor and other cloth, the number of
/// dots at each depth.
pub type Sorts = [[u32; 5]; 6];
pub const SORTS: [&str; 6] = ["trunk", "arms", "legs", "weapon", "floor", "cloth"];

fn sort(what: u16) -> usize {
    match what {
        WEAPON => 3,
        FLOOR => 4,
        k if k >= CLOTH => 5,
        k => [0, 1, 1, 2, 2][usize::from(k.saturating_sub(BODY)).min(4)],
    }
}

impl Look {
    fn most(&self, get: impl Fn(&Dots) -> usize) -> f32 {
        let [square, all] = self.dots.map(|dots| dots.part(get(&dots)));
        square.max(all)
    }

    pub fn share(&self) -> f32 {
        self.most(|dots| dots.faults)
    }

    /// The share of the inner side, of sheets that come through others, and of all faults.
    /// The last number also counts the inner side where nobody sees it.
    pub fn layers(&self) -> [f32; 4] {
        [
            self.most(|dots| dots.inner),
            self.most(|dots| dots.sheets),
            self.most(|dots| dots.faults + dots.more),
            self.most(|dots| dots.any_inner),
        ]
    }

    /// The same as `share_above_floor`, but the body beyond the upper edge of a skirt counts as
    /// an arm does: it may lie in front of the skirt, and where the two cross, the smaller side
    /// is the wrong one. This number is only printed. It does not decide whether a run passes.
    pub fn second(&self) -> f32 {
        self.most(|dots| dots.second)
    }

    /// The largest share of cloth that lies below a belt at rest and is seen in front of it. This
    /// number is only printed. A skirt that bulges beside the belt in a flip counts here too.
    pub fn over_belt(&self) -> f32 {
        self.most(|dots| dots.belt)
    }

    /// The share of the inner side that is seen through the outer side of the same cloth, as a
    /// hole with a torn edge (`Sheets::folds`). This number is only printed.
    pub fn folds(&self) -> f32 {
        self.most(|dots| dots.folds)
    }

    /// The same without the skin below the floor.
    pub fn share_above_floor(&self) -> f32 {
        self.most(|dots| dots.faults - dots.hidden)
    }
}

/// Nothing is drawn at a dot.
const NONE: u16 = 0;

/// A picture that only knows how close something is and what it is.
struct Layer {
    depth: Vec<f32>,
    what: Vec<u16>,
}

impl Layer {
    fn new() -> Layer {
        Layer {
            depth: vec![f32::MIN; SIZE * SIZE],
            what: vec![NONE; SIZE * SIZE],
        }
    }

    fn clear(&mut self) {
        self.depth.fill(f32::MIN);
        self.what.fill(NONE);
    }
}

/// Goes through the dots of a triangle. `p` has the places in dots and the
/// depth in metres.
#[inline]
pub fn fill([a, b, c]: [Vec3; 3], mut dot: impl FnMut(usize, f32, [f32; 3])) {
    let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
    if area.abs() < 1e-9 {
        return;
    }
    let most = SIZE as f32 - 1.0;
    let low = a.min(b).min(c);
    let high = a.max(b).max(c);
    let (x0, x1) = (
        (low.x - 0.5).ceil().max(0.0),
        (high.x - 0.5).floor().min(most),
    );
    let (y0, y1) = (
        (low.y - 0.5).ceil().max(0.0),
        (high.y - 0.5).floor().min(most),
    );
    if x0 > x1 || y0 > y1 {
        return;
    }
    let per = 1.0 / area;
    for y in y0 as usize..=y1 as usize {
        for x in x0 as usize..=x1 as usize {
            let (px, py) = (x as f32 + 0.5 - a.x, y as f32 + 0.5 - a.y);
            let v = (px * (c.y - a.y) - py * (c.x - a.x)) * per;
            let w = ((b.x - a.x) * py - (b.y - a.y) * px) * per;
            let u = 1.0 - v - w;
            if u >= 0.0 && v >= 0.0 && w >= 0.0 {
                dot(y * SIZE + x, a.z * u + b.z * v + c.z * w, [u, v, w]);
            }
        }
    }
}

/// The dots beside a dot.
fn around(at: usize) -> impl Iterator<Item = usize> {
    let (x, y) = ((at % SIZE) as i32, (at / SIZE) as i32);
    let inside = 0..SIZE as i32;
    ([(1, 0), (-1, 0), (0, 1), (0, -1)].into_iter())
        .map(move |(dx, dy)| (x + dx, y + dy))
        .filter(move |(x, y)| inside.contains(x) && inside.contains(y))
        .map(|(x, y)| y as usize * SIZE + x as usize)
}

/// The view of one side.
pub struct Side {
    way: Vec3,
    across: Vec3,
    up: Vec3,
    middle: Vec3,
}

impl Side {
    fn new(way: Vec3, middle: Vec3) -> Side {
        let across = Vec3::Z.cross(way).normalize();
        Side {
            way,
            across,
            up: way.cross(across),
            middle,
        }
    }

    #[inline]
    pub fn at(&self, p: Vec3) -> Vec3 {
        let d = p - self.middle;
        let half = SIZE as f32 / 2.0;
        Vec3::new(
            half + d.dot(self.across) / DOT,
            half - d.dot(self.up) / DOT,
            d.dot(self.way),
        )
    }

    /// The place of what lies at a dot at this depth.
    #[inline]
    fn place(&self, at: usize, depth: f32) -> Vec3 {
        let half = SIZE as f32 / 2.0;
        let across = ((at % SIZE) as f32 + 0.5 - half) * DOT;
        let up = (half - (at / SIZE) as f32 - 0.5) * DOT;
        self.middle + self.across * across + self.up * up + self.way * depth
    }

    /// The height of what lies at a dot at this depth, in metres.
    #[inline]
    fn height(&self, at: usize, depth: f32) -> f32 {
        self.place(at, depth).z
    }
}

/// A weapon as a tube with eight sides.
fn tube([a, b]: [Vec3; 2], radius: f32) -> Vec<[Vec3; 3]> {
    let along = (b - a).normalize_or(Vec3::Z);
    let (x, y) = along.any_orthonormal_pair();
    let ring = |end: Vec3, k: usize| {
        let turn = Vec2::from_angle(k as f32 * std::f32::consts::FRAC_PI_4);
        end + (x * turn.x + y * turn.y) * radius
    };
    (0..8)
        .flat_map(|k| {
            let [p, q, r, s] = [ring(a, k), ring(a, k + 1), ring(b, k), ring(b, k + 1)];
            [[p, q, r], [q, s, r], [a, q, p], [b, r, s]]
        })
        .collect()
}

/// A weapon in the world.
pub struct Weapon {
    pub ends: [Vec3; 2],
    pub radius: f32,
}

impl Weapon {
    /// Where a weapon is when its node is at `world`.
    pub fn at(prop: &Prop, world: glam::Affine3A) -> Weapon {
        Weapon {
            ends: prop.ends.map(|p| world.transform_point3(p)),
            radius: prop.radius,
        }
    }
}

/// The pictures of one side that are used again from frame to frame.
pub struct Paper {
    /// The nearest thing that is no loose cloth, its kind and whether it belongs to
    /// the garment.
    body: Layer,
    /// The trunk and the legs alone.
    flesh: Layer,
    /// The nearest thing on top of the cloth.
    above: Layer,
    cloth: Vec<Layer>,
    seen: Vec<u8>,
    list: Vec<u32>,
    /// The dots with loose cloth.
    dots: Vec<u32>,
    pub fault: Vec<bool>,
    /// The same for `Look::second`, and the number of these dots above the floor.
    second: Vec<bool>,
    seconds: usize,
    /// The dots with cloth over a belt (`Look::over_belt`). They are not faults.
    pub belt: Vec<bool>,
    pub sorts: Sorts,
    /// The dots with a fault where the skin lies below the floor (`Look::hidden`).
    hidden: usize,
    leaves: Leaves,
    spots: Vec<Spot>,
}

impl Paper {
    pub fn new(guides: usize) -> Paper {
        Paper {
            body: Layer::new(),
            flesh: Layer::new(),
            above: Layer::new(),
            cloth: (0..guides).map(|_| Layer::new()).collect(),
            seen: vec![0; SIZE * SIZE],
            list: Vec::new(),
            dots: Vec::new(),
            fault: vec![false; SIZE * SIZE],
            second: vec![false; SIZE * SIZE],
            seconds: 0,
            belt: vec![false; SIZE * SIZE],
            sorts: Sorts::default(),
            hidden: 0,
            leaves: Leaves::new(),
            spots: Vec::new(),
        }
    }
}

const GARMENT: u16 = 0x100;
/// The body has this bit for the first guide that it lies on top of, and the next bits for
/// the next guides.
const ON_TOP: u16 = 0x200;
/// How many guides have such a bit.
const ON_TOP_OF: usize = 6;
/// The bit after those: the body here lies higher at rest than the upper edges of all skirts, so
/// a skirt can never cover it. It can only lie against the outer side of the skirt.
const BEYOND: u16 = ON_TOP << ON_TOP_OF;
/// How far above the edge that begins, in metres.
const ABOVE_EDGE: f32 = 0.05;
const WEAPON: u16 = 40;
const FLOOR: u16 = 41;
/// The body beyond the upper edge of a skirt, for `Look::second`.
const CHEST: u16 = 42;
/// How a layer of cloth marks a dot: another side of it, its outer side towards the viewer, and the
/// same where a belt lies on it at rest.
const LINED: u16 = 1;
const FACES: u16 = 2;
const UNDER: u16 = 3;
/// A belt lies at most this far above the cloth below it at rest, in metres.
const BELT: f32 = 0.05;
/// Other cloth is `CLOTH` and the number of its guide.
const CLOTH: u16 = 50;
/// The kinds of the body are 1 and more.
const BODY: u16 = 1;

fn told(guide: usize, what: u16, names: &[String]) -> String {
    let cloth = names.get(guide).map_or("cloth", String::as_str);
    format!("{} through {cloth}", name(what))
}

fn name(what: u16) -> String {
    match what & 0xff {
        WEAPON => "a weapon".into(),
        FLOOR => "the floor".into(),
        k if k >= CLOTH => format!("guide {}", k - CLOTH),
        k => [
            "the trunk",
            "the left arm",
            "the right arm",
            "the left leg",
            "the right leg",
        ]
        .get(usize::from(k.saturating_sub(BODY)))
        .copied()
        .unwrap_or("the body")
        .into(),
    }
}

impl Eyes {
    /// Sorts the triangles that the game draws on the dressed body. `used` are the
    /// meshes that count, and `worn` tells which of them belong to an outfit.
    pub fn new(cast: &Cast, used: &[usize], worn: impl Fn(usize) -> bool) -> Option<Eyes> {
        let pattern = &cast.model.garments.as_ref()?.pattern;
        let (mut arm, mut over) = (Vec::new(), Vec::new());
        for (below, own) in pattern.layers() {
            arm.push(own.unwrap_or(0) as u8);
            over.push(below.iter().map(|&k| k as u8).collect());
        }
        let outside: Vec<Vec<(Vec3, Vec3)>> = (0..arm.len())
            .map(|guide| pattern.outside(guide).collect())
            .collect();
        let mut meshes: Vec<Mesh> = (used.iter())
            .map(|&mesh| {
                let own = &cast.ir.meshes[mesh];
                let place = |k: u32| Vec3::from_array(own.positions[k as usize]);
                let normal = |k: u32| Vec3::from_array(own.normals[k as usize]);
                // How much each guide carries each point of this mesh.
                let shares: Vec<(usize, &[f32])> = (cast.guides.iter().enumerate())
                    .filter_map(|(guide, all)| Some((guide, all.share_of(mesh)?)))
                    .collect();
                // The cloth of the other guides lies over this mesh.
                let covered = shares.len() < cast.guides.len();
                let limb_of = |k: u32| {
                    let Some(skin) = &own.skin else { return 0 };
                    let weights = skin.vertex_weights[k as usize];
                    let most = (0..4).max_by(|&a, &b| weights[a].total_cmp(&weights[b]));
                    let joint = skin.vertex_joints[k as usize][most.unwrap_or(0)];
                    surface::limb_of(&cast.ir, skin.joints[usize::from(joint)])
                };
                let triangles = (cast.drawn[mesh].iter())
                    .map(|&[a, b, c]| {
                        let face = (place(b) - place(a)).cross(place(c) - place(a));
                        let out = normal(a) + normal(b) + normal(c);
                        let t = if face.dot(out) < 0.0 {
                            [a, c, b]
                        } else {
                            [a, b, c]
                        };
                        let most = (shares.iter())
                            .map(|(guide, share)| {
                                (
                                    *guide,
                                    t.iter().map(|&k| share[k as usize]).fold(-1.0, f32::max),
                                )
                            })
                            .max_by(|a, b| a.1.total_cmp(&b.1));
                        // The guides that this triangle lies on top of, one bit for each.
                        let on_top = |t: &[u32; 3]| -> u8 {
                            (shares.iter())
                                .filter(|(guide, _)| *guide < ON_TOP_OF)
                                .filter(|(_, share)| t.iter().all(|&k| share[k as usize] < 0.0))
                                .map(|(guide, _)| 1 << guide)
                                .sum()
                        };
                        let kind = match most {
                            Some((_, share)) if share < 0.0 && !covered => Kind::Above,
                            Some((guide, share)) if share > 0.0 => {
                                let middle = (place(a) + place(b) + place(c)) / 3.0;
                                let near = (outside[guide].iter()).min_by(|a, b| {
                                    let far = |x: &(Vec3, Vec3)| x.0.distance_squared(middle);
                                    far(a).total_cmp(&far(b))
                                });
                                match near.is_some_and(|x| x.1.dot(out) > 0.0) {
                                    true => Kind::Outer(guide as u8),
                                    false => Kind::Lining(guide as u8),
                                }
                            }
                            _ => Kind::Body(limb_of(a), on_top(&t)),
                        };
                        (t, kind)
                    })
                    .collect();
                Mesh {
                    mesh,
                    triangles,
                    garment: worn(mesh),
                }
            })
            .collect();
        // A skirt hangs from below the arms. The skin of the arms begins at the shoulders.
        let at_rest = |mesh: usize, k: u32| cast.ir.meshes[mesh].positions[k as usize][2];
        let shoulders = (meshes.iter())
            .flat_map(|own| own.triangles.iter().map(move |t| (own.mesh, t)))
            .filter(|(_, (_, kind))| matches!(kind, Kind::Body(1 | 2, _)))
            .flat_map(|(mesh, (t, _))| t.map(|k| at_rest(mesh, k)))
            .fold(f32::MIN, f32::max);
        let edges: Vec<f32> = (outside.iter())
            .map(|own| own.iter().fold(f32::MIN, |high, (p, _)| high.max(p.z)))
            .collect();
        let skirt: Vec<bool> = (edges.iter().zip(&arm))
            .map(|(&edge, &arm)| arm == 0 && edge < shoulders - 0.15)
            .collect();
        let edge = (edges.iter().zip(&skirt))
            .filter(|(_, skirt)| **skirt)
            .fold(f32::MAX, |edge, (own, _)| match edge {
                f32::MAX => *own,
                _ => edge.max(*own),
            });
        for own in &mut meshes {
            for (t, kind) in &mut own.triangles {
                if let Kind::Body(0, bits) = kind {
                    let low = t
                        .map(|k| at_rest(own.mesh, k))
                        .into_iter()
                        .fold(f32::MAX, f32::min);
                    if low > edge + ABOVE_EDGE {
                        *bits |= (BEYOND / ON_TOP) as u8;
                    }
                }
            }
        }
        let overlap = Overlap::new(&meshes, |mesh, k| {
            Vec3::from_array(cast.ir.meshes[mesh].positions[k as usize])
        });
        // The head comes after all meshes of the body.
        if let Some(head) = &cast.head {
            let bits = if edge < f32::MAX {
                (BEYOND / ON_TOP) as u8
            } else {
                0
            };
            let triangles = head.triangles.iter().map(|t| (*t, Kind::Body(0, bits)));
            meshes.push(Mesh {
                mesh: cast.ir.meshes.len(),
                triangles: triangles.collect(),
                garment: false,
            });
        }
        let sheets = Sheets::new(&meshes, |mesh, k| {
            Vec3::from_array(cast.ir.meshes[mesh].positions[k as usize])
        });
        let under = (meshes.iter())
            .map(|own| {
                below_belts(&meshes, own, |mesh, k| {
                    Vec3::from_array(cast.ir.meshes[mesh].positions[k as usize])
                })
            })
            .collect();
        Some(Eyes {
            meshes,
            arm,
            over,
            skirt,
            under,
            sheets,
            overlap,
        })
    }

    /// Looks at a frame. `posed` has the points of each mesh, and `floor` is the
    /// height of the floor.
    pub fn look(
        &self,
        paper: &mut Paper,
        posed: &[Vec<(Vec3, Vec3)>],
        weapons: &[Weapon],
        (middle, floor): (Vec3, f32),
        names: &[String],
    ) -> Look {
        let mut out = Look::default();
        let mut most = 0;
        paper.sorts = Sorts::default();
        paper.hidden = 0;
        for (number, way) in views().into_iter().enumerate() {
            let side = Side::new(way, middle);
            let (faults, garment, spot, what) = self.side(paper, posed, weapons, &side, floor);
            out.spots
                .extend(paper.spots.drain(..).map(|spot| (number, spot)));
            out.spot = out.spot.max(spot);
            let [inner, sheets, any, more] = self.leaves(paper, posed, &side);
            let Paper {
                body,
                above,
                leaves,
                ..
            } = &mut *paper;
            let hidden = |at: usize| body.depth[at].max(above.depth[at]);
            let folds = self.sheets.folds(leaves, posed, &side, hidden);
            let [square, all] = &mut out.dots;
            all.folds += folds;
            all.faults += faults;
            all.garment += garment;
            all.second += paper.seconds;
            all.belt += paper.belt.iter().filter(|over| **over).count();
            all.hidden = paper.hidden;
            all.any_inner += any;
            (all.inner, all.sheets) = (all.inner + inner, all.sheets + sheets);
            all.more += more;
            if number + 1 == SQUARE {
                *square = *all;
            }
            if faults > most {
                most = faults;
                out.view = number;
                out.what = told(what.0, what.1, names);
            }
        }
        out.sorts = paper.sorts;
        out
    }

    /// The same as `Look::share`, but without the spots where the body of the clip overlaps
    /// itself. It also tells what shows in the largest spot that is left.
    pub fn without_overlaps(
        &self,
        look: &Look,
        posed: &[Vec<(Vec3, Vec3)>],
        names: &[String],
    ) -> (f32, String) {
        let mut dots = look.dots;
        // The floor has dots too, but no spots.
        let mut floor = dots[1].faults;
        let mut most: Option<&Spot> = None;
        for (view, spot) in &look.spots {
            floor -= spot.dots.len();
            if self.is_overlap(spot, posed) {
                dots[1].faults -= spot.dots.len();
                if *view < SQUARE {
                    dots[0].faults -= spot.dots.len();
                }
            } else if most.is_none_or(|most| spot.dots.len() > most.dots.len()) {
                most = Some(spot);
            }
        }
        let [square, all] = dots.map(|dots| dots.part(dots.faults));
        let (guide, what) = (most.filter(|spot| spot.dots.len() >= floor))
            .map_or((0, FLOOR), |spot| (spot.guide, spot.what));
        (square.max(all), told(guide, what, names))
    }

    /// Whether a spot shows the body where the clip puts two of its parts into each other.
    fn is_overlap(&self, spot: &Spot, posed: &[Vec<(Vec3, Vec3)>]) -> bool {
        let body = (BODY..WEAPON).contains(&spot.what) || spot.what == CHEST;
        body && self.overlap.explains(posed, &spot.places)
    }

    /// Counts the dots where layers of the cloth come through each other, after `side` has
    /// drawn the same view. The last number leaves out the dots with another fault.
    fn leaves(&self, paper: &mut Paper, posed: &[Vec<(Vec3, Vec3)>], side: &Side) -> [usize; 4] {
        let (body, above) = (&paper.body.depth, &paper.above.depth);
        let hidden = |at: usize| body[at].max(above[at]);
        let [inner, sheets, any] = (self.sheets).look(&mut paper.leaves, posed, side, hidden);
        let more = (paper.leaves.wrong.iter().zip(&paper.fault))
            .filter(|(wrong, fault)| matches!(wrong, Wrong::Inner | Wrong::Sheet) && !**fault)
            .count();
        [inner, sheets, any, more]
    }

    /// Draws one side and counts its faults, the dots of the garment and the largest
    /// spot. It also tells which guide has the largest spot, and what came through.
    fn side(
        &self,
        paper: &mut Paper,
        posed: &[Vec<(Vec3, Vec3)>],
        weapons: &[Weapon],
        side: &Side,
        floor: f32,
    ) -> (usize, usize, usize, (usize, u16)) {
        paper.body.clear();
        paper.flesh.clear();
        paper.above.clear();
        paper.cloth.iter_mut().for_each(Layer::clear);
        paper.fault.fill(false);
        paper.belt.fill(false);
        paper.spots.clear();
        let before = paper.hidden;
        let mut flat: Vec<Vec3> = Vec::new();
        for (mesh, under) in self.meshes.iter().zip(&self.under) {
            flat.clear();
            flat.extend(posed[mesh.mesh].iter().map(|(p, _)| side.at(*p)));
            let own = if mesh.garment { GARMENT } else { 0 };
            for (&(t, kind), &under) in mesh.triangles.iter().zip(under) {
                let p = t.map(|k| flat[k as usize]);
                if matches!(kind, Kind::Body(0 | 3 | 4, _)) {
                    fill(p, |at, z, _| {
                        paper.flesh.depth[at] = z.max(paper.flesh.depth[at])
                    });
                }
                let (layer, what) = match kind {
                    Kind::Body(limb, on_top) => (
                        &mut paper.body,
                        BODY + u16::from(limb) + own + u16::from(on_top) * ON_TOP,
                    ),
                    Kind::Above => (&mut paper.above, own + 1),
                    Kind::Outer(guide) | Kind::Lining(guide) => {
                        // The outer side counts only where it faces the viewer. Y goes down
                        // in the picture, so a triangle that faces the viewer has an area
                        // below 0.
                        let area = (p[1].x - p[0].x) * (p[2].y - p[0].y)
                            - (p[1].y - p[0].y) * (p[2].x - p[0].x);
                        let faces = matches!(kind, Kind::Outer(_)) && area < 0.0;
                        (
                            &mut paper.cloth[usize::from(guide)],
                            match (faces, under) {
                                (false, _) => LINED,
                                (true, false) => FACES,
                                (true, true) => UNDER,
                            },
                        )
                    }
                };
                fill(p, |at, z, _| {
                    if z > layer.depth[at] {
                        (layer.depth[at], layer.what[at]) = (z, what);
                    }
                });
            }
        }
        for weapon in weapons {
            for t in tube(weapon.ends, weapon.radius) {
                fill(t.map(|p| side.at(p)), |at, z, _| {
                    if z > paper.body.depth[at] {
                        (paper.body.depth[at], paper.body.what[at]) = (z, WEAPON);
                    }
                });
            }
        }
        let (mut faults, mut garment, mut spot, mut worst) = (0, 0, 0, (0, NONE));
        paper.dots.clear();
        for at in 0..SIZE * SIZE {
            let cloth = (paper.cloth.iter()).fold(f32::MIN, |far, layer| far.max(layer.depth[at]));
            if cloth > f32::MIN {
                paper.dots.push(at as u32);
            }
            let above = paper.above.depth[at];
            let own = cloth.max(above) > paper.body.depth[at] || paper.body.what[at] & GARMENT != 0;
            garment += usize::from(
                own && (cloth > f32::MIN || above > f32::MIN || paper.body.what[at] != NONE),
            );
        }
        let mut chest = false;
        for guide in 0..paper.cloth.len() {
            let found = self.crossed(paper, guide, side, false);
            faults += found.0;
            chest |= found.3;
            if found.1 > spot {
                (spot, worst) = (found.1, (guide, found.2));
            }
        }
        // The second number differs only where the chest meets a skirt.
        if chest {
            paper.second.fill(false);
            paper.seconds = 0;
            for guide in 0..paper.cloth.len() {
                self.crossed(paper, guide, side, true);
            }
        } else {
            let Paper { fault, second, .. } = paper;
            second.copy_from_slice(fault);
            paper.seconds = faults - (paper.hidden - before);
        }
        // The floor hides cloth that is below it.
        if side.way.z > 0.1 {
            let mut hidden = 0;
            for at in paper.dots.iter().map(|&at| at as usize) {
                let front = (paper.cloth.iter()).fold(f32::MIN, |far, l| far.max(l.depth[at]));
                if front < paper.body.depth[at] || (paper.fault[at] && paper.second[at]) {
                    continue;
                }
                let height = side.height(at, front);
                if height < floor - SUNK {
                    paper.seconds += usize::from(!std::mem::replace(&mut paper.second[at], true));
                    if paper.fault[at] {
                        continue;
                    }
                    let row = GAPS.iter().filter(|&&most| floor - height > most).count();
                    paper.sorts[4][row] += 1;
                    paper.fault[at] = true;
                    hidden += 1;
                }
            }
            faults += hidden;
            if hidden > spot {
                (spot, worst) = (hidden, (0, FLOOR));
            }
        }
        (faults, garment, spot, worst)
    }

    /// The faults of one guide: how many dots they have, the largest spot, what shows there, and
    /// whether the body beyond the upper edge of this skirt lies close to it. With `second`, that
    /// body counts as an arm does, and only the numbers for `Look::second` change.
    fn crossed(
        &self,
        paper: &mut Paper,
        guide: usize,
        side: &Side,
        second: bool,
    ) -> (usize, usize, u16, bool) {
        /// The other thing lies in front of the cloth, or behind it, or the dot does not
        /// matter.
        const FRONT: u8 = 1;
        const BEHIND: u8 = 2;
        const DONE: u8 = 4;
        let below = |other: usize| self.over[guide].contains(&(other as u8));
        let own_arm = self.arm[guide];
        let Paper {
            body,
            flesh,
            above,
            cloth,
            seen,
            list,
            dots,
            fault,
            sorts,
            hidden: below_floor,
            belt: over_belt,
            second: other_fault,
            seconds,
            spots,
            ..
        } = paper;
        let fault = if second { other_fault } else { fault };
        let skirt = self.skirt[guide];
        // The nearest thing beside this cloth at a dot.
        let other = |at: usize| -> (f32, u16) {
            let mut best = (body.depth[at], body.what[at] & 0xff);
            if second && skirt && body.what[at] & BEYOND != 0 {
                best.1 = CHEST;
            }
            // A belt under a coat lies on top of the skirt.
            if guide < ON_TOP_OF && body.what[at] & (ON_TOP << guide) != 0 {
                best.1 = NONE;
            }
            for (k, layer) in cloth.iter().enumerate() {
                if k != guide && layer.depth[at] > best.0 {
                    best = (layer.depth[at], CLOTH + k as u16);
                }
            }
            if above.depth[at] > best.0 {
                best = (above.depth[at], NONE);
            }
            best
        };
        let own = &cloth[guide];
        // The depth of the nearest belt on this cloth at a dot.
        let belt = |at: usize| -> f32 {
            let below = guide < ON_TOP_OF && body.what[at] & (ON_TOP << guide) != 0;
            above.depth[at].max(if below { body.depth[at] } else { f32::MIN })
        };
        let mut chest = false;
        seen.fill(0);
        for at in dots.iter().map(|&at| at as usize) {
            if own.what[at] < FACES {
                continue;
            }
            // Cloth that belongs below a belt may cover the whole belt, so nothing has to cross here.
            if own.what[at] == UNDER {
                let gap = own.depth[at] - belt(at);
                over_belt[at] |= gap > 0.0 && gap < NEAR && own.depth[at] > other(at).0;
            }
            let (far, what) = other(at);
            // Cloth that lies over this one hides it, and this is right.
            let lies_over =
                what >= CLOTH && self.over[usize::from(what - CLOTH)].contains(&(guide as u8));
            let gap = far - own.depth[at];
            if what != NONE && !lies_over && gap.abs() < NEAR {
                seen[at] = if gap > 0.0 { FRONT } else { BEHIND };
                chest |= skirt && body.what[at] & BEYOND != 0;
            }
        }
        // What belongs below the cloth, so that all of it counts that is in front.
        let is_below = |what: u16| match what {
            WEAPON | CHEST => false,
            k if k >= CLOTH => below(usize::from(k - CLOTH)),
            k => {
                let limb = k - BODY;
                if own_arm > 0 {
                    limb == u16::from(own_arm)
                } else {
                    limb == 0 || limb > 2
                }
            }
        };
        let (mut faults, mut spot, mut which) = (0, 0, NONE);
        // Whether two dots next to each other show the same two things.
        let same = |at: usize, to: usize| {
            let ((far, what), (there, thing)) = (other(at), other(to));
            (own.depth[at] - own.depth[to]).abs() < SAME
                && (far - there).abs() < SAME
                && is_below(what) == is_below(thing)
                && (what == CHEST) == (thing == CHEST)
        };
        // Goes over the connected dots of the same state, and gives a dot on the other
        // side of the place where the surfaces cross.
        let flood = |seen: &mut [u8], list: &mut Vec<u32>, start: usize| -> Option<usize> {
            let state = seen[start];
            let mut cross = None;
            list.clear();
            list.push(start as u32);
            seen[start] |= DONE;
            let mut next = 0;
            while let Some(&at) = list.get(next) {
                next += 1;
                let at = at as usize;
                for to in around(at) {
                    if seen[to] & 3 == 0 || !same(at, to) {
                        continue;
                    }
                    if seen[to] & 3 != state {
                        cross = Some(to);
                    } else if seen[to] & DONE == 0 {
                        seen[to] |= DONE;
                        list.push(to as u32);
                    }
                }
            }
            cross
        };
        for start in dots.iter().map(|&at| at as usize) {
            if seen[start] != FRONT {
                continue;
            }
            let Some(over) = flood(seen, list, start) else {
                continue;
            };
            let what = other(start).1;
            let mut found = std::mem::take(list);
            if !is_below(what) {
                // An arm or a weapon that lies in front of the cloth is right. The smaller of
                // the two parts is the one that is wrong.
                if seen[over] & DONE == 0 {
                    flood(seen, list, over);
                    if list.len() < found.len() {
                        std::mem::swap(list, &mut found);
                    }
                } else {
                    // The other part was counted with another spot already.
                    *list = found;
                    continue;
                }
            }
            let mut own_dots = Vec::new();
            for &at in &found {
                let at = at as usize;
                let hidden = own.depth[at] > other(at).0;
                let beside = !is_below(what) && what != CHEST;
                if hidden && beside && body.depth[at] - flesh.depth[at] < PRESSED {
                    continue;
                }
                if !std::mem::replace(&mut fault[at], true) {
                    faults += 1;
                    let (far, what) = other(at);
                    let skin = ((BODY..WEAPON).contains(&what) || what == CHEST) && !hidden;
                    let sunk = skin && side.height(at, far) < GROUND;
                    if second {
                        *seconds += usize::from(!sunk);
                        continue;
                    }
                    *below_floor += usize::from(sunk);
                    own_dots.push(at as u32);
                    let gap = (far - own.depth[at]).abs();
                    let row = GAPS.iter().filter(|&&most| gap > most).count();
                    sorts[sort(what)][row] += 1;
                }
            }
            if found.len() > spot {
                (spot, which) = (found.len(), what);
            }
            if !own_dots.is_empty() {
                // The line where the two cross goes between two dots.
                let gap = |at: usize| own.depth[at] - other(at).0;
                let place = |at: usize, to: usize| {
                    let part = gap(at) / (gap(at) - gap(to));
                    let ends = [at, to].map(|at| side.place(at, own.depth[at]));
                    ends[0].lerp(ends[1], part.clamp(0.0, 1.0))
                };
                let across = |at: usize, to: usize| {
                    seen[to] & 3 != 0 && (gap(at) < 0.0) != (gap(to) < 0.0) && same(at, to)
                };
                let places = (found.iter().map(|&at| at as usize))
                    .filter_map(|at| Some(place(at, around(at).find(|&to| across(at, to))?)));
                spots.push(Spot {
                    guide,
                    what,
                    dots: own_dots,
                    places: places.collect(),
                });
            }
            *list = found;
        }
        (faults, spot, which, chest)
    }

    /// Draws a frame from all sides, with the faults in red and with the spots that do not
    /// count in white, because the body overlaps itself there. Each dot of the measure is
    /// two dots wide.
    pub fn picture(
        &self,
        paper: &mut Paper,
        posed: &[Vec<(Vec3, Vec3)>],
        weapons: &[Weapon],
        (middle, floor): (Vec3, f32),
    ) -> RgbImage {
        let colours = |kind: Kind, garment: bool| match kind {
            Kind::Outer(guide) => COLOURS[usize::from(guide) % COLOURS.len()],
            Kind::Lining(_) => [150.0, 60.0, 150.0],
            Kind::Above => [60.0, 60.0, 70.0],
            Kind::Body(..) if garment => [92.0, 92.0, 104.0],
            Kind::Body(..) => [214.0, 160.0, 134.0],
        };
        const BIG: usize = 2;
        /// How many views stand side by side.
        const ROW: usize = 5;
        let mut out = RgbImage::from_pixel(
            (SIZE * ROW * BIG) as u32,
            (SIZE * 2 * BIG) as u32,
            Rgb([236, 236, 232]),
        );
        for (number, way) in views().into_iter().enumerate() {
            let side = Side::new(way, middle);
            self.side(paper, posed, weapons, &side, floor);
            self.leaves(paper, posed, &side);
            let mut free = vec![false; SIZE * SIZE];
            for spot in &paper.spots {
                if self.is_overlap(spot, posed) {
                    spot.dots.iter().for_each(|&at| free[at as usize] = true);
                }
            }
            let light = (way * 0.6 + side.across * 0.45 + Vec3::Z * 0.75).normalize();
            let mut depth = vec![f32::MIN; SIZE * SIZE];
            let mut paint = vec![[236u8, 236, 232]; SIZE * SIZE];
            let mut add = |p: [Vec3; 3], n: [Vec3; 3], colour: [f32; 3]| {
                fill(p.map(|p| side.at(p)), |at, z, [u, v, w]| {
                    if z > depth[at] {
                        depth[at] = z;
                        let n = (n[0] * u + n[1] * v + n[2] * w).normalize_or(way);
                        let shade = if n.dot(way) >= 0.0 {
                            0.30 + 0.75 * n.dot(light).max(0.0)
                        } else {
                            0.12 + 0.30 * (-n).dot(light).max(0.0)
                        };
                        paint[at] = colour.map(|x| (x * shade).clamp(0.0, 255.0) as u8);
                    }
                });
            };
            for mesh in &self.meshes {
                let points = &posed[mesh.mesh];
                for &(t, kind) in &mesh.triangles {
                    let all = t.map(|k| points[k as usize]);
                    add(
                        all.map(|x| x.0),
                        all.map(|x| x.1),
                        colours(kind, mesh.garment),
                    );
                }
            }
            for weapon in weapons {
                for t in tube(weapon.ends, weapon.radius) {
                    add(t, [way; 3], [90.0, 200.0, 230.0]);
                }
            }
            let (left, top) = (number % ROW * SIZE * BIG, number / ROW * SIZE * BIG);
            for y in 0..SIZE * BIG {
                for x in 0..SIZE * BIG {
                    let at = y / BIG * SIZE + x / BIG;
                    let colour = if free[at] {
                        [255, 255, 255]
                    } else if paper.second[at] {
                        [255, 0, 0]
                    } else if paper.fault[at] {
                        // Only the number that decides counts this dot.
                        [255, 200, 0]
                    } else {
                        match paper.leaves.wrong[at] {
                            Wrong::Nothing | Wrong::Hardly => paint[at],
                            Wrong::Inner => [0, 90, 255],
                            Wrong::Sheet => [0, 200, 60],
                        }
                    };
                    out.put_pixel((left + x) as u32, (top + y) as u32, Rgb(colour));
                }
            }
        }
        out
    }
}

/// Whether each triangle of the mesh `own` is loose cloth with a belt on top of it at rest. `place`
/// gives the points at rest.
fn below_belts(meshes: &[Mesh], own: &Mesh, place: impl Fn(usize, u32) -> Vec3) -> Vec<bool> {
    let mut out = vec![false; own.triangles.len()];
    let mut belts: [Option<Vec<[Vec3; 3]>>; ON_TOP_OF] = [const { None }; ON_TOP_OF];
    for ((t, kind), out) in own.triangles.iter().zip(&mut out) {
        let Kind::Outer(guide) = *kind else { continue };
        let Some(belts) = belts.get_mut(usize::from(guide)) else {
            continue;
        };
        // The head has no belt, and its points are not in the list of the meshes.
        let belts = belts.get_or_insert_with(|| {
            (meshes.iter().filter(|mesh| mesh.garment))
                .flat_map(|mesh| mesh.triangles.iter().map(move |t| (mesh.mesh, t)))
                .filter(|(_, (_, kind))| match kind {
                    Kind::Above => true,
                    Kind::Body(_, on_top) => on_top >> guide & 1 == 1,
                    _ => false,
                })
                .map(|(mesh, (t, _))| t.map(|k| place(mesh, k)))
                .collect()
        });
        let [a, b, c] = t.map(|k| place(own.mesh, k));
        let (middle, up) = ((a + b + c) / 3.0, (b - a).cross(c - a).normalize_or_zero());
        *out = belts.iter().any(|t| {
            // Where the line from the middle of the cloth outward goes through the belt.
            let [a, b, c] = t.map(|p| p - middle);
            let normal = (b - a).cross(c - a);
            let slope = normal.dot(up);
            if slope.abs() < 1e-12 {
                return false;
            }
            let far = normal.dot(a) / slope;
            let at = up * far;
            let side = |p: Vec3, q: Vec3| (q - p).cross(at - p).dot(normal);
            let sides = [side(a, b), side(b, c), side(c, a)];
            (0.0..BELT).contains(&far) && sides.iter().all(|s| *s >= 0.0)
        });
    }
    out
}
