//! `kjk bake-walls <module> --profile <profile.toml>`: shapes the rock
//! walls of an area (`kjk_game::wall_shape`) and writes the bake that the
//! game and kjk Studio draw them from (`kjk_game::wall_bake`), as
//! `surface/shapes/<area>.bin` in the mod folder that holds the rock's
//! material file, or in `--out`. Opens no window.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use kjk_game::profile::LoadedProfile;
use kjk_game::{viewer, wall_bake};

pub fn run(
    discovery: &vfs::Discovery,
    (game, module): (&str, &str),
    profile: Option<&LoadedProfile>,
    out: Option<&Path>,
) -> ExitCode {
    match bake(discovery, (game, module), profile, out) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("bake-walls: {why}");
            ExitCode::FAILURE
        }
    }
}

fn bake(
    discovery: &vfs::Discovery,
    (game, module): (&str, &str),
    profile: Option<&LoadedProfile>,
    out: Option<&Path>,
) -> Result<(), String> {
    let started = Instant::now();
    let scene = viewer::module_rooms(discovery, game, module, profile)?;
    let loaded = started.elapsed().as_secs_f64();
    let area = scene.area_data.area().to_string();
    let folder: PathBuf = match out {
        Some(out) => out.to_path_buf(),
        None => rock_folder(profile).ok_or(
            "no mod folder of the profile has surface/materials.toml; name the folder to write into with --out",
        )?,
    };
    let (bake, report) = wall_bake::bake(&scene)?;
    let file = wall_bake::file_in(&folder, &area);
    let writing = Instant::now();
    let bytes = bake.encode();
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let fresh = file.with_extension("bin.new");
    std::fs::write(&fresh, &bytes).map_err(|e| format!("{}: {e}", fresh.display()))?;
    std::fs::rename(&fresh, &file).map_err(|e| format!("{}: {e}", file.display()))?;
    let written = writing.elapsed().as_secs_f64();
    println!(
        "bake-walls: {area}: shaped {} meshes and {} corners in {:.1} s ({:.1} s to sort the faces, {:.1} s to shape on every core), then wrote {} ({:.1} MB) in {:.1} s. Loading the rooms took {loaded:.1} s, and all of it {:.1} s.",
        report.meshes,
        report.corners,
        (report.build_ms + report.shape_ms) / 1000.0,
        report.build_ms / 1000.0,
        report.shape_ms / 1000.0,
        file.display(),
        bytes.len() as f64 / 1_000_000.0,
        written,
        started.elapsed().as_secs_f64()
    );
    if report.searches_outside > 0 {
        println!(
            "bake-walls: {} searches came from outside the sorted cells and went through every face. The shape is right, but the shaping was slower than it should be.",
            report.searches_outside
        );
    }
    Ok(())
}

/// The latest mod folder of `profile` that holds the rock's material file.
fn rock_folder(profile: Option<&LoadedProfile>) -> Option<PathBuf> {
    let profile = profile?;
    profile
        .profile
        .layers
        .iter()
        .rev()
        .filter(|layer| layer.enabled && layer.kind == vfs::profile::LayerKind::ModFolder)
        .filter_map(|layer| layer.path.as_ref())
        .map(|path| profile.base_dir.join(path))
        .find(|path| path.join("surface").join("materials.toml").is_file())
}
