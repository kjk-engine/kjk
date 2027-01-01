//! Clothes, hats and equipment on the character. `character_gen::wardrobe`
//! reads their files and `character_gen::dressing` puts them on the models.
//! This file knows which files a mod has, lets each garment follow the
//! sliders, and keeps the smaller models in step with the full one.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use asset_odyssey::model::ModelIr;
use bevy::log::warn;
use bevy::math::{Mat4, Vec3};
use character_gen::cloth::{WornGuide, worn_guides};
use character_gen::dressing::{self, Tuck, WornHat};
use character_gen::helper_joints::{self, HelperJoint};
use character_gen::soft_body::SoftBodyWeightBank;
use character_gen::wardrobe::{self, BodyFile, Hat, OutfitFile, OutfitInfo, Preset, SlotFile};
use kjk_game::viewer::{self, Placed};
use vfs::resolver::Resolver;

use super::bank::{Bank, BankSum, Changes, Side};
use super::file::{Gender, Outfit, Person};
use super::follow::Follow;
use super::look::CLOTH_COLORS;
use super::random::Random;
use super::shape::{Bound, bones_of, place_bones};
use super::{Creator, Rig, model};

/// The folder of a mod that holds the files of clothes.
const FOLDER: &str = "mpfb_gear";

/// How many outfits stay in memory after they were taken off.
const KEPT: usize = 8;

/// The slots for equipment, and the names that people read.
pub(crate) const SLOTS: [(&str, &str); 10] = [
    ("belt_left", "Left side of the belt"),
    ("belt_right", "Right side of the belt"),
    ("thigh_left", "Left thigh"),
    ("thigh_right", "Right thigh"),
    ("back", "Back"),
    ("chest", "Chest"),
    ("hand_left", "Left hand"),
    ("hand_right", "Right hand"),
    ("head", "Head"),
    ("face", "Face"),
];

/// Files that were read once. A file is read again when it has changed.
#[derive(Debug)]
struct Files<T> {
    known: Vec<(PathBuf, SystemTime, Arc<T>)>,
    most: usize,
}

impl<T> Files<T> {
    fn new(most: usize) -> Self {
        Self {
            known: Vec::new(),
            most,
        }
    }

    fn get(
        &mut self,
        path: &Path,
        read: impl FnOnce(&[u8]) -> Result<T, String>,
    ) -> Result<Arc<T>, String> {
        let failed = |why: String| format!("{} cannot be used, because {why}.", path.display());
        let changed = (std::fs::metadata(path).and_then(|m| m.modified()))
            .map_err(|e| failed(e.to_string()))?;
        if let Some(at) = self.known.iter().position(|(known, ..)| known == path) {
            // The file that was used last stands at the end.
            let entry = self.known.remove(at);
            if entry.1 == changed {
                let file = Arc::clone(&entry.2);
                self.known.push(entry);
                return Ok(file);
            }
        }
        let bytes = std::fs::read(path).map_err(|e| failed(e.to_string()))?;
        let file = Arc::new(read(&bytes).map_err(failed)?);
        if self.known.len() >= self.most {
            self.known.remove(0);
        }
        (self.known).push((path.to_path_buf(), changed, Arc::clone(&file)));
        Ok(file)
    }
}

/// An outfit's file and its movement for every slider.
#[derive(Debug)]
pub(super) struct Loaded {
    pub(super) file: OutfitFile,
    pub(super) bank: Bank,
    /// The points that swing softly with the body. None when the mod has no
    /// file for them.
    pub(super) soft: Option<SoftBodyWeightBank>,
}

/// The clothes of the mounted mods.
#[derive(Debug)]
pub(crate) struct Wardrobe {
    pub(crate) outfits: Vec<OutfitInfo>,
    pub(crate) hats: Vec<Arc<Hat>>,
    pub(crate) presets: Vec<Preset>,
    folders: Vec<PathBuf>,
    /// The files of the folders and when each was changed, as the lists above
    /// were made from them.
    seen: Vec<(PathBuf, SystemTime)>,
    bodies: Files<BodyFile>,
    slots: Files<SlotFile>,
    soft: Files<SoftBodyWeightBank>,
    loaded: Files<Loaded>,
}

