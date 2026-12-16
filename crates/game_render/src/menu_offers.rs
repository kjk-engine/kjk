//! What the area being drawn lets the graphics menu say: whether it has
//! water that Modern Water draws, and whether Volumetrics at Ultra draws
//! something there that High does not (a fog grid). The menus belong to
//! `display`; these facts come from rendering, so rendering writes them.

use bevy::prelude::*;
use kjk_game::ui_view::Ui;

pub(crate) struct MenuOffersPlugin;

impl Plugin for MenuOffersPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (area_has, ultra_volumetrics));
    }
}

/// Whether the area being played has water that Modern Water draws and
/// grass, for the graphics menu's descriptions. Nothing outside an area.
/// It is looked at only while a screen is open, as nothing else reads it.
fn area_has(
    ui: Option<ResMut<Ui>>,
    scene: Option<Res<kjk_game::scene::SceneContent>>,
    materials: Option<Res<crate::spawn::AnimatedMaterials>>,
) {
    let Some(mut ui) = ui.filter(|ui| ui.stack.is_open()) else {
        return;
    };
    let has = scene.map(|scene| ui::vm::AreaHas {
        water: materials.is_some_and(|materials| materials.has_modern_water()),
        grass: scene
            .0
            .grass
            .as_ref()
            .is_some_and(|grass| !grass.patches.is_empty()),
    });
    if ui.vm.area_has != has {
        ui.vm.area_has = has;
    }
}

/// Volumetrics at Ultra, where the card traces rays and it also draws
/// something High does not: in an area with a fog grid.
fn ultra_volumetrics(
    ui: Option<ResMut<Ui>>,
    rays: Option<Res<kjk_game::render_options::RayQueries>>,
    fog_grid: Option<Res<crate::fog_grid::FogGridArea>>,
) {
    let Some(mut ui) = ui else {
        return;
    };
    let ultra = rays.is_some_and(|rays| rays.available);
    let ultra_air = ultra && fog_grid.is_some_and(|grid| grid.tuning().is_some());
    if ui.vm.ultra_volumetrics != ultra_air {
        ui.vm.ultra_volumetrics = ultra_air;
    }
}
