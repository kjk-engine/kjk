//! Milestone 4 PR 4.0a verification tests:
//! - Exhaustive `script::State::split_campaign_cell` <-> `join_campaign_cell` round-trip
//! - `CampaignState` extract/apply hash parity on live `CellWorld`
//! - Scoped `ModComponentTables` (`Game` campaign sync vs per-cell `Area` isolation)

use sim::hooks::{ComponentDescriptor, ComponentLifetime, ComponentSize, ComponentSync, Hooks};
use sim::{CellId, CellWorld, Level, SimId, StepReason, TickInput, WorldConfig};

fn init_plugins() {
    sim::set_default_stage_plugins(combat_builtin::stage_plugins());
}

#[test]
fn m4_0a_script_state_split_join_lossless_roundtrip() {
    let mut state = sim::script::State::default();
    state.numbers.insert("K_CURRENT_PLANET".into(), 15);
    state.booleans.insert("K_SWG_BASTILA".into(), true);
    state.strings.insert("K_NAME".into(), "Revan".into());
    state
        .places
        .insert("LOC_A".into(), ([1.5, -2.25, 0.5], 90.0));
    state.unescapable.insert("end_m01aa".into());
    state.next = 42;
    state.next_effect = sim::EffectIds::alone(7);
    state.next_item = sim::ItemIds::alone(19);
    state.gold = 1250;
    state.components = 30;
    state.chemicals = 15;
    state.pazaak_won = true;
    state.button_mash = 9;
    state.subscreen = 2;
    state.credits_started = true;
    state.load_from_save = true;
    state.talk.tokens.insert(10, "Taris".into());
    state.talk.hide_replies = true;
    state.watch.held = Some([100u32, 101u32].into_iter().collect());

    // Cell-local fields
    state
        .locals
        .insert((sim::LocalOwnerKey::Entity(1), 1, 4), 77);
    state.uncommandable.insert(5);
    state.lock_turn.insert(6);
    state.kept.insert(7);
    state.factions.insert(8, 2);
    state.beats.insert(9, 6000);
    state.bench_up = Some(1234);
    state.last_detect_ms = 5500;

    let expected = state.clone();
    let (campaign, mut cell) = state.split_campaign_cell();
    assert_eq!(campaign.gold, 1250);
    assert_eq!(campaign.next, 42);
    assert_eq!(
        campaign.talk.tokens.get(&10).map(String::as_str),
        Some("Taris")
    );
    assert_eq!(
        cell.locals.get(&(sim::LocalOwnerKey::Entity(1), 1, 4)),
        Some(&77)
    );
    assert_eq!(cell.bench_up, Some(1234));

    let rejoined = sim::script::State::join_campaign_cell(campaign.clone(), cell.clone());
    assert_eq!(rejoined, expected);

    // Cell transition reset leaves campaign untouched while clearing cell-transient queues.
    cell.kept.insert(11);
    let left = cell.reset_for_module_entry();
    assert_eq!(left, 0);
    assert!(cell.kept.is_empty());
    assert_eq!(
        cell.locals.get(&(sim::LocalOwnerKey::Entity(1), 1, 4)),
        Some(&77)
    );
    assert_eq!(campaign.gold, 1250);
}

