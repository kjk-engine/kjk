//! Brings the shared campaign together after several cells ran one tick.
//!
//! Every active cell steps with its own copy of the campaign (the party's
//! gold, items, journal, globals and so on). After the tick, each cell's copy
//! is compared with the campaign as the cells last got it. What a cell changed
//! is applied to the campaign, in ascending `CellId` order:
//!
//! - amounts (gold, XP, stacks) add up: two cells that each give 10 credits
//!   give 20;
//! - maps, sets and lists merge entry by entry, and an entry one cell removed
//!   stays removed, so nothing is duplicated;
//! - for any other value the last cell that changed it wins.
//!
//! What the party has can be taken once. Two cells can each spend the same 100
//! credits or use the same medpac in one tick. A script counts by reading a
//! global and writing it back, so two cells can also count to the same number,
//! or both give a reward that a global guards. [`Taken`] finds this before the
//! second cell is merged, and that cell does its tick again with what the first
//! left (`Universe::merge`). A cell that only reads a global that another one
//! changes does not.
//!
//! The result does not depend on the order the cells stepped in. Each struct
//! is taken apart field by field, so a new field does not compile until it is
//! merged here.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::RangeInclusive;
use std::sync::Arc;

use bevy_ecs::prelude::World;
use sim_core::SimId;
use sim_core::campaign::{MOST_MONEY, PurseId};
use sim_core::cold_cx::KvSync;
use sim_core::hooks::{ComponentLifetime, ComponentSync};
use sim_core::tables::Tables;
use sim_world::components::ComponentSection;
use sim_world::kv::KvNamespace;
use sim_world::mod_state::{DamageTaken, SeatsHeld};
use sim_world::modes::ActiveSimModes;
use sim_world::party::PartyState;
use sim_world::{
    CampaignIntent, CampaignOverlay, ModData, Rules, SharedSections, UniversePartyView,
};
use space_api::GeneratedGalaxies;

use crate::campaign::CampaignState;
use crate::cell_world::CellWorld;
use crate::components::ModComponentTables;
use crate::fog::Explored;
use crate::inventory::{Item, Items};
use crate::kv::{DeferredModEvents, ModKvStore};
use crate::module::Adjustments;
use crate::script::dialogue::{Talk, TalkCampaign};
use crate::script::factions::FactionLedger;
use crate::script::mods::ModCampaign;
use crate::script::party::{MAX_INFLUENCE, Party, Tutorials};
use crate::script::{CampaignScriptState, Galaxy, State};
use crate::snapshot::Progress;
use crate::world::drivers::Kept;
use crate::world::mod_factions;
use crate::world::scripts::Scripts;
use crate::world::sim_v7::ModPauseState;
use crate::world::{CheatState, Level, Module, NextCell, Personas, Progressed};

/// The components and the chemicals of each holder that is not the party.
type Hoards = BTreeMap<u32, (i32, i32)>;

/// An amount that never goes below nothing.
const AMOUNT: RangeInclusive<i64> = 0..=i32::MAX as i64;
const INFLUENCE: RangeInclusive<i64> = 0..=MAX_INFLUENCE as i64;
const STANDING: RangeInclusive<i64> = i16::MIN as i64..=i16::MAX as i64;

/// The globals that a cell's own intents set this tick, by lowercase name. The
/// engine writes such a global and queues an intent for it too. The intent is
/// what counts, so the write is not merged as well.
#[derive(Default)]
pub(crate) struct NamedGlobals {
    numbers: BTreeSet<String>,
    booleans: BTreeSet<String>,
    strings: BTreeSet<String>,
    places: BTreeSet<String>,
}

impl NamedGlobals {
    pub fn of<'a>(intents: impl IntoIterator<Item = &'a CampaignIntent>) -> NamedGlobals {
        let mut named = NamedGlobals::default();
        for intent in intents {
            let (kind, name) = match intent {
                CampaignIntent::SetGlobalNumber { name, .. }
                | CampaignIntent::AddGlobalNumber { name, .. } => (&mut named.numbers, name),
                CampaignIntent::SetGlobalBool { name, .. } => (&mut named.booleans, name),
                CampaignIntent::SetGlobalString { name, .. } => (&mut named.strings, name),
                CampaignIntent::SetGlobalLocation { name, .. } => (&mut named.places, name),
                _ => continue,
            };
            kind.insert(name.to_ascii_lowercase());
        }
        named
    }
}

/// `out` with the step from `was` to `now` added to it.
fn moved<V: Copy + Into<i64> + TryFrom<i64>>(
    was: V,
    now: V,
    out: V,
    range: &RangeInclusive<i64>,
) -> V {
    let to = (out.into() + now.into() - was.into()).clamp(*range.start(), *range.end());
    V::try_from(to).unwrap_or(now)
}

/// The entries of `base` that `cell` no longer has, and those it added at its
/// end. `cell` is `base` with some entries taken out and others appended.
fn list_changes<'a, T: PartialEq>(base: &'a [T], cell: &'a [T]) -> (Vec<&'a T>, &'a [T]) {
    let mut at = 0;
    let gone = base
        .iter()
        .filter(|entry| {
            let kept = cell.get(at) == Some(*entry);
            at += usize::from(kept);
            !kept
        })
        .collect();
    (gone, &cell[at..])
}

/// Applies what one cell changed. Each method takes the value the cells last
/// got (`base`), the cell's own (`cell`), and the campaign's (`out`), which may
/// already have the changes of the cells before it.
#[derive(Default)]
pub(crate) struct Fold {
    /// Whether the cell changed anything.
    pub changed: bool,
}

