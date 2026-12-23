//! Live runtime visual and post-processing settings (`VisualSettings`).
//!
//! Replaces startup-only `OnceLock` environment checks across Phases 1–6 with
//! a single reactive resource driven from `Settings` (`settings.rs`) and
//! optional startup `KJK_*` environment overrides (`EnvOverrides`). Changing a
//! setting updates the extracted render-world `VisualSettings` resource on the
//! next frame without rebuilding pipelines.

use std::sync::OnceLock;

use bevy::prelude::*;
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};

pub use crate::ambient_occlusion::AmbientOcclusion;
pub use crate::render_options::RtDirectMode;

/// Baseline Bevy bloom intensity (`1.00` in `display.bloom`).
pub const BLOOM_BASE: f32 = 0.16;

/// The range of each tunable visual value, shared by the options
/// (`settings.rs`), the `KJK_*` overrides (`EnvOverrides`) and the look
/// files (`AreaVisual`).
pub const EXPOSURE_RANGE: (f32, f32) = (-1.0, 1.0);
/// Raw Bevy `Bloom::intensity`, not the options' multiplier.
pub const BLOOM_RANGE: (f32, f32) = (0.0, 0.30);
/// The reflections', ambient occlusion's and specular's strengths.
pub const STRENGTH_RANGE: (f32, f32) = (0.25, 1.50);
pub const VOLUMETRICS_RANGE: (f32, f32) = (0.0, 2.0);
pub const RT_GI_RANGE: (f32, f32) = (0.0, 3.0);

/// Filmic tonemapping operator (`display.tonemap`, `rolloff.wesl`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TonemapMode {
    #[default]
    AgX,
    AgXPunchy,
    Aces,
    RollOff,
    Off,
}

impl TonemapMode {
    pub fn named(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "agx_punchy" | "punchy" | "1" => Self::AgXPunchy,
            "aces" | "2" => Self::Aces,
            "rolloff" | "3" => Self::RollOff,
            "off" | "original" | "none" | "4" => Self::Off,
            _ => Self::AgX,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::AgX => "agx",
            Self::AgXPunchy => "agx_punchy",
            Self::Aces => "aces",
            Self::RollOff => "rolloff",
            Self::Off => "off",
        }
    }

    pub const fn as_u32(self) -> u32 {
        match self {
            Self::AgX => 0,
            Self::AgXPunchy => 1,
            Self::Aces => 2,
            Self::RollOff => 3,
            Self::Off => 4,
        }
    }
}

/// Screen-space reflection resolution tier (`display.ssr`, `ssr.rs`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SsrQuality {
    Off,
    Half,
    #[default]
    Full,
}

impl SsrQuality {
    pub fn named(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "off" | "0" | "false" => Self::Off,
            "half" | "1" => Self::Half,
            _ => Self::Full,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Half => "half",
            Self::Full => "full",
        }
    }

    pub const fn as_u32(self) -> u32 {
        match self {
            Self::Off => 0,
            Self::Half => 1,
            Self::Full => 2,
        }
    }
}

/// Volumetric light shaft quality tier (`display.volumetrics`, `volumetrics.rs`).
/// The fog grid (`fog_grid.rs`) is coarser at Low and has no beams. At High
/// the chosen lights' beams are cut by shadow maps, and at Ultra every
/// lamp's light in the air is cut by rays (`fog_beams.rs`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VolumetricsQuality {
    Off,
    Low,
    #[default]
    High,
    Ultra,
}

impl VolumetricsQuality {
    pub fn named(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "off" | "0" | "false" => Self::Off,
            "low" | "1" => Self::Low,
            "ultra" | "rt" | "3" => Self::Ultra,
            _ => Self::High,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Low => "low",
            Self::High => "high",
            Self::Ultra => "ultra",
        }
    }

    pub const fn as_u32(self) -> u32 {
        match self {
            Self::Off => 0,
            Self::Low => 1,
            Self::High | Self::Ultra => 2,
        }
    }
}

