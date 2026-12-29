use std::collections::BTreeMap;
use std::sync::Arc;

use script_ncs::catalog::Catalog;
use script_ncs::vm::{Deferred, ObjectId};
use sim::combat::Sheet;
use sim::combat::bar::Content;
use sim::combat::effects::{Lasting, Modifies};
use sim::combat::items::{Carried, Shelf, Shielded, Stimmed};
use sim::inventory::{ItemFacts, ItemSpell, Limit, Property, Upgrade};
use sim::script::actions::{Action, Intent, Queued, Target, Use};
use sim::script::effects::{Applied, Effect};
use sim::script::party::{Kept, Npc};
use sim::script::{Cast, Delayed, Left, Library, Talents, last};
use sim::{
    EntityState, Kind, Level, Place, Save, SimId, SimWorld, Stash, Stashed, TickRate, WorldConfig,
};

fn arena_with_labels(powers: Vec<(u16, String)>, feats: Vec<(u16, String)>) -> Level {
    let lib = Library::new(Catalog::default(), BTreeMap::new(), Talents::default())
        .with_row_labels(powers, feats);
    approved_tests::arena().with_scripts(lib)
}

fn empty_entity(id: SimId, sheet: Sheet) -> EntityState {
    let mut world = SimWorld::new(WorldConfig::one_seat(), approved_tests::arena()).expect("arena");
    let mut base = world.snapshot().entities[0];
    base.id = id;
    base.kind = Kind::Avatar(sim::Seat(1));
    base.sheet = Some(sheet);
    base
}

#[test]
fn save_remaps_powers_and_feats_across_mod_reordering() {
    approved_tests::init_stage_plugins();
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
            datapad: false,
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
        mods: world.saved_mods(),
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
    approved_tests::init_stage_plugins();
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
        mods: world.saved_mods(),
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
    approved_tests::init_stage_plugins();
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
            cell: sim::CellId(1),
        },
        entities: vec![empty_entity(SimId(42), stashed_sheet)],
        spawned: Vec::new(),
        roster: None,
        mod_components: Vec::new(),
        authority_components: Vec::new(),
        awaited: Vec::new(),
        crafts: Vec::new(),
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
        mods: world.saved_mods(),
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
        mods: Vec::new(),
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

