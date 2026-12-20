//! Raise the existing floor around selected fitted pieces. Work from the
//! original bake each time so artist-placed stones keep their XY positions.
pub(super) mod contact;
mod rim;
mod scree;

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::Instant;

use bevy::math::{Vec2, Vec3};
use kjk_game::floor_bake::{FloorShapes, Report};
use kjk_game::floor_shape::WaterMap;
use kjk_game::flora_rules::{drift, smooth};
use kjk_game::viewer::AreaRooms;
use kjk_game::wall_bake::{Bake, WallShapes, candidates, mesh_key};

#[derive(Clone, Copy)]
struct Fan {
    centre: Vec3,
    reach: f32,
    rise: f32,
}

#[derive(Default)]
struct Fans(HashMap<[i32; 2], Vec<Fan>>);

impl Fans {
    fn insert(&mut self, centre: Vec3, radius: f32) {
        let p = centre.truncate();
        let pocket = smooth(0.2, 0.8, drift(p, 1.6, 712));
        let reach = (radius + 0.35 + 0.42 * pocket).clamp(0.4, 1.0);
        let rise = 0.055 + 0.145 * pocket;
        self.add(centre, reach, rise);
    }

    fn add(&mut self, centre: Vec3, reach: f32, rise: f32) {
        let p = centre.truncate();
        let fan = Fan {
            centre,
            reach,
            rise,
        };
        let lo = (p - Vec2::splat(reach)).floor().as_ivec2();
        let hi = (p + Vec2::splat(reach)).floor().as_ivec2();
        for x in lo.x..=hi.x {
            for y in lo.y..=hi.y {
                self.0.entry([x, y]).or_default().push(fan);
            }
        }
    }

    // Sample the lower bank on the displaced mesh. High shelves also
    // have soil, but their contact never drops below 0.36. Keep a single
    // sample per small volume so density is independent of tessellation.
    fn follow_walls(&mut self, scene: &AreaRooms, floor: &[String]) -> Result<(), String> {
        let data = &scene.area_data;
        let rock = data.rock()?.ok_or("no rock material")?;
        let shapes = WallShapes::load(
            data.area(),
            &rock,
            floor,
            &scene.rooms,
            &scene.models,
            data,
            data.wall_bake_files(),
        )
        .ok_or("no wall shaping")?;
        if !shapes.baked() {
            return Err(shapes.note);
        }
        let textures: Vec<_> = rock
            .textures
            .iter()
            .map(|t| t.to_ascii_lowercase())
            .collect();
        let mut cells = HashSet::new();
        let mut gaps = Vec::new();
        for c in candidates(&scene.rooms, &scene.models, data, &textures, &rock.except) {
            let Some((_, entry)) = shapes.entry_of(&c.part, c.to_game) else {
                continue;
            };
            if entry.contact.len() != entry.positions.len() {
                continue;
            }
            // Long triangles can cross the bank without a single vertex
            // in the contact interval. Follow the contour through them.
            for tri in entry.indices.as_chunks::<3>().0 {
                let t = [tri[0], tri[1], tri[2]].map(|i| i as usize);
                let levels = t.map(|i| entry.contact[i]);
                if levels.iter().all(|&v| v < BANK_LEVEL) || levels.iter().all(|&v| v >= BANK_LEVEL)
                {
                    continue;
                }
                let points = t.map(|i| {
                    c.to_game
                        .transform_point3(Vec3::from_array(entry.positions[i]))
                });
                contour(points, levels, &mut gaps);
            }
            for (&pos, &contact) in entry.positions.iter().zip(&entry.contact) {
                if !(0.07..0.30).contains(&contact) {
                    continue;
                }
                let p = c.to_game.transform_point3(Vec3::from_array(pos));
                if !cells.insert((p * 5.0).floor().as_ivec3().to_array()) {
                    continue;
                }
                let xy = p.truncate();
                let drift_mound = 0.65 * drift(xy, 1.12, 513) + 0.35 * drift(xy, 0.42, 127);
                let mound = smooth(0.21, 0.79, drift_mound);
                self.add(p, 0.43 + 0.44 * mound, 0.065 + 0.22 * mound);
            }
        }
        let original = cells.len();
        for p in gaps {
            if !cells.insert((p * 5.0).floor().as_ivec3().to_array()) {
                continue;
            }
            let xy = p.truncate();
            let pocket = smooth(0.25, 0.75, drift(xy, 0.84, 917));
            self.add(p, 0.41 + 0.29 * pocket, 0.084 + 0.10 * pocket);
        }
        eprintln!(
            "bake-floor: {} interpolated bank samples",
            cells.len() - original
        );
        if cells.is_empty() {
            return Err("no low wall contacts found in the profile's wall bake".into());
        }
        eprintln!("bake-floor: {} wall samples for silt", cells.len());
        Ok(())
    }

