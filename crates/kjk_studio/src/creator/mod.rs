//! The character creator: a head and a body that change live with sliders,
//! mixed faces, a skin recipe, hair and makeup.
//!
//! `file::Person` holds everything that makes a character. The panel, the
//! commands, files and undo change only that. `Creator` compares it with what
//! the picture shows, once a frame, and changes what differs. The bank
//! (`mpfb_morphs/<prefix>.mpfbm`, version 2) says which sliders there are.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Instant, SystemTime};

use asset_odyssey::face::FaceFile;
use asset_odyssey::model::{MeshIr, ModelIr};
use asset_odyssey::texture::{TextureFacts, TextureIr};
use bevy::prelude::*;
use character_gen::{bank, follow, helper_joints, regions, shape};
use kjk_game::material_maps::companion_key;
use kjk_game::viewer::Placed;
use vfs::resolver::Resolver;

mod bake;
mod check;
mod closet;
mod cloth;
mod clothes;
mod commands;
mod file;
mod glb;
mod hair;
mod history;
mod live;
mod look;
mod model;
mod panel;
mod pictures;
mod portrait;
#[cfg(feature = "probes")]
pub mod probes;
mod random;
mod repro;
mod skin;
mod swing;
mod tiles;
mod view;
mod widgets;
mod worker;

use bank::{Bank, BankSum, Changes, Side, Slider};
use check::Check;
pub(crate) use check::check_clothes;
pub(crate) use cloth::{draw_guide, move_cloth};
use clothes::{Dressed, Shaped, Wardrobe};
pub(crate) use commands::{command, is_command};
use file::KeyValue;
pub(crate) use file::{Gender, Person, good_id};
use hair::{Style, StyleInfo, StyleKind, Worn};
use history::History;
use live::Parts;
pub(crate) use live::{apply_live, hold_equipment};
use look::Library;
pub(crate) use panel::panel;
use regions::{REGIONS, Regions};
pub(crate) use repro::{KEYS as REPRO_KEYS, Words as ReproWords};
use skin::QUICK_SIZE;
use swing::Swing;
use view::CAMERAS;
use worker::{Job, Which, Worker};

/// How far the sliders go when "Beyond natural" is on.
const BEYOND: f32 = 1.5;

/// How many faces can be mixed.
const MOST_FACES: usize = 4;

/// How long the character must rest before the skin is mixed at full size.
const REST: std::time::Duration = std::time::Duration::from_millis(200);

/// The loaded head and body, tied to their slider bank.
struct Rig {
    bank: Arc<Bank>,
    sum: BankSum,
    regions: Arc<Regions>,
    weights: Vec<f32>,
    body: Option<Shaped>,
    head: Shaped,
    /// The hair and the beard that are worn.
    styles: Vec<(Arc<Style>, Worn)>,
    dressed: Dressed,
    /// The parts of the skin and of the clothes that swing softly.
    swing: Swing,
    /// The skirts, capes and wide sleeves of the clothes. None when the
    /// clothes have no loose cloth.
    loose: Option<cloth::Loose>,
    /// The models' places in the scene, and what stands there. They are
    /// found again after each spawn.
    parts: Option<Parts>,
}

/// What the textures of one gender's head and body show. The textures stay
/// when the character is spawned again.
#[derive(Clone)]
struct Drawn {
    look: file::Look,
    /// The keys of the body's skin.
    body: file::Keys,
    skin: Skin,
    /// The pictures of the skin that are shown at the quick size, in the
    /// order of `WHICH`.
    quick: [bool; 3],
}

impl Drawn {
    /// The textures as their files have them.
    fn plain(gender: Gender) -> Self {
        Self {
            look: file::Look::plain(gender),
            body: file::Keys::new(),
            skin: Skin::default(),
            quick: [false; 3],
        }
    }
}

/// A skin recipe, and the hair style and the beard that it is painted for.
#[derive(Debug, Clone, PartialEq, Default)]
struct Skin {
    recipe: skin::Recipe,
    scalp: String,
    stubble: String,
}

/// The skin mix that the worker makes now.
struct Asked {
    gender: Gender,
    skin: Skin,
    full: bool,
}

