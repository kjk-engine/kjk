//! Field-level record merging, post-merge row reference resolution,
//! provenance/conflict diagnostics, and virtual VFS layer materialization.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use fmt_odyssey::ResType;
use fmt_odyssey::gff::{Gff, GffField, GffStruct, GffValue, LocString};
use fmt_odyssey::twoda::TwoDa;
use serde::Serialize;
use vfs::kjkm::MAX_ENTRY_UNCOMPRESSED;
use vfs::resolver::{Layer, Location, Rank, ResKey, Resolver};
use vfs::{BAKED_COLLISION, DirIndex, Game};

use crate::content::{ContentFiles, ContentRecords};
use crate::id::{RecordId, gff_file_type};
use crate::patch::{
    FieldOp, FieldValue, RecordPatch, is_gff, parse_record_toml, validate_gff_label,
    validate_patch_offline,
};
use crate::pkg::{ModSource, ModSources};
use crate::scripts::compile_mod_scripts_in;
use crate::solver::SolvedMod;
use crate::text::{LineNumbers, TalkLine, assign, mod_text_lines_in, resolve_text_keys};
use fmt_odyssey::text::CodePage;

const MAX_REC_DIR_DEPTH: usize = 32;

/// Mod & source file provenance of the winning write to one record field.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FieldOrigin {
    pub mod_id: String,
    pub file: String,
    /// The line in the file, for a field of a record of new content.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
}

/// Diagnostic emitted when two distinct mods modify the same `(RecordId, field)`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ConflictDiagnostic {
    pub record: RecordId,
    pub field: String,
    pub winner_mod: String,
    pub winner_file: String,
    pub previous_mod: String,
    pub previous_file: String,
}

impl std::fmt::Display for ConflictDiagnostic {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "The mods {} ({}) and {} ({}) both change `{}` of `{}`. The change of {} counts.",
            self.previous_mod,
            self.previous_file,
            self.winner_mod,
            self.winner_file,
            self.field,
            self.record,
            self.winner_mod
        )
    }
}

/// Errors produced when building a [`RecordDB`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecordError {
    Io(String),
    Parse(String),
    WrongGame {
        mod_id: String,
        record: Box<RecordId>,
        expected: Game,
    },
    InvalidPatch {
        mod_id: String,
        file: String,
        record: Box<RecordId>,
        detail: String,
    },
    UnresolvedRowRef {
        mod_id: String,
        file: String,
        record: Box<RecordId>,
        table: String,
        label: String,
    },
    Format {
        record: Box<RecordId>,
        detail: String,
    },
    /// A mod's text file (`text/*.toml`) is wrong.
    Text(String),
    /// A mod's script does not compile.
    Script(String),
}

impl fmt::Display for RecordError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RecordError::Io(msg) => write!(f, "record I/O error: {msg}"),
            RecordError::Parse(msg) => write!(f, "record parse error: {msg}"),
            RecordError::Text(msg) => write!(f, "text error: {msg}"),
            RecordError::Script(msg) => write!(f, "script error: {msg}"),
            RecordError::WrongGame {
                mod_id,
                record,
                expected,
            } => write!(
                f,
                "mod {mod_id:?} targets {record} which does not belong to game {}",
                expected.key()
            ),
            RecordError::InvalidPatch {
                mod_id,
                file,
                record,
                detail,
            } => write!(f, "mod {mod_id:?} ({file}) {record}: {detail}"),
            RecordError::UnresolvedRowRef {
                mod_id,
                file,
                record,
                table,
                label,
            } => write!(
                f,
                "mod {mod_id:?} ({file}) {record}: unresolved row reference `{table}:{label}`"
            ),
            RecordError::Format { record, detail } => {
                write!(f, "{record}: failed parsing base binary resource: {detail}")
            }
        }
    }
}

impl std::error::Error for RecordError {}

/// Built field-level record overlay for an install + solved mod list.
#[derive(Clone, Debug)]
pub struct RecordDB {
    game: Game,
    solved_mods: Vec<SolvedMod>,
    global_resources: BTreeMap<ResKey, Arc<[u8]>>,
    module_resources: BTreeMap<String, BTreeMap<ResKey, Arc<[u8]>>>,
    deleted_records: BTreeSet<RecordId>,
    provenance: BTreeMap<(RecordId, String), FieldOrigin>,
    conflicts: Vec<ConflictDiagnostic>,
    /// The talk-table lines the mods add (`text/*.toml`), numbered.
    talk_lines: Vec<TalkLine>,
    /// Talk-table line numbers referenced via `@mod.key` inside record patches.
    referenced_talk_strrefs: BTreeSet<u32>,
    /// Mod IDs that contributed record patches or compiled scripts to this DB.
    contributing_mods: BTreeSet<String>,
    /// What the mods change in the records of new content, in load order.
    content: Vec<(String, Vec<RecordPatch>)>,
    /// The files of the mods that records of new content can name.
    files: ContentFiles,
}

struct PendingTwoDaRef {
    mod_id: String,
    file: String,
    record: RecordId,
    target_table: String,
    target_label: String,
}

struct TwoDaState {
    table: TwoDa,
    has_label_col: bool,
    named_rows: BTreeMap<String, usize>,
    tombstoned_rows: BTreeMap<String, usize>,
}

#[derive(Default)]
pub(crate) struct ProvenanceTracker {
    provenance: BTreeMap<(RecordId, String), FieldOrigin>,
    add_only_list_fields: BTreeSet<(RecordId, String)>,
    keyed_list_items: BTreeMap<(RecordId, String, String), FieldOrigin>,
    conflicts: Vec<ConflictDiagnostic>,
}

impl ProvenanceTracker {
    pub(crate) fn delete_key(record: &RecordId) -> &'static str {
        match record {
            RecordId::TwoDa { .. } => "(row)",
            RecordId::OverrideGff { .. }
            | RecordId::ModuleGff { .. }
            | RecordId::Custom { .. }
            | RecordId::Content { .. } => "(record)",
        }
    }

    /// The known fields of `record` from the name `first` on, in the order of
    /// their names. The fields of all records are in one sorted map, and a mod
    /// can have many thousands of records, so this does not look at the others.
    fn fields_from<'a>(
        &'a self,
        record: &'a RecordId,
        first: &str,
    ) -> impl Iterator<Item = (&'a (RecordId, String), &'a FieldOrigin)> {
        self.provenance
            .range((record.clone(), first.to_string())..)
            .take_while(move |((r, _), _)| r == record)
    }

    fn record_delete(&mut self, record: &RecordId, mod_id: &str, file: &str) {
        let del_key = Self::delete_key(record);
        let keys: Vec<(RecordId, String)> = (self.fields_from(record, ""))
            .map(|(key, _)| key.clone())
            .collect();
        let mut reported_mods = BTreeSet::new();
        for key in keys {
            self.add_only_list_fields.remove(&key);
            if let Some(prev) = self.provenance.remove(&key)
                && prev.mod_id != mod_id
                && reported_mods.insert(prev.mod_id.clone())
            {
                self.conflicts.push(ConflictDiagnostic {
                    record: record.clone(),
                    field: del_key.to_string(),
                    winner_mod: mod_id.to_string(),
                    winner_file: file.to_string(),
                    previous_mod: prev.mod_id,
                    previous_file: prev.file,
                });
            }
        }
        let first = (record.clone(), String::new(), String::new());
        let items: Vec<_> = (self.keyed_list_items.range(first..))
            .map(|(key, _)| key.clone())
            .take_while(|(r, _, _)| r == record)
            .collect();
        for item in items {
            self.keyed_list_items.remove(&item);
        }
        self.provenance.insert(
            (record.clone(), del_key.to_string()),
            FieldOrigin {
                mod_id: mod_id.to_string(),
                file: file.to_string(),
                line: None,
            },
        );
    }

    fn record_revive_if_deleted(&mut self, record: &RecordId, mod_id: &str, file: &str) {
        let del_key = Self::delete_key(record);
        if let Some(prev) = self
            .provenance
            .remove(&(record.clone(), del_key.to_string()))
            && prev.mod_id != mod_id
        {
            self.conflicts.push(ConflictDiagnostic {
                record: record.clone(),
                field: del_key.to_string(),
                winner_mod: mod_id.to_string(),
                winner_file: file.to_string(),
                previous_mod: prev.mod_id,
                previous_file: prev.file,
            });
        }
    }

    fn record_keyed_list_item(
        &mut self,
        record: &RecordId,
        field_lower: &str,
        item_key: &str,
        mod_id: &str,
        file: &str,
    ) {
        let key = (
            record.clone(),
            field_lower.to_string(),
            item_key.to_string(),
        );
        if let Some(prev) = self.keyed_list_items.get(&key)
            && prev.mod_id != mod_id
        {
            self.conflicts.push(ConflictDiagnostic {
                record: record.clone(),
                field: format!("{field_lower}[{item_key}]"),
                winner_mod: mod_id.to_string(),
                winner_file: file.to_string(),
                previous_mod: prev.mod_id.clone(),
                previous_file: prev.file.clone(),
            });
        }
        self.keyed_list_items.insert(
            key,
            FieldOrigin {
                mod_id: mod_id.to_string(),
                file: file.to_string(),
                line: None,
            },
        );
    }

    fn clear_keyed_list_item(&mut self, record: &RecordId, field_lower: &str, item_key: &str) {
        self.keyed_list_items.remove(&(
            record.clone(),
            field_lower.to_string(),
            item_key.to_string(),
        ));
    }

    /// Remembers that the mod `mod_id` changes the fields of `patch`.
    fn record_fields(&mut self, patch: &RecordPatch, mod_id: &str) {
        let is_gff = is_gff(&patch.record);
        for (field, op) in patch.smallest_fields() {
            let only_adds = matches!(&op, FieldOp::ListMut { remove, .. } if remove.is_empty());
            self.record_field(
                &patch.record,
                &field.to_ascii_lowercase(),
                mod_id,
                &patch.source_file,
                is_gff,
                is_gff && only_adds,
            );
        }
    }

    fn record_field(
        &mut self,
        record: &RecordId,
        field_lower: &str,
        mod_id: &str,
        file: &str,
        is_gff: bool,
        is_add_only_list: bool,
    ) {
        let key = (record.clone(), field_lower.to_string());
        if let Some(prev) = self.provenance.get(&key)
            && prev.mod_id != mod_id
            && !(is_add_only_list && self.add_only_list_fields.contains(&key))
        {
            self.conflicts.push(ConflictDiagnostic {
                record: record.clone(),
                field: field_lower.to_string(),
                winner_mod: mod_id.to_string(),
                winner_file: file.to_string(),
                previous_mod: prev.mod_id.clone(),
                previous_file: prev.file.clone(),
            });
        }

        if is_gff {
            for (idx, _) in field_lower.match_indices('.') {
                let anc = &field_lower[..idx];
                if let Some(prev) = self.provenance.get(&(record.clone(), anc.to_string()))
                    && prev.mod_id != mod_id
                {
                    self.conflicts.push(ConflictDiagnostic {
                        record: record.clone(),
                        field: field_lower.to_string(),
                        winner_mod: mod_id.to_string(),
                        winner_file: file.to_string(),
                        previous_mod: prev.mod_id.clone(),
                        previous_file: prev.file.clone(),
                    });
                }
            }
            let prefix = format!("{field_lower}.");
            let below: Vec<ConflictDiagnostic> = (self.fields_from(record, &prefix))
                .take_while(|((_, k), _)| k.starts_with(&prefix))
                .filter(|(_, prev)| prev.mod_id != mod_id)
                .map(|((_, k), prev)| ConflictDiagnostic {
                    record: record.clone(),
                    field: k.clone(),
                    winner_mod: mod_id.to_string(),
                    winner_file: file.to_string(),
                    previous_mod: prev.mod_id.clone(),
                    previous_file: prev.file.clone(),
                })
                .collect();
            self.conflicts.extend(below);
        }

        self.provenance.insert(
            key.clone(),
            FieldOrigin {
                mod_id: mod_id.to_string(),
                file: file.to_string(),
                line: None,
            },
        );
        if is_add_only_list {
            self.add_only_list_fields.insert(key);
        } else {
            self.add_only_list_fields.remove(&key);
        }
    }
}

