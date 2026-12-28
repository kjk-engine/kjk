// The flora's cull (`flora_cull.rs`): each frame, before the cameras draw,
// every plant of the area's shaped grass is tested for each view that draws
// it, the scene camera and each of the sun's shadow cascades. A plant is
// kept when its patch is shown, its 16 m square's box is in the view, it is
// nearer the camera than the distance where it has faded out, and its
// sphere is in the view. A cascade also leaves out a plant whose shadow is
// not drawn, past the distance where it has half faded, and one whose
// shadow cannot fall where a pixel reads that cascade. A kept plant goes into the list of its shape, or
// into its patch's list of far flat cards when its kind turns flat at its
// distance (`grass.wesl`'s `KIND_FLAT_FAR`). Each list is drawn by one
// indirect draw, whose plant count this pass writes.
//
// A plant whose blades are thin on the screen is drawn in its simple form
// (`grass_blades`'s `simple`), from its patch's one list of simple forms.
// On its way there it is still drawn from its shape's list, and the share
// of the change goes to the vertex shader with the plant's number.

// One view: its frustum's six planes (a point p is inside a plane when
// dot(xyz, p) + w > 0), and the place the plants' distance is judged from,
// with w 1 for a shadow cascade. A cascade's shadow is read only by the
// pixels whose depth from the scene camera lies in its band: `depth.xyz`
// is the camera's forward way and `depth.w` its depth at the origin, so a
// point p lies at depth dot(depth.xyz, p) - depth.w; `band` x and y are
// the band's nearest and farthest depths, z how much a shadow's depth
// changes for each metre it falls along the sun's way, and w how far
// below a 16 m square's box (metres) its plants' shadows can fall, 0 when
// every depth reads the view. `form.x` is how far from the camera (metres)
// a blade one metre wide would be when its plant starts to change to its
// simple form, and `form.y` how many times as far the change ends. The
// scene camera's are used in its cascades too, so a plant's shadow has the
// plant's form.
// `form.z` is how far a hanging leaf one metre wide is when its cluster turns
// to its simple form, and `form.w` when clusters start to be left out (0:
// never).
struct View {
    planes: array<vec4<f32>, 6>,
    eye: vec4<f32>,
    depth: vec4<f32>,
    band: vec4<f32>,
    form: vec4<f32>,
}

struct Frame {
    // The flora's world from its local space (the scene root's), which
    // turns the game's space into Bevy's.
    world_from_local: mat4x4<f32>,
    // x lists in all, y entries of one view's part of `visible`, z views,
    // w 1 in the flat colour views, which draw every plant at any distance.
    counts: vec4<u32>,
    views: array<View, 8>,
}

// A 16 m square of one patch's plants. `low` and `high` are its box (game
// space) round every plant's sphere; `low.w` the largest distance² at
// which one of its plants is still drawn, and `patch_first` the index of
// its patch's first plant. `range`: its first plant, its number of
// plants, its patch's first list and its patch.
struct Square {
    low: vec4<f32>,
    high: vec3<f32>,
    patch_first: u32,
    range: vec4<u32>,
}

// A plant: `base` its point (game space) and w its distance² of fading
// out; `lift` how far above the point its sphere's middle stands,
// `radius` the sphere's, `flat2` the distance² from which it is one flat
// card (0: never), and `lists` its full list and its far list within its
// patch's lists (the far list in the high 16 bits, 0xffff for none). The
// lists are read as an integer, since their bits can make a float's NaN.
// `shadow.x` is the distance² from which its shadow is not drawn, because
// its fade there is one half or less (`grass.wesl`'s `kept`),
// `shadow.y` how far below its point (metres) its shadow can fall, and
// `shadow.z` the distance² to which it is also drawn as itself beside its
// far card (a piece that lies on the ground, changing over a band).
// `shadow.w` is the width of its blades (metres, times the plant's own dice)
// when its far list holds its simple form, 0 for every other plant.
struct Plant {
    base: vec4<f32>,
    lift: f32,
    radius: f32,
    flat2: f32,
    lists: u32,
    shadow: vec4<f32>,
}

