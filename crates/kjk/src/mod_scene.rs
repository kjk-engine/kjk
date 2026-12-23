//! The scene that `kjk mod preview` draws. It has each item, model, character
//! and picture of a mod in its own light and without an area around it, and a
//! script that takes the pictures. This is the part of the command that runs
//! in the child process ([`crate::child_run`]).

use std::collections::BTreeSet;
use std::f32::consts::FRAC_PI_2;
use std::path::{Path, PathBuf};

use asset_odyssey::creature::{self, Tables};
use asset_odyssey::module::Source as _;
use bevy::math::Vec3;
use console::CameraPose;
use fmt_odyssey::ResType;
use fmt_odyssey::gff::Gff;
use kjk_game::lights::Fog;
use kjk_game::neutral_stage;
use kjk_game::viewer::{self, CharacterPreviewSpec, CreatureLoad, LoadedScene, ResolverSource};
use kjk_game::weapons::{self, Sabers};
use mod_manager::untrusted;
use serde::{Deserialize, Serialize};
use vfs::Game;
use vfs::resolver::Resolver;

use crate::mod_checks::{self, Checked, ItemLook};

/// The most things that one preview shows. A preview with a name shows only
/// that thing.
const MOST: usize = 8;

/// The width and the height of a picture. A tall thing has them the other way
/// round.
const SIZE: (u32, u32) = (800, 600);

/// The vertical angle of view, in degrees. It is small, so that a thing near
/// the camera keeps its shape.
const FOV: f32 = 34.0;

/// How far down the camera looks, in degrees.
const PITCH: f32 = -10.0;

/// The part of a picture that the thing fills.
const FILLS: f32 = 0.88;

/// The grey behind the things.
pub const BACKGROUND: [f32; 3] = [0.29, 0.30, 0.32];

/// The empty height between two things in the scene, in metres, so that no
/// camera sees two of them.
const GAP: f32 = 100.0;

/// The direction from a thing to the camera of the first picture, in degrees
/// from +X. Characters and hilts face +Y.
const FRONT: f32 = 90.0;

/// What the child process draws, as its parent writes it.
#[derive(Debug, Serialize, Deserialize)]
pub struct Job {
    /// The folder of the mod.
    pub mod_dir: PathBuf,
    /// The thing to show, or `None` for everything that the mod has.
    pub name: Option<String>,
    /// How many pictures show a thing, from as many sides.
    pub turn: u32,
}

/// What the pictures show, as the child process writes it.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Preview {
    pub shown: Vec<Shown>,
    /// What kjk could not show, and why.
    pub notes: Vec<String>,
}

/// One thing of a mod, with its pictures.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Shown {
    pub name: String,
    /// `lightsaber`, `item`, `clothes`, `character`, `placeable`, `model` or
    /// `texture`.
    pub kind: String,
    /// The model of an item or a placeable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The size in metres along X, Y and Z, without the blades.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<[f32; 3]>,
    /// The places of a model, in its own space.
    #[serde(flatten)]
    pub places: Option<Places>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blades: Vec<Blade>,
    /// The textures on the models.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub textures: Vec<TextureUse>,
    pub pictures: Vec<Picture>,
}

/// Where the parts of a model are, in metres in the space of the model.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Places {
    /// The lowest X, Y and Z of the model, without the blades.
    pub from: [f32; 3],
    /// The highest X, Y and Z.
    pub to: [f32; 3],
    /// Where a character's hand holds a weapon.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hand: Option<[f32; 3]>,
    /// Where a shot leaves a blaster.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub muzzle: Option<[f32; 3]>,
}

/// How many degrees round from the front a camera stands, so that it sees the
/// side blades of a hilt from their side. `directions` is where the blades of
/// the hilt point. Without a side blade it is 0.
pub fn broadside(directions: &[[f32; 3]]) -> f32 {
    let aside = |[x, y, _]: &[f32; 3]| x.hypot(*y);
    let widest = (directions.iter()).max_by(|a, b| aside(a).total_cmp(&aside(b)));
    match widest {
        Some(direction) if aside(direction) > 0.5 => {
            let [x, y, _] = direction;
            (y.atan2(*x).to_degrees() + 90.0 - FRONT).rem_euclid(180.0)
        }
        _ => 0.0,
    }
}

