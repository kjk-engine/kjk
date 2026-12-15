//! The first-person camera (`CameraMode::First`): the eye in the player's
//! own head as drawn, looking along the player's view, and the head kept
//! from the eye (`UNSEEN`) so the body, arms and weapons show below it. The
//! head still casts its shadow. JA had the like (`cg_fpls`,
//! left disabled): a headless body with the view at its head's bolt. JA's
//! first-person eye otherwise stands at the eye height over the origin;
//! here the head's eyes are measured from that point and the offset eased
//! (up and down slower, damping the stride's bob), so the view keeps the
//! body's sway without its animations' jolts. A step up or down eases out
//! as JA's client eases it, if quicker (`step_lag`).
//!
//! The eye is planned before the body is posed (`FirstPerson::plan`). It
//! follows the head as it was drawn on the frame before. The body's gun is
//! held up before the planned eye, and the camera then takes that same eye
//! (`FirstPerson::eye`). So the gun cannot move against the view.
//!
//! What of the own body stands near the eye is cut away as it is drawn for
//! the eye (`NEAR_CUT_TAG`, `odyssey_light_list.wesl` `near_cut`): its armour, its
//! robe, its shoulders, a hood and anything else at the head. The weapons it
//! holds are not cut. Its shadow is whole, and other players see the whole
//! body.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use asset_odyssey::hooks;
use asset_odyssey::model::{MeshIr, ModelIr};
use bevy::camera::visibility::RenderLayers;
use bevy::math::Affine3A;
use bevy::mesh::MeshTag;
use bevy::prelude::*;

use sim::{SimId, Snapshot, motion};

use crate::cast;
use crate::scene::{SceneModel, game_to_bevy, to_mat4};
use crate::viewer::LoadedScene;

/// How long the eye takes to close most (63%) of a change in where the
/// head has it from the eye height (seconds), across and up and down, and
/// how much of that change it follows, are the first-person tuning's
/// (`fp_tune::Tune::settle` and `follow`).
///
/// How long the eye takes to come down as the player crouches, or to come
/// up as the player stands (seconds). The sim moves the eye height at once.
/// Jedi Academy's client eases the change over its `DUCK_TIME` (0.1 s).
/// Here it eases a little longer, with a smooth start and end, so the eye
/// does not drop and then float back up to the drawn head.
const DUCK_S: f32 = 0.15;
/// How long a step's rise takes to ease out (seconds): JA's `STEP_TIME` is
/// 0.2, which leaves the eye in the drawn chest on a flight of stairs.
const STEP_S: f32 = 0.12;
/// The most of the steps left to ease out (metres): half JA's
/// `MAX_STEP_CHANGE` (32 units), for the same reason.
const MOST_STEP_M: f32 = 16.0 * collision::UNIT;
/// The farthest the eye strays from the eye height over the origin
/// (metres): a roll's or a knockdown's head goes farther, the eye stays.
const STRAY_M: f32 = 0.5;
/// Where the eyes are in a head model's box: across its middle, this far
/// behind its front (metres), this share of its height up (tuning, the
/// owner's approved look, as are the distances below).
const EYES_BEHIND_FRONT: f32 = 0.05;
const EYES_UP: f32 = 0.6;
/// How far the eye leans out looking straight down (metres): past the
/// chest, so the legs and feet show.
const LEAN_M: f32 = 0.3;
/// How far the eye leans back looking straight up with a gun held up
/// before it (metres, `gun_lean`).
///
/// A head that tilts back to look up carries its eyes back over the
/// shoulders. The drawn head tilts back 25° at most, so the eye stayed
/// ahead of the shoulders on every look. Looking up, the shoulders then
/// rose in the view as far as 26 cm, from below the screen to its upper
/// half, behind the eye. The arms came into the view from its sides and
/// from above, right past the eye, where they covered much of the screen.
/// The support arm also could not reach a gun held in both hands, and the
/// left arm could not reach the left pistol of a pair. With the eye leant
/// back, the shoulders keep their place below the view on every look up,
/// and the arms reach the gun as they do looking level. The gun is held up
/// before the planned eye, so it keeps its place on the screen.
const GUN_LEAN_UP_M: f32 = 0.22;
static GUN_LEAN_UP_BITS: AtomicU32 = AtomicU32::new(GUN_LEAN_UP_M.to_bits());

/// `GUN_LEAN_UP_M` as it stands.
fn gun_lean() -> f32 {
    f32::from_bits(GUN_LEAN_UP_BITS.load(Ordering::Relaxed))
}

/// How much further the eye leans out looking straight down with a gun
/// held up before it than `LEAN_M` takes it (metres, `gun_lean_down`).
///
/// The gun keeps its place before the eye, so on a look down the hand that
/// holds it stands close before the shoulder, and the elbow must fold out of
/// the line between them. With the eye only `LEAN_M` out, the folded elbow
/// would stand just under the bottom edge of the view. A shot's kick or a
/// step would then bring the elbow and the forearm into the view beside a
/// rifle or a pistol.
///
/// With the eye further out, the shoulders stand further below the view.
/// The arm reaches up the screen from under its bottom edge, as it does on
/// a level look, and the elbow hangs well below the edge.
const GUN_LEAN_DOWN_M: f32 = 0.2;
static GUN_LEAN_DOWN_BITS: AtomicU32 = AtomicU32::new(GUN_LEAN_DOWN_M.to_bits());

/// `GUN_LEAN_DOWN_M` as it stands.
fn gun_lean_down() -> f32 {
    f32::from_bits(GUN_LEAN_DOWN_BITS.load(Ordering::Relaxed))
}

/// How much less of the drawn head's sway the eye follows with a gun
/// raised all the way to the eye (a share). The first-person tuning's
/// `follow` has the eye follow 75% of the sway. With a gun at the sights
/// it follows 30%, so the sights bob little as the player walks, as in
/// Metro Exodus. Through a roll, a flip or a cartwheel the eye still rides
/// the head all the way.
const SIGHTS_STEADY: f32 = 0.6;
/// How much of the drawn head's quick sway the eye leaves out with a blade
/// in hand (a share, `blade_steady`), from side to side and up and down.
///
/// JA's runs and swings with a lightsaber move the head a long way. A run
/// sways it from side to side and up and down with every step, and a swing
/// throws the chest round. An eye that followed all of it would make the
/// view uncomfortable to watch.
///
/// An eye that followed only part of all the head's movement would also
/// follow only part of the head's lasting place, such as the lean of a
/// stance, the bow of the spine on a look down, and the body's set on a
/// slope. A start or a stop would also carry the shoulders forward past the
/// eye.
///
/// The head's movement is therefore split in two, in the frame of the
/// view's level line: ahead, to the side and up.
///
/// - Its slow part is where the head has stood over the last `BLADE_SLOW_S`
///   seconds (an eased mean). The eye follows it as it follows a head with
///   empty hands, so the eye stays in the head on a lean, a bow and a
///   slope.
/// - Its quick part is what is left: the bob of a step, the jerk of a
///   swing. Of that the eye leaves out `BLADE_STEADY` from side to side and
///   up and down. Ahead and back it follows all of it, so the shoulders
///   never pass the eye.
///
/// Looking down the own body is in the view, and any sway left out shows
/// as the body sliding under the eye. So the share goes from all of it at
/// 25° down to none from 55° down (`BLADE_STEADY_DOWN_DEG`). Through a roll,
/// a flip or a cartwheel the eye still rides the head all the way.
const BLADE_STEADY: f32 = 0.65;
const BLADE_SLOW_S: f32 = 0.6;
const BLADE_STEADY_DOWN_DEG: [f32; 2] = [25.0, 55.0];
static BLADE_STEADY_BITS: AtomicU32 = AtomicU32::new(BLADE_STEADY.to_bits());
static BLADE_SLOW_BITS: AtomicU32 = AtomicU32::new(BLADE_SLOW_S.to_bits());

