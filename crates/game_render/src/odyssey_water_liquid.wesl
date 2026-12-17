// Procedural coloured liquids (`LIQUID_SURFACE`) and their frozen/corroded
// solid crusts (`LIQUID_SOLID`).
//
// Everything this module draws is driven by the area's water field and each
// body's `WaterLiquid` recipe (`water/materials.toml`). It never names an area
// or a texture: acid, swamp, crimson Sith liquid, oil, lava, and kolto all run
// through the exact same code paths with different recipe numbers.

import bevy_pbr::render::forward_io::VertexOutput;
import bevy_pbr::render::mesh_view_bindings::view;
@if(DEPTH_PREPASS) import bevy_pbr::render::mesh_view_bindings::depth_prepass_texture;
@if(VIEW_TRANSMISSION_TEXTURE) import bevy_pbr::render::mesh_view_bindings::{view_transmission_texture, view_transmission_sampler};
import kjk::tone::{decode_22, encode_22};
import kjk::odyssey_bindings::{LUMA, water_foam_texture, water_spectrum_sampler};
import kjk::odyssey_brdf::ggx_spec;
import kjk::odyssey_fight_lights::fight_highlights_pbr;
@if(FITTED_LIGHTS) import kjk::odyssey_fitted_lights::fitted_lights;
import kjk::odyssey_helpers::{safe_normalize, view_distance};
import kjk::odyssey_light_list::mesh_room;
import kjk::odyssey_shadows::no_casters;
import kjk::odyssey_water_body::{water_light, water_sky};
@if(TRANSPARENT_SURFACE && DEPTH_PREPASS && VIEW_TRANSMISSION_TEXTURE && !MULTISAMPLED) import kjk::odyssey_water_reflect::{water_mirror, water_mirror_on};
import kjk::odyssey_water_field::{
    WaterBody, WaterLiquid, water_body, water_clock, water_field_on, water_liquid_of, water_point,
};

// What an opaque liquid asks of the reflection pass (`ssr.wesl`), set by
// `water_liquid`: xyz its normal, w 1 where it is calm and clear enough to
// take the sea's screen-space reflections, else 0.
var<private> liquid_mirror: vec4<f32>;

// --- Procedural noise & cellular building blocks ---

fn liq_hash21(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3<f32>(p.x, p.y, p.x) * 0.1031);
    p3 = p3 + dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

fn liq_hash22(p: vec2<f32>) -> vec2<f32> {
    var p3 = fract(vec3<f32>(p.x, p.y, p.x) * vec3<f32>(0.1031, 0.1030, 0.0973));
    p3 = p3 + dot(p3, p3.yzx + 33.33);
    return fract((p3.xx + p3.yz) * p3.zy);
}

