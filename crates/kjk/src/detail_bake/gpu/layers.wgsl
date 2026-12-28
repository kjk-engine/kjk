// The passes round the bounces of many lights at once (`layers.rs`). Each
// layer is the light of its own suns, or a part of the sky. The bounce
// pass (`gather_layers` in `gpu.wgsl`) traces a texel's rays once and reads
// every layer where they hit. These passes make the fields it reads:
//
// - `scatter` writes each counted texel's light into its slot;
// - `fill` gives the empty slots of one ring the mean of their neighbours
//   in the rings before it;
// - `smooth_light` and `smooth_ways` take each texel's mean over its
//   neighbours on the same surface.
//
// `field`, `gathered` and `ways` hold a place's layers side by side, because
// one place is read for all layers at once. `base` and `acc` hold
// one layer after the other, because a layer is written and read back
// alone. `smooth_ways` runs last and writes over `base`.

// A place as the buffer holds it: `at.w` is its texel's side, and `ways` the
// normal and the mesh's own normal, each folded onto a square
// (`folded` in `gpu.rs`). `ways.z` is above 1 where the mesh has none.
struct Sent {
    at: vec4<f32>,
    ways: vec4<f32>,
}

fn unfolded(v: vec2<f32>) -> vec3<f32> {
    var way = vec3<f32>(v, 1.0 - abs(v.x) - abs(v.y));
    if way.z < 0.0 {
        way = vec3<f32>((1.0 - abs(v.yx)) * select(vec2<f32>(-1.0), vec2<f32>(1.0), v >= vec2<f32>(0.0)), way.z);
    }
    return normalize(way);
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
    // 1 when a smoothing reaches as far as the shadows' (`SMOOTH_RINGS` in
    // `gpu.rs`), and 0 for the bounces'.
    shadows: u32,
    // Where the pass counts its items (`counted`).
    tally: u32,
    // How many places in `field` the counted texels take.
    counted_slots: u32,
    unused: u32,
}

@group(0) @binding(0) var<uniform> ops: Ops;
@group(0) @binding(1) var<storage, read> points: array<Sent>;
// Each texel: how far off its plane a neighbour may lie, how far the bounces'
// smoothing reaches, how far the shadows' does, and its slot in the fields as
// bits (`texel_info` in `layers.rs`). The third number is negative for a
// texel on a skylight.
@group(0) @binding(2) var<storage, read> texel_info: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read_write> base: array<vec2<u32>>;
@group(0) @binding(4) var<storage, read_write> acc: array<vec2<u32>>;
@group(0) @binding(5) var<storage, read_write> field: array<vec2<u32>>;
// Each slot's place in `field`, or `NONE` for a slot that never holds light.
// The counted texels' places come first and then each ring's, in the
// order the fill reaches them. So a slot holds light before ring `r` is
// filled when its place comes before the ring's first.
@group(0) @binding(6) var<storage, read> held: array<u32>;
@group(0) @binding(7) var<storage, read> fill_slots: array<u32>;
@group(0) @binding(8) var<storage, read> maps: array<vec4<u32>>;
@group(0) @binding(9) var<storage, read> gathered: array<vec2<u32>>;
@group(0) @binding(10) var<storage, read> ways: array<vec2<u32>>;
@group(0) @binding(11) var<storage, read> cell_keys: array<vec4<i32>>;
@group(0) @binding(12) var<storage, read> cell_starts: array<u32>;
@group(0) @binding(13) var<storage, read> cell_items: array<u32>;

// How many items each pass worked on (`Gpu::checked`).
@group(0) @binding(14) var<storage, read_write> counted: array<atomic<u32>>;

// Light is kept as four half floats (`packed` in `gpu.wgsl`).
fn packed(v: vec4<f32>) -> vec2<u32> {
    return vec2<u32>(pack2x16float(v.xy), pack2x16float(v.zw));
}

fn unpacked(v: vec2<u32>) -> vec4<f32> {
    return vec4<f32>(unpack2x16float(v.x), unpack2x16float(v.y));
}

const NONE: u32 = 0xffffffffu;
const PLACE_CELL: f32 = 0.5;
// `LAYERS_MOST` in `layers.rs`.
const LAYERS_MOST: u32 = 16u;

fn item(id: vec3<u32>, groups: vec3<u32>) -> u32 {
    return id.x + id.y * groups.x * 64u;
}

@compute @workgroup_size(64)
fn scatter(@builtin(global_invocation_id) id: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = item(id, groups);
    if i >= ops.count {
        return;
    }
    atomicAdd(&counted[ops.tally], 1u);
    let slot = bitcast<u32>(texel_info[i].w);
    if slot == NONE {
        return;
    }
    let place = held[slot];
    for (var k = 0u; k < ops.layers; k++) {
        let source = k * ops.count + i;
        field[place * ops.layers + k] = packed(vec4<f32>(unpacked(base[source]).xyz + unpacked(acc[source]).xyz, 0.0));
    }
}

@compute @workgroup_size(64)
fn fill(@builtin(global_invocation_id) id: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let n = item(id, groups);
    if n >= ops.slots {
        return;
    }
    atomicAdd(&counted[ops.tally], 1u);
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
    let first_place = ops.counted_slots + ops.first;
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
            if held[k] < first_place {
                near[found] = held[k];
                found += 1u;
            }
        }
    }
    for (var k = 0u; k < ops.layers; k++) {
        var sum = vec3<f32>(0.0);
        for (var j = 0u; j < found; j++) {
            sum += unpacked(field[near[j] * ops.layers + k]).xyz;
        }
        field[(first_place + n) * ops.layers + k] = packed(vec4<f32>(sum / f32(found), 0.0));
    }
}

fn cell_hash(c: vec3<i32>) -> u32 {
    return (bitcast<u32>(c.x) * 73856093u) ^ (bitcast<u32>(c.y) * 19349663u) ^ (bitcast<u32>(c.z) * 83492791u);
}

fn value(i: u32, k: u32, of_ways: bool) -> vec3<f32> {
    let at = i * ops.layers + k;
    if of_ways {
        return unpacked(ways[at]).xyz;
    }
    return unpacked(gathered[at]).xyz * ops.gain;
}

fn smoothing(i: u32, of_ways: bool) {
    var sums: array<vec3<f32>, LAYERS_MOST>;
    var total = 0.0;
    let info = texel_info[i];
    if bitcast<u32>(info.w) != NONE {
        let at = points[i].at.xyz;
        let normal = unfolded(points[i].ways.xy);
        let near = info.x;
        let reach = select(info.y, abs(info.z), ops.shadows == 1u);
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
                        if d2 > reach * reach || abs(dot(way, normal)) > near || dot(unfolded(them.ways.xy), normal) < 0.9 {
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
        let to = k * ops.count + i;
        if of_ways {
            // The share of the suns stays in `w`.
            base[to] = packed(vec4<f32>(out, unpacked(base[to]).w));
        } else {
            acc[to] = packed(vec4<f32>(out, 0.0));
        }
    }
}

@compute @workgroup_size(64)
fn smooth_light(@builtin(global_invocation_id) id: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = item(id, groups);
    if i < ops.count {
        atomicAdd(&counted[ops.tally], 1u);
        smoothing(i, false);
    }
}

@compute @workgroup_size(64)
fn smooth_ways(@builtin(global_invocation_id) id: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = item(id, groups);
    if i < ops.count {
        atomicAdd(&counted[ops.tally], 1u);
        smoothing(i, true);
    }
}