/// `BLADE_STEADY` and `BLADE_SLOW_S` as they stand.
fn blade_steady() -> (f32, f32) {
    (
        f32::from_bits(BLADE_STEADY_BITS.load(Ordering::Relaxed)),
        f32::from_bits(BLADE_SLOW_BITS.load(Ordering::Relaxed)),
    )
}

/// How long the view takes to widen as a blade comes into the hand, and to
/// narrow again as it leaves (seconds, the time constant). How far the eye
/// stands back and up with a blade in hand, and how much wider the view is
/// then, are the first-person tuning's (`fp_tune`). Standing back, the eye
/// sees a swing's arm pass before it, not through it.
const WIDEN_S: f32 = 0.25;
/// A head of the body's own (`head_g`, no head model): the eyes this far
/// over its node (metres).
const EYES_OVER_NODE: f32 = 0.1;

/// The render layer that no camera draws. The meshes of the own head go on
/// it in first person, so the eye does not see the inside of the head. The
/// shadow passes draw every shown mesh whatever its layer, so the whole
/// body, head included, still casts its shadow (a hidden `Visibility` took
/// the head out of the shadow too).
const UNSEEN: usize = 13;

/// On a part of the own head that the eye does not see (`FirstPerson::hide`):
/// its meshes, and those of everything under it, go on `UNSEEN`.
#[derive(Component)]
pub(crate) struct Unseen;

/// On the head sub-mesh split out of a mixed head+body skinned mesh
/// (`split_mixed_head_mesh`, e.g. K1 `n_tusken` or TSL `p_mandalorebb`).
#[derive(Component)]
pub(crate) struct SplitHeadMesh;

/// On a body node whose `SplitHeadMesh` descendants are kept from the eye
/// while its sibling body sub-mesh remains visible.
#[derive(Component)]
pub(crate) struct HideSplitHead;

/// On a mesh that `unseen_layers` put on `UNSEEN`.
#[derive(Component)]
pub(crate) struct UnseenMesh;

/// The bit of a mesh's `MeshTag` that marks a mesh of the own body looked
/// through (`near_cut_tags`). The shaders cut away what of such a mesh
/// stands near the eye (`odyssey_light_list.wesl` and `odyssey_prepass.wesl`,
/// `near_cut`). Everything within 13 cm of the eye is cut, which takes a
/// hood, a collar and the armour round the neck. Within 22 cm, everything
/// more than 55° off the way the eye looks is cut as well. That reaches the
/// edges of a wide view, where the shoulders show. The hands that hold a
/// gun at the sights stand about 15 cm from the eye, within 45° of the way
/// it looks, so they are kept. The cut is only made for a camera with a
/// perspective, from where it stands. The shadow maps are drawn from the
/// lights, so the shadow keeps the whole body. The bit sits under the
/// owner's bit (`shadows::OWNER_TAG`), and the model's number under both.
pub(crate) const NEAR_CUT_TAG: u32 = 1 << 30;

/// On the root of the own body looked through: its meshes are cut near the
/// eye (`near_cut_tags`), but for those of the models listed, the weapons it
/// holds.
#[derive(Component, Debug, Clone, PartialEq)]
pub(crate) struct NearCutRoot(pub Vec<Entity>);

/// On a mesh whose tag `near_cut_tags` gave `NEAR_CUT_TAG` and whose material
/// was swapped to a `near_cut: true` clone (saving the original handle so it
/// is restored cleanly on exit).
#[derive(Component)]
pub(crate) struct NearCutMesh {
    original: Option<Handle<crate::material::OdysseyMaterial>>,
    cloned: Option<AssetId<crate::material::OdysseyMaterial>>,
}

/// Gives `NEAR_CUT_TAG` and a `near_cut = true` material specialization to
/// every mesh under a `NearCutRoot` but the weapons it lists, a mesh spawned
/// there later too (a new suit of armour), and takes the bit and original
/// material back from the meshes no longer under one. Runs before
/// `motion_proxy::ProxiesSynced` so motion proxies inherit both `near_cut`
/// and `NEAR_CUT_TAG` on the same frame.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub(crate) fn near_cut_tags(
    roots: Query<(Entity, &NearCutRoot)>,
    children: Query<&Children>,
    mut meshes: Query<
        (
            Option<&mut MeshTag>,
            Option<&mut MeshMaterial3d<crate::material::OdysseyMaterial>>,
            Option<&mut NearCutMesh>,
        ),
        With<Mesh3d>,
    >,
    marked: Query<Entity, With<NearCutMesh>>,
    mut materials: ResMut<Assets<crate::material::OdysseyMaterial>>,
    mut cut_materials: Local<
        HashMap<
            AssetId<crate::material::OdysseyMaterial>,
            Handle<crate::material::OdysseyMaterial>,
        >,
    >,
    mut under: Local<HashSet<Entity>>,
    mut kept: Local<HashSet<Entity>>,
    mut commands: Commands,
) {
    if roots.is_empty() && marked.is_empty() {
        return;
    }
    under.clear();
    for (root, NearCutRoot(weapons)) in &roots {
        kept.clear();
        for &model in weapons {
            kept.insert(model);
            kept.extend(children.iter_descendants(model));
        }
        for entity in std::iter::once(root).chain(children.iter_descendants(root)) {
            if kept.contains(&entity) {
                continue;
            }
            let Ok((tag, mat, existing)) = meshes.get_mut(entity) else {
                continue;
            };
            under.insert(entity);
            match tag {
                Some(mut tag) => {
                    if tag.value & NEAR_CUT_TAG == 0 {
                        tag.value |= NEAR_CUT_TAG;
                    }
                }
                None => {
                    commands
                        .entity(entity)
                        .try_insert(MeshTag::new(NEAR_CUT_TAG));
                }
            }
            let mut swapped = None;
            if let Some(mut mat) = mat {
                let id = mat.0.id();
                if materials.get(id).is_some_and(|m| !m.near_cut) {
                    let clone_handle = if let Some(cached) = cut_materials.get(&id)
                        && materials.get(cached.id()).is_some()
                    {
                        cached.clone()
                    } else {
                        let mut copied = materials.get(id).cloned().unwrap();
                        copied.near_cut = true;
                        let handle = materials.add(copied);
                        cut_materials.insert(id, handle.clone());
                        handle
                    };
                    let original = std::mem::replace(&mut mat.0, clone_handle.clone());
                    swapped = Some((original, clone_handle.id()));
                }
            }
            match (existing, swapped) {
                (Some(mut mark), Some((original, cloned))) => {
                    mark.original = Some(original);
                    mark.cloned = Some(cloned);
                }
                (None, Some((original, cloned))) => {
                    commands.entity(entity).try_insert(NearCutMesh {
                        original: Some(original),
                        cloned: Some(cloned),
                    });
                }
                (None, None) => {
                    commands.entity(entity).try_insert(NearCutMesh {
                        original: None,
                        cloned: None,
                    });
                }
                (Some(_), None) => {}
            }
        }
    }
    for entity in &marked {
        if under.contains(&entity) {
            continue;
        }
        if let Ok((tag, mat, existing)) = meshes.get_mut(entity) {
            if let Some(mut tag) = tag
                && tag.value & NEAR_CUT_TAG != 0
            {
                if tag.value == NEAR_CUT_TAG {
                    commands.entity(entity).try_remove::<MeshTag>();
                } else {
                    tag.value &= !NEAR_CUT_TAG;
                }
            }
            if let (Some(mut mat), Some(mark)) = (mat, existing)
                && let (Some(original), Some(cloned)) = (&mark.original, mark.cloned)
                && mat.0.id() == cloned
            {
                mat.0 = original.clone();
            }
        }
        commands.entity(entity).try_remove::<NearCutMesh>();
    }
    if roots.is_empty() {
        cut_materials.clear();
    }
}

