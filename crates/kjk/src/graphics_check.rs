//! `kjk graphics-check`: pictures of the same views under many graphics
//! settings, for a player whose graphics card draws something wrong. The
//! game is started once for each setup (`SETUPS`), each time from the
//! player's own settings with one thing changed. The setups whose pictures
//! come out right name the part of the renderer at fault.
//!
//! The views are the player's newest save (the player stands where the
//! fault shows, saves and quits) and a fixed place in each game
//! (`SCENES`). In each one the lightsaber is lit, and two views are taken,
//! the second with the camera turned around the character. Each view is
//! taken twice, a few frames apart. How many 16x16-pixel squares changed
//! between the two measures the flicker, and a map of them, one pixel for
//! each square, shows where.
//!
//! The results go into zips of under 9 MB each, so each fits Discord's
//! limit of 10 MB for a file. Each zip has the `note.txt` and `system.txt`
//! of a bug report, so the team's report-intake takes it. The player's own
//! settings and saves are never changed. Each run reads a settings file of
//! the check's own and a copy of the save.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{Duration, Instant};

use image::imageops::FilterType;
use image::{DynamicImage, GrayImage, Luma, RgbImage};
use kjk_game::report::{self, Identity, Part};
use serde_json::{Value, json};

/// The settings that turn every ray-traced effect off.
const RT_OFF: &[(&str, &str)] = &[
    ("display.rt_direct", "off"),
    ("display.rt_gi", "false"),
    ("display.rt_reflections", "false"),
];

/// The settings that turn every screen-space and fog effect off.
const EFFECTS_OFF: &[(&str, &str)] = &[
    ("display.ambient_occlusion", "off"),
    ("display.ssr", "off"),
    ("display.soft_particles", "false"),
    ("display.volumetrics", "off"),
    ("display.contact_shadows", "false"),
];

/// One way of drawing tried: the player's own settings with `settings` put
/// over them, and `env` set for the run.
struct Setup {
    name: &'static str,
    /// What it changes, for the player and for the team.
    what: &'static str,
    settings: &'static [&'static [(&'static str, &'static str)]],
    env: &'static [(&'static str, &'static str)],
}

/// A setup that changes settings.
const fn with(
    name: &'static str,
    what: &'static str,
    settings: &'static [&'static [(&'static str, &'static str)]],
) -> Setup {
    Setup {
        name,
        what,
        settings,
        env: &[],
    }
}

/// A setup that sets an environment variable. These switches have no
/// option in the menus.
const fn env(
    name: &'static str,
    what: &'static str,
    env: &'static [(&'static str, &'static str)],
) -> Setup {
    Setup {
        name,
        what,
        settings: &[],
        env,
    }
}