    fn height(&self, p: Vec2, level: Option<f32>) -> f32 {
        let Some(fans) = self.0.get(&p.floor().as_ivec2().to_array()) else {
            return 0.0;
        };
        let mut h = 0.0_f32;
        for fan in fans {
            let d = p.distance(fan.centre.truncate()) / fan.reach;
            if d >= 1.0 {
                continue;
            }
            let same_floor =
                level.map_or(1.0, |z| 1.0 - smooth(0.35, 0.85, (z - fan.centre.z).abs()));
            let r = d * (1.0 + 0.48 * drift(p, 0.36, 861));
            h = h.max(fan.rise * same_floor * (1.0 - smooth(0.08, 1.0, r)));
        }
        h
    }

    fn normal(&self, p: Vec3, normal: Vec3, span: f32) -> Vec3 {
        let slope = |axis: Vec2| {
            // Average over a clod so a single steep grain cannot tilt
            // the entire wet highlight towards the sky.
            let d = axis * (0.5 * span);
            (self.height(p.truncate() + d, Some(p.z)) - self.height(p.truncate() - d, Some(p.z)))
                * span.recip()
        };
        (normal - normal.z * Vec3::new(slope(Vec2::X), slope(Vec2::Y), 0.0)).normalize_or(normal)
    }
}

const BANK_LEVEL: f32 = 0.18;

fn contour(points: [Vec3; 3], levels: [f32; 3], out: &mut Vec<Vec3>) {
    let mut first: Option<Vec3> = None;
    for i in 0..3 {
        let j = (i + 1) % 3;
        let (a, b) = (levels[i], levels[j]);
        if (a < BANK_LEVEL) == (b < BANK_LEVEL) {
            continue;
        }
        let p = points[i].lerp(points[j], (BANK_LEVEL - a) / (b - a));
        if let Some(q) = first {
            let steps = (p.distance(q) / 0.18).ceil().clamp(1.0, 256.0) as usize;
            for k in 0..=steps {
                out.push(q.lerp(p, k as f32 / steps as f32));
            }
            break;
        }
        first = Some(p);
    }
}

