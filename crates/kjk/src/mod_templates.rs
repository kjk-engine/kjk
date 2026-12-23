//! The templates of `kjk mod new`. Each template makes a small mod that works
//! at once. Its files are in `templates/mod/`, and kjk makes the pictures, the
//! tune and the code module itself (`mod_template_art`).

use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use asset_odyssey::item::model_name;
use record::validate_mod_id;
use serde::Serialize;
use vfs::Game;

use mod_manager::fsio::WriteFolder;
pub use mod_manager::projects::TEMPLATE_FILE;

use crate::mod_template_art as art;
use crate::model_numbers::{self, Taken};

/// The longest short name of a mod. The game's names have at most 16
/// characters, and the templates add up to six.
const SHORT_NAME: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum ModTemplate {
    /// A sword or a blaster pistol with a model, an icon and bonuses
    Item,
    /// A lightsaber with one long blade, one short blade or two blades. It can
    /// also become a crossguard
    Saber,
    /// A robe with pictures of its own
    Armor,
    /// A new look for one of the game's characters
    Look,
    /// A new picture on the game's things
    Texture,
    /// Other numbers in the rules, such as how fast the player runs
    Rules,
    /// Changes to the game's tables and files. The example is a Force power
    Records,
    /// A character with a conversation, or a merchant with a shop
    Conversation,
    /// A quest with a journal, a character and a reward
    Quest,
    /// Things and lights in an area
    Area,
    /// Code in WebAssembly that changes how the game works
    Code,
    /// Other music
    Music,
    /// Other colours in the menus
    Ui,
    /// The older, shorter version of `rules`
    #[value(name = "tier1-rules")]
    Tier1Rules,
    /// The older, shorter version of `records`
    #[value(name = "tier1-records")]
    Tier1Records,
    /// The older template with rules and records
    #[value(name = "tier1-hybrid")]
    Tier1Hybrid,
    /// The older, empty version of `area`
    Studio,
}

/// Which kind of mod the templates `item`, `saber` and `conversation` make.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum TemplateKind {
    /// `item` makes a sword. This is its usual kind
    Sword,
    /// `item` makes a blaster pistol
    Pistol,
    /// `saber` makes a lightsaber with one long blade. This is its usual kind
    Single,
    /// `saber` makes a double-bladed lightsaber
    Double,
    /// `saber` makes a short lightsaber
    Short,
    /// `conversation` makes a merchant, who opens a shop with one item. Without
    /// a kind it makes a character who only talks
    Merchant,
}

/// A weapon that a template makes.
struct Weapon {
    template: ModTemplate,
    kind: TemplateKind,
    /// What a text calls it.
    name: &'static str,
    /// Its row of `baseitems.2da`.
    base_item: u16,
    /// The first part of the names of its models.
    class: &'static str,
    model: &'static str,
    icon: fn() -> Vec<u8>,
}

macro_rules! weapon {
    ($template:ident, $kind:ident, $name:literal, $base_item:literal, $class:literal, $model:literal, $icon:ident) => {
        Weapon {
            template: ModTemplate::$template,
            kind: TemplateKind::$kind,
            name: $name,
            base_item: $base_item,
            class: $class,
            model: include_str!(concat!("../templates/mod/", $model)),
            icon: art::$icon,
        }
    };
}

/// The weapons of the templates. The first one of a template is its usual
/// kind.
#[rustfmt::skip]
static WEAPONS: [Weapon; 5] = [
    weapon!(Item, Sword, "sword", 2, "w_lngswrd", "item/model.kjkmdl.toml", sword_icon),
    weapon!(Item, Pistol, "blaster pistol", 12, "w_blstrpstl", "item/pistol.kjkmdl.toml", pistol_icon),
    weapon!(Saber, Single, "lightsaber", 8, "w_lghtsbr", "saber/model.kjkmdl.toml", saber_icon),
    weapon!(Saber, Double, "double-bladed lightsaber", 9, "w_dblsbr", "saber/double.kjkmdl.toml", double_saber_icon),
    weapon!(Saber, Short, "short lightsaber", 10, "w_shortsbr", "saber/model.kjkmdl.toml", saber_icon),
];

