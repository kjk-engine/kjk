// An area's fires and smoke (`draw.rs`).
//
// `march` draws the inside of a volume's box at half the picture's size and
// walks through the smoke between the eye and the scene. It gives the light
// the smoke and the flames send to the eye, and in alpha the share of the
// scene behind that still shows. `lay` lays that over the full picture, and
// takes each half-size pixel only as far as its depth fits.

import bevy_render::view::View;

struct Fire {
    // Turns the world (Bevy space) into cells of the box.
    cells_from_world: mat4x4<f32>,
    // The box's size in cells, and the cell in metres.
    cells: vec4<f32>,
    // x the frames, y the frame now, z the frames a second, w the opacity per metre.
    play: vec4<f32>,
    // How many frames lie side by side in the smoke, the light and the blocks,
    // and the fastest movement (metres a second).
    across: vec4<f32>,
    // One over the size of the smoke's, the light's and the noise's pictures.
    smoke_texel: vec4<f32>,
    light_texel: vec4<f32>,
    // rgb the share of light the smoke throws back, w the flames' brightness.
    smoke: vec4<f32>,
    // xyz the way toward a sun in the box, w unused. Then its colour.
    sun1_way: vec4<f32>,
    sun1: vec4<f32>,
    sun2_way: vec4<f32>,
    sun2: vec4<f32>,
    // rgb the sky's light, w how deep the finer billows cut.
    sky: vec4<f32>,
    // rgb the fire's light, w the size of the finer billows in cells.
    glow: vec4<f32>,
    fog_colour: vec4<f32>,
    // x where the fog starts, y where it is whole, z the clock, w the frame's number.
    fog: vec4<f32>,
    // The drawn part of the full picture in pixels: its corner and its size.
    bounds: vec4<f32>,
    // xy the half picture's size.
    half: vec4<f32>,
}

@group(0) @binding(0) var<uniform> view: View;
@group(0) @binding(1) var<uniform> fire: Fire;
@group(0) @binding(2) var depth_tex: texture_depth_2d;
@if(FIRES_MARCH) {
@group(0) @binding(3) var smoke_tex: texture_3d<f32>;
@group(0) @binding(4) var move_tex: texture_3d<f32>;
@group(0) @binding(5) var light_tex: texture_3d<f32>;
@group(0) @binding(6) var block_tex: texture_3d<f32>;
@group(0) @binding(7) var noise_tex: texture_3d<f32>;
@group(0) @binding(8) var smooth_sampler: sampler;
@group(0) @binding(9) var noise_sampler: sampler;
} @else {
@group(0) @binding(3) var half_tex: texture_2d<f32>;
}

const MOST_STEPS: u32 = 110u;
const BLOCK: f32 = 8.0;

// How far away the scene is along the view's axis at a pixel of the full picture.
fn scene_z(pixel: vec2<f32>) -> f32 {
    let size = vec2<i32>(textureDimensions(depth_tex));
    let at = clamp(vec2<i32>(pixel), vec2<i32>(0), size - vec2<i32>(1));
    let depth = textureLoad(depth_tex, at, 0i);
    if depth <= 1e-7 {
        return 1e6;
    }
    return view.clip_from_view[3][2] / depth;
}

// The full picture's pixel whose depth a half-size pixel took.
fn full_pixel(small: vec2<f32>) -> vec2<f32> {
    return fire.bounds.xy + floor(small * fire.bounds.zw / fire.half.xy);
}

