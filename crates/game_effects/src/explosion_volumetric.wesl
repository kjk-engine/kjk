// Linear HDR, premultiplied. Pure light leaves destination colour intact.
// The integer part of vertex alpha is Look in explosion_fx.rs, the rest age.
import bevy_pbr::render::forward_io::VertexOutput;
import bevy_pbr::render::mesh_view_bindings::view;
@if(DEPTH_PREPASS) import bevy_pbr::render::mesh_view_bindings::depth_prepass_texture;
@if(DEPTH_PREPASS) import kjk::odyssey_helpers::view_distance;

// The simulated sheets (explosion_sheets.rs), a layer each.
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var sheets: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var sheet_sampler: sampler;
const SHEET_FIREBALL_FIRE: i32 = 0;
const SHEET_FIREBALL_SMOKE: i32 = 1;
const SHEET_BURST: i32 = 2;
const SHEET_PUFF: i32 = 3;
// The light that the value 1 stands for in a fire layer.
const FIRE_PEAK: f32 = 24.0;

fn hash3(p: vec3<f32>) -> f32 {
    let v = fract(p * vec3<f32>(0.1031, 0.1030, 0.0973));
    let q = v + dot(v, v.yxz + 33.33);
    return fract((q.x + q.y) * q.z);
}

// Interpolate slices of a 3D value field. Four corners per slice.
fn noise(p: vec3<f32>) -> f32 {
    let b = floor(p);
    let f = fract(p);
    let t = f * f * (3.0 - 2.0 * f);
    let x = vec3<f32>(1.0, 0.0, 0.0);
    let y = x.yxz;
    let z = x.yzx;
    let lo = mix(mix(hash3(b), hash3(b+x), t.x), mix(hash3(b+y), hash3(b+x+y), t.x), t.y);
    let hi = mix(mix(hash3(b+z), hash3(b+x+z), t.x), mix(hash3(b+y+z), hash3(b+x+y+z), t.x), t.y);
    return mix(lo, hi, t.z);
}

fn fbm(p: vec3<f32>) -> f32 {
    return 0.58 * noise(p) + 0.29 * noise(p.yzx * 2.13 + 4.7) + 0.13 * noise(p.zxy * 4.35);
}

fn scene_depth(position: vec4<f32>) -> f32 {
@if(DEPTH_PREPASS) {
    let last = vec2<i32>(textureDimensions(depth_prepass_texture)) - 1;
    let tap = clamp(vec2<i32>(position.xy), vec2<i32>(0), last);
    let z = textureLoad(depth_prepass_texture, tap, 0i);
    if z > 1e-6 { return view_distance(z); }
}
    return 100000.0;
}

fn soft_intersection(position: vec4<f32>) -> f32 {
    return smoothstep(0.0, 0.19, scene_depth(position) - 1.0 / max(position.w, 1e-6));
}

// Inverted Worley distance. Bounded jitter lets us visit just the eight
// cells meeting at the nearest lattice vertex.
fn billow(p: vec3<f32>) -> f32 {
    let base = floor(p + 0.5);
    var nearest = 1.0;
    for (var i = 0; i < 8; i++) {
        let corner = vec3<f32>(f32(i & 1), f32((i >> 1) & 1), f32(i >> 2));
        let cell = base - corner;
        let h = hash3(cell);
        let seed = fract(vec3<f32>(1.0, 13.41, 47.31) * h);
        let d = cell + 0.25 + 0.5 * seed - p;
        nearest = min(nearest, dot(d, d));
    }
    return 1.0 - smoothstep(0.025, 0.61, nearest);
}

fn soot_light(q: vec3<f32>, field: vec3<f32>, key: vec3<f32>) -> f32 {
    // Two coarser taps back toward the dominant lamp. Absorption along
    // this path is independent of the extinction along the camera ray.
    var tau = 0.0;
    for (var j = 1; j <= 2; j++) {
        let s = f32(j) * 0.245;
        let at = q + key * s;
        let d = 0.73 - dot(at, at) + 0.96 * (noise(field + key * s * 3.2) - 0.5);
        tau += smoothstep(-0.15, 0.38, d);
    }
    return exp(-1.16 * tau) * saturate(0.73 + 0.39 * q.y + 0.31 * dot(q, key));
}

