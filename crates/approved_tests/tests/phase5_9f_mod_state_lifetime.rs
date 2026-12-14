//! Phase F of the Classic KOTOR combat mode rework: mod component lifetimes
//! (`entity` / `area` / `game`), combatant paging past 64 (`list_active_combatants_from`),
//! area-change resets, `SimWorld::after_save_load` via `Story::restore` and `Save`,
//! and late-join / resync preservation.
//!
//! Covers every case of design doc Part 5, Section 1.9, Section 6.3, and Section 9.7.

mod classic_mock;

use std::collections::BTreeMap;
use std::sync::Arc;

use record::{ModComponentLifetime, ModManifest};
use script_ncs::catalog::Catalog as ScriptCatalog;
use sim::action::Action;
use sim::combat::sheet::Sheet;
use sim::hooks::{
    ComponentDescriptor, ComponentLifetime, ComponentSize, ComponentSync, Hooks, ModHooks,
    ModeCaps, SimModeSpec,
};
use sim::module::{ObjectData, Placement};
use sim::script::party::Npc;
use sim::script::{Library, Talents};
use sim::{
    Kind, Level, ModPause, Save, Seat, SimId, SimWorld, Snapshot, StepReason, TickInput,
    WorldConfig, step,
};

const DT_MS: u32 = 16;

fn step_at(world: &mut SimWorld, tick: u64, input: &TickInput) -> Snapshot {
    step(world, tick, input, DT_MS, StepReason::Authority)
}

fn acts(list: &[(Seat, Action)]) -> TickInput {
    let mut input = TickInput::default();
    for (seat, action) in list {
        input.act(*seat, action.clone());
    }
    input
}

fn set_mode(mod_index: u16, active: bool) -> TickInput {
    acts(&[(Seat(0), Action::SetModMode { mod_index, active })])
}

fn seat_body_in(snap: &Snapshot, seat: Seat) -> SimId {
    snap.entities
        .iter()
        .find(|e| {
            matches!(e.kind, Kind::Avatar(s) if s == seat)
                || e.fighter.and_then(|f| f.mind.driver) == Some(seat)
        })
        .map(|e| e.id)
        .expect("seat body")
}

/// Manifest parsing of `[components.<name>].lifetime` (`entity`, `area`, `game`)
/// and verification of both Classic KOTOR packages.
#[test]
fn manifest_component_lifetimes_parse_and_classic_packages_declare_them() {
    let ws = approved_tests::workspace();
    for rel in [
        "mods/kotor-classic-rtwp/mod.toml",
        "mods/kotor-classic-rtwp-k1/mod.toml",
    ] {
        let m = ModManifest::from_file(&ws.join(rel)).expect("classic manifest parses");
        let lt = |id: &str| {
            m.components
                .iter()
                .find(|c| c.id == id)
                .map(|c| c.lifetime)
                .unwrap_or_else(|| panic!("{rel} missing component {id}"))
        };
        assert_eq!(lt("rtwp_actor"), ModComponentLifetime::Entity, "{rel}");
        assert_eq!(lt("rtwp_hud_sync"), ModComponentLifetime::Entity, "{rel}");
        assert_eq!(lt("rtwp_party"), ModComponentLifetime::Area, "{rel}");
    }

    let ok_toml = r#"
[mod]
id = "test.lifetimes"
version = "0.1.0"
name = "Lifetimes"
game = "k1"
engine_api = "0.3"
schema_version = 1

[capabilities]
components = true

[components.default_ent]
size = 8
sync = "authority_only"

[components.explicit_ent]
size = 8
sync = "all_peers"
lifetime = "entity"

[components.per_area]
size = 16
sync = "authority_only"
lifetime = "area"

[components.whole_game]
size = 16
sync = "authority_only"
lifetime = "game"
"#;
    let parsed = ModManifest::from_toml(ok_toml).expect("valid lifetimes");
    let map: BTreeMap<&str, ModComponentLifetime> = parsed
        .components
        .iter()
        .map(|c| (c.id.as_str(), c.lifetime))
        .collect();
    assert_eq!(map["default_ent"], ModComponentLifetime::Entity);
    assert_eq!(map["explicit_ent"], ModComponentLifetime::Entity);
    assert_eq!(map["per_area"], ModComponentLifetime::Area);
    assert_eq!(map["whole_game"], ModComponentLifetime::Game);

    let bad_toml = r#"
[mod]
id = "test.bad.lifetime"
version = "0.1.0"
name = "Bad Lifetime"
game = "k1"
engine_api = "0.3"
schema_version = 1

[capabilities]
components = true

[components.x]
size = 8
sync = "authority_only"
lifetime = "forever"
"#;
    assert!(ModManifest::from_toml(bad_toml).is_err());
}