impl Fold {
    /// Whether `cell` differs, noted.
    fn differs<T: PartialEq + ?Sized>(&mut self, base: &T, cell: &T) -> bool {
        // Both can be in the same `Arc`.
        let differs = !std::ptr::eq(base, cell) && base != cell;
        self.changed |= differs;
        differs
    }

    fn value<T: PartialEq + Clone>(&mut self, base: &T, cell: &T, out: &mut T) {
        if self.differs(base, cell) {
            out.clone_from(cell);
        }
    }

    fn highest<T: PartialEq + Ord + Copy>(&mut self, base: &T, cell: &T, out: &mut T) {
        if self.differs(base, cell) {
            *out = (*out).max(*cell);
        }
    }

    fn sum<V>(&mut self, base: &V, cell: &V, out: &mut V)
    where
        V: PartialEq + Copy + Into<i64> + TryFrom<i64>,
    {
        if self.differs(base, cell) {
            *out = moved(*base, *cell, *out, &AMOUNT);
        }
    }

    /// Amounts by key, a missing one being nothing.
    fn sums<K, V>(
        &mut self,
        base: &BTreeMap<K, V>,
        cell: &BTreeMap<K, V>,
        out: &mut BTreeMap<K, V>,
        range: &RangeInclusive<i64>,
    ) where
        K: Ord + Clone,
        V: PartialEq + Copy + Default + Into<i64> + TryFrom<i64>,
    {
        if !self.differs(base, cell) {
            return;
        }
        let of = |map: &BTreeMap<K, V>, key: &K| map.get(key).copied().unwrap_or(V::default());
        let added = cell.keys().filter(|key| !base.contains_key(*key));
        for key in base.keys().chain(added) {
            if base.get(key) == cell.get(key) {
                continue;
            }
            let to = moved(of(base, key), of(cell, key), of(out, key), range);
            if to == V::default() && !cell.contains_key(key) {
                out.remove(key);
            } else {
                out.insert(key.clone(), to);
            }
        }
    }

    fn xp(
        &mut self,
        base: &BTreeMap<u32, i32>,
        cell: &BTreeMap<u32, i32>,
        out: &mut BTreeMap<u32, i32>,
    ) {
        self.sums(base, cell, out, &AMOUNT);
    }

    /// Entries by key. `skip` names the keys to leave alone, and `both` merges
    /// an entry the cell changed into the campaign's.
    fn entries<K: Ord + Clone, V: PartialEq + Clone>(
        &mut self,
        base: &BTreeMap<K, V>,
        cell: &BTreeMap<K, V>,
        out: &mut BTreeMap<K, V>,
        skip: impl Fn(&K) -> bool,
        both: impl Fn(&V, &V, &V) -> V,
    ) {
        if !self.differs(base, cell) {
            return;
        }
        for key in base.keys().filter(|key| !skip(key)) {
            if !cell.contains_key(key) {
                out.remove(key);
            }
        }
        for (key, now) in cell.iter().filter(|(key, _)| !skip(key)) {
            let to = match (base.get(key), out.get(key)) {
                (Some(was), _) if was == now => continue,
                (Some(was), Some(out)) => both(was, now, out),
                // Another cell removed it.
                (Some(_), None) => continue,
                (None, _) => now.clone(),
            };
            out.insert(key.clone(), to);
        }
    }

    pub fn map<K: Ord + Clone, V: PartialEq + Clone>(
        &mut self,
        base: &BTreeMap<K, V>,
        cell: &BTreeMap<K, V>,
        out: &mut BTreeMap<K, V>,
    ) {
        self.entries(base, cell, out, |_| false, |_, now, _| now.clone());
    }

    fn globals<V: PartialEq + Clone>(
        &mut self,
        base: &BTreeMap<String, V>,
        cell: &BTreeMap<String, V>,
        out: &mut BTreeMap<String, V>,
        named: &BTreeSet<String>,
    ) {
        let skip = |name: &String| named.contains(&name.to_ascii_lowercase());
        self.entries(base, cell, out, skip, |_, now, _| now.clone());
    }

    fn influence(
        &mut self,
        base: &BTreeMap<u8, u8>,
        cell: &BTreeMap<u8, u8>,
        out: &mut BTreeMap<u8, u8>,
    ) {
        let both = |was: &u8, now: &u8, out: &u8| moved(*was, *now, *out, &INFLUENCE);
        self.entries(base, cell, out, |_| false, both);
    }

    fn set<T: Ord + Clone>(
        &mut self,
        base: &BTreeSet<T>,
        cell: &BTreeSet<T>,
        out: &mut BTreeSet<T>,
    ) {
        if self.differs(base, cell) {
            for gone in base.difference(cell) {
                out.remove(gone);
            }
            out.extend(cell.difference(base).cloned());
        }
    }

    fn list<T: PartialEq + Clone>(&mut self, base: &[T], cell: &[T], out: &mut Vec<T>) {
        if !self.differs(base, cell) {
            return;
        }
        let (gone, added) = list_changes(base, cell);
        for entry in gone {
            if let Some(at) = out.iter().position(|kept| kept == entry) {
                out.remove(at);
            }
        }
        out.extend_from_slice(added);
    }

