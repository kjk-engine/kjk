//! The flags of a creature that scripts change and both games keep in a
//! saved creature. A story keeps each flag only where it differs from how
//! the creature's template places it, so a story written before the flags
//! were kept reads every flag as its template's.
//!
//! The Min1HP and Plot flags live in the creature's sheet, and WillNotRender
//! in its fighter. A creature still to be made in a module the party has
//! left (`sim::Stashed::awaited`) has neither, so it cannot keep those
//! three. The scripts' state keeps the other flags under the creature's id,
//! which such a creature already has.

use serde::{Deserialize, Serialize};
use sim::combat::fighter::Fighter;
use sim::combat::sheet::{Sheet, flags};
use sim::module::ObjectData;
use sim::script::State;

/// A flag of a creature that scripts change. Each is a byte of the same
/// name in a saved creature of either game, 1 when the flag is set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flag {
    /// `Min1HP`, set by `SetMinOneHP`: damage stops at 1 hit point.
    MinOneHp,
    /// `Plot`, set by `SetPlotFlag`: the creature takes no damage.
    Plot,
    /// `IsDestroyable`, set by the first argument of `SetIsDestroyable`:
    /// the creature's body is taken away a while after it dies.
    Destroyable,
    /// `Commandable`, set by `SetCommandable`: the creature takes actions.
    Commandable,
    /// `Listening`, set by `SetListening`: the creature hears what others
    /// say that fits its listen patterns. Neither game saves the patterns,
    /// so a creature that listens after a load hears nothing until a script
    /// sets them again.
    Listening,
    /// `NotReorienting`: the creature does not turn to face whom it talks
    /// with. Its template sets it, and TSL's `SetOrientOnClick` changes it.
    NotReorienting,
    /// TSL's `ForceAlwaysUpdat`, set by `SetForceAlwaysUpdate`: a
    /// conversation finds the creature however far away it stands.
    AlwaysUpdate,
    /// TSL's `WillNotRender`, set by `EnableRendering`: the creature is not
    /// drawn and nobody targets it.
    WillNotRender,
}

impl Flag {
    pub const ALL: [Flag; 8] = [
        Flag::MinOneHp,
        Flag::Plot,
        Flag::Destroyable,
        Flag::Commandable,
        Flag::Listening,
        Flag::NotReorienting,
        Flag::AlwaysUpdate,
        Flag::WillNotRender,
    ];

    /// The field of a saved creature that keeps the flag. A template has
    /// the field only for a flag `from_template` names.
    pub fn field(self) -> &'static str {
        match self {
            Flag::MinOneHp => "Min1HP",
            Flag::Plot => "Plot",
            Flag::Destroyable => "IsDestroyable",
            Flag::Commandable => "Commandable",
            Flag::Listening => "Listening",
            Flag::NotReorienting => "NotReorienting",
            Flag::AlwaysUpdate => "ForceAlwaysUpdat",
            Flag::WillNotRender => "WillNotRender",
        }
    }

    /// Whether kjk reads the flag from a creature's template. Every other
    /// flag starts the same on every creature: destroyable, commandable,
    /// not listening and not always updated.
    pub fn from_template(self) -> bool {
        matches!(
            self,
            Flag::MinOneHp | Flag::Plot | Flag::NotReorienting | Flag::WillNotRender
        )
    }

    /// Whether the creature's sheet or fighter keeps the flag, which a
    /// creature still to be made in a module left does not have.
    pub fn on_body(self) -> bool {
        self.on_sheet() || self == Flag::WillNotRender
    }

    /// Whether the creature's sheet keeps the flag, as the party table
    /// keeps it for a companion away from the party.
    pub fn on_sheet(self) -> bool {
        self.sheet_bit().is_some()
    }

    /// The flag's value on a creature that no template and no script has
    /// set it on.
    fn unset(self) -> bool {
        matches!(self, Flag::Destroyable | Flag::Commandable)
    }

    /// The sheet's bit that keeps the flag, for the flags a sheet keeps.
    fn sheet_bit(self) -> Option<u16> {
        match self {
            Flag::MinOneHp => Some(flags::MIN_ONE_HP),
            Flag::Plot => Some(flags::PLOT),
            _ => None,
        }
    }
}

/// Every flag of one creature, in the order of `Flag::ALL`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CreatureFlags([bool; Flag::ALL.len()]);

impl Default for CreatureFlags {
    /// The flags of a creature that no template and no script has set any
    /// flag on, as a player's character starts.
    fn default() -> Self {
        CreatureFlags(Flag::ALL.map(Flag::unset))
    }
}

impl CreatureFlags {
    pub fn get(&self, flag: Flag) -> bool {
        self.0[flag as usize]
    }

    pub fn set(&mut self, flag: Flag, on: bool) {
        self.0[flag as usize] = on;
    }

    /// The flags a template places a creature with, from `template`, which
    /// says whether each flag that `Flag::from_template` names is set.
    pub fn placed(template: impl Fn(Flag) -> bool) -> CreatureFlags {
        let mut out = CreatureFlags::default();
        for flag in Flag::ALL.into_iter().filter(|flag| flag.from_template()) {
            out.set(flag, template(flag));
        }
        out
    }

    /// The flags creature template `facts` places a creature with, as kjk
    /// reads them.
    pub fn of_template(facts: &ObjectData) -> CreatureFlags {
        let bits = facts.sheet.map_or(0, |sheet| sheet.flags);
        CreatureFlags::placed(|flag| match flag {
            Flag::NotReorienting => facts.not_reorienting,
            Flag::WillNotRender => facts.will_not_render,
            _ => flag.sheet_bit().is_some_and(|bit| bits & bit != 0),
        })
    }