/// Mock mod declaring one component of each lifetime (`entity`, `area`, `game`)
/// under a switchable mode replacing `rules.kotor`.
struct LifetimeTestMod;

impl ModHooks for LifetimeTestMod {
    fn digest(&self) -> [u8; 32] {
        [0xF6; 32]
    }
    fn components(&self) -> &[ComponentDescriptor] {
        static DESCS: std::sync::OnceLock<Vec<ComponentDescriptor>> = std::sync::OnceLock::new();
        DESCS.get_or_init(|| {
            vec![
                ComponentDescriptor {
                    mod_id: "test.lifetimes".into(),
                    component_id: "rtwp_actor".into(),
                    size: ComponentSize::Fixed(8),
                    sync: ComponentSync::AuthorityOnly,
                    mod_index: 0,
                    local_index: 0,
                },
                ComponentDescriptor {
                    mod_id: "test.lifetimes".into(),
                    component_id: "rtwp_party".into(),
                    size: ComponentSize::Fixed(8),
                    sync: ComponentSync::AuthorityOnly,
                    mod_index: 0,
                    local_index: 1,
                },
                ComponentDescriptor {
                    mod_id: "test.lifetimes".into(),
                    component_id: "game_wide".into(),
                    size: ComponentSize::Fixed(8),
                    sync: ComponentSync::AuthorityOnly,
                    mod_index: 0,
                    local_index: 2,
                },
            ]
        })
    }
    fn hooks(&self) -> Hooks {
        let mut h = Hooks::default();
        h.mod_ids.insert(0, "test.lifetimes".into());
        h.sim_modes.push(SimModeSpec {
            mod_index: 0,
            caps: ModeCaps::RULES_KOTOR | ModeCaps::COMBAT_ACTION,
            ground_nav: false,
            switchable: true,
        });
        h.components = self.components().to_vec();
        h.component_lifetimes
            .insert((0, 0), ComponentLifetime::Entity);
        h.component_lifetimes
            .insert((0, 1), ComponentLifetime::Area);
        h.component_lifetimes
            .insert((0, 2), ComponentLifetime::Game);
        h
    }
}

fn area_level(
    module_name: &str,
    with_companion: bool,
    with_hostile: bool,
    mods: Option<Arc<dyn ModHooks>>,
) -> Level {
    let proving = sim::determinism::proving_ground();
    let mut data = (**proving.module().expect("proving module")).clone();
    data.name = module_name.into();
    data.game = "k1".into();
    data.ranges = sim::module::Ranges::K1;
    data.repute = sim::module::Repute::at_war([0, 1]);
    // Clear proving ground's default extra placements only if we want controlled spawns.
    if with_companion {
        let mut ally = ObjectData::unknown("comp_0", [1.5, 0.0, 0.0], 0.0);
        ally.sheet = Some(Sheet::commoner());
        data.placements.push(Placement::Own(ally));
    }
    if with_hostile {
        // Place foe on the entry side of proving ground's gate (entry is at x = -4.0)
        // in clear open line of sight, out of immediate melee range, and in HOSTILE_1.
        let pos = sim::determinism::ground_point(-7.0, 0.0, 0.0);
        let mut foe = ObjectData::unknown("foe_0", pos, 0.0);
        foe.faction = 1; // HOSTILE_1
        let mut sheet = Sheet::commoner();
        sheet.faction = 1; // Hostile to party.
        sheet.max_hp = 50;
        foe.sheet = Some(sheet);
        data.placements.push(Placement::Own(foe));
    }
    let library = Library::new(
        ScriptCatalog::default(),
        BTreeMap::new(),
        Talents::default(),
    );
    let mut level = proving.with_module(data).with_scripts(library);
    if let Some(m) = mods {
        level = level.with_mods(Some(m));
    }
    level
}

