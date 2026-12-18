//! `kjk bake-floor <module> --profile <profile.toml>`: shapes the floors a
//! ground file takes over (`kjk_game::floor_shape`) and writes the bake the
//! game draws them from (`kjk_game::floor_bake`): `ground/<area>.shape.bin`
//! and the water its basins hold, `ground/<area>.water.png` with
//! `ground/<area>.water.toml`, in the mod folder that holds the ground file,
//! or in `--out`. Opens no window.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use kjk_game::profile::LoadedProfile;
use kjk_game::{floor_bake, viewer};

pub fn run(
    discovery: &vfs::Discovery,
    (game, module): (&str, &str),
    profile: Option<&LoadedProfile>,
    out: Option<&Path>,
) -> ExitCode {
    match bake(discovery, (game, module), profile, out) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("bake-floor: {why}");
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
    let (scene, walk) = viewer::module_floor_rooms(discovery, game, module, profile)?;
    let loaded = started.elapsed().as_secs_f64();
    let area = scene.area_data.area().to_string();
    let folder: PathBuf = match out {
        Some(out) => out.to_path_buf(),
        None => ground_folder(profile, &area).ok_or(
            "no mod folder of the profile has the area's ground file; name the folder to write into with --out",
        )?,
    };
    let (bake, water, report) =
        floor_bake::bake(&scene.rooms, &scene.models, &scene.area_data, &walk)?;
    let file = floor_bake::file_in(&folder, &area);
    let bytes = bake.encode();
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let fresh = file.with_extension("bin.new");
    std::fs::write(&fresh, &bytes).map_err(|e| format!("{}: {e}", fresh.display()))?;
    std::fs::rename(&fresh, &file).map_err(|e| format!("{}: {e}", file.display()))?;
    floor_bake::write_water(&file, &water)?;
    println!(
        "bake-floor: {area}: shaped {} meshes into {} corners in {:.1} s, and filled {} cells of {:.0} cm with water, the deepest {:.1} cm deep. Wrote {} ({:.1} MB) and its water map {} by {} cells. Loading the rooms took {loaded:.1} s, and all of it {:.1} s.",
        report.meshes,
        report.corners,
        report.took_ms as f64 / 1000.0,
        report.wet_cells,
        water.cell * 100.0,
        report.deepest_m * 100.0,
        file.display(),
        bytes.len() as f64 / 1_000_000.0,
        water.width,
        water.height,
        started.elapsed().as_secs_f64()
    );
    Ok(())
}

/// The latest mod folder of `profile` that holds the ground file of `area`.
fn ground_folder(profile: Option<&LoadedProfile>, area: &str) -> Option<PathBuf> {
    let profile = profile?;
    profile
        .profile
        .layers
        .iter()
        .rev()
        .filter(|layer| layer.enabled && layer.kind == vfs::profile::LayerKind::ModFolder)
        .filter_map(|layer| layer.path.as_ref())
        .map(|path| profile.base_dir.join(path))
        .find(|path| {
            path.join("ground")
                .join(format!("{}.toml", area.to_ascii_lowercase()))
                .is_file()
        })
}
