//! Draws the cell behind a doorway together with the shown cell.
//!
//! `kjk_game::doorways::SeenDoorways` says which doorways lead from the
//! shown cell into another one. The scene of the other cell is a hidden
//! scene of `ActiveScenes` with all its entities. While the camera can see
//! through the doorway, this module does the following in each frame.
//!
//! - It puts the root of that scene where the doorway leads, and makes it
//!   visible (`place`).
//! - It draws each mesh of both cells that can be on the wrong side of the
//!   opening with a copy of its material. The copy leaves out each point
//!   that the camera does not see there (`odyssey_doorway.wesl`). A copy for
//!   the other cell also binds the lights and the probes of that cell
//!   (`light`). Every other mesh of the shown cell keeps its material
//!   (`cut`).
//! - It takes the meshes that cannot be seen at all out of the list of the
//!   scene camera (`leave_out`).
//! - At the start of the next frame it gives each mesh its own material back
//!   (`put_back`). Some systems put another material on a mesh for a while,
//!   such as the fade of a body close to the camera. They never see a copy.
//!
//! A door closes the opening until all of that can be drawn (`doors`,
//! `ready`). `DrawnOpen` tells the rest of the game which doors are open.
//!
//! The game counts the character as being in one of the two cells, and the
//! third-person camera can still be in the other one. The rules are then
//! turned round (`kjk_game::doorway_cut`). So the picture stays the same
//! when the shown cell changes.
//!
//! Without a doorway nothing here runs, and no mesh has a copy. The test
//! makes a surface slower to draw. So no mesh of the shown cell has a copy
//! while the opening is not in the picture. A wall of the shown cell has one
//! only while a part of it is seen through the opening
//! (`kjk_game::doorway_cut::Walls`). The other cell is not visible either
//! while no opening is in the picture. It stays at its place, so that the
//! player can turn round at any time.
//!
//! Somebody who is new at a doorway can need pipelines that are not compiled
//! yet, for example after they put on other clothes. They are drawn without
//! the cut until those are compiled, and not left out
//! (`warmup::DoorwayPipelines`).
//!
//! A mesh with another material is drawn whole or not at all, as its middle
//! is seen or not. A material whose shader leaves out the points itself is
//! marked with `CutsItself` and reads the openings from `Cuts`. The grass
//! does that (`crates/game_grass`), and so does everything in the sky of open
//! space (`crates/game_space`).
//!
//! The suns, planets and far ships around a ship are no part of a scene. Each
//! of them says to which sky it belongs (`InSky`). The rooms of two docked
//! ships are at the same place in space. So the opening between them does not
//! cut the sky of the shown cell, and the box with the stars of the other cell
//! is left out. An area behind the port of a station has a sky of its own. Each
//! of the two skies is then cut at the opening. A ship can have a doorway of
//! each kind, and its sky is cut only at the second one.

use std::any::TypeId;
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use bevy::asset::AssetEventSystems;
use bevy::camera::primitives::Aabb;
use bevy::camera::visibility::{RenderLayers, VisibilitySystems, VisibleEntities};
use bevy::ecs::system::SystemParam;
use bevy::math::Affine3A;
use bevy::mesh::MeshTag;
use bevy::platform::collections::{HashMap, HashSet};
use bevy::prelude::*;
use bevy::render::storage::ShaderBuffer;
use bevy::transform::TransformSystems;

use kjk_game::crafts_around::CraftViews;
use kjk_game::doorway_cut::{Cut, Opening, Walls, box_of, root_through};
use kjk_game::doorways::{Behind, DrawnOpen, Hulls, OnBothSides, SeenDoorway, SeenDoorways};
use kjk_game::first_person::{NEAR_CUT_TAG, NearCutMesh};
use kjk_game::scene::{
    ActiveFrameResolver, ActiveScenes, CellMember, CellRootXform, CellSceneRoot, ControlledAt,
    FlyCamera, RenderCell, RenderOrigin, RoomOf, RoomPart, cell_root_transform, to_bevy_world,
};
use kjk_game::shadows::OWNER_TAG;
use kjk_game::space_bodies::SkyBodies;
use kjk_game::teardown::SessionResources;
use kjk_game::view_material::MaterialsSwapped;
use kjk_game::viewer::LoadedScene;

use crate::material::{CellAir, OdysseyMaterial, ThroughDoorway};
use crate::motion_proxy::{MotionProxy, ProxiesSynced};
use crate::sky_box::SkyBox;
use crate::warmup::{DoorwayPipelines, Learned, StandIn};

#[cfg(feature = "probes")]
mod by_hand;
mod doors;
mod light;
#[cfg(feature = "probes")]
pub mod probes;
mod ready;

/// The character's middle is so far above the feet, in metres.
const MIDDLE_M: f32 = 1.0;

/// The rooms of the other cell are picked for a place that is so far behind
/// the opening, in metres.
const BEHIND_M: f32 = 0.5;

/// The copies of the materials are kept for so long after the last doorway
/// went away. The player may come back to it.
const KEPT_FOR: Duration = Duration::from_secs(20);

pub struct DoorwayViewPlugin;

impl Plugin for DoorwayViewPlugin {
    fn build(&self, app: &mut App) {
        app.init_session_resource::<SeenDoorways>()
            .init_resource::<View>()
            .init_resource::<Looks>()
            .init_resource::<Cuts>()
            .init_resource::<doors::Doors>()
            .init_session_resource::<DrawnOpen>()
            .init_resource::<ready::Ready>()
            .add_systems(First, put_back.in_set(CraftViews))
            .add_systems(
                PostUpdate,
                (
                    ready::read
                        .in_set(CraftViews)
                        .after(kjk_game::play_view::Drawn)
                        .before(crate::warmup::warm_doorways),
                    doors::slide
                        .in_set(CraftViews)
                        .after(crate::warmup::warm_doorways)
                        .before(place),
                    doors::tell.in_set(CraftViews).after(doors::slide),
                    place
                        .in_set(CraftViews)
                        .after(kjk_game::play_view::Drawn)
                        .before(TransformSystems::Propagate)
                        .before(VisibilitySystems::VisibilityPropagate),
                    cut.in_set(CraftViews)
                        .after(place)
                        .after(MaterialsSwapped)
                        .after(Learned)
                        .after(TransformSystems::Propagate)
                        .after(VisibilitySystems::VisibilityPropagate)
                        .in_set(DoorwaysCut)
                        .before(ProxiesSynced)
                        .before(VisibilitySystems::CheckVisibility)
                        .before(AssetEventSystems),
                    leave_out
                        .in_set(CraftViews)
                        .after(VisibilitySystems::CheckVisibility),
                ),
            );
        #[cfg(feature = "probes")]
        by_hand::add(app);
    }
}

