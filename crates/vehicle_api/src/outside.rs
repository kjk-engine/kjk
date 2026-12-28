//! The look of a vehicle that the games have no model of (`VehicleRecord::outside`).

use record_types::FieldError;

use crate::inside::is_color;
use crate::records::OuterShape;

/// How many shapes the outside of a vehicle can have.
const MOST_SHAPES: usize = 512;

/// The farthest that a shape can be from the middle of its vehicle, and half of the size that it
/// can have, in metres.
const FAR_M: f32 = 5_000.0;

/// How many times wider or higher than its rear the front of a shape can be.
const WIDEST: f32 = 4.0;

pub(crate) fn check(shapes: &[OuterShape]) -> Result<(), FieldError> {
    if shapes.len() > MOST_SHAPES {
        return Err(FieldError::new(
            "outside",
            format!(
                "it has {} shapes, and there can be {MOST_SHAPES}",
                shapes.len()
            ),
        ));
    }
    for (nth, shape) in shapes.iter().enumerate() {
        let path = |field: &str| format!("outside[{nth}].{field}");
        if !(shape.at.iter()).all(|at| (-FAR_M..=FAR_M).contains(at)) {
            return Err(FieldError::new(
                path("at"),
                format!("it is more than {FAR_M} m away from the middle of the vehicle"),
            ));
        }
        if !(shape.half.iter()).all(|half| *half > 0.0 && *half <= FAR_M) {
            return Err(FieldError::new(
                path("half"),
                format!("each number goes from more than 0 to {FAR_M}"),
            ));
        }
        if !(shape.front.iter()).all(|share| (0.0..=WIDEST).contains(share)) {
            return Err(FieldError::new(
                path("front"),
                format!("each number goes from 0 to {WIDEST}"),
            ));
        }
        if !shape.turn_deg.iter().all(|turn| turn.is_finite()) {
            return Err(FieldError::new(path("turn_deg"), "it is no angle"));
        }
        is_color(&path("color"), Some(shape.color))?;
    }
    Ok(())
}
