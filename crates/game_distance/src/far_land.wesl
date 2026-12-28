// The land beyond an area (`lib.rs`), and the landmarks on it. It has no
// texture of its own. The suns and the soft light come from the sky, and the
// haze is the one that the area's own surfaces take
// (`kjk::lighting::fog_share`), in the colour of the calculated sky.

//
// Hot air bends only this land. Its vertices waver (`shimmer`), so nothing
// near the eye can move or smear. The prepass moves them in the same way and
// writes how far each one went, which TAA and the upscalers need.

import bevy_pbr::render::mesh_functions;
import bevy_pbr::render::mesh_view_bindings::view;
import bevy_pbr::render::view_transformations::position_world_to_clip;
@if(PREPASS_PIPELINE) import bevy_pbr::prepass::io::{Vertex, VertexOutput, decompress_vertex};
@if(PREPASS_PIPELINE && MOTION_VECTOR_PREPASS) import bevy_pbr::prepass::bindings::previous_view_uniforms;
@if(PREPASS_PIPELINE) import bevy_render::globals::Globals;
@if(!PREPASS_PIPELINE) import bevy_pbr::render::forward_io::{Vertex, VertexOutput, decompress_vertex};
@if(!PREPASS_PIPELINE) import bevy_pbr::render::mesh_view_bindings::globals;
@if(!PREPASS_PIPELINE) import kjk::lighting::fog_share;
@if(!PREPASS_PIPELINE) import kjk::sky_air::view_uv;
@if(!PREPASS_PIPELINE) import kjk::tone::{decode_22, encode_22};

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
    // x 1 when there is a calculated sky, y 1 when its clouds shade the land.
    more: vec4<f32>,
    // xy the length of the small and the large ripples, z how steep they are,
    // w the wind's turn from east (game space).
    sand: vec4<f32>,
    // x how much the haze on the horizon covers, y where it begins, z where
    // it is complete, w its height (`distance_file::Horizon`).
    horizon: vec4<f32>,
    // x the height of the plain, yz the metres over which the haze goes from
    // the area's colour to the sky's, w how strong the wind's streaks are.
    plain: vec4<f32>,
    // rgb the plain's own colour (linear), w how much of the haze rock takes.
    ground: vec4<f32>,
    // How the haze drifts and the hot air wavers (`distance_file::Drift`,
    // `Shimmer`). x how uneven the haze is, y how fast its veils go in metres
    // a second, z how far things waver in pixels of a screen 1080 high, w how
    // fast.
    air: vec4<f32>,
    // x how bright the strip under far things gets, y how fast the veils
    // change.
    more_air: vec4<f32>,
    // rgb the beds of rock from the lowest up (stored levels), w the height
    // of each one's upper end over the plain.
    beds: array<vec4<f32>, 6>,
    // What grows on the land (`distance_file::Cover`). x 1 when something
    // does, y how clearly the gusts show, z how wide the drifts are, w how
    // fast the wind goes in metres a second.
    cover: vec4<f32>,
    // rgb the light that comes through the grass (linear), w how much.
    glow: vec4<f32>,
    // rgb the water's own colour (linear).
    water: vec4<f32>,
    // The mist over the rivers (`distance_file::Mist`). x how much it covers,
    // y how far it reaches from the water, zw where it comes in.
    mist: vec4<f32>,
    // The patches of shade that go over the land. x how much of the first sun
    // they take, y how wide they are, z how fast they go.
    dapple: vec4<f32>,
    // The air between the rows of hills (`distance_file::Air`). x how much it
    // covers at most, y where it begins, z the metres to half of that.
    rows: vec4<f32>,
    // rgb what the clouds add to the sky's colour in the haze, as a factor.
    clouded: vec4<f32>,
    // Where the land's pictures have a place (`Polar` in `lib.rs`).
    polar: Polar,
}

