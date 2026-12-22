// The probe grid of global light (DDGI) and the ray-traced direct light, read
// with ray queries. It is split out of the main surface shader, `odyssey.wesl`,
// which imports it.

import kjk::odyssey_bindings::{
    DDGI_FAR_BASE, DDGI_FAR_DIM_X, DDGI_FAR_DIM_Y, DDGI_FAR_DIM_Z, DDGI_NEAR_COUNT,
    DDGI_NEAR_DIM_X, DDGI_NEAR_DIM_Y, DDGI_NEAR_DIM_Z, DDGI_TOTAL_COUNT, RT_DI_FULL_PIXELS,
    RT_DI_H, RT_DI_PIXELS, RT_DI_W
};
@if(RAY_QUERIES || COMPUTE_SHADOW_RAYS) import kjk::odyssey_bindings::{ddgi, rt_direct};
import kjk::odyssey_helpers::{safe_normalize};

@if(RAY_QUERIES || COMPUTE_SHADOW_RAYS) {

fn ddgi_near_slot_of(cell: vec3<i32>) -> u32 {
    let sx = u32(cell.x) & 15u;
    let sy = u32(cell.y) & 7u;
    let sz = u32(cell.z) & 15u;
    return sx | (sy << 4u) | (sz << 7u);
}

fn ddgi_far_slot_of(cell: vec3<i32>) -> u32 {
    let sx = u32(cell.x) & 15u;
    let sy = u32(cell.y) & 15u;
    let sz = u32(cell.z) & 15u;
    return DDGI_FAR_BASE + (sx | (sy << 4u) | (sz << 8u));
}

fn ddgi_unpack_rgb(p: vec2<u32>) -> vec3<f32> {
    let rg = unpack2x16float(p.x);
    let ba = unpack2x16float(p.y);
    return vec3<f32>(rg.x, rg.y, ba.x);
}

fn ddgi_chebyshev(dist: f32, mean: f32, mean_sq: f32, var_floor: f32) -> f32 {
    if dist <= mean {
        return 1.0;
    }
    let variance = max(mean_sq - mean * mean, var_floor);
    let diff = dist - mean;
    let cheb = variance / (variance + diff * diff);
    return clamp(cheb * cheb, 0.0, 1.0);
}

struct DdgiCascadeSample {
    irr: vec3<f32>,
    fade: f32,
    valid: f32,
}

fn ddgi_sample_cascade(
    is_far: bool,
    world_pos: vec3<f32>,
    n: vec3<f32>,
    view_dir: vec3<f32>,
    dynamic_only: bool,
) -> DdgiCascadeSample {
    let origin = select(ddgi.header.near_origin_flags.xyz, ddgi.header.far_origin_unused.xyz, is_far);
    let spacing = max(
        select(ddgi.header.near_spacing_frame.xyz, ddgi.header.far_spacing_maxd.xyz, is_far),
        vec3<f32>(0.1),
    );
    let dims = select(
        vec3<i32>(i32(DDGI_NEAR_DIM_X), i32(DDGI_NEAR_DIM_Y), i32(DDGI_NEAR_DIM_Z)),
        vec3<i32>(i32(DDGI_FAR_DIM_X), i32(DDGI_FAR_DIM_Y), i32(DDGI_FAR_DIM_Z)),
        is_far,
    );
    let cam_center = ddgi.header.cam_center.xyz;
    let n_bias = select(0.12, 0.24, is_far);
    let v_bias = select(0.06, 0.10, is_far);
    let p_bias = world_pos + n * n_bias + view_dir * v_bias;

    // Continuous cylindrical fade strictly inside the guaranteed scrolled margin
    // (dim/2 - 1.25 cells with 0.25-cell origin hysteresis), keeping an outer warm-up ring
    // so newly scrolled probes trace, relocate, and converge before contributing to pixels.
    let fade_end_cells = select(vec3<f32>(5.75, 2.15, 5.75), vec3<f32>(5.75, 5.75, 5.75), is_far);
    let d_rel = abs(p_bias - cam_center) / (fade_end_cells * spacing);
    let r = max(length(d_rel.xz), d_rel.y);
    if r >= 1.0 {
        return DdgiCascadeSample(vec3<f32>(0.0), 0.0, 0.0);
    }
    let fade_start = select(0.68, 0.65, is_far);
    let edge_fade = 1.0 - smoothstep(fade_start, 1.0, r);

    let strength = ddgi.header.bounce_params.z;
    let cell_bias = ddgi.header.origin_blocks.xyz * select(
        vec3<i32>(32, 12, 32),
        vec3<i32>(9, 6, 9),
        is_far,
    );
    let var_floor = select(0.05, 0.50, is_far);
    let nw = n * n;
    let ax = select(1u, 0u, n.x > 0.0);
    let ay = select(3u, 2u, n.y > 0.0);
    let az = select(5u, 4u, n.z > 0.0);
    let grid_f = p_bias / spacing - vec3<f32>(0.5);
    let base_cell = vec3<i32>(floor(grid_f));
    let frac = grid_f - vec3<f32>(base_cell);

    var sum_irr = vec3<f32>(0.0);
    var sum_w = 0.0;
    var cov_w = 0.0;

    // Keep the trip count uniform-dependent so the shader compiler emits one
    // loop instead of unrolling 8 copies into the main fragment shader.
    let n_corners = select(8u, 0u, ddgi.header.near_origin_flags.w == 0x7fffffff);
    for (var corner = 0u; corner < n_corners; corner++) {
        let dx = i32(corner & 1u);
        let dy = i32((corner >> 1u) & 1u);
        let dz = i32(corner >> 2u);
        let cell = base_cell + vec3<i32>(dx, dy, dz);
        if cell.x < origin.x || cell.x >= origin.x + dims.x
            || cell.y < origin.y || cell.y >= origin.y + dims.y
            || cell.z < origin.z || cell.z >= origin.z + dims.z
        {
            continue;
        }
        let tri = select(1.0 - frac.x, frac.x, dx == 1)
            * select(1.0 - frac.y, frac.y, dy == 1)
            * select(1.0 - frac.z, frac.z, dz == 1);
        if tri <= 1e-4 {
            continue;
        }
        let abs_cell = cell + cell_bias;
        let slot = select(ddgi_near_slot_of(abs_cell), ddgi_far_slot_of(abs_cell), is_far);
        let cs = ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].cell_state;
        if cs.w <= 0 || any(cs.xyz != abs_cell) {
            continue;
        }
        let back_r = unpack2x16float(ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].irrad[0].y).y;
        let valid_w = 1.0 - smoothstep(0.25, 0.45, back_r);
        if valid_w <= 1e-4 {
            continue;
        }
        cov_w = cov_w + tri * valid_w;
        let reloc = ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].reloc.xyz;
        let probe_pos = (vec3<f32>(cell) + vec3<f32>(0.5)) * spacing + reloc;
        let to_p = probe_pos - p_bias;
        let dist = length(to_p);
        let dir_p = to_p / max(dist, 1e-4);
        let wrap_w = smoothstep(-0.15, 0.35, dot(dir_p, n));

        let dir_out = -dir_p;
        let dw = dir_out * dir_out;
        let vx_i = select(1u, 0u, dir_out.x > 0.0);
        let vy_i = select(3u, 2u, dir_out.y > 0.0);
        let vz_i = select(5u, 4u, dir_out.z > 0.0);
        let vx = ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].vis[vx_i];
        let vy = ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].vis[vy_i];
        let vz = ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].vis[vz_i];
        let vm = vx * dw.x + vy * dw.y + vz * dw.z;
        let cheb_w = max(ddgi_chebyshev(dist, vm.x, vm.y, var_floor), 0.05);

        let w = tri * valid_w * max(wrap_w, 0.04) * cheb_w;
        var irr: vec3<f32>;
        if dynamic_only {
            let x = ddgi_unpack_rgb(ddgi.dyn_irrad[min(slot, DDGI_NEAR_COUNT - 1u)].faces[ax]);
            let y = ddgi_unpack_rgb(ddgi.dyn_irrad[min(slot, DDGI_NEAR_COUNT - 1u)].faces[ay]);
            let z = ddgi_unpack_rgb(ddgi.dyn_irrad[min(slot, DDGI_NEAR_COUNT - 1u)].faces[az]);
            irr = x * nw.x + y * nw.y + z * nw.z;
        } else {
            let x = ddgi_unpack_rgb(ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].irrad[ax]);
            let y = ddgi_unpack_rgb(ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].irrad[ay]);
            let z = ddgi_unpack_rgb(ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].irrad[az]);
            irr = x * nw.x + y * nw.y + z * nw.z;
        }
        sum_irr = sum_irr + irr * w;
        sum_w = sum_w + w;
    }
    let out_irr = select(vec3<f32>(0.0), (sum_irr / max(sum_w, 1e-4)) * strength, sum_w > 1e-4);
    let valid_cov = smoothstep(0.0, 0.25, cov_w);
    return DdgiCascadeSample(out_irr, edge_fade, valid_cov);
}