#[test]
fn duplicate_labels_stay_distinct_and_pair_in_order() {
    approved_tests::init_stage_plugins();
    let powers_a = vec![
        (10, "force_power_push".to_string()),
        (290, "force_power_improved_force_barrier".to_string()),
        (291, "force_power_improved_force_barrier".to_string()),
    ];
    let feats_a = vec![
        (10, "feat_base_focus".to_string()),
        (250, "feat_duplicate_custom".to_string()),
        (251, "feat_duplicate_custom".to_string()),
    ];
    let level_a = arena_with_labels(powers_a, feats_a);
    let mut world = SimWorld::new(WorldConfig::one_seat(), level_a.clone()).expect("world a");
    let mut snapshot = world.snapshot();

    let mut sheet = snapshot.entities[0].sheet.expect("player sheet");
    // Know only the second duplicate power row (291) initially, and both duplicate feat rows.
    sheet.powers.insert(291);
    sheet.feats.insert(250);
    sheet.feats.insert(251);
    let mut bar = sheet.bar;
    assert!(bar.put(0, Content::Power(290)));
    assert!(bar.put(1, Content::Power(291)));
    sheet.bar = bar;
    snapshot.entities[0].sheet = Some(sheet);

    let save = Save {
        hz: TickRate::default().hz(),
        level: level_a.id(),
        snapshot: snapshot.clone(),
        script: world.script_state().clone(),
        stances: world.stance_ids(),
        power_labels: world.power_labels(),
        feat_labels: world.feat_labels(),
        mods: world.saved_mods(),
    };

    // Case 1: Both copies shift down when an earlier mod inserts rows.
    let level_shifted = arena_with_labels(
        vec![
            (10, "force_power_push".to_string()),
            (294, "mod_earlier".to_string()),
            (295, "force_power_improved_force_barrier".to_string()),
            (296, "force_power_improved_force_barrier".to_string()),
        ],
        vec![
            (10, "feat_base_focus".to_string()),
            (260, "feat_duplicate_custom".to_string()),
            (261, "feat_duplicate_custom".to_string()),
        ],
    );
    let mut loaded = save
        .world(&level_shifted, 1, None)
        .expect("load shifted duplicates");
    assert!(loaded.powers_gone().is_empty());
    assert!(loaded.feats_gone().is_empty());
    let loaded_sheet = loaded.snapshot().entities[0].sheet.expect("sheet");
    assert!(!loaded_sheet.powers.has(295));
    assert!(loaded_sheet.powers.has(296));
    assert_eq!(loaded_sheet.bar.slots()[0], Some(Content::Power(295)));
    assert_eq!(loaded_sheet.bar.slots()[1], Some(Content::Power(296)));
    assert!(loaded_sheet.feats.has(260));
    assert!(loaded_sheet.feats.has(261));

    // Case 2: First copy stays pinned at 290 while second copy moves from 291 to 298.
    let level_one_pinned = arena_with_labels(
        vec![
            (10, "force_power_push".to_string()),
            (290, "force_power_improved_force_barrier".to_string()),
            (291, "mod_inserted_between".to_string()),
            (298, "force_power_improved_force_barrier".to_string()),
        ],
        vec![
            (10, "feat_base_focus".to_string()),
            (250, "feat_duplicate_custom".to_string()),
            (258, "feat_duplicate_custom".to_string()),
        ],
    );
    let mut loaded_pinned = save
        .world(&level_one_pinned, 1, None)
        .expect("load one pinned duplicate");
    assert!(loaded_pinned.powers_gone().is_empty());
    let pinned_sheet = loaded_pinned.snapshot().entities[0].sheet.expect("sheet");
    assert!(!pinned_sheet.powers.has(290));
    assert!(pinned_sheet.powers.has(298));
    assert_eq!(pinned_sheet.bar.slots()[0], Some(Content::Power(290)));
    assert_eq!(pinned_sheet.bar.slots()[1], Some(Content::Power(298)));
    assert!(pinned_sheet.feats.has(250));
    assert!(pinned_sheet.feats.has(258));

    // Case 3: Only one copy remains in the new table -> pinned copy survives, excess is removed.
    let level_one_removed = arena_with_labels(
        vec![
            (10, "force_power_push".to_string()),
            (290, "force_power_improved_force_barrier".to_string()),
        ],
        vec![
            (10, "feat_base_focus".to_string()),
            (250, "feat_duplicate_custom".to_string()),
        ],
    );
    let mut loaded_trimmed = save
        .world(&level_one_removed, 1, None)
        .expect("load with excess duplicate removed");
    assert_eq!(
        loaded_trimmed.powers_gone(),
        &["force_power_improved_force_barrier".to_string()]
    );
    assert_eq!(
        loaded_trimmed.feats_gone(),
        &["feat_duplicate_custom".to_string()]
    );
    let trimmed_sheet = loaded_trimmed.snapshot().entities[0].sheet.expect("sheet");
    assert!(!trimmed_sheet.powers.has(290));
    assert_eq!(trimmed_sheet.bar.slots()[0], Some(Content::Power(290)));
    assert_eq!(trimmed_sheet.bar.slots()[1], None);
    assert!(trimmed_sheet.feats.has(250));
    assert!(!trimmed_sheet.feats.has(251));
}

