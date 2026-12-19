//! `kjk bake-hanging <module> --profile <profile.toml>`: computes (or reuses)
//! the 3D surface measure field (`flora/<area>.hanging.field.bin`) over the
//! area's reshaped rock walls and `mesh` hosts, then places every layer's
//! hanging holds into `flora/<area>.hanging.bin`. Opens no window.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use kjk_game::hanging::{self, Field, MEASURES};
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

fn write_atomic(file: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let fresh = file.with_extension("bin.new");
    std::fs::write(&fresh, bytes).map_err(|e| format!("{}: {e}", fresh.display()))?;
    std::fs::rename(&fresh, file).map_err(|e| format!("{}: {e}", file.display()))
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

    // Try reusing the cached surface field when the walls, floor, rooms and
    // host selectors have not changed.
    let expected_field_key = hanging_bake::field_key(
        &rules,
        &inputs.rooms,
        &inputs.models,
        &inputs.area_data,
        inputs.wall_shapes.as_deref(),
        inputs.floor_shapes.as_deref(),
        inputs.bark_ref(),
    );
    let field_file = hanging::field_file_in(&folder, &area);
    let cached_field = [Some(field_file.as_path()), inputs.area_data.hanging_field_file()]
        .into_iter()
        .flatten()
        .find_map(|path| {
            let t0 = Instant::now();
            let bytes = std::fs::read(path).ok()?;
            let field = Field::decode(&bytes).ok()?;
            if field.key == expected_field_key {
                Some((field, path.to_path_buf(), t0.elapsed().as_secs_f64()))
            } else {
                None
            }
        });

    let field = if let Some((field, path, read_s)) = cached_field {
        println!(
            "bake-hanging: {area}: reused cached field {} ({} samples, read in {read_s:.2} s; load {loaded:.2} s).",
            path.display(),
            field.samples.len()
        );
        field
    } else {
        let (field, report) = hanging_bake::bake_field(&rules, &inputs)?;
        let writing = Instant::now();
        let bytes = field.encode();
        write_atomic(&field_file, &bytes)?;
        let written = writing.elapsed().as_secs_f64();
        println!(
            "bake-hanging: {area}: sampled {} points across {} host triangles ({} solid occluders) in {:.2} s, wrote {} ({:.1} MB) in {:.2} s (load {loaded:.2} s).",
            report.samples,
            report.host_triangles,
            report.occluder_triangles,
            report.took_ms as f64 / 1000.0,
            field_file.display(),
            bytes.len() as f64 / 1_000_000.0,
            written,
        );
        for (idx, name) in MEASURES.iter().enumerate() {
            let (min, p50, p90, max) = report.stats[idx];
            println!("  {name:<7} min={min:6.2}  p50={p50:6.2}  p90={p90:6.2}  max={max:6.2}");
        }
        field
    };

    // Place holds and write `flora/<area>.hanging.bin`.
    let (bake, holds_report) = hanging_bake::place_holds(&rules, &field, &inputs)?;
    let bake_file = hanging::bake_file_in(&folder, &area);
    let writing = Instant::now();
    let bytes = bake.encode();
    write_atomic(&bake_file, &bytes)?;
    let written = writing.elapsed().as_secs_f64();
    println!(
        "bake-hanging: {area}: placed {} holds and grew {} strands ({} joints: {} touching, {} free; avg {:.2} m, max {:.2} m) in {:.2} s (max surface gap {:.3} mm), wrote {} ({:.2} MB) in {:.2} s. Total {:.2} s.",
        holds_report.total_holds,
        holds_report.strands,
        holds_report.joints,
        holds_report.touching_joints,
        holds_report.free_joints,
        holds_report.avg_strand_m,
        holds_report.max_strand_m,
        holds_report.took_ms as f64 / 1000.0,
        holds_report.max_gap_m * 1000.0,
        bake_file.display(),
        bytes.len() as f64 / 1_000_000.0,
        written,
        started.elapsed().as_secs_f64()
    );
    if holds_report.max_gap_m >= 0.01
        && let Some(worst) = bake
            .holds
            .iter()
            .max_by(|a, b| a.surface_gap_m.total_cmp(&b.surface_gap_m))
    {
        let kind = bake.kind_names.get(usize::from(worst.kind)).map_or("?", String::as_str);
        let room = bake.rooms.get(usize::from(worst.room)).map_or("?", String::as_str);
        println!(
            "bake-hanging: the largest gap is a {kind} hold in room {room} at {:.2} {:.2} {:.2}",
            worst.position[0], worst.position[1], worst.position[2]
        );
    }
    if holds_report.max_gap_m >= 0.01 {
        eprintln!(
            "bake-hanging: warning: max surface gap {:.2} mm exceeds 10 mm!",
            holds_report.max_gap_m * 1000.0
        );
    }
    for (name, count) in &holds_report.per_kind {
        println!("  kind  {name:<18} {count:>6}");
    }
    for (name, count) in &holds_report.per_layer {
        println!("  layer {name:<18} {count:>6}");
    }
    for (name, count, metres) in &holds_report.strands_per_kind {
        println!("  grew  {name:<18} {count:>6} strands, {metres:.0} m");
    }
    Ok(())
}
