// The passes round the bounces of many lights at once (`layers.rs`). Each
// layer is the light of its own suns, or a part of the sky. The bounce
// pass (`gather_layers` in `gpu.wgsl`) traces a texel's rays once and reads
// every layer where they hit. These passes make the fields it reads:
//
// - `add_sun` adds one sun's direct light to the light a layer starts from;
// - `scatter` writes each counted texel's light into its slot;
// - `fill` gives the empty slots of one ring the mean of their neighbours
//   in the rings before it;
// - `smooth_light` and `smooth_ways` take each texel's mean over its
//   neighbours on the same surface, as `smooth_bounce` in
//   `field_passes.wgsl` does.
//
// `field`, `gathered` and `ways` hold a place's layers side by side, because
// one place is read for all layers at once. `base`, `acc` and `sunlit` hold
// one layer after the other, because a layer is written and read back
// alone. `smooth_ways` runs last and writes over `base`.

struct Point {
    at: vec4<f32>,
    normal: vec4<f32>,
    shading: vec4<f32>,
}

struct Ops {
    // How many texels there are, and how many layers.
    count: u32,
    layers: u32,
    map_count: u32,
    // The size of the cells' table, less one.
    cell_mask: u32,
    // What each bounce keeps (`GpuOptions::sky_bounce_gain`).
    gain: f32,
    // `fill`: the ring it fills, and where the ring's slots start in
    // `fill_slots` and how many they are.
    ring: u32,
    first: u32,
    slots: u32,
    // `add_sun`: the way to the sun and what its share of the layer's
    // sunlit share is, then its linear colour and its layer.
    sun: vec4<f32>,
    colour: vec4<f32>,
}

@group(0) @binding(0) var<uniform> ops: Ops;
@group(0) @binding(1) var<storage, read> points: array<Point>;
// `texel_info` in `field_passes.wgsl`, whose third number is here 0 for a
// texel on a skylight, which takes no direct light of a sun, and 1 for any
// other.
@group(0) @binding(2) var<storage, read> texel_info: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read_write> base: array<f32>;
@group(0) @binding(4) var<storage, read_write> acc: array<f32>;
@group(0) @binding(5) var<storage, read_write> field: array<f32>;
// The ring of each slot: 0 for a counted texel's, the round of the fill
// that gives it a value for an empty one, and `NONE` where none does.
@group(0) @binding(6) var<storage, read> rings: array<u32>;
@group(0) @binding(7) var<storage, read> fill_slots: array<u32>;
@group(0) @binding(8) var<storage, read> maps: array<vec4<u32>>;
@group(0) @binding(9) var<storage, read> gathered: array<f32>;
@group(0) @binding(10) var<storage, read> ways: array<f32>;
@group(0) @binding(11) var<storage, read_write> sunlit: array<f32>;
// What the sun pass gave each place (`MODE_SKY` in `gpu.wgsl`).
@group(0) @binding(12) var<storage, read> results: array<vec4<f32>>;
@group(0) @binding(13) var<storage, read> cell_keys: array<vec4<i32>>;
@group(0) @binding(14) var<storage, read> cell_starts: array<u32>;
@group(0) @binding(15) var<storage, read> cell_items: array<u32>;

const NONE: u32 = 0xffffffffu;
const PLACE_CELL: f32 = 0.5;
// `LAYERS_MOST` in `layers.rs`.
const LAYERS_MOST: u32 = 16u;

fn item(id: vec3<u32>, groups: vec3<u32>) -> u32 {
    return id.x + id.y * groups.x * 64u;
}

@compute @workgroup_size(64)
fn add_sun(@builtin(global_invocation_id) id: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = item(id, groups);
    if i >= ops.count {
        return;
    }
    let seen = results[4u * i].x;
    let layer = u32(ops.colour.w);
    let at = layer * ops.count + i;
    let light = ops.colour.xyz * seen * texel_info[i].z;
    base[3u * at] += light.x;
    base[3u * at + 1u] += light.y;
    base[3u * at + 2u] += light.z;
    let point = points[i];
    let face = select(point.normal.xyz, point.shading.xyz, point.normal.w > 0.5);
    let facing = dot(face, ops.sun.xyz);
    if facing > 1e-3 {
        sunlit[at] += clamp(seen / facing, 0.0, 1.0) * ops.sun.w;
    }
}

@compute @workgroup_size(64)
fn scatter(@builtin(global_invocation_id) id: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = item(id, groups);
    if i >= ops.count {
        return;
    }
    let slot = bitcast<u32>(texel_info[i].w);
    if slot == NONE {
        return;
    }
    for (var k = 0u; k < ops.layers; k++) {
        let source = 3u * (k * ops.count + i);
        let to = 3u * (slot * ops.layers + k);
        field[to] = base[source] + acc[source];
        field[to + 1u] = base[source + 1u] + acc[source + 1u];
        field[to + 2u] = base[source + 2u] + acc[source + 2u];
    }
}

