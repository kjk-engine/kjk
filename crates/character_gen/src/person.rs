//! One dressed body, and the head on it, for a person with sliders.
//!
//! `Tailor` starts with the hero body as its file has it. It moves the body
//! and the outfits to the sliders of the person, takes out the triangles that
//! the clothes hide, and puts on the textures of the chosen look. It does this
//! for each detail level. The work takes a moment, so the game runs it on a
//! worker thread.
//!
//! The character creator in Studio does the same steps in the same order
//! (`creator::model`), but it keeps every step so that a slider can move at
//! once. The game needs only the result.

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

use asset_odyssey::model::{MADE, MeshIr, ModelIr, file_name, fresh_id};
use serde::{Deserialize, Serialize};

use crate::bank::{Bank, BankSum, Changes, Side};
use crate::cloth::{WornGuide, shape_guides, worn_guides};
use crate::dressing::{self, ENDINGS, Tuck, whole_name};
use crate::follow::Follow;
use crate::helper_joints::{self, HelperJoint};
use crate::regions::Regions;
use crate::shape::{Bound, bones_of, place_bones};
use crate::soft_body::{SoftBodySettings, SoftBodyWeightBank};
use crate::swing::{self, Swing};
use crate::wardrobe::{BodyFile, GARMENT, LEVELS, OutfitFile};

/// The bare body that the packed bodies also hold. A dressed character does
/// not need it, because it wears its underwear.
pub const BARE: &str = "mhr_body_bare";

/// How the underwear holds the chest when nothing else is chosen.
const FIT: &str = "supported";

/// The `skin_tone` that the packed textures of the hero heads and bodies have,
/// from `SKIN` in `tools/hero_human/stage.py`. A person's own tone multiplies
/// it. Head and body use the same number, so another one here shows as an edge
/// at the neck.
pub const SKIN_TONE: [f32; 3] = [1.0, 0.98, 0.965];

/// The ending of the texture of the sports underwear. The other colours have
/// their name behind it, such as `mpfbm_undw_olive`.
const UNDERWEAR: &str = "_undw";

/// The colour of the packed underwear.
const PLAIN_UNDERWEAR: &str = "charcoal";

/// The shape and the plain colours of a person, from `characters/<id>.json`.
/// The file holds more, such as the makeup and the hair. `character bake`
/// writes those things into the person's own model files.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Figure {
    /// The sliders that are not at rest.
    pub sliders: BTreeMap<String, f32>,
    /// Complete faces and how much of each the person has.
    pub shapes: BTreeMap<String, f32>,
    /// Faces for single regions of the head.
    pub regions: BTreeMap<String, BTreeMap<String, f32>>,
    pub look: FigureLook,
    pub skin: FigureSkin,
}

/// The skin of a person.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FigureSkin {
    /// What the colour of the packed skin is multiplied by.
    pub tone: [f32; 3],
}

impl Default for FigureSkin {
    fn default() -> Self {
        Self { tone: [1.0; 3] }
    }
}

/// The part of a person's look that changes the shape and the plain colours.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FigureLook {
    /// How the underwear holds the chest: `supported`, `natural` or
    /// `compressed`.
    pub fit: String,
    /// The colour of the underwear, such as `olive`. An empty text is the
    /// packed colour.
    pub underwear: String,
    /// The material keys of the skin, and those of the body alone. The game
    /// takes `skin_tone` from them.
    pub skin_keys: BTreeMap<String, serde_json::Value>,
    pub body_keys: BTreeMap<String, serde_json::Value>,
}

/// The colour in the material keys `keys` that multiplies the skin.
fn tone_in(keys: &BTreeMap<String, serde_json::Value>) -> Option<[f32; 3]> {
    serde_json::from_value(keys.get("skin_tone")?.clone()).ok()
}

