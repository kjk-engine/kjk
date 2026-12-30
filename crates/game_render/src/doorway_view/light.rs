//! The light of the cell behind a doorway.
//!
//! The shown cell is lit by lists that hold for the whole picture, such as
//! `AREA_LIGHTS`. The cell behind a doorway has lists of its own (`Lit`),
//! which only the copies of its materials bind. All places in them count
//! from the middle of that cell and along its axes, so nothing in them
//! changes when the two cells move against each other.
//!
//! The lists have the lamps near the opening, the light probes of the doors
//! and placeables, the fitted lights, the shores of the water, and the star
//! behind the windows of a ship. The star is that of the shown cell when both
//! cells are at the same place in space. Otherwise `space_view` says which one
//! it is (`SkyBehind`). The lists have no shadows of people, because
//! those belong to whoever draws the people. No rays are traced there.

use bevy::ecs::system::SystemParam;
use bevy::math::Affine3A;
use bevy::prelude::*;
use bevy::render::storage::ShaderBuffer;

use kjk_game::exterior_sun::{ExteriorSun, RoomsOfScene, is_sun, shining_at_rest};
use kjk_game::lights::{AreaLights, GpuLight, LightList, MAX_LIGHTS};
use kjk_game::scene::{
    CellAreaData, CellMember, CellSceneEntry, PrimaryScene, RenderCell, SceneLights,
};
use kjk_game::shader_data::{buffer_of, set};
use kjk_game::shadows::{BoxList, SUN_RADIUS, ShadowList};
use kjk_game::ship_rooms::Shutters;
use kjk_game::space_bodies::SpaceSky;
use kjk_game::viewer::LoadedScene;
use kjk_game::water_sdf::WaterSdfParams;

use crate::fitted_lights::Prebuilt;
use crate::material::CellLight;

/// The cosine of the angle by which the star moves before the windows of a
/// ship are worked out again.
const SAME_WAY: f32 = 0.999_99;

/// The lists of a cell, and what is in those that can change.
pub(super) struct Lit {
    pub light: CellLight,
    list: Box<LightList>,
    /// The way to the star that shines through its windows.
    pub star: Option<Vec3>,
}

/// What decides about the light of the other cell besides its own scene.
#[derive(SystemParam)]
pub(super) struct Surroundings<'w, 's> {
    shown: PrimaryScene<'w>,
    lights: Option<Res<'w, SceneLights>>,
    sky: Option<Res<'w, SpaceSky>>,
    area: Res<'w, AreaLights>,
    shutters: Query<'w, 's, (&'static CellMember, &'static Visibility), With<Shutters>>,
}

impl Surroundings<'_, '_> {
    /// The light of the cell `entry`, whose lists are `had` if it had some.
    /// `at` is the place in the drawn world whose lamps matter most.
    pub fn light(
        &self,
        had: Option<Lit>,
        (entry, area): (&CellSceneEntry, &CellAreaData),
        (own_from_world, at): (Affine3A, Vec3),
        (buffers, images): (&mut Assets<ShaderBuffer>, &mut Assets<Image>),
    ) -> Lit {
        let scene = &*entry.scene;
        let star = self.star(entry, &own_from_world);
        let mut all = area.lights.clone();
        if let Some(star) = &star {
            for light in all.iter_mut().filter(|light| is_far(light)) {
                light.position_radius = star.position_radius;
                light.color_multiplier = star.color_multiplier;
            }
        }
        let near = own_from_world.transform_point3(at);
        let list = Box::new(self.list(area, &all, near));
        let star = star
            .filter(is_sun)
            .map(|star| star.position_radius.truncate().normalize_or_zero())
            .filter(|_| self.has_open_windows(entry.cell));
        let Some(mut lit) = had else {
            return Lit {
                light: lists(scene, area, &all, (&list, star), (buffers, images)),
                list,
                star,
            };
        };
        if *lit.list != *list {
            if let Some(mut buffer) = buffers.get_mut(&lit.light.lights) {
                set(&mut buffer, &*list);
            }
            lit.list = list;
        }
        let is_same = match (lit.star, star) {
            (Some(had), Some(star)) => had.dot(star) >= SAME_WAY,
            (had, star) => had.is_none() && star.is_none(),
        };
        if !is_same {
            if let Some(mut buffer) = buffers.get_mut(&lit.light.exterior_sun) {
                set(&mut buffer, &shining(scene, star));
            }
            lit.star = star;
        }
        lit
    }

    /// Whether `scene` has the sky of the shown cell around it. The rooms of
    /// two docked ships are at the same place in space, and so are the rooms
    /// of a ship and the space around it.
    pub fn has_sky_of_shown(&self, scene: &LoadedScene) -> bool {
        let is_ship = || self.shown.get().is_some_and(|shown| shown.windowed);
        let is_space = || self.sky.as_ref().is_some_and(|sky| sky.is_space);
        scene.windowed && (is_ship() || is_space())
    }