pub(super) fn raise(
    scene: &AreaRooms,
    output: &Path,
    rule: &str,
    walls: bool,
) -> Result<(Bake, WaterMap, Report), String> {
    let start = Instant::now();
    let data = &scene.area_data;
    let ground = data.ground().ok_or("no ground file")?;
    let file = data.floor_bake_file().ok_or("no source floor bake")?;
    if output
        .canonicalize()
        .is_ok_and(|f| Some(f) == file.canonicalize().ok())
    {
        return Err("choose a separate --out folder to preserve the original floor".into());
    }
    let source = FloorShapes::load(
        data.area(),
        ground.shape.as_ref(),
        data.ground_pieces_text().as_deref(),
        &ground.textures,
        &scene.rooms,
        &scene.models,
        data,
        Some(file),
    )
    .ok_or("no floor shaping")?;
    if !source.baked() {
        return Err(source.note);
    }
    let mut placed = std::sync::Arc::unwrap_or_clone(source.placed.ok_or("no fitted pieces")?);
    let mut fans = Fans::default();
    for piece in placed.piece.iter().filter(|p| p.rule == rule) {
        fans.insert(Vec3::from_array(piece.floor), piece.radius_m);
    }
    if fans.0.is_empty() {
        return Err(format!("no pieces match {rule}"));
    }
    if walls {
        fans.follow_walls(scene, &ground.textures)?;
    }
    let mut bake = Bake::decode(&std::fs::read(file).map_err(|e| e.to_string())?)?;
    let mut seen = HashSet::new();
    let mut moved = 0;
    let mut sites = Vec::new();
    for c in candidates(&scene.rooms, &scene.models, data, &ground.textures, &[]) {
        let key = mesh_key(&bake.key, &c.room_mesh());
        if !seen.insert(key) {
            continue;
        }
        let Some(entry) = bake.entries.get_mut(&key) else {
            continue;
        };
        let back = c.to_game.inverse();
        for (pos, normal) in entry.positions.iter_mut().zip(&mut entry.normals) {
            let p = c.to_game.transform_point3(Vec3::from_array(*pos));
            let h = fans.height(p.truncate(), Some(p.z));
            if h > 0.0 {
                let n = back
                    .transpose()
                    .transform_vector3(Vec3::from_array(*normal));
                *normal = c
                    .to_game
                    .transpose()
                    .transform_vector3(fans.normal(p, n, 0.10))
                    .normalize_or_zero()
                    .to_array();
                *pos = back.transform_point3(p + Vec3::Z * h).to_array();
                moved += 1;
            }
        }
        // Preserve the fitted bed. Sample the already lifted triangles
        // before rolling the exposed edge down behind the bank.
        if walls {
            bake.corners += rim::shape(entry, c.to_game, &fans, &mut sites);
        }
    }
    if moved == 0 {
        return Err("no floor vertices near the selected pieces".into());
    }
    for piece in &mut placed.piece {
        let p = Vec3::from_array(piece.floor);
        let h = fans.height(p.truncate(), Some(p.z));
        if h > 0.0 {
            piece.at[2] += h;
            piece.floor[2] += h;
            piece.floor_up = fans
                .normal(p, Vec3::from_array(piece.floor_up), 0.10)
                .to_array();
        }
    }
    if walls && rule == "wall-stones" {
        scree::place(&mut placed.piece, rule, &sites);
    }
    placed
        .notes
        .push(format!("raised {moved} floor corners around {rule}"));
    // Only the floor's puddle map changes. Keep its former water level
    // wherever a fan rises through the surface.
    let water = source.water.ok_or("no source puddle map")?;
    let min = Vec2::from_array(water.place.min);
    let cell = water.place.cell_m;
    let width = water.place.width as usize;
    let depth: Vec<f32> = water
        .depth
        .iter()
        .enumerate()
        .map(|(i, &v)| {
            if v == 0 {
                return 0.0;
            }
            let p =
                min + (Vec2::new((i % width) as f32, (i / width) as f32) + Vec2::splat(0.5)) * cell;
            (f32::from(v) * water.place.step_m - fans.height(p, None)).max(0.0)
        })
        .collect();
    let report = Report {
        placed: Some(placed),
        meshes: bake.entries.len(),
        corners: bake.corners,
        wet_cells: depth.iter().filter(|&&d| d > 0.0005).count(),
        deepest_m: depth.iter().copied().fold(0.0, f32::max),
        took_ms: start.elapsed().as_millis() as u64,
    };
    let map = WaterMap {
        min,
        cell,
        width,
        height: water.place.height as usize,
        depth,
        relief: Vec::new(),
        slope: Vec::new(),
    };
    Ok((bake, map, report))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_long_crossings_without_low_vertices() {
        let mut points = Vec::new();
        let tri = [Vec3::ZERO, Vec3::X * 5.0, Vec3::Z];
        contour(tri, [0.0, 0.0, 0.36], &mut points);
        assert!(points.len() >= 15);
        assert!(points.iter().all(|p| (p.z - 0.5).abs() < 1e-5));
        assert!(points.windows(2).all(|p| p[0].distance(p[1]) <= 0.181));
        assert!(points[0].distance(*points.last().unwrap()) > 2.49);
    }

    #[test]
    fn no_crossings_outside_the_bank() {
        let mut points = Vec::new();
        for level in [0.0, BANK_LEVEL, 1.0] {
            contour([Vec3::ZERO, Vec3::X, Vec3::Z], [level; 3], &mut points);
        }
        assert!(points.is_empty());
    }

    #[test]
    fn fans_do_not_stack_or_lift_an_upper_floor() {
        let p = Vec3::new(-0.02, 0.02, 3.0);
        let mut fans = Fans::default();
        fans.insert(p, 0.15);
        let centre = fans.height(p.truncate(), Some(p.z));
        assert!((0.055..=0.201).contains(&centre));
        fans.insert(p, 0.15);
        assert_eq!(fans.height(p.truncate(), Some(p.z)), centre);
        assert_eq!(fans.height(p.truncate(), Some(p.z + 1.0)), 0.0);
        assert_eq!(fans.height(p.truncate() + Vec2::X, None), 0.0);
        assert!(fans.height(Vec2::ZERO, None) > 0.0);
        assert!(fans.normal(p, Vec3::Z, 0.10).is_normalized());
    }
}
