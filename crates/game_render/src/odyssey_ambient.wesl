// Ambient occlusion and the dark room's lift. It is split out of the main
// surface shader, `odyssey.wesl`, which imports it.

import kjk::lighting::{flash, fog};
import kjk::tone::{decode, encode, decode_22, encode_22};
@if(OCCLUDED) import bevy_pbr::render::mesh_view_bindings::screen_space_ambient_occlusion_texture;
@if(OCCLUDED) import bevy_pbr::ssao::utils::ssao_multibounce;
@if(DEPTH_PREPASS) import bevy_pbr::render::mesh_view_bindings::depth_prepass_texture;
import kjk::odyssey_bindings::{LUMA, lights, params};
import kjk::odyssey_helpers::{view_distance};

// How open the fragment at `pixel` is to the room's light: 1 in the open,
// less where something stands close to it (`ambient_occlusion`). It is 1
// on a surface the occlusion is not worked out for: under Classic lighting,
// under multisampling, and on what is truly see-through.
//
// The occlusion at a pixel is worked out for the surface whose depth the
// prepass holds there. A blended opaque surface (a bush, a bantha's hair)
// is in the prepass only where it is solid (`material.rs`'s
// `PROXY_SOLID`). Where it is less solid, the prepass holds what lies
// behind it, and the occlusion there is that surface's. Where a wall stands
// behind a bush, that occlusion is dark, and it drew a dark outline along
// the bush's edges and dark patches through its leaves. So a fragment that
// stands more than `OWN_GAP` metres in front of the surface in the prepass
// takes no occlusion, as a see-through surface takes none. A fragment the
// prepass drew stands where the prepass's surface is, and keeps its
// occlusion. So does a blended patch laid on the ground, such as a pile of
// sand, which takes the occlusion of the ground under it.
const OWN_GAP: f32 = 0.1;

fn ambient_open(pixel: vec4<f32>) -> f32 {
@if(OCCLUDED) {
@if(!ROOM_SURFACE) {
@if(DEPTH_PREPASS) {
@if(!MULTISAMPLED) {
    let at = clamp(vec2<i32>(pixel.xy), vec2<i32>(0), vec2<i32>(textureDimensions(depth_prepass_texture)) - 1);
    let drawn = textureLoad(depth_prepass_texture, at, 0i);
    if drawn != pixel.z && view_distance(drawn) - view_distance(pixel.z) > OWN_GAP {
        return 1.0;
    }
}
}
}
    let ssao_at = clamp(vec2<i32>(pixel.xy), vec2<i32>(0), vec2<i32>(textureDimensions(screen_space_ambient_occlusion_texture)) - 1);
    return textureLoad(screen_space_ambient_occlusion_texture, ssao_at, 0i).r;
} @else {
    return 1.0;
}
}

fn ao_strength_scale() -> f32 {
    let raw = (lights.visual_scales >> 16u) & 0xffffu;
    return select(f32(raw - 1u) * 0.001, 1.0, raw == 0u);
}

fn dark_room_light() -> f32 {
    return max(lights.sun_color.w, 0.0);
}

// Smoothly lifts very dark and unlit indirect lighting in linear space when the
// player raises `display.dark_room_light` (`0.0` = off, `1.0` = 100%). Bright
// lit areas are untouched, and subtle hemisphere + AO modulation preserves 3D
// form inside otherwise pitch-black rooms.
fn apply_dark_room_lift(
    lin: vec3<f32>,
    normal: vec3<f32>,
    has_normal: bool,
    ao_lin: vec3<f32>,
) -> vec3<f32> {
    let lift = dark_room_light();
    if lift <= 0.001 {
        return lin;
    }
    let hemi = select(0.84, 0.72 + 0.28 * clamp(normal.y * 0.5 + 0.5, 0.0, 1.0), has_normal);
    let ao_mod = mix(vec3<f32>(1.0), clamp(ao_lin, vec3<f32>(0.25), vec3<f32>(1.0)), 0.65);
    let amb_lin = decode_22(params.world_ambient.rgb);
    let amb_luma = dot(amb_lin, LUMA);
    let tint = select(
        vec3<f32>(1.0),
        mix(vec3<f32>(1.0), clamp(amb_lin / max(amb_luma, 0.02), vec3<f32>(0.75), vec3<f32>(1.25)), 0.30),
        amb_luma > 0.008,
    );
    let fill = vec3<f32>(0.10 * lift) * tint * hemi * ao_mod;
    let cur_luma = dot(lin, LUMA);
    let target_luma = dot(fill, LUMA);
    let dark_w = 1.0 - smoothstep(0.0, max(target_luma * 3.0, 0.08), cur_luma);
    return lin + fill * dark_w;
}

// What the room's light is multiplied by on a surface of colour `base`
// that is `open` to it. The occlusion is a share of light, so it is taken
// on linear light and brought back to the stored values the lighting is
// worked out on. Light bounces between bright surfaces, so a bright surface
// darkens less than a dark one (Bevy's `ssao_multibounce`).
fn room_light_kept(open: f32, base: vec3<f32>) -> vec3<f32> {
@if(OCCLUDED) {
    let eff_open = clamp(1.0 - (1.0 - open) * ao_strength_scale(), 0.0, 1.0);
    if eff_open >= 0.999 {
        return vec3<f32>(1.0);
    }
    return pow(max(ssao_multibounce(eff_open, decode(base)), vec3<f32>(0.0)), vec3<f32>(1.0 / 2.2));
} @else {
    return vec3<f32>(1.0);
}
}

// The share of the occlusion a lightmapped surface takes, and the share of
// the contact darkening (`contact_shade`) kept beside the occlusion.
// Without the occlusion all of the contact darkening is kept.
@if(OCCLUDED) {
const LIGHTMAP_OCCLUDED: f32 = f32(constants::AO_LIGHTMAP_PERMILLE) / 1000.0;
const CONTACT_KEPT: f32 = f32(constants::AO_CONTACT_PERMILLE) / 1000.0;
} @else {
const LIGHTMAP_OCCLUDED: f32 = 0.0;
const CONTACT_KEPT: f32 = 1.0;
}
