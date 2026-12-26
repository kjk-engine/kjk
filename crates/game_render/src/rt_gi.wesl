// Phase 6 Live Diffuse Global Illumination (2-Cascade Clipmap DDGI) compute pass (`rt_gi.rs`).
//
// Pass 1 (`update_far`): 2,048 workgroups x 2 probes/wg = 4,096 probes
//   (16x16x16 @ [8.0, 4.0, 8.0] m = 128x64x128 m span), 4-frame pair-aligned stagger and
//   16-frame sleep for invalid/occluded probes (`vis[0].w >= 0.45`).
// Pass 2 (`update_near`): 1,024 workgroups x 2 probes/wg = 2,048 probes
//   (16x8x16 @ [2.25, 2.0, 2.25] m = 36x16x36 m span), seeds newly scrolled probes from C1,
//   evaluates CPU-bounded dynamic combat bounce, and reads C1 for multi-bounce fallback.
//
// Both cascades trace 32 Fibonacci-sphere rays/probe against static geometry (rooms, placeables,
// doors; characters excluded via `RAY_STATIC = 6u`) with unified `max_ray_dist` (40 m) and
// `sun_reach` (42 m), and clamp Chebyshev moment distances per cascade to preserve occlusion.

enable wgpu_ray_query;

const DDGI_NEAR_DIM_X: u32 = 16u;
const DDGI_NEAR_DIM_Y: u32 = 8u;
const DDGI_NEAR_DIM_Z: u32 = 16u;
const DDGI_NEAR_COUNT: u32 = 2048u;

const DDGI_FAR_DIM_X: u32 = 16u;
const DDGI_FAR_DIM_Y: u32 = 16u;
const DDGI_FAR_DIM_Z: u32 = 16u;
const DDGI_FAR_COUNT: u32 = 4096u;
const DDGI_FAR_BASE: u32 = 2048u;
const DDGI_TOTAL_COUNT: u32 = 6144u;

const RAYS_PER_PROBE: u32 = 32u;

const MAX_LIGHTS: u32 = 32u;
const LIGHT_COMBAT: u32 = 1u;
const VIS_ROOMS: u32 = 128u;
const FITTED_SCALES: u32 = 520u;
const FITTED_CELLS: u32 = 648u;
const FITTED_COLOUR_MOST: f32 = 4.0;
const FIGHT_CORE: f32 = 0.45;
// Rooms (bit 1) + placeables/doors (bit 2), excluding characters (bit 0 only).
const RAY_STATIC: u32 = 6u;
const RAY_ROOM: u32 = 0x40000u;
const NO_ROOM: u32 = 255u;
const GOLDEN_ANGLE: f32 = 2.39996323;

struct DdgiHeader {
    near_origin_flags: vec4<i32>,
    near_spacing_frame: vec4<f32>,
    far_origin_unused: vec4<i32>,
    far_spacing_maxd: vec4<f32>,
    cam_center: vec4<f32>,
    sky_ambient: vec4<f32>,
    bounce_params: vec4<f32>,
    far_params: vec4<f32>,
    origin_blocks: vec4<i32>,
}

struct DdgiProbe {
    cell_state: vec4<i32>,
    reloc: vec4<f32>,
    vis: array<vec2<f32>, 6>,
    irrad: array<vec2<u32>, 6>,
}

struct DdgiDyn {
    faces: array<vec2<u32>, 6>,
}

struct DdgiVolume {
    header: DdgiHeader,
    probes: array<DdgiProbe, 6144>,
    dyn_irrad: array<DdgiDyn, 2048>,
}

fn ddgi_pack_rgb(rgb: vec3<f32>, aux: f32) -> vec2<u32> {
    let c = clamp(rgb, vec3<f32>(0.0), vec3<f32>(65000.0));
    let a = clamp(aux, -65000.0, 65000.0);
    return vec2<u32>(
        pack2x16float(vec2<f32>(c.x, c.y)),
        pack2x16float(vec2<f32>(c.z, a)),
    );
}

fn ddgi_unpack_rgb(p: vec2<u32>) -> vec3<f32> {
    let rg = unpack2x16float(p.x);
    let ba = unpack2x16float(p.y);
    return vec3<f32>(rg.x, rg.y, ba.x);
}

fn ddgi_unpack_aux(p: vec2<u32>) -> f32 {
    return unpack2x16float(p.y).y;
}

struct RtGiParams {
    header: DdgiHeader,
    sun1_dir_on: vec4<f32>,
    sun1_col: vec4<f32>,
    sun2_dir_on: vec4<f32>,
    sun2_col: vec4<f32>,
    combat_bounds: vec4<f32>,
    // rgb: the light that skins throw below them, w: how pale it is.
    below: vec4<f32>,
}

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
    light_masks: vec4<u32>,
    tile_viewport: vec4<f32>,
    tile_masks: array<vec4<u32>, 144>,
    world_origin: vec4<f32>,
    world_phase_xz: vec4<f32>,
}

struct RayTri {
    w0: u32,
    w1: u32,
    w2: u32,
}

@group(0) @binding(0) var<storage, read_write> ddgi: DdgiVolume;
@group(0) @binding(1) var<uniform> gi_params: RtGiParams;
@group(0) @binding(2) var scene_rays: acceleration_structure;
@group(0) @binding(3) var<storage, read> lights: LightList;
@group(0) @binding(4) var<storage, read> fitted: array<vec4<u32>>;
@group(0) @binding(5) var<storage, read> ray_geoms: array<vec2<u32>>;
@group(0) @binding(6) var<storage, read> ray_tris: array<RayTri>;

var<workgroup> w_dir: array<vec4<f32>, 64>;
var<workgroup> w_rad: array<vec4<f32>, 64>;
var<workgroup> w_dyn: array<vec4<f32>, 64>;
var<workgroup> w_info: array<vec2<f32>, 64>;

fn sanitize_hdr(c: vec3<f32>) -> vec3<f32> {
    let valid = (c >= vec3<f32>(0.0)) & (c < vec3<f32>(1e20));
    return select(vec3<f32>(0.0), clamp(c, vec3<f32>(0.0), vec3<f32>(60000.0)), valid);
}

