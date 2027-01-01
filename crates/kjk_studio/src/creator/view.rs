//! The creator's cameras. They follow the character's own eyes and mouth, so
//! they fit a tall man and a small woman alike.

use std::path::PathBuf;
use std::sync::Arc;

use asset_odyssey::model::ModelIr;
use bevy::math::{Affine3A, Mat4, Vec3};
use kjk_game::scene::to_mat4;

use super::Creator;
use super::file::Person;
use super::hair::StyleKind;
use super::portrait::Sitter;
use super::shape::Bound;
use super::tiles::Tiles;
use crate::character::{CharacterState, orbit_to_camera_pose_fov};
use crate::state::EditorState;

/// The cameras, by the name of their command and their button.
pub(super) const CAMERAS: [(&str, &str); 6] = [
    ("face", "Face"),
    ("eyes", "Eyes"),
    ("mouth", "Mouth"),
    ("profile", "Profile"),
    ("bust", "Bust"),
    ("full", "Full body"),
];

/// Places on the character at rest, in metres in its own space.
#[derive(Debug, Clone, Copy)]
pub(super) struct Marks {
    eyes: Vec3,
    mouth: Vec3,
    /// The node of the head model that turns the head.
    pub(super) bone: usize,
    /// Where that node is at rest.
    rest: Affine3A,
}

/// Keeps the camera on a place of the head while a clip moves the head.
#[derive(Debug, Clone, Copy)]
pub(super) struct Aim {
    /// The place in the space of the head's bone.
    place: Vec3,
    /// Where the place was in the scene when the camera last moved.
    at: Vec3,
    /// The middle of the orbit that this aim set. Another command that sets
    /// the orbit ends the aim.
    orbit: [f32; 2],
    /// Whether the camera has reached the orbit.
    arrived: bool,
}

/// The farthest that the camera may stand from its orbit, in metres.
/// Something else has moved the camera when it is farther away.
const SAME_PLACE_M: f32 = 0.01;

/// The middle of the nodes `names` of a model.
fn middle(ir: &ModelIr, names: &[&str]) -> Option<Vec3> {
    let mut sum = Vec3::ZERO;
    for name in names {
        let node = ir
            .nodes
            .iter()
            .find(|n| n.name.eq_ignore_ascii_case(name))?;
        sum += Vec3::new(node.world[0][3], node.world[1][3], node.world[2][3]);
    }
    Some(sum / names.len() as f32)
}

impl Marks {
    /// Finds the eyes and the mouth of a head on its body.
    pub(super) fn find(body: &ModelIr, head: &ModelIr) -> Option<Self> {
        let hook = middle(body, &["headhook"])?;
        let bone = head
            .nodes
            .iter()
            .position(|n| n.name.eq_ignore_ascii_case("head_g"))?;
        let rest = Mat4::from_translation(hook) * to_mat4(&head.nodes[bone].world);
        Some(Self {
            bone,
            rest: Affine3A::from_mat4(rest),
            eyes: hook + middle(head, &["eyela", "eyera"])?,
            mouth: hook + middle(head, &["f_lmc_g", "f_rmc_g"])?,
        })
    }
}

/// Points the camera at a part of the character.
pub(super) fn look(
    name: &str,
    state: &mut EditorState,
    cs: &mut CharacterState,
) -> Result<String, String> {
    let marks = cs.creator.marks.ok_or("the character is not loaded yet")?;
    let (eyes, mouth) = (marks.eyes, marks.mouth);
    let tall = eyes.z + 0.13;
    // The place to look at, the height of the picture in metres, the turn
    // from the front, the tilt, and the lens in degrees.
    let (at, height, turn, tilt, lens) = match name {
        "face" => (eyes - Vec3::new(0.0, 0.04, 0.035), 0.40, 0.0, 0.0, 16.0),
        "eyes" => (eyes, 0.125, 0.0, 0.0, 14.0),
        "mouth" => (mouth, 0.115, 0.0, 0.0, 14.0),
        "profile" => (eyes - Vec3::new(0.0, 0.08, 0.035), 0.42, -90.0, 0.0, 16.0),
        "bust" => (eyes - Vec3::new(0.0, 0.06, 0.13), 0.72, -18.0, -1.0, 18.0),
        "full" => (
            Vec3::new(0.0, 0.0, tall * 0.5),
            tall * 1.12,
            -18.0,
            -2.0,
            24.0,
        ),
        _ => return Err(super::commands::usage("camera")),
    };
    // At rest the body looks along +Y, and in the scene it is turned so that
    // it looks along `yaw_deg`.
    let (sin, cos) = (cs.yaw_deg - 90.0).to_radians().sin_cos();
    let mut target =
        Vec3::from_array(cs.at) + Vec3::new(at.x * cos - at.y * sin, at.x * sin + at.y * cos, at.z);
    cs.creator.aim = None;
    if name != "full" {
        let place = marks.rest.inverse().transform_point3(at);
        if let Some(head) = cs.creator.head_now {
            target = head.transform_point3(place);
        }
        cs.creator.aim = Some(Aim {
            place,
            at: target,
            orbit: [target.x, target.y],
            arrived: false,
        });
    }
    cs.orbit_target = target.to_array();
    cs.orbit_distance = height * 0.5 / (lens * 0.5f32).to_radians().tan();
    cs.orbit_yaw_deg = cs.yaw_deg + turn;
    cs.orbit_pitch_deg = tilt;
    // This command moves the camera to the new orbit.
    (state.pending_char_commands).push(vec!["camera".into(), "fov".into(), format!("{lens}")]);
    Ok(format!("camera {name}"))
}

