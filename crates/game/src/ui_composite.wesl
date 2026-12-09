// The screens over the world in gamma space (`ui_composite.rs`), with an
// optional seamless transition wipe between the previous menu snapshot and the
// new campaign's screens. The drawing itself is `ui_over.wesl`.

import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;
import kjk::ui_over::screens_over;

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
    // The medpac and stim effect (`stim_fx`): x the cyan vignette (0 to 1),
    // y its pulse (-1 to 1, above 0 inward), z the colour split (0 to 1),
    // w the lens punch (-0.05 to 0).
    stim_a: vec4<f32>,
    // x the corner blur (0 to 1), y the contrast boost (0 to 0.08), z the
    // highlights' lift (0 to 1), w seconds into the run.
    stim_b: vec4<f32>,
    // x the Force Heal's sparkles (0 to 1), y their own seconds, z and w
    // unused.
    stim_c: vec4<f32>,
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
const GLOW_REACH: f32 = 3.0;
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
    // The silhouettes write one over their distance, max blended, so the
    // nearest stays (`glow_shell.wesl`); resolved, both scale with the cover.
    if m.b <= 0.0 {
        return vec2(0.0);
    }
    let far = cover / m.b;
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

// The medpac and stim effect (`stim_fx`). None of it reaches the middle
// half of the screen: `stim_clear` is 0 inside the box half as wide and
// half as tall as the screen (its corners lie 0.595 out on the screen's
// rounded measure, `stim_out`), and rises to 1 on a rounded oval just
// outside it, so the crosshair and what it aims at stay sharp and the
// clear middle has no hard corners. `p` is the screen's own place,
// -1 to 1 across and down.
const STIM_BLUE: vec3<f32> = vec3(0.2196, 0.7412, 0.9725); // #38BDF8
const STIM_CYAN: vec3<f32> = vec3(0.0, 0.898, 1.0); // #00E5FF
// The vignette's most opacity, its inner edge and its outer edge (shares
// of the way from the middle to the screen's edge).
const STIM_ALPHA: f32 = 0.28;
const STIM_INNER: f32 = 0.55;
const STIM_OUTER: f32 = 1.0;
// How far a full pulse moves the inner edge in, and how far the noise
// ripples it.
const STIM_PULSE_REACH: f32 = 0.08;
const STIM_NOISE_REACH: f32 = 0.035;
// The colour split at its most (a share of the screen), on the outer fifth.
const STIM_SPLIT: f32 = 0.012;
// The corners' zoom blur: its reach at its most, and where it starts (a
// share of the way from the middle to a corner).
const STIM_BLUR_REACH: f32 = 0.035;
const STIM_BLUR_FROM: f32 = 0.65;

// How far out `p` is on a rounded measure (`|x|^4 + |y|^4`, as the low
// health vignette's): 1 at the middle of each edge, more at the corners.
fn stim_out(p: vec2<f32>) -> f32 {
    let a = abs(p);
    return pow(pow(a.x, 4.0) + pow(a.y, 4.0), 0.25);
}

fn stim_clear(p: vec2<f32>) -> f32 {
    return smoothstep(0.6, 0.8, stim_out(p));
}

fn stim_on() -> bool {
    return any(settings.stim_a != vec4(0.0)) || any(settings.stim_b.xyz != vec3(0.0))
        || settings.stim_c.x != 0.0;
}

// A cheap organic ripple round the screen: a few waves along the angle,
// drifting with time and with the distance out, -1 to 1.
fn stim_ripple(p: vec2<f32>, seconds: f32) -> f32 {
    let angle = atan2(p.y, p.x);
    let out = length(p);
    let a = sin(angle * 7.0 + seconds * 9.0 + out * 6.0);
    let b = sin(angle * 13.0 - seconds * 6.0 + out * 11.0);
    let c = sin(angle * 3.0 + seconds * 4.0);
    return a * 0.5 + b * 0.3 + c * 0.2;
}