fn sanitize_scalar(x: f32, hi: f32) -> f32 {
    return select(0.0, clamp(x, 0.0, hi), x >= 0.0 && x < 1e20);
}

fn luma3(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.299, 0.587, 0.114));
}

fn decode_22(c: vec3<f32>) -> vec3<f32> {
    return pow(max(c, vec3<f32>(0.0)), vec3<f32>(2.2));
}

fn probe_valid_weight(back_ratio: f32) -> f32 {
    return 1.0 - smoothstep(0.25, 0.45, back_ratio);
}

fn axis_dir(axis: u32) -> vec3<f32> {
    if axis == 0u { return vec3<f32>(1.0, 0.0, 0.0); }
    if axis == 1u { return vec3<f32>(-1.0, 0.0, 0.0); }
    if axis == 2u { return vec3<f32>(0.0, 1.0, 0.0); }
    if axis == 3u { return vec3<f32>(0.0, -1.0, 0.0); }
    if axis == 4u { return vec3<f32>(0.0, 0.0, 1.0); }
    return vec3<f32>(0.0, 0.0, -1.0);
}

fn cell_hash(c: vec3<i32>) -> f32 {
    let u = bitcast<vec3<u32>>(c);
    var h = u.x * 374761393u + u.y * 668265263u + u.z * 2147483647u;
    h = (h ^ (h >> 13u)) * 1274126177u;
    h = h ^ (h >> 16u);
    return f32(h & 0xffffu) / 65536.0;
}

fn spherical_ray(idx: u32, total: u32, cell: vec3<i32>, frame_f: f32) -> vec3<f32> {
    let jitter = fract(cell_hash(cell) + frame_f * 0.6180339887);
    let y = 1.0 - 2.0 * (f32(idx) + 0.5) / f32(total);
    let r = sqrt(max(1.0 - y * y, 0.0));
    let phi = GOLDEN_ANGLE * (f32(idx) + jitter * 17.0);
    return normalize(vec3<f32>(cos(phi) * r, y, sin(phi) * r));
}

fn fitted_word(at: u32, len_words: u32) -> u32 {
    let max_vec4 = max(len_words, 1u) - 1u;
    let vec_idx = min(at / 4u, max_vec4);
    return fitted[min(vec_idx, max_vec4)][at % 4u];
}

fn fitted_room_scale(room: u32, len_words: u32) -> f32 {
    if room >= VIS_ROOMS || len_words <= (FITTED_SCALES + VIS_ROOMS) / 4u {
        return 1.0;
    }
    let s = bitcast<f32>(fitted_word(FITTED_SCALES + room, len_words));
    return select(1.0, s, s > 1e-4 && s < 64.0);
}

fn unpack_rgb9e5(v: u32) -> vec3<f32> {
    if v == 0u {
        return vec3<f32>(0.0);
    }
    let exp_i = i32((v >> 27u) & 31u) - 24;
    let scale = exp2(f32(exp_i));
    return vec3<f32>(
        f32(v & 511u),
        f32((v >> 9u) & 511u),
        f32((v >> 18u) & 511u),
    ) * scale;
}

