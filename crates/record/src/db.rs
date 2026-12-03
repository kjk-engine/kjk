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
use vfs::resolver::{Layer, Location, Rank, ResKey, Resolver};
use vfs::{DirIndex, Game};

use crate::id::{RecordId, gff_file_type};
use crate::patch::{FieldOp, FieldValue, RecordPatch, parse_record_file};
use crate::solver::SolvedMod;

/// Mod & source file provenance of the winning write to one record field.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FieldOrigin {
    pub mod_id: String,
    pub file: String,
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
}

impl fmt::Display for RecordError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RecordError::Io(msg) => write!(f, "record I/O error: {msg}"),
            RecordError::Parse(msg) => write!(f, "record parse error: {msg}"),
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
}

struct PendingTwoDaRef {
    mod_id: String,
    file: String,
    record: RecordId,
    table: String,
    row_idx: usize,
    col_idx: usize,
    target_table: String,
    target_label: String,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum GffKey {
    Global(ResType, String),
    Module(String, ResType, String),
}

impl RecordDB {
    /// Scans `records/*.rec.toml` from `mods` in solved order and builds a merged [`RecordDB`].
    pub fn build(
        game: Game,
        index: &DirIndex,
        base: &Resolver,
        mods: &[SolvedMod],
    ) -> Result<Self, RecordError> {
        let mut loaded: Vec<(String, Vec<RecordPatch>)> = Vec::new();
        for m in mods {
            let records_dir = m.root.join("records");
            if !records_dir.is_dir() {
                continue;
            }
            let files = collect_rec_files(&records_dir, &records_dir)?;
            let mut mod_patches = Vec::new();
            for (rel, full_path) in files {
                let display = format!("{}/records/{rel}", m.manifest.id);
                let mut parsed =
                    parse_record_file(&full_path, &display).map_err(RecordError::Parse)?;
                mod_patches.append(&mut parsed);
            }
            if !mod_patches.is_empty() {
                loaded.push((m.manifest.id.clone(), mod_patches));
            }
        }
        Self::build_from_patches(game, index, base, mods, &loaded)
    }

