// Metal and cloth (`kjk_game::surface_metal`): repeating close-up paint,
// steel and rust over a mesh's own large painted picture. The large picture
// and its maps are the material's own texture, `_n` and `_rm`.

import bevy_pbr::render::mesh_view_bindings::{view};
import kjk::tone::{decode_22, encode_22};
import kjk::odyssey_bindings::{
    HAS_NORMAL_MAP, HAS_PBR_RM, LUMA, base_sampler, bump_normal_texture, params, pbr_rm_texture
};
import kjk::odyssey_helpers::{safe_normalize};
import kjk::odyssey_material_maps::{PbrProps};

@if(METAL_SURFACE) {
struct MetalClose {
    // x: repeats to a metre, y: colour, z: own colour, w: relief.
    look: vec4<f32>,
    // x: roughness, y: 1 to shift the repeats, z: mean roughness, w: the
    // layer plus 1, 0 for none.
    more: vec4<f32>,
    mean: vec4<f32>,
}

struct MetalParams {
    // x: edge, y and z: the fade's distances, w: reflect.
    info: vec4<f32>,
    // xyz: the bounced light, w: the projections' sharpness.
    bounce: vec4<f32>,
    close: array<MetalClose, 3>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(90) var<storage, read> metal: MetalParams;
@group(constants::MATERIAL_BIND_GROUP) @binding(91) var metal_colours: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(92) var metal_pbrs: texture_2d_array<f32>;

const METAL_PAINT: u32 = 0u;
const METAL_STEEL: u32 = 1u;
const METAL_RUST: u32 = 2u;

struct MetalLayer {
    colour: vec3<f32>,
    height: f32,
    // The close-up's tilt off the face, in world space.
    tilt: vec3<f32>,
    rough: f32,
    occlusion: f32,
}

struct MetalTexel {
    colour: vec4<f32>,
    pbr: vec4<f32>,
}

// What `metal_surface` found, which `metal_normal` and `metal_pbr` read.
var<private> metal_tilt: vec3<f32>;
var<private> metal_rough: f32;
var<private> metal_metalness: f32;
var<private> metal_occlusion: f32;

fn metal_hash(p: vec2<f32>) -> vec2<f32> {
    var q = fract(vec3<f32>(p.xyx) * vec3<f32>(0.1031, 0.1030, 0.0973));
    q = q + dot(q, q.yzx + 33.33);
    return fract((q.xx + q.yz) * q.zy);
}

fn metal_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = mix(metal_hash(i).x, metal_hash(i + vec2<f32>(1.0, 0.0)).x, u.x);
    let b = mix(metal_hash(i + vec2<f32>(0.0, 1.0)).x, metal_hash(i + vec2<f32>(1.0, 1.0)).x, u.x);
    return mix(a, b, u.y);
}

// One projection of a close-up. With `vary`, patches of it are shifted by
// amounts of their own, and neighbouring patches meet by their heights.
fn metal_texel(uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>, layer: i32, vary: bool) -> MetalTexel {
    if !vary {
        return MetalTexel(
            textureSampleGrad(metal_colours, base_sampler, uv, layer, dx, dy),
            textureSampleGrad(metal_pbrs, base_sampler, uv, layer, dx, dy),
        );
    }
    let patch_at = metal_noise(uv * 0.63) * 7.0;
    let first = floor(patch_at);
    let a = uv + metal_hash(vec2<f32>(first, 17.0));
    let b = uv + metal_hash(vec2<f32>(first + 1.0, 17.0));
    let ca = textureSampleGrad(metal_colours, base_sampler, a, layer, dx, dy);
    let cb = textureSampleGrad(metal_colours, base_sampler, b, layer, dx, dy);
    let t = smoothstep(0.25, 0.75, fract(patch_at) + 0.4 * (cb.a - ca.a));
    let pa = textureSampleGrad(metal_pbrs, base_sampler, a, layer, dx, dy);
    let pb = textureSampleGrad(metal_pbrs, base_sampler, b, layer, dx, dy);
    return MetalTexel(mix(ca, cb, t), mix(pa, pb, t));
}

// A close-up at `world`, projected along the world's axes by `weights`, and
// faded to its own mean by `near`, 1 close by and 0 past the fade.
fn metal_layer(kind: u32, world: vec3<f32>, wdx: vec3<f32>, wdy: vec3<f32>, weights: vec3<f32>, near: f32) -> MetalLayer {
    let close = metal.close[kind];
    let mean = MetalLayer(close.mean.rgb, 0.5, vec3<f32>(0.0), close.more.z, 1.0);
    if close.more.w < 0.5 || near <= 0.0 {
        return mean;
    }
    let layer = i32(close.more.w) - 1;
    let vary = close.more.y > 0.5;
    let p = world * close.look.x;
    let dx = wdx * close.look.x;
    let dy = wdy * close.look.x;
    var sum = MetalLayer(vec3<f32>(0.0), 0.0, vec3<f32>(0.0), 0.0, 0.0);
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
        let t = metal_texel(
            vec2<f32>(dot(p, right), -dot(p, up)),
            vec2<f32>(dot(dx, right), -dot(dx, up)),
            vec2<f32>(dot(dy, right), -dot(dy, up)),
            layer,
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
    return MetalLayer(
        mix(mean.colour, sum.colour, near),
        mix(0.5, sum.height, near),
        sum.tilt * near,
        mix(mean.rough, sum.rough, near),
        mix(1.0, sum.occlusion, near),
    );
}

// A soft mask of the large picture, broken up close by into crisp shapes
// along the close-up's height.
fn metal_edge(mask: f32, height: f32, near: f32) -> f32 {
    let crisp = smoothstep(0.42, 0.58, mask + (0.5 - height) * 0.7);
    return mix(mask, crisp, metal.info.x * near);
}

// The surface's colour at `world`, gamma encoded as `large`, the large
// picture's own colour at `uv`.
fn metal_surface(world: vec3<f32>, uv: vec2<f32>, face: vec3<f32>, large: vec3<f32>) -> vec3<f32> {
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
    let near = 1.0 - smoothstep(metal.info.y, metal.info.z, length(view.world_position - world));
    var weights = pow(abs(face), vec3<f32>(metal.bounce.w));
    weights = weights / max(dot(weights, vec3<f32>(1.0)), 1e-6);
    weights = max(weights - vec3<f32>(0.04), vec3<f32>(0.0));
    weights = weights / max(dot(weights, vec3<f32>(1.0)), 1e-6);

    let paint = metal_layer(METAL_PAINT, world, wdx, wdy, weights, near);
    let steel_share = metal_edge(rm.g, paint.height, near);
    let rust_share = metal_edge(rust_mask, paint.height, near);
    var shares = vec3<f32>((1.0 - steel_share) * (1.0 - rust_share), steel_share * (1.0 - rust_share), rust_share);
    // Without a close-up of its own, steel or rust takes the paint's.
    if metal.close[METAL_STEEL].more.w < 0.5 {
        shares = vec3<f32>(shares.x + shares.y, 0.0, shares.z);
    }
    if metal.close[METAL_RUST].more.w < 0.5 {
        shares = vec3<f32>(shares.x + shares.z, shares.y, 0.0);
    }

    let large_lin = decode_22(large);
    var colour = vec3<f32>(0.0);
    metal_tilt = vec3<f32>(0.0);
    metal_rough = rm.r;
    metal_occlusion = 0.0;
    for (var kind = 0u; kind < 3u; kind++) {
        let share = shares[kind];
        if share <= 0.004 {
            colour += share * large_lin;
            metal_occlusion += share;
            continue;
        }
        var layer = paint;
        if kind != METAL_PAINT {
            layer = metal_layer(kind, world, wdx, wdy, weights, near);
        }
        let close = metal.close[kind];
        if close.more.w < 0.5 {
            colour += share * large_lin;
            metal_occlusion += share;
            continue;
        }
        let ratio = clamp(layer.colour / max(close.mean.rgb, vec3<f32>(0.004)), vec3<f32>(0.0), vec3<f32>(4.0));
        let detailed = large_lin * max(mix(vec3<f32>(1.0), ratio, close.look.y), vec3<f32>(0.0));
        colour += share * mix(detailed, layer.colour, close.look.z);
        metal_tilt += share * close.look.w * layer.tilt;
        metal_rough += share * close.more.x * (layer.rough - close.more.z);
        metal_occlusion += share * mix(1.0, layer.occlusion, min(close.look.w, 1.0));
    }
    // Rust is never metal, whatever the `_rm` map says under it.
    metal_metalness = steel_share * (1.0 - rust_share);
    metal_rough = clamp(metal_rough, 0.05, 1.0);
    return encode_22(min(colour, vec3<f32>(1.0)));
}

// `normal`, the large picture's shading normal, with the close-up's tilt.
fn metal_normal(normal: vec3<f32>) -> vec3<f32> {
    let flat_tilt = metal_tilt - normal * dot(metal_tilt, normal);
    return safe_normalize(normal + flat_tilt, normal);
}

// `pbr` with what `metal_surface` found. Bumps smaller than a pixel widen the
// highlight, so that far scratches do not sparkle.
fn metal_pbr(pbr: PbrProps, base_rgb: vec3<f32>, normal: vec3<f32>) -> PbrProps {
    var out = pbr;
    let bend = length(fwidth(normal));
    let wide = min(0.35 * bend * bend, 0.12);
    out.roughness = clamp(sqrt(metal_rough * metal_rough + wide), 0.05, 1.0);
    out.metalness = metal_metalness;
    out.f0 = mix(vec3<f32>(0.04), decode_22(base_rgb), metal_metalness);
    out.cavity = clamp(pbr.cavity * metal_occlusion, 0.1, 1.0);
    return out;
}

// The light the ground bounces onto a face without baked light, linear, as
// the rock takes it (`ground_bounce` in `odyssey.wesl`). Metal mirrors it
// instead (`metal_mirror`).
fn metal_bounce(normal: vec3<f32>, metalness: f32) -> vec3<f32> {
    return metal.bounce.rgb * (clamp(0.74 - 0.26 * normal.y, 0.48, 1.0) * (1.0 - metalness));
}

// What bare metal mirrors of the sky and the ground, linear. `light` is the
// light the face takes and `open` how open it lies, both linear. `sky` is
// the fog's colour, linear, or black without fog: the sky has it at the
// horizon and is darker overhead. `unbaked` faces mirror the ground's
// bounced light.
fn metal_mirror(normal: vec3<f32>, eye: vec3<f32>, pbr: PbrProps, light: vec3<f32>, open: f32, sky: vec3<f32>, unbaked: bool) -> vec3<f32> {
    let strength = metal.info.w * pbr.metalness;
    if strength <= 0.001 {
        return vec3<f32>(0.0);
    }
    let level = dot(light, LUMA);
    let has_bounce = unbaked && dot(metal.bounce.rgb, vec3<f32>(1.0)) > 0.0;
    let seen = select(clamp(level * 1.15 + 0.015, 0.015, 1.15), 1.0, has_bounce);
    let below = select(vec3<f32>(level), metal.bounce.rgb, has_bounce);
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
