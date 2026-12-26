// The ground's composition: its params, its bindings (52 to 59) and the
// functions that blend its surfaces and find its cover's pieces. The main
// surface shader reads them through `odyssey_ground.wesl`, and the ground
// canvas's update pass (`ground_canvas.wesl`) runs the same functions, so the
// canvas cannot drift from what the floor draws.

@if(SAND_RELIEF) import kjk::sand_switches::{STORED_NOISE, STORED_RISE, STORED_SLOPES};

@if(GROUND_LAYERS) {
// How the colour of the sand's grain changes from place to place
// (`kjk_game::shading_file::SandLook`, in the same order, which says what each
// one is). A mod sets them in `shading/<area>.toml`. No colour that suits one
// area alone belongs in this file.
struct SandLook {
    mineral_dark: vec4<f32>,
    mineral_light: vec4<f32>,
    crest_wash: vec4<f32>,
    sorted_base: vec4<f32>,
    ripple_salt: vec4<f32>,
    slip_salt: vec4<f32>,
    lee: vec4<f32>,
    hollow: vec4<f32>,
    print_fresh: vec4<f32>,
    print_trod: vec4<f32>,
    far_glow: vec4<f32>,
    far_drift: vec4<f32>,
    crest_sorted: vec4<f32>,
    lag: vec4<f32>,
    shelter: vec4<f32>,
    wake: vec4<f32>,
    swale: vec4<f32>,
    fan: vec4<f32>,
    rib: vec4<f32>,
    brightest: vec4<f32>,
    tone: vec4<f32>,
}

// `ground::GroundParams`: bounds xy the mask's corner (game X and Y), z 1
// over its cell's side; info xy its cells across and along, z the view
// (0 off, 1 the map of the layers), w how many layers there are. Each
// layer's colour in the map (w 1 for a cover layer), and its shade: x, y
// the lightmap's brightness where it grows fully and where it stops, z 1
// when it grows only in shade.
// tiles: one over the metres each layer's picture covers. blend: x how
// much a surface's height counts where surfaces meet, y how close to the
// highest another is still mixed in, z 1 when the surfaces have pictures,
// w how deep the relief goes in metres.
// cover: x which layer the cover's pictures are (-1 for none), y how many
// levels, z how many tiles, w one over the metres a tile covers.
// cover_levels: each level's share of the pieces. cover_look: x the
// cover's roughness, y the share each tile shows, z how dark the ground
// is next to the pieces, w how high the pieces stand over the face in
// metres.
// look: x how dark the relief's own shadows are, y how much darker its
// hollows are, z how much the colour wanders over tens of metres, w how
// wet and glossy its hollows are.
// wall (`surface_walls.rs`): x 1 when the faces are rock walls, whose
// first surface is projected from the world's three axes in place of the
// mask's layers, y how sharply the three projections part, z how much
// their heights decide where one gives way to another, w how far each hex
// tile may turn (`wall_hex`; under 0 without hex tiling). wall_macro: x 1
// when a large picture (the second surface, `tiles.y` repeats a metre) lies
// over the rock, y how much its light and dark scale the colour, z how much
// its tilt adds to the normal, w how many of the rock's repeats its hex
// tiles are across. hex: each layer's hexagons, in repeats of its picture
// (0 samples it plainly). hex_look: x how far each hexagon may turn, as a
// share of a full turn, y how sharply the higher picture wins where
// hexagons meet, zw the wind over loose sand in game XY metres per second.
// wander: x the metres of the colour's and the roughness's
// wandering patches, y how far the roughness wanders, z how much the relief
// fades between the distances of `far` (`far_fade`), w how much the glints widen with
// the pixel's footprint (`specular_aa`). wall_wet: x how wet the whole rock is, y how much more
// the streaks where rain runs down are, z how much moss grows on its ledges,
// w which surface the moss is (its picture `tiles.z` repeats a metre).
struct GroundParams {
    bounds: vec4<f32>,
    info: vec4<f32>,
    colours: array<vec4<f32>, 4>,
    shade: array<vec4<f32>, 4>,
    tiles: vec4<f32>,
    blend: vec4<f32>,
    look: vec4<f32>,
    cover: vec4<f32>,
    cover_levels: vec4<f32>,
    cover_look: vec4<f32>,
    wall: vec4<f32>,
    wall_macro: vec4<f32>,
    wall_wet: vec4<f32>,
    hex: vec4<f32>,
    hex_look: vec4<f32>,
    wander: vec4<f32>,
    water: vec4<f32>,
    water_look: vec4<f32>,
    // The stamps (`ground_stamps.wesl`): x 1 when the floor has some, y the
    // metres the canvas's piece height (its G) stands for at 1, z how far
    // over the mud's mean height the pieces rest.
    stamps: vec4<f32>,
    // How far each surface layer's hexagons may turn, as a share of a full
    // turn (hex_look.x is the file's value, which these default to).
    hex_turns: vec4<f32>,
    // x and y the metres from the camera where the relief's far fade starts
    // and where it is full, z the metres of the colour's larger wandering
    // patches, w how much it wanders over them (0 for off).
    far: vec4<f32>,
    // The print looks (`surface_ground::PrintLook::rows`), five rows each,
    // the first the engine's own `mud`: x press, y deepest, z rim_m, w rim;
    // x rim_reach, y rim_edge, z clumps, w slump; x tread, y rise_s,
    // z flatten, w roughness; xyz bed, w mirror; x pale.
    print_looks: array<vec4<f32>, 25>,
    // The share of the relief range over each surface layer's highest
    // grains: its picture's height is multiplied by one minus it.
    relief_room: vec4<f32>,
    // The sand's relief (`sand_relief.wesl`, `kjk_game::sand_relief`), all
    // 0 without a `[sand]` table. field: xy the game X and Y of the
    // ripples' field's centre, z its samples a metre, w the metres a unit
    // of it stands for. reach: x and y the metres from the field's centre
    // where it starts to fade and where it ends, z and w the metres from
    // the camera where the relief starts to fade and where it ends. shape:
    // x how tall the ripples stand against the field's own height, y the
    // metres of the lip's rounding, z the metres of the smaller waves from
    // trough to crest. light: x how much the lip brightens, y how much the
    // lee face darkens, z how much the troughs hide the sky, w how much
    // the windward backs vary. grain: x the grain's contrast, y how much
    // its grains tilt the normal, z the glints' strength, w how much darker
    // a print's hollow is. colour: RGB multiplies the grain, w sorts it by height.
    // print: x the metres of a print's floor over the trough, y the share
    // of the ripple's height a boot presses away, z its walls' rise over
    // their run, w the metres its rim rises. spill: x how much sand spills
    // on the lee, y mineral contrast, z quartz flash strength, w slip contrast.
    sand_field: vec4<f32>,
    sand_reach: vec4<f32>,
    sand_shape: vec4<f32>,
    sand_light: vec4<f32>,
    sand_grain: vec4<f32>,
    sand_colour: vec4<f32>,
    sand_print: vec4<f32>,
    sand_spill: vec4<f32>,
    // The second wind that turns the dunes: x and y its direction, z and w a
    // point near the line where the winds meet, then x the metres that line
    // is moved, y the square of the metres of the change and z 1 where there
    // is a second wind.
    dune_turn: array<vec4<f32>, 2>,
    // Each obstacle's wind shadow: its foot's game X and Y, the wake's half
    // width and its length, which is 0 for no wake.
    sand_wakes: array<vec4<f32>, 8>,
    // The real height of the low swells (`sand_rise`): x the highest crest
    // in metres, y and z the metres from the field's centre where they start
    // to sink and where they are gone. Then two rows for each place that
    // stays flat: its line's two ends in game X and Y, then x the metres from
    // the line that stay flat, y the metres over which the swells grow back,
    // z 1 where there is such a place.
    sand_rise: array<vec4<f32>, 17>,
    // The sand's maps: x the highest ripple in metres, y the field's highest
    // sample over `sand_shape.x`, in metres, z 1 over the field's side in
    // metres, w half a texel of the ripples' map.
    sand_layer: vec4<f32>,
    // x the sine of the height under which a sun's shadows on the ripples come
    // from their map (`sand_suns`).
    sand_sun: vec4<f32>,
    // The map of the distances to lines (`line_map.rs`), all 0 without one:
    // xy the game X and Y of its corner, zw one over its size in metres; x a
    // crack's width in metres (0 for no map), y its depth as a share of the
    // relief, z how much of it dust fills, w the metres of the band of broken
    // ground beside it; its floor's colour, w the metres of the map's red and green
    // at 1; the band's factors, w the metres of its blue at 1; the factors
    // far from every line, w the metres where they start; x how many times
    // the relief's differences grow in the band, y one more than the layer that
    // fills the cracks with dust, 0 for none.
    lines: array<vec4<f32>, 6>,
    // 1 for each layer where a print is one in loose sand.
    loose: vec4<f32>,
    sand_look: SandLook,
}
// Whether the ground file gives the sand a wind (`hex_look` zw). A ground
// without one has no code for windy sand in its shader (`SAND_WIND`), because
// that code takes the graphics driver several seconds to compile.
fn ground_windy() -> bool {
@if(SAND_WIND || SAND_RELIEF) {
    return dot(ground.hex_look.zw, ground.hex_look.zw) > 0.0001;
} @else {
    return false;
}
}
// How much of the ground at the layers' weights `w` is loose sand, from 0 to
// 1. A cover lies on the ground and does not count.
fn ground_loose(w: vec4<f32>) -> f32 {
    if all(ground.loose > vec4<f32>(0.5)) {
        return 1.0;
    }
    if all(ground.loose < vec4<f32>(0.5)) {
        return 0.0;
    }
    var all_layers = dot(w, vec4<f32>(1.0));
    if ground.cover.x >= 0.0 {
        all_layers -= w[u32(ground.cover.x)];
    }
    // Loose sand covers the ground under it long before it has all the
    // weight, and a print shows what lies on top.
    return smoothstep(0.15, 0.5, dot(w, ground.loose) / max(all_layers, 1.0e-4));
}
// Row `row` of print look `look` (`print_looks`).
fn print_look(look: u32, row: u32) -> vec4<f32> {
    return ground.print_looks[min(look, 4u) * 5u + row];
}
@group(constants::MATERIAL_BIND_GROUP) @binding(52) var ground_mask: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(53) var ground_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(54) var<storage, read> ground: GroundParams;
// Each surface layer's picture: its colour, and its height in alpha.
@group(constants::MATERIAL_BIND_GROUP) @binding(55) var ground_surfaces: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(56) var ground_surface_sampler: sampler;
// Each surface layer's normal X and Y (OpenGL) in RG, roughness in B and
// occlusion in A.
@group(constants::MATERIAL_BIND_GROUP) @binding(57) var ground_surfaces_pbr: texture_2d_array<f32>;
// One edge of a swell that the strong gusts walk down the wind (`blown_train`).
// `f` is the way from the swell's trough, as a share of the spacing, `edge` and
// `foot` how far the shade's edge and its foot have moved, as such shares too.
// With both 0 it is `sand_train`.
fn blown_edge(f: f32, size: f32, edge: f32, foot: f32) -> vec3<f32> {
    let shade = mix(PAINTED_SHADE.x, PAINTED_SHADE.y, size);
    let back = clamp(1.0 - shade + edge, 0.35, 0.97);
    if f < back {
        let up = f / back;
        let keep = 1.0 - size * (0.16 * (1.0 - smoothstep(0.04, 0.24, f)) + 0.06 * smoothstep(back - 0.14, back, f));
        return vec3<f32>(size * up * up * (1.35 - 0.35 * up), keep, 0.0);
    }
    let long = max(shade + foot - edge, 0.08);
    let down = max(1.0 - (f - back) / long, 0.0);
    let fall = 1.0 - down;
    let slip = size * smoothstep(0.0, 0.04, fall) * (1.0 - smoothstep(0.45, 0.96, fall));
    var keep = (1.0 - size * mix(0.06, 0.16, fall)) * (1.0 - 0.45 * smoothstep(0.32, 0.80, 1.4 * size * down) * smoothstep(0.0, 0.08, fall));
    // Past the next trough only what is left of its shade counts.
    keep = select(keep, mix(1.0, keep, smoothstep(0.0, 0.15, down)), f >= 1.0);
    return vec3<f32>(size * down * down * (0.70 + 0.30 * down), keep, slip);
}

// A swell whose edge the gusts have walked `walked` rounds. In one round the
// edge goes `most` metres down the wind. On the last part of it the edge wears
// down while a new one grows at the first place, so it goes on forever and
// never jumps back.
fn blown_swell(f: f32, spacing: f32, size: f32, walked: f32, most: f32) -> vec3<f32> {
    let q = fract(walked);
    let fresh = smoothstep(0.70, 1.0, q);
    let bow = sin(3.14159265 * q);
    let old = blown_edge(f, size, most * q / spacing, most * (0.6 * q - 0.45 * bow * bow) / spacing);
    if fresh <= 0.0 {
        return old;
    }
    let grown = blown_edge(f, size, 0.0, 0.0);
    return vec3<f32>(max(old.x * (1.0 - fresh), grown.x * fresh), min(mix(old.y, 1.0, fresh), mix(1.0, grown.y, fresh)), max(old.z * (1.0 - fresh), grown.z * fresh));
}

// Which swell of a train lies at `run`, and how far from its trough.
fn blown_cell(run: f32, spacing: f32, size: f32) -> vec2<f32> {
    let turn = run / spacing - PAINTED_CREST + 1.0 - mix(PAINTED_SHADE.x, PAINTED_SHADE.y, size);
    return vec2<f32>(floor(turn), fract(turn));
}

// `sand_train` as the gusts have left it. `walked` is how far this swell (x)
// and the one up the wind (y) have walked. `SandGust::swell_keep` is the
// game's copy of the ripples' strength.
fn blown_train(f: f32, spacing: f32, size: f32, walked: vec2<f32>, most: f32) -> vec3<f32> {
    let own = blown_swell(f, spacing, size, walked.x, most);
    if f * spacing > most {
        return own;
    }
    let before = blown_swell(f + 1.0, spacing, size, walked.y, most);
    return vec3<f32>(max(own.x, before.x), min(own.y, before.y), max(own.z, before.z));
}

// A cover's tiles, each level after the other: the colour with alpha, and
// the normal's X and Y (OpenGL) in RG, the height in B and each piece's
// rank, the order it fell in, in A.
@group(constants::MATERIAL_BIND_GROUP) @binding(58) var ground_cover: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(59) var ground_cover_data: texture_2d_array<f32>;
// The sand's ripples' field (`sand_relief.wesl`): their height in units of
// `sand_field.w`, its X along the wind and its Y across it.
@group(constants::MATERIAL_BIND_GROUP) @binding(77) var sand_ripples: texture_2d<u32>;
// The sand's maps over the same field (`sand_maps.wesl`): the ripples'
// finished height in metres; the swells as `sand_form` has them, with the
// metres of `sand_rise` in w; the field's own height and slopes; and each
// sun's shadow for two tilts of the floor.
@group(constants::MATERIAL_BIND_GROUP) @binding(78) var sand_tops: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(79) var sand_forms: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(80) var sand_slopes: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(81) var sand_suns: texture_2d<f32>;
// The raised swells (`sand_rise`) over the whole ground that they reach, in
// game X and Y: their height in metres, then `sand_rise_slope`.
@group(constants::MATERIAL_BIND_GROUP) @binding(82) var sand_rises: texture_2d<f32>;
// The random value of each cell of the two noises, `ground_hash` in x and
// `sand_hash` in y, for the cells from -512 to 511. Farther out they repeat.
@group(constants::MATERIAL_BIND_GROUP) @binding(83) var sand_cells: texture_2d<f32>;
const SAND_CELLS: f32 = 1024.0;
// The swells' height as the light has it, over the same field as `sand_forms`.
// A strong gust moves it (`sand_maps.wesl`), while `sand_forms.x` stays as the
// rays meet it.
@group(constants::MATERIAL_BIND_GROUP) @binding(85) var sand_painted: texture_2d<f32>;
// The prints of the creatures that a mod describes (`creature_prints.rs`): the
// tiles, and at each place the number of its tile, 0 for none, and over the
// low 8 bits the height of the tile's floor (`deep_number`).
@group(constants::MATERIAL_BIND_GROUP) @binding(86) var creature_prints_tiles: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(87) var creature_prints_index: texture_2d<u32>;
// The cover's piece at a pixel: its colour, its data (alpha 0 when there
// is none) and how much of the cover lies around it.
struct CoverPiece {
    colour: vec3<f32>,
    data: vec4<f32>,
    there: bool,
    around: f32,
}
fn ground_value_noise(p: vec2<f32>) -> f32 {
    let cell = floor(p);
    let f = p - cell;
    let u = f * f * (3.0 - 2.0 * f);
@if(SAND_RELIEF) {
    if STORED_NOISE {
        let h = textureGather(0, sand_cells, ground_surface_sampler, (cell + 1.0) / SAND_CELLS);
        return mix(mix(h.w, h.z, u.x), mix(h.x, h.y, u.x), u.y);
    }
}
    let at = vec2<i32>(cell);
    // The cell's four corners. A loop, because the hash is long and the
    // graphics driver compiles a copy of it for each place that calls it.
    var h = vec4<f32>(0.0);
    for (var i = 0; i < 4; i++) {
        h = vec4<f32>(h.yzw, ground_hash(at + vec2<i32>(i & 1, i >> 1u)));
    }
    return mix(mix(h.x, h.y, u.x), mix(h.z, h.w, u.x), u.y);
}
// fract(sin(dot(cell, vec2(127.1, 311.7))) * 43758.5453) in whole numbers. In
// floats, a card may round the same corner differently from two neighbouring
// cells, which breaks the noise into squares, and each card's sine gives
// another pattern. The steps below round where Apple's floats do, so they
// keep the pattern that the ground's looks were tuned on.
fn ground_hash(cell: vec2<i32>) -> f32 {
    // The angle: x its whole part, y the rest in steps of 2^-17.
    let m = abs(cell.x) * 13107;
    var t = ground_hash_round(vec2<i32>(abs(cell.x) * 127 + (m >> 17u), m & 131071));
    t *= select(1, -1, cell.x < 0);
    let n = cell.y * 11469;
    t += vec2<i32>(cell.y * 311 + (n >> 14u), (n & 16383) << 3u);
    t = vec2<i32>(t.x + (t.y >> 17u), t.y & 131071);
    let below = t.x < 0;
    if below { t = vec2<i32>(-t.x - select(0, 1, t.y > 0), (-t.y) & 131071); }
    t = ground_hash_round(t);
    // In steps of 2^-32 of a turn, then folded to a quarter turn each way.
    let turn = t.x * 683565276 - (((t.x >> 4u) * 1735) >> 8u) + t.y * 5215 + ((t.y * 97) >> 9u);
    var q = turn;
    if turn > 1073741824 || turn < -1073741824 { q = bitcast<i32>(2147483648u - bitcast<u32>(turn)); }
    let w = ground_hash_times(q, q);
    // The sine's polynomial, in steps of 2^-30.
    var s = 161938;
    s = ground_hash_times(s, w) - 5016758;
    s = ground_hash_times(s, w) + 85564848;
    s = ground_hash_times(s, w) - 693597874;
    s = ground_hash_times(s, w) + 1686629673;
    s = ground_hash_times(s, q) * select(1, -1, below);
    return f32((s * 43758 + (s >> 6u) * 35) & 1073741823) / 1073741824.0;
}
// The product of two numbers in steps of 2^-30.
fn ground_hash_times(a: i32, b: i32) -> i32 {
    let x = a >> 15u;
    let y = b >> 15u;
    return x * y + (((a & 32767) * y) >> 15u) + (((b & 32767) * x) >> 15u);
}
// Rounds a positive angle to the 24 bits of a float, a half to the even side.
fn ground_hash_round(v: vec2<i32>) -> vec2<i32> {
    let n = u32(clamp(firstLeadingBit(max(v.x, 1)) - 6, 0, 17));
    let c = (u32(v.x) << 17u) | u32(v.y);
    let r = select(c, ((c + ((1u << n) >> 1u) - 1u + ((c >> n) & 1u)) >> n) << n, n > 0u);
    let low = v.y + bitcast<i32>(r - c);
    return vec2<i32>(v.x + (low >> 17u), low & 131071);
}
// The weight from which a layer counts. `ground_layer_share` fades a layer in
// from 0.004, so just over that a tall layer would push the others away and
// draw nothing itself, which leaves a black hole.
const GROUND_LAYER_COUNTS: f32 = 0.012;
// Fade a layer in as its mask rises above the sampling threshold.
// A tall moss texel can otherwise appear at full height in one step.
fn ground_layer_share(weight: f32, stand: f32, highest: f32) -> f32 {
    let edge = smoothstep(0.004, 0.22, weight);
    return max(stand - highest + ground.blend.y, 0.0) * edge;
}
// The weights of the ground's layers at `world` (Bevy space), from 0 to 2,
// each taken down where it grows only in shade and the lightmap there reads
// `lit` (Rec. 601 luma).
fn ground_weights(world: vec3<f32>, lit: f32) -> vec4<f32> {
    // Seen from above: game X is Bevy X, game Y is Bevy -Z.
    return ground_weights_at(vec2<f32>(world.x, -world.z), lit);
}
// The same at `game` (game X and Y).
fn ground_weights_at(game: vec2<f32>, lit: f32) -> vec4<f32> {
    // Break up straight mask cells at the scale of a handful of moss.
    // The canvas and the material sample the same bend in game metres.
    var at = game;
    if ground.water_look.y > 0.5 {
        let p = game / 0.22;
        let bend = vec2<f32>(ground_value_noise(p), ground_value_noise(p + vec2<f32>(5.7, 9.2)));
        at += (bend - vec2<f32>(0.5)) * 0.32;
    }
    let uv = (at - ground.bounds.xy) * ground.bounds.z / ground.info.xy;
    var w = textureSampleLevel(ground_mask, ground_sampler, uv, 0.0) * 2.0;
    for (var i = 0u; i < 4u; i++) {
        let s = ground.shade[i];
        if s.z > 0.5 {
            w = with_part(w, i, w[i] * (1.0 - smoothstep(s.x, s.y, lit)));
        }
    }
    return w;
}
// The piece of the cover's tile `tile` at `game` where `share` of its
// pieces lie. Its level is the first that holds that share. A piece of it
// shows if it fell early enough (its rank is under the share); otherwise
// the level under it shows. The second tile is turned 30 degrees and
// shifted.
fn ground_cover_tile(game: vec2<f32>, share: f32, tile: u32, across: vec2<f32>, along: vec2<f32>) -> CoverPiece {
    let angle = f32(tile) * 0.5236;
    let turn = mat2x2<f32>(cos(angle), sin(angle), -sin(angle), cos(angle));
    let k = ground.cover.w;
    let at = (turn * game) * k + f32(tile) * vec2<f32>(0.37, 0.71);
    let dx = (turn * across) * k;
    let dy = (turn * along) * k;
    let levels = u32(ground.cover.y);
    var upper = levels - 1u;
    for (var i = 0u; i < levels; i++) {
        if ground.cover_levels[i] >= share {
            upper = i;
            break;
        }
    }
    let first = tile * levels;
    var piece = CoverPiece(vec3<f32>(0.0), vec4<f32>(0.5, 0.5, 0.0, 1.0), false, 0.0);
    // How much of the cover lies within a few centimetres, from the level's
    // blurred alpha.
    let fill = clamp(share / ground.cover_levels[upper], 0.0, 1.0);
    // Near (about 5 cm) and wider (about 15 cm), the wider one softer.
    let near = textureSampleLevel(ground_cover, ground_surface_sampler, at, first + upper, 5.0).a;
    let wide = textureSampleLevel(ground_cover, ground_surface_sampler, at, first + upper, 6.5).a;
    piece.around = max(near, 0.6 * wide) * fill;
    var colour = textureSampleGrad(ground_cover, ground_surface_sampler, at, first + upper, dx, dy);
    var data = textureSampleGrad(ground_cover_data, ground_surface_sampler, at, first + upper, dx, dy);
    if !(colour.a > 0.5 && data.a < share) && upper > 0u {
        colour = textureSampleGrad(ground_cover, ground_surface_sampler, at, first + upper - 1u, dx, dy);
        data = textureSampleGrad(ground_cover_data, ground_surface_sampler, at, first + upper - 1u, dx, dy);
    } else if !(colour.a > 0.5 && data.a < share) {
        return piece;
    }
    if colour.a > 0.5 {
        piece.colour = colour.rgb;
        // The normal back from the tile's turn to the ground's.
        let n = transpose(turn) * (data.rg * 2.0 - 1.0);
        piece.data = vec4<f32>(n * 0.5 + 0.5, data.b, data.a);
        piece.there = true;
    }
    return piece;
}
// The cover's piece at `game` where `share` of it lies, from its tiles: the
// highest piece of the two, each tile showing a little over half.
fn ground_cover_piece(game: vec2<f32>, share: f32, across: vec2<f32>, along: vec2<f32>) -> CoverPiece {
    let tiles = u32(ground.cover.z);
    let each = select(share, share * ground.cover_look.y, tiles > 1u);
    var best = ground_cover_tile(game, each, 0u, across, along);
    if tiles > 1u {
        let other = ground_cover_tile(game, each, 1u, across, along);
        if other.there && (!best.there || other.data.b > best.data.b) {
            let around = max(best.around, other.around);
            best = other;
            best.around = around;
        } else {
            best.around = max(best.around, other.around);
        }
    }
    return best;
}
// The map of the distances to the area's lines (`line_map.rs`), long cracks
// that cross the whole ground.
@group(constants::MATERIAL_BIND_GROUP) @binding(84) var ground_lines: texture_2d<f32>;
// The nearest line: the metres to it, the way to it, and its strength.
struct GroundLine {
    away: f32,
    toward: vec2<f32>,
    share: f32,
}
fn ground_lines_on() -> bool {
    return ground.lines[1].x > 0.0;
}
fn ground_line(game: vec2<f32>) -> GroundLine {
    let uv = (game - ground.lines[0].xy) * ground.lines[0].zw;
    if any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) {
        return GroundLine(1000.0, vec2<f32>(0.0), 0.0);
    }
    let texel = textureSampleLevel(ground_lines, ground_sampler, uv, 0.0);
    let way = (texel.xy * 2.0 - 1.0) * ground.lines[2].w;
    let far = texel.z * ground.lines[3].w;
    let near = length(way);
    // Halfway between two lines their ways cancel out, so the blended
    // distance keeps the way from reading as a line there.
    let reach = ground.lines[2].w;
    let away = mix(max(near, far - 0.1), far, smoothstep(0.5 * reach, 0.85 * reach, far));
    return GroundLine(away, way / max(near, 1.0e-4), texel.w * 2.0);
}
// The noises that break up the ground beside a line and in its crack.
struct LineNoises {
    // How far the broken band reaches, and where it has gaps.
    rag: f32,
    gaps: f32,
    // Where the crack narrows, and where dust fills it.
    pinch: f32,
    dust: f32,
    // Fine crumbs at three sizes, each from two turned grids, so that the
    // squares of neither show: x and y chip the crack's edge, z lies on its
    // floor.
    crumbs: vec3<f32>,
}
// How many of the noises the band beside a line needs, and how many there are.
const BAND_NOISES: i32 = 3;
const LINE_NOISES: i32 = 13;
// The first `count` noises at `game`. One loop with one call of the noise,
// because the graphics driver compiles a copy of it for each call.
fn ground_line_noises(game: vec2<f32>, count: i32) -> LineNoises {
    var out = LineNoises(0.35, 0.0, 0.0, 0.0, vec3<f32>(0.0));
    for (var i = 0; i < count; i++) {
        var p = game;
        switch i {
            case 0: { p = game * 1.7; }
            case 1: { p = game * 7.3; }
            case 2: { p = game * 0.53 + vec2<f32>(7.7, 2.6); }
            case 3: { p = game * 1.3 + vec2<f32>(1.3, 6.1); }
            case 4: { p = game * 4.7; }
            case 5: { p = game * 0.7 + vec2<f32>(4.4, 1.9); }
            case 6: { p = game * 1.9; }
            default: {
                // The size goes into the turn first. Another order rounds
                // the point differently, which moves the cracks' edges.
                let size = select(select(0.5, 0.8, i < 11), 0.33, i < 9);
                if (i & 1) == 1 {
                    let turn = vec2<f32>(0.82, 0.57) * size;
                    p = vec2<f32>(turn.x * game.x - turn.y * game.y, turn.y * game.x + turn.x * game.y) * 61.0;
                } else {
                    let turn = vec2<f32>(0.34, 0.94) * size;
                    p = vec2<f32>(turn.x * game.x + turn.y * game.y, turn.x * game.y - turn.y * game.x) * 113.0 + vec2<f32>(3.1, 8.7);
                }
            }
        }
        let n = ground_value_noise(p);
        switch i {
            case 0: { out.rag += 0.8 * n; }
            case 1: { out.rag += 0.5 * n; }
            case 2: { out.gaps = n; }
            case 3: { out.pinch = 0.6 * n; }
            case 4: { out.pinch += 0.4 * n; }
            case 5: { out.dust = 0.45 * n; }
            case 6: { out.dust += 0.55 * n; }
            default: {
                let part = select(0.45, 0.55, (i & 1) == 1) * n;
                out.crumbs += select(vec3<f32>(0.0), vec3<f32>(part), vec3<i32>((i - 7) / 2) == vec3<i32>(0, 1, 2));
            }
        }
    }
    return out;
}
// How broken the ground beside `line` is, from 0 to 1: a ragged band with
// gaps. `noises` holds the first `BAND_NOISES` at least.
fn ground_line_band(line: GroundLine, noises: LineNoises) -> f32 {
    let gaps = smoothstep(0.25, 0.5, noises.gaps);
    let reach = max(ground.lines[1].w * noises.rag * min(line.share, 1.0), 0.01);
    return (1.0 - smoothstep(0.55 * reach, reach, line.away)) * gaps * smoothstep(0.05, 0.4, line.share);
}
// The crack of `line` for a footprint of `width` metres where the share
// `dusty` of the ground is dusty: x how far the point is inside it, from 0 to
// 1, y how much dust fills it, z the metres past its edge. `noises` holds all
// of them.
fn ground_split(line: GroundLine, noises: LineNoises, width: f32, dusty: f32) -> vec3<f32> {
    let share = mix(ground.lines[1].z, max(ground.lines[1].z, 0.68), dusty);
    let fill = smoothstep(0.72 - 0.62 * share, 1.02 - 0.62 * share, noises.dust);
    // The crack narrows as the dust fills it, so it does not stop at once.
    let half = 0.5 * ground.lines[1].x * line.share * mix(0.4, 1.8, smoothstep(0.2, 0.85, noises.pinch)) * mix(1.0, 0.34, fill);
    let chips = (noises.crumbs.x - 0.5) * (0.6 * half + 0.012) + (noises.crumbs.y - 0.5) * 0.006;
    let past = line.away + chips - half;
    let soft = max(0.0025, 0.6 * width);
    // A crack thinner than the footprint covers only its share of it.
    let inside = (1.0 - smoothstep(-soft, soft, past)) * min(1.0, 2.0 * half / max(width, 1.0e-4)) * smoothstep(0.03, 0.15, line.share);
    return vec3<f32>(inside, fill, past);
}
// The share of the ground's dusty layer at the weights `w`.
fn ground_dusty(w: vec4<f32>) -> f32 {
    let layer = i32(ground.lines[5].y) - 1;
    if layer < 0 {
        return 0.0;
    }
    return clamp(w[u32(layer)], 0.0, 1.0);
}
// The relief `height` with the cracks of the lines cut into it. Beside them
// the relief's own differences grow by `lines[5].x`, so its plates lift.
fn ground_split_height(height: f32, game: vec2<f32>, width: f32, dusty: f32) -> f32 {
    let line = ground_line(game);
    if line.away > max(ground.lines[1].x * 2.0 + 0.05, 2.0 * ground.lines[1].w) {
        return height;
    }
    let noises = ground_line_noises(game, LINE_NOISES);
    let grow = 1.0 + (ground.lines[5].x - 1.0) * ground_line_band(line, noises) * (1.0 - 0.6 * dusty);
    let lifted = 0.62 + (height - 0.62) * grow;
    let split = ground_split(line, noises, width, dusty);
    let crumbs = 0.3 * smoothstep(0.5, 0.75, noises.crumbs.z);
    let bottom = mix(0.62 - ground.lines[1].y + crumbs, lifted - 0.2, smoothstep(0.5, 1.0, split.y));
    // Dust lies in a wide, shallow hollow where it fills the crack.
    let worn = (0.05 + 0.08 * max(dusty, split.y)) * exp(-max(split.z, 0.0) / mix(0.014, 0.035, split.y)) * min(line.share, 1.0);
    return clamp(mix(lifted - worn, bottom, split.x), 0.0, 1.0);
}
// `v` with `value` as its part `i`. A loop whose count is only known while the
// shader runs must write a vector this way: Direct3D's older compiler refuses
// `v[i] = value` there (docs/MAIN-SHADER.md, "Under D3D12").
fn with_part(v: vec4<f32>, i: u32, value: f32) -> vec4<f32> {
    return select(v, vec4<f32>(value), vec4<u32>(0u, 1u, 2u, 3u) == vec4<u32>(i));
}

