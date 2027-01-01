//! `.char.toml` character recipes, `.kjkequip.toml` equipment manifests,
//! bounded parametric controls, named presets, and the 8-swatch shared crowd skin palette.

use std::fmt::Write as _;

use serde::{Deserialize, Serialize};
use toml_edit::DocumentMut;

/// Shared crowd skin tone swatch (`0..8`) so 20+ crowd NPCs reuse a compact
/// shared skin texture palette instead of allocating 20 unique 2K skin atlases.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkinSwatch {
    FairPorcelain,
    FairWarm,
    LightOlive,
    WarmTan,
    GoldenBrown,
    Chestnut,
    DeepEspresso,
    PaleSpacer,
}

impl SkinSwatch {
    pub const ALL: [SkinSwatch; 8] = [
        SkinSwatch::FairPorcelain,
        SkinSwatch::FairWarm,
        SkinSwatch::LightOlive,
        SkinSwatch::WarmTan,
        SkinSwatch::GoldenBrown,
        SkinSwatch::Chestnut,
        SkinSwatch::DeepEspresso,
        SkinSwatch::PaleSpacer,
    ];

    pub fn name(self) -> &'static str {
        match self {
            SkinSwatch::FairPorcelain => "fair_porcelain",
            SkinSwatch::FairWarm => "fair_warm",
            SkinSwatch::LightOlive => "light_olive",
            SkinSwatch::WarmTan => "warm_tan",
            SkinSwatch::GoldenBrown => "golden_brown",
            SkinSwatch::Chestnut => "chestnut",
            SkinSwatch::DeepEspresso => "deep_espresso",
            SkinSwatch::PaleSpacer => "pale_spacer",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "fair_porcelain" | "porcelain" => Ok(SkinSwatch::FairPorcelain),
            "fair_warm" | "fair" => Ok(SkinSwatch::FairWarm),
            "light_olive" | "olive" => Ok(SkinSwatch::LightOlive),
            "warm_tan" | "tan" => Ok(SkinSwatch::WarmTan),
            "golden_brown" | "golden" => Ok(SkinSwatch::GoldenBrown),
            "chestnut" | "brown" => Ok(SkinSwatch::Chestnut),
            "deep_espresso" | "deep" => Ok(SkinSwatch::DeepEspresso),
            "pale_spacer" | "pale" => Ok(SkinSwatch::PaleSpacer),
            other => Err(format!("unknown skin swatch {other:?}")),
        }
    }

    /// Short `<= 12`-char shared crowd texture stem (`c_skn_01`..`c_skn_08`),
    /// leaving room for `_n` (10 chars) and `_rm` (11 chars) within Odyssey's 16-char ResRef limit.
    pub fn shared_texture_stem(self) -> &'static str {
        match self {
            SkinSwatch::FairPorcelain => "c_skn_01",
            SkinSwatch::FairWarm => "c_skn_02",
            SkinSwatch::LightOlive => "c_skn_03",
            SkinSwatch::WarmTan => "c_skn_04",
            SkinSwatch::GoldenBrown => "c_skn_05",
            SkinSwatch::Chestnut => "c_skn_06",
            SkinSwatch::DeepEspresso => "c_skn_07",
            SkinSwatch::PaleSpacer => "c_skn_08",
        }
    }

    /// Base sRGB `[0..1]` epidermis albedo for this swatch.
    pub fn base_rgb(self) -> [f32; 3] {
        match self {
            SkinSwatch::FairPorcelain => [0.785, 0.630, 0.540],
            SkinSwatch::FairWarm => [0.775, 0.600, 0.490],
            SkinSwatch::LightOlive => [0.735, 0.575, 0.440],
            SkinSwatch::WarmTan => [0.680, 0.495, 0.368],
            SkinSwatch::GoldenBrown => [0.570, 0.388, 0.275],
            SkinSwatch::Chestnut => [0.445, 0.285, 0.195],
            SkinSwatch::DeepEspresso => [0.305, 0.195, 0.145],
            SkinSwatch::PaleSpacer => [0.745, 0.635, 0.585],
        }
    }
}

/// Hair visibility / tuck mode under hoods and helmets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HairMode {
    #[default]
    Full,
    UnderHood,
    Hidden,
}

impl HairMode {
    pub fn name(self) -> &'static str {
        match self {
            HairMode::Full => "full",
            HairMode::UnderHood => "under_hood",
            HairMode::Hidden => "hidden",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "full" => Ok(HairMode::Full),
            "under_hood" | "hood" | "tucked" => Ok(HairMode::UnderHood),
            "hidden" | "none" | "helmet" => Ok(HairMode::Hidden),
            other => Err(format!(
                "unknown hair_mode {other:?} (expected full, under_hood, hidden)"
            )),
        }
    }
}

/// Starter kit hairstyle preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HairStyle {
    #[default]
    Ponytail,
    ShortCrop,
    Bob,
    Buzz,
}

