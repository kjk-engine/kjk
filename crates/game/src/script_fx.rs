//! The scripts' visual effects drawn (`EffectVisualEffect` applied to an
//! object or at a place, `EffectBeam`; `fighter::Visual`, an event
//! `Outcome::Visual` on the character it is on), by their row of
//! `visualeffects.2da` (found by its label, the effect's number):
//!
//! - A fire-and-forget row (`Type_FD` F) spawns its impact models where the
//!   event was put, else on the character, each playing its `impact` clip
//!   (else its first) once (`fx_model`: the frag blast's, whose emitters
//!   detonate), and sounds its `SoundImpact` there. The turret's loss
//!   (`k_pebo_hawkhit`: two `VFX_FNF_GRENADE_FRAGMENTATION` on the Ebon
//!   Hawk) is one; a minigame's thing hands its visuals to the party's
//!   leader at the thing's place (`script::engine`), so they show here
//!   while the party is hidden.
//! - An effect applied for a while or for good (the event's time; a
//!   permanent one while the character is there: `VFX_DUR_FORCE_WHIRLWIND`
//!   is an F row so applied) does the same as it begins, its models staying
//!   on the character (they follow it) for as long as it lasts: each
//!   plays its `impact` once, then its `duration` (else its own clip: the
//!   shields' `default`) round and round, then its `cessation` once as the
//!   effect ends. Its `SoundDuration` is held while
//!   it lasts, and its end models (`Ces_*_Node`) and `SoundCessastion` (the
//!   table's spelling) come as it ends.
//! - A beam (`EffectBeam`, or `EffectVisualEffect` of a lasting row whose
//!   `ProgFX_Duration` the engine draws itself) draws the game's own beam
//!   model (`BEAMS`, as its executable picks them) from its source
//!   (`beam_source`: the effector `EffectBeam` names, else the script's
//!   caller) and its casting hand as drawn (the left, JA's Force hand) to the character, the
//!   model's +Y toward it, its lightning and point-to-point emitters'
//!   reference nodes put on the character every frame (`model_fx`'s bolts
//!   and travelling particles). A source channelling lightning is drawn
//!   by `force_view` instead (JA's arcs).
//! - A glow (`ProgFX_Impact` or `ProgFX_Duration` 1401 to 1426: the energy
//!   shields, the Force powers' flashes, carbonite, stealth) puts the
//!   executable's texture for it (`GLOWS`) over the character's meshes as a
//!   shell (`glow_shell`), as it begins for `FLASH_MS` and while it lasts.
//! - One lasting on a character is also kept in the sim (its fighter's
//!   lasting visuals, by row): it ends as soon as a script removes it, and
//!   a character first seen (a new scene, a seat joining late) shows the
//!   ones it already carries, from then on (`end_removed`, `new_visuals`).
//! - The rest the executable draws itself (`Row::begins_with`,
//!   `Row::lasts_with`): a Force power's fizzle and resistance (1200 to
//!   1202, models at the hand, middle and head), Knight and Master Speed's
//!   widening of the player's view (1500, `OwnScreen`), Force Speed's blur
//!   of it (1601, 1602, `speed_blur`; neither is drawn while a
//!   conversation is under way), the medal and Revan's masks on their
//!   hooks (1700 to 1702) and a distortion (1800, `glow_shell`; a
//!   fire-and-forget row's for its impact phase, `FLASH_MS`). 2000 and
//!   2001 (the stealth pulse, invisibility) it has nothing for; 1300 (a
//!   MIRV's shot) is a projectile, not drawn here.
//! - A character leaving stealth mode plays row 8001
//!   (`VFX_DUR_CLOAK_REMOVAL`) once, as TSL's executable does
//!   (`new_uncloaks`).
//! - A row that shakes the screen (`ShakeType` 2: `VFX_IMP_SCREEN_SHAKE`)
//!   shakes the player's camera, wherever the effect is put, from
//!   `ShakeDelay` seconds after it begins for `ShakeDuration` seconds
//!   (`Shake`), as the executable shakes it; a new shake takes over only if
//!   it lasts at least as long as the one under way has left. `ShakeType`
//!   1 (`VFX_IMP_OVERKILL`) is a pad's rumble, not drawn. Nothing else
//!   shakes the camera: no hit, damage or critical.
//!
//! A row's models stand by node: `Imp_Root_M_Node` at the character's feet
//! (a place's ground: the medium size, every character taken as one),
//! `Imp_Impact_Node` at its middle and `Imp_HeadCon_Node` at its head, a
//! power's fizzle at its hand. On a creature these are its model's
//! `impact`, `talkdummy` (its mouth: the executable hangs a row's head
//! models there, not on `headconjure`, a power's source, so a rancor's
//! `v_rancorexp_imp` bursts from its jaws) and `handconjure` nodes, and the
//! model stands and turns as the node is drawn, following it (as drawn the
//! frame before, as the executable attaches it: the rancor's burst fires
//! along `talkdummy`'s +Y, out of its mouth; its particles stay in the
//! scene's space); on a
//! door or placeable its model's `<model>_impact`, `_head_hit` and
//! `_hand`. A model
//! without the node stands `IMPACT_M`, `HEAD_M` or `HAND_M` over the feet
//! (a door's or placeable's at its root, where the executable puts what it
//! finds no node for); a beam stands at its source's hand node's height.
//!
//! Each model is read off the frame once per scene, and a spawned copy
//! lives until it has ended, its clips are over and its particles are gone,
//! `LIFE_MS` past its end at most.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use asset_odyssey::hooks;
use asset_odyssey::texture::{Blending, TextureIr};
use bevy::ecs::system::StaticSystemParam;
use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, ComputeTaskPool, Task, block_on, poll_once};
use sim::combat::Outcome;
use sim::minigame::Anim;
use sim::module::ObjectKind;
use sim::{SimId, Snapshot};

use crate::cast::BodyRoots;
use crate::doorways::Twins;
use crate::fx_model::{self, Drawing, Model, Spawned, Spawning};
use crate::ground_shake::ShakeFile;
use crate::heat_haze::HeatHazeMaterial;
use crate::left_scenes::TakenAlong;
use crate::lifecycle::Installer;
use crate::lifecycle_view::SceneCamera;
use crate::model_fx;
use crate::model_spawn::Batch;
use crate::scene::{DormantCell, PrimaryScene, RenderCell, SceneModel, SceneRoot};
use crate::sim_host::{OwnSeat, PresentedSnapshot, SceneSwap};
use crate::sound::{Added, Cue, Cues, Forget, Hold, Loops};
use asset_odyssey::sound::Group;

#[cfg(feature = "probes")]
pub mod probes;

/// A character's middle, head and hand over its feet (metres) where its
/// model has no node for them [verify].
const IMPACT_M: f32 = 1.0;
const HEAD_M: f32 = crate::cast::HEAD_M;
const HAND_M: f32 = 1.2;
/// A character's box origin over its feet (metres): its position's height.
const ORIGIN_M: f32 = -sim::motion::SOLE_Z * collision::UNIT;
/// How long a spawned effect lives past its end at most (ms).
const LIFE_MS: f64 = 10_000.0;
/// The fewest particles alive for which the effects step their particles
/// on several threads. Below it, one thread steps them all.
const SHARED_PARTICLES: usize = 256;
/// The engine's own beams (`ProgFX_Duration` from `FIRST_BEAM` on), by
/// their models, as the game's executable picks them (read off the Mac
/// build): the lightning beams (small and large), the droids' disable and
/// destroy, the death field's tentacle, the drain, the flame spray, the
/// stun, cold and ion rays, Force Storm's arc, the droids' stun and the
/// shock.
const FIRST_BEAM: u16 = 608;
const BEAMS: [&str; 14] = [
    "v_lightns_dur",
    "v_lightnx_dur",
    "v_drddisab_dur",
    "v_drdkill_dur",
    "v_deathfld_dur",
    "v_drain_dur",
    "v_flame_dur",
    "v_stunray_dur",
    "v_coldray_dur",
    "v_ionray01_dur",
    "v_ionray02_dur",
    "v_fstorm_dur",
    "v_drdstun_dur",
    "v_fshock_dur",
];
/// The engine's glows (`ProgFX` from `FIRST_GLOW` on), by their textures,
/// as the executable lists them (`fx_tex_13` is not among them; the last is
/// stealth's): the energy shields', the Force powers' flashes, carbonite's
/// (`glow_shell`).
const FIRST_GLOW: u16 = 1401;
const GLOWS: [&str; 26] = [
    "fx_tex_01",
    "fx_tex_02",
    "fx_tex_03",
    "fx_tex_04",
    "fx_tex_05",
    "fx_tex_06",
    "fx_tex_07",
    "fx_tex_08",
    "fx_tex_09",
    "fx_tex_10",
    "fx_tex_11",
    "fx_tex_12",
    "fx_tex_14",
    "fx_tex_15",
    "fx_tex_16",
    "fx_tex_17",
    "fx_tex_18",
    "fx_tex_19",
    "fx_tex_20",
    "fx_tex_21",
    "fx_tex_22",
    "fx_tex_23",
    "fx_tex_24",
    "fx_tex_25",
    "fx_tex_26",
    "fx_tex_stealth",
];
/// How long a glow an effect begins with (`ProgFX_Impact`) lasts (ms): the
/// executable's length of every effect's beginning.
const FLASH_MS: u64 = 1000;
/// The models the executable hangs on a character's node while an effect
/// lasts (`ProgFX` from `FIRST_HOOKED` on): the medal, Revan's masks.
const FIRST_HOOKED: u16 = 1700;
const HOOKED: [(&str, &str); 3] = [
    ("v_medal_dur", "medalhook"),
    ("v_revmask1_dur", "revmask1hook"),
    ("v_revmask2_dur", "revmask2hook"),
];
/// Knight and Master Speed's widening of the player's view (`ProgFX` 1500):
/// its camera's field of view eased (half a cosine) to `WIDE_DEGREES` over
/// `WIDENING_MS`, held, and put back at once `WIDE_MS` after it began.
const WIDE_DEGREES: f32 = 135.0;
const WIDENING_MS: f64 = 750.0;
const WIDE_MS: u64 = 4750;
/// A screen shake's swing at its height (degrees), and the swing's period
/// (ms), as the executable shakes the camera (`Shake::angles`): its 20
/// turned to radians, then added to the camera's angles in degrees, so 20π/180.
const SHAKE_DEGREES: f32 = 20.0 * std::f32::consts::PI / 180.0;
const SHAKE_PERIOD_MS: f32 = 30.0;
/// `visualeffects.2da`'s `ShakeType` of a camera's shake.
const CAMERA_SHAKE: i32 = 2;

/// The frames a model is kept hidden after it is spawned: its entities
/// stand only after the first, and its keyed meshes get their own
/// materials (`Drawing::effects`) in the second. Shown before, the frag
/// blast's meshes its clip keeps clear at first (its shockwave) flash
/// white over the screen.
const HIDDEN_FRAMES: u32 = 2;

/// A visual's glowing particles light what is near in their own colour
/// (`fx_model::Spawned::glow`, a fight's light: rooms take it too): this
/// far (metres), this strong once this much of them shows (their alphas
/// summed), less with less. Ours: KOTOR lights a power's effects with
/// nothing; its models carry no lights. A hit's, a clash's or a
/// deflection's sparks (`HookVisual`) light nothing: they would hold a
/// light on the body for as long as they fly, long after the hit.
const GLOW_RADIUS: f32 = 4.0;
const GLOW_STRENGTH: f32 = 0.5;
const GLOW_FULL: f32 = 10.0;

/// A bubble round the main character, like Breath Control's and the
/// energy shields' spheres (`Shell`), keeps its full size, and the camera
/// can go into it. Its back faces are culled, as KOTOR culls them. With the
/// camera just outside it, its nearest facets covered the whole screen
/// (https://github.com/kjk-engine/kjk/issues/1176). Over the last
/// `SHELL_FADE_M` before the camera reaches its surface, its outside fades
/// out and its inside fades in, to `SHELL_TINT` times its own alpha. With
/// the camera further away it is drawn as KOTOR draws it, and so at the
/// original's camera distance of 3.2 m (`camerastyle.2da` row 0).
const SHELL_FADE_M: f32 = 0.5;
/// Seen from inside, only the far wall of the bubble shows. It tints the
/// room behind the character, and never the character, who stands in
/// front of it. At full strength the far wall looks as the near wall does
/// from outside, so the whole room turns as blue as the character does
/// from 3.2 m away. At 0.3 the tint could hardly be seen. At 0.6 it is
/// plainly blue, and lighter than the bubble seen from outside.
const SHELL_TINT: f32 = 0.6;
/// A model counts as such a bubble when every vertex lies at least this
/// share of its radius from its centre, its box is as deep and as tall as
/// it is wide to within `SHELL_ROUND`, and its radius is at least
/// `SHELL_MIN_M`. A flat ring or an open tube is not a bubble.
const SHELL_INNER_SHARE: f32 = 0.75;
const SHELL_ROUND: f32 = 0.8;
const SHELL_MIN_M: f32 = 1.0;

pub struct ScriptFxPlugin<H>(std::marker::PhantomData<fn() -> H>);

impl<H> Default for ScriptFxPlugin<H> {
    fn default() -> Self {
        ScriptFxPlugin(std::marker::PhantomData)
    }
}

impl<H: crate::model_spawn::RenderHub> Plugin for ScriptFxPlugin<H> {
    fn build(&self, app: &mut App) {
        app.init_resource::<OwnScreen>()
            .init_resource::<HookVisuals>()
            .add_systems(
                PostUpdate,
                (spawn::<H>, draw::<H>, glow.in_set(GlowsPlaced))
                    .chain()
                    .run_if(resource_exists::<ScriptFx>)
                    .run_if(resource_exists::<PresentedSnapshot>)
                    .after(crate::play_view::Drawn)
                    .before(bevy::transform::TransformSystems::Propagate),
            )
            .add_systems(
                PostUpdate,
                forget_hooked
                    .run_if(not(resource_exists::<ScriptFx>))
                    .after(crate::play_view::Drawn),
            );
    }
}