    /// A list with one entry a key, where a changed entry goes to the end.
    fn latest<T: PartialEq + Clone, K: PartialEq + ?Sized>(
        &mut self,
        base: &[T],
        cell: &[T],
        out: &mut Vec<T>,
        key: impl for<'a> Fn(&'a T) -> &'a K,
    ) {
        if !self.differs(base, cell) {
            return;
        }
        let (gone, added) = list_changes(base, cell);
        out.retain(|kept| !gone.contains(&kept));
        for entry in added {
            out.retain(|kept| key(kept) != key(entry));
            out.push(entry.clone());
        }
    }

    fn journal(
        &mut self,
        base: &[(String, i32)],
        cell: &[(String, i32)],
        out: &mut Vec<(String, i32)>,
    ) {
        self.latest(base, cell, out, |(tag, _)| tag.as_str());
    }

    fn members(&mut self, base: &[u8], cell: &[u8], out: &mut Vec<u8>) {
        self.latest(base, cell, out, |npc| npc);
    }

    /// A list with one entry a key, in the order of the keys, as a snapshot
    /// has it. `meet` changes the campaign's entry to what the cell has for the
    /// same key.
    fn rows<T: PartialEq + Clone, K: Ord + ?Sized>(
        &mut self,
        base: &[T],
        cell: &[T],
        out: &mut Vec<T>,
        key: impl for<'a> Fn(&'a T) -> &'a K,
        meet: impl Fn(&mut T, &T),
    ) {
        if !self.differs(base, cell) {
            return;
        }
        let find = |rows: &[T], row: &T| rows.binary_search_by(|other| key(other).cmp(key(row)));
        out.retain(|row| find(base, row).is_err() || find(cell, row).is_ok());
        for now in cell.iter().filter(|now| !base.contains(now)) {
            match find(out, now) {
                Ok(at) => meet(&mut out[at], now),
                // Another cell removed it.
                Err(_) if find(base, now).is_ok() => {}
                Err(at) => out.insert(at, now.clone()),
            }
        }
    }

    /// What is behind an `Arc`, looked at only when the cell made its own.
    fn shared<T: Clone>(
        &mut self,
        base: &Arc<T>,
        cell: &Arc<T>,
        out: &mut Arc<T>,
        merge: impl FnOnce(&mut Fold, &T, &T, &mut T),
    ) {
        if !Arc::ptr_eq(base, cell) {
            merge(self, base, cell, Arc::make_mut(out));
        }
    }

    fn items(&mut self, base: &Items, cell: &Items, out: &mut Items) {
        if base.stamp() == cell.stamp() {
            return;
        }
        self.changed = true;
        for id in base.keys().filter(|id| !cell.contains_key(id)) {
            out.remove(id);
        }
        for (id, now) in cell.iter() {
            let Some(was) = base.get(id) else {
                out.insert(*id, now.clone());
                continue;
            };
            // An item another cell removed stays removed.
            let Some(mut item) = out.get(id).filter(|_| was != now).cloned() else {
                continue;
            };
            self.item(was, now, &mut item);
            if item.stack == 0 && was.stack != 0 {
                out.remove(id);
            } else {
                out.insert(*id, item);
            }
        }
    }

    fn tutorials(&mut self, base: &Tutorials, cell: &Tutorials, out: &mut Tutorials) {
        if self.differs(base, cell) {
            for ((was, now), out) in base.0.iter().zip(&cell.0).zip(&mut out.0) {
                let changed = was ^ now;
                *out = (*out & !changed) | (now & changed);
            }
        }
    }

    fn reputation(
        &mut self,
        base: &Arc<Adjustments>,
        cell: &Arc<Adjustments>,
        out: &mut Arc<Adjustments>,
    ) {
        // A cell has the allegiances of its own characters in here. They are no change.
        if ***base == ***cell {
            return;
        }
        self.shared(base, cell, out, |fold, base, cell, out| {
            fold.sums(base, cell, out, &STANDING);
            // No change to a standing is no entry (`module::adjust`).
            out.retain(|_, by| *by != 0);
        });
    }

    /// The mod components that last the whole game, row by row.
    fn game_rows(
        &mut self,
        base: &[ComponentSection],
        cell: &ModComponentTables,
        sync: ComponentSync,
        out: &mut SharedSections<ComponentSection>,
    ) {
        for (table, desc) in cell.descriptors().iter().enumerate() {
            if desc.sync != sync || cell.lifetime(table) != ComponentLifetime::Game {
                continue;
            }
            let named = |section: &ComponentSection| {
                section.mod_id == desc.mod_id && section.component_id == desc.component_id
            };
            let was = base.iter().find(|section| named(section));
            let was: &[_] = was.map_or(&[], |section| &section.rows);
            let now = cell.table_rows(table).unwrap_or(&[]);
            if was == now {
                continue;
            }
            let mut sections = out.as_slice().to_vec();
            let at = sections.iter().position(named).unwrap_or_else(|| {
                sections.push(ComponentSection {
                    mod_id: desc.mod_id.clone(),
                    component_id: desc.component_id.clone(),
                    size: desc.size,
                    rows: Vec::new(),
                });
                sections.len() - 1
            });
            let mut rows = by_entity(&sections[at].rows);
            self.map(&by_entity(was), &by_entity(now), &mut rows);
            sections[at].rows = rows.into_iter().collect();
            sections.retain(|section| !section.rows.is_empty());
            *out = SharedSections::from_vec(sections);
        }
    }

    fn mod_kv(&mut self, base: &ModKvStore, cell: &ModKvStore, out: &mut ModKvStore) {
        let generations =
            |store: &ModKvStore| (store.all_peers_generation(), store.authority_generation());
        if generations(base) == generations(cell) {
            return;
        }
        self.changed = true;
        let (was, now) = (base.namespaces(), cell.namespaces());
        let blank = KvNamespace::default();
        let mods: BTreeSet<&String> = was.keys().chain(now.keys()).collect();
        // Every removal comes before the first write, so a mod near its quota
        // has the room its cell had.
        for removing in [true, false] {
            for &mod_id in &mods {
                let was = was.get(mod_id).unwrap_or(&blank);
                let now = now.get(mod_id).unwrap_or(&blank);
                let scopes = [
                    (KvSync::AllPeers, &was.all_peers, &now.all_peers),
                    (
                        KvSync::AuthorityOnly,
                        &was.authority_only,
                        &now.authority_only,
                    ),
                ];
                for (sync, was, now) in scopes {
                    if removing {
                        for key in was.keys().filter(|key| !now.contains_key(*key)) {
                            out.remove(mod_id, sync, key);
                        }
                        continue;
                    }
                    for (key, value) in now
                        .iter()
                        .filter(|(key, value)| was.get(*key) != Some(value))
                    {
                        let removed = was.contains_key(key) && out.get(mod_id, sync, key).is_none();
                        if !removed {
                            // Two cells' writes together can pass the mod's
                            // quota. The first cell's writes stay.
                            let _ = out.set(mod_id, sync, key, value.clone());
                        }
                    }
                }
                if !removing {
                    let drawn = now.rng_counter.wrapping_sub(was.rng_counter);
                    out.set_rng_counter(mod_id, out.rng_counter(mod_id).wrapping_add(drawn));
                }
            }
        }
    }
}

