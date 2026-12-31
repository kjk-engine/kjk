// The soft reflections of satin surfaces (`ssr_soft.rs`), in a view that
// blends its frames.
//
// `ssr.wesl` sends one ray for each pixel in a new direction every frame. A
// lamp in a satin floor is then met by a few rays only, and the view's own
// blending throws the lamp away wherever the newest rays missed it. So the
// reflections are averaged here first, apart from the frame: `accumulate`
// blends them over the frames, and `resolve` blurs them over the neighbours
// that share their cone and lays them over the frame.

import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;
import bevy_render::view::View;

// The start of `ssr.wesl`'s `SsrParams`, in the same buffer.
struct SsrParams {
    bounds: vec4<u32>,
    frame_debug: vec4<u32>,
    wave_time: vec4<f32>,
    surroundings: vec4<f32>,
    surroundings_sphere: vec4<f32>,
    area: vec4<f32>,
}

// How wide `ssr.wesl` tilts the normal, over the roughness squared.
const TILT: f32 = 1.6;

fn luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.299, 0.587, 0.114));
}

fn sanitize(c: vec4<f32>) -> vec4<f32> {
    let valid = (c >= vec4<f32>(0.0)) & (c < vec4<f32>(1e20));
    return select(vec4<f32>(0.0), min(c, vec4<f32>(60000.0)), valid);
}

fn oct_encode(n: vec3<f32>) -> vec2<f32> {
    let p = n.xz / max(abs(n.x) + abs(n.y) + abs(n.z), 1e-6);
    let folded = (vec2<f32>(1.0) - abs(p.yx)) * select(vec2<f32>(-1.0), vec2<f32>(1.0), p >= vec2<f32>(0.0));
    return select(p, folded, n.y < 0.0);
}

fn oct_decode(e: vec2<f32>) -> vec3<f32> {
    var n = vec3<f32>(e.x, 1.0 - abs(e.x) - abs(e.y), e.y);
    let fold = max(-n.y, 0.0);
    n.x = n.x + select(fold, -fold, n.x >= 0.0);
    n.z = n.z + select(fold, -fold, n.z >= 0.0);
    return normalize(n);
}

// A satin pixel's surface, as the history keeps it.
struct Surface {
    // Over 15, and 0 for a pixel that is not satin.
    bin: f32,
    // The distance along the view's axis.
    distance: f32,
    normal: vec3<f32>,
    // How many frames are blended.
    frames: f32,
    // The brightness averaged over the newest `QUICK` frames only.
    quick: f32,
}

fn pack_surface(s: Surface) -> vec2<u32> {
    return vec2<u32>(
        pack2x16float(vec2<f32>(s.distance, s.quick)),
        pack4x8unorm(vec4<f32>(oct_encode(s.normal) * 0.5 + 0.5, s.frames / 255.0, s.bin)),
    );
}

fn unpack_surface(packed: vec2<u32>) -> Surface {
    let near = unpack2x16float(packed.x);
    let rest = unpack4x8unorm(packed.y);
    return Surface(rest.w, near.x, oct_decode(rest.xy * 2.0 - 1.0), rest.z * 255.0, near.y);
}

// The view-space point at distance 1 along the view's axis that a
// perspective `projection` puts at `uv`.
fn view_ray(projection: mat4x4<f32>, uv: vec2<f32>) -> vec3<f32> {
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    return vec3<f32>(
        (ndc.x + projection[2][0]) / projection[0][0],
        (ndc.y + projection[2][1]) / projection[1][1],
        -1.0,
    );
}

fn uv_of(clip: vec4<f32>) -> vec2<f32> {
    let ndc = clip.xy / max(clip.w, 1e-4);
    return vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
}

// How alike two normals are, against the width of a satin cone of `tilt`.
fn normal_weight(a: vec3<f32>, b: vec3<f32>, tilt: f32) -> f32 {
    return exp(-(1.0 - min(dot(a, b), 1.0)) / (0.5 * tilt * tilt + 0.002));
}

