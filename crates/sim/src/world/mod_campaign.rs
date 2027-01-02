//! What mods see of the campaign and change in it (`sim_core::campaign`).
//!
//! [`Reader`] answers what a hook asks about the running game. A change is only a request. The
//! host carries the requests of a tick out one after the other ([`carry_out`]), after all hooks
//! of the tick are done. A cell of a universe leaves that to the universe, which knows the
//! other cells.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bevy_ecs::prelude::*;
use bevy_ecs::query::Allow;
use script_ncs::vm::ObjectId;
use sim_core::campaign::{
    Approval, Campaign, ClockRule, Good, Leg, MOST_CREATURES, MOST_LEGS, MOST_QUESTS, ModRequest,
    Owner, PurseId, Request, Stack, Trade, Whereabouts, credits,
};
use sim_core::cold_cx::{ColdCxBackend, DeferredModEvent, KvError, KvSync, KvValue, Moment};
use sim_core::craft::CraftRequest;
use sim_core::events::topics;
use sim_core::hooks::{ComponentLifetime, PendingModNotice};
use sim_core::tables::Tables;
use sim_core::{CellId, SimId, UniverseId};

use super::craft_facts;
use super::scripts::Scripts;
use super::{
    Avatar, Away, Benched, Clock, Fighting, Id, LEADER_SEAT, Object, Placed, Player, PlayerSheet,
    RuleBookRes, Static, scale,
};
use super::{host_orders, mod_factions, mod_interact, mod_screens};
use crate::action::Action;
use crate::components::ModComponentTables;
use crate::events::{KeptEvents, Told, announce};
use crate::hooks::Hooks;
use crate::input::Seat;
use crate::kept::KeepsQueries as _;
use crate::kv::{DeferredModEvents, ModKvStore, WorldColdBackend, remove_row, set_row};
use crate::module::{ObjectData, ObjectKind};
use crate::notice::Notice;
use crate::script::mods::{HeldTrade, Refusal, Reserved, Wait, refusals};
use crate::script::{State, calls};

/// The longest time that one request can skip, in seconds. It is 30 days.
pub const MOST_SKIP_S: u32 = rules::space::campaign::MOST_SKIP_S;

/// What the mods asked for in this tick. It is empty between two ticks.
#[derive(Resource, Debug, Default)]
pub(crate) struct ModRequests(pub Vec<ModRequest>);

/// One object of an area.
pub(super) struct Row {
    id: SimId,
    /// The world that it is in, by its place in [`Reader::worlds`].
    pub(super) world: usize,
    facts: Option<Arc<ObjectData>>,
    /// `None` for a thing that is no character.
    pub(super) is_alive: Option<bool>,
    pub(super) is_party: bool,
    pub(super) is_craft: bool,
    /// How much of its vitality a character still has, in whole percent.
    pub(super) percent: Option<i32>,
    /// The faction of a character.
    pub(super) faction: Option<u8>,
    pub(super) at_m: [f32; 3],
}

/// Reads the campaign for the hooks of mods. It looks at the objects of the areas only when
/// somebody asks for one.
pub(crate) struct Reader<'a> {
    /// The areas that the hook sees. The first one is the hook's own. The campaign is the same
    /// in all of them.
    pub(super) worlds: Vec<&'a World>,
    rows: OnceCell<Vec<Row>>,
    pub(super) crafts: OnceCell<Vec<craft_facts::CraftRow<'a>>>,
}

impl<'a> Reader<'a> {
    pub fn new(worlds: Vec<&'a World>) -> Self {
        Self {
            worlds,
            rows: OnceCell::new(),
            crafts: OnceCell::new(),
        }
    }

    pub(super) fn state(&self) -> &'a State {
        &self.worlds[0].resource::<Scripts>().state
    }

    fn rows(&self) -> &[Row] {
        self.rows.get_or_init(|| {
            let mut rows = Vec::new();
            for (nth, world) in self.worlds.iter().enumerate() {
                rows.extend(rows_of(world, nth));
            }
            // An object is in one cell only.
            rows.sort_unstable_by_key(|row| row.id);
            rows
        })
    }

    pub(super) fn row(&self, who: SimId) -> Option<&Row> {
        let rows = self.rows();
        let at = rows.binary_search_by_key(&who, |row| row.id).ok()?;
        Some(&rows[at])
    }

    /// Whether a character belongs to the players, wherever it is.
    pub(super) fn is_party(&self, who: SimId) -> bool {
        if let Some(row) = self.row(who) {
            return row.is_party;
        }
        let view = self.worlds[0].get_resource::<sim_world::UniversePartyView>();
        view.and_then(|view| view.entities.get(&who))
            .is_some_and(|entity| entity.in_party)
    }

    /// Whether a living character is here.
    fn is_character(&self, who: SimId) -> bool {
        self.row(who).is_some_and(|row| row.is_alive == Some(true))
    }

    fn is_store(&self, who: SimId) -> bool {
        let row = self.row(who);
        let facts = row.and_then(|row| row.facts.as_ref());
        facts.is_some_and(|facts| facts.kind == ObjectKind::Store)
    }

    /// The same owner by its number in this game, when it is here.
    fn present(&self, owner: Owner) -> Owner {
        let Owner::Character(permanent) = owner else {
            return owner;
        };
        let who = permanent.entity();
        let who = who.filter(|who| self.row(*who).is_some() || self.is_party(*who));
        who.map_or(owner, Owner::Holder)
    }

    /// The purse that an owner spends money from.
    fn purse(&self, purse: PurseId) -> PurseId {
        let owner = match self.present(purse.owner) {
            Owner::Holder(who) => self.purse_of(who),
            owner => owner,
        };
        PurseId { owner, ..purse }
    }

    /// Who gets the money that belongs into this purse after a trade waited. The credits of a
    /// creature or a store are in its own area. When it is not here any more, they wait for it
    /// under its permanent number, and [`hand_out`] gives them to it.
    fn payee(&self, purse: PurseId) -> Owner {
        match purse.owner {
            Owner::Holder(who)
                if purse.currency == credits()
                    && self.row(who).is_none()
                    && !self.state().has_own_purse(who.0) =>
            {
                Owner::Character(UniverseId::of(who))
            }
            owner => owner,
        }
    }

    /// Who carries the items of a character of the party.
    fn pack_of(&self, who: SimId) -> Owner {
        let state = self.state();
        state.pack_owner(state.pack_of(who.0))
    }

    /// The same trade with the owners that its money and its items really belong to.
    fn resolved(&self, trade: &Trade) -> Result<Trade, Refusal> {
        if trade.legs.is_empty() || trade.legs.len() > MOST_LEGS {
            return Err(refusals::PARTS);
        }
        if !self.is_character(trade.actor) {
            return Err(refusals::ACTOR);
        }
        let real = |owner: Owner, is_money: bool| match self.present(owner) {
            Owner::Holder(who) if self.is_party(who) => Ok(match is_money {
                true => self.purse_of(who),
                false => self.pack_of(who),
            }),
            Owner::Holder(who) if self.row(who).is_none() => Err(refusals::HOLDER),
            Owner::Character(who) if who.entity().is_none() => Err(refusals::HOLDER),
            owner if is_money => Ok(self.state().named(owner)),
            owner if self.state().holder_of(owner).is_some() => Ok(owner),
            _ => Err(refusals::HOLDER),
        };
        let mut trade = trade.clone();
        for leg in &mut trade.legs {
            let is_money = matches!(leg.good, Good::Money { .. });
            leg.from = leg.from.map(|owner| real(owner, is_money)).transpose()?;
            leg.to = leg.to.map(|owner| real(owner, is_money)).transpose()?;
        }
        Ok(trade)
    }

    /// Whether the character who makes a trade may take the money of one part from its purse.
    /// `rank` is the lowest one that a faction's member needs for it.
    fn may_take(&self, trade: &Trade, leg: &Leg, rank: i16) -> bool {
        if !matches!(leg.good, Good::Money { .. }) {
            return true;
        }
        let factions = &self.state().mods.factions;
        match leg.from {
            Some(Owner::Faction(faction)) => {
                let own = factions.rank(trade.actor, faction);
                own.is_some_and(|own| own >= rank)
            }
            Some(Owner::Group(group)) => {
                // Everybody without a group has the group 0, also those outside the party.
                self.purse_of(trade.actor) == Owner::Group(group)
                    || (factions.group(trade.actor.0) == group
                        && (group != 0 || self.is_party(trade.actor)))
            }
            _ => true,
        }
    }
}