fn combustion(temp: f32) -> vec3<f32> {
    let ember = vec3<f32>(0.91, 0.089, 0.008);
    let gold = vec3<f32>(4.8, 1.32, 0.151);
    let white = vec3<f32>(9.4, 7.3, 4.6);
    let flame = mix(ember, gold, smoothstep(0.16, 0.68, temp));
    return mix(flame, white, smoothstep(0.68, 1.13, temp)) * smoothstep(0.0, 0.34, temp);
}

// The mesh supplies the world centre, two radii and direction of the key
// light. Solve the ellipsoid intersection in unit space. Clip the *exit*
// against opaque depth so the view still works from inside the gas.
fn plume(in: VertexOutput, kind: i32, age: f32) -> vec4<f32> {
    let radii = max(in.uv.xyx, vec3<f32>(0.001));
    let ray = normalize(in.world_position.xyz - view.world_position);
    let ro = (view.world_position - in.color.rgb) / radii;
    let rd = ray / radii;
    let inv_a = 1.0 / dot(rd, rd);
    let middle = -dot(ro, rd) * inv_a;
    let closest = ro + rd * middle;
    let d2 = 1.0 - dot(closest, closest);
    if d2 <= 0.0 { discard; }
    let half_chord = sqrt(d2 * inv_a);
    let cos_view = max(0.001, -(view.view_from_world * vec4<f32>(ray, 0.0)).z);
    let entry = max(0.0, middle - half_chord);
    let exit_depth = min(middle + half_chord, scene_depth(in.position) / cos_view);
    let span = exit_depth - entry;
    if span <= 0.0 { discard; }

    let mist = kind == 25;
    let organic = kind == 26 || kind == 27;
    let oil = kind == 23;
    let key = normalize(in.world_normal / radii);
    let time = age * 3.9;
    let drift = in.color.rgb * 0.46 + vec3<f32>(time * 0.22, -time, 0.0);
    let spin = closest * 2.2 + drift;
    let curl = vec3<f32>(noise(spin), noise(spin.yzx + 5.3), noise(spin.zxy - 3.2)) - 0.5;
    let steps = 8;
    let step_len = span / f32(steps);
    let step_mass = step_len * length(rd);
    let jitter = 0.33 + 0.34 * hash3(vec3<f32>(floor(in.position.xy), 1.0));
    var trans = 1.0;
    var scatter = vec3<f32>(0.0);
    var albedo = select(vec3<f32>(0.148, 0.144, 0.14), vec3<f32>(0.084, 0.079, 0.076), oil);
    if mist { albedo = vec3<f32>(0.46, 0.49, 0.51); }
    if kind == 24 { albedo = vec3<f32>(0.25, 0.217, 0.188); }
    if organic { albedo = select(vec3<f32>(0.17, 0.086, 0.036), vec3<f32>(0.091, 0.108, 0.046), kind == 27); }
    var extinction = select(4.7, 1.06, organic);
    if mist { extinction = 0.57; }
    let cooling = age * 6.4;
    let erosion = select(0.0, smoothstep(0.18, 0.96, age), mist);

    for (var i = 0; i < steps; i++) {
        let q = ro + rd * (entry + (f32(i) + jitter) * step_len);
        let radial = 1.0 - dot(q, q);
        let field = q * 3.2 + drift + cross(curl, q) * 1.37 + curl * 0.84;
        let coarse = noise(field);
        let detail = noise(field.yzx * 3.86 + time * 0.53);
        let cells = billow(field * 1.19 + 0.41 * (detail - 0.5));
        let shape = 0.42 * coarse + 0.36 * cells + 0.22 * detail;
        let eroded = radial + (shape - 0.59) * 1.68 - erosion * (1.32 - coarse);
        let density = smoothstep(0.13, 0.61, eroded)
                    * smoothstep(0.0, 0.21, radial);
        if density < 0.006 { continue; }
        let direct = soot_light(q, field, key);
        var source = albedo * (0.12 + 0.88 * direct);
        if oil {
            // The core and the carbon envelope share a density field.
            // Thicker outer curls cool first and obscure the flame inside.
            let temp = 1.17 * radial + (coarse - 0.5) * 0.65 + 0.24 * detail
                     - 0.38 * cells - cooling;
            source += combustion(temp);
            source += vec3<f32>(0.53, 0.112, 0.017) * radial * exp(-4.3 * cooling) * (1.0 - direct);
        }
        let optical = density * step_mass * extinction;
        let opacity = 1.0 - exp(-optical);
        scatter += source * opacity * trans;
        trans *= 1.0 - opacity;
        if trans < 0.012 { break; }
    }
    let start = select(0.52, 0.29, mist);
    let end = select(1.0, 0.86, oil);
    let fade = (1.0 - smoothstep(start, end, age)) * smoothstep(0.0, 0.09, span);
    return vec4<f32>(scatter, 1.0 - trans) * fade;
}

