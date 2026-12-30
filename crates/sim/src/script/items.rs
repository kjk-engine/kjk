//! What scripts do with items (I19, `sim::inventory`): make them on an
//! object (stacking onto a stack of the same template, as KOTOR's
//! inventory does), walk an inventory, equip and unequip, give and take,
//! destroy. A party member's carried items are the party's (`PARTY`);
//! its equipment its own.
//!
//! An equipment change dresses the character anew at the end of the step
//! (`Out::worn_before` keeps what it wore before the step's first change;
//! `inventory::rewear`), so every view gets the new sheet in the snapshot.

use script_ncs::vm::ObjectId;

use super::state::State;
use super::{Cast, Change, Library, Out, View, key, workbench};
use crate::action::{Action, Fitting};
use crate::combat::passive;
use crate::combat::sheet::{Sheet, Weapon};
use crate::inventory::properties::Wearer;
use crate::inventory::{
    CREDITS, CRYSTAL, Catalog, Cost, FIRST_ITEM, Held, Item, ItemFacts, Items, PARTY, has_upgrade,
    properties, rewear, slots, upgrade_bit,
};
use crate::notice::Notice;

/// Whether an equip holds to the wearer's proficiencies and the item's use
/// limits (`State::equip_refusal`): play does; a tool outside play may
/// warn of them instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Limits {
    Kept,
    Warned,
}

/// An item worn: its slot, template and upgrades fitted (K1's rows as
/// bits, TSL's upgrade items by slot).
pub(crate) type Worn = (u8, String, u32, Vec<String>);

/// Whether `id` is an item's object id.
pub fn is_item(id: ObjectId) -> bool {
    (FIRST_ITEM..super::MODULE.0).contains(&id.0)
}

/// Whether `item` is a stack that `holder` carries and that an item of
/// `kind` may join. A stack that never runs out is not one.
fn joinable(item: &Item, kind: Kind, holder: u32) -> bool {
    item.holder == holder
        && item.slot.is_none()
        && !item.infinite
        && item.template == kind.template
        && item.upgrades == kind.upgrades
        && in_slots(&item.fitted) == in_slots(kind.fitted)
        && item.plot == kind.plot
        && item.charges == kind.charges
}

/// What makes items stack, as both games compare two items before stacking
/// them. The upgrades are K1's rows fitted and TSL's upgrade items by slot.
/// The games also compare an item's tag, name and stolen flag, which an
/// item here has no copy of.
#[derive(Clone, Copy)]
struct Kind<'a> {
    template: &'a str,
    upgrades: u32,
    fitted: &'a [String],
    plot: bool,
    charges: u8,
}

/// `item`'s kind (`Kind`).
fn kind_of(item: &Item) -> Kind<'_> {
    Kind {
        template: &item.template,
        upgrades: item.upgrades,
        fitted: &item.fitted,
        plot: item.plot,
        charges: item.charges,
    }
}

/// TSL's slots up to the last one filled: a slot emptied on the bench
/// and a slot never filled are the same.
fn in_slots(fitted: &[String]) -> &[String] {
    let filled = fitted.iter().rposition(|part| !part.is_empty());
    &fitted[..filled.map_or(0, |last| last + 1)]
}

/// Where `target`'s carried items are: the party's inventory for a party
/// member, else its own.
///
/// The party table `table` decides for the first seat's characters, so a
/// switch a script makes counts at once, in the same step, as `GetFirstPC`
/// sees it (`View::main_characters`). The creature switched to carries the
/// party's inventory, and the seat's own character waiting meanwhile carries
/// only its own. Brotherhood of Shadow's Taris flashback relies on it. Its
/// script switches to Channa and then empties `GetFirstPC()` into a
/// container, which takes the party's inventory. Its last script switches
/// back and empties the container into `GetFirstPC()`, which returns the
/// items to the party's inventory.
pub fn holder(view: &View, table: &super::party::Party, target: ObjectId) -> u32 {
    if view.is_main_character(table, target) {
        return PARTY;
    }
    let waiting = table.switched_body().is_some() && view.party.first() == Some(&target);
    let party = !waiting
        && view
            .thing(target)
            .and_then(|thing| thing.character)
            .is_some_and(|character| character.party);
    if party { PARTY } else { target.0 }
}

/// The `spells.2da` row an item of `facts` casts when a character of race
/// `race` uses it, on itself (`on_self`) or on another: a spell that is no
/// hostile one on itself (a medpac, a shield), a hostile one on another (a
/// droid's weapon), by those the item is for (`ItemFacts::fits`). A spell
/// its table lists for its user's own list (`Talent::on_user`) is used on
/// itself even when hostile, as both executables list it (Manaan's sonic
/// emitter, whose script kills the sharks round its user).
pub fn spell_for(library: &Library, facts: &ItemFacts, race: u8, on_self: bool) -> Option<u16> {
    let spell = facts.spell?;
    let talent = library.spell(spell.row);
    let aimed = talent.hostile != on_self || (on_self && talent.on_user);
    (facts.fits(race) && aimed).then_some(spell.row)
}

/// Whether `seat`, whose body is `body`, may change the upgrades of
/// `item`: one the party carries, or one a party member wears that the
/// seat may dress (`may_dress`).
pub(crate) fn may_upgrade(
    view: &View,
    state: &State,
    seat: crate::input::Seat,
    body: ObjectId,
    item: u32,
) -> Result<(), Notice> {
    match state.items.get(&item) {
        Some(held) if held.slot.is_some() => {
            may_dress(view, state, seat, body, ObjectId(held.holder))
        }
        Some(held) if held.holder == PARTY => Ok(()),
        _ => Err(Notice::CannotUpgrade),
    }
}

/// Whether spell `row` cast from `from` reaches `to` (metres,
/// `Talent::reach_m`).
pub fn within(library: &Library, row: u16, from: [f32; 3], to: [f32; 3]) -> bool {
    super::flat(from, to) <= library.spell(row).reach_m()
}

/// Whether the combat round of an item used at `used_ms` (sim ms; 0 for
/// none) is over at `now_ms`, so that another item may be used on a
/// target (`State::use_item`).
pub fn round_over(used_ms: u64, now_ms: u64) -> bool {
    used_ms == 0 || now_ms >= used_ms + crate::combat::ROUND_MS
}

/// Whether `seat`, whose body is `body`, may change what party member
/// `who` wears (I30 P14): its own body; for the host, also a companion of
/// the party table standing here that no seat plays. Else why not:
/// another seat plays it, or nobody does and only the host dresses it.
pub(crate) fn may_dress(
    view: &View,
    state: &State,
    seat: crate::input::Seat,
    body: ObjectId,
    who: ObjectId,
) -> Result<(), Notice> {
    if who == body {
        return Ok(());
    }
    if let Some(pc) = view.co_pc(who) {
        return match pc.seat {
            Some(owner) if owner == seat.0 => Ok(()),
            other => Err(Notice::NotYours {
                by: other.map(crate::input::Seat),
            }),
        };
    }
    let character = view
        .thing(who)
        .and_then(|thing| thing.character)
        .ok_or(Notice::CannotEquip)?;
    if let Some(by) = character.driver {
        return Err(Notice::NotYours { by: Some(by) });
    }
    let companion = state
        .party
        .available
        .values()
        .any(|npc| npc.object == Some(who.0));
    match (companion, seat == crate::world::LEADER_SEAT) {
        (true, true) => Ok(()),
        (true, false) => Err(Notice::NotYours { by: None }),
        (false, _) => Err(Notice::CannotEquip),
    }
}

