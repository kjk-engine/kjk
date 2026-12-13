//! The reader of saves from the original games (`fmt_odyssey::save`),
//! proposed 2026-12-13 for the vanilla save import's first phase
//! (`docs/vanilla-save-import-plan.md`), awaiting approval.
//!
//! Every save here is synthetic. It is built with the crate's own GFF and
//! ERF writers, so no player's data is in the repository. Two tests are
//! ignored and run by hand. `vanilla_saves_on_disk` reads every save under
//! the folder `KJK_VANILLA_SAVES` names. `vanilla_save_fuzz_long` mutates
//! saves for `KJK_FUZZ_SECONDS` seconds, starting from the synthetic saves
//! and from the saves under `KJK_FUZZ_SEEDS`.

use std::io::{Cursor, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use fmt_odyssey::ResType;
use fmt_odyssey::erf::{self, Erf, ErfKind};
use fmt_odyssey::gff::{Gff, GffField, GffStruct, GffValue, LocString};
use fmt_odyssey::save::{self, Problem, SWITCH_MARK, VanillaSave};

// --- Building synthetic saves ----------------------------------------------

type Fields = Vec<(&'static str, GffValue)>;

fn text(value: &str) -> GffValue {
    GffValue::String(value.as_bytes().to_vec())
}

fn resref(value: &str) -> GffValue {
    GffValue::ResRef(value.as_bytes().to_vec())
}

fn float(value: f32) -> GffValue {
    GffValue::Float(value.to_bits())
}

fn name(value: &str) -> GffValue {
    GffValue::LocString(LocString {
        strref: u32::MAX,
        strings: vec![(0, value.as_bytes().to_vec())],
    })
}

fn node(id: u32, fields: Fields) -> GffStruct {
    GffStruct {
        id,
        fields: fields
            .into_iter()
            .map(|(label, value)| GffField {
                label: label.as_bytes().to_vec(),
                value,
            })
            .collect(),
    }
}

fn list(items: Vec<GffStruct>) -> GffValue {
    GffValue::List(items)
}

fn child(id: u32, fields: Fields) -> GffValue {
    GffValue::Struct(Box::new(node(id, fields)))
}

fn gff(kind: &[u8; 4], fields: Fields) -> Vec<u8> {
    Gff {
        file_type: *kind,
        root: node(u32::MAX, fields),
    }
    .write()
}

/// A `SWVarTable` with these boolean words and numbers.
fn var_table(words: &[u32], numbers: &[u8]) -> (&'static str, GffValue) {
    let words = words
        .iter()
        .map(|&word| node(0, vec![("Variable", GffValue::Dword(word))]));
    let numbers = numbers
        .iter()
        .map(|&number| node(0, vec![("Variable", GffValue::Byte(number))]));
    (
        "SWVarTable",
        child(
            0,
            vec![
                ("BitArray", list(words.collect())),
                ("ByteArray", list(numbers.collect())),
            ],
        ),
    )
}

fn item(id: u32, tag: &str, slots: Option<[i32; 6]>) -> GffStruct {
    let mut fields: Fields = vec![
        ("BaseItem", GffValue::Int(12)),
        ("Tag", text(tag)),
        ("LocalizedName", name("A blaster")),
        ("StackSize", GffValue::Word(3)),
        ("Charges", GffValue::Byte(5)),
        ("Plot", GffValue::Byte(1)),
        ("Dropable", GffValue::Byte(0)),
        ("Identified", GffValue::Byte(1)),
        ("NonEquippable", GffValue::Byte(0)),
        ("Upgrades", GffValue::Dword(0b101)),
    ];
    if let Some(slots) = slots {
        let labels = [
            "UpgradeSlot0",
            "UpgradeSlot1",
            "UpgradeSlot2",
            "UpgradeSlot3",
            "UpgradeSlot4",
            "UpgradeSlot5",
        ];
        fields.extend(labels.into_iter().zip(slots.map(GffValue::Int)));
    }
    node(id, fields)
}

/// A creature's fields: hit points `[base, current, max]`, Force points
/// `[base, current, max]`.
fn creature(tag: &str, subrace: u8, hit: [i16; 3], force: [i16; 3]) -> Fields {
    vec![
        ("Tag", text(tag)),
        ("FirstName", name("Test")),
        ("SubraceIndex", GffValue::Byte(subrace)),
        ("HitPoints", GffValue::Short(hit[0])),
        ("CurrentHitPoints", GffValue::Short(hit[1])),
        ("MaxHitPoints", GffValue::Short(hit[2])),
        ("ForcePoints", GffValue::Short(force[0])),
        ("CurrentForce", GffValue::Short(force[1])),
        ("MaxForcePoints", GffValue::Short(force[2])),
        ("BonusForcePoints", GffValue::Short(0)),
        ("XPosition", float(1.5)),
        ("YPosition", float(-2.0)),
        ("ZPosition", float(0.25)),
        (
            "Equip_ItemList",
            list(vec![
                item(262_144, "w_blaste_01", Some([-1, 3, -1, -1, -1, -1])),
                item(2, "a_robe_01", Some([-1; 6])),
            ]),
        ),
        ("ItemList", list(vec![item(0, "g_i_medeqpmnt01", None)])),
        var_table(&[1 << 10], &[7]),
    ]
}

fn info() -> Vec<u8> {
    let mut fields: Fields = vec![
        ("SAVEGAMENAME", text("Test save")),
        ("AREANAME", text("Test area")),
        ("LASTMODULE", text("TESTMOD")),
        ("TIMEPLAYED", GffValue::Dword(4321)),
        ("CHEATUSED", GffValue::Byte(2)),
        ("PCAUTOSAVE", GffValue::Byte(0)),
        ("GAMEPLAYHINT", GffValue::Byte(3)),
        ("PORTRAIT0", resref("po_ptest")),
        ("PORTRAIT1", resref("")),
        ("PCNAME", text("Tester")),
        ("TIMESTAMP", GffValue::Dword64(131_134_130_252_970_000)),
        ("SAVENUMBER", GffValue::Dword(7)),
    ];
    let hints = [
        "STORYHINT0",
        "STORYHINT1",
        "STORYHINT2",
        "STORYHINT3",
        "STORYHINT4",
        "STORYHINT5",
        "STORYHINT6",
        "STORYHINT7",
        "STORYHINT8",
        "STORYHINT9",
    ];
    fields.extend(
        (0u8..)
            .zip(hints)
            .map(|(n, label)| (label, GffValue::Byte(n))),
    );
    gff(b"NFO ", fields)
}

fn names(prefix: &str, count: usize) -> GffValue {
    list(
        (0..count)
            .map(|n| node(0, vec![("Name", text(&format!("{prefix}{n}")))]))
            .collect(),
    )
}

/// 24 bytes for each location, with room for 100.
fn locations(places: &[[f32; 6]]) -> Vec<u8> {
    let mut bytes = vec![0u8; 2400];
    for (index, place) in places.iter().enumerate() {
        for (k, value) in place.iter().enumerate() {
            let at = index * 24 + k * 4;
            bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
    }
    bytes
}

/// Nine booleans of which b0, b2 and b8 are set, three numbers (254 is -2),
/// two locations and one string.
fn globals_fields() -> Fields {
    vec![
        ("CatBoolean", names("b", 9)),
        ("ValBoolean", GffValue::Void(vec![0b1010_0000, 0b1000_0000])),
        ("CatNumber", names("n", 3)),
        ("ValNumber", GffValue::Void(vec![254, 127, 128])),
        ("CatLocation", names("l", 2)),
        (
            "ValLocation",
            GffValue::Void(locations(&[
                [1.0, 2.0, 3.0, 0.0, 1.0, 0.0],
                [4.0, 5.0, 6.0, 1.0, 0.0, 0.0],
            ])),
        ),
        ("CatString", names("s", 1)),
        (
            "ValString",
            list(vec![node(0, vec![("String", text("hello"))])]),
        ),
    ]
}

fn availability(prefix: &str, count: usize, available: &[usize]) -> GffValue {
    let (avail, select) = if prefix == "NPC" {
        ("PT_NPC_AVAIL", "PT_NPC_SELECT")
    } else {
        ("PT_PUP_AVAIL", "PT_PUP_SELECT")
    };
    list(
        (0..count)
            .map(|n| {
                let on = u8::from(available.contains(&n));
                node(
                    0,
                    vec![(avail, GffValue::Byte(on)), (select, GffValue::Byte(on))],
                )
            })
            .collect(),
    )
}

fn party_fields(tutorials: usize) -> Fields {
    let numbers = |label: &'static str, values: &[i32]| -> Vec<GffStruct> {
        values
            .iter()
            .map(|&value| node(0, vec![(label, GffValue::Int(value))]))
            .collect()
    };
    // KOTOR 2 writes some single values into the last struct of a list.
    let with_last = |mut nodes: Vec<GffStruct>, extra: Fields| {
        if let Some(last) = nodes.last_mut() {
            last.fields.extend(node(0, extra).fields);
        }
        list(nodes)
    };
    let mut cards = numbers("PT_PAZAAKCOUNT", &[2, 0, 1]);
    // The last entry is not a card. It is the cheat flag, a BYTE.
    cards.push(node(0, vec![("PT_PAZAAKCOUNT", GffValue::Byte(1))]));
    let costs = vec![
        node(0, vec![("PT_COST_MULT_VAL", float(1.0))]),
        node(0, vec![("PT_COST_MULT_VAL", float(1.5))]),
    ];
    vec![
        ("PT_PCNAME", text("Tester")),
        ("PT_GOLD", GffValue::Dword(1752)),
        ("PT_ITEM_COMPONEN", GffValue::Dword(100)),
        ("PT_ITEM_CHEMICAL", GffValue::Dword(6)),
        ("PT_XP_POOL", GffValue::Dword(49_020)),
        ("PT_PLAYEDSECONDS", GffValue::Dword(4321)),
        ("PT_CONTROLLED_NP", GffValue::Int(-1)),
        ("PT_SOLOMODE", GffValue::Byte(1)),
        ("PT_CHEAT_USED", GffValue::Byte(0)),
        ("PT_NUM_MEMBERS", GffValue::Byte(2)),
        (
            "PT_MEMBERS",
            list(vec![
                node(
                    0,
                    vec![
                        ("PT_MEMBER_ID", GffValue::Int(1)),
                        ("PT_IS_LEADER", GffValue::Byte(0)),
                    ],
                ),
                node(
                    0,
                    vec![
                        ("PT_MEMBER_ID", GffValue::Int(0)),
                        ("PT_IS_LEADER", GffValue::Byte(1)),
                    ],
                ),
            ]),
        ),
        ("PT_NUM_PUPPETS", GffValue::Byte(1)),
        ("PT_PUPPETS", list(numbers("PT_PUPPET_ID", &[0]))),
        ("PT_AVAIL_PUPS", availability("PUP", 3, &[0])),
        ("PT_AVAIL_NPCS", availability("NPC", 12, &[0, 1])),
        (
            "PT_INFLUENCE",
            list(numbers(
                "PT_NPC_INFLUENCE",
                &[58, 50, -1, -1, -1, -1, 50, -1, 66, -1, -1, -1],
            )),
        ),
        ("PT_AISTATE", GffValue::Int(0)),
        ("PT_FOLLOWSTATE", GffValue::Int(0)),
        (
            "GlxyMap",
            child(
                0,
                vec![
                    ("GlxyMapNumPnts", GffValue::Int(16)),
                    ("GlxyMapPlntMsk", GffValue::Dword(0x0400_0804)),
                    ("GlxyMapSelPnt", GffValue::Int(10)),
                ],
            ),
        ),
        ("PT_PAZAAKCARDS", list(cards)),
        (
            "PT_PAZSIDELIST",
            with_last(
                numbers("PT_PAZSIDECARD", &[6, 7, -1]),
                vec![
                    ("FORFEITVIOL", GffValue::Int(2)),
                    ("FORFEITCONDS", GffValue::Int(3)),
                ],
            ),
        ),
        ("PT_TUT_WND_SHOWN", GffValue::Void(vec![0xfd; tutorials])),
        ("PT_LAST_GUI_PNL", GffValue::Int(7)),
        (
            "PT_COST_MULT_LIS",
            with_last(
                costs,
                vec![
                    ("PT_DISABLEMAP", GffValue::Int(1)),
                    ("PT_DISABLEREGEN", GffValue::Int(0)),
                    ("XP", GffValue::Int(5)),
                ],
            ),
        ),
        // A value in the root, where the game never writes it, is not read.
        ("PT_DISABLEMAP", GffValue::Int(0)),
        (
            "JNL_Entries",
            list(vec![node(
                0,
                vec![
                    ("JNL_PlotID", text("tutorial_fix_ebo")),
                    ("JNL_State", GffValue::Int(90)),
                    ("JNL_Date", GffValue::Dword(140)),
                    ("JNL_Time", GffValue::Dword(574_481)),
                ],
            )]),
        ),
    ]
}

/// A pending event of kind `kind`, with `EventData` when `data` is given.
fn event(kind: u32, data: Option<Fields>) -> GffStruct {
    let mut fields: Fields = vec![
        ("Day", GffValue::Dword(3)),
        ("Time", GffValue::Dword(1000 + kind)),
        ("ObjectId", GffValue::Dword(7)),
        ("CallerId", GffValue::Dword(8)),
        ("EventId", GffValue::Dword(kind)),
    ];
    fields.extend(data.map(|data| ("EventData", child(0, data))));
    node(0xABCD, fields)
}

fn module_ifo() -> Vec<u8> {
    let mut player = creature("", 0, [54, 54, 105], [40, 40, 112]);
    player.push(("Mod_IsPrimaryPlr", GffValue::Byte(1)));
    let script = vec![
        ("CodeSize", GffValue::Int(4)),
        ("Code", GffValue::Void(vec![1, 2, 3, 4])),
    ];
    gff(
        b"IFO ",
        vec![
            ("Mod_PlayerList", list(vec![node(0xBEAD, player)])),
            var_table(&[1 << 9], &[]),
            // A delayed script command, and an event of kind 11, which never
            // has `EventData`.
            (
                "EventQueue",
                list(vec![event(1, Some(script)), event(11, None)]),
            ),
        ],
    )
}

/// An `AreaMap` with these sizes and data.
fn area_map(width: i32, height: i32, size: u32, data: Vec<u8>) -> (&'static str, GffValue) {
    (
        "AreaMap",
        child(
            0,
            vec![
                ("AreaMapResX", GffValue::Int(width)),
                ("AreaMapResY", GffValue::Int(height)),
                ("AreaMapDataSize", GffValue::Dword(size)),
                ("AreaMapData", GffValue::Void(data)),
            ],
        ),
    )
}

/// A map 3 wide and 1 high: a grid of 4 by 2 cells, which fit in one word.
/// Cells (0, 0) and (1, 1) are explored, bits 0 and 5.
fn explored_map() -> (&'static str, GffValue) {
    area_map(3, 1, 4, 0b10_0001u32.to_le_bytes().to_vec())
}

fn git() -> Vec<u8> {
    let door = node(
        0,
        vec![
            ("Tag", text("door_bashed")),
            ("X", float(10.0)),
            ("Y", float(20.0)),
            ("Z", float(0.0)),
            ("CurrentHP", GffValue::Short(-3)),
        ],
    );
    let chest = node(
        0,
        vec![
            ("Tag", text("chest")),
            ("X", float(1.0)),
            ("Y", float(1.0)),
            ("Z", float(1.0)),
            ("ItemList", list(vec![item(0, "g_w_blstrpstl001", None)])),
        ],
    );
    let trigger = node(
        0,
        vec![
            ("Tag", text("ambush")),
            ("XPosition", float(3.0)),
            ("YPosition", float(4.0)),
            ("ZPosition", float(5.0)),
            var_table(&[1], &[]),
        ],
    );
    gff(
        b"GIT ",
        vec![
            var_table(&[0, 1 << 1], &[]),
            (
                "AreaProperties",
                child(
                    100,
                    vec![
                        ("Unescapable", GffValue::Byte(1)),
                        ("DisableTransit", GffValue::Byte(0)),
                    ],
                ),
            ),
            (
                "Creature List",
                list(vec![node(0, creature("guard", 0, [10, 4, 20], [0, 0, 0]))]),
            ),
            ("Door List", list(vec![door])),
            ("Placeable List", list(vec![chest])),
            ("TriggerList", list(vec![trigger])),
            ("Encounter List", list(vec![])),
            ("StoreList", list(vec![])),
            ("List", list(vec![item(0, "dropped", None)])),
            explored_map(),
        ],
    )
}

type Entries = Vec<(String, ResType, Vec<u8>)>;

fn entry(name: &str, restype: ResType, bytes: Vec<u8>) -> (String, ResType, Vec<u8>) {
    (name.to_string(), restype, bytes)
}

fn module_entries() -> Entries {
    vec![
        entry("module", ResType::IFO, module_ifo()),
        entry("testarea", ResType::GIT, git()),
        entry(
            "testarea",
            ResType::ARE,
            gff(b"ARE ", vec![("Tag", text("x"))]),
        ),
    ]
}

fn utc(fields: Fields) -> Vec<u8> {
    gff(b"UTC ", fields)
}

/// A save with every part a reader reads, made like a KOTOR 2 save on a
/// module `testmod` after visiting `othermod`.
struct Synthetic {
    files: Vec<(String, Vec<u8>)>,
    game_kind: ErfKind,
    /// `SAVEGAME.sav`'s entries. A module's archive is its own entries.
    game: Vec<(String, ResType, Inner)>,
}

enum Inner {
    Bytes(Vec<u8>),
    Module(ErfKind, Entries),
}

fn tga(width: u16, height: u16) -> Vec<u8> {
    let mut bytes = vec![0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    bytes.extend_from_slice(&width.to_le_bytes());
    bytes.extend_from_slice(&height.to_le_bytes());
    bytes.extend_from_slice(&[32, 8]);
    for pixel in 0..u32::from(width) * u32::from(height) {
        bytes.extend_from_slice(&[pixel as u8, 0x20, 0x40, 0xff]);
    }
    bytes
}

impl Synthetic {
    fn new() -> Synthetic {
        Synthetic {
            files: vec![
                ("savenfo.res".into(), info()),
                ("GLOBALVARS.res".into(), gff(b"GVT ", globals_fields())),
                ("PARTYTABLE.res".into(), gff(b"PT  ", party_fields(33))),
                ("Screen.tga".into(), tga(4, 2)),
            ],
            game_kind: ErfKind::Mod,
            game: vec![
                (
                    "testmod".into(),
                    ResType::SAV,
                    Inner::Module(ErfKind::Mod, module_entries()),
                ),
                (
                    "othermod".into(),
                    ResType::SAV,
                    Inner::Module(ErfKind::Mod, module_entries()),
                ),
                (
                    "availnpc0".into(),
                    ResType::UTC,
                    Inner::Bytes(utc(creature("atton", 0, [54, 54, 72], [0, 9, 0]))),
                ),
                (
                    "availnpc1".into(),
                    ResType::UTC,
                    Inner::Bytes(utc(creature("baodur", 3, [54, 54, 72], [48, 428, 0]))),
                ),
                (
                    "availpup0".into(),
                    ResType::UTC,
                    Inner::Bytes(utc(creature("remote", 0, [1, 1, 1], [0, 0, 0]))),
                ),
                (
                    "inventory".into(),
                    ResType::RES,
                    Inner::Bytes(gff(
                        b"INV ",
                        vec![("ItemList", list(vec![item(0, "203_benokblaster", None)]))],
                    )),
                ),
                (
                    "repute".into(),
                    ResType::FAC,
                    Inner::Bytes(gff(
                        b"FAC ",
                        vec![
                            (
                                "FactionList",
                                list(vec![node(
                                    0,
                                    vec![
                                        ("FactionName", text("Player")),
                                        ("FactionParentID", GffValue::Dword(u32::MAX)),
                                        ("FactionGlobal", GffValue::Word(1)),
                                    ],
                                )]),
                            ),
                            (
                                "RepList",
                                list(vec![node(
                                    0,
                                    vec![
                                        ("FactionID1", GffValue::Dword(0)),
                                        ("FactionID2", GffValue::Dword(1)),
                                        ("FactionRep", GffValue::Dword(5)),
                                    ],
                                )]),
                            ),
                        ],
                    )),
                ),
                (
                    "pc".into(),
                    ResType::UTC,
                    Inner::Bytes(utc(creature("", 0, [42, 42, 89], [56, 56, 124]))),
                ),
            ],
        }
    }

    fn game_bytes(&self) -> Vec<u8> {
        let entries: Entries = self
            .game
            .iter()
            .map(|(name, restype, inner)| {
                let bytes = match inner {
                    Inner::Bytes(bytes) => bytes.clone(),
                    Inner::Module(kind, entries) => {
                        erf::write(*kind, entries).expect("a module archive writes")
                    }
                };
                (name.clone(), *restype, bytes)
            })
            .collect();
        erf::write(self.game_kind, &entries).expect("SAVEGAME.sav writes")
    }

    fn all_files(&self) -> Vec<(String, Vec<u8>)> {
        let mut files = self.files.clone();
        files.push(("SAVEGAME.sav".into(), self.game_bytes()));
        files
    }

    fn read(&self) -> VanillaSave {
        save::read_files("000001 - Game0", self.all_files())
    }

    fn file(&mut self, name: &str) -> &mut Vec<u8> {
        &mut self
            .files
            .iter_mut()
            .find(|(file, _)| file == name)
            .unwrap_or_else(|| panic!("the synthetic save has {name}"))
            .1
    }

    fn inner(&mut self, name: &str) -> &mut Inner {
        &mut self
            .game
            .iter_mut()
            .find(|(entry, _, _)| entry == name)
            .unwrap_or_else(|| panic!("SAVEGAME.sav has {name}"))
            .2
    }

    fn inner_bytes(&mut self, name: &str) -> &mut Vec<u8> {
        match self.inner(name) {
            Inner::Bytes(bytes) => bytes,
            Inner::Module(..) => panic!("{name} is a module's archive"),
        }
    }

    fn module_entry(&mut self, module: &str, entry: &str) -> &mut Vec<u8> {
        match self.inner(module) {
            Inner::Module(_, entries) => {
                &mut entries
                    .iter_mut()
                    .find(|(name, restype, _)| format!("{name}.{restype}") == entry)
                    .unwrap_or_else(|| panic!("{module} has {entry}"))
                    .2
            }
            Inner::Bytes(_) => panic!("{module} is not a module's archive"),
        }
    }
}

/// The file (and field) of every part of `save` that did not read.
fn failing(save: &VanillaSave) -> Vec<String> {
    save.problems()
        .into_iter()
        .map(|error| match &error.field {
            Some(field) => format!("{}: {field}", error.file),
            None => error.file.clone(),
        })
        .collect()
}

fn cut(bytes: &mut Vec<u8>) {
    bytes.truncate(bytes.len() / 2);
}

// --- What the reader reads ---------------------------------------------------

#[test]
fn vanilla_save_reads_every_part() {
    let save = Synthetic::new().read();
    assert!(failing(&save).is_empty(), "{:?}", failing(&save));
    assert!(!save.compressed);
    assert_eq!(save.folder, "000001 - Game0");

    let info = save.info.as_ref().expect("savenfo.res");
    assert_eq!(info.save_name, "Test save");
    assert_eq!(info.last_module, "testmod", "module names are lowercased");
    assert_eq!(info.time_played, 4321);
    assert_eq!(info.cheat_used, 2);
    assert_eq!(info.story_hint, None);
    assert_eq!(info.story_hints, (0..10).collect::<Vec<i64>>());
    assert_eq!(info.portraits, [Some("po_ptest".into()), None, None]);
    assert_eq!(info.pc_name.as_deref(), Some("Tester"));
    assert_eq!(info.timestamp, Some(131_134_130_252_970_000));

    let game = save.game.as_ref().expect("SAVEGAME.sav");
    assert_eq!(game.kind, ErfKind::Mod);
    let modules: Vec<&str> = game.modules.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(modules, ["testmod", "othermod"]);
    let numbers: Vec<u32> = game.companions.iter().map(|c| c.number).collect();
    assert_eq!(numbers, [0, 1]);
    assert_eq!(game.puppets.len(), 1);
    assert!(game.pc.as_ref().is_some_and(Result::is_ok));
    let inventory = game.inventory.as_ref().expect("inventory.res");
    assert_eq!(inventory[0].tag, "203_benokblaster");
    let reputation = game.reputation.as_ref().expect("repute.fac");
    assert_eq!(reputation.factions[0].name, "Player");
    assert_eq!(reputation.standings[0].value, 5);
    assert!(game.others.is_empty(), "{:?}", game.others);

    let screen = save.screen.as_ref().expect("Screen.tga");
    assert_eq!((screen.width, screen.height), (4, 2));
    assert_eq!(screen.rgba.len(), 4 * 2 * 4);
}

#[test]
fn global_booleans_first_name_in_highest_bit() {
    let save = Synthetic::new().read();
    let globals = save.globals.as_ref().expect("GLOBALVARS.res");
    let set: Vec<&str> = globals
        .booleans
        .iter()
        .filter(|(_, on)| *on)
        .map(|(name, _)| name.as_str())
        .collect();
    assert_eq!(set, ["b0", "b2", "b8"]);
    assert_eq!(globals.booleans.len(), 9);
}

#[test]
fn global_numbers_are_signed_bytes() {
    let save = Synthetic::new().read();
    let globals = save.globals.as_ref().expect("GLOBALVARS.res");
    let numbers: Vec<(&str, i8)> = globals
        .numbers
        .iter()
        .map(|(name, value)| (name.as_str(), *value))
        .collect();
    assert_eq!(numbers, [("n0", -2), ("n1", 127), ("n2", -128)]);
    assert_eq!(globals.strings, [("s0".to_string(), "hello".to_string())]);
}

/// A global location is a position and a facing vector, 24 bytes in all.
/// The facing of the first is 90 degrees, `(cos 90, sin 90, 0)`.
#[test]
fn global_locations_take_24_bytes() {
    let save = Synthetic::new().read();
    let globals = save.globals.as_ref().expect("GLOBALVARS.res");
    let [(first, a), (second, b)] = &globals.locations[..] else {
        panic!("two locations, found {:?}", globals.locations);
    };
    assert_eq!(
        (first.as_str(), a.position, a.facing),
        ("l0", [1.0, 2.0, 3.0], [0.0, 1.0, 0.0])
    );
    assert_eq!(
        (second.as_str(), b.position, b.facing),
        ("l1", [4.0, 5.0, 6.0], [1.0, 0.0, 0.0])
    );
}

/// The game writes the globals in the order of its hash table, not in
/// `globalcat.2da`'s order. Each value belongs to the name at the same
/// position in the file's own catalog, whatever the names' order.
#[test]
fn global_names_pair_by_position() {
    let catalog = |names: &[&str]| {
        list(
            names
                .iter()
                .map(|name| node(0, vec![("Name", text(name))]))
                .collect(),
        )
    };
    let mut fields = globals_fields();
    fields.retain(|(label, _)| !matches!(*label, "CatBoolean" | "CatNumber"));
    fields.push((
        "CatBoolean",
        catalog(&["zeta", "alpha", "K_MID", "b", "a", "c", "e", "d", "f"]),
    ));
    fields.push(("CatNumber", catalog(&["n_last", "n_first", "n_mid"])));
    let mut synthetic = Synthetic::new();
    *synthetic.file("GLOBALVARS.res") = gff(b"GVT ", fields);
    let save = synthetic.read();
    let globals = save.globals.as_ref().expect("GLOBALVARS.res");
    let set: Vec<&str> = globals
        .booleans
        .iter()
        .filter(|(_, on)| *on)
        .map(|(name, _)| name.as_str())
        .collect();
    assert_eq!(set, ["zeta", "K_MID", "f"]);
    let numbers: Vec<(&str, i8)> = globals
        .numbers
        .iter()
        .map(|(name, value)| (name.as_str(), *value))
        .collect();
    assert_eq!(numbers, [("n_last", -2), ("n_first", 127), ("n_mid", -128)]);
}

/// `ValBoolean` needs one bit for each name, which is `count / 8` bytes
/// rounded up. The game writes `count / 8 + 1` bytes, one more than that
/// when the count is a multiple of 8. A longer buffer reads, and a shorter
/// one is a fault that names the field.
#[test]
fn global_booleans_need_a_bit_for_each_name() {
    let read = |count: usize, size: usize| {
        let mut fields = globals_fields();
        fields.retain(|(label, _)| !matches!(*label, "CatBoolean" | "ValBoolean"));
        fields.push(("CatBoolean", names("b", count)));
        fields.push(("ValBoolean", GffValue::Void(vec![0xff; size])));
        let mut synthetic = Synthetic::new();
        *synthetic.file("GLOBALVARS.res") = gff(b"GVT ", fields);
        synthetic.read().globals
    };
    for count in [0usize, 1, 7, 8, 9, 16, 160] {
        let needed = count.div_ceil(8);
        let written = count / 8 + 1;
        for size in [needed, written, written + 5] {
            let globals = read(count, size).expect("a buffer with a bit for each name reads");
            assert_eq!(globals.booleans.len(), count);
            assert!(
                globals.booleans.iter().all(|(_, on)| *on),
                "{count} booleans in {size} bytes"
            );
        }
        if needed > 0 {
            let error = read(count, needed - 1).expect_err("a short buffer is a fault");
            assert_eq!(
                (error.field.as_deref(), error.problem),
                (
                    Some("ValBoolean"),
                    Problem::Length {
                        unit: "bytes",
                        expected: needed as u64,
                        found: needed as u64 - 1,
                        exact: false,
                    }
                ),
                "{count} booleans"
            );
        }
    }
}

/// A list of global values longer than its names need reads, and its
/// extra values are ignored. A save from a modded game or a save editor can
/// have one.
#[test]
fn global_values_longer_than_needed_are_ignored() {
    let plain = Synthetic::new().read().globals.expect("GLOBALVARS.res");
    for label in ["ValBoolean", "ValNumber", "ValLocation", "ValString"] {
        let mut fields = globals_fields();
        for (known, value) in &mut fields {
            if *known != label {
                continue;
            }
            match value {
                GffValue::Void(bytes) => bytes.extend([0xff; 7]),
                GffValue::List(strings) => strings.push(node(0, vec![("String", text("extra"))])),
                _ => panic!("{label} is a VOID field or a list"),
            }
        }
        let mut synthetic = Synthetic::new();
        *synthetic.file("GLOBALVARS.res") = gff(b"GVT ", fields);
        let globals = synthetic.read().globals.expect(label);
        assert_eq!(globals, plain, "{label}");
    }
}

/// The K1 code asks for the GFF version `V2.0` when it writes
/// `GLOBALVARS.res`. A save whose GFF files have that version reads.
#[test]
fn gff_version_2_reads() {
    let plain = Synthetic::new().read();
    let mut synthetic = Synthetic::new();
    for (name, bytes) in &mut synthetic.files {
        if name.ends_with(".res") {
            bytes[4..8].copy_from_slice(b"V2.0");
        }
    }
    let save = synthetic.read();
    assert!(failing(&save).is_empty(), "{:?}", failing(&save));
    assert_eq!(save.globals, plain.globals);
    assert_eq!(save.party, plain.party);
}

#[test]
fn counts_that_do_not_match() {
    // (what is changed, the field named, the problem)
    let globals = |label: &'static str, value: GffValue| {
        let mut fields = globals_fields();
        fields.retain(|(known, _)| *known != label);
        fields.push((label, value));
        ("GLOBALVARS.res", gff(b"GVT ", fields))
    };
    let party = |label: &'static str, value: GffValue| {
        let mut fields = party_fields(33);
        fields.retain(|(known, _)| *known != label);
        fields.push((label, value));
        ("PARTYTABLE.res", gff(b"PT  ", fields))
    };
    // A list of values shorter than its names need.
    let short = |unit, expected, found| Problem::Length {
        unit,
        expected,
        found,
        exact: false,
    };
    let cases = [
        (
            globals("ValBoolean", GffValue::Void(vec![0xff])),
            "ValBoolean",
            short("bytes", 2, 1),
        ),
        (
            globals("ValNumber", GffValue::Void(vec![1, 2])),
            "ValNumber",
            short("bytes", 3, 2),
        ),
        (
            globals("ValLocation", GffValue::Void(vec![0; 47])),
            "ValLocation",
            short("bytes", 48, 47),
        ),
        (
            globals("ValString", list(vec![])),
            "ValString",
            short("strings", 1, 0),
        ),
        (
            globals("ValNumber", text("not bytes")),
            "ValNumber",
            Problem::FieldType {
                expected: "a VOID field",
            },
        ),
        (
            party("PT_NUM_MEMBERS", GffValue::Byte(3)),
            "PT_NUM_MEMBERS",
            Problem::Count {
                declared: 3,
                found: 2,
            },
        ),
        (
            party("PT_NUM_PUPPETS", GffValue::Byte(0)),
            "PT_NUM_PUPPETS",
            Problem::Count {
                declared: 0,
                found: 1,
            },
        ),
    ];
    for ((file, bytes), field, problem) in cases {
        let mut synthetic = Synthetic::new();
        *synthetic.file(file) = bytes;
        let save = synthetic.read();
        let errors = save.problems();
        let [error] = &errors[..] else {
            panic!("{field}: one part fails, found {:?}", failing(&save));
        };
        assert_eq!(
            (error.file.as_str(), error.field.as_deref()),
            (file, Some(field))
        );
        assert_eq!(error.problem, problem, "{field}");
    }
    // A missing list of values with names to fill is missing, not short.
    let mut fields = globals_fields();
    fields.retain(|(label, _)| *label != "ValBoolean");
    let mut synthetic = Synthetic::new();
    *synthetic.file("GLOBALVARS.res") = gff(b"GVT ", fields);
    let save = synthetic.read();
    let error = save.globals.expect_err("ValBoolean is missing");
    assert_eq!(
        (error.field.as_deref(), error.problem),
        (Some("ValBoolean"), Problem::Missing)
    );
}

#[test]
fn hit_points_count_from_their_base() {
    // (subrace, hit points [base, current, max], Force points, hp, fp)
    let cases = [
        // The K1 player at full health.
        (0, [0, 0, 13], [0, 0, 0], 13, 0),
        // The KOTOR 2 Telos player, 105 of 105.
        (0, [54, 54, 105], [40, 40, 112], 105, 112),
        (0, [10, 4, 20], [40, 10, 112], 14, 82),
        // A Wookiee (subrace 1) and a beast (subrace 2) follow the same
        // rule. A Wookiee at full health has exactly its maximum.
        (1, [48, 48, 90], [0, 0, 0], 90, 0),
        (1, [30, 5, 99], [0, 0, 0], 74, 0),
        (2, [8, -2, 50], [0, 0, 0], 40, 0),
        // Bao-Dur's subrace (3), with stray Force points and a maximum of 0.
        (3, [54, 54, 72], [48, 428, 0], 72, 0),
        // A dead creature comes out at -11.
        (0, [20, -11, 20], [0, 0, 0], -11, 0),
    ];
    for (subrace, hit, force, hp, fp) in cases {
        let fields = creature("x", subrace, hit, force);
        let read = save::Creature::read(&node(0, fields));
        assert_eq!(
            (read.current_hp(), read.current_fp()),
            (hp, fp),
            "{subrace} {hit:?} {force:?}"
        );
    }
}

#[test]
fn party_table_reads_labels_cut_short() {
    for (tutorials, label) in [(6, "K1"), (33, "KOTOR 2")] {
        let mut synthetic = Synthetic::new();
        *synthetic.file("PARTYTABLE.res") = gff(b"PT  ", party_fields(tutorials));
        let save = synthetic.read();
        let party = save.party.as_ref().expect("PARTYTABLE.res");
        assert_eq!(party.tutorials.len(), tutorials, "{label}");
        assert_eq!(party.components, Some(100));
        assert_eq!(party.chemicals, Some(6));
        assert_eq!(party.controlled_npc, -1);
        assert_eq!(party.cost_multipliers, [1.0, 1.5]);
    }
    let save = Synthetic::new().read();
    let party = save.party.as_ref().expect("PARTYTABLE.res");
    assert_eq!(party.gold, 1752);
    assert_eq!(party.xp_pool, 49_020);
    assert!(party.solo_mode);
    let leaders: Vec<(i64, bool)> = party.members.iter().map(|m| (m.id, m.leader)).collect();
    assert_eq!(leaders, [(1, false), (0, true)]);
    assert_eq!(party.puppets, [0]);
    assert_eq!(party.available_npcs.len(), 12);
    assert!(party.available_npcs[1].available && !party.available_npcs[2].available);
    assert_eq!(party.influence.as_ref().map(|i| i[8]), Some(66));
    assert_eq!(party.journal[0].plot_id, "tutorial_fix_ebo");
    assert_eq!(party.journal[0].time, 574_481);
}

/// KOTOR 2 writes some single values into the last struct of a list, and
/// never into the root.
#[test]
fn party_table_fields_in_the_last_struct_of_a_list() {
    let save = Synthetic::new().read();
    let party = save.party.as_ref().expect("PARTYTABLE.res");
    assert_eq!(
        (party.disable_map, party.disable_regen),
        (Some(true), Some(false)),
        "from the last struct of PT_COST_MULT_LIS"
    );
    assert_eq!(
        (party.forfeit_violation, party.forfeit_conditions),
        (Some(2), Some(3)),
        "from the last struct of PT_PAZSIDELIST"
    );
    assert_eq!(party.pazaak_side_deck, [6, 7, -1]);

    // K1 writes none of them.
    let mut fields = party_fields(6);
    for (label, value) in &mut fields {
        if matches!(*label, "PT_COST_MULT_LIS" | "PT_PAZSIDELIST") {
            *value = list(vec![node(0, vec![])]);
        }
    }
    let mut synthetic = Synthetic::new();
    *synthetic.file("PARTYTABLE.res") = gff(b"PT  ", fields);
    let save = synthetic.read();
    let party = save.party.as_ref().expect("PARTYTABLE.res");
    assert_eq!((party.disable_map, party.forfeit_violation), (None, None));
}

/// The last entry of `PT_PAZAAKCARDS` is a BYTE with the cheat flag, not a
/// card.
#[test]
fn pazaak_cards_end_with_the_cheat_flag() {
    let save = Synthetic::new().read();
    let party = save.party.as_ref().expect("PARTYTABLE.res");
    assert_eq!(party.pazaak_cards, [2, 0, 1]);
    assert!(party.pazaak_cheat_used);

    let mut fields = party_fields(33);
    fields.retain(|(label, _)| *label != "PT_PAZAAKCARDS");
    let mut synthetic = Synthetic::new();
    *synthetic.file("PARTYTABLE.res") = gff(b"PT  ", fields);
    let save = synthetic.read();
    let party = save.party.as_ref().expect("PARTYTABLE.res");
    assert!(party.pazaak_cards.is_empty() && !party.pazaak_cheat_used);
}

/// A module's pending events, an event of kind 11 without `EventData`
/// included.
#[test]
fn event_queue_reads_every_event() {
    let save = Synthetic::new().read();
    let game = save.game.as_ref().expect("SAVEGAME.sav");
    let archive = game.modules[0].archive.as_ref().expect("testmod.sav");
    let module = archive.info.as_ref().expect("module.ifo");
    let events: Vec<(u32, u32, u32, u32, bool)> = module
        .events
        .iter()
        .map(|e| (e.kind, e.day, e.time, e.object, e.data().is_some()))
        .collect();
    assert_eq!(events, [(1, 3, 1001, 7, true), (11, 3, 1011, 7, false)]);
    let script = module.events[0].data().expect("EventData");
    assert!(matches!(script.get("Code"), Some(GffValue::Void(code)) if code == &[1, 2, 3, 4]));
    assert_eq!(script.int("CodeSize"), Some(4));
    assert_eq!(module.events[1].caller, 8);
}

/// The explored part of an area's map: a grid of `(w + 1) × (h + 1)` bits,
/// row by row, lowest bit of each word first.
#[test]
fn area_map_grid() {
    let save = Synthetic::new().read();
    let game = save.game.as_ref().expect("SAVEGAME.sav");
    let archive = game.modules[0].archive.as_ref().expect("testmod.sav");
    let area = archive.git.as_ref().expect("testarea.git");
    let map = area.map.as_ref().expect("AreaMap").as_ref().expect("reads");
    assert_eq!((map.columns(), map.rows(), map.words.len()), (4, 2, 1));
    let explored: Vec<(u64, u64)> = (0..3)
        .flat_map(|y| (0..5).map(move |x| (x, y)))
        .filter(|&(x, y)| map.explored(x, y))
        .collect();
    assert_eq!(explored, [(0, 0), (1, 1)]);

    // (the map, the field at fault, the problem)
    let cases = [
        (
            area_map(3, 1, 8, vec![0; 8]),
            "AreaMapData",
            Problem::Length {
                unit: "bytes",
                expected: 4,
                found: 8,
                exact: true,
            },
        ),
        (
            area_map(3, 1, 8, vec![0; 4]),
            "AreaMapDataSize",
            Problem::Count {
                declared: 8,
                found: 4,
            },
        ),
        (
            area_map(-1, 1, 4, vec![0; 4]),
            "AreaMapResX",
            Problem::FieldType {
                expected: "a size of 0 or more",
            },
        ),
    ];
    for (map, field, problem) in cases {
        let mut fields = vec![("Tag", text("x"))];
        fields.push(map);
        let mut synthetic = Synthetic::new();
        *synthetic.module_entry("othermod", "testarea.git") = gff(b"GIT ", fields);
        let save = synthetic.read();
        assert_eq!(
            failing(&save),
            [format!("SAVEGAME.sav/othermod.sav/testarea.git: {field}")]
        );
        let error = save.problems()[0];
        assert_eq!(error.problem, problem, "{field}");
        let game = save.game.as_ref().expect("SAVEGAME.sav");
        let archive = game.modules[1].archive.as_ref().expect("othermod.sav");
        assert!(archive.git.is_ok(), "the rest of the .git still reads");
    }

    // An area without a map.
    let mut synthetic = Synthetic::new();
    *synthetic.module_entry("othermod", "testarea.git") = gff(b"GIT ", vec![]);
    let save = synthetic.read();
    let game = save.game.as_ref().expect("SAVEGAME.sav");
    let archive = game.modules[1].archive.as_ref().expect("othermod.sav");
    assert_eq!(archive.git.as_ref().map(|git| git.map.is_none()), Ok(true));
}

/// The player character is `pc.utc` only while a companion is in control.
/// Otherwise it is the primary player of the current module, or of
/// `pifo.ifo` in an autosave. KOTOR 2 writes `pc.utc` in every save.
#[test]
fn player_character_found_where_the_game_keeps_it() {
    // The synthetic save's `pc.utc` has 89 hit points at most, and the
    // current module's primary player has 105.
    let player_max = |save: &VanillaSave| save.player().map(|player| player.hit_points.max);
    let controlled = |npc: i32| {
        let mut fields = party_fields(33);
        fields.retain(|(label, _)| *label != "PT_CONTROLLED_NP");
        fields.push(("PT_CONTROLLED_NP", GffValue::Int(npc)));
        let mut synthetic = Synthetic::new();
        *synthetic.file("PARTYTABLE.res") = gff(b"PT  ", fields);
        synthetic
    };
    assert_eq!(player_max(&Synthetic::new().read()), Some(105));
    assert_eq!(player_max(&controlled(0).read()), Some(89));
    let mut without_pc = controlled(0);
    without_pc.game.retain(|(name, _, _)| name != "pc");
    assert_eq!(player_max(&without_pc.read()), None);
}

#[test]
fn galaxy_map_mask_halves() {
    let save = Synthetic::new().read();
    let map = save
        .party
        .as_ref()
        .ok()
        .and_then(|party| party.galaxy_map)
        .expect("GlxyMap");
    // 0x0400_0804: bits 2 and 11 are available planets, bit 26 is planet 10
    // selectable.
    let available: Vec<u32> = (0..16).filter(|&p| map.available(p)).collect();
    let selectable: Vec<u32> = (0..16).filter(|&p| map.selectable(p)).collect();
    assert_eq!((available, selectable), (vec![2, 11], vec![10]));
    assert_eq!(map.selected, 10);
    assert!(!map.available(16) && !map.selectable(16));
}

#[test]
fn equipped_slot_is_the_struct_id() {
    let save = Synthetic::new().read();
    let game = save.game.as_ref().expect("SAVEGAME.sav");
    let atton = game.companions[0].creature.as_ref().expect("availnpc0.utc");
    let slots: Vec<u32> = atton.equipped.iter().map(|e| e.slot).collect();
    assert_eq!(slots, [262_144, 2]);
    let blaster = &atton.equipped[0].item;
    assert_eq!(blaster.upgrade_slots, Some([-1, 3, -1, -1, -1, -1]));
    assert_eq!(
        (blaster.stack_size, blaster.charges, blaster.upgrades),
        (3, 5, 0b101)
    );
    assert!(blaster.plot && !blaster.droppable && blaster.identified && !blaster.non_equippable);
    assert_eq!(
        atton.items[0].upgrade_slots, None,
        "a K1 item has no upgrade slots"
    );
    assert_eq!(atton.position, [1.5, -2.0, 0.25]);
}

#[test]
fn locals_lowest_bit_first() {
    let save = Synthetic::new().read();
    let game = save.game.as_ref().expect("SAVEGAME.sav");
    let archive = game.modules[0].archive.as_ref().expect("testmod.sav");
    let module = archive.info.as_ref().expect("module.ifo");
    assert_eq!(module.locals.set_booleans(), [9], "the module's locals");
    let [player] = &module.players[..] else {
        panic!("one player");
    };
    assert!(player.primary);
    assert_eq!(player.creature.locals.set_booleans(), [10]);
    assert_eq!(player.creature.locals.number(0), 7);
    assert_eq!(player.creature.locals.number(1), 0);

    assert_eq!(archive.area.as_deref(), Some("testarea"));
    let area = archive.git.as_ref().expect("testarea.git");
    assert_eq!(
        area.locals.set_booleans(),
        [33],
        "the area's locals, in the .git's root"
    );
    let properties = area.properties.as_ref().expect("AreaProperties");
    assert!(properties.unescapable);
    assert_eq!(properties.disable_transit, Some(false));
    assert_eq!(area.triggers[0].locals.set_booleans(), [0]);
    assert_eq!(area.triggers[0].position, [3.0, 4.0, 5.0]);
    assert_eq!(area.doors[0].current_hp, Some(-3));
    assert_eq!(area.doors[0].position, [10.0, 20.0, 0.0]);
    assert_eq!(area.placeables[0].items[0].tag, "g_w_blstrpstl001");
    assert_eq!(area.creatures[0].current_hp(), 14);
    assert_eq!(area.items[0].tag, "dropped");

    let locals = save::Locals {
        boolean_words: vec![0x0000_0401, 0x6000_0000],
        numbers: vec![],
    };
    assert_eq!(locals.set_booleans(), [0, 10, 61, 62]);
    assert!(!locals.boolean(64));
}

#[test]
fn file_names_in_any_case() {
    let mut synthetic = Synthetic::new();
    for (name, _) in &mut synthetic.files {
        *name = match name.as_str() {
            "savenfo.res" => "SAVENFO.RES".into(),
            "GLOBALVARS.res" => "globalvars.res".into(),
            "PARTYTABLE.res" => "PartyTable.RES".into(),
            other => other.to_ascii_uppercase(),
        };
    }
    let mut files = synthetic.files.clone();
    // K1 writes `AVAILNPC0.utc`: the archive's names in capitals.
    let mut game = synthetic.game_bytes();
    let count = Erf::parse(&game).expect("SAVEGAME.sav").entries.len();
    for index in 0..count {
        let at = erf::HEADER_LEN + index * 24;
        game[at..at + 16].make_ascii_uppercase();
    }
    files.push(("savegame.sav".into(), game));
    let save = save::read_files("save", files);
    assert!(failing(&save).is_empty(), "{:?}", failing(&save));
    let game = save.game.as_ref().expect("SAVEGAME.sav");
    assert_eq!(game.companions.len(), 2);
    assert_eq!(game.modules[0].name, "testmod");

    // The same file twice, in two cases, does not read.
    let mut files = Synthetic::new().all_files();
    files.push(("globalvars.res".into(), Vec::new()));
    let save = save::read_files("save", files);
    let error = save.globals.expect_err("two GLOBALVARS.res");
    assert_eq!(error.problem, Problem::Duplicate);

    // The screenshot is found by its name without the extension. One K1
    // save names it `Screen.`.
    for name in ["Screen.", "screen", "SCREEN.TGA"] {
        let mut synthetic = Synthetic::new();
        synthetic.files.iter_mut().for_each(|(file, _)| {
            if file == "Screen.tga" {
                *file = name.into();
            }
        });
        let save = synthetic.read();
        assert!(save.screen.is_ok(), "{name}: {:?}", failing(&save));
    }
    assert_eq!(save::save_file("screenshot.tga"), None);
}

#[test]
fn nested_archives_both_signatures() {
    for outer in [ErfKind::Mod, ErfKind::Sav] {
        for inner in [ErfKind::Mod, ErfKind::Sav] {
            let mut synthetic = Synthetic::new();
            synthetic.game_kind = outer;
            if let Inner::Module(kind, entries) = synthetic.inner("testmod") {
                *kind = inner;
                // A third level of archive is never opened.
                entries.push(entry(
                    "deeper",
                    ResType::SAV,
                    erf::write(inner, &[]).expect("empty"),
                ));
            }
            let save = synthetic.read();
            assert!(
                failing(&save).is_empty(),
                "{outer:?} {inner:?}: {:?}",
                failing(&save)
            );
            let game = save.game.as_ref().expect("SAVEGAME.sav");
            assert_eq!(game.kind, outer);
            let archive = game.modules[0].archive.as_ref().expect("testmod.sav");
            assert_eq!(archive.kind, inner);
            assert_eq!(archive.others, ["deeper.sav"]);
        }
    }
    for kind in [ErfKind::Erf, ErfKind::Hak] {
        let mut synthetic = Synthetic::new();
        synthetic.game_kind = kind;
        let error = synthetic.read().game.expect_err("only MOD and SAV");
        assert!(matches!(error.problem, Problem::FileType { .. }), "{error}");
    }
}

fn switch(bytes: &[u8]) -> Vec<u8> {
    let mut packed = SWITCH_MARK.to_vec();
    packed.extend(miniz_oxide::deflate::compress_to_vec_zlib(bytes, 6));
    packed
}

#[test]
fn switch_files_decompress() {
    let plain = Synthetic::new().read();
    let files: Vec<(String, Vec<u8>)> = Synthetic::new()
        .all_files()
        .into_iter()
        .map(|(name, bytes)| (name, switch(&bytes)))
        .collect();
    let save = save::read_files("000001 - Game0", files.clone());
    assert!(save.compressed);
    assert!(failing(&save).is_empty(), "{:?}", failing(&save));
    assert_eq!(save.globals, plain.globals);
    assert_eq!(save.game, plain.game);

    // A stream that does not inflate fails its file alone.
    let mut broken = files;
    let globals = &mut broken
        .iter_mut()
        .find(|(name, _)| name == "GLOBALVARS.res")
        .expect("globals")
        .1;
    globals.truncate(SWITCH_MARK.len() + 8);
    let save = save::read_files("000001 - Game0", broken);
    assert_eq!(failing(&save), ["GLOBALVARS.res"]);
    assert!(
        matches!(save.globals, Err(ref error) if matches!(error.problem, Problem::Compression(_)))
    );
}

fn zip(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in entries {
        writer
            .start_file(name.as_str(), zip::write::SimpleFileOptions::default())
            .expect("a zip entry starts");
        writer.write_all(bytes).expect("a zip entry writes");
    }
    writer.finish().expect("the zip finishes").into_inner()
}

#[test]
fn zip_contains_a_save() {
    let files = Synthetic::new().all_files();
    let inside = |folder: &str| -> Vec<(String, Vec<u8>)> {
        files
            .iter()
            .map(|(name, bytes)| (format!("{folder}{name}"), bytes.clone()))
            .collect()
    };
    // A save folder in the zip, and a save at the zip's root.
    for (folder, expected) in [("000007 - Game6/", "000007 - Game6"), ("", "saves")] {
        let mut entries = inside(folder);
        entries.push(("readme.txt".into(), b"not a save".to_vec()));
        let save = save::read_zip(&zip(&entries), "saves").expect("the zip reads");
        assert_eq!(save.folder, expected);
        assert!(failing(&save).is_empty(), "{:?}", failing(&save));
        assert_eq!(save.globals, Synthetic::new().read().globals);
    }
    // A save copied inside another: the outer one is read.
    let mut entries = inside("000005 - Game6/");
    entries.extend(inside("000005 - Game6/000007 - Game6/"));
    let save = save::read_zip(&zip(&entries), "saves").expect("the zip reads");
    assert_eq!(save.folder, "000005 - Game6");

    // A screenshot alone does not make a folder a save.
    let mut entries = inside("000005 - Game6/");
    entries.push(("pictures/screen.png".into(), b"not a save".to_vec()));
    let save = save::read_zip(&zip(&entries), "saves").expect("the zip reads");
    assert_eq!(save.folder, "000005 - Game6");

    // (entries, what is refused)
    let mut two = inside("a/");
    two.extend(inside("b/"));
    let mut many = inside("");
    many.extend((0..60).map(|n| (format!("extra{n}.txt"), Vec::new())));
    let cases = [
        (two, "it contains 2 saves"),
        (
            vec![("readme.txt".into(), Vec::new())],
            "it contains no save",
        ),
        (inside("../up/"), "leaves the zip"),
    ];
    for (entries, refused) in cases {
        let error = save::read_zip(&zip(&entries), "saves").expect_err(refused);
        assert!(error.to_string().contains(refused), "{error}");
    }
    let error = save::read_zip(&zip(&many), "saves").expect_err("too many entries");
    assert!(
        matches!(error.problem, Problem::TooMany { count: 65, .. }),
        "{error}"
    );
    let error = save::read_zip(b"PK not a zip", "saves").expect_err("not a zip");
    assert!(matches!(error.problem, Problem::Zip(_)), "{error}");
}

#[test]
fn autosave_player_in_pifo() {
    let mut synthetic = Synthetic::new();
    // A real `pifo.ifo` does not mark its player with `Mod_IsPrimaryPlr`.
    let player = creature("", 0, [0, 0, 13], [0, 0, 0]);
    synthetic.files.push((
        "PIFO.IFO".into(),
        gff(
            b"IFO ",
            vec![("Mod_PlayerList", list(vec![node(0, player)]))],
        ),
    ));
    let mut fields = vec![
        ("LASTMODULE", text("101PER")),
        ("PCAUTOSAVE", GffValue::Byte(1)),
        ("SCREENSHOT", resref("LOAD_101PER")),
        ("STORYHINT", GffValue::Byte(25)),
    ];
    fields.push((
        "AUTOSAVEPARAMS",
        child(
            0,
            vec![
                ("STARTWAYPOINT", text("ArrivalPoint")),
                ("LOADMUSIC", resref("mus_loadscreen")),
                ("MOVIE1", resref("permov01")),
                ("MOVIE2", resref("")),
            ],
        ),
    ));
    *synthetic.file("savenfo.res") = gff(b"NFO ", fields);
    let save = synthetic.read();
    let info = save.info.as_ref().expect("savenfo.res");
    assert!(info.autosave);
    assert_eq!(info.last_module, "101per");
    assert_eq!(info.screenshot.as_deref(), Some("load_101per"));
    assert_eq!(info.story_hint, Some(25));
    let params = info.autosave_params.as_ref().expect("AUTOSAVEPARAMS");
    assert_eq!(
        params.start_waypoint.as_deref(),
        Some("ArrivalPoint"),
        "a waypoint's tag keeps its case"
    );
    assert_eq!(params.movies, ["permov01"]);
    let pifo = save
        .pifo
        .as_ref()
        .expect("pifo.ifo")
        .as_ref()
        .expect("reads");
    assert_eq!(pifo.players[0].creature.current_hp(), 13);
    assert_eq!(
        save.player().map(|player| player.hit_points.max),
        Some(13),
        "an autosave's player character is in pifo.ifo"
    );
}

// --- Failing part by part ---------------------------------------------------

/// One test for each reader row of the plan's table "Failing part by
/// part": the broken part fails alone, and every other part still reads.
#[test]
fn failing_part_by_part() {
    type Break = fn(&mut Synthetic);
    let cases: [(&str, Break, &str); 11] = [
        (
            "globals",
            |s| cut(s.file("GLOBALVARS.res")),
            "GLOBALVARS.res",
        ),
        (
            "party table",
            |s| cut(s.file("PARTYTABLE.res")),
            "PARTYTABLE.res",
        ),
        (
            "the current module",
            |s| {
                let mut bytes = match s.inner("testmod") {
                    Inner::Module(kind, entries) => erf::write(*kind, entries).expect("writes"),
                    Inner::Bytes(bytes) => bytes.clone(),
                };
                // Cut inside the 160-byte header, so the whole archive fails.
                bytes.truncate(100);
                *s.inner("testmod") = Inner::Bytes(bytes);
            },
            "SAVEGAME.sav/testmod.sav",
        ),
        (
            "the player character",
            |s| cut(s.module_entry("testmod", "module.ifo")),
            "SAVEGAME.sav/testmod.sav/module.ifo",
        ),
        (
            "an autosave's player character",
            |s| s.files.push(("pifo.ifo".into(), b"IFO V3.2".to_vec())),
            "pifo.ifo",
        ),
        (
            "a companion",
            |s| cut(s.inner_bytes("availnpc1")),
            "SAVEGAME.sav/availnpc1.utc",
        ),
        (
            "a visited module's area",
            |s| cut(s.module_entry("othermod", "testarea.git")),
            "SAVEGAME.sav/othermod.sav/testarea.git",
        ),
        (
            "reputation",
            |s| cut(s.inner_bytes("repute")),
            "SAVEGAME.sav/repute.fac",
        ),
        (
            "inventory",
            |s| cut(s.inner_bytes("inventory")),
            "SAVEGAME.sav/inventory.res",
        ),
        (
            "save information",
            |s| cut(s.file("savenfo.res")),
            "savenfo.res",
        ),
        ("screenshot", |s| cut(s.file("Screen.tga")), "Screen.tga"),
    ];
    for (part, break_it, file) in cases {
        let mut synthetic = Synthetic::new();
        break_it(&mut synthetic);
        let save = synthetic.read();
        assert_eq!(failing(&save), [file], "{part}");
        for error in save.problems() {
            assert!(!error.to_string().is_empty());
        }
    }
    // A visited module's whole archive.
    let mut synthetic = Synthetic::new();
    *synthetic.inner("othermod") = Inner::Bytes(b"MOD V1.0".to_vec());
    let save = synthetic.read();
    assert_eq!(failing(&save), ["SAVEGAME.sav/othermod.sav"]);
    let game = save.game.as_ref().expect("SAVEGAME.sav");
    assert!(
        game.modules[0].archive.is_ok(),
        "the current module still reads"
    );

    // A module's archive cut after its first entry: the entries whose bytes
    // are gone fail, and `module.ifo` still reads.
    let mut synthetic = Synthetic::new();
    let mut bytes = match synthetic.inner("othermod") {
        Inner::Module(kind, entries) => erf::write(*kind, entries).expect("writes"),
        Inner::Bytes(bytes) => bytes.clone(),
    };
    let archive = Erf::parse(&bytes).expect("reads");
    bytes.truncate(archive.entries[1].offset as usize);
    *synthetic.inner("othermod") = Inner::Bytes(bytes);
    let save = synthetic.read();
    assert_eq!(
        failing(&save),
        [
            "SAVEGAME.sav/othermod.sav: testarea.git",
            "SAVEGAME.sav/othermod.sav: testarea.are"
        ]
    );
}

/// The owner's damaged K1 quicksave has only `GLOBALVARS.res` and
/// `PARTYTABLE.res`. They still read, and the missing files are reported.
#[test]
fn damaged_quicksave_reads_globals_and_party() {
    let files: Vec<(String, Vec<u8>)> = Synthetic::new()
        .files
        .into_iter()
        .filter(|(name, _)| name == "GLOBALVARS.res" || name == "PARTYTABLE.res")
        .collect();
    let save = save::read_files("000000 - QUICKSAVE", files);
    assert!(save.globals.is_ok() && save.party.is_ok());
    assert_eq!(
        failing(&save),
        ["savenfo.res", "SAVEGAME.sav", "Screen.tga"]
    );
    assert!(
        save.problems()
            .iter()
            .all(|error| error.problem == Problem::Missing)
    );
    assert!(save.pifo.is_none());
}

#[test]
fn limits_refuse_what_is_too_big() {
    // A file past 64 MiB.
    let mut files = Synthetic::new().all_files();
    files.retain(|(name, _)| name != "Screen.tga");
    files.push(("Screen.tga".into(), vec![0; (save::MAX_FILE + 1) as usize]));
    let save = save::read_files("save", files);
    assert!(
        matches!(save.screen, Err(ref error) if matches!(error.problem, Problem::TooLarge { .. }))
    );

    // An archive that says it has more entries than the reader reads.
    let synthetic = Synthetic::new();
    let mut game = synthetic.game_bytes();
    game[16..20].copy_from_slice(&5000u32.to_le_bytes());
    let mut files = synthetic.files.clone();
    files.push(("SAVEGAME.sav".into(), game));
    let error = save::read_files("save", files)
        .game
        .expect_err("too many entries");
    assert!(
        matches!(error.problem, Problem::TooMany { count: 5000, .. }),
        "{error}"
    );

    // Entries that all name the same bytes stop at the archive byte limit.
    let big = vec![0u8; 8 << 20];
    let mut entries: Entries = (0..40)
        .map(|n| entry(&format!("junk{n}"), ResType::SAV, Vec::new()))
        .collect();
    entries.insert(0, entry("big", ResType::SAV, big));
    let mut bytes = erf::write(ErfKind::Mod, &entries).expect("writes");
    let first = Erf::parse(&bytes).expect("reads").entries[0].clone();
    for index in 1..entries.len() {
        let at = erf::HEADER_LEN + entries.len() * 24 + index * 8;
        bytes[at..at + 4].copy_from_slice(&first.offset.to_le_bytes());
        bytes[at + 4..at + 8].copy_from_slice(&first.size.to_le_bytes());
    }
    let save = save::read_files("save", vec![("SAVEGAME.sav".to_string(), bytes)]);
    let game = save.game.as_ref().expect("SAVEGAME.sav");
    let over = game
        .modules
        .iter()
        .filter(|module| matches!(module.archive, Err(ref error) if matches!(error.problem, Problem::OverLimit { .. })))
        .count();
    assert!(over > 0, "the byte limit stopped the repeated entries");

    // A screenshot whose header asks for a huge picture.
    let mut huge = tga(1, 1);
    huge[12..16].copy_from_slice(&[0xff, 0xff, 0xff, 0xff]);
    let mut synthetic = Synthetic::new();
    *synthetic.file("Screen.tga") = huge;
    let error = synthetic.read().screen.expect_err("too large");
    assert!(matches!(error.problem, Problem::TooLarge { .. }), "{error}");
}

// --- Fuzzing -----------------------------------------------------------------

/// A save as a tree: each file, and each archive entry, as bytes or as an
/// archive of its own.
#[derive(Clone)]
enum Tree {
    Leaf(Vec<u8>),
    Archive(ErfKind, Vec<(String, ResType, Tree)>),
}

impl Tree {
    fn of(bytes: Vec<u8>, depth: usize) -> Tree {
        if depth < 2
            && let Ok(archive) = Erf::parse(&bytes)
            && matches!(archive.kind, ErfKind::Mod | ErfKind::Sav)
        {
            let entries = archive
                .entries
                .iter()
                .filter_map(|entry| {
                    let start = entry.offset as usize;
                    let data = bytes.get(start..start.checked_add(entry.size as usize)?)?;
                    Some((
                        entry.resref.clone(),
                        entry.restype,
                        Tree::of(data.to_vec(), depth + 1),
                    ))
                })
                .collect();
            return Tree::Archive(archive.kind, entries);
        }
        Tree::Leaf(bytes)
    }

    fn bytes(&self) -> Vec<u8> {
        match self {
            Tree::Leaf(bytes) => bytes.clone(),
            Tree::Archive(kind, entries) => {
                let entries: Entries = entries
                    .iter()
                    .map(|(name, restype, tree)| (name.clone(), *restype, tree.bytes()))
                    .collect();
                erf::write(*kind, &entries).unwrap_or_else(|_| Vec::new())
            }
        }
    }

    /// Every leaf, depth first.
    fn leaves(&self, out: &mut Vec<Vec<u8>>) {
        match self {
            Tree::Leaf(bytes) => out.push(bytes.clone()),
            Tree::Archive(_, entries) => entries.iter().for_each(|(_, _, tree)| tree.leaves(out)),
        }
    }

    /// The number of nodes, the tree itself included.
    fn size(&self) -> usize {
        match self {
            Tree::Leaf(_) => 1,
            Tree::Archive(_, entries) => {
                1 + entries.iter().map(|(_, _, t)| t.size()).sum::<usize>()
            }
        }
    }

    /// Node `index` in depth-first order.
    fn nth(&mut self, index: usize) -> &mut Tree {
        fn walk<'a>(tree: &'a mut Tree, index: &mut usize) -> Option<&'a mut Tree> {
            if *index == 0 {
                return Some(tree);
            }
            *index -= 1;
            match tree {
                Tree::Archive(_, entries) => entries
                    .iter_mut()
                    .find_map(|(_, _, child)| walk(child, index)),
                Tree::Leaf(_) => None,
            }
        }
        let mut left = index;
        walk(self, &mut left).expect("index within the tree")
    }
}

