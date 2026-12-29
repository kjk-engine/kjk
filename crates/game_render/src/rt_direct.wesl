// Phase 6 Live ReSTIR DI compute passes (`rt_direct.rs`).
//
// Half-res (960x540) spatiotemporal reservoir resampling over the fitted-lights grid
// (`fitted`) plus 1-spp HW ray-traced visibility for Twin Suns and the resampled light.
// Entry points:
// - `initial_temporal`: RIS streaming candidate selection (up to 24 per-cell lights) +
//   1 visibility ray + motion-vector temporal neighbor validation & combine.
// - `spatial_resolve`: 4-neighbor spatial reuse + final jittered shadow ray for winning
//   light + twin sun visibility rays, writing bilateral-ready `RtDirectGrid`.

import bevy_render::view::View;

enable wgpu_ray_query;

const RT_DI_W: u32 = 960u;
const RT_DI_H: u32 = 540u;
// 8x8 tiled capacity covering 960x544 (120 x 68 tiles x 64 texels/tile).
const RT_DI_PIXELS: u32 = 522240u;
// 8x8 tiled full-res capacity covering 2560x1440 (320 x 180 tiles x 64 texels/tile).
const RT_DI_FULL_PIXELS: u32 = 3686400u;

const FITTED_CELLS: u32 = 648u;
const FITTED_COLOUR_MOST: f32 = 4.0;
const FIGHT_CORE: f32 = 0.45;
const RAY_WALLS: u32 = 3u;
const NONE_LIGHT: u32 = 0xffffffffu;
const SUN_RADIUS: f32 = 100.0;
// Far enough for the shadow of a 60 m spire under a sun 6 degrees up.
const SUN_REACH: f32 = 600.0;
// Upper bound for a reservoir's unbiased contribution weight. The weight is the sum of the
// candidates' target values divided by M times the chosen target value. With N equally bright
// lights it equals N, and a cell lists at most 4,095 lights, so this bound only catches
// numerical blow-ups. The final radiance is clamped separately. Reservoirs store the weight
// as a plain f32, so the bound fits the storage.
const BIG_W_MOST: f32 = 4096.0;

struct RtDirectHeader {
    dims_flags: vec4<u32>,
    vp_bounds: vec4<f32>,
    sun1_dir_on: vec4<f32>,
    sun1_col_sun2: vec4<f32>,
}

// Packed 16-byte ReSTIR DI texel stored in 8x8 tile order:
// Half-res: x = f16(rad.x, rad.y), y = f16(rad.z, lin_depth),
//   z = snorm8(dom_dir.xyz) | unorm8(sqrt(dom_len / 16)) << 24,
//   w = oct8(surf_n) | unorm8(sun1_vis) << 16 | unorm8(sun2_vis) << 24.
// Full-res (flag bit 32): y.hi = f16(upsample_weight), w.lo = f16(prepass_view_dist).
struct RtDirectGrid {
    header: RtDirectHeader,
    texels: array<vec4<u32>, 3686400>,
}

struct RtReservoir {
    light_data: vec4<u32>,
    weights: vec4<f32>,
}

struct RtIrradHistory {
    irrad_hist: vec4<f32>,
    dom_suns: vec4<f32>,
}

struct RtDirectParams {
    header: RtDirectHeader,
    sun2_dir_on: vec4<f32>,
    sun2_col_reset: vec4<f32>,
    tex_dims: vec4<u32>,
    extra: vec4<u32>,
}

@group(0) @binding(0) var<uniform> view: View;
@group(0) @binding(1) var<uniform> di_params: RtDirectParams;
@group(0) @binding(2) var depth_tex: texture_depth_2d;
@group(0) @binding(3) var normal_tex: texture_2d<f32>;
@group(0) @binding(4) var motion_tex: texture_2d<f32>;
@group(0) @binding(5) var scene_rays: acceleration_structure;
@group(0) @binding(6) var<storage, read> fitted: array<vec4<u32>>;
@group(0) @binding(7) var<storage, read> res_prev: array<RtReservoir>;
@group(0) @binding(8) var<storage, read_write> res_temp: array<RtReservoir>;
@group(0) @binding(9) var<storage, read_write> res_next: array<RtReservoir>;
@group(0) @binding(10) var<storage, read_write> out_grid: RtDirectGrid;
@group(0) @binding(11) var<storage, read> irrad_prev: array<RtIrradHistory>;
@group(0) @binding(12) var<storage, read_write> irrad_next: array<RtIrradHistory>;
@group(0) @binding(13) var<storage, read_write> half_grid: array<vec4<u32>, 522240>;

fn sanitize_hdr(c: vec3<f32>) -> vec3<f32> {
    let valid = (c >= vec3<f32>(0.0)) & (c < vec3<f32>(1e20));
    return select(vec3<f32>(0.0), clamp(c, vec3<f32>(0.0), vec3<f32>(60000.0)), valid);
}

fn sanitize_signed(c: vec3<f32>) -> vec3<f32> {
    let valid = (c > vec3<f32>(-1e20)) & (c < vec3<f32>(1e20));
    return select(vec3<f32>(0.0), clamp(c, vec3<f32>(-60000.0), vec3<f32>(60000.0)), valid);
}

fn sanitize_scalar(x: f32, hi: f32) -> f32 {
    return select(0.0, clamp(x, 0.0, hi), x >= 0.0 && x < 1e20);
}

fn active_dims() -> vec2<u32> {
    return max(min(di_params.header.dims_flags.xy, vec2<u32>(RT_DI_W, RT_DI_H)), vec2<u32>(1u));
}

fn luma3(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.299, 0.587, 0.114));
}

fn view_distance(depth: f32) -> f32 {
    let projection = view.clip_from_view;
    if projection[3][3] < 0.5 {
        return projection[3][2] / max(depth, 1e-9);
    }
    return (projection[3][2] - depth) / projection[2][2];
}

fn world_from_screen(frame_uv: vec2<f32>, depth_val: f32) -> vec3<f32> {
    let ndc = vec4<f32>(frame_uv.x * 2.0 - 1.0, 1.0 - frame_uv.y * 2.0, depth_val, 1.0);
    let world_h = view.world_from_clip * ndc;
    let w_sign = select(-1.0, 1.0, world_h.w >= 0.0);
    return world_h.xyz / (max(abs(world_h.w), 1e-6) * w_sign);
}