fn oct_decode_n(packed: u32) -> vec3<f32> {
    let e = unpack2x16snorm(packed);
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

struct HitSurface {
    albedo: vec3<f32>,
    emissive: vec3<f32>,
    normal: vec3<f32>,
    room: u32,
    has_emissive: bool,
    has_normal: bool,
}

fn lookup_hit_surface(custom_data: u32, geom_idx: u32, prim_idx: u32, ray_dir: vec3<f32>) -> HitSurface {
    let fallback_raw = -ray_dir + vec3<f32>(0.0, 0.2, 0.0);
    let fallback_n = select(vec3<f32>(0.0, 1.0, 0.0), normalize(fallback_raw), dot(fallback_raw, fallback_raw) > 1e-8);
    if (custom_data & RAY_ROOM) == 0u {
        return HitSurface(vec3<f32>(0.42), vec3<f32>(0.0), fallback_n, NO_ROOM, false, false);
    }
    let n_geoms = arrayLength(&ray_geoms);
    let n_tris = arrayLength(&ray_tris);
    if n_geoms == 0u || n_tris == 0u {
        return HitSurface(vec3<f32>(0.42), vec3<f32>(0.0), fallback_n, NO_ROOM, false, false);
    }
    let geom_slot = (custom_data & 0xffffu) + geom_idx;
    if geom_slot >= n_geoms {
        return HitSurface(vec3<f32>(0.42), vec3<f32>(0.0), fallback_n, NO_ROOM, false, false);
    }
    let gm = ray_geoms[min(geom_slot, n_geoms - 1u)];
    let room = gm.y & 0xffu;
    let tri_count = gm.y >> 8u;
    if tri_count == 0u {
        return HitSurface(vec3<f32>(0.42), vec3<f32>(0.0), fallback_n, room, false, false);
    }
    let tri_idx = gm.x + min(prim_idx, tri_count - 1u);
    let tri = ray_tris[min(tri_idx, n_tris - 1u)];
    let srgb = vec3<f32>(
        f32(tri.w0 & 0xffu),
        f32((tri.w0 >> 8u) & 0xffu),
        f32((tri.w0 >> 16u) & 0xffu),
    ) / 255.0;
    let albedo = decode_22(srgb);
    let has_emissive = ((tri.w0 >> 24u) & 1u) != 0u;
    let emissive = select(vec3<f32>(0.0), unpack_rgb9e5(tri.w1), has_emissive);
    var wn = oct_decode_n(tri.w2);
    if dot(wn, -ray_dir) < 0.0 {
        wn = -wn;
    }
    return HitSurface(albedo, emissive, wn, room, has_emissive, true);
}

fn eval_fitted_at(pos: vec3<f32>, surf_n: vec3<f32>, hit_room: u32, max_eval: u32, seed_in: u32) -> vec3<f32> {
    let len_words = arrayLength(&fitted);
    if len_words < 4u {
        return vec3<f32>(0.0);
    }
    let head = fitted[min(0u, len_words - 1u)];
    if head.x == 0u || head.y == 0u {
        return vec3<f32>(0.0);
    }
    let grid_frame = bitcast<vec4<f32>>(fitted[min(1u, len_words - 1u)]);
    let cell = floor((pos.xz - grid_frame.xy) * grid_frame.z);
    if cell.x < 0.0 || cell.y < 0.0 || cell.x >= f32(head.x) || cell.y >= f32(head.y) {
        return vec3<f32>(0.0);
    }
    let listed = fitted_word(FITTED_CELLS + u32(cell.y) * head.x + u32(cell.x), len_words);
    let count = listed & 0xfffu;
    if count == 0u {
        return vec3<f32>(0.0);
    }
    let first = head.z + 2u * (listed >> 12u);
    let n_eval = min(count, max_eval);
    let stride = f32(count) / f32(n_eval);
    var rng = seed_in | 1u;
    rng = (rng ^ (rng >> 13u)) * 1274126177u;
    let jitter = f32(rng & 0xffffu) / 65536.0;
    let max_idx = len_words - 1u;
    var linked = vec4<u32>(0xffffffffu);
    let filter_room = hit_room < VIS_ROOMS && (2u + hit_room) <= max_idx;
    if filter_room {
        linked = fitted[min(2u + hit_room, max_idx)];
    }

    // 1-light RIS with 1 shadow ray (and near_lamp forgiveness) eliminates through-wall leaks
    // from overhead lamps in adjacent rooms while costing only 1 short ray per hit.
    var w_sum = 0.0;
    var chosen_col = vec3<f32>(0.0);
    var chosen_phat = 0.0;
    var chosen_dir = vec3<f32>(0.0, 1.0, 0.0);
    var chosen_dist = 0.0;
    for (var i = 0u; i < n_eval; i++) {
        let entry_idx = min(u32((f32(i) + jitter) * stride), count - 1u);
        let base_word = first + 2u * entry_idx;
        if base_word + 1u > max_idx {
            break;
        }
        let place = bitcast<vec4<f32>>(fitted[min(base_word, max_idx)]);
        let away = place.xyz - pos;
        if dot(away, away) >= place.w * place.w {
            continue;
        }
        let rest = fitted[min(base_word + 1u, max_idx)];
        let l_room = rest.w >> 24u;
        if filter_room && l_room < VIS_ROOMS {
            if (linked[l_room >> 5u] & (1u << (l_room & 31u))) == 0u {
                continue;
            }
        }
        let radius = bitcast<f32>(rest.y);
        let way = unpack4x8snorm(rest.z);
        let half = place.w - radius;
        let to_light = away + way.xyz * clamp(-dot(away, way.xyz), -half, half);
        let sq = dot(to_light, to_light);
        let edge = sq / max(radius * radius, 1e-8);
        if edge >= 1.0 {
            continue;
        }
        let inv_d = inverseSqrt(max(sq, 1e-8));
        let toward = to_light * inv_d;
        let ndotl = max(dot(surf_n, toward), 0.0);
        if ndotl <= 1e-4 {
            continue;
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
        let contrib = col * (falloff * ndotl * cone);
        let phat = luma3(contrib);
        if phat <= 1e-5 {
            continue;
        }
        w_sum = w_sum + phat;
        rng = rng * 747796405u + 2891336453u;
        let u = f32((rng >> 8u) & 0xffffu) / 65536.0;
        if u * w_sum < phat {
            chosen_col = contrib;
            chosen_phat = phat;
            chosen_dir = toward;
            chosen_dist = sq * inv_d;
        }
    }
    if chosen_phat <= 1e-5 {
        return vec3<f32>(0.0);
    }
    let near_v = 1.0 - smoothstep(0.5, 1.0, chosen_dist);
    var vis = 1.0;
    if near_v < 0.99 {
        let shadow_d = max(chosen_dist - 0.35, 0.0);
        if shadow_d > 0.08 && trace_occluded(pos + surf_n * 0.06, chosen_dir, min(shadow_d, 18.0)) {
            vis = near_v;
        }
    }
    let scale_n = select(1.0, f32(count) / f32(n_eval), count > n_eval);
    let room_gain = fitted_room_scale(hit_room, len_words);
    let est = chosen_col * (min(w_sum / chosen_phat, 16.0) * vis * scale_n * (FITTED_COLOUR_MOST / 1023.0) * room_gain);
    return est;
}

fn trace_occluded(origin: vec3<f32>, dir: vec3<f32>, max_dist: f32) -> bool {
    if max_dist <= 0.08 {
        return false;
    }
    var q: ray_query;
    rayQueryInitialize(
        &q,
        scene_rays,
        RayDesc(
            RAY_FLAG_FORCE_OPAQUE | RAY_FLAG_TERMINATE_ON_FIRST_HIT,
            RAY_STATIC,
            0.05,
            max_dist - 0.05,
            origin,
            dir,
        ),
    );
    _ = rayQueryProceed(&q);
    let hit = rayQueryGetCommittedIntersection(&q);
    return hit.kind != RAY_QUERY_INTERSECTION_NONE;
}

fn fight_point(light: GpuLight, pos: vec3<f32>) -> vec3<f32> {
    let at = light.position_radius.xyz;
    let half = light.way.w;
    if half <= 0.0 {
        return at;
    }
    let along = clamp(dot(pos - at, light.way.xyz), -half, half);
    return at + light.way.xyz * along;
}

fn eval_combat_at(pos: vec3<f32>, surf_n: vec3<f32>) -> vec3<f32> {
    let n_lights = min(lights.combat_count, MAX_LIGHTS);
    if n_lights == 0u {
        return vec3<f32>(0.0);
    }
    // Trace occlusion for at most the top two brightest combat lights at this
    // hit point so heavy firefights keep a bounded secondary shadow-ray budget.
    var best0_luma = 0.0;
    var best0_contrib = vec3<f32>(0.0);
    var best0_dir = vec3<f32>(0.0, 1.0, 0.0);
    var best0_dist = 0.0;
    var best1_luma = 0.0;
    var best1_contrib = vec3<f32>(0.0);
    var best1_dir = vec3<f32>(0.0, 1.0, 0.0);
    var best1_dist = 0.0;
    var unshadowed_sum = vec3<f32>(0.0);

    for (var i = 0u; i < n_lights; i++) {
        let light = lights.lights[min(i, MAX_LIGHTS - 1u)];
        if light.kind.z != LIGHT_COMBAT {
            continue;
        }
        let radius = light.position_radius.w;
        if radius <= 1e-4 {
            continue;
        }
        let to_light = fight_point(light, pos) - pos;
        let dist_sq = dot(to_light, to_light);
        if dist_sq >= radius * radius {
            continue;
        }
        let dist = sqrt(dist_sq);
        let l_dir = to_light / max(dist, 1e-4);
        let ndotl = 0.25 + 0.75 * max(dot(surf_n, l_dir), 0.0);
        let x = dist / max(FIGHT_CORE * radius, 1e-4);
        let edge = dist / radius;
        let win = saturate(1.0 - edge * edge * edge * edge);
        let falloff = win * win / (1.0 + x * x);
        let contrib = decode_22(light.color_multiplier.rgb) * (light.color_multiplier.w * falloff * ndotl);
        let luma = luma3(contrib);
        if luma <= 0.025 {
            continue;
        }
        if luma > best0_luma {
            if best1_luma > 0.0 {
                unshadowed_sum = unshadowed_sum + best1_contrib * 0.5;
            }
            best1_luma = best0_luma;
            best1_contrib = best0_contrib;
            best1_dir = best0_dir;
            best1_dist = best0_dist;
            best0_luma = luma;
            best0_contrib = contrib;
            best0_dir = l_dir;
            best0_dist = dist;
        } else if luma > best1_luma {
            if best1_luma > 0.0 {
                unshadowed_sum = unshadowed_sum + best1_contrib * 0.5;
            }
            best1_luma = luma;
            best1_contrib = contrib;
            best1_dir = l_dir;
            best1_dist = dist;
        } else {
            unshadowed_sum = unshadowed_sum + contrib * 0.5;
        }
    }

    var sum = unshadowed_sum;
    let origin = pos + surf_n * 0.06;
    if best0_luma > 0.0 && !trace_occluded(origin, best0_dir, min(best0_dist, 24.0)) {
        sum = sum + best0_contrib;
    }
    if best1_luma > 0.0 && !trace_occluded(origin, best1_dir, min(best1_dist, 24.0)) {
        sum = sum + best1_contrib;
    }
    return sum * 0.65;
}

fn near_slot_of_cell(cell: vec3<i32>) -> u32 {
    let sx = u32(cell.x) & 15u;
    let sy = u32(cell.y) & 7u;
    let sz = u32(cell.z) & 15u;
    return sx | (sy << 4u) | (sz << 7u);
}

fn far_slot_of_cell(cell: vec3<i32>) -> u32 {
    let sx = u32(cell.x) & 15u;
    let sy = u32(cell.y) & 15u;
    let sz = u32(cell.z) & 15u;
    return DDGI_FAR_BASE + (sx | (sy << 4u) | (sz << 8u));
}

fn sample_cascade_prev(is_far: bool, pos: vec3<f32>, n: vec3<f32>, use_dyn: bool) -> vec4<f32> {
    let origin = select(gi_params.header.near_origin_flags.xyz, gi_params.header.far_origin_unused.xyz, is_far);
    let spacing = max(
        select(gi_params.header.near_spacing_frame.xyz, gi_params.header.far_spacing_maxd.xyz, is_far),
        vec3<f32>(0.1),
    );
    let dims = select(
        vec3<i32>(i32(DDGI_NEAR_DIM_X), i32(DDGI_NEAR_DIM_Y), i32(DDGI_NEAR_DIM_Z)),
        vec3<i32>(i32(DDGI_FAR_DIM_X), i32(DDGI_FAR_DIM_Y), i32(DDGI_FAR_DIM_Z)),
        is_far,
    );
    let gen = gi_params.header.bounce_params.w;
    let cell_bias = gi_params.header.origin_blocks.xyz * select(
        vec3<i32>(32, 12, 32),
        vec3<i32>(9, 6, 9),
        is_far,
    );
    // Probes sit at cell centres, (cell + 0.5) * spacing, so the half cell is taken off
    // before the trilinear lookup.
    let grid_f = pos / spacing - vec3<f32>(0.5);
    let base_cell = vec3<i32>(floor(grid_f));
    if base_cell.x + 1 < origin.x || base_cell.x >= origin.x + dims.x
        || base_cell.y + 1 < origin.y || base_cell.y >= origin.y + dims.y
        || base_cell.z + 1 < origin.z || base_cell.z >= origin.z + dims.z
    {
        return vec4<f32>(0.0);
    }
    let frac = grid_f - vec3<f32>(base_cell);
    let nw = n * n;
    let ax = select(1u, 0u, n.x > 0.0);
    let ay = select(3u, 2u, n.y > 0.0);
    let az = select(5u, 4u, n.z > 0.0);
    var acc = vec3<f32>(0.0);
    var w_sum = 0.0;
    for (var dz = 0; dz <= 1; dz++) {
        for (var dy = 0; dy <= 1; dy++) {
            for (var dx = 0; dx <= 1; dx++) {
                let cell = base_cell + vec3<i32>(dx, dy, dz);
                if cell.x < origin.x || cell.x >= origin.x + dims.x
                    || cell.y < origin.y || cell.y >= origin.y + dims.y
                    || cell.z < origin.z || cell.z >= origin.z + dims.z
                {
                    continue;
                }
                let trilinear = select(1.0 - frac.x, frac.x, dx == 1)
                    * select(1.0 - frac.y, frac.y, dy == 1)
                    * select(1.0 - frac.z, frac.z, dz == 1);
                if trilinear <= 1e-4 {
                    continue;
                }
                let abs_cell = cell + cell_bias;
                let slot = select(near_slot_of_cell(abs_cell), far_slot_of_cell(abs_cell), is_far);
                let cs = ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].cell_state;
                let rel_w = ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].reloc.w;
                if cs.w <= 0 || any(cs.xyz != abs_cell) || abs(rel_w - gen) >= 0.5 {
                    continue;
                }
                let back_r = ddgi_unpack_aux(ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].irrad[0]);
                let valid_w = probe_valid_weight(back_r);
                if valid_w <= 1e-4 {
                    continue;
                }
                let w = trilinear * valid_w;
                var irr: vec3<f32>;
                if use_dyn {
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
                acc = acc + irr * w;
                w_sum = w_sum + w;
            }
        }
    }
    return vec4<f32>(select(vec3<f32>(0.0), acc / max(w_sum, 1e-4), w_sum > 1e-4), w_sum);
}

