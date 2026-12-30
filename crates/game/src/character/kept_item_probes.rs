//! `kjk sim probes --only "kept item lists"`: the item lists that the pages
//! keep from frame to frame (`KeptItems`) are the same lists while nothing
//! they are made from changes, and are made again when any of it does. The
//! game's own system (`show`) runs here on a party and items made up for
//! the purpose, so no game install is needed.

use std::path::{Path, PathBuf};

use fmt_odyssey::ResType;
use fmt_odyssey::gff::{Gff, GffField, GffStruct, GffValue, LocString};
use fmt_odyssey::twoda::TwoDa;
use sim::combat::effects::{Lasting, Modifies};
use sim::combat::sheet::{Ability, Blaster, Delivery, SaberShape, Weapon, build};
use sim::inventory::properties::Upgrade;
use sim::inventory::slots::{BODY, LEFT_WEAPON, RIGHT_WEAPON};
use sim::probe::{Checks, check};

use super::*;

/// The `baseitems.2da` rows of the items here.
const SABER_ROW: u16 = 8;
const PISTOL_ROW: u16 = 12;
const PLAIN_ROW: u16 = 11;

/// The object ids of the items here. The member wears the saber in its
/// right hand, and the party carries the rest.
const SABER: u32 = 101;
const PISTOL: u32 = 102;
const MEDPAC: u32 = 103;
const GRENADE: u32 = 104;
const CRYSTAL: u32 = 105;
const SCOPE: u32 = 106;
const COLOUR: u32 = 107;

/// The kind of slot the pistol has, and the `upgrade.2da` row that the
/// crystal sets on the saber.
const SCOPE_KIND: u8 = 4;
const CRYSTAL_BIT: u8 = 2;

const MODULE: &str = "own_m01aa";

fn text(words: &str) -> GffValue {
    GffValue::LocString(LocString {
        strref: u32::MAX,
        strings: vec![(0, words.as_bytes().to_vec())],
    })
}

/// An item template's file: its name, its description and its base item.
fn template(name: &str, base_item: u16) -> Vec<u8> {
    let field = |label: &str, value| GffField {
        label: label.as_bytes().to_vec(),
        value,
    };
    Gff {
        file_type: *b"UTI ",
        root: GffStruct {
            id: u32::MAX,
            fields: vec![
                field("LocalizedName", text(name)),
                field("DescIdentified", text("An item of <FullName>.")),
                field("BaseItem", GffValue::Int(i32::from(base_item))),
            ],
        },
    }
    .write()
}

/// The base items' columns that the lists read, for the rows used here.
fn base_items() -> Vec<u8> {
    const COLUMNS: [&str; 7] = [
        "itemclass",
        "equipableslots",
        "itemtype",
        "weapontype",
        "weaponwield",
        "weaponsize",
        "rangedweapon",
    ];
    let cells = |row: u16| match row {
        SABER_ROW => ["w_lghtsbr", "0x00030", "40", "3", "2", "3", "****"],
        PISTOL_ROW => ["w_blstrpstl", "0x00030", "4", "4", "4", "2", "1"],
        _ => ["g_i_thing", "0x00000", "99", "0", "0", "0", "****"],
    };
    let bytes = |words: &str| words.as_bytes().to_vec();
    TwoDa {
        columns: COLUMNS.map(bytes).to_vec(),
        row_labels: (0..=PISTOL_ROW)
            .map(|row| bytes(&row.to_string()))
            .collect(),
        cells: (0..=PISTOL_ROW)
            .map(|row| cells(row).map(bytes).to_vec())
            .collect(),
        column_separator: b'\t',
        row_separator: b'\t',
    }
    .write()
}

