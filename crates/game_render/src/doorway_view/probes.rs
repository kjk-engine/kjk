//! Checks of the copies that the meshes at a doorway are drawn with.

use bevy::camera::CameraProjection;

use kjk_game::camera_tune::{BodyFadePlugin, OwnNear};
use kjk_game::cast::BodyRoots;
use kjk_game::lights::{AreaLights, GpuLight};
use kjk_game::probe_kit::{Checks, check};
use kjk_game::scene::{CellAreaData, CellRenderState, Culling, SceneLights, game_to_bevy};
use kjk_game::ship_rooms::Shutters;
use kjk_game::space_bodies::{SkyBehind, SpaceSky};
use kjk_game::surface::Surface;
use kjk_game::view_material::ViewMaterial;
use kjk_game::viewer_ja::level_scene;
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
    shown: RenderCell,
    /// The cells behind the doorways.
    others: Vec<RenderCell>,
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

/// How far each of two doorways is from the origin, in metres.
const BESIDE_M: f32 = 1.5;

/// Two doorways next to each other in one wall.
fn doorways() -> [SeenDoorway; 2] {
    [(7, CellId(2), -BESIDE_M), (8, CellId(3), BESIDE_M)].map(|(portal, cell, y)| SeenDoorway {
        portal,
        at: Affine3A::from_translation(Vec3::Y * y),
        ..doorway(cell)
    })
}

/// What a cell without a room has.
fn area() -> CellAreaData {
    CellAreaData {
        culling: Culling::default(),
        lights: Vec::new(),
        light_rooms: Vec::new(),
        room_surfaces: default(),
        static_handles: Vec::new(),
        textures: BTreeMap::new(),
        area_maps_bytes: 0,
        blades_count: 0,
        warmup_module: None,
        fog_color: [0.0; 3],
        view_far: 0.0,
        grass_spawned_enhanced: None,
        scene_fx_spawned: false,
        scene_facts: None,
        spawn_timing_facts: None,
        uv_scrolling_count: 0,
        flipbooks_count: 0,
        cutout_mips_facts: None,
    }
}

impl Stage {
    fn new() -> Stage {
        Self::of_ships([false; 2])
    }

    /// Whether the shown cell and the one behind the doorway are the rooms of ships.
    fn of_ships([shown, other]: [bool; 2]) -> Stage {
        Self::of_cells(shown, &[other])
    }

