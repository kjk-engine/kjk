// Makes the clouds of a calculated sky (`clouds.rs`): their patterns once, and
// a small part of the sky's picture and of the shade on the land in each
// frame. Lengths are kilometres, z is up as in the game.
//
// All of it was written for kjk. The light inside a cloud is a formula fitted
// to about 162 million light paths that were traced through such clouds
// (`many_bounces`).

import kjk::sky_air::view_uv;
import kjk::sky_clouds::{
    CloudsNow, NOW_TEXELS, PI, PLANET_KM, cloud_phase, cloud_reach, picture_way, thick_clouds, thick_light, thin_at,
    thin_clouds, y_up,
};

struct Make {
    // xy where the eye or the map stands (east and north of the area's
    // middle), z how far apart the pixels of this frame are, w which layer.
    here: vec4<f32>,
    // xy the first pixel of this frame, z the first layer of the stored shade.
    pixel: vec4<f32>,
    // The way toward each sun, w 1 when there is one.
    sun1: vec4<f32>,
    sun2: vec4<f32>,
    // How far the wind has moved the map (xy), the bumps (zw) and the fine
    // bumps (`sky_file::clouds::Drift`).
    drift: vec4<f32>,
    fine: vec4<f32>,
    // The height of the bases, how tall the clouds are over that, what a
    // kilometre takes out, and how soft the edges are.
    body: vec4<f32>,
    // How far the bumps reach out of the tops and the bases, and how large
    // they and the fine ones are.
    bumps: vec4<f32>,
    // x how much longer the bumps are along the wind, yz the wind's way, w the
    // map's repeat.
    along: vec4<f32>,
    // The kind, the cover, the seed's number and how many banks there are.
    form: vec4<f32>,
    // How dark the creases are, how much brighter the bases, where the air
    // hides most of a cloud, and how much of the suns the shade takes.
    look: vec4<f32>,
    // The flat layer as `CloudsNow::thin`, then its amount, its height, how
    // far it closes its gaps and how broad its veils are.
    thin: vec4<f32>,
    thin_more: vec4<f32>,
    // The banks, two rows each: bearing, half its width, distance, half its
    // depth. Then its height and its density.
    banks: array<vec4<f32>, 48>,
}

@group(0) @binding(0) var<uniform> make: Make;
@group(0) @binding(1) var wrapping: sampler;
@group(0) @binding(2) var clamping: sampler;
@group(0) @binding(3) var noise_tex: texture_3d<f32>;
@group(0) @binding(4) var map_tex: texture_2d<f32>;
@group(0) @binding(5) var stored_tex: texture_3d<f32>;
@group(0) @binding(6) var threads_tex: texture_2d<f32>;
@group(0) @binding(7) var thin_tex: texture_2d<f32>;
@group(0) @binding(8) var lights_tex: texture_2d_array<f32>;
@group(0) @binding(9) var mores_tex: texture_2d_array<f32>;
@group(0) @binding(10) var near_tex: texture_2d_array<f32>;
@group(0) @binding(11) var land_tex: texture_2d_array<f32>;
@group(0) @binding(12) var sky_tex: texture_2d<f32>;
@group(0) @binding(13) var shade_tex: texture_2d<f32>;
@group(0) @binding(14) var<uniform> given: CloudsNow;
@group(0) @binding(15) var<uniform> land_moved: vec4<f32>;
@group(0) @binding(20) var out_noise: texture_storage_3d<rgba8unorm, write>;
@group(0) @binding(21) var out_flat: texture_storage_2d<rgba16float, write>;
@group(0) @binding(22) var out_stored: texture_storage_3d<rgba16float, write>;
@group(0) @binding(23) var out_lights: texture_storage_2d_array<rgba16float, write>;
@group(0) @binding(24) var out_mores: texture_storage_2d_array<rgba8unorm, write>;
@group(0) @binding(25) var out_layers: texture_storage_2d_array<rgba16float, write>;
@group(0) @binding(26) var out_now: texture_storage_2d<rgba32float, write>;
@group(0) @binding(27) var<storage, read_write> out_shares: array<vec4<f32>, 2>;

// ---- The patterns, made once ----