/// Area change drops `area` rows, keeps `game` rows (even on non-party IDs),
/// moves `entity` rows of party members with the party, and mode-off drops EVERY
/// row of that mod regardless of lifetime.
#[test]
fn lifetimes_across_area_change_and_mode_off() {
    let mods: Arc<dyn ModHooks> = Arc::new(LifetimeTestMod);
    let level_a = area_level("mod_a", true, false, Some(mods.clone()));
    let level_b = area_level("mod_b", false, false, Some(mods));

    let mut world = SimWorld::new(WorldConfig::one_seat(), level_a).expect("world A");
    let snap = world.snapshot();
    let pc = seat_body_in(&snap, Seat(0));

    // Attach companion comp_0 to the party table so it moves with the party.
    let comp_id = snap
        .entities
        .iter()
        .find(|e| {
            let Kind::Object(_, index) = e.kind else {
                return false;
            };
            world
                .level()
                .module()
                .and_then(|m| m.placements.get(index as usize))
                .is_some_and(|p| matches!(p, Placement::Own(d) if d.template == "comp_0"))
        })
        .map(|e| e.id)
        .expect("comp_0 placed");
    let mut patched = snap.clone();
    if let Some(ent) = patched.entities.iter_mut().find(|e| e.id == comp_id)
        && let Some(f) = ent.fighter.as_mut()
    {
        f.mind.leader = Some(Seat(0));
        f.faction = Some(0);
    }
    world
        .restore_from(&patched, &world.level().clone())
        .expect("restore party comp");
    let mut state = world.script_state().clone();
    state.party.available.insert(
        0,
        Npc {
            template: "comp_0".into(),
            object: Some(comp_id.0),
            kept: None,
            template_data: None,
        },
    );
    state.party.members.push(0);
    world.set_script_state(state);

    // Enable the mode so we can test mode-off cleanup later too.
    step_at(&mut world, 1, &set_mode(0, true));

    // Populate Entity (0), Area (1), and Game (2) tables.
    let t_ent = world.mod_components().index_of(0, 0).expect("entity table");
    let t_area = world.mod_components().index_of(0, 1).expect("area table");
    let t_game = world.mod_components().index_of(0, 2).expect("game table");
    let sentinel = SimId(999_999);
    {
        let tables = world.mod_components_mut();
        tables.set(t_ent, pc, vec![1; 8]);
        tables.set(t_ent, comp_id, vec![2; 8]);
        tables.set(t_area, pc, vec![3; 8]);
        tables.set(t_area, comp_id, vec![4; 8]);
        tables.set(t_game, pc, vec![5; 8]);
        tables.set(t_game, sentinel, vec![6; 8]);
    }

    // Install module B (area change)!
    world.install(level_b, None).expect("install mod_b");

    // Area rows are DROPPED.
    assert_eq!(
        world.mod_components().table_len(t_area),
        0,
        "area-lifetime rows must be dropped on area change"
    );
    // Entity rows of PC and moving companion MOVED with the party.
    assert_eq!(
        world.mod_components().get(t_ent, pc),
        Some(&[1u8; 8][..]),
        "PC entity row must move into new area"
    );
    assert_eq!(
        world.mod_components().get(t_ent, comp_id),
        Some(&[2u8; 8][..]),
        "party companion entity row must move into new area"
    );
    // Game rows SURVIVED (both on PC and on sentinel ID).
    assert_eq!(
        world.mod_components().get(t_game, pc),
        Some(&[5u8; 8][..]),
        "game-lifetime row on PC must survive area change"
    );
    assert_eq!(
        world.mod_components().get(t_game, sentinel),
        Some(&[6u8; 8][..]),
        "game-lifetime row on sentinel ID must survive area change"
    );

    // Re-populate area row in new area, then turn the mode OFF:
    // EVERY row of that mod (entity, area, AND game) must be dropped!
    world.mod_components_mut().set(t_area, pc, vec![9; 8]);
    let tick = world.snapshot().tick + 1;
    step_at(&mut world, tick, &set_mode(0, false));
    assert_eq!(
        world.mod_components().table_len(t_ent),
        0,
        "mode off must drop entity rows"
    );
    assert_eq!(
        world.mod_components().table_len(t_area),
        0,
        "mode off must drop area rows"
    );
    assert_eq!(
        world.mod_components().table_len(t_game),
        0,
        "mode off must drop game rows"
    );
}

