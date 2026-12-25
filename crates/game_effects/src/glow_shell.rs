//! A character's meshes drawn again over themselves, as the game's
//! executable does for two of its `ProgFX` (read off the Mac build), each
//! shell sharing its mesh and skin (`glow_shell.wesl`):
//!
//! - A glow (1401 to 1426: the energy shields, the Force powers' flashes,
//!   carbonite, stealth): each vertex pushed `PUSH_M` out along its normal,
//!   with the glow's texture by the meshes' own UVs (a flip-book, played at
//!   its rate), blended as the texture's TXI says (every one of them
//!   additive). Each shell is a child of the mesh it covers.
//! - A distortion (1800: `VFX_DUR_DISTORTION`, Stealth Mode's look, a
//!   cloak's removal): the executable draws the character's meshes into its
//!   stencil only (colour writes off) and its frame buffer pass shows the
//!   scene there displaced by its ring texture, so the character is a
//!   ripple in what is behind it. Here the meshes are hidden and their
//!   shells, beside them, show the scene behind (Bevy's view transmission
//!   texture) displaced by the same rings (`ring_distort.wesl`).
//! - A hologram (KOTOR 2's creatures whose template sets `Hologram`): as
//!   TSL's executable draws one, each mesh is drawn in its place by its
//!   hologram programs, not lit. The fragment program takes the luminance
//!   of the mesh's own texture (weights 0.30, 0.59 and 0.11, its
//!   `program.env[7]`) times the filter texture `Holotex`, and the filter's
//!   alpha. The vertex program samples the filter at the vertex's world
//!   height (`v`) and at the length of its world x and z (`u`), in metres,
//!   so the filter's rows lie as horizontal scan lines on the figure. The pass blends `GL_ONE, GL_SRC_ALPHA`: the
//!   colour is added, and what is behind is dimmed by the filter's alpha.

use asset_odyssey::texture::{Blending, TextureIr};
use bevy::camera::primitives::Aabb;
use bevy::camera::visibility::{DynamicSkinnedMeshBounds, NoAutoAabb, NoFrustumCulling};
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::mesh::skinning::SkinnedMesh;
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, BlendComponent, BlendFactor, BlendOperation, BlendState, ColorWrites,
    RenderPipelineDescriptor, SpecializedMeshPipelineError,
};
use bevy::render::storage::ShaderBuffer;
use bevy::shader::ShaderRef;

use game_render::material::{self, OdysseyMaterial};
use kjk_game::scene;
use kjk_game::surface::Surface;

/// The glow shells' shader, one of the effects' (`effects::SYSTEM`). Its
/// reads of the sway buffer clamp their index.
pub(crate) const SHADER_FILE: kjk_game::shader_checks::SystemShader =
    kjk_game::system_shader!("glow_shell.wesl", clamped = ["sway["]);
pub(crate) const SHADER: Handle<Shader> = SHADER_FILE.handle();

/// How far a glow's shell stands out of its mesh (metres): the game's
/// vertex program's `program.env[12].x`.
pub const PUSH_M: f32 = 0.02;

pub struct GlowShellPlugin;

impl Plugin for GlowShellPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(MaterialPlugin::<GlowMaterial>::default());
        game_render::extract_gates::gate_material::<GlowMaterial>(app);
        game_render::legacy_blend::copy_blends_of(&SHADER);
        game_render::warmup::register_stand_ins(app, "glow", 1, glow_stand_in);
        game_render::warmup::register_over_characters(
            app,
            game_render::warmup::OverCharacters {
                mesh: glows_over_mesh,
                any: glows_over_any,
            },
        );
        app.add_systems(
            PostUpdate,
            mark_for_warmup.before(game_render::warmup::Learned),
        );
        app.add_systems(
            Update,
            count_glows
                .after(kjk_game::scene_view::AssetsCounted)
                .before(console::ConsoleQueue),
        );
        app.add_systems(
            Update,
            game_render::vram_pressure::rebind_material::<GlowMaterial>
                .after(game_render::vram_pressure::rebind_replaced),
        );
    }
}

impl game_render::vram_pressure::SamplesImages for GlowMaterial {
    fn samples_any(&self, ids: &[AssetId<Image>]) -> bool {
        [&self.texture, &self.filter]
            .into_iter()
            .flatten()
            .any(|image| ids.contains(&image.id()))
    }
}

