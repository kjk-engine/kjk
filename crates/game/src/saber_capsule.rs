//! A lightsaber blade drawn as a round capsule (`saber_capsule.wesl`), in
//! place of JA's camera-facing glow sprites and core quad
//! (`scene::draw_blades`). JA's sprites are flat cards on the blade's line:
//! the last ones and a larger one at the hilt reached back past the
//! emitter, so the glow showed around the hilt and over the hand, a thumb
//! across the blade cut the cards along a hard line, and seen down its
//! length the blade looked flat. `KJK_SABER_BLADE=sprites` draws JA's
//! sprites again, to compare.
//!
//! The blade is one box around the blade and its glow. For each pixel, the
//! shader finds where the eye's ray passes closest to the blade's line,
//! from the emitter to the tip, and draws the blade from JA's own textures
//! as JA's quads showed them. The core is the core texture across the
//! blade by the distance from the line, as JA's core quad showed it across
//! its width. The glow is the sum of JA's glow sprites along the blade,
//! each the glow texture by the distance from its centre, at a few points
//! near the ray. So seen from the side the blade is JA's, with the same
//! widths, colours and softness, and a mod's own blade textures carry over.
//! Seen from any other side it stays round, the end at the emitter too, and
//! the glow fades out just behind the emitter instead of reaching back over
//! the hilt and the hand.
//!
//! The shader reads the depth prepass and hides the core behind what is
//! nearer, and fades the glow where something stands in front of the
//! blade's nearest point. A thumb across the blade then cuts the core along
//! its real shape, and the glow fades over it smoothly. The blade asks for
//! no prepass of its own. The box is also depth tested, at the nearest
//! depth the shader could show, because the prepass is empty when the GPU
//! load check drops it. A camera without a single-sampled prepass
//! (multi-sample anti-aliasing, or no effect that needs it) tests the depth
//! of the core or of the glow's nearest point.

use std::sync::OnceLock;

use bevy::asset::{RenderAssetUsages, load_internal_asset, uuid_handle};
use bevy::mesh::{Indices, MeshVertexBufferLayoutRef, PrimitiveTopology};
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, Face, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError,
};
use bevy::shader::ShaderRef;

use crate::material::{self, Surface};

pub(crate) const SHADER: Handle<Shader> = uuid_handle!("3c9e1f42-7a58-4d06-9b2e-58d1c6a0e7f3");

/// How far behind the emitter, in glow sprite radii, the glow fades out:
/// JA's sprites reached a radius back over the hilt and the hand. Our
/// chosen value.
pub const BEHIND_EMITTER: f32 = 0.35;

/// Whether blades are drawn as capsules: unless `KJK_SABER_BLADE=sprites`.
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
        app.add_plugins(MaterialPlugin::<CapsuleMaterial>::default());
    }
}

/// One blade's capsule, in Bevy world space (metres).
#[derive(ShaderType, Clone, Copy, Debug, Default, PartialEq)]
pub struct Capsule {
    /// The emitter, and the half width of JA's core quad.
    pub emitter: Vec4,
    /// The tip, and the radius of JA's glow sprites.
    pub tip: Vec4,
    /// KOTOR's own colour the textures are recoloured to, and 1 when they
    /// are (`BladeSpec::own`).
    pub tint: Vec4,
    /// x: the core's brightness, y: the glow's (`scene::BLADE_CORE_GLOW`
    /// and `scene::BLADE_GLOW` under Enhanced), z: `BEHIND_EMITTER`, w: how
    /// far JA's core quad reached behind the emitter (metres).
    pub scale: Vec4,
    /// x: how many times thicker the blade is drawn while it grows or
    /// shrinks (`scene::draw_blades`).
    pub growth: Vec4,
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
        // The far faces, so the box shows with the eye inside it. The
        // shader's own depth is tested: the prepass can be empty (a coverage
        // of none, `prepasses::DepthCoverage`), and walls would not hide the
        // blade then.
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

/// The box around a blade from `origin` to `tip` and its glow (`reach`
/// metres around it), relative to `mid`, its faces turned outward.
pub fn box_mesh(origin: Vec3, tip: Vec3, reach: f32, mid: Vec3) -> Mesh {
    let along = (tip - origin).normalize_or(Vec3::Z);
    let (side, up) = along.any_orthonormal_pair();
    let ends = [origin - along * reach, tip + along * reach];
    let corners: Vec<Vec3> = (0..8)
        .map(|i| {
            let end = ends[i & 1];
            let s = if i & 2 == 0 { -reach } else { reach };
            let u = if i & 4 == 0 { -reach } else { reach };
            end + side * s + up * u - mid
        })
        .collect();
    let centre = (ends[0] + ends[1]) * 0.5 - mid;
    // Each face by its four corners, in order around it.
    let faces = [
        [0, 2, 6, 4],
        [1, 3, 7, 5],
        [0, 1, 5, 4],
        [2, 3, 7, 6],
        [0, 1, 3, 2],
        [4, 5, 7, 6],
    ];
    let mut indices = Vec::with_capacity(36);
    for face in faces {
        let [a, b, c, d] = face.map(|i| corners[i]);
        let normal = (b - a).cross(c - a);
        let outward = (a + b + c + d) * 0.25 - centre;
        let quad = if normal.dot(outward) >= 0.0 {
            face
        } else {
            [face[0], face[3], face[2], face[1]]
        };
        indices.extend([quad[0], quad[1], quad[2], quad[0], quad[2], quad[3]].map(|i| i as u32));
    }
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    );
    mesh.insert_attribute(
        Mesh::ATTRIBUTE_POSITION,
        corners.iter().map(|c| c.to_array()).collect::<Vec<_>>(),
    );
    mesh.insert_indices(Indices::U32(indices));
    mesh
}
