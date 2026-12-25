//! How a character that was read off the frame comes into the scene without a
//! long frame.
//!
//! A character in remade equipment brings tens of megabytes of meshes and
//! textures with it. The frame that showed it had to build all the meshes and
//! to copy everything to the graphics card, and it took 40 to 60 ms longer
//! than its neighbours. Now the thread that reads the character builds the
//! meshes too (`Cargo::packed`). The frames after that hand them to the
//! graphics card in small portions (`Cargo::hand`), together with the
//! textures. The character is spawned once all of them are there, and its
//! spawner finds them in the images and meshes that the scene shares
//! (`scene::SharedImages`). One frame spawns one such character at most.
//!
//! Only a character that wears a remade body goes this way (`needed`). Any
//! other one is spawned in the frame after it was read, as before.

use std::collections::VecDeque;
use std::collections::btree_map::{BTreeMap, Entry};
use std::hash::{BuildHasher, Hasher};
use std::sync::{Arc, PoisonError};

use asset_odyssey::model::{MADE, MeshIr, ModelIr, SkinIr};
use asset_odyssey::texture::TextureIr;
use bevy::asset::RenderAssetUsages;
use bevy::mesh::VertexAttributeValues;
use bevy::platform::hash::FixedHasher;
use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, Task, block_on, poll_once};

use crate::asset_shelf::Shelf;
use crate::material_maps::{AreaMaps, Counted, SurfaceKind};
use crate::scene::{MeshShelf, SharedImages};
use crate::viewer::Placed;

/// How many bytes one frame hands to the graphics card. A texture or a mesh
/// that is larger goes alone.
const PORTION: usize = 8 << 20;

/// How far from 1 a skinned vertex's weights may add up and still count as
/// whole. A vertex whose weights do not add up is drawn pulled towards the
/// world's origin, outside any box its model's size can give it.
const WHOLE_WEIGHT: f32 = 0.01;

/// What a mesh is built for. The same mesh of a model, built for the same,
/// is the same.
#[derive(Clone, Copy, Debug)]
pub struct Purpose {
    pub usage: RenderAssetUsages,
    pub lightmapped: bool,
    /// Its surface is living skin (`MaterialLook::is_flesh`).
    pub flesh: bool,
    pub kind: SurfaceKind,
}

/// The skin of `part`, when it has a joint and a weight for every point.
pub fn skin_of(part: &MeshIr) -> Option<&SkinIr> {
    (part.skin.as_ref()).filter(|skin| {
        skin.vertex_joints.len() == part.positions.len()
            && skin.vertex_weights.len() == part.positions.len()
    })
}

/// Whether the weights of every vertex of the skin are whole.
pub fn is_whole(skin: &SkinIr) -> bool {
    (skin.vertex_weights.iter())
        .all(|weights| (weights.iter().sum::<f32>() - 1.0).abs() < WHOLE_WEIGHT)
}

/// The mesh `part` of the model `ir` as it is drawn.
pub fn mesh_of(ir: &ModelIr, part: &MeshIr, purpose: Purpose) -> Mesh {
    let mut mesh = crate::scene::odyssey_mesh(part, purpose.usage, purpose.lightmapped, None);
    if let Some(tangents) = crate::surface_frames::tangents(part, purpose.kind) {
        mesh.insert_attribute(Mesh::ATTRIBUTE_TANGENT, tangents);
    }
    if let Some(skin) = skin_of(part) {
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_JOINT_INDEX,
            VertexAttributeValues::Uint16x4(skin.vertex_joints.clone()),
        );
        mesh.insert_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, skin.vertex_weights.clone());
        if purpose.flesh
            && let Some(slopes) = crate::skin_slopes::take(ir, part)
        {
            slopes.put(&mut mesh);
        }
    }
    mesh
}

