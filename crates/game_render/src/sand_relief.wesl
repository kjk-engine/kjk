// Wind ripples with real height on the ground's sand (`SAND_RELIEF`), when
// the area's ground file has a `[sand]` table (`kjk_game::sand_relief`).
// `sand_height` is the one height of the sand: the ripples of the field
// (binding 77), their curve and their smaller waves, and the boots' prints
// pressed through them. The depth prepass and the main pass trace it from
// the top of a slab over the floor's face. The light reads it for the
// shadows of both suns, for the sky over the troughs and for the shade of
// the lee faces and the prints. The floor's mesh and its collision keep
// their shape. The game plants the feet on a copy of `sand_height`
// (`SandFloor::height` in `sand_relief.rs`), and the approved test
// `sand_relief_agrees` holds the two together.

import bevy_pbr::render::mesh_view_bindings::view;
@if(!PREPASS_PIPELINE) import bevy_pbr::render::mesh_view_bindings::globals;
import kjk::ground_compose::{ground, sand_ripples, sand_form, sand_rise};
import kjk::ground_stamps::{BOOT_PRINT_HALF_M, boot_age, boot_number, boot_record, boot_row, stamp_f, stamps};

// Bevy's clock, which the prints' ages are counted on: binding 11 of the
// main pass's view, and binding 1 of the prepass's, which no module of
// Bevy's declares.
@if(PREPASS_PIPELINE) @group(0) @binding(1) var<uniform> globals: bevy_render::globals::Globals;

// How far over the face the trace starts, in metres: over the highest
// ripple with a print's spill on it.
const SLAB_M: f32 = 0.165;
// The trace's steps a metre along the floor, and the most it takes.
const TRACE_STEPS_M: f32 = 135.0;
const TRACE_MOST: f32 = 768.0;
// The farthest a pixel is traced, in metres from the camera.
const TRACE_REACH_M: f32 = 30.0;
// The farthest the sky over the troughs is looked for, and where that
// starts to fade, in metres from the camera.
const SKY_REACH_M: vec2<f32> = vec2<f32>(9.0, 18.0);
// How far from a sole's centre a boot changes the sand, in metres.
const SOLE_REACH_M: f32 = 0.25;
// How far up and down the wind from a sole's centre the sand is read to
// know whether the boot broke a crest from its windward or its lee side.
const SOLE_WIND_M: f32 = 0.055;
// The least distance to each side over which the sand's slope is taken, in
// metres.
const SLOPE_M: f32 = 0.004;

// The face of the floor under the pixel before the trace, as the main
// pass found it (`sand_bed`): the light reads the ripples' tilt from it.
var<private> sand_base: vec3<f32>;
// The height of the floor under the pixel, in world space.
var<private> sand_eye_floor: f32;

// The weights of a quadratic B-spline over three samples, `t` from the
// middle one.
fn sand_spline(t: f32) -> vec3<f32> {
    return vec3<f32>(0.5 * (0.5 - t) * (0.5 - t), 0.75 - t * t, 0.5 * (0.5 + t) * (0.5 + t));
}

fn sand_soft_min(a: f32, b: f32, width: f32) -> f32 {
    let t = max(0.0, width - abs(a - b));
    return min(a, b) - 0.25 * t * t / width;
}