// The world at `uv` through the effect's lens: the barrel punch, the colour
// split on the outer fifth and the corners' zoom blur.
fn stim_world(uv: vec2<f32>, fallback: vec3<f32>) -> vec3<f32> {
    let p = uv * 2.0 - 1.0;
    let clear = stim_clear(p);
    if clear <= 0.0 {
        return fallback;
    }
    // Barrel punch: each place moved along its line from the middle by the
    // punch times its distance squared.
    let r2 = dot(p, p);
    let q = p * (1.0 + settings.stim_a.w * r2 * clear);
    let at = q * 0.5 + 0.5;
    let out_dir = p / max(length(p), 1e-4);
    // The split: red outward, cyan (green and blue) inward.
    let rim = smoothstep(0.8, 1.0, max(abs(p.x), abs(p.y)));
    let split = out_dir * STIM_SPLIT * settings.stim_a.z * rim * clear;
    var rgb = vec3(
        textureSampleLevel(world, mask_sampler, at + split * 0.5, 0.0).r,
        textureSampleLevel(world, mask_sampler, at - split * 0.5, 0.0).g,
        textureSampleLevel(world, mask_sampler, at - split * 0.5, 0.0).b,
    );
    // The corners' zoom blur: taps toward the middle, more the further out.
    let corner = smoothstep(STIM_BLUR_FROM, 1.0, length(p) / 1.41421356) * clear;
    let blur = settings.stim_b.x * corner;
    if blur > 0.001 {
        var sum = rgb;
        for (var tap = 1; tap <= 6; tap++) {
            let step = f32(tap) / 6.0 * STIM_BLUR_REACH * blur;
            sum += textureSampleLevel(world, mask_sampler, at - (at - 0.5) * step * 2.0, 0.0).rgb;
        }
        rgb = sum / 7.0;
    }
    return rgb;
}

// The grade and the vignette over `rgb` at `uv`: cooler, crisper colours,
// the bright parts lifted, then the cyan edge with its pulse and ripple.
fn stim_over(rgb_in: vec3<f32>, uv: vec2<f32>) -> vec3<f32> {
    let p = uv * 2.0 - 1.0;
    var rgb = rgb_in;
    let level = settings.stim_a.x;
    // Contrast round a dark grey, and a cooler balance.
    // The pivot sits low, so a dark scene's shadows are not crushed.
    rgb = clamp((rgb - 0.3) * (1.0 + settings.stim_b.y) + 0.3, vec3(0.0), vec3(1.0));
    rgb = mix(rgb, rgb * vec3(0.93, 1.0, 1.07), level * 0.5);
    // The bright parts lifted toward a cool white, as a brief bloom.
    let luma = dot(rgb, vec3(0.2126, 0.7152, 0.0722));
    let bright = smoothstep(0.45, 0.9, luma) * settings.stim_b.z;
    rgb = shine(rgb, vec3(0.75, 0.95, 1.0), bright * 0.35);
    // The vignette: its inner edge moved in by the pulse and rippled.
    let d = stim_out(p);
    let inner = STIM_INNER
        - STIM_PULSE_REACH * max(settings.stim_a.y, 0.0)
        + STIM_NOISE_REACH * stim_ripple(p, settings.stim_b.w);
    let k = smoothstep(inner, STIM_OUTER, d) * stim_clear(p);
    let colour = mix(STIM_BLUE, STIM_CYAN, k);
    rgb = shine(rgb, colour, k * STIM_ALPHA * level);
    return sparkles(rgb, p);
}

// The Force Heal's sparkles (`stim_c`): small cyan-white points that
// twinkle in the outer band, as KOTOR's Force Heal sparkles round the one it
// heals. The screen is cut into square cells SPARKLE_CELL tall (a share of
// the screen's half height). About one cell in three holds a sparkle at a
// place of its own. Each sparkle shines for SPARKLE_LIFE seconds out of
// every SPARKLE_EVERY, at a moment of its own, drifting a little toward the middle
// of the screen as it does. It has a bright core, a soft glow and a faint four-pointed star.
// None of them shows inside the clear middle (`stim_clear`).
const SPARKLE_CELL: f32 = 0.11;
const SPARKLE_SHARE: f32 = 0.35;
const SPARKLE_LIFE: f32 = 0.28;
const SPARKLE_EVERY: f32 = 0.6;
// How far a sparkle drifts toward the middle in its life, as a share of a
// cell.
const SPARKLE_DRIFT: f32 = 0.25;
const SPARKLE_WHITE: vec3<f32> = vec3(0.85, 0.98, 1.0);

