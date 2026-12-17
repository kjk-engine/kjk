// The vertices of a fall's sheet and of the water round a fall's foot under
// Enhanced lighting (`material::OdysseyMaterial::fall`, `fall_feet`). A
// sheet's layer stands out from the rock, bulges and carries lumps down with
// the flow (`odyssey_water_fall.wesl`'s `fall_bend`), and the water round a
// foot heaves (`foot_bend`). Their meshes are split finer for it
// (`spawn::Spawner::refined_for_falls`). Everything else is placed as Bevy
// places an unskinned mesh.

import bevy_pbr::render::mesh_functions;
import bevy_pbr::render::view_transformations::position_world_to_clip;
import bevy_pbr::render::forward_io::{Vertex, VertexOutput};
@if(FALL_SHEET) import kjk::odyssey_water_fall::{fall_bend};
@if(FALL_FEET) import kjk::odyssey_water_fall::{foot_bend};

@vertex
fn vertex(vertex: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let world_from_local = mesh_functions::get_world_from_local(vertex.instance_index);
    var world = mesh_functions::mesh_position_local_to_world(
        world_from_local,
        vec4<f32>(vertex.position, 1.0),
    );
@if(VERTEX_NORMALS) {
    var normal = mesh_functions::mesh_normal_local_to_world(vertex.normal, vertex.instance_index);
} @else {
    var normal = vec3<f32>(0.0, 1.0, 0.0);
}
@if(FALL_SHEET) {
@if(VERTEX_UVS_A) {
    let uv_y = vertex.uv.y;
} @else {
    let uv_y = 0.0;
}
    let bent = fall_bend(world.xyz, normal, uv_y);
    world = vec4<f32>(bent.at, 1.0);
    normal = bent.normal;
}
@if(FALL_FEET) {
    let heaved = foot_bend(world.xyz, normal);
    world = vec4<f32>(heaved.at, 1.0);
    normal = heaved.normal;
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
@if(VERTEX_NORMALS) {
    out.world_normal = normal;
}
@if(VERTEX_TANGENTS) {
    out.world_tangent = mesh_functions::mesh_tangent_local_to_world(
        world_from_local,
        vertex.tangent,
        vertex.instance_index,
    );
}
@if(VERTEX_OUTPUT_INSTANCE_INDEX) {
    out.instance_index = vertex.instance_index;
}
@if(VISIBILITY_RANGE_DITHER) {
    out.visibility_range_dither = mesh_functions::get_visibility_range_dither_level(
        vertex.instance_index,
        world_from_local[3],
    );
}
    return out;
}
