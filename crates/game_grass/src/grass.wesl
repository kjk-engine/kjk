// The area's grass (`grass.rs`): upright quads in game space under the
// scene's root. Each cluster goes by its own point (`base`): within the
// near radius its top edge sways in the area's wind, its alpha fades from
// the near radius to nothing at the far one, and past that it is not drawn.
// The texture is alpha tested at 0.4 (EXE-NOTES `GRASS_BLEND`) and lit by
// the room's lightmap (`GRASS_LIGHT`; the area's colours are not applied,
// see `grass.rs`); then the area's fog, as `odyssey.wesl` does
// (`lighting.wesl`).
// Like the scene's material, it multiplies and outputs stored values.
//
// In the motion prepass (`PREPASS_PIPELINE`, the motion twin of
// `grass.rs`) the same quads, swayed the same way, write how far each
// pixel they cover (the alpha test's) moved since the last frame: its sway
// then, by the clock's previous reading `clock.y`, to its sway now, as the
// camera saw both. They write no depth (see `grass.rs`).
//
// Near a doorway into another cell, both leave out the points that the
// doorway hides (`odyssey_doorway.wesl`). The switch `DOORWAY` is always
// set, and `GrassParams::shape.w` says which patches do it.

import bevy_pbr::render::mesh_functions;
import bevy_pbr::render::mesh_view_bindings::view;
import bevy_pbr::render::view_transformations::position_world_to_clip;
@if(MOTION_VECTOR_PREPASS) import bevy_pbr::prepass::bindings::previous_view_uniforms;
@if(DOORWAY) import kjk::odyssey_doorway::hidden_by_doorway;
@if(!PREPASS_PIPELINE) import kjk::lighting::{flash, fog};
@if(!PREPASS_PIPELINE) import kjk::tone::decode_22;

struct GrassParams {
    ambient: vec4<f32>,
    diffuse: vec4<f32>,
    emissive: vec4<f32>,
    fog_color: vec4<f32>,
    fog_range: vec4<f32>,
    shape: vec4<f32>,
    wind: vec4<f32>,
    // The lightning's light (`weather::Flash`): xyz where, w its radius
    // (0: none); its colour.
    flash_at: vec4<f32>,
    flash_colour: vec4<f32>,
}

// `GrassParams::shape.w`: see `grass.rs`.
const FOGGED: u32 = 1u;
const LIGHTMAPPED: u32 = 2u;
const BAKED: u32 = 4u;
const LINEAR_LIGHTMAP: u32 = 8u;
const VERTEX_LIT: u32 = 16u;
const CUT: u32 = 32u;
// A baked area's room lightmaps are stored at 1 / `BAKED_GAIN` of their
// level, as in `odyssey.wesl`.
const BAKED_GAIN: f32 = 2.0;
const ALPHA_TEST: f32 = 0.4;

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> grass: GrassParams;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var art_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var art_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var lightmap_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(4) var lightmap_sampler: sampler;
// The sway's clock (`grass::CLOCK`): x its reading in seconds, y its reading
// the frame before.
@group(constants::MATERIAL_BIND_GROUP) @binding(5) var<storage, read> clock: vec4<f32>;

struct Vertex {
    @builtin(instance_index) instance_index: u32,
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) uv_b: vec2<f32>,
    @location(3) sway: f32,
    @location(4) base: vec3<f32>,
    @if(GRASS_VERTEX_LIT) @location(5) color: vec4<f32>,
}

/// Whether a doorway hides the point `position` of the grass.
fn behind_opening(position: vec3<f32>) -> bool {
@if(DOORWAY) {
    if (u32(grass.shape.w) & CUT) != 0u {
        return hidden_by_doorway(position);
    }
}
    return false;
}

@if(PREPASS_PIPELINE) {
struct Varyings {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @if(MOTION_VECTOR_PREPASS) @location(1) world_position: vec3<f32>,
    @if(MOTION_VECTOR_PREPASS) @location(2) previous_world_position: vec3<f32>,
}
} @else {
struct Varyings {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) uv_b: vec2<f32>,
    @location(2) world_position: vec3<f32>,
    @location(3) fade: f32,
    @if(GRASS_VERTEX_LIT) @location(4) color: vec3<f32>,
}
}

// The sway eases in from this share of the near radius² (12 m of 15 m).
const SWAY_EASE: f32 = 0.64;