#[test]
fn blank_four_star_rows_remain_untouched() {
    approved_tests::init_stage_plugins();
    let level_a = arena_with_labels(
        vec![
            (0, "force_power_push".to_string()),
            (15, "****".to_string()),
            (16, "****".to_string()),
            (290, "mod_a_nova".to_string()),
        ],
        vec![
            (0, "feat_base_focus".to_string()),
            (20, "****".to_string()),
            (21, "****".to_string()),
            (250, "mod_a_mastery".to_string()),
        ],
    );
    let mut world = SimWorld::new(WorldConfig::one_seat(), level_a.clone()).expect("world a");
    let mut snapshot = world.snapshot();
    let mut sheet = snapshot.entities[0].sheet.expect("sheet");
    sheet.powers.insert(16);
    sheet.powers.insert(290);
    sheet.feats.insert(21);
    sheet.feats.insert(250);
    snapshot.entities[0].sheet = Some(sheet);

    let save = Save {
        hz: TickRate::default().hz(),
        level: level_a.id(),
        snapshot,
        script: world.script_state().clone(),
        stances: world.stance_ids(),
        power_labels: world.power_labels(),
        feat_labels: world.feat_labels(),
        mods: world.saved_mods(),
    };

    let level_b = arena_with_labels(
        vec![
            (0, "force_power_push".to_string()),
            (15, "****".to_string()),
            (295, "mod_a_nova".to_string()),
        ],
        vec![
            (0, "feat_base_focus".to_string()),
            (20, "****".to_string()),
            (260, "mod_a_mastery".to_string()),
        ],
    );
    let mut loaded = save.world(&level_b, 1, None).expect("load blank rows");
    assert!(loaded.powers_gone().is_empty());
    assert!(loaded.feats_gone().is_empty());
    let loaded_sheet = loaded.snapshot().entities[0].sheet.expect("sheet");
    assert!(loaded_sheet.powers.has(16));
    assert!(!loaded_sheet.powers.has(15));
    assert!(loaded_sheet.powers.has(295));
    assert!(!loaded_sheet.powers.has(290));
    assert!(loaded_sheet.feats.has(21));
    assert!(!loaded_sheet.feats.has(20));
    assert!(loaded_sheet.feats.has(260));
    assert!(!loaded_sheet.feats.has(250));
}