/// Puts the meshes under each `Unseen` part (and `SplitHeadMesh` meshes under
/// each `HideSplitHead` node) on `UNSEEN`, a mesh spawned there later too, and
/// takes back the ones no longer hidden.
pub(crate) fn unseen_layers(
    mut commands: Commands,
    parts: Query<Entity, With<Unseen>>,
    split_parents: Query<Entity, With<HideSplitHead>>,
    children: Query<&Children>,
    meshes: Query<(Has<UnseenMesh>, Has<SplitHeadMesh>), With<Mesh3d>>,
    marked: Query<Entity, With<UnseenMesh>>,
    mut under: Local<HashSet<Entity>>,
) {
    if parts.is_empty() && split_parents.is_empty() && marked.is_empty() {
        return;
    }
    under.clear();
    for part in &parts {
        for entity in std::iter::once(part).chain(children.iter_descendants(part)) {
            let Ok((already, _)) = meshes.get(entity) else {
                continue;
            };
            under.insert(entity);
            if !already {
                commands
                    .entity(entity)
                    .try_insert((UnseenMesh, RenderLayers::layer(UNSEEN)));
            }
        }
    }
    for parent in &split_parents {
        for entity in children.iter_descendants(parent) {
            let Ok((already, is_split_head)) = meshes.get(entity) else {
                continue;
            };
            if !is_split_head {
                continue;
            }
            under.insert(entity);
            if !already {
                commands
                    .entity(entity)
                    .try_insert((UnseenMesh, RenderLayers::layer(UNSEEN)));
            }
        }
    }
    for entity in &marked {
        if !under.contains(&entity) {
            commands
                .entity(entity)
                .try_remove::<(UnseenMesh, RenderLayers)>();
        }
    }
}

/// How much smaller the own muzzle flashes play before the eyes than JA
/// plays them (its flashes are sized to be seen from its camera).
pub const FLASH_SCALE: f32 = 0.4;

/// Whose eyes the camera looks through this frame, if anyone's.
#[derive(Resource, Default)]
pub struct Eyes(pub Option<SimId>);

/// The eye's state from frame to frame.
#[derive(Default)]
pub(crate) struct FirstPerson {
    /// The eye's eased offset from the eye height over the origin (game
    /// space, metres), following the drawn head.
    offset: Option<Vec3>,
    /// Where the drawn head had its eyes when the body was last posed, from
    /// that frame's eye height eased for a crouch (game space, metres). The
    /// eye follows this on the next frame (`plan`).
    head: Option<Vec3>,
    /// Where the eye is this frame from the eye height over the origin
    /// (game space, metres). It is planned before the body is posed and
    /// kept from the walls (`plan`, `kept`). The body's gun is held up
    /// before it, and the camera takes it once the body is posed (`eye`).
    planned: Option<Vec3>,
    /// The steps' rise still eased out (metres), and how long ago the
    /// last came (seconds).
    step: (f32, f32),
    /// The change in the eye height still eased out as the player crouched
    /// or stood (metres), and how long ago it came (seconds). The eye
    /// height over the origin last frame (metres).
    duck: (f32, f32),
    height: Option<f32>,
    /// How far the eye lags behind a crouch or a stand this frame
    /// (`duck_lag`), and behind the steps (`step_lag`), in metres.
    lags: (f32, f32),
    /// What of the head is hidden.
    hidden: Vec<Entity>,
    /// Nodes whose split head sub-meshes are hidden (`HideSplitHead`).
    hidden_splits: Vec<Entity>,
    /// The own body's root whose meshes are cut near the eye, and the
    /// weapon models hung on it that are not (`NearCutRoot`).
    cut: Option<(Entity, Vec<Entity>)>,
    /// Each head model's eyes in its root's space, by scene model.
    eyes: BTreeMap<usize, Option<HungEyes>>,
    /// Each body's head, by scene model.
    heads: BTreeMap<usize, Option<Head>>,
    /// How far the view has widened for a blade in hand (0 to 1, eased).
    widened: f32,
    /// Where the drawn head has stood of late, in the frame of the view's
    /// level line (metres ahead, to the left and up): the slow part of its
    /// movement (`BLADE_STEADY`).
    slow: Option<Vec3>,
    /// How far a gun is held up before the eyes (0 to 1, eased over
    /// `WIDEN_S`): the eye leans back as it looks up by this much
    /// (`GUN_LEAN_UP_M`), and further out as it looks down
    /// (`GUN_LEAN_DOWN_M`).
    gunned: f32,
    /// How far the eye rides the drawn head through a roll, a flip or a
    /// cartwheel (0 to 1, eased over `TUMBLE_S`).
    tumble: f32,
    /// How far below where its box stands the body was drawn when it was
    /// last posed (metres, `Looking::under`). The eye is lowered by all of
    /// it on the next frame (`place`).
    under: f32,
}

/// How long the eye takes to start riding the head as a roll, a flip or a
/// cartwheel begins, and to let go as it ends (seconds, the time constant).
const TUMBLE_S: f32 = 0.08;
/// The farthest the eye follows the head from the eye height while it
/// rides the head through a tumble (metres). A roll takes the head 1.2 m
/// down, and a flip carries it about as far round.
const TUMBLE_STRAY_M: f32 = 1.6;

/// What the eye follows this frame. All of it is known before the body is
/// posed (`FirstPerson::plan`).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Planning {
    /// The eye height over the origin (game space, metres).
    pub eye_height: Vec3,
    /// How far that is over the origin (metres). It is lower while the
    /// player crouches.
    pub over_origin: f32,
    /// The view angles (degrees).
    pub angles: [f32; 3],
    /// The hand grips a blade.
    pub blade: bool,
    /// How far the player stepped up (or down) since the last frame
    /// (metres, `stepped`).
    pub stepped: f32,
    /// The seconds since the last frame.
    pub dt: f32,
    /// The body rolls, flips or cartwheels (`sim::motion::tumbles`): the
    /// eye rides its head all the way.
    pub tumbling: bool,
    /// How far the own gun is raised to the eye (0 to 1,
    /// `cast::Figure::sighted`). The eye follows the less of the head's
    /// sway the further it is raised (`SIGHTS_STEADY`).
    pub sighted: f32,
    /// A gun that shoots is held up before the eyes (`cast::Figure::gun`).
    /// The eye then leans back as it looks up (`GUN_LEAN_UP_M`), and
    /// further out as it looks down (`GUN_LEAN_DOWN_M`).
    pub gun: bool,
}

/// What the eye looks through this frame, once the body is posed.
pub(crate) struct Looking<'a> {
    /// The body: its scene model and its node entities.
    pub body: (usize, &'a [Entity]),
    /// What the eye followed when it was planned.
    pub planning: &'a Planning,
    /// The weapon models the body holds. They are not cut near the eye
    /// (`NEAR_CUT_TAG`).
    pub weapons: Vec<Entity>,
    /// How far below where its box stands the body is drawn this frame
    /// (metres, `cast::Cast::drawn_under`).
    ///
    /// On a slope a body is drawn on the floor under its middle, while its
    /// box rests on the slope with its uphill edge
    /// (`ground_lean::on_slope`). On a 25° slope that is 0.18 m lower. The
    /// planting of its feet lowers it up to 0.15 m more with a weapon out,
    /// and up to 0.25 m with none (`foot_plant`). Standing still, JA's slope
    /// stance holds the hips lower again (`cast::Figure::slope_crouch`). The
    /// eye height over the origin knows none of these. An eye that met the
    /// drop only through the drawn head would stand 7 cm higher above the
    /// head's eyes on a 25° slope than on level ground at a walk, and 43 cm
    /// higher standing with a lightsaber.
    pub under: f32,
}

