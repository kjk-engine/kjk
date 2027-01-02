//! Ships that stand on another craft, such as a fighter on the deck of a carrier.
//!
//! The handling model says when a ship has touched down ([`Contact::TouchedDown`]). From then
//! on the other craft takes the ship along ([`AttachSlot::Deck`]), and nothing else moves it.
//! The ship is free again as soon as its pilot flies off, or when the other craft is gone.
//! It leaves with the speed of the deck.

use crate::kept::KeepsQueries as _;
use bevy_ecs::prelude::World;
use sim_core::SimId;
use sim_world::Clock;
use sim_world::craft::{AttachSlot, Attached, Contact, CraftBody};

use super::craft_docks::{Craft, crafts, let_go, may_hold, players, put, seen_from};
use super::{RuleBookRes, Static, StepReason};

/// Whether something can change for a craft that stands on another one, or that has just come
/// down on it.
fn is_on_deck(craft: &CraftBody, on: Option<&Attached>) -> bool {
    match on {
        None => matches!(craft.contact, Contact::TouchedDown(_)),
        Some(on) => on.slot == AttachSlot::Deck,
    }
}

/// Ships come to stand on the decks of other crafts and leave them
/// (`craft_stages::vehicle_systems`).
pub(super) fn run(world: &mut World) {
    let clock = *world.resource::<Clock>();
    let mut rows = world.kept::<(&CraftBody, Option<&Attached>)>();
    if clock.msec == 0 || !rows.iter(world).any(|(craft, on)| is_on_deck(craft, on)) {
        return;
    }
    let level = world.resource::<Static>().0.clone();
    let off = f64::from(world.resource::<RuleBookRes>().0.vehicles.landing.off_m_s);
    let mut crafts = crafts(world, level.vehicles());
    let players = players(world);
    let predicting = clock.reason == StepReason::Predict;
    for at in 0..crafts.len() {
        let craft = crafts[at];
        let is_own = || players.iter().any(|(id, _)| Some(*id) == craft.pilot);
        if !is_on_deck(&craft.craft, craft.on.as_ref()) || predicting && !is_own() {
            continue;
        }
        let now = match craft.on {
            None => Some(stands(&crafts, at)),
            Some(on) => leaves(&crafts, &craft, on.parent, off),
        };
        if let Some(now) = now {
            crafts[at] = now;
            put(world, &now);
        }
    }
}

/// The craft at `at`, which has just touched down, held by the craft below it. When that one
/// cannot hold it, the craft stays free.
fn stands(crafts: &[Craft], at: usize) -> Craft {
    let mut own = crafts[at];
    let held = || {
        let deck = own.craft.contact.craft()?;
        let below = crafts.iter().position(|other| other.id == deck)?;
        if !may_hold(crafts, below, own.id) {
            return None;
        }
        Some(Attached {
            parent: deck,
            slot: AttachSlot::Deck,
            local: seen_from(&crafts[below].craft.body, &own.craft.body)?,
        })
    };
    let on = held();
    if on.is_none() {
        return let_go(own, [0.0; 3]);
    }
    own.on = on;
    own
}

/// `craft` free again, when its pilot flies off or when the craft `deck` below it is gone.
/// `off` is how fast it leaves the deck, in metres per second.
fn leaves(crafts: &[Craft], craft: &Craft, deck: SimId, off: f64) -> Option<Craft> {
    let Some(below) = crafts.iter().find(|other| other.id == deck) else {
        return Some(let_go(*craft, [0.0; 3]));
    };
    if !craft.craft.control.takes_off() || craft.is_disabled {
        return None;
    }
    let up = below.craft.body.rot.turn([0.0, 0.0, 1.0]);
    Some(let_go(*craft, up.map(|part| part * off)))
}
