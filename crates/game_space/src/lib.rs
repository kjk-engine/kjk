//! What is in the sky of open space besides the stars of the galaxy: the suns, planets, moons,
//! rings and belts of the star system, and the ships that are too far away for their models.
//!
//! The game says in each frame what is there (`kjk_game::space_bodies`, the resources `SpaceSky`
//! and `FarCrafts`).
//!
//! - [`sky`] keeps a mesh and a material for each body, and writes the list of the bodies for the
//!   shader. A planet is a flat square, and `sky_bodies.wesl` works out for each pixel where the
//!   line of sight meets its air, its clouds, its ground and its ring.
//! - [`list`] makes the entry of a body in that list.
//! - [`surfaces`] paints the ground and the clouds of the planets as cube textures on threads
//!   beside the game.
//! - [`belts`] makes the mesh with the rocks of a belt.
//!
//! A scene without space has none of these meshes, so nothing of this crate is drawn there.

mod belts;
mod list;
mod sky;
mod surfaces;

#[cfg(feature = "probes")]
mod probes;

use kjk_game::systems::{ProbeGroup, SystemCrate};

/// The shader of everything in the sky.
const SHADERS: &[kjk_game::shader_checks::SystemShader] = &[kjk_game::system_shader!(
    "sky_bodies.wesl",
    clamped = ["skies.bodies["]
)];

/// The sky of open space as a rendering system that a program hands to the game
/// (`kjk_game::systems`, docs/SYSTEM-CRATES.md).
pub const SYSTEM: SystemCrate = SystemCrate {
    name: "space",
    plugin: |app| {
        app.add_plugins(sky::SkyPlugin);
    },
    shaders: SHADERS,
    area_builders: &[],
    vertex_attributes: &[],
    probes: PROBES,
};

#[cfg(feature = "probes")]
const PROBES: &[ProbeGroup] = &[("planets in the sky", probes::probes)];
#[cfg(not(feature = "probes"))]
const PROBES: &[ProbeGroup] = &[];
