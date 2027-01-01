// The specular light: GGX and the clear coat of paint and rain. It is split out
// of the main surface shader, `odyssey.wesl`, which imports it.

import kjk::odyssey_bindings::{PBR_SPEC_CAP, PI, PROBE_SLOTS, lights, probe_list};
@if(HAS_PBR_RM_TEX) import kjk::odyssey_probes::{probe_indirect_linear, probe_is_hybrid, probe_light};
@if(HAS_PBR_RM_TEX) import kjk::tone::{decode_22};
@if(HAS_PAINT_COAT) import kjk::odyssey_skin::{skin_dual_lobe_spec, skin_film, skin_film_spec, skin_mask, skin_oil};
@if(EYE_SURFACE) import kjk::odyssey_eye::{eye_spec};
@if(WET_LINE) import kjk::odyssey_eye::{wet_spec};
@if(HAIR_SURFACE) import kjk::odyssey_hair::{hair_spec};
@if(FINE_SURFACE) import kjk::odyssey_fine::{cloth, cloth_spec};

fn pbr_specular_scale() -> f32 {
    let raw = lights.visual_scales & 0xffffu;
    return select(f32(raw - 1u) * 0.001, 1.0, raw == 0u);
}

struct GgxSurface {
    a2: f32,
    k: f32,
    omk: f32,
    g1_v: f32,
    f0: vec3<f32>,
    coat_on: f32,
    coat_keep: f32,
    coat_scale: f32,
    ca2: f32,
    ck: f32,
    comk: f32,
    cg1_v: f32,
}

// Precomputes view- and roughness-dependent GGX (and clear-coat) terms once
// per pixel so multi-light loops avoid repeating them up to 32 times.
fn ggx_surface_prep(n: vec3<f32>, v: vec3<f32>, roughness: f32, f0: vec3<f32>) -> GgxSurface {
    let ndotv = max(dot(n, v), 1e-4);
    let a = roughness * roughness;
    let a2 = max(a * a, 1e-4);
    let k = (roughness + 1.0) * (roughness + 1.0) * 0.125;
    let omk = 1.0 - k;
    let g1_v = ndotv * omk + k;
    var coat_on = 0.0;
    var coat_keep = 1.0;
    var coat_scale = 0.0;
    var ca2 = 1e-4;
    var ck = 0.0;
    var comk = 1.0;
    var cg1_v = 1.0;
@if(HAS_PAINT_COAT || WET_SURFACE) {
    if coat.x > 0.0 {
        coat_on = 1.0;
        let omv = 1.0 - ndotv;
        let omv2 = omv * omv;
        let coat_f = COAT_F0 + (1.0 - COAT_F0) * (omv2 * omv2 * omv);
        coat_keep = 1.0 - coat.x * coat_f;
        coat_scale = coat.x * coat.z;
        let cr = max(coat.y, COAT_LIGHT_ROUGH);
        let ca = cr * cr;
        ca2 = max(ca * ca, 1e-4);
        ck = (cr + 1.0) * (cr + 1.0) * 0.125;
        comk = 1.0 - ck;
        cg1_v = ndotv * comk + ck;
    }
}
    return GgxSurface(a2, k, omk, g1_v, f0, coat_on, coat_keep, coat_scale, ca2, ck, comk, cg1_v);
}

fn ggx_spec_fast(s: GgxSurface, n: vec3<f32>, v: vec3<f32>, l: vec3<f32>) -> vec3<f32> {
    let ndotl = max(dot(n, l), 0.0);
    if ndotl <= 1e-4 {
        return vec3<f32>(0.0);
    }
    let h_raw = v + l;
    let h_len2 = dot(h_raw, h_raw);
    if h_len2 <= 1e-8 {
        return vec3<f32>(0.0);
    }
    let h = h_raw * inverseSqrt(h_len2);
    let ndoth = max(dot(n, h), 0.0);
    let vdoth = max(dot(v, h), 0.0);
    let ndoth2 = ndoth * ndoth;
    let denom = ndoth2 * (s.a2 - 1.0) + 1.0;
    let d = s.a2 / (PI * denom * denom);
    let vis = 0.25 / max(s.g1_v * (ndotl * s.omk + s.k), 1e-4);
    let omv = max(1.0 - vdoth, 0.0);
    let omv2 = omv * omv;
    let omh5 = omv2 * omv2 * omv;
    let fresnel = s.f0 + (vec3<f32>(1.0) - s.f0) * omh5;
    let spec = min((d * vis * ndotl) * fresnel, vec3<f32>(PBR_SPEC_CAP));
@if(HAS_PAINT_COAT || WET_SURFACE) {
    if s.coat_on > 0.0 {
        let cdenom = ndoth2 * (s.ca2 - 1.0) + 1.0;
        let cd = s.ca2 / (PI * cdenom * cdenom);
        let cvis = 0.25 / max(s.cg1_v * (ndotl * s.comk + s.ck), 1e-4);
        let cfres = COAT_F0 + (1.0 - COAT_F0) * omh5;
        let lobe = min(vec3<f32>((cd * cvis * ndotl) * cfres), vec3<f32>(PBR_SPEC_CAP));
        return spec * s.coat_keep + lobe * s.coat_scale;
    }
}
    return spec;
}

