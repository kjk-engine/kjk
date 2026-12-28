// The shade of the clouds on what the suns light (`kjk_game::cloud_shade`).
// It is split out of the main surface shader, `odyssey.wesl`, which imports
// it.
//
// The shade is part of a sun's colour here, and never of the share of the sun
// that reaches a surface. Shaders branch on that share, and where only some
// pixels of a group enter such a branch, Apple's GPUs lose the light of the
// others.

import kjk::odyssey_bindings::{probe_list};

@if(CLOUD_SHADE) {
@group(constants::MATERIAL_BIND_GROUP) @binding(88) var cloud_shade_texture: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(89) var cloud_shade_sampler: sampler;

/// How wide the map is, in metres (`cloud_shade::LAND_M`).
const CLOUD_LAND_M: f32 = 4096.0;

/// What the clouds let through of each sun at the pixel drawn.
var<private> clouds_let: vec2<f32> = vec2<f32>(1.0);

/// Where the map holds the way from `position` toward a sun.
fn cloud_shade_uv(position: vec3<f32>, way: vec3<f32>) -> vec2<f32> {
    return (position.xz - way.xz * (position.y / max(way.y, 0.05))) / CLOUD_LAND_M + 0.5;
}

/// Reads the shade at `position`. The fragment stage calls it once, outside
/// of every branch and before it asks for a sun's light.
fn stand_under_clouds(position: vec3<f32>) {
    clouds_let = vec2<f32>(
        textureSampleLevel(cloud_shade_texture, cloud_shade_sampler, cloud_shade_uv(position, probe_list.sun_way.xyz), 0.0).x,
        textureSampleLevel(cloud_shade_texture, cloud_shade_sampler, cloud_shade_uv(position, probe_list.sun2_way.xyz), 0.0).y,
    );
}
}

/// The light of the first sun at the pixel drawn, under the clouds.
fn first_sun() -> vec3<f32> {
@if(CLOUD_SHADE) {
    return probe_list.sun_colour.rgb * clouds_let.x;
} @else {
    return probe_list.sun_colour.rgb;
}
}

/// The light of the second sun at the pixel drawn, under the clouds.
fn second_sun() -> vec3<f32> {
@if(CLOUD_SHADE) {
    return probe_list.sun2_colour.rgb * clouds_let.y;
} @else {
    return probe_list.sun2_colour.rgb;
}
}