const SETUPS: &[Setup] = &[
    with("own", "your own settings", &[]),
    with(
        "classic",
        "Lighting at Classic",
        &[&[("display.lighting", "classic")]],
    ),
    with("aa-off", "Anti-Aliasing Off", &[&[("display.msaa", "1")]]),
    with("aa-4x", "Anti-Aliasing 4x", &[&[("display.msaa", "4")]]),
    with("aa-taa", "Anti-Aliasing TAA", &[&[("display.msaa", "taa")]]),
    with(
        "aa-fsr",
        "Anti-Aliasing FSR at native size",
        &[&[("display.msaa", "fsr_native")]],
    ),
    with("rt-off", "every ray-traced effect off", &[RT_OFF]),
    with(
        "rt-direct-off",
        "RT Direct Lighting off",
        &[&[("display.rt_direct", "off")]],
    ),
    with(
        "ao-off",
        "Ambient Occlusion off",
        &[&[("display.ambient_occlusion", "off")]],
    ),
    with(
        "ssr-off",
        "screen-space reflections off",
        &[&[("display.ssr", "off")]],
    ),
    with(
        "soft-particles-off",
        "Soft Particles off",
        &[&[("display.soft_particles", "false")]],
    ),
    with(
        "volumetrics-off",
        "Volumetrics off",
        &[&[("display.volumetrics", "off")]],
    ),
    with(
        "contact-shadows-off",
        "Contact Shadows off",
        &[&[("display.contact_shadows", "false")]],
    ),
    with(
        "pbr-off",
        "PBR materials off",
        &[&[("display.pbr", "false")]],
    ),
    with(
        "bare",
        "every effect off, with your own Lighting and Anti-Aliasing",
        &[RT_OFF, EFFECTS_OFF],
    ),
    env(
        "no-depth-prepass",
        "no depth prepass",
        &[("KJK_DEPTH_PREPASS", "none")],
    ),
    env(
        "tiled-lights-off",
        "tiled lights off",
        &[("KJK_TILED_LIGHTS", "off")],
    ),
    env(
        "fsr-fp16-off",
        "FSR without half precision",
        &[("KJK_FSR_FP16", "off")],
    ),
    env(
        "wide-shaders-off",
        "wide shader variants off",
        &[("KJK_WIDE_SHADERS", "off")],
    ),
    env(
        "dx12",
        "DirectX 12 in place of Vulkan",
        &[("WGPU_BACKEND", "dx12")],
    ),
];

/// The setups a fixed place runs: enough to tell whether it shows the
/// fault, and whether DirectX 12 does too.
const FIXED: &[&str] = &["own", "aa-off", "dx12"];

/// Where the pictures are taken.
struct Scene {
    name: &'static str,
    what: &'static str,
    /// How the game is started. Empty for the save, which `--load` opens.
    args: &'static [&'static str],
    /// Commands run once the world is up, before the pictures.
    setup: &'static str,
    /// The setups it runs. Every one when empty.
    setups: &'static [&'static str],
}

/// The fixed places start as plain levels, not arenas, so no debug panel
/// covers the view. The Endar Spire starts in walk mode, because its
/// scripts would open Trask's conversation over the corridor. In walk mode
/// the camera does not turn, so its second view is the first one again,
/// a few seconds later.
const SCENES: &[Scene] = &[
    Scene {
        name: "save",
        what: "your newest save",
        args: &[],
        setup: "wait 3s",
        setups: &[],
    },
    Scene {
        name: "peragus",
        what: "KOTOR 2's Peragus mining tunnels",
        args: &["play", "--stage", "102per"],
        setup: "wait 3s",
        setups: FIXED,
    },
    Scene {
        name: "endar-spire",
        what: "KOTOR's Endar Spire",
        args: &["play", "--stage", "end_m01ab", "--walk"],
        setup: "wait 3s",
        setups: FIXED,
    },
];

/// The views, each a command that turns the camera first: none for the
/// camera as it is, then around the character.
const TURNS: [Option<&str>; 2] = [None, Some("ui camera orbit 40 -5")];
/// Frames between a view's two pictures.
const FLICKER_FRAMES: u32 = 5;
/// The side of the squares the flicker is counted in, in pixels. The AMD
/// fault draws squares of this size.
const SQUARE: u32 = 16;
/// A square counts as changed when its pixels changed by more than this
/// on average (of 255, at the channel that changed most).
const CHANGED: u64 = 12;
/// The widest picture kept. A wider one is shrunk by the smallest whole
/// factor that makes it fit, so the fault's squares stay squares. The
/// squares' maps keep the screen's own detail.
const KEPT_WIDTH: u32 = 960;
/// The most bytes in one zip: under Discord's 10 MB with room to spare.
const ZIP_BYTES: usize = 9_000_000;
/// The most bytes of warnings kept from one run's log.
const LOG_BYTES: usize = 32 * 1024;
/// How long one run may take before it is stopped.
const RUN_LIMIT: Duration = Duration::from_secs(300);
/// The start of the error of a run that never reached its place, such as
/// a save the game would not load.
const NOT_OPENED: &str = "the place did not open";
/// What comes between a failed run's error and its log's last lines.
const LOG_ENDS: &str = "; the log ends: ";

