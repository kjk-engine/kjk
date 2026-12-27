//! The screens' 3D views (`ui::vm::SceneView`): KOTOR draws a model in some
//! controls (the main menu's turning model, the character page's party
//! member, the upgrade bench's weapon). Each view the screens draw gets an
//! image the control's size on screen (`ui_view` draws the control's quad
//! from it) and, once its models are at hand, a camera of its own that
//! draws them into it, on a render layer nothing else is on.
//!
//! - The main menu: the model `menu_figure` picks (Malak, the story's Sith
//!   Lord, the player's character on an empty stage) looping `default`,
//!   with its smoke and mist, seen from its `camerahook` through the lens
//!   the games' 3D screens share (`STAGE_FOV`), lit by its own lights.
//! - A party member (the character sheet): its body and what hangs from it
//!   (head, weapons) as the scene drew them, its standing clip, on the
//!   sheet's stage `charrec_light` as reone builds it:
//!   at the stage's root facing its `camerahook`, seen from the hook 2
//!   high and lifted 1.7, the control's aspect wide. Behind it the stage's
//!   emitters in the pose of its alignment (`emitter_view`), a clip each 5
//!   points: dark's red fog and sparks, neutral's grey cloud, light's blue
//!   gas, streaks and stars.
//! - An item: its model (`baseitems.2da` `itemclass`, its variation), read
//!   off the frame; seen across its longest side.
//! - A party selection's companion: its `appearance.2da` body dressed by the
//!   item in its body slot, as a creature in the world is
//!   (`CreatureLoad::place_appearance`), standing at rest. In both games it
//!   stands on the character sheet's stage with its alignment's cloud.
//! - Character creation's class tiles: the body the tile's player portrait
//!   gives its class (`portraits.2da`, reone's columns) in plain clothes,
//!   idling on KOTOR 2's class selection stage with its smoke and lights
//!   (`class_figure`); and the character being made, whole on its sheet and
//!   its head on the portrait picker, each with its stage's smoke behind it
//!   (`made_figure`).
//! - A model by name (the galaxy map's planet and galaxy): its `default`
//!   clip, seen from its `camerahook` (else its front), as tall as it is
//!   drawn, with its own emitters, lit by its own lights (a planet's aurora
//!   light). The galaxy is emitters alone, seen through the main menu's
//!   lens on black.
//!
//! A view no screen draws any more is despawned; its image stays for the
//! id (the screens' materials keep it), cleared when shown again.
//!
//! A view's control shows only a whole picture (`GuiScenes::shown`). A new
//! view is read on the task pool for a few frames, and its camera then needs
//! a frame or more, and its pipelines, before its picture is whole. The
//! control used to show the view's image all that time (issue 1307). When
//! the party selection showed the next companion, the stage went black for
//! two frames, because the new image was empty and the screen's black panel
//! showed through. On a screen's first showing, the stage's smoke came and
//! went for a few frames before the figure was drawn. Now the control shows
//! the last whole picture drawn in the same place on the screen until the
//! new view's own picture is whole, such as the companion the party
//! selection showed before. Where no picture was drawn in that place just
//! before, the control shows nothing until the view's picture is whole. A
//! view shown again keeps its last picture meanwhile, as before.

use std::collections::{BTreeMap, BTreeSet};

use asset_odyssey::emitter::{EmitterIr, Params};
use asset_odyssey::hooks;
use asset_odyssey::model::Matrix;
use asset_odyssey::texture::{Blending, TextureIr};
use bevy::camera::visibility::RenderLayers;
use bevy::camera::{
    ClearColorConfig, OrthographicProjection, PerspectiveProjection, Projection, RenderTarget,
    ScalingMode, SubCameraView,
};
use bevy::core_pipeline::tonemapping::{DebandDither, Tonemapping};
use bevy::ecs::system::StaticSystemParam;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureFormat};
use bevy::render::storage::ShaderBuffer;
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on, poll_once};
use fmt_odyssey::mdl;
use ui::assets::GuiAssets;
use ui::draw::{DrawList, TextureId};
use ui::vm::SceneView;
use vfs::Game;
use vfs::resolver::Resolver;

use crate::lifecycle_view::{OverlayCamera, PictureWait};
use crate::lights::{AreaLight, GpuLight, LightList};
use crate::model_spawn::{Batch, SpawnModels};
use crate::pipelines::{Compiled, WarmingUp};
use crate::scene::{PrimaryScene, SceneModel, SharedImages, bounds_where, to_mat4};
use crate::sim_host::{OwnSeat, PresentedSnapshot};
use crate::ui_composite::UiComposite;
use crate::ui_view::Ui;
use crate::viewer::{self, Placed};
use crate::vram_pool::TextureProvenance;
use session::portraits::Portraits;

/// The first render layer the views take. Each shown view takes one layer of
/// its own, and gives it back when it is put away.
const FIRST_LAYER: usize = 16;
/// Dedicated render layers for the preloaded K1 and K2 main menu scenes so
/// both can stay spawned and toggle instantly without colliding. They are
/// below `FIRST_LAYER`, so no other view takes them.
const MENU_LAYER_K1: usize = 14;
const MENU_LAYER_K2: usize = 15;
/// The layers past the last one a view may take. Bevy builds a single layer
/// only below 64.
const END_LAYER: usize = 64;
/// The layer of the target glow's mask copies (`game_effects::target_glow`).
/// It lies among the views' layers, and no view takes it: the glow's camera
/// would draw the view's model into the mask, and the view's camera the
/// copies.
pub const MASK_LAYER: usize = 23;
/// The character sheet's stage.
const STAGE: &str = "charrec_light";
/// The sheet's camera, as K1's executable has it: level at the stage's hook
/// raised by the figure's own `camerahook` (a human's 1.63 m puts the view's
/// middle at 0.9 m), seeing 22.726° from top to bottom.
const STAGE_FOV: f32 = 22.726;
/// How far a figure without a `camerahook` raises the camera: a human's.
const STAGE_RAISE: f32 = 1.634;
/// The members that the stage's cameras see from a hook of their own: each
/// one's tag, the models of its body and the hook. K1's executable has the
/// hooks of T3-M4 (lower down), HK-47 and Zaalbar (both from further off).
/// Hanharr is as tall as Zaalbar and stands on the same stage in KOTOR 2,
/// where the human hook would cut off his feet. The lens is the same for all.
/// The others use `camerahook`, and so does a stage without the hook.
const STAGE_HOOKS: [(&str, &[&str], &str); 4] = [
    ("t3m4", &["p_t3m3", "p_t3m4"], "camerahookt"),
    ("hk47", &["p_hk47"], "camerahookh"),
    ("zaalbar", &["p_zaalbar"], "camerahookz"),
    ("hanharr", &["p_hanharr"], "camerahookz"),
];
/// Seconds the stage's emitters run before it shows, at least (a stage
/// whose particles live longer runs until they are all out).
const STAGE_WARM: f32 = 4.0;

pub struct GuiScenePlugin<H>(std::marker::PhantomData<fn() -> H>);

impl<H> Default for GuiScenePlugin<H> {
    fn default() -> Self {
        GuiScenePlugin(std::marker::PhantomData)
    }
}

/// The systems that keep the catalogue's 3D views going each frame, after
/// `want_staged` has spawned them (the catalogue's own system calls it).
pub(crate) struct StagedViewsPlugin;

/// The catalogue's views' systems, so the catalogue can order its own
/// around them.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct StagedViews;

impl Plugin for StagedViewsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<GuiScenes>().add_systems(
            Update,
            (
                layer,
                view_samples,
                crate::emitter_view::step,
                particle_facts,
            )
                .chain()
                .in_set(StagedViews),
        );
    }
}

impl<H: crate::model_spawn::RenderHub> Plugin for GuiScenePlugin<H> {
    fn build(&self, app: &mut App) {
        app.init_resource::<GuiScenes>().add_systems(
            Update,
            (
                want::<H>,
                hold_menu,
                turn_figures,
                layer,
                view_samples,
                crate::emitter_view::step,
                particle_facts,
            )
                .chain()
                .after(crate::ui_view::Stepped),
        );
    }
}

/// How a view's camera sees its models (game space): from `eye` (looking
/// along its -Z, its +Y up), an orthographic box `half` high each way, or
/// through `lens`.
#[derive(Clone, Copy)]
struct Frame {
    eye: Mat4,
    half: f32,
    lens: Option<Lens>,
}

/// A perspective view through a window: a plane `distance` ahead of the eye
/// and, on it, the window's `bottom` and `top` along the eye's up from its
/// axis (off the axis when the eye stands below the window); as wide as the
/// view's aspect.
#[derive(Clone, Copy)]
struct Lens {
    distance: f32,
    bottom: f32,
    top: f32,
}

impl Lens {
    /// The camera for an image `aspect` wide: the whole view symmetric about
    /// the axis, as tall as the window's farther edge, of which the window is
    /// the part shown (sizes as ratios, in thousandths of the window).
    fn camera(&self, aspect: f32) -> (PerspectiveProjection, SubCameraView) {
        let reach = self.top.abs().max(self.bottom.abs());
        let height = (self.top - self.bottom).max(1e-3);
        let unit = 1000.0 / height;
        let size = Vec2::new(1000.0 * aspect, 1000.0);
        let full = Vec2::new(2.0 * reach * unit * aspect, 2.0 * reach * unit);
        (
            PerspectiveProjection {
                fov: 2.0 * (reach / self.distance).atan(),
                near: 0.05,
                far: 50.0,
                ..default()
            },
            SubCameraView {
                full_size: full.round().as_uvec2(),
                offset: Vec2::new((full.x - size.x) / 2.0, (reach - self.top) * unit),
                size: size.round().as_uvec2(),
            },
        )
    }
}

/// A stage's emitters, posed, with their nodes' transforms, and their
/// textures; and its lights, posed, which light the figure.
struct Stage {
    emitters: Vec<(EmitterIr, Params, Matrix)>,
    textures: BTreeMap<String, TextureIr>,
    lights: Vec<GpuLight>,
    /// The light the view's moving meshes take from every side.
    ambient: [f32; 3],
}

/// A view's models and their textures, and how to see them.
struct Ready {
    models: Vec<Placed>,
    textures: BTreeMap<String, TextureIr>,
    /// VFS provenance of loaded textures for process-wide `AssetTexturePool`
    /// deduplication across world scenes and GUI 3D views.
    provenance: BTreeMap<String, TextureProvenance>,
    /// Live GPU image ids snapshotted from the active scene's `SharedImages`
    /// for views derived from world models (`member`), without inheriting the
    /// world area's weather/fog look.
    known_images: BTreeMap<(String, u8, u16), AssetId<Image>>,
    frame: Frame,
    stage: Option<Stage>,
}

enum State {
    /// Not drawn now.
    Idle,
    Loading(Task<Result<Ready, String>>),
    Shown {
        camera: Entity,
        root: Entity,
        layer: usize,
    },
    /// Could not be read; not tried again.
    Failed,
}

/// A view: its image and what it is up to.
struct Live {
    image: Handle<Image>,
    state: State,
    /// Its image holds a whole picture of it, one its camera drew after the
    /// image was last made or sized. The picture may be from an earlier
    /// showing of the view.
    pictured: bool,
    /// While it is wanted and its image holds no whole picture yet: how
    /// long it has waited for one.
    hold: Option<Hold>,
    /// Where its control was laid out last.
    place: Option<Place>,
    /// While it holds: the view whose picture its control shows instead,
    /// the one shown at the same place on the frame before it was laid out
    /// (`GuiScenes::shown`).
    stand_in: Option<u32>,
}

/// Where a view's control is drawn: its left and bottom edges, its width
/// and its height, in the window's logical pixels from its centre, rounded.
pub(crate) type Place = [i32; 4];

/// The longest a view's control shows another view's picture while its own
/// is read and drawn (seconds). After that it shows its own image as it is.
const HOLD_LONGEST: f32 = 1.0;

/// A view waiting for its first whole picture: since it was wanted, and,
/// once its camera is spawned, until that camera has drawn it whole.
struct Hold {
    wanted: std::time::Instant,
    drawn: Option<PictureWait>,
}

impl Hold {
    fn begin() -> Hold {
        Hold {
            wanted: std::time::Instant::now(),
            drawn: None,
        }
    }

