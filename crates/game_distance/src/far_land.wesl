// The land beyond an area (`lib.rs`), and the landmarks on it. It has no
// texture of its own. The suns and the soft light come from the sky, and the
// haze is the one that the area's own surfaces take
// (`kjk::lighting::fog_share`), in the colour of the calculated sky.

import bevy_pbr::render::forward_io::VertexOutput;
import bevy_pbr::render::mesh_view_bindings::view;
import kjk::lighting::fog_share;
import kjk::sky_air::view_uv;
import kjk::tone::{decode_22, encode_22};

struct Land {
    // The way toward each sun (Bevy space), and its linear light on a surface
    // that faces it.
    way1: vec4<f32>,
    sun1: vec4<f32>,
    way2: vec4<f32>,
    sun2: vec4<f32>,
    // rgb the soft light (linear), w 1 when the main pass is linear.
    soft: vec4<f32>,
    // As the area's surfaces have them (`OdysseyParams`).
    fog_color: vec4<f32>,
    fog_range: vec4<f32>,
    // x 1 when there is a calculated sky.
    more: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> land: Land;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var sky_tex: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var sky_sampler: sampler;

fn hash(p: vec2<f32>) -> f32 {
    var h = (bitcast<u32>(i32(p.x)) * 0x9e3779b1u) ^ (bitcast<u32>(i32(p.y)) * 0x85ebca77u);
    h = (h ^ (h >> 15u)) * 0x2c1b3c6du;
    h = (h ^ (h >> 12u)) * 0x297a2d39u;
    return f32((h ^ (h >> 15u)) & 0xffffu) / 65535.0;
}

fn noise(p: vec2<f32>) -> f32 {
    let cell = floor(p);
    let f = p - cell;
    let t = f * f * (3.0 - 2.0 * f);
    return mix(
        mix(hash(cell), hash(cell + vec2<f32>(1.0, 0.0)), t.x),
        mix(hash(cell + vec2<f32>(0.0, 1.0)), hash(cell + vec2<f32>(1.0, 1.0)), t.x),
        t.y,
    );
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let at = in.world_position.xyz;
    let from_eye = at - view.world_position;
    let distance = length(from_eye);
    let normal = normalize(in.world_normal);
    // Streaks of finer and coarser sand, each size only where a pixel is
    // smaller than it.
    let pixel = distance * 0.0012;
    let fine = (noise(at.xz * vec2<f32>(0.045, 0.11)) - 0.5) * smoothstep(9.0, 3.0, pixel);
    let wide = (noise(at.xz * vec2<f32>(0.0065, 0.013)) - 0.5) * smoothstep(60.0, 20.0, pixel);
    let albedo = decode_22(in.color.rgb) * (1.0 + 0.26 * fine + 0.38 * wide);
    var light = land.sun1.rgb * max(dot(normal, land.way1.xyz), 0.0)
        + land.sun2.rgb * max(dot(normal, land.way2.xyz), 0.0);
    // The soft light of the sky from above, and the sand's own light from
    // below on a steep face.
    let up = 0.5 + 0.5 * normal.y;
    let flat_light = land.sun1.rgb * max(land.way1.y, 0.0) + land.sun2.rgb * max(land.way2.y, 0.0);
    light += land.soft.rgb * up + flat_light * decode_22(in.color.rgb) * (1.0 - up);
    let colour = albedo * light;

    let amount = fog_share(land.fog_range, land.fog_color.w, distance);
    // The haze has the area's own colour close by, and that of the sky just
    // over the horizon far away.
    var haze = land.fog_color.rgb;
    if land.more.x > 0.5 {
        let way = normalize(vec3<f32>(from_eye.x, max(from_eye.y, 0.0) + 0.012 * distance, from_eye.z));
        let sky = textureSampleLevel(sky_tex, sky_sampler, view_uv(way), 0.0).rgb;
        haze = mix(haze, encode_22(clamp(sky, vec3<f32>(0.0), vec3<f32>(1.0))), smoothstep(300.0, 2500.0, distance));
    }
    let seen = mix(encode_22(clamp(colour, vec3<f32>(0.0), vec3<f32>(1.0))), haze, amount);
    if land.soft.w > 0.5 {
        return vec4<f32>(decode_22(seen), 1.0);
    }
    return vec4<f32>(seen, 1.0);
}
