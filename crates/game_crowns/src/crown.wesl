// The leaves, the twigs and the thin branches of the crowns (`lib.rs`).
//
// The vertex shader takes the shape of its form from `shapes`, and its place
// in the wind from `moved` (`crown_move.wesl`). Nothing has a texture: the
// outline of a leaf is its shape, and its veins are worked out from where on
// the leaf a pixel is. The depth pass and the main pass place each corner with
// the same function, because the main pass draws only on the depth pass's
// depth.

import bevy_pbr::render::mesh_view_bindings::view;
import bevy_pbr::render::view_transformations::position_world_to_clip;
@if(PREPASS_PIPELINE && MOTION_VECTOR_PREPASS) import bevy_pbr::prepass::bindings::previous_view_uniforms;
@if(!PREPASS_PIPELINE) import kjk::tone::{decode_22, encode_22};
@if(!PREPASS_PIPELINE) import kjk::rain_map;

struct CrownParams {
    fog_color: vec4<f32>,
    fog_range: vec4<f32>,
}

// `build.rs`, `pack`.
struct Kind {
    // Where its corners, its leaves, its twigs' wood and the round wood start
    // in `shapes`.
    starts: vec4<u32>,
    stem_corners: u32,
    middle: f32,
    radius: f32,
    wide: f32,
    // rgb colours, linear. w: how much the leaves differ, their shine, their
    // roughness, how many take the other colour, how much of a leaf is stalk,
    // how far a leaf flutters, and nothing.
    upper: vec4<f32>,
    lower: vec4<f32>,
    through: vec4<f32>,
    other: vec4<f32>,
    thick_wood: vec4<f32>,
    thin_wood: vec4<f32>,
    thorn: vec4<f32>,
    leaf: vec4<f32>,
}

// `crown_move.wesl`.
struct Moved {
    a: vec4<f32>,
    b: vec4<f32>,
    c: vec4<f32>,
    d: vec4<f32>,
    e: vec4<f32>,
    f: vec4<f32>,
}

