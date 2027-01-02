// Sunlight in the rooms of a ship. The star outside is a light of the light
// list, and nothing in that list keeps it out of a room. This module says
// how much of it gets through a window to a point in the rooms. It is split
// out of the main surface shader, `odyssey.wesl`, which imports it.

@if(EXTERIOR_SUN) import kjk::odyssey_bindings::{SunBox, SunWindow, exterior_sun};
@if(EXTERIOR_SUN) import kjk::odyssey_helpers::{max3};

@if(EXTERIOR_SUN) {
// The lengths of the lists, as `exterior_sun.rs` has them.
const SUN_WINDOWS: u32 = 16u;
const SUN_BOXES: u32 = 256u;
// The windows and the boxes are picked for one sun. The cosine of the
// largest angle between that sun and a light that still counts as it.
const SAME_SUN: f32 = 0.999;
// A surface inside of a box is part of what the box stands for, such as a
// seat. How deep in the box it has to be, in metres.
const IN_BOX: f32 = 0.002;
// A box that ends nearer to the surface than this along the ray does not
// shade it, in metres.
const RAY_START: f32 = 0.01;

// How much of the sun box `b` hides from `at`. The sun is along `way`, and
// `inverse` is one over it. The edge of a shadow is soft on its outer side
// only. Two boxes side by side then leave no bright line between them.
fn hidden_by_box(at: vec3<f32>, way: vec3<f32>, inverse: vec3<f32>, source: f32, b: SunBox) -> f32 {
    let start = at - b.middle.xyz;
    let half = b.half_size.xyz;
    if max3(abs(start) - half) < -IN_BOX {
        return 0.0;
    }
    let a = (-half - start) * inverse;
    let c = (half - start) * inverse;
    let enter = max3(min(a, c));
    let ends = max(a, c);
    let leave = min(ends.x, min(ends.y, ends.z));
    if max(enter, leave) <= RAY_START {
        return 0.0;
    }
    if enter < leave {
        return 1.0;
    }
    // The ray passes the box between these two points.
    let first = clamp(leave, RAY_START, 1000.0);
    let last = clamp(enter, RAY_START, 1000.0);
    var lit = 1.0;
    for (var k = 0u; k < 3u; k++) {
        let t = mix(first, last, f32(k) * 0.5);
        let clear = length(max(abs(start + way * t) - half, vec3<f32>(0.0)));
        lit = min(lit, clear / (2.0 * t * source));
    }
    return 1.0 - smoothstep(0.0, 1.0, saturate(lit));
}

// How much of the sun gets through the windows to `position`. `direction`
// is the way to the sun. Both are in the world.
fn sun_through_windows(position: vec3<f32>, direction: vec3<f32>) -> f32 {
    let to_x = exterior_sun.to_x;
    let to_y = exterior_sun.to_y;
    let to_z = exterior_sun.to_z;
    let way = exterior_sun.way.xyz;
    let turned = vec3<f32>(dot(to_x.xyz, direction), dot(to_y.xyz, direction), dot(to_z.xyz, direction));
    if dot(turned, way) < SAME_SUN {
        return 0.0;
    }
    let at = vec3<f32>(
        dot(to_x.xyz, position) + to_x.w,
        dot(to_y.xyz, position) + to_y.w,
        dot(to_z.xyz, position) + to_z.w,
    );
    let source = exterior_sun.way.w;
    let inverse = exterior_sun.inverse.xyz;
    var lit = 0.0;
    for (var w = 0u; w < min(exterior_sun.counts.x, SUN_WINDOWS); w++) {
        let window = exterior_sun.windows[min(w, SUN_WINDOWS - 1u)];
        let far = window.plane.w - dot(window.plane.xyz, at);
        if far <= 0.0 || far > window.middle.w {
            continue;
        }
        let off = max3(abs(at + way * far - window.middle.xyz) - window.half_size.xyz);
        var share = saturate(0.5 - off / (2.0 * max(far, 0.05) * source));
        let first = min(window.list.x, SUN_BOXES);
        let end = min(first + min(window.list.y, SUN_BOXES), SUN_BOXES);
        for (var i = first; i < end; i++) {
            if share <= lit {
                break;
            }
            share = share * (1.0 - hidden_by_box(at, way, inverse, source, exterior_sun.boxes[min(i, SUN_BOXES - 1u)]));
        }
        lit = max(lit, share);
    }
    return lit;
}
}
