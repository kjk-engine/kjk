// Ground that the water system's field holds wet (`kjk_game::water_field`),
// such as the rock and earth round a fall's foot and beside its sheet, which
// the falls' spray keeps soaked (`game_water::fall::Falls::wet_zones`). Wet
// rock and earth are darker and smoother than dry, as the rain's wet ground
// is. In an area without water files the field holds no wetness.

import kjk::odyssey_water_field::{water_params, water_point};

// How wet the field holds the ground at `world`, from 0 to 1. The field
// holds the falls' wetness when `water_params.origins.z` is 1, even in an
// area whose field draws no water.
fn water_wetness(world: vec3<f32>) -> f32 {
    if water_params.origins.z < 0.5 {
        return 0.0;
    }
    return clamp(water_point(world.xz).wet, 0.0, 1.0);
}

// How much of its dry colour wet ground keeps, and how much of its dry
// roughness, at wetness `wet`: soaked rock keeps 58 % of its colour and 40 %
// of its roughness.
fn water_wet_colour(wet: f32) -> f32 {
    return mix(1.0, 0.58, wet);
}

fn water_wet_roughness(wet: f32) -> f32 {
    return mix(1.0, 0.4, wet);
}