// Cook-Torrance GGX microfacet specular term including NdotL cosine factor.
// Every light asks here for its highlight, so an eye, a wet line and hair
// answer with their own (`material_maps::SurfaceKind`).
fn ggx_spec(n: vec3<f32>, v: vec3<f32>, l: vec3<f32>, roughness: f32, f0: vec3<f32>) -> vec3<f32> {
@if(EYE_SURFACE) {
    return eye_spec(n, v, l);
}
@if(WET_LINE) {
    return wet_spec(n, v, l);
}
@if(HAIR_SURFACE) {
    return hair_spec(v, l);
}
@if(!EYE_SURFACE && !WET_LINE && !HAIR_SURFACE) {
@if(FINE_SURFACE) {
    if cloth.w > 0.995 {
        return cloth_spec(n, v, l);
    }
}
    let ndotl = max(dot(n, l), 0.0);
    if ndotl <= 1e-4 {
        return vec3<f32>(0.0);
    }
    let ndotv = max(dot(n, v), 1e-4);
    let h_raw = v + l;
    let h_len2 = dot(h_raw, h_raw);
    if h_len2 <= 1e-8 {
        return vec3<f32>(0.0);
    }
    let h = h_raw * inverseSqrt(h_len2);
    let ndoth = max(dot(n, h), 0.0);
    let vdoth = max(dot(v, h), 0.0);
    let a = roughness * roughness;
    let a2 = max(a * a, 1e-4);
    let denom = ndoth * ndoth * (a2 - 1.0) + 1.0;
    let d = a2 / (PI * denom * denom);
    let k = (roughness + 1.0) * (roughness + 1.0) * 0.125;
    let omk = 1.0 - k;
    // Algebraically cancel `ndotv * ndotl` between Smith G and `4 * ndotv * ndotl`.
    let vis = 0.25 / max((ndotv * omk + k) * (ndotl * omk + k), 1e-4);
    let omv = max(1.0 - vdoth, 0.0);
    let omv2 = omv * omv;
    let fresnel = f0 + (vec3<f32>(1.0) - f0) * (omv2 * omv2 * omv);
    let spec = min((d * vis * ndotl) * fresnel, vec3<f32>(PBR_SPEC_CAP));
@if(FINE_SURFACE) {
    if cloth.w > 0.005 {
        return spec * (1.0 - cloth.w) + cloth_spec(n, v, l);
    }
}
@if(HAS_PAINT_COAT) {
    if skin_mask > 0.001 {
        var skin_s = skin_dual_lobe_spec(n, v, l, roughness, skin_oil.x, skin_oil.y);
        if skin_film.x > 0.0 {
            skin_s = skin_film_spec(skin_s, v, l);
        }
        return mix(spec, skin_s, skin_mask);
    }
}
@if(HAS_PAINT_COAT || WET_SURFACE) {
    if coat.x > 0.0 {
        return coat_spec(spec, ndotv, ndotl, ndoth, omv2 * omv2 * omv);
    }
}
    return spec;
}
}

@if(HAS_PAINT_COAT || WET_SURFACE) {
// A painted texel's clear coat (`maps.paint`), or rain's film of water
// (`wet_surface`): x its share, y its roughness, z how bright the lights'
// highlights on it are. Zero off the paint and where it is dry.
var<private> coat: vec3<f32>;

const COAT_F0: f32 = 0.04;
// The light fittings are lamps, not points: on a coat smoother than this
// their highlight would shrink under a pixel.
const COAT_LIGHT_ROUGH: f32 = 0.16;
// How strongly a full coat asks the reflections to reflect (`ssr.wesl`).
const COAT_SSR: f32 = 0.55;

// The paint's specular `spec` under its clear coat, from `ggx_spec`'s dot
// products and its Fresnel term `omh5` ((1 - v.h)^5). The coat lets through
// what its own reflection leaves, and adds its own highlight.
fn coat_spec(spec: vec3<f32>, ndotv: f32, ndotl: f32, ndoth: f32, omh5: f32) -> vec3<f32> {
    let omv = 1.0 - ndotv;
    let omv2 = omv * omv;
    let coat_f = COAT_F0 + (1.0 - COAT_F0) * (omv2 * omv2 * omv);
    let cr = max(coat.y, COAT_LIGHT_ROUGH);
    let ca = cr * cr;
    let ca2 = max(ca * ca, 1e-4);
    let cdenom = ndoth * ndoth * (ca2 - 1.0) + 1.0;
    let cd = ca2 / (PI * cdenom * cdenom);
    let ck = (cr + 1.0) * (cr + 1.0) * 0.125;
    let comk = 1.0 - ck;
    let cvis = 0.25 / max((ndotv * comk + ck) * (ndotl * comk + ck), 1e-4);
    let cfres = COAT_F0 + (1.0 - COAT_F0) * omh5;
    let lobe = min(vec3<f32>((cd * cvis * ndotl) * cfres), vec3<f32>(PBR_SPEC_CAP));
    return spec * (1.0 - coat.x * coat_f) + lobe * (coat.x * coat.z);
}
}

