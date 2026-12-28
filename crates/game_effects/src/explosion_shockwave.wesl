// Transmissive3d. Air moves one achromatic sample of the opaque scene.
// Only the solid facets of CryoBan absorb light selectively.
import bevy_pbr::render::forward_io::VertexOutput;
import bevy_pbr::render::mesh_view_bindings::view;
import kjk::screen_copy::{on_frame, frame_at};

fn grain(p: vec3<f32>) -> f32 {
    let v = fract(p * vec3<f32>(0.1031, 0.1030, 0.0973));
    let q = v + dot(v, v.yxz + 33.33);
    return fract((q.x + q.y) * q.z);
}

fn value(p: vec3<f32>) -> f32 {
    let b = floor(p);
    let f = smoothstep(vec3<f32>(0.0), vec3<f32>(1.0), fract(p));
    let x = vec3<f32>(1.0, 0.0, 0.0);
    let y = x.yxz;
    let z = x.yzx;
    let lo = mix(mix(grain(b), grain(b + x), f.x), mix(grain(b + y), grain(b + x + y), f.x), f.y);
    let hi = mix(mix(grain(b + z), grain(b + x + z), f.x), mix(grain(b + y + z), grain(b + x + y + z), f.x), f.y);
    return mix(lo, hi, f.z);
}

// Light on the floor from a core just above it, in rays of uneven length as
// smoke and debris let it through. It multiplies the drawn floor.
fn floor_light(p: vec2<f32>, r: f32) -> vec2<f32> {
    let dir = p / max(r, 1e-4);
    let wide = value(vec3<f32>(dir * 2.6 + 9.0, 1.7));
    let fine = value(vec3<f32>(dir * 7.0 + 31.0, 4.2));
    let hair = value(vec3<f32>(dir * 23.0 + 5.0, 8.1 + r));
    let ray = pow(saturate(0.55 * wide + 0.45 * fine), 3.0) * (0.75 + 0.5 * hair);
    let pool = exp(-15.0 * r * r);
    let far = (1.0 - r) * (1.0 - r);
    return vec2<f32>(1.5 * pool + 2.1 * ray * far * (1.0 - 0.6 * pool) + 0.1 * far, pool);
}

fn glare(in: VertexOutput, uv: vec2<f32>) -> vec4<f32> {
    let r = length(in.uv);
    if r >= 1.0 { discard; }
    let lit = floor_light(in.uv, r);
    let light = lit.x;
    let pool = lit.y;
    let scene = frame_at(uv).rgb;
    return vec4<f32>(scene * (1.0 + in.color.rgb * light) + in.color.rgb * 0.012 * pool * pool, 1.0);
}

// A floor hot enough to glow. Only its temperature varies, slowly and without
// any pattern, so the floor's own texture stays the finest detail in it.
fn heat_circle(in: VertexOutput, uv: vec2<f32>) -> vec4<f32> {
    let r = length(in.uv);
    if r >= 1.0 { discard; }
    let uneven = value(vec3<f32>(in.uv / max(r, 1e-4) * 3.1 + 17.0, 2.0)) - 0.5;
    let fine = value(vec3<f32>(in.uv * 12.0 + 5.0, 6.0)) - 0.5;
    // The blast ends at 0.55 of the quad.
    let out = max(r * (1.0 + 0.16 * uneven) + 0.02 * fine, 0.0) / 0.55;
    let x = saturate(in.color.g - 1.05 * out * out * out) * smoothstep(1.3, 0.8, out);
    let gold = mix(vec3<f32>(1.0, 0.45, 0.05), vec3<f32>(1.0, 0.64, 0.15), smoothstep(0.1, 0.6, x));
    let hue = mix(gold, vec3<f32>(1.0, 0.9, 0.64), smoothstep(0.72, 1.0, x));
    // Hot air over it bends what is seen through it.
    let t = in.color.b;
    let q = vec3<f32>(in.uv * 26.0, t * 7.0);
    let haze = vec2<f32>(value(q), value(q.yxz + 9.0)) - 0.5;
    let scene = frame_at(uv + haze * 0.006 * smoothstep(0.0, 0.5, x)).rgb;
    let rays = vec3<f32>(1.0, 0.66, 0.2) * in.color.r * floor_light(in.uv, r).x;
    return vec4<f32>(scene * (1.0 + rays + hue * 16.0 * x * x) + hue * 0.55 * x * x * x, 1.0);
}