/// A component table's rows by entity.
fn by_entity(rows: &[(SimId, Vec<u8>)]) -> BTreeMap<SimId, Vec<u8>> {
    rows.iter().cloned().collect()
}

/// Merges every field of a struct with the `Fold` method named for it. The
/// fields listed as `by hand` are merged, or left out on purpose, by the caller.
macro_rules! fold_fields {
    ($fold:expr, $whole:ident, $base:expr, $cell:expr, $out:expr;
     $($how:ident: $($field:ident),+;)+
     [by hand: $($hand:ident),*]) => {{
        let $whole { $($($field,)+)+ $($hand: _,)* } = $base;
        $($($fold.$how($field, &$cell.$field, &mut $out.$field);)+)+
    }};
}

impl Fold {
    fn item(&mut self, base: &Item, cell: &Item, out: &mut Item) {
        fold_fields! { self, Item, base, cell, out;
            value: template, holder, slot, charges, droppable, plot, identified, infinite,
                non_equippable, upgrades, fitted;
            sum: stack;
            [by hand:]
        }
    }

    fn party(&mut self, base: &Party, cell: &Party, out: &mut Party) {
        fold_fields! { self, Party, base, cell, out;
            value: leader, switched, party_ai, solo, restrict, selection, no_regen, forfeit,
                violation, no_map;
            map: available, ai_styles, puppets, bases;
            set: unselectable;
            influence: influence;
            members: members;
            tutorials: tutorials;
            [by hand:]
        }
    }

    fn galaxy(&mut self, base: &Galaxy, cell: &Galaxy, out: &mut Galaxy) {
        fold_fields! { self, Galaxy, base, cell, out;
            value: selected, current;
            set: available, selectable;
            generated: generated;
            [by hand:]
        }
    }

    fn generated(
        &mut self,
        base: &GeneratedGalaxies,
        cell: &GeneratedGalaxies,
        out: &mut GeneratedGalaxies,
    ) {
        fold_fields! { self, GeneratedGalaxies, base, cell, out;
            map: made_by;
            set: sectors;
            [by hand:]
        }
    }

    fn progress(&mut self, base: &Progress, cell: &Progress, out: &mut Progress) {
        fold_fields! { self, Progress, base, cell, out;
            // The cells work out `learners` again from what was merged.
            value: unjoined_switch, learners;
            map: careers, unspent, companions;
            list: kills, statuses, feedback;
            sum: xp;
            journal: journal;
            [by hand:]
        }
    }

    fn talk(&mut self, base: &TalkCampaign, cell: &Talk, out: &mut TalkCampaign) {
        fold_fields! { self, TalkCampaign, base, cell, out;
            value: hide_replies;
            map: tokens, heard;
            set: quiet, screens;
            highest: next;
            [by hand:]
        }
    }

    fn mods(&mut self, base: &ModCampaign, cell: &ModCampaign, out: &mut ModCampaign) {
        fold_fields! { self, ModCampaign, base, cell, out;
            value: own, apart;
            map: players, trades, made, waits, screens;
            money: money;
            // Two cells that skip time in the same tick skip it together. The
            // number of a trade has the number of its cell in it, so the
            // cells can count for themselves.
            highest: skipped_ms, next_trade;
            factions: factions;
            [by hand:]
        }
    }

    fn factions(
        &mut self,
        base: &Arc<FactionLedger>,
        cell: &Arc<FactionLedger>,
        out: &mut Arc<FactionLedger>,
    ) {
        self.shared(base, cell, out, |fold, base, cell, out| {
            fold_fields! { fold, FactionLedger, base, cell, out;
                map: reputations, relations, members, wanted, agreements, groups, made, marks,
                    asked, safe_zones, disguises;
                set: protected;
                highest: faded_day, next_agreement;
                [by hand:]
            }
        });
    }

    fn money(
        &mut self,
        base: &BTreeMap<PurseId, i64>,
        cell: &BTreeMap<PurseId, i64>,
        out: &mut BTreeMap<PurseId, i64>,
    ) {
        self.sums(base, cell, out, &(0..=MOST_MONEY));
    }

    /// The components and the chemicals of the creatures and of the groups of players.
    fn hoards(&mut self, base: &Hoards, cell: &Hoards, out: &mut Hoards) {
        let both = |was: &(i32, i32), now: &(i32, i32), out: &(i32, i32)| {
            (
                moved(was.0, now.0, out.0, &AMOUNT),
                moved(was.1, now.1, out.1, &AMOUNT),
            )
        };
        if !self.differs(base, cell) {
            return;
        }
        for holder in base.keys().filter(|holder| !cell.contains_key(holder)) {
            out.remove(holder);
        }
        for (holder, now) in cell.iter().filter(|(who, now)| base.get(who) != Some(now)) {
            // Two cells can begin the stock of the same group.
            let was = base.get(holder).copied().unwrap_or((0, 0));
            let had = out.get(holder).copied();
            if had.is_some() || !base.contains_key(holder) {
                out.insert(*holder, both(&was, now, &had.unwrap_or((0, 0))));
            }
        }
    }