fn hash3(p: vec3<i32>, period: i32, seed: u32) -> vec3<f32> {
    let q = vec3<u32>(((p % period) + period) % period);
    var v = (q.x * 1597334673u) ^ (q.y * 3812015801u) ^ (q.z * 2798796415u) ^ (seed * 2654435769u);
    v = (v ^ (v >> 16u)) * 2246822519u;
    v = (v ^ (v >> 13u)) * 3266489917u;
    let a = v ^ (v >> 16u);
    let b = (a ^ 0x5bd1e995u) * 1540483477u;
    let c = (b ^ (b >> 15u)) * 2246822519u;
    return vec3<f32>(f32(a & 0xffffu), f32((b >> 8u) & 0xffffu), f32((c >> 9u) & 0xffffu)) / 65535.0;
}

/// Round bumps.
fn bumps3(p: vec3<f32>, period: i32, seed: u32) -> f32 {
    let x = p * f32(period);
    let i = vec3<i32>(floor(x));
    let f = fract(x);
    var least = 9.0;
    for (var a = -1; a < 2; a++) {
        for (var b = -1; b < 2; b++) {
            for (var c = -1; c < 2; c++) {
                let o = vec3<i32>(a, b, c);
                let r = vec3<f32>(o) + hash3(i + o, period, seed) - f;
                least = min(least, dot(r, r));
            }
        }
    }
    return clamp(1.0 - least, 0.0, 1.0);
}

fn smooth3(p: vec3<f32>, period: i32, seed: u32) -> f32 {
    let x = p * f32(period);
    let i = vec3<i32>(floor(x));
    let f = fract(x);
    let w = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    var r: array<f32, 8>;
    for (var k = 0; k < 8; k++) {
        let o = vec3<i32>(k & 1, (k >> 1u) & 1, (k >> 2u) & 1);
        r[k] = dot(hash3(i + o, period, seed) * 2.0 - 1.0, f - vec3<f32>(o));
    }
    let a = mix(mix(r[0], r[1], w.x), mix(r[2], r[3], w.x), w.y);
    let b = mix(mix(r[4], r[5], w.x), mix(r[6], r[7], w.x), w.y);
    return mix(a, b, w.z);
}

@compute @workgroup_size(4, 4, 4)
fn noise(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = (vec3<f32>(id) + 0.5) / 128.0;
    let f = smooth3(p, 3, 5u) + 0.5 * smooth3(p, 7, 6u) + 0.25 * smooth3(p, 14, 7u) + 0.125 * smooth3(p, 29, 8u);
    let billow = bumps3(p, 4, 1u) * 0.55 + bumps3(p, 9, 2u) * 0.28 + bumps3(p, 19, 3u) * 0.17;
    let small = bumps3(p, 5, 9u) * 0.5 + bumps3(p, 11, 10u) * 0.3 + bumps3(p, 23, 11u) * 0.2;
    textureStore(out_noise, id, vec4<f32>(
        clamp((billow - 0.62) * 1.55 + 0.5 + f * 0.32, 0.0, 1.0),
        clamp(0.5 + f * 0.75, 0.0, 1.0),
        clamp((small - 0.62) * 1.7 + 0.5, 0.0, 1.0),
        1.0,
    ));
}

fn hash2(p: vec2<i32>, period: i32, seed: u32) -> vec2<f32> {
    let q = vec2<u32>(((p % period) + period) % period);
    var v = (q.x * 1597334673u) ^ (q.y * 3812015801u) ^ (seed * 2654435769u);
    v = (v ^ (v >> 16u)) * 2246822519u;
    v = (v ^ (v >> 13u)) * 3266489917u;
    let a = v ^ (v >> 16u);
    let b = (a ^ 0x5bd1e995u) * 1540483477u;
    return vec2<f32>(f32(a & 0xffffu), f32((b >> 8u) & 0xffffu)) / 65535.0;
}

fn smooth2(p: vec2<f32>, period: vec2<i32>, seed: u32) -> f32 {
    let x = p * vec2<f32>(period);
    let i = vec2<i32>(floor(x));
    let f = fract(x);
    let w = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    var r: array<f32, 4>;
    for (var k = 0; k < 4; k++) {
        let o = vec2<i32>(k & 1, k >> 1u);
        let c = (((i + o) % period) + period) % period;
        r[k] = dot(hash2(c, 65536, seed) * 2.0 - 1.0, f - vec2<f32>(o));
    }
    return mix(mix(r[0], r[1], w.x), mix(r[2], r[3], w.x), w.y);
}

/// `count` layers of smooth noise, each half as strong and twice as fine.
fn layered(p: vec2<f32>, period: vec2<i32>, seed: u32, count: i32) -> f32 {
    var share = 1.0;
    var sum = 0.0;
    var q = period;
    for (var i = 0; i < min(count, 8); i++) {
        sum += share * smooth2(p, q, seed + u32(i));
        share *= 0.5;
        q *= 2;
    }
    return sum;
}

