use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use fmt_odyssey::erf::{Erf, ErfKind};
use fmt_odyssey::gff::{Gff, GffField, GffStruct, GffValue, LocString};
use fmt_odyssey::rim::Rim;
use fmt_odyssey::ssf::Ssf;
use fmt_odyssey::text::{code_page, code_page_bytes};
use fmt_odyssey::tlk::Tlk;
use fmt_odyssey::twoda::TwoDa;
use fmt_odyssey::{ArchiveEntry, ResType};
use script_ncs::Catalog;
use script_ncs::compile::{compile_items, defines_entry, items as script_items};
use serde::{Deserialize, Serialize};
use vfs::profile::ProfileMount;
use vfs::resolver::{Rank, Resolver};
use vfs::{DirIndex, Game};

use crate::PatchError;
use crate::ini::{
    ArchiveTargetKind, DestTarget, IniDoc, IniSection, NamespaceSelector, ResolvedNamespace,
    normalize_rel_path, parse_bool, safe_join_under, select_namespace,
};
use crate::tokens::{TokenEnv, eval_high, is_high_token, parse_u32_radix, parse_usize_radix};

const MAX_GFF_DEPTH: usize = 64;

/// Read-only view of the base game installation used during virtual patching.
pub struct BaseWorld<'a> {
    pub index: &'a DirIndex,
    pub resolver: &'a Resolver,
    pub mount: Option<&'a ProfileMount>,
}

/// One mod entry in an ordered virtual patch chain.
#[derive(Debug, Clone, Copy)]
pub struct ModStep<'a> {
    pub mod_root: &'a Path,
    pub selector: Option<NamespaceSelector<'a>>,
}

/// Execution summary and optional diagnostic artifacts returned by virtual patching.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatchReport {
    pub mods_applied: Vec<String>,
    pub files_written: BTreeMap<String, usize>,
    pub skipped_existing: Vec<String>,
    pub tlk_appended: usize,
    pub tlk_modified: usize,
    pub log_level: u8,
    pub plaintext_log: Option<String>,
    pub processed_scripts: BTreeMap<String, String>,
    /// The loose files that the patcher wrote from the mod's own copy, by
    /// their path in the output. An [InstallList] file and a compiled script
    /// are such files, and so is a file that a list replaces before it edits
    /// it. The patcher built every other file that it wrote on the copy that
    /// the install and the earlier mods have, so their changes stay in it.
    pub whole_files: BTreeSet<String>,
}

/// Complete virtual overlay output produced without mutating `install_root` or `tslpatchdata`.
#[derive(Debug, Clone, Default)]
pub struct VirtualPatchOutput {
    pub files: BTreeMap<String, Vec<u8>>,
    pub report: PatchReport,
}

impl VirtualPatchOutput {
    /// Writes all materialized virtual files to `out_dir` atomically.
    pub fn materialize(&self, out_dir: &Path) -> Result<(), PatchError> {
        for (rel, bytes) in &self.files {
            let target = safe_join_under(out_dir, rel)?;
            store::write_atomically(&target, bytes).map_err(|source| PatchError::Io {
                context: format!("writing virtual file {}", target.display()),
                source,
            })?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone)]
struct VirtualArchive {
    kind: ArchiveTargetKind,
    entries: Vec<(String, ResType, Vec<u8>)>,
}

fn slice_archive_entries(
    archive_path: &str,
    bytes: &[u8],
    entries: Vec<ArchiveEntry>,
) -> Result<Vec<(String, ResType, Vec<u8>)>, PatchError> {
    let mut out = Vec::with_capacity(entries.len());
    for entry in entries {
        let start = entry.offset as usize;
        let end =
            start
                .checked_add(entry.size as usize)
                .ok_or_else(|| PatchError::ArchiveWrite {
                    archive: archive_path.to_string(),
                    detail: "entry offset overflow".to_string(),
                })?;
        let slice = bytes
            .get(start..end)
            .ok_or_else(|| PatchError::ArchiveWrite {
                archive: archive_path.to_string(),
                detail: format!("entry {}.{} out of bounds", entry.resref, entry.restype),
            })?;
        out.push((entry.resref, entry.restype, slice.to_vec()));
    }
    Ok(out)
}

impl VirtualArchive {
    fn from_bytes(
        kind: ArchiveTargetKind,
        archive_path: &str,
        bytes: &[u8],
    ) -> Result<Self, PatchError> {
        match kind {
            ArchiveTargetKind::Erf(_) => {
                let erf = Erf::parse(bytes).map_err(|source| PatchError::Format {
                    context: format!("parsing ERF archive {archive_path:?}"),
                    source,
                })?;
                let actual_kind = erf.kind;
                let entries = slice_archive_entries(archive_path, bytes, erf.entries)?;
                Ok(VirtualArchive {
                    kind: ArchiveTargetKind::Erf(actual_kind),
                    entries,
                })
            }
            ArchiveTargetKind::Rim => {
                let rim = Rim::parse(bytes).map_err(|source| PatchError::Format {
                    context: format!("parsing RIM archive {archive_path:?}"),
                    source,
                })?;
                let entries = slice_archive_entries(archive_path, bytes, rim.entries)?;
                Ok(VirtualArchive { kind, entries })
            }
        }
    }

    fn get(&self, resref: &str, restype: ResType) -> Option<&[u8]> {
        self.entries
            .iter()
            .find(|(r, t, _)| r.eq_ignore_ascii_case(resref) && *t == restype)
            .map(|(_, _, b)| b.as_slice())
    }

    fn upsert(
        &mut self,
        resref: &str,
        restype: ResType,
        data: Vec<u8>,
        replace: bool,
    ) -> Result<bool, PatchError> {
        validate_resref(resref)?;
        let lower = resref.to_ascii_lowercase();
        if let Some((_, _, existing)) = self
            .entries
            .iter_mut()
            .find(|(r, t, _)| r.eq_ignore_ascii_case(&lower) && *t == restype)
        {
            if replace {
                *existing = data;
                return Ok(true);
            }
            return Ok(false);
        }
        self.entries.push((lower, restype, data));
        Ok(true)
    }

    fn write_bytes(&self, archive_path: &str) -> Result<Vec<u8>, PatchError> {
        match self.kind {
            ArchiveTargetKind::Erf(kind) => fmt_odyssey::erf::write(kind, &self.entries),
            ArchiveTargetKind::Rim => fmt_odyssey::rim::write(&self.entries),
        }
        .map_err(|detail| PatchError::ArchiveWrite {
            archive: archive_path.to_string(),
            detail,
        })
    }
}

struct VirtualState {
    files: BTreeMap<String, Vec<u8>>,
    archives: BTreeMap<String, VirtualArchive>,
    ro_archive_cache: BTreeMap<String, Option<VirtualArchive>>,
    tlk: Option<Tlk>,
    tlk_dirty: bool,
    report: PatchReport,
    log_lines: Vec<String>,
    want_log: bool,
}

impl VirtualState {
    fn new() -> Self {
        Self {
            files: BTreeMap::new(),
            archives: BTreeMap::new(),
            ro_archive_cache: BTreeMap::new(),
            tlk: None,
            tlk_dirty: false,
            report: PatchReport::default(),
            log_lines: Vec::new(),
            want_log: false,
        }
    }

    fn log(&mut self, msg: impl Into<String>) {
        if self.want_log {
            self.log_lines.push(msg.into());
        }
    }

    fn ensure_tlk(&mut self, base: &BaseWorld<'_>) -> Result<&mut Tlk, PatchError> {
        if self.tlk.is_none() {
            let loaded = if let Some(bytes) = self.files.get("dialog.tlk") {
                Tlk::parse(bytes).map_err(|source| PatchError::Format {
                    context: "parsing virtual dialog.tlk".to_string(),
                    source,
                })?
            } else if let Some(bytes) = read_mount_file(base, "dialog.tlk")? {
                Tlk::parse(&bytes).map_err(|source| PatchError::Format {
                    context: "parsing profile dialog.tlk".to_string(),
                    source,
                })?
            } else if let Some(found) = find_in_resolver_ranks(
                base.resolver,
                "dialog",
                ResType::TLK,
                Rank::Directory,
                Rank::Directory,
                false,
            ) {
                let bytes = found.read().map_err(|source| PatchError::Io {
                    context: "reading profile dialog.tlk".to_string(),
                    source,
                })?;
                Tlk::parse(&bytes).map_err(|source| PatchError::Format {
                    context: "parsing profile dialog.tlk".to_string(),
                    source,
                })?
            } else if let Some(base_tlk) = base.resolver.talk.get() {
                (*base_tlk).clone()
            } else {
                Tlk {
                    language: 0,
                    entries: Vec::new(),
                    lent: BTreeMap::new(),
                }
            };
            self.tlk = Some(loaded);
        }
        Ok(self.tlk.as_mut().expect("tlk initialized"))
    }

    fn read_seed_archive_bytes(
        &self,
        base: &BaseWorld<'_>,
        seed_path: &str,
    ) -> Result<Option<Vec<u8>>, PatchError> {
        if let Some(arch) = self.archives.get(seed_path) {
            return arch.write_bytes(seed_path).map(Some);
        }
        if let Some(bytes) = self.files.get(seed_path) {
            return Ok(Some(bytes.clone()));
        }
        if let Some(bytes) = read_mount_file(base, seed_path)? {
            return Ok(Some(bytes));
        }
        if let Some(copy) = base.index.copies(seed_path).last() {
            let bytes = fs::read(copy.path).map_err(|source| PatchError::Io {
                context: format!("reading seed archive {}", copy.path.display()),
                source,
            })?;
            return Ok(Some(bytes));
        }
        Ok(None)
    }

    fn load_archive_from_sources(
        &self,
        base: &BaseWorld<'_>,
        archive_path: &str,
        kind: ArchiveTargetKind,
    ) -> Result<Option<VirtualArchive>, PatchError> {
        if let Some(bytes) = self.files.get(archive_path) {
            return VirtualArchive::from_bytes(kind, archive_path, bytes).map(Some);
        }
        if let Some(bytes) = read_mount_file(base, archive_path)? {
            return VirtualArchive::from_bytes(kind, archive_path, &bytes).map(Some);
        }
        if let Some(copy) = base.index.copies(archive_path).last() {
            let bytes = fs::read(copy.path).map_err(|source| PatchError::Io {
                context: format!("reading archive {}", copy.path.display()),
                source,
            })?;
            return VirtualArchive::from_bytes(kind, archive_path, &bytes).map(Some);
        }

        // Spec 6.6: Module `.mod` seeding from `<M>.rim`, `<M>_s.rim`, `<M>_dlg.erf`, `rims/<M>.rim`.
        if kind == ArchiveTargetKind::Erf(ErfKind::Mod)
            && let Some(stem) = archive_path
                .strip_prefix("modules/")
                .and_then(|s| s.strip_suffix(".mod"))
        {
            let seed_specs = [
                (format!("modules/{stem}.rim"), ArchiveTargetKind::Rim),
                (format!("modules/{stem}_s.rim"), ArchiveTargetKind::Rim),
                (
                    format!("modules/{stem}_dlg.erf"),
                    ArchiveTargetKind::Erf(ErfKind::Erf),
                ),
                (format!("rims/{stem}.rim"), ArchiveTargetKind::Rim),
            ];
            let mut merged = VirtualArchive {
                kind: ArchiveTargetKind::Erf(ErfKind::Mod),
                entries: Vec::new(),
            };
            let mut any_seed = false;
            for (seed_path, seed_kind) in &seed_specs {
                let Some(bytes) = self.read_seed_archive_bytes(base, seed_path)? else {
                    continue;
                };
                any_seed = true;
                let parsed = VirtualArchive::from_bytes(*seed_kind, seed_path, &bytes)?;
                for (resref, restype, data) in parsed.entries {
                    merged.upsert(&resref, restype, data, true)?;
                }
            }
            if any_seed {
                return Ok(Some(merged));
            }
        }

        Ok(None)
    }

    fn ensure_ro_archive(
        &mut self,
        base: &BaseWorld<'_>,
        archive_path: &str,
        kind: ArchiveTargetKind,
    ) -> Result<Option<&VirtualArchive>, PatchError> {
        if self.archives.contains_key(archive_path) {
            return Ok(self.archives.get(archive_path));
        }
        if !self.ro_archive_cache.contains_key(archive_path) {
            let loaded = self.load_archive_from_sources(base, archive_path, kind)?;
            self.ro_archive_cache
                .insert(archive_path.to_string(), loaded);
        }
        Ok(self
            .ro_archive_cache
            .get(archive_path)
            .and_then(Option::as_ref))
    }

