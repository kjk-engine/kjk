use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use fmt_odyssey::ResType;
use fmt_odyssey::erf::Erf;
use fmt_odyssey::gff::{Gff, GffStruct, GffValue};
use fmt_odyssey::ncs::Ncs;
use fmt_odyssey::rim::Rim;
use fmt_odyssey::ssf::Ssf;
use fmt_odyssey::tlk::{self, Tlk};
use fmt_odyssey::twoda::TwoDa;
use vfs::DirIndex;

use crate::PatchError;

/// One semantic mismatch discovered while comparing two patched trees.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParityDiff {
    pub path: String,
    pub detail: String,
}

/// Result of comparing two directories or overlays for semantic parity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParityReport {
    pub is_equivalent: bool,
    pub files_checked: usize,
    pub differences: Vec<ParityDiff>,
}

/// Compares two directories recursively for semantic equivalence (ignoring
/// OS metadata files such as `.DS_Store`).
pub fn compare_dirs(actual: &Path, expected: &Path) -> Result<ParityReport, PatchError> {
    compare_impl(actual, expected, false)
}

/// Compares two virtual overlay directories for semantic equivalence (ignoring
/// OS metadata files and `manifest.txt`).
pub fn compare_overlays(actual: &Path, expected: &Path) -> Result<ParityReport, PatchError> {
    compare_impl(actual, expected, true)
}

fn compare_impl(
    actual: &Path,
    expected: &Path,
    skip_manifest: bool,
) -> Result<ParityReport, PatchError> {
    let actual_idx = DirIndex::build(actual).map_err(|source| PatchError::Io {
        context: format!("indexing actual output {}", actual.display()),
        source,
    })?;
    let expected_idx = DirIndex::build(expected).map_err(|source| PatchError::Io {
        context: format!("indexing expected output {}", expected.display()),
        source,
    })?;

    let actual_files = collect_map(&actual_idx, skip_manifest);
    let expected_files = collect_map(&expected_idx, skip_manifest);

    let mut all_keys: BTreeSet<&str> = BTreeSet::new();
    all_keys.extend(actual_files.keys().map(String::as_str));
    all_keys.extend(expected_files.keys().map(String::as_str));

    let mut differences = Vec::new();
    let mut files_checked = 0usize;

    for rel in all_keys {
        match (actual_files.get(rel), expected_files.get(rel)) {
            (None, Some(_)) => differences.push(ParityDiff {
                path: rel.to_string(),
                detail: "missing in actual output".to_string(),
            }),
            (Some(_), None) => differences.push(ParityDiff {
                path: rel.to_string(),
                detail: "unexpected extra file in actual output".to_string(),
            }),
            (Some(act_path), Some(exp_path)) => {
                files_checked += 1;
                let act_bytes = fs::read(act_path).map_err(|source| PatchError::Io {
                    context: format!("reading {}", act_path.display()),
                    source,
                })?;
                let exp_bytes = fs::read(exp_path).map_err(|source| PatchError::Io {
                    context: format!("reading {}", exp_path.display()),
                    source,
                })?;
                let restype = rel
                    .rsplit_once('.')
                    .and_then(|(_, ext)| ResType::from_extension(ext));
                if let Some(detail) = compare_payload(restype, &act_bytes, &exp_bytes) {
                    differences.push(ParityDiff {
                        path: rel.to_string(),
                        detail,
                    });
                }
            }
            (None, None) => {}
        }
    }

    Ok(ParityReport {
        is_equivalent: differences.is_empty(),
        files_checked,
        differences,
    })
}

fn collect_map(idx: &DirIndex, skip_manifest: bool) -> BTreeMap<String, &Path> {
    idx.iter()
        .filter(|(rel, _)| {
            let name = rel.rsplit('/').next().unwrap_or(rel);
            !vfs::system_file(name) && !(skip_manifest && *rel == "manifest.txt")
        })
        .map(|(rel, p)| (rel.to_string(), p))
        .collect()
}

