//! `kjk bark-trunks <module> --profile <profile.toml>`: measures the tree
//! meshes the area's bark takes (`surface_bark`): for each, its room, its
//! node, its corners and triangles, its lightmap, how far up it reaches,
//! the metres one unit of its texture coordinates covers along U and V, how
//! much of its trunk's V runs up, how many of its corners lie on hard edges
//! and its longest edge. It also lists the other meshes of the bark's
//! textures, which the bark leaves to the rock. Opens no window.

use std::process::ExitCode;

use bevy::math::{Mat4, Vec3};
use kjk_game::profile::LoadedProfile;
use kjk_game::{surface_bark, viewer};

pub fn run(
    discovery: &vfs::Discovery,
    (game, module): (&str, &str),
    profile: Option<&LoadedProfile>,
) -> ExitCode {
    match measure(discovery, (game, module), profile) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("bark-trunks: {why}");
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
    let bark = scene
        .area_data
        .bark()?
        .ok_or("no mod of the profile has a bark in its material file (surface/materials.toml)")?;
    println!(
        "bark-trunks: {area}: bark `{}` on {:?}, meshes {:?}, tile {} m",
        bark.rock.name, bark.rock.textures, bark.meshes, bark.rock.tile_m
    );
    println!(
        "room\tnode\tcorners\ttriangles\tlightmap\tfoot_z\theight_m\tm_per_u\tm_per_v\ttrunk_v_up\thard_corners\tlongest_edge_m\tcut_triangles"
    );
    let mut trees = 0;
    let mut others = Vec::new();
    for placed in scene
        .rooms
        .iter()
        .filter_map(|room| room.model)
        .map(|index| &scene.models[index])
    {
        let rest = kjk_game::scene::node_rest_transforms(&placed.ir.nodes);
        let frame = kjk_game::scene::placement(placed);
        for part in &placed.ir.meshes {
            let node = placed
                .ir
                .nodes
                .get(part.node)
                .map_or("", |n| n.name.as_str());
            let texture = part.texture.as_deref();
            let of_texture = texture
                .is_some_and(|t| bark.rock.textures.iter().any(|w| w.eq_ignore_ascii_case(t)));
            if !of_texture {
                continue;
            }
            if !bark.takes(texture, node) {
                others.push(format!("{}#{node}", placed.ir.name));
                continue;
            }
            let to_game: Mat4 = frame * rest.get(part.node).copied().unwrap_or(Mat4::IDENTITY);
            let up = to_game.inverse().transform_vector3(Vec3::Z);
            let Some(m) = surface_bark::measure(part, up) else {
                println!(
                    "{}\t{node}\t{}\t-\tno texture coordinates",
                    placed.ir.name,
                    part.positions.len()
                );
                continue;
            };
            let cut = surface_bark::shaped(&bark, part, to_game)
                .map_or(0, |(mesh, _)| mesh.indices.len() / 3);
            let foot = to_game.transform_point3(Vec3::ZERO).z + m.low;
            trees += 1;
            println!(
                "{}\t{node}\t{}\t{}\t{}\t{:.2}\t{:.2}\t{:.2}\t{:.2}\t{:.2}\t{:.2}\t{:.2}\t{}",
                placed.ir.name,
                part.positions.len(),
                part.indices.len() / 3,
                part.lightmap.as_deref().unwrap_or("none"),
                foot,
                m.high - m.low,
                m.metres_u,
                m.metres_v,
                m.v_up,
                m.hard,
                m.longest,
                cut,
            );
        }
    }
    println!("bark-trunks: {area}: {trees} tree meshes");
    others.sort();
    others.dedup();
    println!(
        "bark-trunks: {area}: {} other meshes of the bark's textures, left to the rock: {}",
        others.len(),
        others.join(", ")
    );
    Ok(())
}
