// Loose sand on floors with a wind vector in game coordinates.
@if(GROUND_LAYERS) import kjk::ground_compose::{ground_value_noise};

@if(GROUND_LAYERS) {
// A bright facet is anchored in each cell. Its intensity varies
// continuously with the viewing direction. Keep the point away from
// cell boundaries and fade it before the pixel spans the cell.
fn sand_facet(p: vec2<f32>, half_way: vec3<f32>, normal: vec3<f32>, dx: vec2<f32>, dy: vec2<f32>) -> f32 {
    let q = p * 57.0;
    let width = max(length(dx), length(dy));
    let id = floor(q);
    let seed = fract(vec3<f32>(id.x, id.y, id.x) * vec3<f32>(0.1031, 0.1030, 0.0973));
    let s = seed + dot(seed, seed.yzx + vec3<f32>(33.33));
    let h = fract((s.xxy + s.yzz) * s.zyx);
    let offset = fract(q) - (vec2<f32>(0.28) + 0.44 * h.xy);
    // Invert the local pixel footprint to keep a facet round in the
    // image even when one side of the pixel covers much more ground.
    let across = dx * 57.0;
    let along = dy * 57.0;
    let det = abs(across.x * along.y - along.x * across.y);
    let delta = vec2<f32>(offset.x * along.y - offset.y * along.x,
                         offset.y * across.x - offset.x * across.y);
    let pixels = length(delta) / max(det, 0.000001);
    let radius = 0.94 + 0.55 * h.y;
    let point = (1.0 - smoothstep(0.13, radius, pixels)) * (1.0 - smoothstep(0.18, 0.28, length(offset)));
    let angle = h.z * 6.2831853;
    let tip = vec3<f32>(cos(angle), 0.0, sin(angle)) * (0.08 + 1.08 * h.y);
    let facet = normalize(normal + tip);
    let flash = smoothstep(0.967, 0.9994, dot(half_way, facet));
    return (0.16 + 0.84 * h.x * h.x) * point * flash * (1.0 - smoothstep(0.0026, 0.0075, width));
}

// Integrate a shallow wind-blown layer between the surface and the
// eye. Each height samples the same gust with a different wind speed.
fn sand_drift(flat_game: vec2<f32>, wind: vec2<f32>, face: vec3<f32>, eye: vec3<f32>, footprint: f32, seconds: f32) -> f32 {
    let flow = normalize(wind);
    let side = vec2<f32>(-flow.y, flow.x);
    let p = vec2<f32>(dot(flat_game, flow), dot(flat_game, side));
    let travel = seconds * length(wind);
    let rise = max(0.09, dot(face, eye));
    let ray = vec2<f32>(eye.x, -eye.z) / rise;
    let across = vec2<f32>(dot(ray, flow), dot(ray, side));
    let gust = ground_value_noise((p - vec2<f32>(travel * 0.32, 0.0)) * vec2<f32>(0.31, 0.51));
    let veil = smoothstep(0.49, 0.80, gust) * smoothstep(0.54, 0.91, face.y);
    if veil < 0.003 { return 0.0; }
    var mass = 0.0;
    for (var i = 0; i < 4; i++) {
        let t = (f32(i) + 0.5) * 0.25;
        let q = p + across * (0.18 * t * t);
        let bend = ground_value_noise(q * vec2<f32>(0.52, 0.81)) - 0.5;
        let surge = vec2<f32>(q.x - travel * 0.46, q.y + 0.34 * bend);
        let clump = ground_value_noise(surge * vec2<f32>(0.83, 6.1));
        let grains = ground_value_noise((surge - vec2<f32>(travel * 0.14, 0.0)) * vec2<f32>(6.5, 24.0));
        let fine = (1.0 - smoothstep(0.01, 0.06, footprint)) * (grains - 0.5);
        mass += (1.0 - t) * smoothstep(0.37, 0.83, clump + 0.47 * fine);
    }
    return min(0.145, veil * mass * (0.052 + 0.006 / rise));
}
}