fn pcg_next(state: ptr<function, u32>) -> f32 {
    let cur = *state;
    *state = cur * 747796405u + 2891336453u;
    let word = ((*state >> ((*state >> 28u) + 4u)) ^ *state) * 277803737u;
    let out = (word >> 22u) ^ word;
    return f32(out & 0xffffffu) / 16777216.0;
}

fn tiled_idx(xy: vec2<u32>, tiles_x: u32) -> u32 {
    let tile = (xy.y >> 3u) * tiles_x + (xy.x >> 3u);
    return min((tile << 6u) | ((xy.y & 7u) << 3u) | (xy.x & 7u), RT_DI_PIXELS - 1u);
}

fn oct8_encode(n: vec3<f32>) -> u32 {
    let s = abs(n.x) + abs(n.y) + abs(n.z);
    var p = n.xy / max(s, 1e-6);
    if n.z < 0.0 {
        let sign_x = select(-1.0, 1.0, p.x >= 0.0);
        let sign_y = select(-1.0, 1.0, p.y >= 0.0);
        p = vec2<f32>((1.0 - abs(p.y)) * sign_x, (1.0 - abs(p.x)) * sign_y);
    }
    return pack4x8snorm(vec4<f32>(clamp(p, vec2<f32>(-1.0), vec2<f32>(1.0)), 0.0, 0.0)) & 0xffffu;
}

fn pack_rt_di_texel(rad: vec3<f32>, lin_depth: f32, dom: vec3<f32>, surf_n: vec3<f32>, sun1: f32, sun2: f32) -> vec4<u32> {
    let r = clamp(rad, vec3<f32>(0.0), vec3<f32>(65000.0));
    let d = clamp(lin_depth, 0.0, 65000.0);
    let w0 = pack2x16float(vec2<f32>(r.x, r.y));
    let w1 = pack2x16float(vec2<f32>(r.z, d));
    let dom_len = length(dom);
    let dom_dir = select(vec3<f32>(0.0), dom / dom_len, dom_len > 1e-6);
    let dom_mag = u32(round(clamp(sqrt(dom_len * 0.0625), 0.0, 1.0) * 255.0));
    let w2 = (pack4x8snorm(vec4<f32>(dom_dir, 0.0)) & 0x00ffffffu) | (dom_mag << 24u);
    let s1 = u32(round(clamp(sun1, 0.0, 1.0) * 255.0));
    let s2 = u32(round(clamp(sun2, 0.0, 1.0) * 255.0));
    let w3 = oct8_encode(surf_n) | (s1 << 16u) | (s2 << 24u);
    return vec4<u32>(w0, w1, w2, w3);
}

fn oct_encode(n: vec3<f32>) -> u32 {
    let s = abs(n.x) + abs(n.y) + abs(n.z);
    var p = n.xy / max(s, 1e-6);
    if n.z < 0.0 {
        let sign_x = select(-1.0, 1.0, p.x >= 0.0);
        let sign_y = select(-1.0, 1.0, p.y >= 0.0);
        p = vec2<f32>((1.0 - abs(p.y)) * sign_x, (1.0 - abs(p.x)) * sign_y);
    }
    return pack2x16snorm(clamp(p, vec2<f32>(-1.0), vec2<f32>(1.0)));
}

fn oct_decode(packed: u32) -> vec3<f32> {
    let e = unpack2x16snorm(packed);
    var v = vec3<f32>(e.x, e.y, 1.0 - abs(e.x) - abs(e.y));
    if v.z < 0.0 {
        let sign_x = select(-1.0, 1.0, v.x >= 0.0);
        let sign_y = select(-1.0, 1.0, v.y >= 0.0);
        let vx = (1.0 - abs(v.y)) * sign_x;
        let vy = (1.0 - abs(v.x)) * sign_y;
        v.x = vx;
        v.y = vy;
    }
    return select(vec3<f32>(0.0, 1.0, 0.0), normalize(v), dot(v, v) > 1e-8);
}

fn fitted_word(at: u32, len_words: u32) -> u32 {
    let max_idx = max(len_words, 1u) - 1u;
    return fitted[min(at / 4u, max_idx)][at % 4u];
}

struct LightEval {
    irrad: vec3<f32>,
    to_dir: vec3<f32>,
    dist: f32,
}

fn eval_fitted_entry(base_word: u32, pos: vec3<f32>, surf_n: vec3<f32>, len_words: u32) -> LightEval {
    let zero = LightEval(vec3<f32>(0.0), vec3<f32>(0.0, 1.0, 0.0), 0.0);
    if base_word == NONE_LIGHT || len_words < 4u || base_word + 1u >= len_words {
        return zero;
    }
    let max_idx = len_words - 1u;
    let place = bitcast<vec4<f32>>(fitted[min(base_word, max_idx)]);
    let away = place.xyz - pos;
    if dot(away, away) >= place.w * place.w {
        return zero;
    }
    let rest = fitted[min(base_word + 1u, max_idx)];
    let radius = bitcast<f32>(rest.y);
    if radius >= SUN_RADIUS && di_params.header.sun1_dir_on.w > 0.5 {
        return zero;
    }
    let way = unpack4x8snorm(rest.z);
    let half = place.w - radius;
    let to_light = away + way.xyz * clamp(-dot(away, way.xyz), -half, half);
    let sq = dot(to_light, to_light);
    let edge = sq / max(radius * radius, 1e-8);
    if edge >= 1.0 {
        return zero;
    }
    let dist = sqrt(max(sq, 1e-8));
    let toward = to_light / dist;
    let ndotl = max(dot(surf_n, toward), 0.0);
    if ndotl <= 1e-4 {
        return zero;
    }
    var cone = 1.0;
    if way.w > 0.0 {
        let dir_out = -dot(unpack4x8snorm(rest.w).xyz, toward);
        cone = 0.33 + 0.67 * smoothstep(way.w - 0.5, way.w + 0.1, dir_out);
    }
    let win = 1.0 - edge * edge;
    let falloff = win * win / (1.0 + edge / (FIGHT_CORE * FIGHT_CORE));
    let col = vec3<f32>(vec3<u32>(rest.x, rest.x >> 10u, rest.x >> 20u) & vec3<u32>(1023u))
            * f32(1u << (2u * (rest.x >> 30u)));
    let scale = FITTED_COLOUR_MOST / 1023.0;
    return LightEval(col * (falloff * ndotl * cone * scale), toward, dist);
}

