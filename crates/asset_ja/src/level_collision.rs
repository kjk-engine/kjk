//! A Jedi Academy level's collision (`collision::Level`) and its walkable
//! floor, from the level's file (`fmt_ja::bsp`). Everything is in metres
//! (`collision::UNIT`).
//!
//! **Brushes.** The level keeps each solid as a brush: the planes that
//! bound it. kjk's level builder takes a solid as its corners, its faces
//! and its edges, so each brush is worked back into them. A corner is
//! where three of the brush's planes meet inside all the others. An edge
//! joins two corners that lie on two of the same planes. The corners are
//! worked out in `f64` with `+ - * /` alone, so every machine builds the
//! same level.
//!
//! A brush is level geometry when its shader's contents are solid. It
//! blocks players and creatures only when they are the player clip. A
//! brush of any other contents (water, fog, a trigger) is left out.
//!
//! **Moving parts.** A door's brushes (`movers`) belong to the door, as
//! a KOTOR door's walkmesh does: solid where the door is closed while it
//! is closed (state 0), and solid where it has moved to once it is open
//! (states 1 and 2). The door's number is the entity that owns them. Any
//! other part that moves (a lift, a wall a script switches) is solid
//! where it rests.
//!
//! **Curved surfaces.** The level keeps no brush for a curved surface.
//! The game builds its collision from the surface itself, and so does
//! this: the triangles the surface is drawn with (`level`), each a thin
//! solid, where the surface's shader is solid. The game cuts a curve for
//! collision by a rule of its own, so the two differ by up to the drawing
//! tolerance (`level::PATCH_TOLERANCE`).
//!
//! **The floor.** The triangles the navigation mesh is baked from
//! (`collision::nav`). They are the world's drawn flat and curved surfaces
//! whose shader is solid or the player clip, and which face up at all. The
//! level's compiler has already cut away what lies inside walls, which a
//! brush's own top face would still hold. The mesh keeps the triangles a
//! body can stand on, and steeper ones no taller than a step. A stair's
//! steps meet as edges along one line, which the mesh joins up to a step's
//! height apart (`NavMesh::build_stepped`). Models the compiler put into
//! the level are left out, because they have no collision. The tops of
//! brushes nobody sees (the player clip's, and tops never drawn) were
//! tried as floor too: on `t1_sour`, `kor1`, `vjun2` and `mp/ffa3` they
//! joined no waypoint more, and made the floor up to 17 times larger.
//!
//! A level's terrain is often drawn as triangles of any shape too: Hoth's
//! snow is a shader the level's compiler is told to turn into such
//! triangles, and its collision is the brushes it was made from.
//! So a triangle of that kind is floor where a solid brush lies right under
//! it (`ON_SOLID`). A model the compiler put into the level stands on the
//! floor, and its top is not over a brush, so it stays out.
//!
//! **The ground.** What a surface looks like underfoot (`collision::Ground`,
//! which footsteps sound by) comes from the material the compiler keeps
//! in each shader's surface flags (`ground_of`). A brush takes the ground
//! of its top side, and a curve or a floor triangle the ground of its own
//! shader.
//!
//! The level's compiler does not cut a floor where a detail brush stands
//! on it, so a stair's lowest edge lies on the floor, which runs on under
//! the stair. A level also draws some places twice, a step's tread and a
//! slope over it. The mesh joins such floors where a body steps across
//! (`NavMesh::bridge`).

use collision::{CollisionWorld, Contents, Extents, Ground, Level, LevelBuilder, Tag, UNIT};
use fmt_ja::bsp::{Bsp, SHOWS_SKY, STOPS_ALL, STOPS_BODIES, SurfaceKind};

/// The widest gap between two floors (metres) that the navigation mesh
/// joins across, where a body steps over it.
pub const BRIDGE: f32 = 0.3;

/// How far over and under a triangle of any shape (metres) a solid brush
/// is looked for, for the triangle to count as floor.
const ON_SOLID: f32 = 0.1;

