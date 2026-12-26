//! The graphics menu's rows: the settings each tab shows, their values and
//! names, and the rules that lock a row.

use super::*;

/// What a row shows and changes.
#[derive(Clone, Copy)]
pub(super) enum Kind {
    /// A setting stepped through its values between the arrows.
    Step(Values),
    /// A setting that is `true` or `false`, shown as On or Off. It is
    /// `default` while it holds neither.
    Toggle(bool),
    /// A setting stepped through its values on a slider of squares. The
    /// squares light from `normal`, the value of the normal look, where it
    /// is inside the slider, else from the left end.
    Slide(Values, Option<&'static str>),
    /// The window's mode, chosen and then applied.
    WindowMode,
    /// The window's size, chosen and then applied.
    Resolution,
    /// The anti-aliasing's method: Off, 2x, 4x, TAA, FSR, DLAA or DLSS.
    Method,
    /// The upscaling of TAA, FSR and DLSS.
    Tier,
}

#[derive(Clone, Copy)]
pub(super) struct Row {
    pub(super) key: &'static str,
    pub(super) name: &'static str,
    pub(super) help: &'static str,
    pub(super) kind: Kind,
    /// It tunes the row above it, and is indented under it.
    pub(super) sub: bool,
    /// The player judges it by eye, so it is best set during play.
    pub(super) seen: bool,
    /// It needs a graphics card that traces rays, and is hidden without one.
    pub(super) rays: bool,
}

pub(super) const fn row(
    key: &'static str,
    name: &'static str,
    help: &'static str,
    kind: Kind,
) -> Row {
    Row {
        key,
        name,
        help,
        kind,
        sub: false,
        seen: true,
        rays: false,
    }
}

pub(super) const fn sub(row: Row) -> Row {
    Row { sub: true, ..row }
}

pub(super) const fn unseen(row: Row) -> Row {
    Row { seen: false, ..row }
}

pub(super) const fn rays(row: Row) -> Row {
    Row { rays: true, ..row }
}

pub(super) const DISPLAY: [Row; 6] = [
    unseen(row(
        "display.mode",
        strings::WINDOW_MODE,
        strings::WINDOW_MODE_HELP,
        Kind::WindowMode,
    )),
    unseen(row(
        "display.size",
        strings::RESOLUTION,
        strings::RESOLUTION_HELP,
        Kind::Resolution,
    )),
    unseen(row(
        "display.vsync",
        strings::V_SYNC,
        strings::V_SYNC_HELP,
        Kind::Toggle(true),
    )),
    unseen(row(
        FRAME_LIMIT,
        strings::FRAME_LIMIT,
        strings::FRAME_LIMIT_HELP,
        Kind::Step(Values::Rates(FRAME_LIMITS)),
    )),
    row(
        "display.gamma",
        strings::GAMMA,
        strings::GAMMA_HELP,
        Kind::Slide(Values::Gamma, Some("0.50")),
    ),
    unseen(row(
        "display.overlay_key",
        strings::OVERLAY_KEY,
        strings::OVERLAY_KEY_HELP,
        Kind::Step(Values::Choice(OVERLAY_KEYS, "off")),
    )),
];

pub(super) const QUALITY: [Row; 19] = [
    row(
        "display.preset",
        strings::GRAPHICS_PRESET,
        strings::GRAPHICS_PRESET_HELP,
        Kind::Step(Values::Choice(GRAPHICS_PRESETS, "custom")),
    ),
    row(
        LIGHTING_KEY,
        strings::LIGHTING,
        strings::LIGHTING_HELP,
        Kind::Step(Values::Choice(LIGHTING, "classic")),
    ),
    row(
        ANTIALIAS,
        strings::ANTI_ALIASING,
        strings::ANTI_ALIASING_HELP,
        Kind::Method,
    ),
    sub(row(
        ANTIALIAS,
        strings::UPSCALING,
        strings::UPSCALING_HELP,
        Kind::Tier,
    )),
    row(
        SHARPENING,
        strings::SHARPENING,
        strings::SHARPENING_HELP,
        Kind::Slide(Values::Choice(SHARPENINGS, "0.35"), None),
    ),
    row(
        FRAME_GEN_KEY,
        strings::FRAME_GEN,
        strings::FRAME_GEN_HELP,
        Kind::Step(Values::Choice(FRAME_GEN_CHOICES, "off")),
    ),
    row(
        LOW_LATENCY_KEY,
        strings::LOW_LATENCY,
        strings::LOW_LATENCY_HELP,
        Kind::Step(Values::Choice(LOW_LATENCY_CHOICES, "on")),
    ),
    row(
        SHADOWS_KEY,
        strings::SHADOWS,
        strings::SHADOWS_HELP,
        Kind::Step(Values::Choice(SHADOWS, "high")),
    ),
    row(
        AO_KEY,
        strings::AMBIENT_OCCLUSION,
        strings::AMBIENT_OCCLUSION_HELP,
        Kind::Step(Values::Choice(AMBIENT_OCCLUSION, "off")),
    ),
    sub(row(
        "display.ao_strength",
        strings::AO_STRENGTH,
        strings::AO_STRENGTH_HELP,
        Kind::Slide(Values::Choice(PERCENT_25_150, "1.00"), Some("1.00")),
    )),
    row(
        "display.effects",
        strings::EFFECTS,
        strings::EFFECTS_HELP,
        Kind::Step(Values::Choice(EFFECTS, "high")),
    ),
    row(
        "display.grass",
        strings::GRASS,
        strings::GRASS_HELP,
        Kind::Toggle(true),
    ),
    row(
        ANISOTROPY_KEY,
        strings::ANISOTROPY,
        strings::ANISOTROPY_HELP,
        Kind::Step(Values::Choice(ANISOTROPY, "16")),
    ),
    row(
        CLOTH_KEY,
        strings::CLOTH,
        strings::CLOTH_HELP,
        Kind::Step(Values::Choice(CLOTH, "medium")),
    ),
    row(
        CHARACTER_DETAIL_KEY,
        strings::CHARACTER_DETAIL,
        strings::CHARACTER_DETAIL_HELP,
        Kind::Step(Values::Choice(CHARACTER_DETAIL, "high")),
    ),
    row(
        TEXTURE_DETAIL_KEY,
        strings::TEXTURE_DETAIL,
        strings::TEXTURE_DETAIL_HELP,
        Kind::Step(Values::Choice(TEXTURE_DETAIL, "high")),
    ),
    sub(row(
        TEXTURE_HEADS_KEY,
        strings::TEXTURE_HEADS,
        strings::TEXTURE_HEADS_HELP,
        Kind::Step(Values::Choice(CHARACTER_TEXTURES, "auto")),
    )),
    sub(row(
        TEXTURE_BODIES_KEY,
        strings::TEXTURE_BODIES,
        strings::TEXTURE_BODIES_HELP,
        Kind::Step(Values::Choice(CHARACTER_TEXTURES, "auto")),
    )),
    sub(row(
        TEXTURE_HAIR_KEY,
        strings::TEXTURE_HAIR,
        strings::TEXTURE_HAIR_HELP,
        Kind::Step(Values::Choice(CHARACTER_TEXTURES, "auto")),
    )),
];

pub(super) const LIGHTING_AND_EFFECTS: [Row; 17] = [
    row(
        "display.tonemap",
        strings::TONEMAP,
        strings::TONEMAP_HELP,
        Kind::Step(Values::Choice(TONEMAPS, "agx")),
    ),
    row(
        "display.bloom",
        strings::BLOOM,
        strings::BLOOM_HELP,
        Kind::Slide(Values::Choice(BLOOMS, "1.00"), Some("1.00")),
    ),
    row(
        "display.exposure_bias",
        strings::EXPOSURE_BIAS,
        strings::EXPOSURE_BIAS_HELP,
        Kind::Slide(Values::Choice(EXPOSURE_BIASES, "0.0"), Some("0.0")),
    ),
    row(
        "display.dark_room_light",
        strings::DARK_ROOM_LIGHT,
        strings::DARK_ROOM_LIGHT_HELP,
        Kind::Slide(Values::Choice(DARK_ROOM_LIGHTS, "0.00"), None),
    ),
    row(
        "display.pbr",
        strings::PBR,
        strings::PBR_HELP,
        Kind::Toggle(true),
    ),
    sub(row(
        "display.pbr_specular",
        strings::PBR_SPECULAR,
        strings::PBR_SPECULAR_HELP,
        Kind::Slide(Values::Choice(PERCENT_25_150, "1.00"), Some("1.00")),
    )),
    row(
        "display.water",
        strings::MODERN_WATER,
        strings::MODERN_WATER_HELP,
        Kind::Step(Values::Choice(WATERS, "enhanced")),
    ),
    row(
        "display.ssr",
        strings::SSR,
        strings::SSR_HELP,
        Kind::Step(Values::Choice(SSRS, "off")),
    ),
    sub(row(
        "display.ssr_strength",
        strings::SSR_STRENGTH,
        strings::SSR_STRENGTH_HELP,
        Kind::Slide(Values::Choice(PERCENT_25_150, "1.00"), Some("1.00")),
    )),
    row(
        "display.contact_shadows",
        strings::CONTACT_SHADOWS,
        strings::CONTACT_SHADOWS_HELP,
        Kind::Toggle(true),
    ),
    row(
        "display.volumetrics",
        strings::VOLUMETRICS,
        strings::VOLUMETRICS_HELP,
        Kind::Step(Values::Choice(VOLUMETRICS, "low")),
    ),
    sub(row(
        "display.volumetrics_strength",
        strings::VOLUMETRICS_STRENGTH,
        strings::VOLUMETRICS_STRENGTH_HELP,
        Kind::Slide(Values::Choice(PERCENT_25_200, "1.00"), Some("1.00")),
    )),
    row(
        "display.soft_particles",
        strings::SOFT_PARTICLES,
        strings::SOFT_PARTICLES_HELP,
        Kind::Toggle(true),
    ),
    rays(row(
        "display.rt_direct",
        strings::RT_DIRECT,
        strings::RT_DIRECT_HELP,
        Kind::Step(Values::Choice(RT_DIRECTS, "off")),
    )),
    rays(row(
        "display.rt_gi",
        strings::RT_GI,
        strings::RT_GI_HELP,
        Kind::Toggle(false),
    )),
    rays(sub(row(
        "display.rt_gi_strength",
        strings::RT_GI_STRENGTH,
        strings::RT_GI_STRENGTH_HELP,
        Kind::Slide(Values::Choice(PERCENT_25_150, "1.00"), Some("1.00")),
    ))),
    rays(row(
        "display.rt_reflections",
        strings::RT_REFLECTIONS,
        strings::RT_REFLECTIONS_HELP,
        Kind::Toggle(false),
    )),
];

pub(super) const PAGES: [&[Row]; 3] = [&DISPLAY, &QUALITY, &LIGHTING_AND_EFFECTS];

// Each tab's rows fit the layouts' row copies. A row past the last copy
// would have no control to draw it.
const _: () = {
    let mut tab = 0;
    while tab < PAGES.len() {
        assert!(
            PAGES[tab].len() <= COPIES,
            "a graphics tab has more rows than COPIES"
        );
        tab += 1;
    }
};

pub const FRAME_GEN_KEY: &str = "display.frame_gen";
pub const LOW_LATENCY_KEY: &str = "display.low_latency";

pub(super) const FRAME_GEN_CHOICES: &[(&str, &str)] = &[
    ("off", strings::FRAME_GEN_OFF),
    ("fsr3", strings::FRAME_GEN_FSR3),
];

pub(super) const LOW_LATENCY_CHOICES: &[(&str, &str)] = &[
    ("off", strings::LOW_LATENCY_OFF),
    ("on", strings::LOW_LATENCY_ON),
    ("boost", strings::LOW_LATENCY_BOOST),
];

/// The frame rate limits offered, from none up to the refresh rates of
/// common screens.
pub(super) const FRAME_LIMITS: &[&str] =
    &["0", "30", "60", "90", "120", "144", "165", "180", "240"];

pub(super) const OVERLAY_KEYS: &[(&str, &str)] = &[
    ("off", strings::OVERLAY_OFF),
    ("insert", strings::OVERLAY_INSERT),
    ("home", strings::OVERLAY_HOME),
    ("f11", strings::OVERLAY_F11),
];

pub(super) const GRAPHICS_PRESETS: &[(&str, &str)] = &[
    ("classic", strings::PRESET_CLASSIC),
    ("low", strings::PRESET_LOW),
    ("medium", strings::PRESET_MEDIUM),
    ("high", strings::PRESET_HIGH),
    ("ultra", strings::PRESET_ULTRA),
    ("custom", strings::PRESET_CUSTOM),
];

/// Lighting: the original game's lighting, kjk's own with glow, or kjk's
/// own with the baked lightmaps of the lighting download. Enhanced
/// Lightmaps is offered only with the download (`offered`).
pub(super) const LIGHTING: &[(&str, &str)] = &[
    ("classic", strings::LIGHTING_CLASSIC),
    ("enhanced", strings::LIGHTING_ENHANCED),
    (BAKED, strings::LIGHTING_BAKED),
];

/// Sharpening's steps. 35% is the default.
pub(super) const SHARPENINGS: &[(&str, &str)] = &[
    ("0", strings::SHARPENING_OFF),
    ("0.1", "10%"),
    ("0.2", "20%"),
    ("0.3", "30%"),
    ("0.35", "35%"),
    ("0.4", "40%"),
    ("0.5", "50%"),
    ("0.6", "60%"),
    ("0.7", "70%"),
    ("0.8", "80%"),
    ("0.9", "90%"),
    ("1", "100%"),
];

/// Shadows. Ultra is offered only on a card that traces rays (`offered`).
pub(super) const SHADOWS: &[(&str, &str)] = &[
    ("off", strings::SHADOWS_OFF),
    ("low", strings::SHADOWS_LOW),
    ("high", strings::SHADOWS_HIGH),
    (ULTRA, strings::SHADOWS_ULTRA),
];

pub(super) const AMBIENT_OCCLUSION: &[(&str, &str)] = &[
    ("off", strings::AMBIENT_OCCLUSION_OFF),
    ("low", strings::AMBIENT_OCCLUSION_LOW),
    ("medium", strings::AMBIENT_OCCLUSION_MEDIUM),
    ("high", strings::AMBIENT_OCCLUSION_HIGH),
];

/// Effects Quality: particles drawn at the frame's size, or at half its
/// width and height.
pub(super) const EFFECTS: &[(&str, &str)] = &[
    ("low", strings::EFFECTS_LOW),
    ("high", strings::EFFECTS_HIGH),
];

/// Anisotropic Filtering: how many samples a texture seen at a shallow
/// angle takes.
pub(super) const ANISOTROPY: &[(&str, &str)] = &[
    ("1", strings::ANISOTROPY_OFF),
    ("2", strings::ANISOTROPY_2X),
    ("4", strings::ANISOTROPY_4X),
    ("8", strings::ANISOTROPY_8X),
    ("16", strings::ANISOTROPY_16X),
];

/// Cloth Physics: which characters' robes and capes move with physics.
pub(super) const CLOTH: &[(&str, &str)] = &[
    ("off", strings::CLOTH_OFF),
    ("low", strings::CLOTH_LOW),
    ("medium", strings::CLOTH_MEDIUM),
    ("high", strings::CLOTH_HIGH),
];

/// Character Detail: character geometry LOD selection.
pub(super) const CHARACTER_DETAIL: &[(&str, &str)] = &[
    ("low", strings::CHARACTER_DETAIL_LOW),
    ("medium", strings::CHARACTER_DETAIL_MEDIUM),
    ("high", strings::CHARACTER_DETAIL_HIGH),
];

/// Texture Detail: 3D scene diffuse and companion PBR mip capping.
pub(super) const TEXTURE_DETAIL: &[(&str, &str)] = &[
    ("low", strings::TEXTURE_DETAIL_LOW),
    ("medium", strings::TEXTURE_DETAIL_MEDIUM),
    ("high", strings::TEXTURE_DETAIL_HIGH),
];

/// Head, Body and Hair Textures: the longest side of a character's textures.
pub(super) const CHARACTER_TEXTURES: &[(&str, &str)] = &[
    ("auto", strings::CHARACTER_TEXTURES_AUTO),
    ("1024", strings::CHARACTER_TEXTURES_1024),
    ("2048", strings::CHARACTER_TEXTURES_2048),
    ("4096", strings::CHARACTER_TEXTURES_4096),
];

pub(super) const TONEMAPS: &[(&str, &str)] = &[
    ("agx", strings::TONEMAP_AGX),
    ("agx_punchy", strings::TONEMAP_AGX_PUNCHY),
    ("aces", strings::TONEMAP_ACES),
    ("rolloff", strings::TONEMAP_ROLLOFF),
    ("off", strings::TONEMAP_OFF),
];

pub(super) const BLOOMS: &[(&str, &str)] = &[
    ("0.00", strings::BLOOM_OFF),
    ("0.25", "25%"),
    ("0.50", "50%"),
    ("0.75", "75%"),
    ("1.00", "100%"),
    ("1.25", "125%"),
    ("1.50", "150%"),
    ("2.00", "200%"),
];

pub(super) const DARK_ROOM_LIGHTS: &[(&str, &str)] = &[
    ("0.00", strings::OFF),
    ("0.10", "10%"),
    ("0.20", "20%"),
    ("0.30", "30%"),
    ("0.40", "40%"),
    ("0.50", "50%"),
    ("0.60", "60%"),
    ("0.70", "70%"),
    ("0.80", "80%"),
    ("0.90", "90%"),
    ("1.00", "100%"),
];

pub(super) const EXPOSURE_BIASES: &[(&str, &str)] = &[
    ("-1.0", "-1.0 EV"),
    ("-0.9", "-0.9 EV"),
    ("-0.8", "-0.8 EV"),
    ("-0.7", "-0.7 EV"),
    ("-0.6", "-0.6 EV"),
    ("-0.5", "-0.5 EV"),
    ("-0.4", "-0.4 EV"),
    ("-0.3", "-0.3 EV"),
    ("-0.2", "-0.2 EV"),
    ("-0.1", "-0.1 EV"),
    ("0.0", "0.0 EV"),
    ("0.1", "+0.1 EV"),
    ("0.2", "+0.2 EV"),
    ("0.3", "+0.3 EV"),
    ("0.4", "+0.4 EV"),
    ("0.5", "+0.5 EV"),
    ("0.6", "+0.6 EV"),
    ("0.7", "+0.7 EV"),
    ("0.8", "+0.8 EV"),
    ("0.9", "+0.9 EV"),
    ("1.0", "+1.0 EV"),
];

pub(super) const PERCENT_25_150: &[(&str, &str)] = &[
    ("0.25", "25%"),
    ("0.50", "50%"),
    ("0.75", "75%"),
    ("1.00", "100%"),
    ("1.25", "125%"),
    ("1.50", "150%"),
];

pub(super) const PERCENT_25_200: &[(&str, &str)] = &[
    ("0.25", "25%"),
    ("0.50", "50%"),
    ("0.75", "75%"),
    ("1.00", "100%"),
    ("1.25", "125%"),
    ("1.50", "150%"),
    ("1.75", "175%"),
    ("2.00", "200%"),
];

pub(super) const RT_DIRECTS: &[(&str, &str)] = &[
    ("off", strings::RT_DIRECT_OFF),
    ("auto", strings::RT_DIRECT_AUTO),
    ("all", strings::RT_DIRECT_ALL),
];

pub(super) const WATERS: &[(&str, &str)] = &[
    ("classic", strings::WATER_CLASSIC),
    ("enhanced", strings::WATER_ENHANCED),
];

pub(super) const SSRS: &[(&str, &str)] = &[
    ("off", strings::SSR_OFF),
    ("half", strings::SSR_HALF),
    ("full", strings::SSR_FULL),
];

/// Volumetrics. Ultra is offered only on a card that traces rays, in an area
/// with a fog grid (`offered`).
pub(super) const VOLUMETRICS: &[(&str, &str)] = &[
    ("off", strings::VOLUMETRICS_OFF),
    ("low", strings::VOLUMETRICS_LOW),
    ("high", strings::VOLUMETRICS_HIGH),
    (ULTRA, strings::VOLUMETRICS_ULTRA),
];

/// The anti-aliasing's methods, as the Anti-Aliasing row names them.
/// FSR comes after TAA because both work on every graphics card, and DLAA
/// and DLSS need an NVIDIA one.
pub(super) const METHODS: [&str; antialias::METHODS] = [
    strings::ANTI_ALIASING_OFF,
    strings::ANTI_ALIASING_2X,
    strings::ANTI_ALIASING_4X,
    strings::ANTI_ALIASING_TAA,
    strings::ANTI_ALIASING_FSR,
    strings::ANTI_ALIASING_DLAA,
    strings::ANTI_ALIASING_DLSS,
];

/// The upscaling's tiers, as the Upscaling Quality row names them. TAA
/// and FSR have every tier, and DLSS has every tier but Native.
pub(super) const TIERS: [&str; antialias::TIERS] = [
    strings::UPSCALING_NATIVE,
    strings::UPSCALING_QUALITY,
    strings::UPSCALING_BALANCED,
    strings::UPSCALING_PERFORMANCE,
    strings::UPSCALING_ULTRA_PERFORMANCE,
];

/// The value of `display.msaa` as the game reads it (`antialias::normal`).
pub(super) fn antialias(vm: &ViewModel) -> &'static str {
    antialias::normal(setting(vm, ANTIALIAS))
}