fn rows_of(world: &World, nth: usize) -> Vec<Row> {
    type Columns = (
        &'static Id,
        Option<&'static Avatar>,
        Option<&'static Benched>,
        Option<&'static Object>,
        Option<&'static Player>,
        Option<&'static Placed>,
        Option<&'static Fighting>,
        Has<Away>,
        Option<&'static sim_world::craft::CraftBody>,
        Option<&'static PlayerSheet>,
    );
    // The components are known as soon as the world has done a tick.
    let Some(mut query) = world.try_query_filtered::<Columns, Allow<Away>>() else {
        return Vec::new();
    };
    let rows = query.iter(world);
    let rows = rows.map(
        |(id, avatar, benched, object, player, placed, fighting, is_away, craft, sheet)| {
            let fighter = fighting.map(|fighting| &fighting.0);
            Row {
                id: id.0,
                world: nth,
                facts: object.and_then(|object| object.facts.clone()),
                is_alive: fighter.map(|fighter| fighter.alive() && !is_away),
                is_party: fighter.is_some_and(|fighter| super::in_party(avatar, fighter))
                    || benched.is_some(),
                is_craft: craft.is_some(),
                // `hp` counts hundredths of a point.
                percent: fighter.map(|fighter| {
                    let most = super::sheet_of(sheet, object).max_hp;
                    fighter.hp.max(0) / i32::from(most.max(1))
                }),
                faction: fighter
                    .map(|fighter| super::faction_of(fighter, &super::sheet_of(sheet, object))),
                at_m: match (player, placed) {
                    (Some(player), _) => scale(player.0.origin, collision::UNIT),
                    (None, Some(placed)) => placed.0,
                    (None, None) => craft.map_or([0.0; 3], |craft| craft.body.pos.metres_f32()),
                },
            }
        },
    );
    rows.collect()
}

/// Whether a character in this world belongs to the players.
pub(crate) fn is_party(world: &World, who: SimId) -> bool {
    Reader::new(vec![world]).is_party(who)
}

/// The cell that a world is.
pub(super) fn cell_of(world: &World) -> CellId {
    super::state::moment(world).cell
}