// The ground's blended height at `game`, from 0 (its deepest) to 1 (its
// top), with the layers' weights `w` of the pixel and its footprint.
fn ground_height(game: vec2<f32>, w: vec4<f32>, across: vec2<f32>, along: vec2<f32>) -> f32 {
    let count = u32(ground.info.w);
    var height = vec4<f32>(0.0);
    var stand = vec4<f32>(-1.0e9);
    var highest = -1.0e9;
    for (var i = 0u; i < count; i++) {
        if ground.colours[i].w < 0.5 && w[i] > GROUND_LAYER_COUNTS {
            let t = ground.tiles[i];
            let tall = ground_layer_texel(game * t, i, across * t, along * t, false).colour.a;
            let top = min(w[i], 1.0) + tall * ground.blend.x;
            height = with_part(height, i, tall);
            stand = with_part(stand, i, top);
            highest = max(highest, top);
        }
    }
    var sum = 0.0;
    var total = 0.0;
    for (var i = 0u; i < count; i++) {
        let share = ground_layer_share(w[i], stand[i], highest);
        sum += height[i] * share;
        total += share;
    }
    let height_here = sum / max(total, 1.0e-5);
    if ground_lines_on() {
        return ground_split_height(height_here, game, max(length(across), length(along)), ground_dusty(w));
    }
    return height_here;
}
// A surface layer's colour (with its height in alpha) and its pbr texels.
struct GroundTexel {
    colour: vec4<f32>,
    pbr: vec4<f32>,
}
// An opt-in floor of loose sand. Work in metres along and across the wind.
// Each band is centred at zero. Filtering one band leaves the others intact.
// The canvas and the floor use this same field, including at a pressed boot.
fn sand_noise(p: vec2<f32>) -> f32 {
    // Hash four neighbouring cells before interpolation. The fractional
    // part is taken before the products so millimetre cells stay distinct.
    let cell = floor(p);
@if(SAND_RELIEF) {
    if STORED_NOISE {
        let kept = textureGather(1, sand_cells, ground_surface_sampler, (cell + 1.0) / SAND_CELLS);
        let part = p - cell;
        let ease = part * part * (3.0 - 2.0 * part);
        return mix(mix(kept.w, kept.z, ease.x), mix(kept.x, kept.y, ease.x), ease.y);
    }
}
    let xy = fract(cell.xyxy * vec4<f32>(0.1031, 0.0973, 0.1031, 0.0973)
        + vec4<f32>(0.0, 0.0, 0.1031, 0.0973));
    let x = xy.xzxz;
    let y = xy.yyww;
    let h = fract((x + 17.73) * (y + 31.32) * (x + y + 1.71));
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(mix(h.x, h.y, u.x), mix(h.z, h.w, u.x), u.y);
}