fn seeded(number: u32) -> u32 {
    return number + u32(make.form.z) * 1009u;
}

/// The threads of the flat layer: x how thick, y the broad gaps, zw a bend.
@compute @workgroup_size(8, 8)
fn threads(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = (vec2<f32>(id.xy) + 0.5) / vec2<f32>(textureDimensions(out_flat));
    let bend = vec2<f32>(layered(p, vec2<i32>(3, 3), seeded(40u), 5), layered(p, vec2<i32>(3, 3), seeded(50u), 5));
    let q = p + bend * vec2<f32>(0.10, 0.05);
    // Long threads: few waves along x, many across.
    let long = layered(q, vec2<i32>(2, 14), seeded(60u), 6);
    let fine = layered(p + bend * 0.05, vec2<i32>(6, 44), seeded(70u), 5);
    let body = layered(q, vec2<i32>(4, 7), seeded(80u), 6);
    let thick = smoothstep(-0.12, 0.75, body * 0.75 + long * 0.62 + fine * 0.22);
    let gaps = layered(p, vec2<i32>(5, 7), seeded(90u), 4) * 0.6 + 0.5;
    textureStore(out_flat, id.xy, vec4<f32>(thick * (0.75 + 0.5 * fine), gaps, bend * 0.5 + 0.5));
}

/// The flat layer's patterns mixed into one, four repeats of the threads wide
/// and in the four strips that `thin_at` reads.
@compute @workgroup_size(8, 8)
fn thin(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = vec2<f32>(textureDimensions(out_flat));
    let along = (f32(id.x) + 0.5) / size.x;
    let across = (f32(id.y) + 0.5 - 1.0) / (size.y - 2.0);
    var strips = vec4<f32>(0.0);
    for (var strip = 0u; strip < 4u; strip++) {
        let r = vec2<f32>(along, (f32(strip) + across) * 0.25) * 4.0;
        let gaps = textureSampleLevel(threads_tex, wrapping, r * 0.25 + vec2<f32>(0.21, 0.43), 0.0);
        let own = textureSampleLevel(threads_tex, wrapping, r + (gaps.zw - 0.5) * 0.16, 0.0).x;
        let broad = textureSampleLevel(threads_tex, wrapping, r * vec2<f32>(0.75, 0.25) + (gaps.zw - 0.5) * 0.07 + 0.37, 0.0).x;
        strips[strip] = max(
            mix(own, broad * 1.25 + own * 0.22, make.thin_more.w) * smoothstep(0.30, 0.62, gaps.y + make.thin_more.z),
            0.0,
        );
    }
    textureStore(out_flat, id.xy, strips);
}

fn domes(p: vec2<f32>, cells: i32, seed: u32, share: f32) -> f32 {
    let x = p * f32(cells);
    let i = vec2<i32>(floor(x));
    let f = fract(x);
    var most = -0.6;
    for (var a = -1; a < 2; a++) {
        for (var b = -1; b < 2; b++) {
            let o = vec2<i32>(a, b);
            let r = hash2(i + o, cells, seed);
            let z = hash2(i + o, cells, seed + 7u);
            if z.y > share {
                continue;
            }
            let d = length(vec2<f32>(o) + 0.15 + 0.7 * r - f) / (0.28 + 0.42 * z.x);
            most = max(most, (0.35 + 0.65 * z.x) * (sqrt(max(1.0 - d * d, 0.0)) - 0.55 * max(d - 1.0, 0.0)));
        }
    }
    return most;
}

