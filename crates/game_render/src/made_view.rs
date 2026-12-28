//! The placeables and creatures that come into play (`made`), as the
//! rendering hub draws them: a mine's dome lit and culled
//! (`OdysseyMaterial::mine_dome`).

use bevy::prelude::*;

use crate::material::OdysseyMaterial;
use kjk_game::made::MineDomes;

/// Marks a mine's legacy 2003 dome shell mesh so it can be hidden under
/// Enhanced lighting while keeping the physical mine hardware visible.
#[derive(Component)]
struct MineDomeShell;

/// Draws the mines that come into play.
pub struct MadeViewPlugin;

impl Plugin for MadeViewPlugin {
    fn build(&self, app: &mut App) {
        // A mine's dome tinted once its meshes stand, as a body going is
        // faded and a stealthed character's look is drawn (`play_view`).
        app.add_systems(
            PostUpdate,
            (light_mines, sync_mine_domes)
                .chain()
                .run_if(resource_exists::<kjk_game::play_view::View>)
                .after(kjk_game::play_view::Drawn)
                .after(kjk_game::dismemberment::Severed),
        );
    }
}

/// Makes each newly drawn mine's self-lit meshes (the two shells of its
/// dome) lit and culled (`OdysseyMaterial::mine_dome`) and tags them so
/// Enhanced lighting can hide the legacy domes. A mine is kept in the list
/// until its meshes are there.
fn light_mines(
    mut domes: ResMut<MineDomes>,
    children: Query<&Children>,
    meshes: Query<&MeshMaterial3d<OdysseyMaterial>>,
    mut materials: ResMut<Assets<OdysseyMaterial>>,
    mut commands: Commands,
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
                commands.entity(entity).insert(MineDomeShell);
            }
        }
        !found
    });
}

/// Hides KOTOR's legacy dome shells under Enhanced lighting so only the
/// grounded physical mine and subtle floor indicator show, while keeping
/// Classic lighting unchanged.
fn sync_mine_domes(
    lighting: Option<Res<kjk_game::rolloff::LightingMode>>,
    mut shells: Query<&mut Visibility, With<MineDomeShell>>,
) {
    let want = if lighting.is_some_and(|l| l.enhanced()) {
        Visibility::Hidden
    } else {
        Visibility::Inherited
    };
    for mut vis in &mut shells {
        vis.set_if_neq(want);
    }
}