impl ProvenanceTracker {
    /// Notes what `patch` changes in a record of new content.
    fn record_content(&mut self, mod_id: &str, patch: &RecordPatch) {
        let (record, file) = (&patch.record, &patch.source_file);
        if patch.deleted {
            self.record_delete(record, mod_id, file);
            return;
        }
        self.record_revive_if_deleted(record, mod_id, file);
        for (path, op) in &patch.fields {
            let adds = matches!(op, FieldOp::ListMut { remove, .. } if remove.is_empty());
            // An empty table changes no field that is there already.
            if !matches!(op, FieldOp::Set(FieldValue::Table(table)) if table.is_empty()) {
                self.record_field(record, path, mod_id, file, true, adds);
            }
        }
    }
}

fn invalid_patch(
    mod_id: &str,
    file: &str,
    record: &RecordId,
    detail: impl Into<String>,
) -> RecordError {
    RecordError::InvalidPatch {
        mod_id: mod_id.to_string(),
        file: file.to_string(),
        record: Box::new(record.clone()),
        detail: detail.into(),
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum GffKey {
    Global(ResType, String),
    Module(String, ResType, String),
}

impl RecordDB {
    /// Scans `records/*.rec.toml` from `mods` in solved order and builds a
    /// merged [`RecordDB`]. It numbers talk-table lines of sim-affecting mods
    /// first (in `sim_mod_indices` order), followed by any text-only mods
    /// referenced by a sim mod's records, and finally unreferenced client-only
    /// mods, so inserting or reordering client-only text mods never shifts sim
    /// strrefs. It then substitutes those numbers for text keys in the records
    /// and compiles the mods' scripts (`.nss`) against `base` with the merged
    /// tables.
    pub fn build(
        game: Game,
        index: &DirIndex,
        base: &Resolver,
        mods: &[SolvedMod],
    ) -> Result<Self, RecordError> {
        let stock = vfs::resolver::StockTxiLookup::from_resolver(base);
        let sources = ModSources::default();
        let sim_indices = crate::sim_mod_indices_with_stock(mods, None, Some(&stock), &sources);
        Self::build_with_sim_indices(game, index, base, mods, &sim_indices, &sources)
    }

    /// Like [`Self::build`], reusing precomputed `sim_indices` (`(sim_mod_index,
    /// solved_pos)`) so callers do not rescan mod folders. Each mod is read
    /// from its source in `sources`, so a packed mod is not opened again.
    pub fn build_with_sim_indices(
        game: Game,
        index: &DirIndex,
        base: &Resolver,
        mods: &[SolvedMod],
        sim_indices: &[(u32, usize)],
        sources: &ModSources,
    ) -> Result<Self, RecordError> {
        let opened: Vec<ModSource> = mods
            .iter()
            .map(|m| sources.get(&m.root))
            .collect::<Result<_, String>>()
            .map_err(RecordError::Io)?;
        // Parse record patches first so any text-only mod referenced by a sim
        // mod's `@mod.key` is numbered alongside the sim mods instead of after
        // unrelated client-only text mods.
        let mut parsed_by_mod: Vec<(usize, Vec<RecordPatch>)> = Vec::new();
        let mut referenced_text_mods: BTreeSet<String> = BTreeSet::new();
        for (pos, (m, source)) in mods.iter().zip(&opened).enumerate() {
            let mut mod_patches = Vec::new();
            for (rel, text) in mod_record_files_in(source).map_err(RecordError::Io)? {
                let display = format!("{}/{rel}", m.manifest.id);
                let parsed = parse_record_toml(&text, &display).map_err(RecordError::Parse)?;
                for patch in &parsed {
                    for (id, _) in crate::text::patch_text_keys(patch) {
                        referenced_text_mods.insert(id);
                    }
                }
                mod_patches.extend(parsed);
            }
            if !mod_patches.is_empty() {
                parsed_by_mod.push((pos, mod_patches));
            }
        }

        let ordered_positions = talk_line_mod_order(mods, sim_indices, &referenced_text_mods);
        let talk_lines = mods_talk_lines(base, mods, &opened, &ordered_positions)?;
        let numbers = LineNumbers::of(&talk_lines);
        let mut loaded: Vec<(String, Vec<RecordPatch>)> = Vec::with_capacity(parsed_by_mod.len());
        let mut referenced_talk_strrefs = BTreeSet::new();
        let mut contributing_mods = BTreeSet::new();
        for (pos, mut mod_patches) in parsed_by_mod {
            let mod_id = &mods[pos].manifest.id;
            for patch in &mut mod_patches {
                for (id, key) in crate::text::patch_text_keys(patch) {
                    if let Some(strref) = numbers.get(&id, &key) {
                        referenced_talk_strrefs.insert(strref);
                    }
                }
                resolve_text_keys(patch, &numbers).map_err(|detail| {
                    invalid_patch(mod_id, &patch.source_file, &patch.record, detail)
                })?;
            }
            contributing_mods.insert(mod_id.clone());
            loaded.push((mod_id.clone(), mod_patches));
        }
        let mut db = Self::build_from_patches(game, index, base, mods, &loaded)?;
        for (m, source) in mods.iter().zip(&opened) {
            let files = mod_files_in(source, &m.manifest.id).map_err(RecordError::Io)?;
            if !files.is_empty() {
                contributing_mods.insert(m.manifest.id.clone());
                db.files.extend(files);
            }
        }
        db.talk_lines = talk_lines;
        db.referenced_talk_strrefs = referenced_talk_strrefs;
        let folders: Vec<(&str, ModSource)> = mods
            .iter()
            .zip(&opened)
            .map(|(m, source)| (m.manifest.id.as_str(), source.clone()))
            .collect();
        let merged = match db.global_layer() {
            Some(layer) => base.with_layer(layer),
            None => base.clone(),
        };
        for (m, source) in mods.iter().zip(&opened) {
            if !crate::scripts::mod_scripts_in(source, game)
                .map_err(RecordError::Script)?
                .is_empty()
            {
                contributing_mods.insert(m.manifest.id.clone());
            }
        }
        db.contributing_mods = contributing_mods;
        let compiled =
            compile_mod_scripts_in(&merged, game, &folders).map_err(RecordError::Script)?;
        for (resref, bytes) in compiled {
            db.global_resources
                .insert((resref, ResType::NCS), bytes.into());
        }
        Ok(db)
    }

    /// The talk-table lines the mods add, numbered after the talk table's
    /// own lines in load order and by key.
    pub fn talk_lines(&self) -> &[TalkLine] {
        &self.talk_lines
    }

    /// The names of the mods' compiled scripts. Records never make a
    /// compiled script, so these are the scripts compiled from the mods'
    /// sources.
    pub fn scripts(&self) -> impl Iterator<Item = &str> {
        self.global_resources
            .keys()
            .filter(|(_, restype)| *restype == ResType::NCS)
            .map(|(resref, _)| resref.as_str())
    }

    /// Merges already-parsed `(mod_id, patches)` sets in order against `base`.
    pub fn build_from_patches(
        game: Game,
        index: &DirIndex,
        base: &Resolver,
        solved_mods: &[SolvedMod],
        mod_patches: &[(String, Vec<RecordPatch>)],
    ) -> Result<Self, RecordError> {
        let mut twodas: BTreeMap<String, TwoDaState> = BTreeMap::new();
        let mut gffs: BTreeMap<GffKey, Option<Gff>> = BTreeMap::new();
        let mut module_resolvers: BTreeMap<String, Resolver> = BTreeMap::new();
        let mut module_owners_cache: BTreeMap<ResType, BTreeMap<String, String>> = BTreeMap::new();
        let mut raw_twoda_cache: BTreeMap<String, Option<TwoDa>> = BTreeMap::new();
        let mut deleted_records: BTreeSet<RecordId> = BTreeSet::new();
        let mut tracker = ProvenanceTracker::default();
        let mut pending_twoda_refs: BTreeMap<(String, usize, usize), PendingTwoDaRef> =
            BTreeMap::new();

        // Validate game alignment first.
        for (mod_id, patches) in mod_patches {
            for patch in patches {
                if !patch.record.fits(game) {
                    return Err(RecordError::WrongGame {
                        mod_id: mod_id.clone(),
                        record: Box::new(patch.record.clone()),
                        expected: game,
                    });
                }
            }
        }

        // Stage 1: Merge all 2DA patches first so every table reaches its final row indices.
        for (mod_id, patches) in mod_patches {
            for patch in patches {
                let RecordId::TwoDa { table, label, .. } = &patch.record else {
                    continue;
                };
                if !twodas.contains_key(table) {
                    let loaded = load_raw_twoda(base, table)?;
                    twodas.insert(table.clone(), loaded);
                }
                let state = twodas.get_mut(table).expect("inserted above");
                let row_idx = find_or_insert_twoda_row_state(state, label, patch.deleted);

                if patch.deleted {
                    tracker.record_delete(&patch.record, mod_id, &patch.source_file);
                    pending_twoda_refs.retain(|(t, r, _), _| !(t == table && *r == row_idx));
                    if let Some(cells) = state.table.cells.get_mut(row_idx) {
                        for cell in cells {
                            *cell = b"****".to_vec();
                        }
                    }
                    state.named_rows.remove(label);
                    state.tombstoned_rows.insert(label.clone(), row_idx);
                    deleted_records.insert(patch.record.clone());
                    continue;
                }
                deleted_records.remove(&patch.record);
                tracker.record_revive_if_deleted(&patch.record, mod_id, &patch.source_file);

                tracker.record_fields(patch, mod_id);
                for (col_name, op) in &patch.fields {
                    let col_lower = col_name.to_ascii_lowercase();
                    let col_idx = find_or_insert_twoda_col(&mut state.table, &col_lower);
                    match op {
                        FieldOp::Clear => {
                            pending_twoda_refs.remove(&(table.clone(), row_idx, col_idx));
                            state.table.cells[row_idx][col_idx] = b"****".to_vec();
                        }
                        FieldOp::ListMut { .. } => {
                            return Err(invalid_patch(
                                mod_id,
                                &patch.source_file,
                                &patch.record,
                                format!(
                                    "column `{col_name}`: list operations (`add`/`remove`) are not valid for 2DA cells"
                                ),
                            ));
                        }
                        FieldOp::Set(FieldValue::RefRow {
                            table: target_table,
                            label: target_label,
                        }) => {
                            pending_twoda_refs.insert(
                                (table.clone(), row_idx, col_idx),
                                PendingTwoDaRef {
                                    mod_id: mod_id.clone(),
                                    file: patch.source_file.clone(),
                                    record: patch.record.clone(),
                                    target_table: target_table.clone(),
                                    target_label: target_label.clone(),
                                },
                            );
                        }
                        FieldOp::Set(val) => {
                            let bytes = scalar_to_twoda_bytes(val).ok_or_else(|| {
                                invalid_patch(
                                    mod_id,
                                    &patch.source_file,
                                    &patch.record,
                                    format!("column `{col_name}` requires scalar 2DA cell value"),
                                )
                            })?;
                            pending_twoda_refs.remove(&(table.clone(), row_idx, col_idx));
                            state.table.cells[row_idx][col_idx] = bytes;
                        }
                    }
                }
            }
        }

        // Stage 2: Resolve all queued 2DA `{ ref_row = "<table>:<label>" }` references.
        for ((table, row_idx, col_idx), pending) in pending_twoda_refs {
            let resolved = resolve_twoda_row(
                &twodas,
                base,
                &mut raw_twoda_cache,
                &pending.target_table,
                &pending.target_label,
            )?
            .ok_or_else(|| RecordError::UnresolvedRowRef {
                mod_id: pending.mod_id.clone(),
                file: pending.file.clone(),
                record: Box::new(pending.record.clone()),
                table: pending.target_table.clone(),
                label: pending.target_label.clone(),
            })?;
            let state = twodas.get_mut(&table).expect("patched table");
            state.table.cells[row_idx][col_idx] = resolved.to_string().into_bytes();
        }

        // Stage 3: Merge GFF records in solved mod order, resolving `{ ref_row }` directly
        // against Stage 2's finalized 2DA tables so list additions/removals never shift targets.
        for (mod_id, patches) in mod_patches {
            for patch in patches {
                let (key, kind) = match &patch.record {
                    RecordId::TwoDa { .. } | RecordId::Custom { .. } | RecordId::Content { .. } => {
                        continue;
                    }
                    RecordId::OverrideGff { kind, resref, .. } => {
                        (GffKey::Global(*kind, resref.clone()), *kind)
                    }
                    RecordId::ModuleGff {
                        module,
                        kind,
                        resref,
                        ..
                    } => {
                        ensure_module_resolver(
                            base,
                            index,
                            &mut module_resolvers,
                            module,
                            mod_id,
                            &patch.source_file,
                            &patch.record,
                        )?;
                        (GffKey::Module(module.clone(), *kind, resref.clone()), *kind)
                    }
                };

                if patch.deleted {
                    tracker.record_delete(&patch.record, mod_id, &patch.source_file);
                    gffs.insert(key, None);
                    deleted_records.insert(patch.record.clone());
                    continue;
                }
                deleted_records.remove(&patch.record);
                tracker.record_revive_if_deleted(&patch.record, mod_id, &patch.source_file);

                if !matches!(gffs.get(&key), Some(Some(_))) {
                    let loaded = load_raw_gff(
                        base,
                        index,
                        &module_resolvers,
                        &mut module_owners_cache,
                        &key,
                        mod_id,
                        &patch.source_file,
                        &patch.record,
                        kind,
                    )?;
                    gffs.insert(key.clone(), Some(loaded));
                }

                let mut gff = gffs
                    .get_mut(&key)
                    .and_then(|opt| opt.take())
                    .expect("loaded GFF above");

                tracker.record_fields(patch, mod_id);
                for (field_key, op) in patch.in_order() {
                    let field_lower = field_key.to_ascii_lowercase();
                    let touched = apply_gff_op(
                        &mut gff.root,
                        field_key,
                        op,
                        mod_id,
                        &patch.source_file,
                        &patch.record,
                        &twodas,
                        base,
                        &mut raw_twoda_cache,
                    )?;
                    for removed_key in touched.removed_keys {
                        tracker.clear_keyed_list_item(&patch.record, &field_lower, &removed_key);
                    }
                    for added_key in touched.added_keys {
                        tracker.record_keyed_list_item(
                            &patch.record,
                            &field_lower,
                            &added_key,
                            mod_id,
                            &patch.source_file,
                        );
                    }
                }

                gffs.insert(key, Some(gff));
            }
        }

        // Stage 4: Records of new content. They are merged again on top of the
        // records that kjk ships (`Self::content_over`), so what is left here
        // is to note who changed what, and to refuse what does not fit.
        let mut content: Vec<(String, Vec<RecordPatch>)> = Vec::new();
        for (mod_id, patches) in mod_patches {
            let own: Vec<RecordPatch> = (patches.iter())
                .filter(|patch| patch.record.is_content())
                .cloned()
                .collect();
            for patch in &own {
                tracker.record_content(mod_id, patch);
                if patch.deleted {
                    deleted_records.insert(patch.record.clone());
                } else {
                    deleted_records.remove(&patch.record);
                }
            }
            if !own.is_empty() {
                content.push((mod_id.clone(), own));
            }
        }

        let mut global_resources: BTreeMap<ResKey, Arc<[u8]>> = BTreeMap::new();
        let mut module_resources: BTreeMap<String, BTreeMap<ResKey, Arc<[u8]>>> = BTreeMap::new();

        for (table, state) in twodas {
            let bytes: Arc<[u8]> = state.table.write().into();
            global_resources.insert((table, ResType::TWO_DA), bytes);
        }

        for (key, maybe_gff) in gffs {
            let Some(gff) = maybe_gff else {
                continue;
            };
            let bytes: Arc<[u8]> = gff.write().into();
            match key {
                GffKey::Global(kind, resref) => {
                    global_resources.insert((resref, kind), bytes);
                }
                GffKey::Module(module, kind, resref) => {
                    module_resources
                        .entry(module)
                        .or_default()
                        .insert((resref, kind), bytes);
                }
            }
        }

        let contributing_mods: BTreeSet<String> = mod_patches
            .iter()
            .filter(|(_, patches)| !patches.is_empty())
            .map(|(id, _)| id.clone())
            .collect();
        Ok(Self {
            game,
            solved_mods: solved_mods.to_vec(),
            global_resources,
            module_resources,
            deleted_records,
            provenance: tracker.provenance,
            conflicts: tracker.conflicts,
            talk_lines: Vec::new(),
            referenced_talk_strrefs: BTreeSet::new(),
            contributing_mods,
            content,
            files: ContentFiles::new(),
        })
    }

    fn hash_files(&self, hasher: &mut blake3::Hasher) {
        if self.files.is_empty() {
            return;
        }
        hasher.update(b"files\n");
        for (name, bytes) in &self.files {
            for part in [name.as_bytes(), bytes] {
                hasher.update(&(part.len() as u64).to_le_bytes());
                hasher.update(part);
            }
        }
    }

    /// Whether a mod changes or adds records of new content, or has a file for
    /// them.
    pub fn has_content(&self) -> bool {
        !self.content.is_empty() || !self.files.is_empty()
    }

    /// The records of new content: `base`, which kjk or a project ships, with
    /// the changes of the mods on top.
    pub fn content_over(&self, base: ContentRecords) -> Result<ContentRecords, RecordError> {
        let merged = base.with(&self.content).map_err(RecordError::Parse)?;
        Ok(merged.with_files(self.files.clone()))
    }

    /// Returns whether no merged resources, tombstones or talk-table lines
    /// exist.
    pub fn is_empty(&self) -> bool {
        self.global_resources.is_empty()
            && self.module_resources.is_empty()
            && self.deleted_records.is_empty()
            && self.talk_lines.is_empty()
            && !self.has_content()
    }

    /// Game this record database was built for.
    pub fn game(&self) -> Game {
        self.game
    }

    /// Solved mod load order used when constructing this database.
    pub fn solved_mods(&self) -> &[SolvedMod] {
        &self.solved_mods
    }

    /// Field-level override conflicts recorded during merging.
    pub fn conflicts(&self) -> &[ConflictDiagnostic] {
        &self.conflicts
    }

    /// Winning mod/file provenance for `(record, field)` (case-insensitive field key).
    pub fn provenance(&self, record: &RecordId, field: &str) -> Option<&FieldOrigin> {
        self.provenance
            .get(&(record.clone(), field.to_ascii_lowercase()))
    }

    /// Returns whether `record` ended in a `deleted = true` tombstone.
    pub fn is_deleted(&self, record: &RecordId) -> bool {
        self.deleted_records.contains(record)
    }

    /// Synthesizes a virtual global `vfs::resolver::Layer` holding all merged
    /// 2DA tables, override GFF resources, and tombstoned override GFFs
    /// (`None` if both resources and hidden entries are empty).
    pub fn global_layer(&self) -> Option<Layer> {
        let hidden: BTreeSet<ResKey> = self
            .deleted_records
            .iter()
            .filter_map(|id| match id {
                RecordId::OverrideGff { kind, resref, .. } => Some((resref.clone(), *kind)),
                _ => None,
            })
            .collect();
        layer_from_parts("records", Some(&self.global_resources), hidden)
    }

    /// Synthesizes a virtual module `vfs::resolver::Layer` holding module-scoped
    /// GFF overrides and tombstoned module GFFs for `module` (`None` if empty).
    pub fn module_layer(&self, module: &str) -> Option<Layer> {
        let key = module.to_ascii_lowercase();
        let map = self.module_resources.get(&key);
        let hidden: BTreeSet<ResKey> = self
            .deleted_records
            .iter()
            .filter_map(|id| match id {
                RecordId::ModuleGff {
                    module: m,
                    kind,
                    resref,
                    ..
                } if *m == key => Some((resref.clone(), *kind)),
                _ => None,
            })
            .collect();
        layer_from_parts(&format!("records/mod/{key}"), map, hidden)
    }

    /// Deterministic BLAKE3 digest of all merged records, tombstones, and mod order.
    pub fn digest(&self) -> [u8; 32] {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"kjk-record-db-v1\n");
        hasher.update(self.game.key().as_bytes());
        hasher.update(b"\n");
        for m in &self.solved_mods {
            hasher.update(m.manifest.id.as_bytes());
            hasher.update(b"@");
            hasher.update(m.manifest.version.as_bytes());
            hasher.update(b"\n");
        }
        hasher.update(b"global\n");
        for ((resref, restype), bytes) in &self.global_resources {
            hasher.update(resref.as_bytes());
            hasher.update(&restype.0.to_le_bytes());
            hasher.update(&(bytes.len() as u64).to_le_bytes());
            hasher.update(bytes);
        }
        hasher.update(b"modules\n");
        for (module, resources) in &self.module_resources {
            hasher.update(module.as_bytes());
            hasher.update(b"\n");
            for ((resref, restype), bytes) in resources {
                hasher.update(resref.as_bytes());
                hasher.update(&restype.0.to_le_bytes());
                hasher.update(&(bytes.len() as u64).to_le_bytes());
                hasher.update(bytes);
            }
        }
        hasher.update(b"deleted\n");
        for id in &self.deleted_records {
            hasher.update(id.to_string().as_bytes());
            hasher.update(b"\n");
        }
        if !self.content.is_empty() {
            hasher.update(b"content\n");
            crate::content::hash_patches(&self.content, &mut hasher);
        }
        self.hash_files(&mut hasher);
        if !self.talk_lines.is_empty() {
            hasher.update(b"talk\n");
            for line in &self.talk_lines {
                for part in [line.by.as_bytes(), line.key.as_bytes(), &line.text] {
                    hasher.update(&(part.len() as u64).to_le_bytes());
                    hasher.update(part);
                }
                hasher.update(&line.strref.to_le_bytes());
            }
        }
        *hasher.finalize().as_bytes()
    }

    /// Simulation-only BLAKE3 digest for multiplayer join handshakes.
    ///
    /// Returns `None` when no records, compiled scripts, or record deletions
    /// exist (for example a profile with only client-only mods or pure
    /// `text/`-only mods, whose lines are verified per-module by
    /// `Announcement::check` if any script reads them). Excludes non-contributing
    /// client-only mods from the hashed mod list so inserting a client-only mod
    /// never alters `sim_digest`.
    pub fn sim_digest(&self) -> Option<[u8; 32]> {
        if self.global_resources.is_empty()
            && self.module_resources.is_empty()
            && self.deleted_records.is_empty()
            && !self.has_content()
        {
            return None;
        }
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"kjk-record-db-sim-v2\n");
        hasher.update(self.game.key().as_bytes());
        hasher.update(b"\n");
        for m in &self.solved_mods {
            if !self.contributing_mods.contains(&m.manifest.id) {
                continue;
            }
            hasher.update(m.manifest.id.as_bytes());
            hasher.update(b"@");
            hasher.update(m.manifest.version.as_bytes());
            hasher.update(b"\n");
        }
        hasher.update(b"global\n");
        for ((resref, restype), bytes) in &self.global_resources {
            hasher.update(resref.as_bytes());
            hasher.update(&restype.0.to_le_bytes());
            hasher.update(&(bytes.len() as u64).to_le_bytes());
            hasher.update(bytes);
        }
        hasher.update(b"modules\n");
        for (module, resources) in &self.module_resources {
            hasher.update(module.as_bytes());
            hasher.update(b"\n");
            for ((resref, restype), bytes) in resources {
                hasher.update(resref.as_bytes());
                hasher.update(&restype.0.to_le_bytes());
                hasher.update(&(bytes.len() as u64).to_le_bytes());
                hasher.update(bytes);
            }
        }
        hasher.update(b"deleted\n");
        for id in &self.deleted_records {
            hasher.update(id.to_string().as_bytes());
            hasher.update(b"\n");
        }
        if !self.content.is_empty() {
            hasher.update(b"content\n");
            crate::content::hash_patches(&self.content, &mut hasher);
        }
        self.hash_files(&mut hasher);
        let referenced_lines: Vec<&TalkLine> = self
            .talk_lines
            .iter()
            .filter(|line| self.referenced_talk_strrefs.contains(&line.strref))
            .collect();
        if !referenced_lines.is_empty() {
            hasher.update(b"talk\n");
            for line in referenced_lines {
                for part in [line.by.as_bytes(), line.key.as_bytes(), &line.text] {
                    hasher.update(&(part.len() as u64).to_le_bytes());
                    hasher.update(part);
                }
                hasher.update(&line.strref.to_le_bytes());
            }
        }
        Some(*hasher.finalize().as_bytes())
    }
}

