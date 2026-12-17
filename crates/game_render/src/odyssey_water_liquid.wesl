// Procedural coloured liquids (`LIQUID_SURFACE`) and their frozen/corroded
// solid crusts (`LIQUID_SOLID`).
//
// Everything this module draws is driven by the area's water field and each
// body's `WaterLiquid` recipe (`water/materials.toml`). It never names an area
// or a texture: acid, swamp, lava, oil, and kolto all run through the exact
// same code paths with different recipe numbers.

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
import kjk::odyssey_water_field::{
    WaterBody, WaterLiquid, water_body, water_clock, water_field_on, water_liquid_of, water_point,
};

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

// Fast single-pass Voronoi: returns closest distance (`dist`), border metric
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

// --- Procedural flow, viscous waves, bubbles, and rain rings ---

fn liquid_flow_vec(body: WaterBody, liquid: WaterLiquid) -> vec2<f32> {
    let override_mps = liquid.waves_cfg.z;
    let baked_dir = body.flow.xy;
    let baked_mps = body.flow.z;
    let has_dir = dot(baked_dir, baked_dir) > 0.01;
    let dir = select(vec2<f32>(0.76, -0.65), normalize(baked_dir), has_dir);
    let speed = select(select(0.05, baked_mps, baked_mps > 0.001), override_mps, override_mps > 0.001);
    return dir * speed;
}

// Returns vec2(wave_height, convective_heat_0_to_1).
fn liquid_height_at(
    xz: vec2<f32>,
    flow: vec2<f32>,
    liquid: WaterLiquid,
    t: f32,
) -> vec2<f32> {
    let visc = clamp(liquid.scatter.a, 0.0, 1.0);
    let wl = max(liquid.waves_cfg.y, 0.25);
    let jitter = liquid.waves_cfg.w;

    let speed_mul = mix(1.05, 0.22, visc);
    let drift = flow * t;
    let base_p = (xz - drift) / wl;

    // Domain warp creates organic eddies, churning plumes, and roiling currents.
    let swirl_t = t * (0.28 + 0.35 * jitter) * speed_mul;
    let w1 = liq_fbm3(base_p * 0.55 + vec2<f32>(swirl_t * 0.42, -swirl_t * 0.31));
    let w2 = liq_fbm3(base_p * 0.55 + vec2<f32>(-swirl_t * 0.29 + 5.7, swirl_t * 0.38 + 2.3));
    let warp = (vec2<f32>(w1, w2) - vec2<f32>(0.5)) * (0.45 + 1.35 * jitter);

    // Broad primary swells + counter-churning waves + fine viscosity-damped ripples.
    let s1 = liq_fbm3(base_p * 0.85 + warp + vec2<f32>(swirl_t * 0.35, -swirl_t * 0.22));
    let s2 = liq_fbm3(base_p * 1.95 - warp * 0.7 + vec2<f32>(-swirl_t * 0.55, swirl_t * 0.48));
    let fine_w = mix(0.32, 0.04, visc);
    let s3 = liq_vnoise(base_p * 4.4 + warp * 0.5 + vec2<f32>(swirl_t * 1.15, swirl_t * 0.85));

    let h = s1 * 0.56 + s2 * mix(0.34, 0.24, visc) + s3 * fine_w;
    // High-contrast convective field (cool dark troughs -> bright churning currents).
    let conv_raw = liq_fbm3(base_p * 0.72 + warp * 1.45 - vec2<f32>(0.0, swirl_t * 0.28));
    let conv_vein = liq_vnoise(base_p * 1.85 - warp * 0.85 + vec2<f32>(swirl_t * 0.40, 3.1));
    let conv = clamp(smoothstep(0.24, 0.78, conv_raw * 0.68 + conv_vein * 0.32), 0.0, 1.0);
    return vec2<f32>(h, conv);
}