/// The clouds from above: x how tall, y how dense, z how far the base is over
/// or under its height.
@compute @workgroup_size(8, 8)
fn map(@builtin(global_invocation_id) id: vec3<u32>) {
    let uv = (vec2<f32>(id.xy) + 0.5) / vec2<f32>(textureDimensions(out_flat));
    let p = (uv - 0.5) * make.along.w;
    let kind = i32(make.form.x);
    let cover = make.form.y;
    let n = layered(uv, vec2<i32>(8, 8), seeded(1u), 6);
    let m = layered(uv, vec2<i32>(26, 26), seeded(11u), 5);
    let bent = uv + vec2<f32>(layered(uv, vec2<i32>(12, 12), seeded(21u), 4), layered(uv, vec2<i32>(12, 12), seeded(31u), 4)) * 0.012;
    var tall = -0.6;
    var dense = 1.0;
    var base = 0.0;
    if kind == 0 {
        let q = p * (1.0 + 0.12 * n);
        let bearing = degrees(atan2(q.y, q.x));
        let r = length(q);
        let tear = layered(vec2<f32>(bearing / 360.0, log(max(r, 0.5)) / 3.0) + n * 0.01, vec2<i32>(14, 22), seeded(500u), 6);
        for (var i = 0u; i < min(u32(make.form.w), 24u); i++) {
            let bank = make.banks[i * 2u];
            let more = make.banks[i * 2u + 1u];
            var turn = bearing - bank.x;
            turn -= 360.0 * round(turn / 360.0);
            let out = length(vec2<f32>(turn / bank.y, (r - bank.z) / bank.w));
            let v = more.x * (1.40 - out * 1.35) + (n * 0.4 + m * 0.5 + tear * 1.25) * more.x * 0.95;
            if v > tall {
                tall = min(v, more.x * 1.15);
                dense = more.y;
            }
        }
        base = (n * 0.6 + m * 0.6) * 0.16;
    } else if kind == 1 {
        let field = smoothstep(-0.35, 0.25, n);
        let big = domes(bent, 16, seeded(100u), cover * 0.75);
        let small = domes(bent + 0.013, 34, seeded(200u), cover * 0.9);
        tall = max(big * make.body.y * 0.86 * (0.55 + 0.45 * field), small * make.body.y * 0.30) + m * 0.16 * step(-0.3, big);
        base = 0.05 * n + 0.05 * m;
    } else if kind == 2 {
        // A cover under 1 lets the thin places open.
        tall = make.body.y * 0.5 + n * 0.42 + m * 0.22 - (1.0 - cover) * 1.3;
        dense = clamp(0.72 + n * 0.75 + m * 0.45, 0.16, 1.5);
        base = n * 0.20 + m * 0.12;
    } else {
        let roll = layered(uv + vec2<f32>(n, m) * 0.02, vec2<i32>(16, 40), seeded(300u), 6);
        let big = layered(uv, vec2<i32>(15, 15), seeded(320u), 5);
        let wide = (1.0 - cover) * 10.0;
        let gap = smoothstep(13.0 * wide, 23.0 * wide + 0.01, length(p - vec2<f32>(22.2, 13.6)) + 11.0 * n + 6.0 * m);
        tall = mix(-0.7, make.body.y * (0.25 + 0.565 * max(domes(bent, 11, seeded(400u), 0.5), 0.0)) + big * 1.5 + m * 0.6, gap);
        dense = clamp(0.62 + roll * 0.9 + big * 1.2 + m * 0.6, 0.07, 1.5);
        base = (roll * 0.55 + big * 0.45 + m * 0.32) * gap;
    }
    textureStore(out_flat, id.xy, vec4<f32>(tall, dense, base, 0.0));
}

// ---- The thick clouds ----

fn high(p: vec3<f32>) -> f32 {
    return p.z + dot(p.xy, p.xy) / (2.0 * PLANET_KM);
}

fn map_at(p: vec3<f32>) -> vec4<f32> {
    return textureSampleLevel(map_tex, wrapping, (make.here.xy + p.xy - make.drift.xy) / make.along.w + 0.5, 0.0);
}

/// How far a place is inside the cloud at most, from the map alone.
fn rough(m: vec4<f32>, h: f32) -> f32 {
    let over = h - make.body.x - m.z;
    return min(m.x + make.bumps.x - over, (over + make.bumps.y) * 1.5);
}

// The last bumps that were read: 0 in a crease, 1 on a knob. The large ones
// alone, and with the fine ones.
var<private> broad: f32;
var<private> knobs: f32;

/// How far the place `p` is inside the cloud, in kilometres.
fn inside(p: vec3<f32>, h: f32, m: vec4<f32>, fine: bool) -> f32 {
    let far = 1.0 / (1.0 + dot(p, p) * 0.0006);
    let over = h - make.body.x - m.z;
    let w = make.along.yz;
    let at = make.here.xy + p.xy;
    let q = vec3<f32>(dot(at, w) / make.along.x, dot(at, vec2<f32>(-w.y, w.x)), h);
    let n = textureSampleLevel(noise_tex, wrapping, q / make.bumps.z - vec3<f32>(make.drift.z, 0.0, make.drift.w), 0.0);
    var v = m.x - over + (n.x * 2.0 - 1.0) * make.bumps.x * 0.72;
    knobs = n.x;
    broad = 0.6 * n.x + 0.4 * n.y;
    if fine {
        let bent = (q + (n.yyx - 0.5) * 0.25) / make.bumps.w - vec3<f32>(make.fine.x, 0.0, make.fine.y) + 0.37;
        let n2 = textureSampleLevel(noise_tex, wrapping, bent, 0.0);
        v += (n2.z * 2.0 - 1.0) * make.bumps.x * 0.28 * far;
        knobs = mix(n.x, 0.5 * n.x + 0.5 * n2.z, far);
    }
    return min(v, (over + (n.y * 2.0 - 1.0) * make.bumps.y) * 1.5);
}

