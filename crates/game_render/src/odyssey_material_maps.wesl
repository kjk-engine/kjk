// The material maps: the glow map, the PBR values and the shading normal. It is
// split out of the main surface shader, `odyssey.wesl`, which imports it.

import bevy_pbr::render::mesh_view_bindings::{view, globals};
import kjk::lighting::{flash, fog};
import kjk::tone::{decode, encode, decode_22, encode_22};
import kjk::odyssey_bindings::{
    BUMP_STRENGTH, ENVMAP, HAS_BUMPMAP, HAS_NORMAL_MAP, HAS_PBR_RM, ON_TOP, base_sampler,
    bump_normal_texture, params
};
@if(MATERIAL_MAPS) import kjk::odyssey_bindings::{emissive_texture, maps};
import kjk::odyssey_helpers::{safe_normalize};

@if(HAS_EMISSIVE_MAP) {
// The light the glow map (`<diffuse>_e`) adds at `uv`, linear.
fn glow_map(uv: vec2<f32>) -> vec3<f32> {
    let glow = textureSampleBias(emissive_texture, base_sampler, uv, view.mip_bias).rgb;
    return decode_22(glow) * maps.glow.x;
}

// `colour` with the glow map's light at `uv` added, under Enhanced lighting
// alone. `colour` is linear where `linear_output` says so, and else gamma
// encoded, as it is with MSAA and on blended surfaces.
fn add_glow(colour: vec3<f32>, uv: vec2<f32>, linear_output: bool, enhanced: bool) -> vec3<f32> {
    if linear_output {
        return colour + glow_map(uv);
    }
    if enhanced && (params.flags & ON_TOP) == 0u {
        return encode(decode(colour) + glow_map(uv));
    }
    return colour;
}
}

struct PbrProps {
    roughness: f32,
    metalness: f32,
    f0: vec3<f32>,
    cavity: f32,
    shiny: f32,
}

fn derive_pbr(base_rgb: vec3<f32>, texel_a: f32, rm_texel: vec4<f32>) -> PbrProps {
    let has_env = (params.flags & ENVMAP) != 0u;
    let shiny = select(0.0, clamp(1.0 - texel_a, 0.0, 1.0), has_env);
    var roughness = 0.82;
    var metalness = 0.0;
    var cavity = 1.0;
    if (params.flags & HAS_PBR_RM) != 0u {
        roughness = clamp(rm_texel.r, 0.05, 1.0);
        metalness = clamp(rm_texel.g, 0.0, 1.0);
        // A blue of 0 is a fully closed recess. A map with no cavity at all
        // has its blue set to 255 at load (`material_maps::settle_rm_maps`).
        cavity = clamp(rm_texel.b, 0.1, 1.0);
    } else if has_env && shiny > 0.04 {
        let gloss = smoothstep(0.08, 0.92, shiny);
        roughness = mix(0.76, 0.18, gloss * gloss);
        metalness = smoothstep(0.25, 0.90, shiny) * 0.80;
    }
    var f0 = vec3<f32>(0.04);
    if metalness > 0.001 {
        f0 = mix(vec3<f32>(0.04), decode_22(base_rgb), metalness);
    }
    return PbrProps(roughness, metalness, f0, cavity, shiny);
}

// How far the pose squeezes a creature's skin here: 0.2 where it has 80% of
// its area at rest, and below 0 where it is stretched. `dr1` and `dr2` are the
// screen derivatives of the place at rest, `dp1` and `dp2` of the posed place.
fn fold_squeeze(dp1: vec3<f32>, dp2: vec3<f32>, dr1: vec3<f32>, dr2: vec3<f32>) -> f32 {
    let rest = length(cross(dr1, dr2));
    if rest <= 1e-14 {
        return 0.0;
    }
    return clamp(1.0 - length(cross(dp1, dp2)) / rest, -0.35, 0.35);
}