impl Figure {
    pub fn from_text(text: &str) -> Result<Self, String> {
        let figure: Self = serde_json::from_str(text).map_err(|e| e.to_string())?;
        let numbers = (figure.sliders.values())
            .chain(figure.shapes.values())
            .chain(figure.regions.values().flat_map(BTreeMap::values));
        for number in numbers {
            if !number.is_finite() {
                return Err("a slider has no number".into());
            }
        }
        let tones = [Side::Head, Side::Body].map(|side| figure.skin_tone(side));
        if (tones.iter().flatten().flatten()).any(|part| !(0.0..=4.0).contains(part)) {
            return Err("a part of the skin tone is not between 0 and 4".into());
        }
        Ok(figure)
    }

    /// The `skin_tone` of the packed skin of this person's head or body, as the
    /// character creator sets it. None when it stays as the textures have it.
    pub fn skin_tone(&self, side: Side) -> Option<[f32; 3]> {
        let body = (tone_in(&self.look.body_keys)).filter(|_| side == Side::Body);
        let own = tone_in(&self.look.skin_keys);
        body.or_else(|| {
            let tone = self.skin.tone;
            (own.is_some() || tone != [1.0; 3]).then(|| {
                let rest = own.unwrap_or(SKIN_TONE);
                std::array::from_fn(|part| rest[part] * tone[part])
            })
        })
    }

    /// The texture of the underwear for the packed one `texture`. None for any
    /// other texture, and when the person wears the packed colour.
    pub fn underwear(&self, texture: &str) -> Option<String> {
        let colour = self.look.underwear.as_str();
        let other = !colour.is_empty() && !colour.eq_ignore_ascii_case(PLAIN_UNDERWEAR);
        let lower = texture.to_ascii_lowercase();
        (other && lower.ends_with(UNDERWEAR))
            .then(|| format!("{lower}_{}", colour.to_ascii_lowercase()))
    }
}

/// An outfit's file and its movement for every slider.
#[derive(Debug)]
pub struct Garment {
    pub file: OutfitFile,
    pub bank: Bank,
    /// The points that swing softly with the body.
    pub soft: Option<SoftBodyWeightBank>,
    /// Tells this version of the files from another one.
    stamp: String,
}

impl Garment {
    /// Reads `<outfit>.kjkgear`, the slider bank of the outfit, and its
    /// `<outfit>.kjkphys` when it has one, for the body `body`.
    pub fn from_bytes(
        gear: &[u8],
        bank: &[u8],
        soft: Option<&[u8]>,
        body: &BodyFile,
    ) -> Result<Self, String> {
        let mut hash = blake3::Hasher::new();
        hash.update(gear);
        for file in [bank, soft.unwrap_or(&[])] {
            hash.update(&(file.len() as u64).to_le_bytes());
        }
        Ok(Self {
            file: OutfitFile::from_bytes(gear, body)?,
            bank: Bank::from_bytes(bank)?,
            soft: soft.map(SoftBodyWeightBank::from_bytes).transpose()?,
            stamp: short(&hash),
        })
    }
}

/// An outfit that a person wears.
#[derive(Debug, Clone)]
pub struct Worn {
    pub garment: Arc<Garment>,
    /// The name of its look. An unknown name gives the usual look.
    pub look: String,
}

/// A finished body at one detail level.
#[derive(Debug, Clone)]
pub struct Dressed {
    pub ir: ModelIr,
    /// 0 is the full model.
    pub level: usize,
    /// The places of the meshes of each outfit in `ir.meshes`, in the order
    /// of `Tailor::worn`.
    pub outfits: Vec<Range<usize>>,
    /// For each mesh of `ir`, the number that the mesh and each of its points
    /// had in the packed model. Points that only hidden triangles used are
    /// gone.
    pub kept: Vec<(usize, Vec<u32>)>,
    /// The whole skin of the body, also where clothes cover it. It is never
    /// drawn. A cut through a limb takes the shape of the wound from it. Only
    /// the full model has it.
    pub core: Vec<MeshIr>,
    /// The bones of the chest and the buttocks. Only the full model has them.
    pub swing: Option<Swing>,
    /// The helper joints of the outfits. They are the same at every level.
    pub joints: Vec<HelperJoint>,
    /// What the person should know, such as a mesh of another version.
    pub notes: Vec<String>,
}