#[test]
fn save_remaps_and_retires_active_pending_and_queued_spells() {
    approved_tests::init_stage_plugins();
    let level_a = arena_with_labels(
        vec![
            (0, "force_power_push".to_string()),
            (290, "mod_armor".to_string()),
            (291, "mod_shield".to_string()),
            (292, "mod_stim".to_string()),
            (293, "mod_using".to_string()),
            (294, "mod_queued_item".to_string()),
            (295, "mod_cast".to_string()),
            (296, "mod_gone_spell".to_string()),
        ],
        vec![
            (0, "feat_base_focus".to_string()),
            (250, "mod_feat_talent".to_string()),
            (251, "mod_gone_feat".to_string()),
        ],
    );
    let mut world = SimWorld::new(WorldConfig::one_seat(), level_a.clone()).expect("world a");
    let mut snapshot = world.snapshot();

    let player = &mut snapshot.entities[0];
    let mut fighter = player.fighter.expect("player fighter");
    fighter.last_command.force = 290;
    fighter.effects.lasting[0] = Some(Lasting {
        modifies: Modifies::Defence,
        amount: 4,
        of: 0,
        until: 10_000,
        spell: 290,
        by: 1,
        id: 1,
        at: 100,
        third: 0,
        subtype: Default::default(),
    });
    fighter.effects.lasting[1] = Some(Lasting {
        modifies: Modifies::Defence,
        amount: 2,
        of: 0,
        until: 10_000,
        spell: 296,
        by: 1,
        id: 2,
        at: 100,
        third: 0,
        subtype: Default::default(),
    });
    fighter.effects.lasting[2] = Some(Lasting {
        modifies: Modifies::Faction,
        amount: 0,
        of: 2,
        until: 10_000,
        spell: u16::MAX,
        by: 1,
        id: 3,
        at: 100,
        third: 0,
        subtype: Default::default(),
    });
    fighter.pack.shield = Some(Shielded::item(291, 0b11, 50, 10_000));
    fighter.pack.stim = Some(Stimmed {
        row: 292,
        until: 10_000,
    });
    fighter.pack.vitality = 800;
    fighter.pack.using = Some((293, 5_000));
    fighter.pack.ordered = true;
    fighter.pack.queued = Some(294);
    fighter.pack.last = (293, 1_000);
    player.fighter = Some(fighter);

    let mut script = world.script_state().clone();
    script.applied.push(Applied {
        target: ObjectId(1),
        by: ObjectId(1),
        effect: Effect::Heal(10),
        until: None,
        spell: 290,
        id: 10,
        at: None,
        save: None,
        laid: false,
    });
    script.applied.push(Applied {
        target: ObjectId(1),
        by: ObjectId(1),
        effect: Effect::Heal(5),
        until: None,
        spell: 296,
        id: 11,
        at: None,
        save: None,
        laid: false,
    });
    script.applied.push(Applied {
        target: ObjectId(1),
        by: ObjectId(1),
        effect: Effect::Damage { amount: 3, kind: 1 },
        until: None,
        spell: Applied::BLOW,
        id: 12,
        at: None,
        save: None,
        laid: false,
    });
    script.delayed.push(Delayed {
        due_ms: 500,
        order: 1,
        caller: ObjectId(1),
        script: "k_sp_mod".to_string(),
        deferred: Deferred {
            resume: 0,
            globals: Vec::new(),
            locals: Vec::new(),
        },
        spell: Some(Cast {
            caster: ObjectId(1),
            row: 295,
            target: ObjectId(2),
            at: [0.0; 3],
            caught: Vec::new(),
            rolled: Vec::new(),
            from_item: false,
            area_effect: None,
            delivery: sim::script::CastDelivery::RealTime,
        }),
        talk: None,
        cue: None,
        run: None,
        ai: false,
        code: None,
        bench: false,
        origin_cell: sim::CellId::ROOT,
    });
    script.delayed.push(Delayed {
        due_ms: 600,
        order: 2,
        caller: ObjectId(1),
        script: "k_sp_gone".to_string(),
        deferred: Deferred {
            resume: 0,
            globals: Vec::new(),
            locals: Vec::new(),
        },
        spell: Some(Cast {
            caster: ObjectId(1),
            row: 296,
            target: ObjectId(2),
            at: [0.0; 3],
            caught: Vec::new(),
            rolled: Vec::new(),
            from_item: false,
            area_effect: None,
            delivery: sim::script::CastDelivery::RealTime,
        }),
        talk: None,
        cue: None,
        run: None,
        ai: false,
        code: None,
        bench: false,
        origin_cell: sim::CellId::ROOT,
    });
    script.actions.insert(
        1,
        vec![
            Queued {
                action: Action::Cast {
                    row: 295,
                    target: Target::Object(ObjectId(2)),
                    fake: false,
                    cheat: false,
                },
                started_ms: None,
            },
            Queued {
                action: Action::Cast {
                    row: 296,
                    target: Target::Object(ObjectId(2)),
                    fake: false,
                    cheat: false,
                },
                started_ms: None,
            },
            Queued {
                action: Action::Talent {
                    talent: Use::Power(290),
                    target: ObjectId(2),
                },
                started_ms: None,
            },
            Queued {
                action: Action::Talent {
                    talent: Use::Feat(250),
                    target: ObjectId(2),
                },
                started_ms: None,
            },
            Queued {
                action: Action::Talent {
                    talent: Use::Feat(251),
                    target: ObjectId(2),
                },
                started_ms: None,
            },
        ],
    );
    script.intents.insert(
        1,
        Intent {
            target: ObjectId(2),
            passive: false,
            talent: Some(Use::Power(295)),
        },
    );
    script.intents.insert(
        2,
        Intent {
            target: ObjectId(1),
            passive: false,
            talent: Some(Use::Power(296)),
        },
    );
    script.spell_events.push((ObjectId(1), 290, false));
    script.spell_events.push((ObjectId(1), 296, true));
    script.last.insert((1, last::SPELL), 290);
    script.last.insert((2, last::SPELL), 296);
    let mut left = Left::default();
    left.delayed.push(script.delayed[0].clone());
    left.actions.insert(
        9,
        vec![Queued {
            action: Action::Cast {
                row: 296,
                target: Target::Object(ObjectId(2)),
                fake: false,
                cheat: false,
            },
            started_ms: None,
        }],
    );
    script.left.insert("other".to_string(), left);

    let save = Save {
        hz: TickRate::default().hz(),
        level: level_a.id(),
        snapshot,
        script,
        stances: world.stance_ids(),
        power_labels: world.power_labels(),
        feat_labels: world.feat_labels(),
        mods: world.saved_mods(),
    };
    let decoded = Save::decode(&save.encode()).expect("decode active/queued save");

    // Shift surviving rows and uninstall mod_gone_spell + mod_gone_feat.
    let level_b = arena_with_labels(
        vec![
            (0, "force_power_push".to_string()),
            (300, "mod_armor".to_string()),
            (301, "mod_shield".to_string()),
            (302, "mod_stim".to_string()),
            (303, "mod_using".to_string()),
            (304, "mod_queued_item".to_string()),
            (305, "mod_cast".to_string()),
        ],
        vec![
            (0, "feat_base_focus".to_string()),
            (260, "mod_feat_talent".to_string()),
        ],
    );
    let mut loaded = decoded.world(&level_b, 1, None).expect("load remapped");
    assert_eq!(loaded.powers_gone(), &["mod_gone_spell".to_string()]);
    assert_eq!(loaded.feats_gone(), &["mod_gone_feat".to_string()]);

    let loaded_fighter = loaded.snapshot().entities[0].fighter.expect("fighter");
    assert_eq!(loaded_fighter.last_command.force, 300);
    assert_eq!(
        loaded_fighter.effects.lasting[0].map(|l| l.spell),
        Some(300)
    );
    assert_eq!(loaded_fighter.effects.lasting[1], None);
    assert_eq!(
        loaded_fighter.effects.lasting[2].map(|l| l.spell),
        Some(u16::MAX)
    );
    assert_eq!(loaded_fighter.pack.shield.map(|s| s.row), Some(301));
    assert_eq!(loaded_fighter.pack.stim.map(|s| s.row), Some(302));
    assert_eq!(loaded_fighter.pack.vitality, 800);
    assert_eq!(loaded_fighter.pack.using, Some((303, 5_000)));
    assert_eq!(loaded_fighter.pack.queued, Some(304));
    assert_eq!(loaded_fighter.pack.last, (303, 1_000));

    let loaded_script = loaded.script_state();
    assert_eq!(loaded_script.applied.len(), 2);
    assert_eq!(loaded_script.applied[0].spell, 300);
    assert_eq!(loaded_script.applied[1].spell, Applied::BLOW);
    assert_eq!(loaded_script.delayed.len(), 1);
    assert_eq!(
        loaded_script.delayed[0].spell.as_ref().map(|c| c.row),
        Some(305)
    );
    let queue = loaded_script.actions.get(&1).expect("entity 1 queue");
    assert_eq!(queue.len(), 3);
    assert!(matches!(queue[0].action, Action::Cast { row: 305, .. }));
    assert!(matches!(
        queue[1].action,
        Action::Talent {
            talent: Use::Power(300),
            ..
        }
    ));
    assert!(matches!(
        queue[2].action,
        Action::Talent {
            talent: Use::Feat(260),
            ..
        }
    ));
    assert_eq!(
        loaded_script.intents.get(&1).and_then(|i| i.talent),
        Some(Use::Power(305))
    );
    assert_eq!(loaded_script.intents.get(&2).and_then(|i| i.talent), None);
    assert_eq!(loaded_script.spell_events[0].1, 300);
    assert_eq!(loaded_script.spell_events[1].1, -1);
    assert_eq!(loaded_script.last.get(&(1, last::SPELL)), Some(&300));
    assert_eq!(loaded_script.last.get(&(2, last::SPELL)), None);
    let left = loaded_script.left.get("other").expect("left module");
    assert_eq!(left.delayed[0].spell.as_ref().map(|c| c.row), Some(305));
    assert!(left.actions.is_empty());

    // Now uninstall the remaining stim/shield/armor spells and verify clean retirement.
    let level_c = arena_with_labels(
        vec![(0, "force_power_push".to_string())],
        vec![(0, "feat_base_focus".to_string())],
    );
    let save2 = Save {
        hz: TickRate::default().hz(),
        level: level_b.id(),
        snapshot: loaded.snapshot(),
        script: loaded.script_state().clone(),
        stances: loaded.stance_ids(),
        power_labels: loaded.power_labels(),
        feat_labels: loaded.feat_labels(),
        mods: loaded.saved_mods(),
    };
    let mut retired = save2.world(&level_c, 1, None).expect("load retired");
    assert_eq!(
        retired.powers_gone(),
        &[
            "mod_armor".to_string(),
            "mod_cast".to_string(),
            "mod_queued_item".to_string(),
            "mod_shield".to_string(),
            "mod_stim".to_string(),
            "mod_using".to_string(),
        ]
    );
    assert_eq!(retired.feats_gone(), &["mod_feat_talent".to_string()]);
    let retired_fighter = retired.snapshot().entities[0].fighter.expect("fighter");
    assert_eq!(retired_fighter.last_command.force, 0);
    assert_eq!(retired_fighter.effects.lasting[0], None);
    assert_eq!(retired_fighter.pack.shield, None);
    assert_eq!(retired_fighter.pack.stim, None);
    assert_eq!(retired_fighter.pack.vitality, 0);
    assert_eq!(retired_fighter.pack.using, None);
    assert!(!retired_fighter.pack.ordered);
    assert_eq!(retired_fighter.pack.queued, None);
    assert_eq!(retired_fighter.pack.last, (0, 0));
    assert!(retired.script_state().actions.is_empty());
    assert!(retired.script_state().delayed.is_empty());
    assert_eq!(retired.script_state().applied.len(), 1);
    assert_eq!(retired.script_state().applied[0].spell, Applied::BLOW);
}

