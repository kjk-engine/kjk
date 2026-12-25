//! Writes the character's changes into what the window already draws: points,
//! normals, bones, textures and material settings. Nothing is loaded again,
//! except when the hair style changes.

use std::time::Instant;

use asset_odyssey::model::ModelIr;
use bevy::ecs::system::SystemParam;
use bevy::math::Affine3A;
use bevy::mesh::VertexAttributeValues;
use bevy::mesh::skinning::{SkinnedMesh, SkinnedMeshInverseBindposes};
use bevy::prelude::*;
use character_gen::helper_joints;
use game_render::helper_joints::HelperJoints;
use game_render::material::OdysseyMaterial;
use game_render::shadow_tiles::{Baked, ShadowMesh};
use kjk_game::arms_out::ArmsSpread;
use kjk_game::face_rig::FaceRig;
use kjk_game::scene::{FlyCamera, SceneContent, SceneModel, game_to_bevy, to_mat4};
use kjk_game::viewer::LoadedScene;

use super::worker::Which;
use super::{Creator, Dressed, StyleKind, hair, skin_key, view};
use crate::character::{CharacterState, PendingAction, start_speech_preview};
use crate::state::EditorState;

/// One mesh of the body or the head, as the window draws it.
pub(super) struct Part {
    entity: Entity,
    pub(super) mesh: Handle<Mesh>,
    material: Handle<OdysseyMaterial>,
    /// The material was made for this mesh alone.
    own_material: bool,
    binds: Option<Handle<SkinnedMeshInverseBindposes>>,
}

/// One of the two models as it stands in the scene.
pub(super) struct Standing {
    /// Its place in `LoadedScene::models`.
    pub(super) index: usize,
    root: Entity,
    pub(super) nodes: Vec<Entity>,
    /// For each mesh of the model, what is drawn for it.
    pub(super) parts: Vec<Option<Part>>,
}

pub(super) struct Parts {
    pub(super) body: Standing,
    pub(super) head: Standing,
}

/// What the live update writes to.
#[derive(SystemParam)]
pub(crate) struct Window<'w, 's> {
    commands: Commands<'w, 's>,
    models: Query<'w, 's, (Entity, &'static SceneModel)>,
    children: Query<'w, 's, &'static Children>,
    drawn: Query<
        'w,
        's,
        (
            &'static Mesh3d,
            &'static MeshMaterial3d<OdysseyMaterial>,
            Option<&'static mut SkinnedMesh>,
        ),
    >,
    transforms: Query<'w, 's, &'static mut Transform>,
    meshes: ResMut<'w, Assets<Mesh>>,
    materials: ResMut<'w, Assets<OdysseyMaterial>>,
    binds: ResMut<'w, Assets<SkinnedMeshInverseBindposes>>,
    images: ResMut<'w, Assets<Image>>,
    faces: Query<'w, 's, &'static mut FaceRig>,
    places: Query<'w, 's, &'static GlobalTransform>,
    cameras: Query<'w, 's, Entity, With<FlyCamera>>,
    camera_request: ResMut<'w, console::CameraRequest>,
}

impl Standing {
    pub(super) fn root(&self) -> Entity {
        self.root
    }
}

impl Window<'_, '_> {
    /// Finds the entities of the model `index` of the scene. None until it
    /// has been spawned.
    fn find(&self, index: usize, ir: &ModelIr) -> Option<Standing> {
        let (root, model) = self.models.iter().find(|(_, model)| model.index == index)?;
        if model.nodes.len() != ir.nodes.len() {
            return None;
        }
        let parts = ir
            .meshes
            .iter()
            .map(|part| {
                let children = self.children.get(model.nodes[part.node]).ok()?;
                children.iter().find_map(|child| {
                    let (mesh, material, skin) = self.drawn.get(child).ok()?;
                    let count = self.meshes.get(&mesh.0)?.count_vertices();
                    (count == part.positions.len()).then(|| Part {
                        entity: child,
                        mesh: mesh.0.clone(),
                        material: material.0.clone(),
                        own_material: false,
                        binds: skin.map(|skin| skin.inverse_bindposes.clone()),
                    })
                })
            })
            .collect();
        Some(Standing {
            index,
            root,
            nodes: model.nodes.clone(),
            parts,
        })
    }