// The ripples' height at `game` (game X and Y) with no print in them, in
// metres over the floor's face. The field's height is read along the wind
// and across it, bent so its lee faces stand steep under a rounded lip,
// with smaller waves on its windward backs. It fades out at the field's
// edges and far from the camera.
fn sand_rest(game: vec2<f32>) -> f32 {
    let flow = normalize(ground.hex_look.zw);
    let rel = game - ground.sand_field.xy;
    let p = vec2<f32>(dot(rel, flow), dot(rel, vec2<f32>(-flow.y, flow.x)));
    let edge = max(abs(p.x), abs(p.y));
    if edge >= ground.sand_reach.y {
        return 0.0;
    }
    let size = vec2<i32>(textureDimensions(sand_ripples));
    let q = p * ground.sand_field.z + 0.5 * vec2<f32>(size);
    let c = round(q);
    let u = q - c;
    let wx = sand_spline(u.x);
    let wy = sand_spline(u.y);
    let dw = vec3<f32>(u.x - 0.5, -2.0 * u.x, u.x + 0.5);
    var height = 0.0;
    var grade = 0.0;
    for (var i = 0; i < 3; i++) {
        for (var j = 0; j < 3; j++) {
            let at = clamp(vec2<i32>(c) + vec2<i32>(i - 1, j - 1), vec2<i32>(0), size - 1);
            let row = wy[j] * f32(textureLoad(sand_ripples, at, 0).r) * ground.sand_field.w;
            height += wx[i] * row;
            grade += ground.sand_field.z * dw[i] * row;
        }
    }
    // The foot of the slope flattens and its shoulder steepens; the last
    // millimetres ease into the crown.
    let s = ground.sand_shape.x;
    let z = clamp((height - 0.008 * s) / (0.036 * s), 0.0, 1.0);
    height -= 0.024 * s * z * (1.0 - z) + ground.sand_shape.y * smoothstep(0.85, 1.0, z);
    // The slope along the wind keeps the smaller waves on the windward backs.
    let phase = 84.0 * p.x + 2.4 * sin(5.1 * p.y + 7.0 * p.x) + 0.76 * sin(14.0 * p.y - 4.0 * p.x);
    let back = smoothstep(0.015, 0.14, grade) * (1.0 - smoothstep(0.68, 0.97, z));
    height += back * 0.5 * ground.sand_shape.z * sin(phase - 0.26 * cos(phase)) * (0.78 + 0.22 * sin(17.0 * p.x + 8.0 * p.y));
    // The ripples obey the swells: strong on the long side, none on the steep
    // one, where the loose sand lies flat.
    if ground.sand_shape.w > 0.0 {
        height = mix(0.0099 * s, height, sand_form(p).y);
    }
    let camera = vec2<f32>(view.world_position.x, -view.world_position.z);
    return height * (1.0 - smoothstep(ground.sand_reach.x, ground.sand_reach.y, edge))
        * (1.0 - smoothstep(ground.sand_reach.z, ground.sand_reach.w, distance(game, camera)));
}

// How a sole changes the sand at a point `delta` from its centre (game X
// and Y), in metres: negative where it cuts, positive where it banks or
// spills. `sole` is the point in the sole's own frame over `scale`, `h`
// the ripples' height there, `rest` theirs up the wind from the sole, at
// its centre and down the wind, and `age` the print's age in seconds.
fn sand_sole(sole: vec2<f32>, scale: f32, delta: vec2<f32>, wind: vec2<f32>, h: f32, rest: vec3<f32>, age: f32) -> f32 {
    let x = sole.x;
    let y = sole.y;
    let up = rest.x;
    let centre = rest.y;
    let lee = smoothstep(-0.013, 0.028, up - rest.z);
    let settle = smoothstep(0.055, 1.02, age);
    let press = smoothstep(0.0, 0.105, age);
    // The heel, the instep and the forefoot, joined.
    let heel = length(vec2<f32>(x, y - clamp(y, -0.097, -0.072))) - 0.050;
    let toe = length(vec2<f32>(x, y - clamp(y, 0.040, 0.096))) - 0.059;
    let waist = length(vec2<f32>(x, y - clamp(y, -0.070, 0.044))) - 0.034;
    let d = sand_soft_min(sand_soft_min(heel, toe, 0.012), waist, 0.012) * scale;
    let bottom = ground.sand_print.x + (1.0 - ground.sand_print.y) * centre;
    let slope = ground.sand_print.z - 0.045 * lee * settle;
    // From the pressed floor up a wall; the bank rises under the rim even
    // where it crosses a trough.
    let wall = bottom - slope * sand_soft_min(0.0, -d - 0.036, 0.012);
    let edge = 1.0 - smoothstep(0.215, 0.249, length(delta));
    let ring = 1.0 - smoothstep(0.0, 0.037, abs(d - 0.012));
    let crest = bottom + 0.024 + 0.16 * centre - 0.49 * max(0.0, d - 0.010);
    let lip = -sand_soft_min(-h - ground.sand_print.w * ring, -crest, 0.009);
    // A rounded apron of spilled sand on the lee, split by the heel. Its
    // toe fills after its crown and stops once the sand settles.
    let along = dot(delta, wind);
    let across = dot(delta, vec2<f32>(-wind.y, wind.x));
    let side = abs(across + 0.012) - 0.078;
    let r = sqrt((along - 0.113) * (along - 0.113) + side * side * 0.7396 + 0.000625) - 0.025;
    let mound = 0.91 * max(centre, up) + 0.005 - 0.47 * r;
    let delay = 0.28 * smoothstep(0.035, 0.185, along);
    let fill = smoothstep(0.07 + delay, 0.76 + delay, age);
    let fan = ground.sand_spill.x * fill * (0.62 + 0.38 * lee) * (-sand_soft_min(-lip, -mound, 0.010) - lip);
    let surface = sand_soft_min(wall, lip + fan, 0.010 + 0.006 * settle * lee);
    return edge * press * (surface - h);
}

