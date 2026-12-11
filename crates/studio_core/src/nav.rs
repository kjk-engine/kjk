//! A project's changes to the navigation mesh: the floor the game's
//! characters find their way over (`docs/NAV.md`, `collision::nav`).
//!
//! - A walkable box's top and a floor box's top join the faces.
//! - The faces under a blocker are cut along its outline, seen from above
//!   (`collision_odyssey::footprints::cut`), and the pieces inside it are
//!   left out.
//! - Navigation link checks validate `level_data::area::NavLink` entries
//!   against `collision::jumps::link_lands` and compute minimum running speed
//!   warnings above KOTOR's normal 4.0 m/s running speed (decision D6).

use collision::CollisionWorld;
use collision::jumps::{
    JA_RUN_SPEED_MPS, KOTOR_RUN_SPEED_MPS, PLAIN_JUMP, link_lands, min_run_speed_mps,
};
use collision::nav::{NavMesh, NavProfile};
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

/// Validates the basic geometric constraints of a `level_data::area::NavLink`
/// before checking it against a navigation mesh and collision world.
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

/// Validation result for an authored navigation link (`check_link`).
#[derive(Debug, Clone, PartialEq)]
pub struct LinkCheck {
    /// Minimum running speed (m/s) needed to cross the link forward (`0.0`
    /// for drops, `flat / airtime` for jumps).
    pub min_speed_mps: f32,
    /// Minimum running speed (m/s) for the reverse direction of a jump link,
    /// or `None` when the link can only be crossed forward.
    pub reverse_min_speed_mps: Option<f32>,
    /// Warning emitted when a valid jump link requires more than KOTOR's
    /// normal 4.0 m/s running speed (decision D6).
    pub speed_warning: Option<String>,
}

/// Returns a D6 warning when a jump link requires more than KOTOR's normal
/// 4.0 m/s running speed.
pub fn speed_warning_for(
    kind: LinkKind,
    min_speed_mps: f32,
    reverse_min_speed_mps: Option<f32>,
) -> Option<String> {
    if kind != LinkKind::Jump {
        return None;
    }
    let limit = KOTOR_RUN_SPEED_MPS;
    if min_speed_mps > limit {
        Some(format!(
            "Needs at least {min_speed_mps:.1} m/s. Characters moving at KOTOR's normal {limit:.1} m/s running speed cannot make this jump."
        ))
    } else if let Some(rev) = reverse_min_speed_mps
        && rev > limit
    {
        Some(format!(
            "Return jump needs at least {rev:.1} m/s. Characters moving at KOTOR's normal {limit:.1} m/s running speed can only cross it one way."
        ))
    } else {
        None
    }
}

/// Validates an authored [`NavLink`] against `nav` and `world` using
/// `collision::jumps::link_lands` at `JA_RUN_SPEED_MPS` and computes its
/// minimum running speed and D6 speed warning.
pub fn check_link(
    nav: &NavMesh,
    world: &dyn CollisionWorld,
    link: &NavLink,
) -> Result<LinkCheck, String> {
    if let Some(why) = link_problem(link) {
        return Err(why);
    }
    let from_face = nav
        .locate_profile(link.from, 0.5, 0.5, NavProfile::Walkmesh)
        .ok_or_else(|| "Start point is not over walkable floor.".to_string())?;
    let to_face = nav
        .locate_profile(link.to, 0.5, 0.5, NavProfile::Walkmesh)
        .ok_or_else(|| "End point is not over walkable floor.".to_string())?;
    if from_face == to_face {
        return Err("Start and end points are on the same face.".to_string());
    }
    let from = [
        link.from[0],
        link.from[1],
        nav.height_profile(link.from, 0.5, 0.5, NavProfile::Walkmesh)
            .unwrap_or(link.from[2]),
    ];
    let to = [
        link.to[0],
        link.to[1],
        nav.height_profile(link.to, 0.5, 0.5, NavProfile::Walkmesh)
            .unwrap_or(link.to[2]),
    ];
    let drop = link.kind == LinkKind::Drop;
    link_lands(world, (from, to), PLAIN_JUMP, JA_RUN_SPEED_MPS, drop)?;
    let min_speed_mps = min_run_speed_mps(from, to, PLAIN_JUMP, drop)?;
    let reverse_min_speed_mps =
        if !drop && link_lands(world, (to, from), PLAIN_JUMP, JA_RUN_SPEED_MPS, false).is_ok() {
            min_run_speed_mps(to, from, PLAIN_JUMP, false).ok()
        } else {
            None
        };
    let speed_warning = speed_warning_for(link.kind, min_speed_mps, reverse_min_speed_mps);
    Ok(LinkCheck {
        min_speed_mps,
        reverse_min_speed_mps,
        speed_warning,
    })
}