/// How long the last changes took.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Times {
    pub(crate) shape_ms: f32,
    pub(crate) shape_channels: usize,
    pub(crate) shape_meshes: usize,
    /// The last time that the models were dressed.
    pub(crate) clothes_ms: f32,
    pub(crate) skin_quick_ms: f32,
    pub(crate) skin_full_ms: f32,
    /// The memory of the skin's base pictures and masks, in bytes.
    pub(crate) skin_bytes: usize,
}

pub(crate) struct Creator {
    /// The woman and the man. Each keeps its own values when the other is
    /// shown.
    people: [Person; 2],
    histories: [History; 2],
    gender: Gender,
    rig: Option<Rig>,
    /// The character whose shape the models have.
    shaped: Person,
    drawn: [Drawn; 2],
    asked: Option<Asked>,
    /// When the character was last changed.
    changed: Instant,
    /// A slider or a colour is being dragged.
    pub(crate) holding: bool,
    /// Bones moved since the speech preview found them.
    stale_speech: bool,
    banks: BTreeMap<PathBuf, (SystemTime, Arc<Bank>)>,
    worn_styles: BTreeMap<(PathBuf, usize), (SystemTime, Arc<Style>)>,
    /// The hair styles and pictures that can be chosen.
    pub(crate) styles: Vec<StyleInfo>,
    /// The hair styles that are pressed to fit below a hat. The hat chooses
    /// them.
    pressed: Vec<StyleInfo>,
    pub(crate) wardrobe: Wardrobe,
    pub(crate) check: Check,
    pub(crate) library: Library,
    mods: Vec<PathBuf>,
    worker: Option<Worker>,
    pub(crate) times: Times,
    /// What went wrong last. The panel shows it.
    pub(crate) problem: Option<String>,
    /// The problem that Studio's messages already have.
    said: Option<String>,
    /// Lets each slider go to 1.5 times its range.
    pub(crate) beyond: bool,
    pub(crate) locked: BTreeSet<String>,
    pub(crate) panel: panel::Panel,
    /// The keys that the textures' files have, by the part of the look.
    file_keys: BTreeMap<&'static str, TextureFacts>,
    portraits: portrait::KeptMixer,
    /// The game's and the mods' files, for the portraits and the bake.
    resolver: Option<Resolver>,
    /// Where the eyes and the mouth are, for the cameras.
    marks: Option<view::Marks>,
    /// Where the head's bone is in the scene, in the game's space.
    head_now: Option<bevy::math::Affine3A>,
    /// The place of the head that the camera stays on.
    aim: Option<view::Aim>,
    bake: Option<bake::Running>,
    /// What the last bake said.
    baked: Option<Result<bake::Report, String>>,
    cloth: cloth::Control,
}

impl Default for Creator {
    fn default() -> Self {
        let people = [Gender::Female, Gender::Male].map(Person::new);
        Self {
            histories: [0, 1].map(|at: usize| History::new(people[at].clone())),
            people,
            gender: Gender::Female,
            rig: None,
            shaped: Person::default(),
            drawn: [Gender::Female, Gender::Male].map(Drawn::plain),
            asked: None,
            changed: Instant::now(),
            holding: false,
            stale_speech: false,
            banks: BTreeMap::new(),
            worn_styles: BTreeMap::new(),
            styles: Vec::new(),
            pressed: Vec::new(),
            wardrobe: Wardrobe::default(),
            check: Check::default(),
            library: Library::default(),
            mods: Vec::new(),
            worker: None,
            times: Times::default(),
            problem: None,
            said: None,
            beyond: false,
            locked: BTreeSet::new(),
            panel: panel::Panel::default(),
            file_keys: BTreeMap::new(),
            portraits: portrait::KeptMixer::default(),
            resolver: None,
            marks: None,
            head_now: None,
            aim: None,
            bake: None,
            baked: None,
            cloth: cloth::Control::default(),
        }
    }
}

impl Creator {
    /// Whether the loaded character has a version 2 bank. The old panel for
    /// version 1 banks is shown otherwise.
    pub(crate) fn is_active(&self) -> bool {
        self.rig.is_some()
    }

