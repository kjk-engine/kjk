//! Characters that wear a hero body, and the remade outfits on them.
//!
//! A mod names the characters in `mpfb_gear/people.json` and the outfits for
//! the items of a game in `mpfb_gear/equipment.json`
//! (docs/EQUIPMENT-BUILD.md). When a character of the first table wears an
//! item of the second one, `character_gen::person` makes the dressed body
//! from the hero body, the sliders of the person and the outfit. Every way
//! that the game builds a body comes through here: the players
//! (`play::dress`), the companions and all other characters
//! (`viewer::CreatureLoad`), and the figures of the menus.
//!
//! A dressed body is made on the thread that loads the character, which is
//! never the thread of the game. Everything that was read or made is kept, so
//! ten soldiers in the same armour share one body.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};
use std::time::Instant;

use asset_odyssey::creature::CreatureLook;
use asset_odyssey::model::{MADE, MeshIr, ModelIr};
use asset_odyssey::texture::level_rgba;
use bevy::log::{info, warn};
use bevy::math::Mat4;
use character_gen::bank::Bank;
use character_gen::dressing::offer_bones;
use character_gen::people::{self, Item, Person};
use character_gen::person::{Dressed, Figure, Garment, Tailor, Uncut, Worn, skins_of};
use character_gen::soft_body::SoftBodyWeightBank;
use character_gen::wardrobe::BodyFile;
use fmt_odyssey::ResType;
use loose_wear::dressed::BodySurface;
use ragdoll::slice::MeshData;
use vfs::Game;
use vfs::resolver::{Location, Resolver};

use crate::loose_parts::{Model, Wearables};
use crate::scene::{DetailTier, to_mat4};
use crate::viewer::companion_texture_arc;

#[cfg(feature = "probes")]
pub mod probes;

/// The folder of a mod that holds the files of clothes.
const FOLDER: &str = "mpfb_gear";

/// What the names of the meshes of a hero body start with.
const HERO: &str = "mhr_";

/// What the names of the meshes of an outfit start with.
const GARMENT: &str = "of_";

/// The largest side of the picture that tells metal from cloth, in pixels.
const METAL_PIXELS: usize = 256;

/// How many files and bodies stay in memory.
const TABLES_KEPT: usize = 16;
const BANKS_KEPT: usize = 2;
const GARMENTS_KEPT: usize = 12;
const BODIES_KEPT: usize = 24;

/// What a character wears, as the tables of the game name it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Asked {
    /// The body without armour (`modela`).
    pub body: String,
    /// The letter of the item (`bodyvar`), and its texture variation.
    pub letter: char,
    pub variation: i64,
    pub armoured: bool,
    /// The body that the original game shows for the item (`model<letter>`).
    /// None when nobody asked the tables of the game.
    pub shown: Option<String>,
}

impl Asked {
    pub fn of(look: &CreatureLook) -> Option<Self> {
        Some(Self {
            body: look.plain_body.clone()?,
            letter: look.letter,
            variation: look.variation,
            armoured: look.armoured,
            shown: Some(look.body.clone()),
        })
    }

    /// For a body that no character of the tables wears: one that `--body`
    /// names, or that stands in for a player without a character. The last
    /// letter of a name such as `p_carthbb` is the letter of the item, and
    /// `a` is the body without armour.
    pub fn named(body: &str) -> Option<Self> {
        let (plain, letter) = body.split_at_checked(body.len().checked_sub(1)?)?;
        let letter = letter.chars().next()?.to_ascii_lowercase();
        letter.is_ascii_lowercase().then(|| Self {
            body: format!("{plain}a"),
            letter,
            variation: 1,
            armoured: letter != 'a',
            shown: Some(body.to_string()),
        })
    }

    /// The body with the clothes that belong to this character alone, when the
    /// original game shows them for the item. A remade outfit stands for the
    /// clothes that many characters share, so it does not replace these.
    fn own_clothes(&self) -> Option<&str> {
        (self.shown.as_deref())
            .filter(|shown| self.armoured && !people::is_common(self.letter, shown))
    }
}

/// The whole skin of a body as one mesh, also where clothes cover it. A cut
/// through a limb takes the shape of the wound from it.
#[derive(Debug)]
pub struct Core {
    pub mesh: MeshData,
    /// The nodes that move it, and the inverse bind pose of each one.
    pub joints: Vec<usize>,
    pub binds: Vec<Mat4>,
}

