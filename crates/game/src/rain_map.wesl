// The area's rain occlusion map (`rain.rs`): the highest solid surface above
// each cell, in metres, and where the cells lie. The surfaces
// (`odyssey.wesl`) and the splashes (`rain_splashes.wesl`) bind their own
// copies and ask `exposure`, so they agree with `RainMap::exposure`.

struct RainMapParams {
    bounds: vec4<f32>,
    info: vec4<f32>,
    extra: vec4<f32>,
    // The weather now (`weather_air.rs`), against what the surfaces were
    // made with: x how wet against then, y how full the puddles are against
    // then, z the rain amount now, w 1 while the weather sets these.
    weather: vec4<f32>,
    // x the fog's near and y its far distance against then, z the height
    // fog against then; w unused.
    fog: vec4<f32>,
    // rgb what the fog colour now adds to the one the surfaces were made
    // with; w unused.
    fog_shift: vec4<f32>,
}

// How wet a surface made with `made` is now.
fn wet_now(p: RainMapParams, made: f32) -> f32 {
    return select(made, made * p.weather.x, p.weather.w > 0.5);
}

// How full the puddles of a surface made with `made` are now.
fn puddles_now(p: RainMapParams, made: f32) -> f32 {
    return select(made, made * p.weather.y, p.weather.w > 0.5);
}

// The rain amount a surface made with `rain` sees now (`OdysseyParams::rain`:
// x the amount, y 1 when it has one).
fn drops_now(p: RainMapParams, rain: vec2<f32>) -> f32 {
    if rain.y < 0.5 {
        return 1.0;
    }
    return select(rain.x, p.weather.z, p.weather.w > 0.5);
}

// The fog range of a surface made with `range` now.
fn fog_range_now(p: RainMapParams, range: vec2<f32>) -> vec2<f32> {
    return select(range, range * p.fog.xy, p.weather.w > 0.5);
}

// The share of the sky's rain that reaches `world_pos`: 0 under a roof or a
// parked ship, 1 under open sky, and 1 everywhere in an area with no map.
fn exposure(heights: texture_2d<f32>, p: RainMapParams, world_pos: vec3<f32>) -> f32 {
    if p.info.z < 0.5 {
        return 1.0;
    }
    let size = vec2<i32>(p.info.xy);
    let cell = (world_pos.xz - p.bounds.xy) * p.bounds.z;
    let y = world_pos.y + p.extra.x;
    let r = p.extra.y * p.bounds.z;
    let margin = r + 1.5;
    if cell.x < -margin || cell.y < -margin || cell.x > p.info.x + margin || cell.y > p.info.y + margin {
        return 1.0;
    }
    // Nine bilinear comparisons over a square as wide as the soft edge.
    var open = 0.0;
    for (var dz = -1; dz <= 1; dz++) {
        for (var dx = -1; dx <= 1; dx++) {
            let g = cell + vec2<f32>(f32(dx), f32(dz)) * r - 0.5;
            let fg = floor(g);
            let i = vec2<i32>(fg);
            let f = g - fg;
            var o: vec4<f32>;
            if i.x >= 0 && i.y >= 0 && i.x + 1 < size.x && i.y + 1 < size.y {
                o.x = select(0.0, 1.0, textureLoad(heights, i, 0).r <= y);
                o.y = select(0.0, 1.0, textureLoad(heights, i + vec2<i32>(1, 0), 0).r <= y);
                o.z = select(0.0, 1.0, textureLoad(heights, i + vec2<i32>(0, 1), 0).r <= y);
                o.w = select(0.0, 1.0, textureLoad(heights, i + vec2<i32>(1, 1), 0).r <= y);
            } else {
                for (var k = 0; k < 4; k++) {
                    let c = i + vec2<i32>(k & 1, k >> 1);
                    var h = -1.0e6;
                    if all(c >= vec2<i32>(0)) && all(c < size) {
                        h = textureLoad(heights, c, 0).r;
                    }
                    o[k] = select(0.0, 1.0, h <= y);
                }
            }
            open += mix(mix(o.x, o.y, f.x), mix(o.z, o.w, f.x), f.y);
        }
    }
    let e = open / 9.0;
    return e * e * (3.0 - 2.0 * e);
}

// `exposure`, reading each bilinear tap's four texels with one gather.
// The surfaces call it for every wet pixel (`odyssey.wesl`). `samp` must
// not filter (`RAIN_MAP` is nearest).
fn exposure_gathered(heights: texture_2d<f32>, samp: sampler, p: RainMapParams, world_pos: vec3<f32>) -> f32 {
    if p.info.z < 0.5 {
        return 1.0;
    }
    let size = vec2<i32>(p.info.xy);
    let cell = (world_pos.xz - p.bounds.xy) * p.bounds.z;
    let y = world_pos.y + p.extra.x;
    let r = p.extra.y * p.bounds.z;
    let margin = r + 1.5;
    if cell.x < -margin || cell.y < -margin || cell.x > p.info.x + margin || cell.y > p.info.y + margin {
        return 1.0;
    }
    let texel = 1.0 / p.info.xy;
    var open = 0.0;
    for (var dz = -1; dz <= 1; dz++) {
        for (var dx = -1; dx <= 1; dx++) {
            let g = cell + vec2<f32>(f32(dx), f32(dz)) * r - 0.5;
            let fg = floor(g);
            let i = vec2<i32>(fg);
            let f = g - fg;
            var o: vec4<f32>;
            if i.x >= 0 && i.y >= 0 && i.x + 1 < size.x && i.y + 1 < size.y {
                // The gather's corner between texels i and i + 1: w is i,
                // z is i + (1, 0), x is i + (0, 1), y is i + (1, 1).
                let h = textureGather(0, heights, samp, (fg + vec2<f32>(1.0)) * texel);
                let lit = select(vec4<f32>(0.0), vec4<f32>(1.0), h <= vec4<f32>(y));
                o = vec4<f32>(lit.w, lit.z, lit.x, lit.y);
            } else {
                for (var k = 0; k < 4; k++) {
                    let c = i + vec2<i32>(k & 1, k >> 1);
                    var h = -1.0e6;
                    if all(c >= vec2<i32>(0)) && all(c < size) {
                        h = textureLoad(heights, c, 0).r;
                    }
                    o[k] = select(0.0, 1.0, h <= y);
                }
            }
            open += mix(mix(o.x, o.y, f.x), mix(o.z, o.w, f.x), f.y);
        }
    }
    let e = open / 9.0;
    return e * e * (3.0 - 2.0 * e);
}
