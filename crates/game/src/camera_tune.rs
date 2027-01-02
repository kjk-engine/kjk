//! The player's third-person camera as the options set it: how far back,
//! how high and how far to the side it stands, how wide it sees, how
//! closely it follows, and whether the own body fades when it comes close.
//! JA's camera (range 80, 16 over the eye, `cg_fov` 80, its damping) is the
//! default, each slider's default position giving JA's number exactly.
//!
//! The settings are the options' sliders, 0 to 1 (`camera.range`,
//! `camera.height`, `camera.shoulder`, `camera.fov`), a choice
//! (`camera.tracking`) and a check box (`camera.body_fade`); a preset
//! (`camera.preset`) sets the four sliders at once, and names the one they
//! match (`custom` when none). The melee camera (`camera.melee.…`) and the
//! guns' camera (`camera.gun.…`) each have the same four sliders and the
//! same presets. Each also has a check box (`camera.melee.same`,
//! `camera.gun.same`) that makes it use the default camera's settings
//! instead of its own.
//! Each camera's page also has Always Face Forward (`camera.face_forward`,
//! `camera.melee.face_forward`, `camera.gun.face_forward`, each on by
//! default) and First/Third Person (`camera.enter`, `camera.melee.enter`,
//! `camera.gun.enter`: `keep`, the default, `remember`, `first` or
//! `third`).
//! "Use Default Camera Settings" leaves both the weapon camera's own.
//! With the option off for the camera in use, the character stands still
//! while the mouse turns the camera around it, and faces the way it moves
//! once it moves. Locked on it always faces the enemy. A swing, a shot, a
//! block, a gun aimed, a Force power or a grenade readied turns it to face where
//! the camera looks (`CameraTune::stands_free`, `ATTACK_FACING`); moving
//! and jumping alone never do. A camera
//! coming into use starts in its First/Third Person: Keep Current View
//! stays in the view of the moment, as v0.25.0 did, and Remember is the view
//! that camera was last in (`camera.view`, `camera.melee.view`,
//! `camera.gun.view`), kept for each camera apart (`Enter`).
//!
//! The defaults are the camera overhaul's (#942): Camera Glide Steady,
//! Camera Sway off, Camera Follow Tight and Interaction Stepping on. Always
//! Face Forward is the exception: it is on, as in v0.25.0. v0.25.0's camera
//! is a choice the player turns on: Camera Glide Quick, Camera Sway on and
//! Camera Follow Loose. Quick has v0.25.0's speeds, but keeps the weapon's
//! camera through a swap, a grenade, an item, a lock and a mine. A file saved under older defaults moves to these
//! once (`retire_old_defaults`).

use bevy::prelude::*;

/// JA's numbers, each a slider's default.
const JA_RANGE: f32 = 80.0;
const JA_HEIGHT: f32 = sim::combat::mind::CROSSHAIR_ABOVE_EYE;
const JA_FOV: f32 = 80.0;

/// Each slider: its setting, its default position (as the settings keep
/// it), and how many units (or degrees) its whole travel spans. A slider
/// at its default gives JA's number; the ends give the nearest and
/// farthest the options allow.
struct Slider {
    key: &'static str,
    default: &'static str,
    ja: f32,
    span: f32,
}

impl Slider {
    fn default_share(&self) -> f32 {
        self.default.parse().unwrap_or(0.0)
    }

    fn value(&self, share: f32) -> f32 {
        self.ja + (share - self.default_share()) * self.span
    }
}

/// The range slider's setting (the zoom moves it).
pub(crate) const RANGE_KEY: &str = "camera.range";

/// 45 to 185 units back: the near end is where zooming in goes into the
/// own eyes (`zoomed`). No farther: a camera's line runs at most 63 units
/// off JA's in its command (`sim::combat::mind::AIM_STEP`), and the farther
/// back, the less of a lagging pitch that covers (20° at 185).
const RANGE: Slider = Slider {
    key: RANGE_KEY,
    default: "0.25",
    ja: JA_RANGE,
    span: 140.0,
};
/// The aim point 24 under to 56 over the eye.
const HEIGHT: Slider = Slider {
    key: "camera.height",
    default: "0.50",
    ja: JA_HEIGHT,
    span: 80.0,
};
/// 40 units to the left to 40 to the right (over the right shoulder).
const SHOULDER: Slider = Slider {
    key: "camera.shoulder",
    default: "0.50",
    ja: 0.0,
    span: 80.0,
};
/// 60° to 110° across a 4:3 screen, as JA's `cg_fov` says it, in either
/// camera.
const FOV: Slider = Slider {
    key: "camera.fov",
    default: "0.40",
    ja: JA_FOV,
    span: 50.0,
};

const SLIDERS: [&Slider; 4] = [&RANGE, &HEIGHT, &SHOULDER, &FOV];

pub(crate) const PRESET: &str = "camera.preset";
pub(crate) const TRACKING: &str = "camera.tracking";
pub(crate) const BODY_FADE: &str = "camera.body_fade";
/// How the camera moves between the default, melee and guns cameras
/// (`Glide`): `true`, `steady` or `false`.
pub(crate) const GLIDE: &str = "camera.glide";
/// Whether a change between first and third person glides (`true`; off,
/// the default, also while unset, cuts as v0.25.0 did). It glides into the
/// eyes and out of them, whether the game or the player changes the view
/// (`play_view::ViewGlide`).
pub(crate) const VIEW_GLIDE: &str = "camera.view_glide";
/// Whether the camera sways after a turn, as v0.25.0's camera did (`true`):
/// its place chases the view's, trailing a turn and swinging round after it
/// stops. Off (`false`, the default, also while unset), it turns with the
/// view at once, and eases back out after the level pulls it in
/// (`play_view::follow_camera`).
pub(crate) const SWAY: &str = "camera.sway";
/// Whether the watched character always faces where the camera looks with
/// its weapons put away (`true`, the default, also while unset), or stands
/// still while the camera turns around it until it moves (`false`:
/// `Orbit::standing`). The melee camera (`MELEE_FACE_FORWARD`) and the
/// guns' camera (`GUN_FACE_FORWARD`) each have their own, whether or not
/// they use the default camera's settings. Locked on, the character always
/// faces the enemy. With a grenade readied, it faces where the camera looks.
pub(crate) const FACE_FORWARD: &str = "camera.face_forward";
/// Always Face Forward while a melee weapon or the fists are readied.
pub(crate) const MELEE_FACE_FORWARD: &str = "camera.melee.face_forward";
/// Always Face Forward while a gun is readied.
pub(crate) const GUN_FACE_FORWARD: &str = "camera.gun.face_forward";
/// Which view each camera starts in as it comes into use (`Enter`): the
/// default camera's as the weapons are put away, the melee camera's as a
/// melee weapon or the fists are readied, the guns' as a gun is. Each is
/// its own camera's, whether or not it uses the default camera's settings.
pub(crate) const ENTER: &str = "camera.enter";
pub(crate) const MELEE_ENTER: &str = "camera.melee.enter";
pub(crate) const GUN_ENTER: &str = "camera.gun.enter";
/// The view each camera was in when it was last left or the view last
/// changed in it (`first` or `third`), for `Enter::Remember`. The default
/// camera's is the view the game starts in.
pub(crate) const VIEW: &str = "camera.view";
pub(crate) const MELEE_VIEW: &str = "camera.melee.view";
pub(crate) const GUN_VIEW: &str = "camera.gun.view";
/// The guns' camera preset.
pub(crate) const GUN: &str = "camera.gun";
/// Whether the guns use the default camera's settings (`true`) or their
/// own.
pub(crate) const GUN_SAME: &str = "camera.gun.same";
/// The melee camera's preset.
pub(crate) const MELEE_PRESET: &str = "camera.melee";
/// Whether melee weapons and the fists use the default camera's settings
/// (`true`) or their own.
pub(crate) const MELEE_SAME: &str = "camera.melee.same";