    pub(crate) fn bank(&self) -> Option<&Arc<Bank>> {
        self.rig.as_ref().map(|rig| &rig.bank)
    }

    pub(crate) fn gender(&self) -> Gender {
        self.gender
    }

    pub(crate) fn person(&self) -> &Person {
        &self.people[self.gender as usize]
    }

    pub(crate) fn person_mut(&mut self) -> &mut Person {
        &mut self.people[self.gender as usize]
    }

    /// Puts a whole character in the place of the one that is edited. The
    /// caller loads the other body when the gender changes.
    pub(crate) fn set_person(&mut self, person: Person) {
        self.gender = person.gender;
        *self.person_mut() = person;
    }

    /// The lowest and the highest value that a slider may have now.
    pub(crate) fn range(&self, slider: &Slider) -> (f32, f32) {
        let reach = if self.beyond { BEYOND } else { 1.0 };
        let rest = slider.default;
        (
            rest + (slider.min - rest) * reach,
            rest + (slider.max - rest) * reach,
        )
    }

    /// `value`, held inside the range of a slider.
    pub(crate) fn within(&self, slider: &Slider, value: f32) -> f32 {
        let (low, high) = self.range(slider);
        value.clamp(low, high)
    }

    /// Lets the sliders go to 1.5 times their range, or brings the ones that
    /// went further back into it.
    pub(crate) fn set_beyond(&mut self, on: bool) {
        self.beyond = on;
        let Some(bank) = self.bank().cloned() else {
            return;
        };
        for slider in &bank.sliders {
            let Some(value) = self.person().sliders.get(&slider.id).copied() else {
                continue;
            };
            let held = self.within(slider, value);
            if held != value {
                self.person_mut()
                    .set_slider(&slider.id, held, slider.default);
            }
        }
    }