/// `who` as an equip's use limits ask of it (`properties::Wearer`): its
/// feats and scores with what it wears and what runs on it, its alignment
/// as this step leaves it; the module's game's rules; the slots its body
/// has locked.
pub(crate) fn wearer(
    library: &Library,
    view: &View,
    state: &State,
    out: &Out,
    who: ObjectId,
) -> Wearer {
    let thing = view.thing(who);
    let character = thing.and_then(|thing| thing.character);
    let sheet = character.map(|character| crate::combat::Sheet {
        good_evil: out.sheet(who, character.worn).good_evil,
        ..character.sheet
    });
    Wearer {
        good_evil: sheet.map_or(crate::combat::sheet::NEUTRAL, |sheet| sheet.good_evil),
        classes: character.map_or([u8::MAX; 2], |character| {
            character.classes.map(|(class, _)| class)
        }),
        race: sheet.map_or(0, |sheet| sheet.race),
        subrace: character.map_or(0, |character| character.subrace),
        feats: sheet.map_or_else(Default::default, |sheet| sheet.feats),
        gender: character.map_or(0, |character| character.gender),
        abilities: sheet.map_or([10; 6], |sheet| sheet.abilities),
        is_pc: view.main_characters(&state.party).contains(&who),
        tag: thing
            .and_then(|thing| thing.facts.as_ref())
            .map_or_else(String::new, |facts| facts.tag.clone()),
        tsl: crate::combat::passive::Game::named(&view.module.game)
            == crate::combat::passive::Game::Tsl,
        locked: view
            .appearance(who)
            .map_or(0, |row| library.locked_slots(row)),
    }
}

impl Items {
    /// How `count` of an item of `kind` go onto the stacks of that kind that
    /// `holder` carries, in id order, each filled up to `most` before the
    /// next, as both games merge an item into an inventory. `may_join` says
    /// which stacks count. Each stack with how many it takes, and how many
    /// are left over for a stack of their own.
    fn room_in_stacks(
        &self,
        holder: u32,
        kind: Kind,
        most: u16,
        count: u16,
        may_join: impl Fn(u32) -> bool,
    ) -> (Vec<(u32, u16)>, u16) {
        let mut left = count;
        let mut stacks = Vec::new();
        if most <= 1 {
            return (stacks, left);
        }
        for (id, item) in self.held_by(holder) {
            if !joinable(item, kind, holder) || !may_join(id) {
                continue;
            }
            let room = most.saturating_sub(item.stack).min(left);
            stacks.push((id, room));
            left -= room;
            if left == 0 {
                break;
            }
        }
        (stacks, left)
    }

    /// Puts onto each stack what `room_in_stacks` found room for. The last
    /// stack joined.
    fn fill_stacks(&mut self, stacks: &[(u32, u16)]) -> Option<ObjectId> {
        for (id, count) in stacks {
            if let Some(mut item) = self.get_mut(id) {
                item.stack += count;
            }
        }
        stacks.last().map(|(id, _)| ObjectId(*id))
    }

    /// `item` added to `holder`'s carried items, as the games add an item
    /// to an inventory: it fills the stacks of the same kind (`joinable`)
    /// that `may_join` allows up to `most`, and what is left of it is a stack
    /// of its own there. Nine of ten and three more are ten and two.
    pub(crate) fn add_to(
        &mut self,
        item: u32,
        holder: u32,
        most: u16,
        may_join: impl Fn(u32) -> bool,
    ) {
        let Some(adding) = self.get(&item).cloned() else {
            return;
        };
        let others = |id| id != item && may_join(id);
        let (stacks, left) =
            self.room_in_stacks(holder, kind_of(&adding), most, adding.stack, others);
        self.fill_stacks(&stacks);
        if left == 0 {
            self.remove(&item);
        } else if let Some(mut moved) = self.get_mut(&item) {
            (moved.holder, moved.slot, moved.stack) = (holder, None, left);
        }
    }
}

impl State {
    /// A new item of `template` with `holder`, unless the template is not
    /// known. A carried stackable item joins a stack of the same template
    /// the holder has room on (the rest a new stack); the item made or
    /// joined. `restore_item_unstacked` is the one that never joins. Nothing
    /// is made when the rest cannot be numbered (`take_item_id`).
    pub fn make_item(
        &mut self,
        catalog: &Catalog,
        template: &str,
        holder: u32,
        stack: u16,
        slot: Option<u8>,
    ) -> Option<ObjectId> {
        let (item, _) = self.make_or_join(catalog, template, holder, stack, slot)?;
        Some(item)
    }

    /// What `make_item` does: the item made or joined, and the new stack if
    /// it made one.
    fn make_or_join(
        &mut self,
        catalog: &Catalog,
        template: &str,
        holder: u32,
        stack: u16,
        slot: Option<u8>,
    ) -> Option<(ObjectId, Option<ObjectId>)> {
        let facts = self.item_facts(catalog, &key(template))?.clone();
        let stack = stack.max(1);
        let (stacks, left) = if slot.is_none() {
            let new = Kind {
                template: facts.template.as_str(),
                upgrades: 0,
                fitted: facts.parts.as_slice(),
                plot: facts.plot,
                charges: facts.charges,
            };
            (self.items).room_in_stacks(holder, new, facts.stacking, stack, |_| true)
        } else {
            (Vec::new(), stack)
        };
        let made = if left > 0 {
            Some(self.new_item(&facts, holder, left, slot)?)
        } else {
            None
        };
        let joined = self.items.fill_stacks(&stacks);
        Some((joined.or(made)?, made))
    }

    /// The id of one more item, or `None` when this cell has none left. Take
    /// it before changing anything.
    pub fn take_item_id(&mut self) -> Option<u32> {
        self.next_item.take().map(|number| FIRST_ITEM + number)
    }

    /// A new item of `template` as a save held it, never joining a stack,
    /// as the original games add a saved item; none if the template is not
    /// known. The caller then puts the charges, upgrades and flags the save
    /// kept onto it (`StoryItem::apply` in `saves`).
    pub fn restore_item_unstacked(
        &mut self,
        catalog: &Catalog,
        template: &str,
        holder: u32,
        stack: u16,
        slot: Option<u8>,
    ) -> Option<ObjectId> {
        let facts = self.item_facts(catalog, &key(template))?.clone();
        self.new_item(&facts, holder, stack.max(1), slot)
    }

    /// One of `item`'s stack, as its own item where the stack is more than
    /// one (the rest left where it was, one fewer), else the item itself:
    /// what equipping wears, one of a stack, as `wear` takes one for a
    /// player. `None` as for `part_of`.
    pub(crate) fn one_of(&mut self, item: ObjectId) -> Option<ObjectId> {
        self.part_of(item, 1)
    }

    /// `count` of `item`'s stack, as its own item where the stack is more
    /// than that (the rest left where it was, `count` fewer), else the item
    /// itself. The part is a copy of the stack, so it keeps the stack's
    /// upgrades, charges and flags, as both games split a stack
    /// (`CSWSItem::SplitItem` copies the item). This is the only way to take
    /// items off a stack. An item made anew from its template would lose
    /// what the bench fitted to the stack.
    ///
    /// `None`, and the stack as it was, when the part cannot be numbered
    /// (`take_item_id`).
    fn part_of(&mut self, item: ObjectId, count: u16) -> Option<ObjectId> {
        let Some(from) = self
            .items
            .get(&item.0)
            .filter(|from| from.stack > count && count > 0 && from.slot.is_none())
        else {
            return Some(item);
        };
        let part = Item {
            stack: count,
            ..from.clone()
        };
        let id = self.take_item_id()?;
        if let Some(mut rest) = self.items.get_mut(&item.0) {
            rest.stack -= count;
        }
        self.items.insert(id, part);
        Some(ObjectId(id))
    }

    /// Record a datapad template as previously carried by `PARTY`.
    fn record_seen(&mut self, holder: u32, slot: Option<u8>, datapad: bool, template: &str) {
        if datapad && holder == PARTY && slot.is_none() {
            self.seen_templates.insert(template.to_ascii_lowercase());
        }
    }

    /// Seed `seen_templates` from datapads currently carried by `PARTY`.
    pub(crate) fn record_party_seen_templates(&mut self, catalog: &Catalog) {
        let templates: Vec<String> = self
            .items
            .held_by(PARTY)
            .filter(|(_, item)| item.slot.is_none())
            .filter(|(_, item)| {
                self.item_facts(catalog, &item.template)
                    .is_some_and(|facts| facts.datapad)
            })
            .map(|(_, item)| item.template.to_ascii_lowercase())
            .collect();
        self.seen_templates.extend(templates);
    }