// `wgpu::util::DrawIndexedIndirectArgs`, its plant count written here. A
// far card's list, drawn without an index, reads the first four words as
// `wgpu::util::DrawIndirectArgs`.
struct DrawArgs {
    index_count: u32,
    instance_count: atomic<u32>,
    first_index: u32,
    base_vertex: u32,
    first_instance: u32,
}

@group(0) @binding(0) var<storage, read> frame: Frame;
@group(0) @binding(1) var<storage, read> squares: array<Square>;
@group(0) @binding(2) var<storage, read> plants: array<Plant>;
// Each list's start within one view's part of `visible`.
@group(0) @binding(3) var<storage, read> list_starts: array<u32>;
// Each patch's 1 when it is shown this frame, and 2 when it casts a shadow.
@group(0) @binding(4) var<storage, read> shown: array<u32>;
@group(0) @binding(5) var<storage, read_write> args: array<DrawArgs>;
// The kept plants: each its number in its patch's tuft list, with
// `FAR_CARD` set when it is drawn as its far flat card, and from bit
// `FORM_SHIFT` on how far it has changed to its simple form, of `FORM_WHOLE`.
@group(0) @binding(6) var<storage, read_write> visible: array<u32>;

const FAR_CARD: u32 = 0x80000000u;
const NO_LIST: u32 = 0xffffu;
const FORM_SHIFT: u32 = 23u;
const FORM_WHOLE: u32 = 255u;
const LANES: u32 = 64u;
// The least share of the leaf clusters that is left far away.
const LEAF_LEAST: f32 = 0.25;
// A cluster's size (times 1 / `LEAF_SIZES`) in its form bits, 0 for its own.
const LEAF_SIZES: f32 = 127.0;
const LEAF_GROWN: f32 = 3.0;
// `flora_cull.rs`'s `FORM_SPREAD` and `LEAF_SCALES`.
const LEAF_SPREAD: f32 = 0.2;
const LEAF_SCALES: f32 = 2048.0;
// `flora_cull.rs`'s `LEAF_SWINGS`, metres.
const LEAF_SWINGS: f32 = 0.02;

// A hanging leaf cluster: xyz the middle of its sphere (game space, as the
// bits of floats), and w its scale (times `LEAF_SCALES`) in the low 16 bits,
// its shape's list within its patch's lists in the next 5, a number of its own
// in 5 more, and in the last 6 how far the wind can move it (in `LEAF_SWINGS`).
@group(0) @binding(2) var<storage, read> leaves: array<vec4<u32>>;

// What the leaf clusters of one list share, at a scale of 1: the radius of
// their sphere and the width of their leaves (metres). `far` is the distance
// at which they have faded out. `bits` holds the list of their simple form
// (`NO_LIST` for none), and above it `STRIPS` when the leaves are strips.
struct LeafShape {
    radius: f32,
    wide: f32,
    far: f32,
    bits: u32,
}
@group(0) @binding(7) var<storage, read> leaf_shapes: array<LeafShape>;
const STRIPS: u32 = 0x10000u;

fn in_view(view: View, middle: vec3<f32>, reach: vec3<f32>) -> bool {
    for (var i = 0u; i < 6u; i++) {
        let plane = view.planes[i];
        if dot(plane.xyz, middle) + plane.w + dot(abs(plane.xyz), reach) <= 0.0 {
            return false;
        }
    }
    return true;
}

// Whether a cascade's shadow of something whose depths reach from `low`
// to `high` can be read: its shadow, which falls along the sun's way by
// `fall` metres at most, reaches a depth of the view's band.
fn shadow_read(view: View, low: f32, high: f32, fall: f32) -> bool {
    if view.band.w <= 0.0 {
        return true;
    }
    let moved = view.band.z * fall;
    return high + max(moved, 0.0) >= view.band.x && low + min(moved, 0.0) < view.band.y;
}

