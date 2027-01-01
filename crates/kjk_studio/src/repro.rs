//! Ultra-condensed, human-readable, and machine-replayable `KJK-REPRO/1`
//! snapshots for `kjk-studio` Character Preview Mode.
//!
//! Pressing **Copy Repro** (or `Ctrl+Shift+C`) puts a single compact line on
//! the clipboard capturing the exact animation, wrapped keyframe/timestamp,
//! camera orbit + FOV, character appearance/underwear/chest-fit, non-default
//! MPFB/MHR proportion & morph deltas, physics/skin overrides, lighting, LOD,
//! and debug mode. Pasting (`Ctrl+V`) or sending `repro apply <line>` restores
//! the exact view deterministically for bug reproduction and fix verification.

use std::collections::BTreeMap;

use crate::character::{CharacterState, DebugMode};
use crate::mpfb::{MpfbCharacterRecipe, UNDERWEAR_COLORS};

pub(crate) const REPRO_HEADER: &str = "KJK-REPRO/1";

const EPS: f32 = 0.004;

/// Parsed fields of a `KJK-REPRO/1` snapshot line.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ReproSnapshot {
    pub(crate) clip: String,
    pub(crate) time_s: f32,
    pub(crate) length_s: f32,
    pub(crate) frame_30fps: u32,
    pub(crate) speed: f32,
    pub(crate) playing: bool,
    pub(crate) game: Option<String>,
    pub(crate) body: Option<String>,
    pub(crate) appearance: Option<u32>,
    pub(crate) is_female: Option<bool>,
    pub(crate) chest_fit: Option<String>,
    pub(crate) underwear: Option<String>,
    pub(crate) underwear_color: Option<String>,
    pub(crate) head: Option<String>,
    pub(crate) armor: Option<String>,
    pub(crate) rhand: Option<String>,
    pub(crate) lhand: Option<String>,
    pub(crate) stage: Option<String>,
    pub(crate) cam_target: Option<[f32; 3]>,
    pub(crate) cam_dist: Option<f32>,
    pub(crate) cam_yaw: Option<f32>,
    pub(crate) cam_pitch: Option<f32>,
    pub(crate) cam_fov: Option<f32>,
    pub(crate) char_yaw: Option<f32>,
    pub(crate) macros: BTreeMap<String, f32>,
    pub(crate) morphs: BTreeMap<String, f32>,
    pub(crate) physics_enabled: Option<bool>,
    pub(crate) phys_overrides: BTreeMap<String, f32>,
    pub(crate) skin_overrides: BTreeMap<String, f32>,
    pub(crate) light_yaw: Option<f32>,
    pub(crate) light_set: Option<String>,
    pub(crate) self_shadow: Option<bool>,
    pub(crate) studio_ibl: Option<bool>,
    pub(crate) lod: Option<String>,
    pub(crate) debug: Option<String>,
    /// What only the character creator reads, such as `look` and `paint`.
    pub(crate) creator: crate::creator::ReproWords,
    /// The expression and the face controls that are held, by name.
    pub(crate) face: BTreeMap<String, f32>,
}

