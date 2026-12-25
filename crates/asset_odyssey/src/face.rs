//! A head's face file, `models/<head>.kjkface`, as the engine uses it
//! (docs/FACE.md). It says how the head's own face bones (`fx_00` and so on)
//! follow the bones that the games' clips move.

use std::sync::Arc;

/// How many numbers describe how a bone moved from its rest: the change of
/// its position (metres), then its turn as a rotation vector (radians).
pub const PARTS: usize = 6;

/// How many mouth shapes a `.lip` file knows.
pub const LIP_SHAPES: usize = 16;

/// The prefix of a face bone's name.
pub const BONE_PREFIX: &str = "fx_";

/// The seven bones that the games' `talk` clip moves.
pub const MOUTH_DRIVERS: [&str; 7] = [
    "f_jaw_g",
    "f_um_g",
    "f_lmc_g",
    "f_rmc_g",
    "f_llm_g",
    "f_rlm_g",
    "f_tonguetip_g",
];

/// A face file whose sizes have been checked. All names are lowercase.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FaceFile {
    /// The bones that the games' clips move.
    pub drivers: Vec<String>,
    /// The lowest and the highest value of each of a driver's `PARTS`
    /// numbers, driver after driver. The numbers are held between them before
    /// `follow` is applied. Empty when the file has no limits.
    pub limits: Vec<(f32, f32)>,
    /// The bones that the engine computes.
    pub bones: Vec<String>,
    /// The named face controls.
    pub controls: Vec<String>,
    /// How the bones follow the drivers, column after column. There are
    /// `PARTS` columns for each driver, each with `PARTS` numbers for each
    /// bone.
    pub follow: Vec<f32>,
    /// How each control moves the bones, column after column, one column for
    /// each control.
    pub control: Vec<f32>,
    /// The weight of every control in each of the `LIP_SHAPES` mouth shapes,
    /// shape after shape. Empty when the file has no mouth shapes.
    pub visemes: Vec<f32>,
    /// The controls that close the left and the right eye.
    pub blink: [Option<usize>; 2],
    /// By which part of its size the head is larger than the head that masks are
    /// made for: 0.08 for a head that is 8% larger, and less than 0 for a smaller
    /// one. The sliders of a person change it.
    pub larger: f32,
    /// How the lids of the left and the right eye meet in every expression.
    pub meet: [Vec<Meet>; 2],
    /// How this head's lower lip reaches its upper teeth.
    pub tuck: Tuck,
    /// How far the lips come apart. None where the file does not say it.
    pub opens: Option<Opens>,
}

/// How far (metres) the middle of the lips comes apart for one unit of every
/// control and of every number of the drivers. A negative number brings them
/// together.
#[derive(Debug, Clone, PartialEq)]
pub struct Opens {
    pub control: Vec<f32>,
    pub follow: Vec<f32>,
}

/// How the lids of a closed eye still meet while a muscle moves the skin
/// around the eye.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Meet {
    /// The control that puts the lids back in their place. The engine sets its
    /// strength itself: how far the eye is closed times the strength of
    /// `muscle`.
    pub control: usize,
    /// The control that moves the skin around the eye.
    pub muscle: usize,
}

/// How the lower lip of a head reaches the upper teeth for an F or V. The
/// lips and teeth of no two heads lie the same way.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tuck {
    /// `lips_toward` for a closed jaw, and how much more each whole
    /// `jaw_drop` needs. It is never less than 0.
    pub toward: (f32, f32),
    /// The furthest `jaw_drop` from which the lip still reaches the teeth.
    pub jaw: f32,
    /// How far the lower lip rolls in (`lip_suck_lb` and `lip_suck_rb`).
    pub suck: f32,
    /// How far the upper lip rises (`upper_lip_raiser`) so that the edge of
    /// the teeth shows: for a closed jaw, and how much more each whole
    /// `jaw_drop` needs.
    pub lift: (f32, f32),
}

impl Default for Tuck {
    fn default() -> Self {
        Tuck {
            toward: (-0.17, 1.9),
            jaw: 0.2,
            suck: 0.12,
            lift: (0.2, 0.0),
        }
    }
}

impl FaceFile {
    /// The size of the head, where 1 is the size that masks are made for.
    pub fn size(&self) -> f32 {
        1.0 + self.larger
    }

    /// How many numbers a column of `follow` or `control` has.
    pub fn rows(&self) -> usize {
        self.bones.len() * PARTS
    }

    /// `number`, which is number `part` of driver `driver`, held within the
    /// file's limits.
    pub fn held(&self, driver: usize, part: usize, number: f32) -> f32 {
        match self.limits.get(driver * PARTS + part) {
            Some(&(low, high)) => number.clamp(low, high),
            None => number,
        }
    }

    /// The column of `follow` for number `part` of driver `driver`.
    pub fn follow_column(&self, driver: usize, part: usize) -> &[f32] {
        let rows = self.rows();
        let at = (driver * PARTS + part) * rows;
        &self.follow[at..at + rows]
    }

    /// The column of `control` for control `control`.
    pub fn control_column(&self, control: usize) -> &[f32] {
        let rows = self.rows();
        &self.control[control * rows..(control + 1) * rows]
    }

    /// The place of control `name` (lowercase).
    pub fn control_named(&self, name: &str) -> Option<usize> {
        self.controls.iter().position(|control| control == name)
    }

    /// The place of driver `name` (lowercase).
    pub fn driver_named(&self, name: &str) -> Option<usize> {
        self.drivers.iter().position(|driver| driver == name)
    }

    /// The control weights of mouth shape `shape`, if the file has them.
    pub fn viseme(&self, shape: usize) -> Option<&[f32]> {
        let width = self.controls.len();
        if self.visemes.is_empty() {
            return None;
        }
        self.visemes.get(shape * width..(shape + 1) * width)
    }
}

/// How much a face moves by itself, each 1 as the engine has it and 0 for
/// not at all (`[face]` in `models/<head>.toml`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Life {
    /// How often the eyes blink.
    pub blink: f32,
    /// How far the eyes dart about.
    pub saccades: f32,
    /// How far the lids follow the eyes.
    pub lid_follow: f32,
}

impl Default for Life {
    fn default() -> Self {
        Life {
            blink: 1.0,
            saccades: 1.0,
            lid_follow: 1.0,
        }
    }
}

/// The face of a model that has a face file.
#[derive(Debug, Clone)]
pub struct FaceIr {
    pub file: Arc<FaceFile>,
    pub life: Life,
}
