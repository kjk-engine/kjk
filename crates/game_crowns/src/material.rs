//! The material of the crowns (`crown.wesl`). One material draws every crown
//! of an area.

use bevy::ecs::system::SystemParamItem;
use bevy::mesh::{MeshVertexBufferLayoutRef, VertexFormat};
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey, MeshPipelineKey};
use bevy::prelude::*;
use bevy::render::material_bind_groups::FallbackBuffer;
use bevy::render::render_asset::RenderAssets;
use bevy::render::render_resource::{
    AsBindGroup, AsBindGroupError, BindGroupBuilder, BindGroupEntry, BindGroupLayout,
    BindGroupLayoutDescriptor, BindGroupLayoutEntry, BlendState, ColorWrites, CompareFunction,
    PipelineCache, PreparedBindGroup, RenderPipelineDescriptor, ShaderType,
    SpecializedMeshPipelineError, UnpreparedBindingResource, VertexAttribute, VertexStepMode,
};
use bevy::render::renderer::RenderDevice;
use bevy::render::storage::{GpuShaderBuffer, ShaderBuffer};
use bevy::shader::ShaderRef;

use crate::SHADERS;

/// The clock and the two transforms of `crown.wesl`'s `Clock`.
pub const CLOCK_VECS: usize = 9;

#[derive(Clone, Copy, Debug, Default, ShaderType)]
pub struct CrownParams {
    /// rgb the area's fog, w 1 when it has one.
    pub fog_color: Vec4,
    /// x where it starts and y where it is whole, in metres.
    pub fog_range: Vec4,
}

#[derive(Asset, TypePath, Clone, Debug)]
pub struct CrownMaterial {
    pub params: CrownParams,
    pub shapes: Handle<ShaderBuffer>,
    pub kinds: Handle<ShaderBuffer>,
    /// Where each twig and each piece of wood is this frame, and was the frame
    /// before (`crown_move.wesl`).
    pub moved: Handle<ShaderBuffer>,
    pub clock: Handle<ShaderBuffer>,
    /// The light round each tree from six sides, without the suns.
    pub around: Handle<ShaderBuffer>,
}

/// The bindings, with the area's shared buffers.
#[derive(AsBindGroup)]
pub struct Bound {
    #[uniform(0)]
    params: CrownParams,
    #[storage(1, read_only)]
    shapes: Handle<ShaderBuffer>,
    #[storage(2, read_only)]
    kinds: Handle<ShaderBuffer>,
    #[storage(3, read_only)]
    moved: Handle<ShaderBuffer>,
    #[storage(4, read_only)]
    clock: Handle<ShaderBuffer>,
    #[storage(5, read_only, visibility(fragment))]
    around: Handle<ShaderBuffer>,
    #[storage(6, read_only, visibility(fragment))]
    probes: Handle<ShaderBuffer>,
    #[storage(11, read_only, visibility(fragment))]
    rain_map_params: Handle<ShaderBuffer>,
    #[texture(15, visibility(fragment))]
    #[sampler(16, visibility(fragment))]
    cloud_shade: Handle<Image>,
}

