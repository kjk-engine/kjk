// The sand's maps (`sand_maps.rs`), drawn once when an area with traced sand
// loads: what never changes on the ripples' field, seen from above. The
// field's X runs along the wind and its Y across it. The surface shader reads
// them through `sand_relief.wesl`.

import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;
import kjk::ground_compose::{SLOPE_RANGE, ground, sand_deposit, sand_form, sand_rise, sand_rise_exact, sand_ripples};
import kjk::sand_relief::{SUN_RANGE, SUN_TILT, sand_ripple};

// Each sun's way in world space. w is 1 where there is such a sun.
struct Suns {
    ways: array<vec4<f32>, 2>,
}
@group(0) @binding(0) var tops: texture_2d<f32>;
@group(0) @binding(1) var forms: texture_2d<f32>;
@group(0) @binding(2) var smooth_sampler: sampler;
@group(0) @binding(3) var<uniform> suns: Suns;
// The larger mip level that `smaller` halves.
@group(0) @binding(0) var larger: texture_2d<f32>;

fn side_m() -> f32 {
    return f32(textureDimensions(sand_ripples).x) / ground.sand_field.z;
}

// The metres along and across the wind at `at` (from 0 to 1 over a map).
fn place(at: vec2<f32>) -> vec2<f32> {
    return (at - 0.5) * side_m();
}

// The ripples' finished height, at the field's own samples.
@fragment
fn draw_tops(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let size = vec2<f32>(textureDimensions(sand_ripples));
    return vec4<f32>(sand_ripple((floor(in.position.xy) - 0.5 * size) / ground.sand_field.z), 0.0, 0.0, 0.0);
}

// The swells (`sand_form`), and the metres the drawn mesh is raised.
@fragment
fn draw_forms(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let p = place(in.uv);
    let wind = normalize(ground.hex_look.zw);
    let game = ground.sand_field.xy + wind * p.x + vec2<f32>(-wind.y, wind.x) * p.y;
    return vec4<f32>(sand_form(p), sand_rise(game));
}

// The raised swells over all the ground they reach.
@fragment
fn draw_rises(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    return vec4<f32>(sand_rise_exact(ground.sand_field.xy + (in.uv - 0.5) * 2.0 * ground.sand_rise[0].z), 0.0);
}

// The field's own height over `sand_layer.y` and its slope (`sand_deposit`),
// averaged over the texel.
@fragment
fn draw_slopes(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let texel = 0.5 / ground.sand_field.z;
    var sum = vec3<f32>(0.0);
    for (var i = 0; i < 4; i++) {
        sum += sand_deposit(place(in.uv) + texel * (vec2<f32>(vec2<i32>(i % 2, i / 2)) * 2.0 - 1.0));
    }
    sum *= 0.25;
    return vec4<f32>(sum.x / ground.sand_layer.y, sum.yz / SLOPE_RANGE * 0.5 + 0.5, 1.0);
}

// The sand's height with its swell, as `sand_height` has it close to the
// camera with no print in it.
fn still(p: vec2<f32>) -> f32 {
    let uv = p / side_m() + 0.5;
    let form = textureSampleLevel(forms, smooth_sampler, uv, 0.0);
    let top = textureSampleLevel(tops, smooth_sampler, uv + 0.5 / vec2<f32>(textureDimensions(tops)), 0.0).x;
    let edge = max(abs(p.x), abs(p.y));
    return (mix(0.0099 * ground.sand_shape.x, top, form.y) + ground.sand_shape.w * form.x)
        * (1.0 - smoothstep(ground.sand_reach.x, ground.sand_reach.y, edge));
}

fn field_way(way: vec2<f32>) -> vec2<f32> {
    let wind = normalize(ground.hex_look.zw);
    let game = vec2<f32>(way.x, -way.y);
    return vec2<f32>(dot(game, wind), dot(game, vec2<f32>(-wind.y, wind.x)));
}

// How deep a point lies in the ripples' shadow from each sun, for a floor
// tilted `SUN_TILT` away from the sun and as much toward it. The surface
// shader blends the two for its own tilt.
@fragment
fn draw_suns(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let p = place(in.uv);
    let start = still(p);
    var depth = vec4<f32>(-SUN_RANGE);
    for (var s = 0; s < 2; s++) {
        let sun = suns.ways[s];
        if sun.w < 0.5 {
            continue;
        }
        let way = field_way(sun.xz);
        for (var i = 1; i <= 14; i++) {
            let t = f32(i) * 0.009;
            let over = still(p + way * t) - start - t * (sun.y + vec2<f32>(-SUN_TILT, SUN_TILT));
            let deep = (over - 0.001) / (0.003 + 0.012 * t);
            if s == 0 {
                depth = vec4<f32>(max(depth.xy, deep), depth.zw);
            } else {
                depth = vec4<f32>(depth.xy, max(depth.zw, deep));
            }
        }
    }
    return depth / SUN_RANGE * 0.5 + 0.5;
}

// How much of the sky a point sees past the ripples, as `sand_sky` has it.
@fragment
fn draw_sky(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let p = place(in.uv);
    let h = still(p);
    let d = 0.008;
    let grade = vec2<f32>(still(p + vec2<f32>(d, 0.0)) - still(p - vec2<f32>(d, 0.0)),
        still(p + vec2<f32>(0.0, d)) - still(p - vec2<f32>(0.0, d))) / (2.0 * d);
    var open_sky = 0.0;
    var dir = field_way(vec2<f32>(0.9238795, 0.3826834));
    for (var k = 0; k < 8; k++) {
        var horizon = 0.0;
        var radius = 0.023;
        for (var j = 0; j < 4; j++) {
            let rise = (still(p + radius * dir) - h) / radius;
            let tilt = dot(grade, dir);
            horizon = max(horizon, (rise - tilt) / max(0.35, 1.0 + rise * tilt));
            radius *= 1.97;
        }
        open_sky += 1.0 / (1.0 + horizon * horizon);
        dir = vec2<f32>(dir.x - dir.y, dir.x + dir.y) * 0.70710678;
    }
    return vec4<f32>(open_sky * 0.125, 0.0, 0.0, 1.0);
}

// A map's next mip level.
@fragment
fn smaller(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let at = vec2<i32>(in.position.xy) * 2;
    let most = vec2<i32>(textureDimensions(larger)) - 1;
    return 0.25 * (textureLoad(larger, min(at, most), 0)
        + textureLoad(larger, min(at + vec2<i32>(1, 0), most), 0)
        + textureLoad(larger, min(at + vec2<i32>(0, 1), most), 0)
        + textureLoad(larger, min(at + vec2<i32>(1, 1), most), 0));
}