fn sand_swell(game: vec2<f32>) -> f32 {
    let rel = game-ground.sand_field.xy;
    let wind = normalize(ground.hex_look.zw);
    let p = vec2<f32>(dot(rel,wind),dot(rel,vec2<f32>(-wind.y,wind.x)));
    let edge = max(abs(p.x),abs(p.y));
    let camera = vec2<f32>(view.world_position.x,-view.world_position.z);
    if ground.sand_shape.w == 0.0 || edge >= ground.sand_reach.y {
        return 0.0;
    }
    return ground.sand_shape.w*sand_form(p).x
        * (1.0-smoothstep(ground.sand_reach.x,ground.sand_reach.y,edge))
        * (1.0-smoothstep(ground.sand_reach.z,ground.sand_reach.w,distance(game,camera)));
}

// The sand's height at `game` (game X and Y) with the boots' prints, in
// metres over the floor's face. The prints are the boots' records in the
// four index cells nearest the point (`ground_stamps`). A cut wins over a
// bank where prints overlap.
// Press the ripple layer before adding the bank. A print on a swell
// should sink only into loose grains, never through the whole bank.
fn sand_pressed(game: vec2<f32>) -> f32 {
    let h = sand_rest(game);
    if stamps[12] == 0u || h <= 0.0 {
        return h;
    }
    let origin = vec2<i32>(floor(game * 2.0 - 0.5));
    let wind = normalize(ground.hex_look.zw);
    var cut = 0.0;
    var bank = 0.0;
    for (var i = 0; i < 4; i++) {
        let row = boot_row(origin + vec2<i32>(i % 2, i / 2));
        for (var j = 0u; j < 16u; j++) {
            let number = boot_number(row, j);
            if number == 0u {
                break;
            }
            let s = boot_record(number);
            let at = vec2<f32>(stamp_f(s), stamp_f(s + 1u));
            let delta = game - at;
            if dot(delta, delta) > SOLE_REACH_M * SOLE_REACH_M {
                continue;
            }
            let across = unpack2x16float(stamps[s + 2u]);
            let along = unpack2x16float(stamps[s + 3u]);
            let sole = vec2<f32>(dot(across, delta), dot(along, delta)) * BOOT_PRINT_HALF_M;
            let scale = inverseSqrt(dot(along, along)) / BOOT_PRINT_HALF_M;
            let rest = vec3<f32>(sand_rest(at - wind * SOLE_WIND_M), sand_rest(at), sand_rest(at + wind * SOLE_WIND_M));
            let change = sand_sole(sole, scale, delta, wind, h, rest, boot_age(stamps[s + 7u], globals.time));
            bank = max(bank, change);
            cut = max(cut, -change);
        }
    }
    return select(h + bank, max(0.0, h - cut), cut > 0.0);
}