    /// Merges already-parsed `(mod_id, patches)` sets in order against `base`.
    pub fn build_from_patches(
        game: Game,
        index: &DirIndex,
        base: &Resolver,
        solved_mods: &[SolvedMod],
        mod_patches: &[(String, Vec<RecordPatch>)],
    ) -> Result<Self, RecordError> {
        let mut twodas: BTreeMap<String, TwoDa> = BTreeMap::new();
        let mut gffs: BTreeMap<GffKey, Option<Gff>> = BTreeMap::new();
        let mut module_resolvers: BTreeMap<String, Resolver> = BTreeMap::new();
        let mut raw_twoda_cache: BTreeMap<String, Option<TwoDa>> = BTreeMap::new();
        let mut deleted_records: BTreeSet<RecordId> = BTreeSet::new();
        let mut provenance: BTreeMap<(RecordId, String), FieldOrigin> = BTreeMap::new();
        let mut conflicts: Vec<ConflictDiagnostic> = Vec::new();
        let mut pending_twoda_refs: Vec<PendingTwoDaRef> = Vec::new();

        // Validate game alignment first.
        for (mod_id, patches) in mod_patches {
            for patch in patches {
                if patch.record.game() != game {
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
                let tda = twodas.get_mut(table).expect("inserted above");
                let row_idx = find_or_insert_twoda_row(tda, label);

                if patch.deleted {
                    record_origin(
                        &mut provenance,
                        &mut conflicts,
                        &patch.record,
                        "(row)",
                        mod_id,
                        &patch.source_file,
                    );
                    if let Some(cells) = tda.cells.get_mut(row_idx) {
                        for cell in cells {
                            *cell = b"****".to_vec();
                        }
                    }
                    deleted_records.insert(patch.record.clone());
                    continue;
                }
                deleted_records.remove(&patch.record);

                for (col_name, op) in &patch.fields {
                    let col_lower = col_name.to_ascii_lowercase();
                    record_origin(
                        &mut provenance,
                        &mut conflicts,
                        &patch.record,
                        &col_lower,
                        mod_id,
                        &patch.source_file,
                    );
                    let col_idx = find_or_insert_twoda_col(tda, &col_lower);
                    match op {
                        FieldOp::Clear => {
                            tda.cells[row_idx][col_idx] = b"****".to_vec();
                        }
                        FieldOp::ListMut { .. } => {
                            return Err(RecordError::InvalidPatch {
                                mod_id: mod_id.clone(),
                                file: patch.source_file.clone(),
                                record: Box::new(patch.record.clone()),
                                detail: format!(
                                    "column `{col_name}`: list operations (`add`/`remove`) are not valid for 2DA cells"
                                ),
                            });
                        }
                        FieldOp::Set(FieldValue::RefRow {
                            table: target_table,
                            label: target_label,
                        }) => {
                            pending_twoda_refs.push(PendingTwoDaRef {
                                mod_id: mod_id.clone(),
                                file: patch.source_file.clone(),
                                record: patch.record.clone(),
                                table: table.clone(),
                                row_idx,
                                col_idx,
                                target_table: target_table.clone(),
                                target_label: target_label.clone(),
                            });
                        }
                        FieldOp::Set(val) => {
                            let bytes = scalar_to_twoda_bytes(val).ok_or_else(|| {
                                RecordError::InvalidPatch {
                                    mod_id: mod_id.clone(),
                                    file: patch.source_file.clone(),
                                    record: Box::new(patch.record.clone()),
                                    detail: format!(
                                        "column `{col_name}` requires scalar 2DA cell value"
                                    ),
                                }
                            })?;
                            tda.cells[row_idx][col_idx] = bytes;
                        }
                    }
                }
            }
        }

        // Stage 2: Resolve all queued 2DA `{ ref_row = "<table>:<label>" }` references.
        for pending in pending_twoda_refs {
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
            let tda = twodas.get_mut(&pending.table).expect("patched table");
            tda.cells[pending.row_idx][pending.col_idx] = resolved.to_string().into_bytes();
        }

        // Stage 3: Merge GFF records in solved mod order, resolving `{ ref_row }` directly
        // against Stage 2's finalized 2DA tables so list additions/removals never shift targets.
        for (mod_id, patches) in mod_patches {
            for patch in patches {
                let (key, kind) = match &patch.record {
                    RecordId::TwoDa { .. } => continue,
                    RecordId::OverrideGff { kind, resref, .. } => {
                        (GffKey::Global(*kind, resref.clone()), *kind)
                    }
                    RecordId::ModuleGff {
                        module,
                        kind,
                        resref,
                        ..
                    } => (GffKey::Module(module.clone(), *kind, resref.clone()), *kind),
                };

                if patch.deleted {
                    record_origin(
                        &mut provenance,
                        &mut conflicts,
                        &patch.record,
                        "(record)",
                        mod_id,
                        &patch.source_file,
                    );
                    gffs.insert(key, None);
                    deleted_records.insert(patch.record.clone());
                    continue;
                }
                deleted_records.remove(&patch.record);

                if !matches!(gffs.get(&key), Some(Some(_))) {
                    let loaded = load_raw_gff(
                        base,
                        index,
                        &mut module_resolvers,
                        &key,
                        &patch.record,
                        kind,
                    )?;
                    gffs.insert(key.clone(), Some(loaded));
                }

                let mut gff = gffs
                    .get_mut(&key)
                    .and_then(|opt| opt.take())
                    .expect("loaded GFF above");

                for (field_key, op) in &patch.fields {
                    let field_lower = field_key.to_ascii_lowercase();
                    record_origin(
                        &mut provenance,
                        &mut conflicts,
                        &patch.record,
                        &field_lower,
                        mod_id,
                        &patch.source_file,
                    );
                    apply_gff_op(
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
                }

                gffs.insert(key, Some(gff));
            }
        }

        let mut global_resources: BTreeMap<ResKey, Arc<[u8]>> = BTreeMap::new();
        let mut module_resources: BTreeMap<String, BTreeMap<ResKey, Arc<[u8]>>> = BTreeMap::new();

        for (table, tda) in twodas {
            let bytes: Arc<[u8]> = tda.write().into();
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

        Ok(Self {
            game,
            solved_mods: solved_mods.to_vec(),
            global_resources,
            module_resources,
            deleted_records,
            provenance,
            conflicts,
        })
    }

    /// Returns whether no merged resources or tombstones exist.
    pub fn is_empty(&self) -> bool {
        self.global_resources.is_empty()
            && self.module_resources.is_empty()
            && self.deleted_records.is_empty()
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
    /// 2DA tables and override GFF resources (`None` if empty).
    pub fn global_layer(&self) -> Option<Layer> {
        layer_from_map("records", &self.global_resources)
    }

    /// Synthesizes a virtual module `vfs::resolver::Layer` holding module-scoped
    /// GFF overrides for `module` (`None` if `module` has no record overrides).
    pub fn module_layer(&self, module: &str) -> Option<Layer> {
        let key = module.to_ascii_lowercase();
        let map = self.module_resources.get(&key)?;
        layer_from_map(&format!("records/mod/{key}"), map)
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
        *hasher.finalize().as_bytes()
    }
}

fn layer_from_map(name: &str, map: &BTreeMap<ResKey, Arc<[u8]>>) -> Option<Layer> {
    if map.is_empty() {
        return None;
    }
    let mut resources = BTreeMap::new();
    for ((resref, restype), bytes) in map {
        let ext = restype.extension().unwrap_or("bin");
        resources.insert(
            (resref.clone(), *restype),
            Location {
                path: PathBuf::from(format!("{name}/{resref}.{ext}")),
                offset: 0,
                size: bytes.len() as u64,
                held: Some(bytes.clone()),
            },
        );
    }
    Some(Layer {
        name: name.to_string(),
        rank: Rank::Directory,
        resources,
    })
}

fn collect_rec_files(root: &Path, dir: &Path) -> Result<Vec<(String, PathBuf)>, RecordError> {
    let mut out = Vec::new();
    let entries = fs::read_dir(dir)
        .map_err(|err| RecordError::Io(format!("reading records dir {}: {err}", dir.display())))?;
    for entry in entries {
        let entry = entry.map_err(|err| {
            RecordError::Io(format!("reading records entry in {}: {err}", dir.display()))
        })?;
        let path = entry.path();
        if path.is_dir() {
            out.extend(collect_rec_files(root, &path)?);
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
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

fn record_origin(
    provenance: &mut BTreeMap<(RecordId, String), FieldOrigin>,
    conflicts: &mut Vec<ConflictDiagnostic>,
    record: &RecordId,
    field: &str,
    mod_id: &str,
    file: &str,
) {
    let key = (record.clone(), field.to_string());
    if let Some(prev) = provenance.get(&key)
        && prev.mod_id != mod_id
    {
        conflicts.push(ConflictDiagnostic {
            record: record.clone(),
            field: field.to_string(),
            winner_mod: mod_id.to_string(),
            winner_file: file.to_string(),
            previous_mod: prev.mod_id.clone(),
            previous_file: prev.file.clone(),
        });
    }
    provenance.insert(
        key,
        FieldOrigin {
            mod_id: mod_id.to_string(),
            file: file.to_string(),
        },
    );
}

/// Reads a raw 2DA below synthetic `Rank::Rulebook` / `Rank::Rows` layers.
fn find_raw_location<'a>(
    base: &'a Resolver,
    resref: &str,
    restype: ResType,
) -> Option<&'a Location> {
    let key = (resref.to_ascii_lowercase(), restype);
    base.layers
        .iter()
        .rev()
        .filter(|layer| layer.rank < Rank::Rulebook)
        .find_map(|layer| layer.resources.get(&key))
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

fn load_raw_twoda(base: &Resolver, table: &str) -> Result<TwoDa, RecordError> {
    if let Some(tda) = load_raw_twoda_opt(base, table)? {
        return Ok(tda);
    }
    Ok(TwoDa {
        columns: vec![b"label".to_vec()],
        row_labels: Vec::new(),
        cells: Vec::new(),
        column_separator: b'\t',
        row_separator: b'\t',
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

fn find_twoda_row(tda: &TwoDa, label_lower: &str) -> Option<usize> {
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

fn find_or_insert_twoda_row(tda: &mut TwoDa, label_lower: &str) -> usize {
    if let Some(existing) = find_twoda_row(tda, label_lower) {
        return existing;
    }
    let label_col = find_or_insert_twoda_col(tda, "label");
    let new_idx = tda.cells.len();
    tda.row_labels.push(new_idx.to_string().into_bytes());
    let mut row = vec![b"****".to_vec(); tda.columns.len()];
    row[label_col] = label_lower.as_bytes().to_vec();
    tda.cells.push(row);
    new_idx
}

fn resolve_twoda_row(
    patched: &BTreeMap<String, TwoDa>,
    base: &Resolver,
    raw_cache: &mut BTreeMap<String, Option<TwoDa>>,
    table: &str,
    label: &str,
) -> Result<Option<usize>, RecordError> {
    if let Some(tda) = patched.get(table) {
        return Ok(find_twoda_row(tda, label));
    }
    if !raw_cache.contains_key(table) {
        raw_cache.insert(table.to_string(), load_raw_twoda_opt(base, table)?);
    }
    Ok(raw_cache
        .get(table)
        .and_then(|opt| opt.as_ref())
        .and_then(|tda| find_twoda_row(tda, label)))
}

fn scalar_to_twoda_bytes(val: &FieldValue) -> Option<Vec<u8>> {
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

fn load_raw_gff(
    base: &Resolver,
    index: &DirIndex,
    module_resolvers: &mut BTreeMap<String, Resolver>,
    key: &GffKey,
    record: &RecordId,
    kind: ResType,
) -> Result<Gff, RecordError> {
    let loc_bytes: Option<Vec<u8>> = match key {
        GffKey::Global(_, resref) => find_raw_location(base, resref, kind)
            .map(|loc| loc.read())
            .transpose()
            .map_err(|err| RecordError::Io(format!("{record}: reading base GFF: {err}")))?,
        GffKey::Module(module, _, resref) => {
            if !module_resolvers.contains_key(module)
                && let Ok(mod_res) = base.with_module(index, module)
            {
                module_resolvers.insert(module.clone(), mod_res);
            }
            if let Some(mod_res) = module_resolvers.get(module) {
                find_raw_location(mod_res, resref, kind)
                    .map(|loc| loc.read())
                    .transpose()
                    .map_err(|err| {
                        RecordError::Io(format!("{record}: reading module GFF: {err}"))
                    })?
            } else {
                None
            }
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

#[allow(clippy::too_many_arguments)]
fn apply_gff_op(
    root: &mut GffStruct,
    field_path: &str,
    op: &FieldOp,
    mod_id: &str,
    file: &str,
    record: &RecordId,
    twodas: &BTreeMap<String, TwoDa>,
    base: &Resolver,
    raw_cache: &mut BTreeMap<String, Option<TwoDa>>,
) -> Result<(), RecordError> {
    let parts: Vec<&str> = field_path.split('.').filter(|p| !p.is_empty()).collect();
    if parts.is_empty() {
        return Err(RecordError::InvalidPatch {
            mod_id: mod_id.to_string(),
            file: file.to_string(),
            record: Box::new(record.clone()),
            detail: "empty field path".to_string(),
        });
    }

    let (parents, leaf) = parts.split_at(parts.len() - 1);
    let leaf = leaf[0];
    let create_missing = !matches!(op, FieldOp::Clear);
    let Some(target_struct) = navigate_struct(root, parents, create_missing).map_err(|detail| {
        RecordError::InvalidPatch {
            mod_id: mod_id.to_string(),
            file: file.to_string(),
            record: Box::new(record.clone()),
            detail,
        }
    })?
    else {
        return Ok(());
    };

    match op {
        FieldOp::Clear => {
            target_struct
                .fields
                .retain(|f| !f.label.eq_ignore_ascii_case(leaf.as_bytes()));
            Ok(())
        }
        FieldOp::Set(val) => {
            let resolved = resolve_field_value(val, mod_id, file, record, twodas, base, raw_cache)?;
            set_struct_field(target_struct, leaf, &resolved).map_err(|detail| {
                RecordError::InvalidPatch {
                    mod_id: mod_id.to_string(),
                    file: file.to_string(),
                    record: Box::new(record.clone()),
                    detail,
                }
            })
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
            mutate_struct_list(target_struct, leaf, &resolved_add, &resolved_remove).map_err(
                |detail| RecordError::InvalidPatch {
                    mod_id: mod_id.to_string(),
                    file: file.to_string(),
                    record: Box::new(record.clone()),
                    detail,
                },
            )
        }
    }
}

fn resolve_field_value(
    val: &FieldValue,
    mod_id: &str,
    file: &str,
    record: &RecordId,
    twodas: &BTreeMap<String, TwoDa>,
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
            *bytes = s.as_bytes().to_vec();
            Ok(())
        }
        (GffValue::ResRef(bytes), FieldValue::Str(s)) => {
            *bytes = s.as_bytes().to_vec();
            Ok(())
        }
        (GffValue::LocString(loc), FieldValue::Str(s)) => {
            loc.strings = vec![(0, s.as_bytes().to_vec())];
            Ok(())
        }
        (GffValue::LocString(loc), FieldValue::Table(map)) => {
            *loc = table_to_locstring(map, label)?;
            Ok(())
        }
        (GffValue::Struct(child), FieldValue::Table(map)) => {
            for (k, v) in map {
                set_struct_field(child, k, v)?;
            }
            Ok(())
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
        FieldValue::Str(s) => Ok(GffValue::String(s.as_bytes().to_vec())),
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
            if map.contains_key("strref") || (map.contains_key("text") && map.len() <= 2) {
                return Ok(GffValue::LocString(table_to_locstring(map, label)?));
            }
            Ok(GffValue::Struct(Box::new(table_to_struct(map)?)))
        }
        FieldValue::RefRow { table, label: row } => Err(format!(
            "`{label}` holds unresolved ref_row `{table}:{row}`"
        )),
    }
}

fn table_to_struct(map: &BTreeMap<String, FieldValue>) -> Result<GffStruct, String> {
    let mut s = GffStruct {
        id: 0,
        fields: Vec::new(),
    };
    for (k, v) in map {
        if k == "__struct_id" {
            let FieldValue::Int(id) = v else {
                return Err("`__struct_id` must be an integer".to_string());
            };
            s.id = u32::try_from(*id).map_err(|_| format!("invalid `__struct_id`: {id}"))?;
            continue;
        }
        set_struct_field(&mut s, k, v)?;
    }
    Ok(s)
}

fn table_to_locstring(
    map: &BTreeMap<String, FieldValue>,
    label: &str,
) -> Result<LocString, String> {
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
        strings.push((0u32, s.as_bytes().to_vec()));
    }
    Ok(LocString { strref, strings })
}

fn mutate_struct_list(
    target: &mut GffStruct,
    label: &str,
    add: &[FieldValue],
    remove: &[FieldValue],
) -> Result<(), String> {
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

    for rem in remove {
        match rem {
            FieldValue::Table(criteria) => {
                items.retain(|st| !struct_matches_criteria(st, criteria));
            }
            scalar => {
                items.retain(|st| !struct_matches_scalar(st, scalar));
            }
        }
    }

    for add_item in add {
        let FieldValue::Table(map) = add_item else {
            return Err(format!("list `{label}` `add` elements must be TOML tables"));
        };
        items.push(table_to_struct(map)?);
    }

    Ok(())
}

fn struct_matches_criteria(st: &GffStruct, criteria: &BTreeMap<String, FieldValue>) -> bool {
    if criteria.is_empty() {
        return false;
    }
    criteria.iter().all(|(k, expected)| {
        st.fields
            .iter()
            .rfind(|f| f.label.eq_ignore_ascii_case(k.as_bytes()))
            .is_some_and(|f| gff_value_equals(&f.value, expected))
    })
}

fn struct_matches_scalar(st: &GffStruct, expected: &FieldValue) -> bool {
    st.fields.len() == 1 && gff_value_equals(&st.fields[0].value, expected)
}

fn gff_value_equals(val: &GffValue, expected: &FieldValue) -> bool {
    match (val, expected) {
        (v, FieldValue::Bool(b)) => v.int() == Some(i64::from(*b)),
        (v, FieldValue::Int(i)) => v.int() == Some(*i),
        (GffValue::String(bytes) | GffValue::ResRef(bytes), FieldValue::Str(s)) => {
            bytes == s.as_bytes()
        }
        (GffValue::LocString(loc), FieldValue::Str(s)) => {
            loc.strings.iter().any(|(_, text)| text == s.as_bytes())
        }
        _ => false,
    }
}
