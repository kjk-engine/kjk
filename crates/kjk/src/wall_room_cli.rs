//! `kjk wall-room <module> --profile <profile.toml>`: measures the room
//! between the edge of an area's walkable ground and the foot of its rock
//! walls. Pieces of rock placed along the foot of a wall (the scatter
//! system's rock meshes) may stand in that room but never on the walkable
//! ground, because characters walk on KOTOR's walkmesh, which does not
//! move. Opens no window.
//!
//! The edge of the walkable ground is every edge of a walkable face that no
//! other walkable face shares. It is sampled every `SAMPLE_M`, and each
//! sample's room is its distance to the nearest rock wall triangle,
//! unshaped. The shaped wall stands farther back, by up to the rock's
//! `shape_depth_m`, except where the soil bank pushes out over the floor.

use std::collections::HashMap;
use std::process::ExitCode;

use bevy::math::Vec3;
use kjk_game::profile::LoadedProfile;
use kjk_game::{viewer, wall_bake};

use crate::rock_seams_cli::{distance_to_triangle, triangles_and_open_edges};

/// How far apart the samples along the edge are, in metres.
const SAMPLE_M: f32 = 0.25;
/// Farther than this from the rock, an edge does not run along a wall.
const FAR_M: f32 = 3.0;
/// The bands the room is counted in, in metres.
const BANDS: [f32; 7] = [0.05, 0.15, 0.3, 0.5, 1.0, 2.0, FAR_M];

pub fn run(
    discovery: &vfs::Discovery,
    (game, module): (&str, &str),
    profile: Option<&LoadedProfile>,
) -> ExitCode {
    match measure(discovery, (game, module), profile) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("wall-room: {why}");
            ExitCode::FAILURE
        }
    }
}

fn measure(
    discovery: &vfs::Discovery,
    (game, module): (&str, &str),
    profile: Option<&LoadedProfile>,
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
    let tris: Vec<[Vec3; 3]> = meshes
        .iter()
        .flat_map(|c| triangles_and_open_edges(&c.part, c.to_game).0)
        .collect();
    if tris.is_empty() {
        return Err(format!("no room mesh of {area} has the rock's textures"));
    }
    // Cells of FAR_M: a sample finds every triangle within FAR_M in the
    // 27 cells around its own.
    let cell = |p: Vec3| (p / FAR_M).floor().as_ivec3().to_array();
    let mut cells: HashMap<[i32; 3], Vec<u32>> = HashMap::new();
    for (i, t) in tris.iter().enumerate() {
        let lo = cell(t[0].min(t[1]).min(t[2]));
        let hi = cell(t[0].max(t[1]).max(t[2]));
        for x in lo[0]..=hi[0] {
            for y in lo[1]..=hi[1] {
                for z in lo[2]..=hi[2] {
                    cells.entry([x, y, z]).or_default().push(i as u32);
                }
            }
        }
    }

    // The edge of the walkable ground: the edges only one walkable face has.
    let weld = |p: Vec3| (p * 1000.0).round().as_ivec3().to_array();
    // How many walkable faces share an edge, then the edge's two ends.
    type SharedEdge = (u32, Vec3, Vec3);
    let mut edges: HashMap<crate::rock_seams_cli::WeldedEdge, SharedEdge> = HashMap::new();
    for t in scene.rooms.iter().flat_map(|r| r.floor.iter()) {
        let p = t.map(Vec3::from_array);
        for (a, b) in [(p[0], p[1]), (p[1], p[2]), (p[2], p[0])] {
            let (ka, kb) = (weld(a), weld(b));
            let key = if ka <= kb { (ka, kb) } else { (kb, ka) };
            edges
                .entry(key)
                .and_modify(|e| e.0 += 1)
                .or_insert((1, a, b));
        }
    }
    let rim: Vec<(Vec3, Vec3)> = edges
        .into_values()
        .filter(|e| e.0 == 1)
        .map(|(_, a, b)| (a, b))
        .collect();
    if rim.is_empty() {
        return Err(format!("{area} has no walkable faces"));
    }

    // Each sample stands for SAMPLE_M of edge, or the whole of a shorter one.
    let mut room: Vec<(f32, f32)> = Vec::new();
    let mut total = 0.0;
    for (a, b) in &rim {
        let length = a.distance(*b);
        total += length;
        let count = (length / SAMPLE_M).ceil().max(1.0) as usize;
        let share = length / count as f32;
        for k in 0..count {
            let p = a.lerp(*b, (k as f32 + 0.5) / count as f32);
            let c = cell(p);
            let mut nearest = f32::INFINITY;
            for x in -1..=1 {
                for y in -1..=1 {
                    for z in -1..=1 {
                        for &i in cells
                            .get(&[c[0] + x, c[1] + y, c[2] + z])
                            .into_iter()
                            .flatten()
                        {
                            nearest = nearest.min(distance_to_triangle(p, &tris[i as usize]));
                        }
                    }
                }
            }
            room.push((nearest, share));
        }
    }
    let along: f32 = room
        .iter()
        .filter(|(d, _)| *d < FAR_M)
        .map(|(_, l)| l)
        .sum();
    println!(
        "wall-room: {area}: the walkable ground's edge is {total:.0} m long, and {along:.0} m of it ({:.0}%) runs within {FAR_M} m of a rock wall.",
        100.0 * along / total.max(1e-6)
    );
    println!("Room between that edge and the rock (unshaped), by length of edge:");
    let mut low = 0.0;
    for high in BANDS {
        let l: f32 = room
            .iter()
            .filter(|(d, _)| *d >= low && *d < high)
            .map(|(_, l)| l)
            .sum();
        println!(
            "  {:>4.2} to {:>4.2} m: {:>6.0} m of edge ({:>4.1}% of the edge along rock)",
            low,
            high,
            l,
            100.0 * l / along.max(1e-6)
        );
        low = high;
    }
    let mut near: Vec<(f32, f32)> = room.into_iter().filter(|(d, _)| *d < FAR_M).collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    let at = |share: f32| {
        let goal = share * along;
        let mut sum = 0.0;
        near.iter()
            .find(|(_, l)| {
                sum += l;
                sum >= goal
            })
            .map_or(0.0, |(d, _)| *d)
    };
    println!(
        "Of the edge along rock, a tenth has less room than {:.2} m, a quarter {:.2} m, half {:.2} m, three quarters {:.2} m.",
        at(0.1),
        at(0.25),
        at(0.5),
        at(0.75)
    );
    Ok(())
}