/// Compares two in-memory resource payloads semantically using `restype`.
pub fn compare_payload(restype: Option<ResType>, actual: &[u8], expected: &[u8]) -> Option<String> {
    match restype {
        Some(ResType::TWO_DA) => compare_twoda(actual, expected),
        Some(ResType::TLK) => compare_tlk(actual, expected),
        Some(ResType::SSF) => compare_ssf(actual, expected),
        Some(ResType::NCS) => compare_ncs(actual, expected),
        Some(ResType::ERF | ResType::MOD | ResType::SAV | ResType::HAK | ResType::NWM) => {
            compare_erf(actual, expected)
        }
        Some(ResType::RIM) => compare_rim(actual, expected),
        Some(rt) if is_gff_restype(rt) => compare_gff(actual, expected),
        _ => (actual != expected).then(|| {
            format!(
                "raw bytes differ (actual {} bytes vs expected {} bytes)",
                actual.len(),
                expected.len()
            )
        }),
    }
}

fn is_gff_restype(rt: ResType) -> bool {
    matches!(
        rt,
        ResType::GFF
            | ResType::UTC
            | ResType::UTD
            | ResType::UTP
            | ResType::UTT
            | ResType::UTW
            | ResType::UTE
            | ResType::UTS
            | ResType::UTM
            | ResType::UTI
            | ResType::ARE
            | ResType::GIT
            | ResType::IFO
            | ResType::DLG
            | ResType::GUI
            | ResType::JRL
            | ResType::FAC
            | ResType::ITP
            | ResType::PTM
            | ResType::PTT
            | ResType::RES
            | ResType::BIC
            | ResType::BTI
            | ResType::BTC
            | ResType::BTT
            | ResType::BTS
            | ResType::BTE
            | ResType::BTD
            | ResType::BTP
            | ResType::BTM
            | ResType::BTG
            | ResType::UTG
            | ResType::GIC
            | ResType::PTH
    )
}

fn compare_twoda(actual: &[u8], expected: &[u8]) -> Option<String> {
    let a = match TwoDa::parse(actual) {
        Ok(t) => t,
        Err(e) => return Some(format!("actual 2DA parse error: {e}")),
    };
    let b = match TwoDa::parse(expected) {
        Ok(t) => t,
        Err(e) => return Some(format!("expected 2DA parse error: {e}")),
    };
    if a.columns.len() != b.columns.len() {
        return Some(format!(
            "2DA column count mismatch: {} vs {}",
            a.columns.len(),
            b.columns.len()
        ));
    }
    for (i, (ca, cb)) in a.columns.iter().zip(&b.columns).enumerate() {
        if !ca.eq_ignore_ascii_case(cb) {
            return Some(format!(
                "2DA column #{i} mismatch: {:?} vs {:?}",
                String::from_utf8_lossy(ca),
                String::from_utf8_lossy(cb)
            ));
        }
    }
    if a.row_labels.len() != b.row_labels.len() || a.cells.len() != b.cells.len() {
        return Some(format!(
            "2DA row count mismatch: {} vs {}",
            a.cells.len(),
            b.cells.len()
        ));
    }
    for (r, (la, lb)) in a.row_labels.iter().zip(&b.row_labels).enumerate() {
        if la.trim_ascii() != lb.trim_ascii() {
            return Some(format!(
                "2DA row {r} label mismatch: {:?} vs {:?}",
                String::from_utf8_lossy(la),
                String::from_utf8_lossy(lb)
            ));
        }
    }
    for r in 0..a.cells.len() {
        for c in 0..a.columns.len() {
            let ca = &a.cells[r][c];
            let cb = &b.cells[r][c];
            let both_blank = fmt_odyssey::is_blank(ca) && fmt_odyssey::is_blank(cb);
            if !both_blank && ca.trim_ascii() != cb.trim_ascii() {
                return Some(format!(
                    "2DA cell ({r}, {:?}) mismatch: {:?} vs {:?}",
                    String::from_utf8_lossy(&a.columns[c]),
                    String::from_utf8_lossy(ca),
                    String::from_utf8_lossy(cb)
                ));
            }
        }
    }
    None
}