/// Orders mod positions for talk-line numbering: sim-affecting mods first (in
/// `sim_mod_indices` order), then any text-only mod whose ID is referenced by a
/// record patch (in solved load order), then all remaining client-only mods (in
/// solved load order).
fn talk_line_mod_order(
    mods: &[SolvedMod],
    sim_indices: &[(u32, usize)],
    referenced_text_mods: &BTreeSet<String>,
) -> Vec<usize> {
    let mut seen = vec![false; mods.len()];
    let mut order = Vec::with_capacity(mods.len());
    for &(_, pos) in sim_indices {
        if pos < mods.len() && !seen[pos] {
            seen[pos] = true;
            order.push(pos);
        }
    }
    for (pos, m) in mods.iter().enumerate() {
        if !seen[pos] && referenced_text_mods.contains(&m.manifest.id) {
            seen[pos] = true;
            order.push(pos);
        }
    }
    for (pos, already) in seen.into_iter().enumerate() {
        if !already {
            order.push(pos);
        }
    }
    order
}

/// The talk-table lines of the text files of `mods`, in `ordered_positions`
/// order, each mod's by key, numbered after the lines of `base`'s talk table
/// and written in its code page. `sources` holds each mod's opened source,
/// at the mod's position.
fn mods_talk_lines(
    base: &Resolver,
    mods: &[SolvedMod],
    sources: &[ModSource],
    ordered_positions: &[usize],
) -> Result<Vec<TalkLine>, RecordError> {
    let mut lines = Vec::new();
    for &pos in ordered_positions {
        let by = &mods[pos].manifest.id;
        lines.extend(mod_text_lines_in(&sources[pos], by).map_err(RecordError::Text)?);
    }
    if lines.is_empty() {
        return Ok(Vec::new());
    }
    let talk = base.talk.get();
    let first = talk.as_ref().map_or(0, |talk| talk.entries.len());
    let first = u32::try_from(first)
        .map_err(|_| RecordError::Text(format!("the talk table has {first} lines")))?;
    let page = talk.as_deref().map_or(CodePage::Western, CodePage::of);
    assign(&lines, first, page).map_err(RecordError::Text)
}