/// xorshift64*: the same seed makes the same inputs.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn below(&mut self, bound: usize) -> usize {
        if bound == 0 {
            0
        } else {
            (self.next() % bound as u64) as usize
        }
    }
}

const INTERESTING: [u32; 10] = [
    0,
    1,
    2,
    0x7f,
    0x80,
    0xff,
    0xffff,
    0x7fff_ffff,
    0x8000_0000,
    0xffff_ffff,
];

/// Changes `bytes` in one to eight places. Half of the changes fall in the
/// first 200 bytes, where GFF and ERF headers keep their offsets and
/// counts.
fn mutate(rng: &mut Rng, bytes: &mut Vec<u8>) {
    for _ in 0..1 + rng.below(8) {
        let len = bytes.len();
        let at = if rng.below(2) == 0 {
            rng.below(len.min(200))
        } else {
            rng.below(len)
        };
        match rng.below(7) {
            0 if len > 0 => bytes[at] ^= 1 << rng.below(8),
            1 if len > 0 => bytes[at] = INTERESTING[rng.below(INTERESTING.len())] as u8,
            2 if len >= 4 => {
                let at = at.min(len - 4) & !3;
                let value = match rng.below(3) {
                    0 => INTERESTING[rng.below(INTERESTING.len())],
                    1 => len as u32 + rng.below(16) as u32,
                    _ => rng.next() as u32 % 4096,
                };
                bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
            }
            3 => bytes.truncate(rng.below(len + 1)),
            4 if len > 0 => {
                let start = rng.below(len);
                let end = (start + 1 + rng.below(64)).min(len);
                let chunk = bytes[start..end].to_vec();
                let to = rng.below(len);
                bytes.splice(to..to, chunk);
            }
            5 if len > 0 => {
                let end = (at + 1 + rng.below(32)).min(len);
                bytes.drain(at..end);
            }
            _ => bytes.push(rng.next() as u8),
        }
    }
}

