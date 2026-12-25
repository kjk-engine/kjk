//! Observing `Source` wrapper and strict sim-planning allowlist (`Seam 10`).
//!
//! Proves that `session::plan` / `session::plan_with_additions` reads ONLY
//! simulation data (GFFs, 2DAs, TLKs, scripts, layouts, visibility, walkmeshes,
//! and sim-geometry `MDL`/`MDX` until M4 PR 4.2 bakes bounds) and NEVER reads
//! or probes presentation art (`TPC`, `TGA`, `TXI`, `DDS`, `WAV`, `BMU`,
//! `BIK`, `PLT`, `GUI`, `FNT`, `LIP`, `SSF`).
//!
//! [`RecordingSource`] is strictly **observing** (it forwards every one of the
//! 12 [`Source`] methods to its inner source and returns the inner source's
//! real bytes/values) so the recorded plan is bit-identical to the unwrapped
//! plan and no fallback branch can be silently masked.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use asset_odyssey::module::{Source, StyleRow};
use fmt_odyssey::ResType;

/// Which `Source` method recorded an access.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SourceOp {
    Read,
    Exists,
    Names,
    OwnNames,
    OverrideNames,
    Voice,
}

impl SourceOp {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Exists => "exists",
            Self::Names => "names",
            Self::OwnNames => "own_names",
            Self::OverrideNames => "override_names",
            Self::Voice => "voice",
        }
    }
}

/// One recorded access against a [`Source`] during simulation planning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceRead {
    pub op: SourceOp,
    pub resref: String,
    pub restype: Option<ResType>,
}

/// Explicit positive allowlist of resource types permitted during simulation
/// planning (`Seam 10`).
///
/// Notes:
/// - `MDL` and `MDX` are included today because `session::doors::drawn_boxes`,
///   `SheetCache::model` pose bounds, and `session::minigame` tracks still
///   inspect model geometry directly during sim planning. Once Milestone 4
///   PR 4.2 bakes sim bounds, `MDX` (and eventually `MDL`) will leave this list.
/// - Every presentation type (`TPC`, `TGA`, `TXI`, `DDS`, `BMP`, `TEX`, `TXB`,
///   `PLT`, `WAV`, `BMU`, `BIK`, `MVE`, `MPG`, `GUI`, `FNT`, `LIP`, `SSF`) and
///   any unknown `ResType` are strictly DENIED.
pub const SIM_ALLOWED_RESTYPES: &[ResType] = &[
    // Module & object GFFs / blueprints
    ResType::ARE,
    ResType::GIT,
    ResType::IFO,
    ResType::UTC,
    ResType::UTD,
    ResType::UTE,
    ResType::UTI,
    ResType::UTM,
    ResType::UTP,
    ResType::UTS,
    ResType::UTT,
    ResType::UTW,
    ResType::UTG,
    ResType::JRL,
    ResType::FAC,
    ResType::PTH,
    ResType::DLG,
    ResType::GFF,
    ResType::BIC,
    ResType::BTI,
    ResType::BTC,
    ResType::BTD,
    ResType::BTE,
    ResType::BTM,
    ResType::BTP,
    ResType::BTS,
    ResType::BTT,
    ResType::BTG,
    ResType::PTM,
    ResType::PTT,
    // Tables & strings
    ResType::TWO_DA,
    ResType::TLK,
    // Scripts
    ResType::NCS,
    ResType::NSS,
    // Area layout, visibility & walkmeshes
    ResType::LYT,
    ResType::VIS,
    ResType::WOK,
    ResType::DWK,
    ResType::PWK,
    ResType::BWM,
    // Sim geometry (pose bounds, door drawn boxes, minigame tracks; until M4 PR 4.2)
    ResType::MDL,
    ResType::MDX,
];