impl TemplateKind {
    pub fn all() -> &'static [TemplateKind] {
        <TemplateKind as clap::ValueEnum>::value_variants()
    }

    pub fn as_str(self) -> &'static str {
        match self {
            TemplateKind::Sword => "sword",
            TemplateKind::Pistol => "pistol",
            TemplateKind::Single => "single",
            TemplateKind::Double => "double",
            TemplateKind::Short => "short",
            TemplateKind::Merchant => "merchant",
        }
    }
}

/// What a file of a template has in it.
enum Content {
    /// A text with places to fill in, such as `{{NAME}}`.
    Text(&'static str),
    /// A file that kjk makes itself.
    Made(fn() -> Vec<u8>),
}

use Content::{Made, Text};

/// A file of a template: its path, which can have places to fill in too, and
/// its content.
type File = (&'static str, Content);

/// Which number a template needs.
#[derive(Clone, Copy)]
enum Number {
    /// The number of a model and an icon of this item class.
    Model(&'static str),
    /// The number of the pictures of a robe.
    Robe,
}

impl Number {
    fn choices(self) -> RangeInclusive<u16> {
        match self {
            Number::Model(_) => model_numbers::MODELS,
            Number::Robe => model_numbers::CLOTHES,
        }
    }

    /// The names of the files with the number `number`.
    fn names(self, number: u16) -> Vec<String> {
        match self {
            Number::Model(class) => model_numbers::model_and_icon(class, number),
            Number::Robe => vec![
                format!("pfbi{number:02}"),
                format!("pmbi{number:02}"),
                model_name("ia_jedirobe", i64::from(number)),
            ],
        }
    }
}

/// What a template makes.
struct Spec {
    /// What the mod does, for `mod.toml`. It is empty for the older templates,
    /// which have a `mod.toml` of their own.
    description: String,
    /// The lines of `mod.toml` from `[capabilities]` on.
    capabilities: &'static str,
    number: Option<Number>,
    files: Vec<File>,
}

macro_rules! text {
    ($path:literal) => {
        Text(include_str!(concat!("../templates/mod/", $path)))
    };
}

/// The files of a mod with the weapon `weapon`.
fn weapon_files(weapon: &Weapon, item: &'static str, readme: &'static str) -> Vec<File> {
    let mut files = item_files(item, readme);
    files.extend([
        (
            "models/{{CLASS}}_{{NUMBER3}}.kjkmdl.toml",
            Text(weapon.model),
        ),
        ("textures/i{{CLASS}}_{{NUMBER3}}.png", Made(weapon.icon)),
        ("textures/{{BASE}}_metal.png", Made(art::metal)),
        ("textures/{{BASE}}_grip.png", Made(art::grip)),
    ]);
    files
}

/// The files of a mod with an item: the item, and where a player finds it.
fn item_files(item: &'static str, readme: &'static str) -> Vec<File> {
    vec![
        ("README.md", Text(readme)),
        ("records/item.rec.toml", Text(item)),
        (
            "{{K1}}records/place.rec.toml",
            text!("shared/place.k1.rec.toml"),
        ),
        (
            "{{TSL}}records/place.rec.toml",
            text!("shared/place.tsl.rec.toml"),
        ),
    ]
}

impl ModTemplate {
    /// Every template, in the order of the command's help.
    pub fn all() -> &'static [ModTemplate] {
        <ModTemplate as clap::ValueEnum>::value_variants()
    }

    pub fn as_str(self) -> &'static str {
        match self {
            ModTemplate::Item => "item",
            ModTemplate::Saber => "saber",
            ModTemplate::Armor => "armor",
            ModTemplate::Look => "look",
            ModTemplate::Texture => "texture",
            ModTemplate::Rules => "rules",
            ModTemplate::Records => "records",
            ModTemplate::Conversation => "conversation",
            ModTemplate::Quest => "quest",
            ModTemplate::Area => "area",
            ModTemplate::Code => "code",
            ModTemplate::Music => "music",
            ModTemplate::Ui => "ui",
            ModTemplate::Tier1Rules => "tier1-rules",
            ModTemplate::Tier1Records => "tier1-records",
            ModTemplate::Tier1Hybrid => "tier1-hybrid",
            ModTemplate::Studio => "studio",
        }
    }

    /// Whether the template can make a mod for `game`. kjk changes only
    /// numbers of the rules in Jedi Academy.
    pub fn supports(self, game: Game) -> bool {
        game != Game::JediAcademy || matches!(self, ModTemplate::Rules | ModTemplate::Tier1Rules)
    }

    /// Whether this is one of the older templates, whose files are always the
    /// same.
    fn is_old(self) -> bool {
        use ModTemplate as T;
        matches!(
            self,
            T::Tier1Rules | T::Tier1Records | T::Tier1Hybrid | T::Studio
        )
    }

    /// Every mod that `kjk mod new` can make: each template, and each kind of
    /// a template that has kinds.
    pub fn every() -> Vec<(ModTemplate, Option<TemplateKind>)> {
        let all = ModTemplate::all().iter().copied();
        let plain = all.clone().map(|template| (template, None));
        let kinds = all.flat_map(|template| {
            let kinds = template.kinds().into_iter();
            kinds.map(move |kind| (template, Some(kind)))
        });
        plain.chain(kinds).collect()
    }

    /// The kinds of mods that the template makes.
    fn kinds(self) -> Vec<TemplateKind> {
        let weapons = WEAPONS.iter().filter(|one| one.template == self);
        let merchant = (self == ModTemplate::Conversation).then_some(TemplateKind::Merchant);
        weapons.map(|one| one.kind).chain(merchant).collect()
    }

    /// The weapon of the kind `kind` that the template makes, or its usual
    /// one. Most templates make no weapon.
    fn weapon(self, kind: Option<TemplateKind>) -> Result<Option<&'static Weapon>, String> {
        let kinds = self.kinds();
        if let Some(wanted) = kind.filter(|wanted| !kinds.contains(wanted)) {
            let (template, wanted) = (self.as_str(), wanted.as_str());
            let names: Vec<&str> = kinds.into_iter().map(TemplateKind::as_str).collect();
            return Err(match names.as_slice() {
                [] => format!(
                    "the template {template} has no kinds, so it cannot make the kind {wanted}"
                ),
                _ => format!(
                    "the template {template} has no kind {wanted}. Its kinds are {}",
                    names.join(", ")
                ),
            });
        }
        let mut own = WEAPONS.iter().filter(|one| one.template == self);
        Ok(own.find(|one| kind.is_none_or(|kind| kind == one.kind)))
    }