    /// The star around the rooms of the ship `entry`, as that cell has it. It
    /// is a light without any strength at a place without a star.
    fn star(&self, entry: &CellSceneEntry, own_from_world: &Affine3A) -> Option<GpuLight> {
        let star = if self.has_sky_of_shown(&entry.scene) {
            let mut lights = self.lights.iter().flat_map(|lights| &lights.all);
            *lights.find(|light| is_far(light))?
        } else {
            let mut behind = self.sky.iter().flat_map(|sky| &sky.behind);
            behind.find(|behind| behind.cell == entry.cell)?.light
        };
        let way = own_from_world.transform_vector3(star.position_radius.truncate());
        Some(GpuLight {
            position_radius: way.extend(star.position_radius.w),
            ..star
        })
    }

    /// Whether the shutters of the ship with the rooms `cell` are open
    /// (`ship_inside`).
    fn has_open_windows(&self, cell: RenderCell) -> bool {
        let mut own = self.shutters.iter().filter(|(member, _)| member.0 == cell);
        own.all(|(_, visibility)| *visibility == Visibility::Hidden)
    }

    /// The lights of a cell that the shader has: its suns, and then those
    /// that reach furthest to `near` (`spawn::pick_lights`).
    fn list(&self, area: &CellAreaData, all: &[GpuLight], near: Vec3) -> LightList {
        let left = |light: &GpuLight| {
            light.position_radius.truncate().distance(near) - light.position_radius.w
        };
        let mut order: Vec<usize> = (0..all.len()).collect();
        order.sort_by(|a, b| {
            let (a, b) = (&all[*a], &all[*b]);
            (is_far(b).cmp(&is_far(a))).then(left(a).total_cmp(&left(b)))
        });
        let mut list = LightList::of(order.iter().take(MAX_LIGHTS).map(|&index| {
            let mut light = all[index];
            let room = area.light_rooms.get(index).copied().flatten();
            if let Some(room) = room.filter(|_| light.position_radius.w < SUN_RADIUS) {
                light.unseen = area.culling.fight.unseen(room);
            }
            light
        }));
        // The settings of the player hold for both cells.
        list.enhanced = self.area.0.enhanced;
        list.visual_scales = self.area.0.visual_scales;
        list.sun_color.w = self.area.0.sun_color.w;
        list
    }
}

/// Whether `light` is a sun, also one that does not shine now.
fn is_far(light: &GpuLight) -> bool {
    light.kind.x == 0 && light.position_radius.w >= SUN_RADIUS
}

/// The windows of the rooms in `scene` for a star along `star`.
fn shining(scene: &LoadedScene, star: Option<Vec3>) -> ExteriorSun {
    let rooms = scene.builds.get::<RoomsOfScene>().zip(star);
    rooms.map_or_else(ExteriorSun::default, |(rooms, star)| {
        shining_at_rest(&rooms.0, star)
    })
}

/// Makes the lists of a cell.
fn lists(
    scene: &LoadedScene,
    area: &CellAreaData,
    all: &[GpuLight],
    (list, star): (&LightList, Option<Vec3>),
    (buffers, images): (&mut Assets<ShaderBuffer>, &mut Assets<Image>),
) -> CellLight {
    let lamps = &list.lights[..(list.count as usize).min(MAX_LIGHTS)];
    let probes = kjk_game::light_probes::at_rest(scene, &area.culling, (all, lamps));
    let wants_fitted =
        scene.lit && kjk_game::light_mode::wanted_in_rt_mode(scene.lighting_mode, scene.baked);
    let fitted = scene
        .builds
        .get::<Prebuilt>()
        .filter(|_| wants_fitted)
        .map_or_else(crate::fitted_lights::empty_grid, |made| made.grid.clone());
    let (image, water) = match &scene.water_sdf {
        Some((image, params)) if params.info.y > 0.5 => (image.clone(), *params),
        _ => (
            kjk_game::water_sdf::build_fallback_sdf_image(),
            WaterSdfParams::default(),
        ),
    };
    CellLight {
        lights: buffers.add(buffer_of(list)),
        shadows: buffers.add(buffer_of(&ShadowList::default())),
        boxes: buffers.add(buffer_of(&BoxList::default())),
        probes: buffers.add(buffer_of(&*probes.unwrap_or_else(Default::default))),
        fitted: buffers.add(ShaderBuffer::new(fitted, default())),
        exterior_sun: buffers.add(buffer_of(&shining(scene, star))),
        water_sdf: images.add(image),
        water_sdf_params: buffers.add(buffer_of(&water)),
    }
}
