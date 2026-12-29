// A part of a shared model that moves by itself (`kjk_game::moving_parts`).
// Everything else is placed as Bevy places an unskinned mesh.
//
// The part's place now and in the frame before are written once a frame, in
// four slots of the sway list: the three axes, then the place. Both are in
// the mesh's own space, from where the part rests.
//
// A tree's arm (`LIMBS`, `kjk_game::limb_sway`) has its turn and the place it
// turns about in the first two slots. Each corner takes a share of the turn.
// `crown_move.wesl` moves what grows on the arm in the same way.

import bevy_pbr::render::mesh_functions;
import bevy_pbr::render::view_transformations::position_world_to_clip;
@if(PREPASS_PIPELINE) import bevy_pbr::prepass::io::{Vertex, decompress_vertex};
@if(!PREPASS_PIPELINE) import bevy_pbr::render::forward_io::{Vertex, decompress_vertex};
import kjk::sway::{SwayVertex, last_slot};
@if(LIMBS) import kjk::sway::{small_turn, turned};

@group(constants::MATERIAL_BIND_GROUP) @binding(19) var<storage, read> sway: array<SwayVertex>;

// Bevy's own `VertexOutput` of each pass, with an invariant position, for the
// reason that `cloth_wind.wesl` gives.
@if(PREPASS_PIPELINE)
struct Placed {
    @builtin(position) @invariant position: vec4<f32>,
    @if(VERTEX_UVS_A) @location(0) uv: vec2<f32>,
    @if(VERTEX_UVS_B) @location(1) uv_b: vec2<f32>,
    @if(NORMAL_PREPASS_OR_DEFERRED_PREPASS) @location(2) world_normal: vec3<f32>,
    @if(NORMAL_PREPASS_OR_DEFERRED_PREPASS && VERTEX_TANGENTS) @location(3) world_tangent: vec4<f32>,
    @location(4) world_position: vec4<f32>,
    @if(MOTION_VECTOR_PREPASS) @location(5) previous_world_position: vec4<f32>,
    @if(UNCLIPPED_DEPTH_ORTHO_EMULATION) @location(6) unclipped_depth: f32,
    @if(VERTEX_OUTPUT_INSTANCE_INDEX) @location(7) @interpolate(flat) instance_index: u32,
    @if(VERTEX_COLORS) @location(8) color: vec4<f32>,
    @if(VISIBILITY_RANGE_DITHER) @location(9) @interpolate(flat) visibility_range_dither: i32,
}
@if(!PREPASS_PIPELINE)
struct Placed {
    @builtin(position) @invariant position: vec4<f32>,
    @location(0) world_position: vec4<f32>,
    @location(1) world_normal: vec3<f32>,
    @if(VERTEX_UVS_A) @location(2) uv: vec2<f32>,
    @if(VERTEX_UVS_B) @location(3) uv_b: vec2<f32>,
    @if(VERTEX_TANGENTS) @location(4) world_tangent: vec4<f32>,
    @if(VERTEX_COLORS) @location(5) color: vec4<f32>,
    @if(VERTEX_OUTPUT_INSTANCE_INDEX) @location(6) @interpolate(flat) instance_index: u32,
    @if(VISIBILITY_RANGE_DITHER) @location(7) @interpolate(flat) visibility_range_dither: i32,
    // For a built material, whose close-ups lie along the world's axes
    // (`odyssey_built.wesl`'s `MovedPlace`): where the corner rests, and
    // where the part's turn takes the world's X and Y.
    @if(MOVING_BUILT) @location(8) rest: vec3<f32>,
    @if(MOVING_BUILT) @location(9) @interpolate(flat) turned_x: vec3<f32>,
    @if(MOVING_BUILT) @location(10) @interpolate(flat) turned_y: vec3<f32>,
}

struct Pose {
    now: mat4x3<f32>,
    was: mat4x3<f32>,
}