#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
#[bind_group_data(GlowKey)]
pub struct GlowMaterial {
    /// x: how far the shell stands out (metres), y: 1 for a distortion
    /// (none for a glow), z: a mark's (drawn within its square only), w: 1
    /// for a hologram (`texture` the mesh's own, `filter` the hologram
    /// filter).
    #[uniform(0)]
    push: Vec4,
    #[texture(1)]
    #[sampler(2)]
    texture: Option<Handle<Image>>,
    /// What its texture is multiplied by (a mark's stage's `rgbGen` and
    /// `alphaGen`, `body_marks`); white for a shell.
    #[uniform(3)]
    pub tint: Vec4,
    /// A hologram's filter texture (`Holotex`).
    #[texture(4)]
    #[sampler(5)]
    filter: Option<Handle<Image>>,
    #[storage(6, read_only, visibility(vertex))]
    sway: Handle<ShaderBuffer>,
    surface: Surface,
    /// A hologram's depth shell (`Glow::hologram_material`): drawn with the
    /// opaque meshes, writing depth and no colour.
    depth_only: bool,
    /// A surface of the scene in the glow's mask (`GlowMaterial::occluder`):
    /// drawn with the opaque meshes, writing depth and its colour, unblended.
    solid: bool,
    /// Drawn into the target glow's mask (`target_glow`): its tint's red
    /// and green as they are, and its blue and alpha times how far the
    /// surface is from the camera (metres).
    mask: bool,
}

impl GlowMaterial {
    fn distorts(&self) -> bool {
        self.push.y > 0.0
    }

    fn hologram(&self) -> bool {
        self.push.w > 0.0
    }

    /// One material for each pipeline a shell can take over a mesh. The
    /// pipeline warm-up (`warmup`) draws them. They are a glow or a mark
    /// blended as each surface, a distortion, and a hologram's shell and its
    /// depth shell.
    pub(crate) fn stand_ins() -> Vec<GlowMaterial> {
        let shell = |push: Vec4, surface: Surface, depth_only: bool| GlowMaterial {
            push,
            texture: None,
            tint: Vec4::ONE,
            filter: None,
            sway: kjk_game::dangly::SWAY,
            surface,
            depth_only,
            solid: false,
            mask: false,
        };
        let glow = Vec4::new(PUSH_M, 0.0, 0.0, 0.0);
        let hologram = Vec4::new(0.0, 0.0, 0.0, 1.0);
        Surface::ALL
            .iter()
            .map(|&surface| shell(glow, surface, false))
            .chain([
                shell(Vec4::new(0.0, 1.0, 0.0, 0.0), Surface::Blend, false),
                shell(hologram, Surface::Blend, false),
                shell(hologram, Surface::Blend, true),
            ])
            .collect()
    }

    /// Index into `GlowMaterial::stand_ins()` for pipeline warm-up.
    pub(crate) fn warmup_index(&self) -> Option<usize> {
        if self.solid || self.mask {
            None
        } else if self.distorts() {
            Some(Surface::ALL.len())
        } else if self.hologram() {
            Some(Surface::ALL.len() + if self.depth_only { 2 } else { 1 })
        } else {
            Surface::ALL.iter().position(|&s| s == self.surface)
        }
    }

    /// A target's outline in the glow's mask (`target_glow`): the mesh as
    /// it is drawn, not pushed out, added to what the mask holds: `tint`'s
    /// red and green as they are, its blue times the surface's distance from
    /// the camera. Hidden behind the scene's surfaces (`occluder`), it shows
    /// only where the target is seen.
    pub fn silhouette(tint: Vec4) -> GlowMaterial {
        GlowMaterial {
            push: Vec4::ZERO,
            texture: None,
            tint,
            filter: None,
            surface: Surface::AddOne,
            depth_only: false,
            solid: false,
            mask: true,
            sway: kjk_game::dangly::SWAY,
        }
    }

    /// A surface of the scene that is not the target, in the glow's mask
    /// (`target_glow`): the mesh as it is drawn, opaque, writing depth and,
    /// in the mask's alpha, its distance from the camera. The target's
    /// outline is hidden behind it, and the glow is not painted over a
    /// surface nearer than the outline it comes from, so it never shows in
    /// front of a wall or of someone standing before the target.
    pub fn occluder() -> GlowMaterial {
        GlowMaterial {
            push: Vec4::ZERO,
            texture: None,
            tint: Vec4::new(0.0, 0.0, 0.0, 1.0),
            filter: None,
            surface: Surface::Blend,
            depth_only: false,
            solid: true,
            mask: true,
            sway: kjk_game::dangly::SWAY,
        }
    }