    /// Keeps the camera on the head when one of the creator's cameras is on.
    fn follow_head(&mut self, cs: &mut CharacterState) {
        // Another system moves the camera in this frame.
        if self.camera_request.0.is_some() {
            return;
        }
        let camera = (self.cameras.iter().next())
            .and_then(|camera| self.transforms.get(camera).ok())
            .map(|place| game_to_bevy().inverse() * place.translation);
        if camera.is_some_and(|camera| view::follow(cs, camera)) {
            self.camera_request.0 = Some(view::orbit_pose(cs));
        }
    }

    /// Lets every mesh of a model cast its own shadow. The game joins the
    /// meshes of a character into one shadow mesh when it spawns, and the
    /// sliders do not change that mesh, so the character would cast the
    /// shadow of the unchanged model on itself.
    fn cast_alone(&mut self, on: &Standing) {
        self.commands.entity(on.root).remove::<ShadowMesh>();
        for part in on.parts.iter().flatten() {
            self.commands.entity(part.entity).remove::<Baked>();
        }
    }

    /// Lets the helper joints of the clothes follow the bones of `ir` as these
    /// are now, and the arms stay out of thick clothes.
    fn follow_bones(&mut self, on: &Standing, dressed: &Dressed, ir: &ModelIr) {
        if let Some(joints) = HelperJoints::new(&dressed.joints, &on.nodes) {
            self.commands.entity(on.root).insert(joints);
        }
        if let Some(arms) = ArmsSpread::new(&ir.nodes, &on.nodes, dressed.arms_out()) {
            arms.put_on(&mut self.commands.entity(on.root));
        }
    }

    /// Writes the points and normals of the meshes `moved` from `ir`.
    fn write_meshes(&mut self, on: &Standing, ir: &ModelIr, moved: &[usize], scene: &LoadedScene) {
        let maps = scene.images.maps.lock();
        for &at in moved {
            let part = &ir.meshes[at];
            let Some(drawn) = on.parts.get(at).and_then(Option::as_ref) else {
                continue;
            };
            // The surface of eyes, water and hair is lit along its tangents.
            let kind = maps
                .as_ref()
                .ok()
                .zip(part.texture.as_deref())
                .map(|(maps, texture)| maps.look_of(texture, &scene.textures).kind());
            let tangents = kind.and_then(|kind| kjk_game::surface_frames::tangents(part, kind));
            let Some(mut mesh) = self.meshes.get_mut(&drawn.mesh) else {
                continue;
            };
            for (attribute, values) in [
                (Mesh::ATTRIBUTE_POSITION, &part.positions),
                (Mesh::ATTRIBUTE_NORMAL, &part.normals),
            ] {
                if let Some(VertexAttributeValues::Float32x3(now)) = mesh.attribute_mut(attribute)
                    && now.len() == values.len()
                {
                    now.copy_from_slice(values);
                }
            }
            if let Some(tangents) = tangents
                && let Some(VertexAttributeValues::Float32x4(now)) =
                    mesh.attribute_mut(Mesh::ATTRIBUTE_TANGENT)
                && now.len() == tangents.len()
            {
                now.copy_from_slice(&tangents);
            }
        }
    }

    /// Writes the bones of a model: their places at rest, the bind matrices
    /// of its skins, and the clip that moves them.
    fn write_bones(&mut self, on: &Standing, scene: &LoadedScene) {
        let placed = &scene.models[on.index];
        for (node, &entity) in placed.ir.nodes.iter().zip(&on.nodes) {
            if let Ok(mut transform) = self.transforms.get_mut(entity) {
                transform.translation = Vec3::from_array(node.translation);
            }
        }
        for (part, drawn) in placed.ir.meshes.iter().zip(&on.parts) {
            if let (Some(skin), Some(handle)) = (
                &part.skin,
                drawn.as_ref().and_then(|drawn| drawn.binds.as_ref()),
            ) {
                let binds: Vec<Mat4> = skin.inverse_binds.iter().map(to_mat4).collect();
                if self.binds.get(handle).is_some_and(|now| **now == *binds) {
                    continue;
                }
                let _ = self
                    .binds
                    .insert(handle.id(), SkinnedMeshInverseBindposes::from(binds));
                // Bevy gives a skin with new matrices another place in its
                // buffer. A mesh whose points stay the same learns the new
                // place only when its skin counts as changed. It is drawn
                // with another mesh's bones otherwise.
                if let Some(entity) = drawn.as_ref().map(|drawn| drawn.entity)
                    && let Ok((.., Some(mut skin))) = self.drawn.get_mut(entity)
                {
                    skin.set_changed();
                }
            }
        }
        if let Some(clip) = &placed.clip
            && let Some(animator) = kjk_game::scene::animator(placed, clip, &on.nodes)
        {
            self.commands.entity(on.root).insert(animator);
        }
        // The face bones are posed from their places at rest and from the
        // face file, and both have changed.
        if let Ok(mut face) = self.faces.get_mut(on.root)
            && let Some(mut new) = FaceRig::bind(&placed.ir, &on.nodes, on.index)
        {
            new.take_over(&face);
            *face = new;
        }
        if let Some(helpers) = kjk_game::settled::HelperBones::bind(&placed.ir, &on.nodes) {
            self.commands.entity(on.root).insert(helpers);
        }
    }

