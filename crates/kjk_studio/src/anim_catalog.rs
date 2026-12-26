//! Human-readable animation catalog, natural-language search, curated action
//! showcase reels, and optional Jedi Academy (`[JA]`) retargeted clip support
//! for `kjk-studio` Character Preview Mode.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use asset_ja::rig::MoveStyle;
use asset_odyssey::anim::AnimationIr;
use asset_odyssey::model::ModelIr;
use fmt_ja::animation_cfg::AnimationConfig;
use fmt_ja::ghoul2::{Gla, Glm};
use fmt_odyssey::ResType;
use fmt_odyssey::twoda::TwoDa;
use vfs::Game;
use vfs::resolver::Resolver;

/// Kyle's body GLM provides `_humanoid.gla`, `animation.cfg`, and sole height
/// for retargeting Jedi Academy combat and movement animations onto KOTOR/MHR
/// skeletons.
const JA_HUMANOID_GLM: &str = "models/players/kyle/model.glm";

/// High-level animation filter category shown as UI chips.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub(crate) enum AnimCategory {
    #[default]
    All,
    Locomotion,
    SaberMelee,
    Blaster,
    Force,
    DodgeHit,
    Idle,
    EmoteTalk,
    Interact,
    JediAcademy,
}

impl AnimCategory {
    /// Short chip labels shown in the Animation browser filter bar.
    pub(crate) const UI_TABS: &'static [AnimCategory] = &[
        AnimCategory::All,
        AnimCategory::Locomotion,
        AnimCategory::SaberMelee,
        AnimCategory::Blaster,
        AnimCategory::Force,
        AnimCategory::DodgeHit,
        AnimCategory::Idle,
        AnimCategory::EmoteTalk,
        AnimCategory::Interact,
    ];

    pub(crate) fn chip_label(self) -> &'static str {
        match self {
            AnimCategory::All => "All",
            AnimCategory::Locomotion => "Move",
            AnimCategory::SaberMelee => "Saber",
            AnimCategory::Blaster => "Blaster",
            AnimCategory::Force => "Force",
            AnimCategory::DodgeHit => "Dodge/Hit",
            AnimCategory::Idle => "Idle",
            AnimCategory::EmoteTalk => "Emote",
            AnimCategory::Interact => "Interact",
            AnimCategory::JediAcademy => "JA",
        }
    }

    pub(crate) fn display_name(self) -> &'static str {
        match self {
            AnimCategory::All => "All Animations",
            AnimCategory::Locomotion => "Locomotion & Acrobatics",
            AnimCategory::SaberMelee => "Lightsaber & Melee",
            AnimCategory::Blaster => "Blaster & Ranged",
            AnimCategory::Force => "Force Powers",
            AnimCategory::DodgeHit => "Dodge, Hit & Death",
            AnimCategory::Idle => "Idle & Stances",
            AnimCategory::EmoteTalk => "Emotes & Dialogue",
            AnimCategory::Interact => "Interactions",
            AnimCategory::JediAcademy => "Jedi Academy Retargeted",
        }
    }
}

/// Where a clip comes from when played in Character Studio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ClipSource {
    /// Bind/rest pose (removes active animators and restores node rest pose).
    Rest,
    /// Native KOTOR / TSL supermodel clip resolved from the body's `.mdl` chain.
    Kotor,
    /// Jedi Academy `animation.cfg` sequence retargeted onto the body skeleton.
    JediAcademy,
}

impl ClipSource {
    pub(crate) fn badge(self) -> &'static str {
        match self {
            ClipSource::Rest => "POSE",
            ClipSource::Kotor => "KOTOR",
            ClipSource::JediAcademy => "JA",
        }
    }
}

/// How a curated JA clip is baked before retargeting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum JaBakeMode {
    /// Play a single `animation.cfg` sequence cleanly.
    Sequence(&'static str),
    /// Chain multiple JA sequences (`Start -> Attack -> Return` or multi-hit
    /// combo) using JA's canonical `blend_ms` transitions.
    Chain(&'static [&'static str]),
}

/// Finger grip preset held during a JA clip (sourced from a KOTOR ready clip).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum JaFingerGrip {
    Relaxed,
    SingleSaber,
    StaffSaber,
    DualSabers,
}

impl JaFingerGrip {
    fn kotor_pose_clip(self) -> &'static str {
        match self {
            JaFingerGrip::Relaxed => "pause1",
            JaFingerGrip::SingleSaber => "g2r1",
            JaFingerGrip::StaffSaber => "g3r1",
            JaFingerGrip::DualSabers => "g4r1",
        }
    }
}

/// Static definition of a curated Jedi Academy combat / movement clip.
#[derive(Debug, Clone, Copy)]
pub(crate) struct JaClipDef {
    pub(crate) id: &'static str,
    pub(crate) title: &'static str,
    pub(crate) category: AnimCategory,
    pub(crate) weapon_tag: Option<&'static str>,
    pub(crate) keywords: &'static str,
    pub(crate) approx_length_s: f32,
    pub(crate) is_loop: bool,
    pub(crate) mode: JaBakeMode,
    pub(crate) grip: JaFingerGrip,
}