/// The key of the mesh `part` of `ir` in `SharedImages::body_meshes`. The name
/// of a dressed body says what its meshes hold. Any other model may change
/// under the same name, so its key also holds a sum of the mesh. So does the
/// key of a mesh that a mod draws in the place of the model's own
/// (`replacement`).
pub fn key(ir: &ModelIr, part: &MeshIr, purpose: Purpose) -> [u8; 32] {
    let number = ir.meshes.iter().position(|own| std::ptr::eq(own, part));
    let sum = (number.is_none() || !ir.name.contains(MADE)).then(|| {
        let mut sum = FixedHasher.build_hasher();
        let mut numbers = |numbers: &[f32]| {
            numbers
                .iter()
                .for_each(|number| sum.write_u32(number.to_bits()));
        };
        part.positions.iter().for_each(|place| numbers(place));
        part.normals.iter().for_each(|normal| numbers(normal));
        part.uv1.iter().for_each(|uv| numbers(uv));
        if let Some(skin) = &part.skin {
            skin.vertex_weights.iter().for_each(|share| numbers(share));
            for joints in &skin.vertex_joints {
                joints.iter().for_each(|joint| sum.write_u16(*joint));
            }
        }
        part.indices
            .iter()
            .for_each(|corner| sum.write_u32(*corner));
        sum.finish()
    });
    let usage = purpose.usage.bits();
    let facts = format!("{} {number:?} {usage} {purpose:?} {sum:?}", ir.name);
    *blake3::hash(facts.as_bytes()).as_bytes()
}

/// What one frame may still do for the characters that arrive.
pub struct Room(usize);

impl Default for Room {
    fn default() -> Self {
        Self(PORTION)
    }
}

impl Room {
    /// Whether `bytes` more fit in this frame. The first ones always do.
    fn take(&mut self, bytes: usize) -> bool {
        let fits = bytes <= self.0 || self.0 == PORTION;
        if fits {
            self.0 = self.0.saturating_sub(bytes);
        }
        fits
    }

    /// Whether a character can be spawned in this frame. That is the case when
    /// nothing was handed over in it, and nothing is after that.
    fn spawn(&mut self) -> bool {
        let free = self.0 == PORTION;
        self.0 = 0;
        free
    }
}

/// Lets go of `what` on another thread. Two characters often have the same large
/// textures, and to give back the memory of the second copy took more than
/// 10 ms.
pub(crate) fn let_go(what: impl Send + 'static) {
    match AsyncComputeTaskPool::try_get() {
        Some(pool) => pool.spawn(async move { drop(what) }).detach(),
        None => drop(what),
    }
}

/// Adds the textures `new` to `kept`. A texture that `kept` has already stays,
/// and the second copy is let go.
pub(crate) fn keep(kept: &mut BTreeMap<String, TextureIr>, new: BTreeMap<String, TextureIr>) {
    let mut spare = Vec::new();
    for (name, texture) in new {
        match kept.entry(name) {
            Entry::Vacant(place) => {
                place.insert(texture);
            }
            Entry::Occupied(_) => spare.push(texture),
        }
    }
    let_go(spare);
}

/// Adds the textures `new` of models that `scene` spawned in play to its
/// textures, without their pixels, which the graphics card has. An emitter or
/// another effect of a model still reads the pixels, so the textures of those
/// keep them. A texture that `scene` kept without pixels gets them back when
/// such an effect needs them now. What is left over is let go.
pub(crate) fn keep_drawn(scene: &mut crate::viewer::LoadedScene, new: BTreeMap<String, TextureIr>) {
    let effects: std::collections::HashSet<String> = (scene.own_fx.iter())
        .flat_map(|own| crate::model_fx::texture_names((&own.fx, &own.chunks)))
        .cloned()
        .collect();
    let (mut pixels, mut spare) = (Vec::new(), Vec::new());
    for (name, mut texture) in new {
        let needed = effects.contains(name.as_str());
        if !needed {
            pixels.push(crate::viewer::take_texture_pixels(&mut texture));
        }
        match scene.textures.entry(name) {
            Entry::Vacant(place) => {
                place.insert(texture);
            }
            Entry::Occupied(mut place)
                if needed && place.get().mips.is_empty() && place.get().faces.is_empty() =>
            {
                spare.push(place.insert(texture));
            }
            Entry::Occupied(_) => spare.push(texture),
        }
    }
    let_go((pixels, spare));
}

/// A character on its way into the scene. It is read on another thread first,
/// and then it goes to the graphics card.
pub struct Coming<T> {
    task: Option<Task<Result<T, String>>>,
    read: Option<T>,
}

impl<T> Coming<T> {
    /// The character that `task` reads.
    pub fn new(task: Task<Result<T, String>>) -> Self {
        Self {
            task: Some(task),
            read: None,
        }
    }

