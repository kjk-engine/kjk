//! The placeables and creatures that come into play (`made`), as the
//! rendering hub draws them: a mine's dome lit and culled
//! (`OdysseyMaterial::mine_dome`).

use bevy::prelude::*;

use crate::material::OdysseyMaterial;
use kjk_game::made::MineDomes;

/// Draws the mines that come into play.
pub struct MadeViewPlugin;

impl Plugin for MadeViewPlugin {
    fn build(&self, app: &mut App) {
        // A mine's dome tinted once its meshes stand, as a body going is
        // faded and a stealthed character's look is drawn (`play_view`).
        app.add_systems(
            PostUpdate,
            light_mines
                .run_if(resource_exists::<kjk_game::play_view::View>)
                .in_set(kjk_game::view_material::MaterialsSwapped)
                .after(kjk_game::play_view::Drawn)
                .after(kjk_game::dismemberment::Severed),
        );
    }
}

/// Makes each newly drawn mine's self-lit meshes (the two shells of its
/// dome) lit and culled (`OdysseyMaterial::mine_dome`). A mine is kept in
/// the list until its meshes are there.
fn light_mines(
    mut domes: ResMut<MineDomes>,
    children: Query<&Children>,
    meshes: Query<&MeshMaterial3d<OdysseyMaterial>>,
    mut materials: ResMut<Assets<OdysseyMaterial>>,
) {
    domes.0.retain(|&root| {
        let mut found = false;
        for entity in children.iter_descendants(root) {
            let Ok(handle) = meshes.get(entity) else {
                continue;
            };
            found = true;
            if let Some(mut material) = materials.get_mut(&handle.0)
                && material.params.self_illum.truncate() != Vec3::ZERO
            {
                material.mine_dome();
            }
        }
        !found
    });
}
