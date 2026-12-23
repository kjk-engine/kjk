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
