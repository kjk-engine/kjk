// The screens over the world in gamma space (`ui_composite.rs`), with an
// optional seamless transition wipe between the previous menu snapshot and the
// new campaign's screens.

#import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput

struct CompositeSettings {
    // x: brightness gamma, y: transition progress (< 0.0 when inactive),
    // z: wipe direction (+1.0 left-to-right, -1.0 right-to-left), w: 1.0
    // when the screens are left out (a photo mode screenshot), else 0.0.
    params: vec4<f32>,
    // rgb: incoming campaign's accent glow along the wipe edge; w: how far
    // the low health vignette has crept in, 0 to 1 (`low_health`).
    tint: vec4<f32>,
};

// Both encoded; the screens premultiplied.
@group(0) @binding(0) var world: texture_2d<f32>;
@group(0) @binding(1) var screens: texture_2d<f32>;
@group(0) @binding(2) var previous: texture_2d<f32>;
@group(0) @binding(3) var nearest: sampler;
@group(0) @binding(4) var<uniform> settings: CompositeSettings;

// The low health vignette (`low_health`): red at the screen's edges,
// thinning towards the middle, never opaque, and never more than a quarter
// of the way in. Its edge is a superellipse in the screen's own shares
// (`|x|^4 + |y|^4`, x and y from -1 to 1 across and down), so the clear
// middle is an oval as wide as the screen is: wider on an ultrawide screen.
// The edge passes a quarter of the way in at the corners (0.5946 is
// `0.5 * 2^(1/4)`) and less elsewhere. `amount` creeps it in from the edges:
// at 0 none shows, at 1 it reaches its edge.
const VIGNETTE_RED: vec3<f32> = vec3(0.55, 0.0, 0.0);
const VIGNETTE_MOST: f32 = 0.6;
const VIGNETTE_INNER: f32 = 0.5946;

fn vignette(uv: vec2<f32>, amount: f32) -> f32 {
    if amount <= 0.0 {
        return 0.0;
    }
    let p = abs(uv * 2.0 - 1.0);
    let d = pow(pow(p.x, 4.0) + pow(p.y, 4.0), 0.25);
    let inner = mix(1.0, VIGNETTE_INNER, amount);
    let k = clamp((d - inner) / (1.0 - VIGNETTE_INNER), 0.0, 1.0);
    return k * k * VIGNETTE_MOST * amount;
}

@fragment
fn fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let below = textureSample(world, nearest, in.uv);
    let curr = textureSample(screens, nearest, in.uv);
    var over = curr;

    let progress = settings.params.y;
    if progress >= 0.0 && progress < 1.0 {
        let prev = textureSample(previous, nearest, in.uv);
        // Snappy cubic ease-out so the wipe responds immediately on click.
        let inv = 1.0 - progress;
        let t = 1.0 - inv * inv * inv;
        // Subtle cinematic diagonal Star Wars wipe.
        let diag = in.uv.x * 0.85 + in.uv.y * 0.15;
        let coord = select(1.0 - diag, diag, settings.params.z > 0.0);
        let feather = 0.20;
        let edge = mix(-0.05, 1.15, t);
        let reveal = 1.0 - smoothstep(edge - feather, edge + feather, coord);
        over = mix(prev, curr, reveal);

        // Luminous energy frontier tinted in the incoming campaign's colour,
        // fading in quickly and out smoothly at the end of the sweep.
        let dist = (coord - edge) / 0.06;
        let band = exp(-dist * dist);
        let envelope = sin(progress * 3.14159265);
        let glow = settings.tint.rgb * band * envelope * 0.38 * max(over.a, 0.25);
        over = vec4(over.rgb + glow, over.a);
    }

    if settings.params.w > 0.5 {
        over = vec4(0.0);
    }

    // The vignette reddens the world under the screens, so every screen
    // and HUD element draws over it; a photo mode shot leaves it out.
    var world_rgb = below.rgb;
    if settings.params.w < 0.5 {
        world_rgb = mix(world_rgb, VIGNETTE_RED, vignette(in.uv, settings.tint.w));
    }
    let blended = over.rgb + (1.0 - over.a) * world_rgb;
    let shown = pow(clamp(blended, vec3(0.0), vec3(1.0)), vec3(1.0 / settings.params.x));
    return vec4(shown, below.a);
}
