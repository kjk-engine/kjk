//! The translator of saves from the original games into kjk's stories
//! (`save_import`), proposed 2026-12-13 for the vanilla save import's third
//! phase (`docs/vanilla-save-import-plan.md`), awaiting approval.
//!
//! Every save and every install here is synthetic, so no player's data is
//! in the repository. The saves are built with the GFF and ERF writers of
//! `fmt_odyssey`. An install is built from its parts, with a `Library` that
//! gives each module's placements directly. Only
//! `placements_listed_in_plan_order` reads kjk's installs of the games, and
//! it passes without them.

use crate::vanilla_gff;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use fmt_odyssey::ResType;
use fmt_odyssey::erf::ErfKind;
use fmt_odyssey::gff::{GffStruct, GffValue, LocString};
use save_import::mods::{Fingerprint, Known, Version};
use save_import::{
    CreatureTemplate, Fact, Install, Library, ModuleFacts, ObjectTemplate, PAZAAK_CARDS, Placed,
    Refusal, Report, TableRows, Translation, build,
};
use saves::story::{
    CreatureFlags, Flag, OriginKey, StoryCreature, StoryEncounter, StoryFlags, StoryItem,
    StorySpawned,
};
use sim::combat::Sheet;
use sim::inventory::{Catalog, ItemFacts};
use sim::levels::CompanionFeats;
use sim::module::{Global, ObjectData, ObjectKind, Placement, Repute};
use sim::pazaak::{Card, Decks};
use sim::{lock, look};
use vanilla_gff::*;
use vfs::Game;

const GAMES: [Game; 2] = [Game::Kotor1, Game::Kotor2];

/// The module the party stands in, named as each game names its modules.
fn here(game: Game) -> &'static str {
    match game {
        Game::Kotor1 => "tst_m01aa",
        _ => "101tst",
    }
}

/// The name of an imported save of `game` whose own name is "Test save".
fn imported_name(game: Game) -> &'static str {
    match game {
        Game::Kotor2 => "Test save (from KOTOR 2)",
        _ => "Test save (from KOTOR)",
    }
}

/// A second module the party has visited.
fn there(game: Game) -> &'static str {
    match game {
        Game::Kotor1 => "tst_m02aa",
        _ => "102tst",
    }
}

// --- A synthetic install ---------------------------------------------------

/// An item template with a tag and a base item.
fn template(template: &str, tag: &str, base: u16) -> ItemFacts {
    ItemFacts {
        tag: tag.into(),
        base_item: base,
        ..ItemFacts::plain(template)
    }
}

fn placed(kind: ObjectKind, tag: &str, position: [f32; 3]) -> Placed {
    Placed {
        kind,
        template: tag.into(),
        tag: tag.into(),
        position,
        yaw: 0.0,
        state: 0,
        locked: false,
        active: false,
        conversation: String::new(),
        appearance: None,
        faction: None,
        flags: CreatureFlags::default(),
        mod_added: false,
        mod_placed: false,
        kjk_added: false,
    }
}

/// A guard placement, as the saved guards are made.
fn guard(at: [f32; 3]) -> Placed {
    Placed {
        appearance: Some(5),
        conversation: "guard".into(),
        faction: Some(2),
        ..placed(ObjectKind::Creature, "guard", at)
    }
}

/// The module the party stands in: a locked door, a closed chest, a guard,
/// a waypoint and a trigger, and a map 3 cells wide.
fn module_facts() -> ModuleFacts {
    ModuleFacts {
        placements: vec![
            Placed {
                locked: true,
                ..placed(ObjectKind::Door, "door_a", [10.0, 0.0, 0.0])
            },
            Placed {
                state: look::CLOSED,
                ..placed(ObjectKind::Placeable, "chest", [5.0, 5.0, 0.0])
            },
            guard([20.0, 0.0, 0.0]),
            Placed {
                yaw: 90.0,
                ..placed(ObjectKind::Waypoint, "start_point", [1.0, 1.0, 0.0])
            },
            placed(ObjectKind::Trigger, "trap_a", [3.0, 3.0, 0.0]),
        ],
        map_res_x: Some(3),
        cells: Some([6, 2]),
        entry: ([7.0, 8.0, 0.0], 45.0),
        ..ModuleFacts::default()
    }
}

/// The parts of a test install that an import reads module by module.
/// Every template is of the shared data.
#[derive(Default)]
struct Shelf {
    modules: BTreeMap<String, ModuleFacts>,
    own_items: BTreeMap<String, Vec<ItemFacts>>,
    creatures: Vec<CreatureTemplate>,
    objects: Vec<ObjectTemplate>,
}

impl Library for Shelf {
    fn modules(&self) -> Vec<String> {
        let mut names: Vec<String> = self.modules.keys().cloned().collect();
        names.extend(self.own_items.keys().cloned());
        names.sort();
        names.dedup();
        names
    }

    fn module(&self, name: &str) -> Result<ModuleFacts, String> {
        self.modules
            .get(name)
            .cloned()
            .ok_or(format!("the install has no module {name}"))
    }

    fn own_items(&self, name: &str) -> Vec<ItemFacts> {
        self.own_items.get(name).cloned().unwrap_or(Vec::new())
    }

    fn creatures(&self) -> Vec<CreatureTemplate> {
        self.creatures.clone()
    }

    fn own_creatures(&self, _: &str) -> Vec<CreatureTemplate> {
        Vec::new()
    }

    fn objects(&self) -> Vec<ObjectTemplate> {
        self.objects.clone()
    }

    fn own_objects(&self, _: &str) -> Vec<ObjectTemplate> {
        Vec::new()
    }

    fn owners(&self, restype: ResType) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        if restype == ResType::UTI {
            for (module, items) in &self.own_items {
                for facts in items {
                    let resref = fmt_odyssey::resref_of(&facts.template).to_string();
                    out.entry(resref).or_insert(module.clone());
                }
            }
        }
        out
    }
}

/// A test install of one game, built from its parts.
struct Setup {
    game: Game,
    globals: Vec<(&'static str, Global)>,
    items: Vec<ItemFacts>,
    factions: Repute,
    decks: Decks,
    shelf: Shelf,
}

impl Setup {
    /// An install whose module `here` is `module_facts`, with the templates
    /// of a companion, a thug and a crate, two item templates and four
    /// declared globals.
    fn new(game: Game) -> Setup {
        let mut shelf = Shelf::default();
        shelf.modules.insert(here(game).into(), module_facts());
        let creature = |template: &str, tag: &str, appearance: u16, faction: u8| CreatureTemplate {
            template: template.into(),
            module: None,
            tag: tag.into(),
            conversation: tag.into(),
            appearance: Some(appearance),
            faction: Some(faction),
            flags: CreatureFlags::default(),
            name: String::new(),
        };
        shelf.creatures = vec![
            creature("p_comp0", "comp0", 7, 0),
            creature("n_thug", "thug", 9, 1),
        ];
        shelf.objects.push(ObjectTemplate {
            kind: ObjectKind::Placeable,
            template: "plc_crate".into(),
            tag: "crate_x".into(),
            appearance: None,
        });
        Setup {
            game,
            globals: vec![
                ("b_known", Global::Boolean),
                ("n_known", Global::Number),
                ("s_known", Global::String),
                ("l_known", Global::Location),
            ],
            items: vec![
                template("w_blaster", "w_blaster", 12),
                template("a_robe", "a_robe", 30),
            ],
            factions: Repute {
                rows: vec![vec![50; 5]; 5],
            },
            decks: Decks::default(),
            shelf,
        }
    }