impl CrownMaterial {
    fn bound(&self) -> Bound {
        Bound {
            params: self.params,
            shapes: self.shapes.clone(),
            kinds: self.kinds.clone(),
            moved: self.moved.clone(),
            clock: self.clock.clone(),
            around: self.around.clone(),
            probes: kjk_game::light_probes::AREA_PROBES,
            rain_map_params: game_render::rain::RAIN_MAP_PARAMS,
            cloud_shade: kjk_game::cloud_shade::CLOUD_SHADE,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct CrownKey {
    cloud_shade: bool,
}

impl AsBindGroup for CrownMaterial {
    type Data = CrownKey;
    type Param = <Bound as AsBindGroup>::Param;

    fn label() -> &'static str {
        "CrownMaterial"
    }

    fn bind_group_data(&self) -> CrownKey {
        CrownKey {
            cloud_shade: kjk_game::light_mode::cloud_shade_in_shaders(),
        }
    }

    /// `as_bind_group` waits for the shared buffers, which this cannot.
    fn build_bind_group(
        &self,
        _: &BindGroupLayout,
        _: &RenderDevice,
        _: &mut SystemParamItem<'_, '_, Self::Param>,
        _: bool,
        _: &mut BindGroupBuilder,
    ) -> Result<(), AsBindGroupError> {
        Err(AsBindGroupError::CreateBindGroupDirectly)
    }

    fn as_bind_group(
        &self,
        layout_descriptor: &BindGroupLayoutDescriptor,
        device: &RenderDevice,
        cache: &PipelineCache,
        fallback_buffer: &FallbackBuffer,
        shader_buffers: &RenderAssets<GpuShaderBuffer>,
        param: &mut SystemParamItem<'_, '_, Self::Param>,
    ) -> Result<PreparedBindGroup, AsBindGroupError> {
        let layout = cache.get_bind_group_layout(layout_descriptor);
        let mut builder = BindGroupBuilder::default();
        self.bound()
            .build_bind_group(&layout, device, param, false, &mut builder)?;
        let waiting = builder.binding_resources.iter().any(|(_, binding)| {
            matches!(binding, UnpreparedBindingResource::ShaderBuffer(handle)
                if shader_buffers.get(handle.id()).is_none())
        });
        if waiting {
            return Err(AsBindGroupError::RetryNextUpdate);
        }
        let entries: Vec<BindGroupEntry> = (builder.binding_resources.iter())
            .map(|(index, binding)| BindGroupEntry {
                binding: *index,
                resource: binding.get_binding(fallback_buffer, shader_buffers),
            })
            .collect();
        let bind_group = device.create_bind_group(Self::label(), &layout, &entries);
        drop(entries);
        Ok(PreparedBindGroup {
            bindings: game_render::material::owned_bindings(builder, shader_buffers),
            bind_group,
        })
    }

    fn bind_group_layout_entries(
        device: &RenderDevice,
        force_no_bindless: bool,
    ) -> Vec<BindGroupLayoutEntry> {
        Bound::bind_group_layout_entries(device, force_no_bindless)
    }
}

impl Material for CrownMaterial {
    fn vertex_shader() -> ShaderRef {
        ShaderRef::Handle(SHADERS[0].handle())
    }

    fn fragment_shader() -> ShaderRef {
        ShaderRef::Handle(SHADERS[0].handle())
    }

    fn prepass_vertex_shader() -> ShaderRef {
        ShaderRef::Handle(SHADERS[0].handle())
    }

    fn prepass_fragment_shader() -> ShaderRef {
        ShaderRef::Handle(SHADERS[0].handle())
    }

    /// The leaves are solid. The alpha-tested passes only order them behind
    /// the walls, as the plants are, and draw them with `draw::DrawCrowns`.
    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Mask(0.5)
    }

    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        let prepass = (descriptor.vertex.shader_defs).contains(&"PREPASS_PIPELINE".into());
        let _ = layout
            .0
            .get_layout(&[kjk_game::grass_blades::SLOT.at_shader_location(0)])?;
        // One number for each twig, from the list of its form.
        descriptor.vertex.buffers = vec![bevy::mesh::VertexBufferLayout {
            array_stride: 4,
            step_mode: VertexStepMode::Instance,
            attributes: vec![VertexAttribute {
                format: VertexFormat::Uint32,
                offset: 0,
                shader_location: 0,
            }],
        }];
        descriptor.primitive.cull_mode = None;
        // The depth pass has placed the crown, so the main pass draws on that
        // depth and shades each pixel once (`GrassMaterial::specialize`).
        let depth_equal = !prepass
            && (key.mesh_key)
                .contains(MeshPipelineKey::DEPTH_PREPASS | MeshPipelineKey::MOTION_VECTOR_PREPASS)
            && kjk_game::render_options::overdraw_debug() == 0;
        if let Some(fragment) = descriptor.fragment.as_mut() {
            if prepass {
                // The colour marks the pixels as leaves, which know their
                // share of the suns (`LEAF_MARK` in `crown.wesl`).
                if fragment.shader_defs.contains(&"NORMAL_PREPASS".into())
                    && let Some(Some(normal)) = fragment.targets.first_mut()
                {
                    let marks = (fragment.shader_defs).contains(&"MOTION_VECTOR_PREPASS".into());
                    normal.write_mask = if marks {
                        ColorWrites::ALL
                    } else {
                        ColorWrites::empty()
                    };
                }
            } else {
                if key.bind_group_data.cloud_shade {
                    fragment.shader_defs.push("CLOUD_SHADE".into());
                }
                for target in fragment.targets.iter_mut().flatten() {
                    target.blend = Some(BlendState::REPLACE);
                }
            }
        }
        if let Some(depth) = descriptor.depth_stencil.as_mut() {
            depth.depth_write_enabled = Some(!depth_equal);
            if depth_equal {
                depth.depth_compare = Some(CompareFunction::Equal);
            }
        }
        Ok(())
    }
}