/// Curated Jedi Academy combat & athletic locomotion clips retargeted onto
/// KOTOR / MHR skeletons when a local Jedi Academy install is detected.
pub(crate) const CURATED_JA_CLIPS: &[JaClipDef] = &[
    // Locomotion & Strafing
    JaClipDef {
        id: "BOTH_RUN1",
        title: "Run Forward (JA)",
        category: AnimCategory::Locomotion,
        weapon_tag: None,
        keywords: "run sprint jog forward locomotion move athletic ja",
        approx_length_s: 0.70,
        is_loop: true,
        mode: JaBakeMode::Sequence("BOTH_RUN1"),
        grip: JaFingerGrip::Relaxed,
    },
    JaClipDef {
        id: "BOTH_RUN2",
        title: "Run — Single Saber (JA)",
        category: AnimCategory::Locomotion,
        weapon_tag: Some("Single Saber"),
        keywords: "run sprint lightsaber saber single blade combat move ja",
        approx_length_s: 0.70,
        is_loop: true,
        mode: JaBakeMode::Sequence("BOTH_RUN2"),
        grip: JaFingerGrip::SingleSaber,
    },
    JaClipDef {
        id: "BOTH_RUNBACK1",
        title: "Run Backward (JA)",
        category: AnimCategory::Locomotion,
        weapon_tag: None,
        keywords: "run backpedal backward retreat locomotion move ja",
        approx_length_s: 0.75,
        is_loop: true,
        mode: JaBakeMode::Sequence("BOTH_RUNBACK1"),
        grip: JaFingerGrip::Relaxed,
    },
    JaClipDef {
        id: "BOTH_RUNSTRAFE_LEFT1",
        title: "Strafe Left — Run (JA)",
        category: AnimCategory::Locomotion,
        weapon_tag: Some("Single Saber"),
        keywords: "strafe left sideways lateral run evade circle locomotion ja",
        approx_length_s: 0.65,
        is_loop: true,
        mode: JaBakeMode::Sequence("BOTH_RUNSTRAFE_LEFT1"),
        grip: JaFingerGrip::SingleSaber,
    },
    JaClipDef {
        id: "BOTH_RUNSTRAFE_RIGHT1",
        title: "Strafe Right — Run (JA)",
        category: AnimCategory::Locomotion,
        weapon_tag: Some("Single Saber"),
        keywords: "strafe right sideways lateral run evade circle locomotion ja",
        approx_length_s: 0.65,
        is_loop: true,
        mode: JaBakeMode::Sequence("BOTH_RUNSTRAFE_RIGHT1"),
        grip: JaFingerGrip::SingleSaber,
    },
    JaClipDef {
        id: "BOTH_STRAFE_LEFT1",
        title: "Strafe Left — Walk (JA)",
        category: AnimCategory::Locomotion,
        weapon_tag: None,
        keywords: "strafe left sideways lateral walk sidestep locomotion ja",
        approx_length_s: 1.30,
        is_loop: true,
        mode: JaBakeMode::Sequence("BOTH_STRAFE_LEFT1"),
        grip: JaFingerGrip::Relaxed,
    },
    JaClipDef {
        id: "BOTH_STRAFE_RIGHT1",
        title: "Strafe Right — Walk (JA)",
        category: AnimCategory::Locomotion,
        weapon_tag: None,
        keywords: "strafe right sideways lateral walk sidestep locomotion ja",
        approx_length_s: 1.30,
        is_loop: true,
        mode: JaBakeMode::Sequence("BOTH_STRAFE_RIGHT1"),
        grip: JaFingerGrip::Relaxed,
    },
    JaClipDef {
        id: "BOTH_WALK1",
        title: "Walk Forward (JA)",
        category: AnimCategory::Locomotion,
        weapon_tag: None,
        keywords: "walk stride stroll locomotion move ja",
        approx_length_s: 0.90,
        is_loop: true,
        mode: JaBakeMode::Sequence("BOTH_WALK1"),
        grip: JaFingerGrip::Relaxed,
    },
    JaClipDef {
        id: "BOTH_WALK2",
        title: "Walk — Single Saber (JA)",
        category: AnimCategory::Locomotion,
        weapon_tag: Some("Single Saber"),
        keywords: "walk lightsaber saber single combat stalk move ja",
        approx_length_s: 0.90,
        is_loop: true,
        mode: JaBakeMode::Sequence("BOTH_WALK2"),
        grip: JaFingerGrip::SingleSaber,
    },
    JaClipDef {
        id: "BOTH_CROUCH1WALK",
        title: "Crouch Walk / Sneak (JA)",
        category: AnimCategory::Locomotion,
        weapon_tag: None,
        keywords: "crouch sneak stealth duck walk low locomotion ja",
        approx_length_s: 0.85,
        is_loop: true,
        mode: JaBakeMode::Sequence("BOTH_CROUCH1WALK"),
        grip: JaFingerGrip::Relaxed,
    },
    JaClipDef {
        id: "BOTH_ROLL_F",
        title: "Combat Roll Forward (JA)",
        category: AnimCategory::Locomotion,
        weapon_tag: None,
        keywords: "roll dive tumble forward dodge acrobatics evade ja",
        approx_length_s: 0.85,
        is_loop: false,
        mode: JaBakeMode::Sequence("BOTH_ROLL_F"),
        grip: JaFingerGrip::SingleSaber,
    },
    JaClipDef {
        id: "BOTH_ROLL_L",
        title: "Combat Roll Left / Evade (JA)",
        category: AnimCategory::Locomotion,
        weapon_tag: None,
        keywords: "roll left strafe dodge evade sideways acrobatics ja",
        approx_length_s: 0.85,
        is_loop: false,
        mode: JaBakeMode::Sequence("BOTH_ROLL_L"),
        grip: JaFingerGrip::SingleSaber,
    },
    JaClipDef {
        id: "BOTH_ROLL_R",
        title: "Combat Roll Right / Evade (JA)",
        category: AnimCategory::Locomotion,
        weapon_tag: None,
        keywords: "roll right strafe dodge evade sideways acrobatics ja",
        approx_length_s: 0.85,
        is_loop: false,
        mode: JaBakeMode::Sequence("BOTH_ROLL_R"),
        grip: JaFingerGrip::SingleSaber,
    },
    JaClipDef {
        id: "BOTH_FLIP_F",
        title: "Front Force Flip (JA)",
        category: AnimCategory::Locomotion,
        weapon_tag: None,
        keywords: "flip somersault jump force acrobatics aerial forward ja",
        approx_length_s: 0.90,
        is_loop: false,
        mode: JaBakeMode::Sequence("BOTH_FLIP_F"),
        grip: JaFingerGrip::SingleSaber,
    },
    JaClipDef {
        id: "BOTH_FLIP_B",
        title: "Backflip (JA)",
        category: AnimCategory::Locomotion,
        weapon_tag: None,
        keywords: "backflip flip jump evade dodge acrobatics aerial ja",
        approx_length_s: 0.90,
        is_loop: false,
        mode: JaBakeMode::Sequence("BOTH_FLIP_B"),
        grip: JaFingerGrip::SingleSaber,
    },
    JaClipDef {
        id: "BOTH_ARIAL_LEFT",
        title: "Aerial Cartwheel Left (JA)",
        category: AnimCategory::Locomotion,
        weapon_tag: None,
        keywords: "cartwheel aerial flip left strafe evade acrobatics ja",
        approx_length_s: 0.95,
        is_loop: false,
        mode: JaBakeMode::Sequence("BOTH_ARIAL_LEFT"),
        grip: JaFingerGrip::SingleSaber,
    },
    JaClipDef {
        id: "BOTH_ARIAL_RIGHT",
        title: "Aerial Cartwheel Right (JA)",
        category: AnimCategory::Locomotion,
        weapon_tag: None,
        keywords: "cartwheel aerial flip right strafe evade acrobatics ja",
        approx_length_s: 0.95,
        is_loop: false,
        mode: JaBakeMode::Sequence("BOTH_ARIAL_RIGHT"),
        grip: JaFingerGrip::SingleSaber,
    },
    JaClipDef {
        id: "BOTH_JUMP1",
        title: "Jump Launch (JA)",
        category: AnimCategory::Locomotion,
        weapon_tag: None,
        keywords: "jump leap hop vertical air locomotion ja",
        approx_length_s: 0.60,
        is_loop: false,
        mode: JaBakeMode::Sequence("BOTH_JUMP1"),
        grip: JaFingerGrip::Relaxed,
    },
    // Lightsaber Draws, Stances, Slashes, Overhead, Thrusts & Stabs
    JaClipDef {
        id: "BOTH_STAND1TO2",
        title: "Draw Lightsaber — Ready (JA)",
        category: AnimCategory::SaberMelee,
        weapon_tag: Some("Single Saber"),
        keywords: "draw unsheathe ignite lightsaber saber single blade ready ja",
        approx_length_s: 0.65,
        is_loop: false,
        mode: JaBakeMode::Sequence("BOTH_STAND1TO2"),
        grip: JaFingerGrip::SingleSaber,
    },
    JaClipDef {
        id: "BOTH_STAND2",
        title: "Lightsaber Stance — Medium (JA)",
        category: AnimCategory::Idle,
        weapon_tag: Some("Single Saber"),
        keywords: "stance ready idle guard lightsaber saber single blade medium ja",
        approx_length_s: 1.50,
        is_loop: true,
        mode: JaBakeMode::Sequence("BOTH_STAND2"),
        grip: JaFingerGrip::SingleSaber,
    },
    JaClipDef {
        id: "BOTH_SABERFAST_STANCE",
        title: "Lightsaber Stance — Fast (JA)",
        category: AnimCategory::Idle,
        weapon_tag: Some("Single Saber"),
        keywords: "stance ready guard lightsaber saber fast blue style ja",
        approx_length_s: 1.40,
        is_loop: true,
        mode: JaBakeMode::Sequence("BOTH_SABERFAST_STANCE"),
        grip: JaFingerGrip::SingleSaber,
    },
    JaClipDef {
        id: "BOTH_SABERSLOW_STANCE",
        title: "Lightsaber Stance — Heavy (JA)",
        category: AnimCategory::Idle,
        weapon_tag: Some("Single Saber"),
        keywords: "stance ready guard lightsaber saber heavy strong red style ja",
        approx_length_s: 1.40,
        is_loop: true,
        mode: JaBakeMode::Sequence("BOTH_SABERSLOW_STANCE"),
        grip: JaFingerGrip::SingleSaber,
    },
    JaClipDef {
        id: "BOTH_SABERDUAL_STANCE",
        title: "Dual Sabers Stance (JA)",
        category: AnimCategory::Idle,
        weapon_tag: Some("Dual Sabers"),
        keywords: "stance ready guard lightsaber dual twin blades ja",
        approx_length_s: 1.40,
        is_loop: true,
        mode: JaBakeMode::Sequence("BOTH_SABERDUAL_STANCE"),
        grip: JaFingerGrip::DualSabers,
    },
    JaClipDef {
        id: "BOTH_SABERSTAFF_STANCE",
        title: "Saberstaff Stance (JA)",
        category: AnimCategory::Idle,
        weapon_tag: Some("Saberstaff"),
        keywords: "stance ready guard lightsaber staff double bladed ja",
        approx_length_s: 1.40,
        is_loop: true,
        mode: JaBakeMode::Sequence("BOTH_SABERSTAFF_STANCE"),
        grip: JaFingerGrip::StaffSaber,
    },
    JaClipDef {
        id: "BOTH_A1_T__B_",
        title: "Overhead Slash — Fast Single Blade (JA)",
        category: AnimCategory::SaberMelee,
        weapon_tag: Some("Single Saber"),
        keywords: "overhead vertical slash chop strike swing fast lightsaber single blade ja",
        approx_length_s: 0.80,
        is_loop: false,
        mode: JaBakeMode::Chain(&["BOTH_S1_S1_T_", "BOTH_A1_T__B_", "BOTH_R1_B__S1"]),
        grip: JaFingerGrip::SingleSaber,
    },
    JaClipDef {
        id: "BOTH_A2_T__B_",
        title: "Overhead Cleave — Medium Single Blade (JA)",
        category: AnimCategory::SaberMelee,
        weapon_tag: Some("Single Saber"),
        keywords: "overhead vertical slash cleave chop swing medium lightsaber single blade ja",
        approx_length_s: 1.25,
        is_loop: false,
        mode: JaBakeMode::Chain(&["BOTH_S2_S1_T_", "BOTH_A2_T__B_", "BOTH_R2_B__S1"]),
        grip: JaFingerGrip::SingleSaber,
    },
    JaClipDef {
        id: "BOTH_A3_T__B_",
        title: "Heavy Overhead Smash — Strong Style (JA)",
        category: AnimCategory::SaberMelee,
        weapon_tag: Some("Single Saber"),
        keywords: "overhead heavy strong smash cleave vertical power slash lightsaber single blade red ja",
        approx_length_s: 2.25,
        is_loop: false,
        mode: JaBakeMode::Chain(&["BOTH_S3_S1_T_", "BOTH_A3_T__B_", "BOTH_R3_B__S1"]),
        grip: JaFingerGrip::SingleSaber,
    },
    JaClipDef {
        id: "BOTH_A2_TL_BR",
        title: "Diagonal Slash Left-to-Right (JA)",
        category: AnimCategory::SaberMelee,
        weapon_tag: Some("Single Saber"),
        keywords: "diagonal slash swing cut combo medium lightsaber single blade ja",
        approx_length_s: 1.30,
        is_loop: false,
        mode: JaBakeMode::Chain(&["BOTH_S2_S1_TL", "BOTH_A2_TL_BR", "BOTH_R2_BR_S1"]),
        grip: JaFingerGrip::SingleSaber,
    },
    JaClipDef {
        id: "BOTH_A2_TR_BL",
        title: "Diagonal Slash Right-to-Left (JA)",
        category: AnimCategory::SaberMelee,
        weapon_tag: Some("Single Saber"),
        keywords: "diagonal slash swing cut combo medium lightsaber single blade ja",
        approx_length_s: 1.10,
        is_loop: false,
        mode: JaBakeMode::Chain(&["BOTH_S2_S1_TR", "BOTH_A2_TR_BL", "BOTH_R2_BL_S1"]),
        grip: JaFingerGrip::SingleSaber,
    },
    JaClipDef {
        id: "JA_COMBO_MEDIUM",
        title: "Saber 2-Hit Cross Combo — Medium (JA)",
        category: AnimCategory::SaberMelee,
        weapon_tag: Some("Single Saber"),
        keywords: "combo slash duel chain swing cross cut medium lightsaber single blade ja",
        approx_length_s: 1.95,
        is_loop: false,
        mode: JaBakeMode::Chain(&[
            "BOTH_S2_S1_TL",
            "BOTH_A2_TL_BR",
            "BOTH_T2_BR_TR",
            "BOTH_A2_TR_BL",
            "BOTH_R2_BL_S1",
        ]),
        grip: JaFingerGrip::SingleSaber,
    },
    JaClipDef {
        id: "BOTH_A3_TL_BR",
        title: "Heavy Cleave Slash — Strong Style (JA)",
        category: AnimCategory::SaberMelee,
        weapon_tag: Some("Single Saber"),
        keywords: "heavy strong cleave power slash swing lightsaber single blade red ja",
        approx_length_s: 2.30,
        is_loop: false,
        mode: JaBakeMode::Chain(&["BOTH_S3_S1_TL", "BOTH_A3_TL_BR", "BOTH_R3_BR_S1"]),
        grip: JaFingerGrip::SingleSaber,
    },
    JaClipDef {
        id: "BOTH_PULL_IMPALE_STAB",
        title: "Forward Impale / Stab (JA)",
        category: AnimCategory::SaberMelee,
        weapon_tag: Some("Single Saber"),
        keywords: "stab impale thrust pierce lunge forward lightsaber single blade ja",
        approx_length_s: 1.55,
        is_loop: false,
        mode: JaBakeMode::Sequence("BOTH_PULL_IMPALE_STAB"),
        grip: JaFingerGrip::SingleSaber,
    },
    JaClipDef {
        id: "BOTH_ROLL_STAB",
        title: "Combat Roll into Stab (JA)",
        category: AnimCategory::SaberMelee,
        weapon_tag: Some("Single Saber"),
        keywords: "roll stab thrust lunge crouch pierce acrobatics lightsaber single blade ja",
        approx_length_s: 0.90,
        is_loop: false,
        mode: JaBakeMode::Sequence("BOTH_ROLL_STAB"),
        grip: JaFingerGrip::SingleSaber,
    },
    JaClipDef {
        id: "BOTH_LUNGE2_B__T_",
        title: "Rising Lunge Slash (JA)",
        category: AnimCategory::SaberMelee,
        weapon_tag: Some("Single Saber"),
        keywords: "lunge rising uppercut slash stab thrust forward lightsaber single blade ja",
        approx_length_s: 0.80,
        is_loop: false,
        mode: JaBakeMode::Sequence("BOTH_LUNGE2_B__T_"),
        grip: JaFingerGrip::SingleSaber,
    },
    JaClipDef {
        id: "BOTH_A2_STABBACK1",
        title: "Reverse Back Stab (JA)",
        category: AnimCategory::SaberMelee,
        weapon_tag: Some("Single Saber"),
        keywords: "stab backstab thrust reverse pierce lightsaber single blade ja",
        approx_length_s: 0.85,
        is_loop: false,
        mode: JaBakeMode::Sequence("BOTH_A2_STABBACK1"),
        grip: JaFingerGrip::SingleSaber,
    },
    JaClipDef {
        id: "BOTH_STABDOWN",
        title: "Downward Ground Stab (JA)",
        category: AnimCategory::SaberMelee,
        weapon_tag: Some("Single Saber"),
        keywords: "stab impale downward finisher ground pierce lightsaber single blade ja",
        approx_length_s: 1.00,
        is_loop: false,
        mode: JaBakeMode::Sequence("BOTH_STABDOWN"),
        grip: JaFingerGrip::SingleSaber,
    },
    JaClipDef {
        id: "BOTH_A1_SPECIAL",
        title: "Spinning Strike — Fast (JA)",
        category: AnimCategory::SaberMelee,
        weapon_tag: Some("Single Saber"),
        keywords: "spin special slash whirl combo lightsaber single blade ja",
        approx_length_s: 1.15,
        is_loop: false,
        mode: JaBakeMode::Sequence("BOTH_A1_SPECIAL"),
        grip: JaFingerGrip::SingleSaber,
    },
    JaClipDef {
        id: "BOTH_A2_SPECIAL",
        title: "Jumping Overhead Strike (JA)",
        category: AnimCategory::SaberMelee,
        weapon_tag: Some("Single Saber"),
        keywords: "jump overhead leap special smash slash lightsaber single blade ja",
        approx_length_s: 1.25,
        is_loop: false,
        mode: JaBakeMode::Sequence("BOTH_A2_SPECIAL"),
        grip: JaFingerGrip::SingleSaber,
    },
    JaClipDef {
        id: "BOTH_A3_SPECIAL",
        title: "Heavy Spinning Cleave (JA)",
        category: AnimCategory::SaberMelee,
        weapon_tag: Some("Single Saber"),
        keywords: "heavy spin special cleave smash overhead lightsaber single blade ja",
        approx_length_s: 1.35,
        is_loop: false,
        mode: JaBakeMode::Sequence("BOTH_A3_SPECIAL"),
        grip: JaFingerGrip::SingleSaber,
    },
    JaClipDef {
        id: "BOTH_BUTTERFLY_LEFT",
        title: "Butterfly Spin Slash (JA)",
        category: AnimCategory::SaberMelee,
        weapon_tag: Some("Dual Sabers"),
        keywords: "butterfly spin dual slash acrobatics whirlwind saber ja",
        approx_length_s: 1.10,
        is_loop: false,
        mode: JaBakeMode::Sequence("BOTH_BUTTERFLY_LEFT"),
        grip: JaFingerGrip::DualSabers,
    },
    JaClipDef {
        id: "BOTH_SPINATTACK",
        title: "360° Spin Attack (JA)",
        category: AnimCategory::SaberMelee,
        weapon_tag: Some("Saberstaff"),
        keywords: "spin 360 whirl staff dual slash sweep saber ja",
        approx_length_s: 1.15,
        is_loop: false,
        mode: JaBakeMode::Sequence("BOTH_SPINATTACK"),
        grip: JaFingerGrip::StaffSaber,
    },
    JaClipDef {
        id: "BOTH_JUMPFLIPSLASHDOWN1",
        title: "Aerial Flip Overhead Slash (JA)",
        category: AnimCategory::SaberMelee,
        weapon_tag: Some("Single Saber"),
        keywords: "jump flip aerial overhead slash slam acrobatics saber ja",
        approx_length_s: 1.15,
        is_loop: false,
        mode: JaBakeMode::Sequence("BOTH_JUMPFLIPSLASHDOWN1"),
        grip: JaFingerGrip::SingleSaber,
    },
    JaClipDef {
        id: "BOTH_SHOWOFF_MEDIUM",
        title: "Lightsaber Flourish / Spin (JA)",
        category: AnimCategory::SaberMelee,
        weapon_tag: Some("Single Saber"),
        keywords: "flourish spin twirl taunt showoff emote lightsaber single blade ja",
        approx_length_s: 1.60,
        is_loop: false,
        mode: JaBakeMode::Sequence("BOTH_SHOWOFF_MEDIUM"),
        grip: JaFingerGrip::SingleSaber,
    },
    JaClipDef {
        id: "BOTH_P1_S1_TL",
        title: "High-Left Saber Parry (JA)",
        category: AnimCategory::DodgeHit,
        weapon_tag: Some("Single Saber"),
        keywords: "parry block guard deflect clash lightsaber ja",
        approx_length_s: 0.65,
        is_loop: false,
        mode: JaBakeMode::Sequence("BOTH_P1_S1_TL"),
        grip: JaFingerGrip::SingleSaber,
    },
    JaClipDef {
        id: "BOTH_A7_KICK_F",
        title: "Front Martial Kick (JA)",
        category: AnimCategory::SaberMelee,
        weapon_tag: Some("Unarmed"),
        keywords: "kick martial arts melee unarmed strike leg ja",
        approx_length_s: 0.70,
        is_loop: false,
        mode: JaBakeMode::Sequence("BOTH_A7_KICK_F"),
        grip: JaFingerGrip::Relaxed,
    },
    JaClipDef {
        id: "BOTH_MELEE1",
        title: "Unarmed Punch / Jab (JA)",
        category: AnimCategory::SaberMelee,
        weapon_tag: Some("Unarmed"),
        keywords: "punch jab fist unarmed melee strike brawl ja",
        approx_length_s: 0.65,
        is_loop: false,
        mode: JaBakeMode::Sequence("BOTH_MELEE1"),
        grip: JaFingerGrip::Relaxed,
    },
    // Force Powers
    JaClipDef {
        id: "BOTH_FORCEPUSH",
        title: "Force Push (JA)",
        category: AnimCategory::Force,
        weapon_tag: Some("Force"),
        keywords: "force push cast blast wave telekinesis jedi ja",
        approx_length_s: 0.70,
        is_loop: false,
        mode: JaBakeMode::Sequence("BOTH_FORCEPUSH"),
        grip: JaFingerGrip::Relaxed,
    },
    JaClipDef {
        id: "BOTH_FORCEPULL",
        title: "Force Pull (JA)",
        category: AnimCategory::Force,
        weapon_tag: Some("Force"),
        keywords: "force pull yank grab cast telekinesis jedi ja",
        approx_length_s: 0.70,
        is_loop: false,
        mode: JaBakeMode::Sequence("BOTH_FORCEPULL"),
        grip: JaFingerGrip::Relaxed,
    },
    JaClipDef {
        id: "BOTH_FORCELIGHTNING_HOLD",
        title: "Force Lightning Cast (JA)",
        category: AnimCategory::Force,
        weapon_tag: Some("Force"),
        keywords: "force lightning shock storm dark side sith cast ja",
        approx_length_s: 1.20,
        is_loop: true,
        mode: JaBakeMode::Sequence("BOTH_FORCELIGHTNING_HOLD"),
        grip: JaFingerGrip::Relaxed,
    },
];

