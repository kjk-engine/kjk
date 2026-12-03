use std::fs;
use std::path::{Component, Path, PathBuf};

use fmt_odyssey::erf::ErfKind;
use fmt_odyssey::text::code_page;
use vfs::DirIndex;

use crate::PatchError;

/// Ordered, case-insensitive INI document preserving section and key appearance order.
#[derive(Debug, Clone, Default)]
pub struct IniDoc {
    sections: Vec<IniSection>,
}

/// One `[Section]` and its ordered `(key, value)` pairs.
#[derive(Debug, Clone)]
pub struct IniSection {
    pub name: String,
    key_lower: String,
    pub entries: Vec<(String, String)>,
}

impl IniDoc {
    /// Parses INI bytes according to the TSLPatcher grammar:
    /// strips UTF-8 BOM, decodes UTF-8 or falls back to byte-for-byte `code_page`,
    /// normalizes CRLF/CR to LF, strips full-line `;` comments, and preserves
    /// inner `;` and quotes on `key=value` lines.
    pub fn parse(bytes: &[u8]) -> Result<Self, PatchError> {
        let raw = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
        let decoded = match std::str::from_utf8(raw) {
            Ok(s) => s.to_string(),
            Err(_) => code_page(raw),
        };
        let normalized = decoded.replace("\r\n", "\n").replace('\r', "\n");

        let mut sections: Vec<IniSection> = Vec::new();
        let mut current: Option<usize> = None;

        for (idx, raw_line) in normalized.split('\n').enumerate() {
            let line_num = idx + 1;
            let trimmed = trim_ascii_ws(raw_line);
            if trimmed.is_empty() || trimmed.starts_with(';') {
                continue;
            }
            if let Some(rest) = trimmed.strip_prefix('[') {
                let Some(close) = rest.find(']') else {
                    return Err(PatchError::IniSyntax {
                        line: line_num,
                        detail: "unclosed section header".to_string(),
                    });
                };
                let name = trim_ascii_ws(&rest[..close]);
                if name.is_empty() {
                    return Err(PatchError::IniSyntax {
                        line: line_num,
                        detail: "empty section name".to_string(),
                    });
                }
                let trailing = trim_ascii_ws(&rest[close + 1..]);
                if !trailing.is_empty() && !trailing.starts_with(';') {
                    return Err(PatchError::IniSyntax {
                        line: line_num,
                        detail: format!(
                            "unexpected trailing text after section header: {trailing:?}"
                        ),
                    });
                }
                let lower = name.to_ascii_lowercase();
                if let Some(pos) = sections.iter().position(|s| s.key_lower == lower) {
                    current = Some(pos);
                } else {
                    sections.push(IniSection {
                        name: name.to_string(),
                        key_lower: lower,
                        entries: Vec::new(),
                    });
                    current = Some(sections.len() - 1);
                }
                continue;
            }

            let Some(sec_idx) = current else {
                return Err(PatchError::IniSyntax {
                    line: line_num,
                    detail: "key-value pair before any [Section] header".to_string(),
                });
            };
            let Some((raw_key, raw_val)) = trimmed.split_once('=') else {
                return Err(PatchError::IniSyntax {
                    line: line_num,
                    detail: format!("expected key=value, found {trimmed:?}"),
                });
            };
            let key = trim_ascii_ws(raw_key);
            if key.is_empty() {
                return Err(PatchError::IniSyntax {
                    line: line_num,
                    detail: "empty key before '='".to_string(),
                });
            }
            let val = trim_ascii_ws(raw_val);
            sections[sec_idx]
                .entries
                .push((key.to_string(), val.to_string()));
        }

        Ok(IniDoc { sections })
    }

    /// Reads and parses an INI file from disk.
    pub fn from_file(path: &Path) -> Result<Self, PatchError> {
        let bytes = fs::read(path).map_err(|source| PatchError::Io {
            context: format!("reading INI {}", path.display()),
            source,
        })?;
        Self::parse(&bytes)
    }

    /// Looks up a section case-insensitively.
    pub fn section(&self, name: &str) -> Option<&IniSection> {
        let lower = name.trim().to_ascii_lowercase();
        self.sections.iter().find(|s| s.key_lower == lower)
    }

    /// All sections in document order.
    pub fn sections(&self) -> &[IniSection] {
        &self.sections
    }
}

impl IniSection {
    /// Returns the last value matching `key` case-insensitively.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries
            .iter()
            .rev()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.as_str())
    }

    /// Returns all `(key, value)` pairs in appearance order.
    pub fn entries(&self) -> &[(String, String)] {
        &self.entries
    }
}

