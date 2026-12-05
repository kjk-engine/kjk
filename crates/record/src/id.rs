//! Canonical module-scoped and table-row identifiers (`RecordId`).

use std::fmt;

use fmt_odyssey::ResType;
use serde::{Serialize, Serializer};
use vfs::Game;

/// Canonical identifier of a mutable game record:
/// - `<game>:2da/<table>/<label>`
/// - `<game>:override/<kind>/<resref>`
/// - `<game>:mod/<module>/<kind>/<resref>`
///
/// For `2da` tables that have a `label` column (such as `spells.2da`, `feat.2da`,
/// `appearance.2da`), `<label>` matches the `label` column case-insensitively —
/// numeric strings like `"12"` are treated as row labels rather than row
/// indices. For tables without a native `label` column (such as `portraits.2da`),
/// non-negative integers within the row count address rows by 0-based index.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum RecordId {
    TwoDa {
        game: Game,
        table: String,
        label: String,
    },
    OverrideGff {
        game: Game,
        kind: ResType,
        resref: String,
    },
    ModuleGff {
        game: Game,
        module: String,
        kind: ResType,
        resref: String,
    },
}

impl Ord for RecordId {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        fn rank(id: &RecordId) -> (u8, &'static str, &str, u32, &str) {
            match id {
                RecordId::TwoDa { game, table, label } => (0, game.key(), table, 0, label),
                RecordId::OverrideGff { game, kind, resref } => (1, game.key(), "", kind.0, resref),
                RecordId::ModuleGff {
                    game,
                    module,
                    kind,
                    resref,
                } => (2, game.key(), module, kind.0, resref),
            }
        }
        rank(self).cmp(&rank(other))
    }
}

impl PartialOrd for RecordId {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Serialize for RecordId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl fmt::Display for RecordId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RecordId::TwoDa { game, table, label } => {
                write!(f, "{}:2da/{table}/{label}", game.key())
            }
            RecordId::OverrideGff { game, kind, resref } => {
                let ext = kind.extension().unwrap_or("gff");
                write!(f, "{}:override/{ext}/{resref}", game.key())
            }
            RecordId::ModuleGff {
                game,
                module,
                kind,
                resref,
            } => {
                let ext = kind.extension().unwrap_or("gff");
                write!(f, "{}:mod/{module}/{ext}/{resref}", game.key())
            }
        }
    }
}

impl RecordId {
    /// Parses a canonical [`RecordId`] string, normalizing ASCII casing to lowercase.
    pub fn parse(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        let (game_raw, path_raw) = trimmed
            .split_once(':')
            .ok_or_else(|| format!("record id {raw:?} missing `<game>:` prefix"))?;
        let game = Game::from_key(game_raw.trim())
            .ok_or_else(|| format!("record id {raw:?} has unknown game {game_raw:?}"))?;
        let segments: Vec<&str> = path_raw.split('/').collect();
        match segments.as_slice() {
            ["2da", table, label] => {
                let table = clean_segment(table, raw, "table")?;
                let label = clean_segment(label, raw, "label")?;
                Ok(RecordId::TwoDa { game, table, label })
            }
            ["override", kind_raw, resref] => {
                let kind = parse_gff_restype(kind_raw, raw)?;
                let resref = clean_segment(resref, raw, "resref")?;
                Ok(RecordId::OverrideGff { game, kind, resref })
            }
            ["mod", module, kind_raw, resref] => {
                let module = clean_segment(module, raw, "module")?;
                let kind = parse_gff_restype(kind_raw, raw)?;
                let resref = clean_segment(resref, raw, "resref")?;
                Ok(RecordId::ModuleGff {
                    game,
                    module,
                    kind,
                    resref,
                })
            }
            _ => Err(format!(
                "invalid record id {raw:?}; expected `<game>:2da/<table>/<label>`, `<game>:override/<kind>/<resref>`, or `<game>:mod/<module>/<kind>/<resref>`"
            )),
        }
    }

    /// The game this record targets.
    pub fn game(&self) -> Game {
        match self {
            RecordId::TwoDa { game, .. }
            | RecordId::OverrideGff { game, .. }
            | RecordId::ModuleGff { game, .. } => *game,
        }
    }

    /// Module name if this record is module-scoped (`None` for global `2da`/`override`).
    pub fn module(&self) -> Option<&str> {
        match self {
            RecordId::ModuleGff { module, .. } => Some(module.as_str()),
            RecordId::TwoDa { .. } | RecordId::OverrideGff { .. } => None,
        }
    }
}

fn clean_segment(raw: &str, full: &str, field: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains('\\')
        || trimmed.contains(char::is_whitespace)
    {
        return Err(format!(
            "invalid {field} segment {raw:?} in record id {full:?}"
        ));
    }
    Ok(trimmed.to_ascii_lowercase())
}

fn parse_gff_restype(raw: &str, full: &str) -> Result<ResType, String> {
    let ext = raw.trim().to_ascii_lowercase();
    let restype = ResType::from_extension(&ext)
        .ok_or_else(|| format!("unknown resource kind {raw:?} in record id {full:?}"))?;
    if !is_gff_restype(restype) {
        return Err(format!(
            "resource kind {raw:?} in record id {full:?} is not a GFF record type"
        ));
    }
    Ok(restype)
}

/// Returns whether `kind` is an Odyssey GFF record resource type.
pub fn is_gff_restype(kind: ResType) -> bool {
    matches!(
        kind,
        ResType::ARE
            | ResType::BIC
            | ResType::BTC
            | ResType::BTD
            | ResType::BTE
            | ResType::BTG
            | ResType::BTI
            | ResType::BTM
            | ResType::BTP
            | ResType::BTS
            | ResType::BTT
            | ResType::DLG
            | ResType::FAC
            | ResType::GFF
            | ResType::GIC
            | ResType::GIT
            | ResType::GUI
            | ResType::IFO
            | ResType::ITP
            | ResType::JRL
            | ResType::NWM
            | ResType::PTH
            | ResType::PTM
            | ResType::PTT
            | ResType::RES
            | ResType::UTC
            | ResType::UTD
            | ResType::UTE
            | ResType::UTG
            | ResType::UTI
            | ResType::UTM
            | ResType::UTP
            | ResType::UTS
            | ResType::UTT
            | ResType::UTW
    )
}

/// Four-byte GFF V3.2 header file type (`b"UTI "`, `b"UTC "`, ...).
pub fn gff_file_type(kind: ResType) -> Option<[u8; 4]> {
    if !is_gff_restype(kind) {
        return None;
    }
    let ext = kind.extension()?.to_ascii_uppercase();
    let b = ext.as_bytes();
    if b.len() != 3 {
        return None;
    }
    Some([b[0], b[1], b[2], b' '])
}
