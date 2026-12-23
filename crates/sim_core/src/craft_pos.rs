//! Places of crafts inside a cell, as whole numbers.
//!
//! An `f32` in metres has steps of half a millimetre at 4 km. A craft that
//! moves slower than about 1.5 cm/s would not move there at all, because each
//! tick adds less than half a step. A [`CraftPos`] has the same steps
//! everywhere in the cell.

use crate::universe::FRAME_STEP_MM;
use crate::wire::{ByteReader, DecodeError, Writer};

/// How many steps of a [`CraftPos`] are one metre.
pub const CRAFT_STEPS_PER_M: i64 = 1 << 14;

/// How many parts a step has, so that slow movement is not lost.
const PARTS: i64 = 1 << 8;

const PARTS_PER_M: i64 = CRAFT_STEPS_PER_M * PARTS;
const PARTS_PER_M_WIDE: i128 = PARTS_PER_M as i128;

const UM_PER_M: i128 = 1_000_000;

/// A place in the frame of a cell. One step is 1/16,384 m, and a place can be
/// 131 km from the origin on each axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct CraftPos {
    pub steps: [i32; 3],
    /// Parts of a step, 256 to the step. They count up from `steps`, also for a
    /// negative place.
    pub parts: [u8; 3],
}

impl CraftPos {
    pub const ORIGIN: Self = Self {
        steps: [0; 3],
        parts: [0; 3],
    };

    /// The place in parts of a step on one axis.
    fn fine(self, axis: usize) -> i64 {
        i64::from(self.steps[axis]) * PARTS + i64::from(self.parts[axis])
    }

    /// The place with these numbers of parts. There is none out of reach.
    fn from_fine(fine: [i64; 3]) -> Option<Self> {
        let mut at = Self::ORIGIN;
        for (axis, fine) in fine.into_iter().enumerate() {
            at.steps[axis] = i32::try_from(fine.div_euclid(PARTS)).ok()?;
            at.parts[axis] = fine.rem_euclid(PARTS) as u8;
        }
        Some(at)
    }

    /// The place nearest to `at`, in metres. There is none for a place out of
    /// reach and for a number that is not finite.
    pub fn from_metres(at: [f64; 3]) -> Option<Self> {
        let fine = at.map(|metres| (metres * PARTS_PER_M as f64).round());
        // The limit is far below the numbers that an `i64` cannot have.
        let reach = i32::MAX as f64 * PARTS as f64;
        (fine.iter().all(|fine| fine.abs() <= reach))
            .then(|| Self::from_fine(fine.map(|fine| fine as i64)))?
    }

    /// The place in metres, exact.
    pub fn metres(self) -> [f64; 3] {
        std::array::from_fn(|axis| self.fine(axis) as f64 / PARTS_PER_M as f64)
    }

    /// The place in metres as an `f32`, for the collision of an area. Whole
    /// steps are exact within 1,024 m of the origin.
    pub fn metres_f32(self) -> [f32; 3] {
        self.metres().map(|metres| metres as f32)
    }

    /// The place in whole millimetres, to the nearest one.
    pub fn to_mm(self) -> [i64; 3] {
        std::array::from_fn(|axis| nearest_ratio(self.fine(axis) * 125, PARTS_PER_M / 8))
    }

    /// The place in micrometres, to the nearest one.
    pub(crate) fn micrometres(self) -> [i128; 3] {
        std::array::from_fn(|axis| {
            let scaled = i128::from(self.fine(axis)) * UM_PER_M;
            (2 * scaled + PARTS_PER_M_WIDE).div_euclid(2 * PARTS_PER_M_WIDE)
        })
    }

    /// The place `by` micrometres on, to the nearest part of a step. A multiple
    /// of `FRAME_STEP_MM` is exact, because it is a whole number of steps.
    pub(crate) fn moved_um(self, by: [i128; 3]) -> Option<Self> {
        let mut fine = [0; 3];
        for (axis, by) in by.into_iter().enumerate() {
            let scaled = by.checked_mul(PARTS_PER_M_WIDE)?;
            let parts = (2 * scaled + UM_PER_M).div_euclid(2 * UM_PER_M);
            fine[axis] = self.fine(axis).checked_add(i64::try_from(parts).ok()?)?;
        }
        Self::from_fine(fine)
    }

    /// The place `way` metres on, to the nearest part of a step. There is none
    /// out of reach.
    pub fn past(self, way: [f64; 3]) -> Option<Self> {
        let way = way.map(|metres| (metres * PARTS_PER_M as f64).round());
        let most = i32::MAX as f64 * PARTS as f64;
        if !way.iter().all(|way| way.abs() <= most) {
            return None;
        }
        Self::from_fine(std::array::from_fn(|axis| {
            self.fine(axis) + way[axis] as i64
        }))
    }

    /// The way from `other` to here, in metres. The places are subtracted
    /// before anything is rounded, so the answer is as exact 100 km from the
    /// origin as beside it.
    pub fn minus(self, other: Self) -> [f32; 3] {
        std::array::from_fn(|axis| {
            ((self.fine(axis) - other.fine(axis)) as f64 / PARTS_PER_M as f64) as f32
        })
    }

    /// The place after `msec` at `velocity`, in metres per second. There is
    /// none when the craft would leave the reach of its cell, and then the
    /// origin of the cell has to follow first.
    pub fn moved(self, velocity: [f32; 3], msec: u32) -> Option<Self> {
        let seconds = f64::from(msec) / 1_000.0;
        self.past(velocity.map(|speed| f64::from(speed) * seconds))
    }

    pub fn encode(self, out: &mut Writer) {
        for steps in self.steps {
            out.u32(steps as u32);
        }
        for parts in self.parts {
            out.u8(parts);
        }
    }

    pub fn decode(input: &mut ByteReader<'_>) -> Result<Self, DecodeError> {
        let steps = [input.u32()?, input.u32()?, input.u32()?].map(|steps| steps as i32);
        let parts = [input.u8()?, input.u8()?, input.u8()?];
        Ok(Self { steps, parts })
    }
}

/// `a / b` to the nearest whole number, for a positive `b`. A half goes up.
const fn nearest_ratio(a: i64, b: i64) -> i64 {
    (2 * a + b).div_euclid(2 * b)
}

// A move of a frame's origin is a whole number of steps, so crafts move along
// without rounding.
const _: () = assert!(FRAME_STEP_MM * CRAFT_STEPS_PER_M % 1_000 == 0);