#[test]
fn m4_0a_campaign_state_extract_apply_preserves_hashes_and_cell_area_isolation() {
    init_plugins();

    let make_hooks = || {
        let mut hooks = Hooks::default();
        hooks.components.push(ComponentDescriptor {
            mod_index: 0,
            mod_id: "test_mod".into(),
            component_id: "game_flag".into(),
            local_index: 0,
            size: ComponentSize::Fixed(4),
            sync: ComponentSync::AllPeers,
        });
        hooks
            .component_lifetimes
            .insert((0, 0), ComponentLifetime::Game);
        hooks.components.push(ComponentDescriptor {
            mod_index: 0,
            mod_id: "test_mod".into(),
            component_id: "area_marker".into(),
            local_index: 1,
            size: ComponentSize::Fixed(4),
            sync: ComponentSync::AuthorityOnly,
        });
        hooks
            .component_lifetimes
            .insert((0, 1), ComponentLifetime::Area);
        hooks
    };

    let arena = Level::arena();
    let mut cell_a = CellWorld::new(CellId(1), WorldConfig::one_seat(), arena.clone()).unwrap();
    let mut cell_b = CellWorld::new(CellId(2), WorldConfig::one_seat(), arena.clone()).unwrap();
    cell_a.sim_mut().set_hooks(make_hooks());
    cell_b.sim_mut().set_hooks(make_hooks());

    // Mutate campaign-global state and Game-lifetime component in cell_a.
    cell_a.sim_mut().set_targeted_blocks(true);
    {
        let mut snap = cell_a.snapshot();
        snap.mod_components
            .as_mut_vec()
            .push(sim::components::ComponentSection {
                mod_id: "test_mod".into(),
                component_id: "game_flag".into(),
                size: ComponentSize::Fixed(4),
                rows: vec![(SimId(0), 0x1122_3344u32.to_le_bytes().to_vec())],
            });
        snap.authority_components
            .as_mut_vec()
            .push(sim::components::ComponentSection {
                mod_id: "test_mod".into(),
                component_id: "area_marker".into(),
                size: ComponentSize::Fixed(4),
                rows: vec![(SimId(0), 0xAAAA_0001u32.to_le_bytes().to_vec())],
            });
        cell_a.sim_mut().restore_from(&snap, &arena).unwrap();
    }
    {
        let mut snap_b = cell_b.snapshot();
        snap_b
            .authority_components
            .as_mut_vec()
            .push(sim::components::ComponentSection {
                mod_id: "test_mod".into(),
                component_id: "area_marker".into(),
                size: ComponentSize::Fixed(4),
                rows: vec![(SimId(0), 0xBBBB_0002u32.to_le_bytes().to_vec())],
            });
        cell_b.sim_mut().restore_from(&snap_b, &arena).unwrap();
    }

    // Extract campaign from cell_a and re-apply to cell_a -> exact hash parity.
    let before = cell_a.snapshot();
    let campaign = cell_a.extract_campaign();
    cell_a.apply_campaign(&campaign);
    let after = cell_a.snapshot();
    assert_eq!(before.hash(), after.hash());
    assert_eq!(before.authority_hash(), after.authority_hash());

    // Applying campaign to cell_b syncs Game component while preserving cell_b's Area component!
    cell_b.apply_campaign(&campaign);
    let snap_b = cell_b.snapshot();
    assert!(
        snap_b
            .mod_components
            .iter()
            .any(|s| s.component_id == "game_flag"
                && s.rows == vec![(SimId(0), 0x1122_3344u32.to_le_bytes().to_vec())]),
        "Game-lifetime component must sync via CampaignState"
    );
    assert!(
        snap_b
            .authority_components
            .iter()
            .any(|s| s.component_id == "area_marker"
                && s.rows == vec![(SimId(0), 0xBBBB_0002u32.to_le_bytes().to_vec())]),
        "cell_b's Area-lifetime component must be untouched by CampaignState apply"
    );

    // Dropping Area components on cell_a leaves cell_a's Game component and cell_b's Area component intact.
    cell_a.drop_area_components();
    let snap_a_after_drop = cell_a.snapshot();
    assert!(snap_a_after_drop.authority_components.is_empty());
    assert!(
        snap_a_after_drop
            .mod_components
            .iter()
            .any(|s| s.component_id == "game_flag")
    );
    let _ = cell_b.step(1, &TickInput::default(), 8, StepReason::Authority);
    let snap_b_after = cell_b.snapshot();
    assert!(
        snap_b_after
            .authority_components
            .iter()
            .any(|s| s.component_id == "area_marker")
    );
}