impl Core {
    /// The meshes `parts` as one. None when one of them has no skin.
    fn of(parts: &[MeshIr]) -> Option<Self> {
        let mut core = Self {
            mesh: MeshData::default(),
            joints: Vec::new(),
            binds: Vec::new(),
        };
        for part in parts {
            let skin = part.skin.as_ref()?;
            let count = part.positions.len();
            if skin.vertex_joints.len() != count
                || skin.vertex_weights.len() != count
                || part.normals.len() != count
            {
                return None;
            }
            let slots: Vec<u16> = (skin.joints.iter().zip(&skin.inverse_binds))
                .map(|(&joint, bind)| {
                    let bind = to_mat4(bind);
                    let known = (core.joints.iter().zip(&core.binds))
                        .position(|(own, at)| *own == joint && at.abs_diff_eq(bind, 1e-5));
                    let slot = known.unwrap_or_else(|| {
                        core.joints.push(joint);
                        core.binds.push(bind);
                        core.joints.len() - 1
                    });
                    u16::try_from(slot).ok()
                })
                .collect::<Option<_>>()?;
            let mesh = &mut core.mesh;
            let first = u32::try_from(mesh.positions.len()).ok()?;
            mesh.positions.extend(&part.positions);
            mesh.normals.extend(&part.normals);
            mesh.weights.extend(&skin.vertex_weights);
            mesh.joints
                .extend((skin.vertex_joints.iter()).map(|joints| {
                    joints.map(|joint| slots.get(usize::from(joint)).copied().unwrap_or(0))
                }));
            mesh.indices
                .extend(part.indices.iter().map(|corner| first + corner));
        }
        (!core.mesh.indices.is_empty()).then_some(core)
    }
}

/// What a mesh of a dressed body is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Layer<'a> {
    /// The skin or the underwear.
    Body,
    /// A part of an outfit. The list tells for each point whether it is
    /// metal. An empty list means that nothing is.
    Garment(&'a [bool]),
}

/// A body that was put together, at each of its detail levels.
pub struct Remade {
    /// The full model first. There is always at least one. All of them have
    /// the same nodes.
    pub levels: Vec<Dressed>,
    /// The outfits, from the inside out.
    pub worn: Vec<Worn>,
    pub gender: String,
    /// Which points of the meshes are metal, for each level and mesh.
    metal: Vec<Vec<Vec<bool>>>,
    core: OnceLock<Option<Core>>,
    /// The loose cloth of the outfits on the full model.
    cloth: Option<Arc<Model>>,
}

impl Remade {
    /// The place in `levels` of the model for a setting of the character
    /// detail.
    pub fn at(&self, detail: DetailTier) -> usize {
        let wanted = match detail {
            DetailTier::High => 0,
            DetailTier::Medium => 1,
            DetailTier::Low => 2,
        };
        wanted.min(self.levels.len() - 1)
    }

    /// The whole skin, for a cut.
    pub fn core(&self) -> Option<&Core> {
        let make = || Core::of(&self.levels.first()?.core);
        self.core.get_or_init(make).as_ref()
    }

    /// The full model without its clothes but in its shoes, to measure the body
    /// on (`crate::settled::Fit`). None when it wears no outfit.
    pub(crate) fn undressed(&self) -> Option<ModelIr> {
        let full = self.levels.first()?;
        let worn = !full.outfits.is_empty() && !full.core.is_empty();
        worn.then(|| character_gen::undressed::undressed(&full.ir, &full.core))
    }

    /// The loose cloth of the outfits on the full model.
    #[cfg(feature = "probes")]
    pub(crate) fn cloth(&self) -> Option<&Model> {
        self.cloth.as_deref()
    }