impl Default for Wardrobe {
    fn default() -> Self {
        Self {
            outfits: Vec::new(),
            hats: Vec::new(),
            presets: Vec::new(),
            folders: Vec::new(),
            seen: Vec::new(),
            bodies: Files::new(2),
            slots: Files::new(2),
            soft: Files::new(2),
            loaded: Files::new(KEPT),
        }
    }
}

impl Wardrobe {
    /// Looks for clothes in the mods. Returns what is wrong with their files.
    pub(super) fn find(&mut self, mods: &[PathBuf]) -> Vec<String> {
        self.folders = mods.iter().map(|dir| dir.join(FOLDER)).collect();
        let mut files: Vec<(PathBuf, SystemTime)> = (self.folders.iter())
            .filter_map(|dir| std::fs::read_dir(dir).ok())
            .flat_map(|files| files.flatten())
            .filter_map(|file| Some((file.path(), file.metadata().ok()?.modified().ok()?)))
            .collect();
        files.sort();
        if files == self.seen {
            return Vec::new();
        }
        self.outfits.clear();
        self.hats.clear();
        self.presets.clear();
        let mut wrong = Vec::new();
        for (path, _) in &files {
            let text = || std::fs::read_to_string(path).map_err(|e| e.to_string());
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            let read = if name.ends_with(".kjkgear") {
                OutfitInfo::of_file(path).map(|info| self.outfits.extend(info))
            } else if name == "presets.json" {
                (text().and_then(|text| wardrobe::presets(&text)))
                    .map(|sets| self.presets.extend(sets))
            } else if name.ends_with(".json") && !name.starts_with("slots_") {
                (text().and_then(|text| Hat::from_text(&text)))
                    .map(|hat| self.hats.push(Arc::new(hat)))
            } else {
                Ok(())
            };
            if let Err(why) = read {
                wrong.push(format!("{} cannot be used, because {why}.", path.display()));
            }
        }
        self.outfits.sort_by(|a, b| a.name.cmp(&b.name));
        self.outfits.dedup_by(|a, b| a.name == b.name);
        self.seen = files;
        wrong
    }

    fn path(&self, name: &str) -> Result<PathBuf, String> {
        (self.folders.iter().map(|dir| dir.join(name)))
            .find(|path| path.is_file())
            .ok_or_else(|| format!("The file {FOLDER}/{name} was not found."))
    }

    pub(crate) fn outfit(&self, name: &str) -> Option<&OutfitInfo> {
        self.outfits.iter().find(|info| info.name == name)
    }

    pub(crate) fn hat(&self, name: &str) -> Option<&Arc<Hat>> {
        self.hats.iter().find(|hat| hat.name == name)
    }

    /// The file that ties the packed body of a gender to the hide lists.
    pub(super) fn body(&mut self, gender: Gender) -> Result<Arc<BodyFile>, String> {
        let path = self.path(&format!("body_{}.kjkgear", gender.label()))?;
        self.bodies.get(&path, BodyFile::from_bytes)
    }

    fn slots(&mut self, gender: Gender) -> Result<Arc<SlotFile>, String> {
        let path = self.path(&format!("slots_{}.json", gender.label()))?;
        self.slots.get(&path, |bytes| {
            SlotFile::from_text(std::str::from_utf8(bytes).map_err(|e| e.to_string())?)
        })
    }

    /// The points of a body that swing softly. None when the mod has no file
    /// for them, and the body then stays firm.
    pub(super) fn soft(&mut self, gender: Gender) -> Option<Arc<SoftBodyWeightBank>> {
        let path = self
            .path(&format!("soft_{}.kjkphys", gender.label()))
            .ok()?;
        self.soft.get(&path, SoftBodyWeightBank::from_bytes).ok()
    }

    pub(super) fn load(&mut self, name: &str, body: &BodyFile) -> Result<Arc<Loaded>, String> {
        let info =
            (self.outfit(name)).ok_or_else(|| format!("There are no clothes \"{name}\"."))?;
        let bank = self.path(&info.bank)?;
        let path = self.path(&format!("{name}.kjkgear"))?;
        let soft = self.path(&format!("{name}.kjkphys")).ok();
        self.loaded.get(&path, |bytes| {
            let bank = std::fs::read(&bank).map_err(|e| format!("{}: {e}", bank.display()))?;
            Ok(Loaded {
                file: OutfitFile::from_bytes(bytes, body)?,
                bank: Bank::from_bytes(&bank)?,
                soft: (soft.and_then(|path| std::fs::read(path).ok()))
                    .and_then(|bytes| SoftBodyWeightBank::from_bytes(&bytes).ok()),
            })
        })
    }