fn sample_prev_ddgi_near(pos: vec3<f32>, surf_n: vec3<f32>) -> vec3<f32> {
    let n = select(vec3<f32>(0.0, 1.0, 0.0), normalize(surf_n), dot(surf_n, surf_n) > 1e-8);
    let c0 = sample_cascade_prev(false, pos, n, false);
    if c0.w >= 0.45 {
        return c0.rgb;
    }
    let c1 = sample_cascade_prev(true, pos, n, false);
    if c0.w <= 1e-4 {
        return c1.rgb;
    }
    let blend = smoothstep(0.0, 0.45, c0.w);
    return mix(c1.rgb, c0.rgb, blend);
}

// The light of a sun that comes through a thin sheet whose shaded side was hit
// (`[built.through]`). The ray starts 5 cm behind that side, so only a skin or
// a cloth lets it out. A bone or a wall stops it. The rays do not know the
// material, so its texture tints the light, times the area's `below`.
fn sun_through(pos: vec3<f32>, n: vec3<f32>, sun: vec3<f32>, reach: f32) -> f32 {
    let face = -dot(n, sun);
    if face < 0.05 || trace_occluded(pos - n * 0.05, sun, reach) {
        return 0.0;
    }
    return face;
}

fn trace_probe_ray(
    sh_idx: u32,
    ray_idx: u32,
    cell: vec3<i32>,
    probe_pos: vec3<f32>,
    frame_f: f32,
    flags: i32,
    is_far: bool,
    need_dyn: bool,
    eval_combat: bool,
) {
    let ray_dir = spherical_ray(ray_idx, RAYS_PER_PROBE, cell, frame_f);
    let max_ray_dist = gi_params.header.far_spacing_maxd.w;
    let sun_reach = gi_params.header.cam_center.w;
    let moment_cap = select(gi_params.header.far_params.y, gi_params.header.far_params.z, is_far);

    var hit_rad = vec3<f32>(0.0);
    var dyn_rad = vec3<f32>(0.0);
    var hit_dist = max_ray_dist;
    var is_back = 0.0;

    var q: ray_query;
    rayQueryInitialize(
        &q,
        scene_rays,
        RayDesc(RAY_FLAG_FORCE_OPAQUE, RAY_STATIC, 0.02, max_ray_dist, probe_pos, ray_dir),
    );
    _ = rayQueryProceed(&q);
    let hit = rayQueryGetCommittedIntersection(&q);

    if hit.kind == RAY_QUERY_INTERSECTION_NONE {
        if (flags & 2) == 0 && gi_params.header.sky_ambient.w > 0.01 {
            let hemi = 0.55 + 0.45 * clamp(ray_dir.y, 0.0, 1.0);
            hit_rad = gi_params.header.sky_ambient.rgb * (hemi * 0.85);
        }
    } else if !hit.front_face {
        hit_dist = hit.t;
        is_back = 1.0;
    } else {
        hit_dist = hit.t;
        let hit_pos = probe_pos + ray_dir * hit.t;
        let surf = lookup_hit_surface(hit.instance_custom_data, hit.geometry_index, hit.primitive_index, ray_dir);
        let hit_n = surf.normal;
        let baked_dyn_only = !is_far && (flags & 128) != 0;
        var combat = vec3<f32>(0.0);
        if eval_combat {
            combat = eval_combat_at(hit_pos, hit_n);
        }
        let bounce_pos = hit_pos + hit_n * 0.12;
        var bounce_dyn = vec3<f32>(0.0);
        if need_dyn {
            bounce_dyn = sample_cascade_prev(false, bounce_pos, hit_n, true).rgb;
        }
        if !baked_dyn_only {
            let max_fitted = select(16u, 10u, is_far);
            let ris_seed = bitcast<u32>(cell.x) * 374761393u
                + bitcast<u32>(cell.y) * 668265263u
                + bitcast<u32>(cell.z) * 2147483647u
                + ray_idx * 26699u
                + u32(frame_f) * 48611u;
            var direct = vec3<f32>(0.0);
            if !surf.has_emissive {
                direct = eval_fitted_at(hit_pos, hit_n, surf.room, max_fitted, ris_seed);
            }
            var s1_vis = 1.0;
            var s1_traced = false;
            if gi_params.sun1_dir_on.w > 0.5 {
                let s1_face = max(dot(hit_n, gi_params.sun1_dir_on.xyz), 0.0);
                if s1_face > 0.01 {
                    s1_traced = true;
                    if trace_occluded(hit_pos + hit_n * 0.06, gi_params.sun1_dir_on.xyz, sun_reach) {
                        s1_vis = 0.0;
                    } else {
                        direct = direct + gi_params.sun1_col.rgb * s1_face;
                    }
                }
            }
            if gi_params.sun2_dir_on.w > 0.5 {
                let s2_face = max(dot(hit_n, gi_params.sun2_dir_on.xyz), 0.0);
                if s2_face > 0.01 {
                    var s2_vis = s1_vis;
                    if !s1_traced || dot(gi_params.sun1_dir_on.xyz, gi_params.sun2_dir_on.xyz) <= 0.99 {
                        s2_vis = select(1.0, 0.0, trace_occluded(hit_pos + hit_n * 0.06, gi_params.sun2_dir_on.xyz, sun_reach));
                    }
                    direct = direct + gi_params.sun2_col.rgb * (s2_face * s2_vis);
                }
            }
            var through = vec3<f32>(0.0);
            if (flags & 256) != 0 {
                if gi_params.sun1_dir_on.w > 0.5 {
                    through += gi_params.sun1_col.rgb * sun_through(hit_pos, hit_n, gi_params.sun1_dir_on.xyz, sun_reach);
                }
                if gi_params.sun2_dir_on.w > 0.5 {
                    through += gi_params.sun2_col.rgb * sun_through(hit_pos, hit_n, gi_params.sun2_dir_on.xyz, sun_reach);
                }
            }
            var bounce_static: vec3<f32>;
            if is_far {
                bounce_static = sample_cascade_prev(true, bounce_pos, hit_n, false).rgb;
            } else {
                bounce_static = sample_prev_ddgi_near(bounce_pos, hit_n);
            }
            // Physical cosine-weighted diffuse transport matching `detail_bake/gpu.wgsl`:
            // `direct` already carries the receiving room's set `b` scale; emissive surfaces
            // contribute direct linear radiance scaled moderately by the room scale.
            let len_words = arrayLength(&fitted);
            let emissive_scale = clamp(fitted_room_scale(surf.room, len_words), 0.5, 2.5);
            let emissive_term = surf.emissive * emissive_scale;
            // Thin fibres scatter all colours, so the light can be paler than the skin.
            let grey = vec3<f32>(dot(surf.albedo, vec3<f32>(0.2126, 0.7152, 0.0722)));
            let glow = through * gi_params.below.rgb * mix(surf.albedo, grey, gi_params.below.w);
            let diffuse_bounce = (direct + combat + bounce_static * 0.85) * surf.albedo + glow;
            hit_rad = sanitize_hdr(min(emissive_term + diffuse_bounce, vec3<f32>(6.0)));
        }
        if need_dyn {
            // Keep a minimum reflectance floor for combat bounce so lightsabers stay vivid
            // near dark walls in baked areas under Auto while picking up bright wall tints.
            let dyn_albedo = max(surf.albedo, vec3<f32>(0.38));
            dyn_rad = sanitize_hdr(min(combat * dyn_albedo * 1.15 + bounce_dyn * dyn_albedo * 0.55, vec3<f32>(3.0)));
        }
    }

    let vis_dist = min(hit_dist, moment_cap);
    w_dir[sh_idx] = vec4<f32>(ray_dir, hit_dist);
    w_rad[sh_idx] = vec4<f32>(hit_rad, is_back);
    if need_dyn {
        w_dyn[sh_idx] = vec4<f32>(dyn_rad, 0.0);
    }
    w_info[sh_idx] = vec2<f32>(vis_dist, vis_dist * vis_dist);
}