// The random value of one cell of `sand_noise`.
fn sand_hash(cell: vec2<f32>) -> f32 {
    let at = fract(cell * vec2<f32>(0.1031, 0.0973));
    return fract((at.x + 17.73) * (at.y + 31.32) * (at.x + at.y + 1.71));
}

fn sand_bands(p: vec2<f32>, width: f32) -> vec4<f32> {
    let drift = ground_value_noise(p * vec2<f32>(0.034, 0.051));
    let bend = ground_value_noise(p * vec2<f32>(0.106, 0.14) + vec2<f32>(3.7, 9.1));
    let wave = p.x / 31.0 + 0.84 * drift + 0.12 * bend;
    let ridge = abs(fract(wave) - 0.5);
    let back = 1.0 - 2.0 * sqrt(ridge * ridge + 0.00022);
    let swell = back * back * (1.6 - 0.6 * back) - 0.38;
    let fold = ground_value_noise(p * vec2<f32>(0.36, 0.68) + vec2<f32>(11.3, 0.5));
    // Two wind-scoured scales survive once individual ripples fall
    // below a pixel. Bend the long crest over tens of metres, then
    // let shorter, crossing ridges fragment on exposed flanks.
    let sweep = p.x + 3.5 * drift + 1.7 * bend + 0.53 * fold + 0.085 * p.y;
    let dune = 0.5 + 0.5 * cos(6.2831853 * (sweep * 0.38 + 0.11 * fold));
    let scarp = abs(fract(sweep * 0.103 - 0.019 * p.y + 0.24 * drift) - 0.5);
    let lip = 1.0 - 2.0 * sqrt(scarp * scarp + 0.0009);
    let on_slope = smoothstep(0.035, 0.24, width);
    let bank = (bend - 0.5) * 0.6 + (fold - 0.5) * 0.4
        + (0.18 + 0.13 * drift) * (dune * dune - 0.375) * (1.0 - smoothstep(0.19, 0.74, width))
        + (0.34 + 0.31 * on_slope) * (lip * lip - 0.33);
    var ripple = 0.0;
    var grit = 0.0;
    if width < 0.142 {
        // Two trains drift in and out of phase. A vanishing amplitude
        // produces a fork without a discontinuity in height or slope.
        let small = sand_noise(p * vec2<f32>(1.12, 1.49));
        let curl = sand_noise(p * vec2<f32>(0.50, 0.94) + vec2<f32>(4.5, 5.3));
        let skew = sand_noise(p * vec2<f32>(2.6, 3.8));
        let reach = p.x + 1.35 * bend + 0.54 * fold + 0.15 * small + 0.39 * curl + 0.037 * skew;
        let eddy = sand_noise(p * vec2<f32>(0.31, 0.37) + vec2<f32>(9.4, 7.3));
        let a = 6.2831853 * (reach * 3.48 + p.y * 0.054);
        let b = 6.2831853 * (reach * 2.42 - p.y * 0.128 + 0.83 * fold + 0.48 * curl);
        let weight = 0.06 + 0.88 * sand_noise(p * vec2<f32>(0.57, 0.77));
        let combined = mix(vec2<f32>(cos(a), sin(a)), vec2<f32>(cos(b), sin(b)), weight);
        // Preserve the ridge as the two directions meet. Only the
        // immediate neighbourhood of a fork loses its height.
        let pair = combined * inverseSqrt(0.098 + dot(combined, combined));
        let sharpen = 1.0 - smoothstep(0.012, 0.049, width);
        // A short slip face lies downwind of phase zero. Ease the
        // trough, but keep the one-sided slopes at the crest distinct.
        let phase = fract(atan2(pair.y, pair.x + 0.00001) * 0.15915494 + 1.0);
        let slip = 0.19 + 0.18 * eddy;
        let ramp = min(phase / slip, (1.0 - phase) / (1.0 - slip));
        let saw = (1.56 * (1.0 - ramp) * (1.0 - 0.48 * ramp) - 0.65) * length(pair);
        let crest = mix(0.65 * pair.x, saw, 0.81 * sharpen);
        let exposure = 0.18 + 0.82 * smoothstep(0.16, 0.83, 0.58 * fold + 0.39 * eddy + 0.17 * swell + 0.16 * curl);
        ripple = 0.46 * crest * exposure * (1.0 - smoothstep(0.029, 0.142, width));
    }
    // Traced sand takes its fine grain from its grain picture
    // (`sand_grain`), not from this noise.
@if(!SAND_RELIEF) {
    if width < 0.009 {
        grit = (sand_noise(p * 175.0) - 0.5 + 0.46 * (sand_noise(p * 271.0) - 0.5)) * (1.0 - smoothstep(0.0016, 0.009, width));
    }
}
    return vec4<f32>(swell, bank, ripple, grit);
}

