// The overdraw debug view. It is split out of the main surface shader,
// `odyssey.wesl`, which imports it.

@if(OVERDRAW_DEBUG) {
fn overdraw_colour() -> vec4<f32> {
@if(OVERDRAW_TRANSPARENT_ONLY) {
@if(OVERDRAW_CH_OPAQUE) {
    return vec4<f32>(0.0, 0.0, 0.0, 1.0);
}
}
@if(OVERDRAW_CH_OPAQUE) {
    return vec4<f32>(1.0 / f32(constants::OVERDRAW_SCALE), 0.0, 0.0, 1.0);
} @else {
@if(OVERDRAW_CH_CUTOUT) {
    return vec4<f32>(0.0, 1.0 / f32(constants::OVERDRAW_SCALE), 0.0, 1.0);
} @else {
    return vec4<f32>(0.0, 0.0, 1.0 / f32(constants::OVERDRAW_SCALE), 1.0);
}
}
}
}