// x the clock now and y the frame before (seconds), z 1 when the main pass is
// linear. Then the scene root's place now and the frame before.
struct Clock {
    now: vec4<f32>,
    world_from_local: mat4x4<f32>,
    previous_world_from_local: mat4x4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> params: CrownParams;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var<storage, read> shapes: array<vec4<f32>>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var<storage, read> kinds: array<Kind>;
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var<storage, read> moved: array<Moved>;
@group(constants::MATERIAL_BIND_GROUP) @binding(4) var<storage, read> clock: Clock;

// `crown::shapes`.
const LEAVES: u32 = 25u;
const LEAF_CORNERS: u32 = 16u;
const STEM: u32 = 1024u;
const TUBE_SIDES: u32 = 16u;
const RINGS_MOST: u32 = 5u;
const FORMS: u32 = 7u;
// The leaves of each form, and of the form after the last.
const COUNTS: array<f32, 8> = array<f32, 8>(25.0, 25.0, 25.0, 12.0, 6.0, 3.0, 1.0, 1.0);
// Wood is drawn at least this many pixels thick.
const WOOD_PX: f32 = 0.42;

struct Attributes {
    @builtin(vertex_index) corner: u32,
    // The number in `moved`, with the form in the high 8 bits.
    @location(0) part: u32,
}

struct Varyings {
    @builtin(position) @invariant position: vec4<f32>,
    @location(0) world_position: vec3<f32>,
    @if(PREPASS_PIPELINE && MOTION_VECTOR_PREPASS) @location(1) previous_world_position: vec3<f32>,
    @if(!PREPASS_PIPELINE) @location(2) normal: vec3<f32>,
    // x across the leaf from -1 to 1 and y along it. On wood, y is how far
    // along its branch a point is, in metres, and x its radius.
    @if(!PREPASS_PIPELINE) @location(3) on: vec2<f32>,
    // x the share of the first sun, y of the second, z of the sky, w a random
    // number of the leaf.
    @if(!PREPASS_PIPELINE) @location(4) @interpolate(flat) light: vec4<f32>,
    // x the kind, y the tree, z what it is: 0 a leaf, 1 a twig, 2 a thorn, 3 a
    // branch; w how long the leaf is in thousandths of a metre.
    @if(!PREPASS_PIPELINE) @location(5) @interpolate(flat) what: vec4<u32>,
    // The way along the leaf.
    @if(!PREPASS_PIPELINE) @location(6) along: vec3<f32>,
}

fn turned(q: vec4<f32>, v: vec3<f32>) -> vec3<f32> {
    let t = 2.0 * cross(q.xyz, v);
    return v + q.w * t + cross(q.xyz, t);
}

fn small_turn(axis: vec3<f32>) -> vec4<f32> {
    return normalize(vec4<f32>(axis * 0.5, 1.0));
}

struct Corner {
    at: vec3<f32>,
    last: vec3<f32>,
    normal: vec3<f32>,
    along: vec3<f32>,
    on: vec2<f32>,
    dice: f32,
    what: u32,
    long: f32,
}

// How a leaf turns about its foot in the wind, in the twig's own space.
fn flutter(gust: f32, dice: f32, seconds: f32, far: f32) -> vec4<f32> {
    let t = seconds * (7.0 + 5.0 * dice) + dice * 61.0;
    let shake = gust * far * vec3<f32>(
        0.55 * sin(t) + 0.25 * sin(0.37 * t + 3.0),
        0.9 * sin(1.31 * t + dice * 17.0),
        0.35 * sin(0.77 * t + dice * 29.0),
    );
    return small_turn(shake);
}

// A corner of a twig in the room's space (`Moved`), now and the frame before.
fn twig_corner(corner: u32, form: u32, part: Moved, kind: Kind, model: u32) -> Corner {
    var out: Corner;
    if corner >= STEM {
        let at = kind.starts.z + (model * kind.stem_corners + corner - STEM) * 2u;
        let place = shapes[at];
        let side = shapes[at + 1u];
        out.at = part.a.xyz + turned(part.b, place.xyz * part.a.w);
        out.last = part.c.xyz + turned(part.d, place.xyz * part.a.w);
        out.normal = turned(part.b, side.xyz);
        out.along = turned(part.b, vec3<f32>(0.0, 1.0, 0.0));
        out.on = vec2<f32>(0.003, place.w);
        out.dice = part.f.z;
        out.what = select(1u, 2u, side.w > 0.5);
        return out;
    }
    let leaf = corner / LEAF_CORNERS;
    let shape = kind.starts.x + (form * LEAF_CORNERS + corner % LEAF_CORNERS) * 2u;
    let own = kind.starts.y + (model * LEAVES + leaf) * 3u;
    let place = shapes[shape];
    let normal = shapes[shape + 1u];
    let foot = shapes[own];
    let turn = shapes[own + 1u];
    let dice = shapes[own + 2u].x;
    // The leaves of this form cover as much as all of them do. While the twig
    // changes to the next form, the leaves that it does not have shrink and
    // the others take their area.
    let count = COUNTS[form];
    let next = COUNTS[form + 1u];
    var size = sqrt(COUNTS[0] / count);
    if part.f.x > 0.0 && next < count {
        let left = 1.0 - part.f.x;
        size *= select(left, sqrt((count - (count - next) * left * left) / next), f32(leaf) < next);
    }
    // A larger leaf keeps its middle.
    let c = place.xyz * size - vec3<f32>(0.0, 0.5 * (size - 1.0), 0.0);
    let far = kind.thin_wood.w;
    let now = flutter(part.f.y, dice, clock.now.x, far);
    let before = flutter(part.c.w, dice, clock.now.y, far);
    let on_twig = turned(turn, turned(now, c)) * foot.w + foot.xyz;
    let on_twig_last = turned(turn, turned(before, c)) * foot.w + foot.xyz;
    out.at = part.a.xyz + turned(part.b, on_twig * part.a.w);
    out.last = part.c.xyz + turned(part.d, on_twig_last * part.a.w);
    out.normal = turned(part.b, turned(turn, turned(now, normal.xyz)));
    out.along = turned(part.b, turned(turn, turned(now, vec3<f32>(0.0, 1.0, 0.0))));
    out.on = vec2<f32>(normal.w, place.w);
    out.dice = fract(dice + part.f.z * 5.17);
    out.what = 0u;
    out.long = foot.w * part.a.w;
    return out;
}

// A point of the curve between the two ends of a piece of wood, as
// `crown::Wood::at`, and the way there.
fn on_wood(a: vec3<f32>, b: vec3<f32>, a_way: vec3<f32>, b_way: vec3<f32>, t: f32) -> vec3<f32> {
    let t2 = t * t;
    let t3 = t2 * t;
    return a * (2.0 * t3 - 3.0 * t2 + 1.0) + a_way * (t3 - 2.0 * t2 + t)
        + b * (3.0 * t2 - 2.0 * t3) + b_way * (t3 - t2);
}

fn wood_way(a: vec3<f32>, b: vec3<f32>, a_way: vec3<f32>, b_way: vec3<f32>, t: f32) -> vec3<f32> {
    let t2 = t * t;
    return (b - a) * (6.0 * t - 6.0 * t2) + a_way * (3.0 * t2 - 4.0 * t + 1.0) + b_way * (3.0 * t2 - 2.0 * t);
}

fn wood_corner(corner: u32, form: u32, part: Moved, kind: Kind) -> Corner {
    var out: Corner;
    let tube = shapes[kind.starts.w + (form * RINGS_MOST * TUBE_SIDES) + corner];
    let t = tube.x;
    let middle = on_wood(part.a.xyz, part.b.xyz, part.c.xyz, part.d.xyz, t);
    let way = normalize(wood_way(part.a.xyz, part.b.xyz, part.c.xyz, part.d.xyz, t));
    // The same sides at the end of one piece and the start of the next.
    let across = normalize(cross(way, select(vec3<f32>(0.0, 0.0, 1.0), vec3<f32>(1.0, 0.0, 0.0), abs(way.z) > 0.9)));
    let out_way = across * tube.y + cross(way, across) * tube.z;
    let world = (clock.world_from_local * vec4<f32>(middle, 1.0)).xyz;
    let pixel = distance(world, view.world_position) * 2.0 / (view.viewport.w * view.clip_from_view[1][1]);
    let radius = mix(part.a.w, part.b.w, t);
    let drawn = max(radius, WOOD_PX * pixel);
    out.at = middle + out_way * drawn;
    out.last = on_wood(part.e.xyz, part.f.xyz, part.c.xyz, part.d.xyz, t) + out_way * drawn;
    out.normal = out_way;
    out.along = way;
    out.on = vec2<f32>(radius, part.c.w + t * distance(part.a.xyz, part.b.xyz));
    out.dice = fract(part.c.w * 3.7);
    out.what = 3u;
    return out;
}

@vertex
fn vertex(in: Attributes) -> Varyings {
    let part = moved[min(in.part & 0xffffffu, arrayLength(&moved) - 1u)];
    let form = in.part >> 24u;
    let wood = form >= FORMS;
    let packed = bitcast<u32>(part.e.w) & 0x3fffffffu;
    let number = min(packed & 0xffu, arrayLength(&kinds) - 1u);
    let kind = kinds[number];
    var c: Corner;
    if wood {
        c = wood_corner(in.corner, form - FORMS, part, kind);
    } else {
        c = twig_corner(in.corner, form, part, kind, packed >> 20u);
    }
    let world = (clock.world_from_local * vec4<f32>(c.at, 1.0)).xyz;
    var out: Varyings;
    out.position = position_world_to_clip(world);
    out.world_position = world;
@if(PREPASS_PIPELINE && MOTION_VECTOR_PREPASS) {
    out.previous_world_position = (clock.previous_world_from_local * vec4<f32>(c.last, 1.0)).xyz;
}
@if(!PREPASS_PIPELINE) {
    out.normal = (clock.world_from_local * vec4<f32>(c.normal, 0.0)).xyz;
    out.along = (clock.world_from_local * vec4<f32>(c.along, 0.0)).xyz;
    out.on = c.on;
    out.light = vec4<f32>(select(part.e.xyz, vec3<f32>(part.f.w, 1.0, part.d.w), wood), c.dice);
    out.what = vec4<u32>(number, (packed >> 8u) & 0xfffu, c.what, u32(c.long * 1000.0));
}
    return out;
}

@if(PREPASS_PIPELINE) {
@if(MOTION_VECTOR_PREPASS) {
struct Motion {
    @if(NORMAL_PREPASS) @location(0) normal: vec4<f32>,
    @location(1) motion_vector: vec2<f32>,
}

@fragment
fn fragment(in: Varyings) -> Motion {
    let now = view.unjittered_clip_from_world * vec4<f32>(in.world_position, 1.0);
    let then = previous_view_uniforms.unjittered_clip_from_world * vec4<f32>(in.previous_world_position, 1.0);
    var out: Motion;
    out.motion_vector = (now.xy / now.w - then.xy / then.w) * vec2<f32>(0.5, -0.5);
@if(NORMAL_PREPASS) {
    // Only the alpha is written. It marks the pixel as a plant's, and
    // `rt_direct.wesl` then traces the suns' rays from it.
    out.normal = vec4<f32>(0.0);
}
    return out;
}
} @else {
@fragment
fn fragment(in: Varyings) {
}
}
} @else {

// The head of `light_probes::ProbeList`.
struct ProbeHead {
    mode: u32,
    lamps_off: u32,
    sun_way: vec4<f32>,
    sun_colour: vec4<f32>,
    sun_curve: vec4<f32>,
    sun2_way: vec4<f32>,
    sun2_colour: vec4<f32>,
}
// The head of `odyssey.wesl`'s `LightList` and its lights.
struct GpuLight {
    position_radius: vec4<f32>,
    color_multiplier: vec4<f32>,
    kind: vec4<u32>,
    way: vec4<f32>,
    unseen: vec4<u32>,
    aim: vec4<f32>,
}
struct LightList {
    flash_at: vec4<f32>,
    flash_colour: vec4<f32>,
    sun_pos_valid: vec4<f32>,
    sun_color: vec4<f32>,
    count: u32,
    enhanced: u32,
    combat_count: u32,
    visual_scales: u32,
    lights: array<GpuLight, 32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(5) var<storage, read> around: array<vec4<f32>>;
@group(constants::MATERIAL_BIND_GROUP) @binding(6) var<storage, read> probes: ProbeHead;
@group(constants::MATERIAL_BIND_GROUP) @binding(7) var<storage, read> lights: LightList;
@group(constants::MATERIAL_BIND_GROUP) @binding(11) var<storage, read> rain_map_params: rain_map::RainMapParams;

@if(CROWN_TRACED) {
// The suns' reach over the view (`RtDirectGrid` in `rt_direct.wesl`).
struct TracedSuns {
    dims_flags: vec4<u32>,
    vp_bounds: vec4<f32>,
    unread: array<vec4<f32>, 2>,
    texels: array<vec4<u32>>,
}
@group(constants::MATERIAL_BIND_GROUP) @binding(14) var<storage, read> traced: TracedSuns;
}

@if(CLOUD_SHADE) {
@group(constants::MATERIAL_BIND_GROUP) @binding(15) var cloud_shade_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(16) var cloud_shade_sampler: sampler;

/// What the clouds let through of a sun at `position`
/// (`odyssey_cloud_shade.wesl`).
fn clouds_let(position: vec3<f32>, way: vec3<f32>) -> vec2<f32> {
    let uv = (position.xz - way.xz * (position.y / max(way.y, 0.05))) / 4096.0 + 0.5;
    return textureSampleLevel(cloud_shade_texture, cloud_shade_sampler, uv, 0.0).xy;
}
}

// `render_options.rs`: the ray-traced direct light is on.
const RT_DIRECT_BIT: u32 = 128u;

/// The share of each sun that the rays found at `pixel`, or 1 without rays.
fn traced_suns(pixel: vec2<f32>) -> vec2<f32> {
    var reach = vec2<f32>(1.0);
@if(CROWN_TRACED) {
    let flags = traced.dims_flags.z;
    let dims = max(traced.dims_flags.xy, vec2<u32>(1u));
    let place = (pixel - traced.vp_bounds.xy) / max(traced.vp_bounds.zw, vec2<f32>(1.0));
    let at = min(vec2<u32>(max(place, vec2<f32>(0.0)) * vec2<f32>(dims)), dims - vec2<u32>(1u));
    let tile = (at.y >> 3u) * ((dims.x + 7u) >> 3u) + (at.x >> 3u);
    let index = (tile << 6u) | ((at.y & 7u) << 3u) | (at.x & 7u);
    let texel = traced.texels[min(index, max(arrayLength(&traced.texels), 1u) - 1u)];
    let suns = vec2<f32>(f32((texel.w >> 16u) & 0xffu), f32(texel.w >> 24u)) * (1.0 / 255.0);
    reach = select(reach, suns, (lights.enhanced & RT_DIRECT_BIT) != 0u && (flags & 1u) != 0u);
}
    return reach;
}

/// The light from all sides but the suns on a surface that faces `n`, from
/// the six sides of the tree's light (`light_probes::AXES`).
fn soft_light(tree: u32, n: vec3<f32>) -> vec3<f32> {
    let first = tree * 6u;
    let square = n * n;
    let x = around[first + select(1u, 0u, n.x > 0.0)];
    let y = around[first + select(3u, 2u, n.y > 0.0)];
    let z = around[first + select(5u, 4u, n.z > 0.0)];
    let sum = x * square.x + y * square.y + z * square.z;
    // Probes of an old bake hold a stored level.
    return select(decode_22(max(sum.rgb, vec3<f32>(0.0))), sum.rgb, sum.w > 0.5);
}

fn fogged(colour: vec3<f32>, world: vec3<f32>, linear: bool) -> vec3<f32> {
    let range = rain_map::fog_range_now(rain_map_params, params.fog_range.xy);
    let fog_colour = params.fog_color.rgb
        + select(vec3<f32>(0.0), rain_map_params.fog_shift.rgb, rain_map_params.weather.w > 0.5);
    let far = length(world - view.world_position);
    let amount = (1.0 - clamp((range.y - far) / max(range.y - range.x, 1e-4), 0.0, 1.0)) * params.fog_color.w;
    if amount <= 0.0 {
        return colour;
    }
    if !linear {
        return mix(colour, fog_colour, amount);
    }
    let base = clamp(colour, vec3<f32>(0.0), vec3<f32>(1.0));
    let over = max(colour - vec3<f32>(1.0), vec3<f32>(0.0));
    return decode_22(mix(encode_22(base), fog_colour, amount)) + over * (1.0 - amount);
}

struct Sun {
    way: vec3<f32>,
    colour: vec3<f32>,
}

fn hash(p: vec2<f32>) -> f32 {
    let q = fract(p * vec2<f32>(0.1031, 0.1030));
    let r = q + dot(q, q.yx + 33.33);
    return fract((r.x + r.y) * r.x);
}

// Smooth noise from 0 to 1.
fn noise(p: vec2<f32>) -> f32 {
    let c = floor(p);
    let u = p - c;
    let s = u * u * (3.0 - 2.0 * u);
    return mix(
        mix(hash(c), hash(c + vec2<f32>(1.0, 0.0)), s.x),
        mix(hash(c + vec2<f32>(0.0, 1.0)), hash(c + vec2<f32>(1.0, 1.0)), s.x),
        s.y,
    );
}

// How deep the cracks of the bark are, in metres.
const BARK_DEEP_M: f32 = 0.0035;

// The height of the bark, from 0 in a crack to 1 on a ridge, at `at.x` metres
// round the wood and `at.y` metres along it. Long ridges that run into each
// other, with fine fibres on them.
fn bark(at: vec2<f32>) -> f32 {
    let bent = at.x + 0.012 * (noise(at * vec2<f32>(25.0, 9.0)) - 0.5);
    let ridges = noise(vec2<f32>(bent * 85.0, at.y * 9.0));
    let fibres = noise(vec2<f32>(bent * 260.0, at.y * 30.0 + 11.0));
    return 0.72 * smoothstep(0.12, 0.62, ridges) + 0.28 * fibres;
}

// A leaf's side veins: how far a pixel is from the nearest one, from 0 on it to
// 1 between two, and how fast that changes across the pixel.
fn veins(on: vec2<f32>) -> f32 {
    return abs(fract((on.y - 0.42 * abs(on.x)) * 7.0) - 0.5) * 2.0;
}

@fragment
fn fragment(in: Varyings, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
@if(OVERDRAW_DEBUG) {
    return vec4<f32>(0.0, 1.0 / f32(constants::OVERDRAW_SCALE), 0.0, 1.0);
}
    let kind = kinds[in.what.x];
    let eye_way = normalize(in.world_position - view.world_position);
    let upper = normalize(in.normal);
    let is_leaf = in.what.z == 0u;
    let dice = in.light.w;
    // The side that the camera sees.
    let seen = select(-upper, upper, dot(upper, eye_way) < 0.0);
    var normal = seen;
    var albedo: vec3<f32>;
    var through = vec3<f32>(0.0);
    var rough = 0.8;
    var shine = 0.15;
    if is_leaf {
        let sees_upper = dot(upper, eye_way) < 0.0;
        // Some twigs are of another colour, and each leaf differs a little.
        let other = step(1.0 - kind.other.w, fract(dice * 13.7));
        let vary = 1.0 + kind.upper.w * (2.0 * fract(dice * 37.1) - 1.0);
        let top = mix(kind.upper.rgb, kind.other.rgb, other);
        albedo = select(mix(kind.lower.rgb, kind.other.rgb, 0.5 * other), top, sees_upper) * vary;
        through = mix(kind.through.rgb, kind.through.rgb * vec3<f32>(1.1, 0.8, 0.6), other) * vary;
        // The midrib and the veins fade out where they are thinner than a
        // pixel.
        let detail = fwidth(in.on);
        let rib = (1.0 - smoothstep(0.05, 0.05 + 0.10, abs(in.on.x))) * saturate(1.0 - 4.0 * detail.x);
        let vein = (1.0 - smoothstep(0.05, 0.40, veins(in.on))) * saturate(1.0 - 14.0 * detail.y) * 0.55;
        let line = max(rib, vein);
        albedo = mix(albedo, albedo * 1.35 + 0.01, line * 0.6);
        through *= 1.0 - 0.45 * line;
        // The blade bulges between its veins.
        let slope = (veins(in.on) - 0.5) * saturate(1.0 - 14.0 * detail.y);
        normal = normalize(normal + normalize(in.along) * slope * 0.22);
        // The rim and the tip are a little drier.
        let dry = smoothstep(0.75, 1.0, abs(in.on.x)) * 0.35 + smoothstep(0.86, 1.0, in.on.y) * 0.35;
        albedo = mix(albedo, kind.other.rgb * 0.8, dry * fract(dice * 5.3));
        rough = kind.through.w;
        shine = kind.lower.w;
    } else if in.what.z == 2u {
        albedo = kind.thorn.rgb;
    } else {
        // Thin wood is darker than the arm that a branch grows from.
        let thick = smoothstep(0.004, 0.035, in.on.x);
        albedo = mix(kind.thin_wood.rgb, kind.thick_wood.rgb, thick);
        // Fibres that run along the wood, and broader patches.
        let way = normalize(in.along);
        let across = normalize(cross(way, select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(way.y) > 0.9)));
        let round = atan2(dot(upper, cross(way, across)), dot(upper, across)) * max(in.on.x, 0.004);
        let size = length(fwidth(in.world_position));
        let at = vec2<f32>(round, in.on.y + 7.0 * dice);
        let near = saturate(1.0 - 110.0 * size);
        let patches = noise(vec2<f32>(at.x * 30.0, at.y * 5.0 + 3.0)) - 0.5;
        albedo *= 1.0 + 0.5 * patches * saturate(1.0 - 30.0 * size);
        if near > 0.0 {
            let high = bark(at);
            // Dark in the cracks and pale on the ridges.
            albedo *= 1.0 + near * (1.35 * high - 0.80);
            let step_m = 0.002;
            let slope = vec2<f32>(bark(at + vec2<f32>(step_m, 0.0)), bark(at + vec2<f32>(0.0, step_m))) - high;
            let side = cross(way, upper);
            normal = normalize(normal - (side * slope.x + way * slope.y) * (near * BARK_DEEP_M / step_m));
        }
    }

    // The sky and the light from the ground and the walls. A leaf also lets
    // some of the light of its other side through.
    let open = in.light.z;
    var lit = albedo * soft_light(in.what.y, normal) * open;
    lit += through * soft_light(in.what.y, -normal) * (0.35 * open);

    // The suns. The rays say what else stands in the way. A leaf is in the sun
    // or in the shade of other leaves, by the share of the sun that gets
    // through the crown to its twig.
    var reach = traced_suns(in.position.xy);
@if(CLOUD_SHADE) {
    reach *= vec2<f32>(clouds_let(in.world_position, probes.sun_way.xyz).x, clouds_let(in.world_position, probes.sun2_way.xyz).y);
}
    let suns = array<Sun, 2>(
        Sun(probes.sun_way.xyz, probes.sun_colour.rgb * step(0.5, probes.sun_way.w)),
        Sun(probes.sun2_way.xyz, probes.sun2_colour.rgb * step(0.5, probes.sun2_way.w)),
    );
    for (var i = 0u; i < 2u; i++) {
        // A share of 0.3 puts three leaves of ten in the sun, and the edge of a
        // shadow may cross a leaf.
        let gets = in.light[i];
        let edge = 0.10 + 0.10 * noise(in.on * 2.0 + dice * 50.0);
        let single = smoothstep(-edge, edge, gets - fract(dice * 91.7 + 0.13 * in.on.x));
        let own = reach[i] * select(gets, mix(gets, single, 0.85), is_leaf);
        if own <= 0.0 {
            continue;
        }
        let way = suns[i].way;
        let facing = dot(normal, way);
        let toward = saturate(dot(eye_way, way));
        var sun = albedo * max(facing, 0.0);
        if is_leaf {
            // The light spreads inside a leaf, and is strongest straight
            // toward the sun.
            sun += through * (max(-facing, 0.0) * (0.75 + 0.9 * pow(toward, 6.0)) + 0.10 * pow(toward, 4.0));
        }
        let half_way = normalize(way - eye_way);
        let power = 2.0 / max(rough * rough * rough * rough, 1e-3);
        let fresnel = 0.04 + 0.96 * pow(1.0 - saturate(dot(half_way, way)), 5.0);
        let gloss = shine * fresnel * (power + 8.0) / 25.0 * pow(saturate(dot(normal, half_way)), power);
        sun += vec3<f32>(gloss * max(facing, 0.0));
        lit += suns[i].colour * sun * own;
    }

    let linear = clock.now.z > 0.5;
    var colour = select(encode_22(min(lit, vec3<f32>(1.0))), lit, linear);
    colour = fogged(colour, in.world_position, linear);
    return vec4<f32>(colour, 1.0);
}
}