/// With no script visuals to draw them, the clips' hooked visuals asked
/// for are dropped, not kept.
fn forget_hooked(mut hooked: ResMut<HookVisuals>) {
    if !hooked.0.is_empty() {
        hooked.0.clear();
    }
}

/// Where a row's model stands on its character.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Node {
    Root,
    Impact,
    Head,
    Hand,
    /// A node of the character's model by name, the model hung from it.
    Hook(&'static str),
}

impl Node {
    /// The index of the node on `ir` this hook stands on: a creature's
    /// `impact`, `talkdummy` and `handconjure`; a door's or placeable's
    /// (`rooted`) `<model>_<suffix>`, `<stem>_<suffix>` (with `plc_`/`dor_`
    /// stripped, e.g. `PLC_EndCorps` -> `EndCorps_impact`, `PLC_FcCage2` ->
    /// `FcCage2_impact` / `FcCage2_Hand`), bare creature hook name, or any
    /// node ending with `_<suffix>`; a hook by its name; none for the feet.
    fn find(self, ir: &asset_odyssey::model::ModelIr, rooted: bool) -> Option<usize> {
        let (creature, suffix) = match self {
            Node::Root => return None,
            Node::Hook(name) => return ir.node_index(name),
            Node::Impact => (hooks::IMPACT, "impact"),
            Node::Head => (hooks::TALK_DUMMY, "head_hit"),
            Node::Hand => (hooks::HAND_CONJURE, "hand"),
        };
        if !rooted {
            return ir.node_index(creature);
        }
        let model = &ir.name;
        if let Some(index) = ir.node_index(&format!("{model}_{suffix}")) {
            return Some(index);
        }
        let stem = model
            .get(..4)
            .filter(|p| p.eq_ignore_ascii_case("plc_") || p.eq_ignore_ascii_case("dor_"))
            .map(|_| &model[4..]);
        if let Some(stem) = stem
            && let Some(index) = ir.node_index(&format!("{stem}_{suffix}"))
        {
            return Some(index);
        }
        if let Some(index) = ir.node_index(creature) {
            return Some(index);
        }
        let ending = format!("_{suffix}");
        ir.nodes.iter().position(|node| {
            let len = node.name.len();
            len > ending.len()
                && node
                    .name
                    .get(len - ending.len()..)
                    .is_some_and(|tail| tail.eq_ignore_ascii_case(&ending))
        })
    }

    /// Over the character's feet (metres), where its model has no node.
    fn height(self) -> f32 {
        match self {
            Node::Root => 0.0,
            Node::Impact => IMPACT_M,
            Node::Head => HEAD_M,
            Node::Hand => HAND_M,
            // Hung from its node, it stands there.
            Node::Hook(_) => 0.0,
        }
    }
}

/// A row: its models by node as it begins and as it ends, its beam's
/// model, its glows' textures as it begins (for `FLASH_MS`) and while it
/// lasts, and its sounds as it begins, while it lasts and as it ends.
#[derive(Debug, Clone, Default, PartialEq)]
struct Row {
    models: Vec<(Node, String)>,
    end_models: Vec<(Node, String)>,
    beam: Option<String>,
    flash: Option<String>,
    glow: Option<String>,
    /// The player's view widened as it begins, blurred while it lasts; the
    /// character a distortion while it lasts (or for `FLASH_MS` when the row's
    /// `type_fd` is fire-and-forget, `F`, like `VFX_DUR_CLOAK_REMOVAL`).
    widen: bool,
    blur: bool,
    distort: bool,
    fire_and_forget: bool,
    /// Its camera shake: after how long, and for how long (ms).
    shake: Option<(u64, u64)>,
    /// How it shakes the ground where it is shown, when a mod says so
    /// (`ground_shake`).
    ground: Option<crate::ground_shake::Numbers>,
    sound: String,
    held: String,
    end_sound: String,
    /// It is emitted along its character's aim (`AIMED`).
    aimed: bool,
}

/// The rows a caster emits along its aim from its head, pitch and all: TSL's
/// Force Scream, Improved and Master (`VFX_IMP_FORCE_SCREAM_*`). Every other
/// model on a character's feet turns with the character but stays level:
/// its rings and glows lie round the body.
const AIMED: [u16; 3] = [9005, 9006, 9007];

/// `names`' entry for `code` counted from `first`.
fn listed(code: u16, first: u16, names: &[&str]) -> Option<String> {
    names
        .get(usize::from(code.checked_sub(first)?))
        .map(|name| name.to_string())
}

impl Row {
    /// What the executable draws itself as it begins (`ProgFX_Impact`).
    fn begins_with(&mut self, code: u16) {
        match code {
            1200 => self.models.push((Node::Hand, "v_fizzle_imp".into())),
            1201 => self.models.push((Node::Impact, "v_fizzle_imp".into())),
            1202 => self.models.push((Node::Head, "v_fresist_imp".into())),
            1500 => self.widen = true,
            _ => self.flash = listed(code, FIRST_GLOW, &GLOWS),
        }
    }

    /// What the executable draws itself while it lasts (`ProgFX_Duration`).
    fn lasts_with(&mut self, code: u16) {
        match code {
            1601 | 1602 => self.blur = true,
            1800 => self.distort = true,
            _ => {
                self.beam = listed(code, FIRST_BEAM, &BEAMS);
                self.glow = listed(code, FIRST_GLOW, &GLOWS);
                let hooked = code
                    .checked_sub(FIRST_HOOKED)
                    .and_then(|at| HOOKED.get(usize::from(at)));
                if let Some(&(model, hook)) = hooked {
                    self.models.push((Node::Hook(hook), model.into()));
                }
            }
        }
    }

    /// What its end brings: its end models and sound, at once.
    fn end(&self) -> Option<Row> {
        (!self.end_models.is_empty() || !self.end_sound.is_empty()).then(|| Row {
            models: self.end_models.clone(),
            sound: self.end_sound.clone(),
            fire_and_forget: true,
            ..Row::default()
        })
    }

    /// Every model and sound it needs read.
    fn models(&self) -> impl Iterator<Item = &str> {
        self.models
            .iter()
            .map(|(_, name)| name.as_str())
            .chain(self.beam.as_deref())
    }

    fn textures(&self) -> impl Iterator<Item = &str> {
        self.flash.iter().chain(&self.glow).map(String::as_str)
    }

    fn sounds(&self) -> impl Iterator<Item = &str> {
        [&self.sound, &self.held]
            .into_iter()
            .map(String::as_str)
            .filter(|sound| !sound.is_empty())
    }
}

/// What a model's read gave: it and its textures, or nothing where the
/// install lacks it.
pub type Read = Option<(Arc<Model>, Arc<BTreeMap<String, TextureIr>>)>;

pub enum Loaded<T> {
    Loading(Task<T>),
    Ready(T),
}

impl<T> Loaded<T> {
    /// Ready once its task is done.
    pub fn poll(&mut self) -> Option<&T> {
        if let Loaded::Loading(task) = self
            && let Some(done) = block_on(poll_once(task))
        {
            *self = Loaded::Ready(done);
        }
        match self {
            Loaded::Ready(value) => Some(value),
            Loaded::Loading(_) => None,
        }
    }

    /// The value, for which this waits.
    pub fn wait(&mut self) -> &T {
        if let Loaded::Loading(task) = self {
            *self = Loaded::Ready(block_on(task));
        }
        match self {
            Loaded::Ready(value) => value,
            Loaded::Loading(_) => unreachable!("the task is done"),
        }
    }
}

/// Where an effect stands: on a character (following it), or at a place's
/// ground (metres).
#[derive(Debug, Clone, Copy, PartialEq)]
enum Anchor {
    On(SimId),
    At(Vec3),
}

/// The character and row a lasting effect is kept as in the sim (its
/// fighter's lasting visuals): it ends as soon as they no longer run
/// there (`end_removed`). None for a fleeting one, or one played by hand.
type Kept = Option<(SimId, u16)>;

/// An effect asked for: its row, where, from when to when (world ms; no
/// end for one that stays), a beam's source, what keeps it, and whether its
/// glowing particles light what is near (`GLOW_*`).
struct Asked {
    row: Row,
    anchor: Anchor,
    since: u64,
    until: Option<u64>,
    permanent: bool,
    source: Option<SimId>,
    kept: Kept,
    glows: bool,
}

/// A model of an effect in play: where it stands and on which node, from
/// when to when (world ms), a beam's source, and how many frames it has
/// been drawn.
struct Live {
    spawned: Spawned,
    anchor: Anchor,
    /// Hung from its hook of its character's model, it goes with it.
    hung: bool,
    /// The node of its character's model it stands at, as drawn.
    follows: Option<Entity>,
    /// The node of its target's model a beam aims at, as drawn (a creature's
    /// chest or a placeable's `*_impact` node).
    aims_at: Option<Entity>,
    /// Else it stands this high over its feet (its source's, a beam's), and
    /// a beam aims this high over its target's (metres).
    stands: f32,
    aims: f32,
    since: u64,
    until: Option<u64>,
    lasting: bool,
    source: Option<SimId>,
    /// Its place among the models its row spawns, a beam last.
    part: usize,
    frames: u32,
    kept: Kept,
    glows: bool,
    /// Emitted along its character's aim (`Row::aimed`).
    aimed: bool,
    /// The bubble round its character that it makes, if it is one.
    shell: Option<Shell>,
    /// How its meshes' front and back faces are drawn (`Drawing::sides`).
    sides: Sides,
}

/// How a bubble's meshes are drawn from their front and back faces.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Sides {
    /// From the model's own materials, as KOTOR draws them.
    Shared,
    /// From materials of their own. `set` holds the alphas of the front and
    /// back faces when every mesh took them, and is None while some mesh
    /// still holds older alphas.
    Own { set: Option<(f32, f32)> },
}

/// What the executable does to the player's own screen, as of the frame
/// (`script_fx`'s): its view widened (from when to when, world ms), how
/// far it is blurred (the swoop's ratio; `speed_blur`) and its camera
/// shaken.
#[derive(Resource, Default)]
pub struct OwnScreen {
    pub widen: Option<(u64, u64)>,
    pub blur: f32,
    pub shake: Option<Shake>,
}

/// A camera shake: from when (world ms, its delay passed) and for how long
/// (ms). `scale` is its strength against the executable's shake. A shake
/// of scale 1 turns the camera as far as the executable's does, and a
/// shake of scale 0.5 half as far.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shake {
    pub from: u64,
    pub total: u64,
    pub scale: f32,
}

impl Shake {
    /// Whether `next` takes over from it at `now` (world ms): it lasts at
    /// least as long as this one has left.
    fn yields_to(&self, next: &Shake, now: u64) -> bool {
        next.total >= (self.from + self.total).saturating_sub(now.max(self.from))
    }

    /// The camera's pitch and yaw turned at `now_ms` (degrees), `sides`
    /// each axis's roll (`true`: turned, else not), as the executable turns
    /// it: with `r` its ms left, `20π/180 (1 + cos(2π r / total)) sin(2π r / 30)`
    /// degrees (0.7° at most), times `scale`, each axis by that turned back
    /// or not at random.
    pub fn angles(&self, now_ms: f64, sides: [bool; 2]) -> [f32; 2] {
        let since = now_ms - self.from as f64;
        if since < 0.0 || since >= self.total as f64 {
            return [0.0; 2];
        }
        let left = (self.total as f64 - since) as f32;
        let tau = std::f32::consts::TAU;
        let swing = SHAKE_DEGREES
            * self.scale
            * (1.0 + (tau * left / self.total as f32).cos())
            * (tau * left / SHAKE_PERIOD_MS).sin();
        sides.map(|turned| if turned { -swing } else { 0.0 })
    }
}

impl OwnScreen {
    /// The field of view (degrees) at `now_ms` for a view whose own is
    /// `normal`.
    pub fn fov(&self, normal: f32, now_ms: f64) -> f32 {
        match self.widen {
            Some((since, until)) if now_ms < until as f64 => {
                let t = ((now_ms - since as f64) / WIDENING_MS).clamp(0.0, 1.0);
                let eased = (1.0 - (std::f64::consts::PI * t).cos()) / 2.0;
                normal + (WIDE_DEGREES - normal) * eased as f32
            }
            _ => normal,
        }
    }
}

/// An effect on a character's player's screen, from when to when (world
/// ms).
struct LiveScreen {
    widen: bool,
    on: SimId,
    since: u64,
    until: u64,
    kept: Kept,
}

/// What a glow looks like: a distortion, or a texture's frames blended as
/// its TXI says. The glows' drawing (`script_glow_view`) draws either with
/// `glow_shell::Glow`.
pub enum GlowLook {
    Distortion,
    Texture(Blending, crate::scene::Frames),
}

/// A glow on a character, from when to when (world ms). The glows' drawing
/// covers the meshes under `root` with it, plays it `seconds` into it, and
/// writes back how many shells it put on, for the dump.
pub struct LiveGlow {
    /// Unique among the glows of one `ScriptFx`.
    pub id: u64,
    pub look: GlowLook,
    on: SimId,
    since: u64,
    until: u64,
    kept: Kept,
    /// The root of its object's drawn model, when the object is drawn.
    pub root: Option<Entity>,
    pub seconds: f32,
    pub shells: usize,
}

/// The system that says where each glow is drawn this frame
/// (`LiveGlow::root`). The glows' drawing runs after it.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct GlowsPlaced;

/// A lasting effect's held sound: its name, where it stands, until when.
struct Held {
    name: String,
    anchor: Anchor,
    until: Option<u64>,
    kept: Kept,
}

/// An effect the engine puts somewhere and leaves there: its row, and where
/// (`Place`).
pub struct HookVisual {
    pub row: u16,
    pub place: Place,
}