/// Formats the current Character Studio state into a single ultra-condensed
/// `KJK-REPRO/1` line suitable for pasting directly into chat or bug reports.
pub(crate) fn format_repro(cs: &CharacterState) -> String {
    let mut parts: Vec<String> = Vec::with_capacity(24);
    parts.push(REPRO_HEADER.into());

    // 1. Animation & exact frame/phase
    let clip_id = cs.active_clip.as_deref().unwrap_or("rest");
    let len = cs.active_clip_len.max(0.0);
    let phase = if len > 0.01 {
        cs.clip_time.rem_euclid(len)
    } else {
        0.0
    };
    let frame = (phase * 30.0).round() as u32;
    parts.push(format!("clip={clip_id}"));
    parts.push(format!("t={phase:.3}/{len:.3}"));
    parts.push(format!("f={frame}"));
    parts.push(format!("spd={:.2}", cs.clip_speed));
    parts.push(format!("play={}", if cs.clip_playing { 1 } else { 0 }));
    if cs.reel.active && !cs.reel.steps.is_empty() {
        parts.push(format!(
            "reel={}:{}/{}",
            cs.reel.preset.key(),
            cs.reel.index + 1,
            cs.reel.steps.len()
        ));
    }

    // 2. Character identity, fit, clothing & optional gear
    let rec = cs.mpfb.active_recipe();
    let defaults = if rec.is_female {
        MpfbCharacterRecipe::default_female()
    } else {
        MpfbCharacterRecipe::default_male()
    };
    let body_name = if !cs.stats.body_model.is_empty() {
        cs.stats.body_model.as_str()
    } else {
        cs.spec.body.as_deref().unwrap_or(rec.prefix.as_str())
    };
    parts.push("|".into());
    parts.push(format!("char={}:{body_name}", cs.game.key()));
    if let Some(app) = cs.spec.appearance {
        parts.push(format!("app={app}"));
    }
    parts.push(format!("sex={}", if rec.is_female { "f" } else { "m" }));
    let made = cs.creator.repro();
    if made.is_some() {
        let look = &cs.creator.person().look;
        parts.push(format!("fit={}", look.fit));
        parts.push("uw=athletic".into());
        if look.underwear != defaults.appearance.underwear_color {
            parts.push(format!("uwc={}", look.underwear));
        }
    } else {
        parts.push(format!("fit={}", rec.appearance.chest_fit));
        parts.push(format!("uw={}", rec.appearance.underwear));
    }
    if made.is_none()
        && rec.appearance.underwear.eq_ignore_ascii_case("athletic")
        && !rec
            .appearance
            .underwear_color
            .eq_ignore_ascii_case(&defaults.appearance.underwear_color)
    {
        parts.push(format!("uwc={}", rec.appearance.underwear_color));
    }
    if let Some(ref head) = cs.spec.head
        && !head.is_empty()
    {
        parts.push(format!("head={head}"));
    }
    if let Some(ref armor) = cs.spec.armor
        && !armor.is_empty()
    {
        parts.push(format!("armor={armor}"));
    }
    if let Some(ref rhand) = cs.spec.rhand
        && !rhand.is_empty()
    {
        parts.push(format!("rhand={rhand}"));
    }
    if let Some(ref lhand) = cs.spec.lhand
        && !lhand.is_empty()
    {
        parts.push(format!("lhand={lhand}"));
    }
    if !cs.stage.eq_ignore_ascii_case("neutral") {
        parts.push(format!("stage={}", cs.stage));
    }

    // 3. Exact orbit camera + FOV
    parts.push("|".into());
    parts.push(format!(
        "cam=t[{:.2},{:.2},{:.2}]",
        cs.orbit_target[0], cs.orbit_target[1], cs.orbit_target[2]
    ));
    parts.push(format!("d={:.2}", cs.orbit_distance));
    parts.push(format!("y={:.1}", cs.orbit_yaw_deg));
    parts.push(format!("p={:.1}", cs.orbit_pitch_deg));
    parts.push(format!("fov={:.1}", cs.fov_deg));
    if cs.yaw_deg.abs() > 0.05 {
        parts.push(format!("cyaw={:.1}", cs.yaw_deg));
    }

    // 4. Delta-compressed macro proportions (only non-default entries!)
    let mut macro_deltas = Vec::new();
    let m = &rec.macro_vals;
    let dm = &defaults.macro_vals;
    for (k, v, dv) in [
        ("gender", m.gender, dm.gender),
        ("age", m.age, dm.age),
        ("muscle", m.muscle, dm.muscle),
        ("weight", m.weight, dm.weight),
        ("proportions", m.proportions, dm.proportions),
        ("height", m.height, dm.height),
        ("cupsize", m.cupsize, dm.cupsize),
        ("firmness", m.firmness, dm.firmness),
        ("race.caucasian", m.race.caucasian, dm.race.caucasian),
        ("race.asian", m.race.asian, dm.race.asian),
        ("race.african", m.race.african, dm.race.african),
    ] {
        if made.is_none() && (v - dv).abs() > EPS {
            macro_deltas.push(format!("{k}:{v:.2}"));
        }
    }
    if !macro_deltas.is_empty() {
        parts.push("|".into());
        parts.push(format!("macro={}", macro_deltas.join(",")));
    }

    // 5. Delta-compressed bipolar/custom face & body morphs (only non-zero!)
    let mut morph_deltas = Vec::new();
    for (k, &v) in rec.bipolar_targets.iter().filter(|_| made.is_none()) {
        if v.abs() > EPS {
            morph_deltas.push(format!("{k}:{v:.2}"));
        }
    }
    for (k, &v) in rec.custom_targets.iter().filter(|_| made.is_none()) {
        if v.abs() > EPS {
            morph_deltas.push(format!("{k}:{v:.2}"));
        }
    }
    if !morph_deltas.is_empty() {
        parts.push("|".into());
        parts.push(format!("morph={}", morph_deltas.join(",")));
    }
    let is_made = made.is_some();
    parts.extend(made.into_iter().flatten());
    let held = (cs.face.emotion())
        .map(|(emotion, amount)| (emotion.name(), amount))
        .into_iter()
        .chain(cs.face.controls());
    let held: Vec<String> = held.map(|(name, x)| format!("{name}:{x:.2}")).collect();
    if !held.is_empty() {
        parts.push("|".into());
        parts.push(format!("face={}", held.join(",")));
    }

    // 6. Optional non-default physics & skin shading
    let mut phys_deltas = Vec::new();
    if !cs.physics_enabled {
        phys_deltas.push("off".to_string());
    } else {
        for (k, v) in [
            ("int", rec.appearance.soft_body_physics),
            ("breast", rec.appearance.breast_physics),
            ("glute", rec.appearance.glute_physics),
        ] {
            if (v - 1.0).abs() > EPS {
                phys_deltas.push(format!("{k}:{v:.2}"));
            }
        }
    }
    if !phys_deltas.is_empty() {
        parts.push("|".into());
        parts.push(format!("phys={}", phys_deltas.join(",")));
    }

    let mut skin_deltas = Vec::new();
    for (k, v, dv) in [
        (
            "warmth",
            rec.appearance.skin_warmth,
            defaults.appearance.skin_warmth,
        ),
        ("sss", rec.appearance.skin_sss, defaults.appearance.skin_sss),
        (
            "oil",
            rec.appearance.skin_oil_strength,
            defaults.appearance.skin_oil_strength,
        ),
        (
            "micro",
            rec.appearance.skin_micro_strength,
            defaults.appearance.skin_micro_strength,
        ),
    ] {
        if !is_made && (v - dv).abs() > EPS {
            skin_deltas.push(format!("{k}:{v:.2}"));
        }
    }
    if !skin_deltas.is_empty() {
        parts.push("|".into());
        parts.push(format!("skin={}", skin_deltas.join(",")));
    }

    // 7. Lighting, LOD & debug shader mode
    parts.push("|".into());
    parts.push(format!("light={:.1}", cs.light_yaw_deg));
    if cs.light_set != "studio" {
        parts.push(format!("rig={}", cs.light_set));
    }
    if !cs.self_shadow {
        parts.push("ss=0".into());
    }
    if !cs.studio_ibl {
        parts.push("ibl=0".into());
    }
    parts.push(format!("lod={}", cs.lod_override));
    parts.push(format!("dbg={}", debug_mode_token(&cs.debug)));

    parts.join(" ")
}