fn layer_from_parts(
    name: &str,
    map: Option<&BTreeMap<ResKey, Arc<[u8]>>>,
    hidden: BTreeSet<ResKey>,
) -> Option<Layer> {
    let is_map_empty = map.is_none_or(BTreeMap::is_empty);
    if is_map_empty && hidden.is_empty() {
        return None;
    }
    let mut resources = BTreeMap::new();
    if let Some(map) = map {
        for ((resref, restype), bytes) in map {
            let ext = restype.extension().unwrap_or("bin");
            resources.insert(
                (resref.clone(), *restype),
                Location {
                    path: PathBuf::from(format!("{name}/{resref}.{ext}")),
                    offset: 0,
                    size: bytes.len() as u64,
                    held: Some(bytes.clone()),
                    kjkm: None,
                },
            );
        }
    }
    Some(Layer {
        name: name.to_string(),
        rank: Rank::Directory,
        resources,
        hidden,
    })
}

/// The records of new content, read from the files of `mods` again and put on top
/// of `base`. `built` is what was made from the same mods before. It has the
/// numbers of the text lines, which stay as they are.
pub fn content_again(
    mods: &[SolvedMod],
    sources: &ModSources,
    built: Option<&RecordDB>,
    base: ContentRecords,
) -> Result<ContentRecords, String> {
    let numbers = LineNumbers::of(built.map_or(&[], RecordDB::talk_lines));
    let mut changes = Vec::new();
    let mut files = ContentFiles::new();
    for solved in mods {
        let id = &solved.manifest.id;
        let source = sources.get(&solved.root)?;
        files.extend(mod_files_in(&source, id)?);
        let mut patches = Vec::new();
        for (file, text) in mod_record_files_in(&source)? {
            patches.extend(parse_record_toml(&text, &format!("{id}/{file}"))?);
        }
        patches.retain(|patch| patch.record.is_content());
        for patch in &mut patches {
            resolve_text_keys(patch, &numbers).map_err(|detail| {
                invalid_patch(id, &patch.source_file, &patch.record, detail).to_string()
            })?;
        }
        changes.push((id.clone(), patches));
    }
    Ok(base.with(&changes)?.with_files(files))
}