    /// The tables of mods and what their systems are in the middle of.
    fn mod_data(&mut self, base: &ModData, cell: &ModData, out: &mut ModData) {
        if self.differs(&base.tables, &cell.tables) {
            out.tables.merge(&base.tables, &cell.tables);
        }
        self.value(&base.systems, &cell.systems, &mut out.systems);
        if self.differs(&base.heard, &cell.heard) {
            out.merge_heard(&base.heard, &cell.heard);
        }
    }

    fn scripts(
        &mut self,
        base: &CampaignScriptState,
        cell: &State,
        named: &NamedGlobals,
        out: &mut CampaignScriptState,
    ) {
        fold_fields! { self, CampaignScriptState, base, cell, out;
            value: hints, pazaak_won, keep_stealth, summary_owed, return_button, button_mash,
                subscreen, credits_started, seed_seen_datapads, load_from_save;
            map: left, careers, unspent, known, stealth_xp, transit, cost_multipliers;
            set: unescapable, spawned, seen_templates;
            list: levelling, movies;
            sum: gold, components, chemicals, movie_runs;
            highest: no_clicks_until;
            xp: xp;
            hoards: hoards;
            journal: journal;
            items: items;
            party: party;
            galaxy: galaxy;
            talk: talk;
            reputation: reputation;
            mods: mods;
            // The counters are leased to each cell.
            [by hand: numbers, booleans, strings, places, place_cells, next, next_item, next_effect]
        }
        self.globals(
            &base.numbers,
            &cell.numbers,
            &mut out.numbers,
            &named.numbers,
        );
        self.globals(
            &base.booleans,
            &cell.booleans,
            &mut out.booleans,
            &named.booleans,
        );
        self.globals(
            &base.strings,
            &cell.strings,
            &mut out.strings,
            &named.strings,
        );
        self.globals(&base.places, &cell.places, &mut out.places, &named.places);
        self.globals(
            &base.place_cells,
            &cell.place_cells,
            &mut out.place_cells,
            &named.places,
        );
    }

    /// Whether the cell in `world` changed anything of the campaign `base` that it got.
    /// [`Self::cell`] does nothing for a cell without a change.
    fn finds_a_change(base: &CampaignState, world: &World) -> bool {
        thread_local! {
            /// Nobody reads this campaign. It stays because a tick would make one for each cell.
            static NOBODYS: RefCell<CampaignState> = RefCell::default();
        }
        NOBODYS.with_borrow_mut(|nobodys| {
            let mut fold = Fold::default();
            fold.cell(base, world, &NamedGlobals::default(), nobodys);
            if fold.changed {
                *nobodys = CampaignState::default();
            }
            fold.changed
        })
    }

    /// Applies to `out` what the cell in `world` changed of the campaign since
    /// the cells last got it, `base`.
    pub fn cell(
        &mut self,
        base: &CampaignState,
        world: &World,
        named: &NamedGlobals,
        out: &mut CampaignState,
    ) {
        let CampaignState {
            next_cell,
            seats_held,
            personas,
            progress,
            kept,
            saber_rules,
            targeted_blocks,
            damage_taken,
            cheats,
            active_sim_modes,
            mode_epoch,
            pending_mode_switch,
            paused_by,
            ready,
            mod_pause,
            explored,
            video_effect,
            stash,
            mod_kv,
            scripts,
            // The universe sets these for every cell.
            clock: _,
            zero_dt: _,
            lost: _,
            // A mod event waits in the cell it happened in.
            deferred_mod_events: _,
            game_components_all,
            game_components_authority,
        } = base;
        self.highest(
            next_cell,
            &world.resource::<NextCell>().0,
            &mut out.next_cell,
        );
        self.value(
            seats_held,
            &world.resource::<SeatsHeld>().0,
            &mut out.seats_held,
        );
        let cell = &world.resource::<Personas>().0;
        self.shared(
            personas,
            cell,
            &mut out.personas,
            |fold, base, cell, out| {
                fold.rows(base, cell, out, |persona| &persona.seat, Clone::clone_from);
            },
        );
        let cell = &world.resource::<Progressed>().0;
        self.shared(progress, cell, &mut out.progress, Fold::progress);
        let cell = &world.resource::<Kept>().0;
        self.rows(
            kept,
            cell,
            &mut out.kept,
            |kept| &kept.seat,
            Clone::clone_from,
        );
        let rules = world.resource::<Rules>();
        self.value(saber_rules, &rules.0, &mut out.saber_rules);
        self.value(targeted_blocks, &rules.1, &mut out.targeted_blocks);
        self.value(
            damage_taken,
            &world.resource::<DamageTaken>().0,
            &mut out.damage_taken,
        );
        self.value(cheats, &world.resource::<CheatState>().0, &mut out.cheats);
        let modes = world.resource::<ActiveSimModes>();
        self.value(active_sim_modes, &modes.active, &mut out.active_sim_modes);
        self.value(mode_epoch, &modes.epoch, &mut out.mode_epoch);
        self.value(
            pending_mode_switch,
            &modes.pending,
            &mut out.pending_mode_switch,
        );
        let party = world.resource::<PartyState>();
        self.value(paused_by, &party.paused_by, &mut out.paused_by);
        // Only the cell with the exit sees who stands at it, so a proposal
        // that lapsed in any other cell still stands.
        let view = world.resource::<UniversePartyView>();
        let exit = ready.as_ref().and_then(|check| view.cell_of(check.via));
        if party.ready.is_some() || exit.is_none_or(|cell| cell == view.local_cell) {
            self.value(ready, &party.ready, &mut out.ready);
        }
        let pause = world.resource::<ModPauseState>().to_snapshot();
        self.value(mod_pause, &pause, &mut out.mod_pause);
        let module = world.resource::<Module>();
        self.shared(
            explored,
            &module.explored,
            &mut out.explored,
            |fold, base, cell, out| {
                fold.rows(base, cell, out, |map| map.module.as_str(), Explored::add);
            },
        );
        self.value(video_effect, &module.video_effect, &mut out.video_effect);
        self.value(stash, &module.stash, &mut out.stash);
        let cell = world.resource::<ModKvStore>();
        self.mod_kv(mod_kv, cell, &mut out.mod_kv);
        self.mod_data(mod_kv.data(), cell.data(), out.mod_kv.data_mut());
        let tables = world.resource::<ModComponentTables>();
        for (sync, base, out) in [
            (
                ComponentSync::AllPeers,
                game_components_all,
                &mut out.game_components_all,
            ),
            (
                ComponentSync::AuthorityOnly,
                game_components_authority,
                &mut out.game_components_authority,
            ),
        ] {
            self.game_rows(base, tables, sync, out);
        }
        let state = &world.resource::<Scripts>().state;
        self.scripts(scripts, state, named, &mut out.scripts);
    }
}