/// Resource types consulted ONLY during unbaked cold `collision_odyssey::build_area`
/// (`Loader::additive` reads a room mesh texture's `TXI` / `TPC` TXI trailer to
/// skip `blending additive` light-beam meshes from solid collision).
///
/// Baked / warm `AreaCache` runs MUST NOT read these — they must satisfy the
/// strict [`SIM_ALLOWED_RESTYPES`] allowlist with zero exceptions.
pub const COLD_COLLISION_TXI_RESTYPES: &[ResType] = &[ResType::TXI, ResType::TPC];

/// Strict baked-run simulation allowlist (`Seam 10` / `PR 4.0-pre` / `M4-16`):
/// excludes BOTH `ResType::MDL` AND `ResType::MDX` once `sim-bounds-v1` is warm.
pub const SIM_BAKED_ALLOWED_RESTYPES: &[ResType] = &[
    ResType::IFO,
    ResType::ARE,
    ResType::GIT,
    ResType::UTC,
    ResType::UTD,
    ResType::UTE,
    ResType::UTI,
    ResType::UTM,
    ResType::UTP,
    ResType::UTS,
    ResType::UTT,
    ResType::UTW,
    ResType::UTG,
    ResType::JRL,
    ResType::FAC,
    ResType::PTH,
    ResType::DLG,
    ResType::GFF,
    ResType::BIC,
    ResType::BTI,
    ResType::BTC,
    ResType::BTD,
    ResType::BTE,
    ResType::BTM,
    ResType::BTP,
    ResType::BTS,
    ResType::BTT,
    ResType::BTG,
    ResType::PTM,
    ResType::PTT,
    ResType::TWO_DA,
    ResType::TLK,
    ResType::NCS,
    ResType::NSS,
    ResType::LYT,
    ResType::VIS,
    ResType::WOK,
    ResType::DWK,
    ResType::PWK,
    ResType::BWM,
];

/// Returns `true` iff `restype` is allowed during warm/baked simulation planning
/// (strictly zero art AND zero `MDL`/`MDX` model reads).
pub fn is_sim_baked_allowed_restype(restype: ResType) -> bool {
    SIM_BAKED_ALLOWED_RESTYPES.contains(&restype)
}

/// Returns `true` iff `restype` is on the explicit [`SIM_ALLOWED_RESTYPES`]
/// simulation-planning allowlist (default-deny for art and unknown types).
pub fn is_sim_allowed_restype(restype: ResType) -> bool {
    SIM_ALLOWED_RESTYPES.contains(&restype)
}

/// Strictly observing wrapper around any [`Source`] that records every resource
/// read/probe/listing/voice call while forwarding all 12 [`Source`] methods
/// verbatim to the inner source (`Seam 10`).
pub struct RecordingSource<'a, S: Source + ?Sized> {
    inner: &'a S,
    records: Mutex<Vec<SourceRead>>,
}

impl<'a, S: Source + ?Sized> RecordingSource<'a, S> {
    pub fn new(inner: &'a S) -> Self {
        Self {
            inner,
            records: Mutex::new(Vec::new()),
        }
    }

    fn record(&self, op: SourceOp, resref: &str, restype: Option<ResType>) {
        self.records
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(SourceRead {
                op,
                resref: resref.to_ascii_lowercase(),
                restype,
            });
    }

