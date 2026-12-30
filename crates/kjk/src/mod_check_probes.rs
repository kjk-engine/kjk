//! What `kjk mod check` says about small mods that this file writes
//! (`kjk sim probes --only "mod check"`). An installed game is not needed.

use std::path::Path;
use std::process::ExitCode;

use record::{ModManifest, parse_record_toml};
use sim::probe::Checks;

use crate::cli_mod::{OutputFormat, exec_check};
use crate::cli_mod_pkg::{PackCompression, exec_pack};
use crate::cli_mod_wasm::{never, view_mods_checked};
use crate::mod_names::unknown_animations;
use crate::sample_mods::{scratch, write_files};

/// Checks a mod of `files`, where a warning is an error too. The error is what the check says.
fn checked(files: &[(&str, &str)]) -> Result<(), String> {
    let folder = scratch("mod-check");
    write_files(folder.path(), files)?;
    match exec_check(folder.path(), OutputFormat::Text, true) {
        (ExitCode::SUCCESS, _) => Ok(()),
        (_, why) => Err(why),
    }
}

/// The check has to refuse a mod and say each of `wanted`.
fn refused(checked: Result<(), String>, wanted: &[&str]) -> Result<(), String> {
    let Err(says) = checked else {
        return Err(format!("the check does not say {wanted:?}"));
    };
    match wanted.iter().find(|wanted| !says.contains(**wanted)) {
        Some(lacks) => Err(format!("the check does not say {lacks:?}: {says}")),
        None => Ok(()),
    }
}

/// A mod with a key for its own channel `reins`, and a creature with two seats.
const RIDER: &str = r#"
[mod]
id = "rider"
name = "Rider"
version = "1.0.0"
game = "k1"
tier = 1
engine_api = "0.3"

[capabilities]
records = true
inputs = true

[inputs.whistle]
name = "Whistle"
default_key = "KeyB"
kind = "action"
tag = 1
channel = "reins"
"#;

const DEWBACK: &str = r#"
schema = 1
record = "rider:mount/dewback"

[fields]
name = "Dewback"
creatures = ["rider_dewback"]
size_m = [4.0, 2.0, 2.6]
turn_deg_s = 60.0
accel_m_s2 = 3.0
brake_m_s2 = 6.0
rest_s = 10.0

[fields.gaits.walk]
speed_m_s = 2.0

[fields.seats.rider]
kind = "pilot"
at = [0.2, 0.0, 2.2]
pose = "kjk.vehicles:anim/ride_upright"
channels = ["flight", "rider:reins"]

[fields.seats.passenger]
order = 1
kind = "passenger"
at = [-0.7, 0.0, 2.2]
enter_ms = 900
leave_ms = 800
"#;

const HERD: &str = r#"
schema = 1
record = "rider:faction/herd"

[fields]
name = "Dewback Herders"

[fields.ranks.herder]
rank = 0
title = "Herder"
"#;

/// The names in the seats of a mount are checked like those in the seats of a vehicle.
fn seats_of_mounts() -> Result<String, String> {
    const FILE: &str = "records/dewback.rec.toml";
    const FACTION_FILE: &str = "records/herd.rec.toml";
    let with =
        |dewback: &str| checked(&[("mod.toml", RIDER), (FACTION_FILE, HERD), (FILE, dewback)]);
    with(DEWBACK)?;
    let with_rank = format!("{DEWBACK}faction = \"rider:faction/herd\"\nrank = \"herder\"\n");
    with(&with_rank)?;
    let other_channel = DEWBACK.replace("rider:reins", "rider:rains");
    refused(
        with(&other_channel),
        &[
            "has a seat with the channel `rider:reins`",
            "the seat `rider` has the channel `rider:rains`, but no key belongs to it",
        ],
    )?;
    for (field, value) in [
        ("pose", "rider:anim/ride"),
        ("enter", "rider:anim/mount"),
        ("leave", "rider:anim/dismount"),
        ("faction", "rider:faction/missing"),
    ] {
        let wrong = format!("{DEWBACK}{field} = \"{value}\"\n");
        let path = format!("seats.passenger.{field}");
        refused(with(&wrong), &[&path, value])?;
    }
    let wrong_rank = format!("{DEWBACK}faction = \"rider:faction/herd\"\nrank = \"herdre\"\n");
    refused(with(&wrong_rank), &["seats.passenger.rank", "herdre"])?;
    let wrong_crew = format!("{DEWBACK}channels = [\"weapon.0\"]\ncrew = \"rider:gunner/none\"\n");
    refused(
        with(&wrong_crew),
        &["seats.passenger.crew", "rider:gunner/none"],
    )?;
    Ok("A wrong channel, animation, faction, rank and crew gunner are named".to_string())
}

