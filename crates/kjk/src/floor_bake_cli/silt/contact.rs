//! The shaped floor can bury the wall's whole original transition.
//! Keep the rock mesh and sample its distance to the finished soil lip.
use bevy::math::Vec3;
use kjk_game::viewer::AreaRooms;
use kjk_game::wall_bake::{self, Bake, candidates, mesh_key};
use std::collections::{HashMap, HashSet};
use std::path::Path;

#[derive(Default)]
struct Bank(HashMap<[i32; 3], Vec<Vec3>>);

impl Bank {
    fn insert(&mut self, p: Vec3) {
        self.0
            .entry(p.floor().as_ivec3().to_array())
            .or_default()
            .push(p);
    }

    fn contact(&self, p: Vec3, old: f32) -> f32 {
        // Mud laps under overhangs as well as up vertical faces. Give
        // horizontal recesses a little more reach than vertical rises.
        let mut d2 = f32::INFINITY;
        let lo = (p - Vec3::splat(1.0)).floor().as_ivec3();
        let hi = lo + 2;
        for x in lo.x..=hi.x {
            for y in lo.y..=hi.y {
                for z in lo.z..=hi.z {
                    if let Some(points) = self.0.get(&[x, y, z]) {
                        for &q in points {
                            let d = p - q;
                            d2 = d2.min(0.64 * d.truncate().length_squared() + d.z * d.z);
                        }
                    }
                }
            }
        }
        old.min(d2.sqrt() / 0.80)
    }
}

pub(in crate::floor_bake_cli) fn write(
    scene: &AreaRooms,
    floor: &Bake,
    out: &Path,
) -> Result<(), String> {
    let data = &scene.area_data;
    let ground = data.ground().ok_or("no ground file")?;
    let rock = data.rock()?.ok_or("no rock material")?;
    if !wall_bake::files_in(out, data.area()).is_empty() {
        return Err("use a fresh --out layer for the updated wall contacts".into());
    }
    let mut bank = Bank::default();
    let mut cells = HashSet::new();
    for c in candidates(&scene.rooms, &scene.models, data, &ground.textures, &[]) {
        let Some(e) = floor.entries.get(&mesh_key(&floor.key, &c.room_mesh())) else {
            continue;
        };
        for (&pos, &cover) in e.positions.iter().zip(&e.contact) {
            if cover < 0.16 {
                continue;
            }
            let p = c.to_game.transform_point3(Vec3::from_array(pos));
            if cells.insert((p * 10.0).floor().as_ivec3().to_array()) {
                bank.insert(p);
            }
        }
    }
    let mut walls = Bake::read_files(data.wall_bake_files())?;
    let textures: Vec<_> = rock
        .textures
        .iter()
        .map(|t| t.to_ascii_lowercase())
        .collect();
    let mut changed = 0;
    for c in candidates(&scene.rooms, &scene.models, data, &textures, &rock.except) {
        let Some(e) = walls.entries.get_mut(&mesh_key(&walls.key, &c.room_mesh())) else {
            continue;
        };
        for (&pos, contact) in e.positions.iter().zip(&mut e.contact) {
            let p = c.to_game.transform_point3(Vec3::from_array(pos));
            let new = bank.contact(p, *contact);
            if new < *contact {
                *contact = new;
                changed += 1;
            }
        }
    }
    if changed == 0 {
        return Err("no wall contacts near the raised floor".into());
    }
    let path = wall_bake::file_in(out, data.area());
    std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
    let fresh = path.with_extension("bin.new");
    std::fs::write(&fresh, walls.encode()).map_err(|e| e.to_string())?;
    std::fs::rename(fresh, &path).map_err(|e| e.to_string())?;
    eprintln!(
        "bake-floor: adjusted {changed} wall contacts from {} soil samples",
        cells.len()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn raised_soil_reaches_across_cells_but_leaves_high_rock_alone() {
        let mut bank = Bank::default();
        bank.insert(Vec3::new(-0.02, 0.0, 0.0));
        assert!(bank.contact(Vec3::new(0.01, 0.0, 0.32), 1.0) < 0.42);
        assert_eq!(bank.contact(Vec3::Z, 1.0), 1.0);
        assert_eq!(bank.contact(Vec3::Z * 0.4, 0.15), 0.15);
    }
}
