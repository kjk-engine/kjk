//! Checks of which lasting script effects light what is near, on effects
//! made here with no install. Stacked copies of one effect give one light
//! for each of the effect's models. Different effects keep a light each.

use sim::SimId;

use super::{Lamp, LightKey, lit_copies};
use crate::probe_kit::{Checks, check};

/// The checks, for `stacked_effect_lights` in the approved tests.
pub fn probes() -> Checks {
    vec![
        ("stacked_copies_one_light", stacked_copies_one_light()),
        (
            "different_effects_two_lights",
            different_effects_two_lights(),
        ),
        ("every_model_of_a_row_lights", every_model_of_a_row_lights()),
        (
            "an_end_model_keeps_its_light",
            an_end_model_keeps_its_light(),
        ),
        (
            "a_hidden_copy_gives_no_light",
            a_hidden_copy_gives_no_light(),
        ),
        ("a_glowing_copy_lights_first", a_glowing_copy_lights_first()),
    ]
}

/// The damaged HK-47 in TSL's Ebon Hawk.
const HK: SimId = SimId(7);
/// The sparks effect's row in `visualeffects.2da`.
const SPARKS: u16 = 2067;
/// Another effect's row, which follows the sparks in `visualeffects.2da`.
const OTHER: u16 = 2068;
/// How many copies of the sparks eleven conversations leave on the HK.
const COPIES: usize = 11;

/// A shown model of a lasting effect of row `row` on the HK, the `part`th
/// model its row spawns.
fn lamp(row: u16, part: usize) -> Lamp {
    Lamp {
        shown: true,
        key: Some(LightKey {
            kept: (HK, row),
            part,
            lasting: true,
            source: None,
        }),
        glowing: true,
    }
}

/// A shown model of an effect the sim does not keep.
const KEYLESS: Lamp = Lamp {
    shown: true,
    key: None,
    glowing: true,
};

/// Eleven copies of the sparks effect on the HK give one light, the first
/// copy's.
fn stacked_copies_one_light() -> Result<String, String> {
    let lamps = vec![lamp(SPARKS, 0); COPIES];
    let lit = lit_copies(&lamps);
    check(
        lit == [0],
        format!("{COPIES} stacked copies light {lit:?}, [0] wanted"),
    )
}

/// Two different effects on the HK, twice each, keep a light each, in the
/// order they came. Two effects with no key both light.
fn different_effects_two_lights() -> Result<String, String> {
    let (sparks, other) = (lamp(SPARKS, 0), lamp(OTHER, 0));
    let lit = lit_copies(&[sparks, other, sparks, other, KEYLESS, KEYLESS]);
    let want = [0, 1, 4, 5];
    check(
        lit == want,
        format!("two effects twice each, then two with no key, light {lit:?}, {want:?} wanted"),
    )
}

/// A row with two models, stacked eleven times, gives two lights, one for
/// each model. The two models may stand on one node, as a power's fizzle
/// and its beam do at the hand. Each copy spawns its models one after the
/// other.
fn every_model_of_a_row_lights() -> Result<String, String> {
    let copy = [lamp(SPARKS, 0), lamp(SPARKS, 1)];
    let lamps: Vec<Lamp> = copy.iter().copied().cycle().take(2 * COPIES).collect();
    let lit = lit_copies(&lamps);
    check(
        lit == [0, 1],
        format!("{COPIES} copies of a row with two models light {lit:?}, [0, 1] wanted"),
    )
}

/// The model a lasting effect plays as it ends stands at the feet, as its
/// lasting model does, while the lasting model fades. Both give a light.
fn an_end_model_keeps_its_light() -> Result<String, String> {
    let lasting = lamp(SPARKS, 0);
    let mut ending = lasting;
    if let Some(key) = &mut ending.key {
        key.lasting = false;
    }
    let lit = lit_copies(&[lasting, ending]);
    check(
        lit == [0, 1],
        format!("a lasting model and its end model light {lit:?}, [0, 1] wanted"),
    )
}

/// A first copy still hidden after it was spawned gives no light. The
/// second copy, shown, gives the light.
fn a_hidden_copy_gives_no_light() -> Result<String, String> {
    let mut hidden = lamp(SPARKS, 0);
    hidden.shown = false;
    let lit = lit_copies(&[hidden, lamp(SPARKS, 0), lamp(SPARKS, 0)]);
    check(
        lit == [1],
        format!("a hidden copy then two shown copies light {lit:?}, [1] wanted"),
    )
}

/// When the first copy gives no glow in a frame, the first copy that
/// glows gives the light instead.
fn a_glowing_copy_lights_first() -> Result<String, String> {
    let mut dark = lamp(SPARKS, 0);
    dark.glowing = false;
    let lit = lit_copies(&[dark, dark, lamp(SPARKS, 0), lamp(SPARKS, 0)]);
    check(
        lit == [2],
        format!("two copies without a glow then two with one light {lit:?}, [2] wanted"),
    )
}