    /// Whether a hair style is one that was pressed to fit below a hat.
    pub(super) fn is_pressed(&self, style: &str) -> bool {
        (self.hats.iter()).any(|hat| hat.hair.values().chain(&hat.short).any(|s| s == style))
    }

    /// The memory of the loaded clothes, in bytes.
    fn bytes(&self) -> usize {
        (self.loaded.known.iter())
            .map(|(.., loaded)| loaded.bank.bytes())
            .sum()
    }
}

/// An outfit that follows the sliders with the channels of its own bank.
pub(super) struct Garment {
    loaded: Arc<Loaded>,
    sum: BankSum,
    weights: Vec<f32>,
    /// For each channel of its bank, the channel of the body's bank with the
    /// same name.
    channels: Vec<Option<usize>>,
    bound: Bound,
}

impl Garment {
    fn new(loaded: Arc<Loaded>, bank: &Bank, base: &Arc<ModelIr>) -> Result<Self, String> {
        let own = &loaded.bank;
        let name = &loaded.file.info.name;
        let bound = Bound::on(own, Side::Body, Arc::clone(base)).ok_or_else(|| {
            format!("The slider bank of the clothes {name} does not fit their model.")
        })?;
        let mut channels = vec![None; own.channel_list.len()];
        for (channel, &at) in &own.channels {
            channels[at] = bank.channels.get(channel).copied();
        }
        Ok(Self {
            sum: BankSum::new(own, Arc::default()),
            weights: vec![0.0; channels.len()],
            channels,
            bound,
            loaded,
        })
    }

    /// Moves the garment to the weights `body` of the body's bank.
    fn apply(&mut self, body: &[f32], all: bool, ir: &mut ModelIr) -> Vec<usize> {
        for (own, from) in self.weights.iter_mut().zip(&self.channels) {
            *own = from.map_or(0.0, |at| body[at]);
        }
        let bank = &self.loaded.bank;
        let mut changes = self.sum.set(bank, &self.weights);
        if all {
            changes = Changes::all(bank);
        }
        // The bones are the body's, and the body moves them.
        changes.nodes = false;
        self.bound.apply(bank, &self.sum, &changes, ir)
    }
}

/// The smaller model that is shown in the place of the full one.
struct Far {
    /// The full model as the sliders have it now.
    full: ModelIr,
    /// The smaller model as its file has it.
    base: Arc<ModelIr>,
    follow: Follow,
    /// The points that lie below cloth.
    tuck: Tuck,
    bones: Vec<Option<usize>>,
}

/// The points of a smaller body that its clothes and its underwear cover.
pub(super) fn tuck(side: Side, base: &ModelIr, outfits: &[(Arc<Loaded>, Range<usize>)]) -> Tuck {
    if side == Side::Head {
        return Tuck::default();
    }
    let worn: Vec<Range<usize>> = outfits.iter().map(|(_, at)| at.clone()).collect();
    Tuck::find(base, &worn)
}

/// The body or the head with everything on it that has a slider bank. The
/// banks know only the full models. A smaller model follows the full one,
/// which is then kept beside it.
pub(super) struct Shaped {
    pub(super) bound: Bound,
    clothes: Vec<Garment>,
    far: Option<Box<Far>>,
}

impl Shaped {
    /// Ties the bank to `shown`, a model as its file has it. `full` is the
    /// full model when `shown` is a smaller one, and `clothes` are the outfits
    /// whose meshes the full model has, with the places of their meshes in the
    /// shown one.
    pub(super) fn new(
        bank: &Bank,
        side: Side,
        shown: &ModelIr,
        full: Option<ModelIr>,
        outfits: &[(Arc<Loaded>, Range<usize>)],
    ) -> Result<Self, String> {
        let base = Arc::new(full.as_ref().unwrap_or(shown).clone());
        let bound = Bound::on(bank, side, Arc::clone(&base)).ok_or_else(|| {
            format!(
                "The slider bank {} does not fit the model {}.",
                bank.prefix, base.name
            )
        })?;
        let clothes = (outfits.iter())
            .map(|(loaded, _)| Garment::new(Arc::clone(loaded), bank, &base))
            .collect::<Result<_, _>>()?;
        let far = full.map(|full| {
            Box::new(Far {
                tuck: tuck(side, shown, outfits),
                follow: Follow::find(&base, shown),
                bones: bones_of(bank, side, shown),
                base: Arc::new(shown.clone()),
                full,
            })
        });
        Ok(Self {
            bound,
            clothes,
            far,
        })
    }