/// Metadata for a single browsable animation in Character Studio.
#[derive(Debug, Clone)]
pub(crate) struct ClipMeta {
    /// Raw clip ID (e.g., `g2w1`, `run`, `BOTH_A2_T__B_`, `rest`).
    pub(crate) id: String,
    /// Human-readable display title (e.g., `"Draw Single Saber"`).
    pub(crate) title: String,
    pub(crate) source: ClipSource,
    pub(crate) category: AnimCategory,
    pub(crate) weapon_tag: Option<&'static str>,
    /// Optional official `animations.2da` description (beautified) if present.
    pub(crate) official_desc: Option<String>,
    /// Pre-lowercased searchable text combining title, ID, category, weapon,
    /// and human synonyms (`"slash"`, `"draw"`, `"strafe"`, etc.).
    pub(crate) search_blob: String,
    pub(crate) length_s: f32,
    pub(crate) is_loop: bool,
}

impl ClipMeta {
    /// Multi-token relevance score for a user search query.
    /// Returns `None` if any whitespace-separated token fails to match;
    /// lower score ranks higher (exact ID/title prefix first).
    pub(crate) fn match_score(&self, query_lower: &str) -> Option<u8> {
        let trimmed = query_lower.trim();
        if trimmed.is_empty() {
            return Some(10);
        }
        let tokens: Vec<&str> = trimmed.split_whitespace().collect();
        if !tokens.iter().all(|tok| self.search_blob.contains(tok)) {
            return None;
        }
        let id_low = self.id.to_ascii_lowercase();
        let title_low = self.title.to_ascii_lowercase();
        if id_low == trimmed || title_low == trimmed {
            Some(0)
        } else if title_low.starts_with(trimmed) || id_low.starts_with(trimmed) {
            Some(1)
        } else if tokens.iter().all(|tok| title_low.contains(tok)) {
            Some(2)
        } else if tokens.iter().all(|tok| id_low.contains(tok)) {
            Some(3)
        } else {
            Some(4)
        }
    }
}

/// Curated multi-clip showcase reels for instant character motion inspection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ReelPreset {
    #[default]
    Action,
    Locomotion,
    SaberCombat,
    Emotes,
}