    /// The flags of creature `id`, with `sheet` and `fighter` where it has
    /// them, as the scripts' `state` keeps them. A flag that no sheet or
    /// fighter keeps is as `placed` has it, and so is `NotReorienting`
    /// until a script changed it.
    pub(crate) fn of(
        id: u32,
        sheet: Option<&Sheet>,
        fighter: Option<&Fighter>,
        state: &State,
        placed: CreatureFlags,
    ) -> CreatureFlags {
        let mut out = placed;
        for flag in Flag::ALL {
            let on = match flag {
                Flag::MinOneHp | Flag::Plot => match (sheet, flag.sheet_bit()) {
                    (Some(sheet), Some(bit)) => sheet.flags & bit != 0,
                    _ => continue,
                },
                Flag::WillNotRender => match fighter {
                    Some(fighter) => fighter.hidden,
                    None => continue,
                },
                Flag::Destroyable => !state.kept.contains(&id),
                Flag::Commandable => !state.uncommandable.contains(&id),
                Flag::Listening => state.listening.contains(&id),
                Flag::NotReorienting => !state.turns_on_click(id, placed.get(Flag::NotReorienting)),
                Flag::AlwaysUpdate => state.always_update.contains(&id),
            };
            out.set(flag, on);
        }
        out
    }
}

/// A creature's flags as a story keeps them: each one that differs from
/// how its template places it. None means the template's value. See
/// `Flag` for what each one does.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StoryFlags {
    pub min_one_hp: Option<bool>,
    pub plot: Option<bool>,
    pub destroyable: Option<bool>,
    pub commandable: Option<bool>,
    pub listening: Option<bool>,
    pub not_reorienting: Option<bool>,
    pub always_update: Option<bool>,
    pub will_not_render: Option<bool>,
}

impl StoryFlags {
    fn slot(&mut self, flag: Flag) -> &mut Option<bool> {
        match flag {
            Flag::MinOneHp => &mut self.min_one_hp,
            Flag::Plot => &mut self.plot,
            Flag::Destroyable => &mut self.destroyable,
            Flag::Commandable => &mut self.commandable,
            Flag::Listening => &mut self.listening,
            Flag::NotReorienting => &mut self.not_reorienting,
            Flag::AlwaysUpdate => &mut self.always_update,
            Flag::WillNotRender => &mut self.will_not_render,
        }
    }

    pub fn get(&self, flag: Flag) -> Option<bool> {
        let mut copy = *self;
        *copy.slot(flag)
    }

    pub fn set(&mut self, flag: Flag, kept: Option<bool>) {
        *self.slot(flag) = kept;
    }

    /// Whether the story keeps no flag.
    pub fn is_empty(&self) -> bool {
        Flag::ALL.iter().all(|&flag| self.get(flag).is_none())
    }

    /// The flags kept, each with its value.
    pub fn kept(&self) -> impl Iterator<Item = (Flag, bool)> + '_ {
        Flag::ALL
            .into_iter()
            .filter_map(|flag| Some((flag, self.get(flag)?)))
    }

    /// What a story keeps of a creature whose flags are `now`, of a
    /// template that places it with `placed`: each flag that differs.
    pub fn between(placed: CreatureFlags, now: CreatureFlags) -> StoryFlags {
        let mut out = StoryFlags::default();
        for flag in Flag::ALL {
            if now.get(flag) != placed.get(flag) {
                out.set(flag, Some(now.get(flag)));
            }
        }
        out
    }

    /// The story without the flags that `keep` refuses.
    pub fn only(mut self, keep: impl Fn(Flag) -> bool) -> StoryFlags {
        for flag in Flag::ALL {
            if !keep(flag) {
                self.set(flag, None);
            }
        }
        self
    }

    /// The kept Min1HP and Plot flags set on `sheet`.
    pub(crate) fn on_sheet(&self, sheet: &mut Sheet) {
        for (flag, on) in self.kept() {
            if let Some(bit) = flag.sheet_bit() {
                sheet.flags = if on {
                    sheet.flags | bit
                } else {
                    sheet.flags & !bit
                };
            }
        }
    }

    /// The kept WillNotRender set on `fighter`.
    pub(crate) fn on_fighter(&self, fighter: &mut Fighter) {
        if let Some(hidden) = self.will_not_render {
            fighter.hidden = hidden;
        }
    }

    /// The kept flags that the scripts' state keeps, set on creature `id`
    /// in `state`.
    pub(crate) fn on_state(&self, id: u32, state: &mut State) {
        let put = |set: &mut std::collections::BTreeSet<u32>, on: bool| {
            if on {
                set.insert(id);
            } else {
                set.remove(&id);
            }
        };
        for (flag, on) in self.kept() {
            match flag {
                Flag::Destroyable => put(&mut state.kept, !on),
                Flag::Commandable => put(&mut state.uncommandable, !on),
                Flag::Listening => put(&mut state.listening, on),
                Flag::AlwaysUpdate => put(&mut state.always_update, on),
                Flag::NotReorienting => {
                    state.orient_on_click.insert(id, !on);
                }
                Flag::MinOneHp | Flag::Plot | Flag::WillNotRender => {}
            }
        }
    }

    /// The fields of the kept flags (`Flag::field`), joined for a line of
    /// the restore.
    pub(crate) fn fields(&self) -> String {
        let fields: Vec<&str> = self.kept().map(|(flag, _)| flag.field()).collect();
        fields.join(", ")
    }
}
