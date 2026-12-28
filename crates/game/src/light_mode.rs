//! Which lighting an area is drawn with: its baked lightmaps, the fitted
//! lights (`fitted_lights`), or both, as the options, the environment and
//! the area's own bake decide. The loader, the settings and the shadows read
//! it, so it lives below rendering.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

/// How the rooms are lit, where `KJK_FITTED_LIGHTS` chose it (`chosen`). Without a choice, each area is lit
/// as the options' Lighting setting says (`baked_area`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// The game's stored lightmaps alone.
    #[default]
    Off,
    /// The trial: the rooms keep half of their stored light, and the
    /// fitted lights give the rest.
    Live,
    /// The rooms keep none of their stored light. Only the fitted lights
    /// show, so the player can see what each one does.
    LampsOnly,
    /// The rooms show a bake of the fitted lights in place of their live
    /// light. The rooms' lightmapped surfaces then show the baked lightmap
    /// whole and take no fitted light. Doors, placeables and characters are
    /// lit as under `Live`.
    Baked,
}

impl Mode {
    /// The shaders' trial for the mode (`shadows::ShadowDebug`): 0 for
    /// `Off`, 7 for `Live`, 8 for `Baked` and 9 for `LampsOnly`.
    pub fn trial(self) -> u32 {
        match self {
            Mode::Off => 0,
            Mode::Live => 7,
            Mode::Baked => 8,
            Mode::LampsOnly => 9,
        }
    }
}

/// `KJK_FITTED_LIGHTS`, when it is set.
pub fn variable() -> Option<&'static str> {
    static VALUE: OnceLock<Option<String>> = OnceLock::new();
    VALUE
        .get_or_init(|| std::env::var("KJK_FITTED_LIGHTS").ok())
        .as_deref()
}

/// The mode `KJK_FITTED_LIGHTS` names for every area: `off` is `Off`,
/// `baked` is `Baked`, `lamps` is `LampsOnly`, and any other value is
/// `Live`. `None` when the variable is not set.
fn variable_mode() -> Option<Mode> {
    variable().map(|value| match value {
        "off" => Mode::Off,
        "baked" => Mode::Baked,
        "lamps" => Mode::LampsOnly,
        _ => Mode::Live,
    })
}

/// The mode chosen for every area: the one `KJK_FITTED_LIGHTS` names.
/// `None` when the variable is not set. Each area is then lit as the
/// options say (`baked_area`).
pub fn chosen() -> Option<Mode> {
    variable_mode()
}

/// The mode an area is drawn in, where `baked` says whether it is drawn
/// under the bake (`LoadedScene::baked`): the chosen mode (`chosen`), else
/// `Baked` for an area under the bake of Enhanced Lightmaps and `Off` for
/// any other.
pub fn mode_of_area(baked: bool) -> Mode {
    chosen().unwrap_or(if baked { Mode::Baked } else { Mode::Off })
}

/// Whether the player's Lighting option is Classic (rather than Enhanced or
/// Enhanced Lightmaps). Under Classic lighting (decision D23), mod lights,
/// mod lamps, and mod bakes stay off.
pub fn classic() -> bool {
    !option().enhanced()
}

/// The player's Lighting option: `KJK_LIGHTING` (`rolloff::forced`) when
/// it is set, else the settings file's. It reads the settings file.
pub fn option() -> crate::rolloff::LightingMode {
    let value = match crate::rolloff::forced() {
        Some(forced) => Some(forced.to_string()),
        None => crate::settings::stored().get("display.lighting").cloned(),
    };
    crate::rolloff::LightingMode::named(value.as_deref().unwrap_or("classic"))
}

/// Resolves the fitted-lights `Mode` and whether baked lightmaps are active
/// (`LoadedScene::baked`) for a module under decision D23.
///
/// Priority when `override_mode` (`KJK_FITTED_LIGHTS`) is `None`:
/// - Explicit `--bake <folder>` override with an accepted bake: `(Mode::Baked, true)`.
/// - Classic lighting: `(Mode::Off, false)` (mod lights, lamps, and bakes stay off).
/// - Mod bake present and accepted: `(Mode::Baked, true)`.
/// - Mod adds `[[light]]` or `[[lamp]]` or sets `own_lights = true` with no
///   accepted mod bake: `(Mode::Live, false)` (live lighting instead of the
///   official bake).
/// - Enhanced Lightmaps (`lightmaps`) with an accepted official bake:
///   `(Mode::Baked, true)`.
/// - Otherwise: `(Mode::Off, false)`.
pub fn resolve_mode(
    override_mode: Option<Mode>,
    classic: bool,
    lightmaps: bool,
    has_bake_override: bool,
    has_mod_bake: bool,
    has_mod_lights: bool,
    has_accepted_bake: bool,
) -> (Mode, bool) {
    if let Some(mode) = override_mode {
        return (mode, mode == Mode::Baked);
    }
    if has_bake_override && has_accepted_bake {
        return (Mode::Baked, true);
    }
    if classic {
        return (Mode::Off, false);
    }
    if has_mod_bake && has_accepted_bake {
        return (Mode::Baked, true);
    }
    if has_mod_lights {
        return (Mode::Live, false);
    }
    if lightmaps && has_accepted_bake {
        return (Mode::Baked, true);
    }
    (Mode::Off, false)
}