/// The presets: each one's name and where it puts the range, height,
/// shoulder and field of view sliders.
const PRESETS: [(&str, [&str; 4]); 4] = [
    (
        "ja",
        [RANGE.default, HEIGHT.default, SHOULDER.default, FOV.default],
    ),
    // 73 units back, 10 over the eye, 22 to the right.
    ("shoulder", ["0.20", "0.42", "0.78", FOV.default]),
    // KOTOR's own camera (`camerastyle.2da`'s first row): 3.2 m (126
    // units) back, higher, a field of view of 55° up and down (70° across
    // 4:3).
    ("kotor", ["0.58", "0.60", SHOULDER.default, "0.20"]),
    // 52 units back, 12 over the eye, 16 to the right.
    ("close", ["0.05", "0.45", "0.70", FOV.default]),
];

/// The guns' range slider's setting (the zoom moves it while a gun is
/// readied and the guns have their own camera).
pub(crate) const GUN_RANGE_KEY: &str = "camera.gun.range";
/// The melee camera's range slider's setting (the zoom moves it while a
/// melee weapon or the fists are readied and melee has its own camera).
pub(crate) const MELEE_RANGE_KEY: &str = "camera.melee.range";

/// A camera's four sliders, the preset they are named by, and the check
/// box that makes it use the default camera's settings instead, with that
/// check box's default (none for the default camera itself); the settings of
/// its own page that are its own whatever that check box says, with their
/// defaults (Always Face Forward, the view it starts in); and where it keeps
/// the view it was last in.
pub(crate) struct Profile {
    pub(crate) preset: &'static str,
    same: Option<(&'static str, &'static str)>,
    own: [(&'static str, &'static str); 2],
    pub(crate) view: &'static str,
    keys: [&'static str; 4],
    defaults: [&'static str; 4],
}

/// The default camera. The camera uses it while the watched character's
/// weapons are put away, and for every weapon whose camera uses the
/// default camera's settings.
pub(crate) const DEFAULT: Profile = Profile {
    preset: PRESET,
    same: None,
    own: [(FACE_FORWARD, "true"), (ENTER, "keep")],
    view: VIEW,
    keys: [RANGE.key, HEIGHT.key, SHOULDER.key, FOV.key],
    defaults: PRESETS[0].1,
};

/// The melee camera, for lightsabers, vibroblades, stun batons and the
/// fists. It uses the default camera's settings by default.
pub(crate) const MELEE: Profile = Profile {
    preset: MELEE_PRESET,
    same: Some((MELEE_SAME, "true")),
    own: [(MELEE_FACE_FORWARD, "true"), (MELEE_ENTER, "keep")],
    view: MELEE_VIEW,
    keys: [
        MELEE_RANGE_KEY,
        "camera.melee.height",
        "camera.melee.shoulder",
        "camera.melee.fov",
    ],
    defaults: PRESETS[0].1,
};

/// The guns' camera, for blasters. It has its own settings by default,
/// over the shoulder.
pub(crate) const GUNS: Profile = Profile {
    preset: GUN,
    same: Some((GUN_SAME, "false")),
    own: [(GUN_FACE_FORWARD, "true"), (GUN_ENTER, "keep")],
    view: GUN_VIEW,
    keys: [
        GUN_RANGE_KEY,
        "camera.gun.height",
        "camera.gun.shoulder",
        "camera.gun.fov",
    ],
    defaults: PRESETS[1].1,
};

const PROFILES: [&Profile; 3] = [&DEFAULT, &MELEE, &GUNS];

/// The camera in use: the default camera's with the weapons put away (a
/// grenade readied with them away too), the melee camera's while a melee
/// weapon or the fists are readied, the guns' while a gun is. It is the
/// camera whose Always Face Forward and starting view count, whether or not
/// it uses the default camera's settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kind {
    #[default]
    Default,
    Melee,
    Guns,
}

impl Kind {
    /// Its profile, which names its settings.
    pub(crate) fn profile(self) -> &'static Profile {
        match self {
            Kind::Default => &DEFAULT,
            Kind::Melee => &MELEE,
            Kind::Guns => &GUNS,
        }
    }
}

/// Which view a camera starts in as it comes into use (`ENTER`): the view
/// of the moment (`Keep`, the default, as v0.25.0 did), or the view it was
/// last in (`Remember`, kept at the profile's `view`), or always the own
/// eyes (`First`), or always the third-person camera (`Third`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Enter {
    #[default]
    Keep,
    Remember,
    First,
    Third,
}

impl Enter {
    /// The choice a setting names (`remember`, `first`, `third`; anything
    /// else is `Keep`).
    fn named(name: Option<&str>) -> Enter {
        match name {
            Some("remember") => Enter::Remember,
            Some("first") => Enter::First,
            Some("third") => Enter::Third,
            _ => Enter::Keep,
        }
    }
}

/// The guns' preset that an older settings file used for "the camera's
/// own framing" (`retire_same`).
const SAME: &str = "same";

impl Profile {
    /// Its framing as `value` reads its sliders (each unset its default).
    fn framing<'a>(&self, value: &impl Fn(&str) -> Option<&'a str>) -> Framing {
        Framing::at(std::array::from_fn(|i| {
            value(self.keys[i])
                .and_then(|text| text.parse::<f32>().ok())
                .unwrap_or_else(|| self.defaults[i].parse().unwrap_or(0.0))
                .clamp(0.0, 1.0)
        }))
    }

    /// Its own framing as `value` reads it, or none while its check box
    /// says it uses the default camera's settings.
    fn own_framing<'a>(&self, value: &impl Fn(&str) -> Option<&'a str>) -> Option<Framing> {
        let uses_default = self
            .same
            .is_some_and(|(key, default)| value(key).unwrap_or(default) == "true");
        (!uses_default).then(|| self.framing(value))
    }

    /// Its settings and their defaults.
    pub(crate) fn defaults(&self) -> impl Iterator<Item = (&'static str, &'static str)> {
        let preset = PRESETS.iter().find(|(_, shares)| *shares == self.defaults);
        let named = preset.map_or("custom", |(name, _)| name);
        self.same
            .into_iter()
            .chain(self.own)
            .chain(std::iter::once((self.preset, named)))
            .chain(self.keys.into_iter().zip(self.defaults))
    }

    /// The settings `name`'s preset sets: its sliders (none for a name no
    /// preset has).
    pub(crate) fn preset_values(&self, name: &str) -> Option<[(&'static str, &'static str); 4]> {
        let (_, shares) = PRESETS.iter().find(|(preset, _)| *preset == name)?;
        Some(std::array::from_fn(|i| (self.keys[i], shares[i])))
    }

    /// The preset its sliders as `value` reads them match, `custom` when
    /// none does.
    pub(crate) fn preset_named<'a>(&self, value: impl Fn(&str) -> Option<&'a str>) -> &'static str {
        let near = |key: &str, share: &str| {
            let set = value(key).and_then(|set| set.parse::<f32>().ok());
            set.is_some_and(|set| (set - share.parse::<f32>().unwrap_or(-1.0)).abs() < 0.005)
        };
        PRESETS
            .iter()
            .find(|(_, shares)| (0..4).all(|i| near(self.keys[i], shares[i])))
            .map_or("custom", |(name, _)| name)
    }
}

/// The profile whose preset setting `key` is.
pub(crate) fn preset_of(key: &str) -> Option<&'static Profile> {
    PROFILES.into_iter().find(|profile| profile.preset == key)
}

