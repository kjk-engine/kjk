//! The graphics menu (https://github.com/kjk-engine/roadmap/issues/27): the
//! graphics settings in three tabs, Display, Quality and Lighting and
//! Effects.
//!
//! During play the menu sits in a datapad docked to the window's left edge
//! (`kjk:graphics_datapad`), so the player sees the world change beside it.
//! From the main menu, on a window narrower than 3:2, or when the player
//! chose it, the menu is KOTOR's own options page (`kjk:graphics_page`).
//! Both layouts have the same rows, so one screen draws both.
//!
//! The flow during play, as decided on 6 December 2026:
//! - Graphics on the options page opens the datapad, which arrives with its
//!   move (`crate::motion`). If the player chose Fullscreen earlier in the
//!   same visit to the menus, it opens the full-screen page at once.
//! - Fullscreen, at the right end of the datapad's header, shows the page
//!   at once. View in Game, in the same place on the page, brings the
//!   datapad back with its move.
//! - Back to Menu, Escape or the pad's B on the datapad play its move
//!   backwards to the options page. Back on the page returns at once.
//! - Quit on the datapad closes every menu: the datapad leaves, the camera
//!   moves back and the HUD returns.
//!
//! The choice of the page lasts for one visit to the menus (`Visit`). Each
//! visit starts with the datapad. The menu opens on the tab it showed last,
//! until the game closes. Fullscreen and View in Game keep the tab and the
//! focused row.
//!
//! On a pad, X presses Fullscreen or View in Game, and Menu presses Quit on
//! the datapad and Back on the page.
//!
//! Each row is a copy of a row of the layout: a frame that takes the focus
//! (`BTN_ROW#`), the row's name, a minus and a plus arrow, and between them
//! the value or a slider of squares. The rows scroll when there are more
//! than fit. A row whose setting depends on another stays in its place and
//! is locked, and its description says why.
//!
//! The window mode and the resolution change only when the player presses
//! Apply. Every other row changes its setting at once.

use std::collections::BTreeMap;

use fmt_odyssey::gui::{Control, Gui, Rect};

use crate::draw::Textures;
use crate::input::Key;
use crate::intent::{GuiSound, Intent};
use crate::layout_files::Numbered;
use crate::motion::{Motion, Move};
use crate::paint::{ControlState, ListView, Look, Row as ListRow};
use crate::screen::{Pointer, Screen, ScreenId, Visit};
use crate::screens::key_mapping;
use crate::screens::options::{
    ANISOTROPY_KEY, ANTIALIAS, AO_KEY, BAKED, CLOTH_KEY, FRAME_LIMIT, LIGHTING_KEY, SHADOWS_KEY,
    SHARPENING, ULTRA, Values, antialias_label, offered, set_or, setting,
};
use crate::skin::Source;
use crate::strings;
use crate::vm::{DisplayChoice, ViewModel};

const DATAPAD: &str = "kjk:graphics_datapad";
const PAGE: &str = "kjk:graphics_page";

/// The narrowest window, as its width over its height, that the datapad is
/// drawn in. A narrower one, such as a 4:3 window, leaves too little of the
/// world beside it, so the menu is the page there.
const DATAPAD_SHAPE: f32 = 1.5;

/// Whether the graphics menu docks as the datapad beside the world on a
/// window of `window` pixels: the window is at least `DATAPAD_SHAPE` wide,
/// and no conversation or cutscene holds the screen. A window with no
/// height, as one not yet sized, has no datapad.
pub fn docks(window: (f32, f32), vm: &ViewModel) -> bool {
    window.1 > 0.0 && window.0 >= window.1 * DATAPAD_SHAPE && vm.dialog.is_none() && !vm.camera_feed
}

/// The tabs, their buttons, and what each one's Defaults button resets
/// (`game::settings`).
const TABS: [(&str, &str, &str); 3] = [
    ("BTN_TAB0", strings::TAB_DISPLAY, "options_graphics_display"),
    ("BTN_TAB1", strings::TAB_QUALITY, "options_graphics_quality"),
    (
        "BTN_TAB2",
        strings::TAB_LIGHTING,
        "options_graphics_lighting",
    ),
];

/// The row copies of the layouts and their parts.
const COPIES: usize = 16;
const ROWS: Numbered = Numbered::new("BTN_ROW#", COPIES);
const NAMES: Numbered = Numbered::new("LBL_NAME#", COPIES);
const SUBS: Numbered = Numbered::new("LBL_SUB#", COPIES);
const MINUS: Numbered = Numbered::new("LBL_DEC#", COPIES);
const PLUS: Numbered = Numbered::new("LBL_INC#", COPIES);
const VALUES: Numbered = Numbered::new("LBL_VAL#", COPIES);
const SLIDERS: Numbered = Numbered::new("SLI_ROW#", COPIES);
const SLID: Numbered = Numbered::new("LBL_SVAL#", COPIES);
const PARTS: [Numbered; 8] = [ROWS, NAMES, SUBS, MINUS, PLUS, VALUES, SLIDERS, SLID];

/// The box the rows are in, which draws their scroll bar.
const ROW_BOX: &str = "LB_ROWBOX";
const DESCRIPTION: &str = "LB_DESC";
/// The datapad's header box, which holds the title and Fullscreen.
const HEADER: &str = "LBL_HEADER";
const TITLE: &str = "LBL_TITLE";
const BACK: &str = "BTN_BACK";