    /// What the mesh number `mesh` of the model `level` is.
    pub fn layer(&self, level: usize, mesh: usize) -> Layer<'_> {
        let garment = (self.levels.get(level)).is_some_and(|level| {
            let ir = &level.ir;
            (ir.meshes.get(mesh)).is_some_and(|mesh| is_garment(&ir.nodes[mesh.node].name))
        });
        match garment {
            true => Layer::Garment(
                (self.metal.get(level).and_then(|level| level.get(mesh)))
                    .map_or(&[], Vec::as_slice),
            ),
            false => Layer::Body,
        }
    }

    /// How far the outfits lift an object on a slot, in metres.
    pub fn lift(&self, slot: &str) -> f32 {
        (self.worn.iter())
            .filter_map(|worn| worn.garment.file.info.lift.get(slot))
            .fold(0.0, |most, lift| most.max(*lift))
    }

    /// By how many degrees the outfits turn the upper arms outward
    /// (`arms_out::ArmsSpread`).
    pub fn arms_out(&self) -> f32 {
        (self.worn.iter())
            .map(|worn| worn.garment.file.info.arms_out)
            .fold(0.0, f32::max)
    }
}

/// Things that were read or made once, by a text that names them. The first
/// thread that wants a thing makes it, and the others wait for that one.
pub(crate) struct Kept<T> {
    known: Mutex<Known<T>>,
    most: usize,
}

struct Known<T> {
    /// The things that are kept. The thing that was used last stands at the
    /// end.
    all: Vec<(String, Slot<T>)>,
    /// Things that had to leave the list. They can still be found while
    /// something else holds them, such as a body in the scene.
    held: Vec<(String, Weak<T>)>,
}

type Slot<T> = Arc<OnceLock<Result<Arc<T>, String>>>;

impl<T> Kept<T> {
    pub(crate) const fn new(most: usize) -> Self {
        Self {
            known: Mutex::new(Known {
                all: Vec::new(),
                held: Vec::new(),
            }),
            most,
        }
    }

    pub(crate) fn get(
        &self,
        key: String,
        make: impl FnOnce() -> Result<T, String>,
    ) -> Result<Arc<T>, String> {
        let slot = {
            let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
            let Known { all, held } = &mut *known;
            let entry = match all.iter().position(|(own, _)| *own == key) {
                Some(at) => all.remove(at),
                None => {
                    let slot = Slot::default();
                    let thing = held.iter().find(|(own, _)| *own == key);
                    if let Some(thing) = thing.and_then(|(_, thing)| thing.upgrade()) {
                        let _ = slot.set(Ok(thing));
                    }
                    (key, slot)
                }
            };
            let slot = Arc::clone(&entry.1);
            if all.len() >= self.most {
                let (key, oldest) = all.remove(0);
                held.retain(|(own, thing)| *own != key && thing.strong_count() > 0);
                if let Some(Ok(thing)) = oldest.get() {
                    held.push((key, Arc::downgrade(thing)));
                }
            }
            all.push(entry);
            slot
        };
        slot.get_or_init(|| make().map(Arc::new)).clone()
    }

    /// The thing with this key, if it was made.
    pub(crate) fn find(&self, key: &str) -> Option<Arc<T>> {
        let known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, slot)) = known.all.iter().find(|(own, _)| own == key) {
            return slot.get()?.as_ref().ok().cloned();
        }
        let (_, thing) = known.held.iter().find(|(own, _)| own == key)?;
        thing.upgrade()
    }
}

static PEOPLE: Kept<Vec<Person>> = Kept::new(TABLES_KEPT);
static ITEMS: Kept<Vec<Item>> = Kept::new(TABLES_KEPT);
static BODY_FILES: Kept<BodyFile> = Kept::new(TABLES_KEPT);
static FIGURES: Kept<Figure> = Kept::new(TABLES_KEPT);
static BANKS: Kept<Bank> = Kept::new(BANKS_KEPT);
static SOFT: Kept<SoftBodyWeightBank> = Kept::new(BANKS_KEPT);
static GARMENTS: Kept<Garment> = Kept::new(GARMENTS_KEPT);
static BODIES: Kept<Remade> = Kept::new(BODIES_KEPT);
static HEADS: Kept<Vec<ModelIr>> = Kept::new(BODIES_KEPT);

/// The skin tones of the bodies and heads that a person's file colours, by the
/// keys behind the names of their models.
static TONES: Mutex<BTreeMap<String, [f32; 3]>> = Mutex::new(BTreeMap::new());