impl ReelPreset {
    pub(crate) const ALL: &'static [ReelPreset] = &[
        ReelPreset::Action,
        ReelPreset::Locomotion,
        ReelPreset::SaberCombat,
        ReelPreset::Emotes,
    ];

    pub(crate) fn key(self) -> &'static str {
        match self {
            ReelPreset::Action => "action",
            ReelPreset::Locomotion => "move",
            ReelPreset::SaberCombat => "saber",
            ReelPreset::Emotes => "emote",
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            ReelPreset::Action => "Action",
            ReelPreset::Locomotion => "Move",
            ReelPreset::SaberCombat => "Saber",
            ReelPreset::Emotes => "Emotes",
        }
    }

    pub(crate) fn parse(name: &str) -> Option<ReelPreset> {
        match name.trim().to_ascii_lowercase().as_str() {
            "action" | "showcase" | "hero" | "combat" | "all" => Some(ReelPreset::Action),
            "move" | "locomotion" | "run" | "walk" | "strafe" => Some(ReelPreset::Locomotion),
            "saber" | "melee" | "sword" | "duel" | "slash" => Some(ReelPreset::SaberCombat),
            "emote" | "emotes" | "stance" | "stances" | "idle" | "talk" => Some(ReelPreset::Emotes),
            _ => None,
        }
    }
}

/// One resolved step inside an active Showcase Reel.
#[derive(Debug, Clone)]
pub(crate) struct ReelStep {
    pub(crate) clip_id: String,
    pub(crate) title: String,
    pub(crate) source: ClipSource,
    /// Total animation seconds to dwell on this step before advancing
    /// (scaled naturally by `clip_speed`, so `0.25x` slow-mo still plays the
    /// full move cleanly!).
    pub(crate) dwell_anim_s: f32,
}

/// Runtime state of the automatic Showcase Reel player.
#[derive(Debug, Clone, Default)]
pub(crate) struct ActionReelState {
    pub(crate) active: bool,
    pub(crate) preset: ReelPreset,
    pub(crate) steps: Vec<ReelStep>,
    pub(crate) index: usize,
    /// Animation-time seconds elapsed in the current step (advances by
    /// `dt * clip_speed` so slow-mo never cuts a move short!).
    pub(crate) step_elapsed_s: f32,
}

impl ActionReelState {
    pub(crate) fn current_step(&self) -> Option<&ReelStep> {
        self.steps.get(self.index)
    }

    pub(crate) fn progress(&self) -> f32 {
        let Some(step) = self.current_step() else {
            return 0.0;
        };
        if step.dwell_anim_s <= 1e-4 {
            return 1.0;
        }
        (self.step_elapsed_s / step.dwell_anim_s).clamp(0.0, 1.0)
    }
}

/// Lazily loaded Jedi Academy humanoid rig (`kyle/model.glm`, `_humanoid.gla`,
/// `animation.cfg`) used to retarget `[JA]` clips onto KOTOR / MHR bodies.
pub(crate) struct JaRigContext {
    pub(crate) gla: Gla,
    pub(crate) cfg: AnimationConfig,
    pub(crate) sole_height: f32,
}

impl JaRigContext {
    /// Loads Kyle's humanoid GLA + `animation.cfg` from the detected JA install.
    pub(crate) fn load() -> Result<Self, String> {
        let discovery = kjk_game::discover();
        let stack = kjk_game::viewer_ja::stack(&discovery)?;
        let files = kjk_game::viewer_ja::Files::base(&stack);
        let (glm, gla, gla_path) = kjk_game::viewer_ja::glm_and_gla(&files, JA_HUMANOID_GLM)?;
        let cfg = kjk_game::viewer_ja::animation_cfg(&files, &gla_path)?;
        let sole_height = ja_sole_height(&glm);
        Ok(Self {
            gla,
            cfg,
            sole_height,
        })
    }

    /// Bakes and retargets a curated `[JA]` clip (or raw `BOTH_*` sequence)
    /// onto `body`. With it comes what Jedi Academy's own body does
    /// (`asset_ja::rig::own_keys`).
    pub(crate) fn retarget_clip(
        &self,
        body: &ModelIr,
        resolver: &Resolver,
        clip_id: &str,
    ) -> Result<(Arc<AnimationIr>, JaKeys), String> {
        let curated = find_ja_clip(clip_id);
        let grip = curated.map_or(JaFingerGrip::SingleSaber, |def| def.grip);
        let baked = match curated.map(|def| def.mode) {
            Some(JaBakeMode::Chain(seq_names)) => {
                let mut moves = Vec::with_capacity(seq_names.len());
                for (i, &seq_name) in seq_names.iter().enumerate() {
                    let seq = find_ja_sequence(&self.cfg, seq_name)?;
                    let blend = if i == 0 {
                        0.0
                    } else {
                        asset_ja::blend_ms(Some(seq_names[i - 1]), seq_name, false)
                    };
                    moves.push((seq, blend));
                }
                let (cues, length_ms) = asset_ja::chain(&self.gla, &moves)
                    .ok_or_else(|| format!("{clip_id}: frames past the GLA"))?;
                asset_ja::g2::bake(&self.gla, &cues, length_ms.max(40.0), 10.0, clip_id)
            }
            Some(JaBakeMode::Sequence(seq_name)) => {
                let seq = find_ja_sequence(&self.cfg, seq_name)?;
                let (cues, length_ms) = asset_ja::chain(&self.gla, &[(seq, 0.0)])
                    .ok_or_else(|| format!("{seq_name}: frames past the GLA"))?;
                asset_ja::g2::bake(&self.gla, &cues, length_ms.max(40.0), 10.0, clip_id)
            }
            None => {
                let seq = find_ja_sequence(&self.cfg, clip_id)?;
                let (cues, length_ms) = asset_ja::chain(&self.gla, &[(seq, 0.0)])
                    .ok_or_else(|| format!("{clip_id}: frames past the GLA"))?;
                asset_ja::g2::bake(&self.gla, &cues, length_ms.max(40.0), 10.0, clip_id)
            }
        };

        let hold = sample_kotor_finger_hold(body, resolver, grip.kotor_pose_clip());
        // An MHR body's own style and collar limits come from the retargeter
        // (`asset_ja::rig::body_traits`): its name is a retail body's.
        let style = infer_move_style(&body.name);
        let options = asset_ja::rig::Options {
            ground: None,
            grips: Vec::new(),
            off_bolt: None,
            hold,
            ja_sole: self.sole_height,
            style,
            ..asset_ja::rig::Options::default()
        };
        let mut retargeted = asset_ja::rig::retarget_with(body, &self.gla, &baked, &options);
        retargeted.name = clip_id.to_string();
        let keys = asset_ja::rig::own_keys(body, &self.gla, &baked, &options);
        Ok((Arc::new(retargeted), keys.map(Arc::new)))
    }
}

/// What Jedi Academy's own body does at every key of a clip.
pub(crate) type JaKeys = Option<Arc<Vec<asset_ja::rig::OwnKey>>>;

/// Checks whether a local Jedi Academy install is currently discovered
/// (honoring `KJK_NO_JA`).
pub(crate) fn ja_install_available() -> bool {
    kjk_game::discover().get(Game::JediAcademy).is_some()
}

/// Looks up a curated JA clip definition by case-insensitive ID.
pub(crate) fn find_ja_clip(id: &str) -> Option<&'static JaClipDef> {
    CURATED_JA_CLIPS
        .iter()
        .find(|c| c.id.eq_ignore_ascii_case(id))
}

/// Returns true if `id` refers to a Jedi Academy clip (either one of our
/// curated JA entries or any raw `BOTH_*` / `TORSO_*` / `LEGS_*` JA sequence).
pub(crate) fn is_ja_clip_id(id: &str) -> bool {
    if find_ja_clip(id).is_some() {
        return true;
    }
    let up = id.to_ascii_uppercase();
    up.starts_with("BOTH_")
        || up.starts_with("TORSO_")
        || up.starts_with("LEGS_")
        || up.starts_with("JA_")
}

fn find_ja_sequence<'c>(
    cfg: &'c AnimationConfig,
    name: &str,
) -> Result<&'c fmt_ja::animation_cfg::Sequence, String> {
    cfg.sequences
        .iter()
        .find(|s| s.name.eq_ignore_ascii_case(name))
        .ok_or_else(|| format!("{name}: not found in JA animation.cfg"))
}

fn ja_sole_height(glm: &Glm) -> f32 {
    let low = glm
        .lods
        .first()
        .into_iter()
        .flatten()
        .flat_map(|surface| surface.positions.iter().map(|p| p[2]))
        .fold(f32::MAX, f32::min);
    if low == f32::MAX {
        0.0
    } else {
        low * asset_ja::UNIT
    }
}

fn infer_move_style(body_name: &str) -> MoveStyle {
    let low = body_name.to_ascii_lowercase();
    if low.starts_with("mpfbf") || low.starts_with("pfb") || low.contains("female") {
        MoveStyle::Woman
    } else if low.starts_with("mpfbm") || low.starts_with("pmb") || low.contains("male") {
        MoveStyle::Man
    } else {
        MoveStyle::Auto
    }
}

fn is_finger_node(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.len() > 2
        && (name.starts_with('r') || name.starts_with('l'))
        && name.ends_with("_g")
        && (name[2..].starts_with("fngr") || name[1..].starts_with("thumb"))
}

fn sample_kotor_finger_hold(
    body: &ModelIr,
    resolver: &Resolver,
    pose_name: &str,
) -> Vec<(String, [f32; 4])> {
    let mut cache = BTreeMap::new();
    let Ok(Some(stance)) = kjk_game::viewer::clip(&mut cache, resolver, body, pose_name) else {
        return Vec::new();
    };
    stance
        .tracks
        .iter()
        .filter(|t| is_finger_node(&t.node))
        .filter_map(|t| {
            let q = asset_odyssey::anim::sample_orientation(&t.orientations, 0.0)?;
            Some((t.node.clone(), q))
        })
        .collect()
}

/// Reads optional `animations.2da` `description` strings (present in TSL and
/// modded installs) keyed by lowercase animation ID.
pub(crate) fn load_twoda_descriptions(resolver: &Resolver) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Some(bytes) = resolver.read("animations", ResType::TWO_DA) else {
        return map;
    };
    let Ok(table) = TwoDa::parse(&bytes) else {
        return map;
    };
    for row in 0..table.cells.len() {
        let Some(name) = table.text(row, "name") else {
            continue;
        };
        if name.is_empty() {
            continue;
        }
        if let Some(desc) = table.text(row, "description")
            && !desc.is_empty()
        {
            map.insert(name.to_ascii_lowercase(), desc);
        }
    }
    map
}

