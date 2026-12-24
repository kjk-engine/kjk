// The wound cap of a cut limb. It is split out of the main surface shader,
// `odyssey.wesl`, which imports it.

import bevy_pbr::render::mesh_view_bindings::{view, globals};
import kjk::odyssey_bindings::{base_sampler, base_texture};

@if(!PARTICLE_SURFACE) {

// The last steps of a surface's colour and alpha, after its light: the
// vertex colour, fog, the cut-outs, a clip's fade, the soft particles and
// an effect's glow. `lit` is the lit colour and `coverage` the alpha so
// far.
@if(WOUND_CAP) {
// 1-tap hardware bilinear 3D smooth noise using a shared 256x256 RGBA8 LUT bound
// to `base_texture` (R/G = z and z+1 slices of field A; B/A = field B).
// Zero sin(), zero loops — ~30x faster than procedural 3D Perlin ALU noise.
fn wound_noise3_pair(x: vec3<f32>) -> vec2<f32> {
    let p = floor(x);
    var f = fract(x);
    f = f * f * (3.0 - 2.0 * f);
    let uv = (p.xy + vec2<f32>(37.0, 239.0) * p.z) + f.xy;
    let s = textureSampleLevel(base_texture, base_sampler, (uv + vec2<f32>(0.5)) / 256.0, 0.0);
    let raw = vec2<f32>(mix(s.r, s.g, f.z), mix(s.b, s.a, f.z));
    // Match 3D gradient-noise standard deviation (~0.20) in one FMA.
    return clamp(vec2<f32>(0.5) + (raw - vec2<f32>(0.5)) * 1.22, vec2<f32>(0.0), vec2<f32>(1.0));
}

fn wound_noise3(p: vec3<f32>) -> f32 {
    return wound_noise3_pair(p).x;
}

fn wound_fbm3(p: vec3<f32>) -> f32 {
    return 0.56 * wound_noise3(p)
         + 0.29 * wound_noise3(p * 2.07 + vec3<f32>(17.3))
         + 0.15 * wound_noise3(p * 4.13 + vec3<f32>(41.7));
}

fn wound_ember_field(p: vec3<f32>) -> f32 {
    let w_xy = wound_noise3_pair(p * 24.0);
    let w_z = wound_noise3(p * 24.0 + vec3<f32>(53.1));
    let warp = vec3<f32>(w_xy.x, w_xy.y, w_z) - vec3<f32>(0.5);

    let q = p + warp * 0.026;

    let broad = wound_fbm3(q * 22.0);
    let mid   = wound_fbm3(q * 72.0);
    let grain = wound_noise3_pair(q * 310.0).y;

    return broad * 0.55 + mid * 0.32 + grain * 0.13;
}

// Stylized linear HDR blackbody-inspired slag emission ramp (evaluated pre-tonemapping).
fn wound_slag_color(h: f32) -> vec3<f32> {
    let red   = vec3<f32>(1.8, 0.055, 0.004);
    let ember = vec3<f32>(5.5, 0.55, 0.025);
    let gold  = vec3<f32>(10.0, 3.2, 0.32);
    let white = vec3<f32>(16.0, 10.0, 4.8);

    var c = mix(red, ember, smoothstep(0.0, 0.38, h));
    c = mix(c, gold, smoothstep(0.32, 0.75, h));
    return mix(c, white, smoothstep(0.72, 1.0, h));
}

struct WoundSample {
    albedo: vec3<f32>,
    emissive: vec3<f32>,
    alpha: f32,
}

// Procedural 3D planar wound material shared seamlessly across cap (`kind < 9.5`)
// and exterior molten-wrap collar (`kind >= 9.5`), with aggressive early-outs
// for transparent collar pixels, soot-only halo pixels, and cooled resting corpses.
fn eval_wound_cap(cut_uv: vec2<f32>, color_attr: vec4<f32>, age_s: f32, kind: f32) -> WoundSample {
    let is_collar = kind >= 9.5;
    let base_kind = select(kind, kind - 10.0, is_collar);
    let cut_seed = color_attr.g;
    let signed_z = color_attr.b;
    let seed_off = vec3<f32>(cut_seed * 19.7, cut_seed * 37.3, cut_seed * 11.1);
    let cut_local = vec3<f32>(cut_uv.x, cut_uv.y, signed_z) + seed_off;

    // The cut end of a garment (kind 4 for a lightsaber, 5 for a blade). The
    // vertex alpha is 1 where the garment is metal and 0 where it is cloth.
    let is_garment = base_kind >= 3.5;
    let is_cloth = is_garment && !is_collar && color_attr.a < 0.5;
    let is_cold = select(base_kind >= 1.5, base_kind >= 4.5, is_garment) || age_s < 0.0;

    // Cold blade cut (vibroblade / sword): 1-tap raw flesh/metal, zero collar.
    if is_cold {
        if is_collar {
            return WoundSample(vec3<f32>(0.0), vec3<f32>(0.0), 0.0);
        }
        let fine = wound_noise3(cut_local * 140.0);
        if is_cloth {
            // Torn fibres.
            let fibres = wound_noise3(vec3<f32>(cut_uv * 900.0, 0.0) + seed_off);
            let cloth = vec3<f32>(0.115, 0.102, 0.088) * (0.55 + 0.35 * fine + 0.45 * fibres);
            return WoundSample(cloth, vec3<f32>(0.0), 1.0);
        }
        let is_metal = base_kind >= 2.5;
        let raw_albedo = select(
            vec3<f32>(0.24, 0.055, 0.050) + vec3<f32>(0.10, 0.030, 0.025) * fine,
            vec3<f32>(0.36, 0.38, 0.42) + vec3<f32>(0.14, 0.15, 0.16) * fine,
            is_metal,
        );
        return WoundSample(raw_albedo, vec3<f32>(0.0), 1.0);
    }

    // Fast collar early-out BEFORE `wound_ember_field`: skips ember evaluation AND
    // downstream lighting/shadows (via early alpha discard) on ~45% of collar pixels,
    // and skips ember evaluation on another ~25% soot-only halo pixels.
    var wrap = 1.0;
    var char_mask = 0.0;
    var band_fade = 1.0;
    if is_collar {
        let plane_dist = abs(color_attr.r);
        if plane_dist >= 0.064 {
            return WoundSample(vec3<f32>(0.0), vec3<f32>(0.0), 0.0);
        }
        let reach_pair = wound_noise3_pair(cut_local * 19.0);
        let reach_n = 0.68 * reach_pair.x + 0.32 * wound_noise3(cut_local * 39.3 + vec3<f32>(17.3));
        let reach = mix(0.008, 0.050, smoothstep(0.32, 0.68, reach_n));
        let char_ext = mix(0.010, 0.020, reach_pair.y);
        if plane_dist >= reach + char_ext {
            return WoundSample(vec3<f32>(0.0), vec3<f32>(0.0), 0.0);
        }
        band_fade = 1.0 - smoothstep(0.056, 0.064, plane_dist);
        char_mask = 1.0 - smoothstep(reach * 0.45, reach + char_ext, plane_dist);
        wrap = 1.0 - smoothstep(reach * 0.15, reach, plane_dist);
    }

    let fine = wound_noise3(cut_local * 140.0);
    let char_albedo = vec3<f32>(0.024, 0.020, 0.018) + vec3<f32>(0.016, 0.014, 0.012) * fine;

    // Cooled resting corpse (`age_s >= 18.0`) or soot-only collar pixels (`wrap <= 0.001`):
    // skip `wound_ember_field` and `wound_slag_color` completely.
    if age_s >= 18.0 || (is_collar && wrap <= 0.001) {
        let alpha = select(1.0, clamp(char_mask * 0.90, 0.0, 0.98) * band_fade, is_collar);
        let alb = select(char_albedo, char_albedo * 0.85, is_collar);
        return WoundSample(alb, vec3<f32>(0.0), alpha);
    }

    let f = wound_ember_field(cut_local);
    let coverage = smoothstep(0.455, 0.515, f);
    let heat = smoothstep(0.450, 0.675, f);

    let burst = 1.0 + 1.6 * exp(-age_s * 8.0);
    let main_cool = 1.0 - 0.88 * smoothstep(3.0, 12.0, age_s);
    let tail_out = 1.0 - smoothstep(12.0, 18.0, age_s);
    let cooling = main_cool * tail_out;
    let slow_mod = 1.0 + 0.045 * sin(globals.time * 2.5 + cut_seed * 6.2831);
    var full_emissive = wound_slag_color(heat) * coverage * burst * cooling * slow_mod;
    // The skin below the clothes hangs on the closed end of a limb, with a
    // vertex alpha of 0 (`severing::with_skin`). It glows only next to the cut.
    if !is_garment && !is_collar && color_attr.a < 0.5 {
        full_emissive *= 1.0 - smoothstep(0.0, 0.02, abs(signed_z));
    }
    if is_cloth {
        // Cloth chars. Its few sparks are weak, and they are out after 2 s.
        full_emissive = wound_slag_color(heat * 0.45) * coverage * 0.35
            * (1.0 - smoothstep(0.3, 2.0, age_s));
    }

    if !is_collar {
        return WoundSample(char_albedo, full_emissive, 1.0);
    }

    let ext_emissive = full_emissive * pow(wrap, 1.35) * band_fade;
    let alpha = clamp(max(char_mask * 0.90, pow(wrap, 0.75) * coverage), 0.0, 0.98) * band_fade;
    return WoundSample(char_albedo * 0.85, ext_emissive, alpha);
}
}
}
