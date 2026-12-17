// The live wave field (`waves.rs`): a JONSWAP wind sea in three bands,
// moved by the dispersion of water waves and turned into heights and slopes
// by an inverse FFT on the graphics card.
//
// Each frame:
// 1. `spectrum` turns each band's starting spectrum into this moment's, and
//    writes three complex fields per band, each holding two real ones:
//    the slopes along x and z, the height and the stretch along x, and the
//    stretch along z and the shear.
// 2. `rows` and `columns` run the inverse FFT of 256 points over every row,
//    then every column, of the nine fields, in workgroup memory.
// 3. `assemble` writes each band's layer of the waves: the slopes, the
//    height and how much the surface is squeezed (the Jacobian of the
//    choppy displacement), where foam forms.
// 4. `reduce` writes each mip level from the one above it, which it
//    reads through a view of that level alone.

const N: u32 = 256u;
const LOG_N: u32 = 8u;
const BANDS: u32 = 3u;
const FIELDS: u32 = 3u;
const TAU: f32 = 6.2831853;

struct Waves {
    // x the clock in seconds, wrapped; y how choppy the displacement is; z
    // and w unused.
    clock: vec4<f32>,
}

@group(0) @binding(0) var<uniform> waves: Waves;
// Per band and texel: the starting amplitude h0(k) in xy and conj(h0(-k)) in zw.
@group(0) @binding(1) var<storage, read> start: array<vec4<f32>>;
// Per band and texel: kx and kz in rad/m, the angular frequency, and 1/|k|.
@group(0) @binding(2) var<storage, read> wave_numbers: array<vec4<f32>>;
// The nine complex fields, row by row.
@group(0) @binding(3) var<storage, read_write> fields: array<vec2<f32>>;
@group(0) @binding(4) var out_level: texture_storage_2d_array<rgba16float, write>;
@group(0) @binding(5) var in_level: texture_2d_array<f32>;

fn mul(a: vec2<f32>, b: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(a.x * b.x - a.y * b.y, a.x * b.y + a.y * b.x);
}

// i times a complex number.
fn times_i(a: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(-a.y, a.x);
}

@compute @workgroup_size(16, 16, 1)
fn spectrum(@builtin(global_invocation_id) id: vec3<u32>) {
    let band = id.z;
    if id.x >= N || id.y >= N || band >= BANDS {
        return;
    }
    let texel = band * N * N + id.y * N + id.x;
    let h0 = start[min(texel, BANDS * N * N - 1u)];
    let kw = wave_numbers[min(texel, BANDS * N * N - 1u)];
    let phase = kw.z * waves.clock.x;
    let turn = vec2<f32>(cos(phase), sin(phase));
    let back = vec2<f32>(turn.x, -turn.y);
    let h = mul(h0.xy, turn) + mul(h0.zw, back);
    let kx = kw.x;
    let kz = kw.y;
    let inv_k = kw.w;
    // The slopes: i k h. The choppy stretch along x and z, and the shear:
    // k k / |k| h.
    let sx = times_i(h) * kx;
    let sz = times_i(h) * kz;
    let dxx = h * (kx * kx * inv_k);
    let dzz = h * (kz * kz * inv_k);
    let dxz = h * (kx * kz * inv_k);
    let base = band * FIELDS * N * N + id.y * N + id.x;
    fields[base] = sx + times_i(sz);
    fields[base + N * N] = h + times_i(dxx);
    fields[base + 2u * N * N] = dzz + times_i(dxz);
}

var<workgroup> line: array<array<vec2<f32>, 256>, 2>;

fn reverse_bits(i: u32) -> u32 {
    return reverseBits(i) >> (32u - LOG_N);
}

// The inverse FFT of `line[0]`, loaded in bit-reversed order; the result
// ends in `line[0]`.
fn inverse_fft(i: u32) {
    var src = 0u;
    for (var stage = 0u; stage < LOG_N; stage = stage + 1u) {
        workgroupBarrier();
        let half_span = 1u << stage;
        let pos = i % (2u * half_span);
        let start_at = i - pos;
        let j = pos % half_span;
        let even = line[src][start_at + j];
        let odd = line[src][start_at + j + half_span];
        let angle = TAU * f32(j) / f32(2u * half_span);
        let w = vec2<f32>(cos(angle), sin(angle));
        let wo = mul(w, odd);
        line[1u - src][i] = select(even - wo, even + wo, pos < half_span);
        src = 1u - src;
    }
    workgroupBarrier();
    // Eight stages leave the result where it started.
}

@compute @workgroup_size(256, 1, 1)
fn rows(@builtin(local_invocation_id) local: vec3<u32>, @builtin(workgroup_id) group: vec3<u32>) {
    let i = local.x;
    let row = group.x;
    let field = group.y;
    let base = field * N * N + row * N;
    line[0][reverse_bits(i)] = fields[min(base + i, BANDS * FIELDS * N * N - 1u)];
    inverse_fft(i);
    fields[min(base + i, BANDS * FIELDS * N * N - 1u)] = line[0][i];
}

@compute @workgroup_size(256, 1, 1)
fn columns(@builtin(local_invocation_id) local: vec3<u32>, @builtin(workgroup_id) group: vec3<u32>) {
    let i = local.x;
    let column = group.x;
    let field = group.y;
    let base = field * N * N + column;
    line[0][reverse_bits(i)] = fields[min(base + i * N, BANDS * FIELDS * N * N - 1u)];
    inverse_fft(i);
    fields[min(base + i * N, BANDS * FIELDS * N * N - 1u)] = line[0][i];
}

@compute @workgroup_size(16, 16, 1)
fn assemble(@builtin(global_invocation_id) id: vec3<u32>) {
    let band = id.z;
    if id.x >= N || id.y >= N || band >= BANDS {
        return;
    }
    let base = band * FIELDS * N * N + id.y * N + id.x;
    let last = BANDS * FIELDS * N * N - 1u;
    let slopes = fields[min(base, last)];
    let height_dxx = fields[min(base + N * N, last)];
    let dzz_dxz = fields[min(base + 2u * N * N, last)];
    let lambda = waves.clock.y;
    // The Jacobian of x + lambda D(x): below 1 the surface is squeezed, at 0
    // it folds over.
    let jxx = 1.0 - lambda * height_dxx.y;
    let jzz = 1.0 - lambda * dzz_dxz.x;
    let jxz = -lambda * dzz_dxz.y;
    let jacobian = jxx * jzz - jxz * jxz;
    let squeeze = clamp(1.0 - jacobian, 0.0, 1.0);
    textureStore(out_level, vec2<i32>(id.xy), i32(band), vec4<f32>(slopes.x, slopes.y, height_dxx.x, squeeze));
}

@compute @workgroup_size(16, 16, 1)
fn reduce(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(out_level);
    if id.x >= size.x || id.y >= size.y || id.z >= BANDS {
        return;
    }
    let src = vec2<i32>(id.xy) * 2;
    let layer = i32(id.z);
    // `in_level` is a view of the level above alone.
    let a = textureLoad(in_level, src, layer, 0);
    let b = textureLoad(in_level, src + vec2<i32>(1, 0), layer, 0);
    let c = textureLoad(in_level, src + vec2<i32>(0, 1), layer, 0);
    let d = textureLoad(in_level, src + vec2<i32>(1, 1), layer, 0);
    textureStore(out_level, vec2<i32>(id.xy), layer, 0.25 * (a + b + c + d));
}
