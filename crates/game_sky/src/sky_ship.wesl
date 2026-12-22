// The ships of a sky file's lanes (`traffic.rs`). Every ship with one texture
// is in one mesh, and each corner reads its own ship's place.

import bevy_pbr::render::mesh_view_bindings::view;
import bevy_pbr::render::view_transformations::position_world_to_clip;
@if(PREPASS_PIPELINE && MOTION_VECTOR_PREPASS) import bevy_pbr::prepass::bindings::previous_view_uniforms;
@if(!PREPASS_PIPELINE) import kjk::tone::{decode_22, encode_22};
@if(!PREPASS_PIPELINE) import kjk::sky_air::view_uv;

struct Ship {
    // w its size.
    at: vec4<f32>,
    turn: vec4<f32>,
    // w 1 when it was there a frame ago too.
    was_at: vec4<f32>,
    was_turn: vec4<f32>,
}

struct Light {
    way1: vec4<f32>,
    sun1: vec4<f32>,
    way2: vec4<f32>,
    sun2: vec4<f32>,
    // w 1 when the main pass is linear.
    soft: vec4<f32>,
    // rgb the suns' light that the ground throws back up.
    ground: vec4<f32>,
    // rgb what a metre of air takes out, w 1 when the sky is calculated.
    air: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> light: Light;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var colour_tex: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var colour_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var<storage, read> ships: array<Ship>;
@group(constants::MATERIAL_BIND_GROUP) @binding(4) var sky_tex: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(5) var sky_sampler: sampler;

struct Varyings {
    @builtin(position) @invariant position: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) was_world: vec3<f32>,
}

fn turned(by: vec4<f32>, v: vec3<f32>) -> vec3<f32> {
    return v + 2.0 * cross(by.xyz, cross(by.xyz, v) + by.w * v);
}

@vertex
fn vertex(
    @location(0) at: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) index: u32,
) -> Varyings {
    let ship = ships[min(index, arrayLength(&ships) - 1u)];
    var out: Varyings;
    out.world = ship.at.xyz + turned(ship.turn, at * ship.at.w);
    out.was_world = ship.was_at.xyz + turned(ship.was_turn, at * ship.at.w);
    out.normal = turned(ship.turn, normal);
    out.uv = uv;
    out.position = position_world_to_clip(out.world);
    return out;
}

@if(PREPASS_PIPELINE) {
@if(MOTION_VECTOR_PREPASS) {
struct Motion {
    @location(1) motion_vector: vec2<f32>,
}

@fragment
fn fragment(in: Varyings) -> Motion {
    let now = view.unjittered_clip_from_world * vec4<f32>(in.world, 1.0);
    let then = previous_view_uniforms.clip_from_world * vec4<f32>(in.was_world, 1.0);
    var out: Motion;
    out.motion_vector = (now.xy / now.w - then.xy / then.w) * vec2<f32>(0.5, -0.5);
    return out;
}
} @else {
@fragment
fn fragment(in: Varyings) {
}
}
} @else {
@fragment
fn fragment(in: Varyings, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let normal = normalize(select(-in.normal, in.normal, front));
    let lit = light.sun1.rgb * max(dot(normal, light.way1.xyz), 0.0)
        + light.sun2.rgb * max(dot(normal, light.way2.xyz), 0.0)
        + mix(light.ground.rgb, light.soft.rgb, 0.5 + 0.5 * normal.y);
    var colour = decode_22(textureSample(colour_tex, colour_sampler, in.uv).rgb) * lit;
    if light.air.w > 0.5 {
        let to_ship = in.world - view.world_position;
        let far = length(to_ship);
        let behind = textureSampleLevel(sky_tex, sky_sampler, view_uv(to_ship / far), 0.0).rgb;
        colour = mix(behind, colour, exp(-light.air.rgb * far));
    }
    if light.soft.w < 0.5 {
        colour = encode_22(min(colour, vec3<f32>(1.0)));
    }
    return vec4<f32>(colour, 1.0);
}
}