    /// Whether the view's picture is whole (`PictureWait::ready`), or the
    /// view has waited `HOLD_LONGEST`.
    fn whole(&mut self, compiled: Option<&Compiled>, warming: bool) -> bool {
        (self.drawn.as_mut()).is_some_and(|drawn| drawn.ready(compiled, warming))
            || self.wanted.elapsed().as_secs_f32() >= HOLD_LONGEST
    }
}

impl Live {
    /// Notes, on each frame the view is wanted, whether its image holds a
    /// whole picture. A view without one holds until its camera has drawn
    /// one, or it could not be read, or it has held `HOLD_LONGEST`. A view
    /// with one shows it, and stands in no other view.
    fn settle(&mut self, compiled: Option<&Compiled>, warming: bool) {
        if !self.pictured {
            let hold = self.hold.get_or_insert_with(Hold::begin);
            if let State::Shown { .. } = self.state {
                hold.drawn
                    .get_or_insert_with(|| PictureWait::begin(compiled));
            }
            self.pictured = matches!(self.state, State::Failed) || hold.whole(compiled, warming);
        }
        if self.pictured {
            self.hold = None;
            self.stand_in = None;
        }
    }
}

/// A preloaded main menu 3D scene for one campaign (`Kotor1` or `Kotor2`).
struct MenuScene {
    layer: usize,
    state: State,
}

/// The lowest layer no view in `taken` is on, if one is left. A view takes
/// a layer only while it is shown. A long game makes far more than 48
/// different views (party screens, character sheets at each alignment,
/// upgrade benches), and when each view kept its layer for good, the 49th
/// asked Bevy for layer 64 and the game crashed (issue 530).
fn free_layer(taken: &BTreeSet<usize>) -> Option<usize> {
    (FIRST_LAYER..END_LAYER).find(|&layer| layer != MASK_LAYER && !taken.contains(&layer))
}

/// The views, by their texture id.
#[derive(Resource, Default)]
pub struct GuiScenes {
    views: BTreeMap<u32, Live>,
    /// The view whose picture each place showed on the last frame
    /// (`want_views`).
    placed: BTreeMap<Place, u32>,
    /// An image with nothing in it. A view's control shows it while the
    /// view's own picture is not whole and no other view's picture was
    /// shown in its place (`shown`).
    blank: Option<Handle<Image>>,
    /// Main menu 3D scenes by layer (`menu_layer(game)`), sharing the
    /// `SceneView::MainMenu` render target; only the active campaign's camera
    /// and root are enabled so switching campaigns is instant.
    menus: BTreeMap<usize, MenuScene>,
    menu: MenuHold,
}

/// The main menu's first showing (`hold_menu`): since its view was first
/// wanted, since its models were first drawn, and whether it has been
/// shown whole.
#[derive(Default)]
struct MenuHold {
    wanted: Option<PictureWait>,
    drawn: Option<PictureWait>,
    done: bool,
    held: bool,
}

impl GuiScenes {
    /// Whether the main menu is held back (`hold_menu`): the screens take
    /// no keys, pads or pointer meanwhile, as under a movie (`ui_view`).
    pub fn holding(&self) -> bool {
        self.menu.held
    }

    /// Resets the main-menu initial picture wait so returning to the main menu
    /// waits for its freshly spawned 3D scene instead of flashing an empty frame.
    pub(crate) fn reset_menu_hold(&mut self) {
        self.menu = MenuHold::default();
    }

    /// Whether the main menu has finished its initial hold and is visible.
    pub(crate) fn menu_shown(&self) -> bool {
        self.menu.done
    }

    /// Whether each 3D view `layers` ask for is read and in its place, or
    /// could not be read. The catalogue's state `views` waits on it, then
    /// on the views being drawn whole (docs/UI.md, "3D views in the
    /// catalogue").
    pub(crate) fn all_read(&self, layers: &[DrawList], gui: &GuiAssets) -> bool {
        let read =
            |state: Option<&State>| matches!(state, Some(State::Shown { .. } | State::Failed));
        (layers.iter().flat_map(|layer| &layer.quads))
            .filter(|quad| quad.texture.0 >= TextureId::SCENES)
            .all(|quad| match gui.scene_of(quad.texture) {
                None => true,
                Some(SceneView::MainMenu) => {
                    read((self.menus.get(&menu_layer(gui.game))).map(|scene| &scene.state))
                }
                Some(_) => read(self.views.get(&quad.texture.0).map(|live| &live.state)),
            })
    }

    /// View `id` (made the first time it is asked for).
    fn live(&mut self, id: TextureId, images: &mut Assets<Image>) -> &mut Live {
        self.blank.get_or_insert_with(|| images.add(target(1, 1)));
        self.views.entry(id.0).or_insert_with(|| Live {
            image: images.add(target(1, 1)),
            state: State::Idle,
            pictured: false,
            hold: None,
            place: None,
            stand_in: None,
        })
    }

    /// View `id`'s image (made the first time it is asked for).
    pub fn image(&mut self, id: TextureId, images: &mut Assets<Image>) -> Handle<Image> {
        self.live(id, images).image.clone()
    }

    /// View `id`'s control is laid out at `place`. A view whose image holds
    /// no whole picture yet stands in the view whose picture `place` showed
    /// on the frame before, if another view's (`shown`).
    pub(crate) fn place(&mut self, id: TextureId, place: Place, images: &mut Assets<Image>) {
        let before = self.placed.get(&place).copied();
        let live = self.live(id, images);
        live.place = Some(place);
        if !live.pictured && live.stand_in.is_none() {
            live.stand_in = before.filter(|&before| before != id.0);
        }
    }

    /// The view whose whole picture view `id`'s control shows: its own once
    /// it is whole, and before that its stand-in's, if the stand-in's
    /// picture is whole. None while neither picture is whole.
    fn shown_id(&self, id: u32) -> Option<u32> {
        let live = self.views.get(&id)?;
        if live.pictured {
            return Some(id);
        }
        (live.stand_in)
            .filter(|stand_in| self.views.get(stand_in).is_some_and(|other| other.pictured))
    }

    /// The image view `id`'s control shows (`shown_id`), or the blank image
    /// while no whole picture of it or of its stand-in is drawn. A new view
    /// thus shows the companion, item or figure drawn whole in its place
    /// before it until its own picture is whole, or nothing at all. It never
    /// shows an empty image that flickers, a backdrop without its figure,
    /// or a figure in its rest pose (issue 1307).
    pub(crate) fn shown(&self, id: TextureId) -> Option<Handle<Image>> {
        self.views.get(&id.0)?;
        match self.shown_id(id.0) {
            Some(shown) => Some(self.views.get(&shown)?.image.clone()),
            None => self.blank.clone(),
        }
    }

    /// Notes which view's picture each place shows now (`shown_id`), for a
    /// view laid out there next. `wanted`: the views the screens draw.
    fn note_placed<'a>(&mut self, wanted: impl IntoIterator<Item = &'a u32>) {
        self.placed = (wanted.into_iter())
            .filter_map(|id| Some((self.views.get(id)?.place?, self.shown_id(*id)?)))
            .collect();
    }

    /// Whether `game`'s main menu 3D scene is already spawned (or failed to
    /// load), so switching to it will not show a blank frame.
    pub fn main_menu_ready(&self, game: Game) -> bool {
        matches!(
            self.menus.get(&menu_layer(game)).map(|scene| &scene.state),
            Some(State::Shown { .. } | State::Failed)
        )
    }
}

fn menu_layer(game: Game) -> usize {
    match game {
        Game::Kotor2 => MENU_LAYER_K2,
        _ => MENU_LAYER_K1,
    }
}

/// A view's image keeps what its shaders output, the stored (encoded)
/// values, as the screens' image does: the screens read it as they read
/// any texture.
fn target(width: u32, height: u32) -> Image {
    Image::new_target_texture(width, height, TextureFormat::Rgba8Unorm, None)
}

/// A node's rest transform in its model (game space), by name.
fn node(models: &[Placed], name: &str) -> Option<Mat4> {
    let placed = models.first()?;
    let node = placed.ir.node(name)?;
    Some(to_mat4(&node.world))
}

/// The box the solid meshes of `models` fill: drawn (their texture at
/// hand), not glow (additive: a saber's blade planes), not hung from a hand
/// (a held weapon sits at its hand only once posed).
fn drawn_bounds(models: &[Placed], textures: &BTreeMap<String, TextureIr>) -> (Vec3, Vec3) {
    let unheld = models.iter().filter(|placed| placed.hook_local.is_none());
    bounds_where(unheld, |mesh| {
        mesh.texture
            .as_ref()
            .and_then(|texture| textures.get(texture))
            .is_some_and(|texture| texture.facts.blending != Blending::Additive)
    })
    .unwrap_or((Vec3::NEG_ONE, Vec3::ONE))
}

/// Seen from `from` (a direction, game space) with `up`, the box `models`
/// fill as drawn, with a margin.
fn framed(
    (models, textures): (&[Placed], &BTreeMap<String, TextureIr>),
    from: Vec3,
    up: Vec3,
    aspect: f32,
) -> Frame {
    let (min, max) = drawn_bounds(models, textures);
    let centre = (min + max) / 2.0;
    let size = max - min;
    let side = up.cross(from).normalize();
    let tall = size.dot(up.abs());
    let wide = size.dot(side.abs());
    let half = (tall / 2.0).max(wide / 2.0 / aspect.max(0.1)) * 1.1;
    let eye = Transform::from_translation(centre + from * (size.length() + 1.0))
        .looking_at(centre, up)
        .to_matrix();
    Frame {
        eye,
        half: half.max(0.05),
        lens: None,
    }
}

/// Seen from `eye` through the games' lens for their 3D screens,
/// `STAGE_FOV` from top to bottom (KOTOR 2's main menu too: a capture of
/// its 4:3 menu has its lines at layout rows 126 and 468, as ours).
fn through_lens(eye: Mat4) -> Frame {
    let reach = (STAGE_FOV.to_radians() / 2.0).tan();
    Frame {
        eye,
        half: 1.0,
        lens: Some(Lens {
            distance: 1.0,
            bottom: -reach,
            top: reach,
        }),
    }
}

/// `stage` lighting a whole 3D screen (its room is the screen): its lights
/// that only brighten the ambient become the view's ambient, whole, and the
/// others reach every mesh of `models`, where the world's reach only the
/// meshes whose origin they are near (the figure's stands on the floor,
/// out of the key light's radius).
fn lighting_all(stage: &mut Stage, models: &[Placed]) {
    let (ambient, lights): (Vec<GpuLight>, Vec<GpuLight>) = std::mem::take(&mut stage.lights)
        .into_iter()
        .partition(|light| light.kind.x != 0);
    stage.ambient = ambient
        .iter()
        .fold(Vec3::ZERO, |sum, light| {
            sum + light.color_multiplier.truncate() * light.color_multiplier.w
        })
        .min(Vec3::ONE)
        .to_array();
    stage.lights = lights;
    reaching_all(&mut stage.lights, models);
}

/// `lights` reaching every mesh of `models`.
fn reaching_all(lights: &mut [GpuLight], models: &[Placed]) {
    let origins: Vec<Vec3> = models
        .iter()
        .flat_map(|placed| {
            let at = Mat4::from_translation(Vec3::from_array(placed.offset));
            placed.ir.meshes.iter().map(move |mesh| {
                at.transform_point3(to_mat4(&placed.ir.nodes[mesh.node].world).w_axis.truncate())
            })
        })
        .collect();
    for light in lights {
        let at = light.position_radius.truncate();
        let farthest = origins
            .iter()
            .map(|origin| origin.distance(at))
            .fold(0.0, f32::max);
        // Past the last tenth of its radius, where the world's fade begins.
        light.position_radius.w = light.position_radius.w.max(farthest / 0.9);
    }
}