@if(HAS_PBR_RM_TEX) {
// What bare metal mirrors.
//
// Metal has no matt colour of its own. All that it shows is mirrored light, so
// it needs surroundings. An area's cube map is rarely there, so the light
// around the surface stands for them: `here`, the light that a matt surface
// takes at this place, turned to the way the metal looks (`metal_probe_turn`)
// and given the light and dark of a room (`room_contrast`). In even light a
// metal is then as bright as a matt surface of the same colour.

// The share of a metal's light that comes from a cone as wide as a matt
// surface's. The rougher the metal, the more of it.
fn metal_matt_share(roughness: f32) -> f32 {
    return mix(0.10, 0.62, smoothstep(0.12, 0.9, roughness));
}

// The way a metal of this roughness mirrors along. A rough one leans toward
// its normal.
fn metal_way(view_dir: vec3<f32>, n: vec3<f32>, roughness: f32) -> vec3<f32> {
    return normalize(mix(reflect(-view_dir, n), n, roughness * roughness * 0.7));
}

// How much more light model `owner`'s probe holds toward `way` than toward its
// normal `n`, linear, and at the level the surface is lit at: `kept` is the
// ambient occlusion and `gain` the level of the bake.
fn metal_probe_turn(owner: u32, way: vec3<f32>, n: vec3<f32>, kept: vec3<f32>, gain: f32) -> vec3<f32> {
    if owner >= PROBE_SLOTS {
        return vec3<f32>(0.0);
    }
    if gain > 1.0 && probe_is_hybrid(owner) {
        return (probe_indirect_linear(owner, way) - probe_indirect_linear(owner, n)) * decode_22(kept);
    }
    let there = probe_light(owner, way);
    if there.w < 0.5 {
        return vec3<f32>(0.0);
    }
    return decode_22(there.rgb * kept * gain) - decode_22(probe_light(owner, n).rgb * kept * gain);
}

// The light and dark of a room, as a share of its mean light. The upper part
// is bright, the walls at the height of the eyes are dark, and the floor gives
// some light back. The side toward `lamp` is brighter than the others. A rough
// metal blurs it all.
fn room_contrast(way: vec3<f32>, lamp: vec2<f32>, roughness: f32) -> f32 {
    let blur = 0.06 + 0.7 * roughness;
    let above = smoothstep(0.24 - blur, 0.24 + blur, way.y);
    let floor_part = smoothstep(0.0, 0.5 + blur, -way.y);
    let level = max(length(way.xz), 1e-3);
    let across = way.xz / level;
    let toward = dot(across, lamp);
    let beside = dot(across, vec2<f32>(-lamp.y, lamp.x));
    let window = smoothstep(0.62 - blur, 0.80 + blur, toward) + 0.55 * smoothstep(0.70 - blur, 0.86 + blur, -0.45 * toward + 0.89 * beside);
    let sides = window * level * level;
    let sharp = 0.14 + 1.1 * above + 0.3 * floor_part + 1.55 * sides * (1.0 - 0.6 * above);
    return mix(sharp, 1.0, smoothstep(0.4, 1.0, roughness));
}

// The light that metal mirrors, linear, before the share of it
// (`metal_matt_share`). `turned` is `metal_probe_turn`.
fn metal_mirror(here: vec3<f32>, turned: vec3<f32>, owner: u32, way: vec3<f32>, ndotv: f32, roughness: f32, f0: vec3<f32>) -> vec3<f32> {
    var lamp = vec2<f32>(0.6, 0.8);
    if owner < PROBE_SLOTS {
        let light = probe_list.room_lights[min(owner, PROBE_SLOTS - 1u)];
        let flat_len = length(light.xz);
        if light.w > 0.0 && flat_len > 0.05 {
            lamp = light.xz / flat_len;
        }
    }
    let around = max(here + turned * mix(1.4, 0.6, roughness), here * 0.25);
    let glance = 1.0 - ndotv;
    let glance2 = glance * glance;
    let edge = f0 + (max(vec3<f32>(1.0 - roughness), f0) - f0) * (glance2 * glance2 * glance);
    return around * edge * room_contrast(way, lamp, roughness);
}
}
