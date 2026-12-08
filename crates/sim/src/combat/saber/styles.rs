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

use crate::combat::sheet::Rows;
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

/// One mod style. `skeleton` names the stance set it copies (may be empty
/// when `unlock_feat_rows` unlocks a style directly by feat). `key` is its
/// place in the order of the lightsaber move hooks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModStyle {
    pub id: String,
    pub base: Style,
    pub skeleton: String,
    pub moves: MoveMod,
    pub who: Who,
    pub key: HookKey,
    /// Resolved `feat.2da` row indices (rank 1..=3) that unlock this style
    /// as a standalone melee feat line (empty for Movie Duels variant styles).
    pub unlock_feat_rows: Vec<u16>,
    /// Optional HUD display name override.
    pub display_name: Option<String>,
    /// Optional HUD badge RGB color override (0..=255 per channel).
    pub hud_color: Option<[u8; 3]>,
}

/// Maximum number of feat-gated style unlock entries tracked in a `Kit`'s
/// 64-bit `unlock_mask` bitset (deterministic `HookKey` load order across host
/// and client).
pub const MAX_STYLE_UNLOCKS: usize = 64;

/// Resolved feat-gated style unlock entry stored on `Level` (built identically
/// on host and client) so `Kit::of_with_styles` and `MoveSite` check real
/// character feats without touching `StanceSet` numbers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyleUnlock {
    pub style: Style,
    pub feat_rows: Vec<u16>,
    pub moves: MoveMod,
    pub key: HookKey,
    pub display_name: Option<String>,
    pub hud_color: Option<[u8; 3]>,
    /// True when the declaring `[[style]]` also specifies a `skeleton` and is
    /// therefore evaluated via [`Bound`] (preventing double-application).
    pub has_skeleton: bool,
}

/// All feat-gated style unlocks active in one level.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StyleUnlocks {
    entries: Vec<StyleUnlock>,
}

impl StyleUnlocks {
    pub const fn new() -> StyleUnlocks {
        StyleUnlocks {
            entries: Vec::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn entries(&self) -> &[StyleUnlock] {
        &self.entries
    }

    /// Highest unlocked tier (`0..=3`) for `style` given a character's `feats` bitset.
    /// Zero when no mod unlocks `style` or the character lacks every unlock feat.
    pub fn tier_for(&self, style: Style, feats: &Rows<8>) -> u8 {
        let mut best = 0u8;
        for entry in &self.entries {
            if entry.style != style {
                continue;
            }
            let mut tier = 0u8;
            for (rank, &row) in entry.feat_rows.iter().enumerate() {
                if feats.has(row) {
                    tier = tier.max((rank + 1).min(3) as u8);
                }
            }
            best = best.max(tier);
        }
        best
    }

    /// Bitmask over `self.entries` (up to [`MAX_STYLE_UNLOCKS`] = 64): bit `i`
    /// is set iff `feats` contains at least one feat row from `entries[i]`.
    pub fn unlock_mask_for(&self, feats: &Rows<8>) -> u64 {
        let mut mask = 0u64;
        for (idx, entry) in self.entries.iter().take(MAX_STYLE_UNLOCKS).enumerate() {
            if entry.feat_rows.iter().any(|&row| feats.has(row)) {
                mask |= 1u64 << idx;
            }
        }
        mask
    }

    /// Optional HUD metadata (`display_name`, `hud_color`) declared by a mod for
    /// `style`, preferring entries actually unlocked in `unlock_mask`.
    pub fn hud_meta(&self, style: Style) -> Option<(Option<&str>, Option<[f32; 3]>)> {
        self.hud_meta_for(style, u64::MAX)
    }

    /// Optional HUD metadata (`display_name`, `hud_color`) for `style` among
    /// entries whose bit is set in `unlock_mask`.
    pub fn hud_meta_for(
        &self,
        style: Style,
        unlock_mask: u64,
    ) -> Option<(Option<&str>, Option<[f32; 3]>)> {
        self.entries
            .iter()
            .enumerate()
            .rev()
            .find(|(idx, e)| {
                *idx < MAX_STYLE_UNLOCKS
                    && (unlock_mask & (1u64 << idx)) != 0
                    && e.style == style
                    && (e.display_name.is_some() || e.hud_color.is_some())
            })
            .map(|(_, e)| {
                (
                    e.display_name.as_deref(),
                    e.hud_color.map(|[r, g, b]| {
                        [
                            f32::from(r) / 255.0,
                            f32::from(g) / 255.0,
                            f32::from(b) / 255.0,
                        ]
                    }),
                )
            })
    }

    /// Scales `out` by entry `index` when it has no bound skeleton (avoiding
    /// double-application with [`Bound`]), matches `style`, and its bit is set
    /// in `unlock_mask`.
    pub fn apply_entry(&self, index: usize, style: Style, unlock_mask: u64, out: &mut MoveMod) {
        if index >= MAX_STYLE_UNLOCKS || (unlock_mask & (1u64 << index)) == 0 {
            return;
        }
        if let Some(entry) = self.entries.get(index)
            && !entry.has_skeleton
            && entry.style == style
            && !entry.moves.is_plain()
        {
            out.scale_by(entry.moves);
        }
    }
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
            hasher.update(&(style.unlock_feat_rows.len() as u32).to_le_bytes());
            for &row in &style.unlock_feat_rows {
                hasher.update(&row.to_le_bytes());
            }
            if let Some(name) = &style.display_name {
                hasher.update(&[1]);
                text(hasher, name);
            } else {
                hasher.update(&[0]);
            }
            if let Some(rgb) = style.hud_color {
                hasher.update(&[1, rgb[0], rgb[1], rgb[2]]);
            } else {
                hasher.update(&[0]);
            }
        }
    }

