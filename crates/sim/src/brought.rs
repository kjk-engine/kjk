//! A player's character with what belongs to it, as a save has it. It can go into the world of
//! a friend whose project allows it (`[session.newcomers]`, `Action::BringCharacter`).
//!
//! The character brings its looks, its sheet, its levels and its experience. Its items and its
//! credits come along as far as the project says. Its reputation, its ship and what mods
//! remember of it stay in the world that it comes from, because they are about people and
//! places of that world.
//!
//! The host trusts the save of a guest. It only makes sure that the character fits the game,
//! and that nothing of the story comes along.

use std::collections::BTreeMap;

use sim_core::campaign::Newcomers;

use crate::combat::Sheet;
use crate::combat::sheet::flags;
use crate::input::Seat;
use crate::inventory::{Catalog, Item, ItemFacts, slots};
use crate::levels::Career;
use crate::persona::Persona;
use crate::save::Save;
use crate::script::{Library, State};
use crate::wire::{DecodeError, Reader, Writer};

/// The most items that a character brings.
const MOST_ITEMS: u32 = 1_000;
/// The most classes of a character.
const MOST_CLASSES: u8 = 3;

/// A player's character with what belongs to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Brought {
    pub persona: Persona,
    /// With the effects of what it wears.
    pub sheet: Sheet,
    pub career: Career,
    /// The skill points that it has left.
    pub unspent: u8,
    pub xp: i32,
    pub credits: i32,
    /// What it wears and carries.
    pub items: Vec<Item>,
    /// What the items are, by template. The host does not have to know them.
    pub known: BTreeMap<String, ItemFacts>,
}

impl Brought {
    /// The character of the player `seat` in `save`. `facts` says what an item is by its
    /// template. An item that it does not know stays behind.
    pub fn of(
        save: &Save,
        seat: Seat,
        facts: impl Fn(&str) -> Option<ItemFacts>,
    ) -> Option<Brought> {
        let (snapshot, state) = (&save.snapshot, &save.script);
        let own = snapshot.own(seat)?;
        let who = own.id.0;
        let pack = state.pack_of(who);
        let is_its = |item: &&Item| {
            let worn = item.holder == who && item.slot.is_some();
            worn || (item.holder == pack && item.slot.is_none())
        };
        let mut known = BTreeMap::new();
        let mut knows = |template: &str| {
            if !known.contains_key(template) {
                let its = state.known.get(template).cloned();
                let Some(its) = its.or_else(|| facts(template)) else {
                    return false;
                };
                known.insert(template.to_string(), its);
            }
            true
        };
        let mut items: Vec<Item> = Vec::new();
        for (_, item) in state.items.iter().filter(|(_, item)| is_its(item)) {
            // What belongs to a story stays behind.
            if item.plot {
                continue;
            }
            let parts = item.fitted.iter().filter(|part| !part.is_empty());
            if parts
                .chain([&item.template])
                .all(|template| knows(template))
            {
                items.push(item.clone());
            }
        }
        Some(Brought {
            persona: crate::persona::of(&snapshot.personas, seat)?.clone(),
            sheet: own.sheet?,
            career: state.careers.get(&who).cloned().unwrap_or_else(Career::new),
            unspent: state.unspent.get(&who).copied().unwrap_or(0),
            xp: state.xp(state.learner(who)),
            credits: state.gold_of(state.payer(who)),
            items,
            known,
        })
    }

    /// Whether the character is one of KOTOR 2. It fits no other game.
    pub fn is_tsl(&self) -> bool {
        self.sheet.flags & flags::TSL != 0
    }

    /// Whether the character can play in a game with the scripts and tables of `library`. It has to
    /// come from the same game (`is_tsl`), and its classes have to exist there.
    pub fn fits(&self, library: &Library, is_tsl: bool) -> bool {
        let classes = library.classes();
        let levels: u32 = (self.career.iter())
            .map(|(_, levels)| u32::from(*levels))
            .sum();
        let exists =
            |(class, levels): &(u8, u8)| *levels > 0 && usize::from(*class) < classes.classes.len();
        self.is_tsl() == is_tsl
            && levels > 0
            && levels <= u32::from(classes.cap())
            && self.career.iter().all(exists)
    }

    /// The character's sheet without what it wears.
    fn bare(&self) -> Sheet {
        let worn = self.items.iter().filter_map(|item| {
            let facts = self.known.get(&item.template)?;
            let catalog = Catalog::default();
            let facts = facts.fitted(item.upgrades, &item.fitted, &catalog, &self.known);
            Some((item.slot?, facts))
        });
        let worn: Vec<(u8, ItemFacts)> = worn.collect();
        let by_ref: Vec<(u8, &ItemFacts)> =
            worn.iter().map(|(slot, facts)| (*slot, facts)).collect();
        crate::inventory::rewear(self.sheet, &by_ref, &[])
    }

