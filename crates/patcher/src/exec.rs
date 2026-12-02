use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use fmt_odyssey::ResType;
use fmt_odyssey::erf::Erf;
use fmt_odyssey::gff::{Gff, GffField, GffStruct, GffValue, LocString};
use fmt_odyssey::rim::Rim;
use fmt_odyssey::ssf::Ssf;
use fmt_odyssey::text::{code_page, code_page_bytes};
use fmt_odyssey::tlk::{self, Tlk, TlkEntry};
use fmt_odyssey::twoda::TwoDa;
use script_ncs::Catalog;
use script_ncs::compile::compile as compile_nss;
use vfs::DirIndex;
use vfs::resolver::{Rank, Resolver};

use crate::PatchError;
use crate::ini::{
    ArchiveTargetKind, DestTarget, IniDoc, IniSection, NamespaceSelector, normalize_rel_path,
    parse_bool, select_namespace,
};
use crate::tokens::{TokenEnv, eval_high, parse_u32_radix, parse_usize_radix};

/// Read-only view of the base game installation used during virtual patching.
pub struct BaseWorld<'a> {
    pub index: &'a DirIndex,
    pub resolver: &'a Resolver,
}

/// One mod entry in an ordered virtual patch chain.
#[derive(Debug, Clone, Copy)]
pub struct ModStep<'a> {
    pub mod_root: &'a Path,
    pub selector: Option<NamespaceSelector<'a>>,
}

/// Execution summary and optional diagnostic artifacts returned by virtual patching.
#[derive(Debug, Clone, Default)]
pub struct PatchReport {
    pub mods_applied: Vec<String>,
    pub files_written: BTreeMap<String, usize>,
    pub skipped_existing: Vec<String>,
    pub tlk_appended: usize,
    pub tlk_modified: usize,
    pub log_level: u8,
    pub plaintext_log: Option<String>,
    pub processed_scripts: BTreeMap<String, String>,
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
            let target = out_dir.join(rel);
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

impl VirtualArchive {
    fn from_bytes(
        kind: ArchiveTargetKind,
        archive_path: &str,
        bytes: &[u8],
    ) -> Result<Self, PatchError> {
        let raw_entries = match kind {
            ArchiveTargetKind::Erf(expected_kind) => {
                let erf = Erf::parse(bytes).map_err(|source| PatchError::Format {
                    context: format!("parsing ERF archive {archive_path:?}"),
                    source,
                })?;
                let actual_kind = erf.kind;
                let _ = expected_kind;
                let mut out = Vec::with_capacity(erf.entries.len());
                for entry in erf.entries {
                    let start = entry.offset as usize;
                    let end = start.checked_add(entry.size as usize).ok_or_else(|| {
                        PatchError::ArchiveWrite {
                            archive: archive_path.to_string(),
                            detail: "entry offset overflow".to_string(),
                        }
                    })?;
                    let slice = bytes
                        .get(start..end)
                        .ok_or_else(|| PatchError::ArchiveWrite {
                            archive: archive_path.to_string(),
                            detail: format!(
                                "entry {}.{} out of bounds",
                                entry.resref, entry.restype
                            ),
                        })?;
                    out.push((entry.resref, entry.restype, slice.to_vec()));
                }
                return Ok(VirtualArchive {
                    kind: ArchiveTargetKind::Erf(actual_kind),
                    entries: out,
                });
            }
            ArchiveTargetKind::Rim => {
                let rim = Rim::parse(bytes).map_err(|source| PatchError::Format {
                    context: format!("parsing RIM archive {archive_path:?}"),
                    source,
                })?;
                let mut out = Vec::with_capacity(rim.entries.len());
                for entry in rim.entries {
                    let start = entry.offset as usize;
                    let end = start.checked_add(entry.size as usize).ok_or_else(|| {
                        PatchError::ArchiveWrite {
                            archive: archive_path.to_string(),
                            detail: "entry offset overflow".to_string(),
                        }
                    })?;
                    let slice = bytes
                        .get(start..end)
                        .ok_or_else(|| PatchError::ArchiveWrite {
                            archive: archive_path.to_string(),
                            detail: format!(
                                "entry {}.{} out of bounds",
                                entry.resref, entry.restype
                            ),
                        })?;
                    out.push((entry.resref, entry.restype, slice.to_vec()));
                }
                out
            }
        };
        Ok(VirtualArchive {
            kind,
            entries: raw_entries,
        })
    }

