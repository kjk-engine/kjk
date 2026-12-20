// Two helpers of the remaster: the ground's debug map and the share of a
// plant's shadow. It is split out of the main surface shader, `odyssey.wesl`,
// which imports it.

import bevy_pbr::render::forward_io::VertexOutput;
import kjk::odyssey_bindings::{HAS_LIGHTMAP, LUMA, lightmap_sampler, lightmap_texture, params};
import kjk::odyssey_helpers::{max3};
@if(GROUND_LAYERS) import kjk::odyssey_ground::{ground_map_colour, ground_print_debug};
@if(GROUND_LAYERS) import kjk::ground_compose::{ground};

// The map of the ground's layers (`ground::GroundView::Masks`): a floor the
// ground takes over shows the colour of its strongest layer, unlit, in
// place of `value`.
fn with_ground_map(in: VertexOutput, value: vec4<f32>) -> vec4<f32> {
@if(GROUND_LAYERS && !ROCK_WALL) {
    // The mud and its reflections can hide the red if it is painted before lighting.
    if ground_print_debug > 0.0 {
        return vec4<f32>(mix(value.rgb, vec3<f32>(1.0, 0.0, 0.0), ground_print_debug), value.a);
    }
    if u32(ground.info.z) == 1u {
        var lit = 1.0;
@if(HAS_LIGHTMAP_TEX && VERTEX_UVS_B) {
        if (params.flags & HAS_LIGHTMAP) != 0u {
            lit = dot(textureSampleLevel(lightmap_texture, lightmap_sampler, in.uv_b, 0.0).rgb, LUMA);
        }
}
        return vec4<f32>(ground_map_colour(in.world_position.xyz, lit), 1.0);
    }
    // The lightmap's brightness under the ground (`GroundView::Shade`), to
    // set the layers' shade by: blue under 0.1, cyan 0.2, green 0.3,
    // yellow 0.4, red 0.5 and over.
    if u32(ground.info.z) == 2u {
        var lit = 1.0;
@if(HAS_LIGHTMAP_TEX && VERTEX_UVS_B) {
        if (params.flags & HAS_LIGHTMAP) != 0u {
            lit = dot(textureSampleLevel(lightmap_texture, lightmap_sampler, in.uv_b, 0.0).rgb, LUMA);
        }
}
        let t = clamp(lit / 0.5, 0.0, 1.0) * 4.0;
        let ramp = array<vec3<f32>, 5>(
            vec3<f32>(0.1, 0.2, 1.0), vec3<f32>(0.0, 0.9, 0.9), vec3<f32>(0.1, 0.9, 0.2),
            vec3<f32>(1.0, 0.9, 0.1), vec3<f32>(1.0, 0.15, 0.1));
        let i = min(u32(t), 3u);
        return vec4<f32>(mix(ramp[i], ramp[i + 1u], t - f32(i)), 1.0);
    }
}
    return value;
}

/// The share of a plant's shadow a surface takes: none where its texture
/// glows.
fn tex_glow_share(self_lit: vec3<f32>) -> f32 {
    return 1.0 - smoothstep(0.05, 0.5, max3(self_lit));
}