    /// Collects all feat-gated style unlocks declared in this table (in
    /// deterministic `HookKey` order, capped at [`MAX_STYLE_UNLOCKS`]).
    pub fn unlocks(&self) -> StyleUnlocks {
        let entries = self
            .styles
            .iter()
            .filter(|style| !style.unlock_feat_rows.is_empty())
            .take(MAX_STYLE_UNLOCKS)
            .map(|style| StyleUnlock {
                style: style.base,
                feat_rows: style.unlock_feat_rows.clone(),
                moves: style.moves.bounded(),
                key: style.key,
                display_name: style.display_name.clone(),
                hud_color: style.hud_color,
                has_skeleton: !style.skeleton.is_empty(),
            })
            .collect();
        StyleUnlocks { entries }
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
        let mut unlock_slot = 0usize;
        for style in &self.styles {
            let unlock_bit = if !style.unlock_feat_rows.is_empty() {
                let bit = (unlock_slot < MAX_STYLE_UNLOCKS).then_some(unlock_slot as u8);
                unlock_slot += 1;
                bit
            } else {
                None
            };
            if style.skeleton.is_empty() {
                continue;
            }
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
                unlock_bit,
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
    /// When the declaring `[[style]]` also specifies `unlock_feats`, the bit
    /// index in `Kit::unlock_mask` that must be set for this style to apply.
    pub unlock_bit: Option<u8>,
}

impl Bound {
    /// Scales `out` by the style's multipliers when `actor` stands in the
    /// style's set and fights in its base style (assuming any feat gate is met).
    pub fn eval(&self, actor: &MoveActor, out: &mut MoveMod) {
        self.eval_with_unlock_mask(actor, u64::MAX, out);
    }

    /// Scales `out` by the style's multipliers when `actor` stands in the
    /// style's set, fights in its base style, and owns any required `unlock_feats`.
    pub fn eval_with_unlock_mask(&self, actor: &MoveActor, unlock_mask: u64, out: &mut MoveMod) {
        if let Some(bit) = self.unlock_bit
            && (unlock_mask & (1u64 << bit)) == 0
        {
            return;
        }
        if actor.stance_set == self.set && actor.style == self.style {
            out.scale_by(self.moves);
        }
    }
}
