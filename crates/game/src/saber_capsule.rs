//! A lightsaber blade drawn as two tubes of glowing haze around the blade's
//! line, a thin core and a wide glow (`saber_capsule.wesl`). They replace
//! JA's camera-facing glow sprites and core quad (`scene::draw_blades`),
//! which reached back past the emitter over the hilt and the hand and looked
//! flat seen down the blade. `KJK_SABER_BLADE=sprites` draws JA's sprites
//! again, to compare.
//!
//! For each pixel, the shader steps the eye's ray through a tube and adds up
//! its density, JA's core or glow texture by the distance from the line. Seen
//! from the side, this adds up to JA's core quad and glow sprites, with the
//! same widths, colours and softness, and a mod's own blade textures carry
//! over. Seen down the blade, the ray crosses more of each tube. The tubes
//! round over at the tip and fade out just behind the emitter, so no glow
//! reaches into the hilt.
//!
//! Each tube is its own draw, a unit cube that its transform scales around
//! the tube (`placed`). Its material changes only with the lighting. The
//! steps stop at the depth prepass's depth, so the emitter's metal and a hand
//! inside the glow hide the haze behind them. A lit blade asks for the
//! prepass (`need_depth`), and the shader reads its first sample under
//! multi-sample anti-aliasing. Each draw also writes the depth where the ray
//! enters its tube, so walls in front of the tube still hide it when the
//! prepass is empty.

use std::sync::OnceLock;

use bevy::asset::{load_internal_asset, uuid_handle};
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, Face, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError,
};
use bevy::shader::ShaderRef;

use crate::material::{self, Surface};
use crate::prepasses::{DeclarePrepassNeeds, DepthCoverage, Need, PrepassNeeds};

pub(crate) const SHADER: Handle<Shader> = uuid_handle!("3c9e1f42-7a58-4d06-9b2e-58d1c6a0e7f3");

/// The two draws of a blade. A pixel holds one depth, and the core and the
/// glow each need their own, where the ray enters its tube. The blade's
/// first centimetre can sit inside the emitter, with the core poking out of
/// the metal. With one depth for both, the metal hid the glow beside the
/// core it should wrap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
        load_internal_asset!(
            app,
            SHADER,
            "saber_capsule.wesl",
            crate::shader_checks::wesl
        );
        app.add_plugins(MaterialPlugin::<CapsuleMaterial>::default())
            .add_systems(Last, need_depth.in_set(DeclarePrepassNeeds));
    }
}

/// While a blade is lit, its tubes need the scene's depth. Without it, the
/// glow shines over the emitter's metal and the hand. The need follows
/// whether a blade is lit, not whether a camera sees it, so the prepass does
/// not switch on and off as a blade crosses the edge of the screen.
fn need_depth(
    mut needs: ResMut<PrepassNeeds>,
    tubes: Query<&Visibility, With<MeshMaterial3d<CapsuleMaterial>>>,
) {
    if tubes.iter().any(|shown| *shown != Visibility::Hidden) {
        needs.declare(
            "lightsaber blades",
            Need {
                depth: DepthCoverage::Full,
                normals: false,
                motion: false,
            },
        );
    }
}

/// What one part of one blade draws with.
#[derive(ShaderType, Clone, Copy, Debug, Default, PartialEq)]
pub struct Capsule {
    /// KOTOR's own colour that the textures are recoloured to, and 1 in `w`
    /// when they are (`BladeSpec::own`).
    pub tint: Vec4,
    /// How bright the part is drawn. Under Enhanced lighting this is
    /// `scene::BLADE_CORE_GLOW` or `scene::BLADE_GLOW`, and 1 under Classic.
    pub brightness: f32,
    /// The `Part` this draw is.
    pub part: u32,
    /// How far JA's core quad reached behind the emitter (metres). The
    /// core's texture runs from the tip to there.
    pub behind: f32,
}

#[derive(Asset, TypePath, AsBindGroup, Clone, Debug, Default)]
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
        _key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        // The far faces, so that the box still shows with the eye inside it.
        // The depth tested is the one the shader writes.
        descriptor.primitive.cull_mode = Some(Face::Front);
        if let Some(fragment) = descriptor.fragment.as_mut() {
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