impl Campaign for Reader<'_> {
    fn money(&self, purse: PurseId) -> i64 {
        let purse = self.purse(purse);
        // A creature's own purse is in the cell that the creature is in.
        let at = match purse.owner {
            Owner::Holder(who) => self.row(who).map_or(0, |row| row.world),
            _ => 0,
        };
        let state = &self.worlds[at].resource::<Scripts>().state;
        state.money(purse)
    }

    fn purse_of(&self, who: SimId) -> Owner {
        if !self.is_party(who) {
            return Owner::Holder(who);
        }
        let state = self.state();
        state.purse_owner(state.payer(who.0))
    }

    fn items(&self, owner: Owner) -> Vec<Stack> {
        let owner = match self.present(owner) {
            Owner::Holder(who) if self.is_party(who) => self.pack_of(who),
            owner => owner,
        };
        let Some(holder) = self.state().holder_of(owner) else {
            return Vec::new();
        };
        let mut stacks: Vec<Stack> = Vec::new();
        for (_, item) in self.state().items.held_by(holder) {
            if item.slot.is_some() {
                continue;
            }
            let template = item.template.to_ascii_lowercase();
            let at = stacks.binary_search_by(|stack| stack.template.cmp(&template));
            let at = at.unwrap_or_else(|at| {
                let stack = Stack {
                    template,
                    count: 0,
                    is_endless: false,
                };
                stacks.insert(at, stack);
                at
            });
            let stack = &mut stacks[at];
            stack.count = stack.count.saturating_add(u32::from(item.stack.max(1)));
            stack.is_endless |= item.infinite;
        }
        stacks
    }

    fn cost(&self, template: &str) -> Option<u32> {
        let state = self.state();
        self.worlds.iter().find_map(|world| {
            let library = world.resource::<Static>().0.scripts()?;
            let facts = state.item_facts(library.items(), &crate::script::key(template))?;
            Some(state.value(facts))
        })
    }

    fn find(&self, tag: &str, nth: u32) -> Option<SimId> {
        let is_it = |row: &&Row| {
            let facts = row.facts.as_ref();
            facts.is_some_and(|facts| facts.tag.eq_ignore_ascii_case(tag))
        };
        // The hook's own area comes first.
        let of = |world| self.rows().iter().filter(move |row| row.world == world);
        let all = (0..self.worlds.len()).flat_map(of);
        let found = all.filter(is_it).nth(usize::try_from(nth).ok()?);
        found.map(|row| row.id)
    }

    fn whereabouts(&self, who: SimId) -> Option<Whereabouts> {
        let row = self.row(who)?;
        let world = self.worlds[row.world];
        let module = world.resource::<Static>().0.module();
        Some(Whereabouts {
            module: module.map_or_else(String::new, |module| module.name.to_ascii_lowercase()),
            cell: cell_of(world),
            at_m: row.at_m,
        })
    }

    fn quest(&self, quest: &str) -> Option<u32> {
        let stage = self.state().quest(quest);
        u32::try_from(stage).ok().filter(|stage| *stage > 0)
    }

    fn global(&self, name: &str) -> Option<KvValue> {
        let state = self.state();
        let number = crate::script::global(&state.numbers, name);
        let boolean = crate::script::global(&state.booleans, name);
        let string = crate::script::global(&state.strings, name);
        (number.map(|value| KvValue::Int(i64::from(*value))))
            .or(boolean.map(|value| KvValue::Bool(*value)))
            .or(string.map(|value| KvValue::Str(value.clone())))
    }

    fn crafts(&self) -> Option<&dyn sim_core::craft::Crafts> {
        Some(self)
    }

    fn factions(&self) -> Option<&dyn sim_core::faction::Factions> {
        Some(self)
    }

    fn viewers(&self, screen: &str) -> Vec<(SimId, Option<SimId>)> {
        mod_screens::viewers(self, screen)
    }

    fn hold_of(&self, who: SimId) -> Option<sim_core::interact::Hold> {
        let row = self.row(who)?;
        mod_interact::hold_of(self.worlds[row.world], who)
    }

    fn actor_state(&self, who: SimId) -> Option<sim_core::interact::ActorState> {
        let row = self.row(who)?;
        mod_interact::actor_state(self.worlds[row.world], who)
    }

    fn near(&self, who: SimId, radius_m: f32) -> Vec<SimId> {
        let Some(from) = self.row(who) else {
            return Vec::new();
        };
        let is_near = |row: &&Row| {
            row.world == from.world && row.is_alive.is_some() && row.id != who && !row.is_craft
        };
        let all = self.rows().iter().filter(is_near);
        let mut all: Vec<(f32, SimId)> = all
            .map(|row| {
                let way = crate::math::sub(row.at_m, from.at_m);
                (crate::math::dot(way, way), row.id)
            })
            .filter(|(square, _)| *square <= radius_m * radius_m)
            .collect();
        all.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        all.into_iter().map(|(_, id)| id).collect()
    }

    fn has_noticed(&self, who: SimId, other: SimId) -> bool {
        let Some(row) = self.row(who) else {
            return false;
        };
        let scripts = self.worlds[row.world].resource::<Scripts>();
        let theirs = scripts.state.perceived.get(&who.0);
        theirs.is_some_and(|theirs| theirs.seen.contains(&other.0))
    }
}

/// The world for a hook that can read the campaign and ask for changes.
pub(crate) struct CampaignBackend<'a> {
    pub inner: WorldColdBackend<'a>,
    pub campaign: Option<&'a dyn Campaign>,
    pub requests: &'a mut Vec<ModRequest>,
    /// Whether the players pause the game. The hook cannot ask for a change then.
    pub is_paused: bool,
    /// The other areas, for a hook that works for the whole universe.
    pub elsewhere: Option<Elsewhere<'a>>,
}

/// The components of the areas that are not the hook's own. The row of a character is in the
/// table of the area that the character is in, unless the component lasts the whole game.
pub(crate) struct Elsewhere<'a> {
    /// The tables of each area.
    pub tables: &'a mut [ModComponentTables],
    /// The place in `tables` of the area that somebody is in. `None` stands for the hook's own
    /// area, and for somebody who is in no running area.
    pub area_of: &'a dyn Fn(SimId) -> Option<usize>,
}

impl CampaignBackend<'_> {
    /// Where the row of `entity` is, when it is not in the hook's own area: the area, and the
    /// number that the component has there. Mods can differ between two areas, so the number can
    /// be another one, and there is none in an area without the mod.
    fn row_elsewhere(&self, table: usize, entity: SimId) -> Option<(usize, Option<usize>)> {
        let others = self.elsewhere.as_ref()?;
        let own = &*self.inner.components;
        let of = own.descriptors().get(table)?;
        if others.tables.is_empty() || own.lifetime(table) == ComponentLifetime::Game {
            return None;
        }
        let area = (others.area_of)(entity)?;
        let there = others.tables.get(area)?;
        let there = there.find_by_key(&of.mod_id, &of.component_id, of.size, of.sync);
        Some((area, there))
    }
}