/// The profile one of whose sliders `key` is (moving one names its preset
/// again).
pub(crate) fn slider_of(key: &str) -> Option<&'static Profile> {
    PROFILES
        .into_iter()
        .find(|profile| profile.keys.contains(&key))
}

/// The camera page's glides and their defaults: how the camera glides
/// between the default, melee and guns cameras, and between first and
/// third person.
pub(crate) const GLIDES: [(&str, &str); 2] = [(GLIDE, "steady"), (VIEW_GLIDE, "false")];

/// Every camera setting and its default: how the camera glides between
/// cameras, how it follows, whether the body fades, and all three cameras.
/// The camera page's Default button puts all of them back.
pub(crate) fn defaults() -> impl Iterator<Item = (&'static str, &'static str)> {
    [(TRACKING, "tight"), (SWAY, "false"), (BODY_FADE, "true")]
        .into_iter()
        .chain(GLIDES)
        .chain(PROFILES.into_iter().flat_map(Profile::defaults))
}

/// The key of the camera defaults a settings file was saved under, and the
/// revision now (`retire_old_defaults`). A file without it was saved by
/// v0.25.0 or a v0.26.0 release candidate. Revision 1 had v0.25.0's camera
/// as its defaults. Revision 2 has the camera overhaul's, with Always Face
/// Forward on.
pub(crate) const REVISION: (&str, &str) = ("camera.revision", "2");

/// v0.25.0's defaults that differ from today's. v0.25.0 had no Camera
/// Glide, Camera Sway or Always Face Forward setting.
const V0_25_DEFAULTS: [(&str, &str); 1] = [(TRACKING, "ja")];

/// The v0.26.0 release candidates' defaults that differ from today's. Their
/// Camera Glide `true` is today's Steady.
const CANDIDATE_DEFAULTS: [(&str, &str); 2] = [(GLIDE, "true"), (FACE_FORWARD, "false")];

/// Revision 1's defaults (v0.25.0's camera) that differ from today's.
const REVISION_1_DEFAULTS: [(&str, &str); 4] = [
    (GLIDE, "true"),
    (TRACKING, "ja"),
    (SWAY, "true"),
    (ui::draw::INTERACTION_STEPPING, "false"),
];

/// Drops the defaults of the camera that saved a file from it, where they
/// differ from today's, so that today's defaults stand. Every version wrote
/// every setting whenever one changed, so a player who never chose these
/// has them in their file. Which camera saved it: `REVISION`'s revision
/// says, and a file without one was saved by a v0.26.0 release candidate
/// when it names Camera Sway, which only the candidates wrote without the
/// revision, else by v0.25.0. Each value is dropped on its own, so a value
/// that differs from the old default is the player's choice and stays.
/// True for every file without today's revision, which it is given, so
/// that it is saved with it and is not looked at again.
pub(crate) fn retire_old_defaults(read: &mut std::collections::BTreeMap<String, String>) -> bool {
    let old: &[(&str, &str)] = match read.get(REVISION.0).map(String::as_str) {
        Some(revision) if revision == REVISION.1 => return false,
        Some("1") => &REVISION_1_DEFAULTS,
        Some(_) => return false,
        None if read.contains_key(SWAY) => &CANDIDATE_DEFAULTS,
        None => &V0_25_DEFAULTS,
    };
    for (key, was) in old {
        if read.get(*key).is_some_and(|value| value == was) {
            read.remove(*key);
        }
    }
    read.insert(REVISION.0.into(), REVISION.1.into());
    true
}

/// An older settings file's guns preset `same` (the guns using the
/// camera's own framing) becomes the guns' check box turned on, and the
/// guns' preset is named again from their sliders. True when it changed
/// something.
pub(crate) fn retire_same(read: &mut std::collections::BTreeMap<String, String>) -> bool {
    if read.get(GUN).map(String::as_str) != Some(SAME) {
        return false;
    }
    let named = GUNS.preset_named(|key| {
        read.get(key).map(String::as_str).or_else(|| {
            let i = GUNS.keys.iter().position(|own| *own == key)?;
            Some(GUNS.defaults[i])
        })
    });
    read.insert(GUN.into(), named.into());
    read.insert(GUN_SAME.into(), "true".into());
    true
}

/// How closely the camera follows: JA's damping, a stiffer one (the
/// default), or none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tracking {
    Ja,
    #[default]
    Tight,
    Off,
}

impl Tracking {
    fn named(name: &str) -> Tracking {
        match name {
            "ja" => Tracking::Ja,
            "off" => Tracking::Off,
            _ => Tracking::Tight,
        }
    }

    /// The share of the way the aim point and the camera's place close on
    /// where they should be each 50 ms (JA's `cg_thirdPersonTargetDamp` and
    /// `cg_thirdPersonCameraDamp`); 1 is there at once.
    pub fn damps(self) -> (f32, f32) {
        match self {
            Tracking::Ja => (0.5, 0.3),
            Tracking::Tight => (0.8, 0.65),
            Tracking::Off => (1.0, 1.0),
        }
    }
}

/// How the camera moves between the default, melee and guns cameras as
/// the watched character readies, swaps and puts away weapons (`GLIDE`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Glide {
    /// Quick, at v0.25.0's speeds (`true`): into a weapon's camera briskly
    /// and back out at leisure as the weapon is put away. Like `Steady`, it
    /// goes straight from one weapon's camera to the other on a swap, and
    /// stays in the weapon's camera while the weapon is tucked away for a
    /// grenade, an item in use or a lock picked. Unlike `Steady`, it does not
    /// go to the melee camera for a grenade readied with the weapons away
    /// (`play_view::glide_in_out`).
    On,
    /// The camera overhaul's glide (`steady`, also while unset): into a
    /// weapon's camera and back out in step with the weapon's put-away
    /// animation, straight from one weapon's camera to the other's, and
    /// kept through a grenade, an item in use or a lock picked.
    #[default]
    Steady,
    /// No glide (`false`): the camera jumps to where the steady glide would
    /// end, at the moment it would start.
    Off,
}

impl Glide {
    fn named(name: &str) -> Glide {
        match name {
            "true" => Glide::On,
            "false" => Glide::Off,
            _ => Glide::Steady,
        }
    }
}

/// While the watched character aims a blaster, the camera's field of view
/// narrows to 75% of the framing's.
pub(crate) const AIM_FOV: f32 = 0.75;

/// The sights' zoom against the default camera: the field of view a gun
/// aimed down its sights shows, as a share of the default camera's (JA's
/// 80° across). The aimed turn follows it (`pad::aimed_turn`), so aiming
/// crosses the screen as fast in every camera: in the KOTOR preset (70°),
/// whose sights show 52.5°, it turns as much slower as its view is
/// narrower. In the default camera it is `AIM_FOV`.
pub(crate) fn aimed_zoom(tune: Option<&CameraTune>) -> f32 {
    let fov = tune.map_or(JA_FOV, |tune| tune.gun.unwrap_or(tune.framing).fov);
    fov * AIM_FOV / JA_FOV
}
/// While the watched character aims, the camera comes in to 80% of the
/// framing's range. With the guns' default framing, the character's head,
/// gun-side shoulder and raised gun stay in view at the left of the screen.
pub(crate) const AIM_RANGE: f32 = 0.8;
/// While the watched character aims, the camera moves out to 130% of the
/// framing's shoulder offset. The body stays clear of the reticle, and the
/// raised gun shows beside the head rather than behind it.
pub(crate) const AIM_SHOULDER: f32 = 1.3;

/// Where the camera stands and how wide it sees (units, degrees).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Framing {
    pub range: f32,
    /// The aim point over the eye.
    pub height: f32,
    /// To the right of the view's line (left below 0).
    pub shoulder: f32,
    /// Across a 4:3 screen.
    pub fov: f32,
}