/// A blade of a lightsaber, in metres in the space of its model.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Blade {
    pub origin: [f32; 3],
    pub direction: [f32; 3],
    pub length: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TextureUse {
    pub name: String,
    /// `mod`, `game`, or `missing` when no file has it.
    pub from: String,
}

/// One picture. The child process writes the file's name, and the parent the
/// whole path.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Picture {
    pub file: String,
    pub shows: String,
}

/// A thing that a preview can show.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Thing {
    Item(String),
    Character(String),
    Placeable(String),
    Model(String),
    Texture(String),
    /// A look of a character, `look:<row of appearance.2da>`.
    Look(String),
}

/// What stands before the row in the name of a [`Thing::Look`].
const LOOK: &str = "look:";

/// The name of a thing for the caption of a picture: `name`, when it can be
/// nothing but a name or a look such as `look:447`, or `other`.
pub(crate) fn name_or<'a>(name: &'a str, other: &'a str) -> &'a str {
    let row = name.strip_prefix(LOOK).map(str::parse::<u16>);
    if matches!(row, Some(Ok(_))) {
        name
    } else {
        untrusted::name_or(name, other)
    }
}

impl Thing {
    pub fn name(&self) -> &str {
        match self {
            Thing::Item(name)
            | Thing::Character(name)
            | Thing::Placeable(name)
            | Thing::Model(name)
            | Thing::Texture(name)
            | Thing::Look(name) => name,
        }
    }

    /// The thing that `name` names: a look, a file name with its ending, or a
    /// name that the game finds as an item, a character, a placeable, a model
    /// or a texture, in this order.
    fn named(name: &str, resolver: &Resolver) -> Option<Thing> {
        let name = name.trim().to_ascii_lowercase();
        if let Some(row) = name.strip_prefix(LOOK) {
            let row: usize = row.trim().parse().ok()?;
            let looks = resolver.two_da("appearance")?;
            return looks
                .text(row, "label")
                .map(|_| Thing::Look(format!("{LOOK}{row}")));
        }
        type Make = fn(String) -> Thing;
        let kinds: [(&[&str], &[ResType], Make); 5] = [
            (&[".uti"], &[ResType::UTI], Thing::Item),
            (&[".utc"], &[ResType::UTC], Thing::Character),
            (&[".utp"], &[ResType::UTP], Thing::Placeable),
            (&[".mdl", ".glb"], &[ResType::MDL], Thing::Model),
            (
                &[".tga", ".tpc", ".png"],
                &[ResType::TPC, ResType::TGA],
                Thing::Texture,
            ),
        ];
        let has = |name: &str, types: &[ResType]| {
            types
                .iter()
                .any(|kind| resolver.find(name, *kind).is_some())
        };
        for (endings, types, make) in &kinds {
            if let Some(stem) = endings.iter().find_map(|end| name.strip_suffix(end)) {
                return has(stem, types).then(|| make(stem.to_string()));
            }
        }
        (kinds.iter())
            .find(|(_, types, _)| has(&name, types))
            .map(|(.., make)| make(name.clone()))
    }
}

/// Where the game shows a texture.
#[derive(Clone, Debug, PartialEq, Eq)]
enum On {
    /// On the body `body` of the row `row` of `appearance.2da`, or on the
    /// body that the row has without clothes.
    Body {
        row: u32,
        body: Option<String>,
    },
    Model(String),
}

/// The scene while things are put into it.
struct Stage<'a> {
    resolver: &'a Resolver,
    game: Game,
    turn: u32,
    checked: &'a Checked<'a>,
    /// The folder for the pictures that need no drawing.
    folder: &'a Path,
    loaded: LoadedScene,
    creatures: CreatureLoad,
    sabers: Sabers,
    tables: Tables,
    /// The height at which the next thing stands.
    height: f32,
    script: Vec<String>,
}