/// The step that writes `Cuts` (`PostUpdate`).
#[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
pub struct DoorwaysCut;

/// The openings that the shown cell and each cell behind a doorway are cut
/// at (`kjk_game::doorway_cut::Cut`), for the meshes with `CutsItself`. It
/// is empty without a doorway. A buffer stays the same while the doorway is
/// there, and only what is in it changes.
#[derive(Resource, Default, Debug, PartialEq)]
pub struct Cuts {
    cells: BTreeMap<RenderCell, Handle<ShaderBuffer>>,
    /// The openings for the sky of the shown cell, and those for the far
    /// ships in it. There are none while that sky is drawn whole.
    sky: Option<[Handle<ShaderBuffer>; 2]>,
}

impl Cuts {
    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    /// The openings for a mesh of `cell`. There are none for a cell that
    /// has no doorway in the picture.
    pub fn of(&self, cell: RenderCell) -> Option<&Handle<ShaderBuffer>> {
        self.cells.get(&cell)
    }

    /// The openings for something in the sky `sky`. There are none when it is
    /// drawn whole.
    pub fn of_sky(&self, sky: InSky) -> Option<&Handle<ShaderBuffer>> {
        let of_shown = self.sky.as_ref();
        match sky {
            InSky::Shown => of_shown.map(|[bodies, _]| bodies),
            InSky::Ship => of_shown.map(|[_, ships]| ships),
            InSky::Behind(cell) => self.cells.get(&cell),
        }
    }
}

/// The shader of this mesh leaves out the points that a doorway hides.
#[derive(Component)]
pub struct CutsItself;

/// This mesh is in the sky around the camera, and it is no part of a scene.
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub enum InSky {
    /// It is in the sky of the shown cell.
    Shown,
    /// It is a ship that is too far away for its model. Like the hulls of the
    /// other ships, it is there for the cell in which the camera is.
    Ship,
    /// It is in the sky of this cell behind a doorway. It is seen only while
    /// that cell is.
    Behind(RenderCell),
}

/// This mesh is left out exactly when that one is.
#[derive(Component)]
pub struct DrawnWith(pub Entity);

/// What the doorways show in this frame.
#[derive(Resource, Default)]
pub(crate) struct View {
    eye: Vec3,
    /// The camera is in the other cell already or still.
    is_across: bool,
    /// The openings that the shown cell is cut at.
    shown: Openings,
    /// Those of them that are in the picture.
    in_picture: Vec<InPicture>,
    /// The cells that are seen.
    others: BTreeMap<RenderCell, Other>,
    /// Where the cells behind all open doors are, also while nobody sees
    /// them.
    placed: BTreeMap<RenderCell, CellRootXform>,
    /// The cell behind each doorway that is seen, by the number of its
    /// portal.
    portals: BTreeMap<u32, RenderCell>,
}

/// The line from the camera to a point goes through one of the first ones,
/// and through none of the others (`Cut::new`).
#[derive(Default, Debug, Clone, PartialEq)]
struct Openings {
    through: Vec<Opening>,
    not_through: Vec<Opening>,
}

impl Openings {
    fn is_empty(&self) -> bool {
        self.through.is_empty() && self.not_through.is_empty()
    }

    /// The hull of a ship that is drawn is one that somebody in the cell of
    /// the camera sees (`ship_inside::look_out`). So it is never seen through
    /// an opening.
    fn cut_of_hulls(&self) -> Cut {
        let all = [&self.through[..], &self.not_through[..]].concat();
        Cut::new(&[], &all).for_hulls()
    }
}

/// An opening in the picture.
struct InPicture {
    portal: u32,
    opening: Opening,
    /// The way from the opening to the shown cell (`SeenDoorway::at`).
    at: Affine3A,
}

/// A cell that is seen through a doorway.
struct Other {
    openings: Openings,
    /// The openings in the picture through which it is seen.
    in_picture: Vec<Opening>,
    root: CellRootXform,
    /// The places from which its rooms are picked, in the drawn world.
    from: Vec<Vec3>,
}

impl View {
    /// What the camera at `eye` sees through `doorways` while the character
    /// is at `character`. `cell_of` finds the scene behind a doorway that can
    /// be drawn. `clip_from_world` is how the camera makes its picture.
    fn of(
        doorways: &[SeenDoorway],
        origin: Option<&RenderOrigin>,
        (eye, character): (Vec3, Vec3),
        clip_from_world: &Mat4,
        cell_of: impl Fn(&SeenDoorway) -> Option<RenderCell>,
    ) -> View {
        let all: Vec<(&SeenDoorway, RenderCell, Opening)> = (doorways.iter())
            .filter_map(|doorway| {
                let cell = cell_of(doorway)?;
                Some((doorway, cell, Opening::of(doorway, origin)))
            })
            .collect();
        let across = (all.iter())
            .find(|(.., opening)| opening.is_passed(character, eye))
            .map(|(_, cell, _)| *cell);
        let mut view = View {
            eye,
            is_across: across.is_some(),
            ..View::default()
        };
        let mut unseen = Vec::new();
        for (doorway, cell, opening) in all {
            let is_in_picture = opening.is_in_picture(clip_from_world);
            // The other cell is all around a camera that is across.
            let is_seen = across.map_or(is_in_picture, |across| across == cell)
                && opening.faces(eye, view.is_across);
            if !is_seen {
                unseen.push((doorway, cell));
                continue;
            }
            let other = view.others.entry(cell).or_insert_with(|| Other {
                openings: Openings::default(),
                in_picture: Vec::new(),
                root: root_through(doorway, origin),
                from: Vec::new(),
            });
            if is_in_picture {
                other.in_picture.push(opening);
                view.in_picture.push(InPicture {
                    portal: doorway.portal,
                    opening,
                    at: doorway.at,
                });
            }
            let into = opening.from_world.inverse().matrix3.x_axis;
            if view.is_across {
                view.shown.through.push(opening);
                other.openings.not_through.push(opening);
                other.from = vec![eye];
            } else {
                view.shown.not_through.push(opening);
                other.openings.through.push(opening);
                (other.from).push(opening.middle() + Vec3::from(into) * BEHIND_M);
            }
            view.portals.insert(doorway.portal, cell);
        }
        let seen = view.others.iter();
        view.placed = seen.map(|(cell, other)| (*cell, other.root)).collect();
        for (doorway, cell) in unseen {
            let place = view.placed.entry(cell);
            place.or_insert_with(|| root_through(doorway, origin));
        }
        view
    }

