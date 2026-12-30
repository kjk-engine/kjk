// A doorway into another cell. Two cells are drawn in one picture while a
// doorway leads from one to the other, and each point is drawn only in the
// cell in which the camera sees it (`doorway_cut.rs`). A surface near such
// a doorway has the switch `DOORWAY`, and one of the other cell has
// `DOORWAY_OWN` too. No other surface has them, so a scene without a
// doorway has no `discard` for it.
//
// The other cell can stand in the drawn world turned by any angle. Its
// lights, probes and boxes count from its own middle and along its own
// axes. So its surfaces are lit there. The main surface shader moves the
// point, its normal and the eye into the cell, and what it works out for
// the screen goes back into the drawn world.
//
// The main surface shader, `odyssey.wesl`, its modules and the prepass
// (`odyssey_prepass.wesl`) import it.

@if(DOORWAY) import bevy_pbr::render::forward_io::VertexOutput;
import bevy_pbr::render::mesh_view_bindings::view;
@if(DOORWAY) import kjk::odyssey_bindings::{DoorwayOpening, doorway};

@if(DOORWAY) {
// The length of the list, as `doorway_cut.rs` has it.
const OPENINGS: u32 = 4u;

// The least distance from the camera to a point, along the way through an
// opening, as `doorway_cut.rs` has it. Nothing is divided by 0 then.
const AHEAD_M: f32 = 0.0001;

// `at` along the axes of an opening. x is how far it is behind the opening.
fn at_opening(o: DoorwayOpening, at: vec3<f32>) -> vec3<f32> {
    let place = vec4<f32>(at, 1.0);
    return vec3<f32>(dot(o.to_x, place), dot(o.to_y, place), dot(o.to_z, place));
}

// Whether the camera does not see the point `position` of this surface,
// because it is on the other side of a doorway. `position` is in the drawn
// world. `doorway_cut::Cut::draws` works out the same for the checks.
fn hidden_by_doorway(position: vec3<f32>) -> bool {
    var is_drawn = doorway.counts.x == 0u;
    let count = min(doorway.counts.x + doorway.counts.y, OPENINGS);
    for (var i = 0u; i < count; i++) {
        let o = doorway.openings[min(i, OPENINGS - 1u)];
        let eye = at_opening(o, view.world_position);
        let at = at_opening(o, position);
        // Somebody in the doorway is drawn whole.
        if abs(at.x) < o.half.z && all(abs(at.yz) <= o.half.xy + o.half.w) {
            return false;
        }
        // How far the point is behind the opening, as the camera sees it, and
        // how far it is from the camera in this direction. The camera sees no
        // point through the opening that is beside it or behind it.
        let behind = select(-at.x, at.x, eye.x < 0.0);
        let ahead = abs(eye.x) + behind;
        let through = abs(mix(eye.yz, at.yz, abs(eye.x) / max(ahead, AHEAD_M)));
        // The hull of a ship can stand out of the opening, and there can be
        // a gap between the opening and the walls behind it.
        let stands_out = max(-o.half.z, 0.0);
        if i < doorway.counts.x {
            is_drawn = is_drawn || (ahead > 0.0 && behind > stands_out && all(through <= o.half.xy));
        } else {
            let gap = select(0.0, o.half.w, stands_out > 0.0);
            // A camera close to the doorway sees what stands out of it past the edge of the opening.
            let is_in_doorway = abs(at.x) < stands_out && all(abs(at.yz) <= o.half.xy + gap);
            is_drawn = is_drawn && !is_in_doorway
                && !(ahead > 0.0 && behind > -stands_out && all(through <= o.half.xy + gap));
        }
    }
    return !is_drawn;
}

// What the main surface shader draws of `in`, seen through a doorway. A
// point that the camera does not see is left out. The rest is moved into
// the cell of the surface (`DOORWAY_OWN`).
fn through_doorway(in: VertexOutput) -> VertexOutput {
    if hidden_by_doorway(in.world_position.xyz) {
        discard;
    }
    var out = in;
@if(DOORWAY_OWN) {
    out.world_position = vec4<f32>(place_in_cell(in.world_position.xyz), in.world_position.w);
    out.world_normal = way_in_cell(in.world_normal);
@if(VERTEX_TANGENTS) {
    out.world_tangent = vec4<f32>(way_in_cell(in.world_tangent.xyz), in.world_tangent.w);
}
}
    return out;
}
}

// A point of the drawn world in the cell of the surface.
fn place_in_cell(at: vec3<f32>) -> vec3<f32> {
@if(DOORWAY_OWN) {
    let place = vec4<f32>(at, 1.0);
    return vec3<f32>(dot(doorway.own_x, place), dot(doorway.own_y, place), dot(doorway.own_z, place));
} @else {
    return at;
}
}

// A direction of the drawn world in the cell of the surface.
fn way_in_cell(way: vec3<f32>) -> vec3<f32> {
@if(DOORWAY_OWN) {
    return vec3<f32>(dot(doorway.own_x.xyz, way), dot(doorway.own_y.xyz, way), dot(doorway.own_z.xyz, way));
} @else {
    return way;
}
}

// A direction of the surface's cell in the drawn world.
fn way_in_world(way: vec3<f32>) -> vec3<f32> {
@if(DOORWAY_OWN) {
    return doorway.own_x.xyz * way.x + doorway.own_y.xyz * way.y + doorway.own_z.xyz * way.z;
} @else {
    return way;
}
}

// A point of the surface's cell in the drawn world.
fn place_in_world(at: vec3<f32>) -> vec3<f32> {
@if(DOORWAY_OWN) {
    return way_in_world(at - vec3<f32>(doorway.own_x.w, doorway.own_y.w, doorway.own_z.w));
} @else {
    return at;
}
}

// Where the camera is in the cell of the surface.
fn eye_in_cell() -> vec3<f32> {
    return place_in_cell(view.world_position);
}