fn in_view_sphere(view: View, middle: vec3<f32>, radius: f32) -> bool {
    for (var i = 0u; i < 6u; i++) {
        let plane = view.planes[i];
        if dot(plane.xyz, middle) + plane.w + radius <= 0.0 {
            return false;
        }
    }
    return true;
}

@compute @workgroup_size(64)
fn cull(
    @builtin(workgroup_id) group: vec3<u32>,
    @builtin(num_workgroups) groups: vec3<u32>,
    @builtin(local_invocation_index) lane: u32,
) {
    let s = group.x + group.y * groups.x;
    let view_index = group.z;
    if s >= arrayLength(&squares) || view_index >= frame.counts.z {
        return;
    }
    let square = squares[s];
    let view = frame.views[view_index];
    let flags = shown[square.range.w];
    if (flags & 1u) == 0u || (view.eye.w > 0.5 && (flags & 2u) == 0u) {
        return;
    }
    let flat = frame.counts.w != 0u;
    let m = frame.world_from_local;
    let turn = mat3x3<f32>(abs(m[0].xyz), abs(m[1].xyz), abs(m[2].xyz));
    let middle = (m * vec4<f32>(0.5 * (square.low.xyz + square.high.xyz), 1.0)).xyz;
    let reach = turn * (0.5 * (square.high.xyz - square.low.xyz));
    if !in_view(view, middle, reach) {
        return;
    }
    if !flat {
        let nearest = clamp(view.eye.xyz, middle - reach, middle + reach) - view.eye.xyz;
        if dot(nearest, nearest) >= square.low.w {
            return;
        }
    }
    let depth = dot(view.depth.xyz, middle) - view.depth.w;
    let deep = dot(abs(view.depth.xyz), reach);
    if !shadow_read(view, depth - deep, depth + deep, 2.0 * reach.y + view.band.w) {
        return;
    }
    let shadow = view.eye.w > 0.5;
    let patch_first = square.patch_first;
    let lists = frame.counts.x;
    let region = frame.counts.y;
    for (var i = lane; i < square.range.y; i += LANES) {
        let index = square.range.x + i;
        let plant = plants[index];
        let base = (m * vec4<f32>(plant.base.xyz, 1.0)).xyz;
        let to_eye = view.eye.xyz - base;
        let distance2 = dot(to_eye, to_eye);
        if !flat && (distance2 >= plant.base.w || (shadow && distance2 >= plant.shadow.x)) {
            continue;
        }
        let centre = (m * vec4<f32>(plant.base.xyz + vec3<f32>(0.0, 0.0, plant.lift), 1.0)).xyz;
        if !in_view_sphere(view, centre, plant.radius) {
            continue;
        }
        let plant_depth = dot(view.depth.xyz, centre) - view.depth.w;
        if !shadow_read(view, plant_depth - plant.radius, plant_depth + plant.radius, plant.lift + plant.radius + plant.shadow.y) {
            continue;
        }
        let bits = plant.lists;
        var own = index - patch_first;
        let far = bits >> 16u;
        let starts = view.form.x * plant.shadow.w;
        if far != NO_LIST && starts > 0.0 {
            let changed = (sqrt(distance2) / starts - 1.0) / (view.form.y - 1.0);
            if changed >= 1.0 {
                let global = square.range.z + far;
                let slot = atomicAdd(&args[view_index * lists + global].instance_count, 1u);
                visible[view_index * region + list_starts[global] + slot] = own | (FORM_WHOLE << FORM_SHIFT);
                continue;
            }
            own |= u32(round(smoothstep(0.0, 1.0, changed) * f32(FORM_WHOLE))) << FORM_SHIFT;
        }
        let flat = far != NO_LIST && plant.flat2 > 0.0 && distance2 > plant.flat2;
        if flat {
            let global = square.range.z + far;
            let slot = atomicAdd(&args[view_index * lists + global].instance_count, 1u);
            visible[view_index * region + list_starts[global] + slot] = own | FAR_CARD;
        }
        if !flat || distance2 < plant.shadow.z {
            let global = square.range.z + (bits & NO_LIST);
            let slot = atomicAdd(&args[view_index * lists + global].instance_count, 1u);
            visible[view_index * region + list_starts[global] + slot] = own;
        }
    }
}

