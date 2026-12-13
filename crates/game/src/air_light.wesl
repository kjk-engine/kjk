// The light in the air (`air_light.rs`), read by the rain and the steam.

const GRID_Z: f32 = 64.0;

struct AirLightParams {
    view_from_world: mat4x4<f32>,
    proj: vec4<f32>,
    // near, far, ln(far / near), 1 when the grid holds light.
    grid: vec4<f32>,
}

fn ready(p: AirLightParams) -> bool {
    return p.grid.w > 0.5;
}

// The light the lamps shine on a drop at `world`, or none outside the grid.
fn at(tex: texture_3d<f32>, samp: sampler, p: AirLightParams, world: vec3<f32>) -> vec3<f32> {
    let v = (p.view_from_world * vec4<f32>(world, 1.0)).xyz;
    let z = -v.z;
    if z <= p.grid.x || z >= p.grid.y {
        return vec3<f32>(0.0);
    }
    let ndc = vec2<f32>(
        (p.proj.x * v.x + p.proj.z * v.z) / z,
        (p.proj.y * v.y + p.proj.w * v.z) / z,
    );
    let uvw = vec3<f32>(
        ndc.x * 0.5 + 0.5,
        0.5 - ndc.y * 0.5,
        log(z / p.grid.x) / p.grid.z,
    );
    return textureSampleLevel(tex, samp, clamp(uvw, vec3<f32>(0.0), vec3<f32>(1.0)), 0.0).rgb;
}
