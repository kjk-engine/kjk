// Cap LED and floor pulse share the mine's simulation-clock phase.
import bevy_pbr::render::forward_io::VertexOutput;

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let phase = fract(in.color.w);
    let r = length(in.uv);
    if in.color.w >= 2.0 {
        let blink = pow(saturate(0.5 + 0.5 * cos(phase * 12.5663706)), 9.0);
        let lens = 1.0 - smoothstep(0.16, 0.26, r);
        let glow = lens + 0.095 * exp(-6.0 * r * r);
        return vec4<f32>((in.color.rgb + vec3<f32>(0.22 * lens)) * glow * (0.19 + 4.7 * blink), 0.0);
    }
    if in.color.w >= 1.0 {
        if r >= 1.0 { discard; }
        let breath = 0.5 - 0.5 * cos(phase * 6.2831853);
        let front = 0.12 + phase * 1.06;
        let field = 1.0 - smoothstep(front - 0.48, front + 0.29, r);
        let feather = 1.0 - smoothstep(0.22, 1.0, r);
        let pulse = (0.04 + 0.048 * breath) * field * breath * feather;
        return vec4<f32>(in.color.rgb * pulse, 0.0);
    }
    discard;
}