    fn spec(self, wish: &Wish) -> Spec {
        const ITEM: &str = "records = true\nassets = true";
        let spec = |description: &str, capabilities, number, files| Spec {
            description: description.into(),
            capabilities,
            number,
            files,
        };
        if let Some(weapon) = wish.weapon {
            let (item, readme) = match self {
                ModTemplate::Saber => (
                    include_str!("../templates/mod/saber/item.rec.toml"),
                    include_str!("../templates/mod/saber/README.md"),
                ),
                _ => (
                    include_str!("../templates/mod/item/item.rec.toml"),
                    include_str!("../templates/mod/item/README.md"),
                ),
            };
            let adds = format!("Adds a {}.", weapon.name);
            let number = Some(Number::Model(weapon.class));
            return spec(&adds, ITEM, number, weapon_files(weapon, item, readme));
        }
        // An older template, which has its own `mod.toml`.
        let old = |files| spec("", "", None, files);
        match self {
            ModTemplate::Item | ModTemplate::Saber => {
                unreachable!("a template with weapons makes one of them")
            }
            ModTemplate::Armor => {
                let mut files = item_files(
                    include_str!("../templates/mod/armor/item.rec.toml"),
                    include_str!("../templates/mod/armor/README.md"),
                );
                files.extend([
                    (
                        "textures/pfbi{{NUMBER}}.png",
                        Made(art::cloth as fn() -> Vec<u8>),
                    ),
                    ("textures/pmbi{{NUMBER}}.png", Made(art::cloth)),
                    ("textures/ia_jedirobe_{{NUMBER3}}.png", Made(art::robe_icon)),
                ]);
                spec("Adds a robe.", ITEM, Some(Number::Robe), files)
            }
            ModTemplate::Look => spec(
                "Changes the look of HK-47.",
                "assets = true",
                None,
                vec![
                    ("README.md", text!("look/README.md")),
                    ("textures/p_hk47_01.png", Made(art::droid_paint)),
                ],
            ),
            ModTemplate::Texture => spec(
                "Changes the look of footlockers.",
                "assets = true",
                None,
                vec![
                    ("README.md", text!("texture/README.md")),
                    ("textures/plc_footlker.png", Made(art::crate_paint)),
                    (
                        "textures/plc_footlker.txi",
                        text!("texture/plc_footlker.txi"),
                    ),
                ],
            ),
            ModTemplate::Rules => spec(
                "Makes the player run faster and Force points come back sooner.",
                match wish.game {
                    Game::JediAcademy => "rules = true",
                    _ => "rules = true\nrecords = true",
                },
                None,
                vec![
                    ("README.md", text!("rules/README.md")),
                    ("rules/balance.toml", text!("rules/balance.toml")),
                    (
                        "{{K1}}records/speed.rec.toml",
                        text!("rules/speed.rec.toml"),
                    ),
                    (
                        "{{TSL}}records/speed.rec.toml",
                        text!("rules/speed.rec.toml"),
                    ),
                ],
            ),
            ModTemplate::Records => spec(
                "Adds a dark side Force power.",
                "records = true\npowers = true",
                None,
                vec![
                    ("README.md", text!("records/README.md")),
                    ("records/power.rec.toml", text!("records/power.rec.toml")),
                    ("powers/power.toml", text!("records/power.toml")),
                    ("text/strings.toml", text!("records/strings.toml")),
                ],
            ),
            ModTemplate::Conversation if wish.kind == Some(TemplateKind::Merchant) => spec(
                "Adds a merchant with a shop.",
                ITEM,
                None,
                vec![
                    ("README.md", text!("merchant/README.md")),
                    (
                        "records/character.rec.toml",
                        text!("shared/character.rec.toml"),
                    ),
                    (
                        "records/conversation.rec.toml",
                        text!("merchant/conversation.rec.toml"),
                    ),
                    ("records/shop.rec.toml", text!("merchant/shop.rec.toml")),
                    ("override/{{BASE}}_shop.nss", text!("merchant/shop.nss")),
                ],
            ),
            ModTemplate::Conversation => spec(
                "Adds a character with a conversation.",
                ITEM,
                None,
                vec![
                    ("README.md", text!("conversation/README.md")),
                    (
                        "records/character.rec.toml",
                        text!("shared/character.rec.toml"),
                    ),
                    (
                        "records/conversation.rec.toml",
                        text!("conversation/conversation.rec.toml"),
                    ),
                    ("override/{{BASE}}_gift.nss", text!("conversation/gift.nss")),
                    ("override/{{BASE}}_met.nss", text!("conversation/met.nss")),
                ],
            ),
            ModTemplate::Quest => spec(
                "Adds a small quest.",
                ITEM,
                None,
                vec![
                    ("README.md", text!("quest/README.md")),
                    (
                        "records/character.rec.toml",
                        text!("shared/character.rec.toml"),
                    ),
                    (
                        "records/conversation.rec.toml",
                        text!("quest/conversation.rec.toml"),
                    ),
                    ("records/quests.rec.toml", text!("quest/quests.rec.toml")),
                    ("override/{{BASE}}_done.nss", text!("quest/done.nss")),
                    ("override/{{BASE}}_wait.nss", text!("quest/wait.nss")),
                    ("override/{{BASE}}_has.nss", text!("quest/has.nss")),
                    ("override/{{BASE}}_pay.nss", text!("quest/pay.nss")),
                ],
            ),
            ModTemplate::Area => spec(
                "Changes an area.",
                "areas = true",
                None,
                vec![
                    ("README.md", text!("area/README.md")),
                    ("areas/{{MODULE}}.toml", text!("area/area.toml")),
                ],
            ),
            ModTemplate::Code => spec(
                "Makes lightsabers deal 10% more damage.",
                "wasm = true\n\n[wasm]\nmodule = \"mod.wasm\"\n\n# The functions of the module that kjk calls, each with its place in the order\n# of the mods.\n[wasm.hooks]\nkjk_on_damage = 0",
                None,
                vec![
                    ("README.md", text!("code/README.md")),
                    ("mod.wasm", Made(art::code_module)),
                    ("wasm/Cargo.toml", text!("code/Cargo.toml.txt")),
                    ("wasm/.cargo/config.toml", text!("code/config.toml")),
                    ("wasm/src/lib.rs", text!("code/lib.rs")),
                ],
            ),
            ModTemplate::Music => spec(
                "Changes the music of the main menu.",
                "assets = true",
                None,
                vec![
                    ("README.md", text!("music/README.md")),
                    (
                        "{{K1}}streammusic/mus_theme_cult.wav",
                        Made(art::tune as fn() -> Vec<u8>),
                    ),
                    ("{{TSL}}streammusic/mus_sion.wav", Made(art::tune)),
                ],
            ),
            ModTemplate::Ui => spec(
                "Changes the colours of the menus.",
                "ui = true",
                None,
                vec![
                    ("README.md", text!("ui/README.md")),
                    ("ui/tokens.json", text!("ui/tokens.json")),
                ],
            ),
            ModTemplate::Tier1Rules => old(vec![
                ("mod.toml", text!("tier1-rules/mod.toml")),
                (
                    "rules/balance.toml",
                    text!("tier1-rules/rules/balance.toml"),
                ),
                ("README.md", text!("tier1-rules/README.md")),
            ]),
            ModTemplate::Tier1Records => old(vec![
                ("mod.toml", text!("tier1-records/mod.toml")),
                (
                    "records/spells.rec.toml",
                    text!("tier1-records/records/spells.rec.toml"),
                ),
                (
                    "text/strings.toml",
                    text!("tier1-records/text/strings.toml"),
                ),
                ("README.md", text!("tier1-records/README.md")),
            ]),
            ModTemplate::Tier1Hybrid => old(vec![
                ("mod.toml", text!("tier1-hybrid/mod.toml")),
                (
                    "rules/balance.toml",
                    text!("tier1-hybrid/rules/balance.toml"),
                ),
                (
                    "records/spells.rec.toml",
                    text!("tier1-hybrid/records/spells.rec.toml"),
                ),
                ("text/strings.toml", text!("tier1-hybrid/text/strings.toml")),
                ("README.md", text!("tier1-hybrid/README.md")),
            ]),
            ModTemplate::Studio => old(vec![
                ("mod.toml", text!("studio/mod.toml")),
                ("areas/example.toml", text!("studio/areas/example.toml")),
                ("lighting/kinds.toml", text!("studio/lighting/kinds.toml")),
                ("README.md", text!("studio/README.md")),
            ]),
        }
    }
}

