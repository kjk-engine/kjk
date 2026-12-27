// The screen-space march of a reflected ray through the depth pyramid
// (`hiz.wesl`). The reflection pass (`ssr.wesl`) and see-through water
// (`odyssey_water_reflect.wesl`) share it.
//
// The ray skips every cell of the pyramid that lies wholly behind it, and
// walks the depth's own pixels only where something may stand in its way.
//
// The depth holds each surface's front only. A ray counts a hit only where
// it crosses a surface from in front, inside one pixel or between two
// pixels of the same surface. Where it passes behind the edge of something,
// such as a walkway seen from above whose underside the ray meets, the
// screen does not hold the face it meets. The ray is then hidden. It meets
// that face if it lies less than the face's thickness behind its front;
// otherwise it passes behind it and may come out on the far side.

// What a march found.
const MARCH_MISS: u32 = 0u;
const MARCH_HIT: u32 = 1u;
const MARCH_HIDDEN: u32 = 2u;

// What the march needs of the view.
struct MarchView {
    clip_from_world: mat4x4<f32>,
    // x: the projection's [3][2], y: its [2][2], z: 1 for a perspective
    // view and 0 for an orthographic one, w: the depth at and below which a
    // pixel counts as holding nothing.
    projection: vec4<f32>,
    // xy: the viewport's corner in pixels of the depth, zw: its size.
    viewport: vec4<f32>,
}

// How thick a surface is taken to be behind its front, in metres:
// `base` + `per_metre` times its distance from the eye, at most `most`.
struct MarchThickness {
    base: f32,
    per_metre: f32,
    most: f32,
    // Whether the ray leaps ahead where it would go cell by cell. It starts
    // with the larger cells of `LEAP_LEVEL`. In front of a cell's nearest part
    // it goes on at once to where it is as deep as that part. Behind something
    // it goes on in leaps that grow. The pyramid holds only the front of
    // things, so a ray cannot skip its cells there, and behind a crowd's legs
    // and stools most rays spend most of their steps.
    leaps: bool,
}

// A ray's first leap behind something in pixels, and how much longer each
// next one is.
const LEAP: f32 = 4.0;
const LEAP_GROWS: f32 = 2.0;
// The level of the pyramid that a ray which leaps starts at.
const LEAP_LEVEL: i32 = 3;

struct MarchHit {
    kind: u32,
    // Where the ray met the surface, 0 to 1 across the viewport.
    uv: vec2<f32>,
    // How far along the ray, in metres.
    t: f32,
    // Whether the ray went behind something on its way.
    passed: bool,
}

fn march_distance(mv: MarchView, depth: f32) -> f32 {
    if mv.projection.z > 0.5 {
        return mv.projection.x / max(depth, 1e-9);
    }
    return (mv.projection.x - depth) / mv.projection.y;
}

// How thick a surface `away` metres from the eye is taken to be.
fn march_thick(thickness: MarchThickness, away: f32) -> f32 {
    return clamp(thickness.base + thickness.per_metre * away, thickness.base, thickness.most);
}

fn march_frame(c: vec4<f32>) -> vec3<f32> {
    let inv = 1.0 / c.w;
    return vec3<f32>(c.x * inv * 0.5 + 0.5, 0.5 - c.y * inv * 0.5, c.z * inv);
}

// The depth of the pixel at `q`, in pixels of the depth, clamped to the
// viewport.
fn march_depth_at(depth_tex: texture_depth_2d, mv: MarchView, q: vec2<f32>) -> f32 {
    let lo = vec2<i32>(mv.viewport.xy);
    let hi = max(vec2<i32>(mv.viewport.xy + mv.viewport.zw) - vec2<i32>(1), lo);
    return textureLoad(depth_tex, clamp(vec2<i32>(floor(q)), lo, hi), 0i);
}

