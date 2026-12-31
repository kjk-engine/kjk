//! The templates of `kjk mod new`. Each template makes a small mod that works
//! at once. Its files are in `templates/mod/`, and kjk makes the pictures, the
//! tune and the code module itself (`mod_template_art`). The files that every
//! mod has, such as `README.md`, come from [`mod_manager::mod_folder`].

use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use asset_odyssey::item::model_name;
use record::validate_mod_id;
use serde::Serialize;
use vfs::Game;

use mod_manager::fsio::WriteFolder;
use mod_manager::issues::{count, game_name};
use mod_manager::mod_folder::{self, About, Repository};
pub use mod_manager::projects::TEMPLATE_FILE;

use crate::mod_template_art as art;
use crate::model_numbers::{self, Taken};

/// The longest short name of a mod. The game's names have at most 16
/// characters, and the templates add up to six.
const SHORT_NAME: usize = 10;

/// The version of a new mod.
const FIRST_VERSION: &str = "0.1.0";

/// The file of a new mod with the lesson about its template. It is a reference
/// for the maker, and it is not part of the mod ([`vfs::not_part_of_mod`]).
pub const LESSON_FILE: &str = "TEMPLATE.md";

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
    /// Changes to the numbers of the game's rules, such as how fast the player
    /// runs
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
    /// New music in the main menu
    Music,
    /// New colours in the menus
    Ui,
    /// A speeder bike with its own handling
    Vehicle,
    /// A rover with four wheels and two seats
    Rover,
    /// Banthas that characters can ride
    Mount,
    /// A small ship with parts that can be changed, and a shuttle with a room inside
    Ship,
    /// A star system with a planet for the galaxy map
    Planet,
    /// A fight with a freely flying ship in the place of the turret fight
    Encounter,
    /// A script that reacts to what happens in the game
    Script,
    /// Code in WebAssembly that runs once a second in the whole game
    System,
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
    /// `item` makes a sword. This is the default for `item`
    Sword,
    /// `item` makes a blaster pistol
    Pistol,
    /// `saber` makes a lightsaber with one long blade. This is the default for
    /// `saber`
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

/// A file of a template: its path, what it does, and its content. The path and
/// the text can have places to fill in too.
type File = (&'static str, &'static str, Content);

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

/// What a template makes. Its texts can have places to fill in.
struct Spec {
    /// What the mod does, for `mod.toml` and `README.md`.
    description: &'static str,
    /// The lines of `mod.toml` from `[capabilities]` on.
    capabilities: &'static str,
    engine_api: &'static str,
    number: Option<Number>,
    /// What a person who changes the mod has to know about its files, in one
    /// sentence for `README.md`.
    more: &'static str,
    /// The options with which `kjk mod try` shows the mod.
    try_with: &'static str,
    files: Vec<File>,
}

/// What most templates have in common.
const PLAIN: Spec = Spec {
    description: "",
    capabilities: "",
    engine_api: "0.1",
    number: None,
    more: "",
    try_with: "",
    files: Vec::new(),
};

macro_rules! text {
    ($path:literal) => {
        Text(include_str!(concat!("../templates/mod/", $path)))
    };
}

/// The capabilities of a mod with an item or a character.
const ITEM: &str = "records = true\nassets = true";

/// The option of `kjk mod try` for a mod with an item, and the one for a mod
/// with a character.
const GIVE: &str = "--give {{BASE}}";
const TALK: &str = "--talk {{BASE}} --picks 1";

/// What the README of a mod with a script says about it.
const SCRIPTS: &str = "kjk compiles the scripts, whose names end in `.nss`, when it loads the mod.";

/// What the README of a mod with a vehicle says about it.
const DRIVE: &str = "`kjk mod drive .` tests the handling without the game.";

/// What the README of a mod with a picture of the game's own name says about it.
const PICTURES: &str =
    "A picture in `textures` replaces the picture of the game that has the same name.";