/// Makes the scene with the things of `job`, and the script that takes the
/// pictures of it.
pub fn scene(
    job: &Job,
    checked: &Checked,
    resolver: &Resolver,
    folder: &Path,
) -> Result<(LoadedScene, String, Preview), String> {
    let game = checked.manifest.game;
    let mut stage = Stage {
        resolver,
        game,
        turn: job.turn.max(1),
        checked,
        folder,
        loaded: LoadedScene {
            name: "preview".into(),
            game: Some(game),
            lit: true,
            ambient: neutral_stage::AMBIENT,
            fog: Some(Fog {
                color: BACKGROUND,
                near: 1000.0,
                far: 2000.0,
            }),
            default_envmap: Some(ENVMAP.into()),
            ..LoadedScene::default()
        },
        creatures: CreatureLoad::default(),
        sabers: Sabers::stand_in(),
        tables: Tables::default(),
        height: 0.0,
        script: vec!["anim 0".into(), "wait 5f".into()],
    };
    stage.creatures.default_envmap = Some(ENVMAP.into());
    let preview = match &job.name {
        Some(names) => {
            let named = |name: &str| {
                Thing::named(name, resolver).ok_or_else(|| {
                    format!(
                        "Neither the mod nor the game has an item, a character, a placeable, a model or a texture with the name {name}. The look of a character has a name such as look:12, with a row of appearance.2da."
                    )
                })
            };
            match names.split(',').map(named).collect::<Result<Vec<_>, _>>()? {
                one if one.len() == 1 => Preview {
                    shown: vec![stage.show(&one[0])?],
                    notes: Vec::new(),
                },
                many => stage.each(many, true),
            }
        }
        None => stage.everything(),
    };
    let Stage {
        mut loaded,
        mut script,
        ..
    } = stage;
    let (textures, missing) = viewer::textures(resolver, &loaded.models);
    loaded.textures = textures;
    loaded.textures.extend(weapons::procedural_blade_textures());
    loaded.missing = missing;
    script.push("quit".into());
    Ok((loaded, script.join("; "), preview))
}

/// The surroundings that shiny surfaces reflect.
const ENVMAP: &str = "cm_baremetal";

