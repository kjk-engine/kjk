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
    // The two target glows (`target_glow`): rgb their colours, w how far
    // each has faded in, 0 to 1. The first is the mask's red channel, the
    // second its green.
    glow_red: vec4<f32>,
    glow_green: vec4<f32>,
};

// Both encoded; the screens premultiplied.
@group(0) @binding(0) var world: texture_2d<f32>;
@group(0) @binding(1) var screens: texture_2d<f32>;
@group(0) @binding(2) var previous: texture_2d<f32>;
@group(0) @binding(3) var nearest: sampler;
@group(0) @binding(4) var<uniform> settings: CompositeSettings;
@group(0) @binding(5) var glow_mask: texture_2d<f32>;
@group(0) @binding(6) var mask_sampler: sampler;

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

// The target glow (`target_glow`): light that seems to come off the
// target's outline. The mask holds the outline filled in where the target
// is seen (red or green), the target's distance from the camera there
// (blue, times the outline's share), and the distance of the nearest other
// surface (alpha, nothing drawn reading 0). Around each pixel the mask is
// read on three rings, out to `GLOW_REACH` pixels of a 1080-high window,
// and the nearer rings weigh more. Next to a straight outline that average
// is a half, and it falls to nothing at the reach. Doubled, and raised to
// the power 1.5, it is the glow's strength. A tap counts only while the
// surface at the pixel is no nearer than the outline it reads
// (`GLOW_DEPTH_SLACK`): the glow never shows in front of a wall or of
// someone before the target, as light behind them would not. The glow is
// strongest at the outline and fades out from it, it is never drawn inside
// the outline, and it is never more than `GLOW_MOST` opaque.
const GLOW_REACH: f32 = 4.0;
const GLOW_MOST: f32 = 0.75;
const GLOW_RING_TAPS: i32 = 12;
// How much nearer than the outline (metres, and a share of its distance) a
// surface may be and still take its glow: the floor at the target's feet
// and its own clothes' edges do.
const GLOW_DEPTH_SLACK: vec2<f32> = vec2<f32>(0.3, 0.03);

// The outline the mask holds at `uv` (red, green), as far as a surface
// `near` metres away may show its glow.
fn glow_tap(uv: vec2<f32>, near: f32) -> vec2<f32> {
    let m = textureSampleLevel(glow_mask, mask_sampler, uv, 0.0);
    let cover = m.r + m.g;
    if cover <= 0.001 {
        return vec2(0.0);
    }
    let far = m.b / cover;
    let shows = near >= far * (1.0 - GLOW_DEPTH_SLACK.y) - GLOW_DEPTH_SLACK.x;
    return select(vec2(0.0), m.rg, shows);
}

// How strongly each glow shows at `uv`: x the red channel's, y the green's.
fn glow(uv: vec2<f32>) -> vec2<f32> {
    let levels = vec2(settings.glow_red.w, settings.glow_green.w);
    if levels.x <= 0.0 && levels.y <= 0.0 {
        return vec2(0.0);
    }
    let size = vec2<f32>(textureDimensions(world));
    let reach = GLOW_REACH * size.y / 1080.0;
    let here = textureSampleLevel(glow_mask, nearest, uv, 0.0);
    let inside = clamp(here.rg, vec2(0.0), vec2(1.0));
    // The surface at this pixel: nothing drawn is as far as can be.
    let near = select(here.a, 1.0e6, here.a <= 0.0);
    var sum = glow_tap(uv, near) * 0.5;
    var weights = 0.5;
    for (var ring = 1; ring <= 3; ring++) {
        let out = f32(ring) / 3.0;
        // Each ring stands for the area round it, and weighs less further
        // out, as light does.
        let weight = out * exp(-2.5 * out * out);
        // Each ring is turned half a step from the one inside it.
        let turn = f32(ring) * 0.5;
        for (var tap = 0; tap < GLOW_RING_TAPS; tap++) {
            let angle = (f32(tap) + turn) * 6.2831853 / f32(GLOW_RING_TAPS);
            let offset = vec2(cos(angle), sin(angle)) * reach * out / size;
            sum += glow_tap(uv + offset, near) * weight;
            weights += weight;
        }
    }
    let spread = clamp(sum / weights * 2.0, vec2(0.0), vec2(1.0));
    // Inside the outline the glow is taken away. The mask is drawn at the
    // window's size with four samples a pixel, so the outline's edge is
    // as smooth as the scene's.
    let outside = vec2(1.0) - inside;
    return pow(spread, vec2(1.5)) * outside * GLOW_MOST * levels;
}

// `colour` shone onto `under` as much as `amount`: a screen blend, which
// lightens and never passes white.
fn shine(under: vec3<f32>, colour: vec3<f32>, amount: f32) -> vec3<f32> {
    return vec3(1.0) - (vec3(1.0) - under) * (vec3(1.0) - colour * amount);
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
        let glows = glow(in.uv);
        world_rgb = shine(world_rgb, settings.glow_red.rgb, glows.x);
        world_rgb = shine(world_rgb, settings.glow_green.rgb, glows.y);
    }
    let blended = over.rgb + (1.0 - over.a) * world_rgb;
    let shown = pow(clamp(blended, vec3(0.0), vec3(1.0)), vec3(1.0 / settings.params.x));
    return vec4(shown, below.a);
}