pub(super) fn classic_lighting(vm: &ViewModel) -> bool {
    !matches!(setting(vm, LIGHTING_KEY), "enhanced" | BAKED)
}

/// Whether the anti-aliasing blends frames together: TAA, FSR, DLAA or
/// DLSS, at any upscaling tier.
pub(super) fn temporal(vm: &ViewModel) -> bool {
    !matches!(antialias(vm), "1" | "2" | "4")
}

/// Whether the world is drawn with one sample a pixel, as screen-space
/// reflections, contact shadows and volumetrics need. Anti-aliasing at Off
/// or a temporal method draws it so, and 2x or 4x does not.
pub(super) fn single_sample(vm: &ViewModel) -> bool {
    !matches!(antialias(vm), "2" | "4")
}

/// Whether ambient occlusion can run: Enhanced lighting and a temporal
/// anti-aliasing method.
pub(super) fn ao_can_run(vm: &ViewModel) -> bool {
    !classic_lighting(vm) && temporal(vm)
}

/// Whether screen-space reflections, contact shadows and volumetrics can
/// run: Enhanced lighting and one sample a pixel.
pub(super) fn screen_space_can_run(vm: &ViewModel) -> bool {
    !classic_lighting(vm) && single_sample(vm)
}

/// Whether rays are traced: the card traces rays, the lighting is
/// Enhanced, Shadows is at Ultra and the anti-aliasing is temporal.
pub(super) fn rays_traced(vm: &ViewModel) -> bool {
    vm.ultra_shadows && !classic_lighting(vm) && setting(vm, SHADOWS_KEY) == ULTRA && temporal(vm)
}