/// The main menu's model (`menu_figure`: Malak, the story's Sith Lord, the
/// player's character on the empty stage), looping its `default` clip, with
/// its own smoke and mist and lit by its own lights, read on the task pool.
fn main_menu(resolver: Option<Resolver>, game: Game) -> Task<Result<Ready, String>> {
    AsyncComputeTaskPool::get().spawn(async move {
        let resolver = match resolver {
            Some(resolver) => resolver,
            None => {
                let install = crate::installs::open_played(&crate::discover(), game)?;
                install.base()?.clone()
            }
        };
        let figure = crate::menu_figure::of(game);
        let name = &figure.model;
        info!(target: "ui", model = name, exile = figure.exile.is_some(), "the main menu's figure");
        let mut ir = viewer::model(&resolver, name)?.ok_or(format!("{name}.mdl: not found"))?;
        without_floor(&mut ir);
        let mut cache = BTreeMap::new();
        let clip = viewer::clip(&mut cache, &resolver, &ir, "default")?;
        let mut models = vec![Placed {
            clip,
            ..Placed::at(ir, [0.0; 3])
        }];
        let eye = node(&models, hooks::CAMERA_HOOK).ok_or(format!("{name}.mdl: no camerahook"))?;
        if let Some(exile) = &figure.exile {
            stand_exile((&resolver, game), exile, &mut models, &mut cache)?;
        }
        let (textures, _, provenance) = viewer::textures_with_provenance(&resolver, &models);
        let menu = &models[0].ir;
        let default = menu.animations.iter().find(|clip| clip.name == "default");
        let mut stage = stage_of(&resolver, menu, default);
        lighting_all(&mut stage, &models);
        Ok(Ready {
            models,
            textures,
            provenance,
            known_images: BTreeMap::new(),
            frame: through_lens(eye),
            stage: Some(stage),
        })
    })
}

/// KOTOR 2's menu models stand the Sith Lord before a black card
/// (`plane01`, 6.4 by 4.8 metres, the whole of the game's 4:3 view with its
/// two lines) over a see-through dark blue floor (`floor_01`, `innermenu`).
/// The card hides the floor. The menu's view is as wide as the window, wider
/// than the game's, and past the card's sides the floor showed as a blue
/// patch in the bottom right corner (issue 409). A model with the card is
/// drawn without its floor. KOTOR 1's menu model has no card, and its floor
/// is drawn.
fn without_floor(ir: &mut asset_odyssey::model::ModelIr) {
    let named =
        |name: &str| (ir.nodes.iter()).position(|node| node.name.eq_ignore_ascii_case(name));
    if named("plane01").is_some()
        && let Some(floor) = named("floor_01")
    {
        ir.meshes.retain(|mesh| mesh.node != floor);
    }
}

/// The player's character on the menu's empty stage: at its
/// `cutscenedummy` (else its middle), facing −Y, body and head in the
/// dark side's stance (`evil`), as KOTOR 2 stands its new Sith Lord.
fn stand_exile(
    (resolver, game): (&Resolver, Game),
    exile: &crate::menu_figure::Exile,
    models: &mut Vec<Placed>,
    cache: &mut BTreeMap<String, Option<asset_odyssey::model::ModelIr>>,
) -> Result<(), String> {
    let at = node(models, "cutscenedummy")
        .map_or(Vec3::ZERO, |dummy| dummy.transform_point3(Vec3::ZERO));
    let first = models.len();
    placed_body(
        (resolver, game),
        (
            exile.appearance,
            exile.armour.as_deref(),
            Some(exile.good_evil),
        ),
        (at.to_array(), -std::f32::consts::FRAC_PI_2),
        models,
    )?;
    for at in first..models.len() {
        if let Some(evil) = viewer::placed_clip(cache, resolver, (models, at), "evil")? {
            models[at].clip = Some(evil);
        }
    }
    Ok(())
}

/// A model by name (the galaxy map's planet and galaxy), looping its
/// `default` clip where it has one, seen from its `camerahook` (a planet's
/// looks down its halo's axis), else from its front, with its own emitters
/// and lit by its own lights where it has some; read on the task pool. A
/// model without meshes (the galaxy's particles) is seen through the main
/// menu's lens.
fn model(resolver: Resolver, name: String, aspect: f32) -> Task<Result<Ready, String>> {
    AsyncComputeTaskPool::get().spawn(async move {
        let ir = viewer::model(&resolver, &name)?.ok_or(format!("{name}.mdl: not found"))?;
        let mut cache = BTreeMap::new();
        let clip = viewer::clip(&mut cache, &resolver, &ir, "default")?;
        let models = vec![Placed {
            clip,
            ..Placed::at(ir, [0.0; 3])
        }];
        let (textures, _, provenance) = viewer::textures_with_provenance(&resolver, &models);
        let placed = &models[0];
        let frame = match node(&models, hooks::CAMERA_HOOK) {
            Some(eye) if placed.ir.meshes.is_empty() => through_lens(eye),
            eye => {
                let front = framed((&models, &textures), Vec3::NEG_Y, Vec3::Z, aspect);
                eye.map_or(front, |eye| Frame { eye, ..front })
            }
        };
        let stage = stage_of(&resolver, &placed.ir, placed.clip.as_deref());
        let stage = (!stage.emitters.is_empty() || !stage.lights.is_empty()).then_some(stage);
        Ok(Ready {
            models,
            textures,
            provenance,
            known_images: BTreeMap::new(),
            frame,
            stage,
        })
    })
}

/// An item template's model, read on the task pool.
fn item(resolver: Resolver, template: String, aspect: f32) -> Task<Result<Ready, String>> {
    AsyncComputeTaskPool::get().spawn(async move {
        use fmt_odyssey::gff::Gff;
        let bytes = resolver
            .find(fmt_odyssey::resref_of(&template), fmt_odyssey::ResType::UTI)
            .ok_or(format!("{template}.uti: not found"))?
            .location
            .read()
            .map_err(|error| error.to_string())?;
        let uti = Gff::parse(&bytes).map_err(|error| format!("{template}.uti: {error}"))?;
        let number = |label: &str| uti.root.int(label).unwrap_or(0);
        let source = viewer::ResolverSource(&resolver);
        let name = asset_odyssey::creature::weapon_model(
            &source,
            number("BaseItem"),
            number("ModelVariation").max(1),
        )
        .ok_or(format!("{template}: no model"))?;
        let ir = viewer::model(&resolver, &name)?.ok_or(format!("{name}.mdl: not found"))?;
        let models = vec![Placed::at(ir, [0.0; 3])];
        let (textures, _, provenance) = viewer::textures_with_provenance(&resolver, &models);
        // Across its longest side, its shortest towards the camera.
        let (min, max) = drawn_bounds(&models, &textures);
        let size = max - min;
        let axes = [Vec3::X, Vec3::Y, Vec3::Z];
        let by = |axis: &Vec3| size.dot(*axis);
        let from = *axes
            .iter()
            .min_by(|a, b| by(a).total_cmp(&by(b)))
            .unwrap_or(&Vec3::Y);
        let long = *axes
            .iter()
            .max_by(|a, b| by(a).total_cmp(&by(b)))
            .unwrap_or(&Vec3::Z);
        // A tall control stands the item up; a wide one lays it along.
        let up = if aspect < 1.0 {
            long
        } else {
            from.cross(long).normalize()
        };
        let frame = framed((&models, &textures), from, up, aspect);
        Ok(Ready {
            models,
            textures,
            provenance,
            known_images: BTreeMap::new(),
            frame,
            stage: None,
        })
    })
}

/// A stage model, read, and the transform of its node `hook` (game space).
fn hooked_stage(
    resolver: &Resolver,
    name: &str,
    hook: &str,
) -> Result<(asset_odyssey::model::ModelIr, Mat4), String> {
    let stage = viewer::model(resolver, name)?.ok_or(format!("{name}.mdl: not found"))?;
    let eye = stage
        .node(hook)
        .map(|node| to_mat4(&node.world))
        .ok_or(format!("{name}.mdl: no {hook}"))?;
    Ok((stage, eye))
}

/// The bearing from +X that turns a figure at a stage's root to the camera
/// at `eye`.
fn facing(eye: Mat4) -> f32 {
    let toward = eye.z_axis;
    toward.y.atan2(toward.x)
}

/// The persona player portrait `portrait` gives `class`.
fn persona_of(
    resolver: &Resolver,
    portrait: &str,
    class: u8,
) -> Result<sim::persona::Persona, String> {
    let portraits = Portraits::read(&crate::modules::ResolverSource(resolver))
        .ok_or("portraits.2da: not read")?;
    portraits
        .persona(sim::Seat(0), portrait, class, "")
        .ok_or(format!("{portrait}: not a player portrait"))
}

/// The stage of KOTOR 2's class selection: each class tile's figure stands
/// on it, seen from its `camerahook`.
const CLASS_STAGE: &str = "cgbody_light";
/// The idles a class tile's figure plays. KOTOR 2's executable picks one
/// of the two at random.
const CLASS_IDLES: [&str; 2] = ["pause1", "pause2"];

/// Character creation's class tile, read on the task pool, as KOTOR 2's
/// class selection builds it. The body that player portrait `portrait`
/// gives `class` stands in plain clothes at the root of `cgbody_light`,
/// turned to its `camerahook`, and idles in `pause1` or `pause2`. The view
/// looks from the hook through the games' lens (`STAGE_FOV`). The stage's
/// two smoke emitters stand behind the figure, and its lights light it,
/// both in the stage's `default` pose.
fn class_figure(
    resolver: Resolver,
    game: Game,
    (portrait, class): (String, u8),
) -> Task<Result<Ready, String>> {
    AsyncComputeTaskPool::get().spawn(async move {
        let persona = persona_of(&resolver, &portrait, class)?;
        let (stage, eye) = hooked_stage(&resolver, CLASS_STAGE, hooks::CAMERA_HOOK)?;
        let mut models = Vec::new();
        clothed(
            (&resolver, game),
            persona.appearance,
            ([0.0; 3], facing(eye)),
            &mut models,
        )?;
        // The body already plays `pause1` (`CreatureLoad::place_appearance`).
        // In microseconds: the clocks of macOS and Windows count in steps
        // of 1000 and 100 nanoseconds, so a count of nanoseconds is always
        // even there.
        let micros = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.subsec_micros());
        let idle = CLASS_IDLES[micros as usize % CLASS_IDLES.len()];
        if idle != CLASS_IDLES[0] {
            let mut cache = BTreeMap::new();
            for at in 0..models.len() {
                if let Some(clip) = viewer::placed_clip(&mut cache, &resolver, (&models, at), idle)?
                {
                    models[at].clip = Some(clip);
                }
            }
        }
        let (textures, _, provenance) = viewer::textures_with_provenance(&resolver, &models);
        let default = stage.animations.iter().find(|clip| clip.name == "default");
        let mut lit = stage_of(&resolver, &stage, default);
        lighting_all(&mut lit, &models);
        Ok(Ready {
            models,
            textures,
            provenance,
            known_images: BTreeMap::new(),
            frame: through_lens(eye),
            stage: Some(lit),
        })
    })
}

/// A creature of `appearance.2da` row `appearance` dressed in `armour` (its
/// body slot's item; none: nothing) and for its alignment `good_evil` as
/// the world dresses one, read on the task pool (the party selection's
/// companion). The companion stands on the character sheet's stage, facing
/// its camera, with the cloud of its alignment behind it (`on_stage`), as
/// in KOTOR 2. KOTOR 1's original shows a flat portrait there, but kjk
/// draws KOTOR 2's party selection for both games, so a KOTOR 1 companion
/// stands on the stage too. Where the campaign has no such stage, the
/// companion faces +Y as a model does at rest, is framed whole, and has no
/// stage and no cloud.
fn creature_figure(
    resolver: Resolver,
    game: Game,
    (appearance, armour, good_evil): (u16, Option<String>, Option<u8>),
    aspect: f32,
    staged: bool,
) -> Task<Result<Ready, String>> {
    AsyncComputeTaskPool::get().spawn(async move {
        let mut models = Vec::new();
        // The stage is read again in `on_stage`, from the models kept.
        let on_the_stage = staged && viewer::model_arc(&resolver, STAGE)?.is_some();
        // The stage's camera looks from +X.
        let facing = if on_the_stage {
            0.0
        } else {
            std::f32::consts::FRAC_PI_2
        };
        placed_body(
            (&resolver, game),
            (appearance, armour.as_deref(), good_evil),
            ([0.0; 3], facing),
            &mut models,
        )?;
        let (textures, _, provenance) = viewer::textures_with_provenance(&resolver, &models);
        let frame = framed((&models, &textures), Vec3::Y, Vec3::Z, aspect);
        let ready = Ready {
            models,
            textures,
            provenance,
            known_images: BTreeMap::new(),
            frame,
            stage: None,
        };
        if on_the_stage {
            on_stage(
                &resolver,
                (ready, None),
                good_evil.unwrap_or(sim::combat::sheet::NEUTRAL),
            )
        } else {
            Ok(ready)
        }
    })
}