/// The mod that somebody wants to make.
pub struct NewMod<'a> {
    /// The mod's folder. It must be new or empty.
    pub dir: &'a Path,
    pub template: ModTemplate,
    /// Which kind of mod the template makes.
    pub kind: Option<TemplateKind>,
    /// `k1`, `tsl` or `ja`.
    pub game: &'a str,
    /// The mod's ID. Without one, kjk makes it from the folder's name.
    pub id: Option<&'a str>,
    /// The name that players see. Without one it is the ID.
    pub name: Option<&'a str>,
    /// Who makes the mod.
    pub author: &'a str,
    /// Whether the folder lies in My mods, where `kjk mod` commands find the
    /// mod by its ID.
    pub in_my_mods: bool,
}

/// A mod that [`make`] made.
#[derive(Clone, Debug, Serialize)]
pub struct NewlyMade {
    pub id: String,
    pub name: String,
    pub game: &'static str,
    pub template: &'static str,
    /// The kind of the mod, for a template with kinds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<&'static str>,
    pub path: PathBuf,
    pub files: Vec<String>,
    /// The template of the item that the mod adds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    /// The number of the item's model or pictures.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_number: Option<u16>,
}

impl NewlyMade {
    pub fn said(&self) -> String {
        let count = self.files.len();
        format!(
            "created {} ({}, game {}, id {}) with {count} file(s) at {}",
            self.template,
            self.name,
            self.game,
            self.id,
            self.path.display()
        )
    }
}

