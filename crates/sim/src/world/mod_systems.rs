//! Runs the systems of mods (`sim_core::systems`), in `Stage::ModSystems` or, with several cells,
//! once a tick for the whole universe (`Universe::run_mod_systems`).

use bevy_ecs::prelude::{Resource, World};
use sim_core::campaign::Campaign;
use sim_core::cold_cx::ColdCx;
use sim_core::systems::{self, SystemTally};

use super::mod_campaign::{CampaignBackend, Elsewhere, Reader, Stores, is_cell};
use super::{Clock, scene, state};
use crate::action::Action;
use crate::components::ModComponentTables;
use crate::hooks::{Hooks, ModNoticeSink};
use crate::kv::WorldColdBackend;

/// The rows that no longer had the form that their table declares when the world was made: the
/// mod, the table and how many. It is for the log.
#[derive(Resource, Debug, Clone, Default)]
pub struct RowsGone(pub Vec<(String, String, u32)>);

/// What the log says about the system of each mod, sorted by the mods' indices. It is in no
/// snapshot and in no save.
#[derive(Resource, Debug, Clone, Default)]
pub struct SystemTallies(pub Vec<(u32, SystemTally)>);

/// The stage. A cell of a universe leaves the systems to the universe, because they work with
/// the campaign that all cells share.
pub(super) fn mod_systems(world: &mut World) {
    obey(world);
    if world.resource::<Hooks>().systems.is_empty() || is_cell(world) {
        return;
    }
    let is_talk = is_held(world);
    run(world, &mut [], is_talk);
}

/// Carries out the orders for the whole campaign, and those of the host. A cell gets only those of
/// the host, because its universe keeps the others.
fn obey(world: &mut World) {
    let orders = world.resource::<super::Inputs>().0.actions().iter();
    let is_ours = |action: &Action| {
        matches!(
            action,
            Action::AnswerTrade { .. }
                | Action::SkipTime { .. }
                | Action::AnswerAgreement { .. }
                | Action::GiveUp
                | Action::Host(_)
        )
    };
    let orders = orders.filter(|(_, action)| is_ours(action.bare()));
    let orders: Vec<_> = orders.cloned().collect();
    for (seat, order) in orders {
        super::mod_campaign::obey(world, seat, order.bare());
    }
}

/// Whether a conversation has stopped the world.
pub(crate) fn is_held(world: &World) -> bool {
    world.resource::<scene::Held>().world
}

/// Runs the systems that are due in this tick. In a paused game no time passes, and none of them
/// runs. `others` are the other cells of the universe. The systems can read them, and they can
/// change the components of the characters there. `is_talk` says that conversations have stopped
/// every active cell. It is false when no system had anything to do.
pub(crate) fn run(world: &mut World, others: &mut [&mut World], is_talk: bool) -> bool {
    let clock = *world.resource::<Clock>();
    if clock.msec == 0 {
        return false;
    }
    let mut has_run = false;
    let moment = state::moment(world);
    let seat_count = world.resource::<sim_world::mod_state::SeatsHeld>().0;
    let mut sink = ModNoticeSink::new();
    let mut stores = Stores::taken_from(world);
    let mut tallies = std::mem::take(&mut world.resource_mut::<SystemTallies>().0);
    let mut states = std::mem::take(&mut stores.kv.data_mut().systems);
    let tables = (others.iter_mut())
        .map(|other| std::mem::take(&mut *other.resource_mut::<ModComponentTables>()));
    let mut tables: Vec<ModComponentTables> = tables.collect();
    {
        let world = &*world;
        let hooks = world.resource::<Hooks>();
        let areas = std::iter::once(world).chain(others.iter().map(|other| &**other));
        let reader = Reader::new(areas.collect());
        // The first world of the reader is the systems' own.
        let area_of = |who| reader.row(who)?.world.checked_sub(1);
        systems::turn(
            &hooks.systems,
            &mut states,
            &mut tallies,
            (clock.tick, is_talk),
            |system, work, cursor, fuel| {
                has_run = true;
                let mut notices = Vec::new();
                let mut backend = CampaignBackend {
                    inner: WorldColdBackend {
                        kv: &mut stores.kv,
                        components: &mut stores.components,
                        events: &mut stores.events,
                        notices: &mut notices,
                    },
                    campaign: Some(&reader as &dyn Campaign),
                    requests: &mut stores.requests,
                    is_paused: false,
                    elsewhere: Some(Elsewhere {
                        tables: &mut tables,
                        area_of: &area_of,
                    }),
                };
                let id = system.mod_id.as_str();
                let cx = ColdCx::new(id, system.mod_index, 0, false, &mut backend);
                let mut cx = cx.at(moment);
                let called = system.hook.run(work, cursor, fuel, &mut cx);
                if called.more.is_err() {
                    cx.rollback();
                    return called;
                }
                cx.commit();
                if let Ok(index) = u16::try_from(system.mod_index) {
                    for notice in notices {
                        let seat = notice.seat.map(crate::input::Seat);
                        sink.push(seat, index, notice.tag, notice.payload, seat_count);
                    }
                }
                called
            },
        );
    }
    for (other, tables) in others.iter_mut().zip(tables) {
        *other.resource_mut::<ModComponentTables>() = tables;
    }
    stores.kv.data_mut().systems = states;
    stores.put_back(world);
    world.resource_mut::<SystemTallies>().0 = tallies;
    let mut told = world.resource_mut::<crate::notice::Notices>();
    for (seat, notice) in sink.drain() {
        told.0.push((seat, crate::notice::Notice::Mod(notice)));
    }
    has_run
}
