// Eyes that adapt (`pass.rs`).
//
// `count` sorts a grid of the picture's pixels by brightness. `settle` takes
// the middle of them as what the eye sees now, and moves what the eye is used
// to toward it. `look` brightens or darkens the picture by the difference.
// All brightness here is in stops: the base 2 logarithm of linear light.

import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;
@if(PEOPLE) import bevy_render::view::View;

struct Eyes {
    // x the darkest and y the brightest the eye gets used to, in stops,
    // z the strength, w the seconds since the last frame.
    eye: vec4<f32>,
    // x 1 when the eye settles at once, y 1 for the debug view,
    // z how much of a quick turn this frame is, from 0 to 1, w 1 for
    // no blindness.
    more: vec4<f32>,
    // x the glare's strength, y the bleaching's.
    parts: vec4<f32>,
}

struct Used {
    // What the eye is used to.
    slow: f32,
    // What the eye sees now, without flicker.
    quick: f32,
    // How many stops brighter the picture is shown.
    shown: f32,
    // What was measured, for the debug view.
    seen: f32,
    // Between `quick` and `slow`, so that the eye holds on for a moment
    // before it gets used to a change.
    between: f32,
    spare: vec3<f32>,
}

struct People {
    // x how many there are.
    count: vec4<u32>,
    // xyz the place of the soles.
    at: array<vec4<f32>, 32>,
}

@group(0) @binding(0) var<uniform> eyes: Eyes;
@group(0) @binding(1) var picture: texture_2d<f32>;
@if(METER) @group(0) @binding(2) var<storage, read_write> used: Used;
@if(METER) @group(0) @binding(3) var<storage, read_write> counts: array<atomic<u32>, 64>;
@if(!METER) @group(0) @binding(2) var<storage, read> used: Used;
@if(!METER) @group(0) @binding(3) var glare: texture_2d<f32>;
@if(!METER) @group(0) @binding(4) var smooth_sampler: sampler;
@if(PEOPLE) @group(0) @binding(5) var<uniform> view: View;
@if(PEOPLE) @group(0) @binding(6) var<uniform> people: People;
@if(PEOPLE) @group(0) @binding(7) var depth_tex: texture_depth_2d;

const LUMA: vec3<f32> = vec3<f32>(0.2126, 0.7152, 0.0722);

// The brightness that is told apart, in stops.
const LOW: f32 = -10.0;
const HIGH: f32 = 6.0;
const BINS: f32 = 64.0;

// The share of the picture, from its darkest to its brightest, that the eye
// does not look at: black corners below, and the suns and flashes above.
const SKIP_DARK: f32 = 0.35;
const SKIP_BRIGHT: f32 = 0.08;

// How fast the eye sees a change, in seconds, and how fast it gets used to
// more and to less light.
const SEES: f32 = 0.12;
const TO_BRIGHT: f32 = 0.6;
const TO_DARK: f32 = 1.3;
// A change smaller than this many stops is not felt.
const CALM: f32 = 0.5;
// How many stops of the picture a stop of change is worth, and the most.
const FELT_BRIGHT: f32 = 4.0;
const FELT_DARK: f32 = 1.3;
const MOST_BRIGHT: f32 = 2.8;
const MOST_DARK: f32 = 1.4;
// A quick turn of the head shows other things, but the light around the
// player stays the same. This share of its change is not felt.
const TURN_UNFELT: f32 = 0.85;
// How many stops brighter the darkest place is shown to settled eyes.
const LIFT: f32 = 0.45;

// How much of the light that is scattered in the eye reaches the picture, and
// the most of it, so that a fight in front of a sun stays readable.
const SCATTERED: f32 = 0.9;
const MOST_GLARE: f32 = 0.5;
// The bleaching follows this share of the moment's blindness, as the glare does.
const FOLLOWS: f32 = 0.33;
// Light starts to lose its colour at the first brightness and is all white at
// the second, when the bleaching's strength is 1.
const PALE: f32 = 0.3;
const WHITE: f32 = 1.6;
// Under MSAA, and in kjk Studio, nobody knows where the people are. Then no place loses more
// of its colour than a sunlit wall does, because people are brighter than that.
const PALEST: f32 = 0.42;
@if(PEOPLE) {
// How far from the middle of a person their body and clothes reach, and from
// where to where above their soles, in metres.
const BODY: f32 = 0.55;
const FEET: f32 = 0.06;
const HEAD: f32 = 2.15;
const EDGE: f32 = 0.15;

// 1 on a person and 0 elsewhere.
fn person(position: vec2<f32>) -> f32 {
    let share = (position - view.viewport.xy) / view.viewport.zw;
    let texel = vec2<i32>(view.main_pass_viewport.xy + share * view.main_pass_viewport.zw);
    let last = vec2<i32>(textureDimensions(depth_tex)) - 1;
    let depth = textureLoad(depth_tex, clamp(texel, vec2<i32>(0), last), 0);
    if depth <= 0.0 {
        return 0.0;
    }
    let ndc = vec4<f32>(share * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0), depth, 1.0);
    let at = view.world_from_clip * ndc;
    let seen = at.xyz / at.w;
    var most = 0.0;
    for (var i = 0u; i < min(people.count.x, 32u); i++) {
        let from_soles = seen - people.at[min(i, 31u)].xyz;
        let beside = 1.0 - smoothstep(BODY, BODY + EDGE, length(from_soles.xz));
        let above = smoothstep(FEET * 0.5, FEET, from_soles.y) * (1.0 - smoothstep(HEAD, HEAD + EDGE, from_soles.y));
        most = max(most, beside * above);
    }
    return most;
}
}

