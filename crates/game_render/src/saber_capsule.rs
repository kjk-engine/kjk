//! A lightsaber blade drawn as two tubes of glowing haze around the blade's
//! line, a thin core and a wide glow (`saber_capsule.wesl`). They replace
//! JA's camera-facing glow sprites and core quad (`crate::spawn::draw_blades`),
//! which reached back past the emitter over the hilt and the hand and looked
//! flat seen down the blade. `KJK_SABER_BLADE=sprites` draws JA's sprites
//! again, to compare.
//!
//! For each pixel, the glow shader steps the eye's ray through its outer tube
//! and adds up its density, matching JA's overlapping glow sprites from the
//! side and thickening smoothly down the blade. The core shader evaluates the
//! core texture once at the visible point nearest the blade's line, matching
//! JA's camera-facing core quad across every viewing angle without oblique
//! blow-out or fringe bleed into the white centre. Under single-sample linear
//! HDR (TAA/upscalers), the core sets `HDR_GLOW` and decodes gamma-to-linear
//! directly like JA's sprite core so core and glow never add in gamma space
//! before the `^2.2` decode. Both tubes round over at the tip and fade out
//! just behind the emitter, so no glow reaches into the hilt. On a hilt whose
//! guard runs on around the blade (`BladeSpec::guard`), the glow and the core's
//! coloured edge start at the guard's end. They are wider than the guard, and
//! would otherwise show as a bright block around it.
//!
//! Each tube is its own draw, a unit cube that its transform scales around
//! the tube (`placed`). Blades of the same look share their box and their
//! materials (`Looks`), so the GPU draws them together, and a material
//! changes only with the lighting.
//!
//! The steps stop at the scene's depth, read from the depth prepass texture,
//! so the emitter's metal and a hand inside the glow hide the haze behind
//! them. Under multi-sample anti-aliasing the shader takes the nearest depth
//! across all subsamples so glow never bleeds onto the hilt's silhouette edge.
//! The blade does not ask for the prepass, so the GPU load check still
//! leaves it out on a GPU fast enough to do without it. While a blade is lit
//! and the prepass is left out, the main pass's depth is copied into the
//! prepass texture after the solid surfaces are drawn and before the
//! see-through ones (`fill_depth`). That costs one copy on the GPU and
//! nothing on the CPU. Each draw also writes the depth where the ray enters
//! its tube, so it is depth tested like any other surface.

use std::collections::HashMap;
use std::sync::OnceLock;

use bevy::core_pipeline::core_3d::main_transparent_pass_3d;
use bevy::core_pipeline::prepass::ViewPrepassTextures;
use bevy::core_pipeline::{Core3d, Core3dSystems};
use bevy::mesh::{MeshTag, MeshVertexBufferLayoutRef};
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey, main_transmissive_pass_3d};
use bevy::prelude::*;
use bevy::render::RenderApp;
use bevy::render::extract_resource::{ExtractResource, ExtractResourcePlugin};
use bevy::render::render_resource::{
    AsBindGroup, Face, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError,
};
use bevy::render::renderer::{RenderContext, ViewQuery};
use bevy::render::view::ViewDepthStencilTexture;
use bevy::shader::ShaderRef;

use crate::material::{self};
use kjk_game::asset_shelf::Shelf;
use kjk_game::prepasses::DepthCoverage;
use kjk_game::surface::Surface;

pub(crate) const SHADER: Handle<Shader> = crate::shaders::SABER_CAPSULE.handle();

/// The two draws of a blade. A pixel holds one depth, and the core and the
/// glow each need their own, where the ray enters its tube. The blade's
/// first centimetre can sit inside the emitter, with the core poking out of
/// the metal. With one depth for both, the metal hid the glow beside the
/// core it should wrap.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum Part {
    Core = 1,
    Glow = 2,
}

impl Part {
    pub const ALL: [Part; 2] = [Part::Core, Part::Glow];
}

/// Blades are drawn as tubes unless `KJK_SABER_BLADE=sprites` is set.
pub fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        !std::env::var("KJK_SABER_BLADE").is_ok_and(|v| v.eq_ignore_ascii_case("sprites"))
    })
}

