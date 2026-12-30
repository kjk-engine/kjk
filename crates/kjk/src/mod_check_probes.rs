//! What `kjk mod check` says about small mods that this file writes
//! (`kjk sim probes --only "mod check"`). An installed game is not needed.

use std::process::ExitCode;

use sim::probe::Checks;

use crate::cli_mod::{OutputFormat, exec_check};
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

pub fn probes() -> Checks {
    vec![("seats of mounts", seats_of_mounts())]
}