/// Notes the skin tone of the model with the key `key`.
fn colour_skin(key: &str, tone: Option<[f32; 3]>) {
    if let Some(tone) = tone {
        let mut tones = TONES.lock().unwrap_or_else(PoisonError::into_inner);
        tones.insert(key.to_string(), tone);
    }
}

/// Gives the model `new`, which was made from the model `old`, the same skin tone.
pub(crate) fn same_skin(old: &str, new: &str) {
    if let Some((_, key)) = new.split_once(MADE) {
        colour_skin(key, skin_tone(old));
    }
}

/// The `skin_tone` of the skin of the model `name`, when it is a dressed body or
/// a head that a person's file colours. It stands in for the one of the textures,
/// which other persons share.
pub fn skin_tone(name: &str) -> Option<[f32; 3]> {
    let (_, key) = name.split_once(MADE)?;
    let tones = TONES.lock().unwrap_or_else(PoisonError::into_inner);
    tones.get(key).copied()
}

/// The heads of persons that no slider moves. The files hold them as they are.
static PLAIN_HEADS: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

/// The lines that were written once.
static SAID: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

/// Whether `line` is new. The same character may be built many times, and the
/// log should have its line once.
fn new_line(line: &str) -> bool {
    let mut said = SAID.lock().unwrap_or_else(PoisonError::into_inner);
    said.insert(line.to_string())
}

/// A text that changes when a file changes.
fn stamp(file: &Location) -> String {
    match file.cache_key_with_mtime() {
        Some((path, at, size, changed)) => {
            format!("{}:{at}:{size}:{changed:?}", path.display())
        }
        // An entry of a packed mod.
        None => {
            let archive = file.kjkm.as_ref().map_or(0, |(a, _)| Arc::as_ptr(a).addr());
            format!("{archive}:{}:{}", file.path.display(), file.size)
        }
    }
}

/// Reads the whole file as it is now. The list of a mod's files holds the sizes
/// from the start of the program, and a tool may have written the file again
/// since then. With the old size, a table that grew would end in the middle of
/// a row, and no body would find its outfit.
fn read(name: &str, file: &Location) -> Result<Vec<u8>, String> {
    let mut file = file.clone();
    if let Some((_, _, size, Some(_))) = file.cache_key_with_mtime() {
        file.size = size;
    }
    file.read()
        .map_err(|why| format!("The file {name} could not be read. {why}"))
}

fn text_of(name: &str, file: &Location) -> Result<String, String> {
    String::from_utf8(read(name, file)?).map_err(|_| format!("The file {name} is not a text."))
}

fn found(resolver: &Resolver, name: &str) -> Result<Location, String> {
    (resolver.mod_location(name))
        .map(|(_, file)| file)
        .ok_or_else(|| format!("The file {name} was not found."))
}

fn unusable(name: &str) -> impl Fn(String) -> String + '_ {
    move |why| format!("The file {name} cannot be used, because {why}.")
}

/// The tables `name` of all mods, the latest mod in the load order first. A
/// table that cannot be read is told once and left out.
fn tables<T>(
    resolver: &Resolver,
    kept: &Kept<Vec<T>>,
    name: &str,
    parse: fn(&str) -> Result<Vec<T>, String>,
) -> Vec<Arc<Vec<T>>> {
    let name = format!("{FOLDER}/{name}");
    (resolver.mod_layers.iter().rev())
        .filter_map(|layer| {
            let (file, size) = layer.get(&name)?;
            let file = file.location(size);
            let table = kept.get(stamp(&file), || {
                parse(&text_of(&name, &file)?).map_err(unusable(&name))
            });
            match table {
                Ok(table) => Some(table),
                Err(why) => {
                    if new_line(&why) {
                        warn!(target: "viewer", "{} of the mod {}", why, layer.name());
                    }
                    None
                }
            }
        })
        .collect()
}

/// How the tables name a game.
pub(crate) fn game_name(game: Game) -> &'static str {
    match game {
        Game::Kotor2 => "tsl",
        _ => "k1",
    }
}

fn person(resolver: &Resolver, body: &str) -> Option<Person> {
    let game = game_name(resolver.game);
    (tables(resolver, &PEOPLE, "people.json", people::people).iter())
        .find_map(|all| people::person(all, game, body).cloned())
}