impl Framing {
    /// The sliders at `shares` (range, height, shoulder, field of view).
    fn at(shares: [f32; 4]) -> Framing {
        let [range, height, shoulder, fov] = std::array::from_fn(|i| SLIDERS[i].value(shares[i]));
        Framing {
            range,
            height,
            shoulder,
            fov,
        }
    }

    /// `share` of the way from `self` to `to`.
    pub fn toward(self, to: Framing, share: f32) -> Framing {
        let mix = |a: f32, b: f32| a + (b - a) * share;
        Framing {
            range: mix(self.range, to.range),
            height: mix(self.height, to.height),
            shoulder: mix(self.shoulder, to.shoulder),
            fov: mix(self.fov, to.fov),
        }
    }

    /// The framing while the watched character aims: `share` of the way to
    /// the aimed framing.
    pub fn aimed(self, share: f32) -> Framing {
        let aiming = Framing {
            range: self.range * AIM_RANGE,
            shoulder: self.shoulder * AIM_SHOULDER,
            fov: self.fov * AIM_FOV,
            ..self
        };
        self.toward(aiming, share)
    }

    /// The field of view up and down (degrees) for a view whose JA field
    /// of view (80) is `ja_vertical`: JA's across 4:3 as this framing has
    /// it.
    pub fn vertical_fov(&self, ja_vertical: f32) -> f32 {
        let vertical = |across: f32| ((across / 2.0).to_radians().tan() * 0.75).atan() * 2.0;
        ja_vertical * vertical(self.fov) / vertical(JA_FOV)
    }
}

/// The camera the options ask for.
#[derive(Resource, Debug, Clone, Copy, PartialEq)]
pub struct CameraTune {
    /// The default camera's framing.
    pub framing: Framing,
    /// While a melee weapon or the fists are readied in the watched
    /// character's hands (none: `framing`).
    pub melee: Option<Framing>,
    /// While a gun is readied in the watched character's hand (none:
    /// `framing`).
    pub gun: Option<Framing>,
    /// How the camera moves between the default, melee and guns cameras.
    pub glide: Glide,
    /// Whether a change between first and third person glides
    /// (`VIEW_GLIDE`).
    pub view_glide: bool,
    pub tracking: Tracking,
    pub body_fade: bool,
    /// Whether the watched character always faces where the camera looks
    /// with its weapons put away (`FACE_FORWARD`, on unless set to
    /// `false`); off, it stands still while the camera turns around it
    /// until it moves. The melee and guns cameras have their own
    /// (`faces_forward`).
    pub face_forward: bool,
    pub melee_face_forward: bool,
    pub gun_face_forward: bool,
    /// The view each camera starts in as it comes into use: the default
    /// camera's, the melee camera's and the guns' (`enters`).
    pub enter: [Enter; 3],
    /// Whether the camera sways after a turn (`SWAY`, off unless set to
    /// `true`).
    pub sway: bool,
}

impl Default for CameraTune {
    fn default() -> CameraTune {
        CameraTune::from_settings(|_| None)
    }
}

impl CameraTune {
    /// From the settings `value` reads (none: each default).
    pub fn from_settings<'a>(value: impl Fn(&str) -> Option<&'a str>) -> CameraTune {
        CameraTune {
            framing: DEFAULT.framing(&value),
            melee: MELEE.own_framing(&value),
            gun: GUNS
                .own_framing(&value)
                .filter(|_| value(GUN) != Some(SAME)),
            glide: Glide::named(value(GLIDE).unwrap_or("steady")),
            view_glide: value(VIEW_GLIDE) == Some("true"),
            tracking: Tracking::named(value(TRACKING).unwrap_or("tight")),
            body_fade: value(BODY_FADE).is_none_or(|on| on != "false"),
            face_forward: value(FACE_FORWARD).is_none_or(|on| on != "false"),
            melee_face_forward: value(MELEE_FACE_FORWARD).is_none_or(|on| on != "false"),
            gun_face_forward: value(GUN_FACE_FORWARD).is_none_or(|on| on != "false"),
            enter: [ENTER, MELEE_ENTER, GUN_ENTER].map(|key| Enter::named(value(key))),
            sway: value(SWAY) == Some("true"),
        }
    }

    /// Whether the watched character always faces where camera `kind`
    /// looks (its Always Face Forward).
    pub fn faces_forward(&self, kind: Kind) -> bool {
        match kind {
            Kind::Default => self.face_forward,
            Kind::Melee => self.melee_face_forward,
            Kind::Guns => self.gun_face_forward,
        }
    }

    /// The view camera `kind` starts in as it comes into use.
    pub fn enters(&self, kind: Kind) -> Enter {
        self.enter[kind as usize]
    }

    /// Whether the character may stand while the camera turns around it,
    /// facing the way it moves, with camera `kind` in use: only with that
    /// camera's Always Face Forward off. Locked on (`locked`) it always
    /// faces the enemy, whatever the option says. With a grenade readied, a
    /// Force power in use, a swing or a shot it faces where the camera looks
    /// meanwhile (`Orbit::facing`).
    pub fn stands_free(&self, kind: Kind, locked: bool) -> bool {
        !(self.faces_forward(kind) || locked)
    }
}

impl Enter {
    /// Whether a camera coming into use starts in the own eyes: always for
    /// `First`, never for `Third`, for `Keep` the view now (`now`), and for
    /// `Remember` the view the camera was last in (`kept`), else the view
    /// now.
    pub fn first_person(self, kept: Option<bool>, now: bool) -> bool {
        match self {
            Enter::Keep => now,
            Enter::First => true,
            Enter::Third => false,
            Enter::Remember => kept.unwrap_or(now),
        }
    }
}

/// The range slider's share after a zoom `steps` in (out below 0): a
/// twentieth of its travel (10 units) a step. `None` when it is at the near
/// end already and zooms further in: the own eyes take over.
pub(crate) fn zoomed(range_share: Option<&str>, steps: f32) -> Option<String> {
    let now = range_share
        .and_then(|text| text.parse::<f32>().ok())
        .unwrap_or_else(|| RANGE.default_share())
        .clamp(0.0, 1.0);
    if steps > 0.0 && now <= 0.0 {
        return None;
    }
    Some(format!("{:.2}", (now - steps * ZOOM_STEP).clamp(0.0, 1.0)))
}

/// A zoom step's share of the range slider.
const ZOOM_STEP: f32 = 0.05;

/// The range slider's near end, where zooming out of the own eyes comes
/// back to.
pub(crate) const NEAREST: &str = "0.00";

/// How long the sim may take to undo a turn asked of the character
/// (`Orbit::asked`, seconds).
const ASKED_FOR: f32 = 0.25;

