use std::collections::BTreeMap;

use script_ncs::catalog::Catalog;
use sim::combat::Sheet;
use sim::combat::bar::Content;
use sim::combat::items::Carried;
use sim::inventory::{ItemFacts, Limit, Property};
use sim::script::party::{Kept, Npc};
use sim::script::{Library, Talents};
use sim::{
    EntityState, Kind, Level, Place, Save, SimId, SimWorld, Stash, Stashed, TickRate, WorldConfig,
};

fn arena_with_labels(powers: Vec<(u16, String)>, feats: Vec<(u16, String)>) -> Level {
    let lib = Library::new(Catalog::default(), BTreeMap::new(), Talents::default())
        .with_row_labels(powers, feats);
    Level::arena().with_scripts(lib)
}

fn empty_entity(id: SimId, sheet: Sheet) -> EntityState {
    let mut world = SimWorld::new(WorldConfig::one_seat(), Level::arena()).expect("arena");
    let mut base = world.snapshot().entities[0];
    base.id = id;
    base.kind = Kind::Avatar(sim::Seat(1));
    base.sheet = Some(sheet);
    base
}

#[test]
fn save_remaps_powers_and_feats_across_mod_reordering() {
    let powers_a = vec![
        (0, "force_power_push".to_string()),
        (290, "mod_a_nova".to_string()),
        (291, "mod_b_rift".to_string()),
        (292, "mod_a_form".to_string()),
    ];
    let feats_a = vec![
        (0, "feat_base_focus".to_string()),
        (250, "mod_a_mastery".to_string()),
        (251, "mod_b_aura".to_string()),
    ];
    let level_a = arena_with_labels(powers_a.clone(), feats_a.clone());
    let mut world = SimWorld::new(WorldConfig::one_seat(), level_a.clone()).expect("world a");
    let mut snapshot = world.snapshot();

    let player = &mut snapshot.entities[0];
    let mut sheet = player.sheet.expect("player sheet");
    sheet.powers.insert(0);
    sheet.powers.insert(290);
    sheet.powers.insert(291);
    sheet.feats.insert(0);
    sheet.feats.insert(250);
    sheet.feats.insert(251);
    sheet.gear.feats.insert(251);
    sheet.form = 292;
    sheet.items[0] = Some(Carried { row: 291, count: 2 });
    let mut bar = sheet.bar;
    assert!(bar.put(0, Content::Power(290)));
    assert!(bar.put(1, Content::Power(291)));
    assert!(bar.put(2, Content::Device(290)));
    sheet.bar = bar;
    player.sheet = Some(sheet);

    // Put a kept companion sheet and cross-module item facts in script state.
    let mut script = world.script_state().clone();
    let mut kept_sheet = Sheet::dev_soldier();
    kept_sheet.powers.insert(290);
    kept_sheet.feats.insert(250);
    script.party.available.insert(
        2,
        Npc {
            template: "p_companion".to_string(),
            object: None,
            kept: Some(Kept {
                from: 99,
                sheet: kept_sheet,
                hp: 1000,
                fp: 500,
                worn: None,
                look: Default::default(),
            }),
            template_data: None,
        },
    );
    script.known.insert(
        "mod_item".to_string(),
        ItemFacts {
            template: "mod_item".to_string(),
            tag: "mod_item".to_string(),
            cased_tag: String::new(),
            name: u32::MAX,
            base_item: 0,
            stack: 1,
            stacking: 1,
            charges: 0,
            cost: 10,
            plot: false,
            slots: 0,
            weapon: None,
            bare: None,
            armour: None,
            guards: Default::default(),
            properties: vec![Property::Feat(251), Property::Limit(Limit::Feat(250))],
            gear: Default::default(),
            limits: vec![Limit::Feat(250)],
            rows: 0,
            spell: None,
            droids: None,
            upgrades: Vec::new(),
            upgrade: None,
            upgrade_level: 0,
            slot_kinds: Vec::new(),
            parts: Vec::new(),
            recolours: Vec::new(),
            tools: 0,
            needs: vec![250],
            trap: None,
            stealth_unit: false,
            shield: false,
            launcher: false,
            force_item: 0,
        },
    );
    world.set_script_state(script);

    let save = Save {
        hz: TickRate::default().hz(),
        level: level_a.id(),
        snapshot,
        script: world.script_state().clone(),
        stances: world.stance_ids(),
        power_labels: world.power_labels(),
        feat_labels: world.feat_labels(),
    };
    let encoded = save.encode();
    let decoded = Save::decode(&encoded).expect("decode save with labels");
    assert_eq!(decoded.power_labels, powers_a);
    assert_eq!(decoded.feat_labels, feats_a);

    // Reorder and insert another mod (row 291 is now mod_c_new, NOT mod_b_rift!).
    let level_b = arena_with_labels(
        vec![
            (0, "force_power_push".to_string()),
            (290, "mod_b_rift".to_string()),
            (291, "mod_c_new".to_string()),
            (292, "mod_a_nova".to_string()),
            (293, "mod_a_form".to_string()),
        ],
        vec![
            (0, "feat_base_focus".to_string()),
            (250, "mod_b_aura".to_string()),
            (251, "mod_a_mastery".to_string()),
        ],
    );

    let mut loaded = decoded
        .world(&level_b, 1, None)
        .expect("load save in reordered level");
    assert!(loaded.powers_gone().is_empty());
    assert!(loaded.feats_gone().is_empty());

    let loaded_snap = loaded.snapshot();
    let loaded_sheet = loaded_snap.entities[0].sheet.expect("loaded player sheet");
    assert!(loaded_sheet.powers.has(0));
    assert!(loaded_sheet.powers.has(292)); // mod_a_nova moved 290 -> 292
    assert!(loaded_sheet.powers.has(290)); // mod_b_rift moved 291 -> 290
    assert!(!loaded_sheet.powers.has(291)); // mod_c_new must NOT be granted!
    assert_eq!(loaded_sheet.form, 293); // mod_a_form moved 292 -> 293
    assert_eq!(loaded_sheet.items[0].map(|c| c.row), Some(290));
    assert_eq!(loaded_sheet.bar.slots()[0], Some(Content::Power(292)));
    assert_eq!(loaded_sheet.bar.slots()[1], Some(Content::Power(290)));
    assert_eq!(loaded_sheet.bar.slots()[2], Some(Content::Device(292)));

    assert!(loaded_sheet.feats.has(0));
    assert!(loaded_sheet.feats.has(251)); // mod_a_mastery moved 250 -> 251
    assert!(loaded_sheet.feats.has(250)); // mod_b_aura moved 251 -> 250
    assert!(loaded_sheet.gear.feats.has(250));
    assert!(!loaded_sheet.gear.feats.has(251));

    let loaded_script = loaded.script_state();
    let kept = loaded_script
        .party
        .available
        .get(&2)
        .and_then(|npc| npc.kept.as_ref())
        .expect("kept companion");
    assert!(kept.sheet.powers.has(292));
    assert!(!kept.sheet.powers.has(290));
    assert!(kept.sheet.feats.has(251));
    assert!(!kept.sheet.feats.has(250));

    let known_item = loaded_script.known.get("mod_item").expect("known item");
    assert_eq!(
        known_item.properties,
        vec![Property::Feat(250), Property::Limit(Limit::Feat(251))]
    );
    assert_eq!(known_item.limits, vec![Limit::Feat(251)]);
    assert_eq!(known_item.needs, vec![251]);
}

