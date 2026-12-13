//! The flags scripts set on a creature (`saves::story::Flag`), as a saved
//! creature and its template have them. A saved creature of either game
//! keeps each flag in a field of the flag's name. A template has the field
//! only for the flags that kjk reads from a template.

use fmt_odyssey::gff::GffStruct;
use saves::story::{CreatureFlags, Flag, StoryFlags};

/// The flags creature template `utc` places a creature with, read the way
/// kjk reads them from a template. A field the template lacks is 0.
pub(crate) fn placed(utc: &GffStruct) -> CreatureFlags {
    CreatureFlags::placed(|flag| utc.int(flag.field()).is_some_and(|value| value != 0))
}

/// The flags of saved creature `raw` that differ from `placed`, the flags
/// its template places it with. A flag that the saved creature has no
/// field for is its template's: K1 saves have no TSL flag.
pub(crate) fn changed(raw: &GffStruct, placed: CreatureFlags) -> StoryFlags {
    let mut saved = placed;
    for flag in Flag::ALL {
        if let Some(value) = raw.int(flag.field()) {
            saved.set(flag, value != 0);
        }
    }
    StoryFlags::between(placed, saved)
}

/// What flag `flag` says of a creature, as the import's report names it.
pub(crate) fn said(flag: Flag) -> &'static str {
    match flag {
        Flag::MinOneHp => "whether the creature can drop below 1 hit point",
        Flag::Plot => "whether the creature takes damage",
        Flag::Destroyable => "whether the creature's body is taken away after it dies",
        Flag::Commandable => "whether the creature takes new actions",
        Flag::Listening => "whether the creature listens to what others say",
        Flag::NotReorienting => "whether the creature turns to face whoever talks to it",
        Flag::AlwaysUpdate => "whether a conversation finds the creature from far away",
        Flag::WillNotRender => "whether the creature is drawn",
    }
}

/// The flags of creatures in modules the party has left that kjk cannot
/// keep, for the report: how many creatures had any, and which flags, by
/// their place in `Flag::ALL`.
#[derive(Debug, Default)]
pub(crate) struct Unkept {
    pub creatures: usize,
    seen: [bool; Flag::ALL.len()],
}

impl Unkept {
    /// Adds a creature of a module left whose flags `flags` differ from its
    /// template's and are lost. A creature whose only lost flag is
    /// `Listening` is not counted, because neither game saves what a
    /// creature listens for, so the flag alone changes nothing a player
    /// sees after a load.
    pub fn add(&mut self, flags: &StoryFlags) {
        let lost: Vec<Flag> = flags
            .kept()
            .map(|(flag, _)| flag)
            .filter(|&flag| flag != Flag::Listening)
            .collect();
        self.creatures += usize::from(!lost.is_empty());
        for flag in lost {
            self.seen[flag as usize] = true;
        }
    }

    /// Adds what `other` counted.
    pub fn merge(&mut self, other: &Unkept) {
        self.creatures += other.creatures;
        for (mine, theirs) in self.seen.iter_mut().zip(other.seen) {
            *mine |= theirs;
        }
    }

    /// What the lost flags say of a creature, in the order of `Flag::ALL`.
    pub fn said(&self) -> Vec<String> {
        let seen = Flag::ALL
            .into_iter()
            .filter(|&flag| self.seen[flag as usize]);
        seen.map(|flag| said(flag).to_string()).collect()
    }
}