    /// This mask material cut where a see-through surface is (`cut`, the
    /// alpha of `texture` at or under which nothing is drawn), as the scene
    /// draws it (`OdysseyMaterial::alpha_cut`).
    pub fn cut_by(self, texture: Handle<Image>, cut: f32) -> GlowMaterial {
        GlowMaterial {
            push: Vec4::new(0.0, 0.0, cut, 0.0),
            texture: Some(texture),
            ..self
        }
    }

    /// A mark's stage (`body_marks`): `texture` by the mark's own UVs,
    /// `push` metres out of the skin it lies on, blended as `surface`.
    pub fn mark(texture: Handle<Image>, push: f32, surface: Surface) -> GlowMaterial {
        GlowMaterial {
            push: Vec4::new(push, 0.0, 1.0, 0.0),
            texture: Some(texture),
            tint: Vec4::ONE,
            filter: None,
            surface,
            depth_only: false,
            solid: false,
            mask: false,
            sway: kjk_game::dangly::SWAY,
        }
    }
}

/// The weights TSL's hologram fragment programs take a texel's luminance
/// by (`program.env[7]`).
pub const HOLOGRAM_LUMINANCE: [f32; 3] = [0.30, 0.59, 0.11];

/// What a shell's pipeline depends on: its blend.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct GlowKey {
    surface: Surface,
    hologram: bool,
    distorts: bool,
    depth_only: bool,
    solid: bool,
    mask: bool,
}

impl From<&GlowMaterial> for GlowKey {
    fn from(material: &GlowMaterial) -> GlowKey {
        GlowKey {
            surface: material.surface,
            hologram: material.hologram(),
            distorts: material.distorts(),
            depth_only: material.depth_only,
            solid: material.solid,
            mask: material.mask,
        }
    }
}

impl Material for GlowMaterial {
    fn vertex_shader() -> ShaderRef {
        ShaderRef::Handle(SHADER)
    }

    fn fragment_shader() -> ShaderRef {
        ShaderRef::Handle(SHADER)
    }

    fn reads_view_transmission_texture(&self) -> bool {
        self.distorts()
    }

    /// A distortion in the transmissive phase, drawn over the whole scene
    /// (`heat_haze::draw_after_transparent`); `specialize` sets its blend.
    fn alpha_mode(&self) -> AlphaMode {
        if self.distorts() || self.depth_only || self.solid {
            AlphaMode::Opaque
        } else {
            AlphaMode::Add
        }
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
        layout: &MeshVertexBufferLayoutRef,
        key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        if kjk_game::dangly::slot_attribute(descriptor, layout)? {
            descriptor.vertex.shader_defs.push("DANGLY".into());
        } else if kjk_game::dangly::cloth_attribute(descriptor, layout)? {
            descriptor.vertex.shader_defs.push("CLOTH".into());
        }
        descriptor.primitive.cull_mode = None;
        let depth_only = key.bind_group_data.depth_only;
        // A distortion is opaque by its alpha mode but draws in the
        // transmissive pass. A depth-only shell and a solid surface are
        // opaque and draw in the opaque pass.
        if key.bind_group_data.distorts
            && descriptor.label.as_deref() == Some("opaque_mesh_pipeline")
        {
            descriptor.label = Some(kjk_game::detail_normals::TRANSMISSIVE_LABEL.into());
        }
        let solid = key.bind_group_data.solid;
        if let Some(fragment) = descriptor.fragment.as_mut() {
            if key.bind_group_data.mask {
                fragment.shader_defs.push("GLOW_MASK".into());
            }
            for target in fragment.targets.iter_mut().flatten() {
                if depth_only {
                    target.blend = None;
                    target.write_mask = ColorWrites::empty();
                    continue;
                }
                if solid {
                    target.blend = None;
                    continue;
                }
                // A target's silhouette in the mask keeps the most of what its
                // faces write, not their sum: the faces in front and behind and
                // the meshes over each other (body, head, armour) write 1 where
                // one would, so the resolved mask is the outline's cover and
                // the glow fades from its edge (`ui_composite.wesl`).
                if key.bind_group_data.mask {
                    let most = BlendComponent {
                        src_factor: BlendFactor::One,
                        dst_factor: BlendFactor::One,
                        operation: BlendOperation::Max,
                    };
                    target.blend = Some(BlendState {
                        color: most,
                        alpha: most,
                    });
                    continue;
                }
                target.blend = match key.bind_group_data.hologram {
                    true => Some(game_render::legacy_blend::hologram_blend()),
                    false => material::blend(key.bind_group_data.surface),
                };
            }
        }
        if let Some(depth) = descriptor.depth_stencil.as_mut() {
            depth.depth_write_enabled = Some(depth_only || solid);
        }
        Ok(())
    }
}