/// Manual cursor-release key for external overlays such as OptiScaler (`display.overlay_key`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OverlayKey {
    #[default]
    Off,
    Insert,
    Home,
    F11,
}

impl OverlayKey {
    pub fn named(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "insert" => Self::Insert,
            "home" => Self::Home,
            "f11" => Self::F11,
            _ => Self::Off,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Insert => "insert",
            Self::Home => "home",
            Self::F11 => "f11",
        }
    }
}

/// Live reactive visual settings shared between main world and render world.
#[derive(Resource, ExtractResource, Clone, Copy, Debug, PartialEq)]
#[extract_app(bevy::render::RenderApp)]
pub struct VisualSettings {
    pub tonemap: TonemapMode,
    pub bloom_strength: f32,
    pub exposure_bias: f32,
    pub dark_room_light: f32,
    /// No short blindness after a change of light, and no glare (`game_eyes`),
    /// for players who are sensitive to flashes.
    pub reduce_glare: bool,
    pub pbr: bool,
    pub pbr_specular: f32,
    pub ao_quality: AmbientOcclusion,
    pub ao_strength: f32,
    pub contact_shadows: bool,
    pub modern_water: bool,
    pub ssr_quality: SsrQuality,
    pub ssr_strength: f32,
    pub volumetrics_quality: VolumetricsQuality,
    pub volumetrics_strength: f32,
    pub soft_particles: bool,
    /// Whether hot air may bend the picture (`game_heat`).
    pub heat_haze: bool,
    pub rt_direct: RtDirectMode,
    pub rt_gi: bool,
    pub rt_gi_strength: f32,
    pub rt_reflections: bool,
    pub overlay_key: OverlayKey,
}

impl VisualSettings {
    /// Clean code-level defaults without environment overrides.
    pub const fn defaults() -> Self {
        Self {
            tonemap: TonemapMode::AgX,
            bloom_strength: BLOOM_BASE,
            exposure_bias: 0.0,
            dark_room_light: 0.0,
            reduce_glare: false,
            pbr: true,
            pbr_specular: 1.0,
            ao_quality: AmbientOcclusion::Off,
            ao_strength: 1.0,
            contact_shadows: true,
            modern_water: true,
            ssr_quality: SsrQuality::Off,
            ssr_strength: 1.0,
            volumetrics_quality: VolumetricsQuality::Low,
            volumetrics_strength: 1.0,
            soft_particles: true,
            heat_haze: true,
            rt_direct: RtDirectMode::Off,
            rt_gi: false,
            rt_gi_strength: 1.0,
            rt_reflections: false,
            overlay_key: OverlayKey::Off,
        }
    }

    /// Applies any startup `KJK_*` environment overrides over these settings.
    pub fn with_env(mut self, env: &EnvOverrides) -> Self {
        if let Some(v) = env.tonemap {
            self.tonemap = v;
        }
        if let Some(v) = env.bloom_strength {
            self.bloom_strength = v;
        }
        if let Some(v) = env.exposure_bias {
            self.exposure_bias = v;
        }
        if let Some(v) = env.dark_room_light {
            self.dark_room_light = v;
        }
        if let Some(v) = env.pbr {
            self.pbr = v;
        }
        if let Some(v) = env.pbr_specular {
            self.pbr_specular = v;
        }
        if let Some(v) = env.ao_quality {
            self.ao_quality = v;
        }
        if let Some(v) = env.ao_strength {
            self.ao_strength = v;
        }
        if env.phase5 == Some(false) {
            self.contact_shadows = false;
            self.modern_water = false;
            self.ssr_quality = SsrQuality::Off;
            self.volumetrics_quality = VolumetricsQuality::Off;
            self.soft_particles = false;
        } else {
            if let Some(v) = env.contact_shadows {
                self.contact_shadows = v;
            }
            if let Some(v) = env.modern_water {
                self.modern_water = v;
            }
            if let Some(v) = env.ssr_quality {
                self.ssr_quality = v;
            }
            if let Some(v) = env.volumetrics_quality {
                self.volumetrics_quality = v;
            }
            if let Some(v) = env.soft_particles {
                self.soft_particles = v;
            }
        }
        if let Some(v) = env.ssr_strength {
            self.ssr_strength = v;
        }
        if let Some(v) = env.volumetrics_strength {
            self.volumetrics_strength = v;
        }
        if env.phase6 == Some(false) {
            self.rt_direct = RtDirectMode::Off;
            self.rt_gi = false;
            self.rt_reflections = false;
        } else {
            if let Some(v) = env.rt_direct {
                self.rt_direct = v;
            }
            if let Some(v) = env.rt_gi {
                self.rt_gi = v;
            }
            if let Some(v) = env.rt_reflections {
                self.rt_reflections = v;
            }
        }
        if let Some(v) = env.rt_gi_strength {
            self.rt_gi_strength = v;
        }
        if let Some(v) = env.overlay_key {
            self.overlay_key = v;
        }
        self
    }
}

