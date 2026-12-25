// An area's fires and smoke (`draw.rs`).
//
// `march` draws the inside of a volume's box at half the picture's size and
// walks through the smoke between the eye and the scene. It gives the light
// the smoke and the flames send to the eye, and in alpha the share of the
// scene behind that still shows. `lay` lays that over the full picture, and
// takes each half-size pixel only as far as its depth fits.

import bevy_render::view::View;
import kjk::lighting::fog_share;

// Glowing specks or soot that the hot air carries off.
struct Embers {
    // xyz where they rise from (Bevy space), w the radius.
    at: vec4<f32>,
    // xyz the wind, w how fast they rise (metres a second).
    wind: vec4<f32>,
    // rgb their colour, w how much they hide.
    colour: vec4<f32>,
    // x their life, y how far they swirl, z their size, w the clock.
    motion: vec4<f32>,
    bounds: vec4<f32>,
    half: vec4<f32>,
}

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
    // One over the size of the smoke's, the light's and the movement's
    // pictures, and in the first's w the movement's frames side by side.
    smoke_texel: vec4<f32>,
    light_texel: vec4<f32>,
    move_texel: vec4<f32>,
    // rgb the share of light the smoke throws back, w the flames' brightness.
    smoke: vec4<f32>,
    // xyz the way toward a sun in the box, w how far the strong gust over the
    // sand pushes the smoke down the wind for each metre up. Then its colour.
    sun1_way: vec4<f32>,
    sun1: vec4<f32>,
    sun2_way: vec4<f32>,
    sun2: vec4<f32>,
    // rgb the sky's light, w how deep the finer billows cut.
    sky: vec4<f32>,
    // rgb the fire's light, w the size of the finer billows in cells.
    glow: vec4<f32>,
    fog_colour: vec4<f32>,
    // x where the fog starts, y where it is whole, or with fog_colour.w the
    // haze's low_m and thin_m (`kjk::lighting::fog_share`), z the clock, w the frame's number.
    fog: vec4<f32>,
    // The way toward each sun (Bevy space) and the light its shafts gather on
    // a metre (`VolumetricState::shafts_before_sky`), w how far they reach.
    shaft1_way: vec4<f32>,
    shaft1: vec4<f32>,
    shaft2_way: vec4<f32>,
    shaft2: vec4<f32>,
    // The drawn part of the full picture in pixels: its corner and its size.
    bounds: vec4<f32>,
    // xy half the picture's size, which a speck's least width goes by.
    half: vec4<f32>,
}