    fn install(self) -> Install {
        Install::new(
            self.game,
            self.globals
                .into_iter()
                .map(|(name, kind)| (name.to_ascii_lowercase(), kind))
                .collect(),
            Catalog::new(self.items),
            self.factions,
            Vec::new(),
            self.decks,
            rules::rows::RowMaps::default(),
            TableRows::default(),
            Box::new(self.shelf),
        )
    }
}

// --- A synthetic save ------------------------------------------------------

/// A saved item: a GFF struct whose id is its slot's bit when worn.
fn item(slot: u32, tag: &str, base: i32) -> GffStruct {
    node(
        slot,
        vec![
            ("BaseItem", GffValue::Int(base)),
            ("Tag", text(tag)),
            ("LocalizedName", name(tag)),
            ("StackSize", GffValue::Word(1)),
            ("Charges", GffValue::Byte(0)),
            ("Plot", GffValue::Byte(0)),
            ("Dropable", GffValue::Byte(1)),
            ("Identified", GffValue::Byte(1)),
            ("NonEquippable", GffValue::Byte(0)),
        ],
    )
}

/// `fields` with each of `changes` set, replacing a field of the same label.
fn with(mut fields: Fields, changes: Fields) -> Fields {
    for (label, value) in changes {
        fields.retain(|(other, _)| *other != label);
        fields.push((label, value));
    }
    fields
}

fn position(at: [f32; 3]) -> Fields {
    vec![
        ("XPosition", float(at[0])),
        ("YPosition", float(at[1])),
        ("ZPosition", float(at[2])),
        ("XOrientation", float(1.0)),
        ("YOrientation", float(0.0)),
        ("ZOrientation", float(0.0)),
    ]
}

/// A creature standing at `at`, with hit points `[base, current, max]`.
fn creature(tag: &str, at: [f32; 3], hit: [i16; 3]) -> Fields {
    let mut fields = vec![
        ("Tag", text(tag)),
        ("HitPoints", GffValue::Short(hit[0])),
        ("CurrentHitPoints", GffValue::Short(hit[1])),
        ("MaxHitPoints", GffValue::Short(hit[2])),
        ("ForcePoints", GffValue::Short(0)),
        ("CurrentForce", GffValue::Short(0)),
        ("MaxForcePoints", GffValue::Short(0)),
    ];
    fields.extend(position(at));
    fields
}

/// A saved creature whose conversation is named as its tag, of appearance
/// `appearance` and in faction `faction`.
fn saved_creature(tag: &str, appearance: u16, faction: u16, at: [f32; 3], hit: [i16; 3]) -> Fields {
    let mut fields = creature(tag, at, hit);
    fields.extend([
        ("Appearance_Type", GffValue::Word(appearance)),
        ("Conversation", resref(tag)),
        ("FactionID", GffValue::Word(faction)),
    ]);
    fields
}

/// A saved guard, as the placement `guard` places it.
fn saved_guard(at: [f32; 3], hit: [i16; 3]) -> GffStruct {
    node(0, saved_creature("guard", 5, 2, at, hit))
}

/// A saved object that does not move, at `at`, with `more` fields.
fn still(tag: &str, at: [f32; 3], more: Fields) -> GffStruct {
    let mut fields = vec![
        ("Tag", text(tag)),
        ("X", float(at[0])),
        ("Y", float(at[1])),
        ("Z", float(at[2])),
        ("Bearing", float(0.0)),
        ("CurrentHP", GffValue::Short(10)),
        // The games write it on every placeable.
        ("GroundPile", GffValue::Byte(1)),
    ];
    fields.extend(more);
    node(0, fields)
}

/// The player character: a sheet with two classes, feats, a power and
/// skills, at `at`.
fn player(at: [f32; 3]) -> Fields {
    let mut fields = creature("", at, [20, 15, 30]);
    let byte = GffValue::Byte;
    fields.extend([
        ("FirstName", name("Tester")),
        ("Appearance_Type", GffValue::Word(5)),
        ("Gender", byte(1)),
        ("PortraitId", GffValue::Word(3)),
        ("Str", byte(14)),
        ("Dex", byte(12)),
        ("Con", byte(10)),
        ("Int", byte(16)),
        ("Wis", byte(8)),
        ("Cha", byte(18)),
        ("GoodEvil", byte(70)),
        ("Experience", GffValue::Dword(1234)),
        ("SkillPoints", byte(2)),
        (
            "ClassList",
            list(vec![
                node(
                    2,
                    vec![
                        ("Class", GffValue::Int(1)),
                        ("ClassLevel", GffValue::Short(2)),
                        (
                            "KnownList0",
                            list(vec![node(3, vec![("Spell", GffValue::Word(5))])]),
                        ),
                    ],
                ),
                node(
                    2,
                    vec![
                        ("Class", GffValue::Int(0)),
                        ("ClassLevel", GffValue::Short(3)),
                    ],
                ),
            ]),
        ),
        // Class 0 was taken first.
        (
            "LvlStatList",
            list(
                [0u8, 1]
                    .map(|class| node(0, vec![("LvlStatClass", byte(class))]))
                    .to_vec(),
            ),
        ),
        (
            "FeatList",
            list(
                [9u16, 4]
                    .map(|feat| node(1, vec![("Feat", GffValue::Word(feat))]))
                    .to_vec(),
            ),
        ),
        (
            "SkillList",
            list(
                (0u8..8)
                    .map(|rank| node(0, vec![("Rank", byte(rank))]))
                    .collect(),
            ),
        ),
        (
            "Equip_ItemList",
            list(vec![
                item(16, "w_blaster", 12),
                // A slot bit kjk does not know: the item is carried.
                item(3, "a_robe", 30),
            ]),
        ),
        ("ItemList", list(vec![item(0, "w_blaster", 12)])),
    ]);
    fields
}

/// A companion's file: tag `comp0`, as the install's template `p_comp0`.
fn companion() -> Fields {
    let mut fields = creature("comp0", [0.0; 3], [30, 30, 30]);
    fields.extend([
        ("Appearance_Type", GffValue::Word(7)),
        ("Conversation", resref("comp0")),
        ("Experience", GffValue::Dword(4000)),
    ]);
    fields
}

fn info(game: Game) -> Fields {
    let mut fields: Fields = vec![
        ("SAVEGAMENAME", text("Test save")),
        ("AREANAME", text("Test area")),
        ("LASTMODULE", text(here(game))),
        ("TIMEPLAYED", GffValue::Dword(4321)),
        ("CHEATUSED", GffValue::Byte(0)),
        ("PCAUTOSAVE", GffValue::Byte(0)),
        ("GAMEPLAYHINT", GffValue::Byte(3)),
        ("PORTRAIT0", resref("po_ptest")),
    ];
    match game {
        Game::Kotor1 => fields.push(("STORYHINT", GffValue::Byte(2))),
        _ => fields.extend([
            ("PCNAME", text("Tester")),
            ("TIMESTAMP", GffValue::Dword64(131_134_130_252_970_000)),
        ]),
    }
    fields
}

/// The booleans `booleans` with their values, the number `N_Known` as 254,
/// the string `S_Known` and the location `L_Known`.
fn globals_of(booleans: &[(&str, bool)]) -> Fields {
    let names: Vec<&str> = booleans.iter().map(|(name, _)| *name).collect();
    // The games keep 8 booleans in a byte, the first in its highest bit.
    let mut bits = vec![0u8; booleans.len().div_ceil(8)];
    for (number, _) in booleans.iter().enumerate().filter(|(_, (_, on))| *on) {
        bits[number / 8] |= 0x80 >> (number % 8);
    }
    vec![
        ("CatBoolean", catalog(&names)),
        ("ValBoolean", GffValue::Void(bits)),
        ("CatNumber", catalog(&["N_Known"])),
        ("ValNumber", GffValue::Void(vec![254])),
        ("CatLocation", catalog(&["L_Known"])),
        (
            "ValLocation",
            GffValue::Void(locations(&[[1.0, 2.0, 3.0, 0.0, 1.0, 0.0]])),
        ),
        ("CatString", catalog(&["S_Known"])),
        (
            "ValString",
            list(vec![node(0, vec![("String", text("hello"))])]),
        ),
    ]
}

/// The globals of a save of the original game, without mods: `B_Known` is
/// set.
fn globals() -> Fields {
    globals_of(&[("B_Known", true)])
}

/// A list of nodes, each with one integer field.
fn numbers(label: &'static str, values: &[i32]) -> Vec<GffStruct> {
    values
        .iter()
        .map(|&value| node(0, vec![(label, GffValue::Int(value))]))
        .collect()
}

fn availability(count: usize, available: &[usize]) -> GffValue {
    list(
        (0..count)
            .map(|n| {
                let on = u8::from(available.contains(&n));
                node(
                    0,
                    vec![
                        ("PT_NPC_AVAIL", GffValue::Byte(on)),
                        ("PT_NPC_SELECT", GffValue::Byte(on)),
                    ],
                )
            })
            .collect(),
    )
}

/// The party: the player leads, companion 0 is available and in the party.
fn party(game: Game) -> Fields {
    let mut cards = numbers("PT_PAZAAKCOUNT", &[12, 1, 3]);
    cards.extend(numbers("PT_PAZAAKCOUNT", &[0; 20]));
    cards.push(node(0, vec![("PT_PAZAAKCOUNT", GffValue::Byte(0))]));
    let member = |id: i32, leader: u8| {
        node(
            0,
            vec![
                ("PT_MEMBER_ID", GffValue::Int(id)),
                ("PT_IS_LEADER", GffValue::Byte(leader)),
            ],
        )
    };
    let journal = |plot: &str, state: i32, date: u32| {
        node(
            0,
            vec![
                ("JNL_PlotID", text(plot)),
                ("JNL_State", GffValue::Int(state)),
                ("JNL_Date", GffValue::Dword(date)),
                ("JNL_Time", GffValue::Dword(0)),
            ],
        )
    };
    let mut fields: Fields = vec![
        ("PT_PCNAME", text("Tester")),
        ("PT_GOLD", GffValue::Dword(1752)),
        ("PT_XP_POOL", GffValue::Dword(0)),
        ("PT_PLAYEDSECONDS", GffValue::Dword(4321)),
        ("PT_CONTROLLED_NP", GffValue::Int(-1)),
        ("PT_SOLOMODE", GffValue::Byte(1)),
        ("PT_CHEAT_USED", GffValue::Byte(0)),
        ("PT_NUM_MEMBERS", GffValue::Byte(1)),
        ("PT_MEMBERS", list(vec![member(0, 0)])),
        ("PT_AISTATE", GffValue::Int(0)),
        ("PT_FOLLOWSTATE", GffValue::Int(0)),
        (
            "GlxyMap",
            child(
                0,
                vec![
                    ("GlxyMapNumPnts", GffValue::Int(16)),
                    ("GlxyMapPlntMsk", GffValue::Dword(0x0004_0006)),
                    ("GlxyMapSelPnt", GffValue::Int(2)),
                ],
            ),
        ),
        ("PT_PAZAAKCARDS", list(cards)),
        ("PT_PAZSIDELIST", list(numbers("PT_PAZSIDECARD", &[-1; 10]))),
        (
            "PT_TUT_WND_SHOWN",
            GffValue::Void(vec![0xfd, 0x01, 0, 0, 0, 0]),
        ),
        (
            "JNL_Entries",
            list(vec![
                journal("Later_Quest", 20, 9),
                journal("First_Quest", 10, 2),
            ]),
        ),
    ];
    match game {
        Game::Kotor1 => fields.push(("PT_AVAIL_NPCS", availability(9, &[0]))),
        _ => fields.extend([
            ("PT_ITEM_COMPONEN", GffValue::Dword(100)),
            ("PT_ITEM_CHEMICAL", GffValue::Dword(6)),
            ("PT_AVAIL_NPCS", availability(12, &[0])),
            ("PT_INFLUENCE", list(numbers("PT_NPC_INFLUENCE", &[58; 12]))),
            ("PT_NUM_PUPPETS", GffValue::Byte(0)),
            ("PT_PUPPETS", list(vec![])),
            ("PT_AVAIL_PUPS", list(vec![])),
            (
                "PT_COST_MULT_LIS",
                list(vec![node(
                    0,
                    vec![
                        ("PT_COST_MULT_VAL", float(1.0)),
                        ("PT_DISABLEMAP", GffValue::Int(1)),
                    ],
                )]),
            ),
        ]),
    }
    fields
}

/// A saved map 3 wide and 1 high, a grid of 4 by 2 cells in one word, with
/// the cell (1, 0) explored.
fn area_map() -> (&'static str, GffValue) {
    (
        "AreaMap",
        child(
            0,
            vec![
                ("AreaMapResX", GffValue::Int(3)),
                ("AreaMapResY", GffValue::Int(1)),
                ("AreaMapDataSize", GffValue::Dword(4)),
                (
                    "AreaMapData",
                    GffValue::Void(0b10u32.to_le_bytes().to_vec()),
                ),
            ],
        ),
    )
}

/// The area as `module_facts` places it, untouched.
fn area() -> Fields {
    vec![
        (
            "Creature List",
            list(vec![saved_guard([20.0, 0.0, 0.0], [10, 10, 10])]),
        ),
        (
            "Door List",
            list(vec![still(
                "door_a",
                [10.0, 0.0, 0.0],
                vec![("Locked", GffValue::Byte(1))],
            )]),
        ),
        (
            "Placeable List",
            list(vec![still("chest", [5.0, 5.0, 0.0], vec![])]),
        ),
        (
            "TriggerList",
            list(vec![
                node(0, position([3.0, 3.0, 0.0])[..3].to_vec()).with_tag("trap_a"),
            ]),
        ),
        area_map(),
    ]
}

trait Tagged {
    fn with_tag(self, tag: &str) -> GffStruct;
}

impl Tagged for GffStruct {
    fn with_tag(mut self, tag: &str) -> GffStruct {
        self.fields.extend(node(0, vec![("Tag", text(tag))]).fields);
        self
    }
}

/// A synthetic save of a game. Each field is a part a test may change
/// before the save is built.
struct Save {
    /// The module the party stands in, at first `here`.
    here: String,
    info: Fields,
    globals: Fields,
    party: Fields,
    player: Fields,
    area: Fields,
    companions: Vec<(u32, Fields)>,
    inventory: Vec<GffStruct>,
    /// `repute.fac`'s standings: who, of whom, how.
    standings: Vec<(u32, u32, u32)>,
    /// Other modules visited, each with its area.
    visited: Vec<(&'static str, Fields)>,
    /// An autosave's `pifo.ifo` player.
    pifo: Option<Fields>,
    /// `pc.utc`, which the game writes while a companion is in control.
    pc: Option<Fields>,
}

impl Save {
    fn new(game: Game) -> Save {
        Save {
            here: here(game).into(),
            info: info(game),
            globals: globals(),
            party: party(game),
            player: player([2.0, 2.0, 0.0]),
            area: area(),
            companions: vec![(0, companion())],
            inventory: vec![item(0, "a_robe", 30)],
            standings: Vec::new(),
            visited: Vec::new(),
            pifo: None,
            pc: None,
        }
    }

    /// Puts the party in module `module`, with the default area.
    fn stand_in(&mut self, module: &str) {
        self.here = module.into();
        self.info = with(self.info.clone(), vec![("LASTMODULE", text(module))]);
    }

    /// Adds the booleans `names`, unset, to the globals.
    fn add_globals(&mut self, names: &[&str]) {
        let mut booleans = vec![("B_Known", true)];
        booleans.extend(names.iter().map(|name| (*name, false)));
        self.globals = globals_of(&booleans);
    }

    fn module(&self, area: Fields, primary: Option<&Fields>) -> Inner {
        let players = primary
            .map(|player| {
                let mut player = player.clone();
                player.push(("Mod_IsPrimaryPlr", GffValue::Byte(1)));
                node(0xBEAD, player)
            })
            .into_iter()
            .collect();
        let ifo = gff(
            b"IFO ",
            vec![
                ("Mod_PlayerList", list(players)),
                var_table(&[1], &[]),
                ("EventQueue", list(vec![])),
            ],
        );
        Inner::Module(
            ErfKind::Mod,
            vec![
                entry("module", ResType::IFO, ifo),
                entry("area01", ResType::GIT, gff(b"GIT ", area)),
                entry("area01", ResType::ARE, gff(b"ARE ", vec![])),
            ],
        )
    }

    fn synthetic(&self) -> Synthetic {
        let mut game = vec![(
            self.here.clone(),
            ResType::SAV,
            self.module(self.area.clone(), Some(&self.player)),
        )];
        for (name, area) in &self.visited {
            game.push((
                name.to_string(),
                ResType::SAV,
                self.module(area.clone(), None),
            ));
        }
        for (number, fields) in &self.companions {
            game.push((
                format!("availnpc{number}"),
                ResType::UTC,
                Inner::Bytes(utc(fields.clone())),
            ));
        }
        if let Some(pc) = &self.pc {
            game.push(("pc".into(), ResType::UTC, Inner::Bytes(utc(pc.clone()))));
        }
        let standing = |&(from, to, value): &(u32, u32, u32)| {
            node(
                0,
                vec![
                    ("FactionID1", GffValue::Dword(from)),
                    ("FactionID2", GffValue::Dword(to)),
                    ("FactionRep", GffValue::Dword(value)),
                ],
            )
        };
        game.extend([
            (
                "inventory".to_string(),
                ResType::RES,
                Inner::Bytes(gff(
                    b"INV ",
                    vec![("ItemList", list(self.inventory.clone()))],
                )),
            ),
            (
                "repute".to_string(),
                ResType::FAC,
                Inner::Bytes(gff(
                    b"FAC ",
                    vec![
                        ("FactionList", list(vec![])),
                        (
                            "RepList",
                            list(self.standings.iter().map(standing).collect()),
                        ),
                    ],
                )),
            ),
        ]);
        let mut files = vec![
            ("savenfo.res".to_string(), gff(b"NFO ", self.info.clone())),
            (
                "GLOBALVARS.res".to_string(),
                gff(b"GVT ", self.globals.clone()),
            ),
            (
                "PARTYTABLE.res".to_string(),
                gff(b"PT  ", self.party.clone()),
            ),
            ("Screen.tga".to_string(), tga(4, 2)),
        ];
        if let Some(player) = &self.pifo {
            let player = node(0xBEAD, player.clone());
            files.push((
                "pifo.ifo".to_string(),
                gff(b"IFO ", vec![("Mod_PlayerList", list(vec![player]))]),
            ));
        }
        Synthetic {
            files,
            game_kind: ErfKind::Mod,
            game,
        }
    }