/// The files of the mod `mod_id` that records of new content can name: the baked
/// collision in its folder `collision`.
pub fn mod_files_in(source: &ModSource, mod_id: &str) -> Result<ContentFiles, String> {
    let mut files = ContentFiles::new();
    for path in source.names("collision", BAKED_COLLISION, true)? {
        let bytes = source.read_file(&path, MAX_ENTRY_UNCOMPRESSED as u64)?;
        let name = path[..path.len() - BAKED_COLLISION.len()].to_ascii_lowercase();
        files.insert(format!("{mod_id}:{name}"), bytes.into());
    }
    Ok(files)
}

/// The text of every `records/**/*.rec.toml` file of the mod at `mod_root`,
/// a mod folder or a packed mod, with its path inside the mod, in path
/// order.
pub fn mod_record_files(mod_root: &Path) -> Result<Vec<(String, String)>, String> {
    mod_record_files_in(&ModSource::open(mod_root)?)
}

/// The record files of a mod, read from its opened `source`, as
/// [`mod_record_files`] says.
pub fn mod_record_files_in(source: &ModSource) -> Result<Vec<(String, String)>, String> {
    source.texts("records", ".rec.toml", true)
}

/// Recursively collects `*.rec.toml` files under `dir`, returning `(rel_path, full_path)`
/// pairs sorted deterministically by relative path. Guards against symlink cycles using a
/// canonicalized visited-directory set and [`MAX_REC_DIR_DEPTH`].
pub fn collect_rec_files(root: &Path, dir: &Path) -> Result<Vec<(String, PathBuf)>, RecordError> {
    let mut out = Vec::new();
    let mut visited = BTreeSet::new();
    collect_rec_files_inner(root, dir, 0, &mut visited, &mut out)?;
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

fn collect_rec_files_inner(
    root: &Path,
    dir: &Path,
    depth: usize,
    visited: &mut BTreeSet<PathBuf>,
    out: &mut Vec<(String, PathBuf)>,
) -> Result<(), RecordError> {
    if depth > MAX_REC_DIR_DEPTH {
        return Err(RecordError::Io(format!(
            "records directory nesting exceeds max depth ({MAX_REC_DIR_DEPTH}) at {}",
            dir.display()
        )));
    }
    let canonical = fs::canonicalize(dir).map_err(|err| {
        RecordError::Io(format!(
            "canonicalizing records dir {}: {err}",
            dir.display()
        ))
    })?;
    if !visited.insert(canonical) {
        return Ok(());
    }
    let entries = fs::read_dir(dir)
        .map_err(|err| RecordError::Io(format!("reading records dir {}: {err}", dir.display())))?;
    for entry in entries {
        let entry = entry.map_err(|err| {
            RecordError::Io(format!("reading records entry in {}: {err}", dir.display()))
        })?;
        let path = entry.path();
        if path.is_dir() {
            collect_rec_files_inner(root, &path, depth + 1, visited, out)?;
        } else if path.is_file()
            && path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.to_ascii_lowercase().ends_with(".rec.toml"))
        {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            out.push((rel, path));
        }
    }
    Ok(())
}

/// A record file of a mod, and its patches or what is wrong with it.
pub(crate) type RecordFile = (String, Result<Vec<RecordPatch>, String>);

/// Every record file of the mod `source`, in path order. `named` is the name
/// of a file in the patches and in the errors, from its path inside the mod.
pub(crate) fn record_files(
    source: &ModSource,
    named: impl Fn(&str) -> String,
) -> Result<Vec<RecordFile>, String> {
    let read = |rel: &String| {
        let text = source.read_to_string(rel, MAX_ENTRY_UNCOMPRESSED as u64)?;
        let patches = parse_record_toml(&text, &named(rel))?;
        patches.iter().try_for_each(validate_patch_offline)?;
        Ok(patches)
    };
    let names = source.names("records", ".rec.toml", true)?;
    Ok(names.iter().map(|rel| (named(rel), read(rel))).collect())
}

/// What [`scan_records`] found.
#[derive(Clone, Debug, Default)]
pub struct RecordScan {
    pub files: usize,
    pub patches: usize,
    /// The fields that a mod changes after another mod.
    pub conflicts: Vec<ConflictDiagnostic>,
    /// The record files that the game cannot use.
    pub broken: Vec<BrokenRecords>,
}

/// A record file that the game cannot use.
#[derive(Clone, Debug)]
pub struct BrokenRecords {
    pub mod_id: String,
    /// The mod's ID and the path of the file inside the mod, or the ID alone
    /// when kjk cannot list the files.
    pub file: String,
    pub why: String,
}

/// Reads the record files of `solved_mods` without a game install, and finds
/// the fields that a mod changes after another mod. A file that the game
/// cannot use does not keep the others from being compared.
pub fn scan_records(game: Game, solved_mods: &[SolvedMod], sources: &ModSources) -> RecordScan {
    let mut scan = RecordScan::default();
    let mut tracker = ProvenanceTracker::default();
    for each in solved_mods {
        let id = &each.manifest.id;
        let files = (sources.get(&each.root))
            .and_then(|source| record_files(&source, |rel| format!("{id}/{rel}")))
            .unwrap_or_else(|why| vec![(id.clone(), Err(why))]);
        for (file, patches) in files {
            scan.files += 1;
            let of_game = patches.and_then(|patches| {
                let other = patches.iter().find(|patch| !patch.record.fits(game));
                match other {
                    None => Ok(patches),
                    Some(patch) => Err(RecordError::WrongGame {
                        mod_id: id.clone(),
                        record: Box::new(patch.record.clone()),
                        expected: game,
                    }
                    .to_string()),
                }
            });
            let patches = match of_game {
                Ok(patches) => patches,
                Err(why) => {
                    let mod_id = id.clone();
                    scan.broken.push(BrokenRecords { mod_id, file, why });
                    continue;
                }
            };
            for patch in patches {
                scan.patches += 1;
                if patch.record.is_content() {
                    tracker.record_content(id, &patch);
                    continue;
                }
                if patch.deleted {
                    tracker.record_delete(&patch.record, id, &patch.source_file);
                    continue;
                }
                tracker.record_revive_if_deleted(&patch.record, id, &patch.source_file);
                tracker.record_fields(&patch, id);
            }
        }
    }
    scan.conflicts = tracker.conflicts;
    scan
}