fn sand_height(game: vec2<f32>) -> f32 {
    return sand_pressed(game) + sand_swell(game);
}

// `sand_height` at a world point seen from above (world X and Z).
fn sand_at(world: vec2<f32>) -> f32 {
    return sand_height(vec2<f32>(world.x, -world.y));
}

// The floor's face at `w` (world space), from the position's derivatives,
// facing up. Call it where every pixel of the quad runs.
fn sand_bed(w: vec3<f32>) -> vec3<f32> {
    let n = cross(dpdy(w), dpdx(w));
    return normalize(select(-n, n, n.y >= 0.0) + vec3<f32>(0.0, 1e-12, 0.0));
}

// The floor's tilt under a pixel: the mesh's smooth normal where it lies near
// the face's own. It runs on across the edge between two faces, where the
// faces' own planes would cut the ripples in two.
fn sand_tilt(bed: vec3<f32>, normal: vec3<f32>) -> vec3<f32> {
    let size = dot(normal, normal);
    if size < 1.0e-6 {
        return bed;
    }
    let smooth_up = normal * inverseSqrt(size) * select(-1.0, 1.0, normal.y >= 0.0);
    return normalize(mix(bed, smooth_up, smoothstep(0.90, 0.96, dot(bed, smooth_up))));
}

// The height at the share `share` of a ray, whose nine heights `swell` lie at
// the squares of even steps.
fn sand_along(swell: ptr<function, array<f32, 9>>, share: f32) -> f32 {
    let at = 8.0 * sqrt(max(share, 0.0));
    let i = clamp(i32(at), 0, 7);
    return mix((*swell)[i], (*swell)[i + 1], at - f32(i));
}

// The slope of the raised swells at `w` (world space), as the metres they rise
// per metre along world X and Z.
fn sand_rise_slope(w: vec3<f32>) -> vec2<f32> {
    if ground.sand_rise[0].x == 0.0 {
        return vec2<f32>(0.0);
    }
    let game = vec2<f32>(w.x, -w.z);
    let d = vec2<f32>(0.05, 0.0);
    return vec2<f32>(sand_rise(game + d) - sand_rise(game - d), sand_rise(game - d.yx) - sand_rise(game + d.yx)) / (2.0 * d.x);
}

// The normal `n` of the floor as the raised swells of slope `slope` tilt it.
fn sand_raised(n: vec3<f32>, slope: vec2<f32>) -> vec3<f32> {
    return normalize(n - vec3<f32>(slope.x, 0.0, slope.y) * n.y);
}

// The floor's face under the raised swells, from the face `bed` that is drawn
// and the mesh's `normal`, which is the floor's own. The painted shade and the
// light keep to it.
fn sand_floor(bed: vec3<f32>, normal: vec3<f32>, slope: vec2<f32>) -> vec3<f32> {
    let face = sand_raised(bed, -slope);
    // Under a raised crest the triangles are flat where the swell bends, so
    // their faces say little there and the mesh's own normal is taken.
    let size = dot(normal, normal);
    if dot(slope, slope) == 0.0 || size < 1.0e-6 {
        return sand_tilt(face, normal);
    }
    let up = normal * inverseSqrt(size) * select(-1.0, 1.0, normal.y >= 0.0);
    return normalize(mix(face, up, smoothstep(0.70, 0.82, dot(face, up))));
}