    /// Whether nothing of another cell is in the picture.
    fn is_empty(&self) -> bool {
        self.others.is_empty()
    }

    /// The openings that the sky of the shown cell is cut at. They are those
    /// into the cells that `has_own_sky` names. The shown cell is cut at an
    /// opening the other way round than the cell behind it.
    fn around_sky(&self, has_own_sky: impl Fn(RenderCell) -> bool) -> Openings {
        let mut sky = Openings::default();
        for (_, other) in self.others.iter().filter(|(cell, _)| has_own_sky(**cell)) {
            sky.through.extend(&other.openings.not_through);
            sky.not_through.extend(&other.openings.through);
        }
        sky
    }
}

/// It is neither the root of a scene nor a camera.
type NoRoot = (Without<CellSceneRoot>, Without<FlyCamera>);

/// Puts the cells behind the open doors where the doorways lead, and makes
/// those visible that are seen. A cell without an open door is put back.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn place(
    (doorways, mut view): (Res<SeenDoorways>, ResMut<View>),
    doors: Res<doors::Doors>,
    mut scenes: ResMut<ActiveScenes>,
    (origin, frames): (Option<Res<RenderOrigin>>, Option<Res<ActiveFrameResolver>>),
    cameras: Query<(&Transform, &Projection), With<FlyCamera>>,
    character: Option<Res<ControlledAt>>,
    mut roots: Query<(&CellSceneRoot, &mut Transform, &mut Visibility), Without<FlyCamera>>,
    mut rooms: Query<(&CellMember, &mut Visibility), (With<RoomOf>, Without<CellSceneRoot>)>,
    (bodies, mut skies): (
        Option<Res<SkyBodies>>,
        Query<(&CellMember, &Name, &mut Transform), (With<SkyBox>, NoRoot)>,
    ),
) {
    if doorways.0.is_empty() && view.placed.is_empty() {
        return;
    }
    let origin = origin.as_deref();
    let next = cameras.single().ok().map(|(camera, projection)| {
        let eye = camera.translation;
        let clip_from_world = projection.get_clip_from_view() * camera.to_matrix().inverse();
        let feet = character.and_then(|character| character.0);
        let character = feet.map_or(eye, |feet| to_bevy_world(feet + Vec3::Z * MIDDLE_M, origin));
        let cell_of = |doorway: &SeenDoorway| {
            let is_open = doors.is_open(doorway.portal);
            is_open.then(|| scenes.hidden_of(doorway.cell)).flatten()
        };
        View::of(
            &doorways.0,
            origin,
            (eye, character),
            &clip_from_world,
            cell_of,
        )
    });
    let before = std::mem::replace(&mut *view, next.unwrap_or_else(Default::default));
    let no_frames = ActiveFrameResolver::default();
    let frames = frames.as_deref().unwrap_or(&no_frames);
    let no_origin = RenderOrigin::default();
    let origin = origin.unwrap_or(&no_origin);
    for (&CellSceneRoot(cell), mut transform, mut visibility) in &mut roots {
        if let Some(root) = view.placed.get(&cell) {
            transform.set_if_neq(root.to_transform());
        } else if before.placed.contains_key(&cell)
            && let Some(entry) = scenes.entry(cell)
        {
            let own = cell_root_transform(entry.frame, entry.origin_mm, origin, frames);
            transform.set_if_neq(own.unwrap_or(Transform::IDENTITY));
        }
        if view.others.contains_key(&cell) {
            visibility.set_if_neq(Visibility::Inherited);
        } else if before.others.contains_key(&cell) && scenes.is_hidden(cell) {
            visibility.set_if_neq(Visibility::Hidden);
        }
    }
    if !before.others.keys().eq(view.others.keys()) {
        let seen: BTreeSet<RenderCell> = view.others.keys().copied().collect();
        scenes.bypass_change_detection().see(seen);
    }
    if view.is_empty() {
        return;
    }
    // The rooms that were hidden when the player left the cell.
    for (member, mut visibility) in &mut rooms {
        if view.others.contains_key(&member.0) {
            visibility.set_if_neq(Visibility::Inherited);
        }
    }
    // A box with a sky is around the camera (`sky_box`). The one of a ship is
    // turned against the ship.
    for (member, name, mut transform) in &mut skies {
        let Some(other) = view.others.get(&member.0) else {
            continue;
        };
        transform.translation = other.root.to_cell_local_game(view.eye);
        let turned = (bodies.as_ref()).and_then(|bodies| bodies.0.get(name.as_str()));
        if let Some(turned) = turned {
            transform.rotation = turned.rotation;
        }
    }
}