/// What an area's look file sets of the visual settings: the values the
/// area is tuned for, at the player's default settings
/// (`docs/WEATHER-AND-FOG.md`). They hold only while the area is drawn
/// (`resolve`). A look file does not choose the tone mapping, which stays
/// the player's.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq)]
pub struct AreaVisual {
    pub exposure_bias: Option<f32>,
    pub bloom_strength: Option<f32>,
    pub volumetrics_strength: Option<f32>,
    pub ssr_strength: Option<f32>,
    pub ao_strength: Option<f32>,
    pub pbr_specular: Option<f32>,
    pub rt_gi_strength: Option<f32>,
}

impl AreaVisual {
    /// The values a look file's `table` sets at its top level. A value that
    /// is not a finite number is left out. A strength must be above 0, so an
    /// area can lower an effect the player turned on but not switch it off.
    /// A value outside its option's range is brought into it. Each case is
    /// reported.
    pub fn of_table(table: &toml_edit::Table) -> AreaVisual {
        let value = |key: &str, range: (f32, f32), strength: bool| {
            let v = crate::look_file::number(table, key)?;
            if !v.is_finite() || (strength && v <= 0.0) {
                warn!("look file: {key} = {v} is left out, it must be a number above 0");
                return None;
            }
            if v < range.0 || v > range.1 {
                warn!(
                    "look file: {key} = {v} is outside {} to {}, so it is brought into that range",
                    range.0, range.1
                );
            }
            let low = if strength {
                range.0.max(f32::MIN_POSITIVE)
            } else {
                range.0
            };
            Some(v.clamp(low, range.1))
        };
        if table.contains_key("tonemap") {
            warn!("look file: tonemap is left out, the tone mapping is the player's choice");
        }
        AreaVisual {
            exposure_bias: value("exposure_bias", EXPOSURE_RANGE, false),
            bloom_strength: value("bloom_strength", BLOOM_RANGE, true),
            volumetrics_strength: value("volumetrics_strength", VOLUMETRICS_RANGE, true),
            ssr_strength: value("ssr_strength", STRENGTH_RANGE, true),
            ao_strength: value("ao_strength", STRENGTH_RANGE, true),
            pbr_specular: value("pbr_specular", STRENGTH_RANGE, true),
            rt_gi_strength: value("rt_gi_strength", RT_GI_RANGE, true),
        }
    }
}

/// The visual settings to draw with: the player's own (`player`, without
/// the `KJK_*` overrides), tuned by the area's look file (`area`), and then
/// the `KJK_*` overrides, which always win. Every caller goes through here,
/// so the order is the same everywhere.
pub fn resolve(player: VisualSettings, area: &AreaVisual) -> VisualSettings {
    player.in_area(area).with_env(EnvOverrides::global())
}