/// The scene's meshes: each one's mesh, material, skin, parent, and bounds.
pub type SceneMeshes<'w, 's> = Query<
    'w,
    's,
    (
        &'static Mesh3d,
        &'static MeshMaterial3d<OdysseyMaterial>,
        Option<&'static SkinnedMesh>,
        &'static ChildOf,
        Option<&'static kjk_game::fixed_bounds::FixedBox>,
        Option<&'static Aabb>,
        Option<&'static DynamicSkinnedMeshBounds>,
        Option<&'static game_render::mesh_shapes::HeldSkin>,
    ),
    (
        Without<game_render::warmup::StandIn>,
        Without<game_render::motion_proxy::MotionProxy>,
    ),
>;

/// A mesh distortions hid: how it was shown before the first, and how many
/// hide it now (one ending while another lasts leaves it hidden).
#[derive(Component)]
struct Shrouded {
    was: Visibility,
    by: u32,
}

/// A glow or distortion on a character: its material, its texture's frames
/// and rate, the shells it has put over the character's meshes (the mesh,
/// the shell), and the meshes a distortion hid.
pub struct Glow {
    distorts: bool,
    /// A hologram's filter texture: each mesh gets a material of its own
    /// texture and this filter, drawn in its place.
    hologram: Option<Handle<Image>>,
    material: Handle<GlowMaterial>,
    frames: Vec<Handle<Image>>,
    fps: f32,
    shells: Vec<(Entity, Entity)>,
    hidden: Vec<Entity>,
}

impl Glow {
    fn of(material: Handle<GlowMaterial>, (frames, fps): scene::Frames) -> Glow {
        Glow {
            distorts: false,
            hologram: None,
            material,
            frames,
            fps,
            shells: Vec::new(),
            hidden: Vec::new(),
        }
    }

    /// A glow of `texture`, drawn with its `frames` (`scene::texture_frames`).
    pub fn new(
        texture: &TextureIr,
        frames: scene::Frames,
        materials: &mut Assets<GlowMaterial>,
    ) -> Glow {
        Glow::blended(texture.facts.blending, frames, materials)
    }

    /// A glow of a texture whose TXI blends as `blending`, drawn with its
    /// `frames` (`scene::texture_frames`).
    pub fn blended(
        blending: Blending,
        (frames, fps): scene::Frames,
        materials: &mut Assets<GlowMaterial>,
    ) -> Glow {
        // The game blends the shell pass by its texture's TXI (its blend
        // table): additive `GL_SRC_ALPHA, GL_ONE` (every glow's), punch-
        // through `GL_ONE, GL_ZERO`, else `GL_SRC_ALPHA,
        // GL_ONE_MINUS_SRC_ALPHA`.
        let surface = match blending {
            Blending::Additive => Surface::Lighten,
            Blending::PunchThrough => Surface::Opaque,
            Blending::Default => Surface::Blend,
        };
        let material = materials.add(GlowMaterial {
            push: Vec4::new(PUSH_M, 0.0, 0.0, 0.0),
            texture: Some(frames[0].clone()),
            tint: Vec4::ONE,
            filter: None,
            surface,
            depth_only: false,
            solid: false,
            mask: false,
            sway: kjk_game::dangly::SWAY,
        });
        Glow::of(material, (frames, fps))
    }

    /// A distortion (ProgFX 1800: effect 8000, Stealth Mode's look) as the
    /// executable draws it: its meshes hidden, and shells in their place
    /// showing the scene behind, displaced by the executable's ring texture.
    pub fn distortion(materials: &mut Assets<GlowMaterial>) -> Glow {
        let material = materials.add(GlowMaterial {
            push: Vec4::new(0.0, 1.0, 0.0, 0.0),
            texture: None,
            tint: Vec4::ONE,
            filter: None,
            surface: Surface::Blend,
            depth_only: false,
            solid: false,
            mask: false,
            sway: kjk_game::dangly::SWAY,
        });
        Glow {
            distorts: true,
            ..Glow::of(material, (Vec::new(), 0.0))
        }
    }

