//! The bindings of a creature's hide (`odyssey_hide.wesl`), which
//! `material::OdysseyMaterial` adds to its own for a hide.

use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, BindGroupLayoutDescriptor, BindGroupLayoutEntry, BindingType, BufferBindingType,
    ShaderStages,
};
use kjk_game::shading_file::HideLook;

const LOOK_BINDING: u32 = 94;

/// What a hide binds besides `material::OdysseyBound`.
#[derive(AsBindGroup, Clone, Debug)]
pub(crate) struct HideBound {
    #[uniform(94)]
    pub(crate) look: HideLook,
}

/// `layout` with `HideBound`'s binding added, read by the fragment stage
/// alone.
pub(crate) fn with_hide(layout: &BindGroupLayoutDescriptor) -> BindGroupLayoutDescriptor {
    let mut entries = layout.entries.clone();
    entries.push(BindGroupLayoutEntry {
        binding: LOOK_BINDING,
        visibility: ShaderStages::FRAGMENT,
        ty: BindingType::Buffer {
            ty: BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    });
    BindGroupLayoutDescriptor {
        label: format!("{} hide", layout.label).into(),
        entries,
    }
}