impl VisualSettings {
    /// These settings in an area whose look file sets `area`. The look file
    /// gives the value the area wants where the player keeps the default. A
    /// player who moved the exposure keeps their offset from the default,
    /// and a player who moved a strength keeps their share of it. Each value
    /// stays in its option's range.
    fn in_area(mut self, area: &AreaVisual) -> Self {
        let base = Self::defaults();
        if let Some(v) = area.exposure_bias {
            self.exposure_bias = (self.exposure_bias + v - base.exposure_bias)
                .clamp(EXPOSURE_RANGE.0, EXPOSURE_RANGE.1);
        }
        let scaled = |own: f32, wanted: Option<f32>, default: f32, range: (f32, f32)| {
            wanted.map_or(own, |wanted| {
                (own * wanted / default.max(1e-6)).clamp(range.0, range.1)
            })
        };
        self.bloom_strength = scaled(
            self.bloom_strength,
            area.bloom_strength,
            base.bloom_strength,
            BLOOM_RANGE,
        );
        self.volumetrics_strength = scaled(
            self.volumetrics_strength,
            area.volumetrics_strength,
            base.volumetrics_strength,
            VOLUMETRICS_RANGE,
        );
        self.ssr_strength = scaled(
            self.ssr_strength,
            area.ssr_strength,
            base.ssr_strength,
            STRENGTH_RANGE,
        );
        self.ao_strength = scaled(
            self.ao_strength,
            area.ao_strength,
            base.ao_strength,
            STRENGTH_RANGE,
        );
        self.pbr_specular = scaled(
            self.pbr_specular,
            area.pbr_specular,
            base.pbr_specular,
            STRENGTH_RANGE,
        );
        self.rt_gi_strength = scaled(
            self.rt_gi_strength,
            area.rt_gi_strength,
            base.rt_gi_strength,
            RT_GI_RANGE,
        );
        self
    }
}

impl Default for VisualSettings {
    fn default() -> Self {
        Self::defaults().with_env(EnvOverrides::global())
    }
}

/// Returns `*visual` when present, else `VisualSettings::default()` (avoids `Option::unwrap_or_default`).
pub fn active(visual: Option<&VisualSettings>) -> VisualSettings {
    visual.copied().unwrap_or_else(VisualSettings::default)
}

/// Whether Initiative 5 screen-space & ray-tracing budget optimizations are enabled.
/// Default `on`; set `KJK_SS_OPT=off` to restore baseline behavior for A/B testing.
pub fn ss_opt_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("KJK_SS_OPT").map_or(true, |value| {
            !matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "0" | "off" | "false" | "no"
            )
        })
    })
}

/// Optional startup `KJK_*` environment overrides so CI/capture scripts keep
/// precedence over saved settings.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EnvOverrides {
    pub tonemap: Option<TonemapMode>,
    pub bloom_strength: Option<f32>,
    pub exposure_bias: Option<f32>,
    pub dark_room_light: Option<f32>,
    pub pbr: Option<bool>,
    pub pbr_specular: Option<f32>,
    pub ao_quality: Option<AmbientOcclusion>,
    pub ao_strength: Option<f32>,
    pub phase5: Option<bool>,
    pub contact_shadows: Option<bool>,
    pub modern_water: Option<bool>,
    pub ssr_quality: Option<SsrQuality>,
    pub ssr_strength: Option<f32>,
    pub volumetrics_quality: Option<VolumetricsQuality>,
    pub volumetrics_strength: Option<f32>,
    pub soft_particles: Option<bool>,
    pub phase6: Option<bool>,
    pub rt_direct: Option<RtDirectMode>,
    pub rt_gi: Option<bool>,
    pub rt_gi_strength: Option<f32>,
    pub rt_reflections: Option<bool>,
    pub overlay_key: Option<OverlayKey>,
}

fn parse_bool(value: &str) -> bool {
    let trimmed = value.trim();
    !trimmed.eq_ignore_ascii_case("off") && trimmed != "0" && !trimmed.eq_ignore_ascii_case("false")
}