#[test]
fn save_removes_uninstalled_mod_powers_and_feats_with_warnings() {
    let level_a = arena_with_labels(
        vec![
            (0, "force_power_push".to_string()),
            (290, "mod_a_nova".to_string()),
            (291, "mod_b_rift".to_string()),
            (292, "mod_a_form".to_string()),
        ],
        vec![
            (0, "feat_base_focus".to_string()),
            (250, "mod_a_mastery".to_string()),
            (251, "mod_b_aura".to_string()),
        ],
    );
    let mut world = SimWorld::new(WorldConfig::one_seat(), level_a.clone()).expect("world a");
    let mut snapshot = world.snapshot();
    let mut sheet = snapshot.entities[0].sheet.expect("sheet");
    sheet.powers.insert(0);
    sheet.powers.insert(290);
    sheet.powers.insert(291);
    sheet.feats.insert(0);
    sheet.feats.insert(250);
    sheet.feats.insert(251);
    sheet.form = 292;
    let mut bar = sheet.bar;
    assert!(bar.put(0, Content::Power(290)));
    assert!(bar.put(1, Content::Power(291)));
    sheet.bar = bar;
    snapshot.entities[0].sheet = Some(sheet);

    let save = Save {
        hz: TickRate::default().hz(),
        level: level_a.id(),
        snapshot,
        script: world.script_state().clone(),
        stances: world.stance_ids(),
        power_labels: world.power_labels(),
        feat_labels: world.feat_labels(),
    };
    let decoded = Save::decode(&save.encode()).expect("decode save");

    // Mod B and Mod A form were uninstalled; Mod A nova/mastery shifted to 295 / 260.
    let level_c = arena_with_labels(
        vec![
            (0, "force_power_push".to_string()),
            (295, "mod_a_nova".to_string()),
        ],
        vec![
            (0, "feat_base_focus".to_string()),
            (260, "mod_a_mastery".to_string()),
        ],
    );
    let mut loaded = decoded
        .world(&level_c, 1, None)
        .expect("load after mod removal");

    assert_eq!(
        loaded.powers_gone(),
        &["mod_a_form".to_string(), "mod_b_rift".to_string()]
    );
    assert_eq!(loaded.feats_gone(), &["mod_b_aura".to_string()]);

    let loaded_sheet = loaded.snapshot().entities[0].sheet.expect("sheet");
    assert!(loaded_sheet.powers.has(0));
    assert!(loaded_sheet.powers.has(295));
    assert!(!loaded_sheet.powers.has(290));
    assert!(!loaded_sheet.powers.has(291));
    assert_eq!(loaded_sheet.form, 0);
    assert_eq!(loaded_sheet.bar.slots()[0], Some(Content::Power(295)));
    assert_eq!(loaded_sheet.bar.slots()[1], None);

    assert!(loaded_sheet.feats.has(0));
    assert!(loaded_sheet.feats.has(260));
    assert!(!loaded_sheet.feats.has(250));
    assert!(!loaded_sheet.feats.has(251));
}