fn three(at: array<f32, 3>) -> vec3<f32> {
    return vec3<f32>(at[0], at[1], at[2]);
}

@if(LIMBS)
fn about(axis: vec3<f32>, pivot: vec3<f32>) -> mat4x3<f32> {
    let q = small_turn(axis);
    return mat4x3<f32>(
        turned(q, vec3<f32>(1.0, 0.0, 0.0)),
        turned(q, vec3<f32>(0.0, 1.0, 0.0)),
        turned(q, vec3<f32>(0.0, 0.0, 1.0)),
        pivot - turned(q, pivot),
    );
}

@if(LIMBS)
fn pose_of(corner: u32) -> Pose {
    let last = last_slot(arrayLength(&sway));
    let first = constants::MOVING_FIRST + (corner >> 16u) * 4u;
    let turn = sway[min(first, last)];
    let pivot = three(sway[min(first + 1u, last)].now);
    let share = f32(corner & 0xffffu) / 65535.0;
    return Pose(about(three(turn.now) * share, pivot), about(three(turn.was) * share, pivot));
}

@if(!LIMBS)
fn pose_of(part: u32) -> Pose {
    let last = last_slot(arrayLength(&sway));
    let first = constants::MOVING_FIRST + part * 4u;
    let x = sway[min(first, last)];
    let y = sway[min(first + 1u, last)];
    let z = sway[min(first + 2u, last)];
    let at = sway[min(first + 3u, last)];
    return Pose(
        mat4x3<f32>(three(x.now), three(y.now), three(z.now), three(at.now)),
        mat4x3<f32>(three(x.was), three(y.was), three(z.was), three(at.was)),
    );
}

@vertex
fn vertex(raw: Vertex, @location(constants::MOVING_PART) part: u32) -> Placed {
    var out: Placed;
    let vertex = decompress_vertex(raw, raw.instance_index);
    let pose = pose_of(part);
    let turn = mat3x3<f32>(pose.now[0], pose.now[1], pose.now[2]);
    let world_from_local = mesh_functions::get_world_from_local(raw.instance_index);
    out.world_position = mesh_functions::mesh_position_local_to_world(
        world_from_local,
        vec4<f32>(pose.now * vec4<f32>(vertex.position, 1.0), 1.0),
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
@if(!PREPASS_PIPELINE || NORMAL_PREPASS_OR_DEFERRED_PREPASS) {
@if(VERTEX_NORMALS) {
    out.world_normal = mesh_functions::mesh_normal_local_to_world(turn * vertex.normal, raw.instance_index);
}
@if(VERTEX_TANGENTS) {
    out.world_tangent = mesh_functions::mesh_tangent_local_to_world(
        world_from_local,
        vec4<f32>(turn * vertex.tangent.xyz, vertex.tangent.w),
        raw.instance_index,
    );
}
}
@if(PREPASS_PIPELINE && MOTION_VECTOR_PREPASS) {
    out.previous_world_position = mesh_functions::mesh_position_local_to_world(
        mesh_functions::get_previous_world_from_local(raw.instance_index),
        vec4<f32>(pose.was * vec4<f32>(vertex.position, 1.0), 1.0),
    );
}
@if(!PREPASS_PIPELINE && MOVING_BUILT) {
    let to_world = mat3x3<f32>(
        normalize(world_from_local[0].xyz),
        normalize(world_from_local[1].xyz),
        normalize(world_from_local[2].xyz),
    );
    let over = to_world * turn * transpose(to_world);
    out.rest = (world_from_local * vec4<f32>(vertex.position, 1.0)).xyz;
    out.turned_x = over[0];
    out.turned_y = over[1];
}
@if(VERTEX_OUTPUT_INSTANCE_INDEX) {
    out.instance_index = raw.instance_index;
}
@if(VISIBILITY_RANGE_DITHER) {
    out.visibility_range_dither = mesh_functions::get_visibility_range_dither_level(
        raw.instance_index,
        world_from_local[3],
    );
}
    return out;
}
