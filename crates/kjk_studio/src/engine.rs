//! The factions, the vehicles and the star systems that kjk Studio is built with.

/// What this build of kjk Studio consists of: the factions of the games, the vehicles of kjk
/// (the feature `vehicles`) and the star systems (the feature `space`).
///
/// # Panics
///
/// Panics when two of these crates have the same name or a record of kjk is
/// wrong. Every start of the program would do this, so no such build is released.
pub(crate) fn engine() -> &'static sim::Engine {
    type Register = fn(&mut sim::EngineBuilder) -> Result<(), sim::EngineError>;
    static ENGINE: std::sync::OnceLock<sim::Engine> = std::sync::OnceLock::new();
    ENGINE.get_or_init(|| {
        let parts: &[Register] = &[
            faction_builtin::register,
            #[cfg(feature = "vehicles")]
            vehicle_builtin::register,
            #[cfg(feature = "space")]
            space_builtin::register,
            #[cfg(feature = "space")]
            space_kotor::register,
        ];
        let mut engine = sim::EngineBuilder::new();
        for register in parts {
            if let Err(error) = register(&mut engine) {
                panic!("{error}");
            }
        }
        engine.build()
    })
}