@if(FIRES_MARCH) {
@vertex
fn box_vertex(@builtin(vertex_index) n: u32) -> @builtin(position) vec4<f32> {
    // The faces of a box, as strips of corner numbers.
    var corners = array<u32, 36>(
        0u, 2u, 1u, 1u, 2u, 3u, 4u, 5u, 6u, 5u, 7u, 6u,
        0u, 1u, 4u, 1u, 5u, 4u, 2u, 6u, 3u, 3u, 6u, 7u,
        0u, 4u, 2u, 2u, 4u, 6u, 1u, 3u, 5u, 3u, 7u, 5u,
    );
    let c = corners[min(n, 35u)];
    let at = vec3<f32>(f32(c & 1u), f32((c >> 1u) & 1u), f32((c >> 2u) & 1u)) * fire.cells.xyz;
    // The box is only turned, moved and scaled, so its axes undo it.
    let m = fire.cells_from_world;
    let scale = fire.cells.w * fire.cells.w;
    let moved = at - m[3].xyz;
    let world = vec3<f32>(dot(m[0].xyz, moved), dot(m[1].xyz, moved), dot(m[2].xyz, moved)) * scale;
    return view.clip_from_world * vec4<f32>(world, 1.0);
}

fn in_sheet(p: vec3<f32>, size: vec3<f32>, frame: f32, across: f32, texel: vec3<f32>) -> vec3<f32> {
    let q = clamp(p, vec3<f32>(0.5), size - vec3<f32>(0.5));
    let row = floor(frame / across);
    let tile = vec2<f32>(frame - row * across, row) * size.xy;
    return vec3<f32>(q.xy + tile, q.z) * texel;
}

fn interleaved(pixel: vec2<f32>, n: f32) -> f32 {
    let p = pixel + n * 5.588238;
    return fract(52.9829189 * fract(dot(p, vec2<f32>(0.06711056, 0.00583715))));
}

fn scattered(cosine: f32, g: f32) -> f32 {
    let g2 = g * g;
    return (1.0 - g2) / pow(max(1.0 + g2 - 2.0 * g * cosine, 1e-3), 1.5);
}

fn waver(t: f32) -> f32 {
    return 0.45 * sin(t * 7.3) + 0.33 * sin(t * 12.1 + 1.7) + 0.22 * sin(t * 21.7 + 0.6);
}

// The colour of a flame from its coolest edge (0) to its core (1).
fn flame_colour(h: f32) -> vec3<f32> {
    let edge = vec3<f32>(1.0, 0.10, 0.008);
    let body = vec3<f32>(1.0, 0.33, 0.045);
    let core = vec3<f32>(1.0, 0.68, 0.24);
    return mix(mix(edge, body, smoothstep(0.1, 0.45, h)), core, smoothstep(0.45, 0.95, h));
}

struct Gas {
    smoke: f32,
    flame: f32,
}

// The smoke and the flames at `p` (cells), between the frame before and the
// one after. Each frame is read where its gas stands now, so that a billow
// moves instead of fading out in one place and in at another.
fn gas_at(p: vec3<f32>, a: f32, b: f32, share: f32, eye_cells: f32) -> Gas {
    let size = fire.cells.xyz;
    let small = floor(size * 0.5);
    let m = textureSampleLevel(move_tex, smooth_sampler,
        in_sheet(p * 0.5, small, a, fire.across.y, fire.light_texel.xyz), 0.0).xyz;
    let speed = (m - vec3<f32>(0.50196)) * 2.0 * fire.across.w / fire.cells.w;
    let between = 1.0 / fire.play.z;
    let first = textureSampleLevel(smoke_tex, smooth_sampler,
        in_sheet(p - speed * share * between, size, a, fire.across.x, fire.smoke_texel.xyz), 0.0).xy;
    let next = textureSampleLevel(smoke_tex, smooth_sampler,
        in_sheet(p + speed * (1.0 - share) * between, size, b, fire.across.x, fire.smoke_texel.xyz), 0.0).xy;
    var g = mix(first, next, share);
    var gas: Gas;
    gas.flame = g.y;
    gas.smoke = g.x * g.x;
    if gas.smoke < 0.0006 && gas.flame < 0.01 {
        gas.smoke = 0.0;
        gas.flame = 0.0;
        return gas;
    }
    // The finer billows ride along with the gas for a moment and are then
    // taken anew, one set fading in as the other fades out.
    let near = 1.0 - smoothstep(260.0, 700.0, eye_cells);
    if near > 0.0 && fire.sky.w > 0.0 {
        let life = 1.3;
        let t = fire.fog.z / life;
        let t1 = fract(t);
        let t2 = fract(t + 0.5);
        let k = 1.0 / fire.glow.w;
        let q1 = (p - speed * (t1 - 0.5) * life) * k + floor(t) * 0.37;
        let q2 = (p - speed * (t2 - 0.5) * life) * k + floor(t + 0.5) * 0.37 + 0.21;
        let n1 = textureSampleLevel(noise_tex, noise_sampler, q1 * 0.25, 0.0).x;
        let n2 = textureSampleLevel(noise_tex, noise_sampler, q2 * 0.25, 0.0).x;
        let n = mix(n1, n2, abs(2.0 * t1 - 1.0));
        let cut = fire.sky.w * near * n;
        gas.smoke = max(gas.smoke - cut * exp(-5.0 * gas.smoke) * 0.35, 0.0) * (1.0 + 0.5 * cut);
        gas.flame = max(gas.flame - cut * 0.5 * (1.0 - gas.flame), 0.0);
    }
    return gas;
}

@fragment
fn march(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let small = floor(position.xy);
    let pixel = full_pixel(small) + vec2<f32>(0.5);
    let uv = (pixel - fire.bounds.xy) / fire.bounds.zw;
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let far = view.world_from_clip * vec4<f32>(ndc, 0.01, 1.0);
    let ray = normalize(far.xyz / far.w - view.world_position);
    // Metres along the ray for each metre along the view's axis.
    let slant = 1.0 / max(dot(ray, -view.world_from_view[2].xyz), 1e-3);
    let scene = scene_z(pixel) * slant;

    let eye_at = (fire.cells_from_world * vec4<f32>(view.world_position, 1.0)).xyz;
    let way = (fire.cells_from_world * vec4<f32>(ray, 0.0)).xyz;
    let inv = 1.0 / select(way, vec3<f32>(1e-6), abs(way) < vec3<f32>(1e-6));
    let ta = -eye_at * inv;
    let tb = (fire.cells.xyz - eye_at) * inv;
    let lo = min(ta, tb);
    let hi = max(ta, tb);
    let start = max(max(lo.x, max(lo.y, lo.z)), 0.0);
    let end = min(min(hi.x, min(hi.y, hi.z)), scene);
    if end <= start {
        discard;
    }

    let frames = fire.play.x;
    let a = floor(fire.play.y);
    let share = fire.play.y - a;
    let b = select(a + 1.0, 0.0, a + 1.0 >= frames);
    let blocks = ceil(fire.cells.xyz / BLOCK);
    let block_tile = vec2<f32>(a - floor(a / fire.across.z) * fire.across.z, floor(a / fire.across.z)) * blocks.xy;
    let half_cells = floor(fire.cells.xyz * 0.5);

    let box_way = normalize(way);
    let cos1 = dot(box_way, fire.sun1_way.xyz);
    let cos2 = dot(box_way, fire.sun2_way.xyz);
    let sun1 = fire.sun1.rgb * (0.75 + 0.25 * scattered(cos1, 0.55));
    let sun2 = fire.sun2.rgb * (0.75 + 0.25 * scattered(cos2, 0.55));
    let flicker = 1.0 + 0.3 * waver(fire.fog.z);

    let jitter = interleaved(small, f32(u32(fire.fog.w) % 64u));
    // A pixel far away covers more than a cell, so its steps are longer.
    let least = fire.cells.w * 0.9;
    var t = start + jitter * max(least, start * 0.006);
    var through = 1.0;
    var sum = vec3<f32>(0.0);
    var weight = 0.0;
    var depth = 0.0;
    for (var n = 0u; n < MOST_STEPS; n++) {
        if t >= end || through < 0.015 {
            break;
        }
        let p = eye_at + way * t;
        let block = clamp(floor(p / BLOCK), vec3<f32>(0.0), blocks - vec3<f32>(1.0));
        if textureLoad(block_tex, vec3<i32>(vec3<f32>(block.xy + block_tile, block.z)), 0i).x < 0.5 {
            // Empty: on to where the ray leaves this block.
            let edge = (select(block, block + vec3<f32>(1.0), way > vec3<f32>(0.0)) * BLOCK - eye_at) * inv;
            t = max(min(edge.x, min(edge.y, edge.z)), t) + least * (0.05 + 0.9 * jitter);
            continue;
        }
        let step = min(max(least, t * 0.006), max(end - t, 0.02));
        let gas = gas_at(p, a, b, share, t / fire.cells.w);
        if gas.smoke > 0.0 || gas.flame > 0.0 {
            let l0 = textureSampleLevel(light_tex, smooth_sampler,
                in_sheet(p * 0.5, half_cells, a, fire.across.y, fire.light_texel.xyz), 0.0);
            let l1 = textureSampleLevel(light_tex, smooth_sampler,
                in_sheet(p * 0.5, half_cells, b, fire.across.y, fire.light_texel.xyz), 0.0);
            var l = mix(l0, l1, share);
            l = l * l;
            let light = sun1 * l.x + sun2 * l.y + fire.sky.rgb * l.z + fire.glow.rgb * (l.w * flicker);
            let sigma = gas.smoke * fire.play.w;
            let gone = 1.0 - exp(-sigma * step);
            var out = fire.smoke.rgb * light * gone;
            out += flame_colour(gas.flame) * (fire.smoke.w * gas.flame * gas.flame * step);
            sum += through * out;
            let w = through * (gone + gas.flame * 0.2);
            weight += w;
            depth += w * t;
            through *= 1.0 - gone;
        }
        t += step;
    }
    if weight <= 1e-4 {
        discard;
    }
    // The last of the smoke counts as whole, where the walk stopped early.
    through = saturate((through - 0.015) / 0.985);
    if fire.fog.y > fire.fog.x {
        let fog = saturate((depth / weight - fire.fog.x) / (fire.fog.y - fire.fog.x));
        sum = mix(sum, fire.fog_colour.rgb * (1.0 - through), fog);
    }
    return vec4<f32>(min(sum, vec3<f32>(600.0)), through);
}
} @else {
@fragment
fn lay(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let spot = (position.xy - fire.bounds.xy) * fire.half.xy / fire.bounds.zw - vec2<f32>(0.5);
    let base = floor(spot);
    let f = spot - base;
    let most = fire.half.xy - vec2<f32>(1.0);
    var s: array<vec4<f32>, 4>;
    var lo = vec4<f32>(1e9);
    var hi = vec4<f32>(-1e9);
    for (var n = 0u; n < 4u; n++) {
        let at = clamp(base + vec2<f32>(f32(n & 1u), f32(n >> 1u)), vec2<f32>(0.0), most);
        s[n] = textureLoad(half_tex, vec2<i32>(at), 0i);
        lo = min(lo, s[n]);
        hi = max(hi, s[n]);
    }
    if lo.a >= 0.9995 && hi.r <= 1e-4 {
        discard;
    }
    let even = mix(mix(s[0], s[1], f.x), mix(s[2], s[3], f.x), f.y);
    let spread = hi - lo;
    if max(max(spread.r, spread.g), max(spread.b, spread.a)) < 0.02 {
        return even;
    }
    let here = scene_z(position.xy);
    var sum = vec4<f32>(0.0);
    var total = 0.0;
    for (var n = 0u; n < 4u; n++) {
        let corner = vec2<f32>(f32(n & 1u), f32(n >> 1u));
        let at = clamp(base + corner, vec2<f32>(0.0), most);
        let there = scene_z(full_pixel(at));
        let side = mix(vec2<f32>(1.0) - f, f, corner);
        let off = abs(there - here) / max(min(here, there) * 0.04, 0.15);
        let w = (side.x * side.y + 1e-3) / (1.0 + off * off * 40.0);
        sum += s[n] * w;
        total += w;
    }
    return sum / max(total, 1e-8);
}
}
