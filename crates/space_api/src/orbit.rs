//! Where a body is at a moment of the galaxy's time.
//!
//! The time is a whole number of milliseconds and the answer is a whole number
//! of millimetres. The sums between them run in `f64` with the engine's own
//! sine, so every computer comes to the same answer. The planet of a star is
//! exact to a tenth of a millimetre that way.

use collision::libm;
use record_types::FieldError;
use sim_core::DetQuat;

use crate::records::{OrbitRecord, SpinRecord};

const MM_PER_KM: f64 = 1_000_000.0;
const MS_PER_HOUR: f64 = 3_600_000.0;
const HOURS_PER_DAY: f64 = 24.0;
const TURN: f64 = 2.0 * std::f64::consts::PI;
const DEG_PER_TURN: f64 = 360.0;

/// The longest period, in milliseconds. It is about 285,000 years, and an `f64`
/// has every whole number up to it.
const LONGEST_MS: f64 = (1_u64 << 53) as f64;

/// The sine and the cosine of an angle in degrees.
fn sin_cos_deg(degrees: f64) -> (f64, f64) {
    let angle = degrees / DEG_PER_TURN * TURN;
    (libm::sin(angle), libm::cos(angle))
}

/// A period in milliseconds. One of 0 means that nothing moves.
fn period_ms(hours: f64, path: &str) -> Result<u64, FieldError> {
    let ms = (hours * MS_PER_HOUR).round();
    if !(0.0..=LONGEST_MS).contains(&ms) {
        return Err(FieldError::new(
            path,
            "a period is at least 0 and at most 285,000 years",
        ));
    }
    if ms < 1.0 && hours > 0.0 {
        return Err(FieldError::new(
            path,
            "the period is shorter than a millisecond",
        ));
    }
    Ok(ms as u64)
}

/// The share of the way around at `galaxy_ms`, from 0 to 1. Whole rounds are
/// taken away first, so the answer is as exact after a thousand years as on the
/// first day.
#[inline]
fn share(galaxy_ms: u64, period_ms: u64) -> f64 {
    if period_ms == 0 {
        return 0.0;
    }
    (galaxy_ms % period_ms) as f64 / period_ms as f64
}

/// A circle around a parent.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Orbit {
    radius_mm: f64,
    period_ms: u64,
    /// The angle at the start, in radians.
    phase: f64,
    /// The sine and the cosine of how far the circle leans.
    tilt: (f64, f64),
    /// The sine and the cosine of the direction around which it leans.
    node: (f64, f64),
}

impl Orbit {
    /// Reads the orbit in the field `path` of a record.
    pub fn new(record: &OrbitRecord, path: &str) -> Result<Self, FieldError> {
        let radius_mm = record.radius_km * MM_PER_KM;
        if radius_mm.is_nan() || radius_mm <= 0.0 {
            return Err(FieldError::new(
                format!("{path}.radius_km"),
                "an orbit has a radius of more than 0 km",
            ));
        }
        Ok(Self {
            radius_mm,
            period_ms: period_ms(
                record.period_days * HOURS_PER_DAY,
                &format!("{path}.period_days"),
            )?,
            phase: record.phase_deg / DEG_PER_TURN * TURN,
            tilt: sin_cos_deg(record.tilt_deg),
            node: sin_cos_deg(record.node_deg),
        })
    }

    /// How far the body is from the middle of its parent, in millimetres.
    pub fn radius_mm(&self) -> f64 {
        self.radius_mm
    }

    /// The body's place at `galaxy_ms` from the middle of its parent, in
    /// millimetres.
    #[inline]
    pub fn at(&self, galaxy_ms: u64) -> [i64; 3] {
        let (sin, cos) = self.angle(galaxy_ms);
        self.in_space(cos, sin)
            .map(|part| (part * self.radius_mm).round() as i64)
    }

    /// The body's speed at `galaxy_ms` along the axes of its parent, in metres
    /// per second.
    pub fn velocity(&self, galaxy_ms: u64) -> [f64; 3] {
        if self.period_ms == 0 {
            return [0.0; 3];
        }
        let (sin, cos) = self.angle(galaxy_ms);
        // A millimetre per millisecond is a metre per second.
        let speed = TURN * self.radius_mm / self.period_ms as f64;
        self.in_space(-sin, cos).map(|part| part * speed)
    }

    #[inline]
    fn angle(&self, galaxy_ms: u64) -> (f64, f64) {
        let angle = self.phase + share(galaxy_ms, self.period_ms) * TURN;
        (libm::sin(angle), libm::cos(angle))
    }

    /// A direction in the plane of the circle as one along the parent's axes.
    /// The first number is along the direction around which the circle leans.
    #[inline]
    fn in_space(&self, along: f64, across: f64) -> [f64; 3] {
        let ((sin_tilt, cos_tilt), (sin_node, cos_node)) = (self.tilt, self.node);
        [
            cos_node * along - sin_node * across * cos_tilt,
            sin_node * along + cos_node * across * cos_tilt,
            across * sin_tilt,
        ]
    }
}

/// How a body turns around itself.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spin {
    period_ms: u64,
    /// The angle at the start, in radians.
    phase: f64,
    /// How the axis leans.
    axis: DetQuat,
}

impl Spin {
    /// Reads the spin in the field `path` of a record.
    pub fn new(record: &SpinRecord, path: &str) -> Result<Self, FieldError> {
        let (sin, cos) = sin_cos_deg(record.tilt_deg / 2.0);
        Ok(Self {
            period_ms: period_ms(record.period_h, &format!("{path}.period_h"))?,
            phase: record.phase_deg / DEG_PER_TURN * TURN,
            axis: DetQuat::about([1.0, 0.0, 0.0], sin, cos),
        })
    }

    /// How the body is turned at `galaxy_ms`, along the axes of the system.
    pub fn at(&self, galaxy_ms: u64) -> DetQuat {
        let half = (self.phase + share(galaxy_ms, self.period_ms) * TURN) / 2.0;
        let turned = DetQuat::about([0.0, 0.0, 1.0], libm::sin(half), libm::cos(half));
        self.axis.after(turned)
    }
}
