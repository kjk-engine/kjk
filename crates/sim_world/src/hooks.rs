//! Lightsaber move hook site and read-only mod component row view shared
//! below `sim`.

use std::ops::Deref;
use std::sync::Arc;

use bevy_ecs::prelude::Resource;
use sim_core::SimId;
use sim_core::hooks::{
    CompRowRef, HookKey, HookList, ModInputRange, MoveActor, MoveMod, SaberMove,
};

use crate::saber::styles::{Bound, StyleUnlock, StyleUnlocks};
use crate::saber::{Kit, Move, Style};

/// Shared handle to a [`HookList<dyn SaberMove>`] that allows mutation during
/// setup before sharing across `sim` and extracted combat crates.
#[derive(Clone, Default)]
pub struct SharedSaberMoves(Arc<HookList<dyn SaberMove>>);

impl SharedSaberMoves {
    /// Creates an empty shared saber-move hook list.
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts a hook while this handle is uniquely owned during world setup.
    pub fn insert(&mut self, key: HookKey, hook: Box<dyn SaberMove>) -> Result<(), HookKey> {
        Arc::get_mut(&mut self.0)
            .expect("saber move hooks are only inserted before sharing")
            .insert(key, hook)
    }
}

impl Deref for SharedSaberMoves {
    type Target = HookList<dyn SaberMove>;

    #[inline]
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// Saber move hooks and input ranges shared with extracted combat stages.
#[derive(Resource, Default, Clone)]
pub struct SaberMoveHooks {
    pub hooks: SharedSaberMoves,
    pub input_ranges: Vec<ModInputRange>,
    /// Sorted unique mod indices registered in `hooks`, precomputed at install time.
    pub mod_indices: Vec<u32>,
}

#[derive(Clone, Copy)]
struct MoveComponentTable {
    mod_index: u32,
    comp_index: u16,
    row_start: usize,
    row_end: usize,
}

/// Cached `all_peers` mod component rows for saber-move hooks, populated only
/// when [`SaberMoveHooks::hooks`] is non-empty. Backing vectors keep their
/// capacity across ticks so refreshing the snapshot does not allocate in steady state.
/// Tables are grouped by mod index and each table's rows are sorted by entity id.
#[derive(Resource, Default)]
pub struct MoveComponents {
    tables: Vec<MoveComponentTable>,
    rows: Vec<(SimId, usize, usize)>,
    bytes: Vec<u8>,
}

impl MoveComponents {
    /// Clears all cached tables and rows without releasing backing capacity.
    #[inline]
    pub fn clear(&mut self) {
        self.tables.clear();
        self.rows.clear();
        self.bytes.clear();
    }

    /// Appends one `all_peers` component table for `(mod_index, comp_index)`.
    /// Rows are kept sorted by entity id so lookups binary-search each table.
    pub(crate) fn push_table<'a>(
        &mut self,
        mod_index: u32,
        comp_index: u16,
        rows: impl IntoIterator<Item = (SimId, &'a [u8])>,
    ) {
        let row_start = self.rows.len();
        for (entity, bytes) in rows {
            let start = self.bytes.len();
            self.bytes.extend_from_slice(bytes);
            let end = self.bytes.len();
            self.rows.push((entity, start, end));
        }
        let row_end = self.rows.len();
        if row_start == row_end {
            return;
        }
        let slice = &mut self.rows[row_start..row_end];
        if slice.windows(2).any(|w| w[0].0 > w[1].0) {
            slice.sort_by_key(|&(entity, _, _)| entity);
        }
        self.tables.push(MoveComponentTable {
            mod_index,
            comp_index,
            row_start,
            row_end,
        });
    }

    /// Groups pushed tables by `mod_index` while preserving per-mod descriptor order.
    pub(crate) fn finish(&mut self) {
        if self
            .tables
            .windows(2)
            .any(|w| w[0].mod_index > w[1].mod_index)
        {
            self.tables.sort_by_key(|table| table.mod_index);
        }
    }
}

impl ComponentRowReader for MoveComponents {
    fn collect_all_peers_rows<'a>(
        &'a self,
        mod_index: u32,
        entity: SimId,
        out: &mut Vec<CompRowRef<'a>>,
    ) {
        out.clear();
        let start = self
            .tables
            .partition_point(|table| table.mod_index < mod_index);
        for table in &self.tables[start..] {
            if table.mod_index != mod_index {
                break;
            }
            let slice = &self.rows[table.row_start..table.row_end];
            if let Ok(pos) = slice.binary_search_by_key(&entity, |&(id, _, _)| id) {
                let (row_entity, byte_start, byte_end) = slice[pos];
                out.push(CompRowRef {
                    entity: row_entity.0,
                    comp_index: table.comp_index,
                    bytes: &self.bytes[byte_start..byte_end],
                });
            }
        }
    }
}

/// Read-only access to `all_peers` mod component rows for one entity, used by
/// [`MoveSite`] without depending on `sim`'s `ModComponentTables`.
pub trait ComponentRowReader: Send + Sync {
    /// Appends all `all_peers` rows for `mod_index` and `entity` into `out`.
    fn collect_all_peers_rows<'a>(
        &'a self,
        mod_index: u32,
        entity: SimId,
        out: &mut Vec<CompRowRef<'a>>,
    );
}

