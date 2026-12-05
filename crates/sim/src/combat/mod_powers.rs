//! What `kjk mod check` says about the power shapes that mods declare in
//! `powers/*.toml` (`force::Shapes`). The launcher reads the files. This
//! module judges the entries by the engine's own tables: the shape names
//! (`force::SHAPE_NAMES`), the shapes a mod row may take (`force::refusal`)
//! and the first-party rows (`spells::NAMED`, `force::of_row`).

use crate::combat::force;
use crate::combat::spells::NAMED;

/// One `[[power]]` entry: the mod that declares it, the label of the
/// `spells.2da` row, the shape's name and the level (1 to 3, which the
/// file's reader checks).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Declared<'a> {
    pub by: &'a str,
    pub label: &'a str,
    pub shape: &'a str,
    pub level: u8,
}

/// Whether a label that no mod's records define and that is no first-party
/// row the engine names is a row of `spells.2da` all the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Defined {
    /// The table has the row. A patcher layer, a loose `spells.2da` or the
    /// game's own table defines it.
    Yes,
    /// The table was read and has no such row.
    No,
    /// The table could not be read. This is so for one mod checked alone,
    /// and for a profile whose game is not installed.
    Unseen,
}

/// Why a Jedi Academy mod or profile may not have power files.
pub const JEDI_ACADEMY: &str = "Jedi Academy (`ja`) mods do not support `powers/*.toml` files. Only KOTOR 1 and KOTOR 2 have `spells.2da` rows";

/// Checks the entries `declared`, in load order, for the game `ja` (true
/// for Jedi Academy). `defined` says whether a label is a `spells.2da` row
/// when no mod's records define it and it is no first-party row the engine
/// names. Returns the warnings, or the first error.
///
/// Each of these is an error. A Jedi Academy mod has any entry. An entry
/// names a shape the engine does not know, or a shape a mod row may not
/// take. An entry names a first-party row that already has a shape. An
/// entry names a label the table was read without (`Defined::No`).
///
/// Each of these is a warning. An entry names a label the check could not
/// see (`Defined::Unseen`). Two or more mods declare the same label. The
/// warning names every mod that declares it, and the last of them in the
/// load order wins.
pub fn check(
    ja: bool,
    declared: &[Declared],
    defined: &dyn Fn(&str) -> Defined,
) -> Result<Vec<String>, String> {
    if ja && !declared.is_empty() {
        return Err(JEDI_ACADEMY.into());
    }
    let mut warnings = Vec::new();
    for (at, entry) in declared.iter().enumerate() {
        let label = entry.label.to_ascii_uppercase();
        let what = format!("{}: power `{}`", entry.by, entry.label);
        shape_of(entry, &what)?;
        if let Some(missing) = undefined(&label, &what, defined)? {
            warnings.push(missing);
        }
        let same = |other: &Declared| other.label.eq_ignore_ascii_case(&label);
        if declared[..at].iter().any(same) {
            continue;
        }
        let by: Vec<&str> = declared
            .iter()
            .filter(|other| same(other))
            .map(|other| other.by)
            .collect();
        if let [.., last] = by[..]
            && by.len() > 1
        {
            warnings.push(format!(
                "power `{label}` is declared {}. The last declaration, by {last}, wins",
                listed(&by)
            ));
        }
    }
    Ok(warnings)
}

/// The shape of `entry`, or why a mod row may not take it. `what` names the
/// entry in the error.
#[expect(
    clippy::disallowed_methods,
    reason = "a mod may not change a first-party row's shape"
)]
fn shape_of(entry: &Declared, what: &str) -> Result<force::Power, String> {
    let names: Vec<&str> = force::SHAPE_NAMES.iter().map(|(name, _)| *name).collect();
    let power = force::shape_named(entry.shape).ok_or_else(|| {
        format!(
            "{what}: unknown shape `{}`. The shapes are {}",
            entry.shape,
            names.join(", ")
        )
    })?;
    if let Some(why) = force::refusal(power) {
        return Err(format!(
            "{what}: a mod row cannot take the shape `{}`, because {why}",
            entry.shape
        ));
    }
    let label = entry.label.to_ascii_uppercase();
    let first_party = NAMED.iter().find(|(named, _)| *named == label);
    if let Some((power, level)) = first_party.and_then(|&(_, row)| force::of_row(row)) {
        return Err(format!(
            "{what}: `{label}` is a first-party row that already casts as `{}` at level {level}, and a mod cannot change it",
            force::shape_name(power)
        ));
    }
    Ok(power)
}

/// A warning when the row of `label` could not be seen, an error when the
/// table was read without it, and nothing when a first-party row the
/// engine names or the table has it.
fn undefined(
    label: &str,
    what: &str,
    defined: &dyn Fn(&str) -> Defined,
) -> Result<Option<String>, String> {
    if NAMED.iter().any(|(named, _)| *named == label) {
        return Ok(None);
    }
    let missing = format!("{what}: no record and no first-party row defines the label `{label}`");
    match defined(label) {
        Defined::Yes => Ok(None),
        Defined::No => Err(format!(
            "{missing}, and the profile's `spells.2da` has no such row"
        )),
        Defined::Unseen => Ok(Some(format!(
            "{missing}. Another mod, a patcher layer or the game's own table must define it"
        ))),
    }
}

/// `names` as a list for a sentence: "by a", "by a and by b", "by a, by b
/// and by c".
fn listed(names: &[&str]) -> String {
    let by: Vec<String> = names.iter().map(|name| format!("by {name}")).collect();
    match by.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => by.concat(),
    }
}