/// Parses a `KJK-REPRO/1 ...` string (tolerating optional surrounding markdown
/// backticks or quotes).
pub(crate) fn parse_repro(raw: &str) -> Result<ReproSnapshot, String> {
    let cleaned = raw.trim().trim_matches('`').trim_matches('"').trim();
    let mut tokens = cleaned.split_whitespace();
    let Some(header) = tokens.next() else {
        return Err("empty repro string".into());
    };
    if !header.eq_ignore_ascii_case(REPRO_HEADER) {
        return Err(format!("expected {REPRO_HEADER} header, got '{header}'"));
    }

    let mut snap = ReproSnapshot {
        clip: "rest".into(),
        time_s: 0.0,
        length_s: 0.0,
        frame_30fps: 0,
        speed: 1.0,
        playing: false,
        game: None,
        body: None,
        appearance: None,
        is_female: None,
        chest_fit: None,
        underwear: None,
        underwear_color: None,
        head: None,
        armor: None,
        rhand: None,
        lhand: None,
        stage: None,
        cam_target: None,
        cam_dist: None,
        cam_yaw: None,
        cam_pitch: None,
        cam_fov: None,
        char_yaw: None,
        macros: BTreeMap::new(),
        morphs: BTreeMap::new(),
        physics_enabled: None,
        phys_overrides: BTreeMap::new(),
        skin_overrides: BTreeMap::new(),
        light_yaw: None,
        light_set: None,
        self_shadow: None,
        studio_ibl: None,
        lod: None,
        debug: None,
        creator: BTreeMap::new(),
        face: BTreeMap::new(),
    };

    for tok in tokens {
        if tok == "|" {
            continue;
        }
        let Some((key, val)) = tok.split_once('=') else {
            continue;
        };
        match key {
            "clip" => snap.clip = val.to_string(),
            "t" => {
                if let Some((t_s, l_s)) = val.split_once('/') {
                    if let Ok(t) = t_s.parse::<f32>()
                        && t.is_finite()
                    {
                        snap.time_s = t.max(0.0);
                    }
                    if let Ok(l) = l_s.parse::<f32>()
                        && l.is_finite()
                    {
                        snap.length_s = l.max(0.0);
                    }
                } else if let Ok(t) = val.parse::<f32>()
                    && t.is_finite()
                {
                    snap.time_s = t.max(0.0);
                }
            }
            "f" => {
                if let Ok(f) = val.parse::<u32>() {
                    snap.frame_30fps = f;
                }
            }
            "spd" => {
                if let Ok(s) = val.parse::<f32>()
                    && s.is_finite()
                {
                    snap.speed = s.clamp(0.0, 10.0);
                }
            }
            "play" => {
                snap.playing = matches!(val, "1" | "true" | "on");
            }
            "char" => {
                if let Some((g, b)) = val.split_once(':') {
                    snap.game = Some(g.to_string());
                    snap.body = Some(b.to_string());
                } else {
                    snap.body = Some(val.to_string());
                }
            }
            "app" => {
                if let Ok(a) = val.parse::<u32>() {
                    snap.appearance = Some(a);
                }
            }
            "sex" => {
                snap.is_female = match val.to_ascii_lowercase().as_str() {
                    "f" | "female" => Some(true),
                    "m" | "male" => Some(false),
                    _ => None,
                };
            }
            "fit" => snap.chest_fit = Some(val.to_ascii_lowercase()),
            "uw" => snap.underwear = Some(val.to_ascii_lowercase()),
            "uwc" => snap.underwear_color = Some(val.to_ascii_lowercase()),
            "head" => snap.head = Some(val.to_string()),
            "armor" => snap.armor = Some(val.to_string()),
            "rhand" => snap.rhand = Some(val.to_string()),
            "lhand" => snap.lhand = Some(val.to_string()),
            "stage" => snap.stage = Some(val.to_string()),
            "cam" => {
                let inner = val
                    .strip_prefix("t[")
                    .and_then(|s| s.strip_suffix(']'))
                    .unwrap_or(val);
                let nums: Vec<f32> = inner
                    .split(',')
                    .filter_map(|s| s.parse::<f32>().ok())
                    .filter(|n| n.is_finite())
                    .collect();
                if nums.len() == 3 {
                    snap.cam_target = Some([nums[0], nums[1], nums[2]]);
                }
            }
            "d" => {
                if let Ok(d) = val.parse::<f32>()
                    && d.is_finite()
                {
                    snap.cam_dist = Some(d.clamp(0.18, 12.0));
                }
            }
            "y" => {
                if let Ok(y) = val.parse::<f32>()
                    && y.is_finite()
                {
                    snap.cam_yaw = Some(y);
                }
            }
            "p" => {
                if let Ok(p) = val.parse::<f32>()
                    && p.is_finite()
                {
                    snap.cam_pitch = Some(p.clamp(-85.0, 85.0));
                }
            }
            "fov" => {
                if let Ok(f) = val.parse::<f32>()
                    && f.is_finite()
                {
                    snap.cam_fov = Some(f.clamp(12.0, 90.0));
                }
            }
            "cyaw" => {
                if let Ok(y) = val.parse::<f32>()
                    && y.is_finite()
                {
                    snap.char_yaw = Some(y);
                }
            }
            "macro" => parse_kv_map(val, &mut snap.macros),
            "morph" => parse_kv_map(val, &mut snap.morphs),
            "phys" => {
                if val.eq_ignore_ascii_case("off") {
                    snap.physics_enabled = Some(false);
                } else {
                    snap.physics_enabled = Some(true);
                    parse_kv_map(val, &mut snap.phys_overrides);
                }
            }
            "skin" => parse_kv_map(val, &mut snap.skin_overrides),
            "light" => {
                if let Ok(l) = val.parse::<f32>()
                    && l.is_finite()
                {
                    snap.light_yaw = Some(l);
                }
            }
            "rig" => snap.light_set = Some(val.to_ascii_lowercase()),
            "ss" => snap.self_shadow = Some(!matches!(val, "0" | "false" | "off")),
            "ibl" => snap.studio_ibl = Some(!matches!(val, "0" | "false" | "off")),
            "lod" => snap.lod = Some(val.to_ascii_lowercase()),
            "dbg" => snap.debug = Some(val.to_ascii_lowercase()),
            "face" => parse_kv_map(val, &mut snap.face),
            key if crate::creator::REPRO_KEYS.contains(&key) => {
                snap.creator.insert(key.into(), val.into());
            }
            _ => {}
        }
    }

    Ok(snap)
}