struct Polar {
    // xy the middle (game space), z the number of rings, w of columns.
    middle: vec4<f32>,
    // x the radius where a band of rings starts, y its first ring, z the
    // logarithm of how much wider each ring is than the last.
    bands: array<vec4<f32>, 4>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> land: Land;
@if(PREPASS_PIPELINE) @group(0) @binding(1) var<uniform> globals: Globals;

// Two smooth fields of random numbers from 0 to 1.
fn noises(p: vec3<f32>) -> vec2<f32> {
    let cell = floor(p);
    let f = p - cell;
    let t = f * f * (3.0 - 2.0 * f);
    let i = vec3<i32>(cell);
    let low = mix(
        mix(corner(i), corner(i + vec3<i32>(1, 0, 0)), t.x),
        mix(corner(i + vec3<i32>(0, 1, 0)), corner(i + vec3<i32>(1, 1, 0)), t.x),
        t.y,
    );
    let high = mix(
        mix(corner(i + vec3<i32>(0, 0, 1)), corner(i + vec3<i32>(1, 0, 1)), t.x),
        mix(corner(i + vec3<i32>(0, 1, 1)), corner(i + vec3<i32>(1, 1, 1)), t.x),
        t.y,
    );
    return mix(low, high, t.z);
}

fn corner(i: vec3<i32>) -> vec2<f32> {
    var h = (bitcast<u32>(i.x) * 0x9e3779b1u) ^ (bitcast<u32>(i.y) * 0x85ebca77u) ^ (bitcast<u32>(i.z) * 0xc2b2ae3du);
    h = (h ^ (h >> 15u)) * 0x2c1b3c6du;
    h = (h ^ (h >> 12u)) * 0x297a2d39u;
    h = h ^ (h >> 15u);
    return vec2<f32>(f32(h & 0xffffu), f32(h >> 16u)) / 65535.0;
}

// One pixel of a screen 1080 high through the game's camera, in radians.
const PIXEL: f32 = 0.00118;

// Where the hot air shows the place `at` from `eye`. It moves most low on the
// horizon, and not at all close by or high up.
fn shimmer(at: vec3<f32>, eye: vec3<f32>, time: f32) -> vec3<f32> {
    let from_eye = at - eye;
    let away = length(from_eye.xz);
    let high = from_eye.y / max(away, 1.0);
    let much = land.air.z * smoothstep(1500.0, 2700.0, away) * (1.0 - smoothstep(-0.002, 0.030, high));
    if much <= 0.0 {
        return at;
    }
    let way = at.xz / max(length(at.xz), 1.0);
    let rises = time * land.air.w;
    // Broad slow waves and small quick ones, which rise at speeds of their own.
    let broad = noises(vec3<f32>(way * 34.0, high * 90.0 - 1.3 * rises)) - 0.5;
    let small = noises(vec3<f32>(way * 85.0 + 31.0, high * 230.0 - 2.9 * rises)) - 0.5;
    // Most of the noise lies within 0.25 of its middle.
    let moved = clamp(2.6 * broad + 1.7 * small, vec2<f32>(-1.0), vec2<f32>(1.0)) * much * away * PIXEL;
    let aside = vec3<f32>(-from_eye.z, 0.0, from_eye.x) / max(away, 1.0);
    return at + aside * moved.x + vec3<f32>(0.0, 0.75 * moved.y, 0.0);
}

@vertex
fn vertex(packed: Vertex) -> VertexOutput {
    let vertex = decompress_vertex(packed, packed.instance_index);
    var out: VertexOutput;
    let world_from_local = mesh_functions::get_world_from_local(packed.instance_index);
    let at = mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(vertex.position, 1.0));
    let seen = shimmer(at.xyz, view.world_position, globals.time);
    out.position = position_world_to_clip(seen);
@if(PREPASS_PIPELINE)
    out.world_position = vec4<f32>(seen, 1.0);
@if(!PREPASS_PIPELINE)
    out.world_position = at;
@if(!PREPASS_PIPELINE || NORMAL_PREPASS_OR_DEFERRED_PREPASS)
    out.world_normal = mesh_functions::mesh_normal_local_to_world(vertex.normal, packed.instance_index);
@if(VERTEX_UVS_A)
    out.uv = vertex.uv;
@if(VERTEX_UVS_B)
    out.uv_b = vertex.uv_b;
@if(VERTEX_COLORS)
    out.color = vertex.color;
@if(PREPASS_PIPELINE && MOTION_VECTOR_PREPASS) {
    let last_view = previous_view_uniforms.view_from_world;
    let turn = mat3x3<f32>(last_view[0].xyz, last_view[1].xyz, last_view[2].xyz);
    let last_eye = -(transpose(turn) * last_view[3].xyz);
    out.previous_world_position = vec4<f32>(shimmer(at.xyz, last_eye, globals.time - globals.delta_time), 1.0);
}
@if(VERTEX_OUTPUT_INSTANCE_INDEX)
    out.instance_index = packed.instance_index;
    return out;
}