/// Where a `HookVisual` stands: where a node of a character's model is
/// drawn, by name (a clip's `Contact` sparks at the saber hook,
/// `clip_events`), or at a point (game space, metres: where a blade met a
/// body or a blade, `combat_fx`).
pub enum Place {
    Hook { on: SimId, hook: &'static str },
    At(Vec3),
}

/// The `HookVisual`s asked for since the last frame.
#[derive(Resource, Default)]
pub struct HookVisuals(pub Vec<HookVisual>);

/// The effect `hook` asks for at `now` (world ms), standing at its point
/// or where its node was last drawn (game space): an impact's height over
/// the place under it (`Node::height`). None where the character has no
/// such node.
fn at_hook(
    hook: &HookVisual,
    table: &BTreeMap<u16, Row>,
    node: impl FnOnce(SimId, &str) -> Option<Vec3>,
    now: u64,
) -> Option<Asked> {
    let row = table.get(&hook.row)?;
    let point = match hook.place {
        Place::Hook { on, hook } => node(on, hook)?,
        Place::At(point) => point,
    };
    Some(Asked {
        row: row.clone(),
        anchor: Anchor::At(point - Vec3::Z * IMPACT_M),
        since: now,
        until: None,
        permanent: false,
        source: None,
        kept: None,
        glows: false,
    })
}

/// The view's state, put in with a session (`install`).
#[derive(Resource)]
pub struct ScriptFx {
    installer: Option<Arc<Installer>>,
    /// The scene swap its models and table belong to.
    generation: u32,
    /// `visualeffects.2da`'s rows that draw or sound anything, by label.
    table: Option<Loaded<BTreeMap<u16, Row>>>,
    models: BTreeMap<String, Loaded<Read>>,
    /// The glows' textures read, and their images made, by name.
    textures: BTreeMap<String, Loaded<Option<TextureIr>>>,
    glow_images: BTreeMap<String, (Vec<Handle<Image>>, f32)>,
    /// The sounds brought into the bank, by resref.
    sounds: BTreeMap<String, Loaded<Option<audio::Clip>>>,
    /// Each character's next event unseen (its sequence number), and the
    /// visuals on objects seen (by their effect, `sim::visuals`).
    seen: BTreeMap<SimId, u16>,
    seen_on_objects: BTreeSet<u32>,
    /// Each character's hold as last seen: until when (`new_holds`).
    holds: BTreeMap<SimId, u64>,
    /// Each character's stealth mode as last seen (`new_uncloaks`).
    cloaked: BTreeMap<SimId, bool>,
    scanned: Option<Arc<Snapshot>>,
    running: BTreeSet<(SimId, u16)>,
    running_in: Option<Arc<Snapshot>>,
    /// Effects waiting for their time, or their row's models or sounds.
    asked: Vec<Asked>,
    live: Vec<Live>,
    glows: Vec<LiveGlow>,
    /// The id of the next glow.
    next_glow: u64,
    screens: Vec<LiveScreen>,
    shake: Option<Shake>,
    held: Vec<Held>,
    /// The world time drawn last (ms).
    drawn_ms: Option<f64>,
}

impl ScriptFx {
    /// The effects go on in the scene after a step through a doorway, on the
    /// bodies that the characters have there. One on somebody who has none yet
    /// ends.
    fn go_on(&mut self, along: &TakenAlong<'_>, commands: &mut Commands) {
        let point = |anchor: &mut Anchor| {
            if let Anchor::At(at) = anchor {
                *at = along.by.transform_point3(*at);
            }
        };
        self.asked
            .iter_mut()
            .for_each(|asked| point(&mut asked.anchor));
        self.held
            .iter_mut()
            .for_each(|held| point(&mut held.anchor));
        self.live.retain_mut(|live| {
            point(&mut live.anchor);
            if live.hung {
                return live.spawned.go_on_hung(along, commands);
            }
            let twin = |was: Option<Entity>| match was {
                Some(was) => along.twin(was).map(Some),
                None => Some(None),
            };
            let (Some(follows), Some(aims_at)) = (twin(live.follows), twin(live.aims_at)) else {
                return false;
            };
            (live.follows, live.aims_at) = (follows, aims_at);
            live.spawned.go_on(along, commands);
            true
        });
    }