// The point the camera sees on the sand through the face's point `w`: the
// view ray marched down from the top of the slab to its first crossing of
// the sand, which is then halved eight times.
// `bed` is the floor's face without the raised swells. Their height is added
// along the ray, or the trace would go wrong wherever a crest bends.
fn sand_trace(w: vec3<f32>, bed: vec3<f32>) -> vec3<f32> {
    sand_eye_floor = w.y;
    if distance(view.world_position.xz, w.xz) > TRACE_REACH_M {
        return w;
    }
    let toward = view.world_position.xyz - w;
    let len = max(length(toward), 0.001);
    let ray = toward / len;
    let rate = max(dot(bed, ray) / max(0.2, bed.y), 0.001);
    let top = min(min(SLAB_M / rate, len * 0.999), ground.sand_reach.w);
    let count = i32(clamp(ceil(top * TRACE_STEPS_M), 5.0, TRACE_MOST));
    let stride = top / f32(count);
    // The swells bend slowly, so nine heights along the ray are enough. They
    // lie close together near the face, where the ray meets the sand.
    var swell = array<f32, 9>();
    if ground.sand_rise[0].x > 0.0 {
        let here = sand_rise(vec2<f32>(w.x, -w.z));
        for (var i = 1; i < 9; i++) {
            let share = f32(i) / 8.0;
            let p = w.xz + ray.xz * (top * share * share);
            swell[i] = sand_rise(vec2<f32>(p.x, -p.y)) - here;
        }
    }
    var front = top;
    var behind = 0.0;
    for (var i = 0; i <= count; i++) {
        let t = top - stride * f32(i);
        if sand_at(w.xz + ray.xz * t) + sand_along(&swell, t / top) >= rate * t {
            behind = t;
            break;
        }
        front = t;
    }
    for (var i = 0; i < 8; i++) {
        let t = (front + behind) * 0.5;
        if sand_at(w.xz + ray.xz * t) + sand_along(&swell, t / top) >= rate * t {
            behind = t;
        } else {
            front = t;
        }
    }
    return w + ray * max(behind, 0.0);
}

// How much of the ripples a pixel can still tell apart at the world point
// `p` seen from above: 1 near the camera, 0 where one pixel covers most of
// the way from crest to crest. Looking along the crests keeps them longer.
fn sand_resolved(p: vec2<f32>) -> f32 {
    let away = p - view.world_position.xz;
    let range = max(length(away), 0.01);
    let wind = normalize(vec2<f32>(ground.hex_look.z, -ground.hex_look.w));
    let pixel = range * 2.0 / (view.clip_from_view[1][1] * view.viewport.w);
    let high = max(view.world_position.y - sand_eye_floor, 0.15);
    let run = pixel * length(vec2<f32>(range, high)) / high;
    let across = max(run * abs(dot(away, wind)) / range, pixel);
    return 1.0 - smoothstep(0.015, 0.044, across);
}

// How much of a ripple's steep side one pixel covers at the world point `p`
// seen from above: 0 up close, 1 where a pixel is nearly as wide as the side.
fn sand_coarse(p: vec2<f32>) -> f32 {
    let range = max(distance(p, view.world_position.xz), 0.01);
    let high = max(view.world_position.y - sand_eye_floor, 0.15);
    let pixel = range * 2.0 / (view.clip_from_view[1][1] * view.viewport.w);
    return smoothstep(0.003, 0.015, pixel * length(vec2<f32>(range, high)) / high);
}

// The sand's normal at a world point seen from above, over the face `n`.
// The slope is taken over the ground that the pixel covers, or a crest far
// from the camera flickers between its lit and its shaded side. Where a pixel
// covers whole ripples it eases into the normal of the swell.
fn sand_normal(p: vec2<f32>, n: vec3<f32>) -> vec3<f32> {
    let away = p - view.world_position.xz;
    let range = max(length(away), 0.01);
    let pixel = range * 2.0 / (view.clip_from_view[1][1] * view.viewport.w);
    let high = max(view.world_position.y - sand_eye_floor, 0.15);
    let run = pixel * length(vec2<f32>(range, high)) / high;
    let ahead = away / range;
    let aside = vec2<f32>(-ahead.y, ahead.x);
    let da = clamp(0.5 * run, SLOPE_M, 0.030);
    let ds = clamp(0.5 * pixel, SLOPE_M, 0.030);
    let ga = (sand_at(p - ahead * da) - sand_at(p + ahead * da)) / (2.0 * da);
    let gs = (sand_at(p - aside * ds) - sand_at(p + aside * ds)) / (2.0 * ds);
    let slope = vec3<f32>(ga * ahead.x + gs * aside.x, 0.0, ga * ahead.y + gs * aside.y);
    let wide = vec2<f32>(0.16, 0.0);
    let game = vec2<f32>(p.x, -p.y);
    let broad = vec3<f32>(sand_swell(game - wide) - sand_swell(game + wide), 0.0,
        sand_swell(game + wide.yx) - sand_swell(game - wide.yx)) / 0.32;
    return normalize(n + mix(broad, slope, sand_resolved(p)) * n.y);
}