/// Whether the setting `key` is one of `off`, `0` and `false`.
pub(super) fn turned_off(vm: &ViewModel, key: &str, unset: bool) -> bool {
    match setting(vm, key).trim().to_ascii_lowercase().as_str() {
        "" => unset,
        "off" | "0" | "false" => true,
        _ => false,
    }
}

/// Why the row `row` cannot be changed now, from the other settings. None
/// when it can.
pub(super) fn lock(vm: &ViewModel, row: &Row) -> Option<&'static str> {
    let enhanced = !classic_lighting(vm);
    let screen_space = screen_space_can_run(vm);
    let rays = rays_traced(vm);
    let needs = |can: bool, why: &'static str| (!can).then_some(why);
    match (row.key, row.kind) {
        (ANTIALIAS, Kind::Tier) => needs(
            tiered(antialias::split(antialias(vm)).0),
            strings::NEEDS_UPSCALER,
        ),
        (SHARPENING, _) => needs(temporal(vm), strings::NEEDS_TEMPORAL),
        (FRAME_GEN_KEY, _) => {
            let single_sample = !matches!(antialias(vm), "2" | "4" | "8");
            needs(vm.frame_gen_available, strings::NEEDS_FRAME_GEN_SUPPORT)
                .or(needs(single_sample, strings::NEEDS_SINGLE_SAMPLE_AA))
        }
        (AO_KEY, _) => needs(ao_can_run(vm), strings::NEEDS_AO_RUN),
        ("display.ao_strength", _) => needs(ao_can_run(vm), strings::NEEDS_AO_RUN)
            .or(needs(!turned_off(vm, AO_KEY, true), strings::NEEDS_AO_ON)),
        ("display.effects", _) => needs(!screen_space, strings::EFFECTS_FULL_SIZE),
        (
            "display.tonemap"
            | "display.bloom"
            | "display.exposure_bias"
            | "display.dark_room_light"
            | "display.pbr"
            | "display.water"
            | "display.soft_particles",
            _,
        ) => needs(enhanced, strings::NEEDS_ENHANCED),
        ("display.pbr_specular", _) => needs(enhanced, strings::NEEDS_ENHANCED).or(needs(
            set_or(vm, "display.pbr", true),
            strings::NEEDS_PBR_ON,
        )),
        ("display.ssr" | "display.contact_shadows" | "display.volumetrics", _) => {
            needs(screen_space, strings::NEEDS_SCREEN_SPACE)
        }
        ("display.ssr_strength", _) => needs(screen_space, strings::NEEDS_SCREEN_SPACE).or(needs(
            !turned_off(vm, "display.ssr", true),
            strings::NEEDS_SSR_ON,
        )),
        ("display.volumetrics_strength", _) => {
            needs(screen_space, strings::NEEDS_SCREEN_SPACE).or(needs(
                !turned_off(vm, "display.volumetrics", false),
                strings::NEEDS_VOLUMETRICS_ON,
            ))
        }
        ("display.rt_direct" | "display.rt_gi", _) => needs(rays, strings::NEEDS_RAYS),
        ("display.rt_gi_strength", _) => needs(rays, strings::NEEDS_RAYS).or(needs(
            set_or(vm, "display.rt_gi", false),
            strings::NEEDS_RT_GI_ON,
        )),
        ("display.rt_reflections", _) => needs(rays, strings::NEEDS_RAYS).or(needs(
            !turned_off(vm, "display.ssr", true),
            strings::NEEDS_SSR_ON,
        )),
        _ => None,
    }
}