fn write_axis_and_finish(
    slot: u32,
    sh_base: u32,
    axis: u32,
    cell: vec3<i32>,
    same_cell: bool,
    is_far: bool,
    spacing: vec3<f32>,
    prev_reloc: vec3<f32>,
    probe_pos: vec3<f32>,
    gen: f32,
    prev_age: i32,
    vis0_w: f32,
    need_dyn: bool,
    baked_dyn_only: bool,
) {
    let a_dir = axis_dir(axis);
    var sum_r = vec3<f32>(0.0);
    var sum_d = vec3<f32>(0.0);
    var sum_m1 = 0.0;
    var sum_m2 = 0.0;
    var w_tot = 0.0;
    var vis_w = 0.0;
    var back_count = 0.0;
    for (var k = 0u; k < RAYS_PER_PROBE; k++) {
        let idx = sh_base + k;
        let rd = w_dir[idx].xyz;
        let w = max(dot(rd, a_dir), 0.0);
        let w_vis = pow(w, 1.35) + 0.04;
        let back = w_rad[idx].w;
        back_count = back_count + back;
        if back < 0.5 && w > 0.0 {
            sum_r = sum_r + w_rad[idx].rgb * w;
            if need_dyn {
                sum_d = sum_d + w_dyn[idx].rgb * w;
            }
            w_tot = w_tot + w;
        }
        let info = w_info[idx];
        sum_m1 = sum_m1 + info.x * w_vis;
        sum_m2 = sum_m2 + info.y * w_vis;
        vis_w = vis_w + w_vis;
    }
    let back_ratio = back_count / f32(RAYS_PER_PROBE);
    let inv_w = select(1.0, 1.0 / w_tot, w_tot > 1e-4);
    let cur_r = sanitize_hdr(sum_r * inv_w);
    let cur_d = select(vec3<f32>(0.0), sanitize_hdr(sum_d * inv_w), need_dyn);
    let inv_vw = 1.0 / max(vis_w, 1e-4);
    let cur_vis = vec2<f32>(
        sanitize_scalar(sum_m1 * inv_vw, 60000.0),
        sanitize_scalar(sum_m2 * inv_vw, 60000.0),
    );
    let cur_back = sanitize_scalar(back_ratio, 1.0);

    let base_alpha = select(gi_params.header.bounce_params.x, gi_params.header.far_params.x, is_far);
    let alpha_dyn = gi_params.header.bounce_params.y;
    let escaped = same_cell && vis0_w > 0.45 && back_ratio <= 0.25;

    var irrad_rgb = cur_r;
    var dyn_rgb = cur_d;
    var dyn_max = max(cur_d.x, max(cur_d.y, cur_d.z));
    var vis = cur_vis;
    var vis_back = cur_back;
    var seeded = false;

    if same_cell {
        let age = f32(max(prev_age, 1));
        let alpha_static = select(max(base_alpha, 1.0 / (age + 1.0)), 1.0, escaped);
        let prev_irr = ddgi_unpack_rgb(ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].irrad[axis]);
        irrad_rgb = sanitize_hdr(mix(prev_irr, cur_r, alpha_static));
        if need_dyn {
            let prev_dyn = ddgi_unpack_rgb(ddgi.dyn_irrad[min(slot, DDGI_NEAR_COUNT - 1u)].faces[axis]);
            dyn_rgb = sanitize_hdr(mix(prev_dyn, cur_d, alpha_dyn));
            dyn_max = max(dyn_rgb.x, max(dyn_rgb.y, dyn_rgb.z));
        }
        let prev_vis = ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].vis[axis];
        // Snap back_r on escape so the one-shot reset does not repeat for multiple noisy frames;
        // otherwise keep 0.25 hysteresis on back_ratio so wall-edge probes do not flicker.
        let alpha_back = select(0.25, 1.0, escaped);
        vis = mix(prev_vis, cur_vis, vec2<f32>(alpha_static, alpha_static));
        vis_back = mix(vis0_w, cur_back, alpha_back);
    } else if !is_far {
        // Seed newly assigned C0 probes from C1's irradiance so cascade takeover is seamless.
        let seed = sample_cascade_prev(true, probe_pos, a_dir, false);
        seeded = seed.w > 0.05;
        if seeded {
            irrad_rgb = sanitize_hdr(select(mix(seed.rgb, cur_r, 0.25), seed.rgb, baked_dyn_only));
        }
    }

    // In `baked_dyn_only` mode C0 skipped static lighting evaluation, so preserve
    // existing static `irrad` (only seeding newly assigned cells from C1) so debug
    // views and live switches to `RtDirectMode::All` never read darkened probes.
    if !baked_dyn_only || !same_cell {
        let aux = select(0.0, vis_back, axis == 0u);
        ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].irrad[axis] = ddgi_pack_rgb(irrad_rgb, aux);
    } else if axis == 0u {
        let prev_b = unpack2x16float(ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].irrad[0].y).x;
        ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].irrad[0].y = pack2x16float(vec2<f32>(prev_b, vis_back));
    }
    if !is_far && (need_dyn || !same_cell) {
        ddgi.dyn_irrad[min(slot, DDGI_NEAR_COUNT - 1u)].faces[axis] = ddgi_pack_rgb(dyn_rgb, dyn_max);
    }
    ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].vis[axis] = vis;

    // Lane 0 per probe updates relocation offset and cell_state, reusing `seeded` and `back_ratio`
    // without an extra C1 lookup or a separate divergent lane 6.
    if axis == 0u {
        var closest_back_dist = 100.0;
        var closest_back_dir = vec3<f32>(0.0);
        var closest_front_dist = 100.0;
        var closest_front_dir = vec3<f32>(0.0);
        var farthest_front_dist = -1.0;
        var farthest_front_dir = vec3<f32>(0.0);

        for (var k = 0u; k < RAYS_PER_PROBE; k++) {
            let idx = sh_base + k;
            let d_vec = w_dir[idx];
            let back = w_rad[idx].w;
            if back > 0.5 {
                if d_vec.w < closest_back_dist {
                    closest_back_dist = d_vec.w;
                    closest_back_dir = d_vec.xyz;
                }
            } else {
                if d_vec.w < closest_front_dist {
                    closest_front_dist = d_vec.w;
                    closest_front_dir = d_vec.xyz;
                }
                if d_vec.w > farthest_front_dist {
                    farthest_front_dist = d_vec.w;
                    farthest_front_dir = d_vec.xyz;
                }
            }
        }

        var new_reloc = prev_reloc;
        if back_ratio > 0.25 {
            if closest_back_dist < 100.0 {
                // Move through the nearest backface back into open space.
                new_reloc = new_reloc + closest_back_dir * (closest_back_dist + 0.14);
            } else if farthest_front_dist > 0.6 {
                new_reloc = new_reloc + farthest_front_dir * 0.14;
            }
        } else if closest_front_dist < 0.22 {
            new_reloc = new_reloc - closest_front_dir * (0.22 - closest_front_dist) * 0.45;
        }
        let reloc_lim = spacing * 0.42;
        new_reloc = clamp(new_reloc, -reloc_lim, reloc_lim);

        var next_age = 1;
        if same_cell {
            next_age = select(min(prev_age + 1, 10000), 1, escaped);
        } else if !is_far {
            next_age = select(1, 4, seeded);
        }

        ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].cell_state = vec4<i32>(cell, next_age);
        ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].reloc = vec4<f32>(new_reloc, gen);
    }
}