// The deepest print under the floor's mesh, in metres.
const DEEP_PRINT_M: f32 = 0.45;

// Whether the area has a split bake. Its suns are traced more closely, and
// older bakes keep the look that they were approved with.
fn is_split() -> bool {
    return (di_params.header.dims_flags.z & 128u) != 0u;
}

// Whether a pixel is a plant's (`grass.wesl`). Its normal is that of what lies
// behind it, so a plant is taken to face up, and the suns' rays leave it
// wherever they stand.
fn is_plant(tap: vec2<i32>) -> bool {
    return is_split() && textureLoad(normal_tex, tap, 0i).a < 0.1;
}

// Whether a pixel is a leaf of a crown (`LEAF_MARK` in `crown.wesl`). Its twig
// knows its share of the suns, so no ray leaves it.
fn is_leaf(tap: vec2<i32>) -> bool {
    let mark = textureLoad(normal_tex, tap, 0i);
    return all(mark.rgb > vec3<f32>(0.99)) && mark.a > 0.2 && mark.a < 0.5;
}

// How far from its surface a sun's ray starts, and from where on it meets
// things. A start of 4 cm jumps over the edge of a groove.
// The place of a pixel is less exact far away, and a ray that starts inside its
// own wall leaves a dark patch there, so the start grows with the distance.
fn sun_start(lin_depth: f32, ndotl: f32) -> vec2<f32> {
    let far = vec2<f32>(0.04 + lin_depth * 0.003 + (1.0 - ndotl) * 0.05, max(0.04, lin_depth * 0.0015));
    let near = vec2<f32>(0.001 + lin_depth * (0.0001 + lin_depth * 0.00001), 0.0005);
    return select(far, near, is_split());
}

// How much of the sun that a traced pixel facing `tap_n` found counts for a
// pixel facing `n` beside it. A joint between two stones is thinner than the
// traced pixels, and its side would take the whole sun that only grazes the
// stones. So a pixel takes no more light than a neighbour that faces another
// way.
fn sun_share(tap_n: vec3<f32>, n: vec3<f32>, toward: vec3<f32>) -> f32 {
    let alike = smoothstep(0.6, 0.9, dot(tap_n, n));
    let least = clamp(max(dot(tap_n, toward), 0.0) / max(dot(n, toward), 1e-3), 0.0, 1.0);
    return select(1.0, mix(least, 1.0, alike), is_split());
}

fn trace_vis_jittered(
    origin: vec3<f32>,
    dir: vec3<f32>,
    max_dist: f32,
    t_min: f32,
    end_trim: f32,
    spread_tan: f32,
    u1: f32,
    u2: f32,
) -> f32 {
    let reach = max(max_dist - end_trim, 0.05);
    if reach <= t_min {
        return 1.0;
    }
    let side = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), abs(dir.x) > 0.9);
    let cross_raw = cross(dir, side);
    let across = select(vec3<f32>(0.0, 0.0, 1.0), normalize(cross_raw), dot(cross_raw, cross_raw) > 1e-8);
    let up = cross(across, dir);
    let ang = 6.2831853 * u2;
    let offset = (across * cos(ang) + up * sin(ang)) * (sqrt(max(u1, 0.0)) * spread_tan);
    let ray_raw = dir + offset;
    let ray_dir = select(dir, normalize(ray_raw), dot(ray_raw, ray_raw) > 1e-8);
    var q: ray_query;
    rayQueryInitialize(
        &q,
        scene_rays,
        RayDesc(
            RAY_FLAG_FORCE_OPAQUE | RAY_FLAG_TERMINATE_ON_FIRST_HIT,
            RAY_WALLS,
            t_min,
            reach,
            origin,
            ray_dir,
        ),
    );
    _ = rayQueryProceed(&q);
    let hit = rayQueryGetCommittedIntersection(&q);
    return select(1.0, 0.0, hit.kind != RAY_QUERY_INTERSECTION_NONE);
}

fn vp_tap_of(texel_xy: vec2<u32>, dims: vec2<u32>) -> vec2<i32> {
    let vp_origin = di_params.header.vp_bounds.xy;
    let vp_size = max(di_params.header.vp_bounds.zw, vec2<f32>(1.0));
    let uv = (vec2<f32>(texel_xy) + vec2<f32>(0.5)) / vec2<f32>(dims);
    let px = vec2<i32>(floor(vp_origin + uv * vp_size));
    let tex_max = max(vec2<i32>(di_params.tex_dims.xy), vec2<i32>(1)) - vec2<i32>(1);
    let vp_min = clamp(vec2<i32>(vp_origin), vec2<i32>(0), tex_max);
    let vp_max = clamp(vec2<i32>(vp_origin + vp_size) - vec2<i32>(1), vp_min, tex_max);
    return clamp(px, vp_min, vp_max);
}

fn tap_uv_of(tap: vec2<i32>) -> vec2<f32> {
    let vp_origin = di_params.header.vp_bounds.xy;
    let vp_size = max(di_params.header.vp_bounds.zw, vec2<f32>(1.0));
    return (vec2<f32>(tap) + vec2<f32>(0.5) - vp_origin) / vp_size;
}

fn empty_reservoir() -> RtReservoir {
    return RtReservoir(vec4<u32>(NONE_LIGHT, 0u, 0u, 0u), vec4<f32>(0.0));
}

fn update_reservoir(
    w_sum: ptr<function, f32>,
    chosen: ptr<function, u32>,
    chosen_phat: ptr<function, f32>,
    cand: u32,
    cand_phat: f32,
    weight: f32,
    rnd: f32,
) {
    if weight <= 0.0 || cand == NONE_LIGHT {
        return;
    }
    *w_sum = *w_sum + weight;
    if rnd * (*w_sum) < weight {
        *chosen = cand;
        *chosen_phat = cand_phat;
    }
}