// Whether the pixel of depth `d` continues the surface of the pixels
// before it, `d1` then `d2` (0 where unknown): its depth differs from
// `d1`'s by under 3.5 % of its distance, or it lies on the plane through
// the two before it. A plane's depth changes evenly across the screen.
fn march_continues(d: f32, d1: f32, d2: f32) -> bool {
    if d1 <= 0.0 {
        return false;
    }
    let tol = 0.035 * d;
    if abs(d - d1) <= tol {
        return true;
    }
    return d2 > 0.0 && abs(d - (2.0 * d1 - d2)) <= tol;
}

// Marches the ray from `origin` along `dir` (normalised) for at most
// `max_t` metres. Hits nearer than `min_t` do not count. Each step is one
// cell of the pyramid, and `max_steps` bounds them.
fn march(
    depth_tex: texture_depth_2d,
    hiz_tex: texture_2d<f32>,
    mv: MarchView,
    origin: vec3<f32>,
    dir: vec3<f32>,
    max_t: f32,
    min_t: f32,
    thickness: MarchThickness,
    max_steps: u32,
) -> MarchHit {
    var out = MarchHit(MARCH_MISS, vec2<f32>(0.0), 0.0, false);
    let c0 = mv.clip_from_world * vec4<f32>(origin, 1.0);
    let cd = mv.clip_from_world * vec4<f32>(dir, 0.0);
    if c0.w <= 1e-4 {
        return out;
    }
    // A ray that comes toward the eye ends before the near plane.
    var t_end = max_t;
    let near = select(1e-4, mv.projection.x, mv.projection.z > 0.5);
    if cd.w < 0.0 {
        t_end = min(t_end, (c0.w - near * 1.5) / -cd.w);
    }
    if t_end <= min_t {
        return out;
    }
    let c1 = c0 + cd * t_end;
    let p0 = march_frame(c0);
    let p1 = march_frame(c1);
    let d = p1 - p0;
    if any(p0.xy < vec2<f32>(0.0)) || any(p0.xy > vec2<f32>(1.0)) {
        return out;
    }
    // The part of the ray that lies on screen, from 0 to `s_end`.
    var s_end = 1.0;
    if d.x > 1e-9 {
        s_end = min(s_end, (1.0 - p0.x) / d.x);
    } else if d.x < -1e-9 {
        s_end = min(s_end, -p0.x / d.x);
    }
    if d.y > 1e-9 {
        s_end = min(s_end, (1.0 - p0.y) / d.y);
    } else if d.y < -1e-9 {
        s_end = min(s_end, -p0.y / d.y);
    }
    let q0 = mv.viewport.xy + p0.xy * mv.viewport.zw;
    let dq = d.xy * mv.viewport.zw;
    let px_len = length(dq);
    if px_len < 1.0 {
        return out;
    }
    // Along the screen, 1/w and t/w change evenly, which gives t.
    let iw0 = 1.0 / c0.w;
    let iw1 = 1.0 / c1.w;
    let sky = mv.projection.w;
    let top = i32(textureNumLevels(hiz_tex)) - 1;
    let toward = sign(d.xy);
    let toward_q = sign(dq);
    let back_q = -normalize(dq);

    var s = min(1.5 / px_len, s_end);
    var level = select(0, min(LEAP_LEVEL, top), thickness.leaps);
    var hidden = false;
    var leap = LEAP / px_len;
    var d1 = 0.0;
    var d2 = 0.0;
    for (var i = 0u; i < max_steps; i++) {
        if s >= s_end {
            break;
        }
        if hidden && thickness.leaps {
            s = min(s + leap, s_end);
            leap *= LEAP_GROWS;
            let depth = march_depth_at(depth_tex, mv, q0 + dq * s);
            let z = p0.z + d.z * s;
            if depth <= sky || z >= depth {
                hidden = false;
                leap = LEAP / px_len;
                d1 = 0.0;
                d2 = 0.0;
                continue;
            }
            let occ_m = march_distance(mv, depth);
            if march_distance(mv, z) - occ_m < march_thick(thickness, occ_m) {
                out.kind = MARCH_HIDDEN;
                out.t = s * t_end * iw1 / mix(iw0, iw1, s);
                return out;
            }
            continue;
        }
        let p = p0 + d * s;
        let cells = vec2<f32>(textureDimensions(hiz_tex, level));
        let cell = clamp(floor(p.xy * cells + toward * 1e-3), vec2<f32>(0.0), cells - vec2<f32>(1.0));
        let wall = (cell + step(vec2<f32>(0.0), d.xy)) / cells;
        let sx = select(1e9, (wall.x - p0.x) / d.x, abs(d.x) > 1e-9);
        let sy = select(1e9, (wall.y - p0.y) / d.y, abs(d.y) > 1e-9);
        let s_out = max(min(min(sx, sy), s_end), s + 1e-7);
        let z_out = p0.z + d.z * s_out;
        let nearest = textureLoad(hiz_tex, vec2<i32>(cell), level).r;
        // Bevy's depth is reversed: a larger value is nearer the eye.
        if min(p.z, z_out) > nearest {
            hidden = false;
            d1 = 0.0;
            d2 = 0.0;
            s = s_out;
            level = min(level + 1, top);
            continue;
        }
        // The ray is in front of the whole cell as far as the depth of its
        // nearest part.
        if thickness.leaps && d.z < 0.0 {
            s = clamp((nearest * 1.0001 - p0.z) / d.z, s, s_out);
        }
        if level > 0 {
            level = level - 1;
            continue;
        }
        // The cell's own pixels, one by one.
        var sa = s;
        for (var k = 0u; k < 8u; k++) {
            if sa >= s_out {
                break;
            }
            let q = q0 + dq * sa;
            let pix = floor(q + toward_q * 1e-3);
            let edge = pix + step(vec2<f32>(0.0), dq);
            let qx = select(1e9, (edge.x - q0.x) / dq.x, abs(dq.x) > 1e-9);
            let qy = select(1e9, (edge.y - q0.y) / dq.y, abs(dq.y) > 1e-9);
            let sb = max(min(min(qx, qy), s_out), sa + 1e-7);
            let depth = march_depth_at(depth_tex, mv, pix + vec2<f32>(0.5));
            let za = p0.z + d.z * sa;
            let zb = p0.z + d.z * sb;
            let t_a = sa * t_end * iw1 / mix(iw0, iw1, sa);
            if depth <= sky || za >= depth {
                hidden = false;
                if depth > sky && zb < depth && t_a >= min_t {
                    let f = (za - depth) / max(za - zb, 1e-12);
                    let sh = mix(sa, sb, f);
                    out.kind = MARCH_HIT;
                    out.uv = (p0 + d * sh).xy;
                    out.t = sh * t_end * iw1 / mix(iw0, iw1, sh);
                    return out;
                }
                d2 = d1;
                d1 = select(depth, 0.0, depth <= sky);
            } else {
                // The ray is behind this pixel's surface where it enters it.
                let occ_m = march_distance(mv, depth);
                let behind = march_distance(mv, za) - occ_m;
                let thick = march_thick(thickness, occ_m);
                if t_a < min_t {
                    hidden = true;
                } else if !hidden {
                    if d1 <= 0.0 {
                        d1 = march_depth_at(depth_tex, mv, q + back_q);
                        d2 = march_depth_at(depth_tex, mv, q + back_q * 2.0);
                    }
                    if march_continues(depth, d1, d2) {
                        out.kind = MARCH_HIT;
                        out.uv = (p0 + d * sa).xy;
                        out.t = t_a;
                        return out;
                    }
                    if behind < thick {
                        out.kind = MARCH_HIDDEN;
                        out.t = t_a;
                        return out;
                    }
                    hidden = true;
                    out.passed = true;
                } else if behind < thick {
                    out.kind = MARCH_HIDDEN;
                    out.t = t_a;
                    return out;
                }
            }
            sa = sb;
        }
        s = s_out;
        if !hidden {
            level = min(level + 1, top);
        }
    }
    return out;
}