fn compare_gff(actual: &[u8], expected: &[u8]) -> Option<String> {
    let a = match Gff::parse(actual) {
        Ok(g) => g,
        Err(e) => return Some(format!("actual GFF parse error: {e}")),
    };
    let b = match Gff::parse(expected) {
        Ok(g) => g,
        Err(e) => return Some(format!("expected GFF parse error: {e}")),
    };
    if a.file_type != b.file_type {
        return Some(format!(
            "GFF file_type mismatch: {:?} vs {:?}",
            String::from_utf8_lossy(&a.file_type),
            String::from_utf8_lossy(&b.file_type)
        ));
    }
    compare_gff_struct("", &a.root, &b.root)
}

fn gff_field_map(st: &GffStruct) -> BTreeMap<&[u8], &GffValue> {
    let mut map = BTreeMap::new();
    for f in &st.fields {
        map.insert(f.label.as_slice(), &f.value);
    }
    map
}

fn compare_gff_struct(path: &str, a: &GffStruct, b: &GffStruct) -> Option<String> {
    if a.id != b.id {
        return Some(format!(
            "GFF struct id mismatch at {path:?}: {} vs {}",
            a.id, b.id
        ));
    }
    let ma = gff_field_map(a);
    let mb = gff_field_map(b);
    let keys_a: BTreeSet<&[u8]> = ma.keys().copied().collect();
    let keys_b: BTreeSet<&[u8]> = mb.keys().copied().collect();
    if keys_a != keys_b {
        let only_a: Vec<_> = keys_a
            .difference(&keys_b)
            .map(|k| String::from_utf8_lossy(k).into_owned())
            .collect();
        let only_b: Vec<_> = keys_b
            .difference(&keys_a)
            .map(|k| String::from_utf8_lossy(k).into_owned())
            .collect();
        return Some(format!(
            "GFF fields differ at {path:?}: extra={only_a:?}, missing={only_b:?}"
        ));
    }
    for (label, va) in ma {
        let vb = mb[label];
        let lbl = String::from_utf8_lossy(label);
        let child_path = if path.is_empty() {
            lbl.into_owned()
        } else {
            format!("{path}/{lbl}")
        };
        if let Some(diff) = compare_gff_value(&child_path, va, vb) {
            return Some(diff);
        }
    }
    None
}

fn eq_f32_bits(a: u32, b: u32) -> bool {
    let fa = f32::from_bits(a);
    let fb = f32::from_bits(b);
    fa == fb || (fa.is_nan() && fb.is_nan())
}

fn eq_f64_bits(a: u64, b: u64) -> bool {
    let fa = f64::from_bits(a);
    let fb = f64::from_bits(b);
    fa == fb || (fa.is_nan() && fb.is_nan())
}

fn compare_gff_value(path: &str, a: &GffValue, b: &GffValue) -> Option<String> {
    match (a, b) {
        (GffValue::Byte(x), GffValue::Byte(y)) if x == y => None,
        (GffValue::Char(x), GffValue::Char(y)) if x == y => None,
        (GffValue::Word(x), GffValue::Word(y)) if x == y => None,
        (GffValue::Short(x), GffValue::Short(y)) if x == y => None,
        (GffValue::Dword(x), GffValue::Dword(y)) if x == y => None,
        (GffValue::Int(x), GffValue::Int(y)) if x == y => None,
        (GffValue::Dword64(x), GffValue::Dword64(y)) if x == y => None,
        (GffValue::Int64(x), GffValue::Int64(y)) if x == y => None,
        (GffValue::Float(x), GffValue::Float(y)) if eq_f32_bits(*x, *y) => None,
        (GffValue::Double(x), GffValue::Double(y)) if eq_f64_bits(*x, *y) => None,
        (GffValue::String(x), GffValue::String(y)) if x == y => None,
        (GffValue::ResRef(x), GffValue::ResRef(y)) if x.eq_ignore_ascii_case(y) => None,
        (GffValue::Void(x), GffValue::Void(y)) if x == y => None,
        (GffValue::StrRef(x), GffValue::StrRef(y)) if x == y => None,
        (GffValue::Orientation(x), GffValue::Orientation(y))
            if x.iter().zip(y).all(|(u, v)| eq_f32_bits(*u, *v)) =>
        {
            None
        }
        (GffValue::Vector(x), GffValue::Vector(y))
            if x.iter().zip(y).all(|(u, v)| eq_f32_bits(*u, *v)) =>
        {
            None
        }
        (GffValue::LocString(la), GffValue::LocString(lb)) => {
            if la.strref != lb.strref {
                return Some(format!(
                    "GFF LocString strref mismatch at {path:?}: {} vs {}",
                    la.strref, lb.strref
                ));
            }
            let ma: BTreeMap<u32, &[u8]> =
                la.strings.iter().map(|(k, v)| (*k, v.as_slice())).collect();
            let mb: BTreeMap<u32, &[u8]> =
                lb.strings.iter().map(|(k, v)| (*k, v.as_slice())).collect();
            if ma != mb {
                return Some(format!("GFF LocString substrings differ at {path:?}"));
            }
            None
        }
        (GffValue::Struct(sa), GffValue::Struct(sb)) => compare_gff_struct(path, sa, sb),
        (GffValue::List(la), GffValue::List(lb)) => {
            if la.len() != lb.len() {
                return Some(format!(
                    "GFF List length mismatch at {path:?}: {} vs {}",
                    la.len(),
                    lb.len()
                ));
            }
            for (i, (sa, sb)) in la.iter().zip(lb).enumerate() {
                if let Some(diff) = compare_gff_struct(&format!("{path}[{i}]"), sa, sb) {
                    return Some(diff);
                }
            }
            None
        }
        _ => Some(format!(
            "GFF field value mismatch at {path:?}: {a:?} vs {b:?}"
        )),
    }
}

