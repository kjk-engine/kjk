// Moves the crowns in the wind and chooses what is drawn (`draw.rs`).
//
// A branch turns about its foot. The turn grows along the branch from nothing
// at its foot to the whole of it at its tip, so the branch bends and its foot
// stays on the arm. What grows on a branch is turned with the place where it
// grows, and so on down to the arm. Every point is therefore on its branch at
// any moment, and nothing is stretched.
//
// Each twig is then tested for the camera and goes into the list of its form,
// by how wide a leaf is on the screen. The same movement is worked out for the
// frame before, which the motion vectors need.

import kjk::gusts::gust_at;
import kjk::sway::{small_turn, turned};

struct Frame {
    // The scene root's, from game space to Bevy's.
    world_from_local: mat4x4<f32>,
    // A point p is inside a plane when dot(xyz, p) + w > 0.
    planes: array<vec4<f32>, 6>,
    // w the pixels that a metre covers from a metre away.
    eye: vec4<f32>,
    // xy the way of the wind, z its strength, w how much still blows between
    // two gusts.
    wind: vec4<f32>,
    // x the clock now and y the frame before (seconds), z a gust's length.
    time: vec4<f32>,
    // x the twigs, y the pieces of wood.
    counts: vec4<u32>,
    // x how far along a twig the middle of its sphere is, y the sphere's
    // radius, z how wide a leaf is, in metres.
    sizes: vec4<f32>,
    // x where the list starts in `lists`.
    starts: array<vec4<u32>, 16>,
}

struct Branch {
    foot: vec3<f32>,
    gives: f32,
    reach: vec3<f32>,
    on_parent: f32,
    parent: u32,
    dice: f32,
    // The arm it grows out of, for a branch without a parent. `on_parent` is
    // then the share of the arm's turn that it takes.
    arm: u32,
    unused: f32,
}

// The turn of a tree's arm (`kjk_game::limb_sway`): about `pivot`, by the
// length of `now` round its direction, and the same in the frame before. The
// first one stands still.
struct Arm {
    pivot: vec4<f32>,
    now: vec4<f32>,
    was: vec4<f32>,
}

struct Twig {
    at: vec3<f32>,
    scale: f32,
    turn: vec4<f32>,
    branch: u32,
    packed: u32,
    along: f32,
    dice: f32,
    // x and y the share of each sun, z that of the sky, w how far the twig
    // turns in a full gust.
    light: vec4<f32>,
}

struct Wood {
    from_place: vec3<f32>,
    from_radius: f32,
    to_place: vec3<f32>,
    to_radius: f32,
    from_way: vec3<f32>,
    from_along: f32,
    to_way: vec3<f32>,
    to_along: f32,
    branch: u32,
    packed: u32,
    from_m: f32,
    unused: f32,
    light: vec4<f32>,
}

// A twig: a xyz its foot and w its scale, b its turn, c and d the same in the
// frame before with the gust there in c.w, e its light with its packed numbers
// in w, f x how far it has changed to its next form, y the gust now, z its
// random number.
// A piece of wood: a and b its ends with their radius, c and d its ways there
// with c.w how far along its branch it starts (metres) and d.w its light's
// sky, e and f its ends in the frame before with e.w the packed numbers and
// f.w the share of the first sun.
struct Moved {
    a: vec4<f32>,
    b: vec4<f32>,
    c: vec4<f32>,
    d: vec4<f32>,
    e: vec4<f32>,
    f: vec4<f32>,
}

struct DrawArgs {
    index_count: u32,
    instance_count: atomic<u32>,
    first_index: u32,
    base_vertex: u32,
    first_instance: u32,
}

@group(0) @binding(0) var<storage, read> frame: Frame;
@group(0) @binding(1) var<storage, read> branches: array<Branch>;
@group(0) @binding(2) var<storage, read> twigs: array<Twig>;
@group(0) @binding(3) var<storage, read> woods: array<Wood>;
@group(0) @binding(4) var<storage, read_write> moved: array<Moved>;
@group(0) @binding(5) var<storage, read_write> args: array<DrawArgs>;
@group(0) @binding(6) var<storage, read_write> lists: array<u32>;
@group(0) @binding(7) var<storage, read> arms: array<Arm>;

const NO_BRANCH: u32 = 0xffffffffu;
// The most branches between a twig and its arm that are followed.
const DEEPEST: u32 = 12u;
// `crown::shapes::FORMS` and `TUBES`.
const FORMS: u32 = 7u;
const TUBES: u32 = 3u;