/// The full model in its clothes, before the hidden triangles are taken out.
/// The loose cloth is measured on it (`Tailor::body`).
pub struct Uncut<'a> {
    /// The body as the files have it, and the guides on it.
    pub plain: &'a ModelIr,
    pub plain_guides: &'a [WornGuide],
    /// The body with the sliders of the person, and the guides on it.
    pub shaped: &'a ModelIr,
    pub guides: &'a [WornGuide],
    /// The places of the meshes of each outfit in both models.
    pub outfits: &'a [Range<usize>],
}

/// Reads a model by its name. `Ok(None)` means that there is no such model.
pub type Read<'a> = dyn Fn(&str) -> Result<Option<ModelIr>, String> + Sync + 'a;

/// A body in its outfits as the files have it, at one detail level.
struct Packed {
    ir: ModelIr,
    /// The places of the meshes of each outfit.
    outfits: Vec<Range<usize>>,
    /// The helper joints of all outfits.
    joints: Vec<HelperJoint>,
}

/// Everything that decides how a person's body and head look.
pub struct Tailor<'a> {
    pub bank: &'a Bank,
    pub body: &'a BodyFile,
    pub figure: &'a Figure,
    /// The outfits, from the inside out.
    pub worn: &'a [Worn],
    /// The person's own textures, by the name of the body's mesh without the
    /// packer's ending. The other meshes keep the textures of the model.
    pub skins: &'a BTreeMap<String, String>,
    /// The points of the body that swing softly.
    pub soft: Option<&'a SoftBodyWeightBank>,
}