    /// The glows on characters and objects, for their drawing.
    pub fn glows_mut(&mut self) -> &mut [LiveGlow] {
        &mut self.glows
    }
}

pub(crate) fn uninstall(world: &mut World) {
    world.remove_resource::<ScriptFx>();
    if let Some(mut r) = world.get_resource_mut::<OwnScreen>() {
        *r = OwnScreen::default();
    }
    if let Some(mut r) = world.get_resource_mut::<HookVisuals>() {
        *r = HookVisuals::default();
    }
}

/// A session's script effects, their models read from `installer`.
pub fn install(world: &mut World, installer: Option<Arc<Installer>>) {
    world.insert_resource(ScriptFx {
        installer,
        generation: 0,
        table: None,
        models: BTreeMap::new(),
        textures: BTreeMap::new(),
        glow_images: BTreeMap::new(),
        sounds: BTreeMap::new(),
        seen: BTreeMap::new(),
        holds: BTreeMap::new(),
        cloaked: BTreeMap::new(),
        scanned: None,
        running: BTreeSet::new(),
        running_in: None,
        seen_on_objects: BTreeSet::new(),
        asked: Vec::new(),
        live: Vec::new(),
        glows: Vec::new(),
        next_glow: 0,
        screens: Vec::new(),
        shake: None,
        held: Vec::new(),
        drawn_ms: None,
    });
}

/// An effect sound's name in the bank.
fn sound_name(resref: &str) -> String {
    format!("vfx/{resref}")
}

/// `visualeffects.2da`'s rows that draw or sound anything, by their labels
/// (the effects' numbers).
fn table(installer: &Installer, module: &str, shakes: &ShakeFile) -> BTreeMap<u16, Row> {
    let read = || {
        installer
            .resolver_of_place(module)
            .ok()?
            .two_da("visualeffects")
    };
    read().map_or_else(BTreeMap::new, |table| rows(&table, shakes))
}

/// `visualeffects.2da`'s (`table`) rows that draw or sound anything.
fn rows(table: &fmt_odyssey::twoda::TwoDa, ground: &ShakeFile) -> BTreeMap<u16, Row> {
    let text = |row: usize, column: Option<usize>| {
        column
            .and_then(|column| table.get(row, column))
            .map(|cell| String::from_utf8_lossy(cell).trim().to_ascii_lowercase())
            .filter(|cell| !cell.is_empty() && cell != "****")
    };
    let column = |name: &str| table.column(name);
    let [type_fd, label] = ["type_fd", "label"].map(column);
    let [begins, lasts] = ["progfx_impact", "progfx_duration"].map(column);
    let progfx = |row: usize, column: Option<usize>| text(row, column)?.parse::<u16>().ok();
    let [shakes, delay, duration] = ["shaketype", "shakedelay", "shakeduration"].map(column);
    let number = |row: usize, column: Option<usize>| text(row, column)?.parse::<f32>().ok();
    let shake = |row: usize| {
        let kind = number(row, shakes)?;
        let ms = |column| (number(row, column).unwrap_or(0.0).max(0.0) * 1000.0) as u64;
        (kind as i32 == CAMERA_SHAKE).then(|| (ms(delay), ms(duration)))
    };
    let sounds = ["soundimpact", "soundduration", "soundcessastion"].map(column);
    let nodes = |prefix: &str| {
        [
            ("root_m_node", Node::Root),
            ("impact_node", Node::Impact),
            ("headcon_node", Node::Head),
        ]
        .map(|(name, node)| (column(&format!("{prefix}_{name}")), node))
    };
    let (starts, ends) = (nodes("imp"), nodes("ces"));
    let models = |row: usize, nodes: &[(Option<usize>, Node)]| {
        nodes
            .iter()
            .filter_map(|&(column, node)| Some((node, text(row, column)?)))
            .collect::<Vec<_>>()
    };
    (0..table.cells.len())
        .filter_map(|row| {
            let [sound, held, end_sound] =
                sounds.map(|column| text(row, column).unwrap_or_else(String::new));
            let mut found = Row {
                models: models(row, &starts),
                end_models: models(row, &ends),
                shake: shake(row),
                sound,
                held,
                end_sound,
                ..Row::default()
            };
            if let Some(code) = progfx(row, begins) {
                found.begins_with(code);
            }
            if let Some(code) = progfx(row, lasts) {
                found.lasts_with(code);
            }
            // An effect's number is its row's label (1001 on), not its place.
            let id = String::from_utf8_lossy(table.row_labels.get(row)?)
                .trim()
                .parse::<u16>()
                .ok()?;
            found.aimed = AIMED.contains(&id);
            found.ground = ground.effect(id, text(row, label).as_deref().unwrap_or(""));
            let active = found != Row::default();
            found.fire_and_forget = text(row, type_fd).as_deref() == Some("f");
            active.then_some((id, found))
        })
        .collect()
}

/// The probes of the effects where there is no module (`kjk sim probes --only "effects outside of
/// areas"`), for each game on this machine. Open space, the room of a ship and a port that a mod
/// made have the script effects, the blaster bolts and the grenades of the game. A shield of a
/// character keeps its model, its texture and its sound there.
#[cfg(feature = "probes")]
pub fn outside_of_areas_probes() -> sim::probe::Checks {
    use sim::probe::check;
    use vfs::Game;
    const PLACES: [&str; 4] = ["space", "space7", "inside1a2b", "port:dantooine"];
    // `VFX_DUR_SHIELD_RED_MARK_II`, which has the sphere of an energy shield.
    const SHIELD: u16 = 2034;
    let discovery = crate::discover();
    let games = [(Game::Kotor1, "end_m01aa"), (Game::Kotor2, "001ebo")];
    let mut checks = Vec::new();
    for (game, module) in games {
        let anims = Arc::new(sim::motion::AnimTable::stand_in());
        let Ok(installer) = Installer::without_import(&discovery, game, anims) else {
            continue;
        };
        let counts = |place: &str| {
            let effects = table(&installer, place, &ShakeFile::default());
            let shield = effects.get(&SHIELD);
            let models = shield.into_iter().flat_map(Row::models);
            let sounds = shield.into_iter().flat_map(Row::sounds);
            [
                effects.len(),
                crate::blaster_view::feat_models(&installer, place).len(),
                crate::grenade_view::table(&installer, place).len(),
                models
                    .filter(|name| read(&installer, place, name).is_some())
                    .count(),
                sounds
                    .filter(|name| read_sound(&installer, place, name).is_some())
                    .count(),
            ]
        };
        let expected = counts(module);
        let found = PLACES.map(|place| (place, counts(place)));
        let passed = expected.iter().all(|&count| count > 0)
            && found.iter().all(|(_, counts)| *counts == expected);
        checks.push((
            match game {
                Game::Kotor1 => "k1: effects, bolts and grenades without a module",
                _ => "tsl: effects, bolts and grenades without a module",
            },
            check(passed, format!("{module} {expected:?}, {found:?}")),
        ));
    }
    if checks.is_empty() {
        checks.push(("an install", check(true, "none on this machine".into())));
    }
    checks
}

/// The screen shake's probes (`kjk sim probes --only "screen shake"`):
/// K1's table shakes the camera for `VFX_IMP_SCREEN_SHAKE` alone, and the
/// shake swings as the executable's does.
#[cfg(feature = "probes")]
pub fn shake_probes() -> sim::probe::Checks {
    use sim::probe::check;
    let shaking: Vec<(u16, (u64, u64))> = crate::k1_resolver()
        .and_then(|resolver| resolver.two_da("visualeffects"))
        .map_or_else(BTreeMap::new, |table| rows(&table, &ShakeFile::default()))
        .into_iter()
        .filter_map(|(id, row)| Some((id, row.shake?)))
        .collect();
    let shake = Shake {
        from: 1000,
        total: 1000,
        scale: 1.0,
    };
    // 997.5 ms left: a swing's quarter, the sine's top, at the envelope's
    // height; 507.5 ms left: near its trough.
    let peak = shake.angles(1002.5, [true, false]);
    let middle = shake.angles(1492.5, [true, true]);
    let waiting = shake.angles(999.0, [true, true]);
    let after = shake.angles(2000.0, [true, true]);
    let longer = Shake {
        total: 400,
        from: 1500,
        ..shake
    };
    let shorter = Shake {
        total: 300,
        ..longer
    };
    vec![
        (
            "K1's screen shake row",
            check(shaking == [(6002, (0, 1000))], format!("{shaking:?}")),
        ),
        (
            "a shake's swing, its envelope and its time",
            check(
                (peak[0] + 40f32.to_radians()).abs() < 0.001
                    && peak[1] == 0.0
                    && middle[0].abs() < 0.1
                    && waiting == [0.0; 2]
                    && after == [0.0; 2],
                format!("peak {peak:?}, middle {middle:?}, before {waiting:?}, after {after:?}"),
            ),
        ),
        (
            "a new shake takes over if it lasts as long as what is left",
            check(
                shake.yields_to(&longer, 1600) && !shake.yields_to(&shorter, 1600),
                "400 ms over 400 left: yes; 300: no".into(),
            ),
        ),
    ]
}

/// The head node's probes (`kjk sim probes --only "effect head node"`): a
/// row's `Imp_HeadCon_Node` model hangs from a creature's `talkdummy`, as
/// the executable hangs it, so the Taris rancor's death
/// (`VFX_PLOT_TAR_RANCOR_DEATH`, 1045) bursts from its mouth: its model
/// (`c_rancor`) has that node and no `headconjure`.
#[cfg(feature = "probes")]
pub fn head_node_probes() -> sim::probe::Checks {
    use sim::probe::check;
    let resolver = crate::k1_resolver();
    let death = (resolver.as_ref())
        .and_then(|resolver| resolver.two_da("visualeffects"))
        .and_then(|table| rows(&table, &ShakeFile::default()).remove(&1045))
        .map(|row| row.models);
    let rancor = (resolver.as_ref())
        .and_then(|resolver| crate::viewer::model(resolver, "c_rancor").ok().flatten());
    let has = |name: &str| rancor.as_ref().and_then(|ir| ir.node_index(name)).is_some();
    let found = rancor.as_ref().and_then(|ir| {
        Node::Head
            .find(ir, false)
            .map(|i| ir.nodes[i].name.as_str())
    });
    let held = found.is_some();
    let pod = (resolver.as_ref()).and_then(|resolver| {
        crate::viewer::model(resolver, "plc_endcorps")
            .ok()
            .flatten()
    });
    let pod_impact = pod.as_ref().and_then(|ir| {
        let index = Node::Impact.find(ir, true)?;
        Some((ir.nodes[index].name.as_str(), ir.nodes[index].world[2][3]))
    });
    vec![
        (
            "the rancor's death bursts from its mouth",
            check(
                death == Some(vec![(Node::Head, "v_rancorexp_imp".to_string())])
                    && held
                    && !has(hooks::HEAD_CONJURE),
                format!(
                    "row 1045's models {death:?} on {found:?}: c_rancor has it {held}, headconjure {}",
                    has(hooks::HEAD_CONJURE)
                ),
            ),
        ),
        (
            "a placeable's impact hook resolves past its plc_ prefix",
            check(
                pod_impact.is_some_and(|(_, z)| z > 1.0),
                format!("plc_endcorps impact node: {pod_impact:?}"),
            ),
        ),
    ]
}

/// The aimed visuals' probes (`kjk sim probes --only "effect aim"`): a
/// model on a character's feet points its +Y along the character's view
/// yaw, an aimed one (Force Scream's) along the pitch too, with its head
/// point where it was, and a level one stays level however the view is
/// pitched.
#[cfg(feature = "probes")]
pub fn aim_probes() -> sim::probe::Checks {
    use sim::probe::check;
    // (name, view pitch and yaw, aimed, the way +Y should point)
    let cases: [(&'static str, (f32, f32), bool, Vec3); 4] = [
        ("a scream along +X", (0.0, 0.0), true, Vec3::X),
        ("a scream turned to +Y", (0.0, 90.0), true, Vec3::Y),
        (
            "a scream pitched 30 degrees down",
            (30.0, 0.0),
            true,
            Vec3::new(30f32.to_radians().cos(), 0.0, -30f32.to_radians().sin()),
        ),
        ("a ring stays level", (30.0, 180.0), false, Vec3::NEG_X),
    ];
    let feet = Vec3::new(1.0, 2.0, 0.0);
    cases
        .into_iter()
        .map(|(name, view, aimed, want)| {
            let (turn, at) = aimed_turn(feet, view, aimed);
            let way = turn * Vec3::Y;
            let head = at + turn * (Vec3::Z * HEAD_M);
            let ok = way.distance(want) < 1e-4 && head.distance(feet + Vec3::Z * HEAD_M) < 1e-4;
            (
                name,
                check(ok, format!("+Y points {way:?}, the head at {head:?}")),
            )
        })
        .collect()
}

/// The glow texture effect `effect` (its `visualeffects.2da` label) puts
/// over its character while it lasts: its `ProgFX_Duration`'s (`GLOWS`).
pub(crate) fn lasting_glow(resolver: &vfs::resolver::Resolver, effect: u16) -> Option<String> {
    let table = resolver.two_da("visualeffects")?;
    let row = table
        .row_labels
        .iter()
        .position(|label| String::from_utf8_lossy(label).trim().parse() == Ok(effect))?;
    let cell = table.get(row, table.column("progfx_duration")?)?;
    let code = String::from_utf8_lossy(cell).trim().parse::<u16>().ok()?;
    listed(code, FIRST_GLOW, &GLOWS)
}

/// Model `name` and its textures, read for `module`.
pub(crate) fn read(installer: &Installer, module: &str, name: &str) -> Read {
    let resolver = installer.resolver_of_place(module).ok()?;
    let model = fx_model::load(&resolver, name, false)?;
    let textures = fx_model::textures(&resolver, std::iter::once(&model));
    Some((Arc::new(model), Arc::new(textures)))
}

/// Texture `name`, read for `module`.
fn read_texture(installer: &Installer, module: &str, name: &str) -> Option<TextureIr> {
    crate::viewer::texture(&installer.resolver_of_place(module).ok()?, name)
}

/// Sound `resref`, read for `module`.
fn read_sound(installer: &Installer, module: &str, resref: &str) -> Option<audio::Clip> {
    let resolver = installer.resolver_of_place(module).ok()?;
    let bytes = crate::sound::kotor_file(&resolver, resref)?;
    audio::Clip::kotor(&bytes).ok()
}

/// Each of `names` not asked for yet read in the background by `read`.
pub(crate) fn ask_for<T: Send + 'static>(
    asked: &mut BTreeMap<String, Loaded<T>>,
    names: Vec<String>,
    (installer, module): (&Arc<Installer>, &str),
    read: fn(&Installer, &str, &str) -> T,
) {
    for name in names {
        asked.entry(name.clone()).or_insert_with(|| {
            let (installer, module) = (installer.clone(), module.to_string());
            Loaded::Loading(
                AsyncComputeTaskPool::get().spawn(async move { read(&installer, &module, &name) }),
            )
        });
    }
}

/// Where a character's feet are (metres), if it is there: a door or
/// placeable stands on its own place.
pub(crate) fn feet(snapshot: &Snapshot, id: SimId) -> Option<Vec3> {
    snapshot.get(id).map(|entity| {
        let origin = if rooted(snapshot, id) { 0.0 } else { ORIGIN_M };
        Vec3::from_array(entity.position) - Vec3::Z * origin
    })
}

/// Whether `id` is a door or placeable: its position is already its root
/// (no creature `ORIGIN_M` offset), and when its model lacks a matching
/// `*_impact` / `*_head_hit` / `*_hand` hook node, effects and beam ends
/// fall back to its root (`0.0`).
fn rooted(snapshot: &Snapshot, id: SimId) -> bool {
    snapshot.get(id).is_some_and(
        |entity| matches!(entity.kind, sim::Kind::Object(kind, _) if kind != ObjectKind::Creature),
    )
}

/// Whether `source` channels lightning, whose beam `force_view` draws (JA's
/// arcs); a drain's is its script's (`v_drain_dur`).
fn channelling(snapshot: &Snapshot, source: SimId) -> bool {
    snapshot
        .get(source)
        .and_then(|entity| entity.fighter.as_ref())
        .and_then(|fighter| fighter.force.channel)
        .is_some_and(|channel| channel.power == sim::combat::force::Power::Lightning)
}

/// Where a visual of `row` put on `on` by `by` comes from, if it is to be
/// drawn here: `Some(None)` drawn on `on` alone, `Some(Some(source))` a
/// beam from `source`, `None` not drawn here. Both games' executables draw
/// a beam row from the object the effect names (`EffectBeam`'s effector,
/// `made_beam`), else from the effect's creator, the script's caller
/// (`EffectVisualEffect` of a beam row: the ion ray HK-50 fires at T3-M4
/// in TSL's fuel depot). A beam named by `EffectBeam` that has no other
/// source or no beam model is not drawn, and one from a source channelling
/// lightning is `force_view`'s.
fn beam_source(
    row: &Row,
    made_beam: bool,
    by: Option<SimId>,
    on: SimId,
    snapshot: &Snapshot,
) -> Option<Option<SimId>> {
    let source = beam_from(row.beam.is_some(), made_beam, by, on);
    let drawn = !(made_beam && (row.beam.is_none() || source.is_none()))
        && !source.is_some_and(|by| channelling(snapshot, by));
    drawn.then_some(source)
}

/// The source of a visual put on `on` by `by` (`beam_source`): `by` for a
/// beam row or a beam `EffectBeam` made, unless it is `on` itself.
fn beam_from(row_beam: bool, made_beam: bool, by: Option<SimId>, on: SimId) -> Option<SimId> {
    by.filter(|by| (row_beam || made_beam) && *by != on)
}

/// Whether a spawned script visual persists (`permanent` duration with
/// `type_fd = D`, or an explicit `until` timestamp). Instant (`ms == 0`)
/// creature visuals have `until: None, permanent: false` and play once even
/// when their `visualeffects.2da` row has `Type_FD = D`.
fn is_lasting(until: Option<u64>, permanent: bool, row: &Row) -> bool {
    until.is_some() || (permanent && !row.fire_and_forget)
}

/// The probes of a beam's source (`kjk sim probes`, group "beam source").
#[cfg(feature = "probes")]
pub fn beam_source_probes() -> sim::probe::Checks {
    use sim::probe::check;
    let [t3, hk] = [SimId(1), SimId(2)];
    let perm_beam = Row {
        fire_and_forget: false,
        beam: Some("fx_lghtn".into()),
        ..Row::default()
    };
    let one_shot = Row {
        fire_and_forget: true,
        ..Row::default()
    };
    let end_row = Row {
        end_models: vec![(Node::Impact, "v_end".into())],
        ..Row::default()
    }
    .end();
    let mut checks = vec![
        (
            "a beam row's visual comes from the script's caller",
            beam_from(true, false, Some(hk), t3),
            Some(hk),
        ),
        (
            "an EffectBeam comes from its effector",
            beam_from(true, true, Some(hk), t3),
            Some(hk),
        ),
        (
            "a beam row put by its target on itself has no other source",
            beam_from(true, false, Some(t3), t3),
            None,
        ),
        (
            "a visual that is no beam has no source",
            beam_from(false, false, Some(hk), t3),
            None,
        ),
    ]
    .into_iter()
    .map(|(name, got, want)| (name, check(got == want, format!("{got:?}"))))
    .collect::<Vec<_>>();
    checks.push((
        "permanent type_fd=D visual stays lasting without until",
        check(is_lasting(None, true, &perm_beam), "type_fd=D".into()),
    ));
    checks.push((
        "instant type_fd=D visual does not stay lasting without until",
        check(
            !is_lasting(None, false, &perm_beam),
            "instant type_fd=D".into(),
        ),
    ));
    checks.push((
        "fire_and_forget type_fd=F visual does not stay lasting without until",
        check(!is_lasting(None, true, &one_shot), "type_fd=F".into()),
    ));
    checks.push((
        "cessation Row::end() is fire_and_forget and does not stay lasting",
        check(
            end_row
                .as_ref()
                .is_some_and(|row| row.fire_and_forget && !is_lasting(None, false, row)),
            format!("{end_row:?}"),
        ),
    ));
    checks.push((
        "timed type_fd=F visual lasts until its explicit end",
        check(
            is_lasting(Some(1000), false, &one_shot),
            "timed type_fd=F".into(),
        ),
    ));
    checks
}

/// The visual events new on each character since the last frame: what
/// each asks for, from `table`. A character first seen has its past events
/// counted as seen.
fn new_visuals(
    snapshot: &Snapshot,
    table: &BTreeMap<u16, Row>,
    seen: &mut BTreeMap<SimId, u16>,
) -> Vec<Asked> {
    let mut asked = Vec::new();
    for entity in &snapshot.entities {
        let Some(fighter) = &entity.fighter else {
            continue;
        };
        let now = snapshot.time_ms;
        let Some(last) = seen.insert(entity.id, fighter.next_event) else {
            // First seen (a new scene, a seat joining late): what lasts on
            // it already, from now on, without its beginning.
            for (number, until, by) in fighter.effects.visuals(now) {
                let Some(row) = table.get(&number) else {
                    continue;
                };
                let source = Some(SimId(by)).filter(|by| row.beam.is_some() && *by != entity.id);
                if row.beam.is_some() && source.is_none_or(|by| channelling(snapshot, by)) {
                    continue;
                }
                asked.push(Asked {
                    row: Row {
                        flash: None,
                        widen: false,
                        sound: String::new(),
                        ..row.clone()
                    },
                    anchor: Anchor::On(entity.id),
                    since: now,
                    until: Some(until),
                    permanent: false,
                    source,
                    kept: Some((entity.id, number)),
                    glows: true,
                });
            }
            continue;
        };
        // A count gone back (a prediction corrected) brings nothing new.
        let fresh = fighter.next_event.wrapping_sub(last);
        if fresh > u16::MAX / 2 {
            continue;
        }
        for event in fighter.newest().take(usize::from(fresh)) {
            let Some(visual) = event.visual.filter(|_| event.result == Outcome::Visual) else {
                continue;
            };
            let Some(row) = table.get(&visual.row) else {
                continue;
            };
            let Some(source) = beam_source(row, visual.beam, event.by, entity.id, snapshot) else {
                continue;
            };
            let anchor = match event.at {
                Some(at) => Anchor::At(Vec3::from_array(at.map(|v| v as f32)) * collision::UNIT),
                None => Anchor::On(entity.id),
            };
            let until = (visual.ms > 0).then(|| now + u64::from(visual.ms));
            asked.push(Asked {
                row: row.clone(),
                anchor,
                since: now,
                until,
                permanent: false,
                source,
                kept: until.map(|_| (entity.id, visual.row)),
                glows: true,
            });
        }
    }
    asked
}

/// The visual a hold on `fighter` shows while it lasts at `now`: its
/// state's (`Hold::state`, `state::visual`), as the games' executables add
/// one to the state as it takes hold. Covering the ears shows none: TSL's
/// Force Scream stuns no one, and its own visuals play on the caster.
fn hold_visual(fighter: &sim::combat::Fighter, now: u64) -> Option<u16> {
    let force = &fighter.force;
    (force.stunned_until > now && force.covering_ears(now).is_none())
        .then(|| sim::combat::effects::state::visual(force.hold.state()))
        .flatten()
}

/// The holds new on each character since the last frame (`seen`: each
/// one's hold's end as last seen): each its state's visual until the hold
/// ends, a stun's model and sound, nothing for a paralysis or a horror. A
/// character first seen held shows what lasts of it, without its beginning.
fn new_holds(
    snapshot: &Snapshot,
    table: &BTreeMap<u16, Row>,
    seen: &mut BTreeMap<SimId, u64>,
) -> Vec<Asked> {
    let now = snapshot.time_ms;
    let mut asked = Vec::new();
    for entity in &snapshot.entities {
        let Some(fighter) = &entity.fighter else {
            continue;
        };
        let until = fighter.force.stunned_until;
        let before = seen.insert(entity.id, until);
        if before == Some(until) {
            continue;
        }
        let Some((number, row)) =
            hold_visual(fighter, now).and_then(|number| Some((number, table.get(&number)?)))
        else {
            continue;
        };
        let row = match before {
            Some(_) => row.clone(),
            None => Row {
                flash: None,
                widen: false,
                sound: String::new(),
                ..row.clone()
            },
        };
        asked.push(Asked {
            row,
            anchor: Anchor::On(entity.id),
            since: now,
            until: Some(until),
            permanent: false,
            source: None,
            kept: Some((entity.id, number)),
            glows: true,
        });
    }
    asked
}

/// `VFX_DUR_CLOAK_REMOVAL`: what TSL's executable plays on a character
/// leaving stealth mode (`CSWCCreature::SetStealthState`).
const VFX_DUR_CLOAK_REMOVAL: u16 = 8001;

/// The characters that left stealth mode since the last frame (`seen`:
/// each one's stealth mode as last seen): row 8001 on each, once. A
/// character first seen out of stealth (a new scene, a seat joining late)
/// brings nothing. Each seat's view sees the change in the snapshots it is
/// shown, so a guest plays it too.
fn new_uncloaks(
    snapshot: &Snapshot,
    table: &BTreeMap<u16, Row>,
    seen: &mut BTreeMap<SimId, bool>,
) -> Vec<Asked> {
    let Some(row) = table.get(&VFX_DUR_CLOAK_REMOVAL) else {
        return Vec::new();
    };
    snapshot
        .entities
        .iter()
        .filter_map(|entity| {
            let stealth = entity.fighter.as_ref()?.covert.stealth;
            let was = seen.insert(entity.id, stealth)?;
            (was && !stealth).then(|| Asked {
                row: row.clone(),
                anchor: Anchor::On(entity.id),
                since: snapshot.time_ms,
                until: None,
                permanent: false,
                source: None,
                kept: None,
                glows: true,
            })
        })
        .collect()
}

/// The visuals new on doors and placeables since the last frame
/// (`Snapshot::visuals`): what each asks for, from `table`. One begun a
/// while before it was first seen (a new scene) shows what lasts of it,
/// without its beginning.
fn new_on_objects(
    snapshot: &Snapshot,
    table: &BTreeMap<u16, Row>,
    seen: &mut BTreeSet<u32>,
) -> Vec<Asked> {
    seen.retain(|id| snapshot.visuals.iter().any(|on| on.id == *id));
    let mut asked = Vec::new();
    for on in &snapshot.visuals {
        if !seen.insert(on.id) {
            continue;
        }
        let Some(row) = table.get(&on.visual.row) else {
            continue;
        };
        let Some(source) = beam_source(row, on.visual.beam, Some(on.by), on.on, snapshot) else {
            continue;
        };
        let late = on.since + sim::visuals::SEEN_MS <= snapshot.time_ms;
        if late && on.until().is_some_and(|until| until <= snapshot.time_ms) {
            continue;
        }
        let row = match late {
            true => Row {
                flash: None,
                widen: false,
                sound: String::new(),
                ..row.clone()
            },
            false => row.clone(),
        };
        let until = on.until();
        asked.push(Asked {
            row,
            anchor: Anchor::On(on.on),
            since: on.since,
            until,
            permanent: until.is_none(),
            source,
            kept: None,
            glows: true,
        });
    }
    asked
}

/// Ends what the sim no longer keeps (a script removed it, or cleared its
/// character's effects, or its hold ended early): its models, glows,
/// screens and held sound now, its end models and sound now rather than
/// when it would have ended; one still waiting to begin never does.
fn end_removed(view: &mut ScriptFx, snapshot: &Arc<Snapshot>) {
    let now = snapshot.time_ms;
    if !crate::sim_host::is_snapshot(view.running_in.as_ref(), snapshot) {
        view.running.clear();
        view.running.extend(
            (snapshot.entities.iter())
                .filter_map(|entity| Some((entity.id, entity.fighter.as_ref()?)))
                .flat_map(|(id, fighter)| {
                    let held = hold_visual(fighter, now);
                    fighter
                        .effects
                        .visuals(now)
                        .map(|(row, ..)| row)
                        .chain(held)
                        .map(move |row| (id, row))
                }),
        );
        view.running_in = Some(snapshot.clone());
    }
    let running = &view.running;
    let gone = |kept: Kept| kept.is_some_and(|kept| !running.contains(&kept));
    let ended = |until: Option<u64>| Some(until.map_or(now, |until| until.min(now)));
    for live in view.live.iter_mut().filter(|live| gone(live.kept)) {
        live.until = ended(live.until);
    }
    for held in view.held.iter_mut().filter(|held| gone(held.kept)) {
        held.until = ended(held.until);
    }
    for glow in view.glows.iter_mut().filter(|glow| gone(glow.kept)) {
        glow.until = glow.until.min(now);
    }
    for screen in view.screens.iter_mut().filter(|screen| gone(screen.kept)) {
        screen.until = screen.until.min(now);
    }
    view.asked.retain_mut(|asked| {
        if !gone(asked.kept) {
            return true;
        }
        // An end comes now; a beginning not yet drawn, never.
        asked.since = asked.since.min(now);
        asked.until.is_none()
    });
}

/// The effect a console `vfx` asks for (`ROW TAG [SECONDS] [FROM]`): the
/// row on the creature or object tagged `TAG` (`player`: the first seat's body), for
/// that long (none: at once), a beam from the one tagged `FROM`.
fn asked_by_hand(
    snapshot: &Snapshot,
    level: &sim::Level,
    table: &BTreeMap<u16, Row>,
    words: &[String],
) -> Result<Asked, String> {
    let instances = sim::Instances::in_snapshot(level, snapshot);
    let tagged = |tag: &str| -> Result<SimId, String> {
        if tag.eq_ignore_ascii_case("player") {
            return snapshot
                .body(sim::Seat(0))
                .map(|body| body.id)
                .ok_or_else(|| "no player".to_string());
        }
        crate::cast::tagged(snapshot, &instances, tag)
            .ok_or_else(|| format!("nothing tagged {tag}"))
    };
    let number = words
        .first()
        .and_then(|word| word.parse::<u16>().ok())
        .ok_or("a row is a number")?;
    let row = table.get(&number).ok_or("no such row draws anything")?;
    let on = tagged(words.get(1).ok_or("a tag")?)?;
    let seconds = match words.get(2) {
        Some(word) => word.parse::<f32>().map_err(|_| "seconds")?,
        None => 0.0,
    };
    let source = words.get(3).map(|tag| tagged(tag)).transpose()?;
    let since = snapshot.time_ms;
    Ok(Asked {
        row: row.clone(),
        anchor: Anchor::On(on),
        since,
        until: (seconds > 0.0).then(|| since + (seconds * 1000.0) as u64),
        permanent: false,
        source,
        kept: None,
        glows: true,
    })
}

/// Reads the table, notes the new visual events, reads their models and
/// sounds, and spawns each effect once its time has come and all of its
/// are read.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn spawn<H: crate::model_spawn::RenderHub>(
    view: ResMut<ScriptFx>,
    presented: Res<PresentedSnapshot>,
    swap: Res<SceneSwap>,
    primary: PrimaryScene,
    roots: Query<Entity, With<SceneRoot>>,
    mut model_stores: StaticSystemParam<H::Models>,
    added_forget_hazes_cues: (
        ResMut<Added>,
        ResMut<Forget>,
        ResMut<Assets<HeatHazeMaterial>>,
        ResMut<Cues>,
    ),
    hitboxes_ambience: (Res<crate::cast::Hitboxes>, Res<crate::ambience::Ambience>),
    bodies_made_children_placed_globals: (
        Option<Res<BodyRoots>>,
        Option<Res<crate::made::Made>>,
        Query<&Children>,
        Query<(Entity, &SceneModel), Without<DormantCell>>,
        Query<&GlobalTransform>,
        Option<Res<Twins>>,
    ),
    requested_hooked: (
        ResMut<console::VfxRequests>,
        ResMut<HookVisuals>,
        Option<Res<crate::scene::RenderOrigin>>,
        Shaking,
    ),
    commands: Commands,
) {
    let model_stores = <H::Models as crate::model_spawn::ModelsParam>::models(&mut model_stores);
    spawn_with(
        view,
        presented,
        swap,
        primary,
        roots,
        model_stores,
        added_forget_hazes_cues,
        hitboxes_ambience,
        bodies_made_children_placed_globals,
        requested_hooked,
        commands,
    )
}