/// How a mesh is drawn with a copy of its material.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Look {
    /// It belongs to the shown cell.
    Shown,
    /// It is a person of the shown cell, or something on one.
    ShownPerson,
    /// It is the hull of a ship in the shown cell (`Hulls`).
    ShownHull,
    /// It is in the sky of the shown cell.
    ShownSky,
    /// It is a far ship in that sky (`InSky::Ship`).
    ShownFarShip,
    /// It belongs to this cell behind a doorway.
    Behind(RenderCell),
    /// It is a person of that cell, or something else that lives there
    /// (`Behind`).
    BehindPerson(RenderCell),
}

/// How a mesh is drawn in this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Drawn {
    /// With its own material.
    Whole,
    As(Look),
    Not,
}

/// What a model of a scene is, as far as it matters here.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Kind {
    #[default]
    Thing,
    /// A creature, or its head, its clothes or its weapon.
    Person,
    /// A box with a sky around the camera (`sky_box`).
    Sky,
}

/// What each model of `scene` is.
fn kinds(scene: &LoadedScene) -> Vec<Kind> {
    let kind = |placed: &kjk_game::viewer::Placed| {
        if placed.envmap.is_some() || placed.hook.is_some() {
            Kind::Person
        } else if crate::sky_box::is_sky(&placed.ir.name) {
            Kind::Sky
        } else {
            Kind::Thing
        }
    };
    scene.models.iter().map(kind).collect()
}

/// What a mesh with the tag `tag` belongs to: a model, or a room.
fn owner(tag: Option<&MeshTag>) -> (Option<usize>, Option<usize>) {
    let tag = tag.map_or(0, |tag| tag.value & !NEAR_CUT_TAG);
    if tag & OWNER_TAG != 0 {
        (Some((tag & !OWNER_TAG) as usize), None)
    } else {
        (None, (tag as usize).checked_sub(1))
    }
}

/// The material that a mesh had, and the copy that it is drawn with.
struct Swapped {
    original: Handle<OdysseyMaterial>,
    copy: Handle<OdysseyMaterial>,
    look: Look,
}

/// The materials that changed since the last frame, and those that are gone.
#[derive(Default)]
struct Changes {
    changed: BTreeSet<AssetId<OdysseyMaterial>>,
    gone: BTreeSet<AssetId<OdysseyMaterial>>,
}

impl Changes {
    fn read(events: &mut MessageReader<AssetEvent<OdysseyMaterial>>) -> Self {
        let mut all = Self::default();
        for event in events.read() {
            match event {
                AssetEvent::Modified { id } => all.changed.insert(*id),
                AssetEvent::Removed { id } | AssetEvent::Unused { id } => all.gone.insert(*id),
                _ => false,
            };
        }
        all
    }
}

/// A copy of a material.
struct Copied {
    handle: Handle<OdysseyMaterial>,
    /// The cell of the mesh that it was made for.
    cell: RenderCell,
}

/// The copies of the materials, and what they bind.
#[derive(Resource, Default)]
struct Looks {
    copies: HashMap<(AssetId<OdysseyMaterial>, Look), Copied>,
    cuts: HashMap<Look, (Handle<ShaderBuffer>, Cut)>,
    lit: BTreeMap<RenderCell, light::Lit>,
    swapped: HashMap<Entity, Swapped>,
    /// The meshes that the camera does not see through any opening.
    left_out: HashSet<Entity>,
    kinds: BTreeMap<RenderCell, Vec<Kind>>,
    /// What the walls of a shown cell have behind each opening, by that cell
    /// and the number of the portal.
    walls: BTreeMap<(RenderCell, u32), Walls>,
    /// `ActiveScenes::structure_rev` when the copies of cells that are gone
    /// were dropped.
    structure: u64,
    /// For how long there was no doorway.
    unused: Duration,
}

impl Looks {
    /// Makes the buffers of the cells behind the open doors. A material whose
    /// buffers are new is drawn one frame later. So they are made as soon as
    /// the door opens, and not when the player turns to it.
    fn prepare(
        &mut self,
        view: &View,
        scenes: &ActiveScenes,
        surroundings: &light::Surroundings,
        (buffers, images): (&mut Assets<ShaderBuffer>, &mut Assets<Image>),
    ) {
        for (&cell, root) in &view.placed {
            if self.lit.contains_key(&cell) {
                continue;
            }
            let entry = scenes.entry(cell);
            let Some((entry, area)) =
                entry.and_then(|entry| Some((entry, entry.area_data.as_ref()?)))
            else {
                continue;
            };
            let at = (own_from_world(root), view.eye);
            let lit = surroundings.light(None, (entry, area), at, (buffers, images));
            self.lit.insert(cell, lit);
            for look in [Look::Behind(cell), Look::BehindPerson(cell)] {
                self.cuts.entry(look).or_insert_with(|| {
                    let cut = Cut::default();
                    (buffers.add(kjk_game::shader_data::buffer_of(&cut)), cut)
                });
            }
        }
    }

    /// Puts the openings of `view` into the buffers. The sky of the shown cell
    /// is cut at those of `sky`. The shown cell `shown` is behind the doorway
    /// after a step, and gets its buffers for that before.
    fn write_cuts(
        &mut self,
        (view, sky): (&View, &Openings),
        shown: RenderCell,
        buffers: &mut Assets<ShaderBuffer>,
    ) {
        let after = [Look::Behind(shown), Look::BehindPerson(shown)];
        let after = after.into_iter().filter(|_| !view.is_empty());
        for look in after
            .filter(|look| !self.cuts.contains_key(look))
            .collect::<Vec<_>>()
        {
            let cut = Cut::new(&[], &[]);
            let buffer = buffers.add(kjk_game::shader_data::buffer_of(&cut));
            self.cuts.insert(look, (buffer, cut));
        }
        let shown = Cut::new(&view.shown.through, &view.shown.not_through);
        let mut now = vec![
            (Look::Shown, shown),
            (Look::ShownPerson, shown.for_people()),
            (Look::ShownHull, view.shown.cut_of_hulls()),
            // They are there also while that sky is whole. The next step can
            // lead into a cell whose sky is not.
            (Look::ShownSky, Cut::new(&sky.through, &sky.not_through)),
            (Look::ShownFarShip, sky.cut_of_hulls()),
        ];
        for (cell, other) in &view.others {
            let openings = &other.openings;
            let cut = Cut::new(&openings.through, &openings.not_through);
            let cut = cut.in_cell(&own_from_world(&other.root));
            now.push((Look::Behind(*cell), cut));
            now.push((Look::BehindPerson(*cell), cut.for_people()));
        }
        for (look, cut) in now {
            match self.cuts.get_mut(&look) {
                Some((_, had)) if *had == cut => {}
                Some((buffer, had)) => {
                    if let Some(mut buffer) = buffers.get_mut(&*buffer) {
                        kjk_game::shader_data::set(&mut buffer, &cut);
                    }
                    *had = cut;
                }
                None => {
                    let buffer = buffers.add(kjk_game::shader_data::buffer_of(&cut));
                    self.cuts.insert(look, (buffer, cut));
                }
            }
        }
    }

