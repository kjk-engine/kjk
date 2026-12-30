//! Checks of the copies that the meshes at a doorway are drawn with.

use bevy::camera::CameraProjection;

use kjk_game::camera_tune::{BodyFadePlugin, OwnNear};
use kjk_game::cast::BodyRoots;
use kjk_game::lights::AreaLights;
use kjk_game::probe_kit::{Checks, check};
use kjk_game::scene::{CellRenderState, game_to_bevy};
use kjk_game::surface::Surface;
use kjk_game::view_material::ViewMaterial;
use sim::{CellId, RigidXform, SimId};

use super::*;
use crate::mesh_shapes::Shapes;
use crate::warmup::DoorwayPairs;

/// The number of the player's character.
const CHARACTER: SimId = SimId(1);

/// How often a mesh got another material, as the renderer sees it.
#[derive(Resource, Default)]
struct Swaps(usize);

fn count_swaps(
    changed: Query<(), Changed<MeshMaterial3d<OdysseyMaterial>>>,
    mut swaps: ResMut<Swaps>,
) {
    swaps.0 += changed.iter().count();
}

/// A mesh of the player's character that is partly behind the opening of a doorway, and a camera
/// in front of the opening.
struct Stage {
    app: App,
    mesh: Entity,
    own: Handle<OdysseyMaterial>,
    other: RenderCell,
}

/// A doorway into `cell` at the origin.
fn doorway(cell: CellId) -> SeenDoorway {
    SeenDoorway {
        portal: 7,
        cell,
        way: RigidXform::IDENTITY,
        at: Affine3A::IDENTITY,
        half: Vec2::new(0.8, 1.25),
    }
}

impl Stage {
    fn new() -> Stage {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Mesh>()
            .init_asset::<Image>()
            .init_asset::<ShaderBuffer>()
            .init_asset::<OdysseyMaterial>()
            .init_resource::<Looks>()
            .init_resource::<Cuts>()
            .init_resource::<View>()
            .init_resource::<AreaLights>()
            .init_resource::<OwnNear>()
            .init_resource::<BodyRoots>()
            .init_resource::<Swaps>()
            .add_plugins(BodyFadePlugin::<OdysseyMaterial>::default())
            .add_systems(First, put_back)
            .add_systems(
                PostUpdate,
                cut.after(MaterialsSwapped).before(AssetEventSystems),
            )
            .add_systems(Last, count_swaps);
        let mut scenes = ActiveScenes::default();
        let [shown, other] = [(); 2].map(|()| scenes.allocate_cell(None));
        scenes.replace_primary(shown, None, None, Box::default(), [0; 3]);
        scenes.mount_hidden(other, None, Box::default(), [0; 3]);
        let world = app.world_mut();
        world.insert_resource(scenes);
        let material = crate::fx_looks::probes::opaque();
        let own = (world.resource_mut::<Assets<OdysseyMaterial>>()).add(material);
        let middle = game_to_bevy() * Vec3::X * 0.2;
        let body = world.spawn_empty().id();
        let mesh = world.spawn((
            Mesh3d::default(),
            MeshMaterial3d(own.clone()),
            GlobalTransform::from_translation(middle),
            InheritedVisibility::VISIBLE,
            Aabb::from_min_max(Vec3::splat(-0.4), Vec3::splat(0.4)),
            CellMember(shown),
            ChildOf(body),
        ));
        let mesh = mesh.id();
        world.resource_mut::<BodyRoots>().0.insert(CHARACTER, body);
        Stage {
            app,
            mesh,
            own,
            other,
        }
    }

    /// The camera looks at the doorway, or away from it.
    fn look(&mut self, at_doorway: bool) {
        let eye = game_to_bevy() * Vec3::X * -3.0;
        let target = if at_doorway { Vec3::ZERO } else { eye * 2.0 };
        let camera = Transform::from_translation(eye).looking_at(target, Vec3::Y);
        let clip_from_view = PerspectiveProjection::default().get_clip_from_view();
        let clip_from_world = clip_from_view * camera.to_matrix().inverse();
        let other = self.other;
        let view = View::of(
            &[doorway(CellId(2))],
            None,
            (eye, eye),
            &clip_from_world,
            |_| Some(other),
        );
        self.app.insert_resource(view);
    }

    /// A camera that is so near to the character's eye fades the body.
    fn fade(&mut self, near: Option<f32>) {
        let near = near.map(|near| (CHARACTER, near));
        self.app.insert_resource(OwnNear(near));
    }

    /// Draws some frames. Returns whether the mesh is cut at the doorway in the last one, and the
    /// alpha that it is drawn with.
    fn draw(&mut self) -> Result<(bool, f32), String> {
        for _ in 0..4 {
            self.app.update();
        }
        let drawn = self.drawn()?;
        let materials = self.app.world().resource::<Assets<OdysseyMaterial>>();
        let drawn = materials.get(&drawn).ok_or("the material is gone")?;
        Ok((drawn.doorway.is_some(), drawn.tint().w))
    }

    fn drawn(&self) -> Result<Handle<OdysseyMaterial>, String> {
        let material = (self.app.world()).get::<MeshMaterial3d<OdysseyMaterial>>(self.mesh);
        Ok(material.ok_or("the mesh is gone")?.0.clone())
    }
}

