//! What the crafts of a cell know of each other through their sensors.
//!
//! Each craft with sensors has a [`ContactList`]. Only the authority has these
//! lists. They are in its saves and checkpoints, and no client gets them. The rules
//! that fill the lists come from the crates above (`vehicle_api::SensorRules`).

use std::sync::Arc;

use bevy_ecs::prelude::Resource;
use sim_core::SimId;
use sim_core::wire::{ByteReader, DecodeError, Writer};

use crate::craft::MAX_CRAFTS;
use crate::shared_sections::SharedSections;

/// How many other crafts one craft keeps track of. When there are more, the
/// nearest ones count.
pub const MAX_CONTACTS: usize = 64;

/// How much a craft knows of another one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum ContactLevel {
    /// Something is there.
    #[default]
    Detected,
    /// It is known what kind of craft it is, and on which side.
    Identified,
    /// The sensors have looked at it for long enough to know its cargo.
    Scanned,
}

/// Another craft that the sensors of a craft have found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SensorContact {
    pub craft: SimId,
    pub level: ContactLevel,
    /// When the craft got to this level.
    pub since_ms: u64,
    /// When the sensors saw it for the last time.
    pub seen_ms: u64,
    /// For how long it has been scanned.
    pub scan_ms: u32,
}

/// The contacts of one craft, by rising number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactList {
    pub craft: SimId,
    contacts: Vec<SensorContact>,
}

impl ContactList {
    /// The list of `craft`. Each other craft can be in `contacts` once.
    pub fn new(craft: SimId, mut contacts: Vec<SensorContact>) -> Self {
        contacts.sort_unstable_by_key(|contact| contact.craft);
        contacts.dedup_by_key(|contact| contact.craft);
        contacts.truncate(MAX_CONTACTS);
        Self { craft, contacts }
    }

    pub fn contacts(&self) -> &[SensorContact] {
        &self.contacts
    }

    pub fn of(&self, other: SimId) -> Option<&SensorContact> {
        let at = (self.contacts).binary_search_by_key(&other, |contact| contact.craft);
        Some(&self.contacts[at.ok()?])
    }

    fn encode(&self, out: &mut Writer) {
        out.u32(self.craft.0);
        out.u8(self.contacts.len().min(MAX_CONTACTS) as u8);
        for contact in self.contacts.iter().take(MAX_CONTACTS) {
            out.u32(contact.craft.0);
            out.u8(contact.level as u8);
            out.u64(contact.since_ms);
            out.u64(contact.seen_ms);
            out.u32(contact.scan_ms);
        }
    }

    fn decode(input: &mut ByteReader<'_>) -> Result<Self, DecodeError> {
        let craft = SimId(input.u32()?);
        let at = input.at();
        let count = usize::from(input.u8()?);
        if count > MAX_CONTACTS {
            return Err(input.invalid("number of contacts", at));
        }
        let mut contacts: Vec<SensorContact> = Vec::with_capacity(count);
        for _ in 0..count {
            let at = input.at();
            let other = SimId(input.u32()?);
            if contacts.last().is_some_and(|last| last.craft >= other) {
                return Err(input.invalid("order of contacts", at));
            }
            let level = match input.u8()? {
                0 => ContactLevel::Detected,
                1 => ContactLevel::Identified,
                2 => ContactLevel::Scanned,
                _ => return Err(input.invalid("level of a contact", at)),
            };
            contacts.push(SensorContact {
                craft: other,
                level,
                since_ms: input.u64()?,
                seen_ms: input.u64()?,
                scan_ms: input.u32()?,
            });
        }
        Ok(Self { craft, contacts })
    }
}

/// The lists of all crafts of a cell that have a contact, by rising number.
#[derive(Debug, Clone, PartialEq, Default, Resource)]
pub struct Contacts(SharedSections<ContactList>);

impl Contacts {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn lists(&self) -> &[ContactList] {
        &self.0
    }

    /// The contacts of `craft`, by rising number.
    pub fn of(&self, craft: SimId) -> &[SensorContact] {
        match self.0.binary_search_by_key(&craft, |list| list.craft) {
            Ok(at) => self.0[at].contacts(),
            Err(_) => &[],
        }
    }

    /// What `craft` knows of `other`.
    pub fn between(&self, craft: SimId, other: SimId) -> Option<&SensorContact> {
        let at = self.0.binary_search_by_key(&craft, |list| list.craft);
        self.0[at.ok()?].of(other)
    }

    /// Gives a craft a new list in the place of the one it had.
    pub fn put(&mut self, list: ContactList) {
        let at = self.0.binary_search_by_key(&list.craft, |own| own.craft);
        match at {
            Ok(at) if self.0[at] == list => {}
            Ok(at) if list.contacts.is_empty() => drop(self.0.as_mut_vec().remove(at)),
            Ok(at) => self.0.as_mut_vec()[at] = list,
            Err(_) if list.contacts.is_empty() => {}
            Err(at) => self.0.as_mut_vec().insert(at, list),
        }
    }

    /// Takes the list of a craft that leaves the cell.
    pub fn take(&mut self, craft: SimId) -> Option<ContactList> {
        let at = self.0.binary_search_by_key(&craft, |list| list.craft);
        let at = at.ok()?;
        Some(self.0.as_mut_vec().remove(at))
    }

    /// Forgets the lists of the crafts that `is_there` does not know.
    pub fn keep(&mut self, is_there: impl Fn(SimId) -> bool) {
        if !self.0.iter().all(|list| is_there(list.craft)) {
            self.0.retain(|list| is_there(list.craft));
        }
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// The lists as bytes. They are kept until a list changes.
    pub fn bytes(&self) -> Arc<[u8]> {
        self.0.encoded_or_init(|lists| {
            let mut out = Writer::default();
            let lists = &lists[..lists.len().min(MAX_CRAFTS)];
            out.u16(lists.len() as u16);
            for list in lists {
                list.encode(&mut out);
            }
            out.0.into()
        })
    }

    pub fn decode(input: &mut ByteReader<'_>) -> Result<Self, DecodeError> {
        let at = input.at();
        let count = usize::from(input.u16()?);
        if count > MAX_CRAFTS {
            return Err(input.invalid("number of contact lists", at));
        }
        let mut lists: Vec<ContactList> = Vec::new();
        for _ in 0..count {
            let at = input.at();
            let list = ContactList::decode(input)?;
            if lists.last().is_some_and(|last| last.craft >= list.craft) {
                return Err(input.invalid("order of contact lists", at));
            }
            lists.push(list);
        }
        Ok(Self(SharedSections::from_vec(lists)))
    }
}
