//! Solid surfaces are drawn into the depth prepass without their material
//! when no shader stage of their prepass pipeline reads it.
//!
//! Bevy leaves a material out only of a prepass that writes depth alone, and
//! never for a material with a prepass shader of its own, as
//! `OdysseyMaterial` has. So every wall set its whole material for each
//! draw, and `odyssey_prepass.wesl` read nothing of it.
//!
//! `OdysseyMaterial::specialize` knows what the shaders of a prepass
//! pipeline read. It gives a pipeline that reads no material Bevy's empty
//! layout in the material's place (`leave_out`). The meshes of such a
//! pipeline then take Bevy's draw function for a depth-only prepass, which
//! sets no material (`draw_without`). wgpu refuses a pipeline whose shader
//! reads a binding that its layout lacks, so a shader that starts to read
//! the material shows up as an error and not as a wrong picture.

use bevy::core_pipeline::prepass::Opaque3dPrepass;
use bevy::ecs::system::SystemChangeTick;
use bevy::pbr::{DrawDepthOnlyPrepass, SpecializedPrepassMaterialPipelineCache};
use bevy::prelude::*;
use bevy::render::render_phase::DrawFunctions;
use bevy::render::render_resource::{
    BindGroupLayoutDescriptor, PipelineCache, RenderPipelineDescriptor,
};
use bevy::render::{Render, RenderApp, RenderSystems};

const MATERIAL_GROUP: usize = bevy::pbr::MATERIAL_BIND_GROUP_INDEX;

/// The label of Bevy's `PrepassPipeline::empty_layout`. A material without
/// bindings has an empty layout too, under its own label.
const EMPTY_LAYOUT: &str = "prepass_empty_layout";

pub struct PrepassMaterialPlugin;

impl Plugin for PrepassMaterialPlugin {
    fn build(&self, app: &mut App) {
        let Some(render) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render.add_systems(
            Render,
            draw_without
                .in_set(RenderSystems::QueueMeshes)
                .before(bevy::pbr::queue_prepass_material_meshes),
        );
    }
}

/// Takes the material out of a prepass pipeline.
pub(crate) fn leave_out(descriptor: &mut RenderPipelineDescriptor) {
    // The same as Bevy's `PrepassPipeline::empty_layout`, whose bind group
    // `DrawDepthOnlyPrepass` sets here.
    descriptor.layout[MATERIAL_GROUP] = BindGroupLayoutDescriptor::new(EMPTY_LAYOUT, &[]);
}

/// Whether `leave_out` took the material out of the pipeline.
fn left_out(descriptor: &RenderPipelineDescriptor) -> bool {
    descriptor
        .layout
        .get(MATERIAL_GROUP)
        .is_some_and(|layout| layout.label == EMPTY_LAYOUT && layout.entries.is_empty())
}

/// Gives the meshes that Bevy specialized this frame the draw function
/// without a material, where their pipeline takes none. Such a mesh is
/// always in the opaque phase, whose draw function this is: `specialize`
/// keeps the material of every alpha-tested and every deferred one.
fn draw_without(
    mut specialized: ResMut<SpecializedPrepassMaterialPipelineCache>,
    pipelines: Res<PipelineCache>,
    draws: Res<DrawFunctions<Opaque3dPrepass>>,
    ticks: SystemChangeTick,
) {
    let without = draws.read().id::<DrawDepthOnlyPrepass>();
    for view in specialized.values_mut() {
        for (tick, pipeline, draw) in view.values_mut() {
            if tick.is_newer_than(ticks.last_run(), ticks.this_run())
                && *draw != without
                && pipelines.read_render_pipeline_descriptor(*pipeline, left_out) == Some(true)
            {
                *draw = without;
            }
        }
    }
}