/// The body of a character that wears a hero body, dressed in what it wears.
/// None when the character does not wear a hero body, or when nobody remade the
/// item. The game then builds the body as it always did.
pub fn dressed(resolver: &Resolver, asked: &Asked) -> Option<Arc<Remade>> {
    let person = person(resolver, &asked.body)?;
    match make(resolver, &person, asked) {
        Ok(made) => made,
        Err(why) => {
            if new_line(&why) {
                warn!(target: "viewer", "{} cannot wear a remade body. {why}", asked.body);
            }
            None
        }
    }
}

/// Whether the mesh on the node `node` of a dressed body belongs to an outfit.
pub(crate) fn is_garment(node: &str) -> bool {
    (node.get(..GARMENT.len())).is_some_and(|start| start.eq_ignore_ascii_case(GARMENT))
}

/// The loose cloth of a dressed body.
fn cloth_of(body: &Uncut) -> Option<Model> {
    let surface = BodySurface::of(body.plain, body.outfits, body.plain_guides)
        .inspect_err(|why| warn!(target: "viewer", "{}: no loose cloth: {why}", body.plain.name))
        .ok()?;
    Model::dressed(body.shaped, body.guides, &surface)
}

/// The solver of everything that hangs loose on the body `ir` with the head
/// `head`: the cloth of a remade outfit, the robes of the game, and the hair.
/// Every body in play gets its solver here.
pub(crate) fn loose(
    (cache, made): (&mut BTreeMap<String, Option<ModelIr>>, &mut Wearables),
    resolver: &Resolver,
    (ir, head): (&ModelIr, Option<&str>),
) -> Result<Option<Arc<Model>>, String> {
    let own = crate::loose_parts::worn((&mut *cache, made), resolver, (ir, head))?;
    let cloth = (of(&ir.name))
        .filter(|_| crate::loose_parts::wanted())
        .and_then(|body| body.cloth.clone());
    let Some(cloth) = cloth else {
        return Ok(own);
    };
    if own.is_none() {
        return Ok(Some(cloth));
    }
    // The hair has a solver too, so this body needs a model with both.
    let head = match head.filter(|head| !head.eq_ignore_ascii_case("none")) {
        Some(head) => crate::viewer::cached(cache, resolver, head)?,
        None => None,
    };
    let clips = crate::viewer::chain_clips(cache, resolver, ir)?;
    let clips: Vec<_> = clips.iter().collect();
    let Some(mut both) = Model::new(ir, head.as_ref(), &clips, Some(resolver.game)) else {
        return Ok(Some(cloth));
    };
    both.garments.clone_from(&cloth.garments);
    Ok(Some(Arc::new(both)))
}

/// How metallic a texture is, in few pixels.
struct Metal {
    size: [usize; 2],
    share: Vec<u8>,
}

impl Metal {
    /// Reads the green channel of the map `name` with the ending `_rm`.
    fn read(resolver: &Resolver, name: &str) -> Option<Self> {
        let map = companion_texture_arc(resolver, &format!("{name}_rm"), None)?;
        let size =
            |level: usize| [map.width, map.height].map(|side| (side as usize >> level).max(1));
        let level = (0..map.mips.len())
            .find(|&level| size(level).into_iter().max() <= Some(METAL_PIXELS))
            .or(map.mips.len().checked_sub(1))?;
        let [width, height] = size(level);
        let pixels = level_rgba(map.encoding, &map.mips[level], width, height)?;
        let share: Vec<u8> = pixels.as_chunks::<4>().0.iter().map(|p| p[1]).collect();
        (share.len() >= width * height && share.iter().any(|share| *share > 127)).then_some(Self {
            size: [width, height],
            share,
        })
    }

    fn is_at(&self, uv: [f32; 2]) -> bool {
        let [x, y] = [0, 1].map(|axis| {
            let size = self.size[axis];
            ((uv[axis].rem_euclid(1.0) * size as f32) as usize).min(size - 1)
        });
        self.share[y * self.size[0] + x] > 127
    }
}

