// Phase 6 Live Diffuse Global Illumination (DDGI) compute pass (`rt_gi.rs`).
//
// Dispatches 2,048 workgroups (one per 16x8x16 toroidal probe), 32 rays/probe
// on the Fibonacci sphere, evaluating live fitted lights, twin suns, dynamic
// combat lights (blades/bolts/flashes), sky hits, and previous-frame multi-bounce.
// Produces 6-axis linear HDR static+dynamic irradiance, Chebyshev radial visibility
// moments, automatic probe relocation, and isolated dynamic bounce irradiance.

enable wgpu_ray_query;

const DDGI_DIM_X: u32 = 16u;
const DDGI_DIM_Y: u32 = 8u;
const DDGI_DIM_Z: u32 = 16u;
const DDGI_COUNT: u32 = 2048u;
const RAYS_PER_PROBE: u32 = 32u;

const MAX_LIGHTS: u32 = 32u;
const LIGHT_COMBAT: u32 = 1u;
const FITTED_CELLS: u32 = 520u;
const FITTED_COLOUR_MOST: f32 = 4.0;
const FIGHT_CORE: f32 = 0.45;
const RAY_WALLS: u32 = 3u;
const TAU: f32 = 6.283185307;
const GOLDEN_ANGLE: f32 = 2.39996323;

struct DdgiHeader {
    origin_flags: vec4<i32>,
    spacing_frame: vec4<f32>,
    sky_ambient: vec4<f32>,
    bounce_params: vec4<f32>,
}

struct DdgiProbe {
    irrad: array<vec4<f32>, 6>,
    dyn_irrad: array<vec4<f32>, 6>,
    vis: array<vec4<f32>, 6>,
    cell_state: vec4<i32>,
    reloc: vec4<f32>,
}

struct DdgiVolume {
    header: DdgiHeader,
    probes: array<DdgiProbe, 2048>,
}

struct RtGiParams {
    header: DdgiHeader,
    sun1_dir_on: vec4<f32>,
    sun1_col: vec4<f32>,
    sun2_dir_on: vec4<f32>,
    sun2_col: vec4<f32>,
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
}

@group(0) @binding(0) var<storage, read_write> ddgi: DdgiVolume;
@group(0) @binding(1) var<uniform> gi_params: RtGiParams;
@group(0) @binding(2) var scene_rays: acceleration_structure;
@group(0) @binding(3) var<storage, read> lights: LightList;
@group(0) @binding(4) var<storage, read> fitted: array<vec4<u32>>;

var<workgroup> w_dir: array<vec4<f32>, 32>;
var<workgroup> w_rad: array<vec4<f32>, 32>;
var<workgroup> w_dyn: array<vec4<f32>, 32>;
var<workgroup> w_info: array<vec4<f32>, 32>;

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

fn eval_fitted_at(pos: vec3<f32>, surf_n: vec3<f32>) -> vec3<f32> {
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
    let n_eval = min(count, 18u);
    let stride = f32(count) / f32(n_eval);
    let jitter = fract(sin(dot(pos, vec3<f32>(12.9898, 78.233, 37.719)) + gi_params.header.spacing_frame.w * 0.61803399) * 43758.5453);
    let max_idx = len_words - 1u;
    var sum = vec3<f32>(0.0);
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
        let radius = bitcast<f32>(rest.y);
        let way = unpack4x8snorm(rest.z);
        let half = place.w - radius;
        let to_light = away + way.xyz * clamp(-dot(away, way.xyz), -half, half);
        let sq = dot(to_light, to_light);
        let edge = sq / max(radius * radius, 1e-8);
        if edge >= 1.0 {
            continue;
        }
        let toward = to_light * inverseSqrt(max(sq, 1e-8));
        let ndotl = 0.22 + 0.78 * max(dot(surf_n, toward), 0.0);
        var cone = 1.0;
        if way.w > 0.0 {
            let dir_out = -dot(unpack4x8snorm(rest.w).xyz, toward);
            cone = 0.33 + 0.67 * smoothstep(way.w - 0.5, way.w + 0.1, dir_out);
        }
        let win = 1.0 - edge * edge;
        let falloff = win * win / (1.0 + edge / (FIGHT_CORE * FIGHT_CORE));
        let col = vec3<f32>(vec3<u32>(rest.x, rest.x >> 10u, rest.x >> 20u) & vec3<u32>(1023u));
        sum = sum + col * (falloff * ndotl * cone);
    }
    return sum * (FITTED_COLOUR_MOST / 1023.0) * select(1.0, f32(count) / f32(n_eval), count > n_eval);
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
            RAY_WALLS,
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
    var sum = vec3<f32>(0.0);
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
        if luma3(contrib) > 0.025 {
            if !trace_occluded(pos + surf_n * 0.06, l_dir, min(dist, 24.0)) {
                sum = sum + contrib;
            }
        }
    }
    return sum * 0.65;
}