impl Stage<'_> {
    /// Shows the items, models, characters, placeables and textures of the
    /// mod. A model or a texture that is on another thing is not shown again.
    fn everything(&mut self) -> Preview {
        let checked = self.checked;
        let templates = [
            (ResType::UTI, Thing::Item as fn(String) -> Thing),
            (ResType::UTC, Thing::Character),
            (ResType::UTP, Thing::Placeable),
        ]
        .into_iter()
        .flat_map(|(kind, make)| {
            let found = checked.templates(kind).into_iter();
            found.map(move |item| make(item.template))
        });
        let models = checked.models().into_keys().map(Thing::Model);
        let textures = checked.textures().into_iter().map(Thing::Texture);
        self.each(templates.chain(models).chain(textures), false)
    }

    /// Shows `things`, at most [`MOST`] of them. A thing that is on another
    /// one is shown again only when somebody `named` it.
    fn each(&mut self, things: impl IntoIterator<Item = Thing>, named: bool) -> Preview {
        let mut preview = Preview::default();
        let mut left_out = Vec::new();
        let mut seen: BTreeSet<String> = BTreeSet::new();
        for thing in things {
            if !named && seen.contains(thing.name()) {
                continue;
            }
            if preview.shown.len() == MOST {
                left_out.push(thing.name().to_string());
                continue;
            }
            match self.show(&thing) {
                Ok(shown) => {
                    seen.insert(shown.name.clone());
                    seen.extend(shown.model.clone());
                    seen.extend(shown.textures.iter().map(|on| on.name.clone()));
                    preview.shown.push(shown);
                }
                Err(why) => preview.notes.push(format!("{}: {why}", thing.name())),
            }
        }
        if !left_out.is_empty() {
            preview.notes.push(format!(
                "The pictures show at most {MOST} things. Name one of the others to see it: {}.",
                left_out.join(", ")
            ));
        }
        preview
    }

    fn show(&mut self, thing: &Thing) -> Result<Shown, String> {
        match thing {
            Thing::Item(template) => self.item(template),
            Thing::Character(template) => self.character(template),
            Thing::Placeable(template) => {
                let model = self.placeable_model(template)?;
                let shown = self.model(template, &model, None)?;
                Ok(Shown {
                    kind: "placeable".into(),
                    ..shown
                })
            }
            Thing::Model(model) => self.model(model, model, None),
            Thing::Texture(texture) => self.texture(texture),
            Thing::Look(name) => {
                let row = name.strip_prefix(LOOK).and_then(|row| row.parse().ok());
                let spec = CharacterPreviewSpec {
                    appearance: row,
                    ..CharacterPreviewSpec::default()
                };
                let shown = self.person(name, &spec)?;
                Ok(Shown {
                    kind: "look".into(),
                    ..shown
                })
            }
        }
    }

    /// Shows an item: clothes and headgear on a character, and any other
    /// item as its model. The picture in the inventory is one more picture.
    fn item(&mut self, template: &str) -> Result<Shown, String> {
        let source = ResolverSource(self.resolver);
        let look = ItemLook::of(&source, template, &mut self.tables)
            .ok_or("The game cannot make this item. Run kjk mod check to see why.")?;
        let saber = creature::lightsaber(&source, template, &mut self.tables);
        let own = Some(template.to_string());
        let mut shown = if look.on_body || look.on_head {
            let mut spec = CharacterPreviewSpec::default();
            if look.on_body {
                spec.armor = own;
            } else {
                spec.headgear = own;
            }
            self.person(template, &spec)?
        } else {
            // An item that lies on the floor as a model of its kind has no
            // model of its own.
            match self.model(template, &look.model, saber) {
                Err(why) if look.in_hand => return Err(why),
                Err(_) => Shown {
                    name: template.into(),
                    ..Shown::default()
                },
                Ok(shown) => shown,
            }
        };
        shown.kind = if look.on_body {
            "clothes"
        } else if shown.blades.is_empty() {
            "item"
        } else {
            "lightsaber"
        }
        .into();
        if let Some(icon) = &look.icon {
            match self.flat(icon) {
                Ok(picture) => {
                    shown.textures.extend(self.uses([icon.clone()]));
                    shown.pictures.push(Picture {
                        shows: "the picture in the inventory".into(),
                        ..picture
                    });
                }
                // `kjk mod check` says that the icon is missing.
                Err(_) => shown.textures.extend(self.uses([icon.clone()])),
            }
        }
        if shown.pictures.is_empty() {
            return Err("The item has no model and no picture.".into());
        }
        Ok(shown)
    }

    /// Shows a texture on the character or the model that has it. A texture
    /// that no model has is a flat picture.
    fn texture(&mut self, texture: &str) -> Result<Shown, String> {
        let shown = match self.place_of(texture) {
            Some(On::Body { row, body }) => {
                let spec = CharacterPreviewSpec {
                    appearance: Some(row),
                    body_tex: body.is_some().then(|| texture.to_string()),
                    body,
                    ..CharacterPreviewSpec::default()
                };
                self.person(texture, &spec).ok()
            }
            Some(On::Model(model)) => self.model(texture, &model, None).ok(),
            None => None,
        };
        let shown = shown.unwrap_or_else(|| Shown {
            name: texture.into(),
            ..Shown::default()
        });
        let mut shown = Shown {
            kind: "texture".into(),
            ..shown
        };
        if shown.pictures.is_empty() {
            shown.pictures.push(self.flat(texture)?);
        }
        Ok(shown)
    }

    fn character(&mut self, template: &str) -> Result<Shown, String> {
        let first = self.loaded.models.len();
        let noted = self.creatures.noted();
        let placed = self.creatures.place(
            (self.resolver, self.game),
            (0, template),
            ([0.0; 3], FRAC_PI_2),
            &mut self.loaded.models,
        )?;
        self.placed_person(template, first, placed.is_some(), noted)
    }

    fn person(&mut self, name: &str, spec: &CharacterPreviewSpec) -> Result<Shown, String> {
        let first = self.loaded.models.len();
        let noted = self.creatures.noted();
        let placed = self.creatures.place_character_preview(
            (self.resolver, self.game),
            spec,
            ([0.0; 3], FRAC_PI_2),
            &mut self.loaded.models,
        )?;
        self.placed_person(name, first, placed.is_some(), noted)
    }

    /// Takes the pictures of the character whose models start at `first`. When
    /// the game placed none, the error says what the game noted since `noted`.
    fn placed_person(
        &mut self,
        name: &str,
        first: usize,
        placed: bool,
        noted: (usize, usize),
    ) -> Result<Shown, String> {
        if !placed {
            let why = self.creatures.why_not_drawn(noted);
            return Err(format!("The game cannot draw this character ({why})."));
        }
        let bounds = self.raise(first);
        // The model at rest stretches its arms out. The character does not
        // stand like that, so the pictures fit the height.
        let (low, high) = bounds;
        let middle = (low + high) / 2.0;
        let half = Vec3::new(0.24, 0.24, 0.5) * (high.z - low.z);
        let whole = View {
            name: String::new(),
            shows: "the character".into(),
            corners: corners(middle - half, middle + half),
        };
        Ok(Shown {
            name: name.into(),
            kind: "character".into(),
            textures: self.textures_of(first),
            pictures: self.turned(name, 0.0, whole),
            ..Shown::default()
        })
    }

    /// Shows the model `model` under the name `name`. `lightsaber` says
    /// whether its item is a lightsaber, when that is known. The blades of a
    /// lightsaber are lit.
    fn model(
        &mut self,
        name: &str,
        model: &str,
        lightsaber: Option<bool>,
    ) -> Result<Shown, String> {
        let ir = viewer::model(self.resolver, model)?
            .ok_or_else(|| format!("Neither the mod nor the game has the model {model}."))?;
        let first = self.loaded.models.len();
        // A character's model stands as it does in the game.
        let clip = viewer::find_clip(self.resolver, &ir, "pause1")
            .ok()
            .flatten();
        self.loaded.models.push(viewer::Placed {
            clip,
            ..viewer::Placed::at(ir, [0.0; 3])
        });
        let has_muzzle = weapons::GunShape::has_muzzle(&self.loaded.models[first].ir);
        let mut blades = Vec::new();
        let [held, _] = weapons::arm(
            &mut self.loaded.models,
            &mut blades,
            [Some(first), None],
            [lightsaber, None],
            &self.sabers,
            &mut Vec::new(),
        );
        blades.retain(|blade| !blade.trail_only);
        for blade in &mut blades {
            blade.live = false;
        }
        let (low, high) = self.raise(first);
        let origin = Vec3::from_array(self.loaded.models[first].offset);
        // The game holds a double-bladed lightsaber between its blades, and
        // every other weapon at the origin of its model.
        let held = held.filter(|_| model.starts_with("w_"));
        let places = Places {
            from: (low - origin).to_array(),
            to: (high - origin).to_array(),
            hand: held.as_ref().map(|held| held.middle().to_array()),
            muzzle: (held.as_ref().and_then(|held| held.gun.as_ref()))
                .filter(|_| has_muzzle)
                .map(|gun| gun.muzzle.to_array()),
        };
        let pictures = if blades.is_empty() {
            let whole = View {
                name: String::new(),
                shows: "the model".into(),
                corners: corners(low, high),
            };
            self.turned(name, 25.0, whole)
        } else {
            // The hilt with `reach` metres of a blade.
            let with_blades = |reach: &dyn Fn(f32) -> f32| {
                let ends = blades.iter().map(|blade| {
                    let along = Vec3::from_array(blade.dir) * reach(blade.length * asset_ja::UNIT);
                    origin + Vec3::from_array(blade.origin) + along
                });
                corners(low, high).into_iter().chain(ends).collect()
            };
            // Enough of each blade to see where it starts.
            let start = 0.25 * (high - low).max_element();
            let mut pictures = self.turned(
                name,
                0.0,
                View {
                    name: String::new(),
                    shows: "the hilt".into(),
                    corners: with_blades(&|length| length.min(start)),
                },
            );
            let directions: Vec<[f32; 3]> = blades.iter().map(|blade| blade.dir).collect();
            pictures.push(self.shot(
                name,
                broadside(&directions),
                &View {
                    name: "whole".into(),
                    shows: "the whole lightsaber".into(),
                    corners: with_blades(&|length| length),
                },
            ));
            pictures
        };
        let shown = Shown {
            name: name.into(),
            kind: "model".into(),
            model: Some(model.into()),
            size: Some((high - low).to_array()),
            places: Some(places),
            blades: (blades.iter())
                .map(|blade| Blade {
                    origin: blade.origin,
                    direction: blade.dir,
                    length: blade.length * asset_ja::UNIT,
                })
                .collect(),
            textures: self.textures_of(first),
            pictures,
        };
        self.loaded.blades.extend(blades);
        Ok(shown)
    }

    /// Lifts the models from the number `first` on above everything that is
    /// in the scene, and lights them. The result is the box around them.
    fn raise(&mut self, first: usize) -> (Vec3, Vec3) {
        let models = &mut self.loaded.models;
        let small = Vec3::splat(0.05);
        let (low, high) = kjk_game::scene::bounds(&models[first..]).unwrap_or((-small, small));
        let up = self.height - low.z;
        for placed in &mut models[first..] {
            placed.offset[2] += up;
        }
        let (low, high) = (low + Vec3::Z * up, high + Vec3::Z * up);
        let middle = (low + high) / 2.0;
        let scale = ((high - low).length() / 2.0).max(1.0);
        let foot = middle - Vec3::Z * scale;
        models.push(neutral_stage::light_rig(FRONT, foot.to_array(), scale));
        self.height = high.z + GAP + 2.0 * neutral_stage::REACH * scale;
        (low, high)
    }

    /// Takes `turn` pictures of `view`, each from another side. The first
    /// camera stands `start` degrees from the front.
    fn turned(&mut self, name: &str, start: f32, view: View) -> Vec<Picture> {
        (0..self.turn)
            .map(|n| {
                let angle = 360.0 * n as f32 / self.turn as f32;
                let view = View {
                    name: format!("{angle:03.0}"),
                    shows: format!("{} from {}", view.shows, side(angle)),
                    corners: view.corners.clone(),
                };
                self.shot(name, start + angle, &view)
            })
            .collect()
    }

    /// Takes one picture of `view` from `angle` degrees round from the front.
    fn shot(&mut self, name: &str, angle: f32, view: &View) -> Picture {
        let file = format!("{}-{}", file_stem(name), view.name);
        let (width, height) = frame_size(&view.corners);
        let aspect = width as f32 / height as f32;
        let camera = camera(&view.corners, FRONT + angle, PITCH, aspect);
        let [x, y, z] = camera.position;
        self.script.push(format!("size {width} {height}"));
        self.script.push(format!(
            "camera {x} {y} {z} {} {} {FOV}",
            camera.yaw, camera.pitch
        ));
        self.script.push("wait 3f".into());
        self.script.push(format!("screenshot {file}"));
        Picture {
            file: format!("{file}.png"),
            shows: view.shows.clone(),
        }
    }

    /// Writes the texture `name` as a flat picture.
    fn flat(&self, name: &str) -> Result<Picture, String> {
        let texture = read_texture(self.resolver, name)?;
        crate::texture_export::save_layers(&texture, name, self.folder)?;
        Ok(Picture {
            file: format!("{name}.png"),
            shows: "the flat picture".into(),
        })
    }

    /// The textures on the models from the number `first` on.
    fn textures_of(&self, first: usize) -> Vec<TextureUse> {
        let meshes = self.loaded.models[first..]
            .iter()
            .flat_map(|placed| &placed.ir.meshes);
        self.uses(meshes.filter_map(|mesh| mesh.texture.as_ref().map(|name| name.to_lowercase())))
    }

    fn uses(&self, names: impl IntoIterator<Item = String>) -> Vec<TextureUse> {
        let names: BTreeSet<String> = names.into_iter().collect();
        let own = self.checked.textures();
        let from = |name: &str| {
            if own.contains(name) {
                "mod"
            } else if has_texture(self.resolver, name) {
                "game"
            } else {
                "missing"
            }
        };
        (names.into_iter())
            .map(|name| TextureUse {
                from: from(&name).into(),
                name,
            })
            .collect()
    }

    /// The model of the placeable template `template`.
    fn placeable_model(&mut self, template: &str) -> Result<String, String> {
        let source = ResolverSource(self.resolver);
        let row = (source.read(template, ResType::UTP))
            .and_then(|bytes| Gff::parse(&bytes).ok())
            .and_then(|utp| utp.root.int("Appearance"))
            .and_then(|row| usize::try_from(row).ok())
            .ok_or("The game cannot read this placeable.")?;
        (self.tables.get(&source, "placeables"))
            .and_then(|table| table.resref(row, "modelname"))
            .ok_or_else(|| {
                format!("placeables.2da has no model in row {row}, which the placeable uses.")
            })
    }

    /// Where the game shows `texture`: on a body of `appearance.2da`, or else
    /// on the model whose name is most like the texture's.
    fn place_of(&mut self, texture: &str) -> Option<On> {
        let source = ResolverSource(self.resolver);
        if let Some(on) = body_with(texture, &source, &mut self.tables) {
            return Some(on);
        }
        let models = models_with(self.resolver, texture);
        let alike = |model: &String| {
            let same = texture.bytes().zip(model.bytes());
            same.take_while(|(a, b)| a == b).count()
        };
        // The shortest of the names that are most like it.
        (models.into_iter())
            .max_by_key(|model| (alike(model), std::cmp::Reverse(model.len())))
            .map(On::Model)
    }
}