#[test]
fn dropped_item_requirements_and_picks_record_gone_warnings() {
    approved_tests::init_stage_plugins();
    let level_a = arena_with_labels(
        vec![
            (0, "force_power_push".to_string()),
            (291, "mod_item_spell".to_string()),
            (292, "mod_pick_item".to_string()),
        ],
        vec![
            (0, "feat_base_focus".to_string()),
            (251, "mod_need_feat".to_string()),
            (252, "mod_upgrade_feat".to_string()),
        ],
    );
    let mut world = SimWorld::new(WorldConfig::one_seat(), level_a.clone()).expect("world a");
    let mut snapshot = world.snapshot();

    let mut sheet = snapshot.entities[0].sheet.expect("sheet");
    let temp_carried = [Some(Carried { row: 292, count: 1 }), None, None, None];
    assert_eq!(
        sheet.picks.pick_item(292, &temp_carried),
        Some(Shelf::Shield)
    );
    snapshot.entities[0].sheet = Some(sheet);

    let facts = ItemFacts {
        spell: Some(ItemSpell { row: 291, cost: 1 }),
        needs: vec![251],
        upgrades: vec![Upgrade {
            row: 0,
            kind: 0,
            template: "mod_crystal".to_string(),
            properties: vec![Property::Feat(252), Property::Limit(Limit::Feat(252))],
            rows: 0,
        }],
        ..ItemFacts::plain("mod_blade")
    };
    let mut script = world.script_state().clone();
    script.known.insert("mod_blade".to_string(), facts.clone());
    world.set_script_state(script);
    let goods = Arc::make_mut(&mut snapshot.goods);
    goods.known.insert("mod_blade".to_string(), facts);

    let save = Save {
        hz: TickRate::default().hz(),
        level: level_a.id(),
        snapshot,
        script: world.script_state().clone(),
        stances: world.stance_ids(),
        power_labels: world.power_labels(),
        feat_labels: world.feat_labels(),
        mods: world.saved_mods(),
    };
    let level_b = arena_with_labels(
        vec![(0, "force_power_push".to_string())],
        vec![(0, "feat_base_focus".to_string())],
    );
    let mut loaded = save.world(&level_b, 1, None).expect("load without mod");
    assert_eq!(
        loaded.powers_gone(),
        &["mod_item_spell".to_string(), "mod_pick_item".to_string()]
    );
    assert_eq!(
        loaded.feats_gone(),
        &["mod_need_feat".to_string(), "mod_upgrade_feat".to_string()]
    );
    let loaded_sheet = loaded.snapshot().entities[0].sheet.expect("sheet");
    assert_eq!(loaded_sheet.picks.item(Shelf::Shield), None);
    let loaded_goods_snap = loaded.snapshot();
    for known in [
        loaded.script_state().known.get("mod_blade"),
        loaded_goods_snap.goods.known.get("mod_blade"),
    ] {
        let known = known.expect("known blade");
        assert_eq!(known.spell, None);
        assert!(known.needs.is_empty());
        assert!(known.upgrades[0].properties.is_empty());
    }
}