/// The scene as drawn this frame: where an entity is (`place`), the head
/// models hung on a node (`hung`), and the models.
pub(crate) struct Drawn<'a> {
    pub place: &'a dyn Fn(Entity) -> Option<Affine3A>,
    pub hung: &'a dyn Fn(Entity) -> Vec<(Entity, usize)>,
    pub scene: &'a LoadedScene,
}

/// Where `entity` is drawn this frame (game space, metres), from its and
/// its ancestors' transforms as posed now (`GlobalTransform` is the last
/// frame's until they propagate).
pub(crate) fn place(
    entity: Entity,
    transforms: &Query<&mut Transform>,
    parents: &Query<&ChildOf>,
) -> Option<Affine3A> {
    let mut place = transforms.get(entity).ok()?.compute_affine();
    let mut at = entity;
    while let Ok(parent) = parents.get(at) {
        at = parent.parent();
        place = transforms.get(at).ok()?.compute_affine() * place;
    }
    Some(Affine3A::from_quat(game_to_bevy().inverse()) * place)
}

/// The models hung on `node` (a body's `headhook`), by their roots and
/// scene models.
pub(crate) fn hung(
    node: Entity,
    children: &Query<&Children>,
    models: &Query<(Entity, &SceneModel)>,
) -> Vec<(Entity, usize)> {
    children
        .get(node)
        .into_iter()
        .flatten()
        .filter_map(|&child| Some((child, models.get(child).ok()?.1.index)))
        .collect()
}

/// A body's head by its nodes: the `headhook` a head model hangs on, and
/// the head it has of its own; either or both.
#[derive(Debug, Clone, PartialEq)]
struct Head {
    hook: Option<usize>,
    own: Option<OwnHead>,
}

impl Head {
    fn of(body: &ModelIr) -> Option<Head> {
        let hook = body.node_index(hooks::HEAD_HOOK);
        let own = own_head(body);
        (hook.is_some() || own.is_some()).then_some(Head { hook, own })
    }
}

/// The head a body has of its own, modelled on it rather than hung on its
/// `headhook` (a helmet's, as a disguise's `N_SithSoldier`, a companion's
/// face, HK-47's): its head bone (`head_g`, else a creature's `head`), the
/// nodes that draw it, and where its eyes are in the bone's space. A node
/// draws the head when every mesh on it and under it does: one under the
/// bone, or one skinned mostly to the bone and what hangs under it.
#[derive(Debug, Clone, PartialEq)]
struct OwnHead {
    bone: usize,
    parts: Vec<usize>,
    split_nodes: Vec<usize>,
    eyes: Option<Vec3>,
}

fn node_under(body: &ModelIr, mut node: usize, above: usize) -> bool {
    loop {
        if node == above {
            return true;
        }
        match body.nodes[node].parent {
            Some(parent) => node = parent,
            None => return false,
        }
    }
}

/// If `part` is a skinned mesh on `body` that mixes head-weighted triangles
/// (weighted to `head_g`/`head` or its descendants) with body triangles (e.g.
/// K1 `n_tusken` `Torso`, `n_darthrevan` `torso`, TSL `p_mandalorebb` `tubes`),
/// partitions its index buffer into `(body_indices, head_indices)`.
pub(crate) fn split_mixed_head_mesh(body: &ModelIr, part: &MeshIr) -> Option<(Vec<u32>, Vec<u32>)> {
    let bone = [hooks::HEAD, "head"]
        .iter()
        .find_map(|name| body.node_index(name))?;
    let skin = part.skin.as_ref()?;
    if skin.vertex_joints.len() != part.positions.len()
        || skin.vertex_weights.len() != part.positions.len()
    {
        return None;
    }
    let head_joint: Vec<bool> = skin
        .joints
        .iter()
        .map(|&joint| node_under(body, joint, bone))
        .collect();
    if !head_joint.iter().any(|&h| h) {
        return None;
    }
    let vert_head: Vec<bool> = skin
        .vertex_joints
        .iter()
        .zip(&skin.vertex_weights)
        .map(|(joints, weights)| {
            let w: f32 = joints
                .iter()
                .zip(weights)
                .filter_map(|(&slot, &weight)| {
                    head_joint
                        .get(usize::from(slot))
                        .copied()
                        .unwrap_or(false)
                        .then_some(weight)
                })
                .sum();
            w > 0.01
        })
        .collect();
    let mut body_tris = Vec::new();
    let mut head_tris = Vec::new();
    for tri in part.indices.as_chunks::<3>().0 {
        let is_head = tri
            .iter()
            .any(|&idx| vert_head.get(idx as usize).copied().unwrap_or(false));
        if is_head {
            head_tris.extend_from_slice(tri);
        } else {
            body_tris.extend_from_slice(tri);
        }
    }
    (!body_tris.is_empty() && !head_tris.is_empty()).then_some((body_tris, head_tris))
}

fn vertex_head_eyes(body: &ModelIr, bone: usize) -> Option<HungEyes> {
    let (mut min, mut max) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for mesh in &body.meshes {
        let Some(skin) = &mesh.skin else {
            continue;
        };
        if skin.vertex_joints.len() != mesh.positions.len()
            || skin.vertex_weights.len() != mesh.positions.len()
        {
            continue;
        }
        let head_joint: Vec<bool> = skin
            .joints
            .iter()
            .map(|&joint| node_under(body, joint, bone))
            .collect();
        if !head_joint.iter().any(|&h| h) {
            continue;
        }
        let world = to_mat4(&body.nodes[mesh.node].world);
        for ((p, joints), weights) in mesh
            .positions
            .iter()
            .zip(&skin.vertex_joints)
            .zip(&skin.vertex_weights)
        {
            let w: f32 = joints
                .iter()
                .zip(weights)
                .filter_map(|(&slot, &weight)| {
                    head_joint
                        .get(usize::from(slot))
                        .copied()
                        .unwrap_or(false)
                        .then_some(weight)
                })
                .sum();
            if w > 0.5 {
                let v = world.transform_point3(Vec3::from_array(*p));
                min = min.min(v);
                max = max.max(v);
            }
        }
    }
    (min.x <= max.x).then(|| HungEyes {
        at: Vec3::new(
            (min.x + max.x) / 2.0,
            max.y - EYES_BEHIND_FRONT,
            min.z + EYES_UP * (max.z - min.z),
        ),
        size: (max - min).length(),
    })
}

fn own_head(body: &ModelIr) -> Option<OwnHead> {
    let bone = [hooks::HEAD, "head"]
        .iter()
        .find_map(|name| body.node_index(name))?;
    let under = |node: usize, above: usize| node_under(body, node, above);
    let draws_head = |mesh: &MeshIr| match &mesh.skin {
        Some(skin) => {
            let (mut head, mut all) = (0.0, 0.0);
            for (joints, weights) in skin.vertex_joints.iter().zip(&skin.vertex_weights) {
                for (&slot, &weight) in joints.iter().zip(weights) {
                    all += weight;
                    if skin
                        .joints
                        .get(usize::from(slot))
                        .is_some_and(|&joint| under(joint, bone))
                    {
                        head += weight;
                    }
                }
            }
            head > all / 2.0
        }
        None => under(mesh.node, bone),
    };
    let mut parts = vec![bone];
    for mesh in body.meshes.iter().filter(|mesh| draws_head(mesh)) {
        let node = mesh.node;
        let whole = body
            .meshes
            .iter()
            .filter(|other| under(other.node, node))
            .all(draws_head);
        if whole && !under(node, bone) && !parts.contains(&node) {
            parts.push(node);
        }
    }
    let mut split_nodes = Vec::new();
    for mesh in &body.meshes {
        if split_mixed_head_mesh(body, mesh).is_some()
            && !parts.contains(&mesh.node)
            && !split_nodes.contains(&mesh.node)
        {
            split_nodes.push(mesh.node);
        }
    }
    let eyes = box_eyes(body, |mesh| draws_head(mesh))
        .or_else(|| vertex_head_eyes(body, bone))
        .map(|eyes| {
            let bone_world = to_mat4(&body.nodes[bone].world);
            bone_world.inverse().transform_point3(eyes.at)
        });
    Some(OwnHead {
        bone,
        parts,
        split_nodes,
        eyes,
    })
}