    fn load_archive_mut(
        &mut self,
        base: &BaseWorld<'_>,
        archive_path: &str,
        kind: ArchiveTargetKind,
    ) -> Result<&mut VirtualArchive, PatchError> {
        if !self.archives.contains_key(archive_path) {
            let loaded = match self.ensure_ro_archive(base, archive_path, kind)?.cloned() {
                Some(arch) => arch,
                None => match kind {
                    ArchiveTargetKind::Erf(erf_kind) => VirtualArchive {
                        kind: ArchiveTargetKind::Erf(erf_kind),
                        entries: Vec::new(),
                    },
                    ArchiveTargetKind::Rim => {
                        return Err(PatchError::MissingArchive(archive_path.to_string()));
                    }
                },
            };
            self.ro_archive_cache.remove(archive_path);
            self.archives.insert(archive_path.to_string(), loaded);
        }
        Ok(self
            .archives
            .get_mut(archive_path)
            .expect("archive present"))
    }

    fn loose_exists(&self, base: &BaseWorld<'_>, rel: &str) -> bool {
        if self.files.contains_key(rel) || self.archives.contains_key(rel) {
            return true;
        }
        if mount_file_exists(base, rel) {
            return true;
        }
        if !base.index.copies(rel).is_empty() {
            return true;
        }
        if let Some(rest) = rel.strip_prefix("override/")
            && let Some((stem, ext)) = rest.rsplit_once('.')
            && let Some(restype) = ResType::from_extension(ext)
            && find_in_resolver_ranks(
                base.resolver,
                stem,
                restype,
                Rank::Directory,
                Rank::Directory,
                false,
            )
            .is_some()
        {
            return true;
        }
        false
    }

    fn read_at_target(
        &mut self,
        base: &BaseWorld<'_>,
        dest: &DestTarget,
        filename_lower: &str,
    ) -> Result<Option<Vec<u8>>, PatchError> {
        match dest {
            DestTarget::Root | DestTarget::Dir(_) => {
                let rel = dest
                    .loose_path(filename_lower)
                    .expect("non-archive has loose path");
                if let Some(bytes) = self.files.get(&rel) {
                    return Ok(Some(bytes.clone()));
                }
                if let Some(bytes) = read_mount_file(base, &rel)? {
                    return Ok(Some(bytes));
                }
                if let Some(copy) = base.index.copies(&rel).last() {
                    let bytes = fs::read(copy.path).map_err(|source| PatchError::Io {
                        context: format!("reading base file {}", copy.path.display()),
                        source,
                    })?;
                    return Ok(Some(bytes));
                }
                if rel.starts_with("override/")
                    && let Ok((resref, restype)) = split_res_name(filename_lower)
                    && let Some(loc) = find_in_resolver_ranks(
                        base.resolver,
                        &resref,
                        restype,
                        Rank::Directory,
                        Rank::Directory,
                        false,
                    )
                {
                    let bytes = loc.read().map_err(|source| PatchError::Io {
                        context: format!("reading override resource {resref}.{restype}"),
                        source,
                    })?;
                    return Ok(Some(bytes));
                }
                Ok(None)
            }
            DestTarget::Archive { path, kind } => {
                let (resref, restype) = split_res_name(filename_lower)?;
                let Some(arch) = self.ensure_ro_archive(base, path, *kind)? else {
                    return Ok(None);
                };
                Ok(arch.get(&resref, restype).map(|b| b.to_vec()))
            }
        }
    }

    fn write_target(
        &mut self,
        base: &BaseWorld<'_>,
        dest: &DestTarget,
        filename_lower: &str,
        bytes: Vec<u8>,
        replace: bool,
    ) -> Result<bool, PatchError> {
        match dest {
            DestTarget::Root | DestTarget::Dir(_) => {
                let rel = dest
                    .loose_path(filename_lower)
                    .expect("non-archive has loose path");
                if !replace && self.loose_exists(base, &rel) {
                    self.report.skipped_existing.push(rel.clone());
                    self.log(format!("skip existing loose file {rel}"));
                    return Ok(false);
                }
                // If replacing an archive file whole (e.g. InstallList into modules/), drop cached parsed archive.
                self.archives.remove(&rel);
                self.ro_archive_cache.remove(&rel);
                self.log(format!("write {rel} ({} bytes)", bytes.len()));
                self.files.insert(rel, bytes);
                Ok(true)
            }
            DestTarget::Archive { path, kind } => {
                let (resref, restype) = split_res_name(filename_lower)?;
                let byte_len = bytes.len();
                let arch = self.load_archive_mut(base, path, *kind)?;
                let wrote = arch.upsert(&resref, restype, bytes, replace)?;
                if !wrote {
                    let skipped = format!("{path}:{resref}.{restype}");
                    self.report.skipped_existing.push(skipped.clone());
                    self.log(format!("skip existing archive entry {skipped}"));
                } else {
                    self.log(format!(
                        "write archive entry {path}:{resref}.{restype} ({byte_len} bytes)"
                    ));
                }
                Ok(wrote)
            }
        }
    }

    /// Notes that the patcher wrote the loose file from the mod's own copy,
    /// so the file no longer has the changes of the earlier mods.
    fn note_whole(&mut self, dest: &DestTarget, filename_lower: &str) {
        if let Some(rel) = dest.loose_path(filename_lower) {
            self.report.whole_files.insert(rel);
        }
    }

    /// Loads an unpatched 2DA strictly in Spec 6.4 priority order:
    /// 1. Virtual output layer / target destination / prior Profile mod layers / install override
    /// 2. Mod's own `DataPath` / `data_root` copy
    /// 3. Base game archives (`patch.erf`, RIMs, `chitin.key` BIFs via `Resolver`, never `Rulebook`/`Rows`)
    fn read_two_da(
        &mut self,
        base: &BaseWorld<'_>,
        data_index: &DirIndex,
        dest: &DestTarget,
        out_filename_lower: &str,
        mod_filename: &str,
        table_stem: &str,
    ) -> Result<TwoDa, PatchError> {
        let bytes = if let Some(b) = self.read_at_target(base, dest, out_filename_lower)? {
            b
        } else if let Some(b) = self.files.get(&format!("override/{table_stem}.2da")) {
            b.clone()
        } else if let Some(loc) = find_in_resolver_ranks(
            base.resolver,
            table_stem,
            ResType::TWO_DA,
            Rank::Directory,
            Rank::Directory,
            false,
        ) {
            loc.read().map_err(|source| PatchError::Io {
                context: format!("reading override {table_stem}.2da"),
                source,
            })?
        } else if let Some(path) = data_index
            .get(&normalize_rel_path(mod_filename)?)
            .or_else(|| data_index.get(&format!("{table_stem}.2da")))
        {
            fs::read(path).map_err(|source| PatchError::Io {
                context: format!("reading mod 2DA {}", path.display()),
                source,
            })?
        } else if let Some(loc) = find_in_resolver_ranks(
            base.resolver,
            table_stem,
            ResType::TWO_DA,
            Rank::Key,
            Rank::Erf1,
            true,
        ) {
            loc.read().map_err(|source| PatchError::Io {
                context: format!("reading base archive {table_stem}.2da"),
                source,
            })?
        } else {
            return Err(PatchError::MissingResource {
                resref: table_stem.to_string(),
                restype: ResType::TWO_DA,
            });
        };

        TwoDa::parse(&bytes).map_err(|source| PatchError::Format {
            context: format!("parsing {out_filename_lower}"),
            source,
        })
    }

    fn finalize(mut self) -> Result<VirtualPatchOutput, PatchError> {
        if self.tlk_dirty
            && let Some(tlk) = self.tlk.take()
        {
            let bytes = tlk.write().map_err(PatchError::TlkWrite)?;
            self.files.insert("dialog.tlk".to_string(), bytes);
        }
        let archives = std::mem::take(&mut self.archives);
        for (path, arch) in archives {
            let bytes = arch.write_bytes(&path)?;
            self.files.insert(path, bytes);
        }
        for (rel, bytes) in &self.files {
            self.report.files_written.insert(rel.clone(), bytes.len());
        }
        if self.want_log {
            self.report.plaintext_log = Some(self.log_lines.join("\n"));
        }
        Ok(VirtualPatchOutput {
            files: self.files,
            report: self.report,
        })
    }
}

fn find_in_resolver_ranks<'a>(
    resolver: &'a Resolver,
    resref: &str,
    restype: ResType,
    min_rank: Rank,
    max_rank: Rank,
    exclude_modules: bool,
) -> Option<&'a vfs::resolver::Location> {
    let lower = resref.to_ascii_lowercase();
    let short = if lower.len() > 16 {
        lower.get(..16)
    } else {
        None
    };
    for layer in resolver.layers.iter().rev() {
        if layer.rank < min_rank || layer.rank > max_rank {
            continue;
        }
        if exclude_modules {
            let in_f = vfs::resolver::in_folder(&layer.name);
            if in_f.starts_with("modules/") || in_f.starts_with("lips/") {
                continue;
            }
        }
        if let Some(loc) = layer.resources.get(&(lower.clone(), restype)) {
            return Some(loc);
        }
        if let Some(s) = short
            && let Some(loc) = layer.resources.get(&(s.to_string(), restype))
        {
            return Some(loc);
        }
    }
    None
}

fn find_mount_file(base: &BaseWorld<'_>, rel: &str) -> Option<std::path::PathBuf> {
    let mount = base.mount?;
    let norm = normalize_rel_path(rel).ok()?;
    let folders: Vec<_> = mount.overlay_dirs().collect();
    for (_, dir) in folders.into_iter().rev() {
        if let Ok(idx) = DirIndex::build(dir)
            && let Some(p) = idx.get(&norm)
        {
            return Some(p.to_path_buf());
        }
    }
    None
}

fn mount_file_exists(base: &BaseWorld<'_>, rel: &str) -> bool {
    find_mount_file(base, rel).is_some()
}

fn read_mount_file(base: &BaseWorld<'_>, rel: &str) -> Result<Option<Vec<u8>>, PatchError> {
    let Some(path) = find_mount_file(base, rel) else {
        return Ok(None);
    };
    let bytes = fs::read(&path).map_err(|source| PatchError::Io {
        context: format!("reading profile mod file {}", path.display()),
        source,
    })?;
    Ok(Some(bytes))
}

/// Executes a single TSLPatcher mod against `base` strictly in memory/virtual overlay.
pub fn run_mod(
    base: &BaseWorld<'_>,
    mod_root: &Path,
    selector: Option<NamespaceSelector<'_>>,
) -> Result<VirtualPatchOutput, PatchError> {
    run_mods(base, &[ModStep { mod_root, selector }])
}

