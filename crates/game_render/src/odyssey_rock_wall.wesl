// Rock walls: the rock wall's surface, and the micro-shadow of its cracks. It
// is split out of the main surface shader, `odyssey.wesl`, which imports it.

import kjk::odyssey_bindings::{LUMA};
@if(GROUND_LAYERS && ROCK_WALL) import kjk::odyssey_ground::{
    GroundPixel, ground_shading_normal, ground_surface_at, ground_value_noise, ground_wander
};
@if(GROUND_LAYERS && ROCK_WALL) import kjk::ground_compose::{
    GroundParams, ground, ground_surface_sampler
};
import kjk::odyssey_micro_shadow::{surface_open};

@if(GROUND_LAYERS && ROCK_WALL) {
// The rock wall's own params and texture arrays (`material::WallBound`),
// bound alongside the area's ground (`GroundBound` at 52..59) so the soil
// bank at the foot of the wall runs the exact same ground shader as the path.
@group(constants::MATERIAL_BIND_GROUP) @binding(60) var<storage, read> wall: GroundParams;
@group(constants::MATERIAL_BIND_GROUP) @binding(61) var wall_surfaces: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(62) var wall_surfaces_pbr: texture_2d_array<f32>;

// A rock wall's shading normal in Bevy space (`wall_surface`), and how much
// of the area's ground shader (`ground_surface_at`) covers the pixel so
// `odyssey.wesl` applies `ground_shadow` to the soil bank too.
var<private> wall_hit_normal: vec3<f32>;
// A ground piece's own surface (`OWN_SURFACE`), which takes the rock's place.
var<private> wall_own: WallLayer;
var<private> wall_foot_share: f32;
// The floor's soil fallback when an area has no ground file.
const WALL_FOOT_SOIL: vec3<f32> = vec3<f32>(0.0185, 0.0131, 0.0055);

// `contact` is how far the pixel stands from the floor, from 0 on it to 1 at
// twice the height of the soil bank at the wall's foot, which ends at 0.5
// (`wall_shape::tangents`), 1 on a wall that does not carry it.
fn wall_surface(world: vec3<f32>, lit: f32, bias: f32, face: vec3<f32>, eye: vec3<f32>, contact: f32) -> GroundPixel {
    let sharp = exp2(bias);
    let dx = dpdx(world) * sharp;
    let dy = dpdy(world) * sharp;
    let flat_game = vec2<f32>(world.x, -world.z);
    let across = dpdx(flat_game) * sharp;
    let along = dpdy(flat_game) * sharp;
    let s = select(vec3<f32>(-1.0), vec3<f32>(1.0), face >= vec3<f32>(0.0));
    let slope = pow(abs(face), vec3<f32>(wall.wall.y));
@if(BARK) {
    let rock = bark_layer(world, face, eye, sharp);
}
@if(!BARK && OWN_SURFACE) {
    let rock = wall_own;
}
@if(!BARK && !OWN_SURFACE) {
    let rock = wall_layer(world, dx, dy, s, slope, 0, wall.tiles.x, wall.wall_macro.w, wall.wall.w, 7.0);
}
    var out = GroundPixel(rock.colour, vec2<f32>(0.0), rock.roughness, rock.occlusion);
    var bent = rock.bent;
    // The rock's hollows see less of the sky.
    out.occlusion *= mix(0.5, 1.0, rock.height);
    var height = rock.height;
    // A ground piece has its own detail at its own scale: no cliff joints.
@if(OWN_SURFACE) {
    let big_joints = false;
} @else {
    let big_joints = wall.wall_macro.x > 0.5;
}
    if big_joints {
        let big = wall_layer(world, dx, dy, s, slope, 1, wall.tiles.y, 1.0, 0.1 * wall.wall.w, 2.0);
        out.colour *= mix(vec3<f32>(1.0), 2.0 * big.colour, wall.wall_macro.y);
        out.occlusion *= mix(1.0, big.occlusion, wall.wall_macro.y);
        bent += big.bent * wall.wall_macro.z;
        height = mix(height, big.height, 0.4);
    }
    // The soil bank at the foot of the wall is soil all over; above it the
    // soil thins out on the rock along a ragged line, highest in the rock's
    // hollows.
    let ragged = ground_wander(world.xz * 2.3 + vec2<f32>(world.y * 1.7, 5.3)) - 0.5;
    let foot = 1.0 - smoothstep(0.45, 0.78, contact - 0.2 * ragged - 0.15 * (0.5 - height));
    let has_floor = ground.blend.z > 0.5;
    // Fallback soil texture for rock ledges (and for the foot when an area has
    // no ground file).
    var soil = WallLayer(WALL_FOOT_SOIL, 0.85, 1.0, 0.5, vec3<f32>(0.0));
    if wall.look.w > 0.5 {
        soil = wall_layer(world, dx, dy, s, slope, i32(wall.look.w) - 1, wall.tiles.w, 1.0, 1.0, 5.0);
    }
    let shaded = normalize(face + select(mix(bent, soil.bent, foot), bent, has_floor));
    // Stains: where rain has run down the steep faces for years, the rock
    // is darker in long thin streaks, wet or dry, most in its hollows. The
    // water itself comes from the area's weather (`wet_surface`).
@if(OWN_SURFACE) {
    // No rain runs down a stone for metres.
    let streak = 0.0;
} @else {
    let streak = wall_streaks(world, face) * (1.0 - smoothstep(0.5, 0.85, abs(face.y)));
}
    let stain = wall.wall_wet.y * streak * mix(1.0, 0.6, height);
    out.colour *= mix(vec3<f32>(1.0), vec3<f32>(0.5, 0.47, 0.43), stain);
    // Soil up the wall: it gathers on the faces that look up, in clumps,
    // more in the hollows than on the bumps, and rain leaves faint stains
    // of it in its streaks.
    let ledge = smoothstep(0.3, 0.7, shaded.y) * mix(0.5, 1.0, 1.0 - height);
    let patches = smoothstep(0.35, 0.65, ground_wander(world.xz * 1.1 + vec2<f32>(world.y * 0.6, 8.7)));
@if(OWN_SURFACE) {
    // A stone's top is its own rock with moss, and only a little soil in
    // patches: soil over a whole top read as a lump of mud.
    let dirt = clamp(0.2 * ledge * patches, 0.0, 1.0);
} @else {
    let dirt = clamp(ledge * patches + 0.25 * streak * patches, 0.0, 1.0);
}
    out.colour = mix(out.colour, soil.colour, 0.85 * dirt);
    out.roughness = mix(out.roughness, soil.roughness, dirt);
    // Lichen: pale grey-green crusts in round patches a hand to half a
    // metre across, on the rock that stays dry. It takes the bumps that
    // stand out, and keeps off the stains, the soil, the ledges and the
    // hollows, where water and moss win.
    if wall.wall_wet.x > 0.0 {
        let blots = ground_wander(world.xz * 5.3 + vec2<f32>(world.y * 4.1, 6.2));
        let fine = ground_wander(world.xz * 11.3 + vec2<f32>(world.y * 7.9, 2.4));
        let dry = (1.0 - streak) * (1.0 - foot) * (1.0 - dirt)
            * smoothstep(0.4, 0.7, height) * (1.0 - smoothstep(0.55, 0.85, shaded.y));
        let want = wall.wall_wet.x * dry;
        let crust = smoothstep(0.66, 0.72, blots + 0.25 * (fine - 0.5) + 0.3 * (want - 0.5));
        let share = crust * min(2.0 * want, 1.0);
        let pale = vec3<f32>(dot(out.colour, LUMA)) * vec3<f32>(1.6, 1.75, 1.45) + vec3<f32>(0.004);
        out.colour = mix(out.colour, pale, 0.75 * share);
        out.roughness = mix(out.roughness, 0.92, share);
    }
    // Moss on ledges and on faces that look up, in clumps a few metres
    // across, filling the rock's hollows before it covers its bumps.
    var normal = shaded;
    if wall.wall_wet.z > 0.0 {
@if(BARK) {
        // On a trunk, moss grows thick at the foot and thins out up to
        // `shade[0].z` metres over it, and grows on the faces that look up.
        let low = 1.0 - smoothstep(0.15 * wall.shade[0].z, wall.shade[0].z, bark_rise);
        let up = 0.3 * smoothstep(0.0, 0.6, shaded.y) + 0.7 * low;
} @else {
        let up = smoothstep(0.25, 0.6, shaded.y) * smoothstep(-0.25, 0.2, face.y) * mix(1.0, 0.4, height);
}
        let clumps = smoothstep(0.35, 0.65, ground_wander(world.xz * 1.8 + vec2<f32>(world.y * 0.7, 3.1)));
        let moss = wall_layer(world, dx, dy, s, slope, i32(wall.wall_wet.w), wall.tiles.z, 1.0, 1.0, 5.0);
        let want = wall.wall_wet.z * (up * clumps + 0.2 * dirt) * (1.0 - foot);
        let share = smoothstep(0.35, 0.6, want + 0.35 * (moss.height - height));
        out.colour = mix(out.colour, moss.colour, share);
        out.roughness = mix(out.roughness, moss.roughness, share);
        out.occlusion = mix(out.occlusion, moss.occlusion, share);
        let moss_normal = normalize(face + moss.bent);
        normal = normalize(mix(shaded, moss_normal, share));
    }
    // Over tens of metres the rock's colour and roughness wander, so its
    // repeats do not line up far away. (The ground shader already wanders its
    // own soil, so this runs on the rock before blending the floor in.)
    let flat = vec2<f32>(world.x + 0.6 * world.y, -world.z + 0.8 * world.y);
    let wander = ground_wander(flat) * 2.0 - 1.0;
    let drift = ground_wander(flat * 0.61 + vec2<f32>(17.3, 5.1)) * 2.0 - 1.0;
    out.colour *= 1.0 + wall.look.z * wander;
    out.colour *= vec3<f32>(1.0 + 0.5 * wall.look.z * drift, 1.0, 1.0 - 0.5 * wall.look.z * drift);
    out.roughness = clamp(out.roughness + 0.4 * wall.look.z * wander, 0.05, 1.0);
    // Seen edge on, the rock's bumps hide its cracks, so the cracks'
    // occlusion fades as the view grazes the wall.
    let graze = smoothstep(0.0, 0.45, abs(dot(eye, face)));
    out.occlusion = mix(1.0, out.occlusion, mix(0.35, 1.0, graze));
    // In a canyon the sky is overhead: a bump tilted up sees more of it
    // than one tilted down.
    out.occlusion *= mix(0.4, 1.0, smoothstep(-0.7, 0.7, normal.y));
    // Foot of the wall: run the exact ground shader (`ground_surface_at`) so
    // the soil bank matches the path's own track mud, soil, moss and leaves
    // seamlessly, with a subtle dark crease where the rock rises out of it.
    let crease = smoothstep(0.30, 0.48, contact) * (1.0 - smoothstep(0.48, 0.68, contact));
    wall_foot_share = 0.0;
    if has_floor && foot > 0.001 {
        wall_foot_share = foot;
        let floor_px = ground_surface_at(
            world,
            lit,
            flat_game,
            across,
            along,
            face,
            eye,
            smoothstep(0.35, 0.75, face.y),
        );
        let floor_normal = ground_shading_normal(face, floor_px.normal);
        out.colour = mix(out.colour, floor_px.colour, foot);
        out.roughness = mix(out.roughness, floor_px.roughness, foot);
        out.occlusion = mix(out.occlusion, floor_px.occlusion, foot);
        normal = normalize(mix(normal, floor_normal, foot));
    } else if !has_floor {
        out.colour = mix(out.colour, soil.colour, foot);
        out.roughness = mix(out.roughness, soil.roughness, foot);
        out.occlusion *= mix(1.0, 0.85, foot);
    }
    out.occlusion *= 1.0 - 0.25 * crease;
    let cracks = out.occlusion;
    wall_hit_normal = normal;
    // What the rock mirrors: a crack sees little of the sky (Lagarde and
    // de Rousiers 2014), and a reflection that points into the wall sees
    // none (the horizon fade of Filament). Where the bank uses the exact
    // ground shader, keep `surface_open` at 1 so IBL and lighting match the
    // floor identically.
    let ndotv = max(dot(normal, eye), 0.0);
    let ao = clamp(out.occlusion, 0.1, 1.0);
    var spec_open = clamp(pow(ndotv + ao, exp2(-16.0 * out.roughness - 1.0)) - 1.0 + ao, 0.0, 1.0);
    let horizon = min(1.0 + dot(reflect(-eye, normal), face), 1.0);
    spec_open *= horizon * horizon;
    surface_open = mix(vec3<f32>(cracks, ao, spec_open), vec3<f32>(1.0), wall_foot_share);
    return out;
}
// How much rain runs down a steep face at `world`, from 0 to 1: thin
// streaks a metre or two apart and many metres long, projected along X and
// Z by the face's slope.
fn wall_streaks(world: vec3<f32>, face: vec3<f32>) -> f32 {
    let along_x = ground_value_noise(vec2<f32>(world.z * 1.3, world.y * 0.09 + world.z * 0.05));
    let along_z = ground_value_noise(vec2<f32>(world.x * 1.3, world.y * 0.09 + world.x * 0.05) + vec2<f32>(7.3, 1.7));
    let w = abs(face.x) / max(abs(face.x) + abs(face.z), 1.0e-4);
    let n = mix(along_z, along_x, w);
    let fade = ground_value_noise(vec2<f32>((world.x + world.z) * 0.2, world.y * 0.15) + vec2<f32>(2.1, 9.4));
    return smoothstep(0.6, 0.85, n) * smoothstep(0.3, 0.7, fade);
}
// One picture of a rock wall projected along the three axes: its colour,
// roughness, occlusion, height, and its normal map's tilt in Bevy space.
struct WallLayer {
    colour: vec3<f32>,
    roughness: f32,
    occlusion: f32,
    height: f32,
    bent: vec3<f32>,
}
// Picture `layer` at `tile` repeats a metre, projected along the world's
// three axes with weights `slope`, each projection hex tiled with hexagons
// `hex` repeats across that turn up to `turn` of a full turn. Each
// projection's UVs are turned so its normal map points the way the face
// does.
fn wall_layer(world: vec3<f32>, wdx: vec3<f32>, wdy: vec3<f32>, s: vec3<f32>, slope: vec3<f32>, layer: i32, tile: f32, hex: f32, turn: f32, contrast: f32) -> WallLayer {
    let p = world * tile;
    let dx = wdx * tile;
    let dy = wdy * tile;
    let tx = wall_hex(vec2<f32>(-s.x * p.z, -p.y), vec2<f32>(-s.x * dx.z, -dx.y), vec2<f32>(-s.x * dy.z, -dy.y), layer, hex, turn, contrast);
    let ty = wall_hex(vec2<f32>(p.x, s.y * p.z) + vec2<f32>(0.37, 0.71), vec2<f32>(dx.x, s.y * dx.z), vec2<f32>(dy.x, s.y * dy.z), layer, hex, turn, contrast);
    let tz = wall_hex(vec2<f32>(s.z * p.x, -p.y) + vec2<f32>(0.53, 0.19), vec2<f32>(s.z * dx.x, -dx.y), vec2<f32>(s.z * dy.x, -dy.y), layer, hex, turn, contrast);
    var w = slope * exp2(wall.wall.z * vec3<f32>(tx.colour.a, ty.colour.a, tz.colour.a));
    w /= max(w.x + w.y + w.z, 1.0e-5);
    var out: WallLayer;
    out.colour = tx.colour.rgb * w.x + ty.colour.rgb * w.y + tz.colour.rgb * w.z;
    out.roughness = tx.pbr.b * w.x + ty.pbr.b * w.y + tz.pbr.b * w.z;
    out.occlusion = tx.pbr.a * w.x + ty.pbr.a * w.y + tz.pbr.a * w.z;
    out.height = tx.colour.a * w.x + ty.colour.a * w.y + tz.colour.a * w.z;
    let nx = wall_tangent_normal(tx.pbr);
    let ny = wall_tangent_normal(ty.pbr);
    let nz = wall_tangent_normal(tz.pbr);
    let bent_x = vec3<f32>(0.0, nx.y, -s.x * nx.x);
    let bent_y = vec3<f32>(ny.x, 0.0, -s.y * ny.y);
    let bent_z = vec3<f32>(s.z * nz.x, nz.y, 0.0);
    out.bent = bent_x * w.x + bent_y * w.y + bent_z * w.z;
    return out;
}
// A rock picture's colour and pbr texels at one place.
struct WallTexel {
    colour: vec4<f32>,
    pbr: vec4<f32>,
}
// Picture `layer` at `uv` with hex tiling (Mikkelsen, "Practical Real-Time
// Hex-Tiling", JCGT 2022), so its repeats do not line up: the picture is
// cut into hexagons `hex` repeats apart, each shifted and turned by its own
// random amount (up to `turn` of a full turn), and where hexagons meet, the
// rock standing higher wins, sharply as `contrast` is high (7 for a
// rock's grain, 2 for a large picture whose features would show the
// hexagons' straight edges). The normal map's tilt is turned back with its
// hexagon. `turn` under 0 samples the picture plainly.
fn wall_hex(uv: vec2<f32>, ddx: vec2<f32>, ddy: vec2<f32>, layer: i32, hex: f32, turn: f32, contrast: f32) -> WallTexel {
    if turn < 0.0 {
        return WallTexel(
            textureSampleGrad(wall_surfaces, ground_surface_sampler, uv, layer, ddx, ddy),
            textureSampleGrad(wall_surfaces_pbr, ground_surface_sampler, uv, layer, ddx, ddy));
    }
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
    var heights = vec3<f32>(0.0);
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
        colours[i] = textureSampleGrad(wall_surfaces, ground_surface_sampler, st, layer, dx1, dy1);
        var p = textureSampleGrad(wall_surfaces_pbr, ground_surface_sampler, st, layer, dx1, dy1);
        let n = p.rg * 2.0 - 1.0;
        p = vec4<f32>(vec2<f32>(cs * n.x - sn * n.y, sn * n.x + cs * n.y) * 0.5 + 0.5, p.ba);
        pbrs[i] = p;
        heights[i] = colours[i].a;
    }
    var w = bary * mix(vec3<f32>(1.0), heights, 0.9 * contrast / 7.0);
    w = pow(max(w, vec3<f32>(0.0)), vec3<f32>(contrast));
    w /= max(w.x + w.y + w.z, 1.0e-6);
    return WallTexel(
        colours[0] * w.x + colours[1] * w.y + colours[2] * w.z,
        pbrs[0] * w.x + pbrs[1] * w.y + pbrs[2] * w.z);
}
// A normal map's texel (X and Y, OpenGL, in RG) as a normal in its
// picture's own frame: X along U, Y up the picture, Z out of it.
fn wall_tangent_normal(pbr: vec4<f32>) -> vec3<f32> {
    let xy = pbr.rg * 2.0 - 1.0;
    return vec3<f32>(xy, sqrt(max(1.0 - dot(xy, xy), 0.0)));
}
@if(BARK) {
// A tree's bark at the pixel (`surface_bark`): KOTOR's texture coordinates,
// how many repeats of the bark one unit of them covers, and how many metres
// the pixel stands over the tree's foot.
var<private> bark_uv: vec2<f32> = vec2<f32>(0.0);
var<private> bark_scale: f32 = 1.0;
var<private> bark_rise: f32 = 8.0;
// Where the parallax march stopped (`bark_layer`): its uv, how deep under
// the surface as a share of `shade[0].x`, and how much of the march counts
// (0 far away or seen edge on). Then the frame it marched in, and the uv's
// gradients, for the shadow toward the light (`bark_shadow`).
var<private> bark_hit: vec4<f32> = vec4<f32>(0.0);
var<private> bark_t: vec3<f32> = vec3<f32>(1.0, 0.0, 0.0);
var<private> bark_b: vec3<f32> = vec3<f32>(0.0, 1.0, 0.0);
var<private> bark_n: vec3<f32> = vec3<f32>(0.0, 0.0, 1.0);
var<private> bark_ddx: vec2<f32> = vec2<f32>(0.0);
var<private> bark_ddy: vec2<f32> = vec2<f32>(0.0);
// `surface_bark::BARK_RISE_M`, `RISE_FROM`, `RISE_SHARE` and `SCALE_STEPS`.
const BARK_RISE_M: f32 = 8.0;
const BARK_RISE_FROM: f32 = 0.001;
const BARK_RISE_SHARE: f32 = 0.997;
const BARK_SCALE_STEPS: f32 = 64.0;
// The parallax march's steps seen straight on and edge on.
const BARK_STEPS_FACING: f32 = 10.0;
const BARK_STEPS_GRAZING: f32 = 28.0;
const BARK_SHADOW_STEPS: f32 = 10.0;

// Reads the tree's bark frame from a corner's tangent and texture
// coordinates (`surface_bark::shaped`), and gives the pixel's `contact` for
// the soil at the foot.
fn bark_frame(tangent: vec4<f32>, uv: vec2<f32>) -> f32 {
    let w = abs(tangent.w);
    bark_uv = uv;
    bark_scale = max(floor(w), 1.0) / BARK_SCALE_STEPS;
    bark_rise = clamp((fract(w) - BARK_RISE_FROM) / BARK_RISE_SHARE, 0.0, 1.0) * BARK_RISE_M;
    return clamp(bark_rise / (2.0 * max(wall.shade[0].w, 0.02)), 0.0, 1.0);
}

// The hexagons of the bark's picture at `uv`, `hex` repeats across. They do
// not turn, so the grain keeps its direction.
struct BarkCells {
    st0: vec2<f32>,
    st1: vec2<f32>,
    st2: vec2<f32>,
    bary: vec3<f32>,
}
fn bark_cells(uv: vec2<f32>, hex: f32) -> BarkCells {
    let g = uv / max(hex, 0.05);
    let skewed = vec2<f32>(g.x, -0.57735027 * g.x + 1.15470054 * g.y);
    let base = floor(skewed);
    var f = vec3<f32>(fract(skewed), 0.0);
    f.z = 1.0 - f.x - f.y;
    let s = step(0.0, -f.z);
    let s2 = 2.0 * s - 1.0;
    let bary = vec3<f32>(-f.z * s2, s - f.y * s2, s - f.x * s2);
    let verts = array<vec2<f32>, 3>(base + vec2<f32>(s, s), base + vec2<f32>(s, 1.0 - s), base + vec2<f32>(1.0 - s, s));
    var st: array<vec2<f32>, 3>;
    for (var i = 0; i < 3; i++) {
        let v = verts[i];
        let shift = fract(sin(vec2<f32>(dot(v, vec2<f32>(127.1, 311.7)), dot(v, vec2<f32>(269.5, 183.3)))) * 43758.5453);
        st[i] = uv + shift;
    }
    return BarkCells(st[0], st[1], st[2], bary);
}

// The hexagons' weights, the higher bark winning where they meet.
fn bark_weights(bary: vec3<f32>, heights: vec3<f32>) -> vec3<f32> {
    var w = bary * mix(vec3<f32>(1.0), heights, 0.9);
    w = pow(max(w, vec3<f32>(0.0)), vec3<f32>(7.0));
    return w / max(w.x + w.y + w.z, 1.0e-6);
}

// The bark's height at `uv`, from 0 in its deepest furrow to 1 on its ridges.
fn bark_height(uv: vec2<f32>, ddx: vec2<f32>, ddy: vec2<f32>) -> f32 {
    if wall.wall.w < 0.0 {
        return textureSampleGrad(wall_surfaces, ground_surface_sampler, uv, 0, ddx, ddy).a;
    }
    let c = bark_cells(uv, wall.wall_macro.w);
    let h = vec3<f32>(
        textureSampleGrad(wall_surfaces, ground_surface_sampler, c.st0, 0, ddx, ddy).a,
        textureSampleGrad(wall_surfaces, ground_surface_sampler, c.st1, 0, ddx, ddy).a,
        textureSampleGrad(wall_surfaces, ground_surface_sampler, c.st2, 0, ddx, ddy).a);
    return dot(bark_weights(c.bary, h), h);
}

// The bark's colour and data at `uv`.
fn bark_texel(uv: vec2<f32>, ddx: vec2<f32>, ddy: vec2<f32>) -> WallTexel {
    if wall.wall.w < 0.0 {
        return WallTexel(
            textureSampleGrad(wall_surfaces, ground_surface_sampler, uv, 0, ddx, ddy),
            textureSampleGrad(wall_surfaces_pbr, ground_surface_sampler, uv, 0, ddx, ddy));
    }
    let c = bark_cells(uv, wall.wall_macro.w);
    let c0 = textureSampleGrad(wall_surfaces, ground_surface_sampler, c.st0, 0, ddx, ddy);
    let c1 = textureSampleGrad(wall_surfaces, ground_surface_sampler, c.st1, 0, ddx, ddy);
    let c2 = textureSampleGrad(wall_surfaces, ground_surface_sampler, c.st2, 0, ddx, ddy);
    let w = bark_weights(c.bary, vec3<f32>(c0.a, c1.a, c2.a));
    let p0 = textureSampleGrad(wall_surfaces_pbr, ground_surface_sampler, c.st0, 0, ddx, ddy);
    let p1 = textureSampleGrad(wall_surfaces_pbr, ground_surface_sampler, c.st1, 0, ddx, ddy);
    let p2 = textureSampleGrad(wall_surfaces_pbr, ground_surface_sampler, c.st2, 0, ddx, ddy);
    return WallTexel(c0 * w.x + c1 * w.y + c2 * w.z, p0 * w.x + p1 * w.y + p2 * w.z);
}

// The bark's picture read along the tree's texture coordinates, with the
// view's march through its height map (parallax occlusion mapping,
// Tatarchuk 2006) so its furrows sink into the trunk, refined with one
// secant step. `face` is the tree's smoothed normal. The tangent frame comes
// from the coordinates' change across the pixel (Schüler 2013).
fn bark_layer(world: vec3<f32>, face: vec3<f32>, eye: vec3<f32>, sharp: f32) -> WallLayer {
    let tile = wall.tiles.x;
    let stretch = max(wall.shade[1].x, 0.1);
    let uv0 = bark_uv * bark_scale * vec2<f32>(1.0, 1.0 / stretch);
    let raw_dx = dpdx(uv0);
    let raw_dy = dpdy(uv0);
    let dp1 = dpdx(world);
    let dp2 = dpdy(world);
    let dp2_perp = cross(dp2, face);
    let dp1_perp = cross(face, dp1);
    let t_raw = dp2_perp * raw_dx.x + dp1_perp * raw_dy.x;
    let b_raw = dp2_perp * raw_dx.y + dp1_perp * raw_dy.y;
    let t = bark_dir(t_raw - face * dot(t_raw, face), vec3<f32>(1.0, 0.0, 0.0));
    let b = bark_dir(b_raw - face * dot(b_raw, face), cross(face, t));
    let ddx = raw_dx * sharp;
    let ddy = raw_dy * sharp;
    // The bark's repeats over a metre along `t` and along `b`.
    let per_m = vec2<f32>(tile, tile / stretch);
    let ve = vec3<f32>(dot(eye, t), dot(eye, b), dot(eye, face));
    bark_t = t;
    bark_b = b;
    bark_n = face;
    bark_ddx = ddx;
    bark_ddy = ddy;
    // The march fades out where the view grazes the bark, and where a pixel
    // covers more than a few of the picture's texels.
    let dims = f32(textureDimensions(wall_surfaces).x);
    let texels = max(length(ddx), length(ddy)) * dims;
    let fade = smoothstep(0.08, 0.3, ve.z) * (1.0 - smoothstep(4.0, 12.0, texels))
        * step(0.0001, wall.shade[0].x);
    var uv = uv0;
    var hit = 0.0;
    if fade > 0.001 {
        let delta = -ve.xy / max(ve.z, 0.08) * per_m * wall.shade[0].x * fade;
        let steps = mix(BARK_STEPS_GRAZING, BARK_STEPS_FACING, ve.z);
        let step_t = 1.0 / steps;
        var t_at = 0.0;
        var gap = -(1.0 - bark_height(uv0, ddx, ddy));
        if gap < 0.0 {
            for (var i = 0; i < 32; i++) {
                if f32(i) >= steps {
                    break;
                }
                let before = gap;
                t_at += step_t;
                gap = t_at - (1.0 - bark_height(uv0 + delta * t_at, ddx, ddy));
                if gap >= 0.0 {
                    t_at -= step_t * gap / max(gap - before, 1.0e-5);
                    break;
                }
            }
            hit = clamp(t_at, 0.0, 1.0);
        }
        uv = uv0 + delta * hit;
    }
    bark_hit = vec4<f32>(uv, hit, fade);
    let texel = bark_texel(uv, ddx, ddy);
    let n = wall_tangent_normal(texel.pbr);
    // The normal map's Y points up its picture, against the coordinates' V.
    return WallLayer(texel.colour.rgb, texel.pbr.b, texel.pbr.a, texel.colour.a, t * n.x - b * n.y);
}

fn bark_dir(v: vec3<f32>, fallback: vec3<f32>) -> vec3<f32> {
    let l = length(v);
    return select(fallback, v / l, l > 1.0e-6);
}

// How much of the light from `light` reaches the point the march found,
// past the bark's ridges between it and the light: 1 in the open, darker
// in a furrow under a ridge.
fn bark_shadow(light: vec3<f32>) -> f32 {
    let strength = wall.shade[0].y * bark_hit.w;
    let lt = vec3<f32>(dot(light, bark_t), dot(light, bark_b), dot(light, bark_n));
    let depth = bark_hit.z;
    if strength < 0.001 || lt.z <= 0.02 || depth < 0.002 {
        return 1.0;
    }
    let stretch = max(wall.shade[1].x, 0.1);
    let per_m = vec2<f32>(wall.tiles.x, wall.tiles.x / stretch);
    let rise = max(lt.z, 0.15);
    let dir = lt.xy / rise * per_m * wall.shade[0].x * bark_hit.w;
    var blocked = 0.0;
    for (var i = 1.0; i <= BARK_SHADOW_STEPS; i += 1.0) {
        let up = depth * i / BARK_SHADOW_STEPS;
        let over = (depth - up) - (1.0 - bark_height(bark_hit.xy + dir * up, bark_ddx, bark_ddy));
        blocked = max(blocked, over / max(up, 0.02));
    }
    let lit = 1.0 - smoothstep(0.0, 1.0, blocked * 1.5);
    return mix(1.0, lit, 0.7 * strength * smoothstep(0.02, 0.2, lt.z));
}
}
}
