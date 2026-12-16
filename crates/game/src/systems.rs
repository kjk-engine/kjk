//! The rendering systems that live in crates of their own, above this one
//! (`crates/game_grass`, docs/BUILD.md). Only the programs (`kjk` and
//! `kjk-studio`) depend on them, so an edit in one compiles that crate and
//! the programs, not this crate or the programs' libraries.
//!
//! Each system crate gives one `SystemCrate`, and that is the only way it
//! reaches the game. A program hands its list in once, before any area
//! loads (`runtime::install`). From then on the game takes from that list
//! the system's plugin, its shaders, its area builders, the vertex
//! attributes of its meshes and its probe groups.

use std::sync::OnceLock;

use bevy::mesh::{MeshVertexAttribute, MeshVertexAttributeId};
use bevy::prelude::*;

use crate::area_builds::AreaBuilder;
use crate::shader_checks::SystemShader;

/// A rendering system in a crate of its own: everything the game takes
/// from it. A system crate exports one, as a constant.
pub struct SystemCrate {
    /// The system's name, for the log and for the messages that name it.
    pub name: &'static str,
    /// Adds the system to an app that draws a scene: its systems, its
    /// materials, its warm-up stand-ins (`warmup::register_stand_ins`) and
    /// its extract gates (`extract_gates::gate_material`).
    pub plugin: fn(&mut App),
    /// The system's shaders, each from `system_shader!`. They are loaded
    /// before the plugin is added, compiled again when their files change
    /// in a development build, and checked by `kjk sim probes`.
    pub shaders: &'static [SystemShader],
    /// What the system makes from an area while it loads, each builder
    /// with the builders it reads (`AreaBuilder::after`).
    pub area_builders: &'static [AreaBuilder],
    /// The vertex attributes of the system's own meshes, by the names the
    /// warm-up remembers their layouts with.
    pub vertex_attributes: &'static [(&'static str, MeshVertexAttribute)],
    /// The system's probe groups, which `kjk sim probes` runs beside the
    /// game's. Empty without the system's `probes` feature.
    pub probes: &'static [ProbeGroup],
}

/// A probe group: its name and what runs it.
pub type ProbeGroup = (&'static str, fn() -> Checks);

/// A probe group's checks, by name (`sim::probe::Checks`).
pub type Checks = Vec<(&'static str, Result<String, String>)>;

static INSTALLED: OnceLock<&'static [SystemCrate]> = OnceLock::new();

/// Installs the program's rendering systems (`runtime::install`, which
/// passes the game's own area builders). A second call changes nothing:
/// the systems a program has do not change while it runs.
///
/// Panics when the area builders cannot be ordered: a builder names one
/// in `after` that no system and not the game has, or the builders wait on
/// each other in a cycle.
pub(crate) fn install(systems: &'static [SystemCrate], game_builders: &[AreaBuilder]) {
    if INSTALLED.set(systems).is_err() {
        warn!(target: "systems", "the rendering systems were installed twice; the first list is kept");
        return;
    }
    let owners = std::iter::once(("the game", game_builders)).chain(
        systems
            .iter()
            .map(|system| (system.name, system.area_builders)),
    );
    match crate::area_builds::ordered(owners) {
        Ok(order) => crate::area_builds::install(order),
        Err(why) => panic!("the area builders cannot be ordered: {why}"),
    }
}

/// The rendering systems the program installed: none in a program or a
/// test that installed none.
pub fn installed() -> &'static [SystemCrate] {
    INSTALLED.get().copied().unwrap_or(&[])
}

/// Loads every installed system's shaders, then adds its plugin, to `app`
/// (`ScenePlugin`).
pub(crate) fn add(app: &mut App) {
    for system in installed() {
        debug!(target: "systems", name = system.name, "rendering system added");
        for shader in system.shaders {
            shader.load(app);
        }
        (system.plugin)(app);
    }
}

/// The vertex attribute that an installed system names `name`.
pub fn vertex_attribute(name: &str) -> Option<MeshVertexAttribute> {
    installed()
        .iter()
        .flat_map(|system| system.vertex_attributes)
        .find(|(known, _)| *known == name)
        .map(|(_, attribute)| *attribute)
}

/// The name an installed system gives the vertex attribute `id`.
pub fn vertex_attribute_name(id: MeshVertexAttributeId) -> Option<&'static str> {
    installed()
        .iter()
        .flat_map(|system| system.vertex_attributes)
        .find(|(_, known)| known.id == id)
        .map(|(name, _)| *name)
}
