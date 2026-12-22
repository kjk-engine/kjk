// The calculated sky as it is seen (`lib.rs`): one read of the view's table
// for each pixel that nothing else covers, and the suns' own discs.

import bevy_pbr::render::mesh_view_bindings::view;
import bevy_pbr::render::view_transformations::position_world_to_clip;
import kjk::tone::encode_22;
import kjk::sky_air::view_uv;

struct Dome {
    // The way toward each sun (Bevy space), w the cosine of half its width.
    way1: vec4<f32>,
    way2: vec4<f32>,
    disc1: vec4<f32>,
    disc2: vec4<f32>,
    // The glare around a disc, against the disc: x the tight halo and y how
    // far from the edge it falls to a third, z the wide glow and w how far
    // from the middle it falls to half (radians).
    glare1: vec4<f32>,
    glare2: vec4<f32>,
    // x and y half the width of each sun (radians), z 1 when the main pass is
    // linear.
    more: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> dome: Dome;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var sky_tex: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var sky_sampler: sampler;

struct Varyings {
    @builtin(position) position: vec4<f32>,
    @location(0) way: vec3<f32>,
}

@vertex
fn vertex(@location(0) position: vec3<f32>) -> Varyings {
    var out: Varyings;
    // The box stands around the eye, whatever its own transform says.
    out.way = position;
    out.position = position_world_to_clip(view.world_position + position);
    return out;
}

fn sun_light(way: vec3<f32>, sun: vec4<f32>, disc: vec4<f32>, glare: vec4<f32>, half_width: f32) -> vec3<f32> {
    if half_width <= 0.0 {
        return vec3<f32>(0.0);
    }
    // The angle from the chord, which keeps its digits where a cosine does not.
    let angle = 2.0 * asin(min(0.5 * length(way - sun.xyz), 1.0));
    let across = angle / half_width;
    let edge = max(fwidth(across), 1e-4);
    let inside = 1.0 - smoothstep(1.0 - edge, 1.0 + edge, across);
    // The disc is darker toward its rim.
    let limb = 1.0 - 0.6 * (1.0 - sqrt(max(1.0 - across * across, 0.0)));
    let halo = glare.x * exp(-max(angle - half_width, 0.0) / glare.y);
    let wide = angle / glare.w;
    let glow = glare.z / (1.0 + wide * wide) * smoothstep(0.8, 0.0, angle);
    return disc.rgb * (inside * limb + halo + glow);
}

@fragment
fn fragment(in: Varyings) -> @location(0) vec4<f32> {
    let way = normalize(in.way);
    // Level 0, as the turn jumps from 1 to 0 at one side of the sky.
    var light = textureSampleLevel(sky_tex, sky_sampler, view_uv(way), 0.0).rgb;
    light += sun_light(way, dome.way1, dome.disc1, dome.glare1, dome.more.x);
    light += sun_light(way, dome.way2, dome.disc2, dome.glare2, dome.more.y);
    if dome.more.z < 0.5 {
        light = encode_22(min(light, vec3<f32>(1.0)));
    }
    return vec4<f32>(light, 1.0);
}