impl ColdCxBackend for CampaignBackend<'_> {
    fn kv_get(&self, mod_id: &str, sync: KvSync, key: &str) -> Option<&KvValue> {
        self.inner.kv_get(mod_id, sync, key)
    }

    fn kv_get_exported(&self, target_mod_id: &str, sync: KvSync, key: &str) -> Option<&KvValue> {
        self.inner.kv_get_exported(target_mod_id, sync, key)
    }

    fn kv_set(
        &mut self,
        mod_id: &str,
        sync: KvSync,
        key: &str,
        val: KvValue,
    ) -> Result<Option<KvValue>, KvError> {
        self.inner.kv_set(mod_id, sync, key, val)
    }

    fn kv_remove(&mut self, mod_id: &str, sync: KvSync, key: &str) -> Option<KvValue> {
        self.inner.kv_remove(mod_id, sync, key)
    }

    fn comp_table_index(&self, mod_index: u32, local_index: u16) -> Option<usize> {
        self.inner.comp_table_index(mod_index, local_index)
    }

    fn comp_get(&self, table_idx: usize, entity: SimId) -> Option<&[u8]> {
        let Some((area, there)) = self.row_elsewhere(table_idx, entity) else {
            return self.inner.comp_get(table_idx, entity);
        };
        self.elsewhere.as_ref()?.tables[area].get(there?, entity)
    }

    fn comp_set_raw(
        &mut self,
        table_idx: usize,
        entity: SimId,
        bytes: Vec<u8>,
    ) -> Result<Option<Vec<u8>>, String> {
        let there = self.row_elsewhere(table_idx, entity);
        let (Some((area, there)), Some(others)) = (there, &mut self.elsewhere) else {
            return self.inner.comp_set_raw(table_idx, entity, bytes);
        };
        let there = there
            .ok_or_else(|| format!("the area of {} does not have this component", entity.0))?;
        set_row(&mut others.tables[area], there, entity, bytes)
    }

    fn comp_remove_raw(&mut self, table_idx: usize, entity: SimId) -> Option<Vec<u8>> {
        let there = self.row_elsewhere(table_idx, entity);
        let (Some((area, there)), Some(others)) = (there, &mut self.elsewhere) else {
            return self.inner.comp_remove_raw(table_idx, entity);
        };
        remove_row(&mut others.tables[area], there?, entity)
    }

    fn rng_counter(&self, mod_id: &str) -> u64 {
        self.inner.rng_counter(mod_id)
    }

    fn rng_set_counter(&mut self, mod_id: &str, counter: u64) {
        self.inner.rng_set_counter(mod_id, counter);
    }

    fn rng_next_u32(&mut self, mod_id: &str) -> u32 {
        self.inner.rng_next_u32(mod_id)
    }

    fn push_event(&mut self, event: DeferredModEvent) {
        self.inner.push_event(event);
    }

    fn pop_event(&mut self) {
        self.inner.pop_event();
    }

    fn push_notice(&mut self, notice: PendingModNotice) {
        self.inner.push_notice(notice);
    }

    fn pop_notice(&mut self) {
        self.inner.pop_notice();
    }

    fn tables(&self) -> Option<&Tables> {
        self.inner.tables()
    }

    fn tables_mut(&mut self) -> Option<&mut Tables> {
        self.inner.tables_mut()
    }

    fn campaign(&self) -> Option<&dyn Campaign> {
        self.campaign
    }

    fn push_request(&mut self, request: ModRequest) -> Result<(), String> {
        if self.campaign.is_none() {
            return Err("this hook cannot change the campaign".to_string());
        }
        self.requests.push(request);
        Ok(())
    }

    fn pop_request(&mut self) {
        self.requests.pop();
    }

    fn is_paused(&self) -> bool {
        self.is_paused
    }

    fn requests_of(&self, mod_index: u32) -> usize {
        let of_mod = |request: &&ModRequest| request.mod_index == mod_index;
        self.requests.iter().filter(of_mod).count()
    }

    fn new_crafts_of(&self, mod_index: u32) -> usize {
        let is_new = |asked: &&ModRequest| {
            let request = &asked.request;
            asked.mod_index == mod_index
                && matches!(request, Request::Craft(CraftRequest::Create(_)))
        };
        self.requests.iter().filter(is_new).count()
    }

    fn new_objects_of(&self, mod_index: u32) -> usize {
        let is_new = |asked: &&ModRequest| {
            let request = &asked.request;
            asked.mod_index == mod_index
                && matches!(request, Request::Craft(CraftRequest::CreateObject(_)))
        };
        self.requests.iter().filter(is_new).count()
    }
}

/// What the hooks of a tick change. It is out of the world while they run, so that they can
/// read the rest of the world meanwhile.
pub(crate) struct Stores {
    pub kv: ModKvStore,
    pub components: ModComponentTables,
    pub events: Vec<DeferredModEvent>,
    pub requests: Vec<ModRequest>,
}

impl Stores {
    /// Takes them out of the world. `put_back` has to follow.
    pub fn taken_from(world: &mut World) -> Self {
        Self {
            kv: std::mem::take(&mut *world.resource_mut::<ModKvStore>()),
            components: std::mem::take(&mut *world.resource_mut::<ModComponentTables>()),
            events: std::mem::take(&mut world.resource_mut::<DeferredModEvents>().0),
            requests: std::mem::take(&mut world.resource_mut::<ModRequests>().0),
        }
    }

    pub fn put_back(self, world: &mut World) {
        *world.resource_mut::<ModKvStore>() = self.kv;
        *world.resource_mut::<ModComponentTables>() = self.components;
        world.resource_mut::<DeferredModEvents>().0 = self.events;
        world.resource_mut::<ModRequests>().0 = self.requests;
    }
}

/// Carries out what the mods asked for in this tick, or leaves it to the universe that the
/// world is a cell of.
pub(crate) fn settle(world: &mut World) {
    let requests = std::mem::take(&mut world.resource_mut::<ModRequests>().0);
    if is_cell(world) {
        let mut others = Vec::new();
        for request in requests {
            // What concerns a craft of this cell alone needs nothing from the others.
            if craft_facts::is_here(world, &request) {
                carry_out(world, request);
            } else {
                others.push(request);
            }
        }
        if !others.is_empty() {
            let mut overlay =
                world.get_resource_or_insert_with(sim_world::CampaignOverlay::default);
            for request in others {
                overlay.push(sim_world::CampaignIntent::ModRequest(request));
            }
        }
        return;
    }
    for number in late(world) {
        refuse_late(world, number);
    }
    for request in requests {
        carry_out(world, request);
    }
}

/// A script asks for a change of a vehicle or for a screen of a mod. It is carried out with the
/// requests of the mods.
pub(crate) fn ask_for_scripts(world: &mut World, request: Request) {
    let request = ModRequest {
        mod_index: SCRIPTS,
        cell: cell_of(world),
        request,
    };
    world.resource_mut::<ModRequests>().0.push(request);
}