/// How far `id` stepped up or down (metres) as drawn between `after` and
/// `until` (ms): its rise over the ticks its movement stepped, as far as
/// the view has blended into each.
pub(crate) fn stepped(history: &[Arc<Snapshot>], id: SimId, (after, until): (f64, f64)) -> f32 {
    let rise = |pair: &[Arc<Snapshot>]| {
        let [was, now] = pair else { return None };
        let (from, to) = (was.time_ms as f64, now.time_ms as f64);
        if to <= after || from >= until {
            return None;
        }
        let (was, now) = (
            cast::entity(was, id)?.player?,
            cast::entity(now, id)?.player?,
        );
        let shown = |ms: f64| ((ms - from) / (to - from).max(1.0)).clamp(0.0, 1.0) as f32;
        (now.events & motion::events::STEP != 0)
            .then(|| (now.origin[2] - was.origin[2]) * (shown(until) - shown(after)))
    };
    history.windows(2).filter_map(rise).sum::<f32>() * collision::UNIT
}

/// Where a model hung on a head's hook has its eyes, and how big it is
/// (the box's diagonal, metres): the head is the biggest of those hung
/// there (a mask or a hat is smaller).
#[derive(Debug, Clone, Copy)]
struct HungEyes {
    at: Vec3,
    size: f32,
}

/// Where a head model's eyes are in its root's space: from the box its
/// meshes fill at rest (models face +Y, Z up).
fn eyes_of(ir: &ModelIr) -> Option<HungEyes> {
    box_eyes(ir, |_| true)
}

/// Where the eyes are in the box `ir`'s meshes that `head` takes fill at
/// rest, in its root's space.
fn box_eyes(ir: &ModelIr, head: impl Fn(&MeshIr) -> bool) -> Option<HungEyes> {
    let (mut min, mut max) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for mesh in ir.meshes.iter().filter(|mesh| head(mesh)) {
        let world = to_mat4(&ir.nodes[mesh.node].world);
        for p in &mesh.positions {
            let v = world.transform_point3(Vec3::from_array(*p));
            min = min.min(v);
            max = max.max(v);
        }
    }
    (min.x <= max.x).then(|| HungEyes {
        at: Vec3::new(
            (min.x + max.x) / 2.0,
            max.y - EYES_BEHIND_FRONT,
            min.z + EYES_UP * (max.z - min.z),
        ),
        size: (max - min).length(),
    })
}

impl FirstPerson {
    /// Plans where the eye will be this frame, before the body is posed:
    /// its offset from the eye height over the origin (game space,
    /// metres). The body's gun and its grenade are held up before this
    /// place (`cast::Cast::eye`), and the camera takes the same place once
    /// the body is posed (`eye`). None until the eye has seen the drawn
    /// head once, which is on the first frame through the eyes.
    ///
    /// The eye follows the head as it was drawn on the frame before,
    /// measured from that frame's eye height (`head`). A crouch, a step,
    /// the lean and a blade's stand back are known before the body is
    /// posed. So the eye is known in full before the gun is held, and the
    /// gun keeps its place in the view.
    ///
    /// A gun held before a guess of where the eye will be would jump against
    /// the view by a few millimetres whenever the guess missed. The near end
    /// of a gun raised to the eye would move the most, so the gun would look
    /// as if it leant from side to side.
    pub fn plan(&mut self, planning: &Planning) -> Option<Vec3> {
        let head = self.head?;
        self.clocks(planning);
        Some(self.place(planning, head))
    }

    /// Takes `kept` as this frame's planned eye: the plan kept from the
    /// walls (from the eye height over the origin, game space, metres).
    pub fn kept(&mut self, kept: Vec3) {
        if self.planned.is_some() {
            self.planned = Some(kept);
        }
    }

    /// The eye this frame once the body is posed (game space, metres), and
    /// whether it was planned before the body was posed (`plan`). A planned
    /// eye is already kept from the walls (`kept`). The eye follows the
    /// eyes of the body's head: the biggest model hung on its `headhook`,
    /// else its own. Where the head has its eyes now is kept for the next
    /// frame's plan. The head, hung and its own, is kept from the eye. None
    /// for a body with no head.
    pub fn eye(
        &mut self,
        looking: &Looking,
        drawn: &Drawn,
        commands: &mut Commands,
    ) -> Option<(Vec3, bool)> {
        let &Looking {
            body: (model, nodes),
            planning,
            ..
        } = looking;
        let head = self
            .heads
            .entry(model)
            .or_insert_with(|| Head::of(&drawn.scene.models.get(model)?.ir))
            .clone()?;
        let node = |index: usize| nodes.get(index).copied();
        let hook = head.hook.and_then(node);
        let hung = hook.map_or_else(Vec::new, |hook| (drawn.hung)(hook));
        let eyes = hung
            .iter()
            .filter_map(|&(root, model)| {
                let local = (*self
                    .eyes
                    .entry(model)
                    .or_insert_with(|| eyes_of(&drawn.scene.models.get(model)?.ir)))?;
                Some((root, local))
            })
            .max_by(|a, b| a.1.size.total_cmp(&b.1.size))
            .and_then(|(root, local)| Some((drawn.place)(root)?.transform_point3(local.at)));
        let own = head.own.as_ref();
        let bone = own.and_then(|own| node(own.bone));
        let eyes = eyes
            .or_else(|| Some((drawn.place)(bone?)?.transform_point3(own?.eyes?)))
            .or_else(|| {
                let at = (drawn.place)(hook.or(bone)?)?.translation;
                Some(Vec3::from(at) + Vec3::Z * EYES_OVER_NODE)
            });
        let mut parts: Vec<Entity> = hung.iter().map(|&(root, _)| root).collect();
        parts.extend(
            own.into_iter()
                .flat_map(|own| own.parts.iter().filter_map(|&n| node(n))),
        );
        let splits: Vec<Entity> = own
            .into_iter()
            .flat_map(|own| own.split_nodes.iter().filter_map(|&n| node(n)))
            .collect();
        self.hide(parts, splits, commands);
        let root = nodes.first().copied();
        self.cut(root.map(|root| (root, looking.weapons.clone())), commands);
        let (shown, planned) = self.seen(planning, eyes, looking.under);
        Some((planning.eye_height + shown, planned))
    }

