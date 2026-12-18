//! `kjk rock-seams <module> --profile <profile.toml>`: finds the seams of an
//! area's rock walls, the places where one rock wall mesh ends against
//! another, and lists them longest first, each with a camera that looks at
//! it. `--cams FILE` writes those cameras as lines "name x y z yaw pitch",
//! which kjk Studio's `camera` command and the test bed's shot script read.
//! Opens no window.
//!
//! A rock mesh's open edge (one that only one of its triangles has) that
//! runs within `NEAR_M` of another rock mesh is a seam. Open edges that meet
//! the floor or any other texture are left out: those are the foot of the
//! wall, not a join between two walls.

use std::collections::HashMap;
use std::path::Path;
use std::process::ExitCode;

use bevy::math::{Mat4, Vec3};
use kjk_game::profile::LoadedProfile;
use kjk_game::{viewer, wall_bake};

/// How close another rock mesh must come to an open edge for it to count
/// as a seam, in metres.
const NEAR_M: f32 = 0.3;
/// The size of the cells that sort the rock triangles, in metres.
const CELL_M: f32 = 1.0;
/// Seams are cut into pieces of about this size, in metres, each with its
/// own camera.
const PIECE_M: f32 = 8.0;
/// Seams shorter than this are not listed, in metres.
const SHORTEST_M: f32 = 1.0;
/// How far from the seam the camera stands, in metres.
const BACK_M: f32 = 3.0;

pub fn run(
    discovery: &vfs::Discovery,
    (game, module): (&str, &str),
    profile: Option<&LoadedProfile>,
    cams: Option<&Path>,
    most: usize,
    near: Option<(Vec3, f32)>,
) -> ExitCode {
    match find(discovery, (game, module), profile, cams, most, near) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("rock-seams: {why}");
            ExitCode::FAILURE
        }
    }
}

struct Tri {
    mesh: usize,
    p: [Vec3; 3],
}

struct Open {
    mesh: usize,
    a: Vec3,
    b: Vec3,
    /// The normal of the triangle the edge belongs to.
    normal: Vec3,
    /// The other mesh it runs along.
    other: usize,
}