/// Whether an area is drawn under the baked trial, where `lightmaps` says
/// whether it loads with Enhanced Lightmaps (`lighting_bakes::next_area`)
/// and `has_bake` whether it has a bake the game shows
/// (`viewer::takes_bake`). The rooms
/// then show a bake of the fitted lights in place of their live light. The
/// rooms' lightmapped surfaces show the baked lightmap whole and take no
/// fitted light. Doors, placeables and characters are lit as under `on`.
///
/// A chosen mode (`chosen`) decides for every area. `Baked` puts each one
/// under it, with the baked lightmaps from `--bake <folder>`
/// (`kjk detail-bake --lights`). Without a chosen mode, an area is under it when it loads
/// with Enhanced Lightmaps and has a bake the game shows. Any other area,
/// one the download lacks, one of the other game, or one whose files differ
/// from the bake's, is drawn as under Enhanced.
pub fn baked_area(lightmaps: bool, has_bake: bool) -> bool {
    match chosen() {
        Some(mode) => mode == Mode::Baked,
        None => lightmaps && has_bake,
    }
}

/// Whether the fitted lights shine in an area whose resolved mode is `mode`.
pub fn wanted_in_mode(mode: Mode) -> bool {
    mode != Mode::Off
}

/// Pure decision table for [`rt_fitted_wanted`], testable without reading
/// process-global settings files or environment variables.
#[allow(clippy::too_many_arguments)]
pub fn rt_fitted_wanted_for(
    available: bool,
    phase6: bool,
    classic: bool,
    baked: bool,
    lightmaps_next_area: bool,
    shadows_ultra: bool,
    rt_direct: crate::render_options::RtDirectMode,
    rt_gi: bool,
    rt_reflections: bool,
) -> bool {
    if !available || !phase6 || classic {
        return false;
    }
    if shadows_ultra {
        return true;
    }
    let rt_direct_on = match rt_direct {
        crate::render_options::RtDirectMode::Off => false,
        crate::render_options::RtDirectMode::Auto => !baked && lightmaps_next_area,
        crate::render_options::RtDirectMode::All => true,
    };
    rt_direct_on || rt_gi || rt_reflections
}

/// Whether Phase 6 hardware ray tracing settings can use the fitted-lights
/// grid on an area (`baked` says whether the area uses a baked lightmap).
///
/// Under Classic lighting (`classic()`), Phase 6 RT passes (`rt_direct`,
/// `rt_gi`) and volumetrics never run, so building the fitted-lights grid and
/// allocating its 8 MB GPU buffer on every unbaked area load is wasted work.
/// Under Enhanced lighting on a ray-tracing GPU, the grid is built whenever
/// any RT pass that reads it (`rt_direct`, `rt_gi`, or `rt_reflections`) is
/// enabled, or when Shadows is Ultra / `KJK_RAYS=on` so live toggles in the
/// Lighting tab work immediately without reloading the area.
pub fn rt_fitted_wanted(baked: bool) -> bool {
    let stored = crate::settings::stored();
    let bool_setting = |key: &str, default: bool| match stored.get(key).map(|s| s.trim()) {
        Some(v) if v.eq_ignore_ascii_case("true") || v == "1" || v.eq_ignore_ascii_case("on") => {
            true
        }
        Some(v) if v.eq_ignore_ascii_case("false") || v == "0" || v.eq_ignore_ascii_case("off") => {
            false
        }
        _ => default,
    };
    let shadows_ultra = crate::render_options::asked() == Some(true)
        || stored
            .get("display.shadows")
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("ultra"));
    let rt_direct_setting = crate::render_options::rt_direct_mode_from(
        true,
        stored.get("display.rt_direct").map(String::as_str),
    );
    let rt_direct = match std::env::var("KJK_RT_DIRECT").ok() {
        Some(v) => crate::render_options::rt_direct_mode_from(true, Some(&v)),
        None => rt_direct_setting,
    };
    rt_fitted_wanted_for(
        crate::render_options::available(),
        crate::render_options::phase6_enabled(),
        classic(),
        baked,
        crate::lighting_bakes::next_area(),
        shadows_ultra,
        rt_direct,
        crate::render_options::rt_gi_enabled() && bool_setting("display.rt_gi", true),
        crate::render_options::rt_reflections_enabled()
            && bool_setting("display.rt_reflections", true),
    )
}

