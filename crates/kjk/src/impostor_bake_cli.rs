//! `kjk bake-impostors <module> [--kind <kind>] --profile <profile.toml>`:
//! bakes impostor kinds (`kjk_game::impostor`) from their sources into
//! their pictures and numbers, next to each kind file or in `--out`. With
//! `--kind` it bakes that kind. Without it, it bakes every kind that the
//! area's background file names. Opens no window.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use kjk_game::impostor::{self, BakeInfo};
use kjk_game::profile::LoadedProfile;

pub fn run(
    discovery: &vfs::Discovery,
    (game, module): (&str, &str),
    kind: Option<&str>,
    profile: Option<&LoadedProfile>,
    out: Option<&Path>,
) -> ExitCode {
    match bake_all(discovery, (game, module), kind, profile, out) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("bake-impostors: {why}");
            ExitCode::FAILURE
        }
    }
}

/// The profile's mod folders, in load order.
fn mod_folders(profile: Option<&LoadedProfile>) -> Vec<PathBuf> {
    let Some(profile) = profile else {
        return Vec::new();
    };
    profile
        .profile
        .layers
        .iter()
        .filter(|layer| layer.enabled && layer.kind == vfs::profile::LayerKind::ModFolder)
        .filter_map(|layer| layer.path.as_ref())
        .map(|path| profile.base_dir.join(path))
        .collect()
}

fn bake_all(
    discovery: &vfs::Discovery,
    (game, module): (&str, &str),
    kind: Option<&str>,
    profile: Option<&LoadedProfile>,
    out: Option<&Path>,
) -> Result<(), String> {
    let folders = mod_folders(profile);
    let mods: Vec<&Path> = folders.iter().map(PathBuf::as_path).collect();
    let area = module.to_ascii_lowercase();
    let kinds: Vec<String> = match kind {
        Some(kind) => vec![kind.to_ascii_lowercase()],
        None => {
            let (_, band) = kjk_game::impostor_band::find(mods.iter().copied(), &area)
                .ok_or_else(|| {
                    format!("no mod folder of the profile has background/{area}.toml; name a kind with --kind")
                })??;
            band.kind_names()
        }
    };
    for name in kinds {
        bake_one(discovery, game, &area, &name, &mods, profile, out)?;
    }
    Ok(())
}

fn bake_one(
    discovery: &vfs::Discovery,
    game: &str,
    area: &str,
    name: &str,
    mods: &[&Path],
    profile: Option<&LoadedProfile>,
    out: Option<&Path>,
) -> Result<(), String> {
    let started = Instant::now();
    let kind = impostor::find_kind(mods.iter().copied(), name)
        .ok_or_else(|| format!("no mod folder of the profile has impostors/{name}.toml"))??;
    let sources = kjk_game::impostor_bake::sources(discovery, game, &kind, profile)?;
    let loaded = started.elapsed().as_secs_f64();
    for line in &sources.taken {
        println!("bake-impostors: {name}: takes {line}");
    }
    let baking = Instant::now();
    let atlas = impostor::bake(
        &sources.meshes,
        kind.kind.frames,
        kind.kind.frame_px,
        kind.kind.alpha_cut,
    )?;
    let baked = baking.elapsed().as_secs_f64();
    let info = BakeInfo {
        format: impostor::FORMAT.into(),
        kind: name.into(),
        frames: atlas.frames,
        frame_px: atlas.frame_px,
        radius_m: atlas.radius_m,
        centre_m: atlas.centre_m.to_array(),
        low_m: atlas.low_m.to_array(),
        high_m: atlas.high_m.to_array(),
        source_pivot_m: sources.pivot.to_array(),
        sources: impostor::source_prints(&kind, mods, &sources.textures),
        textures: sources.textures,
    };
    let folder = out.map_or_else(|| kind.root.clone(), Path::to_path_buf);
    let written = impostor::write(&folder, name, &atlas, &info)?;
    let triangles: usize = sources.meshes.iter().map(|m| m.indices.len() / 3).sum();
    println!(
        "bake-impostors: {area}: {name}: baked {} meshes ({triangles} triangles) into {} by {} views of {} pixels, a sphere of {:.2} m around a point {:.2} m over the pivot, in {baked:.1} s. Reading the source took {loaded:.1} s. Wrote {}.",
        sources.meshes.len(),
        atlas.frames,
        atlas.frames,
        atlas.frame_px,
        atlas.radius_m,
        atlas.centre_m.z,
        written
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join(", ")
    );
    Ok(())
}