/// Executes a sequence of TSLPatcher mods in install order against `base`,
/// chaining virtual `dialog.tlk`, `override/`, and archive mutations cleanly.
pub fn run_mods(
    base: &BaseWorld<'_>,
    steps: &[ModStep<'_>],
) -> Result<VirtualPatchOutput, PatchError> {
    let resolved: Vec<ResolvedNamespace> = steps
        .iter()
        .map(|step| select_namespace(step.mod_root, step.selector))
        .collect::<Result<_, _>>()?;
    run_mods_resolved(base, &resolved)
}

pub(crate) fn run_mods_resolved(
    base: &BaseWorld<'_>,
    steps: &[ResolvedNamespace],
) -> Result<VirtualPatchOutput, PatchError> {
    let mut state = VirtualState::new();
    for ns in steps {
        execute_single_mod(base, &mut state, ns)?;
    }
    state.finalize()
}

fn execute_single_mod(
    base: &BaseWorld<'_>,
    state: &mut VirtualState,
    ns: &ResolvedNamespace,
) -> Result<(), PatchError> {
    let data_index = DirIndex::build(&ns.resolved_data_dir).map_err(|source| PatchError::Io {
        context: format!("indexing patch data {}", ns.resolved_data_dir.display()),
        source,
    })?;
    let ini = IniDoc::from_file(&ns.resolved_ini_path)?;
    let mut tokens = TokenEnv::default();

    state.report.mods_applied.push(ns.name.clone());

    // 1. [Settings]
    let save_processed_scripts = exec_settings(&ini, base, &data_index, state)?;

    // 2. [TLKList]
    exec_tlk_list(&ini, base, &data_index, state, &mut tokens)?;

    // 3. [InstallList]
    exec_install_list(&ini, base, &data_index, state)?;

    // 4. [2DAList]
    exec_2da_list(&ini, base, &data_index, state, &mut tokens)?;

    // 5. [GFFList]
    exec_gff_list(&ini, base, &data_index, state, &mut tokens)?;

    // 6. [CompileList]
    exec_compile_list(
        &ini,
        base,
        &data_index,
        state,
        &tokens,
        save_processed_scripts,
    )?;

    // 7. [HACKList]
    exec_hack_list(&ini, base, &data_index, state, &tokens)?;

    // 8. [SSFList]
    exec_ssf_list(&ini, base, &data_index, state, &tokens)?;

    Ok(())
}

// ---------------------------------------------------------------------------
// 1. [Settings]
// ---------------------------------------------------------------------------

fn exec_settings(
    ini: &IniDoc,
    base: &BaseWorld<'_>,
    data_index: &DirIndex,
    state: &mut VirtualState,
) -> Result<bool, PatchError> {
    let Some(settings) = ini.section("Settings") else {
        return Ok(false);
    };
    if let Some(raw_game) = settings.get("LookupGameNumber") {
        let trimmed = raw_game.trim();
        if !trimmed.is_empty() {
            let expected = match trimmed {
                "1" => Game::Kotor1,
                "2" => Game::Kotor2,
                _ => {
                    return Err(PatchError::InvalidDirectiveValue {
                        key: "LookupGameNumber".to_string(),
                        value: raw_game.to_string(),
                    });
                }
            };
            if base.resolver.game != expected {
                return Err(PatchError::GameMismatch {
                    expected,
                    actual: base.resolver.game,
                });
            }
        }
    }
    if let Some(level) = settings.get("LogLevel")
        && let Ok(parsed) = level.trim().parse::<u8>()
    {
        state.report.log_level = parsed.min(4);
    }
    if let Some(plain) = settings.get("PlaintextLog")
        && parse_bool("PlaintextLog", plain)?
    {
        state.want_log = true;
    }
    let save_scripts = match settings.get("SaveProcessedScripts") {
        Some(v) => parse_bool("SaveProcessedScripts", v)?,
        None => false,
    };
    let required_msg = settings
        .get("RequiredMsg")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    if let Some(required) = settings.get("Required") {
        for raw_entry in required.split([';', ',']) {
            let trimmed = raw_entry.trim();
            if trimmed.is_empty() {
                continue;
            }
            let norm = normalize_rel_path(trimmed)?;
            if !norm.is_empty() && !required_exists(base, data_index, state, &norm) {
                return Err(PatchError::MissingRequiredFile {
                    path: norm,
                    message: required_msg,
                });
            }
        }
    }
    Ok(save_scripts)
}

fn required_exists(
    base: &BaseWorld<'_>,
    data_index: &DirIndex,
    state: &VirtualState,
    norm: &str,
) -> bool {
    if state.loose_exists(base, norm) || data_index.get(norm).is_some() {
        return true;
    }
    if !norm.contains('/')
        && let Ok((resref, restype)) = split_res_name(norm)
        && find_in_resolver_ranks(
            base.resolver,
            &resref,
            restype,
            Rank::Key,
            Rank::Directory,
            false,
        )
        .is_some()
    {
        return true;
    }
    false
}

// ---------------------------------------------------------------------------
// 2. [TLKList]
// ---------------------------------------------------------------------------

fn load_tlk_cached<'a>(
    cache: &'a mut BTreeMap<String, Tlk>,
    data_index: &DirIndex,
    filename: &str,
) -> Result<&'a Tlk, PatchError> {
    let key = normalize_rel_path(filename)?;
    if !cache.contains_key(&key) {
        let bytes = read_mod_file(data_index, filename)?;
        let parsed = Tlk::parse(&bytes).map_err(|source| PatchError::Format {
            context: format!("parsing TLK file {filename:?}"),
            source,
        })?;
        cache.insert(key.clone(), parsed);
    }
    Ok(cache.get(&key).expect("tlk cached"))
}

fn exec_tlk_list(
    ini: &IniDoc,
    base: &BaseWorld<'_>,
    data_index: &DirIndex,
    state: &mut VirtualState,
    tokens: &mut TokenEnv,
) -> Result<(), PatchError> {
    let Some(section) = ini.section("TLKList") else {
        return Ok(());
    };
    let mut default_append_file = String::from("append.tlk");
    let mut tlk_cache: BTreeMap<String, Tlk> = BTreeMap::new();

    for (key, val) in section.entries() {
        let lower = key.to_ascii_lowercase();
        if lower.starts_with('!') {
            continue;
        }
        if lower == "appendfile" {
            let trimmed = val.trim();
            if trimmed.is_empty() {
                continue;
            }
            default_append_file = trimmed.to_string();
            if let Some(sub) = ini.section(trimmed).or_else(|| ini.section(key)) {
                apply_tlk_append_section(
                    trimmed,
                    sub,
                    base,
                    data_index,
                    &mut tlk_cache,
                    state,
                    tokens,
                )?;
            }
            continue;
        }
        if let Some(suffix) = lower.strip_prefix("appendfile")
            && !suffix.is_empty()
        {
            let trimmed = val.trim();
            if trimmed.is_empty() {
                return Err(PatchError::InvalidDirectiveValue {
                    key: key.clone(),
                    value: val.clone(),
                });
            }
            let sub = ini
                .section(trimmed)
                .or_else(|| ini.section(key))
                .ok_or_else(|| PatchError::InvalidDirectiveValue {
                    key: key.clone(),
                    value: val.clone(),
                })?;
            apply_tlk_append_section(
                trimmed,
                sub,
                base,
                data_index,
                &mut tlk_cache,
                state,
                tokens,
            )?;
            continue;
        }
        if lower.starts_with("strref") && lower.len() > 6 {
            let append_idx =
                parse_usize_radix(val).ok_or_else(|| PatchError::InvalidDirectiveValue {
                    key: key.clone(),
                    value: val.clone(),
                })?;
            let entry = {
                let src_tlk = load_tlk_cached(&mut tlk_cache, data_index, &default_append_file)?;
                src_tlk
                    .entries
                    .get(append_idx)
                    .ok_or(PatchError::TlkIndexOutOfBounds {
                        index: append_idx,
                        len: src_tlk.entries.len(),
                    })?
                    .clone()
            };
            let allocated = state.ensure_tlk(base)?.append(entry);
            state.tlk_dirty = true;
            state.report.tlk_appended += 1;
            tokens.bind_strref(&lower, allocated);
            state.log(format!("TLK append {key} -> strref {allocated}"));
            continue;
        }
        let is_replace_file = lower.starts_with("replacefile")
            || (lower.starts_with("replace")
                && lower.len() > 7
                && lower[7..].bytes().all(|b| b.is_ascii_digit()));
        if is_replace_file {
            let trimmed = val.trim();
            if trimmed.is_empty() {
                return Err(PatchError::InvalidDirectiveValue {
                    key: key.clone(),
                    value: val.clone(),
                });
            }
            let sub = ini
                .section(trimmed)
                .or_else(|| ini.section(key))
                .ok_or_else(|| PatchError::InvalidDirectiveValue {
                    key: key.clone(),
                    value: val.clone(),
                })?;
            apply_tlk_replace_section(
                trimmed,
                sub,
                base,
                data_index,
                &mut tlk_cache,
                state,
                tokens,
            )?;
        }
    }

    Ok(())
}

fn apply_tlk_append_section(
    filename: &str,
    sub: &IniSection,
    base: &BaseWorld<'_>,
    data_index: &DirIndex,
    tlk_cache: &mut BTreeMap<String, Tlk>,
    state: &mut VirtualState,
    tokens: &mut TokenEnv,
) -> Result<(), PatchError> {
    let entries_to_append: Vec<(String, String, fmt_odyssey::tlk::TlkEntry)> = {
        let src_tlk = load_tlk_cached(tlk_cache, data_index, filename)?;
        let mut collected = Vec::new();
        for (k, v) in sub.entries() {
            let lower = k.to_ascii_lowercase();
            if lower.starts_with('!') {
                continue;
            }
            if lower.starts_with("strref") && lower.len() > 6 {
                let append_idx =
                    parse_usize_radix(v).ok_or_else(|| PatchError::InvalidDirectiveValue {
                        key: k.clone(),
                        value: v.clone(),
                    })?;
                let entry = src_tlk
                    .entries
                    .get(append_idx)
                    .ok_or(PatchError::TlkIndexOutOfBounds {
                        index: append_idx,
                        len: src_tlk.entries.len(),
                    })?
                    .clone();
                collected.push((k.clone(), lower, entry));
            }
        }
        collected
    };

    for (orig_key, lower_key, entry) in entries_to_append {
        let allocated = state.ensure_tlk(base)?.append(entry);
        state.tlk_dirty = true;
        state.report.tlk_appended += 1;
        tokens.bind_strref(&lower_key, allocated);
        state.log(format!(
            "TLK append ({filename}) {orig_key} -> strref {allocated}"
        ));
    }
    Ok(())
}

