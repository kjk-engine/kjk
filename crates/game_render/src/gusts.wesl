// The gusts of an area's wind (`kjk_game::area_wind`). A gust is a wave that
// crosses the area with the wind. Every shader that asks here gets the same
// gust at the same place and time.

// How fast a gust crosses the area, in metres a second.
const GUST_SPEED: f32 = 6.5;

fn hash(n: i32) -> f32 {
    var x = bitcast<u32>(n) * 747796405u + 2891336453u;
    x = ((x >> ((x >> 28u) + 4u)) ^ x) * 277803737u;
    x = (x >> 22u) ^ x;
    return f32(x >> 8u) / 16777216.0;
}

// Smooth noise from 0 to 1, and its slope.
fn noise(x: f32) -> vec2<f32> {
    let cell = floor(x);
    let u = x - cell;
    let a = hash(i32(cell));
    let b = hash(i32(cell) + 1);
    return vec2<f32>(mix(a, b, u * u * (3.0 - 2.0 * u)), (b - a) * 6.0 * u * (1.0 - u));
}

// How strong the gust is, from 0 to 1, at `along` metres down the wind and
// `over` metres to the side of it. A gust is `long_m` metres long.
fn gust_at(along: f32, over: f32, seconds: f32, long_m: f32) -> f32 {
    let wave = noise((along - seconds * GUST_SPEED) / long_m + 0.35 * sin(over * 0.13)).x;
    return smoothstep(0.35, 0.80, wave);
}

// The strong gust that crosses an area's sand now and then
// (`kjk_game::sand_gust`, which has the same formulas). No two are the same
// in moment, place, width or strength.
struct StrongGust {
    // xy the ripples' centre and zw the way it blows, in game space.
    place: vec4<f32>,
    // x the area's own seconds, y those until the first gust, z those from
    // one to the next, w how long it blows at one place.
    time: vec4<f32>,
}

fn strong_when(g: StrongGust, n: f32) -> f32 {
    return g.time.y + n * g.time.z + select(0.0, 0.22 * g.time.z * hash(i32(n) * 7 + 3), n > 0.5);
}

// x the number of the last gust that reached a place `along` metres down the
// wind from the centre, y the seconds since it did.
fn strong_since(g: StrongGust, along: f32) -> vec2<f32> {
    let run = g.time.x - along / GUST_SPEED;
    var n = floor((run - g.time.y) / g.time.z);
    if run < strong_when(g, n) {
        n -= 1.0;
    }
    return vec2<f32>(n, run - strong_when(g, n));
}

// How hard it blows `since` seconds after its front. The front hits hardest.
fn strong_profile(since: f32, lasts: f32) -> f32 {
    return smoothstep(0.0, 0.9, since) * (1.0 - smoothstep(lasts - 3.5, lasts, since));
}

// How hard the strong gust blows at `at` (game space) `ago` seconds ago, from
// 0 to 1.
fn strong_gust(g: StrongGust, at: vec2<f32>, ago: f32) -> f32 {
    let rel = at - g.place.xy;
    let over = dot(rel, vec2<f32>(-g.place.w, g.place.z));
    var then = g;
    then.time.x -= ago;
    let last = strong_since(then, dot(rel, g.place.zw));
    let n = last.x;
    if n < 0.0 {
        return 0.0;
    }
    let k = i32(n) * 7;
    // Its front is no straight line, and it comes in waves.
    let since = last.y - 1.3 * noise(over * 0.13 + n * 5.3).x;
    if since <= 0.0 || since >= g.time.w {
        return 0.0;
    }
    let first = n < 0.5;
    let force = select(0.62 + 0.38 * hash(k + 4), 1.0, first);
    let middle = select((hash(k + 5) - 0.5) * 110.0, 0.0, first);
    let half = select(60.0 + 70.0 * hash(k + 6), 125.0, first);
    let aside = 1.0 - smoothstep(0.7 * half, half, abs(over - middle) + 9.0 * noise(over * 0.21 + n * 3.1).x);
    let waves = 0.82 + 0.18 * smoothstep(0.25, 0.7, noise(since * 0.8 + 0.6 * sin(over * 0.17) + n * 11.0).x);
    return force * aside * strong_profile(since, g.time.w) * mix(waves, 1.0, exp(-since * 0.6));
}

// A strong gust arrives in surges. This is how much of one passes `at`, from 0
// (nearly clear air between two) to 1. Each has a frayed front and a long tail.
const SURGE_S: f32 = 3.4;

fn strong_surge(g: StrongGust, at: vec2<f32>) -> f32 {
    let rel = at - g.place.xy;
    let over = dot(rel, vec2<f32>(-g.place.w, g.place.z));
    let last = strong_since(g, dot(rel, g.place.zw));
    let n = last.x;
    let since = last.y - 1.3 * noise(over * 0.13 + n * 5.3).x;
    if n < 0.0 || since <= 0.0 {
        return 0.0;
    }
    var most = 0.0;
    let k = floor(since / SURGE_S);
    for (var i = 0; i < 2; i++) {
        let one = k - f32(i);
        if one < 0.0 {
            continue;
        }
        let own = one * 13.7 + n * 41.0;
        let late = 0.9 * noise(over * 0.17 + own).x + 0.30 * noise(over * 0.75 + own).x + 0.12 * noise(over * 2.6 + own).x;
        let t = since - one * SURGE_S - late;
        if t > 0.0 {
            // The first one is no thicker than the others, and dies more slowly.
            let begins = one < 0.5;
            let force = select(1.0, 0.80, begins) * (0.72 + 0.28 * noise(over * 0.06 + own + 5.0).x);
            most = max(most, force * smoothstep(0.0, 0.45, t) * exp(-max(t - 0.75, 0.0) / select(0.62, 0.85, begins)));
        }
    }
    return most;
}

// How far the last gust has done its work on the ground at `along` metres down
// the wind from the centre and `over` metres to the side of it, from 0 to 1. It
// works only while a surge is over the place, and rests in the clear air
// between two.
fn strong_worked(g: StrongGust, along: f32, over: f32) -> f32 {
    let last = strong_since(g, along);
    let n = last.x;
    if n < 0.0 {
        return 1.0;
    }
    let since = last.y - 1.3 * noise(over * 0.13 + n * 5.3).x;
    let surges = max(floor((g.time.w - 1.0) / SURGE_S), 1.0);
    var worked = 0.0;
    for (var one = 0.0; one < surges; one += 1.0) {
        let own = one * 13.7 + n * 41.0;
        let late = 0.9 * noise(over * 0.17 + own).x + 0.30 * noise(over * 0.75 + own).x + 0.12 * noise(over * 2.6 + own).x;
        worked += smoothstep(0.15, 1.35, since - one * SURGE_S - late);
    }
    return worked / surges;
}