@compute @workgroup_size(64, 1, 1)
fn update_far(
    @builtin(workgroup_id) wg_id: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>,
) {
    let probe_local = lid.x >> 5u;
    let ray_idx = lid.x & 31u;
    let sh_base = probe_local << 5u;
    let local_slot = min(wg_id.x * 2u + probe_local, DDGI_FAR_COUNT - 1u);
    let slot = DDGI_FAR_BASE + local_slot;
    let sx = local_slot & 15u;
    let sy = (local_slot >> 4u) & 15u;
    let sz = (local_slot >> 8u) & 15u;

    let origin = gi_params.header.far_origin_unused.xyz;
    let cell_bias = gi_params.header.origin_blocks.xyz * vec3<i32>(9, 6, 9);
    let abs_origin = origin + cell_bias;
    let flags = gi_params.header.near_origin_flags.w;
    let spacing = gi_params.header.far_spacing_maxd.xyz;
    let frame_f = gi_params.header.near_spacing_frame.w;
    let frame_u = u32(frame_f);
    let gen = gi_params.header.bounce_params.w;

    let abs_cx = abs_origin.x + i32((sx - u32(abs_origin.x)) & 15u);
    let abs_cy = abs_origin.y + i32((sy - u32(abs_origin.y)) & 15u);
    let abs_cz = abs_origin.z + i32((sz - u32(abs_origin.z)) & 15u);
    let abs_cell = vec3<i32>(abs_cx, abs_cy, abs_cz);
    let cell = abs_cell - cell_bias;

    let cs = ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].cell_state;
    let reloc = ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].reloc;
    let vis0_w = ddgi_unpack_aux(ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].irrad[0]);
    let same_cell = all(cs.xyz == abs_cell) && abs(reloc.w - gen) < 0.5 && cs.w > 0;

    // Pair-aligned stagger keeps both probes in a 64-thread workgroup on the same cadence.
    let pair_id = wg_id.x;
    var do_trace = true;
    // Sleep invalid/occluded probes (`vis[0].w >= 0.45`, where sample weight is already 0) at 1/16 rate
    // once they have had enough updates to finish walking out of a wall.
    if same_cell && cs.w > 32 && vis0_w >= 0.45 && ((pair_id ^ frame_u) & 15u) != 0u {
        do_trace = false;
    } else if same_cell && cs.w > 16 && (flags & 128) != 0 && ((pair_id ^ frame_u) & 7u) != 0u {
        // On baked areas where C1 only serves RT reflections and static room lighting
        // is immutable, stagger converged C1 probes at 8x to halve steady-state RT cost.
        do_trace = false;
    } else if same_cell && ((pair_id ^ frame_u) & 3u) != 0u {
        // Stagger all existing C1 probes 4x; adaptive 1/(age+1) alpha converges smoothly without bursts.
        do_trace = false;
    }

    let prev_reloc = select(vec3<f32>(0.0), reloc.xyz, same_cell);
    let probe_pos = (vec3<f32>(cell) + vec3<f32>(0.5)) * spacing + prev_reloc;

    if do_trace {
        trace_probe_ray(lid.x, ray_idx, abs_cell, probe_pos, frame_f, flags, true, false, false);
    }
    workgroupBarrier();

    if do_trace && ray_idx < 6u {
        write_axis_and_finish(
            slot,
            sh_base,
            ray_idx,
            abs_cell,
            same_cell,
            true,
            spacing,
            prev_reloc,
            probe_pos,
            gen,
            cs.w,
            vis0_w,
            false,
            false,
        );
    }
}