fn ddgi_sample(world_pos: vec3<f32>, surf_n: vec3<f32>, view_dir: vec3<f32>, dynamic_only: bool) -> vec4<f32> {
    let flags = ddgi.header.near_origin_flags.w;
    if (flags & 1) == 0 {
        return vec4<f32>(0.0);
    }
    let far_only = (flags & 64) != 0;
    if far_only && dynamic_only {
        return vec4<f32>(0.0);
    }
    let n = safe_normalize(surf_n, vec3<f32>(0.0, 1.0, 0.0));
    var acc_irr = vec3<f32>(0.0);
    var acc_w = 0.0;
    var c0_fade = 0.0;
    let max_steps = select(2u, 1u, far_only || dynamic_only);
    for (var step = 0u; step < max_steps; step++) {
        let is_far = far_only || step == 1u;
        let cs = ddgi_sample_cascade(is_far, world_pos, n, view_dir, dynamic_only && !is_far);
        if step == 0u {
            c0_fade = cs.fade;
            let w0 = cs.fade * cs.valid;
            acc_irr = cs.irr * w0;
            acc_w = w0;
            if is_far || dynamic_only || c0_fade >= 0.999 {
                break;
            }
        } else {
            let w1 = (1.0 - c0_fade) * cs.fade * cs.valid;
            acc_irr = acc_irr + cs.irr * w1;
            acc_w = acc_w + w1;
        }
    }
    let out_irr = select(vec3<f32>(0.0), acc_irr / max(acc_w, 1e-4), acc_w > 1e-4);
    return vec4<f32>(out_irr, clamp(acc_w, 0.0, 1.0));
}