/// A body of `appearance.2da` row `appearance` in plain clothes
/// (`g_a_clothes01`, as character creation shows it), placed so.
fn clothed(
    (resolver, game): (&Resolver, Game),
    appearance: u16,
    at: ([f32; 3], f32),
    models: &mut Vec<Placed>,
) -> Result<(), String> {
    placed_body(
        (resolver, game),
        (appearance, Some("g_a_clothes01"), None),
        at,
        models,
    )
}

/// A body of `appearance.2da` row `appearance` in `body` (an armour's
/// template; none: the creature's own), dressed for alignment `good_evil`
/// (none known: neutral), placed so.
fn placed_body(
    (resolver, game): (&Resolver, Game),
    (appearance, body, good_evil): (u16, Option<&str>, Option<u8>),
    at: ([f32; 3], f32),
    models: &mut Vec<Placed>,
) -> Result<(), String> {
    crate::viewer::CreatureLoad::default()
        .place_appearance(
            resolver,
            (
                u32::from(appearance),
                (body, asset_odyssey::creature::Dressing::Changed),
                None,
                None,
            ),
            (None, None),
            crate::viewer::aligned_of(game, good_evil),
            at,
            models,
        )?
        .ok_or(format!("appearance {appearance}: not drawn"))?;
    Ok(())
}

/// The character being made (as reone's character creation does), read on the task pool: the body portrait
/// `portrait` gives `class`, in plain clothes, turned to the camera, on
/// `cgbody_light` seen from its `camerahook` 1.1 high each way; or its head
/// on `cghead_light` from `camerahookm` (`camerahookf` for a woman) 0.2
/// high, the body lowered by its own `camerahook`'s height. Lit by the
/// stage's lights. The stage's smoke stands behind it in the stage's
/// `default` pose, as behind the class tiles (`class_figure`).
fn made_figure(
    resolver: Resolver,
    game: Game,
    (portrait, class, head): (String, u8, bool),
) -> Task<Result<Ready, String>> {
    AsyncComputeTaskPool::get().spawn(async move {
        let persona = persona_of(&resolver, &portrait, class)?;
        let (stage, hook, half) = match (head, persona.female()) {
            (false, _) => (CLASS_STAGE, hooks::CAMERA_HOOK, 1.1),
            (true, false) => ("cghead_light", "camerahookm", 0.2),
            (true, true) => ("cghead_light", "camerahookf", 0.2),
        };
        let (stage, eye) = hooked_stage(&resolver, stage, hook)?;
        let mut models = Vec::new();
        clothed(
            (&resolver, game),
            persona.appearance,
            ([0.0; 3], facing(eye)),
            &mut models,
        )?;
        if head {
            let height = node(&models, hooks::CAMERA_HOOK).map_or(0.0, |hook| hook.w_axis.z);
            models[0].offset[2] -= height;
        }
        let lights: Vec<GpuLight> = stage
            .lights
            .iter()
            .map(|light| posed_light(&stage, light, None))
            .collect();
        let default = stage.animations.iter().find(|clip| clip.name == "default");
        let smoke = Stage {
            lights,
            ..stage_of(&resolver, &stage, default)
        };
        let (textures, _, provenance) = viewer::textures_with_provenance(&resolver, &models);
        Ok(Ready {
            models,
            textures,
            provenance,
            known_images: BTreeMap::new(),
            frame: Frame {
                eye,
                half,
                lens: None,
            },
            stage: (!smoke.emitters.is_empty() || !smoke.lights.is_empty()).then_some(smoke),
        })
    })
}

/// The stage's pose for an alignment (0 dark to 100 light): `evil` below
/// 5, then a clip each 5 points (`align1` to `align19`), `good` at 100.
fn pose(alignment: u8) -> String {
    match alignment.min(100) / 5 {
        0 => "evil".into(),
        20 => "good".into(),
        n => format!("align{n}"),
    }
}

/// The figure's clip for an alignment: its side's (`good`, `neutral`,
/// `evil`, in the humanoid bodies' chain beside `pause1`), as the sheet
/// stands a light-sider looking up and a dark-sider brooding.
fn stance(alignment: u8) -> &'static str {
    use sim::combat::sheet::Side;
    match sim::combat::sheet::side(alignment) {
        Side::Light => "good",
        Side::Neutral => "neutral",
        Side::Dark => "evil",
    }
}

/// `ready` on the character sheet's stage in `alignment`'s pose, read on
/// the task pool: the body and the head both play the side's clip (`stance`;
/// else the body stands in the clip the scene gave it, or `pause1`); seen
/// from the stage's hook (`own_hook`, or the hook its body's model has in
/// `STAGE_HOOKS`, where the stage has it) raised to the figure's `camerahook` (`STAGE_FOV`); lit by the stage's
/// lights.
///
/// Hydrates the member's textures (diffuse, lightmaps, envmaps, bumpmaps, and
/// PBR companion maps) from `resolver` off the main thread so models copied
/// from a pixel-stripped active scene never fall back to 1x1 black textures.
fn staged(
    resolver: Resolver,
    (mut ready, own_hook): (Ready, Option<&'static str>),
    alignment: u8,
) -> Task<Result<Ready, String>> {
    AsyncComputeTaskPool::get().spawn(async move {
        hydrate_textures(
            &resolver,
            &ready.models,
            &mut ready.textures,
            &mut ready.provenance,
        );
        on_stage(&resolver, (ready, own_hook), alignment)
    })
}

/// Loads live-pixel textures (diffuse, lightmaps, envmaps, bumpmaps, and PBR
/// companion maps) for `models` from `resolver`, replacing any pixel-stripped
/// entries copied from an active scene while keeping pre-populated live-pixel
/// textures (such as procedural textures or Studio edits).
fn hydrate_textures(
    resolver: &Resolver,
    models: &[Placed],
    textures: &mut BTreeMap<String, TextureIr>,
    provenance: &mut BTreeMap<String, TextureProvenance>,
) {
    let (loaded, _, loaded_prov) = viewer::textures_with_provenance(resolver, models);
    for (name, tex) in loaded {
        let keep_existing = textures.get(&name).is_some_and(TextureIr::has_pixels);
        if !keep_existing {
            textures.insert(name, tex);
        }
    }
    for (name, prov) in loaded_prov {
        provenance.entry(name).or_insert(prov);
    }
}

/// Collects every texture key referenced by `models`, including worn envmaps,
/// TXI envmaps/bumpmaps found in `scene_textures`, and mod PBR companion maps.
fn collect_model_texture_names(
    models: &[Placed],
    scene_textures: &BTreeMap<String, TextureIr>,
) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let mut diffuse = BTreeSet::new();
    for placed in models {
        if let Some(envmap) = viewer::WornEnvMap::name(placed.envmap.as_ref()) {
            names.insert(envmap.clone());
        }
        for mesh in &placed.ir.meshes {
            if let Some(tex) = &mesh.texture {
                names.insert(tex.clone());
                diffuse.insert(tex.to_ascii_lowercase());
            }
            if let Some(lm) = &mesh.lightmap {
                names.insert(lm.clone());
            }
        }
    }
    let extras: Vec<String> = names
        .iter()
        .filter_map(|name| scene_textures.get(name))
        .flat_map(|tex| {
            [
                tex.facts
                    .envmap
                    .as_ref()
                    .filter(|env| !env.eq_ignore_ascii_case("default")),
                tex.facts.bumpmap.as_ref(),
            ]
        })
        .flatten()
        .cloned()
        .collect();
    names.extend(extras);
    for base in &diffuse {
        for (_, key) in crate::material_maps::companions(base) {
            names.insert(key);
        }
    }
    names
}