/// The mod with the weapon `weapon`.
fn weapon_spec(weapon: &Weapon) -> Spec {
    let (description, item) = match weapon.template {
        ModTemplate::Saber => (
            "Adds a red {{WEAPON}} with a bonus of 1 to attack and damage and 2 points of extra energy damage. {{FOUND}}",
            text!("saber/item.rec.toml"),
        ),
        _ => (
            "Adds a {{WEAPON}} with a bonus of 1 to attack and damage. {{FOUND}}",
            text!("item/item.rec.toml"),
        ),
    };
    let mut files = vec![
        (
            "models/{{CLASS}}_{{NUMBER3}}.kjkmdl.toml",
            "The model of the {{WEAPON}}, described with shapes.",
            Text(weapon.model),
        ),
        (
            "textures/{{BASE}}_metal.png",
            "The metal on the model.",
            Made(art::metal as fn() -> Vec<u8>),
        ),
        (
            "textures/{{BASE}}_grip.png",
            "The grip on the model.",
            Made(art::grip),
        ),
        (
            "textures/i{{CLASS}}_{{NUMBER3}}.png",
            "The icon in the inventory.",
            Made(weapon.icon),
        ),
    ];
    files.extend(item_files(item));
    Spec {
        description,
        capabilities: ITEM,
        number: Some(Number::Model(weapon.class)),
        more: "The game finds the model and the icon by the number {{NUMBER}}, which is `ModelVariation` in `records/item.rec.toml`.",
        try_with: GIVE,
        files,
        ..PLAIN
    }
}

/// The files of a mod with an item: the item, and where a player finds it.
fn item_files(item: Content) -> [File; 3] {
    const PLACE: &str = "Where a player finds the item.";
    [
        (
            "records/item.rec.toml",
            "The item: its name, its description, its price and its bonuses.",
            item,
        ),
        (
            "{{K1}}records/place.rec.toml",
            PLACE,
            text!("shared/place.k1.rec.toml"),
        ),
        (
            "{{TSL}}records/place.rec.toml",
            PLACE,
            text!("shared/place.tsl.rec.toml"),
        ),
    ]
}

/// The files of a mod with a character: the character and the conversation
/// `lines`, and then the files `more`.
fn character_files(lines: Content, more: impl IntoIterator<Item = File>) -> Vec<File> {
    let mut files = vec![
        (
            "records/character.rec.toml",
            "The character: his name, his looks and the place where he stands.",
            text!("shared/character.rec.toml"),
        ),
        (
            "records/conversation.rec.toml",
            "Everything that he and the player can say.",
            lines,
        ),
    ];
    files.extend(more);
    files
}

/// A lesson about a template, or about one of its kinds.
pub struct Lesson {
    /// Its name for `kjk mod guide templates`.
    pub name: &'static str,
    /// What the template makes, in a few words.
    pub about: String,
    pub text: &'static str,
}

/// The lesson about each template, and about each kind that has a lesson of its
/// own. The three oldest templates have one text.
pub fn lessons() -> impl Iterator<Item = Lesson> {
    let kinds = [None, Some(TemplateKind::Merchant)];
    ModTemplate::all().iter().flat_map(move |template| {
        let own = kinds.into_iter().filter(|kind| {
            let kinds = template.kinds();
            kind.is_none_or(|kind| kinds.contains(&kind))
        });
        own.map(|kind| Lesson {
            name: template.lesson_name(kind),
            about: template.about(kind),
            text: template.lesson(kind),
        })
    })
}