    /// Writes the present sum into `ir`, the shown model. `weights` are the
    /// weights of the body's bank. Returns the meshes of `ir` whose points
    /// changed.
    pub(super) fn apply(
        &mut self,
        bank: &Bank,
        (sum, weights): (&BankSum, &[f32]),
        changes: &Changes,
        all: bool,
        ir: &mut ModelIr,
    ) -> Vec<usize> {
        let Some(far) = &mut self.far else {
            let mut moved = self.bound.apply(bank, sum, changes, ir);
            for garment in &mut self.clothes {
                moved.extend(garment.apply(weights, all, ir));
            }
            return moved;
        };
        let mut moved = self.bound.apply(bank, sum, changes, &mut far.full);
        for garment in &mut self.clothes {
            moved.extend(garment.apply(weights, all, &mut far.full));
        }
        let moved = far.follow.apply(
            (&self.bound.base, &far.full),
            &far.base,
            ir,
            (!all).then_some(&moved),
        );
        far.tuck.apply(ir, &moved);
        if changes.nodes {
            place_bones(&far.bones, sum, &far.base, ir);
            if let (Some(now), Some(base)) = (&mut ir.face, &far.base.face) {
                now.file = Arc::new(sum.face_file(bank, &base.file));
            }
        }
        moved
    }

    /// The shown model as its file has it, with every triangle.
    pub(super) fn file(&self) -> &ModelIr {
        (self.far.as_ref()).map_or(&self.bound.base, |far| &far.base)
    }

    /// The memory of the unchanged models, in bytes.
    pub(super) fn bytes(&self) -> usize {
        let of = |ir: &ModelIr| -> usize {
            (ir.meshes.iter())
                .map(|mesh| mesh.positions.len() * 56 + mesh.indices.len() * 4)
                .sum()
        };
        of(&self.bound.base) + (self.far.as_ref()).map_or(0, |far| of(&far.base) + of(&far.full))
    }
}

/// An object on a slot.
pub(super) struct Gear {
    pub(super) slot: String,
    /// The place of its model after the place of the body, in the list of the
    /// scene's models.
    pub(super) after: usize,
    /// How it lies on the plane of the slot.
    lay: Mat4,
    /// The points of the slot on the shaped body at rest.
    points: Vec<Vec3>,
}

/// What the character wears, as it was put on.
#[derive(Default)]
pub(super) struct Dressed {
    /// The choice that was put on. It may name things that were not found.
    pub(super) asked: Outfit,
    /// Each outfit from the inside out, with the places of its meshes in the
    /// shown body.
    pub(super) outfits: Vec<(Arc<Loaded>, Range<usize>)>,
    /// The helper joints of the stiff plates, on the shown body.
    pub(super) joints: Vec<HelperJoint>,
    /// The guides of the loose cloth, until `cloth::Loose` takes them.
    pub(super) guides: Vec<WornGuide>,
    /// The file of the body that the hide lists count on.
    pub(super) body: Option<Arc<BodyFile>>,
    pub(super) hat: Option<(Arc<Hat>, WornHat)>,
    pub(super) slots: Option<Arc<SlotFile>>,
    pub(super) gear: Vec<Gear>,
    /// How many triangles of the body and of the clothes are hidden.
    pub(super) hidden: (usize, usize),
}

impl Dressed {
    /// How far the clothes lift an object on a slot, in metres.
    fn lift(&self, slot: &str) -> f32 {
        (self.outfits.iter())
            .filter_map(|(loaded, _)| loaded.file.info.lift.get(slot))
            .fold(0.0, |most, x| most.max(*x))
    }

    /// By how many degrees the clothes turn the upper arms outward.
    pub(super) fn arms_out(&self) -> f32 {
        (self.outfits.iter())
            .map(|(loaded, _)| loaded.file.info.arms_out)
            .fold(0.0, f32::max)
    }

