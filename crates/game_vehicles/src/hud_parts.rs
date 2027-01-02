//! What the screen says about the parts of the own craft: how the power is shared,
//! which key uses which part and when it is ready, and which parts do not work.

use kjk_game::hud_api::{BAR, PART_KEYS, POWER_KEYS, Prompts, text_of};
use sim::craft::{CraftSystems, FittedPart};
use ui::bus::VehiclePart;
use ui::vehicle_lines::Part;
use vehicle_api::{Channel, PartDef, PartRules, VehicleCatalog, VehicleDef};
use vfs::resolver::Resolver;

use crate::hud::key_name;

/// A part is close to being too hot from this heat on, in thousandths.
const WARM: u16 = 700;

/// The name of `part` that the player reads.
fn name_of(part: &PartDef, resolver: Option<&Resolver>) -> String {
    text_of(&part.record.name, resolver).unwrap_or_else(|| part.name.clone())
}

/// Why a part does not work, or how close it is to that.
fn trouble(part: &FittedPart, is_pod: bool, works: bool) -> Option<String> {
    if part.integrity == 0 {
        Some(if is_pod { "is gone" } else { "is broken" }.into())
    } else if part.hot {
        Some("is too hot".into())
    } else if !part.on {
        Some("is switched off".into())
    } else if !works {
        Some("has no power".into())
    } else if part.heat >= WARM {
        Some(format!("is at {}% of its heat limit", part.heat / 10))
    } else {
        None
    }
}

/// Every fitted part of `systems` with its record and whether it works now.
fn parts<'a>(
    catalog: &'a VehicleCatalog,
    systems: &'a CraftSystems,
    rules: &PartRules,
) -> impl Iterator<Item = (&'a FittedPart, &'a PartDef, bool)> {
    let supply = catalog.supply(systems, rules);
    (systems.parts.iter().enumerate())
        .filter_map(move |(nth, own)| Some((own, catalog.part(own.part)?, supply.works(nth))))
}

/// The lines about the power, the effects and the parts that do not work.
pub fn lines(
    (catalog, vehicle): (&VehicleCatalog, &VehicleDef),
    systems: &CraftSystems,
    rules: &PartRules,
    prompts: &Prompts,
    resolver: Option<&Resolver>,
) -> Vec<(Part, String)> {
    let mut lines = Vec::new();
    if catalog.supply(systems, rules).output.is_some() {
        let first = BAR.len() - POWER_KEYS.len();
        let shares: Vec<String> = (POWER_KEYS.into_iter().zip(Channel::ALL))
            .zip(systems.pips)
            .enumerate()
            .map(|(nth, ((key, channel), pips))| {
                // In a vehicle with many seats the key changes the seat instead.
                let key = match first + nth >= vehicle.seats.len() {
                    true => key_name(prompts, key, ""),
                    false => String::new(),
                };
                let share = format!("{} {pips}", channel.name());
                match key.is_empty() {
                    true => share,
                    false => format!("{key}: {share}"),
                }
            })
            .collect();
        lines.push((Part::Power, format!("Power   {}", shares.join("   "))));
    }
    let mut ready = Vec::new();
    for (action, button) in PART_KEYS {
        // All parts with the same key start together.
        for (own, part, works) in parts(catalog, systems, rules) {
            let Some(active) = part.active.filter(|active| active.button == button) else {
                continue;
            };
            let state = if active.lasts(own) {
                let left = own.wait_ms - active.cooldown_ms;
                format!(" works for {}", seconds(left))
            } else if own.wait_ms > 0 {
                format!(" ready in {}", seconds(own.wait_ms))
            } else if works {
                String::new()
            } else {
                // The line below says why.
                continue;
            };
            let key = key_name(prompts, action, "no key");
            ready.push(format!("{key}: {}{state}", name_of(part, resolver)));
        }
    }
    if !ready.is_empty() {
        lines.push((Part::Keys, ready.join("   ")));
    }
    let troubles = parts(catalog, systems, rules).filter_map(|(own, part, works)| {
        let says = trouble(own, part.pod.is_some(), works)?;
        let place = (vehicle.hardpoints.iter()).find(|at| at.id == own.hardpoint);
        // Two parts of the same kind are told apart by their place.
        let twins = systems.parts.iter().filter(|other| other.part == own.part);
        let place = place.filter(|_| twins.count() > 1);
        let place = place.map_or(String::new(), |at| {
            format!(" ({})", at.name.replace(['_', '/'], " "))
        });
        let says = format!("{}{place} {says}", name_of(part, resolver));
        Some((Part::Faults, says))
    });
    lines.extend(troubles);
    lines
}

/// Whole seconds for the player, rounded up so that the last second is 1.
fn seconds(ms: u16) -> String {
    format!("{} s", ms.div_ceil(1_000))
}

/// What layouts and mods read about the parts.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Values {
    /// The pips of the four channels. A craft without parts has none.
    pub pips: Option<[u8; 4]>,
    /// The heat of the hottest part, from 0 to 1.
    pub heat: Option<f32>,
    /// Whether the parts of the keys in [`PART_KEYS`] can be used now. There is none
    /// for a key that no part has.
    pub ready: [Option<bool>; 2],
}

/// Every part of a craft as layouts and mods read it.
pub fn list(
    catalog: &VehicleCatalog,
    systems: &CraftSystems,
    rules: &PartRules,
    resolver: Option<&Resolver>,
) -> Vec<VehiclePart> {
    let share = |thousandths: u16| f32::from(thousandths) / 1_000.0;
    parts(catalog, systems, rules)
        .map(|(own, part, works)| VehiclePart {
            name: name_of(part, resolver),
            works,
            on: own.on,
            hull: share(own.integrity),
            heat: share(own.heat),
        })
        .collect()
}

/// The [`Values`] of a craft.
pub fn values(catalog: &VehicleCatalog, systems: &CraftSystems, rules: &PartRules) -> Values {
    if systems.parts.is_empty() {
        return Values::default();
    }
    let ready = PART_KEYS.map(|(_, button)| {
        let mut own = parts(catalog, systems, rules)
            .filter(|(_, part, _)| part.active.is_some_and(|active| active.button == button))
            .peekable();
        own.peek()?;
        Some(own.any(|(own, _, works)| works && own.wait_ms == 0))
    });
    let hottest = systems.parts.iter().map(|part| part.heat).max();
    Values {
        pips: Some(systems.pips),
        heat: hottest.map(|heat| f32::from(heat) / 1_000.0),
        ready,
    }
}