fn apply_tlk_replace_section(
    filename: &str,
    sub: &IniSection,
    base: &BaseWorld<'_>,
    data_index: &DirIndex,
    tlk_cache: &mut BTreeMap<String, Tlk>,
    state: &mut VirtualState,
    tokens: &TokenEnv,
) -> Result<(), PatchError> {
    let replacements: Vec<(usize, fmt_odyssey::tlk::TlkEntry)> = {
        let src_tlk = load_tlk_cached(tlk_cache, data_index, filename)?;
        let mut collected = Vec::new();
        for (k, v) in sub.entries() {
            let lower = k.to_ascii_lowercase();
            if lower.starts_with('!') {
                continue;
            }
            let (target_strref, entry_idx) = if let Some(idx_str) = lower.strip_prefix("replace")
                && !idx_str.is_empty()
                && idx_str.bytes().all(|b| b.is_ascii_digit())
            {
                let entry_idx =
                    idx_str
                        .parse::<usize>()
                        .map_err(|_| PatchError::InvalidDirectiveValue {
                            key: k.clone(),
                            value: v.clone(),
                        })?;
                let target = tokens.resolve_strref(v)? as usize;
                (target, entry_idx)
            } else {
                let target = tokens.resolve_strref(k)? as usize;
                let entry_idx =
                    parse_usize_radix(v).ok_or_else(|| PatchError::InvalidDirectiveValue {
                        key: k.clone(),
                        value: v.clone(),
                    })?;
                (target, entry_idx)
            };

            let replacement = src_tlk
                .entries
                .get(entry_idx)
                .ok_or(PatchError::TlkIndexOutOfBounds {
                    index: entry_idx,
                    len: src_tlk.entries.len(),
                })?
                .clone();
            collected.push((target_strref, replacement));
        }
        collected
    };

    for (target_idx, replacement) in replacements {
        let vtlk = state.ensure_tlk(base)?;
        let len = vtlk.entries.len();
        if target_idx >= len {
            return Err(PatchError::TlkIndexOutOfBounds {
                index: target_idx,
                len,
            });
        }
        vtlk.entries[target_idx] = replacement;
        state.tlk_dirty = true;
        state.report.tlk_modified += 1;
        state.log(format!("TLK replace ({filename}) strref {target_idx}"));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 3. [InstallList]
// ---------------------------------------------------------------------------

fn exec_install_list(
    ini: &IniDoc,
    base: &BaseWorld<'_>,
    data_index: &DirIndex,
    state: &mut VirtualState,
) -> Result<(), PatchError> {
    let Some(list) = ini.section("InstallList") else {
        return Ok(());
    };
    let list_default_dest = get_meta(list, "DefaultDestination");

    for (folder_key, folder_dest_raw) in list.entries() {
        if is_section_meta_key(&folder_key.to_ascii_lowercase()) {
            continue;
        }
        let Some(folder_sec) = ini.section(folder_key) else {
            continue;
        };
        let sec_default_dest = get_meta(folder_sec, "DefaultDestination")
            .or(Some(folder_dest_raw.as_str()))
            .or(list_default_dest)
            .unwrap_or("");
        let sec_replace = match get_meta(folder_sec, "ReplaceFile") {
            Some(v) => Some(parse_bool("ReplaceFile", v)?),
            None => None,
        };

        for (key, source_name) in folder_sec.entries() {
            let lower = key.to_ascii_lowercase();
            if is_section_meta_key(&lower) {
                continue;
            }
            let directive_replace = if is_replace_entry_key(&lower) {
                true
            } else if lower.starts_with("file") {
                sec_replace.unwrap_or(false)
            } else {
                continue;
            };

            let file_sub = ini.section(source_name).or_else(|| ini.section(key));
            let dest_raw = file_sub
                .and_then(|s| get_meta(s, "Destination"))
                .unwrap_or(sec_default_dest);
            let dest = DestTarget::parse(dest_raw)?;

            let out_name = file_sub
                .and_then(|s| get_meta(s, "Filename").or_else(|| get_meta(s, "SaveName")))
                .unwrap_or(source_name.as_str());
            let out_name_lower = normalize_filename(out_name)?;

            let replace = match file_sub.and_then(|s| get_meta(s, "ReplaceFile")) {
                Some(v) => parse_bool("ReplaceFile", v)?,
                None => directive_replace,
            };

            let bytes = read_mod_file(data_index, source_name)?;
            if state.write_target(base, &dest, &out_name_lower, bytes, replace)? {
                state.note_whole(&dest, &out_name_lower);
            }
        }
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// 4. [2DAList]
// ---------------------------------------------------------------------------

fn exec_2da_list(
    ini: &IniDoc,
    base: &BaseWorld<'_>,
    data_index: &DirIndex,
    state: &mut VirtualState,
    tokens: &mut TokenEnv,
) -> Result<(), PatchError> {
    let Some(list) = ini.section("2DAList") else {
        return Ok(());
    };
    let default_dest = get_meta(list, "DefaultDestination").unwrap_or("Override\\");

    for (key, val) in list.entries() {
        let lower = key.to_ascii_lowercase();
        if is_section_meta_key(&lower) || !lower.starts_with("table") {
            continue;
        }

        let table_sub = ini.section(val).or_else(|| ini.section(key));
        let dest_raw = table_sub
            .and_then(|s| get_meta(s, "Destination"))
            .unwrap_or(default_dest);
        let dest = DestTarget::parse(dest_raw)?;

        let out_filename = table_sub
            .and_then(|s| get_meta(s, "Filename").or_else(|| get_meta(s, "SaveName")))
            .unwrap_or(val.as_str());
        let out_filename_lower = ensure_extension(&normalize_filename(out_filename)?, "2da");
        let table_stem = val
            .trim()
            .to_ascii_lowercase()
            .strip_suffix(".2da")
            .unwrap_or(&val.trim().to_ascii_lowercase())
            .to_string();

        // Parse `ReplaceFile` for directive validation if present; `[2DAList]` patches
        // the resolved table in place and writes the mutated result back.
        if let Some(v) = table_sub.and_then(|s| get_meta(s, "ReplaceFile")) {
            let _ = parse_bool("ReplaceFile", v)?;
        }

        let mut table = state.read_two_da(
            base,
            data_index,
            &dest,
            &out_filename_lower,
            val,
            &table_stem,
        )?;

        if let Some(sub) = table_sub {
            for (act_key, act_val) in sub.entries() {
                let act_lower = act_key.to_ascii_lowercase();
                if act_lower.starts_with('!') {
                    continue;
                }
                let Some(act_sub) = ini.section(act_val) else {
                    continue;
                };
                if act_lower.starts_with("addrow") {
                    apply_2da_add_row(&table_stem, &mut table, act_sub, tokens)?;
                } else if act_lower.starts_with("changerow") {
                    apply_2da_change_row(&table_stem, &mut table, act_sub, tokens)?;
                } else if act_lower.starts_with("copyrow") {
                    apply_2da_copy_row(&table_stem, &mut table, act_sub, tokens)?;
                } else if act_lower.starts_with("addcolumn") {
                    apply_2da_add_column(&table_stem, &mut table, act_sub, tokens)?;
                }
            }
        }

        let serialized = table.write();
        state.write_target(base, &dest, &out_filename_lower, serialized, true)?;
    }

    Ok(())
}

fn column_high(table: &TwoDa, col_idx: usize) -> usize {
    let mut max_val: Option<usize> = None;
    for row in &table.cells {
        if let Some(cell) = row.get(col_idx) {
            let text = code_page(cell);
            if let Ok(n) = text.trim().parse::<usize>() {
                max_val = Some(max_val.map_or(n, |m| m.max(n)));
            }
        }
    }
    max_val.map_or(0, |m| m.saturating_add(1))
}

fn row_labels_high(table: &TwoDa) -> usize {
    let mut max_val: Option<usize> = None;
    for lbl in &table.row_labels {
        let text = code_page(lbl);
        if let Ok(n) = text.trim().parse::<usize>() {
            max_val = Some(max_val.map_or(n, |m| m.max(n)));
        }
    }
    max_val.map_or(0, |m| m.saturating_add(1))
}

fn eval_2da_cell(
    tokens: &TokenEnv,
    raw: &str,
    table: &TwoDa,
    col_idx: usize,
) -> Result<String, PatchError> {
    if is_high_token(raw) {
        return Ok(column_high(table, col_idx).to_string());
    }
    tokens.resolve_bare(raw)
}

fn find_2da_row_by_label(table: &TwoDa, label: &str) -> Option<usize> {
    let target = label.trim().as_bytes();
    table
        .row_labels
        .iter()
        .position(|lbl| lbl.trim_ascii().eq_ignore_ascii_case(target))
}

fn select_2da_row(
    table_name: &str,
    table: &TwoDa,
    sub: &IniSection,
    tokens: &TokenEnv,
) -> Result<(usize, RowSelectorKind), PatchError> {
    if let Some(raw_idx) = sub.get("RowIndex") {
        let resolved = tokens.resolve_bare(raw_idx)?;
        let idx =
            parse_usize_radix(&resolved).ok_or_else(|| PatchError::InvalidDirectiveValue {
                key: "RowIndex".to_string(),
                value: raw_idx.to_string(),
            })?;
        if idx >= table.cells.len() {
            return Err(PatchError::RowOutOfBounds {
                table: table_name.to_string(),
                index: idx,
                len: table.cells.len(),
            });
        }
        return Ok((idx, RowSelectorKind::RowIndex));
    }

    if let Some(raw_lbl) = sub.get("RowLabel") {
        let resolved = tokens.resolve_bare(raw_lbl)?;
        let idx =
            find_2da_row_by_label(table, &resolved).ok_or_else(|| PatchError::RowNotFound {
                table: table_name.to_string(),
                selector: format!("RowLabel={resolved}"),
            })?;
        return Ok((idx, RowSelectorKind::RowLabel));
    }

    if let Some(raw_li) = sub.get("LabelIndex") {
        let resolved = tokens.resolve_bare(raw_li)?;
        let idx = table
            .find("label", resolved.trim())
            .ok_or_else(|| PatchError::RowNotFound {
                table: table_name.to_string(),
                selector: format!("LabelIndex={resolved}"),
            })?;
        return Ok((idx, RowSelectorKind::LabelIndex));
    }

    Err(PatchError::RowNotFound {
        table: table_name.to_string(),
        selector: "missing RowIndex/RowLabel/LabelIndex".to_string(),
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RowSelectorKind {
    RowIndex,
    RowLabel,
    LabelIndex,
}

#[derive(Clone, Copy)]
enum RowLabelDirective {
    None,
    RowLabel,
    NewRowLabel,
}

fn is_row_control_key(lower: &str) -> bool {
    lower == "rowindex"
        || lower == "rowlabel"
        || lower == "newrowlabel"
        || lower == "labelindex"
        || lower == "exclusivecolumn"
        || lower.starts_with("2damemory")
        || lower.starts_with('!')
}

fn apply_2da_row_mutations_and_captures(
    table_name: &str,
    table: &mut TwoDa,
    row_idx: usize,
    sub: &IniSection,
    tokens: &mut TokenEnv,
    label_mode: RowLabelDirective,
    pre_row_label_high: usize,
) -> Result<(), PatchError> {
    let raw_label_opt = match label_mode {
        RowLabelDirective::None => None,
        RowLabelDirective::RowLabel => sub.get("RowLabel"),
        RowLabelDirective::NewRowLabel => sub.get("NewRowLabel"),
    };
    if let Some(raw_label) = raw_label_opt {
        let label_text = if let Some(h) = eval_high(raw_label, pre_row_label_high) {
            h
        } else {
            tokens.resolve_bare(raw_label)?
        };
        table.row_labels[row_idx] = code_page_bytes(&label_text);
    }

    for (k, v) in sub.entries() {
        let lower = k.to_ascii_lowercase();
        if is_row_control_key(&lower) {
            continue;
        }
        let col_idx = table
            .column(k)
            .ok_or_else(|| PatchError::Unknown2daColumn {
                table: table_name.to_string(),
                column: k.clone(),
            })?;
        let val = eval_2da_cell(tokens, v, table, col_idx)?;
        table.cells[row_idx][col_idx] = code_page_bytes(&val);
    }

    for (k, v) in sub.entries() {
        let lower = k.to_ascii_lowercase();
        if lower.starts_with("2damemory") && lower.len() > 9 {
            let captured = capture_2da_value(table_name, table, row_idx, v)?;
            tokens.bind_2da_memory(&lower, captured);
        }
    }

    Ok(())
}

fn capture_2da_value(
    table_name: &str,
    table: &TwoDa,
    row_idx: usize,
    target: &str,
) -> Result<String, PatchError> {
    let trimmed = target.trim();
    if trimmed.eq_ignore_ascii_case("RowIndex") {
        return Ok(row_idx.to_string());
    }
    if trimmed.eq_ignore_ascii_case("RowLabel") {
        return Ok(code_page(&table.row_labels[row_idx]).trim().to_string());
    }
    if trimmed.eq_ignore_ascii_case("LabelIndex") {
        if let Some(col_idx) = table.column("label") {
            return Ok(code_page(&table.cells[row_idx][col_idx]).trim().to_string());
        }
        return Ok(code_page(&table.row_labels[row_idx]).trim().to_string());
    }
    let col_idx = table
        .column(trimmed)
        .ok_or_else(|| PatchError::Unknown2daColumn {
            table: table_name.to_string(),
            column: trimmed.to_string(),
        })?;
    let raw = code_page(&table.cells[row_idx][col_idx]);
    Ok(raw.trim().to_string())
}

fn find_exclusive_row(
    table_name: &str,
    table: &TwoDa,
    col_name: &str,
    match_val: &str,
) -> Result<Option<usize>, PatchError> {
    let col_idx = table
        .column(col_name)
        .ok_or_else(|| PatchError::Unknown2daColumn {
            table: table_name.to_string(),
            column: col_name.to_string(),
        })?;
    let target = match_val.trim().as_bytes();
    Ok(table
        .cells
        .iter()
        .position(|row| row[col_idx].trim_ascii().eq_ignore_ascii_case(target)))
}

fn push_blank_2da_row(table: &mut TwoDa) -> usize {
    let new_idx = table.cells.len();
    table.row_labels.push(new_idx.to_string().into_bytes());
    table
        .cells
        .push(vec![b"****".to_vec(); table.columns.len()]);
    new_idx
}

fn push_cloned_2da_row(table: &mut TwoDa, src_idx: usize) -> usize {
    let new_idx = table.cells.len();
    let cloned_row = table.cells[src_idx].clone();
    table.row_labels.push(new_idx.to_string().into_bytes());
    table.cells.push(cloned_row);
    new_idx
}

fn apply_2da_add_row(
    table_name: &str,
    table: &mut TwoDa,
    sub: &IniSection,
    tokens: &mut TokenEnv,
) -> Result<(), PatchError> {
    let pre_label_high = row_labels_high(table);
    let row_idx = if let Some(excl_col) = sub
        .get("ExclusiveColumn")
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let col_idx = table
            .column(excl_col)
            .ok_or_else(|| PatchError::Unknown2daColumn {
                table: table_name.to_string(),
                column: excl_col.to_string(),
            })?;
        let excl_raw = sub.get(excl_col).unwrap_or("****");
        let excl_val = eval_2da_cell(tokens, excl_raw, table, col_idx)?;
        if let Some(existing) = find_exclusive_row(table_name, table, excl_col, &excl_val)? {
            existing
        } else {
            push_blank_2da_row(table)
        }
    } else {
        push_blank_2da_row(table)
    };
    apply_2da_row_mutations_and_captures(
        table_name,
        table,
        row_idx,
        sub,
        tokens,
        RowLabelDirective::RowLabel,
        pre_label_high,
    )
}

fn apply_2da_change_row(
    table_name: &str,
    table: &mut TwoDa,
    sub: &IniSection,
    tokens: &mut TokenEnv,
) -> Result<(), PatchError> {
    let (row_idx, sel_kind) = select_2da_row(table_name, table, sub, tokens)?;
    let pre_label_high = row_labels_high(table);
    let label_mode = if sel_kind == RowSelectorKind::RowLabel {
        RowLabelDirective::None
    } else {
        RowLabelDirective::RowLabel
    };
    apply_2da_row_mutations_and_captures(
        table_name,
        table,
        row_idx,
        sub,
        tokens,
        label_mode,
        pre_label_high,
    )
}

fn apply_2da_copy_row(
    table_name: &str,
    table: &mut TwoDa,
    sub: &IniSection,
    tokens: &mut TokenEnv,
) -> Result<(), PatchError> {
    let (src_idx, _) = select_2da_row(table_name, table, sub, tokens)?;
    let pre_label_high = row_labels_high(table);
    let row_idx = if let Some(excl_col) = sub
        .get("ExclusiveColumn")
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let col_idx = table
            .column(excl_col)
            .ok_or_else(|| PatchError::Unknown2daColumn {
                table: table_name.to_string(),
                column: excl_col.to_string(),
            })?;
        let excl_val = if let Some(override_raw) = sub.get(excl_col) {
            eval_2da_cell(tokens, override_raw, table, col_idx)?
        } else {
            code_page(&table.cells[src_idx][col_idx])
        };
        if let Some(existing) = find_exclusive_row(table_name, table, excl_col, &excl_val)? {
            existing
        } else {
            push_cloned_2da_row(table, src_idx)
        }
    } else {
        push_cloned_2da_row(table, src_idx)
    };

    apply_2da_row_mutations_and_captures(
        table_name,
        table,
        row_idx,
        sub,
        tokens,
        RowLabelDirective::NewRowLabel,
        pre_label_high,
    )
}

fn apply_2da_add_column(
    table_name: &str,
    table: &mut TwoDa,
    sub: &IniSection,
    tokens: &mut TokenEnv,
) -> Result<(), PatchError> {
    let col_label = sub
        .get("ColumnLabel")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| PatchError::InvalidDirectiveValue {
            key: "ColumnLabel".to_string(),
            value: String::new(),
        })?;
    if table.column(col_label).is_some() {
        return Err(PatchError::Duplicate2daColumn {
            table: table_name.to_string(),
            column: col_label.to_string(),
        });
    }
    let default_raw = sub.get("DefaultValue").unwrap_or("****");
    let default_val = if let Some(h) = eval_high(default_raw, 0) {
        h
    } else {
        tokens.resolve_bare(default_raw)?
    };
    let default_bytes = code_page_bytes(&default_val);

    let new_col_idx = table.columns.len();
    table.columns.push(code_page_bytes(col_label));
    for row in &mut table.cells {
        row.push(default_bytes.clone());
    }

    for (k, v) in sub.entries() {
        let lower = k.to_ascii_lowercase();
        if lower == "columnlabel"
            || lower == "defaultvalue"
            || lower.starts_with("2damemory")
            || lower.starts_with('!')
        {
            continue;
        }
        let val = eval_2da_cell(tokens, v, table, new_col_idx)?;
        let cell_bytes = code_page_bytes(&val);
        if let Some(idx_str) = k.strip_prefix('I').or_else(|| k.strip_prefix('i'))
            && !idx_str.is_empty()
            && idx_str.bytes().all(|b| b.is_ascii_digit())
        {
            let row_idx =
                idx_str
                    .parse::<usize>()
                    .map_err(|_| PatchError::InvalidDirectiveValue {
                        key: k.clone(),
                        value: v.clone(),
                    })?;
            if row_idx >= table.cells.len() {
                return Err(PatchError::RowOutOfBounds {
                    table: table_name.to_string(),
                    index: row_idx,
                    len: table.cells.len(),
                });
            }
            table.cells[row_idx][new_col_idx] = cell_bytes;
        } else if let Some(lbl) = k.strip_prefix('L').or_else(|| k.strip_prefix('l'))
            && !lbl.is_empty()
        {
            let row_idx =
                find_2da_row_by_label(table, lbl).ok_or_else(|| PatchError::RowNotFound {
                    table: table_name.to_string(),
                    selector: format!("L{lbl}"),
                })?;
            table.cells[row_idx][new_col_idx] = cell_bytes;
        }
    }

    for (k, v) in sub.entries() {
        let lower = k.to_ascii_lowercase();
        if lower.starts_with("2damemory") && lower.len() > 9 {
            let trimmed = v.trim();
            let row_idx = if let Some(idx_str) = trimmed
                .strip_prefix('I')
                .or_else(|| trimmed.strip_prefix('i'))
                && !idx_str.is_empty()
                && idx_str.bytes().all(|b| b.is_ascii_digit())
            {
                let idx =
                    idx_str
                        .parse::<usize>()
                        .map_err(|_| PatchError::InvalidDirectiveValue {
                            key: k.clone(),
                            value: v.clone(),
                        })?;
                if idx >= table.cells.len() {
                    return Err(PatchError::RowOutOfBounds {
                        table: table_name.to_string(),
                        index: idx,
                        len: table.cells.len(),
                    });
                }
                idx
            } else if let Some(lbl) = trimmed
                .strip_prefix('L')
                .or_else(|| trimmed.strip_prefix('l'))
                && !lbl.is_empty()
            {
                find_2da_row_by_label(table, lbl).ok_or_else(|| PatchError::RowNotFound {
                    table: table_name.to_string(),
                    selector: format!("L{lbl}"),
                })?
            } else {
                return Err(PatchError::InvalidDirectiveValue {
                    key: k.clone(),
                    value: v.clone(),
                });
            };
            let captured = code_page(&table.cells[row_idx][new_col_idx])
                .trim()
                .to_string();
            tokens.bind_2da_memory(&lower, captured);
        }
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// 5. [GFFList]
// ---------------------------------------------------------------------------

fn exec_gff_list(
    ini: &IniDoc,
    base: &BaseWorld<'_>,
    data_index: &DirIndex,
    state: &mut VirtualState,
    tokens: &mut TokenEnv,
) -> Result<(), PatchError> {
    let Some(list) = ini.section("GFFList") else {
        return Ok(());
    };
    let default_dest = get_meta(list, "DefaultDestination").unwrap_or("Override\\");

    for (key, filename) in list.entries() {
        let lower = key.to_ascii_lowercase();
        if is_section_meta_key(&lower) {
            continue;
        }
        let default_replace = if is_replace_entry_key(&lower) {
            true
        } else if lower.starts_with("file") {
            false
        } else {
            continue;
        };

        let sub = ini.section(filename).or_else(|| ini.section(key));
        let dest_raw = sub
            .and_then(|s| get_meta(s, "Destination"))
            .unwrap_or(default_dest);
        let dest = DestTarget::parse(dest_raw)?;

        let out_name = sub
            .and_then(|s| get_meta(s, "Filename").or_else(|| get_meta(s, "SaveName")))
            .unwrap_or(filename.as_str());
        let out_name_lower = normalize_filename(out_name)?;

        let replace = match sub.and_then(|s| get_meta(s, "ReplaceFile")) {
            Some(v) => parse_bool("ReplaceFile", v)?,
            None => default_replace,
        };

        let source_bytes = load_unpatched_gff(
            base,
            data_index,
            state,
            &dest,
            filename,
            &out_name_lower,
            replace,
        )?;

        let mut gff = Gff::parse(&source_bytes).map_err(|source| PatchError::Format {
            context: format!("parsing GFF {out_name_lower}"),
            source,
        })?;

        if let Some(sub) = sub {
            for (act_key, act_val) in sub.entries() {
                let act_lower = act_key.to_ascii_lowercase();
                if is_section_meta_key(&act_lower) {
                    continue;
                }
                if is_add_field_key(&act_lower) {
                    let act_sub =
                        ini.section(act_val)
                            .ok_or_else(|| PatchError::InvalidGffField {
                                file: out_name_lower.clone(),
                                detail: format!("missing AddField section {act_val:?}"),
                            })?;
                    let mut visiting = BTreeSet::new();
                    apply_gff_add_field(
                        &out_name_lower,
                        ini,
                        &mut gff.root,
                        act_val,
                        act_sub,
                        tokens,
                        &mut visiting,
                        0,
                    )?;
                } else {
                    apply_direct_gff_edit(
                        &out_name_lower,
                        &mut gff.root,
                        act_key,
                        act_val,
                        tokens,
                    )?;
                }
            }
        }

        state.write_target(base, &dest, &out_name_lower, gff.write(), true)?;
        // `load_unpatched_gff` starts a replaced file from the mod's copy.
        if replace {
            state.note_whole(&dest, &out_name_lower);
        }
    }

    Ok(())
}

fn load_unpatched_gff(
    base: &BaseWorld<'_>,
    data_index: &DirIndex,
    state: &mut VirtualState,
    dest: &DestTarget,
    mod_filename: &str,
    out_name_lower: &str,
    replace: bool,
) -> Result<Vec<u8>, PatchError> {
    if replace {
        return read_mod_file(data_index, mod_filename);
    }
    if let Some(existing) = state.read_at_target(base, dest, out_name_lower)? {
        return Ok(existing);
    }
    if let Some(path) = data_index.get(&normalize_rel_path(mod_filename)?) {
        return fs::read(path).map_err(|source| PatchError::Io {
            context: format!("reading mod GFF {}", path.display()),
            source,
        });
    }
    if !matches!(dest, DestTarget::Archive { .. })
        && let Ok((resref, restype)) = split_res_name(out_name_lower)
        && let Some(loc) =
            find_in_resolver_ranks(base.resolver, &resref, restype, Rank::Key, Rank::Erf1, true)
    {
        return loc.read().map_err(|source| PatchError::Io {
            context: format!("reading base GFF {resref}.{restype}"),
            source,
        });
    }
    Err(PatchError::MissingModFile(mod_filename.to_string()))
}

fn is_add_field_key(lower: &str) -> bool {
    lower
        .strip_prefix("addfield")
        .is_some_and(|rest| rest.bytes().all(|b| b.is_ascii_digit()))
}

enum GffSegment<'a> {
    Field(&'a str),
    ListIndex(usize),
}

enum GffTarget<'a> {
    Struct(&'a mut GffStruct),
    List(&'a mut Vec<GffStruct>),
}

fn get_meta<'a>(sec: &'a IniSection, name: &str) -> Option<&'a str> {
    let bang = format!("!{name}");
    sec.get(&bang).or_else(|| sec.get(name))
}

fn is_section_meta_key(lower: &str) -> bool {
    lower.starts_with('!')
        || matches!(
            lower,
            "replacefile"
                | "destination"
                | "defaultdestination"
                | "filename"
                | "savename"
                | "sourcefile"
        )
}

fn is_replace_entry_key(lower: &str) -> bool {
    lower.starts_with("replace") && lower != "replacefile"
}

fn parse_gff_list_index(
    raw: &str,
    full_path: &str,
    tokens: &TokenEnv,
) -> Result<usize, PatchError> {
    let trimmed = raw.trim();
    let resolved = tokens.resolve_bare(trimmed)?;
    resolved
        .trim()
        .parse::<usize>()
        .map_err(|_| PatchError::InvalidPath(full_path.to_string()))
}

fn parse_gff_path<'a>(path: &'a str, tokens: &TokenEnv) -> Result<Vec<GffSegment<'a>>, PatchError> {
    let mut segments = Vec::new();
    let replaced = path.trim();
    if replaced.is_empty() || replaced == "\\" || replaced == "/" {
        return Ok(segments);
    }
    for part in replaced.split(['\\', '/']) {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if let Some(open) = part.find('(')
            && let Some(inner) = part[open + 1..].strip_suffix(')')
        {
            let label = part[..open].trim();
            let idx = parse_gff_list_index(inner, path, tokens)?;
            if !label.is_empty() {
                segments.push(GffSegment::Field(label));
            }
            segments.push(GffSegment::ListIndex(idx));
        } else if !segments.is_empty()
            && (part.bytes().all(|b| b.is_ascii_digit())
                || part
                    .get(..9)
                    .is_some_and(|p| p.eq_ignore_ascii_case("2damemory") && part.len() > 9))
        {
            let idx = parse_gff_list_index(part, path, tokens)?;
            segments.push(GffSegment::ListIndex(idx));
        } else {
            segments.push(GffSegment::Field(part));
        }
    }
    Ok(segments)
}

fn navigate_gff_segments<'a>(
    file: &str,
    root: &'a mut GffStruct,
    full_path: &str,
    segments: &[GffSegment<'_>],
) -> Result<GffTarget<'a>, PatchError> {
    let mut cur = GffTarget::Struct(root);
    for seg in segments {
        cur = match (cur, seg) {
            (GffTarget::Struct(st), GffSegment::Field(label)) => {
                let field = st
                    .fields
                    .iter_mut()
                    .rev()
                    .find(|f| f.label == label.as_bytes())
                    .ok_or_else(|| PatchError::MissingGffPath {
                        file: file.to_string(),
                        path: full_path.to_string(),
                    })?;
                match &mut field.value {
                    GffValue::Struct(child) => GffTarget::Struct(child),
                    GffValue::List(items) => GffTarget::List(items),
                    _ => {
                        return Err(PatchError::MissingGffPath {
                            file: file.to_string(),
                            path: full_path.to_string(),
                        });
                    }
                }
            }
            (GffTarget::List(items), GffSegment::ListIndex(idx)) => {
                let item = items
                    .get_mut(*idx)
                    .ok_or_else(|| PatchError::MissingGffPath {
                        file: file.to_string(),
                        path: full_path.to_string(),
                    })?;
                GffTarget::Struct(item)
            }
            _ => {
                return Err(PatchError::MissingGffPath {
                    file: file.to_string(),
                    path: full_path.to_string(),
                });
            }
        };
    }
    Ok(cur)
}

fn navigate_gff_path<'a>(
    file: &str,
    root: &'a mut GffStruct,
    path: &str,
    tokens: &TokenEnv,
) -> Result<GffTarget<'a>, PatchError> {
    let segments = parse_gff_path(path, tokens)?;
    navigate_gff_segments(file, root, path, &segments)
}