/// Applies all proportion, clothing, physics, skin, and camera fields from
/// `snap` onto `cs` (excluding clip loading and appearance/gender reload, which
/// are handled by the caller in `character.rs`).
pub(crate) fn apply_recipe_and_view(cs: &mut CharacterState, snap: &ReproSnapshot) {
    let is_female = snap.is_female.unwrap_or(cs.mpfb.active_female);
    cs.mpfb.active_female = is_female;
    let defaults = if is_female {
        MpfbCharacterRecipe::default_female()
    } else {
        MpfbCharacterRecipe::default_male()
    };

    let rec = cs.mpfb.active_recipe_mut();
    rec.macro_vals = defaults.macro_vals.clone();
    rec.bipolar_targets.clear();
    rec.custom_targets.clear();
    rec.appearance.underwear = snap
        .underwear
        .clone()
        .filter(|s| matches!(s.as_str(), "athletic" | "none"))
        .unwrap_or_else(|| defaults.appearance.underwear.clone());
    rec.appearance.underwear_color = snap
        .underwear_color
        .clone()
        .filter(|c| UNDERWEAR_COLORS.iter().any(|&(id, _, _)| id == c.as_str()))
        .unwrap_or_else(|| defaults.appearance.underwear_color.clone());
    rec.appearance.chest_fit = snap
        .chest_fit
        .clone()
        .filter(|m| matches!(m.as_str(), "natural" | "supported" | "compressed"))
        .unwrap_or_else(|| {
            if is_female && rec.appearance.underwear == "athletic" {
                "supported".into()
            } else {
                "natural".into()
            }
        });

    let mut race_touched = false;
    for (k, &v) in &snap.macros {
        let clamped = v.clamp(0.0, 1.0);
        match k.as_str() {
            "gender" => rec.macro_vals.gender = clamped,
            "age" => rec.macro_vals.age = clamped,
            "muscle" => rec.macro_vals.muscle = clamped,
            "weight" => rec.macro_vals.weight = clamped,
            "proportions" => rec.macro_vals.proportions = clamped,
            "height" => rec.macro_vals.height = clamped,
            "cupsize" => rec.macro_vals.cupsize = clamped,
            "firmness" => rec.macro_vals.firmness = clamped,
            "race.caucasian" => {
                rec.macro_vals.race.caucasian = clamped;
                race_touched = true;
            }
            "race.asian" => {
                rec.macro_vals.race.asian = clamped;
                race_touched = true;
            }
            "race.african" => {
                rec.macro_vals.race.african = clamped;
                race_touched = true;
            }
            _ => {}
        }
    }
    if race_touched {
        rec.macro_vals.race.normalize();
    }

    for (k, &v) in &snap.morphs {
        let clamped = v.clamp(-1.0, 1.0);
        if crate::mpfb::CURATED_SLIDERS
            .iter()
            .any(|d| d.id == k.as_str())
        {
            rec.bipolar_targets.insert(k.clone(), clamped);
        } else {
            rec.custom_targets.insert(k.clone(), clamped);
        }
    }

    // Physics & skin shading overrides
    rec.appearance.soft_body_physics = 1.0;
    rec.appearance.breast_physics = 1.0;
    rec.appearance.glute_physics = 1.0;
    for (k, &v) in &snap.phys_overrides {
        let clamped = v.clamp(0.0, 1.5);
        match k.as_str() {
            "int" => rec.appearance.soft_body_physics = clamped,
            "breast" => rec.appearance.breast_physics = clamped,
            "glute" => rec.appearance.glute_physics = clamped,
            _ => {}
        }
    }
    rec.appearance.skin_warmth = defaults.appearance.skin_warmth;
    rec.appearance.skin_sss = defaults.appearance.skin_sss;
    rec.appearance.skin_oil_strength = defaults.appearance.skin_oil_strength;
    rec.appearance.skin_micro_strength = defaults.appearance.skin_micro_strength;
    for (k, &v) in &snap.skin_overrides {
        match k.as_str() {
            "warmth" => rec.appearance.skin_warmth = v.clamp(-1.0, 1.0),
            "sss" => rec.appearance.skin_sss = v.clamp(0.0, 1.5),
            "oil" => rec.appearance.skin_oil_strength = v.clamp(0.0, 1.5),
            "micro" => rec.appearance.skin_micro_strength = v.clamp(0.0, 1.5),
            _ => {}
        }
    }

    cs.creator.take_repro(snap);
    crate::face_cmd::hold(cs, &snap.face);
    let rec = cs.mpfb.active_recipe_mut();

    let swatch_color =
        (rec.appearance.underwear == "athletic").then(|| rec.appearance.underwear_color.clone());
    cs.physics_enabled = snap.physics_enabled.unwrap_or(true);
    cs.mpfb.live.phys_reset_requested = true;
    cs.mpfb.mark_underwear_toggle_dirty();
    if let Some(color) = swatch_color {
        cs.mpfb.mark_swatch_dirty(color);
    }
    cs.mpfb.mark_live_morph_dirty();

    // Camera orbit + FOV
    if let Some(target) = snap.cam_target {
        cs.orbit_target = target;
    }
    if let Some(dist) = snap.cam_dist {
        cs.orbit_distance = dist;
    }
    if let Some(yaw) = snap.cam_yaw {
        cs.orbit_yaw_deg = yaw;
    }
    if let Some(pitch) = snap.cam_pitch {
        cs.orbit_pitch_deg = pitch;
    }
    if let Some(fov) = snap.cam_fov {
        cs.fov_deg = fov;
    }
    if let Some(cyaw) = snap.char_yaw {
        cs.yaw_deg = cyaw;
    }
}