/// When the game is there, the check also looks for the animations of the game that seats name.
fn animations_of_the_game() -> Result<String, String> {
    let known = ["sit", "animloop01", "choke"].map(str::to_string).into();
    let seats = format!(
        "{DEWBACK}pose = \"Sit\"\nenter = \"sitt\"\nleave = \"rider:anim/off\"\n[fields.seats.boy]\npose = \"speeder_ride\"\n"
    );
    const POD_OBJECT: &str = r#"
schema = 1
record = "rider:object/adrift"
[fields]
name = "Adrift"
use_m = 20.0
[fields.seats.body]
kind = "passenger"
at = [0.0, 0.0, 0.0]
pose = "choke"
enter = "chokee"
enter_ms = 500
leave = "driftt"
leave_ms = 500
"#;
    let mut patches = parse_record_toml(&seats, "dewback.rec.toml")?;
    patches.extend(parse_record_toml(POD_OBJECT, "adrift.rec.toml")?);
    let found: Vec<_> = (patches.iter())
        .flat_map(|patch| unknown_animations(patch, &known))
        .collect();
    let mut sorted = found.clone();
    sorted.sort_unstable();
    let wanted = [
        ("enter", "chokee"),
        ("enter", "sitt"),
        ("leave", "driftt"),
        ("pose", "speeder_ride"),
    ];
    match sorted == wanted {
        true => {
            Ok("Four names are wrong across mounts and objects, and five are right".to_string())
        }
        false => Err(format!("{found:?}")),
    }
}

/// What the check says about a drawing module that waits for the notices of a mod. The module is not
/// there, so the check ends with an error after this.
fn waits(mods: &[&str]) -> Result<Vec<String>, String> {
    let mods = mods.iter().map(|text| ModManifest::from_toml(text));
    let mods = mods.collect::<Result<Vec<_>, _>>()?;
    let nowhere = Path::new("no such folder");
    let mods: Vec<_> = mods.iter().map(|manifest| (manifest, nowhere)).collect();
    let mut warnings = Vec::new();
    let _ = view_mods_checked(&mods, mods.len() > 1, &never, &mut warnings);
    Ok(warnings)
}

/// A script can send notices as a module can (`emit_notice`). Only a mod without any code cannot.
fn notices_of_scripts() -> Result<String, String> {
    if !kjk_game::mod_hooks::WASM_MODS {
        return Ok("skipped, because this program has no WASM modules".to_string());
    }
    let manifest = |id: &str, capabilities: &str, sections: &str| {
        format!(
            "[mod]\nid = \"{id}\"\nname = \"{id}\"\nversion = \"1.0.0\"\ngame = \"k1\"\ntier = 2\nengine_api = \"0.3\"\n[capabilities]\n{capabilities}\n{sections}"
        )
    };
    const SCRIPTS: &str = "[scripts]\nentry = \"scripts/main.rhai\"\n";
    const VIEW: &str = "[view_wasm]\nmodule = \"view.wasm\"\nnotices = [\"teller\"]\n";
    let both = "scripts = true\nview_wasm = true";
    let with_script = manifest("teller", both, &format!("{SCRIPTS}{VIEW}"));
    let without = manifest("teller", "view_wasm = true", VIEW);
    let reader = manifest("reader", "view_wasm = true", VIEW);
    let teller = manifest("teller", "scripts = true", SCRIPTS);
    let mute = manifest("teller", "", "");
    let warns = "which has no `[wasm]`, `[sim]` or `[scripts]` section";
    for (what, mods, wanted) in [
        ("its own script", vec![&*with_script], None),
        ("no code", vec![&*without], Some(warns)),
        ("the script of a mod", vec![&*reader, &*teller], None),
        ("a mod without code", vec![&*reader, &*mute], Some(warns)),
        (
            "no mod",
            vec![&*reader, &*reader],
            Some("is not in this profile"),
        ),
    ] {
        let found = waits(&mods)?;
        let is_right = match wanted {
            Some(wanted) => !found.is_empty() && found.iter().all(|says| says.contains(wanted)),
            None => found.is_empty(),
        };
        if !is_right {
            return Err(format!("{what}: {found:?}, not {wanted:?}"));
        }
    }
    Ok("A warning comes only for a mod without code and for a missing one".to_string())
}

/// A mod with a map of one room, which a cut of the mod `cuts` makes.
const LANE: &str = r#"
[mod]
id = "lane"
name = "Lane"
version = "1.0.0"
game = "k1"
tier = 1
engine_api = "0.4"

[requires]
mods = ["cuts"]

[capabilities]
maps = true
ja_assets = true
"#;

const LANE_MAP: &str = r#"
schema_version = 1
module = "lane"
title = "The Lane"
base = "danm13"
entry = [0.0, 0.0, 0.0]
entry_facing = 90.0

[[room]]
ja_level = "maps/lane.bsp"
ja_room = "hall"
from = [0.0, 0.0, 0.0]
position = [0.0, 0.0, 0.0]
"#;

const CUTS: &str = r#"
[mod]
id = "cuts"
name = "Cuts"
version = "1.0.0"
game = "k1"
tier = 1
engine_api = "0.4"

[capabilities]
ja_assets = true
"#;

const LANE_CUT: &str = r#"
schema_version = 1
level = "maps/lane.bsp"
digest = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
rest = "hall"
"#;

/// A mod with a module that is no module, so that only the reading of the file is tried.
const STILL: &str = r#"
[mod]
id = "still"
name = "Still"
version = "1.0.0"
game = "k1"
tier = 3
engine_api = "0.3"