/// What `staged` does, for a caller that is already on the task pool's
/// thread: `ready` on the character sheet's stage in `alignment`'s pose.
fn on_stage(
    resolver: &Resolver,
    (mut ready, own_hook): (Ready, Option<&'static str>),
    alignment: u8,
) -> Result<Ready, String> {
    let mut cache = BTreeMap::new();
    for at in 0..ready.models.len() {
        let side =
            viewer::placed_clip(&mut cache, resolver, (&ready.models, at), stance(alignment))?;
        let model = &mut ready.models[at];
        model.clip = match side {
            Some(clip) => Some(clip),
            None if at == 0 && model.clip.is_none() => {
                viewer::clip(&mut cache, resolver, &model.ir, "pause1")?
            }
            None => model.clip.take(),
        };
    }
    let stage = viewer::model(resolver, STAGE)?.ok_or(format!("{STAGE}.mdl: not found"))?;
    let body = ready.models.first().map(|body| &body.ir);
    ready.frame = through_lens(stage_eye(&stage, body, own_hook)?);
    let pose = pose(alignment);
    let clip = stage.animations.iter().find(|clip| clip.name == pose);
    ready.stage = Some(stage_of(resolver, &stage, clip));
    Ok(ready)
}

/// Where the camera of the character sheet's `stage` stands to see `body`:
/// at the hook `own_hook`, or at the one its model has in `STAGE_HOOKS`,
/// raised by the body's own `camerahook`.
fn stage_eye(
    stage: &asset_odyssey::model::ModelIr,
    body: Option<&asset_odyssey::model::ModelIr>,
    own_hook: Option<&str>,
) -> Result<Mat4, String> {
    let hook = own_hook
        .or_else(|| stage_hook(&body?.name))
        .and_then(|own| stage.node(own))
        .or_else(|| stage.node(hooks::CAMERA_HOOK))
        .ok_or(format!("{STAGE}.mdl: no camerahook"))?;
    let raised = body
        .and_then(|body| body.node(hooks::CAMERA_HOOK))
        .map_or(STAGE_RAISE, |own| to_mat4(&own.world).w_axis.z);
    Ok(Mat4::from_translation(Vec3::Z * raised) * to_mat4(&hook.world))
}

/// `stage`'s emitters and lights in the pose of `clip` (its rows set an
/// emitter's parameters and a light's colour, radius and multiplier), and
/// the emitters' textures.
fn stage_of(
    resolver: &Resolver,
    stage: &asset_odyssey::model::ModelIr,
    clip: Option<&asset_odyssey::anim::AnimationIr>,
) -> Stage {
    let emitters: Vec<(EmitterIr, Params, Matrix)> = stage
        .emitters
        .iter()
        .map(|emitter| {
            let mut params = emitter.params;
            let set = clip.and_then(|clip| {
                clip.settings
                    .iter()
                    .find(|set| set.node.eq_ignore_ascii_case(&emitter.name))
            });
            for (kind, values) in set.map_or(&[][..], |set| &set.keys) {
                params.set(*kind, values);
            }
            (emitter.clone(), params, stage.nodes[emitter.node].world)
        })
        .collect();
    let textures = emitters
        .iter()
        .filter_map(|(emitter, ..)| emitter.texture.clone())
        .filter_map(|name| Some((name.clone(), viewer::texture(resolver, &name)?)))
        .collect();
    let lights = stage
        .lights
        .iter()
        .map(|light| posed_light(stage, light, clip))
        .collect();
    Stage {
        emitters,
        textures,
        lights,
        ambient: [0.0; 3],
    }
}

/// A stage light as its pose sets it (the clip's rows replace its colour,
/// radius and multiplier, and move it), in the stage's space.
fn posed_light(
    stage: &asset_odyssey::model::ModelIr,
    light: &asset_odyssey::model::LightIr,
    clip: Option<&asset_odyssey::anim::AnimationIr>,
) -> GpuLight {
    let node = &stage.nodes[light.node];
    let name = |set: &str| set.eq_ignore_ascii_case(&node.name);
    let (mut colour, mut radius, mut multiplier) = (light.color, light.radius, light.multiplier);
    let set = clip.and_then(|clip| clip.settings.iter().find(|set| name(&set.node)));
    for (kind, values) in set.map_or(&[][..], |set| &set.keys) {
        match (*kind, values.as_slice()) {
            (mdl::CONTROLLER_LIGHT_COLOR, [r, g, b, ..]) => colour = [*r, *g, *b],
            (mdl::CONTROLLER_LIGHT_RADIUS, [value, ..]) => radius = *value,
            (mdl::CONTROLLER_LIGHT_MULTIPLIER, [value, ..]) => multiplier = *value,
            _ => {}
        }
    }
    // Where the pose puts it (its first keys, `anim::posed`).
    let world = clip.map_or(node.world, |clip| {
        let bound = clip.bind(stage);
        asset_odyssey::anim::posed(
            stage,
            (clip, &bound),
            stage.animation_scale,
            light.node,
            0.0,
        )
    });
    let at = to_mat4(&world).transform_point3(Vec3::ZERO);
    // The key light's multiplier is 50: summed channel by channel and
    // clamped, its dark-side red-orange (0.85, 0.18, 0) lit the figure
    // yellow. Its hue is kept, at most full strength (an assumption: how the
    // game takes such a light is not known; KOTOR 2's dark sheet is red-lit).
    let strength = Vec3::from_array(colour) * multiplier;
    let peak = strength.max_element();
    let (colour, multiplier) = if peak > 1.0 {
        (strength / peak, 1.0)
    } else {
        (Vec3::from_array(colour), multiplier)
    };
    GpuLight {
        position_radius: at.extend(radius),
        color_multiplier: colour.extend(multiplier),
        kind: UVec4::new(u32::from(light.ambient_only), light.dynamic_type, 0, 0),
        ..Default::default()
    }
}

/// Party member `nth`'s models as the scene drew them: its body and what
/// hangs from it but weapons, their hooks counted among themselves, the
/// body first, facing the stage's camera (+X: reone's facing of −90°). A
/// companion dressed again (`made::guise`: its armour or its alignment's
/// look changed) shows the body it is drawn in.
fn member(
    nth: usize,
    (scene, made): (&viewer::LoadedScene, Option<&crate::made::Made>),
    snapshot: &sim::Snapshot,
    (own, body): (sim::Seat, Option<usize>),
) -> Option<Ready> {
    let party = crate::cast::pages_of(snapshot, own);
    let entity = party.get(nth)?;
    let (first, pause) = match entity.kind {
        sim::Kind::Object(_, index) => {
            let view = made.and_then(|made| made.disguise(entity.id)).or_else(|| {
                scene
                    .creature_views
                    .iter()
                    .find(|view| view.object == index)
            })?;
            (view.body, view.clips.pause.clone())
        }
        _ => (body?, None),
    };
    // The body and its head: the sheet shows no weapons (reone dresses the
    // figure in its body's armour only), so nothing hung in a hand.
    let hung: Vec<usize> = std::iter::once(first)
        .chain((0..scene.models.len()).filter(|at| {
            let placed = &scene.models[*at];
            placed.hook.is_some_and(|(to, _)| to == first) && placed.hook_local.is_none()
        }))
        .collect();
    let models: Vec<Placed> = hung
        .iter()
        .map(|at| {
            let placed = &scene.models[*at];
            Placed {
                offset: [0.0; 3],
                facing: -std::f32::consts::FRAC_PI_2,
                hook: placed
                    .hook
                    .map(|(to, node)| (hung.iter().position(|at| *at == to).unwrap_or(0), node)),
                clip: if *at == first {
                    pause.clone().or(placed.clip.clone())
                } else {
                    placed.clip.clone()
                },
                ..placed.clone()
            }
        })
        .collect();
    let names = collect_model_texture_names(&models, &scene.textures);
    let textures = scene
        .textures
        .iter()
        .filter(|(name, _)| names.contains(name.as_str()))
        .map(|(name, texture)| (name.clone(), texture.clone()))
        .collect();
    let known_images = scene.images.snapshot_ids(&names);
    Some(Ready {
        models,
        textures,
        provenance: BTreeMap::new(),
        known_images,
        // Seen from the stage's hook once the stage is read (`staged`).
        frame: Frame {
            eye: Mat4::IDENTITY,
            half: 1.0,
            lens: None,
        },
        stage: None,
    })
}

/// The character sheet's figure when no game runs (the catalogue): the body
/// and head of the player portrait `portrait` (its texture) gives `class`,
/// else the default main character's, in plain clothes, on the sheet's stage
/// in `alignment`'s pose.
fn stand_in_figure(
    resolver: Resolver,
    game: Game,
    (portrait, class): (Option<String>, u8),
    alignment: u8,
) -> Task<Result<Ready, String>> {
    AsyncComputeTaskPool::get().spawn(async move {
        let portraits = Portraits::read(&crate::modules::ResolverSource(&resolver))
            .ok_or("portraits.2da: not read")?;
        let persona = portrait
            .and_then(|texture| portraits.persona(sim::Seat(0), &texture, class, ""))
            .or_else(|| portraits.default(sim::Seat(0), Some(false)))
            .ok_or("portraits.2da: no player portrait")?;
        let mut models = Vec::new();
        clothed(
            (&resolver, game),
            persona.appearance,
            ([0.0; 3], 0.0),
            &mut models,
        )?;
        let (textures, _, provenance) = viewer::textures_with_provenance(&resolver, &models);
        let ready = Ready {
            models,
            textures,
            provenance,
            known_images: BTreeMap::new(),
            frame: Frame {
                eye: Mat4::IDENTITY,
                half: 1.0,
                lens: None,
            },
            stage: None,
        };
        on_stage(&resolver, (ready, None), alignment)
    })
}

/// The stage's hook for the member with the tag `name`, or with a body of
/// the model `name` (`STAGE_HOOKS`).
fn stage_hook(name: &str) -> Option<&'static str> {
    STAGE_HOOKS
        .iter()
        .find(|(tag, models, _)| {
            (std::iter::once(tag).chain(*models)).any(|known| name.eq_ignore_ascii_case(known))
        })
        .map(|(_, _, hook)| *hook)
}

/// Each view the screens draw this frame, and its image's size in window
/// pixels: its quad's, or the size the screen keeps it at
/// (`DrawList::sized`).
fn drawn(layers: &[DrawList], window: Vec2, scale: f32) -> BTreeMap<u32, UVec2> {
    let mut sizes = BTreeMap::new();
    for layer in layers {
        let (fitted, _) = layer.placed((window.x, window.y));
        for quad in layer
            .quads
            .iter()
            .filter(|quad| quad.texture.0 >= TextureId::SCENES)
        {
            let [width, height] = (layer.sized.iter())
                .find(|(texture, _)| *texture == quad.texture)
                .map_or([quad.rect[2], quad.rect[3]], |(_, size)| *size);
            // A wide view is the window's width (`DrawList::wide`).
            let width = if layer.wide.contains(&quad.texture) {
                window.x / fitted
            } else {
                width
            };
            let pixels = Vec2::new(width, height) * fitted * scale;
            sizes.insert(quad.texture.0, pixels.round().as_uvec2().max(UVec2::ONE));
        }
    }
    sizes
}

/// What a party member's view is made from in play: the scene, the
/// presented snapshot, this player's body model and seat, the level.
type InPlay<'w> = (
    PrimaryScene<'w>,
    Option<Res<'w, PresentedSnapshot>>,
    Option<Res<'w, crate::play_view::OwnBody>>,
    Option<Res<'w, OwnSeat>>,
    Option<Res<'w, crate::sim_host::SceneSwap>>,
    Option<Res<'w, crate::made::Made>>,
);

/// The views the screens draw: sized, read, spawned; the others put away.
#[allow(clippy::too_many_arguments)]
fn want<H: crate::model_spawn::RenderHub>(
    commands: Commands,
    scenes: ResMut<GuiScenes>,
    ui: Option<Res<Ui>>,
    window: Query<&Camera, With<UiComposite>>,
    cameras: Query<&mut Camera, Without<UiComposite>>,
    visibilities: Query<&mut Visibility>,
    mut assets: StaticSystemParam<H::Models>,
    content_presented_body_own_swap_made: InPlay,
    compiled_warmup: (Option<Res<Compiled>>, Option<Res<WarmingUp>>),
) {
    let assets = <H::Models as crate::model_spawn::ModelsParam>::models(&mut assets);
    want_with(
        commands,
        scenes,
        ui,
        window,
        cameras,
        visibilities,
        assets,
        content_presented_body_own_swap_made,
        compiled_warmup,
    )
}

#[allow(clippy::too_many_arguments)]
fn want_with(
    mut commands: Commands,
    mut scenes: ResMut<GuiScenes>,
    ui: Option<Res<Ui>>,
    window: Query<&Camera, With<UiComposite>>,
    mut cameras: Query<&mut Camera, Without<UiComposite>>,
    mut visibilities: Query<&mut Visibility>,
    assets: &mut dyn crate::model_spawn::SpawnModels,
    (content, presented, body, own, swap, made): InPlay,
    (compiled, warmup): (Option<Res<Compiled>>, Option<Res<WarmingUp>>),
) {
    let (Some(ui), Some(camera)) = (ui, window.iter().next()) else {
        return;
    };
    let (Some(logical), Some(physical)) = (
        camera.logical_viewport_size(),
        camera.physical_viewport_size(),
    ) else {
        return;
    };
    // A minimized window is 0 by 0 pixels. Its views are kept as they are,
    // rather than made again at 1 by 1 and once more when it is restored.
    if crate::ui_view::minimized(physical) {
        return;
    }
    let Some(gui) = ui.assets.as_ref() else {
        return;
    };
    let member = |nth: usize, alignment: u8| {
        let ready = (|| {
            let snapshot = presented.as_ref()?.0.current();
            let body = body.as_ref().and_then(|body| body.0);
            member(
                nth,
                (content.get()?, made.as_deref()),
                snapshot,
                (own.as_ref()?.0, body),
            )
        })();
        let hook = (|| {
            let snapshot = presented.as_ref()?.0.current();
            let party = crate::cast::pages_of(snapshot, own.as_ref()?.0);
            let sim::Kind::Object(_, index) = party.get(nth)?.kind else {
                return None;
            };
            let instances = sim::Instances::in_snapshot(&swap.as_ref()?.level, snapshot);
            stage_hook(instances.tag(index)?)
        })();
        match ready {
            Some(ready) => State::Loading(staged(gui.resolver().clone(), (ready, hook), alignment)),
            None => State::Failed,
        }
    };
    want_views(
        &mut commands,
        &mut scenes,
        (&ui.layers, gui, &ui.vm.campaigns),
        (logical, physical.x as f32 / logical.x.max(1.0)),
        (&member, (compiled.as_deref(), warmup.is_some())),
        (&mut cameras, &mut visibilities, &mut *assets),
    );
}

/// The catalogue's views (docs/UI-CATALOGUE.md, "3D views in the catalogue"): those
/// `layers` of a staged story ask for, drawn in a virtual window of
/// `window` logical pixels with `scale` physical pixels to each, as play
/// draws them. The party member the character sheet shows is the story's
/// stand-in, as no game runs (`stand_in_figure`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn want_staged(
    commands: &mut Commands,
    scenes: &mut GuiScenes,
    (layers, gui, vm): (&[DrawList], &GuiAssets, &ui::vm::ViewModel),
    (window, scale): (Vec2, f32),
    drawing: Drawing<'_>,
    (cameras, visibilities, assets): (
        &mut Query<&mut Camera, Without<UiComposite>>,
        &mut Query<&mut Visibility>,
        &mut dyn SpawnModels,
    ),
) {
    let member = |_: usize, alignment: u8| {
        let portrait = vm.character.as_ref().and_then(|me| me.portrait.clone());
        let class = vm
            .character
            .as_ref()
            .and_then(|me| me.class_row)
            .unwrap_or(0);
        State::Loading(stand_in_figure(
            gui.resolver().clone(),
            gui.game,
            (portrait, class),
            alignment,
        ))
    };
    want_views(
        commands,
        scenes,
        (layers, gui, &vm.campaigns),
        (window, scale),
        (&member, drawing),
        (cameras, visibilities, assets),
    );
}

/// Every view and its image put away and forgotten, for screens drawn from
/// other assets (their texture ids name other views).
pub(crate) fn forget_views(commands: &mut Commands, scenes: &mut GuiScenes) {
    for state in (scenes.views.values_mut().map(|live| &mut live.state))
        .chain(scenes.menus.values_mut().map(|scene| &mut scene.state))
    {
        if let State::Shown { camera, root, .. } = *state {
            commands.entity(camera).despawn();
            commands.entity(root).despawn();
        }
    }
    *scenes = GuiScenes::default();
}

