//! The workshops at stations, which change the parts of a docked craft for credits.
//!
//! This is no part of the scripts' stage, because open space has no scripts of KOTOR in most
//! games.

use std::collections::BTreeSet;

use bevy_ecs::prelude::World;
use sim_core::campaign::Request;
use sim_core::craft::CraftRequest;
use sim_core::{InternId, SimId};

use super::Inputs;
use super::craft_seats::Person;
use super::mod_campaign::{Reader, ask_for_scripts};
use super::scripts::Scripts;
use crate::action::{Action, CraftOrder};
use crate::input::Seat;
use crate::notice::{Notice, Notices};

/// Carries out what the players in `people` ordered from the workshops in this tick
/// (`CraftOrder::Part`). The parts change at the end of the tick, and the price is that of the
/// parts before it, so a craft gets one change in a tick.
pub(super) fn trade(world: &mut World, people: &[Person]) {
    let orders = world.resource::<Inputs>().0.actions().iter();
    let orders = orders.filter_map(|(seat, action)| match action.bare() {
        Action::OrderCraft(CraftOrder::Part { hardpoint, part }) => {
            Some((*seat, (*hardpoint, *part)))
        }
        _ => None,
    });
    let orders: Vec<(Seat, (InternId, Option<InternId>))> = orders.collect();
    let mut changed = BTreeSet::new();
    for (seat, change) in orders {
        if let Err(notice) = buy(world, people, seat, change, &mut changed) {
            world.resource_mut::<Notices>().0.push((seat, notice));
        }
    }
}

/// The workshop changes a part of the craft in which the player `seat` sits, and that player
/// pays for it.
fn buy(
    world: &mut World,
    people: &[Person],
    seat: Seat,
    (hardpoint, part): (InternId, Option<InternId>),
    changed: &mut BTreeSet<SimId>,
) -> Result<(), Notice> {
    let buyer = people.iter().find(|person| person.seat == Some(seat));
    let sits = buyer.and_then(|buyer| Some((buyer.id, buyer.on?.parent)));
    let (buyer, craft) = sits.ok_or(Notice::CannotUse)?;
    if changed.contains(&craft) {
        return Err(Notice::CannotUse);
    }
    let price = Reader::new(vec![&*world]).part_price(craft, (hardpoint, part))?;
    let mut scripts = world.resource_mut::<Scripts>();
    let purse = scripts.state.payer(buyer.0);
    if scripts.state.gold_of(purse) < price {
        return Err(Notice::CannotAfford);
    }
    scripts.state.add_gold(purse, -price);
    scripts.gather_goods_again();
    changed.insert(craft);
    let request = CraftRequest::Refit {
        craft,
        hardpoint,
        part: part.unwrap_or(InternId::NONE),
    };
    ask_for_scripts(world, Request::Craft(request));
    Ok(())
}
