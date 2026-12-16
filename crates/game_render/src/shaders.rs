//! The rendering hub's shaders, declared as a rendering system in a crate
//! of its own declares its own (`system_shader!`, docs/SYSTEM-CRATES.md).
//! Each is read from `crates/game_render/src` in a build with
//! `disk-shaders`, compiled again when its file changes, checked by
//! `kjk sim probes` (group "system shaders"), and refused by a players'
//! build when it names a spare slot of the look-dev build. That last check
//! is the hub's build script's (`build.rs`), as the game's is for its own
//! shaders, since the main shader's own module declares the look-dev
//! bindings (`main_shader::spare_slots_in`). The hub loads
//! each where its plugin is built, and hands the list to the game when the
//! program starts (`runtime::install`).

use kjk_game::shader_checks::SystemShader;
use kjk_game::system_shader;

/// The buffers whose reads the main shader and its modules clamp.
const MAIN_CLAMPED: &[&str] = &[
    "shadows.casters[",
    "shadows.capsules[",
    "shadows.tiles[",
    "shadows.near_boxes[",
    "boxes.boxes[",
    "boxes.tiles[",
    "lights.lights[",
    "lights.tile_masks[",
    "animated[",
    "ray_numbers[",
    "probe_list.entries[",
    "probe_list.room_lights[",
    "ddgi.probes[",
    "rt_direct.texels[",
];

/// The main surface shader, `kjk::odyssey`.
pub const ODYSSEY: SystemShader = SystemShader {
    clamped: MAIN_CLAMPED,
    ..system_shader!(checked_by_build_script "odyssey.wesl")
};

include!(concat!(env!("OUT_DIR"), "/main_shader_modules.rs"));

pub const ODYSSEY_PREPASS: SystemShader =
    system_shader!(checked_by_build_script "odyssey_prepass.wesl", clamped = ["animated["]);
/// `kjk::lighting`, the flash and the fog that the main material and the
/// grass share.
pub const LIGHTING: SystemShader = system_shader!(checked_by_build_script "lighting.wesl");
pub const PARTICLES: SystemShader =
    system_shader!(checked_by_build_script "particles.wesl", clamped = ["particles["]);
pub const DANGLY: SystemShader =
    system_shader!(checked_by_build_script "dangly.wesl", clamped = ["sway["]);
pub const CLOTH: SystemShader =
    system_shader!(checked_by_build_script "cloth.wesl", clamped = ["sway["]);
pub const NOWHERE: SystemShader = system_shader!(checked_by_build_script "nowhere.wesl");
pub const NOWHERE_FRAGMENT: SystemShader =
    system_shader!(checked_by_build_script "nowhere_fragment.wesl");
pub const SKIN_ONCE: SystemShader =
    system_shader!(checked_by_build_script "skin_once.wesl", clamped = ["sway["]);
pub const SHADOW_TILES: SystemShader = system_shader!(checked_by_build_script
    "shadow_tiles.wesl",
    clamped = ["joints[", "draws[", "sway["]
);
pub const SABER_CAPSULE: SystemShader =
    system_shader!(checked_by_build_script "saber_capsule.wesl");
pub const LEGACY_BLEND: SystemShader = system_shader!(checked_by_build_script "legacy_blend.wesl");
pub const EFFECTS_QUALITY: SystemShader =
    system_shader!(checked_by_build_script "effects_quality.wesl");
pub const SHELL: SystemShader =
    system_shader!(checked_by_build_script "shell.wesl", clamped = ["sway["]);
pub const GLOW_SHELL: SystemShader =
    system_shader!(checked_by_build_script "glow_shell.wesl", clamped = ["sway["]);
pub const REFRACTION: SystemShader = system_shader!(checked_by_build_script "refraction.wesl");
pub const SSR: SystemShader = system_shader!(checked_by_build_script "ssr.wesl", clamped = ["ddgi.probes[", "lights.lights["]);
pub const RT_DIRECT: SystemShader = system_shader!(checked_by_build_script
    "rt_direct.wesl",
    clamped = [
        "res_prev[",
        "res_temp[",
        "res_next[",
        "irrad_prev[",
        "irrad_next[",
        "out_grid.texels[",
        "fitted[",
    ]
);
pub const RT_GI: SystemShader = system_shader!(checked_by_build_script
    "rt_gi.wesl",
    clamped = [
        "ddgi.probes[",
        "lights.lights[",
        "fitted[",
        "ray_geoms[",
        "ray_tris[",
    ]
);
pub const VOLUMETRICS: SystemShader =
    system_shader!(checked_by_build_script "volumetrics.wesl", clamped = ["vol.lights["]);
pub const SKY_HAZE: SystemShader = system_shader!(checked_by_build_script "sky_haze.wesl");
pub const FOG_GRID: SystemShader = system_shader!(checked_by_build_script
    "fog_grid.wesl",
    clamped = [
        "cull_lights[",
        "lights[",
        "fog.pockets[",
        "beams.faces[",
        "beams.slots[",
    ]
);
pub const AIR_LIGHT: SystemShader = system_shader!(checked_by_build_script "air_light.wesl");
pub const RAIN_MAP: SystemShader = system_shader!(checked_by_build_script "rain_map.wesl");
pub const RAIN_RIPPLES: SystemShader = system_shader!(checked_by_build_script "rain_ripples.wesl");
pub const RAIN_FALL: SystemShader = system_shader!(checked_by_build_script
    "rain_fall.wesl",
    clamped = [
        "lights.lights[",
        "rain.cones[",
        "rain.zone_min[",
        "rain.zone_max[",
    ]
);
pub const RAIN_RUNOFF: SystemShader = system_shader!(checked_by_build_script
    "rain_runoff.wesl",
    clamped = ["lights.lights[", "runoff.cones[", "points["]
);
pub const RAIN_SPLASHES: SystemShader = system_shader!(checked_by_build_script
    "rain_splashes.wesl",
    clamped = ["splashes[", "extra[", "params.zones["]
);

/// The hub's shaders but the main shader's modules.
const OWN: [SystemShader; 28] = [
    ODYSSEY,
    ODYSSEY_PREPASS,
    LIGHTING,
    PARTICLES,
    DANGLY,
    CLOTH,
    NOWHERE,
    NOWHERE_FRAGMENT,
    SKIN_ONCE,
    SHADOW_TILES,
    SABER_CAPSULE,
    LEGACY_BLEND,
    EFFECTS_QUALITY,
    SHELL,
    GLOW_SHELL,
    REFRACTION,
    SSR,
    RT_DIRECT,
    RT_GI,
    VOLUMETRICS,
    SKY_HAZE,
    FOG_GRID,
    AIR_LIGHT,
    RAIN_MAP,
    RAIN_RIPPLES,
    RAIN_FALL,
    RAIN_RUNOFF,
    RAIN_SPLASHES,
];

/// Every shader of the hub: its own, then the main shader's modules.
pub const SHADERS: [SystemShader; OWN.len() + MAIN_MODULES.len()] = joined(OWN, MAIN_MODULES);

/// `a` then `b`, as one list of `N` shaders (`N` is `A + B`).
const fn joined<const A: usize, const B: usize, const N: usize>(
    a: [SystemShader; A],
    b: [SystemShader; B],
) -> [SystemShader; N] {
    assert!(A + B == N, "a list of A + B shaders");
    let mut out = [ODYSSEY; N];
    let mut at = 0;
    while at < A {
        out[at] = a[at];
        at += 1;
    }
    while at < N {
        out[at] = b[at - A];
        at += 1;
    }
    out
}