/// What tells when a view's picture is whole (`Hold::whole`): what the
/// render world has compiled, and whether a pipeline warm-up is under way.
pub(crate) type Drawing<'a> = (Option<&'a Compiled>, bool);

/// What `want` and `want_staged` share. `member` makes the view of party
/// member `nth` at an alignment.
#[allow(clippy::too_many_arguments)]
fn want_views(
    commands: &mut Commands,
    scenes: &mut GuiScenes,
    (layers, gui, campaigns): (&[DrawList], &GuiAssets, &[Game]),
    (logical, scale): (Vec2, f32),
    (member, (compiled, warming)): (&dyn Fn(usize, u8) -> State, Drawing<'_>),
    (cameras, visibilities, assets): (
        &mut Query<&mut Camera, Without<UiComposite>>,
        &mut Query<&mut Visibility>,
        &mut dyn SpawnModels,
    ),
) {
    let wanted = drawn(layers, logical, scale);
    let mut taken: BTreeSet<usize> = (scenes.views.values())
        .filter_map(|live| match live.state {
            State::Shown { layer, .. } => Some(layer),
            _ => None,
        })
        .collect();
    // A view put away gives its layer back. It is drawn again from its
    // models when next wanted.
    let put_away = |commands: &mut Commands, state: &mut State, taken: &mut BTreeSet<usize>| {
        if let State::Shown {
            camera,
            root,
            layer,
        } = *state
        {
            commands.entity(camera).despawn();
            commands.entity(root).despawn();
            taken.remove(&layer);
        }
        if !matches!(state, State::Failed) {
            *state = State::Idle;
        }
    };
    let scenes = &mut *scenes;
    let mut main_menu_live: Option<(Handle<Image>, bool)> = None;
    for (id, live) in &mut scenes.views {
        let Some(size) = wanted.get(id) else {
            put_away(commands, &mut live.state, &mut taken);
            live.hold = None;
            live.stand_in = None;
            continue;
        };
        let aspect = size.x as f32 / size.y as f32;
        let mut resized = false;
        if let Some(mut image) = assets.images().get_mut(&live.image)
            && (image.width(), image.height()) != (size.x, size.y)
        {
            image.resize(Extent3d {
                width: size.x,
                height: size.y,
                depth_or_array_layers: 1,
            });
            // Its camera is made for the image's shape (a wide view's
            // follows the window's).
            put_away(commands, &mut live.state, &mut taken);
            live.pictured = false;
            resized = true;
        }
        let Some(view) = gui.scene_of(TextureId(*id)) else {
            continue;
        };
        // The main menu waits for its picture in its own way (`hold_menu`).
        if matches!(view, SceneView::MainMenu) {
            main_menu_live = Some((live.image.clone(), resized));
            live.pictured = true;
            continue;
        }
        if let State::Idle = live.state {
            live.state = match view {
                SceneView::MainMenu => unreachable!(),
                SceneView::Model(name) => {
                    State::Loading(model(gui.resolver().clone(), name.clone(), aspect))
                }
                SceneView::Item(template) => {
                    State::Loading(item(gui.item_resolver(template), template.clone(), aspect))
                }
                SceneView::Dressed {
                    appearance,
                    armour,
                    good_evil,
                }
                | SceneView::SandboxNpc {
                    appearance,
                    armour,
                    good_evil,
                } => State::Loading(creature_figure(
                    gui.resolver().clone(),
                    gui.game,
                    (*appearance, armour.clone(), *good_evil),
                    aspect,
                    matches!(view, SceneView::Dressed { .. }),
                )),
                SceneView::Class { portrait, class } => State::Loading(class_figure(
                    gui.resolver().clone(),
                    gui.game,
                    (portrait.clone(), *class),
                )),
                SceneView::Made {
                    portrait,
                    class,
                    head,
                } => State::Loading(made_figure(
                    gui.resolver().clone(),
                    gui.game,
                    (portrait.clone(), *class, *head),
                )),
                SceneView::Member { nth, alignment } => member(*nth, *alignment),
            };
        }
        if let State::Loading(task) = &mut live.state
            && let Some(read) = block_on(poll_once(task))
        {
            live.state = match (read, free_layer(&taken)) {
                (Ok(ready), Some(layer)) => {
                    taken.insert(layer);
                    spawn(commands, &live.image, layer, ready, &mut *assets, true)
                }
                (Ok(_), None) => {
                    warn!(target: "ui", ?view, "a 3D view is not drawn: no render layer is free");
                    State::Failed
                }
                (Err(why), _) => {
                    warn!(target: "ui", ?view, %why, "a 3D view is not drawn");
                    State::Failed
                }
            };
        }
        live.settle(compiled, warming);
    }
    scenes.note_placed(wanted.keys());
    match main_menu_live {
        Some((image, resized)) => {
            if resized {
                for entry in scenes.menus.values_mut() {
                    put_away(commands, &mut entry.state, &mut taken);
                }
            }
            // Keep the active campaign's menu scene and (when both games are
            // installed) the other campaign's preloaded and spawned so
            // switching is an instant camera/visibility toggle.
            let games: Vec<Game> = if campaigns.is_empty() {
                vec![gui.game]
            } else {
                let mut list = campaigns.to_vec();
                if !list.contains(&gui.game) {
                    list.push(gui.game);
                }
                list
            };
            for game in games {
                let active = game == gui.game;
                let layer = menu_layer(game);
                let entry = scenes.menus.entry(layer).or_insert_with(|| MenuScene {
                    layer,
                    state: State::Idle,
                });
                if let State::Idle = entry.state {
                    let resolver = active.then(|| gui.resolver().clone());
                    entry.state = State::Loading(main_menu(resolver, game));
                }
                if let State::Loading(task) = &mut entry.state
                    && let Some(read) = block_on(poll_once(task))
                {
                    entry.state = match read {
                        Ok(ready) => {
                            spawn(commands, &image, entry.layer, ready, &mut *assets, active)
                        }
                        Err(why) => {
                            warn!(target: "ui", ?game, %why, "a main menu 3D view is not drawn");
                            State::Failed
                        }
                    };
                }
                if let State::Shown { camera, root, .. } = entry.state {
                    if let Ok(mut cam) = cameras.get_mut(camera)
                        && cam.is_active != active
                    {
                        cam.is_active = active;
                    }
                    let want_vis = if active {
                        Visibility::Inherited
                    } else {
                        Visibility::Hidden
                    };
                    if let Ok(mut vis) = visibilities.get_mut(root)
                        && *vis != want_vis
                    {
                        *vis = want_vis;
                    }
                }
            }
        }
        None => {
            for entry in scenes.menus.values_mut() {
                put_away(commands, &mut entry.state, &mut taken);
            }
        }
    }
}

/// The main menu shows as one picture. The first time it is up, the
/// screens are held back and the window stays black until its 3D view can
/// draw the figure and its smoke whole (`PictureWait`), or the view could
/// not be read. On a cold shader cache the menu's buttons and logo showed
/// seconds before its figure and smoke (issue 409).
fn hold_menu(
    mut scenes: ResMut<GuiScenes>,
    ui: Option<Res<Ui>>,
    (warmup, compiled): (Option<Res<WarmingUp>>, Option<Res<Compiled>>),
    mut composites: Query<&mut UiComposite>,
) {
    let scenes = &mut *scenes;
    let menu = ui.as_ref().and_then(|ui| {
        let gui = ui.assets.as_ref()?;
        let mut quads = ui.layers.iter().flat_map(|layer| &layer.quads);
        quads
            .find(|quad| {
                quad.texture.0 >= TextureId::SCENES
                    && matches!(gui.scene_of(quad.texture), Some(SceneView::MainMenu))
            })
            .map(|_| gui.game)
    });
    let hold = &mut scenes.menu;
    if let Some(game) = menu
        && !hold.done
    {
        let compiled = compiled.as_deref();
        let wanted = hold
            .wanted
            .get_or_insert_with(|| PictureWait::begin(compiled));
        match scenes
            .menus
            .get(&menu_layer(game))
            .map(|scene| &scene.state)
        {
            Some(State::Shown { .. }) => {
                let drawn = hold
                    .drawn
                    .get_or_insert_with(|| PictureWait::begin(compiled));
                hold.done = drawn.ready(compiled, warmup.is_some());
            }
            Some(State::Failed) => hold.done = true,
            _ => {}
        }
        hold.done |= wanted.timed_out();
        if hold.done {
            let ms = (wanted.waited() * 1000.0).round();
            info!(target: "ui", ms, "the main menu shows, its 3D view drawn");
        }
    }
    let held = menu.is_some() && !hold.done;
    hold.held = held;
    for mut composite in &mut composites {
        if composite.held != held {
            composite.held = held;
        }
    }
}

/// `ready`'s models under a root of their own on `layer`, and a camera
/// drawing them into `image`.
fn spawn(
    commands: &mut Commands,
    image: &Handle<Image>,
    layer: usize,
    ready: Ready,
    spawning: &mut dyn SpawnModels,
    active: bool,
) -> State {
    let Ready {
        models,
        mut textures,
        provenance,
        known_images,
        frame,
        stage,
    } = ready;
    let root = commands
        .spawn((
            Transform::IDENTITY,
            if active {
                Visibility::Inherited
            } else {
                Visibility::Hidden
            },
            ViewRoot(layer),
        ))
        .id();
    // The models hang from a pivot of their own under the root, so that a
    // screen may turn the figure without its stage (`turn_figures`).
    let pivot = commands
        .spawn((Transform::IDENTITY, Visibility::Inherited))
        .id();
    commands
        .entity(root)
        .add_child(pivot)
        .insert(ViewFigure(pivot));
    // A staged figure is lit by its stage's lights and ambient (none on
    // the sheet: reone's GUI scenes have no ambient light); the other views
    // flat.
    let ambient = stage.as_ref().map_or([1.0; 3], |stage| stage.ambient);
    let aspect = spawning.images().get(image).map_or(1.0, |image| {
        image.width() as f32 / image.height().max(1) as f32
    });
    // View-local SharedImages: shares live GPU textures from the active scene
    // and process-wide `AssetTexturePool` without inheriting the world area's
    // weather, puddles, or height fog (`look` / `area_data`).
    let view_shared = SharedImages::default();
    if !provenance.is_empty() {
        view_shared.adopt_provenance(provenance);
    }
    {
        let images = spawning.images();
        for ((name, variant, frame), id) in known_images {
            if images.contains(id) {
                view_shared.seed_handle(&name, variant, frame, id);
            }
        }
        textures.retain(|name, tex| {
            tex.has_pixels() || view_shared.has_loaded_variant(name, 0, tex, images)
        });
    }
    let area = AreaLight::ambient(ambient);
    let mut spawner = spawning.spawner(
        (&textures, Some(&view_shared)),
        area,
        Batch {
            standalone: true,
            ..Batch::default()
        },
    );
    let mut nodes = Vec::new();
    for (index, placed) in models.iter().enumerate() {
        let (model, its) = spawner.placed(
            commands,
            (placed, usize::MAX - index, false),
            (pivot, &nodes, 0),
        );
        // Not the scene's: the views that find models by index pass it by.
        commands.entity(model).remove::<SceneModel>();
        nodes.push(its);
    }
    drop(spawner);
    view_shared.fill_cutouts(spawning.images());
    // A stage's backdrop fills the view, drawn on black: its particles add
    // light, which a clear view would not keep. Lights alone keep it clear.
    let clear = if let Some(stage) = stage {
        let backdrop = !stage.emitters.is_empty();
        let eye = (
            frame.eye.x_axis.truncate().normalize(),
            frame.eye.y_axis.truncate().normalize(),
        );
        // Run long enough that its longest-lived particles are all out (the
        // main menu's mist lives 10 s).
        let warm = (stage.emitters.iter())
            .map(|(_, params, _)| params.life)
            .fold(STAGE_WARM, f32::max);
        let emitters = crate::emitter_view::spawn(
            commands,
            root,
            stage.emitters,
            &stage.textures,
            spawning,
            eye,
            warm,
        );
        commands.entity(root).insert(emitters);
        commands.entity(root).insert(ViewLights {
            lights: LightList::of(stage.lights),
            buffer: None,
        });
        if backdrop { Color::BLACK } else { Color::NONE }
    } else {
        Color::NONE
    };
    let (projection, sub_camera_view) = match frame.lens {
        Some(lens) => {
            let (perspective, sub) = lens.camera(aspect);
            (Projection::Perspective(perspective), Some(sub))
        }
        None => (
            Projection::Orthographic(OrthographicProjection {
                scaling_mode: ScalingMode::FixedVertical {
                    viewport_height: frame.half * 2.0,
                },
                near: -50.0,
                far: 50.0,
                ..OrthographicProjection::default_3d()
            }),
            None,
        ),
    };
    let camera = commands
        .spawn((
            Camera3d::default(),
            // Its models draw with `OdysseyMaterial`, whose shader reads the
            // transmission texture (`scene::camera_view`).
            bevy::pbr::ScreenSpaceTransmission::default(),
            Camera {
                order: -5,
                is_active: active,
                clear_color: ClearColorConfig::Custom(clear),
                sub_camera_view,
                ..default()
            },
            RenderTarget::Image(image.clone().into()),
            projection,
            Tonemapping::None,
            DebandDither::Disabled,
            Transform::from_matrix(frame.eye),
            RenderLayers::layer(layer),
            OverlayCamera,
            ViewCamera,
        ))
        .id();
    State::Shown {
        camera,
        root,
        layer,
    }
}

/// A view's root: its meshes go on this layer.
#[derive(Component)]
struct ViewRoot(usize);

/// A view's figure: the pivot under its root that its models hang from.
#[derive(Component)]
struct ViewFigure(Entity);

/// Turns each shown view's figure about its upright axis (game space's Z)
/// by what its screen asks (`DrawList::turns`), the character page's party
/// member by a drag or the right stick. A view whose screen asks nothing
/// faces as it was placed.
fn turn_figures(
    scenes: Res<GuiScenes>,
    ui: Option<Res<Ui>>,
    figures: Query<&ViewFigure>,
    mut transforms: Query<&mut Transform>,
) {
    let Some(ui) = ui else {
        return;
    };
    let turns: BTreeMap<u32, f32> = (ui.layers.iter())
        .flat_map(|layer| &layer.turns)
        .map(|(texture, turn)| (texture.0, *turn))
        .collect();
    for (id, live) in &scenes.views {
        let State::Shown { root, .. } = live.state else {
            continue;
        };
        let Ok(ViewFigure(pivot)) = figures.get(root) else {
            continue;
        };
        let rotation = Quat::from_rotation_z(turns.get(id).copied().unwrap_or(0.0));
        if let Ok(mut transform) = transforms.get_mut(*pivot)
            && transform.rotation != rotation
        {
            transform.rotation = rotation;
        }
    }
}

/// A view's own lights (its stage's), for its materials, and the buffer
/// the rendering hub made of them (`gui_scene_view`).
#[derive(Component)]
pub struct ViewLights {
    pub lights: LightList,
    pub buffer: Option<Handle<ShaderBuffer>>,
}

/// A screen's 3D view's camera.
#[derive(Component)]
struct ViewCamera;

/// Each view's camera takes the samples the Anti-aliasing setting asks for
/// (`Antialias::view_msaa`). Bevy's own default is 4 samples a pixel, and
/// before this the views kept it even when the player had turned
/// anti-aliasing off. The main menu's smoke and mist cover most of the
/// window with many large blended quads, so 4 samples a pixel made the menu
/// slow on weak GPUs.
fn view_samples(
    temporal: Option<Res<crate::temporal::Temporal>>,
    mut cameras: Query<&mut Msaa, With<ViewCamera>>,
) {
    let wanted = temporal.map_or(Msaa::Sample4, |temporal| temporal.used.view_msaa());
    for mut msaa in &mut cameras {
        if *msaa != wanted {
            *msaa = wanted;
        }
    }
}

/// For a dump, how much drawing the views' particles take, measured the
/// same way on any GPU (`emitter_view::Coverage`): `view_particles`, the quads drawn, the
/// pixels they cover (each as often as it is drawn over), the views'
/// pixels, and the samples each pixel takes. `effects` is the Effects
/// Quality, and `shaded` the pixels the particles are drawn over at it: at
/// Low a quarter of `pixels`, since they are drawn at half the width and
/// height. At Low each particle pixel is one sample. Laying the half-size
/// texture over the view then reads each of the view's pixels once more.
fn particle_facts(
    scenes: Res<GuiScenes>,
    quality: Option<Res<crate::visual_settings::EffectsQuality>>,
    cameras: Query<(&Camera, &GlobalTransform, &Msaa)>,
    roots: Query<&crate::emitter_view::Emitters>,
    meshes: Res<Assets<Mesh>>,
    mut facts: ResMut<console::DumpFacts>,
) {
    if !facts.wanted() {
        return;
    }
    let quality = quality.map_or_else(Default::default, |quality| *quality);
    let mut views = Vec::new();
    let states = (scenes.views.values().map(|live| &live.state))
        .chain(scenes.menus.values().map(|scene| &scene.state));
    for state in states {
        let State::Shown {
            camera,
            root,
            layer,
        } = *state
        else {
            continue;
        };
        let (Ok((camera, eye, msaa)), Ok(emitters)) = (cameras.get(camera), roots.get(root)) else {
            continue;
        };
        let Some(size) = camera.physical_viewport_size() else {
            continue;
        };
        let clip_from_world = camera.clip_from_view() * eye.to_matrix().inverse();
        let coverage = emitters.coverage(&meshes, clip_from_world, size.as_vec2());
        views.push(serde_json::json!({
            "layer": layer,
            "quads": coverage.quads,
            "pixels": coverage.pixels.round(),
            "view_pixels": size.x * size.y,
            "samples": msaa.samples(),
            "effects": quality.name(),
            "shaded": (coverage.pixels * quality.pixel_part()).round(),
        }));
    }
    facts
        .0
        .insert("view_particles".into(), serde_json::Value::Array(views));
}

/// Each view's meshes on its layer, as they are spawned.
fn layer(
    mut commands: Commands,
    roots: Query<(Entity, &ViewRoot)>,
    children: Query<&Children>,
    meshes: Query<(), (With<Mesh3d>, Without<RenderLayers>)>,
) {
    for (root, ViewRoot(layer)) in &roots {
        for entity in children.iter_descendants(root) {
            if meshes.contains(entity) {
                commands.entity(entity).insert(RenderLayers::layer(*layer));
            }
        }
    }
}

/// The probes of the views' stand-ins (`kjk sim probes`, group "view
/// stand-ins"). A party companion, then another at the same place: the
/// second shows the first one's picture until its own camera has drawn it
/// whole (issue 1307).
#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    let mut images = Assets::<Image>::default();
    let mut scenes = GuiScenes::default();
    let [old, new, elsewhere] = [0, 1, 2].map(|nth| TextureId(TextureId::SCENES + nth));
    let (here, there) = ([-200, -150, 400, 300], [220, -150, 160, 300]);
    // A renderer that has not drawn the new camera's view yet.
    let undrawn = Compiled::default();
    let settle = |scenes: &mut GuiScenes, id: TextureId, compiled: Option<&Compiled>| {
        if let Some(live) = scenes.views.get_mut(&id.0) {
            live.settle(compiled, false);
        }
    };
    // The view's camera spawned.
    let spawned = |scenes: &mut GuiScenes, id: TextureId| {
        if let Some(live) = scenes.views.get_mut(&id.0) {
            live.state = State::Shown {
                camera: Entity::PLACEHOLDER,
                root: Entity::PLACEHOLDER,
                layer: FIRST_LAYER,
            };
        }
    };
    // An image and what it is called.
    let own = |scenes: &GuiScenes, id: TextureId| {
        let image = scenes.views.get(&id.0).map(|live| live.image.clone());
        (image, format!("view {}'s image", id.0))
    };
    let blank = |scenes: &GuiScenes| (scenes.blank.clone(), "the blank image".to_string());
    // Whether view `id`'s control shows that image.
    let check =
        |scenes: &GuiScenes, id: TextureId, (whose, name): (Option<Handle<Image>>, String)| {
            if whose.is_some() && scenes.shown(id) == whose {
                Ok(format!("view {} shows {name}", id.0))
            } else {
                Err(format!("view {} does not show {name}", id.0))
            }
        };
    // The companion shown first, drawn whole at `here`.
    scenes.place(old, here, &mut images);
    spawned(&mut scenes, old);
    settle(&mut scenes, old, None);
    scenes.note_placed([&old.0]);
    // The next companion at the same place, and a view at another place,
    // neither of them read yet.
    scenes.place(new, here, &mut images);
    scenes.place(elsewhere, there, &mut images);
    settle(&mut scenes, new, Some(&undrawn));
    settle(&mut scenes, elsewhere, Some(&undrawn));
    scenes.note_placed([&new.0, &elsewhere.0]);
    let reading = check(&scenes, new, own(&scenes, old));
    // Their cameras spawned, with no render frame drawn since.
    for id in [new, elsewhere] {
        spawned(&mut scenes, id);
        settle(&mut scenes, id, Some(&undrawn));
    }
    let drawing = check(&scenes, new, own(&scenes, old));
    let nothing = check(&scenes, elsewhere, blank(&scenes));
    // Drawn whole: with no renderer there is nothing to wait for.
    for id in [new, elsewhere] {
        settle(&mut scenes, id, None);
    }
    let drawn = check(&scenes, new, own(&scenes, new));
    let drawn_elsewhere = check(&scenes, elsewhere, own(&scenes, elsewhere));
    scenes.note_placed([&new.0, &elsewhere.0]);
    let placed = match scenes.placed.get(&here) {
        Some(&id) if id == new.0 => Ok(format!("the place shows view {id}")),
        other => Err(format!("the place shows {other:?}, not view {}", new.0)),
    };
    vec![
        (
            "a new view shows the picture drawn before it in its place while it is read",
            reading,
        ),
        (
            "a new view shows the picture drawn before it in its place while its camera draws",
            drawing,
        ),
        (
            "a new view with no picture before it in its place shows nothing while its camera draws",
            nothing,
        ),
        (
            "a new view shows its own picture once it is drawn whole",
            drawn,
        ),
        (
            "a new view with no picture before it shows its own picture once it is drawn whole",
            drawn_elsewhere,
        ),
        (
            "a place shows the new view once its picture is whole",
            placed,
        ),
        ("no view takes the target glow's layer", {
            let mut taken = BTreeSet::new();
            while let Some(layer) = free_layer(&taken) {
                taken.insert(layer);
            }
            sim::probe::check(
                !taken.contains(&MASK_LAYER) && taken.len() == END_LAYER - FIRST_LAYER - 1,
                format!("{} layers for the views: {taken:?}", taken.len()),
            )
        }),
        (
            "member view collects diffuse, envmap, bumpmap, PBR companions and live GPU handles from a pixel-stripped scene",
            probe_member_stripped_textures(),
        ),
        (
            "SharedImages refuses to cache 1x1 black fallback handles and reuses flipbook frames",
            probe_shared_images_poison_and_flipbooks(),
        ),
        (
            "TextureIr metadata survives pixel stripping and retain_runtime_textures strips non-emitter copies",
            probe_metadata_and_runtime_retention(),
        ),
        (
            "each party member stands on the bottom of the picture",
            probe_members_stand_on_the_bottom(),
        ),
    ]
}