/// Where the effects shake the ground, and its clock.
#[derive(bevy::ecs::system::SystemParam)]
struct Shaking<'w> {
    shakes: ResMut<'w, crate::ground_shake::GroundShakes>,
    time: Res<'w, Time>,
    held: Res<'w, console::AnimationTime>,
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn spawn_with(
    mut view: ResMut<ScriptFx>,
    presented: Res<PresentedSnapshot>,
    swap: Res<SceneSwap>,
    primary: PrimaryScene,
    roots: Query<Entity, With<SceneRoot>>,
    model_stores: &mut dyn crate::model_spawn::SpawnModels,
    (mut added, mut forget, mut hazes, mut cues): (
        ResMut<Added>,
        ResMut<Forget>,
        ResMut<Assets<HeatHazeMaterial>>,
        ResMut<Cues>,
    ),
    (hitboxes, ambience): (Res<crate::cast::Hitboxes>, Res<crate::ambience::Ambience>),
    (bodies, made, children, placed, globals, twins): (
        Option<Res<BodyRoots>>,
        Option<Res<crate::made::Made>>,
        Query<&Children>,
        Query<(Entity, &SceneModel), Without<DormantCell>>,
        Query<&GlobalTransform>,
        Option<Res<Twins>>,
    ),
    (mut requested, mut hooked, origin, mut shaking): (
        ResMut<console::VfxRequests>,
        ResMut<HookVisuals>,
        Option<Res<crate::scene::RenderOrigin>>,
        Shaking,
    ),
    mut commands: Commands,
) {
    let view = &mut *view;
    let hooked = std::mem::take(&mut hooked.0);
    if let Some(step) = swap.step_since(view.generation)
        && let Some((root, cell)) = roots.iter().next().zip(primary.cell())
    {
        view.generation = swap.generation;
        let along = TakenAlong::new(step, (root, cell), twins.as_deref());
        view.go_on(&along, &mut commands);
    }
    if swap.generation != view.generation {
        // Their models went with the old scene; their sounds leave the bank.
        view.generation = swap.generation;
        view.table = None;
        view.models.clear();
        view.seen.clear();
        view.holds.clear();
        view.cloaked.clear();
        view.scanned = None;
        view.running.clear();
        view.running_in = None;
        view.seen_on_objects.clear();
        view.asked.clear();
        view.live.clear();
        view.glows.clear();
        view.textures.clear();
        view.glow_images.clear();
        view.screens.clear();
        view.shake = None;
        view.held.clear();
        view.drawn_ms = None;
        forget
            .0
            .extend(view.sounds.keys().map(|resref| sound_name(resref)));
        view.sounds.clear();
    }
    end_removed(view, presented.0.current_shared());
    let Some((primary_cell, scene)) = primary.cell().zip(primary.get()) else {
        return;
    };
    let Some(installer) = view.installer.clone() else {
        return;
    };
    let module = swap.level.resources();
    let table = view.table.get_or_insert_with(|| {
        let (installer, module) = (installer.clone(), module.to_string());
        let area = scene.area_data.clone();
        Loaded::Loading(
            AsyncComputeTaskPool::get()
                .spawn(async move { table(&installer, &module, &ShakeFile::read(area.mods())) }),
        )
    });
    let Some(table) = table.poll() else {
        return;
    };
    let current = presented.0.current();
    let mut fresh = Vec::new();
    let shared = presented.0.current_shared();
    if !crate::sim_host::is_snapshot(view.scanned.as_ref(), shared) {
        fresh = new_visuals(current, table, &mut view.seen);
        fresh.extend(new_holds(current, table, &mut view.holds));
        fresh.extend(new_uncloaks(current, table, &mut view.cloaked));
        fresh.extend(new_on_objects(current, table, &mut view.seen_on_objects));
        view.scanned = Some(shared.clone());
    }
    // The console's (`vfx ROW TAG [SECONDS] [FROM]`), as a script's.
    for words in std::mem::take(&mut requested.0) {
        match asked_by_hand(current, &swap.level, table, &words) {
            Ok(asked) => fresh.push(asked),
            Err(why) => warn!(target: "script_fx", "vfx {}: {why}", words.join(" ")),
        }
    }
    let origin_ref = origin.as_deref();
    // The engine's at a node of a character's model, as last drawn.
    let node = |on: SimId, hook: &str| {
        let body = bodies.as_ref()?.0.get(&on).copied()?;
        let named = |ir: &asset_odyssey::model::ModelIr| ir.node_index(hook);
        let (entity, _) = body_node(body, named, (&children, &placed), scene)?;
        let drawn = globals.get(entity).ok()?;
        Some(crate::scene::to_game_world(drawn.translation(), origin_ref))
    };
    fresh.extend(
        hooked
            .iter()
            .filter_map(|hook| at_hook(hook, table, node, current.time_ms)),
    );
    // A lasting effect's end, asked for as it begins.
    for asked in &fresh {
        if let (Some(end), Some(until)) = (asked.row.end(), asked.until) {
            view.asked.push(Asked {
                row: end,
                anchor: asked.anchor,
                since: until,
                until: None,
                permanent: false,
                source: None,
                kept: asked.kept,
                glows: asked.glows,
            });
        }
    }
    view.asked.extend(fresh);
    // What the effects asked for, read in the background.
    let wanted = |names: fn(&Row) -> Vec<&str>| -> Vec<String> {
        view.asked
            .iter()
            .flat_map(|asked| names(&asked.row).into_iter().map(str::to_string))
            .collect()
    };
    let (models, textures, sounds) = (
        wanted(|row| row.models().collect()),
        wanted(|row| row.textures().collect()),
        wanted(|row| row.sounds().collect()),
    );
    let reading = (&installer, module);
    ask_for(&mut view.models, models, reading, read);
    ask_for(&mut view.textures, textures, reading, read_texture);
    ask_for(&mut view.sounds, sounds, reading, read_sound);
    for (resref, sound) in &mut view.sounds {
        if let Loaded::Loading(_) = sound
            && let Some(Some(clip)) = sound.poll()
        {
            added.0.push((sound_name(resref), clip.clone()));
        }
    }
    for model in view.models.values_mut() {
        model.poll();
    }
    for texture in view.textures.values_mut() {
        texture.poll();
    }
    let Some(root) = roots.iter().next() else {
        return;
    };
    let now = current.time_ms;
    let ready = |asked: &Asked| {
        let models = asked
            .row
            .models()
            .all(|name| matches!(view.models.get(name), Some(Loaded::Ready(_))));
        let textures = asked
            .row
            .textures()
            .all(|name| matches!(view.textures.get(name), Some(Loaded::Ready(_))));
        let sounds = asked
            .row
            .sounds()
            .all(|name| matches!(view.sounds.get(name), Some(Loaded::Ready(_))));
        asked.since <= now && models && textures && sounds
    };
    let (due, waiting): (Vec<Asked>, Vec<Asked>) =
        std::mem::take(&mut view.asked).into_iter().partition(ready);
    view.asked = waiting;
    let heard = |sounds: &BTreeMap<String, Loaded<Option<audio::Clip>>>, name: &str| {
        matches!(sounds.get(name), Some(Loaded::Ready(Some(_))))
    };
    for asked in due {
        let Some(base) = (match asked.anchor {
            Anchor::At(at) => Some(at),
            Anchor::On(id) => feet(current, id),
        }) else {
            continue;
        };
        if heard(&view.sounds, &asked.row.sound) {
            let (falloff, gain) = ambience.placed(Group::SpellEffect);
            cues.0.push(Cue {
                falloff,
                gain,
                ..Cue::at(
                    sound_name(&asked.row.sound),
                    (base + Vec3::Z * IMPACT_M) / collision::UNIT,
                    asked.since as f32,
                )
            });
        }
        if heard(&view.sounds, &asked.row.held) {
            view.held.push(Held {
                name: sound_name(&asked.row.held),
                anchor: asked.anchor,
                until: asked.until,
                kept: asked.kept,
            });
        }
        if let Some(ground) = asked.row.ground {
            let seconds = crate::scene::animation_seconds(&shaking.time, &shaking.held);
            shaking.shakes.shake(ground.at(base), seconds);
        }
        // The player's camera shaken, wherever it was put.
        if let Some((delay, total)) = asked.row.shake {
            let next = Shake {
                from: asked.since + delay,
                total,
                scale: 1.0,
            };
            if view
                .shake
                .is_none_or(|shake| shake.yields_to(&next, asked.since))
            {
                view.shake = Some(next);
            }
        }
        // Its glows over its character, as it begins and while it lasts; a
        // distortion while it lasts (a fire-and-forget row's, for its impact
        // phase: `VFX_DUR_CLOAK_REMOVAL`'s); its player's screen widened as
        // it begins, blurred while it lasts.
        if let Anchor::On(on) = asked.anchor {
            if asked.row.distort {
                let impact_end = asked.since + FLASH_MS;
                let until = if asked.row.fire_and_forget {
                    asked.until.map_or(impact_end, |u| u.min(impact_end))
                } else {
                    asked.until.unwrap_or(impact_end)
                };
                view.next_glow += 1;
                view.glows.push(LiveGlow {
                    id: view.next_glow,
                    look: GlowLook::Distortion,
                    on,
                    since: asked.since,
                    until,
                    kept: asked.kept,
                    root: None,
                    seconds: 0.0,
                    shells: 0,
                });
            }
            let screens = [
                (asked.row.widen, true, Some(asked.since + WIDE_MS), None),
                (asked.row.blur, false, asked.until, asked.kept),
            ];
            for (asked_for, widen, until, kept) in screens {
                if let (true, Some(until)) = (asked_for, until) {
                    view.screens.push(LiveScreen {
                        widen,
                        on,
                        since: asked.since,
                        until,
                        kept,
                    });
                }
            }
            let glows = [
                (&asked.row.flash, Some(asked.since + FLASH_MS), None),
                (&asked.row.glow, asked.until, asked.kept),
            ];
            for (name, until, kept) in glows {
                if let (Some(until), Some(name)) = (until, name)
                    && let Some(Loaded::Ready(Some(texture))) = view.textures.get(name)
                {
                    let frames = view
                        .glow_images
                        .entry(name.clone())
                        .or_insert_with(|| {
                            crate::scene::texture_frames(texture, model_stores.images())
                        })
                        .clone();
                    view.next_glow += 1;
                    view.glows.push(LiveGlow {
                        id: view.next_glow,
                        look: GlowLook::Texture(texture.facts.blending, frames),
                        on,
                        since: asked.since,
                        until,
                        kept,
                        root: None,
                        seconds: 0.0,
                        shells: 0,
                    });
                }
            }
        }
        let beam = asked.row.beam.as_ref().map(|name| (Node::Hand, name));
        let models = asked
            .row
            .models
            .iter()
            .map(|(node, name)| (*node, name))
            .chain(beam);
        for (part, (node, name)) in models.enumerate() {
            let Some(Loaded::Ready(Some((model, textures)))) = view.models.get(name) else {
                continue;
            };
            // One on a node of its character's model hangs from it; one hung
            // from a hook needs it (the medal's is on the ceremony's
            // clothes, the masks' on Revan's models); a beam stands at its
            // source's hand.
            // A character's head, middle and casting hand (the left, JA's
            // Force hand) as drawn: a body JA's rig poses leaves its model's
            // own nodes for them where the model rests them.
            let posed = |id: SimId, node: Node| {
                let location = match node {
                    Node::Head => sim::combat::Location::Head,
                    Node::Impact => sim::combat::Location::Chest,
                    Node::Hand => sim::combat::Location::HandLeft,
                    Node::Root | Node::Hook(_) => return None,
                };
                hitboxes.0.get(&id)?[location as usize]
            };
            let on = |id: SimId, node: Node| {
                let rooted = rooted(current, id);
                let body = object_root(
                    current,
                    id,
                    bodies.as_deref(),
                    made.as_deref(),
                    &placed,
                    scene,
                    primary_cell,
                )?;
                let own = body_node(
                    body,
                    |ir| node.find(ir, rooted),
                    (&children, &placed),
                    scene,
                );
                match posed(id, node) {
                    Some(drawn) => Some((drawn, own.map_or(node.height(), |(_, height)| height))),
                    None => own,
                }
            };
            let beam = asked.source.filter(|_| node == Node::Hand);
            // A beam leaves its source's casting hand as drawn (as
            // `force_view`'s lightning).
            let at_node = match (asked.anchor, beam) {
                (Anchor::On(id), None) => on(id, node),
                (_, Some(source)) => posed(source, Node::Hand).map(|hand| (hand, 0.0)),
                _ => None,
            };
            let hooked = at_node.filter(|_| matches!(node, Node::Hook(_)));
            if hooked.is_none() && matches!(node, Node::Hook(_)) {
                continue;
            }
            let height = |id: Option<SimId>, node: Node| match id {
                Some(id) => on(id, node).map_or_else(
                    || {
                        if rooted(current, id) {
                            0.0
                        } else {
                            node.height()
                        }
                    },
                    |(_, height)| height,
                ),
                None => node.height(),
            };
            let target = match asked.anchor {
                Anchor::On(id) => Some(id),
                Anchor::At(_) => None,
            };
            let stands = height(beam.or(target), node);
            let aims_at = beam
                .and(target)
                .and_then(|id| on(id, Node::Impact))
                .map(|(entity, _)| entity);
            let aims = height(target, Node::Impact);
            let mut spawning = Spawning {
                spawner: model_stores.spawner(
                    (textures, Some(&scene.images)),
                    scene.area_light(),
                    Batch::default(),
                ),
                hazes: &mut hazes,
                textures,
                lit: scene.lit,
                root: hooked.map_or(root, |(entity, _)| entity),
                seed: u32::from(asked.since as u16) | 1,
                commands: &mut commands,
            };
            let spawned = spawning.spawn(model.copy(), true);
            let on_feet = node == Node::Root && beam.is_none() && !asked.row.aimed;
            view.live.push(Live {
                shell: on_feet
                    .then(|| Shell::of(&spawned.model.placed.ir))
                    .flatten(),
                sides: Sides::Shared,
                spawned,
                anchor: asked.anchor,
                hung: hooked.is_some(),
                follows: at_node
                    .filter(|_| hooked.is_none())
                    .map(|(entity, _)| entity),
                aims_at,
                stands,
                aims,
                since: asked.since,
                until: asked.until,
                lasting: is_lasting(asked.until, asked.permanent, &asked.row),
                source: if node == Node::Hand {
                    asked.source
                } else {
                    None
                },
                part,
                frames: 0,
                kept: asked.kept,
                glows: asked.glows,
                aimed: asked.row.aimed,
            });
        }
    }
}

