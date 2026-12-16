// The sky's light in the far haze (`sky_haze.rs`).
//
// SKY_GATHER    (`gather`):    averages the far part of the frame (the skybox,
//                              its painted neon and windows) into a small image.
// SKY_BLUR      (`blur_*`):    blurs the small image wide, one way per pass.
// SKY_SETTLE    (`settle`):    blends the blurred image with the previous
//                              frame's, turned with the camera, so passing
//                              speeders do not make it flicker.
// SKY_COMPOSITE (`composite`): lays the blurred light over each pixel as haze,
//                              more of it the farther the pixel is (fallback
//                              when `fog_grid` does not merge the composite).

import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;

struct SkyHaze {
    // clip_from_view[3][2], [2][2] and [3][3], to turn depth into distance;
    // w: the brightest a far pixel counts as, in the frame's values.
    depth_proj: vec4<f32>,
    // The viewport in pixels: x0, y0, x1, y1.
    bounds: vec4<u32>,
    // The small image's size in texels, how many pixels a texel covers each
    // way, and how much of the previous frame's image is kept, in thousandths.
    small: vec4<u32>,
    // Where the light starts to feed the haze, the metres over which it fades in,
    // the distance given to empty sky, the blur's sigma in texels.
    source: vec4<f32>,
    // Where the haze starts, its density per metre, the most of a pixel it
    // covers, how much it dims what lies behind it.
    haze: vec4<f32>,
    // rgb: the colour the air gives the light times its gain, w: the
    // share of far pixels under which the unseen rest count as dark.
    tint: vec4<f32>,
    // Turns a way seen from the camera now into the same way seen from the
    // camera of the previous frame (rotation only: the light is far).
    to_previous: mat4x4<f32>,
    // The projection's x scale, y scale, x offset and y offset, now and in
    // the previous frame.
    proj: vec4<f32>,
    prev_proj: vec4<f32>,
}

@group(0) @binding(0) var<uniform> sky: SkyHaze;

@if(SKY_GATHER) {
@group(0) @binding(1) var scene_tex: texture_2d<f32>;
@group(0) @binding(2) var depth_tex: texture_depth_2d;
@group(0) @binding(3) var out_tex: texture_storage_2d<rgba16float, write>;
}
@if(SKY_BLUR) {
@group(0) @binding(1) var in_tex: texture_2d<f32>;
@group(0) @binding(2) var out_tex: texture_storage_2d<rgba16float, write>;
}
@if(SKY_SETTLE) {
@group(0) @binding(1) var new_tex: texture_2d<f32>;
@group(0) @binding(2) var old_tex: texture_2d<f32>;
@group(0) @binding(3) var old_sampler: sampler;
@group(0) @binding(4) var out_tex: texture_storage_2d<rgba16float, write>;
}
@if(SKY_COMPOSITE) {
@group(0) @binding(1) var blurred_tex: texture_2d<f32>;
@group(0) @binding(2) var blurred_sampler: sampler;
@group(0) @binding(3) var depth_tex: texture_depth_2d;
}

fn view_distance(depth: f32) -> f32 {
    if depth <= 1e-7 {
        return sky.source.z;
    }
    if sky.depth_proj.z < 0.5 {
        return sky.depth_proj.x / depth;
    }
    return (sky.depth_proj.x - depth) / sky.depth_proj.y;
}