impl HairStyle {
    pub fn name(self) -> &'static str {
        match self {
            HairStyle::Ponytail => "ponytail",
            HairStyle::ShortCrop => "short_crop",
            HairStyle::Bob => "bob",
            HairStyle::Buzz => "buzz",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "ponytail" | "bastila" => Ok(HairStyle::Ponytail),
            "short_crop" | "short" | "crop" => Ok(HairStyle::ShortCrop),
            "bob" => Ok(HairStyle::Bob),
            "buzz" | "shaved" => Ok(HairStyle::Buzz),
            other => Err(format!(
                "unknown hair_style {other:?} (expected ponytail, short_crop, bob, buzz)"
            )),
        }
    }
}

/// Starter kit eye color preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EyeColor {
    #[default]
    HazelAmber,
    SteelBlue,
    EmeraldGreen,
    WarmBrown,
    SithGold,
}

impl EyeColor {
    pub fn name(self) -> &'static str {
        match self {
            EyeColor::HazelAmber => "hazel_amber",
            EyeColor::SteelBlue => "steel_blue",
            EyeColor::EmeraldGreen => "emerald_green",
            EyeColor::WarmBrown => "warm_brown",
            EyeColor::SithGold => "sith_gold",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "hazel_amber" | "hazel" => Ok(EyeColor::HazelAmber),
            "steel_blue" | "blue" => Ok(EyeColor::SteelBlue),
            "emerald_green" | "green" => Ok(EyeColor::EmeraldGreen),
            "warm_brown" | "brown" => Ok(EyeColor::WarmBrown),
            "sith_gold" | "gold" | "amber" => Ok(EyeColor::SithGold),
            other => Err(format!("unknown eye_color {other:?}")),
        }
    }

    pub fn iris_inner_mid_outer(self) -> ([f32; 3], [f32; 3], [f32; 3]) {
        match self {
            EyeColor::HazelAmber => ([0.62, 0.44, 0.16], [0.36, 0.34, 0.18], [0.14, 0.13, 0.09]),
            EyeColor::SteelBlue => ([0.52, 0.68, 0.80], [0.24, 0.42, 0.60], [0.09, 0.16, 0.26]),
            EyeColor::EmeraldGreen => ([0.54, 0.64, 0.24], [0.20, 0.44, 0.26], [0.08, 0.18, 0.12]),
            EyeColor::WarmBrown => ([0.44, 0.26, 0.12], [0.28, 0.16, 0.08], [0.11, 0.07, 0.05]),
            EyeColor::SithGold => ([0.92, 0.66, 0.10], [0.76, 0.34, 0.06], [0.26, 0.07, 0.03]),
        }
    }
}

/// Complete parametric character recipe (`.char.toml`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CharacterRecipe {
    /// Output head model stem (<= 11 chars recommended for automatic `_lod1`/`_lod2`, max 16).
    pub name: String,
    /// Target game (`"k1"` or `"tsl"`).
    pub game: String,
    /// Overall body height multiplier (`-1.0..=1.0`, maps to `0.90..=1.10`).
    pub height: f32,
    /// Overall body build / weight (`-1.0..=1.0`, slim to heavy).
    pub build: f32,
    /// Shoulder/chest athletic taper (`-1.0..=1.0`).
    pub athletic: f32,
    /// Facial jaw/cheek femininity (`-1.0..=1.0`, masculine to feminine).
    pub jaw_softness: f32,
    /// Cheekbone prominence (`-1.0..=1.0`).
    pub cheekbones: f32,
    /// Nose bridge/width refinement (`-1.0..=1.0`).
    pub nose_shape: f32,
    /// Brow ridge softness (`-1.0..=1.0`).
    pub brow_softness: f32,
    /// Shared crowd skin tone swatch.
    pub skin_swatch: SkinSwatch,
    /// When `true`, bind to shared palette texture (`c_skn_01`..`c_skn_08`) for low crowd VRAM.
    pub use_shared_skin_palette: bool,
    /// Eye color preset.
    pub eye_color: EyeColor,
    /// Hair style preset.
    pub hair_style: HairStyle,
    /// Hair visibility/tuck mode.
    pub hair_mode: HairMode,
    /// Hair tint RGB `[0..1]`.
    pub hair_rgb: [f32; 3],
    /// Facial beard/stubble strength (`0.0..=1.0`).
    pub beard: f32,
    /// Optional explicit texture resolution for generated skin maps (`512`, `1024`, or `2048`).
    pub texture_size: u32,
    /// Master soft-body physics intensity multiplier (`0.0` off .. `1.0` natural .. `1.5` expressive).
    #[serde(default = "default_physics_scale")]
    pub soft_body_physics: f32,
    /// Per-region breast soft-body physics multiplier (`0.0..=1.5`).
    #[serde(default = "default_physics_scale")]
    pub breast_physics: f32,
    /// Per-region glute soft-body physics multiplier (`0.0..=1.5`).
    #[serde(default = "default_physics_scale")]
    pub glute_physics: f32,
}