fn probe_slot_of_cell(cell: vec3<i32>) -> u32 {
    let sx = u32(cell.x) & 15u;
    let sy = u32(cell.y) & 7u;
    let sz = u32(cell.z) & 15u;
    return sx | (sy << 4u) | (sz << 7u);
}

fn sample_prev_ddgi(pos: vec3<f32>, surf_n: vec3<f32>, use_dyn: bool) -> vec3<f32> {
    let origin = gi_params.header.origin_flags.xyz;
    let spacing = max(gi_params.header.spacing_frame.xyz, vec3<f32>(0.1));
    // Probes sit at cell centres, (cell + 0.5) * spacing, so the half cell is taken off
    // before the trilinear lookup.
    let grid_f = pos / spacing - vec3<f32>(0.5);
    let base_cell = vec3<i32>(floor(grid_f));
    let frac = grid_f - vec3<f32>(base_cell);
    let n = select(vec3<f32>(0.0, 1.0, 0.0), normalize(surf_n), dot(surf_n, surf_n) > 1e-8);
    let nw = n * n;
    var acc = vec3<f32>(0.0);
    var w_sum = 0.0;
    for (var dz = 0; dz <= 1; dz++) {
        for (var dy = 0; dy <= 1; dy++) {
            for (var dx = 0; dx <= 1; dx++) {
                let cell = base_cell + vec3<i32>(dx, dy, dz);
                if cell.x < origin.x || cell.x >= origin.x + i32(DDGI_DIM_X)
                    || cell.y < origin.y || cell.y >= origin.y + i32(DDGI_DIM_Y)
                    || cell.z < origin.z || cell.z >= origin.z + i32(DDGI_DIM_Z)
                {
                    continue;
                }
                let slot = probe_slot_of_cell(cell);
                let p = ddgi.probes[min(slot, DDGI_COUNT - 1u)];
                if p.cell_state.w <= 0
                    || any(p.cell_state.xyz != cell)
                    || abs(p.reloc.w - gi_params.header.bounce_params.w) >= 0.5
                {
                    continue;
                }
                let trilinear = select(1.0 - frac.x, frac.x, dx == 1)
                    * select(1.0 - frac.y, frac.y, dy == 1)
                    * select(1.0 - frac.z, frac.z, dz == 1);
                if trilinear <= 1e-4 {
                    continue;
                }
                var irr: vec3<f32>;
                if use_dyn {
                    let x = select(p.dyn_irrad[1].rgb, p.dyn_irrad[0].rgb, n.x > 0.0);
                    let y = select(p.dyn_irrad[3].rgb, p.dyn_irrad[2].rgb, n.y > 0.0);
                    let z = select(p.dyn_irrad[5].rgb, p.dyn_irrad[4].rgb, n.z > 0.0);
                    irr = x * nw.x + y * nw.y + z * nw.z;
                } else {
                    let x = select(p.irrad[1].rgb, p.irrad[0].rgb, n.x > 0.0);
                    let y = select(p.irrad[3].rgb, p.irrad[2].rgb, n.y > 0.0);
                    let z = select(p.irrad[5].rgb, p.irrad[4].rgb, n.z > 0.0);
                    irr = x * nw.x + y * nw.y + z * nw.z;
                }
                acc = acc + irr * trilinear;
                w_sum = w_sum + trilinear;
            }
        }
    }
    return select(vec3<f32>(0.0), acc / max(w_sum, 1e-4), w_sum > 1e-4);
}