// 3D physical surface blisters, organic pop splatter, and normal-only expanding ripples.
struct BubbleHit {
    slope: vec2<f32>,
    dome: f32,
    glint: f32,
    pop: f32,
}

fn liquid_bubbles(
    xz: vec2<f32>,
    flow: vec2<f32>,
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
    let size_m = max(liquid.bubbles_cfg.y, 0.05);
    let speed = max(liquid.bubbles_cfg.z, 0.1);
    let dist_fade = 1.0 - smoothstep(16.0, 48.0, cam_dist);
    if dist_fade <= 0.001 {
        return out;
    }

    let cell_m = size_m * 3.1;
    let p = (xz - flow * (t * 0.32)) / cell_m;
    let cell = floor(p);
    let f = fract(p);

    for (var j = -1; j <= 1; j = j + 1) {
        for (var i = -1; i <= 1; i = i + 1) {
            let g = vec2<f32>(f32(i), f32(j));
            let c = cell + g;
            let h = liq_hash22(c);
            let h2 = liq_hash21(c + vec2<f32>(19.3, 47.1));
            let local_density = clamp(density + contact_t * 0.30, 0.0, 1.0);
            if h2 > local_density * 0.66 {
                continue;
            }
            let rate = (0.30 + 0.45 * h.x) * speed;
            let cycle = t * rate + h.y * 17.0;
            let gen = floor(cycle);
            let phase = fract(cycle);

            let pos = liq_hash22(c * 1.37 + vec2<f32>(gen * 13.1, gen * 7.7)) * 0.72 + vec2<f32>(0.14);
            let dvec = f - (g + pos);
            let dist = length(dvec);
            let max_r = 0.08 + 0.17 * liq_hash21(c + vec2<f32>(gen * 3.1, 11.7));

            if phase < 0.70 {
                // Growing 3D spherical blister dome.
                let grow = smoothstep(0.0, 0.24, phase) * (0.65 + 0.35 * smoothstep(0.24, 0.68, phase));
                let r = max_r * grow;
                if dist < r && r > 0.008 {
                    let u = dist / r;
                    let dome_h = sqrt(max(1.0 - u * u, 0.0));
                    let radial = dvec / max(dist, 1e-4);
                    let strength = 2.5 * grow * (1.0 - smoothstep(0.85, 1.0, u));
                    out.slope = out.slope + radial * (u / max(dome_h, 0.28)) * strength;
                    out.dome = max(out.dome, dome_h * grow);
                    let thin_rim = smoothstep(0.74, 0.92, u) * (1.0 - smoothstep(0.92, 1.0, u));
                    out.glint = max(out.glint, thin_rim * grow);
                }
            } else {
                // Burst phase: expanding normal-only concentric ripple + brief organic splatter.
                let pt = (phase - 0.70) / 0.30;
                let wave_r = max_r * (0.75 + pt * 2.3);
                let band = max_r * 0.85;
                let dr = dist - wave_r;
                if abs(dr) < band {
                    let env = exp(-dr * dr / max(band * band * 0.18, 1e-4)) * (1.0 - pt);
                    let osc = cos(dr / max(max_r * 0.28, 0.02) * 3.14159);
                    let radial = dvec / max(dist, 1e-4);
                    out.slope = out.slope + radial * (osc * env * 1.15);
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
    let fade = (1.0 - smoothstep(10.0, 34.0, cam_dist)) * strength;
    if fade <= 0.001 {
        return vec2<f32>(0.0);
    }
    var slope = vec2<f32>(0.0);
    let cell_m = 1.35;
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
                let env = exp(-dr * dr / 0.0028) * (1.0 - ph) * smoothstep(0.0, 0.08, ph);
                let wave = sin(dr * 48.0) * env;
                slope = slope + (dvec / max(dist, 1e-4)) * wave;
            }
        }
    }
    return slope * (0.42 * fade);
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
    let flow = liquid_flow_vec(body, liquid);

    let view_vec = view.world_position - world;
    let cam_dist = length(view_vec);
    let v_dir = view_vec / max(cam_dist, 1e-4);
    let up = vec3<f32>(0.0, 1.0, 0.0);

    // Real scene depth from the depth prepass behind a transparent liquid
    // fragment. Opaque liquids (such as swamps with shoreline blend bands over
    // them) read the baked water field's depth instead so they do not read
    // their own depth from the prepass.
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
    let edge_warp = (liq_fbm3((xz - flow * (t * 0.15)) * 1.45) - 0.5) * 0.24;
    let depth_contact = select(99.0, v_depth * 1.5, has_depth);
    let raw_contact = min(min(p.contact, depth_contact), max(p.edge, 0.0) + 0.05);
    let contact_d = max(raw_contact + edge_warp, 0.0);
    let contact_reach = max(liquid.contact_iri.x, 0.08);
    let contact_t = 1.0 - smoothstep(0.0, contact_reach, contact_d);

    // Procedural viscous waves + normal via finite differences.
    let eps = clamp(0.04 + cam_dist * 0.0025, 0.04, 0.24);
    let hc = liquid_height_at(xz, flow, liquid, t);
    let hx = liquid_height_at(xz + vec2<f32>(eps, 0.0), flow, liquid, t);
    let hz = liquid_height_at(xz + vec2<f32>(0.0, eps), flow, liquid, t);
    let dist_damp = 1.0 - 0.60 * smoothstep(25.0, 120.0, cam_dist);
    let slope_gain = liquid.waves_cfg.x * mix(0.75, 1.05, liquid.scatter.a) * dist_damp;
    var slope = vec2<f32>(hx.x - hc.x, hz.x - hc.x) / eps * slope_gain;

    // 3D surface bubble blisters + normal-only pop ripples.
    let bub = liquid_bubbles(xz, flow, liquid, t, cam_dist, contact_t);
    slope = slope + bub.slope;

    // Optional calm raindrop rings for outdoor rain areas.
    let rain_slope = liquid_rain_rings(xz, liquid.glow_light.w, t, cam_dist);
    slope = slope + rain_slope;

    // Floating scum / organic algae / froth film / cooling basalt crust layer.
    let film_cov = liquid.film_col.a;
    var film_mask = 0.0;
    var crust_crack = 0.0;
    if film_cov > 0.002 {
        let f_scale = max(liquid.film_cfg.y, 0.2);
        let f_pos = (xz - flow * (t * 0.28)) / f_scale;
        let warp = vec2<f32>(
            liq_fbm3(f_pos * 0.55 + vec2<f32>(1.3, 4.1)) - 0.5,
            liq_fbm3(f_pos * 0.55 + vec2<f32>(7.9, 2.7)) - 0.5,
        ) * 1.25;
        let organic = liq_fbm3(f_pos + warp);
        let detail = liq_vnoise((f_pos + warp) * 4.5);
        let speck = liq_vnoise((f_pos + warp) * 11.5);
        let patch_n = organic * 0.62 + detail * 0.26 + speck * 0.12;
        let edge_bias = liquid.film_cfg.z;
        let near_bank = 1.0 - smoothstep(0.0, max(f_scale * 2.2, 2.4), raw_contact);
        let local_cov = clamp(film_cov + edge_bias * (near_bank - 0.35), 0.0, 0.88);
        let thresh = 1.0 - local_cov;
        film_mask = smoothstep(thresh - 0.10, thresh + 0.10, patch_n);
        if liquid.film_cfg.w > 0.7 {
            let vor = liq_voronoi(f_pos * 1.15 + warp * 0.55);
            let crack = 1.0 - smoothstep(0.02, 0.16, vor.edge);
            crust_crack = crack;
            film_mask = film_mask * (1.0 - crack * 0.92);
        }
        slope = slope * mix(1.0, 0.40, film_mask);
    }

    let n = safe_normalize(vec3<f32>(-slope.x, 1.0, -slope.y), up);
    let ndotv = max(dot(n, v_dir), 0.001);

    // Spatially continuous area lighting (no per-room lightmap tile seams).
    let light = water_light(world);
    let env_level = max(light.level, 0.16);

    // Optical body colour: rich shallow-to-deep transition + convective tonal depth.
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
    let vol_depth_mod = mix(0.52, 1.32, hc.y);
    body_col = body_col * vol_depth_mod;

    // Internal volumetric scatter and wave-peak translucency.
    let scatter_col = liquid.scatter.rgb;
    let peak_t = smoothstep(0.35, 0.80, hc.x);
    let sss_dir = pow(clamp(dot(v_dir, safe_normalize(-light.sun_dir + n * 0.45, n)), 0.0, 1.0), 3.0);
    let sss = liquid.crest.rgb * (liquid.foam.a * peak_t * (0.35 + 0.65 * sss_dir) * env_level);

    // Screen-space refraction with Beer-Lambert extinction + murkiness blend.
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
}

    // Ripple-facing shading lift.
    if liquid.surface.x > 0.0 {
        volume_col = volume_col * clamp(1.0 + liquid.surface.x * (ndotv - v_dir.y), 0.72, 1.38);
    }

    // Floating film / scum / crust albedo and roughness modulation.
    let film_lit = liquid.film_col.rgb * (env_level * (0.62 + 0.38 * max(dot(n, light.sun_dir), 0.0)));
    let surf_base = mix(volume_col, film_lit, film_mask * 0.88);
    let eff_rough = clamp(mix(liquid.absorption.a, liquid.film_cfg.x, film_mask), 0.02, 0.95);

    // Reflections: physical Schlick Fresnel + KOTOR cube map / sky + thin-film iridescence.
    let f0_scalar = mix(0.024, 0.05, clamp(liquid.contact_iri.y, 0.0, 1.0));
    let fresnel_phys = (f0_scalar + (1.0 - f0_scalar) * pow(1.0 - ndotv, 4.5) / (1.0 + 2.2 * eff_rough)) * liquid.deep.a;
    let fresnel = clamp(mix(fresnel_phys, 1.0, liquid.look.x) * (1.0 - film_mask * 0.78), 0.0, 0.92);
    let bounced = reflect(-v_dir, n);
    let mirrored = normalize(vec3<f32>(bounced.x, max(bounced.y, 0.04), bounced.z));
    var refl = water_sky(mirrored, eff_rough * 2.0, liquid) * max(env_level, 0.22);

    // Thin-film rainbow iridescence (oil slicks and chemical films).
    let iri_strength = liquid.contact_iri.y * (1.0 - film_mask * 0.8);
    if iri_strength > 0.002 {
        let film_nm = liquid.contact_iri.z * (0.65 + 0.85 * liq_fbm3((xz - flow * (t * 0.2)) * 0.85));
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
    spec = min(spec, vec3<f32>(5.0)) * (1.0 - film_mask * 0.80);

    // Self-emission (HDR glow): high-contrast convective currents so glowing
    // liquids keep dark glossy troughs and glowing bright eddies.
    let glow_str = liquid.glow.a;
    var emissive = vec3<f32>(0.0);
    if glow_str > 0.001 {
        let pulse = liquid.glow_light.x;
        let conv_curve = mix(1.0, 0.18 + 1.32 * pow(hc.y, 1.45) + 0.35 * peak_t, pulse);
        let crust_keep = 1.0 - film_mask * liquid.film_cfg.w;
        let view_depth = mix(0.55, 1.12, pow(ndotv, 0.65));
        let hot_spots = 1.0 + crust_crack * 1.85 + bub.dome * 0.55 + bub.pop * 0.90;
        emissive = liquid.glow.rgb * (glow_str * conv_curve * crust_keep * view_depth * hot_spots);
    }

    // Contact froth / meniscus where liquid meets rocks, banks, roots, pillars, or ice.
    var froth = 0.0;
    let contact_str = liquid.bubbles_cfg.w;
    if contact_str > 0.002 && contact_t > 0.002 {
        let cf_uv1 = (xz - flow * (t * 0.22)) * 0.68;
        let cf_uv2 = (xz + flow * (t * 0.11)) * 1.45 + vec2<f32>(0.37, 0.71);
        let s1 = textureSampleLevel(water_foam_texture, water_spectrum_sampler, cf_uv1, 0.5);
        let s2 = textureSampleLevel(water_foam_texture, water_spectrum_sampler, cf_uv2, 0.5);
        let lace = smoothstep(0.24, 0.78, s1.r * 0.55 + s2.g * 0.45);
        let meniscus = smoothstep(0.60, 0.98, contact_t);
        froth = clamp((contact_t * (0.35 + 0.85 * lace) + meniscus * 0.35) * contact_str, 0.0, 1.0);
    }
    let pop_froth = bub.pop * mix(0.28, 0.78, clamp(glow_str, 0.0, 1.0));
    let total_froth = clamp(max(froth, pop_froth), 0.0, 1.0);
    let froth_lit = liquid.foam.rgb * (env_level * 0.65 + light.sun * 0.35)
        + liquid.glow.rgb * (glow_str * 0.75);

    var lit_rgb = mix(surf_base, refl, fresnel) + spec + emissive;
    lit_rgb = lit_rgb + (refl * 0.45 + spec * 0.35) * (bub.glint * 0.55);
    var out_rgb = mix(lit_rgb, froth_lit, total_froth * 0.82);

    // Soft shoreline / shallow-edge alpha feathering so polygon seams vanish.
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
// Turns flat stepping-stone or frozen-crust geometry into unmistakable frozen
// crystalline ice: cool pale frosty rime encrusting jagged plates and bank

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
    let flow = liquid_flow_vec(body, liquid);

    let view_vec = view.world_position - world;
    let cam_dist = length(view_vec);
    let v_dir = view_vec / max(cam_dist, 1e-4);
    let geom_n = safe_normalize(in.world_normal, vec3<f32>(0.0, 1.0, 0.0));

    // Domain-warped jagged ice fracture plates (organic river-ice cracks, NEVER
    // regular hexagonal tiles!). Uses just 2 fast single-pass Voronoi calls +
    // sharp ridged fBM for fine splinters.
    let crys_m = max(liquid.solid_cfg.x, 0.14);
    let j_warp = vec2<f32>(
        liq_fbm3(xz * 1.15 + vec2<f32>(3.1, 7.4)) - 0.5,
        liq_fbm3(xz * 1.15 + vec2<f32>(11.9, 2.3)) - 0.5,
    ) * (crys_m * 0.78);
    let w_xz = xz + j_warp;

    let v1 = liq_voronoi(w_xz / crys_m);
    // Sharp ridged secondary splinter network (zero extra 3x3 loop!).
    let r_n1 = 1.0 - abs(liq_fbm3(w_xz / (crys_m * 0.55) + vec2<f32>(4.3, 9.1)) * 2.0 - 1.0);
    let splinter = pow(clamp(r_n1, 0.0, 1.0), 7.0);

    // Crisp jagged crystal facet normals + beveled crack lips + fine ice grain.
    let facet1 = (liq_hash22(vec2<f32>(v1.id * 91.7, v1.id * 37.3)) - vec2<f32>(0.5)) * 0.58;
    let bevel_1 = (1.0 - smoothstep(0.0, 0.11, v1.edge)) * v1.rel * 0.85;
    let micro_n = vec2<f32>(
        liq_vnoise(xz * 8.5 + vec2<f32>(0.18, 0.0)) - liq_vnoise(xz * 8.5 - vec2<f32>(0.18, 0.0)),
        liq_vnoise(xz * 8.5 + vec2<f32>(0.0, 0.18)) - liq_vnoise(xz * 8.5 - vec2<f32>(0.0, 0.18)),
    ) * 0.85;
    let n_slope = facet1 + bevel_1 + micro_n;
    let n = safe_normalize(vec3<f32>(geom_n.x - n_slope.x, max(geom_n.y, 0.50), geom_n.z - n_slope.y), geom_n);
    let ndotv = max(dot(n, v_dir), 0.001);

    // Internal parallax depth into the frozen crystal slab (ice IOR = 1.31).
    let refr_dir = refract(-v_dir, n, 1.0 / 1.31);
    let p_step = refr_dir.xz / max(abs(refr_dir.y), 0.32);
    let deep_v1 = liq_voronoi((w_xz + p_step * 0.22) / (crys_m * 1.15) + vec2<f32>(2.1, 6.4));
    let internal_crack = 1.0 - smoothstep(0.0, 0.065, deep_v1.edge);
    let trapped_bubbles = smoothstep(0.11, 0.02, deep_v1.dist) * smoothstep(0.42, 0.85, deep_v1.id);

    // Surface fracture lines (sharp icy-white shoulders + glowing deep fissures).
    let crack_1 = 1.0 - smoothstep(0.0, 0.045, v1.edge);
    let deep_fissure = clamp(crack_1 * 0.95 + internal_crack * 0.72 + splinter * 0.45, 0.0, 1.35);

    // Live acid flowing and pulsing gently underneath the translucent ice.
    let under_flow = liq_fbm3((xz - flow * (t * 0.38)) / 1.85);
    let under_pulse = 0.55 + 0.65 * under_flow;

    // Deep glossy frozen-glass body: dark cool emerald-teal in thick clear ice
    // pockets, with the acid's yellow-green glowing richly from DEEP INSIDE and
    // burning vividly up through the jagged fissures!
    let translucency = liquid.solid_cfg.y;
    let frost_col = liquid.solid_col.rgb;
    let dark_ice_tint = mix(vec3<f32>(0.025, 0.065, 0.060), liquid.deep.rgb * 0.30, 0.50);
    let clarity = smoothstep(0.20, 0.82, liq_fbm3(xz * 0.65 + vec2<f32>(5.1, 1.7)));
    let internal_acid = liquid.glow.rgb * (
        max(liquid.glow.a, 0.55)
        * translucency
        * (0.14 + 0.36 * clarity + deep_fissure * 1.05)
        * under_pulse
    );

    // Cool pale icy frost and hoarfrost rime: broken crystalline rime encrusting
    // the bank/rock perimeter, crisp white-icy shoulders along fractures, and
    // wind-scoured hoarfrost patches across the crystal slab.
    let frost_str = liquid.solid_col.a;
    let bank_d = max(p.edge, 0.0);
    let rime_break = liq_fbm3(xz * 3.4 + vec2<f32>(2.7, 8.1));
    let near_bank = (1.0 - smoothstep(0.0, 1.35, bank_d + (liq_fbm3(xz * 1.9) - 0.5) * 0.55)) * (0.45 + 0.75 * rime_break);
    let near_rock = (1.0 - smoothstep(0.0, 1.25, p.contact + (liq_fbm3(xz * 2.2) - 0.5) * 0.45)) * (0.45 + 0.75 * rime_break);
    let perimeter_rime = clamp(max(near_bank, near_rock), 0.0, 1.0);

    let shoulder_1 = smoothstep(0.15, 0.02, v1.edge) * (1.0 - crack_1 * 0.45);
    let snow_drift = smoothstep(0.46, 0.84, liq_fbm3(xz * 1.45 + vec2<f32>(9.2, 4.7)));
    let fine_rime = liq_vnoise(xz * 7.5 + vec2<f32>(v1.id * 4.0, 1.7));
    let tex_bright = dot(decode_22(base_tex.rgb), LUMA);

    let frost_mask = clamp(
        (perimeter_rime * 0.82
         + shoulder_1 * 0.72
         + splinter * 0.48
         + snow_drift * 0.44
         + fine_rime * 0.24
         + tex_bright * 0.25
         + trapped_bubbles * 0.65)
        * frost_str,
        0.0,
        0.92,
    );

    // Subtle yellow-green acid corrosion fizz right where live acid wets the ice edges.
    let fizz_str = liquid.contact_iri.w;
    let cf = textureSampleLevel(water_foam_texture, water_spectrum_sampler, (xz - flow * (t * 0.22)) * 0.85, 0.5);
    let fizz_zone = clamp(near_rock * 0.55 + crack_1 * 0.65, 0.0, 1.0);
    let fizz = smoothstep(0.42, 0.82, cf.r * 0.6 + cf.g * 0.4) * fizz_zone * fizz_str;

    // Area lighting (cool icy ambient floor so frozen ice reads crisply even
    // after the acid pool's yellow light turns off).
    let light = water_light(world);
    let room_lit = max(light.level, 0.32);

    // Glossy frozen-crystal Fresnel reflection vs powdery matte hoarfrost rime.
    let rough = mix(0.05, 0.58, frost_mask);
    let f0 = 0.04;
    let fresnel = clamp(f0 + (1.0 - f0) * pow(1.0 - ndotv, 4.0) / (1.0 + 1.8 * rough), 0.0, 0.92);
    let bounced = reflect(-v_dir, n);
    let mirrored = normalize(vec3<f32>(bounced.x, max(bounced.y, 0.06), bounced.z));
    let sky_raw = water_sky(mirrored, rough * 1.6, liquid);
    let ice_refl = mix(sky_raw * 1.15, frost_col * 0.68, 0.48) * max(room_lit * 1.25, 0.42);

    // Sharp crystalline specular glints off jagged crystal faces.
    let f0_vec = vec3<f32>(f0);
    let key1 = normalize(vec3<f32>(0.32, 0.72, -0.61));
    let key2 = normalize(vec3<f32>(-0.48, 0.65, 0.58));
    var spec = (ggx_spec(n, v_dir, key1, max(rough, 0.035), f0_vec) * 1.8
              + ggx_spec(n, v_dir, key2, max(rough, 0.045), f0_vec) * 0.95) * frost_col * room_lit;
    let room = mesh_room(in.instance_index);
    spec = spec + fight_highlights_pbr(world, n, geom_n, v_dir, max(rough, 0.06), f0_vec, room, no_casters(), in.position.xy);
@if(FITTED_LIGHTS) {
    if cam_dist < 55.0 {
        let fl = fitted_lights(world, n, n, geom_n, true, room, no_casters(), 0.0, 0.0, 0.0, false, true, true, v_dir, max(rough, 0.07), f0_vec);
        spec = spec + fl.spec * 1.15;
    }
}
    spec = min(spec, vec3<f32>(4.5));

    // Combine: dark glossy translucent ice core + internal yellow-green acid glow +
    // crisp cool pale icy hoarfrost + glassy Fresnel reflections + jagged facet specular!
    let rime_lit = frost_col * (room_lit * 0.78 + 0.12)
        + liquid.glow.rgb * (0.08 * translucency * under_pulse);
    let ice_interior = dark_ice_tint * room_lit + internal_acid;
    let ice_body = mix(ice_interior, rime_lit, frost_mask * 0.78);
    let with_refl = mix(ice_body, ice_refl, fresnel * (1.0 - frost_mask * 0.52)) + spec;
    let fizz_col = liquid.foam.rgb * (room_lit * 0.55) + liquid.glow.rgb * (max(liquid.glow.a, 0.5) * 0.72);
    var out_rgb = mix(with_refl, fizz_col, fizz * 0.65);

    if !linear_output {
        out_rgb = encode_22(clamp(out_rgb, vec3<f32>(0.0), vec3<f32>(1.0)));
    }
    return vec4<f32>(out_rgb, 1.0);
}