/// What a kilometre takes out at `p`, with edges blurred by `w` for long steps.
fn blurred(p: vec3<f32>, w: f32) -> f32 {
    let h = high(p);
    let m = map_at(p);
    if rough(m, h) <= -w {
        return 0.0;
    }
    return smoothstep(-0.6 * w, make.body.w + 0.6 * w, inside(p, h, m, false)) * make.body.z * m.y;
}

/// The cloud beyond this is in the stored shade, and the cloud before it is
/// read where it is.
const NEAR_KM: f32 = 0.35;

fn shade_low() -> f32 {
    return make.body.x - make.bumps.y - 0.3;
}

fn shade_high() -> f32 {
    return make.body.x + make.body.y + make.bumps.x;
}

/// How much cloud stands toward each sun, beyond the first part.
fn stored(p: vec3<f32>) -> vec2<f32> {
    let z = (high(p) - shade_low()) / (shade_high() - shade_low());
    let at = vec3<f32>((make.here.xy + p.xy - make.drift.xy) / make.along.w + 0.5, clamp(z, 0.04, 0.96));
    return textureSampleLevel(stored_tex, wrapping, at, 0.0).xy;
}

/// The light of a sun after many bounces, fitted to traced paths. `tau` is the
/// cloud toward the sun, `above` and `below` the cloud over and under.
fn many_bounces(tau: f32, c: f32, up: f32, above: f32, below: f32) -> f32 {
    let e1 = exp(-1.1 * tau);
    let e2 = exp(-0.11 * tau);
    let h = cloud_phase(c, 0.6);
    let d1 = up / (1.0 + 0.06 * above);
    let d2 = up / (1.0 + 0.5 * above);
    let l = 1.0 / (1.0 + 0.15 * below);
    return max(
        e1 * (0.065684 - 0.012384 * c - 0.19084 * h - 0.085589 * l) + e2 * (0.094145 + 0.023477 * c + 0.55419 * h - 0.084413 * l)
            + d1 * (0.11746 + 0.0046322 * c) - 0.082339 * d2,
        0.0,
    );
}

fn one_bounce(tau: f32, c: f32) -> f32 {
    return cloud_phase(c, 0.85) * exp(-0.9 * pow(max(tau, 0.0), 0.65));
}

/// How strongly the cloud at `p` answers each sun, the sky and the land.
fn answers_at(p: vec3<f32>, h: f32, m: vec4<f32>, c: vec2<f32>, tau: vec2<f32>, knob: f32, wide: f32) -> vec4<f32> {
    let over = h - make.body.x - m.z;
    let tall = m.x + make.bumps.x * 0.4;
    let above = max(tall - over, 0.0) * make.body.z * m.y * 0.7;
    let below = max(over, 0.0) * make.body.z * m.y * 0.7;
    // All light leaves up or down, so the shares of sky and land add up to 1.
    let sky = (1.2 + 0.19 * below) / (2.4 + 0.19 * (above + below));
    // Chosen and not measured: darker creases, on the parts the sun reaches,
    // and brighter bases.
    let part = smoothstep(0.02, 0.45, over / max(tall, 0.05));
    let detail = make.look.x;
    let lit = mix(vec2<f32>(0.45), vec2<f32>(1.0), exp(-0.06 * tau));
    let crease = clamp(
        exp(detail * mix(vec2<f32>(0.15 * (wide - 0.45)), lit * (knob - 0.70), part) * 3.0),
        vec2<f32>(0.12),
        vec2<f32>(1.5),
    );
    let lift = 1.0 + make.look.y * min(detail, 1.0) * (1.0 - part);
    let soft = mix(1.0, crease.x, mix(1.0, 0.7, part));
    let first = one_bounce(tau.x, c.x) + many_bounces(tau.x, c.x, max(make.sun1.z, 0.02), above, below) * crease.x;
    let second = one_bounce(tau.y, c.y) + many_bounces(tau.y, c.y, max(make.sun2.z, 0.02), above, below) * crease.y;
    return vec4<f32>(first * make.sun1.w, second * make.sun2.w, sky * soft, (1.0 - sky) * soft) * lift;
}