    /// Tells the materials of a model that the textures `changed` have a new
    /// picture. A material keeps drawing the old one otherwise.
    fn renew_materials(&mut self, on: &Standing, scene: &LoadedScene, changed: &[String]) {
        let ir = &scene.models[on.index].ir;
        for (part, drawn) in ir.meshes.iter().zip(&on.parts) {
            let (Some(texture), Some(drawn)) = (&part.texture, drawn) else {
                continue;
            };
            let uses = |key: &String| {
                (key.strip_prefix(texture.as_str()))
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
            };
            if changed.iter().any(uses)
                && let Some(material) = self.materials.get_mut(&drawn.material)
            {
                // Taking the value out marks the material as changed.
                let _: &mut OdysseyMaterial = material.into_inner();
            }
        }
    }

    /// Gives garments the colours that their meshes hold. Two garments with
    /// one picture share a material until one of them is dyed.
    fn write_tints(&mut self, on: &mut Standing, ir: &ModelIr) {
        for (part, drawn) in ir.meshes.iter().zip(&mut on.parts) {
            let tint = kjk_game::surface::garment_tint(&ir.nodes[part.node].name, part.diffuse);
            let (Some([r, g, b]), Some(drawn)) = (tint, drawn) else {
                continue;
            };
            let tint = Vec4::new(r, g, b, 1.0);
            let Some(now) = self.materials.get(&drawn.material) else {
                continue;
            };
            if now.params.tint == tint {
                continue;
            }
            if drawn.own_material {
                if let Some(mut material) = self.materials.get_mut(&drawn.material) {
                    material.params.tint = tint;
                }
                continue;
            }
            let mut own = now.clone();
            own.params.tint = tint;
            drawn.material = self.materials.add(own);
            drawn.own_material = true;
            (self.commands.entity(drawn.entity)).insert(MeshMaterial3d(drawn.material.clone()));
        }
    }