    /// Makes the character `who`, which has the sheet `now` and has just come into the world of
    /// `state`, into this one. The answer is its sheet with what it wears.
    pub(crate) fn put(
        &self,
        catalog: &Catalog,
        state: &mut State,
        rule: Newcomers,
        who: u32,
        now: &Sheet,
    ) -> Sheet {
        // Whoever made it cannot make it a character that nothing can hurt.
        let own = self.sheet.flags & !(flags::IMMORTAL | flags::MIGHTY);
        let bare = Sheet {
            faction: now.faction,
            flags: now.flags | own | flags::PLAYER_CHARACTER,
            ..self.bare()
        };
        if rule.items {
            self.unpack(catalog, state, who);
        }
        let credits = u32::try_from(self.credits).unwrap_or(0);
        let credits = credits.min(rule.most_credits);
        let purse = state.payer(who);
        state.add_gold(purse, i32::try_from(credits).unwrap_or(i32::MAX));
        state.careers.insert(who, self.career.clone());
        if self.unspent > 0 {
            state.unspent.insert(who, self.unspent);
        }
        // Without experience of its own it has that of the party.
        if state.learner(who) == who {
            state.set_xp(who, self.xp);
        }
        state.dressed(catalog, who, bare)
    }

    /// Gives the character `who` the items. What belongs to a story stays behind.
    fn unpack(&self, catalog: &Catalog, state: &mut State, who: u32) {
        let pack = state.pack_of(who);
        for item in &self.items {
            let Some(facts) = self.known.get(&item.template) else {
                continue;
            };
            if item.plot || facts.plot {
                continue;
            }
            for template in item.fitted.iter().chain([&item.template]) {
                if state.item_facts(catalog, template).is_none()
                    && let Some(facts) = self.known.get(template)
                {
                    state.known.insert(template.clone(), facts.clone());
                }
            }
            let Some(id) = state.take_item_id() else {
                return;
            };
            let holder = if item.slot.is_some() { who } else { pack };
            let item = Item {
                holder,
                infinite: false,
                stack: item.stack.max(1),
                ..item.clone()
            };
            state.items.insert(id, item);
        }
    }

    pub(crate) fn encode(&self, out: &mut Writer) {
        self.persona.encode(out);
        crate::snapshot::encode_sheet(&self.sheet, out);
        out.u8(self.career.len() as u8);
        for (class, levels) in &self.career {
            out.u8(*class);
            out.u8(*levels);
        }
        out.u8(self.unspent);
        out.u32(self.xp as u32);
        out.u32(self.credits as u32);
        out.u32(self.items.len() as u32);
        for item in &self.items {
            item.encode(out);
        }
        out.u32(self.known.len() as u32);
        for facts in self.known.values() {
            crate::pack::encode_item(facts, out);
        }
    }

    pub(crate) fn decode(input: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let persona = Persona::decode(input)?;
        let sheet = crate::snapshot::decode_sheet(input)?;
        let at = input.at();
        let classes = input.u8()?;
        if classes > MOST_CLASSES {
            return Err(input.invalid("classes of a character", at));
        }
        let career = (0..classes)
            .map(|_| Ok((input.u8()?, input.u8()?)))
            .collect::<Result<_, DecodeError>>()?;
        let unspent = input.u8()?;
        let (xp, credits) = (input.u32()? as i32, input.u32()? as i32);
        let at = input.at();
        let count = input.u32()?;
        if count > MOST_ITEMS {
            return Err(input.invalid("items of a character", at));
        }
        let mut items = Vec::new();
        for _ in 0..count {
            let at = input.at();
            let item = Item::decode(input)?;
            let is_worn_twice = |own: &Item| item.slot.is_some() && own.slot == item.slot;
            if item.slot.is_some_and(|slot| slot >= slots::COUNT) || items.iter().any(is_worn_twice)
            {
                return Err(input.invalid("slot of an item", at));
            }
            items.push(item);
        }
        let mut known = BTreeMap::new();
        for _ in 0..input.u32()? {
            let facts = crate::pack::decode_item(input)?;
            known.insert(facts.template.clone(), facts);
        }
        Ok(Self {
            persona,
            sheet,
            career,
            unspent,
            xp: xp.max(0),
            credits: credits.max(0),
            items,
            known,
        })
    }
}