    /// The eye's offset from the eye height this frame once the body is
    /// posed, with the drawn head's eyes at `eyes` (game space, metres),
    /// and whether it was planned (`plan`). Where the head has its eyes is
    /// kept for the next frame's plan. It is measured from this frame's eye
    /// height, eased for a crouch and lowered by as much as the body is
    /// drawn below where its box stands (`under`, metres,
    /// `Looking::under`). That drop is kept for the next frame's plan too.
    /// With no plan this frame, which is the first frame through the eyes,
    /// the eye goes straight to the head.
    fn seen(&mut self, planning: &Planning, eyes: Option<Vec3>, under: f32) -> (Vec3, bool) {
        let planned = self.planned.take();
        if planned.is_none() {
            self.clocks(planning);
        }
        let under = if asset_ja::rig::audit_off("under") {
            0.0
        } else {
            under
        };
        let base = planning.eye_height - Vec3::Z * (self.lags.0 + under);
        let head = eyes.map_or(Vec3::ZERO, |eyes| eyes - base);
        self.head = Some(head);
        self.under = under;
        match planned {
            Some(shown) => (shown, true),
            None => {
                let shown = self.place(planning, head);
                self.planned = None;
                (shown, false)
            }
        }
    }

    /// Steps the eye's clocks by this frame's seconds: its lags behind a
    /// crouch or a stand (`duck_lag`) and behind the steps (`step_lag`),
    /// its ride on the head through a tumble, and how far the view has
    /// widened for a blade.
    fn clocks(&mut self, planning: &Planning) {
        let &Planning {
            over_origin,
            blade,
            stepped,
            dt,
            tumbling,
            gun,
            ..
        } = planning;
        let duck = duck_lag(&mut self.duck, &mut self.height, over_origin, dt);
        let lag = step_lag(&mut self.step, stepped, dt);
        self.lags = (duck, lag);
        if dt > 0.0 {
            let wanted = if tumbling { 1.0 } else { 0.0 };
            self.tumble += (wanted - self.tumble) * (1.0 - (-dt / TUMBLE_S).exp());
            let wanted = if blade { 1.0 } else { 0.0 };
            self.widened += (wanted - self.widened) * (1.0 - (-dt / WIDEN_S).exp());
            let wanted = if gun { 1.0 } else { 0.0 };
            self.gunned += (wanted - self.gunned) * (1.0 - (-dt / WIDEN_S).exp());
        }
    }

    /// The eye's offset from the eye height this frame (game space,
    /// metres), following the drawn head's eyes at `head` from the eye
    /// height eased for a crouch and lowered as the body was drawn
    /// (`seen`). It is eased as an offset from the eye height, its crouch
    /// and its steps eased out (`clocks`), and leant out along the view as
    /// it looks down. It is kept as this frame's plan.
    ///
    /// The eye goes down by all of the body's drop on a slope
    /// (`Looking::under`), eased with the rest of the offset. A body on a
    /// slope is then seen through its eyes as it is seen on level ground.
    fn place(&mut self, planning: &Planning, head: Vec3) -> Vec3 {
        let &Planning {
            angles,
            blade,
            dt,
            sighted,
            ..
        } = planning;
        let (pitch, yaw) = (angles[0].to_radians(), angles[1].to_radians());
        let ahead = Vec3::new(yaw.cos(), yaw.sin(), 0.0);
        let tune = crate::fp_tune::get();
        let (back, up) = if blade {
            (tune.back, tune.up)
        } else {
            (0.0, 0.0)
        };
        // Through a roll, a flip or a cartwheel the eye rides the drawn
        // head all the way, as Jedi Outcast's first-person lightsaber view
        // does. The eye otherwise follows the head only 0.5 m at most and
        // by the tuning's share. The body then tumbled before an eye that
        // hung in the air behind it, and its back and legs filled the
        // view. With a gun raised to the eye, the eye follows the less of
        // the head's sway (`SIGHTS_STEADY`).
        let ride = self.tumble;
        let steady = 1.0 - SIGHTS_STEADY * sighted.clamp(0.0, 1.0) * (1.0 - ride);
        let [follow_across, follow_up] = tune
            .follow
            .map(|share| (share + (1.0 - share) * ride) * steady);
        let follow = Vec3::new(follow_across, follow_across, follow_up);
        let stray = STRAY_M + (TUMBLE_STRAY_M - STRAY_M) * ride;
        let head = head.clamp_length_max(stray);
        // With a blade in hand the eye leaves out part of the head's quick
        // sway from side to side and up and down (`BLADE_STEADY`).
        let side = Vec3::new(-yaw.sin(), yaw.cos(), 0.0);
        let local = Vec3::new(head.dot(ahead), head.dot(side), head.z);
        let (blade_steady, slow_s) = blade_steady();
        let slow = match self.slow {
            Some(was) if dt > 0.0 && slow_s > 0.0 => {
                was + (local - was) * (1.0 - (-dt / slow_s).exp())
            }
            Some(was) if dt <= 0.0 => was,
            _ => local,
        };
        self.slow = Some(slow);
        let [from, to] = BLADE_STEADY_DOWN_DEG;
        let down = ((pitch.to_degrees() - from) / (to - from)).clamp(0.0, 1.0);
        let level = 1.0 - down * down * (3.0 - 2.0 * down);
        let left_out = blade_steady * self.widened.clamp(0.0, 1.0) * (1.0 - ride) * level;
        let quick = local - slow;
        let steadied = Vec3::new(
            local.x,
            slow.y + quick.y * (1.0 - left_out),
            slow.z + quick.z * (1.0 - left_out),
        );
        let head = ahead * steadied.x + side * steadied.y + Vec3::Z * steadied.z;
        let wanted = head * follow - ahead * back + Vec3::Z * (up - self.under);
        let offset = match self.offset {
            Some(was) if dt > 0.0 => {
                let closed = |settle: f32| {
                    if settle > 0.0 {
                        1.0 - (-dt / settle).exp()
                    } else {
                        1.0
                    }
                };
                let (across, up) = (closed(tune.settle[0]), closed(tune.settle[1]));
                was + (wanted - was) * Vec3::new(across, across, up)
            }
            _ => wanted,
        };
        self.offset = Some(offset);
        let (duck, lag) = self.lags;
        // Looking down, the eye leans out over the chest, so the legs and
        // feet show past it. With a gun held up before it, it leans out
        // further, so the arms reach the gun from under the view
        // (`GUN_LEAN_DOWN_M`).
        let gunned = self.gunned.clamp(0.0, 1.0);
        let lean = (LEAN_M + gun_lean_down() * gunned) * pitch.sin().max(0.0);
        // Looking up with a gun held up before it, the eye leans back over
        // the shoulders (`GUN_LEAN_UP_M`).
        let back = gun_lean() * (-pitch).sin().max(0.0) * gunned;
        let shown = offset - Vec3::Z * (lag + duck) + ahead * (lean - back);
        self.planned = Some(shown);
        shown
    }

    /// How many times wider the view is than the camera's own field of
    /// view. It is the first-person tuning's `wide` while a blade is in
    /// hand, eased in over `WIDEN_S` as the blade comes, and back to 1 as
    /// it goes. A wider view shows more of each swing.
    pub fn widening(&self) -> f32 {
        1.0 + (crate::fp_tune::get().wide - 1.0) * self.widened
    }

    /// How near the eye the view starts (metres): the first-person
    /// tuning's `near`. Starting the view farther out keeps the arms and
    /// the hilt that pass right before the eye from filling the screen.
    pub fn near(&self) -> f32 {
        crate::fp_tune::get().near
    }

    /// Keeps `parts` (`Unseen`) and `splits` (`HideSplitHead`) from the eye,
    /// showing again what was kept from it and is not among them, without
    /// wiping the planned eye/offset state.
    fn hide(&mut self, parts: Vec<Entity>, splits: Vec<Entity>, commands: &mut Commands) {
        if parts == self.hidden && splits == self.hidden_splits {
            return;
        }
        for part in self.hidden.drain(..) {
            commands.entity(part).try_remove::<Unseen>();
        }
        for split in self.hidden_splits.drain(..) {
            commands.entity(split).try_remove::<HideSplitHead>();
        }
        for &part in &parts {
            commands.entity(part).try_insert(Unseen);
        }
        for &split in &splits {
            commands.entity(split).try_insert(HideSplitHead);
        }
        self.hidden = parts;
        self.hidden_splits = splits;
    }

