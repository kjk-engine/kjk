//! Shadow meshes that are made off the frame.
//!
//! To join the meshes of a dressed character for its shadow takes several
//! milliseconds for each of its detail levels. A character that came in
//! portions (`kjk_game::arrival`) has it done on another thread after it was
//! spawned. One frame then takes over one shadow mesh at most. Until all of
//! them are there, each mesh of the character casts its shadow itself, so the
//! shadow looks the same from the first frame on.

use std::collections::VecDeque;
use std::ops::Deref;
use std::sync::Arc;

use asset_odyssey::model::ModelIr;
use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on, poll_once};
use kjk_game::remade::Remade;
use kjk_game::scene::PrimaryScene;

use super::{Drawn, Group, shadow_mesh, shelf_key, stand_in};

/// A model that a thread may keep, drawn with the meshes it was read with.
pub(crate) enum KeptModel {
    /// A model of the character itself.
    Own(Arc<ModelIr>),
    /// A detail level of its dressed body.
    Level(Arc<Remade>, usize),
}

impl Deref for KeptModel {
    type Target = ModelIr;

    fn deref(&self) -> &ModelIr {
        match self {
            KeptModel::Own(ir) => ir,
            KeptModel::Level(body, level) => &body.levels[*level].ir,
        }
    }
}

/// A shadow mesh that the thread made, its key among the shared ones, and the
/// nodes that it and those before it name. A group that cannot be joined has
/// no mesh.
struct Joined {
    group: Group,
    key: [u8; 32],
    mesh: Option<Mesh>,
    palette: Vec<usize>,
}

/// On the root of a character while its shadow meshes are made.
#[derive(Component)]
pub(super) struct Joining {
    nodes: Vec<Entity>,
    /// The groups that have their shadow mesh, and the nodes they name.
    done: Vec<(Group, Handle<Mesh>)>,
    palette: Vec<usize>,
    task: Option<Task<VecDeque<Joined>>>,
    /// What the thread made and no frame took over yet.
    made: VecDeque<Joined>,
}

impl Joining {
    /// Starts to join `groups` of `models`. The shadow meshes of `done` are
    /// there already, and they name the nodes `palette`.
    pub(super) fn start(
        nodes: &[Entity],
        models: Vec<KeptModel>,
        groups: VecDeque<Group>,
        (done, palette): (Vec<(Group, Handle<Mesh>)>, Vec<usize>),
    ) -> Self {
        let mut named = palette.clone();
        let task = AsyncComputeTaskPool::get().spawn(async move {
            (groups.into_iter())
                .map(|group| {
                    let drawn = Drawn::whole(&models[group.model]);
                    let key = shelf_key(drawn, &group, &named);
                    let mesh = shadow_mesh(drawn.meshes, &group, &mut named);
                    Joined {
                        group,
                        key,
                        mesh,
                        palette: named.clone(),
                    }
                })
                .collect()
        });
        Self {
            nodes: nodes.to_vec(),
            done,
            palette,
            task: Some(task),
            made: VecDeque::new(),
        }
    }
}

/// Takes over the shadow meshes that the threads made, one in each frame, and
/// gives a character its own once all of them are there.
pub(super) fn take_over(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut bodies: Query<(Entity, &mut Joining)>,
    primary: PrimaryScene,
) {
    let mut free = true;
    for (root, mut joining) in &mut bodies {
        let joining = &mut *joining;
        if let Some(task) = joining.task.take_if(|task| task.is_finished())
            && let Some(made) = block_on(poll_once(task))
        {
            joining.made = made;
        }
        if joining.task.is_some() {
            continue;
        }
        let shelf = primary.get().map(|scene| &scene.images.body_shadows);
        while let Some(next) = joining.made.pop_front() {
            let found = shelf.and_then(|shelf| shelf.find(&next.key, &mut *meshes));
            let mesh = match (found, next.mesh) {
                (Some((mesh, _)), _) => mesh,
                (None, None) => continue,
                (None, mesh) if !free => {
                    joining.made.push_front(Joined { mesh, ..next });
                    break;
                }
                (None, Some(mesh)) => {
                    free = false;
                    let mesh = meshes.add(mesh);
                    if let Some(shelf) = shelf {
                        let fact = (mesh.id(), next.palette.clone());
                        shelf.remember(next.key, fact, &mut *meshes);
                    }
                    mesh
                }
            };
            joining.palette = next.palette;
            joining.done.push((next.group, mesh));
        }
        if !joining.made.is_empty() {
            continue;
        }
        let done = std::mem::take(&mut joining.done);
        stand_in(
            &mut commands,
            root,
            (&joining.nodes, &joining.palette),
            done,
        );
        commands.entity(root).remove::<Joining>();
    }
}
