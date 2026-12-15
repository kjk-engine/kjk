//! Shared radial ring geometry used by both the stock power wheel
//! (`screens::wheel`) and the declarative `radial_wheel` UI component.

/// How far bearing `a` is from bearing `b`, from -180 to 180 degrees.
pub fn apart(a: f32, b: f32) -> f32 {
    (a - b + 180.0).rem_euclid(360.0) - 180.0
}

/// Bearing in degrees clockwise from straight up (0° = top, 90° = right,
/// 180° = bottom, 270° = left) for an offset `[dx, dy]` in screen coordinates
/// (+x right, +y down).
pub fn bearing_deg(dx: f32, dy: f32) -> f32 {
    dx.atan2(-dy).to_degrees().rem_euclid(360.0)
}

/// Unit offset `[dx, dy]` in screen coordinates (+x right, +y down) for a
/// clockwise bearing in degrees from straight up.
pub fn direction(bearing_deg: f32) -> [f32; 2] {
    let rad = bearing_deg.to_radians();
    [rad.sin(), -rad.cos()]
}

/// Returns the slot index in `angles` (degrees clockwise from up) nearest to
/// `bearing`. Returns `None` if `angles` is empty.
pub fn nearest_angle(angles: &[f32], bearing: f32) -> Option<usize> {
    let far = |slot: &usize| apart(bearing, angles[*slot]).abs();
    (0..angles.len()).min_by(|a, b| far(a).total_cmp(&far(b)))
}

/// Returns evenly spaced bearings (degrees clockwise from up) for `slots`
/// items around a wheel, starting at `start_deg`.
pub fn uniform_angles(slots: usize, start_deg: f32) -> Vec<f32> {
    if slots == 0 {
        return Vec::new();
    }
    let step = 360.0 / slots as f32;
    (0..slots)
        .map(|i| (start_deg + i as f32 * step).rem_euclid(360.0))
        .collect()
}

/// Polar hit-test result inside a radial wheel centered at `center`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolarHit {
    /// Inside the inner hub (`dist < inner_radius`).
    Hub,
    /// Inside the active ring (`inner_radius <= dist <= outer_radius`), on the
    /// slot index nearest to the pointer's bearing.
    Slot(usize),
}

/// Performs a polar hit-test of `point` against a radial wheel centered at
/// `center` with `[inner_radius, outer_radius]` and slot bearings `angles`.
pub fn polar_hit(
    center: [f32; 2],
    inner_radius: f32,
    outer_radius: f32,
    angles: &[f32],
    point: [f32; 2],
) -> Option<PolarHit> {
    let dx = point[0] - center[0];
    let dy = point[1] - center[1];
    let dist = (dx * dx + dy * dy).sqrt();
    if dist > outer_radius {
        return None;
    }
    if dist < inner_radius {
        return Some(PolarHit::Hub);
    }
    let bearing = bearing_deg(dx, dy);
    nearest_angle(angles, bearing).map(PolarHit::Slot)
}