/// Which points of each mesh of a dressed body are metal. The list of a mesh
/// is empty when none of them is.
fn metal_points(
    resolver: &Resolver,
    ir: &ModelIr,
    maps: &mut BTreeMap<String, Option<Metal>>,
) -> Vec<Vec<bool>> {
    (ir.meshes.iter())
        .map(|mesh| {
            let Some(texture) =
                (mesh.texture.as_deref()).filter(|_| is_garment(&ir.nodes[mesh.node].name))
            else {
                return Vec::new();
            };
            let map = (maps.entry(texture.to_ascii_lowercase()))
                .or_insert_with_key(|name| Metal::read(resolver, name));
            match map {
                Some(map) => mesh.uv1.iter().map(|uv| map.is_at(*uv)).collect(),
                None => Vec::new(),
            }
        })
        .collect()
}

/// The dressed body that the model `name` belongs to (`ModelIr::name`).
pub fn of(name: &str) -> Option<Arc<Remade>> {
    BODIES.find(name.split_once(MADE)?.1)
}

/// Whether the model `name` is a dressed body, or the head of a person in the
/// tables. Characters that wear the same one share its meshes.
pub fn is_shared(name: &str) -> bool {
    let plain = PLAIN_HEADS.lock().unwrap_or_else(PoisonError::into_inner);
    name.contains(MADE) || plain.contains(&name.to_ascii_lowercase())
}

/// The textures of the smaller models of a dressed body that its model `ir`
/// does not have.
pub fn other_textures(ir: &ModelIr) -> Vec<String> {
    let Some(body) = of(&ir.name) else {
        return Vec::new();
    };
    let own: BTreeSet<&str> = (ir.meshes.iter())
        .filter_map(|mesh| mesh.texture.as_deref())
        .collect();
    let others: BTreeSet<&str> = (body.levels.iter())
        .skip_while(|level| level.ir.name != ir.name)
        .flat_map(|level| &level.ir.meshes)
        .filter_map(|mesh| mesh.texture.as_deref())
        .filter(|name| !own.contains(name))
        .collect();
    others.into_iter().map(str::to_string).collect()
}

/// The head `head` of a character, moved to the sliders of the person. None
/// when the head stays as its file has it.
pub fn head(resolver: &Resolver, asked: &Asked, head: &str, detail: DetailTier) -> Option<ModelIr> {
    let person = person(resolver, &asked.body)?;
    let own = person.head.as_deref()?;
    if !own.eq_ignore_ascii_case(crate::model_file::base_model_name(head).as_str()) {
        return None;
    }
    match shaped_head(resolver, &person, own) {
        Ok(levels) => {
            let Some(levels) = levels else {
                let mut plain = PLAIN_HEADS.lock().unwrap_or_else(PoisonError::into_inner);
                plain.insert(own.to_ascii_lowercase());
                return None;
            };
            let wanted = match detail {
                DetailTier::High => 0,
                DetailTier::Medium => 1,
                DetailTier::Low => 2,
            };
            levels.get(wanted).or(levels.last()).cloned()
        }
        Err(why) => {
            if new_line(&why) {
                warn!(target: "viewer", "The head {own} keeps its plain shape. {why}");
            }
            None
        }
    }
}

/// The files that every body of a gender needs.
struct Basis {
    body: Arc<BodyFile>,
    bank: Arc<Bank>,
    figure: Arc<Figure>,
    soft: Option<Arc<SoftBodyWeightBank>>,
}

impl Basis {
    fn read(resolver: &Resolver, person: &Person) -> Result<Self, String> {
        let gender = person.gender.to_ascii_lowercase();
        let name = format!("{FOLDER}/body_{gender}.kjkgear");
        let file = found(resolver, &name)?;
        let body = BODY_FILES.get(stamp(&file), || {
            BodyFile::from_bytes(&read(&name, &file)?).map_err(unusable(&name))
        })?;
        let bank = match gender.as_str() {
            "female" => "mpfb_morphs/mpfbf.mpfbm",
            _ => "mpfb_morphs/mpfbm.mpfbm",
        };
        let file = found(resolver, bank)?;
        let bank = BANKS.get(stamp(&file), || {
            Bank::from_bytes(&read(bank, &file)?).map_err(unusable(bank))
        })?;
        let figure = match &person.character {
            None => Arc::default(),
            Some(id) => {
                let name = format!("characters/{}.json", id.to_ascii_lowercase());
                let file = found(resolver, &name)?;
                FIGURES.get(stamp(&file), || {
                    let text = text_of(&name, &file)?;
                    let mut figure = Figure::from_text(&text).map_err(unusable(&name))?;
                    let wanted = figure.underwear(&format!("{}_undw", bank.prefix));
                    if let Some(texture) = wanted.filter(|name| !resolver.mod_only_texture(name)) {
                        warn!(
                            target: "viewer",
                            "{name} names the underwear {}, but the texture {texture} was not \
                             found. The packed colour is shown.",
                            figure.look.underwear
                        );
                        figure.look.underwear.clear();
                    }
                    Ok(figure)
                })?
            }
        };
        let name = format!("{FOLDER}/soft_{gender}.kjkphys");
        let soft = match resolver.mod_location(&name) {
            Some((_, file)) => Some(SOFT.get(stamp(&file), || {
                SoftBodyWeightBank::from_bytes(&read(&name, &file)?).map_err(unusable(&name))
            })?),
            None => None,
        };
        Ok(Self {
            body,
            bank,
            figure,
            soft,
        })
    }
}