/// [`scan_records`], as the number of files, the number of patches and the
/// conflicts. The error names every file that the game cannot use.
pub fn scan_static_conflicts(
    expected_game: Game,
    solved_mods: &[SolvedMod],
) -> Result<(usize, usize, Vec<ConflictDiagnostic>), String> {
    let scan = scan_records(expected_game, solved_mods, &ModSources::default());
    if scan.broken.is_empty() {
        return Ok((scan.files, scan.patches, scan.conflicts));
    }
    let reasons: Vec<String> = scan.broken.into_iter().map(|broken| broken.why).collect();
    Err(reasons.join("\n"))
}

/// Reads a raw 2DA below synthetic `Rank::Rulebook` / `Rank::Rows` layers.
fn find_raw_location<'a>(
    base: &'a Resolver,
    resref: &str,
    restype: ResType,
) -> Option<&'a Location> {
    let key = (resref.to_ascii_lowercase(), restype);
    for layer in base
        .layers
        .iter()
        .rev()
        .filter(|layer| layer.rank < Rank::Rulebook)
    {
        if let Some(loc) = layer.resources.get(&key) {
            return Some(loc);
        }
        if layer.hidden.contains(&key) {
            return None;
        }
    }
    None
}

fn load_raw_twoda_opt(base: &Resolver, table: &str) -> Result<Option<TwoDa>, RecordError> {
    let Some(loc) = find_raw_location(base, table, ResType::TWO_DA) else {
        return Ok(None);
    };
    let bytes = loc.read().map_err(|err| {
        RecordError::Io(format!(
            "reading {table}.2da from {}: {err}",
            loc.path.display()
        ))
    })?;
    let parsed = TwoDa::parse(&bytes).map_err(|err| RecordError::Format {
        record: Box::new(RecordId::TwoDa {
            game: base.game,
            table: table.to_string(),
            label: "*".to_string(),
        }),
        detail: err.to_string(),
    })?;
    Ok(Some(parsed))
}

fn load_raw_twoda(base: &Resolver, table: &str) -> Result<TwoDaState, RecordError> {
    if let Some(tda) = load_raw_twoda_opt(base, table)? {
        let has_label_col = tda.column("label").is_some();
        return Ok(TwoDaState {
            table: tda,
            has_label_col,
            named_rows: BTreeMap::new(),
            tombstoned_rows: BTreeMap::new(),
        });
    }
    Ok(TwoDaState {
        table: TwoDa {
            columns: vec![b"label".to_vec()],
            row_labels: Vec::new(),
            cells: Vec::new(),
            column_separator: b'\t',
            row_separator: b'\t',
        },
        has_label_col: true,
        named_rows: BTreeMap::new(),
        tombstoned_rows: BTreeMap::new(),
    })
}

fn find_or_insert_twoda_col(tda: &mut TwoDa, col_lower: &str) -> usize {
    if let Some(idx) = tda.column(col_lower) {
        return idx;
    }
    tda.columns.push(col_lower.as_bytes().to_vec());
    for row in &mut tda.cells {
        row.push(b"****".to_vec());
    }
    tda.columns.len() - 1
}

fn find_twoda_row_in_table(tda: &TwoDa, label_lower: &str) -> Option<usize> {
    if let Some(label_col) = tda.column("label") {
        tda.cells.iter().enumerate().find_map(|(idx, row)| {
            let cell = row.get(label_col)?;
            let text = String::from_utf8_lossy(cell);
            text.trim().eq_ignore_ascii_case(label_lower).then_some(idx)
        })
    } else {
        label_lower
            .parse::<usize>()
            .ok()
            .filter(|&idx| idx < tda.cells.len())
    }
}

/// Resolves or appends a 2DA row for `label_lower`.
///
/// - On tables with a native `label` column, `<label>` always matches the
///   `label` column (so numeric strings like `"12"` match/append a row labelled
///   `"12"` rather than indexing row 12).
/// - On native `label`-less tables, we never synthesize a `label` column:
///   numeric strings `< row_count` keep addressing rows by index even after
///   named rows are inserted into `named_rows`.
/// - Tombstoned rows retain their `label -> row_idx` mapping in
///   `tombstoned_rows` so a second deletion reuses the blanked row and a later
///   edit revives it (restoring its `label` cell if applicable).
fn find_or_insert_twoda_row_state(
    state: &mut TwoDaState,
    label_lower: &str,
    deleting: bool,
) -> usize {
    if state.has_label_col {
        if let Some(idx) = state.tombstoned_rows.get(label_lower).copied() {
            if !deleting {
                state.tombstoned_rows.remove(label_lower);
                if let Some(label_col) = state.table.column("label") {
                    state.table.cells[idx][label_col] = label_lower.as_bytes().to_vec();
                }
            }
            return idx;
        }
        if let Some(existing) = find_twoda_row_in_table(&state.table, label_lower) {
            return existing;
        }
        let label_col = find_or_insert_twoda_col(&mut state.table, "label");
        let new_idx = state.table.cells.len();
        state
            .table
            .row_labels
            .push(new_idx.to_string().into_bytes());
        let mut row = vec![b"****".to_vec(); state.table.columns.len()];
        row[label_col] = label_lower.as_bytes().to_vec();
        state.table.cells.push(row);
        return new_idx;
    }

    if let Some(idx) = state.tombstoned_rows.get(label_lower).copied() {
        if !deleting {
            state.tombstoned_rows.remove(label_lower);
            if label_lower.parse::<usize>().ok() != Some(idx) {
                state.named_rows.insert(label_lower.to_string(), idx);
            }
        }
        return idx;
    }
    if let Some(idx) = state.named_rows.get(label_lower).copied() {
        return idx;
    }
    if let Ok(idx) = label_lower.parse::<usize>()
        && idx < state.table.cells.len()
    {
        return idx;
    }
    let new_idx = state.table.cells.len();
    state
        .table
        .row_labels
        .push(new_idx.to_string().into_bytes());
    state
        .table
        .cells
        .push(vec![b"****".to_vec(); state.table.columns.len()]);
    if !deleting {
        state.named_rows.insert(label_lower.to_string(), new_idx);
    }
    new_idx
}

fn resolve_twoda_row(
    patched: &BTreeMap<String, TwoDaState>,
    base: &Resolver,
    raw_cache: &mut BTreeMap<String, Option<TwoDa>>,
    table: &str,
    label: &str,
) -> Result<Option<usize>, RecordError> {
    if let Some(state) = patched.get(table) {
        if state.has_label_col {
            return Ok(find_twoda_row_in_table(&state.table, label));
        }
        if state.tombstoned_rows.contains_key(label) {
            return Ok(None);
        }
        if let Some(&idx) = state.named_rows.get(label) {
            return Ok(Some(idx));
        }
        if let Ok(idx) = label.parse::<usize>()
            && idx < state.table.cells.len()
            && !state.tombstoned_rows.values().any(|&r| r == idx)
        {
            return Ok(Some(idx));
        }
        return Ok(None);
    }
    if !raw_cache.contains_key(table) {
        raw_cache.insert(table.to_string(), load_raw_twoda_opt(base, table)?);
    }
    Ok(raw_cache
        .get(table)
        .and_then(|opt| opt.as_ref())
        .and_then(|tda| find_twoda_row_in_table(tda, label)))
}

pub(crate) fn scalar_to_twoda_bytes(val: &FieldValue) -> Option<Vec<u8>> {
    match val {
        FieldValue::Bool(b) => Some(if *b { b"1".to_vec() } else { b"0".to_vec() }),
        FieldValue::Int(i) => Some(i.to_string().into_bytes()),
        FieldValue::Float(f) => Some(f.to_string().into_bytes()),
        FieldValue::Str(s) => {
            if s.is_empty() {
                Some(b"****".to_vec())
            } else {
                Some(s.as_bytes().to_vec())
            }
        }
        FieldValue::RefRow { .. } | FieldValue::Array(_) | FieldValue::Table(_) => None,
    }
}