// A bead of clear liquid: the room upside down in it, a dark rim, one sharp
// highlight and a breath of fog.
fn bead(in: VertexOutput, uv: vec2<f32>, aspect: vec2<f32>) -> vec4<f32> {
    let p = in.uv;
    let r2 = dot(p, p);
    if r2 >= 1.0 { discard; }
    let z = sqrt(1.0 - r2);
    let fill = 2.0 * fract(in.color.w);
    let key = (view.view_from_world * vec4<f32>(normalize(in.color.rgb), 0.0)).xyz;
    let n = vec3<f32>(p, z);
    let through = frame_at(uv - p * aspect * 0.022).rgb;
    let spec = pow(saturate(dot(reflect(vec3<f32>(0.0, 0.0, -1.0), n), key)), 40.0);
    let rim = pow(1.0 - z, 3.0);
    let sky = saturate(0.5 + 0.5 * p.y);
    let rgb = through * (1.0 - 0.45 * rim) + vec3<f32>(0.8, 0.9, 1.0) * fill * (0.1 * sky + 0.3 * rim * sky + 2.4 * spec);
    return vec4<f32>(rgb, 1.0 - smoothstep(0.8, 1.0, r2));
}

fn ice(in: VertexOutput, uv: vec2<f32>, n: vec3<f32>, eye: vec3<f32>,
       aspect: vec2<f32>, age: f32, kind: i32) -> vec4<f32> {
    let depth = in.uv.x;
    let mu = saturate(dot(n, eye));
    if mu <= 0.0 || depth < 0.0004 { discard; }
    let sheet = kind == 6;
    let key = normalize(in.color.rgb);
    let fill = in.uv.y;
    let bent = refract(-eye, n, 1.0 / 1.31);
    let path = min(0.39, depth / max(0.56, -dot(bent, n)));
    let p = in.world_position.xyz;
    let frost = grain(floor(p * 192.0));
    let speck = grain(floor(p * 58.0));
    let delta = (view.view_from_world * vec4<f32>(bent + eye, 0.0)).xy;
    let offset = delta * aspect * (path * 0.19 + 0.002 * frost);
    let glass = frame_at(uv + offset).rgb;

    // Cloudy pockets sit below the surface. Fractures follow the seams
    // between neighbouring grains of ice, independently of mesh edges.
    let inside = p + bent * path * 0.33;
    let q = (inside.xz + inside.y * vec2<f32>(0.61, -0.84)) * 2.45;
    let cell = floor(q);
    let f = smoothstep(vec2<f32>(0.0), vec2<f32>(1.0), fract(q));
    let a = mix(grain(vec3<f32>(cell, 0.3)), grain(vec3<f32>(cell + vec2<f32>(1.0, 0.0), 0.3)), f.x);
    let b = mix(grain(vec3<f32>(cell + vec2<f32>(0.0, 1.0), 0.3)), grain(vec3<f32>(cell + 1.0, 0.3)), f.x);
    let pockets = mix(a, b, f.y);
    let air = smoothstep(0.42, 0.83, pockets + 0.16 * (speck - 0.5));
    var nearest = 5.0;
    var second = 5.0;
    let grid = q * 1.37 + 0.23 * pockets + 0.023 * speck;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let at = floor(grid) + vec2<f32>(f32(x), f32(y));
            let jitter = vec2<f32>(grain(vec3<f32>(at, 1.7)), grain(vec3<f32>(at, 3.8)));
            let d = at + 0.1 + 0.8 * jitter - grid;
            let d2 = dot(d, d);
            second = min(second, max(nearest, d2));
            nearest = min(nearest, d2);
        }
    }
    let crack = (1.0 - smoothstep(0.0, 0.043, second - nearest)) * smoothstep(0.21, 0.64, pockets);
    let rim = select(0.0, 1.0 - smoothstep(0.003, 0.018, depth), sheet);
    // What is still liquid is clear.
    let frozen = select(1.0, 0.18 + 0.82 * smoothstep(0.1, 0.4, age), sheet);
    let snow = frozen * saturate(0.08 + air * 0.56 + crack * 0.66 + rim * (0.26 + 0.47 * frost));
    let scattered = mix(glass, frame_at(uv - offset * 0.47).rgb, 0.36 * snow);
    let transmitted = scattered * exp(-vec3<f32>(1.05, 0.59, 0.51) * path);

    // Keep even the grazing reflection and sharp highlights tied to the room.
    let reflection = reflect(-eye, n);
    let fresnel = 0.018 + 0.982 * pow(1.0 - mu, 5.0);
    let glint = pow(saturate(dot(reflection, key)), 230.0) * (1.0 - 0.89 * snow);
    let light = fill * (0.34 + 0.66 * smoothstep(0.0, 0.23, max(glass.r, max(glass.g, glass.b))));
    let diffuse = 0.21 + 0.65 * saturate(dot(key, n));
    let rime = vec3<f32>(0.95, 0.98, 1.0) * light * diffuse * (0.87 + 0.23 * frost);
    let body = mix(transmitted, rime, snow);
    let reflected = vec3<f32>(light * (0.14 + 0.49 * saturate(reflection.y)));
    let rgb = mix(body, reflected, fresnel) + vec3<f32>(glint * light * 1.8);
    let cover = smoothstep(0.0005, 0.008 + 0.004 * speck, depth);
    let fade = select(1.0, 1.0 - smoothstep(0.72, 1.0, age), kind == 4);
    return vec4<f32>(rgb, 0.94 * cover * fade);
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let n = normalize(in.world_normal);
    let eye = normalize(view.world_position - in.world_position.xyz);
    let kind = i32(floor(in.color.w));
    let age = fract(in.color.w);
    let size = view.main_pass_viewport.zw;
    let aspect = vec2<f32>(size.y / size.x, -1.0);
    let uv = on_frame(in.position.xy);
    if kind == 7 { return glare(in, uv); }
    if kind == 9 { return heat_circle(in, uv); }
    if kind == 8 { return bead(in, uv, aspect); }
    if kind == 6 {
        // Boiling liquid first, which sloshes, settles and freezes.
        let wet = 1.0 - smoothstep(0.12, 0.42, age);
        let q = in.world_position.xyz * 5.5;
        let slosh = vec2<f32>(value(q + vec3<f32>(age * 34.0, 0.0, 0.0)), value(q.zxy + vec3<f32>(0.0, age * 29.0, 4.0))) - 0.5;
        let boil = vec2<f32>(value(q * 5.0 + vec3<f32>(0.0, age * 90.0, 0.0)), value(q.zxy * 5.0 - vec3<f32>(age * 80.0, 0.0, 0.0))) - 0.5;
        let ripple = (slosh * 0.75 + boil * 0.35) * wet;
        return ice(in, uv, normalize(n + vec3<f32>(ripple.x, 0.0, ripple.y)), eye, aspect, age, kind);
    }
    if kind >= 4 { return ice(in, uv, n, eye, aspect, age, kind); }
    let fade = 1.0 - smoothstep(0.23, 1.0, age);
    let dir = (view.view_from_world * vec4<f32>(n, 0.0)).xy * aspect;
    if kind == 1 {
        // Compressed air: a soft band of mist with fine fibres that point inwards,
        // like the original's ring. It has no outline, because temporal
        // anti-aliasing holds on to thin edges long after they have passed.
        let around = vec2<f32>(cos(in.uv.y), sin(in.uv.y));
        let x = in.uv.x;
        let seed = in.color.x;
        let coarse = value(vec3<f32>(around * 2.9, seed + age * 0.8));
        let swell = value(vec3<f32>(around * 9.0, seed * 1.7 + age * 2.0));
        let fibre = 0.55 * value(vec3<f32>(around * 40.0, seed + x * 2.4))
                  + 0.45 * value(vec3<f32>(around * 105.0, seed * 2.0 + x * 3.6));
        let front = 0.92 - 0.13 * coarse - 0.06 * swell;
        let inner = front - 0.25 - 0.4 * fibre;
        let band = smoothstep(inner, front, x) * (1.0 - smoothstep(front - 0.02, front + 0.08, x));
        // Some stretches are thick and others almost clear.
        let body = band * band * (0.4 + 0.8 * fibre) * smoothstep(0.12, 0.75, 0.6 * coarse + 0.4 * swell);
        let gone = (1.0 - age) * smoothstep(0.0, 0.08, age);
        let scene = frame_at(uv + dir * 0.03 * body * gone).rgb;
        let tint = mix(vec3<f32>(0.5, 0.74, 1.0), vec3<f32>(1.0), smoothstep(0.62, 0.8, in.color.z));
        // Most of it is light on the floor behind, so the floor's texture stays.
        return vec4<f32>(scene * (1.0 + 7.0 * tint * body * gone) + tint * 0.085 * body * gone,
                         saturate(body * 5.0) * smoothstep(0.0, 0.3, 1.0 - age));
    }
    let mu = dot(eye, n);
    if mu <= 0.0 { discard; }
    if kind == 2 || kind == 3 {
        let bend = select(-0.039, 0.027, kind == 3) * mu * mu;
        return vec4<f32>(frame_at(uv + dir * bend * fade).rgb, fade);
    }
    let eddy = sin(n.x * 24.0 + n.z * 12.0 + age * 7.0) * cos(n.y * 19.0);
    let front = mu - 0.28 + eddy * 0.071;
    let compression = exp(-37.0 * front * front);
    let shift = dir * (0.063 * front * compression * fade * in.color.y);
    let vapour = 0.048 * compression * in.color.y * (1.0 - smoothstep(0.0, 0.09 * in.color.y, in.color.x));
    let scene = frame_at(uv + shift).rgb;
    return vec4<f32>(mix(scene, vec3<f32>(0.48), vapour), fade * compression);
}