/// Joins the stacks that the party got in `cell` with equal ones
/// that it got in the cells merged before, as one cell does when the party gets
/// something twice.
pub(crate) fn join_stacks(base: &CampaignState, cell: &CellWorld, out: &mut CampaignState) {
    let state = cell.sim().script_state();
    let (base, items) = (&base.scripts.items, &state.items);
    let Some(library) = cell
        .sim()
        .level()
        .scripts()
        .filter(|_| base.stamp() != items.stamp())
    else {
        return;
    };
    for pack in state.packs() {
        let carried = |all: &Items, id: u32| {
            (all.get(&id)).is_some_and(|item| item.holder == pack && item.slot.is_none())
        };
        for (id, item) in items.held_by(pack) {
            if carried(items, id) && !carried(base, id) {
                let facts = state.item_facts(library.items(), &item.template);
                let most = facts.map_or(1, |facts| facts.stacking);
                let others = |other| !carried(items, other);
                (out.scripts.items).add_to(id, pack, most, others);
            }
        }
    }
}

/// The items of `base` that `cell` changed, each with whether it only added to
/// the stack.
fn changed_items<'a>(
    base: &'a Items,
    cell: &'a Items,
) -> impl Iterator<Item = (u32, bool)> + use<'a> {
    let same = base.stamp() == cell.stamp();
    let changed = (base.iter().filter(move |_| !same))
        .map(|(id, was)| (*id, was, cell.get(id)))
        .filter(|(_, was, now)| *now != Some(*was));
    changed.map(|(id, was, now)| {
        let added = now.is_some_and(|now| {
            let mut before = now.clone();
            before.stack = was.stack;
            now.stack > was.stack && before == *was
        });
        (id, added)
    })
}

/// Whether a global that was `was` reads as `value`. One that nobody set reads
/// as 0, false, an empty text or the origin.
fn same_global<V: PartialEq + Default>(was: Option<&V>, value: &V) -> bool {
    was.map_or_else(|| *value == V::default(), |was| was == value)
}

/// The lowercase names of the globals that read differently in `base` and in
/// `cell`.
fn changed_globals<'a, V: PartialEq + Default>(
    base: &'a BTreeMap<String, V>,
    cell: &'a BTreeMap<String, V>,
) -> impl Iterator<Item = String> + use<'a, V> {
    let changed = [(base, cell), (cell, base)]
        .into_iter()
        .flat_map(|(one, other)| {
            (other.iter()).filter(|(name, value)| !same_global(one.get(*name), value))
        });
    changed.map(|(name, _)| name.to_ascii_lowercase())
}

/// The lowercase name of the global that `intent` changes, if it does.
fn intended_global(base: &CampaignScriptState, intent: &CampaignIntent) -> Option<String> {
    use crate::script::global;
    let (name, same) = match intent {
        CampaignIntent::SetGlobalNumber { name, value } => {
            (name, same_global(global(&base.numbers, name), value))
        }
        CampaignIntent::AddGlobalNumber { name, delta } => (name, *delta == 0),
        CampaignIntent::SetGlobalBool { name, value } => {
            (name, same_global(global(&base.booleans, name), value))
        }
        CampaignIntent::SetGlobalString { name, value } => {
            (name, same_global(global(&base.strings, name), value))
        }
        CampaignIntent::SetGlobalLocation {
            name, pos, facing, ..
        } => {
            let place = (*pos, *facing);
            (name, same_global(global(&base.places, name), &place))
        }
        _ => return None,
    };
    (!same).then(|| name.to_ascii_lowercase())
}

/// What one cell changed in a tick.
pub(crate) struct Changes {
    /// What it asked for.
    pub intents: Vec<CampaignIntent>,
    /// Each item with whether the cell only added to its stack.
    items: Vec<(u32, bool)>,
    /// By lowercase name. Two globals of different types with the same name
    /// count as one.
    globals: BTreeSet<String>,
    /// The rows of the mods' tables that it changed.
    rows: Vec<(usize, Vec<u8>)>,
    /// Whether it changed anything at all, also what is not in the lists above.
    is_any: bool,
}

impl Changes {
    /// Whether the cell changed nothing and asked for nothing.
    pub fn is_none(&self) -> bool {
        !self.is_any && self.intents.is_empty()
    }