fn default_physics_scale() -> f32 {
    1.0
}

impl Default for CharacterRecipe {
    fn default() -> Self {
        Self::preset("athletic").expect("athletic preset exists")
    }
}

/// Descriptor for one bounded parametric control exposed by `kjk char controls` & Studio `char controls`.
#[derive(Debug, Clone, Serialize)]
pub struct ControlSpec {
    pub name: &'static str,
    pub kind: &'static str,
    pub min: Option<f32>,
    pub max: Option<f32>,
    pub choices: &'static [&'static str],
    pub description: &'static str,
}

impl CharacterRecipe {
    pub const PRESET_NAMES: &'static [&'static str] =
        &["slim", "athletic", "broad", "stocky", "heavy", "bastila"];

    /// Returns the schema of all bounded controls accepted by `set_control`.
    pub fn control_specs() -> Vec<ControlSpec> {
        vec![
            ControlSpec {
                name: "height",
                kind: "float",
                min: Some(-1.0),
                max: Some(1.0),
                choices: &[],
                description: "Body height offset (-1.0 short to +1.0 tall)",
            },
            ControlSpec {
                name: "build",
                kind: "float",
                min: Some(-1.0),
                max: Some(1.0),
                choices: &[],
                description: "Body build/mass (-1.0 slim to +1.0 heavy)",
            },
            ControlSpec {
                name: "athletic",
                kind: "float",
                min: Some(-1.0),
                max: Some(1.0),
                choices: &[],
                description: "Shoulder/torso muscular taper (-1.0 to +1.0)",
            },
            ControlSpec {
                name: "jaw_softness",
                kind: "float",
                min: Some(-1.0),
                max: Some(1.0),
                choices: &[],
                description: "Jawline contour (-1.0 square/broad to +1.0 soft/oval)",
            },
            ControlSpec {
                name: "cheekbones",
                kind: "float",
                min: Some(-1.0),
                max: Some(1.0),
                choices: &[],
                description: "Cheekbone prominence (-1.0 to +1.0)",
            },
            ControlSpec {
                name: "nose_shape",
                kind: "float",
                min: Some(-1.0),
                max: Some(1.0),
                choices: &[],
                description: "Nose width & bridge refinement (-1.0 to +1.0)",
            },
            ControlSpec {
                name: "brow_softness",
                kind: "float",
                min: Some(-1.0),
                max: Some(1.0),
                choices: &[],
                description: "Brow ridge depth (-1.0 heavy to +1.0 soft)",
            },
            ControlSpec {
                name: "beard",
                kind: "float",
                min: Some(0.0),
                max: Some(1.0),
                choices: &[],
                description: "Facial stubble/beard density (0.0 clean to 1.0 full)",
            },
            ControlSpec {
                name: "skin_swatch",
                kind: "enum",
                min: None,
                max: None,
                choices: &[
                    "fair_porcelain",
                    "fair_warm",
                    "light_olive",
                    "warm_tan",
                    "golden_brown",
                    "chestnut",
                    "deep_espresso",
                    "pale_spacer",
                ],
                description: "Shared 8-swatch crowd skin palette",
            },
            ControlSpec {
                name: "eye_color",
                kind: "enum",
                min: None,
                max: None,
                choices: &[
                    "hazel_amber",
                    "steel_blue",
                    "emerald_green",
                    "warm_brown",
                    "sith_gold",
                ],
                description: "Iris color preset",
            },
            ControlSpec {
                name: "hair_style",
                kind: "enum",
                min: None,
                max: None,
                choices: &["ponytail", "short_crop", "bob", "buzz"],
                description: "Starter kit hairstyle",
            },
            ControlSpec {
                name: "hair_mode",
                kind: "enum",
                min: None,
                max: None,
                choices: &["full", "under_hood", "hidden"],
                description: "Hair tuck mode under hoods/helmets",
            },
            ControlSpec {
                name: "use_shared_skin_palette",
                kind: "bool",
                min: None,
                max: None,
                choices: &["true", "false"],
                description: "Share crowd skin texture stem across NPCs",
            },
            ControlSpec {
                name: "soft_body_physics",
                kind: "float",
                min: Some(0.0),
                max: Some(1.5),
                choices: &[],
                description: "Master soft-body physics intensity (0.0 off, 0.55 subtle, 1.0 natural, 1.35 expressive)",
            },
            ControlSpec {
                name: "breast_physics",
                kind: "float",
                min: Some(0.0),
                max: Some(1.5),
                choices: &[],
                description: "Breast soft-body physics multiplier (0.0 off to 1.5)",
            },
            ControlSpec {
                name: "glute_physics",
                kind: "float",
                min: Some(0.0),
                max: Some(1.5),
                choices: &[],
                description: "Glute soft-body physics multiplier (0.0 off to 1.5)",
            },
        ]
    }

    /// Named archetype presets (used for the 5-body equipment proof slice + Bastila hero).
    pub fn preset(name: &str) -> Result<Self, String> {
        let base = Self {
            name: "p_bastilah".to_string(),
            game: "k1".to_string(),
            height: 0.0,
            build: 0.0,
            athletic: 0.2,
            jaw_softness: 0.45,
            cheekbones: 0.55,
            nose_shape: 0.35,
            brow_softness: 0.40,
            skin_swatch: SkinSwatch::FairWarm,
            use_shared_skin_palette: true,
            eye_color: EyeColor::HazelAmber,
            hair_style: HairStyle::Ponytail,
            hair_mode: HairMode::Full,
            hair_rgb: [0.215, 0.132, 0.088],
            beard: 0.0,
            texture_size: 1024,
            soft_body_physics: 1.0,
            breast_physics: 1.0,
            glute_physics: 1.0,
        };
        match name.trim().to_ascii_lowercase().as_str() {
            "slim" => Ok(Self {
                name: "c_slim_h".into(),
                height: 0.0,
                build: -0.85,
                athletic: -0.30,
                jaw_softness: 0.65,
                skin_swatch: SkinSwatch::FairPorcelain,
                eye_color: EyeColor::SteelBlue,
                hair_style: HairStyle::Bob,
                ..base
            }),
            "athletic" => Ok(Self {
                name: "c_athl_h".into(),
                height: 0.0,
                build: 0.05,
                athletic: 0.75,
                jaw_softness: 0.15,
                skin_swatch: SkinSwatch::WarmTan,
                eye_color: EyeColor::EmeraldGreen,
                hair_style: HairStyle::ShortCrop,
                ..base
            }),
            "broad" | "tall" => Ok(Self {
                name: "c_brod_h".into(),
                height: 0.0,
                build: 0.35,
                athletic: 0.90,
                jaw_softness: -0.30,
                skin_swatch: SkinSwatch::LightOlive,
                eye_color: EyeColor::HazelAmber,
                hair_style: HairStyle::ShortCrop,
                beard: 0.25,
                ..base
            }),
            "stocky" | "short" => Ok(Self {
                name: "c_stky_h".into(),
                height: 0.0,
                build: 0.55,
                athletic: -0.15,
                jaw_softness: 0.35,
                skin_swatch: SkinSwatch::GoldenBrown,
                eye_color: EyeColor::WarmBrown,
                hair_style: HairStyle::Ponytail,
                ..base
            }),
            "heavy" => Ok(Self {
                name: "c_hevy_h".into(),
                height: 0.0,
                build: 0.90,
                athletic: 0.35,
                jaw_softness: -0.55,
                skin_swatch: SkinSwatch::Chestnut,
                eye_color: EyeColor::WarmBrown,
                hair_style: HairStyle::Buzz,
                beard: 0.65,
                ..base
            }),
            "bastila" => Ok(Self {
                name: "p_bastilah".into(),
                use_shared_skin_palette: false,
                texture_size: 2048,
                ..base
            }),
            other => Err(format!(
                "unknown preset {other:?} (expected one of: {})",
                Self::PRESET_NAMES.join(", ")
            )),
        }
    }

    /// Guarded parameter mutator for `KJK_EDITOR_LINK` (`char set <param> <value>`).
    pub fn set_control(&mut self, param: &str, value: &str) -> Result<String, String> {
        let parse_unit = |lo: f32, hi: f32| -> Result<f32, String> {
            let v: f32 = value
                .trim()
                .parse()
                .map_err(|_| format!("{param} expects a number in {lo}..={hi}, got {value:?}"))?;
            if !v.is_finite() || v < lo || v > hi {
                return Err(format!("{param} must be in {lo}..={hi}, got {v}"));
            }
            Ok(v)
        };
        match param.trim().to_ascii_lowercase().as_str() {
            "height" => self.height = parse_unit(-1.0, 1.0)?,
            "build" => self.build = parse_unit(-1.0, 1.0)?,
            "athletic" => self.athletic = parse_unit(-1.0, 1.0)?,
            "jaw_softness" => self.jaw_softness = parse_unit(-1.0, 1.0)?,
            "cheekbones" => self.cheekbones = parse_unit(-1.0, 1.0)?,
            "nose_shape" => self.nose_shape = parse_unit(-1.0, 1.0)?,
            "brow_softness" => self.brow_softness = parse_unit(-1.0, 1.0)?,
            "beard" => self.beard = parse_unit(0.0, 1.0)?,
            "soft_body_physics" => self.soft_body_physics = parse_unit(0.0, 1.5)?,
            "breast_physics" => self.breast_physics = parse_unit(0.0, 1.5)?,
            "glute_physics" => self.glute_physics = parse_unit(0.0, 1.5)?,
            "skin_swatch" => self.skin_swatch = SkinSwatch::parse(value)?,
            "eye_color" => self.eye_color = EyeColor::parse(value)?,
            "hair_style" => self.hair_style = HairStyle::parse(value)?,
            "hair_mode" => self.hair_mode = HairMode::parse(value)?,
            "use_shared_skin_palette" => {
                self.use_shared_skin_palette = match value.trim().to_ascii_lowercase().as_str() {
                    "true" | "on" | "1" => true,
                    "false" | "off" | "0" => false,
                    _ => return Err(format!("expected true/false, got {value:?}")),
                };
            }
            other => {
                return Err(format!(
                    "unknown character control {other:?}; run `char controls` for valid parameters"
                ));
            }
        }
        Ok(format!("{param} = {value}"))
    }

    /// Converts bounded recipe sliders into MHR `identity_weights` `(index, coeff)` pairs.
    ///
    /// On Track A `.mdl` (`--preserve-skeleton`), vertical limb bone lengths remain
    /// locked to the reference KOTOR skeleton (`0%` limb-length drift), so `height`
    /// is gently bounded to subtle posture/head-aspect variation while `build` and
    /// `athletic` drive full torso/limb girth and shoulder taper.
    pub fn mhr_identity_weights(&self) -> Vec<(usize, f32)> {
        vec![
            (0, self.build.clamp(-1.0, 1.0) * 1.10),
            (1, self.height.clamp(-1.0, 1.0) * 0.15),
            (2, self.athletic.clamp(-1.0, 1.0) * 0.65),
            (20, -self.jaw_softness.clamp(-1.0, 1.0) * 0.45),
            (22, self.cheekbones.clamp(-1.0, 1.0) * 0.45),
            (23, self.brow_softness.clamp(-1.0, 1.0) * 0.42),
            (24, -self.nose_shape.clamp(-1.0, 1.0) * 0.40),
        ]
    }

    /// Computes a deterministic 16-hex-char recipe hash for caching and provenance.
    pub fn recipe_hash(&self) -> String {
        let toml = self.to_toml();
        blake3::hash(toml.as_bytes()).to_hex()[..16].to_string()
    }

    /// Texture stem (`<= 12` chars) used for the head's skin material.
    pub fn skin_texture_stem(&self) -> String {
        if self.use_shared_skin_palette {
            self.skin_swatch.shared_texture_stem().to_string()
        } else if self.name.eq_ignore_ascii_case("p_bastilah") {
            "p_bastilah04".to_string()
        } else {
            let trimmed: String = self
                .name
                .to_ascii_lowercase()
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
                .take(11)
                .collect();
            format!("{trimmed}01")
        }
    }

    pub fn to_toml(&self) -> String {
        let mut s = String::new();
        let _ = writeln!(s, "[character]");
        let _ = writeln!(s, "name = {:?}", self.name);
        let _ = writeln!(s, "game = {:?}", self.game);
        let _ = writeln!(s, "height = {:.6}", self.height);
        let _ = writeln!(s, "build = {:.6}", self.build);
        let _ = writeln!(s, "athletic = {:.6}", self.athletic);
        let _ = writeln!(s, "jaw_softness = {:.6}", self.jaw_softness);
        let _ = writeln!(s, "cheekbones = {:.6}", self.cheekbones);
        let _ = writeln!(s, "nose_shape = {:.6}", self.nose_shape);
        let _ = writeln!(s, "brow_softness = {:.6}", self.brow_softness);
        let _ = writeln!(s, "skin_swatch = {:?}", self.skin_swatch.name());
        let _ = writeln!(
            s,
            "use_shared_skin_palette = {}",
            self.use_shared_skin_palette
        );
        let _ = writeln!(s, "eye_color = {:?}", self.eye_color.name());
        let _ = writeln!(s, "hair_style = {:?}", self.hair_style.name());
        let _ = writeln!(s, "hair_mode = {:?}", self.hair_mode.name());
        let _ = writeln!(
            s,
            "hair_rgb = [{:.6}, {:.6}, {:.6}]",
            self.hair_rgb[0], self.hair_rgb[1], self.hair_rgb[2]
        );
        let _ = writeln!(s, "beard = {:.6}", self.beard);
        let _ = writeln!(s, "texture_size = {}", self.texture_size);
        let _ = writeln!(s, "soft_body_physics = {:.6}", self.soft_body_physics);
        let _ = writeln!(s, "breast_physics = {:.6}", self.breast_physics);
        let _ = writeln!(s, "glute_physics = {:.6}", self.glute_physics);
        s
    }

    pub fn from_toml(text: &str) -> Result<Self, String> {
        const KNOWN_KEYS: &[&str] = &[
            "preset",
            "name",
            "game",
            "height",
            "build",
            "athletic",
            "jaw_softness",
            "cheekbones",
            "nose_shape",
            "brow_softness",
            "beard",
            "skin_swatch",
            "eye_color",
            "hair_style",
            "hair_mode",
            "use_shared_skin_palette",
            "texture_size",
            "hair_rgb",
            "soft_body_physics",
            "breast_physics",
            "glute_physics",
        ];
        let doc = text
            .parse::<DocumentMut>()
            .map_err(|e| format!("parsing .char.toml: {e}"))?;
        let tbl = doc
            .get("character")
            .and_then(|i| i.as_table())
            .ok_or("missing [character] table in .char.toml")?;
        for (k, _) in tbl.iter() {
            if !KNOWN_KEYS.contains(&k) {
                return Err(format!("unknown key {k:?} in [character]"));
            }
        }
        let mut recipe = if let Some(preset) = tbl.get("preset").and_then(|v| v.as_str()) {
            Self::preset(preset)?
        } else {
            Self::default()
        };
        if let Some(v) = tbl.get("name").and_then(|v| v.as_str()) {
            let trimmed = v.trim();
            if trimmed.is_empty()
                || trimmed.len() > 16
                || !trimmed
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_')
            {
                return Err(format!(
                    "character name {trimmed:?} must be 1..=16 ASCII [a-zA-Z0-9_] characters"
                ));
            }
            recipe.name = trimmed.to_string();
        }
        if let Some(v) = tbl.get("game").and_then(|v| v.as_str()) {
            let g = v.trim().to_ascii_lowercase();
            if !matches!(g.as_str(), "k1" | "tsl") {
                return Err(format!("character game {g:?} must be \"k1\" or \"tsl\""));
            }
            recipe.game = g;
        }
        for key in [
            "height",
            "build",
            "athletic",
            "jaw_softness",
            "cheekbones",
            "nose_shape",
            "brow_softness",
            "beard",
            "soft_body_physics",
            "breast_physics",
            "glute_physics",
        ] {
            if let Some(item) = tbl.get(key) {
                let num = item
                    .as_float()
                    .or_else(|| item.as_integer().map(|i| i as f64))
                    .ok_or_else(|| format!("{key} must be a number"))?;
                recipe.set_control(key, &num.to_string())?;
            }
        }
        for key in ["skin_swatch", "eye_color", "hair_style", "hair_mode"] {
            if let Some(v) = tbl.get(key).and_then(|v| v.as_str()) {
                recipe.set_control(key, v)?;
            }
        }
        if let Some(v) = tbl.get("use_shared_skin_palette").and_then(|v| v.as_bool()) {
            recipe.use_shared_skin_palette = v;
        }
        if let Some(v) = tbl.get("texture_size").and_then(|v| v.as_integer()) {
            let sz = v as u32;
            if !matches!(sz, 256 | 512 | 1024 | 2048) {
                return Err(format!(
                    "texture_size must be 256, 512, 1024, or 2048 (got {sz})"
                ));
            }
            recipe.texture_size = sz;
        }
        if let Some(arr) = tbl.get("hair_rgb").and_then(|v| v.as_array()) {
            if arr.len() != 3 {
                return Err("hair_rgb must be an array of 3 numbers in 0..=1".into());
            }
            for (k, val) in arr.iter().enumerate() {
                let f = val
                    .as_float()
                    .or_else(|| val.as_integer().map(|i| i as f64))
                    .ok_or("hair_rgb entries must be numbers")? as f32;
                if !f.is_finite() || !(0.0..=1.0).contains(&f) {
                    return Err(format!("hair_rgb[{k}] must be finite in 0..=1, got {f}"));
                }
                recipe.hair_rgb[k] = f;
            }
        }
        Ok(recipe)
    }
}