/// The game folder the screens' assets read here, deleted when dropped.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Folder {
    fn made(name: &str) -> Result<Folder, String> {
        let root = std::env::temp_dir().join(format!("kjk-kept-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let folder = Folder(root);
        let write = |path: &str, bytes: &[u8]| {
            let path = folder.0.join(path);
            let parent = path.parent().unwrap_or(Path::new("."));
            std::fs::create_dir_all(parent)
                .and_then(|()| std::fs::write(&path, bytes))
                .map_err(|error| format!("{}: {error}", path.display()))
        };
        let mut key = vec![0u8; 64];
        key[..8].copy_from_slice(b"KEY V1  ");
        key[16..20].copy_from_slice(&64u32.to_le_bytes());
        key[20..24].copy_from_slice(&64u32.to_le_bytes());
        write("chitin.key", &key)?;
        write("override/baseitems.2da", &base_items())?;
        for (resref, name, row) in [
            ("saber", "Lightsaber", SABER_ROW),
            ("pistol", "Blaster Pistol", PISTOL_ROW),
            ("medpac", "<FullName>'s Medpac", PLAIN_ROW),
            ("grenade", "Grenade", PLAIN_ROW),
            ("crystal", "Crystal", PLAIN_ROW),
            ("scope", "Scope", PLAIN_ROW),
            ("colour", "Blue Crystal", PLAIN_ROW),
        ] {
            write(&format!("override/{resref}.uti"), &template(name, row))?;
        }
        write(
            &format!("modules/{MODULE}.rim"),
            &fmt_odyssey::rim::write(&[(
                "thing".into(),
                ResType::UTI,
                template("Thing", PLAIN_ROW),
            )])?,
        )?;
        Ok(folder)
    }

    fn assets(&self) -> Result<GuiAssets, String> {
        use vfs::resolver::{Resolver, TextureQuality};
        let install = vfs::Install {
            game: vfs::Game::Kotor1,
            root: self.0.clone(),
            data_root: self.0.clone(),
            source: vfs::Source::GogDefault,
            store: vfs::Store::Unknown,
            markers: Vec::new(),
            workshop: false,
            ja_mod: None,
        };
        let index = Arc::new(vfs::DirIndex::of_install(&install).map_err(|e| e.to_string())?);
        let base = Resolver::base(install.game, &index, TextureQuality::High)
            .map_err(|e| e.to_string())?;
        Ok(GuiAssets::with(install.game, index, base))
    }
}

/// The module's library: what each item is to the rules. `pistol_die` is
/// the die of the pistol's damage, by which two libraries differ.
fn library(pistol_die: u8) -> Library {
    let hands = 1 << RIGHT_WEAPON | 1 << LEFT_WEAPON;
    let blade = Weapon {
        base_item: SABER_ROW,
        delivery: Delivery::Saber(SaberShape::Single),
        dice: 2,
        die: 8,
        build: build::ONE_HANDED,
        ..Weapon::UNARMED
    };
    let gun = Weapon {
        base_item: PISTOL_ROW,
        delivery: Delivery::Blaster(Blaster::Pistol),
        dice: 1,
        die: pistol_die,
        build: build::ONE_HANDED,
        ..Weapon::UNARMED
    };
    let saber = |template: &str| ItemFacts {
        base_item: SABER_ROW,
        slots: hands,
        weapon: Some(blade),
        bare: Some(blade),
        force_item: sim::inventory::SABER_FORCE_ITEM,
        ..ItemFacts::plain(template)
    };
    let spell = |row| Some(sim::inventory::ItemSpell { row, cost: 1 });
    let items = Catalog::new([
        ItemFacts {
            upgrades: vec![Upgrade {
                row: CRYSTAL_BIT,
                kind: 0,
                template: "crystal".into(),
                properties: Vec::new(),
                rows: 0,
            }],
            ..saber("saber")
        },
        saber("saber_blue"),
        ItemFacts {
            base_item: PISTOL_ROW,
            slots: hands,
            weapon: Some(gun),
            bare: Some(gun),
            slot_kinds: vec![SCOPE_KIND],
            upgrade_level: 1,
            ..ItemFacts::plain("pistol")
        },
        ItemFacts {
            spell: spell(0),
            ..ItemFacts::plain("medpac")
        },
        ItemFacts {
            spell: spell(1),
            ..ItemFacts::plain("grenade")
        },
        ItemFacts {
            upgrade: Some((u16::from(CRYSTAL_BIT), 0)),
            ..ItemFacts::plain("crystal")
        },
        ItemFacts {
            upgrade: Some((9, SCOPE_KIND)),
            upgrade_level: 2,
            ..ItemFacts::plain("scope")
        },
        ItemFacts {
            recolours: vec![String::new(), "saber_blue".into(), String::new()],
            ..ItemFacts::plain("colour")
        },
    ]);
    let talent = |hostile| sim::script::Talent {
        hostile,
        ..Default::default()
    };
    let talents = sim::script::Talents {
        spells: vec![talent(false), talent(true)],
        ..Default::default()
    };
    Library::new(Default::default(), Default::default(), talents).with_items(items)
}

fn item(template: &str, holder: u32, slot: Option<u8>) -> Item {
    Item {
        template: template.into(),
        holder,
        slot,
        stack: 1,
        charges: 0,
        droppable: true,
        plot: false,
        identified: true,
        infinite: false,
        non_equippable: false,
        upgrades: 0,
        fitted: Vec::new(),
    }
}

/// The screens' item system on the made-up party, a frame at a time.
struct Stage {
    app: App,
    snapshot: sim::Snapshot,
    folder: Folder,
}

/// The lists the screens have after a frame.
#[derive(Clone)]
struct Seen {
    owned: Arc<[Owned]>,
    upgrades: Arc<[UpgradeItem]>,
}

impl Seen {
    /// Whether each list is the very one `before` had: the carried items'
    /// and the upgradeable items'.
    fn same(&self, before: &Seen) -> (bool, bool) {
        (
            Arc::ptr_eq(&self.owned, &before.owned),
            Arc::ptr_eq(&self.upgrades, &before.upgrades),
        )
    }

    fn owned(&self, id: u32) -> Result<&Owned, String> {
        let found = self.owned.iter().find(|owned| owned.item == id);
        found.ok_or(format!("item {id} is not listed"))
    }

    fn upgrade(&self, id: u32) -> Result<&UpgradeItem, String> {
        let found = self.upgrades.iter().find(|item| item.id == id);
        found.ok_or(format!("item {id} is not on the bench"))
    }
}

const KEPT: (bool, bool) = (true, true);
const BOTH_MADE: (bool, bool) = (false, false);
/// Only the carried items' list was made again, or only the bench's.
const CARRIED_MADE: (bool, bool) = (false, true);
const BENCH_MADE: (bool, bool) = (true, false);

impl Stage {
    /// The stage with a script's bench waiting to open, so that `show`
    /// makes both lists.
    fn new(name: &str) -> Result<Stage, String> {
        let folder = Folder::made(name)?;
        let mut world = sim::SimWorld::new(sim::WorldConfig::one_seat(), sim::Level::arena())
            .map_err(|error| format!("{error:?}"))?;
        let mut snapshot = world.snapshot();
        let me = snapshot.body(sim::Seat(0)).ok_or("no avatar")?.id;
        let mut sheet = Sheet::commoner();
        sheet.abilities[Ability::Strength as usize] = 14;
        sheet.abilities[Ability::Dexterity as usize] = 16;
        for entity in snapshot.entities.iter_mut().filter(|e| e.id == me) {
            entity.sheet = Some(sheet);
        }
        snapshot.personas = Arc::new(vec![sim::persona::Persona {
            seat: sim::Seat(0),
            appearance: 0,
            gender: 0,
            portrait: 0,
            name: "Revan".into(),
        }]);
        snapshot.goods = Arc::new(Goods {
            items: vec![
                (SABER, item("saber", me.0, Some(RIGHT_WEAPON))),
                (PISTOL, item("pistol", PARTY, None)),
                (MEDPAC, item("medpac", PARTY, None)),
                (GRENADE, item("grenade", PARTY, None)),
                (CRYSTAL, item("crystal", PARTY, None)),
                (SCOPE, item("scope", PARTY, None)),
                (COLOUR, item("colour", PARTY, None)),
            ],
            ..Goods::default()
        });
        let mut app = App::new();
        app.add_plugins(CharacterPlugin)
            .insert_resource(crate::script_screens::Shown(vec![bench()]))
            .insert_resource(OwnSeat(sim::Seat(0)))
            .insert_resource(Ui::new(
                ui::screen::Stack::new(ui::screens::open),
                Some(folder.assets()?),
                ui::vm::ViewModel::default(),
                true,
            ))
            .insert_resource(SceneSwap {
                generation: 1,
                session_generation: 1,
                cell_rev: 0,
                body: None,
                level: sim::Level::arena().with_scripts(library(8)),
                scene: true,
                resolver: None,
                step: None,
            });
        Ok(Stage {
            app,
            snapshot,
            folder,
        })
    }

    /// Runs a frame on the snapshot as it is now.
    fn step(&mut self) {
        let shared = sim::Presented::shared(Arc::new(self.snapshot.clone()));
        self.app
            .insert_resource(PresentedSnapshot(shared, Vec::new()));
        self.app.update();
    }

    /// The lists after a frame.
    fn seen(&mut self) -> Result<Seen, String> {
        self.step();
        let vm = &self.app.world().resource::<Ui>().vm;
        Ok(Seen {
            owned: vm
                .character
                .as_ref()
                .ok_or("no member shown")?
                .owned
                .clone(),
            upgrades: vm.upgrades.clone(),
        })
    }

    fn assets<T>(&mut self, change: impl FnOnce(&mut GuiAssets) -> T) -> Result<T, String> {
        let mut ui = self.app.world_mut().resource_mut::<Ui>();
        Ok(change(ui.assets.as_mut().ok_or("no assets")?))
    }

    fn persona(&mut self, change: impl FnOnce(&mut sim::persona::Persona)) {
        change(&mut Arc::make_mut(&mut self.snapshot.personas)[0]);
    }

    /// The member shown, as the snapshot has it.
    fn member(&mut self) -> Result<&mut sim::EntityState, String> {
        let id = self.snapshot.body(sim::Seat(0)).ok_or("no avatar")?.id;
        let member = self.snapshot.entities.iter_mut().find(|e| e.id == id);
        member.ok_or("no avatar".into())
    }

    /// Whether a script's screen waits to open, which has `show` fill the
    /// pages. With none, no page is open here.
    fn waiting(&mut self, screens: Vec<sim::notice::Screen>) {
        self.app
            .insert_resource(crate::script_screens::Shown(screens));
    }

    fn open(&mut self, page: &str) -> Result<(), String> {
        let mut ui = self.app.world_mut().resource_mut::<Ui>();
        let ui = &mut *ui;
        let opened = ui.stack.open(page, &ui.vm);
        opened.then_some(()).ok_or(format!("no page {page}"))
    }

    fn kept(&self) -> &KeptItems {
        self.app.world().resource::<KeptItems>()
    }
}

/// The upgrade bench as a script opens it.
fn bench() -> sim::notice::Screen {
    sim::notice::Screen::Upgrade { item: None }
}

fn name(entry: &Entry) -> String {
    String::from_utf8_lossy(&entry.name).into_owned()
}

/// `after` made again as `wanted` says, compared with `before`.
fn made(what: &str, after: &Seen, before: &Seen, wanted: (bool, bool)) -> Result<String, String> {
    let same = after.same(before);
    check(
        same == wanted,
        format!(
            "{what}: carried list kept {}, bench list kept {}",
            same.0, same.1
        ),
    )
}

pub fn probes() -> Checks {
    vec![
        ("kept_lists_hold_the_items", hold_the_items()),
        ("kept_lists_stay_the_same", stay_the_same()),
        ("kept_lists_follow_the_goods", follow_goods()),
        ("kept_lists_follow_the_member", follow_member()),
        ("kept_lists_follow_an_effect_ending", follow_effect()),
        ("kept_lists_follow_a_wearers_name", follow_name()),
        ("kept_lists_follow_bao_dur", follow_bao_dur()),
        ("kept_lists_follow_the_module", follow_module()),
        ("kept_lists_let_a_module_go", let_module_go()),
        ("kept_lists_follow_the_rules", follow_rules()),
        ("kept_lists_follow_the_tokens", follow_tokens()),
        ("kept_lists_follow_the_assets", follow_assets()),
        ("kept_lists_end_with_the_session", end_with_session()),
        ("kept_lists_with_no_member", no_member()),
        ("kept_lists_bench_only", bench_only()),
    ]
}

/// What the lists hold. The member has Strength 14 and Dexterity 16 and
/// holds a saber. The 1d8 pistol in its right hand would show +3 and 1-8.
/// It may use the medpac on itself, and not the grenade. The bench lists
/// the saber with the member's name and the pistol. The saber takes the
/// colour crystal, and in each of its two crystal slots the one crystal,
/// which the two slots share. The scope is above the pistol's level.
fn hold_the_items() -> Result<String, String> {
    let seen = Stage::new("hold")?.seen()?;
    let pistol = seen.owned(PISTOL)?;
    let right = pistol.previews.iter().find(|p| p.slot == RIGHT_WEAPON);
    let right = right.ok_or("no preview of the pistol in the right hand")?;
    let slots: Vec<u8> = pistol.previews.iter().map(|p| p.slot).collect();
    let usable: Vec<u32> = (seen.owned.iter())
        .filter(|owned| owned.usable)
        .map(|owned| owned.item)
        .collect();
    let saber = seen.upgrade(SABER)?;
    let choices: Vec<Vec<(u32, bool)>> = (saber.slots.iter())
        .map(|slot| slot.choices.iter().map(|c| (c.id, c.fits)).collect())
        .collect();
    let shared = matches!(
        &saber.slots[..],
        [_, one, two] if matches!((&one.choices[..], &two.choices[..]),
            ([a], [b]) if Arc::ptr_eq(&a.part, &b.part) && a.part.row == Some(CRYSTAL_BIT))
    );
    let gun = seen.upgrade(PISTOL)?;
    let scope: Vec<(u32, bool, String)> = (gun.slots.iter())
        .flat_map(|slot| &slot.choices)
        .map(|choice| (choice.id, choice.fits, name(&choice.part.entry)))
        .collect();
    check(
        seen.owned.len() == 6
            && right.attack[0] == Some(3)
            && right.damage[0] == "1-8"
            && slots == [RIGHT_WEAPON, LEFT_WEAPON]
            && !slots.contains(&BODY)
            && usable == [MEDPAC]
            && saber.worn_by.as_deref() == Some(b"Revan")
            && gun.worn_by.is_none()
            && choices
                == [
                    vec![(COLOUR, true)],
                    vec![(CRYSTAL, true)],
                    vec![(CRYSTAL, true)],
                ]
            && shared
            && scope == [(SCOPE, false, "Scope".to_string())]
            && seen.upgrades.len() == 2,
        format!(
            "{} carried, the pistol shows {right:?} in slots {slots:?}, usable {usable:?}; the \
             saber worn by {:?} takes {choices:?} (shared {shared}), the pistol {scope:?}",
            seen.owned.len(),
            saber.worn_by.as_deref().map(String::from_utf8_lossy),
        ),
    )
}

/// The same lists show a frame later, and with goods that are another copy
/// of the same (a joined player reads a new copy every tick). The new copy
/// is the one compared with from then on, so it is compared by value once.
fn stay_the_same() -> Result<String, String> {
    let mut stage = Stage::new("same")?;
    let first = stage.seen()?;
    let second = stage.seen()?;
    stage.snapshot.goods = Arc::new((*stage.snapshot.goods).clone());
    let copied = stage.seen()?;
    let kept = stage.kept();
    let now = [
        kept.carried.as_ref().map(|kept| &kept.goods),
        kept.upgrades.as_ref().map(|kept| &kept.goods),
    ]
    .map(|goods| goods.is_some_and(|goods| Arc::ptr_eq(goods, &stage.snapshot.goods)));
    made("a frame later", &second, &first, KEPT)?;
    made("a copy of the goods", &copied, &first, KEPT)?;
    check(
        now == [true, true],
        format!("both lists kept; the copy is compared with next: {now:?}"),
    )
}

/// An item more makes both lists again, with it in the first.
fn follow_goods() -> Result<String, String> {
    let mut stage = Stage::new("goods")?;
    let before = stage.seen()?;
    Arc::make_mut(&mut stage.snapshot.goods)
        .items
        .push((108, item("medpac", PARTY, None)));
    let after = stage.seen()?;
    after.owned(108)?;
    made("an item more", &after, &before, BOTH_MADE)
}

/// The member's Strength and gender each make the carried items again: its
/// numbers with an item on, and what it may wear, come from them. The bench
/// tells of neither, so its list stays.
fn follow_member() -> Result<String, String> {
    let mut stage = Stage::new("member")?;
    let before = stage.seen()?;
    let member = stage.member()?;
    let sheet = member.sheet.as_mut().ok_or("no sheet")?;
    sheet.abilities[Ability::Dexterity as usize] = 18;
    let nimble = stage.seen()?;
    let attack = |seen: &Seen| seen.owned(PISTOL).map(|owned| owned.previews[0].attack[0]);
    let (was, is) = (attack(&before)?, attack(&nimble)?);
    made("Dexterity 18", &nimble, &before, CARRIED_MADE)?;
    stage.persona(|persona| persona.gender = 1);
    let woman = stage.seen()?;
    made("another gender", &woman, &nimble, CARRIED_MADE)?;
    check(
        (was, is) == (Some(3), Some(4)),
        format!("the pistol's attack goes from {was:?} to {is:?}"),
    )
}

/// A bonus of 4 to Dexterity until second 5: the carried items stay the
/// same list while it runs, and are made again when it ends.
fn follow_effect() -> Result<String, String> {
    let mut stage = Stage::new("effect")?;
    let member = stage.member()?;
    member.fighter.as_mut().ok_or("no fighter")?.effects.lasting[0] = Some(Lasting {
        modifies: Modifies::Ability,
        amount: 4,
        of: Ability::Dexterity as u8,
        until: 5_000,
        id: 1,
        ..Lasting::BLANK
    });
    let mut at = |time_ms| {
        stage.snapshot.time_ms = time_ms;
        let seen = stage.seen()?;
        let attack = seen.owned(PISTOL)?.previews[0].attack[0];
        Ok::<_, String>((seen, attack))
    };
    let ((first, strong), (later, _), (ended, weak)) = (at(1_000)?, at(4_000)?, at(6_000)?);
    made("while it runs", &later, &first, KEPT)?;
    made("once it ended", &ended, &later, CARRIED_MADE)?;
    check(
        (strong, weak) == (Some(5), Some(3)),
        format!("the pistol's attack goes from {strong:?} to {weak:?}"),
    )
}

/// The name of the member who wears the saber changes: the bench names the
/// member by it, so its list is made again. The carried items stay.
fn follow_name() -> Result<String, String> {
    let mut stage = Stage::new("name")?;
    let before = stage.seen()?;
    stage.persona(|persona| persona.name = "Meetra".into());
    let after = stage.seen()?;
    made("another name", &after, &before, BENCH_MADE)?;
    let worn_by = after.upgrade(SABER)?.worn_by.clone();
    check(
        worn_by.as_deref() == Some(b"Meetra"),
        format!(
            "worn by {:?}",
            worn_by.as_deref().map(String::from_utf8_lossy)
        ),
    )
}

/// Once Bao-Dur is met, some descriptions say that he cannot equip the
/// item, so both lists are made again.
fn follow_bao_dur() -> Result<String, String> {
    let mut stage = Stage::new("bao-dur")?;
    let before = stage.seen()?;
    stage.snapshot.screens.bao_dur_met = true;
    made("Bao-Dur met", &stage.seen()?, &before, BOTH_MADE)
}

fn swap_library(stage: &mut Stage, library: Library) {
    let mut swap = stage.app.world_mut().resource_mut::<SceneSwap>();
    swap.level = sim::Level::arena().with_scripts(library);
}

/// Another module's library, in which the pistol deals 1d6, while the goods
/// stay the same.
fn follow_module() -> Result<String, String> {
    let mut stage = Stage::new("module")?;
    let before = stage.seen()?;
    swap_library(&mut stage, library(6));
    let after = stage.seen()?;
    made("another library", &after, &before, BOTH_MADE)?;
    let damage = &after.owned(PISTOL)?.previews[0].damage[0];
    check(damage == "1-6", format!("the pistol shows {damage}"))
}

/// The lists do not keep a module's library once the module is left. No
/// later library is given its address while they are kept, so none passes
/// for it.
fn let_module_go() -> Result<String, String> {
    let mut stage = Stage::new("let-go")?;
    stage.seen()?;
    let swap = stage.app.world().resource::<SceneSwap>();
    let left = Arc::downgrade(swap.level.scripts().ok_or("no library")?);
    // No page is open as the module is left, so the lists stay as they are.
    stage.waiting(Vec::new());
    swap_library(&mut stage, library(6));
    stage.step();
    let gone = left.upgrade().is_none();
    let address = left.as_ptr();
    drop(left);
    let later: Vec<Arc<Library>> = (0..64).map(|_| Arc::new(library(6))).collect();
    let taken = later.iter().any(|later| Arc::as_ptr(later) == address);
    check(
        gone && !taken,
        format!("the library left is gone {gone}, its address given again {taken}"),
    )
}

/// The rules that let a pistol go beside a saber take hold though they come
/// while no page is open, and end when the session's rules are taken away.
/// The bench does not read the rules.
fn follow_rules() -> Result<String, String> {
    let mut stage = Stage::new("rules")?;
    let before = stage.seen()?;
    let mut book = rules::DEFAULTS.clone();
    book.weapons.pistol.allow_saber_blaster = true;
    stage.waiting(Vec::new());
    stage
        .app
        .insert_resource(crate::profile::ActiveRules(Arc::new(book)));
    for _ in 0..3 {
        stage.step();
    }
    stage.waiting(vec![bench()]);
    let allowed = stage.seen()?;
    made("rules of its own", &allowed, &before, CARRIED_MADE)?;
    let again = stage.seen()?;
    made("a frame later", &again, &allowed, KEPT)?;
    let world = stage.app.world_mut();
    world.remove_resource::<crate::profile::ActiveRules>();
    let removed = stage.seen()?;
    made("the rules taken away", &removed, &again, CARRIED_MADE)?;
    let unpaired = |seen: &Seen| seen.owned(PISTOL).map(|owned| owned.unpaired[0]);
    let refused = [unpaired(&before)?, unpaired(&allowed)?, unpaired(&removed)?];
    check(
        refused == [true, false, true],
        format!("the pistol refused beside the saber: {refused:?}"),
    )
}

/// The player's name filled in anew (`GuiAssets::fill_items`) shows in the
/// carried items, whose list is made again though the goods are the same.
/// The same name filled in again changes nothing.
fn follow_tokens() -> Result<String, String> {
    let mut stage = Stage::new("tokens")?;
    let raw = stage.seen()?;
    let fill = |assets: &mut GuiAssets, who: &'static str| {
        assets.fill_items(
            who.into(),
            Arc::new(move |words| {
                String::from_utf8_lossy(words)
                    .replace("<FullName>", who)
                    .into_bytes()
            }),
        )
    };
    stage.assets(|assets| fill(assets, "Revan"))?;
    let first = stage.seen()?;
    made("a name filled in", &first, &raw, BOTH_MADE)?;
    stage.assets(|assets| fill(assets, "Revan"))?;
    made("the same name", &stage.seen()?, &first, KEPT)?;
    stage.assets(|assets| fill(assets, "Meetra"))?;
    let second = stage.seen()?;
    made("another name", &second, &first, BOTH_MADE)?;
    let names = [&raw, &first, &second].map(|seen| {
        let medpac = seen.owned(MEDPAC);
        medpac.map_or_else(|why| why, |owned| name(&owned.entry))
    });
    check(
        names == ["<FullName>'s Medpac", "Revan's Medpac", "Meetra's Medpac"],
        format!("{names:?}"),
    )
}

