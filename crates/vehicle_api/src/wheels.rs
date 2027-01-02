//! The wheels of a vehicle, and how much of its weight each of them carries.

use record_types::{FieldError, join};
use sim_core::math::fmax;

use crate::records::VehicleRecord;

/// How many wheels a vehicle has at most.
pub const MAX_WHEELS: usize = 16;

/// Wheels that are closer together than this stand in one line, in metres. They
/// cannot hold a vehicle upright.
const IN_LINE_M: f32 = 0.2;

/// A checked wheel, in the order of the record.
#[derive(Debug, Clone, PartialEq)]
pub struct WheelDef {
    /// The name of the wheel in the record.
    pub name: String,
    /// Where its middle is while the vehicle stands on level ground, in metres
    /// from the middle of the vehicle.
    pub at: [f32; 3],
    pub radius: f32,
    pub width: f32,
    pub steers: bool,
    pub drives: bool,
    /// The node of the vehicle's model that is the wheel.
    pub node: Option<String>,
    /// The share of the vehicle's weight that the wheel carries then. The shares
    /// of all wheels are 1 together.
    pub share: f32,
}

/// Whether wheels at `places` stand in one line along the X axis or along the Y
/// axis, seen from above. The answer is for the distances in X and in Y.
pub(crate) fn in_line(wheels: &[WheelDef]) -> [bool; 2] {
    std::array::from_fn(|axis| {
        let places = wheels.iter().map(|wheel| wheel.at[axis]);
        let (low, high) = places.fold((f32::MAX, f32::MIN), |(low, high), at| {
            (if at < low { at } else { low }, fmax(high, at))
        });
        high - low < IN_LINE_M
    })
}

/// The wheels of `record`. The middle of the vehicle has to be between them, or
/// the vehicle would fall over.
pub(crate) fn wheels(record: &VehicleRecord) -> Result<Vec<WheelDef>, FieldError> {
    if record.wheels.len() > MAX_WHEELS {
        return Err(FieldError::new(
            "wheels",
            format!(
                "the vehicle has {} wheels, and it can have {MAX_WHEELS}",
                record.wheels.len()
            ),
        ));
    }
    let mut found = Vec::with_capacity(record.wheels.len());
    for (name, wheel) in &record.wheels {
        for (field, size) in [("radius_m", wheel.radius_m), ("width_m", wheel.width_m)] {
            if size <= 0.0 {
                return Err(FieldError::new(
                    join(&join("wheels", name), field),
                    format!("it is {size} and must be more than 0"),
                ));
            }
        }
        found.push(WheelDef {
            name: name.clone(),
            at: wheel.at,
            radius: wheel.radius_m,
            width: wheel.width_m,
            steers: wheel.steers,
            drives: wheel.drives,
            node: wheel.node.clone(),
            share: 0.0,
        });
    }
    if found.is_empty() {
        return Ok(found);
    }
    let shares = shares(&found);
    for (wheel, share) in found.iter_mut().zip(shares) {
        // The share is no number when a wheel is extremely far away.
        if share.is_nan() || share <= 0.0 {
            return Err(FieldError::new(
                join("wheels", &wheel.name),
                "the vehicle would fall over, because its middle is not between its wheels",
            ));
        }
        wheel.share = share;
    }
    Ok(found)
}

/// Splits the weight of a vehicle among its wheels so that it stands level. The
/// split is the most even one that does so.
fn shares(wheels: &[WheelDef]) -> Vec<f32> {
    let count = wheels.len() as f32;
    let line = in_line(wheels);
    let middle: [f32; 2] =
        std::array::from_fn(|axis| wheels.iter().map(|wheel| wheel.at[axis]).sum::<f32>() / count);
    let away = |wheel: &WheelDef| -> [f32; 2] {
        std::array::from_fn(|axis| {
            if line[axis] {
                0.0
            } else {
                wheel.at[axis] - middle[axis]
            }
        })
    };
    let (mut xx, mut xy, mut yy) = (0.0, 0.0, 0.0);
    for wheel in wheels {
        let [x, y] = away(wheel);
        xx += x * x;
        xy += x * y;
        yy += y * y;
    }
    // A share is `1 / count + a * x + b * y`. The shares hold the vehicle level
    // when the sums of `share * x` and of `share * y` are both zero.
    let across = xx * yy - xy * xy;
    let (a, b) = match line {
        [true, true] => (0.0, 0.0),
        [true, false] => (0.0, -middle[1] / yy),
        [false, true] => (-middle[0] / xx, 0.0),
        // Wheels on a slanted line hold the vehicle only along that line.
        [false, false] if across < 1e-4 => (-middle[0] / xx, 0.0),
        [false, false] => (
            (middle[1] * xy - middle[0] * yy) / across,
            (middle[0] * xy - middle[1] * xx) / across,
        ),
    };
    (wheels.iter())
        .map(|wheel| {
            let [x, y] = away(wheel);
            1.0 / count + a * x + b * y
        })
        .collect()
}