    /// A new item of `facts`' template with `holder`, a stack of its own,
    /// with no upgrades. One item taken off an existing stack is
    /// `part_of`'s copy instead.
    fn new_item(
        &mut self,
        facts: &ItemFacts,
        holder: u32,
        stack: u16,
        slot: Option<u8>,
    ) -> Option<ObjectId> {
        let id = self.take_item_id()?;
        self.record_seen(holder, slot, facts.datapad, &facts.template);
        self.items.insert(
            id,
            Item {
                template: facts.template.clone(),
                holder,
                slot,
                stack,
                charges: facts.charges,
                droppable: true,
                plot: facts.plot,
                identified: true,
                infinite: false,
                non_equippable: false,
                upgrades: 0,
                fitted: facts.parts.clone(),
            },
        );
        Some(ObjectId(id))
    }

    /// A copy of `item` (its template, stack, charges, upgrades and flags)
    /// with `holder` in `slot`, a new item; none if `item` is gone.
    pub(crate) fn copy_item(&mut self, item: u32, holder: u32, slot: Option<u8>) -> Option<u32> {
        let copy = Item {
            holder,
            slot,
            ..self.items.get(&item)?.clone()
        };
        let id = self.take_item_id()?;
        self.items.insert(id, copy);
        Some(id)
    }

    /// A new item of `template` lying on the floor of `module`'s area at
    /// `at` (metres) facing `yaw` (degrees), held by the area: its
    /// template's stack, never joining another; none if the template is
    /// not known.
    pub fn lay_item(
        &mut self,
        catalog: &Catalog,
        template: &str,
        module: &str,
        (at, yaw): ([f32; 3], f32),
    ) -> Option<ObjectId> {
        let facts = self.item_facts(catalog, &key(template))?.clone();
        let made = self.new_item(&facts, super::AREA.0, facts.stack.max(1), None)?;
        let lying = crate::inventory::Lying { at, yaw };
        self.floor.insert(made.0, (module.to_string(), lying));
        Some(made)
    }