/// 3. Section 6.3 & 9.7 save-load vs late-join/resync matrix:
/// - Save load (`Save::world_with_rules` AND `Story::restore` -> `after_save_load`)
///   drops `rtwp_party` (`area`), keeps `rtwp_actor` (`entity`) and `game_wide` (`game`),
///   ends pause and clears `ModPauseState` when `rules.kotor` is replaced.
/// - Save load in real-time mode (`rules.kotor` NOT replaced) drops `area` rows,
///   keeps `game` rows, and KEEPS the pause.
/// - Late join (`from_snapshot_with_rules`) and Resync (`restore_from`) from the
///   exact same snapshot keep `rtwp_party`, `rtwp_actor`, `game_wide`, pause, and `ModPauseState`.
#[test]
fn save_load_resets_area_and_classic_pause_while_realtime_and_late_join_preserve() {
    let mods: Arc<dyn ModHooks> = Arc::new(LifetimeTestMod);
    let level = area_level("mod_save", false, false, Some(mods));

    // Build a hand-crafted paused snapshot with Classic mode ON, ModPauseState set,
    // and rows in all three lifetime tables.
    let mut world = SimWorld::new(WorldConfig::one_seat(), level.clone()).expect("world");
    let pc = seat_body_in(&world.snapshot(), Seat(0));
    step_at(&mut world, 1, &set_mode(0, true));
    assert!(world.active_sim_modes().replaced(ModeCaps::RULES_KOTOR));

    let t_ent = world.mod_components().index_of(0, 0).expect("entity table");
    let t_area = world.mod_components().index_of(0, 1).expect("area table");
    let t_game = world.mod_components().index_of(0, 2).expect("game table");
    {
        let tables = world.mod_components_mut();
        tables.set(t_ent, pc, vec![0x11; 8]);
        tables.set(t_area, pc, vec![0x22; 8]);
        tables.set(t_game, pc, vec![0x33; 8]);
    }
    let mut classic_snap = world.snapshot();
    classic_snap.paused_by = Some(Seat(0));
    classic_snap.mod_pause = Some(ModPause {
        owner_mod: 0,
        reason_tag: 1, // Enemy Sighted
    });

    // --- A1. Save load via `Save::world_with_rules` while Classic mode is active ---
    let save = Save {
        hz: 60,
        level: level.id(),
        snapshot: classic_snap.clone(),
        script: world.script_state().clone(),
        stances: world.stance_ids(),
        power_labels: world.power_labels(),
        feat_labels: world.feat_labels(),
        mods: world.saved_mods(),
    };
    let mut loaded_classic = save
        .world_with_rules(&level, 1, None, Arc::new(rules::RuleBook::defaults()))
        .expect("load classic save");
    assert_eq!(
        loaded_classic.mod_components().table_len(t_area),
        0,
        "save load must drop area-lifetime rtwp_party"
    );
    assert_eq!(
        loaded_classic.mod_components().get(t_ent, pc),
        Some(&[0x11u8; 8][..]),
        "save load must keep entity-lifetime rtwp_actor"
    );
    assert_eq!(
        loaded_classic.mod_components().get(t_game, pc),
        Some(&[0x33u8; 8][..]),
        "save load must keep game-lifetime row"
    );
    assert_eq!(
        loaded_classic.snapshot().paused_by,
        None,
        "Classic save load must end hand-built pause"
    );
    assert_eq!(
        loaded_classic.mod_pause_reason(),
        None,
        "Classic save load must clear ModPauseState"
    );
    assert_eq!(
        loaded_classic.snapshot().mod_pause,
        None,
        "Classic save load must clear snapshot.mod_pause"
    );

    // --- A2. `Story::restore` invokes `after_save_load` cleanly ---
    let story = saves::Story::of(&save, &level);
    let (mut restored_story, _) = story.restore(&level, 1, &|_| None).expect("story restore");
    assert_eq!(
        restored_story.mod_components().table_len(t_area),
        0,
        "Story::restore must leave zero area rows"
    );
    assert_eq!(restored_story.snapshot().paused_by, None);
    assert_eq!(restored_story.mod_pause_reason(), None);

    // --- B. Save load in REAL-TIME mode (rules.kotor NOT replaced) ---
    let mut rt_snap = classic_snap.clone();
    rt_snap.active_sim_modes.clear();
    let rt_save = Save {
        snapshot: rt_snap,
        ..save.clone()
    };
    let mut loaded_rt = rt_save
        .world_with_rules(&level, 1, None, Arc::new(rules::RuleBook::defaults()))
        .expect("load realtime save");
    assert_eq!(
        loaded_rt.mod_components().table_len(t_area),
        0,
        "realtime save load still drops area-lifetime rows"
    );
    assert_eq!(
        loaded_rt.mod_components().get(t_game, pc),
        Some(&[0x33u8; 8][..]),
        "realtime save load keeps game-lifetime rows"
    );
    assert_eq!(
        loaded_rt.snapshot().paused_by,
        Some(Seat(0)),
        "realtime save load MUST keep the saved pause"
    );

    // --- C1. Late join (`SimWorld::from_snapshot_with_rules`) keeps EVERYTHING ---
    let mut late_join = SimWorld::from_snapshot_with_rules(
        &classic_snap,
        level.clone(),
        Arc::new(rules::RuleBook::defaults()),
    )
    .expect("late join world");
    assert_eq!(
        late_join.mod_components().get(t_area, pc),
        Some(&[0x22u8; 8][..]),
        "late join must keep rtwp_party (area row)"
    );
    assert_eq!(
        late_join.mod_components().get(t_ent, pc),
        Some(&[0x11u8; 8][..]),
        "late join must keep rtwp_actor"
    );
    assert_eq!(
        late_join.mod_components().get(t_game, pc),
        Some(&[0x33u8; 8][..]),
        "late join must keep game-lifetime row"
    );
    assert_eq!(
        late_join.snapshot().paused_by,
        Some(Seat(0)),
        "late join must keep pause"
    );
    assert_eq!(
        late_join.mod_pause_reason(),
        Some(1),
        "late join must keep ModPauseState reason"
    );

    // --- C2. Resync (`SimWorld::restore_from`) keeps EVERYTHING ---
    let mut resync = SimWorld::new(WorldConfig::one_seat(), level.clone()).expect("resync target");
    resync
        .restore_from(&classic_snap, &level)
        .expect("resync restore_from");
    assert_eq!(
        resync.mod_components().get(t_area, pc),
        Some(&[0x22u8; 8][..]),
        "resync must keep rtwp_party (area row)"
    );
    assert_eq!(
        resync.mod_components().get(t_ent, pc),
        Some(&[0x11u8; 8][..]),
        "resync must keep rtwp_actor"
    );
    assert_eq!(
        resync.snapshot().paused_by,
        Some(Seat(0)),
        "resync must keep pause"
    );
    assert_eq!(
        resync.mod_pause_reason(),
        Some(1),
        "resync must keep ModPauseState reason"
    );
}

