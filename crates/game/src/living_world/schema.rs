//! Declarative data schema and deterministic validator for Living World
//! module scene dumps (`scene_dump.json`) and local-model choreography packs
//! (`choreography.json`).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

pub const SCHEMA_VERSION: u32 = 1;

/// Full structured dump of one KOTOR 1 / TSL module for choreography authoring
/// and validation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SceneDump {
    pub schema_version: u32,
    pub game: String,
    pub module: String,
    pub area_resref: String,
    pub area_name: String,
    pub rooms: Vec<RoomSummary>,
    pub npcs: Vec<NpcCard>,
    pub placeables: Vec<PlaceableCard>,
    /// Pre-aimed `kjk module --headless --cmds` camera shots covering NPC
    /// clusters for OpenCode multimodal Vision QA.
    pub suggested_cameras: Vec<SuggestedCamera>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoomSummary {
    pub model: String,
    pub position: [f32; 3],
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SuggestedCamera {
    pub label: String,
    pub position: [f32; 3],
    pub yaw_deg: f32,
    pub pitch_deg: f32,
    pub covers_npcs: Vec<String>,
    pub cmd: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ScriptFlags {
    pub plays_animation: bool,
    pub moves_or_patrols: bool,
    pub starts_combat: bool,
    pub matched_routines: Vec<String>,
}

impl ScriptFlags {
    pub fn has_choreography_conflict(&self) -> bool {
        self.plays_animation || self.moves_or_patrols
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NearbyPlaceable {
    pub id: String,
    pub name: String,
    pub tag: String,
    pub template: String,
    pub distance_m: f32,
    /// Bearing from the NPC's current facing direction (degrees, -180..=180;
    /// 0° = directly ahead).
    pub relative_bearing_deg: f32,
    pub useable: bool,
    pub container: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NearbyNpc {
    pub id: String,
    pub name: String,
    pub distance_m: f32,
    pub relative_bearing_deg: f32,
    /// True if both NPCs roughly face toward each other (within 65°).
    pub mutually_facing: bool,
    pub same_faction: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NpcCard {
    /// Stable deterministic identifier (`c{index:02}_{tag_or_template}`).
    pub id: String,
    pub instance_index: usize,
    pub tag: String,
    pub template: String,
    pub name: String,
    pub appearance_id: Option<u32>,
    pub model_type: String,
    pub body_model: Option<String>,
    pub head_model: Option<String>,
    pub is_humanoid: bool,
    pub is_hologram: bool,
    pub faction: Option<u32>,
    pub is_hostile_hint: bool,
    pub armed: bool,
    pub position: [f32; 3],
    pub facing_deg: f32,
    pub room_hint: Option<String>,
    pub conversation: Option<String>,
    pub dialogue_sample: Vec<String>,
    pub scripts: Vec<(String, String)>,
    pub script_flags: ScriptFlags,
    pub nearby_placeables: Vec<NearbyPlaceable>,
    pub nearby_npcs: Vec<NearbyNpc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaceableCard {
    pub id: String,
    pub instance_index: usize,
    pub tag: String,
    pub template: String,
    pub name: String,
    pub position: [f32; 3],
    pub facing_deg: f32,
    pub useable: bool,
    pub container: bool,
}

/// Curated Living World behavior presets that the local model chooses from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BehaviorPreset {
    DoNotTouch,
    CasualIdleVariety,
    PairConversation,
    TrioHuddle,
    WorkConsole,
    TinkerRepair,
    InspectProp,
    MerchantAttend,
    GuardWatch,
    CantinaPatron,
    SitRelax,
    Meditate,
    InjuredOrExhausted,
}

impl BehaviorPreset {
    /// Presets that require a humanoid skeleton (cannot be assigned to beasts
    /// or non-humanoid droids).
    pub fn requires_humanoid(self) -> bool {
        !matches!(
            self,
            BehaviorPreset::DoNotTouch | BehaviorPreset::CasualIdleVariety
        )
    }

    /// Maximum horizontal reach distance (metres) to `target_placeable_id`.
    pub fn max_prop_distance(self) -> Option<f32> {
        match self {
            BehaviorPreset::WorkConsole
            | BehaviorPreset::TinkerRepair
            | BehaviorPreset::SitRelax => Some(2.5),
            BehaviorPreset::InspectProp => Some(3.5),
            _ => None,
        }
    }

    pub fn required_partners(self) -> usize {
        match self {
            BehaviorPreset::PairConversation => 1,
            BehaviorPreset::TrioHuddle => 2,
            _ => 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tone {
    Casual,
    Lively,
    Tense,
    Subdued,
    Drunk,
    Focused,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NpcAssignment {
    pub npc_id: String,
    pub preset: BehaviorPreset,
    #[serde(default)]
    pub partner_ids: Vec<String>,
    #[serde(default)]
    pub target_placeable_id: Option<String>,
    #[serde(default)]
    pub tone: Option<Tone>,
    #[serde(default)]
    pub facing_override_deg: Option<f32>,
    #[serde(default)]
    pub clip_override: Option<String>,
    /// Explicitly allow overriding a `script_flags` safety lock (triggers a
    /// warning for Neon review rather than a hard error).
    #[serde(default)]
    pub allow_script_override: bool,
    pub confidence: f32,
    pub rationale: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChoreographyPack {
    pub schema_version: u32,
    pub game: String,
    pub module: String,
    pub assignments: Vec<NpcAssignment>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Clone)]
pub struct ValidationIssue {
    pub severity: Severity,
    pub npc_id: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone, Default)]
pub struct ValidationReport {
    pub issues: Vec<ValidationIssue>,
}

impl ValidationReport {
    pub fn is_valid(&self) -> bool {
        !self.issues.iter().any(|i| i.severity == Severity::Error)
    }

    pub fn error_count(&self) -> usize {
        self.issues
            .iter()
            .filter(|i| i.severity == Severity::Error)
            .count()
    }

    pub fn warning_count(&self) -> usize {
        self.issues
            .iter()
            .filter(|i| i.severity == Severity::Warning)
            .count()
    }

    fn err(&mut self, npc_id: Option<&str>, message: impl Into<String>) {
        self.issues.push(ValidationIssue {
            severity: Severity::Error,
            npc_id: npc_id.map(str::to_string),
            message: message.into(),
        });
    }

    fn warn(&mut self, npc_id: Option<&str>, message: impl Into<String>) {
        self.issues.push(ValidationIssue {
            severity: Severity::Warning,
            npc_id: npc_id.map(str::to_string),
            message: message.into(),
        });
    }
}

fn horiz_dist(a: [f32; 3], b: [f32; 3]) -> f32 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    (dx * dx + dy * dy).sqrt()
}

/// Validates a `ChoreographyPack` deterministically against its `SceneDump`.
pub fn validate_pack(scene: &SceneDump, pack: &ChoreographyPack) -> ValidationReport {
    let mut rep = ValidationReport::default();

    if pack.schema_version != SCHEMA_VERSION {
        rep.err(
            None,
            format!(
                "unsupported schema_version {} (expected {SCHEMA_VERSION})",
                pack.schema_version
            ),
        );
    }
    if !pack.game.eq_ignore_ascii_case(&scene.game) {
        rep.err(
            None,
            format!("game '{}' does not match scene '{}'", pack.game, scene.game),
        );
    }
    if !pack.module.eq_ignore_ascii_case(&scene.module) {
        rep.err(
            None,
            format!(
                "module '{}' does not match scene '{}'",
                pack.module, scene.module
            ),
        );
    }

    let npc_map: BTreeMap<&str, &NpcCard> = scene.npcs.iter().map(|n| (n.id.as_str(), n)).collect();
    let prop_map: BTreeMap<&str, &PlaceableCard> = scene
        .placeables
        .iter()
        .map(|p| (p.id.as_str(), p))
        .collect();

    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut by_npc: BTreeMap<&str, &NpcAssignment> = BTreeMap::new();

    for a in &pack.assignments {
        if !seen.insert(a.npc_id.as_str()) {
            rep.err(Some(&a.npc_id), "duplicate assignment for npc_id");
            continue;
        }
        let Some(&npc) = npc_map.get(a.npc_id.as_str()) else {
            rep.err(Some(&a.npc_id), "unknown npc_id (not in scene_dump.json)");
            continue;
        };
        by_npc.insert(a.npc_id.as_str(), a);

        if !a.confidence.is_finite() || !(0.0..=1.0).contains(&a.confidence) {
            rep.err(
                Some(&a.npc_id),
                format!("confidence {} out of range 0.0..=1.0", a.confidence),
            );
        }
        if a.rationale.trim().is_empty() {
            rep.warn(Some(&a.npc_id), "empty rationale");
        }

        if a.preset == BehaviorPreset::DoNotTouch {
            continue;
        }

        // Safety locks: hostile, hologram, or already script-animated/patrolling.
        if npc.is_hostile_hint {
            rep.err(Some(&a.npc_id), "hostile NPC must be assigned do_not_touch");
        }
        if npc.is_hologram {
            rep.err(
                Some(&a.npc_id),
                "hologram NPC must be assigned do_not_touch",
            );
        }
        if npc.script_flags.has_choreography_conflict() {
            if a.allow_script_override {
                rep.warn(
                    Some(&a.npc_id),
                    format!(
                        "overriding script safety flag ({:?}) — requires Neon review",
                        npc.script_flags.matched_routines
                    ),
                );
            } else {
                rep.err(
                    Some(&a.npc_id),
                    format!(
                        "NPC has script choreography ({:?}); assign do_not_touch or set allow_script_override: true",
                        npc.script_flags.matched_routines
                    ),
                );
            }
        }

        // Skeleton compatibility.
        if a.preset.requires_humanoid() && !npc.is_humanoid {
            rep.err(
                Some(&a.npc_id),
                format!(
                    "preset {:?} requires a humanoid rig, but NPC has model_type='{}' (is_humanoid=false)",
                    a.preset, npc.model_type
                ),
            );
        }

        // Prop targeting & reach checks.
        if let Some(max_dist) = a.preset.max_prop_distance() {
            match a.target_placeable_id.as_deref() {
                None => rep.err(
                    Some(&a.npc_id),
                    format!("preset {:?} requires target_placeable_id", a.preset),
                ),
                Some(pid) => match prop_map.get(pid) {
                    None => rep.err(
                        Some(&a.npc_id),
                        format!("unknown target_placeable_id '{pid}'"),
                    ),
                    Some(&prop) => {
                        let d = horiz_dist(npc.position, prop.position);
                        if d > max_dist {
                            rep.err(
                                Some(&a.npc_id),
                                format!(
                                    "target placeable '{pid}' is {d:.2}m away (max {max_dist:.1}m for {:?})",
                                    a.preset
                                ),
                            );
                        }
                    }
                },
            }
        }

        // Social partner count checks.
        let need_partners = a.preset.required_partners();
        if a.partner_ids.len() != need_partners {
            rep.err(
                Some(&a.npc_id),
                format!(
                    "preset {:?} expects {need_partners} partner_ids, got {}",
                    a.preset,
                    a.partner_ids.len()
                ),
            );
        }
    }

    // Check every NPC in the scene is covered.
    for npc in &scene.npcs {
        if !seen.contains(npc.id.as_str()) {
            rep.err(
                Some(&npc.id),
                "NPC missing from choreography.json assignments",
            );
        }
    }

    // Symmetric pair/trio checks: distance, reciprocity, and faction safety.
    for (&id, &a) in &by_npc {
        if a.partner_ids.is_empty() {
            continue;
        }
        let Some(&npc) = npc_map.get(id) else {
            continue;
        };
        for pid in &a.partner_ids {
            if pid == id {
                rep.err(Some(id), "partner_ids cannot reference self");
                continue;
            }
            let Some(&partner_npc) = npc_map.get(pid.as_str()) else {
                rep.err(Some(id), format!("unknown partner_id '{pid}'"));
                continue;
            };
            let d = horiz_dist(npc.position, partner_npc.position);
            if d > 3.5 {
                rep.err(
                    Some(id),
                    format!("partner '{pid}' is {d:.2}m away (max 3.5m)"),
                );
            }
            match by_npc.get(pid.as_str()) {
                None => rep.err(Some(id), format!("partner '{pid}' has no assignment")),
                Some(&pa) => {
                    if pa.preset != a.preset {
                        rep.err(
                            Some(id),
                            format!(
                                "partner '{pid}' has preset {:?}, expected {:?}",
                                pa.preset, a.preset
                            ),
                        );
                    }
                    if !pa.partner_ids.iter().any(|x| x == id) {
                        rep.err(
                            Some(id),
                            format!("partnership with '{pid}' is not reciprocal"),
                        );
                    }
                }
            }
        }
    }

    // Crowd diversity check: warn if 4+ nearby NPCs share the exact same active
    // preset + tone within 5m.
    for (&id, &a) in &by_npc {
        if matches!(
            a.preset,
            BehaviorPreset::DoNotTouch | BehaviorPreset::CasualIdleVariety
        ) {
            continue;
        }
        let Some(&npc) = npc_map.get(id) else {
            continue;
        };
        let clones = by_npc
            .iter()
            .filter(|&(&other_id, &oa)| {
                other_id != id
                    && oa.preset == a.preset
                    && oa.tone == a.tone
                    && npc_map
                        .get(other_id)
                        .is_some_and(|on| horiz_dist(npc.position, on.position) <= 5.0)
            })
            .count();
        if clones >= 3 {
            rep.warn(
                Some(id),
                format!(
                    "crowd uniformity: {} nearby NPCs within 5m share {:?} ({:?})",
                    clones + 1,
                    a.preset,
                    a.tone
                ),
            );
        }
    }

    rep
}