/// The camera turned around the character while the orbit key is held
/// (degrees over the view: yaw to the left, pitch down), easing back
/// behind it once let go, or while the character stands (`standing`),
/// staying where it is turned; and the zoom asked for and not taken yet
/// (steps, in above 0).
#[derive(Resource, Debug, Default)]
pub struct Orbit {
    pub yaw: f32,
    pub pitch: f32,
    pub held: bool,
    /// The third-person camera has the view (`play_view` says so each
    /// frame): the orbit key does nothing in a conversation or a fixed
    /// camera.
    pub(crate) free: bool,
    /// The player looks through the own eyes (`play_view` says so each
    /// frame). The orbit key then turns the head alone, up to
    /// `FREE_LOOK_YAW` either way (free look).
    /// The body keeps facing where it faced.
    pub(crate) first: bool,
    /// The shoulder on the other side (`Action::SwapShoulder`).
    pub(crate) swapped: bool,
    zoom: f32,
    /// A run's commands hold the orbit, turning to this yaw and pitch
    /// (`script`).
    scripted: Option<[f32; 2]>,
    /// The character may stand still while the camera turns around it
    /// (`play_view` says so each frame): the third-person camera has the
    /// view, and the camera in use (the default camera's, the melee
    /// camera's or the guns') has Always Face Forward off, with no lock-on
    /// (`CameraTune::stands_free`). It still faces where the camera looks
    /// meanwhile for what it aims (`facing`).
    pub(crate) may_stand: bool,
    /// The character stands still while the mouse (a pad's right stick, a
    /// run's `ui look`) turns the camera around it, not the character
    /// (`PlayerInput::read`). It ends as the character moves.
    pub(crate) standing: bool,
    /// The character moves with the keys or the left stick while it may
    /// stand: it faces the way they point from where the camera looks, and
    /// runs forward that way, never backward or aside (`PlayerInput::read`
    /// sends their push as forward only).
    pub(crate) running: bool,
    /// A walk to a target, or a revive's hold, steers the character in the
    /// player's place while it may stand and no key or stick moves it
    /// (`target_view::steer`). The walk turns the character itself, so the
    /// orbit hands it no turn. The orbit takes the camera's real turn from
    /// the view instead, as the walk turns the view
    /// (`play_view::settle_orbit`).
    pub(crate) walking: bool,
    /// The power wheel is open, or the orbit key held with no run under way,
    /// while the character may stand: a walk to a target may turn the view
    /// meanwhile, and the orbit takes the camera's real turn from it
    /// (`play_view::settle_orbit`).
    pub(crate) settles: bool,
    /// The turns to where the camera looks asked of the character while it
    /// attacks, blocks or aims (`facing`) and not undone by the sim: how long
    /// ago (seconds) and how far (degrees: yaw to the left, pitch down).
    asked: Vec<(f32, Vec2)>,
    /// The orbit's turn belongs to standing or running (`may_stand`), and
    /// goes to the character once it may stand no longer.
    pub(crate) loose: bool,
    /// The turn the character takes this frame (x to the right, y down, as
    /// `Look::turn` takes them): as it starts to move, or the keys point
    /// another way, it faces the way they point from where the camera
    /// looks; as it may stand no longer, it faces where the camera looks.
    /// The camera stays where it was either way (`play_view` holds its
    /// heading while the view catches up).
    pub(crate) hand: Vec2,
    /// The mouse's (the right stick's) turn this frame, as `hand`, of the
    /// character or of the camera around it: the camera holding its
    /// heading through a hand turns with it (`play_view`).
    pub(crate) turned: Vec2,
    /// The camera glides into the own eyes (`play_view::ViewGlide`): the turn
    /// around the character is handed to the character at once, and the
    /// mouse turns the character, also while the orbit key is held, so the
    /// glide ends looking where the camera looked.
    pub(crate) entering: bool,
    /// The orbit key is held while the camera glides into the own eyes
    /// (`entering`). The right stick's push up or down was zooming the camera
    /// in, so it does not turn the character's view up or down.
    pub(crate) zooming_in: bool,
    /// Seconds left in which a swing, a shot or a Force power keeps the
    /// character facing where the camera looks while it may stand
    /// (`ATTACK_FACING`).
    pub(crate) attacking: f32,
    /// The character has a grenade readied or a Force power of its own under
    /// way (`play_view` says so each frame).
    pub(crate) aimed: bool,
    /// A walk to a target or a revive's hold steers the character this
    /// frame, with no movement key or stick held. It drops any turn handed
    /// to the character (`target_view::steer`).
    pub(crate) piloted: bool,
    /// The character can block with what it has in hand
    /// (`sim_host::InHand::blocks`). Without that, Block held does nothing,
    /// and the button Block shares with the alternate attack makes the
    /// attack. `play_view` says so while the character may stand.
    pub(crate) blocks: bool,
    /// The character faces where the camera looks this frame although it may
    /// stand: it attacks or did a moment ago (`attacking`), or aims
    /// (`aimed`). Never with the orbit key held, which turns nothing.
    pub(crate) facing: bool,
}

/// How long after an attack button is let go the character keeps facing
/// where the camera looks while it may stand (seconds): a swing or a
/// shot goes where the camera looks, and the swing ends facing there.
/// Moving and jumping alone still turn it the way it goes.
const ATTACK_FACING: f32 = 0.6;

/// How fast a run's commands turn the orbit (degrees a second).
const SCRIPT_TURN: f32 = 120.0;

/// The farthest the orbit pitches the camera over or under the view.
const ORBIT_PITCH: f32 = 60.0;
/// How far the head turns either way from where the body faces while the
/// player looks around through the own eyes (degrees, free look).
const FREE_LOOK_YAW: f32 = 100.0;
/// Let go, the orbit closes this share of its way back each second: behind
/// the character again in about a sixth of a second.
const ORBIT_RETURN: f32 = 6.0;
/// Under this (degrees) the way back is done.
const ORBIT_DONE: f32 = 0.1;
/// Zoom steps per degree the pad's right stick pushes up or down while the
/// orbit is held.
const PAD_ZOOM: f32 = 0.05;

impl Orbit {
    /// Works out `facing` from what the player presses and uses (`bar`).
    ///
    /// A walk to a target or a revive's hold (`pilot`), with no movement key
    /// or stick held, steers the character itself and drops any turn handed
    /// to it, a block, a kick or a Force power with it
    /// (`sim::target::steer`). Only what ends the walk turns the character
    /// then.
    fn face(
        &mut self,
        actions: &crate::pad::Actions,
        bar: Option<&crate::hud_api::BarUse>,
        pilot: Option<&crate::target_view::Autopilot>,
    ) {
        let pilot = pilot.filter(|_| self.piloted);
        let attacking = match pilot {
            Some(pilot) => ends_walk(actions, bar, pilot.breaks, self.blocks),
            None => attacks(actions, bar, self.blocks),
        };
        if attacking {
            self.attacking = ATTACK_FACING;
        } else if pilot.is_some() {
            self.attacking = 0.0;
        }
        self.facing = self.attacking > 0.0 || self.aimed && pilot.is_none();
    }

    /// Hands the camera's turn around the character to the character, while
    /// the third-person camera has the view: it turns to face where the
    /// camera looks, and the camera stays put.
    fn hand_over(&mut self) {
        if self.free {
            self.hand = Vec2::new(-self.yaw, self.pitch);
        }
        self.yaw = 0.0;
        self.pitch = 0.0;
    }

    /// What the right stick's `turn` (degrees) turns the view or the camera by
    /// (`zooming_in`).
    pub(crate) fn pad_turn(&self, turn: Vec2) -> Vec2 {
        if self.zooming_in {
            Vec2::new(turn.x, 0.0)
        } else {
            turn
        }
    }

    /// How much of `back` (degrees: yaw to the left, pitch down) the sim took
    /// from the turns asked of a character that attacks, blocks or aims
    /// (`asked`). This frame's turn is asked first. What is taken back is asked
    /// no longer.
    pub(crate) fn undone(&mut self, back: Vec2) -> Vec2 {
        if !self.facing {
            self.asked.clear();
            return Vec2::ZERO;
        }
        let now = Vec2::new(-self.hand.x - self.turned.x, self.hand.y + self.turned.y);
        if now != Vec2::ZERO {
            self.asked.push((0.0, now));
        }
        let mut left = back;
        for (_, asked) in &mut self.asked {
            let taken = Vec2::from_array(std::array::from_fn(|i| {
                left[i].clamp(asked[i].min(0.0), asked[i].max(0.0))
            }));
            *asked -= taken;
            left -= taken;
        }
        back - left
    }