@group(0) @binding(0) var<uniform> view: View;
@if(FIRES_EMBERS) {
@group(0) @binding(1) var<uniform> embers: Embers;
} @else {
@group(0) @binding(1) var<uniform> fire: Fire;
}
@group(0) @binding(2) var depth_tex: texture_depth_2d;
@if(FIRES_MARCH) {
@group(0) @binding(3) var smoke_tex: texture_3d<f32>;
@group(0) @binding(4) var move_tex: texture_3d<f32>;
@group(0) @binding(5) var light_tex: texture_3d<f32>;
@group(0) @binding(6) var block_tex: texture_3d<f32>;
@group(0) @binding(7) var noise_tex: texture_3d<f32>;
@group(0) @binding(8) var smooth_sampler: sampler;
@group(0) @binding(9) var noise_sampler: sampler;
}
@if(FIRES_LAY) {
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

@if(!FIRES_EMBERS) {
// The full picture's pixel whose depth a half-size pixel took.
fn full_pixel(small: vec2<f32>) -> vec2<f32> {
    return fire.bounds.xy + floor(small * fire.bounds.zw / fire.half.xy);
}
}

@if(FIRES_EMBERS) {
struct Speck {
    @builtin(position) clip: vec4<f32>,
    // Across it and along its way, and 1 for a spark drawn as a streak.
    @location(0) corner: vec3<f32>,
    @location(1) @interpolate(flat) colour: vec4<f32>,
    // How far away it is along the view's axis.
    @location(2) @interpolate(flat) depth: f32,
}

fn random3(n: u32) -> vec3<f32> {
    var v = vec3<u32>(n, n * 747796405u + 2891336453u, n ^ 2654435769u) * 1664525u + 1013904223u;
    v += v.yzx * v.zxy;
    v ^= v >> vec3<u32>(16u);
    v += v.yzx * v.zxy;
    return vec3<f32>(v & vec3<u32>(0xffffu)) / 65535.0;
}

// Where a speck is `age` seconds after it was born.
fn speck_at(age: f32, first: vec3<f32>, r: vec3<f32>) -> vec3<f32> {
    // The gas is fast at the fire and slows as it cools and the wind takes it.
    let climb = embers.wind.w * (0.6 + 0.8 * r.z) * (1.0 - exp(-age * 0.55)) / 0.55;
    let angle = r.x * 6.2831853;
    let born = vec3<f32>(cos(angle), 0.0, sin(angle)) * sqrt(r.y) * embers.at.w;
    let sway = age * 1.9 + first.z * 40.0;
    let swirl = vec3<f32>(sin(sway * 1.3) + 0.5 * sin(sway * 3.1), 0.6 * sin(sway * 2.3), cos(sway * 1.1) + 0.5 * cos(sway * 2.7))
        * embers.motion.y * min(age * 0.6, 1.0);
    return embers.at.xyz + born + swirl + vec3<f32>(0.0, climb, 0.0)
        + embers.wind.xyz * max(age - 0.8, 0.0);
}

// The seconds of its way that a glowing speck is drawn along.
const TRAIL: f32 = 0.035;

@vertex
fn speck_vertex(@builtin(vertex_index) n: u32, @builtin(instance_index) id: u32) -> Speck {
    var out: Speck;
    let life = embers.motion.x;
    let first = random3(id * 31u + 7u);
    let turns = embers.motion.w / life + first.x;
    let r = random3(id * 977u + u32(floor(turns)) * 7919u);
    let share = fract(turns);
    let age = share * life * (0.6 + 0.4 * first.y);
    let head = speck_at(age, first, r);
    // A glowing speck is a thin streak from near and a point from far away.
    let point = embers.motion.z * (0.5 + first.z) * 0.5;
    let pixel = 0.9 * max(distance(view.world_position, head), 0.1) / (view.clip_from_view[1][1] * embers.half.y);
    let glows = max(embers.colour.r, max(embers.colour.g, embers.colour.b)) > 1.0;
    let streak = select(0.0, 1.0 - smoothstep(0.35, 0.8, pixel / point), glows);
    let trail = (head - speck_at(max(age - TRAIL, 0.0), first, r)) * streak;
    let world = head - trail * 0.5;
    let to_eye = view.world_position - world;
    let away = max(length(to_eye), 0.1);
    let toward = to_eye / away;
    // The way it flies as the eye sees it, or straight up when it hardly moves.
    let across = trail - toward * dot(trail, toward);
    let along = select(vec3<f32>(0.0, 1.0, 0.0), across, dot(across, across) > 1e-6);
    let right = normalize(cross(along, toward) + vec3<f32>(1e-4, 0.0, 0.0));
    let up = cross(toward, right);
    var corners = array<vec2<f32>, 6>(vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0));
    out.corner = vec3<f32>(corners[min(n, 5u)], streak);
    // A speck smaller than a pixel is drawn a pixel wide and that much fainter.
    // Most streaks are fine, and a few are big.
    let fine = embers.motion.z * (0.09 + 0.36 * pow(r.x, 7.0));
    let wide = max(mix(point, fine, streak), pixel);
    let share_of_pixel = min(point / wide, 1.0);
    let faint = share_of_pixel * share_of_pixel * (1.0 - smoothstep(45.0, 160.0, away) * 0.8);
    let beat = embers.motion.w * (9.0 + 8.0 * first.y) + first.x * 60.0;
    let glimmer = 0.7 + 0.3 * sin(beat) + 0.2 * streak * sin(beat * 2.7 + first.z * 9.0);
    // A glowing speck reddens as it cools.
    let cooled = mix(vec3<f32>(1.0), vec3<f32>(0.6, 0.3, 0.12), share * streak);
    // Most streaks have dimmed long before their life is over.
    let dims = mix(0.45, 0.1 + 0.5 * r.y * r.y, streak);
    let fade = smoothstep(0.0, 0.06, share) * (1.0 - smoothstep(dims, mix(1.0, dims + 0.4, streak), share));
    // Temporal anti-aliasing takes most of the light of a thin thing that
    // moves, so a streak is drawn that much brighter.
    let kept = 1.0 + 3.0 * streak;
    out.colour = vec4<f32>(embers.colour.rgb * cooled * (glimmer * kept), embers.colour.w) * (fade * faint);
    out.clip = view.clip_from_world * vec4<f32>(world + right * out.corner.x * wide + up * out.corner.y * (wide + 0.5 * length(across) + 0.02 * streak), 1.0);
    out.depth = out.clip.w;
    return out;
}

@fragment
fn speck(in: Speck) -> @location(0) vec4<f32> {
    // A glowing speck has a bright head and thins out along its tail.
    let ahead = in.corner.y * 0.5 + 0.5;
    let at = vec2<f32>(in.corner.x / mix(1.0, 0.25 + 0.75 * ahead, in.corner.z), in.corner.y);
    let round = saturate(1.0 - dot(at, at)) * mix(1.0, ahead * ahead, in.corner.z);
    if round <= 0.0 || scene_z(in.clip.xy) < in.depth - 0.1 {
        discard;
    }
    return vec4<f32>(in.colour.rgb * round, 1.0 - in.colour.w * round);
}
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
    return mix(mix(edge, body, smoothstep(0.1, 0.45, h)), core, smoothstep(0.72, 1.0, h));
}

