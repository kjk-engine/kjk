//! Lightsaber styles that mods declare (`styles/*.toml`, `docs/MODS.md`).
//!
//! A mod style is a named variant of one of the five base styles. It has a
//! stance set of its own and three multipliers: the damage of a blow, the
//! time a swing takes and the block points a block spends. A character uses
//! it while it stands in the style's stance set and fights in the base
//! style. The snapshot already stores the stance set a character stands in,
//! so a mod style changes no snapshot byte.
//!
//! The level's script library holds the table (`ModStyles`), and its digest
//! covers it. When a level is given its library, each style receives a
//! stance set of its own (`ModStyles::bind`), and the table is bound to
//! those sets' numbers (`Bound`). The lightsaber move hooks then run the
//! bound styles as their own entries (`hooks::MoveSite`), in the same order
//! as hooks that code registers.

use crate::hooks::{HookKey, MoveActor, MoveMod};
use crate::skeleton::{StanceRow, StanceSets};

use super::Style;

/// The characters who take a mod style, as a row of `data/duel_stances.toml`
/// names them: by template, by tag, or a player's own character.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Who {
    pub player: bool,
    pub templates: Vec<String>,
    pub tags: Vec<String>,
}

/// One mod style. `skeleton` names the stance set it copies. `key` is its
/// place in the order of the lightsaber move hooks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModStyle {
    pub id: String,
    pub base: Style,
    pub skeleton: String,
    pub moves: MoveMod,
    pub who: Who,
    pub key: HookKey,
}

impl ModStyle {
    /// The name of the style's own stance set: its skeleton's set, a `+`,
    /// and its ID. A name with a `+` is never offered as a pick.
    pub fn set_name(&self) -> String {
        format!("{}+{}", self.skeleton, self.id)
    }
}

/// The mod styles of a level, in the order of their keys.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ModStyles {
    styles: Vec<ModStyle>,
}

impl ModStyles {
    /// An empty table.
    pub const fn new() -> ModStyles {
        ModStyles { styles: Vec::new() }
    }

    /// The table of `styles`, in the order of their keys. Of two styles with
    /// the same ID, the one with the later key is kept.
    pub fn of(styles: impl IntoIterator<Item = ModStyle>) -> ModStyles {
        let mut styles: Vec<ModStyle> = styles.into_iter().collect();
        styles.sort_by_key(|style| style.key);
        let mut kept: Vec<ModStyle> = Vec::with_capacity(styles.len());
        for style in styles.into_iter().rev() {
            if !kept.iter().any(|seen| seen.id == style.id) {
                kept.push(style);
            }
        }
        kept.reverse();
        ModStyles { styles: kept }
    }

    pub fn is_empty(&self) -> bool {
        self.styles.is_empty()
    }

    /// The styles, in the order of their keys.
    pub fn styles(&self) -> &[ModStyle] {
        &self.styles
    }

    /// Feeds the table into `hasher`: every style's ID, base style,
    /// skeleton, multipliers, rows and key, in order.
    pub fn digest(&self, hasher: &mut blake3::Hasher) {
        let text = |hasher: &mut blake3::Hasher, text: &str| {
            hasher.update(&(text.len() as u32).to_le_bytes());
            hasher.update(text.as_bytes());
        };
        hasher.update(b"styles");
        hasher.update(&(self.styles.len() as u32).to_le_bytes());
        for style in &self.styles {
            text(hasher, &style.id);
            text(hasher, &style.skeleton);
            hasher.update(&[style.base as u8, u8::from(style.who.player)]);
            for permille in [
                style.moves.damage_permille,
                style.moves.swing_time_permille,
                style.moves.block_cost_permille,
            ] {
                hasher.update(&permille.to_le_bytes());
            }
            for names in [&style.who.templates, &style.who.tags] {
                hasher.update(&(names.len() as u32).to_le_bytes());
                for name in names {
                    text(hasher, name);
                }
            }
            hasher.update(&style.key.priority.to_le_bytes());
            hasher.update(&style.key.mod_index.to_le_bytes());
            hasher.update(&style.key.entry.to_le_bytes());
        }
    }

    /// `sets` with a stance set for each style whose skeleton's set it has,
    /// and the styles bound to the numbers of their sets. Each style's set
    /// is a copy of its skeleton's set under the style's own name
    /// (`ModStyle::set_name`), added after the other sets, so no other set's
    /// number changes. Each style's row comes before the table's own rows, a
    /// later style's row first, so a character that a style names takes the
    /// style's set. A style whose skeleton names no set of `sets`, or that
    /// finds no room for its set, is left unbound. A style whose set `sets`
    /// already has is bound to that set, and neither its set nor its row is
    /// added again, so binding the result a second time changes nothing.
    pub fn bind(&self, sets: &StanceSets) -> (StanceSets, Vec<Bound>) {
        let mut added = Vec::new();
        let mut rows = Vec::new();
        let mut bound = Vec::new();
        for style in &self.styles {
            let name = style.set_name();
            let set = match sets.number_of(&name) {
                Some(set) => set,
                None => {
                    let Some(copy) = sets.copy_of(&style.skeleton, name) else {
                        continue;
                    };
                    let Ok(set) = u8::try_from(sets.len() + added.len() + 1) else {
                        continue;
                    };
                    added.push(copy);
                    rows.push(StanceRow {
                        templates: style.who.templates.clone(),
                        tags: style.who.tags.clone(),
                        player: style.who.player,
                        set,
                    });
                    set
                }
            };
            bound.push(Bound {
                key: style.key,
                set,
                style: style.base as u8,
                moves: style.moves.bounded(),
            });
        }
        rows.reverse();
        (sets.with_more(added, rows), bound)
    }
}

/// A mod style bound to the number of its stance set in one level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bound {
    pub key: HookKey,
    pub set: u8,
    pub style: u8,
    pub moves: MoveMod,
}

impl Bound {
    /// Scales `out` by the style's multipliers when `actor` stands in the
    /// style's set and fights in its base style.
    pub fn eval(&self, actor: &MoveActor, out: &mut MoveMod) {
        if actor.stance_set == self.set && actor.style == self.style {
            out.scale_by(self.moves);
        }
    }
}