@if(SSR_SOFT_ACCUMULATE) {
struct PreviousViewUniforms {
    view_from_world: mat4x4<f32>,
    clip_from_world: mat4x4<f32>,
    unjittered_clip_from_world: mat4x4<f32>,
    clip_from_view: mat4x4<f32>,
    world_from_clip: mat4x4<f32>,
    view_from_clip: mat4x4<f32>,
}

@group(0) @binding(0) var traced_tex: texture_2d<f32>;
@group(0) @binding(1) var facts_tex: texture_2d<f32>;
@group(0) @binding(2) var old_light_tex: texture_2d<f32>;
@group(0) @binding(3) var old_surface_tex: texture_2d<u32>;
@group(0) @binding(4) var depth_tex: texture_depth_2d;
@group(0) @binding(5) var normal_tex: texture_2d<f32>;
@group(0) @binding(6) var detail_normal_tex: texture_2d<f32>;
@group(0) @binding(7) var motion_tex: texture_2d<f32>;
@group(0) @binding(8) var<uniform> view: View;
@group(0) @binding(9) var<uniform> previous: PreviousViewUniforms;
@group(0) @binding(10) var<uniform> ssr: SsrParams;

// How many frames the average holds at most, and how many the quick one
// does, which tells when the light in a reflection has changed.
const FRAMES: f32 = 32.0;
const QUICK: f32 = 4.0;
// How far apart the two averages may lie, in standard errors of the quick
// one.
const NOISE_WIDTH: f32 = 1.5;

struct Accumulated {
    @location(0) light: vec4<f32>,
    @location(1) surface: vec2<u32>,
}

struct Old {
    light: vec4<f32>,
    frames: f32,
    quick: f32,
    share: f32,
}

// The history at `uv` of the frame before, from the pixels there that lie
// on the plane through `point` with `normal`, both in that frame's view.
// `moved` is a surface that moves itself, which is only compared by its
// distance.
fn recall(uv: vec2<f32>, size: vec2<f32>, now: Surface, point: vec3<f32>, normal: vec3<f32>, tilt: f32, moved: bool) -> Old {
    var old = Old(vec4<f32>(0.0), 0.0, 0.0, 0.0);
    if any(uv < vec2<f32>(0.0)) || any(uv >= vec2<f32>(1.0)) {
        return old;
    }
    let at = uv * size - 0.5;
    let base = vec2<i32>(floor(at));
    let part = at - floor(at);
    for (var i = 0; i < 4; i++) {
        let corner = vec2<i32>(i & 1, i >> 1u);
        let tap = base + corner;
        if any(tap < vec2<i32>(0)) || any(tap >= vec2<i32>(size)) {
            continue;
        }
        let s = unpack_surface(textureLoad(old_surface_tex, tap, 0i).rg);
        if s.bin <= 0.0 || abs(s.bin - now.bin) > 0.17 {
            continue;
        }
        let there = view_ray(previous.clip_from_view, (vec2<f32>(tap) + 0.5) / size) * s.distance;
        let off = select(abs(dot(there - point, normal)), abs(s.distance + point.z) * 0.2, moved);
        if off > 0.015 + 0.004 * now.distance {
            continue;
        }
        let near = select(1.0 - part, part, corner == vec2<i32>(1));
        let w = near.x * near.y * normal_weight(s.normal, now.normal, max(tilt, 0.1));
        old.light += sanitize(textureLoad(old_light_tex, tap, 0i)) * w;
        old.frames += s.frames * w;
        old.quick += s.quick * w;
        old.share += w;
    }
    if old.share > 1e-4 {
        old.light /= old.share;
        old.frames /= old.share;
        old.quick /= old.share;
    }
    return old;
}

@fragment
fn accumulate(in: FullscreenVertexOutput) -> Accumulated {
    let px = vec2<i32>(in.position.xy);
    let facts = textureLoad(facts_tex, px, 0i);
    if facts.z <= 0.0 {
        return Accumulated(vec4<f32>(0.0), vec2<u32>(0u));
    }
    let size = max(vec2<f32>(ssr.bounds.zw - ssr.bounds.xy), vec2<f32>(1.0));
    let last = vec2<i32>(size) - 1;
    let whole = px + vec2<i32>(ssr.bounds.xy);
    let uv = in.position.xy / size;
    let depth = textureLoad(depth_tex, whole, 0i);
    let world_h = view.world_from_clip * vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, depth, 1.0);
    let world = world_h.xyz / world_h.w;
    let detail = textureLoad(detail_normal_tex, whole, 0i).rg;
    var normal = vec3<f32>(0.0, 1.0, 0.0);
    if all(abs(detail) <= vec2<f32>(1.0)) {
        normal = oct_decode(detail);
    } else {
        let raw = textureLoad(normal_tex, whole, 0i).rgb * 2.0 - 1.0;
        if dot(raw, raw) > 1e-6 {
            normal = normalize(raw);
        }
    }
    let rough = facts.z * 0.52;
    let tilt = rough * rough * TILT;
    let light = sanitize(textureLoad(traced_tex, px, 0i));
    let bright = luma(light.rgb);
    var now = Surface(facts.z, view.clip_from_view[3][2] / max(depth, 1e-9), normal, 1.0, bright);

    // How far the mirrored thing is, from the rays near by. The bright ones
    // count most, since their motion is the one that shows.
    var reach = 0.0;
    var reach_w = 0.0;
    for (var i = 0; i < 9; i++) {
        let tap = clamp(px + vec2<i32>(i % 3 - 1, i / 3 - 1), vec2<i32>(0), last);
        let there = textureLoad(facts_tex, tap, 0i);
        if there.z > 0.0 && there.x > 0.0 {
            let w = 0.05 + luma(sanitize(textureLoad(traced_tex, tap, 0i)).rgb);
            reach += w * 4.0 * there.x / max(1.0 - there.x, 1e-3);
            reach_w += w;
        }
    }
    reach /= max(reach_w, 1e-4);

    // A mirrored thing moves over the screen as if it stood behind the
    // surface, as far as the ray went. What the motion vector says beyond
    // the camera's own motion is the surface's, and is added.
    let toward = normalize(world - view.world_position);
    let mirrored = world + toward * reach * (1.0 - rough);
    let still_uv = uv_of(previous.unjittered_clip_from_world * vec4<f32>(world, 1.0));
    let here_uv = uv_of(view.unjittered_clip_from_world * vec4<f32>(world, 1.0));
    let own = here_uv - textureLoad(motion_tex, whole, 0i).xy - still_uv;
    let moved = length(own * size) > 0.5;
    let shift = select(vec2<f32>(0.0), own, moved);
    let point = (previous.view_from_world * vec4<f32>(world, 1.0)).xyz;
    let turned = (previous.view_from_world * vec4<f32>(normal, 0.0)).xyz;

    let perspective = view.clip_from_view[3][3] < 0.5;
    var from_uv = uv_of(previous.clip_from_world * vec4<f32>(mirrored, 1.0)) + shift;
    var old = Old(vec4<f32>(0.0), 0.0, 0.0, 0.0);
    if ssr.area.z > 0.5 && perspective {
        old = recall(from_uv, size, now, point, turned, tilt, moved);
        if old.share < 0.1 {
            from_uv = uv_of(previous.clip_from_world * vec4<f32>(world, 1.0)) + shift;
            old = recall(from_uv, size, now, point, turned, tilt, moved);
        }
    }
    if old.share < 0.05 {
        return Accumulated(light, pack_surface(now));
    }

    // The long and the quick averages of the same pixels round this one. Each
    // pixel's own rays are too few to tell a change from noise.
    var long = 0.0;
    var sum = 0.0;
    var squares = 0.0;
    var count = 0.0;
    let middle = vec2<i32>(floor(from_uv * size));
    for (var i = 0; i < 16; i++) {
        let tap = middle + (vec2<i32>(i % 4, i / 4) * 2 - 3);
        if any(tap < vec2<i32>(0)) || any(tap > last) {
            continue;
        }
        let s = unpack_surface(textureLoad(old_surface_tex, tap, 0i).rg);
        if s.bin > 0.0 && abs(s.distance - now.distance) < 0.1 * now.distance && dot(s.normal, normal) > 0.9 {
            long += luma(sanitize(textureLoad(old_light_tex, tap, 0i)).rgb);
            sum += s.quick;
            squares += s.quick * s.quick;
            count += 1.0;
        }
    }
    var frames = min(old.frames + 1.0, FRAMES);
    var kept = old.light;
    if count > 3.0 {
        let was = long / count;
        let mean = sum / count;
        let noise = sqrt(max(squares / count - mean * mean, 0.0) / count);
        // 0 while the two agree within the noise, 1 once they are clearly
        // apart: the light has changed, and the old light goes.
        let apart = max(abs(was - mean) - NOISE_WIDTH * noise - 0.005, 0.0);
        let changed = clamp(3.0 * apart / (max(was, mean) + 0.01), 0.0, 1.0);
        var follow = mix(1.0, clamp(mean / max(was, 1e-3), 0.0, 4.0), changed);
        // Old light may be raised to the quick average round it and no
        // further. Two pixels that read each other would otherwise raise
        // each other's light from frame to frame without an end.
        follow = min(follow, max(mean / max(luma(kept.rgb), 1e-3), 1.0));
        kept = vec4<f32>(kept.rgb * follow, kept.a * min(follow, 1.0));
        frames = mix(frames, min(frames, QUICK), changed);
    }
    now.frames = max(frames, 1.0);
    now.quick = mix(old.quick, bright, 1.0 / min(old.frames + 1.0, QUICK));
    return Accumulated(mix(kept, light, 1.0 / now.frames), pack_surface(now));
}
}