enum DirectEditMode {
    Value,
    LocStrRef,
    LocLang(u32),
}

fn split_direct_gff_key(key: &str) -> Result<(&str, DirectEditMode), PatchError> {
    let trimmed = key.trim();
    if let Some(no_close) = trimmed.strip_suffix(')')
        && let Some(open) = no_close.rfind('(')
    {
        let suffix = no_close[open + 1..].trim();
        let lower = suffix.to_ascii_lowercase();
        let prefix = no_close[..open].trim();
        if !prefix.is_empty() {
            if lower == "strref" {
                return Ok((prefix, DirectEditMode::LocStrRef));
            }
            if let Some(lang_str) = lower.strip_prefix("lang")
                && !lang_str.is_empty()
                && lang_str.bytes().all(|b| b.is_ascii_digit())
            {
                let lang_id =
                    lang_str
                        .parse::<u32>()
                        .map_err(|_| PatchError::InvalidDirectiveValue {
                            key: key.to_string(),
                            value: String::new(),
                        })?;
                return Ok((prefix, DirectEditMode::LocLang(lang_id)));
            }
        }
    }
    Ok((trimmed, DirectEditMode::Value))
}

fn apply_direct_gff_edit(
    file: &str,
    root: &mut GffStruct,
    key: &str,
    val_raw: &str,
    tokens: &TokenEnv,
) -> Result<(), PatchError> {
    let (field_path, mode) = split_direct_gff_key(key)?;
    let segments = parse_gff_path(field_path, tokens)?;
    let Some((last_seg, parent_segs)) = segments.split_last() else {
        return Err(PatchError::MissingGffPath {
            file: file.to_string(),
            path: field_path.to_string(),
        });
    };
    let GffSegment::Field(target_label) = *last_seg else {
        return Err(PatchError::MissingGffPath {
            file: file.to_string(),
            path: field_path.to_string(),
        });
    };

    let parent = navigate_gff_segments(file, root, field_path, parent_segs)?;
    let GffTarget::Struct(parent_st) = parent else {
        return Err(PatchError::MissingGffPath {
            file: file.to_string(),
            path: field_path.to_string(),
        });
    };

    let field = parent_st
        .fields
        .iter_mut()
        .rev()
        .find(|f| f.label == target_label.as_bytes())
        .ok_or_else(|| PatchError::MissingGffPath {
            file: file.to_string(),
            path: field_path.to_string(),
        })?;

    match mode {
        DirectEditMode::LocStrRef => {
            let GffValue::LocString(loc) = &mut field.value else {
                return Err(PatchError::InvalidGffField {
                    file: file.to_string(),
                    detail: format!("field {field_path:?} is not LocString for (strref)"),
                });
            };
            loc.strref = tokens.resolve_strref(val_raw)?;
            Ok(())
        }
        DirectEditMode::LocLang(lang_id) => {
            let GffValue::LocString(loc) = &mut field.value else {
                return Err(PatchError::InvalidGffField {
                    file: file.to_string(),
                    detail: format!("field {field_path:?} is not LocString for (lang{lang_id})"),
                });
            };
            let resolved = tokens.resolve_bare(val_raw)?;
            let text_bytes = code_page_bytes(&resolved);
            set_locstring_lang(loc, lang_id, text_bytes);
            Ok(())
        }
        DirectEditMode::Value => {
            if let GffValue::LocString(loc) = &mut field.value {
                loc.strref = tokens.resolve_strref(val_raw)?;
                return Ok(());
            }
            assign_existing_gff_scalar(file, &mut field.value, val_raw, tokens)
        }
    }
}