/// Whether a universe shares the campaign of this world with other cells.
pub(crate) fn is_cell(world: &World) -> bool {
    world.resource::<sim_world::NextId>().shared_end.is_some()
}

/// Gives the characters who are here the money that waited for them.
pub(crate) fn hand_out(world: &mut World) {
    let mods = &world.resource::<Scripts>().state.mods;
    let waiting: Vec<_> = mods.waiting().collect();
    if waiting.is_empty() {
        return;
    }
    // The components are known as soon as the world has done a tick.
    let Some(mut everybody) = world.try_query_filtered::<&Id, Allow<Away>>() else {
        return;
    };
    let is_waited_for = |id: &SimId| waiting.iter().any(|(_, who, _)| who == id);
    let here: BTreeSet<SimId> = (everybody.iter(world).map(|id| id.0))
        .filter(is_waited_for)
        .collect();
    if here.is_empty() {
        return;
    }
    let reader = Reader::new(vec![&*world]);
    let come = waiting.into_iter().filter(|(_, who, _)| here.contains(who));
    let come = come.map(|(from, who, amount)| {
        let to = PurseId {
            owner: reader.purse_of(who),
            ..from
        };
        (from, to, amount)
    });
    let come: Vec<_> = come.collect();
    let state = &mut world.resource_mut::<Scripts>().state;
    for (from, to, amount) in come {
        let given = state.add_money(to, amount);
        state.mods.money.remove(&from);
        // The rest waits for room in the purse.
        if given < amount {
            state.mods.add(from, amount - given);
        }
    }
}

/// The trades that waited longer for their answer than the project allows.
pub(crate) fn late(world: &World) -> Vec<u64> {
    let now = world.resource::<Clock>().time_ms;
    let trades = &world.resource::<Scripts>().state.mods.trades;
    let late = trades.iter().filter(|(_, held)| held.until_ms <= now);
    late.map(|(number, _)| *number).collect()
}

/// Refuses a trade that waited too long for its answer.
pub(crate) fn refuse_late(world: &mut World, number: u64) {
    let _ = answer(world, number, &Approval::No(refusals::TIME.to_string()));
}

/// The number of the scripts of KOTOR among the mods, for what they ask about vehicles and
/// screens.
pub(crate) const SCRIPTS: u32 = u32::MAX;

/// Their name among the ids of the mods. No mod can have it, because the id of a mod has no large
/// letters.
pub(super) const SCRIPTS_ID: &str = "NWScript";

/// The id of the mod with the number `mod_index`.
fn maker(world: &World, mod_index: u32) -> Option<String> {
    if mod_index == SCRIPTS {
        return Some(SCRIPTS_ID.to_string());
    }
    let mod_ids = &world.resource::<Hooks>().mod_ids;
    mod_ids.get(&mod_index).cloned()
}

/// Carries one request out. What is not possible is refused, and the mod hears of it.
pub(crate) fn carry_out(world: &mut World, asked: ModRequest) {
    carry_out_among(world, &[], asked);
}

/// [`carry_out`] in a universe. `others` are the other areas that run, because the two sides of an
/// agreement can be in different ones.
pub(crate) fn carry_out_among(world: &mut World, others: &[&World], asked: ModRequest) {
    let Some(mod_id) = maker(world, asked.mod_index) else {
        return;
    };
    let (change, done) = match asked.request {
        Request::Trade(trade) => {
            let number = trade.number;
            if let Some(outcome) = begin_trade(world, &mod_id, trade, asked.cell).transpose() {
                tell_trade(world, &mod_id, number, outcome.map_err(str::to_string));
            }
            return;
        }
        Request::Stock {
            store,
            template,
            change,
        } => ("stock", restock(world, store, template, change)),
        Request::SkipTime { seconds } => ("time", skip_time(world, seconds)),
        Request::Quest { quest, stage } => ("quest", advance_quest(world, &quest, stage)),
        Request::Encounter { name, near } => {
            ("encounter", bring_encounter(world, &mod_id, &name, near))
        }
        Request::Despawn { creature } => ("despawn", send_away(world, &mod_id, creature)),
        Request::Craft(request) => {
            let of = (asked.mod_index, &*mod_id);
            if let Err(why) = craft_facts::change(world, of, request) {
                refuse_craft(world, of, &request, why);
            }
            return;
        }
        Request::Faction(request) => {
            let (word, who) = (request.word(), request.who());
            if let Err(why) = mod_factions::change(world, others, &mod_id, request) {
                refuse(world, &mod_id, ("faction", word), who, why);
            }
            return;
        }
        Request::Interact(request) => {
            let (word, who) = (request.word(), request.who());
            if let Err(why) = mod_interact::change(world, &mod_id, request) {
                refuse(world, &mod_id, ("interact", word), Some(who), why);
            }
            return;
        }
        Request::Screen(request) => {
            let (word, who) = (request.word(), request.who());
            match mod_screens::change(world, &mod_id, request) {
                Ok(()) => {}
                Err(why) if asked.mod_index == SCRIPTS => {
                    note(world, &format!("screen for {}: {word} refused", who.0), why);
                }
                Err(why) => refuse(world, &mod_id, ("screen", word), Some(who), why),
            }
            return;
        }
    };
    if let Err(why) = done {
        let facts = [
            ("mod", mod_id.as_str()),
            ("change", change),
            ("reason", why),
        ];
        tell(
            world,
            Told::new(topics::CHANGE_REFUSED, [None, None], &facts),
        );
    }
}

/// Tells the mod `mod_id` that its request about the character `who` was refused.
fn refuse(
    world: &mut World,
    mod_id: &str,
    (change, request): (&str, &str),
    who: Option<SimId>,
    why: Refusal,
) {
    let facts = [
        ("mod", mod_id),
        ("change", change),
        ("request", request),
        ("reason", why),
    ];
    let actors = [who.map(|who| who.0), None];
    tell(world, Told::new(topics::CHANGE_REFUSED, actors, &facts));
}

/// Writes into the log of the scripts that something was refused.
fn note(world: &mut World, what: &str, why: Refusal) {
    let seconds = world.resource::<Clock>().time_ms as f64 / 1000.0;
    let line = format!("{seconds:>8.2}s {what}. {}", refusals::explained(why));
    world.resource_mut::<Scripts>().report.line(line);
}