// Gas so hot that it only shines: thick and white in the middle, thin and
// coloured where it frays into the air. `lobe` geometry, as for `plume`.
fn ionised(in: VertexOutput, age: f32) -> vec4<f32> {
@if(VERTEX_UVS_B) let strength_hue = in.uv_b;
@if(!VERTEX_UVS_B) let strength_hue = vec2<f32>(0.0);
    let radii = max(in.uv.xyx, vec3<f32>(0.001));
    let ray = normalize(in.world_position.xyz - view.world_position);
    let ro = (view.world_position - in.color.rgb) / radii;
    let rd = ray / radii;
    let inv_a = 1.0 / dot(rd, rd);
    let middle = -dot(ro, rd) * inv_a;
    let closest = ro + rd * middle;
    let d2 = 1.0 - dot(closest, closest);
    if d2 <= 0.0 { discard; }
    let half_chord = sqrt(d2 * inv_a);
    let cos_view = max(0.001, -(view.view_from_world * vec4<f32>(ray, 0.0)).z);
    let entry = max(0.0, middle - half_chord);
    let span = min(middle + half_chord, scene_depth(in.position) / cos_view) - entry;
    if span <= 0.0 { discard; }
    let step_len = span / 10.0;
    let jitter = hash3(vec3<f32>(floor(in.position.xy), 1.0));
    let drift = in.color.rgb * 0.46 + vec3<f32>(0.0, -age * 2.6, 0.0);
    var sum = 0.0;
    for (var i = 0; i < 10; i++) {
        let q = ro + rd * (entry + (f32(i) + jitter) * step_len);
        let r = length(q);
        let out = q / max(r, 0.01);
        // Drawn out along the way it flew, so its rim is frayed and not round.
        let coarse = noise(q * 2.3 + drift);
        let wisps = noise(out * 7.0 + drift + vec3<f32>(0.0, 0.0, r * 1.7 - age * 5.0));
        let rim = r + 0.62 * (coarse - 0.35) + 0.34 * (wisps - 0.4);
        let body = 1.0 - smoothstep(0.12, 0.98, rim);
        sum += body * (0.3 + 1.2 * wisps) * (1.0 - smoothstep(0.72, 1.0, r));
    }
    let glow = sum * step_len * length(rd) * strength_hue.x;
    let rim = mix(vec3<f32>(1.0, 0.5, 0.07), vec3<f32>(0.2, 0.47, 1.0), strength_hue.y);
    let core = mix(vec3<f32>(1.0, 0.9, 0.62), vec3<f32>(0.8, 0.91, 1.0), strength_hue.y);
    let rgb = mix(rim, core, smoothstep(0.25, 1.8, glow)) * (glow + 0.8 * glow * glow);
    let near = smoothstep(0.1, 1.2, middle);
    // Dense plasma also hides a part of what stands behind it.
    return vec4<f32>(rgb, 0.5 * saturate(0.4 * glow)) * near;
}

