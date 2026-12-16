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

/// Held while `install` runs, so that the systems and the area builders are
/// installed together or not at all.
static INSTALLING: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// What the game itself has that a system may not take the name of: its
/// area builders, its vertex attributes, its shaders' file names, and the
/// rendering hub's shaders, which the hub loads itself.
pub struct GameNames<'a> {
    pub builders: &'a [AreaBuilder],
    pub attributes: &'a [(&'static str, MeshVertexAttribute)],
    pub shaders: &'a [&'static str],
    pub hub_shaders: &'static [SystemShader],
}

static HUB_SHADERS: OnceLock<&'static [SystemShader]> = OnceLock::new();

/// The rendering hub's shaders (`crates/game_render`), as the program
/// installed them (`install`): none in a program or a test that installed
/// nothing. The checks of the shaders read them (`shader_checks`).
pub fn hub_shaders() -> &'static [SystemShader] {
    HUB_SHADERS.get().copied().unwrap_or(&[])
}

/// Installs the program's rendering systems (`runtime::install`, which
/// passes what the game has). The systems and the area builders are
/// installed in one step. A second call with the same systems, by name,
/// changes nothing, as a test that builds many apps in one process does.
///
/// Panics, naming the system: when a second call gives other systems; when
/// a system's shader, vertex attribute or area builder has the name of the
/// game's or another system's; or when the area builders cannot be ordered
/// (`area_builds::ordered`).
pub fn install(systems: &'static [SystemCrate], game: &GameNames) {
    let _installing = INSTALLING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let names = |list: &[SystemCrate]| list.iter().map(|system| system.name).collect::<Vec<_>>();
    if let Some(known) = INSTALLED.get() {
        assert!(
            names(known) == names(systems),
            "the rendering systems were installed twice with different lists: first {:?}, then {:?}",
            names(known),
            names(systems)
        );
        return;
    }
    if let Err(why) = clashes(systems, game) {
        panic!("{why}");
    }
    let owners = std::iter::once(("the game", game.builders)).chain(
        systems
            .iter()
            .map(|system| (system.name, system.area_builders)),
    );
    match crate::area_builds::ordered(owners) {
        Ok(order) => crate::area_builds::install(order),
        Err(why) => panic!("the area builders cannot be ordered: {why}"),
    }
    let _ = HUB_SHADERS.set(game.hub_shaders);
    let _ = INSTALLED.set(systems);
}

/// A system's shader or vertex attribute that takes the name of the game's
/// or of another system's. Two shaders of one file name would share one
/// handle and one path, and two attributes of one name or id would be read
/// as one.
fn clashes(systems: &[SystemCrate], game: &GameNames) -> Result<(), String> {
    let mut shaders: Vec<(&str, &str)> = game
        .shaders
        .iter()
        .map(|file| ("the game", *file))
        .chain(
            game.hub_shaders
                .iter()
                .map(|shader| ("the rendering hub", shader.file)),
        )
        .collect();
    let mut attributes: Vec<(&str, &str, MeshVertexAttributeId)> = game
        .attributes
        .iter()
        .map(|(name, attribute)| ("the game", *name, attribute.id))
        .collect();
    for system in systems {
        for shader in system.shaders {
            if let Some((owner, _)) = shaders.iter().find(|(_, file)| *file == shader.file) {
                return Err(format!(
                    "{}'s shader {} has the file name of a shader of {owner}",
                    system.name, shader.file
                ));
            }
            shaders.push((system.name, shader.file));
        }
        for (name, attribute) in system.vertex_attributes {
            if let Some((owner, known, _)) = attributes
                .iter()
                .find(|(_, known, id)| known == name || *id == attribute.id)
            {
                return Err(format!(
                    "{}'s vertex attribute {name} takes the name or the id of {owner}'s {known}",
                    system.name
                ));
            }
            attributes.push((system.name, name, attribute.id));
        }
    }
    Ok(())
}

/// The rendering systems the program installed: none in a program or a
/// test that installed none.
pub fn installed() -> &'static [SystemCrate] {
    INSTALLED.get().copied().unwrap_or(&[])
}

/// Loads every installed system's shaders, then adds its plugin, to `app`
/// (`ScenePlugin`).
pub fn add(app: &mut App) {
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