fn compare_tlk(actual: &[u8], expected: &[u8]) -> Option<String> {
    let a = match Tlk::parse(actual) {
        Ok(t) => t,
        Err(e) => return Some(format!("actual TLK parse error: {e}")),
    };
    let b = match Tlk::parse(expected) {
        Ok(t) => t,
        Err(e) => return Some(format!("expected TLK parse error: {e}")),
    };
    if a.language != b.language {
        return Some(format!(
            "TLK language mismatch: {} vs {}",
            a.language, b.language
        ));
    }
    if a.entries.len() != b.entries.len() {
        return Some(format!(
            "TLK entry count mismatch: {} vs {}",
            a.entries.len(),
            b.entries.len()
        ));
    }
    for (i, (ea, eb)) in a.entries.iter().zip(&b.entries).enumerate() {
        if ea.flags != eb.flags {
            return Some(format!(
                "TLK entry {i} flags mismatch: {:#x} vs {:#x}",
                ea.flags, eb.flags
            ));
        }
        if !ea.sound.eq_ignore_ascii_case(&eb.sound) {
            return Some(format!(
                "TLK entry {i} sound mismatch: {:?} vs {:?}",
                ea.sound, eb.sound
            ));
        }
        if ea.volume_variance != eb.volume_variance
            || ea.pitch_variance != eb.pitch_variance
            || ea.sound_length != eb.sound_length
        {
            return Some(format!("TLK entry {i} metadata mismatch"));
        }
        if ea.flags & tlk::TEXT_PRESENT != 0 && ea.text != eb.text {
            return Some(format!(
                "TLK entry {i} text mismatch: {:?} vs {:?}",
                String::from_utf8_lossy(&ea.text),
                String::from_utf8_lossy(&eb.text)
            ));
        }
    }
    None
}

fn compare_ssf(actual: &[u8], expected: &[u8]) -> Option<String> {
    let a = match Ssf::parse(actual) {
        Ok(s) => s,
        Err(e) => return Some(format!("actual SSF parse error: {e}")),
    };
    let b = match Ssf::parse(expected) {
        Ok(s) => s,
        Err(e) => return Some(format!("expected SSF parse error: {e}")),
    };
    let slots = a.strrefs.len().max(b.strrefs.len()).max(28);
    for i in 0..slots {
        let sa = a.strrefs.get(i).copied().unwrap_or(u32::MAX);
        let sb = b.strrefs.get(i).copied().unwrap_or(u32::MAX);
        if sa != sb {
            return Some(format!("SSF slot {i} mismatch: {sa} vs {sb}"));
        }
    }
    None
}