    /// A hologram as TSL's executable draws one: every mesh hidden, and in
    /// its place a shell drawn by the hologram pass, with the mesh's own
    /// texture and `filter` (the executable's `Holotex`).
    pub fn hologram(filter: Handle<Image>) -> Glow {
        Glow {
            distorts: true,
            hologram: Some(filter),
            ..Glow::of(Handle::default(), (Vec::new(), 0.0))
        }
    }

    /// The material of a hologram's shell over a mesh whose texture is
    /// `texture`. Each mesh gets two shells. The depth shell (`depth_only`)
    /// is drawn first, with the opaque meshes, and writes only depth. The
    /// hologram pass then draws only the surface nearest the camera, as the
    /// executable does. The back of the head and the inside of the mouth no
    /// longer show through the face.
    fn hologram_material(&self, texture: Option<Handle<Image>>, depth_only: bool) -> GlowMaterial {
        GlowMaterial {
            push: Vec4::new(0.0, 0.0, 0.0, 1.0),
            texture,
            tint: Vec4::ONE,
            filter: self.hologram.clone(),
            surface: Surface::Blend,
            depth_only,
            solid: false,
            mask: false,
            sway: kjk_game::dangly::SWAY,
        }
    }

    /// Whether it is a hologram's (`Glow::hologram`).
    pub fn is_hologram(&self) -> bool {
        self.hologram.is_some()
    }

    /// Covers every solid mesh under `root` not covered yet (a head or a
    /// weapon put on since included): a shell sharing its mesh and skin, a
    /// glow's under the mesh, a distortion's beside it with the mesh hidden.
    /// Its own shells are not meshes of the scene's material.
    pub fn cover(
        &mut self,
        root: Entity,
        (children, meshes, mesh_assets, shapes): (
            &Query<&Children>,
            &SceneMeshes,
            &Assets<Mesh>,
            Option<&game_render::mesh_shapes::Shapes>,
        ),
        (odyssey, glows): (&Assets<OdysseyMaterial>, &mut Assets<GlowMaterial>),
        commands: &mut Commands,
    ) {
        for entity in std::iter::once(root).chain(children.iter_descendants(root)) {
            let Ok((mesh, made, skin, parent, fixed_box, aabb, dyn_bounds, held_skin)) =
                meshes.get(entity)
            else {
                continue;
            };
            let skin = game_render::mesh_shapes::skin_for_copy(
                mesh_assets,
                shapes,
                &mesh.0,
                skin,
                held_skin,
            );
            if skin.is_none()
                && game_render::mesh_shapes::is_jointed(mesh_assets, shapes, &mesh.0) == Some(true)
            {
                continue;
            }
            let source_bound = fixed_box.map(|b| b.0).or_else(|| aabb.copied());
            let follow_bones = dyn_bounds.is_some() && skin.is_some();
            let made = odyssey.get(&made.0);
            // A hologram covers every mesh: the executable draws all of a
            // hologram's parts by its hologram pass.
            let solid = made.is_some_and(|made| made.surface.is_opaque());
            let wanted = solid || self.hologram.is_some();
            if !wanted || self.shells.iter().any(|(covered, _)| *covered == entity) {
                continue;
            }
            let materials = match &self.hologram {
                Some(_) => {
                    let texture = made.and_then(|made| made.base.clone());
                    [true, false]
                        .map(|depth_only| {
                            glows.add(self.hologram_material(texture.clone(), depth_only))
                        })
                        .to_vec()
                }
                None => vec![self.material.clone()],
            };
            for material in materials {
                self.shell(
                    entity,
                    (mesh, skin, parent, source_bound, follow_bones),
                    material,
                    commands,
                );
            }
        }
    }