/// A save to start mutations from: its top-level files, `SAVEGAME.sav`
/// split into its entries.
type Seed = Vec<(String, Tree)>;

fn seed(files: Vec<(String, Vec<u8>)>) -> Seed {
    files
        .into_iter()
        .map(|(name, bytes)| (name, Tree::of(bytes, 0)))
        .collect()
}

/// Saves under `KJK_FUZZ_SEEDS` whose `SAVEGAME.sav` has at most 4 MiB, so
/// that one input decodes in a few milliseconds.
fn disk_seeds() -> Vec<Seed> {
    let Some(root) = std::env::var_os("KJK_FUZZ_SEEDS") else {
        return Vec::new();
    };
    let mut folders = Vec::new();
    find_saves(Path::new(&root), &mut folders);
    folders
        .into_iter()
        .filter(|path| path.is_dir())
        .filter_map(|folder| {
            let files: Vec<(String, Vec<u8>)> = std::fs::read_dir(&folder)
                .ok()?
                .flatten()
                .filter(|entry| save::save_file(&entry.file_name().to_string_lossy()).is_some())
                .filter(|entry| entry.metadata().is_ok_and(|meta| meta.len() <= 4 << 20))
                .filter_map(|entry| {
                    let bytes = std::fs::read(entry.path()).ok()?;
                    Some((entry.file_name().to_string_lossy().into_owned(), bytes))
                })
                .collect();
            (!files.is_empty()).then(|| seed(files))
        })
        .collect()
}

