//! What `kjk mod check` says about small mods that this file writes
//! (`kjk sim probes --only "mod check"`). An installed game is not needed.

use std::path::Path;
use std::process::ExitCode;

use record::ModManifest;
use sim::probe::Checks;

use crate::cli_mod::{OutputFormat, exec_check};
use crate::cli_mod_wasm::{never, view_mods_checked};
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
"#;

/// The names in the seats of a mount are checked like those in the seats of a vehicle.
fn seats_of_mounts() -> Result<String, String> {
    const FILE: &str = "records/dewback.rec.toml";
    let with = |dewback: &str| checked(&[("mod.toml", RIDER), (FILE, dewback)]);
    with(DEWBACK)?;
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
        ("faction", "rider:faction/herd"),
    ] {
        let wrong = format!("{DEWBACK}{field} = \"{value}\"\n");
        let path = format!("seats.passenger.{field}");
        refused(with(&wrong), &[&path, value])?;
    }
    Ok("A wrong channel, animation and faction are named".to_string())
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

pub fn probes() -> Checks {
    vec![
        ("seats of mounts", seats_of_mounts()),
        ("notices of scripts", notices_of_scripts()),
    ]
}