    /// The character once it was read and `hand` says that all of it is on the
    /// graphics card, or why it cannot be read.
    pub fn poll(&mut self, hand: impl FnOnce(&mut T) -> bool) -> Option<Result<T, String>> {
        if let Some(task) = self.task.take_if(|task| task.is_finished()) {
            match block_on(poll_once(task))? {
                Ok(read) => self.read = Some(read),
                Err(why) => return Some(Err(why)),
            }
        }
        if !hand(self.read.as_mut()?) {
            return None;
        }
        self.read.take().map(Ok)
    }
}

/// Whether one of `models` is a dressed body.
fn needed(models: &[Placed]) -> bool {
    models.iter().any(|placed| placed.ir.name.contains(MADE))
}

/// A mesh that the reading thread built.
struct Built {
    key: [u8; 32],
    mesh: Mesh,
    /// Whether it has bounds for its bones.
    culled: bool,
    bytes: usize,
}

/// A model of a character that comes in portions.
pub struct Arrived {
    pub ir: Arc<ModelIr>,
    /// Its corners at rest (`scene::local_bounds`).
    pub corners: Option<(Vec3, Vec3)>,
}

/// The meshes and the textures of a character that was read, on their way to
/// the graphics card.
#[derive(Default)]
pub struct Cargo {
    /// Whether it goes there in portions. If not, the spawn takes the images,
    /// and it builds the meshes itself.
    portions: bool,
    /// The images of the large textures (`scene::images_ahead`).
    images: BTreeMap<String, Image>,
    /// The textures that no portion held yet. None before the first one.
    textures: Option<VecDeque<String>>,
    meshes: VecDeque<Built>,
    /// The models, for the shadow meshes (`SharedImages::arrived`).
    models: Vec<Arrived>,
    /// What the materials ask of the textures (`SharedImages::counted`).
    counted: Counted,
    /// What the card has already. An image or a mesh that nothing uses is let
    /// go, so these are kept until the character uses them.
    kept: (Vec<Handle<Image>>, Vec<Handle<Mesh>>),
    /// The meshes that another character brought before.
    spare: Vec<Mesh>,
}

impl Cargo {
    /// The cargo of the character `models`, whose textures are `textures`.
    /// The thread that read them calls this.
    pub fn packed(models: &[Placed], textures: &BTreeMap<String, TextureIr>) -> Self {
        crate::viewer::prepare_skin(models, textures);
        let mut cargo = Cargo {
            portions: needed(models),
            images: crate::scene::images_ahead(textures),
            ..default()
        };
        if !cargo.portions {
            return cargo;
        }
        let maps = AreaMaps::default();
        for placed in models {
            let ir = &placed.ir;
            maps.count(ir, textures);
            cargo.build(ir, (placed.hook.is_none(), &maps), textures);
            if let Some(body) = crate::remade::of(&ir.name) {
                let own = body
                    .levels
                    .iter()
                    .position(|level| level.ir.name == ir.name);
                for level in own.map_or(&[][..], |own| &body.levels[own + 1..]) {
                    cargo.build(&level.ir, (placed.hook.is_none(), &maps), textures);
                }
            }
            if let Some(face) = &ir.face {
                crate::face_rig::wrinkles::prepare(&face.file);
            }
            crate::body_ahead::prepare(ir);
            cargo.models.push(Arrived {
                ir: Arc::new(ir.clone()),
                corners: crate::scene::local_bounds(placed),
            });
        }
        cargo.counted = maps.counted();
        cargo
    }