/// The body of the player's character fades while the camera is close to it, also at a doorway. It
/// is whole again afterwards, there and away from the doorway.
fn fade_at_a_doorway() -> Result<String, String> {
    let mut stage = Stage::new();
    stage.look(true);
    let before = stage.draw()?;
    stage.fade(Some(1.0));
    let faded = stage.draw()?;
    stage.fade(None);
    let after = stage.draw()?;
    stage.fade(Some(1.0));
    let again = stage.draw()?;
    stage.look(false);
    let away = stage.draw()?;
    stage.fade(None);
    let last = stage.draw()?;
    let has_own = stage.drawn()? == stage.own;
    let is_right = before == (true, 1.0)
        && faded.0
        && faded.1 < 0.5
        && after == (true, 1.0)
        && again == faded
        && away == (false, faded.1)
        && last == (false, 1.0)
        && has_own;
    check(
        is_right,
        format!(
            "at the doorway {before:?}, faded {faded:?}, whole {after:?}, faded again {again:?}, \
             away from it {away:?}, whole {last:?}, with its own material {has_own}"
        ),
    )
}

/// A material that changes while nobody looks at the doorway looks the same way there later.
fn change_while_nobody_looks() -> Result<String, String> {
    let mut stage = Stage::new();
    stage.look(true);
    let before = stage.draw()?;
    stage.look(false);
    stage.draw()?;
    let world = stage.app.world_mut();
    let mut materials = world.resource_mut::<Assets<OdysseyMaterial>>();
    if let Some(mut own) = materials.get_mut(&stage.own) {
        own.set_tint(Vec4::new(1.0, 1.0, 1.0, 0.5));
    }
    stage.draw()?;
    stage.look(true);
    let after = stage.draw()?;
    check(
        before == (true, 1.0) && after == (true, 0.5),
        format!("before {before:?}, after the change {after:?}"),
    )
}

/// The renderer sees a new material only when the player looks at the doorway or away from it.
fn nothing_changes_in_between() -> Result<String, String> {
    let mut stage = Stage::new();
    let mut swaps = Vec::new();
    for at_doorway in [false, true, false, true] {
        stage.look(at_doorway);
        stage.draw()?;
        let world = stage.app.world_mut();
        swaps.push(std::mem::take(&mut world.resource_mut::<Swaps>().0));
        let view = world.resource::<View>();
        if view.is_empty() == at_doorway || !view.placed.contains_key(&stage.other) {
            return Err("the other cell is not where the doorway leads".into());
        }
    }
    check(
        swaps == [1, 1, 1, 1],
        format!("new materials in four frames each {swaps:?}"),
    )
}

/// The door in front of the other cell waits for each mesh behind it, also for one that is a part
/// of a model and does not name its cell itself.
fn door_waits_for_all_meshes() -> Result<String, String> {
    let mut stage = Stage::new();
    let other = stage.other;
    let cell = CellId(2);
    let world = stage.app.world_mut();
    world.init_resource::<ready::Ready>();
    world.init_resource::<DoorwayPairs>();
    world.init_resource::<Shapes>();
    let mut scenes = world.resource_mut::<ActiveScenes>();
    let entry = scenes.entry_mut(other).ok_or("the other cell is gone")?;
    entry.sim_cell = Some(cell);
    entry.state = CellRenderState::ResidentHidden;
    world.insert_resource(SeenDoorways(vec![doorway(cell)]));
    let mut pairs = Vec::new();
    let glass = crate::fx_looks::probes::opaque().as_surface(Surface::Additive);
    let mut materials = world.resource_mut::<Assets<OdysseyMaterial>>();
    let [wall, glass] = [crate::fx_looks::probes::opaque(), glass].map(|made| materials.add(made));
    let mesh = Mesh::new(
        bevy::mesh::PrimitiveTopology::TriangleList,
        bevy::asset::RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, vec![[0.0f32; 3]; 3]);
    let mesh = world.resource_mut::<Assets<Mesh>>().add(mesh);
    let root = world.spawn(CellSceneRoot(other)).id();
    let wall = (
        Mesh3d(mesh.clone()),
        MeshMaterial3d(wall),
        CellMember(other),
        ChildOf(root),
    );
    world.spawn(wall);
    for glass in [
        None,
        Some((Mesh3d(mesh), MeshMaterial3d(glass), ChildOf(root))),
    ] {
        if let Some(glass) = glass {
            world.spawn(glass);
        }
        world.insert_resource(ready::Ready::default());
        world
            .run_system_cached(ready::read)
            .map_err(|error| error.to_string())?;
        pairs.push(world.resource::<DoorwayPairs>().now.len());
    }
    check(
        pairs[0] > 0 && pairs[1] > pairs[0],
        format!(
            "the door waits for {} pairs, and for {} with the glass",
            pairs[0], pairs[1]
        ),
    )
}

pub fn probes() -> Checks {
    vec![
        (
            "the door waits for all meshes behind it",
            door_waits_for_all_meshes(),
        ),
        ("a body fades at a doorway", fade_at_a_doorway()),
        (
            "a material changes while nobody looks",
            change_while_nobody_looks(),
        ),
        (
            "the renderer sees few new materials",
            nothing_changes_in_between(),
        ),
    ]
}