@compute @workgroup_size(8, 8, 1)
fn initial_temporal(@builtin(global_invocation_id) gid: vec3<u32>) {
    let dims = active_dims();
    if gid.x >= dims.x || gid.y >= dims.y {
        return;
    }
    let tiles_x = (dims.x + 7u) >> 3u;
    let idx = tiled_idx(gid.xy, tiles_x);
    let tap = vp_tap_of(gid.xy, dims);
    let depth_val = textureLoad(depth_tex, tap, 0i);
    if depth_val <= 1e-6 || is_leaf(tap) {
        res_temp[min(idx, RT_DI_PIXELS - 1u)] = empty_reservoir();
        return;
    }
    let raw_n = textureLoad(normal_tex, tap, 0i).rgb * 2.0 - vec3<f32>(1.0);
    if dot(raw_n, raw_n) <= 1e-6 {
        res_temp[min(idx, RT_DI_PIXELS - 1u)] = empty_reservoir();
        return;
    }
    let surf_n = normalize(raw_n);
    let tap_uv = tap_uv_of(tap);
    let world_pos = world_from_screen(tap_uv, depth_val);
    let lin_depth = view_distance(depth_val);

    var rng = (gid.x * 1973u + gid.y * 9277u + di_params.header.dims_flags.w * 26699u) | 1u;
    var w_sum = 0.0;
    var chosen = NONE_LIGHT;
    var chosen_phat = 0.0;
    var chosen_to_dir = vec3<f32>(0.0, 1.0, 0.0);
    var chosen_dist = 0.0;
    var m_count = 0u;

    let len_words = arrayLength(&fitted);
    if len_words >= 4u {
        let head = fitted[min(0u, len_words - 1u)];
        if head.x > 0u && head.y > 0u {
            let grid_frame = bitcast<vec4<f32>>(fitted[min(1u, len_words - 1u)]);
            let cell = floor((world_pos.xz - grid_frame.xy) * grid_frame.z);
            if cell.x >= 0.0 && cell.y >= 0.0 && cell.x < f32(head.x) && cell.y < f32(head.y) {
                let listed = fitted_word(FITTED_CELLS + u32(cell.y) * head.x + u32(cell.x), len_words);
                let count = listed & 0xfffu;
                if count > 0u {
                    let first = head.z + 2u * (listed >> 12u);
                    let eval_n = min(count, 24u);
                    // Stratified sampling: the cell's lights are split into eval_n equal strata,
                    // and one jitter per pixel and frame picks a light in each. Every light is
                    // then picked with the same chance, eval_n / count, so each candidate's
                    // weight is its target value times count / eval_n.
                    let stride = f32(count) / f32(eval_n);
                    let offset = pcg_next(&rng);
                    let source_pdf = stride;
                    for (var i = 0u; i < eval_n; i++) {
                        let e_idx = min(u32((f32(i) + offset) * stride), count - 1u);
                        let bw = first + 2u * e_idx;
                        let ev = eval_fitted_entry(bw, world_pos, surf_n, len_words);
                        let phat = luma3(ev.irrad);
                        let w = phat * source_pdf;
                        let prev_chosen = chosen;
                        update_reservoir(&w_sum, &chosen, &chosen_phat, bw, phat, w, pcg_next(&rng));
                        if chosen == bw && (prev_chosen != bw || chosen_dist == 0.0) {
                            chosen_to_dir = ev.to_dir;
                            chosen_dist = ev.dist;
                        }
                    }
                    m_count = 1u;
                }
            }
        }
    }

    var vis = 1.0;
    if chosen != NONE_LIGHT && chosen_phat > 1e-4 {
        let l_ndotl = max(dot(surf_n, chosen_to_dir), 0.0);
        let l_bias = 0.035 + lin_depth * 0.002 + (1.0 - l_ndotl) * 0.035;
        let l_origin = world_pos + surf_n * l_bias;
        let l_tmin = max(0.03, lin_depth * 0.0012);
        let source_tan = min(0.38 / max(chosen_dist, 0.45), 0.50);
        let traced_vis = trace_vis_jittered(l_origin, chosen_to_dir, min(chosen_dist, 36.0), l_tmin, 0.35, source_tan, pcg_next(&rng), pcg_next(&rng));
        // Match `detail_bake/gpu.wgsl` `near_lamp`: forgive blockers within 0.5..1.0 m of tight housings.
        let near_v = 1.0 - smoothstep(0.5, 1.0, chosen_dist);
        vis = max(traced_vis, near_v);
        if vis < 0.5 {
            chosen_phat = 0.0;
            w_sum = 0.0;
        }
    }

    var big_w = select(0.0, w_sum / max(chosen_phat * f32(max(m_count, 1u)), 1e-6), chosen != NONE_LIGHT && chosen_phat > 1e-5);
    big_w = min(big_w, BIG_W_MOST);
    var m_total = m_count;
    var comb_wsum = chosen_phat * big_w * f32(m_total);

    // Temporal reprojection & reservoir combine.
    if di_params.tex_dims.z == 0u {
        let motion = textureLoad(motion_tex, tap, 0i).xy;
        let prev_uv = tap_uv - motion;
        if prev_uv.x >= 0.0 && prev_uv.x < 1.0 && prev_uv.y >= 0.0 && prev_uv.y < 1.0 {
            let pxy = vec2<u32>(
                min(u32(prev_uv.x * f32(dims.x)), dims.x - 1u),
                min(u32(prev_uv.y * f32(dims.y)), dims.y - 1u),
            );
            let prev_idx = tiled_idx(pxy, tiles_x);
            let prev = res_prev[min(prev_idx, RT_DI_PIXELS - 1u)];
            if prev.light_data.x != NONE_LIGHT && prev.light_data.y > 0u {
                let prev_depth = bitcast<f32>(prev.light_data.w);
                let prev_n = oct_decode(prev.light_data.z);
                if abs(prev_depth - lin_depth) <= max(lin_depth * 0.08, 0.12) && dot(prev_n, surf_n) > 0.85 {
                    let prev_m = min(prev.light_data.y, 16u);
                    let prev_ev = eval_fitted_entry(prev.light_data.x, world_pos, surf_n, len_words);
                    let prev_phat = luma3(prev_ev.irrad) * prev.weights.w;
                    let w_prev = prev_phat * min(prev.weights.y, BIG_W_MOST) * f32(prev_m);
                    update_reservoir(&comb_wsum, &chosen, &chosen_phat, prev.light_data.x, prev_phat, w_prev, pcg_next(&rng));
                    m_total = m_total + prev_m;
                    if chosen == prev.light_data.x {
                        vis = prev.weights.w;
                    }
                    big_w = select(0.0, comb_wsum / max(chosen_phat * f32(max(m_total, 1u)), 1e-6), chosen != NONE_LIGHT && chosen_phat > 1e-5);
                    big_w = min(big_w, BIG_W_MOST);
                }
            }
        }
    }

    res_temp[min(idx, RT_DI_PIXELS - 1u)] = RtReservoir(
        vec4<u32>(chosen, min(m_total, 16u), oct_encode(surf_n), bitcast<u32>(lin_depth)),
        vec4<f32>(
            sanitize_scalar(comb_wsum, 60000.0),
            sanitize_scalar(big_w, BIG_W_MOST),
            sanitize_scalar(chosen_phat, 60000.0),
            sanitize_scalar(vis, 1.0),
        ),
    );
}