/// The modes the window may be shown in, in the order `vm.displays` first
/// has them.
pub(super) fn modes(vm: &ViewModel) -> Vec<&str> {
    let mut modes: Vec<&str> = Vec::new();
    for choice in &vm.displays {
        if !modes.contains(&choice.mode.as_str()) {
            modes.push(&choice.mode);
        }
    }
    modes
}

pub(super) fn mode_name(mode: &str) -> &'static str {
    match mode {
        "window" => strings::WINDOWED,
        "borderless" => strings::BORDERLESS,
        _ => strings::FULL_SCREEN,
    }
}

/// A display's size as the Resolution row shows it: `1920 x 1080`. A
/// borderless window has the screen's size, which its label ends with.
pub(super) fn size_name(choice: &DisplayChoice) -> String {
    match choice.size.split_once('x') {
        Some((width, height)) => format!("{width} x {height}"),
        None => (choice.label.split_once(' '))
            .map_or_else(|| choice.label.clone(), |(_, size)| size.to_string()),
    }
}

/// The settings the graphics menu's rows change, on every tab, each once.
pub fn keys() -> impl Iterator<Item = &'static str> {
    let mut seen = std::collections::BTreeSet::new();
    (0..TABS.len())
        .flat_map(|tab| rows_of(tab, true).into_iter().map(|row| row.key))
        .filter(move |key| seen.insert(*key))
}

