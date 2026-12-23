//! `kjk mod drive`: the vehicles of a mod on a test ground.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;

use record::{ContentFiles, ModManifest, collect_rec_files, parse_record_file};
use serde_json::{Value, json};
use sim::Medium;
use vehicle_api::{Stop, Trial, VehicleDef, trial};
use vfs::Game;

/// The media that the test has a ground for, each with its name.
const MEDIA: [(Medium, &str); 2] = [(Medium::Air, "ground"), (Medium::Vacuum, "space")];

pub fn run(
    dir: Option<&Path>,
    vehicle: Option<&str>,
    msec: u32,
    as_json: bool,
) -> Result<String, String> {
    let mut content = Vec::new();
    let mut named = ContentFiles::new();
    let mut changed = BTreeSet::new();
    let mut game = Game::Kotor1;
    if let Some(dir) = dir {
        let manifest = ModManifest::from_file(&dir.join("mod.toml"))?;
        game = manifest.game;
        let folder = dir.join("records");
        let files = if folder.is_dir() {
            collect_rec_files(&folder, &folder).map_err(|error| error.to_string())?
        } else {
            Vec::new()
        };
        let mut patches = Vec::new();
        for (name, path) in &files {
            let shown = format!("{}/records/{name}", manifest.id);
            patches.extend(parse_record_file(path, &shown)?);
        }
        patches.retain(|patch| patch.record.is_content());
        changed.extend(patches.iter().map(|patch| patch.record.to_string()));
        named = crate::cli_mod_records::files(&[(&manifest, dir)])?;
        content.push((manifest.id, patches));
    }
    let records = crate::cli_mod_records::with(game, &content, named)?;
    let catalog = crate::cli_mod_records::vehicles(&records)?;

    let wanted = |def: &&VehicleDef| match vehicle {
        Some(name) => def.name == name || short(&def.name) == name,
        None => dir.is_none() || uses(def, &changed),
    };
    let driven: Vec<&VehicleDef> = catalog.vehicles().filter(wanted).collect();
    if driven.is_empty() {
        let known: Vec<&str> = catalog.vehicles().map(|def| def.name.as_str()).collect();
        return Err(match vehicle {
            Some(name) => format!(
                "there is no vehicle `{name}`. The vehicles are {}",
                known.join(", ")
            ),
            None => "the mod adds and changes no vehicle".to_string(),
        });
    }

    let gravity = rules::movement::air::GRAVITY * collision::UNIT;
    let mut text = String::new();
    let mut list = Vec::new();
    for def in driven {
        for (medium, ground) in MEDIA {
            let Some(result) = trial(&catalog, def, medium, gravity, msec) else {
                continue;
            };
            list.push(as_value(def, ground, &result));
            if !text.is_empty() {
                text.push('\n');
            }
            let _ = writeln!(text, "{} ({ground})", def.name);
            for (name, value) in lines(&result) {
                let _ = writeln!(text, "  {name:<28}{value}");
            }
        }
    }
    if as_json {
        let all = json!({ "msec": msec, "vehicles": list });
        return serde_json::to_string_pretty(&all).map_err(|error| error.to_string());
    }
    Ok(text.trim_end().to_string())
}

/// The name of a record without its owner and its kind.
fn short(id: &str) -> &str {
    id.rsplit_once('/').map_or(id, |(_, name)| name)
}

/// Whether one of the `changed` records has to do with this vehicle.
fn uses(def: &VehicleDef, changed: &BTreeSet<String>) -> bool {
    let record = &def.record;
    let tunings = record.tuning.of_media().map(|(.., name)| name);
    std::iter::once(def.name.as_str())
        .chain(tunings.into_iter().flatten())
        .chain(record.loadout.values().map(String::as_str))
        .any(|name| changed.contains(name))
}

fn lines(result: &Trial) -> Vec<(&'static str, String)> {
    let stop = |stop: Option<Stop>| match stop {
        Some(Stop { seconds, metres }) => format!("{metres:.1} m in {seconds:.2} s"),
        None => "never stops".to_string(),
    };
    let mut lines = Vec::new();
    if let Some(height) = result.height_m {
        lines.push(("Height over the ground", format!("{height:.2} m")));
    }
    lines.push(("Top speed", format!("{:.1} m/s", result.top_speed)));
    lines.push((
        "Time to 90% of that",
        format!("{:.2} s", result.nearly_top_s),
    ));
    if let Some(speed) = result.boost_speed {
        lines.push(("Speed with boost", format!("{speed:.1} m/s")));
    }
    lines.push(("Stops with the brake", stop(result.brakes)));
    lines.push(("Stops without the throttle", stop(result.coasts)));
    for (name, turn) in [
        "Pitches while standing",
        "Turns while standing",
        "Rolls while standing",
    ]
    .into_iter()
    .zip(result.turns)
    {
        if turn > 0.0 {
            lines.push((name, format!("{turn:.1} degrees per second")));
        }
    }
    lines.push((
        "Turns at top speed",
        format!("{:.1} degrees per second", result.turns_at_speed),
    ));
    if let Some(circle) = result.circle_m {
        lines.push(("Circle at top speed", format!("{circle:.1} m wide")));
    }
    lines
}

fn as_value(def: &VehicleDef, ground: &str, result: &Trial) -> Value {
    let stop = |stop: Option<Stop>| {
        stop.map(|stop| json!({ "seconds": stop.seconds, "metres": stop.metres }))
    };
    json!({
        "vehicle": def.name,
        "where": ground,
        "height_m": result.height_m,
        "top_speed_m_s": result.top_speed,
        "seconds_to_90_percent": result.nearly_top_s,
        "boost_speed_m_s": result.boost_speed,
        "brake": stop(result.brakes),
        "coast": stop(result.coasts),
        "standing_turn_deg_s": {
            "pitch": result.turns[0],
            "yaw": result.turns[1],
            "roll": result.turns[2],
        },
        "top_speed_turn_deg_s": result.turns_at_speed,
        "circle_m": result.circle_m,
    })
}
