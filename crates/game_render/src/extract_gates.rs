//! Bevy's extract systems that have nothing to copy are skipped. The first
//! run with nothing to copy clears what the system copied before, and later
//! runs change nothing, so skipping them is safe. A system that keeps its
//! data between frames (the UI's and the 2D meshes' on Bevy 0.20) removes an
//! entity's data when it reads the entity's removal. Bevy holds a removal
//! for two frames, and a gate stays open for `TAIL` frames after the last
//! frame that had something to copy, so no removal is missed. An asset
//! system also runs while its asset messages wait, so it misses no new or
//! changed asset.
//! Every `REFRESH` frames every gate opens for one frame, because a system
//! that never runs for hours could see its change ticks wrap.

use std::any::type_name;

use bevy::anti_alias::contrast_adaptive_sharpening::ContrastAdaptiveSharpening;
use bevy::anti_alias::fxaa::Fxaa;
use bevy::anti_alias::smaa::Smaa;
use bevy::asset::AssetEvent;
use bevy::core_pipeline::oit::OrderIndependentTransparencySettings;
use bevy::core_pipeline::prepass::background_motion_vectors::NoBackgroundMotionVectors;
use bevy::ecs::message::Messages;
use bevy::ecs::query::QueryFilter;
use bevy::ecs::schedule::{BoxedCondition, ConditionWithAccess};
use bevy::light::atmosphere::ScatteringMedium;
use bevy::light::{
    Atmosphere, ClusteredDecal, DirectionalLightTexture, EnvironmentMapLight, FogVolume,
    GeneratedEnvironmentMapLight, IrradianceVolume, PointLightTexture, SpotLightTexture,
    VolumetricFog, VolumetricLight,
};
use bevy::mesh::morph::MeshMorphWeights;
use bevy::pbr::decal::ForwardDecalMaterialExt;
use bevy::pbr::{
    ContactShadows, DistanceFog, ExtendedMaterial, Lightmap, Material, MeshMaterial3d,
    ScreenSpaceReflections, ScreenSpaceTransmission,
};
use bevy::prelude::*;
use bevy::render::gpu_readback::Readback;
use bevy::render::occlusion_culling::OcclusionCulling;
use bevy::render::{ExtractSchedule, RenderApp};
use bevy::sprite_render::{
    ColorMaterial, Material2d, MeshMaterial2d, SpriteMeshMaterial, TilemapChunkMaterial,
};
use bevy::ui_render::RenderUiSystems;

/// The morph targets keep the weights of the frame before for one more
/// frame, so they need two runs with nothing to copy to come to rest.
const TAIL: u64 = 2;

const REFRESH: u64 = 3600;

const UI: usize = 0;

#[derive(Resource, Default)]
struct ExtractGates(Vec<bool>);

type Watch = Box<dyn FnMut(&mut World) -> bool + Send>;

type Expected = fn(&World) -> bool;

struct Gate {
    watch: Watch,
    with: Option<usize>,
    tail: u64,
    expected: Expected,
    last_seen: u64,
}

#[derive(Default)]
struct Gates {
    gates: Vec<Gate>,
    systems: Vec<(String, usize)>,
    frame: u64,
}

impl Gates {
    fn add(&mut self, watch: Watch, systems: impl IntoIterator<Item = String>) -> usize {
        self.push(
            Gate {
                watch,
                with: None,
                tail: TAIL,
                expected: |_| true,
                last_seen: 0,
            },
            systems,
        )
    }

    fn push(&mut self, gate: Gate, systems: impl IntoIterator<Item = String>) -> usize {
        let index = self.gates.len();
        self.gates.push(gate);
        self.systems
            .extend(systems.into_iter().map(|name| (name, index)));
        index
    }

    fn update(&mut self, main: &mut World, open: &mut Vec<bool>) {
        self.frame += 1;
        let refresh = self.frame.is_multiple_of(REFRESH);
        open.resize(self.gates.len(), true);
        for (index, open) in open.iter_mut().enumerate() {
            let with = self.gates[index]
                .with
                .is_some_and(|with| self.gates[with].last_seen == self.frame);
            let gate = &mut self.gates[index];
            if with || (gate.watch)(main) {
                gate.last_seen = self.frame;
            }
            *open = refresh || self.frame - gate.last_seen <= gate.tail;
        }
    }

    fn gate_of(&self, name: &str) -> Option<usize> {
        self.systems.iter().find_map(|(prefix, gate)| {
            let rest = name.strip_prefix(prefix.as_str())?;
            (rest.is_empty() || rest.starts_with(',') || rest.starts_with('>')).then_some(*gate)
        })
    }
}

fn any<F: QueryFilter + 'static>() -> Watch {
    let mut query: Option<QueryState<(), F>> = None;
    Box::new(move |world| {
        let query = query.get_or_insert_with(|| QueryState::new(world));
        query.iter(world).next().is_some()
    })
}

