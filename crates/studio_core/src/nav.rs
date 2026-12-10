//! A project's changes to the navigation mesh: the floor the game's
//! characters find their way over (`docs/NAV.md`, `collision::nav`).
//!
//! - A walkable box's top and a floor box's top join the faces.
//! - The faces under a blocker are cut along its outline, seen from above
//!   (`collision_odyssey::footprints::cut`), and the pieces inside it are
//!   left out.
//! - Navigation link helpers operate on `level_data::area::NavLink`. Once
//!   M3 lands `collision::jumps::link_lands`, Studio plugs jump speed
//!   warnings into this module.

use level_data::area::{BoxRole, CollisionBox, HIGHEST_JUMP, LinkKind, NavLink};

use crate::area::{box_corners, box_holds, box_top};

type Triangle = [[f32; 3]; 3];

/// How far below a blocker's bottom and above its top a face still counts
/// as inside it, in metres.
const SLACK: f32 = 0.05;

/// `floor` (the area's walkable faces, `AreaCollision::nav_faces`) changed
/// by `boxes`.
pub fn edited(floor: Vec<Triangle>, boxes: &[CollisionBox]) -> Vec<Triangle> {
    let mut faces = floor;
    for shape in boxes {
        if matches!(shape.role, BoxRole::Walkable | BoxRole::Floor) {
            faces.extend(box_top(shape));
        }
    }
    let blockers: Vec<&CollisionBox> = boxes
        .iter()
        .filter(|shape| shape.role == BoxRole::Block)
        .collect();
    if blockers.is_empty() {
        return faces;
    }
    // Each blocker's outline seen from above, as two triangles that reach
    // from its bottom to its top, so the cut finds the floor anywhere
    // within its height.
    let outlines: Vec<Triangle> = blockers
        .iter()
        .flat_map(|shape| {
            let c = box_corners(shape);
            [[c[0], c[1], c[7]], [c[0], c[7], c[6]]]
        })
        .collect();
    // A face lying on the blocker's bottom or top counts as inside it.
    let grown: Vec<CollisionBox> = blockers
        .iter()
        .map(|shape| CollisionBox {
            size: [shape.size[0], shape.size[1], shape.size[2] + 2.0 * SLACK],
            ..(*shape).clone()
        })
        .collect();
    collision_odyssey::footprints::cut(&faces, &outlines)
        .into_iter()
        .filter(|face| {
            let middle: [f32; 3] =
                std::array::from_fn(|axis| (face[0][axis] + face[1][axis] + face[2][axis]) / 3.0);
            !grown.iter().any(|shape| box_holds(shape, middle))
        })
        .collect()
}

/// Validates the geometric constraints of a `level_data::area::NavLink`
/// without depending on jump physics (which M3 provides in
/// `collision::jumps::link_lands`).
pub fn link_problem(link: &NavLink) -> Option<String> {
    if !link.from.iter().chain(&link.to).all(|v| v.is_finite()) {
        return Some(format!("Link {:?} has a non-finite coordinate.", link.name));
    }
    if link.from == link.to {
        return Some(format!(
            "Link {:?} starts and ends at the same point.",
            link.name
        ));
    }
    let rise = link.to[2] - link.from[2];
    match link.kind {
        LinkKind::Jump if rise > HIGHEST_JUMP => Some(format!(
            "Jump link {:?} rises {:.2} m, which exceeds the plain jump height of {:.2} m.",
            link.name, rise, HIGHEST_JUMP
        )),
        LinkKind::Drop if rise >= 0.0 => Some(format!(
            "Drop link {:?} must end lower than it starts.",
            link.name
        )),
        _ => None,
    }
}