/// Tells the mod `mod_id` that its request about a craft was refused. For a script it goes into
/// the log of the scripts.
fn refuse_craft(
    world: &mut World,
    (mod_index, mod_id): (u32, &str),
    request: &CraftRequest,
    why: Refusal,
) {
    if mod_index == SCRIPTS {
        let (word, about) = (request.word(), request.exact().unwrap_or(request.about()));
        note(world, &format!("vehicle {}: {word} refused", about.0), why);
        return;
    }
    let key = request.key().map(|key| key.to_string());
    let mut facts = vec![
        ("mod", mod_id),
        ("change", "vehicle"),
        ("request", request.word()),
        ("reason", why),
    ];
    facts.extend(key.as_ref().map(|key| ("key", key.as_str())));
    let actors = [Some(request.about().0), None];
    tell(world, Told::new(topics::CHANGE_REFUSED, actors, &facts));
}

/// The universe refused the journey that a mod wants for a craft of this world.
pub(crate) fn refuse_journey(world: &mut World, asked: &ModRequest, why: Refusal) {
    if let (Some(mod_id), Request::Craft(request)) = (maker(world, asked.mod_index), &asked.request)
    {
        refuse_craft(world, (asked.mod_index, &mod_id), request, why);
    }
}

/// Tells the mods and the scripts of vehicles something. The mods hear it when the stage of their
/// events runs next.
pub(crate) fn tell(world: &mut World, told: Told) {
    super::craft_news::queue_scripts(world, std::slice::from_ref(&told));
    let moment: Moment = super::state::moment(world);
    let mut pending = std::mem::take(&mut world.resource_mut::<DeferredModEvents>().0);
    let mut kept = std::mem::take(&mut *world.resource_mut::<KeptEvents>());
    let hooks = world.resource::<Hooks>();
    announce(&mut pending, hooks, &mut kept, [told], moment);
    world.resource_mut::<DeferredModEvents>().0 = pending;
    *world.resource_mut::<KeptEvents>() = kept;
}

fn tell_trade(world: &mut World, mod_id: &str, number: u32, outcome: Result<(), String>) {
    let number = number.to_string();
    let mut facts = vec![("mod", mod_id), ("number", number.as_str())];
    let topic = match &outcome {
        Ok(()) => topics::TRADE_ACCEPTED,
        Err(why) => {
            facts.push(("reason", why.as_str()));
            topics::TRADE_REFUSED
        }
    };
    tell(world, Told::new(topic, [None, None], &facts));
}

/// Works with the script state and the area's library. An area without scripts has no items.
fn with_library<R>(
    world: &mut World,
    work: impl FnOnce(&mut Scripts, &crate::script::Library) -> Result<R, Refusal>,
) -> Result<R, Refusal> {
    let level = world.resource::<Static>().0.clone();
    let library = level.scripts().ok_or(refusals::TEMPLATE)?;
    work(&mut world.resource_mut::<Scripts>(), library)
}

/// Begins a trade. It is carried out at once, or it waits for the project's approver, and then
/// `None` comes back.
fn begin_trade(
    world: &mut World,
    mod_id: &str,
    trade: Trade,
    cell: CellId,
) -> Result<Option<()>, Refusal> {
    let (trade, purse) = {
        let reader = Reader::new(vec![&*world]);
        let purse = PurseId::credits_of(reader.purse_of(trade.actor));
        let trade = reader.resolved(&trade)?;
        if let Some(rank) = world.resource::<Hooks>().session.purse_rank
            && !trade
                .legs
                .iter()
                .all(|leg| reader.may_take(&trade, leg, rank))
        {
            return Err(refusals::RULES);
        }
        (trade, purse)
    };
    let now = world.resource::<Clock>().time_ms;
    let approval_ms = world.resource::<Hooks>().session.approval_ms;
    let mods = &world.resource::<Scripts>().state.mods;
    if approval_ms.is_some() && !mods.has_room_for_trade(mod_id) {
        return Err(refusals::FULL);
    }
    let reserved = reserve(world, &trade.legs)?;
    let state = &mut world.resource_mut::<Scripts>().state;
    if let Some(waits) = approval_ms {
        let next = state.mods.next_trade;
        state.mods.next_trade = next + 1;
        // Two cells can begin a trade in the same tick, so the number names the cell too.
        let number = u64::from(cell.0) << 32 | (next & u64::from(u32::MAX));
        let held = HeldTrade {
            mod_id: mod_id.to_string(),
            trade,
            until_ms: now.saturating_add(u64::from(waits)),
            reserved,
        };
        state.mods.trades.insert(number, held);
        world.resource_mut::<Scripts>().gather_goods_again();
        return Ok(None);
    }
    deliver(world, &trade.legs, reserved, purse);
    Ok(Some(()))
}

/// Takes what the parts of a trade need. An area without scripts has no items, but money can
/// change hands there.
fn reserve(world: &mut World, legs: &[Leg]) -> Result<Reserved, Refusal> {
    let level = world.resource::<Static>().0.clone();
    let none = crate::inventory::Catalog::default();
    let catalog = level.scripts().map_or(&none, |library| library.items());
    world.resource_mut::<Scripts>().state.reserve(catalog, legs)
}

fn deliver(world: &mut World, legs: &[Leg], reserved: Reserved, purse: PurseId) {
    let level = world.resource::<Static>().0.clone();
    let mut scripts = world.resource_mut::<Scripts>();
    let gained = scripts
        .state
        .deliver(level.scripts().map(Arc::as_ref), legs, reserved, purse);
    scripts
        .notices
        .extend(gained.told().map(|notice| (None, notice)));
    scripts.gather_goods_again();
}