    /// Whether the shown cell and each one behind a doorway are the rooms of ships.
    fn of_cells(is_ship: bool, behind: &[bool]) -> Stage {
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
        let shown = scenes.allocate_cell(None);
        // Its first model is a box of the stars.
        let stars = asset_ja::sky::model("ship", default(), 100.0);
        let here = LoadedScene {
            windowed: is_ship,
            ..level_scene(
                "ship".into(),
                stars,
                None,
                Vec::new(),
                default(),
                None,
                Vec::new(),
            )
        };
        scenes.replace_primary(shown, None, None, Box::new(here), [0; 3]);
        let mut others = Vec::new();
        for windowed in behind {
            let cell = scenes.allocate_cell(None);
            let there = LoadedScene {
                windowed: *windowed,
                ..default()
            };
            scenes.mount_hidden(cell, None, Box::new(there), [0; 3]);
            others.push(cell);
        }
        for cell in others.iter().copied().chain([shown]) {
            if let Some(entry) = scenes.entry_mut(cell) {
                entry.area_data = Some(area());
            }
        }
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
            shown,
            others,
        }
    }

    /// The camera looks at the doorway, or away from it.
    fn look(&mut self, at_doorway: bool) {
        self.look_from(-3.0, at_doorway);
    }

    /// The same for a camera that is `x` metres behind the opening. The character stays in front
    /// of it.
    fn look_from(&mut self, x: f32, at_doorway: bool) {
        self.look_through(&[doorway(CellId(2))], x, at_doorway);
    }

    /// The same for the doorways `all`. Each one leads into the cell with its number in `others`.
    fn look_through(&mut self, all: &[SeenDoorway], x: f32, at_doorway: bool) {
        let eye = game_to_bevy() * Vec3::X * x;
        let character = game_to_bevy() * Vec3::X * -3.0;
        let target = if at_doorway { Vec3::ZERO } else { eye * 2.0 };
        let camera = Transform::from_translation(eye).looking_at(target, Vec3::Y);
        let clip_from_view = PerspectiveProjection::default().get_clip_from_view();
        let clip_from_world = clip_from_view * camera.to_matrix().inverse();
        let view = View::of(all, None, (eye, character), &clip_from_world, |seen| {
            let nth = all
                .iter()
                .position(|doorway| doorway.portal == seen.portal)?;
            self.others.get(nth).copied()
        });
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

    /// Something in the sky `sky`. Its shader reads the openings.
    fn add_to_sky(&mut self, sky: InSky) -> Entity {
        let world = self.app.world_mut();
        let made = (
            Mesh3d::default(),
            GlobalTransform::IDENTITY,
            InheritedVisibility::VISIBLE,
            CutsItself,
            sky,
        );
        world.spawn(made).id()
    }

    /// The box with the stars around the shown cell. It has a material of the usual kind.
    fn add_stars(&mut self) -> Entity {
        let world = self.app.world_mut();
        let made = (
            Mesh3d::default(),
            MeshMaterial3d(self.own.clone()),
            GlobalTransform::IDENTITY,
            InheritedVisibility::VISIBLE,
            CellMember(self.shown),
            // It is the first model of the scene.
            MeshTag { value: OWNER_TAG },
        );
        world.spawn(made).id()
    }

    /// Whether the camera sees `mesh` where the opening is and next to it. The mesh is the one of
    /// something in the sky `sky`.
    fn sees_sky(&self, (mesh, sky): (Entity, InSky)) -> Result<[bool; 2], String> {
        let to_opening = -self.app.world().resource::<View>().eye.normalize();
        self.sees_along(mesh, Some(sky), [to_opening, Vec3::Y])
    }

    /// Whether the camera sees `mesh` in each of the directions `ways`. The mesh is something in
    /// the sky `sky`, or the box with the stars.
    fn sees_along<const N: usize>(
        &self,
        mesh: Entity,
        sky: Option<InSky>,
        ways: [Vec3; N],
    ) -> Result<[bool; N], String> {
        let world = self.app.world();
        let (looks, view) = (world.resource::<Looks>(), world.resource::<View>());
        if looks.left_out.contains(&mesh) {
            return Ok([false; N]);
        }
        let of_box = || {
            let material = world.get::<MeshMaterial3d<OdysseyMaterial>>(mesh)?;
            let materials = world.resource::<Assets<OdysseyMaterial>>();
            Some(&materials.get(&material.0)?.doorway.as_ref()?.cut)
        };
        let buffer = match sky {
            Some(sky) => world.resource::<Cuts>().of_sky(sky),
            None => of_box(),
        };
        let Some(buffer) = buffer else {
            return Ok([true; N]);
        };
        let mut cuts = looks.cuts.values();
        let (_, cut) = cuts
            .find(|(known, _)| known == buffer)
            .ok_or("the buffer is of nobody")?;
        // Everything in the sky is so far away.
        const FAR_M: f32 = 30_000.0;
        Ok(ways.map(|way| cut.draws(view.eye, view.eye + way * FAR_M)))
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
        if view.is_empty() == at_doorway || !view.placed.contains_key(&stage.others[0]) {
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
    let other = stage.others[0];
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

/// What the player sees of the sky where the opening is and next to it. The camera looks at the
/// opening from the shown cell, then from the other cell, and then away from it.
type Seen = [[bool; 2]; 3];

fn skies_seen(windowed: [bool; 2]) -> Result<[Seen; 3], String> {
    let mut stage = Stage::of_ships(windowed);
    let skies = [InSky::Shown, InSky::Ship, InSky::Behind(stage.others[0])];
    let skies = skies.map(|sky| (stage.add_to_sky(sky), sky));
    let mut all = [Seen::default(); 3];
    for (nth, (x, at_doorway)) in [(-3.0, true), (3.0, true), (-3.0, false)]
        .into_iter()
        .enumerate()
    {
        stage.look_from(x, at_doorway);
        stage.draw()?;
        for (seen, sky) in all.iter_mut().zip(skies) {
            seen[nth] = stage.sees_sky(sky)?;
        }
    }
    Ok(all)
}

/// Two docked ships are at the same place in space. The sun, the planets and the far ships are seen
/// through the windows of both, wherever the camera is.
fn sky_around_two_ships() -> Result<String, String> {
    let [own, ships, _] = skies_seen([true; 2])?;
    check(
        [own, ships] == [[[true; 2]; 3]; 2],
        format!("seen through the opening and next to it: bodies {own:?}, far ships {ships:?}"),
    )
}

/// The area at the port of a station has a sky of its own. In the opening the player sees the sky of
/// the other cell, and next to it that of the cell in which the camera is. The far ships are those
/// around the cell of the camera.
fn sky_of_a_ship_at_a_port() -> Result<String, String> {
    let (whole, nothing) = ([true; 2], [false; 2]);
    let (only_there, only_beside) = ([true, false], [false, true]);
    let mut wrong = Vec::new();
    let all = [[true, false], [false, true]].map(|windowed| {
        let seen = skies_seen(windowed)?;
        let wanted = [
            [only_beside, only_there, whole],
            [only_beside, only_beside, whole],
            [only_there, only_beside, nothing],
        ];
        if seen != wanted {
            wrong.push(windowed);
        }
        Ok::<_, String>(seen)
    });
    let [from_ship, from_port] = all;
    let (from_ship, from_port) = (from_ship?, from_port?);
    check(
        wrong.is_empty(),
        format!(
            "seen through the opening and next to it: with the ship as the shown cell {from_ship:?}, with the area as the shown cell {from_port:?}"
        ),
    )
}

/// A ship is docked at a station and at another ship, and both openings are in the picture. The area
/// of the station has a sky of its own, so the sky of the ship ends at that opening. The other ship
/// is at the same place in space, so the same sky is seen through the second opening.
fn sky_of_a_ship_with_two_ports() -> Result<String, String> {
    let mut all = Vec::new();
    // The station is behind the first doorway, and then behind the second one.
    for (behind, wanted) in [
        ([false, true], [false, true, true]),
        ([true, false], [true, false, true]),
    ] {
        let mut stage = Stage::of_cells(true, &behind);
        let things = [
            (stage.add_to_sky(InSky::Shown), Some(InSky::Shown)),
            (stage.add_to_sky(InSky::Ship), Some(InSky::Ship)),
            (stage.add_stars(), None),
        ];
        stage.look_through(&doorways(), -6.0, true);
        stage.draw()?;
        let view = stage.app.world().resource::<View>();
        if view.in_picture.len() != 2 {
            return Err("the camera does not see both openings".into());
        }
        // To the middle of each opening, and between the two.
        let at = |y: f32| (game_to_bevy() * Vec3::Y * y - view.eye).normalize();
        let ways = [at(-BESIDE_M), at(BESIDE_M), at(0.0)];
        for (mesh, sky) in things {
            all.push((stage.sees_along(mesh, sky, ways)?, wanted));
        }
    }
    let seen: Vec<_> = all.iter().map(|(seen, _)| *seen).collect();
    check(
        all.iter().all(|(seen, wanted)| seen == wanted),
        format!(
            "seen through the first opening, through the second one and between them: bodies, far ships and stars with the station behind the first one {:?}, and behind the second one {:?}",
            &seen[..3],
            &seen[3..]
        ),
    )
}

/// The star shines through the windows of a ship behind a doorway while the shutters of that ship
/// are open. It is the star of the shown ship, or that of the sky around the ship at the port. The
/// shutters of the shown ship do not matter.
fn star_through_the_windows() -> Result<String, String> {
    let mut found = Vec::new();
    let to_star = Vec3::new(0.6, 0.0, 0.8);
    let light = GpuLight {
        position_radius: (to_star * 1e7).extend(1e9),
        color_multiplier: Vec4::ONE,
        ..default()
    };
    for is_ship in [true, false] {
        for (own, others) in [
            (Visibility::Hidden, Visibility::Hidden),
            (Visibility::Inherited, Visibility::Hidden),
            (Visibility::Hidden, Visibility::Inherited),
        ] {
            let mut stage = Stage::of_ships([is_ship, true]);
            let (shown, other) = (stage.shown, stage.others[0]);
            let world = stage.app.world_mut();
            world.spawn((CellMember(shown), Shutters, own));
            world.spawn((CellMember(other), Shutters, others));
            if is_ship {
                world.insert_resource(SceneLights {
                    all: vec![light],
                    ..default()
                });
            } else {
                let behind = SkyBehind {
                    cell: other,
                    bodies: Vec::new(),
                    star: None,
                    light,
                };
                world.insert_resource(SpaceSky {
                    behind: vec![behind],
                    ..default()
                });
            }
            stage.look(true);
            stage.draw()?;
            let looks = stage.app.world().resource::<Looks>();
            let lit = looks.lit.get(&other).ok_or("the other cell has no light")?;
            found.push(lit.star.is_some_and(|star| star.distance(to_star) < 1e-3));
        }
    }
    check(
        found == [true, true, false, true, true, false],
        format!(
            "the star shines into the ship while all shutters are open, only its own ones and only the other ones, first for somebody in a ship and then for somebody at the port: {found:?}"
        ),
    )
}

pub fn probes() -> Checks {
    vec![
        (
            "the star behind the windows of another ship",
            star_through_the_windows(),
        ),
        ("the sky around two docked ships", sky_around_two_ships()),
        ("the sky of a ship at a port", sky_of_a_ship_at_a_port()),
        (
            "the sky of a ship docked at a station and at another ship",
            sky_of_a_ship_with_two_ports(),
        ),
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