    /// The items lying on the floor of `module`'s area, by id: those the
    /// area still holds.
    pub fn lying_in<'a>(
        &'a self,
        module: &'a str,
    ) -> impl Iterator<Item = (u32, crate::inventory::Lying)> + 'a {
        self.floor
            .keys()
            .filter_map(move |id| Some((*id, self.lying(module, ObjectId(*id))?)))
    }

    /// Where `item` lies on the floor of `module`'s area, if it does.
    pub fn lying(&self, module: &str, item: ObjectId) -> Option<crate::inventory::Lying> {
        let (of, lying) = self.floor.get(&item.0)?;
        let held = self.items.get(&item.0)?.holder == super::AREA.0;
        (of == module && held).then_some(*lying)
    }

    /// `item` added to `holder`'s carried items (`Items::add_to`).
    pub fn add_to(&mut self, catalog: &Catalog, item: u32, holder: u32) {
        let Some(adding) = self.items.get(&item) else {
            return;
        };
        let template = adding.template.clone();
        let facts = self.item_facts(catalog, &template);
        let most = facts.map_or(1, |facts| facts.stacking);
        let datapad = facts.is_some_and(|facts| facts.datapad);
        self.items.add_to(item, holder, most, |_| true);
        self.record_seen(holder, None, datapad, &template);
    }

    /// `object`'s starting items (a module's first visit, or as it is
    /// made). One that never runs out (a store's) is one item of its own,
    /// the first of its template there. Only the items made take the
    /// entry's flags: one joining a stack listed before keeps that stack's,
    /// as the engines add a loaded item to an inventory. A creature's
    /// components and chemicals are its own counts (`pool_carried`).
    pub fn stock(&mut self, library: &Library, object: u32, held: &[Held], creature: bool) {
        let catalog = library.items();
        for held in held {
            let made = if held.infinite {
                let facts = catalog.get(&held.template);
                let had = self.items.held_by(object).any(|(_, item)| {
                    item.infinite && facts.is_some_and(|facts| item.template == facts.template)
                });
                (facts.filter(|_| !had))
                    .and_then(|facts| self.new_item(facts, object, held.stack.max(1), None))
            } else {
                self.make_or_join(catalog, &held.template, object, held.stack, held.slot)
                    .and_then(|(_, made)| made)
            };
            if let Some(mut item) = made.and_then(|made| self.items.get_mut(&made.0)) {
                item.droppable = held.droppable;
                item.infinite = held.infinite;
            }
        }
        if creature {
            self.pool_carried(library, object);
        }
    }

    /// The items `holder` carries (not equipped), in id order.
    pub fn carried(&self, holder: u32) -> Vec<ObjectId> {
        self.items
            .held_by(holder)
            .filter(|(_, item)| item.slot.is_none())
            .map(|(id, _)| ObjectId(id))
            .collect()
    }

    /// The item `who` has equipped in `slot`.
    pub fn in_slot(&self, who: u32, slot: u8) -> Option<ObjectId> {
        self.items
            .held_by(who)
            .find(|(_, item)| item.slot == Some(slot))
            .map(|(id, _)| ObjectId(id))
    }

    /// What `who` wears: (slot, template, upgrades fitted), by slot.
    pub(crate) fn worn(&self, who: u32) -> Vec<Worn> {
        let mut worn: Vec<Worn> = self
            .items
            .held_by(who)
            .filter_map(|(_, item)| {
                Some((
                    item.slot?,
                    item.template.clone(),
                    item.upgrades,
                    item.fitted.clone(),
                ))
            })
            .collect();
        worn.sort();
        worn
    }

    /// Puts `item` on `who` in `slot`; keeps what `who` wore before in
    /// `out`. What was in the slot goes back to `back` (its carried items'
    /// holder) and joins a stack it matches there (`stow`), as both games
    /// put back the item an equip replaces. It goes back after `item` is in
    /// the slot, so it never joins `item` itself.
    pub(crate) fn equip(
        &mut self,
        catalog: &Catalog,
        out: &mut Out,
        item: ObjectId,
        who: u32,
        slot: u8,
        back: u32,
    ) {
        if !self.items.contains_key(&item.0) {
            return;
        }
        self.wearing(out, who);
        let was = self.in_slot(who, slot).filter(|was| *was != item);
        if let Some(previous) = self.items.get(&item.0).map(|item| (item.holder, item.slot))
            && let (from, Some(_)) = previous
        {
            self.wearing(out, from);
        }
        if let Some(mut item) = self.items.get_mut(&item.0) {
            (item.holder, item.slot) = (who, Some(slot));
        }
        if let Some(was) = was {
            self.stow(catalog, out, was, back);
        }
    }

    /// `item` off its wearer and among `holder`'s carried items, where it
    /// joins a stack it matches (`add_to`). Both games put an item taken
    /// off a character back this way (`CSWSCreature::RunUnequip` adds it
    /// to the inventory with a merge). An upgraded sword taken off goes
    /// back onto the stack of swords upgraded the same.
    pub(crate) fn stow(&mut self, catalog: &Catalog, out: &mut Out, item: ObjectId, holder: u32) {
        self.carry(out, item, holder);
        self.add_to(catalog, item.0, holder);
    }

    /// Moves `item` to `holder`'s carried items as it is, without joining
    /// a stack. Taking an item off a character is `stow`.
    pub(crate) fn carry(&mut self, out: &mut Out, item: ObjectId, holder: u32) {
        let Some((from, slot)) = self.items.get(&item.0).map(|item| (item.holder, item.slot))
        else {
            return;
        };
        if slot.is_some() {
            self.wearing(out, from);
        }
        if let Some(mut item) = self.items.get_mut(&item.0) {
            (item.holder, item.slot) = (holder, None);
        }
    }

    /// One of `item` to `holder`'s carried items (`add_to`): the item
    /// itself when it is the last of its stack, else one split off it with
    /// its upgrades and flags (one fewer left); one that never runs out (a
    /// store's) a new one of its template. Whether one was handed over.
    pub(crate) fn hand_over(&mut self, catalog: &Catalog, item: u32, holder: u32) -> bool {
        let Some(from) = self.items.get(&item) else {
            return false;
        };
        if from.infinite {
            let template = from.template.clone();
            return (self.make_item(catalog, &template, holder, 1, None)).is_some();
        }
        let Some(one) = self.one_of(ObjectId(item)) else {
            return false;
        };
        self.add_to(catalog, one.0, holder);
        true
    }

    /// One of `item` gone: its stack one less, the last of it out of play
    /// (a credit taken, a key or a spike used up).
    pub fn use_one(&mut self, item: u32) {
        let Some(mut left) = self.items.get_mut(&item) else {
            return;
        };
        if left.stack > 1 {
            left.stack -= 1;
            return;
        }
        drop(left);
        self.items.remove(&item);
    }

    /// Uses up one mine kit for a mine laid, as `use_one` does, and tells
    /// the module with its "item lost" event. The original sends that event
    /// for every mine laid, even when kits are left in the stack. TSL's
    /// Khoonda needs it, because its script `a_check_mine` counts the
    /// minefields on that event. When the last kit is used up, the item
    /// leaves the party, and the scripts' step raises the event itself
    /// (`world::scripts`). So this queues it only while kits are left.
    pub(crate) fn use_kit_telling_module(&mut self, module: &crate::module::ModuleData, kit: u32) {
        self.use_one(kit);
        if self.items.get(&kit).is_none() {
            return;
        }
        let hook = super::Hook::UnacquireItem;
        if let Some(script) = hook.in_scripts(super::Holder::Module, &module.module_scripts) {
            let mut pending = super::Pending::new(script, super::MODULE);
            pending.entering = Some(ObjectId(kit));
            self.pending.push_back(pending);
        }
    }

    /// The first item casting `spells.2da` row `row` with a use left, in id
    /// order, that `holder` carries and may use so (`ItemFacts::ready`) or
    /// `user` wears.
    pub(crate) fn casting(
        &self,
        catalog: &Catalog,
        holder: u32,
        user: ObjectId,
        row: u16,
    ) -> Option<u32> {
        let casts = |(_, item): &(u32, &Item)| {
            self.item_facts(catalog, &item.template)
                .is_some_and(|facts| {
                    facts.ready(item.slot.is_some())
                        && facts.spell.is_some_and(|spell| spell.row == row)
                        && item.uses(facts) > 0
                })
        };
        if holder == user.0 {
            return self.items.held_by(holder).find(casts).map(|(id, _)| id);
        }
        let first = |holder: u32, worn: bool| {
            self.items
                .held_by(holder)
                .filter(|(_, item)| item.slot.is_some() == worn)
                .find(casts)
                .map(|(id, _)| id)
        };
        first(holder, false)
            .into_iter()
            .chain(first(user.0, true))
            .min()
    }

    /// The item character `who` may cast `spells.2da` row `row` from, as a
    /// talent (an item's spell is one: the AI's `GetCreatureTalent…` finds
    /// a droid's utility item so): one it carries or wears with a use left
    /// (`casting`), for its race.
    pub(crate) fn item_talent(
        &self,
        catalog: &Catalog,
        view: &View,
        who: ObjectId,
        row: u16,
    ) -> Option<u32> {
        let race = view.thing(who)?.character?.race;
        let item = self.casting(catalog, holder(view, &self.party, who), who, row)?;
        let facts = self.item_facts(catalog, &self.items.get(&item)?.template)?;
        facts.fits(race).then_some(item)
    }

    /// One use of `item` (`ItemSpell::cost`): one of its stack, or its
    /// charges, the item gone with the last (K1's "automatically discarded
    /// after all available charges are consumed"); whether it had the use.
    pub(crate) fn spend(&mut self, catalog: &Catalog, out: &mut Out, item: u32) -> bool {
        let Some(held) = self.items.get(&item) else {
            return false;
        };
        let Some(spell) = self
            .item_facts(catalog, &held.template)
            .and_then(|facts| facts.spell)
        else {
            return false;
        };
        let left = match spell.cost() {
            Cost::Free => return true,
            Cost::One => held.stack.saturating_sub(1),
            Cost::Charges(each) if held.charges >= each => u16::from(held.charges - each),
            Cost::Charges(_) => return false,
        };
        if left == 0 {
            self.destroy_item(out, ObjectId(item));
        } else if let Some(mut held) = self.items.get_mut(&item) {
            match spell.cost() {
                Cost::Charges(_) => held.charges = left as u8,
                _ => held.stack = left,
            }
        }
        true
    }

    /// Item `item` used by character `who` on `target` (`Action::UseItem`,
    /// and the AI's item talents): one its holder carries that is not worn
    /// (a medpac, a stim), or one it wears (a droid's utility item, its
    /// shield), whose spell it may cast on that target (`spell_for`) and
    /// whose spell has an impact script to do what it does; else it is
    /// refused and kept. A kind one of the item buttons takes, used on
    /// itself, is used as that button's press would (`Change::UseItem`:
    /// its use time, its script cast and one use taken as the use lands,
    /// `combat::items::press`); any other has one use taken (`spend`) and
    /// is cast now for the step's scripts.
    pub(crate) fn use_item(
        &mut self,
        library: &Library,
        view: &View,
        out: &mut Out,
        who: ObjectId,
        item: u32,
        target: ObjectId,
    ) -> Result<Option<Cast>, Notice> {
        let catalog = library.items();
        let user = view
            .thing(who)
            .and_then(|thing| thing.character)
            .ok_or(Notice::CannotUse)?;
        let race = user.race;
        // An item's spell used on another (a droid's shock arm, a flame
        // thrower) is an action of the user's combat round in both games'
        // executables, which take one such action a round: the next waits
        // out the round the last one began.
        if target != who && !round_over(user.item_used_ms, view.now_ms) {
            return Err(Notice::CannotUse);
        }
        let on = view
            .thing(target)
            .filter(|thing| thing.character.is_some())
            .ok_or(Notice::CannotUse)?;
        let at = on.position;
        let from = view.thing(who).map_or(at, |thing| thing.position);
        let held = self.items.get(&item).ok_or(Notice::CannotUse)?;
        let facts = self
            .item_facts(catalog, &held.template)
            .ok_or(Notice::CannotUse)?;
        let carried = held.holder == holder(view, &self.party, who) && held.slot.is_none();
        let worn = held.holder == who.0 && held.slot.is_some();
        let hands_locked = super::row_hands_locked(Some(library), view.appearance(who));
        let row = spell_for(library, facts, race, target == who)
            .filter(|_| (carried || worn) && facts.ready(worn))
            .filter(|row| target == who || within(library, *row, from, at))
            .filter(|row| !(hands_locked && crate::combat::items::use_of(*row).is_some()))
            .ok_or(Notice::CannotUse)?;
        let pressed =
            target == who && crate::combat::items::use_of(row).is_some_and(|known| !known.thrown());
        let shield = facts.shield;
        // A kind a button takes leaves the goods as its use lands
        // (`combat::items::press`); any other now.
        if library.impact(row).is_none() || (!pressed && !self.spend(catalog, out, item)) {
            return Err(Notice::CannotUse);
        }
        // TSL: a party member using an item in a duel that forbids it.
        if super::in_party(view, self, who)
            && let Some(broken) = super::party::forfeit::using(self.party.forfeit, shield)
        {
            super::forfeit(view, self, broken);
        }
        if pressed {
            out.changes.push(Change::UseItem { who, row });
            return Ok(None);
        }
        out.changes.push(Change::ItemCast { who, row });
        Ok(Some(Cast {
            caster: who,
            row,
            target,
            at: view.aimed_at(on),
            caught: Vec::new(),
            rolled: Vec::new(),
            from_item: true,
            area_effect: None,
            delivery: view.delivery,
        }))
    }

    /// What fitting `upgrade` (one the party carries) into `item` comes to
    /// (`Action::Fit`; whose it may be is `may_upgrade`'s): a colour crystal
    /// makes a lightsaber its colour's of its hilt (`Catalog::recolour`),
    /// the crystal it had back to the party, what is fitted kept, and the
    /// new lightsaber off its wearer if it may not be held there
    /// (`rehold`); else an
    /// upgrade goes into it (one of the party's): TSL's into a slot of its
    /// kind (`ItemFacts::slot_kinds`), the one `replace` names or the first
    /// empty, and not of an upgrade level above the item's (a crystal of
    /// any, as TSL's bench lists them, `CRYSTAL`); K1's of a row
    /// and kind the item takes, the one of that kind `replace` names back to
    /// the party, which a full kind needs (`properties::room`). Its wearer
    /// is dressed anew.
    pub fn fit(
        &mut self,
        catalog: &Catalog,
        out: &mut Out,
        item: u32,
        upgrade: u32,
        replace: Option<u8>,
        book: &rules::RuleBook,
    ) -> Result<(), Notice> {
        let refused = Notice::CannotUpgrade;
        let target = self.items.get(&item).ok_or(refused.clone())?;
        let facts = self
            .item_facts(catalog, &target.template)
            .ok_or(refused.clone())?
            .clone();
        let fitted = target.upgrades;
        let in_slots = target.fitted.clone();
        let part = self
            .items
            .get(&upgrade)
            .filter(|part| part.holder == PARTY && part.slot.is_none() && upgrade != item)
            .and_then(|part| self.item_facts(catalog, &part.template))
            .ok_or(refused.clone())?
            .clone();
        if let Some(colour) = catalog
            .recolour(&part, &facts)
            .filter(|template| *template != facts.template)
        {
            let other_kind = catalog
                .get(colour)
                .is_some_and(|saber| saber.base_item != facts.base_item);
            let colour = colour.to_string();
            let had = catalog
                .crystal_of(&facts.template)
                .map(|crystal| crystal.template.clone());
            if let Some(had) = had {
                self.part_back(catalog, &had)?;
            }
            self.refit(out, item, |held| held.template = colour);
            if other_kind {
                self.rehold(catalog, out, item, book);
            }
        } else if !facts.slot_kinds.is_empty() {
            let (_, kind) = part.upgrade.ok_or(refused.clone())?;
            if part.upgrade_level > facts.upgrade_level && kind != CRYSTAL {
                return Err(refused);
            }
            let of_kind = |slot: &usize| facts.slot_kinds[*slot] == kind;
            let empty = |slot: &usize| in_slots.get(*slot).is_none_or(String::is_empty);
            let slot = match replace.map(usize::from) {
                Some(slot) if slot < facts.slot_kinds.len() && of_kind(&slot) => slot,
                Some(_) => return Err(refused),
                None => (0..facts.slot_kinds.len())
                    .filter(of_kind)
                    .find(empty)
                    .ok_or(refused)?,
            };
            if !empty(&slot) {
                self.unfit(catalog, out, item, slot as u8)?;
            }
            let slots = facts.slot_kinds.len();
            self.refit(out, item, |held| {
                held.fitted.resize(slots, String::new());
                held.fitted[slot] = part.template.clone();
            });
        } else {
            let (row, kind) = part
                .upgrade
                .and_then(|(row, kind)| Some((u8::try_from(row).ok()?, kind)))
                .ok_or(refused.clone())?;
            let bit = upgrade_bit(row)
                .filter(|bit| fitted & bit == 0)
                .filter(|_| facts.takes(row).is_some_and(|takes| takes.kind == kind))
                .ok_or(refused.clone())?;
            let of_kind: Vec<u8> = facts
                .upgrades
                .iter()
                .filter(|other| other.kind == kind && has_upgrade(fitted, other.row))
                .map(|other| other.row)
                .collect();
            let out_row = replace.filter(|row| of_kind.contains(row));
            if out_row.is_none() && of_kind.len() >= properties::room(kind) {
                return Err(refused);
            }
            if let Some(row) = out_row {
                self.unfit(catalog, out, item, row)?;
            }
            self.refit(out, item, |held| held.upgrades |= bit);
        }
        self.use_one(upgrade);
        Ok(())
    }

    /// An upgrade taken out of `item` and back to the party
    /// (`Action::Unfit`), its wearer dressed anew: TSL's in slot `row` of
    /// one with slots, else K1's of `upgrade.2da` row `row`.
    pub fn unfit(
        &mut self,
        catalog: &Catalog,
        out: &mut Out,
        item: u32,
        row: u8,
    ) -> Result<(), Notice> {
        let held = self.items.get(&item).ok_or(Notice::CannotUpgrade)?;
        let facts = self
            .item_facts(catalog, &held.template)
            .ok_or(Notice::CannotUpgrade)?;
        if facts.slot_kinds.is_empty() {
            let bit = upgrade_bit(row).ok_or(Notice::CannotUpgrade)?;
            let template = facts
                .takes(row)
                .filter(|_| held.upgrades & bit != 0)
                .map(|upgrade| upgrade.template.clone())
                .ok_or(Notice::CannotUpgrade)?;
            self.part_back(catalog, &template)?;
            self.refit(out, item, |held| held.upgrades &= !bit);
        } else {
            let slot = usize::from(row);
            let template = held
                .fitted
                .get(slot)
                .filter(|template| !template.is_empty())
                .cloned()
                .ok_or(Notice::CannotUpgrade)?;
            self.part_back(catalog, &template)?;
            self.refit(out, item, |held| held.fitted[slot].clear());
        }
        Ok(())
    }

    /// One of `template`, which the bench takes out of an item, back to the
    /// party. Nothing comes back of a template that is not known. Refused
    /// when it cannot be numbered (`take_item_id`), so it comes before the
    /// change to the item.
    fn part_back(&mut self, catalog: &Catalog, template: &str) -> Result<(), Notice> {
        let known = self.item_facts(catalog, &key(template)).is_some();
        let made = self.make_item(catalog, template, PARTY, 1, None);
        if known && made.is_none() {
            return Err(Notice::CannotUpgrade);
        }
        Ok(())
    }

    /// What an upgrade bench's Assemble comes to (`Action::Assemble`; whose
    /// the item may be is `may_upgrade`'s): its changes made in turn
    /// (`fit`, `unfit`), every one or, one refused, none. One of a stack
    /// is split off it first and changed alone. Every edited item that is
    /// not worn is then added back to its holder (`add_to`), whether it was
    /// split off or not, so that it joins a stack it now matches, as KOTOR
    /// 2's bench puts every edited item back with a merge. TSL's item (one
    /// with slots) is off its wearer while on TSL's bench: back on after
    /// only if `wearer`, who wore it, may wear it as it now is (its feats,
    /// its limits), else it goes back to the party with a merge too. A
    /// lightsaber a colour crystal took off its wearer (`rehold`) is added
    /// back to the party in the same way.
    pub(crate) fn assemble(
        &mut self,
        catalog: &Catalog,
        out: &mut Out,
        (item, changes): (u32, &[Fitting]),
        (wearer, book): (Option<&Wearer>, &rules::RuleBook),
    ) -> Result<(), Notice> {
        let before = (self.items.clone(), self.next_item);
        let item = (self.one_of(ObjectId(item)))
            .ok_or(Notice::CannotUpgrade)?
            .0;
        let made = changes.iter().try_for_each(|change| match *change {
            Fitting::In { upgrade, replace } => {
                self.fit(catalog, out, item, upgrade, replace, book)
            }
            Fitting::Out(row) => self.unfit(catalog, out, item, row),
        });
        if let Err(refused) = made {
            (self.items, self.next_item) = before;
            return Err(refused);
        }
        let worn = self
            .items
            .get(&item)
            .is_some_and(|held| held.slot.is_some());
        if !worn {
            let holder = self.items.get(&item).map_or(PARTY, |held| held.holder);
            self.add_to(catalog, item, holder);
            return Ok(());
        }
        let held = self.items.get(&item).ok_or(Notice::CannotUpgrade)?;
        let facts = self
            .item_facts(catalog, &held.template)
            .ok_or(Notice::CannotUpgrade)?;
        if let Some(wearer) = wearer.filter(|_| !facts.slot_kinds.is_empty()) {
            let now = facts.fitted(held.upgrades, &held.fitted, catalog, &self.known);
            let wears = passive::may_equip(&wearer.feats, &now.needs)
                && properties::may_wear(&now.limits, wearer).is_ok();
            if !wears {
                self.stow(catalog, out, ObjectId(item), PARTY);
            }
        }
        Ok(())
    }

    /// Worn `item` to the party if its wearer may no longer hold it where
    /// it is, after a colour crystal made it a lightsaber of another base
    /// item (`fit`, `Catalog::recolour`).
    /// KOTOR 2's bench checks that the wearer may still equip the item it
    /// made, and puts the item with the party's otherwise. The checks are
    /// an equip's (`wear_with_rules`): the hand's slot must take the new
    /// lightsaber, and in the off hand it must go with the main hand's
    /// weapon. A new main hand lightsaber sends an off hand weapon that no
    /// longer goes with it to the party.
    fn rehold(&mut self, catalog: &Catalog, out: &mut Out, item: u32, book: &rules::RuleBook) {
        let Some((holder, slot, template)) = self
            .items
            .get(&item)
            .and_then(|held| Some((held.holder, held.slot?, held.template.clone())))
        else {
            return;
        };
        let taken = self
            .item_facts(catalog, &template)
            .filter(|facts| facts.slots & 1 << slots::rules(slot) != 0)
            .map(|facts| facts.weapon);
        let Some(weapon) = taken else {
            self.stow(catalog, out, ObjectId(item), PARTY);
            return;
        };
        let Some(&[right, left]) = slots::SETS.iter().find(|set| set.contains(&slot)) else {
            return;
        };
        let pairs =
            |right: &Weapon, left: &Weapon| crate::inventory::pairs_with_rules(right, left, book);
        if slot == left {
            let paired = self
                .held_weapon(catalog, holder, right)
                .zip(weapon)
                .is_some_and(|(right, left)| pairs(&right, &left));
            if !paired {
                self.stow(catalog, out, ObjectId(item), PARTY);
            }
        } else if let Some(off) = self.held_weapon(catalog, holder, left)
            && !weapon.is_some_and(|right| pairs(&right, &off))
            && let Some(off) = self.in_slot(holder, left)
        {
            self.stow(catalog, out, off, PARTY);
        }
    }

    /// `change` made to `item`, what its wearer wore noted first.
    fn refit(&mut self, out: &mut Out, item: u32, change: impl FnOnce(&mut Item)) {
        if let Some((holder, Some(_))) = self.items.get(&item).map(|held| (held.holder, held.slot))
        {
            self.wearing(out, holder);
        }
        if let Some(mut held) = self.items.get_mut(&item) {
            change(&mut held);
        }
    }

    /// `item`, carried by the party, into `container` (a player's put,
    /// `world::containers`): its whole stack, or `count` of it split off as
    /// an item of its own (`part_of`); anything else stays where it is. The
    /// item that went in, or `item`.
    pub fn put_in(&mut self, item: u32, container: u32, count: Option<u16>) -> u32 {
        let carried = self
            .items
            .get(&item)
            .is_some_and(|held| held.holder == PARTY && held.slot.is_none());
        if !carried {
            return item;
        }
        let Some(part) = self.part_of(ObjectId(item), count.unwrap_or(0)) else {
            return item;
        };
        if let Some(mut held) = self.items.get_mut(&part.0) {
            held.holder = container;
        }
        part.0
    }

    /// What `container` holds that a player may take, in id order: what it
    /// carries and drops (its template's items, what scripts gave it, what
    /// the party put in). The loot window lists these
    /// (`Goods::carried`, a container held open).
    pub fn loot(&self, container: u32) -> impl Iterator<Item = (u32, &Item)> {
        self.items
            .held_by(container)
            .filter(|(_, item)| item.slot.is_none() && item.droppable)
    }

    /// `item`, which `container` holds, to the party: what a player took
    /// from it (`world::containers`), its whole stack or `count` of it.
    /// Credits are the party's gold, a credit each; components and
    /// chemicals its pools, as every item the party receives
    /// (`pool_carried`): what they gained.
    pub fn take_item(
        &mut self,
        library: &Library,
        container: u32,
        item: u32,
        count: Option<u16>,
    ) -> workbench::Acquired {
        if self.loot(container).any(|(id, _)| id == item)
            && let Some(part) = self.part_of(ObjectId(item), count.unwrap_or(0))
        {
            self.hand_stack(library.items(), part.0);
        }
        self.pool_carried(library, PARTY)
    }

    /// A take all: everything `container` holds that may be taken
    /// (`loot`), as `take_item` takes each. Whether anything went, and
    /// what the pools gained.
    pub fn take_rest(&mut self, library: &Library, container: u32) -> (bool, workbench::Acquired) {
        let rest: Vec<u32> = self.loot(container).map(|(id, _)| id).collect();
        for &item in &rest {
            self.hand_stack(library.items(), item);
        }
        (!rest.is_empty(), self.pool_carried(library, PARTY))
    }

    /// `item`'s whole stack to the party: credits as its gold, the rest
    /// joining its stacks (`hand_over`).
    pub(crate) fn hand_stack(&mut self, catalog: &Catalog, item: u32) {
        let Some(held) = self.items.get(&item) else {
            return;
        };
        let stack = held.stack;
        let credits = self
            .item_facts(catalog, &held.template)
            .is_some_and(|facts| facts.base_item == CREDITS);
        if credits {
            self.gold = self.gold.saturating_add(i32::from(stack));
            self.items.remove(&item);
        } else {
            for _ in 0..stack.max(1) {
                if !self.hand_over(catalog, item, PARTY) {
                    break;
                }
            }
        }
    }

    /// What an equipping action on `who` (whose feats are `feats`) comes to
    /// (`Action::Equip`, `Unequip`, `EquipOn`, `UnequipFrom`; whose it may
    /// be is `may_dress`'s): one of an item the party carries that fits
    /// `slot` (a second-set hand by its first-set hand's rules,
    /// `slots::rules`) and whose feats `who` has worn there, what was there back
    /// with the party; or the item in `slot` back with the party. A refusal
    /// is for its player.
    #[allow(dead_code)]
    pub fn wear(
        &mut self,
        catalog: &Catalog,
        out: &mut Out,
        (who, wearer): (u32, &Wearer),
        action: Action,
    ) -> Result<(), Notice> {
        self.wear_with_limits(
            catalog,
            out,
            (who, wearer),
            action,
            Limits::Kept,
            &rules::DEFAULTS,
        )
    }

    /// Like [`State::wear`], reading equipment pairing rules from `book`.
    pub fn wear_with_rules(
        &mut self,
        catalog: &Catalog,
        out: &mut Out,
        (who, wearer): (u32, &Wearer),
        action: Action,
        book: &rules::RuleBook,
    ) -> Result<(), Notice> {
        self.wear_with_limits(catalog, out, (who, wearer), action, Limits::Kept, book)
    }

    /// Moves any off-hand weapon that violates `inventory::pairs_with_rules`
    /// under `book` back into its holder's pack (or `PARTY` for `party_holders`),
    /// returning the affected holder object IDs. Called on save/snapshot load
    /// when a mod such as `saber-blaster-stance` has been disabled.
    pub fn sanitize_weapon_pairs(
        &mut self,
        catalog: &Catalog,
        book: &rules::RuleBook,
        party_holders: &[u32],
    ) -> Vec<u32> {
        let mut holders: Vec<u32> = self
            .items
            .values()
            .filter_map(|item| item.slot.is_some().then_some(item.holder))
            .collect();
        holders.sort_unstable();
        holders.dedup();
        let mut touched = Vec::new();
        let mut out = Out::default();
        for holder in holders {
            let mut changed = false;
            for &[right_slot, left_slot] in &slots::SETS {
                if let (Some(right), Some(left)) = (
                    self.held_weapon(catalog, holder, right_slot),
                    self.held_weapon(catalog, holder, left_slot),
                ) && !crate::inventory::pairs_with_rules(&right, &left, book)
                    && let Some(off_id) = self.in_slot(holder, left_slot)
                {
                    let dest = if holder == PARTY || party_holders.contains(&holder) {
                        PARTY
                    } else {
                        holder
                    };
                    self.stow(catalog, &mut out, off_id, dest);
                    changed = true;
                }
            }
            if changed {
                touched.push(holder);
            }
        }
        touched
    }

    /// The items `holder` carries slotted as the party table keeps them
    /// (`Kept::worn`), whatever the creature they left wore last
    /// (Dantooine's `k_pdan_cut01` strips Bastila for the sparring, on a
    /// creature then destroyed): as `make_npc` dresses one made from it.
    pub fn dress_as_kept(&mut self, holder: u32, worn: &[u32; slots::COUNT as usize]) {
        for item_id in self.items.ids_held_by(holder) {
            if let Some(mut item) = self.items.get_mut(&item_id) {
                item.slot = worn
                    .iter()
                    .position(|kept| *kept == item_id)
                    .map(|slot| slot as u8);
            }
        }
    }

    /// Why `wearer` may not use `facts` (a proficiency it lacks, the
    /// item's use limits, or a two-handed / double-bladed weapon when its off
    /// hand is locked), as `wear` refuses it; `None` when it may.
    pub fn equip_refusal(facts: &ItemFacts, wearer: &Wearer) -> Option<Notice> {
        if slots::locked(wearer.locked, slots::LEFT_WEAPON)
            && facts.weapon.is_some_and(|w| {
                !w.one_handed() || w.build & crate::combat::sheet::build::DOUBLE != 0
            })
        {
            return Some(Notice::Line(properties::refusals::LOCKED_SLOT));
        }
        if !passive::may_equip(&wearer.feats, &facts.needs) {
            return Some(Notice::Line(passive::NOT_PROFICIENT));
        }
        properties::may_wear(&facts.limits, wearer)
            .err()
            .map(Notice::Line)
    }

    fn wear_with_limits(
        &mut self,
        catalog: &Catalog,
        out: &mut Out,
        (who, wearer): (u32, &Wearer),
        action: Action,
        limits: Limits,
        book: &rules::RuleBook,
    ) -> Result<(), Notice> {
        // A slot its body has locked is neither filled nor emptied by its
        // player (TSL's equip screen; what the hands' pairing moves on its
        // own, as the game's own equipping does, is not held back).
        let chosen = match action {
            Action::Equip { slot, .. }
            | Action::EquipOn { slot, .. }
            | Action::Unequip(slot)
            | Action::UnequipFrom { slot, .. } => Some(slot),
            _ => None,
        };
        if matches!(limits, Limits::Kept)
            && chosen.is_some_and(|slot| slots::locked(wearer.locked, slot))
        {
            return Err(Notice::Line(properties::refusals::LOCKED_SLOT));
        }
        match action {
            Action::Equip { item, slot } | Action::EquipOn { item, slot, .. } => {
                let facts = self
                    .items
                    .get(&item)
                    .filter(|carried| {
                        carried.holder == PARTY && carried.slot.is_none() && !carried.non_equippable
                    })
                    .and_then(|carried| {
                        let facts = self.item_facts(catalog, &carried.template)?;
                        // As its upgrades leave it: a fitted crystal's limits
                        // are its own.
                        Some(facts.fitted(carried.upgrades, &carried.fitted, catalog, &self.known))
                    })
                    .filter(|facts| {
                        slot < slots::COUNT && facts.slots & 1 << slots::rules(slot) != 0
                    })
                    // A droid wears only what is for droids, a human only what
                    // is for humans (`droidorhuman`): T3-M4 takes no forearm
                    // band nor stealth unit, nor the Exile a droid's device.
                    .filter(|facts| facts.fits(wearer.race))
                    .ok_or(Notice::CannotEquip)?;
                if let (Limits::Kept, Some(refused)) = (limits, Self::equip_refusal(&facts, wearer))
                {
                    return Err(refused);
                }
                // The hands pair (`inventory::pairs`): an off hand takes only
                // what goes with its main hand's weapon; a main hand's new
                // weapon sends an off hand that no longer goes with it back.
                let pairs = |right: &Weapon, left: &Weapon| {
                    crate::inventory::pairs_with_rules(right, left, book)
                };
                let unpaired = match slots::SETS.iter().find(|set| set.contains(&slot)) {
                    Some(&[right, left]) if slot == left => {
                        let paired = self
                            .held_weapon(catalog, who, right)
                            .zip(facts.weapon)
                            .is_some_and(|(right, left)| pairs(&right, &left));
                        if !paired {
                            return Err(Notice::CannotEquip);
                        }
                        None
                    }
                    Some(&[_, left]) => self
                        .held_weapon(catalog, who, left)
                        .filter(|off| !facts.weapon.is_some_and(|right| pairs(&right, off)))
                        .and_then(|_| self.in_slot(who, left)),
                    None => None,
                };
                // One of a stack, split off as a copy (`one_of`), so the
                // upgrades fitted to the stack stay on the item worn.
                let one = self.one_of(ObjectId(item)).ok_or(Notice::CannotEquip)?;
                self.equip(catalog, out, one, who, slot, PARTY);
                if let Some(off) = unpaired {
                    self.stow(catalog, out, off, PARTY);
                }
            }
            Action::Unequip(slot) | Action::UnequipFrom { slot, .. } => {
                // An off hand goes with its main hand [verify: K1's].
                let off = slots::SETS
                    .iter()
                    .find(|set| set[0] == slot)
                    .and_then(|&[_, left]| self.in_slot(who, left));
                for worn in self.in_slot(who, slot).into_iter().chain(off) {
                    self.stow(catalog, out, worn, PARTY);
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// The weapon of the item `who` holds in `slot`, if it is one.
    fn held_weapon(&self, catalog: &Catalog, who: u32, slot: u8) -> Option<Weapon> {
        let item = self.items.get(&self.in_slot(who, slot)?.0)?;
        self.item_facts(catalog, &item.template)?.weapon
    }

    /// Whether `who` holds a ranged weapon in its second weapon set.
    pub(crate) fn ranged_in_second_set(&self, catalog: &Catalog, who: u32) -> bool {
        slots::SETS[1].iter().any(|&slot| {
            self.held_weapon(catalog, who, slot)
                .is_some_and(|weapon| weapon.delivery.ranged())
        })
    }

    /// `who`'s weapon sets exchanged at once (TSL's `ActionSwitchWeapons`,
    /// the swap button; `slots::SETS`): the second set's hands to the
    /// first's, the first's to the second's, an empty hand as it is (an
    /// empty second set leaves it unarmed and keeps the first in the
    /// second). Each item met its set's rules on the way in, and the sets'
    /// rules are one (`slots::rules`), so none is refused on the way across.
    /// Its sheet is dressed anew at the end of the step. The items moved,
    /// with the slots they went to.
    pub(crate) fn switch_weapons(&mut self, out: &mut Out, who: u32) -> Vec<(u32, u8)> {
        let held: Vec<(u32, u8)> = self
            .items
            .held_by(who)
            .filter_map(|(id, item)| {
                let slot = item.slot?;
                let set = slots::SETS.iter().position(|set| set.contains(&slot))?;
                let hand = slots::SETS[set].iter().position(|at| *at == slot)?;
                Some((id, slots::SETS[1 - set][hand]))
            })
            .collect();
        if held.is_empty() {
            return held;
        }
        self.wearing(out, who);
        out.changes
            .push(Change::WeaponSetsSwitched { who: ObjectId(who) });
        for &(id, slot) in &held {
            if let Some(mut item) = self.items.get_mut(&id) {
                item.slot = Some(slot);
            }
        }
        held
    }

    /// Takes `item` out of play.
    pub(crate) fn destroy_item(&mut self, out: &mut Out, item: ObjectId) {
        if let Some((from, Some(_))) = self.items.get(&item.0).map(|item| (item.holder, item.slot))
        {
            self.wearing(out, from);
        }
        self.items.remove(&item.0);
        self.floor.remove(&item.0);
    }

    /// Notes what `who` wears before this step's first change to it.
    fn wearing(&self, out: &mut Out, who: u32) {
        if who != PARTY && !out.worn_before.contains_key(&who) {
            out.worn_before.insert(who, self.worn(who));
        }
    }

    /// The new sheets of those whose equipment changed this step. A
    /// creature made in this step counts too. TSL's prologue makes T3-M4
    /// from his template, which puts a mining laser in his hand, and in the
    /// same script takes the laser out of his hand and destroys it
    /// (`a_bet3m4`). His sheet must lose the laser as well, or he stands up
    /// armed with a weapon that is not an item.
    pub(crate) fn dress_changed(&self, catalog: &Catalog, view: &View, out: &mut Out) {
        for (who, before) in std::mem::take(&mut out.worn_before) {
            let after = self.worn(who);
            if after == before {
                continue;
            }
            let Some(worn) = super::influence::sheet(view, out, ObjectId(who)) else {
                continue;
            };
            out.changes.push(Change::Sheet {
                who: ObjectId(who),
                sheet: self.redress(catalog, worn, &before, &after),
            });
        }
    }

    /// `bare`, a sheet made without its items, dressed by what `who` wears
    /// now (`world::arena::edits`).
    pub(crate) fn dressed(&self, catalog: &Catalog, who: u32, bare: Sheet) -> Sheet {
        self.redress(catalog, bare, &[], &self.worn(who))
    }

    /// `sheet` dressed anew for what was worn `before` now being `after`.
    pub(crate) fn redress(
        &self,
        catalog: &Catalog,
        sheet: Sheet,
        before: &[Worn],
        after: &[Worn],
    ) -> Sheet {
        let facts = |worn: &[Worn]| -> Vec<(u8, ItemFacts)> {
            worn.iter()
                .filter_map(|(slot, template, upgrades, fitted)| {
                    let facts = self.item_facts(catalog, template)?;
                    Some((*slot, facts.fitted(*upgrades, fitted, catalog, &self.known)))
                })
                .collect()
        };
        fn by_ref(worn: &[(u8, ItemFacts)]) -> Vec<(u8, &ItemFacts)> {
            worn.iter().map(|(slot, facts)| (*slot, facts)).collect()
        }
        let (before, after) = (facts(before), facts(after));
        rewear(sheet, &by_ref(&before), &by_ref(&after))
    }

    /// `sheet` of `who` with the weapons in its hands made again from the
    /// items it holds there, by this build's item rules. A loaded save
    /// does this, because a sheet keeps the weapon an older build made
    /// when the item was put on (issue 483). A sheet with nothing in its
    /// hands is kept as it is.
    pub fn rearmed(&self, catalog: &Catalog, who: u32, sheet: Sheet) -> Sheet {
        let after = self.worn(who);
        let in_hand = |slot: u8| slot == slots::RIGHT_WEAPON || slot == slots::LEFT_WEAPON;
        if !after.iter().any(|worn| in_hand(worn.0)) {
            return sheet;
        }
        let before: Vec<Worn> = after
            .iter()
            .filter(|worn| !in_hand(worn.0))
            .cloned()
            .collect();
        self.redress(catalog, sheet, &before, &after)
    }

    /// `action` (`Action::Equip` of an item the party carries, or
    /// `Action::Unequip`) done on `who` outside play, by the rules a
    /// player's own goes through (`wear`), its proficiencies and use limits
    /// held to or not (`limits`): its `sheet` dressed anew as the step's
    /// end dresses it. For a tool that changes a save (the save editor,
    /// which warns of those limits rather than holding to them); a refusal
    /// as its player is told it.
    pub fn wear_outside(
        &mut self,
        catalog: &Catalog,
        (who, wearer): (u32, &Wearer),
        sheet: Sheet,
        (action, limits): (Action, Limits),
    ) -> Result<Sheet, Notice> {
        self.wear_outside_with_rules(
            catalog,
            (who, wearer),
            sheet,
            (action, limits),
            &rules::DEFAULTS,
        )
    }

    /// Like [`State::wear_outside`], reading equipment pairing rules from `book`.
    pub fn wear_outside_with_rules(
        &mut self,
        catalog: &Catalog,
        (who, wearer): (u32, &Wearer),
        sheet: Sheet,
        (action, limits): (Action, Limits),
        book: &rules::RuleBook,
    ) -> Result<Sheet, Notice> {
        let mut out = Out::default();
        let before = self.worn(who);
        self.wear_with_limits(catalog, &mut out, (who, wearer), action, limits, book)?;
        Ok(self.redress(catalog, sheet, &before, &self.worn(who)))
    }
}

/// True if `facts` describes a basic equippable lightsaber (non-plot).
pub(crate) fn is_basic_saber(facts: &ItemFacts) -> bool {
    !facts.plot
        && facts.weapon.as_ref().is_some_and(|weapon| {
            matches!(weapon.delivery, crate::combat::sheet::Delivery::Saber(_))
        })
}

/// True if `facts` describes a basic Jedi robe (non-plot armour whose template names a robe).
pub(crate) fn is_basic_robe(facts: &ItemFacts) -> bool {
    !facts.plot
        && facts.armour.is_some()
        && facts.slots & (1 << slots::BODY) != 0
        && (facts.template.contains("jedirobe") || facts.template.contains("robe"))
}

/// Notes that the party already has a basic lightsaber or robe that is no
/// plot item, on `hero` or in its shared inventory, so a guest's character
/// made from now on starts with a copy (`grant_mirrored_pc_gear`).
pub(crate) fn note_mirrored_pc_gear(state: &mut State, catalog: &Catalog, hero: u32) {
    let has = |basic: fn(&ItemFacts) -> bool| {
        [PARTY, hero].into_iter().any(|holder| {
            state.items.ids_held_by(holder).into_iter().any(|id| {
                state
                    .items
                    .get(&id)
                    .filter(|held| !held.plot)
                    .and_then(|held| state.item_facts(catalog, &held.template))
                    .is_some_and(basic)
            })
        })
    };
    let (saber, robe) = (has(is_basic_saber), has(is_basic_robe));
    state.pc_saber_mirrored |= saber;
    state.pc_robe_mirrored |= robe;
}

/// Grant `copies` basic non-plot lightsaber(s) and/or basic Jedi robe(s) into
/// `PARTY` inventory so Guest Co-PCs share key story gear milestones without
/// ever duplicating plot items.
pub fn grant_mirrored_pc_gear(
    state: &mut State,
    catalog: &Catalog,
    saber: bool,
    robe: bool,
    copies: usize,
) {
    if copies == 0 {
        return;
    }
    if saber {
        let tpl = ["g_w_lghtsbr01", "g_w_lghtsbr03", "g_w_lghtsbr02"]
            .into_iter()
            .find_map(|name| catalog.get(name).filter(|facts| !facts.plot))
            .or_else(|| catalog.iter().find(|facts| is_basic_saber(facts)))
            .map(|facts| facts.template.clone());
        if let Some(tpl) = tpl {
            for _ in 0..copies {
                state.make_item(catalog, &tpl, PARTY, 1, None);
            }
        }
    }
    if robe {
        let tpl = ["g_a_jedirobe01", "a_robe_01", "g_a_jedirobe02", "a_robe_02"]
            .into_iter()
            .find_map(|name| catalog.get(name).filter(|facts| !facts.plot))
            .or_else(|| catalog.iter().find(|facts| is_basic_robe(facts)))
            .map(|facts| facts.template.clone());
        if let Some(tpl) = tpl {
            for _ in 0..copies {
                state.make_item(catalog, &tpl, PARTY, 1, None);
            }
        }
    }
}