    fn translate(&self, install: &Install) -> Translation {
        translate(&self.synthetic(), install)
    }
}

fn translate(synthetic: &Synthetic, install: &Install) -> Translation {
    save_import::translate(&synthetic.read(), install)
}

/// The translation of the default save of `game` with `change` made to it.
fn translated(game: Game, change: impl FnOnce(&mut Save)) -> Translation {
    translated_with(Setup::new(game), change)
}

/// The translation into `setup`'s install of the default save of its game
/// with `change` made to it.
fn translated_with(setup: Setup, change: impl FnOnce(&mut Save)) -> Translation {
    let mut save = Save::new(setup.game);
    change(&mut save);
    save.translate(&setup.install())
}

fn has(translation: &Translation, fact: impl Fn(&Fact) -> bool) -> bool {
    translation.report.facts.iter().any(fact)
}

fn key(index: u32, kind: &str, tag: &str) -> OriginKey {
    OriginKey {
        index,
        template: tag.into(),
        kind: kind.into(),
        tag: tag.into(),
    }
}

// --- The whole save --------------------------------------------------------

#[test]
fn vanilla_save_translates_whole() {
    approved_tests::init_stage_plugins();
    for game in GAMES {
        let translation = translated(game, |_| {});
        let report = &translation.report;
        assert_eq!(report.refusal, None, "{game:?}:\n{report}");
        assert_eq!(report.game, Some(game.key()));
        let story = &translation.story;
        assert_eq!(story.schema, saves::STORY_SCHEMA);
        assert_eq!(story.game, game.key());
        assert_eq!(story.place.module, here(game));
        assert_eq!(story.party.len(), 2, "the player and companion 0");
        assert_eq!(story.leader, "player0");
        assert!(story.visited.contains_key(here(game)));
        assert_eq!(translation.header.name, imported_name(game));
        // A module as the install places it has nothing to bring over. Its
        // closed chest is listed only as a kjk story lists every door and
        // placeable whose state is not 0.
        let module = &story.visited[here(game)];
        assert_eq!(module.destroyed, Vec::new());
        assert_eq!(
            module.doors,
            vec![(key(1, "placeable", "chest"), look::CLOSED, lock::PLACED)]
        );
        assert_eq!(module.creatures, Vec::new());
        assert_eq!(module.roster.len(), module_facts().placements.len());
        // The report renders as plain text, grouped, with its warnings marked.
        let text = report.to_string();
        for line in ["Brought over as it was", "Not brought over"] {
            assert!(text.contains(line), "{game:?}: {line}\n{text}");
        }
        assert!(has(&translation, |fact| matches!(fact, Fact::Calendar)));
    }
}

// --- Each mapping table ----------------------------------------------------

#[test]
fn globals_taken_by_name() {
    approved_tests::init_stage_plugins();
    for game in GAMES {
        let mut setup = Setup::new(game);
        setup.globals.push(("B_Unset", Global::Boolean));
        let translation = translated_with(setup, |save| {
            save.globals = globals_of(&[("B_Known", true), ("b_unset", false)]);
        });
        let globals = &translation.story.globals;
        assert_eq!(
            globals.booleans,
            BTreeMap::from([("b_known".into(), true), ("b_unset".into(), false)])
        );
        assert_eq!(globals.numbers, BTreeMap::from([("n_known".into(), -2)]));
        assert_eq!(
            globals.strings,
            BTreeMap::from([("s_known".into(), "hello".into())])
        );
        assert_eq!(
            globals.places,
            BTreeMap::from([("l_known".into(), ([1.0, 2.0, 3.0], 90.0))])
        );
    }
}

#[test]
fn party_table_facts() {
    approved_tests::init_stage_plugins();
    for game in GAMES {
        let story = translated(game, |_| {}).story;
        assert_eq!(story.gold, 1752);
        assert!(story.solo);
        assert_eq!(story.tutorials, vec![0xfd, 0x01], "trailing zeros trimmed");
        assert_eq!(story.galaxy.available, vec![1, 2]);
        assert_eq!(story.galaxy.selectable, vec![2]);
        assert_eq!(story.galaxy.selected, Some(2));
        assert_eq!(
            story.journal,
            vec![("first_quest".into(), 10), ("later_quest".into(), 20)],
            "by date, lowercase"
        );
        let tsl = game == Game::Kotor2;
        assert_eq!(
            (story.components, story.chemicals),
            if tsl { (100, 6) } else { (0, 0) }
        );
        assert_eq!(story.no_map, tsl);
        assert_eq!(story.party[1].influence, tsl.then_some(58));
    }
}

#[test]
fn character_sheet_and_points() {
    approved_tests::init_stage_plugins();
    for game in GAMES {
        let translation = translated(game, |_| {});
        let player = &translation.story.party[0];
        assert_eq!(player.name, "Tester");
        assert_eq!(player.classes, vec![(0, 3), (1, 2)], "in the order taken");
        assert_eq!(player.level, 5);
        assert_eq!(player.abilities, [14, 12, 10, 16, 8, 18]);
        assert_eq!(player.skills, [0, 1, 2, 3, 4, 5, 6, 7]);
        assert_eq!(player.feats, vec![4, 9]);
        assert_eq!(player.powers, vec![5]);
        // 30 + 15 - 20 hit points, in hundredths. No Force points.
        assert_eq!((player.hp, player.max_hp), (2500, 30));
        assert_eq!((player.fp, player.max_fp), (0, 0));
        assert_eq!(player.alignment, 70);
        assert_eq!(player.xp, 1234);
        assert_eq!(player.unspent, 2);
        assert_eq!(
            (player.appearance, player.gender, player.portrait),
            (5, 1, 3)
        );
        let companion = &translation.story.party[1];
        assert_eq!(companion.template, "p_comp0");
        assert_eq!(companion.npc, Some(0));
        assert_eq!(companion.xp, 0, "companions use the party's XP");
        assert!(has(&translation, |fact| matches!(fact, Fact::CompanionXp)));
    }
}

/// While companion 0 is in control, the party's XP is the companion's, and
/// the player character's own waits in `switched_xp`.
#[test]
fn experience_while_a_companion_is_in_control() {
    approved_tests::init_stage_plugins();
    let game = Game::Kotor2;
    let translation = translated(game, |save| {
        save.party = with(
            save.party.clone(),
            vec![("PT_CONTROLLED_NP", GffValue::Int(0))],
        );
        save.pc = Some(with(
            save.player.clone(),
            vec![("Experience", GffValue::Dword(5000))],
        ));
        save.player = with(companion(), position([2.0, 2.0, 0.0]));
    });
    let story = &translation.story;
    assert_eq!(translation.report.refusal, None, "{}", translation.report);
    assert_eq!(story.switched, Some(0));
    assert_eq!(story.switched_xp, Some(5000));
    assert_eq!(story.party[0].xp, 4000);
    assert_eq!(story.party[0].name, "Tester");
}

/// kjk grants a companion of KOTOR 2 the feats of the companion's own
/// column of `feat.2da` up to the companion's level. The report names the
/// companion and each feat of that column that the save lacks, by the
/// feat's name in the game, or by its row where the install names none. A
/// companion with every such feat, and a companion of K1, whose `feat.2da`
/// has no such columns, get no line.
#[test]
fn companion_feats_kjk_grants() {
    approved_tests::init_stage_plugins();
    let unarmed = |level: u8| (level, 210 + u16::from(level) / 4);
    let cases = [
        (
            Game::Kotor2,
            &[211][..],
            Some(vec!["Unarmed Specialist II", "feat number 213"]),
        ),
        (Game::Kotor2, &[211, 212, 213][..], None),
        (Game::Kotor1, &[211][..], None),
    ];
    for (game, known, wanted) in cases {
        let mut install = Setup::new(game).install();
        if game == Game::Kotor2 {
            install.classes.companions.insert(
                0,
                CompanionFeats {
                    granted: [4, 8, 12, 16].map(unarmed).to_vec(),
                    forbidden: Vec::new(),
                },
            );
        }
        install.feat_names = BTreeMap::from([
            (211, "Unarmed Specialist I".to_string()),
            (212, "Unarmed Specialist II".to_string()),
        ]);
        let mut save = Save::new(game);
        let feats = known
            .iter()
            .map(|&feat| node(1, vec![("Feat", GffValue::Word(feat))]))
            .collect();
        let class = node(
            2,
            vec![
                ("Class", GffValue::Int(0)),
                ("ClassLevel", GffValue::Short(12)),
            ],
        );
        save.companions[0].1 = with(
            companion(),
            vec![("ClassList", list(vec![class])), ("FeatList", list(feats))],
        );
        let translation = save.translate(&install);
        let found: Vec<&Fact> = translation
            .report
            .facts
            .iter()
            .filter(|fact| matches!(fact, Fact::CompanionFeats { .. }))
            .collect();
        let wanted = wanted.map(|names| Fact::CompanionFeats {
            npc: 0,
            level: 12,
            feats: names.iter().map(|name| name.to_string()).collect(),
        });
        assert_eq!(
            found,
            wanted.iter().collect::<Vec<_>>(),
            "{game:?} {known:?}"
        );
        if let Some(fact) = &wanted {
            let who = translation.report.names.companion(0);
            assert_eq!(
                translation.report.line(fact).to_string(),
                format!(
                    "{who} learns Unarmed Specialist II and feat number 213 in kjk. kjk grants each companion the feats of the companion's own feat list once the companion reaches the level that the list names. {who} is level 12 in your save and did not have these feats yet."
                )
            );
        }
    }
}

#[test]
fn items_and_equipment() {
    approved_tests::init_stage_plugins();
    for game in GAMES {
        let translation = translated(game, |save| {
            let plot_thing = || {
                node(
                    0,
                    with(
                        item(0, "plot_thing", 99).fields_vec(),
                        vec![("Plot", GffValue::Byte(1))],
                    ),
                )
            };
            save.player = with(
                save.player.clone(),
                vec![(
                    "ItemList",
                    list(vec![
                        node(
                            0,
                            with(
                                item(0, "w_blaster", 12).fields_vec(),
                                vec![("StackSize", GffValue::Word(0))],
                            ),
                        ),
                        plot_thing(),
                        plot_thing(),
                    ]),
                )],
            );
        });
        let story = &translation.story;
        let held: Vec<(&str, Option<u8>, u16)> = story.items["player0"]
            .iter()
            .map(|item| (item.template.as_str(), item.slot, item.stack))
            .collect();
        // The blaster in the right hand (bit 16, slot 4), the robe of an
        // unknown slot carried, and a stack of 0 held to 1.
        assert_eq!(
            held,
            vec![
                ("w_blaster", Some(4), 1),
                ("a_robe", None, 1),
                ("w_blaster", None, 1)
            ]
        );
        // Every flag of an item is brought over. Only a store's stock never
        // runs out.
        assert_eq!(story.items["party"][0], kept("a_robe", false));
        // Both copies of the unknown plot item share one fact.
        let facts = &translation.report.facts;
        let unknown: Vec<&Fact> = facts
            .iter()
            .filter(|fact| matches!(fact, Fact::UnknownItem { .. }))
            .collect();
        assert_eq!(
            unknown,
            vec![&Fact::UnknownItem {
                name: "plot_thing".into(),
                tag: "plot_thing".into(),
                plot: true,
                copies: 2,
            }]
        );
        assert_eq!(
            translation.report.line(unknown[0]).to_string(),
            "kjk's install has no item with the tag plot_thing, so the import left out both copies of it. It is a plot item, so a quest may need it."
        );
        assert!(facts.iter().any(|fact| matches!(
            fact,
            Fact::Clamped {
                value: 0,
                to: 1,
                ..
            }
        )));
        assert!(
            translation
                .report
                .warnings()
                .any(|fact| matches!(fact, Fact::UnknownItem { .. }))
        );
    }
}

trait FieldsOf {
    fn fields_vec(self) -> Fields;
}

impl FieldsOf for GffStruct {
    /// The fields again as a builder's list. Only the labels the builders
    /// use come back.
    fn fields_vec(self) -> Fields {
        const LABELS: [&str; 9] = [
            "BaseItem",
            "Tag",
            "LocalizedName",
            "StackSize",
            "Charges",
            "Plot",
            "Dropable",
            "Identified",
            "NonEquippable",
        ];
        self.fields
            .into_iter()
            .filter_map(|field| {
                let label = LABELS
                    .iter()
                    .find(|label| label.as_bytes() == field.label)?;
                Some((*label, field.value))
            })
            .collect()
    }
}

/// A saved item with a name of strref `strref`.
fn named(tag: &str, base: i32, strref: u32) -> GffStruct {
    let mut item = item(0, tag, base);
    item.fields.retain(|field| field.label != b"LocalizedName");
    item.fields.extend(
        node(
            0,
            vec![(
                "LocalizedName",
                GffValue::LocString(LocString {
                    strref,
                    strings: Vec::new(),
                }),
            )],
        )
        .fields,
    );
    item
}

/// Templates found by name, by tag among modules' own, and ties.
#[test]
fn item_templates_and_ties() {
    approved_tests::init_stage_plugins();
    let game = Game::Kotor2;
    let own = |module: &str, resref: &str, tag: &str, strref: u32| ItemFacts {
        name: strref,
        ..template(&fmt_odyssey::own_template(resref, module), tag, 50)
    };
    let mut setup = Setup::new(game);
    setup.shelf.own_items.insert(
        "201aaa".into(),
        vec![
            own("201aaa", "pad_a", "datapad_x", 100),
            own("201aaa", "keycard", "keycard", 7),
            own("201aaa", "lev_key", "lev_key", 1),
        ],
    );
    setup.shelf.own_items.insert(
        "202bbb".into(),
        vec![
            own("202bbb", "pad_b", "datapad_x", 200),
            own("202bbb", "keycard", "keycard", 7),
        ],
    );
    let install = setup.install();
    let mut save = Save::new(game);
    save.inventory = vec![
        named("datapad_x", 50, 200),
        named("keycard", 50, 7),
        named("lev_key", 50, 1),
    ];
    let translation = save.translate(&install);
    let templates: Vec<String> = translation.story.items["party"]
        .iter()
        .map(|item| item.template.clone())
        .collect();
    let own = fmt_odyssey::own_template;
    assert_eq!(
        templates,
        vec![
            own("pad_b", "202bbb"),
            own("keycard", "201aaa"),
            own("lev_key", "201aaa")
        ]
    );
    // The datapads differ in name: a tie, reported. The two keycards are
    // copies equal apart from their module: no tie.
    let ties = |report: &Report| -> Vec<Fact> {
        report
            .facts
            .iter()
            .filter(|fact| matches!(fact, Fact::ItemTie { .. }))
            .cloned()
            .collect()
    };
    assert_eq!(
        ties(&translation.report),
        vec![Fact::ItemTie {
            tag: "datapad_x".into(),
            chosen: vec![own("pad_b", "202bbb")],
            others: vec![own("pad_a", "201aaa")],
        }]
    );
    // Copies of one tag that fit different templates share one line.
    save.inventory
        .extend([named("datapad_x", 50, 100), named("datapad_x", 50, 200)]);
    let report = save.translate(&install).report;
    let ties = ties(&report);
    assert_eq!(
        ties,
        vec![Fact::ItemTie {
            tag: "datapad_x".into(),
            chosen: vec![own("pad_b", "202bbb"), own("pad_a", "201aaa")],
            others: vec![],
        }]
    );
    assert_eq!(
        report.line(&ties[0]).to_string(),
        "The copies of the item \"datapad_x\" in your save are not all the same, and kjk's install has 2 different items that match them. The import gave each copy the item most like it, so their properties or their value may differ from the copies in your save (the import chose pad_b of 202bbb and pad_a of 201aaa)."
    );
}

#[test]
fn pazaak_cards_less_the_starting_deck() {
    approved_tests::init_stage_plugins();
    for game in GAMES {
        let card = |variation| Card::of(variation).expect("a card");
        let mut setup = Setup::new(game);
        setup.decks = Decks {
            // Row 0, which every player has, holds ten +1 cards.
            rows: vec![[card(PAZAAK_CARDS[0]); sim::pazaak::SIDE_DECK]],
            cards: BTreeMap::from([
                ("pazaak_p1".into(), card(PAZAAK_CARDS[0])),
                ("pazaak_p2".into(), card(PAZAAK_CARDS[1])),
            ]),
        };
        let translation = Save::new(game).translate(&setup.install());
        let cards: Vec<StoryItem> = translation.story.items["party"]
            .iter()
            .filter(|item| item.template.starts_with("pazaak"))
            .cloned()
            .collect();
        // 12 + 1 cards and 3 of a card without a template: 2 + 1 remain.
        let stacks: Vec<(&str, u16)> = cards
            .iter()
            .map(|item| (item.template.as_str(), item.stack))
            .collect();
        assert_eq!(stacks, vec![("pazaak_p1", 2), ("pazaak_p2", 1)]);
    }
}

#[test]
fn reputation_as_changes_against_the_table() {
    approved_tests::init_stage_plugins();
    for game in GAMES {
        let mut setup = Setup::new(game);
        setup.factions.rows[1][2] = 0;
        setup.factions.rows[2][1] = 100;
        let mut save = Save::new(game);
        save.standings = vec![
            // Faction 1 regards faction 2 at 30: 30 more than the table.
            (1, 2, 30),
            // As the table has it: no change.
            (2, 1, 100),
            // Faction 3's view of the player wins over the player's view.
            (3, 0, 80),
            (0, 3, 20),
            // A faction the install lacks.
            (1, 9, 10),
        ];
        let translation = save.translate(&setup.install());
        assert_eq!(translation.story.standings, vec![(0, 3, 30), (1, 2, 30)]);
        assert!(
            translation
                .report
                .facts
                .contains(&Fact::UnknownFaction { faction: 9 })
        );
    }
}

/// kjk's grid of 6 by 2 cells over a saved map 3 wide: each kjk cell takes
/// the game's cell under its middle.
#[test]
fn explored_map_in_kjk_grid() {
    approved_tests::init_stage_plugins();
    for game in GAMES {
        let translation = translated(game, |_| {});
        let [grid] = translation.explored.as_slice() else {
            panic!("{game:?}: one module's map");
        };
        let explored: Vec<[usize; 2]> = (0..2)
            .flat_map(|row| (0..6).map(move |column| [column, row]))
            .filter(|&[column, row]| grid.explored(column, row))
            .collect();
        assert_eq!(explored, vec![[2, 0], [3, 0], [2, 1], [3, 1]]);
        // A map of another width starts unexplored.
        let mut setup = Setup::new(game);
        let module = setup.shelf.modules.get_mut(here(game)).expect("the module");
        module.map_res_x = Some(4);
        let translation = Save::new(game).translate(&setup.install());
        assert!(translation.explored.is_empty());
        assert!(translation.report.facts.contains(&Fact::MapWidth {
            module: here(game).into(),
            saved: 3,
            install: 4,
        }));
    }
}

/// An autosave arrives at its start waypoint, or at the module's entry
/// point when it names none.
#[test]
fn autosave_arrives_at_its_waypoint() {
    approved_tests::init_stage_plugins();
    for game in GAMES {
        for (waypoint, at, facing, at_waypoint) in [
            ("Start_Point", [1.0, 1.0, 0.0], 90.0, true),
            ("*", [7.0, 8.0, 0.0], 45.0, false),
        ] {
            let translation = translated(game, |save| {
                save.info = with(
                    save.info.clone(),
                    vec![
                        ("PCAUTOSAVE", GffValue::Byte(1)),
                        (
                            "AUTOSAVEPARAMS",
                            child(
                                0,
                                vec![
                                    ("STARTWAYPOINT", text(waypoint)),
                                    ("MOVIE1", resref("intro")),
                                ],
                            ),
                        ),
                    ],
                );
                save.pifo = Some(save.player.clone());
            });
            let place = &translation.story.place;
            assert_eq!(
                place.position,
                save_import::box_of(at),
                "{game:?} {waypoint}"
            );
            assert_eq!((place.facing, place.at_waypoint), (facing, at_waypoint));
            assert_eq!(place.waypoint, "start_point");
            let facts = &translation.report.facts;
            assert!(facts.contains(&Fact::Movies { count: 1 }));
            assert!(facts.contains(&Fact::Arrival {
                module: here(game).into(),
                waypoint: at_waypoint.then(|| "start_point".into()),
            }));
        }
    }
}

// --- Matching saved objects with placements ---------------------------------

/// The module of the matching tests: three guards, a second door, a
/// locker, a store, two encounters, and a placement each that a mod and
/// that kjk added.
fn matching_facts() -> ModuleFacts {
    let mut facts = module_facts();
    facts.placements.extend([
        guard([30.0, 0.0, 0.0]),
        guard([40.0, 0.0, 0.0]),
        placed(ObjectKind::Door, "door_b", [12.0, 0.0, 0.0]),
        Placed {
            mod_added: true,
            ..placed(ObjectKind::Placeable, "crate_mod", [50.0, 0.0, 0.0])
        },
        Placed {
            kjk_added: true,
            ..placed(ObjectKind::Placeable, "crate_kjk", [60.0, 0.0, 0.0])
        },
        placed(ObjectKind::Placeable, "locker", [8.0, 0.0, 0.0]),
        placed(ObjectKind::Store, "shop", [70.0, 0.0, 0.0]),
        Placed {
            active: true,
            ..placed(ObjectKind::Encounter, "enc_a", [80.0, 0.0, 0.0])
        },
        Placed {
            active: true,
            ..placed(ObjectKind::Encounter, "enc_b", [85.0, 0.0, 0.0])
        },
    ]);
    facts
}

/// An encounter's saved state: active, started, alive, resets done, most
/// resets, and the day it last set off.
fn saved_encounter(
    tag: &str,
    at: [f32; 3],
    state: [u8; 2],
    counts: [i32; 3],
    day: u32,
) -> GffStruct {
    still(
        tag,
        at,
        vec![
            ("Active", GffValue::Byte(state[0])),
            ("Started", GffValue::Byte(state[1])),
            ("NumberSpawned", GffValue::Int(counts[0])),
            ("CurrentSpawns", GffValue::Int(counts[1])),
            ("Respawns", GffValue::Int(counts[2])),
            ("Reset", GffValue::Byte(1)),
            ("LastSpawnDay", GffValue::Dword(day)),
            ("LastSpawnTime", GffValue::Dword(0)),
            ("Difficulty", GffValue::Int(4)),
            // The games write it without setting it.
            ("Exhausted", GffValue::Byte(48)),
        ],
    )
}

/// The area of the matching tests.
/// - Door A is open and unlocked. Door B was bashed.
/// - The chest is open and holds a blaster. The locker was emptied.
/// - Of the guards of the same tag, one stands hurt at its place, one moved
///   a metre, and the third is gone.
/// - A thug that a script made carries a blaster.
/// - A body bag holds a robe. A crate and a box that a script made are no
///   placements, and the install has no template for the box.
/// - The shop sells blasters without end.
/// - Encounter A ran out and waits to reset. Encounter B is as placed.
fn matching_area() -> Fields {
    let has_items = |items: Vec<GffStruct>| -> Fields {
        vec![
            ("HasInventory", GffValue::Byte(1)),
            ("ItemList", list(items)),
        ]
    };
    let mut thug = saved_creature("thug", 9, 3, [33.3334, 1.0, 0.0], [12, 6, 12]);
    thug.push(("ItemList", list(vec![item(0, "w_blaster", 12)])));
    let mut bag = has_items(vec![item(0, "a_robe", 30)]);
    bag.push(("IsBodyBag", GffValue::Byte(1)));
    let mut chest = has_items(vec![item(0, "w_blaster", 12)]);
    chest.push(("Open", GffValue::Byte(1)));
    let mut stock = item(0, "w_blaster", 12);
    stock
        .fields
        .extend(node(0, vec![("Infinite", GffValue::Byte(1))]).fields);
    vec![
        (
            "Creature List",
            list(vec![
                saved_guard([20.0, 0.0, 0.0], [10, 5, 10]),
                saved_guard([29.0, 0.0, 0.0], [10, 10, 10]),
                node(0, thug),
            ]),
        ),
        (
            "Door List",
            list(vec![
                still(
                    "door_a",
                    [10.0, 0.0, 0.0],
                    vec![("OpenState", GffValue::Byte(1)), var_table(&[1], &[])],
                ),
                still(
                    "door_b",
                    [12.0, 0.0, 0.0],
                    vec![("CurrentHP", GffValue::Short(-3))],
                ),
            ]),
        ),
        (
            "Placeable List",
            list(vec![
                still("chest", [5.0, 5.0, 0.0], chest),
                still("bodybag", [6.0, 6.0, 0.0], bag),
                still("spawned_box", [7.0, 7.0, 0.0], vec![]),
                still(
                    "crate_x",
                    [7.5, 7.5, 0.0],
                    vec![("Locked", GffValue::Byte(1))],
                ),
                still("locker", [8.0, 0.0, 0.0], has_items(vec![])),
            ]),
        ),
        (
            "TriggerList",
            list(vec![still("trap_a", [3.0, 3.0, 0.0], vec![])]),
        ),
        (
            "StoreList",
            list(vec![still(
                "shop",
                [70.0, 0.0, 0.0],
                vec![("ItemList", list(vec![stock]))],
            )]),
        ),
        (
            "Encounter List",
            list(vec![
                saved_encounter("enc_a", [80.0, 0.0, 0.0], [0, 0], [0, 1, 2], 5),
                saved_encounter("enc_b", [85.0, 0.0, 0.0], [1, 0], [0, 0, 2], 0),
            ]),
        ),
    ]
}

fn matched(game: Game, facts: ModuleFacts) -> Translation {
    let mut setup = Setup::new(game);
    setup.shelf.modules.insert(here(game).into(), facts);
    translated_with(setup, |save| save.area = matching_area())
}

/// A story item of `template` as the save's `item` builds it.
fn kept(template: &str, infinite: bool) -> StoryItem {
    StoryItem {
        template: template.into(),
        stack: 1,
        plot: Some(false),
        droppable: Some(true),
        identified: Some(true),
        non_equippable: Some(false),
        infinite: Some(infinite),
        ..StoryItem::default()
    }
}

#[test]
fn matching_moved_creatures_bags_bashed_doors_and_mods() {
    approved_tests::init_stage_plugins();
    for game in GAMES {
        let translation = matched(game, matching_facts());
        let module = &translation.story.visited[here(game)];
        // The third guard and the bashed door are destroyed. The placements
        // a mod and kjk added are not, though nothing matched them.
        assert_eq!(
            module.destroyed,
            vec![key(6, "creature", "guard"), key(7, "door", "door_b")]
        );
        assert_eq!(
            module.doors,
            vec![
                (key(0, "door", "door_a"), 1, lock::UNLOCKED),
                (key(1, "placeable", "chest"), look::OPEN, lock::PLACED),
            ]
        );
        assert_eq!(module.locals, vec![(key(0, "door", "door_a"), 0, 0, 1)]);
        assert_eq!(
            module.creatures,
            vec![
                StoryCreature {
                    key: key(2, "creature", "guard"),
                    hp: Some(500),
                    ..StoryCreature::default()
                },
                StoryCreature {
                    key: key(5, "creature", "guard"),
                    at: Some(([29.0, 0.0, 0.0], 0.0)),
                    ..StoryCreature::default()
                },
            ]
        );
        let facts = &translation.report.facts;
        // The install names no mod, so the save's game cannot have had it.
        assert!(facts.contains(&Fact::ModPlacements {
            by: None,
            modules: vec![here(game).into()],
            count: 1,
        }));
        assert!(!has(&translation, |fact| matches!(
            fact,
            Fact::PartlyReset { .. }
        )));
    }
}

/// Containers, empty ones too, and stores keep their items. Only the
/// encounter that play woke is kept.
#[test]
fn matching_contents_stores_and_encounters() {
    approved_tests::init_stage_plugins();
    for game in GAMES {
        let translation = matched(game, matching_facts());
        let module = &translation.story.visited[here(game)];
        assert_eq!(
            module.contents,
            vec![
                (key(1, "placeable", "chest"), vec![kept("w_blaster", false)]),
                (key(10, "placeable", "locker"), vec![]),
            ]
        );
        assert_eq!(
            module.stores,
            vec![(key(11, "store", "shop"), vec![kept("w_blaster", true)])]
        );
        assert_eq!(
            module.encounters,
            vec![StoryEncounter {
                key: key(12, "encounter", "enc_a"),
                active: false,
                started: false,
                respawns: 2,
                current_spawns: 1,
                difficulty: 4,
                number_spawned: 0,
                list: Vec::new(),
                resetting: true,
            }]
        );
        let facts = &translation.report.facts;
        assert!(facts.contains(&Fact::EncounterMemory {
            count: 1,
            resetting: 1
        }));
        assert!(facts.contains(&Fact::Objects {
            containers: 2,
            stores: 1,
            made: 3,
            encounters: 1,
        }));
    }
}

/// The objects scripts made: a creature from its template, a crate from
/// the template with its tag, and the body bag as kjk's remains. The box
/// has no template, and the report says so.
#[test]
fn matching_objects_scripts_made() {
    approved_tests::init_stage_plugins();
    for game in GAMES {
        let translation = matched(game, matching_facts());
        let module = &translation.story.visited[here(game)];
        let made = |kind: &str, template: &str, tag: &str, position: [f32; 3]| StorySpawned {
            kind: kind.into(),
            template: template.into(),
            tag: tag.into(),
            position,
            ..StorySpawned::default()
        };
        assert_eq!(
            module.spawned,
            vec![
                StorySpawned {
                    hp: Some(600),
                    faction: Some(3),
                    ..made("creature", "n_thug", "thug", [33.333, 1.0, 0.0])
                },
                StorySpawned {
                    state: look::DEFAULT,
                    lock: lock::LOCKED,
                    ..made("placeable", "plc_crate", "crate_x", [7.5, 7.5, 0.0])
                },
                StorySpawned {
                    lock: lock::UNLOCKED,
                    items: vec![kept("a_robe", false)],
                    ..made(
                        "placeable",
                        &sim::remains::bag_template(0),
                        "bodybag",
                        [6.0, 6.0, 0.0]
                    )
                },
            ]
        );
        let facts = &translation.report.facts;
        assert!(facts.contains(&Fact::Unmade {
            count: 1,
            modules: vec![here(game).into()],
            tags: vec!["spawned_box".into()],
        }));
        assert!(facts.contains(&Fact::CreatureItems { count: 1 }));
    }
}

/// When too few saved doors and placeables match, the module's data differs
/// from the save's. Nothing counts as destroyed, and only the creatures
/// and body bags that scripts made are kept.
#[test]
fn matching_untrusted_marks_nothing_destroyed() {
    approved_tests::init_stage_plugins();
    for game in GAMES {
        let mut facts = matching_facts();
        facts.placements[0].position = [100.0, 0.0, 0.0];
        let translation = matched(game, facts);
        let module = &translation.story.visited[here(game)];
        assert_eq!(module.destroyed, Vec::new());
        let made: Vec<&str> = module
            .spawned
            .iter()
            .map(|made| made.tag.as_str())
            .collect();
        assert_eq!(made, vec!["thug", "bodybag"]);
        assert!(translation.report.facts.contains(&Fact::PartlyReset {
            module: here(game).into(),
            matched: 3,
            saved: 4,
        }));
    }
}

/// A placeable that a mod moved matches its placement by its tag alone. It
/// is neither destroyed nor made again.
#[test]
fn matching_placement_a_mod_moved() {
    approved_tests::init_stage_plugins();
    for game in GAMES {
        let lamps: Vec<String> = (0..10).map(|n| format!("lamp{n}")).collect();
        let at = |n: usize| [100.0 + n as f32, 0.0, 0.0];
        let mut facts = module_facts();
        facts.placements = lamps
            .iter()
            .enumerate()
            .map(|(n, tag)| placed(ObjectKind::Placeable, tag, at(n)))
            .chain([placed(
                ObjectKind::Placeable,
                "lamp_moved",
                [90.0, 0.0, 0.0],
            )])
            .collect();
        let saved = lamps
            .iter()
            .enumerate()
            .map(|(n, tag)| still(tag, at(n), vec![]))
            .chain([still(
                "lamp_moved",
                [95.0, 0.0, 0.0],
                vec![("Open", GffValue::Byte(1))],
            )]);
        let mut setup = Setup::new(game);
        setup.shelf.modules.insert(here(game).into(), facts);
        let translation = translated_with(setup, |save| {
            save.area = vec![("Placeable List", list(saved.collect()))];
        });
        let module = &translation.story.visited[here(game)];
        assert_eq!(module.destroyed, Vec::new());
        assert_eq!(module.spawned, Vec::new());
        assert_eq!(
            module.doors,
            vec![(key(10, "placeable", "lamp_moved"), look::OPEN, lock::PLACED)]
        );
    }
}

/// A companion in the party keeps its placement in the module the party is
/// in, and the matching leaves it alone. In a module the party has left,
/// the companion went with the party, so the placement there is destroyed.
/// A creature of that module that was hurt stands at its placement again
/// with full health, and the report says so.
#[test]
fn companions_and_creatures_of_modules_left() {
    approved_tests::init_stage_plugins();
    for game in GAMES {
        let companion_placed = Placed {
            appearance: Some(7),
            conversation: "comp0".into(),
            ..placed(ObjectKind::Creature, "comp0", [2.0, 3.0, 0.0])
        };
        let mut setup = Setup::new(game);
        let mut current = module_facts();
        current.placements.push(companion_placed.clone());
        setup.shelf.modules.insert(here(game).into(), current);
        let left = ModuleFacts {
            placements: vec![companion_placed, guard([20.0, 0.0, 0.0])],
            ..ModuleFacts::default()
        };
        setup.shelf.modules.insert(there(game).into(), left);
        let translation = translated_with(setup, |save| {
            let companion = with(companion(), position([2.5, 2.0, 0.0]));
            save.area = with(
                area(),
                vec![(
                    "Creature List",
                    list(vec![
                        saved_guard([20.0, 0.0, 0.0], [10, 10, 10]),
                        node(0, companion),
                    ]),
                )],
            );
            let hurt_guard = vec![(
                "Creature List",
                list(vec![saved_guard([20.0, 0.0, 0.0], [10, 4, 10])]),
            )];
            save.visited.push((there(game), hurt_guard));
        });
        let story = &translation.story;
        let current = &story.visited[here(game)];
        assert_eq!(current.destroyed, Vec::new());
        assert_eq!(current.creatures, Vec::new());
        assert_eq!(current.spawned, Vec::new());
        let left = &story.visited[there(game)];
        assert_eq!(left.destroyed, vec![key(0, "creature", "comp0")]);
        assert_eq!(left.creatures, Vec::new());
        assert!(
            translation
                .report
                .facts
                .contains(&Fact::LeftCreatures { count: 1 })
        );
    }
}

/// `fields` with each flag of `flags` set to its value, as a saved creature
/// keeps it.
fn flagged(fields: Fields, flags: &[(&'static str, u8)]) -> Fields {
    let bytes = flags.iter().map(|&(label, on)| (label, GffValue::Byte(on)));
    with(fields, bytes.collect())
}

/// The flags of a template that sets only `flag`.
fn template_setting(flag: Flag) -> CreatureFlags {
    let mut flags = CreatureFlags::default();
    flags.set(flag, true);
    flags
}

/// The story's flags with each of `flags` set to its value.
fn story_flags(flags: &[(Flag, bool)]) -> StoryFlags {
    let mut out = StoryFlags::default();
    for &(flag, on) in flags {
        out.set(flag, Some(on));
    }
    out
}

/// The flags scripts set on creatures, compared with each creature's
/// template. The guards' template sets Min1HP and the companion's sets
/// Plot. Only a flag that differs from the template's comes over.
/// - In the module the party is in, the first guard keeps Min1HP and has
///   Plot, Commandable 0 and Listening, and on KOTOR 2 WillNotRender. The
///   second guard lost Min1HP. The thug that a script made has Plot and
///   IsDestroyable 0.
/// - In the module the party has left, the first guard has Commandable 0,
///   the second guard has only Listening, and a thug a script made has Plot
///   and IsDestroyable 0. kjk keeps only the thug's IsDestroyable there. The
///   report counts the first guard and the thug, and names what Plot and
///   Commandable say. The second guard is not counted, because neither
///   game saves what a creature listens for.
/// - The player's character has Min1HP and Listening.
/// - The companion has Min1HP, Commandable 0 and Plot 0. Away from the
///   party it keeps only Min1HP and Plot.
#[test]
fn creature_flags_against_their_templates() {
    approved_tests::init_stage_plugins();
    for game in GAMES {
        for in_party in [true, false] {
            let guard_at = |at| Placed {
                flags: template_setting(Flag::MinOneHp),
                ..guard(at)
            };
            let (first, second) = ([20.0, 0.0, 0.0], [30.0, 0.0, 0.0]);
            let mut setup = Setup::new(game);
            let mut current = module_facts();
            current.placements[2] = guard_at(first);
            current.placements.push(guard_at(second));
            setup.shelf.modules.insert(here(game).into(), current);
            let left = ModuleFacts {
                placements: vec![guard_at(first), guard_at(second)],
                ..ModuleFacts::default()
            };
            setup.shelf.modules.insert(there(game).into(), left);
            setup.shelf.creatures[0].flags = template_setting(Flag::Plot);
            let guard = |at, flags: &[(&'static str, u8)]| {
                node(
                    0,
                    flagged(saved_creature("guard", 5, 2, at, [10; 3]), flags),
                )
            };
            let thug = || {
                let thug = saved_creature("thug", 9, 1, [33.0, 1.0, 0.0], [12; 3]);
                node(0, flagged(thug, &[("Plot", 1), ("IsDestroyable", 0)]))
            };
            let mut first_flags = vec![("Min1HP", 1), ("Plot", 1), ("Commandable", 0)];
            first_flags.push(("Listening", 1));
            if game == Game::Kotor2 {
                first_flags.push(("WillNotRender", 1));
            }
            let translation = translated_with(setup, |save| {
                let creatures = vec![
                    guard(first, &first_flags),
                    guard(second, &[("Min1HP", 0)]),
                    thug(),
                ];
                save.area = with(area(), vec![("Creature List", list(creatures))]);
                let creatures = vec![
                    guard(first, &[("Commandable", 0)]),
                    guard(second, &[("Listening", 1)]),
                    thug(),
                ];
                save.visited
                    .push((there(game), vec![("Creature List", list(creatures))]));
                save.player = flagged(save.player.clone(), &[("Min1HP", 1), ("Listening", 1)]);
                let companion = &mut save.companions[0].1;
                let flags = [("Min1HP", 1), ("Commandable", 0), ("Plot", 0)];
                *companion = flagged(companion.clone(), &flags);
                if !in_party {
                    save.party = with(
                        save.party.clone(),
                        vec![
                            ("PT_NUM_MEMBERS", GffValue::Byte(0)),
                            ("PT_MEMBERS", list(vec![])),
                        ],
                    );
                }
            });
            let story = &translation.story;
            let current = &story.visited[here(game)];
            let mut first_kept = vec![
                (Flag::Plot, true),
                (Flag::Commandable, false),
                (Flag::Listening, true),
            ];
            if game == Game::Kotor2 {
                first_kept.push((Flag::WillNotRender, true));
            }
            let flags_of = |key| StoryCreature {
                key,
                ..StoryCreature::default()
            };
            assert_eq!(
                current.creatures,
                vec![
                    StoryCreature {
                        flags: story_flags(&first_kept),
                        ..flags_of(key(2, "creature", "guard"))
                    },
                    StoryCreature {
                        flags: story_flags(&[(Flag::MinOneHp, false)]),
                        ..flags_of(key(5, "creature", "guard"))
                    },
                ],
                "{game:?}"
            );
            let made_flags = |module: &str| -> Vec<StoryFlags> {
                let spawned = &story.visited[module].spawned;
                spawned.iter().map(|made| made.flags).collect()
            };
            let destroyable = (Flag::Destroyable, false);
            assert_eq!(
                made_flags(here(game)),
                vec![story_flags(&[(Flag::Plot, true), destroyable])]
            );
            assert_eq!(made_flags(there(game)), vec![story_flags(&[destroyable])]);
            assert_eq!(story.visited[there(game)].creatures, Vec::new());
            assert!(translation.report.facts.contains(&Fact::LeftFlags {
                count: 2,
                flags: vec![
                    "whether the creature takes damage".into(),
                    "whether the creature takes new actions".into(),
                ],
            }));
            let character = |npc| {
                let found = story.party.iter().find(|character| character.npc == npc);
                found.map(|character| character.flags)
            };
            assert_eq!(
                character(None),
                Some(story_flags(&[
                    (Flag::MinOneHp, true),
                    (Flag::Listening, true)
                ]))
            );
            let mut companion = vec![(Flag::MinOneHp, true), (Flag::Plot, false)];
            if in_party {
                companion.push((Flag::Commandable, false));
            }
            assert_eq!(
                character(Some(0)),
                Some(story_flags(&companion)),
                "{game:?}, in the party {in_party}"
            );
        }
    }
}

// --- Mods ----------------------------------------------------------------------

/// The globals of mod `by`, each declared as a boolean.
fn declared(by: Known) -> impl Iterator<Item = (&'static str, Global)> {
    by.globals().iter().map(|name| (*name, Global::Boolean))
}

/// `names` sorted as the report lists globals, ignoring case.
fn sorted(names: &[&str]) -> Vec<String> {
    let mut names: Vec<String> = names.iter().map(|name| name.to_string()).collect();
    names.sort_by_key(|name| name.to_ascii_lowercase());
    names
}

/// Whether a fact is about mods or about globals that no known mod adds.
fn about_mods(fact: &Fact) -> bool {
    matches!(
        fact,
        Fact::SaveMod { .. }
            | Fact::InstallMod { .. }
            | Fact::ModVersions { .. }
            | Fact::ModsMatch { .. }
            | Fact::UndeclaredGlobals { .. }
            | Fact::UnknownInstallGlobals { .. }
            | Fact::ModPlacements { .. }
            | Fact::MissingModules { .. }
    )
}

/// The known mod a fact names, if any.
fn named_mod(fact: &Fact) -> Option<Known> {
    match fact {
        Fact::SaveMod { by, .. }
        | Fact::InstallMod { by, .. }
        | Fact::ModVersions { by, .. }
        | Fact::ModsMatch { by, .. } => Some(*by),
        Fact::ModPlacements { by, .. } | Fact::MissingModules { by, .. } => *by,
        _ => None,
    }
}

/// Each known mod shows by its own evidence, and only in its own game. A
/// Steam Workshop item alone is no evidence.
#[test]
fn mod_fingerprints() {
    approved_tests::init_stage_plugins();
    struct Row {
        what: &'static str,
        game: Game,
        globals: Vec<(String, Global)>,
        modules: &'static [&'static str],
        resources: &'static [&'static str],
        workshop: &'static [u64],
        shows: Vec<(Known, Version)>,
    }
    let booleans = |names: &[&str]| -> Vec<(String, Global)> {
        names
            .iter()
            .map(|name| (name.to_string(), Global::Boolean))
            .collect()
    };
    let row = |what, game, globals| Row {
        what,
        game,
        globals,
        modules: &[],
        resources: &[],
        workshop: &[],
        shows: Vec::new(),
    };
    let tslrcm = Known::Tslrcm.globals();
    let older: Vec<&str> = tslrcm
        .iter()
        .copied()
        .filter(|name| *name != "000_Disciple_Found")
        .collect();
    let both: Vec<&str> = tslrcm
        .iter()
        .chain(Known::M478ep.globals())
        .copied()
        .collect();
    // K1R 1.2's 59 globals: the 6 it renames the puzzle's globals to, its
    // Jolee fight as a number, and 52 more of its own.
    let mut k1r = booleans(Known::K1r.globals());
    k1r.push(("K1R_JOLEE_FIGHT".into(), Global::Number));
    k1r.extend((0..52).map(|n| (format!("K1R_TEST_{n}"), Global::Boolean)));
    let every = |found: usize, of: usize| Version::Globals { found, of };
    let rows = [
        Row {
            shows: vec![(Known::Tslrcm, every(67, 67))],
            ..row("every TSLRCM global", Game::Kotor2, booleans(tslrcm))
        },
        Row {
            shows: vec![(Known::Tslrcm, every(66, 67))],
            ..row("an older TSLRCM", Game::Kotor2, booleans(&older))
        },
        Row {
            modules: &["235tel"],
            shows: vec![(Known::Tslrcm, Version::Unknown)],
            ..row("a TSLRCM module alone", Game::Kotor2, Vec::new())
        },
        Row {
            modules: &["801dro"],
            shows: vec![
                (Known::Tslrcm, every(67, 67)),
                (Known::M478ep, every(68, 68)),
            ],
            ..row("TSLRCM and M4-78EP", Game::Kotor2, booleans(&both))
        },
        Row {
            shows: vec![(Known::K1cp, Version::K1cpSince110)],
            ..row(
                "K1CP 1.10.0",
                Game::Kotor1,
                booleans(&[save_import::mods::K1CP_XOR_SPAWNED]),
            )
        },
        Row {
            resources: &["cp_tar_usable"],
            shows: vec![(Known::K1cp, Version::K1cpBefore110)],
            ..row("K1CP before 1.10.0", Game::Kotor1, Vec::new())
        },
        Row {
            shows: vec![(Known::K1r, Version::K1r12)],
            ..row("K1R 1.2", Game::Kotor1, k1r)
        },
        Row {
            shows: vec![(Known::K1r, Version::K1rBefore12)],
            ..row(
                "K1R before 1.2",
                Game::Kotor1,
                booleans(&["K1R_CRA_CRYST", "K1R_JOLEE_FIGHT"]),
            )
        },
        Row {
            workshop: &[485_537_937],
            ..row("TSLRCM's Workshop item alone", Game::Kotor2, Vec::new())
        },
        row(
            "TSLRCM's globals in a KOTOR save",
            Game::Kotor1,
            booleans(tslrcm),
        ),
        row("no mod", Game::Kotor2, booleans(&["B_Known"])),
    ];
    for row in rows {
        let set = |names: &[&str]| names.iter().map(|name| name.to_string()).collect();
        let found = Fingerprint::of(
            row.game,
            &row.globals,
            &set(row.modules),
            &set(row.resources),
            row.workshop,
        );
        let shows: Vec<(Known, Version)> = found
            .mods
            .iter()
            .map(|found| (found.by, found.version))
            .collect();
        assert_eq!(shows, row.shows, "{}", row.what);
    }
}

/// One import for each case of the plan's comparison of the save's mods
/// with the install's. Every line about a known mod names it in full.
#[test]
fn mods_compared() {
    approved_tests::init_stage_plugins();
    struct Case {
        what: &'static str,
        game: Game,
        /// The booleans the save has beyond the default ones.
        save: Vec<&'static str>,
        /// The booleans the install declares beyond the default ones.
        install: Vec<&'static str>,
        /// Fields of the save's area that name a mod's resources.
        named: Fields,
        /// The scripts in the install's override folders.
        scripts: &'static [&'static str],
        facts: Vec<Fact>,
        warned: bool,
        /// Words the report must have.
        words: &'static [&'static str],
    }
    let case = |what, game| Case {
        what,
        game,
        save: Vec::new(),
        install: Vec::new(),
        named: Vec::new(),
        scripts: &[],
        facts: Vec::new(),
        warned: true,
        words: &[],
    };
    let tslrcm = Known::Tslrcm.globals();
    let m478ep = Known::M478ep.globals();
    let all_tslrcm = Version::Globals { found: 67, of: 67 };
    let xor = save_import::mods::K1CP_XOR_SPAWNED;
    // K1CP before 1.10.0 shows in a save by a script or an object that
    // K1CP names with `cp_`.
    let k1cp_before = |what, named| Case {
        install: vec![xor],
        named,
        scripts: &["cp_tar_usable"],
        facts: vec![Fact::ModVersions {
            by: Known::K1cp,
            save: Version::K1cpBefore110,
            install: Version::K1cpSince110,
            unset: vec![xor.into()],
            left_out: Vec::new(),
        }],
        ..case(what, Game::Kotor1)
    };
    let placeables = |tags: &[&str]| {
        let at = |n: usize| [5.0 + n as f32, 5.0, 0.0];
        let placeables = tags
            .iter()
            .enumerate()
            .map(|(n, tag)| still(tag, at(n), vec![]));
        ("Placeable List", list(placeables.collect()))
    };
    let mut cases: Vec<Case> = GAMES
        .into_iter()
        .map(|game| Case {
            warned: false,
            ..case("a save without mods into an install without mods", game)
        })
        .collect();
    cases.extend([
        Case {
            install: tslrcm.to_vec(),
            facts: vec![Fact::InstallMod {
                by: Known::Tslrcm,
                version: all_tslrcm,
                globals: 67,
            }],
            words: &["You cannot use savegames made with vanilla Sith Lords"],
            ..case("a TSL save without mods into a TSLRCM install", Game::Kotor2)
        },
        Case {
            save: tslrcm.to_vec(),
            facts: vec![Fact::SaveMod {
                by: Known::Tslrcm,
                version: all_tslrcm,
                globals: sorted(tslrcm),
                renamed: Vec::new(),
            }],
            words: &[
                "install TSLRCM into the game folder kjk uses, or subscribe to it on the Steam Workshop",
            ],
            ..case("a TSLRCM save into an install without mods", Game::Kotor2)
        },
        Case {
            save: tslrcm.iter().chain(m478ep).copied().collect(),
            install: tslrcm.to_vec(),
            facts: vec![
                Fact::ModsMatch {
                    by: Known::Tslrcm,
                    version: all_tslrcm,
                },
                Fact::SaveMod {
                    by: Known::M478ep,
                    version: Version::Globals { found: 68, of: 68 },
                    globals: sorted(m478ep),
                    renamed: Vec::new(),
                },
            ],
            words: &["install M4-78EP into the game folder kjk uses"],
            ..case(
                "a TSLRCM and M4-78EP save into a TSLRCM install",
                Game::Kotor2,
            )
        },
        k1cp_before(
            "a save of K1CP before 1.10.0 with its script into a newer K1CP install",
            vec![("OnEnter", resref("cp_tar_usable"))],
        ),
        k1cp_before(
            "a save of K1CP before 1.10.0 with its object into a newer K1CP install",
            vec![placeables(&["chest", "cp_test_wall"])],
        ),
        Case {
            install: vec![xor],
            facts: vec![Fact::InstallMod {
                by: Known::K1cp,
                version: Version::K1cpSince110,
                globals: 1,
            }],
            words: &["K1CP_XOR_SPAWNED, which K1CP added in version 1.10.0"],
            ..case("a save without mods into a K1CP install", Game::Kotor1)
        },
        Case {
            save: vec!["K1R_CRA_CRYST", "K1R_JOLEE_FIGHT"],
            install: vec!["UNK_PUZG_DONE"],
            facts: vec![Fact::SaveMod {
                by: Known::K1r,
                version: Version::K1rBefore12,
                globals: sorted(&["K1R_CRA_CRYST", "K1R_JOLEE_FIGHT"]),
                renamed: vec!["UNK_PUZG_DONE".into()],
            }],
            words: &["install K1R into the game folder kjk uses, then import the save again"],
            ..case("a K1R save into an install without K1R", Game::Kotor1)
        },
    ]);
    cases.extend(GAMES.into_iter().map(|game| Case {
        save: vec!["mystery"],
        install: vec!["enigma"],
        facts: vec![
            Fact::UndeclaredGlobals {
                names: vec!["mystery".into()],
            },
            Fact::UnknownInstallGlobals { count: 1 },
        ],
        ..case("globals that no known mod adds", game)
    }));
    for case in cases {
        let mut setup = Setup::new(case.game);
        setup
            .globals
            .extend(case.install.iter().map(|name| (*name, Global::Boolean)));
        let mut install = setup.install();
        install.sources.scripts = case.scripts.iter().map(|name| name.to_string()).collect();
        let mut save = Save::new(case.game);
        save.add_globals(&case.save);
        save.area = with(save.area, case.named);
        let translation = save.translate(&install);
        let report = &translation.report;
        let what = format!("{:?}, {}:\n{report}", case.game, case.what);
        assert_eq!(report.refusal, None, "{what}");
        let facts: Vec<Fact> = report
            .facts
            .iter()
            .filter(|fact| about_mods(fact))
            .cloned()
            .collect();
        assert_eq!(facts, case.facts, "{what}");
        assert_eq!(report.warnings().any(about_mods), case.warned, "{what}");
        for fact in &facts {
            if let Some(by) = named_mod(fact) {
                assert!(report.line(fact).to_string().contains(by.name()), "{what}");
            }
        }
        let text = report.to_string();
        for words in case.words {
            assert!(text.contains(words), "{what}\nlacks: {words}");
        }
    }
}

/// A save whose party stands in a module that kjk's install lacks is
/// refused. When a known mod adds the module, the refusal names the mod,
/// and the mod it needs when the install lacks that one too.
#[test]
fn refused_in_a_module_of_a_mod() {
    approved_tests::init_stage_plugins();
    let game = Game::Kotor2;
    // Whether the install has TSLRCM, the module, the mod that adds it and
    // the mod that one needs.
    let rows = [
        (
            "M4-78EP over TSLRCM",
            true,
            "801dro",
            Some(Known::M478ep),
            None,
        ),
        (
            "M4-78EP alone",
            false,
            "801dro",
            Some(Known::M478ep),
            Some(Known::Tslrcm),
        ),
        ("TSLRCM", false, "235tel", Some(Known::Tslrcm), None),
        (
            "a mod the import does not know",
            false,
            "999new",
            None,
            None,
        ),
    ];
    for (what, has_tslrcm, module, by, needs) in rows {
        let mut setup = Setup::new(game);
        if has_tslrcm {
            setup.globals.extend(declared(Known::Tslrcm));
        }
        let install = setup.install();
        let mut save = Save::new(game);
        save.stand_in(module);
        let refusal = save.translate(&install).report.refusal;
        assert_eq!(
            refusal,
            Some(Refusal::MissingModule {
                module: module.into(),
                area: Some("Test area".into()),
                by,
                needs,
            }),
            "{what}"
        );
        // The refusal names the area as the save's information file does.
        let text = refusal.map_or(String::new(), |refusal| refusal.to_string());
        assert!(text.contains("Test area"), "{what}: {text}");
        for known in by.into_iter().chain(needs) {
            assert!(text.contains(known.name()), "{what}: {text}");
        }
    }
}

/// Visited modules that kjk's install lacks are listed in one line for
/// each mod that adds them.
#[test]
fn missing_modules_listed_by_mod() {
    approved_tests::init_stage_plugins();
    let game = Game::Kotor2;
    let mut setup = Setup::new(game);
    setup.globals.extend(declared(Known::Tslrcm));
    let translation = translated_with(setup, |save| {
        save.add_globals(Known::Tslrcm.globals());
        for module in ["801dro", "802dro", "999new"] {
            save.visited.push((module, Vec::new()));
        }
    });
    let facts = &translation.report.facts;
    for missing in [
        Fact::MissingModules {
            by: Some(Known::M478ep),
            modules: vec!["801dro".into(), "802dro".into()],
        },
        Fact::MissingModules {
            by: None,
            modules: vec!["999new".into()],
        },
    ] {
        assert!(facts.contains(&missing), "{}", translation.report);
    }
}

/// Placements that TSLRCM in kjk's install added count as destroyed when
/// the save's game had TSLRCM's version of the module, and never otherwise.
/// The module itself tells the version when TSLRCM put a waypoint where the
/// original game has none. Otherwise the save's globals tell whether its
/// game had TSLRCM. One line of the report lists every module where the
/// placements were spared.
#[test]
fn mod_placements_by_the_version_the_save_had() {
    approved_tests::init_stage_plugins();
    let game = Game::Kotor2;
    // The module as TSLRCM makes it: a waypoint and a guard that it added.
    let modded = |module: &str, placed_waypoint: bool| {
        let mut facts = module_facts();
        facts.placements.extend([
            Placed {
                mod_added: true,
                mod_placed: placed_waypoint,
                ..placed(ObjectKind::Waypoint, "wp_mod", [40.0, 40.0, 0.0])
            },
            Placed {
                mod_added: true,
                ..guard([45.0, 0.0, 0.0])
            },
        ]);
        facts.layer = Some(format!("workshop/485537937/modules/{module}.mod"));
        facts
    };
    let added_guard = key(6, "creature", "guard");
    // Whether the save shows the waypoint, whether the install marks it as
    // put where the original game has none, whether the save has TSLRCM's
    // globals, and whether the added guard counts as destroyed.
    let rows = [
        ("the save shows TSLRCM's waypoint", true, true, false, true),
        ("the save lacks TSLRCM's waypoint", false, true, true, false),
        ("no waypoint, a save with TSLRCM", false, false, true, true),
        (
            "no waypoint, a save without TSLRCM",
            false,
            false,
            false,
            false,
        ),
    ];
    for (what, shows, placed_waypoint, has_tslrcm, destroyed) in rows {
        let mut setup = Setup::new(game);
        setup.globals.extend(declared(Known::Tslrcm));
        for module in [here(game), there(game)] {
            setup
                .shelf
                .modules
                .insert(module.into(), modded(module, placed_waypoint));
        }
        let translation = translated_with(setup, |save| {
            if has_tslrcm {
                save.add_globals(Known::Tslrcm.globals());
            }
            if shows {
                let waypoints = vec![still("wp_mod", [40.0, 40.0, 0.0], vec![])];
                save.area.push(("WaypointList", list(waypoints)));
            }
            save.visited.push((there(game), save.area.clone()));
        });
        let report = &translation.report;
        for module in [here(game), there(game)] {
            let gone = &translation.story.visited[module].destroyed;
            assert_eq!(gone.contains(&added_guard), destroyed, "{what}, {module}");
        }
        let spared = Fact::ModPlacements {
            by: Some(Known::Tslrcm),
            modules: vec![here(game).into(), there(game).into()],
            count: 4,
        };
        assert_eq!(
            report.facts.contains(&spared),
            !destroyed,
            "{what}:\n{report}"
        );
    }
}

// --- Failing part by part ----------------------------------------------------

/// One check for each translator row of the plan's table "Failing part by
/// part": the parts the game cannot go on without refuse the import, and
/// every other broken part becomes a line of the report.
#[test]
fn failing_part_by_part() {
    approved_tests::init_stage_plugins();
    type Break = fn(&mut Synthetic, Game);
    type Check = fn(&Translation, Game) -> bool;
    /// Whether the import is refused because the save's file `file` is
    /// broken. The refusal names the file in brackets after its plain name.
    fn refused(translation: &Translation, file: &str) -> bool {
        matches!(&translation.report.refusal, Some(Refusal::Broken { part, .. }) if part.contains(&format!("({file})")))
    }
    let rows: [(&str, Break, Check); 10] = [
        (
            "GLOBALVARS.res",
            |save, _| cut(save.file("GLOBALVARS.res")),
            |translation, _| refused(translation, "GLOBALVARS.res"),
        ),
        (
            "PARTYTABLE.res",
            |save, _| cut(save.file("PARTYTABLE.res")),
            |translation, _| refused(translation, "PARTYTABLE.res"),
        ),
        (
            "the current module",
            |save, game| save.break_archive(here(game)),
            |translation, game| matches!(&translation.report.refusal, Some(Refusal::Broken { part, .. }) if part.contains(here(game))),
        ),
        (
            "the player character",
            |save, game| cut(save.module_entry(here(game), "module.ifo")),
            |translation, _| translation.report.refusal == Some(Refusal::NoPlayer),
        ),
        (
            "a companion's file",
            |save, _| cut(save.inner_bytes("availnpc0")),
            |translation, _| {
                translation.report.refusal.is_none()
                    && has(translation, |fact| {
                        matches!(fact, Fact::CompanionLeftOut { npc: 0, .. })
                    })
            },
        ),
        (
            "a visited module",
            |save, game| save.break_archive(there(game)),
            |translation, game| {
                translation.report.refusal.is_none()
                    && has(
                        translation,
                        |fact| matches!(fact, Fact::ModuleLeftOut { module, .. } if module == there(game)),
                    )
            },
        ),
        (
            "repute.fac",
            |save, _| cut(save.inner_bytes("repute")),
            |translation, _| {
                translation.report.refusal.is_none()
                    && has(translation, |fact| {
                        matches!(fact, Fact::NoReputation { .. })
                    })
            },
        ),
        (
            "inventory.res",
            |save, _| cut(save.inner_bytes("inventory")),
            |translation, _| {
                translation.report.refusal.is_none()
                    && translation
                        .report
                        .warnings()
                        .any(|fact| matches!(fact, Fact::NoInventory { .. }))
            },
        ),
        (
            "savenfo.res",
            |save, _| cut(save.file("savenfo.res")),
            |translation, game| {
                translation.report.refusal.is_none()
                    && translation.story.place.module == here(game)
                    && has(translation, |fact| matches!(fact, Fact::NoSaveInfo { .. }))
            },
        ),
        (
            "Screen.tga",
            |save, _| cut(save.file("Screen.tga")),
            |translation, _| {
                translation.report.refusal.is_none()
                    && has(translation, |fact| matches!(fact, Fact::NoScreenshot))
            },
        ),
    ];
    for game in GAMES {
        let mut setup = Setup::new(game);
        setup
            .shelf
            .modules
            .insert(there(game).into(), ModuleFacts::default());
        let install = setup.install();
        let mut save = Save::new(game);
        save.visited.push((there(game), Vec::new()));
        let whole = save.translate(&install);
        assert_eq!(whole.report.refusal, None, "{game:?}:\n{}", whole.report);
        for (part, breaks, check) in rows {
            let mut synthetic = save.synthetic();
            breaks(&mut synthetic, game);
            let translation = translate(&synthetic, &install);
            assert!(
                check(&translation, game),
                "{game:?}, broken {part}:\n{}",
                translation.report
            );
        }
    }
}

/// A save of one game refuses to import into an install of the other.
#[test]
fn wrong_game_refused() {
    approved_tests::init_stage_plugins();
    for game in GAMES {
        let other = if game == Game::Kotor1 {
            Game::Kotor2
        } else {
            Game::Kotor1
        };
        let translation = Save::new(game).translate(&Setup::new(other).install());
        assert_eq!(
            translation.report.refusal,
            Some(Refusal::WrongGame {
                save: game.key(),
                install: other.key(),
            })
        );
        assert_eq!(translation.story, saves::story::Story::default());
    }
}

// --- The order of a module's placements ---------------------------------------

/// `session::placements` lists a module's placements in the order a full
/// plan numbers them (`Level::placed`), without building the area. It
/// passes without kjk's installs of the games.
#[test]
fn placements_listed_in_plan_order() {
    approved_tests::init_stage_plugins();
    let discovery = approved_tests::discovery();
    let anims = Arc::new(sim::motion::AnimTable::stand_in());
    for (game, modules) in [
        (Game::Kotor1, ["end_m01aa", "tar_m02aa", "danm14aa"]),
        (Game::Kotor2, ["101per", "203tel", "601dan"]),
    ] {
        if discovery.get(game).is_none() {
            println!(
                "{} skipped: no install (set {} in .env)",
                game.key(),
                game.env_var()
            );
            continue;
        }
        for module in modules {
            let source = approved_tests::module_source(&discovery, game, module).expect("it opens");
            let request = session::Request::new(game.key(), module, None, 1);
            let (data, own) = session::placements(&source, &request).expect("it lists");
            let plan = session::plan(&source, &request, anims.clone()).expect("it plans");
            let facts = |object: &sim::module::ObjectData| {
                (
                    object.kind,
                    object.template.clone(),
                    object.tag.clone(),
                    object.position,
                )
            };
            let listed: Vec<_> = data.objects().map(|object| facts(&object)).collect();
            let planned: Vec<_> = plan
                .level
                .placed()
                .iter()
                .map(|object| facts(object))
                .collect();
            assert_eq!(listed, planned, "{module}");
            assert!(own <= listed.len(), "{module}");
        }
    }
}

// --- The build step ------------------------------------------------------------
//
// The build step (`save_import::build`) restores a translated story in its
// module, checks the restored world four ways, and writes a normal kjk save
// into a new slot. Here the module is the proving ground named as the module
// `here`, and the install's module places what that level places.

/// The waypoint an autosave arrives at, one metre from the proving ground's
/// entry.
const ARRIVAL: &str = "start_point";

/// The proving ground as the module `here` of `game`, with the waypoint
/// `ARRIVAL` and the companion's template `p_comp0`.
fn ground(game: Game) -> sim::Level {
    let ground = sim::determinism::proving_ground_named(here(game));
    let mut data = (**ground.module().expect("the proving ground has a module")).clone();
    data.game = game.key().to_string();
    let [x, y, z] = data.entry.position;
    data.placements.push(Placement::Own(ObjectData {
        kind: ObjectKind::Waypoint,
        tag: ARRIVAL.into(),
        ..ObjectData::unknown(ARRIVAL, [x + 1.0, y, z], 90.0)
    }));
    let companion = ObjectData::creature("comp0", "p_comp0", [0.0; 3], Sheet::dev_soldier());
    let library =
        sim::script::Library::new(Default::default(), Default::default(), Default::default())
            .with_creatures([("p_comp0".to_string(), Arc::new(companion))].into());
    ground.with_module(data).with_scripts(library)
}

/// The install of `game` whose module `here` places what `level` places.
fn ground_setup(game: Game, level: &sim::Level) -> Setup {
    let entry = &level.module().expect("the level has a module").entry;
    let facts = ModuleFacts {
        placements: level
            .placed()
            .iter()
            .map(|facts| Placed {
                template: facts.template.clone(),
                yaw: facts.yaw,
                state: facts.state,
                ..placed(facts.kind, &facts.tag, facts.position)
            })
            .collect(),
        entry: (entry.position, entry.yaw),
        ..module_facts()
    };
    let mut setup = Setup::new(game);
    setup.shelf.modules.insert(here(game).into(), facts);
    setup
}

/// The default save of `game`, with the player at `level`'s entry and an
/// area that lists the doors and triggers `level` places.
fn ground_save(game: Game, level: &sim::Level) -> Save {
    let mut save = Save::new(game);
    let entry = level
        .module()
        .expect("the level has a module")
        .entry
        .position;
    save.player = with(save.player.clone(), position(entry));
    let of = |kind| {
        level
            .placed()
            .iter()
            .filter(move |facts| facts.kind == kind)
    };
    let doors = of(ObjectKind::Door)
        .map(|facts| still(&facts.tag, facts.position, vec![]))
        .collect();
    let triggers = of(ObjectKind::Trigger)
        .map(|facts| node(0, position(facts.position)[..3].to_vec()).with_tag(&facts.tag))
        .collect();
    save.area = vec![
        ("Door List", list(doors)),
        ("TriggerList", list(triggers)),
        area_map(),
    ];
    save
}

/// An empty folder for the test `name`, of this run only.
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kjk-import-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("the scratch folder is made");
    dir
}

