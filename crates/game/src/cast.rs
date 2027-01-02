//! The characters `kjk play` draws: every player and creature in the
//! presented snapshots that has a body in the scene, standing where its
//! snapshots put it and animated from what they say it plays (render reads
//! nothing else).
//!
//! - A humanoid (the play body; creatures with the humanoid skeleton,
//!   `viewer::CreatureView`) is animated in a Ghoul2 player: a living
//!   fighter's legs and torso play as the sim's skeleton plays them (the
//!   snapshots carry its `Posed`: start, speed, the server's blends), so its
//!   blades are drawn where they cut (QUIRKS.md Q-0083); anyone else's (and
//!   everyone's with `quirks`) start at the snapshot's time, blended as the
//!   cgame blends them. `asset_ja::angles` turns the legs and spine with its
//!   view, velocity and ground; the pose is retargeted onto the KOTOR body
//!   (`asset_ja::rig::Retargeter`), and a hand that grips a blade reaches
//!   for the sim's (`Reaching`, `asset_ja::rig::Reach`). A death animation
//!   is not looped: it plays to its end and holds. A script's animation
//!   draws the body's own KOTOR clip over that pose (`acting`).
//! - Any other creature (droids, beasts) plays its own KOTOR clips, picked
//!   from its state: standing, walking or running (by its legs' animation
//!   and speed), and once dead its dying clip to the end, then its dead
//!   one, looped (reone's `die` and `dead`). Standing in a fight, one that
//!   is not a creature model (HK-47) holds its wield's ready stance
//!   (`g<wield>r1`); each attack plays its clip over the pose
//!   (`acting::Attack`). A clip that takes over fades in from where the
//!   last one stopped over its transition time.
//! - Each is placed between the snapshots around the moment and turned to
//!   its legs' yaw.
//! - Each holds its weapons and lights its blades as `weapons` says; a
//!   humanoid with a blade out grips it JA's way (`BodyRig::gripped`).
//! - A character wearing a disguise, or a creature whose body armour
//!   changed (`made::guise`), is drawn in the disguise's body
//!   (`made` reads and spawns it, `disguise` swaps it in): its figure
//!   carries on there, its weapons hang from the new hands, and its own
//!   body waits hidden until it takes the disguise off.
//! - A humanoid with a gun out holds it up and aims it (`gun_aim`,
//!   `asset_ja::rig::Aim`) while its torso plays the gun's ready or shot
//!   animation: the barrel down its shots' way to where the bolt drawn from
//!   the muzzle meets it (`fight_effects::CONVERGE`), upright, the other hand
//!   under it, kicked by each shot. With its gun not readied (out of a
//!   fight, `weapons::armed`) the torso plays the legs'
//!   part instead of JA's ready pose, blending out quickly as it is drawn,
//!   slowly as it goes away (QUIRKS.md Q-0085).
//!
//! Limits, for the frame's cost. Every character follows its snapshots and
//! steers every step, which is cheap. A pose (Ghoul2 and the retarget, or
//! the clip) is the costly part. It is worked out every frame for the
//! `POSED` characters nearest the camera within `POSE_RANGE`, and the
//! camera's own player is always among them. It is also worked out every
//! frame for the `POSED_IN_VIEW` nearest of the rest within `FAR_RANGE`
//! that the camera sees. A small one among those is posed at most once
//! every `SMALL_GAP`, by the clock on the wall. The others within `FAR_RANGE` are posed in turn,
//! one frame in `FAR_EVERY`. Beyond `FAR_RANGE`, characters keep their last
//! pose while they move. The torso's `Motion` bolt, which needs a
//! pose of its own, is read only for posed characters whose legs and torso play
//! different animations (the only time the look uses it). Each distinct
//! body model is lined up with JA's skeleton once and kept for the run.

use std::collections::BTreeMap;
use std::sync::Arc;

use asset_ja::angles;
use asset_ja::events::{Events, Keyed, Passage};
use asset_ja::g2::{Bones, Local, Part, PartSet, Player as G2};
use asset_ja::rig::{Aim, Eased, Grip, Posed, Reach, Retargeter, Side, Stowed, audit_off};
use asset_odyssey::anim::AnimationIr;
use asset_odyssey::hooks;
use asset_odyssey::model::ModelIr;
use bevy::camera::primitives::{Frustum, Sphere};
use bevy::prelude::*;
use bevy::tasks::ComputeTaskPool;
use collision::UNIT;
use fmt_ja::animation_cfg::Sequence;
use fmt_ja::ghoul2::Gla;
use script_ncs::vm::ObjectId;
use sim::combat::idle::Acting;
use sim::combat::saber::{Blocked, SaberRules, SaberState, Style};
use sim::combat::sheet::Sheet;
use sim::combat::{Delivery, Fighter, Location, Weapon};
use sim::module::ObjectKind;
use sim::motion::{self, Anim, MotionState};
use sim::remote::Remote;
use sim::script::dialogue::Conversation;
use sim::skeleton::{Blade, Hand};
use sim::{EntityState, Instances, Kind, Rebase, Seat, SimId, Snapshot};

use crate::acting;
use crate::aim_pose::{self, Lift};
use crate::doorways::Twins;
use crate::draw_anim::DrawPose;
use crate::foot_plant;
use crate::ground_lean::{self, Floor, Lean};
use crate::head_look;
#[cfg(feature = "probes")]
pub use crate::head_look::straighten_probes;
use crate::head_look::{
    Gaze, Glance, Head, HeadBone, Hold, Hung, SEATED, crouches, head_bone, ja_head_heading, looks,
};
use crate::holdings::Holdings;
use crate::odyssey_anim::Fall;
use crate::ragdolls::{self, Doll, Dying, Lengths, Ragdolls};
use crate::scene::{Animator, SceneModel};
use crate::stance;
use crate::transforms::{Staged, Transforms};
use crate::viewer::{CreatureClips, CreatureView, LoadedScene};
use crate::weapons::{self, Armed, Hands, Hide, Owner, Props, Sabers, Stow, Wielded};

/// How many characters are posed every frame, nearest the camera first.
pub const POSED: usize = 16;
/// How far from the camera (metres) a character that can show in the view
/// is posed every frame (`Cast::nearest`).
pub const POSE_RANGE: f32 = 30.0;
/// A character this near the camera (metres) comes into view with the
/// smallest turn of the camera, so it is posed every frame wherever it
/// stands.
const NEAR_POSED: f32 = 8.0;
/// How far from a character's middle (metres) its shadow or its saber's
/// light can fall. A shadow is traced `shadows::SHADOW_REACH` past the
/// sphere around the body's capsules, which reaches about 1.5 m from the
/// middle. A lit blade's light reaches 4.5 m from a point on the blade, so
/// it falls nearer. A character within `POSE_RANGE` whose sphere this wide
/// meets the camera's view is posed every frame though it stands out of
/// view, so that what it casts into the view moves smoothly.
const CASTS_RADIUS: f32 = 1.5 + crate::shadows::SHADOW_REACH;
/// A far fight posed in turns stutters.
pub const POSED_IN_VIEW: usize = 64;
const SMALL_SHARE: f32 = 0.04;
/// Measured by the clock on the wall, not by the world's time. A world in
/// slow motion, or one held still, still draws at the full frame rate.
const SMALL_GAP: std::time::Duration = std::time::Duration::from_millis(12);
const STANDING_M: f32 = 1.8;
const IN_VIEW_RADIUS: f32 = 4.0;
/// The rest within `FAR_RANGE` (metres) take turns, each posed every
/// `FAR_EVERY`th frame: a held pose would stop a far fight mid-swing.
pub const FAR_RANGE: f32 = 150.0;
pub const FAR_EVERY: usize = 4;
/// Below this speed (units per second) a creature stands. It walks or runs
/// as the sim's legs animation says (as JA picks walk or run by the walk
/// button the scripts' moves press); with legs doing neither, below
/// `RUN_SPEED` (tuning, between JA's walk and run speeds) it walks.
pub const STILL_SPEED: f32 = 10.0;
const RUN_SPEED: f32 = 180.0;
/// How quickly a gun comes up to its aim (ms, the time constant): about
/// the blend JA's torso takes into its ready pose.
const AIM_EASE_MS: f32 = 60.0;
/// How long the torso blends as a gun comes out, the moment a fight starts
/// (a first shot is fired as it does), and as it goes away (ms); the aim
/// eases out over the latter.
const DRAW_BLEND_MS: f32 = 50.0;
const HOLSTER_BLEND_MS: f32 = 250.0;
/// A one-shot exchange clip fades out over this share of its transition
/// time, as KOTOR's `Gob::Animate` fades out a clip that has played once.
const FADE_OUT_SHARE: f32 = 0.5;

/// How long the body looked through its own eyes with a blade in hand
/// blends from one gait to another (ms): from standing to walking or
/// running, from a walk to a run, and from one way of walking to another
/// (`gait`). The blend starts from the pose shown, so a change that comes
/// before the last one ended does not jump either. A move such as a swing
/// or a block keeps the sim's own blend, so it answers at once.
///
/// The sim blends these changes over JA's 100 ms (`asset_ja::blend_ms`),
/// from the old sequence's frame. Seen from the head, with the blade just
/// before the eye, that short blend shows as a jerk.
const FP_GAIT_BLEND_MS: f32 = 280.0;
/// The most that JA's slope stance counts as holding the hips lower than
/// the stand it stands in for (JA's model space, metres,
/// `Figure::slope_crouch`). JA's steepest slope stance has one foot 20
/// units, 0.51 m, higher than the other.
const SLOPE_CROUCH_M: f32 = 0.6;

/// Whether `anim` is a lightsaber swing's return to its stance: one of JA's
/// `BOTH_R<style>_<from>_S<style>` sequences.
fn saber_return(anim: Anim) -> bool {
    let name = anim.name().as_bytes();
    name.starts_with(b"BOTH_R")
        && name.get(6).is_some_and(u8::is_ascii_digit)
        && name.get(7) == Some(&b'_')
}

/// A swing's return counts as one, and a run, a roll and a swing do not.
#[cfg(feature = "probes")]
pub(crate) fn returns_are_told() -> Result<String, String> {
    let returns = [
        Anim::BOTH_R1_B__S1,
        Anim::BOTH_R2__L_S1,
        Anim::BOTH_R6_B__S6,
    ];
    let others = [
        Anim::BOTH_RUN2,
        Anim::BOTH_RUNBACK2,
        Anim::BOTH_ROLL_F,
        Anim::BOTH_A2_T__B_,
        Anim::BOTH_S2_S1_T_,
        Anim::BOTH_SABERDUAL_STANCE,
    ];
    let told = returns.iter().all(|&anim| saber_return(anim));
    let kept = others.iter().all(|&anim| !saber_return(anim));
    sim::probe::check(
        told && kept,
        format!("returns told {told}, other sequences left out {kept}"),
    )
}

/// A blade looked through its holder's own eyes blends from one gait's
/// place to the next (`asset_ja::rig::GaitHand`). The place is in the
/// view's frame (metres ahead, left and up).
///
/// - With no change of gait, the blade shows where the pose has it.
/// - On the frame that first knows of a change, the blade still shows where
///   it showed the frame before, however far the pose jumped.
/// - Half way through the blend it shows half way, and after
///   `FP_GAIT_BLEND_MS` it shows where the pose has it again.
/// - A second change during the blend starts again from the place shown,
///   so the blade never jumps.
/// - A swing that starts during a blend ends the blend within
///   `asset_ja::rig::GAIT_LEAVE_MS`.
#[cfg(feature = "probes")]
pub(crate) fn blade_blends_between_gaits() -> Result<String, String> {
    use asset_ja::rig::{GAIT_LEAVE_MS, GaitHand, GaitView};
    let view = |ms: f64, changed: Option<f64>, steady: bool| GaitView {
        eyes: Vec3::ZERO,
        axes: [Vec3::X, Vec3::Y, Vec3::Z],
        ms,
        changed,
        blend_ms: FP_GAIT_BLEND_MS,
        steady,
    };
    let stand = (Vec3::new(0.4, -0.1, -0.2), Vec3::Z);
    let run = (
        Vec3::new(0.3, -0.3, -0.4),
        Vec3::new(1.0, 0.0, 1.0).normalize(),
    );
    let back = (
        Vec3::new(0.2, 0.1, -0.3),
        Vec3::new(0.0, 1.0, 1.0).normalize(),
    );
    let near = |a: (Vec3, Vec3), b: (Vec3, Vec3)| a.0.distance(b.0) + a.1.distance(b.1);
    let half = f64::from(FP_GAIT_BLEND_MS) / 2.0;
    let mut hand = GaitHand::default();
    let still = near(hand.shown(stand, &view(0.0, None, true)), stand)
        + near(hand.shown(stand, &view(8.0, None, true)), stand);
    // The body starts to run at 16 ms.
    let first = near(hand.shown(run, &view(16.0, Some(16.0), true)), stand);
    let middle = hand.shown(run, &view(16.0 + half, Some(16.0), true));
    let halfway = middle.0.distance(stand.0.lerp(run.0, 0.5));
    // It turns to run back half way through.
    let turned_at = 24.0 + half;
    let turned = near(
        hand.shown(back, &view(turned_at, Some(turned_at), true)),
        middle,
    );
    let after = f64::from(FP_GAIT_BLEND_MS) + 8.0;
    let done = near(
        hand.shown(back, &view(turned_at + after, Some(turned_at), true)),
        back,
    );
    // It stops, and swings 40 ms into the blend.
    let stopped = turned_at + after + 8.0;
    hand.shown(stand, &view(stopped, Some(stopped), true));
    hand.shown(stand, &view(stopped + 40.0, Some(stopped), true));
    hand.shown(run, &view(stopped + 48.0, Some(stopped), false));
    let left = f64::from(GAIT_LEAVE_MS) + 56.0;
    let swung = near(
        hand.shown(run, &view(stopped + left, Some(stopped), false)),
        run,
    );
    sim::probe::check(
        still < 1e-6
            && first < 1e-6
            && halfway < 1e-4
            && turned < 0.02
            && done < 1e-6
            && swung < 1e-6,
        format!(
            "off the pose by {still} with no change; moved {first} on the frame of the change; \
             {halfway:.5} m from half way at half the blend; moved {turned:.4} on a second change; \
             off the pose by {done} after the blend and by {swung} once a swing has ended it"
        ),
    )
}

/// Whether `anim` is a gait (`FP_GAIT_BLEND_MS`): a stand, a lit blade's
/// stance or its idle, or a walk or a run any way.
fn gait(anim: Anim) -> bool {
    let name = anim.name();
    name.starts_with("BOTH_STAND")
        || name.starts_with("BOTH_WALK")
        || name.starts_with("BOTH_RUN")
        || (name.starts_with("BOTH_SABER") && name.ends_with("_STANCE"))
}
/// The bones the look turns (`asset_ja::angles::player_angles`): the spine
/// and the neck. A raised gun's correction of one of them is made after the
/// look (`Figure::aim_pose`).
const LOOK_BONES: [&str; 5] = [
    "lower_lumbar",
    "upper_lumbar",
    "thoracic",
    "cervical",
    "cranium",
];
/// How long after a shot the gun is held fully aimed whatever else plays
/// (ms): a shot always leaves along the barrel.
const SHOT_AIM_MS: f64 = 150.0;
/// Seconds a gripping hand takes to reach for the sim's blade as a cut
/// begins and to let go as it ends (`Figure::reach_share`): short, as JA's
/// swings are (an attack lasts about 0.3 s), the arm solved smoothly all
/// the while (`rig::bend`).
const REACH_EASE_S: f32 = 0.08;
/// Seconds a gripping hand takes, under the duel rules, to turn the drawn
/// blade fully the sim's way as a block, a bolt deflection or a saber lock
/// begins (`Figure::turn_share`): two or three frames, as these have no
/// lead-in to turn over.
const CONTACT_EASE_S: f32 = 0.03;
/// How far a gripping hand's wrist moves at most to put the drawn blade
/// where the sim's is while its holder is in a saber lock, under either
/// set of saber rules (metres). A lock plays JA's lock animations, which
/// JA made for JA's bodies. On KOTOR's bodies the hilts land up to half a metre from
/// where the sim's skeleton holds them (a double-bladed hilt the most), so
/// the blades that meet in the sim pass by each other as drawn.
const LOCK_REACH: f32 = 0.6;
/// Seconds a gripping hand takes to settle into a held stance's reach:
/// longer, the stance's pose coming in after a return (at `REACH_EASE_S`
/// the hand snapped up to `asset_ja::rig::REACH` across the chest).
const STANCE_EASE_S: f32 = 0.3;
/// How much a gripping hand reaches for the sim's blade in a held stance.
const STANCE_REACH: f32 = 1.0;
/// How long after its last shot the gun of a character no player moves stays
/// in the ready hold out of a fight (ms), and for how long after a shot any
/// gun keeps out of the run pose (`fp_hands::Doing`). The gun stays ready
/// for 4 seconds after a shot. A player's own gun waits for the time that
/// the "Automatic low ready" option says instead (`lowers_by_itself`).
const READY_AFTER_SHOT_MS: f64 = 4000.0;
const RUN_AFTER_SHOT_MS: f64 = 700.0;
/// How long after the last blow it dealt or took the gun of a character no
/// player moves stays in the ready hold (ms). The gun stays ready for 4
/// seconds after a blow. The sim's own fight lasts 8 s after the last blow
/// (`Fighter::combat_until`), which would keep the gun ready long after a
/// fight is over.
const READY_AFTER_BLOW_MS: u64 = 4000;
/// Where each gun of a pair is held as the player aims it in first person.
/// The guns are raised to just under the eyes with the arms held out, one
/// gun on each side of the crosshair, as Jango Fett holds his two pistols.
/// The numbers are metres: how far ahead along the view the rear end of the
/// gun stands, how far to the side its muzzle stands (right for the right
/// hand's gun, left for the left hand's), and how far down along the view's
/// up.
const PAIR_SIGHTS: [f32; 3] = [0.34, 0.13, 0.07];
/// How far ahead of the eye (metres, along the view) the rear end of a
/// one-handed gun stands as the player aims it in first person
/// (`GunShape::butt`). The arm is held out nearly straight, and so are both
/// arms of a pistol held in both hands.
const PISTOL_SIGHTS_REAR: f32 = 0.36;
/// The nearest the muzzle of a gun held in both hands comes ahead of the
/// eye (metres) as the player aims it in first person. Otherwise the muzzle
/// of such a gun stands as far ahead of the eye as it stands from the gun's
/// seat in the shoulder, so the eye stands over the seat (`sights_held`).
const SIGHTS_NEAREST: f32 = 0.3;
/// Looking through the eyes, a blade held in a stance, a block or a parry
/// is brought into view (`into_view`, `fp_tune::Tune::window`). It comes
/// into view over `BLADE_EASE_MS` (the time constant) as a swing ends, and
/// goes back to the sim's place over the same time as the next swing
/// starts. The arm reaches as far as `BLADE_REACH` (metres) for it.
const BLADE_EASE_MS: f32 = 70.0;
const BLADE_REACH: f32 = 0.8;
/// How far back down a blade the hand holding it stands from where the
/// blade leaves the hilt (metres), for a weapon whose blades are not
/// known. The hand is what `into_view` brings into view. A known weapon's
/// own grip is used instead.
const GRIP_BELOW: f32 = 0.1;
/// The view looked through before one is drawn (`Cast::eye_view`): the
/// tangent of half of `play_view::FOV_DEGREES`, 10% wider for a blade in
/// hand, and the width of a 16:10 screen.
const EYE_VIEW: [f32; 2] = [0.719, 1.150];
/// How long a readied grenade takes to come up before the eyes (ms, the
/// time constant). A grenade thrown or put away leaves them at once, so the
/// throw's own animation moves the arm.
const GRENADE_EASE_MS: f32 = 80.0;
/// How far a readied grenade moves from its place when the hand is drawn
/// back to throw it (metres). The numbers are added to the first-person
/// tuning's place (`fp_tune::Tune::grenade`) in its order: ahead along the
/// view, to the right, and down. So the grenade goes 0.08 m back, 0.02 m out
/// and 0.24 m up, to the upper right of the view. It goes there in
/// `GRENADE_DRAW_MS`, once the grenade is primed.
const GRENADE_WIND_UP: [f32; 3] = [-0.08, 0.02, -0.24];
/// When the blade turns a bolt while it is brought into view, it is turned
/// across toward where it met the bolt on the frame the sparks fly. It then
/// eases back over `FLICK_MS` (the time constant).
const FLICK_MS: f32 = 160.0;

/// JA's humanoid skeleton and its sequences: what every figure plays.
pub struct Rig {
    pub gla: &'static Gla,
    /// By upper-case name.
    pub sequences: BTreeMap<String, Sequence>,
    /// Where the JA body's soles stand in its base pose (metres).
    pub ja_sole: f32,
    /// Reproduce the jolting playback and look quirks.
    pub quirks: bool,
    /// The JA body's hand bolts (`*r_hand`, `*l_hand`): where a weapon is
    /// held.
    pub hands: [Option<asset_ja::Bolt>; 2],
    /// The JA sabers the hands hold blades as.
    pub sabers: Sabers,
    /// The keyframed sounds of JA's animations (`animevents.cfg`).
    pub events: Arc<Events>,
}

/// A skeleton's rest pose: each node's parent, translation and rotation on
/// it.
pub type Rest = [(Option<usize>, Vec3, Quat)];

/// `ir`'s rest pose.
pub fn rest_of(ir: &ModelIr) -> Vec<(Option<usize>, Vec3, Quat)> {
    loose_wear::skin::rest_of(ir)
}

/// Precomputed finger pose entry: `(node_index, rotation, is_thumb)`.
type FingerPose = (usize, Quat, bool);
/// Precomputed finger rotations keyed by `(wield, is_right)` ready stance.
type StanceFingers = BTreeMap<(u16, bool), Vec<FingerPose>>;

/// What a hung head's face is bound with besides the body's clips. A
/// creature's or a disguise's comes from its view (`viewer::CreatureView`),
/// and a player's from its rig.
#[derive(Default)]
struct HeadHolds {
    /// How the body's clips may move the head's rigid nodes.
    rigid: crate::viewer::HeadRigid,
    /// The body's dead clip, which shuts the lids.
    dead: Option<Arc<AnimationIr>>,
}

/// A KOTOR body lined up with JA's skeleton, and its nodes' rest pose.
pub struct BodyRig {
    pub(crate) retargeter: Retargeter<'static>,
    ir: &'static ModelIr,
    hold: Vec<(String, [f32; 4])>,
    /// Each node's parent, rest translation and rotation.
    pub rest: Vec<(Option<usize>, Vec3, Quat)>,
    pub animation_scale: f32,
    /// Its own clips out of a fight (`gait`), a player's body's.
    pub gait: crate::gait::GaitClips,
    /// A seat's body's scripted clips (`acting::clips`), by constant: what
    /// the engine plays on a player (a mine's disarm).
    pub acted: Vec<(u16, Arc<AnimationIr>)>,
    /// The nodes left as the last clip put them (`held_nodes`).
    pub held: Vec<bool>,
    /// The solver of its robe skirts and capes, where the solver moves them
    /// (`loose_parts::worn`).
    pub(crate) loose: Option<Arc<crate::loose_parts::Model>>,
    /// Its head's vertical look arc (`appearance.2da`'s `head_arc_v`).
    pub head_arc_v: Option<f32>,
    /// A player's head: how the body's clips may move its rigid nodes
    /// (`viewer::HeadRigid`). A creature's rig is shared by every head on
    /// its body and keeps the default, because the creature's view gives
    /// them.
    head_rigid: crate::viewer::HeadRigid,
    /// The node the breathing stance leans (`stance::LEANS`), found once.
    leans_node: Option<usize>,
    /// Whether each node is one the breathing turns (`stance::NODES`).
    breath_nodes: Vec<bool>,
    /// Right-hand weapon grip node (`weapons::WEAPON_NODES[0]`), found once.
    weapon_hook: Option<usize>,
    /// Precomputed finger rotations per `(wield, is_right)` ready stance
    /// (`(node_index, rotation, is_thumb)`), avoiding per-frame allocations
    /// and string lowercasing in `hold_guns` and grenade finger curling.
    fingers: StanceFingers,
    /// How long its right arm is, from the shoulder to the wrist, as a
    /// share of the arm that the third-person gun stances were measured on
    /// (`arm_reach`).
    pub(crate) reach: f32,
}

/// The length of the arm the third-person gun stances were measured on
/// (`fp_hands::Outside`), from the shoulder (`rbicep_g`) to the elbow
/// (`rforearm_g`) and on to the wrist (`rhand_g`), in metres: the
/// player's male body's, K1's `pmbam` on `S_Male02`.
const STANCE_ARM_M: f32 = 0.548;

/// How long `ir`'s right arm is as a share of the arm that the gun stances
/// were measured on (`STANCE_ARM_M`), kept within 0.75 to 1.25; 1 for a
/// body without the arm's nodes.
///
/// KOTOR 1's female bodies have arms 0.47 to 0.50 m long (`pfbas` to
/// `pfbal`), 86% to 91% of the male body's. With the guns held where the
/// male body holds them, a woman's arms could not reach a pair of pistols
/// held ready. Her arms would stand straight, her shoulders would shrug in
/// toward the guns (`asset_ja::rig::hold_collars`), and the two guns would
/// come together before her chest, one over the other.
pub(crate) fn arm_reach(ir: &ModelIr) -> f32 {
    let at = |name: &str| {
        let node = ir.node_index(name)?;
        Some(
            Mat4::from_cols_array_2d(&ir.nodes[node].world)
                .transpose()
                .w_axis
                .truncate(),
        )
    };
    let length = (|| {
        let (shoulder, elbow, wrist) = (at("rbicep_g")?, at("rforearm_g")?, at("rhand_g")?);
        Some(shoulder.distance(elbow) + elbow.distance(wrist))
    })();
    length
        .filter(|length| *length > 0.1)
        .map_or(1.0, |length| (length / STANCE_ARM_M).clamp(0.75, 1.25))
}

impl BodyRig {
    /// The same, moving out of a fight with `gait`'s clips.
    pub fn walking(self, gait: crate::gait::GaitClips) -> BodyRig {
        BodyRig { gait, ..self }
    }

    /// `hold`: rotations held on nodes JA does not move (the fingers).
    pub fn new(ir: &ModelIr, rig: &Rig, hold: Vec<(String, [f32; 4])>) -> BodyRig {
        // The retargeter borrows the model for as long as the run lasts.
        BodyRig::with_grips(Box::leak(Box::new(ir.clone())), rig, hold, &[])
    }

    fn with_grips(
        ir: &'static ModelIr,
        rig: &Rig,
        hold: Vec<(String, [f32; 4])>,
        grips: &'static [Grip],
    ) -> BodyRig {
        let retargeter = Retargeter::new(
            ir,
            rig.gla,
            &asset_ja::rig::Options {
                ground: None,
                grips: grips.iter().collect(),
                off_bolt: rig.hands[1].clone(),
                hold: hold.clone(),
                ja_sole: rig.ja_sole,
            },
        );
        let rest = rest_of(ir);
        let leans_node = ir
            .nodes
            .iter()
            .position(|node| node.name.eq_ignore_ascii_case(stance::LEANS));
        let breath_nodes = ir
            .nodes
            .iter()
            .map(|node| {
                stance::NODES
                    .iter()
                    .any(|name| node.name.eq_ignore_ascii_case(name))
            })
            .collect();
        let weapon_hook = ir
            .nodes
            .iter()
            .position(|node| node.name.eq_ignore_ascii_case(weapons::WEAPON_NODES[0]));
        BodyRig {
            retargeter,
            ir,
            hold,
            rest,
            animation_scale: ir.animation_scale,
            gait: crate::gait::GaitClips::default(),
            acted: Vec::new(),
            held: Vec::new(),
            loose: None,
            head_arc_v: None,
            head_rigid: crate::viewer::HeadRigid::default(),
            leans_node,
            breath_nodes,
            weapon_hook,
            fingers: BTreeMap::new(),
            reach: arm_reach(ir),
        }
    }

    pub(crate) fn wearing(self, loose: Option<Arc<crate::loose_parts::Model>>) -> BodyRig {
        BodyRig { loose, ..self }
    }

    /// Its head's vertical look arc (`appearance.2da`'s `head_arc_v`).
    pub fn with_head_arc_v(mut self, head_arc_v: Option<f32>) -> BodyRig {
        self.head_arc_v = head_arc_v;
        self
    }

    /// A player's head, whose rigid nodes the body's clips move by
    /// `head_rigid`.
    pub(crate) fn holding_head(self, head_rigid: crate::viewer::HeadRigid) -> BodyRig {
        BodyRig { head_rigid, ..self }
    }

    /// The body with its scripted clips, its standing one telling which
    /// nodes it holds (`held_nodes`).
    pub fn with_acted(self, acted: Vec<(u16, Arc<AnimationIr>)>) -> BodyRig {
        let pause = acted
            .iter()
            .find(|(animation, _)| *animation == acting::LOOPING_PAUSE);
        let held = held_nodes(self.ir, pause.map(|(_, clip)| &**clip));
        let names = self.node_names();
        let mut fingers: StanceFingers = BTreeMap::new();
        for &(animation, ref clip) in &acted {
            if animation < acting::READY {
                continue;
            }
            let wield = animation - acting::READY;
            if wield > 20 {
                continue;
            }
            for (name, [x, y, z, w]) in finger_hold(clip) {
                let Some(first) = name.bytes().next() else {
                    continue;
                };
                let is_right = match first.to_ascii_lowercase() {
                    b'r' => true,
                    b'l' => false,
                    _ => continue,
                };
                let Some(node) = names.iter().position(|n| n.eq_ignore_ascii_case(&name)) else {
                    continue;
                };
                let is_thumb = name.to_ascii_lowercase().contains("thumb");
                fingers.entry((wield, is_right)).or_default().push((
                    node,
                    Quat::from_xyzw(x, y, z, w),
                    is_thumb,
                ));
            }
        }
        BodyRig {
            acted,
            held,
            fingers,
            ..self
        }
    }

    /// The same body holding a blade JA's way in its right hand, and with
    /// `dual` a second in its left (`asset_ja::rig::Grip`): each hand turned
    /// so a KOTOR hilt at its weapon node points along `blade` (a JA hilt's
    /// blade direction) as JA's hand bolt points it, its fingers round the
    /// hilt (`gripping_hold`; `double`: a staff). `None` if the body or the
    /// JA body lacks a hand.
    pub fn gripped(
        &self,
        rig: &Rig,
        blade: [f32; 3],
        (double, dual): (bool, bool),
    ) -> Option<BodyRig> {
        let hands = if dual { 2 } else { 1 };
        let grips = (0..hands)
            .map(|hand| {
                let bolt = rig.hands[hand].as_ref()?;
                let grip = Grip::new(self.ir, rig.gla, bolt, blade, weapons::WEAPON_NODES[hand]);
                grip.ok()
                    .map(|grip| if double { grip.staff() } else { grip })
            })
            .collect::<Option<Vec<Grip>>>()?;
        // The retargeter borrows its grips for as long as the run lasts.
        let grips: &'static [Grip] = Box::leak(grips.into_boxed_slice());
        let hold = self.gripping_hold(double, dual);
        let gripped = BodyRig {
            held: self.held.clone(),
            loose: self.loose.clone(),
            fingers: self.fingers.clone(),
            ..BodyRig::with_grips(self.ir, rig, hold, grips)
        };
        Some(gripped.walking(self.gait.clone()))
    }

    /// The fingers holding hilts, from the first frames of KOTOR's ready
    /// stances (`acted`): the right hand's as its wield's holds them
    /// (`g2r1` a blade, `g3r1` a staff, `g4r1` one in each hand), the
    /// left's round a hilt (`g3r1`'s on a staff, else `g4r1`'s: the left
    /// holds the right's hilt too in JA's two-handed stances); the rest as
    /// `hold`.
    fn gripping_hold(&self, double: bool, dual: bool) -> Vec<(String, [f32; 4])> {
        let fingers = |wield: u16, side: char| {
            self.acted
                .iter()
                .find(|(animation, _)| *animation == acting::READY + wield)
                .into_iter()
                .flat_map(|(_, clip)| finger_hold(clip))
                .filter(move |(name, _)| name.to_ascii_lowercase().starts_with(side))
        };
        let right = match (double, dual) {
            (true, _) => 3,
            (_, true) => 4,
            _ => 2,
        };
        let left = if double { 3 } else { 4 };
        let mut hold = self.hold.clone();
        for (name, rotation) in fingers(right, 'r').chain(fingers(left, 'l')) {
            match hold.iter_mut().find(|(n, _)| n.eq_ignore_ascii_case(&name)) {
                Some(held) => held.1 = rotation,
                None => hold.push((name, rotation)),
            }
        }
        hold
    }

    /// The right hand's fingers closed as KOTOR closes them round a
    /// one-handed weapon (the first frame of its ready stance, `g2r1`):
    /// each finger node, its rotation under its parent, and whether it is a
    /// thumb node. Precomputed once on `with_acted`.
    pub(crate) fn fist(&self) -> &[(usize, Quat, bool)] {
        self.stance_fingers(2, Side::Right)
    }

    /// Precomputed fingers and thumb of `side` for ready stance `wield`.
    pub(crate) fn stance_fingers(&self, wield: u16, side: Side) -> &[(usize, Quat, bool)] {
        let is_right = matches!(side, Side::Right);
        self.fingers
            .get(&(wield, is_right))
            .map_or(&[], Vec::as_slice)
    }

    pub fn node_names(&self) -> Vec<&str> {
        self.retargeter.node_names()
    }

    /// The body model it was lined up for.
    pub fn model(&self) -> &'static ModelIr {
        self.ir
    }
}

/// The fingers' rotations in a KOTOR clip's first frame: a hand pose for a
/// retargeted body.
pub fn finger_hold(clip: &AnimationIr) -> Vec<(String, [f32; 4])> {
    clip.tracks
        .iter()
        .filter(|t| crate::viewer_rig::is_finger(&t.node))
        .filter_map(|t| {
            let q = asset_odyssey::anim::sample_orientation(&t.orientations, 0.0)?;
            Some((t.node.clone(), q))
        })
        .collect()
}

/// A character at a moment: the later snapshot's state, with the origin
/// and view blended between the two around it.
#[derive(Clone, Copy)]
pub struct Blended {
    pub state: MotionState,
    pub origin: [f32; 3],
    pub view: [f32; 3],
    pub alive: bool,
    /// Dead, not downed (I30 P11): no getting up.
    pub dead: bool,
    pub fighter: Option<Fighter>,
    /// When the snapshot that `state` and `fighter` come from was taken
    /// (sim ms).
    pub taken_ms: f64,
    /// Its saber away from the hand: where it is (units), blended.
    pub thrown_at: Option<[f32; 3]>,
}

fn lerp(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

/// A joined player's own character: drawn from its client's predictions
/// (`history`) at their own time `ms`, moved by the correction (units),
/// ahead of everyone else, who are drawn from the host's snapshots.
#[derive(Clone, Copy)]
pub struct Own<'a> {
    pub id: SimId,
    pub history: &'a [Arc<Snapshot>],
    pub ms: f64,
    pub correction: [f32; 3],
}

impl Own<'_> {
    fn corrected(&self, origin: [f32; 3]) -> [f32; 3] {
        std::array::from_fn(|axis| origin[axis] + self.correction[axis])
    }
}

fn own_of<'o, 'a>(own: Option<&'o Own<'a>>, id: SimId) -> Option<&'o Own<'a>> {
    own.filter(|own| own.id == id)
}

/// The character `id` at `ms` in `history`, or, the own character, from
/// its predictions.
pub fn blended_for(
    history: &[Arc<Snapshot>],
    id: SimId,
    ms: f64,
    own: Option<&Own<'_>>,
) -> Option<Blended> {
    match own_of(own, id) {
        Some(own) => {
            let mut at = blended(own.history, id, own.ms)?;
            at.origin = own.corrected(at.origin);
            Some(at)
        }
        None => blended(history, id, ms),
    }
}

fn origin_for(
    history: &[Arc<Snapshot>],
    id: SimId,
    ms: f64,
    own: Option<&Own<'_>>,
) -> Option<[f32; 3]> {
    match own_of(own, id) {
        Some(own) => Some(own.corrected(origin_at(own.history, id, own.ms)?)),
        None => origin_at(history, id, ms),
    }
}

/// The character `id` at `ms` in `history` (oldest first), as drawn: one
/// a destroy took out of the world stands as it went while it departs.
pub fn blended(history: &[Arc<Snapshot>], id: SimId, ms: f64) -> Option<Blended> {
    let (a, b, t) = snapshots_at(history, ms)?;
    let (ea, eb) = (a.drawn(id)?, b.drawn(id)?);
    let (pa, pb) = (ea.player.as_ref()?, eb.player.as_ref()?);
    let thrown = |e: &EntityState| {
        e.fighter
            .as_ref()
            .and_then(|f| f.saber.thrown)
            .map(|t| t.at)
    };
    Some(Blended {
        state: *pb,
        origin: lerp(pa.origin, pb.origin, t),
        view: view_between(pa, pb, t),
        alive: alive(eb),
        dead: eb.fighter.as_ref().is_some_and(|f| f.dead()),
        fighter: eb.fighter,
        taken_ms: b.time_ms as f64,
        thrown_at: thrown(eb).map(|at| thrown(ea).map_or(at, |from| lerp(from, at, t))),
    })
}

fn view_between(from: &MotionState, to: &MotionState, t: f32) -> [f32; 3] {
    std::array::from_fn(|i| from.view[i] + angles::wrap_180(to.view[i] - from.view[i]) * t)
}

fn alive(entity: &EntityState) -> bool {
    entity.fighter.as_ref().is_none_or(|f| f.alive())
}

struct Steered<'a> {
    view: [f32; 3],
    state: &'a MotionState,
    alive: bool,
}

fn steered<'a>(
    history: &'a [Arc<Snapshot>],
    id: SimId,
    ms: f64,
    own: Option<&Own<'a>>,
) -> Option<Steered<'a>> {
    let (history, ms) = own_of(own, id).map_or((history, ms), |own| (own.history, own.ms));
    let (a, b, t) = snapshots_at(history, ms)?;
    let (ea, eb) = (a.drawn(id)?, b.drawn(id)?);
    let (pa, pb) = (ea.player.as_ref()?, eb.player.as_ref()?);
    Some(Steered {
        view: view_between(pa, pb, t),
        state: pb,
        alive: alive(eb),
    })
}

fn origin_at(history: &[Arc<Snapshot>], id: SimId, ms: f64) -> Option<[f32; 3]> {
    let (a, b, t) = snapshots_at(history, ms)?;
    let (pa, pb) = (a.drawn(id)?.player.as_ref()?, b.drawn(id)?.player.as_ref()?);
    Some(lerp(pa.origin, pb.origin, t))
}

pub(crate) fn snapshots_at(
    history: &[Arc<Snapshot>],
    ms: f64,
) -> Option<(&Snapshot, &Snapshot, f32)> {
    // The history is in time order, so the first snapshot at or after `ms`
    // is found by halving.
    let after = Some(history.partition_point(|s| (s.time_ms as f64) < ms))
        .filter(|&index| index < history.len());
    let (a, b) = match after {
        Some(0) => (history.first()?, history.first()?),
        Some(i) => (&history[i - 1], &history[i]),
        None => (history.last()?, history.last()?),
    };
    let span = (b.time_ms - a.time_ms) as f64;
    let t = if span > 0.0 {
        ((ms - a.time_ms as f64) / span) as f32
    } else {
        1.0
    };
    Some((a, b, t))
}

/// Seat `seat`'s remote droid at `ms` in `history`: its place, yaw and
/// pitch blended between the snapshots either side. None while it waits
/// out a hold (`Remote::hidden`) or has none.
pub fn remote_in(history: &[Arc<Snapshot>], seat: Seat, ms: f64) -> Option<Remote> {
    let (a, b, t) = snapshots_at(history, ms)?;
    let t = t.clamp(0.0, 1.0);
    let rb = b.remote(seat).filter(|remote| !remote.hidden)?;
    let ra = a.remote(seat).filter(|remote| !remote.hidden).unwrap_or(rb);
    let turned = |from: f32, to: f32| from + angles::wrap_180(to - from) * t;
    Some(Remote {
        at: lerp(ra.at, rb.at, t),
        yaw: turned(ra.yaw, rb.yaw),
        pitch: turned(ra.pitch, rb.pitch),
        ..*rb
    })
}

/// A remote droid as the camera follows it: a body standing at its place
/// (units), looking along its view, its eyes at its middle.
pub fn remote_body(remote: &Remote) -> Blended {
    let origin = remote.at.map(|metres| metres / UNIT);
    let mut state = MotionState::standing(origin, remote.yaw);
    state.eye_height = 0.0;
    Blended {
        state,
        origin,
        view: [remote.pitch, remote.yaw, 0.0],
        alive: true,
        dead: false,
        fighter: None,
        taken_ms: 0.0,
        thrown_at: None,
    }
}

/// An entity of a snapshot by id (entities are ordered by id).
/// A human's eyes over its soles (metres), where a body has no node to
/// say (JA's own body's talk position, a free camera over an entry point,
/// an effect's head) [verify: K1's humans' `headconjure` stands about
/// 1.7 m up].
pub const HEAD_M: f32 = 1.7;

/// Where a character whose box stands at `origin` (game units) has its
/// soles: the box's bottom (metres), where its model's root stands.
pub fn soles(origin: [f32; 3]) -> Vec3 {
    Vec3::new(
        origin[0] * UNIT,
        origin[1] * UNIT,
        (origin[2] + motion::SOLE_Z) * UNIT,
    )
}

/// The `camerahook` node of the model hung on body model `body` (its
/// head), if one has it: `models` the scene's root and node entities by
/// index.
fn hung_camera(
    body: usize,
    scene: &LoadedScene,
    models: &[Option<(Entity, Vec<Entity>)>],
) -> Option<(Entity, Vec3)> {
    let body_ir = &scene.models.get(body)?.ir;
    scene.models.iter().enumerate().find_map(|(at, placed)| {
        let (_, hook_node) = placed.hook.filter(|(on, _)| *on == body)?;
        let node = placed.ir.node_index(hooks::CAMERA_HOOK)?;
        let entity = models.get(at)?.as_ref()?.1.get(node).copied()?;
        let hook_world = crate::scene::to_mat4(&body_ir.nodes.get(hook_node)?.world);
        let attach = placed
            .attach
            .as_ref()
            .map_or(Mat4::IDENTITY, crate::scene::to_mat4);
        let cam_world = crate::scene::to_mat4(&placed.ir.nodes[node].world);
        let rest = (hook_world * attach * cam_world).transform_point3(Vec3::ZERO);
        Some((entity, rest))
    })
}

/// How far over the top of its own model KOTOR's dialog camera aims at a
/// body that has no `camerahook` (metres) [verify].
const TALK_RISE_M: f32 = 0.1;

/// Where the dialog camera aims at body model `body` when it has no
/// `camerahook`, over its root (metres): the top of the body model's own
/// meshes at rest, raised by `TALK_RISE_M`, as KOTOR raises the body's
/// position by 0.1 m and the model's own height [verify]. A head hung on
/// the body is a model of its own and does not count, so a body of type B
/// is aimed just over its neck, near its eyes, and not over its hair or
/// ears. None without meshes.
fn talk_height(body: usize, scene: &LoadedScene) -> Option<f32> {
    mesh_top(scene.models.get(body)?, Mat4::IDENTITY).map(|top| top + TALK_RISE_M)
}

/// The top of body model `body`'s meshes and its head's (hung at the body's
/// head hook), at rest, over its root (metres); none without meshes. What
/// the body holds, hung at its hands, does not count.
fn model_height(body: usize, scene: &LoadedScene) -> Option<f32> {
    let body_model = scene.models.get(body)?;
    let head_hook = body_model.ir.node_index(hooks::HEAD_HOOK);
    let hung = scene
        .models
        .iter()
        .filter(|placed| {
            placed
                .hook
                .is_some_and(|(on, node)| on == body && Some(node) == head_hook)
        })
        .map(|placed| {
            let attach = placed
                .attach
                .as_ref()
                .map_or(Mat4::IDENTITY, crate::scene::to_mat4);
            mesh_top(placed, attach)
        });
    std::iter::once(mesh_top(body_model, Mat4::IDENTITY))
        .chain(hung)
        .flatten()
        .reduce(f32::max)
}

/// How far `placed`'s meshes at rest go behind and ahead of its root
/// (metres). KOTOR's models face along +Y.
fn model_reach(placed: &crate::viewer::Placed) -> [f32; 2] {
    let along = (placed.ir.meshes.iter()).flat_map(|mesh| {
        let world = crate::scene::to_mat4(&placed.ir.nodes[mesh.node].world);
        (mesh.positions.iter()).map(move |at| world.transform_point3(Vec3::from_array(*at)).y)
    });
    along.fold([0.0; 2], |[behind, ahead], y| {
        [f32::max(behind, -y), f32::max(ahead, y)]
    })
}

/// The highest point of `placed`'s meshes at rest, moved by `hung`.
fn mesh_top(placed: &crate::viewer::Placed, hung: Mat4) -> Option<f32> {
    placed
        .ir
        .meshes
        .iter()
        .flat_map(|mesh| {
            let world = hung * crate::scene::to_mat4(&placed.ir.nodes[mesh.node].world);
            mesh.positions
                .iter()
                .map(move |p| world.transform_point3(Vec3::from_array(*p)).z)
        })
        .reduce(f32::max)
}

/// The first character or object of `snapshot` tagged `tag` (without case).
pub fn tagged(snapshot: &Snapshot, objects: &Instances, tag: &str) -> Option<SimId> {
    snapshot
        .entities
        .iter()
        .find(|entity| is_tagged(entity, objects, tag))
        .map(|entity| entity.id)
}

/// Whether `entity` is an object of `objects` tagged `tag`, its case aside
/// (the games lowercase a tag as its object loads; a route or a console
/// names it as written).
pub fn is_tagged(entity: &EntityState, objects: &Instances, tag: &str) -> bool {
    objects
        .of_entity(entity)
        .is_some_and(|data| data.tag.eq_ignore_ascii_case(tag))
}

/// Whether a character is a droid: its sheet's race (the template's
/// `Race`, `racialtypes.2da`'s droid), which decides its body's metal
/// (`ragdolls`) and that hits spark on it rather than bleed (`combat_fx`;
/// every K1 droid appearance's `bloodcolr` is the sparks' `S`).
pub fn droid(entity: &EntityState, objects: &Instances) -> bool {
    sheet(entity, objects).race == sim::combat::sheet::races::DROID
}

/// Whether a character puts its weapons away out of a fight
/// (`Hands::carries`). A seat's own character does, and so does every
/// party member, whether a player leads it or plays it. Everyone else holds
/// their weapons in hand all the time (issue 1070: Carth held his blasters
/// out of a fight).
fn carries(entity: &EntityState, snapshot: &Snapshot) -> bool {
    matches!(entity.kind, Kind::Avatar(_)) || snapshot.in_party(entity) || snapshot.played(entity)
}

pub fn entity(snapshot: &Snapshot, id: SimId) -> Option<&EntityState> {
    snapshot
        .entities
        .binary_search_by_key(&id, |e| e.id)
        .ok()
        .map(|i| &snapshot.entities[i])
}

/// How many events a fighter's ring gained since the view last saw its
/// count at `seen`, now that the count is `next_event`
/// (`Fighter::next_event`, which wraps). A count that went back gained
/// none. That happens when a save is loaded in place: its fighters count
/// on from the save's numbers, below what the view saw before the load.
pub fn events_since(next_event: u16, seen: u16) -> u16 {
    let fresh = next_event.wrapping_sub(seen);
    if fresh > u16::MAX / 2 { 0 } else { fresh }
}

/// The weapon a character has out: its sheet's in the hand its fighter
/// uses, as the sim reads it.
pub fn weapon(entity: &EntityState, objects: &Instances) -> Weapon {
    match sheet_opt(entity, objects) {
        Some(sheet) => weapon_in_hand(entity, sheet),
        None => weapon_in_hand(entity, &Sheet::commoner()),
    }
}

/// The weapon of `sheet` in the hand the character's fighter uses.
fn weapon_in_hand(entity: &EntityState, sheet: &Sheet) -> Weapon {
    let hand = entity
        .fighter
        .as_ref()
        .map_or(0, |f| usize::from(f.hand.min(1)));
    sheet.weapons[hand].unwrap_or(sheet.main_weapon())
}

/// Borrowed reference to a character's sheet when present on the entity or its
/// instance (`objects`), avoiding by-value copies of `Sheet` in hot loops.
pub fn sheet_opt<'a>(entity: &'a EntityState, objects: &'a Instances) -> Option<&'a Sheet> {
    entity
        .sheet
        .as_ref()
        .or_else(|| objects.of_entity(entity)?.sheet.as_ref())
}

/// A character's sheet as the sim reads it: the one in its entity (a
/// player's, a creature's once its equipment changed or it was made in
/// play), else its instance's (`objects`, the snapshot's), a commoner's
/// without either.
pub fn sheet(entity: &EntityState, objects: &Instances) -> Sheet {
    sheet_opt(entity, objects)
        .copied()
        .unwrap_or_else(Sheet::commoner)
}

/// The body `seat` plays and its sheet as the sim reads it (`sheet`): a
/// driven party member's from its instance until its equipment changes.
pub fn body_sheet<'a>(
    snapshot: &'a Snapshot,
    seat: Seat,
    level: &sim::Level,
) -> Option<(&'a EntityState, Sheet)> {
    let body = snapshot.body(seat)?;
    Some((body, worn_sheet(snapshot, body, level)))
}

/// `entity`'s sheet as the sim reads it (`sheet`).
pub fn worn_sheet(snapshot: &Snapshot, entity: &EntityState, level: &sim::Level) -> Sheet {
    match entity.sheet {
        Some(worn) => worn,
        None => sheet(entity, &Instances::in_snapshot(level, snapshot)),
    }
}

/// The party as `seat` sees it, as the bar, the HUD, the pages and their 3D
/// view list it: its body (`Snapshot::body`: its avatar, the companion it
/// drives, I31, or the one leading) first. The party's own order is the
/// seat's own character while in the party, then the companions that follow
/// the seat (`Snapshot::follows`: no TSL puppet, Bao-Dur's remote), by id;
/// it is turned to start at the body (as KOTOR's leader
/// key turns it), so the next after the body is the next to lead.
pub fn party_of(snapshot: &Snapshot, seat: Seat) -> Vec<&EntityState> {
    let body = snapshot.body(seat);
    let own = snapshot.own(seat).filter(|own| snapshot.in_party(own));
    let followers = snapshot
        .entities
        .iter()
        .filter(|entity| snapshot.follows(entity, seat));
    let mut party: Vec<&EntityState> = own.into_iter().chain(followers).collect();
    if let Some(body) = body {
        match party.iter().position(|member| member.id == body.id) {
            Some(at) => party.rotate_left(at),
            None => party.insert(0, body),
        }
    }
    party
}

/// The party as `seat`'s HUD and leader key list it. For the first seat
/// this is `party_of`. A guest that plays a body sees the whole party, as
/// the first seat lists it, with its own body first. A guest that flies a
/// droid (`Snapshot::remote`) sees the whole party as the first seat lists
/// it. Its portrait clicks and leader key can then take a companion no
/// player controls (`Action::Play`). Any other guest without a body sees
/// `party_of` too.
pub fn bar_of(snapshot: &Snapshot, seat: Seat) -> Vec<&EntityState> {
    if seat == Seat(0) {
        return party_of(snapshot, seat);
    }
    let Some(body) = snapshot.body(seat) else {
        return if snapshot.remote(seat).is_some() {
            party_of(snapshot, Seat(0))
        } else {
            party_of(snapshot, seat)
        };
    };
    let mut party = party_of(snapshot, Seat(0));
    party.retain(|member| member.id != body.id);
    party.insert(0, body);
    party
}

/// The characters the in-game pages show for `seat` (`party_of`). In one
/// of the party's bases (`sim::script::party::BASES`), the first seat's
/// pages also show the companions standing there out of the party
/// (`Snapshot::waiting`), after the party. The player can then change their
/// equipment and look at their sheets, as in the original games. Only the
/// host dresses a companion no seat plays (I30 P14).
pub fn pages_of(snapshot: &Snapshot, seat: Seat) -> Vec<&EntityState> {
    let mut party = party_of(snapshot, seat);
    if seat == Seat(0) {
        let waiting: Vec<&EntityState> = (snapshot.waiting.iter())
            .filter(|id| party.iter().all(|member| member.id != **id))
            .filter_map(|id| snapshot.get(*id))
            .collect();
        party.extend(waiting);
    }
    party
}

/// JA's `WeaponReadyAnim` for the weapon: what the torso holds standing
/// ready (sabers and KOTOR's melee weapons, which fight with the saber
/// moves, `BOTH_STAND2`; a gun's by how many hands hold it,
/// `sim::motion::gun_ready`).
fn ready_anim(weapon: Weapon) -> &'static str {
    match weapon.delivery {
        Delivery::Saber(_) | Delivery::Melee => "BOTH_STAND2",
        Delivery::Blaster(_) => sim::motion::gun_ready(weapon.one_handed()).name(),
        Delivery::Baton | Delivery::Unarmed => "TORSO_WEAPONREADY3",
    }
}

/// Angles off straight ahead (degrees, `Figure::dive`) over which a forward
/// roll eases into turning along its travel direction: none below the first,
/// full above the second, so slight heading noise never pops.
const DIVE_RAMP_DEG: (f32, f32) = (5.0, 15.0);
/// How fast a roll must move across the floor before its way is noted
/// (units a second, `Figure::note_roll`).
const DIVE_LEAST_SPEED: f32 = 60.0;
/// The share of the roll over which the body turns into the dive, and the
/// shares between which it turns back as it stands up.
const DIVE_TURN_IN: f32 = 0.14;
const DIVE_TURN_BACK: (f32, f32) = (0.55, 0.92);
/// The shares of the roll over which the dive's pose comes in at its start
/// and goes out at its end, so that it joins the poses the sim blends from
/// and to.
const DIVE_BLEND: (f32, f32) = (0.10, 0.12);

/// How much of the dive's pose shows `through` a roll (0 to 1).
fn dive_weight(through: f32) -> f32 {
    let ease = crate::fp_hands::smoothstep;
    ease(0.0, DIVE_BLEND.0, through) * (1.0 - ease(1.0 - DIVE_BLEND.1, 1.0, through))
}

/// How long a get-up blends in from the pose the body lay in (ms).
const RISE_BLEND_MS: f32 = 400.0;
/// The share of a get-up through which it keeps the turn that lays it
/// where the death left the body; it turns back to the body's facing over
/// the rest, as it stands.
const RISE_TURN_HELD: f32 = 0.35;

/// A body on JA's animations getting up from the death it lay in
/// (`sim::combat::death::getup`): the get-up the sim plays, how far it is
/// turned at its start (degrees, `getup_turn`), how long it lasts (ms),
/// which parts (legs, torso) have blended into it from the lying pose, and
/// when the legs began to (ms).
#[derive(Debug, Clone, Copy)]
struct Rising {
    anim: Anim,
    turn: f32,
    length_ms: f32,
    blended: [bool; 2],
    legs_from_ms: Option<f32>,
}

/// How a body lies at the first or `last` frame of `sequence`, in the GLA's
/// model space: the heading (degrees about its up axis) from its pelvis to
/// its head, its pelvis, and which way its chest faces (up when positive).
pub fn lying(gla: &Gla, sequence: &Sequence, last: bool) -> Option<(f32, Vec3, f32)> {
    let mut g2 = G2::new(gla);
    let bone = |name: &str| g2.bone(name);
    let (root, pelvis, head) = (bone("model_root")?, bone("pelvis")?, bone("cranium")?);
    let (right, left) = (bone("rhumerus")?, bone("lhumerus")?);
    // A sequence played backwards (negative rate) ends on its first frame.
    let (first, end) = (
        sequence.first_frame,
        sequence.first_frame + sequence.frame_count.max(1) - 1,
    );
    let frame = if last == (sequence.frames_per_second >= 0) {
        end
    } else {
        first
    };
    let held = asset_ja::g2::Timed {
        start_frame: frame,
        end_frame: frame + 1,
        speed: 1.0,
        start_ms: 0.0,
        looping: false,
        blend: None,
    };
    g2.adopt(root, &held);
    let pose = g2.pose(0.0);
    let at = |bone| g2.bone_point(&pose, bone);
    let (pelvis, along) = (at(pelvis), at(head) - at(pelvis));
    let chest = along.cross(at(left) - at(right)).z;
    Some((along.y.atan2(along.x).to_degrees(), pelvis, chest))
}

/// The turn (degrees about the GLA root's up axis, as `Figure::pose_facing`
/// turns the body) that lays the first frame of the get-up `getup` where
/// the last frame of the death `lain` left the body's head, measured on the
/// skeleton both play on.
pub fn getup_turn(
    gla: &Gla,
    sequences: &BTreeMap<String, Sequence>,
    lain: Anim,
    getup: Anim,
) -> Option<f32> {
    let heading = |anim: Anim, last| {
        let sequence = sequences.get(anim.name())?;
        lying(gla, sequence, last).map(|(heading, ..)| heading)
    };
    let turn = heading(lain, true)? - heading(getup, false)?;
    Some((turn + 180.0).rem_euclid(360.0) - 180.0)
}

impl Rising {
    /// Getting up from lying in `lain` (the legs' animation shown).
    fn new(rig: &Rig, lain: Option<Anim>) -> Rising {
        let lain = lain.unwrap_or(Anim::BOTH_DEATH1);
        let getup = sim::combat::death::getup(lain);
        let length_ms = rig.sequences.get(getup.anim.name()).map_or(0.0, |s| {
            s.frame_count as f32 * 1000.0 / s.frames_per_second.unsigned_abs().max(1) as f32
        });
        Rising {
            anim: getup.anim,
            // Measured on the skeleton itself; a death the rig lacks keeps
            // the sim's table's turn, which is measured on the retargeted
            // KOTOR body, whose frame turns the other way.
            turn: getup_turn(rig.gla, &rig.sequences, lain, getup.anim).unwrap_or(-getup.turn),
            length_ms,
            blended: [false; 2],
            legs_from_ms: None,
        }
    }

    /// The turn left `since` ms into the get-up: all of it while the body
    /// still lies, eased out as it stands.
    fn turn_at(&self, since: f32) -> f32 {
        let held = self.length_ms * RISE_TURN_HELD;
        let f = ((since - held) / (self.length_ms - held).max(1.0)).clamp(0.0, 1.0);
        self.turn * (1.0 - f * f * (3.0 - 2.0 * f))
    }
}

/// What one part plays: its animation, and the sequence played in its
/// place (`Shown::plays`).
type PartPlays = (Anim, sim::skeleton::Played);

/// One character's animation state, carried from frame to frame.
pub struct Figure {
    g2: G2<'static>,
    bones: Bones,
    /// Each of `LOOK_BONES` with its bone, found once rather than by name
    /// every frame.
    look_bones: [(&'static str, Option<usize>); 5],
    look: angles::State,
    /// What the legs and torso were last set to (animation, flip).
    legs: Option<(Anim, bool)>,
    torso: Option<(Anim, bool)>,
    /// What the legs and torso were last set to from the sim's skeleton.
    adopted: [Option<sim::combat::saber::blades::Shown>; 2],
    /// The last step's angles: the legs' yaw, the spine's and neck's turns.
    pub turned: Option<angles::Pose>,
    /// When it died, in sim milliseconds. A body already dead when the view
    /// first sees it is taken to have died `DEATH_PLAYS_MS` before that. The
    /// time is signed, because it can be before the sim's clock started. A
    /// creature that a module places dead is first seen at the module's
    /// start.
    died: Option<i64>,
    /// Whether its snapshots have been followed yet. A body not yet followed
    /// when it is found dead died before the view first saw it.
    followed: bool,
    /// When it last got up from lying dead or downed (sim ms), and how
    /// (`Rising`, a body on JA's animations).
    rose: Option<u64>,
    rising: Option<Rising>,
    ready: &'static str,
    /// Its melee wield number (`Sheet::wield_number`): the ready stance it
    /// holds after a scene's round (`acting`).
    wield: u8,
    /// Whether it wears TSL's wrist launcher (`acting::Throw`).
    launcher: bool,
    /// Whether it has a weapon equipped in either hand (`weapons::armed`).
    equipped: bool,
    /// The legs' and the torso's whole frame at the last step, and the
    /// animation it was in.
    frames: [Option<(i32, Anim)>; 2],
    /// The keyed frame the legs and the torso each sounded last.
    sounded: [asset_ja::events::Sounded; 2],
    /// The torso as the snapshots last had it (animation, flip), and when
    /// each hand's gun last fired (sim ms; right, left) and fired before
    /// that, and what kind of shot each was: its kick runs from there.
    shown_torso: Option<(Anim, bool)>,
    shots: crate::recoil::Shots,
    /// Its feat attack's state as last seen, which tells a feat's shot
    /// from a plain one (`recoil::ShotKind::of`).
    shooting_seen: Option<sim::combat::specials::Shooting>,
    /// Each hand's shot counter as last seen (`Shooting::shots`: right,
    /// left). A counter that changed says that the hand fired, also where
    /// the torso plays no shot: the gun hand of a lightsaber and a pistol
    /// held together.
    last_shots: [u8; 2],
    /// Its run of shots, which leans the chest during sustained fire
    /// (`recoil::Streak`).
    streak: crate::recoil::Streak,
    /// Its gun put away, the torso playing the legs' part (`follow`).
    away: bool,
    /// How far each hand's gun is held up and aimed (`gun_aim`), as of
    /// when.
    aim: [f32; 2],
    /// Its holstered guns drawn or put away (`draw_anim`).
    drawing: crate::draw_anim::Drawing,
    aim_ms: Option<f64>,
    /// It stands in one of JA's held stances (`stance::holding`), and how
    /// much it breathes in it (`stance`).
    holding: bool,
    /// How far below where its box stands it was last drawn (metres,
    /// `Cast::drawn_under`).
    under: f32,
    /// Whether each part (legs, torso) last played another sequence than
    /// its animation's own (`Shown::plays`): a stance set's or JA's parry.
    duel_shown: [bool; 2],
    /// Its torso's last change to or from another sequence than its
    /// animation's own: the share of such a sequence's pose in its pose
    /// then (`duel_share`), when that was (sim ms), and how long its pose
    /// blends from the one before (ms).
    duel_from: (f32, f32, f32),
    /// What its legs and torso play as last steered from the sim's
    /// skeleton (animation, `Shown::plays`), and the names of those
    /// sequences: the animation's own, or the one a stance set or a held
    /// block plays in its place (`StanceSets::name_of`). None while it is
    /// not steered that way.
    shown: Option<([PartPlays; 2], [String; 2])>,
    /// A part played another sequence than its animation's own at the last
    /// step.
    swapped: bool,
    /// Under the duel rules, its torso shows a held block's guard while its
    /// legs walk or run.
    guard_walks: bool,
    /// Under the duel rules, its torso plays another sequence than its
    /// animation's own: a stance set's stance, walk, guard or parry, or JA's
    /// parry for a held block. Its hands then reach for the sim's blades as
    /// in JA's held stances (`reach_share`), and the left hand stays on a
    /// lone hilt that the right hand carries there (`Reach::carries`). A
    /// double-bladed hilt never counts as guarding.
    guarding: bool,
    /// Its saber move cuts (an attack, a special, a parry; not a start, a
    /// return, a transition or none): only then do the hands reach for the
    /// sim's blades in full (`reach_share`).
    cuts: bool,
    /// It is in a saber lock: the hands then reach for the sim's blades in
    /// full too, as far as `LOCK_REACH`.
    locked: bool,
    breath: stance::Breath,
    /// What its poses ease over time: its left hand on a lone hilt and a
    /// woman's hips (`Retargeter::pose`).
    eased: Eased,
    /// How much its gripping hands reach for the sim's blades
    /// (`reach_share`), as of when (sim ms).
    reach: (f32, Option<f64>),
    /// How much its gripping hands turn the drawn blades the sim's way
    /// under the duel rules (`turn_share`), as of when (sim ms).
    turn: (f32, Option<f64>),
    /// How far its blade is brought into view before its eyes while it
    /// stands in its stance, blocks or parries (`into_view`), as of when.
    held: f32,
    held_ms: Option<f64>,
    /// How far its left hand is held out for a Force power while the body
    /// is looked through its own eyes (`casts`), eased over `CAST_EASE_MS`.
    casting: f32,
    /// How far its right hand holds a readied grenade up before its eyes
    /// (`grenade_aim`), as of when.
    grenade: f32,
    grenade_ms: Option<f64>,
    /// What its gun's hold follows (`fp_hands::Carry`).
    carry: crate::fp_hands::Carry,
    /// How a single pistol before its eyes is gripped as the grip changes
    /// between one hand and two (`fp_hands::Grip`).
    grip: crate::fp_hands::Grip,
    /// The steps a readied grenade's hand bobs with, and how far its
    /// fingers and its thumb are closed (`GrenadeHeld::grip`,
    /// `GrenadeHeld::thumb`).
    grenade_stride: crate::fp_hands::Stride,
    grenade_grip: [f32; 2],
    /// How far the thumb has flicked a readied grenade's switch (0 to 1,
    /// `grenade_aim`).
    grenade_prime: f32,
    /// The pose the grenade was last held in before a throw
    /// (`grenade_path` starts the throw from it).
    grenade_from: Option<GrenadeHeld>,
    /// It holds a gun that shoots up before the eyes it is looked through,
    /// as last posed (`gun_aim`).
    gunned: bool,
    /// How it stands with its gun out, seen from outside, as last aimed
    /// (`gun_aim`): none with no gun out.
    posture: Option<asset_ja::rig::Posture>,
    /// The camera looks through its eyes, as last posed.
    looked: bool,
    /// Which way its dodge roll travels, from the way it faces (game
    /// degrees, to the left above 0), while it rolls (`note_roll`).
    roll_way: Option<f32>,
    /// Until when (sim ms) its head hangs limp: while its body falls as a
    /// ragdoll, and for `ragdolls::RISE_MS` after, while the body eases up
    /// out of the fall (`head_look::Head::go_limp`).
    limp_until: f64,
    /// The frames of JA's forward roll (`BOTH_ROLL_F`): its first frame and
    /// how many it has. A dodge roll to a side is drawn with them on a
    /// body seen from outside (`Figure::dive`).
    dive_frames: Option<(i32, i32)>,
    /// The camera looks through its eyes and it holds a blade, as of the
    /// last snapshot followed. Its standing, walking and running then
    /// blend into each other over `FP_GAIT_BLEND_MS` (`Figure::adopt`).
    smooth_gaits: bool,
    /// When its gait last changed while it was looked through with a blade
    /// in hand (sim ms): it started or stopped, went from a walk to a run,
    /// or turned to move another way (`push_way`). Its blade then blends
    /// from the place it was shown at to the place the new gait has it
    /// (`asset_ja::rig::GaitHand`).
    gait_changed: Option<f64>,
    /// The way it last moved (`MotionState::push_dir`).
    push_way: Option<u8>,
    /// The one pose its held block shows through its own eyes: what its
    /// torso plays, and the frame it holds (`fp_block::pose`).
    block_pose: Option<(sim::skeleton::Played, i32)>,
    /// Its torso holding that pose, or blending back from it
    /// (`hold_block`), and the torso as it is drawn meanwhile.
    blocked: Option<BlockHeld>,
    block_drawn: Option<sim::combat::saber::blades::Shown>,
    /// How much its held block's pose follows its movement (0 to 1, eased
    /// in as the block is taken up), how it moves to its right and
    /// forward (shares of a run, eased), and the steps the pose bobs with
    /// (`fp_block::swayed`).
    block: f32,
    block_moved: [f32; 2],
    block_stride: crate::fp_hands::Stride,
    /// The view looked through, as last drawn (`Cast::eye_view`), for a body
    /// whose eyes the camera looks through.
    eye_view: [f32; 2],
    /// How far the camera looking through its eyes turns past its view this
    /// frame (`Cast::eye_turn`).
    eye_turn: [f32; 2],
    /// Its hand grips a blade (a saber's or a melee weapon's) as posed.
    blade: bool,
    /// Its weapons readied for a fight as last steered (`weapons::armed`,
    /// alive), not only carried.
    readied: bool,
    /// A fight is near it: it is a party member that the sim's own
    /// in-combat test counts as embattled (`embattled`). Its gun stays in
    /// the ready hold for as long (`gun_aim`).
    embattled: bool,
    /// When (sim ms) its gun was last aimed, charging a shot or firing a
    /// burst (`gun_aim`). A player's own gun waits after that before it
    /// goes to the low ready by itself (`lowers_by_itself`).
    busy_ms: Option<f64>,
    /// The last of its deflections seen (its event's sequence), and the
    /// held blade's flick across the newest: since when (ms) and where
    /// (game space, metres).
    deflected: Option<u16>,
    flick: Option<(f64, Vec3)>,
    /// Its head's turn toward whom it looks at in a conversation (S7).
    head: Head,
    /// Its feet planted on the floor under them (`foot_plant`).
    feet: crate::foot_plant::Feet,
    /// Its glance at a player passing near, out of a conversation
    /// (`head_look::Glance`).
    glance: Glance,
    /// Its guns held up for a charge or an aim (`raise`): the shot's frame
    /// they are held at, since when (sim ms) they went up, and since when
    /// they came down from it.
    raised: Option<Raised>,
    /// The spine's correction (`angles::Moment::motion`) last read while no
    /// shot played: kept while a shot plays with the guns raised (`steer`).
    unshot_motion: angles::Angles,
    /// The torso `raise` last showed while the guns were held up or being
    /// let down.
    raised_torso: Option<sim::combat::saber::blades::Shown>,
    /// How the torso's pose jumped when the guns' state last changed
    /// (`Faded`).
    faded: Option<Faded>,
    /// Last equipped weapon `base_item` signature so quick weapon swaps clear
    /// prior weapon recoil (`shots`).
    gun_sig: Option<[Option<u16>; 2]>,
    /// This frame's first-person grenade hand placement (`GrenadeSeen`), read
    /// by `Cast::draw` for `ShotTaken::grenade_shown`.
    grenade_shown: Option<GrenadeSeen>,
    /// The bones the torso's animation plays on (`lower_lumbar` and the
    /// bones under it, and `Motion`): those the aim pose mixes.
    upper: Vec<usize>,
}

/// The torso's bones (`Figure::upper`, in order) as shown just before the
/// guns' state changed at `ms` (sim ms), and as the new state shows them
/// then. A change can come from [Aim], a charge, a shot or the sim's aim
/// level, in any order. When the two differ, the difference is added to the
/// torso and dies away over `RAISE_MS`, so that the gun never jumps. The
/// torso goes on moving as the new state moves it meanwhile.
#[derive(Debug, Clone)]
struct Faded {
    before: Vec<Local>,
    after: Vec<Local>,
    ms: u64,
}

/// How far (radians) one torso bone must jump on a change of the guns'
/// state for the jump to die away (`Faded`) instead of being shown.
const FADE_FROM: f32 = 0.005;

/// Guns held up at `frame` (the shot's last) since `up_ms`; let down at
/// `down_ms`.
///
/// - **A timed raise** (no `level`) shows the held frame, blended up to it
///   over `RAISE_MS` from the pose shown when it began (`rise_from`, or the
///   ready pose's frame `from`). A raise begun during a shot (`carried`)
///   shows the held frame with no blend, since the shot leaves the arms
///   there.
/// - **A raise at the sim's level** (`level`, eased) leaves the torso the
///   sim plays and mixes it toward the held frame by the level
///   (`Figure::aim_pose`). After a shot the sim's torso blends from the
///   shot's end, which is the held frame, so the arms stay out.
/// - **A shot** plays unmixed (`in_shot`), since it carries the arms out by
///   itself. It starts from the pose shown when it began (`shot_from`: when
///   the shot began, and its blend, or none for the sim's own).
/// - **While the guns are let down**, `lowered` is the ready pose's
///   playback they blend into.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Raised {
    frame: i32,
    from: i32,
    up_ms: u64,
    down_ms: Option<u64>,
    level: Option<f32>,
    in_shot: bool,
    carried: bool,
    rise_from: Option<sim::skeleton::Blend>,
    lowered: Option<sim::skeleton::Playback>,
    shot_from: Option<(u64, Option<sim::skeleton::Blend>)>,
}

/// The torso of a body looked through its own eyes while it holds the one
/// pose of its held block, or blends back from it (`Figure::hold_block`).
#[derive(Debug, Clone, Copy, PartialEq)]
struct BlockHeld {
    /// What the torso plays and the frame it holds (`fp_block::pose`).
    pose: (sim::skeleton::Played, i32),
    /// The torso as it is drawn while the pose is held.
    shown: sim::combat::saber::blades::Shown,
    /// When the pose was let go (sim ms), while the torso blends back to
    /// what the sim plays.
    down_ms: Option<u64>,
}

/// What the view works out the blades of a held block's one pose from
/// (`sim_blades::in_hands`), for a body looked through its own eyes.
///
/// The hands reach for the blades of a holder that stands still in that
/// pose. The legs then show the pose too, and the body faces where it
/// looks. The sim turns the legs toward the way they travel and turns the
/// spine back, and it turns the spine further when the legs and the torso
/// play different animations. Worked out over the legs as they walk, the
/// same pose's blades stood turned by a different amount for each way the
/// holder moved.
#[derive(Debug, Clone, Copy)]
pub(crate) struct BlockReach {
    /// The torso as it is drawn: the held frame, or what the sim plays
    /// blending back in from it.
    pub drawn: sim::combat::saber::blades::Shown,
    /// The held frame.
    pub held: sim::combat::saber::blades::Shown,
    /// When the hold was let go (sim ms), while the torso blends back.
    pub down_ms: Option<u64>,
}

impl BlockReach {
    /// How much of the reach is for the standing pose's blades at `ms` (0
    /// to 1). It comes in over `fp_block::BLEND_MS` as the hold begins, as
    /// the torso blends to the held frame, and goes out the same way as
    /// the hold ends.
    pub(crate) fn share(&self, ms: f64) -> f32 {
        let blend = f64::from(crate::fp_block::BLEND_MS);
        let eased = |t: f64| {
            let t = t.clamp(0.0, 1.0) as f32;
            t * t * (3.0 - 2.0 * t)
        };
        let up_ms = self.held.playback.start_ms as f64;
        match self.down_ms {
            None => eased((ms - up_ms) / blend),
            Some(down_ms) => {
                let down_ms = down_ms as f64;
                eased((down_ms - up_ms) / blend) * (1.0 - eased((ms - down_ms) / blend))
            }
        }
    }
}

/// A blend from frame `frame` over `RAISE_MS` from `start_ms`.
fn blend_from(frame: i32, start_ms: u64) -> sim::skeleton::Blend {
    sim::skeleton::Blend {
        start_ms: start_ms as i64,
        length_ms: RAISE_MS,
        frame: frame as f32,
        next: frame,
        under: None,
    }
}

/// A blend over `RAISE_MS` from what `playback` shows at `at_ms`, with the
/// blend it is in, if one is under way.
fn blend_from_shown(playback: &sim::skeleton::Playback, at_ms: u64) -> sim::skeleton::Blend {
    let shown = playback.frames(at_ms as i64);
    sim::skeleton::Blend {
        start_ms: at_ms as i64,
        length_ms: RAISE_MS,
        frame: shown.current as f32 + shown.lerp,
        next: shown.next,
        under: (playback.blending(at_ms as i64)).map(|(blend, amount)| sim::skeleton::Under {
            frame: blend.frame,
            next: blend.next,
            start: playback.frames(blend.start_ms),
            amount,
        }),
    }
}

/// The frame `blend` starts from, the frame it mixes toward and how far,
/// as `Raised::blend_toward_held` takes them. A blend it began in partway
/// (`under`) is left out.
fn base_of(blend: sim::skeleton::Blend) -> (f32, i32, sim::skeleton::Frames) {
    let start = sim::skeleton::Frames {
        current: blend.frame as i32,
        next: blend.next,
        lerp: blend.frame.fract(),
    };
    (blend.frame, blend.next, start)
}

impl Raised {
    /// Its state apart from the sim's level, which moves a little at each
    /// step: whether a level is followed is kept.
    fn mode(raised: Option<Raised>) -> Option<Raised> {
        raised.map(|raised| Raised {
            level: raised.level.map(|_| 1.0),
            ..raised
        })
    }

    /// How far up the guns are at `ms` (0 to 1): the level, or the timed
    /// raise's share of `RAISE_MS` since they went up or came down.
    fn share(&self, ms: f64) -> f32 {
        let timed = |since: u64| ((ms - since as f64) as f32 / RAISE_MS as f32).clamp(0.0, 1.0);
        match (self.level, self.down_ms) {
            (Some(level), _) => level,
            (None, Some(down_ms)) => 1.0 - timed(down_ms),
            (None, None) => timed(self.up_ms),
        }
    }

    /// When the guns' let-down began (sim ms), starting it at `now_ms` if
    /// it has not begun. Guns let down before they were fully up come down
    /// from how far up they are, as if the let-down had begun that much
    /// earlier.
    fn let_down(&mut self, now_ms: u64) -> u64 {
        let short = 1.0 - self.share(now_ms as f64);
        *(self.down_ms).get_or_insert(now_ms.saturating_sub((short * RAISE_MS as f32) as u64))
    }

    /// A blend over `RAISE_MS` from `at_ms` that starts from the pose
    /// shown when the torso is `share` (0 to 1) of the way from frame
    /// `base` (mixed toward `next`, as it stood at `start`) to the held
    /// frame.
    fn blend_toward_held(
        &self,
        (base, next, start): (f32, i32, sim::skeleton::Frames),
        share: f32,
        at_ms: u64,
    ) -> sim::skeleton::Blend {
        sim::skeleton::Blend {
            start_ms: at_ms as i64,
            length_ms: RAISE_MS,
            frame: base,
            next,
            under: Some(sim::skeleton::Under {
                frame: self.frame as f32,
                next: self.frame,
                start,
                amount: 1.0 - share,
            }),
        }
    }

    /// The blend a shot fired at `at_ms` starts with: from the pose shown
    /// then. `sim` is the blend the sim starts the shot with, from its own
    /// ready pose. None plays the shot as the sim blends it.
    fn shot_blend(
        &self,
        at_ms: u64,
        sim: Option<sim::skeleton::Blend>,
    ) -> Option<sim::skeleton::Blend> {
        let still = |frame: i32| {
            let frames = sim::skeleton::Frames {
                current: frame,
                next: frame,
                lerp: 0.0,
            };
            (frame as f32, frame, frames)
        };
        let (base, shown) = match (self.down_ms, self.lowered, self.level) {
            // Let down into the ready pose: the held frame partway blended
            // into it.
            (Some(down_ms), Some(lowered), _) => {
                let at = lowered.frames(at_ms as i64);
                let base = (at.current as f32 + at.lerp, at.next);
                let start = lowered.frames(down_ms as i64);
                ((base.0, base.1, start), self.share(at_ms as f64))
            }
            // Let down after a shot: the sim's own torso is shown.
            (Some(_), None, _) => return None,
            // At the level: the sim's ready pose mixed toward the held
            // frame.
            (None, _, Some(level)) => (sim.map_or(still(self.from), base_of), level),
            // A timed raise: the held frame, or blended up to it.
            (None, _, None) => {
                let base = (self.rise_from).map_or(still(self.from), base_of);
                let shown = if self.carried {
                    1.0
                } else {
                    self.share(at_ms as f64)
                };
                (base, shown)
            }
        };
        Some(if shown >= 1.0 {
            blend_from(self.frame, at_ms)
        } else {
            self.blend_toward_held(base, shown, at_ms)
        })
    }
}

/// How long the guns take to go up for a charge or an aim (ms): a draw's
/// blend.
pub(crate) const RAISE_MS: u32 = 150;

impl Figure {
    /// The way it faces and what it aims at, seen from another cell. `way` leads
    /// there. The rest of a figure counts from the body itself.
    fn move_along(&mut self, way: sim::RigidXform) {
        let yaw = yaw_of(way);
        self.look.turn(yaw);
        if let Some(turned) = &mut self.turned {
            turned.turn(yaw);
        }
        if let Some((_, at)) = &mut self.flick {
            *at = Vec3::from_array(way.apply_metres(at.to_array()));
        }
    }

    pub(crate) fn new(rig: &Rig, yaw: f32, ready: &'static str) -> Figure {
        let mut g2 = G2::new(rig.gla);
        g2.quirks = rig.quirks;
        let bones = Bones::of(&g2);
        let look_bones = LOOK_BONES.map(|name| (name, g2.bone(name)));
        // A bone is the torso's if it or a bone above it is the torso's
        // part bone.
        let count = rig.gla.bones.len();
        let torso = |bone: usize| {
            let mut at = Some(bone);
            for _ in 0..count {
                let Some(index) = at.filter(|&index| index < count) else {
                    return false;
                };
                if bones.torso == Some(index) || bones.motion == Some(index) {
                    return true;
                }
                at = usize::try_from(rig.gla.bones[index].parent).ok();
            }
            false
        };
        let upper = (0..count).filter(|&bone| torso(bone)).collect();
        Figure {
            bones,
            look_bones,
            g2,
            look: angles::State::facing(yaw),
            legs: None,
            torso: None,
            adopted: [None; 2],
            turned: None,
            unshot_motion: [0.0; 3],
            died: None,
            followed: false,
            rose: None,
            rising: None,
            ready,
            wield: 2,
            launcher: false,
            equipped: false,
            frames: [None; 2],
            sounded: Default::default(),
            shown_torso: None,
            shots: crate::recoil::Shots::NONE,
            shooting_seen: None,
            last_shots: [0; 2],
            streak: crate::recoil::Streak::default(),
            away: false,
            aim: [0.0; 2],
            drawing: crate::draw_anim::Drawing::default(),
            aim_ms: None,
            holding: false,
            under: 0.0,
            duel_shown: [false; 2],
            duel_from: (0.0, 0.0, 0.0),
            shown: None,
            swapped: false,
            guard_walks: false,
            guarding: false,
            cuts: false,
            locked: false,
            breath: stance::Breath::default(),
            eased: Eased::default(),
            reach: (1.0, None),
            turn: (1.0, None),
            held: 0.0,
            held_ms: None,
            casting: 0.0,
            grenade: 0.0,
            grenade_ms: None,
            carry: crate::fp_hands::Carry::default(),
            grip: crate::fp_hands::Grip::default(),
            grenade_stride: crate::fp_hands::Stride::default(),
            grenade_grip: [0.0; 2],
            grenade_prime: 0.0,
            grenade_from: None,
            looked: false,
            roll_way: None,
            limp_until: 0.0,
            dive_frames: (rig.sequences.get(Anim::BOTH_ROLL_F.name()))
                .map(|sequence| (sequence.first_frame, sequence.frame_count))
                .filter(|&(_, count)| count > 1),
            smooth_gaits: false,
            gait_changed: None,
            push_way: None,
            block_pose: None,
            blocked: None,
            block_drawn: None,
            block: 0.0,
            block_moved: [0.0; 2],
            block_stride: crate::fp_hands::Stride::default(),
            eye_view: EYE_VIEW,
            eye_turn: [0.0; 2],
            gunned: false,
            posture: None,
            blade: false,
            readied: false,
            embattled: false,
            busy_ms: None,
            deflected: None,
            flick: None,
            head: Head::default(),
            feet: crate::foot_plant::Feet::default(),
            glance: Glance::default(),
            raised: None,
            raised_torso: None,
            faded: None,
            gun_sig: None,
            grenade_shown: None,
            upper,
        }
    }

    /// The torso the sim's skeleton plays (`torso`), as a body looked
    /// through its own eyes shows it while its block is held (`held`).
    ///
    /// The sim points a held block the way its holder moves, so the torso
    /// plays a different parry for each way (`fp_block`). While the sim's
    /// torso shows such a pose (`Played::guards`), the drawn torso holds
    /// the one frame of `block_pose` instead. It blends there over
    /// `fp_block::BLEND_MS` from the pose shown when the hold began. A blow
    /// on the block, a perfect parry, an attempt at one and a swing are not
    /// a held block's pose, so the torso plays those as the sim does.
    ///
    /// When the hold ends, what the sim plays blends in from the held
    /// frame over `fp_block::BLEND_MS`. The sim's own blend then starts
    /// from a parry the body was never drawn in, so it is replaced for as
    /// long as it runs.
    ///
    /// `block_drawn` keeps the torso as drawn while it differs from the
    /// sim's, for the view to work out the blades the hands reach for
    /// (`sim_blades::in_hands`).
    fn hold_block(
        &mut self,
        torso: sim::combat::saber::blades::Shown,
        held: bool,
        now_ms: u64,
    ) -> sim::combat::saber::blades::Shown {
        let blend_ms = crate::fp_block::BLEND_MS;
        let blend = |from: sim::skeleton::Blend| sim::skeleton::Blend {
            length_ms: blend_ms,
            ..from
        };
        let pose = self
            .block_pose
            .filter(|_| self.looked && held && torso.plays.guards());
        if let Some(pose) = pose {
            let shown = match self.blocked {
                // The held frame carries on. Its animation and restart bit
                // stay the sim's own as they change. The sim turns the
                // spine by whether the legs and the torso play the same
                // animation (`saber::look::facing`). With the animation
                // the hold began in kept, the chest turned by a different
                // amount each time the legs changed theirs, and the pose
                // showed turned in some directions.
                Some(was) if was.down_ms.is_none() && was.pose == pose => {
                    sim::combat::saber::blades::Shown {
                        anim: torso.anim,
                        flip: torso.flip,
                        ..was.shown
                    }
                }
                was => {
                    // From the pose shown now: the sim's torso, or the
                    // frame held until now.
                    let from = match was {
                        Some(was) => blend_from(was.pose.1, now_ms),
                        None => blend_from_shown(&torso.playback, now_ms),
                    };
                    sim::combat::saber::blades::Shown {
                        anim: torso.anim,
                        flip: torso.flip,
                        playback: sim::skeleton::Playback {
                            start_frame: pose.1,
                            end_frame: pose.1 + 1,
                            speed: 0.0,
                            start_ms: now_ms as i64,
                            looping: false,
                            blend: Some(blend(from)),
                        },
                        plays: pose.0,
                    }
                }
            };
            self.blocked = Some(BlockHeld {
                pose,
                shown,
                down_ms: None,
            });
            self.block_drawn = Some(shown);
            return shown;
        }
        let Some(mut was) = self.blocked else {
            self.block_drawn = None;
            return torso;
        };
        let down_ms = *was.down_ms.get_or_insert(now_ms);
        let ends = down_ms + u64::from(blend_ms);
        // The sim's own blend, begun before the blend back is over, still
        // runs.
        let sim_blends = torso.playback.blend.is_some_and(|blend| {
            blend.start_ms <= ends as i64
                && (now_ms as i64) < blend.start_ms + i64::from(blend.length_ms)
        });
        if now_ms > ends && !sim_blends {
            self.blocked = None;
            self.block_drawn = None;
            return torso;
        }
        self.blocked = Some(was);
        let mut torso = torso;
        torso.playback.blend = Some(blend(blend_from(was.pose.1, down_ms)));
        self.block_drawn = Some(torso);
        torso
    }

    /// Whether its torso holds the one pose of its held block
    /// (`hold_block`).
    fn holds_block(&self) -> bool {
        self.blocked.is_some_and(|held| held.down_ms.is_none())
    }

    /// What the view works out the blades of its held block's one pose
    /// from (`BlockReach`), while its torso holds that pose or blends back
    /// from it (`hold_block`).
    pub(crate) fn block_reach(&self) -> Option<BlockReach> {
        let held = self.blocked?;
        Some(BlockReach {
            drawn: self.block_drawn?,
            held: held.shown,
            down_ms: held.down_ms,
        })
    }

    /// The torso the sim's skeleton plays (`torso`), drawn with its guns held
    /// up as `lift` says (`aim_pose::lift`): the gun's ready pose shown as
    /// the last frame of its shot (`BOTH_ATTACK2`, `BOTH_ATTACK3`), the arms
    /// out where a shot leaves them. A timed raise blends up to that frame
    /// over `RAISE_MS`. A raise at the sim's level keeps the sim's torso
    /// and the level (`Raised::level`), and `pose_facing` mixes the pose
    /// toward the held frame by it. A shot plays from the pose shown when
    /// it began and leaves the arms out; the shot that raised the guns
    /// plays as the sim blends it.
    fn raise(
        &mut self,
        sequences: &BTreeMap<String, Sequence>,
        torso: sim::combat::saber::blades::Shown,
        lift: Lift,
        now_ms: u64,
    ) -> sim::combat::saber::blades::Shown {
        use sim::skeleton::Playback;
        // The gun's shot, its last frame and the ready pose's frame.
        let gun = match torso.anim {
            Anim::TORSO_WEAPONREADY2 | Anim::BOTH_ATTACK2 => {
                Some((Anim::BOTH_ATTACK2, Anim::TORSO_WEAPONREADY2))
            }
            Anim::TORSO_WEAPONREADY3 | Anim::BOTH_ATTACK3 => {
                Some((Anim::BOTH_ATTACK3, Anim::TORSO_WEAPONREADY3))
            }
            _ => None,
        };
        let frames = gun.and_then(|(shot, ready)| {
            let (held, ready) = (sequences.get(shot.name())?, sequences.get(ready.name())?);
            Some((
                shot,
                held.first_frame + held.frame_count - 1,
                ready.first_frame,
            ))
        });
        let shooting = matches!(torso.anim, Anim::BOTH_ATTACK2 | Anim::BOTH_ATTACK3);
        let held = lift != Lift::Down;
        let start_ms = torso.playback.start_ms as u64;
        if held && let Some((shot, frame, ready)) = frames {
            // A raise begun with another kind of gun holds that gun's frame.
            // A player who changed from a heavy repeater to two pistols
            // without letting [Aim] go kept the repeater's arms under the
            // pistols, until the guns were let down and raised again. The
            // raise starts over for the gun now in hand.
            if self.raised.is_some_and(|raised| raised.frame != frame) {
                self.raised = None;
            }
            let mut raised = match self.raised {
                Some(raised) if raised.down_ms.is_none() => raised,
                was => {
                    let (up_ms, shot_from, rise_from) = match was {
                        // Raised again while being let down: the raise
                        // carries on from how far up the guns still are
                        // now, also during a shot. A shot fired then plays
                        // from the pose shown. Where the sim's own torso
                        // shows (after a shot), it rises from that.
                        Some(was) => {
                            let up = (was.share(now_ms as f64) * RAISE_MS as f32) as u64;
                            let shot_from = shooting.then(|| {
                                (was.shot_from.filter(|&(at, _)| at == start_ms)).unwrap_or_else(
                                    || (start_ms, was.shot_blend(start_ms, torso.playback.blend)),
                                )
                            });
                            let rise_from = (!shooting && was.lowered.is_none())
                                .then(|| blend_from_shown(&torso.playback, now_ms));
                            (now_ms.saturating_sub(up), shot_from, rise_from)
                        }
                        // Another character's guns first raised by its shot
                        // go up as the shot begins, so that the shot is the
                        // one that raised them and plays as the sim blends
                        // it.
                        None if shooting && lift == Lift::AfterShot => {
                            (start_ms.min(now_ms), None, None)
                        }
                        // Raised from the pose the sim's torso shows, which
                        // may still be blending out of a shot.
                        None => (
                            now_ms,
                            None,
                            Some(blend_from_shown(&torso.playback, now_ms)),
                        ),
                    };
                    Raised {
                        frame,
                        from: ready,
                        up_ms,
                        down_ms: None,
                        level: None,
                        in_shot: false,
                        carried: shooting,
                        rise_from,
                        lowered: None,
                        shot_from,
                    }
                }
            };
            // The sim's level takes over from a timed raise once it is as
            // high. Going from the level to a timed raise, the clock goes
            // on from how high the level had the guns, and from the sim's
            // torso the level mixed toward the held frame. During a shot
            // the shot leaves the arms at the held frame.
            let level = match lift {
                Lift::Level(level)
                    if raised.level.is_some() || level >= raised.share(now_ms as f64) =>
                {
                    Some(level)
                }
                _ => None,
            };
            if let (None, Some(was)) = (level, raised.level) {
                raised.up_ms = now_ms.saturating_sub((was * RAISE_MS as f32) as u64);
                raised.carried = shooting;
                raised.rise_from = (!shooting).then(|| sim::skeleton::Blend {
                    start_ms: raised.up_ms as i64,
                    ..blend_from_shown(&torso.playback, now_ms)
                });
            }
            raised.level = level;
            if !shooting {
                raised.in_shot = false;
                self.raised = Some(raised);
                if level.is_some() {
                    return torso;
                }
                let blend = match (raised.carried, raised.rise_from) {
                    (true, _) => None,
                    (false, Some(rise_from)) => Some(rise_from),
                    (false, None) => Some(blend_from(raised.from, raised.up_ms)),
                };
                return sim::combat::saber::blades::Shown {
                    anim: shot,
                    flip: torso.flip,
                    playback: Playback {
                        start_frame: frame,
                        end_frame: frame + 1,
                        speed: 0.0,
                        start_ms: raised.up_ms as i64,
                        looping: false,
                        blend,
                    },
                    plays: sim::skeleton::Played::OWN,
                };
            }
            self.raised = Some(raised);
        }
        let Some(mut raised) = self.raised else {
            return torso;
        };
        let mut torso = torso;
        raised.in_shot = shooting;
        if shooting {
            // The shot that raised them plays as the sim blends it. Any
            // other (let go, a pair's next, a sniper's) plays from the
            // pose shown when it began, and leaves the arms out.
            let blend = match raised.shot_from {
                Some((at, blend)) if at == start_ms => blend,
                _ => {
                    let blend = (start_ms > raised.up_ms)
                        .then(|| raised.shot_blend(start_ms, torso.playback.blend))
                        .flatten();
                    raised.shot_from = Some((start_ms, blend));
                    blend
                }
            };
            if let Some(blend) = blend {
                torso.playback.blend = Some(blend);
            }
            if !held {
                raised.let_down(now_ms);
            }
            self.raised = Some(raised);
            return torso;
        }
        if held {
            // Held up over a torso that is not the gun's.
            self.raised = Some(raised);
            torso.playback.blend = Some(blend_from(raised.frame, start_ms));
            return torso;
        }
        // Lowered at the sim's level, the guns are down already.
        if raised.level.is_some() {
            self.raised = None;
            return torso;
        }
        // Let down with no shot (a charge let go of empty-handed, another
        // character's last shot long enough ago): the ready pose blends
        // from the held guns; then it is the sim's again. An animation begun
        // since the let-down (the one after a shot let go) blends as the
        // sim has it from the shot's end, while the corrections go down.
        let down_ms = raised.let_down(now_ms);
        if now_ms > down_ms + u64::from(RAISE_MS) {
            self.raised = None;
            return torso;
        }
        if start_ms >= down_ms {
            raised.lowered = None;
            self.raised = Some(raised);
            return torso;
        }
        raised.lowered = Some(torso.playback);
        self.raised = Some(raised);
        torso.playback.blend = Some(blend_from(raised.frame, down_ms));
        torso
    }

    /// The keyframed sounds its legs and torso passed since the last step
    /// (`asset_ja::events::Passage`), at `ms`.
    fn keyframed<'e>(&mut self, rig: &Rig, ms: f64, events: &'e Events, out: &mut Vec<&'e Keyed>) {
        let parts = [
            (self.bones.root, self.legs, &events.legs),
            (self.bones.torso, self.torso, &events.torso),
        ];
        for (part, (bone, playing, keyed)) in parts.into_iter().enumerate() {
            let (Some(bone), Some((anim, _))) = (bone, playing) else {
                continue;
            };
            let Some(frame) = self.g2.frame_at(bone, ms as f32) else {
                continue;
            };
            let now = frame.floor() as i32;
            let Some((before, was)) = self.frames[part].replace((now, anim)) else {
                continue;
            };
            if before == now {
                continue;
            }
            let passage = Passage {
                before,
                now,
                same: (was == anim)
                    .then(|| rig.sequences.get(anim.name()))
                    .flatten(),
            };
            let sounded = &mut self.sounded[part];
            sounded.step(&passage);
            out.extend(keyed.iter().filter(|k| sounded.sounds(&passage, k.frame)));
        }
    }

    /// What its snapshot at `time_ms` says it plays. A living fighter's
    /// parts play as the sim's skeleton plays them (`adopt`), so its blades
    /// are drawn where they cut. Otherwise (and with `quirks`, the cgame's
    /// own way): an animation the legs or torso start (or restart, by a new
    /// flip) starts then, blended as the cgame blends it
    /// (`asset_ja::blend_ms`); legs on `model_root`, torso on `lower_lumbar`
    /// and `Motion`; a part switching to what the other part plays picks up
    /// its frame (`G2::set_part`). A gun put away (not `armed`) is not held
    /// ready: the torso plays what the legs play. A part the sim plays
    /// another sequence on (a stance set's, `Shown::plays`) is named by
    /// `stances`, the level's sets. Under the duel `rules` a held block's
    /// guard over walking legs turns the spine back (`guard_walks`). A body
    /// a seat acts through (`seat`) holds its guns up as the sim raises
    /// them; any other, after its shots (`aim_pose::lift`).
    pub(crate) fn follow(
        &mut self,
        rig: &Rig,
        (time_ms, rules, stances): (u64, SaberRules, Option<&sim::skeleton::StanceSets>),
        entity: &EntityState,
        (armed, seat): (bool, bool),
    ) {
        let Some(p) = entity.player.as_ref() else {
            return;
        };
        let fighter = entity.fighter.as_ref();
        // Looked through with a blade, a turn to move another way is a
        // change of gait: the legs swing round to the way the body travels
        // within 0.1 seconds, and the arms with them.
        if self.smooth_gaits && self.push_way.is_some_and(|was| was != p.push_dir) {
            self.gait_changed = Some(time_ms as f64);
        }
        self.push_way = Some(p.push_dir);
        // The sim plays a get-up (`sim::world::falls::get_up`); an arena's
        // respawn stands its body up at once, no get-up played.
        let getting_up = p.legs.anim.name().starts_with("BOTH_GETUP");
        let alive = fighter.map(Fighter::alive);
        if alive == Some(false) && self.died.is_none() {
            // The snapshots do not say when a body died. A body already dead
            // when the view first sees it is taken to have died
            // `DEATH_PLAYS_MS` earlier, so that its death animation has
            // played to its end and the body lies down.
            self.died = Some(if self.followed {
                time_ms as i64
            } else {
                time_ms as i64 - DEATH_PLAYS_MS as i64
            });
            self.rising = None;
        }
        self.followed = true;
        // Up again (a revive, the fight's end): its fall is over, the
        // get-up blending in from how it lay.
        if alive == Some(true) && self.died.take().is_some() && getting_up {
            self.rose = Some(time_ms);
            self.rising = Some(Rising::new(rig, self.legs.map(|(anim, _)| anim)));
        }
        // Over at the get-up's end, or before its legs took it up if the
        // sim no longer plays it: the body does not lie on.
        if let (Some(rose), Some(rising)) = (self.rose, self.rising)
            && (time_ms as f32 > rose as f32 + rising.length_ms
                || !rising.blended[0] && !getting_up)
        {
            self.rising = None;
        }
        let shots_now = fighter.map_or([0; 2], |f| f.shooting.shots);
        let torso = (p.torso.anim, p.torso.flip);
        let shooting = fighter.map(|f| f.shooting);
        // What kind of shot a shot seen now was: a feat attack's or a plain
        // one.
        let kind = || match (self.shooting_seen, shooting) {
            (Some(then), Some(now)) => crate::recoil::ShotKind::of(&then, &now, time_ms as f64),
            _ => crate::recoil::ShotKind::Plain,
        };
        // A body seen for the first time has fired nothing yet, whatever
        // its counters stand at.
        if self.shown_torso.is_none() {
            self.last_shots = shots_now;
        }
        // A hand whose shot counter changed fired (`Shooting::shots`).
        let mut fired_by_counter = false;
        if shots_now != self.last_shots {
            let kind = kind();
            let shots = &mut self.shots;
            for (hand, &now) in shots_now.iter().enumerate() {
                if now != self.last_shots[hand] {
                    shots.before[hand] = shots.last[hand];
                    shots.kind_before[hand] = shots.kind[hand];
                    shots.last[hand] = Some(time_ms as f64);
                    shots.kind[hand] = kind;
                    fired_by_counter = true;
                }
            }
            self.last_shots = shots_now;
            self.streak.shot(time_ms as f64);
        }
        if self.shown_torso != Some(torso) {
            if !fired_by_counter
                && shots_now == [0; 2]
                && matches!(torso.0, Anim::BOTH_ATTACK2 | Anim::BOTH_ATTACK3)
            {
                // A snapshot from before the shot counters, where they are
                // always 0. The hands the shot left (`Shooting::hands`; one
                // gun's is the gun out's, the first).
                let hands = shooting.map_or(1, |shooting| shooting.hands);
                let kind = kind();
                let shots = &mut self.shots;
                for hand in 0..2 {
                    if hands & 1 << hand != 0 || (hand == 0 && hands & 3 == 0) {
                        shots.before[hand] = shots.last[hand];
                        shots.kind_before[hand] = shots.kind[hand];
                        shots.last[hand] = Some(time_ms as f64);
                        shots.kind[hand] = kind;
                    }
                }
                self.streak.shot(time_ms as f64);
            }
            self.shown_torso = Some(torso);
        }
        self.shooting_seen = shooting;
        // Holstering, its guns still in hand (`draw_anim`): the torso
        // keeps the ready pose it held, the arms carrying the guns down.
        let keep = !armed && self.drawing.pose().in_hand;
        let away = !armed
            && !keep
            && matches!(
                p.torso.anim,
                Anim::TORSO_WEAPONREADY2 | Anim::TORSO_WEAPONREADY3
            );
        self.holding = stance::holding(&rig.sequences, (p.legs.anim, p.torso.anim));
        self.cuts = fighter.is_some_and(|f| cutting(&f.saber));
        self.locked = fighter.is_some_and(|f| f.saber.lock.is_some());
        let posed = fighter
            .filter(|f| f.alive() && !rig.quirks)
            .and_then(|f| Some([f.pose.legs?, f.pose.torso?]));
        if posed.is_none() {
            // Dead or drawn the cgame's way: no guns or held blocks to keep.
            self.raised = None;
            self.raised_torso = None;
            self.faded = None;
            self.blocked = None;
            self.block_drawn = None;
        }
        if let Some(mut parts) = posed {
            let last_shot = self.shots.last.into_iter().flatten().reduce(f64::max);
            let now = time_ms as f64;
            let lift = fighter.filter(|f| f.alive()).map_or(Lift::Down, |f| {
                aim_pose::lift(seat, &f.shooting, last_shot, now)
            });
            let (was, was_torso) = (self.raised, self.raised_torso);
            parts[1] = self.raise(&rig.sequences, parts[1], lift, time_ms);
            self.raised_torso = self.raised.map(|_| parts[1]);
            // The guns' state changed: the pose shown just before, from the
            // torso and the raise as they were.
            let before = ((was.is_some() || self.raised.is_some())
                && (Raised::mode(was) != Raised::mode(self.raised)
                    || was_torso != self.raised_torso))
                .then(|| {
                    let now = std::mem::replace(&mut self.raised, was);
                    let pose = self.upper_pose(time_ms);
                    self.raised = now;
                    pose
                });
            // Looked through its own eyes, a held block's torso holds one
            // pose, whatever way its holder moves (`fp_block`).
            let blocking = rules.duel()
                && entity
                    .fighter
                    .is_some_and(|f| f.alive() && f.saber.duel.block_held);
            parts[1] = self.hold_block(parts[1], blocking, time_ms);
            let duel = parts.map(|part| part.plays != sim::skeleton::Played::OWN);
            self.swapped = duel.contains(&true);
            // A held block's guard (or JA's parry) on the torso over legs
            // that walk or run their own sequence.
            self.guard_walks = rules.block_button()
                && sim::skeleton::stance::moves(parts[0].anim)
                && duel[1]
                && parts[0].plays != parts[1].plays;
            self.guarding = rules.block_button() && duel[1];
            let played = parts.map(|part| (part.anim, part.plays));
            if self.shown.as_ref().map(|(was, _)| was) != Some(&played) {
                let name = |(anim, plays): PartPlays| {
                    stances
                        .filter(|_| plays != sim::skeleton::Played::OWN)
                        .and_then(|sets| sets.name_of(plays))
                        .unwrap_or_else(|| anim.name().to_string())
                };
                self.shown = Some((played, played.map(name)));
            }
            if self.swapped {
                // Its own stance moves; JA's held pose does not breathe.
                self.holding = false;
            }
            // Up again, the sim's skeleton may show a step of its own before
            // the get-up: the body lies on until it takes the get-up up.
            let lies = self
                .rising
                .is_some_and(|rising| !rising.blended[0] && parts[0].anim != rising.anim);
            if !lies {
                self.adopt(parts, (away, keep), duel, time_ms as f32);
            }
            if let Some(before) = before {
                self.fade_from(before, time_ms);
            }
            if (self.faded.as_ref()).is_some_and(|faded| time_ms >= faded.ms + u64::from(RAISE_MS))
            {
                self.faded = None;
            }
            return;
        }
        self.adopted = [None; 2];
        self.shown = None;
        self.swapped = false;
        self.guard_walks = false;
        self.guarding = false;
        self.away = away;
        let torso = if away {
            (p.legs.anim, p.legs.flip)
        } else if keep {
            self.torso.unwrap_or(torso)
        } else {
            torso
        };
        let after = (p.legs.anim.name(), torso.0.name());
        let before = (
            self.legs.map_or("", |(anim, _)| anim.name()),
            self.torso.map_or("", |(anim, _)| anim.name()),
        );
        let changed = [
            (Part::Legs, (p.legs.anim, p.legs.flip), self.legs),
            (Part::Torso, torso, self.torso),
        ];
        for (part, now, was) in changed {
            if was == Some(now) {
                continue;
            }
            let rises = self.rising.is_some_and(|rising| rising.anim == now.0) && !rig.quirks;
            let blend = match was {
                Some(_) if rises => RISE_BLEND_MS,
                Some((old, _)) => asset_ja::blend_ms(Some(old.name()), now.0.name(), rig.quirks),
                None => 0.0,
            };
            if let Some(sequence) = rig.sequences.get(now.0.name()) {
                // A dead body's clip is timed from its death. A body found
                // dead is therefore drawn at the clip's end, lying down.
                let at_ms = match alive {
                    Some(false) => self.died.map_or(time_ms as f32, |died| died as f32),
                    _ => time_ms as f32,
                };
                let set = PartSet {
                    part,
                    sequence,
                    at_ms,
                    blends: (blend, blend),
                    // The split kick plays slower than JA's (the sim holds
                    // it as much longer).
                    speed_scale: sim::motion::clip_speed(now.0),
                    before,
                    after,
                };
                self.g2.set_part(&set, self.bones);
            }
            match part {
                Part::Legs => self.legs = Some(now),
                _ => self.torso = Some(now),
            }
        }
    }

    /// The sim skeleton's parts (legs, torso), each played as the sim set
    /// it, when it changed: the legs on `model_root`, the torso on
    /// `lower_lumbar` and `Motion`. With its gun `away` the torso plays the
    /// legs' part; going to or from that, it blends from the pose shown at
    /// `now_ms` (`DRAW_BLEND_MS`, `HOLSTER_BLEND_MS`). Kept (`keep`: guns
    /// still in hand on their way to the holsters), the torso holds what it
    /// played. `duel` says which parts play another sequence than their
    /// animation's own (`Shown::plays`).
    fn adopt(
        &mut self,
        parts: [sim::combat::saber::blades::Shown; 2],
        (away, keep): (bool, bool),
        duel: [bool; 2],
        now_ms: f32,
    ) {
        let bones = [
            vec![self.bones.root],
            vec![self.bones.torso, self.bones.motion],
        ];
        let (parts, duel) = if away {
            ([parts[0], parts[0]], [duel[0], duel[0]])
        } else {
            (parts, duel)
        };
        let switched = away != self.away;
        self.away = away;
        // A part taking up the get-up blends in from the pose it lay in.
        let mut rising = self.rising;
        let duel_share = self.duel_share(f64::from(now_ms));
        for (part, ((shown, was), bones)) in parts
            .into_iter()
            .zip(&mut self.adopted)
            .zip(bones)
            .enumerate()
        {
            if *was == Some(shown) || (keep && part == 1) {
                continue;
            }
            // Looked through its own eyes with a blade, a change from one
            // gait to another blends from the pose shown over
            // `FP_GAIT_BLEND_MS` (`gait`).
            let smooth =
                self.smooth_gaits && was.is_some_and(|was| gait(was.anim)) && gait(shown.anim);
            // The blade's own blend (`rig::GaitHand`) also answers a
            // swing's return that ends in a gait: the blade then goes from
            // the stance's place to the walk's or the run's.
            if smooth
                || (self.smooth_gaits
                    && gait(shown.anim)
                    && was.is_some_and(|was| saber_return(was.anim)))
            {
                self.gait_changed = Some(f64::from(now_ms));
            }
            *was = Some(shown);
            // The share of a stance's pose blends over the sim's own blend
            // (`duel_share`).
            if part == 1 && self.duel_shown[part] != duel[part] {
                let blend_ms = shown
                    .playback
                    .blend
                    .map_or(0.0, |blend| blend.length_ms as f32);
                self.duel_from = (duel_share, now_ms, blend_ms);
            }
            self.duel_shown[part] = duel[part];
            let p = &shown.playback;
            let timed = asset_ja::g2::Timed {
                start_frame: p.start_frame,
                end_frame: p.end_frame,
                speed: p.speed,
                start_ms: p.start_ms as f32,
                looping: p.looping,
                blend: p.blend.map(|b| asset_ja::g2::BlendFrom {
                    start_ms: b.start_ms as f32,
                    time_ms: b.length_ms as f32,
                    frame: b.frame,
                    next: b.next,
                    under: b.under.map(|u| asset_ja::g2::BlendUnder {
                        frame: u.frame,
                        next: u.next,
                        start: (u.start.current, u.start.next, u.start.lerp),
                        amount: u.amount,
                    }),
                }),
            };
            let rises = match rising.as_mut() {
                Some(rising) if rising.anim == shown.anim && !rising.blended[part] => {
                    rising.blended[part] = true;
                    if part == 0 {
                        rising.legs_from_ms = Some(now_ms);
                    }
                    true
                }
                _ => false,
            };
            let blend_ms = if rises {
                RISE_BLEND_MS
            } else if away {
                HOLSTER_BLEND_MS
            } else if smooth {
                FP_GAIT_BLEND_MS
            } else {
                DRAW_BLEND_MS
            };
            // The legs' root blends from the lying pose turned back by the
            // get-up's turn, which `pose_facing` turns the whole body by.
            let unturn = rising
                .filter(|_| rises && part == 0)
                .map(|rising| Quat::from_rotation_z(-rising.turn.to_radians()));
            let g2 = &mut self.g2;
            for &bone in bones.iter().flatten() {
                if let Some(unturn) = unturn {
                    g2.adopt_blending_turned(bone, &timed, now_ms, blend_ms, unturn);
                } else if rises || (part == 1 && switched) || smooth {
                    g2.adopt_blending(bone, &timed, now_ms, blend_ms);
                } else {
                    g2.adopt(bone, &timed);
                }
            }
        }
        self.rising = rising;
        let [legs, torso] = parts.map(|part| Some((part.anim, part.flip)));
        self.legs = legs;
        if !keep {
            self.torso = torso;
        }
    }

    /// The angles at `ms`, `frame_ms` after the last step (which advances
    /// their swinging), as JA's client turns them each rendered frame.
    /// `motion` reads the torso's `Motion` bolt, a pose's work.
    fn steer(&mut self, rig: &Rig, at: &Steered, ms: f64, frame_ms: f32, motion: bool) {
        let (Some((legs, _)), Some((torso, _))) = (self.legs, self.torso) else {
            return;
        };
        // A held block's guard over walking legs counts as the torso's own
        // sequence, so the spine is corrected as JA's client corrects it
        // while the legs and torso play different sequences. The guard's
        // `Motion` bone does not follow the walk, so the correction is how
        // far the walk turns the hips (the line between the hip joints)
        // from where the guard's own frame has them. The chest then stands
        // to the hips as the guard has it standing.
        let names = match &self.shown {
            Some((_, [legs, torso])) if self.guard_walks => [legs.as_str(), torso.as_str()],
            _ => [legs.name(), torso.name()],
        };
        let hips = self
            .guard_walks
            .then(|| Some((self.g2.bone("rfemurYZ")?, self.g2.bone("lfemurYZ")?)))
            .flatten();
        let motion = match (self.bones.motion, hips) {
            (_, Some(hips)) if motion => {
                let pose = self.g2.pose(ms as f32);
                let guard = (self.bones.torso)
                    .and_then(|torso| self.g2.frame_at(torso, ms as f32))
                    .map_or(0.0, |frame| {
                        self.g2.line_yaw(&self.g2.frame_pose(frame), hips)
                    });
                let walk = self.g2.line_yaw(&pose, hips);
                [0.0, angles::wrap_180(walk - guard), 0.0]
            }
            // A shot turns the body further than the pose before it (the
            // pair's shot 16 degrees further than its ready pose), and the
            // spine is turned back against it. Raised guns are held by the
            // aim, not by the shot's pose, so that only twisted the chest
            // away from the aim and the arms crossed in front of it. While
            // a shot plays, the correction stays as it was before the shot,
            // as far as the guns are raised.
            (Some(bone), _) if motion && names[0] != names[1] => {
                let now = self
                    .g2
                    .bolt_angles_at(ms as f32, bone)
                    .map(angles::wrap_180);
                match self.raised.filter(|raised| raised.in_shot) {
                    Some(raised) => {
                        let held = raised.share(ms);
                        let kept = self.unshot_motion;
                        std::array::from_fn(|i| now[i] + angles::wrap_180(kept[i] - now[i]) * held)
                    }
                    None => {
                        self.unshot_motion = now;
                        now
                    }
                }
            }
            _ => [0.0; 3],
        };
        let moment = angles::Moment {
            steer: angles::Steer {
                view: at.view,
                velocity: at.state.velocity,
                move_dir: at.state.push_dir,
                on_ground: at.state.ground.is_some(),
                look: None,
            },
            legs: names[0],
            torso: names[1],
            // With the gun away the torso stands as the legs do, and is
            // ready so.
            ready: if self.away { torso.name() } else { self.ready },
            dead: !at.alive,
            quirks: rig.quirks,
            motion,
        };
        self.turned = Some(angles::player_angles(
            &mut self.look,
            &moment,
            ms as f32,
            frame_ms,
        ));
    }

    /// How much its gripping hands move to put the drawn blades where the
    /// sim's are (`Reach::share`) at `ms`: all while its saber move cuts
    /// (`cuts`) or it is in a saber lock (`locked`), eased over
    /// `REACH_EASE_S`; `STANCE_REACH` while it stands in one of JA's held
    /// stances (`holding`) or, under the duel rules, its torso plays a
    /// stance set's sequence or a parry (`guarding`), eased in over
    /// `STANCE_EASE_S`;
    /// none otherwise (a start, a return, a transition, a flip, a run:
    /// nothing is cut, and JA's arm is the truth). How far the blades turn
    /// the sim's way is `turn_share`'s.
    fn reach_share(&mut self, ms: f64) -> f32 {
        let (target, ease) = match (self.cuts || self.locked, self.holding || self.guarding) {
            (true, _) => (1.0, REACH_EASE_S),
            (false, true) => (STANCE_REACH, STANCE_EASE_S),
            (false, false) => (0.0, REACH_EASE_S),
        };
        eased(&mut self.reach, (target, ease), ms)
    }

    /// How much of its torso's pose at `ms` is a duel stance's (0 to 1).
    /// The pose blends to or from a duel stance's sequence at an even pace
    /// (`adopt`), and the share follows that blend from what it was when
    /// the blend began (`duel_from`). Under the duel rules a hilt turns in
    /// the fist by this share (`Retargeter::pose`), because a Movie Duels
    /// stance may hold the saber in a reverse grip. JA's own sequences
    /// twirl the hilt in the hand too, and there the hand keeps turning
    /// with the hilt.
    fn duel_share(&self, ms: f64) -> f32 {
        let (was, from, length) = self.duel_from;
        let wanted = if self.duel_shown[1] { 1.0 } else { 0.0 };
        let blended = if length > 0.0 {
            ((ms as f32 - from) / length).clamp(0.0, 1.0)
        } else {
            1.0
        };
        was + (wanted - was) * blended
    }

    /// How much its gripping hands turn the drawn blades the sim's way
    /// (`Reach::turn`) at `ms` under the duel rules. During an attack's
    /// lead-in (a start or a transition, `lead_ms` of it left) the rest of
    /// the turn is spread evenly over the rest of the lead-in, so it is
    /// whole as the cut begins: the drawn blade is where the sim's cuts from
    /// the cut's first frame. In contact with no lead-in (a block, a bolt
    /// deflection, a saber lock, an attack with no start) they turn all the
    /// way, eased in over `CONTACT_EASE_S`. While the torso plays a stance
    /// set's sequence or a parry (`guarding`) they turn all the way too,
    /// eased in over `STANCE_EASE_S`. Otherwise the turn eases away
    /// over `REACH_EASE_S` and the drawn pose keeps its own turn.
    fn turn_share(&mut self, (contact, lead_ms): (bool, Option<f32>), ms: f64) -> f32 {
        if let Some(left) = lead_ms {
            let (turn, was) = self.turn;
            let seconds = was.map_or(1.0, |was| ((ms - was) / 1000.0).max(0.0) as f32);
            let left = left / 1000.0;
            let turn = if left <= seconds {
                1.0
            } else {
                turn + (1.0 - turn) * (seconds / left)
            };
            self.turn = (turn, Some(ms));
            return turn;
        }
        let (target, ease) = if contact {
            (1.0, CONTACT_EASE_S)
        } else if self.guarding {
            (1.0, STANCE_EASE_S)
        } else {
            (0.0, REACH_EASE_S)
        };
        eased(&mut self.turn, (target, ease), ms)
    }

    /// Its hand grips a blade as last posed.
    pub fn blade(&self) -> bool {
        self.blade
    }

    /// It holds a gun that shoots up before the eyes it is looked through,
    /// as last posed (`gun_aim`).
    pub fn gun(&self) -> bool {
        self.gunned
    }

    /// The names of the sequences its legs and torso play, as last steered
    /// from the sim's skeleton: a part that plays another sequence than its
    /// animation's own is named by `StanceSets::name_of`. None while it is
    /// not steered that way (dead, or drawn the cgame's way).
    pub fn shown_parts(&self) -> Option<[&str; 2]> {
        self.shown
            .as_ref()
            .map(|(_, [legs, torso])| [legs.as_str(), torso.as_str()])
    }

    /// A part played another sequence than its animation's own at the last
    /// step (`Shown::plays`).
    pub fn swapped(&self) -> bool {
        self.swapped
    }

    /// Its saber move cuts at the last step (`reach_share`).
    pub fn cuts(&self) -> bool {
        self.cuts
    }

    /// Where each of JA's bones `names` (any case) is in the JA pose at
    /// `ms` (model space, metres), for the bones the skeleton has.
    pub fn ja_points<'n>(&self, ms: f64, names: &[&'n str]) -> Vec<(&'n str, Vec3)> {
        let pose = self.pose(ms);
        names
            .iter()
            .filter_map(|&name| Some((name, self.g2.bone_point(&pose, self.g2.bone(name)?))))
            .collect()
    }

    /// When its snapshots first said it was dead (sim ms).
    pub fn died(&self) -> Option<i64> {
        self.died
    }

    /// The legs' yaw (degrees): the model faces it.
    pub fn yaw(&self) -> Option<f32> {
        self.turned.as_ref().map(|turned| turned.legs_yaw)
    }

    /// Where `bolt` (JA's model space at its base pose) is in the JA pose
    /// at `ms` (model space, metres).
    pub fn bolt(&self, ms: f64, bolt: &asset_ja::Bolt) -> Mat4 {
        Self::bolted(&self.g2, &self.pose(ms), bolt)
    }

    fn bolted(g2: &G2, pose: &[Local], bolt: &asset_ja::Bolt) -> Mat4 {
        let (rotation, translation) = g2.bone_final(pose, bolt.bone);
        Mat4::from_rotation_translation(rotation, translation) * crate::scene::to_mat4(&bolt.matrix)
    }

    /// The JA pose at `ms`, turned as the cgame turns it: the spine and
    /// neck by their angles, the whole model to the legs' yaw.
    pub fn pose(&self, ms: f64) -> Vec<Local> {
        self.pose_facing(ms, true)
    }

    /// How far (JA's model space, metres) the legs' pose at `ms` holds the
    /// hips below where the torso's own sequence has them: the height of
    /// the joint the torso turns on (`lower_lumbar`) in the whole frame the
    /// torso shows, less its height as posed, and at most `SLOPE_CROUCH_M`.
    ///
    /// Standing still on a slope, the legs play one of JA's slope stances
    /// (`LEGS_LEFTUP2` and the like) under the torso's stand. JA's box
    /// rests on a slope with its uphill edge. Each of its slope stances
    /// lowers the hips by as much as one foot stands higher than the other,
    /// 4 units for each of its five levels, so the downhill foot reaches
    /// the floor below the box. The drawn body is lowered for the slope as
    /// well (`ground_lean::on_slope`, `foot_plant`), so a body that stands
    /// still on a slope squats. On a 25° slope the hips of a body with a
    /// lightsaber stand 0.21 m lower than its stance has them on level
    /// ground, and on a 38° slope 0.47 m lower. The eye goes down with them
    /// (`first_person::Looking::under`).
    fn slope_crouch(&self, ja: &[Local], ms: f64) -> f32 {
        let Some(lumbar) = self.bones.torso else {
            return 0.0;
        };
        let Some(frame) = self.g2.frame_at(lumbar, ms as f32) else {
            return 0.0;
        };
        let own = self.g2.frame_bone_point(frame, lumbar).z;
        let now = self.g2.bone_point(ja, lumbar).z;
        (own - now).clamp(0.0, SLOPE_CROUCH_M)
    }

    /// `pose`, the whole model turned to the legs' yaw only if `facing`.
    fn pose_facing(&self, ms: f64, facing: bool) -> Vec<Local> {
        let g2 = &self.g2;
        // Drawn before the get-up's blend begins (between steps), the body
        // shows where the blend starts, the lying pose: the get-up's own
        // first frame, unblended, would take the turn below as well.
        let from = self.rising.and_then(|rising| rising.legs_from_ms);
        let mut pose = g2.pose(from.map_or(ms as f32, |from| from.max(ms as f32)));
        // A dodge roll to a side is drawn as a dive (`dive`): JA's forward
        // roll, with the whole body turned toward the side below. A roll
        // along a diagonal is the sim's forward roll already, and only
        // turns.
        if let (Some((through, _, true)), Some((first, count))) = (self.dive(ms), self.dive_frames)
        {
            let weight = dive_weight(through);
            if weight > 0.0 {
                let last = (first + count - 1) as f32;
                let at = (first as f32 + through * (count - 1) as f32).min(last);
                let low = at.floor();
                let (a, b) = (g2.frame_pose(low), g2.frame_pose((low + 1.0).min(last)));
                for (bone, local) in pose.iter_mut().enumerate() {
                    let dived = g2.mix(bone, a[bone], b[bone], at - low);
                    *local = g2.mix(bone, *local, dived, weight);
                }
            }
        }
        let spine = self.aim_pose(&mut pose, ms);
        if let Some(turned) = &self.turned {
            for (index, &(name, angles)) in turned.bones.iter().enumerate() {
                let bone = match self.look_bones.get(index) {
                    Some(&(looked, bone)) if looked == name => bone,
                    _ => g2.bone(name),
                };
                if let Some(bone) = bone {
                    g2.turn(&mut pose, bone, angles);
                }
            }
        }
        for (bone, turn) in spine {
            g2.turn_in_model(&mut pose, bone, turn);
        }
        if let Some(turned) = &self.turned
            && let Some(root) = self.bones.root.filter(|_| facing)
        {
            // A get-up turned to start where the death left the body,
            // once its legs have taken it up (`adopt`).
            let turn = self.body_turn(ms);
            let yaw = Quat::from_rotation_z((turned.legs_yaw + turn).to_radians());
            pose[root] = (yaw * pose[root].0, yaw * pose[root].1);
        }
        pose
    }

    /// The dive that a dodge roll is drawn as at `ms` on a body seen from
    /// outside: how far through the roll the body is (0 to 1), how far the
    /// dive turns the body (game degrees, to the left above 0), and whether
    /// the roll's own pose gives way to JA's forward roll. None while its
    /// legs play no such roll, for the body looked through, and for a roll
    /// straight ahead, which needs no turn.
    ///
    /// JA's rolls to the side (`BOTH_ROLL_L`, `BOTH_ROLL_R`) tip the body
    /// over sideways with its chest toward the camera. They are drawn as a
    /// dive instead. The body turns toward the way it rolls, dives head
    /// first and rolls over its shoulder, and turns back to where it looked
    /// as it stands up. The dive is JA's forward roll (`BOTH_ROLL_F`),
    /// played over the same time as the roll (`dive_frames`).
    ///
    /// The body turns toward the way the roll really travels (`roll_way`),
    /// so a roll along a diagonal is a dive along that diagonal. The sim
    /// plays its forward roll for any roll with some forward in it. Without
    /// the turn, a diagonal roll would be drawn facing straight ahead while
    /// the body slid off to the side.
    ///
    /// The sim still plays its own roll, so the roll goes as far and takes
    /// as long as before, and every machine in a game agrees on it. A roll
    /// backward is drawn as before. The body looked through its own eyes
    /// keeps the sim's roll, because its camera rides its head.
    fn dive(&self, ms: f64) -> Option<(f32, f32, bool)> {
        if self.looked {
            return None;
        }
        let legs = self.adopted[0]?;
        let (turn, swapped) = match legs.anim {
            Anim::BOTH_ROLL_L => (self.roll_way.unwrap_or(90.0).clamp(45.0, 135.0), true),
            Anim::BOTH_ROLL_R => (self.roll_way.unwrap_or(-90.0).clamp(-135.0, -45.0), true),
            Anim::BOTH_ROLL_F => {
                let raw = self.roll_way?.clamp(-80.0, 80.0);
                let ramp = crate::fp_hands::smoothstep(DIVE_RAMP_DEG.0, DIVE_RAMP_DEG.1, raw.abs());
                let turn = raw * ramp;
                if turn.abs() <= 1e-3 {
                    return None;
                }
                (turn, false)
            }
            _ => return None,
        };
        let playback = legs.playback;
        let length = (playback.end_frame - playback.start_frame) as f32;
        if length <= 0.0 {
            return None;
        }
        let through = (playback.frame_at(ms as i64) - playback.start_frame as f32) / length;
        (through.is_finite()).then(|| (through.clamp(0.0, 1.0), turn, swapped))
    }

    /// How far a dive turns the body at `ms` (game degrees, added to
    /// `legs_yaw`): toward the way it rolls as the dive begins, and back as
    /// the body stands up (`DIVE_TURN_IN`, `DIVE_TURN_BACK`).
    fn dive_turn(&self, ms: f64) -> f32 {
        self.dive(ms).map_or(0.0, |(through, turn, _)| {
            let ease = crate::fp_hands::smoothstep;
            let turned = ease(0.0, DIVE_TURN_IN, through)
                * (1.0 - ease(DIVE_TURN_BACK.0, DIVE_TURN_BACK.1, through));
            turn * turned
        })
    }

    /// Notes which way a dodge roll travels, for its dive (`dive`): the
    /// angle from the way the body faces (`faces`, game degrees) to the way
    /// it moves across the floor, to the left above 0. It is taken while
    /// the roll moves fast enough to tell (`DIVE_LEAST_SPEED`) and kept as
    /// the roll slows down, until the roll ends.
    fn note_roll(&mut self, at: &Blended, faces: f32) {
        let rolls = matches!(
            at.state.legs.anim,
            Anim::BOTH_ROLL_F | Anim::BOTH_ROLL_L | Anim::BOTH_ROLL_R
        );
        if !rolls {
            self.roll_way = None;
            return;
        }
        let [x, y, _] = at.state.velocity;
        if x.hypot(y) >= DIVE_LEAST_SPEED {
            let heading = y.atan2(x).to_degrees();
            self.roll_way = Some((heading - faces + 180.0).rem_euclid(360.0) - 180.0);
        }
    }

    /// The turn (game degrees) added to `legs_yaw`: a get-up's and a dive's.
    fn body_turn(&self, ms: f64) -> f32 {
        self.rising_turn(ms) + self.dive_turn(ms)
    }

    /// Get-up turn (game degrees) added to `legs_yaw` while rising from a fall.
    fn rising_turn(&self, ms: f64) -> f32 {
        self.rising
            .filter(|rising| rising.legs_from_ms.is_some())
            .zip(self.rose)
            .map_or(0.0, |(rising, rose)| {
                rising.turn_at((ms - rose as f64) as f32)
            })
    }

    /// Holds a gun of KOTOR wield number `wield` (`stance::wield`), as the
    /// cast sets it from the character's sheet.
    #[cfg(feature = "probes")]
    pub(crate) fn hold_gun(&mut self, wield: u8) {
        self.breath.wield = wield;
    }

    /// The largest angle (radians) by which one torso bone jumped at the
    /// guns' last change of state, the jump that dies away (`Faded`), and
    /// that bone (its number in the skeleton). Zero, on bone 0, when no jump
    /// has needed to die away.
    #[cfg(feature = "probes")]
    pub(crate) fn faded_jump(&self) -> (f32, usize) {
        self.faded.as_ref().map_or((0.0, 0), |faded| {
            (self.upper.iter().zip(faded.before.iter().zip(&faded.after)))
                .map(|(&bone, (before, after))| (before.0.angle_between(after.0), bone))
                .fold(
                    (0.0, 0),
                    |most, jump| if jump.0 > most.0 { jump } else { most },
                )
        })
    }

    /// How far its guns are raised at `ms`, from 0 at the hip to 1 before
    /// the eyes: the share by which `aim_pose` adds the wield's
    /// corrections. A player's follows the sim's raise, and another
    /// character's is timed (`Raised::share`).
    pub(crate) fn raise_share(&self, ms: f64) -> f32 {
        self.raised.map_or(0.0, |raised| raised.share(ms))
    }

    /// How far its guns are raised at `ms`, eased once. The sim's level is
    /// eased already (`aim_pose::lift`). A timed raise runs evenly, so it is
    /// eased here.
    fn raise_eased(&self, ms: f64) -> f32 {
        match self.raised {
            Some(raised) if raised.level.is_some() => raised.share(ms),
            Some(raised) => aim_pose::eased(raised.share(ms)),
            None => 0.0,
        }
    }

    /// How far the gun of a body looked through its own eyes is raised to
    /// the eye, as its hold follows the raise (`fp_hands::Carry::sighted`).
    /// It is 0 for a gun that is pulled in rather than raised. The eye
    /// follows the less of the head's sway the further it is raised
    /// (`first_person`).
    pub(crate) fn sighted(&self) -> f32 {
        self.carry.sighted()
    }

    /// How far its guns are raised at `ms` by a special shot rather than by
    /// [Aim] (`aim_pose::Lift::Timed`), from 0 to 1. It is 0 while [Aim]
    /// holds them up, since the sim's raise then says how far up they are.
    /// The view through a player's eyes narrows by it as [Aim] narrows it
    /// (`play_view`).
    pub(crate) fn special_raise(&self, ms: f64) -> f32 {
        self.raised
            .filter(|raised| raised.level.is_none())
            .map_or(0.0, |raised| raised.share(ms))
    }

    /// Whether it stands in one of JA's held stances or fires from one, so
    /// that it breathes while it stands still (`stance::holding`).
    #[cfg(feature = "probes")]
    pub(crate) fn holding(&self) -> bool {
        self.holding
    }

    /// How far (radians) its head leans toward the gun side at `ms`: the
    /// wield's lean (`aim_pose::head_tilt_deg`) by how far up the guns are,
    /// so it comes in with the raise and goes with the let-down.
    fn head_tilt(&self, ms: f64) -> f32 {
        let share = self.raised.map_or(0.0, |raised| raised.share(ms));
        let wield = aim_pose::wield_of(self.breath.wield);
        (aim_pose::head_tilt_deg(wield) * share).to_radians()
    }

    /// Its guns held up in `pose` at `ms` (`raise`): held at the sim's
    /// level, the torso's bones mixed from the sim's pose toward the held
    /// frame by it, except while a shot plays; then the wield's corrections
    /// (`aim_pose::corrections`) added by how far up the guns are. Last,
    /// what is left of the torso's jump at the guns' last change of state
    /// is added (`Faded`).
    ///
    /// A correction of a bone the look turns too (`LOOK_BONES`, the chest)
    /// is not made here. It is returned as a turn of the model's space
    /// (`G2::model_turn`), to be made after the look (`G2::turn_in_model`).
    /// The look bends the spine down as the view looks down. Made before
    /// that, the chest's turn toward the aim would be bent with the spine,
    /// and with the camera looking down it swung a pair of pistols' arms
    /// across each other.
    fn aim_pose(&self, pose: &mut [Local], ms: f64) -> Vec<(usize, Quat)> {
        let g2 = &self.g2;
        let mut spine = Vec::new();
        if let Some(raised) = self.raised {
            if let Some(level) = raised.level.filter(|_| !raised.in_shot) {
                let held = g2.frame_pose(raised.frame as f32);
                for &bone in &self.upper {
                    pose[bone] = g2.mix(bone, pose[bone], held[bone], level.min(1.0));
                }
            }
            let share = raised.share(ms);
            if share > 0.0 {
                let wield = aim_pose::wield_of(self.breath.wield);
                for &(name, angles) in aim_pose::corrections(wield) {
                    let Some(bone) = g2.bone(name) else {
                        continue;
                    };
                    let angles = angles.map(|angle| angle * share);
                    if LOOK_BONES.contains(&name) {
                        spine.push((bone, g2.model_turn(pose, bone, angles)));
                    } else {
                        g2.turn(pose, bone, angles);
                    }
                }
            }
        }
        if let Some(faded) = &self.faded {
            let t = ((ms - faded.ms as f64) / f64::from(RAISE_MS)).clamp(0.0, 1.0) as f32;
            // What is left of the jump, by smoothstep: no speed at either end.
            let left = 1.0 - t * t * (3.0 - 2.0 * t);
            let jumps = faded.before.iter().zip(&faded.after);
            for (&bone, (&before, &after)) in self.upper.iter().zip(jumps) {
                pose[bone] = g2.offset(bone, pose[bone], (before, after), left);
            }
        }
        spine
    }

    /// After the guns' state changed at `ms`: if the torso now shows a
    /// pose apart from `before`, the one shown just before, the jump dies
    /// away from then (`Faded`). A jump still dying away is in `before`.
    fn fade_from(&mut self, before: Vec<Local>, ms: u64) {
        let fading = self.faded.take();
        let after = self.upper_pose(ms);
        let jumps =
            (before.iter().zip(&after)).any(|(was, now)| was.0.angle_between(now.0) > FADE_FROM);
        self.faded = if jumps {
            Some(Faded { before, after, ms })
        } else {
            fading
        };
    }

    /// The torso's bones (`upper`, in order) as `aim_pose` leaves them at
    /// `ms`, before they are turned to the look.
    fn upper_pose(&self, ms: u64) -> Vec<Local> {
        let mut pose = self.g2.pose(ms as f32);
        for (bone, turn) in self.aim_pose(&mut pose, ms as f64) {
            self.g2.turn_in_model(&mut pose, bone, turn);
        }
        self.upper.iter().map(|&bone| pose[bone]).collect()
    }
}

/// The KOTOR clips a creature plays, bound to its nodes (by `PAUSE`,
/// `WALK`, `RUN`, `DIE`, `DEAD`, `GETUP`), the one it showed last and how
/// far in, and the one it left, fading out (where it stopped, and when,
/// sim ms); its clips for scripts' animations and what it shows of them
/// (`acting`) and of its grenade throws; the metres its walk and run cycles cover and how far into
/// each it is, as of when (sim ms); its nodes' parents and rest
/// (`rest_of`); how it leans with the floor, if it does (`ground_lean`);
/// whether it is a creature model (`CreatureClips::creature`).
struct Clips {
    clips: [Option<Animator>; 6],
    creature: bool,
    shown: Option<(usize, f32)>,
    fading: Option<(usize, f32, f64)>,
    acted: acting::Bound,
    shows: acting::Shows,
    flinch: acting::Flinch,
    attack: acting::Attack,
    throw: acting::Throw,
    strides: [f32; 2],
    cycles: [f32; 2],
    cycled_ms: Option<f64>,
    rest: Vec<(Option<usize>, Vec3, Quat)>,
    /// The nodes left as the last clip put them (`held_nodes`).
    held: Vec<bool>,
    /// The nodes its death clips throw out of sight
    /// (`ragdolls::thrown_nodes`).
    thrown: Vec<bool>,
    lean: Option<Lean>,
    /// How far down into its crouch it is (0 to 1), and when (sim ms) that
    /// was last eased (`acting::CROUCH`).
    kneel: f32,
    kneel_ms: Option<f64>,
}

const PAUSE: usize = 0;
const WALK: usize = 1;
const RUN: usize = 2;
const DIE: usize = 3;
const DEAD: usize = 4;
const GETUP: usize = 5;
/// Past the clips above, the ready stance of wield number `n` at `READY_AT`
/// + `n` (`acting::READY` + `n` among its scripted clips).
const READY_AT: usize = 6;
/// Past the ready stances, its walk with a rifle held up at `RIFLE_AT` and
/// its run at the next (`acting::RIFLE_GAIT` among its scripted clips).
const RIFLE_AT: usize = READY_AT + 100;
/// Past those, its crouch at `CROUCH_AT` and its crouched walk at the next
/// (`acting::CROUCH` among its scripted clips).
const CROUCH_AT: usize = RIFLE_AT + 100;
/// How long a body on its own clips takes to go down into its crouch, or
/// to stand up out of it (ms).
const KNEEL_MS: f64 = 250.0;

/// How a body is posed.
enum Look {
    /// JA's animations retargeted onto a KOTOR body; by weapon slot, the
    /// rig that grips the slot's blade while it is out.
    /// `acted`: its KOTOR clips for scripts' animations, and what it shows
    /// of them (`acting`), of its grenade throws and of its stun baton's
    /// swings; a player's body its own clips out of a fight (`gait`).
    Retargeted {
        rig: Arc<BodyRig>,
        gripped: [Option<Arc<BodyRig>>; 2],
        acted: acting::Bound,
        shows: Box<acting::Shows>,
        throw: acting::Throw,
        baton: acting::BatonSwings,
        unarmed: Box<acting::UnarmedSwings>,
        draw: Box<acting::Once>,
        flinch: Box<acting::Flinch>,
        gait: Option<Box<crate::gait::Gait>>,
    },
    /// JA's own model (`--body ja`): its node `i + 1` is GLA bone `i`.
    Ja,
    /// A KOTOR creature's own clips.
    Clips(Box<Clips>),
}

impl Look {
    fn retargeted(rig: Arc<BodyRig>, acted: acting::Bound) -> Look {
        Look::Retargeted {
            rig,
            gripped: [None, None],
            acted,
            shows: Box::default(),
            throw: acting::Throw::default(),
            baton: acting::BatonSwings::default(),
            unarmed: Box::default(),
            draw: Box::default(),
            flinch: Box::default(),
            gait: None,
        }
    }
}

/// Where a body's `camerahook` comes from.
#[derive(Clone, Copy)]
enum CameraHook {
    /// The body model's own node (stays at standing height on the body root).
    Own(Entity),
    /// The hung head's node, paired with its rest-pose position in the body
    /// root's space so dialog framing does not shake with head animations.
    Hung { node: Entity, rest: Vec3 },
}

/// The feet of a body that a mod describes (`creature_file`), found on its
/// model.
struct Steps {
    file: Arc<crate::creature_file::CreatureFile>,
    feet: Vec<StepBone>,
    /// How deep it sinks into soft sand when it walks: the mean of its feet.
    sinks_m: f32,
}

struct StepBone {
    /// Its `[[foot]]` table.
    table: usize,
    /// The nodes from the model's top down to the bone.
    chain: Vec<usize>,
    /// The bone's turn at rest, in the model's space.
    rest: Quat,
}

impl Steps {
    fn of(ir: &ModelIr, file: &Arc<crate::creature_file::CreatureFile>) -> Steps {
        let rest = rest_of(ir);
        let mut feet = Vec::new();
        for (table, foot) in file.feet.iter().enumerate() {
            for bone in &foot.bones {
                let Some(at) = ir
                    .nodes
                    .iter()
                    .position(|n| n.name.eq_ignore_ascii_case(bone))
                else {
                    warn!("creature: {} has no bone `{bone}`", ir.name);
                    continue;
                };
                let mut chain = vec![at];
                while let Some(Some(parent)) = rest.get(chain[chain.len() - 1]).map(|r| r.0) {
                    chain.push(parent);
                }
                chain.reverse();
                let turn = chain
                    .iter()
                    .fold(Quat::IDENTITY, |turn, &n| turn * rest[n].2);
                feet.push(StepBone {
                    table,
                    chain,
                    rest: turn,
                });
            }
        }
        let walk = crate::creature_file::Step::Walk;
        let depths = file.feet.iter().map(|foot| file.depth_m(foot, walk));
        Steps {
            file: file.clone(),
            feet,
            sinks_m: depths.sum::<f32>() / file.feet.len().max(1) as f32,
        }
    }

    /// Where each foot is in game space and which way it points, as the body
    /// is posed now.
    fn feet<T: Transforms>(
        &self,
        root: Entity,
        nodes: &[Entity],
        transforms: &T,
    ) -> Option<Vec<(usize, Vec3, Vec2)>> {
        let body = *transforms.read(root)?;
        let ahead = (body.rotation * Vec3::Y).truncate().try_normalize()?;
        (self.feet.iter())
            .map(|bone| {
                let foot = &self.file.feet[bone.table];
                let posed = bone.chain.iter().try_fold(body, |above, &n| {
                    Some(above.mul_transform(*transforms.read(*nodes.get(n)?)?))
                })?;
                let way = if foot.with_body {
                    ahead
                } else {
                    (posed.rotation * bone.rest.inverse() * Vec3::Y)
                        .truncate()
                        .try_normalize()
                        .unwrap_or(ahead)
                };
                let way = Vec2::from_angle(foot.turn_deg.to_radians()).rotate(way);
                let off = ahead * foot.offset_m.y - ahead.perp() * foot.offset_m.x;
                Some((bone.table, posed.translation + off.extend(0.0), way))
            })
            .collect()
    }
}

/// A character's body in the scene: its model's root and node entities,
/// how it is posed, and the ragdoll it falls as (`ragdolls`).
struct Body {
    /// Its described feet (`creature_file`), when a mod describes its model.
    steps: Option<Arc<Steps>>,
    root: Entity,
    nodes: Vec<Entity>,
    look: Look,
    doll: Option<Arc<Doll>>,
    /// Whether it has fallen as a ragdoll (`at_rest`).
    fell: bool,
    /// Its `camerahook` node, its model's else the head's hung on it:
    /// where the dialog camera finds its head (`play_view::head_point`);
    /// without one, `talk_height`.
    camera: Option<CameraHook>,
    /// The yaw this body faces in game degrees (from +X, matching the root's
    /// `yaw - FRAC_PI_2` KOTOR model rotation), updated each frame as posed.
    facing: Option<f32>,
    /// Its own model's `rbullet` and `lbullet` nodes: where a creature with
    /// a built-in gun (a mining droid's lasers, T3-M4's) fires from with
    /// its right and left hand. Both games' executables fire a shot from
    /// the body's node when the model has one, before the held weapon's
    /// `bullethook`.
    bullets: [Option<Entity>; 2],
    height: Option<f32>,
    /// How far a droid's or a beast's model goes behind and ahead of its
    /// middle (metres), for the sand it lies on (`AreaGround::lay`). None of
    /// it for a humanoid, which stands on its feet.
    reach: [f32; 2],
    /// Where the dialog camera aims at it when it has no `camerahook`, over
    /// its soles (metres; `talk_height`).
    talk_height: Option<f32>,
    /// Its head hit location's node, and how far its model's top stands over
    /// it at rest (metres), where it has both.
    head_node: Option<Entity>,
    head_rise: Option<f32>,
    /// The node of its model each hit location's flinch turns (the first of
    /// the location's `Spot::nodes` it has), and its upper torso's.
    flinch_nodes: ([Option<usize>; LOCATIONS], Option<usize>),
    /// Its model's index among the scene's models.
    model: usize,
    /// The bone its head turns by in a conversation (`head_bone`).
    head: Option<HeadBone>,
    /// How far (degrees) its head turns up or down (`appearance.2da`'s
    /// `head_arc_v`), where its row gives it (`head_look::PITCH_ARC_DEG`
    /// else).
    head_arc_v: Option<f32>,
    /// Its legs, planted on the floor under them (`foot_plant`): a
    /// humanoid's, and a biped creature's that does not lean with the floor.
    legs: Option<crate::foot_plant::Legs>,
    /// Its hung head's face, posed by its clips (`face`).
    face: Option<crate::face::Face>,
    /// For a body whose emitters or lights its clips key (`own_fx`), the
    /// KOTOR clips it was posed in last, how far into each (seconds) and
    /// each one's weight over those before it: a
    /// droid's or beast's own and a script's over it, a humanoid's
    /// scripted and gait clips; empty when it was not posed.
    playing: Option<Vec<(Arc<AnimationIr>, f32, f32)>>,
    /// Its robes and capes, where the solver moves them (`loose_parts`).
    loose: Option<crate::loose_parts::Wearer>,
    /// The KOTOR clips its gait and its paired combat exchange drew over it
    /// last, by name, each with its weight (`Cast::drawn_clips`).
    drawn: Vec<(String, f32)>,
    /// Its appearance turns off the injured clips (`appearance.2da`'s
    /// `DisableInjuredAnim`), as for Darth Malak.
    injured_anim_off: bool,
}

/// A character's body as drawn (`Cast::drawn_body`).
pub struct DrawnBody<'a> {
    pub root: Entity,
    pub yaw: Option<f32>,
    pub kotor: Option<(usize, &'a [Entity])>,
}

/// A drawn character: its body and its animation state (its weapons are
/// in `Holdings`); while it is drawn in a disguise's body, its own, hidden.
struct Member {
    body: Body,
    figure: Figure,
    own: Option<Body>,
    /// The disguise's body that it had before a step through a doorway, until it
    /// has the one in this scene.
    disguised_before: Option<Body>,
    /// The events its KOTOR clip passed since they were taken (`heard`).
    heard: Vec<crate::clip_events::Heard>,
    /// As its snapshots last had it while dead: a body the sim has taken
    /// away goes on playing its death from there (`playing_death`).
    gone: Option<Blended>,
    /// The floor last found under it (`ground_lean::floor_under`), and from
    /// where (its middle and soles): a body standing still finds the same
    /// floor without tracing for it again.
    floor: Option<((Vec3, Vec3), Option<Floor>)>,
    /// Where its drawn face stood last frame relative to its soles: where
    /// characters looking or glancing at it aim.
    last_head_offset: Option<Vec3>,
}

impl Body {
    /// How high (metres over its soles) its head stands at rest: its head
    /// hit location's node, else near its model's top.
    fn head_height(&self) -> Option<f32> {
        let height = self.height?;
        Some(
            self.head_rise
                .map_or(height * head_look::HEAD_SHARE, |rise| height - rise),
        )
    }
}

/// How long (sim ms) somebody without a body in the scene after a step through a
/// doorway can still go on where they were in the scene before.
const BEFORE_KEPT_MS: u64 = 3_000;

/// How far `way` turns a place on the floor, in degrees to the left.
pub fn yaw_of(way: sim::RigidXform) -> f32 {
    if !way.turns() {
        return 0.0;
    }
    let [x, y, _] = way.turn([1.0, 0.0, 0.0]);
    y.atan2(x).to_degrees()
}

/// The turn of `way`.
fn turn_of(way: sim::RigidXform) -> Quat {
    Quat::from_array(way.rotation().unit().map(|part| part as f32)).normalize()
}

impl Blended {
    /// The same, seen from another cell. `way` leads there.
    fn move_along(&mut self, way: sim::RigidXform) {
        self.state.rebase(way);
        if let Some(fighter) = &mut self.fighter {
            fighter.rebase(way);
        }
        self.origin = way.apply_units(self.origin);
        self.view[1] += yaw_of(way);
        self.thrown_at = self.thrown_at.map(|at| way.apply_units(at));
    }
}

impl Look {
    /// Goes on where `before` was, the look of a body of the same model in
    /// another scene. This body has the node entities `nodes`.
    fn go_on(&mut self, before: Look, nodes: &Arc<[Entity]>, yaw: f32) {
        match (self, before) {
            (
                Look::Retargeted {
                    shows,
                    throw,
                    baton,
                    unarmed,
                    draw,
                    flinch,
                    gait,
                    ..
                },
                Look::Retargeted {
                    shows: shows_before,
                    throw: throw_before,
                    baton: baton_before,
                    unarmed: unarmed_before,
                    draw: draw_before,
                    flinch: flinch_before,
                    gait: gait_before,
                    ..
                },
            ) => {
                (*shows, *throw, *baton) = (shows_before, throw_before, baton_before);
                (*unarmed, *draw, *flinch) = (unarmed_before, draw_before, flinch_before);
                if let (Some(gait), Some(before)) = (gait, gait_before) {
                    gait.go_on(*before, nodes, yaw);
                }
            }
            (Look::Clips(clips), Look::Clips(before)) => {
                clips.shown = before.shown;
                clips.fading = before.fading;
                clips.shows = before.shows;
                clips.flinch = before.flinch;
                clips.attack = before.attack;
                clips.throw = before.throw;
                clips.cycles = before.cycles;
                clips.cycled_ms = before.cycled_ms;
                clips.lean = before.lean;
                (clips.kneel, clips.kneel_ms) = (before.kneel, before.kneel_ms);
            }
            _ => {}
        }
    }
}

impl Body {
    /// Goes on where `before` was, the body of the same character in another
    /// scene, whose places are turned by `yaw`. Its entities go into `twins`. A
    /// body of another model starts from its standing pose, as after a change of
    /// clothes.
    fn go_on(&mut self, before: Body, (yaw, twins): (f32, &mut Twins)) {
        self.fell = before.fell;
        self.facing = before.facing.map(|facing| facing + yaw);
        twins.pair([before.root], [self.root]);
        if before.nodes.len() != self.nodes.len() {
            return;
        }
        twins.pair(before.nodes.iter().copied(), self.nodes.iter().copied());
        if let (Some(was), Some(is)) = (&before.loose, &self.loose)
            && was.nodes.len() == is.nodes.len()
        {
            twins.pair(was.nodes.iter().copied(), is.nodes.iter().copied());
        }
        if let (Some(before), Some(face)) = (&before.face, &mut self.face) {
            face.go_on(before, twins);
        }
        let nodes: Arc<[Entity]> = Arc::from(self.nodes.as_slice());
        self.look.go_on(before.look, &nodes, yaw);
    }
}

impl Member {
    /// The scene that it is drawn in is left. One in a disguise goes back to its
    /// own body there, and the disguise's waits hidden.
    fn leave_scene(&self, commands: &mut Commands) {
        if let Some(own) = &self.own {
            commands.entity(own.root).try_insert(Visibility::Inherited);
            commands
                .entity(self.body.root)
                .try_insert(Visibility::Hidden);
        }
    }

    /// Everything that it keeps of its place and of where it looks, seen from
    /// another cell. `way` leads there.
    fn move_along(&mut self, way: sim::RigidXform) {
        self.floor = None;
        self.figure.move_along(way);
        if let Some(gone) = &mut self.gone {
            gone.move_along(way);
        }
        if let Some(offset) = &mut self.last_head_offset {
            *offset = Vec3::from_array(way.turn(offset.to_array()));
        }
    }

    /// Goes on where `before` was, the same character in the scene before a step
    /// through a doorway.
    fn go_on(&mut self, before: Member, (yaw, twins): (f32, &mut Twins)) {
        self.figure = before.figure;
        self.heard = before.heard;
        self.gone = before.gone;
        self.last_head_offset = before.last_head_offset;
        let body = match before.own {
            Some(own) => {
                self.disguised_before = Some(before.body);
                own
            }
            None => before.body,
        };
        self.body.go_on(body, (yaw, twins));
    }

    /// Its body's scale against JA's, where JA's clips drive it.
    fn ja_scale(&self) -> Option<f32> {
        match &self.body.look {
            Look::Retargeted { rig, .. } => Some(rig.retargeter.scale()),
            _ => None,
        }
    }

    /// Where its body's nodes a grabber's hand may touch are drawn (world,
    /// metres), as they stand now, with its scale
    /// (`grapple_view::Held`); `None` without them all.
    fn grapple_nodes(
        &self,
        transforms: &Query<&mut Transform>,
    ) -> Option<crate::grapple_view::Held> {
        let Look::Retargeted { rig, .. } = &self.body.look else {
            return None;
        };
        let model = rig.model();
        let mut nodes = [Vec3::ZERO; 6];
        for (at, (_, name)) in nodes.iter_mut().zip(asset_ja::grapple::VICTIM_BONES) {
            let node = model.node_index(name)?;
            *at = drawn_at(
                transforms,
                self.body.root,
                (&self.body.nodes, &rig.rest),
                node,
            )?;
        }
        Some(crate::grapple_view::Held {
            nodes,
            scale: rig.retargeter.scale(),
        })
    }

    /// Whether its death still plays at `ms` (`DEATH_PLAYS_MS` since its
    /// snapshots first had it dead): it is posed whether or not the camera
    /// is near or the sim still has it, so it lies as its death leaves it,
    /// never held in the pose it had when it went.
    fn playing_death(&self, ms: f64) -> bool {
        self.figure
            .died()
            .is_some_and(|died| ms < died as f64 + DEATH_PLAYS_MS)
    }
}

/// How long a death plays out (ms): longer than any dying clip, JA's or
/// KOTOR's, and a ragdoll's fall.
const DEATH_PLAYS_MS: f64 = 10_000.0;

/// How many hit locations there are (`Location` as an index).
pub const LOCATIONS: usize = Location::ALL.len();

/// What the view makes of a hit location (`spot`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spot {
    /// The KOTOR body nodes that stand for it, best first.
    pub nodes: &'static [&'static str],
    /// The ragdoll part a hit there strikes.
    pub struck: &'static str,
    /// The humanoid part a killing cut there takes off, by a coin's two
    /// sides, as JA maps its hit locations to the parts it can cut (its
    /// right hand at the forearm, the ragdoll's hand being the forearm's; a
    /// hit to the chest or back taking the head or the body in half).
    pub cut: [&'static str; 2],
    /// Where on a body fitted without a plan a hit there lands: across its
    /// width from its left (0) to its right (1) and up its height.
    pub landing: [f32; 2],
}

/// Every hit location's `Spot`, in one table.
pub fn spot(location: Location) -> Spot {
    const TORSO: &[&str] = &["torsoupr_g", hooks::TORSO];
    let spot = |nodes, struck, cut: [&'static str; 2], landing| Spot {
        nodes,
        struck,
        cut,
        landing,
    };
    let middle = |struck| spot(TORSO, struck, ["head", "belly"], [0.5, 0.55]);
    let side = |left: bool| match left {
        true => spot(TORSO, "chest", ["upper arm left"; 2], [0.0, 0.75]),
        false => spot(TORSO, "chest", ["upper arm right"; 2], [1.0, 0.75]),
    };
    match location {
        Location::None | Location::Chest | Location::Back => middle("chest"),
        Location::ChestLeft | Location::BackLeft => side(true),
        Location::ChestRight | Location::BackRight => side(false),
        // A body whose head is a model of its own holds it at `headhook`.
        Location::Head => spot(
            &[hooks::HEAD, hooks::HEAD_HOOK],
            "head",
            ["head"; 2],
            [0.5, 1.0],
        ),
        Location::Waist => spot(
            &[hooks::TORSO, hooks::PELVIS],
            "belly",
            ["belly"; 2],
            [0.5, 0.55],
        ),
        Location::ArmLeft => spot(
            &["lforearm_g", "lbicep_g"],
            "upper arm left",
            ["upper arm left"; 2],
            [0.0, 0.75],
        ),
        Location::ArmRight => spot(
            &["rforearm_g", "rbicep_g"],
            "upper arm right",
            ["upper arm right"; 2],
            [1.0, 0.75],
        ),
        Location::HandLeft => spot(
            &["lhand_g", hooks::LEFT_HAND],
            "forearm left",
            ["upper arm left"; 2],
            [0.0, 0.5],
        ),
        Location::HandRight => spot(
            &["rhand_g", hooks::RIGHT_HAND],
            "forearm right",
            ["forearm right"; 2],
            [1.0, 0.5],
        ),
        Location::LegLeft => spot(
            &["lshin_g", "lthigh_g"],
            "thigh left",
            ["thigh left"; 2],
            [0.25, 0.2],
        ),
        Location::LegRight => spot(
            &["rshin_g", "rthigh_g"],
            "thigh right",
            ["thigh right"; 2],
            [0.75, 0.2],
        ),
        Location::FootLeft => spot(&["lfoot_g"], "shin left", ["thigh left"; 2], [0.25, 0.2]),
        Location::FootRight => spot(&["rfoot_g"], "shin right", ["thigh right"; 2], [0.75, 0.2]),
    }
}

/// Where each character's hit locations are on its body: the node standing
/// for each location, or `None` where the body has none (a droid's), by
/// character. The combat effects put a hit there. The second field is the
/// characters whose heads are armour (a droid's, a Sith trooper's helmet),
/// which bolts may burn like the rest of the body.
#[derive(Resource, Default)]
pub struct Hitboxes(
    pub BTreeMap<SimId, [Option<Entity>; LOCATIONS]>,
    pub std::collections::BTreeSet<SimId>,
);

/// Where each character's shots leave its guns as drawn (`Wielded::guns`):
/// each gun model's root and the muzzle in its space (metres), by
/// character and the hand a shot names (a pair's right and left; else the
/// gun out first). The combat effects start its flashes and bolts there.
#[derive(Resource, Default)]
pub struct Guns(pub BTreeMap<SimId, [Option<(Entity, Vec3)>; 2]>);

/// The body model's nodes a shot from the right and the left hand leaves
/// from, when the model has them (`Body::bullets`).
const BULLET_NODES: [&str; 2] = ["rbullet", "lbullet"];

/// Where each hand's shots leave: the body's own node (`own`) where it has
/// one, as both games' executables look there first, else the gun `held`
/// in that hand.
fn muzzles(
    own: [Option<Entity>; 2],
    held: [Option<(Entity, Vec3)>; 2],
) -> [Option<(Entity, Vec3)>; 2] {
    std::array::from_fn(|hand| own[hand].map(|node| (node, Vec3::ZERO)).or(held[hand]))
}

/// The probes of the hand that holds a readied grenade before the eyes
/// (`kjk sim probes --only "grenade hand"`). They check the thumb's flick
/// of the switch, that letting go early flicks it back, that the waiting
/// hand keeps the grenade at its place and does not toss it, that the hand
/// draws back once the grenade is primed, that the hand's speed never
/// jumps through a throw, and that the hand keeps its turn against the
/// view wherever its holder looks.
#[cfg(feature = "probes")]
pub fn grenade_probes() -> sim::probe::Checks {
    use sim::combat::grenades::PRIME_MS;
    use sim::probe::check;
    let tune = crate::fp_tune::get();
    let rest = tune.palm[3];
    // The thumb through the priming, a hundredth at a time.
    let thumbs: Vec<f32> = (0..=100)
        .map(|step| thumb_at(step as f32 / 100.0, rest))
        .collect();
    let at = |share: f32| thumbs[(share * 100.0).round() as usize];
    let steady = thumbs
        .windows(2)
        .all(|pair| (pair[1] - pair[0]).abs() < 0.12);
    let flicked = (at(0.0) - rest).abs() < 1e-4
        && (at(THUMB_PRESSED) - 1.0).abs() < 1e-4
        && (at(THUMB_HELD) - 1.0).abs() < 1e-4
        && (at(1.0) - THUMB_UP).abs() < 1e-4;
    // The button pressed at 1000 ms and let go 100 ms later, before the
    // grenade is primed. A frame every 8 ms.
    let mut prime = 0.0;
    let mut most = 0.0f32;
    let mut back_at = None;
    for frame in 0..40u64 {
        let ms = 1000 + frame * 8;
        let charging = (ms < 1100).then_some(1000);
        prime = prime_share(prime, (charging, false), (8.0, ms as f64));
        most = most.max(prime);
        if charging.is_none() && prime == 0.0 && back_at.is_none() {
            back_at = Some(ms - 1100);
        }
    }
    let early = (most - 96.0 / PRIME_MS.max(1) as f32).abs() < 0.01;
    // The waiting hand over ten seconds, standing still.
    let waiting: Vec<(GrenadeHeld, f32)> = (0..1000)
        .map(|step| {
            grenade_path(
                (None, None, true),
                ([0.0; 2], None),
                (0.0, step as f64 * 10.0),
            )
        })
        .collect();
    let off = |held: &GrenadeHeld, place: [f32; 3]| {
        Vec3::from_array(held.place).distance(Vec3::from_array(place))
    };
    let furthest = (waiting.iter())
        .map(|(held, _)| off(held, tune.grenade))
        .fold(0.0, f32::max);
    let kept = waiting
        .iter()
        .all(|(held, hold)| held.in_hand && *hold == 1.0);
    // The button held from 1000 ms on: the hand at each millisecond.
    let charged = |ms: u64| {
        let prime = ((ms.saturating_sub(1000)) as f32 / PRIME_MS.max(1) as f32).min(1.0);
        grenade_path(
            (Some(1000), None, true),
            ([0.0; 2], None),
            (prime, ms as f64),
        )
        .0
    };
    let [back, out, rise] = GRENADE_WIND_UP;
    let [ahead, aside, down] = tune.grenade;
    let drawn_place = [ahead + back, aside + out, down + rise];
    let priming = charged(1000 + PRIME_MS - 1);
    let drawn = charged(1000 + PRIME_MS + GRENADE_DRAW_MS as u64);
    let full = charged(1000 + PRIME_MS + sim::combat::grenades::CHARGE_MS);
    let draws = off(&priming, tune.grenade) < 0.10
        && off(&drawn, drawn_place) < 0.01
        && off(&full, drawn_place) < 0.035
        && drawn.grip > 0.85
        && drawn.thumb > 0.85;
    // A throw from the drawn-back hand, a millisecond at a time. The speed
    // is in metres a second.
    let whole: f64 = THROW_MS.iter().sum();
    let throw: Vec<(GrenadeHeld, f32)> = (0..whole as u64)
        .map(|since| {
            grenade_path(
                (None, Some(since as f64), true),
                ([0.0; 2], Some(full)),
                (0.0, 5000.0 + since as f64),
            )
        })
        .collect();
    let speeds: Vec<f32> = throw
        .windows(2)
        .map(|pair| off(&pair[1].0, pair[0].0.place) * 1000.0)
        .collect();
    let fastest = speeds.iter().copied().fold(0.0, f32::max);
    let jump = speeds
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).abs())
        .fold(0.0, f32::max);
    let let_go = GRENADE_WHIP_MS as usize;
    let at_release = off(&throw[let_go].0, THROWN_AT.0);
    let empty_until = (THROW_MS[..4].iter().sum::<f64>()) as usize;
    let emptied = throw[..empty_until].iter().all(|(held, _)| !held.in_hand)
        && throw[empty_until + 1..]
            .iter()
            .all(|(held, _)| held.in_hand);
    let turned_over = throw[let_go + THROW_MS[2] as usize - 1].0.tilt < -50.0;
    // With no other grenade readied, the hold is let go by the end.
    let alone = grenade_path(
        (None, Some(whole - 1.0), false),
        ([0.0; 2], Some(full)),
        (0.0, 9000.0),
    )
    .1;
    // Every tilt the hand takes: waiting, priming, drawn back and thrown.
    let held_ms = PRIME_MS + sim::combat::grenades::CHARGE_MS;
    let tilts: Vec<f32> = (waiting.iter().map(|(held, _)| held.tilt))
        .chain((0..=held_ms).map(|ms| charged(1000 + ms).tilt))
        .chain(throw.iter().map(|(held, _)| held.tilt))
        .collect();
    let least = tilts.iter().copied().fold(f32::MAX, f32::min).floor();
    let most_tilt = tilts.iter().copied().fold(f32::MIN, f32::max).ceil();
    // The hand's turn against the view (`asset_ja::rig::basis`, as the aim
    // turns it), with the view pitched `pitch` degrees up and the hand
    // tilted `tilt` degrees. `world` stands the hand upright against the
    // world's up instead.
    let against = |pitch: f32, tilt: f32, world: bool| -> Option<Quat> {
        let (forward, _, up) = collision::trig::angle_vectors([-pitch, 30.0, 0.0]);
        let (forward, up) = (Vec3::from_array(forward), Vec3::from_array(up));
        let (way, upright) = grenade_ways((forward, up), tilt.to_radians());
        let upright = if world { Vec3::Z } else { upright };
        let view = asset_ja::rig::basis(forward, up)?;
        Some(view.inverse() * asset_ja::rig::basis(way, upright)?)
    };
    // The angle between two turns, from the sine of its half. From the
    // cosine of its half, an `f32` cannot tell an angle under 0.06° from
    // none.
    let off_level = |pitch: f32, tilt: f32, world: bool| -> f32 {
        match (against(pitch, tilt, world), against(0.0, tilt, true)) {
            (Some(now), Some(level)) => {
                let between = now * level.inverse();
                (2.0 * between.xyz().length().min(1.0).asin()).to_degrees()
            }
            _ => 180.0,
        }
    };
    let mut strays = 0.0f32;
    let mut tilt = least;
    while tilt <= most_tilt {
        for pitch in -89..=89 {
            strays = strays.max(off_level(pitch as f32, tilt, false));
        }
        tilt += 1.0;
    }
    // Drawn back and looking 60° up, the hand points 110° above level.
    let was = off_level(60.0, GRENADE_DRAWN_TILT, true);
    vec![
        (
            "the thumb flicks the switch up",
            check(
                flicked && steady,
                format!(
                    "at rest {:.2}, pressed {:.2}, still pressed {:.2}, flicked {:.2}, no \
                     step over 0.12 {steady}",
                    at(0.0),
                    at(THUMB_PRESSED),
                    at(THUMB_HELD),
                    at(1.0)
                ),
            ),
        ),
        (
            "letting go early flicks the switch back",
            check(
                early && back_at.is_some_and(|ms| ms <= PRIME_BACK_MS as u64),
                format!("primed {most:.2} of the way, back {back_at:?} ms after the button"),
            ),
        ),
        (
            "the waiting hand keeps the grenade and does not toss it",
            check(
                kept && furthest < 0.03,
                format!("{:.1} mm from its place at most", furthest * 1000.0),
            ),
        ),
        (
            "the hand draws back once the grenade is primed",
            check(
                draws,
                format!(
                    "{:.0} mm from its place just before, {:.0} mm from the drawn-back \
                     place after {GRENADE_DRAW_MS} ms and {:.0} mm at full charge, grip \
                     {:.2}, thumb {:.2}",
                    off(&priming, tune.grenade) * 1000.0,
                    off(&drawn, drawn_place) * 1000.0,
                    off(&full, drawn_place) * 1000.0,
                    drawn.grip,
                    drawn.thumb
                ),
            ),
        ),
        (
            "the throwing hand's speed never jumps",
            check(
                jump < 0.3 && (2.0..9.0).contains(&fastest),
                format!(
                    "fastest {fastest:.1} m/s, the most the speed changes in a millisecond \
                     {jump:.3} m/s"
                ),
            ),
        ),
        (
            "the hand lets go ahead of the face and turns over",
            check(
                at_release < 0.02 && emptied && turned_over && alone == 0.0,
                format!(
                    "{:.0} mm from the release place at {let_go} ms, empty until it comes \
                     back up {emptied}, turned over {turned_over}, hold let go with none \
                     left {alone}",
                    at_release * 1000.0
                ),
            ),
        ),
        (
            "the hand keeps its turn against the view wherever its holder looks",
            check(
                strays < 0.05 && most_tilt < 90.0 && least > -90.0 && was > 150.0,
                format!(
                    "tilted from {least:.0}° to {most_tilt:.0}°, looking from 89° down to 89° \
                     up, the hand turns at most {strays:.3}° from how a level view shows it. \
                     Stood upright against the world's up, a hand drawn back turns \
                     {was:.0}° from that when its holder looks 60° up"
                ),
            ),
        ),
    ]
}

/// The probes of where shots leave a body (`kjk sim probes`, group
/// "muzzles").
#[cfg(feature = "probes")]
pub fn muzzle_probes() -> sim::probe::Checks {
    let mut world = World::new();
    let [body, left, gun] = [(); 3].map(|()| world.spawn_empty().id());
    let out = Vec3::new(0.0, 0.3, 0.0);
    let droid = muzzles([Some(body), Some(left)], [None; 2]);
    let armed = muzzles([None; 2], [Some((gun, out)), None]);
    let both = muzzles([Some(body), None], [Some((gun, out)), None]);
    vec![
        (
            "a droid fires from its rbullet and lbullet nodes",
            sim::probe::check(
                droid == [Some((body, Vec3::ZERO)), Some((left, Vec3::ZERO))],
                format!("{droid:?}"),
            ),
        ),
        (
            "a body with no such node fires from its gun",
            sim::probe::check(armed == [Some((gun, out)), None], format!("{armed:?}")),
        ),
        (
            "the body's node comes before a held gun",
            sim::probe::check(both[0] == Some((body, Vec3::ZERO)), format!("{both:?}")),
        ),
    ]
}

/// Each drawn character's body model's root, by character: the script
/// effects' glows cover its meshes (`script_fx`), and so does the look of
/// a character in stealth (`stealth_view`).
#[derive(Resource, Default)]
pub struct BodyRoots(pub BTreeMap<SimId, Entity>);

/// Each drawn character's head hit location's node, by character: the
/// drawn head as posed, which the overhead bars ride on, and how far its
/// model's top stands over it at rest (metres). A body without a head node
/// (a droid's) is not in it.
#[derive(Resource, Default)]
pub struct BodyHeads(pub BTreeMap<SimId, (Entity, f32)>);

/// How high each drawn character's model stands over its soles, at rest
/// (metres, `Cast::model_height`), by character. A character whose model has
/// no meshes is not in it.
#[derive(Resource, Default)]
pub struct BodyHeights(pub BTreeMap<SimId, f32>);

/// Where the players' bodies are among the scene's models: each seat's as
/// the scene was composed (`play::compose`), for `seats` seats.
#[derive(Clone)]
pub struct Bodies {
    pub at: Vec<usize>,
    pub seats: u8,
    /// Seats dressed again in this scene (`wardrobe`): their bodies now.
    pub dressed: BTreeMap<Seat, usize>,
}

impl Bodies {
    fn of(&self, seat: Seat) -> Option<usize> {
        if seat.0 >= self.seats {
            return None;
        }
        self.dressed
            .get(&seat)
            .or_else(|| self.at.get(usize::from(seat.0)))
            .copied()
    }
}

/// The rig of `seat` among `rigs`.
fn rig_of(rigs: &[Arc<BodyRig>], seat: Seat) -> Option<Arc<BodyRig>> {
    rigs.get(usize::from(seat.0) % rigs.len().max(1)).cloned()
}

/// `seat` has the rig `rig` among `rigs` from now on.
fn put_rig(rigs: &mut Vec<Arc<BodyRig>>, seat: Seat, rig: Arc<BodyRig>) {
    let at = usize::from(seat.0);
    if rigs.len() <= at {
        let first = rigs.first().cloned().unwrap_or(rig.clone());
        rigs.resize(at + 1, first);
    }
    rigs[at] = rig;
}

/// The characters' things of a hidden scene (`left_scenes`).
#[derive(Default)]
pub struct InScene {
    holdings: Holdings,
    /// The seats' bodies in a scene that the player left, and the seats' rigs,
    /// which fit those bodies.
    seats: Option<(Bodies, Vec<Arc<BodyRig>>)>,
    drawn_floor: ((String, usize), Arc<crate::drawn_floor::DrawnFloor>),
    /// The bodies made so far (`Cast::make_ready`), by their model, and how
    /// many characters were asked for one.
    ready: BTreeMap<usize, Body>,
    asked: usize,
}

impl InScene {
    /// The composed weapons of the scene `loaded`, as [`Cast::seed`] reads them.
    pub fn seed(&mut self, loaded: &LoadedScene, models: &[Option<(Entity, Vec<Entity>)>]) {
        self.holdings.seed_from(loaded, models);
    }

    /// `owner` has the weapons `arms` in this scene from now on. Blades' indices
    /// returned to retire.
    pub fn rearm(
        &mut self,
        owner: Owner,
        sheet: &Sheet,
        arms: [Option<Armed>; 2],
        commands: &mut Commands,
    ) -> Vec<usize> {
        self.holdings.rearm((owner, None), sheet, arms, commands)
    }

    /// The body of each player. They are `seats` in a scene that was not shown
    /// and in which nobody was dressed again. A body that a player wore before
    /// that is not among them.
    pub fn seat_bodies(&self, seats: &[usize]) -> Vec<usize> {
        let Some((bodies, _)) = &self.seats else {
            return seats.to_vec();
        };
        let mut now = bodies.at.clone();
        for (seat, body) in &bodies.dressed {
            if let Some(was) = now.get_mut(usize::from(seat.0)) {
                *was = *body;
            }
        }
        now
    }
}

/// The sim's blades in hand of the characters posed, each with its hand:
/// what their gripping hands reach for (`Cast::draw`).
pub type Reaching = BTreeMap<SimId, Vec<(Blade, Hand)>>;

/// Every character's body and figure.
pub struct Cast {
    pub rig: Rig,
    /// The camera's player's seat.
    pub seat: Seat,
    /// The players' bodies and each seat's rig in turn (none for JA's own
    /// model).
    bodies: Bodies,
    player_rigs: Vec<Arc<BodyRig>>,
    /// Those drawn in the scene before a step through a doorway who have no body
    /// in this scene yet, how their weapons were drawn, since when they wait
    /// (sim ms), and how far their places were turned (degrees).
    before: BTreeMap<SimId, Member>,
    carried_before: BTreeMap<SimId, crate::weapons::Carried>,
    before_since: Option<u64>,
    turned: f32,
    /// Which entity took whose place at that step.
    pub twins: Twins,
    /// By character; `None` for one with nothing to draw it.
    members: BTreeMap<SimId, Option<Member>>,
    /// The doors' states the members' floors were found with: another
    /// state, and they are found again.
    floor_states: Option<Vec<u8>>,
    /// Who holds which weapon.
    holdings: Holdings,
    /// Each body model lined up once, by model name (and grip).
    rigs: BTreeMap<String, Arc<BodyRig>>,
    /// Each body model's scripted clips bound once to node indices, shared
    /// across creatures with the same skeleton and clip list.
    acted_cache: acting::BindCache,
    /// The characters posed this frame, how long placing and posing
    /// everyone took, and the part of it their weapons took.
    pub posed: usize,
    pub pose_ms: f64,
    pub arms_ms: f64,
    pub totals: PoseTotals,
    /// Frames posed so far: whose turn it is beyond the nearest.
    round: usize,
    small_posed: BTreeMap<SimId, std::time::Instant>,
    /// The dead, falling and fallen.
    pub ragdolls: Ragdolls,
    /// Limbs cut off this frame, for the scene to part their bodies'
    /// meshes (`severing`): each body's nodes, its doll, the part.
    pub cuts: Vec<crate::dismemberment::Owed>,
    /// The camera's player's eyes (game space, metres from its eye height
    /// over the origin) while it looks through them (`first_person`): its
    /// gun is held up before them.
    pub eye: Option<Vec3>,
    /// The readied grenade hand published by `Cast::draw` for the local body
    /// looked through this frame (`SimId` + `GrenadeSeen`), cleared at the
    /// start of every `Cast::draw`.
    pub(crate) grenade_shown: Option<(SimId, GrenadeSeen)>,
    /// Cached `embattled` party-member set keyed by newest snapshot tick.
    embattled_cache: Option<(u64, std::collections::BTreeSet<SimId>)>,
    /// How far the view looked through reaches, as last drawn: the tangent
    /// of half its height's angle, and of half its width's (`into_view`).
    pub eye_view: [f32; 2],
    /// How far the camera looking through the player's eyes turns past the
    /// player's view this frame (degrees: pitch, with up the smaller, and
    /// yaw to the left). A shake and the own gun's kick turn it
    /// (`play_view::camera_turn`). The gun held up before the eyes turns
    /// with it, so it keeps its place in the view (`gun_aim`).
    pub eye_turn: [f32; 2],
    /// The floors the scene's rooms draw (`drawn_floor`), found once a
    /// scene (`seed`; the scene's name and room count): what feet stand on
    /// (`foot_plant`).
    drawn_floor: ((String, usize), Arc<crate::drawn_floor::DrawnFloor>),
    /// The scene's ground when its sand's ripples have height
    /// (`sand_relief`), found with the drawn floors: the feet stand in the
    /// ripples as they are drawn.
    sand: Option<Arc<crate::ground::AreaGround>>,
    /// The boots' prints in the sand, and Bevy's clock (seconds, wrapped
    /// each hour), as the frame draws them (`sand_relief::SandFloor`).
    pub sand_prints: (Option<Arc<crate::sand_relief::BootPrints>>, f32),
    /// Bodies made while the scene was hidden (`make_ready`), by their model,
    /// that no character has yet.
    ready: BTreeMap<usize, Body>,
    /// Where the camera stood when the characters to pose were picked
    /// (`nearest`; game space, metres): far from it, feet are not planted
    /// (`foot_plant::near_share`).
    camera: Option<Vec3>,
    /// The bolt hits of the last moments (`bolt_hits::BoltHits`): each body
    /// struck flinches from them.
    pub bolt_hits: Vec<crate::bolt_hits::BoltHit>,
    /// The ship around the room that is drawn (`ship_inside::around`). Those in its seats sit.
    pub ship: Option<(SimId, sim::craft::CraftState)>,
    /// How the player's own gun, seen from behind, lines up with the point
    /// under the crosshair as last drawn (`aim_pose::Sight`), for the dumps.
    pub sight: Option<crate::aim_pose::Sight>,
    /// The game's base items' wields: the stance each weapon breathes in.
    wields: stance::Wields,
    /// The bodies the conversations under way hide items of (S8).
    unequipped: Vec<Unequipped>,
    /// Each conversation's speaker and since when (sim ms) it has spoken
    /// its lines running (`note_talking`).
    talking: Vec<Talking>,
    #[cfg(feature = "probes")]
    talking_pinned: bool,
    /// The KOTOR clips each body posed plays this frame, how far into each
    /// (seconds) and each one's weight over those before it, by its model:
    /// what keys its emitters, lights and glow
    /// (`scene::BodyClips`).
    pub body_clips: BTreeMap<usize, Vec<(Arc<AnimationIr>, f32, f32)>>,
    /// Posed `[left, right]` foot lifts (normalized by leg length) per living
    /// humanoid, used as fallback footsteps (`ambience::PosedFeet`) when a clip
    /// lacks `snd_Footstep` events.
    pub posed_feet: BTreeMap<SimId, [f32; 2]>,
    pub(crate) walkers: BTreeMap<SimId, crate::footprints::Walker>,
    /// The described creatures that were posed this frame.
    pub(crate) steppers: BTreeMap<SimId, crate::creature_prints::Stepper>,
    /// Only these characters have a fresh pose on every frame.
    near_feet: Vec<SimId>,
    /// Entities whose active locomotion clip defines authored `snd_Footstep`
    /// events (`ambience::ClipStepWalkers`), so fallback foot trackers stay off.
    pub clip_step_walkers: std::collections::BTreeSet<SimId>,
    /// The bodies posed this frame whose robes or capes the solver moves
    /// (`loose_parts`).
    pub(crate) worn: Vec<crate::loose_parts::Worn>,
    /// Runtime rig-mode (`JaHybrid` <-> `OdysseyNative`) and 0.15 s pose
    /// cross-fade controller.
    odyssey_anim: crate::odyssey_anim::OdysseyAnimRuntime,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct PoseTotals {
    pub posed: u64,
    pub ms: f64,
    pub frames: u64,
}

impl PoseTotals {
    fn add(&mut self, posed: usize, ms: f64) {
        self.posed += posed as u64;
        self.ms += ms;
        self.frames += 1;
    }
}

/// A body some line of a conversation (its `owner`'s, of `dialog`) has had
/// as speaker or listener, whose DLG hides its item models until the
/// conversation ends. Only the weapons it held when it was noted
/// (`weapons`) stay hidden: TSL's executable hides a creature's weapon
/// models once, as it joins the conversation, and a weapon a script equips
/// later in the conversation is drawn (Atris holds the Exile's lightsaber,
/// equipped by TSLRCM's `a_createpcsaber`, in a conversation that hides
/// items).
struct Unequipped {
    owner: ObjectId,
    dialog: String,
    who: SimId,
    hide: Hide,
    weapons: [Option<sim::combat::sheet::Weapon>; 2],
}

/// The weapons `who` holds in `snapshot` (`worn_sheet`), its instances read
/// once into `objects` when needed.
fn weapons_held(
    snapshot: &Snapshot,
    level: &sim::Level,
    objects: &mut Option<Instances>,
    who: SimId,
) -> Option<[Option<sim::combat::sheet::Weapon>; 2]> {
    let entity = snapshot.get(who)?;
    let sheet = match entity.sheet {
        Some(worn) => worn,
        None => sheet(
            entity,
            objects.get_or_insert_with(|| Instances::in_snapshot(level, snapshot)),
        ),
    };
    Some(sheet.weapons)
}

/// The speaker of a conversation's lines (`Conversation::speaker`, `id`'s)
/// and since when (sim ms) it has said them one after another.
struct Talking {
    id: u32,
    who: SimId,
    since: u64,
}

/// The camera's player: the body `seat` plays (`Snapshot::body`: its own
/// character, or the party member it drives), none while it watches.
pub fn me(snapshot: &Snapshot, seat: Seat) -> Option<SimId> {
    snapshot.body(seat).map(|entity| entity.id)
}

impl Cast {
    /// Places every hilt hung from a belt loop at view ms `ms`, the bodies
    /// posed as `transforms` have them now (`Wielded::hang_hilts`).
    /// The scene's root (`scene_root`) says which way is down.
    pub fn hang_hilts(
        &mut self,
        ms: f64,
        transforms: &mut Query<&mut Transform>,
        globals: &Query<&GlobalTransform>,
        scene_root: Option<Entity>,
        commands: &mut Commands,
    ) {
        let sways = crate::hilt_stow::sways();
        // The scene's own down is its -Z, turned into Bevy's space.
        let world_down = (scene_root.and_then(|root| globals.get(root).ok()))
            .map_or(Vec3::NEG_Z, |root| root.rotation() * Vec3::NEG_Z);
        for wielded in self.holdings.all_wielded_mut() {
            wielded.hang_hilts((ms, sways), transforms, globals, world_down, commands);
        }
    }

    pub fn new(
        rig: Rig,
        bodies: Bodies,
        player_rigs: Vec<Arc<BodyRig>>,
        wields: stance::Wields,
    ) -> Cast {
        Cast {
            rig,
            seat: Seat(0),
            bodies,
            player_rigs,
            before: BTreeMap::new(),
            carried_before: BTreeMap::new(),
            before_since: None,
            turned: 0.0,
            twins: Twins::default(),
            members: BTreeMap::new(),
            floor_states: None,
            holdings: Holdings::default(),
            rigs: BTreeMap::new(),
            acted_cache: acting::BindCache::default(),
            posed: 0,
            pose_ms: 0.0,
            arms_ms: 0.0,
            totals: PoseTotals::default(),
            round: 0,
            small_posed: BTreeMap::new(),
            ragdolls: Ragdolls::default(),
            cuts: Vec::new(),
            eye: None,
            grenade_shown: None,
            embattled_cache: None,
            eye_view: EYE_VIEW,
            eye_turn: [0.0; 2],
            camera: None,
            drawn_floor: Default::default(),
            sand: None,
            sand_prints: (None, 0.0),
            ready: BTreeMap::new(),
            bolt_hits: Vec::new(),
            ship: None,
            sight: None,
            wields,
            unequipped: Vec::new(),
            talking: Vec::new(),
            #[cfg(feature = "probes")]
            talking_pinned: false,
            body_clips: BTreeMap::new(),
            walkers: BTreeMap::new(),
            steppers: BTreeMap::new(),
            near_feet: Vec::new(),
            posed_feet: BTreeMap::new(),
            clip_step_walkers: std::collections::BTreeSet::new(),
            worn: Vec::new(),
            odyssey_anim: crate::odyssey_anim::OdysseyAnimRuntime::new(true, false),
        }
    }

    /// Active animation rig mode (`JaHybrid` or `OdysseyNative`).
    pub fn anim_rig_mode(&self) -> crate::odyssey_anim::AnimationRigMode {
        self.odyssey_anim.mode()
    }

    /// Marks whether Jedi Academy assets are available (when `false`,
    /// `OdysseyNative` runs standalone without JA assets).
    pub fn set_ja_available(&mut self, available: bool) {
        self.odyssey_anim.set_ja_available(available);
    }

    /// Forces `OdysseyNative` mode when requested by `[presentation].anim_driver`.
    pub fn set_force_odyssey_driver(&mut self, force: bool) {
        self.odyssey_anim.set_force_odyssey_driver(force);
    }

    pub fn odyssey_runtime(&self) -> &crate::odyssey_anim::OdysseyAnimRuntime {
        &self.odyssey_anim
    }

    pub fn odyssey_runtime_mut(&mut self) -> &mut crate::odyssey_anim::OdysseyAnimRuntime {
        &mut self.odyssey_anim
    }

    /// The KOTOR clips character `id`'s gait and paired combat exchange drew
    /// over its body last, by name, each with its weight (0 to 1). The
    /// diagnostics report these next to the clip the driver chose.
    pub fn drawn_clips(&self, id: SimId) -> &[(String, f32)] {
        match self.members.get(&id) {
            Some(Some(member)) => &member.body.drawn,
            _ => &[],
        }
    }

    /// Snapshot of `id`'s drawn weapon / lightsaber state for `rtwp_debug`
    /// telemetry (`DumpFacts["rtwp"]`).
    pub fn rtwp_weapon_state(&self, id: SimId) -> Option<golden::diag::WeaponState> {
        let drawn = self.holdings.wielded(id)?.drawn();
        Some(golden::diag::WeaponState {
            shown: drawn.shown.clone(),
            drawn: drawn.away.is_none(),
            saber_lit: drawn.lit > 0,
            saber_away: drawn.away.is_some(),
        })
    }

    /// Seat `seat`'s body model, in the scene's models.
    pub fn body_of(&self, seat: Seat) -> Option<usize> {
        self.bodies.of(seat)
    }

    /// The characters' things of the scene that is left, after
    /// [`Cast::reset`].
    pub fn leave(&mut self) -> InScene {
        InScene {
            holdings: std::mem::take(&mut self.holdings),
            seats: Some((self.bodies.clone(), self.player_rigs.clone())),
            drawn_floor: std::mem::take(&mut self.drawn_floor),
            ..InScene::default()
        }
    }

    /// Another scene is shown, with the characters' things `scene`. A scene
    /// that was not shown before has the seats' bodies `bodies`.
    pub fn enter(&mut self, scene: InScene, bodies: Option<&[usize]>) {
        self.holdings = scene.holdings;
        self.drawn_floor = scene.drawn_floor;
        self.ready = scene.ready;
        if let Some((bodies, rigs)) = scene.seats {
            (self.bodies, self.player_rigs) = (bodies, rigs);
        } else if let Some(bodies) = bodies {
            self.bodies.at = bodies.to_vec();
            self.bodies.dressed.clear();
        }
    }

    /// A seat of the hidden scene `loaded` is dressed again (`wardrobe`), as
    /// [`Cast::redress`] does it in the scene that is shown. `seats` are the
    /// seats' bodies in a scene that was not shown yet.
    pub fn dress_hidden(
        &mut self,
        hidden: &mut InScene,
        (seat, body, rig): (Seat, usize, Arc<BodyRig>),
        (loaded, seats): (&LoadedScene, &[usize]),
        models: &[Option<(Entity, Vec<Entity>)>],
        commands: &mut Commands,
    ) {
        let (bodies, rigs) = hidden.seats.get_or_insert_with(|| {
            let bodies = Bodies {
                at: seats.to_vec(),
                seats: self.bodies.seats,
                dressed: BTreeMap::new(),
            };
            (bodies, self.player_rigs.clone())
        });
        bodies.dressed.insert(seat, body);
        put_rig(rigs, seat, Arc::clone(&rig));
        if usize::from(seat.0) < hidden.asked {
            let made = self.seat_body((body, Some(rig)), false, loaded, models, commands);
            hidden.ready.extend(made.map(|made| (made.model, made)));
        }
    }

    /// Makes the body of one more character of the hidden scene `loaded`: first
    /// the seats', then the creatures'. A crowd takes many milliseconds, which
    /// the frame that shows the scene does not have. `seats` are the seats'
    /// bodies in a scene that was not shown yet. Returns whether there was one
    /// more character.
    pub fn make_ready(
        &mut self,
        hidden: &mut InScene,
        (loaded, seats): (&LoadedScene, &[usize]),
        models: &[Option<(Entity, Vec<Entity>)>],
        commands: &mut Commands,
    ) -> bool {
        let at = hidden.asked;
        let players = usize::from(self.bodies.seats);
        let body = if at < players {
            let seat = Seat(at as u8);
            let (model, rigs) = match &hidden.seats {
                Some((bodies, rigs)) => (bodies.of(seat), rigs),
                None => (seats.get(at).copied(), &self.player_rigs),
            };
            let rig = rig_of(rigs, seat);
            model.and_then(|model| self.seat_body((model, rig), false, loaded, models, commands))
        } else {
            let Some(view) = loaded.creature_views.get(at - players) else {
                return false;
            };
            // Whether it is a droid is not known yet (`Cast::body`).
            if !view.humanoid
                && let Some(placed) = loaded.models.get(view.body)
            {
                (self.ragdolls).creature(&placed.ir, ragdoll::Material::Metal);
            }
            self.body_in(view, false, loaded, models, commands)
        };
        hidden.asked += 1;
        hidden
            .ready
            .extend(body.into_iter().map(|body| (body.model, body)));
        true
    }

    /// A new world: every character starts over. While the scene that they
    /// were drawn in stays (`kept`), each takes the weapons it held when it is
    /// drawn in it again (`Holdings::reset`). Blades' indices returned to
    /// retire.
    pub fn reset(&mut self, kept: bool, commands: &mut Commands) -> Vec<usize> {
        // Another world's floors are found anew.
        for member in self.members.values_mut().flatten() {
            member.floor = None;
        }
        // The disguised go back to their own bodies (in the same scene,
        // the disguises' wait hidden for them to be cast again).
        for member in self.members.values().flatten() {
            member.leave_scene(commands);
        }
        self.before.clear();
        self.carried_before.clear();
        let members = std::mem::take(&mut self.members);
        let ready = std::mem::take(&mut self.ready);
        let mut ragdolls = std::mem::take(&mut self.ragdolls);
        if kept {
            self.acted_cache.forget_unused();
            self.ragdolls.take_dolls(&mut ragdolls);
            // The clips of a crowd take several milliseconds to drop.
            crate::stream_loader::drop_off_thread((members, ready, ragdolls));
        } else {
            drop((members, ready));
            self.acted_cache.forget_unused();
        }
        self.cuts.clear();
        self.small_posed.clear();
        self.holdings.reset(kept, commands)
    }

    /// The scene's composed weapons, once per scene (`Holdings::seed`):
    /// before anything is armed or drawn in it. Its rooms' drawn floors too
    /// (`drawn_floor`), once a scene.
    pub fn seed(&mut self, scene: &LoadedScene, models: &[Option<(Entity, Vec<Entity>)>]) {
        // The rooms' drawn floors, once a scene (this runs every frame).
        let ((name, rooms), _) = &self.drawn_floor;
        if *name != scene.name || *rooms != scene.rooms.len() {
            let rooms = (scene.name.clone(), scene.rooms.len());
            // A cell's scene comes with them (`cell_loader`).
            let floor = scene.builds.shared().unwrap_or_else(|| {
                let started = std::time::Instant::now();
                let floor = crate::drawn_floor::DrawnFloor::of(scene);
                info!(
                    "drawn floors of {}: {} triangles in {:.1} ms",
                    scene.name,
                    floor.len(),
                    started.elapsed().as_secs_f64() * 1000.0
                );
                Arc::new(floor)
            });
            self.drawn_floor = (rooms, floor);
        }
        self.sand = (scene.ground.as_ref())
            .filter(|g| g.ground.sand.is_some())
            .cloned();
        self.holdings.seed_from(scene, models);
    }

    /// Every drawn character's guns (`Guns`): for each hand its body's own
    /// muzzle node (`Body::bullets`), else the gun it holds there.
    pub fn guns(&self) -> BTreeMap<SimId, [Option<(Entity, Vec3)>; 2]> {
        self.members
            .iter()
            .filter_map(|(&id, member)| {
                let held = (self.holdings.wielded(id)).map_or([None; 2], |wielded| wielded.guns());
                let own = member
                    .as_ref()
                    .map_or([None; 2], |member| member.body.bullets);
                let guns = muzzles(own, held);
                guns.iter().any(Option::is_some).then_some((id, guns))
            })
            .collect()
    }

    /// Whether `id` has its weapons readied for a fight (a lightsaber lit,
    /// a blade, baton or gun drawn, or the fists raised), not put away.
    pub fn readied(&self, id: SimId) -> bool {
        self.figure(id).is_some_and(|figure| figure.readied)
    }

    /// Whether `id` has a gun readied: drawn for a fight, not only carried
    /// or holstered.
    pub fn gun_readied(&self, id: SimId) -> bool {
        self.readied(id)
            && self
                .holdings
                .wielded(id)
                .is_some_and(|wielded| wielded.guns().iter().any(Option::is_some))
    }

    /// Every drawn character's body root (`BodyRoots`).
    pub fn roots(&self) -> BTreeMap<SimId, Entity> {
        self.members
            .iter()
            .filter_map(|(&id, member)| Some((id, member.as_ref()?.body.root)))
            .collect()
    }

    /// Every drawn character's head node and its rise (`BodyHeads`).
    pub fn heads(&self) -> BTreeMap<SimId, (Entity, f32)> {
        self.members
            .iter()
            .filter_map(|(&id, member)| {
                let body = &member.as_ref()?.body;
                Some((id, (body.head_node?, body.head_rise?)))
            })
            .collect()
    }

    /// Every drawn character's model height (`BodyHeights`).
    pub fn heights(&self) -> BTreeMap<SimId, f32> {
        self.members
            .keys()
            .filter_map(|&id| Some((id, self.model_height(id)?)))
            .collect()
    }

    pub fn figure(&self, id: SimId) -> Option<&Figure> {
        Some(&self.members.get(&id)?.as_ref()?.figure)
    }

    /// Returns all currently equipped weapon model root entities on character `id`
    /// so planar dismemberment skips slicing held/stowed weapons.
    pub fn weapon_roots(&self, id: SimId) -> Vec<Entity> {
        self.holdings
            .wielded(id)
            .map(|w| w.weapon_roots().collect())
            .unwrap_or_else(Vec::new)
    }

    /// Returns `(hand_node, [end_a, end_b], radius)` in hand-node space for each
    /// weapon currently held in hand on character `id`, for ragdoll floor collision.
    pub fn held_weapon_capsules(&self, id: SimId) -> Vec<(Entity, [Vec3; 2], f32)> {
        self.holdings
            .wielded(id)
            .map(weapons::Wielded::held_weapon_capsules)
            .unwrap_or_else(Vec::new)
    }

    /// Rebinds any held/stowed weapon anchor on character `id` from `old` to
    /// `new` (e.g. a severed `+`-side hand sibling entity).
    pub fn rebind_weapon_node(&mut self, id: SimId, old: Entity, new: Entity) -> bool {
        self.holdings
            .wielded_mut(id)
            .is_some_and(|w| w.rebind_node(old, new))
    }

    /// Every character's body that may be drawn, for its shadow: the sim id,
    /// the root, its model in the scene's models, the node entities, the
    /// ragdoll it is fitted with, and the ragdoll's parts that a cut took off
    /// (`Ragdolls::severed`). A disguised character gives both its bodies,
    /// and only the one shown casts. Only the body that fell can be cut.
    pub fn shadow_bodies(
        &self,
    ) -> impl Iterator<Item = (Option<SimId>, Entity, usize, &[Entity], Option<&Doll>, u64)> {
        self.members
            .iter()
            .filter_map(|(&id, member)| Some((id, member.as_ref()?)))
            .flat_map(|(id, member)| {
                let severed = self.ragdolls.severed(id);
                std::iter::once((Some(id), &member.body, severed))
                    .chain(member.own.iter().map(|own| (None, own, 0)))
            })
            .map(|(id, body, severed)| {
                (
                    id,
                    body.root,
                    body.model,
                    body.nodes.as_slice(),
                    body.doll.as_deref(),
                    severed,
                )
            })
    }

    /// How many characters have a body to draw them.
    pub fn drawn(&self) -> usize {
        self.members.values().flatten().count()
    }

    /// How far (metres) character `id`'s body is drawn lowered for its feet
    /// (`foot_plant::Feet::applied`): what a pose made from where it stands
    /// is placed by.
    pub fn lowered_by(&self, id: SimId) -> f32 {
        (self.members.get(&id))
            .and_then(Option::as_ref)
            .map_or(0.0, |member| member.figure.feet.applied())
    }

    /// How far (metres) character `id`'s body was last drawn below where its
    /// box stands: on a slope it is drawn on the floor under its middle
    /// (`ground_lean::on_slope`), the planting of its feet lowers it further
    /// (`foot_plant::Feet::lowered`), and JA's slope stance holds its hips
    /// lower again (`Figure::slope_crouch`). The eye that looks through it
    /// goes down by as much (`first_person::Looking::under`).
    pub fn drawn_under(&self, id: SimId) -> f32 {
        (self.members.get(&id))
            .and_then(Option::as_ref)
            .map_or(0.0, |member| member.figure.under)
    }

    /// The first seat's body rig (the trace follows it).
    pub fn player_rig(&self) -> Option<&BodyRig> {
        self.player_rigs.first().map(Arc::as_ref)
    }

    /// Finds the bodies of the characters in `snapshot` not seen yet (the
    /// scene's models by index: root and nodes), their hit locations'
    /// nodes, and gives each drawn one a figure.
    pub fn cast(
        &mut self,
        snapshot: &Snapshot,
        level: &sim::Level,
        scene: &LoadedScene,
        models: &[Option<(Entity, Vec<Entity>)>],
        hitboxes: &mut Hitboxes,
        commands: &mut Commands,
    ) {
        if session::load_pace_opt_enabled() {
            let mut seen_keys = std::collections::BTreeSet::new();
            let mut missing = Vec::new();
            for entity in snapshot.all_drawn() {
                if entity.player.is_none() || self.members.contains_key(&entity.id) {
                    continue;
                }
                let Kind::Object(ObjectKind::Creature, index) = entity.kind else {
                    continue;
                };
                let Some(view) = scene.creature_views.iter().find(|v| v.object == index) else {
                    continue;
                };
                if !view.humanoid {
                    continue;
                }
                let Some(placed) = scene.models.get(view.body) else {
                    continue;
                };
                let key = placed.ir.name.to_ascii_lowercase();
                if !self.rigs.contains_key(&key) && seen_keys.insert(key.clone()) {
                    missing.push((key, placed, view));
                }
            }
            if missing.len() >= 2 {
                let base_rig = &self.rig;
                let built = crate::viewer::par_map(&missing, |(key, placed, view)| {
                    let hold = placed.clip.as_deref().map_or_else(Vec::new, finger_hold);
                    let rig = BodyRig::new(&placed.ir, base_rig, hold);
                    let rig = rig.with_acted(view.clips.acted.clone());
                    (key.clone(), Arc::new(rig.wearing(view.clips.loose.clone())))
                });
                for (key, rig) in built {
                    self.rigs.insert(key, rig);
                }
            }
        }
        let objects = Instances::in_snapshot(level, snapshot);
        for entity in snapshot.all_drawn() {
            let Some(player) = entity.player.as_ref() else {
                continue;
            };
            if self.members.contains_key(&entity.id) {
                continue;
            }
            let droid = droid(entity, &objects);
            let Some(mut body) = self.body((entity, droid), scene, models, commands) else {
                self.members.insert(entity.id, None);
                continue;
            };
            let hands = self.fit(
                (entity.id, carries(entity, snapshot), droid),
                &mut body,
                scene,
                models,
                hitboxes,
            );
            let owner = match entity.kind {
                Kind::Avatar(seat) => Some(Owner::Seat(seat.0)),
                Kind::Object(_, index) => Some(Owner::Creature(index)),
                _ => None,
            };
            self.holdings.wield(
                (entity.id, owner),
                &sheet(entity, &objects),
                hands,
                commands,
            );
            self.grip(&mut body, entity.id);
            let ready = ready_anim(weapon(entity, &objects));
            let member = Member {
                body,
                figure: Figure::new(&self.rig, player.view[1], ready),
                own: None,
                disguised_before: None,
                heard: Vec::new(),
                gone: None,
                floor: None,
                last_head_offset: None,
            };
            let member = match self.take_before(entity.id, snapshot.time_ms) {
                Some(before) => {
                    let mut member = member;
                    member.go_on(before, (self.turned, &mut self.twins));
                    if let (Some(before), Some(wielded)) = (
                        self.carried_before.remove(&entity.id),
                        self.holdings.wielded_mut(entity.id),
                    ) {
                        wielded.go_on(&before, &mut self.twins, commands);
                    }
                    member
                }
                None => member,
            };
            self.members.insert(entity.id, Some(member));
        }
    }

    /// Character `id` as it was drawn in the scene before a step through a
    /// doorway, if it has no body in this scene yet. `now_ms` is the time of the
    /// newest snapshot.
    fn take_before(&mut self, id: SimId, now_ms: u64) -> Option<Member> {
        let since_ms = *self.before_since.get_or_insert(now_ms);
        if now_ms.saturating_sub(since_ms) > BEFORE_KEPT_MS && !self.before.is_empty() {
            self.before.clear();
            self.carried_before.clear();
        }
        self.before.remove(&id)
    }

    /// The player steps through a doorway. The characters go on in the scene
    /// that comes in ([`Cast::enter`]), each in the body that it has there, with
    /// everything that moves it now. `way` leads from the places of the scene
    /// before to those of the one that comes in. Blades' indices returned to
    /// retire, as [`Cast::reset`] does.
    pub fn step(&mut self, way: sim::RigidXform, commands: &mut Commands) -> Vec<usize> {
        let carried = self.holdings.carried();
        let mut ragdolls = std::mem::take(&mut self.ragdolls);
        let small_posed = std::mem::take(&mut self.small_posed);
        let mut members = std::mem::take(&mut self.members);
        for member in members.values_mut().flatten() {
            member.leave_scene(commands);
            member.move_along(way);
        }
        let retired = self.reset(true, commands);
        ragdolls.move_along(ragdoll::Frame::new(
            Vec3::from_array(way.apply_metres([0.0; 3])),
            turn_of(way),
        ));
        self.ragdolls = ragdolls;
        self.small_posed = small_posed;
        self.before = (members.into_iter())
            .filter_map(|(id, member)| Some((id, member?)))
            .collect();
        self.carried_before = carried;
        self.before_since = None;
        self.turned = yaw_of(way);
        for hit in &mut self.bolt_hits {
            hit.move_along(way);
        }
        retired
    }

    /// Each seat's body (the scene composes one per seat, standing at the
    /// stage's spawn, its head and weapons hung under it) shown only while
    /// `snapshot` has that seat's own character, undisguised: a seat that
    /// plays a companion, watches or has left draws no figure of its own.
    /// Seats shown this frame.
    pub fn show_seats(
        &self,
        snapshot: &Snapshot,
        models: &[Option<(Entity, Vec<Entity>)>],
        visibility: &mut Query<&mut Visibility>,
    ) -> u8 {
        let mut shown = 0;
        for seat in (0..self.bodies.seats).map(Seat) {
            let Some((root, _)) = self.bodies.of(seat).and_then(|at| models.get(at)?.as_ref())
            else {
                continue;
            };
            let has = snapshot.own(seat).filter(|entity| !snapshot.away(entity));
            // A disguised seat is drawn in the disguise's body.
            let own = has.is_some_and(|entity| {
                !self.disguised(entity.id) && !entity.fighter.as_ref().is_some_and(|f| f.hidden)
            });
            shown += u8::from(own);
            show(visibility, *root, own);
        }
        shown
    }

    /// Whether character `id` is drawn in a disguise's body.
    fn disguised(&self, id: SimId) -> bool {
        matches!(self.members.get(&id), Some(Some(member)) if member.own.is_some())
    }

    /// Each living character drawn in the body it wears: a disguise's while
    /// `worn` gives one (`made::Made::disguise`, once the scene has it),
    /// else its own. Its figure carries on in the new body, which its
    /// weapons now hang from; the body it leaves is hidden (its own kept for
    /// when the disguise comes off). The dead keep the body they fell in.
    /// A character that joins or leaves the party keeps its body, which is
    /// fitted again for where its weapons go out of a fight (`carries`).
    pub fn disguise<'v>(
        &mut self,
        (snapshot, level): (&Snapshot, &sim::Level),
        worn: impl Fn(SimId) -> Option<&'v CreatureView>,
        scene: &LoadedScene,
        models: &[Option<(Entity, Vec<Entity>)>],
        (hitboxes, visibility): (&mut Hitboxes, &mut Query<&mut Visibility>),
        commands: &mut Commands,
    ) {
        let objects = Instances::in_snapshot(level, snapshot);
        for entity in &snapshot.entities {
            let id = entity.id;
            let Some(Some(member)) = self.members.get(&id) else {
                continue;
            };
            let wanted = worn(id).filter(|view| models.get(view.body).is_some_and(Option::is_some));
            let wears = member.own.as_ref().map(|_| member.body.model);
            let carries = carries(entity, snapshot);
            let same_body = wears == wanted.map(|view| view.body);
            if (same_body && self.holdings.carries(id).is_none_or(|was| was == carries))
                || entity.fighter.as_ref().is_some_and(|f| f.dead())
            {
                continue;
            }
            let Some(Some(mut member)) = self.members.remove(&id) else {
                continue;
            };
            let sheet = sheet(entity, &objects);
            let droid = droid(entity, &objects);
            if same_body {
                let hands = self.fit(
                    (id, carries, droid),
                    &mut member.body,
                    scene,
                    models,
                    hitboxes,
                );
                self.holdings.rehang(id, &sheet, hands, commands);
                self.grip(&mut member.body, id);
                self.members.insert(id, Some(member));
                continue;
            }
            let body = match wanted {
                Some(view) => self.body_in(view, droid, scene, models, commands),
                None => member.own.take(),
            };
            if let Some(mut body) = body {
                if wanted.is_some()
                    && let Some(before) = member.disguised_before.take()
                {
                    body.go_on(before, (self.turned, &mut self.twins));
                }
                let hands = self.fit((id, carries, droid), &mut body, scene, models, hitboxes);
                self.holdings.rehang(id, &sheet, hands, commands);
                self.grip(&mut body, id);
                show(visibility, member.body.root, false);
                show(
                    visibility,
                    body.root,
                    !entity.fighter.as_ref().is_some_and(|f| f.hidden),
                );
                let left = std::mem::replace(&mut member.body, body);
                if wanted.is_some() && member.own.is_none() {
                    member.own = Some(left);
                }
            }
            self.members.insert(id, Some(member));
        }
    }

    /// `body`'s rig gripping the blades among character `id`'s weapons.
    fn grip(&mut self, body: &mut Body, id: SimId) {
        let (Look::Retargeted { rig, gripped, .. }, Some(wielded)) =
            (&mut body.look, self.holdings.wielded(id))
        else {
            return;
        };
        let dual = wielded.dual();
        let doubles = [0, 1].map(|slot| wielded.blade(slot).map(|blade| blade.double));
        let rig = rig.clone();
        for (grip, double) in gripped.iter_mut().zip(doubles) {
            *grip = double.and_then(|double| self.gripped(&rig, double, dual));
        }
    }

    /// Arms `owner`'s character (`id`) again with `sheet`'s weapons
    /// (`arms`, spawned by the armory, hidden): what it had is retired,
    /// their blades' indices returned. One not drawn yet, or with no body
    /// to draw it so far (a creature made in play whose body is still
    /// loading, `made`), takes them when it is (`Holdings::rearm`).
    pub fn rearm(
        &mut self,
        (owner, id): (Owner, Option<SimId>),
        sheet: &Sheet,
        arms: [Option<Armed>; 2],
        commands: &mut Commands,
    ) -> Vec<usize> {
        match id.and_then(|id| Some((id, self.members.get_mut(&id)?.take()?))) {
            Some((id, mut member)) => {
                let retired = self
                    .holdings
                    .rearm((owner, Some(id)), sheet, arms, commands);
                self.grip(&mut member.body, id);
                self.members.insert(id, Some(member));
                retired
            }
            None => self.holdings.rearm((owner, id), sheet, arms, commands),
        }
    }

    /// Character `id` of `owner`, a creature made in play, has its body
    /// now (`made`), with its template's weapons (`arms`): it is cast in
    /// the next `cast`, taking them, or the armory's when those came first
    /// (`Holdings::arrive`). Blades' indices returned to retire.
    pub fn arrive(
        &mut self,
        (id, owner): (SimId, Owner),
        arms: [Option<Armed>; 2],
        commands: &mut Commands,
    ) -> Vec<usize> {
        self.recast(id);
        self.holdings.arrive(owner, arms, commands)
    }

    /// Character `id`'s body plays its wield's draw/flourish from now
    /// (`acting::Once`): its weapons changed in its hands or the player
    /// flourished in Classic mode.
    pub fn draws(&mut self, id: SimId) {
        if let Some(Some(Member {
            body:
                Body {
                    look: Look::Retargeted { draw, .. },
                    ..
                },
            ..
        })) = self.members.get_mut(&id)
        {
            draw.begin();
        }
    }

    /// Smoothly fades out any active draw/flourish clip on `id` (e.g. when
    /// the player shuts off a lightsaber or holsters their weapon).
    pub fn cancel_draw(&mut self, id: SimId) {
        if let Some(Some(Member {
            body:
                Body {
                    look: Look::Retargeted { draw, .. },
                    ..
                },
            ..
        })) = self.members.get_mut(&id)
        {
            draw.cancel();
        }
    }

    /// Seat `seat` dressed again (`wardrobe`): from now on its body is the
    /// scene's model `body`, lined up as `rig`; its character `id` (when it
    /// is drawn) lets go of its weapons and is cast again on it, taking
    /// them in its new hands. Blades' indices returned to retire.
    pub fn redress(
        &mut self,
        (seat, id): (Seat, Option<SimId>),
        body: usize,
        rig: Arc<BodyRig>,
        commands: &mut Commands,
    ) -> Vec<usize> {
        self.bodies.dressed.insert(seat, body);
        put_rig(&mut self.player_rigs, seat, rig);
        let Some(id) = id else {
            return Vec::new();
        };
        self.members.remove(&id);
        self.holdings.release(id, commands)
    }

    /// `id`'s body as drawn: its root entity, the yaw it faces (game
    /// degrees, while its figure has one), its model's index among the
    /// scene's models and its node entities; none for JA's own model.
    pub fn drawn_body(&self, id: SimId) -> Option<DrawnBody<'_>> {
        let member = self.members.get(&id)?.as_ref()?;
        let body = &member.body;
        Some(DrawnBody {
            root: body.root,
            yaw: member.figure.yaw(),
            kotor: (!matches!(body.look, Look::Ja)).then_some((body.model, body.nodes.as_slice())),
        })
    }

    /// `id`'s body's `camerahook` node, if it is drawn and has one.
    pub fn camera_node(&self, id: SimId) -> Option<Entity> {
        match self.members.get(&id)?.as_ref()?.body.camera? {
            CameraHook::Own(node) | CameraHook::Hung { node, .. } => Some(node),
        }
    }

    /// Stable world-space standing anchor for `id`'s `camerahook` (game space,
    /// metres). For `Own` hooks this is the body node's drawn position; for
    /// `Hung` hooks it is built from `feet` plus the hook's rest offset rotated
    /// by the body's facing so breathing and head-look turns do not jitter the
    /// dialog camera.
    pub fn camera_anchor(
        &self,
        id: SimId,
        feet: Vec3,
        drawn: impl Fn(Entity) -> Option<Vec3>,
    ) -> Option<Vec3> {
        let member = self.members.get(&id)?.as_ref()?;
        match member.body.camera? {
            CameraHook::Own(node) => drawn(node),
            CameraHook::Hung { node, rest } => {
                if let Some(yaw) = member.body.facing.or_else(|| member.figure.yaw()) {
                    // KOTOR models face +Y in model space, so game yaw 0 (+X)
                    // rotates the model by -90 degrees around +Z (`cast::pose`).
                    let turn =
                        Quat::from_rotation_z(yaw.to_radians() - std::f32::consts::FRAC_PI_2);
                    Some(feet + turn * rest)
                } else {
                    drawn(node)
                }
            }
        }
    }

    /// How far `id`'s drawn head has dropped below its height at rest
    /// (metres). `drawn` is where a node of the body is drawn.
    pub fn head_drop(&self, id: SimId, drawn: impl Fn(Entity) -> Option<Vec3>) -> Option<f32> {
        let body = &self.members.get(&id)?.as_ref()?.body;
        body.camera?;
        Some(drawn(body.root)?.z + body.head_height()? - drawn(body.head_node?)?.z)
    }

    /// How high `id`'s body stands over its soles (metres), if it is drawn
    /// with meshes (`model_height`).
    pub fn model_height(&self, id: SimId) -> Option<f32> {
        self.members.get(&id)?.as_ref()?.body.height
    }

    /// Where the dialog camera aims at `id`'s body when it has no
    /// `camerahook`, over its soles (metres; `talk_height`), if it is drawn
    /// with meshes.
    pub fn talk_height(&self, id: SimId) -> Option<f32> {
        self.members.get(&id)?.as_ref()?.body.talk_height
    }

    /// Character `id` cast again in the next `cast` when nothing drew it
    /// so far: a creature made in play whose body came after it did
    /// (`made` loads it off the frame).
    pub fn recast(&mut self, id: SimId) {
        if matches!(self.members.get(&id), Some(None)) {
            self.members.remove(&id);
        }
    }

    /// Character `id` of `owner` (a creature made in play, `made`) is gone
    /// with its body: its figure and weapons go too, their blades' indices
    /// returned to retire. Its ragdoll leaves the ragdolls' world. Kept, it
    /// would lie there unseen until the scene changed, in the way of the
    /// next bodies that fall.
    pub fn forget(&mut self, (id, owner): (SimId, Owner), commands: &mut Commands) -> Vec<usize> {
        self.members.remove(&id);
        self.ragdolls.rise(id);
        self.holdings.forget((id, owner), commands)
    }

    /// The character drawn in the scene's model `body`, if it died.
    pub fn fallen_in(&self, body: usize) -> Option<SimId> {
        self.members.iter().find_map(|(&id, member)| {
            let member = member.as_ref()?;
            (member.body.model == body && member.figure.died().is_some()).then_some(id)
        })
    }

    /// The character drawn in the scene's model `body` (creature `index`,
    /// placed by the module) is gone: forgotten as `forget` does, its id
    /// returned with the blades' indices to retire.
    pub fn forget_body(
        &mut self,
        (body, index): (usize, u32),
        commands: &mut Commands,
    ) -> Option<(SimId, Vec<usize>)> {
        let id = self.members.iter().find_map(|(&id, member)| {
            member
                .as_ref()
                .is_some_and(|member| member.body.model == body)
                .then_some(id)
        })?;
        Some((id, self.forget((id, Owner::Creature(index)), commands)))
    }

    /// `rig` holding blades (`BodyRig::gripped`): lined up once per body
    /// model and grip.
    fn gripped(&mut self, rig: &BodyRig, double: bool, dual: bool) -> Option<Arc<BodyRig>> {
        let key = format!(
            "{} gripping {double} {dual}",
            rig.ir.name.to_ascii_lowercase()
        );
        if !self.rigs.contains_key(&key) {
            let blade = self.rig.sabers.of(double).dir();
            let gripped = rig.gripped(&self.rig, blade, (double, dual))?;
            self.rigs.insert(key.clone(), Arc::new(gripped));
        }
        self.rigs.get(&key).cloned()
    }

    /// A character's body: its seat's play body for a player, a creature's
    /// own (`body_in`).
    fn body(
        &mut self,
        (entity, droid): (&EntityState, bool),
        scene: &LoadedScene,
        models: &[Option<(Entity, Vec<Entity>)>],
        commands: &mut Commands,
    ) -> Option<Body> {
        match entity.kind {
            Kind::Avatar(seat) => {
                let model = self.bodies.of(seat)?;
                if let Some(body) = self.ready.remove(&model) {
                    return Some(body);
                }
                let rig = rig_of(&self.player_rigs, seat);
                self.seat_body((model, rig), droid, scene, models, commands)
            }
            Kind::Object(ObjectKind::Creature, index) => {
                let view = scene.creature_views.iter().find(|v| v.object == index)?;
                if let Some(mut body) = self.ready.remove(&view.body) {
                    if droid && matches!(body.look, Look::Clips(_)) {
                        let ir = &scene.models[view.body].ir;
                        body.doll = self.ragdolls.creature(ir, ragdoll::Material::Metal);
                    }
                    return Some(body);
                }
                self.body_in(view, droid, scene, models, commands)
            }
            _ => None,
        }
    }

    /// The body of a seat, model `model` of the scene, posed by `rig`.
    fn seat_body(
        &mut self,
        (model, rig): (usize, Option<Arc<BodyRig>>),
        droid: bool,
        scene: &LoadedScene,
        models: &[Option<(Entity, Vec<Entity>)>],
        commands: &mut Commands,
    ) -> Option<Body> {
        let head_arc_v = rig.as_ref().and_then(|rig| rig.head_arc_v);
        let head = HeadHolds {
            rigid: (rig.as_ref()).map_or_else(Default::default, |rig| rig.head_rigid.clone()),
            ..HeadHolds::default()
        };
        let gait = rig.as_ref().map(|rig| rig.gait.clone());
        let look = rig.map_or(Look::Ja, |rig| {
            let acted = match (scene.models.get(model), models.get(model)) {
                (Some(placed), Some(Some((_, nodes)))) => {
                    self.acted_cache.bind(placed, &rig.acted, nodes)
                }
                _ => Vec::new(),
            };
            Look::retargeted(rig, acted)
        });
        let mut body = self.embodied((model, look, gait, droid), head, scene, models, commands)?;
        body.head_arc_v = head_arc_v;
        Some(body)
    }

    /// The body `view` draws (a creature's own, or a disguise's): a
    /// humanoid's retargeted (each body model lined up once), any other's
    /// posed by its own clips.
    fn body_in(
        &mut self,
        view: &CreatureView,
        droid: bool,
        scene: &LoadedScene,
        models: &[Option<(Entity, Vec<Entity>)>],
        commands: &mut Commands,
    ) -> Option<Body> {
        let placed = scene.models.get(view.body)?;
        let nodes = &models.get(view.body)?.as_ref()?.1;
        let look = if view.humanoid {
            let rig = self
                .rigs
                .entry(placed.ir.name.to_ascii_lowercase())
                .or_insert_with(|| {
                    let hold = placed.clip.as_deref().map_or_else(Vec::new, finger_hold);
                    let rig = BodyRig::new(&placed.ir, &self.rig, hold);
                    let rig = rig.with_acted(view.clips.acted.clone());
                    Arc::new(rig.wearing(view.clips.loose.clone()))
                })
                .clone();
            Look::retargeted(rig, self.acted_cache.bind(placed, &view.clips.acted, nodes))
        } else {
            let shared_nodes: Arc<[Entity]> = Arc::from(nodes.as_slice());
            let bind = |clip: &Option<Arc<AnimationIr>>| {
                clip.as_ref()
                    .and_then(|clip| crate::scene::animator_shared(placed, clip, &shared_nodes))
            };
            let CreatureClips {
                pause,
                walk,
                run,
                die,
                dead,
                getup,
                acted,
                strides,
                creature,
                ..
            } = &view.clips;
            Look::Clips(Box::new(Clips {
                clips: [pause, walk, run, die, dead, getup].map(bind),
                creature: *creature,
                shown: None,
                fading: None,
                acted: self.acted_cache.bind(placed, acted, nodes),
                shows: acting::Shows::default(),
                flinch: acting::Flinch::default(),
                attack: acting::Attack::default(),
                throw: acting::Throw::default(),
                strides: *strides,
                cycles: [0.0; 2],
                cycled_ms: None,
                rest: rest_of(&placed.ir),
                held: held_nodes(&placed.ir, pause.as_deref()),
                thrown: ragdolls::thrown_nodes(
                    &placed.ir,
                    [die, dead].into_iter().filter_map(Option::as_deref),
                ),
                lean: Lean::new(view.ground_tilt),
                kneel: 0.0,
                kneel_ms: None,
            }))
        };
        let gait = crate::gait::GaitClips {
            clips: [&view.clips.pause, &view.clips.walk, &view.clips.run].map(Clone::clone),
            strides: view.clips.strides,
        };
        let head = HeadHolds {
            rigid: view.head_rigid.clone(),
            dead: view.clips.dead.clone(),
        };
        let mut body = self.embodied(
            (view.body, look, Some(gait), droid),
            head,
            scene,
            models,
            commands,
        )?;
        body.head_arc_v = view.head_arc_v;
        body.injured_anim_off = view.injured_anim_off;
        Some(body)
    }

    /// Model `model` as a body posed by `look`, with the ragdoll it falls
    /// as; one placed playing its idle clip (a creature's, a disguise's)
    /// stops playing it. `head` is what its hung head's face is bound with
    /// besides the body's clips (`face::Face::new`).
    fn embodied(
        &mut self,
        (model, look, gait, droid): (usize, Look, Option<crate::gait::GaitClips>, bool),
        head: HeadHolds,
        scene: &LoadedScene,
        models: &[Option<(Entity, Vec<Entity>)>],
        commands: &mut Commands,
    ) -> Option<Body> {
        let (root, nodes) = models.get(model)?.clone()?;
        let placed = scene.models.get(model)?;
        // Its own clips out of a fight (`gait`): a player's from its body
        // rig, a humanoid creature's (or disguise's) from its view.
        let mut look = look;
        let face = Self::face(
            (model, root),
            (&look, gait.as_ref()),
            head,
            scene,
            models,
            commands,
        );
        let hung_nodes = crate::face::hung_head(&scene.models, model).and_then(|head| {
            let (head_root, head_nodes) = models.get(head)?.as_ref()?;
            Some((*head_root, head_nodes.clone()))
        });
        let hung = crate::face::hung_head(&scene.models, model).and_then(|head| {
            let (head_root, head_nodes) = models.get(head)?.as_ref()?;
            let placed = scene.models.get(head)?;
            let hung_at = placed.hook_local.as_ref().map_or(Quat::IDENTITY, |local| {
                Transform::from_matrix(crate::scene::to_mat4(local)).rotation
            });
            Some(Hung {
                ir: &placed.ir,
                nodes: &head_nodes[..],
                hook: placed.hook?.1,
                root: (*head_root, hung_at),
            })
        });
        let head = head_bone((&placed.ir, &nodes), hung);
        // Only a humanoid body has robe skirts or capes to move.
        let loose = match &look {
            Look::Retargeted { rig, .. } => rig.loose.clone(),
            _ => None,
        }
        .map(|model| {
            let mut listed = nodes.clone();
            // A head hung later than the model was made, such as a
            // disguise's, is left out unless it has as many nodes.
            if let Some((head_root, head_nodes)) = hung_nodes
                && model.head_nodes() == Some(head_nodes.len() + 1)
            {
                listed.push(head_root);
                listed.extend(head_nodes);
            }
            crate::loose_parts::Wearer {
                model,
                nodes: listed.into(),
            }
        });
        if let Look::Retargeted { gait: bound, .. } = &mut look {
            *bound = gait.map(|clips| crate::gait::Gait::bound(placed, &clips, &nodes));
        }
        if placed.clip.is_some() {
            commands.entity(root).remove::<Animator>();
            // What the idle clip left on the nodes the retarget does not pose
            // (the weapon nodes among them) goes back to rest.
            if let Look::Retargeted { rig, .. } = &look {
                for (&node, &(_, translation, rotation)) in nodes.iter().zip(&rig.rest) {
                    commands
                        .entity(node)
                        .insert(Transform::from_translation(translation).with_rotation(rotation));
                }
            }
        }
        let legs = match &look {
            Look::Retargeted { .. } => true,
            Look::Clips(clips) => clips.lean.is_none(),
            Look::Ja => false,
        }
        .then(|| {
            let names = |at: usize| placed.ir.nodes.get(at).map(|n| n.name.as_str());
            crate::foot_plant::Legs::of(names, &rest_of(&placed.ir))
        })
        .flatten();
        if let Some(limbs) = crate::limbs::Limbs::of(&placed.ir, &nodes) {
            commands.entity(root).insert(limbs);
        }
        let doll = match &look {
            Look::Retargeted { rig, .. } => self.ragdolls.humanoid(rig),
            Look::Clips(_) => {
                let material = if droid {
                    ragdoll::Material::Metal
                } else {
                    ragdoll::Material::Flesh
                };
                self.ragdolls.creature(&placed.ir, material)
            }
            Look::Ja => None,
        };
        let steps = (scene
            .creature_files
            .get(&placed.ir.name.to_ascii_lowercase()))
        .map(|file| Arc::new(Steps::of(&placed.ir, file)));
        Some(Body {
            steps,
            root,
            nodes,
            look,
            doll,
            fell: false,
            camera: None,
            facing: None,
            bullets: [None; 2],
            height: None,
            reach: [0.0; 2],
            talk_height: None,
            head_node: None,
            head_rise: None,
            flinch_nodes: ([None; LOCATIONS], None),
            model,
            head,
            head_arc_v: None,
            legs,
            face,
            playing: ((scene.own_fx.iter())
                .any(|own| own.model == model && matches!(own.plays, crate::viewer::Plays::Body))
                || !crate::ground_shake::animation_shakes(scene.area_data.mods(), &placed.ir.name)
                    .is_empty())
            .then(Vec::new),
            loose,
            drawn: Vec::new(),
            injured_anim_off: false,
        })
    }

    /// The face of the head hung on body model `model` (`face::Face`),
    /// bound to every KOTOR clip `look` and its `gait` play, the gait's
    /// standing clip where none plays and its dead one once dead; the
    /// head's own idle loop stops, as the body's does.
    fn face(
        (model, root): (usize, Entity),
        (look, gait): (&Look, Option<&crate::gait::GaitClips>),
        holds: HeadHolds,
        scene: &LoadedScene,
        models: &[Option<(Entity, Vec<Entity>)>],
        commands: &mut Commands,
    ) -> Option<crate::face::Face> {
        let head = crate::face::hung_head(&scene.models, model)?;
        let (head_root, nodes) = models.get(head)?.as_ref()?;
        let placed = scene.models.get(head)?;
        if placed.clip.is_some() {
            commands.entity(*head_root).remove::<Animator>();
        }
        let gaits = gait
            .into_iter()
            .flat_map(|gait| gait.clips.iter().flatten());
        let (acted, own): (&acting::Bound, Vec<&Animator>) = match look {
            Look::Retargeted { acted, .. } => (acted, Vec::new()),
            Look::Clips(clips) => (&clips.acted, clips.clips.iter().flatten().collect()),
            Look::Ja => return None,
        };
        let clips = (acted.iter().map(|(_, animator)| animator))
            .chain(own)
            .map(Animator::clip)
            .chain(gaits);
        let standing = gait.and_then(|gait| gait.clips[0].as_ref());
        crate::face::Face::new(
            (placed, nodes),
            clips,
            [standing, holds.dead.as_ref()],
            &holds.rigid,
            crate::stance::phase(root),
        )
    }

    /// `body`'s nodes the views find its character `id` by: its hit
    /// locations' (into `hitboxes`) and its `camerahook`, the body model's
    /// else the one of the head hung on it (`models` the scene's, by
    /// index); and the hands its weapons hang from, and where it carries one
    /// not in hand if it `carries` (the players' characters and their
    /// party; everyone else's stay in hand, `Hands::carries`). A `droid`'s head, or one its
    /// models name as a helmet (`bolt_hits::armoured_head`), is armour, and
    /// bolts may burn it (`Hitboxes::1`).
    fn fit(
        &self,
        (id, carries, droid): (SimId, bool, bool),
        body: &mut Body,
        scene: &LoadedScene,
        models: &[Option<(Entity, Vec<Entity>)>],
        hitboxes: &mut Hitboxes,
    ) -> Hands {
        let ir = &scene.models[body.model].ir;
        let node = |name: &str| {
            let node = ir.node_index(name)?;
            body.nodes.get(node).copied()
        };
        let spots =
            Location::ALL.map(|location| spot(location).nodes.iter().find_map(|name| node(name)));
        hitboxes.0.insert(id, spots);
        let head_hook = ir.node_index(hooks::HEAD_HOOK);
        let mut names = std::iter::once(ir.name.as_str()).chain(
            (scene.models.iter())
                .filter(|placed| {
                    (placed.hook).is_some_and(|(on, at)| on == body.model && Some(at) == head_hook)
                })
                .map(|placed| placed.ir.name.as_str()),
        );
        if droid || names.any(crate::bolt_hits::armoured_head) {
            hitboxes.1.insert(id);
        } else {
            hitboxes.1.remove(&id);
        }
        let index = |name: &str| ir.node_index(name).filter(|&at| at < body.nodes.len());
        body.flinch_nodes = (
            Location::ALL.map(|location| spot(location).nodes.iter().find_map(|name| index(name))),
            index(UPPER_TORSO),
        );
        body.camera = node(hooks::CAMERA_HOOK).map(CameraHook::Own).or_else(|| {
            hung_camera(body.model, scene, models)
                .map(|(node, rest)| CameraHook::Hung { node, rest })
        });
        body.bullets = BULLET_NODES.map(node);
        body.height = model_height(body.model, scene);
        if matches!(body.look, Look::Clips(_)) {
            body.reach = model_reach(&scene.models[body.model]);
        }
        body.talk_height = talk_height(body.model, scene);
        let head = spot(Location::Head)
            .nodes
            .iter()
            .find_map(|name| ir.node_index(name));
        body.head_node = head.and_then(|at| body.nodes.get(at).copied());
        body.head_rise = body.height.zip(head).map(|(top, at)| {
            top - crate::scene::to_mat4(&ir.nodes[at].world)
                .transform_point3(Vec3::ZERO)
                .z
        });
        let ja = matches!(body.look, Look::Ja);
        let ja_hands = ja.then_some(&self.rig.hands);
        let stowed = |stow| {
            weapons::stow_nodes(ir, ja, stow).map(|at| {
                at.filter(|_| carries)
                    .and_then(|(node, place)| Some((*body.nodes.get(node)?, place)))
            })
        };
        Hands {
            carries,
            held: weapons::hand_nodes(ir, ja_hands).map(|hand| {
                let (node, local) = hand?;
                Some((
                    *body.nodes.get(node)?,
                    Transform::from_matrix(crate::scene::to_mat4(&local)),
                ))
            }),
            hips: stowed(Stow::Hip),
            thighs: stowed(Stow::Thigh),
            holsters: weapons::stow_nodes(ir, ja, Stow::Thigh).map(|at| at.filter(|_| carries)),
            backs: stowed(Stow::Back),
            staffs: stowed(Stow::Staff),
            // Measured only for a body that carries its weapons: the
            // measurement reads the body's whole skin.
            hip: (carries && !ja)
                .then(|| crate::hilt_stow::HipRig::cached(ir))
                .flatten()
                .and_then(|rig| crate::hilt_stow::HipMount::of(rig, &body.nodes)),
        }
    }

    /// Follows the characters' snapshot at `time_ms`: all of them, those
    /// but `skip`, or only `only`; each look readies for the weapon out,
    /// and holds it ready only while it is out (`weapons::armed`).
    pub fn follow(
        &mut self,
        (snapshot, level): (&Snapshot, &sim::Level),
        skip: Option<SimId>,
        only: Option<SimId>,
    ) {
        let fought = fought(Some(snapshot));
        let objects = Instances::in_snapshot(level, snapshot);
        let stances = level.anims().stances();
        let seated: Vec<SimId> = (0..snapshot.seats())
            .filter_map(|seat| snapshot.body(Seat(seat)).map(|body| body.id))
            .collect();
        let own_looked = self.eye.and_then(|_| me(snapshot, self.seat));
        for entity in &snapshot.entities {
            if skip == Some(entity.id) || only.is_some_and(|only| only != entity.id) {
                continue;
            }
            if let Some(Some(member)) = self.members.get_mut(&entity.id) {
                let fallback_sheet;
                let held = match sheet_opt(entity, &objects) {
                    Some(s) => s,
                    None => {
                        fallback_sheet = Sheet::commoner();
                        &fallback_sheet
                    }
                };
                let out = weapon_in_hand(entity, held);
                let gun_sig = held.weapons.map(|w| w.map(|w| w.base_item));
                if member.figure.gun_sig.is_some_and(|was| was != gun_sig) {
                    member.figure.shots = crate::recoil::Shots::NONE;
                }
                member.figure.gun_sig = Some(gun_sig);
                member.figure.looked = own_looked == Some(entity.id);
                let equipped = held.weapons.iter().any(Option::is_some);
                member.figure.equipped = equipped;
                let armed = entity.fighter.as_ref().is_none_or(|f| {
                    let targeted = fought.contains(&entity.id);
                    weapons::armed(f, snapshot.time_ms as f64, targeted, equipped)
                });
                member.figure.ready = ready_anim(out);
                member.figure.wield = held.wield_number();
                member.figure.launcher = held.gear.has(sim::combat::gear::traits::WRIST_LAUNCHER);
                member.figure.breath.wield = stance::wield(out, held, &self.wields);
                // The body looked through blends its gaits slower with a
                // blade in hand (`Figure::adopt`).
                member.figure.smooth_gaits = member.figure.looked
                    && matches!(
                        out.delivery,
                        sim::combat::Delivery::Saber(_) | sim::combat::Delivery::Melee
                    );
                // Only the body looked through shows its held block in one
                // pose (`fp_block`).
                member.figure.block_pose = entity
                    .fighter
                    .as_ref()
                    .filter(|_| member.figure.looked)
                    .and_then(|f| {
                        crate::fp_block::pose(level.anims(), f, crate::fp_tune::get().block)
                    });
                member.figure.follow(
                    &self.rig,
                    (snapshot.time_ms, snapshot.saber_rules, stances),
                    entity,
                    (armed, seated.contains(&entity.id)),
                );
            }
        }
    }

    /// Steers every figure at `ms`, `frame_ms` after the last step; those
    /// in `close` read their torso's motion.
    pub fn steer(
        &mut self,
        history: &[Arc<Snapshot>],
        ms: f64,
        frame_ms: f32,
        close: &[SimId],
        own: Option<&Own<'_>>,
    ) {
        self.steer_filtered(history, ms, frame_ms, close, own, |_| true);
    }

    /// Steers figures matching `include` at `ms`, `frame_ms` after the last
    /// step.
    pub fn steer_filtered(
        &mut self,
        history: &[Arc<Snapshot>],
        ms: f64,
        frame_ms: f32,
        close: &[SimId],
        own: Option<&Own<'_>>,
        mut include: impl FnMut(SimId) -> bool,
    ) {
        let rig = &self.rig;
        let steer = |(id, member): &mut (SimId, &mut Member)| {
            if let Some(at) = steered(history, *id, ms, own) {
                (member.figure).steer(rig, &at, ms, frame_ms, close.contains(id));
            }
        };
        let mut steering: Vec<(SimId, &mut Member)> = (self.members.iter_mut())
            .filter(|(id, _)| include(**id))
            .filter_map(|(&id, member)| Some((id, member.as_mut()?)))
            .collect();
        // Each figure steers by itself, so from `PARALLEL_FROM` on they are
        // shared out over the compute threads, a few to a task.
        let parallel = steering.len() >= PARALLEL_FROM;
        match ComputeTaskPool::try_get().filter(|_| parallel) {
            Some(pool) => {
                let size = steering.len().div_ceil(pool.thread_num() * 4).max(1);
                pool.scope(|scope| {
                    for chunk in steering.chunks_mut(size) {
                        scope.spawn(async move { chunk.iter_mut().for_each(steer) });
                    }
                });
            }
            None => steering.iter_mut().for_each(steer),
        }
    }

    /// The keyframed sounds every JA-animated figure passed since the last
    /// step, at `ms`, by character.
    pub fn keyframed(&mut self, ms: f64) -> Vec<(SimId, Keyed)> {
        self.keyframed_filtered(ms, |_| true)
    }

    /// Keyframed sounds for figures matching `include` since the last step.
    pub fn keyframed_filtered(
        &mut self,
        ms: f64,
        mut include: impl FnMut(SimId) -> bool,
    ) -> Vec<(SimId, Keyed)> {
        let events = self.rig.events.clone();
        let mut out = Vec::new();
        for (&id, member) in &mut self.members {
            if !include(id) {
                continue;
            }
            let Some(member) = member else { continue };
            if matches!(member.body.look, Look::Clips(_)) {
                continue;
            }
            let mut passed = Vec::new();
            member.figure.keyframed(&self.rig, ms, &events, &mut passed);
            out.extend(passed.into_iter().map(|keyed| (id, keyed.clone())));
        }
        out
    }

    /// The events each figure's KOTOR clip passed as it was drawn since
    /// the last call (`clip_events`), by character.
    pub fn heard(&mut self) -> Vec<(SimId, crate::clip_events::Heard)> {
        self.members
            .iter_mut()
            .filter_map(|(&id, member)| Some((id, member.as_mut()?)))
            .flat_map(|(id, member)| member.heard.drain(..).map(move |heard| (id, heard)))
            .collect()
    }

    /// The characters to pose this frame. The first is the camera's
    /// player. Next come the nearest others to `eye` (game space, metres)
    /// within `POSE_RANGE` that can show in the view, up to `POSED` in all.
    /// A character can show when it stands within `NEAR_POSED` of the
    /// camera, or when its shadow or saber light can fall in what `sees`
    /// (the camera's view, in Bevy's space) takes in (`CASTS_RADIUS`). Next
    /// come the `POSED_IN_VIEW` nearest of the rest within `FAR_RANGE` that
    /// the view takes in. A small one among them is posed only once
    /// `SMALL_GAP` has passed since its last pose. Last comes a
    /// `FAR_EVERY`th of the others within `FAR_RANGE`, in turn. `zoom` is
    /// the vertical scale of the camera's projection (`1 / tan(fov / 2)`),
    /// when it has a perspective.
    pub fn nearest(
        &mut self,
        history: &[Arc<Snapshot>],
        ms: f64,
        (eye, sees, zoom): (Vec3, Option<&Frustum>, Option<f32>),
        me: Option<SimId>,
        origin: Option<&crate::scene::RenderOrigin>,
    ) -> Vec<SimId> {
        self.camera = sees.map(|_| eye);
        let mut near: Vec<(f32, SimId, Vec3, f32)> = self
            .members
            .iter()
            .filter(|&(&id, _)| Some(id) != me)
            .filter_map(|(&id, member)| {
                let height = member.as_ref()?.body.height.unwrap_or(STANDING_M);
                let at = Vec3::from_array(origin_at(history, id, ms)?) * UNIT;
                let distance = at.distance(eye);
                (distance <= FAR_RANGE).then_some((distance, id, at, height))
            })
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        self.near_feet.clear();
        self.near_feet.extend(me);
        let every_frame = POSED - usize::from(me.is_some());
        // Whether a sphere of `radius` about a character's middle meets
        // the view.
        let seen = |at: Vec3, radius: f32| {
            sees.is_none_or(|sees| {
                let middle = crate::scene::to_bevy_world(at + Vec3::Z, origin);
                let sphere = Sphere {
                    center: middle.into(),
                    radius,
                };
                sees.intersects_sphere(&sphere, true)
            })
        };
        let small = |distance: f32, height: f32| {
            zoom.is_some_and(|zoom| height * zoom / (2.0 * distance) < SMALL_SHARE)
        };
        let small_posed = &mut self.small_posed;
        let now = std::time::Instant::now();
        small_posed.retain(|id, _| near.iter().any(|&(_, near, ..)| near == *id));
        self.round = self.round.wrapping_add(1);
        let round = self.round;
        let mut posed: Vec<SimId> = me.into_iter().collect();
        let (mut close, mut in_view) = (0, 0);
        for &(distance, id, at, height) in &near {
            let shows = distance <= NEAR_POSED || seen(at, CASTS_RADIUS);
            if close < every_frame && distance <= POSE_RANGE && shows {
                close += 1;
                self.near_feet.push(id);
                posed.push(id);
            } else if in_view < POSED_IN_VIEW && seen(at, IN_VIEW_RADIUS) {
                if !small(distance, height) {
                    small_posed.remove(&id);
                } else if small_posed
                    .get(&id)
                    .is_some_and(|&was| now.duration_since(was) < SMALL_GAP)
                {
                    continue;
                } else {
                    small_posed.insert(id, now);
                }
                in_view += 1;
                posed.push(id);
            } else if (id.0 as usize + round).is_multiple_of(FAR_EVERY) {
                // Turns by id, which stays put as the order by distance shifts.
                posed.push(id);
            }
        }
        posed
    }

    /// Every drawn character as it stands at `ms`, for dumps: who it is,
    /// how its body is posed, where it stands, what it plays, its health.
    pub fn roster(
        &self,
        history: &[Arc<Snapshot>],
        ms: f64,
        level: &sim::Level,
    ) -> serde_json::Value {
        let Some(newest) = history.last() else {
            return serde_json::Value::Null;
        };
        let objects = Instances::in_snapshot(level, newest);
        let rows = self.members.iter().filter_map(|(&id, member)| {
            let member = member.as_ref()?;
            let (entity, at) = (entity(newest, id)?, blended(history, id, ms)?);
            let who = match entity.kind {
                // An object by its tag; a companion a guest drives as its
                // seat's player too.
                Kind::Object(_, index) => {
                    let tag = objects
                        .tag(index)
                        .map_or_else(|| format!("#{index}"), str::to_string);
                    match entity.fighter.and_then(|fighter| fighter.mind.driver) {
                        Some(seat) => format!("player {} ({tag})", seat.0),
                        None => tag,
                    }
                }
                Kind::Avatar(seat) => format!("player {}", seat.0),
                _ => String::new(),
            };
            let soles = (soles(at.origin) * 100.0)
                .round()
                .to_array()
                .map(|v| v / 100.0);
            let (look, clip) = match &member.body.look {
                Look::Retargeted {
                    gait, acted, shows, ..
                } => (
                    "retargeted",
                    Some(serde_json::json!({
                        "gait": gait.as_ref().map(|gait| gait.facts()),
                        "breath": member.figure.breath.weight(),
                        // How much of each scripted or engine clip shows
                        // over the pose (a mine's disarm, Security).
                        "acted": shows
                            .shown(acted, ms, (member.figure.breath.wield, None))
                            .map(|(clip, _, weight)| (clip.clip().name.clone(), weight))
                            .collect::<Vec<_>>(),
                    })),
                ),
                Look::Ja => ("ja", None),
                Look::Clips(clips) => (
                    "kotor clips",
                    Some(clips.facts(ms, member.figure.breath.wield)),
                ),
            };
            // Every character drawn holds its weapons (none, some).
            let drawn = self.holdings.wielded(id)?.drawn();
            Some(serde_json::json!({
                "id": id.0,
                "who": who,
                "look": look,
                "soles_m": soles,
                "legs_yaw": member.figure.yaw(),
                "head_yaw": member.figure.head.yaw,
                "head_pitch": member.figure.head.pitch,
                // Its glance at a player passing near (`head_look::Glance`).
                "glance": member.figure.glance.facts(),
                // Its feet planted on the floor (`foot_plant`): how far it is
                // lowered, each foot's offset and tilt (degrees).
                "feet": member.figure.feet.facts(),
                "view": at.view,
                "legs": at.state.legs.anim.name(),
                "torso": at.state.torso.anim.name(),
                "acting": at.fighter.and_then(|f| f.acting).map(|a| {
                    serde_json::json!({ "animation": a.animation, "since": a.since, "ms": a.ms })
                }),
                // A hold on it: what holds it, until when.
                "held": at.fighter.filter(|f| f.force.stunned(ms as u64)).map(|f| {
                    (format!("{:?}", f.force.hold), f.force.stunned_until)
                }),
                // The last hold's kind and end, over or not.
                "last_hold": at.fighter.map(|f| (format!("{:?}", f.force.hold), f.force.stunned_until)),
                // Its movement's base speed (units a second).
                "base_speed": at.state.run_speed,
                "velocity": at.state.velocity,
                // The visuals lasting on it (row, until).
                "visuals": at.fighter.map(|f| {
                    f.effects.visuals(ms as u64).map(|(row, until, _)| (row, until)).collect::<Vec<_>>()
                }),
                "alive": at.alive,
                "hp": entity.fighter.map(|f| f64::from(f.hp) / 100.0),
                "weapons": drawn.shown,
                "blades_lit": drawn.lit,
                "weapons_powered": drawn.powered,
                "saber_away": drawn.away,
                "clip": clip,
                "disguised": member.own.is_some(),
            }))
        });
        serde_json::Value::Array(rows.collect())
    }

    /// Each drawn character's lit blades in hand last frame
    /// (`weapons::Drawn::blades`).
    pub fn blades_in_hand(&self) -> impl Iterator<Item = (SimId, &[(usize, usize)])> {
        self.members.iter().filter_map(|(&id, member)| {
            member.as_ref()?;
            let blades = &self.holdings.wielded(id)?.drawn().blades;
            (!blades.is_empty()).then_some((id, blades.as_slice()))
        })
    }

    /// Weapons shown and blades lit last frame, over every character.
    pub fn arms_drawn(&self) -> (usize, usize) {
        self.members
            .iter()
            .filter(|(_, member)| member.is_some())
            .filter_map(|(&id, _)| self.holdings.wielded(id).map(Wielded::drawn))
            .fold((0, 0), |(shown, lit), drawn| {
                (shown + drawn.shown.len(), lit + drawn.lit)
            })
    }

    /// Notes the speaker and listener of each line of `snapshot`'s
    /// conversations whose DLG hides items (S8), and forgets those of a
    /// conversation that has ended. Nothing to do, and nothing allocated,
    /// while none is under way.
    fn note_unequipped(&mut self, snapshot: Option<&Snapshot>, level: &sim::Level) {
        let talks = snapshot.map_or(&[][..], |snapshot| &snapshot.talk.conversations[..]);
        self.unequipped.retain(|kept| {
            talks
                .iter()
                .any(|talk| talk.owner == kept.owner && talk.dialog == kept.dialog)
        });
        let Some(snapshot) = snapshot else {
            return;
        };
        let mut objects = None;
        for talk in talks {
            let Some(dlg) = snapshot.talk.dialogue(talk, level) else {
                continue;
            };
            // `UnequipHItem` hides the head item, not the weapons (TSL's
            // executable hides a creature's equipped head item for it):
            // `headgear::TalkHides`.
            if !dlg.unequip_items {
                continue;
            }
            let LinePair {
                speaker, listener, ..
            } = line_pair(snapshot, talk);
            for who in [speaker, listener] {
                let noted = self.unequipped.iter().any(|kept| {
                    kept.who == who && kept.owner == talk.owner && kept.dialog == talk.dialog
                });
                if !noted {
                    let weapons =
                        weapons_held(snapshot, level, &mut objects, who).unwrap_or([None, None]);
                    self.unequipped.push(Unequipped {
                        owner: talk.owner,
                        dialog: talk.dialog.clone(),
                        who,
                        hide: Hide::All,
                        weapons,
                    });
                }
            }
        }
        // A weapon equipped since a body was noted, or powered/lit for the
        // scene (SetLightsaberPowered, fake combat, or a lightsaber training
        // animation), is drawn.
        for kept in &mut self.unequipped {
            let now = weapons_held(snapshot, level, &mut objects, kept.who);
            let lit = snapshot
                .get(kept.who)
                .and_then(|entity| entity.fighter)
                .is_some_and(|fighter| {
                    fighter.saber.on
                        || fighter.sheath == sim::combat::Sheath::Lit
                        || fighter.faking(snapshot.time_ms)
                });
            kept.hide = if lit || now.is_some_and(|now| now != kept.weapons) {
                Hide::None
            } else {
                Hide::All
            };
        }
    }

    /// Pins conversation speakers for transition probes (`transition_probes`).
    #[cfg(feature = "probes")]
    pub(crate) fn probe_talk(&mut self, talks: Vec<(u32, SimId, u64)>) {
        self.talking = talks
            .into_iter()
            .map(|(id, who, since)| Talking { id, who, since })
            .collect();
        self.talking_pinned = true;
    }

    /// Notes each conversation's speaker in `snapshot` (`speakers`): since
    /// its first line of those it says running, so its talk loops on through
    /// them; forgets those of a conversation that has ended.
    fn note_talking(&mut self, snapshot: Option<&Snapshot>, level: &sim::Level) {
        #[cfg(feature = "probes")]
        if self.talking_pinned {
            return;
        }
        let speakers = snapshot.map_or_else(Vec::new, |snapshot| speakers(snapshot, level));
        let talking = speakers.into_iter().map(|(talk, who)| {
            let since = self
                .talking
                .iter()
                .find(|kept| kept.id == talk.id && kept.who == who)
                .map_or(talk.shown_ms, |kept| kept.since);
            Talking {
                id: talk.id,
                who,
                since,
            }
        });
        self.talking = talking.collect();
    }

    /// Places every drawn character at `ms`, poses those in `posing` (a
    /// gripping hand reaching for its blade in `reach`, as the sim has it,
    /// unless `quirks`), and draws what they hold. A character's death is a
    /// ragdoll (`ragdolls`) falling in `level`: posed while it falls, left
    /// as it lies once still. What the camera's player's retarget gave,
    /// for its trace.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        (history, level): (&[Arc<Snapshot>], &sim::Level),
        ms: f64,
        (posing, reach): (&[SimId], &Reaching),
        me: Option<SimId>,
        own: Option<&Own<'_>>,
        transforms: &mut Query<&mut Transform>,
        props: &mut Props,
    ) -> Option<Posed> {
        let started = std::time::Instant::now();
        let mut arms = std::time::Duration::ZERO;
        let mut mine = None;
        // Whom the living are fighting: they have their weapons out.
        let newest = history.last().map(|newest| &**newest);
        let fought = fought(newest);
        let held = newest.is_some_and(Snapshot::holds_world);
        let rules = newest.map_or(SaberRules::Ja, |newest| newest.saber_rules);
        let states = newest.and_then(|newest| level.states_in(newest));
        let prev_rig_mode = self.odyssey_anim.mode();
        let sim_modes = level.sim_mode_specs();
        let rig_mode = match newest {
            Some(newest) => self
                .odyssey_anim
                .sync_mode_from_snapshot(newest, &sim_modes, ms),
            None => prev_rig_mode,
        };
        if rig_mode != prev_rig_mode {
            let members = &self.members;
            self.odyssey_anim
                .retain_actors(|id| members.get(&id).is_some_and(Option::is_some));
            for (&id, member) in &self.members {
                let Some(member) = member else {
                    continue;
                };
                crate::odyssey_anim::begin_actor_transition(
                    &mut self.odyssey_anim,
                    id,
                    prev_rig_mode,
                    rig_mode,
                    ms,
                    &member.body.nodes,
                    &*transforms,
                );
            }
        }
        let odyssey_native = rig_mode == crate::odyssey_anim::AnimationRigMode::OdysseyNative;
        self.note_unequipped(newest, level);
        self.note_talking(newest, level);
        let riding = newest.map_or_else(BTreeMap::new, |newest| {
            crate::vehicle_use::poses(newest, self.ship.as_ref(), level.vehicles())
        });
        let on_stunt = newest
            .filter(|newest| !newest.talk.conversations.is_empty())
            .map_or_else(Vec::new, |newest| {
                let objects = Instances::in_snapshot(level, newest);
                (newest.talk.conversations.iter())
                    .flat_map(|talk| on_stunts(newest, level, &objects, talk))
                    .collect()
            });
        let head_look = head_look::enabled();
        let looks = if head_look {
            history
                .last()
                .map_or_else(Vec::new, |newest| looks(newest, level))
        } else {
            Vec::new()
        };
        // Where each body's head stood last frame relative to its soles
        // (or its rest height before the first pose): where others look.
        let heads: BTreeMap<SimId, Vec3> = (self.members.iter())
            .filter_map(|(&id, member)| {
                let member = member.as_ref()?;
                let offset = member
                    .last_head_offset
                    .or_else(|| Some(Vec3::Z * member.body.head_height()?))?;
                Some((id, offset))
            })
            .collect();
        let head_world = |id: SimId, origin: [f32; 3]| {
            soles(origin)
                + heads
                    .get(&id)
                    .copied()
                    .unwrap_or(Vec3::Z * head_look::HEAD_M)
        };
        // The players a party member may glance at (`head_look::Glance`):
        // each seat's body, living and not in stealth or hidden, at its head.
        let players: Vec<(SimId, Vec3)> = if head_look {
            newest.map_or_else(Vec::new, |newest| {
                head_look::players(newest, |id| {
                    Some(head_world(id, origin_for(history, id, ms, own)?))
                })
            })
        } else {
            Vec::new()
        };
        // A creature's head arc (`appearance.2da`'s `head_arc_h`), its
        // instances read once, when a party member may glance.
        let objects = std::cell::OnceCell::new();
        // The party members a fight is near. Their guns stay ready. Cached per
        // newest snapshot tick so rendering multiple frames per tick skips
        // recomputing and allocating the set.
        if let Some(newest) = newest {
            if self
                .embattled_cache
                .as_ref()
                .is_none_or(|&(tick, _)| tick != newest.tick)
            {
                let computed = embattled(newest, level, || {
                    objects.get_or_init(|| Instances::in_snapshot(level, newest))
                });
                self.embattled_cache = Some((newest.tick, computed));
            }
        } else {
            self.embattled_cache = None;
        }
        self.grenade_shown = None;
        let glance_arc = |newest: &Snapshot, entity: &EntityState| {
            let objects = objects.get_or_init(|| Instances::in_snapshot(level, newest));
            Some(objects.of_entity(entity)?.body?.head_arc_h)
        };
        if self.floor_states != states {
            for member in self.members.values_mut().flatten() {
                member.floor = None;
                member.figure.feet.forget();
            }
            self.floor_states.clone_from(&states);
        }
        self.body_clips.clear();
        self.posed_feet.clear();
        self.walkers.clear();
        self.steppers.clear();
        self.clip_step_walkers.clear();
        self.worn.clear();
        let seat_bodies: Vec<SimId> = newest.map_or_else(Vec::new, |newest| {
            (0..newest.seats())
                .filter_map(|seat| Some(newest.body(Seat(seat))?.id))
                .collect()
        });
        let render_ms = ms;
        let peer_catalogs: BTreeMap<SimId, crate::odyssey_anim::OdysseyClipCatalog> = newest
            .filter(|newest| odyssey_native && !newest.combat_exchanges.is_empty())
            .map(|newest| {
                let mut needed = std::collections::BTreeSet::new();
                for ex in &newest.combat_exchanges {
                    needed.insert(ex.attacker);
                    if let Some(def) = ex.defender {
                        needed.insert(def);
                    }
                }
                needed
                    .into_iter()
                    .filter_map(|actor_id| {
                        let member = self.members.get(&actor_id)?.as_ref()?;
                        Some((actor_id, actor_catalog(member)))
                    })
                    .collect()
            })
            .unwrap_or(BTreeMap::new());
        let mut placing = Vec::new();
        for (&id, member) in &mut self.members {
            let Some(member) = member else {
                continue;
            };
            let at = match blended_for(history, id, ms, own) {
                Some(at) => {
                    member.gone = at.dead.then_some(at);
                    at
                }
                // Taken away dead: its death plays on where it lay.
                None => match member.gone.filter(|_| member.playing_death(ms)) {
                    Some(at) => at,
                    None => continue,
                },
            };
            // Some biped creatures also have leg chains for planting.
            if at.alive
                && matches!(member.body.look, Look::Retargeted { .. })
                && let Some(legs) = &member.body.legs
            {
                let [x, y, _] = at.state.velocity;
                self.walkers.insert(
                    id,
                    crate::footprints::Walker {
                        at: soles(at.origin).truncate(),
                        sole_z: soles(at.origin).z,
                        grounded: at.state.ground.is_some(),
                        run: x.hypot(y) * UNIT > 3.0,
                        scale: legs.boot_scale(),
                        feet: None,
                    },
                );
            }
            let blasted = blasted(&at, ms);
            if at.alive && blasted.is_none() {
                self.ragdolls.rise_eased(id, ms);
            }
            let still = self.ragdolls.still(id);
            let shared_ms = ms;
            let ms = match own {
                Some(own) if own.id == id => own.ms,
                _ => ms,
            };
            let exchanges = newest.map_or(&[][..], |snap| snap.combat_exchanges.as_slice());
            let snap_ms = newest.map_or(ms as u64, |snap| snap.time_ms);
            let hiding_weapons = at.fighter.as_ref().is_some_and(|f| {
                if odyssey_native {
                    acting::hides_weapons_odyssey(f, ms, exchanges, id, snap_ms)
                } else {
                    acting::hides_weapons(f, ms)
                }
            });
            let armed = at.fighter.as_ref().is_none_or(|f| {
                weapons::armed_for(
                    f,
                    ms,
                    fought.contains(&id),
                    member.figure.equipped,
                    hiding_weapons,
                )
            });
            let reach = reach
                .get(&id)
                .filter(|_| !self.rig.quirks)
                .map_or(&[][..], Vec::as_slice);
            // Only the dead and the blasted fall as ragdolls: the downed
            // must get up, and one dying in place lies as its clip leaves it.
            let in_place = dying_in_place(&at);
            let falls = (at.dead || blasted.is_some()) && member.body.doll.is_some() && !in_place;
            member.body.fell |= falls;
            let death_plays = member.playing_death(ms);
            // Holstered guns drawn or put away as the body readies them
            // (`draw_anim`): only a body that carries them.
            let holsters = self
                .holdings
                .wielded(id)
                .map_or([None; 2], Wielded::holsters);
            let readied = armed && at.alive;
            member.figure.readied = readied;
            member.figure.embattled = self
                .embattled_cache
                .as_ref()
                .is_some_and(|(_, set)| set.contains(&id));
            let drawn = if holsters.iter().any(Option::is_some) {
                Some(member.figure.drawing.step(readied, ms))
            } else {
                // No holstered gun (another weapon, or none): the track
                // starts over, holstered, so nothing it held lingers (a
                // torso kept up) and a pistol taken out next is drawn.
                member.figure.drawing = crate::draw_anim::Drawing::at(false);
                None
            };
            // Whom it looks at: whom its line pairs it with in a
            // conversation, at that one's head; else, a party member out of
            // a fight, a player passing near (`Glance`).
            let head_of = |other: SimId| {
                Some(head_world(
                    other,
                    origin_for(history, other, render_ms, own)?,
                ))
            };
            let arc_v = member.body.head_arc_v.unwrap_or(head_look::PITCH_ARC_DEG);
            let talk_look = if head_look {
                looks
                    .iter()
                    .filter(|_| !still && at.alive && blasted.is_none())
                    .find(|look| look.0 == id)
                    .and_then(|&(_, other, arc)| {
                        Some(Gaze {
                            at: head_of(other)?,
                            arc: (arc, arc_v),
                            speed: head_look::TALK_TURN_DEG_S,
                        })
                    })
            } else {
                None
            };
            let glancing = newest.filter(|_| head_look).and_then(|newest| {
                let entity = entity(newest, id)?;
                let player = matches!(entity.kind, Kind::Avatar(_)) || newest.played(entity);
                let in_party = newest.in_party(entity);
                let is_npc =
                    matches!(entity.kind, Kind::Object(ObjectKind::Creature, _)) && !player;
                if !in_party && !is_npc {
                    return None;
                }
                let range = if in_party {
                    head_look::GLANCE_M
                } else {
                    head_look::CLOSE_GLANCE_M
                };
                let eyes = head_world(id, at.origin);
                if !member.figure.glance.active()
                    && !(players.iter())
                        .any(|&(_, head)| head.distance_squared(eyes) <= range * range)
                {
                    return None;
                }
                let in_talk = newest.talk.conversations.iter().any(|c| {
                    let who = script_ncs::vm::ObjectId(id.0);
                    c.holds(who) || c.speaker == who || c.owner == who
                });
                let now = newest.time_ms;
                let able = entity.fighter.as_ref().is_none_or(|f| {
                    f.can_defend(now)
                        && f.grapple.is_none()
                        && !f.in_combat(now)
                        && f.target.is_none()
                        && !f.covert.stealth
                        && !f.hidden
                        && f.acting.is_none_or(|a| !a.playing(now))
                        && held_clip(f, ms, matches!(member.body.look, Look::Retargeted { .. }))
                            .is_none()
                });
                let friendly = in_party
                    || !head_look::hostile_to_party(
                        newest,
                        level,
                        objects.get_or_init(|| Instances::in_snapshot(level, newest)),
                        entity,
                        None,
                    );
                let free = talk_look.is_none()
                    && !in_talk
                    && !held
                    && !newest.in_combat
                    && !still
                    && at.alive
                    && blasted.is_none()
                    && !armed
                    && !player
                    && !fought.contains(&id)
                    && able
                    && friendly;
                let arc_h = glance_arc(newest, entity).filter(|arc| *arc > 0.0)?;
                let facing = member.figure.yaw().unwrap_or(at.view[1]);
                let mut sees =
                    |from: Vec3, to: Vec3| head_look::in_sight(level, states.as_deref(), from, to);
                let (_, at) = member.figure.glance.follow(
                    ms,
                    free,
                    range,
                    (eyes, facing),
                    &players,
                    &mut sees,
                )?;
                Some(Gaze {
                    at,
                    arc: (
                        arc_h.min(head_look::GLANCE_ARC_DEG.0),
                        arc_v.min(head_look::GLANCE_ARC_DEG.1),
                    ),
                    speed: head_look::GLANCE_TURN_DEG_S,
                })
            });
            let look = talk_look.or(glancing);
            // The bolts that struck it lately, while it lives.
            let flinches: Vec<Flinch> = if self.bolt_hits.is_empty() || still || !at.alive {
                Vec::new()
            } else {
                (self.bolt_hits.iter())
                    .filter(|hit| hit.victim == id)
                    .map(|hit| (hit.location, hit.way, hit.ms as f32))
                    .collect()
            };
            // The own gun seen from behind aims at the point under the
            // crosshair, found only while a gun is out.
            let seen_from_behind = Some(id) == me && self.eye.is_none();
            let sighted = (!still && seen_from_behind && armed && at.alive)
                .then_some(newest)
                .flatten()
                .filter(|_| self.holdings.wielded(id).is_some())
                .map(|newest| {
                    let mut player = at.state;
                    player.view = at.view;
                    player.origin = at.origin;
                    crate::aim_pose::sighted((level, states.as_deref()), newest, id, &player)
                });
            let staged = newest.is_some_and(|newest| {
                on_stunt.contains(&id)
                    || entity(newest, id).is_some_and(|e| in_animated_cut(newest, level, e))
            });
            let odyssey = newest
                .filter(|_| odyssey_native)
                .map(|newest| {
                    let objects = objects.get_or_init(|| Instances::in_snapshot(level, newest));
                    let is_k1 = level.game() != sim::combat::passive::Game::Tsl;
                    let free_look = Some(id) == me && self.eye.is_some();
                    odyssey_clips(
                        &mut self.odyssey_anim,
                        (newest, objects),
                        member,
                        id,
                        (is_k1, free_look),
                        ms,
                        &peer_catalogs,
                    )
                })
                .unwrap_or(OdysseyClips::NONE);
            placing.push(Placing {
                id,
                member,
                at,
                blasted,
                ms,
                shared_ms,
                still,
                falls,
                armed,
                drawn,
                flinches,
                sighted,
                staged,
                // One in its rig mode cross-fade is posed in full every
                // frame until the fade ends, standing still too, so the
                // fade blends a fresh pose each frame. So is one that gets
                // up from a fall, which eases into this frame's pose.
                full: posing.contains(&id)
                    || falls
                    || self.ragdolls.is_rising(id)
                    || in_place
                    || death_plays
                    || self.odyssey_anim.is_cross_fading(id, ms),
                reach,
                look,
                talking: talking(&self.talking, id),
                riding: riding.get(&id).copied(),
                touches: Vec::new(),
                paired: odyssey.paired,
                base: odyssey.base,
                posed: None,
            });
        }
        // The ripples are drawn under Enhanced lighting alone, as the
        // ground's layers are.
        let sand = (self.sand.as_ref())
            .filter(|_| crate::rolloff::enhanced_in_shaders())
            .zip(self.camera)
            .and_then(|(ground, camera)| {
                Some(crate::sand_relief::SandFloor {
                    sand: ground.ground.sand.as_ref()?,
                    wind: Vec2::from_array(ground.ground.sand_wind).normalize(),
                    camera: camera.truncate(),
                    now: self.sand_prints.1,
                    prints: self.sand_prints.0.as_deref(),
                })
            });
        let stage = Stage {
            level,
            states: states.as_deref(),
            held,
            rules,
            me,
            eye: self.eye,
            eye_view: self.eye_view,
            eye_turn: self.eye_turn,
            camera: self.camera,
            drawn_floor: &self.drawn_floor.1,
            sand: sand.as_ref(),
            ground: self.sand.as_deref(),
            holdings: &self.holdings,
            odyssey_native,
        };
        // A grapple finisher's grabbers are posed after everyone else: their
        // hands reach for where their victims are drawn (`grapple_view`).
        let mut moving: Vec<&mut Placing> = (placing.iter_mut())
            .filter(|p| !p.still && !p.grabs())
            .collect();
        let parallel = moving.iter().filter(|p| p.full).count() >= PARALLEL_FROM;
        match ComputeTaskPool::try_get().filter(|_| parallel) {
            Some(pool) => {
                let world = &*transforms;
                let size = moving.len().div_ceil(pool.thread_num() * 4).max(1);
                let written = pool.scope(|scope| {
                    for chunk in moving.chunks_mut(size) {
                        let stage = &stage;
                        scope.spawn(async move {
                            (chunk.iter_mut())
                                .map(|placing| {
                                    let mut staged = Staged::new(world);
                                    placing.place(stage, &mut staged);
                                    staged.written()
                                })
                                .collect::<Vec<_>>()
                        });
                    }
                });
                for written in written.into_iter().flatten() {
                    written.apply(transforms);
                }
            }
            None => {
                for placing in moving {
                    placing.place(&stage, transforms);
                }
            }
        }
        let victims: BTreeMap<SimId, (SimId, crate::grapple_view::Held)> = (placing.iter())
            .filter(|p| !p.still)
            .filter_map(|p| {
                let grapple = p.grapple().filter(|grapple| !grapple.grabber)?;
                Some((p.id, (grapple.partner, p.member.grapple_nodes(transforms)?)))
            })
            .collect();
        for grabber in placing.iter_mut().filter(|p| !p.still && p.grabs()) {
            grabber.touches = grabber.reach_for(&victims, &self.rig);
            grabber.place(&stage, transforms);
        }
        // The cross-fade blends every character posed in full this frame.
        // A ragdoll lying still keeps the pose its body left it in.
        for placed in &placing {
            if !placed.still && placed.full {
                crate::odyssey_anim::apply_cross_fade(
                    &mut self.odyssey_anim,
                    placed.id,
                    &placed.member.body.nodes,
                    placed.ms,
                    transforms,
                );
            }
        }
        let mut dying = Vec::new();
        for Placing {
            id,
            member,
            at,
            blasted,
            ms,
            shared_ms,
            still,
            falls,
            armed,
            drawn,
            sighted,
            full,
            riding,
            posed,
            ..
        } in placing
        {
            let moved = posed.as_ref().and_then(|posed| posed.root);
            if full
                && !still
                && let Some(wearer) = &member.body.loose
            {
                let soles_z = soles(at.origin).z;
                self.worn.push(crate::loose_parts::Worn {
                    root: member.body.root,
                    wearer: wearer.clone(),
                    ms,
                    shared_ms,
                    floor: (member.floor.as_ref())
                        .and_then(|(_, floor)| floor.as_ref())
                        .map(|floor| floor.z)
                        .filter(|&z| at.state.ground.is_some() || z <= soles_z),
                    player: seat_bodies.contains(&id),
                    rides: riding.is_some(),
                    id,
                });
            }
            if !still {
                if Some(id) == me {
                    self.sight = sighted.and_then(|point| {
                        let wielded = self.holdings.wielded(id)?;
                        let (gun, shape) = wielded.held_ups()[0]?;
                        let support = gun
                            .and_then(|gun| weapons::handling(gun.blaster).support)
                            .filter(|_| !(wielded.pair() || gun.is_some_and(|g| g.one_handed)))
                            .map(|share| shape.foregrip(share));
                        let firing =
                            firing_of(&member.figure, Some(wielded), (at.alive, false), ms);
                        let push = firing.map_or_else(Default::default, |firing| {
                            crate::recoil::push(&firing, 0, ms)
                        });
                        let raise = member.figure.raise_share(ms);
                        sight_of(
                            &member.body,
                            (shape, support),
                            (point, raise, push),
                            transforms,
                        )
                    });
                }
                if let Some(playing) = &mut member.body.playing
                    && !playing.is_empty()
                {
                    let playing = std::mem::take(playing);
                    self.body_clips.insert(member.body.model, playing);
                }
                let has_clip_steps = match &member.body.look {
                    Look::Retargeted {
                        gait: Some(gait), ..
                    } => gait.has_step_events(),
                    Look::Clips(clips) => clips.has_step_events(),
                    _ => false,
                };
                if at.alive && has_clip_steps {
                    self.clip_step_walkers.insert(id);
                }
                if at.alive
                    && (full || !has_clip_steps)
                    && let Some(legs) = &member.body.legs
                    && let Some(lifts) = member.figure.feet.clip_lifts(legs).or_else(|| {
                        crate::foot_plant::legs_clip_lifts(
                            legs,
                            &member.body.nodes,
                            member.body.root,
                            transforms,
                        )
                    })
                {
                    if !has_clip_steps {
                        self.posed_feet.insert(id, lifts);
                    }
                    if full
                        && self.near_feet.contains(&id)
                        && let Some(walker) = self.walkers.get_mut(&id)
                    {
                        walker.feet =
                            legs.soles(&member.body.nodes, member.body.root, transforms, lifts);
                    }
                }
                if at.alive
                    && full
                    && let Some(steps) = &member.body.steps
                    && let Some(feet) = steps.feet(member.body.root, &member.body.nodes, transforms)
                {
                    let run = matches!(&member.body.look, Look::Clips(clips)
                        if clips.shown.is_some_and(|(clip, _)| clip == RUN));
                    self.steppers.insert(
                        id,
                        crate::creature_prints::Stepper {
                            file: steps.file.clone(),
                            at: soles(at.origin),
                            grounded: at.state.ground.is_some(),
                            run,
                            feet,
                        },
                    );
                }
                if Some(id) == me {
                    mine = posed;
                    self.grenade_shown = member.figure.grenade_shown.map(|seen| (id, seen));
                }
            }
            if falls
                && !still
                && let Some(one) =
                    as_drawn_dead(&self.rig, (id, member), (at, blasted), moved, transforms)
            {
                dying.push(one);
            }
            let body_hidden = at.fighter.as_ref().is_some_and(|f| f.hidden);
            show(props.visibility, member.body.root, !body_hidden);
            member.last_head_offset = if !still && at.alive && !body_hidden {
                member.body.head.as_ref().and_then(|bone| {
                    let root = transforms.read(member.body.root)?;
                    let face = bone.face(transforms)?.0;
                    Some(root.transform_point(face) - soles(at.origin))
                })
            } else {
                None
            };
            let looked_through = Some(id) == me && self.eye.is_some();
            if let (Some(fighter), Some(wielded)) = (&at.fighter, self.holdings.wielded_mut(id)) {
                let exchanges = newest.map_or(&[][..], |snap| snap.combat_exchanges.as_slice());
                let snap_ms = newest.map_or(ms as u64, |snap| snap.time_ms);
                let hiding_weapons = if odyssey_native {
                    acting::hides_weapons_odyssey(fighter, ms, exchanges, id, snap_ms)
                } else {
                    acting::hides_weapons(fighter, ms)
                };
                let odyssey_trail_ms = if odyssey_native {
                    odyssey_swing_trail_ms(exchanges, id, ms, snap_ms)
                } else {
                    0.0
                };
                let moment = weapons::Moment {
                    fighter,
                    alive: at.alive,
                    ms,
                    origin: at.origin,
                    thrown_at: at.thrown_at,
                    torso: at.state.torso.anim.name(),
                    armed,
                    hidden: if grenade_hides_weapons(&member.figure)
                        || (odyssey_native && hiding_weapons)
                    {
                        weapons::Hide::All
                    } else {
                        hidden(&self.unequipped, id)
                    },
                    guns_in_hand: drawn.map(|drawn| drawn.in_hand),
                    eye: looked_through,
                    sighted: if looked_through {
                        member.figure.carry.sighted()
                    } else {
                        0.0
                    },
                    hiding: hiding_weapons,
                    odyssey_trail_ms,
                };
                let drawing = std::time::Instant::now();
                wielded.draw(&moment, transforms, props);
                arms += drawing.elapsed();
            }
        }
        self.ragdolls.ground.clone_from(&self.sand);
        self.ragdolls
            .update((&dying, &self.bolt_hits), (level, history), ms);
        for (id, sever) in self.ragdolls.severed.drain(..) {
            if let Some(Some(member)) = self.members.get(&id) {
                self.cuts
                    .push((member.body.root, member.body.nodes.clone(), sever));
            }
        }
        let fallen = self.members.iter().filter_map(|(&id, member)| {
            let body = &member.as_ref()?.body;
            Some((id, body.root, body.nodes.as_slice()))
        });
        self.ragdolls.draw(fallen, ms, transforms);
        // A ragdoll can tumble off a ledge below where it died; trace from its
        // drawn pelvis so its cloth meets the floor actually under it, falling
        // back to the prior floor when still below the pelvis (e.g. a corpse on
        // a steep slope or with its pelvis sunk into the walkmesh).
        for worn in &mut self.worn {
            if let Some(pelvis) = self.ragdolls.pelvis(worn.id) {
                worn.floor = ground_lean::floor_down(
                    level,
                    states.as_deref(),
                    pelvis,
                    pelvis.z - rules::creatures::ground::REACH_M,
                )
                .map(|floor| floor.z)
                .or(worn.floor.filter(|&z| z <= pelvis.z));
            }
        }
        self.arms_ms = arms.as_secs_f64() * 1000.0;
        self.posed = posing.len();
        self.pose_ms = started.elapsed().as_secs_f64() * 1000.0;
        self.totals.add(self.posed, self.pose_ms);
        mine
    }
}

/// With fewer, waking the threads and copying each character's transforms
/// costs about as much time as it saves.
pub(crate) const PARALLEL_FROM: usize = 8;

/// Posing one character never reads what posing another writes, so the
/// characters can be posed in any order, or in parallel (`Cast::draw`).
struct Placing<'a> {
    id: SimId,
    member: &'a mut Member,
    at: Blended,
    blasted: Option<u64>,
    ms: f64,
    /// The game time the other characters are posed at, where `ms` is the
    /// main character's own (ms).
    shared_ms: f64,
    still: bool,
    falls: bool,
    armed: bool,
    drawn: Option<DrawPose>,
    flinches: Vec<Flinch>,
    sighted: Option<Vec3>,
    staged: bool,
    full: bool,
    reach: &'a [(Blade, Hand)],
    look: Option<Gaze>,
    talking: Option<Acting>,
    /// What it plays in the seat of a vehicle (`vehicle_use::poses`).
    riding: Option<crate::vehicle_use::Riding<'a>>,
    /// A grapple finisher's grabber: where its hands hold its victim.
    touches: Vec<GrappleTouch>,
    /// In OdysseyNative mode, the clip of the paired combat exchange it
    /// is in (`paired_clip`).
    paired: Option<PairedClip>,
    /// In OdysseyNative mode, the looping clip its gait draws
    /// (`odyssey_clips`).
    base: Option<BaseClip>,
    posed: Option<Posed>,
}

/// Swing-trail life (ms) for a character participating in an active Classic
/// (`OdysseyNative`) melee or saber-deflect combat exchange. Classic keeps the
/// sim's JA torso idle (`BOTH_STAND*`), so `asset_ja::saber_trail_ms` returns 0
/// unless we derive the trail window from `Snapshot::combat_exchanges`.
fn odyssey_swing_trail_ms(
    exchanges: &[sim::CombatExchange],
    id: SimId,
    ms: f64,
    snap_ms: u64,
) -> f32 {
    use sim::CombatExchangeKind;
    let view_ms = ms.max(0.0) as u64;
    let mut best = 0.0f32;
    for ex in exchanges {
        if !ex.is_active_at(view_ms) && !ex.is_active_at(snap_ms) {
            continue;
        }
        let trail = if ex.attacker == id {
            match ex.kind {
                CombatExchangeKind::MeleeStrike
                | CombatExchangeKind::SaberClash
                | CombatExchangeKind::Flurry
                | CombatExchangeKind::PowerAttack
                | CombatExchangeKind::CriticalStrike
                | CombatExchangeKind::ForceLeap => 45.0,
                CombatExchangeKind::Parry | CombatExchangeKind::BlasterDeflect => 35.0,
                _ => 0.0,
            }
        } else if ex.defender == Some(id) {
            match ex.kind {
                CombatExchangeKind::MeleeStrike
                | CombatExchangeKind::SaberClash
                | CombatExchangeKind::Flurry
                | CombatExchangeKind::PowerAttack
                | CombatExchangeKind::CriticalStrike
                | CombatExchangeKind::Parry
                | CombatExchangeKind::BlasterDeflect => 35.0,
                _ => 0.0,
            }
        } else {
            0.0
        };
        best = best.max(trail);
    }
    best
}

/// The clip a character plays for its part in a paired combat exchange
/// (`Snapshot::combat_exchanges`) in OdysseyNative mode: the clip's name and
/// how far into it the character is (seconds).
struct PairedClip {
    name: String,
    seconds: f32,
    /// How far into the clip (seconds) its exchange ends. The clip has
    /// faded out by then (`one_shot_weight`). None for a Force leap's clip,
    /// which shows at full strength for as long as the leap lasts.
    ends: Option<f32>,
    is_force_cast: bool,
    force_leaping: bool,
}

/// The looping clip the animation driver picks for a character in
/// OdysseyNative mode (`select_base_clip`), which the gait draws: a stand, a
/// ready stance, a walk, a run or a status loop. `role` says how the clip
/// advances (`gait::PAUSE`, `gait::WALK` or `gait::RUN`).
struct BaseClip {
    name: String,
    role: usize,
}

/// The Odyssey clips character `id` plays now in OdysseyNative mode: the
/// one-shot clip of a paired combat exchange or a Force leap, if any, and
/// the looping base clip under it.
struct OdysseyClips {
    paired: Option<PairedClip>,
    base: Option<BaseClip>,
}

impl OdysseyClips {
    /// No KOTOR clip. The Classic rig does not draw the character, or the
    /// character has no KOTOR clips of its own.
    const NONE: OdysseyClips = OdysseyClips {
        paired: None,
        base: None,
    };
}

/// The Odyssey clips character `id` plays now in OdysseyNative mode.
/// `session::odyssey_anim` picks the one-shot clip (`resolve_actor_clip`)
/// from active paired combat exchanges (`Snapshot::combat_exchanges`). It
/// picks the base clip (`select_base_clip`) from the character's speed,
/// weapon, hit points and state. The gait draws the base clip, and the
/// one-shot clip is laid over it. `free_look` is true while the camera looks
/// through the eyes of character `id`, the camera's player.
fn actor_catalog(member: &Member) -> crate::odyssey_anim::OdysseyClipCatalog {
    let acted: &acting::Bound = match &member.body.look {
        Look::Retargeted { acted, .. } => acted,
        Look::Clips(clips) => &clips.acted,
        Look::Ja => return crate::odyssey_anim::OdysseyClipCatalog::default(),
    };
    let mut catalog = crate::odyssey_anim::OdysseyClipCatalog::default();
    for &(animation, ref clip) in acted {
        catalog.insert_animation(animation, clip.clip().name.as_str());
    }
    catalog
}

fn odyssey_clips(
    runtime: &mut crate::odyssey_anim::OdysseyAnimRuntime,
    (newest, objects): (&Snapshot, &Instances),
    member: &Member,
    id: SimId,
    (is_k1, free_look): (bool, bool),
    ms: f64,
    peer_catalogs: &BTreeMap<SimId, crate::odyssey_anim::OdysseyClipCatalog>,
) -> OdysseyClips {
    use crate::odyssey_anim::{GaitRole, OdysseyActorState};
    let (acted, is_retargeted): (&acting::Bound, bool) = match &member.body.look {
        Look::Retargeted { acted, .. } => (acted, true),
        Look::Clips(clips) => (&clips.acted, false),
        Look::Ja => return OdysseyClips::NONE,
    };
    let Some(entity) = entity(newest, id) else {
        return OdysseyClips::NONE;
    };
    let sheet = entity
        .sheet
        .or_else(|| objects.of_entity(entity).and_then(|data| data.sheet))
        .unwrap_or_else(sim::combat::sheet::Sheet::commoner);
    let mut state = OdysseyActorState {
        injured_anim_off: member.body.injured_anim_off,
        free_look,
        ..OdysseyActorState::from_snapshot_entity(entity, &sheet, false, is_k1, newest.time_ms)
    };
    if let Some(player) = entity.player {
        match player.legs.anim {
            sim::motion::Anim::BOTH_STAND1
            | sim::motion::Anim::BOTH_STAND1IDLE1
            | sim::motion::Anim::BOTH_STAND2
                if state.speed_mps < crate::odyssey_anim::RUN_SPEED_THRESHOLD_MPS =>
            {
                // The sim has already entered standing while ground friction
                // coasts velocity down to zero; blend straight into the idle
                // or combat ready stance without flickering through a brief
                // walk clip on the way down from a run.
                state.speed_mps = 0.0;
                state.running = false;
            }
            sim::motion::Anim::BOTH_RUN1 if state.moving() => {
                // Skip a 1-frame walk clip while accelerating into a run.
                state.running = true;
            }
            _ => {}
        }
    }
    let catalog = actor_catalog(member);
    let paired = paired_clip(
        runtime,
        (newest, entity),
        acted,
        &state,
        &catalog,
        peer_catalogs,
        ms,
    );
    if !is_retargeted {
        return OdysseyClips { paired, base: None };
    }
    // `place` lays the fall over this clip.
    let state = state.under_its_fall(&catalog);
    let role = match state.gait_role() {
        GaitRole::Stand => crate::gait::PAUSE,
        GaitRole::Walk => crate::gait::WALK,
        GaitRole::Run => crate::gait::RUN,
    };
    let base = crate::odyssey_anim::select_base_clip(&state, &catalog)
        .filter(|chosen| state.alive && chosen.looping)
        .map(|chosen| BaseClip {
            name: chosen.clip,
            role,
        });
    OdysseyClips { paired, base }
}

/// The one-shot clip of a paired combat exchange or a Force leap that
/// `state`'s character plays now, if any (`odyssey_clips`).
fn paired_clip(
    runtime: &mut crate::odyssey_anim::OdysseyAnimRuntime,
    (newest, entity): (&Snapshot, &EntityState),
    acted: &acting::Bound,
    state: &crate::odyssey_anim::OdysseyActorState,
    catalog: &crate::odyssey_anim::OdysseyClipCatalog,
    peer_catalogs: &BTreeMap<SimId, crate::odyssey_anim::OdysseyClipCatalog>,
    ms: f64,
) -> Option<PairedClip> {
    let id = entity.id;
    let force_leaping = newest.force_leaps.iter().any(|l| l.actor == id);
    if force_leaping {
        let leap_clip = ["f2a4", "jump", "g2a1", "g1a1"].into_iter().find(|want| {
            acted
                .iter()
                .any(|(_, clip)| clip.clip().name.eq_ignore_ascii_case(want))
        });
        if let Some(name) = leap_clip {
            let start = newest
                .force_leaps
                .iter()
                .find(|l| l.actor == id)
                .map_or(newest.time_ms, |l| l.start_ms);
            return Some(PairedClip {
                name: name.to_string(),
                seconds: (ms - start as f64).max(0.0) as f32 / 1000.0,
                ends: None,
                is_force_cast: false,
                force_leaping: true,
            });
        }
    }
    // The runtime remembers the chosen clip, the exchange's or else the base
    // clip, for the diagnostics. Only an exchange's clip is laid here: the
    // gait draws the base clip.
    let now_ms = ms.max(0.0) as u64;
    let chosen = runtime.resolve_actor_clip(
        state,
        &newest.combat_exchanges,
        catalog,
        peer_catalogs,
        now_ms,
    )?;
    let ex_id = chosen.exchange_id?;
    let start = chosen.start_ms?;
    let is_force_cast = newest
        .combat_exchanges
        .iter()
        .any(|ex| ex.exchange_id == ex_id && ex.kind == sim::CombatExchangeKind::ForceCast);
    Some(PairedClip {
        name: chosen.clip,
        seconds: (ms - start as f64).max(0.0) as f32 / 1000.0,
        ends: chosen.duration_ms.map(|ms| f32::from(ms) / 1000.0),
        is_force_cast,
        force_leaping: false,
    })
}

/// How strongly a one-shot exchange clip `length` seconds long, which takes
/// `transition` seconds to come in, shows `seconds` into it. As in KOTOR's
/// `Gob::Animate`, it fades in over its transition time. Once it reaches its
/// end, it holds its last frame and fades out over half its transition time
/// (`FADE_OUT_SHARE`). When its exchange ends first (`ends`), it fades out
/// over the same time just before the exchange ends instead.
/// Maximum fade-in / fade-out transition time (seconds) used for a paired
/// one-shot combat exchange clip (`one_shot_weight`). KOTOR's `Gob::Animate`
/// blends recursively per frame, so clips with a 0.5 s (`inject`, `activate`)
/// or 1.0 s (`throwgren`) transition reach full weight in roughly 0.25 s.
const MAX_EXCHANGE_TRANSITION_S: f32 = 0.25;

pub(crate) fn one_shot_weight(
    length: f32,
    transition: f32,
    seconds: f32,
    ends: Option<f32>,
) -> f32 {
    let fade_in = if transition > 0.0 {
        (seconds / transition).min(1.0)
    } else {
        1.0
    };
    let Some(ends) = ends else {
        return fade_in;
    };
    let out = transition * FADE_OUT_SHARE;
    let fading_from = length.min(ends - out);
    let fade_out = if out > 0.0 {
        1.0 - (seconds - fading_from) / out
    } else if seconds < ends {
        1.0
    } else {
        0.0
    };
    fade_in.min(fade_out).clamp(0.0, 1.0)
}

struct Stage<'a> {
    level: &'a sim::Level,
    states: Option<&'a [u8]>,
    held: bool,
    rules: SaberRules,
    me: Option<SimId>,
    eye: Option<Vec3>,
    eye_view: [f32; 2],
    eye_turn: [f32; 2],
    camera: Option<Vec3>,
    drawn_floor: &'a crate::drawn_floor::DrawnFloor,
    sand: Option<&'a crate::sand_relief::SandFloor<'a>>,
    /// The area's ground, whose swells lift what stands on them
    /// (`sand_rise`).
    ground: Option<&'a crate::ground::AreaGround>,
    holdings: &'a Holdings,
    odyssey_native: bool,
}

impl Placing<'_> {
    /// The grab it is in, holding or held.
    fn grapple(&self) -> Option<sim::combat::grab::Grapple> {
        self.at.fighter.as_ref().and_then(|fighter| fighter.grapple)
    }

    /// Whether it holds another in a grapple finisher.
    fn grabs(&self) -> bool {
        self.grapple().is_some_and(|grapple| grapple.grabber)
    }

    /// Where a grabber's hands hold its victim, drawn already (`victims`:
    /// each one's grabber and where its nodes are). None for a body JA's
    /// clips do not drive, or whose victim is not drawn.
    fn reach_for(
        &self,
        victims: &BTreeMap<SimId, (SimId, crate::grapple_view::Held)>,
        rig: &Rig,
    ) -> Vec<GrappleTouch> {
        let found = self
            .grapple()
            .zip(self.member.ja_scale())
            .and_then(|(grapple, scale)| {
                let (partner, held) = victims.get(&grapple.partner)?;
                let t = ((self.ms - grapple.since as f64) / 1000.0) as f32;
                (*partner == self.id).then(|| {
                    crate::grapple_view::touches(
                        crate::grapple_view::contacts(rig.gla, &rig.sequences),
                        &grapple,
                        t,
                        (self.at.state.view[1], scale),
                        held,
                    )
                })
            });
        found.unwrap_or_else(Vec::new)
    }

    fn place(&mut self, stage: &Stage, transforms: &mut impl Transforms) {
        let (id, at, member) = (self.id, &self.at, &mut *self.member);
        let soles = soles(at.origin);
        // A body that leans with the floor, or stands on it, finds
        // it under its middle; one standing upright is drawn on a
        // slope there (`ground_lean::on_slope`), the leaning one as
        // its lean has it. A body with loose cloth also traces while
        // airborne so its floor never stays stale on a higher ledge
        // after a jump or drop, and a skipped trace clears any cached
        // floor instead of keeping an old height.
        let leans = matches!(&member.body.look, Look::Clips(clips) if clips.lean.is_some());
        let grounded = leans || at.state.ground.is_some();
        let traced = if grounded || (self.full && member.body.loose.is_some()) {
            let from = (Vec3::from_array(at.origin) * UNIT, soles);
            match member.floor {
                Some((found, floor)) if found == from => floor,
                _ => {
                    let floor = ground_lean::floor_under(stage.level, stage.states, from);
                    member.floor = Some((from, floor));
                    floor
                }
            }
        } else {
            member.floor = None;
            None
        };
        let floor = grounded.then_some(traced).flatten();
        let stands = if leans {
            soles
        } else {
            ground_lean::on_slope(floor, soles)
        };
        // A body on rippled sand stands in the sand as it is drawn.
        // A creature on four legs is long, and lies along the swells.
        let faces = (member.figure.yaw().unwrap_or(at.view[1])).to_radians();
        let (rise, climbs) = stage.ground.map_or((0.0, 0.0), |g| {
            g.lay(
                stands.truncate(),
                Vec2::from_angle(faces),
                member.body.reach,
            )
        });
        // A print under the body takes only the foot down, not the body.
        let lift = rise + stage.sand.map_or(0.0, |s| s.rest(stands.truncate()));
        let stands = stands + Vec3::Z * lift;
        // One that leans with the floor is put on it again, so its floor is
        // the drawn one.
        let floor = floor.map(|floor| Floor {
            z: floor.z + lift,
            ..floor
        });
        // A body whose feet are planted (`foot_plant`) is lowered before
        // it is posed, by as much as its planting last wanted.
        // Not in a staged cutscene, whose stunt clips put the bodies on
        // their marks (`play_view::stage_stunts`). A body not posed this
        // frame keeps its legs as last planted, and stands lowered for them.
        let near = stage.camera.map_or(1.0, |camera| {
            foot_plant::near_share(camera.distance(stands))
        }) * if self.staged { 0.0 } else { 1.0 };
        if member.body.legs.is_none() && !member.figure.feet.settled() {
            member.figure.feet = foot_plant::Feet::default();
        }
        let grounding = (member.body.legs.is_some() && foot_plant::enabled()).then(|| {
            let drop = if self.full {
                member.figure.feet.lowered(self.ms)
            } else {
                member.figure.feet.applied()
            };
            Grounding {
                level: stage.level,
                states: stage.states,
                drawn: stage.drawn_floor,
                sand: stage.sand,
                area: stage.ground,
                ground: stands.z,
                near,
                drop,
            }
        });
        let stands = stands - Vec3::Z * grounding.as_ref().map_or(0.0, |g| g.drop);
        // A described creature is drawn as deep in the sand as its prints.
        let sinks = (member.body.steps.as_ref())
            .zip(stage.sand.and(stage.ground))
            .and_then(|(steps, ground)| {
                let here = crate::ground_query::ground_at(ground, stands.truncate(), 0.0)?;
                Some(steps.sinks_m * here.soft)
            });
        let stands = stands - Vec3::Z * sinks.unwrap_or(0.0);
        member.figure.under = soles.z - stands.z;
        let own = Some(id) == stage.me;
        let eye = stage.eye.filter(|_| own);
        if own {
            member.figure.eye_view = stage.eye_view;
            member.figure.eye_turn = stage.eye_turn;
        }
        member.figure.looked = eye.is_some();
        self.posed = place(
            member,
            at,
            (stands, self.ms, eye, floor),
            grounding.as_ref(),
            (self.full, self.armed, self.reach, own),
            (stage.held, self.look, self.drawn, stage.rules),
            (self.talking, self.riding, &self.flinches, &self.touches),
            (stage.holdings.wielded(id), self.sighted),
            (
                stage.odyssey_native,
                self.paired.as_ref(),
                self.base.as_ref(),
            ),
            transforms,
        );
        if climbs != 0.0 {
            let up = Vec3::Z - Vec2::from_angle(faces).extend(0.0) * climbs;
            edit(transforms, self.member.body.root, |t| {
                t.rotation = Quat::from_rotation_arc(Vec3::Z, up.normalize()) * t.rotation;
            });
        }
    }
}

/// A conversation's line as it is filmed and faced (S2, S6): its speaker and
/// the one it is said to (`Conversation::listener_now`); while the replies
/// are offered (`offered`), the player and the one who spoke. The player is
/// its listener where that is a guest seat's body (R2: a guest's companion
/// in that guest's own conversation, though the scripts' PC is the host's
/// character), else its PC (the host's character, also while the host leads
/// through a companion).
pub struct LinePair {
    pub speaker: SimId,
    pub listener: SimId,
    pub player: SimId,
    pub offered: bool,
}

/// `talk`'s line in `snapshot` (`LinePair`).
pub fn line_pair(snapshot: &Snapshot, talk: &Conversation) -> LinePair {
    let offered = talk.until_ms == u64::MAX && !talk.replies.is_empty() && !talk.auto;
    let guest = (1..snapshot.seats()).any(|guest| {
        snapshot
            .body(Seat(guest))
            .is_some_and(|body| body.id.0 == talk.listener.0)
    });
    let player = SimId(if guest { talk.listener.0 } else { talk.pc.0 });
    let listener = match talk.listener_now {
        ObjectId::INVALID => player,
        listener => SimId(listener.0),
    };
    let speaker = if offered {
        player
    } else {
        SimId(talk.speaker.0)
    };
    LinePair {
        speaker,
        listener,
        player,
        offered,
    }
}

/// Whom the shown line of `talk` poses on a stunt clip (`stage_stunts`): the
/// participants on its DLG's `StuntList` that the line has a clip for. The
/// conversation's other lines leave them standing in the level.
pub(crate) fn on_stunts(
    snapshot: &Snapshot,
    level: &sim::Level,
    objects: &Instances,
    talk: &Conversation,
) -> Vec<SimId> {
    let dlg = snapshot.talk.dialogue(talk, level);
    let Some((dlg, line)) = dlg.and_then(|dlg| Some((dlg, dlg.entries.get(talk.entry as usize)?)))
    else {
        return Vec::new();
    };
    dlg.stunts
        .iter()
        .filter(|(tag, _)| sim::script::dialogue::stunt_clip(line, tag).is_some())
        .filter_map(|(tag, _)| {
            sim::script::dialogue::participant(
                tag,
                (SimId(talk.owner.0), SimId(talk.pc.0)),
                |tag| tagged(snapshot, objects, tag),
            )
        })
        .collect()
}

/// Each conversation under way in `snapshot` with its speaker, who plays the
/// talking animation (`talking`): not in an animated cut, and not on a line
/// that poses the speaker on a stunt clip (`on_stunts`).
pub(crate) fn speakers<'a>(
    snapshot: &'a Snapshot,
    level: &sim::Level,
) -> Vec<(&'a Conversation, SimId)> {
    let talks = &snapshot.talk.conversations;
    if talks.is_empty() {
        return Vec::new();
    }
    let objects = Instances::in_snapshot(level, snapshot);
    let dialogue = |talk: &Conversation| snapshot.talk.dialogue(talk, level);
    talks
        .iter()
        .filter(|talk| talk.speaker != ObjectId::INVALID)
        .filter(|talk| dialogue(talk).is_some_and(|dlg| !dlg.animated_cut))
        .map(|talk| (talk, SimId(talk.speaker.0)))
        .filter(|(talk, who)| !on_stunts(snapshot, level, &objects, talk).contains(who))
        .collect()
}

/// Whether `entity` participates in an animated cut under way in `snapshot`,
/// leaving other co-op characters in the level unaffected.
fn in_animated_cut(snapshot: &Snapshot, level: &sim::Level, entity: &EntityState) -> bool {
    let who = ObjectId(entity.id.0);
    (snapshot.talk.conversations.iter()).any(|talk| {
        (snapshot.talk.dialogue(talk, level)).is_some_and(|dlg| dlg.animated_cut)
            && (talk.holds(who)
                || talk.speaker == who
                || talk.owner == who
                || talk.pc == who
                || talk.listener_now == who
                || (talk.party && snapshot.in_party(entity)))
    })
}

/// What `who` plays as a conversation's speaker (`Cast::talking`): its
/// `tlknorm` looped from its first line of those it says running, as
/// reone's speaker talks (`Creature::startTalking`) until another speaks
/// or the conversation ends, the replies offered between included. A
/// listener plays only what its line's `AnimList` gives it [verify].
fn talking(talking: &[Talking], who: SimId) -> Option<Acting> {
    let talk = talking.iter().find(|talk| talk.who == who)?;
    Some(Acting {
        animation: acting::LOOPING_TALK_NORMAL,
        since: talk.since,
        ms: u32::MAX,
        origin: Default::default(),
    })
}

/// What the conversations under way hide of `who`'s item models.
fn hidden(unequipped: &[Unequipped], who: SimId) -> Hide {
    unequipped
        .iter()
        .filter(|kept| kept.who == who)
        .map(|kept| kept.hide)
        .max()
        .unwrap_or(Hide::None)
}

/// The clip a held `fighter` plays at `ms` while it is held
/// (`acting::of_state`), of the highest state on it: C11's hold (from when
/// it began, `ForceState::held_since`) or a state's effect, a cutscene's
/// among them.
/// A body with JA's clips (`ja_body`) covering its ears plays JA's own
/// clip for it (the sim's), so the hold draws nothing over it.
fn held_clip(fighter: &Fighter, ms: f64, ja_body: bool) -> Option<Acting> {
    if !fighter.alive() {
        return None;
    }
    let force = &fighter.force;
    let ears = ja_body && force.covering_ears(ms as u64).is_some();
    let hold = (ms < force.stunned_until as f64 && !ears)
        .then(|| (force.hold.state(), force.held_since(), force.stunned_until));
    let effect = fighter
        .effects
        .top_state(ms as u64)
        .map(|lasting| (lasting.of, lasting.at, lasting.until));
    let (state, since, until) = hold
        .into_iter()
        .chain(effect)
        .max_by_key(|&(state, ..)| state)?;
    Some(Acting {
        animation: acting::of_state(state)?,
        since,
        ms: (until - since).min(u64::from(u32::MAX)) as u32,
        origin: Default::default(),
    })
}

/// What `fighter` plays at `ms`, as `place` draws it: a hold's clip, else a
/// script's animation. One played out is over for a body on the move
/// (`moving`, faster than `STILL_SPEED`): a round's would hold its ready
/// stance over a run (`Shows::shown`) until the next line clears it. A body
/// with JA's clips is `ja_body` (`held_clip`). A body in a grapple finisher,
/// holding or held, plays nothing else: the finisher's clip shows until it
/// lets go (`sim::world::grapples`), whatever attack round or animation the
/// body began.
/// Scripted death pose animations (`ANIMATION_LOOPING_DEAD`, `ANIMATION_LOOPING_DEAD3`).
const ANIM_LOOPING_DEAD: u16 = 26;
const ANIM_LOOPING_DEAD3: u16 = 30;

/// What a character's cutscene/script acting plays while held (`held_clip`,
/// `at_cutscene`): a grapple's poses override it; a scripted death pose
/// (`dead` / `dead3`) overrides holds like `HORRIFIED` (`105per` Coorta's
/// hololog); otherwise `held_clip` wins over scripted acting while moving
/// unless a clip is actively playing.
pub fn drawn_acting(fighter: &Fighter, moving: bool, ms: f64, ja_body: bool) -> Option<Acting> {
    if fighter.grapple.is_some() {
        return None;
    }
    let scripted = fighter
        .acting
        .filter(|acting| !moving || acting.playing(ms as u64));
    // A scripted death pose overrides a cutscene hold such as `HORRIFIED`.
    if let Some(acting) = scripted
        && matches!(acting.animation, ANIM_LOOPING_DEAD | ANIM_LOOPING_DEAD3)
    {
        return Some(acting);
    }
    held_clip(fighter, ms, ja_body).or(scripted)
}

/// Whether the character at `at` is dead and dying in place
/// (`sim::combat::death::in_place`): its own dying clip plays where it
/// stands and its last frame holds (`acting::Shows`), with no ragdoll.
fn dying_in_place(at: &Blended) -> bool {
    at.dead
        && at
            .fighter
            .as_ref()
            .and_then(|fighter| fighter.acting)
            .is_some_and(|acting| acting.animation == sim::combat::death::DIE)
}

/// A character dead at `at` as drawn this frame, for its ragdoll: the root
/// and pose its death animation put it in (a retarget having `moved` its
/// root node by an offset), when it died, how long the animation lasts.
fn as_drawn_dead(
    rig: &Rig,
    (id, member): (SimId, &Member),
    (at, blasted): (Blended, Option<u64>),
    moved: Option<(usize, Vec3)>,
    transforms: &Query<&mut Transform>,
) -> Option<Dying> {
    let doll = member.body.doll.clone()?;
    let (lengths, length_ms) = match &member.body.look {
        Look::Retargeted { rig: body, .. } => {
            let moved = moved.and_then(|(node, offset)| {
                Some((node, body.rest.get(node)?.1 + body.animation_scale * offset))
            });
            let length_ms = rig
                .sequences
                .get(at.state.legs.anim.name())
                .filter(|s| s.frames_per_second > 0)
                .map(|s| f64::from(s.frame_count) * 1000.0 / f64::from(s.frames_per_second));
            (Lengths::Rest(moved), length_ms)
        }
        Look::Clips(clips) => (
            Lengths::Drawn {
                thrown: &clips.thrown,
            },
            clips.die_ms(),
        ),
        Look::Ja => return None,
    };
    let root = transforms.get(member.body.root).ok()?;
    // A blasted body falls from the blast, limp at once: no clip of its own
    // to hold to.
    let (died_ms, length_ms) = match blasted {
        Some(blasted) => (blasted as i64, Some(BLASTED_MS)),
        None => (member.figure.died()?, length_ms),
    };
    Some(Dying {
        id,
        pose: ragdolls::drawn_pose(&doll.rest, &member.body.nodes, transforms, lengths),
        doll,
        root: ragdoll::Frame::new(root.translation, root.rotation),
        at,
        died_ms: died_ms as f64,
        length_ms,
    })
}

/// How long (ms) a blasted body's muscles hold before it goes limp.
const BLASTED_MS: f64 = 150.0;

/// When the script's push (a blast, `Fighter::blasted_ms`) threw the body at
/// `at`, while `ms` is within JA's knockdown from it: it falls as a ragdoll
/// from then, the throw's velocity carried, not knocked down by JA's clip,
/// and a death meanwhile (the scene's that follows its blast: TSL's Sith
/// troopers on the Ravager, pushed from `wp_explosion` and killed 0.9 s on)
/// lets it lie as it fell; alive past the knockdown, it rises, easing up
/// out of its fall (`ragdolls::Ragdolls::rise_eased`).
fn blasted(at: &Blended, ms: f64) -> Option<u64> {
    let blasted = at.fighter.as_ref()?.blasted_ms;
    let since = (ms as u64).checked_sub(blasted)?;
    (blasted > 0 && since < sim::combat::force::ja::KNOCKDOWN_MS).then_some(blasted)
}

/// Shows or hides `root` (a body's), if it is not so already.
pub(crate) fn show(visibility: &mut Query<&mut Visibility>, root: Entity, shown: bool) {
    let wanted = if shown {
        Visibility::Inherited
    } else {
        Visibility::Hidden
    };
    if let Ok(mut now) = visibility.get_mut(root)
        && *now != wanted
    {
        *now = wanted;
    }
}

/// Changes an entity's transform, if it has one.
pub(crate) fn edit(
    transforms: &mut impl Transforms,
    entity: Entity,
    change: impl FnOnce(&mut Transform),
) {
    if let Some(transform) = transforms.write(entity) {
        change(transform);
    }
}

/// Which of `ir`'s nodes a body leaves where the last clip keying them put
/// them (`at_rest`): those its standing clip (`pause`) does not key. KOTOR
/// writes only the nodes the playing clip keys (reone, xoreos), so a node
/// its standing clip keys is set again whenever the body stands, and any
/// other keeps the pose the last clip gave it: a robe's hood thrown back by
/// `offhood` stays back until `onhood`. No standing clip: none.
pub fn held_nodes(ir: &ModelIr, pause: Option<&AnimationIr>) -> Vec<bool> {
    pause.map_or_else(Vec::new, |pause| {
        pause.bind(ir).iter().map(Option::is_none).collect()
    })
}

/// Puts a body's nodes back at `rest` before it is posed afresh, but those
/// `held` (`held_nodes`): what neither the frame's JA pose nor its clips
/// key stands at rest, as the standing clip KOTOR plays under them would
/// set it, never as a clip since ended left it (a lying clip's turn of the
/// root dummy, which would tilt the whole body once it stands again). Only
/// a node that moved is written.
///
/// `fell` is the ragdoll of a body that has fallen as one. The nodes that a
/// fall places go back to rest too, `held` or not, because the fall moved
/// them and no clip did. A head that is a model of its own hangs on
/// `headhook`, which no standing clip keys. It would keep the place and the
/// turn that the fall gave it, and sink into the chest as the body got up.
pub(crate) fn at_rest(
    (nodes, rest, held): (&[Entity], &Rest, &[bool]),
    fell: Option<&Doll>,
    transforms: &mut impl Transforms,
) {
    for (index, (&entity, &(_, translation, rotation))) in nodes.iter().zip(rest).enumerate() {
        if held.get(index).copied().unwrap_or(false) && !fell.is_some_and(|doll| doll.places(index))
        {
            continue;
        }
        // Read first, so a node is marked changed only when it is written.
        if transforms
            .read(entity)
            .is_some_and(|t| t.translation != translation || t.rotation != rotation)
            && let Some(t) = transforms.write(entity)
        {
            t.translation = translation;
            t.rotation = rotation;
        }
    }
}

/// The party members a fight is near, by id, as the sim's own in-combat
/// test finds them (`sim::party::embattled`, KOTOR's "enemies nearby").
/// A party member who is not dead is one of them while a foe stands
/// within the level's combat range of it (`ranges.2da`'s PartyCombat, 35 m
/// where the level sets none). A foe is a living character outside the
/// party that is hostile to the member, can fall, and is fighting: it has
/// a target, it engages or chases one, or it struck or was struck within
/// the sim's 8 s (`Fighter::combat_until`). Walls do not count. So a
/// member who steps round a corner is still one of them while a foe is
/// near, comes after it, or attacks another member near it.
///
/// The sim works this out each step and does not put it in a snapshot,
/// so the view works it out again from the snapshot with the sim's own
/// functions (`near_fight`). In a level with a faction table it is empty
/// while the party is not in combat (`Snapshot::in_combat`), and `objects`
/// is not asked for then.
///
/// A gun's ready hold goes by this set as well as by its holder's own aim,
/// shots, target and blows. Otherwise the gun of a player who has not
/// locked a target would be lowered between shots in the middle of a fight.
fn embattled<'a>(
    snapshot: &Snapshot,
    level: &sim::Level,
    objects: impl FnOnce() -> &'a Instances,
) -> std::collections::BTreeSet<SimId> {
    use sim::party::{Combatant, Rules};
    let repute = snapshot.standings_in(level);
    if repute.is_some() && !snapshot.in_combat {
        return Default::default();
    }
    // A creature's sheet is its placed object's. Without a faction table
    // the sheets are not needed.
    let objects = repute.is_some().then(objects);
    let characters: Vec<Combatant> = (snapshot.entities.iter())
        .filter_map(|entity| {
            let fighter = entity.fighter?;
            let sheet = entity.sheet.or_else(|| {
                let facts = objects?.of_entity(entity)?;
                facts.sheet
            });
            if repute.is_some() && sheet.is_none() {
                return None;
            }
            Some(Combatant {
                id: entity.id,
                // The sim's test measures in units. A snapshot's own place
                // is in metres.
                at: entity
                    .player
                    .map_or(entity.position.map(|metres| metres / UNIT), |ps| ps.origin),
                party: snapshot.in_party(entity),
                faction: (fighter.faction)
                    .or(sheet.map(|sheet| sheet.faction))
                    .unwrap_or(sim::combat::sheet::factions::PLAYER),
                life: fighter.life,
                target: fighter.target,
                task: fighter.mind.task,
                combat_until: fighter.combat_until,
                struck_by: fighter.last_attacker,
                plot: sheet.is_some_and(|sheet| sheet.flags & sim::combat::sheet::flags::PLOT != 0),
            })
        })
        .collect();
    let rules = Rules {
        repute,
        friendly_fire: level.friendly_fire(),
        reach: (level.script_module())
            .map_or(Rules::REACH, |module| module.ranges.party_combat_m / UNIT),
    };
    near_fight(&characters, rules, (snapshot.in_combat, snapshot.time_ms))
}

/// `embattled` for `characters` as the sim's in-combat test sees them,
/// under that test's `rules`, at `now` (sim ms). `in_combat` is whether the
/// sim has the party in combat (`Snapshot::in_combat`).
///
/// - With a faction table and the party not in combat, no one.
/// - With a faction table and the party in combat, the members the sim's
///   own test finds near a fight (`sim::party::keepers`,
///   `sim::party::embattled`). When the view finds no one who keeps the
///   party in combat, every member who is not dead. That is a duel inside
///   the party, or a foe whose sheet the view could not read. No gun is
///   lowered in a fight for that reason.
/// - Without a faction table the sim's test finds no fight at all
///   (`sim::party::keepers`). A member who is not dead is then near a
///   fight while a living character outside the party that has a party
///   member for its target stands within the range of it.
fn near_fight(
    characters: &[sim::party::Combatant],
    rules: sim::party::Rules<'_>,
    (in_combat, now): (bool, u64),
) -> std::collections::BTreeSet<SimId> {
    use sim::combat::fighter::Life;
    let members = || {
        characters
            .iter()
            .filter(|c| c.party && c.life != Life::Dead)
    };
    if rules.repute.is_none() {
        let foes: Vec<_> = (characters.iter())
            .filter(|c| !c.party && c.life == Life::Alive)
            .filter(|c| (c.target).is_some_and(|target| members().any(|m| m.id == target)))
            .collect();
        let near = |member: &sim::party::Combatant| {
            (foes.iter())
                .any(|foe| sim::math::length(sim::math::sub(member.at, foe.at)) <= rules.reach)
        };
        return members().filter(|m| near(m)).map(|m| m.id).collect();
    }
    if !in_combat {
        return Default::default();
    }
    let keepers: Vec<_> = sim::party::keepers(characters, rules, now).collect();
    if keepers.is_empty() {
        return members().map(|member| member.id).collect();
    }
    sim::party::embattled(characters, &keepers, rules)
        .into_iter()
        .collect()
}

/// The probes of the fight a gun stays ready for (`kjk sim probes --only
/// "gun ready"`). They check, with the sim's own in-combat test, that a
/// party member is near a fight while a fighting foe is within the combat
/// range of it, whoever the foe attacks and with no line of sight asked
/// for, and that it is not near one otherwise.
#[cfg(feature = "probes")]
pub fn ready_probes() -> sim::probe::Checks {
    use sim::combat::ai::Task;
    use sim::combat::fighter::Life;
    use sim::combat::sheet::factions;
    use sim::party::{Combatant, Rules};
    use sim::probe::check;
    let (player, friend, foe) = (SimId(1), SimId(2), SimId(3));
    let metres = |ahead: f32| [ahead / UNIT, 0.0, 0.0];
    let one = |id: SimId, ahead: f32, party: bool| Combatant {
        id,
        at: metres(ahead),
        party,
        faction: if party {
            factions::PLAYER
        } else {
            factions::HOSTILE_1
        },
        life: Life::Alive,
        target: None,
        task: Task::Idle,
        combat_until: 0,
        struck_by: None,
        plot: false,
    };
    let table = sim::module::Repute::at_war([factions::PLAYER, factions::HOSTILE_1]);
    let rules = Rules {
        repute: Some(table.with(&sim::module::UNADJUSTED)),
        friendly_fire: Default::default(),
        reach: Rules::REACH,
    };
    let bare = Rules {
        repute: None,
        ..rules
    };
    let near = |characters: &[Combatant], rules: Rules<'_>, in_combat: bool| -> Vec<u32> {
        near_fight(characters, rules, (in_combat, 1000))
            .into_iter()
            .map(|id| id.0)
            .collect()
    };
    // The player at the start, a companion `friend_at` metres ahead, and a
    // foe `foe_at` metres ahead that does `does`.
    let scene = |friend_at: f32, foe_at: f32, does: &dyn Fn(&mut Combatant)| {
        let mut enemy = one(foe, foe_at, false);
        does(&mut enemy);
        [one(player, 0.0, true), one(friend, friend_at, true), enemy]
    };
    let chases = |c: &mut Combatant| c.task = Task::Chase;
    let attacks_friend = |c: &mut Combatant| c.target = Some(friend);
    let attacks_player = |c: &mut Combatant| c.target = Some(player);
    let idle = |_: &mut Combatant| {};
    // A foe 20 m off that comes after the party: both members, with no
    // line of sight asked for.
    let chased = near(&scene(5.0, 20.0, &chases), rules, true);
    // A foe 20 m off that attacks the companion near the player: both.
    let friend_attacked = near(&scene(5.0, 20.0, &attacks_friend), rules, true);
    // The companion fights 100 m away: the companion alone.
    let far_fight = near(&scene(100.0, 110.0, &attacks_friend), rules, true);
    // A foe 20 m off that fights no one: no one. Nor anyone while the sim
    // has the party out of combat.
    let quiet = near(&scene(5.0, 20.0, &idle), rules, false);
    let not_in_combat = near(&scene(5.0, 20.0, &chases), rules, false);
    // The sim has the party in combat and the view finds no foe: both.
    let unread = near(&scene(5.0, 20.0, &idle), rules, true);
    // The dead do not count.
    let mut fallen = scene(5.0, 20.0, &chases);
    fallen[1].life = Life::Dead;
    let without_dead = near(&fallen, rules, true);
    // Without a faction table: a foe that has a member for its target,
    // within the range of 35 m and beyond it.
    let targeted = near(&scene(5.0, 20.0, &attacks_player), bare, false);
    let out_of_range = near(&scene(60.0, 90.0, &attacks_friend), bare, false);
    let untargeted = near(&scene(5.0, 20.0, &chases), bare, false);
    vec![
        (
            "a gun stays ready while a foe near the party fights",
            check(
                chased == [1, 2] && friend_attacked == [1, 2],
                format!("chased {chased:?}, a companion attacked {friend_attacked:?}"),
            ),
        ),
        (
            "a fight far from a member does not keep its gun ready",
            check(
                far_fight == [2],
                format!("the companion fights 100 m away: {far_fight:?}"),
            ),
        ),
        (
            "no gun is kept ready out of a fight",
            check(
                quiet.is_empty() && not_in_combat.is_empty(),
                format!("an idle foe {quiet:?}, the party not in combat {not_in_combat:?}"),
            ),
        ),
        (
            "a fight the view cannot read keeps every living member ready",
            check(
                unread == [1, 2] && without_dead == [1],
                format!("no foe found {unread:?}, with the companion dead {without_dead:?}"),
            ),
        ),
        (
            "without a faction table a foe that targets the party counts",
            check(
                targeted == [1, 2] && out_of_range == [2] && untargeted.is_empty(),
                format!(
                    "targeted at 20 m {targeted:?}, a fight 90 m ahead {out_of_range:?}, no \
                     target {untargeted:?}"
                ),
            ),
        ),
    ]
}

/// Those a living fighter in `snapshot` fights (`weapons::armed`'s
/// `targeted`).
fn fought(snapshot: Option<&Snapshot>) -> std::collections::BTreeSet<SimId> {
    snapshot
        .into_iter()
        .flat_map(|snapshot| &snapshot.entities)
        .filter_map(|e| e.fighter.as_ref().filter(|f| f.alive())?.target)
        .collect()
}

/// What the firing motion (`recoil`) needs of `figure` this frame, from
/// its guns in hand (`gun`), whether its holder is `alive`, and whether the
/// player looks through its eyes (`looked_through`), at `ms`. `None` for
/// what shoots nothing (a stun baton) or no gun at all.
fn firing_of(
    figure: &Figure,
    gun: Option<&Wielded>,
    (alive, looked_through): (bool, bool),
    ms: f64,
) -> Option<crate::recoil::Firing> {
    let wielded = gun?;
    let held = wielded.held_ups().map(|held| held.and_then(|(gun, _)| gun));
    let blasters = held.map(|gun| gun.map(|gun| gun.blaster));
    if blasters.iter().all(Option::is_none) {
        return None;
    }
    // A gun held in both hands kicks as a rifle before the eyes, or as a
    // heavy repeater, and any other as a pistol (`fp_hands::Hold`).
    let pair = wielded.pair();
    // A lightsaber and a pistol held together: the pistol is the left
    // hand's, and it kicks as a pistol does.
    let hybrid = wielded.hybrid();
    let eye_gun = match held[0] {
        Some(gun)
            if !pair && !gun.one_handed && weapons::handling(gun.blaster).support.is_some() =>
        {
            if wielded.heavy_repeater() {
                crate::recoil::EyeGun::Heavy
            } else {
                crate::recoil::EyeGun::Rifle
            }
        }
        _ => crate::recoil::EyeGun::Pistol,
    };
    let wield = if hybrid {
        aim_pose::Wield::Pistol
    } else {
        aim_pose::wield_of(figure.breath.wield)
    };
    Some(crate::recoil::Firing {
        wield: Some(wield),
        blasters,
        shots: hand_shots(figure, pair || hybrid),
        streak: figure.streak,
        raise: figure.raise_share(ms),
        looked_through,
        eye_gun,
        alive,
    })
}

/// Adds the firing motion's turns (`recoil::turns`) over the body's pose,
/// whatever it shows, after the arms hold the guns where the shots pushed
/// them (`gun_aim`). A pistol's forearm and upper arm follow its kick, and
/// sustained fire leans the chest in. A rifle's chest turns before the arms
/// reach the gun (`recoil::Push::chest_deg`). `gun` is the body's guns in
/// hand, `alive` whether its holder lives, and `looked_through` whether the
/// player looks through its eyes. A turn's pitch is about the body's right and its yaw
/// about its up, both taken from the way the legs face
/// (`recoil::rotation`).
fn recoil(
    figure: &Figure,
    transforms: &mut impl Transforms,
    (nodes, rig): (&[Entity], &BodyRig),
    (gun, alive, looked_through): (Option<&Wielded>, bool, bool),
    (ms, to_model): (f64, Quat),
) {
    let Some(firing) = firing_of(figure, gun, (alive, looked_through), ms) else {
        return;
    };
    let turns = crate::recoil::turns(&firing, ms);
    if turns.is_empty() {
        return;
    }
    let legs = figure.yaw().unwrap_or(0.0).to_radians();
    let right = to_model * Vec3::new(legs.sin(), -legs.cos(), 0.0);
    let up = to_model * Vec3::Z;
    let model = rig.model();
    for turn in turns {
        let Some(node) = (0..model.nodes.len())
            .find(|&node| model.nodes[node].name.eq_ignore_ascii_case(turn.node))
        else {
            continue;
        };
        let rotation = crate::recoil::rotation(&turn, right, up);
        turn_in_model(transforms, (nodes, &rig.rest), node, rotation);
    }
}

/// Each hand's last shot and the one before, as the motion of `pair` or of
/// one gun reads them (`recoil::Shots::held`).
fn hand_shots(figure: &Figure, pair: bool) -> crate::recoil::Shots {
    crate::recoil::Shots::held(figure.shots, pair)
}

/// What a player's gun has done lately, for `lowers_by_itself`. Each time
/// is in sim ms, None if it never happened.
#[derive(Debug, Clone, Copy, Default)]
struct Lately {
    /// A fight is near the character (`Figure::embattled`), or it has a
    /// target.
    fighting: bool,
    /// Its last shot.
    shot: Option<f64>,
    /// When it last aimed, charged a shot or fired a burst
    /// (`Figure::busy_ms`).
    busy: Option<f64>,
    /// Its last blow dealt or taken (`Fighter::combat_until`).
    blow: Option<f64>,
    /// When a tap of the draw or holster key last took it out of the low
    /// ready (`holster_view::raised_ms`).
    raised: Option<f64>,
}

/// Whether a player's gun goes to the low ready by itself at `ms`. The
/// Combat option "Automatic low ready" gives the wait (`after`, ms), or None
/// while it is off. The gun goes down when no fight is near and the
/// character has no target, and when its last shot, aim, charge, burst,
/// blow and tap out of the low ready are all at least that long ago. A time
/// after `ms` comes from before a load and counts as never.
fn lowers_by_itself(after: Option<f64>, lately: Lately, ms: f64) -> bool {
    let Some(after) = after else {
        return false;
    };
    let quiet = |at: Option<f64>| at.is_none_or(|at| at > ms || ms - at >= after);
    !lately.fighting
        && quiet(lately.shot)
        && quiet(lately.busy)
        && quiet(lately.blow)
        && quiet(lately.raised)
}

/// The probe of `lowers_by_itself` ("first person guns"). With the option at
/// 4 seconds, a gun quiet for 5 seconds goes down. It stays up after a shot,
/// an aim, a blow or a tap 3 seconds ago, in a fight, and with a target.
/// With the option at 10 seconds it stays up 8 seconds after a shot and goes
/// down after 11. With the option off it never goes down. A shot whose time
/// is after now, from before a load, counts as never.
#[cfg(feature = "probes")]
pub(crate) fn lowers_by_itself_checks() -> Result<String, String> {
    let ms = 20_000.0;
    let quiet = Lately {
        shot: Some(ms - 5000.0),
        busy: Some(ms - 5000.0),
        blow: Some(ms - 5000.0),
        raised: Some(ms - 5000.0),
        ..Lately::default()
    };
    let ago = |at: f64| Some(ms - at);
    let four = Some(4000.0);
    let ten = Some(10_000.0);
    // The quiet gun with one thing done `at` ms ago.
    let shot = |at: f64| Lately {
        shot: ago(at),
        ..quiet
    };
    let aimed = |at: f64| Lately {
        busy: ago(at),
        ..quiet
    };
    let struck = |at: f64| Lately {
        blow: ago(at),
        ..quiet
    };
    let tapped = |at: f64| Lately {
        raised: ago(at),
        ..quiet
    };
    let fighting = Lately {
        fighting: true,
        ..quiet
    };
    let long_quiet = Lately {
        shot: ago(11_000.0),
        busy: ago(11_000.0),
        blow: ago(11_000.0),
        raised: ago(11_000.0),
        ..quiet
    };
    let loaded = Lately {
        shot: Some(ms + 3000.0),
        ..quiet
    };
    let lowered = |after: Option<f64>, lately: Lately| lowers_by_itself(after, lately, ms);
    let cases = [
        ("quiet for 5 s", lowered(four, quiet), true),
        ("never anything", lowered(four, Lately::default()), true),
        ("a shot 3 s ago", lowered(four, shot(3000.0)), false),
        ("an aim 3 s ago", lowered(four, aimed(3000.0)), false),
        ("a blow 3 s ago", lowered(four, struck(3000.0)), false),
        ("a tap 3 s ago", lowered(four, tapped(3000.0)), false),
        ("a fight near or a target", lowered(four, fighting), false),
        ("10 s, a shot 8 s ago", lowered(ten, shot(8000.0)), false),
        ("10 s, quiet for 11 s", lowered(ten, long_quiet), true),
        ("off", lowered(None, quiet), false),
        ("a shot after now", lowered(four, loaded), true),
    ];
    let wrong: Vec<_> = cases
        .iter()
        .filter(|(_, got, wanted)| got != wanted)
        .map(|(case, got, _)| format!("{case}: {got}"))
        .collect();
    let told = format!("{} cases; wrong (case, lowered): {wrong:?}", cases.len());
    if wrong.is_empty() {
        Ok(told)
    } else {
        Err(told)
    }
}

/// The gun `wielded` has out held up and aimed down its shots' way
/// (`asset_ja::rig::Aim`, KOTOR model space by `to_model` from the body at
/// `soles`): eased in over `AIM_EASE_MS` as the torso takes its ready or
/// shot animation with the gun out (`armed`) and its holder alive, and out
/// as the gun goes away (`HOLSTER_BLEND_MS`) or anything else plays; fully
/// aimed for `SHOT_AIM_MS` after a shot; pushed back and kicked up by its
/// last shot, with the shoulder and a rifle's chest giving way, less far
/// the further a rifle is raised (`recoil::push`); held up before
/// the `eye` (`Cast::eye`) as `fp_hands` says. A player's gun seen from behind aims
/// at the point under its crosshair (`sighted`, units, game space:
/// `aim_pose::sighted`), where its bolts go. `own` says that the figure is
/// the player's own character.
/// None without a gun, or once eased out.
fn gun_aim(
    figure: &mut Figure,
    at: &Blended,
    (wielded, armed, drawn, under): (Option<&Wielded>, bool, Option<DrawPose>, f32),
    ms: f64,
    (to_model, soles, eye, sighted, own): (Quat, Vec3, Option<Vec3>, Option<Vec3>, bool),
    body_reach: f32,
) -> Vec<Aim> {
    // What shoots nothing (a stun baton) is held up only before the eye.
    let guns = wielded.map_or([None, None], Wielded::held_ups);
    let guns = guns.map(|gun| gun.filter(|(gun, _)| gun.is_some() || eye.is_some()));
    let pair = wielded.is_some_and(Wielded::pair);
    let hybrid = wielded.is_some_and(Wielded::hybrid);
    let has_gun = guns.iter().any(Option::is_some);
    let up = armed && at.alive && has_gun && under > 1.0 - WHOLE;
    figure.gunned = eye.is_some() && up && guns[0].is_some_and(|(gun, _)| gun.is_some());
    // A gun ready or shooting; a stun baton's torso, following the legs but
    // for a punch (`motion::weapon`), between punches. Looked through, a gun
    // is also held through JA's pain (`pained`). With a lightsaber and a
    // pistol held together, the left hand's pistol stays aimed while the
    // right hand plays the lightsaber's animations, and it eases out during
    // a swing.
    let torso = at.state.torso.anim;
    let holding = up
        && if hybrid {
            !sim::motion::is_saber_swing_anim(torso)
        } else {
            match guns[0] {
                Some((Some(_), _)) => {
                    matches!(
                        torso,
                        Anim::TORSO_WEAPONREADY2
                            | Anim::TORSO_WEAPONREADY3
                            | Anim::BOTH_ATTACK2
                            | Anim::BOTH_ATTACK3
                    ) || (eye.is_some() && pained(&at.state))
                }
                _ => torso == at.state.legs.anim,
            }
        };
    let frame_ms = figure.aim_ms.map_or(0.0, |was| (ms - was).max(0.0)) as f32;
    figure.aim_ms = Some(ms);
    let shots = hand_shots(figure, pair || hybrid).last;
    let shooting = up
        && shots
            .iter()
            .flatten()
            .any(|shot| (0.0..SHOT_AIM_MS).contains(&(ms - shot)));
    let (target, ease_ms) = if holding || shooting {
        (
            1.0,
            if shooting {
                AIM_EASE_MS.min(35.0)
            } else {
                AIM_EASE_MS
            },
        )
    } else {
        (0.0, HOLSTER_BLEND_MS / 3.0)
    };
    let firing = firing_of(figure, wielded, (at.alive, eye.is_some()), ms);
    let raised = figure.raise_share(ms);
    let mut ps = at.state;
    ps.view = at.view;
    ps.origin = at.origin;
    let [forward, right, view_up] = view_axes(at);
    // A draw or a holster under way leads the arms (`draw_anim`): aimed
    // as far as it has them, their hands on the holstered guns as far.
    let holsters = wielded.map_or([None; 2], Wielded::holsters);
    let moving = drawn.filter(|_| !figure.drawing.settled());
    // Looking through the eyes, the first gun says how the guns are held
    // (`fp_hands::Hold`), and the hold follows what the holder does
    // (`fp_hands::Carry`). A single pistol looked through the own eyes is
    // held in both hands or in one, as the "Pistol grip" option says
    // (`fp_hands::pistol_grip`), at the hip and at the sights alike.
    // Seen from outside, the player's own single pistol is held in the grip
    // that the same option says, and every other character holds a single
    // pistol in both hands.
    let lone_pistol = wielded.is_some_and(Wielded::single_pistol);
    let one_hand = own && !crate::fp_hands::pistol_grip();
    let both = if eye.is_some() {
        crate::fp_hands::pistol_grip()
    } else {
        lone_pistol && !one_hand
    };
    // A gun that shoots, alone in the hand, looked through the own eyes. A
    // gun held in both hands as a rifle is takes its own hold before this
    // counts (`first`).
    let single_pistol =
        |gun: Option<sim::combat::saber::Gun>| gun.is_some() && !pair && eye.is_some();
    let first = guns[0].map(|(gun, _)| {
        let two_handed = gun.is_some_and(|gun| {
            !pair && !gun.one_handed && weapons::handling(gun.blaster).support.is_some()
        });
        match (gun.map(|gun| gun.blaster), two_handed) {
            (Some(sim::combat::sheet::Blaster::Repeater), true) => crate::fp_hands::Hold::Heavy,
            (_, true) => crate::fp_hands::Hold::Rifle,
            _ if both && (single_pistol(gun) || eye.is_none()) => crate::fp_hands::Hold::BothHands,
            _ => crate::fp_hands::Hold::Pistol,
        }
    });
    // A single pistol before the eyes eases from one grip to the other as
    // the player switches it (`fp_hands::Grip`, `grip_view`). Anything else
    // takes the grip the options say at once, so a pistol drawn later
    // starts there.
    let pistol_grip = eye.is_some()
        && matches!(
            first,
            Some(crate::fp_hands::Hold::Pistol | crate::fp_hands::Hold::BothHands)
        )
        && guns[0].is_some_and(|(gun, _)| single_pistol(gun));
    // A single pistol seen from outside eases between the grips too, as its
    // holder's commands change the grip.
    if pistol_grip || (eye.is_none() && lone_pistol) {
        figure.grip.step(both, frame_ms / 1000.0);
    } else {
        figure.grip.snap(both);
    }
    let grip = figure.grip.both(both);
    // How the first gun is held on a body seen from outside, and how its
    // holder stands with it (`fp_hands::Outside`).
    let stance = |left: bool| match (eye, first) {
        (None, Some(kind)) => Some(crate::fp_hands::Outside::of(
            kind,
            (pair, left),
            grip,
            wielded.is_some_and(Wielded::heavy_repeater),
        )),
        _ => None,
    };
    if first.is_some() {
        let now = ms.max(0.0) as u64;
        let fighter = at.fighter.as_ref();
        let since_shot = shots
            .iter()
            .flatten()
            .map(|shot| ms - shot)
            .fold(f64::MAX, f64::min);
        let shooting = fighter.map(|fighter| &fighter.shooting);
        let busy = shooting.is_some_and(|shooting| {
            shooting.aim > 0 || shooting.charging_from.is_some() || shooting.burst > 0
        });
        let [x, y, _] = at.state.velocity;
        let shoots = guns[0].is_some_and(|(gun, _)| gun.is_some());
        if busy {
            figure.busy_ms = Some(ms);
        }
        // A player's character, whose commands keep its weapon out
        // (`sim::holds::KEEP_OUT`), holds its gun ready until its player
        // lowers it with a tap of the draw or holster key
        // (`sim::holds::LOWERED`, `holster_view`). Out of a fight, its gun
        // also goes to the low ready by itself once it has been quiet for
        // the time that the "Automatic low ready" option says
        // (`lowers_by_itself`).
        let holds = fighter.map_or(0, |fighter| fighter.last_command.holds);
        let player = holds & sim::holds::KEEP_OUT != 0;
        let lately = Lately {
            fighting: figure.embattled || fighter.is_some_and(|fighter| fighter.target.is_some()),
            shot: shots.iter().flatten().copied().reduce(f64::max),
            busy: figure.busy_ms,
            blow: fighter
                .filter(|fighter| fighter.combat_until > 0)
                .map(|fighter| fighter.combat_until.saturating_sub(sim::combat::COMBAT_MS) as f64),
            raised: own
                .then(crate::holster_view::raised_ms)
                .flatten()
                .map(|ms| ms as f64),
        };
        // Only the local player's gun goes to the low ready by itself using
        // the local client's option; remote players keep their own `LOWERED`
        // hold bit without local settings leaking onto them.
        let by_itself = own
            && player
            && shoots
            && !busy
            && holds & sim::holds::LOWERED == 0
            && lowers_by_itself(crate::fp_hands::low_ready_after_ms(), lately, ms);
        if by_itself {
            crate::holster_view::note_lowered_by_itself(now);
        }
        let ready = if player {
            busy || (holds & sim::holds::LOWERED == 0 && !by_itself)
        } else {
            // A fight near a party member keeps its gun ready for as long
            // as the fight lasts, whether or not it shoots, and whether or
            // not it sees a foe (`embattled`).
            busy || figure.embattled
                || since_shot < READY_AFTER_SHOT_MS
                || fighter.is_some_and(|fighter| {
                    fighter.target.is_some()
                        || fighter.combat_until.saturating_add(READY_AFTER_BLOW_MS)
                            > now.saturating_add(sim::combat::COMBAT_MS)
                })
        };
        figure.carry.step(
            crate::fp_hands::Doing {
                ready,
                shooting: busy || since_shot < RUN_AFTER_SHOT_MS,
                raised: figure.raise_eased(ms),
                // A gun that shoots is raised to the eye in first person unless
                // the option to aim down the sights is off. KOTOR's Heavy
                // Repeating Blaster never is, and it is pulled in toward the
                // middle instead (`Poses::braced`). Third-person bodies keep
                // `to_eye = false` so the first-person ADS option never alters
                // third-person carry blending.
                to_eye: eye.is_some()
                    && shoots
                    && crate::fp_hands::sights_on()
                    && !wielded.is_some_and(Wielded::heavy_repeater),
                speed: x.hypot(y) * UNIT,
                grounded: at.state.ground.is_some(),
                view: [at.view[0], at.view[1]],
            },
            ms,
        );
    }
    // How a man stands with the gun out, seen from outside
    // (`asset_ja::rig::Posture`): none with the gun away.
    figure.posture = stance(false).filter(|_| up).map(|stance| {
        let (lean, sink) = stance.posture(&figure.carry);
        asset_ja::rig::Posture { lean, sink }
    });
    let mut aims = Vec::new();
    for (hand, gun) in guns.into_iter().enumerate() {
        let aim = &mut figure.aim[hand];
        *aim += (target - *aim) * (1.0 - (-frame_ms / ease_ms).exp());
        if let Some(drawn) = moving {
            *aim = drawn.aim;
        }
        let Some((gun, shape)) = gun else {
            continue;
        };
        // A pistol longer than KOTOR's blaster pistol is drawn shrunk before
        // its holder's own eyes (`weapons::eye_scale`), so it is held as its
        // shrunk shape there.
        let shrunk;
        let shape = if eye.is_some() && gun.is_some_and(|gun| gun.one_handed) {
            let scale = weapons::eye_scale(shape, pair, figure.carry.sighted());
            if (scale - 1.0).abs() > 1e-4 {
                shrunk = shape.scaled(scale);
                &shrunk
            } else {
                shape
            }
        } else {
            shape
        };
        let blaster = gun.map(|gun| gun.blaster);
        let stow = moving
            .zip(holsters[hand])
            .map(|(drawn, (node, place))| Stowed {
                node,
                place: (place.rotation, place.translation),
                share: drawn.stow,
            });
        let weight = *aim * under;
        if weight < 1e-3 && stow.is_none_or(|stow| stow.share < 1e-3) {
            continue;
        }
        let handling = blaster.map_or(weapons::Handling::STILL, weapons::handling);
        // The other hand holds a gun only where both hands do: not a
        // pistol, nor either gun of a pair, nor a hybrid off-hand pistol.
        let hand_alone = pair || hybrid || gun.is_some_and(|gun| gun.one_handed);
        let push = firing.map_or_else(Default::default, |firing| {
            crate::recoil::push(&firing, hand, ms)
        });
        // The barrel aims at the shot's way `CONVERGE` units out, where the
        // bolt drawn from the muzzle meets it (`combat_fx::Path`); what
        // shoots nothing, along the view. A pair's left gun from its own
        // muzzle (`sim::hand_muzzle`), held up mirrored before the eye. A
        // player's gun seen from behind aims at the point under its
        // crosshair, so the barrel meets the crosshair's line there rather
        // than running beside it.
        let side = if hand == 1 { Side::Left } else { Side::Right };
        let muzzle = Vec3::from_array(match blaster {
            Some(blaster) => sim::hand_muzzle(
                &ps,
                sim::combat::weapons::primary(blaster).muzzle,
                hand as u8,
            ),
            None => sim::muzzle(&ps, [0.0; 3]),
        });
        let target = sighted
            .filter(|_| eye.is_none() && blaster.is_some())
            .unwrap_or(muzzle + forward * crate::fight_effects::CONVERGE);
        // The way from the middle between a pair's two muzzles to the point
        // under a player's crosshair, seen from behind (`ease` below).
        let pair_way = sighted
            .filter(|_| pair && eye.is_none())
            .zip(blaster)
            .and_then(|(point, blaster)| {
                let [ahead, _, up] = sim::combat::weapons::primary(blaster).muzzle;
                let middle = Vec3::from_array(sim::muzzle(&ps, [ahead, 0.0, up]));
                (point - middle).try_normalize()
            });
        // Looking through the eyes, a gun is held before them as its
        // holder's state says (`fp_hands::Carry::pose`): ready, at ease,
        // at a run or pulled in. A gun that shoots comes up to the eye as
        // the player raises it to aim (`sights_held`), and its barrel turns
        // to the line the eye looks along. It lags behind the view as the
        // view turns, and it rolls on its way up to the eye and settles
        // there (`fp_hands::Carry::turn`, `fp_hands::cant_deg`,
        // `fp_hands::Carry::settle`). A shot turns it a little to one side
        // and rolls it (`recoil::Push`). It turns with the camera through a
        // shake and the shot's kick (`Cast::eye_turn`).
        //
        // A stun baton or a plasma torch (what shoots nothing) is held
        // upright before the eyes instead (`fp_hands::baton_held`). The hand
        // is turned by its own ways, not by the baton's shape: it points
        // ahead from the wrist to the knuckles, and the baton runs up out of
        // the thumb's side of the fist, as KOTOR's swords run up its +Z
        // (`baton`). The steps sway it as they sway a gun
        // (`fp_hands::Carry::sway`).
        let baton = eye.is_some() && gun.is_none();
        let (target, hold, upright, view) = match (eye, first) {
            (Some(eye), Some(_)) if baton => {
                let eyes = eyes(at, eye);
                let axes = crate::fp_hands::carry_axes(at.view, crate::fp_hands::CARRY_PITCH);
                let (fist, way, stick) = crate::fp_hands::baton_held(figure.carry.baton(), axes);
                let [ahead, across, down] = figure.carry.sway();
                let [carry_ahead, carry_right, carry_up] = axes;
                let hold =
                    eyes + fist + carry_ahead * ahead + carry_right * across - carry_up * down;
                let target = hold + way * (crate::fight_effects::CONVERGE * UNIT);
                (target, Some(hold), to_model * stick, None)
            }
            (Some(eye), Some(kind)) => {
                let eyes = eyes(at, eye);
                let up = figure.carry.sighted();
                let stocked = handling.support.is_some() && !hand_alone;
                // The frame the gun is carried in follows a steep look only
                // so far at ease (`fp_hands::CARRY_PITCH`). Ready, it
                // follows the look all the way down
                // (`fp_hands::READY_PITCH`). A pistol follows the look all
                // the way down and up, at ease and ready
                // (`fp_hands::follows_all_the_way`). Raised to the eye, a
                // gun follows the look at least as far as the sights'
                // limits.
                let pistol = crate::fp_hands::follows_all_the_way(kind, pair);
                let ready = figure.carry.follows_view();
                let most = std::array::from_fn(|i| {
                    let (carried, readied) = if pistol {
                        (
                            crate::fp_hands::AT_EASE_PITCH[i],
                            crate::fp_hands::PISTOL_READY_PITCH[i],
                        )
                    } else {
                        (
                            crate::fp_hands::CARRY_PITCH[i],
                            crate::fp_hands::READY_PITCH[i],
                        )
                    };
                    let hip = carried + (readied - carried) * ready;
                    let sights = crate::fp_hands::SIGHTS_PITCH[i].max(hip);
                    hip + (sights - hip) * up
                });
                let axes = crate::fp_hands::carry_axes(at.view, most);
                let length = if stocked {
                    (shape.muzzle - shape.seat).dot(shape.barrel).max(0.2)
                } else {
                    0.0
                };
                let mirrored = if side == Side::Left { -1.0 } else { 1.0 };
                // A single pistol's hold mixes one hand's poses and both
                // hands' as far as its grip is switched (`fp_hands::Grip`).
                let poses = if pistol_grip && hand == 0 {
                    crate::fp_hands::pistol_poses(grip)
                } else {
                    kind.poses_in(pair)
                };
                // A ready gun's barrel runs to its aim point placed along
                // the view itself, so it points where the view looks however
                // steeply. Its place stays in the carry frame
                // (`fp_hands::held_following`).
                let (muzzle, aim) = crate::fp_hands::held_following(
                    figure.carry.pose(&poses),
                    (length, mirrored),
                    figure.carry.sway(),
                    (axes, [forward, right, view_up]),
                    ready,
                );
                let low = eyes + muzzle;
                let far = crate::fight_effects::CONVERGE * UNIT;
                let low_at = low + (aim - muzzle).normalize_or(forward) * far;
                let (sights, looked_at) = sights_held(
                    eyes,
                    [forward, right, view_up],
                    (side, pair, stocked),
                    shape,
                );
                let hold = low.lerp(sights, up);
                let target = low_at.lerp(looked_at, up);
                // The gun turns about a point near its rear: its seat at the
                // hip, near its rear sight at the eye, and a pistol near
                // where the hand grips it. Its lag and its sway at the
                // sights turn it, and a shot turns it to one side.
                let barrel = (target - hold).normalize_or(forward);
                let back = if stocked {
                    length * (1.0 - crate::fp_hands::REAR_SIGHT_SHARE * up)
                } else {
                    crate::fp_hands::PISTOL_PIVOT_M
                };
                let pivot = hold - barrel * back;
                let [lift, swing] = figure.carry.turn();
                let swing = swing + push.side_deg * mirrored;
                let turn = Quat::from_axis_angle(view_up, swing.to_radians())
                    * Quat::from_axis_angle(right, lift.to_radians());
                let hold = pivot + turn * (hold - pivot);
                let target = pivot + turn * (target - pivot);
                // As it arrives at the eye, its rear rises past the line of
                // sight a few millimetres and comes back.
                let settle = figure.carry.settle(ms);
                let hold = hold + view_up * (crate::fp_hands::SETTLE_M * settle);
                // A grip switch under way dips the pistol a little, and
                // rolls it toward the left hand below (`fp_hands::Grip`).
                let (dip, grip_roll) = if pistol_grip && hand == 0 {
                    (figure.grip.dip_m(up), figure.grip.roll_deg(up))
                } else {
                    (0.0, 0.0)
                };
                let hold = hold - view_up * dip;
                let target = target - view_up * dip;
                // The camera turns past the view with a shake and the shot's
                // kick (`Cast::eye_turn`). The gun turns with it about the
                // eyes, so it keeps its place in the view.
                let turned = view_turn(at.view, figure.eye_turn);
                let hold = eyes + turned * (hold - eyes);
                let target = eyes + turned * (target - eyes);
                // Its roll: the cant on its way to the eye, past upright as
                // it settles, the shot's roll and a grip switch's. A positive
                // roll takes its top to the left. A pair's left gun rolls the
                // other way.
                let roll = (crate::fp_hands::cant_deg(up)
                    - crate::fp_hands::SETTLE_ROLL_DEG * settle
                    + push.roll_deg
                    + grip_roll)
                    * mirrored;
                // The gun's up is the view's up, turned with the camera
                // (`turned`), and rolled about the barrel. Looking level
                // that is the world's up. A gun that points steeply up or
                // down would turn over as the view moved if it held the
                // world's up, so it keeps its place in the view instead.
                let barrel = to_model * (target - hold).normalize_or(forward);
                let up_way = to_model * (turned * view_up);
                let upright = crate::fp_hands::gun_up(barrel, up_way, roll);
                let view = asset_ja::rig::ViewFrame {
                    right: to_model * (turned * right),
                    up: up_way,
                };
                (target, Some(hold), upright, Some(view))
            }
            _ => (target * UNIT, None, Vec3::Z, None),
        };
        let hold = hold.map(|hold| to_model * (hold - soles));
        // Seen from outside, a gun is carried as its holder's state says
        // (`fp_hands::Carry::pose_outside`): at the low ready, ready,
        // aiming, and at a run. The holds are a body's own
        // (`fp_hands::Outside`), measured from the middle between its
        // shoulders as they are drawn (`asset_ja::rig::Ease`).
        //
        // The frame they are measured in is level and turns only with the
        // way the body looks. It does not tip with the look. A player seen
        // from behind looks down at the ground ahead, and a frame tipped 25
        // degrees down about the head would take a rifle's grip back into
        // the belly, with the hands at the hips and the elbows out. It does
        // not lean with the body either, so a body that leans into a run
        // does not leave the hold behind.
        //
        // Every gun seen from outside is held in its own stance
        // (`fp_hands::Outside`): at the low ready, ready and aiming. Its
        // frame follows the look up and down as far as the gun is ready.
        //
        // - A shot fired without [Aim] held leaves the gun where the ready
        //   stance holds it. The ready stance points every gun level, so
        //   the shot leaves from it, and the gun does not go up and down
        //   with every shot.
        // - A rifle raised to aim is placed by its stock at the shoulder
        //   (`Aim::butt`), so its stance lets go of it as far as it is
        //   raised (`lifted`).
        // - A player's pair seen from behind points toward the point under
        //   the crosshair, both guns along the line from the middle between
        //   their muzzles, so they stay side by side.
        //
        // The guns keep their shots' kick, and the stance fades with the
        // aim, so a gun put away eases back to the body's own pose. Before,
        // only a pair was held so. Any other gun that was ready and not at
        // a run kept JA's own ready pose, and a single pistol was always
        // held in one hand.
        let outside = stance(side == Side::Left);
        let shouldered = outside.is_some_and(crate::fp_hands::Outside::shouldered);
        let lifted = raised.clamp(0.0, 1.0);
        let ease = match outside {
            Some(stance) => {
                let kept = if shouldered { 1.0 - lifted } else { 1.0 };
                let share = weight.min(1.0) * kept * crate::fp_tune::get().third;
                (share > 1e-3).then(|| {
                    let stocked = handling.support.is_some() && !hand_alone;
                    let length = if stocked {
                        (shape.muzzle - shape.seat).dot(shape.barrel).max(0.2)
                    } else {
                        0.0
                    };
                    let mirrored = if side == Side::Left { -1.0 } else { 1.0 };
                    // The stances were measured on the player's male body.
                    // Scaling the pose's anchor (stock seat for stocked guns,
                    // muzzle for pistols) by `BodyRig::reach` fits the gun to
                    // the holder's arm length without shrinking or stretching
                    // a stocked gun's rigid barrel length.
                    let pose = figure
                        .carry
                        .pose_outside(&stance.poses())
                        .scaled(body_reach);
                    let follows = figure.carry.follows_view();
                    let (muzzle, aim) = crate::fp_hands::carried_outside_looking(
                        pose,
                        (length, mirrored),
                        [at.view[0] * follows, at.view[1]],
                    );
                    let aim = match pair_way {
                        Some(way) => {
                            let own = (aim - muzzle).normalize_or(way);
                            muzzle + own.lerp(way, follows).normalize_or(way) * muzzle.distance(aim)
                        }
                        None => aim,
                    };
                    asset_ja::rig::Ease {
                        hold: to_model * muzzle,
                        target: to_model * aim,
                        share: share.min(1.0),
                        kicks: true,
                    }
                })
            }
            None => None,
        };
        // A pistol held in both hands has the left hand beside its grip,
        // over the fingers of the right hand (`GunShape::beside_grip`). A
        // single pistol takes the left hand as far as its grip is in both
        // hands (`fp_hands::Grip`), so the left hand comes onto it or goes
        // off it as the grip is switched, and keeps to it as the pistol is
        // raised to the eye (`on_gun`, `Aim::support_free`).
        let both_hands = hand == 0
            && matches!(
                first,
                Some(crate::fp_hands::Hold::Pistol | crate::fp_hands::Hold::BothHands)
            )
            && grip > 0.0
            && (single_pistol(gun) || (eye.is_none() && lone_pistol));
        let on_gun = if both_hands { grip } else { 1.0 };
        // A baton held before the eyes is turned by the hand's own ways: the
        // weapon node's origin is the grip, its +Y the way the hand points
        // and its +Z the way the baton runs up out of the fist, as a
        // readied grenade's hand is turned (`grenade_aim`).
        let (muzzle, barrel, top) = if baton {
            (Vec3::ZERO, Vec3::Y, Vec3::Z)
        } else {
            (shape.muzzle, shape.barrel, shape.up)
        };
        aims.push(Aim {
            side,
            target: to_model * (target - soles),
            muzzle,
            barrel,
            up: top,
            upright,
            view,
            support: handling
                .support
                .filter(|_| !hand_alone)
                .map(|share| shape.foregrip(share) - shape.up * weapons::support_drop(blaster))
                .or_else(|| both_hands.then(|| shape.beside_grip())),
            support_way: if both_hands {
                asset_ja::rig::SupportWay::Beside
            } else {
                asset_ja::rig::SupportWay::Under
            },
            // Looked through its own eyes, the body takes its left hand
            // off the gun to hold it out for a Force power (`casts`), and
            // off a single pistol held in one hand.
            // Seen from outside, the left hand is on a single pistol as far
            // as its grip is in both hands.
            support_free: if eye.is_some() {
                figure.casting.max(1.0 - on_gun)
            } else {
                1.0 - on_gun
            },
            // Both hands on a rifle seen from outside: its stock at the
            // shoulder, as far as it is raised or a shot brings it up. A
            // repeating blaster stays at the hip (`Outside::shouldered`).
            butt: (handling.support.is_some() && !hand_alone && shouldered)
                .then_some((shape.seat, lifted)),
            // Looked through its own eyes, a single pistol at the hip has its
            // right elbow pointed the way its grip says (`pistol_elbow_deg`),
            // so the wrist stays natural. Raised to the eye, the elbow goes
            // back to where the pose has it. Seen from outside, each stance
            // says which way its gun arm's elbow points
            // (`fp_hands::Outside::elbow`): back while the arm hangs at the
            // low ready, and down and a little out while it is held up.
            // Without that, the elbows of a pair would stay where the body's
            // own animation has them, out to the sides.
            elbow: match (eye, first) {
                (
                    Some(_),
                    Some(crate::fp_hands::Hold::Pistol | crate::fp_hands::Hold::BothHands),
                ) if hand == 0 && single_pistol(gun) => Some((
                    crate::fp_hands::pistol_elbow_deg(grip).to_radians(),
                    1.0 - figure.carry.sighted(),
                )),
                (None, Some(_)) => outside
                    .and_then(|stance| stance.elbow(&figure.carry))
                    .map(|(out, _)| (out, 1.0)),
                _ => None,
            },
            elbow_back: outside
                .and_then(|stance| stance.elbow(&figure.carry))
                .map_or(0.0, |(_, back)| back),
            forward: handling.forward,
            kick: (push.up_deg.to_radians(), push.back_m),
            kick_pivot: push.pivot,
            shoulder: push.shoulder_deg.to_radians(),
            chest: push.chest_deg.to_radians(),
            weight,
            hold,
            stow,
            ease,
        });
    }
    aims
}

/// How the gun in `body`'s right hand (its shape `shape`) and its head line
/// up with `point` (units, game space) as `transforms` pose them now, the
/// gun raised as far as `raise` says and pushed by its last shot as `push`
/// says (`aim_pose::Sight`). None for a body not retargeted from JA's
/// skeleton.
fn sight_of(
    body: &Body,
    (shape, support): (&crate::weapons::GunShape, Option<Vec3>),
    (point, raise, push): (Vec3, f32, crate::recoil::Push),
    transforms: &Query<&mut Transform>,
) -> Option<crate::aim_pose::Sight> {
    let Look::Retargeted { rig, .. } = &body.look else {
        return None;
    };
    let model = rig.model();
    let find = |name: &str| {
        (0..model.nodes.len()).find(|&n| model.nodes[n].name.eq_ignore_ascii_case(name))
    };
    let hand = find("rhand")?;
    let root = *transforms.get(body.root).ok()?;
    let placed = |node: usize| placed_in_model(transforms, (&body.nodes, &rig.rest), node);
    let in_model = placed(hand)?;
    let gun = root.mul_transform(in_model);
    // The stock and the support hand, in the model's space (metres).
    let at = |name: &str| Some(placed(find(name)?)?.translation);
    let stock = in_model.transform_point(shape.butt);
    let muzzle_in_model = in_model.transform_point(shape.muzzle);
    let ahead = ((muzzle_in_model - stock) * Vec3::new(1.0, 1.0, 0.0)).normalize_or_zero();
    let right = ahead.cross(Vec3::Z);
    let stock_m = at("rbicep_g").map(|shoulder| {
        let off = stock - shoulder;
        [off.dot(ahead), off.z, off.dot(right)]
    });
    let aside_m = at("rbicep_g").zip(at("lbicep_g")).map(|(r, l)| {
        let middle = (r + l) / 2.0;
        [
            (stock - middle).dot(right),
            (muzzle_in_model - middle).dot(right),
        ]
    });
    let mean = |names: [&str; 4]| -> Option<Vec3> {
        let mut sum = Vec3::ZERO;
        for name in names {
            sum += at(name)?;
        }
        Some(sum / 4.0)
    };
    let support_gap_m = support.and_then(|grip| {
        let knuckles = mean(["lafngrb_g", "lbfngrb_g", "lcfngrb_g", "ldfngrb_g"])?;
        let tips = mean(["lafngrt_g", "lbfngrt_g", "lcfngrt_g", "ldfngrt_g"])?;
        let palm = crate::aim_pose::support_palm(at("lhand_g")?, knuckles, tips);
        Some(palm.distance(in_model.transform_point(grip)))
    });
    let muzzle = gun.transform_point(shape.muzzle);
    let barrel = (gun.rotation * shape.barrel).normalize_or_zero();
    let target = point * UNIT;
    let head = body.head.as_ref().and_then(|bone| bone.facing(transforms));
    let head = head.map(|(at, facing)| (root.transform_point(at), root.rotation * facing));
    let degrees = |a: Vec3, b: Vec3| a.angle_between(b).to_degrees();
    let face = body.head.as_ref().and_then(|bone| bone.face(transforms));
    let seat = in_model.transform_point(shape.seat);
    let face_from_seat_m = face.map(|(at, ..)| {
        let off = at - seat;
        [off.dot(ahead), off.z, off.dot(right)]
    });
    let jaw = body.head.as_ref().and_then(|bone| bone.jaw(transforms));
    let jaw_over_seat_m =
        jaw.map(|jaw| (jaw - seat).dot((in_model.rotation * shape.up).normalize()));
    let face = face.map(|(at, looks, top)| {
        let (at, looks, top) = (
            root.transform_point(at),
            root.rotation * looks,
            root.rotation * top,
        );
        // The roll: how far the face's top leans to the right of the
        // upright plane along its look.
        let right = looks.cross(Vec3::Z).normalize_or_zero();
        let roll = top.dot(right).clamp(-1.0, 1.0).asin().to_degrees();
        (degrees(looks, target - at), roll)
    });
    Some(crate::aim_pose::Sight {
        raise,
        muzzle,
        target,
        barrel_off_deg: degrees(barrel, target - muzzle),
        head_off_gun_deg: head.map(|(_, facing)| degrees(facing, barrel)),
        head_off_target_deg: head.map(|(at, facing)| degrees(facing, target - at)),
        push_back_m: push.back_m,
        shoulder_deg: push.shoulder_deg,
        stock_m,
        aside_m,
        support_gap_m,
        face_off_target_deg: face.map(|(off, _)| off),
        face_roll_deg: face.map(|(_, roll)| roll),
        face_from_seat_m,
        jaw_over_seat_m,
    })
}

/// A gun held up (`gun_lines`): the hand bone that carries it, its weapon
/// node, its muzzle and barrel in that node's space, the point it aims at
/// in the model's space, and its kick up (radians, `Aim::kick`).
struct GunLine {
    hand: usize,
    weapon: usize,
    muzzle: Vec3,
    barrel: Vec3,
    target: Vec3,
    kick: f32,
}

/// Each gun of `aims` held up and not in its holster (`GunLine`), on the
/// body whose rig is `rig`.
fn gun_lines(rig: &BodyRig, aims: &[Aim]) -> Vec<GunLine> {
    let model = rig.model();
    let find = |name: &str| {
        (0..model.nodes.len()).find(|&node| model.nodes[node].name.eq_ignore_ascii_case(name))
    };
    (aims.iter())
        .filter(|aim| aim.weight > 0.0 && aim.stow.is_none_or(|stow| stow.share < 1e-3))
        .filter_map(|aim| {
            let (hand, weapon) = match aim.side {
                Side::Right => (find("rhand_g")?, find("rhand")?),
                Side::Left => (find("lhand_g")?, find("lhand")?),
            };
            Some(GunLine {
                hand,
                weapon,
                muzzle: aim.muzzle,
                barrel: aim.barrel,
                target: aim.target,
                kick: aim.kick.0 * aim.weight,
            })
        })
        .collect()
}

/// Turns each gun of `lines` by its hand bone at the wrist so that its
/// barrel runs from where its muzzle now stands to the point it aims at,
/// lifted by its kick, `share` of the way (how far the guns are raised, 0
/// to 1). What turned the chest after the arms were posed (the breathing,
/// the lean of sustained fire) then moves a raised gun but does not swing
/// it off what it aims at.
fn reaim(
    lines: &[GunLine],
    (nodes, rest): (&[Entity], &Rest),
    share: f32,
    transforms: &mut impl Transforms,
) {
    if share <= 0.0 {
        return;
    }
    for line in lines {
        let (Some(placed), Some(wrist)) = (
            placed_in_model(transforms, (nodes, rest), line.weapon),
            placed_in_model(transforms, (nodes, rest), line.hand),
        ) else {
            continue;
        };
        let (muzzle, wrist) = (placed.transform_point(line.muzzle), wrist.translation);
        let Some(now) = (placed.rotation * line.barrel).try_normalize() else {
            continue;
        };
        // The turn at the wrist carries the muzzle too, which changes the
        // way from the muzzle to the point: found again from where the turn
        // leaves the muzzle, a few times over.
        let mut turn = Quat::IDENTITY;
        for _ in 0..REAIM_STEPS {
            let moved = wrist + turn * (muzzle - wrist);
            let Some(way) = (line.target - moved).try_normalize() else {
                break;
            };
            turn = Quat::from_rotation_arc(now, asset_ja::rig::kicked(way, line.kick));
        }
        let turn = Quat::IDENTITY.slerp(turn, share.min(1.0));
        turn_in_model(transforms, (nodes, rest), line.hand, turn);
    }
}

/// Puts the support hand of `aim`'s gun back on it (`Retargeter::regrip`)
/// on the body whose rig is `rig`, its nodes posed as they stand. The hand
/// takes the gun at the place the body's last pose found (`eased`).
fn regrip<T: Transforms>(
    (rig, eased): (&BodyRig, &asset_ja::rig::Eased),
    aim: &Aim,
    nodes: &[Entity],
    transforms: &mut T,
) {
    if aim.support.is_none() || aim.stow.is_some_and(|stow| stow.share > 0.0) {
        return;
    }
    let rest = &rig.rest;
    let placed = |transforms: &T, node: usize| placed_in_model(transforms, (nodes, rest), node);
    let globals: Option<Vec<(Vec3, Quat)>> = (0..rest.len())
        .map(|node| placed(transforms, node).map(|t| (t.translation, t.rotation)))
        .collect();
    let Some(globals) = globals else {
        return;
    };
    for (node, global) in rig.retargeter.regrip(&globals, aim, eased) {
        let parent = (rest.get(node).and_then(|r| r.0))
            .and_then(|parent| placed(transforms, parent))
            .map_or(Quat::IDENTITY, |t| t.rotation);
        if let Some(&entity) = nodes.get(node) {
            edit(transforms, entity, |t| {
                t.rotation = (parent.inverse() * global).normalize();
            });
        }
    }
}

/// The hands that hold guns before the eyes (`aims`, `wield` the body's
/// KOTOR wield) on the body whose rig is `rig`, its nodes posed as they
/// stand. Each hand that holds a gun closes its fingers and its thumb round
/// it as KOTOR's ready stance for the wield closes them
/// (`BodyRig::stance_fingers`), as far as the gun is held up
/// (`Aim::weight`). A single pistol takes the right hand of `g5r1`, and a
/// pair takes both hands of `g6r1`. The fingers then wrap the front of the
/// grip, and the thumb crosses the back of the grip and lies along its far
/// side, pointing forward and a little down. A rifle takes the right hand
/// of `g7r1`, a heavy weapon that of `g9r1`, and a stun baton that of
/// `g1r1`. The other hand on a gun held in both hands is posed by the rig
/// instead (`asset_ja::rig::SupportWay`).
///
/// The body's standing pose (`play::HANDS`, `pause1`) keeps the hand open.
/// Drawn from KOTOR's own models, that open hand's fingers would stick
/// straight out past the front of the blaster pistol's grip, and its thumb
/// would point up beside the rear of the gun. K1's and TSL's hands, stances
/// and blaster pistol are the same.
fn hold_guns<T: Transforms>(
    (rig, nodes): (&BodyRig, &[Entity]),
    (aims, wield, hybrid): (&[Aim], u8, bool),
    transforms: &mut T,
) {
    for aim in aims {
        let share = aim.weight.clamp(0.0, 1.0);
        if share <= 1e-3 {
            continue;
        }
        // In hybrid saber+pistol mode, `wield` is the lightsaber's wield; use
        // dual-pistol stance (6) for the left-hand pistol fingers.
        let stance = if hybrid && aim.side == Side::Left {
            6
        } else {
            u16::from(wield)
        };
        for &(node, closed, _) in rig.stance_fingers(stance, aim.side) {
            if let Some(&entity) = nodes.get(node) {
                edit(transforms, entity, |t| {
                    t.rotation = t.rotation.slerp(closed, share).normalize();
                });
            }
        }
    }
}

/// How many times `reaim` finds its turn again from where the last one left
/// the muzzle. The muzzle stands under a metre from the wrist and a target
/// at least a metre out (`aim_pose::NEAREST_SIGHT`), so each time takes most
/// of what is left off.
const REAIM_STEPS: usize = 4;

/// Node `node`'s place in its model's space as `transforms` pose it now: its
/// own transform under each of its parents' (`rest`'s, `nodes` their
/// entities).
fn placed_in_model(
    transforms: &impl Transforms,
    (nodes, rest): (&[Entity], &Rest),
    node: usize,
) -> Option<Transform> {
    let mut chain = vec![node];
    while let Some(parent) = rest.get(*chain.last()?)?.0 {
        chain.push(parent);
    }
    (chain.iter().rev()).try_fold(Transform::IDENTITY, |above, &at| {
        Some(above.mul_transform(*transforms.read(*nodes.get(at)?)?))
    })
}

/// The share of the clips laid over a JA pose from which they cover it
/// whole.
const WHOLE: f32 = 0.999;

/// Where `node` (of `nodes`, parented as `rest` has them) is drawn (world,
/// metres): its transform under its ancestors' and the body's `root`'s, as
/// they stand now.
fn drawn_at(
    transforms: &Query<&mut Transform>,
    root: Entity,
    (nodes, rest): (&[Entity], &Rest),
    node: usize,
) -> Option<Vec3> {
    let mut chain = vec![node];
    let mut parent = rest.get(node).and_then(|r| r.0);
    while let Some(index) = parent {
        chain.push(index);
        parent = rest.get(index).and_then(|r| r.0);
    }
    let mut world = transforms.get(root).ok()?.to_matrix();
    for &index in chain.iter().rev() {
        world *= transforms.get(*nodes.get(index)?).ok()?.to_matrix();
    }
    Some(world.w_axis.truncate())
}

/// Turns `node` by `turn` in the model's space, its ancestors (`rest`'s
/// parents, `nodes` their entities) posed as they stand.
fn turn_in_model(
    transforms: &mut impl Transforms,
    (nodes, rest): (&[Entity], &Rest),
    node: usize,
    turn: Quat,
) {
    let mut above = Vec::new();
    let mut parent = rest.get(node).and_then(|r| r.0);
    while let Some(index) = parent {
        above.extend(nodes.get(index));
        parent = rest.get(index).and_then(|r| r.0);
    }
    above.reverse();
    if let Some(&entity) = nodes.get(node) {
        turn_under(transforms, &above, entity, turn);
    }
}

/// Whether a blade held by a body looked through stands in its stance, and
/// whether it is brought into view (`into_view`), by whether its holder
/// guards (`Figure::guarding`), whether it is in a saber lock
/// (`Figure::locked`), and its saber's move (`next`). A blade stands in its
/// stance while its move is the stance or a swing's return, and the holder
/// does not guard. It is brought into view while the holder guards, and
/// while its move is the stance, a return, a parry, a reflection, a
/// knockaway or a broken attack.
///
/// A blade in a saber lock is neither. Looked through, a body in a lock
/// keeps its blades where the sim's lock has them, as it is drawn from
/// outside, so they meet the other side's blades. The sim gives a lock no
/// move (`Move::NONE`), which counts as the stance.
fn blade_view(
    guarding: bool,
    locked: bool,
    next: Option<sim::combat::saber::Move>,
) -> (bool, bool) {
    if locked {
        return (false, false);
    }
    let stance = next.is_some_and(|next| next.idle() || next.ret());
    let kept = next.is_some_and(|next| {
        next.idle()
            || next.ret()
            || next.parry()
            || next.reflect()
            || next.knockaway()
            || next.broken()
    });
    (!guarding && stance, guarding || kept)
}

/// A saber lock keeps a blade looked through where the blades meet: it is
/// neither in its stance nor brought into view (`blade_view`), whatever its
/// holder does. Outside a lock, the stance and the lock's empty move are a
/// stance brought into view, a guard is brought into view but is no stance,
/// and a swing is neither.
#[cfg(feature = "probes")]
pub(crate) fn lock_keeps_blades() -> Result<String, String> {
    use sim::combat::saber::Move;
    let locked = [
        blade_view(false, true, Some(Move::NONE)),
        blade_view(true, true, Some(Move::NONE)),
        blade_view(false, true, Some(Move::READY)),
    ];
    let free = [
        blade_view(false, false, Some(Move::NONE)),
        blade_view(false, false, Some(Move::READY)),
        blade_view(true, false, Some(Move::READY)),
        blade_view(false, false, Some(Move::A_T2B)),
    ];
    sim::probe::check(
        locked == [(false, false); 3]
            && free == [(true, true), (true, true), (false, true), (false, false)],
        format!("in a lock {locked:?}; out of one {free:?} (stance, brought into view)"),
    )
}

/// The upper torso's node. A bolt that hits the trunk lower down turns it
/// too, by `bolt_hits::TRUNK_SHARE` of the flinch.
const UPPER_TORSO: &str = "torsoupr_g";

/// Turns the nodes the bolt hits and blows `flinches` (where each hit, its
/// way in game space, when, view ms, and its share of a bolt's flinch)
/// flinch at `ms`. Each hit turns its location's node (`spots`, from
/// `Body::flinch_nodes`) so that the node's top moves along the hit's way,
/// by its share of a bolt's turn. A hit on the trunk turns the upper torso
/// (`upper`) too, when that is another node. The turns of one node add up,
/// to at most `bolt_hits::FLINCH_MOST_DEG`, or more for a blow that turns
/// further than a bolt (`bolt_hits::most_deg`). `to_model` turns game space
/// into the model's.
fn bolt_flinch(
    (nodes, rest): (&[Entity], &Rest),
    (spots, upper): ([Option<usize>; LOCATIONS], Option<usize>),
    flinches: &[(Location, Vec3, f32)],
    (ms, to_model): (f32, Quat),
    transforms: &mut impl Transforms,
) {
    let mut axes: Vec<(usize, Vec3)> = Vec::new();
    let mut add = |node: usize, axis: Vec3| match axes.iter_mut().find(|(at, _)| *at == node) {
        Some((_, sum)) => *sum += axis,
        None => axes.push((node, axis)),
    };
    for &(location, way, hit_ms) in flinches {
        let Some(node) = spots[location as usize] else {
            continue;
        };
        let axis = crate::bolt_hits::flinch_axis(&[(to_model * way, hit_ms)], ms);
        add(node, axis);
        let trunk = matches!(
            location,
            Location::None
                | Location::Chest
                | Location::ChestLeft
                | Location::ChestRight
                | Location::Back
                | Location::BackLeft
                | Location::BackRight
                | Location::Waist
        );
        if let Some(upper) = upper.filter(|&upper| trunk && upper != node) {
            add(upper, axis * crate::bolt_hits::TRUNK_SHARE);
        }
    }
    for (node, axis) in axes {
        if axis != Vec3::ZERO {
            let turn = crate::bolt_hits::capped_turn(axis);
            turn_in_model(transforms, (nodes, rest), node, turn);
        }
    }
}

/// Puts each node a bolt's flinch may turn (`spots` and `upper`, from
/// `Body::flinch_nodes`) back to its turn at rest (`rest`), unless the pose
/// wrote it this frame (`posed`).
fn unflinch(
    (nodes, rest): (&[Entity], &Rest),
    (spots, upper): ([Option<usize>; LOCATIONS], Option<usize>),
    posed: &[(usize, Quat)],
    transforms: &mut impl Transforms,
) {
    for node in spots.into_iter().chain([upper]).flatten() {
        if posed.iter().any(|&(at, _)| at == node) {
            continue;
        }
        if let (Some(&entity), Some(&(_, _, rotation))) = (nodes.get(node), rest.get(node)) {
            edit(transforms, entity, |t| t.rotation = rotation);
        }
    }
}

/// Turns `entity` by `turn` in the space of the first of `above` (its
/// ancestors, from there down), those posed as they stand.
pub(crate) fn turn_under(
    transforms: &mut impl Transforms,
    above: &[Entity],
    entity: Entity,
    turn: Quat,
) {
    let above = (above.iter())
        .filter_map(|&e| transforms.read(e).map(|t| t.rotation))
        .fold(Quat::IDENTITY, |above, rotation| above * rotation);
    edit(transforms, entity, |t| {
        t.rotation = (above.inverse() * turn * above * t.rotation).normalize();
    });
}

/// The held blade's flick across the bolt `at`'s holder turned last (see
/// `FLICK_MS`): where (game space, metres) and how far, at `ms`; the
/// deflections seen kept in `figure`.
fn flick(figure: &mut Figure, at: &Blended, ms: f64) -> Option<(Vec3, f32)> {
    if let Some(fighter) = &at.fighter {
        let seen = *figure
            .deflected
            .get_or_insert(fighter.next_event.wrapping_sub(1));
        let newest = fighter
            .events
            .iter()
            .flatten()
            .filter(|event| event.result == sim::combat::Outcome::Deflected)
            .filter(|event| event.sequence.wrapping_sub(seen).cast_signed() > 0)
            .filter_map(|event| Some((event.sequence, event.at?)))
            .max_by_key(|(sequence, _)| sequence.wrapping_sub(seen));
        if let Some((sequence, point)) = newest {
            figure.deflected = Some(sequence);
            figure.flick = Some((ms, Vec3::from_array(point.map(|v| v as f32)) * UNIT));
        }
    }
    let (start, point) = figure.flick?;
    let weight = (-((ms - start) as f32).max(0.0) / FLICK_MS).exp();
    if weight < 0.01 {
        figure.flick = None;
        return None;
    }
    Some((point, weight))
}

/// Where the eyes looking through them are (game space, metres): `eye` from
/// the eye height over the origin (`Cast::eye`).
fn eyes(at: &Blended, eye: Vec3) -> Vec3 {
    (Vec3::from_array(at.origin) + Vec3::Z * at.state.eye_height) * UNIT + eye
}

/// A point held before the eyes `eyes` (game space, metres): `ahead` along
/// the view's `forward`, `aside` along its `right`, and `down` along `-up`
/// so steep pitch up or down keeps the held grenade in front of the eyes
/// rather than collapsing into the head or crosshair.
fn before_eyes(
    eyes: Vec3,
    [forward, right, up]: [Vec3; 3],
    [ahead, aside, down]: [f32; 3],
) -> Vec3 {
    eyes + forward * ahead + right * aside - up * down
}

/// Where a gun raised to aim before the eyes `eyes` (game space, metres)
/// holds its muzzle, and the point its barrel aims at, along the view's
/// `forward`, `right` and `up`.
///
/// - A gun held alone is held in the middle of the view. Its muzzle stands
///   under the line the eye looks along by as much as the gun's highest
///   point stands over its muzzle (`GunShape::top`), and by the first-person
///   tuning's clearance more (`fp_tune::Tune::sights`). The eye so looks
///   along the gun's sights, or just over its scope or body.
/// - Across, the middle of the barrel's tip stands in the middle of the
///   view, under the sight. A gun's muzzle hook is not always in the middle
///   of its barrel (`GunShape::tip_across`). K1's blaster rifle
///   (`w_blstrrfl_001`) has its hook 2 mm to the right of the barrel's
///   middle.
/// - The muzzle of a gun held in both hands (`stocked`) stands as far
///   ahead of the eye as it stands from the gun's seat in the shoulder. The
///   eye so stands over the seat. The muzzle comes no nearer than
///   `SIGHTS_NEAREST`. A gun held in one hand, or a pistol held in both,
///   stands with its rear end `PISTOL_SIGHTS_REAR` ahead of the eye, so a
///   longer pistol reaches further out and none comes nearer the eye.
/// - Each gun of a pair stands at `PAIR_SIGHTS`, to its own hand's side,
///   its rear end as far ahead of the eye as the table says.
///
/// Every barrel aims at the point `fight_effects::CONVERGE` out along the view,
/// so a pair's two guns point in together at what the crosshair is on.
/// Through the own eyes the sim fires a raised gun's bolt from the crosshair
/// line (`sim::shot_muzzle`), which runs through the eye. The bolt drawn
/// from the muzzle meets that line at the same point
/// (`fight_effects::drawn_line`), so it flies along the barrel.
fn sights_held(
    eyes: Vec3,
    [forward, right, up]: [Vec3; 3],
    (side, pair, stocked): (Side, bool, bool),
    shape: &crate::weapons::GunShape,
) -> (Vec3, Vec3) {
    let looked_at = eyes + forward * (crate::fight_effects::CONVERGE * UNIT);
    // How far the muzzle stands ahead of the gun's rear end.
    let rear = (shape.muzzle - shape.butt).dot(shape.barrel).max(0.0);
    if pair {
        let [ahead, aside, down] = PAIR_SIGHTS;
        let aside = if side == Side::Left { -aside } else { aside };
        return (
            eyes + forward * (ahead + rear) + right * aside - up * down,
            looked_at,
        );
    }
    let under = (shape.top - shape.muzzle.dot(shape.up)).max(0.0) + crate::fp_tune::get().sights;
    let ahead = if stocked {
        (shape.muzzle - shape.seat)
            .dot(shape.barrel)
            .max(SIGHTS_NEAREST)
    } else {
        PISTOL_SIGHTS_REAR + rear
    };
    // The middle of the barrel's tip stands in the middle of the view,
    // under the sight, not the muzzle's hook (`GunShape::tip_across`).
    let aside = -shape.tip_across;
    (
        eyes + forward * ahead + right * aside - up * under,
        looked_at,
    )
}

/// The probe of a pistol at the sights (`kjk sim probes --only "first
/// person"`): a single pistol stands with its rear end `PISTOL_SIGHTS_REAR`
/// ahead of the eye, each pistol of a pair with its rear end
/// `PAIR_SIGHTS[0]` ahead, and neither nearer than 0.3 m. The muzzle of a
/// longer pistol stands further out. The left hand of a pistol held in both
/// hands lies left of the grip, a little behind its origin, and at its
/// height, where the right hand's fingers and thumb are.
#[cfg(feature = "probes")]
pub(crate) fn pistol_sights_out() -> Result<String, String> {
    let shape = crate::weapons::GunShape::probe_pistol(0.25);
    let longer = crate::weapons::GunShape::probe_pistol(0.35);
    let eyes = Vec3::new(0.0, 0.0, 1.6);
    let axes = [Vec3::X, -Vec3::Y, Vec3::Z];
    let rear = |shape: &crate::weapons::GunShape, pair: bool| {
        let (muzzle, _) = sights_held(eyes, axes, (Side::Right, pair, false), shape);
        (muzzle - eyes).dot(axes[0]) - (shape.muzzle - shape.butt).dot(shape.barrel)
    };
    let (one, pair, long) = (
        rear(&shape, false),
        rear(&shape, true),
        rear(&longer, false),
    );
    let palm = shape.beside_grip();
    let beside = palm.x < -0.03 && (-0.04..0.0).contains(&palm.y) && palm.z.abs() < 0.01;
    let near = |a: f32, b: f32| (a - b).abs() < 1e-4;
    sim::probe::check(
        near(one, PISTOL_SIGHTS_REAR)
            && near(pair, PAIR_SIGHTS[0])
            && near(long, PISTOL_SIGHTS_REAR)
            && one.min(pair) >= 0.3
            && beside,
        format!(
            "the rear end {one:.3} m ahead alone, {pair:.3} m in a pair, {long:.3} m for a longer \
             pistol; the left palm at {palm:?}"
        ),
    )
}

/// The probe of a bolt fired at the sights (`kjk sim probes --only "first
/// person guns"`).
///
/// - A single pistol is raised to the sights before an eye that stands 2
///   units right of the sim's eye height and 7 units over it, where a
///   first-person camera can stand. The player's commands carry
///   that eye's crosshair line (`mind::aim_for`).
/// - Its bolt leaves from where the sim fires a raised gun's shot through
///   the own eyes (`sim::shot_muzzle`), toward a point 30 m out on the
///   crosshair line. It is drawn leaving the gun's muzzle
///   (`fight_effects::drawn_line`).
/// - As drawn, the bolt strays no more than 1 unit (2.5 cm) to either side
///   of the line the eye looks along. It never drops further below that
///   line than the muzzle stands, plus 1 unit. Out at twice
///   `fight_effects::CONVERGE` it flies within 1 unit of the line.
/// - The same bolt fired from the hip's muzzle strays more than 2 units to
///   the right and drops 2 units further than the muzzle. So the probe can
///   tell the two apart.
#[cfg(feature = "probes")]
pub(crate) fn bolt_along_sights() -> Result<String, String> {
    use sim::combat::{mind, weapons};
    let mut ps = MotionState::standing([0.0; 3], 0.0);
    let (forward, right, up) = sim::math::angle_vectors(ps.view);
    let eye = mind::eye(&ps);
    let camera = sim::math::mad(sim::math::mad(eye, 2.0, right), 7.0, up);
    ps.command_aim = mind::aim_for(&ps, camera);
    let [forward, right, up, camera] = [forward, right, up, camera].map(Vec3::from_array);
    let shape = crate::weapons::GunShape::probe_pistol(0.25);
    let (muzzle, _) = sights_held(
        camera * UNIT,
        [forward, right, up],
        (Side::Right, false, false),
        &shape,
    );
    let muzzle = muzzle / UNIT;
    let spec = weapons::primary(sim::combat::sheet::Blaster::Pistol);
    let speed = spec.speed.ok_or("the pistol fires no bolt")?;
    let far = Vec3::from_array(mind::crosshair(&ps)) + forward * (30.0 / UNIT);
    // How far a bolt fired from `base` is drawn off the eye's line: the
    // most to either side and the most below it, then how far off it is
    // at twice `CONVERGE` out (units).
    let strays = |base: [f32; 3]| {
        let base = Vec3::from_array(base);
        let velocity = (far - base).normalize_or(forward) * speed;
        let launch = muzzle - base;
        let end_ms = 2.0 * crate::fight_effects::CONVERGE / speed * 1000.0;
        let (mut side, mut below, mut last) = (0.0f32, 0.0f32, 0.0f32);
        for step in 0..=400 {
            let t = end_ms * step as f32 / 400.0;
            let (at, _) = crate::fight_effects::drawn_line((base, velocity, launch), t);
            let off = at - camera;
            let across = off - forward * off.dot(forward);
            side = side.max(across.dot(right).abs());
            below = below.max(-across.dot(up));
            last = across.length();
        }
        (side, below, last)
    };
    let drop = -(muzzle - camera).dot(up);
    let sights = strays(sim::shot_muzzle(&ps, spec.muzzle, 0, 1.0));
    let hip = strays(sim::hand_muzzle(&ps, spec.muzzle, 0));
    sim::probe::check(
        sights.0 <= 1.0
            && sights.1 <= drop + 1.0
            && sights.2 <= 1.0
            && hip.0 > 2.0
            && hip.1 > drop + 2.0,
        format!(
            "the muzzle {drop:.2} units under the eye's line; from the sights {:.2} units to the \
             side at most, {:.2} below, {:.2} off at the end; from the hip {:.2} to the side, \
             {:.2} below",
            sights.0, sights.1, sights.2, hip.0, hip.1
        ),
    )
}

/// A readied grenade as the first-person view shows it this frame
/// (`grenade_path`).
#[derive(Debug, Clone, Copy, PartialEq)]
struct GrenadeHeld {
    /// Where the hand's grip is: metres ahead of the eye along the view,
    /// to its right, and down (`before_eyes`).
    place: [f32; 3],
    /// How far up the hand is tilted, and how far it is rolled about the
    /// view, palm up (degrees).
    tilt: f32,
    roll: f32,
    /// Whether a grenade is in the hand. The hand is empty from a throw
    /// until it has come back up with the next grenade.
    in_hand: bool,
    /// How far the fingers are closed (0 for an open hand, 1 for a fist).
    grip: f32,
    /// How far the thumb is closed (1 for a thumb pressed down on the
    /// grenade, 0 for an open thumb, and less than 0 for a thumb lifted
    /// off it). The thumb works the grenade's switch (`thumb_at`).
    thumb: f32,
}

/// What the grenade's model is drawn from while the body looked through
/// holds a readied grenade before its eyes (`grenade_view`).
#[derive(Debug, Clone, Copy)]
pub(crate) struct GrenadeSeen {
    /// The node of the right hand that holds a weapon's grip. The grenade
    /// is drawn on it, so it cannot leave the hand.
    pub hook: Option<Entity>,
    /// Whether a grenade is in the hand. No grenade is drawn while the
    /// hand is empty after a throw.
    pub in_hand: bool,
    /// How far the grenade's middle lies out of the palm from that node,
    /// how far along the hand toward the fingertips, and how far across
    /// the hand toward the thumb (metres, `fp_tune::Tune::palm`).
    pub off_palm: f32,
    pub along: f32,
    pub across: f32,
    held: GrenadeHeld,
}

impl GrenadeSeen {
    fn of(held: GrenadeHeld, hook: Option<Entity>) -> GrenadeSeen {
        let [off_palm, along, across, _] = crate::fp_tune::get().palm;
        GrenadeSeen {
            hook,
            in_hand: held.in_hand,
            off_palm,
            along,
            across,
            held,
        }
    }

    /// Where the grenade is drawn and how it is turned (game space), given
    /// where the hand's grip node is drawn and how it is turned. The
    /// grenade's middle lies `off_palm` from the node along the node's −X,
    /// which is the way out of the right hand's palm: a pistol's grip lies
    /// in the palm with the fingers round its left side. It lies `along`
    /// from the node along the node's +Y, which is the way the fingers
    /// point, and `across` from it along the node's +Z, which is a gun's up:
    /// the side of the hand the thumb is on.
    pub(crate) fn on_hand(&self, (at, turn): (Vec3, Quat)) -> (Vec3, Quat) {
        let off = Vec3::NEG_X * self.off_palm + Vec3::Y * self.along + Vec3::Z * self.across;
        (at + turn * off, turn)
    }

    /// The same without the node, worked out from where the hand was
    /// asked to hold: for the eyes `eyes` looking along `[forward, right, up]`
    /// and the view's angles `view` (degrees).
    pub(crate) fn before_eyes(&self, eyes: Vec3, axes: [Vec3; 3], view: [f32; 3]) -> (Vec3, Quat) {
        let turn = Quat::from_rotation_z(view[1].to_radians())
            * Quat::from_rotation_y((view[0] - self.held.tilt).to_radians())
            * Quat::from_rotation_x(self.held.roll.to_radians());
        self.on_hand((before_eyes(eyes, axes, self.held.place), turn))
    }
}

/// How long the hand carries a thrown grenade before it lets go (ms): the
/// last of its way back, then the whip forward. The grenade's model stays
/// in the hand for as long (`grenade_view`).
pub(crate) const GRENADE_WHIP_MS: f64 = THROW_MS[0] + THROW_MS[1];

/// The right hand holding a readied grenade up before the eyes looking
/// through them (`eye`). The hand cups the grenade from under its right
/// side: it is rolled `GRENADE_CUP` about the view, palm up. Its fingers
/// curl round the grenade (`BodyRig::fist`, `place`), and its thumb works
/// the grenade's switch as the grenade is primed (`thumb_at`). The hand
/// comes up over `GRENADE_EASE_MS` as the grenade is readied. Where it
/// holds the grenade, and how it throws, is `grenade_path`'s. The
/// grenade's model is drawn on `hook`, the node of the hand that holds a
/// weapon's grip (`grenade_seen`).
///
/// KOTOR's throw clip is not played on a body looked through (`place`).
/// That clip was made to be watched from outside. Laid over the arms after
/// they were posed, it took the hand off the grenade.
///
/// None for a body seen from outside, or with no grenade readied or just
/// thrown.
fn grenade_aim(
    figure: &mut Figure,
    at: &Blended,
    ms: f64,
    under: f32,
    (to_model, soles, eye, hook): (Quat, Vec3, Option<Vec3>, Option<Entity>),
) -> Option<Aim> {
    let pack = at.fighter.as_ref().map(|fighter| &fighter.pack);
    let unable = incapacitated(at, ms, under);
    let readied = !unable && grenade_readied(at, eye);
    // How long ago (ms) the body looked through threw a grenade, while its
    // hand still follows the throw through.
    let thrown = pack
        .map(|pack| pack.last)
        .filter(|&(row, at_ms)| at_ms > 0 && sim::combat::grenades::is_grenade(row))
        .map(|(_, at_ms)| ms - at_ms as f64)
        .filter(|since| (0.0..THROW_MS.iter().sum::<f64>()).contains(since))
        .filter(|_| !unable && eye.is_some() && at.alive);
    let frame_ms = figure.grenade_ms.map_or(0.0, |was| (ms - was).max(0.0)) as f32;
    figure.grenade_ms = Some(ms);
    figure.grenade = if readied || thrown.is_some() {
        figure.grenade + (1.0 - figure.grenade) * (1.0 - (-frame_ms / GRENADE_EASE_MS).exp())
    } else {
        0.0
    };
    let [x, y, _] = at.state.velocity;
    figure
        .grenade_stride
        .step(x.hypot(y) * UNIT, at.state.ground.is_some(), ms);
    let charging = pack.and_then(|pack| pack.charging_from);
    figure.grenade_prime = prime_share(
        figure.grenade_prime,
        (charging, thrown.is_some()),
        (frame_ms, ms),
    );
    let path = eye.filter(|_| figure.grenade > 1e-3).map(|_| {
        grenade_path(
            (charging, thrown, readied),
            (figure.grenade_stride.bob(), figure.grenade_from),
            (figure.grenade_prime, ms),
        )
    });
    // The pose a throw starts from is the last one held before it.
    if thrown.is_none() {
        figure.grenade_from = path.map(|(held, _)| held);
    }
    // Store per-figure so `Cast::draw` publishes it keyed by owner `SimId`.
    figure.grenade_shown = eye.and_then(|_| path.map(|(held, _)| GrenadeSeen::of(held, hook)));
    let (eye, (held, shown)) = (eye?, path?);
    figure.grenade_grip = [held.grip, held.thumb];
    let axes @ [forward, _, up] = view_axes(at);
    let eyes = eyes(at, eye);
    let hold = before_eyes(eyes, axes, held.place);
    // The hand points along the view, tilted up as the grenade is.
    let (tilt, roll) = (held.tilt.to_radians(), held.roll.to_radians());
    let (way, upright) = grenade_ways((forward, up), tilt);
    let target = hold + way * (crate::fight_effects::CONVERGE * UNIT);
    Some(Aim {
        side: Side::Right,
        target: to_model * (target - soles),
        muzzle: Vec3::ZERO,
        barrel: Vec3::Y,
        // The hand's own up, turned back by the roll: stood upright by the
        // aim, the hand is then rolled by it. The palm faces left with no
        // roll, and up and to the left rolled.
        up: Vec3::new(-roll.sin(), 0.0, roll.cos()),
        upright: to_model * upright,
        support: None,
        support_way: asset_ja::rig::SupportWay::Under,
        support_free: 0.0,
        butt: None,
        elbow: None,
        elbow_back: 0.0,
        view: None,
        forward: 0.0,
        kick: (0.0, 0.0),
        kick_pivot: 0.0,
        shoulder: 0.0,
        chest: 0.0,
        weight: figure.grenade * shown,
        hold: Some(to_model * (hold - soles)),
        stow: None,
        ease: None,
    })
}

/// The way the hand that holds a grenade points, and the way that counts as
/// up for that hand (game space, unit). The view looks along `forward` with
/// `up` over it. The hand is tilted `tilt` (radians) up from the view.
///
/// Both ways are the view's own, turned by the tilt. They are square to
/// each other at every tilt and wherever the view looks. The hand so keeps
/// one turn against the view: it looks the same on the screen whether its
/// holder looks at the floor, ahead or at the ceiling.
///
/// The world's up would not serve. A hand can be turned upright against the
/// world's up only while it points less than 90° above level, and it turns
/// over once it points past that. A hand drawn back to throw points 50°
/// above the view, and 58° above it with the throw at full strength. It
/// would so point past straight up once its holder looked 32° to 40° up.
fn grenade_ways((forward, up): (Vec3, Vec3), tilt: f32) -> (Vec3, Vec3) {
    let (sin, cos) = tilt.sin_cos();
    (forward * cos + up * sin, up * cos - forward * sin)
}

/// How far the hand that holds a readied grenade is rolled about the view,
/// palm up (degrees). At 0 the palm faces left and the hand stands to the
/// grenade's right, as a hand holds a pistol. At 55 the hand cups the
/// grenade from under its right side.
const GRENADE_CUP: f32 = 55.0;
/// How long the thumb takes to flick the grenade's switch back when the
/// button is let go before the grenade is primed (ms, for a whole flick).
const PRIME_BACK_MS: f32 = 160.0;
/// The share of the priming at which the thumb has pressed down on the
/// switch, and the share until which it holds the switch down before it
/// flicks it up (`thumb_at`). The flick ends as the grenade is primed.
const THUMB_PRESSED: f32 = 0.4;
const THUMB_HELD: f32 = 0.65;
/// How far the thumb is closed at the top of its flick
/// (`GrenadeHeld::thumb`). Below 0 the thumb stands off the grenade.
const THUMB_UP: f32 = -0.5;
/// How far the grenade is brought toward the middle of the view and up
/// while its switch is flicked (metres), and how far the hand is turned
/// palm up and tilted up for it (degrees), so that the grenade lies on
/// the open hand before the eyes and the thumb shows at its right.
const PRIME_SHOWN: [f32; 2] = [0.07, 0.05];
const PRIME_TURNED: [f32; 2] = [22.0, 8.0];
/// How long the hand takes to draw back once the grenade is primed (ms).
pub(crate) const GRENADE_DRAW_MS: f32 = 140.0;
/// How far the hand is tilted up and rolled about the view when it is
/// drawn back (degrees): the wrist cocked back beside the head.
const GRENADE_DRAWN_TILT: f32 = 50.0;
const GRENADE_DRAWN_ROLL: f32 = 45.0;
/// How much further the hand goes as the throw is charged in full, on top
/// of `GRENADE_WIND_UP`: metres ahead, to the right and down, and degrees
/// of tilt.
const GRENADE_CHARGED: ([f32; 3], f32) = ([-0.02, 0.01, -0.01], 8.0);
/// How long each part of a first-person grenade throw lasts (ms): the last
/// of the way back, the whip forward, the follow-through, the hand's way
/// down out of view, and its way back up with the next grenade.
const THROW_MS: [f64; 5] = [70.0, 110.0, 230.0, 190.0, 280.0];
/// How far past the drawn-back pose the hand goes before it whips forward
/// (metres ahead, to the right and down), and its tilt, roll and grip
/// there.
const THROWN_BACK: ([f32; 3], [f32; 3]) = ([-0.05, 0.03, -0.03], [65.0, 40.0, 0.9]);
/// Where the hand lets the grenade go, where its follow-through ends, and
/// where it is out of view under the screen (metres ahead of the eye along
/// the view, to its right, and down, as `fp_tune::Tune::grenade`), each
/// with its tilt, roll (degrees) and grip. The hand comes over from the
/// upper right, lets go ahead of the face and above the eye line, and
/// follows through down across the body to the lower left. The wrist snaps
/// down through the throw and the hand turns over, palm down.
const THROWN_AT: ([f32; 3], [f32; 3]) = ([0.54, 0.12, -0.10], [5.0, 10.0, 0.15]);
const THROWN_THROUGH: ([f32; 3], [f32; 3]) = ([0.50, -0.04, 0.20], [-60.0, -50.0, 0.05]);
const THROWN_DOWN: [f32; 3] = [0.36, 0.08, 0.56];

/// How far the thumb has flicked a readied grenade's switch at `ms` (sim
/// ms), given how far it had `frame_ms` earlier (`was`). While the button
/// is held (since `charging`), it follows the sim's priming time
/// (`sim::combat::grenades::PRIME_MS`). Let go before the grenade is
/// primed (`sim::combat::grenades::primed`), the sim throws nothing, and
/// the thumb flicks the switch back, a whole flick in `PRIME_BACK_MS`. A
/// grenade just `thrown` has no switch to flick.
fn prime_share(
    was: f32,
    (charging, thrown): (Option<u64>, bool),
    (frame_ms, ms): (f32, f64),
) -> f32 {
    let prime_ms = sim::combat::grenades::PRIME_MS.max(1) as f64;
    let back = (was - frame_ms / PRIME_BACK_MS).max(0.0);
    match charging {
        Some(from) => (((ms - from as f64) / prime_ms).clamp(0.0, 1.0) as f32).max(back),
        None if thrown => 0.0,
        None => back,
    }
}

/// How far the thumb is closed `prime` of the way through the priming of a
/// grenade (0 to 1), from `rest`, where it lies while the hand waits. The
/// thumb first presses down on the switch (until `THUMB_PRESSED`) and
/// holds it down (until `THUMB_HELD`). It then flicks the switch up,
/// gathering speed, and comes off the grenade (`THUMB_UP`). The flick
/// ends as the grenade is primed, which is when the grenade lights up and
/// its arming click sounds (`grenade_view`, `power_fx`). When the priming
/// runs back, the thumb makes the same way back: it flicks the switch off
/// again.
fn thumb_at(prime: f32, rest: f32) -> f32 {
    let ease = crate::fp_hands::smoothstep;
    if prime <= THUMB_PRESSED {
        rest + (1.0 - rest) * ease(0.0, THUMB_PRESSED, prime)
    } else if prime <= THUMB_HELD {
        1.0
    } else {
        let flick = ((prime - THUMB_HELD) / (1.0 - THUMB_HELD)).min(1.0);
        1.0 + (THUMB_UP - 1.0) * flick * flick
    }
}

/// The point `share` of the way from `keys[at]` to `keys[at + 1]` on the
/// smooth curve through all of `keys` (a Catmull-Rom spline). The curve
/// passes through every key without a corner, so a hand moved along it
/// never turns sharply at a key.
fn through<const N: usize>(keys: &[[f32; N]], at: usize, share: f32) -> [f32; N] {
    let key = |i: usize| keys[i.min(keys.len() - 1)];
    let (before, from, to, after) = (key(at.saturating_sub(1)), key(at), key(at + 1), key(at + 2));
    let (t, t2, t3) = (share, share * share, share * share * share);
    std::array::from_fn(|i| {
        let (leaves, arrives) = ((to[i] - before[i]) / 2.0, (after[i] - from[i]) / 2.0);
        (2.0 * t3 - 3.0 * t2 + 1.0) * from[i]
            + (t3 - 2.0 * t2 + t) * leaves
            + (-2.0 * t3 + 3.0 * t2) * to[i]
            + (t3 - t2) * arrives
    })
}

/// Where a readied grenade and its hand are at `ms` (sim ms), and how much
/// of the hand's hold shows (0 to 1). The button is held since `charging`,
/// the grenade was thrown `thrown` ms ago, and another grenade is `readied`
/// or not. `bob` is how far the steps move the hand
/// (`fp_hands::Stride::bob`), `from` is the pose held just before the
/// throw, and `prime` is how far the thumb has flicked the grenade's
/// switch (0 to 1).
///
/// - **Waiting.** The grenade is held at the first-person tuning's place
///   (`fp_tune::Tune::grenade`), and the hand is never still. It rises and
///   sinks 14 mm about once every 1.7 s, with a quicker 5 mm wobble on top.
///   It drifts 9 mm from side to side and 6 mm forward and back. It rocks 7°
///   either way about a tilt of 10° up, and rolls 8° either way at the
///   wrist. Its fingers curl and open a little about once every 2.4 s. It
///   also moves with the steps.
/// - **Priming.** While the button is held, the thumb flicks the grenade's
///   switch from off to on (`thumb_at`), over the sim's priming time
///   (`sim::combat::grenades::PRIME_MS`). The hand grows still, brings the
///   grenade `PRIME_SHOWN` toward the middle of the view, turns palm up
///   and tilts up (`PRIME_TURNED`), and jolts 6 mm and 6° with the flick.
///   Let go before the grenade is primed, the thumb flicks the switch
///   back and the hand waits again.
/// - **Drawn back.** Once the grenade is primed, the hand draws back to
///   the upper right of the view over `GRENADE_DRAW_MS`
///   (`GRENADE_WIND_UP`), cocks the wrist back (`GRENADE_DRAWN_TILT`) and
///   grips tight, thumb and all. As the throw is charged it goes a little
///   further (`GRENADE_CHARGED`), and it trembles 1.5 mm at full charge.
/// - **Thrown.** The hand goes a little further back still
///   (`THROWN_BACK`), and stops there. It then whips forward along a
///   curve, gathering speed, and lets go at `THROWN_AT`. The grenade's
///   model stays in the hand until then (`GRENADE_WHIP_MS`). The hand
///   follows through to `THROWN_THROUGH` on the same curve, slowing from
///   the speed it let go at, and turns over. It then goes down out of
///   view. With another grenade readied it comes back up from under the
///   screen with that grenade in it. With none it lets go of the hold.
///   The hand's speed never jumps from one part to the next.
fn grenade_path(
    (charging, thrown, readied): (Option<u64>, Option<f64>, bool),
    (bob, from): ([f32; 2], Option<GrenadeHeld>),
    (prime, ms): (f32, f64),
) -> (GrenadeHeld, f32) {
    use sim::combat::grenades::PRIME_MS;
    let ease = crate::fp_hands::smoothstep;
    let seconds = (ms / 1000.0) as f32;
    let tune = crate::fp_tune::get();
    let [ahead, aside, down] = tune.grenade;
    let curl = tune.palm[3];
    let [back, out, rise] = GRENADE_WIND_UP;
    // How far the hand is drawn back, and how far the throw is charged.
    let primed_for = charging.map(|from| (ms.max(0.0) as u64).saturating_sub(from + PRIME_MS));
    let primed = charging.is_some_and(|from| ms.max(0.0) as u64 >= from + PRIME_MS);
    let drawn = primed_for
        .filter(|_| primed)
        .map_or(0.0, |since| ease(0.0, GRENADE_DRAW_MS, since as f32));
    let wound = grenade_wound(charging, ms);
    let calm = 1.0 - prime.max(drawn);
    // The hand is never still while it waits.
    let weigh = ((seconds * 3.7).sin() * 0.014 + (seconds * 9.1 + 0.6).sin() * 0.005) * calm;
    let drift = (seconds * 2.3 + 1.0).sin() * 0.009 * calm;
    let reach = (seconds * 1.6 + 2.2).sin() * 0.006 * calm;
    let rock = ((seconds * 3.1).sin() * 7.0) * calm;
    let sway = ((seconds * 1.9 + 0.4).sin() * 8.0) * calm;
    let flex = (seconds * 2.6 + 1.3).sin() * 0.10 * calm;
    // The grenade is shown to the eye while its switch is flicked, and the
    // hand jolts with the flick.
    let shown = ease(0.0, THUMB_PRESSED, prime) * (1.0 - drawn);
    let flick = ((prime - THUMB_HELD) / (1.0 - THUMB_HELD)).clamp(0.0, 1.0);
    let jolt = (flick * std::f32::consts::PI).sin() * (1.0 - drawn);
    let [turned, tilted] = PRIME_TURNED;
    let ([more_back, more_out, more_up], more_tilt) = GRENADE_CHARGED;
    let tremble = wound.powi(4) * 0.0015 * (seconds * 80.0).sin();
    let ready = GrenadeHeld {
        place: [
            ahead + reach + back * drawn + more_back * wound,
            aside + drift + bob[0] * calm - PRIME_SHOWN[0] * shown + out * drawn + more_out * wound,
            down + weigh + bob[1] * calm - PRIME_SHOWN[1] * shown - 0.006 * jolt
                + rise * drawn
                + more_up * wound
                + tremble,
        ],
        tilt: 10.0
            + rock
            + tilted * shown
            + 6.0 * jolt
            + (GRENADE_DRAWN_TILT - 10.0) * drawn
            + more_tilt * wound,
        roll: GRENADE_CUP + sway + turned * shown + (GRENADE_DRAWN_ROLL - GRENADE_CUP) * drawn,
        in_hand: true,
        grip: ((curl + flex) * (1.0 - drawn) + 0.9 * drawn).clamp(0.0, 1.0),
        thumb: thumb_at(prime, curl) * (1.0 - drawn) + 0.9 * drawn,
    };
    let Some(since) = thrown else {
        return (ready, 1.0);
    };
    // The throw's keys: the pose held before it, the hand drawn all the
    // way back, where it lets go, where it follows through to, where it is
    // out of view, and the next grenade's place. Each is the place, then
    // the tilt and the roll.
    let key = |place: [f32; 3], [tilt, roll, _]: [f32; 3]| {
        let [x, y, z] = place;
        [x, y, z, tilt, roll]
    };
    let drawn_back = GrenadeHeld {
        place: [ahead + back, aside + out, down + rise],
        tilt: GRENADE_DRAWN_TILT,
        roll: GRENADE_DRAWN_ROLL,
        in_hand: false,
        grip: 0.9,
        thumb: 0.9,
    };
    let start = from.unwrap_or(drawn_back);
    let (further, back_turn) = THROWN_BACK;
    let back_at: [f32; 3] = std::array::from_fn(|i| drawn_back.place[i] + further[i]);
    let keys = [
        key(start.place, [start.tilt, start.roll, 0.0]),
        key(back_at, back_turn),
        key(THROWN_AT.0, THROWN_AT.1),
        key(THROWN_THROUGH.0, THROWN_THROUGH.1),
        key(THROWN_DOWN, [-20.0, GRENADE_CUP, 0.0]),
        key(ready.place, [ready.tilt, ready.roll, 0.0]),
    ];
    // How far the fingers and the thumb are closed at each key.
    let grips = [
        [start.grip, start.thumb],
        [back_turn[2], 0.9],
        [THROWN_AT.1[2], 0.0],
        [THROWN_THROUGH.1[2], 0.0],
        [curl, curl],
        [ready.grip, ready.thumb],
    ];
    // Which part of the throw the hand is in, and how far through it.
    let mut part = THROW_MS.len() - 1;
    let mut into = since;
    for (index, length) in THROW_MS.iter().enumerate() {
        if into < *length || index == THROW_MS.len() - 1 {
            part = index;
            break;
        }
        into -= length;
    }
    let time = (into / THROW_MS[part]).clamp(0.0, 1.0) as f32;
    // How far along its part of the curve the hand is at that time. It
    // starts back gently and slows to a stop at the back. It gathers speed
    // to where it lets go, and slows from that same speed through the
    // follow-through. The power of the follow-through is what makes the
    // two speeds equal.
    let slows = (2.0 * THROW_MS[2] / THROW_MS[1]) as f32;
    let share = match part {
        1 => time * time,
        2 => 1.0 - (1.0 - time).powf(slows),
        _ => ease(0.0, 1.0, time),
    };
    if part == 4 && !readied {
        return (
            GrenadeHeld {
                in_hand: false,
                ..ready
            },
            0.0,
        );
    }
    // The way back is a straight line to a stop. The rest is one curve.
    let [x, y, z, tilt, roll] = if part == 0 {
        std::array::from_fn(|i| keys[0][i] + (keys[1][i] - keys[0][i]) * share)
    } else {
        through(&keys[1..], part - 1, share)
    };
    let closed = |i: usize| grips[part][i] + (grips[part + 1][i] - grips[part][i]) * share;
    let held = GrenadeHeld {
        place: [x, y, z],
        tilt,
        roll,
        // The next grenade is in the hand as it comes back up.
        in_hand: part == 4,
        grip: closed(0).clamp(0.0, 1.0),
        thumb: closed(1),
    };
    // With no other grenade readied the hold is let go as the hand goes
    // down.
    let hold = if part == 3 && !readied {
        1.0 - ease(0.5, 1.0, share)
    } else {
        1.0
    };
    (held, hold)
}

/// How far the throw of a readied grenade is charged at `ms` (0 to 1),
/// from the least strength a throw has to the most. The charge is counted
/// from when the grenade was primed (`sim::combat::grenades::strength`).
fn grenade_wound(charging_from: Option<u64>, ms: f64) -> f32 {
    let strength = sim::combat::grenades::strength;
    charging_from.map_or(0.0, |from| {
        let held = strength((ms.max(0.0) as u64).saturating_sub(from));
        ((held - strength(0)) / (1.0 - strength(0)).max(f32::EPSILON)).clamp(0.0, 1.0)
    })
}

/// Whether the body is knocked down, stunned/horrified/choked under a clip,
/// thrown by a blast, or in a grapple finisher, so first-person hand IK
/// (grenades and steady blade framing) should not pin arms in front of the eyes.
fn incapacitated(at: &Blended, ms: f64, under: f32) -> bool {
    if under <= 1.0 - WHOLE || blasted(at, ms).is_some() {
        return true;
    }
    if at.fighter.as_ref().is_some_and(|f| {
        f.grapple.is_some()
            || f.force
                .hand
                .is_some_and(|(gesture, _)| gesture == sim::combat::force::Gesture::Choke)
    }) {
        return true;
    }
    let legs = at.state.legs.anim.name();
    legs.contains("KNOCKDOWN") || legs.contains("GETUP") || legs.contains("SWIM")
}

/// Whether a body holds its lightsaber hilt unlit (`weapons::unlit_hilt`)
/// and is drawn from outside. Such a body stands, walks and runs on its own
/// clips, as a body with its weapons put away does (`gait::of_body`). A body
/// seen through its own eyes (`eye`) keeps JA's pose, which holds the hilt up
/// before the eyes.
fn unlit_hilt_held(at: &Blended, wielded: Option<&Wielded>, eye: Option<Vec3>) -> bool {
    eye.is_none()
        && at.fighter.as_ref().is_some_and(|fighter| {
            let blade = wielded.and_then(|wielded| wielded.blade(fighter.hand));
            weapons::unlit_hilt(fighter, blade, wielded.is_some_and(Wielded::hybrid))
        })
}

/// Whether the body is down. A body is down while a blast has it falling
/// as a ragdoll (`blasted`), while it lies knocked down, and while it gets
/// up. Its head then goes with its chest
/// (`head_look::Hold::down`).
fn knocked_down(at: &Blended, ms: f64) -> bool {
    let legs = at.state.legs.anim.name();
    blasted(at, ms).is_some() || legs.contains("KNOCKDOWN") || legs.contains("GETUP")
}

/// Whether `at` has a grenade readied and is looked through (`eye`): the
/// condition for `grenade_aim` to hold it up.
fn grenade_readied(at: &Blended, eye: Option<Vec3>) -> bool {
    eye.is_some()
        && at.alive
        && at
            .fighter
            .as_ref()
            .is_some_and(|fighter| fighter.pack.readied == sim::combat::items::Readied::On)
}

/// How long the hand held out for a Force power takes to come into the
/// view of the body's own eyes and to leave it (ms, the time constant), and
/// the least distance ahead of the eyes its wrist stands at (metres).
const CAST_EASE_MS: f32 = 70.0;
const CAST_NEAR_M: f32 = 0.34;
/// The part of the view that hand's wrist is kept in: no further below the
/// middle of the view, above it, or to either side of it than these shares
/// of the way to the view's edge (`asset_ja::rig::Window::bounds`). In
/// Jedi Outcast's first person the hand stands a little under the
/// crosshair and to its left. A wrist that JA's pose already holds in this
/// part of the view is not moved.
const CAST_WINDOW: [f32; 3] = [0.6, 0.2, 0.5];

/// Whether `fighter` holds a hand out for a Force power: a timed push,
/// pull or scripted cast (`Gesture`), or a grip, lightning or drain held
/// (`ForceState::channel`). The sim plays JA's `BOTH_FORCEPUSH`,
/// `BOTH_FORCEPULL`, `BOTH_FORCEGRIP_HOLD` or `BOTH_FORCELIGHTNING_HOLD` on
/// the torso for these, or the power's own KOTOR clips. A grip's victim
/// clutching its throat (`Gesture::Choke`) holds no hand out.
fn casts(fighter: &Fighter) -> bool {
    use sim::combat::force::Gesture;
    let hand = fighter
        .force
        .hand
        .is_some_and(|(gesture, _)| gesture != Gesture::Choke);
    hand || fighter.force.channel.is_some()
}

/// Whether a readied grenade held before the eyes is up far enough (half
/// way) that the weapons in hand are put out of sight. As Jedi Academy's
/// thermal detonator does, the grenade then has the right hand alone. The
/// guns and hilts are hidden, a lit blade goes out as drawn, and the hands
/// let go of them. They come back as the grenade is thrown or put away.
pub(crate) fn grenade_hides_weapons(figure: &Figure) -> bool {
    figure.grenade > 0.5
}

/// How far a blade that leaves its hilt at `hilt` along `rise` (game space,
/// metres) moves so that the hand holding it shows from the eyes `eyes`.
/// The eyes look along the view's `forward`, `right` and `up`, and the view
/// reaches `view` (the tangents of half its height's angle and of half its
/// width's, `Cast::eye_view`). The hand stands `grip` back down the blade
/// from `hilt`. It is brought at least the first-person tuning's distance
/// ahead of the eye (`fp_tune::Tune::window`). It is then brought no
/// further below, above or to either side of the crosshair than the
/// tuning's shares of the view allow. A hand that already stands within
/// those bounds does not move.
///
/// With a `line` (a stance's, `StanceHold::line`), the hand is put that
/// share of the way from the crosshair to the bottom of the screen, wherever
/// the stance holds it.
pub(crate) fn into_view(
    eyes: Vec3,
    [forward, right, up]: [Vec3; 3],
    (hilt, rise, grip): (Vec3, Vec3, f32),
    [tall, wide]: [f32; 2],
    line: Option<f32>,
) -> Vec3 {
    let [near, below, above, aside] = crate::fp_tune::get().window;
    let hand = hilt - rise.normalize_or_zero() * grip;
    let from = hand - eyes;
    let (ahead, across, high) = (from.dot(forward), from.dot(right), from.dot(up));
    let ahead_to = ahead.max(near);
    let high_to = match line {
        Some(line) => -ahead_to * tall * line,
        None => high.clamp(-ahead_to * tall * below, ahead_to * tall * above),
    };
    let across_to = across.clamp(-ahead_to * wide * aside, ahead_to * wide * aside);
    forward * (ahead_to - ahead) + right * (across_to - across) + up * (high_to - high)
}

/// How a one-bladed hilt is held before the eyes in the fast or the medium
/// style's stance (the first-person tuning's `stance`). The hand stands
/// `line` of the way from the crosshair to the bottom of the screen. The
/// blade leans at most `lean` (radians) forward or back from straight up
/// along the view (`upright`). Held as the sim holds them, both stances
/// pointed the blade far ahead of the eyes, and the medium style's hands
/// stood near the middle of the screen.
#[derive(Clone, Copy)]
struct StanceHold {
    line: f32,
    lean: f32,
}

impl StanceHold {
    fn tuned() -> StanceHold {
        let [line, lean] = crate::fp_tune::get().stance;
        StanceHold {
            line,
            lean: lean.to_radians(),
        }
    }
}

/// `rise` turned about the view's right (`right`, with `forward` and `up`)
/// until it leans at most `most` (radians) forward or back from the view's
/// up. Its part across the view is kept.
pub(crate) fn upright(rise: Vec3, [forward, right, up]: [Vec3; 3], most: f32) -> Vec3 {
    let (ahead, across, high) = (rise.dot(forward), rise.dot(right), rise.dot(up));
    let flat = ahead.hypot(high);
    if flat < 1e-4 {
        return rise;
    }
    let lean = ahead.atan2(high);
    let leaned = lean.clamp(-most, most);
    if leaned == lean {
        return rise;
    }
    (forward * (leaned.sin() * flat) + up * (leaned.cos() * flat) + right * across)
        .normalize_or(rise)
}

/// The view's forward, right and up (game space).
fn view_axes(at: &Blended) -> [Vec3; 3] {
    let (forward, right, up) = collision::trig::angle_vectors(at.view);
    [forward, right, up].map(Vec3::from_array)
}

/// The turn (game space) that takes the view `view` (degrees: pitch down,
/// yaw left, roll) to the same view turned `turn` further (degrees: pitch
/// down, yaw left), as a shake and the own gun's kick turn the camera
/// (`Cast::eye_turn`).
pub(crate) fn view_turn(view: [f32; 3], turn: [f32; 2]) -> Quat {
    if turn == [0.0; 2] {
        return Quat::IDENTITY;
    }
    let frame = |angles: [f32; 3]| {
        let (forward, right, up) = collision::trig::angle_vectors(angles);
        let [forward, right, up] = [forward, right, up].map(Vec3::from_array);
        Quat::from_mat3(&bevy::math::Mat3::from_cols(forward, -right, up))
    };
    let turned = [view[0] + turn[0], view[1] + turn[1], view[2]];
    (frame(turned) * frame(view).inverse()).normalize()
}

/// A share eased toward `target` over `ease` seconds from its value as of
/// when (`share`, sim ms) to `ms`, then kept as of `ms`. The first one goes
/// straight to the target.
fn eased(share: &mut (f32, Option<f64>), (target, ease): (f32, f32), ms: f64) -> f32 {
    let (value, was) = *share;
    let seconds = was.map_or(1.0, |was| ((ms - was) / 1000.0).clamp(0.0, 0.25) as f32);
    let value = crate::gait::ease(value, target, seconds / ease);
    *share = (value, Some(ms));
    value
}

/// The saber move cuts: an attack, a special or a parry, not a start, a
/// return, a transition or none.
pub fn cutting(saber: &SaberState) -> bool {
    !saber.current_move.idle() && !saber.current_move.in_between()
}

/// The blade can touch something at `now` (sim ms): the saber move cuts
/// (`cuts`, `Figure::cuts`), or `saber` is blocked (a parry meeting a
/// blow), in a saber lock (`lock`, or `lock_until` not yet passed) or inside
/// a bolt block (`bolt_block_until` not yet passed). The move's own
/// `blocking` is not read: JA's ready stance blocks wide too, so it would
/// mark every lit frame.
pub fn in_contact(cuts: bool, saber: &SaberState, now: u64) -> bool {
    cuts || saber.blocked != Blocked::None
        || saber.lock.is_some()
        || saber.lock_until > now
        || saber.bolt_block_until > now
}

/// What planting a body's feet needs (`foot_plant`): the level and its
/// doors' states to find the floor in, the rooms' drawn floors, the ground the body stands on before
/// it is lowered (game space, metres), how much of the planting its
/// distance from the camera leaves (`foot_plant::near_share`), and how far
/// it is lowered this frame (`foot_plant::Feet::lowered`).
struct Grounding<'a> {
    level: &'a sim::Level,
    states: Option<&'a [u8]>,
    drawn: &'a crate::drawn_floor::DrawnFloor,
    sand: Option<&'a crate::sand_relief::SandFloor<'a>>,
    area: Option<&'a crate::ground::AreaGround>,
    ground: f32,
    near: f32,
    drop: f32,
}

/// Whether the body at `at` stands on its feet as their planting takes it
/// (`foot_plant`) at `ms`, `acting` what a script or a conversation plays on
/// it: alive, on the ground, not thrown by a blast nor in a grapple, its legs
/// in no knockdown, kick, flip, jump or roll (`foot_plant::on_feet`), and
/// no clip playing on it but one that stands (`foot_plant::standing_clip`).
fn stands_on_feet(at: &Blended, acting: Option<Acting>, ms: f64) -> bool {
    let clip_stands = |acting: Acting| {
        !acting.playing(ms.max(0.0) as u64)
            || acting.animation == acting::LOOPING_READY
            || acting::clips()
                .find(|&(animation, _)| animation == acting.animation)
                .is_some_and(|(_, clip)| foot_plant::standing_clip(clip))
    };
    at.alive
        && at.state.ground.is_some()
        && blasted(at, ms).is_none()
        && at.fighter.as_ref().is_none_or(|f| f.grapple.is_none())
        && foot_plant::on_feet(at.state.legs.anim.name())
        && acting.is_none_or(clip_stands)
}

/// Plants the feet of a body (its `root`, `legs` and `nodes`) at `ms` as
/// `grounding` has it (`foot_plant::Feet::plant`): wholly where it stands on
/// its feet (`stands_on_feet`), `armed` lowering it less, a crouch less again,
/// `slope` (0 to 1) of its pose JA's slope stance (`foot_plant::slope_stance`).
#[allow(clippy::too_many_arguments)]
fn plant<T: Transforms>(
    (root, legs, nodes): (Entity, Option<&crate::foot_plant::Legs>, &[Entity]),
    feet: &mut crate::foot_plant::Feet,
    grounding: Option<&Grounding>,
    (on_feet, armed, crouched, slope): (bool, bool, bool, f32),
    ms: f64,
    transforms: &mut T,
) {
    let (Some(legs), Some(grounding)) = (legs, grounding) else {
        feet.clear_last();
        return;
    };
    let Some(&drawn) = transforms.read(root) else {
        feet.clear_last();
        return;
    };
    let share = if on_feet { grounding.near } else { 0.0 };
    let mut most = if armed {
        foot_plant::MOST_DROP_ARMED_M
    } else {
        foot_plant::MOST_DROP_M
    };
    if crouched {
        most *= foot_plant::CROUCH_SHARE;
    }
    let mut floor = |from: Vec3, bottom: f32| {
        let collision = ground_lean::floor_down(grounding.level, grounding.states, from, bottom);
        let drawn = foot_plant::on_drawn_floors()
            .then(|| grounding.drawn.below(from, bottom))
            .flatten();
        let found = foot_plant::standing_floor(collision, drawn);
        // On rippled sand a foot stands in the ripples and the prints as
        // they are drawn (`sand_relief`).
        found.map(|mut f| {
            f.z += grounding.sand.map_or(0.0, |s| s.height(from.truncate()))
                + grounding.area.map_or(0.0, |g| g.rise(from.truncate()));
            f
        })
    };
    feet.plant(
        legs,
        nodes,
        (drawn, grounding.ground),
        (share, most, slope, grounding.sand.is_some()),
        &mut floor,
        ms,
        transforms,
    );
}

/// A bolt that struck a body lately: where, from which way, and when.
type Flinch = (Location, Vec3, f32);
/// A grabber's hand held to its victim: which hand, where, and how much.
type GrappleTouch = (asset_ja::rig::Side, Vec3, f32);

/// What `place` lays over a body's own pose: what it plays as a conversation's
/// speaker, the pose of the vehicle's seat it sits in, the bolts that struck it
/// and where its hands hold a victim.
type Over<'a> = (
    Option<Acting>,
    Option<crate::vehicle_use::Riding<'a>>,
    &'a [Flinch],
    &'a [GrappleTouch],
);

/// Puts a body where its character stands and, with `pose`, poses it, a
/// hand gripping a blade (while `armed`) reaching for it in `reach`
/// (`asset_ja::rig::Reach`) with the blades `wielded` holds, a gun out held
/// up and aimed (`gun_aim`), at the point under the crosshair (`sighted`)
/// for the player's own. Looked through (`eye`, `Cast::eye`), its gun
/// and its blade at rest are held up before its eyes. In a conversation a
/// head looks at the one its line pairs it with (`look`: where that one
/// stands, and the head's arc, `Head`) after the pose; as a line's speaker
/// it talks (`talking`) standing where no script's animation plays on it.
/// Each bolt that struck it lately (`flinches`: where, along which way in
/// game space, and when, view ms) turns a node of its body (`bolt_flinch`).
/// A script's animation shows on every body, a droid's or a beast's as a
/// humanoid's does, in a conversation or out of one, its clip's events
/// heard (`hear`). While one holds the world (`world_held`) it plays out
/// (`acting`), and a droid's or a beast's walk keeps to its stride. A
/// humanoid wholly on KOTOR's clips (nothing gripped or aimed) is KOTOR's
/// own clip on its model, its JA pose not made. That holds in a
/// conversation always. Out of one, it holds for a living body that no
/// blast is throwing and that is not the camera's own player (`own`), whose
/// JA pose its trace and the animation audit read. With no conversation
/// under way, it is otherwise drawn as it was before scene mode.
/// A droid or beast that leans with the floor stands on `floor`
/// (`ground_lean`). Under the duel rules (`rules`) a gripping hand turns its
/// blade the sim's way only while the blade is in contact
/// (`Figure::turn_share`).
#[allow(clippy::too_many_arguments)]
fn place<T: Transforms>(
    Member {
        body,
        figure,
        heard,
        ..
    }: &mut Member,
    at: &Blended,
    (soles, ms, eye, floor): (Vec3, f64, Option<Vec3>, Option<Floor>),
    grounding: Option<&Grounding>,
    (pose, armed, reach, own): (bool, bool, &[(Blade, Hand)], bool),
    (world_held, look, drawn, rules): (bool, Option<Gaze>, Option<DrawPose>, SaberRules),
    (talking, riding, flinches, touches): Over<'_>,
    (wielded, sighted): (Option<&Wielded>, Option<Vec3>),
    (odyssey_native, paired, base): (bool, Option<&PairedClip>, Option<&BaseClip>),
    transforms: &mut T,
) -> Option<Posed> {
    let quarter = std::f32::consts::FRAC_PI_2;
    // A script's animation: moving, fighting or dying breaks it off. A
    // hold's plays whatever it does.
    let [x, y, _] = at.state.velocity;
    let ja_body = matches!(body.look, Look::Retargeted { .. });
    let held = at.fighter.as_ref().and_then(|f| held_clip(f, ms, ja_body));
    // Guns in hand or on their way to or from the holsters (`draw_anim`)
    // keep the arms the pose's.
    let readying = drawn.is_some_and(|drawn| drawn.in_hand || drawn.stow > 0.0);
    // The vehicle moves a character in a seat, not its own legs.
    let moving = riding.is_none() && (x * x + y * y).sqrt() >= STILL_SPEED;
    let acting = at
        .fighter
        .as_ref()
        .and_then(|f| drawn_acting(f, moving, ms, ja_body));
    let wield = figure.breath.wield;
    let sits = |acting: Option<Acting>, bound: &acting::Bound| match riding {
        Some(riding) => {
            let seat = riding.acting(bound);
            Some(acting::in_seat(acting, seat, bound, (wield, ms)))
        }
        None => acting,
    };
    // The moves of a fight are those of somebody who stands.
    let paired = paired.filter(|_| riding.is_none());
    // A speaker talks standing (`acting::or_talk`); a character has none.
    let talk = talking.filter(|_| !moving && at.alive && at.fighter.is_some());
    let still = held.is_some()
        || riding.is_some() && at.alive
        || at
            .fighter
            .as_ref()
            .is_none_or(|f| acting::undisturbed(f, acting.as_ref(), moving, ms));
    if let Some(playing) = &mut body.playing {
        playing.clear();
    }
    // A knocked-down character's fall is laid over all its other clips.
    let fall = (at.fighter.as_ref())
        .filter(|_| odyssey_native && at.alive)
        .and_then(|fighter| Fall::of(&fighter.saber, ms));
    match &mut body.look {
        Look::Retargeted {
            rig,
            gripped,
            acted,
            shows,
            throw,
            baton,
            unarmed,
            draw,
            flinch,
            gait,
        } => {
            // Holding the blade out, the hand grips it (suppressed in
            // OdysseyNative mode so native Odyssey clips own the full pose).
            let hand_out = at.fighter.as_ref().map_or(0, |f| f.hand.min(1));
            // A hilt held unlit on KOTOR's own clips hangs in the hand as
            // KOTOR hangs it, and the hand does not grip it JA's way.
            let unlit = !odyssey_native && armed && unlit_hilt_held(at, wielded, eye);
            let hilt_walks = unlit
                && !readying
                && gait.is_some()
                && crate::gait::of_body(at.state.legs.anim, at.state.torso.anim).is_some();
            let gripping = (!odyssey_native && !hilt_walks)
                .then(|| gripped[usize::from(hand_out)].as_ref().filter(|_| armed))
                .flatten();
            let plain: &BodyRig = rig;
            let rig = gripping.unwrap_or(&*rig);
            let acting = sits(acting, acted);
            let acting = acting::or_talk(acting, talk, (acted, figure.breath.wield), ms);
            let on_feet = stands_on_feet(at, acting, ms);
            shows.follow(acting, (still, moving, at.alive, world_held), ms);
            if !odyssey_native && !world_held && talk.is_none() {
                shows.clear_last_round();
            }
            hear(heard, shows, (acted, figure.breath.wield), ms);
            // A grapple finisher's pair plays the finisher's clips alone: no
            // throw, swing or flinch is laid over them (`drawn_acting`).
            // In OdysseyNative mode, grenade throws play through `paired`
            // (`CombatExchangeKind::GrenadeThrow`), not JA's upper-body overlay.
            let free = at.fighter.as_ref().filter(|f| f.grapple.is_none());
            if odyssey_native {
                *throw = acting::Throw::default();
            } else {
                throw.follow(free, figure.launcher);
            }
            // A stun baton (wield 1) swings KOTOR's own swings. Bare hands
            // (wield 8) throw KOTOR 2's finishers, or KOTOR's own strikes.
            baton.follow(free, figure.breath.wield == 1, ms);
            let bare = !figure.equipped && figure.wield == sim::combat::rounds::UNARMED;
            let kicking = sim::motion::is_kick(at.state.legs.anim);
            unarmed.follow(free, bare, (moving, kicking), ms);
            // A player's own body (its gait) keeps JA's; JA's own pain,
            // drawn on the pose, is the flinch where the sim plays it.
            let pained = gait.is_some() || pained(&at.state);
            flinch.follow(free, pained, false);
            let mut shows_shown: Vec<_> = shows
                .shown(
                    acted,
                    ms,
                    (
                        figure.breath.wield,
                        (armed && at.alive).then_some(figure.wield),
                    ),
                )
                .collect();
            // A script's clip that does not stand (a fall, a kneel) lets the
            // feet go for as long as it shows, fading out too.
            let on_feet = on_feet
                && (shows_shown.iter())
                    .all(|(clip, _, _)| foot_plant::standing_clip(&clip.clip().name));
            let wield = figure.breath.wield;
            if odyssey_native && (moving || !armed || paired.is_some()) {
                draw.cancel();
            }
            shows_shown.extend(
                draw.shown(acted, ms, acting::draw_of(wield))
                    .into_iter()
                    .chain(flinch.shown(acted, ms, wield))
                    .filter(|_| at.alive && riding.is_none()),
            );
            // Out of a fight, its own clips (`gait`), layered underneath
            // scripts' clips (`shows`) so gestures and dialogue never drop
            // to the JA base posture or lose `gait.facing` damping. Not
            // while it holds a readied grenade before its own eyes: the
            // clips would take the hand off the grenade (`grenade_aim`).
            let mut shown = Vec::new();
            let mut facing = None;
            if let Some(gait) = gait {
                let speed_mps = (x * x + y * y).sqrt() * UNIT;
                let force_leaping = paired.as_ref().is_some_and(|p| p.force_leaping);
                // In OdysseyNative mode the gait draws the looping clip the
                // driver picked (`odyssey_clips`), found among the body's
                // engine clips, else the body's own clip for its role.
                let wanted = if !at.alive || force_leaping {
                    None
                } else if odyssey_native {
                    base.map(|base| crate::gait::Wanted {
                        role: base.role,
                        clip: (acted.iter())
                            .find(|(_, clip)| clip.name().eq_ignore_ascii_case(&base.name))
                            .map(|(_, clip)| clip),
                    })
                    .or_else(|| {
                        crate::gait::of_odyssey_body(at.state.legs.anim, speed_mps)
                            .map(crate::gait::Wanted::own)
                    })
                } else if (!armed || hilt_walks) && !readying && !grenade_readied(at, eye) {
                    crate::gait::of_body(at.state.legs.anim, at.state.torso.anim)
                        .map(crate::gait::Wanted::own)
                } else {
                    None
                };
                let legs = figure.yaw().unwrap_or(0.0);
                let motion = crate::gait::Motion {
                    speed: speed_mps,
                    travel: y.atan2(x).to_degrees(),
                    legs,
                };
                // A body with an unlit hilt turns back to its legs smoothly
                // when it leaves the gait (a backpedal, a jump), as one with
                // its weapons away does. A lit blade needs the legs' facing.
                let catch_up = odyssey_native || !armed || unlit;
                gait.follow_with(wanted, motion, catch_up, ms, heard);
                facing = gait.facing();
                shown.extend(gait.shown());
                body.drawn.clear();
                body.drawn.extend(
                    gait.weights()
                        .map(|(name, weight)| (name.to_string(), weight)),
                );
            }
            // In OdysseyNative mode a paired combat exchange (or combat-ready /
            // CC base clip) plays over the gait. Avoid double-layering combat
            // `shows_shown` (`fighter.acting` with `ActingOrigin::Combat`) on
            // top of an active paired exchange (ForceCast, BlasterFire, etc.),
            // while still preserving non-combat scripted/death clips.
            let paired_is_force_cast = paired.as_ref().is_some_and(|p| p.is_force_cast);
            let paired = paired
                .filter(|_| odyssey_native && at.alive)
                .and_then(|paired| {
                    let named = |(_, clip): &&(u16, Animator)| {
                        clip.clip().name.eq_ignore_ascii_case(&paired.name)
                    };
                    let clip = &acted.iter().find(named)?.1;
                    // KOTOR's `Gob::Animate` blends recursively per frame, so
                    // even clips with a 0.5 s (`inject`, `activate`) or 1.0 s
                    // (`throwgren`) transition reach full weight in ~0.25 s.
                    // Capping the transition here prevents long-transition
                    // exchanges from fading out before reaching full amplitude.
                    let transition = clip.transition().min(MAX_EXCHANGE_TRANSITION_S);
                    let weight =
                        one_shot_weight(clip.length(), transition, paired.seconds, paired.ends);
                    Some((clip, paired.seconds, weight))
                });
            let suppress_shows = paired.is_some()
                && (paired_is_force_cast
                    || acting.is_some_and(|a| a.origin == sim::combat::idle::ActingOrigin::Combat));
            let fall = (fall.and_then(|fall| fall.layers(acted))).unwrap_or(Vec::new());
            let on_feet = on_feet && fall.is_empty();
            body.drawn.extend(
                (paired.iter().chain(&fall))
                    .map(|(clip, _, weight)| (clip.name().to_string(), *weight)),
            );
            shown.extend(paired);
            if !suppress_shows {
                shown.extend(shows_shown);
            }
            shown.extend(fall);
            let punched = unarmed.shown(acted, ms);
            // A JA model faces its legs' yaw (in the pose); a KOTOR body,
            // which faces +Y, turns a quarter back to match. Under a KOTOR
            // clip (or while `gait` is still catching up to `legs_yaw`),
            // the body turns at `body.root` instead.
            let turn_root =
                !shown.is_empty() || punched.iter().any(Option::is_some) || facing.is_some();
            let faces = facing.or(figure.yaw()).unwrap_or(0.0);
            let facing_deg = faces + figure.body_turn(ms);
            body.facing = Some(facing_deg);
            let yaw = if turn_root {
                facing_deg.to_radians()
            } else {
                0.0
            };
            edit(transforms, body.root, |t| {
                *t = Transform::from_translation(soles)
                    .with_rotation(Quat::from_rotation_z(yaw - quarter));
            });
            if !pose {
                return None;
            }
            if let Some(bone) = &body.head {
                figure.head.undo(bone, transforms);
            }
            at_rest(
                (&body.nodes, &rig.rest, &rig.held),
                body.doll.as_deref().filter(|_| body.fell),
                transforms,
            );
            let face = body.face.as_ref();
            if let Some(face) = face {
                face.stand((ms, at.alive), transforms);
            }
            // Each KOTOR clip over the body, and over its face.
            let lay = |shown: &mut dyn Iterator<Item = (&Animator, f32, f32)>,
                       transforms: &mut T| {
                for (clip, seconds, weight) in shown {
                    clip.pose_over(seconds, weight, transforms);
                    if let Some(face) = face {
                        face.follow(clip, (seconds, weight), transforms);
                    }
                }
            };
            if let Some(playing) = &mut body.playing {
                let shown = shown
                    .iter()
                    .map(|&(clip, at, weight)| (clip.clip().clone(), at, weight));
                playing.extend(shown);
            }
            // The model's space: the body faces +Y, turned a quarter back.
            let to_model = Quat::from_rotation_z(quarter - yaw);
            figure.blade = gripping.is_some();
            // Looking through its eyes, a blade is held where its stance,
            // its block or its parry holds it, moved into view as far as it
            // takes (`into_view`). A swing's start, its cut and its
            // transitions keep the sim's blade, so the swing lands where the
            // sim's does.
            // The style the blade fights in, whether it stands in its stance
            // (not a block, a parry or a swing), and whether it is brought
            // into view (`blade_view`).
            let style = at.fighter.as_ref().and_then(|f| f.saber.style);
            let (in_stance, kept_in_view) = blade_view(
                figure.guarding,
                figure.locked,
                at.fighter.as_ref().map(|f| f.saber.current_move),
            );
            // Its legs and its torso both play a gait (`self::gait`).
            let steady_gait = self::gait(at.state.legs.anim) && self::gait(at.state.torso.anim);
            // Two blades in a stance keep the pose they have from outside:
            // brought into view, both were held straight out before the
            // eyes. Their blocks and parries are brought into view.
            // The JA pose's share left under the whole-body clips laid over it
            // in turn (including a standing unarmed finisher or kick charge),
            // and the share left on the upper body / head under upper-body
            // unarmed clips as well.
            let under: f32 = shown
                .iter()
                .map(|&(_, _, weight)| 1.0 - weight)
                .chain(punched[0].map(|(_, _, weight)| 1.0 - weight))
                .product();
            let head_under: f32 = under * punched[1].map_or(1.0, |(_, _, weight)| 1.0 - weight);
            let dual_stance = in_stance && style == Some(Style::Dual);
            let steady = eye.is_some()
                && at.alive
                && !dual_stance
                && kept_in_view
                && !incapacitated(at, ms, under);
            // A one-bladed hilt in the fast or the medium style's stance is
            // held low before the eyes and stood up (`StanceHold`). The
            // staff's and the strong style's stances keep their own.
            let lone_blade = wielded.is_none_or(|w| w.blades_in(hand_out, Hand::Right).len() <= 1);
            let stance_hold =
                (in_stance && lone_blade && matches!(style, Some(Style::Fast | Style::Medium)))
                    .then(StanceHold::tuned);
            let frame_ms = figure.held_ms.map_or(0.0, |was| (ms - was).max(0.0)) as f32;
            figure.held_ms = Some(ms);
            let wanted = if steady { 1.0 } else { 0.0 };
            figure.held += (wanted - figure.held) * (1.0 - (-frame_ms / BLADE_EASE_MS).exp());
            // Looked through its own eyes, the hand it holds out for a
            // Force power is its left one, free of the hilt and kept in
            // view (`casts`).
            let casting = eye.is_some() && at.alive && at.fighter.as_ref().is_some_and(casts);
            let wanted = if casting { 1.0 } else { 0.0 };
            figure.casting += (wanted - figure.casting) * (1.0 - (-frame_ms / CAST_EASE_MS).exp());
            // Looked through its own eyes, a held block's one pose follows
            // the body's movement a little (`fp_block::swayed`).
            let wanted = if eye.is_some() && figure.holds_block() {
                1.0
            } else {
                0.0
            };
            figure.block +=
                (wanted - figure.block) * (1.0 - (-frame_ms / crate::fp_block::EASE_MS).exp());
            let [across, along, _] = at.state.velocity;
            let velocity = Vec3::new(across, along, 0.0) * UNIT;
            let (level_forward, level_right, _) =
                collision::trig::angle_vectors([0.0, at.view[1], 0.0]);
            let moving = crate::fp_block::moved(
                velocity,
                (
                    Vec3::from_array(level_forward),
                    Vec3::from_array(level_right),
                ),
            );
            let follows = 1.0 - (-frame_ms / crate::fp_block::MOVE_EASE_MS).exp();
            for (eased, now) in figure.block_moved.iter_mut().zip(moving) {
                *eased += (now - *eased) * follows;
            }
            figure
                .block_stride
                .step(velocity.length(), at.state.ground.is_some(), ms);
            let sway = (figure.block > 1e-3).then(|| {
                (
                    (figure.block_moved, figure.block_stride.bob()),
                    figure.block,
                )
            });
            let flick = flick(figure, at, ms);
            // Every gripping hand moves by the first's shift (the right
            // hand's, else the left's), so a stance's two blades keep their
            // places to each other.
            let held = eye.filter(|_| figure.held > 1e-3).and_then(|eye| {
                let first = [Hand::Right, Hand::Left].into_iter().find_map(|hand| {
                    let sims: Vec<&Blade> =
                        reach.iter().filter(|r| r.1 == hand).map(|r| &r.0).collect();
                    let first = sims.first()?;
                    let starts = sims.iter().map(|b| Vec3::from_array(b.muzzle) * UNIT);
                    let hilt = starts.sum::<Vec3>() / sims.len() as f32;
                    // How far the hand stands back down the blade from where
                    // the blade leaves the hilt: the drawn weapon's own grip.
                    let ends = wielded.map_or_else(Vec::new, |w| w.blades_in(hand_out, hand));
                    let grip = (!ends.is_empty()).then(|| {
                        let middle = ends.iter().map(|end| end.0).sum::<Vec3>();
                        (middle / ends.len() as f32).length()
                    });
                    let grip = grip.unwrap_or(GRIP_BELOW);
                    Some((hilt, Vec3::from_array(first.direction), grip))
                })?;
                let axes = view_axes(at);
                let line = stance_hold.map(|hold| hold.line);
                let shift = into_view(eyes(at, eye), axes, first, figure.eye_view, line);
                let grip = first.2;
                Some(move |hilt: Vec3, rise: Vec3| {
                    let hilt = hilt + shift;
                    let rise = rise.normalize_or_zero();
                    // A stance's blade is stood up about the hand.
                    let (hilt, rise) = match stance_hold {
                        Some(hold) => {
                            let hand = hilt - rise * grip;
                            let stood = upright(rise, axes, hold.lean);
                            (hand + stood * grip, stood)
                        }
                        None => (hilt, rise),
                    };
                    let rise = match flick {
                        Some((point, weight)) => rise
                            .lerp((point - hilt).normalize_or(rise), weight)
                            .normalize_or(rise),
                        None => rise,
                    };
                    let (hilt, rise) = match sway {
                        Some((moved, share)) => {
                            crate::fp_block::swayed((hilt, rise), axes, moved, share)
                        }
                        None => (hilt, rise),
                    };
                    (to_model * (hilt - soles), to_model * rise)
                })
            });
            // Each hand's blades paired with the sim's in it: the middle of
            // their starts reaches the middle of the sim's (a staff's), the
            // first along the sim's first; held before the eyes at rest.
            let mut reached = Vec::new();
            // A double-bladed hilt keeps the old reach in a guard: turned
            // the sim's way, its second blade passes through the KOTOR arm.
            let staff = wielded.is_some_and(|w| w.blades_in(hand_out, Hand::Right).len() > 1);
            figure.guarding &= !staff;
            let mut share = figure.reach_share(ms);
            if audit_off("reach") {
                share = 0.0;
            }
            // Under JA's rules the blades always turn the sim's way.
            // The lead-in and the contact are both read from the snapshot
            // `at` is (`Blended::taken_ms`), so the turn never sees the end
            // of a lead-in before its cut.
            let turn = if audit_off("turn") {
                0.0
            } else if rules.duel_attacks() {
                let saber = at.fighter.as_ref().map(|f| &f.saber);
                let contact = saber
                    .is_some_and(|saber| in_contact(cutting(saber), saber, ms.max(0.0) as u64));
                // An attack's lead-in lasts as long as the torso's timer
                // holds its move, from when the snapshot was taken.
                let lead = saber
                    .filter(|saber| saber.current_move.start() || saber.current_move.transition())
                    .map(|_| {
                        (at.state.torso.timer.max(0) as f64 + at.taken_ms - ms).max(0.0) as f32
                    });
                figure.turn_share((contact, lead), ms)
            } else {
                // Kept whole, so a change to the duel rules starts from it.
                figure.turn = (1.0, Some(ms));
                1.0
            };
            for hand in [Hand::Right, Hand::Left]
                .into_iter()
                .filter(|_| gripping.is_some())
            {
                let sims: Vec<&Blade> =
                    reach.iter().filter(|r| r.1 == hand).map(|r| &r.0).collect();
                let ends = wielded.map_or_else(Vec::new, |w| w.blades_in(hand_out, hand));
                let pairs = sims.len().min(ends.len());
                let (Some(first), Some(&(_, along))) = (sims.first(), ends.first()) else {
                    continue;
                };
                let mean = |points: &mut dyn Iterator<Item = Vec3>| {
                    points.take(pairs).sum::<Vec3>() / pairs as f32
                };
                let start = mean(&mut sims.iter().map(|b| Vec3::from_array(b.muzzle) * UNIT));
                let way = Vec3::from_array(first.direction);
                let (mut muzzle, mut direction) = (to_model * (start - soles), to_model * way);
                let most = if figure.locked {
                    LOCK_REACH
                } else {
                    asset_ja::rig::REACH
                };
                let (mut most, mut turn) = (most, turn);
                // A held block's one pose is reached for in full, also by a
                // body with no reach in a guard otherwise (`guarding`).
                let share = match &held {
                    Some(_) => 1.0 - (1.0 - share) * (1.0 - figure.held * figure.block),
                    None => share,
                };
                if let Some(held) = &held {
                    let (hilt, rise) = held(start, way);
                    let w = figure.held;
                    muzzle = muzzle.lerp(hilt, w);
                    direction = direction.normalize_or_zero().lerp(rise, w);
                    most += (BLADE_REACH - most) * w;
                    // The blade brought into view points where the sim's
                    // does.
                    turn = 1.0 - (1.0 - turn) * (1.0 - w);
                }
                reached.push(Reach {
                    grip: hand as usize,
                    muzzle,
                    direction,
                    origin: mean(&mut ends.iter().map(|end| end.0)),
                    along,
                    share,
                    most,
                    turn,
                    free: 0.0,
                    // The off hand keeps its hold on a lone hilt brought
                    // into view, and goes with it.
                    carries: figure.guarding || held.is_some(),
                    eye: eye.is_some(),
                    // Looking through the eyes, the medium and the strong
                    // styles hold a lone hilt brought into view in both
                    // hands, whatever JA's pose does with the left one. A
                    // hand held out for a Force power is let go of the hilt.
                    both: held.is_some()
                        && lone_blade
                        && figure.casting <= 1e-3
                        && matches!(style, Some(Style::Medium | Style::Strong)),
                    // Looked through its own eyes, the blade blends from
                    // one gait's place to the next (`rig::GaitHand`).
                    gait: eye.filter(|_| at.alive).map(|eye| {
                        let [forward, right, up] = view_axes(at);
                        asset_ja::rig::GaitView {
                            eyes: to_model * (eyes(at, eye) - soles),
                            axes: [to_model * forward, to_model * right, to_model * up],
                            ms,
                            changed: figure.gait_changed,
                            blend_ms: FP_GAIT_BLEND_MS,
                            steady: in_stance && steady_gait,
                        }
                    }),
                });
            }
            let gun = wielded.filter(|w| !odyssey_native && (gripping.is_none() || w.hybrid()));
            let mut aims = gun_aim(
                figure,
                at,
                (gun, armed, drawn, under),
                ms,
                (to_model, soles, eye, sighted, own),
                rig.reach,
            );
            // A readied grenade up before the own eyes takes the right hand,
            // as Jedi Academy's thermal detonator does. The weapons in hand
            // are put out of sight meanwhile (`grenade_hides_weapons`), so
            // the hands no longer reach for them.
            let hook = eye
                .and(plain.weapon_hook)
                .and_then(|node| body.nodes.get(node).copied());
            let grenade = grenade_aim(figure, at, ms, under, (to_model, soles, eye, hook));
            let has_grenade = grenade.is_some();
            if grenade_hides_weapons(figure) {
                aims.clear();
                reached.clear();
            } else if has_grenade {
                // Avoid duplicate right-hand `Aim` while grenade eases up (`0 < grenade <= 0.5`).
                aims.retain(|aim| aim.side != Side::Right);
            }
            let gun_aims = aims.len();
            aims.extend(grenade);
            // What the first gun held up aims at, where the head looks down
            // it; not looked through, where the eye hangs on the head.
            let sight = (aims.iter())
                .find(|aim| aim.stow.is_none_or(|stow| stow.share < 1e-3))
                .map(|aim| aim.target)
                .filter(|_| eye.is_none());
            // JA's slope stance, as far as it shows: its own lift of the
            // uphill foot is planting's to make.
            let slope = if foot_plant::slope_stance(at.state.legs.anim.name()) {
                under
            } else {
                0.0
            };
            // Its head stands level under the JA pose, heading where JA's
            // head heads (once the pose is made), let go as it dies, then
            // turns to whom it looks at in a conversation.
            let level = Hold {
                heading: None,
                share: head_under,
                alive: at.alive,
                down: knocked_down(at, ms),
                crouched: crouches(&at.state),
                armed,
            };
            figure.note_roll(at, faces);
            // A body that falls as a ragdoll, or eases up out of one, lets
            // its head go at once (`head_look::Head::go_limp`). Clear stale
            // deadlines if simulation time rewinds.
            if figure.limp_until - ms > crate::ragdolls::RISE_MS {
                figure.limp_until = 0.0;
            }
            if blasted(at, ms).is_some() {
                figure.limp_until = ms + crate::ragdolls::RISE_MS;
            }
            let limp = ms < figure.limp_until;
            let head = |figure: &mut Figure, transforms: &mut T, level: Hold| {
                if let Some(bone) = &body.head {
                    if limp {
                        figure.head.go_limp(bone, ms, transforms);
                        return;
                    }
                    // Not the body looked through, whose eye hangs on its
                    // head and turns with the camera.
                    let root = transforms.read(body.root).map_or(soles, |t| t.translation);
                    let gaze = look
                        .filter(|_| eye.is_none())
                        .map(|look| look.in_model(to_model, root));
                    let ahead = to_model * head_look::ahead(faces + figure.body_turn(ms));
                    // Aiming, it leans its head toward the gun side about
                    // the way its legs face. Not the body looked through,
                    // whose eye hangs on its head.
                    let legs = figure.yaw().unwrap_or(0.0).to_radians();
                    let forward = to_model * Vec3::new(legs.cos(), legs.sin(), 0.0);
                    let tilt = eye.is_none().then(|| (forward, figure.head_tilt(ms)));
                    // A raised gun: it looks down the gun at what the
                    // gun aims at.
                    // The cheek rides back with the stock as the shot
                    // pushes the gun.
                    let back = aims.first().map_or(0.0, |aim| aim.kick.1 * aim.weight);
                    // Where the rifle's seat in the shoulder stands, and
                    // which way the rifle's top faces, once the rifle is
                    // fully up in the shoulder.
                    let seat = aims.first().and_then(|aim| {
                        let (seat, _) = aim
                            .butt
                            .filter(|&(_, raised)| raised.min(aim.weight) >= SEATED)?;
                        let line = gun_lines(rig, std::slice::from_ref(aim)).pop()?;
                        let gun =
                            placed_in_model(transforms, (&body.nodes, &rig.rest), line.weapon)?;
                        Some((
                            gun.transform_point(seat),
                            (gun.rotation * aim.up).normalize(),
                        ))
                    });
                    let weld = aim_pose::cheek_weld_deg(aim_pose::wield_of(figure.breath.wield))
                        .map(|weld| (weld, back, seat));
                    let sight = sight.map(|point| (point, figure.raise_share(ms), weld));
                    figure.head.turn(
                        (gaze, ahead, ms),
                        (Some(level), tilt, sight),
                        bone,
                        transforms,
                    );
                }
            };
            let swung = baton.shown(acted, ms);
            // A body a blast throws keeps its JA pose, which its ragdoll
            // starts from (`as_drawn_dead`).
            let whole = under <= 1.0 - WHOLE && gripping.is_none() && aims.is_empty();
            let thrown = blasted(at, ms).is_some();
            // A body a bolt struck lately is posed in full too, so that it
            // flinches (`bolt_flinch`).
            let struck = !flinches.is_empty();
            if whole && (world_held || (at.alive && !own && !thrown && !struck)) {
                // The JA pose comes back without easing from where it was
                // before the clips took the body over.
                figure.eased = Eased::default();
                figure
                    .breath
                    .follow(acted, false, (ms, stance::phase(body.root)));
                lay(
                    &mut (shown.into_iter())
                        .chain(
                            throw
                                .shown(acted, ms)
                                .filter(|_| !odyssey_native && eye.is_none()),
                        )
                        .chain(swung)
                        .chain(punched.into_iter().flatten()),
                    transforms,
                );
                plant(
                    (body.root, body.legs.as_ref(), &body.nodes),
                    &mut figure.feet,
                    grounding,
                    (on_feet, armed, level.crouched, slope),
                    ms,
                    transforms,
                );
                head(figure, transforms, level);
                return None;
            }
            let ja = figure.pose_facing(ms, !turn_root);
            // JA's slope stance holds the hips lower than the stand it
            // stands in for: the eye that looks through the body goes down
            // by as much (`Cast::drawn_under`). Only evaluated when looked
            // through so third-person NPCs never pay extra skeleton solves.
            if eye.is_some() && slope > 0.0 && !audit_off("slope_crouch") {
                figure.under += figure.slope_crouch(&ja, ms) * slope * rig.animation_scale;
            }
            // Under JA's rules the hand always turns with the hilt.
            let in_fist = if rules.stance_sets() && !audit_off("fist") {
                figure.duel_share(ms)
            } else {
                0.0
            };
            // A grapple finisher's grabber holds its victim where JA's
            // does (`grapple_view`).
            let mut touches = crate::grapple_view::in_model(touches, to_model, soles);
            // The hand held out for a Force power is kept in the view of
            // the body's own eyes, wherever JA's pose has it.
            if let Some(eye) = eye.filter(|_| figure.casting > 1e-3) {
                touches.push(asset_ja::rig::Touch {
                    side: Side::Left,
                    target: Vec3::ZERO,
                    weight: figure.casting.min(1.0),
                    window: Some(asset_ja::rig::Window {
                        eye: to_model * (eyes(at, eye) - soles),
                        axes: view_axes(at).map(|axis| to_model * axis),
                        view: figure.eye_view,
                        near: CAST_NEAR_M,
                        bounds: CAST_WINDOW,
                    }),
                });
            }
            // A man standing still in JA's plain stance or its idle stands
            // square (`asset_ja::rig::Man`). JA's stance puts the weight on
            // one leg, as K1's women stand. With a gun out he also leans
            // into it and bends his knees, as its stance says
            // (`fp_hands::Outside::posture`). This holds with no gun out,
            // and with a single pistol, a blaster rifle or a repeating
            // blaster held ready or aimed. The body looked through keeps
            // JA's pose, since its eye hangs on its head.
            let still = eye.is_none()
                && at.alive
                && (x * x + y * y).sqrt() < STILL_SPEED
                && matches!(
                    at.state.legs.anim,
                    Anim::BOTH_STAND1 | Anim::BOTH_STAND1IDLE1
                );
            figure
                .eased
                .stand(still.then(|| figure.posture.unwrap_or(asset_ja::rig::Posture::UPRIGHT)));
            let posed = rig.retargeter.pose(
                &ja,
                Vec3::ZERO,
                (&reached, &aims, &touches),
                (&mut figure.eased, ms as f32),
                in_fist,
            );
            for &(node, rotation) in &posed.rotations {
                if let Some(&entity) = body.nodes.get(node) {
                    edit(transforms, entity, |t| t.rotation = rotation);
                }
            }
            for &(node, offset) in posed.root.iter().chain(&posed.weapons) {
                if let (Some(&entity), Some(&(_, rest, _))) =
                    (body.nodes.get(node), rig.rest.get(node))
                {
                    edit(transforms, entity, |t| {
                        t.translation = rest + rig.animation_scale * offset;
                    });
                }
            }
            // The pose above writes only the bones JA's skeleton maps. A node
            // a bolt's flinch turns that it does not map (a player's head
            // hangs at `headhook`) goes back to rest, so the flinch's turn
            // from the frame before does not stay and add up.
            unflinch(
                (&body.nodes, &rig.rest),
                body.flinch_nodes,
                &posed.rotations,
                transforms,
            );
            // The guns held up: the breathing and the firing motion below
            // turn the chest under them, and a raised gun is turned back
            // onto what it aims at (`reaim`). Not the body looked through,
            // whose gun is held up before the eye.
            let lines = if eye.is_none() {
                gun_lines(rig, &aims)
            } else {
                Vec::new()
            };
            let rifle = aim_pose::wield_of(figure.breath.wield) == aim_pose::Wield::Rifle;
            let reaimed = |figure: &Figure, transforms: &mut T| {
                reaim(
                    &lines,
                    (&body.nodes, &rig.rest),
                    figure.raise_share(ms),
                    transforms,
                );
            };
            // Standing in one of JA's held stances, it breathes (`stance`);
            // not looked through, where the eye hangs on its head and its
            // weapon is held before the eye.
            let standing = (x * x + y * y).sqrt() < STILL_SPEED;
            let breathing =
                figure.holding && at.alive && standing && shown.is_empty() && eye.is_none();
            let phase = stance::phase(body.root);
            if let Some(breath) = figure.breath.follow(acted, breathing, (ms, phase)) {
                if let Some((clip, seconds, weight)) = breath.clip {
                    let turned: Vec<Entity> = posed
                        .rotations
                        .iter()
                        .filter(|&&(node, _)| rig.breath_nodes.get(node).copied().unwrap_or(false))
                        .filter_map(|&(node, _)| body.nodes.get(node).copied())
                        .collect();
                    clip.add_over(seconds, weight, &turned, transforms);
                }
                // The lean, about the way the legs face.
                let legs = figure.yaw().unwrap_or(0.0).to_radians();
                let forward = to_model * Vec3::new(legs.cos(), legs.sin(), 0.0);
                if let Some(node) = rig.leans_node {
                    turn_in_model(
                        transforms,
                        (&body.nodes, &rig.rest),
                        node,
                        Quat::from_axis_angle(forward, breath.lean),
                    );
                }
            }
            // A pistol's arms follow its kick up after this, so only the
            // breathing is taken off its line. A rifle is turned back after
            // the firing motion's lean in sustained fire and after the head
            // is held level, whose straightened spine carries the arms a few
            // centimetres.
            if !rifle {
                reaimed(figure, transforms);
            }
            let firing = (gun, at.alive, eye.is_some());
            recoil(
                figure,
                transforms,
                (&body.nodes, rig),
                firing,
                (ms, to_model),
            );
            lay(
                &mut (shown.into_iter())
                    // Not on a body looked through, whose hand throws
                    // by itself (`grenade_aim`), and not in OdysseyNative
                    // mode where `paired` plays the full-body throw clip.
                    .chain(
                        throw
                            .shown(acted, ms)
                            .filter(|_| !odyssey_native && eye.is_none()),
                    )
                    .chain(swung)
                    .chain(punched.into_iter().flatten()),
                transforms,
            );
            // The hands that hold guns before the eyes close round them
            // as KOTOR's own ready stances close them (`hold_guns`). Only
            // apply to gun aims (`&aims[..gun_aims]`), never to the grenade
            // aim appended after them.
            if eye.is_some() && gun_aims > 0 {
                let hybrid = gun.is_some_and(Wielded::hybrid);
                hold_guns(
                    (plain, &body.nodes),
                    (&aims[..gun_aims], figure.breath.wield, hybrid),
                    transforms,
                );
            }
            // The fingers curl round a grenade held before the eyes: part
            // of the way from the open hand of the body's rest pose to the
            // fist that holds a weapon's grip (`GrenadeHeld::grip`). A
            // whole fist stood beside the grenade with its knuckles
            // against it. The thumb's two nodes are closed by their own
            // share (`GrenadeHeld::thumb`), which works the grenade's
            // switch. Below 0 the thumb opens past the rest pose.
            if eye.is_some() && figure.grenade > 1e-3 {
                let share = figure.grenade.clamp(0.0, 1.0);
                let [grip, thumb] = figure.grenade_grip;
                for &(node, fist, is_thumb) in plain.fist() {
                    let (Some(&entity), Some(&(_, _, open))) =
                        (body.nodes.get(node), plain.rest.get(node))
                    else {
                        continue;
                    };
                    let closed = if is_thumb { thumb } else { grip };
                    let curled = open.slerp(fist, closed).normalize();
                    edit(transforms, entity, |t| {
                        t.rotation = t.rotation.slerp(curled, share);
                    });
                }
            }
            plant(
                (body.root, body.legs.as_ref(), &body.nodes),
                &mut figure.feet,
                grounding,
                (on_feet, armed, level.crouched, slope),
                ms,
                transforms,
            );
            let heading = ja_head_heading(&figure.g2, &ja);
            head(figure, transforms, Hold { heading, ..level });
            if rifle && under >= WHOLE {
                reaimed(figure, transforms);
            }
            // What turned after the arms were posed moved a two-handed gun
            // from under the support hand: the hand takes it again. Not the
            // body looked through, whose gun is held up before the eye, and
            // not while a KOTOR clip owns the arms (`under < WHOLE`).
            if under >= WHOLE
                && let ([aim], None) = (aims.as_slice(), eye)
            {
                regrip((rig, &figure.eased), aim, &body.nodes, transforms);
            }
            // The bolts' flinches, over the breathing and the pain clip. Not
            // on the body looked through: a hit would turn its arms and chest
            // after its gun was held up before the eyes, and the gun would
            // jump in the view.
            if eye.is_none() {
                bolt_flinch(
                    (&body.nodes, &rig.rest),
                    body.flinch_nodes,
                    flinches,
                    (ms as f32, to_model),
                    transforms,
                );
            }
            Some(posed)
        }
        Look::Ja => {
            // The pose as it is, the model at the origin, its −Y turned to
            // +X as the cgame's root matrix turns it.
            edit(transforms, body.root, |t| {
                *t = Transform::from_translation(soles + Vec3::Z * asset_ja::ORIGIN_HEIGHT)
                    .with_rotation(Quat::from_rotation_z(quarter));
            });
            if pose {
                for (bone, (rotation, translation)) in figure.pose(ms).into_iter().enumerate() {
                    if let Some(&entity) = body.nodes.get(bone + 1) {
                        edit(transforms, entity, |t| {
                            t.rotation = rotation;
                            t.translation = translation;
                        });
                    }
                }
            }
            None
        }
        Look::Clips(clips) => {
            let wield = figure.breath.wield;
            let acting = sits(acting, &clips.acted);
            let acting = acting::or_talk(acting, talk, (&clips.acted, wield), ms);
            let falls = fall.is_some_and(|fall| fall.layers(&clips.acted).is_some());
            let on_feet = stands_on_feet(at, acting, ms) && !falls;
            clips
                .shows
                .follow(acting, (still, moving, at.alive, world_held), ms);
            let on_foot = at.fighter.as_ref().filter(|_| riding.is_none());
            clips.flinch.follow(on_foot, false, true);
            clips.attack.follow(on_foot, odyssey_native);
            clips.throw.follow(at.fighter.as_ref(), figure.launcher);
            // Its scripted clips show and sound as a retargeted body's do,
            // whether or not a conversation holds the world.
            hear(
                heard,
                &mut clips.shows,
                (&clips.acted, figure.breath.wield),
                ms,
            );
            // KOTOR models face +Y: yaw 0 (+X) is a quarter turn back. One
            // that leans with the floor is turned to it (`ground_lean`).
            let faces = figure.yaw().unwrap_or(at.view[1]);
            body.facing = Some(faces);
            let (stands, leans) = clips
                .lean
                .as_mut()
                .map_or((soles, Quat::IDENTITY), |lean| lean.stand(floor, soles, ms));
            edit(transforms, body.root, |t| {
                *t = Transform::from_translation(stands)
                    .with_rotation(leans * Quat::from_rotation_z(faces.to_radians() - quarter));
            });
            if pose {
                if let Some(bone) = &body.head {
                    figure.head.undo(bone, transforms);
                }
                at_rest(
                    (&body.nodes, &clips.rest, &clips.held),
                    body.doll.as_deref().filter(|_| body.fell),
                    transforms,
                );
                let playing = body.playing.as_mut();
                let face = body.face.as_ref();
                clips.pose(
                    figure,
                    at,
                    (ms, world_held, armed),
                    (odyssey_native, paired, acting),
                    fall,
                    transforms,
                    playing,
                    face,
                    heard,
                );
                plant(
                    (body.root, body.legs.as_ref(), &body.nodes),
                    &mut figure.feet,
                    grounding,
                    (on_feet, armed, crouches(&at.state), 0.0),
                    ms,
                    transforms,
                );
                let to_model =
                    (leans * Quat::from_rotation_z(faces.to_radians() - quarter)).inverse();
                let root = transforms.read(body.root).map_or(stands, |t| t.translation);
                if let Some(bone) = &body.head {
                    let gaze = look
                        .filter(|_| eye.is_none())
                        .map(|look| look.in_model(to_model, root));
                    figure
                        .head
                        .turn((gaze, Vec3::Y, ms), (None, None, None), bone, transforms);
                }
                if eye.is_none() {
                    bolt_flinch(
                        (&body.nodes, &clips.rest),
                        body.flinch_nodes,
                        flinches,
                        (ms as f32, to_model),
                        transforms,
                    );
                }
            }
            None
        }
    }
}

/// Whether JA's pain plays on `state`'s torso (the sim's flinch).
fn pained(state: &MotionState) -> bool {
    use sim::motion::Anim;
    matches!(
        state.torso.anim,
        Anim::BOTH_PAIN1 | Anim::BOTH_PAIN2 | Anim::BOTH_PAIN3
    )
}

/// The events the clip `shows` plays passed at `ms` that bring something
/// (`clip_events`), into `heard`.
fn hear(
    heard: &mut Vec<crate::clip_events::Heard>,
    shows: &mut acting::Shows,
    (acted, wield): (&acting::Bound, u8),
    ms: f64,
) {
    let passed = shows.passed(acted, ms, wield);
    heard.extend(passed.into_iter().filter_map(crate::clip_events::Heard::of));
}

impl Clips {
    /// Poses the body in the clip it plays at `ms` (`at`, `pose_own`), a
    /// script's animation laid over it as it shows (`acting::Shows`), as a
    /// humanoid's is: a droid's weld, a beast's sleep, and a weaponless
    /// hit's flinch. A knocked-down creature's `fall` is laid over all of
    /// them. The clips it was posed in and how far into each
    /// (seconds) go to `playing`, where its effects want them. Its hung
    /// head's `face` follows them.
    #[allow(clippy::too_many_arguments)]
    fn pose(
        &mut self,
        figure: &Figure,
        at: &Blended,
        (ms, held, armed): (f64, bool, bool),
        (odyssey_native, paired, acting): (bool, Option<&PairedClip>, Option<Acting>),
        fall: Option<Fall>,
        transforms: &mut impl Transforms,
        mut playing: Option<&mut Vec<(Arc<AnimationIr>, f32, f32)>>,
        face: Option<&crate::face::Face>,
        heard: &mut Vec<crate::clip_events::Heard>,
    ) {
        self.pose_own(figure, at, (ms, held, armed), transforms, heard);
        let own = self
            .shown
            .and_then(|(clip, at)| Some((self.clip(clip)?, at)));
        if let Some(face) = face {
            face.stand((ms, at.alive), transforms);
            if let Some((own, at)) = own {
                face.follow(own, (at, 1.0), transforms);
            }
        }
        if let (Some(playing), Some((own, at))) = (playing.as_deref_mut(), own) {
            playing.push((own.clip().clone(), at, 1.0));
        }
        let wield = figure.breath.wield;
        let [x, y, _] = at.state.velocity;
        let moving = (x * x + y * y).sqrt() >= STILL_SPEED;
        // Crouched and standing still, its legs kneel (`acting::CROUCH`),
        // eased down and up over `KNEEL_MS`. Crouched and moving, its
        // crouched walk is its own clip (`at`).
        let crouched = at.alive && crouches(&at.state);
        let step = self
            .kneel_ms
            .map_or(0.0, |was| ((ms - was) / KNEEL_MS).max(0.0)) as f32;
        self.kneel_ms = Some(ms);
        let wanted = if crouched && !moving { 1.0 } else { 0.0 };
        self.kneel = if !at.alive {
            0.0
        } else if wanted > self.kneel {
            (self.kneel + step).min(wanted)
        } else {
            (self.kneel - step).max(wanted)
        };
        if at.alive
            && self.kneel > 0.0
            && let Some((_, kneel)) = self.acted.iter().find(|(a, _)| *a == acting::CROUCH)
        {
            let share = self.kneel * self.kneel * (3.0 - 2.0 * self.kneel);
            kneel.pose_over(0.0, share, transforms);
        }
        let paired_is_force_cast = paired.is_some_and(|p| p.is_force_cast);
        let paired_layer = paired
            .filter(|_| odyssey_native && at.alive)
            .and_then(|paired| {
                let named = |(_, clip): &&(u16, Animator)| {
                    clip.clip().name.eq_ignore_ascii_case(&paired.name)
                };
                let clip = &self.acted.iter().find(named)?.1;
                let transition = clip.transition().min(MAX_EXCHANGE_TRANSITION_S);
                let weight =
                    one_shot_weight(clip.length(), transition, paired.seconds, paired.ends);
                Some((clip, paired.seconds, weight))
            });
        let suppress_shows = paired_layer.is_some()
            && (paired_is_force_cast
                || acting.is_some_and(|a| a.origin == sim::combat::idle::ActingOrigin::Combat));
        let attack = paired_layer
            .is_none()
            .then(|| {
                self.attack
                    .shown(&self.acted, ms, (wield, moving || crouched))
                    .filter(|_| at.alive)
            })
            .flatten();
        let flinch = self
            .flinch
            .shown(&self.acted, ms, wield)
            .filter(|_| at.alive);
        let throw = self.throw.shown(&self.acted, ms);
        let shows_iter = (!suppress_shows)
            .then(|| self.shows.shown(&self.acted, ms, (wield, None)))
            .into_iter()
            .flatten();
        for (clip, seconds, weight) in shows_iter
            .chain(paired_layer)
            .chain(attack)
            .chain(flinch)
            .chain(throw)
            .chain(
                fall.and_then(|fall| fall.layers(&self.acted))
                    .into_iter()
                    .flatten(),
            )
        {
            clip.pose_over(seconds, weight, transforms);
            if let Some(face) = face {
                face.follow(clip, (seconds, weight), transforms);
            }
            if let Some(playing) = playing.as_deref_mut() {
                playing.push((clip.clip().clone(), seconds, weight));
            }
        }
    }

    /// Poses the body in its own clip at `ms` (`at`); a clip that takes over
    /// from another fades in from where the other stopped over its
    /// transition time (`Animator::transition`), as KOTOR blends them.
    fn pose_own(
        &mut self,
        figure: &Figure,
        at: &Blended,
        (ms, held, armed): (f64, bool, bool),
        transforms: &mut impl Transforms,
        heard: &mut Vec<crate::clip_events::Heard>,
    ) {
        let prev = self.shown;
        let Some((clip, seconds)) = self.at(figure, at, (ms, held, armed)) else {
            return;
        };
        if let Some((old, old_at)) = prev.filter(|&(old, _)| old != clip) {
            self.fading = Some((old, old_at, ms));
        }
        self.shown = Some((clip, seconds));
        let Some(animator) = self.clip(clip) else {
            return;
        };
        let [vx, vy, _] = at.state.velocity;
        if at.alive
            && (vx * vx + vy * vy).sqrt() >= STILL_SPEED
            && Self::cycle_of(clip).is_some()
            && let Some((old, old_at)) = prev
            && old == clip
            && old_at != seconds
        {
            heard.extend(
                crate::model_fx::passed(animator.clip(), old_at, seconds)
                    .filter_map(crate::clip_events::Heard::of)
                    .filter(|event| *event == crate::clip_events::Heard::Footstep),
            );
        }
        let fade = self.fading.and_then(|(old, old_at, since)| {
            let toward = ((ms - since) as f32 / 1000.0) / animator.transition();
            let from = self.clip(old)?;
            (toward < 1.0).then_some((from, old_at, toward.max(0.0)))
        });
        match fade {
            Some((from, from_at, toward)) => {
                animator.pose_from(seconds, (from, from_at), toward, transforms);
            }
            None => animator.pose(seconds, transforms),
        }
        if fade.is_none() {
            self.fading = None;
        }
    }

    /// Whether the currently shown locomotion clip defines authored
    /// `snd_Footstep` events.
    fn has_step_events(&self) -> bool {
        self.shown
            .filter(|(clip, _)| Self::cycle_of(*clip).is_some())
            .and_then(|(clip, _)| self.clip(clip))
            .is_some_and(|animator| {
                animator.clip().events.iter().any(|(_, name)| {
                    crate::clip_events::Heard::of(name) == Some(crate::clip_events::Heard::Footstep)
                })
            })
    }

    /// Its clip `index`: one of its own (`PAUSE` to `GETUP`), a wield's
    /// ready stance (`READY_AT`), or its walk or run with a rifle
    /// (`RIFLE_AT`).
    fn clip(&self, index: usize) -> Option<&Animator> {
        let acted = |wanted: u16| {
            let (_, clip) = self.acted.iter().find(|(a, _)| *a == wanted)?;
            Some(clip)
        };
        if let Some(crouch) = index.checked_sub(CROUCH_AT) {
            return acted(acting::CROUCH + u16::try_from(crouch).ok()?);
        }
        if let Some(gait) = index.checked_sub(RIFLE_AT) {
            return acted(acting::RIFLE_GAIT + u16::try_from(gait).ok()?);
        }
        match index.checked_sub(READY_AT) {
            None => self.clips[index].as_ref(),
            Some(wield) => acted(acting::READY + u16::try_from(wield).ok()?),
        }
    }

    /// Which of its walk (0) and run (1) cycles clip `index` plays: its own
    /// walk or run, or the same with a rifle.
    fn cycle_of(index: usize) -> Option<usize> {
        match index {
            WALK | RUN => Some(index - WALK),
            _ => index.checked_sub(RIFLE_AT).filter(|gait| *gait < 2),
        }
    }

    /// How long its dying clip lasts (ms).
    fn die_ms(&self) -> Option<f64> {
        let die = self.clips[DIE].as_ref()?;
        Some(f64::from(die.length()) * 1000.0)
    }

    /// The clip shown and the one fading out, by name, and how much of each
    /// scripted clip shows over them at `ms` (by its wield number `wield`),
    /// for dumps.
    fn facts(&self, ms: f64, wield: u8) -> serde_json::Value {
        let name =
            |clip: Option<usize>| clip.and_then(|clip| Some(self.clip(clip)?.name().to_string()));
        let acted: Vec<_> = (self.shows.shown(&self.acted, ms, (wield, None)))
            .map(|(clip, _, weight)| (clip.clip().name.clone(), weight))
            .collect();
        serde_json::json!({
            "shown": name(self.shown.map(|shown| shown.0)),
            "acted": acted,
            "fading_from": name(self.fading.map(|fading| fading.0)),
            "attacks": self.attack.count,
            "flinches": self.flinch.count,
        })
    }

    /// The clip a creature plays at `ms` and how far into it (seconds):
    /// dead, its dying clip from its death to the end, then its dead clip
    /// looped (or the dying clip held); alive, standing, walking or running,
    /// looped on the clock, but while the world is held (`held`, S7) walking
    /// and running by the distance covered, a cycle a stride
    /// (`gait::by_stride`), as a humanoid's gait does; standing with its
    /// weapons readied (`armed`), its wield's ready stance where it has one.
    fn at(
        &mut self,
        figure: &Figure,
        at: &Blended,
        (ms, held, armed): (f64, bool, bool),
    ) -> Option<(usize, f32)> {
        let seconds = (self.cycled_ms).map_or(0.0, |was| ((ms - was) / 1000.0).clamp(0.0, 0.25));
        self.cycled_ms = Some(ms);
        let [x, y, _] = at.state.velocity;
        let speed = (x * x + y * y).sqrt();
        for (cycle, clip) in [WALK, RUN].into_iter().enumerate() {
            if let Some(length) = (self.clips[clip].as_ref()).map(Animator::length) {
                let by = crate::gait::by_stride(
                    speed * UNIT,
                    seconds as f32,
                    self.strides[cycle],
                    length,
                );
                self.cycles[cycle] = (self.cycles[cycle] + by).rem_euclid(length.max(1e-3));
            }
        }
        let length = |clip: usize| self.clip(clip).map(Animator::length);
        let looped = |clip: usize, since: f64| -> Option<(usize, f32)> {
            let seconds = ((ms - since) / 1000.0).max(0.0) as f32;
            Some((clip, seconds % length(clip)?))
        };
        if !at.alive {
            let since = figure.died.map_or(ms, |died| died as f64);
            let dying = ((ms - since) / 1000.0).max(0.0) as f32;
            return match (length(DIE), length(DEAD)) {
                (Some(die), _) if dying < die => Some((DIE, dying)),
                (Some(die), None) => Some((DIE, die)),
                (die, Some(_)) => looped(DEAD, since + f64::from(die.unwrap_or(0.0)) * 1000.0),
                (None, None) => None,
            };
        }
        // Up again (a revive, the fight's end): its get-up from the dead
        // clip, once.
        if let Some(rose) = figure.rose
            && let Some(getup) = length(GETUP)
        {
            let up = ((ms - rose as f64) / 1000.0).max(0.0) as f32;
            if up < getup {
                return Some((GETUP, up));
            }
        }
        let legs = at.state.legs.anim.name();
        let walking = legs.contains("WALK") || (speed < RUN_SPEED && !legs.contains("RUN"));
        let either = |first: usize, second: usize| {
            [first, second]
                .into_iter()
                .find(|&clip| self.clip(clip).is_some())
        };
        // Standing in a fight, a body that has a bound ready stance for its
        // wield holds it (`g<wield>r1`); models without one fall back to PAUSE.
        let ready = READY_AT + usize::from(figure.breath.wield);
        let clip = if speed < STILL_SPEED {
            match armed && at.fighter.is_some() {
                true => either(ready, PAUSE),
                false => either(PAUSE, PAUSE),
            }
        } else if walking {
            either(WALK, RUN)
        } else {
            either(RUN, WALK)
        };
        // Walking or running in a fight with a rifle readied, a body that is
        // not a creature model holds the rifle up (`walkrf`, `runrf`), as
        // KOTOR's walk and run with a rifle do.
        let rifle = armed
            && at.fighter.is_some()
            && !self.creature
            && figure.breath.wield == acting::RIFLE_WIELD;
        // Crouched and moving, a body with a crouched walk of its own walks
        // with it (`acting::CROUCH`), in a fight or not.
        let crouched = crouches(&at.state);
        let clip = clip.map(|clip| {
            match clip {
                WALK | RUN if crouched => {
                    Some(CROUCH_AT + 1).filter(|&low| self.clip(low).is_some())
                }
                _ => None,
            }
            .or(match clip {
                WALK | RUN if rifle => {
                    Some(RIFLE_AT + clip - WALK).filter(|&held_up| self.clip(held_up).is_some())
                }
                _ => None,
            })
            .unwrap_or(clip)
        });
        let clip = clip.or(either(PAUSE, PAUSE))?;
        match Self::cycle_of(clip) {
            Some(cycle) if held => Some((clip, self.cycles[cycle])),
            _ => looped(clip, 0.0),
        }
    }
}

/// The models of `cell` by index: each one's root and node entities.
pub fn model_index<F: bevy::ecs::query::QueryFilter>(
    models: &Query<(Entity, &SceneModel), F>,
    cell: crate::scene::RenderCell,
    count: usize,
) -> Vec<Option<(Entity, Vec<Entity>)>> {
    let mut index = vec![None; count];
    for (entity, model) in models {
        if model.cell == cell
            && let Some(slot) = index.get_mut(model.index)
        {
            *slot = Some((entity, model.nodes.clone()));
        }
    }
    index
}

/// Regression check for ported KOTOR 1 armor models whose `q_bones`
/// (`skin.inverse_binds`) bind orientation on `rfoot_g`/`lfoot_g` differs
/// from `nodes[foot].world`: `Retargeter` uses the skinned bind orientation
/// so ankles never twist by a phantom rest offset during JA poses.
pub fn ported_armor_ankle_bind_probe() {
    use asset_ja::rig::{Options, Retargeter};
    use asset_odyssey::model::ModelIr;
    use fmt_ja::ghoul2::{Bone, Gla};
    use fmt_odyssey::mdl::{Face, Mesh, Model, Node, Skin};

    let bone = |name: &str, parent: i32, pos_m: [f32; 3]| -> Bone {
        let p = pos_m.map(|v| v / asset_ja::UNIT);
        Bone {
            name: name.into(),
            flags: 0,
            parent,
            base_pose: [
                [1.0, 0.0, 0.0, p[0]],
                [0.0, 1.0, 0.0, p[1]],
                [0.0, 0.0, 1.0, p[2]],
            ],
            base_pose_inverse: [
                [1.0, 0.0, 0.0, -p[0]],
                [0.0, 1.0, 0.0, -p[1]],
                [0.0, 0.0, 1.0, -p[2]],
            ],
            children: Vec::new(),
        }
    };
    let gla = Gla {
        name: "test_ja".into(),
        scale: 1.0,
        bones: vec![
            bone("pelvis", -1, [0.0, 0.0, 1.0]),
            bone("rfemurYZ", 0, [-0.1, 0.0, 0.95]),
            bone("rtibia", 1, [-0.1, 0.0, 0.5]),
            bone("rtalus", 2, [-0.1, 0.0, 0.1]),
            bone("lfemurYZ", 0, [0.1, 0.0, 0.95]),
            bone("ltibia", 4, [0.1, 0.0, 0.5]),
            bone("ltalus", 5, [0.1, 0.0, 0.1]),
        ],
        frame_count: 1,
        frames: vec![0; 7],
        pool: vec![[0x8000; 7]],
    };
    let empty_node = |name: &str, pos: [f32; 3], orient: [f32; 4], children: Vec<Node>| Node {
        flags: 0,
        number: 0,
        name: name.into(),
        position: pos,
        orientation: orient,
        controllers: Vec::new(),
        light: None,
        reference: None,
        emitter: None,
        mesh: None,
        children,
        animated: false,
    };
    // `rfoot_g` node has +90° Z orientation in node hierarchy, while the
    // ported armor mesh's `q_bones` has identity bind rotation at [0.1, 0, 0.1].
    let q90 = [
        std::f32::consts::FRAC_1_SQRT_2,
        0.0,
        0.0,
        std::f32::consts::FRAC_1_SQRT_2,
    ];
    let rfoot = empty_node("rfoot_g", [0.0, 0.0, -0.4], q90, Vec::new());
    let lfoot = empty_node("lfoot_g", [0.0, 0.0, -0.4], q90, Vec::new());
    let rshin = empty_node(
        "rshin_g",
        [0.0, 0.0, -0.45],
        [1.0, 0.0, 0.0, 0.0],
        vec![rfoot],
    );
    let lshin = empty_node(
        "lshin_g",
        [0.0, 0.0, -0.45],
        [1.0, 0.0, 0.0, 0.0],
        vec![lfoot],
    );
    let rthigh = empty_node(
        "rthigh_g",
        [0.1, 0.0, -0.05],
        [1.0, 0.0, 0.0, 0.0],
        vec![rshin],
    );
    let lthigh = empty_node(
        "lthigh_g",
        [-0.1, 0.0, -0.05],
        [1.0, 0.0, 0.0, 0.0],
        vec![lshin],
    );
    let pelvis = empty_node(
        "pelvis_g",
        [0.0, 0.0, 1.0],
        [1.0, 0.0, 0.0, 0.0],
        vec![rthigh, lthigh],
    );
    // Skinned mesh with bone_map matching the 7 nodes in DFS order:
    // 0: root(mesh), 1: pelvis_g, 2: rthigh_g, 3: rshin_g, 4: rfoot_g, 5: lthigh_g, 6: lshin_g, 7: lfoot_g
    let skin = Skin {
        bone_map: vec![-1.0, -1.0, -1.0, -1.0, 0.0, -1.0, -1.0, 1.0],
        q_bones: vec![[1.0, 0.0, 0.0, 0.0]; 8],
        t_bones: vec![[0.0; 3]; 8],
        weights: vec![
            [1.0, 0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
        ],
        bones: vec![[0.0; 4]; 3],
    };
    let mesh = Mesh {
        bounds: [-0.2, -0.2, 0.0, 0.2, 0.2, 1.0],
        textures: ["tex".into(), "".into(), "".into(), "".into()],
        diffuse: [1.0; 3],
        ambient: [1.0; 3],
        transparency_hint: 0,
        render: true,
        shadow: false,
        lightmapped: false,
        background: false,
        beaming: false,
        rotate_texture: false,
        animate_uv: None,
        positions: vec![[0.1, 0.0, 0.1], [0.1, 0.1, 0.1], [-0.1, 0.1, 0.1]],
        normals: vec![[0.0, 0.0, 1.0]; 3],
        uv1: vec![[0.0; 2]; 3],
        uv2: Vec::new(),
        faces: vec![Face {
            normal: [0.0, 0.0, 1.0],
            distance: 0.0,
            material: 0,
            adjacent: [u16::MAX; 3],
            vertices: [0, 1, 2],
        }],
        indices: vec![0, 1, 2],
        skin: Some(skin),
        dangly: None,
        aabb: None,
        saber: false,
    };
    let mut root = empty_node("armor", [0.0; 3], [1.0, 0.0, 0.0, 0.0], vec![pelvis]);
    root.mesh = Some(mesh);
    let ir = ModelIr::from_model(&Model {
        name: "armor".into(),
        classification: 0,
        subclassification: 0,
        affected_by_fog: false,
        supermodel: None,
        bounding_box: [0.0; 6],
        radius: 1.0,
        animation_scale: 1.0,
        root,
        animations: Vec::new(),
    });
    let retargeter = Retargeter::new(&ir, &gla, &Options::default());
    let locals = vec![(Quat::IDENTITY, Vec3::ZERO); gla.bones.len()];
    let posed = retargeter.pose(
        &locals,
        Vec3::ZERO,
        (&[], &[], &[]),
        (&mut Default::default(), 0.0),
        0.0,
    );
    let rfoot_idx = ir.node_index("rfoot_g").expect("rfoot_g");
    let mut globals: Vec<Quat> = ir
        .nodes
        .iter()
        .map(|n| Quat::from_xyzw(n.rotation[0], n.rotation[1], n.rotation[2], n.rotation[3]))
        .collect();
    for (idx, rot) in posed.rotations {
        let p_rot = ir.nodes[idx].parent.map_or(Quat::IDENTITY, |p| globals[p]);
        globals[idx] = (p_rot * rot).normalize();
    }
    let skin_ir = ir.meshes[0].skin.as_ref().expect("skin");
    let bind = &skin_ir.inverse_binds[0];
    let bind_q = Quat::from_mat3(&Mat3::from_cols(
        Vec3::new(bind[0][0], bind[1][0], bind[2][0]),
        Vec3::new(bind[0][1], bind[1][1], bind[2][1]),
        Vec3::new(bind[0][2], bind[1][2], bind[2][2]),
    ));
    let net_foot = (globals[rfoot_idx] * bind_q).normalize();
    let twist_deg = net_foot.angle_between(Quat::IDENTITY).to_degrees();
    assert!(
        twist_deg < 1.0,
        "ported armor foot net rotation should have <1° twist in neutral stand, got {twist_deg}°"
    );
}

/// JA's `_humanoid.gla` splays both legs ~15° outward in base pose so standing
/// and combat clips roll `ltalus`/`rtalus` back by ±15° to plant Kyle's soles
/// flat. `Retargeter` must align KOTOR's flat rest feet onto that base-pose
/// splay first so un-splaying into a stance keeps `lfoot_g`/`rfoot_g` level
/// instead of rolling them ~15° outward onto their edges.
pub fn ja_splayed_base_pose_feet_probe() {
    use asset_ja::rig::{Options, Retargeter};
    use asset_odyssey::model::ModelIr;
    use fmt_ja::ghoul2::{Bone, Gla};
    use fmt_odyssey::mdl::{Model, Node};

    let splay_deg = 15.0_f32;
    let splay = splay_deg.to_radians();
    let shin_len = 0.40_f32;
    let dx = shin_len * splay.sin();
    let dz = shin_len * splay.cos();

    let bone = |name: &str, parent: i32, pos_m: [f32; 3]| -> Bone {
        let p = pos_m.map(|v| v / asset_ja::UNIT);
        Bone {
            name: name.into(),
            flags: 0,
            parent,
            base_pose: [
                [1.0, 0.0, 0.0, p[0]],
                [0.0, 1.0, 0.0, p[1]],
                [0.0, 0.0, 1.0, p[2]],
            ],
            base_pose_inverse: [
                [1.0, 0.0, 0.0, -p[0]],
                [0.0, 1.0, 0.0, -p[1]],
                [0.0, 0.0, 1.0, -p[2]],
            ],
            children: Vec::new(),
        }
    };
    let gla = Gla {
        name: "splayed_ja".into(),
        scale: 1.0,
        bones: vec![
            bone("pelvis", -1, [0.0, 0.0, 1.0]),
            bone("rfemurYZ", 0, [-0.10, 0.0, 0.95]),
            bone("rtibia", 1, [-0.15, 0.0, 0.50]),
            bone("rtalus", 2, [-0.15 - dx, 0.0, 0.50 - dz]),
            bone("lfemurYZ", 0, [0.10, 0.0, 0.95]),
            bone("ltibia", 4, [0.15, 0.0, 0.50]),
            bone("ltalus", 5, [0.15 + dx, 0.0, 0.50 - dz]),
        ],
        frame_count: 1,
        frames: vec![0; 7],
        pool: vec![[0x8000; 7]],
    };
    let empty_node = |name: &str, pos: [f32; 3], children: Vec<Node>| Node {
        flags: 0,
        number: 0,
        name: name.into(),
        position: pos,
        orientation: [1.0, 0.0, 0.0, 0.0],
        controllers: Vec::new(),
        light: None,
        reference: None,
        emitter: None,
        mesh: None,
        children,
        animated: false,
    };
    let rfoot = empty_node("rfoot_g", [0.0, 0.0, -0.40], Vec::new());
    let lfoot = empty_node("lfoot_g", [0.0, 0.0, -0.40], Vec::new());
    let rshin = empty_node("rshin_g", [0.0, 0.0, -0.45], vec![rfoot]);
    let lshin = empty_node("lshin_g", [0.0, 0.0, -0.45], vec![lfoot]);
    let rthigh = empty_node("rthigh_g", [0.10, 0.0, -0.05], vec![rshin]);
    let lthigh = empty_node("lthigh_g", [-0.10, 0.0, -0.05], vec![lshin]);
    let pelvis = empty_node("pelvis_g", [0.0, 0.0, 1.0], vec![rthigh, lthigh]);
    let root = empty_node("body", [0.0; 3], vec![pelvis]);
    let ir = ModelIr::from_model(&Model {
        name: "body".into(),
        classification: 0,
        subclassification: 0,
        affected_by_fog: false,
        supermodel: None,
        bounding_box: [0.0; 6],
        radius: 1.0,
        animation_scale: 1.0,
        root,
        animations: Vec::new(),
    });

    // Un-splay both JA legs back to vertical (as JA standing/combat stances do):
    // rtibia/rtalus had base up (+sin, 0, +cos) so rotating by -splay about Y brings it to +Z;
    // ltibia/ltalus had base up (-sin, 0, +cos) so rotating by +splay about Y brings it to +Z.
    let un_splay_r = Quat::from_rotation_y(-splay);
    let un_splay_l = Quat::from_rotation_y(splay);
    let locals = vec![
        (Quat::IDENTITY, Vec3::ZERO), // pelvis
        (Quat::IDENTITY, Vec3::ZERO), // rfemurYZ
        (un_splay_r, Vec3::ZERO),     // rtibia
        (Quat::IDENTITY, Vec3::ZERO), // rtalus (inherits rtibia's un-splay)
        (Quat::IDENTITY, Vec3::ZERO), // lfemurYZ
        (un_splay_l, Vec3::ZERO),     // ltibia
        (Quat::IDENTITY, Vec3::ZERO), // ltalus (inherits ltibia's un-splay)
    ];

    let retargeter = Retargeter::new(&ir, &gla, &Options::default());
    let posed = retargeter.pose(
        &locals,
        Vec3::ZERO,
        (&[], &[], &[]),
        (&mut Default::default(), 0.0),
        0.0,
    );
    let mut globals: Vec<Quat> = ir
        .nodes
        .iter()
        .map(|n| Quat::from_xyzw(n.rotation[0], n.rotation[1], n.rotation[2], n.rotation[3]))
        .collect();
    for (idx, rot) in posed.rotations {
        let p_rot = ir.nodes[idx].parent.map_or(Quat::IDENTITY, |p| globals[p]);
        globals[idx] = (p_rot * rot).normalize();
    }
    for name in ["rfoot_g", "lfoot_g"] {
        let idx = ir.node_index(name).expect(name);
        let sole_up = globals[idx] * Vec3::Z;
        let tilt_deg = sole_up.z.clamp(-1.0, 1.0).acos().to_degrees();
        assert!(
            tilt_deg < 1.0,
            "{name} sole should stay level when JA un-splays a {splay_deg}° base pose, got {tilt_deg:.2}° (up={sole_up:?})"
        );
    }
}

#[cfg(feature = "probes")]
pub(crate) fn death_pose_overrides_horrified_hold_probe() -> Result<String, String> {
    use sim::combat::force::HoldKind;
    use sim::combat::idle::Acting;
    use sim::script::effects::Hold;

    let mut fighter = sim::combat::Fighter::fresh(10, 0);
    if !fighter.force.hold(1000, 10_000, HoldKind::Story) {
        return Err("failed to apply story hold".into());
    }
    fighter.force.hold = Hold::Fear;
    fighter.acting = Some(Acting {
        animation: ANIM_LOOPING_DEAD3,
        since: 1200,
        ms: u32::MAX,
        origin: Default::default(),
    });
    let shown = drawn_acting(&fighter, false, 1500.0, false).map(|a| a.animation);
    sim::probe::check(
        shown == Some(ANIM_LOOPING_DEAD3),
        format!("shown={shown:?}"),
    )
}