@if(SKY_GATHER) {
@compute @workgroup_size(8, 8, 1)
fn gather(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= sky.small.x || gid.y >= sky.small.y {
        return;
    }
    let step = sky.small.z;
    let origin = sky.bounds.xy + gid.xy * step;
    let max_p = sky.bounds.zw - vec2<u32>(1u);
    let src_start = sky.source.x;
    let src_end = src_start + sky.source.y;
    let has_cut = sky.depth_proj.z < 0.5 && src_start > 1e-4;
    let depth_cut = sky.depth_proj.x / max(src_start, 1e-4);
    let ceil_v = vec3<f32>(sky.depth_proj.w);
    var sum = vec3<f32>(0.0);
    var weight = 0.0;
    // Every other pixel each way is enough for a light that is blurred wide.
    let stride = max(step / 4u, 1u);
    var count = 0.0;
    for (var y = 0u; y < step; y += stride) {
        for (var x = 0u; x < step; x += stride) {
            count += 1.0;
            let p = min(origin + vec2<u32>(x, y), max_p);
            let depth = textureLoad(depth_tex, vec2<i32>(p), 0);
            if has_cut && depth > 1e-7 && depth >= depth_cut {
                continue;
            }
            let d = view_distance(depth);
            if d <= src_start {
                continue;
            }
            let w = smoothstep(src_start, src_end, d);
            // The far light is a power mean: each pixel is raised to 2.2
            // here, and the blurred mean to 1 / 2.2 in `composite`, so lit
            // windows weigh more than the dark walls round them. The
            // frame's values are linear on the cameras that draw the haze.
            // A pixel brighter than `ceiling` counts as `ceiling`, so a few hot
            // pixels (a speeder's streak, a sign's core) do not outweigh
            // the many lit windows round them.
            let c = textureLoad(scene_tex, vec2<i32>(p), 0).rgb;
            let lin = pow(clamp(c, vec3<f32>(0.0), ceil_v), vec3<f32>(2.2));
            sum += lin * w;
            weight += w;
        }
    }
    textureStore(out_tex, gid.xy, vec4<f32>(sum, weight) / max(count, 1.0));
}
}

@if(SKY_BLUR) {
const LINE_MAX_R: i32 = 48;
var<workgroup> line: array<vec4<f32>, 160>;

fn blur_1d(gid: vec3<u32>, lid: u32, wid_axis: u32, across: bool) {
    let sigma = max(sky.source.w, 0.5);
    let radius = min(i32(ceil(sigma * 2.5)), 64);
    let hi = vec2<i32>(sky.small.xy) - vec2<i32>(1);
    let inv_s2 = 1.0 / (sigma * sigma);
    let e_half = exp(-0.5 * inv_s2);
    let e_step = e_half * e_half;

    if radius <= LINE_MAX_R {
        let span = 64 + 2 * radius;
        let base = i32(wid_axis * 64u) - radius;
        if across {
            let row_y = clamp(i32(gid.y), 0, hi.y);
            for (var k = i32(lid); k < span; k += 64) {
                let sx = clamp(base + k, 0, hi.x);
                line[k] = textureLoad(in_tex, vec2<i32>(sx, row_y), 0);
            }
        } else {
            let col_x = clamp(i32(gid.x), 0, hi.x);
            for (var k = i32(lid); k < span; k += 64) {
                let sy = clamp(base + k, 0, hi.y);
                line[k] = textureLoad(in_tex, vec2<i32>(col_x, sy), 0);
            }
        }
        workgroupBarrier();
        if gid.x >= sky.small.x || gid.y >= sky.small.y {
            return;
        }
        let center = i32(lid) + radius;
        var sum = line[center];
        var total = 1.0;
        var ratio = e_half;
        var w = 1.0;
        for (var i = 1; i <= radius; i++) {
            w *= ratio;
            ratio *= e_step;
            sum += (line[center - i] + line[center + i]) * w;
            total += 2.0 * w;
        }
        textureStore(out_tex, gid.xy, sum / total);
        return;
    }

    if gid.x >= sky.small.x || gid.y >= sky.small.y {
        return;
    }
    let way = select(vec2<i32>(0, 1), vec2<i32>(1, 0), across);
    let p0 = vec2<i32>(gid.xy);
    var sum = textureLoad(in_tex, p0, 0);
    var total = 1.0;
    var ratio = e_half;
    var w = 1.0;
    for (var i = 1; i <= radius; i++) {
        w *= ratio;
        ratio *= e_step;
        let a = textureLoad(in_tex, clamp(p0 - way * i, vec2<i32>(0), hi), 0);
        let b = textureLoad(in_tex, clamp(p0 + way * i, vec2<i32>(0), hi), 0);
        sum += (a + b) * w;
        total += 2.0 * w;
    }
    textureStore(out_tex, gid.xy, sum / total);
}

@compute @workgroup_size(64, 1, 1)
fn blur_across(
    @builtin(global_invocation_id) gid: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>,
    @builtin(workgroup_id) wid: vec3<u32>,
) {
    blur_1d(gid, lid.x, wid.x, true);
}

@compute @workgroup_size(1, 64, 1)
fn blur_down(
    @builtin(global_invocation_id) gid: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>,
    @builtin(workgroup_id) wid: vec3<u32>,
) {
    blur_1d(gid, lid.y, wid.y, false);
}
}