// How wide a leaf is on the screen, in pixels, where each form ends. A twig
// changes to the next form over the last part of the way (`CHANGE`).
const ENDS: array<f32, 6> = array<f32, 6>(13.0, 5.0, 2.4, 1.6, 1.05, 0.62);
const CHANGE: f32 = 0.30;
// Below this width whole twigs leave too.
const LAST_PX: f32 = 0.36;
// How much earlier or later a twig changes than the others.
const SPREAD: f32 = 0.18;
// Wood thinner than this many pixels is not drawn, and the forms of the wood
// end at these radii.
const WOOD_LEAST_PX: f32 = 0.20;
const WOOD_ENDS: vec2<f32> = vec2<f32>(7.0, 1.6);

// Whole numbers in a place for a real one. The high bit keeps them from being
// so small that the graphics card takes them for 0.
fn as_float(whole: u32) -> f32 {
    return bitcast<f32>(whole | 0x40000000u);
}

fn times(a: vec4<f32>, b: vec4<f32>) -> vec4<f32> {
    return vec4<f32>(a.w * b.xyz + b.w * a.xyz + cross(a.xyz, b.xyz), a.w * b.w - dot(a.xyz, b.xyz));
}

fn gust(at: vec3<f32>, seconds: f32) -> f32 {
    let way = frame.wind.xy;
    let over = at.x * way.y - at.y * way.x;
    let own = gust_at(dot(at.xy, way), over, seconds, frame.time.z);
    return mix(frame.wind.w, 1.0, own) * frame.wind.z;
}

// How a part that grows along `reach` from `foot` turns in the wind: over with
// it, and back and forth round that, at a beat of its own.
fn sway(foot: vec3<f32>, reach: vec3<f32>, gives: f32, dice: f32, beat: f32, late: f32, seconds: f32) -> vec3<f32> {
    let along = normalize(reach);
    let blow = gust(foot, seconds - late);
    let wind = vec3<f32>(frame.wind.xy, 0.0);
    let over = cross(along, wind);
    // Across the wind and up, so that parts which lie along it move too.
    let side = cross(along, normalize(vec3<f32>(-frame.wind.y, frame.wind.x, 0.9)));
    let t = seconds * beat + dice * 40.0;
    let swing = sin(t) + 0.45 * sin(1.71 * t + dice * 11.0);
    let roll = sin(0.83 * t + dice * 23.0);
    return gives * blow * (over * (0.55 + 0.40 * swing) + side * (0.42 * roll));
}

struct Placed {
    at: vec3<f32>,
    turn: vec4<f32>,
}

// A point of the branch `first` at `along` of its length, moved with it and
// with all that carries it. `before` asks for the frame before.
fn carried(first: u32, first_along: f32, rest: vec3<f32>, seconds: f32, before: bool) -> Placed {
    var out = Placed(rest, vec4<f32>(0.0, 0.0, 0.0, 1.0));
    var number = first;
    var along = first_along;
    for (var k = 0u; k < DEEPEST; k++) {
        if number == NO_BRANCH {
            break;
        }
        let branch = branches[min(number, arrayLength(&branches) - 1u)];
        let long = length(branch.reach);
        // A long branch swings more slowly, and later than its arm.
        let beat = 2.4 / sqrt(max(long, 0.15));
        let own = sway(branch.foot, branch.reach, branch.gives, branch.dice, beat, 0.10 + 0.08 * long, seconds);
        let q = small_turn(own * along);
        out.at = branch.foot + turned(q, out.at - branch.foot);
        out.turn = times(q, out.turn);
        along = branch.on_parent;
        number = branch.parent;
        if number == NO_BRANCH {
            // As `moving_part.wesl` turns the arm's bark there.
            let arm = arms[min(branch.arm, arrayLength(&arms) - 1u)];
            let over = small_turn(select(arm.now.xyz, arm.was.xyz, before) * along);
            out.at = arm.pivot.xyz + turned(over, out.at - arm.pivot.xyz);
            out.turn = times(over, out.turn);
        }
    }
    return out;
}

fn in_view(middle: vec3<f32>, radius: f32) -> bool {
    for (var i = 0u; i < 6u; i++) {
        let plane = frame.planes[i];
        if dot(plane.xyz, middle) + plane.w + radius <= 0.0 {
            return false;
        }
    }
    return true;
}

fn put(list: u32, part: u32) {
    let place = atomicAdd(&args[list].instance_count, 1u);
    lists[frame.starts[list].x + place] = part | (list << 24u);
}