// The light of one sun's shafts along `ray`, on a metre of way, as
// `volumetrics.wesl` has it.
fn shaft(ray: vec3<f32>, way: vec3<f32>, light: vec3<f32>) -> vec3<f32> {
    let cosine = dot(ray, way);
    let g = 0.76;
    let lobe = (1.0 - g * g) / (4.0 * 3.14159265 * pow(max(1.0 + g * g - 2.0 * g * cosine, 1e-4), 1.5));
    return light * (min(lobe, 1.35) * smoothstep(0.05, 0.72, cosine));
}

struct Gas {
    smoke: f32,
    flame: f32,
    // How much light the finer billows let into their creases.
    open: f32,
}

// The smoke and the flames at `p` (cells), between the frame before and the
// one after. Each frame is read where its gas stands now, so that a billow
// moves instead of fading out in one place and in at another.
fn gas_at(p: vec3<f32>, a: f32, b: f32, share: f32, eye_cells: f32) -> Gas {
    let size = fire.cells.xyz;
    let m = textureSampleLevel(move_tex, smooth_sampler,
        in_sheet(p * 0.25, size * 0.25, a, fire.smoke_texel.w, fire.move_texel.xyz), 0.0).xyz;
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
    gas.open = 1.0;
    if gas.smoke < 0.0006 && gas.flame < 0.01 {
        gas.smoke = 0.0;
        gas.flame = 0.0;
        return gas;
    }
    // The box ends where the simulation did. Over its last quarter toward the
    // top, the lee side and the two flanks, large slow eddies tear the smoke
    // open and what is left thins out, so that no side of the box shows.
    let room = min(min((size.x - p.x) / size.x, (size.z - p.z) / size.z) * 4.0,
        min(p.y, size.y - p.y) / size.y * 6.0);
    if room < 1.0 {
        let q = (p - vec3<f32>(fire.fog.z * 3.0, 0.0, fire.fog.z * 4.0)) / 88.0;
        let eddy = textureSampleLevel(noise_tex, noise_sampler, q, 0.0).x;
        let left = smoothstep(0.0, 0.45, saturate(room) - eddy * 0.75);
        gas.smoke *= left * saturate(room * 1.6);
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
        let cut = fire.sky.w * near;
        gas.smoke = max(gas.smoke * (1.0 + cut * (1.0 - 2.3 * n)) - 0.006 * cut, 0.0);
        gas.open = 1.0 - saturate(cut) * smoothstep(0.25, 0.65, n) * 0.75;
        if gas.flame > 0.0 {
            // A flame's edge is torn finer than smoke's, in streaks along its way.
            let lick = vec3<f32>(q1.x, q1.y, q1.z * 0.45) * 1.1;
            let fine = textureSampleLevel(noise_tex, noise_sampler, lick, 0.0).x;
            gas.flame = max(gas.flame - cut * (n * 0.5 + fine * 0.55) * (1.15 - gas.flame), 0.0);
        }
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
    // The gust shears the smoke. A straight ray stays straight in it.
    let lean = fire.sun1_way.w;
    let leant = eye_at - vec3<f32>(lean * eye_at.z, 0.0, 0.0);
    let along = way - vec3<f32>(lean * way.z, 0.0, 0.0);
    let along_inv = 1.0 / select(along, vec3<f32>(1e-6), abs(along) < vec3<f32>(1e-6));
    let block_tile = vec2<f32>(a - floor(a / fire.across.z) * fire.across.z, floor(a / fire.across.z)) * blocks.xy;
    let half_cells = floor(fire.cells.xyz * 0.5);

    let box_way = normalize(way);
    let cos1 = dot(box_way, fire.sun1_way.xyz);
    let cos2 = dot(box_way, fire.sun2_way.xyz);
    let sun1 = fire.sun1.rgb * (0.75 + 0.25 * scattered(cos1, 0.55));
    let sun2 = fire.sun2.rgb * (0.75 + 0.25 * scattered(cos2, 0.55));
    let between_suns = normalize(fire.sun1_way.xyz + fire.sun2_way.xyz + vec3<f32>(0.0, 0.0, 1e-4));
    let flicker = 1.0 + 0.3 * waver(fire.fog.z);

    let jitter = interleaved(small, f32(u32(fire.fog.w) % 64u));
    // A pixel far away covers more than a cell, so its steps are longer.
    let least = fire.cells.w * 0.9;
    var t = start + jitter * max(least, start * 0.006);
    var through = 1.0;
    var shaded = 1.0;
    var sum = vec3<f32>(0.0);
    var weight = 0.0;
    var depth = 0.0;
    for (var n = 0u; n < MOST_STEPS; n++) {
        if t >= end || through < 0.015 {
            break;
        }
        let p = leant + along * t;
        let block = clamp(floor(p / BLOCK), vec3<f32>(0.0), blocks - vec3<f32>(1.0));
        if textureLoad(block_tex, vec3<i32>(vec3<f32>(block.xy + block_tile, block.z)), 0i).x < 0.5 {
            // Empty: on to where the ray leaves this block.
            let edge = (select(block, block + vec3<f32>(1.0), along > vec3<f32>(0.0)) * BLOCK - leant) * along_inv;
            t = max(min(edge.x, min(edge.y, edge.z)), t) + least * (0.05 + 0.9 * jitter);
            continue;
        }
        // What lies behind thick smoke adds little, so the steps grow there.
        let behind = 1.0 - through;
        let step = min(max(least, t * 0.006) * (1.0 + 1.5 * behind * behind), max(end - t, 0.02));
        var gas = gas_at(p, a, b, share, t / fire.cells.w);
        // The leaning smoke thins out before the side of its box cuts it.
        if lean > 0.0 {
            gas.smoke *= saturate((fire.cells.x - (eye_at.x + way.x * t)) / fire.cells.x * 6.0);
        }
        if gas.smoke > 0.0 || gas.flame > 0.0 {
            let l0 = textureSampleLevel(light_tex, smooth_sampler,
                in_sheet(p * 0.5, half_cells, a, fire.across.y, fire.light_texel.xyz), 0.0);
            let l1 = textureSampleLevel(light_tex, smooth_sampler,
                in_sheet(p * 0.5, half_cells, b, fire.across.y, fire.light_texel.xyz), 0.0);
            var l = mix(l0, l1, share);
            l = l * l;
            let sigma = gas.smoke * fire.play.w;
            // The baked light is too coarse for a billow's own shadow, so the
            // smoke a little nearer the suns shades it.
            if through > 0.35 {
                let toward = p + between_suns * (1.1 / fire.cells.w);
                let shading = textureSampleLevel(smoke_tex, smooth_sampler,
                    in_sheet(toward, fire.cells.xyz, a, fire.across.x, fire.smoke_texel.xyz), 0.0).x;
                shaded = exp(-shading * shading * fire.play.w * 0.9);
            }
            let relief = shaded * gas.open;
            let light = (sun1 * l.x + sun2 * l.y) * relief + fire.sky.rgb * (l.z * gas.open)
                + fire.glow.rgb * (l.w * flicker * gas.open);
            let gone = 1.0 - exp(-sigma * step);
            var out = fire.smoke.rgb * light * gone;
            out += flame_colour(gas.flame) * (fire.smoke.w * gas.flame * gas.flame * (0.3 + 1.4 * gas.flame) * step);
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
        let hazy = fire.fog_colour.w > 0.0;
        let range = select(vec4<f32>(fire.fog.xy, 0.0, 0.0), vec4<f32>(0.0, 0.0, fire.fog.xy), hazy);
        let fog = fog_share(range, fire.fog_colour.w, depth / weight);
        // The main shader mixes its fog in the display's curve, not in light.
        let whole = max(1.0 - through, 1e-3);
        let own = pow(clamp(sum / whole, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0 / 2.2));
        let over = max(sum - vec3<f32>(whole), vec3<f32>(0.0)) * (1.0 - fog);
        sum = pow(mix(own, fire.fog_colour.rgb, fog), vec3<f32>(2.2)) * whole + over;
    }
    // Over an empty sky `volumetrics.wesl` adds no light to the air before the
    // smoke. It fades from 0.6 of its reach on, so it gathers 0.8 of it.
    if scene > 1e5 {
        let gathered = min(depth / weight, fire.shaft1_way.w * 0.8);
        let air = shaft(ray, fire.shaft1_way.xyz, fire.shaft1.rgb) + shaft(ray, fire.shaft2_way.xyz, fire.shaft2.rgb);
        sum += min(air * gathered, vec3<f32>(0.15)) * (1.0 - through);
    }
    return vec4<f32>(min(sum, vec3<f32>(600.0)), through);
}
}
@if(FIRES_LAY) {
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