    /// Cuts the meshes of the body whose root is given near the eye, but
    /// for the weapon models listed (`NearCutRoot`), and stops cutting the
    /// body cut before if it is another.
    fn cut(&mut self, cut: Option<(Entity, Vec<Entity>)>, commands: &mut Commands) {
        if cut == self.cut {
            return;
        }
        if let Some((root, _)) = self.cut.take() {
            commands.entity(root).try_remove::<NearCutRoot>();
        }
        if let Some((root, weapons)) = &cut {
            commands
                .entity(*root)
                .try_insert(NearCutRoot(weapons.clone()));
        }
        self.cut = cut;
    }

    /// Starts over in a new world, what it hid still known (a body kept
    /// from the last is shown again when another camera takes the view).
    pub fn restart(&mut self) {
        *self = FirstPerson {
            hidden: std::mem::take(&mut self.hidden),
            hidden_splits: std::mem::take(&mut self.hidden_splits),
            cut: self.cut.take(),
            ..FirstPerson::default()
        };
    }

    /// The head shown again and the eye let go: another camera has the
    /// view.
    pub fn show(&mut self, commands: &mut Commands) {
        for part in self.hidden.drain(..) {
            commands.entity(part).try_remove::<Unseen>();
        }
        for split in self.hidden_splits.drain(..) {
            commands.entity(split).try_remove::<HideSplitHead>();
        }
        self.cut(None, commands);
        self.offset = None;
        self.head = None;
        self.planned = None;
        self.step = (0.0, 0.0);
        self.duck = (0.0, 0.0);
        self.height = None;
        self.lags = (0.0, 0.0);
        self.slow = None;
        self.widened = 0.0;
        self.gunned = 0.0;
        self.tumble = 0.0;
        self.under = 0.0;
    }
}

/// For the probes of the first-person poses (`fp_pose_probes`), which pose
/// a body with no scene to look its head up in.
#[cfg(feature = "probes")]
impl FirstPerson {
    /// The eye this frame once the body is posed (game space, metres), with
    /// the drawn head's eyes at `eyes` and the body drawn `under` metres
    /// below where its box stands, as `eye` has it.
    pub(crate) fn probe_seen(
        &mut self,
        planning: &Planning,
        eyes: Option<Vec3>,
        under: f32,
    ) -> Vec3 {
        let (shown, _) = self.seen(planning, eyes, under);
        planning.eye_height + shown
    }
}

/// For the same probes: the node of `body` that a head model hangs on, and
/// where the head model `head` has its eyes in its root's space.
#[cfg(feature = "probes")]
pub(crate) fn probe_head(body: &ModelIr, head: &ModelIr) -> Option<(usize, Vec3)> {
    Some((body.node_index(hooks::HEAD_HOOK)?, eyes_of(head)?.at))
}

/// The first-person eye's lag behind a change in the eye height over the
/// origin, as the player crouches or stands, caught up over `DUCK_S` with
/// a smooth start and end. `duck` is the change being caught up (metres)
/// and the seconds since it came. `height` is the eye height over the
/// origin last frame, and `now` this frame's (metres). A new change adds
/// to what is left of the one before. Returns how far the eye still lags
/// behind the change this frame (metres). A crouch's lag is negative: the
/// eye is still above where it is going. A stand's lag is positive.
fn duck_lag(duck: &mut (f32, f32), height: &mut Option<f32>, now: f32, dt: f32) -> f32 {
    let left = |(change, since): (f32, f32)| {
        let t = (since / DUCK_S).clamp(0.0, 1.0);
        change * (1.0 - t * t * (3.0 - 2.0 * t))
    };
    let changed = height.map_or(0.0, |was| now - was);
    *height = Some(now);
    *duck = if changed == 0.0 {
        (duck.0, duck.1 + dt)
    } else {
        (left(*duck) + changed, 0.0)
    };
    left(*duck)
}

/// The first-person eye's lag behind a step up or down, caught up over
/// `STEP_S`. `step` is the step being caught up (its change in metres and
/// the seconds since it was taken); `stepped` is how far the player
/// stepped since the last frame (0 for none) and `dt` the frame's seconds.
/// A new step adds to what is left of the one before, within the most a
/// step can be; returns how far the eye lags this frame.
fn step_lag(step: &mut (f32, f32), stepped: f32, dt: f32) -> f32 {
    let (change, since) = *step;
    *step = if stepped == 0.0 {
        (change, since + dt)
    } else {
        let left = change * (1.0 - since / STEP_S).max(0.0);
        ((left + stepped).clamp(-MOST_STEP_M, MOST_STEP_M), 0.0)
    };
    let (change, since) = *step;
    change * (1.0 - since / STEP_S).max(0.0)
}

/// Sets `BLADE_STEADY`, `BLADE_SLOW_S`, `GUN_LEAN_UP_M` and
/// `GUN_LEAN_DOWN_M` for the probes that measure them (`fp_pose_probes`).
/// None keeps a value.
#[cfg(feature = "probes")]
pub(crate) fn probe_tune(values: [Option<f32>; 4]) {
    let cells = [
        &BLADE_STEADY_BITS,
        &BLADE_SLOW_BITS,
        &GUN_LEAN_UP_BITS,
        &GUN_LEAN_DOWN_BITS,
    ];
    for (cell, value) in cells.into_iter().zip(values) {
        if let Some(value) = value {
            cell.store(value.to_bits(), Ordering::Relaxed);
        }
    }
}