    /// Drops the camera's turn around the character as the view cuts to the
    /// own eyes. The character keeps its facing, so the next frame's `steer`
    /// hands it nothing, also while it runs. The orbit is the head's free look
    /// from that frame on, so a lock-on's turn of the third-person camera does
    /// not reach it.
    pub(crate) fn drop_turn(&mut self) {
        self.first = true;
        self.yaw = 0.0;
        self.pitch = 0.0;
        self.free = false;
        self.may_stand = false;
        self.loose = false;
        self.standing = false;
        self.running = false;
    }

    /// A run's request (`ui camera …`): `orbit YAW PITCH` holds the orbit
    /// and turns it there, `orbit off` lets it go, `zoom STEPS` zooms (in
    /// above 0). False for anything else.
    pub(crate) fn script(&mut self, words: &[&str]) -> bool {
        let number = |word: &str| word.parse::<f32>().ok();
        match words {
            ["orbit", "off"] => self.scripted = None,
            ["orbit", yaw, pitch] => match (number(yaw), number(pitch)) {
                (Some(yaw), Some(pitch)) => self.scripted = Some([around(yaw), pitch]),
                _ => return false,
            },
            ["zoom", steps] => match number(steps) {
                Some(steps) => self.zoom += steps,
                None => return false,
            },
            _ => return false,
        }
        true
    }

    /// The whole zoom steps asked for (in above 0), the rest kept.
    pub(crate) fn take_zoom(&mut self) -> f32 {
        let whole = self.zoom.trunc();
        self.zoom -= whole;
        whole
    }
}

/// `degrees` within half a turn either way, so the way back is the short
/// one.
pub(crate) fn around(degrees: f32) -> f32 {
    (degrees + 180.0).rem_euclid(360.0) - 180.0
}

/// The input the camera reads this frame.
#[derive(bevy::ecs::system::SystemParam)]
pub(crate) struct CameraInput<'w, 's> {
    actions: Option<Res<'w, crate::pad::Actions>>,
    feel: Option<Res<'w, crate::settings::MouseFeel>>,
    motion: Option<Res<'w, bevy::input::mouse::AccumulatedMouseMotion>>,
    wheel: MessageReader<'w, 's, bevy::input::mouse::MouseWheel>,
    screens: Option<Res<'w, crate::ui_view::UiOpen>>,
    power_wheel: Option<Res<'w, crate::hud_api::ActionWheelState>>,
    cursors: Query<'w, 's, &'static bevy::window::CursorOptions, With<bevy::window::PrimaryWindow>>,
    autopilot: Option<Res<'w, crate::target_view::Autopilot>>,
    lock: Option<Res<'w, crate::hud_api::ActionLockState>>,
    modes: Option<Res<'w, crate::combat_modes::ActiveModeCapabilities>>,
    presented: Option<Res<'w, crate::sim_host::PresentedSnapshot>>,
    bar: Option<Res<'w, crate::hud_api::BarUse>>,
}

/// Whether the player moves the character this frame: a movement key held,
/// the left stick pushed, or a walk to a target under way (`target_view`).
pub(crate) fn moving(actions: &crate::pad::Actions, walking: bool) -> bool {
    use crate::settings::Action;
    let keys = [
        Action::Forward,
        Action::Backward,
        Action::Left,
        Action::Right,
    ];
    walking || actions.stick != Vec2::ZERO || keys.into_iter().any(|key| actions.held(key))
}

/// Whether the player attacks, blocks, aims, or uses a Force power or the
/// wrist launcher this frame (`bar`: the action bar's and the power wheel's
/// use), which turns a character standing free of the camera to face where
/// the camera looks. Block counts only for a character that can block
/// (`blocks`).
fn attacks(
    actions: &crate::pad::Actions,
    bar: Option<&crate::hud_api::BarUse>,
    blocks: bool,
) -> bool {
    use crate::settings::Action;
    let keys = [
        Action::Attack,
        Action::AltAttack,
        Action::Aim,
        Action::Kick,
        Action::DuelAltAttack,
    ];
    let used = bar.is_some_and(|bar| {
        bar.buttons & sim::input::buttons::FORCE_POWER != 0 || bar.holds & sim::holds::LAUNCHER != 0
    });
    used || blocks && actions.held(Action::Block) || keys.into_iter().any(|key| actions.held(key))
}

/// Whether an attack ends a walk to a target or a revive's hold this frame
/// (`sim::target::steer`): the attack keys do, and a Force power from the
/// action bar or the power wheel where it ends it (`breaks`). A medpac, a stim
/// or a shield ends a revive too, but turns the character no more than it does
/// at any other time, so it does not count here. The alternate attack's key does
/// not while it blocks instead (`sim_host::share_button`): shared with
/// Block, it attacks only for a character that cannot block (`blocks`).
fn ends_walk(
    actions: &crate::pad::Actions,
    bar: Option<&crate::hud_api::BarUse>,
    breaks: u16,
    blocks: bool,
) -> bool {
    use crate::settings::Action;
    let shared = actions.block_shared && actions.held(Action::Block);
    actions.held(Action::Attack)
        || actions.held(Action::DuelAltAttack)
        || actions.held(Action::AltAttack) && (!blocks || !shared)
        || bar.is_some_and(|bar| bar.buttons & breaks & sim::input::buttons::FORCE_POWER != 0)
}

/// The way the movement keys or the left stick move the character this
/// frame, degrees from where the camera looks (to the left above 0, back
/// toward the camera at 180), none while they do not move it.
fn going(actions: &crate::pad::Actions) -> Option<f32> {
    use crate::settings::Action;
    let key = |action| f32::from(u8::from(actions.held(action)));
    let ahead = key(Action::Forward) - key(Action::Backward) + actions.stick.y;
    let right = key(Action::Right) - key(Action::Left) + actions.stick.x;
    (ahead != 0.0 || right != 0.0).then(|| (-right).atan2(ahead).to_degrees())
}

