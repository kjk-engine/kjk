// The places are arrays of three floats, not `vec3`s, which would be padded
// to 16 bytes. A slot is then `dangly::SLOT_BYTES` long.
struct SwayVertex {
    now: array<f32, 3>,
    was: array<f32, 3>,
}

// A vertex with no slot (`dangly::NO_SLOT`).
const NO_SLOT: u32 = 0xffffffffu;

// The turn about `axis` by its length, for small angles.
fn small_turn(axis: vec3<f32>) -> vec4<f32> {
    return normalize(vec4<f32>(axis * 0.5, 1.0));
}

fn turned(q: vec4<f32>, v: vec3<f32>) -> vec3<f32> {
    let t = 2.0 * cross(q.xyz, v);
    return v + q.w * t + cross(q.xyz, t);
}

fn last_slot(length: u32) -> u32 {
    return max(length, 1u) - 1u;
}