/// What one picture shows.
struct View {
    /// The end of the file's name.
    name: String,
    shows: String,
    /// The points that must be in the picture.
    corners: Vec<Vec3>,
}

/// The row of `appearance.2da` that has `texture` on a body. The table has
/// the names of the pictures of clothes without the number at their end. Some
/// rows have a body without a head, so the rows of the player's characters
/// come first and those with a head next.
fn body_with(texture: &str, source: &ResolverSource, tables: &mut Tables) -> Option<On> {
    let players = mod_checks::player_rows(source, tables);
    let looks = tables.get(source, "appearance")?;
    let stem = texture.get(..texture.len().checked_sub(2)?)?;
    let numbered = texture[stem.len()..]
        .bytes()
        .all(|byte| byte.is_ascii_digit());
    let is = |row: usize, column: &str, name: &str| {
        looks
            .resref(row, column)
            .is_some_and(|cell| cell.eq_ignore_ascii_case(name))
    };
    let (heads, bare): (Vec<usize>, Vec<usize>) =
        (0..looks.cells.len()).partition(|row| looks.int(*row, "normalhead").is_some());
    for row in players.into_iter().chain(heads).chain(bare) {
        let number = u32::try_from(row).ok()?;
        if is(row, "racetex", texture) {
            return Some(On::Body {
                row: number,
                body: None,
            });
        }
        let letter = ('a'..='n').find(|letter| {
            let column = format!("tex{letter}");
            is(row, &column, texture) || (numbered && is(row, &column, stem))
        });
        if let Some(body) = letter.and_then(|letter| looks.resref(row, &format!("model{letter}"))) {
            return Some(On::Body {
                row: number,
                body: Some(body),
            });
        }
    }
    None
}