@if(SSR_SOFT_RESOLVE) {
@group(0) @binding(0) var scene_tex: texture_2d<f32>;
@group(0) @binding(1) var traced_tex: texture_2d<f32>;
@group(0) @binding(2) var facts_tex: texture_2d<f32>;
@group(0) @binding(3) var light_tex: texture_2d<f32>;
@group(0) @binding(4) var surface_tex: texture_2d<u32>;
@group(0) @binding(5) var<uniform> view: View;
@group(0) @binding(6) var<uniform> ssr: SsrParams;

const TAPS: u32 = 12u;

// Where on the screen, in pixels from `from_uv`, a tilt of the normal by
// `lean` sends what the surface mirrors.
fn lean_on_screen(world: vec3<f32>, toward: vec3<f32>, normal: vec3<f32>, lean: vec3<f32>, reach: f32, size: vec2<f32>) -> vec2<f32> {
    let bent = reflect(reflect(toward, normalize(normal + lean)), normal);
    let there = uv_of(view.clip_from_world * vec4<f32>(world + bent * reach, 1.0));
    let here = uv_of(view.clip_from_world * vec4<f32>(world + toward * reach, 1.0));
    let off = (there - here) * size;
    return off * min(1.0, 32.0 / max(length(off), 1e-3));
}

fn soften(px: vec2<i32>, size: vec2<f32>, facts: vec4<f32>) -> vec4<f32> {
    let own = unpack_surface(textureLoad(surface_tex, px, 0i).rg);
    let light = textureLoad(light_tex, px, 0i);
    if own.bin <= 0.0 || view.clip_from_view[3][3] >= 0.5 {
        return light;
    }
    let uv = (vec2<f32>(px) + 0.5) / size;
    let point = view_ray(view.clip_from_view, uv) * own.distance;
    let world = (view.world_from_view * vec4<f32>(point, 1.0)).xyz;
    let toward = normalize(world - view.world_position);
    let flat_normal = (view.view_from_world * vec4<f32>(own.normal, 0.0)).xyz;
    let rough = own.bin * 0.52;
    let tilt = rough * rough * TILT;
    let reach = select(3.0, 4.0 * facts.x / max(1.0 - facts.x, 1e-3), facts.x > 0.0);
    // A settled average needs a third of the cone's width. A new one takes
    // the whole cone.
    let width = tilt * max(0.35, 1.0 / sqrt(own.frames));
    let up = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), abs(own.normal.y) < 0.99);
    let tangent = normalize(cross(up, own.normal));
    let across = lean_on_screen(world, toward, own.normal, tangent * width, reach, size);
    let along = lean_on_screen(world, toward, own.normal, cross(own.normal, tangent) * width, reach, size);

    let noise = fract(52.9829189 * fract(dot(vec2<f32>(px), vec2<f32>(0.06711056, 0.00583715))));
    let turn = (noise + f32(ssr.frame_debug.x & 63u) * 0.618034) * 6.2831853;
    let last = vec2<i32>(size) - 1;
    var sum = light;
    var weights = 1.0;
    for (var i = 0u; i < TAPS; i++) {
        let angle = turn + f32(i) * 2.3999632;
        let out = sqrt((f32(i) + 0.5) / f32(TAPS));
        let tap = px + vec2<i32>(round((across * cos(angle) + along * sin(angle)) * out));
        if any(tap < vec2<i32>(0)) || any(tap > last) {
            continue;
        }
        let s = unpack_surface(textureLoad(surface_tex, tap, 0i).rg);
        if s.bin <= 0.0 || abs(s.bin - own.bin) > 0.17 {
            continue;
        }
        let there = view_ray(view.clip_from_view, (vec2<f32>(tap) + 0.5) / size) * s.distance;
        let off = abs(dot(there - point, flat_normal)) / (0.01 + 0.003 * own.distance);
        let rougher = (s.bin - own.bin) * 15.0;
        let w = exp(-off * off - 0.7 * rougher * rougher) * normal_weight(s.normal, own.normal, tilt);
        sum += textureLoad(light_tex, tap, 0i) * w;
        weights += w;
    }
    return sum / weights;
}

