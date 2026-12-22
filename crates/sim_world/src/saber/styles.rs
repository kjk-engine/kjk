//! Lightsaber styles that mods declare (`styles/*.toml`, `docs/MODS.md`).

use sim_core::hooks::{HookKey, MoveActor, MoveMod};

use crate::combat::sheet::Rows;
use crate::skeleton::{StanceRow, StanceSets};

use super::Style;

/// The characters who take a mod style.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Who {
    pub player: bool,
    pub templates: Vec<String>,
    pub tags: Vec<String>,
}

/// One mod style.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModStyle {
    pub id: String,
    pub base: Style,
    pub skeleton: String,
    pub moves: MoveMod,
    pub who: Who,
    pub key: HookKey,
    pub unlock_feat_rows: Vec<u16>,
    pub display_name: Option<String>,
    pub hud_color: Option<[u8; 3]>,
}

/// Maximum number of feat-gated style unlock entries tracked in a `Kit`'s
/// 64-bit `unlock_mask` bitset.
pub const MAX_STYLE_UNLOCKS: usize = 64;

/// Resolved feat-gated style unlock entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyleUnlock {
    pub style: Style,
    pub feat_rows: Vec<u16>,
    pub moves: MoveMod,
    pub key: HookKey,
    pub display_name: Option<String>,
    pub hud_color: Option<[u8; 3]>,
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

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[inline]
    pub fn entries(&self) -> &[StyleUnlock] {
        &self.entries
    }

    #[inline]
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

    #[inline]
    pub fn unlock_mask_for(&self, feats: &Rows<8>) -> u64 {
        let mut mask = 0u64;
        for (idx, entry) in self.entries.iter().take(MAX_STYLE_UNLOCKS).enumerate() {
            if entry.feat_rows.iter().any(|&row| feats.has(row)) {
                mask |= 1u64 << idx;
            }
        }
        mask
    }

    pub fn hud_meta(&self, style: Style) -> Option<(Option<&str>, Option<[f32; 3]>)> {
        self.hud_meta_for(style, u64::MAX)
    }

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

    #[inline]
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
    pub const fn new() -> ModStyles {
        ModStyles { styles: Vec::new() }
    }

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

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.styles.is_empty()
    }

    #[inline]
    pub fn styles(&self) -> &[ModStyle] {
        &self.styles
    }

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
    pub unlock_bit: Option<u8>,
}

impl Bound {
    #[inline]
    pub fn eval(&self, actor: &MoveActor, out: &mut MoveMod) {
        self.eval_with_unlock_mask(actor, u64::MAX, out);
    }

    #[inline]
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