fn liq_vnoise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = liq_hash21(i);
    let b = liq_hash21(i + vec2<f32>(1.0, 0.0));
    let c = liq_hash21(i + vec2<f32>(0.0, 1.0));
    let d = liq_hash21(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn liq_fbm3(p_in: vec2<f32>) -> f32 {
    let rot = mat2x2<f32>(0.8, 0.6, -0.6, 0.8);
    var p = p_in;
    var v = 0.0;
    var a = 0.52;
    v = v + a * liq_vnoise(p); p = rot * (p * 2.03) + vec2<f32>(17.1, 31.7); a = a * 0.5;
    v = v + a * liq_vnoise(p); p = rot * (p * 2.01) + vec2<f32>(43.3, 11.9); a = a * 0.5;
    v = v + a * liq_vnoise(p);
    return v;
}

// Fast single-pass Voronoi: closest distance (`dist`), border metric
// (`edge = d2 - d1`), cell id (`id`), and vector from center (`rel`).
struct LiqVoronoi {
    dist: f32,
    edge: f32,
    id: f32,
    rel: vec2<f32>,
}

fn liq_voronoi(p: vec2<f32>) -> LiqVoronoi {
    let n = floor(p);
    let f = fract(p);
    var d1 = 8.0;
    var d2 = 8.0;
    var best_r = vec2<f32>(0.0);
    var best_cell = vec2<f32>(0.0);
    for (var j = -1; j <= 1; j = j + 1) {
        for (var i = -1; i <= 1; i = i + 1) {
            let g = vec2<f32>(f32(i), f32(j));
            let cell = n + g;
            let r = g + liq_hash22(cell) - f;
            let d = length(r);
            if d < d1 {
                d2 = d1;
                d1 = d;
                best_r = r;
                best_cell = cell;
            } else if d < d2 {
                d2 = d;
            }
        }
    }
    return LiqVoronoi(d1, d2 - d1, liq_hash21(best_cell), -best_r);
}

// --- Thin-film interference (spectral rainbow approximation for oil slicks) ---

fn thin_film_iridescence(cos_theta: f32, thickness_nm: f32) -> vec3<f32> {
    let n_film = 1.48;
    let sin_t2 = max(1.0 - cos_theta * cos_theta, 0.0);
    let cos_f = sqrt(max(1.0 - sin_t2 / (n_film * n_film), 0.01));
    let opd = 2.0 * n_film * thickness_nm * cos_f;
    let phase = 6.2831853 * opd / vec3<f32>(630.0, 535.0, 455.0) + vec3<f32>(3.1415926);
    return 0.5 + 0.5 * cos(phase);
}

// --- Flow frame, co-advected viscous waves, bubbles, and rain rings ---

struct FlowFrame {
    vec: vec2<f32>,
    fwd: vec2<f32>,
    side: vec2<f32>,
    speed: f32,
    stretch: f32,
}

fn liquid_flow_frame(body: WaterBody, liquid: WaterLiquid) -> FlowFrame {
    let override_mps = liquid.waves_cfg.z;
    let baked_dir = body.flow.xy;
    let baked_mps = body.flow.z;
    let has_dir = dot(baked_dir, baked_dir) > 0.01;
    let fwd = select(vec2<f32>(0.76, -0.65), normalize(baked_dir), has_dir);
    let side = vec2<f32>(-fwd.y, fwd.x);
    let speed = select(select(0.05, baked_mps, baked_mps > 0.001), override_mps, override_mps > 0.001);
    // Flowing rivers stretch currents, bright streaks, and scum along the flow;
    // still swamps stay isotropic.
    let stretch = mix(1.0, 2.55, smoothstep(0.10, 0.90, speed));
    return FlowFrame(fwd * speed, fwd, side, speed, stretch);
}

// Converts world xz into a flow-aligned coordinate that rides downstream at the
// current's true speed and stretches organically along the channel.
fn flow_space(xz: vec2<f32>, ff: FlowFrame, t: f32, speed_mul: f32) -> vec2<f32> {
    let along = dot(xz, ff.fwd) - ff.speed * speed_mul * t;
    let across = dot(xz, ff.side);
    return vec2<f32>(along / ff.stretch, across);
}

// Evaluates a single co-advected phase: both the swirl warp and the waves ride
// downstream with the current so nothing ever looks fixed to the ground.
fn eval_flow_phase(
    fs: vec2<f32>,
    wl: f32,
    visc: f32,
    jitter: f32,
    phase: f32,
    seed: vec2<f32>,
    close_detail: f32,
) -> vec2<f32> {
    let base_p = fs / wl + seed;
    // Co-advected curl warp: turns and stretches parcels as they ride downstream.
    let curl_amp = (0.35 + 1.15 * jitter) * (0.45 + 0.85 * phase);
    let w1 = liq_fbm3(base_p * 0.58 + vec2<f32>(1.7, 4.3)) - 0.5;
    let w2 = liq_fbm3(base_p * 0.58 + vec2<f32>(8.9, 2.1)) - 0.5;
    let warp = vec2<f32>(w1, w2) * curl_amp;

    // Primary swells + medium eddies (both riding strictly downstream).
    let s1 = liq_fbm3(base_p * 0.85 + warp);
    let s2 = liq_fbm3(base_p * 1.95 + warp * 1.35 + vec2<f32>(3.1, 6.7));
    // Fine capillary ripples that hold up razor-sharp close to the camera
    // (damped smoothly by distance and by high viscosity).
    let fine_w = mix(0.28, 0.03, visc);
    let s3 = liq_vnoise(base_p * 4.6 + warp * 0.85);
    let s4 = liq_vnoise(base_p * 11.5 + warp * 0.55) * close_detail * mix(0.16, 0.015, visc);

    let h = s1 * 0.52 + s2 * mix(0.32, 0.24, visc) + s3 * fine_w + s4;

    // Bright convective current ribbons stretched along the flow.
    let ribbon_p = vec2<f32>(base_p.x * 0.65, base_p.y * 1.25) + warp * 1.35;
    let c1 = liq_fbm3(ribbon_p);
    let c2 = liq_vnoise(ribbon_p * 2.1 + vec2<f32>(4.2, 1.9));
    let conv = clamp(smoothstep(0.30, 0.80, c1 * 0.68 + c2 * 0.32), 0.0, 1.0);
    return vec2<f32>(h, conv);
}

// Returns vec2(wave_height, convective_current_0_to_1).
// Two-phase co-advection lets eddies continuously stretch, turn, and renew while
// every highlight and ripple rides smoothly along the river's current.
fn liquid_height_at(
    xz: vec2<f32>,
    ff: FlowFrame,
    liquid: WaterLiquid,
    t: f32,
    close_detail: f32,
) -> vec2<f32> {
    let visc = clamp(liquid.scatter.a, 0.0, 1.0);
    let wl = max(liquid.waves_cfg.y, 0.25);
    let jitter = liquid.waves_cfg.w;

    let fs = flow_space(xz, ff, t, 1.0);
    // Slow phase renewal (~15-20 s) so the eye tracks every bright streak,
    // eddy, and scum ribbon smoothly all the way across the channel.
    let adv_rate = (0.042 + 0.045 * jitter) * mix(1.0, 0.45, visc);
    let p0 = fract(t * adv_rate);
    let p1 = fract(t * adv_rate + 0.5);
    let w = abs(2.0 * p0 - 1.0);
    let g0 = floor(t * adv_rate);
    let g1 = floor(t * adv_rate + 0.5);

    let a = eval_flow_phase(fs, wl, visc, jitter, p0, vec2<f32>(g0 * 13.7, g0 * 7.3), close_detail);
    let b = eval_flow_phase(fs, wl, visc, jitter, p1, vec2<f32>(g1 * 13.7 + 29.1, g1 * 7.3 + 11.9), close_detail);
    return mix(a, b, w);
}

// 3D physical surface blisters carried downstream by the current, bursting into
// normal-only concentric ripples and organic splatter.
struct BubbleHit {
    slope: vec2<f32>,
    dome: f32,
    glint: f32,
    pop: f32,
}

fn liquid_bubbles(
    xz: vec2<f32>,
    ff: FlowFrame,
    liquid: WaterLiquid,
    t: f32,
    cam_dist: f32,
    contact_t: f32,
) -> BubbleHit {
    var out = BubbleHit(vec2<f32>(0.0), 0.0, 0.0, 0.0);
    let density = liquid.bubbles_cfg.x;
    if density <= 0.002 {
        return out;
    }
    let size_m = max(liquid.bubbles_cfg.y, 0.04);
    let speed = max(liquid.bubbles_cfg.z, 0.1);
    let dist_fade = 1.0 - smoothstep(14.0, 44.0, cam_dist);
    if dist_fade <= 0.001 {
        return out;
    }

    // Bubbles ride downstream at nearly full current speed so the eye follows them.
    let cell_m = size_m * 3.0;
    let p = (xz - ff.vec * (t * 0.94)) / cell_m;
    let cell = floor(p);
    let f = fract(p);

    for (var j = -1; j <= 1; j = j + 1) {
        for (var i = -1; i <= 1; i = i + 1) {
            let g = vec2<f32>(f32(i), f32(j));
            let c = cell + g;
            let h = liq_hash22(c);
            let h2 = liq_hash21(c + vec2<f32>(19.3, 47.1));
            let local_density = clamp(density + contact_t * 0.34, 0.0, 1.0);
            if h2 > local_density * 0.68 {
                continue;
            }
            let rate = (0.28 + 0.44 * h.x) * speed;
            let cycle = t * rate + h.y * 17.0;
            let gen = floor(cycle);
            let phase = fract(cycle);

            let pos = liq_hash22(c * 1.37 + vec2<f32>(gen * 13.1, gen * 7.7)) * 0.72 + vec2<f32>(0.14);
            let dvec = f - (g + pos);
            let dist = length(dvec);
            let max_r = 0.07 + 0.17 * liq_hash21(c + vec2<f32>(gen * 3.1, 11.7));

            if phase < 0.70 {
                let grow = smoothstep(0.0, 0.24, phase) * (0.65 + 0.35 * smoothstep(0.24, 0.68, phase));
                let r = max_r * grow;
                if dist < r && r > 0.008 {
                    let u = dist / r;
                    let dome_h = sqrt(max(1.0 - u * u, 0.0));
                    let radial = dvec / max(dist, 1e-4);
                    let strength = 2.6 * grow * (1.0 - smoothstep(0.85, 1.0, u));
                    out.slope = out.slope + radial * (u / max(dome_h, 0.28)) * strength;
                    out.dome = max(out.dome, dome_h * grow);
                    let thin_rim = smoothstep(0.74, 0.92, u) * (1.0 - smoothstep(0.92, 1.0, u));
                    out.glint = max(out.glint, thin_rim * grow);
                }
            } else {
                let pt = (phase - 0.70) / 0.30;
                let wave_r = max_r * (0.75 + pt * 2.35);
                let band = max_r * 0.85;
                let dr = dist - wave_r;
                if abs(dr) < band {
                    let env = exp(-dr * dr / max(band * band * 0.18, 1e-4)) * (1.0 - pt);
                    let osc = cos(dr / max(max_r * 0.26, 0.02) * 3.14159);
                    let radial = dvec / max(dist, 1e-4);
                    out.slope = out.slope + radial * (osc * env * 1.25);
                }
                if pt < 0.30 && dist < max_r * 1.25 {
                    let burst_env = (1.0 - pt / 0.30) * smoothstep(max_r * 1.25, max_r * 0.15, dist);
                    let splat = liq_vnoise(dvec * 18.0 + vec2<f32>(gen * 5.0, h.x * 11.0));
                    out.pop = max(out.pop, burst_env * smoothstep(0.36, 0.80, splat));
                }
            }
        }
    }
    out.slope = out.slope * dist_fade;
    out.dome = clamp(out.dome, 0.0, 1.0) * dist_fade;
    out.glint = clamp(out.glint, 0.0, 1.0) * dist_fade;
    out.pop = clamp(out.pop, 0.0, 1.0) * dist_fade;
    return out;
}

// Gentle expanding normal-only raindrop rings for outdoor rain areas.
fn liquid_rain_rings(xz: vec2<f32>, strength: f32, t: f32, cam_dist: f32) -> vec2<f32> {
    if strength <= 0.002 {
        return vec2<f32>(0.0);
    }
    let fade = (1.0 - smoothstep(10.0, 32.0, cam_dist)) * strength;
    if fade <= 0.001 {
        return vec2<f32>(0.0);
    }
    var slope = vec2<f32>(0.0);
    let cell_m = 1.25;
    let p = xz / cell_m;
    let cell = floor(p);
    let f = fract(p);
    for (var j = -1; j <= 1; j = j + 1) {
        for (var i = -1; i <= 1; i = i + 1) {
            let g = vec2<f32>(f32(i), f32(j));
            let c = cell + g;
            let h = liq_hash22(c + vec2<f32>(101.7, 53.3));
            let rate = 0.62 + 0.55 * h.x;
            let cyc = t * rate + h.y * 23.0;
            let gen = floor(cyc);
            let ph = fract(cyc);
            let pos = liq_hash22(c * 2.1 + vec2<f32>(gen * 5.3, gen * 11.1)) * 0.75 + vec2<f32>(0.125);
            let dvec = f - (g + pos);
            let dist = length(dvec);
            let ring_r = 0.04 + ph * 0.48;
            let dr = dist - ring_r;
            if abs(dr) < 0.14 {
                let env = exp(-dr * dr / 0.0026) * (1.0 - ph) * smoothstep(0.0, 0.08, ph);
                let wave = sin(dr * 52.0) * env;
                slope = slope + (dvec / max(dist, 1e-4)) * wave;
            }
        }
    }
    return slope * (0.48 * fade);
}

// --- Screen-space refraction helpers ---

@if(VIEW_TRANSMISSION_TEXTURE) {
fn liq_frame_uv(pos: vec2<f32>) -> vec2<f32> {
    return (pos - view.main_pass_viewport.xy) / max(view.main_pass_viewport.zw, vec2<f32>(1.0));
}

fn liq_screen_at(at: vec2<f32>) -> vec4<f32> {
    let corner = view.main_pass_viewport.xy;
    let size = max(view.main_pass_viewport.zw, vec2<f32>(1.0));
    let texel = clamp(corner + at * size, corner + 0.5, corner + size - 0.5);
    let whole = max(vec2<f32>(textureDimensions(view_transmission_texture)), vec2<f32>(1.0));
    return textureSampleLevel(view_transmission_texture, view_transmission_sampler, texel / whole, 0.0);
}
}

// --- Main procedural liquid surface shader (`LIQUID_SURFACE`) ---

fn water_liquid(
    in: VertexOutput,
    uv: vec2<f32>,
    dp1: vec3<f32>,
    dp2: vec3<f32>,
    duv1: vec2<f32>,
    duv2: vec2<f32>,
    base_tex: vec4<f32>,
    lighting: vec3<f32>,
    linear_output: bool,
) -> vec4<f32> {
    if !water_field_on() {
        return vec4<f32>(0.0, 0.0, 0.0, -1.0);
    }
    let world = in.world_position.xyz;
    let xz = world.xz;
    let t = water_clock();
    let p = water_point(xz);
    let body = water_body(p.body);
    let liquid = water_liquid_of(body);
    let ff = liquid_flow_frame(body, liquid);

    let view_vec = view.world_position - world;
    let cam_dist = length(view_vec);
    let v_dir = view_vec / max(cam_dist, 1e-4);
    let up = vec3<f32>(0.0, 1.0, 0.0);
    let close_detail = 1.0 - smoothstep(4.0, 22.0, cam_dist);

    // Real scene depth behind a transparent liquid, or baked water-field depth
    // for an opaque basin (so feathered shoreline bands blend cleanly over it).
    let frag_dist = view_distance(in.position.z);
    var v_depth = max(p.depth, 0.35);
    var has_depth = false;
@if(TRANSPARENT_SURFACE && DEPTH_PREPASS) {
    v_depth = max(p.depth, 6.0);
    let bg_ndc = textureLoad(depth_prepass_texture, vec2<i32>(in.position.xy), 0);
    if bg_ndc > 0.0 {
        let bg_dist = view_distance(bg_ndc);
        if bg_dist > frag_dist {
            let ray_depth = bg_dist - frag_dist;
            v_depth = ray_depth * max(v_dir.y, 0.25);
            has_depth = true;
        } else {
            v_depth = 0.0;
            has_depth = true;
        }
    }
}
    // Distance to any bank, rock, pillar, or submerged object in metres.
    // Combine signed edge distance with shallow bed depth so opaque basins
    // whose fine grid cell is coarser than the bank still detect the exact waterline.
    let fs_contact = flow_space(xz, ff, t, 0.90);
    let edge_warp = (liq_fbm3(fs_contact * 1.45) - 0.5) * 0.28;
    let depth_contact = select(max(p.depth, 0.0) * 2.1, v_depth * 1.5, has_depth);
    let raw_contact = min(min(p.contact, depth_contact), max(p.edge, 0.0) + 0.05);
    let contact_d = max(raw_contact + edge_warp, 0.0);
    let contact_reach = max(liquid.contact_iri.x, 0.08);
    let contact_t = 1.0 - smoothstep(0.0, contact_reach, contact_d);

    // Co-advected viscous waves + fine close-up capillary ripples via finite differences.
    let eps = clamp(0.020 + cam_dist * 0.0020, 0.020, 0.20);
    let hc = liquid_height_at(xz, ff, liquid, t, close_detail);
    let hx = liquid_height_at(xz + vec2<f32>(eps, 0.0), ff, liquid, t, close_detail);
    let hz = liquid_height_at(xz + vec2<f32>(0.0, eps), ff, liquid, t, close_detail);
    let dist_damp = 1.0 - 0.58 * smoothstep(25.0, 120.0, cam_dist);
    let slope_gain = liquid.waves_cfg.x * mix(0.82, 1.08, liquid.scatter.a) * dist_damp;
    var slope = vec2<f32>(hx.x - hc.x, hz.x - hc.x) / eps * slope_gain;

    // Extra crisp close-up capillary shimmer on lower-viscosity liquids so still
    // swamps and flowing rivers read at high resolution near the camera.
    let visc_local = clamp(liquid.scatter.a, 0.0, 1.0);
    let cap_gain = close_detail * (1.0 - smoothstep(0.45, 0.85, visc_local));
    if cap_gain > 0.01 {
        let cap_p = (xz - ff.vec * (t * 0.95)) * 6.5;
        let c_n = liq_vnoise(cap_p + vec2<f32>(t * 0.35, -t * 0.22));
        let c_nx = liq_vnoise(cap_p + vec2<f32>(0.14 + t * 0.35, -t * 0.22)) - c_n;
        let c_nz = liq_vnoise(cap_p + vec2<f32>(t * 0.35, 0.14 - t * 0.22)) - c_n;
        slope = slope + vec2<f32>(c_nx, c_nz) * (cap_gain * 0.55);
    }

    // Gentle shore-hugging slow lap right where still water meets the bank.
    let bank_edge = min(max(p.edge, 0.0), max(p.depth, 0.0) * 2.1);
    var lap_sheen = 0.0;
    if bank_edge < 2.2 && ff.speed < 0.25 {
        let lap_env = (1.0 - smoothstep(0.0, 2.2, bank_edge)) * (0.35 + 0.65 * close_detail);
        let lap_noise = liq_vnoise(xz * 1.45 + vec2<f32>(t * 0.10, -t * 0.08));
        let lap_phase = bank_edge * 5.2 - t * 1.15 + lap_noise * 3.8;
        let lap_wave = cos(lap_phase) * lap_env;
        lap_sheen = smoothstep(0.35, 0.95, sin(lap_phase)) * (1.0 - smoothstep(0.0, 0.95, contact_d));
        let lap_dir = normalize(vec2<f32>(
            liq_vnoise(xz * 0.8 + vec2<f32>(0.2, 0.0)) - liq_vnoise(xz * 0.8 - vec2<f32>(0.2, 0.0)),
            liq_vnoise(xz * 0.8 + vec2<f32>(0.0, 0.2)) - liq_vnoise(xz * 0.8 - vec2<f32>(0.0, 0.2)),
        ) + vec2<f32>(1e-4, 0.0));
        slope = slope + lap_dir * (lap_wave * 0.18);
    }

    // 3D surface bubble blisters riding the current + normal-only pop ripples.
    let bub = liquid_bubbles(xz, ff, liquid, t, cam_dist, contact_t);
    slope = slope + bub.slope;

    // Close-up fine micro-bubbles / fizz grains clinging near edges and scum
    // (damped on very high-viscosity molten liquids so they only form heavy blisters).
    let micro_p = (xz - ff.vec * (t * 0.92)) * 11.5;
    let micro_n = liq_vnoise(micro_p);
    let micro_n2 = liq_vnoise(micro_p * 2.4 + vec2<f32>(7.1, 3.4));
    let micro_visc = 1.0 - smoothstep(0.55, 0.80, visc_local);
    let micro_fizz = smoothstep(0.76, 0.92, micro_n * 0.55 + micro_n2 * 0.45) * close_detail * micro_visc;
    if liquid.bubbles_cfg.x > 0.05 && micro_fizz > 0.002 {
        let mf_sx = liq_vnoise(micro_p + vec2<f32>(0.18, 0.0)) - micro_n;
        let mf_sz = liq_vnoise(micro_p + vec2<f32>(0.0, 0.18)) - micro_n;
        slope = slope + vec2<f32>(mf_sx, mf_sz) * (micro_fizz * 1.75 * clamp(liquid.bubbles_cfg.x + contact_t * 0.5, 0.0, 1.0));
    }

    // Optional calm raindrop rings for outdoor rain areas.
    let rain_slope = liquid_rain_rings(xz, liquid.glow_light.w, t, cam_dist);
    slope = slope + rain_slope;

    // Floating scum / fine duckweed / floating debris / cooling crust layer,
    // carried downstream at the current's speed and richly detailed close up!
    let film_cov = liquid.film_col.a;
    var film_mask = 0.0;
    var debris_mask = 0.0;
    var film_var = 0.5;
    var crust_crack = 0.0;
    if film_cov > 0.002 {
        let f_scale = max(liquid.film_cfg.y, 0.2);
        let f_pos = flow_space(xz, ff, t, 0.92) / f_scale;
        let warp = vec2<f32>(
            liq_fbm3(f_pos * 0.62 + vec2<f32>(1.3, 4.1)) - 0.5,
            liq_fbm3(f_pos * 0.62 + vec2<f32>(7.9, 2.7)) - 0.5,
        ) * 1.25;
        let organic = liq_fbm3(f_pos + warp);
        let medium = liq_vnoise((f_pos + warp) * 3.8);
        // High-frequency crisp duckweed / scum mottling & lacy filaments close up!
        let fine_grain = liq_vnoise((xz - ff.vec * (t * 0.92)) * 8.5 + warp * 1.4);
        let crisp_dots = liq_vnoise((xz - ff.vec * (t * 0.92)) * 22.0 + warp * 0.9);
        let lace = textureSampleLevel(
            water_foam_texture,
            water_spectrum_sampler,
            (xz - ff.vec * (t * 0.92)) * 0.95,
            0.0,
        ).g;
        let fine_mix = mix(0.5, fine_grain * 0.45 + crisp_dots * 0.30 + lace * 0.25, close_detail);
        let patch_n = organic * 0.54 + medium * 0.24 + fine_mix * 0.22;
        film_var = fine_grain * 0.6 + crisp_dots * 0.4;

        let edge_bias = liquid.film_cfg.z;
        let near_bank = 1.0 - smoothstep(0.0, max(f_scale * 1.8, 2.2), raw_contact);
        let tight_rim = 1.0 - smoothstep(0.0, 0.72, contact_d);
        let local_cov = clamp(film_cov + edge_bias * (near_bank - 0.32) + tight_rim * edge_bias * 0.55, 0.0, 0.92);
        let thresh = 1.0 - local_cov;
        // Sharper mottled breakup close up so scum reads as real fine algae/grime, not blur.
        let edge_soft = mix(0.11, 0.055, close_detail);
        film_mask = smoothstep(thresh - edge_soft, thresh + edge_soft, patch_n);

        // Tiny floating organic debris specks (bark/leaf/grime bits) near scum & banks.
        let deb_p = (xz - ff.vec * (t * 0.90)) * 13.5 + warp * 0.6;
        let deb_n = liq_vnoise(deb_p) * liq_vnoise(deb_p * 2.1 + vec2<f32>(11.3, 5.7));
        debris_mask = smoothstep(0.56, 0.72, deb_n) * close_detail * clamp(film_mask * 0.8 + near_bank * 0.7 + 0.15, 0.0, 1.0);

        if liquid.film_cfg.w > 0.7 {
            let vor = liq_voronoi(f_pos * 1.15 + warp * 0.55);
            let crack = 1.0 - smoothstep(0.02, 0.16, vor.edge);
            crust_crack = crack;
            film_mask = film_mask * (1.0 - crack * 0.92);
        }
        // Subtle bump on thick scum/grime mats so they catch fine light close up.
        let scum_bump = (fine_grain - 0.5) * 0.18 * film_mask * close_detail;
        slope = slope * mix(1.0, 0.45, film_mask) + vec2<f32>(scum_bump, -scum_bump * 0.7);
    }

    let n = safe_normalize(vec3<f32>(-slope.x, 1.0, -slope.y), up);
    let ndotv = max(dot(n, v_dir), 0.001);

    // Spatially continuous area lighting (no per-room lightmap tile seams).
    let light = water_light(world);
    let env_level = max(light.level, 0.16);

    // Optical body colour: shallow-to-deep transition + convective tonal depth.
    var body_col = liquid.deep.rgb;
    if liquid.shallow.a > 0.0 {
        let shal_t = exp(-max(v_depth, 0.0) / liquid.shallow.a);
        body_col = mix(liquid.deep.rgb, liquid.shallow.rgb, shal_t);
    }
    if liquid.optics.w > 0.001 {
        let tex_lin = decode_22(base_tex.rgb);
        let tex_luma = max(dot(tex_lin, LUMA), 0.01);
        let body_luma = max(dot(body_col, LUMA), 0.01);
        let normalized_tex = tex_lin * (body_luma / tex_luma);
        body_col = mix(body_col, clamp(normalized_tex, body_col * 0.45, body_col * 1.65), liquid.optics.w);
    }
    let vol_depth_mod = mix(0.56, 1.30, hc.y);
    body_col = body_col * vol_depth_mod;

    // Internal volumetric scatter and wave-peak translucency.
    let scatter_col = liquid.scatter.rgb;
    let peak_t = smoothstep(0.35, 0.80, hc.x);
    let sss_dir = pow(clamp(dot(v_dir, safe_normalize(-light.sun_dir + n * 0.45, n)), 0.0, 1.0), 3.0);
    let sss = liquid.crest.rgb * (liquid.foam.a * peak_t * (0.35 + 0.65 * sss_dir) * env_level);

    // Screen-space refraction (transparent liquids) or baked field bed (opaque liquids).
    let murk = liquid.optics.x;
    var volume_col = mix(body_col, scatter_col * vol_depth_mod, 0.35 * peak_t) * env_level + sss;
@if(TRANSPARENT_SURFACE && VIEW_TRANSMISSION_TEXTURE && DEPTH_PREPASS) {
    if murk < 0.995 && has_depth {
        let base_uv = liq_frame_uv(in.position.xy);
        let refr_scale = liquid.optics.y * clamp(v_depth / 0.75, 0.0, 1.0) * (1.0 - film_mask * 0.75);
        var refr_uv = clamp(base_uv + n.xz * refr_scale, vec2<f32>(0.002), vec2<f32>(0.998));
        let vp = max(view.main_pass_viewport.zw, vec2<f32>(1.0));
        let refr_px = vec2<i32>(view.main_pass_viewport.xy + refr_uv * vp);
        let refr_ndc = textureLoad(depth_prepass_texture, refr_px, 0);
        if refr_ndc > 0.0 && view_distance(refr_ndc) <= frag_dist + 0.01 {
            refr_uv = base_uv;
        }
        let under_lin = liq_screen_at(refr_uv).rgb;
        let trans = exp(-max(v_depth, 0.0) * liquid.absorption.rgb) * (1.0 - murk);
        let deep_fill = mix(body_col, scatter_col * vol_depth_mod, 0.40) * env_level + sss;
        volume_col = under_lin * trans + deep_fill * (vec3<f32>(1.0) - trans);
    }
}
@if(!TRANSPARENT_SURFACE) {
    if murk < 0.995 && p.bed.x >= 0.0 {
        let trans = exp(-max(v_depth, 0.0) * liquid.absorption.rgb) * (1.0 - murk);
        let bed_lit = p.bed * env_level;
        let deep_fill = mix(body_col, scatter_col * vol_depth_mod, 0.40) * env_level + sss;
        volume_col = bed_lit * trans + deep_fill * (vec3<f32>(1.0) - trans);
    }
    // Soft organic mud/bank edge blend on opaque calm basins so the waterline
    // merges softly into wet ground with a thin wet film instead of a sharp cut.
    if p.bed.x >= 0.0 && bank_edge < 0.85 {
        let bank_melt = (1.0 - smoothstep(0.0, 0.72, contact_d)) * (1.0 - clamp(liquid.glow.a * 2.0, 0.0, 1.0));
        volume_col = mix(volume_col, p.bed * (env_level * 0.62), bank_melt * 0.78);
    }
}

    // Ripple-facing shading lift.
    if liquid.surface.x > 0.0 {
        volume_col = volume_col * clamp(1.0 + liquid.surface.x * (ndotv - v_dir.y), 0.72, 1.38);
    }

    // Floating film / scum / fine grime / debris albedo and roughness modulation.
    let film_tone = mix(0.62, 1.42, film_var);
    var film_lit = liquid.film_col.rgb * film_tone * (env_level * (0.62 + 0.38 * max(dot(n, light.sun_dir), 0.0)));
    // Dark floating organic debris flecks (bits of wet bark/leaf/silt) and pale pollen/grime specks.
    let debris_col = liquid.film_col.rgb * (0.24 * env_level);
    var surf_base = mix(volume_col, film_lit, film_mask * 0.90);
    surf_base = mix(surf_base, debris_col, debris_mask * 0.82);
    let eff_rough = clamp(mix(liquid.absorption.a, liquid.film_cfg.x, max(film_mask, debris_mask * 0.8)), 0.02, 0.95);

    // Reflections: physical Schlick Fresnel + KOTOR cube map / sky + thin-film iridescence.
    let f0_scalar = mix(0.024, 0.05, clamp(liquid.contact_iri.y, 0.0, 1.0));
    let fresnel_phys = (f0_scalar + (1.0 - f0_scalar) * pow(1.0 - ndotv, 4.5) / (1.0 + 2.2 * eff_rough)) * liquid.deep.a;
    let fresnel = clamp(mix(fresnel_phys, 1.0, liquid.look.x) * (1.0 - film_mask * 0.80), 0.0, 0.92);
    let bounced = reflect(-v_dir, n);
    let mirrored = normalize(vec3<f32>(bounced.x, max(bounced.y, 0.04), bounced.z));
    var refl = water_sky(mirrored, eff_rough * 2.0, liquid) * max(env_level, 0.22);
@if(!TRANSPARENT_SURFACE) {
    // An opaque liquid draws in the opaque pass, so the reflection pass
    // gives it what the screen holds, as it does the sea, where it is calm
    // and no film or debris floats on it.
    liquid_mirror = vec4<f32>(n, select(0.0, 1.0, eff_rough < 0.3 && max(film_mask, debris_mask) < 0.5));
}
@if(TRANSPARENT_SURFACE && DEPTH_PREPASS && VIEW_TRANSMISSION_TEXTURE && !MULTISAMPLED) {
    // A see-through liquid mirrors what the screen holds along its
    // reflected ray (`odyssey_water_reflect.wesl`). A rough liquid blurs it,
    // so it mirrors the screen less and keeps more of its sky.
    if linear_output && water_mirror_on() {
        let mirror = water_mirror(world, n, v_dir, cam_dist);
        refl = mix(refl, mirror.colour, mirror.weight * (1.0 - smoothstep(0.12, 0.45, eff_rough)));
    }
}

    // Thin-film rainbow iridescence (oil slicks and chemical films).
    let iri_strength = liquid.contact_iri.y * (1.0 - film_mask * 0.8);
    if iri_strength > 0.002 {
        let film_nm = liquid.contact_iri.z * (0.65 + 0.85 * liq_fbm3(flow_space(xz, ff, t, 0.75) * 0.85));
        let rainbow = thin_film_iridescence(ndotv, film_nm);
        let iri_tint = mix(vec3<f32>(1.0), 0.35 + 1.35 * rainbow, iri_strength);
        refl = refl * iri_tint + rainbow * (iri_strength * 0.14 * (0.35 + 0.65 * pow(1.0 - ndotv, 2.0)) * max(env_level, 0.25));
    }

    // Direct specular highlights from sun, room fitted lights, and combat lights.
    let f0_vec = vec3<f32>(f0_scalar);
    var spec = ggx_spec(n, v_dir, light.sun_dir, max(eff_rough, 0.03), f0_vec) * light.sun * 2.6 * liquid.look.y;
    let room = mesh_room(in.instance_index);
    spec = spec + fight_highlights_pbr(world, n, up, v_dir, max(eff_rough, 0.06), f0_vec, room, no_casters(), in.position.xy);
@if(FITTED_LIGHTS) {
    if cam_dist < 65.0 {
        let fl = fitted_lights(world, n, n, up, true, room, no_casters(), 0.0, 0.0, 0.0, false, true, true, v_dir, max(eff_rough, 0.07), f0_vec);
        spec = spec + fl.spec * 0.90;
    }
}
    spec = min(spec, vec3<f32>(5.0)) * (1.0 - film_mask * 0.82);

    // Self-emission (HDR glow): focused cleanly in the advected currents, hot
    // veins, rising bubble domes, and popping bursts so the broader body stays
    // rich and murky instead of uniformly fluorescent.
    let glow_str = liquid.glow.a;
    var emissive = vec3<f32>(0.0);
    if glow_str > 0.001 {
        let pulse = liquid.glow_light.x;
        let current_focus = pow(hc.y, 2.05);
        let conv_curve = mix(1.0, 0.12 + 1.55 * current_focus + 0.22 * peak_t, pulse);
        let crust_keep = 1.0 - film_mask * liquid.film_cfg.w;
        let view_depth = mix(0.55, 1.10, pow(ndotv, 0.65));
        let bubble_glow = bub.dome * 0.95 + bub.pop * 1.25 + micro_fizz * 0.25;
        let hot_spots = conv_curve + crust_crack * 1.95 + bubble_glow;
        emissive = liquid.glow.rgb * (glow_str * crust_keep * view_depth * hot_spots);
    }

    // Contact froth / meniscus where liquid meets rocks, banks, roots, pillars, or ice.
    var froth = 0.0;
    let contact_str = liquid.bubbles_cfg.w;
    if contact_str > 0.002 && contact_t > 0.002 {
        let cf_p = flow_space(xz, ff, t, 0.75);
        let s1 = textureSampleLevel(water_foam_texture, water_spectrum_sampler, cf_p * 0.72, 0.0);
        let s2 = textureSampleLevel(water_foam_texture, water_spectrum_sampler, cf_p * 1.65 + vec2<f32>(0.37, 0.71), 0.0);
        let lace = smoothstep(0.22, 0.78, s1.r * 0.55 + s2.g * 0.45);
        let meniscus = smoothstep(0.60, 0.98, contact_t) + lap_sheen * 0.35;
        froth = clamp((contact_t * (0.32 + 0.85 * lace) + meniscus * 0.35) * contact_str, 0.0, 1.0);
    }
    let pop_froth = bub.pop * mix(0.24, 0.76, clamp(glow_str, 0.0, 1.0));
    let total_froth = clamp(max(froth, pop_froth), 0.0, 1.0);
    let froth_lit = liquid.foam.rgb * (env_level * 0.65 + light.sun * 0.35)
        + liquid.glow.rgb * (glow_str * 0.70);

    var lit_rgb = mix(surf_base, refl, fresnel) + spec + emissive;
    lit_rgb = lit_rgb + (refl * 0.52 + spec * 0.40) * (bub.glint * 0.62);
    var out_rgb = mix(lit_rgb, froth_lit, total_froth * 0.80);

@if(!TRANSPARENT_SURFACE) {
    // Soft, organic, living shoreline melt on opaque non-glowing basins (such as
    // swamps) so the depth intersection with the sloping bank never reads as a
    // hard straight line: blends smoothly into soaked mud while keeping a thin,
    // gently lapping wet sheen and gathered edge scum.
    if glow_str < 0.01 && bank_edge < 1.35 {
        let lap_shift = 0.16 * sin(t * 0.85 + xz.x * 0.7 - xz.y * 0.55);
        let soft_d = max(bank_edge + edge_warp * 1.35 + lap_shift, 0.0);
        let mud_t = 1.0 - smoothstep(0.0, 0.92, soft_d);
        let bank_base = select(liquid.deep.rgb * 0.20, p.bed * 0.24, p.bed.x >= 0.0) * env_level;
        // Thin wet film sheen + fine gathered shoreline silt/foam gently lapping at the mud edge.
        let lap_glint = refl * (0.06 + 0.22 * lap_sheen) * (1.0 - mud_t * 0.78);
        let lap_scum = liquid.foam.rgb * (env_level * 0.24 * lap_sheen * smoothstep(0.15, 0.65, mud_t) * (1.0 - smoothstep(0.70, 0.98, mud_t)));
        out_rgb = mix(out_rgb, bank_base + lap_glint, pow(mud_t, 0.75) * 0.96) + lap_scum;
    }
}

    // Soft shoreline / shallow-edge alpha feathering for translucent liquids.
    var alpha = 1.0;
    let fade_m = liquid.optics.z;
    if has_depth && fade_m > 0.001 {
        let depth_alpha = smoothstep(0.0, fade_m, v_depth);
        let rim_soft = smoothstep(0.0, fade_m * 0.32, v_depth);
        alpha = clamp(max(depth_alpha, total_froth * 0.82 * rim_soft), 0.0, 1.0);
    }

    if !linear_output {
        out_rgb = encode_22(clamp(out_rgb, vec3<f32>(0.0), vec3<f32>(1.0)));
    }
    return vec4<f32>(out_rgb, alpha);
}

// --- Frozen crystalline solid resting on a liquid (`LIQUID_SOLID`) ---
// Turns flat stepping-stone or frozen-crust geometry into realistic fractured
// frozen ice: broad irregular unbroken ice sheets crossed by sparse, natural
// silvery-white stress fractures (never uniform cells or neon wireframe lines),
// cool hoarfrost and rime at edges and ridges, deep glassy translucent windows
// with suspended internal bubbles, and subdued acid colour glowing softly from
// beneath.

fn water_liquid_solid(
    in: VertexOutput,
    uv: vec2<f32>,
    base_tex: vec4<f32>,
    lighting: vec3<f32>,
    linear_output: bool,
) -> vec4<f32> {
    if !water_field_on() {
        return vec4<f32>(0.0, 0.0, 0.0, -1.0);
    }
    let world = in.world_position.xyz;
    let xz = world.xz;
    let t = water_clock();
    let p = water_point(xz);
    let body = water_body(p.body);
    let liquid = water_liquid_of(body);
    let ff = liquid_flow_frame(body, liquid);

    let view_vec = view.world_position - world;
    let cam_dist = length(view_vec);
    let v_dir = view_vec / max(cam_dist, 1e-4);
    let geom_n = safe_normalize(in.world_normal, vec3<f32>(0.0, 1.0, 0.0));

    // Large, irregular, heavily warped ice slabs (never uniform regular cells!).
    let slab_m = max(liquid.solid_cfg.x * 2.8, 1.2);
    let stress_warp = vec2<f32>(
        liq_fbm3(xz * 0.52 + vec2<f32>(3.1, 7.4)) - 0.5,
        liq_fbm3(xz * 0.52 + vec2<f32>(11.9, 2.3)) - 0.5,
    ) * (slab_m * 0.72)
    + vec2<f32>(
        liq_vnoise(xz * 2.3 + vec2<f32>(5.2, 1.9)) - 0.5,
        liq_vnoise(xz * 2.3 + vec2<f32>(2.8, 9.4)) - 0.5,
    ) * (slab_m * 0.14);
    let w_xz = xz + stress_warp;

    // Sparse macro fracture plates + regional fracture-density mask so broad
    // slabs stay smooth and unbroken while stress zones crack naturally.
    let v1 = liq_voronoi(w_xz / slab_m);
    let stress_zone = smoothstep(0.28, 0.72, liq_fbm3(xz * 0.44 + vec2<f32>(6.3, 1.9)));
    let major_crack = (1.0 - smoothstep(0.0, 0.022, v1.edge)) * (0.35 + 0.65 * stress_zone);

    // Fine branching hairline tension cracks (sparse, jagged, white-silver ice).
    let r_n = 1.0 - abs(liq_fbm3(w_xz * 0.92 + vec2<f32>(4.3, 9.1)) * 2.0 - 1.0);
    let hairline = pow(clamp(r_n, 0.0, 1.0), 11.0) * stress_zone;

    // Subtle organic surface undulation, gentle slab tilt, and fine ice grain.
    let slab_tilt = (liq_hash22(vec2<f32>(v1.id * 91.7, v1.id * 37.3)) - vec2<f32>(0.5)) * 0.28;
    let crack_bevel = (1.0 - smoothstep(0.0, 0.045, v1.edge)) * v1.rel * (0.45 * (0.35 + 0.65 * stress_zone));
    let ice_undul = vec2<f32>(
        liq_fbm3(xz * 1.8 + vec2<f32>(0.22, 0.0)) - liq_fbm3(xz * 1.8 - vec2<f32>(0.22, 0.0)),
        liq_fbm3(xz * 1.8 + vec2<f32>(0.0, 0.22)) - liq_fbm3(xz * 1.8 - vec2<f32>(0.0, 0.22)),
    ) * 0.65;
    let grain_n = vec2<f32>(
        liq_vnoise(xz * 10.5 + vec2<f32>(0.15, 0.0)) - liq_vnoise(xz * 10.5 - vec2<f32>(0.15, 0.0)),
        liq_vnoise(xz * 10.5 + vec2<f32>(0.0, 0.15)) - liq_vnoise(xz * 10.5 - vec2<f32>(0.0, 0.15)),
    ) * 0.45;
    let n_slope = slab_tilt + crack_bevel + ice_undul + grain_n;
    let n = safe_normalize(vec3<f32>(geom_n.x - n_slope.x, max(geom_n.y, 0.58), geom_n.z - n_slope.y), geom_n);
    let ndotv = max(dot(n, v_dir), 0.001);

    // Internal parallax depth into thick frozen ice (IOR = 1.31): feathery
    // white internal stress planes and suspended frozen gas bubbles.
    let refr_dir = refract(-v_dir, n, 1.0 / 1.31);
    let p_step = refr_dir.xz / max(abs(refr_dir.y), 0.35);
    let deep_v = liq_voronoi((w_xz + p_step * 0.20) / (slab_m * 0.85) + vec2<f32>(2.1, 6.4));
    let internal_plane = (1.0 - smoothstep(0.0, 0.032, deep_v.edge)) * stress_zone;
    let bubble_field = liq_vnoise((xz + p_step * 0.14) * 6.5) * liq_vnoise((xz + p_step * 0.28) * 14.0 + vec2<f32>(3.3, 7.1));
    let trapped_bubbles = smoothstep(0.44, 0.72, bubble_field);

    // Subdued, murky acid moving slowly deep beneath the translucent frozen slab.
    let under_fs = flow_space(xz, ff, t, 0.35);
    let under_flow = liq_fbm3(under_fs * 0.65);
    let under_pulse = 0.65 + 0.45 * under_flow;

    // Deep translucent frozen-acid core: rich dark cool glassy olive-teal with
    // soft murky olive-yellow acid shining broadly from inside (NO neon wireframe lines!).
    let translucency = liquid.solid_cfg.y;
    let frost_col = liquid.solid_col.rgb;
    let dark_ice_tint = mix(vec3<f32>(0.035, 0.068, 0.062), liquid.deep.rgb * 0.55, 0.58);
    // Broad organic variation between clear dark translucent windows and cloudier ice.
    let window_clarity = smoothstep(0.18, 0.78, liq_fbm3(xz * 0.55 + vec2<f32>(5.1, 1.7)));
    let acid_subsurface = mix(liquid.deep.rgb * 1.45, liquid.glow.rgb, 0.65);
    let internal_acid = acid_subsurface * (
        max(liquid.glow.a, 0.45)
        * translucency
        * (0.38 + 0.72 * window_clarity + major_crack * 0.25)
        * under_pulse
    );

    // Realistic cool pale hoarfrost, rime, and snow-crusted edges: heavy broken
    // rime around banks and rocks, crisp frosty white lips on the sparse cracks,
    // and wind-scoured cloudy frost patches across the slabs.
    let frost_str = liquid.solid_col.a;
    let bank_d = max(p.edge, 0.0);
    let rime_break = liq_fbm3(xz * 2.8 + vec2<f32>(2.7, 8.1));
    let near_bank = (1.0 - smoothstep(0.0, 1.35, bank_d + (liq_fbm3(xz * 1.6) - 0.5) * 0.55)) * (0.48 + 0.72 * rime_break);
    let near_rock = (1.0 - smoothstep(0.0, 1.25, p.contact + (liq_fbm3(xz * 1.9) - 0.5) * 0.45)) * (0.48 + 0.72 * rime_break);
    let perimeter_rime = clamp(max(near_bank, near_rock), 0.0, 1.0);

    let crack_frost = smoothstep(0.065, 0.008, v1.edge) * (0.35 + 0.65 * stress_zone);
    let cloudy_patch = smoothstep(0.42, 0.82, liq_fbm3(xz * 1.05 + vec2<f32>(9.2, 4.7)));
    let fine_rime = liq_vnoise(xz * 9.5 + vec2<f32>(v1.id * 4.0, 1.7));
    let tex_bright = dot(decode_22(base_tex.rgb), LUMA);

    let frost_mask = clamp(
        (perimeter_rime * 0.84
         + crack_frost * 0.48
         + cloudy_patch * 0.46
         + fine_rime * 0.18
         + tex_bright * 0.22
         + trapped_bubbles * 0.45)
        * frost_str,
        0.0,
        0.92,
    );

    // Silvery-white internal glass fracture sheen (real ice cracks catch light white/cyan).
    let white_crack = clamp(major_crack * 0.78 + hairline * 0.65 + internal_plane * 0.42, 0.0, 1.0);

    // Subtle murky acid corrosion fizz only right where live acid meets the rocks/ice edge.
    let fizz_str = liquid.contact_iri.w;
    let cf = textureSampleLevel(water_foam_texture, water_spectrum_sampler, flow_space(xz, ff, t, 0.5) * 0.85, 0.0);
    let fizz_zone = clamp(near_rock * 0.52, 0.0, 1.0);
    let fizz = smoothstep(0.48, 0.86, cf.r * 0.6 + cf.g * 0.4) * fizz_zone * fizz_str;

    // Cool icy ambient floor so frozen ice reads clearly even after the pool light dims.
    let light = water_light(world);
    let room_lit = max(light.level, 0.34);

    // Glossy clear frozen ice windows vs powdery matte hoarfrost rime.
    let rough = mix(0.045, 0.60, frost_mask);
    let f0 = 0.04;
    let fresnel = clamp(f0 + (1.0 - f0) * pow(1.0 - ndotv, 4.0) / (1.0 + 1.8 * rough), 0.0, 0.92);
    let bounced = reflect(-v_dir, n);
    let mirrored = normalize(vec3<f32>(bounced.x, max(bounced.y, 0.06), bounced.z));
    let sky_raw = water_sky(mirrored, rough * 1.6, liquid);
    let ice_refl = mix(sky_raw * 1.10, frost_col * 0.64, 0.46) * max(room_lit * 1.25, 0.42);

    // Crisp icy specular glints off smooth ice windows and fracture bevels.
    let f0_vec = vec3<f32>(f0);
    let key1 = normalize(vec3<f32>(0.32, 0.72, -0.61));
    let key2 = normalize(vec3<f32>(-0.48, 0.65, 0.58));
    var spec = (ggx_spec(n, v_dir, key1, max(rough, 0.032), f0_vec) * 1.85
              + ggx_spec(n, v_dir, key2, max(rough, 0.042), f0_vec) * 0.95) * frost_col * room_lit;
    let room = mesh_room(in.instance_index);
    spec = spec + fight_highlights_pbr(world, n, geom_n, v_dir, max(rough, 0.06), f0_vec, room, no_casters(), in.position.xy);
@if(FITTED_LIGHTS) {
    if cam_dist < 55.0 {
        let fl = fitted_lights(world, n, n, geom_n, true, room, no_casters(), 0.0, 0.0, 0.0, false, true, true, v_dir, max(rough, 0.07), f0_vec);
        spec = spec + fl.spec * 1.15;
    }
}
    spec = min(spec, vec3<f32>(4.5));

    // Combine: dark glassy translucent ice interior + soft murky olive-yellow
    // acid below + silvery-white natural ice stress cracks + pale hoarfrost rime.
    let rime_lit = frost_col * (room_lit * 0.74 + 0.11)
        + acid_subsurface * (0.06 * translucency * under_pulse);
    let ice_interior = dark_ice_tint * room_lit + internal_acid;
    var ice_body = mix(ice_interior, rime_lit, frost_mask * 0.76);
    let crack_col = frost_col * (room_lit * 1.05 + 0.20) + acid_subsurface * (0.14 * translucency);
    ice_body = mix(ice_body, crack_col, white_crack * 0.62);

    let with_refl = mix(ice_body, ice_refl, fresnel * (1.0 - frost_mask * 0.50)) + spec;
    let fizz_col = liquid.foam.rgb * (room_lit * 0.55) + acid_subsurface * 0.45;
    var out_rgb = mix(with_refl, fizz_col, fizz * 0.62);

    if !linear_output {
        out_rgb = encode_22(clamp(out_rgb, vec3<f32>(0.0), vec3<f32>(1.0)));
    }
    return vec4<f32>(out_rgb, 1.0);
}