fn set_locstring_lang(loc: &mut LocString, lang_id: u32, text_bytes: Vec<u8>) {
    if let Some((_, existing)) = loc.strings.iter_mut().find(|(id, _)| *id == lang_id) {
        *existing = text_bytes;
    } else {
        loc.strings.push((lang_id, text_bytes));
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_gff_add_field(
    file: &str,
    ini: &IniDoc,
    root: &mut GffStruct,
    sec_name: &str,
    sub: &IniSection,
    tokens: &mut TokenEnv,
    visiting: &mut BTreeSet<String>,
    depth: usize,
) -> Result<(), PatchError> {
    // TSLPatcher's documented key for an AddField path is `Path=` (with
    // `!FieldPath=` as an alias). Only top-level (depth 0) sections navigate.
    let path = if depth == 0 {
        sub.get("Path")
            .or_else(|| sub.get("!FieldPath"))
            .unwrap_or("")
    } else {
        ""
    };
    let target = navigate_gff_path(file, root, path, tokens)?;
    apply_gff_add_to_target(
        file, ini, target, path, sec_name, sub, tokens, visiting, depth,
    )
}

#[allow(clippy::too_many_arguments)]
fn apply_gff_add_to_target(
    file: &str,
    ini: &IniDoc,
    target: GffTarget<'_>,
    path: &str,
    sec_name: &str,
    sub: &IniSection,
    tokens: &mut TokenEnv,
    visiting: &mut BTreeSet<String>,
    depth: usize,
) -> Result<(), PatchError> {
    if depth >= MAX_GFF_DEPTH {
        return Err(PatchError::InvalidGffField {
            file: file.to_string(),
            detail: format!("GFF AddField nesting depth exceeded limit ({MAX_GFF_DEPTH})"),
        });
    }
    let visit_key = sec_name.trim().to_ascii_lowercase();
    if !visiting.insert(visit_key.clone()) {
        return Err(PatchError::InvalidGffField {
            file: file.to_string(),
            detail: format!("GFF AddField cycle detected at section {sec_name:?}"),
        });
    }

    let result = match target {
        GffTarget::List(items) => {
            let field_type = sub.get("FieldType").map(str::trim).unwrap_or("Struct");
            if !field_type.eq_ignore_ascii_case("Struct") {
                Err(PatchError::InvalidGffField {
                    file: file.to_string(),
                    detail: format!(
                        "cannot add non-Struct {field_type:?} directly to List {path:?}"
                    ),
                })
            } else {
                let assigned_idx = items.len();
                let type_id = parse_gff_type_id(file, sub, tokens, Some(assigned_idx as u32))?;
                let mut new_struct = GffStruct {
                    id: type_id,
                    fields: Vec::new(),
                };
                bind_list_index_memories(sub, tokens, assigned_idx)?;
                apply_nested_gff_actions(
                    file,
                    ini,
                    GffTarget::Struct(&mut new_struct),
                    sub,
                    tokens,
                    visiting,
                    depth + 1,
                )?;
                items.push(new_struct);
                Ok(())
            }
        }
        GffTarget::Struct(st) => {
            let label = sub
                .get("Label")
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| PatchError::InvalidGffField {
                    file: file.to_string(),
                    detail: "missing Label=".to_string(),
                });
            match label {
                Err(err) => Err(err),
                Ok(label) => validate_resref(label).and_then(|()| {
                    let value = build_gff_value(file, ini, sub, tokens, visiting, depth + 1)?;
                    if let Some(existing) = st
                        .fields
                        .iter_mut()
                        .rev()
                        .find(|f| f.label == label.as_bytes())
                    {
                        existing.value = value;
                    } else {
                        st.fields.push(GffField {
                            label: label.as_bytes().to_vec(),
                            value,
                        });
                    }
                    Ok(())
                }),
            }
        }
    };

    visiting.remove(&visit_key);
    result
}

fn bind_list_index_memories(
    sub: &IniSection,
    tokens: &mut TokenEnv,
    list_index: usize,
) -> Result<(), PatchError> {
    for (k, v) in sub.entries() {
        let lower = k.to_ascii_lowercase();
        if lower.starts_with("2damemory") && lower.len() > 9 {
            if !v.trim().eq_ignore_ascii_case("ListIndex") {
                return Err(PatchError::InvalidDirectiveValue {
                    key: k.clone(),
                    value: v.clone(),
                });
            }
            tokens.bind_2da_memory(&lower, list_index.to_string());
        }
    }
    Ok(())
}

fn apply_nested_gff_actions(
    file: &str,
    ini: &IniDoc,
    mut target: GffTarget<'_>,
    sub: &IniSection,
    tokens: &mut TokenEnv,
    visiting: &mut BTreeSet<String>,
    depth: usize,
) -> Result<(), PatchError> {
    for (k, v) in sub.entries() {
        let lower = k.to_ascii_lowercase();
        if is_add_field_key(&lower) {
            let child_sub = ini.section(v).ok_or_else(|| PatchError::InvalidGffField {
                file: file.to_string(),
                detail: format!("missing nested AddField section {v:?}"),
            })?;
            let reborrowed = match &mut target {
                GffTarget::Struct(st) => GffTarget::Struct(st),
                GffTarget::List(items) => GffTarget::List(items),
            };
            apply_gff_add_to_target(
                file, ini, reborrowed, "", v, child_sub, tokens, visiting, depth,
            )?;
        }
    }
    Ok(())
}

fn parse_gff_type_id(
    file: &str,
    sub: &IniSection,
    tokens: &TokenEnv,
    list_index: Option<u32>,
) -> Result<u32, PatchError> {
    match sub.get("TypeId") {
        Some(raw) => {
            let trimmed = raw.trim();
            if trimmed.eq_ignore_ascii_case("listindex") {
                return list_index.ok_or_else(|| PatchError::InvalidGffField {
                    file: file.to_string(),
                    detail: "TypeId=ListIndex is only valid for a struct inside a list".to_string(),
                });
            }
            let resolved = tokens.resolve_bare(raw)?;
            let res_trim = resolved.trim();
            if res_trim == "-1" {
                return Ok(u32::MAX);
            }
            if res_trim.eq_ignore_ascii_case("listindex") {
                return list_index.ok_or_else(|| PatchError::InvalidGffField {
                    file: file.to_string(),
                    detail: "TypeId=ListIndex is only valid for a struct inside a list".to_string(),
                });
            }
            parse_u32_radix(res_trim).ok_or_else(|| PatchError::InvalidGffField {
                file: file.to_string(),
                detail: format!("invalid TypeId {raw:?}"),
            })
        }
        None => Ok(0),
    }
}

fn build_gff_value(
    file: &str,
    ini: &IniDoc,
    sub: &IniSection,
    tokens: &mut TokenEnv,
    visiting: &mut BTreeSet<String>,
    depth: usize,
) -> Result<GffValue, PatchError> {
    let field_type = sub
        .get("FieldType")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| PatchError::InvalidGffField {
            file: file.to_string(),
            detail: "missing FieldType=".to_string(),
        })?;
    let val_raw = sub.get("Value").unwrap_or("");
    let lower_ty = field_type.to_ascii_lowercase();

    match lower_ty.as_str() {
        "byte" => Ok(GffValue::Byte(parse_gff_int(file, val_raw, tokens)?)),
        "char" => Ok(GffValue::Char(parse_gff_int(file, val_raw, tokens)?)),
        "word" => Ok(GffValue::Word(parse_gff_int(file, val_raw, tokens)?)),
        "short" => Ok(GffValue::Short(parse_gff_int(file, val_raw, tokens)?)),
        "dword" | "uint32" => Ok(GffValue::Dword(parse_gff_int(file, val_raw, tokens)?)),
        "int" | "int32" => Ok(GffValue::Int(parse_gff_int(file, val_raw, tokens)?)),
        "dword64" => Ok(GffValue::Dword64(parse_gff_int(file, val_raw, tokens)?)),
        "int64" => Ok(GffValue::Int64(parse_gff_int(file, val_raw, tokens)?)),
        "float" => Ok(GffValue::Float(
            parse_gff_f32(file, val_raw, tokens)?.to_bits(),
        )),
        "double" => Ok(GffValue::Double(
            parse_gff_f64(file, val_raw, tokens)?.to_bits(),
        )),
        "exostring" | "cexostring" | "string" => {
            let resolved = tokens.resolve_bare(val_raw)?;
            Ok(GffValue::String(code_page_bytes(&resolved)))
        }
        "resref" | "cresref" => {
            let resolved = tokens.resolve_bare(val_raw)?;
            let trimmed = resolved.trim();
            validate_gff_resref(trimmed)?;
            Ok(GffValue::ResRef(trimmed.to_ascii_lowercase().into_bytes()))
        }
        "void" => {
            let resolved = tokens.resolve_bare(val_raw)?;
            let bytes =
                parse_hex_bytes(&resolved).map_err(|detail| PatchError::InvalidGffField {
                    file: file.to_string(),
                    detail,
                })?;
            Ok(GffValue::Void(bytes))
        }
        "exolocstring" | "cexolocstring" | "locstring" => {
            let mut loc = LocString {
                strref: u32::MAX,
                strings: Vec::new(),
            };
            apply_locstring_updates(sub, tokens, &mut loc)?;
            Ok(GffValue::LocString(loc))
        }
        "struct" => {
            let type_id = parse_gff_type_id(file, sub, tokens, None)?;
            let mut st = GffStruct {
                id: type_id,
                fields: Vec::new(),
            };
            apply_nested_gff_actions(
                file,
                ini,
                GffTarget::Struct(&mut st),
                sub,
                tokens,
                visiting,
                depth,
            )?;
            Ok(GffValue::Struct(Box::new(st)))
        }
        "list" => {
            let mut items = Vec::new();
            apply_nested_gff_actions(
                file,
                ini,
                GffTarget::List(&mut items),
                sub,
                tokens,
                visiting,
                depth,
            )?;
            Ok(GffValue::List(items))
        }
        "orientation" => {
            let floats = parse_float_tuple(file, val_raw, tokens, 4)?;
            Ok(GffValue::Orientation([
                floats[0].to_bits(),
                floats[1].to_bits(),
                floats[2].to_bits(),
                floats[3].to_bits(),
            ]))
        }
        "position" | "vector" => {
            let floats = parse_float_tuple(file, val_raw, tokens, 3)?;
            Ok(GffValue::Vector([
                floats[0].to_bits(),
                floats[1].to_bits(),
                floats[2].to_bits(),
            ]))
        }
        "strref" => Ok(GffValue::StrRef(tokens.resolve_strref(val_raw)?)),
        _ => Err(PatchError::InvalidGffField {
            file: file.to_string(),
            detail: format!("unknown FieldType {field_type:?}"),
        }),
    }
}

