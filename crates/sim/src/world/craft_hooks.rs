//! The functions of mods that have turns for crafts: those that work for parts and those that
//! plan for AI pilots.
//!
//! All of them run at the end of the tick, on the authority only, and share the fuel
//! [`MOST_FUEL_OF_CRAFTS`]. When something has its turn follows from the tick and the number of
//! the craft, so nothing about it has to be saved.

use bevy_ecs::prelude::{Resource, World};
use sim_core::campaign::Campaign;
use sim_core::cold_cx::{ColdCx, Moment};
use sim_core::craft::{CraftTally, MOST_FUEL_OF_CRAFTS, ModHook};

use super::craft_systems::part_rules;
use super::mod_campaign::{CampaignBackend, Reader, Stores};
use super::{Clock, RuleBookRes, SeatsHeld, Static, craft_parts, craft_plans, state};
use crate::hooks::{Hooks, ModNoticeSink};
use crate::kv::WorldColdBackend;
use crate::notice::{Notice, Notices};

/// What went wrong with the hooks of each mod for vehicles, by the number of the mod. It is in
/// no snapshot and in no save.
#[derive(Resource, Debug, Clone, Default)]
pub struct CraftTallies(pub std::collections::BTreeMap<u32, CraftTally>);

/// What the calls of a tick share.
pub(super) struct Calls<'a> {
    campaign: &'a dyn Campaign,
    stores: &'a mut Stores,
    tallies: &'a mut CraftTallies,
    sink: &'a mut ModNoticeSink,
    moment: Moment,
    seats: u8,
    fuel: u64,
}

impl Calls<'_> {
    /// Gives `rows` to the function `of`, at most `most` of them in a call. `work` calls it.
    /// Returns the rows of each call with the answer, which is none when the call failed. Rows
    /// for which the fuel of the tick does not last wait for their next turn.
    pub fn each<'r, T: ?Sized, R, A>(
        &mut self,
        of: &ModHook<T>,
        (rows, most): (&'r [R], usize),
        work: impl Fn(&T, &[R], &mut ColdCx<'_>) -> Result<A, String>,
    ) -> Vec<(&'r [R], Option<A>)> {
        let tally = self.tallies.0.entry(of.mod_index).or_default();
        let mut answers = Vec::new();
        for rows in rows.chunks(most) {
            if self.fuel >= MOST_FUEL_OF_CRAFTS {
                tally.missed += rows.len() as u64;
                continue;
            }
            let mut sent = Vec::new();
            let mut backend = CampaignBackend {
                inner: WorldColdBackend {
                    kv: &mut self.stores.kv,
                    components: &mut self.stores.components,
                    events: &mut self.stores.events,
                    notices: &mut sent,
                },
                campaign: Some(self.campaign),
                requests: &mut self.stores.requests,
                is_paused: false,
            };
            let mut cx =
                ColdCx::new(&of.mod_id, of.mod_index, 0, false, &mut backend).at(self.moment);
            let done = work(&of.hook, rows, &mut cx);
            self.fuel += cx.fuel_used();
            match done {
                Ok(answer) => {
                    cx.commit();
                    answers.push((rows, Some(answer)));
                }
                Err(why) => {
                    cx.rollback();
                    tally.fault(why);
                    answers.push((rows, None));
                    continue;
                }
            }
            let index = u16::try_from(of.mod_index).unwrap_or(u16::MAX);
            for sent in sent {
                let seat = sent.seat.map(crate::input::Seat);
                (self.sink).push(seat, index, sent.tag, sent.payload, self.seats);
            }
        }
        answers
    }

    /// Notes that something went wrong with an answer of the mod `of`.
    pub fn fault<T: ?Sized>(&mut self, of: &ModHook<T>, why: String) {
        self.tallies.0.entry(of.mod_index).or_default().fault(why);
    }
}

/// Lets the mods work for the parts and the pilots that have a turn. It is called on the authority
/// only, after the crafts did everything else in this tick.
pub(super) fn run(world: &mut World) {
    let clock = *world.resource::<Clock>();
    let level = world.resource::<Static>().0.clone();
    let catalog = &**level.vehicles();
    let hooks = world.resource::<Hooks>();
    let has_parts = !hooks.craft_parts.is_empty() && catalog.has_part_hooks();
    let has_plans = !hooks.craft_planners.is_empty() && catalog.has_planners();
    if clock.msec == 0 || !has_parts && !has_plans {
        return;
    }
    let (parts, planners) = (hooks.craft_parts.clone(), hooks.craft_planners.clone());
    let turns = match has_parts {
        true => {
            let rules = part_rules(&world.resource::<RuleBookRes>().0);
            craft_parts::due(world, catalog, &rules, clock)
        }
        false => Vec::new(),
    };
    let asked = match has_plans {
        true => craft_plans::due(world, catalog, clock),
        false => Vec::new(),
    };
    if turns.is_empty() && asked.is_empty() {
        return;
    }
    let moment = state::moment(world);
    let mut stores = Stores::taken_from(world);
    let mut tallies = std::mem::take(&mut *world.resource_mut::<CraftTallies>());
    let mut sink = ModNoticeSink::new();
    let plans = {
        let reader = Reader::new(vec![&*world]);
        let mut calls = Calls {
            campaign: &reader,
            stores: &mut stores,
            tallies: &mut tallies,
            sink: &mut sink,
            moment,
            seats: world.resource::<SeatsHeld>().0,
            fuel: 0,
        };
        craft_parts::work(&mut calls, &parts, &turns);
        craft_plans::work(&mut calls, &planners, &asked)
    };
    stores.put_back(world);
    *world.resource_mut::<CraftTallies>() = tallies;
    craft_plans::settle(world, &plans);
    let mut out = world.resource_mut::<Notices>();
    for (seat, notice) in sink.drain() {
        out.0.push((seat, Notice::Mod(notice)));
    }
}