/// A module entered and left, and other assets put in the place of these,
/// each make both lists again. A module entered twice does so once.
fn follow_assets() -> Result<String, String> {
    let mut stage = Stage::new("assets")?;
    let first = stage.seen()?;
    stage.assets(|assets| assets.enter_module(MODULE))?;
    let entered = stage.seen()?;
    made("a module entered", &entered, &first, BOTH_MADE)?;
    stage.assets(|assets| assets.enter_module(MODULE))?;
    made("entered again", &stage.seen()?, &entered, KEPT)?;
    stage.assets(GuiAssets::leave_module)?;
    let left = stage.seen()?;
    made("the module left", &left, &entered, BOTH_MADE)?;
    let other = stage.folder.assets()?;
    stage.assets(|assets| *assets = other)?;
    made("other assets", &stage.seen()?, &left, BOTH_MADE)
}

/// The end of the session lets both lists and their goods go.
fn end_with_session() -> Result<String, String> {
    let mut stage = Stage::new("session")?;
    let before = stage.seen()?;
    let had = stage.kept().carried.is_some() && stage.kept().upgrades.is_some();
    crate::session_flow::uninstall_ui_plugins(stage.app.world_mut());
    let gone = stage.kept().carried.is_none() && stage.kept().upgrades.is_none();
    stage.waiting(vec![bench()]);
    made("the next session", &stage.seen()?, &before, BOTH_MADE)?;
    check(had && gone, format!("kept before {had}, let go {gone}"))
}

