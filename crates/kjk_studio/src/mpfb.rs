//! Live MakeHuman / MPFB2 Sliders UI, background Blender worker bridge, and
//! console commands for `kjk-studio` Character Preview Mode.

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bevy::mesh::{Indices, VertexAttributeValues};
use bevy::prelude::*;
use bevy_egui::egui;
use character_gen::soft_body::{
    REGION_PIVOTS_KOTOR, RegionBoneSample, SoftBodyBodyParams, SoftBodyChestFit, SoftBodySettings,
    SoftBodySolver, SoftBodyWeightBank,
};
use game_render::material::OdysseyMaterial;
use kjk_game::scene::{ActiveScenes, PrimaryScene, SceneModel};

use crate::character::{CharacterState, PendingAction};
use crate::state::EditorState;
use crate::watch::WatchChange;

/// Macro slider keys in canonical `.mpfbm` binary header order.
const MACRO_KEYS: [&str; 8] = [
    "gender",
    "age",
    "muscle",
    "weight",
    "proportions",
    "height",
    "cupsize",
    "firmness",
];

/// Ancestry slider keys in canonical `.mpfbm` binary header order.
const RACE_KEYS: [&str; 3] = ["caucasian", "asian", "african"];

const MORPH_MAGIC: &[u8; 8] = b"MPFBM001";
const NORMAL_DEQUANT_SCALE: f32 = 2.0 / 127.0;
/// Minimum adult age slider floor (~18 yr); avoids MakeHuman `age=0.0` infant geometry.
const AGE_MIN: f32 = 0.28;

/// Uniform root stature scale relative to the baked neutral height (`0.90x..1.12x`).
pub(crate) fn height_scale_factor(height: f32, baked_height: f32) -> f32 {
    let s = |h: f32| 0.90 + 0.22 * h.clamp(0.0, 1.0);
    s(height) / s(baked_height).max(1e-4)
}

/// Debounce interval before auto-applying slider edits to the warm Blender worker.
const AUTO_APPLY_DEBOUNCE: Duration = Duration::from_millis(400);

/// Available athletic underwear color swatches (kept in sync with
/// `UNDERWEAR_PALETTES` in `tools/mpfb_mannequin/build_mpfb_mannequin_mod.py`).
pub(crate) const UNDERWEAR_COLORS: &[(&str, &str, [u8; 3])] = &[
    ("charcoal", "Charcoal", [46, 51, 60]),
    ("navy", "Navy", [36, 52, 78]),
    ("olive", "Olive", [58, 69, 53]),
    ("sand", "Sand", [140, 128, 112]),
    ("burgundy", "Burgundy", [92, 38, 50]),
];

/// Eye color options matching `discover_eye_mhmat` preferences.
const EYE_COLORS: &[&str] = &["brown", "hazel", "green", "blue", "grey"];

/// Female MHR chest support presets (matched to locked `female_chest_morphs_bind.npz`).
pub(crate) const CHEST_FIT_MODES: &[(&str, &str)] = &[
    ("natural", "Natural"),
    ("supported", "Supported"),
    ("compressed", "Compressed"),
];