    /// One shell over `entity`'s mesh, drawn with `material`.
    fn shell(
        &mut self,
        entity: Entity,
        (mesh, skin, parent, source_bound, follow_bones): (
            &Mesh3d,
            Option<&SkinnedMesh>,
            &ChildOf,
            Option<Aabb>,
            bool,
        ),
        material: Handle<GlowMaterial>,
        commands: &mut Commands,
    ) {
        let mut shell = commands.spawn((
            Mesh3d(mesh.0.clone()),
            MeshMaterial3d(material),
            Transform::IDENTITY,
        ));
        if let Some(bound) = source_bound {
            let expanded = Aabb {
                center: bound.center,
                half_extents: (Vec3::from(bound.half_extents) + Vec3::splat(0.05)).into(),
            };
            shell.insert((expanded, NoAutoAabb));
            if follow_bones {
                shell.insert(DynamicSkinnedMeshBounds);
            }
        } else {
            shell.insert(NoFrustumCulling);
        }
        if let Some(skin) = skin {
            shell.insert(skin.clone());
        }
        let shell = shell.id();
        if self.distorts {
            commands.entity(parent.parent()).add_child(shell);
            commands
                .entity(entity)
                .queue_silenced(|mut mesh: EntityWorldMut| {
                    if let Some(mut shrouded) = mesh.get_mut::<Shrouded>() {
                        shrouded.by += 1;
                    } else {
                        let was = mesh.get::<Visibility>().copied();
                        mesh.insert((
                            Shrouded {
                                was: was.unwrap_or(Visibility::Inherited),
                                by: 1,
                            },
                            Visibility::Hidden,
                        ));
                    }
                });
            self.hidden.push(entity);
        } else {
            commands.entity(entity).add_child(shell);
        }
        self.shells.push((entity, shell));
    }

    /// How many shells it has put on.
    pub fn shells(&self) -> usize {
        self.shells.len()
    }

    /// Shows its texture's frame `seconds` into the glow.
    pub fn play(&self, seconds: f32, materials: &mut Assets<GlowMaterial>) {
        if self.frames.len() < 2 {
            return;
        }
        let wanted =
            &self.frames[game_render::spawn::flipbook_frame(self.frames.len(), self.fps, seconds)];
        if materials
            .get(&self.material)
            .is_some_and(|material| material.texture.as_ref() != Some(wanted))
            && let Some(mut material) = materials.get_mut(&self.material)
        {
            material.texture = Some(wanted.clone());
        }
    }

    /// Its shells gone (those whose meshes went took theirs with them), the
    /// meshes it hid shown as they were once no other distortion hides them.
    pub fn remove(&self, commands: &mut Commands) {
        for &(_, shell) in &self.shells {
            commands.entity(shell).try_despawn();
        }
        for &mesh in &self.hidden {
            commands
                .entity(mesh)
                .queue_silenced(|mut mesh: EntityWorldMut| {
                    let Some(mut shrouded) = mesh.get_mut::<Shrouded>() else {
                        return;
                    };
                    shrouded.by -= 1;
                    if shrouded.by == 0 {
                        let was = shrouded.was;
                        mesh.remove::<Shrouded>().insert(was);
                    }
                });
        }
    }
}

/// The probes of the hologram look (`kjk sim probes`, group "holograms"):
/// a hologram's shell material is drawn by the hologram pass, blended
/// `GL_ONE, GL_SRC_ALPHA`, through its filter; a glow's is not.
#[cfg(feature = "probes")]
pub fn hologram_probes() -> sim::probe::Checks {
    use sim::probe::check;
    let filter = Handle::<Image>::default();
    let glow = Glow::hologram(filter.clone());
    let shell = glow.hologram_material(None, false);
    let key = GlowKey::from(&shell);
    let mark = GlowMaterial::mark(Handle::default(), 0.0, Surface::Blend);
    let blend = key.hologram.then(game_render::legacy_blend::hologram_blend);
    vec![
        (
            "a hologram's shell takes the hologram pass and its filter",
            check(
                glow.is_hologram() && shell.hologram() && shell.filter == Some(filter),
                format!("push {:?}", shell.push),
            ),
        ),
        (
            "the hologram pass adds its colour and dims what is behind by its alpha",
            check(
                blend.is_some_and(|blend| {
                    blend.color.src_factor == BlendFactor::One
                        && blend.color.dst_factor == BlendFactor::SrcAlpha
                }),
                format!("{blend:?}"),
            ),
        ),
        (
            "a mark is no hologram",
            check(!GlowKey::from(&mark).hologram, String::new()),
        ),
    ]
}