    fn cut(&self, look: Look) -> Option<&Cut> {
        self.cuts.get(&look).map(|(_, cut)| cut)
    }

    /// The buffers for the meshes that cut themselves, while `shown` is the
    /// shown cell. With `is_sky_whole`, its sky is drawn whole.
    fn buffers(&self, view: &View, shown: RenderCell, is_sky_whole: bool) -> Cuts {
        if view.is_empty() {
            return Cuts::default();
        }
        let behind = view.others.keys().map(|cell| (*cell, Look::Behind(*cell)));
        let all = behind.chain([(shown, Look::Shown)]);
        let buffer = |look| Some(self.cuts.get(&look)?.0.clone());
        let sky = buffer(Look::ShownSky).zip(buffer(Look::ShownFarShip));
        Cuts {
            cells: (all.filter_map(|(cell, look)| Some((cell, buffer(look)?)))).collect(),
            sky: sky.filter(|_| !is_sky_whole).map(<[_; 2]>::from),
        }
    }

    /// The copy of the material `original` for `look`, for a mesh of
    /// `cell`. `air` is that of the cell for a person who is behind.
    fn copy(
        &mut self,
        (original, look): (AssetId<OdysseyMaterial>, Look),
        (cell, air): (RenderCell, Option<&CellAir>),
        materials: &mut Assets<OdysseyMaterial>,
    ) -> Option<Handle<OdysseyMaterial>> {
        if let Some(copied) = self.copies.get(&(original, look)) {
            return Some(copied.handle.clone());
        }
        let copy = self.made(look, materials.get(original)?, air)?;
        let handle = materials.add(copy);
        let copied = Copied {
            handle: handle.clone(),
            cell,
        };
        self.copies.insert((original, look), copied);
        Some(handle)
    }

    /// `original` as it is drawn for `look`.
    fn made(
        &self,
        look: Look,
        original: &OdysseyMaterial,
        air: Option<&CellAir>,
    ) -> Option<OdysseyMaterial> {
        let own = match look {
            Look::Shown
            | Look::ShownPerson
            | Look::ShownHull
            | Look::ShownSky
            | Look::ShownFarShip => None,
            Look::Behind(cell) | Look::BehindPerson(cell) => {
                Some(self.lit.get(&cell)?.light.clone())
            }
        };
        let (cut, _) = self.cuts.get(&look)?;
        let doorway = ThroughDoorway {
            cut: cut.clone(),
            own,
        };
        Some(original.through(doorway, air))
    }

    /// Makes the copies of the materials anew that changed since the last
    /// frame.
    fn follow_originals(
        &mut self,
        Changes { changed, gone }: &Changes,
        airs: &BTreeMap<RenderCell, CellAir>,
        materials: &mut Assets<OdysseyMaterial>,
    ) {
        if !gone.is_empty() {
            (self.copies).retain(|(original, _), _| !gone.contains(original));
        }
        if changed.is_empty() {
            return;
        }
        for (&(original, look), copied) in &self.copies {
            let air = match look {
                Look::BehindPerson(cell) => airs.get(&cell),
                _ => None,
            };
            if changed.contains(&original)
                && let Some(new) = materials.get(original)
                && let Some(new) = self.made(look, new, air)
                && let Some(mut copy) = materials.get_mut(&copied.handle)
            {
                *copy = new;
            }
        }
    }

    /// Drops the copies for the cells that are gone.
    fn drop_gone(&mut self, scenes: &ActiveScenes, materials: &Assets<OdysseyMaterial>) {
        if self.structure == scenes.structure_rev() {
            return;
        }
        self.structure = scenes.structure_rev();
        let is_there = |look: &Look| match look {
            Look::Shown
            | Look::ShownPerson
            | Look::ShownHull
            | Look::ShownSky
            | Look::ShownFarShip => true,
            Look::Behind(cell) | Look::BehindPerson(cell) => scenes.contains(*cell),
        };
        self.copies.retain(|(original, look), copied| {
            scenes.contains(copied.cell) && is_there(look) && materials.contains(*original)
        });
        self.cuts.retain(|look, _| is_there(look));
        self.lit.retain(|cell, _| scenes.contains(*cell));
        self.kinds.retain(|cell, _| scenes.contains(*cell));
        self.walls.retain(|(cell, _), _| scenes.contains(*cell));
    }

    /// Whether the camera at `eye` may see a part of each wall of the shown
    /// cell `shown` through `seen` (`Walls::seen`).
    fn walls_seen(
        &mut self,
        seen: &InPicture,
        (shown, scene): (RenderCell, &LoadedScene),
        eye: Vec3,
    ) -> BTreeMap<usize, bool> {
        let key = (shown, seen.portal);
        let walls = self.walls.entry(key);
        let walls = walls.or_insert_with(|| Walls::of(scene, seen.at));
        if walls.at != seen.at {
            *walls = Walls::of(scene, seen.at);
        }
        walls.seen(&seen.opening, eye)
    }

    /// The kinds of the models of `cell`. Models are only ever added.
    fn note_kinds(&mut self, cell: RenderCell, scene: &LoadedScene) {
        let had = self.kinds.get(&cell).map_or(0, Vec::len);
        if had != scene.models.len() {
            self.kinds.insert(cell, kinds(scene));
        }
    }