#[derive(Clone, Copy)]
struct Phase<'a> {
    name: &'a str,
    looping: bool,
    since: u64,
}

impl Phase<'_> {
    fn is(&self, anim: &Anim) -> bool {
        anim.name == self.name
            && anim.looping == self.looping
            && anim.since == self.since
            && !anim.overlay
    }

    fn anim(self) -> Anim {
        Anim {
            name: self.name.to_string(),
            looping: self.looping,
            overlay: false,
            since: self.since,
        }
    }
}

/// The clip an effect's model plays at `now_ms`, if any. An effect plays
/// its `impact` once from its beginning. An effect that is not a lasting
/// one and has no `impact` plays its first clip once instead. A lasting
/// effect then plays its `duration` round and round until its end, and
/// then its `cessation` once.
fn phase(live: &Live, now_ms: f64) -> Option<Phase<'_>> {
    let once = |name, since| Phase {
        name,
        looping: false,
        since,
    };
    let clips = &live.spawned.model.clips;
    let impact = clips
        .get("impact")
        .map(|clip| (clip.length * 1000.0) as u64);
    if !live.lasting {
        return match impact {
            Some(_) => Some(once("impact", live.since)),
            None => (live.spawned.model.placed.ir.animations.first())
                .map(|clip| once(clip.name.as_str(), live.since)),
        };
    }
    let started = live.since + impact.unwrap_or(0);
    let ended = live.until.is_some_and(|until| now_ms >= until as f64);
    // Its clip while it lasts: `duration`, else its own (the shields'
    // `default`).
    let lasting = clips
        .contains_key("duration")
        .then_some("duration")
        .or_else(|| {
            live.spawned
                .model
                .placed
                .ir
                .animations
                .iter()
                .map(|clip| clip.name.as_str())
                .find(|name| !matches!(*name, "impact" | "cessation"))
        });
    match (now_ms < started as f64, ended, lasting) {
        (true, ..) => Some(once("impact", live.since)),
        (false, false, Some(name)) => Some(Phase {
            looping: true,
            ..once(name, started)
        }),
        (false, true, _) if clips.contains_key("cessation") => {
            Some(once("cessation", live.until.unwrap_or(started)))
        }
        _ => None,
    }
}

fn set_phase(live: &mut Live, now_ms: f64) {
    let phase = phase(live, now_ms);
    let same = match (phase, live.spawned.anims.as_slice()) {
        (None, []) => true,
        (Some(phase), [anim]) => phase.is(anim),
        _ => false,
    };
    if !same {
        live.spawned.anims = phase.map(Phase::anim).into_iter().collect();
    }
}

/// The scene camera with what particle trimming reads from it
/// (`model_fx::quad_view`): its projection, its viewport and its mip bias.
type SceneCameraView<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Option<&'static Projection>,
        Option<&'static Camera>,
        Option<&'static bevy::render::camera::MipBias>,
    ),
    SceneCamera,
>;

/// Poses each effect where its character is and by its clips, puts a
/// beam's ends on its target, holds the lasting ones' sounds, and draws
/// their emitters; one done (ended, its clips over, its particles gone, or
/// `LIFE_MS` past its end) goes.
#[allow(clippy::too_many_arguments)]
fn draw<H: crate::model_spawn::RenderHub>(
    view: ResMut<ScriptFx>,
    presented: Res<PresentedSnapshot>,
    posing: ParamSet<(Query<&mut Transform>, Drawing)>,
    mut looks: StaticSystemParam<H::Looks>,
    cameras_globals: (SceneCameraView, Query<&GlobalTransform>),
    facts_dump_due: (ResMut<console::DumpFacts>, Res<console::DumpDue>),
    loops_carried_ambience: (
        ResMut<Loops>,
        ResMut<crate::scene::CarriedLights>,
        Res<crate::ambience::Ambience>,
    ),
    swap_hitboxes_doors_own: (
        Res<SceneSwap>,
        Res<crate::cast::Hitboxes>,
        Res<crate::sim_host::PresentedDoors>,
        Option<Res<OwnSeat>>,
    ),
    lighting_room_light: (
        Option<Res<crate::rolloff::LightingMode>>,
        crate::particle_light::ParticleLight,
        Option<Res<crate::scene::RenderOrigin>>,
    ),
    commands: Commands,
) {
    let looks = <H::Looks as crate::model_spawn::LooksParam>::looks(&mut looks);
    draw_with(
        view,
        presented,
        posing,
        looks,
        cameras_globals,
        facts_dump_due,
        loops_carried_ambience,
        swap_hitboxes_doors_own,
        lighting_room_light,
        commands,
    )
}