fn placed_twig(twig: Twig, seconds: f32, before: bool) -> Placed {
    let on = carried(twig.branch, twig.along, twig.at, seconds, before);
    let rest = times(on.turn, twig.turn);
    let along = turned(rest, vec3<f32>(0.0, 1.0, 0.0));
    let own = sway(twig.at, along, twig.light.w, twig.dice, 5.2 + 2.6 * twig.dice, 0.25 + 0.2 * twig.dice, seconds);
    return Placed(on.at, times(small_turn(own), rest));
}

@compute @workgroup_size(64)
fn move_twigs(@builtin(global_invocation_id) id: vec3<u32>) {
    let k = id.x;
    if k >= frame.counts.x {
        return;
    }
    let twig = twigs[k];
    // The sphere holds the twig's sway and that of its branches.
    let up = turned(twig.turn, vec3<f32>(0.0, 1.0, 0.0));
    let middle = (frame.world_from_local * vec4<f32>(twig.at + up * (frame.sizes.x * twig.scale), 1.0)).xyz;
    let far = max(distance(middle, frame.eye.xyz), 0.05);
    let wide = frame.sizes.z * twig.scale * frame.eye.w / far
        * (1.0 + SPREAD * (2.0 * fract(twig.dice * 7.31) - 1.0));
    var form = 0u;
    for (var i = 0u; i < FORMS - 1u; i++) {
        if wide < ENDS[i] {
            form = i + 1u;
        }
    }
    var change = 0.0;
    var grown = 1.0;
    if form < FORMS - 1u {
        let end = ENDS[form];
        change = 1.0 - smoothstep(end, end * (1.0 + CHANGE), wide);
    } else if wide < LAST_PX {
        // The twigs that stay grow, so that the crown stays as dense.
        let stays = max((wide / LAST_PX) * (wide / LAST_PX), 0.02);
        if twig.dice > stays * 1.25 {
            return;
        }
        let leaves = 1.0 - smoothstep(stays, stays * 1.25, twig.dice);
        grown = leaves / sqrt(stays * 1.12);
    }
    let radius = frame.sizes.y * twig.scale * max(grown, 1.0) * (1.0 + 0.45 * f32(max(form, 2u) - 2u)) + 0.45;
    if !in_view(middle, radius) {
        return;
    }
    let now = placed_twig(twig, frame.time.x, false);
    let last = placed_twig(twig, frame.time.y, true);
    moved[k] = Moved(
        vec4<f32>(now.at, twig.scale * grown),
        now.turn,
        vec4<f32>(last.at, gust(twig.at, frame.time.y - 0.4)),
        last.turn,
        vec4<f32>(twig.light.xyz, as_float(twig.packed)),
        vec4<f32>(change, gust(twig.at, frame.time.x - 0.4), twig.dice, 0.0),
    );
    put(form, k);
}

@compute @workgroup_size(64)
fn move_wood(@builtin(global_invocation_id) id: vec3<u32>) {
    let k = id.x;
    if k >= frame.counts.y {
        return;
    }
    let wood = woods[k];
    let middle = (frame.world_from_local * vec4<f32>((wood.from_place + wood.to_place) * 0.5, 1.0)).xyz;
    let far = max(distance(middle, frame.eye.xyz), 0.05);
    let thick = max(wood.from_radius, wood.to_radius) * frame.eye.w / far;
    let radius = 0.6 * distance(wood.from_place, wood.to_place) + wood.from_radius + 0.45;
    if thick < WOOD_LEAST_PX || !in_view(middle, radius) {
        return;
    }
    let a = carried(wood.branch, wood.from_along, wood.from_place, frame.time.x, false);
    let b = carried(wood.branch, wood.to_along, wood.to_place, frame.time.x, false);
    let last_a = carried(wood.branch, wood.from_along, wood.from_place, frame.time.y, true);
    let last_b = carried(wood.branch, wood.to_along, wood.to_place, frame.time.y, true);
    let part = frame.counts.x + k;
    moved[part] = Moved(
        vec4<f32>(a.at, wood.from_radius),
        vec4<f32>(b.at, wood.to_radius),
        vec4<f32>(turned(a.turn, wood.from_way), wood.from_m),
        vec4<f32>(turned(b.turn, wood.to_way), wood.light.z),
        vec4<f32>(last_a.at, as_float(wood.packed)),
        vec4<f32>(last_b.at, wood.light.x),
    );
    let form = select(select(2u, 1u, thick > WOOD_ENDS.y), 0u, thick > WOOD_ENDS.x);
    put(FORMS + form, part);
}