/// The answer to a trade that waits. It is false when no such trade waits any more.
pub(crate) fn answer(world: &mut World, number: u64, answer: &Approval) -> bool {
    if *answer == Approval::Later {
        return false;
    }
    let trades = &mut world.resource_mut::<Scripts>().state.mods.trades;
    let Some(mut held) = trades.remove(&number) else {
        return false;
    };
    {
        let reader = Reader::new(vec![&*world]);
        for (purse, _) in &mut held.reserved.money {
            purse.owner = reader.payee(*purse);
        }
        for leg in &mut held.trade.legs {
            if let (Good::Money { currency, .. }, Some(owner)) = (&leg.good, leg.to) {
                let currency = *currency;
                leg.to = Some(reader.payee(PurseId { owner, currency }));
            }
        }
    }
    let outcome = match answer {
        Approval::No(why) => Err(why.clone()),
        _ => Ok(()),
    };
    if outcome.is_ok() {
        let actor = held.trade.actor;
        let purse = PurseId::credits_of(Reader::new(vec![&*world]).purse_of(actor));
        deliver(world, &held.trade.legs, held.reserved, purse);
    } else {
        let level = world.resource::<Static>().0.clone();
        let none = crate::inventory::Catalog::default();
        let catalog = level.scripts().map_or(&none, |library| library.items());
        let mut scripts = world.resource_mut::<Scripts>();
        scripts.state.give_back(catalog, held.reserved);
        scripts.gather_goods_again();
    }
    tell_trade(world, &held.mod_id, held.trade.number, outcome);
    true
}

/// Puts items into a store or takes them out of it. A change that takes more than the store has
/// takes everything. `i32::MIN` also ends an item that the store never runs out of.
fn restock(world: &mut World, store: SimId, template: String, change: i32) -> Result<(), Refusal> {
    if !Reader::new(vec![&*world]).is_store(store) {
        return Err(refusals::HOLDER);
    }
    let count = |count: u32| u16::try_from(count).unwrap_or(u16::MAX);
    let store_of = Some(Owner::Holder(store));
    let (from, to, count) = if change >= 0 {
        (None, store_of, count(change.unsigned_abs()))
    } else {
        let has = Reader::new(vec![&*world]).items(Owner::Holder(store));
        let has = has
            .iter()
            .find(|stack| stack.template.eq_ignore_ascii_case(&template));
        let Some(has) = has else {
            return Ok(());
        };
        if has.is_endless {
            if change == i32::MIN {
                let mut scripts = world.resource_mut::<Scripts>();
                scripts.state.end_endless(store.0, &template);
                scripts.gather_goods_again();
            }
            return Ok(());
        }
        (store_of, None, count(change.unsigned_abs().min(has.count)))
    };
    let leg = Leg {
        from,
        to,
        good: Good::Items { template, count },
    };
    let legs = [leg];
    let reserved = reserve(world, &legs)?;
    deliver(world, &legs, reserved, PurseId::credits_of(Owner::Group(0)));
    Ok(())
}

/// Moves the campaign's clock forward. The systems of mods that asked for it hear of it, and so
/// do the subscribers of `clock.skipped`.
fn skip_time(world: &mut World, seconds: u32) -> Result<(), Refusal> {
    if world.resource::<Hooks>().session.clock == ClockRule::Fixed {
        return Err(refusals::RULES);
    }
    let most_skip = world
        .get_resource::<RuleBookRes>()
        .map_or(MOST_SKIP_S, |book| book.0.space.campaign.most_skip_s);
    if seconds == 0 || seconds > most_skip {
        return Err(refusals::FULL);
    }
    let view = world.get_resource::<sim_world::UniversePartyView>();
    let places: BTreeSet<CellId> = view
        .map(|view| view.seat_cells.values().copied().collect())
        .unwrap_or_else(BTreeSet::new);
    if places.len() > 1 {
        return Err(refusals::PLAYERS);
    }
    skip(world, seconds);
    Ok(())
}

/// Carries out what the players and the host ordered in this tick for the whole campaign
/// (`Action::AnswerTrade`, `Action::SkipTime`, `Action::AnswerAgreement`, `Action::GiveUp`), and
/// what the host changes in this world (`Action::Host`).
pub(crate) fn obey(world: &mut World, seat: Seat, order: &Action) {
    match order {
        Action::AnswerTrade { number, refusal } => {
            let approval = match refusal {
                None => Approval::Yes,
                Some(why) => Approval::No(why.clone()),
            };
            answer(world, *number, &approval);
        }
        Action::SkipTime { seconds } => wait(world, seat, *seconds),
        Action::AnswerAgreement { number, accept } => {
            mod_factions::answer(world, seat, *number, *accept);
        }
        Action::GiveUp => mod_factions::give_up(world, seat),
        Action::Host(order) => host_orders::carry_out(world, order),
        _ => {}
    }
}

/// A player wants to rest or wait. The clock goes on as soon as somebody of each of the
/// [`who_agrees`] wants that, by the shortest time that somebody asked for.
fn wait(world: &mut World, seat: Seat, seconds: u32) {
    let (most_skip, wait_ms) = world.get_resource::<RuleBookRes>().map_or(
        (MOST_SKIP_S, rules::space::campaign::WAITS_FOR_OTHERS_MS),
        |book| {
            let campaign = &book.0.space.campaign;
            (campaign.most_skip_s, campaign.waits_for_others_ms)
        },
    );
    let clock = world.resource::<Hooks>().session.clock;
    if clock == ClockRule::Fixed || seconds == 0 || seconds > most_skip {
        let mut notices = world.resource_mut::<crate::notice::Notices>();
        notices.0.push((seat, Notice::CannotWait));
        return;
    }
    let now = world.resource::<Clock>().time_ms;
    let needed = who_agrees(world, clock);
    let waits = &mut world.resource_mut::<Scripts>().state.mods.waits;
    waits.retain(|_, wait| wait.until_ms > now);
    let until_ms = now.saturating_add(wait_ms);
    waits.insert(seat.0, Wait { seconds, until_ms });
    let is_agreed =
        |players: &BTreeSet<Seat>| players.iter().any(|seat| waits.contains_key(&seat.0));
    if needed.iter().all(is_agreed) {
        let shortest = waits.values().map(|wait| wait.seconds).min();
        waits.clear();
        skip(world, shortest.unwrap_or(seconds));
        return;
    }
    let asked: BTreeSet<Seat> = needed.into_iter().flatten().collect();
    let mut notices = world.resource_mut::<crate::notice::Notices>();
    for of in asked {
        let by = seat;
        notices.0.push((of, Notice::WantsToWait { by, seconds }));
    }
}