#[allow(clippy::too_many_arguments)]
fn draw_with(
    mut view: ResMut<ScriptFx>,
    presented: Res<PresentedSnapshot>,
    mut posing: ParamSet<(Query<&mut Transform>, Drawing)>,
    looks: &mut dyn crate::model_fx::FxLooks,
    (cameras, globals): (SceneCameraView, Query<&GlobalTransform>),
    (mut facts, dump_due): (ResMut<console::DumpFacts>, Res<console::DumpDue>),
    (mut loops, mut carried, ambience): (
        ResMut<Loops>,
        ResMut<crate::scene::CarriedLights>,
        Res<crate::ambience::Ambience>,
    ),
    (swap, hitboxes, doors, own): (
        Res<SceneSwap>,
        Res<crate::cast::Hitboxes>,
        Res<crate::sim_host::PresentedDoors>,
        Option<Res<OwnSeat>>,
    ),
    (lighting, room_light, origin): (
        Option<Res<crate::rolloff::LightingMode>>,
        crate::particle_light::ParticleLight,
        Option<Res<crate::scene::RenderOrigin>>,
    ),
    mut commands: Commands,
) {
    let view = &mut *view;
    let origin_ref = origin.as_deref();
    let enhanced = lighting.is_some_and(|lighting| lighting.enhanced());
    if dump_due.0 {
        let rows = match &view.table {
            Some(Loaded::Ready(rows)) => Some(rows.len()),
            _ => None,
        };
        facts.0.insert(
            "script_fx".into(),
            serde_json::json!({
                "rows": rows,
                "asked": view.asked.len(),
                "live": view.live.iter().map(|live| serde_json::json!({
                    "model": live.spawned.model.placed.ir.name,
                    "anims": live.spawned.anims.iter().map(|a| a.name.clone()).collect::<Vec<_>>(),
                    "since": live.since,
                    "until": live.until,
                    // On a node of its character (else a height over its feet).
                    "follows": live.follows.and_then(|node| globals.get(node).ok()).map(|node| {
                        crate::scene::to_game_world(node.translation(), origin_ref).to_array()
                    }),
                    "aims_at": live.aims_at.and_then(|node| globals.get(node).ok()).map(|node| {
                        crate::scene::to_game_world(node.translation(), origin_ref).to_array()
                    }),
                    "aims": live.aims,
                    "feet": match live.anchor {
                        Anchor::On(id) => feet(presented.0.current(), id).map(|at| at.to_array()),
                        Anchor::At(at) => Some(at.to_array()),
                    },
                    "stands": live.stands,
                    // What its glowing particles light: where, colour, how much.
                    "glow": live.spawned.glow().map(|(colour, weight)| (colour.to_array(), weight)),
                    "glows": live.glows,
                    // Each emitter: node, its texture, blend and facing,
                    // reference node, its target, particles.
                    "sprays": live.spawned.sprays.iter().map(|spray| {
                        let emitter = &live.spawned.model.fx.emitters[spray.emitter];
                        (
                            emitter.node.clone(),
                            (&emitter.texture, format!("{:?} {:?}", emitter.blend, emitter.facing), emitter.grid),
                            spray.reference,
                            spray.target.map(|t| t.to_array()),
                            spray.particles(),
                        )
                    }).collect::<Vec<_>>(),
                })).collect::<Vec<_>>(),
                "held": view.held.iter().map(|held| held.name.clone()).collect::<Vec<_>>(),
                // Each glow: on whom, until when, its shells.
                "glows": view.glows.iter().map(|live| (live.on.0, live.until, live.shells))
                    .collect::<Vec<_>>(),
                "textures": view.textures.keys().collect::<Vec<_>>(),
                "models": view.models.keys().collect::<Vec<_>>(),
            }),
        );
    }
    let (previous, current) = (presented.0.previous(), presented.0.current());
    let alpha = f64::from(presented.0.alpha());
    let now_ms =
        previous.time_ms as f64 + (current.time_ms as f64 - previous.time_ms as f64) * alpha;
    let base = |anchor: Anchor| match anchor {
        Anchor::At(at) => Some(at),
        Anchor::On(id) => feet(current, id),
    };
    // A lasting effect's sound, held while it lasts and its character is
    // there, as a visual effect's sound plays.
    let (falloff, gain) = ambience.placed(Group::SpellEffect);
    view.held.retain(|held| {
        let at = base(held.anchor);
        let lasts = held.until.is_none_or(|until| now_ms < until as f64);
        if let (Some(at), true) = (at, lasts) {
            loops.0.push(Hold {
                falloff,
                gain,
                ..Hold::at(
                    held.name.clone(),
                    (at + Vec3::Z * IMPACT_M) / collision::UNIT,
                )
            });
        }
        at.is_some() && lasts
    });
    if view.live.is_empty() {
        view.drawn_ms = None;
        carried.set_if_neq(crate::scene::CarriedLights(Vec::new()));
        return;
    }
    let dt = view
        .drawn_ms
        .replace(now_ms)
        .filter(|was| *was <= now_ms)
        .map_or(0.0, |was| ((now_ms - was) / 1000.0) as f32);
    // One whose character is gone ends there.
    for live in &mut view.live {
        if base(live.anchor).is_none() {
            let now = now_ms as u64;
            live.until = Some(live.until.map_or(now, |until| until.min(now)));
        }
    }
    let target_point = |live: &Live, at: Vec3| {
        live.aims_at
            .and_then(|node| globals.get(node).ok())
            .map_or(at + Vec3::Z * live.aims, |node| {
                crate::scene::to_game_world(node.translation(), origin_ref)
            })
    };
    let me = crate::cast::me(current, own.map_or(sim::Seat(0), |own| own.0));
    let eye = (cameras.iter().next())
        .and_then(|(camera, ..)| globals.get(camera).ok())
        .map(|camera| crate::scene::to_game_world(camera.translation(), origin_ref));
    let mut shell_sides = vec![None; view.live.len()];
    {
        let mut transforms = posing.p0();
        for (live, sides) in view.live.iter_mut().zip(&mut shell_sides) {
            // One hung from its character's node stays where it hangs.
            if let Some(at) = base(live.anchor).filter(|_| !live.hung)
                && let Ok(mut transform) = transforms.get_mut(live.spawned.root)
            {
                // A beam stands at its source's hand, its +Y toward the
                // target: every beam model's emitters fire, and its
                // reference nodes stand, along its +Y.
                let from = live.source.and_then(|source| feet(current, source));
                // One on a node stands and turns as the node is drawn, as
                // the executable attaches it: the rancor's burst leaves its
                // mouth along `talkdummy`'s +Y, wherever it faces.
                let drawn = live
                    .follows
                    .and_then(|node| globals.get(node).ok())
                    .map(|node| {
                        let (_, turn, at) = node.to_scale_rotation_translation();
                        let to_game = crate::scene::game_to_bevy().inverse();
                        (crate::scene::to_game_world(at, origin_ref), to_game * turn)
                    });
                let stands = drawn.map_or(from.unwrap_or(at) + Vec3::Z * live.stands, |d| d.0);
                let target = target_point(live, at);
                let way = (target - stands).normalize_or(Vec3::Y);
                // One on a character's feet turns as its character looks,
                // as the executable's root node turns with the creature:
                // its +Y along the view's yaw (the aim the sim casts along,
                // `ps.view`, which every machine has), and one emitted along
                // the aim (`aimed`) its pitch too, about the head.
                let view = match live.anchor {
                    Anchor::On(id) => current.get(id).and_then(|entity| entity.player),
                    Anchor::At(_) => None,
                }
                .map(|ps| ps.view);
                let (turn, stands) = match (from, drawn, view) {
                    (Some(_), _, _) => (Quat::from_rotation_arc(Vec3::Y, way), stands),
                    (None, Some((_, turn)), _) => (turn, stands),
                    (None, None, Some([pitch, yaw, _])) => {
                        aimed_turn(stands, (pitch, yaw), live.aimed)
                    }
                    (None, None, None) => (Quat::IDENTITY, stands),
                };
                *transform = Transform::from_translation(stands).with_rotation(turn);
                if let (Some(shell), Some(eye), Anchor::On(id)) = (live.shell, eye, live.anchor)
                    && Some(id) == me
                {
                    *sides = Some(shell.sides(eye.distance(stands + turn * shell.centre)));
                }
            }
            // Its clips begin as it is first shown: a burst at its clip's
            // start (KOTOR's sparks detonate at 0) is not spent hidden.
            if live.frames < HIDDEN_FRAMES {
                live.since = live.since.max(now_ms.ceil() as u64);
            }
            set_phase(live, now_ms);
            live.spawned.with_anims(|spawned, anims| {
                fx_model::animate(spawned, anims, (now_ms, dt), Vec::new(), &mut transforms);
            });
            if live.source.is_some()
                && let Some(target) = base(live.anchor)
            {
                aim_beam(&live.spawned, target_point(live, target), &mut transforms);
            }
        }
    }
    // The lights of the lasting ones shown (a worn item's light): where
    // their nodes stand, for the scene's lights (`scene::CarriedLights`).
    // Most of these lights have dynamic type 2, the room lamps' type. A
    // type 2 light lights characters and placeables, but not the rooms. A
    // room lamp's light is already in the room's lightmap, so the rooms
    // must not take it twice. The original game does not light the rooms
    // with a held Glow Rod either (#457), and Classic lighting keeps that.
    // A light that a character carries is never in a lightmap. So under
    // Enhanced lighting it is built as a fight's light, which lights the
    // rooms' walls and floors as well. A fight's light is the only kind of
    // light the rooms' baked surfaces take.
    let kind = |ambient_only: bool, dynamic_type: u32| {
        if enhanced {
            crate::lights::fight_kind(ambient_only)
        } else {
            crate::lights::lamp_kind(ambient_only, dynamic_type)
        }
    };
    let lamps: Vec<Lamp> = view
        .live
        .iter()
        .map(|live| Lamp {
            shown: live.frames >= HIDDEN_FRAMES,
            key: live
                .kept
                .filter(|_| matches!(live.anchor, Anchor::On(_)))
                .map(|kept| LightKey {
                    kept,
                    part: live.part,
                    lasting: live.lasting,
                    source: live.source,
                }),
            glowing: live.glows && live.spawned.glow().is_some(),
        })
        .collect();
    let lights: Vec<&Live> = lit_copies(&lamps)
        .into_iter()
        .map(|index| &view.live[index])
        .collect();
    let lit: Vec<crate::lights::GpuLight> = {
        let transforms = posing.p0();
        lights
            .iter()
            .filter(|live| live.lasting)
            .filter_map(|live| Some((live, transforms.get(live.spawned.root).ok()?)))
            .flat_map(|(live, root)| {
                let ir = &live.spawned.model.placed.ir;
                ir.lights.iter().map(move |light| {
                    let local = crate::scene::to_mat4(&ir.nodes[light.node].world)
                        .transform_point3(Vec3::ZERO);
                    let position =
                        crate::scene::to_bevy_world(root.transform_point(local), origin_ref);
                    crate::lights::GpuLight {
                        position_radius: position.extend(light.radius),
                        color_multiplier: Vec3::from_array(light.color).extend(light.multiplier),
                        kind: kind(light.ambient_only, light.dynamic_type),
                        ..Default::default()
                    }
                })
            })
            .chain(lights
                    .iter()
                    .filter(|live| live.glows)
                    // Where it is drawn (Bevy's space); a beam halfway to
                    // where it ends, on its target.
                    .filter_map(|live| {
                        let (colour, weight) = live.spawned.glow()?;
                        let drawn = globals.get(live.spawned.root).ok()?.translation();
                        let at = match (live.source, base(live.anchor)) {
                            (Some(_), Some(target)) => {
                                let target = target_point(live, target);
                                (drawn + crate::scene::to_bevy_world(target, origin_ref)) / 2.0
                            }
                            _ => drawn,
                        };
                        Some(glow_light(at, colour, weight))
                    }))
            .collect()
    };
    carried.set_if_neq(crate::scene::CarriedLights(lit));
    let mut drawing = posing.p1();
    let cam_info = cameras
        .iter()
        .next()
        .and_then(|(camera, proj, cam_comp, bias)| {
            let t = drawing.transforms.get(camera).ok()?;
            let cam_world = globals
                .get(camera)
                .ok()
                .map_or(t.translation, GlobalTransform::translation);
            let vh = cam_comp
                .and_then(|c| {
                    c.physical_viewport_size()
                        .or_else(|| c.physical_target_size())
                })
                .map_or(720.0, |s| s.y as f32);
            Some((
                t.rotation,
                proj.cloned(),
                cam_world,
                vh,
                bias.map_or(0.0, |b| b.0),
            ))
        });
    let turn = cam_info.as_ref().map_or(Quat::IDENTITY, |(rot, ..)| *rot);
    let facing = fx_model::facing(turn);
    let cam_quad = cam_info
        .as_ref()
        .and_then(|(_, proj, cam_world, vh, bias)| {
            proj.as_ref().map(|p| (p, *cam_world, *vh, *bias))
        });
    // What their bouncing particles meet: the level, the bodies as drawn.
    let states = doors.of(&presented.0, &swap);
    let bodies = crate::particle_surfaces::bodies(&hitboxes, &globals);
    let meets = |from: Vec3, to: Vec3| {
        crate::particle_surfaces::meets(&swap.level, states.as_deref(), &bodies, (from, to))
    };
    let mut begun: Vec<_> = (view.live.iter_mut().zip(shell_sides))
        .map(|(live, sides)| {
            // Hidden until its materials are its own; shown while a clip plays
            // or a lasting one lasts; then its particles live out.
            let lasts = live.lasting && live.until.is_none_or(|until| now_ms < until as f64);
            let playing = lasts
                || !live.spawned.anims.is_empty()
                    && fx_model::plays(&live.spawned.model, &live.spawned.anims, now_ms);
            let ready = live.frames >= HIDDEN_FRAMES;
            live.frames += 1;
            let shown = if playing && ready {
                Visibility::Inherited
            } else {
                Visibility::Hidden
            };
            if let Ok(mut visibility) = drawing.visibility.get_mut(live.spawned.root) {
                visibility.set_if_neq(shown);
            }
            let mut begun = drawing.begin_effects(&mut *looks, &mut live.spawned, (now_ms, dt));
            // Another character's bubble, or one the camera no longer
            // follows, is drawn as KOTOR draws it. A bubble the camera stays
            // far outside of keeps its own material, drawn from the front.
            let (sides, first) = match live.sides {
                Sides::Shared => (sides.filter(|&sides| sides != (1.0, 0.0)), true),
                Sides::Own { set } => (
                    Some(sides.unwrap_or((1.0, 0.0))).filter(|&sides| set != Some(sides)),
                    false,
                ),
            };
            if let Some(sides) = sides {
                live.sides = match drawing.sides(&mut *looks, begun.spawned(), first, sides) {
                    fx_model::SidesSet::Waiting => live.sides,
                    fx_model::SidesSet::Partly => Sides::Own { set: None },
                    fx_model::SidesSet::All => Sides::Own { set: Some(sides) },
                };
            }
            begun.light(&room_light, &globals, dt);
            begun
        })
        .collect();
    // The effects' particles step on the compute threads and on this
    // thread. Each thread takes the next effect from a shared queue until
    // none are left. A few effects hold most of the bouncing particles, so
    // even shares of the effects would leave one thread with most of the
    // work. Each effect touches only its own state. The level and the
    // bodies are only read.
    let effects = begun.len();
    let particles: usize = begun.iter().map(fx_model::Begun::particles).sum();
    let pool = ComputeTaskPool::get();
    let queue = std::sync::Mutex::new(begun.iter_mut());
    let step_queued = |queue: &std::sync::Mutex<std::slice::IterMut<'_, fx_model::Begun>>| {
        while let Some(begun) = queue.lock().ok().and_then(|mut queue| queue.next()) {
            let qv = cam_quad.and_then(|(proj, cam_world, vh, bias)| {
                model_fx::quad_view(cam_world, proj, vh, bias, globals.get(begun.root()).ok())
            });
            fx_model::step_sprays_viewed(begun, Some(&meets), dt, facing, qv);
        }
    };
    // With few particles, this thread steps them all, as handing them out
    // would cost more than it saves. Otherwise this thread works the queue
    // itself instead of running the pool's other tasks while it waits.
    // Another system's long task could otherwise hold up this system, and
    // with it the frame.
    let helpers = match particles < SHARED_PARTICLES {
        true => 0,
        false => pool.thread_num().min(effects).saturating_sub(1),
    };
    pool.scope_with_executor(false, None, |scope| {
        for _ in 0..helpers {
            let (queue, step_queued) = (&queue, &step_queued);
            scope.spawn(async move { step_queued(queue) });
        }
        step_queued(&queue);
    });
    for begun in begun {
        drawing.finish_effects(&mut *looks, begun);
    }
    view.live.retain(|live| {
        let end = live.until.map_or(live.since, |until| until.max(live.since)) as f64;
        let ended = live.until.is_some() || !live.lasting;
        let playing = fx_model::plays(&live.spawned.model, &live.spawned.anims, now_ms);
        let particles = live
            .spawned
            .sprays
            .iter()
            .any(|spray| spray.particles() > 0);
        let keep = !(ended && now_ms >= end) || (playing || particles) && now_ms < end + LIFE_MS;
        if !keep {
            live.spawned.despawn(&mut commands);
        }
        keep
    });
}