/// Makes the mod `new`. `taken` reads the names that the game and the other
/// mods use. It runs only for a template that needs them.
pub fn make(new: &NewMod, taken: &dyn Fn(Game, &str) -> Taken) -> Result<NewlyMade, String> {
    let NewMod { dir, template, .. } = *new;
    let game = Game::from_key(new.game)
        .ok_or_else(|| format!("unknown game {:?}. Use k1, tsl or ja", new.game))?;
    if !template.supports(game) {
        return Err(format!(
            "template `{}` is not supported for Jedi Academy (`ja`); only `rules` and `tier1-rules` support `--game ja`",
            template.as_str()
        ));
    }
    let weapon = template.weapon(new.kind)?;
    let kind = weapon.map(|weapon| weapon.kind).or(new.kind);
    let folder = dir.file_name().and_then(|name| name.to_str());
    let id = new
        .id
        .map_or_else(|| id_from(folder.unwrap_or("kjk_mod")), str::to_string);
    let id = validate_mod_id(&id).map_err(|why| format!("invalid --id: {why}"))?;
    let name = new.name.map(str::trim).filter(|name| !name.is_empty());
    let name = name.unwrap_or(&id);
    let was_there = dir.exists();
    if was_there {
        let mut entries = std::fs::read_dir(dir)
            .map_err(|why| format!("reading target directory {}: {why}", dir.display()))?;
        if entries.next().is_some() {
            return Err(format!(
                "target directory {} already contains files",
                dir.display()
            ));
        }
    }
    let taken = match template.is_old() {
        true => Taken::default(),
        false => taken(game, &id),
    };
    let scaffold = scaffold(&Wish {
        template,
        weapon,
        kind,
        id: &id,
        name,
        game,
        author: new.author,
        named: new.in_my_mods.then_some(id.as_str()),
        taken: &taken,
    })?;
    let note = format!("template = \"{}\"\n", template.as_str()).into_bytes();
    let written = WriteFolder::at(dir)
        .map_err(|why| (String::new(), why))
        .and_then(|folder| {
            (scaffold.files.iter())
                .chain([&(TEMPLATE_FILE.to_string(), note)])
                .try_for_each(|(rel, bytes)| {
                    folder.write(rel, bytes).map_err(|why| (rel.clone(), why))
                })
        });
    if let Err((rel, why)) = written {
        // A mod with half of its files helps nobody.
        clear(dir, was_there);
        return Err(format!("writing {}: {why}", dir.join(rel).display()));
    }
    Ok(NewlyMade {
        name: name.to_string(),
        id,
        game: game.key(),
        template: template.as_str(),
        kind: kind.map(TemplateKind::as_str),
        path: dir.to_path_buf(),
        files: scaffold.files.into_iter().map(|(rel, _)| rel).collect(),
        item: scaffold.item,
        model_number: scaffold.number,
    })
}