/// The outfit for the item that a character wears.
fn garment(
    resolver: &Resolver,
    basis: &Basis,
    person: &Person,
    asked: &Asked,
) -> Result<Option<Worn>, String> {
    let game = game_name(resolver.game);
    let found_item =
        (tables(resolver, &ITEMS, "equipment.json", people::items).iter()).find_map(|all| {
            let who = (game, person.gender.as_str(), asked.body.as_str());
            people::item_on(all, who, (asked.letter, asked.variation)).cloned()
        });
    let Some(item) = found_item else {
        return Ok(None);
    };
    let gear = format!("{FOLDER}/{}.kjkgear", item.outfit.to_ascii_lowercase());
    let file = found(resolver, &gear)?;
    let garment = GARMENTS.get(stamp(&file), || {
        let bytes = read(&gear, &file)?;
        let info = character_gen::wardrobe::OutfitFile::from_bytes(&bytes, &basis.body)
            .map_err(unusable(&gear))?
            .info;
        let bank = format!("{FOLDER}/{}", info.bank.to_ascii_lowercase());
        let bank = read(&bank, &found(resolver, &bank)?)?;
        // Without this file the outfit follows the bones alone.
        let soft = format!("{FOLDER}/{}.kjkphys", item.outfit.to_ascii_lowercase());
        let soft = match resolver.mod_location(&soft) {
            Some((_, file)) => Some(read(&soft, &file)?),
            None => None,
        };
        Garment::from_bytes(&bytes, &bank, soft.as_deref(), &basis.body).map_err(unusable(&gear))
    })?;
    Ok(Some(Worn {
        garment,
        look: item.look,
    }))
}