fn find(
    discovery: &vfs::Discovery,
    (game, module): (&str, &str),
    profile: Option<&LoadedProfile>,
    cams: Option<&Path>,
    most: usize,
    near: Option<(Vec3, f32)>,
) -> Result<(), String> {
    let scene = viewer::module_rooms(discovery, game, module, profile)?;
    let area = scene.area_data.area().to_string();
    let rock = scene
        .area_data
        .rock()?
        .ok_or("no mod of the profile has a rock material file (surface/materials.toml)")?;
    let textures: Vec<String> = rock
        .textures
        .iter()
        .map(|t| t.to_ascii_lowercase())
        .collect();
    // A room with a replacement lists the same mesh twice: keep the last.
    let mut meshes =
        wall_bake::candidates(
            &scene.rooms,
            &scene.models,
            &scene.area_data,
            &textures,
            &rock.except,
        );
    let mut seen = std::collections::HashSet::new();
    meshes.reverse();
    meshes.retain(|c| seen.insert((c.room.clone(), c.mesh)));
    meshes.reverse();
    if meshes.is_empty() {
        return Err(format!("no room mesh of {area} has the rock's textures"));
    }
    let names: Vec<String> = meshes
        .iter()
        .map(|c| format!("{}#{}", c.room, c.mesh))
        .collect();

    let mut tris = Vec::new();
    let mut opens = Vec::new();
    for (m, c) in meshes.iter().enumerate() {
        let (mesh_tris, mesh_opens) = triangles_and_open_edges(&c.part, c.to_game);
        tris.extend(mesh_tris.into_iter().map(|p| Tri { mesh: m, p }));
        opens.extend(mesh_opens.into_iter().map(|(a, b, normal)| Open {
            mesh: m,
            a,
            b,
            normal,
            other: usize::MAX,
        }));
    }

    let mut cells: HashMap<[i32; 3], Vec<u32>> = HashMap::new();
    for (i, t) in tris.iter().enumerate() {
        let lo = cell(t.p[0].min(t.p[1]).min(t.p[2]) - Vec3::splat(NEAR_M));
        let hi = cell(t.p[0].max(t.p[1]).max(t.p[2]) + Vec3::splat(NEAR_M));
        for x in lo[0]..=hi[0] {
            for y in lo[1]..=hi[1] {
                for z in lo[2]..=hi[2] {
                    cells.entry([x, y, z]).or_default().push(i as u32);
                }
            }
        }
    }

    // An open edge is a seam where its middle and both its ends lie within
    // NEAR_M of one other rock mesh.
    for open in &mut opens {
        let samples = [open.a, (open.a + open.b) * 0.5, open.b];
        let mut best: Option<(usize, f32)> = None;
        for &q in &samples {
            let Some(ids) = cells.get(&cell(q)) else {
                best = None;
                break;
            };
            let near = ids
                .iter()
                .map(|&i| &tris[i as usize])
                .filter(|t| t.mesh != open.mesh)
                .map(|t| (t.mesh, distance_to_triangle(q, &t.p)))
                .filter(|(_, d)| *d < NEAR_M)
                .min_by(|a, b| a.1.total_cmp(&b.1));
            match (near, best) {
                (None, _) => {
                    best = None;
                    break;
                }
                (Some((m, d)), None) => best = Some((m, d)),
                (Some((m, d)), Some((_, bd))) => best = Some((m, d.max(bd))),
            }
        }
        if let Some((m, _)) = best {
            open.other = m;
        }
    }
    let seams: Vec<&Open> = opens.iter().filter(|o| o.other != usize::MAX).collect();

    // Cut the seams into pieces: the seam edges between the same two
    // meshes whose middles fall in the same cell of PIECE_M.
    let mut groups: HashMap<(usize, usize, [i32; 3]), Vec<usize>> = HashMap::new();
    for (i, s) in seams.iter().enumerate() {
        let pair = (s.mesh.min(s.other), s.mesh.max(s.other));
        let middle = (s.a + s.b) * 0.5;
        let key = (middle / PIECE_M).floor().as_ivec3().to_array();
        groups.entry((pair.0, pair.1, key)).or_default().push(i);
    }
    let near = |p: Vec3| near.is_none_or(|(c, r): (Vec3, f32)| p.distance(c) <= r);

    struct Seam {
        length: f32,
        middle: Vec3,
        normal: Vec3,
        low: f32,
        high: f32,
        pair: (usize, usize),
    }
    let mut list: Vec<Seam> = groups
        .values()
        .map(|ids| {
            let mut length = 0.0;
            let mut middle = Vec3::ZERO;
            let mut normal = Vec3::ZERO;
            let (mut low, mut high) = (f32::MAX, f32::MIN);
            let mut pairs: HashMap<(usize, usize), f32> = HashMap::new();
            for &i in ids {
                let s = seams[i];
                let l = s.a.distance(s.b);
                length += l;
                middle += (s.a + s.b) * 0.5 * l;
                normal += s.normal * l;
                low = low.min(s.a.z.min(s.b.z));
                high = high.max(s.a.z.max(s.b.z));
                *pairs
                    .entry((s.mesh.min(s.other), s.mesh.max(s.other)))
                    .or_default() += l;
            }
            let pair = pairs
                .into_iter()
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .map_or((0, 0), |(p, _)| p);
            Seam {
                length,
                middle: middle / length.max(1e-6),
                normal: normal.normalize_or(Vec3::Z),
                low,
                high,
                pair,
            }
        })
        .filter(|s| s.length >= SHORTEST_M && near(s.middle))
        .collect();
    list.sort_by(|a, b| b.length.total_cmp(&a.length));

    let total: f32 = list.iter().map(|s| s.length).sum();
    println!(
        "rock-seams: {area}: {} rock meshes, {} open edges, {} of them along another rock mesh, in {} seams of {SHORTEST_M} m or more ({total:.0} m in all)",
        meshes.len(),
        opens.len(),
        seams.len(),
        list.len()
    );
    let mut lines = String::new();
    for (n, s) in list.iter().take(most).enumerate() {
        // Stand back from the seam along the wall's normal, level, a little
        // above the seam's middle, and look at it.
        let flat = Vec3::new(s.normal.x, s.normal.y, 0.0);
        let out = if flat.length() > 0.2 {
            flat.normalize()
        } else {
            s.normal
        };
        let eye = s.middle + out * BACK_M + Vec3::Z * 0.4;
        let to = s.middle - eye;
        let yaw = to.y.atan2(to.x).to_degrees();
        let pitch = to.z.atan2(Vec3::new(to.x, to.y, 0.0).length()).to_degrees();
        println!(
            "  seam{n:02}: {:.1} m, height {:.1} to {:.1}, between {} and {}, middle {:.1} {:.1} {:.1}; camera {:.1} {:.1} {:.1} {:.0} {:.0}",
            s.length,
            s.low,
            s.high,
            names[s.pair.0],
            names[s.pair.1],
            s.middle.x,
            s.middle.y,
            s.middle.z,
            eye.x,
            eye.y,
            eye.z,
            yaw,
            pitch
        );
        lines.push_str(&format!(
            "seam{n:02} {:.2} {:.2} {:.2} {:.1} {:.1}\n",
            eye.x, eye.y, eye.z, yaw, pitch
        ));
    }
    if let Some(cams) = cams {
        std::fs::write(cams, lines).map_err(|e| format!("{}: {e}", cams.display()))?;
        println!("rock-seams: wrote the cameras to {}", cams.display());
    }
    Ok(())
}