/// Extracts the held input bits for `mod_index` from `extra`, shifted down to
/// bit 0 so a mod never sees another mod's inputs.
#[inline]
pub fn mod_inputs_for(ranges: &[ModInputRange], mod_index: u32, extra: u64) -> u64 {
    if extra == 0 || ranges.is_empty() {
        return 0;
    }
    ranges
        .iter()
        .find(|range| range.mod_index == mod_index)
        .map_or(0, |range| range.extract(extra))
}

static NO_MOVE_HOOKS: HookList<dyn SaberMove> = HookList::new();
static NO_STYLE_UNLOCKS: StyleUnlocks = StyleUnlocks::new();

/// Scales a character's lightsaber moves using code hooks, bound mod styles,
/// and feat-gated style unlocks.
#[derive(Clone, Copy)]
pub struct MoveSite<'a> {
    pub hooks: &'a HookList<dyn SaberMove>,
    pub styles: &'a [Bound],
    pub unlocks: &'a StyleUnlocks,
    pub input_ranges: &'a [ModInputRange],
    pub components: Option<&'a dyn ComponentRowReader>,
}

impl MoveSite<'static> {
    /// Returns a site with no hooks, no styles, and no unlocks.
    #[inline]
    pub fn none() -> MoveSite<'static> {
        MoveSite {
            hooks: &NO_MOVE_HOOKS,
            styles: &[],
            unlocks: &NO_STYLE_UNLOCKS,
            input_ranges: &[],
            components: None,
        }
    }
}

impl MoveSite<'_> {
    /// Returns true when no hook, style, or unlock can scale a move.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.hooks.is_empty() && self.styles.is_empty() && self.unlocks.is_empty()
    }

    /// Evaluates move hooks and mod styles for `kit`, including unlocked
    /// style multipliers, in ascending [`HookKey`] order.
    #[inline]
    pub fn eval_for_kit(
        &self,
        id: SimId,
        style: Option<Style>,
        stance_set: u8,
        saber_move: Move,
        extra: u64,
        kit: &Kit,
    ) -> Option<MoveMod> {
        self.eval_with_unlock_mask(id, style, stance_set, saber_move, extra, kit.unlock_mask)
    }

    /// Evaluates move hooks and mod styles for `saber_move` with no feat
    /// unlock mask.
    #[inline]
    pub fn eval(
        &self,
        id: SimId,
        style: Option<Style>,
        stance_set: u8,
        saber_move: Move,
        extra: u64,
    ) -> Option<MoveMod> {
        self.eval_with_unlock_mask(id, style, stance_set, saber_move, extra, 0)
    }

    fn eval_with_unlock_mask(
        &self,
        id: SimId,
        style: Option<Style>,
        stance_set: u8,
        saber_move: Move,
        extra: u64,
        unlock_mask: u64,
    ) -> Option<MoveMod> {
        if self.hooks.is_empty() && self.styles.is_empty() && unlock_mask == 0 {
            return None;
        }
        let base_actor = MoveActor {
            id: id.0,
            saber_move: saber_move.index(),
            stance_set,
            style: style.map_or(0, |style| style as u8),
            inputs: 0,
        };
        let mut out = MoveMod::default();
        let mut styles = self.styles.iter().peekable();
        let mut unlocks = self.unlocks.entries().iter().enumerate().peekable();
        let mut comp_rows = Vec::new();
        let drain_before = |limit: Option<HookKey>,
                            styles: &mut std::iter::Peekable<std::slice::Iter<'_, Bound>>,
                            unlocks: &mut std::iter::Peekable<
            std::iter::Enumerate<std::slice::Iter<'_, StyleUnlock>>,
        >,
                            out: &mut MoveMod| {
            loop {
                let next_style = styles
                    .peek()
                    .filter(|s| limit.is_none_or(|k| s.key < k))
                    .map(|s| s.key);
                let next_unlock = unlocks
                    .peek()
                    .filter(|(_, u)| limit.is_none_or(|k| u.key < k))
                    .map(|(_, u)| u.key);
                match (next_style, next_unlock) {
                    (Some(sk), Some(uk)) if sk <= uk => {
                        let bound = styles.next().expect("peeked style");
                        bound.eval_with_unlock_mask(&base_actor, unlock_mask, out);
                        *out = out.bounded();
                    }
                    (Some(_), None) => {
                        let bound = styles.next().expect("peeked style");
                        bound.eval_with_unlock_mask(&base_actor, unlock_mask, out);
                        *out = out.bounded();
                    }
                    (_, Some(_)) => {
                        let (idx, _) = unlocks.next().expect("peeked unlock");
                        if let Some(active) = style {
                            self.unlocks.apply_entry(idx, active, unlock_mask, out);
                            *out = out.bounded();
                        }
                    }
                    (None, None) => break,
                }
            }
        };
        for (key, hook) in self.hooks.keyed() {
            drain_before(Some(key), &mut styles, &mut unlocks, &mut out);
            let actor = MoveActor {
                inputs: mod_inputs_for(self.input_ranges, key.mod_index, extra),
                ..base_actor
            };
            if let Some(tables) = self.components {
                tables.collect_all_peers_rows(key.mod_index, id, &mut comp_rows);
            } else {
                comp_rows.clear();
            }
            hook.eval_move_with_components(&actor, &comp_rows, &mut out);
            out = out.bounded();
        }
        drain_before(None, &mut styles, &mut unlocks, &mut out);
        (!out.is_plain()).then_some(out)
    }
}