/// `lesson` as `kjk mod guide templates` prints it. `reference` adds the text
/// that says what the file [`LESSON_FILE`] of a mod is.
pub fn lesson_text(lesson: &str, reference: bool) -> String {
    let (title, rest) = lesson.split_once('\n').unwrap_or((lesson, ""));
    let mut text = format!("{title}\n\n");
    if reference {
        text.push_str(include_str!("../templates/mod/shared/reference.md"));
        text.push('\n');
    }
    text + include_str!("../templates/mod/shared/examples.md") + rest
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
            ModTemplate::Vehicle => "vehicle",
            ModTemplate::Rover => "rover",
            ModTemplate::Mount => "mount",
            ModTemplate::Ship => "ship",
            ModTemplate::Planet => "planet",
            ModTemplate::Encounter => "encounter",
            ModTemplate::Script => "script",
            ModTemplate::System => "system",
            ModTemplate::Tier1Rules => "tier1-rules",
            ModTemplate::Tier1Records => "tier1-records",
            ModTemplate::Tier1Hybrid => "tier1-hybrid",
            ModTemplate::Studio => "studio",
        }
    }

    /// What the template, or its kind `kind`, makes. The help of `kjk mod new`
    /// has the same text about a template.
    fn about(self, kind: Option<TemplateKind>) -> String {
        if kind == Some(TemplateKind::Merchant) {
            return "A merchant with a conversation and a shop".to_string();
        }
        let value = clap::ValueEnum::to_possible_value(&self);
        let help = value.and_then(|value| value.get_help().map(ToString::to_string));
        help.unwrap_or_else(String::new)
    }

    /// Whether the template can make a mod for `game`. kjk changes only
    /// numbers of the rules in Jedi Academy.
    pub fn supports(self, game: Game) -> bool {
        game != Game::JediAcademy || matches!(self, ModTemplate::Rules | ModTemplate::Tier1Rules)
    }

    /// Whether this is one of the older templates, whose files have no name that
    /// another mod can have too.
    fn is_old(self) -> bool {
        use ModTemplate as T;
        matches!(
            self,
            T::Tier1Rules | T::Tier1Records | T::Tier1Hybrid | T::Studio
        )
    }

    /// The name of the lesson about a mod of the kind `kind`, for
    /// `kjk mod guide templates`.
    pub fn lesson_name(self, kind: Option<TemplateKind>) -> &'static str {
        match kind {
            Some(kind @ TemplateKind::Merchant) => kind.as_str(),
            _ => self.as_str(),
        }
    }

    /// The lesson about the template, or about its kind `kind`.
    fn lesson(self, kind: Option<TemplateKind>) -> &'static str {
        macro_rules! lesson {
            ($folder:literal) => {
                include_str!(concat!("../templates/mod/", $folder, "/TEMPLATE.md"))
            };
        }
        match self {
            ModTemplate::Item => lesson!("item"),
            ModTemplate::Saber => lesson!("saber"),
            ModTemplate::Armor => lesson!("armor"),
            ModTemplate::Look => lesson!("look"),
            ModTemplate::Texture => lesson!("texture"),
            ModTemplate::Rules => lesson!("rules"),
            ModTemplate::Records => lesson!("records"),
            ModTemplate::Conversation if kind == Some(TemplateKind::Merchant) => {
                lesson!("merchant")
            }
            ModTemplate::Conversation => lesson!("conversation"),
            ModTemplate::Quest => lesson!("quest"),
            ModTemplate::Area => lesson!("area"),
            ModTemplate::Code => lesson!("code"),
            ModTemplate::Music => lesson!("music"),
            ModTemplate::Ui => lesson!("ui"),
            ModTemplate::Vehicle => lesson!("vehicle"),
            ModTemplate::Rover => lesson!("rover"),
            ModTemplate::Mount => lesson!("mount"),
            ModTemplate::Ship => lesson!("ship"),
            ModTemplate::Planet => lesson!("planet"),
            ModTemplate::Encounter => lesson!("encounter"),
            ModTemplate::Script => lesson!("script"),
            ModTemplate::System => lesson!("system"),
            ModTemplate::Tier1Rules | ModTemplate::Tier1Records | ModTemplate::Tier1Hybrid => {
                lesson!("tier1")
            }
            ModTemplate::Studio => lesson!("studio"),
        }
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
        if let Some(weapon) = wish.weapon {
            return weapon_spec(weapon);
        }
        let hybrid = self == ModTemplate::Tier1Hybrid;
        match self {
            ModTemplate::Item | ModTemplate::Saber => {
                unreachable!("a template with weapons makes one of them")
            }
            ModTemplate::Armor => {
                let mut files = vec![
                    (
                        "textures/pfbi{{NUMBER}}.png",
                        "What the robe looks like on a woman.",
                        Made(art::cloth as fn() -> Vec<u8>),
                    ),
                    (
                        "textures/pmbi{{NUMBER}}.png",
                        "What the robe looks like on a man.",
                        Made(art::cloth),
                    ),
                    (
                        "textures/ia_jedirobe_{{NUMBER3}}.png",
                        "The icon in the inventory.",
                        Made(art::robe_icon),
                    ),
                ];
                files.extend(item_files(text!("armor/item.rec.toml")));
                Spec {
                    description: "Adds a robe of plain cloth with a bonus of 1 to defense. {{FOUND}}",
                    capabilities: ITEM,
                    number: Some(Number::Robe),
                    more: "The game finds the pictures by the number {{NUMBER}}, which is `TextureVar` in `records/item.rec.toml`.",
                    try_with: GIVE,
                    files,
                    ..PLAIN
                }
            }
            ModTemplate::Look => Spec {
                description: "Changes the paint of HK-47 to plain metal.",
                capabilities: "assets = true",
                more: PICTURES,
                files: vec![(
                    "textures/p_hk47_01.png",
                    "The paint of HK-47.",
                    Made(art::droid_paint),
                )],
                ..PLAIN
            },
            ModTemplate::Texture => Spec {
                description: "Changes the paint of every footlocker to painted metal.",
                capabilities: "assets = true",
                more: PICTURES,
                files: vec![
                    (
                        "textures/plc_footlker.png",
                        "The paint of the footlockers.",
                        Made(art::crate_paint),
                    ),
                    (
                        "textures/plc_footlker.txi",
                        "The settings of the picture, which make it shine.",
                        text!("texture/plc_footlker.txi"),
                    ),
                ],
                ..PLAIN
            },
            ModTemplate::Rules => Spec {
                description: match wish.game {
                    Game::JediAcademy => {
                        "Characters run 20% faster, and Force points come back in 10 seconds instead of 15."
                    }
                    _ => {
                        "The player's character runs 20% faster, and Force points come back in 10 seconds instead of 15."
                    }
                },
                capabilities: match wish.game {
                    Game::JediAcademy => "rules = true",
                    _ => "rules = true\nrecords = true",
                },
                more: "Every number that these files do not name keeps its normal value.",
                files: vec![
                    (
                        "rules/balance.toml",
                        "The numbers of kjk's rules that the mod changes.",
                        text!("rules/balance.toml"),
                    ),
                    (
                        "{{KOTOR}}records/speed.rec.toml",
                        "The running speed of the player's character.",
                        text!("rules/speed.rec.toml"),
                    ),
                ],
                ..PLAIN
            },
            ModTemplate::Records => Spec {
                description: "Adds a dark side Force power that strikes one enemy with lightning. It uses 10 Force points, and a character can pick it at level-up.",
                capabilities: "records = true\npowers = true",
                try_with: "--power {{LABEL}}",
                files: vec![
                    (
                        "records/power.rec.toml",
                        "The power's row in the game's table of powers.",
                        text!("records/power.rec.toml"),
                    ),
                    (
                        "powers/power.toml",
                        "How kjk casts the power.",
                        text!("records/power.toml"),
                    ),
                    (
                        "text/strings.toml",
                        "The power's name and description.",
                        text!("records/strings.toml"),
                    ),
                ],
                ..PLAIN
            },
            ModTemplate::Conversation if wish.kind == Some(TemplateKind::Merchant) => Spec {
                description: "Adds the merchant Daro Venn, who sells medpacs and buys what the player sells. He stands {{PLACE}}.",
                capabilities: ITEM,
                more: SCRIPTS,
                try_with: TALK,
                files: character_files(
                    text!("merchant/conversation.rec.toml"),
                    [
                        (
                            "records/shop.rec.toml",
                            "The shop: its goods and its prices.",
                            text!("merchant/shop.rec.toml"),
                        ),
                        (
                            "override/{{BASE}}_shop.nss",
                            "A script that opens the shop.",
                            text!("merchant/shop.nss"),
                        ),
                    ],
                ),
                ..PLAIN
            },
            ModTemplate::Conversation => Spec {
                description: "Adds the character Daro Venn, who offers the player 100 credits. He stands {{PLACE}}.",
                capabilities: ITEM,
                more: SCRIPTS,
                try_with: TALK,
                files: character_files(
                    text!("conversation/conversation.rec.toml"),
                    [
                        (
                            "override/{{BASE}}_gift.nss",
                            "A script that adds 100 credits to the player's credits.",
                            text!("conversation/gift.nss"),
                        ),
                        (
                            "override/{{BASE}}_met.nss",
                            "A script that decides which line comes first.",
                            text!("conversation/met.nss"),
                        ),
                    ],
                ),
                ..PLAIN
            },
            ModTemplate::Quest => Spec {
                description: "Adds a quest. Daro Venn asks the player for a medpac, and the reward is 200 credits and 100 experience points. He stands {{PLACE}}.",
                capabilities: ITEM,
                more: SCRIPTS,
                try_with: TALK,
                files: character_files(
                    text!("quest/conversation.rec.toml"),
                    [
                        (
                            "records/quests.rec.toml",
                            "The quest's name and its entries in the journal.",
                            text!("quest/quests.rec.toml"),
                        ),
                        (
                            "override/{{BASE}}_wait.nss",
                            "A script that decides whether the quest runs.",
                            text!("quest/wait.nss"),
                        ),
                        (
                            "override/{{BASE}}_has.nss",
                            "A script that decides whether the player has a medpac.",
                            text!("quest/has.nss"),
                        ),
                        (
                            "override/{{BASE}}_pay.nss",
                            "A script that takes the medpac and rewards the player.",
                            text!("quest/pay.nss"),
                        ),
                        (
                            "override/{{BASE}}_done.nss",
                            "A script that decides whether the quest is finished.",
                            text!("quest/done.nss"),
                        ),
                    ],
                ),
                ..PLAIN
            },
            ModTemplate::Area => Spec {
                description: "Adds a closed footlocker {{PLACE}}. It is only for show, and nobody can open it.",
                capabilities: "areas = true",
                engine_api: record::LEVEL_DATA_ENGINE_API,
                files: vec![(
                    "areas/{{MODULE}}.toml",
                    "What the mod adds to the area.",
                    text!("area/area.toml"),
                )],
                ..PLAIN
            },
            ModTemplate::Code => Spec {
                description: "Lightsabers deal 10% more damage.",
                capabilities: "wasm = true\n\n[wasm]\nmodule = \"mod.wasm\"\n\n# The functions of the module that kjk calls, each with its place in the order\n# of the mods.\n[wasm.hooks]\nkjk_on_damage = 0\n\n# The code works when several areas are active at once.\n[streaming]\nmulti_cell = true",
                more: "The game runs `mod.wasm`, which is the code of the folder `wasm` after a build. So the mod works on a computer without Rust.",
                files: vec![
                    (
                        "wasm/src/lib.rs",
                        "The code of the mod, in Rust.",
                        text!("code/lib.rs"),
                    ),
                    (
                        "wasm/Cargo.toml",
                        "The name and the settings of the Rust code.",
                        text!("code/Cargo.toml.txt"),
                    ),
                    (
                        "wasm/.cargo/config.toml",
                        "How Rust builds the code for kjk.",
                        text!("code/config.toml"),
                    ),
                    (
                        "mod.wasm",
                        "The built code, which the game runs.",
                        Made(art::code_module),
                    ),
                ],
                ..PLAIN
            },
            ModTemplate::Music => {
                const MENU: &str = "The music of the main menu.";
                Spec {
                    description: "Replaces the music of the main menu with a short tune.",
                    capabilities: "assets = true",
                    more: "A file in `streammusic` replaces the track of the game that has the same name.",
                    files: vec![
                        (
                            "{{K1}}streammusic/mus_theme_cult.wav",
                            MENU,
                            Made(art::tune as fn() -> Vec<u8>),
                        ),
                        ("{{TSL}}streammusic/mus_sion.wav", MENU, Made(art::tune)),
                    ],
                    ..PLAIN
                }
            }
            ModTemplate::Ui => Spec {
                description: "Changes the colours of the menus to amber.",
                capabilities: "ui = true",
                files: vec![(
                    "ui/tokens.json",
                    "The colours of the menus.",
                    text!("ui/tokens.json"),
                )],
                ..PLAIN
            },
            ModTemplate::Vehicle => Spec {
                description: "Adds a speeder bike for two characters with its own handling.",
                capabilities: "records = true",
                more: DRIVE,
                files: vec![
                    (
                        "records/speeder.rec.toml",
                        "The vehicle, with its model, its hull and its seats.",
                        text!("vehicle/records/speeder.rec.toml"),
                    ),
                    (
                        "records/handling.rec.toml",
                        "The numbers for speed, turning and hovering.",
                        text!("vehicle/records/handling.rec.toml"),
                    ),
                ],
                ..PLAIN
            },
            ModTemplate::Rover => Spec {
                description: "Adds a rover with four wheels and two seats.",
                capabilities: "records = true",
                more: DRIVE,
                files: vec![
                    (
                        "records/rover.rec.toml",
                        "The vehicle, with its hull, its wheels and its seats.",
                        text!("rover/records/rover.rec.toml"),
                    ),
                    (
                        "records/handling.rec.toml",
                        "The numbers for speed, turning and the springs.",
                        text!("rover/records/handling.rec.toml"),
                    ),
                ],
                ..PLAIN
            },
            ModTemplate::Mount => Spec {
                description: "Lets characters ride banthas.",
                capabilities: "records = true",
                files: vec![
                    (
                        "records/bantha.rec.toml",
                        "The creatures, how fast they go and where the riders sit.",
                        text!("mount/records/bantha.rec.toml"),
                    ),
                    (
                        "records/ride_bantha.rec.toml",
                        "The pose of the riders.",
                        text!("mount/records/ride_bantha.rec.toml"),
                    ),
                ],
                ..PLAIN
            },
            ModTemplate::Ship => Spec {
                description: "Adds a small ship for one pilot, and a shuttle with a room inside.",
                capabilities: "records = true",
                more: DRIVE,
                files: vec![
                    (
                        "records/ship.rec.toml",
                        "The ship, with its hull, its seat and the places for parts.",
                        text!("ship/records/ship.rec.toml"),
                    ),
                    (
                        "records/shuttle.rec.toml",
                        "A shuttle with an airlock, a ramp and a room that its crew can walk about in.",
                        text!("ship/records/shuttle.rec.toml"),
                    ),
                    (
                        "records/parts.rec.toml",
                        "A reactor, a booster and a second set of parts.",
                        text!("ship/records/parts.rec.toml"),
                    ),
                    (
                        "records/handling.rec.toml",
                        "The numbers for speed and turning.",
                        text!("ship/records/handling.rec.toml"),
                    ),
                ],
                ..PLAIN
            },
            ModTemplate::Planet => Spec {
                description: "Adds a star system with a planet that the galaxy map offers.",
                capabilities: "records = true\nassets = true\nmaps = true",
                engine_api: record::LEVEL_DATA_ENGINE_API,
                files: vec![
                    (
                        "records/system.rec.toml",
                        "The star system, its star and the planet.",
                        text!("planet/records/system.rec.toml"),
                    ),
                    (
                        "records/landing.rec.toml",
                        "The area where the party arrives.",
                        text!("planet/records/landing.rec.toml"),
                    ),
                ],
                ..PLAIN
            },
            ModTemplate::Encounter => Spec {
                description: "The player steers the Ebon Hawk freely in the fight in which the game has a turret.",
                capabilities: "records = true",
                more: "`kjk mod fight .` plays the fight without a player and prints how it went.",
                files: vec![
                    (
                        "records/fight.rec.toml",
                        "The fight, with the ship of the players and the groups of other ships.",
                        text!("encounter/records/fight.rec.toml"),
                    ),
                    (
                        "records/fighter.rec.toml",
                        "The fighter of the enemies and its pilot.",
                        text!("encounter/records/fighter.rec.toml"),
                    ),
                ],
                ..PLAIN
            },
            ModTemplate::Script => Spec {
                description: "Merchants give back 10 credits for each 100 credits that the player spends.",
                capabilities: include_str!("../templates/mod/script/capabilities.toml")
                    .trim_ascii_end(),
                engine_api: "0.2",
                files: vec![(
                    "scripts/main.rhai",
                    "The script, in the language Rhai.",
                    text!("script/scripts/main.rhai"),
                )],
                ..PLAIN
            },
            ModTemplate::System => Spec {
                description: "Three shops earn credits for the party, also while the party is somewhere else.",
                capabilities: include_str!("../templates/mod/system/capabilities.toml")
                    .trim_ascii_end(),
                engine_api: "0.2",
                more: "The game runs `system.wasm`, which is the code of the folder `wasm` after a build. So the mod works on a computer without Rust.",
                files: vec![
                    (
                        "wasm/src/lib.rs",
                        "The code of the mod, in Rust.",
                        text!("system/wasm/src/lib.rs"),
                    ),
                    (
                        "wasm/Cargo.toml",
                        "The name and the settings of the Rust code.",
                        text!("system/wasm/Cargo.toml"),
                    ),
                    (
                        "wasm/Cargo.lock",
                        "The versions of the Rust code.",
                        text!("system/wasm/Cargo.lock"),
                    ),
                    (
                        "wasm/rust-toolchain.toml",
                        "The version of Rust.",
                        text!("system/wasm/rust-toolchain.toml"),
                    ),
                    (
                        "wasm/.cargo/config.toml",
                        "How Rust builds the code for kjk.",
                        text!("code/config.toml"),
                    ),
                    (
                        "wasm/mod_abi/Cargo.toml",
                        "The name of kjk's library.",
                        Text(include_str!("../../mod_abi/Cargo.toml")),
                    ),
                    (
                        "wasm/mod_abi/src/lib.rs",
                        "kjk's library for the code of mods.",
                        Made(art::module_library),
                    ),
                    (
                        "system.wasm",
                        "The built code, which the game runs.",
                        Made(|| include_bytes!("../templates/mod/system/system.wasm").to_vec()),
                    ),
                ],
                ..PLAIN
            },
            ModTemplate::Tier1Rules => Spec {
                description: "Force points come back in 10 seconds instead of 15, and the attacks of a combat round deal half of their normal damage.",
                capabilities: "rules = true",
                more: "Every number that the file does not name keeps its normal value.",
                files: vec![(
                    "rules/balance.toml",
                    "The numbers of kjk's rules that the mod changes.",
                    text!("tier1-rules/rules/balance.toml"),
                )],
                ..PLAIN
            },
            ModTemplate::Tier1Records | ModTemplate::Tier1Hybrid => {
                let mut files = vec![
                    (
                        "records/spells.rec.toml",
                        "The new rows in the game's tables.",
                        match hybrid {
                            true => text!("tier1-hybrid/records/spells.rec.toml"),
                            false => text!("tier1-records/records/spells.rec.toml"),
                        },
                    ),
                    (
                        "text/strings.toml",
                        "The texts of the mod.",
                        match hybrid {
                            true => text!("tier1-hybrid/text/strings.toml"),
                            false => text!("tier1-records/text/strings.toml"),
                        },
                    ),
                ];
                if hybrid {
                    files.push((
                        "rules/balance.toml",
                        "A number of the mod's own.",
                        text!("tier1-hybrid/rules/balance.toml"),
                    ));
                }
                Spec {
                    description: match hybrid {
                        true => {
                            "Adds the Force power Force Spark, which uses 20 Force points, and a number of the mod's own for its damage."
                        }
                        false => {
                            "Adds the Force power Force Spark, which uses 15 Force points, and the feat Spark Adept."
                        }
                    },
                    capabilities: match hybrid {
                        true => "rules = true\nrecords = true",
                        false => "records = true",
                    },
                    files,
                    ..PLAIN
                }
            }
            ModTemplate::Studio => Spec {
                description: "A mod for areas and lights. It changes nothing in the game yet.",
                capabilities: "areas = true\nlighting = true",
                engine_api: record::LEVEL_DATA_ENGINE_API,
                files: vec![
                    (
                        "areas/{{MODULE}}.toml",
                        "What the mod adds to one area.",
                        text!("studio/areas/example.toml"),
                    ),
                    (
                        "lighting/kinds.toml",
                        "The kinds of lamps and their light.",
                        text!("studio/lighting/kinds.toml"),
                    ),
                ],
                ..PLAIN
            },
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
    /// The name of the maker that other players see. Without one, the list of
    /// the makers in `mod.toml` is empty, and the maker writes the name there.
    pub author: Option<&'a str>,
    /// Whether kjk starts a git repository in the folder, unless the folder is
    /// in one already.
    pub git: bool,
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
    /// What kjk did about a git repository for the mod.
    pub git: Repository,
    /// The template of the item that the mod adds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    /// The number of the item's model or pictures.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_number: Option<u16>,
    /// The name of the lesson about the template.
    #[serde(skip)]
    pub lesson: &'static str,
}