fn trim_ascii_ws(s: &str) -> &str {
    s.trim_matches(|c| c == ' ' || c == '\t')
}

/// Parses a TSLPatcher boolean directive (`1`/`true`/`yes` or `0`/`false`/`no`).
pub fn parse_bool(key: &str, value: &str) -> Result<bool, PatchError> {
    match trim_ascii_ws(value).to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" => Ok(true),
        "0" | "false" | "no" => Ok(false),
        _ => Err(PatchError::InvalidDirectiveValue {
            key: key.to_string(),
            value: value.to_string(),
        }),
    }
}

/// Normalizes a relative INI path (`\` -> `/`, collapses slashes and `.`,
/// rejects `..`, `:`, and NUL, and lowercases). Empty / `.` / `/` / `\` normalize to `""`.
pub fn normalize_rel_path(raw: &str) -> Result<String, PatchError> {
    if raw.bytes().any(|b| b == 0) {
        return Err(PatchError::InvalidPath(raw.to_string()));
    }
    let replaced = raw.trim().replace('\\', "/");
    let mut parts = Vec::new();
    for segment in replaced.split('/') {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." || segment.contains(':') {
            return Err(PatchError::InvalidPath(raw.to_string()));
        }
        parts.push(segment.to_ascii_lowercase());
    }
    Ok(parts.join("/"))
}

/// Safely joins a relative path under `root`, rejecting any `..`, `:`, NUL,
/// root/prefix components, or paths that escape `root`.
pub fn safe_join_under(root: &Path, rel: &str) -> Result<PathBuf, PatchError> {
    let norm = normalize_rel_path(rel)?;
    let mut joined = root.to_path_buf();
    for seg in norm.split('/').filter(|s| !s.is_empty()) {
        let mut comps = Path::new(seg).components();
        match (comps.next(), comps.next()) {
            (Some(Component::Normal(part)), None) => joined.push(part),
            _ => return Err(PatchError::InvalidPath(rel.to_string())),
        }
    }
    if !joined.starts_with(root) {
        return Err(PatchError::InvalidPath(rel.to_string()));
    }
    Ok(joined)
}

/// Archive kind supported as a virtual patch destination.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveTargetKind {
    Erf(ErfKind),
    Rim,
}

/// Canonical virtual destination parsed from `!Destination` / `[InstallList]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DestTarget {
    /// Virtual output root (`.`, `\`, `/`, empty).
    Root,
    /// Virtual loose directory (`override`, `override/sub`, `streamwaves`, `modules`, etc.).
    Dir(String),
    /// Virtual copy-on-write module or lip archive (`modules/*.mod|.rim|.erf`, `lips/*.mod`).
    Archive {
        path: String,
        kind: ArchiveTargetKind,
    },
}

impl DestTarget {
    /// Parses and normalizes a TSLPatcher destination string.
    pub fn parse(raw: &str) -> Result<Self, PatchError> {
        let norm = normalize_rel_path(raw)?;
        if norm.is_empty() {
            return Ok(DestTarget::Root);
        }
        if let Some(rest) = norm.strip_prefix("modules/")
            && !rest.contains('/')
        {
            if rest.ends_with(".mod") {
                return Ok(DestTarget::Archive {
                    path: norm,
                    kind: ArchiveTargetKind::Erf(ErfKind::Mod),
                });
            }
            if rest.ends_with(".erf") {
                return Ok(DestTarget::Archive {
                    path: norm,
                    kind: ArchiveTargetKind::Erf(ErfKind::Erf),
                });
            }
            if rest.ends_with(".rim") {
                return Ok(DestTarget::Archive {
                    path: norm,
                    kind: ArchiveTargetKind::Rim,
                });
            }
        }
        if let Some(rest) = norm.strip_prefix("lips/")
            && !rest.contains('/')
            && rest.ends_with(".mod")
        {
            return Ok(DestTarget::Archive {
                path: norm,
                kind: ArchiveTargetKind::Erf(ErfKind::Mod),
            });
        }
        Ok(DestTarget::Dir(norm))
    }

    /// Joins `filename` into a loose destination path (`None` for archives).
    pub fn loose_path(&self, filename_lower: &str) -> Option<String> {
        match self {
            DestTarget::Root => Some(filename_lower.to_string()),
            DestTarget::Dir(dir) => Some(format!("{dir}/{filename_lower}")),
            DestTarget::Archive { .. } => None,
        }
    }
}