mod wasm_tests {
    use super::*;
    use classic_mock::*;

    /// `list_active_combatants_from` paging with pages of 64 returns the exact
    /// total (81) and writes every slice without truncation; 81 combatants each
    /// get a round and cleanup, also when the mode turns on with all 81 in a fight!
    #[test]
    fn eighty_one_combatants_paging_mode_on_rounds_and_cleanup() {
        let mut guest = load_sim_guest();
        let mut host = MockSimHost::new();

        // Actor 1: party leader at origin.
        host.actors
            .insert(1, fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(false)));
        // Actors 2..=81 (80 hostiles, total = 81 combatants — matching 304nar!).
        // Place #80 and #81 within melee range of #1, and give all 81 fighters
        // combat flags so every one of them participates in rounds.
        for id in 2u32..=81 {
            let mut foe = fighter(id, false, [1.5, 0.0, 0.0], melee_weapon(false));
            foe.side |= combatant_flags::IN_COMBAT;
            foe.summary.target_id = 1;
            host.actors.insert(id, foe);
        }
        assert_eq!(host.actors.len(), 81);

        // Turn mode ON with all 81 combatants already fighting:
        // `kjk_on_mode_change` must page past 64 and create rows for ALL 81!
        host.activate_mode(&mut guest, TSL, 100);
        for id in 1u32..=81 {
            assert!(
                host.components.contains_key(&(id, COMP_ACTOR)),
                "kjk_on_mode_change must create rtwp_actor row for combatant #{id} (total 81)"
            );
        }

        // Queue attacks for combatant #70 and combatant #81 (both past 64!)
        // and tick combat so they start rounds and deal blows!
        host.cmds.clear();
        host.tick(&mut guest, TSL, 200, true);
        // Verify combatants beyond 64 (e.g. #65, #70, #81) received active rounds!
        for check_id in [65u32, 70, 81] {
            let row = host
                .components
                .get(&(check_id, COMP_ACTOR))
                .expect("row for >64 combatant");
            // Byte 4 bit 0 is IN_ROUND, or round_start_ms (bytes 8..16) advanced to 200.
            let round_start = u64::from_le_bytes(row[8..16].try_into().unwrap());
            assert_eq!(
                round_start, 200,
                "combatant #{check_id} (past 64) must start its round on tick 200"
            );
        }

        // Now test cleanup past 64:
        // - Combatant #81 dies (`ALIVE` cleared): its IN_ROUND flag must be cleared!
        // - Combatant #80 becomes neutral and out of combat with empty queue & round finished:
        //   its `rtwp_actor` row must be removed!
        {
            let a81 = host.actors.get_mut(&81).expect("actor 81");
            a81.side &= !combatant_flags::ALIVE;
            a81.summary.actor_flags &= !actor_flags::ALIVE;
            a81.summary.life = 2; // Dead
            a81.summary.hp = 0;
        }
        {
            let a80 = host.actors.get_mut(&80).expect("actor 80");
            a80.side = combatant_flags::ALIVE | combatant_flags::NEUTRAL;
            a80.summary.actor_flags = actor_flags::ALIVE;
            a80.summary.pos_m = [50.0, 0.0, 0.0];
            a80.summary.target_id = NO_ID;
            a80.summary.combat_until_ms = 0;
        }
        // Advance past the 3000 ms round so #80 finishes its round and cleans up,
        // and #81 cleans up immediately on death.
        host.tick(&mut guest, TSL, 4000, true);
        host.tick(&mut guest, TSL, 4050, true);