    /// The regions that can have faces of their own.
    fn regions(&self) -> &'static [&'static str] {
        match &self.rig {
            Some(rig) if !rig.regions.is_empty() => &REGIONS,
            _ => &[],
        }
    }

    /// The value of a material key that the file of a part's texture has.
    fn file_key(&self, part: &str, key: &str) -> Option<KeyValue> {
        let own = (self.file_keys.get(part)).and_then(|facts| look::own_key(facts, key));
        own.or_else(|| {
            let known = look::SKIN_KEYS.iter().filter(|_| part == "skin");
            known
                .into_iter()
                .find(|(name, _)| *name == key)
                .map(|(_, value)| *value)
        })
    }

    /// The face file of the head without sliders. Every character of a gender
    /// has the same controls.
    fn face_file(&self) -> Option<Arc<FaceFile>> {
        let face = self.rig.as_ref()?.head.bound.base.face.as_ref()?;
        Some(Arc::clone(&face.file))
    }

    pub(crate) fn history(&self) -> &History {
        &self.histories[self.gender as usize]
    }

    pub(crate) fn undo(&mut self) -> bool {
        let at = self.gender as usize;
        self.histories[at].undo(&mut self.people[at])
    }

    pub(crate) fn redo(&mut self) -> bool {
        let at = self.gender as usize;
        self.histories[at].redo(&mut self.people[at])
    }

    /// The mod folder that holds the bank, where characters are saved.
    pub(crate) fn mod_dir(&self) -> Option<&Path> {
        self.mods
            .iter()
            .find(|dir| dir.join("mpfb_morphs").is_dir())
            .or_else(|| self.mods.first())
            .map(PathBuf::as_path)
    }

    /// Whether the picture does not show the character as it is yet.
    pub(crate) fn is_busy(&self) -> bool {
        let (person, drawn) = (self.person(), &self.drawn[self.gender as usize]);
        self.bake.is_some()
            || self.rig.is_some()
                && (!self.shown().same_shape(&self.shaped)
                    || drawn.look != person.look
                    || drawn.body != self.body_keys()
                    || self.needs_other_hair()
                    || self.needs_other_clothes()
                    || self.needs_other_tints()
                    || drawn.quick != [false; 3]
                    || drawn.skin != self.wanted_skin())
    }

    /// The keys of the body beside the face that is shown now. The body takes
    /// a new tone in the same frame as the face, whose pictures are mixed on
    /// another thread.
    fn body_keys(&self) -> file::Keys {
        let shown = &self.drawn[self.gender as usize].skin.recipe;
        self.person().body_keys_in(shown.tone)
    }

    fn wanted_skin(&self) -> Skin {
        let person = self.person();
        let painted = |kind: StyleKind| {
            if person.skin.layers.contains_key(file::paint_of(kind)) {
                person.look.style(kind).clone()
            } else {
                String::new()
            }
        };
        Skin {
            recipe: person.skin.clone(),
            scalp: painted(StyleKind::Hair),
            stubble: painted(StyleKind::Beard),
        }
    }

    /// The memory that the creator's numbers and pictures take, by name.
    pub(crate) fn memory(&self) -> Vec<(&'static str, usize)> {
        let Some(rig) = &self.rig else {
            return Vec::new();
        };
        vec![
            ("slider bank", rig.bank.bytes()),
            ("slider sums", rig.sum.bytes()),
            (
                "unchanged models",
                rig.head.bytes() + rig.body.as_ref().map_or(0, Shaped::bytes),
            ),
            ("clothes", self.clothes_bytes(rig)),
            (
                "hair",
                rig.styles.iter().map(|(style, _)| style.bytes()).sum(),
            ),
            ("skin pictures and masks", self.times.skin_bytes),
        ]
    }

    /// The version 2 bank `prefix` of the mounted mods.
    fn find_bank(&mut self, prefix: &str) -> Option<Arc<Bank>> {
        for dir in &self.mods {
            let path = dir.join("mpfb_morphs").join(format!("{prefix}.mpfbm"));
            let Ok(changed) = std::fs::metadata(&path).and_then(|m| m.modified()) else {
                continue;
            };
            if let Some((known, bank)) = self.banks.get(&path)
                && *known == changed
            {
                return (bank.version >= 2).then(|| Arc::clone(bank));
            }
            let start = Instant::now();
            let read = std::fs::read(&path).map_err(|e| e.to_string());
            match read.and_then(|bytes| Bank::from_bytes(&bytes)) {
                Ok(bank) => {
                    let bank = Arc::new(bank);
                    info!(
                        target: "studio",
                        "read slider bank {} (version {}, {} sliders, {} channels) in {:.0} ms",
                        path.display(),
                        bank.version,
                        bank.sliders.len(),
                        bank.channel_list.len(),
                        start.elapsed().as_secs_f32() * 1000.0
                    );
                    self.banks.insert(path, (changed, Arc::clone(&bank)));
                    return (bank.version >= 2).then_some(bank);
                }
                Err(why) => {
                    self.problem = Some(format!("{}: {why}", path.display()));
                    return None;
                }
            }
        }
        None
    }

    /// A hair style at one of its two levels of detail.
    fn style(&mut self, id: &str, level: usize) -> Option<Arc<Style>> {
        let known = self.styles.iter().chain(&self.pressed);
        let path = &{ known }.find(|style| style.id == id)?.path;
        let changed = std::fs::metadata(path).and_then(|m| m.modified()).ok()?;
        if let Some((known, style)) = self.worn_styles.get(&(path.clone(), level))
            && *known == changed
        {
            return Some(Arc::clone(style));
        }
        match Style::read_level(path, level) {
            Ok(style) => {
                let style = Arc::new(style);
                (self.worn_styles).insert((path.clone(), level), (changed, Arc::clone(&style)));
                Some(style)
            }
            Err(why) => {
                self.problem = Some(why);
                None
            }
        }
    }

    /// Takes over a body and its head that were just loaded from their files:
    /// finds their bank, gives them the character's shape, and puts on the
    /// hair and the clothes. Equipment is added as models of its own. It does
    /// nothing to a character without a version 2 bank.
    pub(crate) fn dress(
        &mut self,
        resolver: &Resolver,
        mods: &[PathBuf],
        models: &mut Vec<Placed>,
        body: usize,
        head: Option<usize>,
    ) {
        self.rig = None;
        self.mods = mods.to_vec();
        for wrong in self.wardrobe.find(mods) {
            warn!(target: "studio", "{wrong}");
            self.problem = Some(wrong);
        }
        (self.pressed, self.styles) = (mods.iter())
            .flat_map(|dir| hair::styles(dir))
            .partition(|style| self.wardrobe.is_pressed(&style.id));
        self.library = Library::find(mods);
        let Some(head) = head else { return };
        let gender = [Gender::Female, Gender::Male].into_iter().find(|gender| {
            let start = format!("{}_", gender.prefix());
            (models[head].ir.meshes.iter())
                .chain(&models[body].ir.meshes)
                .any(|mesh| mesh.texture.as_ref().is_some_and(|t| t.starts_with(&start)))
        });
        let Some(gender) = gender else { return };
        let Some(bank) = self.find_bank(gender.prefix()) else {
            return;
        };
        self.gender = gender;
        let asked = self
            .person()
            .outfit
            .clone()
            .unwrap_or_else(file::Outfit::default);
        let start = Instant::now();
        let made = self.rig_of(resolver, (gender, bank), &asked, models, (body, head));
        self.times.clothes_ms = start.elapsed().as_secs_f32() * 1000.0;
        match made {
            Ok(rig) => self.rig = Some(rig),
            Err(why) => self.problem = Some(why),
        }
    }

    /// Dresses the two models and ties them to their bank.
    fn rig_of(
        &mut self,
        resolver: &Resolver,
        (gender, bank): (Gender, Arc<Bank>),
        asked: &file::Outfit,
        models: &mut Vec<Placed>,
        (body, head): (usize, usize),
    ) -> Result<Rig, String> {
        // The bank knows the full models. A smaller one follows its full one.
        let full = |ir: &ModelIr| -> Result<Option<ModelIr>, String> {
            let (name, level) = character_gen::dressing::level_of(&ir.name);
            if level == 0 {
                return Ok(None);
            }
            let full = kjk_game::viewer::model(resolver, name)?;
            full.map(Some)
                .ok_or_else(|| format!("The full model {name} was not found."))
        };
        let mut full_body = full(&models[body].ir)?;
        let full_head = full(&models[head].ir)?;
        for ir in std::iter::once(&mut models[body].ir).chain(&mut full_body) {
            take_bare(ir);
        }
        let ir = &mut models[body].ir;
        let mut dressed = self.put_outfits(resolver, gender, asked, ir, full_body.as_mut());
        let loose = cloth::Loose::of(ir, &mut dressed).unwrap_or_else(|why| {
            self.problem = Some(why);
            None
        });
        let on_body = Shaped::new(&bank, Side::Body, ir, full_body, &dressed.outfits);
        let far_head = full_head.is_some();
        // Only for the film of the reel: a head of its own keeps its shape, and the plain
        // head of the mod stands in for it.
        let mut stand_in = None;
        let on_head = match Shaped::new(&bank, Side::Head, &models[head].ir, full_head, &[]) {
            Ok(on_head) => on_head,
            Err(_) => {
                let name = ["std_head_f", "std_head_m"][usize::from(gender == Gender::Male)];
                let plain = kjk_game::viewer::model(resolver, name)?.ok_or("no plain head")?;
                let on_head = Shaped::new(&bank, Side::Head, &plain, None, &[])?;
                stand_in = Some(plain);
                on_head
            }
        };
        let regions = Arc::new(Regions::new(&bank, &on_head.bound));
        let person = self.shown().into_owned();
        let mut rig = Rig {
            sum: BankSum::new(&bank, Arc::clone(&regions)),
            regions,
            weights: Vec::new(),
            // A body that the bank does not fit keeps its shape, and the head
            // still follows the sliders.
            body: (on_body.map_err(|why| self.problem = Some(why))).ok(),
            head: on_head,
            styles: Vec::new(),
            dressed: Dressed::default(),
            swing: Swing::default(),
            loose,
            parts: None,
            bank,
        };
        rig.weigh(&person);
        rig.sum.set(&rig.bank, &rig.weights);
        let all = Changes::all(&rig.bank);
        let sum = (&rig.sum, rig.weights.as_slice());
        let ir = stand_in.as_mut().unwrap_or(&mut models[head].ir);
        rig.head.apply(&rig.bank, sum, &all, true, ir);
        if let Some(on_body) = &mut rig.body {
            on_body.apply(&rig.bank, sum, &all, true, &mut models[body].ir);
        }
        helper_joints::settle(&mut models[body].ir, &mut dressed.joints);
        if let Some(loose) = &mut rig.loose {
            loose.shape(&rig.bank, &rig.weights, &models[body].ir);
        }
        self.hide_covered(&mut dressed, &mut models[body].ir);
        dressed.tint_body(&mut models[body].ir);
        for kind in StyleKind::ALL {
            let Some(style) = self.style(person.look.style(kind), usize::from(far_head)) else {
                continue;
            };
            let points = hair::fitted(&style, &rig.bank, &rig.sum, &rig.head.bound);
            let worn = hair::wear(&mut models[head].ir, &style, &points, &style.texture);
            rig.styles.push((style, worn));
        }
        self.put_hat(resolver, &mut dressed, &mut models[head].ir);
        dressed.place_hat(&rig.bank, &rig.weights, false, &mut models[head].ir);
        dressed.tint_hat(&mut models[head].ir);
        self.put_equipment(resolver, gender, &mut dressed, models, body);
        dressed.shape_slots(&rig.bank, &rig.weights);
        rig.swing = Swing::of(&models[body].ir, self.wardrobe.soft(gender), &dressed);
        rig.dressed = dressed;
        self.marks = view::Marks::find(&models[body].ir, &models[head].ir);
        self.shaped = person;
        Ok(rig)
    }

    /// The skin and the underwear of the shown body `ir`, also where the
    /// clothes cover them. None for a body without clothes.
    pub(crate) fn whole_skin(&self, ir: &ModelIr) -> Option<Vec<MeshIr>> {
        let rig = self.rig.as_ref()?;
        let clothes = rig.dressed.outfits.iter().map(|(_, at)| at.start).min()?;
        let file = rig.body.as_ref()?.file();
        // The clothes only take triangles out of the shown body.
        let whole = |(now, file): (&MeshIr, &MeshIr)| MeshIr {
            indices: file.indices.clone(),
            ..now.clone()
        };
        Some((ir.meshes.iter().zip(&file.meshes).take(clothes).map(whole)).collect())
    }

    /// Notes that textures were read again from their files, so the creator's
    /// changes to them are gone. `read` says it for the start of a name.
    pub(crate) fn textures_read(&mut self, read: impl Fn(&str) -> bool) {
        let (prefix, plain) = (self.gender.prefix(), Drawn::plain(self.gender));
        let drawn = &mut self.drawn[self.gender as usize];
        if read(&format!("{prefix}_face")) {
            drawn.skin = plain.skin;
            drawn.quick = plain.quick;
        }
        let file::Look {
            eye,
            brow,
            lash,
            underwear,
            ..
        } = &drawn.look;
        let mut now = file::Look {
            eye: eye.clone(),
            brow: brow.clone(),
            lash: lash.clone(),
            underwear: underwear.clone(),
            ..plain.look.clone()
        };
        for (kind, now, plain) in [
            ("eye", &mut now.eye, &plain.look.eye),
            ("brow", &mut now.brow, &plain.look.brow),
            ("lash", &mut now.lash, &plain.look.lash),
            ("undw", &mut now.underwear, &plain.look.underwear),
        ] {
            if read(&format!("{prefix}_{kind}")) {
                now.clone_from(plain);
            }
        }
        // The material keys are always written again.
        drawn.look = now;
        drawn.body.clear();
    }

    /// Gives the character's pictures and material keys to the textures of
    /// models that were just loaded. The answer names the textures with a new
    /// picture. The skin follows from its own thread.
    pub(crate) fn paint(
        &mut self,
        resolver: &Resolver,
        body: &Placed,
        textures: &mut BTreeMap<String, TextureIr>,
    ) -> Vec<String> {
        if self.rig.is_none() {
            return Vec::new();
        }
        self.resolver = Some(resolver.clone());
        self.set_look(resolver, body, textures)
    }

    /// Changes the textures from the look that they have to the character's
    /// own. Returns the names of the textures with a new picture.
    fn set_look(
        &mut self,
        resolver: &Resolver,
        body: &Placed,
        textures: &mut BTreeMap<String, TextureIr>,
    ) -> Vec<String> {
        let prefix = self.gender.prefix();
        let look = self.person().look.clone();
        let of_body = self.body_keys();
        let drawn = &mut self.drawn[self.gender as usize];
        drawn.body.clone_from(&of_body);
        let old = std::mem::replace(&mut drawn.look, look.clone());
        let mut changed = Vec::new();
        let mut put = |key: String, mut ir: TextureIr, companion: bool| {
            if let Some(before) = textures.get(&key) {
                ir.facts.tuning.clone_from(&before.facts.tuning);
            }
            let ir = if companion {
                kjk_game::scene::cap_companion_texture(ir)
            } else {
                kjk_game::scene::cap_scene_texture(ir, false)
            };
            textures.insert(key.clone(), ir);
            changed.push(key);
        };
        for (kind, now, before) in [
            ("eye", &look.eye, &old.eye),
            ("brow", &look.brow, &old.brow),
            ("lash", &look.lash, &old.lash),
        ] {
            if now == before {
                continue;
            }
            let made = (self.library.picture(now))
                .ok_or_else(|| format!("The picture {now}.png was not found."))
                .and_then(|path| look::Rgba::read(&path));
            let picture = match made {
                Ok(picture) => picture,
                Err(why) => {
                    self.problem = Some(why);
                    continue;
                }
            };
            let key = format!("{prefix}_{kind}");
            if kind == "brow" {
                let (flow, rm) = look::strand_maps(&picture);
                let facts = Default::default;
                put(
                    companion_key(&key, "_n"),
                    look::texture(&flow, true, facts()),
                    true,
                );
                put(
                    companion_key(&key, "_rm"),
                    look::texture(&rm, false, facts()),
                    true,
                );
            }
            let facts = look::picture_facts(&picture, kind != "eye");
            put(key, look::texture(&picture, false, facts), false);
        }
        if look.underwear != old.underwear {
            let name = format!("{prefix}_undw_{}", look.underwear);
            match kjk_game::viewer::texture_arc(resolver, &name) {
                Some(ir) => put(format!("{prefix}_undw"), (*ir).clone(), false),
                None => self.problem = Some(format!("The texture {name} was not found.")),
            }
        }
        let rm = |name: &str| companion_key(name, "_rm");
        let mut keyed = vec![
            ("eye", rm(&format!("{prefix}_eye")), &look.eye_keys),
            ("brow", rm(&format!("{prefix}_brow")), &look.brow_keys),
            ("lash", format!("{prefix}_lash"), &look.lash_keys),
            ("skin", rm(&format!("{prefix}_face")), &look.skin_keys),
        ];
        for skin in body_skins(body, prefix) {
            keyed.push(("body", rm(&skin), &of_body));
        }
        for (style, _) in self.rig.iter().flat_map(|rig| &rig.styles) {
            let (texture, part) = (&style.texture, style.kind.part());
            let keys = look.keys(part).unwrap_or(&look.hair_keys);
            keyed.push((part, rm(texture), keys));
            keyed.push((part, rm(&format!("{texture}l")), keys));
            if !textures.contains_key(texture) {
                self.problem = Some(format!(
                    "The hair style {} cannot be seen, because its picture {texture}.tpc was not \
                     found.",
                    style.id
                ));
            }
        }
        self.file_keys.clear();
        for (part, key, keys) in keyed {
            if let Some(ir) = textures.get_mut(&key) {
                look::set_keys(&mut ir.facts, look::pairs(keys));
                (self.file_keys.entry(part)).or_insert_with(|| ir.facts.clone());
            }
        }
        changed
    }

    /// Asks the worker for the skin when the picture shows another one, and
    /// takes what it has finished. Returns the finished pictures.
    fn mix_skin(&mut self) -> Vec<(Which, TextureIr)> {
        let mut out = Vec::new();
        let want = self.wanted_skin();
        let done = self.worker.as_ref().and_then(Worker::finished);
        // The other body may be shown by now. Its skin stays as it was then.
        if let Some((done, asked)) = done.and_then(|done| Some((done, self.asked.take()?)))
            && !done.stopped
            && asked.gender == self.gender
        {
            self.times.skin_bytes = done.bytes;
            let drawn = &mut self.drawn[self.gender as usize];
            drawn.skin = asked.skin;
            match done.pictures {
                Ok(pictures) => {
                    for (which, _) in &pictures {
                        drawn.quick[*which as usize] = !done.full;
                    }
                    let (size, time) = if done.full {
                        ("full", &mut self.times.skin_full_ms)
                    } else {
                        ("quick", &mut self.times.skin_quick_ms)
                    };
                    *time = done.ms;
                    info!(
                        target: "studio",
                        "creator: {} skin pictures mixed at {size} size in {:.0} ms",
                        pictures.len(),
                        done.ms
                    );
                    out = pictures;
                }
                Err(why) => {
                    // The same recipe is not tried again and again.
                    drawn.quick = [false; 3];
                    self.problem = Some(why);
                }
            }
        }
        let drawn = &self.drawn[self.gender as usize];
        let same = drawn.skin == want;
        if let Some(asked) = &self.asked {
            // A mix at full size takes long, so a newer change stops it.
            if (asked.full && asked.skin != want || asked.gender != self.gender)
                && let Some(worker) = &self.worker
            {
                worker.stop();
            }
            return out;
        }
        // The quick size comes first, and the full size when the character
        // rests.
        let resting = !self.holding && self.changed.elapsed() >= REST;
        if same && (drawn.quick == [false; 3] || !resting) {
            return out;
        }
        let wanted = if same {
            drawn.quick
        } else if (&drawn.skin.scalp, &drawn.skin.stubble) != (&want.scalp, &want.stubble) {
            [true; 3]
        } else {
            worker::differs(&drawn.skin.recipe, &want.recipe)
        };
        let person = self.person();
        let folders = (self.library).folders(person.gender, &person.skin.base, &person.look);
        let Some(folders) = folders else {
            self.problem = Some(format!(
                "The skin pictures were not found. The creator looked in: {}",
                self.library.describe()
            ));
            let drawn = &mut self.drawn[self.gender as usize];
            (drawn.skin, drawn.quick) = (want, [false; 3]);
            return out;
        };
        let job = Job {
            folders,
            recipe: want.recipe.clone(),
            size: (!same).then_some(QUICK_SIZE),
            wanted,
        };
        self.asked = Some(Asked {
            gender: self.gender,
            skin: want,
            full: same,
        });
        self.changed = Instant::now();
        self.worker.get_or_insert_with(Worker::start).ask(job);
        out
    }
}