fn sand_surface(game: vec2<f32>, width: f32, layer: u32, with_pbr: bool) -> GroundTexel {
    let flow = normalize(ground.hex_look.zw);
    let side = vec2<f32>(-flow.y, flow.x);
    let p = vec2<f32>(dot(game, flow), dot(game, side));
    let d = clamp(width * 0.42, 0.0017, 0.18);
    var h = vec4<f32>(0.0);
    var down_wind = vec4<f32>(0.0);
    var cross_wind = vec4<f32>(0.0);
    // Here, a step down the wind and a step across it, with one call.
    for (var i = 0; i < select(1, 3, with_pbr); i++) {
        let bands = sand_bands(p + vec2<f32>(select(0.0, d, i == 1), select(0.0, d, i == 2)), width);
        switch i {
            case 0: { h = bands; }
            case 1: { down_wind = bands; }
            default: { cross_wind = bands; }
        }
    }
    // Keep the apparent dune relief within the floor's contact range.
    // For illumination the long wavelengths instead use metre-scale slopes.
    let height = clamp(0.52 + dot(h, vec4<f32>(0.18, 0.13, 0.88, 0.037)), 0.04, 0.96);
    var result = GroundTexel(vec4<f32>(0.0, 0.0, 0.0, height), vec4<f32>(0.5, 0.5, 0.8, 1.0));
    if with_pbr {
        let dx = (down_wind - h) / d;
        let dy = (cross_wind - h) / d;
        let metres = vec4<f32>(1.64, 0.37, 0.053, 0.00115);
        let slope = flow * dot(dx, metres) + side * dot(dy, metres);
        // Group grains into small irregular clusters. Their normal is
        // filtered separately from the centimetre-scale surface.
        let chip = sand_noise(p * 89.0);
        let micro = vec2<f32>(chip, sand_noise(p * 93.0 + vec2<f32>(8.7, 17.4))) - vec2<f32>(0.5);
        let detail = (1.0 - smoothstep(0.003, 0.019, width)) * 0.39;
        let n = normalize(vec3<f32>(-slope + micro * detail, 1.0));
        let base = textureSampleLevel(ground_surfaces, ground_surface_sampler, vec2<f32>(0.5), layer, 16.0).rgb;
        // A low-angle contribution preserves the lee under a high sun.
        let flank = clamp(dot(dx.xyz, vec3<f32>(1.55, 0.23, 0.049)), -0.65, 0.68);
        // Troughs hold darker, coarser sediment. Keep a narrow sunward edge.
        let lee = smoothstep(0.06, 0.59, -flank);
        let edge = smoothstep(0.16, 0.55, flank) * smoothstep(0.02, 0.30, h.z);
        let mids = (sand_noise(p * 43.0) - 0.5) * (1.0 - smoothstep(0.006, 0.032, width));
        let coarse = (sand_noise(p * 15.0) - 0.5) * (1.0 - smoothstep(0.021, 0.084, width));
        // The smaller wave train rides up the long face and dies on the lee.
        let sub = sin(6.2831853 * (p.x * 8.7 + 1.38 * h.y + 0.39 * sand_noise(p * 3.1)));
        let capillary = sub * smoothstep(-0.15, 0.12, flank) * (1.0 - smoothstep(0.008, 0.042, width));
        let tone = 0.93 + 0.072 * capillary + 0.14 * mids + 0.093 * coarse + 0.24 * flank - 0.12 * lee + 0.21 * edge + 0.19 * h.x + 0.47 * h.z + 0.28 * h.y + 0.21 * h.w
            + 0.14 * (sand_noise(p * vec2<f32>(2.7, 4.1)) - 0.5) * (1.0 - smoothstep(0.11, 0.38, width))
            + 0.42 * detail * (chip - 0.5) - 0.23 * detail * smoothstep(0.78, 0.92, chip) * lee;
        let tint = vec3<f32>(1.0, 1.0 + 0.21 * flank, 1.17 + 0.24 * flank);
        result.colour = vec4<f32>(base * tint * tone, height);
        result.pbr = vec4<f32>(n.xy * 0.5 + 0.5, 0.88 + 0.16 * h.w, 0.94 + 0.10 * h.z);
    }
    return result;
}