@compute @workgroup_size(64, 1, 1)
fn update_near(
    @builtin(workgroup_id) wg_id: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>,
) {
    let probe_local = lid.x >> 5u;
    let ray_idx = lid.x & 31u;
    let sh_base = probe_local << 5u;
    let slot = min(wg_id.x * 2u + probe_local, DDGI_NEAR_COUNT - 1u);
    let sx = slot & 15u;
    let sy = (slot >> 4u) & 7u;
    let sz = (slot >> 7u) & 15u;

    let origin = gi_params.header.near_origin_flags.xyz;
    let cell_bias = gi_params.header.origin_blocks.xyz * vec3<i32>(32, 12, 32);
    let abs_origin = origin + cell_bias;
    let flags = gi_params.header.near_origin_flags.w;
    let spacing = gi_params.header.near_spacing_frame.xyz;
    let frame_f = gi_params.header.near_spacing_frame.w;
    let frame_u = u32(frame_f);
    let gen = gi_params.header.bounce_params.w;

    let abs_cx = abs_origin.x + i32((sx - u32(abs_origin.x)) & 15u);
    let abs_cy = abs_origin.y + i32((sy - u32(abs_origin.y)) & 7u);
    let abs_cz = abs_origin.z + i32((sz - u32(abs_origin.z)) & 15u);
    let abs_cell = vec3<i32>(abs_cx, abs_cy, abs_cz);
    let cell = abs_cell - cell_bias;

    let cs = ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].cell_state;
    let reloc = ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].reloc;
    let vis0_w = ddgi_unpack_aux(ddgi.probes[min(slot, DDGI_TOTAL_COUNT - 1u)].irrad[0]);
    let same_cell = all(cs.xyz == abs_cell) && abs(reloc.w - gen) < 0.5 && cs.w > 0;

    let prev_reloc = select(vec3<f32>(0.0), reloc.xyz, same_cell);
    let probe_pos = (vec3<f32>(cell) + vec3<f32>(0.5)) * spacing + prev_reloc;

    let dyn_active = (flags & 32) != 0;
    let in_combat = gi_params.combat_bounds.w > 0.0
        && length(probe_pos - gi_params.combat_bounds.xyz) <= gi_params.combat_bounds.w;
    var has_prev_dyn = false;
    if dyn_active && !in_combat && same_cell {
        has_prev_dyn = ddgi_unpack_aux(ddgi.dyn_irrad[min(slot, DDGI_NEAR_COUNT - 1u)].faces[0]) > 1e-4
            || ddgi_unpack_aux(ddgi.dyn_irrad[min(slot, DDGI_NEAR_COUNT - 1u)].faces[1]) > 1e-4
            || ddgi_unpack_aux(ddgi.dyn_irrad[min(slot, DDGI_NEAR_COUNT - 1u)].faces[2]) > 1e-4
            || ddgi_unpack_aux(ddgi.dyn_irrad[min(slot, DDGI_NEAR_COUNT - 1u)].faces[3]) > 1e-4
            || ddgi_unpack_aux(ddgi.dyn_irrad[min(slot, DDGI_NEAR_COUNT - 1u)].faces[4]) > 1e-4
            || ddgi_unpack_aux(ddgi.dyn_irrad[min(slot, DDGI_NEAR_COUNT - 1u)].faces[5]) > 1e-4;
    }

    let pair_id = wg_id.x;
    let baked_dyn_only = (flags & 128) != 0;
    var do_trace = !baked_dyn_only || in_combat || has_prev_dyn;