fn compare_ncs(actual: &[u8], expected: &[u8]) -> Option<String> {
    let a = match Ncs::parse(actual) {
        Ok(n) => n,
        Err(e) => return Some(format!("actual NCS parse error: {e}")),
    };
    let b = match Ncs::parse(expected) {
        Ok(n) => n,
        Err(e) => return Some(format!("expected NCS parse error: {e}")),
    };
    if a.code.len() != b.code.len() {
        return Some(format!(
            "NCS instruction count mismatch: {} vs {}",
            a.code.len(),
            b.code.len()
        ));
    }
    for (i, (ia, ib)) in a.code.iter().zip(&b.code).enumerate() {
        if ia.op != ib.op {
            return Some(format!(
                "NCS instruction #{i} mismatch: {} vs {}",
                ia.op, ib.op
            ));
        }
    }
    None
}

fn compare_erf(actual: &[u8], expected: &[u8]) -> Option<String> {
    let a = match Erf::parse(actual) {
        Ok(e) => e,
        Err(err) => return Some(format!("actual ERF parse error: {err}")),
    };
    let b = match Erf::parse(expected) {
        Ok(e) => e,
        Err(err) => return Some(format!("expected ERF parse error: {err}")),
    };
    if a.kind != b.kind {
        return Some(format!("ERF kind mismatch: {:?} vs {:?}", a.kind, b.kind));
    }
    let map_a = match slice_archive_entries("actual", actual, &a.entries) {
        Ok(m) => m,
        Err(msg) => return Some(msg),
    };
    let map_b = match slice_archive_entries("expected", expected, &b.entries) {
        Ok(m) => m,
        Err(msg) => return Some(msg),
    };
    compare_archive_maps(&map_a, &map_b)
}

fn compare_rim(actual: &[u8], expected: &[u8]) -> Option<String> {
    let a = match Rim::parse(actual) {
        Ok(r) => r,
        Err(err) => return Some(format!("actual RIM parse error: {err}")),
    };
    let b = match Rim::parse(expected) {
        Ok(r) => r,
        Err(err) => return Some(format!("expected RIM parse error: {err}")),
    };
    let map_a = match slice_archive_entries("actual", actual, &a.entries) {
        Ok(m) => m,
        Err(msg) => return Some(msg),
    };
    let map_b = match slice_archive_entries("expected", expected, &b.entries) {
        Ok(m) => m,
        Err(msg) => return Some(msg),
    };
    compare_archive_maps(&map_a, &map_b)
}

fn slice_archive_entries<'a>(
    which: &str,
    bytes: &'a [u8],
    entries: &[fmt_odyssey::ArchiveEntry],
) -> Result<BTreeMap<(String, ResType), &'a [u8]>, String> {
    let mut map = BTreeMap::new();
    for entry in entries {
        let start = entry.offset as usize;
        let end = start.checked_add(entry.size as usize).ok_or_else(|| {
            format!(
                "{which} archive entry {}.{} offset overflow",
                entry.resref, entry.restype
            )
        })?;
        let slice = bytes.get(start..end).ok_or_else(|| {
            format!(
                "{which} archive entry {}.{} out of bounds ({start}..{end} > {})",
                entry.resref,
                entry.restype,
                bytes.len()
            )
        })?;
        map.insert((entry.resref.to_ascii_lowercase(), entry.restype), slice);
    }
    Ok(map)
}

fn compare_archive_maps(
    actual: &BTreeMap<(String, ResType), &[u8]>,
    expected: &BTreeMap<(String, ResType), &[u8]>,
) -> Option<String> {
    let keys_a: BTreeSet<&(String, ResType)> = actual.keys().collect();
    let keys_b: BTreeSet<&(String, ResType)> = expected.keys().collect();
    if keys_a != keys_b {
        let extra: Vec<String> = keys_a
            .difference(&keys_b)
            .map(|(r, t)| format!("{r}.{t}"))
            .collect();
        let missing: Vec<String> = keys_b
            .difference(&keys_a)
            .map(|(r, t)| format!("{r}.{t}"))
            .collect();
        return Some(format!(
            "archive entries differ: extra={extra:?}, missing={missing:?}"
        ));
    }
    for (key, act_bytes) in actual {
        let exp_bytes = expected[key];
        if let Some(detail) = compare_payload(Some(key.1), act_bytes, exp_bytes) {
            return Some(format!("archive entry {}.{}: {detail}", key.0, key.1));
        }
    }
    None
}
