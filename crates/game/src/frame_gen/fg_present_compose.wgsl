// Synchronous render-thread UI, deferred film noise, brightness gamma, and
// debug pacing composition for FSR 3.1 Frame Generation (`compose.rs`).
// Matches `ui_over.wesl` and `video_effect.wesl` pixel-for-pixel in encoded
// (gamma) space, writing raw encoded values to a non-sRGB view alias.

@group(0) @binding(0) var scene_tex: texture_2d<f32>;
@group(0) @binding(1) var screens_tex: texture_2d<f32>;
@group(0) @binding(2) var previous_tex: texture_2d<f32>;

struct ComposeUniform {
    // x: gamma, y: wipe progress (<0 inactive), z: wipe direction, w: bare (1.0 omits UI)
    settings: vec4<f32>,
    // xyz: wipe frontier accent tint, w: deferred film noise strength
    tint_noise: vec4<f32>,
    // x: noise_seed, y: has_ui (0/1), z: pacing_debug (0/1), w: debug_frame_index
    flags: vec4<u32>,
}
@group(0) @binding(3) var<uniform> u: ComposeUniform;

@vertex
fn vs(@builtin(vertex_index) id: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(
        f32(i32(id & 1u) * 4 - 1),
        f32(i32(id & 2u) * (-2) + 1),
        0.5,
        1.0,
    );
}

// Identical PRNG hash to `video_effect.wesl::random`.
fn film_random(pixel: vec2<u32>, seed: u32) -> vec3<f32> {
    var h = pixel.x * 1973u + pixel.y * 9277u + seed * 26699u;
    var out = vec3<f32>(0.0);
    for (var channel = 0; channel < 3; channel++) {
        h = (h ^ 61u) ^ (h >> 16u);
        h = h * 9u;
        h = h ^ (h >> 4u);
        h = h * 0x27d4eb2du;
        h = h ^ (h >> 15u);
        out[channel] = f32(h & 0xffffu) / 65535.0;
    }
    return out;
}

@fragment
fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let pixel = vec2<i32>(pos.xy);
    var below = textureLoad(scene_tex, pixel, 0).rgb;

    // Deferred VideoEffect procedural film noise applied before UI so HUD stays clean.
    if u.tint_noise.w > 0.0001 {
        below = clamp(
            below + film_random(vec2<u32>(pixel), u.flags.x) * u.tint_noise.w,
            vec3<f32>(0.0),
            vec3<f32>(1.0),
        );
    }

    var shown = below;
    if u.flags.y != 0u {
        let dims = max(vec2<f32>(textureDimensions(scene_tex, 0)), vec2<f32>(1.0));
        let ui_dims = vec2<i32>(textureDimensions(screens_tex, 0));
        let ui_px = clamp(pixel, vec2<i32>(0), max(ui_dims - vec2<i32>(1), vec2<i32>(0)));
        let curr = textureLoad(screens_tex, ui_px, 0);
        var over = curr;

        let progress = u.settings.y;
        if progress >= 0.0 && progress < 1.0 {
            let prev_dims = vec2<i32>(textureDimensions(previous_tex, 0));
            let prev_px = clamp(pixel, vec2<i32>(0), max(prev_dims - vec2<i32>(1), vec2<i32>(0)));
            let prev = textureLoad(previous_tex, prev_px, 0);
            let uv = pos.xy / dims;
            let inv = 1.0 - progress;
            let t = 1.0 - inv * inv * inv;
            let diag = uv.x * 0.85 + uv.y * 0.15;
            let coord = select(1.0 - diag, diag, u.settings.z > 0.0);
            let feather = 0.20;
            let edge = mix(-0.05, 1.15, t);
            let reveal = 1.0 - smoothstep(edge - feather, edge + feather, coord);
            over = mix(prev, curr, reveal);

            let dist = (coord - edge) / 0.06;
            let band = exp(-dist * dist);
            let envelope = sin(progress * 3.14159265);
            let glow = u.tint_noise.xyz * band * envelope * 0.38 * max(over.a, 0.25);
            over = vec4<f32>(over.rgb + glow, over.a);
        }

        if u.settings.w > 0.5 {
            over = vec4<f32>(0.0);
        }

        let blended = over.rgb + (1.0 - over.a) * below;
        shown = clamp(blended, vec3<f32>(0.0), vec3<f32>(1.0));
        if abs(u.settings.x - 1.0) > 1e-4 {
            shown = pow(shown, vec3<f32>(1.0 / u.settings.x));
        }
    }

    // Optional AMD-style pacing lines (`KJK_FG_DEBUG=pacing`).
    if u.flags.z != 0u {
        let a = f32(u.flags.w & 1u);
        let b = f32((~u.flags.w) & 1u);
        if pos.x < 16.0 {
            return vec4<f32>(b, a, b, 1.0);
        }
        if pos.x < 32.0 {
            return vec4<f32>(a, a, a, 1.0);
        }
    }

    return vec4<f32>(shown, 1.0);
}
