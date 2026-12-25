//! KOTOR's shell pass (see `shell.wesl`; the ProgFX shells, read from the
//! K1 executable for behaviour: a character's skinned meshes drawn again,
//! each vertex pushed out along its normal, in a texture of their own,
//! blended as the texture says): here the duel mode's red warning shell
//! over a character whose swing cannot be blocked, added to what is behind
//! (`duel_view`).

use std::collections::BTreeMap;

use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::mesh::skinning::SkinnedMesh;
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError,
};
use bevy::render::storage::ShaderBuffer;
use bevy::shader::ShaderRef;
use sim::SimId;

use crate::material::OdysseyMaterial;
use kjk_game::cast::BodyRoots;

pub(crate) const SHADER: Handle<Shader> = crate::shaders::SHELL.handle();

/// How far a shell stands off its model (metres: KOTOR's 0.02).
pub const PUSH_M: f32 = 0.02;

#[derive(Clone, Copy, Debug, ShaderType)]
pub struct ShellParams {
    /// What the texture is multiplied by (alpha scales what is added).
    pub tint: Vec4,
    /// x: the push (metres); y: the texture's scroll.
    pub push: Vec4,
}

#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub struct ShellMaterial {
    #[uniform(0)]
    pub params: ShellParams,
    #[texture(1)]
    #[sampler(2)]
    pub texture: Option<Handle<Image>>,
    #[storage(3, read_only, visibility(vertex))]
    pub sway: Handle<ShaderBuffer>,
}

impl Material for ShellMaterial {
    fn vertex_shader() -> ShaderRef {
        ShaderRef::Handle(SHADER)
    }

    fn fragment_shader() -> ShaderRef {
        ShaderRef::Handle(SHADER)
    }

    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Add
    }

    fn enable_prepass() -> bool {
        false
    }

    fn enable_shadows() -> bool {
        false
    }

    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        _key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        if kjk_game::dangly::slot_attribute(descriptor, layout)? {
            descriptor.vertex.shader_defs.push("DANGLY".into());
        }
        // As the Odyssey material: both sides, no depth writes over the
        // model it covers.
        descriptor.primitive.cull_mode = None;
        if let Some(depth) = descriptor.depth_stencil.as_mut() {
            depth.depth_write_enabled = Some(false);
        }
        Ok(())
    }
}

pub struct ShellPlugin;

impl Plugin for ShellPlugin {
    fn build(&self, app: &mut App) {
        crate::shaders::SHELL.load(app);
        app.add_plugins(MaterialPlugin::<ShellMaterial>::default());
    }
}

/// Where the characters' meshes are, to draw shells over.
pub struct Bodies<'a, 'w, 's> {
    pub roots: &'a BodyRoots,
    pub children: &'a Query<'w, 's, &'static Children>,
    pub meshes: &'a ShellMeshes<'w, 's>,
    pub mesh_assets: &'a Assets<Mesh>,
    pub shapes: Option<&'a crate::mesh_shapes::Shapes>,
}

/// The meshes a shell may cover: an Odyssey mesh, skinned or not.
pub type ShellMeshes<'w, 's> = Query<
    'w,
    's,
    (
        &'static Mesh3d,
        Option<&'static SkinnedMesh>,
        Option<&'static crate::mesh_shapes::HeldSkin>,
    ),
    With<MeshMaterial3d<OdysseyMaterial>>,
>;

/// Shells in `material` over the characters `wanted` (by character, in
/// `by`): new ones for those newly wanted, none left over the others or
/// over a character no longer drawn.
pub fn follow(
    by: &mut BTreeMap<SimId, Vec<Entity>>,
    wanted: &[SimId],
    material: &Handle<ShellMaterial>,
    bodies: &Bodies,
    commands: &mut Commands,
) {
    let ended: Vec<SimId> = by
        .keys()
        .filter(|id| !wanted.contains(id) || !bodies.roots.0.contains_key(id))
        .copied()
        .collect();
    for id in ended {
        for entity in by.remove(&id).into_iter().flatten() {
            commands.entity(entity).try_despawn();
        }
    }
    for &id in wanted {
        let Some(&root) = bodies.roots.0.get(&id) else {
            continue;
        };
        if by.contains_key(&id) {
            continue;
        }
        let mut drawn = Vec::new();
        for entity in bodies.children.iter_descendants(root) {
            let Ok((mesh, skinned, held_skin)) = bodies.meshes.get(entity) else {
                continue;
            };
            let copy_skin = crate::mesh_shapes::skin_for_copy(
                bodies.mesh_assets,
                bodies.shapes,
                &mesh.0,
                skinned,
                held_skin,
            );
            if copy_skin.is_none()
                && crate::mesh_shapes::is_jointed(bodies.mesh_assets, bodies.shapes, &mesh.0)
                    == Some(true)
            {
                continue;
            }
            let mut shell = commands.spawn((
                Mesh3d(mesh.0.clone()),
                MeshMaterial3d(material.clone()),
                Transform::IDENTITY,
                ChildOf(entity),
            ));
            if let Some(skinned) = copy_skin {
                shell.insert(skinned.clone());
            }
            drawn.push(shell.id());
        }
        by.insert(id, drawn);
    }
}