@if(SKY_SETTLE) {
@compute @workgroup_size(8, 8, 1)
fn settle(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= sky.small.x || gid.y >= sky.small.y {
        return;
    }
    let fresh = textureLoad(new_tex, gid.xy, 0);
    var keep = f32(sky.small.w) / 1000.0;
    // The previous frame's light is looked up where the same part of the
    // sky was then, so it does not trail behind a turning camera.
    let view = vec2<f32>(sky.bounds.zw - sky.bounds.xy);
    let uv = (vec2<f32>(gid.xy) + vec2<f32>(0.5)) * f32(sky.small.z) / view;
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let way = vec3<f32>((ndc.x + sky.proj.z) / sky.proj.x, (ndc.y + sky.proj.w) / sky.proj.y, -1.0);
    let then = (sky.to_previous * vec4<f32>(way, 0.0)).xyz;
    var old = vec4<f32>(0.0);
    if then.z < -1e-3 {
        let back = -then.z;
        let px = (sky.prev_proj.x * then.x + sky.prev_proj.z * then.z) / back;
        let py = (sky.prev_proj.y * then.y + sky.prev_proj.w * then.z) / back;
        let prev_uv = vec2<f32>(px * 0.5 + 0.5, 0.5 - py * 0.5);
        let t = prev_uv * view / f32(sky.small.z) - vec2<f32>(0.5);
        let hi = vec2<f32>(sky.small.xy) - vec2<f32>(1.0);
        if all(t >= vec2<f32>(-0.5)) && all(t <= hi + vec2<f32>(0.5)) {
            let c = clamp(t, vec2<f32>(0.0), hi);
            let old_uv = (c + vec2<f32>(0.5)) / vec2<f32>(sky.small.xy);
            old = textureSampleLevel(old_tex, old_sampler, old_uv, 0.0);
            // The blur's last few texels by the frame's edge lean on the
            // edge's own pixels. Carried inward by a turn they would leave a
            // streak, so near the edge a moving camera keeps less of them.
            let margin = max(sky.source.w * 2.5, 1.0);
            let edge = min(min(c.x, hi.x - c.x), min(c.y, hi.y - c.y));
            let moved = length(t - vec2<f32>(gid.xy));
            keep *= mix(1.0, saturate(edge / margin), saturate(moved * 4.0));
        } else {
            keep = 0.0;
        }
    } else {
        keep = 0.0;
    }
    textureStore(out_tex, gid.xy, mix(fresh, old, keep));
}
}

@if(SKY_COMPOSITE) {
@fragment
fn composite(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let pixel = vec2<u32>(in.position.xy);
    if any(pixel < sky.bounds.xy) || any(pixel >= sky.bounds.zw) {
        discard;
    }
    let depth = textureLoad(depth_tex, vec2<i32>(pixel), 0i);
    if sky.depth_proj.z < 0.5 && sky.haze.x > 1e-4 && depth > 1e-7 && sky.depth_proj.x <= sky.haze.x * depth {
        discard;
    }
    let d = view_distance(depth);
    if d <= sky.haze.x {
        discard;
    }
    let cover = sky.haze.z * (1.0 - exp(-sky.haze.y * (d - sky.haze.x)));
    if cover <= 1e-4 {
        discard;
    }
    // The small image covers whole texels; its last texel may reach past the viewport.
    let covered = vec2<f32>(sky.small.xy * sky.small.z);
    let uv = (in.position.xy - vec2<f32>(sky.bounds.xy)) / covered;
    let b = textureSampleLevel(blurred_tex, blurred_sampler, uv, 0.0);
    // The light is the far pixels' average, but where few far pixels were
    // seen the rest count as dark, so one sign seen through a gap does not
    // colour the whole haze round it.
    // The tint (the air's colour times `gain`) is taken inside the power
    // mean, so it acts raised to 1 / 2.2.
    let light = b.rgb / max(b.a, sky.tint.w) * sky.tint.rgb;
    let haze = pow(max(light, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.2));
    let share = cover;
    return vec4<f32>(haze * share, 1.0 - share * sky.haze.w);
}
}