fn parse_f32_clamped(value: &str, min: f32, max: f32) -> Option<f32> {
    value
        .trim()
        .parse::<f32>()
        .ok()
        .filter(|v| v.is_finite())
        .map(|v| v.clamp(min, max))
}

impl EnvOverrides {
    /// Cached process-wide overrides read once at startup.
    /// The perf server can change them while kjk runs (`live_env`); each
    /// change leaks one small copy.
    pub fn global() -> &'static Self {
        static ENV: crate::live_env::Cached<&'static EnvOverrides> = crate::live_env::Cached::new();
        ENV.get(|| Box::leak(Box::new(Self::parse_from(crate::live_env::var))))
    }

    /// Parses overrides from a lookup function (pure, testable in probes).
    pub fn parse_from(get: impl Fn(&str) -> Option<String>) -> Self {
        let bool_var = |key: &str| get(key).as_deref().map(parse_bool);
        let float_var =
            |key: &str, min: f32, max: f32| get(key).and_then(|v| parse_f32_clamped(&v, min, max));

        let rt_on = bool_var("KJK_RT");
        let phase6_on = bool_var("KJK_PHASE6");
        let phase6 = match (rt_on, phase6_on) {
            (Some(false), _) | (_, Some(false)) => Some(false),
            (Some(true), _) | (_, Some(true)) => Some(true),
            (None, None) => None,
        };

        Self {
            tonemap: get("KJK_TONEMAP").as_deref().map(TonemapMode::named),
            // Raw Bevy `Bloom::intensity` in `[0.0, 0.30]` (unlike `display.bloom`,
            // which is a `[0.0, 2.5]` multiplier on `BLOOM_BASE`).
            bloom_strength: float_var("KJK_BLOOM", BLOOM_RANGE.0, BLOOM_RANGE.1),
            exposure_bias: float_var("KJK_EXPOSURE_BIAS", EXPOSURE_RANGE.0, EXPOSURE_RANGE.1),
            dark_room_light: float_var("KJK_DARK_ROOM_LIGHT", 0.0, 2.0),
            pbr: bool_var("KJK_PBR"),
            pbr_specular: float_var("KJK_PBR_SPECULAR", STRENGTH_RANGE.0, STRENGTH_RANGE.1),
            ao_quality: get("KJK_AO").as_deref().map(AmbientOcclusion::named),
            ao_strength: float_var("KJK_AO_STRENGTH", STRENGTH_RANGE.0, STRENGTH_RANGE.1),
            phase5: bool_var("KJK_PHASE5"),
            contact_shadows: bool_var("KJK_CONTACT_SHADOWS"),
            modern_water: bool_var("KJK_WATER"),
            ssr_quality: get("KJK_SSR").as_deref().map(SsrQuality::named),
            ssr_strength: float_var("KJK_SSR_STRENGTH", STRENGTH_RANGE.0, STRENGTH_RANGE.1),
            volumetrics_quality: get("KJK_VOLUMETRICS")
                .as_deref()
                .map(VolumetricsQuality::named),
            volumetrics_strength: float_var(
                "KJK_VOLUMETRICS_STRENGTH",
                VOLUMETRICS_RANGE.0,
                VOLUMETRICS_RANGE.1,
            ),
            soft_particles: bool_var("KJK_SOFT_PARTICLES"),
            phase6,
            rt_direct: get("KJK_RT_DIRECT")
                .as_deref()
                .map(|v| crate::render_options::rt_direct_mode_from(true, Some(v))),
            rt_gi: bool_var("KJK_RTGI"),
            rt_gi_strength: float_var("KJK_RTGI_STRENGTH", RT_GI_RANGE.0, RT_GI_RANGE.1),
            rt_reflections: bool_var("KJK_RT_REFLECTIONS"),
            overlay_key: get("KJK_OVERLAY_KEY").as_deref().map(OverlayKey::named),
        }
    }
}