fn compute_shading_normal(
    geom_n: vec3<f32>,
    uv: vec2<f32>,
    bump_texel: vec4<f32>,
    dp1: vec3<f32>,
    dp2: vec3<f32>,
    duv1: vec2<f32>,
    duv2: vec2<f32>,
) -> vec3<f32> {
    if (params.flags & (HAS_BUMPMAP | HAS_NORMAL_MAP)) == 0u {
        return geom_n;
    }
    // Normalize derivative scales before cross products so macro/close-up zoom
    // never drops `tangent`/`bitangent` below the degeneracy threshold while
    // preserving exact UV direction, anisotropy, and mirrored-UV handedness.
    let dp_scale2 = max(dot(dp1, dp1), dot(dp2, dp2));
    let duv_scale2 = max(dot(duv1, duv1), dot(duv2, duv2));
    if dp_scale2 <= 1e-24 || duv_scale2 <= 1e-24 {
        return geom_n;
    }
    let inv_dp = inverseSqrt(dp_scale2);
    let inv_duv = inverseSqrt(duv_scale2);
    let dp1_n = dp1 * inv_dp;
    let dp2_n = dp2 * inv_dp;
    let duv1_n = duv1 * inv_duv;
    let duv2_n = duv2 * inv_duv;
    // WGSL `dpdy` increases downward, so `(dp1 x dp2) . geom_n < 0` on front faces;
    // reverse both cross products so `tangent` and `bitangent` follow `+u` and `+v`.
    let dp2perp = cross(geom_n, dp2_n);
    let dp1perp = cross(dp1_n, geom_n);
    let tangent = dp2perp * duv1_n.x + dp1perp * duv2_n.x;
    let bitangent = dp2perp * duv1_n.y + dp1perp * duv2_n.y;
    let max_len2 = max(dot(tangent, tangent), dot(bitangent, bitangent));
    if max_len2 <= 1e-12 {
        return geom_n;
    }
    let inv_max = inverseSqrt(max_len2);
    var perturbed = geom_n;
    if (params.flags & HAS_NORMAL_MAP) != 0u {
        let tn = bump_texel.xyz * 2.0 - vec3<f32>(1.0);
        let xy = tn.xy * params.glow.y;
        let nz = max(tn.z, 0.05);
        perturbed = safe_normalize((tangent * xy.x + bitangent * xy.y) * inv_max + geom_n * nz, geom_n);
    } else {
        let dims = max(textureDimensions(bump_normal_texture, 0), vec2<u32>(1u));
        let tex_size = vec2<f32>(dims);
        let dx = duv1 * tex_size;
        let dy = duv2 * tex_size;
        let fp2 = max(dot(dx, dx), dot(dy, dy));
        if fp2 >= 12.25 {
            return geom_n;
        }
        let footprint = sqrt(fp2);
        let mip_fade = 1.0 - smoothstep(1.2, 3.5, footprint);
        if mip_fade <= 0.001 {
            return geom_n;
        }
        let step_uv = 1.0 / tex_size;
        let lod = max(0.0, 0.5 * log2(max(fp2, 1e-6)));
        let hx_p = textureSampleLevel(bump_normal_texture, base_sampler, uv + vec2<f32>(step_uv.x, 0.0), lod).r;
        let hx_n = textureSampleLevel(bump_normal_texture, base_sampler, uv - vec2<f32>(step_uv.x, 0.0), lod).r;
        let hy_p = textureSampleLevel(bump_normal_texture, base_sampler, uv + vec2<f32>(0.0, step_uv.y), lod).r;
        let hy_n = textureSampleLevel(bump_normal_texture, base_sampler, uv - vec2<f32>(0.0, step_uv.y), lod).r;
        let hu = clamp((hx_p - hx_n) * 0.5, -0.35, 0.35);
        let hv = clamp((hy_p - hy_n) * 0.5, -0.35, 0.35);
        let strength = params.glow.y * BUMP_STRENGTH * mip_fade;
        perturbed = safe_normalize(geom_n - strength * (hu * tangent + hv * bitangent) * inv_max, geom_n);
    }
    if dot(perturbed, geom_n) < 0.15 {
        return safe_normalize(mix(geom_n, perturbed, 0.5), geom_n);
    }
    return perturbed;
}