@compute @workgroup_size(32, 1, 1)
fn update(
    @builtin(workgroup_id) wg_id: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>,
) {
    let slot = min(wg_id.x, DDGI_COUNT - 1u);
    let sx = slot & 15u;
    let sy = (slot >> 4u) & 7u;
    let sz = (slot >> 7u) & 15u;

    let origin = gi_params.header.origin_flags.xyz;
    let flags = gi_params.header.origin_flags.w;
    let spacing = gi_params.header.spacing_frame.xyz;
    let frame_f = gi_params.header.spacing_frame.w;
    let gen = gi_params.header.bounce_params.w;

    let cx = origin.x + i32((sx - u32(origin.x)) & 15u);
    let cy = origin.y + i32((sy - u32(origin.y)) & 7u);
    let cz = origin.z + i32((sz - u32(origin.z)) & 15u);
    let cell = vec3<i32>(cx, cy, cz);

    let stored = ddgi.probes[min(slot, DDGI_COUNT - 1u)];
    let same_cell = all(stored.cell_state.xyz == cell) && abs(stored.reloc.w - gen) < 0.5 && stored.cell_state.w > 0;
@if(SS_OPT) {
    // Temporal checkerboard staggering for converged outer-ring probes when no
    // combat lights are active: all 32 threads in the workgroup take the same
    // uniform early-return before tracing or barriers, halving steady-state
    // distant RT GI ray budgets while keeping near/unconverged/combat probes at full rate.
    let grid_center = origin + vec3<i32>(i32(DDGI_DIM_X / 2u), i32(DDGI_DIM_Y / 2u), i32(DDGI_DIM_Z / 2u));
    let rel_cell = abs(cell - grid_center);
    let is_outer = max(rel_cell.x, rel_cell.z) > 4 || rel_cell.y > 2;
    if is_outer && same_cell && stored.cell_state.w > 16 && lights.combat_count == 0u
        && wg_id.x != 0u && ((slot ^ u32(frame_f)) & 1u) != 0u
    {
        return;
    }
    let dyn_sum = stored.dyn_irrad[0].rgb + stored.dyn_irrad[1].rgb + stored.dyn_irrad[2].rgb
        + stored.dyn_irrad[3].rgb + stored.dyn_irrad[4].rgb + stored.dyn_irrad[5].rgb;
    let need_dyn = lights.combat_count > 0u || max(dyn_sum.r, max(dyn_sum.g, dyn_sum.b)) > 1e-4;
}
    let prev_reloc = select(vec3<f32>(0.0), stored.reloc.xyz, same_cell);
    let probe_pos = (vec3<f32>(cell) + vec3<f32>(0.5)) * spacing + prev_reloc;

    let ray_idx = lid.x;
    let ray_dir = spherical_ray(ray_idx, RAYS_PER_PROBE, cell, frame_f);

    var hit_rad = vec3<f32>(0.0);
    var dyn_rad = vec3<f32>(0.0);
    var hit_dist = 32.0;
    var is_back = 0.0;
    var is_sky = 0.0;

    var q: ray_query;
    rayQueryInitialize(
        &q,
        scene_rays,
        RayDesc(RAY_FLAG_FORCE_OPAQUE, RAY_WALLS, 0.02, 32.0, probe_pos, ray_dir),
    );
    _ = rayQueryProceed(&q);
    let hit = rayQueryGetCommittedIntersection(&q);

    if hit.kind == RAY_QUERY_INTERSECTION_NONE {
        if (flags & 2) == 0 && gi_params.header.sky_ambient.w > 0.01 {
            let hemi = 0.55 + 0.45 * clamp(ray_dir.y, 0.0, 1.0);
            hit_rad = gi_params.header.sky_ambient.rgb * (hemi * 0.85);
            is_sky = 1.0;
        }
    } else if !hit.front_face {
        hit_dist = hit.t;
        is_back = 1.0;
    } else {
        hit_dist = hit.t;
        let hit_pos = probe_pos + ray_dir * hit.t;
        let hit_n_raw = -ray_dir + vec3<f32>(0.0, 0.2, 0.0);
        let hit_n = select(vec3<f32>(0.0, 1.0, 0.0), normalize(hit_n_raw), dot(hit_n_raw, hit_n_raw) > 1e-8);
        var direct = eval_fitted_at(hit_pos, hit_n);
        if gi_params.sun1_dir_on.w > 0.5 {
            let s1_face = max(dot(hit_n, gi_params.sun1_dir_on.xyz), 0.0);
            if s1_face > 0.01 && !trace_occluded(hit_pos + hit_n * 0.06, gi_params.sun1_dir_on.xyz, 36.0) {
                direct = direct + gi_params.sun1_col.rgb * s1_face;
            }
        }
        if gi_params.sun2_dir_on.w > 0.5 {
            let s2_face = max(dot(hit_n, gi_params.sun2_dir_on.xyz), 0.0);
            if s2_face > 0.01 && !trace_occluded(hit_pos + hit_n * 0.06, gi_params.sun2_dir_on.xyz, 36.0) {
                direct = direct + gi_params.sun2_col.rgb * s2_face;
            }
        }
        let combat = eval_combat_at(hit_pos, hit_n);
        let bounce_static = sample_prev_ddgi(hit_pos + hit_n * 0.12, hit_n, false);
@if(SS_OPT) {
        let bounce_dyn = select(vec3<f32>(0.0), sample_prev_ddgi(hit_pos + hit_n * 0.12, hit_n, true), need_dyn);
} @else {
        let bounce_dyn = sample_prev_ddgi(hit_pos + hit_n * 0.12, hit_n, true);
}
        let albedo_approx = 0.42;
        hit_rad = sanitize_hdr(min((direct + combat) * albedo_approx + bounce_static * 0.30, vec3<f32>(4.0)));
        dyn_rad = sanitize_hdr(min(combat * 0.48 + bounce_dyn * 0.28, vec3<f32>(3.0)));
    }

    w_dir[ray_idx] = vec4<f32>(ray_dir, hit_dist);
    w_rad[ray_idx] = vec4<f32>(hit_rad, is_back);
    w_dyn[ray_idx] = vec4<f32>(dyn_rad, is_sky);
    w_info[ray_idx] = vec4<f32>(hit_dist, hit_dist * hit_dist, is_sky, is_back);

    workgroupBarrier();

    // Threads 0 to 5 each sum the rays toward one axis of the probe, and
    // thread 6 moves the probe out of walls and writes its cell. Before,
    // thread 0 did all of it while the other 31 threads waited.
    if ray_idx < 6u {
        write_axis(slot, ray_idx, same_cell, stored);
        return;
    }
    if ray_idx != 6u {
        return;
    }

    if wg_id.x == 0u {
        ddgi.header = gi_params.header;
    }

    var closest_back_dist = 100.0;
    var closest_back_dir = vec3<f32>(0.0);
    var closest_front_dist = 100.0;
    var closest_front_dir = vec3<f32>(0.0);
    var farthest_front_dist = -1.0;
    var farthest_front_dir = vec3<f32>(0.0);
    var back_count = 0.0;

    for (var k = 0u; k < RAYS_PER_PROBE; k++) {
        let d_vec = w_dir[k];
        let back = w_rad[k].w;
        back_count = back_count + back;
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

    let back_ratio = back_count / f32(RAYS_PER_PROBE);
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

    ddgi.probes[min(slot, DDGI_COUNT - 1u)].cell_state =
        vec4<i32>(cell, select(1, min(stored.cell_state.w + 1, 10000), same_cell));
    ddgi.probes[min(slot, DDGI_COUNT - 1u)].reloc = vec4<f32>(new_reloc, gen);
}

// One axis of a probe from the workgroup's 32 rays: its static and dynamic
// light, and the visibility moments, blended into the stored probe when the
// probe kept its cell.
fn write_axis(slot: u32, axis: u32, same_cell: bool, stored: DdgiProbe) {
    let alpha_static = select(1.0, gi_params.header.bounce_params.x, same_cell);
    let alpha_dyn = select(1.0, gi_params.header.bounce_params.y, same_cell);
    let a_dir = axis_dir(axis);
    var sum_r = vec3<f32>(0.0);
    var sum_d = vec3<f32>(0.0);
    var sum_m1 = 0.0;
    var sum_m2 = 0.0;
    var sum_sky = 0.0;
    var w_tot = 0.0;
    var vis_w = 0.0;
    var back_count = 0.0;
    for (var k = 0u; k < RAYS_PER_PROBE; k++) {
        let rd = w_dir[k].xyz;
        let w = max(dot(rd, a_dir), 0.0);
        let w_vis = pow(w, 1.35) + 0.04;
        let back = w_rad[k].w;
        back_count = back_count + back;
        if back < 0.5 && w > 0.0 {
            sum_r = sum_r + w_rad[k].rgb * w;
            sum_d = sum_d + w_dyn[k].rgb * w;
            w_tot = w_tot + w;
        }
        sum_m1 = sum_m1 + w_info[k].x * w_vis;
        sum_m2 = sum_m2 + w_info[k].y * w_vis;
        sum_sky = sum_sky + w_info[k].z * w_vis;
        vis_w = vis_w + w_vis;
    }
    let back_ratio = back_count / f32(RAYS_PER_PROBE);
    let inv_w = select(1.0, 1.0 / w_tot, w_tot > 1e-4);
    let cur_r = sanitize_hdr(sum_r * inv_w);
    let cur_d = sanitize_hdr(sum_d * inv_w);
    let inv_vw = 1.0 / max(vis_w, 1e-4);
    let cur_vis = vec4<f32>(
        sanitize_scalar(sum_m1 * inv_vw, 60000.0),
        sanitize_scalar(sum_m2 * inv_vw, 60000.0),
        sanitize_scalar(sum_sky * inv_vw, 1.0),
        sanitize_scalar(back_ratio, 1.0),
    );
    var irrad = vec4<f32>(cur_r, cur_vis.x);
    var dyn_irrad = vec4<f32>(cur_d, 0.0);
    var vis = cur_vis;
    if same_cell {
        irrad = vec4<f32>(sanitize_hdr(mix(stored.irrad[axis].rgb, cur_r, alpha_static)), cur_vis.x);
        dyn_irrad = vec4<f32>(sanitize_hdr(mix(stored.dyn_irrad[axis].rgb, cur_d, alpha_dyn)), 0.0);
        vis = mix(stored.vis[axis], cur_vis, vec4<f32>(alpha_static, alpha_static, alpha_static, 0.25));
    }
    ddgi.probes[min(slot, DDGI_COUNT - 1u)].irrad[axis] = irrad;
    ddgi.probes[min(slot, DDGI_COUNT - 1u)].dyn_irrad[axis] = dyn_irrad;
    ddgi.probes[min(slot, DDGI_COUNT - 1u)].vis[axis] = vis;
}
