// Real-time human skin shading: curvature-aware hemoglobin SSS wrap, tileable
// organic pore/micro-relief with LEADR/Toksvig roughness-fourth variance,
// energy-conserving F0 = 0.028 dual-lobe specular (primary epidermis + sebum oil),
// warm probe shadow fill, and directional-light-gated grazing peach-fuzz sheen.
//
// Split out of `odyssey.wesl` and imported under `@if(HAS_PAINT_COAT)`.

@if(HAS_PAINT_COAT) import kjk::odyssey_bindings::{LUMA, PBR_SPEC_CAP, PI};
@if(HAS_PAINT_COAT) import kjk::odyssey_helpers::{safe_normalize};
@if(HAS_PAINT_COAT) import kjk::odyssey_material_maps::{tangent_rejected};
@if(HAS_PAINT_COAT) import kjk::tone::{decode_22};

@if(HAS_PAINT_COAT) {
// Per-fragment skin mask (`0` on eyes/teeth/brows/hair/non-skin, `0..1` on skin).
// Tracked independently of `skin_sss` so `skin_sss = 0, skin_sheen > 0` still behaves as skin.
var<private> skin_mask: f32;
// Per-fragment skin subsurface scattering (x) and grazing peach-fuzz sheen (y).
var<private> skin_params: vec2<f32>;
// Screen-space surface curvature scale clamped to `0.80..1.25` (computed in uniform control flow).
var<private> skin_curv: f32;
// Softened normal for subsurface diffuse light: light scatters beneath pores
// while dual-lobe GGX specular keeps crisp micro-perturbed `shade_normal`.
var<private> skin_diffuse_n: vec3<f32>;
// Macro `_n` normal saved BEFORE micro-pore perturbation, used for grazing peach-fuzz
// sheen so silhouette rims follow sculpted anatomy instead of sparkling at pore frequency.
var<private> skin_macro_n: vec3<f32>;
// Dual-lobe sebum oil specular parameters: x = oil roughness, y = mix weight (`0..=0.5`).
var<private> skin_oil: vec2<f32>;

// Human epidermis / sebum dielectric base reflectance (IOR ~ 1.40).
const SKIN_F0: vec3<f32> = vec3<f32>(0.028);

struct SkinMicroOut {
    normal: vec3<f32>,
    roughness: f32,
    cavity: f32,
}

// Perturbs `macro_n` with tileable organic pore/micro-relief slopes using the same cotangent
// tangent frame as `odyssey_material_maps.wesl`, widens roughness in roughness-fourth
// space by the LEADR mip variance stored in `micro_texel.a`, and applies gentle pore AO.
fn skin_apply_micro(
    geom_n: vec3<f32>,
    macro_n: vec3<f32>,
    dp1: vec3<f32>,
    dp2: vec3<f32>,
    duv1: vec2<f32>,
    duv2: vec2<f32>,
    micro_texel: vec4<f32>,
    strength: f32,
    roughness: f32,
    cavity: f32,
) -> SkinMicroOut {
    var out_n = macro_n;
    if strength > 0.001 {
        // Scale-invariant cotangent frame matching `compute_shading_normal`:
        // normalize derivative scale before cross products so close-up portrait
        // zoom never drops `tangent`/`bitangent` below the degeneracy cutoff.
        let dp_scale2 = max(dot(dp1, dp1), dot(dp2, dp2));
        let duv_scale2 = max(dot(duv1, duv1), dot(duv2, duv2));
        if dp_scale2 <= 1e-24 || duv_scale2 <= 1e-24 {
            tangent_rejected = 2u;
        } else {
            let inv_dp = inverseSqrt(dp_scale2);
            let inv_duv = inverseSqrt(duv_scale2);
            let dp1_n = dp1 * inv_dp;
            let dp2_n = dp2 * inv_dp;
            let duv1_n = duv1 * inv_duv;
            let duv2_n = duv2 * inv_duv;
            // Exact cotangent frame convention from `compute_shading_normal`:
            // WGSL `dpdy` increases downward, so reverse both cross products.
            let dp2perp = cross(geom_n, dp2_n);
            let dp1perp = cross(dp1_n, geom_n);
            let tangent = dp2perp * duv1_n.x + dp1perp * duv2_n.x;
            let bitangent = dp2perp * duv1_n.y + dp1perp * duv2_n.y;
            let max_len2 = max(dot(tangent, tangent), dot(bitangent, bitangent));
            if max_len2 > 1e-12 {
                tangent_rejected = max(tangent_rejected, 1u);
                let inv_max = inverseSqrt(max_len2);
                let slope = (micro_texel.xy * 2.0 - vec2<f32>(1.0)) * strength;
                out_n = safe_normalize(
                    macro_n - (tangent * slope.x + bitangent * slope.y) * inv_max,
                    macro_n,
                );
            } else {
                tangent_rejected = 2u;
            }
        }
    }
    // LEADR / Toksvig roughness widening in roughness-fourth space:
    // r' = (r^4 + 2 * sigma^2)^(1/4). Decodes 1.5x encoding from `skin_micro.rs`.
    let variance = (micro_texel.a / 1.5) * (strength * strength);
    let r2 = roughness * roughness;
    let r4 = r2 * r2;
    let out_rough = clamp(pow(max(r4 + 2.0 * variance, 1e-4), 0.25), 0.08, 1.0);
    let out_cavity = cavity * mix(1.0, micro_texel.b, clamp(strength * 0.25, 0.0, 0.30));
    return SkinMicroOut(out_n, out_rough, out_cavity);
}

// Restrained, energy-balanced wavelength-dependent subsurface wrap for human skin
// (subtle warm hemoglobin rolloff across the terminator without artificial orange outlines).
fn skin_diffuse_weight(
    n: vec3<f32>,
    l: vec3<f32>,
    v: vec3<f32>,
    wrap_base: f32,
    sss: f32,
    curv: f32,
) -> vec3<f32> {
    let ndotl = dot(n, l);
    let sss_c = sss * curv;
    let w = vec3<f32>(0.22, 0.09, 0.035) * sss_c + vec3<f32>(wrap_base);
    let wrapped = clamp(
        (vec3<f32>(ndotl) + w) / ((vec3<f32>(1.0) + w) * (vec3<f32>(1.0) + 0.35 * w)),
        vec3<f32>(0.0),
        vec3<f32>(1.0),
    );
    let lit_keep = smoothstep(-0.32, 0.14, ndotl);
    return wrapped * lit_keep;
}

// Single dielectric GGX microfacet lobe at `SKIN_F0 = 0.028` (including NdotL).
fn skin_ggx_lobe(ndotv: f32, ndotl: f32, ndoth: f32, omv5: f32, roughness: f32) -> vec3<f32> {
    let a = roughness * roughness;
    let a2 = max(a * a, 1e-4);
    let denom = ndoth * ndoth * (a2 - 1.0) + 1.0;
    let d = a2 / (PI * denom * denom);
    let k = (roughness + 1.0) * (roughness + 1.0) * 0.125;
    let omk = 1.0 - k;
    let vis = 0.25 / max((ndotv * omk + k) * (ndotl * omk + k), 1e-4);
    let fresnel = SKIN_F0 + (vec3<f32>(1.0) - SKIN_F0) * omv5;
    return min((d * vis * ndotl) * fresnel, vec3<f32>(PBR_SPEC_CAP));
}

// Energy-conserving dual-lobe skin specular (`F0 = 0.028`):
// convex combination of the broader epidermal lobe and tighter sebum oil lobe.
fn skin_dual_lobe_spec(
    n: vec3<f32>,
    v: vec3<f32>,
    l: vec3<f32>,
    primary_rough: f32,
    oil_rough: f32,
    oil_mix: f32,
) -> vec3<f32> {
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
    let omv = max(1.0 - vdoth, 0.0);
    let omv2 = omv * omv;
    let omv5 = omv2 * omv2 * omv;

    let primary = skin_ggx_lobe(ndotv, ndotl, ndoth, omv5, primary_rough);
    if oil_mix <= 0.001 {
        return primary;
    }
    let oil = skin_ggx_lobe(ndotv, ndotl, ndoth, omv5, oil_rough);
    return mix(primary, oil, oil_mix);
}

// Warm hemoglobin shadow-side tint for probe-lit interiors so shadow faces stay alive
// instead of collapsing to cool grey clay.
fn skin_warm_probe_fill(probe_col: vec3<f32>, sss: f32) -> vec3<f32> {
    let shadow_factor = clamp(1.0 - dot(probe_col, LUMA), 0.0, 1.0);
    let warm = vec3<f32>(1.12, 0.94, 0.86);
    return probe_col * mix(vec3<f32>(1.0), warm, shadow_factor * sss * 0.22);
}

// Grazing velvet peach-fuzz sheen evaluated on macro `_n` (never tiled micro-normal)
// and gated by directional lighting so unlit shadow rooms never glow.
fn skin_grazing_sheen(
    macro_n: vec3<f32>,
    view_dir: vec3<f32>,
    base_rgb: vec3<f32>,
    lit_est: vec3<f32>,
    direct_lit: vec3<f32>,
    cavity: f32,
    sheen: f32,
) -> vec3<f32> {
    let direct_luma = dot(max(direct_lit, vec3<f32>(0.0)), LUMA);
    let dir_gate = smoothstep(0.04, 0.30, direct_luma);
    if dir_gate <= 0.001 {
        return vec3<f32>(0.0);
    }
    let ndotv = max(dot(macro_n, view_dir), 0.0);
    let rim_f = pow(1.0 - ndotv, 4.0) * sheen * cavity * dir_gate;
    let fuzz_col = mix(vec3<f32>(1.0), decode_22(base_rgb), 0.35);
    return lit_est * fuzz_col * (rim_f * 0.12);
}
}