/// The rows of tab `tab`, without the ray-traced ones unless `rays`.
pub(super) fn rows_of(tab: usize, rays: bool) -> Vec<&'static Row> {
    PAGES[tab].iter().filter(|row| rays || !row.rays).collect()
}

/// Every value a row may show, for the widest of them (`fit_drawn`).
pub(super) fn every_value(row: &Row) -> Vec<String> {
    let named =
        |choices: &[(&str, &str)]| choices.iter().map(|(_, name)| name.to_string()).collect();
    match row.kind {
        Kind::Step(Values::Choice(choices, _) | Values::Named(choices))
        | Kind::Slide(Values::Choice(choices, _) | Values::Named(choices), _) => named(choices),
        Kind::Step(Values::Rates(rates)) => rates
            .iter()
            .map(|rate| match crate::screens::options::frame_limit(rate) {
                Some(rate) => strings::fps(&rate.to_string()),
                None => strings::FRAME_LIMIT_OFF.to_string(),
            })
            .collect(),
        Kind::Step(values) | Kind::Slide(values, _) => match values {
            Values::Gamma => (0..21).map(|step| format!("{}%", 50 + step * 5)).collect(),
            Values::Percents(percents, _) => percents
                .iter()
                .map(|percent| strings::percent(percent))
                .collect(),
            _ => Vec::new(),
        },
        Kind::Toggle(_) => vec![strings::ON.into(), strings::OFF.into()],
        Kind::WindowMode => [strings::WINDOWED, strings::BORDERLESS, strings::FULL_SCREEN]
            .map(str::to_string)
            .into(),
        Kind::Resolution => ["3840 x 2160", "3440 x 1440", "5120 x 2880", "7680 x 4320"]
            .map(str::to_string)
            .into(),
        Kind::Method => (METHODS.iter())
            .chain([&strings::ANTI_ALIASING_FSR_FAILED])
            .map(|method| method.to_string())
            .collect(),
        Kind::Tier => TIERS.map(str::to_string).into(),
    }
}

/// Where along a slider of `values` the setting `key` lights its squares
/// from, as a share of its length, when its normal value is inside it.
pub(super) fn centre(values: Values, normal: Option<&str>) -> Option<f32> {
    let last = values.count().saturating_sub(1).max(1) as f32;
    let at = (0..values.count()).find(|at| Some(values.value(*at)) == normal)?;
    let share = at as f32 / last;
    (share > 0.0 && share < 1.0).then_some(share)
}
