//! `kjk export-room <module> <room>... --out <path>`: writes each room as the
//! game builds it (same mesh order) to a `.glb` for Blender, with UV1, UV2
//! (lightmap UVs), normals, `texture|lightmap` materials, `kjk_index` extras
//! and a `WALKMESH` mesh, plus a `<room>.json` manifest beside it
//! (`kjk_game::remaster_glb`). The finished file goes back as
//! `<KJK_REMASTER>/rooms/<room>.glb`.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use asset_odyssey::module::ModuleIr;
use kjk_game::modules::ResolverSource;
use kjk_game::{remaster_glb, viewer};
use vfs::resolver::{Resolver, TextureQuality};
use vfs::{DirIndex, Discovery, Game};

pub fn run(
    discovery: &Discovery,
    game: &str,
    module: &str,
    rooms: &[String],
    out: Option<PathBuf>,
) -> ExitCode {
    match export(discovery, game, module, rooms, out) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("export-room: {why}");
            ExitCode::FAILURE
        }
    }
}

pub fn run_models(
    discovery: &Discovery,
    game: &str,
    module: Option<&str>,
    models: &[String],
    out: Option<PathBuf>,
) -> ExitCode {
    match export_models(discovery, game, module, models, out) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("export-model: {why}");
            ExitCode::FAILURE
        }
    }
}

fn export_models(
    discovery: &Discovery,
    game: &str,
    module: Option<&str>,
    models: &[String],
    out: Option<PathBuf>,
) -> Result<(), String> {
    if models.is_empty() {
        return Err("pass one or more model names (e.g. dor_nar01 plc_metalbox)".into());
    }
    let game = Game::from_key(game)
        .filter(|game| *game != Game::JediAcademy)
        .ok_or("use k1 or tsl")?;
    let install = discovery
        .get(game)
        .ok_or_else(|| format!("{}: not found (set {})", game.key(), game.env_var()))?;
    let index = DirIndex::of_install(install).map_err(|e| e.to_string())?;
    let resolver =
        Resolver::open(game, &index, module, TextureQuality::High).map_err(|e| e.to_string())?;
    let out = out.unwrap_or_else(|| kjk_game::runtime::artifacts().join("models"));
    let single_file = models.len() == 1
        && out
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("glb"));
    for raw in models {
        let name = raw.to_ascii_lowercase();
        let ir = viewer::model_for_export(&resolver, &name)
            .ok_or_else(|| format!("{name}: model missing"))?;
        let (bytes, manifest) = remaster_glb::export_room(&ir, &[], [0.0; 3]);
        let path = if single_file {
            out.clone()
        } else {
            out.join(format!("{name}.glb"))
        };
        write(&path, &bytes)?;
        let json_path = path.with_extension("json");
        write(
            &json_path,
            &serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?,
        )?;
        outln!(
            "{name}: {} meshes, {} triangles",
            ir.meshes.len(),
            manifest["tris"],
        );
        outln!("  {}", path.display());
        if kjk_game::remaster::is_active() {
            match kjk_game::remaster::model_draw_meshes(&ir) {
                Some(drawn) => outln!(
                    "  remaster override accepted: {} meshes ({} added), {} triangles",
                    drawn.len(),
                    drawn.len().saturating_sub(ir.meshes.len()),
                    drawn.iter().map(|m| m.indices.len() / 3).sum::<usize>()
                ),
                None => outln!("  remaster override: none installed or refused (see log)"),
            }
        }
    }
    Ok(())
}