@fragment
fn resolve(in: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let whole = vec2<i32>(in.position.xy);
    let src = textureLoad(scene_tex, whole, 0i);
    let isolated = ssr.frame_debug.y != 0u || ssr.frame_debug.w != 0u;
    if any(vec2<u32>(whole) < ssr.bounds.xy) || any(vec2<u32>(whole) >= ssr.bounds.zw) {
        return vec4<f32>(sanitize(src).rgb, 1.0);
    }
    if src.a < 2.5 {
        return vec4<f32>(select(sanitize(src).rgb, vec3<f32>(0.0), isolated), 1.0);
    }
    let px = whole - vec2<i32>(ssr.bounds.xy);
    let facts = textureLoad(facts_tex, px, 0i);
    var light = textureLoad(traced_tex, px, 0i);
    if facts.z > 0.0 {
        let size = vec2<f32>(ssr.bounds.zw - ssr.bounds.xy);
        light = soften(px, size, facts) * (2.0 * facts.y * facts.y);
    }
    if isolated {
        return vec4<f32>(sanitize(light).rgb, 1.0);
    }
    let shown = src.rgb * (1.0 - clamp(light.a, 0.0, 1.0)) + light.rgb;
    return vec4<f32>(sanitize(vec4<f32>(shown, 0.0)).rgb, 1.0);
}
}
