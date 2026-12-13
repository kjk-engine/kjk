// The rings raindrops leave on puddles, as a slope to add to the water's
// normal. The surfaces (`odyssey.wesl`) shade with it and the screen-space
// reflections (`ssr.wesl`) bend with it, so a reflection breaks up where a
// ring passes.

fn ripple_hash(v: u32) -> u32 {
    var x = v;
    x = (x ^ (x >> 15u)) * 2246822519u;
    x = (x ^ (x >> 13u)) * 3266489917u;
    return x ^ (x >> 16u);
}

// One layer of rings: one drop per cell per cycle, a cell lit only when its
// own number is under `drops`.
fn ring_layer(p: vec2<f32>, t: f32, seed: f32, drops: f32) -> vec2<f32> {
    let cell_f = floor(p);
    let f = p - cell_f;
    let cell_u = vec2<u32>(vec2<i32>(cell_f) + vec2<i32>(65536));
    let s = u32(seed * 100.0);
    let base = cell_u.x * 1973u + cell_u.y * 9277u + s * 26699u;
    let u1 = ripple_hash(base);
    let h1 = f32(u1 & 1023u) * (1.0 / 1023.0);
    let h2 = f32((u1 >> 10u) & 1023u) * (1.0 / 1023.0);
    // The centre stays well inside the cell, so a ring never clips at its edge.
    let center = vec2<f32>(0.24 + 0.52 * h1, 0.24 + 0.52 * h2);
    let delta = f - center;
    let dist2 = dot(delta, delta);
    if dist2 >= 0.1764 {
        return vec2<f32>(0.0);
    }
    let h3 = f32((u1 >> 20u) & 1023u) * (1.0 / 1023.0);
    let cycle = t * (0.48 + 0.24 * h3) + h1 * 1.37 + h2 * 2.91;
    if drops < 1.0 {
        // A new number every cycle, so the lit cells change from drop to drop.
        let cyc_u = u32(i32(floor(cycle)) + 65536);
        let h4 = f32(ripple_hash(base + cyc_u * 747796405u) & 65535u) * (1.0 / 65535.0);
        if h4 >= drops {
            return vec2<f32>(0.0);
        }
    }
    let age = fract(cycle);
    let inv_dist = inverseSqrt(max(dist2, 4e-6));
    let dist = dist2 * inv_dist;
    let dr = dist - age * 0.34;
    let adr = abs(dr);
    if adr > 0.18 {
        return vec2<f32>(0.0);
    }
    let wave = sin(dr * 42.0) * exp2(-adr * 37.51007);
    let env = smoothstep(0.0, 0.08, age) * (1.0 - smoothstep(0.35, 1.0, age)) * smoothstep(0.42, 0.28, dist);
    return (delta * inv_dist) * (wave * env);
}

// `drops` is how much rain falls: 1 in heavy rain, 2.5 in a downpour. At 1
// the first four layers ring about 21 times a square metre a second, the
// splashes' rate; past 1 two finer layers fill in, to about 50 at 2.5.
// Finer layers fade out once their rings shrink below a pixel at `cam_d`.
fn rings_lod(world_xz: vec2<f32>, t: f32, drops: f32, cam_d: f32) -> vec2<f32> {
    if drops <= 0.0 {
        return vec2<f32>(0.0);
    }
    let heavy = min(drops, 1.0);
    let r1 = ring_layer(world_xz * 1.55, t, 1.0, heavy);
    let r2 = ring_layer(world_xz * 2.35 + vec2<f32>(17.3, 9.1), t * 1.13, 5.7, heavy);
    var rip = r1 + r2 * 0.72;
    if cam_d < 16.0 {
        let mid_fade = 1.0 - smoothstep(12.0, 16.0, cam_d);
        let r3 = ring_layer(world_xz * 3.1 + vec2<f32>(3.9, 27.4), t * 0.94, 9.3, heavy);
        let r4 = ring_layer(world_xz * 3.9 + vec2<f32>(31.6, 12.2), t * 1.07, 13.1, heavy);
        rip += (r3 + r4) * (0.55 * mid_fade);
        if drops > 1.0 && cam_d < 12.0 {
            let fine_fade = 1.0 - smoothstep(8.5, 12.0, cam_d);
            let pour = (drops - 1.0) / 1.5;
            let r5 = ring_layer(world_xz * 4.6 + vec2<f32>(7.7, 41.3), t * 1.02, 17.9, pour);
            let r6 = ring_layer(world_xz * 5.3 + vec2<f32>(23.1, 5.5), t * 0.97, 21.7, pour);
            rip += (r5 + r6) * (0.45 * fine_fade);
        }
    }
    return rip * 0.048;
}

fn rings(world_xz: vec2<f32>, t: f32, drops: f32) -> vec2<f32> {
    return rings_lod(world_xz, t, drops, 0.0);
}

// The broad unrest of water under rain: overlapping drops tilt the whole
// surface a little, everywhere, so a puddle never holds a still mirror.
// It reads at any distance, where single rings are smaller than a pixel.
fn unrest(world_xz: vec2<f32>, t: f32, drops: f32) -> vec2<f32> {
    if drops <= 0.0 {
        return vec2<f32>(0.0);
    }
    let p = world_xz * 3.7;
    let a = vec2<f32>(sin(p.x * 1.3 + t * 5.1 + sin(p.y * 0.7)), cos(p.y * 1.1 - t * 4.3 + sin(p.x * 0.9)));
    let b = vec2<f32>(sin(p.y * 2.3 - t * 6.7 + p.x * 0.4), cos(p.x * 2.1 + t * 5.9 - p.y * 0.3));
    return (a + b * 0.6) * 0.06 * min(drops, 1.6);
}

// The scatter of many small drops at once, too fine to draw: a new random
// tilt every frame and every few centimetres, which the temporal
// anti-aliasing averages into a blur of the reflection.
fn scatter(world_xz: vec2<f32>, frame: u32, drops: f32) -> vec2<f32> {
    if drops <= 0.0 {
        return vec2<f32>(0.0);
    }
    let cell = vec2<u32>(vec2<i32>(floor(world_xz * 30.0)) + vec2<i32>(65536));
    var h = cell.x * 1973u + cell.y * 9277u + frame * 26699u;
    h = (h ^ (h >> 15u)) * 2246822519u;
    h = (h ^ (h >> 13u)) * 3266489917u;
    h = h ^ (h >> 16u);
    let r = vec2<f32>(f32(h & 65535u), f32(h >> 16u)) / 65535.0 * 2.0 - 1.0;
    return r * 0.07 * min(drops, 1.6);
}