/// Removes the files of a new mod from its folder `dir`. A folder that
/// `was_there` before stays the same folder, and it is empty again.
pub(crate) fn clear(dir: &Path, was_there: bool) {
    if !was_there {
        let _ = std::fs::remove_dir_all(dir);
        return;
    }
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let _ = match entry.file_type() {
            Ok(kind) if kind.is_dir() => std::fs::remove_dir_all(entry.path()),
            _ => std::fs::remove_file(entry.path()),
        };
    }
}

/// An ID for a mod from the name of its folder.
fn id_from(folder: &str) -> String {
    let id: String = folder
        .chars()
        .map(|ch| match ch.to_ascii_lowercase() {
            low if low.is_ascii_alphanumeric() || matches!(low, '.' | '_' | '-') => low,
            _ => '_',
        })
        .collect();
    match id.trim_matches(['.', '-']) {
        "" => "kjk_mod".to_string(),
        id => id.to_string(),
    }
}

/// A mod whose ID and game are known to be good.
struct Wish<'a> {
    template: ModTemplate,
    weapon: Option<&'static Weapon>,
    kind: Option<TemplateKind>,
    id: &'a str,
    name: &'a str,
    game: Game,
    author: &'a str,
    /// How the commands in the README name the mod: its ID when it lies in My
    /// mods, or `None` when they run in the mod's folder.
    named: Option<&'a str>,
    /// The names that the game and the other mods use.
    taken: &'a Taken,
}