/// The orbit and the zoom from this frame's input: the zoom keys; with the
/// orbit held, the mouse turning the camera around (a pad's right stick
/// across, its push up or down zooming) and the wheel zooming. While the
/// character may stand (`Orbit::may_stand`) and does not move, the mouse
/// turns the camera around it too, and the camera stays there; as it moves,
/// it faces the way the keys point from where the camera looks and runs
/// forward; once it may stand no longer, it faces where the camera looks
/// (`Orbit::hand`).
pub(crate) fn steer(mut input: CameraInput, time: Res<Time>, mut orbit: ResMut<Orbit>) {
    use crate::settings::Action;
    let wheel = crate::hud_api::wheel_turned(&mut input.wheel);
    orbit.hand = Vec2::ZERO;
    orbit.turned = Vec2::ZERO;
    orbit.walking = false;
    orbit.settles = false;
    orbit.zooming_in = false;
    let passed = time.delta_secs();
    orbit.asked.retain_mut(|(ago, _)| {
        *ago += passed;
        *ago < ASKED_FOR
    });
    orbit.facing = false;
    orbit.piloted = (input.autopilot.as_deref()).is_some_and(|pilot| pilot.command.is_some())
        && (input.actions.as_deref()).is_none_or(|actions| going(actions).is_none());
    orbit.attacking = (orbit.attacking - time.delta_secs()).max(0.0);
    if let Some(to) = orbit.scripted {
        let most = SCRIPT_TURN * time.delta_secs();
        orbit.held = true;
        orbit.standing = false;
        orbit.running = false;
        orbit.yaw += (to[0] - orbit.yaw).clamp(-most, most);
        orbit.pitch += (to[1].clamp(-ORBIT_PITCH, ORBIT_PITCH) - orbit.pitch).clamp(-most, most);
        return;
    }
    // While a Classic KOTOR camera rig (`ModeCaps::KOTOR_RIG`) or a minigame
    // owns the view, disable JA free-orbit and Always-Face-Forward-off
    // `orbit.running` so movement keys (`A`/`D`/`S`) and mouse look reach the
    // simulation untouched instead of being rewritten to `forward_only` or
    // eaten by standing camera orbit.
    let kotor_rig = input
        .modes
        .as_deref()
        .is_some_and(|m| m.has(sim::hooks::ModeCaps::KOTOR_RIG));
    let in_minigame = input
        .presented
        .as_deref()
        .is_some_and(|p| p.0.current().minigame.is_some());
    if kotor_rig || in_minigame {
        orbit.held = false;
        orbit.standing = false;
        orbit.running = false;
        orbit.loose = false;
        orbit.yaw = 0.0;
        orbit.pitch = 0.0;
        return;
    }
    let open = input.screens.as_ref().is_some_and(|open| open.0);
    let Some(actions) = input.actions.as_deref().filter(|_| !open) else {
        orbit.held = false;
        orbit.standing = false;
        orbit.running = false;
        return;
    };
    // The open power wheel takes the mouse, the stick and the keys from the
    // camera. An attack, a power that waited in the wheel's queue or a glide
    // into the own eyes still turns the character.
    if input.power_wheel.as_ref().is_some_and(|wheel| wheel.open) {
        orbit.held = false;
        orbit.standing = false;
        orbit.running = false;
        orbit.settles = orbit.may_stand;
        orbit.face(actions, input.bar.as_deref(), input.autopilot.as_deref());
        if orbit.facing && orbit.loose || orbit.entering {
            orbit.loose = false;
            orbit.hand_over();
        }
        return;
    }
    orbit.zoom += f32::from(u8::from(actions.pressed(Action::ZoomIn)))
        - f32::from(u8::from(actions.pressed(Action::ZoomOut)));
    orbit.swapped ^= actions.pressed(Action::SwapShoulder);
    // The wheel zooms with the orbit key held in either camera (out of the
    // own eyes too). The camera turns around in the third person's. Through
    // the own eyes the head turns (free look), and the stick's push up or
    // down turns it up or down rather than zooming.
    // Locked on, the orbit key does nothing in the third person's camera,
    // and the mouse and the right stick do not turn that camera: it follows
    // the enemy (`lock_on`). The free look through the own eyes still turns
    // the head.
    let locked = input.lock.as_deref().is_some_and(|lock| lock.on);
    let key =
        (actions.held(Action::Orbit) || actions.held(Action::FreeLook)) && (!locked || orbit.first);
    if key {
        orbit.zoom += wheel;
    }
    orbit.held = (orbit.free || orbit.first) && key && !orbit.entering;
    orbit.zooming_in = key && orbit.entering;
    let mouse = || {
        crate::sim_host::mouse_look(
            input.motion.as_deref(),
            input.feel.as_deref(),
            crate::sim_host::grabbed(input.cursors.iter()),
        )
    };
    if orbit.held && !orbit.free {
        // Through the own eyes: the head alone turns, up to `FREE_LOOK_YAW`
        // either way.
        orbit.standing = false;
        orbit.running = false;
        let mouse = mouse();
        orbit.yaw = (orbit.yaw - mouse.x - actions.turn.x).clamp(-FREE_LOOK_YAW, FREE_LOOK_YAW);
        orbit.pitch = (orbit.pitch + mouse.y + actions.turn.y).clamp(-ORBIT_PITCH, ORBIT_PITCH);
        return;
    }
    if orbit.held {
        let mouse = mouse();
        orbit.standing = false;
        // A run under way goes on as it was while the camera is looked
        // around: the character keeps its facing and runs on forward
        // (`running`, `PlayerInput::read`), not along the keys from its own
        // facing, which would turn it round.
        let walking = (input.autopilot.as_deref()).is_some_and(|pilot| pilot.command.is_some());
        orbit.running = orbit.running && orbit.may_stand && moving(actions, walking);
        // The turn made with the key is the free camera's. Let go, the camera
        // stays there, or an attack still held turns the character to it.
        if orbit.may_stand {
            orbit.settles = !orbit.running;
            orbit.loose = true;
            orbit.attacking = 0.0;
        }
        orbit.turned = Vec2::new(mouse.x + actions.turn.x, mouse.y);
        orbit.yaw = around(orbit.yaw - mouse.x - actions.turn.x);
        orbit.pitch = (orbit.pitch + mouse.y).clamp(-ORBIT_PITCH, ORBIT_PITCH);
        orbit.zoom -= actions.turn.y * PAD_ZOOM;
        return;
    }
    // Locked on, the character faces the enemy and the camera turns round
    // it to the lock's own yaw, which follows the enemy with some give
    // (`lock_on::LockOn::orbit`).
    // Through the own eyes the orbit is the head's free look, which the lock
    // leaves alone.
    let lock_orbit = (input.lock.as_deref())
        .and_then(|lock| lock.orbit)
        .filter(|_| !orbit.first);
    if let Some(yaw) = lock_orbit {
        orbit.yaw = yaw;
        // The orbit's tilt eases out, as it does behind the character,
        // rather than dropping to level in one frame as the lock starts.
        let back = (time.delta_secs() * ORBIT_RETURN).min(1.0);
        orbit.pitch -= orbit.pitch * back;
        if orbit.pitch.abs() < ORBIT_DONE {
            orbit.pitch = 0.0;
        }
        orbit.standing = false;
        orbit.running = false;
        orbit.loose = false;
        return;
    }
    let walking = (input.autopilot.as_deref()).is_some_and(|pilot| pilot.command.is_some());
    orbit.turned = if locked {
        Vec2::ZERO
    } else {
        mouse() + orbit.pad_turn(actions.turn) + actions.look
    };
    orbit.running = false;
    // A swing, a shot, a block, a gun aimed, or a Force power or the wrist
    // launcher used from the action bar or the power wheel turns the
    // character to face where the camera looks, as with Always Face Forward
    // on, until a moment after the buttons are let go. So do a grenade
    // readied and a Force power under way, for as long as they last. Then the camera turns around it again. The sim
    // picks whom a push or a grip takes as the button goes down, so the turn
    // is made in the same frame.
    orbit.face(actions, input.bar.as_deref(), input.autopilot.as_deref());
    if orbit.may_stand && !orbit.facing {
        orbit.loose = true;
        orbit.standing = !moving(actions, walking);
        if orbit.standing {
            // Standing, the mouse and the right stick turn the camera
            // around the character, and it stays where they leave it.
            let turn = orbit.turned;
            orbit.yaw = around(orbit.yaw - turn.x);
            orbit.pitch = (orbit.pitch + turn.y).clamp(-ORBIT_PITCH, ORBIT_PITCH);
            return;
        }
        // Moving, the character faces the way the keys or the stick point
        // from where the camera looks, and runs forward that way
        // (`running`, `PlayerInput::read`): never backward or aside. The
        // camera turns around it as far the other way, so it stays put; the
        // mouse turns both.
        let way = going(actions);
        orbit.running = way.is_some();
        // While lock-on brings the camera back behind the character, the
        // character runs on along its own facing and the camera keeps
        // turning and levelling (`lock_on::recentre`). Nothing is handed
        // to the character until the camera is behind it, or the move
        // would cut the turn short and keep the camera's tilt.
        if input.lock.as_deref().is_some_and(|lock| lock.recentring) {
            return;
        }
        // A walk to a target with no key or stick held steers the character
        // in the player's place, and its own turn replaces any turn handed
        // to the character (`target_view::steer`). The orbit hands it
        // nothing and keeps the camera where it is. The camera's real turn
        // from the view the walk turns reaches the orbit meanwhile
        // (`play_view::settle_orbit`), so a key pressed during the walk or
        // just after it aims from where the camera looks.
        let Some(way) = way else {
            orbit.walking = true;
            return;
        };
        let turn = around(way + orbit.yaw);
        // The camera stays put by turning back only as far as the character
        // was turned. A turn too small to hand over is kept, so a slow sweep
        // of the stick adds up until it turns the character.
        if turn.abs() > ORBIT_DONE || orbit.pitch != 0.0 {
            orbit.hand = Vec2::new(-turn, orbit.pitch);
            orbit.yaw = -way;
        }
        orbit.pitch = 0.0;
        return;
    }
    orbit.standing = false;
    let turned = orbit.entering && (orbit.yaw != 0.0 || orbit.pitch != 0.0);
    if std::mem::take(&mut orbit.loose) || turned {
        // The character may stand no longer (an attack, a grenade readied, a
        // lock-on, or a camera with Always Face Forward on in use): it turns
        // to face where the camera looks, and the camera stays put. Once another camera has the view (a
        // conversation's, the own eyes), the character keeps its facing
        // and the third-person camera comes back behind it.
        orbit.hand_over();
        return;
    }
    let back = (time.delta_secs() * ORBIT_RETURN).min(1.0);
    orbit.yaw -= orbit.yaw * back;
    orbit.pitch -= orbit.pitch * back;
    if orbit.yaw.abs() < ORBIT_DONE && orbit.pitch.abs() < ORBIT_DONE {
        orbit.yaw = 0.0;
        orbit.pitch = 0.0;
    }
}