// How much of a sun reaches the other side of a thin skin (`[built.through]`)
// whose near side at `pos` looks away from it. The rays start past the skin's
// far face, which lies up to 3 cm behind the near one.
fn far_side_vis(pos: vec3<f32>, surf_n: vec3<f32>, dir: vec3<f32>, lin_depth: f32, rng: ptr<function, u32>) -> f32 {
    let origin = pos - surf_n * (0.05 + lin_depth * 0.003);
    let t_min = max(0.02, lin_depth * 0.0015);
    let u1 = pcg_next(rng);
    let u2 = pcg_next(rng);
    let v0 = trace_vis_jittered(origin, dir, SUN_REACH, t_min, 0.0, 0.02, u1, u2);
    let v1 = trace_vis_jittered(origin, dir, SUN_REACH, t_min, 0.0, 0.02, 1.0 - u1, fract(u2 + 0.5));
    return 0.5 * (v0 + v1);
}

@compute @workgroup_size(8, 8, 1)
fn spatial_resolve(@builtin(global_invocation_id) gid: vec3<u32>) {
    let dims = active_dims();
    if gid.x >= dims.x || gid.y >= dims.y {
        return;
    }
    let full_up = di_params.extra.z != 0u;
    if gid.x == 0u && gid.y == 0u && !full_up {
        out_grid.header = di_params.header;
    }
    let tiles_x = (dims.x + 7u) >> 3u;
    let idx = tiled_idx(gid.xy, tiles_x);
    let tap = vp_tap_of(gid.xy, dims);
    let depth_val = textureLoad(depth_tex, tap, 0i);
    if depth_val <= 1e-6 || is_leaf(tap) {
        res_next[min(idx, RT_DI_PIXELS - 1u)] = empty_reservoir();
        irrad_next[min(idx, RT_DI_PIXELS - 1u)] = RtIrradHistory(vec4<f32>(0.0), vec4<f32>(0.0));
        if full_up {
            half_grid[min(idx, RT_DI_PIXELS - 1u)] = vec4<u32>(0u);
        } else {
            out_grid.texels[min(idx, RT_DI_FULL_PIXELS - 1u)] = vec4<u32>(0u);
        }
        return;
    }
    let center = res_temp[min(idx, RT_DI_PIXELS - 1u)];
    let tap_uv = tap_uv_of(tap);
    let lin_depth = view_distance(depth_val);
    let world_pos = world_from_screen(tap_uv, depth_val);
    let raw_n = textureLoad(normal_tex, tap, 0i).rgb * 2.0 - vec3<f32>(1.0);
    let plant = is_plant(tap);
    let has_n = dot(raw_n, raw_n) > 1e-6 || plant;
    let surf_n = select(vec3<f32>(0.0, 1.0, 0.0), normalize(raw_n), has_n && !plant);

    var rng = (gid.x * 3181u + gid.y * 7919u + di_params.header.dims_flags.w * 48611u) | 1u;
    let len_words = arrayLength(&fitted);

    var chosen = center.light_data.x;
    var chosen_phat = center.weights.z;
    var m_total = center.light_data.y;
    var w_sum = chosen_phat * min(center.weights.y, BIG_W_MOST) * f32(m_total);
    var vis = center.weights.w;

    for (var s = 0u; s < 4u; s++) {
        let ang = pcg_next(&rng) * 6.2831853;
        let rad = 1.5 + pcg_next(&rng) * 4.5;
        let off = vec2<i32>(i32(round(cos(ang) * rad)), i32(round(sin(ang) * rad)));
        let nxy = clamp(vec2<i32>(gid.xy) + off, vec2<i32>(0), vec2<i32>(dims) - vec2<i32>(1));
        let n_idx = tiled_idx(vec2<u32>(nxy), tiles_x);
        let nb = res_temp[min(n_idx, RT_DI_PIXELS - 1u)];
        if nb.light_data.x == NONE_LIGHT || nb.light_data.y == 0u {
            continue;
        }
        let nb_depth = bitcast<f32>(nb.light_data.w);
        let nb_n = oct_decode(nb.light_data.z);
        if abs(nb_depth - lin_depth) > max(lin_depth * 0.05, 0.08) || dot(nb_n, surf_n) < 0.92 {
            continue;
        }
        let nb_m = min(nb.light_data.y, 12u);
        let nb_ev = eval_fitted_entry(nb.light_data.x, world_pos, surf_n, len_words);
        let nb_phat = luma3(nb_ev.irrad) * nb.weights.w;
        let nb_w = nb_phat * min(nb.weights.y, BIG_W_MOST) * f32(nb_m);
        update_reservoir(&w_sum, &chosen, &chosen_phat, nb.light_data.x, nb_phat, nb_w, pcg_next(&rng));
        m_total = m_total + nb_m;
        if chosen == nb.light_data.x {
            vis = nb.weights.w;
        }
    }

    var big_w = select(0.0, w_sum / max(chosen_phat * f32(max(m_total, 1u)), 1e-6), chosen != NONE_LIGHT && chosen_phat > 1e-5);
    big_w = min(big_w, BIG_W_MOST);

    var direct_rad = vec3<f32>(0.0);
    var dom_vec = vec3<f32>(0.0);
    var dom_w = 0.0;

    if chosen != NONE_LIGHT && big_w > 1e-5 {
        let ev = eval_fitted_entry(chosen, world_pos, surf_n, len_words);
        let ev_lum = luma3(ev.irrad);
        if ev_lum > 1e-5 {
            let l_ndotl = max(dot(surf_n, ev.to_dir), 0.0);
            let l_bias = 0.035 + lin_depth * 0.002 + (1.0 - l_ndotl) * 0.035;
            let l_origin = world_pos + surf_n * l_bias;
            let l_tmin = max(0.03, lin_depth * 0.0012);
            let source_tan = min(0.14 / max(ev.dist, 0.50), 0.22);
            let u1 = pcg_next(&rng);
            let u2 = pcg_next(&rng);
            let v0 = trace_vis_jittered(l_origin, ev.to_dir, min(ev.dist, 36.0), l_tmin, 0.35, source_tan, u1, u2);
            let v1 = trace_vis_jittered(l_origin, ev.to_dir, min(ev.dist, 36.0), l_tmin, 0.35, source_tan, 1.0 - u1, fract(u2 + 0.5));
            let near_v = 1.0 - smoothstep(0.5, 1.0, ev.dist);
            let vis_cur = max(0.5 * (v0 + v1), near_v);
            if chosen == center.light_data.x && center.light_data.y > 0u {
                vis = mix(center.weights.w, vis_cur, 0.35);
            } else {
                vis = vis_cur;
            }
            let eff_w = min(ev.irrad * (big_w * vis), vec3<f32>(16.0));
            direct_rad = direct_rad + eff_w;
            let l_w = luma3(eff_w);
            dom_vec = dom_vec + ev.to_dir * l_w;
            dom_w = dom_w + l_w;
        }
    }

    res_next[min(idx, RT_DI_PIXELS - 1u)] = RtReservoir(
        vec4<u32>(chosen, min(m_total, 16u), oct_encode(surf_n), bitcast<u32>(lin_depth)),
        vec4<f32>(
            sanitize_scalar(w_sum, 60000.0),
            sanitize_scalar(big_w, BIG_W_MOST),
            sanitize_scalar(chosen_phat, 60000.0),
            sanitize_scalar(vis, 1.0),
        ),
    );

    // Evaluate Twin Suns visibility with 2 opposed stratified HW RT shadow rays each.
    // Sun radiance is added at full resolution in `odyssey.wesl` so per-room lamp
    // scaling never alters sun brightness.
    // The floor's mesh lies over the sand in a deep print (`SAND_DEEP` in
    // `odyssey_prepass.wesl`), so the suns' rays start past it. The sand's own
    // trace shades the print's walls.
    let sunk = select(0.0, DEEP_PRINT_M, abs(textureLoad(normal_tex, tap, 0i).a - 2.0 / 3.0) < 0.1);
    let thin_skins = (di_params.header.dims_flags.z & 64u) != 0u;
    var sun1_vis = 1.0;
    if di_params.header.sun1_dir_on.w > 0.5 && has_n {
        let s1_dir = di_params.header.sun1_dir_on.xyz;
        let ndotl = select(max(dot(surf_n, s1_dir), 0.0), 1.0, plant);
        if ndotl > 1e-3 {
            let start = sun_start(lin_depth, ndotl);
            let sun_origin = world_pos + surf_n * start.x;
            let sun_tmin = max(start.y, sunk / max(s1_dir.y, 0.05));
            let s1_u1 = pcg_next(&rng);
            let s1_u2 = pcg_next(&rng);
            let s1_v0 = trace_vis_jittered(sun_origin, s1_dir, SUN_REACH, sun_tmin, 0.0, 0.008, s1_u1, s1_u2);
            let s1_v1 = trace_vis_jittered(sun_origin, s1_dir, SUN_REACH, sun_tmin, 0.0, 0.008, 1.0 - s1_u1, fract(s1_u2 + 0.5));
            sun1_vis = 0.5 * (s1_v0 + s1_v1);
        } else if thin_skins {
            sun1_vis = far_side_vis(world_pos, surf_n, s1_dir, lin_depth, &rng);
        } else {
            sun1_vis = 0.0;
        }
    }

    var sun2_vis = 1.0;
    if di_params.sun2_dir_on.w > 0.5 && has_n {
        let s2_dir = di_params.sun2_dir_on.xyz;
        let ndotl = select(max(dot(surf_n, s2_dir), 0.0), 1.0, plant);
        if ndotl > 1e-3 {
            let start = sun_start(lin_depth, ndotl);
            let sun_origin = world_pos + surf_n * start.x;
            let sun_tmin = max(start.y, sunk / max(s2_dir.y, 0.05));
            let s2_u1 = pcg_next(&rng);
            let s2_u2 = pcg_next(&rng);
            let s2_v0 = trace_vis_jittered(sun_origin, s2_dir, SUN_REACH, sun_tmin, 0.0, 0.008, s2_u1, s2_u2);
            let s2_v1 = trace_vis_jittered(sun_origin, s2_dir, SUN_REACH, sun_tmin, 0.0, 0.008, 1.0 - s2_u1, fract(s2_u2 + 0.5));
            sun2_vis = 0.5 * (s2_v0 + s2_v1);
        } else if thin_skins {
            sun2_vis = far_side_vis(world_pos, surf_n, s2_dir, lin_depth, &rng);
        } else {
            sun2_vis = 0.0;
        }
    }

    let dom_dir = select(surf_n, normalize(dom_vec), dot(dom_vec, dom_vec) > 1e-6);
    let dom_cur = sanitize_signed(dom_dir * min(dom_w, 16.0));
    let rad_cur = sanitize_hdr(min(direct_rad, vec3<f32>(16.0)));

    // Reprojected temporal radiance accumulation (2x2 depth + normal weighted bilinear tap)
    // eliminates half-res ReSTIR film grain on walls without altering reservoir weights.
    var acc_rad = rad_cur;
    var acc_dom = dom_cur;
    var acc_sun1 = sanitize_scalar(sun1_vis, 1.0);
    var acc_sun2 = sanitize_scalar(sun2_vis, 1.0);
    var hist_len = 1.0;

    if di_params.tex_dims.z == 0u {
        let motion = textureLoad(motion_tex, tap, 0i).xy;
        let prev_uv = tap_uv - motion;
        if prev_uv.x >= 0.0 && prev_uv.x < 1.0 && prev_uv.y >= 0.0 && prev_uv.y < 1.0 {
            let pcoord = prev_uv * vec2<f32>(dims) - vec2<f32>(0.5);
            let pbase = vec2<i32>(floor(pcoord));
            let pfrac = clamp(pcoord - vec2<f32>(pbase), vec2<f32>(0.0), vec2<f32>(1.0));
            var h_rad = vec3<f32>(0.0);
            var h_dom = vec3<f32>(0.0);
            var h_sun1 = 0.0;
            var h_sun2 = 0.0;
            var h_len = 0.0;
            var h_w = 0.0;
            let depth_tol = max(lin_depth * 0.06, 0.10);
            for (var hy = 0; hy <= 1; hy++) {
                for (var hx = 0; hx <= 1; hx++) {
                    let pc = pbase + vec2<i32>(hx, hy);
                    if pc.x < 0 || pc.y < 0 || pc.x >= i32(dims.x) || pc.y >= i32(dims.y) {
                        continue;
                    }
                    let pidx = tiled_idx(vec2<u32>(pc), tiles_x);
                    let p_res = res_prev[min(pidx, RT_DI_PIXELS - 1u)];
                    let p_hist = irrad_prev[min(pidx, RT_DI_PIXELS - 1u)];
                    if p_hist.irrad_hist.w <= 0.0 {
                        continue;
                    }
                    let p_depth = bitcast<f32>(p_res.light_data.w);
                    let p_n = oct_decode(p_res.light_data.z);
                    if abs(p_depth - lin_depth) > depth_tol || dot(p_n, surf_n) < 0.90 {
                        continue;
                    }
                    let bw = select(1.0 - pfrac.x, pfrac.x, hx == 1) * select(1.0 - pfrac.y, pfrac.y, hy == 1);
                    let packed_suns = unpack2x16unorm(bitcast<u32>(p_hist.dom_suns.w));
                    h_rad = h_rad + p_hist.irrad_hist.rgb * bw;
                    h_dom = h_dom + p_hist.dom_suns.xyz * bw;
                    h_sun1 = h_sun1 + packed_suns.x * bw;
                    h_sun2 = h_sun2 + packed_suns.y * bw;
                    h_len = h_len + p_hist.irrad_hist.w * bw;
                    h_w = h_w + bw;
                }
            }
            if h_w > 0.05 {
                let inv_h = 1.0 / h_w;
                let prev_rad = h_rad * inv_h;
                let prev_dom = h_dom * inv_h;
                let prev_sun1 = h_sun1 * inv_h;
                let prev_sun2 = h_sun2 * inv_h;
                hist_len = min(h_len * inv_h + 1.0, 14.0);
                let alpha = max(1.0 / hist_len, 0.08);
                // Soft firefly guard: cap single-frame sample spikes relative to established history
                // while still letting genuine bright highlights converge cleanly.
                let prev_lum = luma3(prev_rad);
                let cur_lum = luma3(rad_cur);
                let rad_clamped = select(
                    rad_cur,
                    rad_cur * ((prev_lum * 3.5 + 0.15) / max(cur_lum, 1e-4)),
                    hist_len > 4.0 && cur_lum > prev_lum * 3.5 + 0.15,
                );
                acc_rad = mix(prev_rad, rad_clamped, alpha);
                acc_dom = mix(prev_dom, dom_cur, alpha);
                acc_sun1 = mix(prev_sun1, acc_sun1, max(alpha, 0.18));
                acc_sun2 = mix(prev_sun2, acc_sun2, max(alpha, 0.18));
            }
        }
    }

    let suns_packed = bitcast<f32>(pack2x16unorm(vec2<f32>(acc_sun1, acc_sun2)));
    let clean_rad = sanitize_hdr(acc_rad);
    let clean_dom = sanitize_signed(acc_dom);
    irrad_next[min(idx, RT_DI_PIXELS - 1u)] = RtIrradHistory(
        vec4<f32>(clean_rad, hist_len),
        vec4<f32>(clean_dom, suns_packed),
    );
    let packed_texel = pack_rt_di_texel(
        clean_rad,
        sanitize_scalar(lin_depth, 60000.0),
        clean_dom,
        surf_n,
        sanitize_scalar(acc_sun1, 1.0),
        sanitize_scalar(acc_sun2, 1.0),
    );
    if full_up {
        half_grid[min(idx, RT_DI_PIXELS - 1u)] = packed_texel;
    } else {
        out_grid.texels[min(idx, RT_DI_FULL_PIXELS - 1u)] = packed_texel;
    }
}