/// The stored shade: how much cloud stands toward each sun beyond the first
/// part, by place and height. It moves with the map.
@compute @workgroup_size(8, 8, 1)
fn store(@builtin(global_invocation_id) id: vec3<u32>) {
    let cell = vec3<u32>(id.xy, id.z + u32(make.pixel.z));
    let size = vec3<f32>(textureDimensions(out_stored));
    let uv = (vec2<f32>(cell.xy) + 0.5) / size.xy;
    // The nearest of the places that this cell stands for.
    var p = (uv - 0.5) * make.along.w + make.drift.xy - make.here.xy;
    p -= make.along.w * round(p / make.along.w);
    let place = vec3<f32>(p, mix(shade_low(), shade_high(), (f32(cell.z) + 0.5) / size.z) - dot(p, p) / (2.0 * PLANET_KM));
    var sums = vec2<f32>(0.0);
    let suns = array<vec4<f32>, 2>(make.sun1, make.sun2);
    for (var s = 0; s < 2; s++) {
        let sun = suns[s];
        if sun.w < 0.5 {
            continue;
        }
        var t = NEAR_KM;
        var step_km = 0.12;
        var tau = 0.0;
        for (var i = 0; i < 28; i++) {
            let c = place + sun.xyz * (t + 0.5 * step_km);
            if high(c) > shade_high() || tau > 60.0 {
                break;
            }
            tau += blurred(c, max(step_km * 0.8, 0.25)) * step_km;
            t += step_km;
            step_km *= 1.2;
        }
        sums[s] = min(tau, 60.0);
    }
    textureStore(out_stored, cell, vec4<f32>(sums, 0.0, 0.0));
}

/// One pixel in every `here.z` squared of the sky's picture.
@compute @workgroup_size(8, 8)
fn picture(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(out_lights);
    let pixel = id.xy * u32(make.here.z) + vec2<u32>(make.pixel.xy);
    let layer = i32(make.here.w);
    if any(pixel >= size) {
        return;
    }
    let seen = picture_way((vec2<f32>(pixel) + 0.5) / f32(size.x));
    if seen.w < 0.5 {
        textureStore(out_lights, pixel, layer, vec4<f32>(0.0, 0.0, 0.0, 1.0));
        textureStore(out_mores, pixel, layer, vec4<f32>(0.0, 0.0, 0.14, 0.0));
        return;
    }
    let way = seen.xyz;
    let from_km = cloud_reach(way, max(make.body.x - make.bumps.y - 0.35, 0.05));
    let to_km = min(cloud_reach(way, make.body.x + make.body.y + make.bumps.x), 130.0);
    let cosines = vec2<f32>(dot(way, make.sun1.xyz), dot(way, make.sun2.xyz));
    var through = 1.0;
    var lights = vec3<f32>(0.0);
    var land = 0.0;
    var air = 0.0;
    var far = 0.0;
    var weights = 0.0;
    var kept = vec2<f32>(-1.0);
    var t = from_km + 0.5 * (0.05 + 0.008 * from_km);
    var before = -1.0;
    var last_step = 0.0;
    var edge = false;
    for (var i = 0; i < 220; i++) {
        if t > to_km || through < 0.01 {
            break;
        }
        let p = way * t;
        let h = high(p);
        let m = map_at(p);
        let r = rough(m, h);
        let fine_step = 0.035 + 0.0065 * t;
        if r <= 0.0 {
            kept = vec2<f32>(-1.0);
            last_step = clamp(-r * 0.45, fine_step * 0.8, 1.2);
            t += last_step;
            before = min(r, -0.01);
            edge = false;
            continue;
        }
        let s = inside(p, h, m, true);
        let step_km = select(
            fine_step * mix(0.28, 1.0, smoothstep(0.0, 2.5 * make.body.w, s)),
            fine_step * 0.6 + clamp(-s * 0.22, 0.0, 0.14),
            s < 0.0,
        );
        if s > 0.0 && before < 0.0 && !edge {
            // Back to where the ray came into the cloud.
            t -= last_step * s / (s - before);
            edge = true;
            t += fine_step * 0.25;
            continue;
        }
        if s < 0.0 {
            edge = false;
        }
        before = s;
        last_step = step_km;
        let dense = smoothstep(0.0, make.body.w, s) * make.body.z * m.y;
        if dense > 0.001 {
            let knob = knobs;
            let wide = broad;
            // Every second step inside a cloud keeps the shade of the step
            // before.
            var tau = kept;
            if kept.x >= 0.0 {
                kept = vec2<f32>(-1.0);
            } else {
                tau = stored(p);
                tau.x += blurred(p + make.sun1.xyz * (NEAR_KM * 0.5), NEAR_KM * 0.8) * NEAR_KM;
                if make.sun2.w > 0.5 {
                    tau.y += blurred(p + make.sun2.xyz * (NEAR_KM * 0.5), NEAR_KM * 0.8) * NEAR_KM;
                }
                kept = tau;
            }
            let answers = answers_at(p, h, m, cosines, tau, knob, wide);
            let left = exp(-dense * step_km);
            let haze = 1.0 - exp(-pow(t / make.look.z, 1.4));
            let w = through * (1.0 - left);
            lights += w * (1.0 - haze) * answers.xyz;
            land += w * (1.0 - haze) * answers.w;
            air += w * haze;
            far += w * t;
            weights += w;
            through *= left;
        }
        t += step_km;
    }
    if through < 0.012 {
        through = 0.0;
    }
    let distance = select(cloud_reach(way, make.body.x + 0.2), far / max(weights, 1e-5), weights > 0.003);
    textureStore(out_lights, pixel, layer, vec4<f32>(lights, through));
    textureStore(out_mores, pixel, layer, vec4<f32>(air, land * 0.5, sqrt(1.0 / max(distance, 1.0)), 0.0));
}

