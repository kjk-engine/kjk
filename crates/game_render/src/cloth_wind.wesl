// Cloth of a room that moves in the area's wind (`kjk_game::cloth_wind`).
// Everything else is placed as Bevy places an unskinned mesh.
//
// A vertex moves along its own `reach`, by a share from 0 (at rest) to 1 (a
// full gust). The share is never below 0, because the cloth must not sink
// under its place at rest, where the hull is and where the rays see it.
// Free edges flap in gusts, and large sheets carry a slow swell.

import bevy_pbr::render::mesh_functions;
import bevy_pbr::render::mesh_view_bindings::view;
import bevy_pbr::render::view_transformations::position_world_to_clip;
@if(PREPASS_PIPELINE) import bevy_pbr::prepass::io::{Vertex, decompress_vertex};
@if(!PREPASS_PIPELINE) import bevy_pbr::render::forward_io::{Vertex, decompress_vertex};
import kjk::gusts::{GUST_SPEED, gust_at, hash, noise, strong_profile};
import kjk::sway::{SwayVertex, last_slot};

@group(constants::MATERIAL_BIND_GROUP) @binding(19) var<storage, read> sway: array<SwayVertex>;

// Bevy's own `VertexOutput` of each pass, with an invariant position. The
// main pass draws only where its depth is at least the prepass's. Without
// `@invariant` the two pipelines rounded the moving position differently,
// and the clear colour showed through the cloth in patches.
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
}

// `cloth_wind::MOST_WAIT_S`.
const MOST_WAIT_S: f32 = 300.0;
// From the first distance to the second the movement fades out. At the
// second it is about a pixel.
const FADE_NEAR_M: f32 = 110.0;
const FADE_FAR_M: f32 = 160.0;

// One beat of a free edge: it lifts, shakes, and falls back within it.
const BEAT_S: f32 = 2.7;
// The share of the beats that pass with hardly any movement.
const STILL_BEATS: f32 = 0.16;
// How fast the edge shakes while it is up, in turns a second.
const SHAKE_HZ: f32 = 2.3;
// A swell's length and its speed over a sheet.
const SWELL_M: f32 = 7.0;
const SWELL_SPEED: f32 = 1.9;

// How far up a free edge is, from 0 to 1, `time` seconds into its own time.
fn flap(time: f32, gust: f32, calm: f32) -> f32 {
    let beat = floor(time / BEAT_S);
    let u = time / BEAT_S - beat;
    let chance = hash(i32(beat) + 7919);
    let force = smoothstep(STILL_BEATS, STILL_BEATS + 0.30, chance);
    // It goes up fast, hangs for a moment, and its weight takes it down.
    let up = smoothstep(0.0, 0.17, u);
    let down = 1.0 - smoothstep(0.30, 0.72, u);
    // It lands, and bounces once, a little.
    let bounce = 0.14 * smoothstep(0.70, 0.80, u) * (1.0 - smoothstep(0.80, 0.98, u));
    let shake = 0.5 + 0.5 * cos(6.2831853 * (time * SHAKE_HZ + chance * 5.0));
    let body = up * down;
    let lift = (body * (1.0 - 0.30 * shake) + bounce) * force * mix(calm, 1.0, gust);
    // Between the gusts a loose edge is never quite still. It breathes by a
    // few centimetres, and a gust takes over from that.
    let breath = 0.03 + 0.09 * (0.5 + 0.5 * sin(time * 1.7 + 2.0 * sin(time * 0.61)));
    return clamp(lift + breath * (1.0 - lift), 0.0, 1.0);
}

struct Moved {
    // The share of the vertex's reach.
    share: f32,
    // What the passing swell adds to the normal for each metre of reach.
    slope: vec3<f32>,
}