@if(SAND_RELIEF) {
// A jittered mineral inclusion in a patch of fine sand. Rotate each
// population in world space. As a pixel covers many grains, their
// aggregate contrast falls away into the colour of the underlying bed.
fn sand_mineral(q: vec2<f32>, footprint: f32) -> vec3<f32> {
    let cell = vec2<u32>(vec2<i32>(floor(q)));
    var bits = (cell.x * 1597334677u) ^ (cell.y * 3812015801u);
    bits = (bits ^ (bits >> 16u)) * 2246822519u;
    bits = bits ^ (bits >> 13u);
    let offset = vec2<f32>(f32(bits & 255u), f32((bits >> 8u) & 255u)) / 255.0;
    let centre = 0.30 + 0.40 * offset;
    let radius = length(fract(q) - centre);
    let size = 0.13 + 0.14 * f32((bits >> 16u) & 255u) / 255.0;
    let edge = clamp(0.35 * footprint, 0.035, 0.15);
    let coverage = (1.0 - smoothstep(size - edge, size + edge, radius))
        * smoothstep(0.04, 0.19, footprint) * (1.0 - smoothstep(0.39, 1.15, footprint));
    let mineral = f32(bits >> 24u) / 255.0;
    let tint = mix(ground.sand_look.mineral_dark.rgb, ground.sand_look.mineral_light.rgb, mineral);
    return tint * coverage;
}

// Where along its train a swell has its crest, and how far its painted shade
// reaches past the crest, for the lowest and for the highest swell, all as
// shares of the way from trough to trough. The shade of a high crest reaches
// past the foot of the raised swell into the hollow, or a crest seen from its
// long side would hide all of it. `sand_relief.rs` has the same numbers.
const PAINTED_CREST: f32 = 0.76;
const PAINTED_SHADE: vec2<f32> = vec2<f32>(0.24, 0.38);

// One train of low swells: a long windward side, a sharp edge and a short
// steep side. `run` is the way down the wind, `size` how large the swell is
// here. x is its height, y how strong the ripples on it are, z its steep side.
fn sand_train(run: f32, spacing: f32, size: f32) -> vec3<f32> {
    let back = 1.0 - mix(PAINTED_SHADE.x, PAINTED_SHADE.y, size);
    let f = fract(run / spacing - PAINTED_CREST + back);
    if f < back {
        let up = f / back;
        let keep = 1.0 - size * (0.16 * (1.0 - smoothstep(0.04, 0.24, f)) + 0.06 * smoothstep(back - 0.14, back, f));
        return vec3<f32>(size * up * up * (1.35 - 0.35 * up), keep, 0.0);
    }
    let down = (1.0 - f) / (1.0 - back);
    let fall = 1.0 - down;
    // The sand falls steepest right under the edge and runs out in a long foot,
    // where its shade ends.
    // The steep side keeps low ripples, fainter on a high swell. Their
    // strength meets the long side's at the edge and at the foot, or the sand
    // would step up and down there.
    let slip = size * smoothstep(0.0, 0.04, fall) * (1.0 - smoothstep(0.45, 0.96, fall));
    return vec3<f32>(size * down * down * (0.70 + 0.30 * down),
        (1.0 - size * mix(0.06, 0.16, fall)) * (1.0 - 0.45 * smoothstep(0.32, 0.80, 1.4 * size * down) * smoothstep(0.0, 0.08, fall)), slip);
}

// Where the swells stand along and across the wind.
const SWELL_SHIFT_M: vec2<f32> = vec2<f32>(-13.0, 9.0);

// Where `at` (metres down the wind and across it) lies on the two trains of
// swells: x and y the way down the wind on the large and on the small train,
// z and w how large their swells are there. `SandFloor::lines` is the game's
// copy.
fn sand_lines(at: vec2<f32>) -> vec4<f32> {
    let p = at + SWELL_SHIFT_M;
    let bend = 1.7 * sin(0.17 * p.y + 0.9) + 1.5 * sin(0.079 * p.y - 0.047 * p.x + 1.3) + 0.55 * sin(0.43 * p.y - 0.11 * p.x + 2.1) + 0.24 * sin(1.07 * p.y + 0.33 * p.x);
    let a = smoothstep(-0.60, 1.25, 0.85 * sin(0.27 * p.y + 0.21 * p.x + 0.6) + 0.45 * sin(0.49 * p.y - 0.17 * p.x + 2.7));
    let b = smoothstep(-0.35, 1.30, 0.85 * sin(0.33 * p.y - 0.24 * p.x + 3.6) + 0.45 * sin(0.58 * p.y + 0.15 * p.x + 0.2));
    return vec4<f32>(p.x + bend + 1.2 * sin(0.15 * p.x + 0.08 * p.y),
        p.x - 0.21 * p.y + 0.7 * sin(0.38 * p.y + 1.7) + 0.35 * sin(0.9 * p.y - 0.2 * p.x), a, b * (1.0 - 0.6 * a));
}

// The low swells of the walking ground as they are painted, `at` in metres
// down the wind and across it. Two trains overlap, and each swell fades out
// along its crest. The height is from 0 to 1. `SandFloor::form` is the game's
// copy.
fn sand_form(at: vec2<f32>) -> vec3<f32> {
    let lines = sand_lines(at);
    let large = sand_train(lines.x, 9.4, lines.z);
    let small = sand_train(lines.y, 6.3, lines.w);
    return vec3<f32>(0.8 * large.x + 0.44 * small.x, large.y * small.y, max(large.z, small.z));
}

// The length of the steep side of a large and of a small raised swell in
// metres, and how far a crest is rounded, as a share of its height.
// `sand_rise.rs` has the same numbers.
const SWELL_LEE_M: vec2<f32> = vec2<f32>(1.7, 1.2);
const SWELL_ROUND: f32 = 0.2;

// One raised swell of height 1: a long gentle side, a rounded crest and a
// steep side `lee_m` long. `run` is the way down the wind.
fn swell_ridge(run: f32, spacing: f32, lee_m: f32) -> f32 {
    let lee = lee_m / spacing;
    let f = fract(run / spacing + 1.0 - lee - PAINTED_CREST);
    let up = f / (1.0 - lee);
    let down = (1.0 - f) / lee;
    let back = up * up * (1.35 - 0.35 * up);
    let face = down * down * (0.70 + 0.30 * down);
    let near = max(0.0, SWELL_ROUND - abs(back - face));
    return min(back, face) - 0.25 * near * near / SWELL_ROUND;
}

// The raised swells' height, from 0 to 1. Their crests lie on the edges where
// the painted shade starts. `sand_rise.rs` has the game's copy.
fn swell_shape(at: vec2<f32>) -> f32 {
    let lines = sand_lines(at);
    return 0.8 * lines.z * swell_ridge(lines.x, 9.4, SWELL_LEE_M.x) + 0.44 * lines.w * swell_ridge(lines.y, 6.3, SWELL_LEE_M.y);
}

// The metres that a swell of height 1 (`swell_shape`) is raised by in the drawn
// mesh at `game` (game X and Y). `SandRise::at` is the game's copy.
fn sand_rise_m(game: vec2<f32>) -> f32 {
    let look = ground.sand_rise[0];
    if look.x == 0.0 {
        return 0.0;
    }
    var height = look.x * (1.0 - smoothstep(look.y, look.z, distance(game, ground.sand_field.xy)));
    for (var i = 1; i < 17; i += 2) {
        let ends = ground.sand_rise[i];
        let place = ground.sand_rise[i + 1];
        if place.z == 0.0 || height <= 0.0 {
            break;
        }
        let line = ends.zw - ends.xy;
        let along = clamp(dot(game - ends.xy, line) / max(dot(line, line), 1.0e-6), 0.0, 1.0);
        height *= smoothstep(place.x, place.x + place.y, distance(game, ends.xy + line * along));
    }
    return height;
}

// How far the drawn sand stands over the floor at `game`, in metres.
fn sand_rise(game: vec2<f32>) -> f32 {
    let height = sand_rise_m(game);
    if height <= 0.0 {
        return 0.0;
    }
    let wind = normalize(ground.hex_look.zw);
    let rel = game - ground.sand_field.xy;
    return height * swell_shape(vec2<f32>(dot(rel, wind), dot(rel, vec2<f32>(-wind.y, wind.x))));
}

// `sand_rise` at `game` and how it rises along world X and Z.
fn sand_risen(game: vec2<f32>) -> vec3<f32> {
    let reach = ground.sand_rise[0].z;
    let from_centre = game - ground.sand_field.xy;
    if ground.sand_rise[0].x == 0.0 || dot(from_centre, from_centre) >= reach * reach {
        return vec3<f32>(0.0);
    }
    if STORED_RISE {
        return textureSampleLevel(sand_rises, ground_surface_sampler, from_centre / (2.0 * reach) + 0.5, 0.0).xyz;
    }
    return sand_rise_exact(game);
}

fn sand_rise_exact(game: vec2<f32>) -> vec3<f32> {
    let d = vec2<f32>(0.05, 0.0);
    return vec3<f32>(sand_rise(game),
        vec2<f32>(sand_rise(game + d) - sand_rise(game - d), sand_rise(game - d.yx) - sand_rise(game + d.yx)) / (2.0 * d.x));
}

// Keep the same crest positions beyond the depth trace. Mirror the field
// outside its bounds, so a distant slope never samples a clamped border.
// Return the raw height and both components of its spline gradient.
fn sand_deposit(p: vec2<f32>) -> vec3<f32> {
    let size = vec2<f32>(textureDimensions(sand_ripples)) - 1.0;
    let q = (p * ground.sand_field.z + 0.5 * (size + 1.0)) / size;
    let folded = fract(q * 0.5) * 2.0 - 1.0;
    let tex = (1.0 - abs(folded)) * size;
    let c = round(tex);
    let u = tex - c;
    let wx = vec3<f32>(0.5*(0.5-u.x)*(0.5-u.x),0.75-u.x*u.x,0.5*(0.5+u.x)*(0.5+u.x));
    let wy = vec3<f32>(0.5*(0.5-u.y)*(0.5-u.y),0.75-u.y*u.y,0.5*(0.5+u.y)*(0.5+u.y));
    let sx = vec3<f32>(u.x-0.5,-2.0*u.x,u.x+0.5);
    let sy = vec3<f32>(u.y-0.5,-2.0*u.y,u.y+0.5);
    var field = vec3<f32>(0.0);
    for (var i = 0; i < 3; i++) {
        for (var j = 0; j < 3; j++) {
            let at = clamp(vec2<i32>(c)+vec2<i32>(i-1,j-1),vec2<i32>(0),vec2<i32>(size));
            let h = f32(textureLoad(sand_ripples,at,0).r) * ground.sand_field.w;
            field += h * vec3<f32>(wx[i]*wy[j],sx[i]*wy[j],wx[i]*sy[j]);
        }
    }
    return vec3<f32>(field.x, -sign(folded)*field.yz*ground.sand_field.z);
}

// `sand_deposit` over the ground that a pixel covers, `dx` by `dy` in the
// field's own frame.
fn sand_drifted(p: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>) -> vec3<f32> {
    if !STORED_SLOPES {
        return sand_deposit(p);
    }
    let folded = fract((p * ground.sand_layer.z + 0.5) * 0.5) * 2.0 - 1.0;
    let texel = textureSampleGrad(sand_slopes, ground_surface_sampler, 1.0 - abs(folded),
        dx * ground.sand_layer.z, dy * ground.sand_layer.z).xyz;
    return vec3<f32>(texel.x * ground.sand_layer.y, -sign(folded) * (texel.yz * 2.0 - 1.0) * SLOPE_RANGE);
}

// How much of the wind's ripples there is at `game` (game X and Y): 1 on loose
// sand, and 0 where another layer, such as trodden ground, covers it. In a
// file whose layers are all loose sand, or none, it is 1 everywhere.
fn ripples_there(game: vec2<f32>) -> f32 {
    if all(ground.loose > vec4<f32>(0.5)) || all(ground.loose < vec4<f32>(0.5)) {
        return 1.0;
    }
    return ground_loose(ground_weights_at(game, 1.0));
}

// `sand_form`, from its map where that reaches.
fn sand_swells(at: vec2<f32>) -> vec3<f32> {
    let uv = at * ground.sand_layer.z + 0.5;
    if STORED_SLOPES && ground.sand_layer.z > 0.0 && all(abs(uv - 0.5) < vec2<f32>(0.499)) {
        return vec3<f32>(textureSampleLevel(sand_painted, ground_surface_sampler, uv, 0.0).x, textureSampleLevel(sand_forms, ground_surface_sampler, uv, 0.0).yz);
    }
    return sand_form(at);
}

// What the slopes' map holds at most, either way from 0.
const SLOPE_RANGE: f32 = 1.0;

// A long stoss and a short slip face meet at a sinuous divide.
// Offset the two drift scales independently to leave open interdunes.
fn sand_divide(p: vec2<f32>) -> vec3<f32> {
    let wind = sand_noise(p * vec2<f32>(0.029,0.041));
    let head = sand_noise(p * vec2<f32>(0.062,0.088)+vec2<f32>(8.1,1.3));
    let run = p.x + 14.0*wind + 3.6*head + 0.12*p.y;
    let main = fract(run/28.0 + 0.31) - 0.5;
    let small = fract((p.x + 2.8*head - 0.17*p.y + 0.61*sin(p.y*0.62))/6.9) - 0.5;
    let lee = smoothstep(-0.005,0.005,main)*(1.0-smoothstep(0.055,0.23,main));
    let rim = exp(-abs(main+0.009)*65.0);
    let tail = smoothstep(0.34,0.82,head);
    let drift = smoothstep(-0.018,0.018,small)*(1.0-smoothstep(0.02,0.26,small));
    let horizon = 0.55 + 0.45*smoothstep(0.06,0.77,wind);
    return vec3<f32>(lee*horizon, rim*horizon, tail*drift);
}

// Shared by the two direct sun paths and the forward-scattering term.
// It follows the filtered surface, so glints never reveal a distant tile.
var<private> sand_summit: f32;
// How far a point lies on the steep side of a swell, where no grain glints.
var<private> sand_shelter: f32;
// How much of the pixel lies in a boot's print, once `sand_crest` has run.
var<private> sand_trod: f32;
// How much of the pixel lies in the hole of a creature's print.
var<private> sand_deep: f32;
// How much of the ripples such a print took away.
var<private> sand_calm: f32;
var<private> local_wind: vec2<f32>;
// The untraced terrain is continuous across the rendered ripple field.
// xyz carries its smooth world normal and w its elevation in metres.
var<private> sand_land: vec4<f32>;

// The direction in which the dunes' crests follow one another at `game`, as
// `Dunes::run` in `dunes.rs` turns it: the wind, or the second wind on its
// own side of the area.
fn dune_direction(game: vec2<f32>) -> vec2<f32> {
    let wind = normalize(ground.hex_look.zw);
    let meet = ground.dune_turn[1];
    if meet.z == 0.0 {
        return wind;
    }
    let second = ground.dune_turn[0];
    let delta = dot(game-second.zw,second.xy-wind)+meet.x;
    let turn = 0.5*(1.0-delta*inverseSqrt(delta*delta+meet.y));
    return normalize(mix(wind,second.xy,turn));
}

// A tapering apron in the wind shadow of a fixed obstacle. Return
// deposited fines and the crosswind derivative of the raised centre.
fn sand_wake(delta: vec2<f32>, wind: vec2<f32>, size: vec2<f32>) -> vec2<f32> {
    let run = dot(delta,wind);
    let lateral = dot(delta,vec2<f32>(-wind.y,wind.x));
    let t = clamp(run/size.y,0.0,1.0);
    let radius = size.x*(1.0-0.64*t);
    let y = lateral/radius+0.18*sin(6.0*t);
    let head = smoothstep(-0.15,0.11,run/size.y);
    let mass = head*(1.0-smoothstep(0.13,1.0,t))*exp(-1.6*y*y);
    return vec2<f32>(mass,-0.43*y*mass);
}

// Single dry grains at the size of a pixel, at any distance: two sizes of
// fixed grains fade into one another as the pixel grows. They stay in place
// on the sand and never blur into a smooth skin.
fn sand_speckle(game: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>) -> vec3<f32> {
    // Lean toward the pixel's short side: a grain sized by its long side
    // smears into a hair when the ground is seen at a low angle.
    let long_side = max(length(dx), length(dy));
    let short_side = abs(dx.x * dy.y - dx.y * dy.x) / max(long_side, 0.000001);
    let span = max(pow(short_side, 0.8) * pow(long_side, 0.2), 0.0006);
    let octave = log2(0.55 / span);
    let whole = floor(octave);
    let turn = mat2x2<f32>(vec2<f32>(0.8, 0.6), vec2<f32>(-0.6, 0.8));
    let coarse = turn * game * exp2(whole) + vec2<f32>(whole * 7.3);
    let fine = turn * game * exp2(whole + 1.0) + vec2<f32>(whole * 7.3 + 7.3);
    let far = vec3<f32>(sand_noise(coarse), sand_noise(coarse + vec2<f32>(37.2, 11.8)), sand_noise(coarse + vec2<f32>(5.1, 71.4)));
    let near = vec3<f32>(sand_noise(fine), sand_noise(fine + vec2<f32>(37.2, 11.8)), sand_noise(fine + vec2<f32>(5.1, 71.4)));
    let t = octave - whole;
    let grains = (mix(far, near, t) - vec3<f32>(0.5)) * inverseSqrt(t * t + (1.0 - t) * (1.0 - t));
    return 0.30 * grains * (1.0 - 0.75 * smoothstep(0.006, 0.05, span));
}

// The grain of sand under a traced point (`sand_relief.wesl`) at `game`
// (game X and Y), with the pixel's footprint `dx` by `dy` there, from
// surface layer `layer`'s two pictures, read with those footprints so a
// rim seen side on stays sharp. Its colour takes the sand's contrast and
// colour. `lifted` is 1 where the relief is whole and 0 where it has faded
// out, where the same field continues as a normal map.
fn sand_grain(game: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>, layer: u32, lifted: f32, crest: f32) -> GroundTexel {
    let tile = ground.tiles[layer];
    let uv = game * tile;
    let ch = textureSampleGrad(ground_surfaces, ground_surface_sampler, uv, layer, dx * tile, dy * tile);
    let nr = textureSampleGrad(ground_surfaces_pbr, ground_surface_sampler, uv, layer, dx * tile, dy * tile);
    let mean = textureSampleLevel(ground_surfaces, ground_surface_sampler, vec2<f32>(0.5), layer, 16.0).rgb;
    var grain = mix(mean, ch.rgb, ground.sand_grain.x) * ground.sand_colour.rgb;
    let ground_tone = mean * ground.sand_colour.rgb;
    // One dry grain of its own tone and its own tilt to the light a pixel.
    let grains_at = sand_speckle(game, dx, dy);
    grain *= 1.0 + 0.95 * grains_at.x;
    if ground.sand_spill.y > 0.0 && lifted > 0.0 {
        let span = sqrt(max(abs(dx.x * dy.y - dx.y * dy.x), 0.000000001));
        let turn = mat2x2<f32>(vec2<f32>(0.8, 0.6), vec2<f32>(-0.6, 0.8));
        let fine = sand_mineral(game * 630.0, span * 630.0);
        let coarse = sand_mineral(turn * game * 207.0, span * 207.0);
        let clusters = sand_mineral(turn * turn * game * 61.0, span * 61.0);
        // Coarse lag collects below the lip. The crest carries a
        // finer quartz fraction that survives as colour after filtering.
        let sorting = ground.sand_colour.w;
        let coarse_share = mix(0.72, 0.62 - 0.40 * crest, sorting);
        let dust = mix(1.0, 0.54 + 0.48 * crest, sorting);
        let minerals = dust * fine + coarse_share * coarse
            + mix(0.35, 0.12 - 0.08 * crest, sorting) * clusters;
        grain *= max(vec3<f32>(0.09), 1.0 + minerals * (ground.sand_spill.y * lifted));
    }
    let wash = ground.sand_look.crest_wash.rgb * crest - ground.sand_look.sorted_base.rgb;
    grain *= 1.0 + wash * (ground.sand_colour.w * lifted);
    let wind = normalize(ground.hex_look.zw);
    let side = vec2<f32>(-wind.y, wind.x);
    let p = vec2<f32>(dot(game, wind), dot(game, side));
    let width = max(length(dx), length(dy));
    let rel = game - ground.sand_field.xy;
    let local = vec2<f32>(dot(rel, wind), dot(rel, side));
    let traced = lifted * (1.0 - smoothstep(ground.sand_reach.x, ground.sand_reach.y, max(abs(local.x),abs(local.y))));
    let tall = max(ground.sand_shape.x,0.001);
    let form = sand_swells(local);
    let keep = select(1.0, form.y, ground.sand_shape.w > 0.0) * ripples_there(game);
    // Read the ripple over the ground that the pixel covers. A crest far from
    // the camera would flicker between its lit and its shaded side.
    let reach_long = select(dy, dx, dot(dx, dx) > dot(dy, dy));
    let reach_side = 0.33 * vec2<f32>(dot(reach_long, wind), dot(reach_long, side));
    let spread = reach_side * min(1.0, 0.022 / max(length(reach_side), 0.0001));
    let across = vec2<f32>(dot(dx, wind), dot(dx, side));
    let along = vec2<f32>(dot(dy, wind), dot(dy, side));
    var bare_field: vec3<f32>;
    if STORED_SLOPES {
        // Where a pixel is smaller than the map's texel the field is read in full.
        let fine_share = 1.0 - smoothstep(0.012, 0.020, width);
        if fine_share < 1.0 {
            bare_field = sand_drifted(local, across, along);
        }
        if fine_share > 0.0 {
            bare_field = mix(bare_field, sand_deposit(local), fine_share);
        }
        bare_field *= vec3<f32>(1.0/tall,1.0,1.0);
    } else {
        bare_field = (sand_deposit(local) + sand_deposit(local + spread) + sand_deposit(local - spread))
            * vec3<f32>(1.0/tall,1.0,1.0) / 3.0;
    }
    let deposit = vec3<f32>(mix(0.0215,bare_field.x,keep),bare_field.yz*keep);
    // Opposite sides of the same crest have opposite slopes but
    // the same transport direction. Average their gradient products.
    let ahead = sand_drifted(local+vec2<f32>(0.044,0.0), across, along).yz;
    let behind = sand_drifted(local-vec2<f32>(0.044,0.0), across, along).yz;
    let gx = vec3<f32>(ahead.x,deposit.y,behind.x);
    let gy = vec3<f32>(ahead.y,deposit.z,behind.y);
    let tangent = clamp(dot(gx,gy)/(dot(gx,gx)+0.006),-1.0,1.0);
    local_wind = normalize(wind+side*tangent);
    // Filter across the crests. Long footprints parallel to a crest still
    // resolve its narrow bright rim, even looking down a shallow slope.
    let contour_span = max(abs(dot(dx,wind)),abs(dot(dy,wind)));
    let span = mix(contour_span, max(abs(dot(dx,sand_land.xz*vec2<f32>(-1.0,1.0))),
        abs(dot(dy,sand_land.xz*vec2<f32>(-1.0,1.0))))/max(0.05,length(sand_land.xz)),
        smoothstep(0.15,0.27,length(sand_land.xz))*traced);
    // Keep the traced field and the walking surface together. Outside it
    // use elevation as a continuous phase, even where the hill turns.
    let uphill = vec2<f32>(-sand_land.x,sand_land.z);
    let incline = length(uphill);
    let rise = uphill / max(0.22,sand_land.y);
    let facing = dot(uphill,dune_direction(game))/max(incline,0.001);
    let lee = 1.0-smoothstep(-0.65,0.14,facing);
    let hill = smoothstep(0.060,0.159,incline)*(1.0-traced);
    let floor_share = 1.0-hill;
    let rippled = (1.0 - smoothstep(0.018,0.048,span))*floor_share;
    let resolve = rippled*(1.0-sand_calm);
    // Pigment follows the actual cut surface at a footprint. Use the
    // unattenuated deposit before depth starts to fall toward zero, or
    // a dark trough appears all around the camera at the trace boundary.
    let ridge = mix((deposit.x - 0.025) * 129.0,(crest - 0.365)*3.1,smoothstep(0.93,1.0,traced));
    // The floor of a boot's print lies far under the ripples. It is loose sand
    // of the ground's own tone, and its slopes alone shade it.
    let whole = smoothstep(0.006,0.038,deposit.x);
    let pressed = lifted*max(smoothstep(0.14,0.42,whole-crest),1.0-smoothstep(0.0,0.007,crest));
    let kept = 1.0 - pressed;
    // Ripples that lie flat on a swell's steep side look pressed too, and keep
    // their tone.
    let toned = 1.0 - pressed * sand_trod;
    let relief = resolve * clamp(ridge,-1.0,1.0) * toned;
    let slip = resolve * clamp(deposit.y * 3.2,-1.0,1.0) * (1.0 - traced);
    // Pale, mobile quartz on ridges and a darker ochre lag in the hollows.
    // A longer drift survives between the small near ripples and the
    // dune faces. Filter it independently of the fine wave train.
    let broad = sand_drifted(local * 0.325 + vec2<f32>(11.6,4.7), across * 0.325, along * 0.325)/tall;
    let bank = clamp((broad.x-0.025)*135.0,-1.0,1.0);
    // Grains roll down steep slopes. Retain the dune profile while
    // progressively burying the smaller crosswind trains.
    let repose = smoothstep(0.13,0.44,incline);
    let drift = (floor_share-rippled) * (1.0-smoothstep(0.24,0.66,span));
    // The longer drifts are the ripples' own pattern drawn larger. They wait
    // until the ripples are gone, or both show at once as a zigzag.
    let wide = drift * smoothstep(0.045,0.12,span);
    // The fines that gather behind the area's obstacles.
    var wake = vec2<f32>(0.0);
    for (var i = 0; i < 8; i++) {
        let foot = ground.sand_wakes[i];
        if foot.w == 0.0 { break; }
        wake += sand_wake(game-foot.xy,wind,foot.zw);
    }
    let peak = smoothstep(0.08,0.68,relief) * resolve;
    // Average visible crest area when a pixel covers several ripples.
    let unresolved = max(0.0,floor_share-rippled-drift);
    // Break the ribbon of reflected light where mineral coverage thins.
    let quartz_share = 0.42 + 0.46*sand_noise(p*vec2<f32>(8.0,12.0));
    sand_summit = peak*mix(quartz_share,0.91,smoothstep(0.06,0.15,width))
        + drift*(0.19+0.39*smoothstep(-0.2,0.76,bank)) + (0.105+0.32*smoothstep(-0.53,0.75,bank)*(1.0-smoothstep(0.27,0.49,span)))*unresolved;
    let salts = ground.sand_look.ripple_salt.rgb * (min(relief, 0.60) + 0.51*bank*wide) + ground.sand_look.slip_salt.rgb * slip;
    let powder = (sand_noise(p * 75.0) - 0.5) * (1.0 - smoothstep(0.009,0.032,width));
    let grit = (sand_noise(p * 29.0) - 0.5) * (1.0 - smoothstep(0.023,0.072,width));
    let grains = smoothstep(0.0012,0.006,sqrt(abs(dx.x*dy.y-dx.y*dy.x)));
    grain *= 1.0 + salts * mix(0.077,0.33,grains) + (0.10 * powder + 0.03 * grit) * mix(0.14,1.0,grains);

    // The lee face lies in warm umber shade: deepest right under the lip,
    // where it is steepest, and gone at its foot. The longer drifts carry
    // the same shade once the ripples are smaller than a pixel. A boot
    // that pressed the ripple away took its shade with it.
    let sharp = floor_share*(1.0-smoothstep(0.030,0.105,span))*(1.0-sand_calm);
    // On the shaded side of a swell no sun reaches the ripples' lee, so they
    // darken it less there.
    let far_edge = smoothstep(0.003,0.015,length(reach_long));
    let slipped = smoothstep(0.05,mix(0.46,0.80,far_edge),-deposit.y)*sharp*kept*(1.0-0.60*form.z)
        + 0.40*smoothstep(0.02,0.30,-broad.y)*wide;
    let hollow = smoothstep(0.0,0.010,0.0205-deposit.x)*resolve*kept;
    // In shade the light comes from the whole sky and off the lit sand around
    // it, so grains there show less of their own tone and of their tilt.
    let shaded = select(0.0, smoothstep(0.02, 0.80, form.z), ground.sand_shape.w > 0.0);
    grain = mix(grain, ground_tone, max(0.22*slipped, 0.27*shaded));
    grain *= (1.0 - ground.sand_look.lee.rgb*slipped)*(1.0 - ground.sand_look.hollow.rgb*hollow);
    // A boot turns up slightly darker sand under the pale skin.
    grain *= 1.0 - mix(ground.sand_look.print_fresh.rgb, ground.sand_look.print_trod.rgb, sand_trod)*pressed;
    grain *= 1.0 - ground.sand_look.print_fresh.rgb*sand_deep;
    // Over many metres the wind leaves paler, finer sand on open ground
    // and a deeper ochre where the coarse grains lag behind.
    let field = 0.62*sand_noise(p*vec2<f32>(0.071,0.052)+vec2<f32>(3.1,8.6))
        + 0.38*sand_noise(p*vec2<f32>(0.23,0.17)+vec2<f32>(6.7,2.2));
    // Seen from standing height the ripples' shade averages out over their
    // long lit backs, so the open ground glows.
    // The pixel's short side grows with distance alone, so a low camera does
    // not bring the glow forward onto the ripples at its feet.
    let away = min(length(dx),length(dy));
    let afar = smoothstep(0.0055,0.019,away);
    grain *= 1.0 + ground.sand_look.far_glow.rgb*afar;
    let sorted_field = smoothstep(0.30,0.70,field)-0.5;
    // The swells carry the ground's light and dark places, so this stays faint.
    grain *= 1.0 + ground.sand_look.far_drift.rgb*(0.30*sorted_field+0.28*afar);

    let lag = smoothstep(0.001,0.007,0.025-deposit.x)*resolve*toned;
    let sorted = ground.sand_look.crest_sorted.rgb*peak - ground.sand_look.lag.rgb*lag;
    grain *= 1.0 + ground.sand_colour.w*sorted;
    // Distant dunes keep elongated tongues of pale drift and narrow
    // wind-cut changes of grade when the individual ripples are subpixel.
    let bend = sand_noise(p * vec2<f32>(0.18,0.23));
    let comb = vec2<f32>(p.x, p.y + bend * 0.83 + 0.18*sin(1.3*p.x + bend));
    // Wind and avalanches redistribute coarse grains in short fans.
    // Avoid long parallel streaks on the basin floor.
    let fan = comb + 0.39*vec2<f32>(bend,sand_noise(comb*0.71));
    let streaks = (sand_noise(fan * vec2<f32>(1.8,3.8)) - 0.5)
        * (1.0-smoothstep(0.075,0.33,width));
    let remote = smoothstep(0.012,0.085,sqrt(abs(dx.x*dy.y-dx.y*dy.x)));
    // Slow tongues of paler drift along the wind.
    let tongue = sand_noise(p*vec2<f32>(0.075,0.31)+0.4*bend);
    let reach = smoothstep(0.004,0.023,sqrt(abs(dx.x*dy.y-dx.y*dy.x)));
    // The low swells (`sand_form`) stand at most ten centimetres high. They
    // are lit as slopes ten to twenty times as steep, the high ones the
    // steepest, by the suns' true directions. They
    // lie down on steep ground and behind the wrecks.
    let basin = (1.0-smoothstep(0.19,0.41,incline))*(1.0-0.64*wake.x);
    let swell_share = select(0.0,1.0,ground.sand_shape.w > 0.0)*basin*(1.0-smoothstep(0.9,2.6,span));
    let reach_m = clamp(0.5*span,0.03,0.6);
    var swell_grade = vec2<f32>(0.0);
    if swell_share > 0.0 {
        swell_grade = swell_share*(1.15+(1.5+1.1*form.z)*form.z)/(2.0*reach_m)*vec2<f32>(
            sand_swells(local+vec2<f32>(reach_m,0.0)).x-sand_swells(local-vec2<f32>(reach_m,0.0)).x,
            sand_swells(local+vec2<f32>(0.0,reach_m)).x-sand_swells(local-vec2<f32>(0.0,reach_m)).x);
    }
    sand_shelter = swell_share*form.z;
    // The light that reaches a turned face comes off the warm sand around it.
    grain *= 1.0 - ground.sand_look.shelter.rgb*sand_shelter;
    let drift_tone = 0.19*wake.x+0.030*reach*(tongue-0.5);
    grain *= 1.0+ground.sand_look.wake.rgb*drift_tone;
    let strata = sand_drifted((p + 0.45*vec2<f32>(bend,streaks)) * 0.105, across * 0.105, along * 0.105)/tall;
    let swale = clamp((strata.x - 0.025)*128.0,-1.0,1.0);
    let wind_cut = floor_share * remote * (1.0-smoothstep(0.35,1.3,span));
    let fragments = (sand_noise(fan*4.2)-0.5)*(1.0-smoothstep(0.12,0.49,width))
        + 0.72*(sand_noise(fan*1.65)-0.5)*(1.0-smoothstep(0.32,0.97,width));
    grain *= 1.0 + ground.sand_look.swale.rgb*swale*wind_cut + 0.040*fragments*remote;
    // Wide fans of fines left by small avalanches, with a bright shoulder.
    let flow = sand_noise(p*vec2<f32>(0.062,0.19)+0.41*bend);
    let fines = smoothstep(0.35,0.82,flow);
    grain *= 1.0 + repose*ground.sand_look.fan.rgb*(fines-0.16);
    // Elevation contours curve around the actual mesh. Two irregular
    // spacings interfere to fork the trains instead of banding an entire
    // hill at constant heights. Filter along the local ascent direction.
    let dz = max(abs(dot(rise,dx)),abs(dot(rise,dy)));
    let mobile = (1.0-0.68*lee*smoothstep(0.07,0.29,incline))
        * (1.0-smoothstep(0.43,0.50,incline));
    let packet = sand_noise(game*0.36+vec2<f32>(17.4,2.1));
    let cover = smoothstep(0.14,0.85,0.42*flow+0.29*bend+0.29*packet);
    let coverage = hill*mobile*(0.12+0.69*cover)
        * mix(0.42,1.0,smoothstep(0.08,0.28,incline));
    // Carry the baked crest shapes along height contours. The second
    // coordinate varies slowly so individual crests fork along the hill.
    // Different vertical pitches trade off as the pixel footprint grows.
    let arc = sand_land.w + 0.34*(flow-0.5) + 0.15*(bend-0.5) + 0.068*(packet-0.5);
    let lateral = 0.094*p.y + 0.054*p.x + 0.082*bend;
    // The hills' own ripples, where there is a hill.
    var fine = vec3<f32>(0.0);
    var coarse = vec3<f32>(0.0);
    if coverage > 0.0 || !STORED_SLOPES {
        let climb = vec2<f32>(dot(rise,dx),dot(rise,dy));
        let sideways = 0.094*vec2<f32>(across.y,along.y) + 0.054*vec2<f32>(across.x,along.x);
        let cx = vec2<f32>(climb.x,sideways.x);
        let cy = vec2<f32>(climb.y,sideways.y);
        fine = sand_drifted(vec2<f32>(arc*0.85,lateral), cx*vec2<f32>(0.85,1.0), cy*vec2<f32>(0.85,1.0))/tall;
        coarse = sand_drifted(vec2<f32>(arc*0.39+3.1,lateral*0.78+7.82), cx*vec2<f32>(0.39,0.78), cy*vec2<f32>(0.39,0.78))/tall;
    }
    let fine_weight = coverage*(1.0-smoothstep(0.055,0.150,dz));
    let coarse_weight = coverage*(1.0-smoothstep(0.14,0.36,dz))*(0.51+0.36*bend);
    let ripple = fine_weight*(fine.x-0.025)+coarse_weight*(coarse.x-0.025);
    let rib = clamp(ripple*144.0,-1.38,1.38);
    let tilt = fine_weight*fine.y+coarse_weight*coarse.y;
    let uphill_grade = 0.38*tilt*uphill/max(incline,0.035);
    grain *= 1.0 + ground.sand_look.rib.rgb*rib;
    sand_summit += hill*0.007 + 0.17*max(0.0,rib);
    let h = sand_bands(p, max(width,0.15));
    let d = clamp(width * 0.4,0.012,0.15);
    let sx = (sand_bands(p+vec2<f32>(d,0.0),max(width,0.15)).xy-h.xy)/d;
    let sy = (sand_bands(p+vec2<f32>(0.0,d),max(width,0.15)).xy-h.xy)/d;
    // Let the mesh set the large slopes. The secondary wind pattern
    // provides texture without a second, unrelated set of divides.
    let dune = vec2<f32>(dot(sx,vec2<f32>(0.76,0.084)),dot(sy,vec2<f32>(0.76,0.084)));
    let grade = dune * mix(0.24,1.13,hill) + 0.21*wind_cut*strata.yz
        + 0.55*wide*broad.yz + deposit.yz*(1.0-traced)*resolve*0.69;
    let slope = wind * (grade.x+swell_grade.x) + side * (grade.y+swell_grade.y+wake.y) + uphill_grade;
    let facet = nr.rg * 2.0 - 1.0;
    let n = normalize(vec3<f32>(facet * ground.sand_grain.y * (1.0 - 0.30 * shaded) + 1.7 * (1.0 - max(slipped, 0.36 * shaded)) * grains_at.yz - slope, 1.0));
    // Dry sand stays matte: a crest may be lighter than the ground around it
    // but its colour never washes out to cream.
    let bare = max(mean * ground.sand_colour.rgb, vec3<f32>(0.001));
    let light = grain / bare;
    let roof = ground.sand_look.brightest.rgb;
    grain = bare * (min(light, roof) + 0.30 * max(light - roof, vec3<f32>(0.0)));
    let tint = ground.sand_look.tone.rgb;
    let tone = 0.96 + (0.19*h.x + 0.115*h.y)*mix(0.48,1.0,hill)
        + floor_share*0.018*streaks;
    return GroundTexel(vec4<f32>(grain * tint * tone, ch.a), vec4<f32>(n.xy * 0.5 + 0.5, nr.b, 0.94 + 0.32 * (nr.a - 0.9)));
}
}

