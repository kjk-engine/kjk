//! The doorways through which the player sees another cell.
//!
//! A cell is drawn as a whole when the player's character is in it. The rooms of a ship that is
//! docked and the area behind the port of a station are other cells. While a doorway leads into
//! one of them, the player sees that part of it which is behind the opening.
//!
//! The three parts of this meet here.
//!
//! - The session says in each frame which doorways there are ([`SeenDoorways`]). It knows them
//!   from the portals and the frames that the host told.
//! - The renderer draws the scene of the cell behind a doorway at the place that
//!   [`SeenDoorway::way`] gives. It leaves out every point that the camera does not see through
//!   the opening. So the other cell can be larger than the hull around it, and it is seen neither
//!   beside the doorway nor through a window.
//!   The shown cell can have walls, doors and people behind the opening too, because an area of the
//!   game goes on there. They are left out where the camera sees them through the opening.
//! - Whatever else is drawn for that cell has [`Behind`], such as its people, their weapons and
//!   their shots. The renderer cuts it in the same way.

use bevy::math::Affine3A;
use bevy::prelude::*;
use sim::{CellId, Opening, RigidXform};

/// A doorway from the shown cell into another one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SeenDoorway {
    /// The number of its portal. It stays the same as long as the doorway is there.
    pub portal: u32,
    /// The cell behind it.
    pub cell: CellId,
    /// The way from the places of that cell to those of the shown one.
    pub way: RigidXform,
    /// The way from the opening to the shown cell, in metres of the game (+Z is up). The origin
    /// is the middle of the opening. The first axis goes through the doorway into the other
    /// cell, the second one goes to the side, and the third one goes up.
    pub at: Affine3A,
    /// Half the width and half the height of the opening, in metres.
    pub half: Vec2,
}

/// The doorways of the shown cell in this frame, by rising number of their portals. Only those
/// are here through which somebody can look now. A door that is shut is not among them.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct SeenDoorways(pub Vec<SeenDoorway>);

impl From<&Opening> for SeenDoorway {
    fn from(opening: &Opening) -> SeenDoorway {
        let rot = opening.at.rotation().unit().map(|part| part as f32);
        let middle = Vec3::from_array(opening.at.apply_metres([0.0; 3]));
        SeenDoorway {
            portal: opening.portal,
            cell: opening.cell,
            way: opening.way,
            at: Affine3A::from_rotation_translation(Quat::from_array(rot).normalize(), middle),
            half: Vec2::from_array(opening.half),
        }
    }
}

/// Puts the doorways of the session in this frame into the two lists.
pub(crate) fn show(
    (seen, open): (&mut SeenDoorways, &[Opening]),
    (closed, shut): (&mut ShutDoorways, &[Opening]),
) {
    for (all, openings) in [(&mut seen.0, open), (&mut closed.0, shut)] {
        all.clear();
        all.extend(openings.iter().map(SeenDoorway::from));
    }
}

impl SeenDoorways {
    /// The doorway with the number `portal`.
    pub fn get(&self, portal: u32) -> Option<&SeenDoorway> {
        self.0.iter().find(|doorway| doorway.portal == portal)
    }
}

/// The doorways of the shown cell whose door is shut while the cell behind it is there. The player
/// sees nothing of that cell and hears it through the door. The session fills this list in the same
/// way as [`SeenDoorways`], and no doorway is in both of them.
#[derive(Resource, Clone, Debug, Default, PartialEq)]
pub struct ShutDoorways(pub Vec<SeenDoorway>);

/// This entity and all below it are drawn only where the camera sees them through the doorway
/// with this number. They are not drawn at all when there is no such doorway any more.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Behind(pub u32);
