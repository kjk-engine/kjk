// The turning stencil of the area's first sun (`sky_file::Stencil`): a fan
// that hangs in the sun's way. It is split out of the main surface shader,
// `odyssey.wesl`, which imports it.

import kjk::odyssey_bindings::{PI, lights, probe_list};

// How much of a round-edged shape `inside` metres within its edge covers.
fn stencil_covers(inside: f32, soft: f32) -> f32 {
    return smoothstep(-soft, soft, inside);
}

// The share of the first sun that passes the fan and its round opening on the
// way to `position`. Above the fan it is 1.
fn sun_stencil(position: vec3<f32>) -> f32 {
    let at = lights.stencil_at;
    let blade = lights.stencil_blade;
    let hub = lights.stencil_hub;
    let way = probe_list.sun_way.xyz;
    let below = (at.y - position.y) / max(way.y, 0.1);
    if blade.x < 0.5 || below <= 0.0 {
        return 1.0;
    }
    let from_axis = position.xz + way.xz * below - at.xz;
    let radius = length(from_axis);
    let soft = max(hub.w * below, 0.005);
    // The top of the shaft hangs higher than the fan, so its edge is softer.
    let rim = 2.0 * soft;
    if radius > hub.z + rim {
        return 0.0;
    }
    // The nearest blade, turned to lie along x.
    let sector = 2.0 * PI / blade.x;
    let turned = atan2(from_axis.y, from_axis.x) - at.w;
    let angle = turned - sector * round(turned / sector);
    let along = radius * cos(angle);
    let half_width = mix(blade.z, blade.w, saturate((along - hub.x) / (hub.y - hub.x)));
    let in_blade = stencil_covers(half_width - radius * abs(sin(angle)), soft) * stencil_covers(blade.y - along, soft);
    let blocked = max(in_blade, stencil_covers(hub.x - radius, soft));
    return (1.0 - blocked) * stencil_covers(hub.z - radius, rim);
}