pub struct SaberCapsulePlugin;

impl Plugin for SaberCapsulePlugin {
    fn build(&self, app: &mut App) {
        crate::shaders::SABER_CAPSULE.load(app);
        app.add_plugins((
            MaterialPlugin::<CapsuleMaterial>::default(),
            ExtractResourcePlugin::<Lit>::default(),
        ))
        .init_resource::<Lit>()
        .init_resource::<Looks>()
        .add_systems(Last, mark_lit);
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app.add_systems(
            Core3d,
            fill_depth
                .after(main_transmissive_pass_3d)
                .before(main_transparent_pass_3d)
                .in_set(Core3dSystems::MainPass),
        );
    }
}

/// Whether a blade is lit this frame.
#[derive(Resource, ExtractResource, Clone, Copy, Default)]
#[extract_app(bevy::render::RenderApp)]
struct Lit(bool);

fn mark_lit(
    mut lit: ResMut<Lit>,
    tubes: Query<&Visibility, With<MeshMaterial3d<CapsuleMaterial>>>,
) {
    let now = tubes.iter().any(|shown| *shown != Visibility::Hidden);
    if lit.0 != now {
        lit.0 = now;
    }
}

/// While a blade is lit and the depth prepass is left out, the main pass's
/// depth is copied into the prepass texture for the tubes to read, as
/// Bevy's prepass copies its own depth there.
fn fill_depth(
    view: ViewQuery<(
        &ViewDepthStencilTexture,
        &ViewPrepassTextures,
        &DepthCoverage,
    )>,
    lit: Res<Lit>,
    mut ctx: RenderContext,
) {
    let (depth, prepass, coverage) = view.into_inner();
    if !lit.0 || *coverage == DepthCoverage::Full {
        return;
    }
    let Some(target) = &prepass.depth else {
        return;
    };
    ctx.command_encoder().copy_texture_to_texture(
        depth.texture().as_image_copy(),
        target.texture.texture.as_image_copy(),
        prepass.size,
    );
}

/// The box and the materials that blades share, one material for each look
/// and part. Blades with the same textures and colour are then drawn
/// together. The materials are kept by their ids alone, as
/// `scene::SharedImages` keeps its images, so a material that no blade uses
/// any more is let go with its textures, as after a change of area.
#[derive(Resource, Default)]
pub struct Looks {
    mesh: Option<Handle<Mesh>>,
    materials: HashMap<Look, AssetId<CapsuleMaterial>>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Look {
    glow: AssetId<Image>,
    core: AssetId<Image>,
    tint: Option<[u32; 3]>,
    part: Part,
}

impl Looks {
    pub fn mesh(&mut self, meshes: &mut dyn Shelf<Mesh>) -> Handle<Mesh> {
        self.mesh
            .get_or_insert_with(|| meshes.add(unit_box()))
            .clone()
    }