fn assign_existing_gff_scalar(
    file: &str,
    existing: &mut GffValue,
    val_raw: &str,
    tokens: &TokenEnv,
) -> Result<(), PatchError> {
    match existing {
        GffValue::Byte(v) => *v = parse_gff_int(file, val_raw, tokens)?,
        GffValue::Char(v) => *v = parse_gff_int(file, val_raw, tokens)?,
        GffValue::Word(v) => *v = parse_gff_int(file, val_raw, tokens)?,
        GffValue::Short(v) => *v = parse_gff_int(file, val_raw, tokens)?,
        GffValue::Dword(v) => *v = parse_gff_int(file, val_raw, tokens)?,
        GffValue::Int(v) => *v = parse_gff_int(file, val_raw, tokens)?,
        GffValue::Dword64(v) => *v = parse_gff_int(file, val_raw, tokens)?,
        GffValue::Int64(v) => *v = parse_gff_int(file, val_raw, tokens)?,
        GffValue::Float(bits) => *bits = parse_gff_f32(file, val_raw, tokens)?.to_bits(),
        GffValue::Double(bits) => *bits = parse_gff_f64(file, val_raw, tokens)?.to_bits(),
        GffValue::String(bytes) => {
            let resolved = tokens.resolve_bare(val_raw)?;
            *bytes = code_page_bytes(&resolved);
        }
        GffValue::ResRef(bytes) => {
            let resolved = tokens.resolve_bare(val_raw)?;
            let trimmed = resolved.trim();
            validate_gff_resref(trimmed)?;
            *bytes = trimmed.to_ascii_lowercase().into_bytes();
        }
        GffValue::Void(bytes) => {
            let resolved = tokens.resolve_bare(val_raw)?;
            *bytes = parse_hex_bytes(&resolved).map_err(|detail| PatchError::InvalidGffField {
                file: file.to_string(),
                detail,
            })?;
        }
        GffValue::Orientation(words) => {
            let floats = parse_float_tuple(file, val_raw, tokens, 4)?;
            *words = [
                floats[0].to_bits(),
                floats[1].to_bits(),
                floats[2].to_bits(),
                floats[3].to_bits(),
            ];
        }
        GffValue::Vector(words) => {
            let floats = parse_float_tuple(file, val_raw, tokens, 3)?;
            *words = [
                floats[0].to_bits(),
                floats[1].to_bits(),
                floats[2].to_bits(),
            ];
        }
        GffValue::StrRef(v) => *v = tokens.resolve_strref(val_raw)?,
        GffValue::List(_) | GffValue::LocString(_) | GffValue::Struct(_) => {
            return Err(PatchError::InvalidGffField {
                file: file.to_string(),
                detail: format!("cannot assign scalar value {val_raw:?} to aggregate field"),
            });
        }
    }
    Ok(())
}

fn apply_locstring_updates(
    sub: &IniSection,
    tokens: &TokenEnv,
    loc: &mut LocString,
) -> Result<(), PatchError> {
    if let Some(strref_raw) = sub.get("StrRef") {
        loc.strref = tokens.resolve_strref(strref_raw)?;
    }
    for (k, v) in sub.entries() {
        let lower = k.to_ascii_lowercase();
        if let Some(lang_str) = lower.strip_prefix("lang")
            && !lang_str.is_empty()
            && lang_str.bytes().all(|b| b.is_ascii_digit())
        {
            let lang_id: u32 = lang_str
                .parse()
                .map_err(|_| PatchError::InvalidDirectiveValue {
                    key: k.clone(),
                    value: v.clone(),
                })?;
            let resolved = tokens.resolve_bare(v)?;
            let text_bytes = code_page_bytes(&resolved);
            set_locstring_lang(loc, lang_id, text_bytes);
        }
    }
    Ok(())
}

trait GffIntParse: Sized {
    fn from_decimal(s: &str) -> Result<Self, ()>;
    fn from_hex(s: &str) -> Result<Self, ()>;
}

macro_rules! impl_gff_int_parse {
    ($($ty:ty),*) => {
        $(
            impl GffIntParse for $ty {
                fn from_decimal(s: &str) -> Result<Self, ()> {
                    s.parse::<$ty>().map_err(|_| ())
                }
                fn from_hex(s: &str) -> Result<Self, ()> {
                    <$ty>::from_str_radix(s, 16).map_err(|_| ())
                }
            }
        )*
    };
}

impl_gff_int_parse!(u8, i8, u16, i16, u32, i32, u64, i64);

fn parse_gff_int<T: GffIntParse>(
    file: &str,
    raw: &str,
    tokens: &TokenEnv,
) -> Result<T, PatchError> {
    let resolved = tokens.resolve_bare(raw)?;
    let trimmed = resolved.trim();
    let parsed = if let Some(hex) = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
    {
        T::from_hex(hex)
    } else {
        T::from_decimal(trimmed)
    };
    parsed.map_err(|()| PatchError::InvalidGffField {
        file: file.to_string(),
        detail: format!("invalid integer value {raw:?} (resolved {trimmed:?})"),
    })
}

fn parse_gff_f32(file: &str, raw: &str, tokens: &TokenEnv) -> Result<f32, PatchError> {
    let resolved = tokens.resolve_bare(raw)?;
    resolved
        .trim()
        .parse()
        .map_err(|_| PatchError::InvalidGffField {
            file: file.to_string(),
            detail: format!("invalid Float {raw:?}"),
        })
}

fn parse_gff_f64(file: &str, raw: &str, tokens: &TokenEnv) -> Result<f64, PatchError> {
    let resolved = tokens.resolve_bare(raw)?;
    resolved
        .trim()
        .parse()
        .map_err(|_| PatchError::InvalidGffField {
            file: file.to_string(),
            detail: format!("invalid Double {raw:?}"),
        })
}

fn parse_float_tuple(
    file: &str,
    raw: &str,
    tokens: &TokenEnv,
    expected: usize,
) -> Result<Vec<f32>, PatchError> {
    let resolved = tokens.resolve_bare(raw)?;
    let trimmed = resolved
        .trim()
        .trim_start_matches(['(', '['])
        .trim_end_matches([')', ']']);
    let parts: Vec<f32> = trimmed
        .split([',', '|', ' ', '\t'])
        .filter(|s| !s.is_empty())
        .map(|s| s.parse::<f32>())
        .collect::<Result<_, _>>()
        .map_err(|_| PatchError::InvalidGffField {
            file: file.to_string(),
            detail: format!("invalid float tuple {raw:?}"),
        })?;
    if parts.len() != expected {
        return Err(PatchError::InvalidGffField {
            file: file.to_string(),
            detail: format!("expected {expected} floats, got {} in {raw:?}", parts.len()),
        });
    }
    Ok(parts)
}

// ---------------------------------------------------------------------------
// 6. [CompileList]
// ---------------------------------------------------------------------------

fn exec_compile_list(
    ini: &IniDoc,
    base: &BaseWorld<'_>,
    data_index: &DirIndex,
    state: &mut VirtualState,
    tokens: &TokenEnv,
    save_processed_scripts: bool,
) -> Result<(), PatchError> {
    let Some(list) = ini.section("CompileList") else {
        return Ok(());
    };
    let default_dest = get_meta(list, "DefaultDestination").unwrap_or("Override\\");
    let mut cached_catalog: Option<Catalog> = None;

    for (key, script_name) in list.entries() {
        let lower = key.to_ascii_lowercase();
        if is_section_meta_key(&lower) {
            continue;
        }
        let default_replace = if is_replace_entry_key(&lower) {
            true
        } else if lower.starts_with("file") {
            false
        } else {
            continue;
        };

        let catalog = match &cached_catalog {
            Some(c) => c,
            None => {
                let nw_bytes = if let Some(b) = state.files.get("override/nwscript.nss") {
                    b.clone()
                } else if let Some(loc) = find_in_resolver_ranks(
                    base.resolver,
                    "nwscript",
                    ResType::NSS,
                    Rank::Key,
                    Rank::Directory,
                    false,
                ) {
                    loc.read().map_err(|source| PatchError::Io {
                        context: "reading nwscript.nss".to_string(),
                        source,
                    })?
                } else {
                    return Err(PatchError::MissingResource {
                        resref: "nwscript".to_string(),
                        restype: ResType::NSS,
                    });
                };
                let nw_text = decode_script_text(&nw_bytes);
                let parsed = Catalog::parse(&nw_text).map_err(|err| PatchError::ScriptCompile {
                    script: "nwscript.nss".to_string(),
                    detail: err.to_string(),
                })?;
                cached_catalog = Some(parsed);
                cached_catalog.as_ref().expect("catalog initialized")
            }
        };

        let sub = ini.section(script_name).or_else(|| ini.section(key));
        let dest_raw = sub
            .and_then(|s| get_meta(s, "Destination"))
            .unwrap_or(default_dest);
        let dest = DestTarget::parse(dest_raw)?;

        let src_file = sub
            .and_then(|s| get_meta(s, "SourceFile"))
            .unwrap_or(script_name.as_str());
        let src_bytes = read_mod_file(data_index, src_file)?;
        let src_text = decode_script_text(&src_bytes);
        let expanded_src = tokens.expand_str(&src_text)?;

        let default_out_name = format!("{}.ncs", strip_nss_ext(script_name));
        let out_name_raw = sub
            .and_then(|s| get_meta(s, "Filename").or_else(|| get_meta(s, "SaveName")))
            .unwrap_or(&default_out_name);
        let out_name_lower = ensure_extension(&normalize_filename(out_name_raw)?, "ncs");
        let out_resref = out_name_lower
            .strip_suffix(".ncs")
            .unwrap_or(&out_name_lower)
            .to_string();

        let replace = match sub.and_then(|s| get_meta(s, "ReplaceFile")) {
            Some(v) => parse_bool("ReplaceFile", v)?,
            None => default_replace,
        };

        if save_processed_scripts {
            state
                .report
                .processed_scripts
                .insert(out_resref.clone(), expanded_src.clone());
        }

        let include_reader = |inc: &str| -> Option<Vec<u8>> {
            let inc_stem = strip_nss_ext(inc).to_ascii_lowercase();
            let inc_nss = format!("{inc_stem}.nss");
            if let Some(path) = data_index.get(&inc_nss)
                && let Ok(raw) = fs::read(path)
            {
                let text = decode_script_text(&raw);
                if let Ok(exp) = tokens.expand_str(&text) {
                    return Some(code_page_bytes(&exp));
                }
                return Some(raw);
            }
            if let Some(raw) = state.files.get(&format!("override/{inc_nss}")) {
                let text = decode_script_text(raw);
                if let Ok(exp) = tokens.expand_str(&text) {
                    return Some(code_page_bytes(&exp));
                }
                return Some(raw.clone());
            }
            find_in_resolver_ranks(
                base.resolver,
                &inc_stem,
                ResType::NSS,
                Rank::Key,
                Rank::Directory,
                false,
            )
            .and_then(|loc| loc.read().ok())
        };

        let failed = |err: script_ncs::compile::Error| PatchError::ScriptCompile {
            script: src_file.to_string(),
            detail: err.to_string(),
        };
        let items = script_items(
            &out_resref,
            &code_page_bytes(&expanded_src),
            &include_reader,
        )
        .map_err(failed)?;
        // A script without main or StartingConditional is an include file.
        // nwnnsscomp, the compiler that TSLPatcher runs, skips such a file
        // without an error, and HoloPatcher does the same.
        if !defines_entry(&out_resref, &items) {
            state.log(format!(
                "Skipped {src_file}: it has no main or StartingConditional, so it is an include file."
            ));
            continue;
        }
        let compiled = compile_items(&out_resref, &items, catalog, &[]).map_err(failed)?;

        if state.write_target(base, &dest, &out_name_lower, compiled.write(), replace)? {
            state.note_whole(&dest, &out_name_lower);
        }
    }

    Ok(())
}