/// Takes the bare body out of a body model. The creator always shows the
/// sports underwear, and the skin around it is a mesh of its own.
fn take_bare(ir: &mut ModelIr) {
    let ModelIr { nodes, meshes, .. } = ir;
    meshes.retain(|mesh| !(nodes[mesh.node].name.to_ascii_lowercase()).starts_with(model::BARE));
}

impl Rig {
    /// Works out the weight of every channel for a character.
    fn weigh(&mut self, person: &Person) {
        weigh(&self.bank, person, &mut self.weights);
    }
}

/// Works out the weight of every channel of a bank for a character.
fn weigh(bank: &Bank, person: &Person, weights: &mut Vec<f32>) {
    bank.weights(
        &person.sliders,
        &person.shapes,
        &person.regions,
        &[(&format!("chest_fit:{}", person.look.fit), 1.0)],
        weights,
    );
}

/// The names of the textures of a body's bare skin.
fn body_skins(body: &Placed, prefix: &str) -> BTreeSet<String> {
    let underwear = format!("{prefix}_undw");
    (body.ir.meshes.iter())
        .filter(|mesh| {
            !(body.ir.nodes[mesh.node].name.to_ascii_lowercase()).starts_with(model::GARMENT)
        })
        .filter_map(|mesh| mesh.texture.clone())
        .filter(|name| *name != underwear)
        .collect()
}

/// The name of the texture that a picture of the skin belongs to.
fn skin_key(prefix: &str, which: Which) -> String {
    let face = format!("{prefix}_face");
    match which {
        Which::Color => face,
        Which::Normal => companion_key(&face, "_n"),
        Which::Rm => companion_key(&face, "_rm"),
    }
}
