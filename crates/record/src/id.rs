//! Canonical module-scoped and table-row identifiers (`RecordId`).

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use fmt_odyssey::ResType;
use serde::{Serialize, Serializer};
use vfs::Game;

/// Deterministic 64-bit tag identifier computed as the first 8 little-endian
/// bytes of `blake3(tag.trim().to_ascii_lowercase())` (PR 4.5).
pub type TagId = u64;

/// Computes the canonical 64-bit [`TagId`] for `tag`.
pub fn tag_id(tag: &str) -> TagId {
    let lower = tag.trim().to_ascii_lowercase();
    let hash = blake3::hash(lower.as_bytes());
    let b = hash.as_bytes();
    u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])
}

/// Validates and normalizes an interface identifier of the form `<ns>.<name>@<major>`
/// (e.g. `"kjk.quest@1"`).
pub fn validate_interface_id(raw: &str) -> Result<String, String> {
    let s = raw.trim().to_ascii_lowercase();
    let Some((lhs, major_str)) = s.split_once('@') else {
        return Err(format!(
            "interface id {raw:?} must be `<ns>.<name>@<major>` (missing `@<major>`)"
        ));
    };
    let major: u32 =
        major_str.parse().ok().filter(|&v| v > 0).ok_or_else(|| {
            format!("interface id {raw:?} has invalid major version {major_str:?}")
        })?;
    let Some((ns, name)) = lhs.split_once('.') else {
        return Err(format!(
            "interface id {raw:?} must be `<ns>.<name>@<major>` (missing `<ns>.<name>`)"
        ));
    };
    let valid_part = |p: &str| {
        !p.is_empty()
            && p.len() <= 32
            && p.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'))
    };
    if !valid_part(ns) || !valid_part(name) {
        return Err(format!(
            "interface id {raw:?} has invalid namespace/name segment"
        ));
    }
    Ok(format!("{ns}.{name}@{major}"))
}

/// Immutable pre-indexed lookup table of `RecordId::Custom` records keyed by
/// `(TagId(interface/record_type), key)` for fast (~20 ns) `record_get` calls
/// from WASM and Tier-2 scripts (PR 4.5).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CustomRecordPack {
    entries: BTreeMap<(TagId, String), Arc<[u8]>>,
}

impl CustomRecordPack {
    pub fn new() -> Self {
        Self::default()
    }

    /// Computes the canonical `TagId` for `(interface, record_type)`.
    pub fn record_tag(interface: &str, record_type: &str) -> TagId {
        tag_id(&format!(
            "{}/{}",
            interface.trim().to_ascii_lowercase(),
            record_type.trim().to_ascii_lowercase()
        ))
    }

    /// Inserts or replaces a custom record payload (JSON or binary bytes).
    pub fn insert(&mut self, interface: &str, record_type: &str, key: &str, payload: Vec<u8>) {
        let tag = Self::record_tag(interface, record_type);
        self.entries
            .insert((tag, key.trim().to_ascii_lowercase()), Arc::from(payload));
    }

    /// Fast read-only lookup by `(TagId, key)` (case-normalized).
    pub fn get(&self, tag: TagId, key: &str) -> Option<&[u8]> {
        self.entries
            .get(&(tag, key.trim().to_ascii_lowercase()))
            .map(Arc::as_ref)
    }

