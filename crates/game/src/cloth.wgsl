// A skinned mesh some of whose vertices are cloth (`loose_parts::drape`). A vertex
// with a slot reads its place in the world now and in the frame before from
// the sway list, and its normal from the slot after it. A vertex with
// `NO_SLOT` is skinned as Bevy's own shaders skin it, so the cloth meets the
// rest of the mesh where the pinned vertices are.

#import bevy_pbr::{
    mesh_functions,
    skinning,
    view_transformations::position_world_to_clip,
}
#ifdef PREPASS_PIPELINE
#import bevy_pbr::prepass_io::{Vertex, VertexOutput}
#else
#import bevy_pbr::forward_io::{Vertex, VertexOutput}
#endif
#import kjk::sway::{SwayVertex, last_slot, NO_SLOT}

@group(#{MATERIAL_BIND_GROUP}) @binding(19) var<storage, read> sway: array<SwayVertex>;

fn place(at: array<f32, 3>) -> vec4<f32> {
    return vec4<f32>(at[0], at[1], at[2], 1.0);
}

fn way(at: array<f32, 3>) -> vec3<f32> {
    return vec3<f32>(at[0], at[1], at[2]);
}

@vertex
fn vertex(
    vertex: Vertex,
    @location(#{CLOTH_SLOT}) slot: u32,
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
#ifdef VERTEX_UVS_A
    out.uv = vertex.uv;
#endif
#ifdef VERTEX_UVS_B
    out.uv_b = vertex.uv_b;
#endif
#ifdef VERTEX_COLORS
    out.color = vertex.color;
#endif
#ifdef PREPASS_PIPELINE
#ifdef NORMAL_PREPASS_OR_DEFERRED_PREPASS
#ifdef VERTEX_NORMALS
    out.world_normal = skinning::skin_normals(world_from_local, vertex.normal);
    if draped {
        out.world_normal = way(folded.now);
    }
#endif
#endif
#ifdef MOTION_VECTOR_PREPASS
#ifdef HAS_PREVIOUS_SKIN
    let previous_from_local = skinning::skin_prev_model(
        vertex.joint_indices,
        vertex.joint_weights,
        vertex.instance_index,
    );
#else
    let previous_from_local = mesh_functions::get_previous_world_from_local(vertex.instance_index);
#endif
    var previous = mesh_functions::mesh_position_local_to_world(
        previous_from_local,
        vec4<f32>(vertex.position, 1.0),
    );
    if draped {
        previous = place(cloth.was);
    }
    out.previous_world_position = previous;
#endif
#else
#ifdef VERTEX_NORMALS
    out.world_normal = skinning::skin_normals(world_from_local, vertex.normal);
    if draped {
        out.world_normal = way(folded.now);
    }
#endif
#ifdef VERTEX_TANGENTS
    out.world_tangent = mesh_functions::mesh_tangent_local_to_world(
        world_from_local,
        vertex.tangent,
        vertex.instance_index,
    );
#endif
#endif
#ifdef VERTEX_OUTPUT_INSTANCE_INDEX
    out.instance_index = vertex.instance_index;
#endif
#ifdef VISIBILITY_RANGE_DITHER
    out.visibility_range_dither = mesh_functions::get_visibility_range_dither_level(
        vertex.instance_index,
        mesh_functions::get_world_from_local(vertex.instance_index)[3],
    );
#endif
    return out;
}