/// Anatomical chest compression/support fit state declared by torso garments.
///
/// Precedence across layered garments covering `chest` is strictly by highest rank
/// (`Compressed > Supported > Natural`): a looser outer layer cannot undo a tighter inner layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChestFit {
    /// Bare / unshaped natural chest (rank 0, `jiggle_scale = 1.0`).
    #[default]
    Natural = 0,
    /// Structured tunic / athletic bra / fitted shirt support (rank 1, `jiggle_scale = 0.35`).
    Supported = 1,
    /// Heavy leather / chest-plate / cuirass compression (rank 2, `jiggle_scale = 0.0`).
    Compressed = 2,
}

impl ChestFit {
    #[inline]
    pub const fn rank(self) -> u8 {
        self as u8
    }

    pub const fn name(self) -> &'static str {
        match self {
            ChestFit::Natural => "natural",
            ChestFit::Supported => "supported",
            ChestFit::Compressed => "compressed",
        }
    }

    /// Secondary-motion chest spring multiplier (`1.0` natural, `0.35` supported, `0.0` compressed).
    #[inline]
    pub const fn jiggle_scale(self) -> f32 {
        match self {
            ChestFit::Natural => 1.0,
            ChestFit::Supported => 0.35,
            ChestFit::Compressed => 0.0,
        }
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "natural" => Ok(ChestFit::Natural),
            "supported" => Ok(ChestFit::Supported),
            "compressed" => Ok(ChestFit::Compressed),
            other => Err(format!(
                "unknown chest_fit {other:?} (expected natural, supported, compressed)"
            )),
        }
    }

    /// Resolves the effective chest state across all worn layers covering `chest`:
    /// highest rank wins (`Compressed > Supported > Natural`).
    pub fn resolve_effective(covering_layers: &[ChestFit]) -> ChestFit {
        covering_layers
            .iter()
            .copied()
            .max()
            .unwrap_or(ChestFit::Natural)
    }
}