/// How the caller selects an install option when `namespaces.ini` defines multiple choices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NamespaceSelector<'a> {
    ByName(&'a str),
    ByIndex(usize),
}

/// One resolved install option from `namespaces.ini` (or implicit default).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedNamespace {
    pub mod_root: PathBuf,
    pub data_root: PathBuf,
    pub section_name: String,
    pub name: String,
    pub display_alias: Option<String>,
    pub ini_name: String,
    pub data_path: String,
    pub info_name: Option<String>,
    pub description: Option<String>,
    pub resolved_data_dir: PathBuf,
    pub resolved_ini_path: PathBuf,
}

impl ResolvedNamespace {
    /// Canonical lowercased tuple `(section_name, name, ini_name, data_path)` used for cache keys.
    pub fn canonical_tuple(&self) -> (String, String, String, String) {
        (
            self.section_name.to_ascii_lowercase(),
            self.name.to_ascii_lowercase(),
            self.ini_name.to_ascii_lowercase(),
            self.data_path.to_ascii_lowercase(),
        )
    }
}

/// Discovers `data_root` (`mod_root/tslpatchdata` or `mod_root`) and parses all
/// available `namespaces.ini` install options in deterministic order.
pub fn discover_namespaces(mod_root: &Path) -> Result<Vec<ResolvedNamespace>, PatchError> {
    let mod_index = DirIndex::build(mod_root).map_err(|source| PatchError::Io {
        context: format!("indexing mod root {}", mod_root.display()),
        source,
    })?;

    let tslpatchdata_dir = find_subdir_ci(mod_root, "tslpatchdata");
    let has_tslpatchdata = tslpatchdata_dir.is_some()
        || mod_index
            .iter()
            .any(|(rel, _)| rel.starts_with("tslpatchdata/"));

    let data_root = if let Some(dir) = tslpatchdata_dir {
        dir
    } else if has_tslpatchdata {
        mod_root.join("tslpatchdata")
    } else if mod_index.get("namespaces.ini").is_some() || mod_index.get("changes.ini").is_some() {
        mod_root.to_path_buf()
    } else {
        return Err(PatchError::MissingPatchData(mod_root.to_path_buf()));
    };

    let data_index = DirIndex::build(&data_root).map_err(|source| PatchError::Io {
        context: format!("indexing patch data {}", data_root.display()),
        source,
    })?;

    let ns_path = data_index
        .get("namespaces.ini")
        .or_else(|| mod_index.get("namespaces.ini"));

    let Some(ns_path) = ns_path else {
        let ini_path = data_index
            .get("changes.ini")
            .ok_or_else(|| PatchError::MissingChangesIni(data_root.join("changes.ini")))?
            .to_path_buf();
        return Ok(vec![ResolvedNamespace {
            mod_root: mod_root.to_path_buf(),
            data_root: data_root.clone(),
            section_name: "Default".to_string(),
            name: "Default".to_string(),
            display_alias: None,
            ini_name: "changes.ini".to_string(),
            data_path: String::new(),
            info_name: None,
            description: None,
            resolved_data_dir: data_root,
            resolved_ini_path: ini_path,
        }]);
    };

    let doc = IniDoc::from_file(ns_path)?;
    let mut ordered_sections: Vec<(&IniSection, Option<String>)> = Vec::new();

    if let Some(ns_list) = doc.section("Namespaces")
        && !ns_list.entries.is_empty()
    {
        for (key, val) in &ns_list.entries {
            if let Some(sec) = doc.section(val) {
                ordered_sections.push((sec, None));
            } else if let Some(sec) = doc.section(key) {
                let alias = (!val.trim().is_empty()).then(|| val.trim().to_string());
                ordered_sections.push((sec, alias));
            }
        }
    } else {
        let mut numbered: Vec<(usize, &IniSection)> = doc
            .sections()
            .iter()
            .filter_map(|sec| {
                let lower = sec.key_lower.as_str();
                let num_str = lower.strip_prefix("namespace")?;
                if num_str.is_empty() || !num_str.bytes().all(|b| b.is_ascii_digit()) {
                    return None;
                }
                let n = num_str.parse::<usize>().ok()?;
                Some((n, sec))
            })
            .collect();
        numbered.sort_by_key(|(n, _)| *n);
        for (_, sec) in numbered {
            ordered_sections.push((sec, None));
        }
    }

    if ordered_sections.is_empty() {
        return Err(PatchError::InvalidNamespaces(
            "no valid namespace sections found".to_string(),
        ));
    }

    let mut out = Vec::with_capacity(ordered_sections.len());
    for (sec, alias) in ordered_sections {
        let name = sec
            .get("Name")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&sec.name)
            .to_string();
        let ini_name = sec
            .get("IniName")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("changes.ini")
            .to_string();
        let raw_data_path = sec.get("DataPath").map(str::trim).unwrap_or("");
        let data_path = normalize_rel_path(raw_data_path)?;
        let resolved_data_dir = if data_path.is_empty() {
            data_root.clone()
        } else if data_path == "tslpatchdata" || data_path.starts_with("tslpatchdata/") {
            let candidate = resolve_dir_ci(mod_root, &data_path)
                .unwrap_or(safe_join_under(mod_root, &data_path)?);
            if !candidate.starts_with(mod_root) {
                return Err(PatchError::InvalidPath(raw_data_path.to_string()));
            }
            candidate
        } else {
            let candidate = resolve_dir_ci(&data_root, &data_path)
                .unwrap_or(safe_join_under(&data_root, &data_path)?);
            if !candidate.starts_with(&data_root) {
                return Err(PatchError::InvalidPath(raw_data_path.to_string()));
            }
            candidate
        };

        let info_name = sec
            .get("InfoName")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let description = sec
            .get("Description")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        let ini_norm = normalize_rel_path(&ini_name)?;
        let resolved_ini_path = if resolved_data_dir.is_dir() {
            let dir_idx = DirIndex::build(&resolved_data_dir).map_err(|source| PatchError::Io {
                context: format!(
                    "indexing namespace data path {}",
                    resolved_data_dir.display()
                ),
                source,
            })?;
            dir_idx
                .get(&ini_norm)
                .map(Path::to_path_buf)
                .ok_or_else(|| PatchError::MissingChangesIni(resolved_data_dir.join(&ini_name)))?
        } else {
            return Err(PatchError::MissingChangesIni(
                resolved_data_dir.join(&ini_name),
            ));
        };

        out.push(ResolvedNamespace {
            mod_root: mod_root.to_path_buf(),
            data_root: data_root.clone(),
            section_name: sec.name.clone(),
            name,
            display_alias: alias,
            ini_name,
            data_path,
            info_name,
            description,
            resolved_data_dir,
            resolved_ini_path,
        });
    }

    Ok(out)
}