/// The ground that a surface whose shader has the surface flags `flags`
/// looks like underfoot. The level's compiler keeps the material that the
/// shader names as a number in the flags' lowest five bits: 14 for
/// Hoth's snow, 23 for its rock, 3 and 4 for solid and hollow metal. A
/// shader with no material, as most are, steps as stone. Glass, concrete,
/// marble, rock, tiles, plaster, rubber and plastic step as stone too.
pub fn ground_of(flags: u32) -> Ground {
    match flags & 0x1f {
        1 | 2 => Ground::Wood,
        3 | 4 | 30 | 31 => Ground::Metal,
        5 | 6 | 19 | 20 => Ground::Grass,
        7 => Ground::Dirt,
        8 => Ground::Sand,
        9 => Ground::Gravel,
        13 => Ground::Water,
        14 | 15 => Ground::Snow,
        16 | 17 => Ground::Mud,
        21 | 22 | 27 => Ground::Rug,
        _ => Ground::Stone,
    }
}

/// How far (units) a corner may lie outside a plane and still be the
/// brush's. The file's planes are single floats, and corners far from the
/// origin are worked out to about a thousandth of a unit.
const ON_PLANE: f64 = 0.05;
/// A triangle whose normal's height is over this faces up. At or under
/// it, the triangle stands upright (a wall) or faces down (a ceiling).
const UPRIGHT: f64 = 0.01;
/// Corners closer than this (units) are one corner.
const SAME_CORNER: f64 = 0.05;

/// A level's collision and floor.
pub struct LevelCollision {
    pub level: Level,
    /// The floor's triangles, wound counter-clockwise seen from above:
    /// every one that faces up at all.
    pub floor: Vec<[[f32; 3]; 3]>,
    /// Each floor triangle's ground (`ground_of`), in the floor's order.
    pub floor_ground: Vec<Ground>,
    pub tally: Tally,
}

/// What a level's collision was built from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tally {
    /// Brushes of level geometry, and brushes that block players and
    /// creatures only.
    pub solid: usize,
    pub player_clip: usize,
    /// Brushes of doors, each added twice: closed and open.
    pub doors: usize,
    /// Brushes left out: of other contents, and those whose planes bound
    /// no solid.
    pub other_contents: usize,
    pub no_solid: usize,
    /// Brushes left out because they have more than `MOST_SIDES` (4,096)
    /// sides.
    pub many_sides: usize,
    /// Triangles of curved surfaces added as solids, the world's and those
    /// of the moving parts (doors, lifts and the like).
    pub curve_triangles: usize,
    /// Triangles of any shape that are floor: a solid brush lies under
    /// them.
    pub loose_floor: usize,
}

type V = [f64; 3];

fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: V, b: V) -> V {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// Where three planes meet, if they meet in one point. A plane is its
/// normal and how far it lies from the origin along it.
fn meeting(a: (V, f64), b: (V, f64), c: (V, f64)) -> Option<V> {
    let (bc, ca, ab) = (cross(b.0, c.0), cross(c.0, a.0), cross(a.0, b.0));
    let volume = dot(a.0, bc);
    if volume.abs() < 1e-6 {
        return None;
    }
    Some(std::array::from_fn(|axis| {
        (a.1 * bc[axis] + b.1 * ca[axis] + c.1 * ab[axis]) / volume
    }))
}

/// The most sides of a brush that `hull` builds. The largest brushes of
/// Jedi Academy's own levels have 138 sides (four brushes of
/// `mp/siege_korriban`), and every other brush has 128 or fewer. A brush of
/// more sides is damaged. It is left out of the level's collision, and a
/// warning names it.
const MOST_SIDES: usize = 4096;

/// How far (units) a plane may lie from a corner of a brush's face and
/// still be one of the planes the corner is looked for on (`hull`).
const NEAR_CORNER: f64 = 1.0;

/// The most planes near one corner of a face whose every three are tried
/// as the corner (`hull`). The tip of a cone of 128 sides lies on 128
/// planes. A corner with more planes near it is taken only from the face's
/// plane and the two planes that cut the face there.
const MOST_AT_CORNER: usize = 192;

/// How far (units) from the origin the polygon that a brush's face is cut
/// from reaches. A level reaches 65,536 units at most.
const FACE_REACH: f64 = 1.0e6;

/// A corner of a face that `face` cuts: its place, and the plane of the
/// face's edge from it to the next corner. An edge of the first square,
/// which no plane cut, has none.
#[derive(Clone, Copy)]
struct FaceCorner {
    at: V,
    after: Option<usize>,
}

/// The face of the brush `planes` on its plane `at`, written to `corners`:
/// a large square on that plane, cut by each other plane in turn, keeping
/// the part inside it. This is how Quake's map tools build a brush's faces
/// (`BaseWindingForPlane` and `ClipWinding`). A corner within `ON_PLANE` of
/// a cutting plane counts as on it and is kept, as Quake's tools keep it.
/// So two planes of a thin brush that lie a thousandth of a unit apart do
/// not cut each other's face away. `corners` is left empty when the other
/// planes leave nothing of the face. `spare` is room for the work.
fn face(
    planes: &[(V, f64)],
    at: usize,
    corners: &mut Vec<FaceCorner>,
    spare: &mut Vec<FaceCorner>,
) {
    let unit = |v: V| {
        let length = dot(v, v).sqrt();
        v.map(|part| part / length)
    };
    let (normal, dist) = planes[at];
    // Two directions along the plane, at right angles to each other.
    let least = (0..3)
        .min_by(|&a, &b| normal[a].abs().total_cmp(&normal[b].abs()))
        .unwrap_or(0);
    let mut axis = [0.0; 3];
    axis[least] = 1.0;
    let u = unit(cross(normal, axis));
    let v = unit(cross(normal, u));
    let centre = normal.map(|part| part * dist / dot(normal, normal));
    corners.clear();
    corners.extend(
        [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)].map(|(a, b)| FaceCorner {
            at: std::array::from_fn(|i| centre[i] + (u[i] * a + v[i] * b) * FACE_REACH),
            after: None,
        }),
    );
    for (cut, &(normal, dist)) in planes.iter().enumerate() {
        if cut == at || corners.is_empty() {
            continue;
        }
        let side = |corner: &FaceCorner| dot(normal, corner.at) - dist;
        if corners.iter().all(|corner| side(corner) <= ON_PLANE) {
            continue;
        }
        spare.clear();
        for a in 0..corners.len() {
            let (p, q) = (corners[a], corners[(a + 1) % corners.len()]);
            let (side_p, side_q) = (side(&p), side(&q));
            if side_p > ON_PLANE {
                // Outside. Coming back in, the edge to q crosses the plane.
                if side_q < -ON_PLANE {
                    spare.push(FaceCorner {
                        at: crossing(p.at, q.at, side_p, side_q),
                        after: p.after,
                    });
                }
                continue;
            }
            // Inside or on the plane. Going out, the face's edge after p,
            // or after the point where the edge to q crosses the plane, runs
            // along the plane.
            if side_q <= ON_PLANE {
                spare.push(p);
            } else if side_p < -ON_PLANE {
                spare.push(p);
                spare.push(FaceCorner {
                    at: crossing(p.at, q.at, side_p, side_q),
                    after: Some(cut),
                });
            } else {
                spare.push(FaceCorner {
                    at: p.at,
                    after: Some(cut),
                });
            }
        }
        std::mem::swap(corners, spare);
    }
}

/// Three planes of a brush in one number, the planes in their order, so
/// that numbers sort as the threes do. A brush has fewer than 65,536 sides.
fn packed(a: usize, b: usize, c: usize) -> u64 {
    let mut three = [a, b, c].map(|plane| plane as u64);
    three.sort_unstable();
    three[0] << 32 | three[1] << 16 | three[2]
}

