// A motion proxy's fragment stage in the main pass (`motion_proxy`): paired
// with `nowhere.wgsl` and empty color write mask so no triangle rasterizes
// and the full `odyssey.wgsl` shader does not need to compile for proxies.

@fragment
fn fragment() -> @location(0) vec4<f32> {
    return vec4<f32>(0.0);
}