/// Resolves a single install option from `mod_root` according to `selector`.
pub fn select_namespace(
    mod_root: &Path,
    selector: Option<NamespaceSelector<'_>>,
) -> Result<ResolvedNamespace, PatchError> {
    let options = discover_namespaces(mod_root)?;
    match selector {
        None => {
            if options.len() == 1 {
                Ok(options.into_iter().next().expect("len is 1"))
            } else {
                let available = options.into_iter().map(|opt| opt.name).collect();
                Err(PatchError::NamespaceSelectionRequired { available })
            }
        }
        Some(NamespaceSelector::ByIndex(index)) => options
            .into_iter()
            .nth(index)
            .ok_or_else(|| PatchError::UnknownNamespace(format!("#{index}"))),
        Some(NamespaceSelector::ByName(query)) => {
            let trimmed = query.trim();
            options
                .into_iter()
                .find(|opt| {
                    opt.name.eq_ignore_ascii_case(trimmed)
                        || opt.section_name.eq_ignore_ascii_case(trimmed)
                        || opt
                            .display_alias
                            .as_deref()
                            .is_some_and(|a| a.eq_ignore_ascii_case(trimmed))
                })
                .ok_or_else(|| PatchError::UnknownNamespace(query.to_string()))
        }
    }
}

fn find_subdir_ci(parent: &Path, target: &str) -> Option<PathBuf> {
    let entries = fs::read_dir(parent).ok()?;
    for entry in entries.flatten() {
        if entry.file_type().is_ok_and(|ft| ft.is_dir())
            && entry
                .file_name()
                .to_str()
                .is_some_and(|n| n.eq_ignore_ascii_case(target))
        {
            return Some(entry.path());
        }
    }
    None
}

fn resolve_dir_ci(root: &Path, norm_rel: &str) -> Option<PathBuf> {
    let mut cur = root.to_path_buf();
    for seg in norm_rel.split('/').filter(|s| !s.is_empty()) {
        cur = find_subdir_ci(&cur, seg)?;
    }
    Some(cur)
}