/// What a row shows and changes.
#[derive(Clone, Copy)]
enum Kind {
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
struct Row {
    key: &'static str,
    name: &'static str,
    help: &'static str,
    kind: Kind,
    /// It tunes the row above it, and is indented under it.
    sub: bool,
    /// The player judges it by eye, so it is best set during play.
    seen: bool,
    /// It needs a graphics card that traces rays, and is hidden without one.
    rays: bool,
}

const fn row(key: &'static str, name: &'static str, help: &'static str, kind: Kind) -> Row {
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

const fn sub(row: Row) -> Row {
    Row { sub: true, ..row }
}

const fn unseen(row: Row) -> Row {
    Row { seen: false, ..row }
}

const fn rays(row: Row) -> Row {
    Row { rays: true, ..row }
}

const DISPLAY: [Row; 6] = [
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

const QUALITY: [Row; 12] = [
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
];

const LIGHTING_AND_EFFECTS: [Row; 16] = [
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

const PAGES: [&[Row]; 3] = [&DISPLAY, &QUALITY, &LIGHTING_AND_EFFECTS];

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

/// The frame rate limits offered, from none up to the refresh rates of
/// common screens.
const FRAME_LIMITS: &[&str] = &["0", "30", "60", "90", "120", "144", "165", "240"];

const OVERLAY_KEYS: &[(&str, &str)] = &[
    ("off", strings::OVERLAY_OFF),
    ("insert", strings::OVERLAY_INSERT),
    ("home", strings::OVERLAY_HOME),
    ("f11", strings::OVERLAY_F11),
];

const GRAPHICS_PRESETS: &[(&str, &str)] = &[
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
const LIGHTING: &[(&str, &str)] = &[
    ("classic", strings::LIGHTING_CLASSIC),
    ("enhanced", strings::LIGHTING_ENHANCED),
    (BAKED, strings::LIGHTING_BAKED),
];

/// Sharpening's steps. 35% is the default.
const SHARPENINGS: &[(&str, &str)] = &[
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
const SHADOWS: &[(&str, &str)] = &[
    ("off", strings::SHADOWS_OFF),
    ("low", strings::SHADOWS_LOW),
    ("high", strings::SHADOWS_HIGH),
    (ULTRA, strings::SHADOWS_ULTRA),
];

const AMBIENT_OCCLUSION: &[(&str, &str)] = &[
    ("off", strings::AMBIENT_OCCLUSION_OFF),
    ("low", strings::AMBIENT_OCCLUSION_LOW),
    ("medium", strings::AMBIENT_OCCLUSION_MEDIUM),
    ("high", strings::AMBIENT_OCCLUSION_HIGH),
];

/// Effects Quality: particles drawn at the frame's size, or at half its
/// width and height.
const EFFECTS: &[(&str, &str)] = &[
    ("low", strings::EFFECTS_LOW),
    ("high", strings::EFFECTS_HIGH),
];

/// Anisotropic Filtering: how many samples a texture seen at a shallow
/// angle takes.
const ANISOTROPY: &[(&str, &str)] = &[
    ("1", strings::ANISOTROPY_OFF),
    ("2", strings::ANISOTROPY_2X),
    ("4", strings::ANISOTROPY_4X),
    ("8", strings::ANISOTROPY_8X),
    ("16", strings::ANISOTROPY_16X),
];

/// Cloth Physics: which characters' robes and capes move with physics.
const CLOTH: &[(&str, &str)] = &[
    ("off", strings::CLOTH_OFF),
    ("low", strings::CLOTH_LOW),
    ("medium", strings::CLOTH_MEDIUM),
    ("high", strings::CLOTH_HIGH),
];

const TONEMAPS: &[(&str, &str)] = &[
    ("agx", strings::TONEMAP_AGX),
    ("agx_punchy", strings::TONEMAP_AGX_PUNCHY),
    ("aces", strings::TONEMAP_ACES),
    ("rolloff", strings::TONEMAP_ROLLOFF),
    ("off", strings::TONEMAP_OFF),
];

const BLOOMS: &[(&str, &str)] = &[
    ("0.00", strings::BLOOM_OFF),
    ("0.25", "25%"),
    ("0.50", "50%"),
    ("0.75", "75%"),
    ("1.00", "100%"),
    ("1.25", "125%"),
    ("1.50", "150%"),
    ("2.00", "200%"),
];

const EXPOSURE_BIASES: &[(&str, &str)] = &[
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

const PERCENT_25_150: &[(&str, &str)] = &[
    ("0.25", "25%"),
    ("0.50", "50%"),
    ("0.75", "75%"),
    ("1.00", "100%"),
    ("1.25", "125%"),
    ("1.50", "150%"),
];

const PERCENT_25_200: &[(&str, &str)] = &[
    ("0.25", "25%"),
    ("0.50", "50%"),
    ("0.75", "75%"),
    ("1.00", "100%"),
    ("1.25", "125%"),
    ("1.50", "150%"),
    ("1.75", "175%"),
    ("2.00", "200%"),
];

const RT_DIRECTS: &[(&str, &str)] = &[
    ("off", strings::RT_DIRECT_OFF),
    ("auto", strings::RT_DIRECT_AUTO),
    ("all", strings::RT_DIRECT_ALL),
];

const WATERS: &[(&str, &str)] = &[
    ("classic", strings::WATER_CLASSIC),
    ("enhanced", strings::WATER_ENHANCED),
];

const SSRS: &[(&str, &str)] = &[
    ("off", strings::SSR_OFF),
    ("half", strings::SSR_HALF),
    ("full", strings::SSR_FULL),
];

const VOLUMETRICS: &[(&str, &str)] = &[
    ("off", strings::VOLUMETRICS_OFF),
    ("low", strings::VOLUMETRICS_LOW),
    ("high", strings::VOLUMETRICS_HIGH),
];

/// The anti-aliasing's methods, as the Anti-Aliasing row names them.
/// FSR comes after TAA because both work on every graphics card, and DLAA
/// and DLSS need an NVIDIA one.
const METHODS: [&str; 7] = [
    strings::ANTI_ALIASING_OFF,
    strings::ANTI_ALIASING_2X,
    strings::ANTI_ALIASING_4X,
    strings::ANTI_ALIASING_TAA,
    strings::ANTI_ALIASING_FSR,
    strings::ANTI_ALIASING_DLAA,
    strings::ANTI_ALIASING_DLSS,
];
const OFF: usize = 0;
const TAA: usize = 3;
const FSR: usize = 4;
const DLAA: usize = 5;
const DLSS: usize = 6;

/// Every value of `display.msaa`, as `game::temporal` names them.
pub const ANTIALIAS_VALUES: [&str; 18] = [
    "1",
    "2",
    "4",
    "taa",
    "taa_quality",
    "taa_balanced",
    "taa_performance",
    "taa_ultra_performance",
    "dlaa",
    "dlss_quality",
    "dlss_balanced",
    "dlss_performance",
    "dlss_ultra_performance",
    "fsr_native",
    "fsr_quality",
    "fsr_balanced",
    "fsr_performance",
    "fsr_ultra_performance",
];

/// The upscaling's tiers, as the Upscaling Quality row names them. TAA
/// and FSR have every tier, and DLSS has every tier but Native.
const TIERS: [&str; 5] = [
    strings::UPSCALING_NATIVE,
    strings::UPSCALING_QUALITY,
    strings::UPSCALING_BALANCED,
    strings::UPSCALING_PERFORMANCE,
    strings::UPSCALING_ULTRA_PERFORMANCE,
];
const TIER_NAMES: [&str; 5] = [
    "",
    "_quality",
    "_balanced",
    "_performance",
    "_ultra_performance",
];

/// The value of `display.msaa` as the game reads it (`game::temporal`):
/// `off` is `1`, and anything unknown is `4`.
fn antialias(vm: &ViewModel) -> &str {
    let value = setting(vm, ANTIALIAS).trim();
    if value.eq_ignore_ascii_case("off") {
        return "1";
    }
    if ANTIALIAS_VALUES.contains(&value) {
        value
    } else {
        "4"
    }
}

/// Whether `method` has upscaling tiers: TAA, FSR and DLSS.
fn tiered(method: usize) -> bool {
    matches!(method, TAA | FSR | DLSS)
}

/// The lowest tier `method` has. DLSS has no Native.
fn lowest_tier(method: usize) -> usize {
    usize::from(method == DLSS)
}

/// The method and the tier `display.msaa`'s `value` is. Every value maps
/// onto exactly one pair. A method with no tiers has tier 0.
fn method_and_tier(value: &str) -> (usize, usize) {
    let tier = |rest: &str| {
        TIER_NAMES
            .iter()
            .position(|tier| *tier == rest)
            .unwrap_or(0)
    };
    match value {
        "1" => (OFF, 0),
        "2" => (1, 0),
        "4" => (2, 0),
        "dlaa" => (DLAA, 0),
        "fsr_native" => (FSR, 0),
        _ => match (value.strip_prefix("taa"), value.strip_prefix("fsr")) {
            (Some(rest), _) => (TAA, tier(rest)),
            (_, Some(rest)) => (FSR, tier(rest)),
            _ => (DLSS, tier(value.strip_prefix("dlss").unwrap_or("")).max(1)),
        },
    }
}

/// The value of `display.msaa` for `method` at `tier`. DLSS at Native is
/// DLSS at Quality.
fn antialias_value(method: usize, tier: usize) -> String {
    match method {
        OFF => "1".into(),
        1 => "2".into(),
        2 => "4".into(),
        TAA => format!("taa{}", TIER_NAMES[tier]),
        FSR if tier == 0 => "fsr_native".into(),
        FSR => format!("fsr{}", TIER_NAMES[tier]),
        DLAA => "dlaa".into(),
        _ => format!("dlss{}", TIER_NAMES[tier.max(1)]),
    }
}

/// Every value of `display.msaa` that does not come back the same after
/// being split into a method and a tier and joined again.
pub fn antialias_round_trip_faults() -> Vec<String> {
    ANTIALIAS_VALUES
        .iter()
        .filter(|value| {
            let (method, tier) = method_and_tier(value);
            antialias_value(method, tier) != **value
        })
        .map(|value| value.to_string())
        .collect()
}

fn classic_lighting(vm: &ViewModel) -> bool {
    !matches!(setting(vm, LIGHTING_KEY), "enhanced" | BAKED)
}

/// Whether the anti-aliasing blends frames together: TAA, FSR, DLAA or
/// DLSS, at any upscaling tier.
fn temporal(vm: &ViewModel) -> bool {
    !matches!(antialias(vm), "1" | "2" | "4")
}

/// Whether the world is drawn with one sample a pixel, as screen-space
/// reflections, contact shadows and volumetrics need. Anti-aliasing at Off
/// or a temporal method draws it so, and 2x or 4x does not.
fn single_sample(vm: &ViewModel) -> bool {
    !matches!(antialias(vm), "2" | "4")
}

/// Whether ambient occlusion can run: Enhanced lighting and a temporal
/// anti-aliasing method.
fn ao_can_run(vm: &ViewModel) -> bool {
    !classic_lighting(vm) && temporal(vm)
}

/// Whether screen-space reflections, contact shadows and volumetrics can
/// run: Enhanced lighting and one sample a pixel.
fn screen_space_can_run(vm: &ViewModel) -> bool {
    !classic_lighting(vm) && single_sample(vm)
}

/// Whether rays are traced: the card traces rays, the lighting is
/// Enhanced, Shadows is at Ultra and the anti-aliasing is temporal.
fn rays_traced(vm: &ViewModel) -> bool {
    vm.ultra_shadows && !classic_lighting(vm) && setting(vm, SHADOWS_KEY) == ULTRA && temporal(vm)
}

/// Whether the setting `key` is one of `off`, `0` and `false`.
fn turned_off(vm: &ViewModel, key: &str, unset: bool) -> bool {
    match setting(vm, key).trim().to_ascii_lowercase().as_str() {
        "" => unset,
        "off" | "0" | "false" => true,
        _ => false,
    }
}

/// Why the row `row` cannot be changed now, from the other settings. None
/// when it can.
fn lock(vm: &ViewModel, row: &Row) -> Option<&'static str> {
    let enhanced = !classic_lighting(vm);
    let screen_space = screen_space_can_run(vm);
    let rays = rays_traced(vm);
    let needs = |can: bool, why: &'static str| (!can).then_some(why);
    match (row.key, row.kind) {
        (ANTIALIAS, Kind::Tier) => needs(
            tiered(method_and_tier(antialias(vm)).0),
            strings::NEEDS_UPSCALER,
        ),
        (SHARPENING, _) => needs(temporal(vm), strings::NEEDS_TEMPORAL),
        (AO_KEY, _) => needs(ao_can_run(vm), strings::NEEDS_AO_RUN),
        ("display.ao_strength", _) => needs(ao_can_run(vm), strings::NEEDS_AO_RUN)
            .or(needs(!turned_off(vm, AO_KEY, true), strings::NEEDS_AO_ON)),
        ("display.effects", _) => needs(!screen_space, strings::EFFECTS_FULL_SIZE),
        (
            "display.tonemap"
            | "display.bloom"
            | "display.exposure_bias"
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
fn modes(vm: &ViewModel) -> Vec<&str> {
    let mut modes: Vec<&str> = Vec::new();
    for choice in &vm.displays {
        if !modes.contains(&choice.mode.as_str()) {
            modes.push(&choice.mode);
        }
    }
    modes
}

fn mode_name(mode: &str) -> &'static str {
    match mode {
        "window" => strings::WINDOWED,
        "borderless" => strings::BORDERLESS,
        _ => strings::FULL_SCREEN,
    }
}

/// A display's size as the Resolution row shows it: `1920 x 1080`. A
/// borderless window has the screen's size, which its label ends with.
fn size_name(choice: &DisplayChoice) -> String {
    match choice.size.split_once('x') {
        Some((width, height)) => format!("{width} x {height}"),
        None => (choice.label.split_once(' '))
            .map_or_else(|| choice.label.clone(), |(_, size)| size.to_string()),
    }
}

/// How the menu shows now.
#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    /// In the datapad, docked to the left of the world.
    Datapad,
    /// On KOTOR's options page, during play, by the player's choice or for
    /// a window narrower than `DATAPAD_SHAPE`.
    PageInPlay,
    /// On KOTOR's options page, from the main menu.
    PageFromMenu,
}

/// Where the rows' parts are, as `fit_drawn` laid them out, for the
/// pointer: each row copy's minus arrow, plus arrow and slider, and the
/// box the rows scroll in with its scroll bar.
#[derive(Clone, Default)]
struct Places {
    minus: Vec<Rect>,
    plus: Vec<Rect>,
    sliders: Vec<Rect>,
    rows: Rect,
    bar: Option<Rect>,
}

pub struct Graphics {
    view: View,
    tab: usize,
    /// The row the description tells, of the open tab.
    row: usize,
    /// The first row shown.
    first: usize,
    /// How many rows fit in the box (`fit_drawn`).
    shown: usize,
    /// The window mode and size chosen but not applied yet. They are kept
    /// by name, since `vm.displays` changes as the window does.
    staged: Option<(String, String)>,
    /// The card traces rays, so the ray-traced rows show.
    rays: bool,
    /// The datapad may show: the window is wide enough for it
    /// (`DATAPAD_SHAPE`), and no conversation or cutscene holds the screen
    /// with its own camera.
    docks: bool,
    /// The row copy the focus is on, if one has it.
    focus: Option<usize>,
    places: Places,
    /// The width of each slider value's words (`fit_drawn`), for the dark
    /// plate under them.
    widths: BTreeMap<String, f32>,
    /// The pointer pressed an arrow or a slider this frame, so the row's
    /// own press does not step it again (`clicked`).
    took_click: bool,
    /// The row copy whose slider the pointer drags.
    dragging: Option<usize>,
    /// The control the focus goes to when the layout is loaded again.
    refocus: &'static str,
    /// The focus goes back to the row `row` when the layout is loaded again
    /// (`fit_drawn`), as a pad's X swapped the view from it.
    refocus_row: bool,
    /// What `fit_drawn` measured with changed (the ray-traced rows came or
    /// went), so the layout is laid out again.
    reshape: bool,
    /// The player chose the page over the datapad in this visit to the
    /// menus (`Visit::graphics_page`).
    page_chosen: bool,
    /// It opened over another screen, so the datapad arrives with its move.
    over: bool,
    /// The view has been chosen once, when the screen opened.
    placed: bool,
    /// The datapad's move, and how far into it it is, in seconds.
    moving: Option<(Move, f32)>,
    /// The upscaling tier of the last TAA, FSR or DLSS chosen while the
    /// screen is open. A method with no tiers keeps it for the next that
    /// has.
    tier: usize,
    /// The width the description's scroll bar takes from its words and the
    /// room kept under them (`fit_under`), on the datapad.
    desc_room: Under,
}

/// The tier to remember on leaving `method` at `tier`, when `kept` was
/// remembered before. DLSS has no Native tier and shows Quality in its
/// place, so DLSS left at Quality keeps a Native that TAA or FSR had.
fn tier_left(method: usize, tier: usize, kept: usize) -> usize {
    if method == DLSS && tier == 1 && kept == 0 {
        kept
    } else {
        tier
    }
}

impl Graphics {
    pub fn new(vm: &ViewModel) -> Graphics {
        Graphics {
            view: View::PageFromMenu,
            tab: 0,
            row: 0,
            first: 0,
            shown: COPIES,
            staged: None,
            rays: vm.ultra_shadows,
            docks: true,
            focus: None,
            places: Places::default(),
            widths: BTreeMap::new(),
            took_click: false,
            dragging: None,
            refocus: "BTN_ROW0",
            refocus_row: false,
            reshape: false,
            page_chosen: false,
            over: false,
            placed: false,
            moving: None,
            tier: method_and_tier(antialias(vm)).1,
            desc_room: Under::default(),
        }
    }

    /// The datapad's move `kind` starts.
    fn start(&mut self, kind: Move) {
        self.moving = Some((kind, 0.0));
    }

    /// Back on the datapad plays its move back to the options page. Back on
    /// the page returns at once.
    fn back_to_menu(&mut self, out: &mut Vec<Intent>) {
        match self.view {
            View::Datapad => self.start(Move::ToMenu),
            View::PageInPlay | View::PageFromMenu => out.push(Intent::Close),
        }
    }

    /// The open tab's rows, without those this card cannot use.
    fn rows(&self) -> Vec<&'static Row> {
        rows_of(self.tab, self.rays)
    }

    /// The row a copy shows, and where it is in the tab, if it shows one.
    fn row_of(&self, copy: usize) -> Option<(usize, &'static Row)> {
        let at = self.first + copy;
        (copy < self.shown)
            .then(|| {
                (PAGES[self.tab].iter())
                    .filter(|row| self.rays || !row.rays)
                    .nth(at)
                    .map(|row| (at, row))
            })
            .flatten()
    }

    fn open_tab(&mut self, tab: usize) {
        self.tab = tab;
        self.row = 0;
        self.first = 0;
        self.dragging = None;
    }

    /// Scrolls the rows `by` rows down, or up when negative. A slider being
    /// dragged is let go, since another row takes its place.
    fn scroll(&mut self, by: i32) {
        let last = self.rows().len().saturating_sub(self.shown);
        let first = (self.first as i32 + by).clamp(0, last as i32) as usize;
        if first != self.first {
            self.dragging = None;
        }
        self.first = first;
    }

    /// The place in `vm.displays` of the staged window mode and size, if
    /// the display still offers them.
    fn staged_at(&self, vm: &ViewModel) -> Option<usize> {
        let (mode, size) = self.staged.as_ref()?;
        vm.displays
            .iter()
            .position(|choice| choice.mode == *mode && choice.size == *size)
    }

    /// Stages the window mode and size at `at` in `vm.displays`.
    fn stage(&mut self, at: usize, vm: &ViewModel) {
        self.staged = vm
            .displays
            .get(at)
            .map(|choice| (choice.mode.clone(), choice.size.clone()));
    }

    /// The display the window mode and resolution rows show: the staged
    /// one, else the window's own.
    fn display<'a>(&self, vm: &'a ViewModel) -> Option<(usize, &'a DisplayChoice)> {
        let at = self
            .staged_at(vm)
            .or_else(|| vm.displays.iter().position(|choice| choice.current))?;
        vm.displays.get(at).map(|choice| (at, choice))
    }

    /// Whether the staged window mode and size differ from the window's.
    fn staged(&self, vm: &ViewModel) -> bool {
        self.staged_at(vm)
            .is_some_and(|at| vm.displays.get(at).is_some_and(|choice| !choice.current))
    }

    /// The upscaling tier the Upscaling Quality row shows: that of TAA,
    /// FSR or DLSS, or the one kept while another method is chosen.
    fn tier(&self, vm: &ViewModel) -> usize {
        match method_and_tier(antialias(vm)) {
            (method, tier) if tiered(method) => tier,
            _ => self.tier,
        }
    }

    /// `row`'s value as the row shows it.
    fn shown(&self, vm: &ViewModel, row: &Row) -> String {
        match row.kind {
            Kind::Step(values) | Kind::Slide(values, _) => values.shown(vm, row.key),
            Kind::Toggle(default) => if set_or(vm, row.key, default) {
                strings::ON
            } else {
                strings::OFF
            }
            .to_string(),
            // Before the game has listed the window's modes, the saved
            // ones show.
            Kind::WindowMode => (self.display(vm))
                .map_or_else(
                    || match setting(vm, "display.mode") {
                        "" => "",
                        mode => mode_name(mode),
                    },
                    |(_, choice)| mode_name(&choice.mode),
                )
                .to_string(),
            Kind::Resolution => self.display(vm).map_or_else(
                || setting(vm, "display.size").replacen('x', " x ", 1),
                |(_, choice)| size_name(choice),
            ),
            Kind::Method => match method_and_tier(antialias(vm)).0 {
                FSR if vm.fsr_failed => strings::ANTI_ALIASING_FSR_FAILED.to_string(),
                method => METHODS[method].to_string(),
            },
            Kind::Tier => TIERS[self.tier(vm)].to_string(),
        }
    }

    /// Steps the row at `at` of the open tab, `back` or on. A stepped row
    /// wraps when `wraps`, as a press on the row does, and stops at its
    /// ends otherwise, as the arrows do. A locked row does not change.
    /// Returns whether it changed.
    fn step(
        &mut self,
        at: usize,
        back: bool,
        wraps: bool,
        vm: &ViewModel,
        out: &mut Vec<Intent>,
    ) -> bool {
        let Some(row) = self.rows().get(at).copied() else {
            return false;
        };
        if lock(vm, row).is_some() {
            return false;
        }
        let mut set = |value: String| {
            out.push(Intent::Setting(row.key.into(), value));
            true
        };
        match row.kind {
            Kind::Step(values) => {
                let Some(next) = values.stepped(vm, row.key, back) else {
                    return false;
                };
                let (now, _) = values.chosen(vm, row.key);
                let wrapped = if back { next > now } else { next < now };
                if wrapped && !wraps {
                    return false;
                }
                set(values.value(next).into())
            }
            Kind::Slide(values, _) => {
                let (now, _) = values.chosen(vm, row.key);
                let next = if back {
                    now.checked_sub(1)
                } else {
                    Some(now + 1).filter(|next| *next < values.count())
                };
                next.is_some_and(|next| set(values.value(next).into()))
            }
            Kind::Toggle(default) => set((!set_or(vm, row.key, default)).to_string()),
            Kind::Method => {
                let (method, tier) = method_and_tier(antialias(vm));
                if tiered(method) {
                    self.tier = tier_left(method, tier, self.tier);
                }
                let tier = self.tier;
                let count = METHODS.len();
                let next = (1..count)
                    .map(|steps| {
                        let by = if back { count - steps } else { steps };
                        (method + by) % count
                    })
                    .filter(|next| wraps || (*next < method) == back)
                    .map(|next| antialias_value(next, tier))
                    .find(|value| offered(vm, ANTIALIAS, value));
                next.is_some_and(set)
            }
            Kind::Tier => {
                let (method, tier) = method_and_tier(antialias(vm));
                let lowest = lowest_tier(method);
                let count = TIERS.len();
                let next = (1..count)
                    .map(|steps| {
                        let by = if back { count - steps } else { steps };
                        (tier + by) % count
                    })
                    .filter(|next| *next >= lowest)
                    .filter(|next| wraps || (*next < tier) == back)
                    .find(|next| offered(vm, ANTIALIAS, &antialias_value(method, *next)));
                let Some(next) = next else {
                    return false;
                };
                self.tier = next;
                set(antialias_value(method, next))
            }
            Kind::WindowMode => {
                let Some((at, choice)) = self.display(vm) else {
                    return false;
                };
                let modes = modes(vm);
                let Some(now) = modes.iter().position(|mode| *mode == choice.mode) else {
                    return false;
                };
                let next = if back {
                    now.checked_sub(1).or(wraps.then(|| modes.len() - 1))
                } else {
                    Some(now + 1)
                        .filter(|next| *next < modes.len())
                        .or(wraps.then_some(0))
                };
                let Some(mode) = next
                    .and_then(|next| modes.get(next))
                    .filter(|_| modes.len() > 1)
                else {
                    return false;
                };
                // The same size in the new mode where it has it, else its
                // first.
                let same = |other: &DisplayChoice| other.mode == *mode && other.size == choice.size;
                let next = (vm.displays.iter().position(same))
                    .or_else(|| vm.displays.iter().position(|other| other.mode == *mode))
                    .unwrap_or(at);
                self.stage(next, vm);
                true
            }
            Kind::Resolution => {
                let Some((at, choice)) = self.display(vm) else {
                    return false;
                };
                let sizes: Vec<usize> = (0..vm.displays.len())
                    .filter(|other| vm.displays[*other].mode == choice.mode)
                    .collect();
                let Some(now) = sizes.iter().position(|other| *other == at) else {
                    return false;
                };
                let next = if back {
                    now.checked_sub(1).or(wraps.then(|| sizes.len() - 1))
                } else {
                    Some(now + 1)
                        .filter(|next| *next < sizes.len())
                        .or(wraps.then_some(0))
                };
                match next.filter(|next| *next != now) {
                    Some(next) => {
                        self.stage(sizes[next], vm);
                        true
                    }
                    None => false,
                }
            }
        }
    }

    /// Moves the slider of the row at `at` to `share` of its length, at the
    /// nearest of its values.
    fn slide_to(&self, at: usize, share: f32, vm: &ViewModel, out: &mut Vec<Intent>) {
        let Some(row) = self.rows().get(at).copied() else {
            return;
        };
        let Kind::Slide(values, _) = row.kind else {
            return;
        };
        if lock(vm, row).is_some() {
            return;
        }
        let last = values.count().saturating_sub(1);
        let next = (share.clamp(0.0, 1.0) * last as f32).round() as usize;
        if next != values.chosen(vm, row.key).0 {
            out.push(Intent::Setting(row.key.into(), values.value(next).into()));
        }
    }

    /// The description box's words: why the row is locked, that the last
    /// change went back, what the area has of what it changes, its own
    /// help, and from the main menu that a setting judged by eye is best
    /// set during play.
    fn description(&self, vm: &ViewModel) -> String {
        let Some(row) = self.rows().get(self.row).copied() else {
            return String::new();
        };
        let mut parts: Vec<String> = lock(vm, row).map(str::to_string).into_iter().collect();
        let value = antialias(vm);
        let (method, tier) = method_and_tier(value);
        if row.key == ANTIALIAS && method == FSR && vm.fsr_failed {
            parts.push(strings::fsr_failed_help(
                antialias_label(value),
                antialias_label(&antialias_value(TAA, tier)),
            ));
        }
        if vm.graphics_reverted {
            parts.push(
                if vm.keep_display {
                    strings::DISPLAY_REVERTED
                } else {
                    strings::GRAPHICS_REVERTED
                }
                .into(),
            );
        }
        let area = vm.area_has.filter(|_| self.view != View::PageFromMenu);
        match row.key {
            "display.water" if area.is_some_and(|area| !area.water) => {
                parts.push(strings::NO_WATER.into())
            }
            "display.grass" if area.is_some_and(|area| !area.grass) => {
                parts.push(strings::NO_GRASS.into())
            }
            _ => {}
        }
        let help = match row.key {
            LIGHTING_KEY if vm.baked_lighting => strings::LIGHTING_BAKED_HELP,
            _ => row.help,
        };
        parts.push(key_mapping::with_bindings(help, vm));
        if row.key == ANTIALIAS
            && matches!(row.kind, Kind::Method)
            && ao_can_run(vm)
            && !turned_off(vm, AO_KEY, true)
        {
            parts.push(strings::ANTI_ALIASING_AO_ACTIVE_NOTE.into());
        }
        let shows = match row.key {
            "display.volumetrics" => Some(strings::VOLUMETRICS_SHOWN),
            "display.effects" => Some(strings::EFFECTS_SHOWN),
            "display.soft_particles" => Some(strings::SOFT_PARTICLES_SHOWN),
            _ => None,
        };
        parts.extend(shows.map(str::to_string));
        if self.view == View::PageFromMenu && row.seen {
            parts.push(strings::SEEN_IN_PLAY.into());
        }
        parts.join("\n\n")
    }

    /// The Defaults button's page of settings, the open tab's
    /// (`game::settings`).
    fn defaults(&self) -> &'static str {
        TABS[self.tab].2
    }
}

/// The window sizes a display offers, as the game reads them, for the
/// catalogue's stories.
pub fn stand_in(
    source: &mut dyn crate::catalogue::Source,
    vm: &mut crate::vm::ViewModel,
) -> Result<(), String> {
    vm.displays = source.displays();
    Ok(())
}

/// The settings the graphics menu's rows change, on every tab, each once.
pub fn keys() -> impl Iterator<Item = &'static str> {
    let mut seen = std::collections::BTreeSet::new();
    (0..TABS.len())
        .flat_map(|tab| rows_of(tab, true).into_iter().map(|row| row.key))
        .filter(move |key| seen.insert(*key))
}

/// The rows of tab `tab`, without the ray-traced ones unless `rays`.
fn rows_of(tab: usize, rays: bool) -> Vec<&'static Row> {
    PAGES[tab].iter().filter(|row| rays || !row.rays).collect()
}

/// Every value a row may show, for the widest of them (`fit_drawn`).
fn every_value(row: &Row) -> Vec<String> {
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
fn centre(values: Values, normal: Option<&str>) -> Option<f32> {
    let last = values.count().saturating_sub(1).max(1) as f32;
    let at = (0..values.count()).find(|at| Some(values.value(*at)) == normal)?;
    let share = at as f32 / last;
    (share > 0.0 && share < 1.0).then_some(share)
}

/// The buttons along the bottom, left to right, and the longest words each
/// may show. The page has no Quit.
const BUTTONS: [(&str, &[&str]); 4] = [
    (BACK, &[strings::BACK, strings::BACK_TO_MENU]),
    ("BTN_DEFAULT", &[strings::DEFAULTS]),
    ("BTN_APPLY", &[strings::APPLY]),
    ("BTN_QUIT", &[strings::QUIT]),
];

/// The button at the right end of the header, and the longest words it may
/// show.
const VIEW_BUTTON: (&str, &[&str]) = ("BTN_VIEW", &[strings::FULLSCREEN, strings::VIEW_IN_GAME]);

/// The width, in layout pixels, that `words` need on the button `tag` of
/// `gui`: the widest of them in the button's font, with the frame's border
/// each side, inside which the words are drawn. None when the button or
/// its font is missing.
fn needed(
    gui: &Gui,
    textures: &mut dyn Textures,
    source: Source,
    tag: &str,
    words: &[&str],
) -> Option<f32> {
    let (font, room) = font_and_room(gui, textures, source, tag)?;
    Some(
        words
            .iter()
            .map(|words| font.measure(words.as_bytes()) + room)
            .fold(0.0_f32, f32::max),
    )
}

/// The font of the button `tag` of `gui`, and the width its frame's border
/// takes each side of its words, in layout pixels. None when the button or
/// its font is missing.
fn font_and_room(
    gui: &Gui,
    textures: &mut dyn Textures,
    source: Source,
    tag: &str,
) -> Option<(std::sync::Arc<asset_odyssey::font::Font>, f32)> {
    let control = gui.find(tag)?;
    let font = (control.text.as_ref())
        .and_then(|text| textures.font(source, &text.font))
        .map(|(_, font)| font)?;
    let border = (control.border.as_ref()).map_or(0.0, |border| {
        border.dimension.max(0) as f32 * textures.sizing().pixel
    });
    Some((font, 2.0 * border + 2.0))
}

/// Makes the tabs as wide as their names. The page does it only where a
/// layout's tab is narrower than its name, and the datapad always does it.
/// The tabs keep the span and the gaps of the layout's tabs. Each tab is as
/// wide as its name, with the same room on each side of it. Where the names
/// are wider than the span, the tabs share the span by their names' widths.
/// A name still too wide for its tab wraps, and the tabs grow down until
/// every line of it shows. The boxes under the tabs then move down by as
/// much, and the rows' box and the description's box lose that much
/// height.
fn fit_tabs(gui: &mut Gui, textures: &mut dyn Textures, source: Source, view: View) {
    let shown: Vec<(&str, &str, Rect, f32)> = TABS
        .iter()
        .filter_map(|(tag, words, _)| {
            let extent = gui.find(tag)?.extent;
            Some((
                *tag,
                *words,
                extent,
                needed(gui, textures, source, tag, &[words])?,
            ))
        })
        .collect();
    let (Some(&(.., first, _)), Some(&(.., last, _))) = (shown.first(), shown.last()) else {
        return;
    };
    if shown.len() < 2
        || (view != View::Datapad
            && shown
                .iter()
                .all(|(.., extent, need)| extent.width as f32 >= *need))
    {
        return;
    }
    let gaps = (shown.len() - 1) as f32;
    let gap = (shown[1].2.left - first.left - first.width).max(0) as f32;
    let span = (last.left + last.width - first.left) as f32 - gaps * gap;
    let needs: f32 = shown.iter().map(|(.., need)| need).sum();
    let widths: Vec<f32> = shown
        .iter()
        .map(|(.., need)| {
            if needs <= span {
                need + (span - needs) / shown.len() as f32
            } else {
                need * span / needs
            }
        })
        .collect();
    let mut tall = first.height as f32;
    let mut at = first.left as f32;
    for ((tag, words, ..), width) in shown.iter().zip(&widths) {
        if let Some((font, room)) = font_and_room(gui, textures, source, tag) {
            let lines = crate::paint::wrap(&font, words.as_bytes(), width - room).len();
            if lines > 1 {
                tall = tall.max(lines as f32 * font.line_height());
            }
        }
        if let Some(control) = crate::layout_files::find_mut(&mut gui.controls, tag) {
            control.extent.left = at.round() as i32;
            control.extent.width = (at + width).round() as i32 - control.extent.left;
        }
        at += width + gap;
    }
    let grown = (tall.ceil() as i32 - first.height).max(0);
    if grown == 0 {
        return;
    }
    let bottom = first.top + first.height;
    for (tag, ..) in &shown {
        if let Some(control) = crate::layout_files::find_mut(&mut gui.controls, tag) {
            control.extent.height += grown;
        }
    }
    let below = |control: &Control| control.extent.top >= bottom;
    for tag in ["LBL_BAR1", "LBL_BAR2", "BTN_ROW0", "BTN_ROW1"] {
        if let Some(control) = crate::layout_files::find_mut(&mut gui.controls, tag)
            && below(control)
        {
            control.extent.top += grown;
        }
    }
    // A description under the row box keeps its place, since the row box
    // keeps its bottom.
    let rows_end = crate::layout_files::find_mut(&mut gui.controls, ROW_BOX)
        .map(|rows| rows.extent.top + rows.extent.height);
    for tag in [ROW_BOX, DESCRIPTION] {
        if let Some(control) = crate::layout_files::find_mut(&mut gui.controls, tag)
            && below(control)
            && (tag == ROW_BOX || rows_end.is_none_or(|end| control.extent.top < end))
        {
            control.extent.top += grown;
            control.extent.height -= grown;
        }
    }
}

/// The buttons along the bottom made as wide as their words where the
/// layout's are narrower. The first keeps its left edge. The row may then
/// spread as wide as the header (`LBL_HEADER`, else `LBL_TITLE`), and a
/// last button that ends
/// at the header's right edge keeps that edge. Where the row is then too
/// wide, the gaps between the buttons shrink first, then the buttons wider
/// than their words give up their spare width. Where the words are still
/// too wide, the buttons share the width by their words' widths.
///
/// On the datapad the buttons fill the header's width with the
/// layout's gaps and are equally wide. A button whose words need more is
/// as wide as they need, and the others share what is left equally. Only
/// where that leaves a button too narrow for its words does the rule above
/// apply.
fn fit_buttons(gui: &mut Gui, textures: &mut dyn Textures, source: Source, view: View) {
    let shown: Vec<(&str, Rect, f32)> = BUTTONS
        .iter()
        .filter_map(|(tag, words)| {
            let extent = gui.find(tag)?.extent;
            Some((*tag, extent, needed(gui, textures, source, tag, words)?))
        })
        .collect();
    let (Some(&(_, first, _)), Some(&(_, last, _))) = (shown.first(), shown.last()) else {
        return;
    };
    if shown.len() < 2
        || (view != View::Datapad
            && shown
                .iter()
                .all(|(_, extent, need)| extent.width as f32 >= *need))
    {
        return;
    }
    let ends = |rect: Rect| (rect.left + rect.width) as f32;
    let header = (gui.find(HEADER).or_else(|| gui.find(TITLE))).map_or(ends(last), |title| {
        ends(title.extent) - (first.left - title.extent.left) as f32
    });
    if view == View::Datapad
        && let Some(widths) = shared(&shown, header - first.left as f32)
    {
        let gap = (shown[1].1.left - first.left - first.width) as f32;
        let mut at = first.left as f32;
        for ((tag, ..), width) in shown.iter().zip(&widths) {
            if let Some(control) = crate::layout_files::find_mut(&mut gui.controls, tag) {
                control.extent.left = at.round() as i32;
                control.extent.width = (at + width).round() as i32 - control.extent.left;
            }
            at += width + gap;
        }
        return;
    }
    let (left, right) = (first.left as f32, header.max(ends(last)));
    let flush = (ends(last) - header).abs() <= 2.0;
    let gaps = (shown.len() - 1) as f32;
    let gap = ((shown[1].1.left - first.left - first.width) as f32).max(GAP);
    let mut widths: Vec<f32> = (shown.iter())
        .map(|(_, extent, need)| need.max(extent.width as f32))
        .collect();
    let gap = if widths.iter().sum::<f32>() + gaps * gap > right - left {
        GAP
    } else {
        gap
    };
    let over = widths.iter().sum::<f32>() + gaps * gap - (right - left);
    let spare: Vec<f32> = (widths.iter().zip(&shown))
        .map(|(width, (.., need))| (width - need).max(0.0))
        .collect();
    let spared: f32 = spare.iter().sum();
    if over > 0.0 && spared > 0.0 {
        let given = (over / spared).min(1.0);
        for (width, spare) in widths.iter_mut().zip(&spare) {
            *width -= spare * given;
        }
    }
    let total: f32 = widths.iter().sum::<f32>() + gaps * gap;
    if total > right - left {
        let share = (right - left - gaps * gap) / widths.iter().sum::<f32>();
        widths = widths.iter().map(|width| width * share).collect();
    }
    let mut at = left;
    for (place, ((tag, ..), width)) in shown.iter().zip(&widths).enumerate() {
        let start = if flush && place + 1 == shown.len() {
            right - width
        } else {
            at
        };
        at = start + width + gap;
        if let Some(control) = crate::layout_files::find_mut(&mut gui.controls, tag) {
            control.extent = Rect {
                left: start.round() as i32,
                top: first.top,
                width: width.round() as i32,
                height: first.height,
            };
        }
    }
}

/// The widths of `shown`'s buttons when they fill `span` with the gaps the
/// first two have between them: equal, but where a button's words need
/// more it is as wide as they need, and the rest share what is left. None
/// when that leaves one too narrow for its words.
fn shared(shown: &[(&str, Rect, f32)], span: f32) -> Option<Vec<f32>> {
    let gap = (shown[1].1.left - shown[0].1.left - shown[0].1.width) as f32;
    let room = span - (shown.len() - 1) as f32 * gap;
    let mut grown = vec![false; shown.len()];
    loop {
        let fixed: f32 = (shown.iter().zip(&grown))
            .filter(|(_, grown)| **grown)
            .map(|((.., need), _)| need)
            .sum();
        let rest = grown.iter().filter(|grown| !**grown).count();
        if rest == 0 {
            return None;
        }
        let share = ((room - fixed) / rest as f32).floor();
        let mut more = false;
        for ((.., need), grown) in shown.iter().zip(&mut grown) {
            if !*grown && *need > share {
                *grown = true;
                more = true;
            }
        }
        if !more {
            // The buttons that share are whole layout pixels wide, and a
            // grown one takes what is left over.
            let mut left = room - fixed - share * rest as f32;
            return Some(
                (shown.iter().zip(&grown))
                    .map(|((.., need), grown)| {
                        if *grown {
                            need + std::mem::take(&mut left)
                        } else {
                            share
                        }
                    })
                    .collect(),
            );
        }
    }
}

/// The header's button made as wide as its words where the layout's is
/// narrower. It keeps its right edge.
fn fit_view_button(gui: &mut Gui, textures: &mut dyn Textures, source: Source) {
    let (tag, words) = VIEW_BUTTON;
    let Some(need) = needed(gui, textures, source, tag, words) else {
        return;
    };
    let Some(control) = crate::layout_files::find_mut(&mut gui.controls, tag) else {
        return;
    };
    let need = need.ceil() as i32;
    if control.extent.width < need {
        control.extent.left -= need - control.extent.width;
        control.extent.width = need;
    }
}

/// What `fit_under` made of the boxes: the rows' box's height, and for the
/// description's words the width its scroll bar takes and the room under
/// them (`ListView::bar_room` and `ListView::foot`).
#[derive(Clone, Copy, Default)]
struct Under {
    rows: i32,
    bar: i32,
    foot: i32,
}

/// Lays out the rows' box and the description's box under it, as the
/// datapad has them. The rows' box keeps as much room under its last row
/// shown as over its first row, which is `row`'s distance from its top.
/// The description's box keeps its gap to the rows' box and keeps its
/// bottom. It takes the height that the rows' box gives up. The
/// description's words start as far inside its box as a row's name starts
/// inside the rows' box (`name_left`). That room is the same on each side,
/// at the top and at the bottom. The description's scroll bar is as far
/// inside its box as the rows are inside theirs, at the top, the right and
/// the bottom. The words give up the scroll bar's room only while they
/// scroll.
fn fit_under(
    gui: &mut Gui,
    boxed: Rect,
    desc: Rect,
    row: Rect,
    name_left: i32,
    (shown, step, height): (usize, i32, i32),
    pixel: f32,
) -> Under {
    let pad = (row.top - boxed.top).max(0);
    let rows = (2 * pad + shown as i32 * step - (step - height)).min(boxed.height);
    if let Some(control) = crate::layout_files::find_mut(&mut gui.controls, ROW_BOX) {
        control.extent.height = rows;
    }
    let top = boxed.top + rows + (desc.top - boxed.top - boxed.height);
    let bottom = desc.top + desc.height;
    let inset = name_left - boxed.left;
    let mut under = Under {
        rows,
        bar: 0,
        foot: 0,
    };
    let Some(control) = crate::layout_files::find_mut(&mut gui.controls, DESCRIPTION) else {
        return under;
    };
    control.extent.top = top;
    control.extent.height = bottom - top;
    let right = control.extent.left + control.extent.width;
    let bar = control.scrollbar.as_deref_mut().map(|bar| {
        bar.extent = Rect {
            left: right - pad - bar.extent.width,
            top: top + pad,
            width: bar.extent.width,
            height: bottom - top - 2 * pad,
        };
        bar.extent.left
    });
    if let Some(proto) = control.proto.as_deref_mut() {
        let border = (proto.border.as_ref()).map_or(0, |border| {
            (border.dimension.max(0) as f32 * pixel).round() as i32
        });
        proto.extent.left = desc.left + inset - border;
        proto.extent.top = top + inset - border;
        let end = bar.unwrap_or(right);
        proto.extent.width = end - inset + border - proto.extent.left;
        under.bar = right - end;
        under.foot = inset - border;
    }
    under
}

/// The gap, in layout pixels, between a row's name and its minus arrow,
/// between an arrow and the value, and around a value's dark plate.
const GAP: f32 = 6.0;
/// Room above and below a row's words, in layout pixels.
const PAD: f32 = 2.0;
/// The width, in layout pixels, that a press on an arrow may land in,
/// centred on the arrow and as tall as the row. The arrow is drawn 14
/// wide, which is about 16 pixels on a 1280 by 800 window, and the area is
/// about 33 pixels there.
const ARROW_REACH: i32 = 30;

impl Screen for Graphics {
    fn id(&self) -> ScreenId {
        ScreenId("options_graphics")
    }

    fn layout(&self) -> &str {
        match self.view {
            View::Datapad => DATAPAD,
            View::PageInPlay | View::PageFromMenu => PAGE,
        }
    }

    fn opened(&mut self, over: bool) {
        self.over = over;
    }

    fn recall(&mut self, visit: &Visit) {
        self.page_chosen = visit.graphics_page;
        if !self.placed {
            self.tab = visit.graphics_tab.min(TABS.len() - 1);
        }
    }

    fn window(&mut self, window: (f32, f32), vm: &ViewModel) {
        self.docks = docks(window, vm);
        let view = match (vm.hud.is_some(), self.docks && !self.page_chosen) {
            (false, _) => View::PageFromMenu,
            (true, true) => View::Datapad,
            (true, false) => View::PageInPlay,
        };
        // Opened over the options page, the datapad arrives with its move.
        // The page in play turning into it, as a window widens past
        // `DATAPAD_SHAPE`, plays the move from the page.
        let from_page = self.placed
            && self.view == View::PageInPlay
            && view == View::Datapad
            && self.moving.is_none();
        if !self.placed && self.over && view == View::Datapad {
            self.start(Move::Arrive { from_page: false });
        } else if from_page {
            self.start(Move::Arrive { from_page: true });
        }
        // The datapad turning into the page stops its arrival, which would
        // hold the page's input until it ends.
        if view != View::Datapad && matches!(self.moving, Some((Move::Arrive { .. }, _))) {
            self.moving = None;
        }
        if view != self.view {
            self.dragging = None;
        }
        self.placed = true;
        // The page stays this frame, as after View in Game, so the stack
        // keeps it to fade out over the datapad as it arrives.
        if !from_page {
            self.view = view;
        }
        if self.rays != vm.ultra_shadows {
            self.rays = vm.ultra_shadows;
            self.reshape = true;
            self.open_tab(self.tab);
        }
    }

    fn reshapes(&mut self) -> bool {
        std::mem::take(&mut self.reshape)
    }

    fn state(&self, control: &Control, vm: &ViewModel) -> ControlState {
        let tag = control.tag.as_str();
        let text = |words: &str| ControlState {
            text: Some(strings::bytes(words)),
            ..ControlState::default()
        };
        if let Some(at) = TABS.iter().position(|(tab, ..)| *tab == tag) {
            return ControlState {
                selected: at == self.tab,
                look: Look {
                    chosen_words: true,
                    ..Look::default()
                },
                ..text(TABS[at].1)
            };
        }
        match tag {
            TITLE => return text(strings::GRAPHICS),
            DESCRIPTION => {
                let Under {
                    bar: bar_room,
                    foot,
                    ..
                } = self.desc_room;
                return ControlState {
                    list: Some(ListView {
                        rows: vec![ListRow {
                            text: strings::bytes(&self.description(vm)),
                            ..ListRow::default()
                        }],
                        fit: true,
                        bar_room,
                        foot,
                        ..ListView::default()
                    }),
                    ..text(&self.description(vm))
                };
            }
            ROW_BOX => {
                return ControlState {
                    values: vec![
                        ("count", self.rows().len() as f32),
                        ("shown", self.shown as f32),
                        ("first", self.first as f32),
                    ],
                    ..ControlState::default()
                };
            }
            BACK => {
                return text(match self.view {
                    View::Datapad => strings::BACK_TO_MENU,
                    View::PageInPlay | View::PageFromMenu => strings::BACK,
                });
            }
            "BTN_QUIT" => {
                return ControlState {
                    hidden: self.view != View::Datapad,
                    ..text(strings::QUIT)
                };
            }
            "BTN_DEFAULT" => return text(strings::DEFAULTS),
            "BTN_APPLY" => {
                return ControlState {
                    disabled: !self.staged(vm),
                    ..text(strings::APPLY)
                };
            }
            "BTN_VIEW" => {
                return match self.view {
                    View::Datapad => text(strings::FULLSCREEN),
                    View::PageInPlay => ControlState {
                        disabled: !self.docks,
                        ..text(strings::VIEW_IN_GAME)
                    },
                    View::PageFromMenu => ControlState {
                        disabled: true,
                        ..text(strings::VIEW_IN_GAME)
                    },
                };
            }
            _ => {}
        }
        let Some((copy, part)) = crate::layout_files::copy_of(tag, &PARTS) else {
            return ControlState::default();
        };
        let hidden = ControlState {
            hidden: true,
            ..ControlState::default()
        };
        let Some((at, row)) = self.row_of(copy) else {
            return hidden;
        };
        let locked = lock(vm, row).is_some();
        let look = Look {
            greyed: locked,
            ..Look::default()
        };
        let slider = matches!(row.kind, Kind::Slide(..));
        let name = || {
            let name = if locked {
                format!("{} {}", row.name, strings::LOCKED)
            } else {
                row.name.to_string()
            };
            ControlState {
                selected: at == self.row,
                look,
                ..text(&name)
            }
        };
        match PARTS[part].tag {
            "BTN_ROW#" => ControlState {
                selected: at == self.row,
                look: Look {
                    chosen_words: true,
                    ..Look::default()
                },
                ..ControlState::default()
            },
            "LBL_NAME#" if !row.sub => name(),
            "LBL_SUB#" if row.sub => name(),
            "LBL_DEC#" | "LBL_INC#" => ControlState {
                look: Look {
                    dimmed: locked,
                    ..Look::default()
                },
                ..ControlState::default()
            },
            "LBL_VAL#" if !slider => ControlState {
                look,
                ..text(&self.shown(vm, row))
            },
            "LBL_SVAL#" if slider => ControlState {
                look,
                ..text(&self.shown(vm, row))
            },
            "SLI_ROW#" => match row.kind {
                Kind::Slide(values, normal) => {
                    let (now, _) = values.chosen(vm, row.key);
                    let last = values.count().saturating_sub(1).max(1) as f32;
                    let words = self.shown(vm, row);
                    let width = self.widths.get(&words).copied().unwrap_or(0.0);
                    let mut values_named = vec![("underlay", width + 2.0 * PAD)];
                    values_named.extend(centre(values, normal).map(|at| ("centre", at)));
                    ControlState {
                        value: Some(now as f32 / last),
                        values: values_named,
                        look,
                        ..ControlState::default()
                    }
                }
                _ => hidden,
            },
            _ => hidden,
        }
    }

    fn press(&mut self, tag: &str, vm: &ViewModel, out: &mut Vec<Intent>) {
        if let Some(tab) = TABS.iter().position(|(button, ..)| *button == tag) {
            if tab != self.tab {
                self.open_tab(tab);
                out.push(Intent::Remember(Visit {
                    graphics_page: self.page_chosen,
                    graphics_tab: tab,
                }));
            }
            return;
        }
        if let Some(copy) = ROWS.copy(tag) {
            if let Some((at, _)) = self.row_of(copy) {
                self.row = at;
                self.step(at, false, true, vm, out);
            }
            return;
        }
        match tag {
            "BTN_APPLY" => {
                if let Some(choice) = self.staged_at(vm).and_then(|at| vm.displays.get(at)) {
                    out.extend([
                        Intent::Setting("display.size".into(), choice.size.clone()),
                        Intent::Setting("display.mode".into(), choice.mode.clone()),
                    ]);
                }
                self.staged = None;
            }
            "BTN_DEFAULT" => {
                out.push(Intent::Setting("reset".into(), self.defaults().into()));
                if self.tab == 0 {
                    self.staged = None;
                }
            }
            "BTN_VIEW" => {
                let page = match self.view {
                    View::Datapad => true,
                    View::PageInPlay if self.docks => false,
                    View::PageInPlay | View::PageFromMenu => return,
                };
                self.refocus = "BTN_VIEW";
                self.refocus_row = self.focus.is_some();
                self.page_chosen = page;
                out.push(Intent::Remember(Visit {
                    graphics_page: page,
                    graphics_tab: self.tab,
                }));
                if page {
                    self.view = View::PageInPlay;
                } else {
                    // The page stays this frame, so the stack keeps it to
                    // fade out over the datapad as it arrives.
                    self.start(Move::Arrive { from_page: true });
                }
            }
            BACK => self.back_to_menu(out),
            "BTN_QUIT" if self.view == View::Datapad => self.start(Move::ToPlay),
            _ => {}
        }
    }

    fn back(&mut self, out: &mut Vec<Intent>) {
        self.back_to_menu(out);
    }

    fn advance(&mut self, dt: f32, out: &mut Vec<Intent>) {
        let Some((kind, t)) = &mut self.moving else {
            return;
        };
        *t += dt;
        if *t < kind.length() {
            return;
        }
        match kind {
            Move::Arrive { .. } => {}
            Move::ToMenu => out.push(Intent::Close),
            Move::ToPlay => out.push(Intent::CloseAll),
        }
        self.moving = None;
    }

    fn motion(&self) -> Option<Motion> {
        self.moving.map(|(kind, t)| crate::motion::at(kind, t))
    }

    /// The pointer on a row's arrows steps it back or on, and on its slider
    /// moves the slider to it and drags it while the button is held. The
    /// wheel over the rows scrolls them, and a press on the scroll bar's
    /// arrows does too.
    fn pointer(&mut self, pointer: Pointer<'_>, vm: &ViewModel, out: &mut Vec<Intent>) {
        self.took_click = false;
        if !pointer.held {
            self.dragging = None;
        }
        let Some([x, y]) = pointer.at else {
            return;
        };
        let inside = |rect: &Rect| {
            x >= rect.left as f32
                && x <= (rect.left + rect.width) as f32
                && y >= rect.top as f32
                && y <= (rect.top + rect.height) as f32
        };
        if pointer.notches != 0.0 && inside(&self.places.rows) {
            self.scroll(-pointer.notches.signum() as i32 * pointer.notches.abs().ceil() as i32);
        }
        let share = |rect: &Rect| (x - rect.left as f32) / rect.width.max(1) as f32;
        if let Some(copy) = self.dragging {
            if pointer.moved
                && let (Some(rect), Some((at, _))) =
                    (self.places.sliders.get(copy), self.row_of(copy))
            {
                self.slide_to(at, share(rect), vm, out);
            }
            return;
        }
        if !pointer.press {
            return;
        }
        if let Some(bar) = self.places.bar.filter(|bar| inside(bar)) {
            let half = bar.top as f32 + bar.height as f32 / 2.0;
            self.scroll(if y < half { -1 } else { 1 });
            self.took_click = true;
            return;
        }
        for copy in 0..self.shown.min(COPIES) {
            let Some((at, row)) = self.row_of(copy) else {
                continue;
            };
            let slider = matches!(row.kind, Kind::Slide(..));
            let arrow = if self.places.minus.get(copy).is_some_and(inside) {
                Some(true)
            } else if self.places.plus.get(copy).is_some_and(inside) {
                Some(false)
            } else {
                None
            };
            if let Some(back) = arrow {
                self.row = at;
                if self.step(at, back, false, vm, out) {
                    out.push(Intent::Sound(GuiSound::Clicked));
                }
                self.took_click = true;
                return;
            }
            if slider && let Some(rect) = self.places.sliders.get(copy).filter(|rect| inside(rect))
            {
                self.row = at;
                self.slide_to(at, share(rect), vm, out);
                self.dragging = Some(copy);
                self.took_click = true;
                return;
            }
        }
    }

    fn clicked(&mut self, _vm: &ViewModel, _out: &mut Vec<Intent>) -> bool {
        std::mem::take(&mut self.took_click)
    }

    fn focused(&mut self, tag: &str, _vm: &ViewModel) {
        self.focus = ROWS.copy(tag);
        if let Some((at, _)) = self.focus.and_then(|copy| self.row_of(copy)) {
            self.row = at;
        }
    }

    /// Left and Right step the focused row back and on. Down on the last
    /// row shown, and Up on the first, scroll the rows while there are more
    /// that way. The bumpers change the tab (`tabs`).
    fn key(&mut self, key: Key, vm: &ViewModel, out: &mut Vec<Intent>) -> bool {
        let Some(copy) = self.focus else {
            return false;
        };
        let Some((at, _)) = self.row_of(copy) else {
            return false;
        };
        match key {
            Key::Left | Key::Right => {
                self.row = at;
                if self.step(at, key == Key::Left, false, vm, out) {
                    out.push(Intent::Sound(GuiSound::Clicked));
                }
                true
            }
            Key::Down if copy + 1 == self.shown && at + 1 < self.rows().len() => {
                self.scroll(1);
                self.row = at + 1;
                out.push(Intent::Sound(GuiSound::Entered));
                true
            }
            Key::Up if copy == 0 && self.first > 0 => {
                self.scroll(-1);
                self.row = at - 1;
                out.push(Intent::Sound(GuiSound::Entered));
                true
            }
            _ => false,
        }
    }

    /// The rows laid out for the size the words are drawn at. A row is as
    /// tall as its words and the room around them, and never shorter than
    /// the layout's. The column of values is as wide as the widest value
    /// with its arrows, and never narrower than the layout's. A name too
    /// long for what is left of the row wraps onto a second line, and every
    /// row is then two lines tall. As many rows as fit in the box are
    /// shown, and the rest scroll, with the box's scroll bar beside them.
    fn fit_drawn(&mut self, gui: &mut Gui, textures: &mut dyn Textures, source: Source) {
        fit_tabs(gui, textures, source, self.view);
        let find = |gui: &Gui, tag: &str| gui.find(tag).map(|control| control.extent);
        let (Some(row), Some(name), Some(sub), Some(minus), Some(value), Some(plus), Some(slider)) = (
            find(gui, "BTN_ROW0"),
            find(gui, "LBL_NAME0"),
            find(gui, "LBL_SUB0"),
            find(gui, "LBL_DEC0"),
            find(gui, "LBL_VAL0"),
            find(gui, "LBL_INC0"),
            find(gui, "SLI_ROW0"),
        ) else {
            return;
        };
        let step = find(gui, "BTN_ROW1").map_or(row.height + 2, |next| next.top - row.top);
        let Some(boxed) = find(gui, ROW_BOX) else {
            return;
        };
        let font_of = |gui: &Gui, tag: &str| {
            gui.find(tag)
                .and_then(|control| control.text.as_ref())
                .map_or_else(String::new, |text| text.font.clone())
        };
        let Some((_, names)) = textures.font(source, &font_of(gui, "LBL_NAME0")) else {
            return;
        };
        let Some((_, values)) = textures.font(source, &font_of(gui, "LBL_VAL0")) else {
            return;
        };
        let pitch = names.line_height().max(values.line_height());
        let every: Vec<&Row> = (0..TABS.len())
            .flat_map(|tab| rows_of(tab, self.rays))
            .collect();
        let widest_value = every
            .iter()
            .flat_map(|row| every_value(row))
            .map(|words| values.measure(words.as_bytes()))
            .fold(0.0_f32, f32::max);
        self.widths = every
            .iter()
            .filter(|row| matches!(row.kind, Kind::Slide(..)))
            .flat_map(|row| every_value(row))
            .map(|words| {
                let width = values.measure(words.as_bytes());
                (words, width)
            })
            .collect();
        // The rows scroll when the longest tab has more rows than fit at
        // the layout's height, and then leave room for the scroll bar.
        let most = (0..TABS.len())
            .map(|tab| rows_of(tab, self.rays).len())
            .max()
            .unwrap_or(0);
        let bar_width = gui
            .find(ROW_BOX)
            .and_then(|boxed| boxed.scrollbar.as_ref())
            .map_or(0, |bar| bar.extent.width);
        let right = (plus.left + plus.width) as f32;
        // The row's frame reaches past its plus arrow by as much as the
        // layout has it.
        let margin = (row.left + row.width - (plus.left + plus.width)).max(0);
        let arrow = minus.width as f32;
        let names_of: Vec<(String, f32)> = every
            .iter()
            .map(|row| {
                let indent = if row.sub {
                    (sub.left - name.left) as f32
                } else {
                    0.0
                };
                (format!("{} {}", row.name, strings::LOCKED), indent)
            })
            .collect();
        // How many words are wider than a width, and so broken inside a
        // part between hyphens, and how many lines the words take in it.
        let lines = |font: &asset_odyssey::font::Font, words: &str, width: f32| {
            let broken = words
                .split(' ')
                .flat_map(|word| word.split_inclusive('-'))
                .filter(|part| font.measure(part.as_bytes()) > width)
                .count();
            (
                broken,
                crate::paint::wrap(font, words.as_bytes(), width).len(),
            )
        };
        // The values need no look, as the column is never narrower than
        // the widest of them.
        let most_lines = |column: f32, reserve: f32| {
            let room = right - reserve - 2.0 * arrow - 3.0 * GAP - column - name.left as f32;
            names_of
                .iter()
                .map(|(words, indent)| lines(&names, words, room - indent))
                .fold((0, 1), |(broken, most), (more, lines)| {
                    (broken + more, most.max(lines))
                })
        };
        // The column of values keeps the width the layout gives it, or
        // widens to the widest value, when the names still fit beside it.
        // Otherwise it takes the width that breaks the fewest words, then
        // needs the fewest lines in each row, as near to that width as it
        // can. It is never narrower than the widest value, so every value
        // stays on one line. Every line a row needs shows. A wider column
        // never breaks fewer words or needs fewer lines, so the widths that
        // do as well as the narrowest end where a halving search finds.
        let preferred = (value.width as f32).max(widest_value + 2.0 * GAP);
        let choose = |reserve: f32| {
            let span = right - reserve - 2.0 * arrow - 3.0 * GAP - name.left as f32;
            let narrowest = (2.0 * GAP + arrow).max((widest_value + 2.0 * GAP).min(span - 1.0));
            if narrowest >= span {
                return (0, 2, preferred.min(span / 2.0));
            }
            let fewest = most_lines(narrowest, reserve);
            let (mut good, mut bad) = (narrowest, span);
            while bad - good > 1.0 {
                let middle = ((good + bad) / 2.0).floor();
                if most_lines(middle, reserve) == fewest {
                    good = middle;
                } else {
                    bad = middle;
                }
            }
            let column = preferred.clamp(narrowest, good);
            (fewest.0, fewest.1, column)
        };
        // The rows' box takes width from the description's box beside it
        // while a word of the rows would break. That box keeps half its
        // width, and room for the longest word of the descriptions beside
        // its scroll bar.
        let beside = find(gui, DESCRIPTION).filter(|desc| desc.left >= boxed.left + boxed.width);
        let described = gui.find(DESCRIPTION).and_then(|desc| {
            let text = desc
                .proto
                .as_ref()
                .map_or(desc.text.as_ref(), |proto| proto.text.as_ref());
            let font = textures.font(source, &text?.font)?.1;
            let bar = desc.scrollbar.as_ref().map_or(0, |bar| bar.extent.width);
            let longest = every
                .iter()
                .flat_map(|row| row.help.split([' ', '\n']))
                .map(|word| font.measure(word.as_bytes()))
                .fold(0.0_f32, f32::max);
            Some(longest + bar as f32 + 4.0 * GAP)
        });
        let spare = beside.map_or(0.0, |desc| {
            let width = desc.width as f32;
            (width / 2.0)
                .min(width - described.unwrap_or(width / 2.0))
                .max(0.0)
        });
        let with_bar = if bar_width > 0 {
            bar_width as f32 + GAP
        } else {
            0.0
        };
        let mut widen = 0.0;
        let mut fewest = choose(with_bar).0;
        let mut wider = 0.0;
        while fewest > 0 && wider < spare {
            wider = (wider + 8.0_f32).min(spare);
            let broken = choose(with_bar - wider).0;
            if broken < fewest {
                (fewest, widen) = (broken, wider);
            }
        }
        let fit = |reserve: f32| (right - reserve + widen, 0.0);
        let layout_for = |reserve: f32| {
            let (_, lines, column) = choose(reserve - widen);
            let height = (row.height as f32)
                .max(lines as f32 * pitch + 2.0 * PAD)
                .ceil() as i32;
            let step = step.max(height + (step - row.height).max(1));
            let room_down = (boxed.top + boxed.height) - row.top - (row.top - boxed.top).max(0);
            let shown = ((room_down + step - height) / step).max(1) as usize;
            (height, step, shown, column)
        };
        let (mut height, mut step, mut shown, mut column) = layout_for(0.0);
        let mut reserve = 0.0;
        if most > shown && bar_width > 0 {
            reserve = bar_width as f32 + GAP;
            (height, step, shown, column) = layout_for(reserve);
        }
        let shown = shown.min(COPIES);
        let (right, _): (f32, f32) = fit(reserve);
        let plus_left = right - arrow;
        let value_left = plus_left - GAP - column;
        let minus_left = value_left - GAP - arrow;
        let slider_width =
            (slider.width as f32).min(column - 2.0 * (slider.left - value.left) as f32);
        let slider_left = value_left + (column - slider_width) / 2.0;
        let round = |at: f32| at.round() as i32;
        let widen = round(widen);
        if widen > 0 {
            if let Some(control) = crate::layout_files::find_mut(&mut gui.controls, ROW_BOX) {
                control.extent.width += widen;
            }
            if let Some(control) = crate::layout_files::find_mut(&mut gui.controls, DESCRIPTION) {
                control.extent.left += widen;
                control.extent.width -= widen;
                if let Some(proto) = control.proto.as_deref_mut() {
                    proto.extent.left += widen;
                    proto.extent.width -= widen;
                }
            }
        }
        let mut places = Places {
            rows: Rect {
                width: boxed.width + widen,
                ..boxed
            },
            ..Places::default()
        };
        // The squares take the top of the slider's height, over its ticks
        // (`components::slider`). They and the value over them are centred
        // on the row, as the arrows and the name are, and the ticks hang
        // below that line.
        let squares = (slider.height as f32 * 0.8).round() as i32;
        for copy in 0..COPIES {
            let top = row.top + copy as i32 * step;
            let middle = |tall: i32| top + (height - tall) / 2;
            let mut place = |tag: &str, left: i32, top: i32, width: i32, tall: i32| {
                if let Some(control) = crate::layout_files::find_mut(&mut gui.controls, tag) {
                    control.extent = Rect {
                        left,
                        top,
                        width,
                        height: tall,
                    };
                }
            };
            place(
                ROWS.tag(copy),
                row.left,
                top,
                round(right) + margin - row.left,
                height,
            );
            place(
                NAMES.tag(copy),
                name.left,
                top,
                round(minus_left - GAP) - name.left,
                height,
            );
            place(
                SUBS.tag(copy),
                sub.left,
                top,
                round(minus_left - GAP) - sub.left,
                height,
            );
            place(
                MINUS.tag(copy),
                round(minus_left),
                middle(minus.height),
                minus.width,
                minus.height,
            );
            place(
                PLUS.tag(copy),
                round(plus_left),
                middle(plus.height),
                plus.width,
                plus.height,
            );
            place(
                VALUES.tag(copy),
                round(value_left),
                top,
                round(column),
                height,
            );
            place(
                SLID.tag(copy),
                round(value_left),
                middle(squares),
                round(column),
                squares,
            );
            place(
                SLIDERS.tag(copy),
                round(slider_left),
                middle(squares),
                round(slider_width),
                slider.height,
            );
            places.minus.push(Rect {
                left: round(minus_left) + (minus.width - ARROW_REACH) / 2,
                top,
                width: ARROW_REACH,
                height,
            });
            places.plus.push(Rect {
                left: round(plus_left) + (plus.width - ARROW_REACH) / 2,
                top,
                width: ARROW_REACH,
                height,
            });
            places.sliders.push(Rect {
                left: round(slider_left),
                top,
                width: round(slider_width),
                height,
            });
        }
        // The scroll bar takes the room the rows gave up, and ends where
        // their frames end without it.
        if let Some(bar) = crate::layout_files::find_mut(&mut gui.controls, ROW_BOX)
            .and_then(|boxed| boxed.scrollbar.as_deref_mut())
        {
            bar.extent.left = round(right) + margin + round(GAP);
            bar.extent.top = row.top;
            bar.extent.height = shown as i32 * step - (step - height);
            places.bar = (reserve > 0.0).then_some(bar.extent);
        }
        self.desc_room = Under::default();
        if let Some(desc) =
            find(gui, DESCRIPTION).filter(|desc| desc.top >= boxed.top + boxed.height)
        {
            let pixel = textures.sizing().pixel;
            let room = fit_under(
                gui,
                boxed,
                desc,
                row,
                name.left,
                (shown, step, height),
                pixel,
            );
            places.rows.height = room.rows;
            self.desc_room = room;
        }
        self.shown = shown;
        self.places = places;
        self.scroll(0);
        if std::mem::take(&mut self.refocus_row) {
            self.first = (self.first.min(self.row)).max((self.row + 1).saturating_sub(shown));
            self.refocus = ROWS.tag(self.row - self.first);
        }
        fit_buttons(gui, textures, source, self.view);
        fit_view_button(gui, textures, source);
    }

    fn takes_focus(&self, tag: &str, _vm: &ViewModel) -> bool {
        ROWS.copy(tag).is_some()
            || TABS.iter().any(|(tab, ..)| *tab == tag)
            || matches!(
                tag,
                BACK | "BTN_DEFAULT" | "BTN_APPLY" | "BTN_VIEW" | "BTN_QUIT"
            )
    }

    fn first_focus(&self) -> Option<&str> {
        Some(self.refocus)
    }

    /// The pad's Menu quits to play from the datapad, and goes back from
    /// the page.
    fn accept(&self) -> Option<&str> {
        match self.view {
            View::Datapad => Some("BTN_QUIT"),
            View::PageInPlay | View::PageFromMenu => Some(BACK),
        }
    }

    fn back_button(&self) -> Option<&str> {
        Some(BACK)
    }

    /// The pad's X presses Fullscreen or View in Game.
    fn pad_x(&self) -> Option<&str> {
        Some("BTN_VIEW")
    }

    fn second(&self) -> Option<&str> {
        Some("BTN_DEFAULT")
    }

    fn tabs(&self) -> Vec<&'static str> {
        TABS.iter().map(|(tab, ..)| *tab).collect()
    }

    fn scrolls(&self) -> Option<&str> {
        Some(DESCRIPTION)
    }
}