/// How far the wind pushes a vertex (`sway` its share) of the cluster at
/// `base`, seen from `eye`, `seconds` into the sway's clock. The wind in
/// Bevy's space: game +X is Bevy's +X, game +Y its -Z; still past the near
/// radius, easing in from inside it.
fn pushed(base: vec3<f32>, eye: vec3<f32>, sway: f32, seconds: f32) -> vec2<f32> {
    let to_eye = base - eye;
    let distance2 = dot(to_eye, to_eye);
    let near2 = grass.shape.z;
    let wind = vec2<f32>(grass.wind.x, -grass.wind.y);
    let near = 1.0 - smoothstep(near2 * SWAY_EASE, near2, distance2);
    let gust = 0.6 + 0.4 * sin(seconds * 1.7 + base.x * 0.3 + base.z * 0.3 + clock.w);
    return wind * sway * grass.shape.x * gust * near;
}

/// The vertex in the world, swayed, of a cluster at `base`.
fn swayed(world_from_local: mat4x4<f32>, vertex: Vertex, base: vec3<f32>, eye: vec3<f32>, seconds: f32) -> vec3<f32> {
    var world = mesh_functions::mesh_position_local_to_world(
        world_from_local,
        vec4<f32>(vertex.position, 1.0)
    ).xyz;
    let push = pushed(base, eye, vertex.sway, seconds);
    world.x += push.x;
    world.z += push.y;
    return world;
}

/// The cluster's own point, so its four corners agree.
fn base_of(world_from_local: mat4x4<f32>, vertex: Vertex) -> vec3<f32> {
    return mesh_functions::mesh_position_local_to_world(
        world_from_local,
        vec4<f32>(vertex.base, 1.0)
    ).xyz;
}

/// The cluster's alpha at `base`: whole to the near radius, nothing at the
/// far one.
fn fade_at(base: vec3<f32>) -> f32 {
    let to_eye = base - view.world_position;
    let distance2 = dot(to_eye, to_eye);
    let far2 = grass.shape.y;
    let near2 = grass.shape.z;
    return clamp(1.0 - (distance2 - near2) / (far2 - near2), 0.0, 1.0);
}

/// Whether the cluster at `base` is past the far radius: then its four
/// corners go to one point and nothing is drawn.
fn beyond(base: vec3<f32>) -> bool {
    let to_eye = base - view.world_position;
    return dot(to_eye, to_eye) >= grass.shape.y;
}