fn decode_script_text(bytes: &[u8]) -> String {
    let raw = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    match std::str::from_utf8(raw) {
        Ok(s) => s.to_string(),
        Err(_) => code_page(raw),
    }
}

fn strip_nss_ext(name: &str) -> &str {
    let trimmed = name.trim();
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 4 && bytes[bytes.len() - 4..].eq_ignore_ascii_case(b".nss") {
        &trimmed[..bytes.len() - 4]
    } else {
        trimmed
    }
}

// ---------------------------------------------------------------------------
// 7. [HACKList]
// ---------------------------------------------------------------------------

fn exec_hack_list(
    ini: &IniDoc,
    base: &BaseWorld<'_>,
    data_index: &DirIndex,
    state: &mut VirtualState,
    tokens: &TokenEnv,
) -> Result<(), PatchError> {
    let Some(list) = ini.section("HACKList") else {
        return Ok(());
    };
    let default_dest = get_meta(list, "DefaultDestination").unwrap_or("Override\\");

    for (key, filename) in list.entries() {
        let lower = key.to_ascii_lowercase();
        if is_section_meta_key(&lower) {
            continue;
        }
        let default_replace = if is_replace_entry_key(&lower) {
            true
        } else if lower.starts_with("file") {
            false
        } else {
            continue;
        };

        let sub = ini.section(filename).or_else(|| ini.section(key));
        let dest_raw = sub
            .and_then(|s| get_meta(s, "Destination"))
            .unwrap_or(default_dest);
        let dest = DestTarget::parse(dest_raw)?;

        let out_name = sub
            .and_then(|s| get_meta(s, "Filename").or_else(|| get_meta(s, "SaveName")))
            .unwrap_or(filename.as_str());
        let out_name_lower = normalize_filename(out_name)?;

        let explicit_replace = match sub.and_then(|s| get_meta(s, "ReplaceFile")) {
            Some(v) => Some(parse_bool("ReplaceFile", v)?),
            None => None,
        };
        let replace = explicit_replace.unwrap_or(default_replace);
        // A replaced file starts from the mod's copy when the mod has one.
        let whole = replace && data_index.get(&normalize_rel_path(filename)?).is_some();

        let mut buf = if replace {
            if let Some(path) = data_index.get(&normalize_rel_path(filename)?) {
                fs::read(path).map_err(|source| PatchError::Io {
                    context: format!("reading mod file {}", path.display()),
                    source,
                })?
            } else if let Some(existing) = state.read_at_target(base, &dest, &out_name_lower)? {
                existing
            } else {
                return Err(PatchError::MissingModFile(filename.clone()));
            }
        } else if let Some(existing) = state.read_at_target(base, &dest, &out_name_lower)? {
            existing
        } else if let Some(path) = data_index.get(&normalize_rel_path(filename)?) {
            fs::read(path).map_err(|source| PatchError::Io {
                context: format!("reading mod file {}", path.display()),
                source,
            })?
        } else if !matches!(dest, DestTarget::Archive { .. })
            && let Ok((resref, restype)) = split_res_name(&out_name_lower)
            && let Some(loc) =
                find_in_resolver_ranks(base.resolver, &resref, restype, Rank::Key, Rank::Erf1, true)
        {
            loc.read().map_err(|source| PatchError::Io {
                context: format!("reading base resource {resref}.{restype}"),
                source,
            })?
        } else {
            return Err(PatchError::MissingModFile(filename.clone()));
        };

        if let Some(sub) = sub {
            for (h_key, h_val) in sub.entries() {
                if is_section_meta_key(&h_key.to_ascii_lowercase()) {
                    continue;
                }
                let offset =
                    parse_usize_radix(h_key).ok_or_else(|| PatchError::InvalidDirectiveValue {
                        key: h_key.clone(),
                        value: h_val.clone(),
                    })?;
                let resolved = tokens.resolve_bare(h_val)?;
                let value = parse_u32_radix(&resolved).ok_or_else(|| {
                    PatchError::InvalidDirectiveValue {
                        key: h_key.clone(),
                        value: h_val.clone(),
                    }
                })?;
                let end = offset.checked_add(4).filter(|&e| e <= buf.len()).ok_or(
                    PatchError::HackOutOfBounds {
                        file: out_name_lower.clone(),
                        offset,
                        len: 4,
                        file_len: buf.len(),
                    },
                )?;
                buf[offset..end].copy_from_slice(&value.to_be_bytes());
            }
        }

        state.write_target(base, &dest, &out_name_lower, buf, true)?;
        if whole {
            state.note_whole(&dest, &out_name_lower);
        }
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// 8. [SSFList]
// ---------------------------------------------------------------------------

fn exec_ssf_list(
    ini: &IniDoc,
    base: &BaseWorld<'_>,
    data_index: &DirIndex,
    state: &mut VirtualState,
    tokens: &TokenEnv,
) -> Result<(), PatchError> {
    let Some(list) = ini.section("SSFList") else {
        return Ok(());
    };
    let default_dest = get_meta(list, "DefaultDestination").unwrap_or("Override\\");

    for (key, filename) in list.entries() {
        let lower = key.to_ascii_lowercase();
        if is_section_meta_key(&lower) {
            continue;
        }
        let default_replace = if is_replace_entry_key(&lower) {
            true
        } else if lower.starts_with("file") {
            false
        } else {
            continue;
        };

        let sub = ini.section(filename).or_else(|| ini.section(key));
        let dest_raw = sub
            .and_then(|s| get_meta(s, "Destination"))
            .unwrap_or(default_dest);
        let dest = DestTarget::parse(dest_raw)?;

        let out_name = sub
            .and_then(|s| get_meta(s, "Filename").or_else(|| get_meta(s, "SaveName")))
            .unwrap_or(filename.as_str());
        let out_name_lower = ensure_extension(&normalize_filename(out_name)?, "ssf");

        let replace = match sub.and_then(|s| get_meta(s, "ReplaceFile")) {
            Some(v) => parse_bool("ReplaceFile", v)?,
            None => default_replace,
        };

        // A replaced file starts from the mod's copy when the mod has one.
        let whole = replace && data_index.get(&normalize_rel_path(filename)?).is_some();
        let mut ssf = if whole && let Some(path) = data_index.get(&normalize_rel_path(filename)?) {
            let bytes = fs::read(path).map_err(|source| PatchError::Io {
                context: format!("reading mod SSF {}", path.display()),
                source,
            })?;
            Ssf::parse(&bytes).map_err(|source| PatchError::Format {
                context: format!("parsing mod SSF {filename}"),
                source,
            })?
        } else if let Some(existing) = state.read_at_target(base, &dest, &out_name_lower)? {
            Ssf::parse(&existing).map_err(|source| PatchError::Format {
                context: format!("parsing SSF {out_name_lower}"),
                source,
            })?
        } else if let Some(path) = data_index.get(&normalize_rel_path(filename)?) {
            let bytes = fs::read(path).map_err(|source| PatchError::Io {
                context: format!("reading mod SSF {}", path.display()),
                source,
            })?;
            Ssf::parse(&bytes).map_err(|source| PatchError::Format {
                context: format!("parsing mod SSF {filename}"),
                source,
            })?
        } else if !matches!(dest, DestTarget::Archive { .. })
            && let Ok((resref, restype)) = split_res_name(&out_name_lower)
            && let Some(loc) =
                find_in_resolver_ranks(base.resolver, &resref, restype, Rank::Key, Rank::Erf1, true)
        {
            let bytes = loc.read().map_err(|source| PatchError::Io {
                context: format!("reading base SSF {resref}.{restype}"),
                source,
            })?;
            Ssf::parse(&bytes).map_err(|source| PatchError::Format {
                context: format!("parsing base SSF {out_name_lower}"),
                source,
            })?
        } else {
            Ssf {
                offset: 12,
                strrefs: vec![u32::MAX; 28],
            }
        };
        if ssf.strrefs.len() < 28 {
            ssf.strrefs.resize(28, u32::MAX);
        }

        if let Some(sub) = sub {
            for (slot_key, slot_val) in sub.entries() {
                if is_section_meta_key(&slot_key.to_ascii_lowercase()) {
                    continue;
                }
                let slot_idx =
                    ssf_slot_index(slot_key).ok_or_else(|| PatchError::InvalidDirectiveValue {
                        key: slot_key.clone(),
                        value: slot_val.clone(),
                    })?;
                ssf.strrefs[slot_idx] = tokens.resolve_strref(slot_val)?;
            }
        }

        state.write_target(base, &dest, &out_name_lower, ssf.write(), true)?;
        if whole {
            state.note_whole(&dest, &out_name_lower);
        }
    }

    Ok(())
}

fn ssf_slot_index(key: &str) -> Option<usize> {
    let normalized: String = key
        .trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|c| !c.is_ascii_whitespace())
        .collect();
    Some(match normalized.as_str() {
        "battlecry1" => 0,
        "battlecry2" => 1,
        "battlecry3" => 2,
        "battlecry4" => 3,
        "battlecry5" => 4,
        "battlecry6" => 5,
        "selected1" => 6,
        "selected2" => 7,
        "selected3" => 8,
        "attack1" => 9,
        "attack2" => 10,
        "attack3" => 11,
        "pain1" => 12,
        "pain2" => 13,
        "lowhealth" => 14,
        "death" | "dead" => 15,
        "criticalhit" => 16,
        "targetimmune" => 17,
        "placemine" => 18,
        "disarmmine" => 19,
        "stealthon" => 20,
        "search" => 21,
        "picklockstart" => 22,
        "picklockfail" => 23,
        "picklockdone" => 24,
        "leaveparty" => 25,
        "rejoinparty" => 26,
        "poisoned" => 27,
        _ => return None,
    })
}

// ---------------------------------------------------------------------------
// Shared Helpers
// ---------------------------------------------------------------------------

fn read_mod_file(data_index: &DirIndex, name: &str) -> Result<Vec<u8>, PatchError> {
    let norm = normalize_rel_path(name)?;
    let path = data_index
        .get(&norm)
        .ok_or_else(|| PatchError::MissingModFile(name.to_string()))?;
    fs::read(path).map_err(|source| PatchError::Io {
        context: format!("reading mod file {}", path.display()),
        source,
    })
}

fn normalize_filename(raw: &str) -> Result<String, PatchError> {
    let norm = normalize_rel_path(raw)?;
    let name = norm.rsplit('/').next().unwrap_or(&norm).to_string();
    if name.is_empty() {
        return Err(PatchError::InvalidPath(raw.to_string()));
    }
    Ok(name)
}

fn ensure_extension(filename_lower: &str, ext: &str) -> String {
    let suffix = format!(".{ext}");
    if filename_lower.ends_with(&suffix) {
        filename_lower.to_string()
    } else {
        format!("{filename_lower}{suffix}")
    }
}

fn split_res_name(filename_lower: &str) -> Result<(String, ResType), PatchError> {
    let Some((stem, ext)) = filename_lower.rsplit_once('.') else {
        return Err(PatchError::InvalidPath(format!(
            "resource filename missing extension: {filename_lower:?}"
        )));
    };
    let restype = ResType::from_extension(ext).ok_or_else(|| {
        PatchError::InvalidPath(format!(
            "unknown resource extension .{ext} in {filename_lower:?}"
        ))
    })?;
    Ok((stem.to_string(), restype))
}

fn validate_resref(name: &str) -> Result<(), PatchError> {
    if name.is_empty() || name.len() > 16 || !name.is_ascii() || name.bytes().any(|b| b == 0) {
        return Err(PatchError::ResRefTooLong(name.to_string()));
    }
    Ok(())
}

/// GFF `CResRef` field values may be empty (`""`) to clear a script/sound/VO
/// reference, while labels and filenames remain non-empty via `validate_resref`.
fn validate_gff_resref(name: &str) -> Result<(), PatchError> {
    if name.is_empty() {
        return Ok(());
    }
    validate_resref(name)
}

fn parse_hex_bytes(raw: &str) -> Result<Vec<u8>, String> {
    let cleaned: String = raw
        .trim()
        .strip_prefix("0x")
        .or_else(|| raw.trim().strip_prefix("0X"))
        .unwrap_or(raw.trim())
        .chars()
        .filter(|c| !c.is_ascii_whitespace())
        .collect();
    if !cleaned.len().is_multiple_of(2) {
        return Err(format!("odd number of hex digits in {raw:?}"));
    }
    let mut out = Vec::with_capacity(cleaned.len() / 2);
    let (pairs, _) = cleaned.as_bytes().as_chunks::<2>();
    for pair in pairs {
        let s = std::str::from_utf8(pair).map_err(|_| "invalid utf-8 in hex".to_string())?;
        let byte =
            u8::from_str_radix(s, 16).map_err(|_| format!("invalid hex byte {s:?} in {raw:?}"))?;
        out.push(byte);
    }
    Ok(out)
}