impl NewlyMade {
    /// What the maker of the mod should know about the folder.
    pub fn hint(&self) -> String {
        let (git, lesson) = (self.git.said(), self.lesson);
        format!(
            "{git} README.md is the page of the mod for other people. {LESSON_FILE} explains the template, and `kjk mod guide templates {lesson}` prints the same text."
        )
    }

    pub fn said(&self) -> String {
        let id = match self.name == self.id {
            true => String::new(),
            false => format!(" with the ID {}", self.id),
        };
        format!(
            "Created the mod \"{}\"{id} for {} from the template {}. Its {} are in {}.",
            self.name,
            Game::from_key(self.game).map_or(self.game, game_name),
            self.template,
            count(self.files.len(), "file"),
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
            "The template `{}` cannot make a mod for Jedi Academy. Use the template `rules`, because a mod for Jedi Academy can change only the numbers of the rules.",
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
            .map_err(|why| format!("kjk cannot read the folder {}: {why}", dir.display()))?;
        if entries.next().is_some() {
            return Err(format!(
                "The folder {} already contains files. Name a folder that is new or empty.",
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
        author: new.author.map(str::trim).filter(|name| !name.is_empty()),
        taken: &taken,
    })?;
    let note = format!("template = \"{}\"\n", template.as_str()).into_bytes();
    let lesson = lesson_text(template.lesson(kind), true).into_bytes();
    let beside = [
        (LESSON_FILE.to_string(), lesson),
        (TEMPLATE_FILE.to_string(), note),
    ];
    let failed = |rel: &str, why| format!("writing {}: {why}", dir.join(rel).display());
    let written = WriteFolder::at(dir)
        .map_err(|why| failed("", why))
        .and_then(|folder| {
            for (rel, bytes) in scaffold.files.iter().chain(&beside) {
                folder.write(rel, bytes).map_err(|why| failed(rel, why))?;
            }
            mod_folder::complete(&folder, &scaffold.about, new.git).map_err(|why| why.to_string())
        });
    let completed = written.inspect_err(|_| {
        // A mod with half of its files helps nobody.
        clear(dir, was_there);
    })?;
    let own = scaffold.files.into_iter().map(|(rel, _)| rel);
    Ok(NewlyMade {
        name: name.to_string(),
        id,
        game: game.key(),
        template: template.as_str(),
        kind: kind.map(TemplateKind::as_str),
        path: dir.to_path_buf(),
        files: (completed.added.into_iter())
            .chain(own)
            .chain([LESSON_FILE.to_string()])
            .collect(),
        git: completed.repository,
        item: scaffold.item,
        model_number: scaffold.number,
        lesson: template.lesson_name(kind),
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
    author: Option<&'a str>,
    /// The names that the game and the other mods use.
    taken: &'a Taken,
}

/// The files of a new mod, and what its `README.md` says about it.
struct Scaffold {
    /// Each file's path in the mod and its content.
    files: Vec<(String, Vec<u8>)>,
    about: About,
    item: Option<String>,
    number: Option<u16>,
}

/// The place in an area where a template puts something. It is next to the
/// place where the player enters the area.
struct Place {
    module: &'static str,
    area: &'static str,
    /// Where it is, as a part of a sentence.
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
            name: "near the entrance of Dock Module 126 on Citadel Station",
            at: ["-12.18", "9.45", "13.137"],
            facing: ["-0.556", "0.831"],
            lamp: "15.6",
        },
        _ => Place {
            module: "tar_m02aa",
            area: "m02aa",
            name: "near the entrance of the South Apartments on Taris",
            at: ["93.72", "130.97", "0.0"],
            facing: ["-0.707", "0.707"],
            lamp: "2.5",
        },
    }
}

/// Where a player finds the item of a new mod. The records in
/// `shared/place.<game>.rec.toml` put it there.
fn found(game: Game) -> &'static str {
    match game {
        Game::Kotor2 => {
            "A player finds it in a container on Peragus and in shops on Citadel Station, Nar Shaddaa, Onderon and Dantooine."
        }
        _ => {
            "A player finds it in a footlocker on the Endar Spire and in shops on Taris, Dantooine, Tatooine, Kashyyyk and Yavin Station."
        }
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
    let mut fill = Fill::of(wish, &spec, number);
    let filled = |fill: &Fill, text: &str| fill.line(text).unwrap_or_else(String::new);
    let description = filled(&fill, spec.description);
    fill.values.push(("DESCRIPTION", description.clone()));
    let mut files = vec![(
        "mod.toml".to_string(),
        fill.text(include_str!("../templates/mod/shared/mod.toml")),
    )];
    let mut listed = Vec::new();
    for (path, what, content) in &spec.files {
        let Some(path) = fill.line(path) else {
            continue;
        };
        let bytes = match content {
            Text(text) => fill.text(text),
            Made(make) => make(),
        };
        listed.push((path.clone(), filled(&fill, what)));
        files.push((path, bytes));
    }
    let kind = wish.kind.map(TemplateKind::as_str);
    let made = mod_folder::made_from(wish.template.as_str(), kind);
    let made = format!("{made} {}", filled(&fill, spec.more));
    let about = About {
        name: wish.name.to_string(),
        description,
        game: wish.game,
        version: FIRST_VERSION.to_string(),
        made: made.trim_end().to_string(),
        files: listed,
        try_with: filled(&fill, spec.try_with),
        install: String::new(),
        change: None,
        first: "The first version.",
    };
    Ok(Scaffold {
        files,
        about,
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
        let mut values = vec![
            ("ID", id.to_string()),
            ("NAME_TOML", quoted(wish.name)),
            ("AUTHORS", wish.author.map_or_else(String::new, quoted)),
            ("CAPABILITIES", spec.capabilities.to_string()),
            ("ENGINE_API", spec.engine_api.to_string()),
            ("VERSION", FIRST_VERSION.to_string()),
            ("GAME", game.key().to_string()),
            ("FOUND", found(game).to_string()),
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

    /// `text` with its places filled in.
    fn text(&self, text: &str) -> Vec<u8> {
        let lines = text.lines().filter_map(|line| self.line(line));
        lines
            .fold(String::new(), |out, line| out + line.as_str() + "\n")
            .into_bytes()
    }

    /// One line with its places filled in, or `None` for a line that starts
    /// with the mark of another game or of another kind of weapon.
    fn line(&self, line: &str) -> Option<String> {
        let kind = |kind| self.kind == Some(kind);
        let marks = [
            ("{{KOTOR}}", self.game != Game::JediAcademy),
            ("{{K1}}", self.game == Game::Kotor1),
            ("{{TSL}}", self.game == Game::Kotor2),
            ("{{JA}}", self.game == Game::JediAcademy),
            ("{{SWORD}}", kind(TemplateKind::Sword)),
            ("{{PISTOL}}", kind(TemplateKind::Pistol)),
            ("{{SINGLE}}", kind(TemplateKind::Single)),
            ("{{DOUBLE}}", kind(TemplateKind::Double)),
            ("{{SHORT}}", kind(TemplateKind::Short)),
        ];
        let marked =
            (marks.iter()).find_map(|(mark, wanted)| Some((line.strip_prefix(mark)?, *wanted)));
        let (rest, wanted) = marked.unwrap_or((line, true));
        let value = |place: &str| {
            let mut values = self.values.iter();
            values.find_map(|(known, value)| (*known == place).then(|| value.clone()))
        };
        wanted.then(|| mod_folder::filled(rest, value))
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
