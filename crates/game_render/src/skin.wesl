// Living skin (`skin_slopes`). Bevy turns a vertex's normal with the mix of
// its bones, which is wrong where the mix changes from one vertex to the next:
// the skin of a cheek that is pushed up bulges, but its normals stay as they
// were. Here the two directions across the normal are moved as the bones move
// the skin along them, and the new normal stands on both.
//
// With s(i) the share of the bone i and M(i) its matrix, a vertex at p goes to
// the sum of s(i) * M(i) * p. Along a direction t it changes by the sum of
// s(i) * M(i) * t, and by the slope of s(i) along t times M(i) * p.

import bevy_pbr::render::mesh_functions;
import bevy_pbr::render::skinning;
import bevy_pbr::render::view_transformations::position_world_to_clip;
@if(PREPASS_PIPELINE) import bevy_pbr::prepass::io::{Vertex, VertexOutput};
@if(!PREPASS_PIPELINE) import bevy_pbr::render::forward_io::{Vertex, VertexOutput};

// The slopes, as `skin_slopes::attributes` places them.
struct Slopes {
    @location(9) joints: vec4<u32>,
    @location(10) own_1: vec4<f32>,
    @location(11) own_2: vec4<f32>,
    @location(12) more_1: vec4<f32>,
    @location(13) more_2: vec4<f32>,
}

@if(VERTEX_NORMALS)
fn bent_normal(vertex: Vertex, slopes: Slopes, world_from_local: mat4x4<f32>) -> vec3<f32> {
    let plain = skinning::skin_normals(world_from_local, vertex.normal);
    // `skin_slopes::across` has the same sum.
    let n = normalize(vertex.normal);
    let side = select(-1.0, 1.0, n.z >= 0.0);
    let a = -1.0 / (side + n.z);
    let b = n.x * n.y * a;
    let first = vec3<f32>(1.0 + side * n.x * n.x * a, side * b, -side * n.x);
    let second = vec3<f32>(b, side + n.y * n.y * a, -n.y);
    let at = vec4<f32>(vertex.position, 1.0);
    let own = vertex.joint_indices;
    let who = vertex.instance_index;
    let along_1 = (world_from_local * vec4<f32>(first, 0.0)).xyz
        + (skinning::skin_model(own, slopes.own_1, who) * at).xyz
        + (skinning::skin_model(slopes.joints, slopes.more_1, who) * at).xyz;
    let along_2 = (world_from_local * vec4<f32>(second, 0.0)).xyz
        + (skinning::skin_model(own, slopes.own_2, who) * at).xyz
        + (skinning::skin_model(slopes.joints, slopes.more_2, who) * at).xyz;
    let bent = cross(along_1, along_2) / max(length(along_1) * length(along_2), 1e-6);
    // Skin that is pushed together to nothing has no normal of its own.
    return normalize(bent + 0.03 * plain);
}

@vertex
fn vertex(vertex: Vertex, slopes: Slopes) -> VertexOutput {
    var out: VertexOutput;
    let world_from_local = skinning::skin_model(
        vertex.joint_indices,
        vertex.joint_weights,
        vertex.instance_index,
    );
    out.world_position = mesh_functions::mesh_position_local_to_world(
        world_from_local,
        vec4<f32>(vertex.position, 1.0),
    );
    out.position = position_world_to_clip(out.world_position.xyz);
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
    out.world_normal = bent_normal(vertex, slopes, world_from_local);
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
    out.previous_world_position = mesh_functions::mesh_position_local_to_world(
        previous_from_local,
        vec4<f32>(vertex.position, 1.0),
    );
}
} @else {
@if(VERTEX_NORMALS) {
    out.world_normal = bent_normal(vertex, slopes, world_from_local);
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