var<workgroup> sh_irr_depth: array<vec4<f32>, 49>;
var<workgroup> sh_dom_s1: array<vec4<f32>, 49>;
var<workgroup> sh_n_s2: array<vec4<f32>, 49>;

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

fn pack_rt_di_full(
    irrad: vec3<f32>,
    weight: f32,
    view_dist: f32,
    dom_vec: vec3<f32>,
    sun1_vis: f32,
    sun2_vis: f32,
) -> vec4<u32> {
    let r = clamp(irrad, vec3<f32>(0.0), vec3<f32>(65000.0));
    let dom_len = length(dom_vec);
    let dom_dir = select(vec3<f32>(0.0), dom_vec / max(dom_len, 1e-6), dom_len > 1e-6);
    let dom_s = u32(round(sqrt(clamp(dom_len, 0.0, 16.0) / 16.0) * 255.0));
    let dom_xyz = pack4x8snorm(vec4<f32>(dom_dir, 0.0)) & 0x00ffffffu;
    let depth_f16 = pack2x16float(vec2<f32>(sanitize_scalar(view_dist, 65000.0), 0.0)) & 0xffffu;
    let s1 = u32(round(clamp(sun1_vis, 0.0, 1.0) * 255.0));
    let s2 = u32(round(clamp(sun2_vis, 0.0, 1.0) * 255.0));
    return vec4<u32>(
        pack2x16float(vec2<f32>(r.x, r.y)),
        pack2x16float(vec2<f32>(r.z, sanitize_scalar(weight, 65000.0))),
        dom_xyz | (dom_s << 24u),
        depth_f16 | (s1 << 16u) | (s2 << 24u),
    );
}