// Scattered radial carbon, rime, wet residue and polymer.
fn surface(p: vec2<f32>, tint: vec3<f32>, kind: i32, age: f32, eye: vec3<f32>) -> vec4<f32> {
    let radius = length(p);
    let dir = p / max(0.001, radius);
    let grain = fbm(vec3<f32>(p * 7.3, 4.0));
    let grit = noise(vec3<f32>(p * 102.0, 0.3));
    let r = radius + 0.47 * (grain - 0.5) + 0.084 * (grit - 0.5);
    let fade = (1.0 - smoothstep(0.68, 1.0, age)) * (1.0 - smoothstep(0.9, 1.0, radius));
    let streaks = fbm(vec3<f32>(dir * 21.0, radius * 2.2));
    let rays = smoothstep(0.37, 0.79, streaks);
    var alpha = 1.0 - smoothstep(0.18, 0.74, r - rays * 0.29);
    var rgb = vec3<f32>(0.0032, 0.003, 0.0029) * (0.46 + grain + 0.44 * grit);
    if kind == 12 {
        // The fire hides the burn until it goes out.
        alpha *= (0.72 + 0.26 * grit) * smoothstep(0.004, 0.04, age);
    } else {
        let normal = normalize(vec3<f32>(grain - 0.5, 1.0, grit - 0.5));
        let spec = pow(saturate(dot(reflect(-eye, normal), normalize(vec3<f32>(0.42, 0.81, -0.3)))), 81.0);
        let wet = fbm(vec3<f32>(p * 10.1, 1.7));
        if kind == 14 {
            // Fine hoarfrost catches on the deck in the gaps between ice plates.
            let spread = min(1.0, age * 9.5);
            let edge = radius + 0.29 * (grain - 0.5) + 0.063 * (grit - 0.5);
            let thaw = smoothstep(0.51, 0.96, age);
            let rim = smoothstep(0.36, 0.7, wet * 0.64 + grit * 0.36 - thaw * 0.47);
            alpha = (1.0 - smoothstep(0.77, 0.98, edge + thaw * 0.29)) * rim * 0.29
                    * smoothstep(edge - 0.04, edge + 0.08, spread);
            rgb = tint * (0.53 + 0.37 * grit);
        } else if kind == 15 {
            alpha = smoothstep(0.27, 0.62, 1.0 - r + (wet - 0.5) * 1.04) * 0.53;
            rgb = tint * (0.54 + 0.56 * wet) + vec3<f32>(spec * 0.079);
        } else {
            alpha = smoothstep(0.35, 0.56, 1.0 - r + (wet - 0.5) * 1.48 + 0.18 * rays) * 0.88;
            rgb = tint * (0.41 + 0.48 * grain + 0.27 * grit) + vec3<f32>(spec * 0.19);
        }
    }
    alpha *= fade;
    return vec4<f32>(rgb * alpha, alpha);
}

// Two frames of a sheet blended. Gradients are taken before the jump to the
// frame's own tile, or its edges would read the smallest level.
fn sheet(layer: i32, uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>, frame: f32, loops: bool) -> vec4<f32> {
    let first = i32(floor(frame));
    var second = min(first + 1, 63);
    if loops { second = (first + 1) % 64; }
    // Half a texel of the smallest level keeps out of the next tile.
    let inside = clamp(uv, vec2<f32>(0.016), vec2<f32>(0.984));
    let a = (vec2<f32>(f32(first % 8), f32(first / 8)) + inside) / 8.0;
    let b = (vec2<f32>(f32(second % 8), f32(second / 8)) + inside) / 8.0;
    return mix(textureSampleGrad(sheets, sheet_sampler, a, layer, dx / 8.0, dy / 8.0),
               textureSampleGrad(sheets, sheet_sampler, b, layer, dx / 8.0, dy / 8.0), fract(frame));
}