/// The files of a new mod.
struct Scaffold {
    /// Each file's path in the mod and its content.
    files: Vec<(String, Vec<u8>)>,
    item: Option<String>,
    number: Option<u16>,
}

/// The place in an area where a template puts something. It is next to the
/// place where the player enters the area.
struct Place {
    module: &'static str,
    area: &'static str,
    name: &'static str,
    at: [&'static str; 3],
    /// The direction of the player.
    facing: [&'static str; 2],
    /// The height of a lamp.
    lamp: &'static str,
}

/// The area is the first one that a player reaches after the start of the
/// story in KOTOR, and the first one after Peragus in KOTOR II.
fn place(game: Game) -> Place {
    match game {
        Game::Kotor2 => Place {
            module: "201tel",
            area: "201tel",
            name: "Citadel Station, Dock Module 126, near the entrance",
            at: ["-12.18", "9.45", "13.137"],
            facing: ["-0.556", "0.831"],
            lamp: "15.6",
        },
        _ => Place {
            module: "tar_m02aa",
            area: "m02aa",
            name: "Taris, South Apartments, near the entrance",
            at: ["93.72", "130.97", "0.0"],
            facing: ["-0.707", "0.707"],
            lamp: "2.5",
        },
    }
}

/// Makes the files of the mod that `wish` describes.
fn scaffold(wish: &Wish) -> Result<Scaffold, String> {
    let spec = wish.template.spec(wish);
    let number = match spec.number {
        None => None,
        Some(kind) => {
            let named = |number| kind.names(number);
            let free = wish.taken.free(kind.choices(), wish.id, &named);
            Some(free.ok_or("every number for the item's model is taken")?)
        }
    };
    let fill = Fill::of(wish, &spec, number);
    let mut files = Vec::new();
    if !spec.description.is_empty() {
        let manifest = include_str!("../templates/mod/shared/mod.toml");
        files.push(("mod.toml".to_string(), fill.text("mod.toml", manifest)));
    }
    for (path, content) in &spec.files {
        let Some(path) = fill.line(path, false) else {
            continue;
        };
        let mut bytes = match content {
            Text(text) => fill.text(&path, text),
            Made(make) => make(),
        };
        if path == "README.md" && !spec.description.is_empty() {
            let end = include_str!("../templates/mod/shared/README-end.md");
            bytes.extend(fill.text(&path, end));
        }
        files.push((path, bytes));
    }
    Ok(Scaffold {
        files,
        item: number.map(|_| fill.short.clone()),
        number,
    })
}

/// What goes into the places of a template.
struct Fill {
    game: Game,
    kind: Option<TemplateKind>,
    short: String,
    values: Vec<(&'static str, String)>,
}

impl Fill {
    fn of(wish: &Wish, spec: &Spec, number: Option<u16>) -> Fill {
        let Wish { id, game, .. } = *wish;
        let short = short_name(id, wish.taken);
        let place = place(game);
        let here = wish.named.unwrap_or(".");
        let wherein = if wish.named.is_some() {
            ""
        } else {
            " in the mod's folder"
        };
        let api = match wish.template {
            ModTemplate::Area => record::LEVEL_DATA_ENGINE_API,
            _ => "0.1",
        };
        let mut values = vec![
            ("ID", id.to_string()),
            ("NAME", wish.name.to_string()),
            ("NAME_TOML", quoted(wish.name)),
            ("AUTHOR", wish.author.to_string()),
            ("DESCRIPTION", spec.description.clone()),
            ("CAPABILITIES", spec.capabilities.to_string()),
            ("ENGINE_API", api.to_string()),
            ("GAME", game.key().to_string()),
            (
                "GAME_NAME",
                mod_manager::issues::game_name(game).to_string(),
            ),
            ("HERE", here.to_string()),
            ("WHERE", wherein.to_string()),
            ("LABEL", short.to_ascii_uppercase()),
            ("CRATE", format!("mod_{short}")),
            ("ABI", mod_abi::wasm::ABI_VERSION.to_string()),
            ("IO_BYTES", mod_abi::wasm::IO_BYTES.to_string()),
            ("MODULE", place.module.to_string()),
            ("AREA", place.area.to_string()),
            ("PLACE", place.name.to_string()),
            ("X", place.at[0].to_string()),
            ("Y", place.at[1].to_string()),
            ("Z", place.at[2].to_string()),
            ("FACE_X", place.facing[0].to_string()),
            ("FACE_Y", place.facing[1].to_string()),
            ("LIGHT_Z", place.lamp.to_string()),
            ("BASE", short.clone()),
        ];
        if let Some(number) = number {
            values.push(("NUMBER", number.to_string()));
            values.push(("NUMBER3", format!("{number:03}")));
        }
        if let Some(weapon) = wish.weapon {
            values.push(("WEAPON", weapon.name.to_string()));
            values.push(("CLASS", weapon.class.to_string()));
            values.push(("BASE_ITEM", weapon.base_item.to_string()));
        }
        Fill {
            game,
            kind: wish.kind,
            short,
            values,
        }
    }

    /// `text` with its places filled in, for the file `path`. The mod's name
    /// and its author stand between quotes in a TOML file, so their own quotes
    /// are escaped there.
    fn text(&self, path: &str, text: &str) -> Vec<u8> {
        let toml = path.ends_with(".toml");
        let mut out = String::with_capacity(text.len());
        for line in text.lines() {
            if let Some(line) = self.line(line, toml) {
                out.push_str(&line);
                out.push('\n');
            }
        }
        out.into_bytes()
    }

    /// One line with its places filled in, or `None` for a line that starts
    /// with the mark of another game or of another kind of weapon.
    fn line(&self, line: &str, toml: bool) -> Option<String> {
        let kind = |kind| self.kind == Some(kind);
        let marks = [
            ("{{K1}}", self.game == Game::Kotor1),
            ("{{TSL}}", self.game == Game::Kotor2),
            ("{{JA}}", self.game == Game::JediAcademy),
            ("{{SWORD}}", kind(TemplateKind::Sword)),
            ("{{PISTOL}}", kind(TemplateKind::Pistol)),
            ("{{SINGLE}}", kind(TemplateKind::Single)),
            ("{{DOUBLE}}", kind(TemplateKind::Double)),
            ("{{SHORT}}", kind(TemplateKind::Short)),
        ];
        let mut rest = line;
        for (mark, wanted) in marks {
            if let Some(after) = line.strip_prefix(mark) {
                if !wanted {
                    return None;
                }
                rest = after;
            }
        }
        let mut out = String::with_capacity(rest.len());
        while let Some((before, after)) = rest.split_once("{{") {
            out.push_str(before);
            let filled = after.split_once("}}").and_then(|(key, after)| {
                let (_, value) = self.values.iter().find(|(known, _)| *known == key)?;
                let quote = toml && matches!(key, "NAME" | "AUTHOR");
                Some((if quote { escaped(value) } else { value.clone() }, after))
            });
            match filled {
                Some((value, after)) => {
                    out.push_str(&value);
                    rest = after;
                }
                None => {
                    out.push_str("{{");
                    rest = after;
                }
            }
        }
        out.push_str(rest);
        Some(out)
    }
}

/// A name for the mod's own files that fits into the game's short names. It
/// has the letters, digits and underscores of the mod's ID. An ID that is too
/// long, or that is the name of another file already, gets four digits of a
/// hash in place of its end.
fn short_name(id: &str, taken: &Taken) -> String {
    let plain: String = id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    let plain = plain.trim_matches('_');
    if !plain.is_empty() && plain.len() <= SHORT_NAME && taken.owners(plain).next().is_none() {
        return plain.to_string();
    }
    let hash = blake3::hash(id.as_bytes()).to_hex();
    let kept = &plain[..plain.len().min(SHORT_NAME - 4)];
    format!("{}{}", kept.trim_end_matches('_'), &hash[..4])
}

/// `text` as a string of a TOML file, with its quotes.
fn quoted(text: &str) -> String {
    format!("\"{}\"", escaped(text))
}

/// `text` as it stands between the quotes of a string in a TOML file.
fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c == '\x7f' => {
                out.push_str(&format!("\\u{:04X}", c as u32));
            }
            c => out.push(c),
        }
    }
    out
}