struct RtDirectSample {
    irrad: vec3<f32>,
    dom_packed: vec3<f32>,
    sun1_vis: f32,
    sun2_vis: f32,
    weight: f32,
}

fn rt_direct_sample_full(pixel_xy: vec2<f32>, view_dist: f32) -> RtDirectSample {
    let flags = rt_direct.header.dims_flags.z;
    let dims = max(rt_direct.header.dims_flags.xy, vec2<u32>(1u));
    let vp_origin = rt_direct.header.vp_bounds.xy;
    let tiles_x = (dims.x + 7u) >> 3u;
    var p: vec2<u32>;
    if (flags & 32u) != 0u {
        let rel = vec2<i32>(floor(pixel_xy - vp_origin));
        p = vec2<u32>(clamp(rel, vec2<i32>(0), vec2<i32>(dims) - vec2<i32>(1)));
    } else {
        let vp_size = max(rt_direct.header.vp_bounds.zw, vec2<f32>(1.0));
        let uv = clamp((pixel_xy - vp_origin) / vp_size, vec2<f32>(0.0), vec2<f32>(0.9999));
        let c = vec2<i32>(round(uv * vec2<f32>(dims) - vec2<f32>(0.5)));
        p = vec2<u32>(clamp(c, vec2<i32>(0), vec2<i32>(dims) - vec2<i32>(1)));
    }
    let idx = (((p.y >> 3u) * tiles_x + (p.x >> 3u)) << 6u) | ((p.y & 7u) << 3u) | (p.x & 7u);
    let texel = rt_direct.texels[min(idx, RT_DI_FULL_PIXELS - 1u)];
    let rg = unpack2x16float(texel.x);
    let bw = unpack2x16float(texel.y);
    let dom_s = f32(texel.z >> 24u) * (1.0 / 255.0);
    let dom_vec = unpack4x8snorm(texel.z).xyz * (dom_s * dom_s * 16.0);
    let sun1 = f32((texel.w >> 16u) & 0xffu) * (1.0 / 255.0);
    let sun2 = f32(texel.w >> 24u) * (1.0 / 255.0);
    // Reject full-res prepass texels whose linear depth does not match this
    // fragment (e.g. `Surface::OpaqueAlpha` foliage that writes depth in the
    // main pass without running in the depth prepass), triggering the caller's
    // `weight < 0.05` fitted-lights fallback.
    var w = 1.0;
    if (flags & 32u) != 0u {
        let stored_dist = unpack2x16float(texel.w & 0xffffu).x;
        let inv_d_scale = 1.0 / max(view_dist * 0.07, 0.10);
        let depth_w = select(0.0, exp(-abs(stored_dist - view_dist) * inv_d_scale), stored_dist > 1e-4);
        w = bw.y * depth_w;
    }
    return RtDirectSample(vec3<f32>(rg.x, rg.y, bw.x), dom_vec, sun1, sun2, w);
}