fn ensure_module_resolver(
    base: &Resolver,
    index: &DirIndex,
    module_resolvers: &mut BTreeMap<String, Resolver>,
    module: &str,
    mod_id: &str,
    file: &str,
    record: &RecordId,
) -> Result<(), RecordError> {
    if !module_resolvers.contains_key(module) {
        let mod_res = base
            .with_module(index, module)
            .map_err(|err| invalid_patch(mod_id, file, record, err.to_string()))?;
        module_resolvers.insert(module.to_string(), mod_res);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn load_raw_gff(
    base: &Resolver,
    index: &DirIndex,
    module_resolvers: &BTreeMap<String, Resolver>,
    module_owners_cache: &mut BTreeMap<ResType, BTreeMap<String, String>>,
    key: &GffKey,
    mod_id: &str,
    file: &str,
    record: &RecordId,
    kind: ResType,
) -> Result<Gff, RecordError> {
    let loc_bytes: Option<Vec<u8>> = match key {
        GffKey::Global(_, resref) => {
            if let Some(loc) = find_raw_location(base, resref, kind) {
                Some(
                    loc.read().map_err(|err| {
                        RecordError::Io(format!("{record}: reading base GFF: {err}"))
                    })?,
                )
            } else {
                let owners = module_owners_cache
                    .entry(kind)
                    .or_insert_with(|| base.module_owners(index, kind));
                if let Some(owner_module) = owners.get(resref) {
                    let ext = kind.extension().unwrap_or("gff");
                    return Err(invalid_patch(
                        mod_id,
                        file,
                        record,
                        format!(
                            "`{resref}.{ext}` is a module-only template (owned by `{owner_module}`) and cannot be patched via `override/`; use `{}:mod/{owner_module}/{ext}/{resref}` instead",
                            base.game.key()
                        ),
                    ));
                }
                None
            }
        }
        GffKey::Module(module, _, resref) => {
            let mod_res = module_resolvers
                .get(module)
                .expect("module resolver ensured before load_raw_gff");
            find_raw_location(mod_res, resref, kind)
                .map(|loc| loc.read())
                .transpose()
                .map_err(|err| RecordError::Io(format!("{record}: reading module GFF: {err}")))?
        }
    };

    if let Some(bytes) = loc_bytes {
        Gff::parse(&bytes).map_err(|err| RecordError::Format {
            record: Box::new(record.clone()),
            detail: err.to_string(),
        })
    } else {
        Ok(Gff {
            file_type: gff_file_type(kind).unwrap_or(*b"GFF "),
            root: GffStruct {
                id: u32::MAX,
                fields: Vec::new(),
            },
        })
    }
}

#[derive(Default)]
struct KeyedListChanges {
    added_keys: Vec<String>,
    removed_keys: Vec<String>,
}

/// The field that uniquely identifies entries of a struct list (compared
/// without case), when the list has one. For `global.jrl`'s `Categories` list,
/// each quest is keyed by its `Tag` (decision D24).
fn keyed_list_field(record: &RecordId, field_path: &str) -> Option<&'static str> {
    if matches!(
        record,
        RecordId::OverrideGff {
            kind: ResType::JRL,
            resref,
            ..
        } if resref.eq_ignore_ascii_case("global")
    ) && field_path.eq_ignore_ascii_case("Categories")
    {
        return Some("Tag");
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn apply_gff_op(
    root: &mut GffStruct,
    field_path: &str,
    op: &FieldOp,
    mod_id: &str,
    file: &str,
    record: &RecordId,
    twodas: &BTreeMap<String, TwoDaState>,
    base: &Resolver,
    raw_cache: &mut BTreeMap<String, Option<TwoDa>>,
) -> Result<KeyedListChanges, RecordError> {
    if field_path.is_empty() {
        return Err(invalid_patch(mod_id, file, record, "empty field path"));
    }
    let parts: Vec<&str> = field_path.split('.').collect();
    for seg in &parts {
        if *seg != "__struct_id" {
            validate_gff_label(seg, field_path)
                .map_err(|detail| invalid_patch(mod_id, file, record, detail))?;
        }
    }

    let (parents, leaf) = parts.split_at(parts.len() - 1);
    let leaf = leaf[0];
    let create_missing = !matches!(op, FieldOp::Clear);
    let Some(target_struct) = navigate_struct(root, parents, create_missing)
        .map_err(|detail| invalid_patch(mod_id, file, record, detail))?
    else {
        return Ok(KeyedListChanges::default());
    };

    match op {
        FieldOp::Clear => {
            target_struct
                .fields
                .retain(|f| !f.label.eq_ignore_ascii_case(leaf.as_bytes()));
            Ok(KeyedListChanges::default())
        }
        FieldOp::Set(val) => {
            let resolved = resolve_field_value(val, mod_id, file, record, twodas, base, raw_cache)?;
            set_struct_field(target_struct, leaf, &resolved)
                .map_err(|detail| invalid_patch(mod_id, file, record, detail))?;
            Ok(KeyedListChanges::default())
        }
        FieldOp::ListMut { add, remove } => {
            let mut resolved_remove = Vec::with_capacity(remove.len());
            for item in remove {
                resolved_remove.push(resolve_field_value(
                    item, mod_id, file, record, twodas, base, raw_cache,
                )?);
            }
            let mut resolved_add = Vec::with_capacity(add.len());
            for item in add {
                resolved_add.push(resolve_field_value(
                    item, mod_id, file, record, twodas, base, raw_cache,
                )?);
            }
            let key_field = keyed_list_field(record, field_path);
            mutate_struct_list(
                target_struct,
                leaf,
                &resolved_add,
                &resolved_remove,
                key_field,
            )
            .map_err(|detail| invalid_patch(mod_id, file, record, detail))
        }
    }
}

fn resolve_field_value(
    val: &FieldValue,
    mod_id: &str,
    file: &str,
    record: &RecordId,
    twodas: &BTreeMap<String, TwoDaState>,
    base: &Resolver,
    raw_cache: &mut BTreeMap<String, Option<TwoDa>>,
) -> Result<FieldValue, RecordError> {
    match val {
        FieldValue::RefRow { table, label } => {
            let row =
                resolve_twoda_row(twodas, base, raw_cache, table, label)?.ok_or_else(|| {
                    RecordError::UnresolvedRowRef {
                        mod_id: mod_id.to_string(),
                        file: file.to_string(),
                        record: Box::new(record.clone()),
                        table: table.clone(),
                        label: label.clone(),
                    }
                })?;
            Ok(FieldValue::Int(row as i64))
        }
        FieldValue::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(resolve_field_value(
                    item, mod_id, file, record, twodas, base, raw_cache,
                )?);
            }
            Ok(FieldValue::Array(out))
        }
        FieldValue::Table(map) => {
            let mut out = BTreeMap::new();
            for (k, v) in map {
                out.insert(
                    k.clone(),
                    resolve_field_value(v, mod_id, file, record, twodas, base, raw_cache)?,
                );
            }
            Ok(FieldValue::Table(out))
        }
        scalar => Ok(scalar.clone()),
    }
}

fn navigate_struct<'a>(
    mut current: &'a mut GffStruct,
    parents: &[&str],
    create_missing: bool,
) -> Result<Option<&'a mut GffStruct>, String> {
    for &seg in parents {
        validate_gff_label(seg, seg)?;
        let pos = current
            .fields
            .iter()
            .position(|f| f.label.eq_ignore_ascii_case(seg.as_bytes()));
        let idx = match pos {
            Some(idx) => idx,
            None if create_missing => {
                current.fields.push(GffField {
                    label: seg.as_bytes().to_vec(),
                    value: GffValue::Struct(Box::new(GffStruct {
                        id: 0,
                        fields: Vec::new(),
                    })),
                });
                current.fields.len() - 1
            }
            None => return Ok(None),
        };
        let GffValue::Struct(child) = &mut current.fields[idx].value else {
            return Err(format!("field `{seg}` is not a GFF struct"));
        };
        current = child;
    }
    Ok(Some(current))
}

fn set_struct_field(target: &mut GffStruct, label: &str, val: &FieldValue) -> Result<(), String> {
    if label == "__struct_id" {
        let FieldValue::Int(id) = val else {
            return Err("`__struct_id` must be an integer".to_string());
        };
        target.id = u32::try_from(*id).map_err(|_| format!("invalid `__struct_id`: {id}"))?;
        return Ok(());
    }
    validate_gff_label(label, label)?;
    if let Some(existing) = target
        .fields
        .iter_mut()
        .rev()
        .find(|f| f.label.eq_ignore_ascii_case(label.as_bytes()))
    {
        update_existing_gff_value(&mut existing.value, val, label)?;
        return Ok(());
    }
    target.fields.push(GffField {
        label: label.as_bytes().to_vec(),
        value: new_gff_value(val, label)?,
    });
    Ok(())
}

