// The bounces' fields on the graphics card (`field_passes.rs`). These
// passes do what the CPU did between two bounces, with the same rules:
//
// - `scatter` writes each counted texel's light into its slot of the two
//   fields (`raw_field_of` in `detail_bake.rs`);
// - `fill` gives each empty slot the mean of its neighbours that hold a
//   value, one ring a round (`fill` in `detail_bake.rs`);
// - `smooth` takes for each counted texel the mean of the gathered light
//   over its neighbours on the same surface (`smooth_values` and
//   `Places::mean` in `gpu.rs`).

// A place that gathers light, as `gpu.wgsl` reads it.
struct Point {
    at: vec4<f32>,
    normal: vec4<f32>,
    shading: vec4<f32>,
}

struct Ops {
    // How many texels there are, and how many slots all the fields hold.
    count: u32,
    slots: u32,
    map_count: u32,
    // What `smooth` takes: 0 is the gathered light of field a, 1 that of
    // field b with the glow, and 2 that of field b times `gain`.
    which: u32,
    gain: f32,
    // 1 when `scatter` writes the light of `acc_b` into both fields.
    same: u32,
    // The size of the cells' table, less one.
    cell_mask: u32,
    // Where the pass counts its items (`counted`).
    tally: u32,
}

@group(0) @binding(0) var<uniform> ops: Ops;
@group(0) @binding(1) var<storage, read> points: array<Point>;
// Each texel's own facts: how far off its plane a neighbour may lie, how
// far a bounce's smoothing reaches, nothing, and its slot in the fields as
// bits (`NONE` where it does not count).
@group(0) @binding(2) var<storage, read> texel_info: array<vec4<f32>>;
// The light each field starts from: the lamps' direct light, or the sun's
// and the sky's.
@group(0) @binding(3) var<storage, read> base: array<vec4<f32>>;
// The last bounce of each field, smoothed.
@group(0) @binding(4) var<storage, read_write> acc_a: array<vec4<f32>>;
@group(0) @binding(5) var<storage, read_write> acc_b: array<vec4<f32>>;
@group(0) @binding(6) var<storage, read_write> field_a: array<vec4<f32>>;
@group(0) @binding(7) var<storage, read_write> field_b: array<vec4<f32>>;
@group(0) @binding(8) var<storage, read_write> next_a: array<vec4<f32>>;
@group(0) @binding(9) var<storage, read_write> next_b: array<vec4<f32>>;
// Each lightmap: where its slots start, its width, its height, and 1 when
// it clamps. They follow each other in the order of their starts.
@group(0) @binding(10) var<storage, read> maps: array<vec4<u32>>;
// What the bounce pass gathered: four values for each place.
@group(0) @binding(11) var<storage, read> results: array<vec4<f32>>;
// The table of the cells that hold a counted texel: the cell's place and
// how many texels it holds (0 for an empty entry), where its texels start
// in `cell_items`, and the texels themselves in the order of their numbers.
@group(0) @binding(12) var<storage, read> cell_keys: array<vec4<i32>>;
@group(0) @binding(13) var<storage, read> cell_starts: array<u32>;
@group(0) @binding(14) var<storage, read> cell_items: array<u32>;

// How many items each pass worked on (`Gpu::checked`).
@group(0) @binding(15) var<storage, read_write> counted: array<atomic<u32>>;

const NONE: u32 = 0xffffffffu;
// The side of a cell (`PLACE_CELL` in `gpu.rs`).
const PLACE_CELL: f32 = 0.5;

// The number of the item an invocation works on. A dispatch over more than
// 65,535 workgroups is spread over two dimensions.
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
    let start = base[i].xyz;
    let b = start + acc_b[i].xyz;
    var a = b;
    if ops.same == 0u {
        a = start + acc_a[i].xyz;
    }
    field_a[slot] = vec4<f32>(a, 1.0);
    field_b[slot] = vec4<f32>(b, 1.0);
}