/// Builds the unified, human-named animation catalog for the loaded character
/// (`rest` pose + every clip in the body's KOTOR supermodel chain + optional
/// curated Jedi Academy combat/movement clips when JA is installed).
pub(crate) fn build_catalog(
    available_clips: &[(String, f32)],
    twoda_descs: &HashMap<String, String>,
    include_ja: bool,
) -> Vec<ClipMeta> {
    let mut out = Vec::with_capacity(
        available_clips.len()
            + 1
            + if include_ja {
                CURATED_JA_CLIPS.len()
            } else {
                0
            },
    );

    // Always include Rest / Bind Pose as a first-class entry.
    out.push(ClipMeta {
        id: "rest".into(),
        title: "Rest / Bind Pose (A-Pose)".into(),
        source: ClipSource::Rest,
        category: AnimCategory::Idle,
        weapon_tag: None,
        official_desc: Some("Bind / rest skeleton pose".into()),
        search_blob: "rest bind a-pose t-pose neutral default pose idle".into(),
        length_s: 0.0,
        is_loop: true,
    });

    for (id, len) in available_clips {
        if id.eq_ignore_ascii_case("rest") {
            continue;
        }
        let official = twoda_descs
            .get(&id.to_ascii_lowercase())
            .map(String::as_str);
        out.push(describe_kotor_clip(id, *len, official));
    }

    if include_ja {
        for def in CURATED_JA_CLIPS {
            out.push(ClipMeta {
                id: def.id.to_string(),
                title: def.title.to_string(),
                source: ClipSource::JediAcademy,
                category: def.category,
                weapon_tag: def.weapon_tag,
                official_desc: Some(format!("Jedi Academy sequence {}", def.id)),
                search_blob: format!(
                    "{} {} {} {} {} ja jedi academy",
                    def.title.to_ascii_lowercase(),
                    def.id.to_ascii_lowercase(),
                    def.category.display_name().to_ascii_lowercase(),
                    def.weapon_tag.unwrap_or("").to_ascii_lowercase(),
                    def.keywords,
                ),
                length_s: def.approx_length_s,
                is_loop: def.is_loop,
            });
        }
    }

    out
}

/// Resolves a curated [`ReelPreset`] into concrete playable steps matching what
/// is available on the currently loaded character (automatically blending JA
/// strafe / overhead / lunge / roll moves when JA is present, and seamlessly
/// falling back to pure KOTOR supermodel clips otherwise).
pub(crate) fn resolve_reel(preset: ReelPreset, catalog: &[ClipMeta]) -> Vec<ReelStep> {
    // Each entry: (preferred candidates in priority order, target dwell seconds).
    let plan: &[(&[&str], f32)] = match preset {
        ReelPreset::Action => &[
            (&["g2w1", "BOTH_STAND1TO2"], 1.6),
            (&["BOTH_RUN2", "runss", "run"], 2.1),
            (&["BOTH_RUNSTRAFE_LEFT1", "turnleft"], 2.0),
            (&["BOTH_RUNSTRAFE_RIGHT1", "turnright"], 2.0),
            (&["BOTH_A2_T__B_", "f2a3", "c2a1"], 1.4),
            (&["JA_COMBO_MEDIUM", "c2a2", "c2a1"], 2.0),
            (&["BOTH_PULL_IMPALE_STAB", "f2a1", "c2a3"], 1.6),
            (&["f2a2", "BOTH_A1_SPECIAL", "c2a4"], 1.7),
            (&["BOTH_ROLL_F", "diveroll", "g2g1"], 1.2),
            (&["f2a4", "BOTH_JUMPFLIPSLASHDOWN1", "c2a5"], 1.7),
            (&["BOTH_FORCEPUSH", "castout1"], 1.5),
            (&["g2f1", "BOTH_SHOWOFF_MEDIUM"], 1.7),
            (&["pause1", "BOTH_STAND2"], 1.6),
        ],
        ReelPreset::Locomotion => &[
            (&["pause1"], 1.5),
            (&["walk", "BOTH_WALK1"], 2.2),
            (&["walkss", "BOTH_WALK2"], 2.2),
            (&["run", "BOTH_RUN1"], 2.2),
            (&["runss", "BOTH_RUN2"], 2.2),
            (&["BOTH_RUNBACK1", "walkinj"], 2.0),
            (&["BOTH_RUNSTRAFE_LEFT1", "turnleft"], 2.0),
            (&["BOTH_RUNSTRAFE_RIGHT1", "turnright"], 2.0),
            (&["stealth", "BOTH_CROUCH1WALK"], 2.2),
            (&["BOTH_ROLL_F", "diveroll"], 1.3),
            (&["BOTH_FLIP_F", "f2a4"], 1.3),
            (&["runds", "runrf"], 2.2),
        ],
        ReelPreset::SaberCombat => &[
            (&["g2w1", "BOTH_STAND1TO2"], 1.6),
            (&["g2r1", "BOTH_STAND2"], 1.5),
            (&["g2f1", "BOTH_SHOWOFF_MEDIUM"], 1.7),
            (&["BOTH_A1_T__B_", "c2a1"], 1.2),
            (&["BOTH_A2_T__B_", "c2a2"], 1.4),
            (&["JA_COMBO_MEDIUM", "c2a3"], 2.0),
            (&["BOTH_A3_T__B_", "f2a3"], 2.2),
            (&["BOTH_PULL_IMPALE_STAB", "f2a1"], 1.6),
            (&["BOTH_ROLL_STAB", "c2a4"], 1.2),
            (&["f2a2", "BOTH_A1_SPECIAL"], 1.7),
            (&["c2p1", "BOTH_P1_S1_TL"], 1.4),
            (&["c2n1", "fblock"], 1.4),
            (&["f2a4", "BOTH_JUMPFLIPSLASHDOWN1"], 1.7),
            (&["throwsab"], 1.8),
            (&["f4a2", "BOTH_BUTTERFLY_LEFT"], 1.8),
            (&["f3a2", "BOTH_SPINATTACK"], 1.8),
        ],
        ReelPreset::Emotes => &[
            (&["pause1"], 2.0),
            (&["good"], 2.0),
            (&["neutral"], 2.0),
            (&["evil"], 2.0),
            (&["tlknorm"], 2.2),
            (&["greeting"], 1.9),
            (&["bow"], 2.0),
            (&["salute"], 1.9),
            (&["taunt"], 2.0),
            (&["victory"], 2.2),
            (&["dance", "dance1"], 2.6),
            (&["meditate", "meditatesit"], 2.2),
        ],
    };

    let mut steps = Vec::new();
    let mut seen = Vec::<String>::new();
    for &(candidates, target_dwell) in plan {
        for &cand in candidates {
            if let Some(meta) = catalog.iter().find(|m| m.id.eq_ignore_ascii_case(cand)) {
                let key = meta.id.to_ascii_lowercase();
                if seen.contains(&key) {
                    break;
                }
                seen.push(key);
                // Ensure one-shot clips finish at least one full cycle; short
                // loops repeat cleanly up to ~target_dwell.
                let dwell = if meta.is_loop && meta.length_s > 0.1 {
                    let reps = (target_dwell / meta.length_s).round().clamp(2.0, 4.0);
                    (reps * meta.length_s).max(1.4)
                } else if meta.length_s > 0.1 {
                    meta.length_s.max(0.85)
                } else {
                    target_dwell
                };
                steps.push(ReelStep {
                    clip_id: meta.id.clone(),
                    title: meta.title.clone(),
                    source: meta.source,
                    dwell_anim_s: dwell,
                });
                break;
            }
        }
    }
    steps
}

/// Decodes a KOTOR / TSL clip ID into rich human-readable metadata.
pub(crate) fn describe_kotor_clip(
    id: &str,
    length_s: f32,
    official_desc: Option<&str>,
) -> ClipMeta {
    let low = id.to_ascii_lowercase();

    // 1. Exact curated dictionary for every humanoid locomotion, idle, Force,
    // emote, dialogue, interaction, and knockdown/death clip.
    if let Some((title, category, weapon_tag, keywords, is_loop)) = curated_kotor_entry(&low) {
        return make_kotor_meta(
            id,
            title.to_string(),
            category,
            weapon_tag,
            keywords,
            official_desc,
            length_s,
            is_loop,
        );
    }

    // 2. Systematic KOTOR combat grammar decoder (`[bcfgm][0-11][a|p|d|n|f|g|w|r][1-7][a|b|c]?`).
    if let Some((title, category, weapon_tag, keywords, is_loop)) = decode_kotor_combat_code(&low) {
        return make_kotor_meta(
            id,
            title,
            category,
            weapon_tag,
            &keywords,
            official_desc,
            length_s,
            is_loop,
        );
    }

    // 3. Fallback: beautify official `animations.2da` description if available,
    // otherwise prettify the raw clip ID.
    let (title, category, is_loop) = if let Some(raw_desc) = official_desc {
        let nice = beautify_snake_desc(raw_desc);
        let cat = infer_category_from_text(&low, &nice);
        let lp = low.contains("lp") || low.contains("loop") || low.starts_with("pause");
        (nice, cat, lp)
    } else {
        let nice = prettify_raw_id(id);
        let cat = infer_category_from_text(&low, &nice);
        let lp = low.contains("lp") || low.contains("loop") || low.starts_with("pause");
        (nice, cat, lp)
    };

    make_kotor_meta(
        id,
        title,
        category,
        None,
        "",
        official_desc,
        length_s,
        is_loop,
    )
}

#[allow(clippy::too_many_arguments)]
fn make_kotor_meta(
    id: &str,
    title: String,
    category: AnimCategory,
    weapon_tag: Option<&'static str>,
    keywords: &str,
    official_desc: Option<&str>,
    length_s: f32,
    is_loop: bool,
) -> ClipMeta {
    let official_clean = official_desc.map(beautify_snake_desc);
    let search_blob = format!(
        "{} {} {} {} {} {} kotor",
        title.to_ascii_lowercase(),
        id.to_ascii_lowercase(),
        category.display_name().to_ascii_lowercase(),
        weapon_tag.unwrap_or("").to_ascii_lowercase(),
        keywords.to_ascii_lowercase(),
        official_clean.as_deref().unwrap_or("").to_ascii_lowercase(),
    );
    ClipMeta {
        id: id.to_string(),
        title,
        source: ClipSource::Kotor,
        category,
        weapon_tag,
        official_desc: official_clean,
        search_blob,
        length_s,
        is_loop,
    }
}