// The depth of the world point `p`, as the depth buffer holds it.
fn sand_depth(p: vec3<f32>) -> f32 {
    let clip = view.clip_from_world * vec4<f32>(p, 1.0);
    return clamp(clip.z / clip.w, 0.0, 1.0);
}

// How much of the sun along `sun` reaches the sand at the world point `p`
// seen from above, past the ripples and the prints' walls.
fn sand_sun(p: vec2<f32>, sun: vec3<f32>, bed: vec3<f32>) -> f32 {
    let start = sand_at(p);
    let rise = dot(sun, bed) / max(bed.y, 0.2);
    var visibility = 1.0;
    for (var i = 1; i <= 14; i++) {
        let t = f32(i) * 0.009;
        let h = start + t * rise;
        if h > SLAB_M {
            break;
        }
        let block = sand_at(p + sun.xz * t) - h;
        visibility = min(visibility, 1.0 - smoothstep(0.001, 0.004 + 0.012 * t, block));
    }
    // Past the size of a pixel only the ripples' average shadow is left.
    return mix(0.95, visibility, sand_resolved(p));
}

// How much of the sky the sand at the world point `p` seen from above sees
// past its own ripples, from 0 to 1. For each of eight ways, the sky over
// the highest horizon at angle a is cos(a)^2 of it. The heights are taken
// from the tangent plane of the normal `n`, so a tilted plane alone hides
// none of it.
fn sand_sky(p: vec2<f32>, n: vec3<f32>, bed: vec3<f32>) -> f32 {
    let range = distance(view.world_position.xz, p);
    if range > SKY_REACH_M.y {
        return 1.0;
    }
    let h = sand_at(p);
    let slope = bed.xz / max(bed.y, 0.2) - n.xz / max(n.y, 0.2);
    var open_sky = 0.0;
    var dir = vec2<f32>(0.9238795, 0.3826834);
    for (var k = 0; k < 8; k++) {
        var horizon = 0.0;
        var radius = 0.023;
        for (var j = 0; j < 4; j++) {
            let rise = (sand_at(p + radius * dir) - h) / radius;
            let tilt = dot(slope, dir);
            horizon = max(horizon, (rise - tilt) / max(0.35, 1.0 + rise * tilt));
            radius *= 1.97;
        }
        open_sky += 1.0 / (1.0 + horizon * horizon);
        dir = vec2<f32>(dir.x - dir.y, dir.x + dir.y) * 0.70710678;
    }
    return mix(open_sky * 0.125, 1.0, smoothstep(SKY_REACH_M.x, SKY_REACH_M.y, range));
}