fn messages<A: Asset>() -> Watch {
    Box::new(|world| {
        world
            .get_resource::<Messages<AssetEvent<A>>>()
            .is_some_and(|messages| !messages.is_empty())
    })
}

fn system(path: &str) -> String {
    path.to_string()
}

fn generic(path: &str, parameter: &str) -> String {
    format!("{path}<{parameter}")
}

fn open(gate: usize) -> impl Fn(Res<ExtractGates>) -> bool + Clone {
    move |gates: Res<ExtractGates>| gates.0.get(gate).copied().unwrap_or(true)
}

/// The materials of rendering systems outside this crate, gated as the
/// game's own are (`gate_material`).
#[derive(Resource, Default)]
struct SystemMaterials(Vec<fn(&mut Gates)>);

/// Gates the extract systems of the material `M`, which a rendering system
/// outside this crate adds, as the game's own materials are gated. Called
/// from the system's plugin, before the app's plugins finish.
pub fn gate_material<M: Material>(app: &mut App) {
    app.world_mut()
        .get_resource_or_init::<SystemMaterials>()
        .0
        .push(material_3d::<M>);
}

fn material_3d<M: Material>(gates: &mut Gates) {
    let ty = type_name::<M>();
    let expected: Expected = |world| world.contains_resource::<Assets<M>>();
    let worn = gates.push(
        Gate {
            watch: any::<With<MeshMaterial3d<M>>>(),
            with: None,
            tail: TAIL,
            expected,
            last_seen: 0,
        },
        [
            generic("bevy_pbr::material::extract_mesh_materials", ty),
            generic("bevy_pbr::material::early_sweep_material_instances", ty),
        ],
    );
    gates.push(
        Gate {
            watch: messages::<M>(),
            with: Some(worn),
            tail: TAIL,
            expected,
            last_seen: 0,
        },
        [generic(
            "bevy_render::erased_render_asset::extract_erased_render_asset",
            &format!("bevy_pbr::mesh_material::MeshMaterial3d<{ty}>"),
        )],
    );
    gates.push(
        Gate {
            watch: Box::new(|world| {
                world
                    .get_resource::<bevy::pbr::EntitiesNeedingSpecialization<M>>()
                    .is_some_and(|entities| !entities.changed.is_empty())
            }),
            with: None,
            tail: 0,
            expected,
            last_seen: 0,
        },
        [generic(
            "bevy_pbr::material::extract_entities_needs_specialization",
            ty,
        )],
    );
    gates.push(
        Gate {
            watch: Box::new(|world| {
                world
                    .get_resource::<bevy::pbr::EntitiesNeedingSpecialization<M>>()
                    .is_some_and(|entities| !entities.removed.is_empty())
            }),
            with: None,
            tail: 0,
            expected,
            last_seen: 0,
        },
        [generic(
            "bevy_pbr::material::extract_entities_that_need_specializations_removed",
            ty,
        )],
    );
}

fn material_2d<M: Material2d>(gates: &mut Gates) {
    let ty = type_name::<M>();
    let worn = gates.add(
        any::<With<MeshMaterial2d<M>>>(),
        [generic(
            "bevy_sprite_render::mesh2d::material::extract_mesh_materials_2d",
            ty,
        )],
    );
    gates.push(
        Gate {
            watch: messages::<M>(),
            with: Some(worn),
            tail: TAIL,
            expected: |_| true,
            last_seen: 0,
        },
        [generic(
            "bevy_render::erased_render_asset::extract_erased_render_asset",
            &format!("bevy_sprite_render::mesh2d::material::MeshMaterial2d<{ty}>"),
        )],
    );
    gates.push(
        Gate {
            watch: Box::new(|world| {
                world
                    .get_resource::<bevy::sprite_render::EntitiesNeedingSpecialization<M>>()
                    .is_some_and(|entities| !entities.changed.is_empty())
            }),
            with: None,
            tail: 0,
            expected: |_| true,
            last_seen: 0,
        },
        [generic(
            "bevy_sprite_render::mesh2d::material::extract_entities_needs_specialization",
            ty,
        )],
    );
    gates.push(
        Gate {
            watch: Box::new(|world| {
                world
                    .get_resource::<bevy::sprite_render::EntitiesNeedingSpecialization<M>>()
                    .is_some_and(|entities| !entities.removed.is_empty())
            }),
            with: None,
            tail: 0,
            expected: |_| true,
            last_seen: 0,
        },
        [generic(
            "bevy_sprite_render::mesh2d::material::extract_entities_that_need_specializations_removed",
            ty,
        )],
    );
}

