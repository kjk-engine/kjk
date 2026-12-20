// Loose sand on floors with a wind vector in game coordinates.
@if(GROUND_LAYERS) import kjk::ground_compose::{ground_value_noise};

@if(GROUND_LAYERS) {
fn sand_drift(flat_game: vec2<f32>, wind: vec2<f32>, up: f32, footprint: f32, seconds: f32) -> f32 {
    let flow = normalize(wind);
    let side = vec2<f32>(-flow.y, flow.x);
    let p = vec2<f32>(dot(flat_game, flow), dot(flat_game, side));
    let travel = seconds * length(wind);
    let bend = ground_value_noise(p * vec2<f32>(0.31, 0.64)) - 0.5;
    let gust = ground_value_noise((p - vec2<f32>(travel * 0.52, 0.0)) * vec2<f32>(0.21, 0.68));
    let streak = ground_value_noise(vec2<f32>((p.x - travel * 0.28) * 1.8, (p.y + 0.25 * bend) * 32.0));
    let veil = smoothstep(0.43, 0.87, gust) * smoothstep(0.58, 0.93, up);
    let fine = (1.0 - smoothstep(0.008, 0.045, footprint)) * (streak - 0.5);
    return 1.0 + veil * (0.13 + 0.44 * fine);
}
}