// A lit sprite. Smoke is lit from the side its key light stands on, through
// the simulated shadowing, however the sprite is turned or mirrored.
fn sprite(in: VertexOutput, kind: i32, age: f32) -> vec4<f32> {
    let uv = vec2<f32>(0.5 + 0.5 * in.uv.x, 0.5 - 0.5 * in.uv.y);
    let dx = dpdx(uv);
    let dy = dpdy(uv);
    let turn_x = normalize(vec2<f32>(dx.x, -dy.x) + vec2<f32>(1e-7, 0.0));
    let turn_y = normalize(-vec2<f32>(dx.y, -dy.y) + vec2<f32>(0.0, 1e-7));
    let key = (view.view_from_world * vec4<f32>(normalize(in.world_normal), 0.0)).xyz;
    let side = dot(key.xy, turn_x);
    let above = dot(key.xy, turn_y);
@if(VERTEX_UVS_B) let opacity_depth = in.uv_b;
@if(!VERTEX_UVS_B) let opacity_depth = vec2<f32>(1.0, 0.3);
    // The sprite is drawn at the smoke's near side. What stands within the
    // smoke's depth is covered by the smoke in front of it alone.
    let room = scene_depth(in.position) - 1.0 / max(in.position.w, 1e-6);
    let through = saturate(room / max(2.0 * opacity_depth.y, 0.02));
    let near = smoothstep(0.1, 0.9, 1.0 / max(in.position.w, 1e-6));
    let shown = opacity_depth.x * through * near;
    let frame = age * 63.0;
    let edge = smoothstep(0.0, 0.05, min(min(uv.x, 1.0 - uv.x), min(uv.y, 1.0 - uv.y)));

    var fire = vec3<f32>(0.0);
    var lit = vec4<f32>(0.0);
    if kind == 38 {
        // The same fire hotter than flame: one colour, and white in the thick of it.
        let f = sheet(SHEET_FIREBALL_FIRE, uv, dx, dy, frame, false).rgb;
        let heat = dot(f * f, vec3<f32>(0.45, 0.42, 0.13));
        // What has cooled is orange first, never grey.
        let white = saturate(1.4 * in.color.b / max(in.color.r, 0.01));
        // An electric arc is blue instead.
        let arc = smoothstep(1.05, 1.4, in.color.b / max(in.color.r, 0.01));
        let ember = mix(vec3<f32>(1.0, 0.42, 0.1), vec3<f32>(1.0, 0.7, 0.42), white);
        let cool = mix(ember, vec3<f32>(0.4, 0.66, 1.0), arc);
        let hue = in.color.rgb * mix(cool, vec3<f32>(1.0), smoothstep(0.01, 0.3 - 0.18 * white, heat));
        let glow = hue * (sqrt(heat) * 2.2 + heat * FIRE_PEAK * 0.6);
        let core = vec3<f32>(dot(in.color.rgb, vec3<f32>(0.33))) * heat * heat * FIRE_PEAK;
        return vec4<f32>(glow + core, saturate(heat * 2.0 * in.color.r)) * shown * edge;
    }
    if kind == 34 {
        let f = sheet(SHEET_FIREBALL_FIRE, uv, dx, dy, frame, false).rgb;
        fire = f * f * FIRE_PEAK;
        lit = sheet(SHEET_FIREBALL_SMOKE, uv, dx, dy, frame, false);
    } else if kind == 39 {
        lit = sheet(SHEET_FIREBALL_SMOKE, uv, dx, dy, frame, false);
    } else if kind == 35 {
        lit = sheet(SHEET_BURST, uv, dx, dy, frame, false);
    } else {
        lit = sheet(SHEET_PUFF, uv, dx, dy, age * 64.0, true);
    }
    let around = (lit.r + lit.g + lit.b) / 3.0;
    let direct = max(side, 0.0) * lit.r + max(-side, 0.0) * lit.g + max(above, 0.0) * lit.b
               + max(key.z, 0.0) * 0.5 * (lit.r + lit.g);
    let smoke = in.color.rgb * (0.27 * mix(around, lit.b, 0.35) + 1.3 * direct);
    return vec4<f32>(fire + smoke, lit.a) * shown * edge;
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let p = in.uv;
    let kind = i32(floor(in.color.w));
    let age = fract(in.color.w);
    if kind >= 34 && kind <= 39 { return sprite(in, kind, age); }
    if kind == 40 { return ionised(in, age); }
    if kind >= 23 && kind <= 27 {
        return plume(in, kind, age);
    }
    let tint = in.color.rgb;
    let r2 = dot(p, p);
    let fade = 1.0 - age;
    let a = abs(p);
    let eye = normalize(view.world_position - in.world_position.xyz);
    if kind == 29 {
        let n = normalize(in.world_normal);
        let hot = tint * (0.57 + 0.43 * abs(dot(n, eye))) * fade;
        let alpha = 1.0 - smoothstep(0.7, 1.0, age);
        return vec4<f32>((hot + vec3<f32>(0.038, 0.021, 0.01)) * alpha, alpha);
    }
    if kind == 10 || kind == 19 {
        let n = normalize(in.world_normal);
        let key = normalize(vec3<f32>(0.47, 0.85, -0.3));
        let spec = pow(saturate(dot(reflect(-eye, n), key)), 47.0);
        let diffuse = 0.19 + 0.74 * max(0.0, dot(n, key));
        let grain = noise(in.world_position.xyz * 97.0);
        let rgb = tint * diffuse * (0.73 + 0.54 * grain) + vec3<f32>(spec * select(0.02, 0.53, kind == 19));
        let alpha = 1.0 - smoothstep(0.79, 1.0, age);
        return vec4<f32>(rgb * alpha, alpha);
    }
    if kind == 12 || kind == 14 || kind == 15 || kind == 21 {
        if r2 > 1.0 { discard; }
        return surface(p, tint, kind, age, eye);
    }
    if kind == 7 || kind == 18 || kind == 20 {
        if kind == 20 {
            let fibre = noise(vec3<f32>(p.x * 2.7, p.y * 19.0, 1.0));
            let alpha = fade * (1.0 - smoothstep(0.19, 0.42 + fibre * 0.49, a.y));
            let sheen = exp(-91.0 * (p.y - 0.22) * (p.y - 0.22));
            return vec4<f32>((tint * (0.34 + 0.59 * fibre) + vec3<f32>(sheen * 0.07)) * alpha, alpha);
        }
        let beam = kind == 18;
        let core = exp(-a.y * a.y * select(54.0, 15.0, beam));
        let halo = exp(-a.y * a.y * 4.8);
        let taper = select(1.0, 0.5 + 0.5 * p.x, kind == 7);
        let corona = select(0.26, 1.8, beam);
        let rgb = tint * (halo * corona + core) + vec3<f32>(core * select(2.4, 9.0, beam));
        return vec4<f32>(rgb * taper * fade, 0.0);
    }
    if r2 >= 1.0 { discard; }
    if kind == 6 {
        let dust = fbm(vec3<f32>(p * 4.2, age * 2.3));
        let alpha = dust * fade * (1.0 - r2) * soft_intersection(in.position);
        return vec4<f32>(tint * alpha * (0.58 + dust), alpha);
    }
    if kind == 11 {
        let z = sqrt(max(0.0, 1.0 - r2));
        let spec = pow(saturate(dot(vec3<f32>(p, z), vec3<f32>(-0.39, 0.42, 0.82))), 34.0);
        let grain = noise(vec3<f32>(p * 6.0, 0.4));
        let alpha = smoothstep(0.11, 0.45, z + grain * 0.22) * (1.0 - smoothstep(0.67, 1.0, age));
        let rgb = tint * (0.32 + 0.47 * z + 0.31 * p.y + grain * 0.22) + vec3<f32>(spec * 0.22);
        return vec4<f32>(rgb * alpha, alpha);
    }
    var intensity = 0.19 * exp(-8.1 * r2) + 1.37 * exp(-57.0 * r2);
    if kind == 1 {
        intensity = (exp(-49.0 * a.y) + 0.18 * exp(-8.0 * a.y)) * exp(-1.32 * a.x);
    }
    if kind == 32 {
        let grain = fbm(vec3<f32>(p * 7.3, age * 2.8));
        let d = length(p) + 0.27 * (grain - 0.5);
        let flare = 1.0 - smoothstep(0.13, 0.54, d);
        intensity += (0.48 + 0.86 * grain) * flare + 0.15 * exp(-4.3 * r2);
    }
    if kind == 17 { intensity = exp(-8.0 * r2); }
    var near_fade = smoothstep(0.06, 0.82, 1.0 / max(in.position.w, 0.0001));
@if(VERTEX_UVS_B) {
    // A large flash fades out where it meets the floor.
    if in.uv_b.y > 0.0 {
        let room = scene_depth(in.position) - 1.0 / max(in.position.w, 1e-6);
        near_fade *= smoothstep(0.0, in.uv_b.y, room);
    }
}
    return vec4<f32>(tint * intensity * fade * fade * (1.0 - r2) * near_fade, 0.0);
}