/// How near the third-person camera stands to the own character's eye
/// (units), this frame: none while another camera has the view (the own
/// eyes, a conversation's, a fixed one). `play_view` says it.
#[derive(Resource, Debug, Default)]
pub struct OwnNear(pub Option<(sim::SimId, f32)>);

/// Nearer than this to the eye (units) the own body starts to fade, and
/// at this it is as faint as it goes (`FAINTEST`): a camera pressed into
/// it by a wall shows through it, not its insides.
const FADE_FROM: f32 = 28.0;
const FADE_TO: f32 = 10.0;
const FAINTEST: f32 = 0.15;

/// The own body faded: each of its meshes, its own material and the
/// faded copy it wears meanwhile, with the copy's alpha unfaded.
pub(crate) struct Faded<M: Asset> {
    root: Option<Entity>,
    meshes: Vec<(Entity, Handle<M>, Handle<M>, f32)>,
}

impl<M: Asset> Default for Faded<M> {
    fn default() -> Self {
        Faded {
            root: None,
            meshes: Vec::new(),
        }
    }
}

/// The own body faded while the camera is near its eye, as the options
/// ask (`CameraTune::body_fade`); whole again, its own materials back,
/// once the camera is out.
#[allow(clippy::type_complexity)]
pub(crate) fn fade_near<M: crate::view_material::ViewMaterial>(
    (near, tune, roots, combat_modes): (
        Res<OwnNear>,
        Option<Res<CameraTune>>,
        Res<crate::cast::BodyRoots>,
        Option<Res<crate::combat_modes::ActiveModeCapabilities>>,
    ),
    children: Query<&Children>,
    mut meshes: Query<&mut MeshMaterial3d<M>>,
    mut materials: ResMut<Assets<M>>,
    mut faded: Local<Faded<M>>,
) {
    // Original KOTOR never fades out the player character in third-person
    // combat when the camera is pushed near a corridor wall.
    let classic_camera = combat_modes.is_some_and(|m| m.has(sim::hooks::ModeCaps::KOTOR_RIG));
    let fades = !classic_camera && tune.is_none_or(|tune| tune.body_fade);
    let wanted = near.0.filter(|_| fades).and_then(|(id, distance)| {
        let alpha = ((distance - FADE_TO) / (FADE_FROM - FADE_TO)).clamp(FAINTEST, 1.0);
        (alpha < 1.0).then_some((*roots.0.get(&id)?, alpha))
    });
    // Another body, or none to fade: the faded one's own materials back.
    if faded.root.is_some() && faded.root != wanted.map(|(root, _)| root) {
        // A mesh dressed anew meanwhile keeps what it was given.
        for (entity, own, copy, _) in faded.meshes.drain(..) {
            if let Ok(mut worn) = meshes.get_mut(entity)
                && worn.0 == copy
            {
                worn.0 = own;
            }
        }
        faded.root = None;
    }
    let Some((root, alpha)) = wanted else {
        return;
    };
    if faded.root.is_none() {
        for entity in children.iter_descendants(root) {
            let Ok(mut worn) = meshes.get_mut(entity) else {
                continue;
            };
            let Some(copy) = materials.get(&worn.0).map(M::fadeable) else {
                continue;
            };
            let was = copy.tint().w;
            let own = std::mem::replace(&mut worn.0, materials.add(copy));
            faded.meshes.push((entity, own, worn.0.clone(), was));
        }
        faded.root = Some(root);
    }
    for (_, _, copy, was) in &faded.meshes {
        if let Some(mut material) = materials.get_mut(copy) {
            let tint = material.tint();
            material.set_tint(tint.with_w(was * alpha));
        }
    }
}

/// The orbit in a run's `dump`: its turn, and whether the orbit key holds
/// it, the character may stand and stands (`Orbit`).
fn orbit_fact(
    orbit: Res<Orbit>,
    facts: Option<ResMut<console::DumpFacts>>,
    due: Option<Res<console::DumpDue>>,
) {
    let (Some(mut facts), true) = (facts, due.is_some_and(|due| due.0)) else {
        return;
    };
    facts.0.insert(
        "orbit".into(),
        serde_json::json!({
            "yaw": orbit.yaw,
            "pitch": orbit.pitch,
            "held": orbit.held,
            "may_stand": orbit.may_stand,
            "attacking": orbit.attacking,
            "facing": orbit.facing,
            "standing": orbit.standing,
            "running": orbit.running,
            "walking": orbit.walking,
        }),
    );
}

pub struct CameraTunePlugin;

/// The camera's reading of this frame's input (`steer`): the orbit, the run
/// and the turn handed to the character. The player's command is built after
/// it (`sim_host::advance`, `net_join::advance`), so it counts each frame's
/// turn exactly once.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct Steered;

impl Plugin for CameraTunePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Orbit>()
            .init_resource::<OwnNear>()
            // After the run's commands put their keys and turns in the actions
            // (`pick_view`), so standing sees them the same frame.
            .add_systems(
                PreUpdate,
                steer
                    .in_set(Steered)
                    .after(crate::pad::Sampled)
                    .after(crate::hud_api::Picked)
                    // A Force power used turns the character the same frame.
                    .after(crate::hud_api::BarUsed)
                    .after(crate::hud_api::WheelReleased),
            )
            .add_systems(Update, orbit_fact);
    }
}

/// The own body faded while the camera is near its eye, drawn with the
/// material `M` (`fade_near`).
pub struct BodyFadePlugin<M>(std::marker::PhantomData<fn() -> M>);

impl<M> Default for BodyFadePlugin<M> {
    fn default() -> Self {
        BodyFadePlugin(std::marker::PhantomData)
    }
}

impl<M: crate::view_material::ViewMaterial> Plugin for BodyFadePlugin<M> {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            fade_near::<M>
                .run_if(resource_exists::<crate::cast::BodyRoots>)
                .after(crate::play_view::Drawn),
        );
    }
}

#[cfg(feature = "probes")]
#[path = "camera_tune_probes.rs"]
mod probes;

#[cfg(feature = "probes")]
pub use probes::{minigame_probes, orbit_probes, turn_probes};
