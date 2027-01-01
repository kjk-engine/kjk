//! The arithmetic of a face file: from how the drivers moved and how strong
//! each control is, to where the face bones stand.

use std::sync::Arc;

use asset_odyssey::face::{FaceFile, PARTS};
use bevy::math::{Quat, Vec3};

/// The farthest (metres) a face bone may move from its rest.
pub const MAX_OFFSET: f32 = 0.08;
/// The most (radians) a face bone may turn from its rest.
pub const MAX_TURN: f32 = 1.4;

/// The rotation vector of the shortest turn that `turn` stands for.
pub fn turn_vector(turn: Quat) -> Vec3 {
    let turn = if turn.w < 0.0 { -turn } else { turn };
    turn.to_scaled_axis()
}

/// How a bone moved from its rest: the change of its position, then the
/// rotation vector of `rest^-1 * now`. A bone at its rest gives exact zeros.
pub fn moved(rest: (Vec3, Quat), now: (Vec3, Quat)) -> [f32; PARTS] {
    let offset = now.0 - rest.0;
    let turn = if now.1 == rest.1 {
        Vec3::ZERO
    } else {
        turn_vector(rest.1.inverse() * now.1)
    };
    if !offset.is_finite() || !turn.is_finite() {
        return [0.0; PARTS];
    }
    [offset.x, offset.y, offset.z, turn.x, turn.y, turn.z]
}

/// Where a bone stands that rests at `rest` and moved by `by`, held within
/// `MAX_OFFSET` and `MAX_TURN`. Zeros give the exact bits of the rest.
pub fn placed(rest: (Vec3, Quat), by: &[f32]) -> (Vec3, Quat) {
    let offset = Vec3::new(by[0], by[1], by[2]);
    let turn = Vec3::new(by[3], by[4], by[5]);
    let position = if offset == Vec3::ZERO || !offset.is_finite() {
        rest.0
    } else {
        rest.0 + offset.clamp_length_max(MAX_OFFSET)
    };
    let rotation = if turn == Vec3::ZERO || !turn.is_finite() {
        rest.1
    } else {
        (rest.1 * Quat::from_scaled_axis(turn.clamp_length_max(MAX_TURN))).normalize()
    };
    (position, rotation)
}

/// Multiplies a face file's matrices. It allocates only when it is made.
#[derive(Debug, Clone)]
pub struct Solver {
    file: Arc<FaceFile>,
    /// What `out` was solved from.
    state: Vec<f32>,
    weights: Vec<f32>,
    out: Vec<f32>,
}

impl Solver {
    pub fn new(file: Arc<FaceFile>) -> Self {
        Solver {
            state: vec![0.0; file.drivers.len() * PARTS],
            weights: vec![0.0; file.controls.len()],
            out: vec![0.0; file.rows()],
            file,
        }
    }

    pub fn file(&self) -> &Arc<FaceFile> {
        &self.file
    }

    /// How each face bone moved from its rest, `PARTS` numbers a bone, as of
    /// the last `solve`.
    pub fn out(&self) -> &[f32] {
        &self.out
    }

    /// How each face bone moves for the drivers' `state` (`PARTS` numbers a
    /// driver, from `moved`) and the controls' `weights`. Inputs equal to
    /// the last ones give the last result again.
    pub fn solve(&mut self, state: &[f32], weights: &[f32]) -> &[f32] {
        if self.state == state && self.weights == weights {
            return &self.out;
        }
        self.state.copy_from_slice(state);
        self.weights.copy_from_slice(weights);
        self.out.fill(0.0);
        let rows = self.file.rows();
        if rows > 0 {
            for (columns, by) in [
                (&self.file.follow, &self.state),
                (&self.file.control, &self.weights),
            ] {
                for (column, &by) in columns.chunks_exact(rows).zip(by) {
                    // Most drivers and controls are at rest at any one time.
                    if by != 0.0 && by.is_finite() {
                        for (out, number) in self.out.iter_mut().zip(column) {
                            *out += number * by;
                        }
                    }
                }
            }
        }
        &self.out
    }
}
