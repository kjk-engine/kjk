// Built surfaces (`kjk_game::surface_built`): repeating close-up layers over a
// mesh's own texture. From the bottom to the top they are the ordinary
// surface (paint), stains, what shows where it is worn (steel), rust, and
// dust. The large picture and its maps are the material's own texture, `_n`
// and `_rm`. The wear map is the building's own, on the light picture's
// texture coordinates.

import bevy_pbr::render::mesh_view_bindings::{view};
import kjk::tone::{decode_22, encode_22};
import kjk::odyssey_bindings::{
    HAS_NORMAL_MAP, HAS_PBR_RM, LUMA, base_sampler, bump_normal_texture, params, pbr_rm_texture
};
import kjk::odyssey_helpers::{safe_normalize};
import kjk::odyssey_material_maps::{PbrProps};

@if(BUILT_SURFACE) {
const LAYERS: u32 = 5u;

struct BuiltClose {
    // x: repeats to a metre, y: colour, z: own colour, w: relief.
    look: vec4<f32>,
    // x: roughness, y: 1 to shift the repeats, z: mean roughness, w: how
    // metallic it is.
    more: vec4<f32>,
    // xyz: mean colour, w: edge.
    mean: vec4<f32>,
    // x: its place among the colours plus 1, 0 for none, y: its place among
    // the pbr pictures.
    place: vec4<u32>,
}

struct BuiltParams {
    // x: unused, y and z: the fade's distances, w: reflect.
    info: vec4<f32>,
    // xyz: the bounced light, w: the projections' sharpness.
    bounce: vec4<f32>,
    // xyz: the suns' light that comes through, linear.
    through: vec4<f32>,
    close: array<BuiltClose, LAYERS>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(90) var<storage, read> built: BuiltParams;
@group(constants::MATERIAL_BIND_GROUP) @binding(91) var built_colours: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(92) var built_pbrs: texture_2d_array<f32>;
// Red: rust, green: dust, blue: stains, alpha: worn edges. One texel of 0
// for a mesh without one.
@group(constants::MATERIAL_BIND_GROUP) @binding(93) var built_wear: texture_2d<f32>;

const BUILT_PAINT: u32 = 0u;
const BUILT_STEEL: u32 = 1u;
const BUILT_RUST: u32 = 2u;
const BUILT_DUST: u32 = 3u;
const BUILT_STAIN: u32 = 4u;

struct BuiltLayer {
    colour: vec3<f32>,
    height: f32,
    // The close-up's tilt off the face, in world space.
    tilt: vec3<f32>,
    rough: f32,
    occlusion: f32,
}

struct BuiltTexel {
    colour: vec4<f32>,
    pbr: vec4<f32>,
}

// What `built_surface` found, which `built_normal` and `built_pbr` read.
var<private> built_tilt: vec3<f32>;
var<private> built_rough: f32;
var<private> built_metalness: f32;
var<private> built_occlusion: f32;
// How much of a sun's light on the other side comes through here, linear.
var<private> built_through: vec3<f32>;

// A part that moves (`moving_part.wesl`): where the point rests, and where
// the part's turn takes the world's X and Y.
@if(MOVING_BUILT)
struct MovedPlace {
    @location(8) rest: vec3<f32>,
    @location(9) @interpolate(flat) turned_x: vec3<f32>,
    @location(10) @interpolate(flat) turned_y: vec3<f32>,
}
@if(MOVING_BUILT) var<private> built_place: MovedPlace;

@if(MOVING_BUILT)
fn built_turn() -> mat3x3<f32> {
    return mat3x3<f32>(built_place.turned_x, built_place.turned_y, cross(built_place.turned_x, built_place.turned_y));
}

fn built_hash(p: vec2<f32>) -> vec2<f32> {
    var q = fract(vec3<f32>(p.xyx) * vec3<f32>(0.1031, 0.1030, 0.0973));
    q = q + dot(q, q.yzx + 33.33);
    return fract((q.xx + q.yz) * q.zy);
}

fn built_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = mix(built_hash(i).x, built_hash(i + vec2<f32>(1.0, 0.0)).x, u.x);
    let b = mix(built_hash(i + vec2<f32>(0.0, 1.0)).x, built_hash(i + vec2<f32>(1.0, 1.0)).x, u.x);
    return mix(a, b, u.y);
}

// One projection of a close-up. With `vary`, patches of it are shifted by
// amounts of their own, and neighbouring patches meet by their heights.
fn built_texel(uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>, place: vec2<i32>, vary: bool) -> BuiltTexel {
    if !vary {
        return BuiltTexel(
            textureSampleGrad(built_colours, base_sampler, uv, place.x, dx, dy),
            textureSampleGrad(built_pbrs, base_sampler, uv, place.y, dx, dy),
        );
    }
    let patch_at = built_noise(uv * 0.63) * 7.0;
    let first = floor(patch_at);
    let a = uv + built_hash(vec2<f32>(first, 17.0));
    let b = uv + built_hash(vec2<f32>(first + 1.0, 17.0));
    let ca = textureSampleGrad(built_colours, base_sampler, a, place.x, dx, dy);
    let cb = textureSampleGrad(built_colours, base_sampler, b, place.x, dx, dy);
    let t = smoothstep(0.25, 0.75, fract(patch_at) + 0.4 * (cb.a - ca.a));
    let pa = textureSampleGrad(built_pbrs, base_sampler, a, place.y, dx, dy);
    let pb = textureSampleGrad(built_pbrs, base_sampler, b, place.y, dx, dy);
    return BuiltTexel(mix(ca, cb, t), mix(pa, pb, t));
}

// A close-up at `world`, projected along the world's axes by `weights`, and
// faded to its own mean by `near`, 1 close by and 0 past the fade.
fn built_layer(kind: u32, world: vec3<f32>, wdx: vec3<f32>, wdy: vec3<f32>, weights: vec3<f32>, near: f32) -> BuiltLayer {
    let close = built.close[kind];
    let mean = BuiltLayer(close.mean.rgb, 0.5, vec3<f32>(0.0), close.more.z, 1.0);
    if close.place.x == 0u || near <= 0.0 {
        return mean;
    }
    let place = vec2<i32>(close.place.xy) - vec2<i32>(1, 0);
    let vary = close.more.y > 0.5;
    let p = world * close.look.x;
    let dx = wdx * close.look.x;
    let dy = wdy * close.look.x;
    var sum = BuiltLayer(vec3<f32>(0.0), 0.0, vec3<f32>(0.0), 0.0, 0.0);
    for (var axis = 0u; axis < 3u; axis++) {
        let w = weights[axis];
        if w <= 0.0 {
            continue;
        }
        // The picture's right and its up, in the world.
        var right = vec3<f32>(1.0, 0.0, 0.0);
        var up = vec3<f32>(0.0, 1.0, 0.0);
        if axis == 0u {
            right = vec3<f32>(0.0, 0.0, 1.0);
        } else if axis == 1u {
            up = vec3<f32>(0.0, 0.0, -1.0);
        }
        let t = built_texel(
            vec2<f32>(dot(p, right), -dot(p, up)),
            vec2<f32>(dot(dx, right), -dot(dx, up)),
            vec2<f32>(dot(dy, right), -dot(dy, up)),
            place,
            vary,
        );
        let xy = t.pbr.xy * 2.0 - 1.0;
        let z = sqrt(max(1.0 - dot(xy, xy), 0.09));
        sum.colour += w * decode_22(t.colour.rgb);
        sum.height += w * t.colour.a;
        sum.tilt += w * (right * xy.x + up * xy.y) / z;
        sum.rough += w * t.pbr.b;
        sum.occlusion += w * t.pbr.a;
    }
    return BuiltLayer(
        mix(mean.colour, sum.colour, near),
        mix(0.5, sum.height, near),
        sum.tilt * near,
        mix(mean.rough, sum.rough, near),
        mix(1.0, sum.occlusion, near),
    );
}

// A soft mask of the layer `kind`, broken up close by into crisp shapes along
// the paint's height.
fn built_edge(kind: u32, mask: f32, height: f32, near: f32) -> f32 {
    let crisp = smoothstep(0.42, 0.58, mask + (0.5 - height) * 0.7);
    return mix(mask, crisp, built.close[kind].mean.w * near);
}

// The surface's colour at `world`, gamma encoded as `large`, the large
// picture's own colour at `uv`. `uv_light` is where the light picture and the
// wear map are read.
fn built_surface(world: vec3<f32>, uv: vec2<f32>, uv_light: vec2<f32>, face: vec3<f32>, large: vec3<f32>) -> vec3<f32> {
    let sharp = exp2(view.mip_bias);
    let wdx = dpdx(world) * sharp;
    let wdy = dpdy(world) * sharp;
    var rm = vec4<f32>(0.82, 0.0, 1.0, 1.0);
    if (params.flags & HAS_PBR_RM) != 0u {
        rm = textureSampleBias(pbr_rm_texture, base_sampler, uv, view.mip_bias);
    }
    var rust_mask = 0.0;
    if (params.flags & HAS_NORMAL_MAP) != 0u {
        rust_mask = 1.0 - textureSampleBias(bump_normal_texture, base_sampler, uv, view.mip_bias).a;
    }
    // On a skin that the suns shine through, that alpha says how thin it is.
    let skin_thin = 1.0 - rust_mask;
    if built.through.w > 0.5 {
        rust_mask = 0.0;
    }
    // Wear of a layer that the material does not have does not show.
    let has_steel = built.close[BUILT_STEEL].place.x != 0u;
    let has_rust = built.close[BUILT_RUST].place.x != 0u;
    let has_dust = built.close[BUILT_DUST].place.x != 0u;
    let has_stain = built.close[BUILT_STAIN].place.x != 0u;
    let wear = textureSampleBias(built_wear, base_sampler, uv_light, view.mip_bias)
        * vec4<f32>(select(0.0, 1.0, has_rust), select(0.0, 1.0, has_dust), select(0.0, 1.0, has_stain), select(0.0, 1.0, has_steel));
    let near = 1.0 - smoothstep(built.info.y, built.info.z, length(view.world_position - world));
    var weights = pow(abs(face), vec3<f32>(built.bounce.w));
    weights = weights / max(dot(weights, vec3<f32>(1.0)), 1e-6);
    weights = max(weights - vec3<f32>(0.04), vec3<f32>(0.0));
    weights = weights / max(dot(weights, vec3<f32>(1.0)), 1e-6);

    let paint = built_layer(BUILT_PAINT, world, wdx, wdy, weights, near);
    let steel_share = built_edge(BUILT_STEEL, max(rm.g, wear.a), paint.height, near);
    let rust_share = built_edge(BUILT_RUST, max(rust_mask, wear.r), paint.height, near);
    var dust_share = 0.0;
    if wear.g > 0.0 {
        dust_share = built_edge(BUILT_DUST, wear.g, paint.height, near);
    }
    var stain_share = 0.0;
    if wear.b > 0.0 {
        stain_share = built_edge(BUILT_STAIN, wear.b, paint.height, near);
    }
    // Dust lies over rust, rust over steel, and steel cuts through the stain.
    let under = 1.0 - dust_share;
    let skin = (1.0 - steel_share) * (1.0 - rust_share) * under;
    var shares = array<f32, LAYERS>(
        skin * (1.0 - stain_share),
        steel_share * (1.0 - rust_share) * under,
        rust_share * under,
        dust_share,
        skin * stain_share,
    );
    built_metalness = shares[BUILT_PAINT] * built.close[BUILT_PAINT].more.w
        + shares[BUILT_DUST] * built.close[BUILT_DUST].more.w
        + shares[BUILT_STEEL] * select(1.0, built.close[BUILT_STEEL].more.w, has_steel)
        + shares[BUILT_RUST] * built.close[BUILT_RUST].more.w
        + shares[BUILT_STAIN] * built.close[BUILT_STAIN].more.w;
    // Without a close-up of its own, steel or rust takes the paint's.
    if !has_steel {
        shares[BUILT_PAINT] += shares[BUILT_STEEL];
        shares[BUILT_STEEL] = 0.0;
    }
    if !has_rust {
        shares[BUILT_PAINT] += shares[BUILT_RUST];
        shares[BUILT_RUST] = 0.0;
    }

    let large_lin = decode_22(large);
    // The grain of the skin shows in the light that comes through it.
    let grain = dot(paint.colour, LUMA) / max(dot(built.close[BUILT_PAINT].mean.rgb, LUMA), 0.004);
    let grained = mix(1.0, clamp(grain, 0.25, 1.8), select(0.0, 0.85, built.close[BUILT_PAINT].place.x != 0u));
    // A thicker skin lets less through, and what comes through is redder.
    // The stains of the wear map say how thick each single skin is.
    let thin = skin_thin * (1.0 - 0.96 * clamp(textureSampleBias(built_wear, base_sampler, uv_light, view.mip_bias).b, 0.0, 1.0));
    built_through = pow(built.through.rgb, vec3<f32>(mix(2.4, 0.95, thin))) * (thin * grained);
    var colour = vec3<f32>(0.0);
    built_tilt = vec3<f32>(0.0);
    built_rough = rm.r;
    built_occlusion = 0.0;
    for (var kind = 0u; kind < LAYERS; kind++) {
        let share = shares[kind];
        if share <= 0.004 {
            colour += share * large_lin;
            built_occlusion += share;
            continue;
        }
        var layer = paint;
        if kind != BUILT_PAINT {
            layer = built_layer(kind, world, wdx, wdy, weights, near);
        }
        let close = built.close[kind];
        if close.place.x == 0u {
            colour += share * large_lin;
            built_occlusion += share;
            continue;
        }
        let ratio = clamp(layer.colour / max(close.mean.rgb, vec3<f32>(0.004)), vec3<f32>(0.0), vec3<f32>(4.0));
        let detailed = large_lin * max(mix(vec3<f32>(1.0), ratio, close.look.y), vec3<f32>(0.0));
        colour += share * mix(detailed, layer.colour, close.look.z);
        built_tilt += share * close.look.w * layer.tilt;
        built_rough += share * close.more.x * (layer.rough - close.more.z);
        built_occlusion += share * mix(1.0, layer.occlusion, min(close.look.w, 1.0));
    }
    built_rough = clamp(built_rough, 0.05, 1.0);
    return encode_22(min(colour, vec3<f32>(1.0)));
}

// `built_surface` for a point of a part that moves. The close-ups are read
// where the point rests, and their relief turns with the part.
@if(MOVING_BUILT)
fn built_surface_moved(uv: vec2<f32>, uv_light: vec2<f32>, face: vec3<f32>, large: vec3<f32>) -> vec3<f32> {
    let turn = built_turn();
    let colour = built_surface(built_place.rest, uv, uv_light, transpose(turn) * face, large);
    built_tilt = turn * built_tilt;
    return colour;
}

// `normal`, the large picture's shading normal, with the close-up's tilt.
fn built_normal(normal: vec3<f32>) -> vec3<f32> {
    let flat_tilt = built_tilt - normal * dot(built_tilt, normal);
    return safe_normalize(normal + flat_tilt, normal);
}

// `pbr` with what `built_surface` found. Bumps smaller than a pixel widen the
// highlight, so that far scratches do not sparkle.
fn built_pbr(pbr: PbrProps, base_rgb: vec3<f32>, normal: vec3<f32>) -> PbrProps {
    var out = pbr;
    let bend = length(fwidth(normal));
    let wide = min(0.35 * bend * bend, 0.12);
    out.roughness = clamp(sqrt(built_rough * built_rough + wide), 0.05, 1.0);
    out.metalness = built_metalness;
    out.f0 = mix(vec3<f32>(0.04), decode_22(base_rgb), built_metalness);
    out.cavity = clamp(pbr.cavity * built_occlusion, 0.1, 1.0);
    return out;
}

// The light the ground bounces onto a face without baked light, linear, as
// the rock takes it (`ground_bounce` in `odyssey.wesl`). Metal mirrors it
// instead (`built_mirror`).
fn built_bounce(normal: vec3<f32>, metalness: f32) -> vec3<f32> {
    return built.bounce.rgb * (clamp(0.74 - 0.26 * normal.y, 0.48, 1.0) * (1.0 - metalness));
}

// What bare metal mirrors of the sky and the ground, linear. `light` is the
// light the face takes and `open` how open it lies, both linear. `sky` is
// the fog's colour, linear, or black without fog: the sky has it at the
// horizon and is darker overhead. `unbaked` faces mirror the ground's
// bounced light.
fn built_mirror(normal: vec3<f32>, eye: vec3<f32>, pbr: PbrProps, light: vec3<f32>, open: f32, sky: vec3<f32>, unbaked: bool) -> vec3<f32> {
    let strength = built.info.w * pbr.metalness;
    if strength <= 0.001 {
        return vec3<f32>(0.0);
    }
    let level = dot(light, LUMA);
    let has_bounce = unbaked && dot(built.bounce.rgb, vec3<f32>(1.0)) > 0.0;
    let seen = select(clamp(level * 1.15 + 0.015, 0.015, 1.15), 1.0, has_bounce);
    let below = select(vec3<f32>(level), built.bounce.rgb, has_bounce);
    let above = select(vec3<f32>(level), sky * seen, dot(sky, LUMA) > 0.001);
    let way = reflect(-eye, normal).y;
    let rough = pbr.roughness * pbr.roughness;
    let spread = 0.06 + 0.9 * rough;
    // The ground under a face lies in its shade, so it darkens straight below.
    let ground = below * mix(1.0, 0.35, smoothstep(0.1, 0.9 + rough, -way));
    let high = above * mix(1.0, 0.22, smoothstep(0.0, 0.7 + rough, way));
    let around = mix(ground, high, smoothstep(-spread, spread, way));
    let facing = pow(1.0 - clamp(dot(normal, eye), 0.0, 1.0), 5.0);
    let mirror = pbr.f0 + (max(vec3<f32>(1.0 - pbr.roughness), pbr.f0) - pbr.f0) * facing;
    return around * mirror * (strength * pbr.cavity * open * open);
}
}
