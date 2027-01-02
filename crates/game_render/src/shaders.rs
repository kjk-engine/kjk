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
//! program starts, as the first installed system (`runtime::HUB`). The
//! checks of the main shader against the game's numbers are the hub's own
//! (probe group "main shader").

use kjk_game::shader_checks::SystemShader;
use kjk_game::system_shader;

/// The buffers whose reads the main shader and its modules clamp.
const MAIN_CLAMPED: &[&str] = &[
    "shadows.casters[",
    "shadows.capsules[",
    "shadows.tiles[",
    "shadows.near_boxes[",
    "shadows.tile_casters[",
    "shadows.tile_boxes_lo[",
    "shadows.tile_boxes_hi[",
    "boxes.boxes[",
    "boxes.tiles[",
    "lights.lights[",
    "lights.tile_masks[",
    "lights.linear_colors[",
    "animated[",
    "ray_numbers[",
    "probe_list.entries[",
    "probe_list.room_lights[",
    "ddgi.probes[",
    "ddgi.dyn_irrad[",
    "rt_direct.texels[",
    "shadow_rays_out.pixels[",
    "exterior_sun.windows[",
    "exterior_sun.boxes[",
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
pub const FALL_BODY: SystemShader = system_shader!(checked_by_build_script "fall_body.wesl");
pub const CLOTH: SystemShader =
    system_shader!(checked_by_build_script "cloth.wesl", clamped = ["sway["]);
pub const CLOTH_WIND: SystemShader =
    system_shader!(checked_by_build_script "cloth_wind.wesl", clamped = ["sway["]);
pub const MOVING_PART: SystemShader =
    system_shader!(checked_by_build_script "moving_part.wesl", clamped = ["sway["]);
/// `kjk::gusts`, the gusts that the cloth and the blown sand share.
pub const GUSTS: SystemShader = system_shader!(checked_by_build_script "gusts.wesl");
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
pub const SSR: SystemShader = system_shader!(checked_by_build_script "ssr.wesl", clamped = ["ddgi.probes[", "lights.lights["]);
/// `kjk::ssr_march`, the reflections' march through the depth pyramid, which
/// the reflection pass and see-through water share.
pub const SSR_MARCH: SystemShader = system_shader!(checked_by_build_script "ssr_march.wesl");
/// The average and the blur of satin surfaces' reflections (`ssr_soft.rs`).
pub const SSR_SOFT: SystemShader = system_shader!(checked_by_build_script "ssr_soft.wesl");
/// The depth pyramid the march skips through (`hiz.rs`).
pub const HIZ: SystemShader = system_shader!(checked_by_build_script "hiz.wesl");
pub const RT_DIRECT: SystemShader = system_shader!(checked_by_build_script
    "rt_direct.wesl",
    clamped = [
        "res_prev[",
        "res_temp[",
        "res_next[",
        "irrad_prev[",
        "irrad_next[",
        "out_grid.texels[",
        "half_grid[",
        "fitted[",
    ]
);
pub const RT_GI: SystemShader = system_shader!(checked_by_build_script
    "rt_gi.wesl",
    clamped = [
        "ddgi.probes[",
        "ddgi.dyn_irrad[",
        "lights.lights[",
        "fitted[",
        "ray_geoms[",
        "ray_tris[",
    ]
);
pub const SHADOW_RAYS: SystemShader = system_shader!(checked_by_build_script
    "shadow_rays.wesl",
    clamped = [
        "ray_numbers[",
        "lights.lights[",
        "lights.tile_masks[",
        "lights.linear_colors[",
        "shadows.casters[",
        "shadows.capsules[",
        "shadows.near_boxes[",
        "shadows.tile_casters[",
        "shadows.tile_boxes_lo[",
        "shadows.tile_boxes_hi[",
        "boxes.boxes[",
        "probe_list.room_lights[",
        "ddgi.probes[",
        "out_shadows.pixels[",
        "near_cache[",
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
pub const GPU_PARTICLES: SystemShader =
    system_shader!(checked_by_build_script "gpu_particles.wesl");
pub const RAIN_SPLASHES: SystemShader = system_shader!(checked_by_build_script
    "rain_splashes.wesl",
    clamped = ["splashes[", "extra[", "params.zones["]
);

/// The ground canvas's update pass (`ground_canvas.rs`).
pub const GROUND_CANVAS: SystemShader = system_shader!(checked_by_build_script "ground_canvas.wesl");

/// The traced sand's maps (`sand_maps.rs`).
pub const SAND_MAPS: SystemShader = system_shader!(checked_by_build_script "sand_maps.wesl");

/// The hub's shaders but the main shader's modules.
const OWN: [SystemShader; 36] = [
    ODYSSEY,
    ODYSSEY_PREPASS,
    LIGHTING,
    PARTICLES,
    DANGLY,
    FALL_BODY,
    CLOTH,
    CLOTH_WIND,
    MOVING_PART,
    GUSTS,
    NOWHERE,
    NOWHERE_FRAGMENT,
    SKIN_ONCE,
    SHADOW_TILES,
    SABER_CAPSULE,
    LEGACY_BLEND,
    EFFECTS_QUALITY,
    SHELL,
    SSR,
    SSR_MARCH,
    HIZ,
    RT_DIRECT,
    RT_GI,
    SHADOW_RAYS,
    VOLUMETRICS,
    SKY_HAZE,
    FOG_GRID,
    AIR_LIGHT,
    RAIN_MAP,
    RAIN_RIPPLES,
    RAIN_FALL,
    RAIN_RUNOFF,
    RAIN_SPLASHES,
    GPU_PARTICLES,
    GROUND_CANVAS,
    SAND_MAPS,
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

/// The hub's probe groups, which `kjk sim probes` runs beside the game's
/// (`runtime::HUB`). Empty without the `probes` feature.
#[cfg(feature = "probes")]
pub const PROBES: &[kjk_game::systems::ProbeGroup] = &[("main shader", probes)];
#[cfg(not(feature = "probes"))]
pub const PROBES: &[kjk_game::systems::ProbeGroup] = &[];

/// The main surface shader and its modules, one after the other, for the
/// checks that look for a declaration in whichever file holds it.
#[cfg(feature = "probes")]
pub(crate) fn main_source() -> String {
    std::iter::once(ODYSSEY)
        .chain(MAIN_MODULES)
        .map(|shader| shader.text())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The probes of the main shader (`kjk sim probes`, group "main shader").
#[cfg(feature = "probes")]
fn probes() -> kjk_game::systems::Checks {
    let found = mismatched_lengths();
    let detail = if found.is_empty() {
        "none".to_string()
    } else {
        found.join("; ")
    };
    vec![(
        "the shaders' list lengths are the CPU's",
        sim::probe::check(found.is_empty(), detail),
    )]
}

/// The value of `const NAME: u32 = N;` (or `Nu`) in `source`.
#[cfg(feature = "probes")]
fn wgsl_const(source: &str, name: &str) -> Option<usize> {
    let wanted = format!("const {name}: u32 = ");
    source.lines().find_map(|line| {
        let value = line.trim().strip_prefix(&wanted)?;
        value
            .trim_end_matches(';')
            .trim_end_matches('u')
            .parse()
            .ok()
    })
}

/// The length of the field `field: array<_, N>` in `source`.
#[cfg(feature = "probes")]
fn wgsl_array(source: &str, field: &str) -> Option<usize> {
    let wanted = format!("{field}: array<");
    let declared = format!(" {wanted}");
    source.lines().find_map(|line| {
        let line = line.trim();
        let rest = (line.strip_prefix(&wanted))
            .or_else(|| line.split_once(&declared).map(|(_, rest)| rest))?;
        let (_, length) = rest.rsplit_once(", ")?;
        length
            .trim_end_matches(';')
            .trim_end_matches(">,")
            .trim_end_matches('>')
            .parse()
            .ok()
    })
}

/// The lengths in `odyssey.wesl` (with its modules) and `odyssey_prepass.wesl` that differ
/// from the CPU's, as "name: shader N, CPU M". A shader that clamps to a
/// longer length than the CPU wrote would still read past what the CPU
/// meant.
#[cfg(feature = "probes")]
fn mismatched_lengths() -> Vec<String> {
    use kjk_game::shadows;
    let source = &main_source();
    let prepass = &ODYSSEY_PREPASS.text();
    let shadow_rays = &SHADOW_RAYS.text();
    let wanted: [(&str, Option<usize>, usize); 50] = [
        ("CASTERS", wgsl_const(source, "CASTERS"), shadows::CASTERS),
        (
            "NEAR_BOXES",
            wgsl_const(source, "NEAR_BOXES"),
            shadows::NEAR_BOXES,
        ),
        (
            "CAPSULES",
            wgsl_const(source, "CAPSULES"),
            shadows::CAPSULES,
        ),
        ("TILES", wgsl_const(source, "TILES"), shadows::TILES),
        ("BOXES", wgsl_const(source, "BOXES"), shadows::BOXES),
        (
            "KEPT_TILES",
            wgsl_const(source, "KEPT_TILES"),
            shadows::KEPT_TILES,
        ),
        (
            "KEPT_LIGHTS",
            wgsl_const(source, "KEPT_LIGHTS"),
            shadows::KEPT_LIGHTS,
        ),
        (
            "MAX_LIGHTS",
            wgsl_const(source, "MAX_LIGHTS"),
            kjk_game::lights::MAX_LIGHTS,
        ),
        (
            "TILE_MASK_WORDS",
            wgsl_const(source, "TILE_MASK_WORDS"),
            kjk_game::lights::TILE_MASK_WORDS,
        ),
        (
            "ANIMATED_SLOTS",
            wgsl_const(source, "ANIMATED_SLOTS"),
            kjk_game::lights::ANIMATED_SLOTS,
        ),
        (
            "prepass ANIMATED_SLOTS",
            wgsl_const(prepass, "ANIMATED_SLOTS"),
            kjk_game::lights::ANIMATED_SLOTS,
        ),
        (
            "animated",
            wgsl_array(source, "animated"),
            kjk_game::lights::ANIMATED_SLOTS,
        ),
        (
            "prepass animated",
            wgsl_array(prepass, "animated"),
            kjk_game::lights::ANIMATED_SLOTS,
        ),
        (
            "PROBE_SLOTS",
            wgsl_const(source, "PROBE_SLOTS"),
            kjk_game::light_probes::PROBE_SLOTS,
        ),
        ("casters", wgsl_array(source, "casters"), shadows::CASTERS),
        (
            "capsules",
            wgsl_array(source, "capsules"),
            shadows::CAPSULES,
        ),
        (
            "near_boxes",
            wgsl_array(source, "near_boxes"),
            shadows::NEAR_BOXES,
        ),
        ("boxes", wgsl_array(source, "boxes"), shadows::BOXES),
        (
            "lights",
            wgsl_array(source, "lights"),
            kjk_game::lights::MAX_LIGHTS,
        ),
        (
            "tile_masks",
            wgsl_array(source, "tile_masks"),
            kjk_game::lights::TILE_MASK_WORDS,
        ),
        (
            "linear_colors",
            wgsl_array(source, "linear_colors"),
            kjk_game::lights::MAX_LIGHTS,
        ),
        (
            "tile_casters",
            wgsl_array(source, "tile_casters"),
            kjk_game::lights::TILE_MASK_WORDS,
        ),
        (
            "tile_boxes_lo",
            wgsl_array(source, "tile_boxes_lo"),
            kjk_game::lights::TILE_MASK_WORDS,
        ),
        (
            "tile_boxes_hi",
            wgsl_array(source, "tile_boxes_hi"),
            kjk_game::lights::TILE_MASK_WORDS,
        ),
        (
            "entries",
            wgsl_array(source, "entries"),
            kjk_game::light_probes::PROBE_SLOTS,
        ),
        (
            "room_lights",
            wgsl_array(source, "room_lights"),
            kjk_game::light_probes::PROBE_SLOTS,
        ),
        (
            "room_sides",
            wgsl_array(source, "room_sides"),
            kjk_game::lights::VIS_ROOMS,
        ),
        (
            "shadow_rays CASTERS",
            wgsl_const(shadow_rays, "CASTERS"),
            shadows::CASTERS,
        ),
        (
            "shadow_rays NEAR_BOXES",
            wgsl_const(shadow_rays, "NEAR_BOXES"),
            shadows::NEAR_BOXES,
        ),
        (
            "shadow_rays CAPSULES",
            wgsl_const(shadow_rays, "CAPSULES"),
            shadows::CAPSULES,
        ),
        (
            "shadow_rays TILES",
            wgsl_const(shadow_rays, "TILES"),
            shadows::TILES,
        ),
        (
            "shadow_rays BOXES",
            wgsl_const(shadow_rays, "BOXES"),
            shadows::BOXES,
        ),
        (
            "shadow_rays KEPT_TILES",
            wgsl_const(shadow_rays, "KEPT_TILES"),
            shadows::KEPT_TILES,
        ),
        (
            "shadow_rays MAX_LIGHTS",
            wgsl_const(shadow_rays, "MAX_LIGHTS"),
            kjk_game::lights::MAX_LIGHTS,
        ),
        (
            "shadow_rays TILE_MASK_WORDS",
            wgsl_const(shadow_rays, "TILE_MASK_WORDS"),
            kjk_game::lights::TILE_MASK_WORDS,
        ),
        (
            "shadow_rays PROBE_SLOTS",
            wgsl_const(shadow_rays, "PROBE_SLOTS"),
            kjk_game::light_probes::PROBE_SLOTS,
        ),
        (
            "shadow_rays casters",
            wgsl_array(shadow_rays, "casters"),
            shadows::CASTERS,
        ),
        (
            "shadow_rays capsules",
            wgsl_array(shadow_rays, "capsules"),
            shadows::CAPSULES,
        ),
        (
            "shadow_rays near_boxes",
            wgsl_array(shadow_rays, "near_boxes"),
            shadows::NEAR_BOXES,
        ),
        (
            "shadow_rays boxes",
            wgsl_array(shadow_rays, "boxes"),
            shadows::BOXES,
        ),
        (
            "shadow_rays lights",
            wgsl_array(shadow_rays, "lights"),
            kjk_game::lights::MAX_LIGHTS,
        ),
        (
            "shadow_rays tile_masks",
            wgsl_array(shadow_rays, "tile_masks"),
            kjk_game::lights::TILE_MASK_WORDS,
        ),
        (
            "shadow_rays linear_colors",
            wgsl_array(shadow_rays, "linear_colors"),
            kjk_game::lights::MAX_LIGHTS,
        ),
        (
            "shadow_rays tile_casters",
            wgsl_array(shadow_rays, "tile_casters"),
            kjk_game::lights::TILE_MASK_WORDS,
        ),
        (
            "shadow_rays tile_boxes_lo",
            wgsl_array(shadow_rays, "tile_boxes_lo"),
            kjk_game::lights::TILE_MASK_WORDS,
        ),
        (
            "shadow_rays tile_boxes_hi",
            wgsl_array(shadow_rays, "tile_boxes_hi"),
            kjk_game::lights::TILE_MASK_WORDS,
        ),
        (
            "shadow_rays entries",
            wgsl_array(shadow_rays, "entries"),
            kjk_game::light_probes::PROBE_SLOTS,
        ),
        (
            "shadow_rays room_lights",
            wgsl_array(shadow_rays, "room_lights"),
            kjk_game::light_probes::PROBE_SLOTS,
        ),
        (
            "prepass SR_CASTERS",
            wgsl_const(prepass, "SR_CASTERS"),
            shadows::CASTERS,
        ),
        (
            "prepass casters",
            wgsl_array(prepass, "casters"),
            shadows::CASTERS,
        ),
    ];
    wanted
        .into_iter()
        .filter(|(_, shader, cpu)| *shader != Some(*cpu))
        .map(|(name, shader, cpu)| format!("{name}: shader {shader:?}, CPU {cpu}"))
        .collect()
}
