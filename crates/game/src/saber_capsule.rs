//! A lightsaber blade drawn as two tubes of glowing haze
//! (`saber_capsule.wesl`), in place of JA's camera-facing glow sprites and
//! core quad (`scene::draw_blades`). JA's sprites are flat cards on the
//! blade's line: the last ones and a larger one at the hilt reached back
//! past the emitter, so the glow showed around the hilt and over the hand,
//! a thumb across the blade cut the cards along a hard line, and seen down
//! its length the blade looked flat. `KJK_SABER_BLADE=sprites` draws JA's
//! sprites again, to compare.
//!
//! The blade is a thin core and a wide glow around the blade's line, from
//! the emitter to the tip. For each pixel the shader steps the eye's ray
//! through each tube and adds up its density: JA's core or glow texture by
//! the distance from the line. Seen from the side this adds up to JA's core
//! quad and glow sprites, with the same widths, colours and softness, and a
//! mod's own blade textures carry over. Seen down the blade the ray crosses
//! more of each tube, and the tubes round over at the tip and the emitter.
//! Nothing glows behind the emitter, so no glow reaches into the hilt.
//!
//! The steps stop at what the depth prepass holds nearer, so the hilt and
//! the hand hide the parts of the tubes behind them and leave the parts in
//! front. A lit blade asks for the prepass (`need_depth`), and the shader
//! reads its first sample under multi-sample anti-aliasing. Each tube is
//! also drawn on its own and depth tested where the ray enters it (`Part`),
//! because the prepass is empty when the GPU load check drops it.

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
use crate::prepasses::{DeclarePrepassNeeds, DepthCoverage, Need, PrepassNeeds};

pub(crate) const SHADER: Handle<Shader> = uuid_handle!("3c9e1f42-7a58-4d06-9b2e-58d1c6a0e7f3");

/// The two draws of a blade. A pixel holds one depth, and the core and the
/// glow each need their own: where the ray enters its tube. A blade's first
/// centimetre can sit inside the emitter, with the core poking out of the
/// metal. One depth for both then cut the glow off at the metal, beside the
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
        app.add_plugins(MaterialPlugin::<CapsuleMaterial>::default())
            .add_systems(Last, need_depth.in_set(DeclarePrepassNeeds));
    }
}

/// While a blade is lit, the glow's shell needs the scene's depth to stop at
/// what stands in front of it, such as the hilt and the hand.
fn need_depth(
    mut needs: ResMut<PrepassNeeds>,
    blades: Query<&ViewVisibility, With<MeshMaterial3d<CapsuleMaterial>>>,
) {
    if blades.iter().any(|seen| seen.get()) {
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
    /// and `scene::BLADE_GLOW` under Enhanced), z: unused, w: how far JA's
    /// core quad reached behind the emitter (metres).
    pub scale: Vec4,
    /// x: the `Part` this draw is.
    pub part: Vec4,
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