/// Members of each game's party, by the model of their body. The first is a
/// human.
#[cfg(feature = "probes")]
const STANDING: [(Game, &[&str]); 2] = [
    (
        Game::Kotor1,
        &["p_carthbb", "p_t3m3", "p_hk47", "p_zaalbar"],
    ),
    (
        Game::Kotor2,
        &["p_attonbb", "p_t3m4", "p_hk47", "p_hanharr"],
    ),
];

/// On the character sheet's stage, the floor under each member is from 0 to
/// 0.35 m above the bottom of the picture. Under the human camera it was
/// 0.88 m above it for T3-M4, who seemed to float, and 0.29 m below it for
/// Hanharr (#1389).
#[cfg(feature = "probes")]
fn probe_members_stand_on_the_bottom() -> Result<String, String> {
    let installs = crate::discover();
    let mut rows = Vec::new();
    let mut wrong = false;
    for (game, members) in STANDING {
        let Some(install) = installs.get(game) else {
            rows.push(crate::probe_kit::not_installed(game));
            continue;
        };
        let index = vfs::DirIndex::build(&install.data_root).map_err(|e| format!("{e:?}"))?;
        let quality = vfs::resolver::TextureQuality::High;
        let resolver = Resolver::open(game, &index, None, quality).map_err(|e| format!("{e:?}"))?;
        let model =
            |name: &str| viewer::model(&resolver, name)?.ok_or(format!("{name}.mdl: not found"));
        let stage = model(STAGE)?;
        for name in members {
            let eye = stage_eye(&stage, Some(&model(name)?), None)?.w_axis;
            // The camera is level and looks at the figure along X.
            let floor = eye.x * (STAGE_FOV / 2.0).to_radians().tan() - eye.z;
            wrong |= !(0.0..=0.35).contains(&floor);
            rows.push(format!("{name} {floor:.2} m"));
        }
    }
    sim::probe::check(
        !wrong,
        format!("the floor above the picture's bottom: {}", rows.join(", ")),
    )
}