/// Reads `save` and every message of its problems; the reader must not
/// panic. A panic writes the input to `KJK_FUZZ_OUT`, when set.
fn read_unpanicked(files: Vec<(String, Vec<u8>)>, zipped: bool) {
    let result = catch_unwind(AssertUnwindSafe(|| {
        let save = if zipped {
            match save::read_zip(&zip(&files), "fuzz") {
                Ok(save) => save,
                Err(error) => return error.to_string().len(),
            }
        } else {
            save::read_files("fuzz", files.clone())
        };
        save.problems()
            .iter()
            .map(|error| error.to_string().len())
            .sum()
    }));
    if result.is_err() {
        if let Some(out) = std::env::var_os("KJK_FUZZ_OUT") {
            let out = PathBuf::from(out).join(format!("crash-{}", std::process::id()));
            let _ = std::fs::create_dir_all(&out);
            for (name, bytes) in &files {
                let _ = std::fs::write(out.join(name), bytes);
            }
        }
        panic!("the reader panicked on a mutated save (zipped: {zipped})");
    }
}

/// Mutates the saves `seeds` and their GFF files, starting from the random
/// seed `seed_value`, and checks that neither the save reader nor the GFF
/// reader panics. It stops at the time `until`, or after `rounds` rounds
/// when `until` is `None`. Each round reads one GFF file and one save.
/// Returns the number of rounds.
fn fuzz(seed_value: u64, seeds: &[Seed], until: Option<Instant>, rounds: usize) -> usize {
    let mut rng = Rng(seed_value | 1);
    let mut gffs = Vec::new();
    for seed in seeds {
        for (_, tree) in seed {
            tree.leaves(&mut gffs);
        }
    }
    gffs.retain(|bytes| matches!(bytes.get(4..8), Some(b"V3.2" | b"V2.0")));
    let mut count = 0;
    loop {
        let done = match until {
            Some(until) => Instant::now() >= until,
            None => count >= rounds,
        };
        if done {
            return count;
        }
        count += 1;
        // The GFF reader on its own.
        let mut bytes = gffs[rng.below(gffs.len())].clone();
        mutate(&mut rng, &mut bytes);
        let parsed = catch_unwind(|| Gff::parse(&bytes).map(|gff| gff.write()));
        assert!(parsed.is_ok(), "Gff::parse panicked");
        // The save reader, with one node of one file changed.
        let mut save = seeds[rng.below(seeds.len())].clone();
        let file = rng.below(save.len());
        let tree = &mut save[file].1;
        let changed = tree.nth(rng.below(tree.size()));
        let mut bytes = changed.bytes();
        mutate(&mut rng, &mut bytes);
        *changed = Tree::Leaf(bytes);
        if rng.below(8) == 0 {
            save.remove(rng.below(save.len()));
        }
        let switched = rng.below(16) == 0;
        let mut files: Vec<(String, Vec<u8>)> = save
            .iter()
            .map(|(name, tree)| {
                let bytes = tree.bytes();
                (name.clone(), if switched { switch(&bytes) } else { bytes })
            })
            .collect();
        if switched && rng.below(2) == 0 && !files.is_empty() {
            let index = rng.below(files.len());
            mutate(&mut rng, &mut files[index].1);
        }
        read_unpanicked(files, rng.below(32) == 0);
    }
}