/// Starter equipment kind for Phase 3 proof slice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EquipKind {
    Robe,
    Armor,
}

impl EquipKind {
    pub fn name(self) -> &'static str {
        match self {
            EquipKind::Robe => "robe",
            EquipKind::Armor => "armor",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "robe" | "jedi_robe" => Ok(EquipKind::Robe),
            "armor" | "republic_armor" | "cuirass" => Ok(EquipKind::Armor),
            other => Err(format!(
                "unknown equip kind {other:?} (expected robe, armor)"
            )),
        }
    }
}

/// `.kjkequip.toml` equipment specification manifest.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EquipManifest {
    /// Output body model stem (<= 11 chars recommended for `_lod1`/`_lod2`, max 16).
    pub name: String,
    /// Game target (`"k1"` or `"tsl"`).
    pub game: String,
    /// Equipment archetype (`"robe"` or `"armor"`).
    pub kind: EquipKind,
    /// Required clearance outside underlying MHR body surface in mm (`>= 2.0`).
    pub clearance_mm: f32,
    /// Hair tuck mode applied when wearing this item (`full`, `under_hood`, `hidden`).
    pub hair_mode: HairMode,
    /// Skirt cylinder flare radius offset (mm) for `robe`.
    pub skirt_flare_mm: f32,
    /// Emit solid watertight limb shells compatible with `ragdoll::slice::slice_mesh`.
    pub dismember_solid: bool,
    /// Diffuse texture stem (`<= 12` chars).
    pub bitmap: String,
    /// Primary cloth/plate tint RGB `[0..1]`.
    pub primary_rgb: [f32; 3],
    /// Secondary trim/accent RGB `[0..1]`.
    pub accent_rgb: [f32; 3],
    /// Chest shape state applied by this garment when covering `chest`.
    #[serde(default)]
    pub chest_fit: ChestFit,
    /// Chest shape variants this garment is fitted to support.
    #[serde(default)]
    pub chest_variants: Vec<ChestFit>,
    /// Wear layer order (`0` = base/underwear, `1` = tunic/mid, `2` = armor/outer).
    #[serde(default)]
    pub layer: u8,
}