fn curated_kotor_entry(
    low: &str,
) -> Option<(
    &'static str,
    AnimCategory,
    Option<&'static str>,
    &'static str,
    bool,
)> {
    use AnimCategory::*;
    Some(match low {
        // --- Locomotion ---
        "walk" => (
            "Walk Forward",
            Locomotion,
            None,
            "walk stride stroll move locomotion",
            true,
        ),
        "walkss" => (
            "Walk — Single Saber",
            Locomotion,
            Some("Single Saber"),
            "walk lightsaber saber single blade sword move",
            true,
        ),
        "walkds" => (
            "Walk — Dual / Staff Saber",
            Locomotion,
            Some("Dual Sabers"),
            "walk lightsaber saber dual double staff two blades move",
            true,
        ),
        "walkrf" => (
            "Walk — Blaster Rifle",
            Locomotion,
            Some("Blaster Rifle"),
            "walk rifle gun blaster carbine move",
            true,
        ),
        "walkst" => (
            "Walk — Stun Baton",
            Locomotion,
            Some("Stun Baton"),
            "walk baton staff club melee move",
            true,
        ),
        "walkinj" => (
            "Walk Injured / Limp",
            Locomotion,
            None,
            "walk injured hurt limp wounded move",
            true,
        ),
        "stealth" => (
            "Stealth Walk / Sneak",
            Locomotion,
            None,
            "stealth sneak crouch creep walk quiet move",
            true,
        ),
        "run" => (
            "Run Forward",
            Locomotion,
            None,
            "run sprint jog fast forward move locomotion",
            true,
        ),
        "runss" => (
            "Run — Single Saber",
            Locomotion,
            Some("Single Saber"),
            "run sprint lightsaber saber single blade sword move",
            true,
        ),
        "runds" => (
            "Run — Dual / Staff Saber",
            Locomotion,
            Some("Dual Sabers"),
            "run sprint lightsaber saber dual double staff move",
            true,
        ),
        "runrf" => (
            "Run — Blaster Rifle",
            Locomotion,
            Some("Blaster Rifle"),
            "run sprint rifle gun blaster carbine move",
            true,
        ),
        "runst" => (
            "Run — Stun Baton",
            Locomotion,
            Some("Stun Baton"),
            "run sprint baton staff club move",
            true,
        ),
        "runinj" => (
            "Run Injured",
            Locomotion,
            None,
            "run sprint injured hurt wounded move",
            true,
        ),
        "turnleft" => (
            "Turn Left (In Place)",
            Locomotion,
            None,
            "turn rotate pivot left strafe move",
            true,
        ),
        "turnright" => (
            "Turn Right (In Place)",
            Locomotion,
            None,
            "turn rotate pivot right strafe move",
            true,
        ),
        "diveroll" => (
            "Dive Roll / Evade",
            Locomotion,
            None,
            "dive roll tumble dodge evade acrobatics",
            false,
        ),

        // --- Idle & Stances ---
        "pause1" => (
            "Idle Standing (Primary)",
            Idle,
            None,
            "idle stand breathe default neutral pause",
            true,
        ),
        "pause2" => (
            "Idle Fidget — Look Around",
            Idle,
            None,
            "idle fidget look around stretch pause",
            false,
        ),
        "pause3" => (
            "Idle Fidget — Shift Weight",
            Idle,
            None,
            "idle fidget relax shift pause",
            false,
        ),
        "pauseinj" => (
            "Idle Injured",
            Idle,
            None,
            "idle injured hurt wounded crouch pause",
            true,
        ),
        "pausestl" => (
            "Idle Stealth Crouch",
            Idle,
            None,
            "idle stealth crouch sneak hide pause",
            true,
        ),
        "pausetrd" => (
            "Idle Tired / Exhausted",
            Idle,
            None,
            "idle tired exhausted pant weary pause",
            true,
        ),
        "pausepsn" => (
            "Idle Poisoned / Sick",
            Idle,
            None,
            "idle poison sick nauseous hurt pause",
            true,
        ),
        "pausesh" => (
            "Idle Shivering / Cold",
            Idle,
            None,
            "idle cold shiver freeze pause",
            true,
        ),
        "pausebrd" => (
            "Idle Bored",
            Idle,
            None,
            "idle bored impatient wait pause",
            true,
        ),
        "good" => (
            "Light Side / Heroic Stance",
            Idle,
            None,
            "good light side heroic jedi stance idle alignment",
            true,
        ),
        "neutral" => (
            "Neutral Stance",
            Idle,
            None,
            "neutral balanced stance idle alignment",
            true,
        ),
        "evil" => (
            "Dark Side / Menacing Stance",
            Idle,
            None,
            "evil dark side sith menacing stance idle alignment",
            true,
        ),
        "listen" => (
            "Listen (Conversation Idle)",
            Idle,
            None,
            "listen dialog conversation attentive idle",
            true,
        ),
        "listeninj" => (
            "Listen Injured",
            Idle,
            None,
            "listen injured dialog conversation idle",
            true,
        ),
        "meditate" => (
            "Meditate (Kneeling Loop)",
            Idle,
            Some("Force"),
            "meditate jedi force kneel zen sit idle",
            true,
        ),
        "meditatesit" => (
            "Sit to Meditate",
            Idle,
            Some("Force"),
            "meditate sit kneel down jedi force",
            false,
        ),
        "meditatestand" => (
            "Stand from Meditate",
            Idle,
            Some("Force"),
            "meditate stand rise up jedi force",
            false,
        ),
        "sit" => (
            "Sit (Loop)",
            Idle,
            None,
            "sit chair seat bench rest idle",
            true,
        ),
        "sitdown" => ("Sit Down", Idle, None, "sit down chair seat bench", false),
        "standup" => (
            "Stand Up from Chair",
            Idle,
            None,
            "stand rise up chair seat",
            false,
        ),
        "kneel" => ("Kneel", Idle, None, "kneel bow crouch down ground", true),
        "animloop01" => (
            "Chair Sit — Relaxed",
            Idle,
            None,
            "sit chair lounge relaxed loop",
            true,
        ),
        "animloop02" => (
            "Chair Sit — Lean Forward",
            Idle,
            None,
            "sit chair lean table loop",
            true,
        ),
        "animloop03" => (
            "Chair Sit — Crossed",
            Idle,
            None,
            "sit chair crossed casual loop",
            true,
        ),
        "animloop04" => (
            "Chair Sit — Drink / Cantina",
            Idle,
            None,
            "sit chair cantina drink bar loop",
            true,
        ),
        "animloop05" => (
            "Chair Sit — Typing / Console",
            Idle,
            None,
            "sit chair console pilot cockpit loop",
            true,
        ),
        "prone" => (
            "Prone / Lying Down",
            Idle,
            None,
            "prone lie ground flat floor",
            true,
        ),
        "sleep" => (
            "Sleeping (Loop)",
            Idle,
            None,
            "sleep unconscious rest bed floor",
            true,
        ),

        // --- Force Powers & Saber Specials ---
        "castout1" => (
            "Force Cast — Offensive Push",
            Force,
            Some("Force"),
            "force cast push wave blast attack spell jedi",
            false,
        ),
        "castout2" => (
            "Force Cast — Sustained / Lightning",
            Force,
            Some("Force"),
            "force cast lightning drain storm choke sith",
            false,
        ),
        "castout3" => (
            "Force Cast — Buff / Aura",
            Force,
            Some("Force"),
            "force cast heal buff aura shield speed jedi",
            false,
        ),
        "castoutlp1" => (
            "Force Cast Loop 1",
            Force,
            Some("Force"),
            "force cast hold loop channel",
            true,
        ),
        "castoutlp2" => (
            "Force Cast Loop 2 (Lightning)",
            Force,
            Some("Force"),
            "force cast lightning drain hold loop",
            true,
        ),
        "castoutlp3" => (
            "Force Cast Loop 3 (Aura)",
            Force,
            Some("Force"),
            "force cast aura buff hold loop",
            true,
        ),
        "persuade" => (
            "Jedi Mind Trick / Persuade",
            Force,
            Some("Force"),
            "force persuade mind trick wave hand jedi",
            false,
        ),
        "throwsab" => (
            "Throw Lightsaber",
            Force,
            Some("Single Saber"),
            "throw lightsaber saber boomerang spin force attack",
            false,
        ),
        "throwsablp" => (
            "Throw Lightsaber — Hold",
            Force,
            Some("Single Saber"),
            "throw lightsaber saber hold wait force",
            true,
        ),
        "catchsab" => (
            "Catch Lightsaber",
            Force,
            Some("Single Saber"),
            "catch lightsaber saber return force",
            false,
        ),
        "fblock" => (
            "Force Deflect / Block",
            Force,
            Some("Force"),
            "force block deflect shield guard",
            false,
        ),
        "deflect" => (
            "Deflect / Ward",
            Force,
            Some("Force"),
            "deflect block parry ward",
            false,
        ),
        "forcecrush" => (
            "Force Crush",
            Force,
            Some("Force"),
            "force crush choke squeeze dark side sith",
            false,
        ),
        "forcerage" => (
            "Force Fury / Rage",
            Force,
            Some("Force"),
            "force rage fury roar scream dark side",
            false,
        ),
        "choke" => (
            "Force Choked (Victim)",
            DodgeHit,
            Some("Force"),
            "choke strangle lift force victim hit",
            true,
        ),
        "fear" => (
            "Force Fear / Cower",
            DodgeHit,
            Some("Force"),
            "fear horror cower panic force victim",
            true,
        ),
        "horror" => (
            "Force Horror (Loop)",
            DodgeHit,
            Some("Force"),
            "horror fear terror cower force victim",
            true,
        ),
        "whirlwind" => (
            "Force Whirlwind (Victim)",
            DodgeHit,
            Some("Force"),
            "whirlwind tornado spin float lift force victim",
            true,
        ),
        "throwgren" => (
            "Throw Grenade",
            Blaster,
            Some("Grenade"),
            "throw grenade toss explosive frag",
            false,
        ),
        "throwgren1" => (
            "Throw Grenade (Underhand)",
            Blaster,
            Some("Grenade"),
            "throw grenade toss explosive lob",
            false,
        ),

        // --- Emotes & Dialogue ---
        "tlknorm" => (
            "Talk — Normal Conversation",
            EmoteTalk,
            None,
            "talk speak conversation dialog gesture normal",
            true,
        ),
        "tlkforce" => (
            "Talk — Forceful / Angry",
            EmoteTalk,
            None,
            "talk speak forceful angry point demand dialog",
            true,
        ),
        "tlkplead" => (
            "Talk — Pleading / Begging",
            EmoteTalk,
            None,
            "talk speak plead beg implore dialog",
            true,
        ),
        "tlksad" => (
            "Talk — Sad / Defeated",
            EmoteTalk,
            None,
            "talk speak sad sorrow mourn dialog",
            true,
        ),
        "tlklaugh" => (
            "Talk — Laughing",
            EmoteTalk,
            None,
            "talk laugh chuckle happy joke emote",
            true,
        ),
        "talk" => (
            "Lip-Sync Phoneme Strip (Raw)",
            EmoteTalk,
            None,
            "talk lip mouth speech phonemes",
            false,
        ),
        "talkinj" => (
            "Talk — Injured",
            EmoteTalk,
            None,
            "talk speak injured hurt dialog",
            true,
        ),
        "greeting" => (
            "Wave / Greeting",
            EmoteTalk,
            None,
            "greeting wave hello hi emote friendly",
            false,
        ),
        "bow" => (
            "Respectful Bow",
            EmoteTalk,
            None,
            "bow salute respect jedi formal emote",
            false,
        ),
        "salute" => (
            "Military Salute",
            EmoteTalk,
            None,
            "salute military republic soldier emote",
            false,
        ),
        "taunt" => (
            "Combat Taunt / Challenge",
            EmoteTalk,
            None,
            "taunt challenge mock provoke emote",
            false,
        ),
        "victory" => (
            "Victory Celebration",
            EmoteTalk,
            None,
            "victory cheer celebrate fist pump win emote",
            false,
        ),
        "flirt" => (
            "Flirt / Charm",
            EmoteTalk,
            None,
            "flirt charm pose emote",
            false,
        ),
        "dance" => (
            "Dance 1",
            EmoteTalk,
            None,
            "dance cantina groove party emote",
            true,
        ),
        "dance1" => (
            "Dance 2",
            EmoteTalk,
            None,
            "dance cantina groove party emote",
            true,
        ),
        "hturnl" => (
            "Head Glance Left",
            EmoteTalk,
            None,
            "head turn look glance left neck",
            false,
        ),
        "hturnr" => (
            "Head Glance Right",
            EmoteTalk,
            None,
            "head turn look glance right neck",
            false,
        ),

        // --- Interactions ---
        "usecomp" => (
            "Use Computer / Terminal",
            Interact,
            None,
            "computer terminal hack slice type console use",
            false,
        ),
        "usecomplp" => (
            "Use Computer (Loop)",
            Interact,
            None,
            "computer terminal hack slice type console loop",
            true,
        ),
        "equip" => (
            "Equip / Adjust Gear",
            Interact,
            None,
            "equip gear armor dress inventory",
            false,
        ),
        "activate" => (
            "Activate Switch / Console",
            Interact,
            None,
            "activate switch button lever door panel use",
            false,
        ),
        "inject" => (
            "Inject Medpac / Stim",
            Interact,
            None,
            "inject medpac stim heal syringe use",
            false,
        ),
        "getfromgnd" => (
            "Pick Up from Ground",
            Interact,
            None,
            "pickup loot crouch ground grab item",
            false,
        ),
        "getfromtbl" => (
            "Pick Up from Table",
            Interact,
            None,
            "pickup loot table reach grab item",
            false,
        ),
        "disablemine" => (
            "Disable / Recover Mine",
            Interact,
            None,
            "mine disarm disable crouch demolitions",
            false,
        ),
        "setmine" => (
            "Plant / Set Mine",
            Interact,
            None,
            "mine plant set crouch demolitions",
            false,
        ),
        "unlockdr" => (
            "Unlock Door (Security)",
            Interact,
            None,
            "unlock door security pick lock open",
            false,
        ),
        "unlockcntr" => (
            "Unlock Container / Footlocker",
            Interact,
            None,
            "unlock container chest footlocker security loot",
            false,
        ),
        "treatinj" => (
            "Treat Injury / First Aid",
            Interact,
            None,
            "heal treat injury medpac first aid crouch",
            false,
        ),
        "treatinjlp" => (
            "Treat Injury (Loop)",
            Interact,
            None,
            "heal treat injury first aid loop",
            true,
        ),

        // --- Hit, Knockdown & Death ---
        "die" => (
            "Death Collapse 1",
            DodgeHit,
            None,
            "die death fall collapse killed knockdown",
            false,
        ),
        "die1" => (
            "Death Collapse 2 (Dramatic)",
            DodgeHit,
            None,
            "die death fall collapse dramatic killed",
            false,
        ),
        "die3" => (
            "Death Collapse 3 (Backward)",
            DodgeHit,
            None,
            "die death fall backward killed",
            false,
        ),
        "dead" => (
            "Dead on Ground 1",
            DodgeHit,
            None,
            "dead corpse body ground floor",
            true,
        ),
        "dead1" => (
            "Dead on Ground 2",
            DodgeHit,
            None,
            "dead corpse body ground floor",
            true,
        ),
        "dead3" => (
            "Dead on Ground 3",
            DodgeHit,
            None,
            "dead corpse body ground floor",
            true,
        ),
        "getupdead" => (
            "Get Up from Knockdown 1",
            DodgeHit,
            None,
            "getup stand recover knockdown rise",
            false,
        ),
        "getupdead1" => (
            "Get Up from Knockdown 2",
            DodgeHit,
            None,
            "getup stand recover knockdown rise",
            false,
        ),
        "spasm" => (
            "Shocked / Electrocuted Spasm",
            DodgeHit,
            None,
            "spasm shock lightning stun electrocute hit",
            true,
        ),
        "paralyzed" => (
            "Stunned / Paralyzed",
            DodgeHit,
            None,
            "paralyzed stun stasis freeze hold",
            true,
        ),

        _ => return None,
    })
}