fn rt_di_oct8_decode(packed: u32) -> vec3<f32> {
    let e = unpack4x8snorm(packed).xy;
    var v = vec3<f32>(e.x, e.y, 1.0 - abs(e.x) - abs(e.y));
    if v.z < 0.0 {
        let sx = select(-1.0, 1.0, v.x >= 0.0);
        let sy = select(-1.0, 1.0, v.y >= 0.0);
        let vx = (1.0 - abs(v.y)) * sx;
        let vy = (1.0 - abs(v.x)) * sy;
        v.x = vx;
        v.y = vy;
    }
    return select(vec3<f32>(0.0, 1.0, 0.0), normalize(v), dot(v, v) > 1e-8);
}

fn rt_direct_sample(pixel_xy: vec2<f32>, view_dist: f32, geom_n: vec3<f32>, has_n: bool) -> RtDirectSample {
    if (rt_direct.header.dims_flags.z & 32u) != 0u {
        return rt_direct_sample_full(pixel_xy, view_dist);
    }
    let dims = max(min(rt_direct.header.dims_flags.xy, vec2<u32>(RT_DI_W, RT_DI_H)), vec2<u32>(1u));
    let vp_origin = rt_direct.header.vp_bounds.xy;
    let vp_size = max(rt_direct.header.vp_bounds.zw, vec2<f32>(1.0));
    let uv = clamp((pixel_xy - vp_origin) / vp_size, vec2<f32>(0.0), vec2<f32>(0.9999));
    let coord = uv * vec2<f32>(dims) - vec2<f32>(0.5);
    let base = vec2<i32>(round(coord));
    let tiles_x = (dims.x + 7u) >> 3u;
    let max_p = vec2<i32>(dims) - vec2<i32>(1);

    var acc_irr = vec3<f32>(0.0);
    var acc_dom = vec3<f32>(0.0);
    var acc_sun1 = 0.0;
    var acc_sun2 = 0.0;
    var acc_w = 0.0;
    var best_w = -1.0;
    var best_irr = vec3<f32>(0.0);
    var best_dom = vec3<f32>(0.0);
    var best_s1 = 1.0;
    var best_s2 = 1.0;
    let inv_d_scale = 1.0 / max(view_dist * 0.07, 0.10);

    for (var dy = -1; dy <= 1; dy++) {
        for (var dx = -1; dx <= 1; dx++) {
            let p = vec2<u32>(clamp(base + vec2<i32>(dx, dy), vec2<i32>(0), max_p));
            let tile = (p.y >> 3u) * tiles_x + (p.x >> 3u);
            let idx = (tile << 6u) | ((p.y & 7u) << 3u) | (p.x & 7u);
            let texel = rt_direct.texels[min(idx, RT_DI_PIXELS - 1u)];
            let bz = unpack2x16float(texel.y);
            let tap_depth = bz.y;
            if tap_depth <= 1e-4 {
                continue;
            }
            let rg = unpack2x16float(texel.x);
            let off = vec2<f32>(base + vec2<i32>(dx, dy)) - coord;
            let tap_n = rt_di_oct8_decode(texel.w);
            let nd = max(dot(tap_n, geom_n), 0.0);
            let nd2 = nd * nd;
            let nw = select(1.0, nd2 * nd2 + 0.02, has_n);
            let w = exp(-dot(off, off) * 1.15 - abs(tap_depth - view_dist) * inv_d_scale) * nw;
            let dom_s = f32(texel.z >> 24u) * (1.0 / 255.0);
            let dom_vec = unpack4x8snorm(texel.z).xyz * (dom_s * dom_s * 16.0);
            let sun1 = f32((texel.w >> 16u) & 0xffu) * (1.0 / 255.0);
            let sun2 = f32(texel.w >> 24u) * (1.0 / 255.0);
            let tap_irr = vec3<f32>(rg.x, rg.y, bz.x);
            if w > best_w {
                best_w = w;
                best_irr = tap_irr;
                best_dom = dom_vec;
                best_s1 = sun1;
                best_s2 = sun2;
            }
            acc_irr = acc_irr + tap_irr * w;
            acc_dom = acc_dom + dom_vec * w;
            acc_sun1 = acc_sun1 + sun1 * w;
            acc_sun2 = acc_sun2 + sun2 * w;
            acc_w = acc_w + w;
        }
    }
    if acc_w <= 1e-4 {
        if best_w >= 0.0 {
            return RtDirectSample(best_irr, best_dom, best_s1, best_s2, acc_w);
        }
        return RtDirectSample(vec3<f32>(0.0), vec3<f32>(0.0), 1.0, 1.0, 0.0);
    }
    let inv = 1.0 / acc_w;
    return RtDirectSample(acc_irr * inv, acc_dom * inv, acc_sun1 * inv, acc_sun2 * inv, acc_w);
}
}