fn export(
    discovery: &Discovery,
    game: &str,
    module: &str,
    rooms: &[String],
    out: Option<PathBuf>,
) -> Result<(), String> {
    let game = Game::from_key(game)
        .filter(|game| *game != Game::JediAcademy)
        .ok_or("use k1 or tsl")?;
    let install = discovery
        .get(game)
        .ok_or_else(|| format!("{}: not found (set {})", game.key(), game.env_var()))?;
    let index = DirIndex::of_install(install).map_err(|e| e.to_string())?;
    let resolver = Resolver::open(game, &index, Some(module), TextureQuality::High)
        .map_err(|e| e.to_string())?;
    let built = ModuleIr::build(module, &ResolverSource(&resolver))
        .map_err(|e| format!("{module}: {e:?}"))?;
    let all: Vec<_> = built
        .areas
        .iter()
        .flat_map(|area| area.rooms.iter())
        .collect();
    let wanted: Vec<String> = if rooms.is_empty() {
        all.iter()
            .map(|room| room.model.to_ascii_lowercase())
            .collect()
    } else {
        rooms.iter().map(|r| r.to_ascii_lowercase()).collect()
    };
    let out = out.unwrap_or_else(|| kjk_game::runtime::artifacts().join("rooms"));
    let single_file = wanted.len() == 1
        && out
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("glb"));
    for name in &wanted {
        let room = all
            .iter()
            .find(|room| room.model.eq_ignore_ascii_case(name))
            .ok_or_else(|| format!("{module}: no room {name}"))?;
        let (ir, walk) = viewer::room_for_export(&resolver, &room.model)?;
        let ir = ir.ok_or_else(|| format!("{name}: model missing"))?;
        let (bytes, manifest) = remaster_glb::export_room(&ir, &walk, room.position);
        let path = if single_file {
            out.clone()
        } else {
            out.join(format!("{name}.glb"))
        };
        write(&path, &bytes)?;
        let json_path = path.with_extension("json");
        write(
            &json_path,
            &serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?,
        )?;
        outln!(
            "{name}: {} meshes, {} triangles (cap {}), {} walkmesh triangles, offset {:?}, floor delta {}",
            ir.meshes.len(),
            manifest["tris"],
            manifest["tri_cap"],
            manifest["walk_tris"],
            room.position,
            floor_delta(&ir, &walk, room.position)
                .map_or("n/a".to_string(), |d| format!("{d:.3} m")),
        );
        outln!("  {}", path.display());
        outln!("  {}", json_path.display());
        // With KJK_REMASTER set: whether the installed override is accepted.
        if kjk_game::remaster::is_active() {
            match kjk_game::remaster::room_draw_meshes(&ir) {
                Some(drawn) => outln!(
                    "  remaster override accepted: {} meshes ({} added), {} triangles",
                    drawn.len(),
                    drawn.len().saturating_sub(ir.meshes.len()),
                    drawn.iter().map(|m| m.indices.len() / 3).sum::<usize>()
                ),
                None => outln!("  remaster override: none installed or refused (see log)"),
            }
        }
    }
    Ok(())
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// Median vertical gap between walkmesh vertices (moved into model space)
/// and the nearest drawn vertex straight above or below: catches an offset bug.
fn floor_delta(
    ir: &asset_odyssey::model::ModelIr,
    walk: &[[[f32; 3]; 3]],
    offset: [f32; 3],
) -> Option<f32> {
    let drawn: Vec<[f32; 3]> = ir
        .meshes
        .iter()
        .flat_map(|mesh| {
            let world = ir
                .nodes
                .get(mesh.node)
                .map_or(asset_odyssey::model::IDENTITY, |n| n.world);
            mesh.positions
                .iter()
                .map(move |p| remaster_glb::transform_point(&world, *p))
        })
        .collect();
    let mut gaps: Vec<f32> = walk
        .iter()
        .flatten()
        .step_by(7)
        .take(400)
        .filter_map(|w| {
            let w = [w[0] - offset[0], w[1] - offset[1], w[2] - offset[2]];
            drawn
                .iter()
                .filter(|d| (d[0] - w[0]).abs() < 0.5 && (d[1] - w[1]).abs() < 0.5)
                .map(|d| (d[2] - w[2]).abs())
                .reduce(f32::min)
        })
        .collect();
    if gaps.is_empty() {
        return None;
    }
    gaps.sort_by(f32::total_cmp);
    Some(gaps[gaps.len() / 2])
}