// Full-resolution 3x3 bilateral upsample of `half_grid` using a 7x7 LDS halo
// (`49` decoded half-res texels shared by all 64 pixels in an 8x8 workgroup).
@compute @workgroup_size(8, 8, 1)
fn upsample_full(
    @builtin(global_invocation_id) gid: vec3<u32>,
    @builtin(workgroup_id) wid: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>,
) {
    let vp_dims = di_params.extra.xy;
    let half_dims = active_dims();
    let half_tiles_x = (half_dims.x + 7u) >> 3u;
    let half_max = vec2<i32>(half_dims) - vec2<i32>(1);
    let vp_origin = di_params.header.vp_bounds.xy;
    let vp_size = max(di_params.header.vp_bounds.zw, vec2<f32>(1.0));

    let uv_min = clamp((vec2<f32>(wid.xy * 8u) + vec2<f32>(0.5)) / vp_size, vec2<f32>(0.0), vec2<f32>(0.9999));
    let tile_origin = vec2<i32>(round(uv_min * vec2<f32>(half_dims) - vec2<f32>(0.5))) - vec2<i32>(1);

    let lid_linear = lid.y * 8u + lid.x;
    if lid_linear < 49u {
        let lx = i32(lid_linear % 7u);
        let ly = i32(lid_linear / 7u);
        let hp = vec2<u32>(clamp(tile_origin + vec2<i32>(lx, ly), vec2<i32>(0), half_max));
        let hidx = tiled_idx(hp, half_tiles_x);
        let texel = half_grid[min(hidx, RT_DI_PIXELS - 1u)];
        let rg = unpack2x16float(texel.x);
        let bz = unpack2x16float(texel.y);
        let dom_s = f32(texel.z >> 24u) * (1.0 / 255.0);
        let dom_vec = unpack4x8snorm(texel.z).xyz * (dom_s * dom_s * 16.0);
        let tap_n = rt_di_oct8_decode(texel.w);
        let sun1 = f32((texel.w >> 16u) & 0xffu) * (1.0 / 255.0);
        let sun2 = f32(texel.w >> 24u) * (1.0 / 255.0);
        sh_irr_depth[lid_linear] = vec4<f32>(rg.x, rg.y, bz.x, bz.y);
        sh_dom_s1[lid_linear] = vec4<f32>(dom_vec, sun1);
        sh_n_s2[lid_linear] = vec4<f32>(tap_n, sun2);
    }
    workgroupBarrier();

    if gid.x >= vp_dims.x || gid.y >= vp_dims.y {
        return;
    }
    if gid.x == 0u && gid.y == 0u {
        out_grid.header = RtDirectHeader(
            vec4<u32>(vp_dims.x, vp_dims.y, di_params.header.dims_flags.z | 32u, di_params.header.dims_flags.w),
            di_params.header.vp_bounds,
            di_params.header.sun1_dir_on,
            di_params.header.sun1_col_sun2,
        );
    }
    let full_tiles_x = (vp_dims.x + 7u) >> 3u;
    let full_idx = (((gid.y >> 3u) * full_tiles_x + (gid.x >> 3u)) << 6u) | ((gid.y & 7u) << 3u) | (gid.x & 7u);

    let tex_max = max(vec2<i32>(di_params.tex_dims.xy), vec2<i32>(1)) - vec2<i32>(1);
    let tap = clamp(vec2<i32>(vp_origin) + vec2<i32>(gid.xy), vec2<i32>(0), tex_max);
    let depth_val = textureLoad(depth_tex, tap, 0i);
    if depth_val <= 1e-6 || is_leaf(tap) {
        out_grid.texels[min(full_idx, RT_DI_FULL_PIXELS - 1u)] = vec4<u32>(0u, 0u, 0u, 0xffff0000u);
        return;
    }
    let view_dist = view_distance(depth_val);
    let raw_n = textureLoad(normal_tex, tap, 0i).rgb * 2.0 - vec3<f32>(1.0);
    let plant = is_plant(tap);
    let has_n = dot(raw_n, raw_n) > 1e-6 || plant;
    let geom_n = select(vec3<f32>(0.0, 1.0, 0.0), normalize(raw_n), has_n && !plant);

    let uv = clamp((vec2<f32>(gid.xy) + vec2<f32>(0.5)) / vp_size, vec2<f32>(0.0), vec2<f32>(0.9999));
    let coord = uv * vec2<f32>(half_dims) - vec2<f32>(0.5);
    let base = vec2<i32>(round(coord));
    let rel_base = base - tile_origin;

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
            let lp = clamp(rel_base + vec2<i32>(dx, dy), vec2<i32>(0), vec2<i32>(6));
            let lidx = u32(lp.y * 7 + lp.x);
            let irr_d = sh_irr_depth[lidx];
            let tap_depth = irr_d.w;
            if tap_depth <= 1e-4 {
                continue;
            }
            let dom_s1 = sh_dom_s1[lidx];
            let n_s2 = sh_n_s2[lidx];
            let off = vec2<f32>(base + vec2<i32>(dx, dy)) - coord;
            let nd = max(dot(n_s2.xyz, geom_n), 0.0);
            let nd2 = nd * nd;
            let nw = select(1.0, nd2 * nd2 + 0.02, has_n);
            let w = exp(-dot(off, off) * 1.15 - abs(tap_depth - view_dist) * inv_d_scale) * nw;
            let s1 = dom_s1.w * sun_share(n_s2.xyz, geom_n, di_params.header.sun1_dir_on.xyz);
            let s2 = n_s2.w * sun_share(n_s2.xyz, geom_n, di_params.sun2_dir_on.xyz);
            if w > best_w {
                best_w = w;
                best_irr = irr_d.xyz;
                best_dom = dom_s1.xyz;
                best_s1 = s1;
                best_s2 = s2;
            }
            acc_irr = acc_irr + irr_d.xyz * w;
            acc_dom = acc_dom + dom_s1.xyz * w;
            acc_sun1 = acc_sun1 + s1 * w;
            acc_sun2 = acc_sun2 + s2 * w;
            acc_w = acc_w + w;
        }
    }

    var out_irr = vec3<f32>(0.0);
    var out_dom = vec3<f32>(0.0);
    var out_s1 = 1.0;
    var out_s2 = 1.0;
    if acc_w > 1e-4 {
        let inv = 1.0 / acc_w;
        out_irr = acc_irr * inv;
        out_dom = acc_dom * inv;
        out_s1 = acc_sun1 * inv;
        out_s2 = acc_sun2 * inv;
    } else if best_w >= 0.0 {
        out_irr = best_irr;
        out_dom = best_dom;
        out_s1 = best_s1;
        out_s2 = best_s2;
    }
    out_grid.texels[min(full_idx, RT_DI_FULL_PIXELS - 1u)] = pack_rt_di_full(
        out_irr,
        acc_w,
        view_dist,
        out_dom,
        out_s1,
        out_s2,
    );
}