/// Whether the fitted lights grid should be built for an area whose resolved
/// mode is `mode`, including unbaked areas running under Phase 6 HW RT.
pub fn wanted_in_rt_mode(mode: Mode, baked: bool) -> bool {
    wanted_in_mode(mode) || (!baked && rt_fitted_wanted(baked))
}

/// Whether the fitted lights shine in an area, where `baked` says whether
/// the area is drawn under the baked trial (`LoadedScene::baked`). A
/// chosen mode other than `Off` turns them on in every area. Without a
/// chosen mode they shine only in an area under the bake.
pub fn wanted_in(baked: bool) -> bool {
    match chosen() {
        Some(mode) => mode != Mode::Off,
        None => baked,
    }
}

/// Whether the fitted lights grid should be built for an area, including unbaked
/// areas running under Phase 6 HW RT.
pub fn wanted_in_rt(baked: bool) -> bool {
    wanted_in(baked) || (!baked && rt_fitted_wanted(baked))
}

/// Whether an area may show a bake: under `KJK_FITTED_LIGHTS=baked`, or,
/// without the variable, when the area loads with Enhanced Lightmaps
/// (`lightmaps`). The download's folders are read then
/// (`viewer::bake_folders_for`).
pub fn baked_anywhere(lightmaps: bool) -> bool {
    match variable() {
        Some(value) => value == "baked",
        None => lightmaps,
    }
}

/// Whether the currently drawn scene uses fitted lights (`Mode != Mode::Off`),
/// or, before one is made, whether it is expected to (`expect_area`).
/// Updated on every scene swap (`settings::follow_area`, `game_render::spawn::spawn_scene`)
/// so `FITTED_LIGHTS` turns on for scenes with mod lighting and back off for
/// areas without it (finding 10).
static ACTIVE_SCENE_FITTED: AtomicBool = AtomicBool::new(false);

/// Records the active scene's resolved lighting mode so `in_shaders()` follows
/// it without latching `FITTED_LIGHTS` on for the rest of the process.
pub fn note_scene_mode(mode: Mode) {
    ACTIVE_SCENE_FITTED.store(mode != Mode::Off, Ordering::Relaxed);
}

static SUN_STENCIL: AtomicBool = AtomicBool::new(false);

/// Records whether the first sun of the scene drawn, or of the one expected
/// (`expect_area`), has a stencil (`sky_file::Stencil`), so that only such an area's shaders hold its code.
pub fn note_sun_stencil(on: bool) {
    SUN_STENCIL.store(on, Ordering::Relaxed);
}

pub fn sun_stencil_in_shaders() -> bool {
    SUN_STENCIL.load(Ordering::Relaxed)
}

static CLOUD_SHADE: AtomicBool = AtomicBool::new(false);

/// Records whether clouds shade the land of the scene drawn, or of the one
/// expected (`cloud_shade`), so that only such an area's shaders hold the
/// code for it.
pub fn note_cloud_shade(on: bool) {
    CLOUD_SHADE.store(on, Ordering::Relaxed);
}

pub fn cloud_shade_in_shaders() -> bool {
    CLOUD_SHADE.load(Ordering::Relaxed)
}

/// How an area is lit, as far as the shaders are compiled differently for
/// it (`expect_area`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AreaLight {
    /// Whether the fitted lights shine there (`wanted_in_mode`).
    pub fitted: bool,
    /// Whether it is drawn under its baked light (`LoadedScene::baked`).
    pub baked: bool,
    /// Whether that bake takes no ray-traced direct light under "auto"
    /// (`LoadedScene::bake_untraced`).
    pub untraced: bool,
    /// Whether its first sun has a stencil (`note_sun_stencil`).
    pub sun_stencil: bool,
    /// Whether clouds shade its land (`note_cloud_shade`).
    pub cloud_shade: bool,
}