/// Where the edge from `p` to `q` crosses a plane, with `p` and `q` lying
/// `side_p` and `side_q` from it.
fn crossing(p: V, q: V, side_p: f64, side_q: f64) -> V {
    let t = side_p / (side_p - side_q);
    std::array::from_fn(|i| p[i] + (q[i] - p[i]) * t)
}

/// A brush as the builder takes it: its corners (units), its planes'
/// normals, and its edges as pairs of corners. `None` where the planes
/// bound no solid. The caller leaves out a brush of more than
/// `MOST_SIDES` sides before it gets here.
///
/// A corner is where three of the brush's planes meet inside all the
/// others, give or take `ON_PLANE`. Where several corners come within
/// `SAME_CORNER` of each other, the first is kept, with the brush's planes
/// taken three at a time in their order. Trying every three of the planes
/// took time that grew with the fourth power of the sides. So the brush's
/// faces are cut first (`face`), and only the threes of the planes near
/// each corner of a face are tried. For a brush whose corners each lie on
/// a few planes, that takes time that grows with the square of the sides.
///
/// The threes tried hold every three that makes a corner, and they are
/// tried in the same order. So the corners found are the same, to the
/// last bit, as those that trying every three finds. Both ways were
/// compared on every brush of Jedi Academy's 57 levels. A three left out
/// either makes no corner or comes within `SAME_CORNER` of an earlier
/// corner, and the earlier corner is found in both ways.
#[allow(clippy::type_complexity)]
fn hull(planes: &[(V, f64)]) -> Option<(Vec<V>, Vec<[f32; 3]>, Vec<(usize, usize)>)> {
    // The planes near each corner of each face, each set once. A corner of
    // the brush lies on three of its planes, so it is a corner of each of
    // their faces. The sets lie one after another in `near`, and `sets`
    // holds where each starts and ends.
    let mut threes = Vec::new();
    let (mut corners, mut spare) = (Vec::new(), Vec::new());
    let (mut near, mut sets) = (Vec::new(), Vec::new());
    for at in 0..planes.len() {
        face(planes, at, &mut corners, &mut spare);
        for (index, corner) in corners.iter().enumerate() {
            let start = near.len();
            near.extend((0..planes.len()).filter(|&plane| {
                (dot(planes[plane].0, corner.at) - planes[plane].1).abs() <= NEAR_CORNER
            }));
            if near.len() - start <= MOST_AT_CORNER {
                sets.push(start..near.len());
                continue;
            }
            near.truncate(start);
            let before = corners[(index + corners.len() - 1) % corners.len()].after;
            if let (Some(before), Some(after)) = (before, corner.after) {
                threes.push(packed(at, before, after));
            }
        }
    }
    sets.sort_unstable_by(|a, b| near[a.clone()].cmp(&near[b.clone()]));
    sets.dedup_by(|a, b| near[a.clone()] == near[b.clone()]);
    for set in sets {
        let set = &near[set];
        for (a, &i) in set.iter().enumerate() {
            for (b, &j) in set.iter().enumerate().skip(a + 1) {
                threes.extend(set[b + 1..].iter().map(|&k| packed(i, j, k)));
            }
        }
    }
    threes.sort_unstable();
    threes.dedup();
    let mut corners: Vec<V> = Vec::new();
    for three in threes {
        let [i, j, k] = [32, 16, 0].map(|shift| usize::from((three >> shift) as u16));
        let Some(point) = meeting(planes[i], planes[j], planes[k]) else {
            continue;
        };
        let known = corners
            .iter()
            .any(|corner| (0..3).all(|axis| (corner[axis] - point[axis]).abs() <= SAME_CORNER));
        if !known && (planes.iter()).all(|(normal, dist)| dot(*normal, point) - dist <= ON_PLANE) {
            corners.push(point);
        }
    }
    if corners.len() < 4 {
        return None;
    }
    // The planes each corner lies on.
    let on: Vec<Vec<usize>> = corners
        .iter()
        .map(|corner| {
            (0..planes.len())
                .filter(|&plane| {
                    (dot(planes[plane].0, *corner) - planes[plane].1).abs() <= ON_PLANE
                })
                .collect()
        })
        .collect();
    let mut edges = Vec::new();
    for a in 0..corners.len() {
        for b in a + 1..corners.len() {
            let shared = on[a].iter().filter(|plane| on[b].contains(plane)).count();
            if shared >= 2 {
                edges.push((a, b));
            }
        }
    }
    let faces = (planes.iter())
        .map(|(normal, _)| normal.map(|part| part as f32))
        .collect();
    Some((corners, faces, edges))
}

