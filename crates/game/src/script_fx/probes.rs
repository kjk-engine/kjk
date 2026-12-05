//! Checks of which lasting script effects light what is near, on effects
//! made here with no install. Stacked copies of one effect give one light.
//! Different effects keep a light each.

use sim::SimId;

use super::first_copies;
use crate::probe_kit::{Checks, check};

/// The checks, for `stacked_effect_lights` in the approved tests.
pub fn probes() -> Checks {
    vec![
        ("stacked_copies_one_light", stacked_copies_one_light()),
        (
            "different_effects_two_lights",
            different_effects_two_lights(),
        ),
    ]
}

/// The damaged HK-47 in TSL's Ebon Hawk.
const HK: SimId = SimId(7);
/// The sparks effect's row in `visualeffects.2da`.
const SPARKS: u16 = 2067;
/// How many copies of the sparks eleven conversations leave on the HK.
const COPIES: usize = 11;

/// Eleven copies of the sparks effect on the HK give one light, the first
/// copy's.
fn stacked_copies_one_light() -> Result<String, String> {
    let first = first_copies(std::iter::repeat_n(Some(((HK, SPARKS), None)), COPIES));
    let lit = first.iter().filter(|first| **first).count();
    check(
        first.first() == Some(&true) && lit == 1,
        format!("{COPIES} stacked copies give {lit} light(s), 1 wanted, from the first copy"),
    )
}

/// Two different effects on the HK, twice each, keep a light each, in the
/// order they came. Two effects with no key both light.
fn different_effects_two_lights() -> Result<String, String> {
    let other = Some(((HK, 2068), None));
    let sparks = Some(((HK, SPARKS), None));
    let first = first_copies([sparks, other, sparks, other, None, None].into_iter());
    let want = [true, true, false, false, true, true];
    check(
        first == want,
        format!(
            "two effects twice each, then two with no key, light as {first:?}, {want:?} wanted"
        ),
    )
}