    /// Gives the materials of a model the settings that its textures hold.
    fn write_materials(&mut self, on: &Standing, scene: &LoadedScene) {
        let Ok(maps) = scene.images.maps.lock() else {
            return;
        };
        let ir = &scene.models[on.index].ir;
        for (part, drawn) in ir.meshes.iter().zip(&on.parts) {
            let (Some(texture), Some(drawn)) = (&part.texture, drawn) else {
                continue;
            };
            let Some(new) = maps.of(texture, true, false, |_| None, &scene.textures) else {
                continue;
            };
            let same = self.materials.get(&drawn.material).is_none_or(|material| {
                (material.maps.as_ref()).is_none_or(|maps| maps.params == new.params)
            });
            if same {
                continue;
            }
            if let Some(mut material) = self.materials.get_mut(&drawn.material)
                && let Some(maps) = &mut material.maps
            {
                maps.params = new.params;
            }
        }
    }
}

/// System: shows the character as the creator has it now.
pub(crate) fn apply_live(
    mut state: ResMut<EditorState>,
    mut cs: ResMut<CharacterState>,
    scene: Option<ResMut<SceneContent>>,
    mut window: Window,
) {
    let cs = &mut *cs;
    let Some(mut scene) = scene else { return };
    // The scene is spawned anew when it counts as changed.
    let scene = &mut scene.bypass_change_detection().0;
    let (Some(body), Some(head)) = (cs.body_model_idx, cs.head_model_idx) else {
        return;
    };
    let creator = &mut cs.creator;
    if let Some(done) = creator.end_bake() {
        state.say(match done {
            Ok(report) => report.text(),
            Err(why) => format!("The bake failed. {why}"),
        });
    }
    if creator.said != creator.problem {
        creator.said.clone_from(&creator.problem);
        if let Some(problem) = &creator.problem {
            state.say(problem.clone());
        }
    }
    if !creator.is_active() || cs.pending_reload.is_some() {
        return;
    }
    if !creator.holding {
        let at = creator.gender as usize;
        creator.histories[at].note(&creator.people[at]);
    }
    if !creator.stand(&mut window, scene, (body, head)) {
        return;
    }
    creator.watch_head(&window);
    creator.stale_speech |= creator.show_shape(&mut window, scene);
    creator.show_skin(&mut window, scene);
    creator.show_look(&state, &mut window, scene);
    creator.show_tints(&mut window, scene);
    if creator.needs_other_hair() || creator.needs_other_clothes() {
        cs.ask_reload(PendingAction::CharacterOnly);
    } else if creator.stale_speech && !creator.holding {
        // The mouth is posed from the bones' places at rest, so the preview
        // has to find them again.
        creator.stale_speech = false;
        if let Some((line, time, playing)) =
            (cs.speech.as_ref()).map(|s| (s.vo_resref.clone(), s.time, s.playing))
        {
            let resolver = &state.setup.resolver;
            let models = &window.models;
            let again = start_speech_preview(resolver, cs, &line, Some(time), scene, models);
            if let (Ok(_), Some(speech)) = (again, &mut cs.speech) {
                speech.playing = playing;
            }
        }
    }
    window.follow_head(cs);
}

/// System: keeps the equipment on its slots. It runs after the bones have
/// their places for the frame, so an object never trails behind the body.
pub(crate) fn hold_equipment(
    cs: Res<CharacterState>,
    scene: Option<Res<SceneContent>>,
    models: Query<(Entity, &SceneModel)>,
    children: Query<&Children>,
    mut places: Query<(&mut Transform, &mut GlobalTransform)>,
) {
    let (Some(scene), Some(body)) = (scene, cs.body_model_idx) else {
        return;
    };
    let Some(rig) = &cs.creator.rig else { return };
    if rig.dressed.gear.is_empty() {
        return;
    }
    let find = |index: usize| models.iter().find(|(_, model)| model.index == index);
    let (Some(placed), Some((_, on))) = (scene.0.models.get(body), find(body)) else {
        return;
    };
    let ir = &placed.ir;
    let binds = character_gen::dressing::binds_of(ir);
    let bone = |name: &str| -> Mat4 {
        let node = (ir.nodes.iter()).position(|node| node.name.eq_ignore_ascii_case(name));
        let place = node
            .and_then(|node| on.nodes.get(node))
            .and_then(|entity| places.get(*entity).ok());
        let (Some(node), Some((_, place))) = (node, place) else {
            return Mat4::IDENTITY;
        };
        let bind = binds
            .get(&node)
            .copied()
            .unwrap_or_else(|| character_gen::dressing::to_mat4(&ir.nodes[node].world).inverse());
        place.to_matrix() * bind
    };
    let moves: Vec<(Entity, Mat4)> = (rig.dressed.gear.iter())
        .filter_map(|gear| {
            let (root, _) = find(body + gear.after)?;
            Some((root, rig.dressed.place_of(gear, bone)?))
        })
        .collect();
    let space = Mat4::from_quat(game_to_bevy());
    for (root, place) in moves {
        let Ok((mut own, mut now)) = places.get_mut(root) else {
            continue;
        };
        // The scene's root turns the axes of the game into Bevy's.
        *own = Transform::from_matrix(space.inverse() * place);
        *now = GlobalTransform::from(place);
        let mut below: Vec<(Entity, GlobalTransform)> = vec![(root, *now)];
        while let Some((parent, place)) = below.pop() {
            for child in children.get(parent).into_iter().flatten() {
                if let Ok((own, mut now)) = places.get_mut(*child) {
                    *now = place.mul_transform(*own);
                    below.push((*child, *now));
                }
            }
        }
    }
}

impl Creator {
    /// Notes where the clip has the head now.
    fn watch_head(&mut self, window: &Window) {
        let bone = (self.rig.as_ref())
            .and_then(|rig| rig.parts.as_ref())
            .zip(self.marks)
            .and_then(|(parts, marks)| parts.head.nodes.get(marks.bone));
        // A bone that was spawned in this frame has no place yet.
        if let Some(place) = bone.and_then(|bone| window.places.get(*bone).ok())
            && *place != GlobalTransform::IDENTITY
        {
            self.head_now = Some(Affine3A::from_quat(game_to_bevy().inverse()) * place.affine());
        }
    }

