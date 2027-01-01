//! The wrinkles that a moving face makes. A skin's `_w` picture holds their
//! relief: red the lines on the forehead, green the folds between the brows
//! and on the nose, blue the lines beside and under the eyes, and alpha the
//! folds beside the nose and the mouth. How deep each of the four is on
//! each side of the face follows from the face's controls and from the
//! bones that a clip moves. The skin shader reads these strengths and how
//! far the lips are apart (`odyssey_skin.wesl`).

use std::sync::{Arc, Mutex, PoisonError, Weak};

use asset_odyssey::face::{FaceFile, Opens, PARTS};
use bevy::asset::uuid_handle;
use bevy::prelude::*;
use bevy::render::storage::ShaderBuffer;

use super::{FaceRig, over};
use crate::scene::{PrimaryScene, SceneModel};

/// The strengths of every body's face (`FaceWrinkles`), which each skin
/// with a `_w` picture reads.
pub const FACE_WRINKLES: Handle<ShaderBuffer> =
    uuid_handle!("5d0c7e1a-3b84-4f6d-9a27-c18e64b0f359");

/// How many models the shader's list has a place for, as many as the light
/// probes' list has (`light_probes::PROBE_SLOTS`).
pub const FACES: usize = 1024;

/// The four parts of the `_w` picture, each on the character's left and
/// right side.
pub const GROUPS: usize = 8;

/// The controls that make each part's wrinkles, without their side, and how
/// deep each makes them at full strength.
const MADE_BY: [&[(&str, f32)]; GROUPS / 2] = [
    &[("inner_brow_raiser", 0.85), ("outer_brow_raiser", 0.85)],
    &[("brow_lowerer", 1.0), ("nose_wrinkler", 0.7)],
    &[
        ("cheek_raiser", 0.9),
        ("lid_tightener", 0.35),
        ("lip_corner_puller", 0.35),
    ],
    &[
        ("lip_corner_puller", 0.9),
        ("upper_lip_raiser", 0.6),
        ("nose_wrinkler", 0.6),
        ("dimpler", 0.5),
        ("lip_stretcher", 0.3),
    ],
];

/// How a head's controls and drivers make its wrinkles.
pub struct Wrinkles {
    by: Arc<Causes>,
    /// How deep each group is now, from 0 to 1.
    pub now: [f32; GROUPS],
    /// The share of the light that the lips keep away from the teeth. It
    /// stays 0 on a head whose file does not say how its lips come apart.
    pub shaded: f32,
}

/// What makes the wrinkles of the heads with one face file.
#[derive(Default)]
struct Causes {
    /// The controls of each group, and how much of it each makes.
    controls: [Vec<(usize, f32)>; GROUPS],
    /// The numbers of the drivers that make each group, and how much of it
    /// one unit makes.
    drivers: [Vec<(usize, f32)>; GROUPS],
    /// How far the lips come apart for each control and driver.
    opens: Option<Opens>,
    /// The controls that pull the corners of the mouth up in a smile.
    smiles: Vec<usize>,
}

/// The share of the light that reaches the teeth behind lips that just part.
/// In films of 8 people who speak, the lightest place in the mouth has 0.13
/// of the cheek's light while the lips are 1.4 mm apart, 0.35 at 4 mm, 0.54 at
/// 7.5 mm and 1.07 at 15 mm. Teeth that are always bright look like a white
/// strip between nearly closed lips.
const LEAST_LIGHT: f32 = 0.07;
/// How far apart (metres) the lips let all the light in, and how much more
/// each millimetre lets in while the mouth smiles. A smile also lifts the
/// upper lip off the teeth.
const WIDE_OPEN: f32 = 0.026;
const SMILE_LIGHTS: f32 = 0.8;
/// The same as `WIDE_OPEN` for a mouth that speaks and does not smile, and how
/// the light levels off there. The upper lip still shades the teeth then. In films
/// of people who speak in anger or grief, the teeth are no lighter than the skin
/// at 15 mm. In glad speech they are 1.65 times as light. The value of a smile
/// made the teeth of a speaker only a third as light as those in the films while
/// the lips are 4 mm apart.
const SPEAKS_OPEN: f32 = 0.013;
const SHADE_STAYS: f32 = 0.8;

/// The causes for each face file that something still uses. To find them takes
/// 7 ms, so the thread that reads a head does it (`prepare`).
static CAUSES: Mutex<Vec<(Weak<FaceFile>, Arc<Causes>)>> = Mutex::new(Vec::new());

/// Finds what makes the wrinkles of a head with the face `file`, so that the
/// frame that spawns it does not have to.
pub fn prepare(file: &Arc<FaceFile>) {
    causes(file);
}

fn causes(file: &Arc<FaceFile>) -> Arc<Causes> {
    let known = || CAUSES.lock().unwrap_or_else(PoisonError::into_inner);
    let own = Arc::downgrade(file);
    let found = (known().iter())
        .find(|(of, _)| of.ptr_eq(&own))
        .map(|(_, causes)| causes.clone());
    found.unwrap_or_else(|| {
        let causes = Arc::new(Causes::new(file));
        let mut known = known();
        known.retain(|(of, _)| of.strong_count() > 0);
        known.push((own, causes.clone()));
        causes
    })
}

impl Causes {
    fn new(file: &FaceFile) -> Self {
        let mut made = Causes {
            opens: file.opens.clone(),
            smiles: (["lip_corner_puller_l", "lip_corner_puller_r"].iter())
                .filter_map(|name| file.control_named(name))
                .collect(),
            ..default()
        };
        for (group, (controls, drivers)) in
            (made.controls.iter_mut().zip(&mut made.drivers)).enumerate()
        {
            let side = ["l", "r"][group % 2];
            for (name, amount) in MADE_BY[group / 2] {
                let Some(control) = file.control_named(&format!("{name}_{side}")) else {
                    continue;
                };
                controls.push((control, *amount));
                for number in 0..file.drivers.len() * PARTS {
                    let share = likeness(
                        file.follow_column(number / PARTS, number % PARTS),
                        file.control_column(control),
                    );
                    if share != 0.0 {
                        drivers.push((number, share * amount));
                    }
                }
            }
        }
        made
    }
}