fn parse_kv_map(val: &str, out: &mut BTreeMap<String, f32>) {
    for item in val.split(',') {
        if let Some((k, v)) = item.split_once(':')
            && let Ok(num) = v.parse::<f32>()
            && num.is_finite()
        {
            out.insert(k.trim().to_string(), num);
        }
    }
}

fn debug_mode_token(mode: &DebugMode) -> String {
    match mode {
        DebugMode::Off => "off".into(),
        DebugMode::Wireframe => "wireframe".into(),
        DebugMode::Bones => "bones".into(),
        DebugMode::Dangly => "dangly".into(),
        DebugMode::Capsules => "capsules".into(),
        DebugMode::Channel(ch) => ch.clone(),
        DebugMode::Shader(_, name) => (*name).to_string(),
    }
}

#[cfg(feature = "probes")]
pub mod probes {
    use super::*;
    use kjk_game::viewer::CharacterPreviewSpec;
    use vfs::Game;

    pub fn repro_snapshot_is_compact_and_round_trips_all_fields() {
        let spec = CharacterPreviewSpec {
            appearance: Some(4),
            ..CharacterPreviewSpec::default()
        };
        let mut cs = CharacterState::new(Game::Kotor1, spec, "neutral".into(), [0.0; 3], 0.0);
        cs.stats.body_model = "mpfbf".into();
        cs.active_clip = Some("BOTH_A2_T__B_".into());
        cs.active_clip_len = 1.23;
        cs.clip_time = 0.42;
        cs.clip_speed = 0.25;
        cs.clip_playing = false;
        cs.orbit_target = [0.02, -0.05, 1.12];
        cs.orbit_distance = 1.65;
        cs.orbit_yaw_deg = 38.5;
        cs.orbit_pitch_deg = -7.2;
        cs.fov_deg = 26.0;
        cs.light_yaw_deg = 45.0;
        cs.lod_override = "high".into();
        cs.debug = DebugMode::Shader(8, "clay");
        {
            let rec = cs.mpfb.active_recipe_mut();
            rec.macro_vals.muscle = 0.85;
            rec.macro_vals.height = 0.68;
            rec.bipolar_targets.insert("waist_size".into(), -0.45);
            rec.bipolar_targets.insert("glute_volume".into(), 0.55);
            rec.appearance.underwear = "none".into();
            rec.appearance.chest_fit = "natural".into();
        }

        let line = format_repro(&cs);
        assert!(line.starts_with("KJK-REPRO/1 "), "got: {line}");
        assert!(
            line.len() < 340,
            "expected compact line, got {} chars: {line}",
            line.len()
        );
        assert!(line.contains("clip=BOTH_A2_T__B_"));
        assert!(line.contains("t=0.420/1.230 f=13"));
        assert!(line.contains("macro=muscle:0.85,height:0.68"));
        assert!(line.contains("morph=glute_volume:0.55,waist_size:-0.45"));
        assert!(line.contains("uw=none"));
        assert!(line.contains("dbg=clay"));

        // Parse back (even wrapped in markdown backticks) and verify exact fields.
        let parsed = parse_repro(&format!("`{line}`")).expect("parse_repro");
        assert_eq!(parsed.clip, "BOTH_A2_T__B_");
        assert!((parsed.time_s - 0.42).abs() < 1e-3);
        assert_eq!(parsed.frame_30fps, 13);
        assert_eq!(parsed.appearance, Some(4));
        assert_eq!(parsed.is_female, Some(true));
        assert_eq!(parsed.underwear.as_deref(), Some("none"));
        assert_eq!(parsed.chest_fit.as_deref(), Some("natural"));
        assert_eq!(parsed.cam_target, Some([0.02, -0.05, 1.12]));
        assert_eq!(parsed.cam_dist, Some(1.65));
        assert_eq!(parsed.cam_yaw, Some(38.5));
        assert_eq!(parsed.cam_pitch, Some(-7.2));
        assert_eq!(parsed.macros.get("muscle"), Some(&0.85));
        assert_eq!(parsed.macros.get("height"), Some(&0.68));
        assert_eq!(parsed.morphs.get("waist_size"), Some(&-0.45));
        assert_eq!(parsed.morphs.get("glute_volume"), Some(&0.55));
        assert_eq!(parsed.light_yaw, Some(45.0));
        assert_eq!(parsed.lod.as_deref(), Some("high"));
        assert_eq!(parsed.debug.as_deref(), Some("clay"));

        // Apply onto a fresh CharacterState and verify proportions + camera match.
        let mut cs2 = CharacterState::new(
            Game::Kotor1,
            CharacterPreviewSpec::default(),
            "neutral".into(),
            [0.0; 3],
            0.0,
        );
        apply_recipe_and_view(&mut cs2, &parsed);
        assert!((cs2.mpfb.active_recipe().macro_vals.muscle - 0.85).abs() < 1e-3);
        assert!((cs2.mpfb.active_recipe().macro_vals.height - 0.68).abs() < 1e-3);
        assert_eq!(
            cs2.mpfb.active_recipe().bipolar_targets.get("waist_size"),
            Some(&-0.45)
        );
        assert_eq!(cs2.mpfb.active_recipe().appearance.underwear, "none");
        assert_eq!(cs2.orbit_distance, 1.65);
        assert_eq!(cs2.orbit_yaw_deg, 38.5);
    }

    pub fn default_character_repro_omits_default_macro_and_morph_blocks() {
        let spec = CharacterPreviewSpec {
            appearance: Some(4),
            ..CharacterPreviewSpec::default()
        };
        let mut cs = CharacterState::new(Game::Kotor1, spec, "neutral".into(), [0.0; 3], 0.0);
        cs.stats.body_model = "mpfbf".into();
        cs.active_clip = Some("g2w1".into());
        cs.active_clip_len = 1.50;
        cs.clip_time = 0.24;

        let line = format_repro(&cs);
        assert!(
            !line.contains("macro="),
            "default macros should be omitted: {line}"
        );
        assert!(
            !line.contains("morph="),
            "zero morphs should be omitted: {line}"
        );
        assert!(
            !line.contains("phys="),
            "default physics should be omitted: {line}"
        );
        assert!(
            !line.contains("skin="),
            "default skin should be omitted: {line}"
        );
        assert!(
            line.len() < 210,
            "expected ultra-condensed line, got {} chars: {line}",
            line.len()
        );
    }
}