// Surface layer `layer` at `uv` (in repeats of its picture) with footprint
// `ddx` by `ddy`, plainly or hex tiled (`ground.hex`), and its pbr texel
// too when `with_pbr`.
fn ground_layer_texel(uv: vec2<f32>, layer: u32, ddx: vec2<f32>, ddy: vec2<f32>, with_pbr: bool) -> GroundTexel {
    let hex = ground.hex[layer];
    var out: GroundTexel;
    if layer == 0u && ground_windy() {
@if(SAND_WIND || SAND_RELIEF) {
        let tile = 1.0 / ground.tiles[layer];
        out = sand_surface(uv * tile, max(length(ddx), length(ddy)) * tile, layer, with_pbr);
}
    } else if hex <= 0.0 {
        out = GroundTexel(textureSampleGrad(ground_surfaces, ground_surface_sampler, uv, layer, ddx, ddy), vec4<f32>(0.5, 0.5, 0.88, 1.0));
        if with_pbr {
            out.pbr = textureSampleGrad(ground_surfaces_pbr, ground_surface_sampler, uv, layer, ddx, ddy);
        }
    } else {
        out = ground_hex(uv, ddx, ddy, layer, hex, ground.hex_turns[layer], max(ground.hex_look.y, 1.0), with_pbr);
    }
    // A layer whose picture uses only the bottom of the relief range
    // (`relief_room`) leaves room over its highest grains for a print's rim.
    out.colour.a *= 1.0 - ground.relief_room[layer];
    return out;
}
// Picture `layer` at `uv` with hex tiling (Mikkelsen, "Practical Real-Time
// Hex-Tiling", JCGT 2022), as the rock walls have it (`wall_hex`): the
// picture is cut into hexagons `hex` repeats apart, each shifted and turned
// by its own random amount (up to `turn` of a full turn). Where hexagons
// meet, the picture standing higher wins, sharply as `contrast` is high. The
// normal map's tilt is turned back with its hexagon.
fn ground_hex(uv: vec2<f32>, ddx: vec2<f32>, ddy: vec2<f32>, layer: u32, hex: f32, turn: f32, contrast: f32, with_pbr: bool) -> GroundTexel {
    let k = 1.0 / max(hex, 0.05);
    let g = uv * k;
    let skewed = vec2<f32>(g.x, -0.57735027 * g.x + 1.15470054 * g.y);
    let base = floor(skewed);
    var f = vec3<f32>(fract(skewed), 0.0);
    f.z = 1.0 - f.x - f.y;
    let s = step(0.0, -f.z);
    let s2 = 2.0 * s - 1.0;
    let bary = vec3<f32>(-f.z * s2, s - f.y * s2, s - f.x * s2);
    let verts = array<vec2<f32>, 3>(base + vec2<f32>(s, s), base + vec2<f32>(s, 1.0 - s), base + vec2<f32>(1.0 - s, s));
    var colours: array<vec4<f32>, 3>;
    var pbrs: array<vec4<f32>, 3>;
    for (var i = 0; i < 3; i++) {
        let v = verts[i];
        let centre = vec2<f32>(v.x, 0.5 * v.x + 0.8660254 * v.y) / k;
        var angle = abs(v.x * v.y) + abs(v.x + v.y) + 3.14159265;
        angle = angle - 6.2831853 * floor(angle / 6.2831853);
        if angle > 3.14159265 {
            angle -= 6.2831853;
        }
        angle *= turn;
        let cs = cos(angle);
        let sn = sin(angle);
        let shift = fract(sin(vec2<f32>(dot(v, vec2<f32>(127.1, 311.7)), dot(v, vec2<f32>(269.5, 183.3)))) * 43758.5453);
        let q = uv - centre;
        let st = vec2<f32>(q.x * cs + q.y * sn, -q.x * sn + q.y * cs) + centre + shift;
        let dx1 = vec2<f32>(ddx.x * cs + ddx.y * sn, -ddx.x * sn + ddx.y * cs);
        let dy1 = vec2<f32>(ddy.x * cs + ddy.y * sn, -ddy.x * sn + ddy.y * cs);
        colours[i] = textureSampleGrad(ground_surfaces, ground_surface_sampler, st, layer, dx1, dy1);
        pbrs[i] = vec4<f32>(0.5, 0.5, 0.88, 1.0);
        if with_pbr {
            var p = textureSampleGrad(ground_surfaces_pbr, ground_surface_sampler, st, layer, dx1, dy1);
            let n = p.rg * 2.0 - 1.0;
            pbrs[i] = vec4<f32>(vec2<f32>(cs * n.x - sn * n.y, sn * n.x + cs * n.y) * 0.5 + 0.5, p.ba);
        }
    }
    let heights = vec3<f32>(colours[0].a, colours[1].a, colours[2].a);
    var w = bary * mix(vec3<f32>(1.0), heights, 0.9 * min(contrast / 7.0, 1.0));
    w = pow(max(w, vec3<f32>(0.0)), vec3<f32>(contrast));
    w /= max(w.x + w.y + w.z, 1.0e-6);
    return GroundTexel(
        colours[0] * w.x + colours[1] * w.y + colours[2] * w.z,
        pbrs[0] * w.x + pbrs[1] * w.y + pbrs[2] * w.z);
}
}