#[cfg(feature = "probes")]
fn probe_rgba_tex(side: u32, px: [u8; 4]) -> TextureIr {
    let mut data = Vec::with_capacity((side * side * 4) as usize);
    for _ in 0..(side * side) {
        data.extend_from_slice(&px);
    }
    TextureIr {
        width: side,
        height: side,
        encoding: asset_odyssey::texture::Encoding::Rgba8,
        mips: vec![data],
        cube: false,
        frames: 1,
        facts: asset_odyssey::texture::TextureFacts::default(),
        faces: Vec::new(),
        frame_mips: Vec::new(),
    }
}

#[cfg(feature = "probes")]
fn probe_member_stripped_textures() -> Result<String, String> {
    use asset_odyssey::model::{MeshIr, ModelIr, NodeIr};
    use asset_odyssey::texture::TextureFacts;

    let mut mesh = MeshIr {
        node: 0,
        positions: vec![[0.0; 3]; 3],
        normals: vec![[0.0, 0.0, 1.0]; 3],
        uv1: vec![[0.0; 2]; 3],
        uv2: Vec::new(),
        indices: vec![0, 1, 2],
        texture: Some("pmbil01".into()),
        lightmap: None,
        diffuse: [1.0; 3],
        ambient: [1.0; 3],
        self_illum: [0.0; 3],
        alpha: 1.0,
        transparency_hint: 0,
        skinned: false,
        uv_scroll: None,
        skin: None,
        dangly: None,
        shadow: true,
        referenced: false,
    };
    let body_ir = ModelIr {
        id: 0,
        name: "pmbil".into(),
        supermodel: None,
        affected_by_fog: true,
        animation_scale: 1.0,
        nodes: vec![NodeIr {
            name: "root".into(),
            parent: None,
            translation: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            world: asset_odyssey::model::IDENTITY,
            animated: false,
        }],
        meshes: vec![mesh.clone()],
        folded: Vec::new(),
        lights: Vec::new(),
        emitters: Vec::new(),
        animations: Vec::new(),
        refusals: Vec::new(),
    };
    mesh.texture = Some("pmhc01".into());
    let head_ir = ModelIr {
        name: "pmhc01".into(),
        meshes: vec![mesh],
        ..body_ir.clone()
    };
    let models = vec![
        Placed {
            envmap: Some(viewer::WornEnvMap(Some("cm_baremetal".into()))),
            ..Placed::at(body_ir, [0.0; 3])
        },
        Placed {
            hook: Some((0, 0)),
            ..Placed::at(head_ir, [0.0; 3])
        },
    ];

    let mut scene = viewer::LoadedScene::default();
    let mut body_tex = probe_rgba_tex(4, [200, 180, 160, 255]);
    body_tex.facts = TextureFacts {
        envmap: Some("cm_bright".into()),
        bumpmap: Some("pmbil01b".into()),
        ..TextureFacts::default()
    };
    let head_tex = probe_rgba_tex(4, [210, 170, 140, 255]);
    let env_worn = probe_rgba_tex(4, [120, 120, 120, 255]);
    let env_txi = probe_rgba_tex(4, [140, 140, 140, 255]);
    let bump_tex = probe_rgba_tex(4, [128, 128, 255, 255]);
    let comp_n = probe_rgba_tex(4, [128, 128, 255, 255]);
    let comp_rm = probe_rgba_tex(4, [128, 64, 255, 255]);

    let mut images = Assets::<Image>::default();
    let mut live_handles = Vec::new();
    for (name, tex) in [
        ("pmbil01", body_tex),
        ("pmhc01", head_tex),
        ("cm_baremetal", env_worn),
        ("cm_bright", env_txi),
        ("pmbil01b", bump_tex),
        ("pmbil01.kjk_n", comp_n),
        ("pmbil01.kjk_rm", comp_rm),
    ] {
        live_handles.push(scene.images.image(name, &tex, &mut images));
        scene.textures.insert(name.into(), tex);
    }
    // Simulate `forget_scene_textures` stripping every texture in the active scene.
    for tex in scene.textures.values_mut() {
        viewer::strip_texture_pixels(tex);
    }

    let names = collect_model_texture_names(&models, &scene.textures);
    for expected in [
        "pmbil01",
        "pmhc01",
        "cm_baremetal",
        "cm_bright",
        "pmbil01b",
        "pmbil01.kjk_n",
        "pmbil01.kjk_rm",
    ] {
        if !names.contains(expected) {
            return Err(format!("missing collected texture key {expected:?}"));
        }
    }
    let snapshot = scene.images.snapshot_ids(&names);
    if snapshot.len() != 7 {
        return Err(format!(
            "expected 7 snapshotted live GPU handles, got {}",
            snapshot.len()
        ));
    }
    let view_shared = SharedImages::default();
    for ((name, variant, frame), id) in snapshot {
        if images.contains(id) {
            view_shared.seed_handle(&name, variant, frame, id);
        }
    }
    let before = crate::scene::upload_fallback_count();
    for (name, tex) in &scene.textures {
        if !view_shared.has_loaded_variant(name, 0, tex, &mut images) {
            return Err(format!("view_shared missing live handle for {name}"));
        }
        let reused = view_shared.image(name, tex, &mut images);
        if !live_handles.iter().any(|h| h.id() == reused.id()) {
            return Err(format!("view_shared did not reuse live handle for {name}"));
        }
    }
    if crate::scene::upload_fallback_count() != before {
        return Err("reusing live handles triggered 1x1 black upload fallback".into());
    }
    drop(live_handles);
    Ok(
        "all 7 diffuse/envmap/bumpmap/PBR textures collected and reused with 0 black fallbacks"
            .into(),
    )
}

#[cfg(feature = "probes")]
fn probe_shared_images_poison_and_flipbooks() -> Result<String, String> {
    let mut images = Assets::<Image>::default();
    let shared = SharedImages::default();

    let live = probe_rgba_tex(4, [220, 100, 50, 255]);
    let stripped = live.metadata_shell();

    let before = crate::scene::upload_fallback_count();
    let fallback_handle = shared.image("armor", &stripped, &mut images);
    if crate::scene::upload_fallback_count() != before + 1 {
        return Err("expected stripped upload miss to increment fallback count".into());
    }
    crate::scene::reset_upload_fallback_count();

    // Subsequent upload with real pixels must NOT receive the 1x1 black fallback.
    let live_handle = shared.image("armor", &live, &mut images);
    if live_handle.id() == fallback_handle.id() {
        return Err("SharedImages was poisoned by 1x1 black fallback handle".into());
    }
    if crate::scene::upload_fallback_count() != 0 {
        return Err("live upload after stripped miss hit fallback".into());
    }
    let live_img = images.get(&live_handle).ok_or("live image missing")?;
    if live_img.width() != 4 || live_img.height() != 4 {
        return Err(format!(
            "expected 4x4 live image, got {}x{}",
            live_img.width(),
            live_img.height()
        ));
    }

    // Flipbook sharing: second call (even with stripped `frame_mips`) must reuse live frames.
    let mut fb = probe_rgba_tex(4, [50, 150, 250, 255]);
    fb.frames = 2;
    fb.facts.cycle = Some((2, 8.0));
    fb.frame_mips = vec![
        vec![[50, 150, 250, 255].repeat(16)],
        vec![[250, 150, 50, 255].repeat(16)],
    ];
    let (first_frames, fps1) = shared
        .flipbook_images("anim", &fb, &mut images)
        .ok_or("first flipbook_images returned None")?;
    let stripped_fb = fb.metadata_shell();
    let (second_frames, fps2) = shared
        .flipbook_images("anim", &stripped_fb, &mut images)
        .ok_or("second flipbook_images on stripped metadata returned None")?;
    if fps1 != fps2
        || first_frames.len() != 2
        || first_frames
            .iter()
            .zip(&second_frames)
            .any(|(a, b)| a.id() != b.id())
    {
        return Err("SharedImages::flipbook_images did not reuse live flipbook handles".into());
    }
    if crate::scene::upload_fallback_count() != 0 {
        return Err("flipbook reuse hit upload fallback".into());
    }
    Ok(
        "fallback never poisons SharedImages; flipbook handles reused across stripped metadata"
            .into(),
    )
}

#[cfg(feature = "probes")]
fn probe_metadata_and_runtime_retention() -> Result<String, String> {
    use asset_odyssey::texture::{TextureIr, looks_like_tangent_normal_map};

    // 1. Cubemap identity survives pixel stripping.
    let face = vec![vec![200u8; 4 * 4 * 4]];
    let mut cube = TextureIr {
        width: 4,
        height: 4,
        encoding: asset_odyssey::texture::Encoding::Rgba8,
        mips: face.clone(),
        cube: true,
        frames: 1,
        facts: Default::default(),
        faces: vec![face; 6],
        frame_mips: Vec::new(),
    };
    viewer::strip_texture_pixels(&mut cube);
    if cube.has_pixels() || !cube.is_cube() {
        return Err("stripped cubemap lost cube identity or still reported pixels".into());
    }

    // 2. Tangent-space normal map classification survives pixel stripping.
    let mut normal = probe_rgba_tex(4, [128, 128, 255, 255]);
    normal.cache_tangent_normal();
    viewer::strip_texture_pixels(&mut normal);
    if !looks_like_tangent_normal_map(&normal) {
        return Err("tangent-space normal map flag was lost after pixel stripping".into());
    }

    // 3. `_rm` clear-coat classification survives pixel stripping.
    let mut rm = probe_rgba_tex(4, [128, 64, 0, 128]);
    crate::material_maps::settle_rm_map("armor.kjk_rm", &mut rm);
    viewer::strip_texture_pixels(&mut rm);
    if !crate::material_maps::rm_has_coat(&rm) {
        return Err("_rm coat flag was lost after pixel stripping".into());
    }

    // 4. `retain_runtime_textures_ref` strips non-emitter copies without mutating caller's live map,
    // and restores live pixels when an emitter needs a previously stripped texture.
    let mut scene = viewer::LoadedScene::default();
    let mut fx = crate::model_fx::ModelFx::default();
    fx.emitters
        .push(crate::model_fx::Emitter::test_emitter("fx_glow"));
    scene.own_fx.push(viewer::OwnFx {
        model: 0,
        plays: viewer::Plays::Body,
        chunks: std::sync::Arc::new(BTreeMap::new()),
        fx: std::sync::Arc::new(fx),
    });
    scene.textures.insert(
        "fx_glow".into(),
        probe_rgba_tex(4, [10, 20, 30, 255]).metadata_shell(),
    );

    let mut caller_textures = BTreeMap::new();
    caller_textures.insert("new_robe".into(), probe_rgba_tex(4, [200, 100, 50, 255]));
    caller_textures.insert("fx_glow".into(), probe_rgba_tex(4, [255, 255, 255, 255]));
    scene.retain_runtime_textures_ref(&caller_textures);

    if scene.textures["new_robe"].has_pixels() {
        return Err("retain_runtime_textures_ref leaked CPU pixels into scene.textures".into());
    }
    if !caller_textures["new_robe"].has_pixels() {
        return Err("retain_runtime_textures_ref mutated caller's live textures".into());
    }
    if !scene.textures["fx_glow"].has_pixels() {
        return Err("retain_runtime_textures_ref failed to restore own_fx emitter pixels".into());
    }
    Ok("cube, tangent normal, _rm coat survive stripping; runtime retention strips non-emitters cleanly".into())
}
