// The curves between a stored (gamma-encoded) colour and linear light,
// which the roll-off (`rolloff.wesl`), the rendering hub's main shader and
// lighting (`kjk::lighting`) and the grass share. Loaded by `tone::load`.

// A stored (gamma-encoded) value as linear light, by the sRGB curve. A
// value above 1 follows the same curve on.
fn decode(value: vec3<f32>) -> vec3<f32> {
    let v = max(value, vec3<f32>(0.0));
    let low = v / 12.92;
    let high = pow((v + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
    return select(high, low, v <= vec3<f32>(0.04045));
}

// Linear light as the stored (gamma-encoded) value, by the sRGB curve. It
// undoes `decode`.
fn encode(value: vec3<f32>) -> vec3<f32> {
    let v = max(value, vec3<f32>(0.0));
    let low = v * 12.92;
    let high = 1.055 * pow(v, vec3<f32>(1.0 / 2.4)) - vec3<f32>(0.055);
    return select(high, low, v <= vec3<f32>(0.0031308));
}

// Pure power 2.2 decode/encode for Enhanced mode's internal linear pipeline:
// texture * lightmap products and the Modulate legacy blend remain exact
// under a pure power (`LIGHTING-PLAN.md` step 9).
fn decode_22(value: vec3<f32>) -> vec3<f32> {
    return pow(max(value, vec3<f32>(0.0)), vec3<f32>(2.2));
}

fn encode_22(value: vec3<f32>) -> vec3<f32> {
    return pow(max(value, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.2));
}
