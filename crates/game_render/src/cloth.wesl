// A skinned mesh some of whose vertices are cloth (`loose_parts::drape`). A vertex
// with a slot reads its place in the world now and in the frame before from
// the sway list, and its normal from the slot after it. A vertex with
// `NO_SLOT` is skinned as Bevy's own shaders skin it, so the cloth meets the
// rest of the mesh where the pinned vertices are.

import bevy_pbr::render::mesh_functions;
import bevy_pbr::render::skinning;
import bevy_pbr::render::view_transformations::position_world_to_clip;
@if(PREPASS_PIPELINE) import bevy_pbr::prepass::io::{Vertex, VertexOutput};
@if(!PREPASS_PIPELINE) import bevy_pbr::render::forward_io::{Vertex, VertexOutput};
import kjk::sway::{SwayVertex, last_slot, NO_SLOT};

@group(constants::MATERIAL_BIND_GROUP) @binding(19) var<storage, read> sway: array<SwayVertex>;

fn place(at: array<f32, 3>) -> vec4<f32> {
    return vec4<f32>(at[0], at[1], at[2], 1.0);
}

fn way(at: array<f32, 3>) -> vec3<f32> {
    return vec3<f32>(at[0], at[1], at[2]);
}

@vertex
fn vertex(
    vertex: Vertex,
    @location(constants::CLOTH_SLOT) slot: u32,
) -> VertexOutput {
    var out: VertexOutput;
    let draped = slot != NO_SLOT;
    let last = last_slot(arrayLength(&sway));
    let cloth = sway[min(slot, last)];
    let folded = sway[min(slot + 1u, last)];
    let world_from_local = skinning::skin_model(
        vertex.joint_indices,
        vertex.joint_weights,
        vertex.instance_index,
    );
    var world = mesh_functions::mesh_position_local_to_world(
        world_from_local,
        vec4<f32>(vertex.position, 1.0),
    );
    if draped {
        world = place(cloth.now);
    }
    out.world_position = world;
    out.position = position_world_to_clip(world.xyz);
@if(VERTEX_UVS_A) {
    out.uv = vertex.uv;
}
@if(VERTEX_UVS_B) {
    out.uv_b = vertex.uv_b;
}
@if(VERTEX_COLORS) {
    out.color = vertex.color;
}
@if(PREPASS_PIPELINE) {
@if(NORMAL_PREPASS_OR_DEFERRED_PREPASS) {
@if(VERTEX_NORMALS) {
    out.world_normal = skinning::skin_normals(world_from_local, vertex.normal);
    if draped {
        out.world_normal = way(folded.now);
    }
}
}
@if(MOTION_VECTOR_PREPASS) {
@if(HAS_PREVIOUS_SKIN) {
    let previous_from_local = skinning::skin_prev_model(
        vertex.joint_indices,
        vertex.joint_weights,
        vertex.instance_index,
    );
} @else {
    let previous_from_local = mesh_functions::get_previous_world_from_local(vertex.instance_index);
}
    var previous = mesh_functions::mesh_position_local_to_world(
        previous_from_local,
        vec4<f32>(vertex.position, 1.0),
    );
    if draped {
        previous = place(cloth.was);
    }
    out.previous_world_position = previous;
}
} @else {
@if(VERTEX_NORMALS) {
    out.world_normal = skinning::skin_normals(world_from_local, vertex.normal);
    if draped {
        out.world_normal = way(folded.now);
    }
}
@if(VERTEX_TANGENTS) {
    out.world_tangent = mesh_functions::mesh_tangent_local_to_world(
        world_from_local,
        vertex.tangent,
        vertex.instance_index,
    );
}
}
@if(VERTEX_OUTPUT_INSTANCE_INDEX) {
    out.instance_index = vertex.instance_index;
}
@if(VISIBILITY_RANGE_DITHER) {
    out.visibility_range_dither = mesh_functions::get_visibility_range_dither_level(
        vertex.instance_index,
        mesh_functions::get_world_from_local(vertex.instance_index)[3],
    );
}
    return out;
}