/// What kjk's collision makes of a shader's contents, if anything.
/// Whether a shader with the content flags `flags` stops a body: it is
/// solid or a player clip. Water, fog and the like are walked through.
pub fn stops(flags: u32) -> bool {
    contents(flags).is_some()
}

fn contents(flags: u32) -> Option<Contents> {
    if flags & STOPS_ALL != 0 {
        Some(Contents::SOLID)
    } else if flags & STOPS_BODIES != 0 {
        Some(Contents::PLAYER_CLIP)
    } else {
        None
    }
}

impl LevelCollision {
    /// The floor's navigation mesh for bodies `radius` metres wide either
    /// side, with what stands on it marked. Floors that a narrow gap parts,
    /// [`BRIDGE`] metres across or less, are joined where a body steps over
    /// the gap (`NavMesh::bridge`).
    pub fn nav(&self, radius: f32) -> collision::nav::NavMesh {
        let walk_radius = collision::nav::DEFAULT_WALK_RADIUS_M;
        let mut mesh = joined_nav(&self.floor, &self.level, radius, walk_radius);
        mark_joined(&mut mesh, &self.level);
        mesh
    }
}

/// The navigation mesh of the floor `floor` for bodies `radius` metres
/// wide either side, with Jedi Academy's floors joined as a body walks
/// them in `level`. Floors whose edges meet within a step's height are
/// joined (`NavMesh::build_stepped`), and so are floors that a narrow gap
/// of [`BRIDGE`] metres or less parts (`NavMesh::bridge`). A KOTOR area
/// that holds rooms cut from a Jedi Academy level is joined so too. What
/// stands on the floor is not marked yet, and its walk corners and
/// clearances are found when it is (`mark_joined`). `walk_radius` is the
/// corner inset of scripted walkers (`NavProfile::Walkmesh`), metres.
pub fn joined_nav(
    floor: &[[[f32; 3]; 3]],
    level: &collision::Level,
    radius: f32,
    walk_radius: f32,
) -> collision::nav::NavMesh {
    let step = collision::player::STEP_HEIGHT * UNIT;
    let mut mesh = collision::nav::NavMesh::build_unmeasured(floor, radius, walk_radius, step);
    mesh.bridge(level, BRIDGE, step);
    mesh
}

/// Marks what stands on the floor of a mesh that `joined_nav` made, with
/// the step's height its floors were joined by (`NavMesh::mark_stepped`).
/// How many faces it marked.
pub fn mark_joined(mesh: &mut collision::nav::NavMesh, level: &collision::Level) -> usize {
    mesh.mark_stepped(level, collision::player::STEP_HEIGHT * UNIT)
}

/// Finds each face's clearance on a mesh that `joined_nav` made, with the
/// step's height its floors were joined by
/// (`NavMesh::compute_clearance_stepped`). `is_placeable` says which
/// entities are placeables, whose footprints count as walls.
pub fn clearance_joined(mesh: &mut collision::nav::NavMesh, is_placeable: &dyn Fn(u32) -> bool) {
    mesh.compute_clearance_stepped(is_placeable, collision::player::STEP_HEIGHT * UNIT);
}