[capabilities]
wasm = true

[wasm]
module = "still.wasm"

[wasm.hooks]
kjk_on_damage = 0
"#;

/// What `kjk mod` says when somebody calls it with `words` in `folder`.
fn called(folder: &Path, words: &[&str]) -> Result<String, String> {
    let program = std::env::current_exe().map_err(|error| error.to_string())?;
    let mut command = std::process::Command::new(program);
    command.arg("mod").args(words).current_dir(folder);
    let done = command.output().map_err(|error| error.to_string())?;
    let text = [done.stdout, done.stderr].concat();
    Ok(String::from_utf8_lossy(&text).into_owned())
}

/// The commands find what they need when somebody names a mod from its own folder or from the one
/// around it.
fn short_paths() -> Result<String, String> {
    const MISSING: &str = "no cut for Jedi Academy level";
    let scratch = scratch("short-paths");
    let around = scratch.path();
    write_files(
        around,
        &[
            ("lane/mod.toml", LANE),
            ("lane/maps/lane.toml", LANE_MAP),
            ("still/mod.toml", STILL),
            ("still/still.wasm", "no module"),
        ],
    )?;
    let lane = around.join("lane");
    let alone = called(around, &["check", "lane"])?;
    if !alone.contains(MISSING) {
        return Err(format!("without the other mod: {alone}"));
    }
    let finds = |what: &str, folder: &Path, path: &str| {
        let said = called(folder, &["check", path])?;
        match said.contains(MISSING) || !said.contains("lane") {
            true => Err(format!("{what} is not found from `{path}`: {said}")),
            false => Ok(()),
        }
    };
    let cuts = [
        ("cuts/mod.toml", CUTS),
        ("cuts/ja/cuts/lane.toml", LANE_CUT),
    ];
    write_files(around, &cuts)?;
    finds("the folder beside the mod", around, "lane")?;
    finds("the folder beside the mod", &lane, ".")?;
    finds("the folder beside the mod", &lane, "mod.toml")?;
    let (folder, package) = (around.join("cuts"), around.join("cuts-1.0.0.kjkmod"));
    let packed = exec_pack(
        &folder,
        Some(&package),
        PackCompression::Deflate,
        None,
        OutputFormat::Text,
    );
    let (ExitCode::SUCCESS, _) = packed else {
        return Err(packed.1);
    };
    std::fs::remove_dir_all(&folder).map_err(|error| error.to_string())?;
    finds("the package beside the mod", around, "lane")?;
    finds("the package beside the mod", &lane, ".")?;
    let bench = called(
        &around.join("still"),
        &["bench", "mod.toml", "--ticks", "1"],
    )?;
    if bench.contains("cannot be read") || !bench.contains("still") {
        return Err(format!(
            "the module beside `mod.toml` is not found: {bench}"
        ));
    }
    Ok("The mods beside a mod and the module in its folder are found".to_string())
}

/// `kjk bake collision` and `room_export` write to a bare file name in the current folder as well
/// as to a file inside a new subfolder.
fn bare_output_files() -> Result<String, String> {
    let scratch = scratch("bake-bare");
    let folder = scratch.path();
    std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
    let mesh = kjk_game::model_glb::GlbMesh {
        name: "hull".to_string(),
        positions: vec![[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 2.0, 1.0]],
        indices: vec![0, 1, 2],
        ..kjk_game::model_glb::GlbMesh::default()
    };
    let glb = kjk_game::model_glb::write_glb(&[mesh], serde_json::json!({}));
    std::fs::write(folder.join("ship.glb"), glb).map_err(|error| error.to_string())?;
    let program = std::env::current_exe().map_err(|error| error.to_string())?;
    for out in ["ship.kjkcol", "shapes/ship.kjkcol"] {
        let done = std::process::Command::new(&program)
            .args(["bake", "collision", "ship.glb", "--out", out])
            .current_dir(folder)
            .output()
            .map_err(|error| error.to_string())?;
        if !done.status.success() {
            let text = [done.stdout, done.stderr].concat();
            return Err(format!(
                "`kjk bake collision --out {out}` failed: {}",
                String::from_utf8_lossy(&text)
            ));
        }
        let bytes = std::fs::read(folder.join(out)).map_err(|error| error.to_string())?;
        let tree = collision::BoxTree::read(&bytes)?;
        if tree.is_empty() {
            return Err(format!("{out} has no boxes"));
        }
    }
    crate::room_export::ensure_parent(Path::new("room.glb"))?;
    let nested = folder.join("exported/room.glb");
    crate::room_export::ensure_parent(&nested)?;
    if !folder.join("exported").is_dir() {
        return Err("ensure_parent did not create the subfolder".to_string());
    }
    Ok("`kjk bake collision` and `room_export` write bare file names and subfolders".to_string())
}

pub fn probes() -> Checks {
    vec![
        ("seats of mounts", seats_of_mounts()),
        ("animations of the game", animations_of_the_game()),
        ("notices of scripts", notices_of_scripts()),
        ("short paths", short_paths()),
        ("bare output files", bare_output_files()),
    ]
}