/// The body of `person`, dressed in what `asked` says. None when nobody remade
/// the item, and when the character has clothes of its own for it.
pub(crate) fn make(
    resolver: &Resolver,
    person: &Person,
    asked: &Asked,
) -> Result<Option<Arc<Remade>>, String> {
    // A name such as `p_carthbh` in `--body` is no model of the game. It asks for
    // the outfit.
    if let Some(own) = asked.own_clothes()
        && resolver.find(own, ResType::MDL).is_some()
    {
        let line = format!(
            "{} has clothes of its own for an item with the letter {}, so the body {own} of the \
             game is shown.",
            asked.body, asked.letter
        );
        if new_line(&line) {
            info!(target: "viewer", "{line}");
        }
        return Ok(None);
    }
    let start = Instant::now();
    let basis = Basis::read(resolver, person)?;
    let worn = match asked.armoured {
        false => Vec::new(),
        true => match garment(resolver, &basis, person, asked)? {
            Some(worn) => vec![worn],
            None => {
                let line = format!(
                    "{} wears an item with the letter {} and the texture {}. Nobody remade it \
                     for a {} body, so the body of the game is shown.",
                    asked.body, asked.letter, asked.variation, person.gender
                );
                if new_line(&line) {
                    info!(target: "viewer", "{line}");
                }
                return Ok(None);
            }
        },
    };
    let model = |name: &str| crate::viewer::model(resolver, name);
    let mut skins = BTreeMap::new();
    if !basis.body.model.eq_ignore_ascii_case(&asked.body)
        && let Some(own) = model(&asked.body)?
    {
        skins = skins_of(&own);
        skins.retain(|mesh, _| mesh.starts_with(HERO));
    }
    let tailor = Tailor {
        bank: &basis.bank,
        body: &basis.body,
        figure: &basis.figure,
        worn: &worn,
        skins: &skins,
        soft: basis.soft.as_deref(),
    };
    let Some(key) = tailor.key(character_gen::bank::Side::Body) else {
        return Ok(None);
    };
    // A body with textures of its own was baked, and they have its tone.
    let tone = basis.figure.skin_tone(character_gen::bank::Side::Body);
    colour_skin(&key, tone.filter(|_| skins.is_empty()));
    let read = start.elapsed();
    let mut new = false;
    let made = BODIES.get(key, || {
        new = true;
        let mut cloth = None;
        let mut levels = tailor.body(&model, &mut |body| cloth = cloth_of(&body))?;
        let core = levels[0].core.clone();
        for level in &mut levels {
            // A cut leaves pieces that follow the bones of the ragdoll.
            let bones: Vec<usize> = (ragdoll::humanoid::PLAN.parts.iter())
                .filter_map(|part| level.ir.node_index(part.node))
                .collect();
            offer_bones(&mut level.ir, &core, &bones);
        }
        let cloth = cloth.map(|cloth| {
            let full = &levels[0];
            let kept: Vec<(usize, &[u32])> = (full.kept.iter())
                .map(|(mesh, points)| (*mesh, points.as_slice()))
                .collect();
            let mut cloth = cloth.compacted(&kept, &full.ir);
            for (number, level) in levels.iter().enumerate().skip(1) {
                cloth = cloth.with_level(&full.ir, number, &level.ir);
            }
            cloth.name = full.ir.name.to_ascii_lowercase();
            Arc::new(cloth)
        });
        let mut maps = BTreeMap::new();
        let metal = (levels.iter())
            .map(|level| metal_points(resolver, &level.ir, &mut maps))
            .collect();
        Ok(Remade {
            levels,
            worn: worn.clone(),
            gender: person.gender.clone(),
            metal,
            core: OnceLock::new(),
            cloth,
        })
    })?;
    if new {
        let sizes: Vec<String> = (made.levels.iter())
            .map(|level| {
                let triangles: usize = (level.ir.meshes.iter())
                    .map(|mesh| mesh.indices.len() / 3)
                    .sum();
                triangles.to_string()
            })
            .collect();
        info!(
            target: "viewer",
            "made the body {} for {} in {:.0} ms, after {:.0} ms for its files; triangles: {}",
            made.levels[0].ir.name,
            asked.body,
            (start.elapsed() - read).as_secs_f64() * 1e3,
            read.as_secs_f64() * 1e3,
            sizes.join(", ")
        );
        for note in made.levels.iter().flat_map(|level| &level.notes) {
            if new_line(note) {
                warn!(target: "viewer", "{note}");
            }
        }
    }
    Ok(Some(made))
}

fn shaped_head(
    resolver: &Resolver,
    person: &Person,
    head: &str,
) -> Result<Option<Arc<Vec<ModelIr>>>, String> {
    if person.character.is_none() {
        return Ok(None);
    }
    let basis = Basis::read(resolver, person)?;
    let tailor = Tailor {
        bank: &basis.bank,
        body: &basis.body,
        figure: &basis.figure,
        worn: &[],
        skins: &BTreeMap::new(),
        soft: None,
    };
    let Some(key) = tailor.key(character_gen::bank::Side::Head) else {
        return Ok(None);
    };
    let model = |name: &str| crate::viewer::model(resolver, name);
    let levels = HEADS.get(format!("{head}{MADE}{key}"), || {
        (tailor.head(head, &model)?).ok_or_else(|| "It has no sliders.".to_string())
    })?;
    // A baked head has a face of its own, which is painted in its tone.
    let plain = format!("{}_face", basis.bank.prefix);
    let packed = (levels.iter().flat_map(|level| &level.meshes))
        .filter_map(|mesh| mesh.texture.as_deref())
        .any(|texture| texture.eq_ignore_ascii_case(&plain));
    let tone = basis.figure.skin_tone(character_gen::bank::Side::Head);
    colour_skin(&key, tone.filter(|_| packed));
    Ok(Some(levels))
}