/// The glow materials, counted in the dump's `assets` (`scene_view::add_asset_count`).
fn count_glows(materials: Res<Assets<GlowMaterial>>, facts: Option<ResMut<console::DumpFacts>>) {
    let Some(mut facts) = facts.filter(|facts| facts.wanted()) else {
        return;
    };
    kjk_game::scene_view::add_asset_count(&mut facts, "glow_materials", materials.len());
}

/// The kinds of the warm-up's pairs of a glow, one for each
/// `GlowMaterial::warmup_index`: each surface, the distortion, and the
/// hologram drawn and depth-only.
const GLOW_KINDS: [&[&str]; Surface::ALL.len() + 3] = [
    &["glow 0"],
    &["glow 1"],
    &["glow 2"],
    &["glow 3"],
    &["glow 4"],
    &["glow 5"],
    &["glow 6"],
    &["glow 7"],
    &["glow 8"],
    &["glow 9"],
    &["glow 10"],
    &["glow 11"],
    &["glow 12"],
];

/// A glow mesh that is new, or whose material changed.
type NewGlowMeshes = Or<(Added<Mesh3d>, Changed<MeshMaterial3d<GlowMaterial>>)>;

/// Marks each glow mesh with its warm-up kind (`GLOW_KINDS`), as its
/// material says, so that the warm-up compiles its pipeline.
fn mark_for_warmup(
    mut commands: Commands,
    glows: Res<Assets<GlowMaterial>>,
    meshes: Query<(Entity, &MeshMaterial3d<GlowMaterial>), NewGlowMeshes>,
) {
    for (entity, material) in &meshes {
        let kinds = glows
            .get(&material.0)
            .and_then(GlowMaterial::warmup_index)
            .and_then(|index| GLOW_KINDS.get(index));
        match kinds {
            Some(&kinds) => {
                commands
                    .entity(entity)
                    .try_insert(game_render::warmup::WarmupMesh(kinds));
            }
            None => {
                commands
                    .entity(entity)
                    .try_remove::<game_render::warmup::WarmupMesh>();
            }
        }
    }
}

/// Gives a warm-up stand-in of the pairs `glow <index>` its material.
fn glow_stand_in(words: &[&str], entity: Entity, world: &mut World) {
    let Some(template) = words
        .first()
        .and_then(|word| word.parse::<usize>().ok())
        .and_then(|index| GlowMaterial::stand_ins().into_iter().nth(index))
    else {
        return;
    };
    let material = world.resource_mut::<Assets<GlowMaterial>>().add(template);
    world.entity_mut(entity).insert(MeshMaterial3d(material));
}

/// The index of the glow drawn over a surface `surface` (`GLOW_KINDS`).
fn glow_index(surface: Surface) -> Option<usize> {
    Surface::ALL.iter().position(|&known| known == surface)
}

/// The glow a character's mesh of the shape `shape` may wear later (a
/// Force or shield shell), for the warm-up.
fn glows_over_mesh(shape: &str) -> Vec<String> {
    glow_index(Surface::Lighten)
        .map(|index| format!("glow {index} {shape}"))
        .into_iter()
        .collect()
}

/// The glows any area with characters may draw later, for the warm-up: the
/// shell over a rigid character mesh of the shape `rigid`, and the blended
/// and added glows over a skinned one.
fn glows_over_any(rigid: &str) -> Vec<String> {
    let mut pairs = Vec::new();
    if let Some(index) = glow_index(Surface::Lighten) {
        pairs.push(format!("glow {index} {rigid}"));
    }
    for surface in [Surface::Blend, Surface::AddOne] {
        if let Some(index) = glow_index(surface) {
            pairs.push(format!(
                "glow {index} triangles skinned position,normal,uv0,joints,weights"
            ));
        }
    }
    pairs
}

/// `kjk sim probes`' group for glow shells (`glow shells`).
#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    vec![(
        "glow shells never copy HeldSkin onto a rigid mesh and copy it onto a jointed mesh",
        held_skin_cover_probe(),
    )]
}