    /// Writes the colours of the clothes into the shown body.
    pub(super) fn tint_body(&self, ir: &mut ModelIr) {
        for (loaded, at) in &self.outfits {
            let name = &loaded.file.info.name;
            let color = |part: &str| self.asked.tint(name, part);
            dressing::tint(ir, at.clone(), &loaded.file, color);
        }
    }

    /// Writes the colour of the hat into the shown head.
    pub(super) fn tint_hat(&self, ir: &mut ModelIr) {
        if let Some((hat, worn)) = &self.hat {
            let dye = (hat.tints.first())
                .and_then(|part| Some(part.dye(self.asked.tint(&hat.name, &part.name)?)));
            worn.tint(dye.unwrap_or([1.0; 3]), ir);
        }
    }

    /// Puts the hat where the sliders have the head now.
    pub(super) fn place_hat(&self, bank: &Bank, weights: &[f32], bones: bool, ir: &mut ModelIr) {
        if let Some((hat, worn)) = &self.hat {
            let weight = |name: &str| bank.channels.get(name).map_or(0.0, |&at| weights[at]);
            worn.place(hat.matrix(weight), bank.hook.unwrap_or([0.0; 3]), ir);
            if bones {
                worn.bind(ir);
            }
        }
    }

    /// Works out where the slots are on the body as the sliders have it.
    pub(super) fn shape_slots(&mut self, bank: &Bank, weights: &[f32]) {
        let Some(slots) = &self.slots else { return };
        let weight = |name: &str| bank.channels.get(name).map_or(0.0, |&at| weights[at]);
        for gear in &mut self.gear {
            if let Some(slot) = slots.slots.get(&gear.slot) {
                gear.points = slot.shaped(weight);
            }
        }
    }

    /// The bone that carries most of the slot of an object.
    pub(super) fn bone_of(&self, gear: &Gear) -> Option<&str> {
        let slots = self.slots.as_ref()?;
        let slot = slots.slots.get(&gear.slot)?;
        let mut sums = vec![0.0; slots.bones.len()];
        for (bones, weights) in slot.bones.iter().zip(&slot.weights) {
            for (bone, weight) in bones.iter().zip(weights) {
                sums[usize::from(*bone)] += *weight;
            }
        }
        let most = (0..sums.len()).max_by(|a, b| sums[*a].total_cmp(&sums[*b]))?;
        Some(&slots.bones[most])
    }

    /// The place of an object in the space of `bone`, which gives the matrix
    /// that takes a point of the body's meshes at rest to its place now.
    pub(super) fn place_of(&self, gear: &Gear, bone: impl Fn(&str) -> Mat4) -> Option<Mat4> {
        let slots = self.slots.as_ref()?;
        let slot = slots.slots.get(&gear.slot)?;
        let points = slot.posed(&gear.points, |at| bone(&slots.bones[at]));
        Some(slot.frame(&points, self.lift(&gear.slot))? * gear.lay)
    }
}

/// The model of an object for a slot. A lightsaber is shown without its
/// blade.
pub(super) fn gear_model(resolver: &Resolver, name: &str) -> Result<ModelIr, String> {
    let ir =
        viewer::model(resolver, name)?.ok_or_else(|| format!("The model {name} was not found."))?;
    let plain = ir.clone();
    Ok(kjk_game::weapons::kotor_blades(ir).map_or(plain, |(hilt, _)| hilt))
}

