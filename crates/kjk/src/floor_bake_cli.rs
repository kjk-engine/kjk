//! `kjk bake-floor <module> --profile <profile.toml>`: shapes the floors a
//! ground file takes over (`kjk_game::floor_shape`) and writes the bake the
//! game draws them from (`kjk_game::floor_bake`): `ground/<area>.shape.bin`
//! and the water its basins hold, `ground/<area>.water.png` with
//! `ground/<area>.water.toml`, in the mod folder that holds the ground file,
//! or in `--out`. Opens no window.

mod silt;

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
    silt_rule: Option<&str>,
    silt_walls: bool,
    silt_contact: bool,
) -> ExitCode {
    match bake(
        discovery,
        (game, module),
        profile,
        out,
        silt_rule,
        silt_walls,
        silt_contact,
    ) {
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
    silt_rule: Option<&str>,
    silt_walls: bool,
    silt_contact: bool,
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
    let file = floor_bake::file_in(&folder, &area);
    let (bake, water, report) = match silt_rule {
        Some(rule) => silt::raise(&scene, &file, rule, silt_walls)?,
        None => floor_bake::bake(&scene.rooms, &scene.models, &scene.area_data, &walk)?,
    };
    if silt_contact {
        silt::contact::write(&scene, &bake, &folder)?;
    }
    let bytes = bake.encode();
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let fresh = file.with_extension("bin.new");
    std::fs::write(&fresh, &bytes).map_err(|e| format!("{}: {e}", fresh.display()))?;
    std::fs::rename(&fresh, &file).map_err(|e| format!("{}: {e}", file.display()))?;
    floor_bake::write_water(&file, &water)?;
    // The roots and pieces it placed, for the stamps and the meshes; an
    // older list goes when the area has no rules any more.
    let placed_file = kjk_game::floor_pieces::placed_file(&file);
    match &report.placed {
        Some(placed) => {
            placed.write(&placed_file)?;
            for note in &placed.notes {
                println!("bake-floor: {note}");
            }
            println!(
                "bake-floor: placed {} root lines and {} pieces into {}.",
                placed.root.len(),
                placed.piece.len(),
                placed_file.display()
            );
        }
        None if placed_file.is_file() => {
            std::fs::remove_file(&placed_file).map_err(|e| format!("{}: {e}", placed_file.display()))?;
        }
        None => {}
    }
    // KJK_FLOOR_DEBUG names a picture of the shape seen from above: red the
    // floor's height from 2 cm under the walkmesh (0) to 6 cm over it (255),
    // green the walkmesh's slope (255 at 1 in 4), blue the water's depth
    // (0.4 mm a step), black off the shaped part; its first row is the
    // lowest Y.
    if let Ok(debug) = std::env::var("KJK_FLOOR_DEBUG") && !water.relief.is_empty() {
        let mut pixels = Vec::with_capacity(water.depth.len() * 3);
        for ((h, d), g) in water.relief.iter().zip(&water.depth).zip(&water.slope) {
            let red = if h.is_nan() { 0 } else { ((h + 0.02) / 0.08 * 255.0).clamp(1.0, 255.0) as u8 };
            let green = if h.is_nan() { 0 } else { (g * 1020.0).clamp(0.0, 255.0) as u8 };
            pixels.extend_from_slice(&[red, green, (d / 0.0004).clamp(0.0, 255.0) as u8]);
        }
        image::RgbImage::from_raw(water.width as u32, water.height as u32, pixels)
            .ok_or("the debug picture's size")?
            .save(&debug)
            .map_err(|e| format!("{debug}: {e}"))?;
    }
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