    /// What the cell in `world` changed since it got `base`. This takes its
    /// intents.
    pub fn of(base: &CampaignState, world: &mut World) -> Changes {
        let intents = std::mem::take(&mut *world.resource_mut::<CampaignOverlay>()).intents;
        let is_any = Fold::finds_a_change(base, world);
        if !is_any && intents.is_empty() {
            return Changes {
                intents,
                items: Vec::new(),
                globals: BTreeSet::new(),
                rows: Vec::new(),
                is_any,
            };
        }
        let rows = Tables::changed_rows(
            &base.mod_kv.data().tables,
            &world.resource::<ModKvStore>().data().tables,
        );
        let (base, cell) = (&base.scripts, &world.resource::<Scripts>().state);
        let mut globals: BTreeSet<_> = (intents.iter())
            .filter_map(|intent| intended_global(base, intent))
            .collect();
        globals.extend(changed_globals(&base.numbers, &cell.numbers));
        globals.extend(changed_globals(&base.booleans, &cell.booleans));
        globals.extend(changed_globals(&base.strings, &cell.strings));
        globals.extend(changed_globals(&base.places, &cell.places));
        Changes {
            items: changed_items(&base.items, &cell.items).collect(),
            globals,
            rows,
            intents,
            is_any,
        }
    }
}

/// What the cells merged so far in this tick changed.
#[derive(Default)]
pub(crate) struct Taken {
    /// True while every cell that changed the item only added to its stack.
    items: BTreeMap<u32, bool>,
    globals: BTreeSet<String>,
    rows: BTreeSet<(usize, Vec<u8>)>,
}

impl Taken {
    /// Adds what one more cell changed.
    pub fn note(&mut self, changes: &Changes) {
        for (id, added) in &changes.items {
            *self.items.entry(*id).or_insert(true) &= added;
        }
        self.globals.extend(changes.globals.iter().cloned());
        self.rows.extend(changes.rows.iter().cloned());
    }

    /// Whether `cell`, which did `changes`, took what the cells before it
    /// already took. All of them got the campaign `base`, and those before left
    /// it as `now`.
    pub fn again(
        &self,
        changes: &Changes,
        base: &CampaignState,
        cell: &CellWorld,
        now: &CampaignState,
    ) -> bool {
        let cell = cell.sim().script_state();
        let (base, now) = (&base.scripts, &now.scripts);
        let mut amounts = [
            (base.gold, cell.gold, now.gold),
            (base.components, cell.components, now.components),
            (base.chemicals, cell.chemicals, now.chemicals),
        ]
        .map(|(was, is, left)| {
            let [was, is, left] = [was, is, left].map(i64::from);
            (left < was, left + is - was)
        });
        for intent in &changes.intents {
            let deltas = match intent {
                CampaignIntent::GoldDelta(gold) => [*gold, 0, 0],
                CampaignIntent::ResourceDelta {
                    components,
                    chemicals,
                } => [0, *components, *chemicals],
                _ => continue,
            };
            for ((_, after), delta) in amounts.iter_mut().zip(deltas) {
                *after += i64::from(delta);
            }
        }
        let overdrawn = |(less, after): (bool, i64)| less && after < 0;
        let taken_twice = |(id, added): &(u32, bool)| {
            let others = self.items.get(id);
            others.is_some_and(|only_added| !(*added && *only_added))
        };
        // The money in the mods' purses.
        let (was, is, left) = (&base.mods.money, &cell.mods.money, &now.mods.money);
        let of = |purses: &BTreeMap<_, _>, purse| purses.get(purse).copied().unwrap_or(0);
        let overdrawn_purse = |purse| {
            let (was, is, left) = (of(was, purse), of(is, purse), of(left, purse));
            is < was && overdrawn((left < was, left + is - was))
        };
        // The components and the chemicals of a group of players.
        let [was_hoards, is_hoards, left_hoards] = [&base.hoards, &cell.hoards, &now.hoards];
        let overdrawn_hoard = |holder| {
            let of = |hoards: &Hoards| hoards.get(holder).copied().unwrap_or((0, 0));
            let [was, is, left] = [of(was_hoards), of(is_hoards), of(left_hoards)];
            [(was.0, is.0, left.0), (was.1, is.1, left.1)]
                .map(|(was, is, left)| [was, is, left].map(i64::from))
                .into_iter()
                .any(|[was, is, left]| is < was && overdrawn((left < was, left + is - was)))
        };
        amounts.into_iter().any(overdrawn)
            || (was != is && was.keys().any(overdrawn_purse))
            || (was_hoards != is_hoards && was_hoards.keys().any(overdrawn_hoard))
            || changes.rows.iter().any(|row| self.rows.contains(row))
            || changes.items.iter().any(taken_twice)
            || !changes.globals.is_disjoint(&self.globals)
    }
}

