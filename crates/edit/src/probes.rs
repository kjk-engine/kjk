//! The editor's checks (the approved test `save_edits`): each a name and
//! what it found, or why it failed.

use std::path::{Path, PathBuf};

type Probe = (&'static str, Result<String, String>);

/// Every check, in order.
pub fn all() -> Vec<Probe> {
    vec![
        ("folder_platform", folder_platform()),
        ("folder_no_home", folder_no_home()),
        ("saves_folder", saves_folder()),
        ("open_refusals", open_refusals()),
        ("open_from_folder", open_from_folder()),
        ("data_k1", data_of(vfs::Game::Kotor1)),
        ("data_tsl", data_of(vfs::Game::Kotor2)),
        ("characters_listed", characters_listed()),
        ("characters_unsheeted", characters_unsheeted()),
        ("edits_reach_the_world", edits_reach_the_world()),
        ("unknown_item_refused", unknown_item_refused()),
        ("equip_and_unequip", equip_and_unequip()),
        ("equip_away", equip_away()),
        ("equip_warned", companions::equip_warned()),
        ("learn_unlearn_identity", sheets::learn_unlearn_identity()),
        ("sheet_setters", sheets::sheet_setters()),
        ("pick_warnings_k1", sheets::pick_warnings(vfs::Game::Kotor1)),
        (
            "class_and_influence_k1",
            sheets::class_and_influence(vfs::Game::Kotor1),
        ),
        (
            "class_and_influence_tsl",
            sheets::class_and_influence(vfs::Game::Kotor2),
        ),
        ("head_preset", head::head_preset()),
        ("class_body_k1", head::class_body(vfs::Game::Kotor1)),
        ("class_body_tsl", head::class_body(vfs::Game::Kotor2)),
        ("party_queued", party::party_queued()),
        ("party_joins_k1", party::party_joins_k1()),
        ("checked_k1", party::checked_k1()),
        ("panic_told", party::panic_told()),
        ("placed_member_k1", companions::placed_member_k1()),
        ("away_standing", companions::away_standing()),
        ("kept_slots_rule", companions::kept_slots_rule()),
        ("party_held_to_table", companions::party_held_to_table()),
        ("unmade_change_k1", companions::unmade_change_k1()),
    ]
}

mod companions;
mod head;
mod party;
mod sheets;

const SABER: &str = "g_w_lghtsbr01";
const MASTERS: &str = "g_w_masters01";
use sim::inventory::slots::RIGHT_WEAPON;

/// A saber for the right hand, and one that needs a feat no one has.
fn armory() -> sim::inventory::Catalog {
    let blade = |template: &str, needs: Vec<u16>| {
        let mut facts = sim::inventory::ItemFacts::plain(template);
        facts.slots = 1 << sim::inventory::slots::rules(RIGHT_WEAPON);
        facts.weapon = Some(sim::combat::sheet::Weapon::UNARMED);
        facts.needs = needs;
        facts
    };
    sim::inventory::Catalog::new([blade(SABER, Vec::new()), blade(MASTERS, vec![255])])
}

/// The sheet `who` has in `save` as `characters` lists it.
fn sheet_of(save: &sim::Save, who: crate::Who) -> Result<sim::combat::sheet::Sheet, String> {
    crate::characters(save, None)
        .into_iter()
        .find(|character| character.who == who)
        .map(|character| character.sheet)
        .ok_or(format!("{who:?} is not listed"))
}

/// `check` on the kitchen sink twice: as it is, where each player has their
/// own items, and with items that the party shares, as in the games.
fn with_both_packs(
    check: impl Fn(&sim::Level, sim::Save) -> Result<String, String>,
) -> Result<String, String> {
    let (level, own) = sim::fixtures::kitchen_sink();
    let mut shared = own.clone();
    // They belong to the group then, and the whole party is one group.
    shared.script.mods.own.items = Default::default();
    let mut told = String::new();
    for (name, save, is_shared) in [("own items", own, false), ("shared items", shared, true)] {
        let player = crate::holder_of(&save, &crate::Who::Player(sim::Seat(0)));
        let pack = save.script.pack_of(player.ok_or("no player")?);
        if (pack == sim::inventory::PARTY) != is_shared {
            return Err(format!("{name}: the player uses the items of {pack:#x}"));
        }
        told = check(&level, save).map_err(|why| format!("{name}: {why}"))?;
    }
    Ok(format!("{told}, with own and with shared items"))
}

/// The first seat's player takes up a saber from the items it uses, its
/// sheet holding it, and puts it down again, its sheet as it was.
fn equip_and_unequip() -> Result<String, String> {
    with_both_packs(equip_and_unequip_in)
}

fn equip_and_unequip_in(level: &sim::Level, mut save: sim::Save) -> Result<String, String> {
    let catalog = armory();
    let player = crate::Who::Player(sim::Seat(0));
    // The sink's player holds weapons no item of its gives (made by hand):
    // empty-handed, as what it wears leaves it, a hand's weapon is its
    // item's alone (`inventory::rewear`).
    for entity in &mut save.snapshot.entities {
        if let (sim::Kind::Avatar(sim::Seat(0)), Some(sheet)) = (entity.kind, entity.sheet.as_mut())
        {
            sheet.weapons = [None; 2];
        }
    }
    let before = sheet_of(&save, player)?;
    let (pack, saber) = {
        let mut edit = crate::Editor::new(&mut save, &catalog);
        let pack = edit.pack_of(&player)?;
        let saber = edit.add_item(pack, SABER, 1)?;
        edit.equip(&player, saber, RIGHT_WEAPON)?;
        (pack, saber)
    };
    let held = sheet_of(&save, player)?;
    let item = save.script.items.get(&saber).ok_or("the saber is gone")?;
    if held.weapons[0].is_none() || item.slot != Some(RIGHT_WEAPON) {
        return Err(format!(
            "not held: {:?} in {:?}",
            held.weapons[0], item.slot
        ));
    }
    stepped(&save, level)?;
    crate::Editor::new(&mut save, &catalog).unequip(&player, RIGHT_WEAPON)?;
    let after = sheet_of(&save, player)?;
    let item = save.script.items.get(&saber).ok_or("the saber is gone")?;
    if after != before || (item.holder, item.slot) != (pack, None) {
        return Err(format!(
            "put down, the sheet is not as it was (weapons {:?}), the saber with {:#x} in {:?}",
            after.weapons, item.holder, item.slot
        ));
    }
    stepped(&save, level)?;
    Ok("held, loaded, put down, loaded".into())
}

/// A companion away from the party, as the table keeps it, is dressed
/// there: its kept sheet holds the saber and its kept slots name it.
fn equip_away() -> Result<String, String> {
    with_both_packs(equip_away_in)
}

fn equip_away_in(_: &sim::Level, mut save: sim::Save) -> Result<String, String> {
    let catalog = armory();
    let away = kept_away(&mut save)?;
    let saber = {
        let mut edit = crate::Editor::new(&mut save, &catalog);
        let pack = edit.pack_of(&away)?;
        let saber = edit.add_item(pack, SABER, 1)?;
        edit.equip(&away, saber, RIGHT_WEAPON)?;
        saber
    };
    let kept = save.script.party.available[&0]
        .kept
        .ok_or("the kept state went")?;
    let worn = kept.worn.ok_or("no kept slots")?[usize::from(RIGHT_WEAPON)];
    if kept.sheet.weapons[0].is_none() || worn != saber {
        return Err(format!("kept {:?}, slot {worn:#x}", kept.sheet.weapons[0]));
    }
    Ok("the kept companion holds it".into())
}

/// The kitchen sink's companion 0, away, kept by the party table as a
/// commoner who wears nothing (as one who left the party is kept).
fn kept_away(save: &mut sim::Save) -> Result<crate::Who, String> {
    let sheet = sim::combat::sheet::Sheet::commoner();
    let npc = save
        .script
        .party
        .available
        .get_mut(&0)
        .ok_or("no companion")?;
    npc.kept = Some(sim::script::party::Kept {
        from: 0x7d00_0100,
        sheet,
        hp: i32::from(sheet.max_hp) * 100,
        fp: 0,
        worn: Some([0; sim::inventory::slots::COUNT as usize]),
        look: sim::combat::Look::default(),
    });
    Ok(crate::Who::Away { npc: 0 })
}

const MEDPAC: &str = "g_i_medeqpmnt01";
const PISTOL: &str = "g_w_blstrpstl001";

/// Two items scripts may make: a medpac stacking to ten, and a pistol.
fn catalog() -> sim::inventory::Catalog {
    let mut medpac = sim::inventory::ItemFacts::plain(MEDPAC);
    medpac.stacking = 10;
    sim::inventory::Catalog::new([medpac, sim::inventory::ItemFacts::plain(PISTOL)])
}

/// `save` round-tripped, loaded in `level` and stepped once: the world as
/// it then stands.
fn stepped(save: &sim::Save, level: &sim::Level) -> Result<sim::SimWorld, String> {
    let again = sim::Save::decode(&save.encode()).map_err(|e| e.to_string())?;
    if again != *save {
        return Err("the edited save does not round-trip".into());
    }
    let mut world = save.world(level, 2, None)?;
    let tick = save.snapshot.tick + 1;
    let input = sim::determinism::pilot(1, tick, 2);
    sim::step(
        &mut world,
        tick,
        &input,
        1_000 / save.hz,
        sim::StepReason::Authority,
    );
    Ok(world)
}

/// Credits, the party's XP, a quest, the three kinds of global and the
/// party's items edited; a step after loading keeps every one, in the
/// scripts' state and in the snapshot's views of it (the proving ground
/// has no scripts to gather the views again: the editor shows them as
/// set, and the party's items are the state's).
fn edits_reach_the_world() -> Result<String, String> {
    let (level, mut save) = sim::fixtures::kitchen_sink();
    let catalog = catalog();
    let party = sim::inventory::PARTY;
    let (medpacs, pistol) = {
        let mut edit = crate::Editor::new(&mut save, &catalog);
        edit.set_credits(999)?;
        edit.set_party_xp(4_000)?;
        edit.set_quest("k_fixture_quest", 30)?;
        edit.set_number("k_fixture_number", 11)?;
        edit.set_boolean("K_FIXTURE_BOOLEAN", false)?;
        edit.set_string("K_FIXTURE_STRING", "edited")?;
        let medpacs = edit.add_item(party, MEDPAC, 3)?;
        edit.set_stack(medpacs, 5)?;
        let pistol = edit.add_item(party, PISTOL, 1)?;
        edit.remove_item(pistol)?;
        (medpacs, pistol)
    };
    let mut world = stepped(&save, &level)?;
    let snapshot = world.snapshot();
    let state = world.script_state();
    let goods = &snapshot.goods;
    let held = |id: u32| state.items.get(&id);
    let checks = [
        ("credits", goods.gold == 999 && state.gold == 999),
        (
            "xp",
            snapshot.progress.xp == 4_000 && state.xp(party) == 4_000,
        ),
        (
            "quest",
            snapshot
                .progress
                .journal
                .contains(&("k_fixture_quest".into(), 30)),
        ),
        ("number", state.numbers.get("K_FIXTURE_NUMBER") == Some(&11)),
        (
            "boolean",
            state.booleans.get("K_FIXTURE_BOOLEAN") == Some(&false),
        ),
        (
            "string",
            state.strings.get("K_FIXTURE_STRING").map(String::as_str) == Some("edited"),
        ),
        (
            "medpacs",
            held(medpacs).is_some_and(|item| item.stack == 5 && item.template == MEDPAC),
        ),
        ("pistol gone", held(pistol).is_none()),
    ];
    let failed: Vec<&str> = checks
        .iter()
        .filter(|(_, ok)| !ok)
        .map(|(name, _)| *name)
        .collect();
    if failed.is_empty() {
        Ok(format!("{} edits seen after a step", checks.len()))
    } else {
        Err(format!("not seen: {failed:?}"))
    }
}

/// An item no install holds is refused by name, and nothing changes.
fn unknown_item_refused() -> Result<String, String> {
    let (_, mut save) = sim::fixtures::kitchen_sink();
    let before = save.clone();
    let catalog = catalog();
    let refused =
        crate::Editor::new(&mut save, &catalog).add_item(sim::inventory::PARTY, "no_such_item", 1);
    match refused {
        Err(why) if why.contains("no_such_item") && save == before => Ok(why),
        Err(why) => Err(format!("refused ({why}) but the save changed")),
        Ok(id) => Err(format!("made {id}")),
    }
}

/// The kitchen sink's characters: its players by seat first, then the
/// companion the table holds, away, as its template stands.
fn characters_listed() -> Result<String, String> {
    use crate::Who;
    let (level, save) = sim::fixtures::kitchen_sink();
    let listed = crate::characters(&save, Some(&level));
    let players = save
        .snapshot
        .entities
        .iter()
        .filter(|entity| matches!(entity.kind, sim::Kind::Avatar(_)))
        .count();
    let want = players + save.script.party.available.len();
    if listed.len() != want {
        return Err(format!("{} listed, not {want}", listed.len()));
    }
    if !matches!(listed[0].who, Who::Player(sim::Seat(0))) {
        return Err(format!("first {:?}", listed[0].who));
    }
    let away = listed
        .iter()
        .find(|character| character.who == Who::Away { npc: 0 })
        .ok_or("the table's companion is not listed")?;
    if away.template != "p_fixture" || away.hp != i32::from(away.sheet.max_hp) * 100 {
        return Err(format!("away as {} at {} hp", away.template, away.hp));
    }
    Ok(format!(
        "{players} players, {} away",
        listed.len() - players
    ))
}

/// A member whose body has no sheet of its own and whose module has no
/// facts for it is told apart, not listed as a commoner.
fn characters_unsheeted() -> Result<String, String> {
    let (level, mut save) = sim::fixtures::kitchen_sink();
    let mut body = save.snapshot.entities[0];
    body.id = sim::SimId(
        save.snapshot
            .entities
            .iter()
            .map(|e| e.id.0)
            .max()
            .unwrap_or(0)
            + 1,
    );
    body.kind = sim::Kind::Object(sim::module::ObjectKind::Creature, 9_999);
    body.sheet = None;
    let id = body.id;
    save.snapshot.entities.push(body);
    let npc = save
        .script
        .party
        .available
        .get_mut(&0)
        .ok_or("no companion")?;
    npc.object = Some(id.0);
    save.script.party.members = vec![0];
    for level in [None, Some(&level)] {
        let unsheeted = crate::unsheeted(&save, level);
        if unsheeted != [0] {
            return Err(format!(
                "unsheeted {unsheeted:?} with a level: {}",
                level.is_some()
            ));
        }
        if crate::characters(&save, level)
            .iter()
            .any(|c| matches!(c.who, crate::Who::Companion { npc: 0, .. }))
        {
            return Err("the sheetless member is listed".into());
        }
    }
    Ok("member 0 unsheeted, with and without its level".into())
}

/// The installs, as kjk finds them from the environment.
fn discovery() -> vfs::Discovery {
    vfs::discover(|name| std::env::var(name).ok())
}

/// `game`'s data for edits: every item the install holds, a lightsaber a
/// weapon among them, and classes that use the Force.
fn data_of(game: vfs::Game) -> Result<String, String> {
    let discovery = discovery();
    if discovery.get(game).is_none() {
        return Ok(format!("skipped: no {} install", game.key()));
    }
    let data = crate::Data::load(&discovery, game)?;
    let saber = data
        .catalog
        .get("g_w_lghtsbr01")
        .ok_or("no g_w_lghtsbr01 among the items")?;
    if saber.weapon.is_none() {
        return Err("the lightsaber is no weapon".into());
    }
    let force = data
        .classes
        .classes
        .iter()
        .filter(|class| class.force_die > 0)
        .count();
    if data.catalog.len() < 500 || force == 0 {
        return Err(format!(
            "{} items, {force} Force classes",
            data.catalog.len()
        ));
    }
    let lent = lent_barrier(&discovery, &data, game)?;
    Ok(format!(
        "{} items ({} unread), {} classes ({force} with the Force){lent}",
        data.catalog.len(),
        data.unreadable.len(),
        data.classes.classes.len()
    ))
}

/// KOTOR 1's data as the editor reads it, with KOTOR 2's powers lent as the
/// game lends them where this machine has KOTOR 2 (`vfs::lent`): a Jedi
/// class offers Force Barrier (row 135), and its row is named "Force
/// Barrier". Nothing for KOTOR 2's own data or without KOTOR 2.
fn lent_barrier(
    discovery: &vfs::Discovery,
    data: &crate::Data,
    game: vfs::Game,
) -> Result<String, String> {
    use asset_odyssey::module::Source;
    const BARRIER: u16 = sim::combat::spells::FORCE_POWER_FORCE_BARRIER;
    if game != vfs::Game::Kotor1 || discovery.get(vfs::Game::Kotor2).is_none() {
        return Ok(String::new());
    }
    let offered = data
        .classes
        .classes
        .iter()
        .any(|class| class.powers.iter().any(|(_, power)| *power == BARRIER));
    let name = data
        .source
        .0
        .two_da("spells")
        .and_then(|table| table.int(usize::from(BARRIER), "name"))
        .and_then(|strref| u32::try_from(strref).ok())
        .zip(data.source.talk())
        .and_then(|(strref, talk)| talk.text(strref).map(<[u8]>::to_vec));
    match (offered, name.as_deref()) {
        (true, Some(b"Force Barrier")) => Ok("; KOTOR 2's Force Barrier offered".into()),
        _ => Err(format!(
            "KOTOR 2's Force Barrier: offered {offered}, named {:?}",
            name.map(|name| String::from_utf8_lossy(&name).into_owned())
        )),
    }
}

/// The fixtures' save with every kind of state in it, encoded.
fn sink_bytes() -> Vec<u8> {
    sim::fixtures::kitchen_sink().1.encode()
}

/// `bytes` with their format version set to `version` (after `KJKV`).
fn versioned(mut bytes: Vec<u8>, version: u32) -> Vec<u8> {
    bytes[4..8].copy_from_slice(&version.to_le_bytes());
    bytes
}

/// `bytes` with its stored template pack version (bytes 12..16) replaced.
fn pack_versioned(mut bytes: Vec<u8>, version: u32) -> Vec<u8> {
    bytes[12..16].copy_from_slice(&version.to_le_bytes());
    bytes
}

/// `bytes` with its embedded snapshot (`KJKS`) version replaced.
fn snapshot_versioned(mut bytes: Vec<u8>, version: u32) -> Vec<u8> {
    let at = bytes
        .windows(4)
        .position(|w| w == b"KJKS")
        .expect("fixture save holds a KJKS snapshot");
    bytes[at + 4..at + 8].copy_from_slice(&version.to_le_bytes());
    bytes
}

/// What `open_bytes` makes of each kind of save, named.
fn open_refusals() -> Result<String, String> {
    use crate::Refusal;
    let (now, oldest) = (sim::SAVE_FORMAT, sim::SAVE_OLDEST);
    let bytes = sink_bytes();
    let half = bytes[..bytes.len() / 2].to_vec();
    type Case = (&'static str, Vec<u8>, fn(&Refusal) -> bool);
    let cases: [Case; 7] = [
        ("newer_save", versioned(bytes.clone(), now + 3), |r| {
            matches!(
                r,
                Refusal::Newer {
                    format: "save format",
                    found,
                    reads_up_to,
                } if *found == sim::SAVE_FORMAT + 3 && *reads_up_to == sim::SAVE_FORMAT
            )
        }),
        ("older_save", versioned(bytes.clone(), oldest - 1), |r| {
            matches!(
                r,
                Refusal::Older {
                    format: "save format",
                    found,
                    reads_from,
                } if *found == sim::SAVE_OLDEST - 1 && *reads_from == sim::SAVE_OLDEST
            )
        }),
        (
            "newer_snapshot",
            snapshot_versioned(bytes.clone(), sim::SNAPSHOT_FORMAT + 1),
            |r| {
                matches!(
                    r,
                    Refusal::Newer {
                        format: "snapshot format",
                        found,
                        reads_up_to,
                    } if *found == sim::SNAPSHOT_FORMAT + 1 && *reads_up_to == sim::SNAPSHOT_FORMAT
                )
            },
        ),
        (
            "older_snapshot",
            snapshot_versioned(bytes.clone(), sim::SNAPSHOT_OLDEST - 1),
            |r| {
                matches!(
                    r,
                    Refusal::Older {
                        format: "snapshot format",
                        found,
                        reads_from,
                    } if *found == sim::SNAPSHOT_OLDEST - 1 && *reads_from == sim::SNAPSHOT_OLDEST
                )
            },
        ),
        (
            "newer_pack",
            pack_versioned(bytes.clone(), sim::PACK_FORMAT + 1),
            |r| {
                matches!(
                    r,
                    Refusal::Newer {
                        format: "template format",
                        found,
                        reads_up_to,
                    } if *found == sim::PACK_FORMAT + 1 && *reads_up_to == sim::PACK_FORMAT
                )
            },
        ),
        (
            "older_pack",
            pack_versioned(bytes.clone(), sim::PACK_OLDEST - 1),
            |r| {
                matches!(
                    r,
                    Refusal::Older {
                        format: "template format",
                        found,
                        reads_from,
                    } if *found == sim::PACK_OLDEST - 1 && *reads_from == sim::PACK_OLDEST
                )
            },
        ),
        ("cut", half, |r| matches!(r, Refusal::Damaged(_))),
    ];
    crate::open_bytes(&bytes).map_err(|why| format!("the fixture refused: {why}"))?;
    let mut told = Vec::new();
    for (name, bytes, fits) in cases {
        match crate::open_bytes(&bytes) {
            Ok(_) => return Err(format!("{name}: opened")),
            Err(refusal) if fits(&refusal) => told.push(format!("{name}: {refusal}")),
            Err(refusal) => return Err(format!("{name}: {refusal:?}")),
        }
    }
    let newer = crate::open_bytes(&versioned(bytes, now + 3))
        .err()
        .map(|r| r.to_string());
    let both = newer.is_some_and(|text| {
        text.contains(&(now + 3).to_string()) && text.contains(&now.to_string())
    });
    if !both {
        return Err(format!(
            "the newer refusal does not name both versions: {told:?}"
        ));
    }
    Ok(told.join("; "))
}

/// A save written to a folder opens from it; an empty folder is no save.
fn open_from_folder() -> Result<String, String> {
    let root = std::env::temp_dir().join(format!("kjk-edit-open-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let save = sim::fixtures::kitchen_sink().1;
    let id = saves::write(&root, None, &save, &saves::Meta::default())?;
    let opened = crate::open(&root, &id).map_err(|why| why.to_string())?;
    if opened.save != save || opened.id != id {
        return Err("opened another save".into());
    }
    std::fs::create_dir_all(root.join("0099")).map_err(|e| e.to_string())?;
    let empty = crate::open(&root, "0099");
    let _ = std::fs::remove_dir_all(&root);
    match empty {
        Err(crate::Refusal::NotASave(why)) => Ok(format!("{id} opened; 0099: {why}")),
        other => Err(format!("an empty folder: {:?}", other.map(|o| o.id))),
    }
}

/// An environment of `pairs` alone.
fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
    move |name| {
        pairs
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value.to_string())
    }
}

/// `want` as found, else what was.
fn expect<T: PartialEq + std::fmt::Debug>(found: T, want: T) -> Result<String, String> {
    if found == want {
        Ok(format!("{found:?}"))
    } else {
        Err(format!("{found:?}, not {want:?}"))
    }
}

const HOMES: [(&str, &str); 3] = [
    ("HOME", "/home/me"),
    ("APPDATA", "/appdata"),
    ("XDG_CONFIG_HOME", "/xdg"),
];

/// kjk's folder is the platform's own place for settings.
fn folder_platform() -> Result<String, String> {
    let base = if cfg!(target_os = "macos") {
        "/home/me/Library/Application Support"
    } else if cfg!(windows) {
        "/appdata"
    } else {
        "/xdg"
    };
    expect(
        store::kjk_folder(env(&HOMES)),
        Some(Path::new(base).join("kjk")),
    )
}

/// Without a home there is no folder to tell.
fn folder_no_home() -> Result<String, String> {
    expect(store::kjk_folder(env(&[])), None)
}

/// `KJK_SAVES` wins, else `saves` beside the settings.
fn saves_folder() -> Result<String, String> {
    expect(
        saves::folder(env(&[("KJK_SAVES", "/mine")])),
        Some(PathBuf::from("/mine")),
    )?;
    expect(
        saves::folder(env(&HOMES)),
        store::kjk_folder(env(&HOMES)).map(|folder| folder.join("saves")),
    )
}