    /// Builds the skinned meshes of `ir`. `alone` says that the model hangs on
    /// no other one.
    fn build(
        &mut self,
        ir: &ModelIr,
        (alone, maps): (bool, &AreaMaps),
        textures: &BTreeMap<String, TextureIr>,
    ) {
        let loaded = |name: &Option<String>| {
            (name.as_deref()).is_some_and(|name| textures.contains_key(name))
        };
        for part in &ir.meshes {
            let Some(skin) = skin_of(part).filter(|_| part.dangly.is_none()) else {
                continue;
            };
            // The spawn cuts such a mesh in two and builds the halves itself.
            let cut = alone && crate::first_person::split_mixed_head_mesh(ir, part).is_some();
            let Some(texture) = &part.texture else {
                continue;
            };
            if cut || !loaded(&part.texture) {
                continue;
            }
            let look = maps.look_of(texture, textures);
            let purpose = Purpose {
                usage: RenderAssetUsages::default(),
                lightmapped: loaded(&part.lightmap) && part.uv2.len() == part.positions.len(),
                flesh: look.is_flesh(),
                kind: look.kind(),
            };
            let mut mesh = mesh_of(ir, part, purpose);
            let culled = is_whole(skin) && mesh.generate_skinned_mesh_bounds().is_ok();
            let bytes = mesh.get_vertex_buffer_size()
                + mesh.get_index_buffer_bytes().map_or(0, <[u8]>::len);
            self.meshes.push_back(Built {
                key: key(ir, part, purpose),
                mesh,
                culled,
                bytes,
            });
        }
    }

    /// Hands the next portion to the graphics card, as far as `room` for bytes
    /// is left in this frame. The answer is true when all of it is there, and
    /// the character can be spawned.
    pub fn hand(
        &mut self,
        textures: &BTreeMap<String, TextureIr>,
        shared: &SharedImages,
        (images, meshes): (&mut Assets<Image>, &mut dyn Shelf<Mesh>),
        room: &mut Room,
    ) -> bool {
        if !self.portions {
            return true;
        }
        let names = (self.textures).get_or_insert_with(|| textures.keys().cloned().collect());
        if names.is_empty() && self.meshes.is_empty() {
            return room.spawn();
        }
        while let Some(name) = names.front() {
            let Some(texture) = textures.get(name) else {
                names.pop_front();
                continue;
            };
            let is_loaded = shared.has_loaded(name, images);
            let bytes = if is_loaded {
                0
            } else {
                texture.mips_byte_size()
            };
            if !room.take(bytes) {
                return false;
            }
            if !is_loaded && let Some(image) = self.images.remove(name) {
                let mut ahead = shared.ahead.lock().unwrap_or_else(PoisonError::into_inner);
                ahead.clear();
                ahead.insert(name.clone(), image);
            }
            self.kept.0.push(shared.image(name, texture, images));
            names.pop_front();
        }
        while let Some(built) = self.meshes.front() {
            let shelf: &MeshShelf<bool> = &shared.body_meshes;
            let known = shelf.find(&built.key, meshes).map(|(mesh, _)| mesh);
            if known.is_none() && !room.take(built.bytes) {
                return false;
            }
            let Some(built) = self.meshes.pop_front() else {
                break;
            };
            let mesh = match known {
                Some(mesh) => {
                    self.spare.push(built.mesh);
                    mesh
                }
                None => {
                    let mesh = meshes.add(built.mesh);
                    shelf.remember(built.key, (mesh.id(), built.culled), meshes);
                    mesh
                }
            };
            self.kept.1.push(mesh);
        }
        // The card gets this last portion with this frame, and the character
        // comes with the next one.
        false
    }

    /// Whether the spawn finds the meshes in `SharedImages::body_meshes`.
    pub fn is_ahead(&self) -> bool {
        self.portions
    }

    /// Gives the spawn that comes now what is not on the card yet, and the
    /// models. The cargo has to live until the spawn is over, because it keeps
    /// the rest.
    pub fn unpack(&mut self, shared: &SharedImages) {
        let images = std::mem::take(&mut self.images);
        *shared.ahead.lock().unwrap_or_else(PoisonError::into_inner) = images;
        let models = std::mem::take(&mut self.models);
        *(shared.arrived.lock()).unwrap_or_else(PoisonError::into_inner) = models;
        let counted = std::mem::take(&mut self.counted);
        *(shared.counted.lock()).unwrap_or_else(PoisonError::into_inner) = counted;
    }

    /// Takes back what the spawn that is over did not need.
    pub fn repack(&mut self, shared: &SharedImages) {
        self.images =
            std::mem::take(&mut *shared.ahead.lock().unwrap_or_else(PoisonError::into_inner));
        self.models = std::mem::take(
            &mut *shared
                .arrived
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        );
        self.counted =
            std::mem::take(&mut *(shared.counted.lock()).unwrap_or_else(PoisonError::into_inner));
    }
}