    /// Fast lookup by `(interface, record_type, key)`.
    pub fn get_named(&self, interface: &str, record_type: &str, key: &str) -> Option<&[u8]> {
        self.get(Self::record_tag(interface, record_type), key)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Canonical identifier of a mutable game record:
/// - `<game>:2da/<table>/<label>`
/// - `<game>:override/<kind>/<resref>`
/// - `<game>:mod/<module>/<kind>/<resref>`
/// - `<owner>:<kind>/<name>`, a record of new content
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
    /// Interface-keyed custom record (`<game>:custom/<interface>/<record_type>/<key>`,
    /// e.g. `"tsl:custom/kjk.quest@1/quest/taris_bounty_01"`, PR 4.5).
    Custom {
        game: Game,
        interface: String,
        record_type: String,
        key: String,
    },
    /// A record of new content (`<owner>:<kind>/<name>`, such as
    /// `kjk.vehicles:vehicle/speeder_bike`). The owner is a mod or a crate of
    /// kjk and never a game. See [`crate::ContentRecords`].
    Content {
        owner: String,
        kind: String,
        name: String,
    },
}

impl Ord for RecordId {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        fn rank(id: &RecordId) -> (u8, &'static str, &str, u32, &str, &str) {
            match id {
                RecordId::TwoDa { game, table, label } => (0, game.key(), table, 0, label, ""),
                RecordId::OverrideGff { game, kind, resref } => {
                    (1, game.key(), "", kind.0, resref, "")
                }
                RecordId::ModuleGff {
                    game,
                    module,
                    kind,
                    resref,
                } => (2, game.key(), module, kind.0, resref, ""),
                RecordId::Custom {
                    game,
                    interface,
                    record_type,
                    key,
                } => (3, game.key(), interface, 0, record_type, key),
                RecordId::Content { owner, kind, name } => (4, "", owner, 0, kind, name),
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
            RecordId::Custom {
                game,
                interface,
                record_type,
                key,
            } => {
                write!(f, "{}:custom/{interface}/{record_type}/{key}", game.key())
            }
            RecordId::Content { owner, kind, name } => write!(f, "{owner}:{kind}/{name}"),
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
        let Some(game) = Game::from_key(game_raw.trim()) else {
            return Self::parse_content(raw, game_raw, path_raw);
        };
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
            ["custom", interface_raw, record_type, key] => {
                let interface = validate_interface_id(interface_raw)?;
                let record_type = clean_segment(record_type, raw, "record_type")?;
                let key = clean_segment(key, raw, "key")?;
                Ok(RecordId::Custom {
                    game,
                    interface,
                    record_type,
                    key,
                })
            }
            _ => Err(format!(
                "invalid record id {raw:?}; expected `<game>:2da/<table>/<label>`, `<game>:override/<kind>/<resref>`, `<game>:mod/<module>/<kind>/<resref>`, or `<game>:custom/<interface>/<record_type>/<key>`"
            )),
        }
    }

    /// Reads the id of a record of new content. Its first part is no game's
    /// name.
    fn parse_content(raw: &str, owner: &str, path: &str) -> Result<Self, String> {
        let owner = crate::validate_mod_id(owner)
            .map_err(|err| format!("record id {raw:?} has a wrong owner: {err}"))?;
        let [kind, name] = path.split('/').collect::<Vec<_>>()[..] else {
            return Err(format!(
                "record id {raw:?} starts with no game (`k1`, `tsl`), so it must be `<owner>:<kind>/<name>`"
            ));
        };
        let [kind, name] = [kind, name].map(|part| part.trim().to_ascii_lowercase());
        for part in [&kind, &name] {
            if !crate::content::valid_name(part) {
                return Err(format!(
                    "record id {raw:?}: {part:?} may contain only letters, digits, `_` and `-`"
                ));
            }
        }
        Ok(RecordId::Content { owner, kind, name })
    }

    /// The game this record targets. A record of new content has none.
    pub fn game(&self) -> Option<Game> {
        match self {
            RecordId::TwoDa { game, .. }
            | RecordId::OverrideGff { game, .. }
            | RecordId::ModuleGff { game, .. }
            | RecordId::Custom { game, .. } => Some(*game),
            RecordId::Content { .. } => None,
        }
    }

    /// Whether a mod for `game` can have this record.
    pub fn fits(&self, game: Game) -> bool {
        self.game().is_none_or(|own| own == game)
    }

    /// Whether this is a record of new content.
    pub fn is_content(&self) -> bool {
        matches!(self, RecordId::Content { .. })
    }

    /// The kind of a record of new content, such as `vehicle`.
    pub fn content_kind(&self) -> Option<&str> {
        match self {
            RecordId::Content { kind, .. } => Some(kind),
            _ => None,
        }
    }

    /// Module name if this record is module-scoped (`None` for global `2da`/`override`/`custom`).
    pub fn module(&self) -> Option<&str> {
        match self {
            RecordId::ModuleGff { module, .. } => Some(module.as_str()),
            RecordId::TwoDa { .. }
            | RecordId::OverrideGff { .. }
            | RecordId::Custom { .. }
            | RecordId::Content { .. } => None,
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
