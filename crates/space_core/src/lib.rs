//! The travel rules that come with kjk.
//!
//! [`Hyperdrive`] lets a ship fly fast through its star system and jump to every other one.
//! The numbers come from a record of the kind `travel`, so a mod can make the galaxy larger
//! or smaller, let ships jump only at gates, or make the jumps dangerous.

mod hyperdrive;

pub use hyperdrive::Hyperdrive;