impl EquipManifest {
    pub fn starter_jedi_robe(output_name: &str) -> Self {
        Self {
            name: output_name.to_string(),
            game: "k1".to_string(),
            kind: EquipKind::Robe,
            clearance_mm: 4.5,
            hair_mode: HairMode::UnderHood,
            skirt_flare_mm: 52.0,
            dismember_solid: true,
            bitmap: "c_jrobe_01".to_string(),
            primary_rgb: [0.34, 0.24, 0.16],
            accent_rgb: [0.58, 0.48, 0.34],
            chest_fit: ChestFit::Supported,
            chest_variants: vec![ChestFit::Supported, ChestFit::Compressed],
            layer: 1,
        }
    }

    pub fn starter_republic_armor(output_name: &str) -> Self {
        Self {
            name: output_name.to_string(),
            game: "k1".to_string(),
            kind: EquipKind::Armor,
            clearance_mm: 5.5,
            hair_mode: HairMode::Full,
            skirt_flare_mm: 0.0,
            dismember_solid: true,
            bitmap: "c_rarmr_01".to_string(),
            primary_rgb: [0.56, 0.24, 0.14],
            accent_rgb: [0.64, 0.66, 0.68],
            chest_fit: ChestFit::Compressed,
            chest_variants: vec![ChestFit::Compressed],
            layer: 2,
        }
    }

