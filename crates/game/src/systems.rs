//! The rendering systems that live in crates of their own, above this one
//! (`crates/game_grass`, docs/BUILD.md). Only the programs (`kjk` and
//! `kjk-studio`) depend on them, so an edit in one compiles that crate and
//! the programs, not this crate or the programs' libraries.
//!
//! Each system crate gives one `SystemCrate`, and that is the only way it
//! reaches the game. A program hands its list in once, before any area
//! loads (`runtime::install`). From then on the game takes from that list
//! the system's plugin, its shaders, its area builders, the vertex
//! attributes of its meshes and its probe groups. The rendering hub
//! (`crates/game_render`) gives the game its shaders, its area builders,
//! its vertex attributes and its probe groups the same way, as the first
//! entry of the list; it adds its plugins itself.

use std::path::Path;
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
    /// before the plugin is added, unless the system loaded them already
    /// (the rendering hub loads each where its plugin is built), compiled
    /// again when their files change in a development build, and checked
    /// by `kjk sim probes`.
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

static INSTALLED: OnceLock<Vec<&'static SystemCrate>> = OnceLock::new();

/// Held while `install` runs, so that the systems and the area builders are
/// installed together or not at all.
static INSTALLING: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Installs the program's rendering systems (`runtime::install`, which puts
/// the rendering hub first). The systems and the area builders are
/// installed in one step. A second call with the same systems, by name,
/// changes nothing, as a test that builds many apps in one process does.
///
/// Panics, naming the system: when a second call gives other systems; when
/// a system's shader has the file name of the game's or of another
/// system's; when its vertex attribute or area builder has the name of
/// another system's; or when the area builders cannot be ordered
/// (`area_builds::ordered`).
pub fn install(systems: &[&'static SystemCrate]) {
    let _installing = INSTALLING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let names = |list: &[&SystemCrate]| list.iter().map(|system| system.name).collect::<Vec<_>>();
    if let Some(known) = INSTALLED.get() {
        assert!(
            names(known) == names(systems),
            "the rendering systems were installed twice with different lists: first {:?}, then {:?}",
            names(known),
            names(systems)
        );
        return;
    }
    if let Err(why) = clashes(systems) {
        panic!("{why}");
    }
    let owners = systems
        .iter()
        .map(|system| (system.name, system.area_builders));
    match crate::area_builds::ordered(owners) {
        Ok(order) => crate::area_builds::install(order),
        Err(why) => panic!("the area builders cannot be ordered: {why}"),
    }
    let _ = INSTALLED.set(systems.to_vec());
}

/// A system's shader that takes the file name of the game's or of another
/// system's, or its vertex attribute that takes the name of another
/// system's. Two shaders of one file name would share one handle and one
/// path, and two attributes of one name or id would be read as one.
fn clashes(systems: &[&SystemCrate]) -> Result<(), String> {
    let mut shaders: Vec<(&str, &str)> = crate::shader_checks::SHADERS
        .iter()
        .map(|(file, _)| ("the game", *file))
        .collect();
    let mut attributes: Vec<(&str, &str, MeshVertexAttributeId)> = Vec::new();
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

/// The rendering systems the program installed, the rendering hub first:
/// none in a program or a test that installed none.
pub fn installed() -> &'static [&'static SystemCrate] {
    INSTALLED.get().map_or(&[], Vec::as_slice)
}

/// Each installed system's name, with its shaders' folder in the workspace
/// (`crates/<package>/src`, `SystemShader::folder`), in every build. A
/// system without shaders has none.
pub fn shader_folders() -> impl Iterator<Item = (&'static str, &'static Path)> {
    installed().iter().filter_map(|system| {
        let shader = system.shaders.first()?;
        Some((system.name, Path::new(shader.folder)))
    })
}

/// Loads every installed system's shaders that it has not loaded itself,
/// then adds its plugin, to `app` (`runtime::run`).
pub fn add(app: &mut App) {
    for system in installed() {
        debug!(target: "systems", name = system.name, "rendering system added");
        let loaded = app.world().resource::<Assets<Shader>>();
        let wanted: Vec<_> = system
            .shaders
            .iter()
            .filter(|shader| !loaded.contains(shader.handle().id()))
            .collect();
        for shader in wanted {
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
