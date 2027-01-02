//! What a build of the engine consists of.
//!
//! A program puts its engine together from crates. Each crate has a function
//! that adds what it has to an [`EngineBuilder`]. The crates of kjk do the same
//! as the crates of any other project, so a project can leave out one of kjk's
//! crates or put its own in its place without changing kjk.
//!
//! The API crates of combat, vehicles and space each have their own registry.
//! [`EngineBuilder::registry`] keeps them by their type, so this crate does not
//! have to know them.

use std::any::{Any, TypeId};
use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use combat_api::{CombatModeRegistry, CombatModeRegistryBuilder, ModeDescription};

use crate::SimPlugin;

/// How the ids of the crates of kjk start.
const OWN: &str = "kjk.";

/// A crate that is part of an engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativePlugin {
    /// A permanent name, such as `kjk.vehicles`. It starts with the name of the
    /// project.
    pub id: &'static str,
    /// It changes whenever the crate plays differently. Two players with
    /// different versions cannot play together, and a recording is played only
    /// with the version that made it.
    pub version: &'static str,
    /// Whether the crate works when several areas are active at once. A world
    /// with several areas is refused when a crate does not
    /// ([`Engine::check_several_cells`]).
    pub several_cells: bool,
}

/// Why something could not be added to an engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineError {
    /// There is one with this id already.
    Twice { what: &'static str, id: String },
    /// Something that the crate `id` adds is wrong.
    Wrong { id: String, why: String },
    /// Two mods want the same thing, and only one of them can have it. `what` is what both of
    /// them do, such as `replace the sensors`.
    Both { mods: [String; 2], what: String },
}

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Twice { what, id } if id.is_empty() => {
                write!(
                    f,
                    "the engine can have only one {what}, and it has one already"
                )
            }
            Self::Twice { what, id } => write!(f, "the engine has a {what} `{id}` already"),
            Self::Wrong { id, why } => write!(f, "the crate `{id}` cannot be added: {why}"),
            Self::Both { mods: [a, b], what } => write!(
                f,
                "the mods `{a}` and `{b}` both {what}, and only one mod can do that. Turn one of them off"
            ),
        }
    }
}

impl std::error::Error for EngineError {}

/// The function with which a crate adds what it has to an engine.
pub type Register = fn(&mut EngineBuilder) -> Result<(), EngineError>;

/// Puts an engine together.
#[derive(Default)]
pub struct EngineBuilder {
    plugins: Vec<NativePlugin>,
    stages: Vec<Arc<dyn SimPlugin>>,
    modes: CombatModeRegistryBuilder,
    registries: BTreeMap<TypeId, Box<dyn Any + Send + Sync>>,
}

impl EngineBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Says that a crate is part of the engine. Every crate that changes how
    /// the game plays has to do this.
    ///
    /// The id and the version of a crate from another project go into recordings
    /// and into what players compare before they play together. The crates of kjk
    /// (`kjk.*`) do not need that, because the version of kjk covers them.
    pub fn plugin(&mut self, plugin: NativePlugin) -> Result<(), EngineError> {
        if self.plugins.iter().any(|other| other.id == plugin.id) {
            return Err(EngineError::Twice {
                what: "plug-in",
                id: plugin.id.to_string(),
            });
        }
        if !plugin.id.starts_with(OWN) {
            self.modes.record_builtin_version(plugin.id, plugin.version);
        }
        self.plugins.push(plugin);
        Ok(())
    }

    /// Adds systems to the stages of the tick. In one stage the plug-ins run in
    /// the order in which they were added.
    pub fn stages(&mut self, stages: Arc<dyn SimPlugin>) {
        self.stages.push(stages);
    }

    /// Notes a version of combat for recordings and for the comparison between
    /// players.
    pub fn combat_version(&mut self, id: &'static str, version: &'static str) {
        self.modes.record_builtin_version(id, version);
    }

    /// Adds a combat mode under its reserved number.
    pub fn combat_mode(&mut self, index: u16, mode: ModeDescription) -> Result<(), EngineError> {
        let id = mode.id.clone();
        match self.modes.register_builtin(index, mode) {
            Ok(_) => Ok(()),
            Err(_) => Err(EngineError::Twice {
                what: "combat mode with the number of",
                id,
            }),
        }
    }

    /// The registry `R`, which is empty at first. An API crate offers a trait
    /// that puts something into its own registry.
    pub fn registry<R: Default + Send + Sync + 'static>(&mut self) -> &mut R {
        (self.registries.entry(TypeId::of::<R>()))
            .or_insert_with(|| Box::new(R::default()))
            .downcast_mut()
            .expect("the registry was stored under its own type")
    }

    pub fn build(self) -> Engine {
        Engine(Arc::new(Parts {
            plugins: self.plugins,
            stages: self.stages.into(),
            modes: self.modes.build(),
            registries: self.registries,
        }))
    }
}

struct Parts {
    plugins: Vec<NativePlugin>,
    stages: Arc<[Arc<dyn SimPlugin>]>,
    modes: CombatModeRegistry,
    registries: BTreeMap<TypeId, Box<dyn Any + Send + Sync>>,
}

/// An engine that a program has put together. It never changes, and a copy is
/// the same engine.
#[derive(Clone)]
pub struct Engine(Arc<Parts>);

impl Engine {
    /// The engine that consists of `parts`, which are added in this order.
    pub fn of(parts: impl IntoIterator<Item = Register>) -> Result<Self, EngineError> {
        let mut engine = EngineBuilder::new();
        for register in parts {
            register(&mut engine)?;
        }
        Ok(engine.build())
    }

    /// The crates that it consists of.
    pub fn plugins(&self) -> &[NativePlugin] {
        &self.0.plugins
    }

    /// The systems for the stages of the tick (`Level::with_stage_plugins`).
    pub fn stages(&self) -> Arc<[Arc<dyn SimPlugin>]> {
        Arc::clone(&self.0.stages)
    }

    /// The combat modes (`Level::with_combat_modes`).
    pub fn combat_modes(&self) -> &CombatModeRegistry {
        &self.0.modes
    }

    /// The registry `R`, if any crate put something into it.
    pub fn registry<R: 'static>(&self) -> Option<&R> {
        self.0.registries.get(&TypeId::of::<R>())?.downcast_ref()
    }

    /// Whether every crate works when several areas are active at once. A program asks before it
    /// makes a world with several areas. The error names the crates that do not.
    pub fn check_several_cells(&self) -> Result<(), String> {
        let bound = self.0.plugins.iter().filter(|plugin| !plugin.several_cells);
        let bound: Vec<&str> = bound.map(|plugin| plugin.id).collect();
        match bound.is_empty() {
            true => Ok(()),
            false => Err(format!(
                "several areas are active at once in this game, and these crates of the program do not work with that: {}",
                bound.join(", ")
            )),
        }
    }
}
