//! The travel rules and the economy that come with kjk.
//!
//! [`Hyperdrive`] lets a ship fly fast through its star system and jump to every other one.
//! The numbers come from a record of the kind `travel`, so a mod can make the galaxy larger
//! or smaller, let ships jump only at gates, or make the jumps dangerous.
//!
//! [`Market`] makes the prices of the markets, and it tells the traders where to go. Its
//! numbers come from a record of the kind `economy`.

mod hyperdrive;
mod market;

pub use hyperdrive::Hyperdrive;
pub use market::Market;