impl Creator {
    /// The character as the models show it. Clothes choose how the chest is
    /// held, and a hat presses the hair. The character's own values stay as
    /// they are, so they come back when the clothes are taken off.
    pub(super) fn shown(&self) -> Cow<'_, Person> {
        let person = self.person();
        let Some(outfit) = &person.outfit else {
            return Cow::Borrowed(person);
        };
        let fit = self.set_fit().filter(|fit| *fit != person.look.fit);
        let style = &person.look.hair;
        let hair = (self.wardrobe.hat(&outfit.hat))
            .map(|hat| hat.hair_below(style).unwrap_or(""))
            .filter(|pressed| pressed != style);
        if fit.is_none() && hair.is_none() {
            return Cow::Borrowed(person);
        }
        let mut shown = person.clone();
        if let Some(fit) = fit {
            fit.clone_into(&mut shown.look.fit);
        }
        if let Some(hair) = hair {
            hair.clone_into(&mut shown.look.hair);
        }
        Cow::Owned(shown)
    }

    /// How the clothes hold the chest. None when the character can choose.
    pub(crate) fn set_fit(&self) -> Option<&str> {
        let worn = self.person().outfit.as_ref()?.worn();
        wardrobe::chest_fit(&self.wardrobe.outfits, &worn)
    }

    /// The outfits of the gender that is shown.
    pub(crate) fn outfits(&self) -> impl Iterator<Item = &OutfitInfo> {
        let gender = self.gender().label();
        (self.wardrobe.outfits.iter()).filter(move |info| info.gender == gender)
    }

    pub(crate) fn hats(&self) -> impl Iterator<Item = &Arc<Hat>> {
        let gender = self.gender().label();
        (self.wardrobe.hats.iter()).filter(move |hat| hat.gender == gender)
    }

    /// The full sets of clothes of the gender that is shown.
    pub(crate) fn sets(&self) -> impl Iterator<Item = &Preset> {
        let gender = self.gender().label();
        (self.wardrobe.presets.iter()).filter(move |set| set.gender == gender)
    }

    /// Puts an outfit on. Returns the outfits that had to come off, because
    /// they cannot be worn with it.
    pub(crate) fn put_on(&mut self, name: &str) -> Vec<String> {
        let mut outfit = self.person().outfit.clone().unwrap_or_else(Outfit::default);
        let (worn, gone) = wardrobe::put_on(&self.wardrobe.outfits, &outfit.worn(), name);
        outfit.set_worn(worn);
        self.person_mut().set_outfit(outfit);
        gone
    }

    /// Takes an outfit or a hat off.
    pub(crate) fn take_off(&mut self, name: &str) {
        let mut outfit = self.person().outfit.clone().unwrap_or_else(Outfit::default);
        let worn = outfit.worn().into_iter().filter(|worn| worn != name);
        let worn = worn.collect();
        outfit.set_worn(worn);
        if outfit.hat == name {
            outfit.hat.clear();
        }
        self.person_mut().set_outfit(outfit);
    }

    /// Puts on a full set of clothes in the place of all others.
    pub(crate) fn wear_set(&mut self, set: &Preset) {
        let mut outfit = Outfit {
            hat: set.hat.clone(),
            equipment: set.equipment.clone(),
            settings: (self.person().outfit.as_ref())
                .map(|outfit| outfit.settings.clone())
                .unwrap_or_else(serde_json::Map::new),
            ..Outfit::default()
        };
        let mut worn = Vec::new();
        for name in &set.outfits {
            (worn, _) = wardrobe::put_on(&self.wardrobe.outfits, &worn, name);
        }
        outfit.set_worn(worn);
        for (thing, parts) in &set.tints {
            for (part, color) in parts {
                if let Some(color) = wardrobe::hex(color) {
                    outfit.set_tint(thing, part, Some(color));
                }
            }
        }
        self.person_mut().set_outfit(outfit);
    }

    /// What the character wears, in one line.
    pub(crate) fn worn_text(&self) -> String {
        let outfit = self.person().outfit.clone().unwrap_or_else(Outfit::default);
        let mut things = outfit.worn();
        if !outfit.hat.is_empty() {
            things.push(outfit.hat.clone());
        }
        things.extend(
            outfit
                .equipment
                .iter()
                .map(|(slot, name)| format!("{slot}:{name}")),
        );
        if things.is_empty() {
            "nothing".into()
        } else {
            things.join(" ")
        }
    }

    /// What there is to wear, what is worn, and how many triangles are
    /// hidden.
    pub(super) fn clothes_text(&self) -> String {
        let clothes: Vec<String> = (self.outfits())
            .map(|info| {
                let parts: Vec<&str> = info.tints.iter().map(|t| t.name.as_str()).collect();
                format!("{} ({})", info.name, parts.join(", "))
            })
            .collect();
        let hats: Vec<&str> = self.hats().map(|hat| hat.name.as_str()).collect();
        let sets: Vec<&str> = self.sets().map(|set| set.name.as_str()).collect();
        let (skin, cloth) = self.rig.as_ref().map_or((0, 0), |rig| rig.dressed.hidden);
        let checked = match self.check.found.as_str() {
            "" => String::new(),
            found => format!("; the last check found: {found}"),
        };
        format!(
            "worn: {}; clothes: {}; hats: {}; full outfits: {}; {skin} triangles of the body and \
             {cloth} triangles of clothes are hidden; {} points swing softly{checked}",
            self.worn_text(),
            clothes.join(" "),
            hats.join(" "),
            sets.join(" "),
            self.rig.as_ref().map_or(0, |rig| rig.swing.points())
        )
    }

    /// Dresses the character by chance. The same number always gives the same
    /// clothes. The equipment stays.
    pub(super) fn random_outfit(&mut self, seed: u64) -> Result<(), String> {
        let mut random = Random::new(seed ^ 0x0063_6c6f_7468_6573);
        let all: Vec<OutfitInfo> = self.outfits().cloned().collect();
        let names: Vec<String> = all.iter().map(|info| info.name.clone()).collect();
        if names.is_empty() {
            return Err("There are no clothes for this body.".into());
        }
        // Outfits are tried in a random order. One that would push off the
        // others stays in the closet.
        let mut left = names;
        let mut worn: Vec<String> = Vec::new();
        while !left.is_empty() {
            let name = left.remove(random.number(left.len() as u64) as usize);
            let (now, gone) = wardrobe::put_on(&all, &worn, &name);
            if gone.is_empty() {
                worn = now;
            }
        }
        let hats: Vec<Arc<Hat>> = self.hats().cloned().collect();
        let hat = (random.share() < 0.4 && !hats.is_empty())
            .then(|| Arc::clone(&hats[random.number(hats.len() as u64) as usize]));
        let old = self.person().outfit.clone().unwrap_or_else(Outfit::default);
        let mut outfit = Outfit {
            hat: hat.as_ref().map_or(String::new(), |hat| hat.name.clone()),
            equipment: old.equipment,
            settings: old.settings,
            ..Outfit::default()
        };
        let parts = (all.iter().filter(|info| worn.contains(&info.name)))
            .map(|info| (&info.name, &info.tints))
            .chain(hat.iter().map(|hat| (&hat.name, &hat.tints)));
        for (thing, tints) in parts {
            for part in tints {
                // Half of the parts keep the colour of their picture.
                let own = random.share() < 0.5;
                let at = random.number(CLOTH_COLORS.len() as u64) as usize;
                let color = CLOTH_COLORS[at].value;
                if !own && part.suits(color) {
                    outfit.set_tint(thing, &part.name, Some(color));
                }
            }
        }
        outfit.set_worn(worn);
        self.person_mut().set_outfit(outfit);
        Ok(())
    }

    /// Whether the character wears other things than the loaded models.
    pub(super) fn needs_other_clothes(&self) -> bool {
        let Some(rig) = &self.rig else { return false };
        match &self.person().outfit {
            Some(outfit) => !outfit.same_things(&rig.dressed.asked),
            None => !rig.dressed.asked.same_things(&Outfit::default()),
        }
    }

    /// Whether the clothes have other colours than the picture.
    pub(super) fn needs_other_tints(&self) -> bool {
        let Some(rig) = &self.rig else { return false };
        let none = BTreeMap::new();
        let wanted = (self.person().outfit.as_ref()).map_or(&none, |outfit| &outfit.tints);
        *wanted != rig.dressed.asked.tints
    }

    /// Puts the outfits of `asked` on `shown`, the body as its file has it,
    /// and on `full`, the full model when `shown` is a smaller one. Clothes
    /// that cannot be used are left out and reported.
    pub(super) fn put_outfits(
        &mut self,
        resolver: &Resolver,
        gender: Gender,
        asked: &Outfit,
        shown: &mut ModelIr,
        mut full: Option<&mut ModelIr>,
    ) -> Dressed {
        let mut dressed = Dressed {
            asked: asked.clone(),
            ..Dressed::default()
        };
        let worn = asked.worn();
        if worn.is_empty() {
            return dressed;
        }
        let body = match self.wardrobe.body(gender) {
            Ok(body) => body,
            Err(why) => {
                self.problem = Some(why);
                return dressed;
            }
        };
        let level = dressing::level_of(&shown.name).1;
        for name in &worn {
            let mut put = || -> Result<_, String> {
                let loaded = self.wardrobe.load(name, &body)?;
                let model = |level: usize| -> Result<ModelIr, String> {
                    let name = format!("{}{}", loaded.file.info.model, model::LEVELS[level]);
                    viewer::model(resolver, &name)?
                        .ok_or_else(|| format!("The model {name} was not found."))
                };
                // Both models are read before either body changes.
                let (own, far) = (model(level)?, full.is_some().then(|| model(0)).transpose()?);
                let heads = &loaded.file.info.joints;
                let (at, joints) = helper_joints::add_outfit(shown, &own, heads)?;
                if let (Some(full), Some(far)) = (&mut full, &far) {
                    helper_joints::add_outfit(full, far, heads)?;
                }
                // The guides know the full model of the clothes.
                let whole = far.as_ref().unwrap_or(&own);
                let guides = worn_guides(shown, &[(&loaded.file, whole, at.clone())]);
                Ok(((loaded, at), joints, guides))
            };
            match put() {
                Ok((outfit, joints, guides)) => {
                    dressed.outfits.push(outfit);
                    dressed.joints.extend(joints);
                    match guides {
                        Ok(guides) => dressed.guides.extend(guides),
                        Err(why) => self.problem = Some(why),
                    }
                }
                Err(why) => self.problem = Some(why),
            }
        }
        dressed.body = Some(body);
        dressed
    }

    /// Takes the triangles that the clothes hide out of the shown body.
    pub(super) fn hide_covered(&mut self, dressed: &mut Dressed, ir: &mut ModelIr) {
        let Some(body) = &dressed.body else { return };
        let level = dressing::level_of(&ir.name).1;
        let worn: Vec<_> = (dressed.outfits.iter())
            .map(|(loaded, at)| (&loaded.file, at.clone()))
            .collect();
        match dressing::hide(ir, level, body, &worn) {
            Ok(cut) => {
                dressed.hidden = (cut.skin, cut.clothes);
                for note in cut.notes {
                    warn!(target: "studio", "{note}");
                    self.problem = Some(note);
                }
            }
            Err(why) => self.problem = Some(why),
        }
    }

    /// Puts the hat on the shown head.
    pub(super) fn put_hat(&mut self, resolver: &Resolver, dressed: &mut Dressed, ir: &mut ModelIr) {
        let name = &dressed.asked.hat;
        if name.is_empty() {
            return;
        }
        let Some(hat) = self.wardrobe.hat(name).cloned() else {
            self.problem = Some(format!("There is no hat \"{name}\"."));
            return;
        };
        let worn = viewer::model(resolver, &hat.model)
            .and_then(|m| m.ok_or_else(|| format!("The model {} was not found.", hat.model)))
            .and_then(|own| dressing::add_hat(ir, &hat, &own));
        match worn {
            Ok(worn) => dressed.hat = Some((hat, worn)),
            Err(why) => self.problem = Some(why),
        }
    }

    /// Adds the equipment to the scene's new models. `body` is the place of
    /// the body among them.
    pub(super) fn put_equipment(
        &mut self,
        resolver: &Resolver,
        gender: Gender,
        dressed: &mut Dressed,
        models: &mut Vec<Placed>,
        body: usize,
    ) {
        if dressed.asked.equipment.is_empty() {
            return;
        }
        match self.wardrobe.slots(gender) {
            Ok(slots) => dressed.slots = Some(slots),
            Err(why) => {
                self.problem = Some(why);
                return;
            }
        }
        for (slot, name) in &dressed.asked.equipment {
            let made = gear_model(resolver, name).and_then(|ir| {
                let lay = dressing::laid(dressing::points(&ir), dressing::hang(slot))
                    .ok_or_else(|| format!("The model {name} is empty."))?;
                Ok((ir, lay))
            });
            match made {
                Ok((ir, lay)) => {
                    dressed.gear.push(Gear {
                        slot: slot.clone(),
                        after: models.len() - body,
                        lay,
                        points: Vec::new(),
                    });
                    models.push(Placed::at(ir, models[body].offset));
                }
                Err(why) => self.problem = Some(why),
            }
        }
    }

    /// The lines that `memory` has for clothes.
    pub(super) fn clothes_bytes(&self, rig: &Rig) -> usize {
        let sums: usize = (rig.body.iter())
            .flat_map(|body| &body.clothes)
            .map(|garment| garment.sum.bytes())
            .sum();
        self.wardrobe.bytes() + sums
    }
}