/// An edge whose two ends are welded to the millimetre, the lower end first.
pub(crate) type WeldedEdge = ([i32; 3], [i32; 3]);

/// An open edge: its two ends and the normal of its triangle.
type OpenEdge = (Vec3, Vec3, Vec3);

/// How many faces share an edge, then the edge's two ends and the normal of
/// the first face's triangle.
type SharedEdge = (u32, Vec3, Vec3, Vec3);

/// A mesh's triangles in the game's space, and its open edges, each with
/// the normal of its triangle.
pub(crate) fn triangles_and_open_edges(
    part: &asset_odyssey::model::MeshIr,
    to_game: Mat4,
) -> (Vec<[Vec3; 3]>, Vec<OpenEdge>) {
    let count = part.positions.len();
    let at = |i: u32| to_game.transform_point3(Vec3::from_array(part.positions[i as usize]));
    let weld = |p: Vec3| (p * 1000.0).round().as_ivec3().to_array();
    let mut tris = Vec::new();
    let mut edges: HashMap<WeldedEdge, SharedEdge> = HashMap::new();
    for t in part.indices.as_chunks::<3>().0 {
        if t.iter().any(|&i| i as usize >= count) {
            continue;
        }
        let p = [at(t[0]), at(t[1]), at(t[2])];
        let mut normal = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
        if part.normals.len() == count {
            let own: Vec3 = t
                .iter()
                .map(|&i| to_game.transform_vector3(Vec3::from_array(part.normals[i as usize])))
                .sum();
            if own.dot(normal) < 0.0 {
                normal = -normal;
            }
        }
        for (a, b) in [(p[0], p[1]), (p[1], p[2]), (p[2], p[0])] {
            let (ka, kb) = (weld(a), weld(b));
            let key = if ka <= kb { (ka, kb) } else { (kb, ka) };
            edges
                .entry(key)
                .and_modify(|e| e.0 += 1)
                .or_insert((1, a, b, normal));
        }
        tris.push(p);
    }
    let opens = edges
        .into_values()
        .filter(|e| e.0 == 1)
        .map(|(_, a, b, n)| (a, b, n))
        .collect();
    (tris, opens)
}

fn cell(p: Vec3) -> [i32; 3] {
    (p / CELL_M).floor().as_ivec3().to_array()
}

/// The distance from `p` to the triangle `t`.
pub(crate) fn distance_to_triangle(p: Vec3, t: &[Vec3; 3]) -> f32 {
    // Ericson, "Real-Time Collision Detection", 5.1.5: the closest point.
    let (a, b, c) = (t[0], t[1], t[2]);
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = ab.dot(ap);
    let d2 = ac.dot(ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return p.distance(a);
    }
    let bp = p - b;
    let d3 = ab.dot(bp);
    let d4 = ac.dot(bp);
    if d3 >= 0.0 && d4 <= d3 {
        return p.distance(b);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return p.distance(a + ab * v);
    }
    let cp = p - c;
    let d5 = ab.dot(cp);
    let d6 = ac.dot(cp);
    if d6 >= 0.0 && d5 <= d6 {
        return p.distance(c);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return p.distance(a + ac * w);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return p.distance(b + (c - b) * w);
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    p.distance(a + ab * v + ac * w)
}
