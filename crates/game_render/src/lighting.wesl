// What the scene's surfaces (`odyssey.wesl`) and the grass (`grass.wesl`)
// light and fog alike. Loaded once, by `material::OdysseyMaterialPlugin`.

import bevy_pbr::render::mesh_view_bindings::view;
import kjk::tone::{decode_22, encode_22};

// The lightning's light (`weather::Flash`) at `world_position`: `colour`
// falling off to nothing at the radius `at.w` round `at.xyz`; none while
// that radius is 0.
fn flash(world_position: vec3<f32>, at: vec4<f32>, colour: vec3<f32>) -> vec3<f32> {
    let radius = at.w;
    let falloff = max(0.0, 1.0 - distance(world_position, at.xyz) / max(radius, 1e-3));
    return colour * falloff * step(1e-3, radius);
}

/// How much of the fog's colour covers a surface at `distance`. With
/// `range.z` it is the haze that the area shares with the land beyond it
/// (`distance_file::Haze`): a low haze that covers `low_most` at most, and a
/// thin one over the rest.
fn fog_share(range: vec4<f32>, low_most: f32, distance: f32) -> f32 {
    if range.z > 0.0 {
        let low = low_most * (1.0 - exp(-distance / range.z));
        return low + (1.0 - low_most) * (1.0 - exp(-distance / max(range.w, 1.0)));
    }
    return 1.0 - clamp((range.y - distance) / max(range.y - range.x, 1e-4), 0.0, 1.0);
}

// The area's linear fog (the ARE's `SunFogNear` and `SunFogFar`,
// `docs/GRASS-WEATHER.md`), by the straight-line distance from the eye:
// none nearer than `range.x`, all of `fog_colour` from `range.y` on, in
// proportion between. A far edge at or before the near one turns the fog
// on at once at the far edge.
fn fog(colour: vec3<f32>, world_position: vec3<f32>, range: vec4<f32>, fog_colour: vec3<f32>) -> vec3<f32> {
    let distance = length(world_position - view.world_position);
    let near = range.x;
    let far = range.y;
    let amount = 1.0 - clamp((far - distance) / max(far - near, 1e-4), 0.0, 1.0);
    return mix(colour, fog_colour, amount);
}

// Legacy see-through surfaces laid over the linear HDR frame `bg`
// (`legacy_blend`). They were blended in gamma space as KOTOR blended them:
// `accum` is their gamma-encoded light and `trans` how much of the frame
// shows through. The frame's light above 1 is kept apart and dimmed only by
// `trans`, so an HDR highlight behind smoke stays bright. A channel that is
// negative, not a number or endless comes out as 0.
fn legacy_over(bg: vec3<f32>, accum: vec3<f32>, trans: vec3<f32>) -> vec3<f32> {
    let base_lin = clamp(bg, vec3<f32>(0.0), vec3<f32>(1.0));
    let over_lin = max(bg - vec3<f32>(1.0), vec3<f32>(0.0));
    let blended_gamma = clamp(trans * encode_22(base_lin) + accum, vec3<f32>(0.0), vec3<f32>(4.0));
    let result = decode_22(blended_gamma) + over_lin * max(trans, vec3<f32>(0.0));
    let valid = (result >= vec3<f32>(0.0)) & (result < vec3<f32>(1e20));
    return select(vec3<f32>(0.0), clamp(result, vec3<f32>(0.0), vec3<f32>(60000.0)), valid);
}

// Reactive mask strength for FSR 3.1 / temporal upscalers from legacy
// transparent accumulation (`accum`) and transmittance (`trans`).
fn legacy_reactivity(accum: vec3<f32>, trans: vec3<f32>) -> f32 {
    let accum_luma = dot(max(accum, vec3<f32>(0.0)), vec3<f32>(0.2126, 0.7152, 0.0722));
    let opacity = 1.0 - min(trans.r, min(trans.g, trans.b));
    return clamp(max(accum_luma, opacity), 0.0, 1.0);
}