/// Whether the area being loaded is expected to be drawn under its baked
/// light, while no area is drawn yet (`expect_area`).
static EXPECT_BAKED: AtomicBool = AtomicBool::new(false);
/// The same for `LoadedScene::bake_untraced`.
static EXPECT_UNTRACED: AtomicBool = AtomicBool::new(false);

/// Notes how the area being loaded will likely be lit. Shaders that are
/// compiled before the area's scene is made then have the switches that the
/// scene will have.
pub fn expect_area(light: AreaLight) {
    expect_baked(light.baked, light.untraced);
    note_sun_stencil(light.sun_stencil);
    note_cloud_shade(light.cloud_shade);
    ACTIVE_SCENE_FITTED.store(light.fitted, Ordering::Relaxed);
}

pub fn expect_baked(baked: bool, untraced: bool) {
    EXPECT_BAKED.store(baked, Ordering::Relaxed);
    EXPECT_UNTRACED.store(untraced, Ordering::Relaxed);
}

/// Whether the area drawn is under its baked light, or, while none is
/// drawn, whether the area being loaded is expected to be (`expect_area`).
pub fn baked_or_expected(drawn: Option<&crate::viewer::LoadedScene>) -> bool {
    drawn.map_or_else(|| EXPECT_BAKED.load(Ordering::Relaxed), |scene| scene.baked)
}

/// The same for `LoadedScene::bake_untraced`, which decides whether "auto"
/// turns the ray-traced direct light on (`rolloff::rt_direct_active_for`).
pub fn untraced_or_expected(drawn: Option<&crate::viewer::LoadedScene>) -> bool {
    drawn.map_or_else(
        || EXPECT_UNTRACED.load(Ordering::Relaxed),
        crate::viewer::LoadedScene::bake_untraced,
    )
}

/// Whether the shaders hold the fitted lights and the trials that use them
/// (`odyssey.wesl`'s `FITTED_LIGHTS`). They do for the whole run when
/// `KJK_FITTED_LIGHTS` is set to anything but `off`, under
/// `KJK_SHADOW_DEBUG=7` (the light kinds' trial), under `KJK_FOUND_LIGHTS`
/// (whose lights may shine in a cone), and under `KJK_MODEL_LIGHT`. Without
/// any of these, they do while the area drawn loaded with Enhanced
/// Lightmaps (`lighting_bakes::chosen`) or resolved to a live/baked fitted
/// lighting mode (`note_scene_mode`). Otherwise the shaders leave that code
/// out.
///
/// Left in, that code cost GPU time under Classic and Enhanced lighting,
/// although none of it ran there. Under Classic on an RTX 4070 Ti SUPER, the
/// Harbinger's medbay took 1.80 ms of GPU time against 1.41 ms without it.
/// The crowd brawl's particles took 0.71 ms against 0.14 ms. The calls to
/// `fitted_lights` and the trials' code each cost about as much alone.
/// Each material asks this as it is prepared (`material::OdysseyKey`). When
/// the answer changes, the game prepares every material again
/// (`material::follow_lights`).
pub fn in_shaders() -> bool {
    static ALWAYS: OnceLock<bool> = OnceLock::new();
    *ALWAYS.get_or_init(|| {
        variable().is_some_and(|value| value != "off")
            || std::env::var("KJK_SHADOW_DEBUG").is_ok_and(|value| value == "7")
            || std::env::var_os("KJK_FOUND_LIGHTS").is_some()
            || crate::light_probes::term_mode() != 0
    }) || baked_anywhere(crate::lighting_bakes::chosen())
        || ACTIVE_SCENE_FITTED.load(Ordering::Relaxed)
}

/// The shaders' trial for an area, where `baked` says whether it is drawn
/// under the bake (`LoadedScene::baked`). A chosen mode decides for every
/// area (`Mode::trial`). Without one it is 8 for an area under the bake of
/// Enhanced Lightmaps, and 0 for any other (`shadows::ShadowDebug`).
pub fn trial_of_area(baked: bool) -> u32 {
    mode_of_area(baked).trial()
}

/// Whether the fitted lights' grid holds lights (`note_grid`).
static GRID_FILLED: AtomicBool = AtomicBool::new(false);

/// Whether the fitted lights' grid currently holds lights.
pub fn grid_filled() -> bool {
    GRID_FILLED.load(Ordering::Relaxed)
}

/// Notes whether the grid now holds lights, and says whether it held them
/// before. An area with no fitted lights after one with them empties the
/// grid again (`scene`).
pub fn note_grid(filled: bool) -> bool {
    GRID_FILLED.swap(filled, Ordering::Relaxed)
}
