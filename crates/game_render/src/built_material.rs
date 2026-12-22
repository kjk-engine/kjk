//! The bindings of a built surface (`kjk_game::surface_built`,
//! `odyssey_built.wesl`), which `material::OdysseyMaterial` adds to its own
//! for a built material (`OdysseyMaterial::built`).

use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, BindGroupLayoutDescriptor, BindGroupLayoutEntry, BindingType, BufferBindingType,
    ShaderStages, TextureSampleType, TextureViewDimension,
};
use bevy::render::storage::ShaderBuffer;
use kjk_game::surface_built::{BuiltPlaces, NO_PARAMS, NO_PICTURES, NO_WEAR};

use crate::material::OdysseyMaterial;

const PARAMS_BINDING: u32 = 90;
const COLOUR_BINDING: u32 = 91;
const PBR_BINDING: u32 = 92;
const WEAR_BINDING: u32 = 93;

/// What a built surface binds besides `material::OdysseyBound`.
#[derive(AsBindGroup, Clone, Debug)]
pub struct BuiltBound {
    #[storage(90, read_only)]
    params: Handle<ShaderBuffer>,
    #[texture(91, dimension = "2d_array")]
    colour: Handle<Image>,
    #[texture(92, dimension = "2d_array")]
    pbr: Handle<Image>,
    #[texture(93)]
    wear: Handle<Image>,
    /// Which of the area's built materials it is (`BuiltPlaces::places`).
    material: usize,
}

impl BuiltBound {
    /// The area's built material `material`, on a mesh whose light picture
    /// has the wear map `wear`.
    pub(crate) fn new(
        places: &BuiltPlaces,
        material: usize,
        wear: Option<Handle<Image>>,
    ) -> Option<BuiltBound> {
        let place = places.places.get(material)?;
        Some(BuiltBound {
            params: place.params.clone(),
            colour: place.colour.clone(),
            pbr: place.pbr.clone(),
            wear: wear.unwrap_or(NO_WEAR),
            material,
        })
    }

    /// One that draws no close-up, for the pipeline warm-up.
    pub(crate) fn stand_in() -> BuiltBound {
        BuiltBound {
            params: NO_PARAMS,
            colour: NO_PICTURES,
            pbr: NO_PICTURES,
            wear: NO_WEAR,
            material: usize::MAX,
        }
    }
}

/// Gives the built materials drawn the pictures that a redo read again. A
/// picture that changed is a new texture, which their bind groups must take.
pub(crate) fn follow_places(
    places: Res<BuiltPlaces>,
    mut materials: ResMut<Assets<OdysseyMaterial>>,
) {
    let stale: Vec<_> = (materials.iter())
        .filter_map(|(id, material)| {
            let built = material.built.as_deref()?;
            let place = places.places.get(built.material)?;
            let same = built.params == place.params
                && built.colour == place.colour
                && built.pbr == place.pbr;
            (!same).then_some((id, place))
        })
        .collect();
    for (id, place) in stale {
        if let Some(mut material) = materials.get_mut(id)
            && let Some(built) = material.built.as_deref_mut()
        {
            built.params = place.params.clone();
            built.colour = place.colour.clone();
            built.pbr = place.pbr.clone();
        }
    }
}

/// `layout` with `BuiltBound`'s bindings added, read by the fragment stage
/// alone.
pub(crate) fn with_built(layout: &BindGroupLayoutDescriptor) -> BindGroupLayoutDescriptor {
    let texture = |binding, view_dimension| BindGroupLayoutEntry {
        binding,
        visibility: ShaderStages::FRAGMENT,
        ty: BindingType::Texture {
            sample_type: TextureSampleType::Float { filterable: true },
            view_dimension,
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
        texture(COLOUR_BINDING, TextureViewDimension::D2Array),
        texture(PBR_BINDING, TextureViewDimension::D2Array),
        texture(WEAR_BINDING, TextureViewDimension::D2),
    ]);
    BindGroupLayoutDescriptor {
        label: format!("{} built", layout.label).into(),
        entries,
    }
}