    /// Validates that this garment carries a fitted variant for `effective_chest_fit`.
    pub fn validate_chest_variant(&self, effective: ChestFit) -> Result<(), String> {
        if self.chest_variants.is_empty() || self.chest_variants.contains(&effective) {
            Ok(())
        } else {
            Err(format!(
                "equipment {:?} lacks a fitted chest variant for effective state {:?}",
                self.name,
                effective.name()
            ))
        }
    }

    pub fn to_toml(&self) -> String {
        let mut s = String::new();
        let _ = writeln!(s, "[equipment]");
        let _ = writeln!(s, "name = {:?}", self.name);
        let _ = writeln!(s, "game = {:?}", self.game);
        let _ = writeln!(s, "kind = {:?}", self.kind.name());
        let _ = writeln!(s, "clearance_mm = {:.2}", self.clearance_mm);
        let _ = writeln!(s, "hair_mode = {:?}", self.hair_mode.name());
        let _ = writeln!(s, "skirt_flare_mm = {:.2}", self.skirt_flare_mm);
        let _ = writeln!(s, "dismember_solid = {}", self.dismember_solid);
        let _ = writeln!(s, "bitmap = {:?}", self.bitmap);
        let _ = writeln!(
            s,
            "primary_rgb = [{:.3}, {:.3}, {:.3}]",
            self.primary_rgb[0], self.primary_rgb[1], self.primary_rgb[2]
        );
        let _ = writeln!(
            s,
            "accent_rgb = [{:.3}, {:.3}, {:.3}]",
            self.accent_rgb[0], self.accent_rgb[1], self.accent_rgb[2]
        );
        let _ = writeln!(s, "chest_fit = {:?}", self.chest_fit.name());
        let variants_str: Vec<String> = self
            .chest_variants
            .iter()
            .map(|v| format!("{:?}", v.name()))
            .collect();
        let _ = writeln!(s, "chest_variants = [{}]", variants_str.join(", "));
        let _ = writeln!(s, "layer = {}", self.layer);
        s
    }