/// A small, smooth picture of how near the clouds are, as one over the
/// distance.
@compute @workgroup_size(8, 8)
fn near(@builtin(global_invocation_id) id: vec3<u32>) {
    let layer = i32(make.here.w);
    let size = vec2<i32>(textureDimensions(lights_tex));
    let cell = size.x / i32(textureDimensions(out_layers).x);
    var sum = 0.0;
    var weights = 0.0;
    for (var y = -6; y <= 6; y++) {
        for (var x = -6; x <= 6; x++) {
            let p = vec2<i32>(id.xy) * cell + cell / 2 + vec2<i32>(x, y) * cell / 3;
            if any(p < vec2<i32>(0)) || any(p >= size) {
                continue;
            }
            let k = (1.0 - textureLoad(lights_tex, p, layer, 0).a + 0.004) * exp(-f32(x * x + y * y) / 14.0);
            let root = textureLoad(mores_tex, p, layer, 0).z;
            sum += k * root * root;
            weights += k;
        }
    }
    textureStore(out_layers, id.xy, layer, vec4<f32>(sum / max(weights, 1e-5), 0.0, 0.0, 0.0));
}

// ---- The shade on the land ----

/// How wide the map of the shade is (`odyssey_cloud_shade.wesl` has it too).
const LAND_KM: f32 = 4.096;

/// What the clouds let through of each sun on its way to one place of the
/// land. The light that a cloud sends almost straight on still counts as the
/// sun's, so a cloud takes less from the land than from the view of the sun.
@compute @workgroup_size(8, 8)
fn land(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(out_layers);
    let pixel = id.xy * u32(make.here.z) + vec2<u32>(make.pixel.xy);
    if any(pixel >= size) {
        return;
    }
    // The map lies as the render space does: its rows run to the south.
    let at = ((vec2<f32>(pixel) + 0.5) / vec2<f32>(size) - 0.5) * LAND_KM * vec2<f32>(1.0, -1.0);
    var given_through = vec2<f32>(1.0);
    let suns = array<vec4<f32>, 2>(make.sun1, make.sun2);
    for (var s = 0; s < 2; s++) {
        let sun = suns[s];
        if sun.w < 0.5 || sun.z < 0.01 {
            continue;
        }
        let from_km = cloud_reach(sun.xyz, max(shade_low(), 0.05));
        let to_km = min(cloud_reach(sun.xyz, shade_high()), 130.0);
        let step_km = (to_km - from_km) / 32.0;
        var tau = 0.0;
        for (var i = 0; i < 32; i++) {
            let t = from_km + (f32(i) + 0.5) * step_km;
            tau += blurred(vec3<f32>(at, 0.0) + sun.xyz * t, step_km * 0.8) * step_km;
        }
        let t = cloud_reach(sun.xyz, make.thin_more.y);
        let flat_tau = thin_at(thin_tex, wrapping, make.thin, make.here.xy + at + sun.xy * t) * make.thin_more.x
            * exp(-t * t / 2600.0) / max(sun.z + t / PLANET_KM, 0.09);
        given_through[s] = mix(1.0, exp(-0.5 * tau - 0.25 * flat_tau), make.look.w);
    }
    textureStore(out_layers, pixel, i32(make.here.w), vec4<f32>(given_through, 0.0, 0.0));
}