/// The models whose file names `texture`, except the rooms of areas.
fn models_with(resolver: &Resolver, texture: &str) -> Vec<String> {
    // The names in a model file end with a zero byte.
    let wanted: Vec<u8> = texture.bytes().chain([0]).collect();
    let named = |model: &String| {
        let mut bytes = resolver.read(model, ResType::MDL).unwrap_or_else(Vec::new);
        bytes.make_ascii_lowercase();
        bytes.windows(wanted.len()).any(|part| part == wanted)
    };
    let room = |model: &String| {
        let ir = viewer::model(resolver, model).ok().flatten();
        ir.is_none_or(|ir| ir.meshes.iter().any(|mesh| mesh.lightmap.is_some()))
    };
    (resolver.names(ResType::MDL).into_iter())
        .filter(named)
        .filter(|model| !room(model))
        .collect()
}

/// Reads the texture `name`.
pub fn read_texture(
    resolver: &Resolver,
    name: &str,
) -> Result<fmt_odyssey::texture::Texture, String> {
    resolver
        .read_texture(name)
        .ok_or_else(|| format!("Neither the mod nor the game has the texture {name}."))?
}

fn has_texture(resolver: &Resolver, name: &str) -> bool {
    [ResType::TPC, ResType::TGA]
        .iter()
        .any(|kind| resolver.find(name, *kind).is_some())
}