fn camera_feature<C: Component>(gates: &mut Gates) {
    gates.add(
        any::<With<C>>(),
        [generic(
            "bevy_extract::extract_component::extract_components",
            type_name::<C>(),
        )],
    );
}

fn gates() -> Gates {
    let mut gates = Gates::default();
    // Bevy 0.20 keeps each camera's UI view in the render world between
    // frames. The UI view of a removed camera is removed only by
    // `extract_ui_camera_view`, and only while Bevy still holds the camera's
    // removal (two frames). So the UI gate also opens when a camera is
    // removed, or that camera's UI view would stay in the render world.
    let mut nodes = any::<With<Node>>();
    let ui = gates.add(
        Box::new(move |world| world.removed::<Camera>().next().is_some() || nodes(world)),
        [],
    );
    debug_assert_eq!(ui, UI);

    // A sprite is drawn as a `Mesh2d` with a `SpriteMeshMaterial`, so the
    // mesh and material gates below cover it. Only 2D text has its own system.
    gates.add(
        any::<With<Text2d>>(),
        [system("bevy_sprite_render::text2d::extract_text2d_sprite")],
    );
    gates.add(
        any::<With<Camera2d>>(),
        [
            system("bevy_core_pipeline::core_2d::extract_core_2d_camera_phases"),
            generic(
                "bevy_extract::extract_component::extract_components",
                type_name::<Camera2d>(),
            ),
        ],
    );
    gates.add(
        any::<With<Mesh2d>>(),
        [system(
            "bevy_sprite_render::mesh2d::mesh::extract_2d_meshes",
        )],
    );
    material_2d::<ColorMaterial>(&mut gates);
    material_2d::<SpriteMeshMaterial>(&mut gates);
    material_2d::<TilemapChunkMaterial>(&mut gates);

    let atmosphere = gates.add(
        any::<With<Atmosphere>>(),
        [system("bevy_pbr::atmosphere::extract_atmosphere")],
    );
    gates.push(
        Gate {
            watch: messages::<ScatteringMedium>(),
            with: Some(atmosphere),
            tail: TAIL,
            expected: |_| true,
            last_seen: 0,
        },
        [generic(
            "bevy_render::render_asset::extract_render_asset",
            "bevy_pbr::medium::GpuScatteringMedium",
        )],
    );
    gates.add(
        any::<Or<(With<VolumetricFog>, With<FogVolume>, With<VolumetricLight>)>>(),
        [system(
            "bevy_pbr::volumetric_fog::render::extract_volumetric_fog",
        )],
    );
    gates.add(
        any::<With<ClusteredDecal>>(),
        [system(
            "bevy_pbr::decal::clustered::extract_clustered_decal",
        )],
    );
    gates.add(
        any::<
            Or<(
                With<ClusteredDecal>,
                With<SpotLightTexture>,
                With<PointLightTexture>,
                With<DirectionalLightTexture>,
            )>,
        >(),
        [system("bevy_pbr::decal::clustered::extract_decals")],
    );
    gates.add(
        any::<With<EnvironmentMapLight>>(),
        [
            generic(
                "bevy_pbr::light_probe::gather_light_probes",
                type_name::<EnvironmentMapLight>(),
            ),
            generic(
                "bevy_extract::extract_instances::extract_all",
                "bevy_pbr::light_probe::environment_map::EnvironmentMapIds",
            ),
        ],
    );
    gates.add(
        any::<With<IrradianceVolume>>(),
        [generic(
            "bevy_pbr::light_probe::gather_light_probes",
            type_name::<IrradianceVolume>(),
        )],
    );
    gates.add(
        any::<With<GeneratedEnvironmentMapLight>>(),
        [system(
            "bevy_pbr::light_probe::generate::extract_generated_environment_map_entities",
        )],
    );
    gates.add(
        any::<With<Lightmap>>(),
        [system("bevy_pbr::lightmap::extract_lightmaps")],
    );
    gates.add(
        any::<With<MeshMorphWeights>>(),
        [system("bevy_pbr::render::morph::extract_morphs")],
    );

    camera_feature::<Fxaa>(&mut gates);
    camera_feature::<Smaa>(&mut gates);
    camera_feature::<ContrastAdaptiveSharpening>(&mut gates);
    camera_feature::<OrderIndependentTransparencySettings>(&mut gates);
    camera_feature::<NoBackgroundMotionVectors>(&mut gates);
    camera_feature::<ContactShadows>(&mut gates);
    camera_feature::<DistanceFog>(&mut gates);
    camera_feature::<ScreenSpaceReflections>(&mut gates);
    camera_feature::<ScreenSpaceTransmission>(&mut gates);
    camera_feature::<Readback>(&mut gates);
    camera_feature::<OcclusionCulling>(&mut gates);

    material_3d::<StandardMaterial>(&mut gates);
    material_3d::<ExtendedMaterial<StandardMaterial, ForwardDecalMaterialExt>>(&mut gates);
    material_3d::<crate::material::OdysseyMaterial>(&mut gates);
    material_3d::<kjk_game::heat_haze::HeatHazeMaterial>(&mut gates);
    material_3d::<kjk_game::temporal::MotionDebugMaterial>(&mut gates);
    material_3d::<kjk_game::speed_blur::SpeedBlurMaterial>(&mut gates);
    material_3d::<kjk_game::ui_material::UiMaterial>(&mut gates);
    material_3d::<crate::shell::ShellMaterial>(&mut gates);
    material_3d::<crate::scene_fx::RefractionMaterial>(&mut gates);
    material_3d::<crate::glow_shell::GlowMaterial>(&mut gates);
    material_3d::<crate::saber_capsule::CapsuleMaterial>(&mut gates);
    gates
}