/// Packs `(pbr_specular, ao_strength)` into `LightList::visual_scales`.
///
/// Each half-word stores `(scale * 1000).round() + 1` so `0` decodes to `1.0`
/// in WGSL when `LightList` is default-initialized.
pub fn pack_visual_scales(pbr_specular: f32, ao_strength: f32) -> u32 {
    let encode = |scale: f32| -> u32 {
        let clamped = if scale.is_finite() {
            scale.clamp(0.0, 4.0)
        } else {
            1.0
        };
        ((clamped * 1000.0).round() as u32 + 1).min(0xffff)
    };
    (encode(ao_strength) << 16) | encode(pbr_specular)
}

/// Registers and extracts `VisualSettings` cleanly between main and render worlds.
pub struct VisualSettingsPlugin;

impl Plugin for VisualSettingsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<VisualSettings>()
            .init_resource::<AreaVisual>()
            .add_plugins(ExtractResourcePlugin::<VisualSettings>::default())
            .add_systems(
                Update,
                follow_area_without_settings
                    .run_if(not(resource_exists::<crate::settings::Settings>))
                    .run_if(crate::scene::primary_scene_changed),
            );
    }
}

/// In a run without the game's settings (a viewer run), the area's look
/// file still tunes the default visual settings. With the settings,
/// `settings::follow_area` does this.
fn follow_area_without_settings(
    primary: crate::scene::PrimaryScene,
    mut visual: ResMut<VisualSettings>,
    mut area_visual: ResMut<AreaVisual>,
) {
    let Some(scene) = primary.get() else { return };
    let area = (scene.look.as_ref()).map_or_else(AreaVisual::default, |look| look.visual);
    area_visual.set_if_neq(area);
    visual.set_if_neq(resolve(VisualSettings::defaults(), &area));
}