fn update_existing_gff_value(
    existing: &mut GffValue,
    val: &FieldValue,
    label: &str,
) -> Result<(), String> {
    match (existing, val) {
        (GffValue::Byte(dst), FieldValue::Bool(b)) => {
            *dst = u8::from(*b);
            Ok(())
        }
        (GffValue::Byte(dst), FieldValue::Int(i)) => {
            *dst = u8::try_from(*i).map_err(|_| format!("`{label}` out of u8 range: {i}"))?;
            Ok(())
        }
        (GffValue::Char(dst), FieldValue::Int(i)) => {
            *dst = i8::try_from(*i).map_err(|_| format!("`{label}` out of i8 range: {i}"))?;
            Ok(())
        }
        (GffValue::Word(dst), FieldValue::Int(i)) => {
            *dst = u16::try_from(*i).map_err(|_| format!("`{label}` out of u16 range: {i}"))?;
            Ok(())
        }
        (GffValue::Short(dst), FieldValue::Int(i)) => {
            *dst = i16::try_from(*i).map_err(|_| format!("`{label}` out of i16 range: {i}"))?;
            Ok(())
        }
        (GffValue::Dword(dst), FieldValue::Int(i)) => {
            *dst = u32::try_from(*i).map_err(|_| format!("`{label}` out of u32 range: {i}"))?;
            Ok(())
        }
        (GffValue::Int(dst), FieldValue::Int(i)) => {
            *dst = i32::try_from(*i).map_err(|_| format!("`{label}` out of i32 range: {i}"))?;
            Ok(())
        }
        (GffValue::Dword64(dst), FieldValue::Int(i)) => {
            *dst = u64::try_from(*i).map_err(|_| format!("`{label}` out of u64 range: {i}"))?;
            Ok(())
        }
        (GffValue::Int64(dst), FieldValue::Int(i)) => {
            *dst = *i;
            Ok(())
        }
        (GffValue::StrRef(dst), FieldValue::Int(i)) => {
            *dst = u32::try_from(*i).map_err(|_| format!("`{label}` out of strref range: {i}"))?;
            Ok(())
        }
        (GffValue::StrRef(dst), FieldValue::Table(map))
            if map.len() == 1 && map.contains_key("strref") =>
        {
            let table = table_to_locstring(map, label)?;
            *dst = table.strref;
            Ok(())
        }
        (GffValue::Float(bits), FieldValue::Float(f)) => {
            *bits = (*f as f32).to_bits();
            Ok(())
        }
        (GffValue::Float(bits), FieldValue::Int(i)) => {
            *bits = (*i as f32).to_bits();
            Ok(())
        }
        (GffValue::Double(bits), FieldValue::Float(f)) => {
            *bits = f.to_bits();
            Ok(())
        }
        (GffValue::Double(bits), FieldValue::Int(i)) => {
            *bits = (*i as f64).to_bits();
            Ok(())
        }
        (GffValue::String(bytes), FieldValue::Str(s)) => {
            *bytes = fmt_odyssey::written_bytes(s);
            Ok(())
        }
        (GffValue::ResRef(bytes), FieldValue::Str(s)) => {
            *bytes = s.as_bytes().to_vec();
            Ok(())
        }
        (GffValue::LocString(loc), FieldValue::Str(s)) => {
            loc.strings = vec![(0, fmt_odyssey::written_bytes(s))];
            Ok(())
        }
        (GffValue::LocString(loc), FieldValue::Table(map)) => {
            *loc = table_to_locstring(map, label)?;
            Ok(())
        }
        (GffValue::LocString(loc), FieldValue::Int(i)) => {
            loc.strref =
                u32::try_from(*i).map_err(|_| format!("`{label}` out of strref range: {i}"))?;
            loc.strings.clear();
            Ok(())
        }
        (GffValue::Struct(child), FieldValue::Table(map)) => {
            for (k, v) in map {
                set_struct_field(child, k, v)?;
            }
            Ok(())
        }
        (slot, FieldValue::Table(map))
            if map.contains_key("strref")
                && is_locstring_table(map)
                && !matches!(slot, GffValue::Struct(_)) =>
        {
            Err(format!(
                "`{label}` is not a localized string or a string reference, so it cannot name a talk-table line"
            ))
        }
        (slot, other) => {
            *slot = new_gff_value(other, label)?;
            Ok(())
        }
    }
}

fn new_gff_value(val: &FieldValue, label: &str) -> Result<GffValue, String> {
    match val {
        FieldValue::Bool(b) => Ok(GffValue::Byte(u8::from(*b))),
        FieldValue::Int(i) => {
            if *i >= 0 && *i <= i64::from(u16::MAX) {
                Ok(GffValue::Word(*i as u16))
            } else if *i >= 0 && *i <= i64::from(u32::MAX) {
                Ok(GffValue::Dword(*i as u32))
            } else if *i >= i64::from(i32::MIN) && *i <= i64::from(i32::MAX) {
                Ok(GffValue::Int(*i as i32))
            } else {
                Ok(GffValue::Int64(*i))
            }
        }
        FieldValue::Float(f) => Ok(GffValue::Float((*f as f32).to_bits())),
        FieldValue::Str(s) => Ok(GffValue::String(fmt_odyssey::written_bytes(s))),
        FieldValue::Array(items) => {
            let mut structs = Vec::with_capacity(items.len());
            for item in items {
                let FieldValue::Table(map) = item else {
                    return Err(format!("`{label}` list elements must be tables"));
                };
                structs.push(table_to_struct(map)?);
            }
            Ok(GffValue::List(structs))
        }
        FieldValue::Table(map) => {
            if is_locstring_table(map) {
                return Ok(GffValue::LocString(table_to_locstring(map, label)?));
            }
            Ok(GffValue::Struct(Box::new(table_to_struct(map)?)))
        }
        FieldValue::RefRow { table, label: row } => Err(format!(
            "`{label}` holds unresolved ref_row `{table}:{row}`"
        )),
    }
}

pub(crate) fn is_locstring_table(map: &BTreeMap<String, FieldValue>) -> bool {
    !map.is_empty() && map.keys().all(|k| matches!(k.as_str(), "strref" | "text"))
}

fn table_to_struct(map: &BTreeMap<String, FieldValue>) -> Result<GffStruct, String> {
    let mut s = GffStruct {
        id: 0,
        fields: Vec::new(),
    };
    for (k, v) in map {
        set_struct_field(&mut s, k, v)?;
    }
    Ok(s)
}

fn table_to_locstring(
    map: &BTreeMap<String, FieldValue>,
    label: &str,
) -> Result<LocString, String> {
    if map.is_empty() {
        return Err(format!("`{label}` LocString table cannot be empty"));
    }
    for k in map.keys() {
        if !matches!(k.as_str(), "strref" | "text") {
            return Err(format!(
                "`{label}` LocString table contains unexpected key `{k}` (expected only `strref` and/or `text`)"
            ));
        }
    }
    let strref = match map.get("strref") {
        None => u32::MAX,
        Some(FieldValue::Int(i)) => {
            u32::try_from(*i).map_err(|_| format!("`{label}.strref` out of u32 range: {i}"))?
        }
        Some(_) => return Err(format!("`{label}.strref` must be an integer")),
    };
    let mut strings = Vec::new();
    if let Some(text_val) = map.get("text") {
        let FieldValue::Str(s) = text_val else {
            return Err(format!("`{label}.text` must be a string"));
        };
        strings.push((0u32, fmt_odyssey::written_bytes(s)));
    }
    Ok(LocString { strref, strings })
}

fn mutate_struct_list(
    target: &mut GffStruct,
    label: &str,
    add: &[FieldValue],
    remove: &[FieldValue],
    key_field: Option<&str>,
) -> Result<KeyedListChanges, String> {
    validate_gff_label(label, label)?;
    let pos = target
        .fields
        .iter()
        .position(|f| f.label.eq_ignore_ascii_case(label.as_bytes()));
    let idx = match pos {
        Some(idx) => idx,
        None => {
            target.fields.push(GffField {
                label: label.as_bytes().to_vec(),
                value: GffValue::List(Vec::new()),
            });
            target.fields.len() - 1
        }
    };

    let GffValue::List(items) = &mut target.fields[idx].value else {
        return Err(format!("field `{label}` is not a GFF list"));
    };

    let mut changes = KeyedListChanges::default();
    for rem in remove {
        items.retain(|st| {
            let matched = match rem {
                FieldValue::Table(criteria) => struct_matches_criteria(st, criteria, key_field),
                scalar => struct_matches_scalar(st, scalar),
            };
            if matched
                && let Some(kf) = key_field
                && let Some(key) = st.resref(kf)
            {
                changes.removed_keys.push(key);
            }
            !matched
        });
    }

    for add_item in add {
        let FieldValue::Table(map) = add_item else {
            return Err(format!("list `{label}` `add` elements must be TOML tables"));
        };
        let added = table_to_struct(map)?;
        if let Some(kf) = key_field
            && let Some(key) = added.resref(kf)
        {
            if let Some(first) = items
                .iter()
                .position(|st| st.resref(kf).as_deref() == Some(key.as_str()))
            {
                items[first] = added;
                let mut i = first + 1;
                while i < items.len() {
                    if items[i].resref(kf).as_deref() == Some(key.as_str()) {
                        items.remove(i);
                    } else {
                        i += 1;
                    }
                }
            } else {
                items.push(added);
            }
            changes.added_keys.push(key);
        } else {
            items.push(added);
        }
    }

    Ok(changes)
}

fn struct_matches_criteria(
    st: &GffStruct,
    criteria: &BTreeMap<String, FieldValue>,
    key_field: Option<&str>,
) -> bool {
    if criteria.is_empty() {
        return false;
    }
    criteria.iter().all(|(k, expected)| {
        let case_insensitive = key_field.is_some_and(|kf| k.eq_ignore_ascii_case(kf));
        st.fields
            .iter()
            .rfind(|f| f.label.eq_ignore_ascii_case(k.as_bytes()))
            .is_some_and(|f| {
                if case_insensitive && let FieldValue::Str(s) = expected {
                    f.value
                        .resref()
                        .is_some_and(|got| got.eq_ignore_ascii_case(s.trim()))
                } else {
                    gff_value_equals(&f.value, expected)
                }
            })
    })
}

fn struct_matches_scalar(st: &GffStruct, expected: &FieldValue) -> bool {
    st.fields.len() == 1 && gff_value_equals(&st.fields[0].value, expected)
}

fn gff_value_equals(val: &GffValue, expected: &FieldValue) -> bool {
    match (val, expected) {
        (v, FieldValue::Bool(b)) => v.int() == Some(i64::from(*b)),
        (v, FieldValue::Int(i)) => v.int() == Some(*i),
        (GffValue::Float(bits), FieldValue::Float(f)) => (*f as f32).to_bits() == *bits,
        (GffValue::Double(bits), FieldValue::Float(f)) => f.to_bits() == *bits,
        (GffValue::String(bytes), FieldValue::Str(s)) => bytes == &fmt_odyssey::written_bytes(s),
        (GffValue::ResRef(bytes), FieldValue::Str(s)) => bytes == s.as_bytes(),
        (GffValue::LocString(loc), FieldValue::Str(s)) => {
            let encoded = fmt_odyssey::written_bytes(s);
            loc.strings.iter().any(|(_, text)| text == &encoded)
        }
        _ => false,
    }
}