// What the sand's shape does to its light at the world point `at` seen
// from above, with the traced normal `normal`: x scales the diffuse light
// and y the specular. The lee face under the lip is in shade, the lip and
// the shoulder catch the light, the long windward back varies, and the
// hollows of the troughs and of the prints are darker.
fn sand_light(at: vec2<f32>, normal: vec3<f32>, eye: vec3<f32>) -> vec2<f32> {
    let s = ground.sand_shape.x;
    let surface = sand_pressed(vec2<f32>(at.x, -at.y));
    let cut = max(0.0, sand_rest(vec2<f32>(at.x, -at.y)) - surface);
    let tilt = sand_base.xz / max(sand_base.y, 0.2) - normal.xz / max(normal.y, 0.2);
    let grade = dot(tilt, normalize(vec2<f32>(ground.hex_look.z, -ground.hex_look.w)));
    let shoulder = smoothstep(0.012 * s, 0.041 * s, surface);
    let lee = smoothstep(0.04, 0.49, -grade);
    let lip = smoothstep(0.023 * s, 0.041 * s, surface) * smoothstep(0.01, 0.28, grade);
    // Ripples on both sides, along either axis, close a sole crossing a
    // trough in as well.
    let step_x = vec2<f32>(0.060, 0.0);
    let across = sand_at(at + step_x) + sand_at(at - step_x);
    let along = sand_at(at + step_x.yx) + sand_at(at - step_x.yx);
    let height = surface + sand_swell(vec2<f32>(at.x,-at.y));
    let rise = 0.5 * max(across, along) - height;
    // Signed curvature across a ripple rejects broad swells and changes
    // in the base elevation. Front-lit hollows lack grazing highlights
    // but still lose diffuse light to their neighbours.
    let crown = height - 0.25*(across + along);
    let front = smoothstep(-0.15,0.64,-dot(eye.xz,normalize(vec2<f32>(ground.hex_look.z,-ground.hex_look.w))));
    let range = distance(view.world_position.xz, at);
    let resolved = smoothstep(1.0,3.8,range)*(1.0-smoothstep(17.0,29.0,range));
    let curvature = clamp(crown*96.0/s,-0.83,0.34);
    let grain_light = 1.0 + resolved * mix(0.11,0.415,front) * curvature;
    let pocket = smoothstep(0.006, 0.022, rise) * (1.0 - smoothstep(0.006 * s, 0.018 * s, surface));
    let hollow = max(pocket, smoothstep(0.001, 0.013, cut));
    // A compact slip face reflects less direct light than a loose back.
    // Keep the traced sun shadows independent of this material response.
    // Its edge is crisp up close. Where a pixel covers more of the ripple the
    // edge widens with it, or crests flicker between light and shade.
    let coarse = sand_coarse(at);
    let slip = smoothstep(mix(0.135, 0.02, coarse), mix(0.255, 0.62, coarse), -grade)
        * smoothstep(mix(0.017, 0.010, coarse) * s, mix(0.024, 0.032, coarse) * s, surface);
    let response = mix(lee * shoulder, slip, ground.sand_spill.w);
    // Past a few metres a lee face is thinner than a pixel. Its shade eases
    // off there, or it breaks into dashes.
    let near_face = 1.0 - 0.75*smoothstep(7.0,16.0,range);
    // No sun reaches the lee of a ripple that lies in a swell's own shade.
    let rel = vec2<f32>(at.x, -at.y) - ground.sand_field.xy;
    let flow = normalize(ground.hex_look.zw);
    let sheltered_by = select(0.0, sand_form(vec2<f32>(dot(rel, flow), dot(rel, vec2<f32>(-flow.y, flow.x)))).z, ground.sand_shape.w > 0.0);
    let shade = 1.0 + ground.sand_light.x * lip - ground.sand_light.y * response * near_face * (1.0 - 0.4 * sheltered_by);
    let back_light = smoothstep(-0.02, 0.35, grade) - 0.50;
    let windward = smoothstep(-0.09, 0.02, grade) * (1.0 - shoulder) * (1.0 - hollow);
    let cover = 1.0 - ground.sand_grain.w * hollow - 0.075 * smoothstep(0.014, 0.032, cut);
    let sheltered = max(slip, hollow);
    let specular = cover * (1.0 - ground.sand_spill.w * smoothstep(0.06, 0.65, sheltered));
    let lit = (shade + ground.sand_light.w * windward * back_light) * cover * grain_light;
    let seen = sand_resolved(at);
    // The rim and the walls of a print in a swell's shade catch no sun either,
    // or they glow there like an outline.
    let broken = sheltered_by * smoothstep(0.0004, 0.004, abs(sand_rest(vec2<f32>(at.x, -at.y)) - surface));
    return vec2<f32>(mix(0.93, lit, seen) * (1.0 - 0.25 * broken), mix(0.80, specular, seen) * (1.0 - 0.9 * broken));
}