/// `bsp`'s collision and floor.
pub fn collision(bsp: &Bsp) -> LevelCollision {
    let mut tally = Tally::default();
    let mut builder = LevelBuilder::new();
    let rests = crate::level::rests(bsp);
    let movers = crate::movers::movers(bsp);
    let parts = crate::movers::door_parts(&movers);
    let doors = crate::movers::doors(&movers);
    let metres = |point: V, offset: [f32; 3]| -> [f32; 3] {
        std::array::from_fn(|axis| {
            ((point[axis] + f64::from(offset[axis])) * f64::from(UNIT)) as f32
        })
    };

    for (index, model) in bsp.models.iter().enumerate() {
        let offset = rests.get(&index).copied().unwrap_or([0.0; 3]);
        // A door's part: its door's number, and how far it moves.
        let door = parts
            .get(&index)
            .map(|&(door, part)| (door as u32, doors[door].parts[part].1));
        let (first_brush, count) = model.brushes;
        let brushes = &bsp.brushes[first_brush as usize..(first_brush + count) as usize];
        for (brush_number, brush) in (0..).zip(brushes) {
            let shader = bsp.shaders.get(brush.shader as usize);
            let Some(contents) = shader.and_then(|shader| contents(shader.content_flags)) else {
                tally.other_contents += 1;
                continue;
            };
            let (first, count) = brush.sides;
            let mut planes: Vec<(V, f64)> = Vec::new();
            for side in &bsp.brush_sides[first as usize..(first + count) as usize] {
                let plane = bsp.planes[side.plane as usize];
                let plane = (plane.normal.map(f64::from), f64::from(plane.dist));
                if !planes.contains(&plane) {
                    planes.push(plane);
                }
            }
            if planes.len() > MOST_SIDES {
                tracing::warn!(
                    "brush {} of the level's model {index} has {} sides, more than the \
                     {MOST_SIDES} a brush may have, and is left out of the level's collision",
                    first_brush + brush_number,
                    planes.len()
                );
                tally.many_sides += 1;
                continue;
            }
            let Some((corners, faces, edges)) = hull(&planes) else {
                tally.no_solid += 1;
                continue;
            };
            let at = |moved: [f32; 3]| -> Vec<[f32; 3]> {
                (corners.iter())
                    .map(|corner| {
                        metres(
                            *corner,
                            std::array::from_fn(|axis| offset[axis] + moved[axis]),
                        )
                    })
                    .collect()
            };
            // The brush's ground: its top side's, the side that faces up
            // the most.
            let ground = (bsp.brush_sides[first as usize..(first + count) as usize].iter())
                .max_by(|a, b| {
                    let up =
                        |side: &&fmt_ja::bsp::BrushSide| bsp.planes[side.plane as usize].normal[2];
                    up(a).total_cmp(&up(b))
                })
                .and_then(|side| bsp.shaders.get(side.shader as usize))
                .map_or(Ground::Stone, |shader| ground_of(shader.surface_flags));
            let added = match door {
                Some((door, moves)) => {
                    let owned = |states: u8| Tag {
                        entity: Some(door),
                        states,
                        ..Tag::level(contents, 0).on(ground)
                    };
                    let closed = builder.convex(&at([0.0; 3]), &faces, &edges, owned(1));
                    let open = builder.convex(&at(moves), &faces, &edges, owned(0b110));
                    tally.doors += usize::from(closed && open);
                    closed && open
                }
                None => {
                    let added = builder.convex(
                        &at([0.0; 3]),
                        &faces,
                        &edges,
                        Tag::level(contents, 0).on(ground),
                    );
                    match (added, contents) {
                        (true, Contents::SOLID) => tally.solid += 1,
                        (true, _) => tally.player_clip += 1,
                        (false, _) => {}
                    }
                    added
                }
            };
            if !added {
                tally.no_solid += 1;
            }
        }
        // A moving part's curved surfaces, where it rests, as the world's
        // are added below. A door's are added closed and open, as its
        // brushes are. They used to be left out, so a curved door or lift
        // was walked through.
        if index == 0 {
            continue;
        }
        for surface in bsp.model_surfaces(index) {
            let shader = &bsp.shaders[surface.shader as usize];
            if surface.kind != SurfaceKind::Patch
                || contents(shader.content_flags) != Some(Contents::SOLID)
            {
                continue;
            }
            let ground = ground_of(shader.surface_flags);
            let (vertices, triangles) = crate::level::triangles(bsp, surface);
            for triangle in triangles {
                let corners = |moved: [f32; 3]| {
                    triangle.map(|at| {
                        metres(
                            vertices[at as usize].position.map(f64::from),
                            std::array::from_fn(|axis| offset[axis] + moved[axis]),
                        )
                    })
                };
                let added = match door {
                    Some((door, moves)) => {
                        let owned = |states: u8| Tag {
                            entity: Some(door),
                            states,
                            ..Tag::level(Contents::SOLID, 0).on(ground)
                        };
                        let closed = builder.triangle(corners([0.0; 3]), owned(1));
                        builder.triangle(corners(moves), owned(0b110)) && closed
                    }
                    None => builder
                        .triangle(corners([0.0; 3]), Tag::level(Contents::SOLID, 0).on(ground)),
                };
                tally.curve_triangles += usize::from(added);
            }
        }
    }

    let mut floor = Vec::new();
    let mut floor_ground = Vec::new();
    // Triangles of any shape that face up, with their ground: floor where
    // a solid brush lies under them, once the brushes are built.
    let mut loose: Vec<([[f32; 3]; 3], Ground)> = Vec::new();
    for surface in bsp.model_surfaces(0) {
        let shader = &bsp.shaders[surface.shader as usize];
        let Some(contents) = contents(shader.content_flags) else {
            continue;
        };
        if !matches!(
            surface.kind,
            SurfaceKind::Planar | SurfaceKind::Patch | SurfaceKind::Triangles
        ) || shader.surface_flags & SHOWS_SKY != 0
        {
            continue;
        }
        let ground = ground_of(shader.surface_flags);
        let (vertices, triangles) = crate::level::triangles(bsp, surface);
        for triangle in triangles {
            let corners = triangle
                .map(|index| metres(vertices[index as usize].position.map(f64::from), [0.0; 3]));
            if surface.kind == SurfaceKind::Patch
                && contents == Contents::SOLID
                && builder.triangle(corners, Tag::level(contents, 0).on(ground))
            {
                tally.curve_triangles += 1;
            }
            let [a, b, c] = corners.map(|corner| corner.map(f64::from));
            let normal = cross(
                std::array::from_fn(|axis| b[axis] - a[axis]),
                std::array::from_fn(|axis| c[axis] - a[axis]),
            );
            let length = dot(normal, normal).sqrt();
            if length > 0.0 && normal[2] / length > UPRIGHT {
                if surface.kind == SurfaceKind::Triangles {
                    loose.push((corners, ground));
                } else {
                    floor.push(corners);
                    floor_ground.push(ground);
                }
            }
        }
    }
    let level = builder.build();
    for (corners, ground) in loose {
        let middle: [f32; 3] = std::array::from_fn(|axis| {
            (corners[0][axis] + corners[1][axis] + corners[2][axis]) / 3.0
        });
        let over = [middle[0], middle[1], middle[2] + ON_SOLID];
        let under = [middle[0], middle[1], middle[2] - ON_SOLID];
        let on_solid = [Contents::SOLID, Contents::PLAYER_CLIP]
            .into_iter()
            .any(|mask| level.trace(over, under, &Extents::POINT, mask).fraction < 1.0);
        if on_solid {
            tally.loose_floor += 1;
            floor.push(corners);
            floor_ground.push(ground);
        }
    }

    LevelCollision {
        level,
        floor,
        floor_ground,
        tally,
    }
}
