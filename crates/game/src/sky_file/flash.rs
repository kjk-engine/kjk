//! The flash of a ship whose hull catches a sun. It ends by itself, however
//! long the hull stays in the light, and the next one needs the hull to turn
//! out of the light first.

/// How long a flash rises and how long it falls, in seconds.
const RISE_S: f64 = 0.08;
const FALL_S: f64 = 0.62;
/// The least time between the starts of two flashes of one ship, in seconds.
const APART_S: f64 = 3.0;
/// A flash starts at 1. Below this the hull has turned out of the light.
const DARK: f32 = 0.1;
/// A longer step of the clock is a jump, over which nothing is known.
const JUMP_S: f64 = 0.5;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Flash {
    began: Option<f64>,
    ready: bool,
    last: Option<f64>,
}

impl Flash {
    /// How bright the flash is at `seconds`, from 0 to 1, when the hull
    /// mirrors `lit` to the eye. A flash starts when `lit` reaches 1.
    pub fn at(&mut self, seconds: f64, lit: f32) -> f32 {
        let known = (self.last).is_some_and(|last| (0.0..JUMP_S).contains(&(seconds - last)));
        if !known {
            *self = Flash::default();
        }
        self.last = Some(seconds);
        if lit < DARK {
            self.ready = true;
        }
        let rested = self.began.is_none_or(|began| seconds - began > APART_S);
        if self.ready && rested && lit >= 1.0 {
            self.ready = false;
            self.began = Some(seconds);
        }
        let Some(began) = self.began else { return 0.0 };
        let since = seconds - began;
        if since < RISE_S {
            let part = (since / RISE_S) as f32;
            return part * part * (3.0 - 2.0 * part);
        }
        let left = (1.0 - (since - RISE_S) / FALL_S).max(0.0) as f32;
        left * left
    }
}