#[test]
fn save_fit_preserves_labels_when_level_has_none() {
    approved_tests::init_stage_plugins();
    let powers_a = vec![
        (0, "force_power_push".to_string()),
        (290, "mod_a_nova".to_string()),
    ];
    let feats_a = vec![
        (0, "feat_base_focus".to_string()),
        (250, "mod_a_mastery".to_string()),
    ];
    let level_a = arena_with_labels(powers_a.clone(), feats_a.clone());
    let mut world = SimWorld::new(WorldConfig::one_seat(), level_a.clone()).expect("world a");
    let mut snapshot = world.snapshot();
    let mut sheet = snapshot.entities[0].sheet.expect("sheet");
    sheet.powers.insert(290);
    sheet.feats.insert(250);
    snapshot.entities[0].sheet = Some(sheet);

    let mut save = Save {
        hz: TickRate::default().hz(),
        level: level_a.id(),
        snapshot,
        script: world.script_state().clone(),
        stances: world.stance_ids(),
        power_labels: world.power_labels(),
        feat_labels: world.feat_labels(),
        mods: world.saved_mods(),
    };

    // Fitting against a stripped Level without a script library must preserve saved labels.
    save.fit(&approved_tests::arena());
    assert_eq!(save.power_labels, powers_a);
    assert_eq!(save.feat_labels, feats_a);
    let sheet_after_empty = save.snapshot.entities[0].sheet.expect("sheet");
    assert!(sheet_after_empty.powers.has(290));
    assert!(sheet_after_empty.feats.has(250));

    // Fitting against a level with labels updates them and remaps rows.
    let powers_b = vec![
        (0, "force_power_push".to_string()),
        (299, "mod_a_nova".to_string()),
    ];
    let feats_b = vec![
        (0, "feat_base_focus".to_string()),
        (266, "mod_a_mastery".to_string()),
    ];
    save.fit(&arena_with_labels(powers_b.clone(), feats_b.clone()));
    assert_eq!(save.power_labels, powers_b);
    assert_eq!(save.feat_labels, feats_b);
    let sheet_after_remap = save.snapshot.entities[0].sheet.expect("sheet");
    assert!(sheet_after_remap.powers.has(299));
    assert!(!sheet_after_remap.powers.has(290));
    assert!(sheet_after_remap.feats.has(266));
    assert!(!sheet_after_remap.feats.has(250));
}
