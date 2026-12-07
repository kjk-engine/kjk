// The screens laid over the world's frame in gamma space, shared by every pass
// that draws them: `ui_composite.wesl` on its own, and `rolloff.wesl` and
// `sharpen.wesl` when one of them draws the screens in the same pass
// (`ui_composite.rs`). Loaded by `ui_composite::load_over_shader`.

// The screens and the world at `uv`, with the brightness gamma applied.
//
// `screens` and `previous` are encoded, and the screens are premultiplied.
// `settings.x` is the brightness gamma. `settings.y` is the transition's
// progress, below 0 when there is no transition. `settings.z` is the wipe's
// direction: +1 wipes left to right and -1 right to left. `settings.w` is 1
// when the screens are left out (a photo mode screenshot) and 0 otherwise.
// `tint` is the incoming campaign's accent glow along the wipe's edge.
fn screens_over(
    screens: texture_2d<f32>,
    previous: texture_2d<f32>,
    nearest: sampler,
    uv: vec2<f32>,
    settings: vec4<f32>,
    tint: vec3<f32>,
    below: vec3<f32>,
) -> vec3<f32> {
    let curr = textureSample(screens, nearest, uv);
    var over = curr;

    let progress = settings.y;
    if progress >= 0.0 && progress < 1.0 {
        let prev = textureSample(previous, nearest, uv);
        // Snappy cubic ease-out so the wipe responds immediately on click.
        let inv = 1.0 - progress;
        let t = 1.0 - inv * inv * inv;
        // Subtle cinematic diagonal Star Wars wipe.
        let diag = uv.x * 0.85 + uv.y * 0.15;
        let coord = select(1.0 - diag, diag, settings.z > 0.0);
        let feather = 0.20;
        let edge = mix(-0.05, 1.15, t);
        let reveal = 1.0 - smoothstep(edge - feather, edge + feather, coord);
        over = mix(prev, curr, reveal);

        // Luminous energy frontier tinted in the incoming campaign's colour,
        // fading in quickly and out smoothly at the end of the sweep.
        let dist = (coord - edge) / 0.06;
        let band = exp(-dist * dist);
        let envelope = sin(progress * 3.14159265);
        let glow = tint * band * envelope * 0.38 * max(over.a, 0.25);
        over = vec4<f32>(over.rgb + glow, over.a);
    }

    if settings.w > 0.5 {
        over = vec4<f32>(0.0);
    }

    let blended = over.rgb + (1.0 - over.a) * below;
    var shown = clamp(blended, vec3<f32>(0.0), vec3<f32>(1.0));
    // A gamma of 1 leaves the frame as it is, so the power is skipped.
    if abs(settings.x - 1.0) > 1e-4 {
        shown = pow(shown, vec3<f32>(1.0 / settings.x));
    }
    return shown;
}
