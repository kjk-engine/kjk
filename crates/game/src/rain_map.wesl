// The area's rain occlusion map (`rain.rs`): the highest solid surface above
// each cell, in metres, and where the cells lie. The surfaces
// (`odyssey.wesl`) and the splashes (`rain_splashes.wesl`) bind their own
// copies and ask `exposure`, so they agree with `RainMap::exposure`.

struct RainMapParams {
    bounds: vec4<f32>,
    info: vec4<f32>,
    extra: vec4<f32>,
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
    // Nine bilinear comparisons over a square as wide as the soft edge.
    var open = 0.0;
    for (var dz = -1; dz <= 1; dz++) {
        for (var dx = -1; dx <= 1; dx++) {
            let g = cell + vec2<f32>(f32(dx), f32(dz)) * r - 0.5;
            let i = vec2<i32>(floor(g));
            let f = g - floor(g);
            var o: vec4<f32>;
            for (var k = 0; k < 4; k++) {
                let c = i + vec2<i32>(k & 1, k >> 1);
                var h = -1.0e6;
                if all(c >= vec2<i32>(0)) && all(c < size) {
                    h = textureLoad(heights, c, 0).r;
                }
                o[k] = select(0.0, 1.0, h <= y);
            }
            open += mix(mix(o.x, o.y, f.x), mix(o.z, o.w, f.x), f.y);
        }
    }
    let e = open / 9.0;
    return e * e * (3.0 - 2.0 * e);
}