fn sparkle_hash(cell: vec2<f32>) -> vec4<f32> {
    var h = fract(vec4(cell.xyxy) * vec4(0.1031, 0.1030, 0.0973, 0.1099));
    h += dot(h, h.wzxy + 33.33);
    return fract((h.xxyz + h.yzzw) * h.zywx);
}

fn sparkles(rgb: vec3<f32>, p: vec2<f32>) -> vec3<f32> {
    let level = settings.stim_c.x;
    let clear = stim_clear(p);
    if level <= 0.0 || clear <= 0.0 {
        return rgb;
    }
    let size = vec2<f32>(textureDimensions(world));
    // Square cells: the place across stretched by the screen's shape.
    let q = vec2(p.x * size.x / max(size.y, 1.0), p.y);
    let cell = floor(q / SPARKLE_CELL);
    let h = sparkle_hash(cell + 17.0);
    if h.x > SPARKLE_SHARE {
        return rgb;
    }
    let age = fract(settings.stim_c.y / SPARKLE_EVERY + h.y) * SPARKLE_EVERY;
    if age >= SPARKLE_LIFE {
        return rgb;
    }
    let life = age / SPARKLE_LIFE;
    let twinkle = sin(3.14159265 * life);
    // Its place in the cell, kept off the cell's sides, moved toward the
    // middle of the screen as it lives.
    let start = (cell + vec2(0.3 + 0.4 * h.z, 0.3 + 0.4 * h.w)) * SPARKLE_CELL;
    let inward = -start / max(length(start), 1e-4);
    let at = start + inward * SPARKLE_DRIFT * SPARKLE_CELL * life;
    let d = q - at;
    let r = length(d);
    let px = 2.0 / max(size.y, 1.0);
    let core = exp(-r * r / (2.0 * pow(1.2 * px, 2.0)));
    let glow = exp(-r * r / (2.0 * pow(4.0 * px, 2.0))) * 0.45;
    let arms = (exp(-abs(d.x) / (0.7 * px)) * exp(-abs(d.y) / (7.0 * px))
        + exp(-abs(d.y) / (0.7 * px)) * exp(-abs(d.x) / (7.0 * px))) * 0.35;
    let k = clamp(core + glow + arms, 0.0, 1.0) * twinkle * level * clear;
    let colour = mix(STIM_CYAN, SPARKLE_WHITE, core);
    return shine(rgb, colour, k);
}

@fragment
fn fragment(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let below = textureSample(world, nearest, in.uv);
    // The vignette reddens the world under the screens, and the target glow
    // shines on it, so every screen and HUD element draws over both; a photo
    // mode shot leaves both out. Upstream's fused passes leave the screens
    // to this pass while either shows (`UiComposite::draws_more`).
    var world_rgb = below.rgb;
    if settings.params.w < 0.5 {
        // The medpac and stim effect bends and grades the world first, and
        // clears the low health vignette while it shows.
        let stim = stim_on();
        if stim {
            world_rgb = stim_world(in.uv, world_rgb);
        }
        let red = settings.tint.w * (1.0 - clamp(settings.stim_a.x, 0.0, 1.0));
        world_rgb = mix(world_rgb, VIGNETTE_RED, vignette(in.uv, red));
        let glows = glow(in.uv);
        world_rgb = shine(world_rgb, settings.glow_red.rgb, glows.x);
        world_rgb = shine(world_rgb, settings.glow_green.rgb, glows.y);
        if stim {
            world_rgb = stim_over(world_rgb, in.uv);
        }
    }
    let shown = screens_over(screens, previous, nearest, in.uv, settings.params, settings.tint.rgb, world_rgb);
    return vec4<f32>(shown, below.a);
}