impl Wrinkles {
    pub fn new(file: &Arc<FaceFile>) -> Self {
        Wrinkles {
            by: causes(file),
            now: [0.0; GROUPS],
            shaded: 0.0,
        }
    }

    /// Finds how deep the wrinkles are for the controls' `weights` and the
    /// drivers' `state`.
    pub fn follow(&mut self, weights: &[f32], state: &[f32]) {
        for ((now, controls), drivers) in
            (self.now.iter_mut().zip(&self.by.controls)).zip(&self.by.drivers)
        {
            let by_clip: f32 = (drivers.iter())
                .map(|(number, share)| state[*number] * share)
                .sum();
            *now = (controls.iter()).fold(by_clip.clamp(0.0, 1.0), |deep, (control, share)| {
                over(deep, (weights[*control] * share).clamp(0.0, 1.0))
            });
        }
        if let Some(opens) = &self.by.opens {
            let sum = |by: &[f32], numbers: &[f32]| -> f32 {
                by.iter().zip(numbers).map(|(by, number)| by * number).sum()
            };
            let apart = sum(&opens.control, weights) + sum(&opens.follow, state);
            let apart = apart.max(0.0);
            let smile: f32 = self.by.smiles.iter().map(|at| weights[*at]).sum::<f32>() * 0.5;
            let smile = smile.clamp(0.0, 1.0);
            let smiling = apart / WIDE_OPEN * (1.0 + SMILE_LIGHTS * smile);
            let speaking = SHADE_STAYS * (1.0 - (-apart / SPEAKS_OPEN / SHADE_STAYS).exp());
            let light = speaking + (smiling - speaking) * smile;
            self.shaded = 1.0 - (LEAST_LIGHT + light).min(1.0);
        }
    }
}

/// How much of a control's movement `follows` makes, where the two move the
/// face the same way. A movement of another kind counts little.
fn likeness(follows: &[f32], control: &[f32]) -> f32 {
    // A millimetre counts as much as a turn of about one degree.
    const TURN_PER_M: f32 = 20.0;
    let weigh = |a: &[f32], b: &[f32]| -> f32 {
        (a.iter().zip(b).enumerate())
            .map(|(row, (a, b))| {
                let scale = if row % PARTS < 3 { TURN_PER_M } else { 1.0 };
                a * b * scale * scale
            })
            .sum()
    };
    let (own, both, other) = (
        weigh(control, control),
        weigh(follows, control),
        weigh(follows, follows),
    );
    if own <= 0.0 || other <= 0.0 {
        return 0.0;
    }
    both / own * (both * both / (own * other))
}

/// How deep the wrinkles are on the face of each body, by the body's place
/// in the scene, as `FACE_WRINKLES` holds them. The bytes of x and y are the
/// picture's four parts, each with the character's left side before the right
/// one. The low half of z is the share of the light that the lips keep away
/// from the teeth.
#[derive(Resource)]
pub struct FaceWrinkles {
    rows: Box<[UVec4; FACES]>,
    changed: bool,
}

impl Default for FaceWrinkles {
    fn default() -> Self {
        FaceWrinkles {
            rows: Box::new([UVec4::ZERO; FACES]),
            changed: false,
        }
    }
}

/// A face as the shader reads it.
pub fn packed(of: &Wrinkles) -> UVec4 {
    let four = |at: usize| {
        u32::from_le_bytes(std::array::from_fn(|n| {
            (of.now[at + n].clamp(0.0, 1.0) * 255.0).round() as u8
        }))
    };
    let shaded = (of.shaded.clamp(0.0, 1.0) * 65535.0).round() as u32;
    UVec4::new(four(0), four(4), shaded, 0)
}

/// Puts each face's wrinkles in the row of the body it hangs on, whose
/// number the head's meshes carry (`shadows::OWNER_TAG`). The numbers count
/// the models of one area, so only the faces of the primary area have rows.
pub(super) fn gather(
    rigs: Query<(&FaceRig, &SceneModel)>,
    primary: PrimaryScene,
    mut faces: ResMut<FaceWrinkles>,
) {
    let (Some(scene), Some(cell)) = (primary.get(), primary.cell()) else {
        return;
    };
    for (rig, model) in rigs.iter().filter(|(_, model)| model.cell == cell) {
        let Some(placed) = scene.models.get(model.index) else {
            continue;
        };
        let body = placed.hook.map_or(model.index, |(body, _)| body);
        let row = packed(&rig.wrinkles);
        if faces.rows.get(body).is_some_and(|now| *now != row) {
            faces.rows[body] = row;
            faces.changed = true;
        }
    }
}

/// Writes `FACE_WRINKLES` when a face's wrinkles changed.
pub(super) fn upload(
    mut faces: ResMut<FaceWrinkles>,
    buffers: Option<ResMut<Assets<ShaderBuffer>>>,
) {
    let Some(mut buffers) = buffers else { return };
    if faces.changed
        && let Some(mut buffer) = buffers.get_mut(&FACE_WRINKLES)
    {
        crate::shader_data::set(&mut buffer, &*faces.rows);
        faces.changed = false;
    }
}

/// A buffer for faces without wrinkles.
pub fn smooth_faces() -> ShaderBuffer {
    crate::shader_data::buffer_of(&[UVec4::ZERO; FACES])
}