impl Tailor<'_> {
    /// How the chest is held. An outfit that covers the chest decides it.
    fn fit(&self) -> &str {
        let own = Some(self.figure.look.fit.as_str()).filter(|fit| !fit.is_empty());
        (self.worn.iter())
            .find_map(|worn| worn.garment.file.info.chest_fit.as_deref())
            .or(own)
            .unwrap_or(FIT)
    }

    /// The weight of every channel of the body's bank.
    fn weights(&self) -> Vec<f32> {
        let mut out = Vec::new();
        self.bank.weights(
            &self.figure.sliders,
            &self.figure.shapes,
            &self.figure.regions,
            &[(&format!("chest_fit:{}", self.fit()), 1.0)],
            &mut out,
        );
        out
    }

    /// The key that stands behind the name of the models that this person
    /// gets (`asset_odyssey::model::MADE`). Two persons with the same key have
    /// the same models. None for a head that no slider moves and that has the
    /// packed skin tone, because its model is the one of the file. A body always
    /// has a key, because its file
    /// also has the bare body, which the game does not show.
    pub fn key(&self, side: Side) -> Option<String> {
        let weights = self.weights();
        let tone = self.figure.skin_tone(side);
        let moved = weights.iter().any(|weight| *weight != 0.0);
        if side == Side::Head && !moved && tone.is_none() {
            return None;
        }
        let mut hash = blake3::Hasher::new();
        for weight in weights.iter().chain(tone.iter().flatten()) {
            hash.update(&weight.to_le_bytes());
        }
        if side == Side::Body {
            hash.update(self.body.model.as_bytes());
            hash.update(&[u8::from(self.soft.is_some())]);
            hash.update(
                (self.figure.underwear(UNDERWEAR))
                    .unwrap_or_else(String::new)
                    .as_bytes(),
            );
            for worn in self.worn {
                let info = &worn.garment.file.info;
                let look = info.look(&worn.look).map_or("", |look| &look.name);
                for text in [&info.name, &worn.garment.stamp, look] {
                    hash.update(text.as_bytes());
                    hash.update(&[0]);
                }
            }
            for text in self.skins.iter().flat_map(|(mesh, skin)| [mesh, skin]) {
                hash.update(text.as_bytes());
                hash.update(&[0]);
            }
        }
        Some(short(&hash))
    }

    /// Makes the body at every detail level that has a model. The first one
    /// is the full model. All of them have the nodes of the full model, so
    /// one skeleton can move them all.
    ///
    /// `cloth` is called once when a part of the outfits hangs loose. The
    /// numbers of the meshes and points that it sees change afterwards
    /// (`Dressed::kept`).
    pub fn body(&self, read: &Read, cloth: &mut dyn FnMut(Uncut)) -> Result<Vec<Dressed>, String> {
        let name = &self.body.model;
        let weights = self.weights();
        let mut sum = BankSum::new(self.bank, Arc::default());
        let changes = sum.set(self.bank, &weights);
        let moves = changes.nodes || changes.meshes.contains(&true);
        let missing = |name: &str| format!("The model {name} was not found.");
        let packed = self.packed(read, 0)?.ok_or_else(|| missing(name))?;
        let (base, places, mut joints) = (Arc::new(packed.ir), packed.outfits, packed.joints);
        let mut now = (*base).clone();
        if moves {
            let all = Changes::all(self.bank);
            let bound = Bound::on(self.bank, Side::Body, Arc::clone(&base))
                .ok_or_else(|| misfit(&self.bank.prefix, name))?;
            bound.apply(self.bank, &sum, &all, &mut now);
            for worn in self.worn {
                self.move_garment(&worn.garment, &weights, &base, &mut now)?;
            }
            helper_joints::settle(&mut now, &mut joints);
        }
        let mut full = Vec::with_capacity(self.worn.len());
        for worn in (self.worn.iter()).filter(|worn| !worn.garment.file.cloth.is_empty()) {
            let name = &worn.garment.file.info.model;
            full.push((worn, read(name)?.ok_or_else(|| missing(name))?));
        }
        if !full.is_empty() {
            let own: Vec<_> = (self.worn.iter().zip(&places))
                .filter_map(|(worn, at)| {
                    let (_, model) = full.iter().find(|(own, _)| std::ptr::eq(*own, worn))?;
                    Some((&worn.garment.file, model, at.clone()))
                })
                .collect();
            let plain_guides = worn_guides(&base, &own)?;
            let mut guides = plain_guides.clone();
            shape_guides(&mut guides, |channel| {
                (self.bank.channels.get(channel)).map_or(0.0, |&at| weights[at])
            });
            cloth(Uncut {
                plain: &base,
                plain_guides: &plain_guides,
                shaped: &now,
                guides: &guides,
                outfits: &places,
            });
        }
        let shaped = &now;
        let lower = |level: usize| -> Result<Option<Dressed>, String> {
            let Some(packed) = self.packed(read, level)? else {
                return Ok(None);
            };
            let (own, places) = (packed.ir, packed.outfits);
            let mut ir = own.clone();
            let moved = if moves {
                let follow = Follow::find(&base, &own);
                follow.apply((&base, shaped), &own, &mut ir, None)
            } else {
                (0..ir.meshes.len()).collect()
            };
            if !self.worn.is_empty() {
                Tuck::find(&own, &places).apply(&mut ir, &moved);
            }
            if moves {
                let bones = bones_of(self.bank, Side::Body, &own);
                place_bones(&bones, &sum, &own, &mut ir);
            }
            self.finish(ir, level, places).map(Some)
        };
        // The smaller models do not depend on each other.
        let smaller = std::thread::scope(|scope| {
            let lower = &lower;
            let jobs: Vec<_> = (1..LEVELS)
                .map(|level| scope.spawn(move || lower(level)))
                .collect();
            (jobs.into_iter())
                .map(|job| {
                    job.join()
                        .unwrap_or_else(|_| Err("A smaller model could not be made.".into()))
                })
                .collect::<Result<Vec<_>, _>>()
        })?;
        let mut made = vec![self.finish(now, 0, places)?];
        made[0].joints = joints;
        for mut lower in smaller.into_iter().flatten() {
            share_nodes(&mut lower.ir, &made[0].ir)?;
            lower.joints.clone_from(&made[0].joints);
            made.push(lower);
        }
        Ok(made)
    }

    /// Moves the head `name` to the sliders, at every detail level that has a
    /// model. None when the sliders do not move the head.
    pub fn head(&self, name: &str, read: &Read) -> Result<Option<Vec<ModelIr>>, String> {
        let Some(key) = self.key(Side::Head) else {
            return Ok(None);
        };
        let base = read(name)?.ok_or_else(|| format!("The model {name} was not found."))?;
        let bound = Bound::on(self.bank, Side::Head, Arc::new(base))
            .filter(Bound::has_whole_face)
            .ok_or_else(|| misfit(&self.bank.prefix, name))?;
        let regions = match self.figure.regions.is_empty() {
            true => Regions::default(),
            false => Regions::new(self.bank, &bound),
        };
        let mut sum = BankSum::new(self.bank, Arc::new(regions));
        sum.set(self.bank, &self.weights());
        let mut full = (*bound.base).clone();
        bound.apply(self.bank, &sum, &Changes::all(self.bank), &mut full);
        let mut made = Vec::with_capacity(LEVELS);
        for ending in &ENDINGS[1..] {
            let Some(own) = read(&format!("{name}{ending}"))? else {
                continue;
            };
            let mut ir = own.clone();
            Follow::find(&bound.base, &own).apply((&bound.base, &full), &own, &mut ir, None);
            place_bones(&bones_of(self.bank, Side::Head, &own), &sum, &own, &mut ir);
            if let (Some(now), Some(base)) = (&mut ir.face, &own.face) {
                now.file = Arc::new(sum.face_file(self.bank, &base.file));
            }
            made.push(ir);
        }
        made.insert(0, full);
        for ir in &mut made {
            ir.name = format!("{}{MADE}{key}", file_name(&ir.name));
            ir.id = fresh_id();
        }
        Ok(Some(made))
    }

    /// The body and the outfits at a detail level as their files have them.
    fn packed(&self, read: &Read, level: usize) -> Result<Option<Packed>, String> {
        let name = |model: &str| format!("{model}{}", ENDINGS[level]);
        let Some(mut ir) = read(&name(&self.body.model))? else {
            return Ok(None);
        };
        // The full model keeps the bare body until `finish`.
        if level > 0 {
            take_core(&mut ir);
        }
        let (mut outfits, mut joints) = (Vec::with_capacity(self.worn.len()), Vec::new());
        for worn in self.worn {
            let info = &worn.garment.file.info;
            let name = name(&info.model);
            let own = read(&name)?.ok_or_else(|| format!("The model {name} was not found."))?;
            let (at, more) = helper_joints::add_outfit(&mut ir, &own, &info.joints)?;
            outfits.push(at);
            joints.extend(more);
        }
        Ok(Some(Packed {
            ir,
            outfits,
            joints,
        }))
    }

    /// Moves an outfit with the channels of its own bank. The channels have
    /// the names of the body's channels.
    fn move_garment(
        &self,
        garment: &Garment,
        body: &[f32],
        base: &Arc<ModelIr>,
        ir: &mut ModelIr,
    ) -> Result<(), String> {
        let bank = &garment.bank;
        let bound = Bound::on(bank, Side::Body, Arc::clone(base))
            .ok_or_else(|| misfit(&bank.prefix, &garment.file.info.model))?;
        let mut sum = BankSum::new(bank, Arc::default());
        let mut weights = vec![0.0; bank.channel_list.len()];
        for (channel, &at) in &bank.channels {
            weights[at] = (self.bank.channels.get(channel)).map_or(0.0, |&from| body[from]);
        }
        sum.set(bank, &weights);
        // The bones are the body's, and the body moves them.
        let changes = Changes {
            nodes: false,
            ..Changes::all(bank)
        };
        bound.apply(bank, &sum, &changes, ir);
        Ok(())
    }

    /// Adds the bones that let the chest and the buttocks swing.
    fn swing(&self, ir: &mut ModelIr, outfits: &[Range<usize>]) -> Option<Swing> {
        let weights = self.weights();
        let weight =
            |channel: &str| (self.bank.channels.get(channel)).map_or(0.0, |&at| weights[at]);
        let female = self.body.gender.eq_ignore_ascii_case("female");
        let settings = SoftBodySettings::default();
        let params = swing::params(female, self.fit(), weight, settings);
        let own = outfits.first().map_or(ir.meshes.len(), |at| at.start);
        let worn = (self.worn.iter().zip(outfits))
            .filter_map(|(worn, at)| Some((worn.garment.soft.as_ref()?, at.clone())));
        let banks: Vec<_> = std::iter::once((self.soft?, 0..own)).chain(worn).collect();
        swing::add_bones(ir, &banks, params)
    }

    /// Takes the hidden triangles out, puts on the textures and gives the
    /// model its name.
    fn finish(
        &self,
        mut ir: ModelIr,
        level: usize,
        outfits: Vec<Range<usize>>,
    ) -> Result<Dressed, String> {
        let core = take_core(&mut ir);
        let swing = match level {
            0 => self.swing(&mut ir, &outfits),
            _ => None,
        };
        let mut notes = Vec::new();
        if !self.worn.is_empty() {
            let files: Vec<_> = (self.worn.iter().zip(&outfits))
                .map(|(worn, at)| (&worn.garment.file, at.clone()))
                .collect();
            notes = dressing::hide(&mut ir, level, self.body, &files)?.notes;
        }
        for (worn, at) in self.worn.iter().zip(&outfits) {
            let Some(look) = worn.garment.file.info.look(&worn.look) else {
                continue;
            };
            for mesh in &mut ir.meshes[at.clone()] {
                let own = mesh.texture.as_deref().unwrap_or("");
                let found =
                    (look.textures.iter()).find(|(material, _)| material.eq_ignore_ascii_case(own));
                if let Some((_, texture)) = found {
                    mesh.texture = Some(texture.to_ascii_lowercase());
                }
            }
        }
        let skin = outfits.first().map_or(ir.meshes.len(), |at| at.start);
        for mesh in &mut ir.meshes[..skin] {
            let name = ir.nodes[mesh.node].name.to_ascii_lowercase();
            if let Some(texture) = self.skins.get(whole_name(&name)) {
                mesh.texture = Some(texture.to_ascii_lowercase());
            } else if let Some(texture) =
                (mesh.texture.as_deref()).and_then(|texture| self.figure.underwear(texture))
            {
                mesh.texture = Some(texture);
            }
        }
        let (kept, outfits) = compact(&mut ir, &outfits);
        ir.id = fresh_id();
        if let Some(key) = self.key(Side::Body) {
            ir.name = format!("{}{MADE}{key}", file_name(&ir.name));
        }
        Ok(Dressed {
            ir,
            level,
            outfits,
            kept,
            core: if level == 0 { core } else { Vec::new() },
            swing,
            joints: Vec::new(),
            notes,
        })
    }
}