// `strong` is the strong gust over the sand: the seconds since its front
// passed the world's origin, its force, and how long it lasts. An area without
// one has a force of 0.
fn moved(at: vec3<f32>, seconds: f32, wait: f32, swell_part: f32, wind: vec3<f32>, gusts: vec2<f32>, strong: vec3<f32>) -> Moved {
    let way = wind / max(length(wind), 0.001);
    let along = dot(at, way);
    let over = dot(at, vec3<f32>(-way.z, 0.0, way.x));
    let gust = gust_at(along, over, seconds, gusts.x);
    var edge = flap(seconds - wait + MOST_WAIT_S, gust, gusts.y);
    // The strong gust holds every edge up and shakes it.
    let blast = strong.y * strong_profile(strong.x - along / GUST_SPEED, max(strong.z, 6.0));
    let shiver = 0.5 + 0.5 * sin((seconds - wait) * 13.0 + 1.7 * sin((seconds - wait) * 4.1));
    edge = mix(edge, 0.66 + 0.34 * shiver, blast);
    let wave = noise((along - seconds * SWELL_SPEED) / SWELL_M + 0.45 * sin(over * 0.31) + 100.0);
    // Squared, so that most of a sheet lies still between two swells.
    let swell = mix(wave.x * wave.x * mix(0.35, 1.0, gust), 0.45 + 0.55 * wave.x, blast);
    var out: Moved;
    // In whole steps of a tenth of a millimetre or less, so that what is left
    // of the rounding does not reach the position.
    out.share = round(mix(edge, swell, swell_part) * 8192.0) / 8192.0;
    out.slope = way * (swell_part * 2.0 * wave.x * wave.y * mix(0.35, 1.0, gust) / SWELL_M);
    return out;
}

@vertex
fn vertex(
    raw: Vertex,
    @location(constants::CLOTH_WIND_REACH) reach: vec4<f32>,
    @location(constants::CLOTH_WIND_TILT) tilt: vec4<f32>,
) -> Placed {
    var out: Placed;
    let vertex = decompress_vertex(raw, raw.instance_index);
    let clock = sway[min(constants::CLOTH_WIND_CLOCK, last_slot(arrayLength(&sway)))];
    let world_from_local = mesh_functions::get_world_from_local(raw.instance_index);
    let rest = mesh_functions::mesh_position_local_to_world(
        world_from_local,
        vec4<f32>(vertex.position, 1.0),
    );
    let force = clock.now[2]
        * (1.0 - smoothstep(FADE_NEAR_M, FADE_FAR_M, distance(rest.xyz, view.world_position)));
    let moves = force > 0.0 && dot(reach.xyz, reach.xyz) > 0.0;
    let wind = vec3<f32>(clock.was[0], clock.was[1], clock.was[2]);
    let more = sway[min(constants::CLOTH_WIND_CLOCK + 1u, last_slot(arrayLength(&sway)))];
    let gusts = vec2<f32>(more.now[0], more.now[1]);
    let strong = vec3<f32>(more.now[2], more.was[0], more.was[1]);
    let wait = (reach.w * 0.5 + 0.5) * MOST_WAIT_S;
    let far = (world_from_local * vec4<f32>(reach.xyz, 0.0)).xyz;
    var world = rest;
    var now: Moved;
    if moves {
        now = moved(rest.xyz, clock.now[0], wait, tilt.w, wind, gusts, strong);
        world = vec4<f32>(rest.xyz + far * (now.share * force), 1.0);
    }
    out.position = position_world_to_clip(world.xyz);
    out.world_position = world;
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
    var normal = mesh_functions::mesh_normal_local_to_world(vertex.normal, raw.instance_index);
    if moves {
        let turned = (world_from_local * vec4<f32>(tilt.xyz, 0.0)).xyz * now.share;
        let swept = now.slope * dot(far, normal);
        normal = normalize(normal + (turned - swept) * force);
    }
    out.world_normal = normal;
}
}
@if(PREPASS_PIPELINE && MOTION_VECTOR_PREPASS) {
    var before = mesh_functions::mesh_position_local_to_world(
        mesh_functions::get_previous_world_from_local(raw.instance_index),
        vec4<f32>(vertex.position, 1.0),
    );
    if moves {
        let was = moved(rest.xyz, clock.now[1], wait, tilt.w, wind, gusts,
            strong - vec3<f32>(clock.now[0] - clock.now[1], 0.0, 0.0));
        before = vec4<f32>(before.xyz + far * (was.share * force), 1.0);
    }
    out.previous_world_position = before;
}
@if(!PREPASS_PIPELINE && VERTEX_TANGENTS) {
    out.world_tangent = mesh_functions::mesh_tangent_local_to_world(
        world_from_local,
        vertex.tangent,
        raw.instance_index,
    );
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
