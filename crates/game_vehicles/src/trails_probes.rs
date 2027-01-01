//! Checks of the effects of parts.

use sim::probe::{Checks, check};
use sim::{Medium, PartInstanceId};
use vehicle_fixtures::Drive;

use super::*;

/// A mod with two engines for the bike. They look different while the pilot gives thrust.
const ENGINES: &str = r#"
schema = 1

[[records]]
record = "probe.trails:part/red"
[records.fields]
name = "Red engine"
kind = "engine"
vfx = { engine_trail = "probe_red" }

[[records]]
record = "probe.trails:part/blue"
[records.fields]
name = "Blue engine"
kind = "engine"
vfx = { engine_trail = "probe_blue" }

[[records]]
record = "kjk.vehicles:vehicle/speeder_bike"
[records.fields.loadout]
booster = "probe.trails:part/red"
"#;

/// A mod puts another engine into a bike that flies. The view then needs another copy of an effect
/// model, and the copy of the old model is not needed any more.
fn changed_in_flight() -> Result<String, String> {
    let catalog = vehicle_fixtures::with_a_mod("probe.trails", ENGINES)?;
    let class = Drive::bike()?.body()?.class;
    let bike = catalog.vehicle(class).ok_or("there is no bike")?;
    let stands = sim::craft::RigidState::default();
    let mut craft = catalog.new_craft(bike, stands, Medium::Air, || PartInstanceId(1));
    let body = craft.body.as_mut().ok_or("the bike has no body")?;
    body.control.translate[0] = 127;

    let id = SimId(1);
    let drawn = |craft: &CraftState| -> Vec<(Key, String)> {
        (effects(&catalog, bike, (id, craft)).into_iter())
            .map(|effect| (effect.key, effect.name.to_string()))
            .collect()
    };
    let (first, next_frame) = (drawn(&craft), drawn(&craft));
    let systems = craft.systems.as_mut().ok_or("the bike has no parts")?;
    for part in &mut systems.parts {
        part.part = InternId::of("probe.trails:part/blue");
    }
    let changed = drawn(&craft);
    let ([(red, red_name)], [(blue, blue_name)]) = (&first[..], &changed[..]) else {
        return Err(format!(
            "the bike has the effects {first:?} and {changed:?}"
        ));
    };
    check(
        first == next_frame && red != blue && red_name == "probe_red" && blue_name == "probe_blue",
        format!("the engine shows {red_name} first, and {blue_name} is a copy of its own"),
    )
}

/// The probe group `effects of parts`.
pub fn probes() -> Checks {
    vec![("another engine has another effect", changed_in_flight())]
}