@if(PREPASS_PIPELINE) {

@vertex
fn vertex(vertex: Vertex) -> Varyings {
    let world_from_local = mesh_functions::get_world_from_local(vertex.instance_index);
    let base = base_of(world_from_local, vertex);
    var out: Varyings;
    if beyond(base) {
        out.position = vec4<f32>(0.0, 0.0, 0.0, 1.0);
        return out;
    }
    let world = swayed(world_from_local, vertex, base, view.world_position, clock.x);
    out.position = position_world_to_clip(world);
    out.uv = vertex.uv;
@if(MOTION_VECTOR_PREPASS) {
    out.world_position = world;
    // The last frame's: its transform, its eye (the inverse of its rigid
    // view), its clock.
    let previous_from_local = mesh_functions::get_previous_world_from_local(vertex.instance_index);
    let last_view = previous_view_uniforms.view_from_world;
    let turn = mat3x3<f32>(last_view[0].xyz, last_view[1].xyz, last_view[2].xyz);
    let last_eye = -(transpose(turn) * last_view[3].xyz);
    out.previous_world_position = swayed(
        previous_from_local,
        vertex,
        base_of(previous_from_local, vertex),
        last_eye,
        clock.y,
    );
}
    return out;
}

/// Whether the main pass draws this texel at all (its alpha test).
fn covered(in: Varyings) -> bool {
    return textureSampleBias(art_texture, art_sampler, in.uv, view.mip_bias).a > ALPHA_TEST;
}

@if(MOTION_VECTOR_PREPASS) {
struct Motion {
    @location(1) motion_vector: vec2<f32>,
}

/// Where the grass is drawn, the screen motion from the last frame to this
/// one, as Bevy's prepass measures it: the unjittered clip positions'
/// difference, halved, y down.
@fragment
fn fragment(in: Varyings) -> Motion {
    if !covered(in) || behind_opening(in.world_position) {
        discard;
    }
    let now = view.unjittered_clip_from_world * vec4<f32>(in.world_position, 1.0);
    let then = previous_view_uniforms.unjittered_clip_from_world * vec4<f32>(in.previous_world_position, 1.0);
    var out: Motion;
    out.motion_vector = (now.xy / now.w - then.xy / then.w) * vec2<f32>(0.5, -0.5);
    return out;
}
} @else {
@fragment
fn fragment(in: Varyings) {
    if !covered(in) {
        discard;
    }
}
}

} @else {

@vertex
fn vertex(vertex: Vertex) -> Varyings {
    let world_from_local = mesh_functions::get_world_from_local(vertex.instance_index);
    let base = base_of(world_from_local, vertex);
    var out: Varyings;
    if beyond(base) {
        out.position = vec4<f32>(0.0, 0.0, 0.0, 1.0);
        return out;
    }
    let world = swayed(world_from_local, vertex, base, view.world_position, clock.x);
    out.position = position_world_to_clip(world);
    out.uv = vertex.uv;
    out.uv_b = vertex.uv_b;
    out.world_position = world;
    out.fade = fade_at(base);
@if(GRASS_VERTEX_LIT) {
    out.color = vertex.color.rgb;
}
    return out;
}

/// The motion twin's main pass: every corner at one point, nothing drawn
/// (it draws only in the prepass).
@vertex
fn hidden(vertex: Vertex) -> Varyings {
    var out: Varyings;
    out.position = vec4<f32>(0.0, 0.0, 0.0, 1.0);
@if(GRASS_VERTEX_LIT) {
    out.color = vec3<f32>(0.0);
}
    return out;
}

@fragment
fn fragment(in: Varyings) -> @location(0) vec4<f32> {
    // The view's mip bias, as on the scene's surfaces (`odyssey.wesl`); the
    // lightmap takes none.
    let texel = textureSampleBias(art_texture, art_sampler, in.uv, view.mip_bias);
    if texel.a <= ALPHA_TEST || behind_opening(in.world_position) {
        discard;
    }
@if(OVERDRAW_DEBUG) {
    return vec4<f32>(0.0, 1.0 / f32(constants::OVERDRAW_SCALE), 0.0, 1.0);
}
    let flags = u32(grass.shape.w);
    let has_lightmap = (flags & LIGHTMAPPED) != 0u;
    var mapped = vec3<f32>(1.0);
    if has_lightmap {
        mapped = textureSampleLevel(lightmap_texture, lightmap_sampler, in.uv_b, 0.0).rgb;
    }
    let is_linear_lightmap = has_lightmap && (flags & LINEAR_LIGHTMAP) != 0u;
    let linear_main = clock.z > 0.5;
    // A lightning flash adds its light, as on the scene's surfaces.
    var lit = vec3<f32>(0.0);
    if grass.flash_at.w > 0.0 {
        lit = flash(in.world_position, grass.flash_at, grass.flash_colour.rgb);
    }
    var colour: vec3<f32>;
@if(GRASS_VERTEX_LIT) {
    let is_vertex_lit = (flags & VERTEX_LIT) != 0u && !has_lightmap;
    let base_lm = select(max(mapped, vec3<f32>(0.0)), max(in.color, vec3<f32>(0.0)), is_vertex_lit);
    let use_linear = is_linear_lightmap || is_vertex_lit;
} @else {
    let base_lm = max(mapped, vec3<f32>(0.0));
    let use_linear = is_linear_lightmap;
}
    if use_linear {
        // `.klm` lightmaps and `VERTEX_LIT` probe colors hold true linear HDR
        // radiance with no half-gain multiplier or gamma 2.2 encoding.
        var lightmap = base_lm;
        if grass.flash_at.w > 0.0 {
            lightmap = lightmap + decode_22(lit);
        }
        let linear_colour = decode_22(texel.rgb) * lightmap;
        if linear_main {
            colour = linear_colour;
        } else {
            colour = pow(max(linear_colour, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.2));
        }
    } else {
        let gain = select(1.0, BAKED_GAIN, (flags & BAKED) != 0u);
        let lightmap = select(vec3<f32>(1.0), mapped * gain, has_lightmap);
        colour = texel.rgb * min(lightmap + lit, vec3<f32>(1.0));
        if linear_main {
            colour = decode_22(colour);
        }
    }
    if (flags & FOGGED) != 0u {
        var fog_col = grass.fog_color.rgb;
        if linear_main {
            fog_col = decode_22(fog_col);
        }
        colour = fog(colour, in.world_position, grass.fog_range, fog_col);
    }
    return vec4<f32>(colour, texel.a * in.fade);
}

}