fn clean(c: vec3<f32>) -> vec3<f32> {
    let valid = (c >= vec3<f32>(0.0)) & (c < vec3<f32>(1e20));
    return select(vec3<f32>(0.0), min(c, vec3<f32>(60000.0)), valid);
}

@if(METER)
@compute @workgroup_size(8, 8, 1)
fn count(@builtin(global_invocation_id) id: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let at = (vec2<f32>(id.xy) + 0.5) / (vec2<f32>(groups.xy) * 8.0);
    let size = vec2<f32>(textureDimensions(picture));
    let light = dot(clean(textureLoad(picture, vec2<i32>(at * size), 0).rgb), LUMA);
    let stops = log2(max(light, 1e-6));
    let bin = u32(clamp((stops - LOW) / (HIGH - LOW) * BINS, 0.0, BINS - 1.0));
    // The middle of the picture counts four times as much as its corners.
    let off = (at - 0.5) * 2.0;
    let weight = u32(round(mix(4.0, 16.0, exp(-1.5 * dot(off, off)))));
    atomicAdd(&counts[min(bin, 63u)], weight);
}

@if(METER)
@compute @workgroup_size(1, 1, 1)
fn settle() {
    var all = 0.0;
    var taken: array<f32, 64>;
    for (var i = 0u; i < 64u; i++) {
        taken[i] = f32(atomicExchange(&counts[min(i, 63u)], 0u));
        all += taken[i];
    }
    let first = all * SKIP_DARK;
    let end = all * (1.0 - SKIP_BRIGHT);
    var below = 0.0;
    var sum = 0.0;
    var share = 0.0;
    for (var i = 0u; i < 64u; i++) {
        let part = max(min(below + taken[i], end) - max(below, first), 0.0);
        sum += part * (LOW + (f32(i) + 0.5) / BINS * (HIGH - LOW));
        share += part;
        below += taken[i];
    }
    let measured = select(eyes.eye.x, sum / max(share, 1.0), share > 0.0);
    let seen = clamp(measured, eyes.eye.x, eyes.eye.y);
    let step = eyes.eye.w;
    if eyes.more.x > 0.5 {
        used.quick = seen;
        used.between = seen;
        used.slow = seen;
    } else {
        let new_light = (seen - used.quick) * (1.0 - exp(-step / SEES));
        let unfelt = new_light * eyes.more.z * TURN_UNFELT;
        used.quick += new_light;
        used.between += unfelt;
        used.slow += unfelt;
        let time = select(TO_DARK, TO_BRIGHT, used.quick > used.slow);
        let share = 1.0 - exp(-step / time);
        used.between = mix(used.between, used.quick, share);
        used.slow = mix(used.slow, used.between, share);
    }
    let change = used.quick - used.slow;
    // It begins without an edge: 0 up to about CALM, then a straight line.
    let felt = sqrt(change * change + CALM * CALM) - CALM;
    let brighter = MOST_BRIGHT * (1.0 - exp(-felt * FELT_BRIGHT / MOST_BRIGHT));
    let darker = MOST_DARK * (1.0 - exp(-felt * FELT_DARK / MOST_DARK));
    let shade = (eyes.eye.y - used.slow) / max(eyes.eye.y - eyes.eye.x, 0.01);
    let blind = select(-darker, brighter, change > 0.0) * (1.0 - eyes.more.w);
    used.shown = eyes.eye.z * (blind + LIFT * clamp(shade, 0.0, 1.0));
    used.seen = measured;
}

@if(!METER) {
@fragment
fn look(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let drawn = textureLoad(picture, vec2<i32>(in.position.xy), 0);
    var out = clean(drawn.rgb) * exp2(used.shown);
    let scattered = textureSampleLevel(glare, smooth_sampler, in.uv, 0.0).rgb * SCATTERED * eyes.parts.x;
    out += scattered / (1.0 + dot(scattered, LUMA) / MOST_GLARE);
    let light = dot(out, LUMA);
    let steady = max(light, 1e-4) * exp2(used.shown * (FOLLOWS - 1.0));
    var white = log2(steady / PALE) / log2(WHITE / PALE);
    @if(PEOPLE) { white = select(white, min(white, PALEST), people.count.x == 0u); }
    @if(!PEOPLE) { white = min(white, PALEST); }
    white = smoothstep(0.0, 1.0, white);
    @if(PEOPLE) { white *= 1.0 - person(in.position.xy); }
    out = mix(out, vec3<f32>(light), clamp(white * eyes.parts.y, 0.0, 1.0));
    // Four bars over the picture's top: measured, quick, slow, and what is
    // shown. The left edge is LOW stops and the right edge HIGH stops.
    if eyes.more.y > 0.5 && in.uv.y < 0.08 {
        let row = u32(in.uv.y / 0.02);
        let value = select(select(select(used.shown, used.slow, row == 2u), used.quick, row == 1u), used.seen, row == 0u);
        out = select(vec3<f32>(0.0), vec3<f32>(4.0), in.uv.x < (value - LOW) / (HIGH - LOW));
    }
    return vec4<f32>(out, drawn.a);
}
}
