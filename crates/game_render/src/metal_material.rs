//! The bindings of a metal or cloth surface (`kjk_game::surface_metal`,
//! `odyssey_metal.wesl`), which `material::OdysseyMaterial` adds to its own
//! for a material with a metal (`OdysseyMaterial::metal`).

use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, BindGroupLayoutDescriptor, BindGroupLayoutEntry, BindingType, BufferBindingType,
    ShaderStages, TextureSampleType, TextureViewDimension,
};
use bevy::render::storage::ShaderBuffer;
use kjk_game::surface_metal;

const PARAMS_BINDING: u32 = 90;
const COLOUR_BINDING: u32 = 91;
const PBR_BINDING: u32 = 92;

/// What a metal's faces bind besides `material::OdysseyBound`.
#[derive(AsBindGroup)]
pub(crate) struct MetalBound {
    #[storage(90, read_only)]
    params: Handle<ShaderBuffer>,
    #[texture(91, dimension = "2d_array")]
    colour: Handle<Image>,
    #[texture(92, dimension = "2d_array")]
    pbr: Handle<Image>,
}

impl MetalBound {
    pub(crate) fn of_slot(slot: u8) -> MetalBound {
        let slot = usize::from(slot);
        MetalBound {
            params: surface_metal::params_handle(slot),
            colour: surface_metal::colour_handle(slot),
            pbr: surface_metal::pbr_handle(slot),
        }
    }
}

/// `layout` with `MetalBound`'s bindings added, read by the fragment stage
/// alone.
pub(crate) fn with_metal(layout: &BindGroupLayoutDescriptor) -> BindGroupLayoutDescriptor {
    let array = |binding| BindGroupLayoutEntry {
        binding,
        visibility: ShaderStages::FRAGMENT,
        ty: BindingType::Texture {
            sample_type: TextureSampleType::Float { filterable: true },
            view_dimension: TextureViewDimension::D2Array,
            multisampled: false,
        },
        count: None,
    };
    let mut entries = layout.entries.clone();
    entries.extend([
        BindGroupLayoutEntry {
            binding: PARAMS_BINDING,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Buffer {
                ty: BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        },
        array(COLOUR_BINDING),
        array(PBR_BINDING),
    ]);
    BindGroupLayoutDescriptor {
        label: format!("{} metal", layout.label).into(),
        entries,
    }
}