/// Decodes KOTOR's combat animation code grammar:
/// `[b|c|f|g|m][0..11][a|p|d|n|f|g|w|r][1..7][a|b|c]?`.
fn decode_kotor_combat_code(
    low: &str,
) -> Option<(String, AnimCategory, Option<&'static str>, String, bool)> {
    let bytes = low.as_bytes();
    if bytes.len() < 4 {
        return None;
    }
    let family = bytes[0] as char;
    if !matches!(family, 'b' | 'c' | 'f' | 'g' | 'm') {
        return None;
    }
    let rest = &low[1..];
    let digit_end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    if digit_end == 0 || digit_end >= rest.len() {
        return None;
    }
    let wield: u8 = rest[..digit_end].parse().ok()?;
    let tail = &rest[digit_end..];
    let mut tail_chars = tail.chars();
    let action = tail_chars.next()?;
    let variant: &str = tail_chars.as_str();
    if variant.is_empty() {
        return None;
    }
    let var_num: u8 = variant
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect::<String>()
        .parse()
        .ok()?;
    let tier_suffix = variant.trim_start_matches(|c: char| c.is_ascii_digit());
    let tier_label = match tier_suffix {
        "" => "",
        "a" => " (Tier 1)",
        "b" => " (Tier 2)",
        "c" => " (Tier 3)",
        _ => "",
    };

    let (weapon_name, weapon_tag, weapon_kw, default_cat) = match wield {
        0 => (
            "Creature",
            Some("Creature"),
            "creature droid monster natural",
            AnimCategory::SaberMelee,
        ),
        1 => (
            "Stun Baton",
            Some("Stun Baton"),
            "baton stun club 1h melee",
            AnimCategory::SaberMelee,
        ),
        2 => (
            "Single Saber",
            Some("Single Saber"),
            "lightsaber saber single blade 1h sword melee",
            AnimCategory::SaberMelee,
        ),
        3 => (
            "Saberstaff",
            Some("Saberstaff"),
            "lightsaber saber double bladed staff two handed 2hs polearm",
            AnimCategory::SaberMelee,
        ),
        4 => (
            "Dual Sabers",
            Some("Dual Sabers"),
            "lightsaber saber dual twin two blades weapons ds",
            AnimCategory::SaberMelee,
        ),
        5 => (
            "Blaster Pistol",
            Some("Blaster Pistol"),
            "blaster pistol gun single ranged shoot",
            AnimCategory::Blaster,
        ),
        6 => (
            "Dual Pistols",
            Some("Dual Pistols"),
            "blaster dual twin pistols guns ranged shoot",
            AnimCategory::Blaster,
        ),
        7 => (
            "Blaster Rifle",
            Some("Blaster Rifle"),
            "blaster rifle carbine gun ranged shoot",
            AnimCategory::Blaster,
        ),
        8 => (
            "Unarmed",
            Some("Unarmed"),
            "unarmed punch kick fist brawl melee",
            AnimCategory::SaberMelee,
        ),
        9 => (
            "Heavy Blaster",
            Some("Heavy Blaster"),
            "heavy repeating blaster cannon rifle gun ranged shoot",
            AnimCategory::Blaster,
        ),
        10 => (
            "Martial Arts",
            Some("Unarmed"),
            "unarmed martial arts punch kick karate melee",
            AnimCategory::SaberMelee,
        ),
        11 => (
            "Wrist Launcher",
            Some("Blaster"),
            "wrist rocket dart flamethrower blaster ranged",
            AnimCategory::Blaster,
        ),
        _ => return None,
    };

    // Special case: TSL Single-Saber Lightsaber Forms (`g2r2`..`g2r7`).
    if family == 'g' && wield == 2 && action == 'r' && (2..=7).contains(&var_num) {
        let form = match var_num {
            2 => "Makashi Form II Stance",
            3 => "Soresu Form III Stance",
            4 => "Ataru Form IV Stance",
            5 => "Shien Form V Stance",
            6 => "Niman Form VI Stance",
            7 => "Juyo Form VII Stance",
            _ => unreachable!(),
        };
        return Some((
            format!("{form} — Single Saber"),
            AnimCategory::Idle,
            weapon_tag,
            format!("{weapon_kw} form stance ready jedi sith combat idle"),
            true,
        ));
    }

    let (title, cat, kw, is_loop) = match (family, action) {
        ('g', 'w') => (
            format!("Draw {weapon_name}"),
            default_cat,
            "draw unsheathe wield ignite equip ready combat",
            false,
        ),
        ('g', 'f') => (
            format!("Flourish {weapon_name}"),
            default_cat,
            "flourish spin twirl showoff taunt blade",
            false,
        ),
        ('g', 'r') if var_num == 1 => (
            format!("Combat Ready — {weapon_name}"),
            AnimCategory::Idle,
            "ready stance guard idle combat",
            true,
        ),
        ('g', 'r') => (
            format!("Combat Fidget {var_num} — {weapon_name}"),
            AnimCategory::Idle,
            "ready fidget stance idle combat",
            false,
        ),
        ('g', 'a') => (
            format!("Quick Slash {var_num} — {weapon_name}"),
            default_cat,
            "slash swing strike attack cut quick melee",
            false,
        ),
        ('g', 'g') => (
            format!("Dodge — {weapon_name}"),
            AnimCategory::DodgeHit,
            "dodge evade sidestep duck miss",
            false,
        ),
        ('g', 'd') => (
            format!("Take Hit — {weapon_name}"),
            AnimCategory::DodgeHit,
            "hit damage hurt flinch stagger",
            false,
        ),
        ('c', 'a') if var_num == 6 => (
            format!("Burn / Cut Door — {weapon_name}"),
            default_cat,
            "burn cut melt door stab bash lightsaber",
            false,
        ),
        ('c', 'a') => (
            format!("Duel Slash {var_num} — {weapon_name}"),
            default_cat,
            "slash swing cut duel attack strike combat",
            false,
        ),
        ('c', 'p') => (
            format!("Duel Parry {var_num} — {weapon_name}"),
            AnimCategory::DodgeHit,
            "parry block defend clash guard",
            false,
        ),
        ('c', 'd') => (
            format!("Take Duel Hit {var_num} — {weapon_name}"),
            AnimCategory::DodgeHit,
            "hit damage hurt block stagger",
            false,
        ),
        ('c', 'n') => (
            format!("Deflect Blaster Bolt {var_num} — {weapon_name}"),
            AnimCategory::DodgeHit,
            "deflect reflect bolt laser parry blaster",
            false,
        ),
        ('f', 'a') => {
            let (feat, feat_kw) = match var_num {
                1 => (
                    "Critical Strike",
                    "critical strike stab thrust slash feat attack",
                ),
                2 => ("Flurry", "flurry rapid combo multi slash fast feat attack"),
                3 => (
                    "Power Attack",
                    "power attack overhead heavy cleave slam slash feat",
                ),
                4 => (
                    "Force Jump Attack",
                    "force jump leap aerial overhead slash charge",
                ),
                _ => ("Special Attack", "special feat attack slash strike"),
            };
            (
                format!("{feat}{tier_label} — {weapon_name}"),
                default_cat,
                feat_kw,
                false,
            )
        }
        ('f', 'p') => {
            let feat = match var_num {
                1 => "Critical Strike",
                2 => "Flurry",
                3 => "Power Attack",
                _ => "Special",
            };
            (
                format!("Parry {feat}{tier_label} — {weapon_name}"),
                AnimCategory::DodgeHit,
                "parry block defend feat clash",
                false,
            )
        }
        ('f', 'd') => {
            let feat = match var_num {
                1 => "Critical Strike",
                2 => "Flurry",
                3 => "Power Attack",
                _ => "Special",
            };
            (
                format!("Take {feat} Hit{tier_label} — {weapon_name}"),
                AnimCategory::DodgeHit,
                "hit damage hurt stagger feat",
                false,
            )
        }
        ('m', 'a') => (
            format!("Monster Slash {var_num} — {weapon_name}"),
            default_cat,
            "slash swing strike attack large monster creature",
            false,
        ),
        ('m', 'g') => (
            format!("Dodge Monster {var_num} — {weapon_name}"),
            AnimCategory::DodgeHit,
            "dodge evade monster creature",
            false,
        ),
        ('m', 'd') => (
            format!("Take Monster Hit {var_num} — {weapon_name}"),
            AnimCategory::DodgeHit,
            "hit damage hurt monster creature",
            false,
        ),
        ('b', 'a') => {
            let (shot, shot_kw) = match var_num {
                1 => ("Fire Shot 1", "fire shoot shot blaster"),
                2 => ("Fire Shot 2", "fire shoot shot blaster"),
                3 => ("Sniper Shot", "sniper aim precision shot fire feat"),
                4 => ("Power Blast", "power blast heavy shot fire feat"),
                5 => ("Rapid Shot", "rapid burst fast shot fire feat"),
                _ => ("Fire", "fire shoot shot blaster"),
            };
            (
                format!("{shot}{tier_label} — {weapon_name}"),
                AnimCategory::Blaster,
                shot_kw,
                false,
            )
        }
        _ => return None,
    };

    Some((title, cat, weapon_tag, format!("{weapon_kw} {kw}"), is_loop))
}

