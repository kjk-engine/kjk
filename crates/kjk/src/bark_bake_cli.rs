//! `kjk bake-bark <module> --profile <profile.toml>`: shapes the trees of an
//! area that its bark takes (`kjk_game::bark_shape`) and writes the bake
//! that the game and kjk Studio draw them from (`kjk_game::bark_bake`), as
//! `surface/shapes/<area>-bark.bin` in the mod folder that holds the
//! material file, or in `--out`. Opens no window.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use kjk_game::profile::LoadedProfile;
use kjk_game::{bark_bake, viewer};

pub fn run(
    discovery: &vfs::Discovery,
    (game, module): (&str, &str),
    profile: Option<&LoadedProfile>,
    out: Option<&Path>,
) -> ExitCode {
    match bake(discovery, (game, module), profile, out) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("bake-bark: {why}");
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
        None => material_folder(profile).ok_or(
            "no mod folder of the profile has surface/materials.toml; name the folder to write into with --out",
        )?,
    };
    let shaping = Instant::now();
    let (bake, report) = bark_bake::bake(&scene)?;
    let shaped = shaping.elapsed().as_secs_f64();
    println!("room\tmesh\ttriangles\tshaped\tnearest_m\tmedian_m\tfurthest_m");
    for (room, mesh, was, now, [near, median, far]) in &report.trees {
        println!("{room}\t{mesh}\t{was}\t{now}\t{near:.2}\t{median:.2}\t{far:.2}");
    }
    let file = bark_bake::file_in(&folder, &area);
    let bytes = bark_bake::encode(&bake);
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let fresh = file.with_extension("bin.new");
    std::fs::write(&fresh, &bytes).map_err(|e| format!("{}: {e}", fresh.display()))?;
    std::fs::rename(&fresh, &file).map_err(|e| format!("{}: {e}", file.display()))?;
    println!(
        "bake-bark: {area}: shaped {} trees from {} to {} triangles ({} corners) in {shaped:.1} s, then wrote {} ({:.1} MB). Loading the rooms took {loaded:.1} s, and all of it {:.1} s.",
        report.meshes,
        report.triangles_before,
        report.triangles,
        report.corners,
        file.display(),
        bytes.len() as f64 / 1_000_000.0,
        started.elapsed().as_secs_f64()
    );
    Ok(())
}

/// The latest mod folder of `profile` that holds a material file, whose
/// first bark the area draws.
fn material_folder(profile: Option<&LoadedProfile>) -> Option<PathBuf> {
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