/// With no member to show, the bench's list is still kept from frame to
/// frame, and no member and no carried items show.
fn no_member() -> Result<String, String> {
    let mut stage = Stage::new("nobody")?;
    stage.member()?.sheet = None;
    let mut bench = || {
        stage.step();
        let vm = &stage.app.world().resource::<Ui>().vm;
        (vm.character.is_none(), vm.upgrades.clone())
    };
    let ((nobody, first), (_, second)) = (bench(), bench());
    check(
        nobody && first.len() == 1 && Arc::ptr_eq(&first, &second),
        format!("nobody shown {nobody}, {} on the bench", first.len()),
    )
}

/// On the inventory page only the carried items are listed. The bench's
/// list is made when the bench opens over it.
fn bench_only() -> Result<String, String> {
    let mut stage = Stage::new("bench")?;
    stage.waiting(Vec::new());
    stage.step();
    let closed = stage.kept().carried.is_none();
    stage.open("inventory")?;
    let page = stage.seen()?;
    let unmade = stage.kept().upgrades.is_none();
    stage.open("upgrade_select")?;
    let bench = stage.seen()?;
    check(
        closed && unmade && page.owned.len() == 6 && bench.upgrades.len() == 2,
        format!(
            "nothing made with no page open {closed}; the inventory lists {}, with no bench list \
             made {unmade}; the bench then lists {}",
            page.owned.len(),
            bench.upgrades.len()
        ),
    )
}
