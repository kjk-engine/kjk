//! `kjk bake-walls <module> --profile <profile.toml>`: shapes the rock
//! walls of an area (`kjk_game::wall_shape`) and writes the bake that the
//! game and kjk Studio draw them from (`kjk_game::wall_bake`), as
//! `surface/shapes/<area>.bin` in the mod folder that holds the rock's
//! material file, or in `--out`. Opens no window.
//!
//! With `--per-room`, or when the single file would pass the mod packer's
//! limit for one file, it writes one file per room in
//! `surface/shapes/<area>/` instead. With `--from <bake.bin>` it shapes
//! nothing: it writes the meshes of an existing bake file again, unchanged,
//! which splits that bake per room.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use kjk_game::profile::LoadedProfile;
use kjk_game::{viewer, wall_bake};

/// What `kjk bake-walls` was asked.
pub struct Asked<'a> {
    pub game: &'a str,
    pub module: &'a str,
    pub out: Option<&'a Path>,
    pub per_room: bool,
    pub from: Option<&'a Path>,
}

pub fn run(discovery: &vfs::Discovery, asked: &Asked, profile: Option<&LoadedProfile>) -> ExitCode {
    match bake(discovery, asked, profile) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("bake-walls: {why}");
            ExitCode::FAILURE
        }
    }
}

fn bake(
    discovery: &vfs::Discovery,
    asked: &Asked,
    profile: Option<&LoadedProfile>,
) -> Result<(), String> {
    let started = Instant::now();
    let folder: PathBuf = match asked.out {
        Some(out) => out.to_path_buf(),
        None => rock_folder(profile).ok_or(
            "no mod folder of the profile has surface/materials.toml; name the folder to write into with --out",
        )?,
    };
    if let Some(from) = asked.from {
        let bytes = std::fs::read(from).map_err(|e| format!("{}: {e}", from.display()))?;
        let read = wall_bake::Bake::decode(&bytes)
            .map_err(|why| format!("{} does not read: {why}", from.display()))?;
        let area = asked.module.to_ascii_lowercase();
        let written = write(&folder, &area, &bytes, true)?;
        println!(
            "bake-walls: {area}: wrote the {} of {} again as {written}, with no shaping.",
            read.summary(),
            from.display()
        );
        return Ok(());
    }
    let scene = viewer::module_rooms(discovery, asked.game, asked.module, profile)?;
    let loaded = started.elapsed().as_secs_f64();
    let area = scene.area_data.area().to_string();
    let (bake, report) = wall_bake::bake(&scene)?;
    let writing = Instant::now();
    let bytes = bake.encode();
    let written = write(&folder, &area, &bytes, asked.per_room)?;
    println!(
        "bake-walls: {area}: shaped {} meshes and {} corners in {:.1} s ({:.1} s to sort the faces, {:.1} s to shape on every core), then wrote {written} in {:.1} s. Loading the rooms took {loaded:.1} s, and all of it {:.1} s.",
        report.meshes,
        report.corners,
        (report.build_ms + report.shape_ms) / 1000.0,
        report.build_ms / 1000.0,
        report.shape_ms / 1000.0,
        writing.elapsed().as_secs_f64(),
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

/// Writes the bake file `bytes` of `area` into the mod folder `folder`: as
/// one file, or as one file per room when `per_room` is set or the one file
/// would pass the mod packer's limit for one file. Removes the other form
/// from `folder`, since a single file would hide the room files. Says what
/// it wrote.
fn write(folder: &Path, area: &str, bytes: &[u8], per_room: bool) -> Result<String, String> {
    let single = wall_bake::file_in(folder, area);
    let rooms = wall_bake::room_folder_in(folder, area);
    let too_big = bytes.len() > vfs::kjkm::MAX_ENTRY_UNCOMPRESSED;
    let shapes = single.parent().ok_or("the bake has no folder")?;
    std::fs::create_dir_all(shapes).map_err(|e| format!("{}: {e}", shapes.display()))?;
    if !per_room && !too_big {
        let fresh = single.with_extension("bin.new");
        std::fs::write(&fresh, bytes).map_err(|e| format!("{}: {e}", fresh.display()))?;
        std::fs::rename(&fresh, &single).map_err(|e| format!("{}: {e}", single.display()))?;
        if rooms.is_dir() {
            std::fs::remove_dir_all(&rooms).map_err(|e| format!("{}: {e}", rooms.display()))?;
        }
        return Ok(format!(
            "{} ({:.1} MB)",
            single.display(),
            bytes.len() as f64 / 1_000_000.0
        ));
    }
    let files = wall_bake::Bake::split_rooms(bytes)?;
    let fresh = rooms.with_extension("new");
    if fresh.exists() {
        std::fs::remove_dir_all(&fresh).map_err(|e| format!("{}: {e}", fresh.display()))?;
    }
    std::fs::create_dir_all(&fresh).map_err(|e| format!("{}: {e}", fresh.display()))?;
    let mut largest = 0;
    for (stem, file) in &files {
        let path = fresh.join(format!("{stem}.bin"));
        std::fs::write(&path, file).map_err(|e| format!("{}: {e}", path.display()))?;
        largest = largest.max(file.len());
    }
    if largest > vfs::kjkm::MAX_ENTRY_UNCOMPRESSED {
        return Err(format!(
            "one room's file is {:.1} MB, over the mod packer's limit of 32 MiB for one file; it was left in {}",
            largest as f64 / 1_000_000.0,
            fresh.display()
        ));
    }
    if rooms.exists() {
        std::fs::remove_dir_all(&rooms).map_err(|e| format!("{}: {e}", rooms.display()))?;
    }
    std::fs::rename(&fresh, &rooms).map_err(|e| format!("{}: {e}", rooms.display()))?;
    if single.is_file() {
        std::fs::remove_file(&single).map_err(|e| format!("{}: {e}", single.display()))?;
    }
    let why = if per_room {
        "as asked"
    } else {
        "because one file would pass the mod packer's limit of 32 MiB"
    };
    Ok(format!(
        "{} files, one per room, {why}, into {} ({:.1} MB in all, the largest {:.1} MB)",
        files.len(),
        rooms.display(),
        files.iter().map(|(_, f)| f.len()).sum::<usize>() as f64 / 1_000_000.0,
        largest as f64 / 1_000_000.0
    ))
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