fn misfit(bank: &str, model: &str) -> String {
    format!("The slider bank {bank} does not fit the model {model}.")
}

/// The first 16 characters of a hash.
fn short(hash: &blake3::Hasher) -> String {
    hash.finalize().to_hex()[..16].to_string()
}

/// The textures of the skin and the underwear of a person's own body, by the
/// names of the meshes without the packer's ending.
pub fn skins_of(body: &ModelIr) -> BTreeMap<String, String> {
    (body.meshes.iter())
        .filter_map(|mesh| {
            let name = body.nodes[mesh.node].name.to_ascii_lowercase();
            let own = !name.starts_with(GARMENT) && !name.starts_with(BARE);
            (own.then(|| whole_name(&name).to_string())).zip(mesh.texture.clone())
        })
        .collect()
}

/// Takes the triangles of the bare body out of a body model, because a dressed
/// character wears its underwear. Returns the whole skin: the bare body, or
/// the skin and the underwear of a model that has no bare body.
fn take_core(ir: &mut ModelIr) -> Vec<MeshIr> {
    let ModelIr { nodes, meshes, .. } = ir;
    let starts = |mesh: &MeshIr, with: &str| {
        (nodes[mesh.node].name.get(..with.len()))
            .is_some_and(|start| start.eq_ignore_ascii_case(with))
    };
    let own = || meshes.iter().filter(|mesh| !starts(mesh, GARMENT));
    let bare: Vec<MeshIr> = (own().filter(|mesh| starts(mesh, BARE))).cloned().collect();
    if bare.is_empty() || own().all(|mesh| starts(mesh, BARE)) {
        return own().cloned().collect();
    }
    for mesh in meshes.iter_mut().filter(|mesh| starts(mesh, BARE)) {
        mesh.indices.clear();
    }
    bare
}