/// Moves the orbit along with the head. `camera` is where the camera stands
/// in the scene. Returns whether the camera has to move.
pub(super) fn follow(cs: &mut CharacterState, camera: Vec3) -> bool {
    let (Some(mut aim), Some(head)) = (cs.creator.aim, cs.creator.head_now) else {
        return false;
    };
    let [x, y, _] = cs.orbit_target;
    let there = camera.distance(Vec3::from_array(orbit_pose(cs).position)) < SAME_PLACE_M;
    if [x, y] != aim.orbit || (aim.arrived && !there) {
        cs.creator.aim = None;
        return false;
    }
    aim.arrived |= there;
    let now = head.transform_point3(aim.place);
    let step = now - aim.at;
    let moves = aim.arrived && step.length() > 1e-5;
    if moves {
        // The user may have moved the orbit up or down, so the step is added.
        cs.orbit_target = (Vec3::from_array(cs.orbit_target) + step).to_array();
        aim.orbit = [cs.orbit_target[0], cs.orbit_target[1]];
        aim.at = now;
    }
    cs.creator.aim = Some(aim);
    moves
}

/// The camera of the orbit.
pub(super) fn orbit_pose(cs: &CharacterState) -> console::CameraPose {
    orbit_to_camera_pose_fov(
        cs.orbit_target,
        cs.orbit_distance,
        cs.orbit_yaw_deg,
        cs.orbit_pitch_deg,
        cs.fov_deg,
    )
}

impl Creator {
    /// The portrait of a character on this head, drawn on another thread.
    fn sitter(&self, person: Person) -> Option<Sitter> {
        let rig = self.rig.as_ref()?;
        let look = &person.look;
        let worn = |kind| {
            (self.styles.iter())
                .find(|style| style.id == *look.style(kind))
                .map(|style| PathBuf::clone(&style.path))
        };
        Some(Sitter {
            bank: Arc::clone(&rig.bank),
            regions: Arc::clone(&rig.regions),
            head: Bound::clone(&rig.head.bound),
            styles: StyleKind::ALL.into_iter().filter_map(worn).collect(),
            skin: (self.library).folders(self.gender, &person.skin.base, look),
            eye: self.library.picture(&look.eye),
            brow: self.library.picture(&look.brow),
            lash: self.library.picture(&look.lash),
            resolver: self.resolver.clone()?,
            mixer: self.portraits.take(),
            person,
        })
    }

    fn portrait<'a>(
        &self,
        tiles: &'a mut Tiles,
        name: &str,
        person: impl FnOnce() -> Option<Person>,
    ) -> Option<&'a bevy_egui::egui::TextureHandle> {
        tiles.get(name, || {
            let sitter = person().and_then(|person| self.sitter(person));
            Box::new(move || sitter?.draw())
        })
    }

    /// The picture on the button of a hair style or a beard.
    pub(super) fn style_picture<'a>(
        &self,
        tiles: &'a mut Tiles,
        kind: StyleKind,
        style: &str,
    ) -> Option<&'a bevy_egui::egui::TextureHandle> {
        let name = format!("{} {} {style}", self.gender.label(), kind.part());
        self.portrait(tiles, &name, || {
            let mut person = Person::new(self.gender);
            person.set_style(kind, style);
            Some(person)
        })
    }

    /// The picture on the button of a finished character.
    pub(super) fn preset_picture<'a>(
        &self,
        tiles: &'a mut Tiles,
        id: &str,
    ) -> Option<&'a bevy_egui::egui::TextureHandle> {
        let name = format!("{} character {id}", self.gender.label());
        self.portrait(tiles, &name, || self.preset(id).ok())
    }
}