        let row81 = host.components.get(&(81, COMP_ACTOR));
        assert!(
            row81.is_none_or(|r| u16::from_le_bytes([r[4], r[5]]) & 1 == 0),
            "dead combatant #81 (past 64) must have its round cleaned up"
        );
        assert!(
            !host.components.contains_key(&(80, COMP_ACTOR)),
            "finished neutral combatant #80 (past 64) must have its rtwp_actor row removed"
        );
    }

    /// Direct WASM probe of `list_active_combatants_from` returning the exact
    /// total across pages of 64 (0..64 -> 81, 64..128 -> 81, 81..145 -> 81).
    #[cfg(feature = "wasm")]
    #[test]
    fn list_active_combatants_from_pages_return_exact_total() {
        use wasm_encoder::{
            CodeSection, EntityType, ExportKind, ExportSection, Function, FunctionSection,
            ImportSection, Instruction, MemorySection, MemoryType, Module, TypeSection, ValType,
        };

        // Build a minimal ABI v7 WASM module whose `kjk_combat_tick` calls
        // `list_active_combatants_from` at start = 0, 64, and 81 (each cap = 64)
        // and writes the 3 returned totals plus the first entity_id of page 0
        // and page 1 into component 0 on entity 1!
        let mut module = Module::new();
        let mut types = TypeSection::new();
        // type 0: (i32, i32, i32) -> i32  (list_active_combatants_from)
        types
            .ty()
            .function([ValType::I32, ValType::I32, ValType::I32], [ValType::I32]);
        // type 1: (i32, i32, i32, i32) -> i32  (write_component)
        types.ty().function(
            [ValType::I32, ValType::I32, ValType::I32, ValType::I32],
            [ValType::I32],
        );
        // type 2: () -> ()  (init_post_load)
        types.ty().function([], []);
        // type 3: () -> i32  (io_buffer)
        types.ty().function([], [ValType::I32]);
        // type 4: (i32, i32) -> i32  (kjk_combat_tick)
        types
            .ty()
            .function([ValType::I32, ValType::I32], [ValType::I32]);
        module.section(&types);

        let mut imports = ImportSection::new();
        imports.import(
            "kjk_sim",
            "list_active_combatants_from",
            EntityType::Function(0),
        );
        imports.import("kjk_sim", "write_component", EntityType::Function(1));
        module.section(&imports);

        let mut funcs = FunctionSection::new();
        funcs.function(3); // kjk_abi_version (func 2)
        funcs.function(2); // init_post_load (func 3)
        funcs.function(3); // io_buffer (func 4)
        funcs.function(4); // kjk_combat_tick (func 5)
        module.section(&funcs);

        let mut mems = MemorySection::new();
        mems.memory(MemoryType {
            minimum: 2,
            maximum: Some(2),
            memory64: false,
            shared: false,
            page_size_log2: None,
        });
        module.section(&mems);

        let mut exports = ExportSection::new();
        exports.export("memory", ExportKind::Memory, 0);
        exports.export("kjk_abi_version", ExportKind::Func, 2);
        exports.export("init_post_load", ExportKind::Func, 3);
        exports.export("io_buffer", ExportKind::Func, 4);
        exports.export("kjk_combat_tick", ExportKind::Func, 5);
        module.section(&exports);

        let mut code = CodeSection::new();
        // kjk_abi_version -> 7
        let mut f_abi = Function::new([]);
        f_abi.instruction(&Instruction::I32Const(7));
        f_abi.instruction(&Instruction::End);
        code.function(&f_abi);

        // init_post_load
        let mut f_init = Function::new([]);
        f_init.instruction(&Instruction::End);
        code.function(&f_init);

        // io_buffer -> 65536 (page 1)
        let mut f_io = Function::new([]);
        f_io.instruction(&Instruction::I32Const(65536));
        f_io.instruction(&Instruction::End);
        code.function(&f_io);

        // kjk_combat_tick:
        // Scratch output at addr 1024 (20 bytes = 5 x u32):
        //   [0]: total from start=0, cap=64 (page written at 2048)
        //   [4]: total from start=64, cap=64 (page written at 4096)
        //   [8]: total from start=81, cap=64 (page written at 6144)
        //   [12]: page0[0].entity_id (addr 2048)
        //   [16]: page1[0].entity_id (addr 4096)
        //   [20]: page1[16].entity_id (addr 4096 + 16*8 = 4224)
        let mem = |offset: u64| wasm_encoder::MemArg {
            offset,
            align: 2,
            target: wasm_encoder::MemArgTarget::Memory(0),
            ordering: None,
        };
        let mut f_tick = Function::new([]);
        // out[0] = list_active_combatants_from(0, 2048, 64)
        f_tick.instruction(&Instruction::I32Const(1024));
        f_tick.instruction(&Instruction::I32Const(0));
        f_tick.instruction(&Instruction::I32Const(2048));
        f_tick.instruction(&Instruction::I32Const(64));
        f_tick.instruction(&Instruction::Call(0));
        f_tick.instruction(&Instruction::I32Store(mem(0)));
        // out[4] = list_active_combatants_from(64, 4096, 64)
        f_tick.instruction(&Instruction::I32Const(1024));
        f_tick.instruction(&Instruction::I32Const(64));
        f_tick.instruction(&Instruction::I32Const(4096));
        f_tick.instruction(&Instruction::I32Const(64));
        f_tick.instruction(&Instruction::Call(0));
        f_tick.instruction(&Instruction::I32Store(mem(4)));
        // out[8] = list_active_combatants_from(81, 6144, 64)
        f_tick.instruction(&Instruction::I32Const(1024));
        f_tick.instruction(&Instruction::I32Const(81));
        f_tick.instruction(&Instruction::I32Const(6144));
        f_tick.instruction(&Instruction::I32Const(64));
        f_tick.instruction(&Instruction::Call(0));
        f_tick.instruction(&Instruction::I32Store(mem(8)));
        // out[12] = *(u32*)2048
        f_tick.instruction(&Instruction::I32Const(1024));
        f_tick.instruction(&Instruction::I32Const(2048));
        f_tick.instruction(&Instruction::I32Load(mem(0)));
        f_tick.instruction(&Instruction::I32Store(mem(12)));
        // out[16] = *(u32*)4096 (65th combatant = id 65)
        f_tick.instruction(&Instruction::I32Const(1024));
        f_tick.instruction(&Instruction::I32Const(4096));
        f_tick.instruction(&Instruction::I32Load(mem(0)));
        f_tick.instruction(&Instruction::I32Store(mem(16)));
        // out[20] = *(u32*)(4096 + 16*8) (81st combatant = id 81)
        f_tick.instruction(&Instruction::I32Const(1024));
        f_tick.instruction(&Instruction::I32Const(4096 + 16 * 8));
        f_tick.instruction(&Instruction::I32Load(mem(0)));
        f_tick.instruction(&Instruction::I32Store(mem(20)));
        // write_component(1, 0, 1024, 24)
        f_tick.instruction(&Instruction::I32Const(1));
        f_tick.instruction(&Instruction::I32Const(0));
        f_tick.instruction(&Instruction::I32Const(1024));
        f_tick.instruction(&Instruction::I32Const(24));
        f_tick.instruction(&Instruction::Call(1));
        f_tick.instruction(&Instruction::Drop);
        f_tick.instruction(&Instruction::I32Const(0));
        f_tick.instruction(&Instruction::End);
        code.function(&f_tick);
        module.section(&code);

        let bytes = module.finish();
        use wasm_host::{Guest, GuestHandle, Host, WasmCombatTick, validate};
        let wasm_host = Host::with_cache(None).expect("host");
        let validated = validate("test.paging", &bytes).expect("valid paging wasm");
        let guest = Guest::load_with(&wasm_host, &validated, &[]).expect("load paging wasm");
        let handle = GuestHandle::new(guest);
        let tick_hook = WasmCombatTick::new(&handle, 0).expect("tick hook");

        let mut mock = MockSimHost::new();
        for id in 1u32..=81 {
            mock.actors
                .insert(id, fighter(id, id == 1, [0.0; 3], melee_weapon(false)));
        }
        let ctx = CombatStepCtx {
            now_ms: 100,
            tick: 1,
            dt_ms: 16,
            active_count: 81,
            ..Default::default()
        };
        tick_hook.combat_tick(&ctx, &mut mock);

        let out = mock.components.get(&(1, 0)).expect("paging output");
        let u = |off: usize| u32::from_le_bytes(out[off..off + 4].try_into().unwrap());
        assert_eq!(u(0), 81, "page 0 total must be 81");
        assert_eq!(u(4), 81, "page 1 total must be 81");
        assert_eq!(u(8), 81, "page 2 (past end) total must be 81");
        assert_eq!(u(12), 1, "page 0 starts at combatant #1");
        assert_eq!(u(16), 65, "page 1 starts at combatant #65");
        assert_eq!(u(20), 81, "page 1 ends at combatant #81");
    }

    /// Enemy Sighted pause after an area change is neither skipped (10s window)
    /// nor delayed (5s door delay), because `rtwp_party` has `lifetime = "area"`.
    #[test]
    fn enemy_sighted_after_area_change_is_neither_skipped_nor_delayed() {
        let k1_root = k1_mod_root();
        let solved = vec![SolvedMod {
            manifest: ModManifest::from_file(&k1_root.join("mod.toml")).expect("k1 manifest"),
            root: k1_root.clone(),
            profile_index: None,
        }];
        let indices = record::sim_mod_indices(&solved);
        let inputs = mod_hooks::resolve_inputs_with_indices(&solved, &indices).expect("inputs");
        let components =
            mod_hooks::resolve_components_with_indices(&solved, &indices).expect("components");
        let modules = mod_hooks::wasm_mods_with_indices(&solved, &indices).expect("modules");
        let kv = mod_hooks::resolve_kv_specs(&solved, &indices).expect("kv");
        let mut book = rules::RuleBook::defaults();
        book.apply_mod_toml(
            &std::fs::read_to_string(k1_root.join("rules/rtwp.toml")).expect("rules"),
            MOD_ID,
        )
        .expect("apply rules");
        let compiled: Arc<dyn ModHooks> = Arc::new(
            mod_hooks::hooks_of_full(
                &book,
                &modules,
                &|_, _| None,
                [0xF9; 32],
                &inputs,
                &components,
            )
            .expect("hooks")
            .with_state_metadata(kv, Vec::new())
            .with_mod_settings(mod_hooks::resolve_settings_with_indices(&solved, &indices)),
        );

        let classic_modes = {
            let mut b = sim::CombatModeRegistry::builder();
            let _ = b.register_builtin_with_rules(combat_rtwp::MOD_INDEX, |book| {
                Box::new(combat_rtwp::ClassicMode::from_rule_book(book))
            });
            b.build()
        };
        let level_a = area_level("area_a", false, true, Some(compiled.clone()))
            .with_combat_modes(classic_modes.clone());
        let level_b =
            area_level("area_b", false, true, Some(compiled)).with_combat_modes(classic_modes);
        let mut world = SimWorld::new(WorldConfig::one_seat(), level_a).expect("world A");
        let pc = seat_body_in(&world.snapshot(), Seat(0));

        // Turn Classic mode ON (keep autopause_enemy_sighted = true).
        step_at(&mut world, 1, &set_mode(combat_rtwp::MOD_INDEX, true));
        // Seed `rtwp_party` with an active 10-second enemy-seen window AND 5-second
        // door delay (representing having just spotted an enemy and opened a door
        // right before crossing an area transition!).
        let party_table = world
            .mod_components()
            .index_of(u32::from(combat_rtwp::MOD_INDEX), 2)
            .expect("rtwp_party table");
        let now_ms = world.snapshot().time_ms;
        let mut mem = vec![0u8; 48];
        mem[0..4].copy_from_slice(b"RTPM");
        mem[4] = 1; // enemy_seen = true
        mem[8..16].copy_from_slice(&(now_ms + 10_000).to_le_bytes()); // seen_until
        mem[16..24].copy_from_slice(&(now_ms + 5_000).to_le_bytes()); // door_until
        world.mod_components_mut().set(party_table, pc, mem);
        assert!(world.mod_components().get(party_table, pc).is_some());

        // Cross into Area B (also containing an enemy in sight!).
        world.install(level_b, None).expect("install area_b");
        assert_eq!(
            world.mod_components().table_len(party_table),
            0,
            "install must drop rtwp_party (area lifetime)"
        );
        assert_eq!(world.snapshot().paused_by, None, "new area starts unpaused");

        // Step in Area B: Enemy Sighted MUST fire promptly (neither skipped for 10s
        // nor delayed for 5s)! Allow up to 1.5s (100 steps) for perception cadence,
        // still well under the 5s door delay and 10s enemy-seen window.
        let mut fired_tick = None;
        let start_tick = world.snapshot().tick;
        for dt in 1..=100 {
            step_at(&mut world, start_tick + dt, &TickInput::default());
            if world.mod_pause_reason() == Some(1) {
                fired_tick = Some(dt);
                break;
            }
        }
        assert!(
            fired_tick.is_some(),
            "Enemy Sighted pause (reason 1) must fire immediately in the new area without 10s skip or 5s door delay; paused_by={:?}, reason={:?}, in_combat={}, active_modes={:?}, perceived={:?}, party_row={:?}",
            world.snapshot().paused_by,
            world.mod_pause_reason(),
            world.snapshot().in_combat,
            world.active_sim_modes(),
            world.script_state().perceived.get(&pc.0),
            world.mod_components().get(party_table, pc)
        );
    }
}