@compute @workgroup_size(64)
fn fill(@builtin(global_invocation_id) id: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let s = item(id, groups);
    if s >= ops.slots {
        return;
    }
    atomicAdd(&counted[ops.tally], 1u);
    let here_a = field_a[s];
    let here_b = field_b[s];
    if here_a.w > 0.0 && here_b.w > 0.0 {
        next_a[s] = here_a;
        next_b[s] = here_b;
        return;
    }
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
    var sum_a = vec3<f32>(0.0);
    var sum_b = vec3<f32>(0.0);
    var count_a = 0.0;
    var count_b = 0.0;
    for (var dy = -1; dy <= 1; dy++) {
        for (var dx = -1; dx <= 1; dx++) {
            let nx = x + dx;
            let ny = y + dy;
            if nx < 0 || ny < 0 || nx >= w || ny >= h {
                continue;
            }
            let k = map.x + u32(ny * w + nx);
            let value_a = field_a[k];
            if value_a.w > 0.0 {
                sum_a += value_a.xyz;
                count_a += 1.0;
            }
            let value_b = field_b[k];
            if value_b.w > 0.0 {
                sum_b += value_b.xyz;
                count_b += 1.0;
            }
        }
    }
    var out_a = here_a;
    if here_a.w <= 0.0 && count_a > 0.0 {
        out_a = vec4<f32>(sum_a / count_a, 1.0);
    }
    var out_b = here_b;
    if here_b.w <= 0.0 && count_b > 0.0 {
        out_b = vec4<f32>(sum_b / count_b, 1.0);
    }
    next_a[s] = out_a;
    next_b[s] = out_b;
}

fn cell_hash(c: vec3<i32>) -> u32 {
    return (bitcast<u32>(c.x) * 73856093u) ^ (bitcast<u32>(c.y) * 19349663u) ^ (bitcast<u32>(c.z) * 83492791u);
}

// The value `smooth` reads for texel `i` (`Ops::which`).
fn value(i: u32) -> vec3<f32> {
    switch ops.which {
        case 0u: {
            return results[4u * i].xyz;
        }
        case 1u: {
            return results[4u * i + 1u].xyz + results[4u * i + 2u].xyz;
        }
        case 2u: {
            return results[4u * i + 1u].xyz * ops.gain;
        }
        default: {
            return results[4u * i].xyz;
        }
    }
}

@compute @workgroup_size(64)
fn smooth_bounce(@builtin(global_invocation_id) id: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = item(id, groups);
    if i >= ops.count {
        return;
    }
    atomicAdd(&counted[ops.tally], 1u);
    let own = value(i);
    let info = texel_info[i];
    var out = own;
    if bitcast<u32>(info.w) != NONE {
        let at = points[i].at.xyz;
        let normal = points[i].normal.xyz;
        let near = info.x;
        let reach = info.y;
        let low = vec3<i32>(floor((at - vec3<f32>(reach)) / PLACE_CELL));
        let high = vec3<i32>(floor((at + vec3<f32>(reach)) / PLACE_CELL));
        var sum = vec3<f32>(0.0);
        var total = 0.0;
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
                    for (var k = 0u; k < many; k++) {
                        let other = cell_items[start + k];
                        let them = points[other];
                        let way = them.at.xyz - at;
                        let d2 = dot(way, way);
                        if d2 > reach * reach || dot(them.normal.xyz, normal) < 0.9 || abs(dot(way, normal)) > near {
                            continue;
                        }
                        let weight = exp(-d2 / (reach * reach));
                        sum += value(other) * weight;
                        total += weight;
                    }
                }
            }
        }
        if total > 0.0 {
            out = sum / total;
        }
    }
    if ops.which == 0u {
        acc_a[i] = vec4<f32>(out, 0.0);
    } else {
        acc_b[i] = vec4<f32>(out, 0.0);
    }
}
