// Loose sand on floors with a wind vector in game coordinates.
@if(GROUND_LAYERS) import kjk::ground_compose::{ground_value_noise};

@if(GROUND_LAYERS) {
// A bright facet is anchored in each cell. Its intensity varies
// continuously with the viewing direction. Keep the point away from
// cell boundaries and fade it before the pixel spans the cell.
fn sand_facet(p: vec2<f32>, eye: vec3<f32>, width: f32) -> f32 {
    let q = p * 42.0;
    let id = floor(q);
    let seed = fract(vec3<f32>(id.x, id.y, id.x) * vec3<f32>(0.1031, 0.1030, 0.0973));
    let s = seed + dot(seed, seed.yzx + vec3<f32>(33.33));
    let h = fract((s.xxy + s.yzz) * s.zyx);
    let offset = fract(q) - (vec2<f32>(0.28) + 0.44 * h.xy);
    let radius = clamp(width * 42.0, 0.043, 0.22);
    let point = 1.0 - smoothstep(0.18 * radius, radius, length(offset));
    let orientation = vec3<f32>(h.xy * 2.0 - 1.0, 0.64);
    let phase = h.z * 6.2831853 + dot(eye, orientation) * 11.0;
    let flash = smoothstep(0.84, 0.999, cos(phase));
    return point * flash * (1.0 - smoothstep(0.003, 0.009, width));
}

fn sand_drift(flat_game: vec2<f32>, wind: vec2<f32>, up: f32, footprint: f32, seconds: f32) -> f32 {
    let flow = normalize(wind);
    let side = vec2<f32>(-flow.y, flow.x);
    let p = vec2<f32>(dot(flat_game, flow), dot(flat_game, side));
    let travel = seconds * length(wind);
    let bend = ground_value_noise(p * vec2<f32>(0.31, 0.64)) - 0.5;
    let gust = ground_value_noise((p - vec2<f32>(travel * 0.52, 0.0)) * vec2<f32>(0.21, 0.68));
    let streak = ground_value_noise(vec2<f32>((p.x - travel * 0.28) * 4.2, (p.y + 0.49 * bend) * 57.0));
    let eddy = ground_value_noise(vec2<f32>((p.x - travel * 0.21) * 1.4, (p.y + 0.3 * bend) * 5.2));
    let veil = smoothstep(0.43, 0.87, gust) * smoothstep(0.58, 0.93, up);
    let fine = (1.0 - smoothstep(0.004, 0.022, footprint)) * (streak - 0.5);
    return 1.0 + veil * (0.038 + 0.095 * eddy + 0.18 * fine);
}
}