/// The shade on the land now: the two maps that are shown, moved by the wind.
@compute @workgroup_size(8, 8)
fn shade(@builtin(global_invocation_id) id: vec3<u32>) {
    let uv = (vec2<f32>(id.xy) + 0.5) / vec2<f32>(textureDimensions(out_flat));
    let gone = land_moved / LAND_KM;
    let one = textureSampleLevel(land_tex, clamping, uv - vec2<f32>(gone.x, -gone.y), i32(given.sun1.w + 0.5), 0.0);
    let two = textureSampleLevel(land_tex, clamping, uv - vec2<f32>(gone.z, -gone.w), i32(given.sun2.w + 0.5), 0.0);
    textureStore(out_flat, id.xy, mix(one, two, given.land.w));
}

// ---- What is shown now ----

fn sky_at(way: vec3<f32>) -> vec3<f32> {
    return textureSampleLevel(sky_tex, wrapping, view_uv(y_up(way)), 0.0).rgb;
}

fn some_way(index: u32, count: u32) -> vec3<f32> {
    let up = (f32(index) + 0.5) / f32(count);
    let turn = f32(index) * 2.39996323;
    let side = sqrt(max(1.0 - up * up, 0.0));
    return vec3<f32>(side * cos(turn), side * sin(turn), up);
}

/// Gathers the sky's mean light and writes what the sky's shader reads. It
/// also works out the light of the sky's high and low part with its clouds,
/// against the brightness of the clear sky, how much of the sky the clouds
/// cover, and how much of the first sun reaches the area.
@compute @workgroup_size(1)
fn gather() {
    var now = given;
    var whole = vec3<f32>(0.0);
    var top = vec4<f32>(0.0);
    for (var i = 0u; i < 192u; i++) {
        let way = some_way(i, 192u);
        let light = sky_at(way);
        whole += light / 192.0;
        top += vec4<f32>(light, 1.0) * smoothstep(0.2, 0.7, way.z);
    }
    whole *= given.sky.x;
    let weigh = vec3<f32>(0.2126, 0.7152, 0.0722);
    // Light from the land keeps its brightness, and most of its colour gives
    // way to the sky's. This is chosen and not measured.
    now.land = vec4<f32>(mix(whole * dot(given.land.rgb, weigh) / max(dot(whole, weigh), 1e-5), given.land.rgb, 0.2), given.land.w);
    now.sky = vec4<f32>(whole, given.sky.w);
    now.high = vec4<f32>(top.rgb / top.w * given.sky.x, given.high.w);
    let rows = array<vec4<f32>, 11>(
        now.sun1_way, now.sun2_way, now.sun1, now.sun2, now.land, now.sky, now.high, now.gone1, now.gone2, now.thin, now.air,
    );
    for (var i = 0u; i < NOW_TEXELS; i++) {
        textureStore(out_now, vec2<u32>(i, 0u), rows[i]);
    }
    var clear_high = vec3<f32>(0.0);
    var clear_low = vec3<f32>(0.0);
    var seen_high = vec3<f32>(0.0);
    var seen_low = vec3<f32>(0.0);
    var open = 0.0;
    for (var i = 0u; i < 192u; i++) {
        let way = some_way(i, 192u);
        let clear = sky_at(way);
        let veil = thin_clouds(now, thin_tex, wrapping, way, clear);
        let thick = thick_clouds(now, lights_tex, mores_tex, near_tex, clamping, way);
        let seen = (clear * veil.a + veil.rgb) * thick.light.w + thick_light(now, thick, clear);
        clear_high += clear * way.z;
        clear_low += clear * (1.0 - way.z);
        seen_high += seen * way.z;
        seen_low += seen * (1.0 - way.z);
        open += veil.a * thick.light.w / 192.0;
    }
    var reached = 0.0;
    for (var i = 0u; i < 64u; i++) {
        let at = (vec2<f32>(f32(i % 8u), f32(i / 8u)) + 0.5) / 8.0 - 0.5;
        reached += textureSampleLevel(shade_tex, clamping, 0.5 + at * 0.25, 0.0).x / 64.0;
    }
    out_shares[0] = vec4<f32>(seen_high / max(dot(clear_high, weigh), 1e-6), reached);
    out_shares[1] = vec4<f32>(seen_low / max(dot(clear_low, weigh), 1e-6), 1.0 - open);
}