#[test]
fn save_remaps_stashed_module_creatures_and_preserves_legacy_empty_labels() {
    let level_a = arena_with_labels(
        vec![(0, "base_push".to_string()), (290, "mod_nova".to_string())],
        vec![(0, "base_feat".to_string()), (250, "mod_feat".to_string())],
    );
    let mut world = SimWorld::new(WorldConfig::one_seat(), level_a.clone()).expect("world");
    let mut snapshot = world.snapshot();

    let mut stashed_sheet = Sheet::dev_jedi();
    stashed_sheet.powers.insert(290);
    stashed_sheet.feats.insert(250);
    snapshot.stash = Stash::new(vec![Stashed {
        place: Place {
            game: "tsl".to_string(),
            module: "102per".to_string(),
            digest: [0x22; 32],
            players: 1,
        },
        entities: vec![empty_entity(SimId(42), stashed_sheet)],
        spawned: Vec::new(),
        roster: None,
    }]);

    // 1. Stashed visited module creature sheets remap cleanly.
    let save = Save {
        hz: TickRate::default().hz(),
        level: level_a.id(),
        snapshot: snapshot.clone(),
        script: world.script_state().clone(),
        stances: world.stance_ids(),
        power_labels: world.power_labels(),
        feat_labels: world.feat_labels(),
    };
    let level_b = arena_with_labels(
        vec![(0, "base_push".to_string()), (299, "mod_nova".to_string())],
        vec![(0, "base_feat".to_string()), (266, "mod_feat".to_string())],
    );
    let mut loaded = save.world(&level_b, 1, None).expect("load stashed");
    let stashed_vec = loaded.snapshot().stash.to_vec();
    let remapped = stashed_vec[0].entities[0].sheet.expect("stashed sheet");
    assert!(remapped.powers.has(299));
    assert!(!remapped.powers.has(290));
    assert!(remapped.feats.has(266));
    assert!(!remapped.feats.has(250));

    // 2. Legacy save with empty labels leaves saved row numbers untouched.
    let legacy_save = Save {
        hz: TickRate::default().hz(),
        level: level_a.id(),
        snapshot,
        script: world.script_state().clone(),
        stances: world.stance_ids(),
        power_labels: Vec::new(),
        feat_labels: Vec::new(),
    };
    let mut legacy_loaded = legacy_save
        .world(&level_b, 1, None)
        .expect("load legacy save");
    assert!(legacy_loaded.powers_gone().is_empty());
    assert!(legacy_loaded.feats_gone().is_empty());
    let untouched = legacy_loaded.snapshot().stash.to_vec()[0].entities[0]
        .sheet
        .expect("stashed sheet");
    assert!(untouched.powers.has(290));
    assert!(untouched.feats.has(250));
}
