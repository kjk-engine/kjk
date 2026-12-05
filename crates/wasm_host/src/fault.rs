//! What can go wrong with a WASM mod.

use std::fmt;

/// A fault of one WASM mod. Each variant names the mod's ID and says what
/// went wrong.
///
/// A fault at load time (`Invalid`) means the mod is not loaded. A fault
/// during a hook call (`Trap`, `FuelExhausted`, `BadOutput`) discards that
/// call's output, and the sim continues as if the hook had not run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModFault {
    /// The module was refused when it was validated or loaded.
    Invalid { mod_id: String, why: String },
    /// The module trapped during a call, for example on an out-of-bounds
    /// memory access, an `unreachable` instruction or a stack overflow.
    Trap { mod_id: String, why: String },
    /// The module used all of its fuel for the call.
    FuelExhausted { mod_id: String },
    /// The module returned a status other than 0, or wrote an output the
    /// host refuses.
    BadOutput { mod_id: String, why: String },
}

impl ModFault {
    /// The ID of the mod at fault.
    pub fn mod_id(&self) -> &str {
        match self {
            ModFault::Invalid { mod_id, .. }
            | ModFault::Trap { mod_id, .. }
            | ModFault::FuelExhausted { mod_id }
            | ModFault::BadOutput { mod_id, .. } => mod_id,
        }
    }

    pub(crate) fn invalid(mod_id: &str, why: impl fmt::Display) -> ModFault {
        ModFault::Invalid {
            mod_id: mod_id.to_string(),
            why: why.to_string(),
        }
    }

    pub(crate) fn bad_output(mod_id: &str, why: impl fmt::Display) -> ModFault {
        ModFault::BadOutput {
            mod_id: mod_id.to_string(),
            why: why.to_string(),
        }
    }
}

impl fmt::Display for ModFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ModFault::Invalid { mod_id, why } => {
                write!(f, "the WASM module of mod {mod_id} was refused: {why}")
            }
            ModFault::Trap { mod_id, why } => {
                write!(f, "the WASM module of mod {mod_id} trapped: {why}")
            }
            ModFault::FuelExhausted { mod_id } => {
                write!(
                    f,
                    "the WASM module of mod {mod_id} ran out of fuel, so its output was discarded"
                )
            }
            ModFault::BadOutput { mod_id, why } => {
                write!(
                    f,
                    "the WASM module of mod {mod_id} gave an output the host refuses: {why}"
                )
            }
        }
    }
}

impl std::error::Error for ModFault {}