// The same test for the hanging leaf clusters, which cast no shadow.
@compute @workgroup_size(64)
fn cull_leaves(
    @builtin(workgroup_id) group: vec3<u32>,
    @builtin(num_workgroups) groups: vec3<u32>,
    @builtin(local_invocation_index) lane: u32,
) {
    let s = group.x + group.y * groups.x;
    let view_index = group.z;
    if s >= arrayLength(&squares) || view_index >= frame.counts.z {
        return;
    }
    let square = squares[s];
    let view = frame.views[view_index];
    if (shown[square.range.w] & 1u) == 0u {
        return;
    }
    let flat = frame.counts.w != 0u;
    let m = frame.world_from_local;
    let turn = mat3x3<f32>(abs(m[0].xyz), abs(m[1].xyz), abs(m[2].xyz));
    let middle = (m * vec4<f32>(0.5 * (square.low.xyz + square.high.xyz), 1.0)).xyz;
    let reach = turn * (0.5 * (square.high.xyz - square.low.xyz));
    if !in_view(view, middle, reach) {
        return;
    }
    if !flat {
        let nearest = clamp(view.eye.xyz, middle - reach, middle + reach) - view.eye.xyz;
        if dot(nearest, nearest) >= square.low.w {
            return;
        }
    }
    let lists = frame.counts.x;
    let region = frame.counts.y;
    for (var i = lane; i < square.range.y; i += LANES) {
        let index = square.range.x + i;
        let leaf = leaves[index];
        let scale = f32(leaf.w & 0xffffu) / LEAF_SCALES;
        let list = square.range.z + ((leaf.w >> 16u) & 31u);
        let dice = f32((leaf.w >> 21u) & 31u) / 32.0;
        let shape = leaf_shapes[list];
        var radius = shape.radius * scale + f32(leaf.w >> 26u) * LEAF_SWINGS;
        let centre = (m * vec4<f32>(bitcast<vec3<f32>>(leaf.xyz), 1.0)).xyz;
        let away = length(view.eye.xyz - centre);
        if !flat && away >= shape.far + radius {
            continue;
        }
        let wide = shape.wide * scale * (1.0 + LEAF_SPREAD * (2.0 * dice - 1.0));
        let strips = (shape.bits & STRIPS) != 0u;
        var size = 0u;
        if view.form.w > 0.0 && !strips {
            // The clusters that are left cover what all of them did. One that
            // is about to be left out shrinks first.
            let share = clamp(view.form.w * wide / away, LEAF_LEAST, 1.0);
            if share < 1.0 {
                if dice >= share {
                    continue;
                }
                let left = smoothstep(0.0, 0.1, share - dice);
                size = max(u32(round(LEAF_SIZES * left / sqrt(share))), 1u);
                radius *= LEAF_GROWN;
            }
        }
        if !in_view_sphere(view, centre, radius) {
            continue;
        }
        // Strips turn at once where the ground's blades end their change.
        let turns = select(view.form.z, view.form.x * view.form.y, strips) * wide;
        let simple = shape.bits & NO_LIST;
        let global = select(list, square.range.z + simple, simple != NO_LIST && away > turns);
        let slot = atomicAdd(&args[view_index * lists + global].instance_count, 1u);
        visible[view_index * region + list_starts[global] + slot] = (index - square.patch_first) | (size << FORM_SHIFT);
    }
}