fn beautify_snake_desc(desc: &str) -> String {
    desc.split(['_', ' '])
        .filter(|w| !w.is_empty())
        .map(|w| match w.to_ascii_uppercase().as_str() {
            "SS" => "Single Saber".to_string(),
            "2HS" => "Saberstaff".to_string(),
            "DS" => "Dual Sabers".to_string(),
            "RF" => "Rifle".to_string(),
            "ST" => "Stun Baton".to_string(),
            "LP" => "(Loop)".to_string(),
            _ => {
                let mut chars = w.chars();
                match chars.next() {
                    Some(first) => {
                        format!(
                            "{}{}",
                            first.to_ascii_uppercase(),
                            chars.as_str().to_ascii_lowercase()
                        )
                    }
                    None => String::new(),
                }
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn prettify_raw_id(id: &str) -> String {
    let spaced = id.replace('_', " ");
    let mut chars = spaced.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
        None => id.to_string(),
    }
}

fn infer_category_from_text(low_id: &str, title: &str) -> AnimCategory {
    let t = format!("{low_id} {}", title.to_ascii_lowercase());
    if t.contains("walk")
        || t.contains("run")
        || t.contains("turn")
        || t.contains("stealth")
        || t.contains("roll")
    {
        AnimCategory::Locomotion
    } else if t.contains("blaster")
        || t.contains("pistol")
        || t.contains("rifle")
        || t.contains("shoot")
        || t.contains("grenade")
    {
        AnimCategory::Blaster
    } else if t.contains("force") || t.contains("cast") || t.contains("meditate") {
        AnimCategory::Force
    } else if t.contains("die")
        || t.contains("dead")
        || t.contains("dodge")
        || t.contains("parry")
        || t.contains("hit")
        || t.contains("damage")
    {
        AnimCategory::DodgeHit
    } else if t.contains("talk")
        || t.contains("tlk")
        || t.contains("dance")
        || t.contains("bow")
        || t.contains("greet")
        || t.contains("taunt")
        || t.contains("victory")
    {
        AnimCategory::EmoteTalk
    } else if t.contains("use")
        || t.contains("unlock")
        || t.contains("mine")
        || t.contains("inject")
        || t.contains("pickup")
        || t.contains("equip")
    {
        AnimCategory::Interact
    } else if t.contains("saber")
        || t.contains("slash")
        || t.contains("attack")
        || t.contains("flurry")
        || t.contains("strike")
    {
        AnimCategory::SaberMelee
    } else {
        AnimCategory::Idle
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_core_kotor_combat_and_locomotion_names() {
        let cases = [
            ("g2w1", "Draw Single Saber", AnimCategory::SaberMelee),
            ("g3w1", "Draw Saberstaff", AnimCategory::SaberMelee),
            ("g4w1", "Draw Dual Sabers", AnimCategory::SaberMelee),
            ("g2f1", "Flourish Single Saber", AnimCategory::SaberMelee),
            ("g2r1", "Combat Ready — Single Saber", AnimCategory::Idle),
            (
                "g2r4",
                "Ataru Form IV Stance — Single Saber",
                AnimCategory::Idle,
            ),
            (
                "c2a1",
                "Duel Slash 1 — Single Saber",
                AnimCategory::SaberMelee,
            ),
            (
                "c2a6",
                "Burn / Cut Door — Single Saber",
                AnimCategory::SaberMelee,
            ),
            (
                "f2a1",
                "Critical Strike — Single Saber",
                AnimCategory::SaberMelee,
            ),
            ("f2a2", "Flurry — Single Saber", AnimCategory::SaberMelee),
            (
                "f2a3",
                "Power Attack — Single Saber",
                AnimCategory::SaberMelee,
            ),
            (
                "f4a4",
                "Force Jump Attack — Dual Sabers",
                AnimCategory::SaberMelee,
            ),
            (
                "b5a3",
                "Sniper Shot — Blaster Pistol",
                AnimCategory::Blaster,
            ),
            ("run", "Run Forward", AnimCategory::Locomotion),
            ("runss", "Run — Single Saber", AnimCategory::Locomotion),
            (
                "castout1",
                "Force Cast — Offensive Push",
                AnimCategory::Force,
            ),
            (
                "tlknorm",
                "Talk — Normal Conversation",
                AnimCategory::EmoteTalk,
            ),
            ("victory", "Victory Celebration", AnimCategory::EmoteTalk),
        ];
        for (id, expected_title, expected_cat) in cases {
            let meta = describe_kotor_clip(id, 1.2, None);
            assert_eq!(meta.title, expected_title, "clip {id}");
            assert_eq!(meta.category, expected_cat, "clip {id}");
        }
    }

    #[test]
    fn natural_language_multi_token_search_and_ranking() {
        let clips = vec![
            ("g2w1".into(), 1.3),
            ("g4w1".into(), 1.3),
            ("c2a1".into(), 1.2),
            ("f2a2".into(), 1.4),
            ("f4a2".into(), 1.4),
            ("f2a3".into(), 1.5),
            ("run".into(), 0.73),
            ("runss".into(), 0.73),
            ("pause1".into(), 2.0),
        ];
        let catalog = build_catalog(&clips, &HashMap::new(), true);

        let search = |q: &str| -> Vec<String> {
            let q = q.to_ascii_lowercase();
            let mut hits: Vec<(u8, &ClipMeta)> = catalog
                .iter()
                .filter_map(|m| m.match_score(&q).map(|s| (s, m)))
                .collect();
            hits.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.title.cmp(&b.1.title)));
            hits.into_iter().map(|(_, m)| m.id.clone()).collect()
        };

        assert!(search("draw single").contains(&"g2w1".to_string()));
        assert!(search("dual flurry").contains(&"f4a2".to_string()));
        assert!(search("overhead").contains(&"BOTH_A2_T__B_".to_string()));
        assert!(search("strafe left").contains(&"BOTH_RUNSTRAFE_LEFT1".to_string()));
        assert!(search("stab").contains(&"BOTH_PULL_IMPALE_STAB".to_string()));
        // Exact raw ID ranks #1.
        assert_eq!(search("c2a1").first().map(String::as_str), Some("c2a1"));
    }

    #[test]
    fn action_reel_resolves_with_and_without_ja() {
        let clips = vec![
            ("g2w1".into(), 1.3),
            ("g2f1".into(), 1.5),
            ("g2g1".into(), 1.1),
            ("run".into(), 0.73),
            ("runss".into(), 0.73),
            ("turnleft".into(), 0.8),
            ("turnright".into(), 0.8),
            ("c2a1".into(), 1.2),
            ("c2a2".into(), 1.2),
            ("f2a1".into(), 1.4),
            ("f2a2".into(), 1.4),
            ("f2a3".into(), 1.5),
            ("f2a4".into(), 1.6),
            ("castout1".into(), 1.2),
            ("pause1".into(), 2.0),
        ];

        let kotor_only = build_catalog(&clips, &HashMap::new(), false);
        let reel_kotor = resolve_reel(ReelPreset::Action, &kotor_only);
        assert!(reel_kotor.len() >= 10, "got {} steps", reel_kotor.len());
        assert!(reel_kotor.iter().all(|s| s.source == ClipSource::Kotor));

        let with_ja = build_catalog(&clips, &HashMap::new(), true);
        let reel_ja = resolve_reel(ReelPreset::Action, &with_ja);
        assert!(reel_ja.len() >= 11, "got {} steps", reel_ja.len());
        assert!(
            reel_ja.iter().any(|s| s.clip_id == "BOTH_RUNSTRAFE_LEFT1"),
            "expected JA strafe in mixed Action Reel"
        );
        assert!(
            reel_ja.iter().any(|s| s.clip_id == "BOTH_A2_T__B_"),
            "expected JA overhead slash in mixed Action Reel"
        );
    }
}