#[cfg(feature = "probes")]
#[allow(clippy::type_complexity)]
fn held_skin_cover_probe() -> Result<String, String> {
    use bevy::asset::RenderAssetUsages;
    use bevy::ecs::system::SystemState;
    use bevy::mesh::{Indices, PrimitiveTopology, VertexAttributeValues};

    let make_mesh = |joints: bool| {
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD,
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, vec![[0.0f32; 3]; 3]);
        if joints {
            mesh.insert_attribute(
                Mesh::ATTRIBUTE_JOINT_INDEX,
                VertexAttributeValues::Uint16x4(vec![[0; 4]; 3]),
            );
            mesh.insert_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, vec![[1.0, 0.0, 0.0, 0.0]; 3]);
        }
        mesh.with_inserted_indices(Indices::U32(vec![0, 1, 2]))
    };

    let mut world = World::new();
    world.init_resource::<Assets<Mesh>>();
    world.init_resource::<Assets<OdysseyMaterial>>();
    world.init_resource::<Assets<GlowMaterial>>();
    world.init_resource::<game_render::mesh_shapes::Shapes>();

    let rigid = world.resource_mut::<Assets<Mesh>>().add(make_mesh(false));
    let jointed = world.resource_mut::<Assets<Mesh>>().add(make_mesh(true));
    let lighting = kjk_game::lights::Lighting {
        self_illum: [0.0; 3],
        ambient: [1.0; 3],
        diffuse: [1.0; 3],
        alpha: 1.0,
        is_static: false,
        is_room: false,
        room_flat: false,
        fogged: false,
    };
    let area = kjk_game::lights::AreaLight::ambient([1.0; 3]);
    let opaque = world
        .resource_mut::<Assets<OdysseyMaterial>>()
        .add(OdysseyMaterial::new(
            Vec4::ONE,
            None,
            None,
            None,
            Surface::Opaque,
            &lighting,
            &area,
        ));
    let skin = SkinnedMesh {
        inverse_bindposes: Handle::default(),
        joints: vec![Entity::PLACEHOLDER],
    };

    let root = world.spawn(Transform::IDENTITY).id();
    let bound = Aabb::from_min_max(Vec3::NEG_ONE, Vec3::ONE);
    let rigid_part = world
        .spawn((
            Mesh3d(rigid),
            MeshMaterial3d(opaque.clone()),
            game_render::mesh_shapes::HeldSkin::for_probe(skin.clone()),
            bound,
            DynamicSkinnedMeshBounds,
            ChildOf(root),
        ))
        .id();
    let jointed_part = world
        .spawn((
            Mesh3d(jointed),
            MeshMaterial3d(opaque),
            game_render::mesh_shapes::HeldSkin::for_probe(skin),
            bound,
            DynamicSkinnedMeshBounds,
            ChildOf(root),
        ))
        .id();

    let mut glow = {
        let mut materials = world.resource_mut::<Assets<GlowMaterial>>();
        Glow::distortion(&mut materials)
    };
    let mut state: SystemState<(
        Query<&Children>,
        SceneMeshes,
        Res<Assets<Mesh>>,
        Option<Res<game_render::mesh_shapes::Shapes>>,
        Res<Assets<OdysseyMaterial>>,
        ResMut<Assets<GlowMaterial>>,
        Commands,
    )> = SystemState::new(&mut world);
    {
        let (children, meshes, mesh_assets, shapes, odyssey, mut glows, mut commands) = state
            .get_mut(&mut world)
            .map_err(|e| format!("SystemState::get_mut: {e}"))?;
        glow.cover(
            root,
            (&children, &meshes, &mesh_assets, shapes.as_deref()),
            (&odyssey, &mut glows),
            &mut commands,
        );
    }
    state.apply(&mut world);

    let rigid_shell = glow
        .shells
        .iter()
        .find(|(covered, _)| *covered == rigid_part)
        .map(|(_, shell)| *shell)
        .ok_or_else(|| "rigid part did not receive a glow shell".to_string())?;
    let jointed_shell = glow
        .shells
        .iter()
        .find(|(covered, _)| *covered == jointed_part)
        .map(|(_, shell)| *shell)
        .ok_or_else(|| "jointed part did not receive a glow shell".to_string())?;

    if world.get::<SkinnedMesh>(rigid_shell).is_some()
        || world.get::<DynamicSkinnedMeshBounds>(rigid_shell).is_some()
    {
        return Err("rigid shell wrongly inherited HeldSkin or DynamicSkinnedMeshBounds".into());
    }
    if world.get::<SkinnedMesh>(jointed_shell).is_none()
        || world
            .get::<DynamicSkinnedMeshBounds>(jointed_shell)
            .is_none()
    {
        return Err("jointed shell failed to inherit HeldSkin and DynamicSkinnedMeshBounds".into());
    }
    Ok("rigid shell unskinned without DynamicSkinnedMeshBounds; jointed shell skinned".into())
}