    /// Finds the character's entities. False until both models stand in the
    /// scene.
    fn stand(
        &mut self,
        window: &mut Window,
        scene: &LoadedScene,
        (body, head): (usize, usize),
    ) -> bool {
        let Some(rig) = &mut self.rig else {
            return false;
        };
        let stands = |on: &Standing, index: usize| {
            on.index == index
                && window
                    .models
                    .get(on.root)
                    .is_ok_and(|(_, model)| model.index == index)
        };
        if (rig.parts.as_ref()).is_some_and(|p| stands(&p.body, body) && stands(&p.head, head)) {
            return true;
        }
        let (Some(on_body), Some(on_head)) = (scene.models.get(body), scene.models.get(head))
        else {
            return false;
        };
        rig.parts = window
            .find(body, &on_body.ir)
            .zip(window.find(head, &on_head.ir))
            .map(|(body, head)| Parts { body, head });
        if let Some(parts) = &rig.parts {
            window.cast_alone(&parts.body);
            window.cast_alone(&parts.head);
            window.follow_bones(&parts.body, &rig.dressed, &on_body.ir);
            let lost = |on: &Standing| on.parts.iter().filter(|part| part.is_none()).count();
            info!(
                target: "studio",
                "creator: {} body meshes and {} head meshes follow the sliders ({} not drawn)",
                parts.body.parts.len(),
                parts.head.parts.len(),
                lost(&parts.body) + lost(&parts.head)
            );
        }
        rig.parts.is_some()
    }

    /// Changes the shape where the sliders or faces differ from what is
    /// shown. True when bones moved.
    fn show_shape(&mut self, window: &mut Window, scene: &mut LoadedScene) -> bool {
        if self.rig.is_none() || self.shown().same_shape(&self.shaped) {
            return false;
        }
        let start = Instant::now();
        self.shaped = self.shown().into_owned();
        let Some(rig) = &mut self.rig else {
            return false;
        };
        rig.weigh(&self.shaped);
        let Some(parts) = &rig.parts else {
            return false;
        };
        let changes = rig.sum.set(&rig.bank, &rig.weights);
        let sum = (&rig.sum, rig.weights.as_slice());
        let mut count = 0;
        if let Some(on_body) = &mut rig.body {
            let ir = &mut scene.models[parts.body.index].ir;
            let moved = on_body.apply(&rig.bank, sum, &changes, false, ir);
            count += moved.len();
            let ir = &scene.models[parts.body.index].ir;
            window.write_meshes(&parts.body, ir, &moved, scene);
            if let Some(loose) = &mut rig.loose {
                loose.shape(&rig.bank, &rig.weights, ir);
            }
        }
        let ir = &mut scene.models[parts.head.index].ir;
        let mut moved = rig.head.apply(&rig.bank, sum, &changes, false, ir);
        if !moved.is_empty() || changes.nodes {
            for (style, worn) in &rig.styles {
                let points = hair::fitted(style, &rig.bank, &rig.sum, &rig.head.bound);
                worn.place(&points, ir);
                if changes.nodes {
                    worn.bind(ir);
                }
                moved.extend(worn.meshes.iter().map(|(mesh, _)| *mesh));
            }
        }
        if let Some((_, worn)) = &rig.dressed.hat {
            (rig.dressed).place_hat(&rig.bank, &rig.weights, changes.nodes, ir);
            moved.extend(worn.meshes.iter().map(|(mesh, ..)| *mesh));
        }
        rig.dressed.shape_slots(&rig.bank, &rig.weights);
        count += moved.len();
        let ir = &scene.models[parts.head.index].ir;
        window.write_meshes(&parts.head, ir, &moved, scene);
        if changes.nodes {
            let ir = &mut scene.models[parts.body.index].ir;
            helper_joints::settle(ir, &mut rig.dressed.joints);
            window.follow_bones(&parts.body, &rig.dressed, ir);
            window.write_bones(&parts.body, scene);
            window.write_bones(&parts.head, scene);
            let [body, head] = [&parts.body, &parts.head].map(|on| &scene.models[on.index].ir);
            self.marks = view::Marks::find(body, head);
        }
        self.times.shape_ms = start.elapsed().as_secs_f32() * 1000.0;
        self.times.shape_channels = changes.channels;
        self.times.shape_meshes = count;
        self.changed = Instant::now();
        info!(
            target: "studio",
            "creator: {} channels moved {count} meshes in {:.2} ms",
            changes.channels,
            self.times.shape_ms
        );
        changes.nodes
    }