fn synthetic_seeds() -> Vec<Seed> {
    // A K1 autosave, with its globals in the GFF version `V2.0`.
    let k1 = {
        let mut synthetic = Synthetic::new();
        *synthetic.file("PARTYTABLE.res") = gff(b"PT  ", party_fields(6));
        synthetic.file("GLOBALVARS.res")[4..8].copy_from_slice(b"V2.0");
        synthetic.files.push(("pifo.ifo".into(), module_ifo()));
        synthetic
    };
    vec![seed(Synthetic::new().all_files()), seed(k1.all_files())]
}

/// A short run in every test pass: 3000 mutated saves and 3000 mutated GFF
/// files.
#[test]
fn vanilla_save_fuzz() {
    let read = fuzz(0x5eed_0001, &synthetic_seeds(), None, 3000);
    assert_eq!(read, 3000);
}

/// The long run: `KJK_FUZZ_SECONDS` seconds (default 600) from the seed
/// `KJK_FUZZ_SEED`, over the synthetic saves and the saves under
/// `KJK_FUZZ_SEEDS`.
#[test]
#[ignore = "runs for minutes; run by hand with KJK_FUZZ_SECONDS"]
fn vanilla_save_fuzz_long() {
    let seconds: u64 = std::env::var("KJK_FUZZ_SECONDS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(600);
    let seed_value: u64 = std::env::var("KJK_FUZZ_SEED")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(1);
    let mut seeds = synthetic_seeds();
    let disk = disk_seeds();
    println!("{} saves from KJK_FUZZ_SEEDS", disk.len());
    seeds.extend(disk);
    let started = Instant::now();
    let read = fuzz(
        seed_value,
        &seeds,
        Some(started + Duration::from_secs(seconds)),
        0,
    );
    println!(
        "seed {seed_value}: {read} mutated saves and GFF files in {:.0} s, no panic",
        started.elapsed().as_secs_f64()
    );
}

// --- Real saves --------------------------------------------------------------

/// Every save folder under `root`, a nested one included, and every `.zip`.
fn find_saves(root: &Path, out: &mut Vec<PathBuf>) {
    let Ok(listing) = std::fs::read_dir(root) else {
        return;
    };
    let mut entries: Vec<PathBuf> = listing.flatten().map(|entry| entry.path()).collect();
    entries.sort();
    // A screenshot alone does not make a folder a save.
    let has_save_file = entries.iter().any(|path| {
        path.is_file()
            && path.file_name().is_some_and(|name| {
                save::save_file(&name.to_string_lossy()).is_some_and(|known| known != "Screen.tga")
            })
    });
    if has_save_file {
        out.push(root.to_path_buf());
    }
    for path in entries {
        if path.is_dir() {
            find_saves(&path, out);
        } else if save::is_zip(&path) {
            out.push(path);
        }
    }
}

/// One line about `save`.
fn describe(save: &VanillaSave) -> String {
    let mut parts = Vec::new();
    if let Ok(info) = &save.info {
        parts.push(format!("module {}", info.last_module));
    }
    if let Ok(globals) = &save.globals {
        parts.push(format!(
            "globals {}/{}/{}/{}",
            globals.booleans.len(),
            globals.numbers.len(),
            globals.locations.len(),
            globals.strings.len()
        ));
    }
    if let Ok(party) = &save.party {
        let game = if party.influence.is_some() || party.chemicals.is_some() {
            "TSL"
        } else {
            "K1"
        };
        parts.push(format!(
            "{game}, party {} of {} available, journal {}",
            party.members.len(),
            party.available_npcs.iter().filter(|a| a.available).count(),
            party.journal.len()
        ));
    }
    if let Ok(game) = &save.game {
        let archives = || game.modules.iter().filter_map(|m| m.archive.as_ref().ok());
        let areas = || archives().filter_map(|archive| archive.git.as_ref().ok());
        parts.push(format!(
            "modules {}, companions {}, puppets {}, inventory {}, events {}, maps {}",
            game.modules.len(),
            game.companions.len(),
            game.puppets.len(),
            game.inventory.as_ref().map_or(0, Vec::len),
            archives()
                .filter_map(|archive| archive.info.as_ref().ok())
                .map(|info| info.events.len())
                .sum::<usize>(),
            areas().filter(|area| area.map.is_some()).count()
        ));
        // Checks of two facts of docs/VANILLA-SAVES.md, shown only when a
        // save breaks them.
        let above = game
            .companions
            .iter()
            .filter_map(|numbered| numbered.creature.as_ref().ok())
            .filter(|creature| creature.current_hp() > creature.hit_points.max)
            .count();
        if above > 0 {
            parts.push(format!("{above} companions above their maximum hit points"));
        }
    }
    if let Ok(party) = &save.party {
        let last = party.raw.root.list("PT_PAZAAKCARDS").last();
        if last.is_some_and(|node| !matches!(node.get("PT_PAZAAKCOUNT"), Some(GffValue::Byte(_)))) {
            parts.push("the last pazaak entry is not a BYTE".into());
        }
    }
    if let Ok(party) = &save.party
        && party.controlled_npc >= 0
    {
        parts.push(format!("companion {} in control", party.controlled_npc));
    }
    match save.player() {
        Some(player) => parts.push(format!(
            "player hp {}/{} fp {}/{}",
            player.current_hp(),
            player.hit_points.max,
            player.current_fp(),
            player.force_points.max
        )),
        None => parts.push("no player character".into()),
    }
    if save.compressed {
        parts.push("compressed".into());
    }
    parts.join(", ")
}

/// Reads every save under `KJK_VANILLA_SAVES` and prints one line for each.
/// A save reads when every file it has decodes. A missing file is
/// reported, and does not count as a failure.
#[test]
#[ignore = "reads real saves, which stay outside the repository; run by hand with KJK_VANILLA_SAVES"]
fn vanilla_saves_on_disk() {
    let Some(root) = std::env::var_os("KJK_VANILLA_SAVES") else {
        println!("KJK_VANILLA_SAVES is not set");
        return;
    };
    let root = PathBuf::from(root);
    let mut paths = Vec::new();
    find_saves(&root, &mut paths);
    let (mut whole, mut missing, mut failed) = (0, 0, Vec::new());
    let started = Instant::now();
    let mut slowest = (Duration::ZERO, PathBuf::new());
    for path in &paths {
        let shown = path
            .strip_prefix(&root)
            .unwrap_or(path)
            .display()
            .to_string();
        let began = Instant::now();
        let save = save::read_path(path);
        let took = began.elapsed();
        if took > slowest.0 {
            slowest = (took, path.clone());
        }
        let save = match save {
            Ok(save) => save,
            Err(error) => {
                println!("FAILED {shown}: {error}");
                failed.push(shown);
                continue;
            }
        };
        let problems = save.problems();
        let (absent, broken): (Vec<&&save::SaveError>, Vec<_>) = problems
            .iter()
            .partition(|error| error.problem == Problem::Missing);
        let mut line = format!("{shown}: {} ({} ms)", describe(&save), took.as_millis());
        if !absent.is_empty() {
            let names: Vec<String> = absent.iter().map(|error| error.to_string()).collect();
            line.push_str(&format!("; missing: {}", names.join("; ")));
        }
        if broken.is_empty() {
            if absent.is_empty() {
                whole += 1;
            } else {
                missing += 1;
            }
            println!("ok {line}");
        } else {
            let names: Vec<String> = broken.iter().map(|error| error.to_string()).collect();
            println!("FAILED {line}; {}", names.join("; "));
            failed.push(shown);
        }
    }
    println!(
        "{} saves in {:.1} s: {whole} read whole, {missing} read with files missing, {} failed; slowest {} ms ({})",
        paths.len(),
        started.elapsed().as_secs_f64(),
        failed.len(),
        slowest.0.as_millis(),
        slowest.1.display()
    );
    assert!(failed.is_empty(), "these saves did not read: {failed:?}");
}
