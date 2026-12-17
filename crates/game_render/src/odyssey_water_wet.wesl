// Ground that the water system's field holds wet (`kjk_game::water_field`),
// such as the rock and earth round a fall's foot and beside its sheet, which
// the falls' spray keeps soaked (`game_water::fall::Falls::wet_zones`). Wet
// rock and earth are darker and smoother than dry, as the rain's wet ground
// is, by the water map's `[wet]` numbers and an area's over them. In an area
// without water files the field holds no wetness.

import kjk::odyssey_water_field::{water_params, water_point};

// How wet the field holds the ground at `world`, from 0 to 1. The field
// holds the falls' wetness when `water_params.origins.z` is 1, even in an
// area whose field draws no water. Above the height its wetness rises
// from, it tapers to none over the wet ground's `rise_m`, when that is set.
fn water_wetness(world: vec3<f32>) -> f32 {
    if water_params.origins.z < 0.5 {
        return 0.0;
    }
    let p = water_point(world.xz);
    var wet = clamp(p.wet, 0.0, 1.0);
    let rise = water_params.wet.z;
    if rise > 0.0 {
        wet = wet * (1.0 - smoothstep(0.0, rise, world.y - p.wet_base));
    }
    return wet;
}

// How much of its dry colour and of its dry roughness wet ground keeps at
// wetness `wet`, from the area's wet ground numbers (`water_files::Wet`).
fn water_wet_colour(wet: f32) -> f32 {
    return mix(1.0, water_params.wet.x, wet);
}

fn water_wet_roughness(wet: f32) -> f32 {
    return mix(1.0, water_params.wet.y, wet);
}