/// The eye with a blade in hand, with a gun held up, and with neither,
/// over the same five seconds. The head stands 20 cm ahead of the eye
/// height and 10 cm under it, as a stance's lean has it. About that place
/// it sways 6 cm each way to the side and 5 cm each way ahead and back,
/// three times in two seconds, and 4 cm each way up and down, three times
/// a second.
///
/// - With a blade in hand and a level look, the eye sways between 0.3 and
///   0.6 times as far to the side and up and down as with empty hands
///   (`BLADE_STEADY`). Ahead and back it sways as far as with empty hands.
/// - The middle of its sway stands where it does with empty hands, but
///   for the blade's own stand back and up (the tuning's `back` and `up`).
///   So the eye follows the head's lasting place in full.
/// - Looking 60° down with a blade, the eye sways as far to the side as
///   with empty hands.
/// - Looking 80° up with a gun held up, the eye stands `GUN_LEAN_UP_M`
///   times the sine of 80° further back along the view's level line than
///   with empty hands. Looking 80° down it stands `GUN_LEAN_DOWN_M` times
///   that sine further ahead. Looking level it stands where it did.
#[cfg(feature = "probes")]
pub(crate) fn eye_steadies_and_leans() -> Result<String, String> {
    use std::f32::consts::TAU;
    // The eye's sway (ahead, side, up) and the middle of it.
    let run = |blade: bool, gun: bool, pitch: f32| {
        let mut first = FirstPerson::default();
        let mut t = 0.0_f32;
        let mut span = [(f32::MAX, f32::MIN); 3];
        for frame in 0..300 {
            let dt = [0.016, 0.008, 0.033, 0.017, 0.012][frame % 5];
            t += dt;
            let planning = Planning {
                eye_height: Vec3::new(t * 1.5, 0.0, 1.55),
                over_origin: 1.55,
                angles: [pitch, 0.0, 0.0],
                blade,
                stepped: 0.0,
                dt,
                tumbling: false,
                sighted: 0.0,
                gun,
            };
            first.plan(&planning);
            let head = Vec3::new(
                0.20 + 0.05 * (t * 1.5 * TAU).cos(),
                0.06 * (t * 1.5 * TAU).sin(),
                -0.10 + 0.04 * (t * 3.0 * TAU).cos(),
            );
            let (shown, _) = first.seen(&planning, Some(planning.eye_height + head), 0.0);
            if t > 3.0 {
                for (range, now) in span.iter_mut().zip(shown.to_array()) {
                    *range = (range.0.min(now), range.1.max(now));
                }
            }
        }
        (
            span.map(|(least, most)| most - least),
            span.map(|(least, most)| (least + most) / 2.0),
        )
    };
    let tune = crate::fp_tune::get();
    let (bare, bare_at) = run(false, false, 0.0);
    let (bladed, bladed_at) = run(true, false, 0.0);
    let shares: [f32; 3] = std::array::from_fn(|i| bladed[i] / bare[i].max(1e-6));
    let stood = [-tune.back, 0.0, tune.up];
    let off: [f32; 3] = std::array::from_fn(|i| (bladed_at[i] - bare_at[i] - stood[i]).abs());
    let (down_bare, _) = run(false, false, 60.0);
    let (down_bladed, _) = run(true, false, 60.0);
    let down_share = down_bladed[1] / down_bare[1].max(1e-6);
    let sine = 80.0_f32.to_radians().sin();
    let ahead = |gun: bool, pitch: f32| run(false, gun, pitch).1[0];
    let back = ahead(false, -80.0) - ahead(true, -80.0);
    let out = ahead(true, 80.0) - ahead(false, 80.0);
    let level = (ahead(true, 0.0) - bare_at[0]).abs();
    sim::probe::check(
        (0.95..1.05).contains(&shares[0])
            && shares[1..].iter().all(|share| (0.3..0.6).contains(share))
            && off.iter().all(|off| *off < 0.006)
            && down_share > 0.95
            && (back - GUN_LEAN_UP_M * sine).abs() < 0.01
            && (out - GUN_LEAN_DOWN_M * sine).abs() < 0.01
            && level < 1e-4,
        format!(
            "with a blade the eye sways {:.2} as far ahead, {:.2} as far to the side and {:.2} \
             as far up and down as with empty hands ({bladed:?} m against {bare:?} m); the \
             middle of its sway stands {off:?} m from where empty hands have it, the blade's \
             own stand left out; looking 60° down it sways {down_share:.2} as far to the side; \
             with a gun the eye stands {back:.4} m further back looking 80° up, {out:.4} m \
             further ahead looking 80° down, and {level:.5} m off looking level",
            shares[0], shares[1], shares[2]
        ),
    )
}

/// The eye over a body that is drawn lower than its box stands, as on a
/// slope (`Looking::under`). The drawn head stands 20 cm ahead of the drawn
/// body's eye height and 10 cm under it. After 60 frames the body is drawn
/// 30 cm lower, and the head with it. With empty hands and with a blade,
/// looking level and looking 60° down, the eye settles 30 cm lower than it
/// stands over a body that is not lowered, to within a millimetre. So the
/// eye keeps its place against the drawn head.
#[cfg(feature = "probes")]
pub(crate) fn eye_follows_drop() -> Result<String, String> {
    let settled = |drop: f32, blade: bool, pitch: f32| {
        let mut first = FirstPerson::default();
        let mut shown = Vec3::ZERO;
        for frame in 0..260 {
            let dt = [0.016, 0.008, 0.033, 0.017, 0.012][frame % 5];
            let planning = Planning {
                eye_height: Vec3::new(0.0, 0.0, 1.55),
                over_origin: 1.55,
                angles: [pitch, 0.0, 0.0],
                blade,
                stepped: 0.0,
                dt,
                tumbling: false,
                sighted: 0.0,
                gun: false,
            };
            first.plan(&planning);
            let under = if frame < 60 { 0.0 } else { drop };
            let head = planning.eye_height + Vec3::new(0.20, 0.0, -0.10 - under);
            shown = first.seen(&planning, Some(head), under).0;
        }
        shown
    };
    let cases = [(false, 0.0), (true, 0.0), (false, 60.0), (true, 60.0)];
    let off = cases.map(|(blade, pitch)| {
        let (level, low) = (settled(0.0, blade, pitch), settled(0.3, blade, pitch));
        (level - Vec3::Z * 0.3 - low).length()
    });
    sim::probe::check(
        off.iter().all(|off| *off < 0.001),
        format!(
            "over a body drawn 0.3 m lower the eye settles 0.3 m lower, off by {off:?} m \
             (empty hands and a blade looking level, then both looking 60° down)"
        ),
    )
}

/// The eye planned before the body is posed (`FirstPerson::plan`), stepped
/// over 90 frames of uneven length (8 to 33 ms). The drawn head sways 3 cm
/// from side to side and 2 cm up and down at a walk's pace, and jumps
/// 1 cm on some frames as an animation's key might move it. The player
/// steps up a stair on frame 30 and crouches on frame 50. On every frame
/// after the first, the camera takes exactly the eye the gun was held
/// before. The first frame has no plan, and its eye goes straight to the
/// head. With the gun raised to the eye the view sways 40% as far as with
/// the gun at the hip.
#[cfg(feature = "probes")]
pub(crate) fn eye_keeps_gun_place() -> Result<String, String> {
    let run = |sighted: f32| {
        let mut first = FirstPerson::default();
        let (mut t, mut worst, mut first_frame) = (0.0_f32, 0.0_f32, None);
        let mut sway = (0.0_f32, 0.0_f32);
        for frame in 0..90 {
            let dt = [0.016, 0.008, 0.033, 0.017, 0.012][frame % 5];
            t += dt;
            let over_origin = if frame >= 50 { 0.95 } else { 1.55 };
            let planning = Planning {
                eye_height: Vec3::new(t * 1.5, 0.0, over_origin),
                over_origin,
                angles: [10.0, 0.0, 0.0],
                blade: false,
                stepped: if frame == 30 { 0.25 } else { 0.0 },
                dt,
                tumbling: false,
                sighted,
                gun: false,
            };
            let planned = first.plan(&planning).map(|shown| {
                // As the play view keeps it from a wall, 1 cm short.
                let kept = shown * 0.99;
                first.kept(kept);
                planning.eye_height + kept
            });
            let jump = if frame % 7 == 3 { 0.01 } else { 0.0 };
            let head = Vec3::new(
                0.05,
                0.03 * (t * std::f32::consts::TAU).sin() + jump,
                0.02 * (t * 2.0 * std::f32::consts::TAU).cos(),
            );
            let base = planning.eye_height - Vec3::Z * first.lags.0;
            let (shown, was_planned) = first.seen(&planning, Some(base + head), 0.0);
            let eye = planning.eye_height + shown;
            match planned {
                Some(planned) => worst = worst.max((eye - planned).length()),
                None => first_frame = Some(was_planned),
            }
            if (10..50).contains(&frame) {
                let side = shown.y;
                sway = (sway.0.min(side), sway.1.max(side));
            }
        }
        (worst, first_frame, sway.1 - sway.0)
    };
    let (worst, first_frame, hip) = run(0.0);
    let (sights_worst, _, sights) = run(1.0);
    let share = sights / hip.max(1e-6);
    sim::probe::check(
        worst == 0.0
            && sights_worst == 0.0
            && first_frame == Some(false)
            && (share - 0.4).abs() < 0.05,
        format!(
            "camera off the gun's eye by {worst} m at the hip and {sights_worst} m at the \
             sights; first frame planned {first_frame:?}; sway {hip:.4} m at the hip and \
             {sights:.4} m at the sights ({share:.2} of it)"
        ),
    )
}
