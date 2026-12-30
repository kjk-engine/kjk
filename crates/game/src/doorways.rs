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
//! - Whatever else is drawn for that cell has [`Behind`], such as its people, their weapons and
//!   their shots. The renderer cuts it in the same way.

use std::collections::BTreeSet;

use bevy::math::Affine3A;
use bevy::prelude::*;
use sim::{CellId, RigidXform};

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

impl SeenDoorways {
    /// The doorway with the number `portal`.
    pub fn get(&self, portal: u32) -> Option<&SeenDoorway> {
        self.0.iter().find(|doorway| doorway.portal == portal)
    }
}

/// The numbers of the doorways through which the last picture showed the other cell. The renderer
/// fills this list in each frame (`game_render::doorway_view`). Every other doorway of
/// [`SeenDoorways`] has a shut door in the picture, for example while the scene behind it is still
/// loading. The door is among the open ones while it slides.
///
/// A program without a renderer does not have this resource. All doorways are open there.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct DrawnOpen(pub BTreeSet<u32>);

impl DrawnOpen {
    /// Whether the player could look through the doorway with the number `portal`.
    pub fn contains(&self, portal: u32) -> bool {
        self.0.contains(&portal)
    }
}

/// This mesh has things of the shown cell and of the cells behind its doorways, such as the marks
/// and the sparks of a whole fight. The renderer draws it without a cut.
#[derive(Component, Clone, Copy, Debug)]
pub struct OnBothSides;

/// This entity and all below it are drawn only where the camera sees them through the doorway
/// with this number. They are not drawn at all when there is no such doorway any more.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Behind(pub u32);