    /// Snapshot of all recorded accesses in call order.
    pub fn reads(&self) -> Vec<SourceRead> {
        self.records
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Clears recorded accesses (useful between cold and warm runs).
    pub fn clear(&self) {
        self.records
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
    }

    /// Returns every recorded resource access whose `ResType` is NOT on
    /// [`SIM_ALLOWED_RESTYPES`] (e.g. `TPC`, `TGA`, `TXI`, `WAV`, `BIK`, `PLT`).
    pub fn disallowed_reads(&self) -> Vec<SourceRead> {
        self.reads()
            .into_iter()
            .filter(|r| r.restype.is_some_and(|rt| !is_sim_allowed_restype(rt)))
            .collect()
    }

    /// Returns every recorded resource access whose `ResType` is NOT on
    /// [`SIM_BAKED_ALLOWED_RESTYPES`] (strictly forbidding BOTH `MDL` AND `MDX`
    /// in addition to all presentation/art types on warm baked runs, `M4-16`).
    pub fn disallowed_baked_reads(&self) -> Vec<SourceRead> {
        self.reads()
            .into_iter()
            .filter(|r| {
                r.restype
                    .is_some_and(|rt| !is_sim_baked_allowed_restype(rt))
            })
            .collect()
    }

    /// Variant of [`Self::disallowed_reads`] for cold, unbaked
    /// `collision_odyssey::build_area` runs that permits ONLY `SourceOp::Read`
    /// of [`COLD_COLLISION_TXI_RESTYPES`] (`TXI`/`TPC` trailers inspected by
    /// `Loader::additive`), still rejecting `Exists(TPC)`, `load_*.tpc`, `TGA`,
    /// `WAV`, `BIK`, `PLT`, `GUI`, `SSF`, and every other presentation type.
    pub fn disallowed_cold_collision_reads(&self) -> Vec<SourceRead> {
        self.reads()
            .into_iter()
            .filter(|r| {
                r.restype.is_some_and(|rt| {
                    if is_sim_allowed_restype(rt) {
                        return false;
                    }
                    !(r.op == SourceOp::Read && COLD_COLLISION_TXI_RESTYPES.contains(&rt))
                })
            })
            .collect()
    }

    /// Returns all `voice(resref)` lookups made during planning (`M3`).
    pub fn voice_reads(&self) -> Vec<String> {
        self.reads()
            .into_iter()
            .filter(|r| r.op == SourceOp::Voice)
            .map(|r| r.resref)
            .collect()
    }

    /// Aggregated `(op, restype_or_voice) -> count` census for diagnostics.
    pub fn census(&self) -> BTreeMap<(String, String), usize> {
        let mut out = BTreeMap::new();
        for r in self.reads() {
            let kind = match r.restype {
                Some(rt) => rt.to_string(),
                None => "voice".to_string(),
            };
            *out.entry((r.op.as_str().to_string(), kind)).or_insert(0) += 1;
        }
        out
    }
}

impl<S: Source + ?Sized> Source for RecordingSource<'_, S> {
    fn read(&self, resref: &str, restype: ResType) -> Option<Vec<u8>> {
        self.record(SourceOp::Read, resref, Some(restype));
        self.inner.read(resref, restype)
    }

    fn exists(&self, resref: &str, restype: ResType) -> bool {
        self.record(SourceOp::Exists, resref, Some(restype));
        self.inner.exists(resref, restype)
    }

    fn names(&self, restype: ResType) -> Vec<String> {
        self.record(SourceOp::Names, "", Some(restype));
        self.inner.names(restype)
    }

    fn own_names(&self, restype: ResType) -> Vec<String> {
        self.record(SourceOp::OwnNames, "", Some(restype));
        self.inner.own_names(restype)
    }

    fn override_names(&self, restype: ResType) -> Vec<String> {
        self.record(SourceOp::OverrideNames, "", Some(restype));
        self.inner.override_names(restype)
    }

    fn voice(&self, resref: &str) -> Option<Vec<u8>> {
        self.record(SourceOp::Voice, resref, None);
        self.inner.voice(resref)
    }

    fn talk(&self) -> Option<Arc<fmt_odyssey::tlk::Tlk>> {
        self.inner.talk()
    }

    fn lent_script(&self, resref: &str) -> bool {
        self.inner.lent_script(resref)
    }

    fn door_tag_from_git(&self) -> bool {
        self.inner.door_tag_from_git()
    }

    fn lent_icon_map(&self) -> BTreeMap<u16, u16> {
        self.inner.lent_icon_map()
    }

    fn power_shapes(&self) -> Vec<(String, String, u8)> {
        self.inner.power_shapes()
    }

    fn saber_styles(&self) -> Vec<StyleRow> {
        self.inner.saber_styles()
    }

    fn mod_creatures(&self) -> Vec<String> {
        self.inner.mod_creatures()
    }

    fn mod_scripts(&self) -> Vec<String> {
        self.inner.mod_scripts()
    }
}
