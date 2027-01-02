//! The factions, the vehicles and the star systems that kjk Studio is built with.

static ENGINE: std::sync::OnceLock<sim::Engine> = std::sync::OnceLock::new();

/// Makes the engine with the crates `parts` of a project after those of kjk. The program does
/// this once, before anything asks for the engine.
pub(crate) fn begin_with(parts: &[sim::Register]) -> Result<(), sim::EngineError> {
    let _ = ENGINE.set(engine_with(parts)?);
    Ok(())
}

/// What this program consists of: the factions of the games, the vehicles of kjk (the feature
/// `vehicles`), the star systems (the feature `space`) and the crates of a project.
///
/// # Panics
///
/// Panics when two of the crates of kjk have the same name or a record of kjk is
/// wrong. Every start of the program would do this, so no such build is released.
pub(crate) fn engine() -> &'static sim::Engine {
    ENGINE.get_or_init(|| engine_with(&[]).unwrap_or_else(|error| panic!("{error}")))
}

fn engine_with(parts: &[sim::Register]) -> Result<sim::Engine, sim::EngineError> {
    let own: &[sim::Register] = &[
        faction_builtin::register,
        #[cfg(feature = "vehicles")]
        vehicle_builtin::register,
        #[cfg(feature = "space")]
        space_builtin::register,
        #[cfg(feature = "space")]
        space_kotor::register,
    ];
    sim::Engine::of(own.iter().chain(parts).copied())
}