    fn contains(&self, resref: &str, restype: ResType) -> bool {
        self.entries
            .iter()
            .any(|(r, t, _)| r.eq_ignore_ascii_case(resref) && *t == restype)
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
            .find(|(r, t, _)| *r == lower && *t == restype)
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
            } else if let Some(found) = base.resolver.find("dialog", ResType::TLK)
                && found.layer.rank == Rank::Directory
            {
                let bytes = found.location.read().map_err(|source| PatchError::Io {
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

    fn load_archive_ro(
        &self,
        base: &BaseWorld<'_>,
        archive_path: &str,
        kind: ArchiveTargetKind,
    ) -> Result<Option<VirtualArchive>, PatchError> {
        if let Some(arch) = self.archives.get(archive_path) {
            return Ok(Some(arch.clone()));
        }
        if let Some(bytes) = self.files.get(archive_path) {
            return VirtualArchive::from_bytes(kind, archive_path, bytes).map(Some);
        }
        if let Some(copy) = base.index.copies(archive_path).last() {
            let bytes = fs::read(copy.path).map_err(|source| PatchError::Io {
                context: format!("reading archive {}", copy.path.display()),
                source,
            })?;
            return VirtualArchive::from_bytes(kind, archive_path, &bytes).map(Some);
        }
        Ok(None)
    }

    fn load_archive_mut(
        &mut self,
        base: &BaseWorld<'_>,
        archive_path: &str,
        kind: ArchiveTargetKind,
    ) -> Result<&mut VirtualArchive, PatchError> {
        if !self.archives.contains_key(archive_path) {
            let loaded = if let Some(bytes) = self.files.get(archive_path) {
                VirtualArchive::from_bytes(kind, archive_path, bytes)?
            } else if let Some(copy) = base.index.copies(archive_path).last() {
                let bytes = fs::read(copy.path).map_err(|source| PatchError::Io {
                    context: format!("reading archive {}", copy.path.display()),
                    source,
                })?;
                VirtualArchive::from_bytes(kind, archive_path, &bytes)?
            } else {
                match kind {
                    ArchiveTargetKind::Erf(erf_kind) => VirtualArchive {
                        kind: ArchiveTargetKind::Erf(erf_kind),
                        entries: Vec::new(),
                    },
                    ArchiveTargetKind::Rim => {
                        return Err(PatchError::MissingArchive(archive_path.to_string()));
                    }
                }
            };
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
        if !base.index.copies(rel).is_empty() {
            return true;
        }
        if let Some(rest) = rel.strip_prefix("override/")
            && let Some((stem, ext)) = rest.rsplit_once('.')
            && let Some(restype) = ResType::from_extension(ext)
            && let Some(found) = base.resolver.find(stem, restype)
            && found.layer.rank == Rank::Directory
        {
            return true;
        }
        false
    }

    fn target_exists(
        &self,
        base: &BaseWorld<'_>,
        dest: &DestTarget,
        filename_lower: &str,
    ) -> Result<bool, PatchError> {
        match dest {
            DestTarget::Root | DestTarget::Dir(_) => {
                let rel = dest
                    .loose_path(filename_lower)
                    .expect("non-archive has loose path");
                Ok(self.loose_exists(base, &rel))
            }
            DestTarget::Archive { path, kind } => {
                let (resref, restype) = split_res_name(filename_lower)?;
                let Some(arch) = self.load_archive_ro(base, path, *kind)? else {
                    return Ok(false);
                };
                Ok(arch.contains(&resref, restype))
            }
        }
    }

    fn read_at_target(
        &self,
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
                if let Some(copy) = base.index.copies(&rel).last() {
                    let bytes = fs::read(copy.path).map_err(|source| PatchError::Io {
                        context: format!("reading base file {}", copy.path.display()),
                        source,
                    })?;
                    return Ok(Some(bytes));
                }
                if rel.starts_with("override/")
                    && let Ok((resref, restype)) = split_res_name(filename_lower)
                    && let Some(bytes) = base.resolver.read(&resref, restype)
                {
                    return Ok(Some(bytes));
                }
                Ok(None)
            }
            DestTarget::Archive { path, kind } => {
                let (resref, restype) = split_res_name(filename_lower)?;
                let Some(arch) = self.load_archive_ro(base, path, *kind)? else {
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

    fn read_two_da(&self, base: &BaseWorld<'_>, table_stem: &str) -> Result<TwoDa, PatchError> {
        let filename = format!("{table_stem}.2da");
        let bytes = if let Some(b) = self.files.get(&format!("override/{filename}")) {
            b.clone()
        } else if let Some(b) = base.resolver.read(table_stem, ResType::TWO_DA) {
            b
        } else {
            return Err(PatchError::MissingResource {
                resref: table_stem.to_string(),
                restype: ResType::TWO_DA,
            });
        };
        TwoDa::parse(&bytes).map_err(|source| PatchError::Format {
            context: format!("parsing {filename}"),
            source,
        })
    }

    fn finalize(mut self) -> Result<VirtualPatchOutput, PatchError> {
        if self.tlk_dirty
            && let Some(tlk) = self.tlk.take()
        {
            self.files.insert("dialog.tlk".to_string(), tlk.write());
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
    let mut state = VirtualState::new();
    for step in steps {
        execute_single_mod(base, &mut state, step.mod_root, step.selector)?;
    }
    state.finalize()
}

fn execute_single_mod(
    base: &BaseWorld<'_>,
    state: &mut VirtualState,
    mod_root: &Path,
    selector: Option<NamespaceSelector<'_>>,
) -> Result<(), PatchError> {
    let ns = select_namespace(mod_root, selector)?;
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
    exec_gff_list(&ini, base, &data_index, state, &tokens)?;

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
        && base.resolver.find(&resref, restype).is_some()
    {
        return true;
    }
    false
}

// ---------------------------------------------------------------------------
// 2. [TLKList]
// ---------------------------------------------------------------------------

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
    let append_filename = section
        .get("AppendFile")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("append.tlk");

    let needs_append_file = section.entries().iter().any(|(k, v)| {
        let lower = k.to_ascii_lowercase();
        if lower.starts_with("strref") && lower.len() > 6 {
            return true;
        }
        if lower.starts_with("modify") {
            let sub = ini.section(v).or_else(|| ini.section(k));
            return sub.is_some_and(|s| s.get("AppendIndex").is_some());
        }
        false
    });

    let append_tlk = if needs_append_file {
        let append_bytes = read_mod_file(data_index, append_filename)?;
        Some(
            Tlk::parse(&append_bytes).map_err(|source| PatchError::Format {
                context: format!("parsing TLK append table {append_filename:?}"),
                source,
            })?,
        )
    } else {
        None
    };

    for (key, val) in section.entries() {
        let lower = key.to_ascii_lowercase();
        if lower == "appendfile" || lower.starts_with('!') {
            continue;
        }
        if lower.starts_with("strref") && lower.len() > 6 {
            let append_idx =
                parse_usize_radix(val).ok_or_else(|| PatchError::InvalidDirectiveValue {
                    key: key.clone(),
                    value: val.clone(),
                })?;
            let src_tlk = append_tlk.as_ref().expect("append_tlk loaded");
            let entry = src_tlk
                .entries
                .get(append_idx)
                .ok_or(PatchError::TlkIndexOutOfBounds {
                    index: append_idx,
                    len: src_tlk.entries.len(),
                })?;
            let allocated = state.ensure_tlk(base)?.append(entry.clone());
            state.tlk_dirty = true;
            state.report.tlk_appended += 1;
            tokens.bind_strref(&lower, allocated);
            state.log(format!("TLK append {key} -> strref {allocated}"));
            continue;
        }
        if lower.starts_with("modify") {
            let sub = ini.section(val).or_else(|| ini.section(key)).or_else(|| {
                let suffix = lower.strip_prefix("modify").unwrap_or("");
                ini.section(&format!("StrRef{suffix}"))
            });

            let target_str = sub.and_then(|s| s.get("StrRef")).unwrap_or(val.as_str());
            let target_idx = tokens.resolve_strref(target_str)? as usize;

            let vtlk = state.ensure_tlk(base)?;
            let len = vtlk.entries.len();
            if target_idx >= len {
                return Err(PatchError::TlkIndexOutOfBounds {
                    index: target_idx,
                    len,
                });
            }

            if let Some(sub) = sub {
                if let Some(append_idx_raw) = sub.get("AppendIndex") {
                    let append_idx = parse_usize_radix(append_idx_raw).ok_or_else(|| {
                        PatchError::InvalidDirectiveValue {
                            key: "AppendIndex".to_string(),
                            value: append_idx_raw.to_string(),
                        }
                    })?;
                    let src_tlk = append_tlk.as_ref().expect("append_tlk loaded");
                    let replacement =
                        src_tlk
                            .entries
                            .get(append_idx)
                            .ok_or(PatchError::TlkIndexOutOfBounds {
                                index: append_idx,
                                len: src_tlk.entries.len(),
                            })?;
                    vtlk.entries[target_idx] = replacement.clone();
                }

                let entry = &mut vtlk.entries[target_idx];
                apply_tlk_entry_overrides(entry, sub, tokens)?;
            }
            state.tlk_dirty = true;
            state.report.tlk_modified += 1;
            state.log(format!("TLK modify {target_idx}"));
        }
    }

    Ok(())
}

fn apply_tlk_entry_overrides(
    entry: &mut TlkEntry,
    sub: &IniSection,
    tokens: &TokenEnv,
) -> Result<(), PatchError> {
    if let Some(flags_raw) = sub.get("Flags") {
        entry.flags =
            parse_u32_radix(flags_raw).ok_or_else(|| PatchError::InvalidDirectiveValue {
                key: "Flags".to_string(),
                value: flags_raw.to_string(),
            })?;
    }
    if let Some(text_raw) = sub.get("Text") {
        let expanded = tokens.expand_str(text_raw)?;
        entry.text = code_page_bytes(&expanded);
        if !entry.text.is_empty() {
            entry.flags |= tlk::TEXT_PRESENT;
        }
    }
    if let Some(sound_raw) = sub.get("Sound") {
        let expanded = tokens.expand_str(sound_raw)?;
        let trimmed = expanded.trim();
        if !trimmed.is_empty() {
            validate_resref(trimmed)?;
            entry.sound = trimmed.to_ascii_lowercase();
            entry.flags |= tlk::SOUND_PRESENT;
        } else {
            entry.sound.clear();
        }
    }
    if let Some(len_raw) = sub.get("SoundLength") {
        let parsed: f32 =
            len_raw
                .trim()
                .parse()
                .map_err(|_| PatchError::InvalidDirectiveValue {
                    key: "SoundLength".to_string(),
                    value: len_raw.to_string(),
                })?;
        entry.sound_length = parsed.to_bits();
        entry.flags |= tlk::SOUND_LENGTH_PRESENT;
    }
    if let Some(vol_raw) = sub.get("VolumeVariance") {
        entry.volume_variance =
            parse_u32_radix(vol_raw).ok_or_else(|| PatchError::InvalidDirectiveValue {
                key: "VolumeVariance".to_string(),
                value: vol_raw.to_string(),
            })?;
    }
    if let Some(pitch_raw) = sub.get("PitchVariance") {
        entry.pitch_variance =
            parse_u32_radix(pitch_raw).ok_or_else(|| PatchError::InvalidDirectiveValue {
                key: "PitchVariance".to_string(),
                value: pitch_raw.to_string(),
            })?;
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
    let list_default_dest = list.get("!DefaultDestination");

    for (folder_key, folder_dest_raw) in list.entries() {
        if folder_key.starts_with('!') {
            continue;
        }
        let Some(folder_sec) = ini.section(folder_key) else {
            continue;
        };
        let sec_default_dest = folder_sec
            .get("!DefaultDestination")
            .or(Some(folder_dest_raw.as_str()))
            .or(list_default_dest)
            .unwrap_or("");
        let sec_replace = match folder_sec.get("!ReplaceFile") {
            Some(v) => Some(parse_bool("!ReplaceFile", v)?),
            None => None,
        };

        for (key, source_name) in folder_sec.entries() {
            let lower = key.to_ascii_lowercase();
            if lower.starts_with('!') {
                continue;
            }
            let directive_replace = if lower.starts_with("replace") {
                true
            } else if lower.starts_with("file") {
                sec_replace.unwrap_or(false)
            } else {
                continue;
            };

            let file_sub = ini.section(source_name).or_else(|| ini.section(key));
            let dest_raw = file_sub
                .and_then(|s| s.get("!Destination"))
                .unwrap_or(sec_default_dest);
            let dest = DestTarget::parse(dest_raw)?;

            let out_name = file_sub
                .and_then(|s| s.get("!Filename").or_else(|| s.get("!SaveName")))
                .unwrap_or(source_name.as_str());
            let out_name_lower = normalize_filename(out_name)?;

            let replace = match file_sub.and_then(|s| s.get("!ReplaceFile")) {
                Some(v) => parse_bool("!ReplaceFile", v)?,
                None => directive_replace,
            };

            let bytes = read_mod_file(data_index, source_name)?;
            state.write_target(base, &dest, &out_name_lower, bytes, replace)?;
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
    _data_index: &DirIndex,
    state: &mut VirtualState,
    tokens: &mut TokenEnv,
) -> Result<(), PatchError> {
    let Some(list) = ini.section("2DAList") else {
        return Ok(());
    };
    let default_dest = list.get("!DefaultDestination").unwrap_or("Override\\");

    for (key, val) in list.entries() {
        let lower = key.to_ascii_lowercase();
        if lower.starts_with('!') {
            continue;
        }
        if lower.starts_with("2dalink") {
            resolve_2da_link_directive(ini, base, state, tokens, key, val)?;
            continue;
        }
        if !lower.starts_with("table") {
            continue;
        }

        let table_sub = ini.section(val).or_else(|| ini.section(key));
        let dest_raw = table_sub
            .and_then(|s| s.get("!Destination"))
            .unwrap_or(default_dest);
        let dest = DestTarget::parse(dest_raw)?;

        let out_filename = table_sub
            .and_then(|s| s.get("!Filename").or_else(|| s.get("!SaveName")))
            .unwrap_or(val.as_str());
        let out_filename_lower = ensure_extension(&normalize_filename(out_filename)?, "2da");
        let table_stem = val
            .trim()
            .to_ascii_lowercase()
            .strip_suffix(".2da")
            .unwrap_or(&val.trim().to_ascii_lowercase())
            .to_string();

        let replace = match table_sub.and_then(|s| s.get("!ReplaceFile")) {
            Some(v) => parse_bool("!ReplaceFile", v)?,
            None => true,
        };

        let mut table =
            if let Some(existing) = state.read_at_target(base, &dest, &out_filename_lower)? {
                TwoDa::parse(&existing).map_err(|source| PatchError::Format {
                    context: format!("parsing {out_filename_lower}"),
                    source,
                })?
            } else {
                state.read_two_da(base, &table_stem)?
            };

        if let Some(sub) = table_sub {
            for (act_key, act_val) in sub.entries() {
                let act_lower = act_key.to_ascii_lowercase();
                if act_lower.starts_with('!') {
                    continue;
                }
                if act_lower.starts_with("2dalink") {
                    resolve_2da_link_directive(ini, base, state, tokens, act_key, act_val)?;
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
        state.write_target(base, &dest, &out_filename_lower, serialized, replace)?;
    }

    Ok(())
}

fn resolve_2da_link_directive(
    ini: &IniDoc,
    base: &BaseWorld<'_>,
    state: &VirtualState,
    tokens: &mut TokenEnv,
    key: &str,
    val: &str,
) -> Result<(), PatchError> {
    let link_key = key.trim().to_ascii_lowercase();
    let (table_name, column, match_raw, return_col) = if let Some((t, rest)) = val.split_once(':')
        && let Some((c, m)) = rest.split_once(':')
    {
        (
            t.trim().to_string(),
            c.trim().to_string(),
            m.trim().to_string(),
            "RowIndex".to_string(),
        )
    } else if let Some(sub) = ini.section(val).or_else(|| ini.section(key)) {
        let t = sub
            .get("Table")
            .ok_or_else(|| PatchError::LinkLookupFailed(format!("{key}: missing Table=")))?
            .trim()
            .to_string();
        let c = sub
            .get("Column")
            .ok_or_else(|| PatchError::LinkLookupFailed(format!("{key}: missing Column=")))?
            .trim()
            .to_string();
        let m = sub
            .get("Value")
            .ok_or_else(|| PatchError::LinkLookupFailed(format!("{key}: missing Value=")))?
            .trim()
            .to_string();
        let ret = sub
            .get("ReturnColumn")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("RowIndex")
            .to_string();
        (t, c, m, ret)
    } else {
        return Err(PatchError::LinkLookupFailed(format!(
            "invalid 2DALINK directive {key}={val}"
        )));
    };

    let stem = table_name
        .to_ascii_lowercase()
        .strip_suffix(".2da")
        .unwrap_or(&table_name.to_ascii_lowercase())
        .to_string();
    let table = state
        .read_two_da(base, &stem)
        .map_err(|e| PatchError::LinkLookupFailed(format!("{table_name}: {e}")))?;
    let expanded_match = tokens.expand_str(&match_raw)?;
    let row_idx = table.find(&column, expanded_match.trim()).ok_or_else(|| {
        PatchError::LinkLookupFailed(format!(
            "{table_name}:{column}={expanded_match:?} not found"
        ))
    })?;
    let captured = capture_2da_value(&stem, &table, row_idx, &return_col)?;
    tokens.bind_2da_link(&link_key, captured);
    Ok(())
}

fn eval_2da_cell(tokens: &TokenEnv, raw: &str, high: usize) -> Result<String, PatchError> {
    let expanded = tokens.expand_str(raw)?;
    if let Some(evaluated) = eval_high(&expanded, high)? {
        return Ok(evaluated);
    }
    Ok(expanded)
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
        let expanded = tokens.expand_str(raw_idx)?;
        let high = table.cells.len().checked_sub(1);
        let idx_str = if let Some(h) = high
            && let Some(val) = eval_high(&expanded, h)?
        {
            val
        } else if expanded.trim().to_ascii_lowercase().starts_with("high()") {
            return Err(PatchError::RowOutOfBounds {
                table: table_name.to_string(),
                index: 0,
                len: 0,
            });
        } else {
            expanded
        };
        let idx = parse_usize_radix(&idx_str).ok_or_else(|| PatchError::InvalidDirectiveValue {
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
        let expanded = tokens.expand_str(raw_lbl)?;
        if expanded.trim().eq_ignore_ascii_case("high()") {
            let last = table
                .cells
                .len()
                .checked_sub(1)
                .ok_or_else(|| PatchError::RowNotFound {
                    table: table_name.to_string(),
                    selector: "RowLabel=High()".to_string(),
                })?;
            return Ok((last, RowSelectorKind::RowLabel));
        }
        let idx =
            find_2da_row_by_label(table, &expanded).ok_or_else(|| PatchError::RowNotFound {
                table: table_name.to_string(),
                selector: format!("RowLabel={expanded}"),
            })?;
        return Ok((idx, RowSelectorKind::RowLabel));
    }

    if let Some(raw_li) = sub.get("LabelIndex") {
        let expanded = tokens.expand_str(raw_li)?;
        let idx = table
            .find("label", expanded.trim())
            .ok_or_else(|| PatchError::RowNotFound {
                table: table_name.to_string(),
                selector: format!("LabelIndex={expanded}"),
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

fn is_row_control_key(lower: &str) -> bool {
    lower == "rowindex"
        || lower == "rowlabel"
        || lower == "labelindex"
        || lower == "exclusivecolumn"
        || lower.starts_with("2damemory")
        || lower.starts_with("store2dalink")
        || lower.starts_with('!')
}

fn apply_2da_row_mutations_and_captures(
    table_name: &str,
    table: &mut TwoDa,
    row_idx: usize,
    sub: &IniSection,
    tokens: &mut TokenEnv,
    apply_row_label: bool,
) -> Result<(), PatchError> {
    let high = table.cells.len().saturating_sub(1);
    if apply_row_label && let Some(raw_label) = sub.get("RowLabel") {
        let expanded = tokens.expand_str(raw_label)?;
        let label_text = if expanded.trim().eq_ignore_ascii_case("high()") {
            row_idx.to_string()
        } else {
            eval_high(&expanded, high)?.unwrap_or(expanded)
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
        let val = eval_2da_cell(tokens, v, high)?;
        table.cells[row_idx][col_idx] = code_page_bytes(&val);
    }

    for (k, v) in sub.entries() {
        let lower = k.to_ascii_lowercase();
        if lower.starts_with("2damemory") && lower.len() > 9 {
            let captured = capture_2da_value(table_name, table, row_idx, v)?;
            tokens.bind_2da_memory(&lower, captured);
        } else if let Some(suffix) = lower.strip_prefix("store2dalink") {
            if suffix.is_empty() {
                let target_lower = v.trim().to_ascii_lowercase();
                if let Some(mem_val) = tokens.memory_2da.get(&target_lower).cloned() {
                    tokens.bind_2da_link("2dalink0", mem_val.clone());
                    if let Some(num) = target_lower.strip_prefix("2damemory")
                        && !num.is_empty()
                    {
                        tokens.bind_2da_link(&format!("2dalink{num}"), mem_val);
                    }
                } else {
                    let captured = capture_2da_value(table_name, table, row_idx, v)?;
                    tokens.bind_2da_link("2dalink0", captured);
                }
            } else {
                let captured = capture_2da_value(table_name, table, row_idx, v)?;
                tokens.bind_2da_link(&format!("2dalink{suffix}"), captured);
            }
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

fn apply_2da_add_row(
    table_name: &str,
    table: &mut TwoDa,
    sub: &IniSection,
    tokens: &mut TokenEnv,
) -> Result<(), PatchError> {
    let row_idx = if let Some(excl_col) = sub
        .get("ExclusiveColumn")
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let excl_raw = sub.get(excl_col).unwrap_or("****");
        let pre_high = table.cells.len().saturating_sub(1);
        let excl_val = eval_2da_cell(tokens, excl_raw, pre_high)?;
        if let Some(existing) = find_exclusive_row(table_name, table, excl_col, &excl_val)? {
            existing
        } else {
            push_blank_2da_row(table)
        }
    } else {
        push_blank_2da_row(table)
    };
    apply_2da_row_mutations_and_captures(table_name, table, row_idx, sub, tokens, true)
}

fn apply_2da_change_row(
    table_name: &str,
    table: &mut TwoDa,
    sub: &IniSection,
    tokens: &mut TokenEnv,
) -> Result<(), PatchError> {
    let (row_idx, sel_kind) = select_2da_row(table_name, table, sub, tokens)?;
    let apply_label = sel_kind != RowSelectorKind::RowLabel;
    apply_2da_row_mutations_and_captures(table_name, table, row_idx, sub, tokens, apply_label)
}

fn apply_2da_copy_row(
    table_name: &str,
    table: &mut TwoDa,
    sub: &IniSection,
    tokens: &mut TokenEnv,
) -> Result<(), PatchError> {
    let (src_idx, sel_kind) = select_2da_row(table_name, table, sub, tokens)?;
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
            let pre_high = table.cells.len().saturating_sub(1);
            eval_2da_cell(tokens, override_raw, pre_high)?
        } else {
            code_page(&table.cells[src_idx][col_idx])
        };
        if let Some(existing) = find_exclusive_row(table_name, table, excl_col, &excl_val)? {
            existing
        } else {
            let new_idx = table.cells.len();
            let cloned_row = table.cells[src_idx].clone();
            table.row_labels.push(new_idx.to_string().into_bytes());
            table.cells.push(cloned_row);
            new_idx
        }
    } else {
        let new_idx = table.cells.len();
        let cloned_row = table.cells[src_idx].clone();
        table.row_labels.push(new_idx.to_string().into_bytes());
        table.cells.push(cloned_row);
        new_idx
    };

    let apply_label = sel_kind != RowSelectorKind::RowLabel;
    apply_2da_row_mutations_and_captures(table_name, table, row_idx, sub, tokens, apply_label)
}

fn apply_2da_add_column(
    table_name: &str,
    table: &mut TwoDa,
    sub: &IniSection,
    tokens: &TokenEnv,
) -> Result<(), PatchError> {
    let col_label = sub
        .get("ColumnLabel")
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| PatchError::InvalidDirectiveValue {
            key: "ColumnLabel".to_string(),
            value: String::new(),
        })?;
    let allow_dup = match sub.get("AllowDuplicate") {
        Some(v) => parse_bool("AllowDuplicate", v)?,
        None => false,
    };
    if !allow_dup && table.column(col_label).is_some() {
        return Err(PatchError::Duplicate2daColumn {
            table: table_name.to_string(),
            column: col_label.to_string(),
        });
    }
    let default_raw = sub.get("DefaultValue").unwrap_or("****");
    let default_val = tokens.expand_str(default_raw)?;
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
            || lower == "allowduplicate"
            || lower.starts_with('!')
        {
            continue;
        }
        let expanded = tokens.expand_str(v)?;
        let cell_bytes = code_page_bytes(&expanded);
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
    tokens: &TokenEnv,
) -> Result<(), PatchError> {
    let Some(list) = ini.section("GFFList") else {
        return Ok(());
    };
    let default_dest = list.get("!DefaultDestination").unwrap_or("Override\\");

    for (key, filename) in list.entries() {
        let lower = key.to_ascii_lowercase();
        if lower.starts_with('!') {
            continue;
        }
        let default_replace = if lower.starts_with("replace") {
            true
        } else if lower.starts_with("file") {
            false
        } else {
            continue;
        };

        let sub = ini.section(filename).or_else(|| ini.section(key));
        let dest_raw = sub
            .and_then(|s| s.get("!Destination"))
            .unwrap_or(default_dest);
        let dest = DestTarget::parse(dest_raw)?;

        let out_name = sub
            .and_then(|s| s.get("!Filename").or_else(|| s.get("!SaveName")))
            .unwrap_or(filename.as_str());
        let out_name_lower = normalize_filename(out_name)?;

        let explicit_replace = match sub.and_then(|s| s.get("!ReplaceFile")) {
            Some(v) => Some(parse_bool("!ReplaceFile", v)?),
            None => None,
        };
        let replace = explicit_replace.unwrap_or(default_replace);

        if explicit_replace == Some(false)
            && default_replace
            && state.target_exists(base, &dest, &out_name_lower)?
        {
            let target_desc = match &dest {
                DestTarget::Archive { path, .. } => format!("{path}:{out_name_lower}"),
                _ => dest.loose_path(&out_name_lower).unwrap_or(out_name_lower),
            };
            state.report.skipped_existing.push(target_desc);
            continue;
        }

        let source_bytes =
            if replace && let Some(path) = data_index.get(&normalize_rel_path(filename)?) {
                fs::read(path).map_err(|source| PatchError::Io {
                    context: format!("reading mod GFF {}", path.display()),
                    source,
                })?
            } else if let Some(existing) = state.read_at_target(base, &dest, &out_name_lower)? {
                existing
            } else {
                read_mod_file(data_index, filename)?
            };

        let mut gff = Gff::parse(&source_bytes).map_err(|source| PatchError::Format {
            context: format!("parsing GFF {out_name_lower}"),
            source,
        })?;

        if let Some(sub) = sub {
            for (act_key, act_val) in sub.entries() {
                let act_lower = act_key.to_ascii_lowercase();
                if act_lower.starts_with('!') {
                    continue;
                }
                let Some(act_sub) = ini.section(act_val) else {
                    continue;
                };
                if act_lower.starts_with("addfield") {
                    apply_gff_action(&out_name_lower, ini, &mut gff.root, act_sub, tokens, false)?;
                } else if act_lower.starts_with("modifyfield") {
                    apply_gff_action(&out_name_lower, ini, &mut gff.root, act_sub, tokens, true)?;
                }
            }
        }

        state.write_target(base, &dest, &out_name_lower, gff.write(), true)?;
    }

    Ok(())
}

enum GffSegment<'a> {
    Field(&'a str),
    ListIndex(usize),
}

enum GffTarget<'a> {
    Struct(&'a mut GffStruct),
    List(&'a mut Vec<GffStruct>),
}

fn parse_gff_path(path: &str) -> Result<Vec<GffSegment<'_>>, PatchError> {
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
            let idx = inner
                .trim()
                .parse::<usize>()
                .map_err(|_| PatchError::InvalidPath(path.to_string()))?;
            if !label.is_empty() {
                segments.push(GffSegment::Field(label));
            }
            segments.push(GffSegment::ListIndex(idx));
        } else if !segments.is_empty() && part.bytes().all(|b| b.is_ascii_digit()) {
            let idx = part
                .parse::<usize>()
                .map_err(|_| PatchError::InvalidPath(path.to_string()))?;
            segments.push(GffSegment::ListIndex(idx));
        } else {
            segments.push(GffSegment::Field(part));
        }
    }
    Ok(segments)
}

fn navigate_gff_path<'a>(
    file: &str,
    root: &'a mut GffStruct,
    path: &str,
) -> Result<GffTarget<'a>, PatchError> {
    let segments = parse_gff_path(path)?;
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
                        path: path.to_string(),
                    })?;
                match &mut field.value {
                    GffValue::Struct(child) => GffTarget::Struct(child),
                    GffValue::List(items) => GffTarget::List(items),
                    _ => {
                        return Err(PatchError::MissingGffPath {
                            file: file.to_string(),
                            path: path.to_string(),
                        });
                    }
                }
            }
            (GffTarget::List(items), GffSegment::ListIndex(idx)) => {
                let item = items
                    .get_mut(idx)
                    .ok_or_else(|| PatchError::MissingGffPath {
                        file: file.to_string(),
                        path: path.to_string(),
                    })?;
                GffTarget::Struct(item)
            }
            _ => {
                return Err(PatchError::MissingGffPath {
                    file: file.to_string(),
                    path: path.to_string(),
                });
            }
        };
    }
    Ok(cur)
}

fn apply_gff_action(
    file: &str,
    ini: &IniDoc,
    root: &mut GffStruct,
    sub: &IniSection,
    tokens: &TokenEnv,
    is_modify: bool,
) -> Result<(), PatchError> {
    let path = sub.get("Path").unwrap_or("");
    let target = navigate_gff_path(file, root, path)?;

    match target {
        GffTarget::List(items) => {
            if is_modify {
                return Err(PatchError::MissingGffPath {
                    file: file.to_string(),
                    path: path.to_string(),
                });
            }
            let field_type = sub.get("FieldType").map(str::trim).unwrap_or("Struct");
            if !field_type.eq_ignore_ascii_case("Struct") {
                return Err(PatchError::InvalidGffField {
                    file: file.to_string(),
                    detail: format!(
                        "cannot add non-Struct {field_type:?} directly to List {path:?}"
                    ),
                });
            }
            let type_id = parse_gff_type_id(file, sub, tokens)?;
            let mut new_struct = GffStruct {
                id: type_id,
                fields: Vec::new(),
            };
            apply_nested_gff_actions(file, ini, &mut new_struct, sub, tokens)?;
            items.push(new_struct);
            Ok(())
        }
        GffTarget::Struct(st) => {
            let label_opt = sub.get("Label").map(str::trim).filter(|s| !s.is_empty());
            if is_modify && label_opt.is_none() {
                if sub.get("TypeId").is_some() {
                    st.id = parse_gff_type_id(file, sub, tokens)?;
                }
                apply_nested_gff_actions(file, ini, st, sub, tokens)?;
                return Ok(());
            }

            let label = label_opt.ok_or_else(|| PatchError::InvalidGffField {
                file: file.to_string(),
                detail: "missing Label=".to_string(),
            })?;
            validate_resref(label)?;

            if is_modify {
                if let Some(existing) = st
                    .fields
                    .iter_mut()
                    .rev()
                    .find(|f| f.label == label.as_bytes())
                {
                    modify_gff_value(file, ini, &mut existing.value, sub, tokens)?;
                    return Ok(());
                }
                let create_if_missing = match sub.get("CreateIfMissing") {
                    Some(v) => parse_bool("CreateIfMissing", v)?,
                    None => false,
                };
                if !create_if_missing {
                    return Err(PatchError::MissingGffPath {
                        file: file.to_string(),
                        path: if path.is_empty() {
                            label.to_string()
                        } else {
                            format!("{path}\\{label}")
                        },
                    });
                }
            }

            let value = build_gff_value(file, ini, sub, tokens)?;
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
        }
    }
}

fn apply_nested_gff_actions(
    file: &str,
    ini: &IniDoc,
    target_struct: &mut GffStruct,
    sub: &IniSection,
    tokens: &TokenEnv,
) -> Result<(), PatchError> {
    for (k, v) in sub.entries() {
        let lower = k.to_ascii_lowercase();
        if lower.starts_with("addfield")
            && let Some(child_sub) = ini.section(v)
        {
            apply_gff_action(file, ini, target_struct, child_sub, tokens, false)?;
        } else if lower.starts_with("modifyfield")
            && let Some(child_sub) = ini.section(v)
        {
            apply_gff_action(file, ini, target_struct, child_sub, tokens, true)?;
        }
    }
    Ok(())
}

fn parse_gff_type_id(file: &str, sub: &IniSection, tokens: &TokenEnv) -> Result<u32, PatchError> {
    match sub.get("TypeId") {
        Some(raw) => {
            let resolved = tokens.resolve_scalar(raw)?;
            parse_u32_radix(&resolved).ok_or_else(|| PatchError::InvalidGffField {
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
    tokens: &TokenEnv,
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
        "float" => {
            let resolved = tokens.resolve_scalar(val_raw)?;
            let v: f32 = resolved
                .trim()
                .parse()
                .map_err(|_| PatchError::InvalidGffField {
                    file: file.to_string(),
                    detail: format!("invalid Float {val_raw:?}"),
                })?;
            Ok(GffValue::Float(v.to_bits()))
        }
        "double" => {
            let resolved = tokens.resolve_scalar(val_raw)?;
            let v: f64 = resolved
                .trim()
                .parse()
                .map_err(|_| PatchError::InvalidGffField {
                    file: file.to_string(),
                    detail: format!("invalid Double {val_raw:?}"),
                })?;
            Ok(GffValue::Double(v.to_bits()))
        }
        "exostring" | "cexostring" | "string" => {
            let expanded = tokens.expand_str(val_raw)?;
            Ok(GffValue::String(code_page_bytes(&expanded)))
        }
        "resref" | "cresref" => {
            let expanded = tokens.expand_str(val_raw)?;
            let trimmed = expanded.trim();
            validate_resref(trimmed)?;
            Ok(GffValue::ResRef(trimmed.to_ascii_lowercase().into_bytes()))
        }
        "void" => {
            let expanded = tokens.expand_str(val_raw)?;
            let bytes =
                parse_hex_bytes(&expanded).map_err(|detail| PatchError::InvalidGffField {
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
            let type_id = parse_gff_type_id(file, sub, tokens)?;
            let mut st = GffStruct {
                id: type_id,
                fields: Vec::new(),
            };
            apply_nested_gff_actions(file, ini, &mut st, sub, tokens)?;
            Ok(GffValue::Struct(Box::new(st)))
        }
        "list" => Ok(GffValue::List(Vec::new())),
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

fn modify_gff_value(
    file: &str,
    ini: &IniDoc,
    existing: &mut GffValue,
    sub: &IniSection,
    tokens: &TokenEnv,
) -> Result<(), PatchError> {
    if let GffValue::LocString(loc) = existing
        && sub.get("FieldType").is_none_or(|ft| {
            matches!(
                ft.trim().to_ascii_lowercase().as_str(),
                "exolocstring" | "cexolocstring" | "locstring"
            )
        })
    {
        return apply_locstring_updates(sub, tokens, loc);
    }
    if let GffValue::Struct(st) = existing
        && sub
            .get("FieldType")
            .is_none_or(|ft| ft.trim().eq_ignore_ascii_case("struct"))
    {
        if sub.get("TypeId").is_some() {
            st.id = parse_gff_type_id(file, sub, tokens)?;
        }
        return apply_nested_gff_actions(file, ini, st, sub, tokens);
    }

    if let Some(ft) = sub.get("FieldType")
        && !ft.trim().is_empty()
    {
        *existing = build_gff_value(file, ini, sub, tokens)?;
        return Ok(());
    }

    let val_raw = sub.get("Value").unwrap_or("");
    match existing {
        GffValue::Byte(v) => *v = parse_gff_int(file, val_raw, tokens)?,
        GffValue::Char(v) => *v = parse_gff_int(file, val_raw, tokens)?,
        GffValue::Word(v) => *v = parse_gff_int(file, val_raw, tokens)?,
        GffValue::Short(v) => *v = parse_gff_int(file, val_raw, tokens)?,
        GffValue::Dword(v) => *v = parse_gff_int(file, val_raw, tokens)?,
        GffValue::Int(v) => *v = parse_gff_int(file, val_raw, tokens)?,
        GffValue::Dword64(v) => *v = parse_gff_int(file, val_raw, tokens)?,
        GffValue::Int64(v) => *v = parse_gff_int(file, val_raw, tokens)?,
        GffValue::Float(bits) => {
            let resolved = tokens.resolve_scalar(val_raw)?;
            let parsed: f32 = resolved
                .trim()
                .parse()
                .map_err(|_| PatchError::InvalidGffField {
                    file: file.to_string(),
                    detail: format!("invalid Float {val_raw:?}"),
                })?;
            *bits = parsed.to_bits();
        }
        GffValue::Double(bits) => {
            let resolved = tokens.resolve_scalar(val_raw)?;
            let parsed: f64 = resolved
                .trim()
                .parse()
                .map_err(|_| PatchError::InvalidGffField {
                    file: file.to_string(),
                    detail: format!("invalid Double {val_raw:?}"),
                })?;
            *bits = parsed.to_bits();
        }
        GffValue::String(bytes) => {
            let expanded = tokens.expand_str(val_raw)?;
            *bytes = code_page_bytes(&expanded);
        }
        GffValue::ResRef(bytes) => {
            let expanded = tokens.expand_str(val_raw)?;
            let trimmed = expanded.trim();
            validate_resref(trimmed)?;
            *bytes = trimmed.to_ascii_lowercase().into_bytes();
        }
        GffValue::Void(bytes) => {
            let expanded = tokens.expand_str(val_raw)?;
            *bytes = parse_hex_bytes(&expanded).map_err(|detail| PatchError::InvalidGffField {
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
        GffValue::List(_) | GffValue::LocString(_) | GffValue::Struct(_) => {}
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
            let expanded = tokens.expand_str(v)?;
            let text_bytes = code_page_bytes(&expanded);
            if let Some((_, existing)) = loc.strings.iter_mut().find(|(id, _)| *id == lang_id) {
                *existing = text_bytes;
            } else {
                loc.strings.push((lang_id, text_bytes));
            }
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
    let resolved = tokens.resolve_scalar(raw)?;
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

fn parse_float_tuple(
    file: &str,
    raw: &str,
    tokens: &TokenEnv,
    expected: usize,
) -> Result<Vec<f32>, PatchError> {
    let resolved = tokens.resolve_scalar(raw)?;
    let trimmed = resolved
        .trim()
        .trim_start_matches(['(', '['])
        .trim_end_matches([')', ']']);
    let parts: Vec<f32> = trimmed
        .split([',', ' ', '\t'])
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
    let default_dest = list.get("!DefaultDestination").unwrap_or("Override\\");
    let mut cached_catalog: Option<Catalog> = None;

    for (key, script_name) in list.entries() {
        let lower = key.to_ascii_lowercase();
        if lower.starts_with('!') {
            continue;
        }
        if !lower.starts_with("file") && !lower.starts_with("replace") {
            continue;
        }

        let catalog = match &cached_catalog {
            Some(c) => c,
            None => {
                let nw_bytes = if let Some(b) = state.files.get("override/nwscript.nss") {
                    b.clone()
                } else if let Some(b) = base.resolver.read("nwscript", ResType::NSS) {
                    b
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
            .and_then(|s| s.get("!Destination"))
            .unwrap_or(default_dest);
        let dest = DestTarget::parse(dest_raw)?;

        let src_file = sub
            .and_then(|s| s.get("!SourceFile"))
            .unwrap_or(script_name.as_str());
        let src_bytes = read_mod_file(data_index, src_file)?;
        let src_text = decode_script_text(&src_bytes);
        let expanded_src = tokens.expand_str(&src_text)?;

        let default_out_name = format!("{}.ncs", strip_nss_ext(script_name));
        let out_name_raw = sub
            .and_then(|s| s.get("!Filename").or_else(|| s.get("!SaveName")))
            .unwrap_or(&default_out_name);
        let out_name_lower = ensure_extension(&normalize_filename(out_name_raw)?, "ncs");
        let out_resref = out_name_lower
            .strip_suffix(".ncs")
            .unwrap_or(&out_name_lower)
            .to_string();

        let replace = match sub.and_then(|s| s.get("!ReplaceFile")) {
            Some(v) => parse_bool("!ReplaceFile", v)?,
            None => true,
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
            base.resolver.read(&inc_stem, ResType::NSS)
        };

        let compiled = compile_nss(
            &out_resref,
            &code_page_bytes(&expanded_src),
            &include_reader,
            catalog,
        )
        .map_err(|err| PatchError::ScriptCompile {
            script: src_file.to_string(),
            detail: err.to_string(),
        })?;

        state.write_target(base, &dest, &out_name_lower, compiled.write(), replace)?;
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
    if trimmed.len() >= 4 && trimmed[trimmed.len() - 4..].eq_ignore_ascii_case(".nss") {
        &trimmed[..trimmed.len() - 4]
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
    let default_dest = list.get("!DefaultDestination").unwrap_or("Override\\");

    for (key, filename) in list.entries() {
        let lower = key.to_ascii_lowercase();
        if lower.starts_with('!') {
            continue;
        }
        let default_replace = if lower.starts_with("replace") {
            true
        } else if lower.starts_with("file") {
            false
        } else {
            continue;
        };

        let sub = ini.section(filename).or_else(|| ini.section(key));
        let dest_raw = sub
            .and_then(|s| s.get("!Destination"))
            .unwrap_or(default_dest);
        let dest = DestTarget::parse(dest_raw)?;

        let out_name = sub
            .and_then(|s| s.get("!Filename").or_else(|| s.get("!SaveName")))
            .unwrap_or(filename.as_str());
        let out_name_lower = normalize_filename(out_name)?;

        let explicit_replace = match sub.and_then(|s| s.get("!ReplaceFile")) {
            Some(v) => Some(parse_bool("!ReplaceFile", v)?),
            None => None,
        };
        let replace = explicit_replace.unwrap_or(true);

        if explicit_replace == Some(false)
            && default_replace
            && state.target_exists(base, &dest, &out_name_lower)?
        {
            continue;
        }

        let mut buf = if let Some(existing) = state.read_at_target(base, &dest, &out_name_lower)? {
            existing
        } else {
            read_mod_file(data_index, filename)?
        };

        let mut patched_ranges: Vec<(usize, usize)> = Vec::new();
        if let Some(sub) = sub {
            for (h_key, h_val) in sub.entries() {
                let h_lower = h_key.to_ascii_lowercase();
                if h_lower.starts_with('!') {
                    continue;
                }
                let (offset, patch_bytes) =
                    if h_lower.starts_with("patch") || h_lower.starts_with("hack") {
                        let patch_sub = ini.section(h_val).ok_or_else(|| {
                            PatchError::InvalidDirectiveValue {
                                key: h_key.clone(),
                                value: h_val.clone(),
                            }
                        })?;
                        parse_indexed_hack_patch(patch_sub, tokens)?
                    } else if let Some(offset) = parse_usize_radix(h_key) {
                        let bytes = parse_inline_hack_spec(h_key, h_val, tokens)?;
                        (offset, bytes)
                    } else {
                        continue;
                    };

                let end = offset
                    .checked_add(patch_bytes.len())
                    .filter(|&e| e <= buf.len())
                    .ok_or(PatchError::HackOutOfBounds {
                        file: out_name_lower.clone(),
                        offset,
                        len: patch_bytes.len(),
                        file_len: buf.len(),
                    })?;
                let new_range = (offset, end);
                if !patch_bytes.is_empty()
                    && let Some(&prev) = patched_ranges
                        .iter()
                        .find(|&&(a, b)| new_range.0 < b && a < new_range.1)
                {
                    return Err(PatchError::HackOverlap {
                        file: out_name_lower,
                        range_a: prev,
                        range_b: new_range,
                    });
                }
                buf[offset..end].copy_from_slice(&patch_bytes);
                if !patch_bytes.is_empty() {
                    patched_ranges.push(new_range);
                }
            }
        }

        state.write_target(base, &dest, &out_name_lower, buf, replace)?;
    }

    Ok(())
}

#[derive(Clone, Copy)]
enum Endian {
    Little,
    Big,
}

fn parse_indexed_hack_patch(
    sub: &IniSection,
    tokens: &TokenEnv,
) -> Result<(usize, Vec<u8>), PatchError> {
    let offset_raw = sub
        .get("Offset")
        .ok_or_else(|| PatchError::InvalidDirectiveValue {
            key: "Offset".to_string(),
            value: String::new(),
        })?;
    let offset =
        parse_usize_radix(offset_raw).ok_or_else(|| PatchError::InvalidDirectiveValue {
            key: "Offset".to_string(),
            value: offset_raw.to_string(),
        })?;
    let kind = sub.get("Type").unwrap_or("DWord");
    let endian = match sub
        .get("Endian")
        .map(|s| s.trim().to_ascii_lowercase())
        .as_deref()
    {
        None | Some("little") => Endian::Little,
        Some("big") => Endian::Big,
        Some(other) => {
            return Err(PatchError::InvalidDirectiveValue {
                key: "Endian".to_string(),
                value: other.to_string(),
            });
        }
    };
    let val = sub
        .get("Value")
        .ok_or_else(|| PatchError::InvalidDirectiveValue {
            key: "Value".to_string(),
            value: String::new(),
        })?;
    let bytes = encode_hack_value(kind, endian, val, tokens)?;
    Ok((offset, bytes))
}

fn parse_inline_hack_spec(key: &str, spec: &str, tokens: &TokenEnv) -> Result<Vec<u8>, PatchError> {
    let trimmed = spec.trim();
    if let Some((kind, val)) = trimmed.split_once(':') {
        return encode_hack_value(kind.trim(), Endian::Little, val.trim(), tokens);
    }
    if trimmed.contains('#') {
        let expanded = tokens.expand_str(trimmed)?;
        if let Some(num) = parse_u32_radix(&expanded) {
            return Ok(num.to_le_bytes().to_vec());
        }
        return parse_hex_bytes(&expanded).map_err(|_| PatchError::InvalidDirectiveValue {
            key: key.to_string(),
            value: spec.to_string(),
        });
    }
    if let Some(resolved) = tokens.lookup_token(trimmed)? {
        let num = parse_u32_radix(&resolved).ok_or_else(|| PatchError::InvalidDirectiveValue {
            key: key.to_string(),
            value: spec.to_string(),
        })?;
        return Ok(num.to_le_bytes().to_vec());
    }
    parse_hex_bytes(trimmed).map_err(|_| PatchError::InvalidDirectiveValue {
        key: key.to_string(),
        value: spec.to_string(),
    })
}

fn encode_hack_value(
    kind: &str,
    endian: Endian,
    val: &str,
    tokens: &TokenEnv,
) -> Result<Vec<u8>, PatchError> {
    match kind.trim().to_ascii_lowercase().as_str() {
        "byte" => {
            let resolved = tokens.resolve_scalar(val)?;
            let v = parse_u32_radix(&resolved)
                .and_then(|n| u8::try_from(n).ok())
                .ok_or_else(|| PatchError::InvalidDirectiveValue {
                    key: "Byte".to_string(),
                    value: val.to_string(),
                })?;
            Ok(vec![v])
        }
        "word" => {
            let resolved = tokens.resolve_scalar(val)?;
            let v = parse_u32_radix(&resolved)
                .and_then(|n| u16::try_from(n).ok())
                .ok_or_else(|| PatchError::InvalidDirectiveValue {
                    key: "Word".to_string(),
                    value: val.to_string(),
                })?;
            Ok(match endian {
                Endian::Little => v.to_le_bytes().to_vec(),
                Endian::Big => v.to_be_bytes().to_vec(),
            })
        }
        "dword" => {
            let resolved = tokens.resolve_scalar(val)?;
            let v =
                parse_u32_radix(&resolved).ok_or_else(|| PatchError::InvalidDirectiveValue {
                    key: "DWord".to_string(),
                    value: val.to_string(),
                })?;
            Ok(match endian {
                Endian::Little => v.to_le_bytes().to_vec(),
                Endian::Big => v.to_be_bytes().to_vec(),
            })
        }
        "strref" => {
            let v = tokens.resolve_strref(val)?;
            Ok(match endian {
                Endian::Little => v.to_le_bytes().to_vec(),
                Endian::Big => v.to_be_bytes().to_vec(),
            })
        }
        "2damemory" | "2dalink" => {
            let resolved = tokens.resolve_scalar(val)?;
            let v =
                parse_u32_radix(&resolved).ok_or_else(|| PatchError::InvalidDirectiveValue {
                    key: kind.to_string(),
                    value: val.to_string(),
                })?;
            Ok(match endian {
                Endian::Little => v.to_le_bytes().to_vec(),
                Endian::Big => v.to_be_bytes().to_vec(),
            })
        }
        "hex" | "bytes" => {
            let expanded = tokens.expand_str(val)?;
            parse_hex_bytes(&expanded).map_err(|_| PatchError::InvalidDirectiveValue {
                key: kind.to_string(),
                value: val.to_string(),
            })
        }
        other => Err(PatchError::InvalidDirectiveValue {
            key: "Type".to_string(),
            value: other.to_string(),
        }),
    }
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
    let default_dest = list.get("!DefaultDestination").unwrap_or("Override\\");

    for (key, filename) in list.entries() {
        let lower = key.to_ascii_lowercase();
        if lower.starts_with('!') {
            continue;
        }
        if !lower.starts_with("file") && !lower.starts_with("replace") {
            continue;
        }

        let sub = ini.section(filename).or_else(|| ini.section(key));
        let dest_raw = sub
            .and_then(|s| s.get("!Destination"))
            .unwrap_or(default_dest);
        let dest = DestTarget::parse(dest_raw)?;

        let out_name = sub
            .and_then(|s| s.get("!Filename").or_else(|| s.get("!SaveName")))
            .unwrap_or(filename.as_str());
        let out_name_lower = ensure_extension(&normalize_filename(out_name)?, "ssf");

        let replace = match sub.and_then(|s| s.get("!ReplaceFile")) {
            Some(v) => parse_bool("!ReplaceFile", v)?,
            None => true,
        };

        let mut ssf = if let Some(existing) = state.read_at_target(base, &dest, &out_name_lower)? {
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
                if slot_key.starts_with('!') {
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

        state.write_target(base, &dest, &out_name_lower, ssf.write(), replace)?;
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
        "death" => 15,
        "criticalhit" => 16,
        "targetimmune" => 17,
        "laymine" => 18,
        "disarmmine" => 19,
        "beginstealth" => 20,
        "beginsearch" => 21,
        "beginunlock" => 22,
        "unlockfailed" => 23,
        "unlocksucceeded" => 24,
        "separatedfromparty" => 25,
        "rejoinedparty" => 26,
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
    if name.is_empty() || name.len() > 16 || !name.is_ascii() {
        return Err(PatchError::ResRefTooLong(name.to_string()));
    }
    Ok(())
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