/// The players who have to agree before the clock goes on. One player of each set is enough. A set
/// is a group of players with [`ClockRule::Agreed`], and a player without a group is alone then.
/// Otherwise a set is everybody in one area, and the host is a set too. So a guest never moves the
/// clock alone.
fn who_agrees(world: &mut World, clock: ClockRule) -> Vec<BTreeSet<Seat>> {
    let facts = world.get_resource::<sim_world::UniversePartyView>();
    let facts = (facts.cloned()).unwrap_or_else(sim_world::UniversePartyView::default);
    let mut sets: BTreeMap<(u32, u32), BTreeSet<Seat>> = BTreeMap::new();
    if clock != ClockRule::Agreed {
        for (seat, cell) in &facts.seat_cells {
            sets.entry((cell.0, 0)).or_default().insert(*seat);
        }
        let host = BTreeSet::from([LEADER_SEAT]);
        return sets.into_values().chain([host]).collect();
    }
    let mut players: Vec<(Seat, SimId)> = (facts.entities.values())
        .filter_map(|entry| Some((entry.seat?, entry.id)))
        .collect();
    if !facts.several_cells {
        let mut all = world.kept::<(&Id, &Avatar)>();
        players = (all.iter(world))
            .map(|(id, avatar)| (avatar.0, id.0))
            .collect();
    }
    let factions = &world.resource::<Scripts>().state.mods.factions;
    for (seat, id) in players {
        let set = match factions.group(id.0) {
            0 => (0, u32::from(seat.0)),
            group => (group, 0),
        };
        sets.entry(set).or_default().insert(seat);
    }
    sets.into_values().collect()
}

fn skip(world: &mut World, seconds: u32) {
    let mods = &mut world.resource_mut::<Scripts>().state.mods;
    mods.skipped_ms = (mods.skipped_ms).saturating_add(u64::from(seconds) * 1_000);
    world.resource_scope(|world, mut kv: Mut<ModKvStore>| {
        let hooks = world.resource::<Hooks>();
        sim_core::systems::skip(&hooks.systems, &mut kv.data_mut().systems, seconds);
    });
    let seconds = seconds.to_string();
    let facts = [("seconds", seconds.as_str())];
    tell(
        world,
        Told::new(topics::CLOCK_SKIPPED, [None, None], &facts),
    );
}

/// A quest reaches a stage, as when a script of the game calls `AddJournalQuestEntry`.
fn advance_quest(world: &mut World, quest: &str, stage: u32) -> Result<(), Refusal> {
    use calls::{Call, int, text};
    let stage = i32::try_from(stage).map_err(|_| refusals::NAME)?;
    let call = Call::Routine("AddJournalQuestEntry", 2);
    let run = calls::queued(&[vec![int(stage), text(quest), call]]);
    let run = run.map_err(|_| refusals::NAME)?;
    with_library(world, |scripts, _| {
        // A name that no journal has is a quest of its own too.
        let journal = &scripts.state.journal;
        let is_there = |(of, _): &(String, i32)| of.eq_ignore_ascii_case(quest);
        if journal.len() >= MOST_QUESTS && !journal.iter().any(is_there) {
            return Err(refusals::FULL);
        }
        let pending = crate::script::Pending::new(&run, crate::script::MODULE);
        scripts.state.pending.push_back(pending);
        Ok(())
    })
}

/// Queues the creatures of an encounter that the mod declares.
fn bring_encounter(
    world: &mut World,
    mod_id: &str,
    name: &str,
    near: SimId,
) -> Result<(), Refusal> {
    let encounters = &world.resource::<Hooks>().encounters;
    let encounter = encounters
        .iter()
        .find(|of| of.mod_id == mod_id && of.name == name);
    let encounter = encounter.cloned().ok_or(refusals::NAME)?;
    let reader = Reader::new(vec![&*world]);
    if !reader.is_character(near) {
        return Err(refusals::ACTOR);
    }
    let made = &reader.state().mods.made;
    let is_made = |row: &&Row| row.is_alive == Some(true) && made.contains_key(&row.id.0);
    let alive = reader.rows().iter().filter(is_made).count();
    let count = |creatures: &[(String, u8)]| -> usize {
        creatures.iter().map(|(_, count)| usize::from(*count)).sum()
    };
    // Those of other encounters that appear in the next step.
    let pending = reader.state().pending.iter();
    let soon = pending.filter_map(|run| calls::encountered(&run.script));
    let soon: usize = soon.map(|encounter| count(&encounter.creatures)).sum();
    if alive + soon + count(&encounter.creatures) > MOST_CREATURES {
        return Err(refusals::FULL);
    }
    let asked = calls::Encounter {
        mod_id: mod_id.to_string(),
        creatures: encounter.creatures,
        range_m: encounter.range_m,
    };
    let run = calls::encounter(&asked).map_err(|_| refusals::NAME)?;
    with_library(world, |scripts, library| {
        let knows = |(template, _): &(String, u8)| library.creature(template).is_some();
        if !asked.creatures.iter().all(knows) {
            return Err(refusals::TEMPLATE);
        }
        let pending = crate::script::Pending::new(&run, ObjectId(near.0));
        scripts.state.pending.push_back(pending);
        Ok(())
    })
}

/// Takes a creature away that this mod made.
fn send_away(world: &mut World, mod_id: &str, creature: SimId) -> Result<(), Refusal> {
    use calls::{Call, float, me};
    if Reader::new(vec![&*world]).row(creature).is_none() || craft_facts::is_craft(world, creature)
    {
        return Err(refusals::HOLDER);
    }
    let run = calls::queued(&[vec![float(0.0), me(), Call::Routine("DestroyObject", 2)]]);
    let run = run.map_err(|_| refusals::NAME)?;
    with_library(world, |scripts, _| {
        let made = &mut scripts.state.mods.made;
        if made.get(&creature.0).is_none_or(|of| of != mod_id) {
            return Err(refusals::HOLDER);
        }
        made.remove(&creature.0);
        let pending = crate::script::Pending::new(&run, ObjectId(creature.0));
        scripts.state.pending.push_back(pending);
        Ok(())
    })
}
