// A shell over a model (`shell.rs`): KOTOR's ProgFX shell pass, which
// draws a character's skinned meshes again pushed out along their normals
// in a texture of its own (the stealth field's `fx_tex_stealth`), added to
// what is behind. Bevy's mesh vertex stage (skinning and all), the position
// pushed first.

import bevy_pbr::render::mesh_functions;
import bevy_pbr::render::skinning;
import bevy_pbr::render::forward_io::{Vertex, VertexOutput};
import bevy_pbr::render::mesh_view_bindings::view;
import bevy_pbr::render::view_transformations::position_world_to_clip;
@if(DANGLY) import kjk::sway::{SwayVertex, last_slot};

struct ShellParams {
    tint: vec4<f32>,
    // x: how far each vertex is pushed along its normal (metres); y: how
    // far the texture has scrolled.
    push: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> params: ShellParams;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var shell_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var shell_sampler: sampler;

@if(DANGLY) {
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var<storage, read> sway: array<SwayVertex>;
}

@vertex
fn vertex(
    vertex: Vertex,
    @if(DANGLY) @location(constants::DANGLY_SLOT) slot: u32,
) -> VertexOutput {
    var out: VertexOutput;
@if(DANGLY) {
    let now = sway[min(slot, last_slot(arrayLength(&sway)))].now;
    let position = vec3<f32>(now[0], now[1], now[2]);
} @else {
    let position = vertex.position;
}
@if(SKINNED) {
    let world_from_local = skinning::skin_model(
        vertex.joint_indices,
        vertex.joint_weights,
        vertex.instance_index
    );
} @else {
    let world_from_local = mesh_functions::get_world_from_local(vertex.instance_index);
}
    var pushed = position;
@if(VERTEX_NORMALS) {
    pushed = pushed + normalize(vertex.normal) * params.push.x;
@if(SKINNED) {
    out.world_normal = skinning::skin_normals(world_from_local, vertex.normal);
} @else {
    out.world_normal = mesh_functions::mesh_normal_local_to_world(
        vertex.normal,
        vertex.instance_index
    );
}
}
    out.world_position = mesh_functions::mesh_position_local_to_world(
        world_from_local,
        vec4<f32>(pushed, 1.0)
    );
    out.position = position_world_to_clip(out.world_position.xyz);
@if(VERTEX_UVS_A) {
    out.uv = vertex.uv;
}
@if(VERTEX_OUTPUT_INSTANCE_INDEX) {
    out.instance_index = vertex.instance_index;
}
    return out;
}

fn shade(in: VertexOutput) -> vec4<f32> {
@if(VERTEX_UVS_A) {
    // The view's mip bias, as on the scene's surfaces (`odyssey.wesl`).
    let texel = textureSampleBias(shell_texture, shell_sampler, in.uv + vec2<f32>(params.push.y, 0.0), view.mip_bias);
} @else {
    let texel = vec4<f32>(1.0);
}
    // Bevy blends `AlphaMode::Add` as premultiplied alpha: an alpha of 0
    // keeps all of what is behind, so the colour is purely added.
    return vec4<f32>(texel.rgb * params.tint.rgb * params.tint.a, 0.0);
}

@if(LEGACY_BLEND) {
struct LegacyOut {
    @location(0) accum: vec4<f32>,
    @location(1) transmittance: vec4<f32>,
}

@fragment
fn fragment(in: VertexOutput) -> LegacyOut {
    let value = shade(in);
    return LegacyOut(value, value);
}
} @else {
@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    return shade(in);
}
}