/// What the build step makes of `save` in `level`, with `setup`'s install,
/// after `change` is made to the translation.
fn build_of(
    save: &Save,
    setup: Setup,
    level: &sim::Level,
    change: impl FnOnce(&mut Translation),
) -> Result<build::Built, build::Failure> {
    let install = setup.install();
    let vanilla = save.synthetic().read();
    let mut translation = save_import::translate(&vanilla, &install);
    assert_eq!(translation.report.refusal, None, "{}", translation.report);
    change(&mut translation);
    let editor = build::Editor {
        build: Some("test".into()),
        version: "0.0.0".into(),
    };
    build::build(&vanilla, &translation, &install, level, None, &editor)
}

/// The import of `save` of `game` into the saves folder `root`, with its
/// log in `logs`: built, and written only when every check passed, as the
/// save editor writes it.
fn import(
    game: Game,
    save: &Save,
    level: &sim::Level,
    change: impl FnOnce(&mut Translation),
    root: &std::path::Path,
    logs: &std::path::Path,
) -> Result<(build::Built, String), build::Failure> {
    let built = build_of(save, ground_setup(game, level), level, change)?;
    let id = build::write(&built, root, Some(logs), &built.text()).expect("the save is written");
    Ok((built, id))
}

/// The names in `dir`, sorted.
fn names_in(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// A normal save, an autosave made on the way into the module, a save made
/// while a companion is in control, and a save whose player's character and
/// companion have flags that scripts set are each built, checked and written
/// as a new kjk save. The save holds the world, `meta.json` with the import's
/// record, the story and the original save's picture. The report goes to the
/// logs folder.
#[test]
fn build_writes_an_imported_save() {
    approved_tests::init_stage_plugins();
    type Change = fn(&mut Save, &sim::Level);
    let cases: [(&str, Change); 4] = [
        ("a normal save", |_, _| {}),
        ("an autosave", |save, _| {
            save.info = with(
                save.info.clone(),
                vec![
                    ("PCAUTOSAVE", GffValue::Byte(1)),
                    (
                        "AUTOSAVEPARAMS",
                        child(0, vec![("STARTWAYPOINT", text(ARRIVAL))]),
                    ),
                ],
            );
            save.pifo = Some(save.player.clone());
        }),
        ("a companion in control", |save, level| {
            let entry = level.module().expect("a module").entry.position;
            save.party = with(
                save.party.clone(),
                vec![("PT_CONTROLLED_NP", GffValue::Int(0))],
            );
            save.pc = Some(save.player.clone());
            save.player = with(companion(), position(entry));
        }),
        ("flags scripts set", |save, _| {
            let flags = [
                ("Min1HP", 1),
                ("Plot", 1),
                ("Commandable", 0),
                ("Listening", 1),
            ];
            save.player = flagged(save.player.clone(), &flags);
            let companion = &mut save.companions[0].1;
            let flags = [("Min1HP", 1), ("IsDestroyable", 0), ("Listening", 1)];
            *companion = flagged(companion.clone(), &flags);
        }),
    ];
    for game in GAMES {
        let level = ground(game);
        // A known mod of the game that kjk's install shows, which the
        // import's record keeps.
        let found = save_import::mods::Found {
            by: Known::of(game).next().expect("each game has a known mod"),
            version: Version::Unknown,
            globals: ["a_global".to_string()].into(),
            modules: Default::default(),
            resources: 0,
            workshop: None,
        };
        for (case, change) in cases {
            let dir = scratch(&format!("{}-{}", game.key(), case.replace(' ', "-")));
            let (root, logs) = (dir.join("saves"), dir.join("logs"));
            let mut save = ground_save(game, &level);
            change(&mut save, &level);
            let with_mod = |translation: &mut Translation| {
                translation.mods.install = Fingerprint {
                    mods: vec![found.clone()],
                };
            };
            let (built, id) = import(game, &save, &level, with_mod, &root, &logs)
                .unwrap_or_else(|failure| panic!("{game:?}, {case}: {failure}"));
            assert_eq!(id, "0001", "{case}");
            let files = names_in(&root.join(&id));
            for file in ["meta.json", "save.kjkv", "screen.png", "story.json"] {
                assert!(files.iter().any(|name| name == file), "{case}: {files:?}");
            }
            let (_, meta) = saves::read(&root, &id).expect("the save reads back");
            assert_eq!(meta.name, imported_name(game));
            assert_eq!(meta.game.as_deref(), Some(game.key()));
            let character = meta.character.as_ref().expect("the made character");
            assert_eq!(character.name, "Tester", "{case}");
            let imported = meta.imported.as_ref().expect("the import's record");
            assert_eq!(imported.folder, "000001 - Game0");
            assert_eq!(imported.editor, "0.0.0");
            assert_eq!(imported.save_mods, vec![], "{case}");
            let recorded = saves::ImportedMod {
                name: found.by.short().to_string(),
                version: String::new(),
                evidence: "1 of its globals".to_string(),
            };
            assert_eq!(imported.install_mods, vec![recorded], "{case}");
            assert_eq!(names_in(&logs), vec![imported.report.clone()], "{case}");
            // Writing the story stamps it with the build and the time.
            let story = saves::read_story(&root, &id).expect("the story reads back");
            let unstamped = saves::story::Story {
                build: String::new(),
                saved: 0,
                ..story.clone()
            };
            assert_eq!(unstamped, built.story, "{case}");
            assert_eq!(story.gold, 1752, "{case}");
            let shot = std::fs::read(root.join(&id).join("screen.png")).expect("the picture");
            assert!(shot.starts_with(b"\x89PNG"), "{case}");
            match case {
                "an autosave" => {
                    let waypoint = level
                        .placed()
                        .iter()
                        .find(|facts| facts.tag == ARRIVAL)
                        .expect("the waypoint")
                        .position;
                    let [a, b] = [story.place.position, save_import::box_of(waypoint)];
                    let off = (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>().sqrt();
                    assert!(off <= build::LEADER_SLACK_M, "{game:?}: {off} m away");
                }
                "a companion in control" => assert_eq!(story.switched, Some(0)),
                "flags scripts set" => {
                    let flags: Vec<StoryFlags> = story
                        .party
                        .iter()
                        .map(|character| character.flags)
                        .collect();
                    let player = story_flags(&[
                        (Flag::MinOneHp, true),
                        (Flag::Plot, true),
                        (Flag::Commandable, false),
                        (Flag::Listening, true),
                    ]);
                    let companion = story_flags(&[
                        (Flag::MinOneHp, true),
                        (Flag::Destroyable, false),
                        (Flag::Listening, true),
                    ]);
                    assert_eq!(flags, vec![player, companion], "{game:?}");
                }
                _ => assert_eq!(story.switched, None),
            }
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

/// A check that fails refuses the import and says which check and why, and
/// nothing is written: neither a save nor a log.
#[test]
fn build_failure_writes_nothing() {
    approved_tests::init_stage_plugins();
    type Change = fn(&mut Translation);
    let cases: [(Change, build::Check); 2] = [
        // The rebuilt party holds other credits than the original save.
        (
            |translation| translation.story.gold += 5,
            build::Check::Original,
        ),
        // The story is in another module than the one planned.
        (
            |translation| translation.story.place.module = "elsewhere".into(),
            build::Check::Restore,
        ),
    ];
    for game in GAMES {
        let level = ground(game);
        for (change, check) in cases {
            let dir = scratch(&format!("{}-failure-{check:?}", game.key()));
            let (root, logs) = (dir.join("saves"), dir.join("logs"));
            let save = ground_save(game, &level);
            let failure = match import(game, &save, &level, change, &root, &logs) {
                Ok(_) => panic!("{game:?}: the check {check:?} passed"),
                Err(failure) => failure,
            };
            assert_eq!(failure.check, check, "{failure}");
            assert!(failure.to_string().contains(check.title()), "{failure}");
            assert!(!root.exists() && !logs.exists(), "{check:?}");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

/// An import never replaces a save. With the slots 0001 and 0003 taken, it
/// writes 0004, and the saves there keep every byte.
#[test]
fn build_writes_a_new_slot() {
    approved_tests::init_stage_plugins();
    for game in GAMES {
        let level = ground(game);
        let dir = scratch(&format!("{}-slot", game.key()));
        let (root, logs) = (dir.join("saves"), dir.join("logs"));
        let taken = ["0001", "0003"];
        for id in taken {
            std::fs::create_dir_all(root.join(id)).expect("a slot");
            std::fs::write(root.join(id).join("save.kjkv"), id).expect("a save");
        }
        let save = ground_save(game, &level);
        let (_, id) = import(game, &save, &level, |_| {}, &root, &logs)
            .unwrap_or_else(|failure| panic!("{game:?}: {failure}"));
        assert_eq!(id, "0004");
        assert_eq!(names_in(&root), vec!["0001", "0003", "0004"]);
        for id in taken {
            let bytes = std::fs::read(root.join(id).join("save.kjkv")).expect("the save");
            assert_eq!(bytes, id.as_bytes());
            assert_eq!(names_in(&root.join(id)), vec!["save.kjkv"]);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