@compute @workgroup_size(64)
fn fill(@builtin(global_invocation_id) id: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let n = item(id, groups);
    if n >= ops.slots {
        return;
    }
    let s = fill_slots[ops.first + n];
    var low = 0u;
    var high = ops.map_count;
    while high - low > 1u {
        let middle = (low + high) / 2u;
        if maps[middle].x <= s {
            low = middle;
        } else {
            high = middle;
        }
    }
    let map = maps[low];
    let local = s - map.x;
    let w = i32(map.y);
    let h = i32(map.z);
    let x = i32(local % map.y);
    let y = i32(local / map.y);
    var near: array<u32, 8>;
    var found = 0u;
    for (var dy = -1; dy <= 1; dy++) {
        for (var dx = -1; dx <= 1; dx++) {
            let nx = x + dx;
            let ny = y + dy;
            if nx < 0 || ny < 0 || nx >= w || ny >= h {
                continue;
            }
            let k = map.x + u32(ny * w + nx);
            if rings[k] < ops.ring {
                near[found] = k;
                found += 1u;
            }
        }
    }
    for (var k = 0u; k < ops.layers; k++) {
        var sum = vec3<f32>(0.0);
        for (var j = 0u; j < found; j++) {
            let source = 3u * (near[j] * ops.layers + k);
            sum += vec3<f32>(field[source], field[source + 1u], field[source + 2u]);
        }
        let mean = sum / f32(found);
        let to = 3u * (s * ops.layers + k);
        field[to] = mean.x;
        field[to + 1u] = mean.y;
        field[to + 2u] = mean.z;
    }
}

fn cell_hash(c: vec3<i32>) -> u32 {
    return (bitcast<u32>(c.x) * 73856093u) ^ (bitcast<u32>(c.y) * 19349663u) ^ (bitcast<u32>(c.z) * 83492791u);
}

fn value(i: u32, k: u32, of_ways: bool) -> vec3<f32> {
    let at = 3u * (i * ops.layers + k);
    if of_ways {
        return vec3<f32>(ways[at], ways[at + 1u], ways[at + 2u]);
    }
    return vec3<f32>(gathered[at], gathered[at + 1u], gathered[at + 2u]) * ops.gain;
}

fn smoothing(i: u32, of_ways: bool) {
    var sums: array<vec3<f32>, LAYERS_MOST>;
    var total = 0.0;
    let info = texel_info[i];
    if bitcast<u32>(info.w) != NONE {
        let at = points[i].at.xyz;
        let normal = points[i].normal.xyz;
        let near = info.x;
        let reach = info.y;
        let low = vec3<i32>(floor((at - vec3<f32>(reach)) / PLACE_CELL));
        let high = vec3<i32>(floor((at + vec3<f32>(reach)) / PLACE_CELL));
        for (var cx = low.x; cx <= high.x; cx++) {
            for (var cy = low.y; cy <= high.y; cy++) {
                for (var cz = low.z; cz <= high.z; cz++) {
                    let key = vec3<i32>(cx, cy, cz);
                    var h = cell_hash(key) & ops.cell_mask;
                    var start = 0u;
                    var many = 0u;
                    loop {
                        let entry = cell_keys[h];
                        if entry.w == 0 {
                            break;
                        }
                        if all(entry.xyz == key) {
                            start = cell_starts[h];
                            many = u32(entry.w);
                            break;
                        }
                        h = (h + 1u) & ops.cell_mask;
                    }
                    for (var n = 0u; n < many; n++) {
                        let other = cell_items[start + n];
                        let them = points[other];
                        let way = them.at.xyz - at;
                        let d2 = dot(way, way);
                        if d2 > reach * reach || dot(them.normal.xyz, normal) < 0.9 || abs(dot(way, normal)) > near {
                            continue;
                        }
                        let weight = exp(-d2 / (reach * reach));
                        for (var k = 0u; k < ops.layers; k++) {
                            sums[k] += value(other, k, of_ways) * weight;
                        }
                        total += weight;
                    }
                }
            }
        }
    }
    for (var k = 0u; k < ops.layers; k++) {
        var out = value(i, k, of_ways);
        if total > 0.0 {
            out = sums[k] / total;
        }
        let to = 3u * (k * ops.count + i);
        if of_ways {
            base[to] = out.x;
            base[to + 1u] = out.y;
            base[to + 2u] = out.z;
        } else {
            acc[to] = out.x;
            acc[to + 1u] = out.y;
            acc[to + 2u] = out.z;
        }
    }
}

@compute @workgroup_size(64)
fn smooth_light(@builtin(global_invocation_id) id: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = item(id, groups);
    if i < ops.count {
        smoothing(i, false);
    }
}

@compute @workgroup_size(64)
fn smooth_ways(@builtin(global_invocation_id) id: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = item(id, groups);
    if i < ops.count {
        smoothing(i, true);
    }
}
