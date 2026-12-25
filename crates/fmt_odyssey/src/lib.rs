//! Odyssey (KOTOR 1 and TSL) file formats. Pure parsers over `&[u8]`: this
//! crate opens no files, except the reader of the original games' saves
//! (`save`), which reads a save folder or a `.zip` that contains one.

pub mod bif;
pub mod bwm;
pub mod dlg;
pub mod dxt;
pub mod erf;
mod error;
pub mod exe_cursor;
pub mod gff;
pub mod gff_audit;
mod gff_write;
pub mod gui;
pub mod key;
pub mod lip;
pub mod ltr;
pub mod lyt;
pub mod mdl;
pub mod mdl_write;
pub mod ncs;
mod reader;
mod restype;
pub mod rim;
pub mod save;
pub mod ssf;
pub mod text;
pub mod texture;
pub mod tlk;
pub mod tpc_write;
pub mod twoda;
pub mod txi;
pub mod vis;
pub mod wav;

pub use error::FormatError;
pub use restype::{ResType, is_sim_restype};

/// Deterministic maximum of two `f32` values using plain comparisons so
/// `(-0.0, +0.0)` yields `+0.0` identically on x86_64 and aarch64.
#[inline]
pub fn fmax(a: f32, b: f32) -> f32 {
    if a.is_nan() {
        b
    } else if b.is_nan() || a > b {
        a
    } else if b > a || !a.is_sign_positive() {
        b
    } else {
        a
    }
}

/// Deterministic minimum of two `f32` values using plain comparisons so
/// `(-0.0, +0.0)` yields `-0.0` identically on x86_64 and aarch64.
#[inline]
pub fn fmin(a: f32, b: f32) -> f32 {
    if a.is_nan() {
        b
    } else if b.is_nan() || a < b {
        a
    } else if b < a || !a.is_sign_negative() {
        b
    } else {
        a
    }
}

/// Deterministic maximum of two `f64` values using plain comparisons.
#[inline]
pub fn fmax_f64(a: f64, b: f64) -> f64 {
    if a.is_nan() {
        b
    } else if b.is_nan() || a > b {
        a
    } else if b > a || !a.is_sign_positive() {
        b
    } else {
        a
    }
}

/// Deterministic minimum of two `f64` values using plain comparisons.
#[inline]
pub fn fmin_f64(a: f64, b: f64) -> f64 {
    if a.is_nan() {
        b
    } else if b.is_nan() || a < b {
        a
    } else if b < a || !a.is_sign_negative() {
        b
    } else {
        a
    }
}

/// Extension methods providing deterministic `fmax`/`fmin` on `f32` and `f64`.
pub trait DetFloat: Copy {
    fn fmax(self, other: Self) -> Self;
    fn fmin(self, other: Self) -> Self;
}

impl DetFloat for f32 {
    #[inline]
    fn fmax(self, other: f32) -> f32 {
        fmax(self, other)
    }

    #[inline]
    fn fmin(self, other: f32) -> f32 {
        fmin(self, other)
    }
}

impl DetFloat for f64 {
    #[inline]
    fn fmax(self, other: f64) -> f64 {
        fmax_f64(self, other)
    }

    #[inline]
    fn fmin(self, other: f64) -> f64 {
        fmin_f64(self, other)
    }
}

/// One resource in an ERF-family or RIM archive.
#[derive(Debug, Clone)]
pub struct ArchiveEntry {
    pub resref: String,
    pub restype: ResType,
    /// Data offset from the start of the archive.
    pub offset: u32,
    pub size: u32,
    /// Bytes the format leaves unused next to the type. Zero in every
    /// well-formed archive; kept so a report can count the exceptions.
    pub reserved: u32,
}

/// A resource name: up to 16 bytes, NUL-padded on disk, compared without
/// case. Stored lowercased.
pub fn resref(raw: &[u8]) -> String {
    let end = raw.iter().position(|&byte| byte == 0).unwrap_or(raw.len());
    String::from_utf8_lossy(&raw[..end]).to_ascii_lowercase()
}

/// Validates a list of archive `(resref, restype, bytes)` entries before
/// serialization (`erf::write`, `rim::write`):
/// - `resref` is non-empty, ASCII, at most 16 bytes, and contains no NUL byte
/// - `restype.0` fits in `u16`
/// - no two entries share `(resref.to_ascii_lowercase(), restype.0)`
pub(crate) fn validate_archive_resources(
    resources: &[(String, ResType, Vec<u8>)],
) -> Result<(), String> {
    let mut seen = std::collections::BTreeSet::new();
    for (name, restype, _) in resources {
        if name.is_empty() || name.len() > 16 || !name.is_ascii() || name.bytes().any(|b| b == 0) {
            return Err(format!(
                "{name:?} is not a non-empty ASCII resref of 1..=16 characters without NUL"
            ));
        }
        if u16::try_from(restype.0).is_err() {
            return Err(format!(
                "restype {restype} ({}) exceeds u16 range",
                restype.0
            ));
        }
        if !seen.insert((name.to_ascii_lowercase(), restype.0)) {
            return Err(format!("{name}.{restype} is in the archive twice"));
        }
    }
    Ok(())
}

/// What joins a module's own file's resref to its module in a template
/// (`own_template`): no resref holds it.
const OWN: char = '@';

/// The template of resref `resref` read from `module`'s own archives: one
/// of its own, which neither stacks with nor reads as another module's
/// file of the same resref (K1 gives seven modules a `g_i_datapad002` of
/// their own: Calo Nord's journal, the Sith base's log, the Leviathan's
/// note). The engines keep each item's fields on it; ours keep where it
/// came from.
pub fn own_template(resref: &str, module: &str) -> String {
    format!("{resref}{OWN}{module}")
}

/// The resref of `template` (`own_template`'s first half; a plain resref
/// is its own): what scripts name it by and what a source reads.
pub fn resref_of(template: &str) -> &str {
    template
        .split_once(OWN)
        .map_or(template, |(resref, _)| resref)
}

/// The module whose own archives hold `template`, for one of a module's
/// own (`own_template`).
pub fn module_of(template: &str) -> Option<&str> {
    template.split_once(OWN).map(|(_, module)| module)
}

pub use text::{CodePage, code_page, code_page_bytes, written_bytes};

/// Whether a field of the games' text tables holds nothing: empty, or
/// `****`, which a 2DA writes for an empty cell and a layout for a room it
/// leaves out. Surrounding blanks do not count.
pub fn is_blank(text: &[u8]) -> bool {
    let text = text.trim_ascii();
    text.is_empty() || text == b"****"
}

/// The resource a table cell or layout line names, lowercased; `None` when
/// it names none (`is_blank`).
pub fn named(text: &[u8]) -> Option<String> {
    (!is_blank(text)).then(|| String::from_utf8_lossy(text.trim_ascii()).to_ascii_lowercase())
}