    pub fn from_toml(text: &str) -> Result<Self, String> {
        let doc = text
            .parse::<DocumentMut>()
            .map_err(|e| format!("parsing .kjkequip.toml: {e}"))?;
        let tbl = doc
            .get("equipment")
            .and_then(|i| i.as_table())
            .ok_or("missing [equipment] table in .kjkequip.toml")?;
        let kind = tbl
            .get("kind")
            .and_then(|v| v.as_str())
            .map(EquipKind::parse)
            .transpose()?
            .unwrap_or(EquipKind::Robe);
        let name = tbl
            .get("name")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .unwrap_or("p_bastilaba");
        if name.is_empty() || name.len() > 16 {
            return Err(format!("equipment name {name:?} must be 1..=16 chars"));
        }
        let mut m = match kind {
            EquipKind::Robe => Self::starter_jedi_robe(name),
            EquipKind::Armor => Self::starter_republic_armor(name),
        };
        if let Some(v) = tbl.get("game").and_then(|v| v.as_str()) {
            let g = v.trim().to_ascii_lowercase();
            if !matches!(g.as_str(), "k1" | "tsl") {
                return Err(format!("equipment game {g:?} must be \"k1\" or \"tsl\""));
            }
            m.game = g;
        }
        if let Some(v) = tbl
            .get("clearance_mm")
            .and_then(|v| v.as_float().or_else(|| v.as_integer().map(|i| i as f64)))
        {
            m.clearance_mm = (v as f32).clamp(2.0, 40.0);
        }
        if let Some(v) = tbl.get("hair_mode").and_then(|v| v.as_str()) {
            m.hair_mode = HairMode::parse(v)?;
        }
        if let Some(v) = tbl
            .get("skirt_flare_mm")
            .and_then(|v| v.as_float().or_else(|| v.as_integer().map(|i| i as f64)))
        {
            m.skirt_flare_mm = (v as f32).clamp(0.0, 140.0);
        }
        if let Some(v) = tbl.get("dismember_solid").and_then(|v| v.as_bool()) {
            m.dismember_solid = v;
        }
        if let Some(v) = tbl.get("bitmap").and_then(|v| v.as_str()) {
            let trimmed = v.trim();
            if trimmed.is_empty() || trimmed.len() > 13 {
                return Err(format!(
                    "equipment bitmap {trimmed:?} must be 1..=13 chars (for _n/_rm companions)"
                ));
            }
            m.bitmap = trimmed.to_string();
        }
        for (key, dst) in [
            ("primary_rgb", &mut m.primary_rgb),
            ("accent_rgb", &mut m.accent_rgb),
        ] {
            if let Some(arr) = tbl.get(key).and_then(|v| v.as_array())
                && arr.len() == 3
            {
                for (k, val) in arr.iter().enumerate() {
                    if let Some(f) = val
                        .as_float()
                        .or_else(|| val.as_integer().map(|i| i as f64))
                    {
                        dst[k] = (f as f32).clamp(0.0, 1.0);
                    }
                }
            }
        }
        if let Some(v) = tbl.get("chest_fit").and_then(|v| v.as_str()) {
            m.chest_fit = ChestFit::parse(v)?;
        }
        if let Some(arr) = tbl.get("chest_variants").and_then(|v| v.as_array()) {
            let mut vars = Vec::with_capacity(arr.len());
            for item in arr {
                let s = item
                    .as_str()
                    .ok_or("chest_variants entries must be strings")?;
                vars.push(ChestFit::parse(s)?);
            }
            m.chest_variants = vars;
        }
        if let Some(v) = tbl.get("layer").and_then(|v| v.as_integer()) {
            m.layer = v.clamp(0, 15) as u8;
        }
        Ok(m)
    }
}
