//! The rain a film script sets on the film clock (`rain`, `RainSet`).

/// The rain's intensity going from `from` to `to` over `seconds`, starting
/// `start` seconds into the film clock. It eases in and out (smoothstep),
/// and holds `from` before and `to` after.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RainRamp {
    pub from: f32,
    pub to: f32,
    pub seconds: f32,
    pub start: f32,
}

impl RainRamp {
    /// The intensity at `clock` seconds of the film clock.
    pub fn at(&self, clock: f32) -> f32 {
        let s = if self.seconds > 0.0 {
            ((clock - self.start) / self.seconds).clamp(0.0, 1.0)
        } else if clock >= self.start {
            1.0
        } else {
            0.0
        };
        let eased = s * s * (3.0 - 2.0 * s);
        self.from + (self.to - self.from) * eased
    }
}