/// The side that a camera sees `angle` degrees round from the front.
fn side(angle: f32) -> String {
    match angle.round() as i32 {
        0 => "the front".into(),
        90 => "its left side".into(),
        180 => "behind".into(),
        270 => "its right side".into(),
        other => format!("{other} degrees to its left"),
    }
}

/// `name` as a part of a file name in the script of the run.
fn file_stem(name: &str) -> String {
    let safe = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-');
    name.chars()
        .map(|c| if safe(c) { c } else { '_' })
        .collect()
}

/// The corners of a box.
fn corners(low: Vec3, high: Vec3) -> Vec<Vec3> {
    let pick = |bit: usize, axis: usize| {
        if bit >> axis & 1 == 0 {
            low[axis]
        } else {
            high[axis]
        }
    };
    (0..8)
        .map(|bits| Vec3::new(pick(bits, 0), pick(bits, 1), pick(bits, 2)))
        .collect()
}

/// The size of the box around `points`.
fn extent(points: &[Vec3]) -> Vec3 {
    let low = points.iter().copied().fold(Vec3::MAX, Vec3::min);
    let high = points.iter().copied().fold(Vec3::MIN, Vec3::max);
    high - low
}

/// The width and the height of a picture of `points`.
fn frame_size(points: &[Vec3]) -> (u32, u32) {
    let size = extent(points);
    if size.z > size.truncate().length() {
        (SIZE.1, SIZE.0)
    } else {
        SIZE
    }
}