/// Gives a smaller model the nodes of the full one. Its meshes then count the
/// nodes of the full model.
fn share_nodes(lower: &mut ModelIr, full: &ModelIr) -> Result<(), String> {
    let find = |node: usize| {
        let name = &lower.nodes[node].name;
        full.node_index(name).ok_or_else(|| {
            format!(
                "The model {} needs the node {name}, and {} does not have it.",
                lower.name, full.name
            )
        })
    };
    // The packer cuts the meshes of each level into other pieces. A piece
    // that the full model does not have goes to another piece of its mesh.
    let host = |node: usize| {
        let name = &lower.nodes[node].name;
        full.node_index(name).or_else(|| {
            (full.meshes.iter().map(|mesh| mesh.node)).find(|&own| {
                whole_name(&full.nodes[own].name).eq_ignore_ascii_case(whole_name(name))
            })
        })
    };
    let mut places = Vec::with_capacity(lower.meshes.len());
    for mesh in &lower.meshes {
        let joints = match &mesh.skin {
            Some(skin) => {
                (skin.joints.iter().map(|joint| find(*joint))).collect::<Result<_, _>>()?
            }
            None => Vec::new(),
        };
        let node = match host(mesh.node) {
            Some(node) => node,
            None => find(mesh.node)?,
        };
        places.push((node, joints));
    }
    for (mesh, (node, joints)) in lower.meshes.iter_mut().zip(places) {
        mesh.node = node;
        if let Some(skin) = &mut mesh.skin {
            skin.joints = joints;
        }
    }
    lower.nodes.clone_from(&full.nodes);
    Ok(())
}

/// The old number of each mesh that is left, with the old numbers of its points.
type Kept = Vec<(usize, Vec<u32>)>;

/// Takes out the meshes without a visible triangle and the points that no
/// triangle uses. Returns the old numbers of each mesh that is left and of its
/// points, and the new places of the outfits.
fn compact(ir: &mut ModelIr, outfits: &[Range<usize>]) -> (Kept, Vec<Range<usize>>) {
    let seen: Vec<bool> = (ir.meshes.iter())
        .map(|mesh| mesh.indices.iter().any(|i| *i != mesh.indices[0]))
        .collect();
    let before = |at: usize| seen[..at].iter().filter(|seen| **seen).count();
    let places = (outfits.iter())
        .map(|at| before(at.start)..before(at.end))
        .collect();
    let mut left = seen.iter();
    ir.meshes.retain(|_| *left.next().unwrap_or(&true));
    let old = (seen.iter().enumerate()).filter_map(|(at, seen)| seen.then_some(at));
    let kept = old
        .zip(ir.meshes.iter_mut().map(dressing::drop_unused))
        .collect();
    (kept, places)
}