/// It runs before the extract schedule's first run, so the conditions are
/// initialised with the systems. A gate that finds none of its systems is
/// logged, so a system that Bevy renames does not run ungated unnoticed.
/// Every system that each gate matched is logged on one line, so that the
/// list can be compared between Bevy versions. A gate that lists two names
/// and loses one of them to a rename shows only one there.
fn install(main: &World, render: &mut World, gates: &Gates) {
    let mut schedules = render.resource_mut::<Schedules>();
    let Some(schedule) = schedules.get_mut(ExtractSchedule) else {
        return;
    };
    let systems = &mut schedule.graph_mut().systems;
    if systems.is_initialized() {
        warn!("extract gates: the extract schedule already ran, nothing is gated");
        return;
    }
    let gated: Vec<_> = systems
        .iter()
        .filter_map(|(key, system, _)| {
            let name = system.name().to_string();
            let gate = gates.gate_of(&name)?;
            Some((key, gate, name))
        })
        .collect();
    for &(key, gate, _) in &gated {
        let condition: BoxedCondition = Box::new(IntoSystem::into_system(open(gate)));
        if let Some(conditions) = systems.get_conditions_mut(key) {
            conditions.push(ConditionWithAccess::new(condition));
        }
    }
    let mut matched = Vec::new();
    for (index, gate) in gates.gates.iter().enumerate() {
        let names: Vec<&str> = gates
            .systems
            .iter()
            .filter(|(_, of)| *of == index)
            .map(|(name, _)| name.as_str())
            .collect();
        if names.is_empty() {
            continue;
        }
        let found: Vec<&str> = gated
            .iter()
            .filter(|(_, of, _)| *of == index)
            .map(|(_, _, name)| name.as_str())
            .collect();
        if (gate.expected)(main) && found.is_empty() {
            warn!("extract gates: no extract system found for {names:?}");
        }
        matched.push(format!("{index} {found:?}"));
    }
    info!("extract gates: matched by gate: {}", matched.join("; "));
    info!(
        "extract gates: {} of {} extract systems gated",
        gated.len(),
        systems.len()
    );
}

pub struct ExtractGatesPlugin;

impl Plugin for ExtractGatesPlugin {
    fn build(&self, _app: &mut App) {}

    fn finish(&self, app: &mut App) {
        if std::env::var("KJK_EXTRACT_GATES").is_ok_and(|value| value == "off") {
            return;
        }
        let added = app
            .world_mut()
            .remove_resource::<SystemMaterials>()
            .map_or_else(Vec::new, |added| added.0);
        let Some(render) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        let mut gates = gates();
        for gate in added {
            gate(&mut gates);
        }
        render.init_resource::<ExtractGates>();
        render.configure_sets(
            ExtractSchedule,
            (
                RenderUiSystems::ExtractCameraViews,
                RenderUiSystems::ExtractBoxShadows,
                RenderUiSystems::ExtractBackgrounds,
                RenderUiSystems::ExtractImages,
                RenderUiSystems::ExtractTextureSlice,
                RenderUiSystems::ExtractBorders,
                RenderUiSystems::ExtractViewportNodes,
                RenderUiSystems::ExtractTextBackgrounds,
                RenderUiSystems::ExtractTextShadows,
                RenderUiSystems::ExtractText,
                RenderUiSystems::ExtractCursor,
                RenderUiSystems::ExtractDebug,
                RenderUiSystems::ExtractGradient,
            )
                .distributive_run_if(open(UI)),
        );
        let Some(mut extract) = render.take_extract() else {
            return;
        };
        let mut installed = false;
        render.set_extract(move |main, render| {
            if !installed {
                installed = true;
                install(main, render, &gates);
            }
            let mut open = std::mem::take(&mut render.resource_mut::<ExtractGates>().0);
            gates.update(main, &mut open);
            render.resource_mut::<ExtractGates>().0 = open;
            extract(main, render);
        });
    }
}