/// The camera that looks along a line and has all of `points` in its picture,
/// as large as they can be. `from` is the direction from the points to the
/// camera, in degrees from +X, and `pitch` is how far up the camera looks.
/// `aspect` is the width of the picture divided by its height.
pub fn camera(points: &[Vec3], from: f32, pitch: f32, aspect: f32) -> CameraPose {
    let yaw = (from + 180.0).rem_euclid(360.0);
    let (sin, cos) = yaw.to_radians().sin_cos();
    let (rise, run) = pitch.to_radians().sin_cos();
    let ahead = Vec3::new(cos * run, sin * run, rise);
    let right = Vec3::new(sin, -cos, 0.0);
    let up = right.cross(ahead);
    let high = (FOV.to_radians() / 2.0).tan() * FILLS;
    // Along one axis of the picture, the camera's place and how far back it
    // must be, for the slope `slope` of the picture's edge.
    let fit = |axis: Vec3, slope: f32| {
        let edge = |sign: f32| {
            (points.iter())
                .map(|point| sign * point.dot(axis) - point.dot(ahead) * slope)
                .fold(f32::MIN, f32::max)
        };
        let (one, other) = (edge(1.0), edge(-1.0));
        ((one - other) / 2.0, -(one + other) / (2.0 * slope))
    };
    let (x, back_x) = fit(right, high * aspect);
    let (y, back_y) = fit(up, high);
    // The camera keeps some distance to a thing that points at it.
    let near = points.iter().map(|point| point.dot(ahead));
    let near = near.fold(f32::MAX, f32::min) - extent(points).length() / 4.0;
    let position = right * x + up * y + ahead * back_x.min(back_y).min(near);
    CameraPose {
        position: position.to_array(),
        yaw,
        pitch,
        fov: Some(FOV),
    }
}
