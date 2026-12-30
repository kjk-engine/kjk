//! Gets both cells at a doorway ready before anybody looks through it.
//!
//! A surface that is cut at an opening has pipelines of its own, and so has
//! a surface in the cell behind it. They are compiled while the door in
//! front of the other cell is still shut (`doors`). When the player goes
//! through the doorway, the two cells change their parts. The pipelines for
//! that picture are compiled as well, in the background.
//!
//! This module reads which pipelines the meshes of the two cells need. The
//! warm-up compiles them (`warmup::warm_doorways`).

use std::collections::{BTreeMap, BTreeSet};

use bevy::platform::collections::HashSet;
use bevy::prelude::*;

use kjk_game::doorways::SeenDoorways;
use kjk_game::scene::{ActiveScenes, CellMember, RenderCell};

use super::Livers;
use crate::material::{CellLight, OdysseyMaterial, ThroughDoorway};
use crate::mesh_shapes::Shapes;
use crate::motion_proxy::MotionProxy;
use crate::warmup::{DoorwayPairs, StandIn, own_lines, shape_line};

/// So many meshes are read in a frame.
const READ_A_FRAME: usize = 64;

/// The part of a cell at a doorway.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Side {
    /// It is the shown cell.
    Shown,
    Behind,
}

/// What is known of the meshes of a cell.
#[derive(Default)]
struct Meshes {
    /// Those that are not read yet.
    left: Vec<Entity>,
    /// The materials that were read, each with the shape of the mesh.
    known: HashSet<(AssetId<OdysseyMaterial>, String)>,
    pairs: BTreeSet<String>,
}

#[derive(Resource, Default)]
pub(super) struct Ready {
    cells: BTreeMap<(RenderCell, Side), Meshes>,
    /// The shown cell, and those behind its doorways.
    at_doorways: Option<(RenderCell, BTreeSet<RenderCell>)>,
}

impl Ready {
    /// Whether everything that the picture needs with `cell` behind a
    /// doorway is compiled.
    pub fn is_ready(&self, cell: RenderCell, pairs: &DoorwayPairs) -> bool {
        let Some((shown, _)) = self.at_doorways else {
            return false;
        };
        let is_read = |key| (self.cells.get(&key)).is_some_and(|meshes| meshes.left.is_empty());
        is_read((shown, Side::Shown)) && is_read((cell, Side::Behind)) && pairs.are_compiled
    }

    fn pairs_of(&self, keys: &[(RenderCell, Side)]) -> BTreeSet<String> {
        let meshes = keys.iter().filter_map(|key| self.cells.get(key));
        meshes.flat_map(|meshes| &meshes.pairs).cloned().collect()
    }
}

/// The meshes of the scenes that can be cut.
type CutMeshes = (
    With<Mesh3d>,
    With<MeshMaterial3d<OdysseyMaterial>>,
    Without<MotionProxy>,
    Without<StandIn>,
);

/// Reads the meshes of the cells at the doorways, some in each frame.
#[allow(clippy::type_complexity)]
pub(super) fn read(
    (doorways, scenes): (Res<SeenDoorways>, Option<Res<ActiveScenes>>),
    (mut ready, mut pairs): (ResMut<Ready>, ResMut<DoorwayPairs>),
    (members, livers): (Query<(Entity, Option<&CellMember>), CutMeshes>, Livers),
    drawn: Query<(&Mesh3d, &MeshMaterial3d<OdysseyMaterial>)>,
    (meshes, materials, shapes): (
        Res<Assets<Mesh>>,
        Res<Assets<OdysseyMaterial>>,
        Option<Res<Shapes>>,
    ),
) {
    let ready = &mut *ready;
    if doorways.0.is_empty() && ready.cells.is_empty() {
        return;
    }
    let (Some(scenes), Some(shapes)) = (scenes, shapes) else {
        return;
    };
    ready.cells.retain(|(cell, _), _| scenes.contains(*cell));
    let others: BTreeSet<RenderCell> = (doorways.0.iter())
        .filter_map(|doorway| scenes.hidden_of(doorway.cell))
        .collect();
    let at_doorways = (scenes.primary_cell())
        .filter(|_| !others.is_empty())
        .map(|shown| (shown, others));
    let mut is_new = ready.at_doorways != at_doorways;
    ready.at_doorways = at_doorways;
    let Some((shown, others)) = &ready.at_doorways else {
        if is_new {
            *pairs = DoorwayPairs::default();
        }
        return;
    };
    let with = |side: Side| others.iter().map(move |cell| (*cell, side));
    let now: Vec<_> = (with(Side::Behind).chain([(*shown, Side::Shown)])).collect();
    let later: Vec<_> = ([(*shown, Side::Behind)].into_iter())
        .chain(with(Side::Shown))
        .collect();
    let mut left = READ_A_FRAME;
    for key in now.iter().chain(&later) {
        let (cell, side) = *key;
        let own = ready.cells.entry(*key).or_insert_with(|| {
            is_new = true;
            // Some parts of a model do not name their cell themselves.
            let own = members.iter().filter(|(mesh, member)| {
                let named = member.map(|member| member.0);
                named.or_else(|| livers.cell_of(*mesh)) == Some(cell)
            });
            Meshes {
                left: own.map(|(mesh, _)| mesh).collect(),
                ..Meshes::default()
            }
        });
        while left > 0
            && let Some(entity) = own.left.pop()
        {
            left -= 1;
            is_new = true;
            let Ok((mesh, material)) = drawn.get(entity) else {
                continue;
            };
            let Some((shape, _)) = shape_line((&meshes, &shapes), &mesh.0) else {
                continue;
            };
            let Some(original) = materials.get(&material.0) else {
                continue;
            };
            if own.known.insert((material.0.id(), shape.clone())) {
                let doorway = ThroughDoorway {
                    cut: Handle::default(),
                    own: (side == Side::Behind).then(CellLight::default),
                };
                (own.pairs).extend(own_lines(&original.through(doorway, None), &shape));
            }
        }
    }
    if is_new {
        pairs.now = ready.pairs_of(&now);
        pairs.later = ready.pairs_of(&later);
    }
}
