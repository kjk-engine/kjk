//! Numbers that somebody sets and that have limits.

use std::fmt;
use std::ops::RangeInclusive;

/// A number is outside of its limits. Whoever sets it gets this error. The
/// number is never changed to one that fits, because then nobody would know.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutOfLimits {
    what: &'static str,
    given: String,
    limits: [String; 2],
}

impl fmt::Display for OutOfLimits {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            what,
            given,
            limits: [least, most],
        } = self;
        write!(
            f,
            "{what} is {given}, and it has to be from {least} to {most}"
        )
    }
}

impl std::error::Error for OutOfLimits {}

/// Returns `given` when it is within `limits`. A NaN never is.
pub fn within<T: PartialOrd + fmt::Display>(
    what: &'static str,
    given: T,
    limits: RangeInclusive<T>,
) -> Result<T, OutOfLimits> {
    if limits.contains(&given) {
        return Ok(given);
    }
    Err(OutOfLimits {
        what,
        given: given.to_string(),
        limits: [limits.start(), limits.end()].map(T::to_string),
    })
}