fn default_chest_fit_supported() -> String {
    "supported".into()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MpfbTab {
    Macro,
    Face,
    Body,
    Style,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct BipolarSliderDef {
    pub(crate) id: &'static str,
    pub(crate) label: &'static str,
    pub(crate) neg_target: &'static str,
    pub(crate) pos_target: &'static str,
    pub(crate) tab: MpfbTab,
}

/// 34 curated bipolar MakeHuman morph slider pairs (all verified present under
/// `mpfb2/src/mpfb/data/targets/`).
pub(crate) const CURATED_SLIDERS: &[BipolarSliderDef] = &[
    // Face (18)
    BipolarSliderDef {
        id: "head_width",
        label: "Head Width",
        neg_target: "head/head-scale-horiz-decr",
        pos_target: "head/head-scale-horiz-incr",
        tab: MpfbTab::Face,
    },
    BipolarSliderDef {
        id: "head_length",
        label: "Head Length",
        neg_target: "head/head-scale-vert-decr",
        pos_target: "head/head-scale-vert-incr",
        tab: MpfbTab::Face,
    },
    BipolarSliderDef {
        id: "face_shape",
        label: "Face Oval / Square",
        neg_target: "head/head-oval",
        pos_target: "head/head-square",
        tab: MpfbTab::Face,
    },
    BipolarSliderDef {
        id: "forehead_height",
        label: "Forehead Height",
        neg_target: "forehead/forehead-scale-vert-decr",
        pos_target: "forehead/forehead-scale-vert-incr",
        tab: MpfbTab::Face,
    },
    BipolarSliderDef {
        id: "brow_height",
        label: "Brow Height",
        neg_target: "eyebrows/eyebrows-trans-down",
        pos_target: "eyebrows/eyebrows-trans-up",
        tab: MpfbTab::Face,
    },
    BipolarSliderDef {
        id: "brow_tilt",
        label: "Brow Tilt",
        neg_target: "eyebrows/eyebrows-angle-down",
        pos_target: "eyebrows/eyebrows-angle-up",
        tab: MpfbTab::Face,
    },
    BipolarSliderDef {
        id: "eye_size",
        label: "Eye Size",
        neg_target: "eyes/eye-scale-decr",
        pos_target: "eyes/eye-scale-incr",
        tab: MpfbTab::Face,
    },
    BipolarSliderDef {
        id: "eye_spacing",
        label: "Eye Spacing",
        neg_target: "eyes/eye-trans-in",
        pos_target: "eyes/eye-trans-out",
        tab: MpfbTab::Face,
    },
    BipolarSliderDef {
        id: "nose_width",
        label: "Nose Width",
        neg_target: "nose/nose-width1-decr",
        pos_target: "nose/nose-width1-incr",
        tab: MpfbTab::Face,
    },
    BipolarSliderDef {
        id: "nose_length",
        label: "Nose Length",
        neg_target: "nose/nose-scale-vert-decr",
        pos_target: "nose/nose-scale-vert-incr",
        tab: MpfbTab::Face,
    },
    BipolarSliderDef {
        id: "nose_tip",
        label: "Nose Tip",
        neg_target: "nose/nose-point-down",
        pos_target: "nose/nose-point-up",
        tab: MpfbTab::Face,
    },
    BipolarSliderDef {
        id: "cheekbones",
        label: "Cheekbones",
        neg_target: "cheek/cheek-bones-decr",
        pos_target: "cheek/cheek-bones-incr",
        tab: MpfbTab::Face,
    },
    BipolarSliderDef {
        id: "cheek_fullness",
        label: "Cheek Fullness",
        neg_target: "cheek/cheek-volume-decr",
        pos_target: "cheek/cheek-volume-incr",
        tab: MpfbTab::Face,
    },
    BipolarSliderDef {
        id: "mouth_width",
        label: "Mouth Width",
        neg_target: "mouth/mouth-scale-horiz-decr",
        pos_target: "mouth/mouth-scale-horiz-incr",
        tab: MpfbTab::Face,
    },
    BipolarSliderDef {
        id: "upper_lip",
        label: "Upper Lip",
        neg_target: "mouth/mouth-upperlip-height-decr",
        pos_target: "mouth/mouth-upperlip-height-incr",
        tab: MpfbTab::Face,
    },
    BipolarSliderDef {
        id: "chin_width",
        label: "Chin Width",
        neg_target: "chin/chin-width-decr",
        pos_target: "chin/chin-width-incr",
        tab: MpfbTab::Face,
    },
    BipolarSliderDef {
        id: "chin_projection",
        label: "Chin Projection",
        neg_target: "chin/chin-prominent-decr",
        pos_target: "chin/chin-prominent-incr",
        tab: MpfbTab::Face,
    },
    BipolarSliderDef {
        id: "jaw_drop",
        label: "Jaw Drop",
        neg_target: "chin/chin-jaw-drop-decr",
        pos_target: "chin/chin-jaw-drop-incr",
        tab: MpfbTab::Face,
    },
    // Body (16)
    BipolarSliderDef {
        id: "neck_width",
        label: "Neck Width",
        neg_target: "neck/neck-scale-horiz-decr",
        pos_target: "neck/neck-scale-horiz-incr",
        tab: MpfbTab::Body,
    },
    BipolarSliderDef {
        id: "neck_length",
        label: "Neck Length",
        neg_target: "neck/neck-scale-vert-decr",
        pos_target: "neck/neck-scale-vert-incr",
        tab: MpfbTab::Body,
    },
    BipolarSliderDef {
        id: "shoulder_width",
        label: "Shoulder Width",
        neg_target: "torso/measure-shoulder-dist-decr",
        pos_target: "torso/measure-shoulder-dist-incr",
        tab: MpfbTab::Body,
    },
    BipolarSliderDef {
        id: "torso_width",
        label: "Torso Width",
        neg_target: "torso/torso-scale-horiz-decr",
        pos_target: "torso/torso-scale-horiz-incr",
        tab: MpfbTab::Body,
    },
    BipolarSliderDef {
        id: "chest_depth",
        label: "Chest Depth",
        neg_target: "torso/torso-scale-depth-decr",
        pos_target: "torso/torso-scale-depth-incr",
        tab: MpfbTab::Body,
    },
    BipolarSliderDef {
        id: "torso_vshape",
        label: "Torso V-Shape",
        neg_target: "torso/torso-vshape-decr",
        pos_target: "torso/torso-vshape-incr",
        tab: MpfbTab::Body,
    },
    BipolarSliderDef {
        id: "pectorals",
        label: "Pectorals",
        neg_target: "torso/torso-muscle-pectoral-decr",
        pos_target: "torso/torso-muscle-pectoral-incr",
        tab: MpfbTab::Body,
    },
    BipolarSliderDef {
        id: "waist_size",
        label: "Waist Size",
        neg_target: "torso/measure-waist-circ-decr",
        pos_target: "torso/measure-waist-circ-incr",
        tab: MpfbTab::Body,
    },
    BipolarSliderDef {
        id: "stomach_tone",
        label: "Stomach Tone",
        neg_target: "stomach/stomach-tone-decr",
        pos_target: "stomach/stomach-tone-incr",
        tab: MpfbTab::Body,
    },
    BipolarSliderDef {
        id: "hip_width",
        label: "Hip Width",
        neg_target: "hip/hip-scale-horiz-decr",
        pos_target: "hip/hip-scale-horiz-incr",
        tab: MpfbTab::Body,
    },
    BipolarSliderDef {
        id: "hip_depth",
        label: "Hip Depth",
        neg_target: "hip/hip-scale-depth-decr",
        pos_target: "hip/hip-scale-depth-incr",
        tab: MpfbTab::Body,
    },
    BipolarSliderDef {
        id: "glute_volume",
        label: "Glute Volume",
        neg_target: "buttocks/buttocks-volume-decr",
        pos_target: "buttocks/buttocks-volume-incr",
        tab: MpfbTab::Body,
    },
    BipolarSliderDef {
        id: "upperarm_muscle",
        label: "Upper Arm Muscle",
        neg_target: "arms/upperarm-muscle-decr",
        pos_target: "arms/upperarm-muscle-incr",
        tab: MpfbTab::Body,
    },
    BipolarSliderDef {
        id: "forearm_muscle",
        label: "Forearm Muscle",
        neg_target: "arms/lowerarm-muscle-decr",
        pos_target: "arms/lowerarm-muscle-incr",
        tab: MpfbTab::Body,
    },
    BipolarSliderDef {
        id: "thigh_muscle",
        label: "Thigh Muscle",
        neg_target: "legs/upperleg-muscle-decr",
        pos_target: "legs/upperleg-muscle-incr",
        tab: MpfbTab::Body,
    },
    BipolarSliderDef {
        id: "calf_muscle",
        label: "Calf Muscle",
        neg_target: "legs/lowerleg-muscle-decr",
        pos_target: "legs/lowerleg-muscle-incr",
        tab: MpfbTab::Body,
    },
];

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct MpfbRace {
    pub(crate) caucasian: f32,
    pub(crate) asian: f32,
    pub(crate) african: f32,
}

impl MpfbRace {
    pub(crate) fn normalize(&mut self) {
        self.caucasian = self.caucasian.clamp(0.0, 1.0);
        self.asian = self.asian.clamp(0.0, 1.0);
        self.african = self.african.clamp(0.0, 1.0);
        let sum = self.caucasian + self.asian + self.african;
        if sum <= 1e-5 {
            self.caucasian = 1.0;
            self.asian = 0.0;
            self.african = 0.0;
        } else {
            self.caucasian /= sum;
            self.asian /= sum;
            self.african /= sum;
        }
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct MpfbMacro {
    pub(crate) gender: f32,
    pub(crate) age: f32,
    pub(crate) muscle: f32,
    pub(crate) weight: f32,
    pub(crate) proportions: f32,
    pub(crate) height: f32,
    pub(crate) cupsize: f32,
    pub(crate) firmness: f32,
    pub(crate) race: MpfbRace,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct MpfbAppearance {
    pub(crate) underwear: String,
    pub(crate) underwear_color: String,
    #[serde(default = "default_chest_fit_supported")]
    pub(crate) chest_fit: String,
    pub(crate) hair: String,
    pub(crate) eyebrows: String,
    pub(crate) eyelashes: String,
    pub(crate) skin: String,
    pub(crate) eye_color: String,
    pub(crate) skin_warmth: f32,
    pub(crate) skin_sss: f32,
    pub(crate) skin_oil_strength: f32,
    pub(crate) skin_micro_strength: f32,
    #[serde(default = "default_phys_one")]
    pub(crate) soft_body_physics: f32,
    #[serde(default = "default_phys_one")]
    pub(crate) breast_physics: f32,
    #[serde(default = "default_phys_one")]
    pub(crate) glute_physics: f32,
}

fn default_phys_one() -> f32 {
    1.0
}

impl MpfbAppearance {
    pub(crate) fn soft_body_settings(&self) -> SoftBodySettings {
        let intensity = self.soft_body_physics.clamp(0.0, 1.5);
        SoftBodySettings {
            enabled: intensity > 1e-4,
            intensity,
            breast_scale: self.breast_physics.clamp(0.0, 1.5),
            glute_scale: self.glute_physics.clamp(0.0, 1.5),
        }
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct MpfbCharacterRecipe {
    pub(crate) prefix: String,
    pub(crate) is_female: bool,
    pub(crate) head_stem: String,
    pub(crate) body_stem: String,
    pub(crate) body_tex_slot: String,
    pub(crate) macro_vals: MpfbMacro,
    #[serde(default)]
    pub(crate) bipolar_targets: BTreeMap<String, f32>,
    #[serde(default)]
    pub(crate) custom_targets: BTreeMap<String, f32>,
    pub(crate) appearance: MpfbAppearance,
}

impl MpfbCharacterRecipe {
    pub(crate) fn default_female() -> Self {
        Self {
            prefix: "mpfbf".into(),
            is_female: true,
            head_stem: "p_bastilah".into(),
            body_stem: "p_bastilaba".into(),
            body_tex_slot: "p_bastilaba01".into(),
            macro_vals: MpfbMacro {
                gender: 0.0,
                age: 0.45,
                muscle: 0.48,
                weight: 0.43,
                proportions: 0.52,
                height: 0.50,
                cupsize: 0.50,
                firmness: 0.65,
                race: MpfbRace {
                    caucasian: 0.85,
                    asian: 0.10,
                    african: 0.05,
                },
            },
            bipolar_targets: BTreeMap::new(),
            custom_targets: BTreeMap::new(),
            appearance: MpfbAppearance {
                underwear: "athletic".into(),
                underwear_color: "charcoal".into(),
                chest_fit: "supported".into(),
                hair: "hair/ponytail01/ponytail01.mhclo".into(),
                eyebrows: "eyebrows/mindfront_eyebrows_04/mindfront_eyebrows_04.mhclo".into(),
                eyelashes: "eyelashes/eyelashes02/eyelashes02.mhclo".into(),
                skin: "skins/young_caucasian_female2/young_caucasian_female2.mhmat".into(),
                eye_color: "brown".into(),
                skin_warmth: 0.0,
                skin_sss: 0.58,
                skin_oil_strength: 0.42,
                skin_micro_strength: 0.31,
                soft_body_physics: 1.0,
                breast_physics: 1.0,
                glute_physics: 1.0,
            },
        }
    }

    pub(crate) fn default_male() -> Self {
        Self {
            prefix: "mpfbm".into(),
            is_female: false,
            head_stem: "p_carthh".into(),
            body_stem: "p_carthba".into(),
            body_tex_slot: "p_carthba01".into(),
            macro_vals: MpfbMacro {
                gender: 1.0,
                age: 0.52,
                muscle: 0.62,
                weight: 0.48,
                proportions: 0.54,
                height: 0.54,
                cupsize: 0.50,
                firmness: 0.50,
                race: MpfbRace {
                    caucasian: 0.90,
                    asian: 0.05,
                    african: 0.05,
                },
            },
            bipolar_targets: BTreeMap::new(),
            custom_targets: BTreeMap::new(),
            appearance: MpfbAppearance {
                underwear: "athletic".into(),
                underwear_color: "charcoal".into(),
                chest_fit: "natural".into(),
                hair: "hair/short02/short02.mhclo".into(),
                eyebrows: "eyebrows/mindfront_eyebrows_08/mindfront_eyebrows_08.mhclo".into(),
                eyelashes: "eyelashes/eyelashes01/eyelashes01.mhclo".into(),
                skin: "skins/young_caucasian_male2/young_caucasian_male2.mhmat".into(),
                eye_color: "blue".into(),
                skin_warmth: 0.0,
                skin_sss: 0.58,
                skin_oil_strength: 0.42,
                skin_micro_strength: 0.31,
                soft_body_physics: 1.0,
                breast_physics: 1.0,
                glute_physics: 1.0,
            },
        }
    }

    /// Converts this UI recipe into the JSON spec expected by
    /// `build_mpfb_mannequin_mod.py` and `mpfb_studio_worker.py`.
    pub(crate) fn to_worker_spec_json(&self) -> serde_json::Value {
        let mut race = self.macro_vals.race.clone();
        race.normalize();

        let mut targets = serde_json::Map::new();
        for def in CURATED_SLIDERS {
            let val = self.bipolar_targets.get(def.id).copied().unwrap_or(0.0);
            if val.abs() > 1e-4 {
                if val < 0.0 {
                    targets.insert(def.neg_target.into(), serde_json::json!(val.abs()));
                } else {
                    targets.insert(def.pos_target.into(), serde_json::json!(val));
                }
            }
        }
        for (key, &val) in &self.custom_targets {
            if val.abs() > 1e-4 {
                targets.insert(key.clone(), serde_json::json!(val));
            }
        }

        let mut macro_map = serde_json::Map::new();
        macro_map.insert("gender".into(), serde_json::json!(self.macro_vals.gender));
        macro_map.insert("age".into(), serde_json::json!(self.macro_vals.age));
        macro_map.insert("muscle".into(), serde_json::json!(self.macro_vals.muscle));
        macro_map.insert("weight".into(), serde_json::json!(self.macro_vals.weight));
        macro_map.insert(
            "proportions".into(),
            serde_json::json!(self.macro_vals.proportions),
        );
        macro_map.insert("height".into(), serde_json::json!(self.macro_vals.height));
        if self.is_female || self.macro_vals.gender < 0.5 {
            macro_map.insert("cupsize".into(), serde_json::json!(self.macro_vals.cupsize));
            macro_map.insert(
                "firmness".into(),
                serde_json::json!(self.macro_vals.firmness),
            );
        }
        macro_map.insert(
            "race".into(),
            serde_json::json!({
                "caucasian": race.caucasian,
                "asian": race.asian,
                "african": race.african,
            }),
        );

        let eye_pref = match self.appearance.eye_color.as_str() {
            "brown" => vec!["brown", "hazel", "green", "blue"],
            "hazel" => vec!["hazel", "brown", "green", "blue"],
            "green" => vec!["green", "hazel", "blue", "brown"],
            "grey" => vec!["grey", "blue", "green", "brown"],
            _ => vec!["blue", "grey", "green", "brown"],
        };

        serde_json::json!({
            "prefix": self.prefix,
            "is_female": self.is_female,
            "head_stem": self.head_stem,
            "body_stem": self.body_stem,
            "body_tex_slot": self.body_tex_slot,
            "subdiv_levels": 1,
            "macro": macro_map,
            "targets": targets,
            "skin": self.appearance.skin,
            "hair": self.appearance.hair,
            "eyebrows": self.appearance.eyebrows,
            "eyelashes": self.appearance.eyelashes,
            "appearance": {
                "skin": self.appearance.skin,
                "hair": self.appearance.hair,
                "eyebrows": self.appearance.eyebrows,
                "eyelashes": self.appearance.eyelashes,
                "eye_color": eye_pref,
                "underwear": self.appearance.underwear,
                "underwear_color": self.appearance.underwear_color,
                "chest_fit": self.appearance.chest_fit,
                "skin_warmth": self.appearance.skin_warmth,
                "skin_sss": self.appearance.skin_sss,
                "skin_oil_strength": self.appearance.skin_oil_strength,
                "skin_micro_strength": self.appearance.skin_micro_strength,
                "soft_body_physics": self.appearance.soft_body_physics,
                "breast_physics": self.appearance.breast_physics,
                "glute_physics": self.appearance.glute_physics,
            }
        })
    }

    pub(crate) fn apply_worker_json(&mut self, val: &serde_json::Value) {
        if let Some(m) = val.get("macro").and_then(|v| v.as_object()) {
            let set_f = |dst: &mut f32, key: &str| {
                if let Some(x) = m.get(key).and_then(|v| v.as_f64()) {
                    *dst = (x as f32).clamp(0.0, 1.0);
                }
            };
            set_f(&mut self.macro_vals.gender, "gender");
            set_f(&mut self.macro_vals.age, "age");
            set_f(&mut self.macro_vals.muscle, "muscle");
            set_f(&mut self.macro_vals.weight, "weight");
            set_f(&mut self.macro_vals.proportions, "proportions");
            set_f(&mut self.macro_vals.height, "height");
            set_f(&mut self.macro_vals.cupsize, "cupsize");
            set_f(&mut self.macro_vals.firmness, "firmness");
            if let Some(r) = m.get("race").and_then(|v| v.as_object()) {
                if let Some(x) = r.get("caucasian").and_then(|v| v.as_f64()) {
                    self.macro_vals.race.caucasian = x as f32;
                }
                if let Some(x) = r.get("asian").and_then(|v| v.as_f64()) {
                    self.macro_vals.race.asian = x as f32;
                }
                if let Some(x) = r.get("african").and_then(|v| v.as_f64()) {
                    self.macro_vals.race.african = x as f32;
                }
                self.macro_vals.race.normalize();
            }
        }
        if let Some(tmap) = val.get("targets").and_then(|v| v.as_object()) {
            self.bipolar_targets.clear();
            self.custom_targets.clear();
            for (k, v) in tmap {
                let Some(f) = v.as_f64().map(|x| x as f32) else {
                    continue;
                };
                if let Some(def) = CURATED_SLIDERS.iter().find(|d| d.neg_target == k) {
                    self.bipolar_targets
                        .insert(def.id.into(), -f.clamp(0.0, 1.0));
                } else if let Some(def) = CURATED_SLIDERS.iter().find(|d| d.pos_target == k) {
                    self.bipolar_targets
                        .insert(def.id.into(), f.clamp(0.0, 1.0));
                } else {
                    self.custom_targets.insert(k.clone(), f);
                }
            }
        }
        if let Some(s) = val.get("skin").and_then(|v| v.as_str()) {
            self.appearance.skin = s.to_string();
        }
        if let Some(s) = val.get("hair").and_then(|v| v.as_str()) {
            self.appearance.hair = s.to_string();
        }
        if let Some(s) = val.get("eyebrows").and_then(|v| v.as_str()) {
            self.appearance.eyebrows = s.to_string();
        }
        if let Some(s) = val.get("eyelashes").and_then(|v| v.as_str()) {
            self.appearance.eyelashes = s.to_string();
        }
        if let Some(app) = val.get("appearance").and_then(|v| v.as_object()) {
            for (key, dst) in [
                ("skin", &mut self.appearance.skin),
                ("hair", &mut self.appearance.hair),
                ("eyebrows", &mut self.appearance.eyebrows),
                ("eyelashes", &mut self.appearance.eyelashes),
                ("underwear", &mut self.appearance.underwear),
                ("underwear_color", &mut self.appearance.underwear_color),
                ("chest_fit", &mut self.appearance.chest_fit),
            ] {
                if let Some(s) = app.get(key).and_then(|v| v.as_str()) {
                    *dst = s.to_string();
                }
            }
            if let Some(ec) = app.get("eye_color") {
                if let Some(s) = ec.as_str() {
                    self.appearance.eye_color = s.to_ascii_lowercase();
                } else if let Some(first) = ec
                    .as_array()
                    .and_then(|a| a.first())
                    .and_then(|v| v.as_str())
                {
                    self.appearance.eye_color = first.to_ascii_lowercase();
                }
            }
            for (key, dst) in [
                ("skin_warmth", &mut self.appearance.skin_warmth),
                ("skin_sss", &mut self.appearance.skin_sss),
                ("skin_oil_strength", &mut self.appearance.skin_oil_strength),
                (
                    "skin_micro_strength",
                    &mut self.appearance.skin_micro_strength,
                ),
                ("soft_body_physics", &mut self.appearance.soft_body_physics),
                ("breast_physics", &mut self.appearance.breast_physics),
                ("glute_physics", &mut self.appearance.glute_physics),
            ] {
                if let Some(x) = app.get(key).and_then(|v| v.as_f64()) {
                    *dst = x as f32;
                }
            }
        }
    }
}

/// Asset catalog scanned dynamically from `work_mpfb`.
#[derive(Debug, Default)]
pub(crate) struct MpfbCatalog {
    pub(crate) scanned: bool,
    pub(crate) work_dir: Option<PathBuf>,
    pub(crate) worker_script: Option<PathBuf>,
    pub(crate) hair: Vec<String>,
    pub(crate) eyebrows: Vec<String>,
    pub(crate) eyelashes: Vec<String>,
    pub(crate) skins: Vec<String>,
    pub(crate) targets: Vec<String>,
}

impl MpfbCatalog {
    fn ensure_scanned(&mut self) {
        if self.scanned {
            return;
        }
        self.scanned = true;
        self.work_dir = find_mpfb_work_dir();
        self.worker_script = find_worker_script();
        let Some(ref wd) = self.work_dir else {
            return;
        };
        let ud = wd.join("mpfb_user_data");
        self.hair = scan_assets(&ud.join("hair"), "hair", "mhclo");
        self.eyebrows = scan_assets(&ud.join("eyebrows"), "eyebrows", "mhclo");
        self.eyelashes = scan_assets(&ud.join("eyelashes"), "eyelashes", "mhclo");
        self.skins = scan_assets(&ud.join("skins"), "skins", "mhmat");
        self.targets = scan_targets(&wd.join("mpfb2/src/mpfb/data/targets"));
    }
}

fn find_repo_candidates() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        roots.push(cwd);
    }
    if let Ok(exe) = std::env::current_exe() {
        for anc in exe.ancestors().skip(1).take(5) {
            roots.push(anc.to_path_buf());
        }
    }
    roots
}

pub(crate) fn find_mpfb_work_dir() -> Option<PathBuf> {
    if let Some(val) = std::env::var_os("MPFB_WORK_DIR") {
        let p = PathBuf::from(val);
        if p.is_dir() {
            return Some(p);
        }
    }
    for root in find_repo_candidates() {
        let p = root.join("tools/mpfb_mannequin/work_mpfb");
        if p.is_dir() {
            return Some(p);
        }
    }
    None
}

fn find_worker_script() -> Option<PathBuf> {
    for root in find_repo_candidates() {
        let p = root.join("tools/mpfb_mannequin/mpfb_studio_worker.py");
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn find_blender_bin() -> Option<PathBuf> {
    if let Some(val) = std::env::var_os("BLENDER_BIN") {
        let p = PathBuf::from(val);
        if p.is_file() {
            return Some(p);
        }
    }
    let candidates = [
        r"C:\Program Files\Blender Foundation\Blender 5.2\blender.exe",
        r"C:\Program Files\Blender Foundation\Blender 5.1\blender.exe",
        r"C:\Program Files\Blender Foundation\Blender 4.5\blender.exe",
        "/usr/bin/blender",
        "/usr/local/bin/blender",
        "/Applications/Blender.app/Contents/MacOS/Blender",
    ];
    for c in candidates {
        let p = PathBuf::from(c);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn find_blender_user_site(blender_bin: &Path) -> Option<String> {
    let dir = blender_bin.parent()?;
    let mut py_candidates = Vec::new();
    for ver in ["5.2", "5.1", "4.5", "4.4", "4.3"] {
        if cfg!(windows) {
            py_candidates.push(dir.join(ver).join("python/bin/python.exe"));
        } else {
            py_candidates.push(dir.join(ver).join("python/bin/python3.11"));
            py_candidates.push(dir.join(ver).join("python/bin/python3"));
        }
    }
    for py in py_candidates {
        if !py.is_file() {
            continue;
        }
        if let Ok(out) = Command::new(&py)
            .args(["-c", "import site; print(site.getusersitepackages())"])
            .output()
            && out.status.success()
        {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !s.is_empty() {
                return Some(s);
            }
        }
    }
    None
}

fn scan_assets(dir: &Path, prefix: &str, ext: &str) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Ok(inner) = std::fs::read_dir(&path) else {
            continue;
        };
        for f in inner.flatten() {
            let fp = f.path();
            if fp
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case(ext))
                && let (Some(sub), Some(name)) = (
                    path.file_name().and_then(|s| s.to_str()),
                    fp.file_name().and_then(|s| s.to_str()),
                )
            {
                out.push(format!("{prefix}/{sub}/{name}"));
            }
        }
    }
    out.sort();
    out
}

fn scan_targets(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(cats) = std::fs::read_dir(root) else {
        return out;
    };
    for cat in cats.flatten() {
        let cpath = cat.path();
        if !cpath.is_dir() {
            continue;
        }
        let Some(cname) = cpath.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if cname == "macrodetails" || cname.starts_with('_') {
            continue;
        }
        let Ok(files) = std::fs::read_dir(&cpath) else {
            continue;
        };
        for f in files.flatten() {
            let fname = f.file_name();
            let s = fname.to_string_lossy();
            if let Some(stem) = s.strip_suffix(".target.gz") {
                out.push(format!("{cname}/{stem}"));
            }
        }
    }
    out.sort();
    out
}

enum WorkerMsg {
    Ready,
    BuildOk {
        prefix: String,
        elapsed_ms: f64,
        dirty_files: Vec<PathBuf>,
        mod_dir: PathBuf,
        baked_lods: bool,
    },
    BuildErr(String),
    Exited(String),
}

struct WorkerConn {
    child: Child,
    tx: Sender<String>,
    rx: Receiver<WorkerMsg>,
    ready: bool,
    in_flight_mod_dir: Option<PathBuf>,
}

/// Manages a lazily-spawned persistent warm Blender MPFB2 worker process.
pub(crate) struct MpfbWorkerHandle {
    conn: Mutex<Option<WorkerConn>>,
}

impl MpfbWorkerHandle {
    fn new() -> Self {
        Self {
            conn: Mutex::new(None),
        }
    }

    fn spawn(work_dir: &Path, worker_script: &Path) -> Result<WorkerConn, String> {
        let blender = find_blender_bin()
            .ok_or_else(|| "Blender executable not found (set BLENDER_BIN)".to_string())?;
        let mut cmd = Command::new(&blender);
        cmd.args([
            "--background",
            "--python-use-system-env",
            "--python",
            &worker_script.to_string_lossy(),
        ])
        .env("MPFB_WORK_DIR", work_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());

        if let Some(user_site) = find_blender_user_site(&blender) {
            cmd.env("PYTHONPATH", user_site);
        }
        if let Ok(exe) = std::env::current_exe()
            && let Some(dir) = exe.parent()
        {
            let kjk = dir.join(if cfg!(windows) { "kjk.exe" } else { "kjk" });
            if kjk.is_file() {
                cmd.env("KJK_BIN", kjk);
            }
        }

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("failed to spawn Blender worker: {e}"))?;
        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| "worker stdin unavailable".to_string())?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "worker stdout unavailable".to_string())?;

        let (tx_in, rx_in) = mpsc::channel::<String>();
        let (tx_out, rx_out) = mpsc::channel::<WorkerMsg>();

        std::thread::Builder::new()
            .name("mpfb-worker-tx".into())
            .spawn(move || {
                while let Ok(line) = rx_in.recv() {
                    if stdin.write_all(line.as_bytes()).is_err()
                        || stdin.write_all(b"\n").is_err()
                        || stdin.flush().is_err()
                    {
                        break;
                    }
                }
            })
            .map_err(|e| format!("failed to spawn worker writer thread: {e}"))?;

        std::thread::Builder::new()
            .name("mpfb-worker-rx".into())
            .spawn(move || {
                let reader = BufReader::new(stdout);
                for line in reader.lines() {
                    let Ok(line) = line else {
                        break;
                    };
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    let Ok(v) = serde_json::from_str::<serde_json::Value>(trimmed) else {
                        continue;
                    };
                    if v.get("ready").and_then(|x| x.as_bool()) == Some(true) {
                        let _ = tx_out.send(WorkerMsg::Ready);
                    } else if v.get("ok").and_then(|x| x.as_bool()) == Some(true) {
                        if v.get("bye").and_then(|x| x.as_bool()) == Some(true) {
                            break;
                        }
                        let prefix = v
                            .get("prefix")
                            .and_then(|x| x.as_str())
                            .unwrap_or("")
                            .to_string();
                        let elapsed_ms =
                            v.get("elapsed_ms").and_then(|x| x.as_f64()).unwrap_or(0.0);
                        let baked_lods = v
                            .get("baked_lods")
                            .and_then(|x| x.as_bool())
                            .unwrap_or(false);
                        let dirty_files = v
                            .get("dirty_files")
                            .and_then(|x| x.as_array())
                            .map(|arr| {
                                arr.iter()
                                    .filter_map(|p| p.as_str().map(PathBuf::from))
                                    .collect()
                            })
                            .unwrap_or_else(Vec::new);
                        let _ = tx_out.send(WorkerMsg::BuildOk {
                            prefix,
                            elapsed_ms,
                            dirty_files,
                            mod_dir: PathBuf::new(),
                            baked_lods,
                        });
                    } else if let Some(err) = v.get("error").and_then(|x| x.as_str()) {
                        let _ = tx_out.send(WorkerMsg::BuildErr(err.to_string()));
                    }
                }
                let _ = tx_out.send(WorkerMsg::Exited("worker process closed".into()));
            })
            .map_err(|e| format!("failed to spawn worker reader thread: {e}"))?;

        Ok(WorkerConn {
            child,
            tx: tx_in,
            rx: rx_out,
            ready: false,
            in_flight_mod_dir: None,
        })
    }

    fn shutdown(&self) {
        if let Ok(mut guard) = self.conn.lock()
            && let Some(mut c) = guard.take()
        {
            let _ = c.tx.send(r#"{"cmd":"quit"}"#.to_string());
            let _ = c.child.kill();
            let _ = c.child.wait();
        }
    }
}

impl Drop for MpfbWorkerHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MorphMeshSpec {
    pub(crate) is_head: bool,
    pub(crate) node_name: String,
    pub(crate) vert_count: u32,
}

#[derive(Debug, Clone)]
pub(crate) struct MorphMeshDelta {
    pub(crate) mesh_idx: u16,
    pub(crate) pos_scale: f32,
    pub(crate) indices: Vec<u32>,
    pub(crate) dpos: Vec<[i16; 3]>,
    pub(crate) dnrm: Vec<[i8; 3]>,
}

#[derive(Debug, Clone)]
pub(crate) struct MorphChannel {
    #[allow(dead_code)]
    pub(crate) name: String,
    pub(crate) deltas: Vec<MorphMeshDelta>,
}

/// Compact pre-baked sparse morph bank (`<mod>/mpfb_morphs/<prefix>.mpfbm`) enabling
/// real-time (< 0.5 ms, 2000+ Hz) vertex morphing directly inside Bevy `Assets<Mesh>`.
#[derive(Debug, Clone)]
pub(crate) struct MpfbMorphBank {
    pub(crate) prefix: String,
    pub(crate) baked_macro: [f32; 8],
    pub(crate) baked_race: [f32; 3],
    pub(crate) baked_bipolar: BTreeMap<String, f32>,
    pub(crate) meshes: Vec<MorphMeshSpec>,
    pub(crate) channels: BTreeMap<String, usize>,
    pub(crate) channel_list: Vec<MorphChannel>,
    /// Pre-indexed `[mesh_idx][channel_idx] -> Option<delta_idx>` for O(1) lookup with zero scanning.
    pub(crate) mesh_channel_delta: Vec<Vec<Option<u16>>>,
}

struct ByteCursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> ByteCursor<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or_else(|| "morph bank offset overflow".to_string())?;
        if end > self.bytes.len() {
            return Err(format!(
                "morph bank truncated at byte {} (need {n}, len {})",
                self.pos,
                self.bytes.len()
            ));
        }
        let slice = &self.bytes[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    fn read_u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }

    fn read_u16(&mut self) -> Result<u16, String> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn read_u32(&mut self) -> Result<u32, String> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn read_f32(&mut self) -> Result<f32, String> {
        let b = self.take(4)?;
        Ok(f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn read_str(&mut self) -> Result<String, String> {
        let len = self.read_u16()? as usize;
        let raw = self.take(len)?;
        std::str::from_utf8(raw)
            .map(str::to_string)
            .map_err(|e| format!("invalid UTF-8 in morph bank: {e}"))
    }
}

impl MpfbMorphBank {
    pub(crate) fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        let mut cur = ByteCursor::new(bytes);
        let magic = cur.take(8)?;
        if magic != MORPH_MAGIC {
            return Err(format!("bad morph bank magic: {magic:?}"));
        }
        let prefix = cur.read_str()?;
        let mut baked_macro = [0.0f32; 8];
        for slot in &mut baked_macro {
            *slot = cur.read_f32()?;
        }
        let mut baked_race = [0.0f32; 3];
        for slot in &mut baked_race {
            *slot = cur.read_f32()?;
        }
        let n_baked_bipolar = cur.read_u16()? as usize;
        let mut baked_bipolar = BTreeMap::new();
        for _ in 0..n_baked_bipolar {
            let id = cur.read_str()?;
            let val = cur.read_f32()?;
            baked_bipolar.insert(id, val);
        }
        let n_meshes = cur.read_u16()? as usize;
        let mut meshes = Vec::with_capacity(n_meshes);
        for _ in 0..n_meshes {
            let is_head = cur.read_u8()? != 0;
            let node_name = cur.read_str()?;
            let vert_count = cur.read_u32()?;
            meshes.push(MorphMeshSpec {
                is_head,
                node_name,
                vert_count,
            });
        }
        let n_channels = cur.read_u16()? as usize;
        let mut channels = BTreeMap::new();
        let mut channel_list = Vec::with_capacity(n_channels);
        for ci in 0..n_channels {
            let name = cur.read_str()?;
            let n_deltas = cur.read_u16()? as usize;
            let mut deltas = Vec::with_capacity(n_deltas);
            for _ in 0..n_deltas {
                let mesh_idx = cur.read_u16()?;
                if usize::from(mesh_idx) >= n_meshes {
                    return Err(format!(
                        "morph bank channel '{name}' references out-of-range mesh {mesh_idx}/{n_meshes}"
                    ));
                }
                let pos_scale = cur.read_f32()?;
                let n_verts = cur.read_u32()? as usize;
                let idx_raw = cur.take(
                    n_verts
                        .checked_mul(4)
                        .ok_or_else(|| "morph index byte count overflow".to_string())?,
                )?;
                let mut indices = Vec::with_capacity(n_verts);
                for &chunk in idx_raw.as_chunks::<4>().0 {
                    indices.push(u32::from_le_bytes(chunk));
                }
                let dp_raw = cur.take(
                    n_verts
                        .checked_mul(6)
                        .ok_or_else(|| "morph dpos byte count overflow".to_string())?,
                )?;
                let mut dpos = Vec::with_capacity(n_verts);
                for &chunk in dp_raw.as_chunks::<6>().0 {
                    dpos.push([
                        i16::from_le_bytes([chunk[0], chunk[1]]),
                        i16::from_le_bytes([chunk[2], chunk[3]]),
                        i16::from_le_bytes([chunk[4], chunk[5]]),
                    ]);
                }
                let dn_raw = cur.take(
                    n_verts
                        .checked_mul(3)
                        .ok_or_else(|| "morph dnrm byte count overflow".to_string())?,
                )?;
                let mut dnrm = Vec::with_capacity(n_verts);
                for &chunk in dn_raw.as_chunks::<3>().0 {
                    dnrm.push([chunk[0] as i8, chunk[1] as i8, chunk[2] as i8]);
                }
                deltas.push(MorphMeshDelta {
                    mesh_idx,
                    pos_scale,
                    indices,
                    dpos,
                    dnrm,
                });
            }
            channels.insert(name.clone(), ci);
            channel_list.push(MorphChannel { name, deltas });
        }
        let mut mesh_channel_delta = vec![vec![None; n_channels]; n_meshes];
        for (ci, ch) in channel_list.iter().enumerate() {
            for (di, d) in ch.deltas.iter().enumerate() {
                if let Some(slot) = mesh_channel_delta
                    .get_mut(usize::from(d.mesh_idx))
                    .and_then(|row| row.get_mut(ci))
                {
                    *slot = Some(di as u16);
                }
            }
        }
        Ok(Self {
            prefix,
            baked_macro,
            baked_race,
            baked_bipolar,
            meshes,
            channels,
            channel_list,
            mesh_channel_delta,
        })
    }

    #[cfg(feature = "probes")]
    pub(crate) fn compute_channel_weights(
        &self,
        recipe: &MpfbCharacterRecipe,
    ) -> Vec<(usize, f32)> {
        let mut out = Vec::with_capacity(16);
        self.compute_channel_weights_into(recipe, &mut out);
        out
    }

    pub(crate) fn compute_channel_weights_into(
        &self,
        recipe: &MpfbCharacterRecipe,
        out: &mut Vec<(usize, f32)>,
    ) {
        out.clear();
        let macro_vals = [
            recipe.macro_vals.gender,
            recipe.macro_vals.age,
            recipe.macro_vals.muscle,
            recipe.macro_vals.weight,
            recipe.macro_vals.proportions,
            recipe.macro_vals.height,
            recipe.macro_vals.cupsize,
            recipe.macro_vals.firmness,
        ];
        let include_breast = recipe.is_female || recipe.macro_vals.gender < 0.5;
        for (i, key) in MACRO_KEYS.iter().enumerate() {
            if !include_breast && (i == 6 || i == 7) {
                continue;
            }
            let neutral = self.baked_macro[i];
            let min_v = if i == 1 { AGE_MIN } else { 0.0 };
            let cur = macro_vals[i].clamp(min_v, 1.0);
            if cur > neutral + 1e-4 {
                let w = ((cur - neutral) / (1.0 - neutral).max(1e-4)).clamp(0.0, 1.0);
                if let Some(&ci) = self.channels.get(&format!("macro:{key}:max")) {
                    out.push((ci, w));
                }
            } else if cur < neutral - 1e-4 {
                let w = ((neutral - cur) / (neutral - min_v).max(1e-4)).clamp(0.0, 1.0);
                if let Some(&ci) = self.channels.get(&format!("macro:{key}:min")) {
                    out.push((ci, w));
                }
            }
        }

        let mut race = recipe.macro_vals.race.clone();
        race.normalize();
        let cur_race = [race.caucasian, race.asian, race.african];
        for (i, rkey) in RACE_KEYS.iter().enumerate() {
            let dw = cur_race[i] - self.baked_race[i];
            if dw.abs() > 1e-4
                && let Some(&ci) = self.channels.get(&format!("race:{rkey}"))
            {
                out.push((ci, dw));
            }
        }

        for def in CURATED_SLIDERS {
            let cur = recipe
                .bipolar_targets
                .get(def.id)
                .copied()
                .unwrap_or(0.0)
                .clamp(-1.0, 1.0);
            let baked = self
                .baked_bipolar
                .get(def.id)
                .copied()
                .unwrap_or(0.0)
                .clamp(-1.0, 1.0);
            let d_pos = cur.max(0.0) - baked.max(0.0);
            if d_pos.abs() > 1e-4
                && let Some(&ci) = self.channels.get(&format!("bipolar:{}:pos", def.id))
            {
                out.push((ci, d_pos));
            }
            let d_neg = (-cur).max(0.0) - (-baked).max(0.0);
            if d_neg.abs() > 1e-4
                && let Some(&ci) = self.channels.get(&format!("bipolar:{}:neg", def.id))
            {
                out.push((ci, d_neg));
            }
        }

        // Female locked MHR ChestFit mode (`chest_fit:natural` / `supported` / `compressed`)
        if recipe.is_female {
            let mode = recipe.appearance.chest_fit.to_ascii_lowercase();
            let ch_name = match mode.as_str() {
                "natural" => Some("chest_fit:natural"),
                "compressed" => Some("chest_fit:compressed"),
                "supported" => Some("chest_fit:supported"),
                _ => None,
            };
            if let Some(name) = ch_name
                && let Some(&ci) = self.channels.get(name)
            {
                out.push((ci, 1.0));
            }
        }
    }
}

/// Evaluates sparse morphed positions & normals into caller-owned scratch slices
/// with O(1) pre-indexed delta lookup and dirty-stamped partial normal renormalization.
pub(crate) fn apply_channel_deltas_to_mesh_fast(
    base_pos: &[[f32; 3]],
    base_nrm: &[[f32; 3]],
    out_pos: &mut [[f32; 3]],
    out_nrm: &mut [[f32; 3]],
    dirty_marks: &mut Vec<u32>,
    dirty_stamp: &mut u32,
    touched_verts: &mut Vec<u32>,
    bank: &MpfbMorphBank,
    mesh_idx: usize,
    weights: &[(usize, f32)],
) {
    out_pos.copy_from_slice(base_pos);
    out_nrm.copy_from_slice(base_nrm);
    if weights.is_empty() {
        return;
    }
    let Some(delta_lut) = bank.mesh_channel_delta.get(mesh_idx) else {
        return;
    };
    let n_verts = base_pos.len();
    if dirty_marks.len() < n_verts {
        dirty_marks.resize(n_verts, 0);
    }
    *dirty_stamp = dirty_stamp.wrapping_add(1);
    if *dirty_stamp == 0 {
        dirty_marks.fill(0);
        *dirty_stamp = 1;
    }
    let stamp = *dirty_stamp;
    touched_verts.clear();

    for &(ch_idx, w) in weights {
        let Some(Some(di)) = delta_lut.get(ch_idx) else {
            continue;
        };
        let delta = &bank.channel_list[ch_idx].deltas[usize::from(*di)];
        let pscale = delta.pos_scale * w;
        let nscale = NORMAL_DEQUANT_SCALE * w;
        let indices = &delta.indices;
        let dpos = &delta.dpos;
        let dnrm = &delta.dnrm;
        for k in 0..indices.len() {
            let vi = indices[k] as usize;
            if vi >= n_verts {
                continue;
            }
            let dp = dpos[k];
            let p = &mut out_pos[vi];
            p[0] += f32::from(dp[0]) * pscale;
            p[1] += f32::from(dp[1]) * pscale;
            p[2] += f32::from(dp[2]) * pscale;
            let dn = dnrm[k];
            if (dn[0] | dn[1] | dn[2]) != 0 {
                let n = &mut out_nrm[vi];
                n[0] += f32::from(dn[0]) * nscale;
                n[1] += f32::from(dn[1]) * nscale;
                n[2] += f32::from(dn[2]) * nscale;
                if dirty_marks[vi] != stamp {
                    dirty_marks[vi] = stamp;
                    touched_verts.push(vi as u32);
                }
            }
        }
    }

    for &vi_u32 in touched_verts.iter() {
        let i = vi_u32 as usize;
        let n = &mut out_nrm[i];
        let len_sq = n[0] * n[0] + n[1] * n[1] + n[2] * n[2];
        if len_sq > 1e-8 {
            let inv = len_sq.sqrt().recip();
            n[0] *= inv;
            n[1] *= inv;
            n[2] *= inv;
        } else {
            *n = base_nrm[i];
        }
    }
}

/// Convenience wrapper for unit tests & probes.
#[cfg(feature = "probes")]
fn apply_channel_deltas_to_mesh(
    base_pos: &[[f32; 3]],
    base_nrm: &[[f32; 3]],
    out_pos: &mut [[f32; 3]],
    out_nrm: &mut [[f32; 3]],
    bank: &MpfbMorphBank,
    mesh_idx: usize,
    weights: &[(usize, f32)],
) {
    let mut marks = Vec::new();
    let mut stamp = 0u32;
    let mut touched = Vec::new();
    apply_channel_deltas_to_mesh_fast(
        base_pos,
        base_nrm,
        out_pos,
        out_nrm,
        &mut marks,
        &mut stamp,
        &mut touched,
        bank,
        mesh_idx,
        weights,
    );
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MorphMeshRole {
    BodyClothed,
    BodyBare,
    Underwear,
    Head,
    /// Clothes. Nothing that belongs to skin ever touches them.
    Garment,
    Other,
}

impl MorphMeshRole {
    fn from_spec(spec: &MorphMeshSpec) -> Self {
        if spec.is_head {
            Self::Head
        } else {
            Self::from_name(&spec.node_name)
        }
    }

    /// The role of a mesh of the body, by the name of its node.
    fn from_name(name: &str) -> Self {
        let low = name.to_ascii_lowercase();
        if low.starts_with(character_gen::wardrobe::GARMENT) {
            Self::Garment
        } else if low.contains("underwear") || low.contains("undw") {
            Self::Underwear
        } else if low.contains("bare") {
            Self::BodyBare
        } else if low.contains("clothed") {
            Self::BodyClothed
        } else {
            Self::Other
        }
    }

    fn is_skin_surface(self) -> bool {
        matches!(
            self,
            Self::BodyClothed | Self::BodyBare | Self::Head | Self::Other
        )
    }
}

/// Position-welded triangle topology for exact, nonlinear smooth normal updates
/// when stacking multiple morph sliders simultaneously.
///
/// Linearly summing per-channel `dN` vectors breaks down on S^2 when 5+ torso
/// sliders stack (`muscle` + `weight` + `pectorals` + `torso_vshape` + `stomach_tone`),
/// which can over-rotate steep surfaces (such as the lower-pectoral overhang) past
/// the horizon (`Nz < 0`) and crush lighting to black. Recomputing welded geometric
/// normals from the actual morphed vertex positions and applying the minimal-angle
/// rotation `Quat::from_rotation_arc(base_geom_n, morphed_geom_n)` to `base_nrm`:
///   - is bit-for-bit exact (`out_nrm == base_nrm`) at neutral;
///   - welds UV-seam duplicate vertices so UV cuts never split shading;
///   - preserves pre-cut `.mpfbm` `dN` on open mesh boundary rings (neck seam,
///     underwear cut, bone-palette split) for 0.000 deg cross-mesh continuity;
///   - runs in ~0.08 ms with zero per-drag heap allocations.
struct MorphNormalMesh {
    tris: Vec<[u32; 3]>,
    weld_of: Vec<u32>,
    is_boundary_weld: Vec<bool>,
    base_geom_nrm: Vec<Vec3>,
    accum_nrm: Vec<Vec3>,
    weld_rot: Vec<Quat>,
}

impl MorphNormalMesh {
    fn from_mesh(mesh: &Mesh, base_pos: &[[f32; 3]]) -> Option<Self> {
        let indices = mesh.indices()?;
        let n_verts = base_pos.len();
        if n_verts == 0 {
            return None;
        }
        let mut tris: Vec<[u32; 3]> = match indices {
            Indices::U16(v) => v
                .chunks_exact(3)
                .filter_map(|c| {
                    let (a, b, d) = (u32::from(c[0]), u32::from(c[1]), u32::from(c[2]));
                    ((a as usize) < n_verts && (b as usize) < n_verts && (d as usize) < n_verts)
                        .then_some([a, b, d])
                })
                .collect(),
            Indices::U32(v) => v
                .chunks_exact(3)
                .filter_map(|c| {
                    let (a, b, d) = (c[0], c[1], c[2]);
                    ((a as usize) < n_verts && (b as usize) < n_verts && (d as usize) < n_verts)
                        .then_some([a, b, d])
                })
                .collect(),
        };
        if tris.is_empty() {
            return None;
        }

        // Weld coincident vertices (0.1 mm grid) so UV-seam splits share one smooth normal.
        let mut weld_map: HashMap<(i32, i32, i32), u32> = HashMap::with_capacity(n_verts);
        let mut weld_of = Vec::with_capacity(n_verts);
        for p in base_pos {
            let key = (
                (p[0] * 10_000.0).round() as i32,
                (p[1] * 10_000.0).round() as i32,
                (p[2] * 10_000.0).round() as i32,
            );
            let next_id = weld_map.len() as u32;
            let wid = *weld_map.entry(key).or_insert(next_id);
            weld_of.push(wid);
        }
        let weld_count = weld_map.len();

        // Filter out zero-area welded triangles and count undirected welded edges.
        let mut edge_counts: HashMap<(u32, u32), u32> = HashMap::with_capacity(tris.len() * 2);
        tris.retain(|t| {
            let wa = weld_of[t[0] as usize];
            let wb = weld_of[t[1] as usize];
            let wc = weld_of[t[2] as usize];
            if wa == wb || wb == wc || wc == wa {
                return false;
            }
            for (u, v) in [(wa, wb), (wb, wc), (wc, wa)] {
                let e = if u < v { (u, v) } else { (v, u) };
                *edge_counts.entry(e).or_insert(0) += 1;
            }
            true
        });

        let mut is_boundary_weld = vec![false; weld_count];
        for ((u, v), count) in edge_counts {
            if count == 1 {
                is_boundary_weld[u as usize] = true;
                is_boundary_weld[v as usize] = true;
            }
        }

        let mut base_geom_nrm = vec![Vec3::ZERO; weld_count];
        for t in &tris {
            let p0 = Vec3::from_array(base_pos[t[0] as usize]);
            let p1 = Vec3::from_array(base_pos[t[1] as usize]);
            let p2 = Vec3::from_array(base_pos[t[2] as usize]);
            let fnrm = (p1 - p0).cross(p2 - p0);
            base_geom_nrm[weld_of[t[0] as usize] as usize] += fnrm;
            base_geom_nrm[weld_of[t[1] as usize] as usize] += fnrm;
            base_geom_nrm[weld_of[t[2] as usize] as usize] += fnrm;
        }
        for n in &mut base_geom_nrm {
            *n = n.try_normalize().unwrap_or(Vec3::ZERO);
        }

        Some(Self {
            tris,
            weld_of,
            is_boundary_weld,
            base_geom_nrm,
            accum_nrm: vec![Vec3::ZERO; weld_count],
            weld_rot: vec![Quat::IDENTITY; weld_count],
        })
    }

    fn recompute_into(
        &mut self,
        base_nrm: &[[f32; 3]],
        morphed_pos: &[[f32; 3]],
        out_nrm: &mut [[f32; 3]],
    ) {
        self.accum_nrm.fill(Vec3::ZERO);
        for t in &self.tris {
            let p0 = Vec3::from_array(morphed_pos[t[0] as usize]);
            let p1 = Vec3::from_array(morphed_pos[t[1] as usize]);
            let p2 = Vec3::from_array(morphed_pos[t[2] as usize]);
            let fnrm = (p1 - p0).cross(p2 - p0);
            self.accum_nrm[self.weld_of[t[0] as usize] as usize] += fnrm;
            self.accum_nrm[self.weld_of[t[1] as usize] as usize] += fnrm;
            self.accum_nrm[self.weld_of[t[2] as usize] as usize] += fnrm;
        }
        for w in 0..self.accum_nrm.len() {
            if self.is_boundary_weld[w] {
                continue;
            }
            let bn = self.base_geom_nrm[w];
            if bn.length_squared() > 0.5
                && let Some(mn) = self.accum_nrm[w].try_normalize()
            {
                self.weld_rot[w] = Quat::from_rotation_arc(bn, mn);
            } else {
                self.weld_rot[w] = Quat::IDENTITY;
            }
        }
        for i in 0..out_nrm.len() {
            let w = self.weld_of[i] as usize;
            if !self.is_boundary_weld[w] {
                let rotated = self.weld_rot[w] * Vec3::from_array(base_nrm[i]);
                if let Some(unit) = rotated.try_normalize() {
                    out_nrm[i] = unit.to_array();
                }
            }
        }
    }
}

struct BoundMorphMesh {
    role: MorphMeshRole,
    handle: Handle<Mesh>,
    base_pos: Vec<[f32; 3]>,
    base_nrm: Vec<[f32; 3]>,
    morphed_pos: Vec<[f32; 3]>,
    morphed_nrm: Vec<[f32; 3]>,
    scratch_pos: Vec<[f32; 3]>,
    scratch_nrm: Vec<[f32; 3]>,
    normal_mesh: Option<MorphNormalMesh>,
    phys_mesh_idx: Option<usize>,
    dirty_marks: Vec<u32>,
    dirty_stamp: u32,
    touched_verts: Vec<u32>,
}

/// Cached live skinning bone handles + inverse-bind matrices for Stage C soft-body physics
/// (`torsoupr_g` drives breasts, `pelvis_g` drives glutes).
#[derive(Clone, Default)]
struct SoftBodyBoneCache {
    body_root: Option<Entity>,
    chest_joint: Option<(Entity, Mat4)>,
    pelvis_joint: Option<(Entity, Mat4)>,
}

/// Cached live morph bank, pre-decoded swatches, and bound Bevy mesh/material handles
/// for zero-delay (< 0.5 ms) dragging, swatch swaps, underwear toggle, and skin shader tuning.
#[derive(Default)]
pub(crate) struct MpfbLiveCache {
    bank: Option<Arc<MpfbMorphBank>>,
    bank_path: Option<PathBuf>,
    bank_mtime: Option<std::time::SystemTime>,
    /// In-memory cache of parsed `.mpfbm` banks keyed by path so Male <-> Female switches cost 0.0 ms.
    bank_cache: HashMap<PathBuf, (std::time::SystemTime, Arc<MpfbMorphBank>)>,
    /// Stage C soft-body physics weight bank (`{prefix}.kjkphys`), RAM-cached across switches.
    phys_bank: Option<Arc<SoftBodyWeightBank>>,
    phys_path: Option<PathBuf>,
    phys_mtime: Option<std::time::SystemTime>,
    phys_cache: HashMap<PathBuf, (std::time::SystemTime, Arc<SoftBodyWeightBank>)>,
    missing_phys_prefix: Option<String>,
    pub(crate) phys_solver: SoftBodySolver,
    pub(crate) phys_reset_requested: bool,
    phys_applied_nonzero: bool,
    phys_bone_cache: SoftBodyBoneCache,
    pending_phys_impulse: Option<[f32; 3]>,
    phys_manual_freeze: bool,
    pending_phys_step_s: Option<f32>,
    pub(crate) last_phys_ms: Option<f32>,
    pub(crate) last_phys_disp_mm: [f32; 4],
    pub(crate) last_phys_disp_z_mm: [f32; 4],
    pub(crate) peak_phys_disp_mm: [f32; 4],
    /// In-memory cache of decoded & capped underwear swatch `TextureIr`s for < 0.15 ms GPU swaps.
    swatch_cache: HashMap<String, asset_odyssey::texture::TextureIr>,
    missing_bank_prefix: Option<String>,
    bound_body_root: Option<Entity>,
    bound_head_root: Option<Entity>,
    base_root_scale: Vec3,
    bound_meshes: Vec<Option<BoundMorphMesh>>,
    /// Unique cloned skin `OdysseyMaterial` handles for instant (< 0.05 ms) GPU skin shader sliders.
    skin_materials: Vec<Handle<OdysseyMaterial>>,
    /// Reusable scratch buffer for active morph weights (zero heap allocation per frame).
    weights_scratch: Vec<(usize, f32)>,
    /// True when a native MHR pack (with `mhr_body_clothed` + `mhr_body_bare` + `mhr_underwear`) is active.
    pub(crate) mhr_instant_mode: bool,
    pub(crate) live_morph_dirty: bool,
    pub(crate) underwear_vis_dirty: bool,
    pub(crate) skin_shader_dirty: bool,
    pub(crate) pending_swatch_color: Option<String>,
    pub(crate) last_morph_ms: Option<f32>,
}

impl MpfbLiveCache {
    fn clear_bindings(&mut self) {
        self.bound_body_root = None;
        self.bound_head_root = None;
        self.bound_meshes.clear();
        self.skin_materials.clear();
        self.phys_bone_cache = SoftBodyBoneCache::default();
        self.phys_reset_requested = true;
        self.phys_applied_nonzero = false;
        self.phys_manual_freeze = false;
        self.pending_phys_step_s = None;
        self.last_phys_disp_mm = [0.0; 4];
        self.last_phys_disp_z_mm = [0.0; 4];
        self.peak_phys_disp_mm = [0.0; 4];
    }

    pub(crate) fn has_bank_for(&self, prefix: &str) -> bool {
        self.bank
            .as_ref()
            .is_some_and(|b| b.prefix.eq_ignore_ascii_case(prefix))
    }

    pub(crate) fn has_phys_for(&self, prefix: &str) -> bool {
        self.phys_bank
            .as_ref()
            .is_some_and(|b| b.prefix.eq_ignore_ascii_case(prefix))
    }
}

/// Complete MakeHuman slider UI + live morph cache + worker bridge state owned by `CharacterState`.
pub(crate) struct MpfbSliderState {
    pub(crate) active_female: bool,
    pub(crate) female: MpfbCharacterRecipe,
    pub(crate) male: MpfbCharacterRecipe,
    pub(crate) tab: MpfbTab,
    pub(crate) auto_apply: bool,
    pub(crate) dirty_since: Option<Instant>,
    pub(crate) in_flight: bool,
    pub(crate) pending_build: Option<(serde_json::Value, PathBuf, bool)>,
    pub(crate) last_status: String,
    pub(crate) last_error: Option<String>,
    pub(crate) target_filter: String,
    pub(crate) target_weight: f32,
    pub(crate) catalog: MpfbCatalog,
    pub(crate) worker: MpfbWorkerHandle,
    pub(crate) live: MpfbLiveCache,
}

impl MpfbSliderState {
    pub(crate) fn new(appearance: Option<u32>, body: Option<&str>) -> Self {
        let active_female = if let Some(b) = body {
            let low = b.to_ascii_lowercase();
            if low.contains("bastila") {
                true
            } else if low.contains("carth") {
                false
            } else {
                appearance == Some(4)
            }
        } else {
            appearance == Some(4)
        };
        Self {
            active_female,
            female: MpfbCharacterRecipe::default_female(),
            male: MpfbCharacterRecipe::default_male(),
            tab: MpfbTab::Macro,
            auto_apply: true,
            dirty_since: None,
            in_flight: false,
            pending_build: None,
            last_status: "Idle".into(),
            last_error: None,
            target_filter: String::new(),
            target_weight: 0.5,
            catalog: MpfbCatalog::default(),
            worker: MpfbWorkerHandle::new(),
            live: MpfbLiveCache::default(),
        }
    }

    pub(crate) fn active_recipe(&self) -> &MpfbCharacterRecipe {
        if self.active_female {
            &self.female
        } else {
            &self.male
        }
    }

    pub(crate) fn active_recipe_mut(&mut self) -> &mut MpfbCharacterRecipe {
        if self.active_female {
            &mut self.female
        } else {
            &mut self.male
        }
    }

    pub(crate) fn sync_active_from_appearance(&mut self, row: u32) {
        if matches!(row, 4 | 122) {
            self.active_female = true;
            self.live.live_morph_dirty = true;
            self.live.underwear_vis_dirty = true;
            self.live.skin_shader_dirty = true;
            self.live.phys_reset_requested = true;
        } else if matches!(row, 6 | 167) {
            self.active_female = false;
            self.live.live_morph_dirty = true;
            self.live.underwear_vis_dirty = true;
            self.live.skin_shader_dirty = true;
            self.live.phys_reset_requested = true;
        }
    }

    /// Marks shape sliders dirty for **instant live GPU vertex morphing** (never
    /// launches Blender unless no `.mpfbm` bank exists on disk).
    pub(crate) fn mark_live_morph_dirty(&mut self) {
        self.live.live_morph_dirty = true;
        self.dirty_since = None;
    }

    /// Marks underwear visibility (`Athletic` <-> `None`) dirty for **instant < 0.05 ms toggle**
    /// in MHR mode (falling back to Blender only on legacy MPFB2 packs).
    pub(crate) fn mark_underwear_toggle_dirty(&mut self) {
        if self.live.mhr_instant_mode {
            self.live.underwear_vis_dirty = true;
            self.live.live_morph_dirty = true;
            self.live.phys_reset_requested = true;
            self.dirty_since = None;
        } else {
            self.mark_blender_dirty();
        }
    }

    /// Marks skin shader uniforms (`Warmth`, `SSS`, `Oil`, `Micro Pores`) dirty for
    /// **instant < 0.05 ms GPU material update** (falling back to Blender only on legacy MPFB2 packs).
    pub(crate) fn mark_skin_shader_dirty(&mut self) {
        if self.live.mhr_instant_mode {
            self.live.skin_shader_dirty = true;
            self.dirty_since = None;
        } else {
            self.mark_blender_dirty();
        }
    }

    /// Queues an **instant underwear diffuse swatch swap** (`< 0.2 ms` cached, zero Blender).
    pub(crate) fn mark_swatch_dirty(&mut self, color: String) {
        self.live.pending_swatch_color = Some(color);
        self.dirty_since = None;
    }

    /// Marks topology/asset changes dirty for the background warm Blender worker.
    pub(crate) fn mark_blender_dirty(&mut self) {
        if self.live.mhr_instant_mode {
            return;
        }
        if self.auto_apply {
            self.dirty_since = Some(Instant::now());
        }
    }

    pub(crate) fn target_mod_dir(&mut self, mounted_mods: &[PathBuf]) -> Option<PathBuf> {
        if let Some(m) = mounted_mods.first() {
            return Some(m.clone());
        }
        self.catalog.ensure_scanned();
        if let Some(ref wd) = self.catalog.work_dir {
            let mhr = wd.join("mod_mhr_character");
            if mhr.is_dir() {
                return Some(mhr);
            }
            return Some(wd.join("mod_mpfb_mannequin"));
        }
        None
    }

    pub(crate) fn queue_build(&mut self, mounted_mods: &[PathBuf], bake_lods: bool) {
        if self.live.mhr_instant_mode {
            self.live.live_morph_dirty = true;
            self.live.underwear_vis_dirty = true;
            self.live.skin_shader_dirty = true;
            self.last_error = None;
            self.last_status = "MHR live (0 ms, no bake needed)".into();
            return;
        }
        let Some(mod_dir) = self.target_mod_dir(mounted_mods) else {
            self.last_error = Some("MPFB work dir not found (set MPFB_WORK_DIR)".into());
            return;
        };
        let spec = self.active_recipe().to_worker_spec_json();
        self.dirty_since = None;
        self.pending_build = Some((spec, mod_dir, bake_lods));
        self.last_error = None;
        self.last_status = if bake_lods {
            "Queued LOD bake…".into()
        } else {
            "Queued preview update…".into()
        };
    }

    pub(crate) fn reset_active(&mut self) {
        let prev_underwear = self.active_recipe().appearance.underwear.clone();
        if self.active_female {
            self.female = MpfbCharacterRecipe::default_female();
        } else {
            self.male = MpfbCharacterRecipe::default_male();
        }
        self.live.phys_reset_requested = true;
        self.mark_live_morph_dirty();
        let next_color = self.active_recipe().appearance.underwear_color.clone();
        let next_underwear = self.active_recipe().appearance.underwear.clone();
        if self.live.mhr_instant_mode {
            self.live.underwear_vis_dirty = true;
            self.live.skin_shader_dirty = true;
            self.mark_swatch_dirty(next_color);
        } else if prev_underwear.eq_ignore_ascii_case(&next_underwear)
            && next_underwear.eq_ignore_ascii_case("athletic")
        {
            self.mark_swatch_dirty(next_color);
        } else {
            self.mark_blender_dirty();
        }
    }
}

fn find_mesh_entity_under(
    root: Entity,
    expected_verts: usize,
    already_used: &[Entity],
    children_q: &Query<&Children>,
    mesh_q: &Query<&mut Mesh3d>,
    meshes: &Assets<Mesh>,
) -> Option<Entity> {
    let mut stack = vec![root];
    while let Some(ent) = stack.pop() {
        if !already_used.contains(&ent)
            && let Ok(m3d) = mesh_q.get(ent)
            && let Some(m) = meshes.get(&m3d.0)
            && let Some(VertexAttributeValues::Float32x3(pos)) =
                m.attribute(Mesh::ATTRIBUTE_POSITION)
            && pos.len() == expected_verts
        {
            return Some(ent);
        }
        if let Ok(kids) = children_q.get(ent) {
            for kid in kids.iter() {
                stack.push(kid);
            }
        }
    }
    None
}

fn read_f32x3_attr(mesh: &Mesh, attr: bevy::mesh::MeshVertexAttribute) -> Option<Vec<[f32; 3]>> {
    match mesh.attribute(attr)? {
        VertexAttributeValues::Float32x3(v) => Some(v.clone()),
        _ => None,
    }
}

fn load_swatch_texture_ir(
    mod_dir: &Path,
    resolver: &vfs::resolver::Resolver,
    swatch_stem: &str,
) -> Result<asset_odyssey::texture::TextureIr, String> {
    let direct_path = mod_dir.join("override").join(format!("{swatch_stem}.tpc"));
    if direct_path.is_file() {
        let bytes = std::fs::read(&direct_path)
            .map_err(|e| format!("failed reading {}: {e}", direct_path.display()))?;
        let tex = fmt_odyssey::texture::Texture::parse_tpc(&bytes)
            .map_err(|e| format!("failed parsing {}: {e:?}", direct_path.display()))?;
        return asset_odyssey::texture::TextureIr::from_texture(&tex, None)
            .ok_or_else(|| format!("failed decoding {}", direct_path.display()));
    }
    if let Some(arc_ir) = kjk_game::viewer::texture_arc(resolver, swatch_stem) {
        return Ok((*arc_ir).clone());
    }
    Err(format!("swatch texture {swatch_stem}.tpc not found"))
}

/// Real-time (< 0.5 ms, 2000+ Hz) Bevy Update system that applies MHR/MakeHuman
/// macro, ancestry, chest-fit, and curated bipolar face/body slider deltas directly
/// into live `Assets<Mesh>` vertex buffers, toggles underwear visibility in-place,
/// swaps cached underwear swatch TPCs, and updates live skin shader uniforms —
/// **ZERO Blender worker calls and ZERO hot-reload pauses.**
#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_live_mpfb_morph(
    state: Res<EditorState>,
    mut cs: ResMut<CharacterState>,
    mut scenes: Option<ResMut<ActiveScenes>>,
    scene_models: Query<(Entity, &SceneModel)>,
    children_q: Query<&Children>,
    mut mesh_q: Query<&mut Mesh3d>,
    mut vis_q: Query<&mut Visibility>,
    mut mat_q: Query<&mut MeshMaterial3d<OdysseyMaterial>>,
    mut root_transforms: Query<&mut Transform>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<OdysseyMaterial>>,
    mut images: ResMut<Assets<Image>>,
) {
    let Some(scene_ref) = scenes.as_deref_mut().and_then(ActiveScenes::primary_mut) else {
        return;
    };
    // A character with a version 2 bank belongs to the character creator.
    if cs.creator.is_active() {
        return;
    }
    let (Some(body_idx), Some(head_idx)) = (cs.body_model_idx, cs.head_model_idx) else {
        return;
    };
    let Some((body_root, body_sm)) = scene_models.iter().find(|(_, sm)| sm.index == body_idx)
    else {
        return;
    };
    let Some((head_root, head_sm)) = scene_models.iter().find(|(_, sm)| sm.index == head_idx)
    else {
        return;
    };

    let prefix = cs.mpfb.active_recipe().prefix.clone();
    let cs_ref = &mut *cs;
    let Some(mod_dir) = cs_ref.mpfb.target_mod_dir(&cs_ref.mounted_mods) else {
        return;
    };
    let has_mhr_manifest = mod_dir.join("mhr_manifest.json").is_file();

    // 1. Instant underwear swatch color swap (< 0.15 ms from RAM cache, zero Blender)
    if let Some(color) = cs.mpfb.live.pending_swatch_color.take() {
        let t0 = Instant::now();
        let base_stem = format!("{prefix}_undw");
        let swatch_stem = format!("{prefix}_undw_{color}");
        let cached_ir = if let Some(hit) = cs.mpfb.live.swatch_cache.get(&swatch_stem) {
            Ok(hit.clone())
        } else {
            load_swatch_texture_ir(&mod_dir, &state.setup.resolver, &swatch_stem).map(|ir| {
                let capped = kjk_game::scene::cap_scene_texture(ir, false);
                cs.mpfb
                    .live
                    .swatch_cache
                    .insert(swatch_stem.clone(), capped.clone());
                capped
            })
        };
        match cached_ir {
            Ok(capped) => {
                let key = scene_ref
                    .textures
                    .keys()
                    .find(|k| k.eq_ignore_ascii_case(&base_stem))
                    .cloned()
                    .unwrap_or_else(|| base_stem.clone());
                if scene_ref
                    .images
                    .replace_variants(&key, &capped, &mut images)
                {
                    scene_ref.textures.insert(key, capped);
                    let ms = t0.elapsed().as_secs_f32() * 1000.0;
                    eprintln!("[mpfb] swatch {prefix} -> {color} in {ms:.3} ms");
                    cs.mpfb.last_status = format!("Underwear -> {color} ({ms:.2} ms)");
                    cs.mpfb.last_error = None;
                } else if !cs.mpfb.live.mhr_instant_mode {
                    cs.mpfb.last_status = "Swatch missing on mesh; rebuilding…".to_string();
                    cs.mpfb.mark_blender_dirty();
                }
            }
            Err(why) => {
                if cs.mpfb.live.mhr_instant_mode {
                    cs.mpfb.last_error = Some(why);
                } else {
                    cs.mpfb.last_status = format!("Swatch {color} not pre-baked; rebuilding…");
                    cs.mpfb.last_error = None;
                    eprintln!("[mpfb] swatch fallback ({swatch_stem}): {why}");
                    cs.mpfb.mark_blender_dirty();
                }
            }
        }
    }

    // 2. Load / hot-reload compact `.mpfbm` binary morph bank (RAM-cached across Male <-> Female!)
    let bank_path = mod_dir.join("mpfb_morphs").join(format!("{prefix}.mpfbm"));
    let meta_mtime = std::fs::metadata(&bank_path)
        .and_then(|m| m.modified())
        .ok();
    let needs_load = meta_mtime.is_some()
        && (cs.mpfb.live.bank_path.as_deref() != Some(bank_path.as_path())
            || cs.mpfb.live.bank_mtime != meta_mtime
            || !cs.mpfb.live.has_bank_for(&prefix));

    if needs_load {
        let t0 = Instant::now();
        let mtime = meta_mtime.unwrap();
        let loaded = if let Some((cached_mtime, cached_bank)) =
            cs.mpfb.live.bank_cache.get(&bank_path)
            && *cached_mtime == mtime
        {
            Ok((Arc::clone(cached_bank), true))
        } else {
            std::fs::read(&bank_path)
                .map_err(|e| format!("failed reading {}: {e}", bank_path.display()))
                .and_then(|bytes| MpfbMorphBank::from_bytes(&bytes))
                .map(|bank| {
                    let arc = Arc::new(bank);
                    cs.mpfb
                        .live
                        .bank_cache
                        .insert(bank_path.clone(), (mtime, Arc::clone(&arc)));
                    (arc, false)
                })
        };
        match loaded {
            Ok((bank, from_cache)) => {
                let load_ms = t0.elapsed().as_secs_f32() * 1000.0;
                eprintln!(
                    "[mpfb] {} morph bank {} ({} meshes, {} channels) in {:.2} ms",
                    if from_cache { "cached" } else { "loaded" },
                    bank_path.display(),
                    bank.meshes.len(),
                    bank.channel_list.len(),
                    load_ms
                );
                cs.mpfb.live.bank = Some(bank);
                cs.mpfb.live.bank_path = Some(bank_path.clone());
                cs.mpfb.live.bank_mtime = Some(mtime);
                cs.mpfb.live.missing_bank_prefix = None;
                cs.mpfb.live.clear_bindings();
                cs.mpfb.live.live_morph_dirty = true;
                cs.mpfb.live.underwear_vis_dirty = true;
                cs.mpfb.live.skin_shader_dirty = true;
            }
            Err(why) => {
                cs.mpfb.last_error = Some(why);
                cs.mpfb.live.bank = None;
                cs.mpfb.live.bank_path = None;
                cs.mpfb.live.bank_mtime = None;
                cs.mpfb.live.clear_bindings();
            }
        }
    } else if meta_mtime.is_none() {
        if cs.mpfb.live.missing_bank_prefix.as_deref() != Some(prefix.as_str()) {
            cs.mpfb.live.missing_bank_prefix = Some(prefix.clone());
            cs.mpfb.live.bank = None;
            cs.mpfb.live.bank_path = None;
            cs.mpfb.live.bank_mtime = None;
            cs.mpfb.live.clear_bindings();
        }
        if cs.mpfb.live.live_morph_dirty {
            cs.mpfb.live.live_morph_dirty = false;
            cs.mpfb.mark_blender_dirty();
        }
        return;
    }

    if !cs.mpfb.live.has_bank_for(&prefix) {
        return;
    }

    // 2b. Load / RAM-cache Stage C soft-body weight sidecar (`{prefix}.kjkphys`, optional)
    let phys_path = mod_dir
        .join("mpfb_morphs")
        .join(format!("{prefix}.kjkphys"));
    let phys_mtime = std::fs::metadata(&phys_path)
        .and_then(|m| m.modified())
        .ok();
    let needs_phys_load = phys_mtime.is_some()
        && (cs.mpfb.live.phys_path.as_deref() != Some(phys_path.as_path())
            || cs.mpfb.live.phys_mtime != phys_mtime
            || !cs.mpfb.live.has_phys_for(&prefix));
    if needs_phys_load {
        let mtime = phys_mtime.unwrap();
        let loaded = if let Some((cached_mtime, cached_bank)) =
            cs.mpfb.live.phys_cache.get(&phys_path)
            && *cached_mtime == mtime
        {
            Ok((Arc::clone(cached_bank), true))
        } else {
            std::fs::read(&phys_path)
                .map_err(|e| format!("failed reading {}: {e}", phys_path.display()))
                .and_then(|bytes| SoftBodyWeightBank::from_bytes(&bytes))
                .map(|bank| {
                    let arc = Arc::new(bank);
                    cs.mpfb
                        .live
                        .phys_cache
                        .insert(phys_path.clone(), (mtime, Arc::clone(&arc)));
                    (arc, false)
                })
        };
        match loaded {
            Ok((pbank, from_cache)) => {
                eprintln!(
                    "[mpfb] {} soft-body weights {} ({} meshes)",
                    if from_cache { "cached" } else { "loaded" },
                    phys_path.display(),
                    pbank.meshes.len()
                );
                cs.mpfb.live.phys_bank = Some(pbank);
                cs.mpfb.live.phys_path = Some(phys_path);
                cs.mpfb.live.phys_mtime = Some(mtime);
                cs.mpfb.live.missing_phys_prefix = None;
                cs.mpfb.live.phys_reset_requested = true;
                // Re-bind phys_mesh_idx on any existing bound meshes
                let live = &mut cs.mpfb.live;
                if let (Some(bank), Some(pbank)) = (live.bank.as_ref(), live.phys_bank.as_ref()) {
                    for (mi, slot) in live.bound_meshes.iter_mut().enumerate() {
                        if let (Some(bm), Some(spec)) = (slot.as_mut(), bank.meshes.get(mi)) {
                            bm.phys_mesh_idx = pbank.meshes.iter().position(|pm| {
                                pm.is_head == spec.is_head
                                    && pm.vert_count == spec.vert_count
                                    && pm.node_name.eq_ignore_ascii_case(&spec.node_name)
                            });
                        }
                    }
                }
            }
            Err(why) => {
                eprintln!("[mpfb] soft-body weights warning: {why}");
                cs.mpfb.live.phys_bank = None;
                cs.mpfb.live.phys_path = None;
                cs.mpfb.live.phys_mtime = None;
            }
        }
    } else if phys_mtime.is_none()
        && cs.mpfb.live.missing_phys_prefix.as_deref() != Some(prefix.as_str())
    {
        cs.mpfb.live.missing_phys_prefix = Some(prefix.clone());
        cs.mpfb.live.phys_bank = None;
        cs.mpfb.live.phys_path = None;
        cs.mpfb.live.phys_mtime = None;
    }

    // 3. Bind live Bevy `Mesh3d` & unique skin `OdysseyMaterial` handles once per spawn
    let handles_alive = cs.mpfb.live.bound_meshes.iter().all(|slot| match slot {
        Some(bm) => meshes.contains(&bm.handle),
        None => true,
    });
    if cs.mpfb.live.bound_body_root != Some(body_root)
        || cs.mpfb.live.bound_head_root != Some(head_root)
        || !handles_alive
    {
        let mut new_bindings = Vec::new();
        let mut new_skin_mats = Vec::new();
        let mut used_entities: Vec<Entity> = Vec::new();
        let mut bound_count = 0usize;
        let mut has_clothed = false;
        let mut has_bare = false;
        if let Some(ref bank) = cs.mpfb.live.bank {
            new_bindings.reserve(bank.meshes.len());
            for spec in &bank.meshes {
                let role = MorphMeshRole::from_spec(spec);
                let (model_idx, sm) = if spec.is_head {
                    (head_idx, head_sm)
                } else {
                    (body_idx, body_sm)
                };
                let search_root = scene_ref
                    .models
                    .get(model_idx)
                    .and_then(|placed| {
                        placed
                            .ir
                            .nodes
                            .iter()
                            .position(|n| n.name.eq_ignore_ascii_case(&spec.node_name))
                    })
                    .and_then(|ni| sm.nodes.get(ni).copied())
                    .unwrap_or(if spec.is_head { head_root } else { body_root });
                let ent = find_mesh_entity_under(
                    search_root,
                    spec.vert_count as usize,
                    &used_entities,
                    &children_q,
                    &mesh_q,
                    &meshes,
                );
                if let Some(ent) = ent
                    && let Ok(mut m3d) = mesh_q.get_mut(ent)
                    && let Some(existing) = meshes.get(&m3d.0)
                    && let Some(base_pos) = read_f32x3_attr(existing, Mesh::ATTRIBUTE_POSITION)
                {
                    let base_nrm = read_f32x3_attr(existing, Mesh::ATTRIBUTE_NORMAL)
                        .unwrap_or_else(|| vec![[0.0, 0.0, 1.0]; base_pos.len()]);
                    let normal_mesh = MorphNormalMesh::from_mesh(existing, &base_pos);
                    let morphed_pos = base_pos.clone();
                    let morphed_nrm = base_nrm.clone();
                    let scratch_pos = base_pos.clone();
                    let scratch_nrm = base_nrm.clone();
                    let phys_mesh_idx = cs.mpfb.live.phys_bank.as_ref().and_then(|pb| {
                        pb.meshes.iter().position(|pm| {
                            pm.is_head == spec.is_head
                                && pm.vert_count == spec.vert_count
                                && pm.node_name.eq_ignore_ascii_case(&spec.node_name)
                        })
                    });
                    let cloned_mesh = existing.clone();
                    let fresh_handle = meshes.add(cloned_mesh);
                    m3d.0 = fresh_handle.clone();
                    if role.is_skin_surface()
                        && let Ok(mut mm) = mat_q.get_mut(ent)
                        && let Some(mat) = materials.get(&mm.0).cloned()
                    {
                        let unique_mat = materials.add(mat);
                        mm.0 = unique_mat.clone();
                        new_skin_mats.push(unique_mat);
                    }
                    if role == MorphMeshRole::BodyClothed {
                        has_clothed = true;
                    } else if role == MorphMeshRole::BodyBare {
                        has_bare = true;
                    }
                    used_entities.push(ent);
                    bound_count += 1;
                    new_bindings.push(Some(BoundMorphMesh {
                        role,
                        handle: fresh_handle,
                        base_pos,
                        base_nrm,
                        morphed_pos,
                        morphed_nrm,
                        scratch_pos,
                        scratch_nrm,
                        normal_mesh,
                        phys_mesh_idx,
                        dirty_marks: Vec::new(),
                        dirty_stamp: 0,
                        touched_verts: Vec::with_capacity(2048),
                    }));
                } else {
                    new_bindings.push(None);
                }
            }
            eprintln!(
                "[mpfb] bound {bound_count}/{} live morph meshes for {prefix} (mhr_instant={})",
                bank.meshes.len(),
                has_mhr_manifest || (has_clothed && has_bare)
            );
        }
        cs.mpfb.live.mhr_instant_mode = has_mhr_manifest || (has_clothed && has_bare);
        cs.mpfb.live.bound_meshes = new_bindings;
        cs.mpfb.live.skin_materials = new_skin_mats;
        cs.mpfb.live.bound_body_root = Some(body_root);
        cs.mpfb.live.bound_head_root = Some(head_root);
        cs.mpfb.live.phys_bone_cache = scene_ref
            .models
            .get(body_idx)
            .map(|placed| build_soft_body_bone_cache(body_root, &placed.ir, body_sm))
            .unwrap_or(SoftBodyBoneCache {
                body_root: Some(body_root),
                chest_joint: None,
                pelvis_joint: None,
            });
        cs.mpfb.live.phys_reset_requested = true;
        cs.mpfb.live.base_root_scale = root_transforms
            .get(body_root)
            .map(|tf| tf.scale)
            .unwrap_or(Vec3::ONE);
        cs.mpfb.live.live_morph_dirty = true;
        cs.mpfb.live.underwear_vis_dirty = true;
        cs.mpfb.live.skin_shader_dirty = true;
        // Re-apply active swatch if non-charcoal when switching characters
        let cur_color = cs.mpfb.active_recipe().appearance.underwear_color.clone();
        if !cur_color.eq_ignore_ascii_case("charcoal") {
            cs.mpfb.live.pending_swatch_color = Some(cur_color);
        }
    }

    // 4. Instant < 0.05 ms Underwear Visibility Toggle (`mhr_body_clothed` + `mhr_underwear` vs `mhr_body_bare`)
    let underwear_on = !cs
        .mpfb
        .active_recipe()
        .appearance
        .underwear
        .eq_ignore_ascii_case("none");
    if cs.mpfb.live.underwear_vis_dirty {
        let t0 = Instant::now();
        // The rule goes by the names of the meshes, so the smaller models for
        // a distance follow it too. The bank does not fit their points, and
        // they have no entry in `bound_meshes`.
        let parts: Vec<(MorphMeshRole, usize)> = (scene_ref.models.get(body_idx))
            .map(|placed| {
                (placed.ir.meshes.iter())
                    .map(|mesh| {
                        (
                            MorphMeshRole::from_name(&placed.ir.nodes[mesh.node].name),
                            mesh.node,
                        )
                    })
                    .collect()
            })
            .unwrap_or_else(Vec::new);
        let has = |wanted| parts.iter().any(|(role, _)| *role == wanted);
        let two_bodies = has(MorphMeshRole::BodyClothed) && has(MorphMeshRole::BodyBare);
        for (role, node) in parts {
            let shown = match role {
                MorphMeshRole::BodyClothed | MorphMeshRole::Underwear => underwear_on,
                MorphMeshRole::BodyBare => !underwear_on,
                _ => continue,
            };
            let Some(children) =
                (body_sm.nodes.get(node)).and_then(|node| children_q.get(*node).ok())
            else {
                continue;
            };
            let target = if shown || !two_bodies {
                Visibility::Inherited
            } else {
                Visibility::Hidden
            };
            for child in children.iter().filter(|child| mesh_q.contains(*child)) {
                if let Ok(mut vis) = vis_q.get_mut(child) {
                    vis.set_if_neq(target);
                }
            }
        }
        cs.mpfb.live.underwear_vis_dirty = false;
        let ms = t0.elapsed().as_secs_f32() * 1000.0;
        eprintln!(
            "[mpfb] instant underwear {} ({prefix}) in {ms:.3} ms",
            if underwear_on { "athletic" } else { "none" }
        );
    }

    // 5. Instant < 0.05 ms Live Skin Shader & Dynamic Torso Definition Uniform Update
    //    (`Warmth`, `SSS`, `Oil`, `Micro Pores` + live slider-driven `k_D` / `k_F` torso masks!)
    if (cs.mpfb.live.skin_shader_dirty || cs.mpfb.live.live_morph_dirty)
        && cs.mpfb.live.mhr_instant_mode
    {
        let rec = cs.mpfb.active_recipe();
        let app = &rec.appearance;
        let w = app.skin_warmth.clamp(-1.0, 1.0);
        let tint = Vec4::new(
            (1.0 + 0.085 * w).clamp(0.82, 1.18),
            (1.0 + 0.012 * w).clamp(0.90, 1.10),
            (1.0 - 0.095 * w).clamp(0.78, 1.22),
            1.0,
        );
        let sss = app.skin_sss.clamp(0.0, 1.0);
        let oil = app.skin_oil_strength.clamp(0.0, 1.5);
        let micro = (app.skin_micro_strength.clamp(0.0, 1.0) * 0.45).clamp(0.0, 0.45);

        // Live Phase 2a torso definition (`k_D` for abs/obliques/serratus/costal/linea alba)
        // and fold (`k_F` for lower-pec border) modulation:
        //   - Soft/heavy builds (`weight` high or `muscle` low) drop `k_D -> 0.0` so abs/obliques
        //     vanish into smooth natural tissue while nipples & navel stay crisp (`mask_D == 0`).
        //   - Athletic/ripped builds sharpen `k_D -> 1.25` and `k_F -> 1.30` in lockstep with morphs.
        //   - Extreme cross-gender morphing smoothly fades native-sex lower-pec fold (`k_F -> 0.0`).
        let muscle = rec.macro_vals.muscle;
        let weight = rec.macro_vals.weight;
        let gender = rec.macro_vals.gender;
        let cupsize = rec.macro_vals.cupsize;
        let pectorals = rec.bipolar_targets.get("pectorals").copied().unwrap_or(0.0);
        let stomach_tone = rec
            .bipolar_targets
            .get("stomach_tone")
            .copied()
            .unwrap_or(0.0);
        let k_d = (0.35 + 0.72 * muscle - 1.15 * ((weight - 0.44).max(0.0) * 2.0)
            + 0.45 * stomach_tone)
            .clamp(0.0, 1.25);
        let native_t = if rec.is_female {
            ((1.0 - gender - 0.25) / 0.55).clamp(0.0, 1.0)
        } else {
            ((gender - 0.25) / 0.55).clamp(0.0, 1.0)
        };
        let native_w = native_t * native_t * (3.0 - 2.0 * native_t);
        let firmness = rec.macro_vals.firmness;
        let k_f = if rec.is_female {
            let chest_fit_scale = match rec.appearance.chest_fit.as_str() {
                "compressed" => 0.15,
                "supported" => 0.35,
                _ => 1.0,
            };
            let cup_scale = (0.35 + 0.85 * cupsize).clamp(0.25, 1.20);
            let firm_scale = (1.18 - 0.36 * firmness).clamp(0.75, 1.18);
            (0.78 * cup_scale * firm_scale).clamp(0.20, 1.15) * native_w * chest_fit_scale
        } else {
            (0.72 + 0.24 * pectorals + 0.18 * muscle - 0.45 * ((weight - 0.48).max(0.0) * 2.0))
                .clamp(0.28, 1.08)
                * native_w
        };

        let update_skin_look = cs.mpfb.live.skin_shader_dirty;
        for handle in &cs.mpfb.live.skin_materials {
            if let Some(mut mat) = materials.get_mut(handle) {
                if update_skin_look {
                    mat.params.tint = tint;
                }
                if let Some(ref mut maps) = mat.maps {
                    if update_skin_look {
                        maps.params.glow.z = sss;
                        maps.params.skin.w = oil;
                        maps.params.skin.y = micro;
                    }
                    if maps.params.paint.w > 0.5 {
                        maps.params.paint.y = k_d;
                        maps.params.paint.z = k_f;
                    }
                }
            }
        }
        cs.mpfb.live.skin_shader_dirty = false;
    }

    // 6. Ultra-fast sparse delta evaluation + in-place `Assets<Mesh>` mutation (< 0.35 ms)
    if !cs.mpfb.live.live_morph_dirty {
        return;
    }
    let t0 = Instant::now();
    let active_rec = cs.mpfb.active_recipe().clone();
    let Some(bank) = cs.mpfb.live.bank.as_ref().map(Arc::clone) else {
        return;
    };
    let mut weights = std::mem::take(&mut cs.mpfb.live.weights_scratch);
    bank.compute_channel_weights_into(&active_rec, &mut weights);
    let mhr_mode = cs.mpfb.live.mhr_instant_mode;
    let mut updated_meshes = 0usize;
    for (mi, slot) in cs.mpfb.live.bound_meshes.iter_mut().enumerate() {
        let Some(bm) = slot.as_mut() else {
            continue;
        };
        // Skip hidden body variant during live dragging (saves ~35% CPU work per drag frame!)
        if mhr_mode {
            let visible = match bm.role {
                MorphMeshRole::BodyClothed | MorphMeshRole::Underwear => underwear_on,
                MorphMeshRole::BodyBare => !underwear_on,
                _ => true,
            };
            if !visible {
                continue;
            }
        }
        apply_channel_deltas_to_mesh_fast(
            &bm.base_pos,
            &bm.base_nrm,
            &mut bm.scratch_pos,
            &mut bm.scratch_nrm,
            &mut bm.dirty_marks,
            &mut bm.dirty_stamp,
            &mut bm.touched_verts,
            &bank,
            mi,
            &weights,
        );
        if !weights.is_empty()
            && let Some(ref mut nm) = bm.normal_mesh
        {
            nm.recompute_into(&bm.base_nrm, &bm.scratch_pos, &mut bm.scratch_nrm);
        }
        bm.morphed_pos.copy_from_slice(&bm.scratch_pos);
        bm.morphed_nrm.copy_from_slice(&bm.scratch_nrm);
        if let Some(mut mesh) = meshes.get_mut(&bm.handle) {
            if let Some(VertexAttributeValues::Float32x3(pos)) =
                mesh.attribute_mut(Mesh::ATTRIBUTE_POSITION)
                && pos.len() == bm.scratch_pos.len()
            {
                pos.copy_from_slice(&bm.scratch_pos);
            }
            if let Some(VertexAttributeValues::Float32x3(nrm)) =
                mesh.attribute_mut(Mesh::ATTRIBUTE_NORMAL)
                && nrm.len() == bm.scratch_nrm.len()
            {
                nrm.copy_from_slice(&bm.scratch_nrm);
            }
            updated_meshes += 1;
        }
    }
    let active_ch_count = weights.len();
    cs.mpfb.live.weights_scratch = weights;
    cs.mpfb.live.live_morph_dirty = false;
    if let Ok(mut body_tf) = root_transforms.get_mut(body_root) {
        let h_scale = height_scale_factor(active_rec.macro_vals.height, bank.baked_macro[5]);
        body_tf.scale = cs.mpfb.live.base_root_scale * h_scale;
    }
    let ms = t0.elapsed().as_secs_f32() * 1000.0;
    cs.mpfb.live.last_morph_ms = Some(ms);
    if active_ch_count > 0 {
        cs.mpfb.last_status = format!("Live • {ms:.2} ms");
        eprintln!(
            "[mpfb] live morph {prefix}: {active_ch_count} active channels, {updated_meshes} meshes in {ms:.2} ms"
        );
    } else {
        cs.mpfb.last_status = format!("Live • {ms:.2} ms (neutral)");
    }
}

fn find_skin_joint(
    ir: &asset_odyssey::model::ModelIr,
    sm: &SceneModel,
    preferred_names: &[&str],
) -> Option<(Entity, Mat4)> {
    for &wanted in preferred_names {
        for mesh in &ir.meshes {
            let Some(ref skin) = mesh.skin else {
                continue;
            };
            for (&joint_idx, inv_bind) in skin.joints.iter().zip(&skin.inverse_binds) {
                if let Some(node) = ir.nodes.get(joint_idx)
                    && node.name.eq_ignore_ascii_case(wanted)
                    && let Some(&ent) = sm.nodes.get(joint_idx)
                {
                    return Some((ent, kjk_game::scene::to_mat4(inv_bind)));
                }
            }
        }
    }
    None
}

fn build_soft_body_bone_cache(
    body_root: Entity,
    ir: &asset_odyssey::model::ModelIr,
    sm: &SceneModel,
) -> SoftBodyBoneCache {
    let chest_joint = find_skin_joint(
        ir,
        sm,
        &["torsoupr_g", "torso_g", "cutscene_torso", "ribcage"],
    );
    let pelvis_joint = find_skin_joint(ir, sm, &["pelvis_g", "torso_g", "rootdummy"]);
    SoftBodyBoneCache {
        body_root: Some(body_root),
        chest_joint,
        pelvis_joint,
    }
}

fn sample_region_from_skin_mat(m_skin: Mat4, pivot_kotor: [f32; 3]) -> RegionBoneSample {
    let attach = m_skin.transform_point3(Vec3::from_array(pivot_kotor));
    // Orthonormalize upper 3x3 columns (KOTOR local -> Bevy world), then transpose rows (Bevy world -> KOTOR local)
    let x_col = m_skin.x_axis.truncate().try_normalize().unwrap_or(Vec3::X);
    let y_raw = m_skin.y_axis.truncate();
    let y_col = (y_raw - x_col * y_raw.dot(x_col))
        .try_normalize()
        .unwrap_or(Vec3::Z);
    let z_col = x_col.cross(y_col).try_normalize().unwrap_or(Vec3::Y);
    RegionBoneSample {
        attach_world: attach.to_array(),
        world_to_local_rows: [x_col.to_array(), y_col.to_array(), z_col.to_array()],
    }
}

/// Advances the solver by one frame, or by the time that a command asked for, and notes how far
/// each region is from its place at rest.
fn step_soft_body(
    live: &mut MpfbLiveCache,
    dt: f32,
    chest_mat: Mat4,
    pelvis_mat: Mat4,
    params: &SoftBodyBodyParams,
) {
    if live.phys_reset_requested {
        live.phys_solver.reset();
        live.last_phys_disp_z_mm = [0.0; 4];
        live.peak_phys_disp_mm = [0.0; 4];
        live.phys_reset_requested = false;
    }
    let samples = [
        sample_region_from_skin_mat(chest_mat, REGION_PIVOTS_KOTOR[0]),
        sample_region_from_skin_mat(chest_mat, REGION_PIVOTS_KOTOR[1]),
        sample_region_from_skin_mat(pelvis_mat, REGION_PIVOTS_KOTOR[2]),
        sample_region_from_skin_mat(pelvis_mat, REGION_PIVOTS_KOTOR[3]),
    ];
    if let Some(dv) = live.pending_phys_impulse.take() {
        live.phys_solver.apply_impulse(dv, params);
    }
    if let Some(step_s) = live.pending_phys_step_s.take() {
        let mut rem = step_s.clamp(0.0, 3.0);
        const SUB_DT: f32 = 1.0 / 60.0;
        while rem > 1e-5 {
            let h = rem.min(SUB_DT);
            live.phys_solver
                .step(h, &samples, [0.0, -9.81, 0.0], params);
            rem -= h;
        }
    } else if !live.phys_manual_freeze {
        live.phys_solver
            .step(dt, &samples, [0.0, -9.81, 0.0], params);
    }
    let disp_mm = live.phys_solver.displacements_mm();
    live.last_phys_disp_mm = disp_mm;
    live.last_phys_disp_z_mm = live.phys_solver.displacements().map(|d| d[2] * 1000.0);
    for (peak, now) in live.peak_phys_disp_mm.iter_mut().zip(disp_mm) {
        *peak = peak.max(now);
    }
}

/// The same movement for a character of the creator, whose skin and clothes swing together.
fn tick_creator_soft_body(
    dt: f32,
    cs: &mut CharacterState,
    globals: &Query<&GlobalTransform>,
    scene: &kjk_game::viewer::LoadedScene,
    meshes: &mut Assets<Mesh>,
) {
    let Some(on) = cs.creator.carriers(scene, globals) else {
        return;
    };
    let t0 = Instant::now();
    let settings = cs.mpfb.active_recipe().appearance.soft_body_settings();
    let params = cs.creator.soft_params(settings);
    let live = &mut cs.mpfb.live;
    crate::creator::Creator::stand_upright(&mut live.phys_solver);
    step_soft_body(live, dt, on.chest, on.hips, &params);
    cs.creator.show_swing(&live.phys_solver, scene, meshes);
    live.last_phys_ms = Some(t0.elapsed().as_secs_f32() * 1000.0);
}

/// Real-time Stage C soft-body physics `PostUpdate` system (runs after `TransformSystems::Propagate`).
/// Advances the 4 independent damped harmonic oscillators (`BreastL/R`, `GluteL/R`) from live
/// `torsoupr_g` & `pelvis_g` world accelerations, applies volume-preserving root-pivot pendulum
/// displacement to visible body & athletic underwear meshes in lockstep, and recomputes smooth
/// normals. Hard-disables to exact `0.000 mm` under armor / `Compressed` mode or `Off`.
pub(crate) fn tick_soft_body_physics(
    time: Res<Time>,
    mut cs: ResMut<CharacterState>,
    globals: Query<&GlobalTransform>,
    primary: PrimaryScene,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    if cs.creator.is_active() {
        if let Some(scene) = primary.get() {
            tick_creator_soft_body(time.delta_secs(), &mut cs, &globals, scene, &mut meshes);
        }
        return;
    }
    if !cs.mpfb.live.mhr_instant_mode || cs.mpfb.live.bound_meshes.is_empty() {
        return;
    }
    let Some(phys_bank) = cs.mpfb.live.phys_bank.as_ref().map(Arc::clone) else {
        return;
    };
    let t0 = Instant::now();

    let rec = cs.mpfb.active_recipe();
    let underwear_on = !rec.appearance.underwear.eq_ignore_ascii_case("none");
    let armored = cs.spec.armor.is_some();
    let chest_fit = if armored {
        SoftBodyChestFit::Compressed
    } else {
        SoftBodyChestFit::from_str_lossy(&rec.appearance.chest_fit)
    };
    let params = SoftBodyBodyParams {
        is_female: rec.is_female,
        cupsize: rec.macro_vals.cupsize,
        firmness: rec.macro_vals.firmness,
        glute_volume: rec.bipolar_targets.get("butt_size").copied().unwrap_or(0.0),
        chest_fit,
        lower_armored: armored || chest_fit == SoftBodyChestFit::Compressed,
        settings: rec.appearance.soft_body_settings(),
    };

    let root_mat = cs
        .mpfb
        .live
        .phys_bone_cache
        .body_root
        .and_then(|e| globals.get(e).ok())
        .map_or(Mat4::IDENTITY, GlobalTransform::to_matrix);
    let chest_mat = cs
        .mpfb
        .live
        .phys_bone_cache
        .chest_joint
        .and_then(|(e, inv_bind)| globals.get(e).ok().map(|gt| gt.to_matrix() * inv_bind))
        .unwrap_or(root_mat);
    let pelvis_mat = cs
        .mpfb
        .live
        .phys_bone_cache
        .pelvis_joint
        .and_then(|(e, inv_bind)| globals.get(e).ok().map(|gt| gt.to_matrix() * inv_bind))
        .unwrap_or(root_mat);

    step_soft_body(
        &mut cs.mpfb.live,
        time.delta_secs(),
        chest_mat,
        pelvis_mat,
        &params,
    );

    let active_nonzero = cs.mpfb.live.phys_solver.is_non_zero();
    if !active_nonzero && !cs.mpfb.live.phys_applied_nonzero {
        cs.mpfb.live.last_phys_ms = Some(t0.elapsed().as_secs_f32() * 1000.0);
        return;
    }

    let solver = cs.mpfb.live.phys_solver.clone();
    for slot in &mut cs.mpfb.live.bound_meshes {
        let Some(bm) = slot.as_mut() else {
            continue;
        };
        let visible = match bm.role {
            MorphMeshRole::BodyClothed | MorphMeshRole::Underwear => underwear_on,
            MorphMeshRole::BodyBare => !underwear_on,
            _ => false,
        };
        if !visible {
            continue;
        }
        let Some(pm_idx) = bm.phys_mesh_idx else {
            continue;
        };
        let Some(mw) = phys_bank.meshes.get(pm_idx) else {
            continue;
        };
        if mw.indices.is_empty() {
            continue;
        }
        if active_nonzero {
            solver.apply_to_mesh(&bm.morphed_pos, &mut bm.scratch_pos, mw);
            if let Some(ref mut nm) = bm.normal_mesh {
                bm.scratch_nrm.copy_from_slice(&bm.morphed_nrm);
                nm.recompute_into(&bm.base_nrm, &bm.scratch_pos, &mut bm.scratch_nrm);
            }
            if let Some(mut mesh) = meshes.get_mut(&bm.handle) {
                if let Some(VertexAttributeValues::Float32x3(pos)) =
                    mesh.attribute_mut(Mesh::ATTRIBUTE_POSITION)
                    && pos.len() == bm.scratch_pos.len()
                {
                    pos.copy_from_slice(&bm.scratch_pos);
                }
                if let Some(VertexAttributeValues::Float32x3(nrm)) =
                    mesh.attribute_mut(Mesh::ATTRIBUTE_NORMAL)
                    && nrm.len() == bm.scratch_nrm.len()
                {
                    nrm.copy_from_slice(&bm.scratch_nrm);
                }
            }
        } else if let Some(mut mesh) = meshes.get_mut(&bm.handle) {
            if let Some(VertexAttributeValues::Float32x3(pos)) =
                mesh.attribute_mut(Mesh::ATTRIBUTE_POSITION)
                && pos.len() == bm.morphed_pos.len()
            {
                pos.copy_from_slice(&bm.morphed_pos);
            }
            if let Some(VertexAttributeValues::Float32x3(nrm)) =
                mesh.attribute_mut(Mesh::ATTRIBUTE_NORMAL)
                && nrm.len() == bm.morphed_nrm.len()
            {
                nrm.copy_from_slice(&bm.morphed_nrm);
            }
        }
    }
    cs.mpfb.live.phys_applied_nonzero = active_nonzero;
    cs.mpfb.live.last_phys_ms = Some(t0.elapsed().as_secs_f32() * 1000.0);
}

/// True for a mod folder that the Blender worker made or is about to make.
/// The worker writes its mannequin under the names of the game's own
/// characters, such as `p_carthba`, so in any other mod it would replace that
/// mod's finished characters.
fn worker_may_write(mod_dir: &Path) -> bool {
    mod_dir.join("mpfb_morphs").is_dir()
        || mod_dir
            .file_name()
            .is_some_and(|name| name == "mod_mpfb_mannequin")
}

/// Non-blocking Bevy Update system that starts/polls the warm Blender worker,
/// dispatches coalesced slider builds, and triggers Tier-2 live hot-reload.
pub(crate) fn tick_mpfb_worker(mut state: ResMut<EditorState>, mut cs: ResMut<CharacterState>) {
    if cs.creator.is_active() {
        return;
    }
    let cs_ref = &mut *cs;
    let mounted_mods = &cs_ref.mounted_mods;
    let mpfb = &mut cs_ref.mpfb;

    // 1. Auto-apply debounce
    if mpfb.auto_apply
        && let Some(since) = mpfb.dirty_since
        && since.elapsed() >= AUTO_APPLY_DEBOUNCE
    {
        mpfb.dirty_since = None;
        if let Some(mod_dir) = mpfb.target_mod_dir(mounted_mods) {
            let spec = mpfb.active_recipe().to_worker_spec_json();
            mpfb.pending_build = Some((spec, mod_dir, false));
        }
    }

    // 2. Poll incoming worker messages
    let mut completed: Option<WorkerMsg> = None;
    let mut worker_died = false;
    if let Ok(mut guard) = mpfb.worker.conn.lock()
        && let Some(conn) = guard.as_mut()
    {
        loop {
            match conn.rx.try_recv() {
                Ok(WorkerMsg::Ready) => {
                    conn.ready = true;
                    mpfb.last_status = "Worker ready".into();
                }
                Ok(WorkerMsg::BuildOk {
                    prefix,
                    elapsed_ms,
                    dirty_files,
                    baked_lods,
                    ..
                }) => {
                    let mod_dir = conn.in_flight_mod_dir.take().unwrap_or_else(PathBuf::new);
                    mpfb.in_flight = false;
                    completed = Some(WorkerMsg::BuildOk {
                        prefix,
                        elapsed_ms,
                        dirty_files,
                        mod_dir,
                        baked_lods,
                    });
                }
                Ok(WorkerMsg::BuildErr(err)) => {
                    conn.in_flight_mod_dir = None;
                    mpfb.in_flight = false;
                    completed = Some(WorkerMsg::BuildErr(err));
                }
                Ok(WorkerMsg::Exited(reason)) => {
                    conn.in_flight_mod_dir = None;
                    mpfb.in_flight = false;
                    worker_died = true;
                    completed = Some(WorkerMsg::Exited(reason));
                    break;
                }
                Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
            }
        }
        if worker_died {
            *guard = None;
        }
    }

    if let Some(msg) = completed {
        match msg {
            WorkerMsg::BuildOk {
                prefix,
                elapsed_ms,
                dirty_files,
                mod_dir,
                baked_lods,
            } => {
                let kind = if baked_lods { "baked LODs" } else { "preview" };
                mpfb.last_status =
                    format!("Updated {prefix} ({kind}) in {:.1}s", elapsed_ms / 1000.0);
                mpfb.last_error = None;
                if !mod_dir.as_os_str().is_empty() {
                    let canon = std::fs::canonicalize(&mod_dir).unwrap_or_else(|_| mod_dir.clone());
                    if !cs.mounted_mods.iter().any(|p| p == &canon) {
                        cs.mounted_mods.push(canon);
                        if let Ok((new_install, _)) = crate::character::open_character_install(
                            cs.game,
                            &cs.mounted_mods,
                            None,
                        ) && let Ok(new_resolver) = new_install.resolver(None)
                        {
                            state.setup.install = Some(new_install);
                            state.setup.resolver = new_resolver;
                        }
                    }
                }
                cs.pending_reload = Some(PendingAction::Assets(Some(WatchChange {
                    modified: dirty_files,
                    added: Vec::new(),
                    removed: Vec::new(),
                })));
            }
            WorkerMsg::BuildErr(err) => {
                mpfb.last_status = "Build error".into();
                mpfb.last_error = Some(err.clone());
                state.say(format!("MPFB build failed: {err}"));
            }
            WorkerMsg::Exited(reason) => {
                mpfb.last_status = format!("Worker stopped ({reason})");
            }
            WorkerMsg::Ready => {}
        }
    }

    // 3. Dispatch next coalesced pending build if idle (spawning worker lazily if needed)
    let mpfb = &mut cs.mpfb;
    if mpfb.in_flight || mpfb.pending_build.is_none() {
        return;
    }
    if let Some((_, mod_dir, _)) = &mpfb.pending_build
        && !worker_may_write(mod_dir)
    {
        mpfb.last_status = format!(
            "{} has no sliders, so nothing is rebuilt",
            mod_dir
                .file_name()
                .unwrap_or(std::ffi::OsStr::new(""))
                .to_string_lossy()
        );
        mpfb.pending_build = None;
        return;
    }

    mpfb.catalog.ensure_scanned();
    let (Some(work_dir), Some(worker_script)) = (
        mpfb.catalog.work_dir.clone(),
        mpfb.catalog.worker_script.clone(),
    ) else {
        mpfb.pending_build = None;
        mpfb.last_error = Some("MPFB worker script or work_mpfb folder missing".into());
        return;
    };

    let mut guard = match mpfb.worker.conn.lock() {
        Ok(g) => g,
        Err(_) => return,
    };
    if guard.is_none() {
        match MpfbWorkerHandle::spawn(&work_dir, &worker_script) {
            Ok(conn) => {
                mpfb.last_status = "Starting Blender MPFB2 worker…".into();
                *guard = Some(conn);
            }
            Err(err) => {
                mpfb.pending_build = None;
                mpfb.last_error = Some(err.clone());
                state.say(format!("MPFB worker failed to start: {err}"));
                return;
            }
        }
    }
    if let Some(conn) = guard.as_mut()
        && conn.ready
        && let Some((spec, mod_dir, bake_lods)) = mpfb.pending_build.take()
    {
        let payload = serde_json::json!({
            "cmd": "build",
            "spec": spec,
            "mod_dir": mod_dir.to_string_lossy(),
            "bake_lods": bake_lods,
        });
        if conn.tx.send(payload.to_string()).is_ok() {
            conn.in_flight_mod_dir = Some(mod_dir);
            mpfb.in_flight = true;
            mpfb.last_status = if bake_lods {
                "Baking final LODs…".into()
            } else {
                "Rebuilding preview…".into()
            };
        } else {
            mpfb.last_error = Some("Failed sending command to MPFB worker".into());
        }
    }
}

/// Renders the `"Character Sliders"` collapsing section inside `character_panel`.
pub(crate) fn draw_mpfb_section(
    ui: &mut egui::Ui,
    state: &mut EditorState,
    cs: &mut CharacterState,
) {
    let mhr_mode = cs.mpfb.live.mhr_instant_mode;
    if !mhr_mode {
        cs.mpfb.catalog.ensure_scanned();
    }

    let heading = if mhr_mode {
        "Character Sliders (MHR Live)"
    } else {
        "MakeHuman Sliders"
    };
    egui::CollapsingHeader::new(heading)
        .id_salt("mpfb_character_sliders")
        .default_open(true)
        .show(ui, |ui| {
            // Character switch & live telemetry
            ui.horizontal(|ui| {
                if ui
                    .selectable_label(cs.mpfb.active_female, "Female")
                    .clicked()
                    && !cs.mpfb.active_female
                {
                    cs.mpfb.active_female = true;
                    state.pending_commands.push("character appearance 4".into());
                }
                if ui
                    .selectable_label(!cs.mpfb.active_female, "Male")
                    .clicked()
                    && cs.mpfb.active_female
                {
                    cs.mpfb.active_female = false;
                    state.pending_commands.push("character appearance 6".into());
                }
                ui.label(
                    egui::RichText::new(&cs.mpfb.last_status)
                        .small()
                        .monospace(),
                );
            });
            if let Some(ref err) = cs.mpfb.last_error {
                ui.colored_label(egui::Color32::from_rgb(255, 110, 95), err);
            }

            // Action bar (zero Blender-blocking buttons in native MHR live mode!)
            ui.horizontal_wrapped(|ui| {
                if !mhr_mode {
                    ui.checkbox(&mut cs.mpfb.auto_apply, "Auto-apply");
                    if ui.small_button("Apply").clicked() {
                        cs.mpfb.queue_build(&cs.mounted_mods, false);
                    }
                    if ui.small_button("Bake Final (LODs)").clicked() {
                        cs.mpfb.queue_build(&cs.mounted_mods, true);
                    }
                }
                if ui.small_button("Reset").clicked() {
                    cs.mpfb.reset_active();
                }
                if ui.small_button("Save").clicked()
                    && let Some(path) = rfd::FileDialog::new()
                        .add_filter("JSON Recipe", &["json"])
                        .set_file_name(format!("{}_recipe.json", cs.mpfb.active_recipe().prefix))
                        .save_file()
                {
                    match save_recipe_file(cs.mpfb.active_recipe(), &path) {
                        Ok(()) => {
                            cs.mpfb.last_status = format!("Saved {}", path.display());
                            cs.mpfb.last_error = None;
                        }
                        Err(why) => cs.mpfb.last_error = Some(why),
                    }
                }
                if ui.small_button("Load").clicked()
                    && let Some(path) = rfd::FileDialog::new()
                        .add_filter("JSON Recipe", &["json"])
                        .pick_file()
                {
                    match load_recipe_file(cs.mpfb.active_recipe_mut(), &path) {
                        Ok(()) => {
                            let color = cs.mpfb.active_recipe().appearance.underwear_color.clone();
                            cs.mpfb.last_status = format!("Loaded {}", path.display());
                            cs.mpfb.last_error = None;
                            cs.mpfb.mark_live_morph_dirty();
                            cs.mpfb.mark_underwear_toggle_dirty();
                            cs.mpfb.mark_skin_shader_dirty();
                            cs.mpfb.mark_swatch_dirty(color);
                        }
                        Err(why) => cs.mpfb.last_error = Some(why),
                    }
                }
            });

            // Tab strip
            ui.horizontal(|ui| {
                for (tab, label) in [
                    (MpfbTab::Macro, "Macro"),
                    (MpfbTab::Face, "Face"),
                    (MpfbTab::Body, "Body"),
                    (MpfbTab::Style, "Style"),
                ] {
                    if ui.selectable_label(cs.mpfb.tab == tab, label).clicked() {
                        cs.mpfb.tab = tab;
                    }
                }
            });
            ui.separator();

            let mut morph_changed = false;
            let mut blender_changed = false;
            let mut underwear_toggled = false;
            let mut skin_shader_changed = false;
            let mut swatch_changed: Option<String> = None;
            match cs.mpfb.tab {
                MpfbTab::Macro => {
                    let rec = cs.mpfb.active_recipe_mut();
                    morph_changed |= ui
                        .add(
                            egui::Slider::new(&mut rec.macro_vals.gender, 0.0..=1.0).text("Gender"),
                        )
                        .changed();
                    morph_changed |= ui
                        .add(egui::Slider::new(&mut rec.macro_vals.age, AGE_MIN..=1.0).text("Age"))
                        .changed();
                    morph_changed |= ui
                        .add(
                            egui::Slider::new(&mut rec.macro_vals.muscle, 0.0..=1.0).text("Muscle"),
                        )
                        .changed();
                    morph_changed |= ui
                        .add(
                            egui::Slider::new(&mut rec.macro_vals.weight, 0.0..=1.0).text("Weight"),
                        )
                        .changed();
                    morph_changed |= ui
                        .add(
                            egui::Slider::new(&mut rec.macro_vals.proportions, 0.0..=1.0)
                                .text("Proportions"),
                        )
                        .changed();
                    morph_changed |= ui
                        .add(
                            egui::Slider::new(&mut rec.macro_vals.height, 0.0..=1.0).text("Height"),
                        )
                        .changed();
                    if rec.is_female || rec.macro_vals.gender < 0.5 {
                        morph_changed |= ui
                            .add(
                                egui::Slider::new(&mut rec.macro_vals.cupsize, 0.0..=1.0)
                                    .text("Cup Size"),
                            )
                            .changed();
                        morph_changed |= ui
                            .add(
                                egui::Slider::new(&mut rec.macro_vals.firmness, 0.0..=1.0)
                                    .text("Firmness"),
                            )
                            .changed();
                    }
                    ui.separator();
                    ui.label(
                        egui::RichText::new("Ancestry (normalized)")
                            .small()
                            .strong(),
                    );
                    let mut rc = false;
                    rc |= ui
                        .add(
                            egui::Slider::new(&mut rec.macro_vals.race.caucasian, 0.0..=1.0)
                                .text("Caucasian"),
                        )
                        .changed();
                    rc |= ui
                        .add(
                            egui::Slider::new(&mut rec.macro_vals.race.asian, 0.0..=1.0)
                                .text("Asian"),
                        )
                        .changed();
                    rc |= ui
                        .add(
                            egui::Slider::new(&mut rec.macro_vals.race.african, 0.0..=1.0)
                                .text("African"),
                        )
                        .changed();
                    if rc {
                        rec.macro_vals.race.normalize();
                        morph_changed = true;
                    }
                }
                MpfbTab::Face => {
                    egui::ScrollArea::vertical()
                        .id_salt("mpfb_face_scroll")
                        .max_height(260.0)
                        .show(ui, |ui| {
                            let rec = cs.mpfb.active_recipe_mut();
                            for def in CURATED_SLIDERS.iter().filter(|d| d.tab == MpfbTab::Face) {
                                let entry = rec.bipolar_targets.entry(def.id.into()).or_insert(0.0);
                                if ui
                                    .add(egui::Slider::new(entry, -1.0..=1.0).text(def.label))
                                    .changed()
                                {
                                    morph_changed = true;
                                }
                            }
                        });
                }
                MpfbTab::Body => {
                    egui::ScrollArea::vertical()
                        .id_salt("mpfb_body_scroll")
                        .max_height(260.0)
                        .show(ui, |ui| {
                            let rec = cs.mpfb.active_recipe_mut();
                            for def in CURATED_SLIDERS.iter().filter(|d| d.tab == MpfbTab::Body) {
                                let entry = rec.bipolar_targets.entry(def.id.into()).or_insert(0.0);
                                if ui
                                    .add(egui::Slider::new(entry, -1.0..=1.0).text(def.label))
                                    .changed()
                                {
                                    morph_changed = true;
                                }
                            }
                            if !mhr_mode {
                                ui.separator();
                                ui.label(
                                    egui::RichText::new("Custom Target (.target.gz)")
                                        .small()
                                        .strong(),
                                );
                                ui.add(
                                    egui::TextEdit::singleline(&mut cs.mpfb.target_filter)
                                        .hint_text("Search 700+ targets..."),
                                );
                                let filt = cs.mpfb.target_filter.to_ascii_lowercase();
                                if !filt.is_empty() {
                                    ui.add(
                                        egui::Slider::new(&mut cs.mpfb.target_weight, -1.0..=1.0)
                                            .text("Weight"),
                                    );
                                    let matches: Vec<String> = cs
                                        .mpfb
                                        .catalog
                                        .targets
                                        .iter()
                                        .filter(|t| t.to_ascii_lowercase().contains(&filt))
                                        .take(15)
                                        .cloned()
                                        .collect();
                                    for t in matches {
                                        if ui.small_button(format!("+ {t}")).clicked() {
                                            let w = cs.mpfb.target_weight;
                                            cs.mpfb.active_recipe_mut().custom_targets.insert(t, w);
                                            blender_changed = true;
                                        }
                                    }
                                }
                                let existing: Vec<(String, f32)> = cs
                                    .mpfb
                                    .active_recipe()
                                    .custom_targets
                                    .iter()
                                    .map(|(k, &v)| (k.clone(), v))
                                    .collect();
                                for (k, _) in existing {
                                    let mut remove = false;
                                    ui.horizontal(|ui| {
                                        let entry = cs
                                            .mpfb
                                            .active_recipe_mut()
                                            .custom_targets
                                            .entry(k.clone())
                                            .or_insert(0.0);
                                        if ui
                                            .add(egui::Slider::new(entry, -1.0..=1.0).text(&k))
                                            .changed()
                                        {
                                            blender_changed = true;
                                        }
                                        if ui.small_button("x").clicked() {
                                            remove = true;
                                        }
                                    });
                                    if remove {
                                        cs.mpfb.active_recipe_mut().custom_targets.remove(&k);
                                        blender_changed = true;
                                    }
                                }
                            }
                        });
                }
                MpfbTab::Style => {
                    // Instant Underwear toggle + instant cached swatches
                    ui.label(egui::RichText::new("Underwear").small().strong());
                    ui.horizontal(|ui| {
                        let cur = cs.mpfb.active_recipe().appearance.underwear.clone();
                        for (val, label) in [("athletic", "Athletic"), ("none", "None")] {
                            if ui
                                .selectable_label(cur.eq_ignore_ascii_case(val), label)
                                .clicked()
                                && !cur.eq_ignore_ascii_case(val)
                            {
                                let rec = cs.mpfb.active_recipe_mut();
                                rec.appearance.underwear = val.into();
                                if rec.is_female {
                                    rec.appearance.chest_fit = if val == "athletic" {
                                        "supported".into()
                                    } else {
                                        "natural".into()
                                    };
                                }
                                underwear_toggled = true;
                            }
                        }
                    });
                    if !cs
                        .mpfb
                        .active_recipe()
                        .appearance
                        .underwear
                        .eq_ignore_ascii_case("none")
                    {
                        ui.horizontal_wrapped(|ui| {
                            let cur_c = cs.mpfb.active_recipe().appearance.underwear_color.clone();
                            for &(id, label, [r, g, b]) in UNDERWEAR_COLORS {
                                let selected = cur_c.eq_ignore_ascii_case(id);
                                let swatch = egui::Color32::from_rgb(r, g, b);
                                let btn = egui::Button::new(label).fill(swatch).selected(selected);
                                if ui.add(btn).clicked() {
                                    cs.mpfb.active_recipe_mut().appearance.underwear_color =
                                        id.into();
                                    swatch_changed = Some(id.to_string());
                                }
                            }
                        });
                    }

                    // Instant Female Chest Fit morph selector (Natural / Supported / Compressed)
                    if mhr_mode && cs.mpfb.active_recipe().is_female {
                        ui.separator();
                        ui.label(egui::RichText::new("Chest Fit (Live)").small().strong());
                        ui.horizontal(|ui| {
                            let cur_fit = cs.mpfb.active_recipe().appearance.chest_fit.clone();
                            for &(id, label) in CHEST_FIT_MODES {
                                if ui
                                    .selectable_label(cur_fit.eq_ignore_ascii_case(id), label)
                                    .clicked()
                                    && !cur_fit.eq_ignore_ascii_case(id)
                                {
                                    cs.mpfb.active_recipe_mut().appearance.chest_fit = id.into();
                                    cs.mpfb.live.phys_reset_requested = true;
                                    morph_changed = true;
                                }
                            }
                        });
                    }

                    // Stage C: Real-time Soft-Body Physics controls (Breasts & Glutes)
                    if mhr_mode {
                        ui.separator();
                        ui.label(
                            egui::RichText::new("Soft-Body Physics (Live)")
                                .small()
                                .strong(),
                        );
                        ui.horizontal(|ui| {
                            let cur_int = cs.mpfb.active_recipe().appearance.soft_body_physics;
                            for &(id, label, val) in SoftBodySettings::PRESETS {
                                let selected = (cur_int - val).abs() < 0.04;
                                if ui.selectable_label(selected, label).clicked() {
                                    let app = &mut cs.mpfb.active_recipe_mut().appearance;
                                    app.soft_body_physics = val;
                                    if id == "off" {
                                        cs.mpfb.live.phys_reset_requested = true;
                                    }
                                }
                            }
                            if ui.small_button("Reset").clicked() {
                                cs.mpfb.live.phys_reset_requested = true;
                            }
                        });
                        let is_fem = cs.mpfb.active_recipe().is_female;
                        let app = &mut cs.mpfb.active_recipe_mut().appearance;
                        ui.add(
                            egui::Slider::new(&mut app.soft_body_physics, 0.0..=1.5)
                                .text("Intensity"),
                        );
                        if is_fem {
                            ui.add(
                                egui::Slider::new(&mut app.breast_physics, 0.0..=1.5)
                                    .text("Breasts"),
                            );
                        }
                        ui.add(egui::Slider::new(&mut app.glute_physics, 0.0..=1.5).text("Glutes"));
                        let d = cs.mpfb.live.last_phys_disp_mm;
                        let ms_txt = cs
                            .mpfb
                            .live
                            .last_phys_ms
                            .map(|m| format!("{m:.2} ms"))
                            .unwrap_or_else(|| "idle".into());
                        ui.label(
                            egui::RichText::new(format!(
                                "Live disp: B({:.2}/{:.2}) G({:.2}/{:.2}) mm • {ms_txt}",
                                d[0], d[1], d[2], d[3]
                            ))
                            .small()
                            .weak(),
                        );
                    }

                    // Legacy MPFB2 `.mhclo` / `.mhmat` asset pickers (hidden in zero-Blender MHR mode)
                    if !mhr_mode {
                        ui.separator();
                        let draw_combo = |ui: &mut egui::Ui,
                                          salt: &str,
                                          label: &str,
                                          val: &mut String,
                                          opts: &[String]|
                         -> bool {
                            let mut c = false;
                            let short = val.rsplit('/').nth(1).unwrap_or(val.as_str()).to_string();
                            ui.horizontal(|ui| {
                                ui.label(label);
                                egui::ComboBox::from_id_salt(salt)
                                    .selected_text(short)
                                    .height(240.0)
                                    .show_ui(ui, |ui| {
                                        for opt in opts {
                                            let name =
                                                opt.rsplit('/').nth(1).unwrap_or(opt.as_str());
                                            if ui.selectable_label(*val == *opt, name).clicked() {
                                                *val = opt.clone();
                                                c = true;
                                            }
                                        }
                                    });
                            });
                            c
                        };
                        let mpfb = &mut cs.mpfb;
                        let catalog = &mpfb.catalog;
                        let rec = if mpfb.active_female {
                            &mut mpfb.female
                        } else {
                            &mut mpfb.male
                        };
                        blender_changed |= draw_combo(
                            ui,
                            "mpfb_hair",
                            "Hair:",
                            &mut rec.appearance.hair,
                            &catalog.hair,
                        );
                        blender_changed |= draw_combo(
                            ui,
                            "mpfb_brows",
                            "Brows:",
                            &mut rec.appearance.eyebrows,
                            &catalog.eyebrows,
                        );
                        blender_changed |= draw_combo(
                            ui,
                            "mpfb_lashes",
                            "Lashes:",
                            &mut rec.appearance.eyelashes,
                            &catalog.eyelashes,
                        );
                        blender_changed |= draw_combo(
                            ui,
                            "mpfb_skin",
                            "Skin:",
                            &mut rec.appearance.skin,
                            &catalog.skins,
                        );
                        ui.horizontal(|ui| {
                            ui.label("Eyes:");
                            let cur_eye = cs.mpfb.active_recipe().appearance.eye_color.clone();
                            egui::ComboBox::from_id_salt("mpfb_eye_color")
                                .selected_text(&cur_eye)
                                .show_ui(ui, |ui| {
                                    for &col in EYE_COLORS {
                                        if ui.selectable_label(cur_eye == col, col).clicked() {
                                            cs.mpfb.active_recipe_mut().appearance.eye_color =
                                                col.into();
                                            blender_changed = true;
                                        }
                                    }
                                });
                        });
                    }

                    ui.separator();
                    ui.label(
                        egui::RichText::new(if mhr_mode {
                            "Skin Shader (Live GPU)"
                        } else {
                            "Skin Shader"
                        })
                        .small()
                        .strong(),
                    );
                    let app = &mut cs.mpfb.active_recipe_mut().appearance;
                    skin_shader_changed |= ui
                        .add(egui::Slider::new(&mut app.skin_warmth, -1.0..=1.0).text("Warmth"))
                        .changed();
                    skin_shader_changed |= ui
                        .add(egui::Slider::new(&mut app.skin_sss, 0.0..=1.0).text("SSS"))
                        .changed();
                    skin_shader_changed |= ui
                        .add(egui::Slider::new(&mut app.skin_oil_strength, 0.0..=1.2).text("Oil"))
                        .changed();
                    skin_shader_changed |= ui
                        .add(
                            egui::Slider::new(&mut app.skin_micro_strength, 0.0..=1.0)
                                .text("Micro Pores"),
                        )
                        .changed();
                }
            }

            if morph_changed {
                cs.mpfb.mark_live_morph_dirty();
            }
            if underwear_toggled {
                cs.mpfb.mark_underwear_toggle_dirty();
            }
            if skin_shader_changed {
                cs.mpfb.mark_skin_shader_dirty();
            }
            if let Some(color) = swatch_changed {
                cs.mpfb.mark_swatch_dirty(color);
            }
            if blender_changed {
                cs.mpfb.mark_blender_dirty();
            }
        });
}

fn save_recipe_file(rec: &MpfbCharacterRecipe, path: &Path) -> Result<(), String> {
    let txt = serde_json::to_string_pretty(&rec.to_worker_spec_json())
        .map_err(|e| format!("failed serializing recipe: {e}"))?;
    std::fs::write(path, txt).map_err(|e| format!("failed writing {}: {e}", path.display()))
}

fn load_recipe_file(rec: &mut MpfbCharacterRecipe, path: &Path) -> Result<(), String> {
    let txt = std::fs::read_to_string(path)
        .map_err(|e| format!("failed reading {}: {e}", path.display()))?;
    let val: serde_json::Value =
        serde_json::from_str(&txt).map_err(|e| format!("invalid JSON: {e}"))?;
    rec.apply_worker_json(&val);
    Ok(())
}

/// Handles `mpfb ...` console / automation commands in `character::handle_command`.
pub(crate) fn handle_mpfb_command(words: &[&str], cs: &mut CharacterState) -> String {
    match words {
        ["mpfb", "status"] => format!(
            "ok: active={} underwear={}/{} in_flight={} status={}",
            cs.mpfb.active_recipe().prefix,
            cs.mpfb.active_recipe().appearance.underwear,
            cs.mpfb.active_recipe().appearance.underwear_color,
            cs.mpfb.in_flight,
            cs.mpfb.last_status
        ),
        ["mpfb", "set", key, val] => {
            let Ok(v) = val.parse::<f32>() else {
                return "mpfb set expects a numeric value".into();
            };
            let v = v.clamp(0.0, 1.0);
            let rec = cs.mpfb.active_recipe_mut();
            match key.to_ascii_lowercase().as_str() {
                "gender" => rec.macro_vals.gender = v,
                "age" => rec.macro_vals.age = v,
                "muscle" => rec.macro_vals.muscle = v,
                "weight" => rec.macro_vals.weight = v,
                "proportions" => rec.macro_vals.proportions = v,
                "height" => rec.macro_vals.height = v,
                "cupsize" => rec.macro_vals.cupsize = v,
                "firmness" => rec.macro_vals.firmness = v,
                "race.caucasian" => {
                    rec.macro_vals.race.caucasian = v;
                    rec.macro_vals.race.normalize();
                }
                "race.asian" => {
                    rec.macro_vals.race.asian = v;
                    rec.macro_vals.race.normalize();
                }
                "race.african" => {
                    rec.macro_vals.race.african = v;
                    rec.macro_vals.race.normalize();
                }
                other => return format!("unknown mpfb macro key: {other}"),
            }
            cs.mpfb.mark_live_morph_dirty();
            format!("ok: mpfb {key} = {v:.3}")
        }
        ["mpfb", "target", key, val] => {
            let Ok(v) = val.parse::<f32>() else {
                return "mpfb target expects a numeric weight".into();
            };
            let clamped = v.clamp(-1.0, 1.0);
            if CURATED_SLIDERS.iter().any(|d| d.id == *key) {
                cs.mpfb
                    .active_recipe_mut()
                    .bipolar_targets
                    .insert((*key).into(), clamped);
                cs.mpfb.mark_live_morph_dirty();
            } else {
                cs.mpfb
                    .active_recipe_mut()
                    .custom_targets
                    .insert((*key).into(), clamped);
                cs.mpfb.mark_blender_dirty();
            }
            format!("ok: mpfb target {key} = {clamped:.3}")
        }
        ["mpfb", "underwear", style] => {
            let s = style.to_ascii_lowercase();
            if !matches!(s.as_str(), "athletic" | "none") {
                return "mpfb underwear takes athletic or none".into();
            }
            let rec = cs.mpfb.active_recipe_mut();
            rec.appearance.underwear = s.clone();
            if rec.is_female {
                rec.appearance.chest_fit = if s == "athletic" {
                    "supported".into()
                } else {
                    "natural".into()
                };
            }
            cs.mpfb.mark_underwear_toggle_dirty();
            format!("ok: mpfb underwear {s}")
        }
        ["mpfb", "underwear", style, color] => {
            let s = style.to_ascii_lowercase();
            let c = color.to_ascii_lowercase();
            if !matches!(s.as_str(), "athletic" | "none") {
                return "mpfb underwear takes athletic or none".into();
            }
            if !UNDERWEAR_COLORS.iter().any(|&(id, _, _)| id == c) {
                return "unknown underwear color (charcoal|navy|olive|sand|burgundy)".into();
            }
            let prev_style = cs.mpfb.active_recipe().appearance.underwear.clone();
            let rec = cs.mpfb.active_recipe_mut();
            rec.appearance.underwear = s.clone();
            rec.appearance.underwear_color = c.clone();
            if rec.is_female {
                rec.appearance.chest_fit = if s == "athletic" {
                    "supported".into()
                } else {
                    "natural".into()
                };
            }
            if cs.mpfb.live.mhr_instant_mode {
                cs.mpfb.mark_underwear_toggle_dirty();
                if s == "athletic" {
                    cs.mpfb.mark_swatch_dirty(c.clone());
                }
            } else if prev_style.eq_ignore_ascii_case(&s) && s == "athletic" {
                cs.mpfb.mark_swatch_dirty(c.clone());
            } else {
                cs.mpfb.mark_blender_dirty();
            }
            format!("ok: mpfb underwear {s} {c}")
        }
        ["mpfb", "chest_fit", mode] => {
            let m = mode.to_ascii_lowercase();
            if !matches!(m.as_str(), "natural" | "supported" | "compressed") {
                return "mpfb chest_fit takes natural, supported, or compressed".into();
            }
            cs.mpfb.active_recipe_mut().appearance.chest_fit = m.clone();
            cs.mpfb.live.phys_reset_requested = true;
            cs.mpfb.mark_live_morph_dirty();
            format!("ok: mpfb chest_fit {m}")
        }
        ["mpfb", "physics", "status"] => {
            let rec = cs.mpfb.active_recipe();
            let d = cs.mpfb.live.last_phys_disp_mm;
            let dz = cs.mpfb.live.last_phys_disp_z_mm;
            let p = cs.mpfb.live.peak_phys_disp_mm;
            let loaded = cs.mpfb.live.phys_bank.is_some();
            format!(
                "ok: physics loaded={loaded} fit={} armored={} int={:.2} breast={:.2} glute={:.2} disp_mm=[{:.3},{:.3},{:.3},{:.3}] disp_z_mm=[{:+.3},{:+.3},{:+.3},{:+.3}] peak_mm=[{:.3},{:.3},{:.3},{:.3}]",
                rec.appearance.chest_fit,
                cs.spec.armor.is_some(),
                rec.appearance.soft_body_physics,
                rec.appearance.breast_physics,
                rec.appearance.glute_physics,
                d[0],
                d[1],
                d[2],
                d[3],
                dz[0],
                dz[1],
                dz[2],
                dz[3],
                p[0],
                p[1],
                p[2],
                p[3],
            )
        }
        ["mpfb", "physics", "reset"] => {
            cs.mpfb.live.phys_reset_requested = true;
            "ok: mpfb physics reset".into()
        }
        ["mpfb", "physics", "live"] => {
            cs.mpfb.live.phys_manual_freeze = false;
            "ok: mpfb physics live".into()
        }
        ["mpfb", "physics", "freeze"] => {
            cs.mpfb.live.phys_manual_freeze = true;
            "ok: mpfb physics freeze".into()
        }
        ["mpfb", "physics", "step", secs] => {
            let Ok(s) = secs.parse::<f32>() else {
                return "mpfb physics step expects seconds (float)".into();
            };
            cs.mpfb.live.phys_manual_freeze = true;
            cs.mpfb.live.pending_phys_step_s = Some(s.clamp(0.0, 3.0));
            format!("ok: mpfb physics step {s:.4}s")
        }
        ["mpfb", "physics", "breast", val] => {
            let Ok(v) = val.parse::<f32>() else {
                return "mpfb physics breast expects a numeric value (0..1.5)".into();
            };
            let v = v.clamp(0.0, 1.5);
            cs.mpfb.active_recipe_mut().appearance.breast_physics = v;
            format!("ok: mpfb physics breast = {v:.2}")
        }
        ["mpfb", "physics", "glute", val] => {
            let Ok(v) = val.parse::<f32>() else {
                return "mpfb physics glute expects a numeric value (0..1.5)".into();
            };
            let v = v.clamp(0.0, 1.5);
            cs.mpfb.active_recipe_mut().appearance.glute_physics = v;
            format!("ok: mpfb physics glute = {v:.2}")
        }
        ["mpfb", "physics", "impulse", x, y, z] => {
            let (Ok(vx), Ok(vy), Ok(vz)) = (x.parse::<f32>(), y.parse::<f32>(), z.parse::<f32>())
            else {
                return "mpfb physics impulse expects three floats: <vx> <vy> <vz>".into();
            };
            cs.mpfb.live.pending_phys_impulse = Some([vx, vy, vz]);
            format!("ok: mpfb physics impulse [{vx:.3}, {vy:.3}, {vz:.3}]")
        }
        ["mpfb", "physics", mode] => {
            if let Some(preset) = SoftBodySettings::preset(mode) {
                let app = &mut cs.mpfb.active_recipe_mut().appearance;
                app.soft_body_physics = preset.intensity;
                app.breast_physics = preset.breast_scale;
                app.glute_physics = preset.glute_scale;
                if !preset.enabled {
                    cs.mpfb.live.phys_reset_requested = true;
                }
                format!("ok: mpfb physics {mode} (intensity={:.2})", preset.intensity)
            } else if let Ok(v) = mode.parse::<f32>() {
                let v = v.clamp(0.0, 1.5);
                cs.mpfb.active_recipe_mut().appearance.soft_body_physics = v;
                if v <= 1e-4 {
                    cs.mpfb.live.phys_reset_requested = true;
                }
                format!("ok: mpfb physics intensity = {v:.2}")
            } else {
                "mpfb physics takes: status | reset | off|subtle|natural|expressive|<0..1.5> | breast <v> | glute <v> | impulse <x> <y> <z>".into()
            }
        }
        ["mpfb", "skin", field, val] => {
            let Ok(v) = val.parse::<f32>() else {
                return "mpfb skin expects a numeric value".into();
            };
            let app = &mut cs.mpfb.active_recipe_mut().appearance;
            match field.to_ascii_lowercase().as_str() {
                "warmth" => app.skin_warmth = v.clamp(-1.0, 1.0),
                "sss" => app.skin_sss = v.clamp(0.0, 1.0),
                "oil" => app.skin_oil_strength = v.clamp(0.0, 1.2),
                "micro" | "pores" => app.skin_micro_strength = v.clamp(0.0, 1.0),
                other => return format!("unknown mpfb skin field: {other} (warmth|sss|oil|micro)"),
            }
            cs.mpfb.mark_skin_shader_dirty();
            format!("ok: mpfb skin {field} = {v:.3}")
        }
        ["mpfb", "style", field, val] => {
            let app = &mut cs.mpfb.active_recipe_mut().appearance;
            match field.to_ascii_lowercase().as_str() {
                "hair" => app.hair = (*val).into(),
                "eyebrows" | "brows" => app.eyebrows = (*val).into(),
                "eyelashes" | "lashes" => app.eyelashes = (*val).into(),
                "skin" => app.skin = (*val).into(),
                "eye_color" | "eyes" => app.eye_color = val.to_ascii_lowercase(),
                other => return format!("unknown mpfb style field: {other}"),
            }
            cs.mpfb.mark_blender_dirty();
            format!("ok: mpfb style {field} {val}")
        }
        ["mpfb", "apply"] => {
            cs.mpfb.queue_build(&cs.mounted_mods, false);
            "ok: mpfb apply queued".into()
        }
        ["mpfb", "bake"] => {
            cs.mpfb.queue_build(&cs.mounted_mods, true);
            "ok: mpfb bake queued".into()
        }
        ["mpfb", "reset"] => {
            cs.mpfb.reset_active();
            "ok: mpfb reset".into()
        }
        ["mpfb", "save", path] => match save_recipe_file(cs.mpfb.active_recipe(), Path::new(path)) {
            Ok(()) => format!("ok: saved {path}"),
            Err(why) => why,
        },
        ["mpfb", "load", path] => {
            match load_recipe_file(cs.mpfb.active_recipe_mut(), Path::new(path)) {
                Ok(()) => {
                    let color = cs.mpfb.active_recipe().appearance.underwear_color.clone();
                    cs.mpfb.mark_live_morph_dirty();
                    cs.mpfb.mark_underwear_toggle_dirty();
                    cs.mpfb.mark_skin_shader_dirty();
                    cs.mpfb.mark_swatch_dirty(color);
                    format!("ok: loaded {path}")
                }
                Err(why) => why,
            }
        }
        _ => "usage: mpfb status|set <k> <v>|target <k> <v>|underwear <athletic|none> [color]|chest_fit <natural|supported|compressed>|physics <status|reset|off|subtle|natural|expressive|v>|skin <warmth|sss|oil|micro> <v>|style <field> <val>|apply|bake|reset|save <path>|load <path>".into(),
    }
}

#[cfg(feature = "probes")]
pub mod probes {
    use super::*;

    pub fn default_recipes_enable_charcoal_athletic_underwear() {
        let f = MpfbCharacterRecipe::default_female();
        let m = MpfbCharacterRecipe::default_male();
        assert_eq!(f.appearance.underwear, "athletic");
        assert_eq!(f.appearance.underwear_color, "charcoal");
        assert_eq!(m.appearance.underwear, "athletic");
        assert_eq!(m.appearance.underwear_color, "charcoal");
        assert_eq!(CURATED_SLIDERS.len(), 34);
    }

    pub fn race_normalizes_and_handles_all_zero() {
        let mut r = MpfbRace {
            caucasian: 1.0,
            asian: 0.5,
            african: 0.5,
        };
        r.normalize();
        let sum = r.caucasian + r.asian + r.african;
        assert!((sum - 1.0).abs() < 1e-5);
        assert!((r.caucasian - 0.5).abs() < 1e-5);

        let mut z = MpfbRace {
            caucasian: 0.0,
            asian: 0.0,
            african: 0.0,
        };
        z.normalize();
        assert!((z.caucasian - 1.0).abs() < 1e-5);
    }

    pub fn worker_spec_expands_bipolar_targets_and_merges_custom() {
        let mut rec = MpfbCharacterRecipe::default_male();
        rec.bipolar_targets.insert("shoulder_width".into(), 0.65);
        rec.bipolar_targets.insert("nose_width".into(), -0.4);
        rec.custom_targets.insert("ears/ear-lobe-incr".into(), 0.3);

        let spec = rec.to_worker_spec_json();
        let targets = spec["targets"].as_object().unwrap();
        assert!(
            (targets["torso/measure-shoulder-dist-incr"]
                .as_f64()
                .unwrap()
                - 0.65)
                .abs()
                < 1e-4
        );
        assert!((targets["nose/nose-width1-decr"].as_f64().unwrap() - 0.4).abs() < 1e-4);
        assert!((targets["ears/ear-lobe-incr"].as_f64().unwrap() - 0.3).abs() < 1e-4);
        assert!(!targets.contains_key("torso/measure-shoulder-dist-decr"));
        assert!(!targets.contains_key("nose/nose-width1-incr"));
        assert_eq!(spec["appearance"]["underwear"], "athletic");
        assert_eq!(spec["appearance"]["underwear_color"], "charcoal");
    }

    pub fn mpfb_command_updates_macro_target_and_underwear() {
        let mut cs = CharacterState::new(
            vfs::Game::Kotor1,
            kjk_game::viewer::CharacterPreviewSpec::default(),
            "neutral".into(),
            [0.0; 3],
            0.0,
        );
        assert!(
            handle_mpfb_command(&["mpfb", "set", "muscle", "0.85"], &mut cs).starts_with("ok:")
        );
        assert!((cs.mpfb.active_recipe().macro_vals.muscle - 0.85).abs() < 1e-4);

        assert!(
            handle_mpfb_command(&["mpfb", "target", "shoulder_width", "0.6"], &mut cs)
                .starts_with("ok:")
        );
        assert!((cs.mpfb.active_recipe().bipolar_targets["shoulder_width"] - 0.6).abs() < 1e-4);

        assert!(
            handle_mpfb_command(&["mpfb", "underwear", "athletic", "navy"], &mut cs)
                .starts_with("ok:")
        );
        assert_eq!(cs.mpfb.active_recipe().appearance.underwear_color, "navy");

        assert!(handle_mpfb_command(&["mpfb", "underwear", "none"], &mut cs).starts_with("ok:"));
        assert_eq!(cs.mpfb.active_recipe().appearance.underwear, "none");

        assert!(
            !handle_mpfb_command(&["mpfb", "underwear", "athletic", "neon"], &mut cs)
                .starts_with("ok:")
        );
    }

    fn push_str(buf: &mut Vec<u8>, s: &str) {
        buf.extend_from_slice(&(s.len() as u16).to_le_bytes());
        buf.extend_from_slice(s.as_bytes());
    }

    type TestChannelSpec<'a> = (&'a str, u16, f32, &'a [(u32, [i16; 3], [i8; 3])]);

    fn build_test_bank_bytes(
        baked_macro: [f32; 8],
        baked_race: [f32; 3],
        baked_bipolar: &[(&str, f32)],
        channels: &[TestChannelSpec<'_>],
    ) -> Vec<u8> {
        let mut buf = Vec::new();
        buf.extend_from_slice(MORPH_MAGIC);
        push_str(&mut buf, "mpfbm");
        for m in baked_macro {
            buf.extend_from_slice(&m.to_le_bytes());
        }
        for r in baked_race {
            buf.extend_from_slice(&r.to_le_bytes());
        }
        buf.extend_from_slice(&(baked_bipolar.len() as u16).to_le_bytes());
        for &(id, val) in baked_bipolar {
            push_str(&mut buf, id);
            buf.extend_from_slice(&val.to_le_bytes());
        }
        buf.extend_from_slice(&1u16.to_le_bytes());
        buf.push(0u8);
        push_str(&mut buf, "mpfb_body_skin");
        buf.extend_from_slice(&2u32.to_le_bytes());
        buf.extend_from_slice(&(channels.len() as u16).to_le_bytes());
        for &(name, mesh_idx, pos_scale, verts) in channels {
            push_str(&mut buf, name);
            buf.extend_from_slice(&1u16.to_le_bytes());
            buf.extend_from_slice(&mesh_idx.to_le_bytes());
            buf.extend_from_slice(&pos_scale.to_le_bytes());
            buf.extend_from_slice(&(verts.len() as u32).to_le_bytes());
            for &(vi, _, _) in verts {
                buf.extend_from_slice(&vi.to_le_bytes());
            }
            for &(_, dp, _) in verts {
                for c in dp {
                    buf.extend_from_slice(&c.to_le_bytes());
                }
            }
            for &(_, _, dn) in verts {
                for c in dn {
                    buf.push(c as u8);
                }
            }
        }
        buf
    }

    pub fn morph_bank_roundtrip_and_sparse_evaluation() {
        let raw = build_test_bank_bytes(
            [1.0, 0.5, 0.5, 0.5, 0.5, 0.5, 0.0, 0.5],
            [0.9, 0.05, 0.05],
            &[],
            &[(
                "macro:muscle:max",
                0,
                0.001,
                &[(1, [100, -50, 25], [63, 0, 0])],
            )],
        );
        let bank = MpfbMorphBank::from_bytes(&raw).unwrap();
        assert_eq!(bank.prefix, "mpfbm");
        assert_eq!(bank.meshes.len(), 1);
        assert_eq!(bank.meshes[0].node_name, "mpfb_body_skin");

        let base_pos = vec![[0.0, 0.0, 0.0], [1.0, 2.0, 3.0]];
        let base_nrm = vec![[0.0, 1.0, 0.0], [0.0, 1.0, 0.0]];
        let mut out_pos = base_pos.clone();
        let mut out_nrm = base_nrm.clone();
        apply_channel_deltas_to_mesh(
            &base_pos,
            &base_nrm,
            &mut out_pos,
            &mut out_nrm,
            &bank,
            0,
            &[(0, 0.5)],
        );
        assert_eq!(out_pos[0], [0.0, 0.0, 0.0]);
        assert!((out_pos[1][0] - 1.05).abs() < 1e-5);
        assert!((out_pos[1][1] - 1.975).abs() < 1e-5);
        assert!((out_pos[1][2] - 3.0125).abs() < 1e-5);
        let nlen = (out_nrm[1][0].powi(2) + out_nrm[1][1].powi(2) + out_nrm[1][2].powi(2)).sqrt();
        assert!((nlen - 1.0).abs() < 1e-5);
        assert!(out_nrm[1][0] > 0.35);
    }

    pub fn morph_bank_piecewise_macro_weights_zero_at_baked_neutral() {
        let mut rec = MpfbCharacterRecipe::default_male();
        let baked_macro = [
            rec.macro_vals.gender,
            rec.macro_vals.age,
            rec.macro_vals.muscle,
            rec.macro_vals.weight,
            rec.macro_vals.proportions,
            rec.macro_vals.height,
            rec.macro_vals.cupsize,
            rec.macro_vals.firmness,
        ];
        let baked_race = [
            rec.macro_vals.race.caucasian,
            rec.macro_vals.race.asian,
            rec.macro_vals.race.african,
        ];
        let raw = build_test_bank_bytes(
            baked_macro,
            baked_race,
            &[],
            &[
                ("macro:muscle:min", 0, 0.001, &[]),
                ("macro:muscle:max", 0, 0.001, &[]),
            ],
        );
        let bank = MpfbMorphBank::from_bytes(&raw).unwrap();
        assert!(bank.compute_channel_weights(&rec).is_empty());

        rec.macro_vals.muscle = 1.0;
        let w = bank.compute_channel_weights(&rec);
        assert_eq!(w.len(), 1);
        assert_eq!(w[0].0, 1);
        assert!((w[0].1 - 1.0).abs() < 1e-5);

        rec.macro_vals.muscle = 0.0;
        let w = bank.compute_channel_weights(&rec);
        assert_eq!(w.len(), 1);
        assert_eq!(w[0].0, 0);
        assert!((w[0].1 - 1.0).abs() < 1e-5);

        rec.macro_vals.muscle = baked_macro[2] * 0.5;
        let w = bank.compute_channel_weights(&rec);
        assert_eq!(w.len(), 1);
        assert_eq!(w[0].0, 0);
        assert!((w[0].1 - 0.5).abs() < 1e-5);
    }

    pub fn morph_bank_bipolar_and_race_weights_prevent_double_apply() {
        let mut rec = MpfbCharacterRecipe::default_male();
        rec.bipolar_targets.insert("nose_width".into(), 0.4);
        let baked_macro = [1.0, 0.52, 0.62, 0.48, 0.54, 0.54, 0.0, 0.5];
        let baked_race = [0.9, 0.05, 0.05];
        let raw = build_test_bank_bytes(
            baked_macro,
            baked_race,
            &[("nose_width", 0.4)],
            &[
                ("bipolar:nose_width:pos", 0, 0.001, &[]),
                ("bipolar:nose_width:neg", 0, 0.001, &[]),
                ("race:asian", 0, 0.001, &[]),
                ("race:caucasian", 0, 0.001, &[]),
                ("race:african", 0, 0.001, &[]),
            ],
        );
        let bank = MpfbMorphBank::from_bytes(&raw).unwrap();
        assert!(bank.compute_channel_weights(&rec).is_empty());

        rec.bipolar_targets.insert("nose_width".into(), 0.0);
        let w = bank.compute_channel_weights(&rec);
        assert_eq!(w, vec![(0, -0.4)]);

        rec.bipolar_targets.insert("nose_width".into(), -0.3);
        let w = bank.compute_channel_weights(&rec);
        assert_eq!(w.len(), 2);
        assert_eq!(w[0].0, 0);
        assert!((w[0].1 + 0.4).abs() < 1e-5);
        assert_eq!(w[1].0, 1);
        assert!((w[1].1 - 0.3).abs() < 1e-5);
    }

    pub fn morph_bank_rejects_bad_magic_or_truncated_bytes() {
        assert!(MpfbMorphBank::from_bytes(b"BADMAGIC").is_err());
        assert!(MpfbMorphBank::from_bytes(b"MPFBM001\x05").is_err());
        let mut raw = build_test_bank_bytes([0.5; 8], [1.0, 0.0, 0.0], &[], &[]);
        raw.truncate(raw.len() - 1);
        assert!(MpfbMorphBank::from_bytes(&raw).is_err());
    }

    pub fn height_scale_and_age_floor_behave_accurately() {
        assert!((height_scale_factor(0.50, 0.50) - 1.0).abs() < 1e-5);
        assert!(height_scale_factor(0.05, 0.54) < 0.92);
        assert!(height_scale_factor(0.95, 0.50) > 1.08);

        let mut rec = MpfbCharacterRecipe::default_female();
        let baked_macro = [0.0, 0.45, 0.48, 0.43, 0.52, 0.50, 0.50, 0.65];
        let raw = build_test_bank_bytes(
            baked_macro,
            [0.85, 0.10, 0.05],
            &[],
            &[("macro:age:min", 0, 0.001, &[])],
        );
        let bank = MpfbMorphBank::from_bytes(&raw).unwrap();
        // Values below AGE_MIN clamp cleanly to weight 1.0
        rec.macro_vals.age = 0.0;
        let w = bank.compute_channel_weights(&rec);
        assert_eq!(w.len(), 1);
        assert!((w[0].1 - 1.0).abs() < 1e-5);
        // Midpoint between AGE_MIN and neutral yields weight 0.5
        rec.macro_vals.age = (AGE_MIN + 0.45) * 0.5;
        let w = bank.compute_channel_weights(&rec);
        assert!((w[0].1 - 0.5).abs() < 1e-5);
    }
}

#[cfg(test)]
mod mhr_benchmarks_and_button_tests {
    use super::*;

    fn find_mhr_mod_dir() -> Option<PathBuf> {
        for cand in [
            PathBuf::from("tools/mpfb_mannequin/work_mpfb/mod_mhr_character"),
            PathBuf::from("../../tools/mpfb_mannequin/work_mpfb/mod_mhr_character"),
        ] {
            if cand.join("mhr_manifest.json").is_file() {
                return Some(cand);
            }
        }
        None
    }

    #[test]
    fn exhaustive_mpfb_buttons_sliders_swatches_chest_fit_and_zero_blender() {
        let mut cs = CharacterState::new(
            vfs::Game::Kotor1,
            kjk_game::viewer::CharacterPreviewSpec {
                appearance: Some(4),
                ..Default::default()
            },
            "neutral".into(),
            [0.0; 3],
            0.0,
        );
        cs.mpfb.live.mhr_instant_mode = true;
        assert!(cs.mpfb.active_female);

        // 1. Test ALL 8 macro + 3 ancestry sliders
        for (k, v) in [
            ("gender", "0.35"),
            ("age", "0.72"),
            ("muscle", "0.88"),
            ("weight", "0.61"),
            ("proportions", "0.75"),
            ("height", "0.82"),
            ("cupsize", "0.70"),
            ("firmness", "0.80"),
            ("race.caucasian", "0.50"),
            ("race.asian", "0.30"),
            ("race.african", "0.20"),
        ] {
            let reply = handle_mpfb_command(&["mpfb", "set", k, v], &mut cs);
            assert!(reply.starts_with("ok:"), "macro {k} failed: {reply}");
            assert!(
                cs.mpfb.dirty_since.is_none(),
                "MHR macro must NEVER schedule Blender"
            );
            assert!(cs.mpfb.live.live_morph_dirty);
        }
        let rsum = cs.mpfb.active_recipe().macro_vals.race.caucasian
            + cs.mpfb.active_recipe().macro_vals.race.asian
            + cs.mpfb.active_recipe().macro_vals.race.african;
        assert!((rsum - 1.0).abs() < 1e-4);

        // 2. Test ALL 34 curated Face & Body bipolar sliders (both + and - extremes)
        assert_eq!(CURATED_SLIDERS.len(), 34);
        for def in CURATED_SLIDERS {
            let r_pos = handle_mpfb_command(&["mpfb", "target", def.id, "0.75"], &mut cs);
            assert!(
                r_pos.starts_with("ok:"),
                "slider +{} failed: {r_pos}",
                def.id
            );
            assert!((cs.mpfb.active_recipe().bipolar_targets[def.id] - 0.75).abs() < 1e-4);
            let r_neg = handle_mpfb_command(&["mpfb", "target", def.id, "-0.60"], &mut cs);
            assert!(
                r_neg.starts_with("ok:"),
                "slider -{} failed: {r_neg}",
                def.id
            );
            assert!((cs.mpfb.active_recipe().bipolar_targets[def.id] + 0.60).abs() < 1e-4);
            assert!(cs.mpfb.dirty_since.is_none());
        }

        // 3. Test Underwear toggle (`athletic` <-> `none`) + automatic Female ChestFit sync + ZERO Blender
        let r_none = handle_mpfb_command(&["mpfb", "underwear", "none"], &mut cs);
        assert!(r_none.starts_with("ok:"), "{r_none}");
        assert_eq!(cs.mpfb.active_recipe().appearance.underwear, "none");
        assert_eq!(cs.mpfb.active_recipe().appearance.chest_fit, "natural");
        assert!(cs.mpfb.live.underwear_vis_dirty);
        assert!(
            cs.mpfb.dirty_since.is_none(),
            "MHR underwear toggle must NEVER schedule Blender"
        );

        // 4. Test ALL 5 underwear swatches + invalid rejection
        for &(id, _, _) in UNDERWEAR_COLORS {
            let r = handle_mpfb_command(&["mpfb", "underwear", "athletic", id], &mut cs);
            assert!(r.starts_with("ok:"), "swatch {id} failed: {r}");
            assert_eq!(cs.mpfb.active_recipe().appearance.underwear, "athletic");
            assert_eq!(cs.mpfb.active_recipe().appearance.underwear_color, id);
            assert_eq!(cs.mpfb.active_recipe().appearance.chest_fit, "supported");
            assert_eq!(cs.mpfb.live.pending_swatch_color.as_deref(), Some(id));
            assert!(cs.mpfb.dirty_since.is_none());
        }
        assert!(
            !handle_mpfb_command(&["mpfb", "underwear", "athletic", "invalid"], &mut cs)
                .starts_with("ok:")
        );

        // 5. Test ALL 3 ChestFit modes + invalid rejection
        for &(mode, _) in CHEST_FIT_MODES {
            let r = handle_mpfb_command(&["mpfb", "chest_fit", mode], &mut cs);
            assert!(r.starts_with("ok:"), "chest_fit {mode} failed: {r}");
            assert_eq!(cs.mpfb.active_recipe().appearance.chest_fit, mode);
            assert!(cs.mpfb.dirty_since.is_none());
        }
        assert!(!handle_mpfb_command(&["mpfb", "chest_fit", "bogus"], &mut cs).starts_with("ok:"));

        // 6. Test ALL 4 live GPU skin shader sliders + ZERO Blender
        for (field, val) in [
            ("warmth", "0.45"),
            ("sss", "0.80"),
            ("oil", "0.65"),
            ("micro", "0.50"),
        ] {
            cs.mpfb.live.skin_shader_dirty = false;
            let r = handle_mpfb_command(&["mpfb", "skin", field, val], &mut cs);
            assert!(r.starts_with("ok:"), "skin {field} failed: {r}");
            assert!(cs.mpfb.live.skin_shader_dirty);
            assert!(cs.mpfb.dirty_since.is_none());
        }
        assert!(
            !handle_mpfb_command(&["mpfb", "skin", "unknown", "0.5"], &mut cs).starts_with("ok:")
        );

        // 7. Test Save -> Reset -> Load JSON recipe round-trip with ZERO Blender
        let tmp_recipe = std::env::temp_dir().join("kjk_mhr_test_recipe.json");
        let tmp_str = tmp_recipe.to_string_lossy().into_owned();
        let r_save = handle_mpfb_command(&["mpfb", "save", &tmp_str], &mut cs);
        assert!(r_save.starts_with("ok:"), "{r_save}");

        let r_reset = handle_mpfb_command(&["mpfb", "reset"], &mut cs);
        assert!(r_reset.starts_with("ok:"), "{r_reset}");
        let def_f = MpfbCharacterRecipe::default_female();
        assert!((cs.mpfb.active_recipe().macro_vals.muscle - def_f.macro_vals.muscle).abs() < 1e-5);
        assert!(cs.mpfb.active_recipe().bipolar_targets.is_empty());
        assert_eq!(cs.mpfb.active_recipe().appearance.underwear, "athletic");
        assert_eq!(
            cs.mpfb.active_recipe().appearance.underwear_color,
            "charcoal"
        );
        assert_eq!(cs.mpfb.active_recipe().appearance.chest_fit, "supported");
        assert!((cs.mpfb.active_recipe().appearance.skin_warmth - 0.0).abs() < 1e-5);
        assert!(cs.mpfb.dirty_since.is_none());

        let r_load = handle_mpfb_command(&["mpfb", "load", &tmp_str], &mut cs);
        assert!(r_load.starts_with("ok:"), "{r_load}");
        assert!((cs.mpfb.active_recipe().macro_vals.muscle - 0.88).abs() < 1e-4);
        assert_eq!(
            cs.mpfb.active_recipe().appearance.underwear_color,
            "burgundy"
        );
        assert_eq!(cs.mpfb.active_recipe().appearance.chest_fit, "compressed");
        assert!((cs.mpfb.active_recipe().appearance.skin_warmth - 0.45).abs() < 1e-4);
        assert!(cs.mpfb.dirty_since.is_none());
        let _ = std::fs::remove_file(&tmp_recipe);

        // 8. Test Male <-> Female appearance sync (both 4/6 and 122/167)
        cs.mpfb.sync_active_from_appearance(6);
        assert!(!cs.mpfb.active_female);
        assert_eq!(cs.mpfb.active_recipe().prefix, "mpfbm");
        cs.mpfb.sync_active_from_appearance(122);
        assert!(cs.mpfb.active_female);
        assert_eq!(cs.mpfb.active_recipe().prefix, "mpfbf");
        cs.mpfb.sync_active_from_appearance(167);
        assert!(!cs.mpfb.active_female);
        cs.mpfb.sync_active_from_appearance(4);
        assert!(cs.mpfb.active_female);

        // 9. Test `status`, `apply`, `bake` in MHR mode never spawn Blender
        assert!(handle_mpfb_command(&["mpfb", "status"], &mut cs).starts_with("ok:"));
        assert!(handle_mpfb_command(&["mpfb", "apply"], &mut cs).starts_with("ok:"));
        assert!(handle_mpfb_command(&["mpfb", "bake"], &mut cs).starts_with("ok:"));
        assert!(cs.mpfb.pending_build.is_none());
    }

    #[test]
    fn the_blender_worker_leaves_mods_of_others_alone() {
        let root = std::env::temp_dir().join(format!("kjk_worker_mods_{}", std::process::id()));
        let finished = root.join("my_characters");
        let own = root.join("old_mannequin");
        std::fs::create_dir_all(finished.join("override")).unwrap();
        std::fs::create_dir_all(own.join("mpfb_morphs")).unwrap();
        assert!(!worker_may_write(&finished));
        assert!(worker_may_write(&own));
        assert!(worker_may_write(&root.join("mod_mpfb_mannequin")));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn benchmark_real_mhr_morph_banks_submillisecond() {
        let Some(mod_dir) = find_mhr_mod_dir() else {
            eprintln!("[bench] skipping: mod_mhr_character not found");
            return;
        };

        for (prefix, is_female) in [("mpfbf", true), ("mpfbm", false)] {
            let bank_path = mod_dir.join("mpfb_morphs").join(format!("{prefix}.mpfbm"));
            assert!(bank_path.is_file(), "missing {}", bank_path.display());

            // 1. Load & parse benchmark
            let t_load = Instant::now();
            let bytes = std::fs::read(&bank_path).unwrap();
            let bank = MpfbMorphBank::from_bytes(&bytes).unwrap();
            let load_ms = t_load.elapsed().as_secs_f64() * 1000.0;

            assert_eq!(bank.prefix, prefix);
            assert!(bank.meshes.len() >= 5);
            assert!(bank.channel_list.len() >= 80);

            // Prepare realistic scratch buffers matching real visible MHR meshes (clothed + underwear + head)
            let visible_indices: Vec<usize> = bank
                .meshes
                .iter()
                .enumerate()
                .filter(|(_, m)| !m.node_name.to_ascii_lowercase().contains("bare"))
                .map(|(i, _)| i)
                .collect();
            let bases_p: Vec<Vec<[f32; 3]>> = visible_indices
                .iter()
                .map(|&mi| vec![[0.0, 0.0, 0.0]; bank.meshes[mi].vert_count as usize])
                .collect();
            let bases_n: Vec<Vec<[f32; 3]>> = visible_indices
                .iter()
                .map(|&mi| vec![[0.0, 0.0, 1.0]; bank.meshes[mi].vert_count as usize])
                .collect();
            let mut out_p = bases_p.clone();
            let mut out_n = bases_n.clone();
            let mut marks: Vec<Vec<u32>> = vec![Vec::new(); visible_indices.len()];
            let mut stamps: Vec<u32> = vec![0; visible_indices.len()];
            let mut touched: Vec<Vec<u32>> = vec![Vec::with_capacity(2048); visible_indices.len()];
            let mut weights = Vec::with_capacity(64);

            // Scenario A: Single Face Slider drag (e.g. cheekbones = 0.8)
            let mut rec_face = if is_female {
                MpfbCharacterRecipe::default_female()
            } else {
                MpfbCharacterRecipe::default_male()
            };
            rec_face.bipolar_targets.insert("cheekbones".into(), 0.8);

            // Scenario B: Single Body Macro drag (muscle = 0.95)
            let mut rec_body = if is_female {
                MpfbCharacterRecipe::default_female()
            } else {
                MpfbCharacterRecipe::default_male()
            };
            rec_body.macro_vals.muscle = 0.95;

            // Scenario C: Extreme ALL-SLIDERS stress (6 macros + race + 20 face/body bipolars + chest_fit!)
            let mut rec_all = if is_female {
                MpfbCharacterRecipe::default_female()
            } else {
                MpfbCharacterRecipe::default_male()
            };
            rec_all.macro_vals.muscle = 0.95;
            rec_all.macro_vals.weight = 0.78;
            rec_all.macro_vals.proportions = 0.82;
            rec_all.macro_vals.age = 0.72;
            if is_female {
                rec_all.macro_vals.cupsize = 0.85;
                rec_all.macro_vals.firmness = 0.90;
                rec_all.appearance.chest_fit = "compressed".into();
            }
            for (idx, def) in CURATED_SLIDERS.iter().enumerate() {
                rec_all
                    .bipolar_targets
                    .insert(def.id.into(), if idx % 2 == 0 { 0.85 } else { -0.70 });
            }

            let mut run_bench = |label: &str,
                                 rec: &MpfbCharacterRecipe,
                                 iters: usize|
             -> (f64, f64, usize) {
                let mut samples = Vec::with_capacity(iters);
                let mut ch_count = 0usize;
                // Warmup 20 iters
                for _ in 0..20 {
                    bank.compute_channel_weights_into(rec, &mut weights);
                    for (k, &mi) in visible_indices.iter().enumerate() {
                        apply_channel_deltas_to_mesh_fast(
                            &bases_p[k],
                            &bases_n[k],
                            &mut out_p[k],
                            &mut out_n[k],
                            &mut marks[k],
                            &mut stamps[k],
                            &mut touched[k],
                            &bank,
                            mi,
                            &weights,
                        );
                    }
                }
                for _ in 0..iters {
                    let t0 = Instant::now();
                    bank.compute_channel_weights_into(rec, &mut weights);
                    ch_count = weights.len();
                    for (k, &mi) in visible_indices.iter().enumerate() {
                        apply_channel_deltas_to_mesh_fast(
                            &bases_p[k],
                            &bases_n[k],
                            &mut out_p[k],
                            &mut out_n[k],
                            &mut marks[k],
                            &mut stamps[k],
                            &mut touched[k],
                            &bank,
                            mi,
                            &weights,
                        );
                    }
                    samples.push(t0.elapsed().as_secs_f64() * 1000.0);
                }
                samples.sort_by(|a, b| a.total_cmp(b));
                let p50 = samples[samples.len() / 2];
                let p99 = samples[(samples.len() * 99) / 100];
                eprintln!(
                    "[MHR_BENCH] {prefix} | {label:18} | ch={ch_count:2} | p50={p50:.3} ms | p99={p99:.3} ms ({:.0} Hz)",
                    1000.0 / p50.max(1e-6)
                );
                // Prevent dead-code elimination
                let _ = bases_p[0][0][0] + out_p[0][0][0] + bases_n[0][0][0] + out_n[0][0][0];
                (p50, p99, ch_count)
            };

            eprintln!(
                "[MHR_BENCH] {prefix} | load_bank          | size={:.2} MB | load={load_ms:.2} ms",
                bytes.len() as f64 / (1024.0 * 1024.0)
            );
            let (face_p50, _, _) = run_bench("single_face_drag", &rec_face, 500);
            let (body_p50, _, _) = run_bench("single_body_drag", &rec_body, 500);
            let (all_p50, _, all_ch) = run_bench("all_40+_sliders", &rec_all, 300);

            assert!(all_ch >= 38, "expected >=38 active channels, got {all_ch}");
            // Assert sub-millisecond performance on release builds!
            #[cfg(not(debug_assertions))]
            {
                assert!(
                    face_p50 < 0.5,
                    "{prefix} face drag too slow: {face_p50:.3} ms"
                );
                assert!(
                    body_p50 < 1.0,
                    "{prefix} body drag too slow: {body_p50:.3} ms"
                );
                assert!(
                    all_p50 < 2.0,
                    "{prefix} all-sliders too slow: {all_p50:.3} ms"
                );
            }
            let _ = (face_p50, body_p50, all_p50);
        }
    }

    #[test]
    fn morph_normal_mesh_rotates_interior_welds_uv_seams_and_preserves_boundaries() {
        use bevy::asset::RenderAssetUsages;
        use bevy::mesh::PrimitiveTopology;

        // 2x2 quad grid (9 unique positions, 8 triangles). Duplicate center vertex 4 as
        // vertex 9 to simulate a UV seam split right through the interior!
        let mut base_pos = Vec::new();
        for y in 0..3 {
            for x in 0..3 {
                base_pos.push([x as f32 - 1.0, y as f32 - 1.0, 0.0]);
            }
        }
        base_pos.push([0.0, 0.0, 0.0]); // vertex 9 = UV-seam duplicate of center vertex 4
        let base_nrm = vec![[0.0, 0.0, 1.0]; 10];
        let indices: Vec<u32> = vec![
            0, 1, 4, 0, 4, 3, // bottom-left quad (uses center 4)
            1, 2, 5, 1, 5, 9, // bottom-right quad (uses UV-seam dup 9)
            3, 4, 7, 3, 7, 6, // top-left quad (uses center 4)
            9, 5, 8, 9, 8, 7, // top-right quad (uses UV-seam dup 9)
        ];

        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        );
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, base_pos.clone());
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, base_nrm.clone());
        mesh.insert_indices(Indices::U32(indices));

        let mut nm = MorphNormalMesh::from_mesh(&mesh, &base_pos).expect("valid mesh");
        // Vertices 4 and 9 must weld together and NOT be marked boundary.
        assert_eq!(nm.weld_of[4], nm.weld_of[9]);
        assert!(!nm.is_boundary_weld[nm.weld_of[4] as usize]);
        // Outer perimeter vertices (e.g. 0, 1, 2) must be marked boundary.
        assert!(nm.is_boundary_weld[nm.weld_of[0] as usize]);
        assert!(nm.is_boundary_weld[nm.weld_of[1] as usize]);

        // Tilt the entire top row (y=1) forward in +Z so the surface faces downward (-Y, +Z),
        // and place a distinct sentinel normal on boundary vertex 0 to verify preservation.
        let mut morphed_pos = base_pos.clone();
        morphed_pos[6][2] = 0.5;
        morphed_pos[7][2] = 0.5;
        morphed_pos[8][2] = 0.5;

        let mut out_nrm = base_nrm.clone();
        out_nrm[0] = [0.2, 0.3, 0.9327379]; // simulated pre-cut .mpfbm boundary normal
        nm.recompute_into(&base_nrm, &morphed_pos, &mut out_nrm);

        // Interior center + its UV-seam duplicate must match identically and tilt smoothly (-Y, +Z).
        assert_eq!(out_nrm[4], out_nrm[9]);
        assert!(
            out_nrm[4][1] < -0.15,
            "expected downward tilt, got {:?}",
            out_nrm[4]
        );
        assert!(
            out_nrm[4][2] > 0.85,
            "expected forward-facing normal, got {:?}",
            out_nrm[4]
        );
        // Boundary vertex keeps its pre-cut `.mpfbm` normal untouched!
        assert_eq!(out_nrm[0], [0.2, 0.3, 0.9327379]);
    }
}
