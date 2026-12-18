//! `kjk bake-hanging <module> --profile <profile.toml>`: computes the 3D
//! surface measure field (`kjk_game::hanging_bake`) over the area's reshaped
//! rock walls and any `mesh` hosts named in `flora/<area>.hanging.toml`, and
//! writes the field cache (`flora/<area>.hanging.field.bin`) into the mod
//! folder that holds the rules file, or into `--out`. Opens no window.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use kjk_game::hanging::{self, MEASURES};
use kjk_game::profile::LoadedProfile;
use kjk_game::{hanging_bake, viewer};

pub fn run(
    discovery: &vfs::Discovery,
    (game, module): (&str, &str),
    profile: Option<&LoadedProfile>,
    out: Option<&Path>,
) -> ExitCode {
    match bake(discovery, (game, module), profile, out) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("bake-hanging: {why}");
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
    let inputs = viewer::module_hanging_inputs(discovery, game, module, profile)?;
    let loaded = started.elapsed().as_secs_f64();
    let area = inputs.area_data.area().to_string();
    let (rules_root, rules_file) = inputs.area_data.hanging_file().ok_or_else(|| {
        format!("no mod folder of the profile has flora/{area}.hanging.toml")
    })?;
    let rules = hanging::HangingRules::read(rules_root, rules_file)?;
    let folder: PathBuf = match out {
        Some(out) => out.to_path_buf(),
        None => rules_root.to_path_buf(),
    };

    let (field, report) = hanging_bake::bake_field(&rules, &inputs)?;
    let file = hanging::field_file_in(&folder, &area);
    let writing = Instant::now();
    let bytes = field.encode();
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let fresh = file.with_extension("bin.new");
    std::fs::write(&fresh, &bytes).map_err(|e| format!("{}: {e}", fresh.display()))?;
    std::fs::rename(&fresh, &file).map_err(|e| format!("{}: {e}", file.display()))?;
    let written = writing.elapsed().as_secs_f64();

    println!(
        "bake-hanging: {area}: sampled {} points across {} host triangles ({} solid occluders) in {:.2} s, wrote {} ({:.1} MB) in {:.2} s. Loading took {loaded:.2} s, total {:.2} s.",
        report.samples,
        report.host_triangles,
        report.occluder_triangles,
        report.took_ms as f64 / 1000.0,
        file.display(),
        bytes.len() as f64 / 1_000_000.0,
        written,
        started.elapsed().as_secs_f64()
    );
    for (idx, name) in MEASURES.iter().enumerate() {
        let (min, p50, p90, max) = report.stats[idx];
        println!("  {name:<7} min={min:6.2}  p50={p50:6.2}  p90={p90:6.2}  max={max:6.2}");
    }
    Ok(())
}