    fn kind(&self, cell: RenderCell, model: Option<usize>) -> Kind {
        let kinds = self.kinds.get(&cell);
        let kind = kinds.zip(model).and_then(|(kinds, model)| kinds.get(model));
        kind.copied().unwrap_or_else(Kind::default)
    }
}

/// A mesh that a copy of its material can be drawn on.
type MeshRow = (
    Entity,
    &'static Mesh3d,
    &'static GlobalTransform,
    &'static InheritedVisibility,
    Option<&'static Aabb>,
    Option<&'static MeshTag>,
    Option<&'static CellMember>,
    Option<&'static RoomPart>,
    Option<&'static mut MeshMaterial3d<OdysseyMaterial>>,
    Option<&'static RenderLayers>,
    (Has<NearCutMesh>, Has<CutsItself>, Has<OnBothSides>),
    Option<&'static InSky>,
);

/// The proxies follow their meshes (`motion_proxy`), as `DrawnWith` does, and
/// nobody sees the stand-ins of the warm-up.
type NoCopies = (
    With<Mesh3d>,
    Without<MotionProxy>,
    Without<DrawnWith>,
    Without<StandIn>,
);

/// What is behind a doorway besides the scene of the other cell.
#[derive(SystemParam)]
struct Livers<'w, 's> {
    roots: Query<'w, 's, (Entity, &'static Behind)>,
    leaves: Query<'w, 's, Entity, With<doors::Leaf>>,
    hulls: Query<'w, 's, Entity, With<Hulls>>,
    children: Query<'w, 's, &'static Children>,
    parents: Query<'w, 's, &'static ChildOf>,
    scenes: Query<'w, 's, &'static CellSceneRoot>,
    cameras: Query<'w, 's, &'static Children, With<FlyCamera>>,
    skies: Query<'w, 's, (Entity, &'static InSky)>,
}

impl Livers<'_, '_> {
    /// Everything in the skies of the cells behind the doorways.
    fn skies_behind(&self) -> impl Iterator<Item = Entity> {
        let is_behind = |(_, sky): &(Entity, &InSky)| matches!(sky, InSky::Behind(_));
        (self.skies.iter().filter(is_behind)).map(|(entity, _)| entity)
    }

    /// Each entity at or below a `Behind`, with the number of the portal.
    fn all(&self) -> HashMap<Entity, u32> {
        let mut all = HashMap::default();
        for (root, Behind(portal)) in &self.roots {
            all.insert(root, *portal);
            all.extend((self.children.iter_descendants(root)).map(|below| (below, *portal)));
        }
        all
    }

    /// The cell in whose scene `mesh` is, for one that does not name it.
    fn cell_of(&self, mesh: Entity) -> Option<RenderCell> {
        let mut above = self.parents.iter_ancestors(mesh);
        let root = above.find_map(|above| self.scenes.get(above).ok())?;
        Some(root.0)
    }

    /// What is there on both sides of the opening. That is everything below
    /// the two halves of a door, because they stand in the opening. It is
    /// also what hangs on the camera and covers the whole picture, such as
    /// the smear of Force Speed.
    fn never_cut(&self) -> HashSet<Entity> {
        let mut all = self.below(self.leaves.iter());
        all.extend(self.cameras.iter().flatten().copied());
        all
    }

    /// The meshes of the hulls of ships.
    fn hulls(&self) -> HashSet<Entity> {
        self.below(self.hulls.iter())
    }

    fn below(&self, roots: impl Iterator<Item = Entity>) -> HashSet<Entity> {
        roots
            .flat_map(|root| self.children.iter_descendants(root))
            .collect()
    }
}

/// The way from the drawn world to the places of a cell with the root `root`.
fn own_from_world(root: &CellRootXform) -> Affine3A {
    Affine3A::from_mat4(root.to_cell_local_bevy_mat())
}

/// Gives each mesh that is drawn with a copy its own material back, before
/// anything else happens in the frame. `cut` puts the copy on again at the
/// end. Nobody sees a change in between, so the renderer does nothing for it.
fn put_back(mut looks: ResMut<Looks>, mut meshes: Query<&mut MeshMaterial3d<OdysseyMaterial>>) {
    if looks.swapped.is_empty() {
        return;
    }
    looks.swapped.retain(|mesh, swapped| {
        // Something else may have changed the material meanwhile.
        let material = meshes.get_mut(*mesh).ok();
        let material = material.filter(|material| material.0 == swapped.copy);
        let Some(mut material) = material else {
            return false;
        };
        material.bypass_change_detection().0 = swapped.original.clone();
        true
    });
}

/// Whether the camera of `view` may see something in the box `at` through
/// one of `openings`. A mesh without a box may be anywhere.
fn shows(openings: &[Opening], eye: Vec3, at: Option<(Vec3, [Vec3; 3])>) -> bool {
    openings
        .iter()
        .any(|opening| at.is_none_or(|(middle, axes)| opening.shows_box(eye, middle, axes)))
}

/// Draws each mesh as the doorways show it.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn cut(
    view: Res<View>,
    (mut looks, mut cuts): (ResMut<Looks>, ResMut<Cuts>),
    scenes: Res<ActiveScenes>,
    (time, mut events): (Res<Time<Real>>, MessageReader<AssetEvent<OdysseyMaterial>>),
    mut meshes: Query<MeshRow, NoCopies>,
    livers: Livers,
    (mut materials, mut buffers, mut images): (
        ResMut<Assets<OdysseyMaterial>>,
        ResMut<Assets<ShaderBuffer>>,
        ResMut<Assets<Image>>,
    ),
    surroundings: light::Surroundings,
    mut pipelines: DoorwayPipelines,
) {
    let looks = &mut *looks;
    looks.left_out.clear();
    looks.prepare(&view, &scenes, &surroundings, (&mut buffers, &mut images));
    if view.is_empty() && looks.swapped.is_empty() {
        cuts.set_if_neq(Cuts::default());
        looks.unused = match view.placed.is_empty() {
            true => looks.unused + time.delta(),
            false => Duration::ZERO,
        };
        if looks.copies.is_empty() && looks.lit.is_empty() {
            // Nobody asks what changed while there are no copies.
            events.clear();
        } else if looks.unused > KEPT_FOR {
            events.clear();
            *looks = Looks::default();
        } else {
            // The copy of a material that changed is made anew when somebody
            // sees it again.
            let Changes { changed, gone } = Changes::read(&mut events);
            (looks.copies).retain(|(own, _), _| !changed.contains(own) && !gone.contains(own));
            looks.drop_gone(&scenes, &materials);
        }
        // Nobody sees those who live in another cell, or what is in its sky.
        looks.left_out.extend(livers.all().into_keys());
        looks.left_out.extend(livers.skies_behind());
        return;
    }
    looks.unused = Duration::ZERO;
    looks.drop_gone(&scenes, &materials);
    let Some(shown) = scenes.primary_cell() else {
        // The meshes have their own materials again.
        for (mesh, _) in looks.swapped.drain() {
            if let Ok((.., Some(mut material), _, _, _)) = meshes.get_mut(mesh) {
                material.set_changed();
            }
        }
        return;
    };
    let seen = (view.others.iter()).filter_map(|(cell, other)| {
        let entry = scenes.entry(*cell)?;
        Some((*cell, other, entry, entry.area_data.as_ref()?))
    });
    let mut airs = BTreeMap::new();
    let mut picked: BTreeMap<RenderCell, Vec<bool>> = BTreeMap::new();
    let mut has_own_sky: BTreeMap<RenderCell, bool> = BTreeMap::new();
    for (cell, other, entry, area) in seen {
        looks.note_kinds(cell, &entry.scene);
        airs.insert(cell, CellAir::of(&entry.scene));
        has_own_sky.insert(cell, !surroundings.has_sky_of_shown(&entry.scene));
        let mut rooms = vec![false; entry.scene.rooms.len()];
        for at in &other.from {
            let at = other.root.to_cell_local_game(*at);
            let fog = kjk_game::scene::fog_far(&entry.scene);
            let from = area.culling.seen_from(&entry.scene.rooms, at, fog);
            for (room, seen) in rooms.iter_mut().zip(from) {
                *room |= seen;
            }
        }
        picked.insert(cell, rooms);
        let lit = looks.lit.remove(&cell);
        let at = (own_from_world(&other.root), other.from[0]);
        let lit = surroundings.light(lit, (entry, area), at, (&mut buffers, &mut images));
        looks.lit.insert(cell, lit);
    }
    // A material with new buffers is drawn one frame later. So the shown cell
    // gets its own light before the character steps through the doorway.
    if !view.is_empty()
        && !looks.lit.contains_key(&shown)
        && let Some(entry) = scenes.entry(shown)
        && let Some(area) = &entry.area_data
    {
        let at = (Affine3A::IDENTITY, view.eye);
        let lit = surroundings.light(None, (entry, area), at, (&mut buffers, &mut images));
        looks.lit.insert(shown, lit);
    }
    // The walls of the shown cell that are cut at each opening. The camera
    // sees little of that cell when it is in the other one, and all of that
    // is cut.
    let mut walls_cut: Vec<Option<BTreeMap<usize, bool>>> = Vec::new();
    if let Some(scene) = scenes.primary() {
        looks.note_kinds(shown, scene);
        let mut cut = |seen| looks.walls_seen(seen, (shown, scene), view.eye);
        let all = view.in_picture.iter();
        walls_cut = (all.map(|seen| (!view.is_across).then(|| cut(seen)))).collect();
    }
    let has_own_sky = |cell: RenderCell| has_own_sky.get(&cell).copied().unwrap_or(true);
    let around_sky = view.around_sky(has_own_sky);
    let is_sky_whole = around_sky.is_empty();
    looks.write_cuts((&view, &around_sky), shown, &mut buffers);
    cuts.set_if_neq(looks.buffers(&view, shown, is_sky_whole));
    looks.follow_originals(&Changes::read(&mut events), &airs, &mut materials);

    let behind = livers.all();
    let hulls = livers.hulls();
    let never_cut = livers.never_cut();
    // The meshes of the menus and the fade are for cameras of their own.
    let scene_layers = RenderLayers::default();
    let eye = view.eye;
    let mut swapped = std::mem::take(&mut looks.swapped);
    let mut still = HashMap::default();
    for row in &mut meshes {
        let (entity, mesh, at, inherited, aabb, tag, member, part, material, layers, marks, sky) =
            row;
        let (is_near_cut, cuts_itself, is_on_both_sides) = marks;
        let had = swapped.remove(&entity);
        let portal = behind.get(&entity);
        let is_in_scene = layers.is_none_or(|layers| layers.intersects(&scene_layers));
        let can_be_cut = is_in_scene && !is_on_both_sides && !never_cut.contains(&entity);
        if had.is_none() && !(inherited.get() && can_be_cut) {
            continue;
        }
        let (model, room) = owner(tag);
        let room = part.map_or(room, |part| Some(part.0));
        let bounds = aabb.map(|aabb| box_of(aabb, at));
        let cell = match sky {
            Some(InSky::Behind(cell)) => *cell,
            Some(InSky::Shown | InSky::Ship) => shown,
            None => (member.map(|member| member.0))
                .or_else(|| livers.cell_of(entity))
                .unwrap_or(shown),
        };
        let kind = |looks: &Looks| match sky {
            Some(_) => Kind::Sky,
            None => looks.kind(cell, model),
        };
        let (drawn, cell) = if !can_be_cut {
            (Drawn::Whole, cell)
        } else if let Some(portal) = portal {
            // Whatever lives in the other cell.
            match view.portals.get(portal) {
                None => (Drawn::Not, cell),
                Some(&behind) => {
                    let other = &view.others[&behind];
                    let is_seen = view.is_across || shows(&other.in_picture, eye, bounds);
                    let look = Drawn::As(Look::BehindPerson(behind));
                    (if is_seen { look } else { Drawn::Not }, behind)
                }
            }
        } else if let Some(other) = view.others.get(&cell) {
            let is_picked = room.is_none_or(|room| {
                let rooms = picked.get(&cell);
                rooms.is_none_or(|rooms| rooms.get(room).copied().unwrap_or(true))
            });
            let is_there = match kind(looks) {
                Kind::Thing => is_picked,
                // The people who live there have `Behind`.
                Kind::Person => false,
                Kind::Sky => has_own_sky(cell),
            };
            let is_seen = view.is_across || shows(&other.in_picture, eye, bounds);
            let look = Drawn::As(Look::Behind(cell));
            (
                if is_there && is_seen {
                    look
                } else {
                    Drawn::Not
                },
                cell,
            )
        } else if cell != shown {
            // A hidden cell that is not seen, or not seen any more. The root of
            // its scene is hidden, and nothing in its sky is below that root.
            let drawn = match sky {
                Some(_) => Drawn::Not,
                None => Drawn::Whole,
            };
            (drawn, cell)
        } else {
            let kind = kind(looks);
            // The grass of a room is not among its walls.
            let of_room = || {
                let room = room.filter(|_| part.is_none())?;
                scenes.primary()?.rooms.get(room)?.model
            };
            let wall = model.or_else(of_room);
            let is_far_ship = sky == Some(&InSky::Ship);
            let is_hull = hulls.contains(&entity) || is_far_ship;
            let ends_at = |seen: &InPicture| {
                let behind = view.portals.get(&seen.portal);
                kind != Kind::Sky || behind.is_some_and(|cell| has_own_sky(*cell))
            };
            let all = view.in_picture.iter().zip(&walls_cut);
            let is_cut = all.filter(|(seen, _)| ends_at(seen)).any(|(seen, walls)| {
                let is_seen = wall.zip(walls.as_ref());
                let is_seen = is_seen.and_then(|(wall, walls)| walls.get(&wall));
                let opening = &seen.opening;
                is_seen.copied().unwrap_or(true)
                    && bounds.is_none_or(|(middle, axes)| match is_hull {
                        true => opening.shows_hull(eye, middle, axes),
                        false => opening.shows_box(eye, middle, axes),
                    })
            });
            let look = match kind {
                _ if is_far_ship => Look::ShownFarShip,
                _ if is_hull => Look::ShownHull,
                Kind::Person => Look::ShownPerson,
                Kind::Sky => Look::ShownSky,
                Kind::Thing => Look::Shown,
            };
            let drawn = match kind {
                Kind::Sky if is_sky_whole => Drawn::Whole,
                _ if is_near_cut => Drawn::Whole,
                _ if is_cut => Drawn::As(look),
                _ if is_hull => Drawn::Whole,
                _ if view.is_across => Drawn::Not,
                _ => Drawn::Whole,
            };
            (drawn, cell)
        };
        let Some(mut material) = material else {
            // Most materials of another kind cannot be cut. Such a mesh is
            // drawn whole when its middle is seen.
            let is_drawn = match drawn {
                Drawn::Whole => true,
                Drawn::As(_) if cuts_itself => true,
                Drawn::Not => false,
                Drawn::As(look) => {
                    let middle = bounds.map_or(at.translation(), |(middle, _)| middle);
                    looks.cut(look).is_none_or(|cut| cut.draws(eye, middle))
                }
            };
            if !is_drawn {
                looks.left_out.insert(entity);
            }
            continue;
        };
        // The mesh has its own material here (`put_back`), or another one that
        // something else gave it in this frame.
        let mut had = had.filter(|had| material.0 == had.original);
        match drawn {
            Drawn::Not => {
                looks.left_out.insert(entity);
                if let Some(had) = had {
                    material.bypass_change_detection().0 = had.copy.clone();
                    still.insert(entity, had);
                }
            }
            Drawn::Whole => {
                if had.is_some() {
                    // The renderer still has the copy.
                    material.set_changed();
                }
            }
            Drawn::As(look) => {
                if let Some(had) = had.take_if(|had| had.look == look) {
                    material.bypass_change_detection().0 = had.copy.clone();
                    still.insert(entity, had);
                    continue;
                }
                let original = material.0.clone();
                let air = match look {
                    Look::BehindPerson(cell) => airs.get(&cell),
                    _ => None,
                };
                let copy = looks.copy((original.id(), look), (cell, air), &mut materials);
                // A person is drawn without the cut while the pipelines of the
                // copy are not compiled. There would be an empty spot
                // otherwise.
                let copy = copy.filter(|copy| {
                    let is_person = matches!(look, Look::ShownPerson | Look::BehindPerson(_));
                    let made = materials.get(copy).filter(|_| is_person);
                    made.is_none_or(|made| pipelines.are_compiled(&mesh.0, made))
                });
                let Some(copy) = copy else {
                    if had.is_some() {
                        material.set_changed();
                    }
                    continue;
                };
                material.0 = copy.clone();
                let swap = Swapped {
                    original,
                    copy,
                    look,
                };
                still.insert(entity, swap);
            }
        }
    }
    // The meshes that are left in the old list are gone.
    looks.swapped = still;
}

/// Takes the meshes that no opening shows out of the scene camera's list,
/// and what is drawn with them.
fn leave_out(
    looks: Res<Looks>,
    mut cameras: Query<&mut VisibleEntities, With<FlyCamera>>,
    followers: Query<AnyOf<(&MotionProxy, &DrawnWith)>>,
) {
    if looks.left_out.is_empty() {
        return;
    }
    for mut visible in &mut cameras {
        visible.get_mut(TypeId::of::<Mesh3d>()).retain(|entity| {
            let mesh = match followers.get(*entity) {
                Ok((Some(proxy), _)) => MotionProxy::of(proxy),
                Ok((_, Some(DrawnWith(mesh)))) => *mesh,
                _ => *entity,
            };
            !looks.left_out.contains(&mesh)
        });
    }
}