@if(!PREPASS_PIPELINE) {
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var sky_tex: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var sky_sampler: sampler;
// The land has its colours and its slopes in these two, and what is built its
// colours and how the light falls on it (`distance_file::Built`).
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var picture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(4) var picture_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(5) var light_picture: texture_2d<f32>;
// What the clouds let through of each sun (`kjk_game::cloud_shade`).
@group(constants::MATERIAL_BIND_GROUP) @binding(6) var clouds: texture_2d<f32>;

// The land's heights (game space's z), for what its water mirrors.
@group(constants::MATERIAL_BIND_GROUP) @binding(7) var heights: texture_2d<f32>;

// How wide that map is, in metres (`cloud_shade::LAND_M`).
const CLOUD_LAND_M: f32 = 4096.0;

// What the clouds let through of the sun toward `way` at `at`. The map is
// mirrored beyond its ends, so that no edge shows.
fn under_clouds(at: vec3<f32>, way: vec3<f32>) -> vec2<f32> {
    let uv = (at.xz - way.xz * (at.y / max(way.y, 0.05))) / CLOUD_LAND_M + 0.5;
    let folded = 1.0 - abs(1.0 - (uv - 2.0 * floor(uv * 0.5)));
    return textureSampleLevel(clouds, picture_sampler, clamp(folded, vec2<f32>(0.003), vec2<f32>(0.997)), 0.0).xy;
}

// A pattern `across` metres wide, from -0.5 to 0.5. It fades before a pixel is
// as large as it is.
fn grain(at: vec2<f32>, across: f32, pixel: f32) -> f32 {
    return (noise(at / across) - 0.5) * smoothstep(0.75, 0.25, pixel / across);
}

// How a soft bumpy field `across` metres wide leans (Bevy space: x and z).
fn bumps(at: vec2<f32>, across: f32, pixel: f32) -> vec2<f32> {
    let shown = smoothstep(0.75, 0.25, pixel / across);
    if shown <= 0.0 {
        return vec2<f32>(0.0);
    }
    let q = at / across;
    let here = noise(q);
    return vec2<f32>(noise(q + vec2<f32>(0.2, 0.0)) - here, noise(q + vec2<f32>(0.0, 0.2)) - here) * 5.0 * shown;
}

// The metres that the grass and the bushes stand over the ground: x the height,
// y how much of it is a bush. `moist` is how many bushes there are.
const TALLEST_M: f32 = 2.6;
fn stands(at: vec2<f32>, moist: f32, pixel: f32) -> vec2<f32> {
    let tufts = 0.5 + grain(at, 1.7, pixel);
    let clumps = 0.5 + grain(at.yx + 23.0, 6.3, pixel);
    let groups = 0.5 + grain(at + 51.0, 41.0, pixel);
    let bush = smoothstep(0.50, 0.86, 0.45 * (0.5 + grain(at + 90.0, 4.6, pixel)) + 0.55 * groups + 0.22 * (moist - 0.5));
    return vec2<f32>(1.25 * (0.30 + 0.70 * tufts) * (0.35 + 0.85 * clumps) + 1.1 * bush, bush);
}

// Where a view along `toward` meets the plants that stand on the ground at
// `at`: xy the place, z how far up the plant it is from 0 to 1, w how much of
// it is a bush. Seen along the ground, the plants in front hide the feet of
// those behind, which a flat pattern cannot show.
fn meets(at: vec3<f32>, toward: vec3<f32>, normal: vec3<f32>, moist: f32, pixel: f32, spread: f32) -> vec4<f32> {
    const STEPS: u32 = 8u;
    let falls = max(dot(-toward, normal), 0.045);
    let back = toward.xz * (TALLEST_M / falls);
    var last = vec4<f32>(at.xz, 0.0, 0.0);
    for (var n = 0u; n < STEPS; n++) {
        let left = 1.0 - (f32(n) + spread) / f32(STEPS);
        let place = at.xz - back * left;
        let plant = stands(place, moist, pixel);
        let high = TALLEST_M * left;
        if plant.x > high {
            return vec4<f32>(place, high / plant.x, plant.y);
        }
        last = vec4<f32>(place, 0.0, plant.y);
    }
    return last;
}

// How strong the wind is at a place now, from 0 to 1. Gusts are patches with a
// long front, which go with the wind and change on the way.
fn gust(run: f32, across: f32) -> f32 {
    let gone = globals.time * land.cover.w * 1.3;
    let broad = noises(vec3<f32>((run - gone) / 210.0, across / 340.0, globals.time * 0.020)).x;
    let fronts = noises(vec3<f32>((run - 1.25 * gone) / 46.0, across / 150.0, globals.time * 0.035)).x;
    return smoothstep(0.30, 0.72, 0.5 * broad + 0.5 * fronts);
}

// The sky over the horizon with its clouds, from the colour of the calculated
// sky there (stored levels). A bright sky beside the sun gains less.
fn clouded_sky(sky: vec3<f32>) -> vec3<f32> {
    return sky * mix(land.clouded.rgb, vec3<f32>(1.0), smoothstep(0.42, 0.85, sky.r) * 0.7);
}

// The light of the sky from the way `way` (linear).
fn sky_from(way: vec3<f32>) -> vec3<f32> {
    if land.more.x > 0.5 {
        let up = normalize(vec3<f32>(way.x, max(way.y, 0.012), way.z));
        let clear = textureSampleLevel(sky_tex, sky_sampler, view_uv(up), 0.0).rgb;
        // Its clouds make it brighter, as in the haze.
        let more = pow(dot(land.clouded.rgb, vec3<f32>(0.4, 0.4, 0.2)), 2.2);
        return clear * mix(more, 1.0, smoothstep(0.15, 0.70, clear.r) * 0.7);
    }
    return decode_22(land.fog_color.rgb);
}

// What a ray from the water at `at` toward `way` finds of the land: its colour
// (linear), and 1 when there is land.
fn mirrored_land(at: vec3<f32>, way: vec3<f32>) -> vec4<f32> {
    var gone = 14.0;
    for (var n = 0u; n < 11u; n++) {
        let there = at + way * gone;
        let uv = on_land(there);
        let over = textureSampleLevel(heights, picture_sampler, uv, 0.0).x - there.y;
        if over > 0.0 {
            let own = decode_22(textureSampleLevel(picture, picture_sampler, uv, 0.0).rgb);
            let lies = textureSampleLevel(light_picture, picture_sampler, uv, 0.0);
            let lit = own * (land.soft.rgb * 0.8 + land.sun1.rgb * lies.w * max(0.35 + 0.65 * dot(vec3<f32>(lies.x, 0.8, -lies.y), land.way1.xyz), 0.0));
            // Far land in the mirror lies in the same haze.
            let hazy = fog_share(land.fog_range, land.fog_color.w, gone);
            return vec4<f32>(mix(lit, sky_from(vec3<f32>(way.x, 0.02, way.z)), hazy), smoothstep(0.0, 2.0 + 0.02 * gone, over));
        }
        gone *= 1.55;
    }
    return vec4<f32>(0.0);
}

// The sparks of the sun on far water, from 0 to 1. Seen at a flat angle, waves
// join into short bright lines across the view. The lines keep about the same
// size on the screen, in steps of two that run into each other.
fn glitter(at: vec3<f32>, toward: vec3<f32>, level: vec2<f32>) -> f32 {
    let across = dot(at.xz, vec2<f32>(-level.y, level.x));
    let along = dot(at.xz, level);
    let wide = max(length(at - view.world_position) * 0.0011, 0.05);
    let deep = wide / clamp(-toward.y, 0.02, 1.0);
    let steps = log2(max(wide, 0.05));
    let first = floor(steps);
    var light = 0.0;
    for (var n = 0; n < 2; n++) {
        let size = exp2(first + f32(n));
        let stretch = max(exp2(floor(log2(deep / wide) + 0.5)), 1.0);
        let q = vec2<f32>(across / (size * 2.3), along / (size * stretch * 1.15));
        let turns = globals.time * 0.9;
        let one = noises(vec3<f32>(q, turns + f32(n) * 7.0)).x;
        let two = noises(vec3<f32>(q * vec2<f32>(0.23, 0.31) + 5.0, turns * 0.35)).y;
        let share = select(steps - first, 1.0 - (steps - first), n == 0);
        light += share * smoothstep(0.56, 0.92, one * 0.62 + two * 0.46);
    }
    return light;
}

// Water seen along `toward`. `off` is below 0 by the metres to its edge.
fn water_light(at: vec3<f32>, toward: vec3<f32>, off: f32, pixel: f32, sun: vec3<f32>, bank: vec3<f32>) -> vec3<f32> {
    let time = globals.time;
    // Ripples lean the mirror. Far away only their mean stays, which draws
    // out what is mirrored.
    let near = smoothstep(0.8, 0.15, pixel);
    let one = noises(vec3<f32>(at.x / 1.1, at.z / 1.7, time * 0.7)) - 0.5;
    let two = noises(vec3<f32>(at.x / 7.1 + 9.0, at.z / 7.1, time * 0.27)) - 0.5;
    let leans = (one * 0.022 + two * 0.012) * near;
    // Broad smooth and rough lanes, as wind and current draw them.
    let lanes = 0.6 * noises(vec3<f32>(at.x / 74.0, at.z / 30.0, time * 0.03)).x + 0.4 * noises(vec3<f32>(at.x / 23.0, at.z / 11.0, time * 0.05)).x;
    let rough = smoothstep(0.38, 0.66, lanes);
    let normal = normalize(vec3<f32>(leans.x, 1.0, leans.y));
    var back = reflect(toward, normal);
    back.y = max(abs(back.y), 0.004);
    let facing = max(dot(-toward, normal), 0.0);
    let mirror = (0.02 + 0.98 * pow(1.0 - facing, 5.0)) * mix(1.0, 0.80, rough);
    // Rough water mirrors a part of the sky that stands higher.
    let sky = sky_from(normalize(vec3<f32>(back.x, back.y + mix(0.07, 0.24, rough), back.z)));
    let found = mirrored_land(at, normalize(vec3<f32>(back.x, back.y + mix(0.035, 0.13, rough), back.z)));
    let sun_level = normalize(vec2<f32>(land.way1.x, land.way1.z) + 1e-5);
    let level = normalize(vec2<f32>(toward.x, toward.z));
    let beside = 1.0 - max(dot(level, sun_level), 0.0);
    // Toward the sun, waves hide a part of the bright sky, so that the sun's
    // path stands out on darker water.
    let open_sky = sky * mix(0.50, 0.80, smoothstep(0.15, 1.0, beside)) * mix(0.86, 1.12, rough);
    var mirrored = mix(open_sky, found.rgb * 0.75, found.a * mix(0.90, 0.60, rough));
    // The sun's path: a narrow broken band, and a faint shine beside it.
    let glints = mix(0.55, 0.45 + 0.4 * smoothstep(0.30, 0.95, one.x + 0.5), near) * mix(0.35, 1.5, rough);
    let path = exp(-beside * 210.0) * 1.15 + exp(-beside * 22.0) * 0.20;
    mirrored += sun * path * glints * 0.5;
    mirrored += sun * vec3<f32>(1.0, 0.72, 0.36) * (glitter(at, toward, level) * (exp(-beside * 70.0) * 2.6 + exp(-beside * 11.0) * 0.38 + 0.02) + exp(-beside * 60.0) * 0.22);
    // The bed shows through the shallow water beside the bank.
    let shallow = smoothstep(-2.5, 0.0, off);
    let body = mix(land.water.rgb, bank, 0.65 * shallow) * (land.soft.rgb + sun * 0.25);
    return mix(body, mirrored, clamp(mirror * mix(1.0, 0.60, shallow), 0.0, 1.0));
}

// Where the land's pictures have the place `at` (Bevy space).
fn on_land(at: vec3<f32>) -> vec2<f32> {
    let way = vec2<f32>(at.x - land.polar.middle.x, -at.z - land.polar.middle.y);
    let radius = max(length(way), 1.0);
    var band = land.polar.bands[0];
    for (var n = 1u; n < 4u; n++) {
        if radius >= land.polar.bands[n].x {
            band = land.polar.bands[n];
        }
    }
    let ring = band.y + log(radius / band.x) / band.z;
    let turn = atan2(way.y, way.x) / 6.2831853;
    return vec2<f32>(turn + 0.5 / land.polar.middle.w, (ring + 0.5) / land.polar.middle.z);
}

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

// How far a ripple of `length` leans at `run` metres along the wind: a long
// back and a short lee side. 0 where a pixel is too large to show it.
fn lean(run: f32, length: f32, pixel: f32) -> f32 {
    let phase = fract(run / length);
    let slope = select(-3.0, 1.0, phase < 0.75) * smoothstep(0.0, 0.12, phase)
        * smoothstep(0.0, 0.12, abs(phase - 0.75)) * smoothstep(0.0, 0.12, 1.0 - phase);
    return slope * smoothstep(0.30, 0.10, pixel / length);
}

// Ribs and gullies `across` metres wide: x and y the way their side leans
// (Bevy space: x and z), z 0 in a gully and 1 on a rib. They fade into their
// average before a pixel gets as large as they are.
fn ribs(at: vec2<f32>, across: f32, pixel: f32) -> vec3<f32> {
    let shown = smoothstep(0.55, 0.22, pixel / across);
    if shown <= 0.0 {
        return vec3<f32>(0.0, 0.0, 0.5);
    }
    let q = at / across;
    let here = abs(noise(q) - 0.5) * 2.0;
    let x = abs(noise(q + vec2<f32>(0.12, 0.0)) - 0.5) * 2.0;
    let z = abs(noise(q + vec2<f32>(0.0, 0.12)) - 0.5) * 2.0;
    return vec3<f32>(vec2<f32>(x - here, z - here) / 0.12 * shown, mix(0.5, min(here * 1.6, 1.0), shown));
}

// How thick the dust is at a place, from 0 to 1. Three layers go with the wind
// at speeds of their own and change as they go, so that no pattern slides past
// as one piece.
fn veils(run: f32, across: f32, height: f32) -> f32 {
    let time = globals.time;
    let gone = land.air.y * time;
    let turns = land.more_air.y * time;
    let broad = noises(vec3<f32>((run - 0.6 * gone) / 1500.0, across / 800.0, 0.020 * turns)).x;
    let middle = noises(vec3<f32>((run - 1.3 * gone) / 560.0, across / 240.0, height / 52.0 + 0.045 * turns)).x;
    let small = noises(vec3<f32>((run - 2.2 * gone) / 210.0, (across + 0.3 * gone) / 95.0, 0.090 * turns - height / 27.0)).x;
    return smoothstep(0.26, 0.74, 0.34 * broad + 0.40 * middle + 0.26 * small);
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let at = in.world_position.xyz;
    let from_eye = at - view.world_position;
    let distance = length(from_eye);
    var normal = normalize(in.world_normal);
    var painted = in.color;
    var off_water = 1000.0;
    var sunlit = 1.0;
    if land.polar.middle.w > 0.5 {
        let uv = on_land(at);
        painted = textureSampleLevel(picture, picture_sampler, uv, 0.0);
        // The slope, the metres to the nearest water, and the share of the
        // first sun that gets past the hills.
        let lies = textureSampleLevel(light_picture, picture_sampler, uv, 0.0);
        normal = normalize(vec3<f32>(lies.x, sqrt(max(1.0 - dot(lies.xy, lies.xy), 0.0025)), -lies.y));
        off_water = lies.z;
        sunlit = lies.w;
    }
    // The size of a pixel on the ground, longer where the view grazes it.
    let grazing = max(dot(normal, -from_eye / distance), 0.25);
    let pixel = distance * 0.0012 / sqrt(grazing);
    var stone = painted.a;
    var takes = 1.0;
    // What is built has its light worked out (`distance_file::Built`): how
    // much of each sun reaches a place, how far it faces up, and how much of
    // the sky it sees.
    var built = 0.0;
    var falls = vec3<f32>(0.0);
    var open = 1.0;
@if(VERTEX_UVS_A)
    takes = in.uv.x;
@if(VERTEX_UVS_B) {
    painted = textureSample(picture, picture_sampler, in.uv_b);
    falls = textureSample(light_picture, picture_sampler, in.uv_b).rgb;
    open = painted.a;
    stone = 0.0;
    built = 1.0;
}
    // Falling water: x how far down a place is, y how far across.
    let falling = stone > 1.5;
    let fallen = painted.xy;
    if falling {
        stone = 0.0;
        painted = vec4<f32>(0.5, 0.5, 0.5, 0.0);
        let run_down = fallen.x * 9.0 - 2.4 * sqrt(max(fallen.x, 0.0)) - globals.time * 0.55;
        let threads = noise(vec2<f32>(fallen.y * 9.0, run_down)) * 0.6 + noise(vec2<f32>(fallen.y * 23.0, run_down * 2.3)) * 0.4;
        let spray = smoothstep(0.62, 1.0, fallen.x);
        painted = vec4<f32>(mix(vec3<f32>(0.62, 0.62, 0.60) * (0.62 + 0.75 * threads), vec3<f32>(0.86, 0.83, 0.78), spray), 0.0);
        normal = vec3<f32>(0.0, 1.0, 0.0);
    }
    let grass = select(land.cover.x * (1.0 - built), 0.0, falling);
    let sand = select((1.0 - stone) * (1.0 - built) * (1.0 - grass), 0.0, falling);
    // Along the wind and across it, on the ground (Bevy space: z is -north).
    let blows = vec2<f32>(cos(land.sand.w), -sin(land.sand.w));
    let run = dot(at.xz, blows);
    let across = dot(at.xz, vec2<f32>(-blows.y, blows.x));
    let bend = noise(vec2<f32>(run, across) / 61.0);
    let patchy = noise(vec2<f32>(run, across) / 143.0 + 7.0);
    let steep = land.sand.z * sand * mix(0.45, 1.0, smoothstep(0.2, 0.6, patchy)) * normal.y;
    let small = lean(run + 26.0 * bend, land.sand.x, pixel);
    let large = lean(run + 60.0 * patchy + 11.0 * bend, land.sand.y, pixel);
    let tilt = steep * (0.7 * small + large) * 0.5;
    normal = normalize(normal - vec3<f32>(blows.x, 0.0, blows.y) * tilt);
    // The wind's streaks run along it.
    let fine = (noise(vec2<f32>(run / 95.0, across / 9.0)) - 0.5) * smoothstep(9.0, 3.0, pixel);
    let wide = (noise(vec2<f32>(run / 420.0, across / 62.0)) - 0.5) * smoothstep(60.0, 20.0, pixel);
    let streaks = 1.0 + land.plain.w * sand * (1.2 * fine + 1.8 * wide);
    var own = painted.rgb;
    var shade = 1.0;
    if grass > 0.5 && stone > 0.01 {
        // Bare earth: upright folds that rain has washed out, darker under
        // the turf.
        let dot_m = distance * 0.0012;
        let wander = 5.0 * vec2<f32>(noise(vec2<f32>(at.x + at.z, at.y) / 19.0), noise(vec2<f32>(at.x - at.z, at.y + 90.0) / 23.0));
        let broad = ribs(at.xz + wander, 21.0, dot_m);
        let narrow = ribs(at.xz + wander * 0.6, 8.0, dot_m);
        // Large walls far away have folds that are as large.
        let great = ribs(at.xz + wander * 2.0, 70.0, dot_m);
        let far_off = smoothstep(900.0, 2200.0, distance);
        let lean_xz = (0.60 * broad.xy + 0.40 * narrow.xy) * stone;
        normal = normalize(normal - vec3<f32>(lean_xz.x, 0.0, lean_xz.y));
        shade = mix(1.0, (0.62 + 0.55 * broad.z) * (0.80 + 0.36 * narrow.z) * mix(1.0, 0.22 + 1.15 * great.z, far_off), stone);
        // Its folds turn one side toward the brighter part of the sky, and it
        // is dark under the turf on its top.
        let side = normalize(vec2<f32>(land.way1.z, -land.way1.x) + 1e-5);
        shade *= 1.0 + (0.75 * clamp(dot(great.xy, side), -0.8, 0.8) - 1.9 * stone * (1.0 - stone)) * far_off;
    } else if stone > 0.01 {
        let dot_m = distance * 0.0012;
        // Beds of rock, each at one height everywhere: a few broad ones, and
        // thin ones between them. Each fades before a pixel is as large.
        let high = at.y - land.plain.x + 7.0 * (noise(at.xz / 310.0) - 0.5);
        let top = max(land.beds[5].w, 1.0);
        let level = select(high, fract(high / top) * top, high > top);
        let edge = 1.0 + dot_m;
        var bed = land.beds[0].rgb;
        for (var n = 1u; n < 6u; n++) {
            bed = mix(bed, land.beds[n].rgb, smoothstep(-edge, edge, level - land.beds[n - 1u].w));
        }
        // Above the cap the beds begin again.
        bed = mix(land.beds[5].rgb, bed, select(1.0, smoothstep(0.0, 2.0 * edge, level), high > top));
        let thin = (noise(vec2<f32>(high / 6.5, 3.0)) - 0.5) * smoothstep(0.8, 0.35, dot_m / 6.5);
        let thinner = (noise(vec2<f32>(high / 3.1, 9.0)) - 0.5) * smoothstep(0.8, 0.35, dot_m / 3.1);
        // Gullies wander on their way down.
        let wander = 11.0 * vec2<f32>(noise(vec2<f32>(at.x + at.z, at.y) / 37.0), noise(vec2<f32>(at.x - at.z, at.y + 90.0) / 41.0));
        let broad = ribs(at.xz + wander, 46.0, dot_m);
        let narrow = ribs(at.xz + wander * 0.6, 19.0, dot_m);
        let steep = 1.0 - normal.y * normal.y;
        let lean_xz = (0.55 * broad.xy + 0.42 * narrow.xy) * steep * stone;
        normal = normalize(normal - vec3<f32>(lean_xz.x, -0.5 * (thin + thinner) * steep, lean_xz.y));
        shade = mix(1.0, (0.62 + 0.52 * broad.z) * (0.78 + 0.40 * narrow.z), steep * stone);
        own = mix(own, bed * (1.0 + 0.75 * thin + 0.55 * thinner), stone);
    }
    if built > 0.5 {
        // Dirt that ran down the walls, and paler and darker patches.
        let dot_m = distance * 0.0012;
        let ran = (noises(vec3<f32>(at.x / 1.7, at.y / 14.0, at.z / 1.7)).x - 0.5) * smoothstep(1.1, 0.35, dot_m);
        let patchy = noises(at / 7.0).y - 0.5;
        shade = 1.0 + (0.34 * ran + 0.30 * patchy) * (1.0 - 0.6 * normal.y);
    }
    let toward = from_eye / distance;
    // The width of a pixel on the ground. Grass keeps its detail along a slope
    // that the view grazes, and the smoothing over frames holds it still.
    let width = distance * 0.00085;
    if grass > 0.5 {
        // Small rises and dips of the ground, which a low sun shows.
        let lean = (0.075 * bumps(at.xz, 58.0, width) + 0.10 * bumps(at.xz + 7.0, 21.0, width) + 0.12 * bumps(at.zx, 7.3, width) + 0.10 * bumps(at.xz + 3.0, 2.6, width)) * (1.0 - stone);
        normal = normalize(normal - vec3<f32>(lean.x, 0.0, lean.y));
    }
    var let_through = vec2<f32>(1.0);
    var patch_lit = 0.62;
    if land.more.y > 0.5 {
        let_through = vec2<f32>(under_clouds(at, land.way1.xyz).x, under_clouds(at, land.way2.xyz).y);
    }
    if land.dapple.x > 0.0 {
        let gone = globals.time * land.cover.w * land.dapple.z;
        let q = vec2<f32>(run - gone, across) / land.dapple.y;
        let turns = globals.time * 0.012;
        let field = 0.70 * noises(vec3<f32>(q, turns)).x + 0.30 * noises(vec3<f32>(q * 2.4 + 11.0, turns * 1.7)).x;
        let out = length(vec2<f32>(at.x - land.polar.middle.x, -at.z - land.polar.middle.y));
        patch_lit = mix(0.62, smoothstep(0.40, 0.60, field), smoothstep(330.0, 800.0, out));
        let_through.x *= 1.0 - land.dapple.x * (1.0 - min(patch_lit * 1.6, 1.0));
    }
    let sun1 = land.sun1.rgb * let_through.x * sunlit;
    let sun2 = land.sun2.rgb * let_through.y;
    var albedo = decode_22(own) * streaks * shade;
    var suns = mix(max(vec2<f32>(dot(normal, land.way1.xyz), dot(normal, land.way2.xyz)), vec2<f32>(0.0)), falls.xy, built);
    var through = vec3<f32>(0.0);
    let green = grass * (1.0 - stone);
    if green > 0.0 {
        let moist = clamp((own.g - own.r) * 6.0 + 0.72, 0.10, 0.85);
        let spread = fract(52.9829189 * fract(dot(in.position.xy + 5.588238 * f32(globals.frame_count % 64u), vec2<f32>(0.06711056, 0.00583715))));
        let plant = meets(at, toward, normal, moist, width, spread);
        // Tufts, clumps and drifts. Each size fades into the next larger one.
        let tufts = 0.80 * grain(plant.xy, 0.9, width) + 0.75 * grain(plant.yx + 31.0, 2.7, width);
        let clumps = 0.55 * grain(plant.yx + 11.0, 7.9, width) + 0.50 * grain(plant.xy + 11.0, 19.0, width) + 0.45 * grain(vec2<f32>(run / 2.2, across), 47.0, width);
        // Tips catch the light, and the feet of the plants are dark.
        let tips = mix(0.55, plant.z, smoothstep(3.2, 0.8, width));
        var bright = mix(0.52, 1.34, tips) * (1.0 + 0.80 * tufts + 0.95 * clumps);
        let scrub = plant.w * 0.85;
        albedo = mix(albedo, albedo * vec3<f32>(0.50, 0.60, 0.48), scrub * green);
        // The wind lays the blades over, and their pale sides show.
        let wind = gust(run, across) - 0.35;
        bright *= 1.0 + 0.42 * land.cover.y * wind;
        // Each clump is a little greener or riper than the next.
        let hue = 1.5 * grain(plant.xy + 71.0, 11.0, width) + 1.2 * grain(plant.yx + 5.0, 3.6, width) + 0.9 * grain(at.xz, 33.0, width) + 0.7 * (tips - 0.5);
        albedo = mix(albedo, albedo * bright * (1.0 + hue * vec3<f32>(0.20, 0.0, -0.10)), green);
        // Upright blades take a low sun even where the ground lies flat.
        let upright = 0.60 * sqrt(max(1.0 - land.way1.y * land.way1.y, 0.0)) + 0.40 * dot(normal, land.way1.xyz);
        suns.x = mix(suns.x, mix(suns.x, max(upright, 0.0), 0.62), green);
        // With the sun behind them they shine, most at the tips.
        let behind = pow(max(dot(toward, land.way1.xyz), 0.0), 5.0);
        through = green * (1.0 - 0.65 * scrub) * land.glow.w * behind * mix(0.45, 1.0, tips) * land.glow.rgb
            * (1.0 + 0.8 * land.cover.y * wind + 0.9 * tufts + 0.6 * clumps);
    }
    var light = sun1 * suns.x + sun2 * suns.y;
    // The soft light of the sky from above, and the sand's own light from
    // below on a steep face.
    let up = mix(0.5 + 0.5 * normal.y, falls.z, built);
    let flat_light = sun1 * max(land.way1.y, 0.0) + sun2 * max(land.way2.y, 0.0);
    light += (land.soft.rgb * up + flat_light * land.ground.rgb * (1.0 - up)) * open;
    // The light that comes through dry blades is paler than the blades.
    let shines = mix(decode_22(own), vec3<f32>(dot(decode_22(own), vec3<f32>(0.4, 0.5, 0.1))), 0.55);
    var colour = albedo * light + shines * sun1 * through;
    if grass > 0.5 && off_water < 90.0 {
        // The bank: an uneven edge, wet and pale sand, and a belt of deep green
        // reeds behind it. Large rivers far away have broader belts.
        let broad = mix(1.0, 2.4, smoothstep(300.0, 1800.0, distance));
        let off = off_water + (4.5 * (noise(at.xz / 13.0) - 0.5) + 1.8 * (noise(at.zx / 4.1) - 0.5)) * broad;
        let soft = max(pixel * 0.4, 0.35);
        let own_light = sun1 * max(suns.x, 0.25) + land.soft.rgb * up;
        let sand_m = broad * (0.6 + 4.5 * smoothstep(0.45, 0.75, noise(at.xz / 62.0 + 4.0)));
        let bank = vec3<f32>(0.20, 0.145, 0.088) * (1.0 + 0.5 * grain(at.xz, 2.3, width));
        let reeds_m = broad * (5.0 + 16.0 * noise(at.zx / 47.0));
        let reeds = smoothstep(sand_m + reeds_m, sand_m + reeds_m * 0.45, off) * (1.0 - stone);
        let blades = 1.0 + 1.3 * grain(vec2<f32>(at.x + at.z, at.x - at.z), 2.1, width) + 0.9 * grain(at.xz, 6.7, width);
        colour = mix(colour, vec3<f32>(0.040, 0.050, 0.017) * blades * own_light * 1.5 + shines * sun1 * through * 0.8, reeds * 0.80);
        let sandy = smoothstep(sand_m + 0.8 * broad, sand_m * 0.6, off);
        let wet = mix(0.45, 1.0, smoothstep(0.3, 2.6 * broad, off));
        colour = mix(colour, bank * wet * own_light, sandy * (1.0 - 0.5 * stone));
        let in_water = smoothstep(soft, -soft, off);
        if in_water > 0.0 {
            colour = mix(colour, water_light(at, toward, min(off, 0.0), pixel, sun1, bank), in_water);
        }
    }

    // Toward the sun a slope shows little of the direct light, so a patch of
    // shade dims all of its light, and a patch of sun lifts it.
    colour *= mix(1.0, mix(0.58, 1.26, patch_lit), land.dapple.x);
    let over_plain = max(at.y - land.plain.x, 0.0);
    var dust_high = max(land.horizon.w, 1.0);
    var dust = 0.0;
    if land.air.x > 0.0 {
        let thick = veils(run, across, at.y);
        dust_high *= mix(1.0, 0.40 + 1.35 * thick, land.air.x);
        dust = 0.34 * land.air.x * thick * smoothstep(450.0, 1900.0, distance) * exp(-over_plain / 60.0);
    }
    let low = exp(-over_plain / dust_high);
    let far = smoothstep(land.horizon.y, land.horizon.z, distance);
    let on_horizon = land.horizon.x * far * low;
    let share = fog_share(land.fog_range, land.fog_color.w, distance) * mix(mix(1.0, land.ground.w, max(stone, smoothstep(12.0, 50.0, at.y - land.plain.x)) * (1.0 - grass)), 1.0, built) * takes;
    var mist = 0.0;
    if land.mist.x > 0.0 && off_water < 900.0 {
        let thick = 0.35 + 0.65 * veils(run, across, at.y);
        mist = land.mist.x * thick * exp(-max(off_water, 0.0) / land.mist.y) * smoothstep(land.mist.z, land.mist.w, distance);
    }
    // Each row of hills lies in more of the sky's colour than the one before it.
    let row_air = land.rows.x * (1.0 - exp2(-max(distance - land.rows.y, 0.0) / max(land.rows.z, 1.0))) * takes * (1.0 - 0.22 * stone * land.cover.x);
    let amount = 1.0 - (1.0 - min(share, mix(1.0, 0.96, built))) * (1.0 - on_horizon) * (1.0 - dust) * (1.0 - mist) * (1.0 - row_air);
    // The haze has the area's own colour close by, and that of the sky just
    // over the horizon far away.
    var haze = land.fog_color.rgb;
    if land.more.x > 0.5 {
        let high = clamp(from_eye.y / distance, 0.008, 0.022);
        let way = normalize(vec3<f32>(from_eye.x, high * distance, from_eye.z));
        let sky = textureSampleLevel(sky_tex, sky_sampler, view_uv(way), 0.0).rgb;
        haze = mix(haze, clouded_sky(encode_22(clamp(sky, vec3<f32>(0.0), vec3<f32>(1.0)))), smoothstep(land.plain.y, land.plain.z, distance));
    }
    // The air over sunlit land is brighter than the air in a patch of shade.
    // Far away the patches are seen edge-on, and would stand as stripes.
    haze *= mix(1.0, mix(0.87, 1.07, patch_lit), land.dapple.x * step(0.001, land.rows.x) * smoothstep(3200.0, 1200.0, distance));
    var seen = mix(encode_22(clamp(colour, vec3<f32>(0.0), vec3<f32>(1.0))), haze, amount);
    if land.more_air.x > 0.0 && land.air.z > 0.0 {
        // Now and then the hot air mirrors the sky under far things.
        let way = from_eye.xz / distance;
        let time = globals.time * land.air.w;
        let comes = smoothstep(0.50, 0.74, noises(vec3<f32>(way * 9.0, 0.085 * time)).x);
        let ragged = 0.6 + 0.8 * noises(vec3<f32>(way * 60.0, 0.6 * time)).y;
        let strip = smoothstep(3200.0, 4800.0, distance) * exp(-over_plain / 11.0);
        seen = mix(seen, min(haze * 1.10 + 0.05, vec3<f32>(1.0)), min(land.more_air.x * comes * ragged * strip, 1.0));
    }
    if land.soft.w > 0.5 {
        return vec4<f32>(decode_22(seen), 1.0);
    }
    return vec4<f32>(seen, 1.0);
}
}
