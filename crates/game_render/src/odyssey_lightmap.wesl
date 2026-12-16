// The lightmap: its bicubic sampling. It is split out of the main surface
// shader, `odyssey.wesl`, which imports it.

import kjk::odyssey_bindings::{LUMA, lightmap_sampler, lightmap_texture};
import kjk::odyssey_helpers::{max3};

fn bicubic_tap_weight(
    c: vec3<f32>,
    center: vec3<f32>,
    c_lum: f32,
    inv_edge: f32,
    lit_center: bool,
    center_is_green: bool,
    green_thresh: f32,
) -> f32 {
    let c_rb = max(c.r, c.b);
    let green_gutter = !center_is_green
        && (c.g - c_rb > green_thresh || c.g > c_rb * 1.25 + 0.02);
    let bad_gutter = (lit_center && max3(c) < 0.001) || green_gutter;
    let diff = max(abs(dot(c, LUMA) - c_lum), max3(abs(c - center)) * 1.35);
    return exp2(diff * inv_edge) * select(1.0, 0.0, bad_gutter);
}

fn sample_lightmap_bicubic(
    uv: vec2<f32>,
    dux: vec2<f32>,
    duy: vec2<f32>,
    center: vec4<f32>,
) -> vec4<f32> {
    let tex_size = vec2<f32>(textureDimensions(lightmap_texture));
    if tex_size.x < 16.0 || tex_size.y < 16.0 {
        return center;
    }
    let dx = dux * tex_size;
    let dy = duy * tex_size;
    let fp2 = max(dot(dx, dx), dot(dy, dy));
    if fp2 > 1.5625 {
        return center;
    }
    let footprint = sqrt(fp2);
    let inv_size = vec2<f32>(1.0) / tex_size;
    let tc = uv * tex_size - vec2<f32>(0.5);
    let i = floor(tc);
    let f = tc - i;
    let f2 = f * f;
    let f3 = f2 * f;
    let w1 = (1.0 / 6.0) * (3.0 * f3 - 6.0 * f2 + vec2<f32>(4.0));
    let w3 = (1.0 / 6.0) * f3;
    let s0 = (1.0 / 6.0) * (2.0 * f3 - 3.0 * f2 - 3.0 * f + vec2<f32>(5.0));
    let s1 = vec2<f32>(1.0) - s0;
    let f0 = w1 / max(s0, vec2<f32>(1e-6));
    let f1 = w3 / max(s1, vec2<f32>(1e-6));
    let t0 = (i - vec2<f32>(0.5) + f0) * inv_size;
    let t1 = (i + vec2<f32>(1.5) + f1) * inv_size;
    // Edge-stopping bilateral corner weights suppress unused black or chroma-key
    // green UV gutters and sharp seam ringing across tile boundaries. Accumulate
    // one tap at a time with isotropic LOD to avoid holding four vec4 samples live.
    let lod = select(0.0, 0.5 * log2(fp2), fp2 > 1.0);
    let c_lum = dot(center.rgb, LUMA);
    let inv_edge = -1.44269504 / max(c_lum * 0.45, 0.08);
    let lit_center = max3(center.rgb) > 0.02;
    let center_rb = max(center.r, center.b);
    let center_g_dom = center.g - center_rb;
    let center_g_keep = max(center_g_dom, 0.0);
    let green_thresh = center_g_keep + 0.025;
    let center_is_green = center_g_dom > 0.06 && center.g > center_rb * 1.35;
    var acc = vec4<f32>(0.0);
    var w_sum = 0.0;
    {
        let c = textureSampleLevel(lightmap_texture, lightmap_sampler, vec2<f32>(t0.x, t0.y), lod);
        let w = s0.x * s0.y * bicubic_tap_weight(c.rgb, center.rgb, c_lum, inv_edge, lit_center, center_is_green, green_thresh);
        acc = acc + c * w;
        w_sum = w_sum + w;
    }
    {
        let c = textureSampleLevel(lightmap_texture, lightmap_sampler, vec2<f32>(t1.x, t0.y), lod);
        let w = s1.x * s0.y * bicubic_tap_weight(c.rgb, center.rgb, c_lum, inv_edge, lit_center, center_is_green, green_thresh);
        acc = acc + c * w;
        w_sum = w_sum + w;
    }
    {
        let c = textureSampleLevel(lightmap_texture, lightmap_sampler, vec2<f32>(t0.x, t1.y), lod);
        let w = s0.x * s1.y * bicubic_tap_weight(c.rgb, center.rgb, c_lum, inv_edge, lit_center, center_is_green, green_thresh);
        acc = acc + c * w;
        w_sum = w_sum + w;
    }
    {
        let c = textureSampleLevel(lightmap_texture, lightmap_sampler, vec2<f32>(t1.x, t1.y), lod);
        let w = s1.x * s1.y * bicubic_tap_weight(c.rgb, center.rgb, c_lum, inv_edge, lit_center, center_is_green, green_thresh);
        acc = acc + c * w;
        w_sum = w_sum + w;
    }
    var cubic = select(center, acc / max(w_sum, 1e-5), w_sum > 1e-4);
    if !center_is_green {
        cubic.g = min(cubic.g, max(cubic.r, cubic.b) + center_g_keep);
    }
    let blend = 1.0 - smoothstep(0.85, 1.25, footprint);
    return mix(center, cubic, blend);
}