    /// The material of `part` for a blade with JA's `glow` and `core`
    /// textures, recoloured to KOTOR's `own` colour when it has one.
    pub fn material(
        &mut self,
        materials: &mut dyn Shelf<CapsuleMaterial>,
        (glow, core): (&Handle<Image>, &Handle<Image>),
        own: Option<[f32; 3]>,
        part: Part,
    ) -> Handle<CapsuleMaterial> {
        let look = Look {
            glow: glow.id(),
            core: core.id(),
            tint: own.map(|own| own.map(f32::to_bits)),
            part,
        };
        if let Some(handle) = self
            .materials
            .get(&look)
            .and_then(|&id| materials.handle_of(id))
        {
            return handle;
        }
        self.materials
            .retain(|_, &mut id| materials.get(id).is_some());
        let handle = materials.add(CapsuleMaterial {
            capsule: Capsule {
                tint: own.map_or(Vec4::ZERO, |own| Vec3::from_array(own).extend(1.0)),
                brightness: 1.0,
                part: part as u32,
                behind: asset_ja::UNIT,
                linear: 0,
            },
            glow: Some(glow.clone()),
            core: Some(core.clone()),
        });
        self.materials.insert(look, handle.id());
        handle
    }
}

/// What one part of one blade draws with.
#[derive(ShaderType, Clone, Copy, Debug, Default, PartialEq)]
pub struct Capsule {
    /// KOTOR's own colour that the textures are recoloured to, and 1 in `w`
    /// when they are (`BladeSpec::own`).
    pub tint: Vec4,
    /// How bright the part is drawn. Under Enhanced lighting this is
    /// `crate::spawn::BLADE_CORE_GLOW` or `crate::spawn::BLADE_GLOW`, and 1 under Classic.
    pub brightness: f32,
    /// The `Part` this draw is.
    pub part: u32,
    /// How far JA's core quad reached behind the emitter (metres). The
    /// core's texture runs from the tip to there.
    pub behind: f32,
    /// Non-zero when this draw writes directly into a single-sample linear HDR
    /// target (`HDR_GLOW` on `Part::Core` under Enhanced + `Msaa::Off`), so
    /// the fragment shader decodes gamma-space blade values to linear light.
    pub linear: u32,
}

/// Pipeline specialization key distinguishing the core (`HDR_GLOW`, bypassing
/// `legacy_blend`) from the outer glow (staying in `legacy_blend`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct CapsuleKey {
    pub core: bool,
}

impl From<&CapsuleMaterial> for CapsuleKey {
    fn from(material: &CapsuleMaterial) -> Self {
        Self {
            core: material.capsule.part == Part::Core as u32,
        }
    }
}

#[derive(Asset, TypePath, AsBindGroup, Clone, Debug, Default)]
#[bind_group_data(CapsuleKey)]
pub struct CapsuleMaterial {
    #[uniform(0)]
    pub capsule: Capsule,
    /// JA's glow sprite texture (`BladeSpec::glow`).
    #[texture(1)]
    #[sampler(2)]
    pub glow: Option<Handle<Image>>,
    /// JA's core texture (`BladeSpec::core`).
    #[texture(3)]
    #[sampler(4)]
    pub core: Option<Handle<Image>>,
}

impl Material for CapsuleMaterial {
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
        _layout: &MeshVertexBufferLayoutRef,
        key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        // The far faces, so that the box still shows with the eye inside it.
        // The depth tested is the one the shader writes.
        descriptor.primitive.cull_mode = Some(Face::Front);
        if let Some(fragment) = descriptor.fragment.as_mut() {
            if key.bind_group_data.core {
                fragment.shader_defs.push("HDR_GLOW".into());
            }
            for target in fragment.targets.iter_mut().flatten() {
                target.blend = material::blend(Surface::AddOne);
            }
        }
        if let Some(depth) = descriptor.depth_stencil.as_mut() {
            depth.depth_write_enabled = Some(false);
        }
        Ok(())
    }
}

/// The cube from -1 to 1 on each axis that every tube is drawn in.
pub fn unit_box() -> Mesh {
    Mesh::from(Cuboid::from_length(2.0))
}

/// The tag that tells the shader how long the guard around a blade's foot is
/// (`BladeSpec::guard`, metres). It is in tenths of a millimetre, which stays
/// clear of the high bits that mark other meshes' tags
/// (`kjk_game::shadows::OWNER_TAG`).
pub fn guard_tag(guard: f32) -> MeshTag {
    MeshTag::new((guard.clamp(0.0, 1.0) * 10_000.0).round() as u32)
}

/// Where `unit_box` sits for a tube `radius` around the line from `emitter`
/// to `tip`. Its z axis runs along the line, out to `radius` past each end.
/// The shader reads the line and the radius back from this transform.
pub fn placed(emitter: Vec3, tip: Vec3, radius: f32) -> Transform {
    let line = tip - emitter;
    let length = line.length();
    Transform {
        translation: (emitter + tip) * 0.5,
        rotation: Quat::from_rotation_arc(Vec3::Z, line.normalize_or(Vec3::Z)),
        scale: Vec3::new(radius, radius, length * 0.5 + radius),
    }
}