/// Applies what a cell in `level` asked for to the campaign. An intent that
/// concerns the cells themselves comes back.
pub(crate) fn carry_out(
    intent: CampaignIntent,
    level: &Level,
    campaign: &mut CampaignState,
) -> Option<CampaignIntent> {
    let scripts = &mut campaign.scripts;
    match intent {
        CampaignIntent::SetGlobalNumber { name, value } => {
            crate::script::set_global(&mut scripts.numbers, &name, value);
        }
        CampaignIntent::AddGlobalNumber { name, delta } => {
            // M13 (Opus review): clamp to NWScript signed-byte global range `-128..=127`!
            let cur = crate::script::global(&scripts.numbers, &name)
                .copied()
                .unwrap_or(0);
            let to = cur.saturating_add(delta);
            let to = to.clamp(i32::from(i8::MIN), i32::from(i8::MAX));
            crate::script::set_global(&mut scripts.numbers, &name, to);
        }
        CampaignIntent::SetGlobalBool { name, value } => {
            crate::script::set_global(&mut scripts.booleans, &name, value);
        }
        CampaignIntent::SetGlobalString { name, value } => {
            crate::script::set_global(&mut scripts.strings, &name, value);
        }
        CampaignIntent::SetGlobalLocation {
            name,
            cell,
            pos,
            facing,
        } => {
            crate::script::set_global(&mut scripts.places, &name, (pos, facing));
            scripts.place_cells.insert(name.to_ascii_lowercase(), cell);
        }
        CampaignIntent::GoldDelta(delta) => {
            scripts.gold = scripts.gold.saturating_add(delta).max(0);
        }
        CampaignIntent::ResourceDelta {
            components,
            chemicals,
        } => {
            scripts.components = scripts.components.saturating_add(components).max(0);
            scripts.chemicals = scripts.chemicals.saturating_add(chemicals).max(0);
        }
        CampaignIntent::SetCostMultiplier {
            base_item,
            multiplier,
        } => {
            scripts.cost_multipliers.insert(base_item, multiplier);
        }
        CampaignIntent::MarkSeenTemplate(template) => {
            scripts.seen_templates.insert(template.to_ascii_lowercase());
        }
        CampaignIntent::JournalUpdate { tag, state } => {
            let key = tag.to_ascii_lowercase();
            scripts.journal.retain(|(tag, _)| tag != &key);
            scripts.journal.push((key, state));
        }
        CampaignIntent::XpAward { holder, delta } => {
            let entry = scripts.xp.entry(holder).or_insert(0);
            *entry = entry.saturating_add(delta).max(0);
        }
        CampaignIntent::UnlockGalaxyPlanet { planet, selectable } => {
            scripts.galaxy.available.insert(planet);
            if selectable {
                scripts.galaxy.selectable.insert(planet);
            }
        }
        CampaignIntent::SetTransit { module, disabled } => {
            (scripts.transit).insert(module.to_ascii_lowercase(), disabled);
        }
        CampaignIntent::QueueMovie { resref, skippable } => {
            scripts.movies.push((resref, skippable));
        }
        CampaignIntent::SetUnescapable {
            module,
            unescapable,
        } => {
            let key = module.to_ascii_lowercase();
            if unescapable {
                scripts.unescapable.insert(key);
            } else {
                scripts.unescapable.remove(&key);
            }
        }
        CampaignIntent::MarkSpawned(module) => {
            scripts.spawned.insert(module.to_ascii_lowercase());
        }
        CampaignIntent::SetCreditsStarted(started) => {
            scripts.credits_started = started;
        }
        CampaignIntent::KvWrite {
            mod_id,
            sync,
            key,
            value,
        } => match value {
            Some(value) => {
                let _ = campaign.mod_kv.set(&mod_id, sync, &key, value);
            }
            None => {
                let _ = campaign.mod_kv.remove(&mod_id, sync, &key);
            }
        },
        CampaignIntent::RequestPauseNextTick { by, pause } => {
            campaign.paused_by = by.filter(|_| pause);
            if !pause {
                campaign.mod_pause = None;
            }
        }
        CampaignIntent::AdjustReputation {
            source_faction,
            target_faction,
            delta,
        } => {
            if let Some(module) = level.module() {
                crate::module::adjust(
                    &module.repute,
                    Arc::make_mut(&mut scripts.reputation),
                    target_faction,
                    source_faction,
                    delta,
                );
            }
        }
        CampaignIntent::EmitModEvent(_)
        | CampaignIntent::CrossCellRangedEffect { .. }
        | CampaignIntent::GameComponentWrite { .. }
        | CampaignIntent::ModRequest(_)
        | CampaignIntent::RequestStartNewModule { .. } => return Some(intent),
    }
    None
}

/// Puts the merged campaign into the cell in `world`. The mod events that wait
/// in the cell stay there. What the party gained or lost in another cell raises
/// no item event here, because the cell where it happened raises it.
pub(crate) fn publish(campaign: &CampaignState, world: &mut World) {
    let events = std::mem::take(&mut world.resource_mut::<DeferredModEvents>().0);
    let (untold, same_goods) = {
        let scripts = world.resource::<Scripts>();
        let (here, now) = (&scripts.state, &campaign.scripts);
        let same_items = here.items.stamp() == now.items.stamp();
        let told = here.watch.held.as_ref().filter(|_| !same_items);
        let untold = told.map(|told| {
            let held = scripts.party_items();
            (&held - told, told - &held)
        });
        let owners = |mods: &ModCampaign| (mods.own, mods.apart);
        let same_owners = owners(&here.mods) == owners(&now.mods)
            && here.mods.players == now.mods.players
            && here.mods.factions.groups == now.mods.factions.groups;
        let same_goods = same_items
            && same_owners
            && here.gold == now.gold
            && here.mods.money == now.mods.money
            && here.cost_multipliers == now.cost_multipliers;
        (untold, same_goods)
    };
    let standing = Arc::clone(&world.resource::<Scripts>().state.reputation);
    campaign.apply_to_world(world);
    world.resource_mut::<DeferredModEvents>().0 = events;
    let mut scripts = world.resource_mut::<Scripts>();
    if standing.allegiances.is_some() {
        // Each cell works them out for its own characters.
        let now = &mut scripts.state.reputation;
        let is_same = **standing == ***now && standing.boardings == now.boardings;
        *now = match is_same {
            true => standing,
            false => Arc::new(now.with_allegiances(standing.allegiances.clone())),
        };
    }
    mod_factions::follow(world);
    let mut scripts = world.resource_mut::<Scripts>();
    if let Some((gained, lost)) = untold {
        let held = &(&scripts.party_items() - &gained) | &lost;
        scripts.state.watch.held = Some(held);
    }
    if !same_goods {
        scripts.gather_goods_again();
    }
}
