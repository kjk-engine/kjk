//! Canonical `RtwpFacts` telemetry schema for `DumpFacts["rtwp"]`, the
//! developer diagnostic overlay (`rtwp debug`), crash breadcrumbs, and F12
//! bug reports (`rtwp.json`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Complete Classic KOTOR RTwP diagnostic snapshot for one frame.
#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
pub struct RtwpFacts {
    pub frame: u64,
    pub tick: u64,
    pub paused: bool,
    /// The switchable combat mode that is on (`ActiveCombatModes`), or none.
    pub mode: Option<String>,
    /// `game.controls_preset`: `"classic"` or `"default"`.
    pub controls: String,
    pub cursor_pick: Option<CursorPick>,
    pub sticky_target: Option<StickyTarget>,
    pub round: Round,
    pub me: Me,
    pub anim: Anim,
    pub ui: UiFacts,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
pub struct CursorPick {
    pub pointer: [f32; 2],
    pub entity: Option<u32>,
    pub tag: Option<String>,
    pub name: Option<String>,
    /// `"actor"`, `"placeable"`, `"door"`, `"trigger"`, `"ground"`, `"mine"`,
    /// or `"none"`.
    pub kind: String,
    /// `"hostile"`, `"party"`, `"talkable"`, `"locked"`, `"usable"`.
    pub flags: Vec<String>,
    pub dist_m: f32,
    pub walkable: bool,
    /// Requested KOTOR cursor texture (e.g. `"gui_mp_attacku"`).
    pub icon: Option<String>,
    /// Whether a HUD control captured the pointer.
    pub ui_captured: bool,
    pub world_click: bool,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
pub struct StickyTarget {
    pub entity: u32,
    pub tag: Option<String>,
    pub name: Option<String>,
    pub hostile: bool,
    pub alive: bool,
    /// Metre-space eye-to-target line of sight with current door states.
    pub los: bool,
    pub dist_m: f32,
    pub reticle: Option<[f32; 2]>,
    pub reticle_icon: Option<String>,
    /// `"classic"`, `"pinned"`, `"hover"`, or `"crosshair"`.
    pub source: String,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
pub struct Round {
    pub in_combat: bool,
    pub progress: Option<f32>,
    pub queue_count: u8,
    pub queue: Vec<String>,
    pub active_slot: Option<String>,
    pub banner: Option<String>,
    /// Mod-published `debug_*` bus keys (only populated while `DEBUG_OVERLAY` is on).
    pub mod_debug: BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
pub struct Me {
    pub entity: u32,
    pub pos: [f32; 3],
    pub yaw_deg: f32,
    pub hp: i32,
    pub fp: i32,
    pub fp_max: i32,
    pub sim_in_combat: bool,
    pub weapon: WeaponState,
    /// `"GroundNav"` or `"JaDefault"`.
    pub locomotion: String,
    /// `"OdysseyNative"` or `"Ja"`.
    pub rig: String,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
pub struct WeaponState {
    pub shown: Vec<String>,
    pub drawn: bool,
    pub saber_lit: bool,
    pub saber_away: bool,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
pub struct Anim {
    /// The clip the animation driver chose for the player's character. It
    /// is reported only while the Classic rig (`OdysseyNative`) draws it.
    pub own: Option<Clip>,
    pub target: Option<Clip>,
    pub fading: bool,
    /// The KOTOR clips drawn over the player's character last, each with
    /// its weight. A chosen clip that is missing here was not drawn.
    #[serde(default)]
    pub drawn: Vec<DrawnClip>,
}

/// One KOTOR clip drawn over a character, and its weight (0 to 1).
#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
pub struct DrawnClip {
    pub clip: String,
    pub weight: f32,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
pub struct Clip {
    pub clip: String,
    pub looping: bool,
    pub start_ms: Option<u64>,
    pub exchange_id: Option<u32>,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
pub struct UiFacts {
    pub hovered_hud_tag: Option<String>,
    pub last_gui_sound: Option<GuiSoundFact>,
    pub recent_gui_sounds: Vec<GuiSoundFact>,
    pub screen: Option<String>,
    pub pause_banners: u8,
    pub overlay: bool,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
pub struct GuiSoundFact {
    pub label: String,
    pub resref: Option<String>,
    pub frame: u64,
}

/// Formats a compact 6-line human-readable diagnostic summary for both the
/// on-screen `rtwp debug` overlay and `breadcrumbs.txt`.
pub fn format_overlay(facts: &RtwpFacts) -> String {
    let mode = facts.mode.as_deref().unwrap_or("none");
    let pause = if facts.paused { " PAUSED" } else { "" };
    let line1 = format!(
        "RTWP  mode {mode}  ctrl {}  tick {}{pause}",
        facts.controls, facts.tick
    );

    let line2 = match &facts.cursor_pick {
        Some(p) => {
            let ent = p.entity.map_or_else(String::new, |id| format!(" #{id}"));
            let tag = p.tag.as_deref().unwrap_or("-");
            let flags = if p.flags.is_empty() {
                String::new()
            } else {
                format!(" [{}]", p.flags.join(","))
            };
            let icon = p.icon.as_deref().unwrap_or("-");
            let cap = if p.ui_captured { " ui_cap" } else { "" };
            format!(
                "pick  {}{ent} {tag} {:.1}m{flags}  icon {icon}{cap}",
                p.kind, p.dist_m
            )
        }
        None => "pick  none".to_string(),
    };

    let line3 = match &facts.sticky_target {
        Some(t) => {
            let name = t.name.as_deref().or(t.tag.as_deref()).unwrap_or("-");
            let side = if t.hostile { "hostile" } else { "friendly" };
            let los = if t.los { "los" } else { "nolos" };
            let ret = t
                .reticle
                .map_or_else(|| "none".to_string(), |[x, y]| format!("{x:.0},{y:.0}"));
            format!(
                "tgt   #{} {name} {side} {los} {:.1}m  ret {ret} ({})",
                t.entity, t.dist_m, t.source
            )
        }
        None => "tgt   none".to_string(),
    };

    let prog = facts
        .round
        .progress
        .map_or_else(|| "-".to_string(), |p| format!("{p:.2}"));
    let q = facts.round.queue.join(", ");
    let banner = facts
        .round
        .banner
        .as_deref()
        .map_or_else(String::new, |b| format!("  \"{b}\""));
    let line4 = format!(
        "round combat={} {prog}  q={} [{q}]{banner}",
        facts.round.in_combat, facts.round.queue_count
    );

    let saber = if facts.me.weapon.saber_lit {
        "saber lit"
    } else if facts.me.weapon.drawn {
        "drawn"
    } else {
        "sheathed"
    };
    let [px, py, pz] = facts.me.pos;
    let line5 = format!(
        "me    hp {} fp {}/{} {saber} {}/{} ({px:.1},{py:.1},{pz:.1})",
        facts.me.hp, facts.me.fp, facts.me.fp_max, facts.me.locomotion, facts.me.rig
    );

    let own_clip = facts.anim.own.as_ref().map_or("-", |c| c.clip.as_str());
    let tgt_clip = facts.anim.target.as_ref().map_or("-", |c| c.clip.as_str());
    let hud = facts.ui.hovered_hud_tag.as_deref().unwrap_or("-");
    let snd = facts
        .ui
        .last_gui_sound
        .as_ref()
        .map_or("-", |s| s.label.as_str());
    let line6 = format!("anim  {own_clip} -> tgt {tgt_clip}  hud {hud}  snd {snd}");

    if facts.round.mod_debug.is_empty() {
        format!("{line1}\n{line2}\n{line3}\n{line4}\n{line5}\n{line6}")
    } else {
        let extras: Vec<String> = facts
            .round
            .mod_debug
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect();
        format!(
            "{line1}\n{line2}\n{line3}\n{line4}\n{line5}\n{line6}\nmod   {}",
            extras.join("  ")
        )
    }
}