/// Finds the drawn model of each glowing creature, door, or placeable, and
/// how far into its glow it is; a glow ended, or whose object is gone, is
/// dropped (`script_glow_view` draws them).
#[allow(clippy::too_many_arguments)]
fn glow(
    mut view: ResMut<ScriptFx>,
    presented: Res<PresentedSnapshot>,
    (roots, made, primary): (
        Option<Res<BodyRoots>>,
        Option<Res<crate::made::Made>>,
        PrimaryScene,
    ),
    placed: Query<(Entity, &SceneModel), Without<DormantCell>>,
    (own, mut screen): (Option<Res<OwnSeat>>, ResMut<OwnScreen>),
) {
    let Some((primary_cell, scene)) = primary.cell().zip(primary.get()) else {
        return;
    };
    let current = presented.0.current();
    let now = current.time_ms;
    // The player's own screen: the newest widening on its body, a blur.
    let me = crate::cast::me(current, own.map_or(sim::Seat(0), |own| own.0));
    view.screens.retain(|live| now < live.until);
    // The speed powers' widening and blur are not drawn over a
    // conversation.
    let talking = current.talk.here().next().is_some();
    let mine = || {
        view.screens
            .iter()
            .filter(|live| !talking && Some(live.on) == me && live.since <= now)
    };
    let widen = mine()
        .filter(|live| live.widen)
        .max_by_key(|live| live.since)
        .map(|live| (live.since, live.until));
    let blur = if mine().any(|live| !live.widen) {
        1.0
    } else {
        0.0
    };
    let shake = view.shake.filter(|shake| now < shake.from + shake.total);
    view.shake = shake;
    if screen.widen != widen || screen.blur != blur || screen.shake != shake {
        *screen = OwnScreen { widen, blur, shake };
    }
    view.glows
        .retain(|live| now < live.until && current.get(live.on).is_some());
    for live in &mut view.glows {
        live.root = object_root(
            current,
            live.on,
            roots.as_deref(),
            made.as_deref(),
            &placed,
            scene,
            primary_cell,
        );
        live.seconds = now.saturating_sub(live.since) as f32 / 1000.0;
    }
}

/// A bubble round a character: a model whose meshes make one round, closed
/// shell about the body, as the shields' spheres do.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Shell {
    /// In the model's space (metres).
    centre: Vec3,
    radius: f32,
}

impl Shell {
    fn of(ir: &asset_odyssey::model::ModelIr) -> Option<Shell> {
        let points: Vec<Vec3> = (ir.meshes.iter())
            .flat_map(|mesh| {
                let world = crate::scene::to_mat4(&ir.nodes[mesh.node].world);
                (mesh.positions.iter()).map(move |at| world.transform_point3(Vec3::from_array(*at)))
            })
            .collect();
        let (low, high) = (points.iter()).fold((Vec3::MAX, Vec3::MIN), |(low, high), at| {
            (low.min(*at), high.max(*at))
        });
        let (centre, size) = ((low + high) / 2.0, high - low);
        let (near, radius) = (points.iter()).fold((f32::MAX, 0.0f32), |(near, far), at| {
            let away = at.distance(centre);
            (near.min(away), far.max(away))
        });
        let round = size.min_element() >= SHELL_ROUND * size.max_element();
        (round && radius >= SHELL_MIN_M && near >= SHELL_INNER_SHARE * radius)
            .then_some(Shell { centre, radius })
    }

    /// What its front faces' and its back faces' alpha are multiplied by
    /// with the camera `distance` metres from its centre
    /// (`game_render::material::GpuAnimated::sides`).
    fn sides(self, distance: f32) -> (f32, f32) {
        let t = ((self.radius + SHELL_FADE_M - distance) / SHELL_FADE_M).clamp(0.0, 1.0);
        let inside = t * t * (3.0 - 2.0 * t);
        (1.0 - inside, SHELL_TINT * inside)
    }
}

/// The scene entity rooting `id`'s drawn model: a creature's `BodyRoots`
/// entry, or a door's / placeable's `SceneModel` root (runtime-spawned
/// placeables via `Made::prop_root`, module-placed ones via `ActiveScenes`).
fn object_root(
    snapshot: &sim::Snapshot,
    id: SimId,
    bodies: Option<&BodyRoots>,
    made: Option<&crate::made::Made>,
    placed: &Query<(Entity, &SceneModel), Without<DormantCell>>,
    scene: &crate::viewer::LoadedScene,
    primary_cell: RenderCell,
) -> Option<Entity> {
    let entity = snapshot.get(id)?;
    match entity.kind {
        sim::Kind::Object(ObjectKind::Door, index) => {
            let model = *scene.instance_models.get(&index)?;
            placed
                .iter()
                .find(|(_, scene_model)| {
                    scene_model.cell == primary_cell && scene_model.index == model
                })
                .map(|(root, _)| root)
        }
        sim::Kind::Object(ObjectKind::Placeable, index) => {
            made.and_then(|made| made.prop_root(index)).or_else(|| {
                let model = *scene.instance_models.get(&index)?;
                placed
                    .iter()
                    .find(|(_, scene_model)| {
                        scene_model.cell == primary_cell && scene_model.index == model
                    })
                    .map(|(root, _)| root)
            })
        }
        _ => bodies?.0.get(&id).copied(),
    }
}

/// How a model on a character's feet at `stands` turns for the
/// character's view (`pitch`, `yaw`; degrees, pitch positive looking down):
/// its +Y along the yaw, and, `aimed`, down or up by the pitch about the
/// head (`HEAD_M` over the feet), where it moves to.
fn aimed_turn(stands: Vec3, (pitch, yaw): (f32, f32), aimed: bool) -> (Quat, Vec3) {
    let pitch = if aimed { pitch } else { 0.0 };
    let turn = Quat::from_rotation_z((yaw - 90.0).to_radians())
        * Quat::from_rotation_x((-pitch).to_radians());
    let head = Vec3::Z * HEAD_M;
    (turn, stands + head - turn * head)
}

/// The entity of the node `pick` selects on a model under `root` (its own,
/// or one hung from it: a head), if it has one, and its rest height over
/// that model's root (metres).
#[allow(clippy::type_complexity)]
fn body_node(
    root: Entity,
    pick: impl Fn(&asset_odyssey::model::ModelIr) -> Option<usize>,
    (children, placed): (
        &Query<&Children>,
        &Query<(Entity, &SceneModel), Without<DormantCell>>,
    ),
    scene: &crate::viewer::LoadedScene,
) -> Option<(Entity, f32)> {
    std::iter::once(root)
        .chain(children.iter_descendants(root))
        .find_map(|entity| {
            let (_, model) = placed.get(entity).ok()?;
            let ir = &scene.models.get(model.index)?.ir;
            let node = pick(ir)?;
            Some((*model.nodes.get(node)?, ir.nodes[node].world[2][3]))
        })
}

/// What a light of a lasting effect is shared by. That is the character
/// and row the sim keeps the effect as, the model's place among the row's
/// models, and a beam's source. Two models of one row on the same node,
/// such as a power's fizzle and its beam at the hand, keep a light each. A
/// row's start models last and its end models do not, so an end model never
/// shares the light of a start model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LightKey {
    kept: (SimId, u16),
    part: usize,
    lasting: bool,
    source: Option<SimId>,
}

/// What `lit_copies` reads of one model of an effect in play. `shown` is
/// false while the model is still hidden after it was spawned
/// (`HIDDEN_FRAMES`). `key` is None for an effect the sim does not keep,
/// and for one placed at a point in the world rather than on a character.
/// `glowing` is true when its particles give a glow this frame.
#[derive(Debug, Clone, Copy)]
struct Lamp {
    shown: bool,
    key: Option<LightKey>,
    glowing: bool,
}

/// The places in `lamps` of the models whose lights are drawn, in order.
/// A hidden model gives no light. A model with no key always gives its
/// light. Of the shown models that share a key, only one gives a light.
/// It is the first one that glows, or the first one when none glows.
///
/// A script that applies a lasting effect again stacks one more copy on its
/// object, as the original game does. TSL's damaged HK-47 takes a new sparks
/// effect at the end of each conversation. Each copy's particles start from
/// their own seed, so their glows can differ.
fn lit_copies(lamps: &[Lamp]) -> Vec<usize> {
    let mut chosen: Vec<(Option<LightKey>, usize)> = Vec::new();
    for (index, lamp) in lamps.iter().enumerate().filter(|(_, lamp)| lamp.shown) {
        let Some(key) = lamp.key else {
            chosen.push((None, index));
            continue;
        };
        match chosen.iter_mut().find(|(kept, _)| *kept == Some(key)) {
            Some((_, first)) if lamp.glowing && !lamps[*first].glowing => *first = index,
            Some(_) => {}
            None => chosen.push((Some(key), index)),
        }
    }
    chosen.into_iter().map(|(_, index)| index).collect()
}

/// A visual's glow (`fx_model::Spawned::glow`: its colour and how much of
/// it there is) at `at` (Bevy's space) as a fight's light (`GLOW_*`).
fn glow_light(at: Vec3, colour: Vec3, weight: f32) -> crate::lights::GpuLight {
    use crate::lights::{GpuLight, fight_kind};
    let share = (weight / GLOW_FULL).min(1.0);
    GpuLight {
        position_radius: at.extend(GLOW_RADIUS),
        color_multiplier: colour.extend(GLOW_STRENGTH * share),
        kind: fight_kind(false),
        ..Default::default()
    }
}

/// A beam's ends on its target: every lightning and point-to-point
/// emitter's reference node of `spawned` moved to `target` (game space),
/// whatever its clips pose.
fn aim_beam(spawned: &Spawned, target: Vec3, transforms: &mut Query<&mut Transform>) {
    let ir = &spawned.model.placed.ir;
    let placed: Vec<(Entity, Vec3)> = spawned
        .sprays
        .iter()
        .filter_map(|spray| {
            let reference = spray.reference?;
            let local = |e: Entity| transforms.get(e).ok().map(|t| t.to_matrix());
            let root = local(spawned.root)?;
            let parent = ir.nodes[reference].parent.map_or(Mat4::IDENTITY, |parent| {
                fx_model::node_matrix(spawned, parent, local)
            });
            let at = (root * parent).inverse().transform_point3(target);
            Some((spawned.nodes[reference], at))
        })
        .collect();
    for (entity, at) in placed {
        if let Ok(mut transform) = transforms.get_mut(entity) {
            transform.translation = at;
        }
    }
}