pub struct Options {
    pub exe: Option<PathBuf>,
    /// The save to load, in place of the newest.
    pub save: Option<String>,
    /// Only these scenes. Every one when empty.
    pub scenes: Vec<String>,
    /// Only these setups. Every one when empty.
    pub setups: Vec<String>,
    /// Where the zips go, in place of `graphics-check` here.
    pub out: Option<PathBuf>,
    /// Runs with no window, to try the check itself.
    pub headless: bool,
    /// The size of a headless run's frame.
    pub size: (u32, u32),
}

/// What the runs share.
struct Check {
    exe: PathBuf,
    /// The check's own folder: the settings files and the copied save.
    work: PathBuf,
    /// The player's own settings, read once.
    own: BTreeMap<String, String>,
    save: Option<String>,
    headless: bool,
    size: (u32, u32),
    identity: Identity,
}

/// What one run left: its line of the results, and its files.
struct Done {
    result: Value,
    pictures: Vec<Part>,
    log: Option<Part>,
}

pub fn graphics_check(options: Options) -> ExitCode {
    let exe = match options.exe.clone().map_or_else(std::env::current_exe, Ok) {
        Ok(exe) => exe,
        Err(error) => {
            outln!("cannot find kjk itself: {error}");
            return ExitCode::FAILURE;
        }
    };
    let work = std::env::temp_dir().join(format!("kjk-graphics-check-{}", std::process::id()));
    if let Err(error) = std::fs::create_dir_all(&work) {
        outln!("{}: {error}", work.display());
        return ExitCode::FAILURE;
    }
    let save = match prepare_save(&work, options.save.as_deref()) {
        Ok(save) => save,
        Err(error) => {
            outln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let check = Check {
        exe,
        work,
        own: own_settings(),
        save,
        headless: options.headless,
        size: options.size,
        identity: Identity::here(),
    };
    let plan = plan(&options, check.save.is_some());
    outln!(
        "kjk's graphics check: {} runs of the game, about a minute each. Please leave the mouse and keyboard alone until it ends.",
        plan.len()
    );
    if check.save.is_none() {
        outln!("No save was found, so only the fixed places are pictured.");
    }
    let mut results = Vec::new();
    let mut pictures = Vec::new();
    let mut logs = Vec::new();
    let mut failed_scenes: Vec<&str> = Vec::new();
    for (index, (scene, setup)) in plan.iter().enumerate() {
        outln!(
            "[{}/{}] {}, {}",
            index + 1,
            plan.len(),
            scene.what,
            setup.what
        );
        let started = Instant::now();
        let done = if failed_scenes.contains(&scene.name) {
            Err("skipped, because this place did not open before".to_string())
        } else {
            check.run(scene, setup)
        };
        let seconds = started.elapsed().as_secs_f64();
        match done {
            Ok(mut done) => {
                done.result["seconds"] = json!((seconds * 10.0).round() / 10.0);
                outln!("  done in {seconds:.0} s");
                results.push(done.result);
                pictures.extend(done.pictures);
                logs.extend(done.log);
            }
            Err(error) => {
                // The log's last lines go in the zip, not on the screen.
                let short = error.split(LOG_ENDS).next().unwrap_or(&error);
                outln!("  failed: {short}");
                // A place that does not open stays shut in every setup. A
                // fixed place that fails is a game not installed, and a save
                // that does not open may come from a newer kjk.
                if setup.name == "own" && (!scene.args.is_empty() || error.starts_with(NOT_OPENED))
                {
                    failed_scenes.push(scene.name);
                }
                results.push(json!({
                    "scene": scene.name,
                    "setup": setup.name,
                    "what": setup.what,
                    "seconds": (seconds * 10.0).round() / 10.0,
                    "error": check.identity.scrub(&error),
                }));
            }
        }
    }
    let _ = std::fs::remove_dir_all(&check.work);
    let zips = match write_zips(&options, &check, &results, pictures, logs) {
        Ok(zips) => zips,
        Err(error) => {
            outln!("cannot write the results: {error}");
            return ExitCode::FAILURE;
        }
    };
    outln!("");
    match zips.len() {
        1 => outln!("The check is done. It made one zip file:"),
        count => outln!("The check is done. It made {count} zip files:"),
    }
    for zip in &zips {
        outln!("  {}", zip.display());
    }
    outln!("Please post all of them in the Discord thread, in one message.");
    if let Some(first) = zips.first() {
        report::show_file(first);
    }
    ExitCode::SUCCESS
}

/// Each scene's setups, in order: the save's first, as it shows the fault
/// where the player saw it.
fn plan(options: &Options, have_save: bool) -> Vec<(&'static Scene, &'static Setup)> {
    let named =
        |list: &[String], name: &str| list.is_empty() || list.iter().any(|item| item == name);
    SCENES
        .iter()
        .filter(|scene| named(&options.scenes, scene.name))
        .filter(|scene| have_save || !scene.args.is_empty())
        .flat_map(|scene| {
            SETUPS
                .iter()
                .filter(move |setup| scene.setups.is_empty() || scene.setups.contains(&setup.name))
                .map(move |setup| (scene, setup))
        })
        .filter(|(_, setup)| named(&options.setups, setup.name))
        // DirectX 12 is there only on Windows.
        .filter(|(_, setup)| cfg!(windows) || setup.name != "dx12")
        .collect()
}

/// The player's settings file, as the game reads it. Empty when there is
/// none, which is the game's defaults.
fn own_settings() -> BTreeMap<String, String> {
    let file = std::env::var_os("KJK_SETTINGS")
        .map(PathBuf::from)
        .or_else(|| {
            store::kjk_folder(|name| std::env::var(name).ok())
                .map(|folder| folder.join("settings.json"))
        });
    let mut values: BTreeMap<String, String> = file
        .and_then(|file| std::fs::read_to_string(file).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or(BTreeMap::new());
    // A change waiting for "Keep these settings?" is put back on start, and
    // must not be.
    values.remove(kjk_game::settings::RESTORE);
    values.remove(kjk_game::settings::UNDO_ON_START);
    values
}

/// The save the runs load (`id` or the newest), copied into the check's
/// own saves folder. `None` when the player has none.
fn prepare_save(work: &Path, id: Option<&str>) -> Result<Option<String>, String> {
    let Some(theirs) = saves::folder(|key| std::env::var(key).ok()) else {
        return Ok(None);
    };
    let listing = saves::list(&theirs);
    let chosen = match id {
        Some(id) => Some(id.to_string()),
        None => (listing.saves.iter())
            .map(|(id, _)| id)
            .find(|id| !listing.damaged.contains(id))
            .cloned(),
    };
    let Some(chosen) = chosen else {
        return Ok(None);
    };
    let (from, to) = (theirs.join(&chosen), work.join("saves").join(&chosen));
    if !from.is_dir() {
        return Err(format!("there is no save {chosen}"));
    }
    std::fs::create_dir_all(&to).map_err(|error| error.to_string())?;
    for entry in std::fs::read_dir(&from).map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        if entry.path().is_file() {
            std::fs::copy(entry.path(), to.join(entry.file_name()))
                .map_err(|error| error.to_string())?;
        }
    }
    Ok(Some(chosen))
}

/// The commands of a run: the world, the saber lit, then each view's two
/// pictures, and a dump with the card's details.
fn script(scene: &Scene) -> String {
    let mut commands = vec!["wait world", scene.setup, "ui holster", "wait 5s"]
        .into_iter()
        .map(str::to_string)
        .collect::<Vec<_>>();
    for (view, turn) in TURNS.iter().enumerate() {
        if let Some(turn) = turn {
            commands.push(turn.to_string());
            commands.push("wait 3s".into());
        }
        commands.push(format!("screenshot view{view}a"));
        commands.push(format!("wait {FLICKER_FRAMES}f"));
        commands.push(format!("screenshot view{view}b"));
    }
    commands.push("dump check".into());
    commands.push("quit".into());
    commands.join("; ")
}

impl Check {
    /// The player's settings with `setup`'s put over them, and nothing the
    /// check does not need: no autosave and no tutorial boxes.
    fn settings_for(&self, setup: &Setup) -> BTreeMap<String, String> {
        let mut values = self.own.clone();
        for (key, value) in setup.settings.iter().flat_map(|group| group.iter()) {
            values.insert(key.to_string(), value.to_string());
        }
        // A named preset puts its own values back on load (`refresh_preset`).
        if !setup.settings.is_empty() {
            values.insert("display.preset".into(), "custom".into());
        }
        values.insert("game.autosave".into(), "false".into());
        values.insert("feedback.tutorials".into(), "false".into());
        values
    }

    fn run(&self, scene: &Scene, setup: &Setup) -> Result<Done, String> {
        let settings = self.work.join(format!("settings-{}.json", setup.name));
        let text =
            serde_json::to_string(&self.settings_for(setup)).map_err(|error| error.to_string())?;
        std::fs::write(&settings, text)
            .map_err(|error| format!("{}: {error}", settings.display()))?;
        let mut command = Command::new(&self.exe);
        match (scene.args, &self.save) {
            ([], Some(save)) => command.args(["--load", save.as_str()]),
            ([], None) => return Err("no save".into()),
            (args, _) => command.args(args),
        };
        if self.headless {
            let (width, height) = self.size;
            command.args(["--headless", "--size", &format!("{width}x{height}")]);
        }
        command
            .args(["--cmds", &script(scene)])
            .env("KJK_SETTINGS", &settings)
            .env("KJK_SAVES", self.work.join("saves"))
            .env("KJK_MUTE", "1")
            .env("KJK_MOVIES", "0")
            .envs(setup.env.iter().copied());
        let ran = crate::game_run::run(command, RUN_LIMIT)?;
        let done = self.gather(&ran.folder, scene, setup);
        let _ = std::fs::remove_dir_all(&ran.folder);
        done.map_err(|error| format!("{error} (exit {:?})", ran.status))
    }

    /// A finished run's pictures, flicker counts, card details and warnings.
    fn gather(&self, folder: &Path, scene: &Scene, setup: &Setup) -> Result<Done, String> {
        let log = std::fs::read_to_string(folder.join("kjk.log")).unwrap_or(String::new());
        let stem = format!("check-{}-{}", scene.name, setup.name);
        let mut views = Vec::new();
        let mut pictures = Vec::new();
        for view in 0..TURNS.len() {
            let open = |which: &str| image::open(folder.join(format!("view{view}{which}.png")));
            let Ok(first) = open("a") else {
                continue;
            };
            let map = open("b")
                .ok()
                .and_then(|second| changed_squares(&first.to_rgb8(), &second.to_rgb8()));
            let name = format!("{stem}-{}.png", view + 1);
            let map_name = format!("{stem}-{}-map.png", view + 1);
            views.push(json!({
                "picture": name,
                "size": [first.width(), first.height()],
                "changed_squares": map.as_ref().map(|map| map.pixels().filter(|pixel| pixel[0] > 0).count()),
                "squares": map.as_ref().map(|map| map.width() * map.height()),
                "map": map.as_ref().map(|_| &map_name),
            }));
            pictures.push(png(name, &shrunk(&first))?);
            if let Some(map) = map {
                pictures.push(png(map_name, &DynamicImage::ImageLuma8(map))?);
            }
        }
        if views.is_empty() {
            // The line that says why the session did not start, such as a
            // save from a newer kjk, comes before the log's last lines.
            let mut lines: Vec<&str> = (log.lines())
                .filter(|line| line.contains("did not start"))
                .collect();
            let tail: Vec<&str> = log.lines().rev().take(6).collect();
            for line in tail.into_iter().rev() {
                if !lines.contains(&line) {
                    lines.push(line);
                }
            }
            let why = if log.contains("wait world: not reached") {
                NOT_OPENED
            } else {
                "no pictures"
            };
            return Err(format!(
                "{why}{LOG_ENDS}{}",
                self.identity.scrub(&lines.join(" | "))
            ));
        }
        let dump: Value = std::fs::read(folder.join("check.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or(Value::Null);
        let warnings = warnings(&log, LOG_BYTES);
        Ok(Done {
            result: json!({
                "scene": scene.name,
                "setup": setup.name,
                "what": setup.what,
                "adapter": dump["facts"]["render_adapter"],
                "views": views,
            }),
            pictures,
            log: (!warnings.is_empty()).then(|| Part {
                name: format!("{stem}.log"),
                bytes: self.identity.scrub(&warnings).into_bytes(),
                text: true,
            }),
        })
    }
}

/// Which of `first`'s squares (`SQUARE`) differ from `second`'s: a map
/// with one pixel for each square, white where it changed. `None` when
/// the two are not of one size.
fn changed_squares(first: &RgbImage, second: &RgbImage) -> Option<GrayImage> {
    if first.dimensions() != second.dimensions() {
        return None;
    }
    let (across, down) = (first.width() / SQUARE, first.height() / SQUARE);
    Some(GrayImage::from_fn(across, down, |column, row| {
        let total: u64 = (0..SQUARE * SQUARE)
            .map(|at| {
                let (x, y) = (column * SQUARE + at % SQUARE, row * SQUARE + at / SQUARE);
                let (a, b) = (first.get_pixel(x, y), second.get_pixel(x, y));
                (0..3)
                    .map(|channel| u64::from(a[channel].abs_diff(b[channel])))
                    .max()
                    .unwrap_or(0)
            })
            .sum();
        Luma([if total > CHANGED * u64::from(SQUARE * SQUARE) {
            255
        } else {
            0
        }])
    }))
}

/// `picture` shrunk to at most `KEPT_WIDTH` wide.
fn shrunk(picture: &DynamicImage) -> DynamicImage {
    let factor = picture.width().div_ceil(KEPT_WIDTH).max(1);
    match factor {
        1 => picture.clone(),
        _ => picture.resize_exact(
            picture.width() / factor,
            picture.height() / factor,
            FilterType::Triangle,
        ),
    }
}

/// `picture` as a PNG file of the zip, named `name`.
fn png(name: String, picture: &DynamicImage) -> Result<Part, String> {
    let mut bytes = Vec::new();
    picture
        .write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )
        .map_err(|error| error.to_string())?;
    Ok(Part {
        name,
        bytes,
        text: false,
    })
}

/// `log`'s warnings and errors, the last ones that fit in `most` bytes.
fn warnings(log: &str, most: usize) -> String {
    let mut kept: Vec<&str> = Vec::new();
    let mut bytes = 0;
    for line in log
        .lines()
        .rev()
        .filter(|line| line.contains("WARN") || line.contains("ERROR"))
    {
        bytes += line.len() + 1;
        if bytes > most {
            break;
        }
        kept.push(line);
    }
    kept.reverse();
    kept.iter().map(|line| format!("{line}\n")).collect()
}

/// The results as a table, one line for each run.
fn summary(results: &[Value]) -> String {
    let mut text = format!(
        "{:<12} {:<20} {}\n",
        "place", "setup", "changed squares in each view, or why it failed"
    );
    for result in results {
        let outcome = match result["error"].as_str() {
            Some(error) => format!("failed: {error}"),
            None => (result["views"].as_array().into_iter().flatten())
                .map(
                    |view| match (view["changed_squares"].as_u64(), view["squares"].as_u64()) {
                        (Some(changed), Some(all)) => format!("{changed} of {all}"),
                        _ => "-".to_string(),
                    },
                )
                .collect::<Vec<_>>()
                .join(", "),
        };
        text += &format!(
            "{:<12} {:<20} {outcome}\n",
            result["scene"].as_str().unwrap_or(""),
            result["setup"].as_str().unwrap_or("")
        );
    }
    text
}

/// The results packed into zips of under `ZIP_BYTES`, in `options.out` or
/// `graphics-check` here (the kjk folder's when this one cannot be
/// written).
fn write_zips(
    options: &Options,
    check: &Check,
    results: &[Value],
    pictures: Vec<Part>,
    logs: Vec<Part>,
) -> Result<Vec<PathBuf>, String> {
    let out = match &options.out {
        Some(out) => out.clone(),
        None => {
            let here = PathBuf::from("graphics-check");
            match std::fs::create_dir_all(&here) {
                Ok(()) => here,
                Err(_) => store::kjk_folder(|name| std::env::var(name).ok())
                    .ok_or("no folder to write to")?
                    .join("graphics-check"),
            }
        }
    };
    std::fs::create_dir_all(&out).map_err(|error| format!("{}: {error}", out.display()))?;
    // Not `canonicalize`: on Windows it gives a `\\?\` path, which
    // Explorer does not open.
    let out = std::path::absolute(&out).unwrap_or(out);
    let card = results
        .iter()
        .map(|result| &result["adapter"])
        .find(|adapter| !adapter.is_null())
        .cloned()
        .unwrap_or(Value::Null);
    let system = format!(
        "{}card {}\n",
        report::system_text(None),
        serde_json::to_string(&card).unwrap_or(String::new())
    );
    let display: BTreeMap<&String, &String> = (check.own.iter())
        .filter(|(key, _)| key.starts_with("display."))
        .collect();
    let text = |name: &str, body: String| Part {
        name: name.into(),
        bytes: check.identity.scrub(&body).into_bytes(),
        text: true,
    };
    let mut first = vec![
        text(
            "check.json",
            serde_json::to_string_pretty(&json!({ "card": card, "runs": results }))
                .unwrap_or(String::new()),
        ),
        text(
            "settings.json",
            serde_json::to_string_pretty(&display).unwrap_or(String::new()),
        ),
    ];
    first.extend(logs);
    // Each zip's files after its note and system text: the first zip's
    // results, then the pictures in order, a new zip whenever the next one
    // would not fit.
    let mut groups: Vec<Vec<Part>> = vec![first];
    for picture in pictures {
        let full = groups.last().is_some_and(|group| {
            group.iter().map(|part| part.bytes.len()).sum::<usize>() + picture.bytes.len()
                > ZIP_BYTES
        });
        if full {
            groups.push(Vec::new());
        }
        groups.last_mut().expect("a group").push(picture);
    }
    let count = groups.len();
    let stamp = report::stamped(&out, "kjk-graphics-check", "zip");
    let stem = stamp
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("kjk-graphics-check")
        .to_string();
    let mut written = Vec::new();
    for (index, group) in groups.into_iter().enumerate() {
        let note = format!(
            "kjk graphics check, zip {} of {count}. Please post every zip of this check in one message.\n\n{}",
            index + 1,
            summary(results)
        );
        let mut parts = vec![text("note.txt", note), text("system.txt", system.clone())];
        parts.extend(group);
        let path = out.join(format!("{stem}-{}.zip", index + 1));
        std::fs::write(&path, report::packed(&parts, &[]))
            .map_err(|error| format!("{}: {error}", path.display()))?;
        written.push(path);
    }
    Ok(written)
}