@if(SS_OPT) {
    if !do_trace {
        // Baked dynamic-only mode skips near probes outside the combat bounce sphere.
    } else if same_cell && cs.w > 16 && vis0_w >= 0.45 && ((pair_id ^ frame_u) & 15u) != 0u {
        do_trace = false;
    } else {
        let grid_center = origin + vec3<i32>(
            i32(DDGI_NEAR_DIM_X / 2u),
            i32(DDGI_NEAR_DIM_Y / 2u),
            i32(DDGI_NEAR_DIM_Z / 2u),
        );
        let rel_cell = abs(cell - grid_center);
        let is_outer = max(rel_cell.x, rel_cell.z) > 4 || rel_cell.y > 2;
        if is_outer && same_cell && cs.w > 16 && ((pair_id ^ frame_u) & 1u) != 0u {
            do_trace = false;
        }
    }
    let need_dyn = dyn_active && (in_combat || has_prev_dyn);
} @else {
    let need_dyn = dyn_active && (in_combat || has_prev_dyn);
}

    if do_trace {
        trace_probe_ray(lid.x, ray_idx, abs_cell, probe_pos, frame_f, flags, false, need_dyn, in_combat);
    }
    workgroupBarrier();

    if do_trace && ray_idx < 6u {
        write_axis_and_finish(
            slot,
            sh_base,
            ray_idx,
            abs_cell,
            same_cell,
            false,
            spacing,
            prev_reloc,
            probe_pos,
            gen,
            cs.w,
            vis0_w,
            need_dyn,
            baked_dyn_only,
        );
    }
}
