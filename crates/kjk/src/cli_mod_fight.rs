//! `kjk mod fight`: the ship fights of a mod, played without a player.

use std::fmt::Write as _;
use std::path::Path;
use std::sync::Arc;

use record::parse_record_toml;
use serde_json::{Value, json};
use sim::fight_trial::{self, Outcome};
use vehicle_api::records::DisconnectPolicy;
use vehicle_api::{EncounterDef, VehicleCatalog, VehicleDef};

use crate::cli_mod_records::{OfMod, of_mod, short, vehicles};

/// The pilot of a ship whose record names none.
const PILOT: &str = "kjk.vehicles:pilot/regular";

/// The owner of the changes that the trial itself makes.
const OWNER: &str = "kjk.trial";

pub fn run(
    dir: &Path,
    fight: Option<&str>,
    runs: u32,
    seconds: u32,
    as_json: bool,
) -> Result<String, String> {
    let own = of_mod(Some(dir))?;
    let catalog = vehicles(&own.records, &own.plugins)?;
    // A fight on a lane has no ship of the players, so it cannot be tried out alone.
    let in_modules = || (catalog.encounters()).filter(|fight| fight.record.ship.is_some());
    let wanted = |encounter: &&EncounterDef| {
        fight.is_none_or(|name| encounter.name == name || short(&encounter.name) == name)
    };
    let fights: Vec<EncounterDef> = in_modules().filter(wanted).cloned().collect();
    if fights.is_empty() {
        let known: Vec<&str> = in_modules()
            .map(|encounter| encounter.name.as_str())
            .collect();
        return Err(match (fight, known.is_empty()) {
            (Some(name), false) => format!(
                "there is no fight `{name}`. The fights are {}",
                known.join(", ")
            ),
            _ => "the mod has no `encounter` record for a module".to_string(),
        });
    }
    let mut text = String::new();
    let mut list = Vec::new();
    for encounter in &fights {
        let catalog = Arc::new(piloted(&own, &catalog, encounter)?);
        let outcomes = (0..runs)
            .map(|run| fight_trial::run(&catalog, encounter, u64::from(run) + 1, seconds))
            .collect::<Result<Vec<Outcome>, String>>()?;
        list.push(json!({
            "encounter": encounter.name,
            "runs": outcomes.iter().map(as_value).collect::<Vec<_>>(),
        }));
        if !text.is_empty() {
            text.push('\n');
        }
        let _ = writeln!(text, "{}", encounter.name);
        for (run, outcome) in outcomes.iter().enumerate() {
            let _ = writeln!(text, "  {:>3}. {}", run + 1, line(outcome));
        }
        let _ = writeln!(text, "  {}", sum(&outcomes));
    }
    if as_json {
        return serde_json::to_string_pretty(&json!({ "status": "ok", "fights": list }))
            .map_err(|error| error.to_string());
    }
    Ok(text.trim_end().to_string())
}

/// The vehicles for the trial of `encounter`. The ship of the players has to fly by
/// itself. When its record does not say so, it gets a pilot here.
fn piloted(
    own: &OfMod,
    catalog: &VehicleCatalog,
    encounter: &EncounterDef,
) -> Result<VehicleCatalog, String> {
    let ship = (encounter.record.ship.as_ref())
        .and_then(|own| catalog.named(sim::InternId::of(&own.ship)));
    let flies = |vehicle: &VehicleDef| {
        vehicle.record.on_disconnect == DisconnectPolicy::Ai && vehicle.record.autopilot.is_some()
    };
    let Some((vehicle, _)) = ship.filter(|(vehicle, _)| !flies(vehicle)) else {
        return Ok(catalog.clone());
    };
    let pilot = vehicle.record.autopilot.as_deref().unwrap_or(PILOT);
    let change = format!(
        "schema = 1\nrecord = \"{}\"\n[fields]\non_disconnect = \"ai\"\nautopilot = \"{pilot}\"\n",
        vehicle.name
    );
    let change = parse_record_toml(&change, "trial.rec.toml").map_err(|error| error.to_string())?;
    let records = own.records.clone().with(&[(OWNER.to_string(), change)])?;
    vehicles(&records, &own.plugins)
}

fn line(outcome: &Outcome) -> String {
    let end = match outcome.won {
        Some(true) => "won",
        Some(false) => "lost",
        None => "no end",
    };
    let first = (outcome.downed_s.first()).map_or_else(
        || "none".to_string(),
        |at| format!("the first after {at:.0} s"),
    );
    format!(
        "{end:<7} {:>4.0} s   hull left {:>3.0}%   damage taken {:>6}   enemies out of action \
         {} of {}, {first}",
        outcome.seconds,
        outcome.hull * 100.0,
        outcome.taken,
        outcome.downed_s.len(),
        outcome.enemies,
    )
}

fn sum(outcomes: &[Outcome]) -> String {
    let count = |won: Option<bool>| outcomes.iter().filter(|o| o.won == won).count();
    let mean = |of: fn(&Outcome) -> f32| {
        outcomes.iter().map(of).sum::<f32>() / outcomes.len().max(1) as f32
    };
    format!(
        "Won {}, lost {}, without an end {}. On average {:.0} s and {:.0}% of the hull left.",
        count(Some(true)),
        count(Some(false)),
        count(None),
        mean(|outcome| outcome.seconds),
        mean(|outcome| outcome.hull) * 100.0,
    )
}

fn as_value(outcome: &Outcome) -> Value {
    json!({
        "won": outcome.won,
        "seconds": outcome.seconds,
        "hull_left": outcome.hull,
        "damage_taken": outcome.taken,
        "enemies": outcome.enemies,
        "enemies_out_after_s": outcome.downed_s,
    })
}