    /// Changes the eyes, brows, lashes, underwear and material keys.
    fn show_look(&mut self, state: &EditorState, window: &mut Window, scene: &mut LoadedScene) {
        let drawn = &self.drawn[self.gender as usize];
        if drawn.look == self.person().look && drawn.body == self.body_keys() {
            return;
        }
        let Some(body) = (self.rig.as_ref())
            .and_then(|rig| rig.parts.as_ref())
            .map(|parts| parts.body.index)
        else {
            return;
        };
        let changed = self.set_look(
            &state.setup.resolver,
            &scene.models[body],
            &mut scene.textures,
        );
        for key in &changed {
            if let Some(ir) = scene.textures.get(key) {
                (scene.images).replace_variants(key, ir, &mut window.images);
            }
        }
        if let Some(parts) = self.rig.as_ref().and_then(|rig| rig.parts.as_ref()) {
            for on in [&parts.body, &parts.head] {
                window.write_materials(on, scene);
                window.renew_materials(on, scene, &changed);
            }
        }
    }

    /// Gives the clothes and the hat other colours. The models stay.
    fn show_tints(&mut self, window: &mut Window, scene: &mut LoadedScene) {
        if !self.needs_other_tints() {
            return;
        }
        let outfit = self.person().outfit.as_ref();
        let tints = outfit
            .map(|outfit| outfit.tints.clone())
            .unwrap_or_default();
        let Some(rig) = &mut self.rig else { return };
        let Some(parts) = &mut rig.parts else { return };
        rig.dressed.asked.tints = tints;
        let ir = &mut scene.models[parts.body.index].ir;
        rig.dressed.tint_body(ir);
        window.write_tints(&mut parts.body, ir);
        let ir = &mut scene.models[parts.head.index].ir;
        rig.dressed.tint_hat(ir);
        window.write_tints(&mut parts.head, ir);
    }

    fn show_skin(&mut self, window: &mut Window, scene: &mut LoadedScene) {
        let prefix = self.gender.prefix();
        let mut changed = Vec::new();
        for (which, mut ir) in self.mix_skin() {
            let key = skin_key(prefix, which);
            if let Some(before) = scene.textures.get(&key) {
                ir.facts = before.facts.clone();
            }
            let ir = if which == Which::Color {
                kjk_game::scene::cap_scene_texture(ir, false)
            } else {
                kjk_game::scene::cap_companion_texture(ir)
            };
            (scene.images).replace_variants(&key, &ir, &mut window.images);
            scene.textures.insert(key.clone(), ir);
            changed.push(key);
        }
        if !changed.is_empty()
            && let Some(parts) = self.rig.as_ref().and_then(|rig| rig.parts.as_ref())
        {
            window.renew_materials(&parts.head, scene, &changed);
        }
    }

    /// Whether the character has another hair style or another beard than the
    /// loaded head.
    pub(super) fn needs_other_hair(&self) -> bool {
        let Some(rig) = &self.rig else { return false };
        let shown = self.shown();
        StyleKind::ALL.into_iter().any(|kind| {
            let worn = rig.styles.iter().find(|(style, _)| style.kind == kind);
            let wanted = shown.look.style(kind);
            let mut styles = self.styles.iter().chain(&self.pressed);
            let known = styles.any(|style| style.id == *wanted);
            worn.map(|(style, _)| style.id.as_str()) != known.then_some(wanted.as_str())
        })
    }
}
