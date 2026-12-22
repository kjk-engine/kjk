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
    /// The key of the wear map of its light picture in the area's textures,
    /// whether there is one or not. None on a mesh without a light picture.
    wear_key: Option<String>,
    /// Which of the area's built materials it is (`BuiltPlaces::places`).
    material: usize,
}

impl BuiltBound {
    /// The area's built material `material`, on a mesh whose light picture
    /// would have a wear map under `wear_key`. `wear` is that map.
    pub(crate) fn new(
        places: &BuiltPlaces,
        material: usize,
        wear_key: Option<String>,
        wear: Option<Handle<Image>>,
    ) -> Option<BuiltBound> {
        let place = places.places.get(material)?;
        Some(BuiltBound {
            params: place.params.clone(),
            colour: place.colour.clone(),
            pbr: place.pbr.clone(),
            wear: wear.unwrap_or(NO_WEAR),
            wear_key,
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
            wear_key: None,
            material: usize::MAX,
        }
    }
}

/// Gives the built materials drawn the pictures and the wear maps that a redo
/// read again. A picture that changed is a new texture, which their bind
/// groups must take.
pub(crate) fn follow_places(
    places: Res<BuiltPlaces>,
    mut materials: ResMut<Assets<OdysseyMaterial>>,
) {
    let stale: Vec<_> = (materials.iter())
        .filter_map(|(id, material)| {
            let built = material.built.as_deref()?;
            let place = places.places.get(built.material)?;
            let again = (built.wear_key.as_ref()).and_then(|key| places.wear.get(key));
            let wear =
                again.map_or_else(|| built.wear.clone(), |map| map.clone().unwrap_or(NO_WEAR));
            let same = built.params == place.params
                && built.colour == place.colour
                && built.pbr == place.pbr
                && built.wear == wear;
            (!same).then_some((id, place, wear))
        })
        .collect();
    for (id, place, wear) in stale {
        if let Some(mut material) = materials.get_mut(id)
            && let Some(built) = material.built.as_deref_mut()
        {
            built.params = place.params.clone();
            built.colour = place.colour.clone();
            built.pbr = place.pbr.clone();
            built.wear = wear;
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