#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    use sim::probe::check;

    let defaults = VisualSettings::defaults();
    let defaults_ok = defaults.tonemap == TonemapMode::AgX
        && (defaults.bloom_strength - BLOOM_BASE).abs() < 1e-6
        && defaults.exposure_bias == 0.0
        && defaults.dark_room_light == 0.0
        && defaults.pbr
        && (defaults.pbr_specular - 1.0).abs() < 1e-6
        && defaults.ao_quality == AmbientOcclusion::Off
        && (defaults.ao_strength - 1.0).abs() < 1e-6
        && defaults.contact_shadows
        && defaults.modern_water
        && defaults.ssr_quality == SsrQuality::Off
        && (defaults.ssr_strength - 1.0).abs() < 1e-6
        && defaults.volumetrics_quality == VolumetricsQuality::Low
        && (defaults.volumetrics_strength - 1.0).abs() < 1e-6
        && defaults.soft_particles
        && defaults.rt_direct == RtDirectMode::Off
        && !defaults.rt_gi
        && (defaults.rt_gi_strength - 1.0).abs() < 1e-6
        && !defaults.rt_reflections
        && defaults.overlay_key == OverlayKey::Off;

    let ao_mig_ok = AmbientOcclusion::named("on") == AmbientOcclusion::High
        && AmbientOcclusion::named("high") == AmbientOcclusion::High
        && AmbientOcclusion::named("medium") == AmbientOcclusion::Medium
        && AmbientOcclusion::named("low") == AmbientOcclusion::Low
        && AmbientOcclusion::named("off") == AmbientOcclusion::Off;

    let mut settings = crate::settings::Settings::defaults();
    settings.apply("display.tonemap", "aces");
    settings.apply("display.bloom", "1.50");
    settings.apply("display.exposure_bias", "-0.4");
    settings.apply("display.dark_room_light", "0.60");
    settings.apply("display.ambient_occlusion", "on");
    settings.apply("display.ssr", "half");
    settings.apply("display.volumetrics", "low");
    settings.apply("display.rt_direct", "all");
    let from_settings = settings.visual_settings_without_env();
    let settings_ok = from_settings.tonemap == TonemapMode::Aces
        && (from_settings.bloom_strength - BLOOM_BASE * 1.5).abs() < 1e-5
        && (from_settings.exposure_bias + 0.4).abs() < 1e-5
        && (from_settings.dark_room_light - 0.6).abs() < 1e-5
        && from_settings.ao_quality == AmbientOcclusion::High
        && from_settings.ssr_quality == SsrQuality::Half
        && from_settings.volumetrics_quality == VolumetricsQuality::Low
        && from_settings.rt_direct == RtDirectMode::All;

    let env_p5_off = EnvOverrides::parse_from(|k| match k {
        "KJK_PHASE5" => Some("off".into()),
        "KJK_RT" => Some("0".into()),
        "KJK_TONEMAP" => Some("punchy".into()),
        "KJK_BLOOM" => Some("0".into()),
        "KJK_AO" => Some("medium".into()),
        _ => None,
    });
    let overridden = defaults.with_env(&env_p5_off);
    let env_ok = !overridden.contact_shadows
        && !overridden.modern_water
        && overridden.ssr_quality == SsrQuality::Off
        && overridden.volumetrics_quality == VolumetricsQuality::Off
        && !overridden.soft_particles
        && overridden.rt_direct == RtDirectMode::Off
        && !overridden.rt_gi
        && !overridden.rt_reflections
        && overridden.tonemap == TonemapMode::AgXPunchy
        && overridden.bloom_strength == 0.0
        && overridden.ao_quality == AmbientOcclusion::Medium;

    let decode_half = |raw: u32| -> f32 {
        if raw == 0 {
            1.0
        } else {
            (raw - 1) as f32 * 0.001
        }
    };
    let roundtrip_ok = [(0.0_f32, 0.0_f32), (1.0, 1.0), (1.5, 0.25)]
        .into_iter()
        .all(|(s, a)| {
            let packed = pack_visual_scales(s, a);
            let ds = decode_half(packed & 0xffff);
            let da = decode_half(packed >> 16);
            (ds - s).abs() < 1e-3 && (da - a).abs() < 1e-3
        })
        && (decode_half(0) - 1.0).abs() < 1e-6;

    vec![
        (
            "visual settings defaults match phases 1-6 baseline",
            check(defaults_ok, format!("defaults_ok={defaults_ok}")),
        ),
        (
            "ambient occlusion migrates legacy on -> high",
            check(ao_mig_ok, format!("ao_mig_ok={ao_mig_ok}")),
        ),
        (
            "settings parse into visual settings with scaling and bounds",
            check(settings_ok, format!("settings_ok={settings_ok}")),
        ),
        (
            "env overrides take precedence including phase5 and phase6 master gates",
            check(env_ok, format!("env_ok={env_ok}")),
        ),
        (
            "visual scales pack and unpack accurately",
            check(roundtrip_ok, format!("roundtrip_ok={roundtrip_ok}")),
        ),
    ]
}

/// The options' Effects Quality (`settings`, `display.effects`).
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EffectsQuality {
    /// Particles are drawn into a texture of half the frame's width and
    /// height.
    Low,
    /// Particles are drawn at the frame's own size.
    #[default]
    High,
}

impl EffectsQuality {
    /// The quality named by a value from the settings file.
    pub fn named(value: &str) -> EffectsQuality {
        match value {
            "low" => EffectsQuality::Low,
            _ => EffectsQuality::High,
        }
    }

    /// Its value in the settings file.
    pub fn name(self) -> &'static str {
        match self {
            EffectsQuality::Low => "low",
            EffectsQuality::High => "high",
        }
    }

    /// How many of the frame's pixels a particle's quad is drawn over: a
    /// quarter at Low.
    pub fn pixel_part(self) -> f64 {
        match self {
            EffectsQuality::Low => 0.25,
            EffectsQuality::High => 1.0,
        }
    }
}
