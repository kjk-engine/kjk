// The specular light: GGX and the clear coat of paint and rain. It is split out
// of the main surface shader, `odyssey.wesl`, which imports it.

import kjk::odyssey_bindings::{PBR_SPEC_CAP, PI, lights};
@if(HAS_PAINT_COAT) import kjk::odyssey_skin::{skin_dual_lobe_spec, skin_film, skin_film_spec, skin_mask, skin_oil};
@if(EYE_SURFACE) import kjk::odyssey_eye::{eye_spec};
@if(WET_LINE) import kjk::odyssey_eye::{wet_spec};
@if(HAIR_SURFACE) import kjk::odyssey_hair::{hair_spec};

fn pbr_specular_scale() -> f32 {
    let raw = lights.visual_scales & 0xffffu;
    return select(f32(raw - 1u) * 0.001, 1.0, raw == 0u);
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
