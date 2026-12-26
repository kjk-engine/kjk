// Small math helpers of the main surface shader. It is split out of the main
// surface shader, `odyssey.wesl`, which imports it.

import bevy_pbr::render::mesh_view_bindings::{view, globals};
import kjk::odyssey_bindings::{LAMP_MOST};

fn lamp_strength(strength: f32, room: bool) -> f32 {
    return select(min(strength, LAMP_MOST), strength, room);
}

fn sanitize_hdr(c: vec3<f32>) -> vec3<f32> {
    let valid = (c >= vec3<f32>(0.0)) & (c < vec3<f32>(1e20));
    return select(vec3<f32>(0.0), clamp(c, vec3<f32>(0.0), vec3<f32>(60000.0)), valid);
}

fn safe_normalize(v: vec3<f32>, fallback: vec3<f32>) -> vec3<f32> {
    return select(fallback, normalize(v), dot(v, v) > 1e-8);
}

// A texel of a normal map as RGBA. A BC5 map holds red and green only, and the
// graphics card gives its blue as exactly 0. Every other normal map has a blue
// of a half or more, as a normal points out of its surface. The blue of BC5 is
// worked out from the other two, and its alpha is 0, since it holds no mask.
fn stored_normal(texel: vec4<f32>) -> vec4<f32> {
    if texel.b > 0.0 {
        return texel;
    }
    let xy = texel.xy * 2.0 - vec2<f32>(1.0);
    let z = sqrt(max(1.0 - dot(xy, xy), 0.0));
    return vec4<f32>(texel.xy, z * 0.5 + 0.5, 0.0);
}

fn max3(v: vec3<f32>) -> f32 {
    return max(v.x, max(v.y, v.z));
}

// How far in front of the camera (metres) a point of depth `depth` stands.
// A perspective view's depths are reversed, with no far plane, so the
// distance is the near plane's over the depth. An orthographic view's
// depth falls evenly with the distance.
fn view_distance(depth: f32) -> f32 {
    let projection = view.clip_from_view;
    if projection[3][3] < 0.5 {
        return projection[3][2] / max(depth, 1e-9);
    }
    return (projection[3][2] - depth) / projection[2][2];
}

// Interleaved gradient noise for temporally jittered screen-space raymarching.
fn ign_noise(pixel_xy: vec2<f32>, phase: f32) -> f32 {
    let shifted = pixel_xy + vec2<f32>(phase * 5.588238, phase * 5.588238);
    return fract(52.9829189 * fract(dot(shifted, vec2<f32>(0.06711056, 0.00583715))));
}
