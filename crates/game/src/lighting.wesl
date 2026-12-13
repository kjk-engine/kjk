// What the scene's surfaces (`odyssey.wesl`) and the grass (`grass.wesl`)
// light and fog alike. Loaded once, by `material::OdysseyMaterialPlugin`.

import bevy_pbr::render::mesh_view_bindings::view;

// The lightning's light (`weather::Flash`) at `world_position`: `colour`
// falling off to nothing at the radius `at.w` round `at.xyz`; none while
// that radius is 0.
fn flash(world_position: vec3<f32>, at: vec4<f32>, colour: vec3<f32>) -> vec3<f32> {
    let radius = at.w;
    let falloff = max(0.0, 1.0 - distance(world_position, at.xyz) / max(radius, 1e-3));
    return colour * falloff * step(1e-3, radius);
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

// A stored (gamma-encoded) value as linear light, by the sRGB curve. A
// value above 1 follows the same curve on.
fn decode(value: vec3<f32>) -> vec3<f32> {
    let v = max(value, vec3<f32>(0.0));
    let low = v / 12.92;
    let high = pow((v + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
    return select(high, low, v <= vec3<f32>(0.04045));
}

// Linear light as the stored (gamma-encoded) value, by the sRGB curve. It
// undoes `decode`.
fn encode(value: vec3<f32>) -> vec3<f32> {
    let v = max(value, vec3<f32>(0.0));
    let low = v * 12.92;
    let high = 1.055 * pow(v, vec3<f32>(1.0 / 2.4)) - vec3<f32>(0.055);
    return select(high, low, v <= vec3<f32>(0.0031308));
}

// Pure power 2.2 decode/encode for Enhanced mode's internal linear pipeline:
// texture * lightmap products and the Modulate legacy blend remain exact
// under a pure power (`LIGHTING-PLAN.md` step 9).
fn decode_22(value: vec3<f32>) -> vec3<f32> {
    return pow(max(value, vec3<f32>(0.0)), vec3<f32>(2.2));
}

fn encode_22(value: vec3<f32>) -> vec3<f32> {
    return pow(max(value, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.2));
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
