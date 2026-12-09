//! PR 5.6: Full KOTOR 1 & KOTOR 2 (TSL) RTwP Rules Parity, Feats, Forms,
//! BBD/Reflection, Sneak Attack, All 7 Autopause Triggers, K1+TSL Support,
//! Real Icons, Detailed Combat Log & Gamepad Controls.
//!
//! Exercises the real compiled `kotor_classic_rtwp.wasm` and
//! `kotor_classic_rtwp_view.wasm` modules via both a deterministic `SimV7Host`
//! harness (exact table-driven d20/feat/form/BBD/sneak/APR/autopause checks)
//! and live `SimWorld` / `ViewGuest` integration tests.

#![cfg(all(feature = "wasm", feature = "script-mods"))]

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use mod_abi::NO_ID;
use mod_abi::sim_v7::{
    CombatSheetView, CombatStepCtx, CombatantEntry, ConsumableEntry, ModeChangeCtx,
    RoundAnimResult, ScriptQueueHead, SimActorSummary, WeaponView, actor_flags, blow_flags,
    cc_flags, combat_ctx_flags, combat_log_category, combatant_flags, exchange_flags,
    feedback_kind, relation, sheet_flags, temp_mod_flags, weapon_flags, weapon_flags_ext,
};
use mod_abi::view::{
    ViewEntity, ViewFrameInfo, ViewInputState, ViewScreenPoint, ViewUiEvent, WorldPickResult,
    cursor_icon, entity_flags, frame_flags, pick_flags, pick_kind, pick_object_kind, pointer_flags,
    screen_flags, ui_event_kind,
};
use record::pkg::{Compression, KjkmArchive, ModSource};
use record::{ModManifest, SolvedMod};
use session::combat_mode::format_mod_combat_log;
use session::mod_hooks;
use sim::action::Action;
use sim::hooks::{
    ActionCtx, CombatTickHook, EffectCmds, ModAction, ModCombatLogEntry, ModHooks, ModeChangeHook,
    SimSettingValue, SimV7Host, ValidatedSimCmd,
};
use sim::{Level, Seat, SimId, SimWorld, Snapshot, StepReason, TickInput, TickRate, step};
use vfs::Game;
use wasm_host::{
    CompiledView, Guest, GuestHandle, Host, ViewBusValue, ViewFrameInput, ViewFrameOutput,
    ViewGuest, ViewGuestConfig, ViewStepResult, WasmCombatTick, WasmModAction, WasmModeChange,
    validate, validate_view,
};

const MOD_ID: &str = "kjk.kotor.classic_rtwp";
const SIM_MODULE: &str = "kotor_classic_rtwp.wasm";
const VIEW_MODULE: &str = "kotor_classic_rtwp_view.wasm";

const K1: u8 = 0;
const TSL: u8 = 1;

const COMP_ACTOR: u16 = 0;
const TAG_QUEUE_PUSH: u16 = 1;
const TAG_USE_POWER: u16 = 9;
const TAG_USE_FEAT: u16 = 10;
const TAG_MINE_SIGHTED: u16 = 11;

const MOD_FILES: [&str; 6] = [
    "mod.toml",
    "rules/rtwp.toml",
    "text/strings.toml",
    "ui/mipc28x6.toml",
    "ui/tokens.json",
    "scripts/rtwp_events.rhai",
];

struct BuiltArtifacts {
    sim_wasm: PathBuf,
    view_wasm: PathBuf,
    tsl_root: PathBuf,
    k1_root: PathBuf,
}

fn built() -> Option<&'static BuiltArtifacts> {
    static BUILT: OnceLock<Option<BuiltArtifacts>> = OnceLock::new();
    BUILT
        .get_or_init(|| {
            let ws = approved_tests::workspace();
            let tsl_src = ws.join("mods/kotor-classic-rtwp");
            let k1_src = ws.join("mods/kotor-classic-rtwp-k1");
            let scratch = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("classic-rtwp-56");
            let target = scratch.join("target");
            let modules = approved_tests::build_wasm(&tsl_src.join("wasm"), &target)?;
            approved_tests::build_wasm(&tsl_src.join("view_wasm"), &target)?;

            let copy_pkg = |src: &Path, dst: &Path| {
                for file in MOD_FILES {
                    let from = src.join(file);
                    let to = dst.join(file);
                    std::fs::create_dir_all(to.parent().expect("parent")).expect("mkdir");
                    std::fs::copy(&from, &to).unwrap_or_else(|e| panic!("{}: {e}", from.display()));
                }
                for m in [SIM_MODULE, VIEW_MODULE] {
                    std::fs::copy(modules.join(m), dst.join(m)).expect("copy wasm");
                }
            };
            let tsl_root = scratch.join("tsl");
            let k1_root = scratch.join("k1");
            copy_pkg(&tsl_src, &tsl_root);
            copy_pkg(&k1_src, &k1_root);
            Some(BuiltArtifacts {
                sim_wasm: modules.join(SIM_MODULE),
                view_wasm: modules.join(VIEW_MODULE),
                tsl_root,
                k1_root,
            })
        })
        .as_ref()
}

struct SimGuest {
    action: WasmModAction,
    tick: WasmCombatTick,
    mode: WasmModeChange,
}

fn load_sim_guest(art: &BuiltArtifacts) -> SimGuest {
    let bytes = std::fs::read(&art.sim_wasm).expect("read sim wasm");
    let host = Host::with_cache(None).expect("wasm host");
    let validated = validate(MOD_ID, &bytes).expect("validate sim wasm");
    let guest = Guest::load_with(
        &host,
        &validated,
        &[3000.0, 1500.0, 8000.0, 20.0, 5.0, 6.0, 999.0],
    )
    .expect("load sim guest");
    let handle = GuestHandle::new(guest);
    SimGuest {
        action: WasmModAction::new(&handle).expect("action hook"),
        tick: WasmCombatTick::new(&handle, 0).expect("combat tick hook"),
        mode: WasmModeChange::new(&handle, 0).expect("mode change hook"),
    }
}

fn load_view_guest(art: &BuiltArtifacts) -> ViewGuest {
    let bytes = std::fs::read(&art.view_wasm).expect("read view wasm");
    let host = Host::with_cache(None).expect("wasm host");
    let validated = validate_view(MOD_ID, &bytes).expect("validate view wasm");
    let compiled = CompiledView::compile(&host, &validated).expect("compile view wasm");
    ViewGuest::new(
        compiled,
        ViewGuestConfig {
            mod_id: MOD_ID.into(),
            components: vec![format!("{MOD_ID}:rtwp_hud_sync")],
            targets: vec![MOD_ID.into()],
            notices: vec![MOD_ID.into()],
            ..ViewGuestConfig::default()
        },
    )
    .expect("instantiate view guest")
}

#[derive(Clone)]
struct MockActor {
    side: u16,
    summary: SimActorSummary,
    sheet: CombatSheetView,
    feats: BTreeSet<u16>,
    powers: BTreeSet<u16>,
}

/// Defines one method of [`MockSimHost`] for each kind of command: the
/// commands of that kind that the module sent, in order.
macro_rules! sent_cmds {
    ($($name:ident: $variant:ident => $ty:ty;)*) => {
        $(
            fn $name(&self) -> Vec<$ty> {
                self.cmds
                    .iter()
                    .filter_map(|c| match *c {
                        ValidatedSimCmd::$variant(x) => Some(x),
                        _ => None,
                    })
                    .collect()
            }
        )*
    };
}

struct MockSimHost {
    actors: BTreeMap<u32, MockActor>,
    components: BTreeMap<(u32, u16), Vec<u8>>,
    settings: BTreeMap<String, SimSettingValue>,
    rng_queue: VecDeque<u32>,
    fallback_rng: u32,
    cmds: Vec<ValidatedSimCmd>,
    los: bool,
    paused: bool,
    hit_ms: u16,
}

impl MockSimHost {
    fn new() -> Self {
        let mut settings = BTreeMap::new();
        settings.insert(
            "autopause_enemy_sighted".into(),
            SimSettingValue::Bool(false),
        );
        settings.insert("autopause_party_down".into(), SimSettingValue::Bool(false));
        settings.insert("autopause_round_end".into(), SimSettingValue::Bool(false));
        settings.insert("autopause_mine_sighted".into(), SimSettingValue::Bool(true));
        settings.insert(
            "autopause_target_defeated".into(),
            SimSettingValue::Bool(false),
        );
        settings.insert(
            "autopause_weapon_ineffective".into(),
            SimSettingValue::Bool(false),
        );
        settings.insert(
            "autopause_party_injured".into(),
            SimSettingValue::Bool(false),
        );
        settings.insert("auto_requeue".into(), SimSettingValue::Bool(false));
        settings.insert("combat_log".into(), SimSettingValue::String("full".into()));
        settings.insert("free_item_per_round".into(), SimSettingValue::Bool(true));
        settings.insert(
            "crit_stun_dc_base".into(),
            SimSettingValue::String("0".into()),
        );
        Self {
            actors: BTreeMap::new(),
            components: BTreeMap::new(),
            settings,
            rng_queue: VecDeque::new(),
            fallback_rng: 10,
            cmds: Vec::new(),
            los: true,
            paused: false,
            hit_ms: 100,
        }
    }

    fn set_rolls(&mut self, d20_or_die_raw: &[u32]) {
        self.rng_queue.clear();
        self.rng_queue.extend(d20_or_die_raw.iter().copied());
    }

    fn activate_mode(&mut self, guest: &mut SimGuest, game: u8, now_ms: u64) {
        let ctx = ModeChangeCtx {
            now_ms,
            tick: 1,
            mod_index: 0,
            is_active: 1,
            game,
            flags: 0,
        };
        guest.mode.on_mode_change(&ctx, true, self);
        self.cmds.clear();
    }

    fn action(&mut self, guest: &mut SimGuest, actor: u32, target: u32, tag: u16, payload: &[u8]) {
        let ctx = ActionCtx {
            now_ms: 1000,
            actor,
            target,
            inputs: 0,
            tag,
            payload_len: payload.len() as u16,
            reserved: 0,
        };
        let mut out = EffectCmds::default();
        let mut comp_writes = Vec::new();
        guest
            .action
            .on_action_v7(&ctx, payload, &[], &mut out, &mut comp_writes, self);
    }

    fn tick(&mut self, guest: &mut SimGuest, game: u8, now_ms: u64, in_combat: bool) {
        let ctx = CombatStepCtx {
            now_ms,
            tick: now_ms / 8,
            dt_ms: 8,
            flags: if in_combat {
                combat_ctx_flags::IN_COMBAT
            } else {
                0
            },
            active_count: self.actors.len() as u16,
            game,
            difficulty: 1,
            friendly_fire: 0,
            pad: 0,
            party_damage_pct: 100,
            enemy_damage_pct: 100,
            pad2: 0,
            reserved: 0,
        };
        guest.tick.combat_tick(&ctx, self);
    }

    sent_cmds! {
        blows: DealCombatBlow => mod_abi::sim_v7::SimCmdDealCombatBlow;
        logs: EmitCombatLog => mod_abi::sim_v7::SimCmdEmitCombatLog;
        temp_mods: ApplyTempRoundMod => mod_abi::sim_v7::SimCmdApplyTempRoundMod;
        pauses: RequestPause => mod_abi::sim_v7::SimCmdRequestPause;
        exchanges: PlayCombatExchange => mod_abi::sim_v7::SimCmdPlayCombatExchange;
        feedbacks: EmitFloatingFeedback => mod_abi::sim_v7::SimCmdEmitFloatingFeedback;
    }
}

impl SimV7Host for MockSimHost {
    fn is_paused(&self) -> bool {
        self.paused
    }

    fn list_active_combatants(&self, out: &mut Vec<CombatantEntry>) {
        out.clear();
        for (&id, a) in &self.actors {
            out.push(CombatantEntry {
                entity_id: id,
                side_flags: a.side,
                faction: a.summary.faction,
                pad: 0,
            });
        }
    }

    fn read_actor_summary(&self, id: u32) -> Option<SimActorSummary> {
        self.actors.get(&id).map(|a| a.summary)
    }

    fn read_combat_sheet(&self, id: u32) -> Option<CombatSheetView> {
        self.actors.get(&id).map(|a| a.sheet)
    }

    fn has_feat(&self, id: u32, row: u16) -> Option<bool> {
        self.actors.get(&id).map(|a| a.feats.contains(&row))
    }

    fn has_power(&self, id: u32, row: u16) -> Option<bool> {
        self.actors.get(&id).map(|a| a.powers.contains(&row))
    }

    fn query_inventory_consumables(&self, _: u32, _: u8, _: &mut Vec<ConsumableEntry>) {}

    fn check_relation(&self, a: u32, b: u32) -> Option<i32> {
        if a == b {
            return Some(relation::ITSELF);
        }
        let sa = self.actors.get(&a)?.side;
        let sb = self.actors.get(&b)?.side;
        let a_party = sa & combatant_flags::PARTY != 0;
        let b_party = sb & combatant_flags::PARTY != 0;
        if a_party == b_party {
            Some(relation::PARTY)
        } else {
            Some(relation::HOSTILE)
        }
    }

    fn has_los(&self, _: u32, _: u32) -> Option<bool> {
        Some(self.los)
    }

    fn distance_m(&self, a: u32, b: u32) -> Option<f32> {
        let pa = self.actors.get(&a)?.summary.pos_m;
        let pb = self.actors.get(&b)?.summary.pos_m;
        let dx = pa[0] - pb[0];
        let dy = pa[1] - pb[1];
        let dz = pa[2] - pb[2];
        Some((dx * dx + dy * dy + dz * dz).sqrt())
    }

    fn query_round_anim(&self, _: u32, _: u32, _: u16, _: u8, _: u8) -> Option<RoundAnimResult> {
        Some(RoundAnimResult {
            swing_row: 10,
            answer_row: 20,
            hit_ms: self.hit_ms,
            ..Default::default()
        })
    }

    fn read_script_queue_head(&self, _: u32) -> Option<ScriptQueueHead> {
        None
    }

    fn read_component(&self, _: u32, entity: u32, comp: u16) -> Result<Option<Vec<u8>>, i32> {
        Ok(self.components.get(&(entity, comp)).cloned())
    }

    fn write_component(
        &mut self,
        _: u32,
        entity: u32,
        comp: u16,
        bytes: Option<&[u8]>,
    ) -> Result<(), i32> {
        match bytes {
            Some(data) => {
                self.components.insert((entity, comp), data.to_vec());
            }
            None => {
                self.components.remove(&(entity, comp));
            }
        }
        Ok(())
    }

    fn rng_next_u32(&mut self, _: u32) -> u32 {
        self.rng_queue.pop_front().unwrap_or(self.fallback_rng)
    }

    fn read_mod_setting(&self, _: u32, key: &str) -> Option<SimSettingValue> {
        self.settings.get(key).cloned()
    }

    fn emit_sim_cmd(&mut self, _: u32, cmd: ValidatedSimCmd) -> Result<(), i32> {
        self.cmds.push(cmd);
        Ok(())
    }
}

fn melee_weapon(lightsaber: bool) -> WeaponView {
    WeaponView {
        damage_types: 1 << 0,
        range_m: 2.0,
        dice: 1,
        die: 1, // Fixed roll = 1 so damage assertions are exact!
        crit_threat: 2,
        crit_mult: 2,
        delivery: if lightsaber { 4 } else { 3 },
        weapon_flags: weapon_flags::PRESENT | weapon_flags::ONE_HANDED | weapon_flags::PROFICIENT,
        weapon_flags_ext: if lightsaber {
            weapon_flags_ext::LIGHTSABER
        } else {
            0
        },
        ..Default::default()
    }
}

fn blaster_weapon() -> WeaponView {
    WeaponView {
        damage_types: 1 << 3,
        range_m: 20.0,
        dice: 1,
        die: 1,
        crit_threat: 1,
        crit_mult: 2,
        delivery: 5,
        weapon_flags: weapon_flags::PRESENT | weapon_flags::ONE_HANDED | weapon_flags::PROFICIENT,
        weapon_flags_ext: weapon_flags_ext::RANGED,
        ..Default::default()
    }
}

fn fighter(id: u32, party: bool, pos_m: [f32; 3], main_weapon: WeaponView) -> MockActor {
    let ranged = main_weapon.weapon_flags_ext & weapon_flags_ext::RANGED != 0;
    let side = combatant_flags::ALIVE
        | if party {
            combatant_flags::PARTY | combatant_flags::PLAYER_CONTROLLED
        } else {
            combatant_flags::HOSTILE
        };
    let mut sheet = CombatSheetView {
        abilities: [10; 6],
        ability_mods: [0; 6],
        saves: [0; 3],
        defense: 10,
        bab: 10,
        level_total: 10,
        ..Default::default()
    };
    sheet.weapons[0] = main_weapon;
    MockActor {
        side,
        summary: SimActorSummary {
            pos_m,
            entity_id: id,
            hp: 10000,
            max_hp: 10000,
            fp: 5000,
            max_fp: 5000,
            actor_flags: actor_flags::ALIVE
                | if party {
                    actor_flags::IN_PARTY
                } else {
                    actor_flags::HOSTILE_TO_PARTY
                },
            main_range_m: if ranged { 20.0 } else { 2.0 },
            main_delivery: main_weapon.delivery,
            combat_until_ms: 99_999,
            ..Default::default()
        },
        sheet,
        feats: BTreeSet::new(),
        powers: BTreeSet::new(),
    }
}

fn feat_payload(row: u16, target: u32) -> Vec<u8> {
    let mut p = Vec::with_capacity(6);
    p.extend_from_slice(&row.to_le_bytes());
    p.extend_from_slice(&target.to_le_bytes());
    p
}

fn attack_payload(target: u32) -> Vec<u8> {
    let mut p = vec![0u8; 20];
    p[0] = 1;
    p[4..8].copy_from_slice(&target.to_le_bytes());
    p
}

fn power_payload(row: u16, target: u32) -> Vec<u8> {
    let mut p = vec![0u8; 18];
    p[0..2].copy_from_slice(&row.to_le_bytes());
    p[2..6].copy_from_slice(&target.to_le_bytes());
    p
}

/// Runs a single attack/feat round for actor `1` against actor `2` and delivers
/// all scheduled blows across the 1500 ms swing window.
fn run_one_round(
    guest: &mut SimGuest,
    host: &mut MockSimHost,
    game: u8,
    feat_row: Option<u16>,
    now_ms: u64,
) {
    host.activate_mode(guest, game, now_ms);
    match feat_row {
        Some(row) => host.action(guest, 1, 2, TAG_USE_FEAT, &feat_payload(row, 2)),
        None => host.action(guest, 1, 2, TAG_QUEUE_PUSH, &attack_payload(2)),
    }
    host.cmds.clear();
    // Tick 1: starts round and rolls all attacks.
    host.tick(guest, game, now_ms, true);
    // Tick 2: advances past 1500 ms so every blow lands.
    host.tick(guest, game, now_ms + 1600, true);
}

// ============================================================================
// Pillar 1: Full K1 & TSL Active & Passive Feats
// ============================================================================

#[test]
fn k1_vs_tsl_power_attack_and_blast_table() {
    let Some(art) = built() else { return };
    let mut guest = load_sim_guest(art);

    // Normal hit (d20 = 10 -> raw 9) checking exact K1 (+5/+8/+10) vs TSL (+3/+7/+12)
    // and -3 attack penalty, 0 defense penalty.
    let cases = [
        (K1, false, 28u16, 5), // Power Attack I
        (K1, false, 17, 8),    // Improved Power Attack
        (K1, false, 83, 10),   // Master Power Attack
        (K1, true, 29, 5),     // Power Blast I
        (K1, true, 18, 8),     // Improved Power Blast
        (K1, true, 82, 10),    // Master Power Blast
        (TSL, false, 28, 3),   // TSL Power Attack I
        (TSL, false, 17, 7),   // TSL Improved Power Attack
        (TSL, false, 83, 12),  // TSL Master Power Attack
        (TSL, true, 29, 3),    // TSL Power Blast I
        (TSL, true, 18, 7),    // TSL Improved Power Blast
        (TSL, true, 82, 12),   // TSL Master Power Blast
    ];
    for (game, ranged, feat_row, expected_bonus_dmg) in cases {
        let mut host = MockSimHost::new();
        let mut att = fighter(
            1,
            true,
            [0.0, 0.0, 0.0],
            if ranged {
                blaster_weapon()
            } else {
                melee_weapon(false)
            },
        );
        att.feats.insert(feat_row);
        // Place ranged target at 15 m so close-proximity bonus does not fire.
        let def = fighter(
            2,
            false,
            [if ranged { 15.0 } else { 1.0 }, 0.0, 0.0],
            melee_weapon(false),
        );
        host.actors.insert(1, att);
        host.actors.insert(2, def);
        // d20 = 10 (raw 9) -> normal hit; weapon die = 1d1 -> base 1 + feat bonus.
        host.set_rolls(&[9, 0, 0, 0]);
        run_one_round(&mut guest, &mut host, game, Some(feat_row), 1000);

        let blows = host.blows();
        assert_eq!(blows.len(), 1, "game={game} feat={feat_row}");
        assert_eq!(
            blows[0].roll_bonus, 7,
            "BAB 10 - 3 Power Attack/Blast penalty = +7 (game={game} feat={feat_row})"
        );
        assert_eq!(
            blows[0].damage,
            1 + expected_bonus_dmg,
            "game={game} feat={feat_row}"
        );
        assert!(
            host.temp_mods().iter().all(|m| m.ac_delta == 0),
            "Power Attack/Blast has 0 defense penalty"
        );
    }

    // Critical hit: K1 stays 2x with NO knockback; TSL gets +1x (= 3x) AND
    // Knockback Fortitude save DC = level + 2*STR (Power Attack) or level + 2*DEX (Power Blast).
    for (game, ranged, feat_row) in [(K1, false, 83u16), (TSL, false, 83), (TSL, true, 82)] {
        let mut host = MockSimHost::new();
        let mut att = fighter(
            1,
            true,
            [0.0, 0.0, 0.0],
            if ranged {
                blaster_weapon()
            } else {
                melee_weapon(false)
            },
        );
        att.sheet.level_total = 12;
        att.sheet.ability_mods[0] = 4; // STR +4 (for Power Attack: DC = 12 + 8 = 20)
        att.sheet.ability_mods[1] = 3; // DEX +3 (for Power Blast: DC = 12 + 6 = 18)
        att.feats.insert(feat_row);
        let mut def = fighter(
            2,
            false,
            [if ranged { 15.0 } else { 1.0 }, 0.0, 0.0],
            melee_weapon(false),
        );
        def.sheet.saves[0] = 2; // Fortitude +2
        host.actors.insert(1, att);
        host.actors.insert(2, def);
        // Roll sequence: attack d20 = 20 (raw 19), confirm d20 = 15 (raw 14),
        // damage die (1d1 -> raw 0), delivery Fortitude save d20 = 5 (raw 4 -> 5+2 = 7 < DC).
        host.set_rolls(&[19, 14, 0, 4]);
        run_one_round(&mut guest, &mut host, game, Some(feat_row), 1000);

        let blows = host.blows();
        assert_eq!(blows.len(), 1);
        assert_eq!(blows[0].outcome, 2, "critical hit confirmed");
        if game == K1 {
            // K1 Master Power Attack: (1 + 4 STR + 10 PA) * 2 = 30, no knockback.
            assert_eq!(blows[0].damage, 30);
            assert!(
                !host
                    .temp_mods()
                    .iter()
                    .any(|m| m.flags & temp_mod_flags::KNOCKDOWN != 0),
                "K1 Power Attack must not trigger knockback"
            );
        } else if !ranged {
            // TSL Master Power Attack: single 1H STR = floor(4*1.5)=6, (1 + 6 + 12) * 3 = 57.
            assert_eq!(blows[0].damage, 57);
            assert!(
                host.temp_mods()
                    .iter()
                    .any(|m| m.flags & temp_mod_flags::KNOCKDOWN != 0),
                "TSL Power Attack crit must apply KNOCKDOWN on failed Fort save"
            );
            let save_log = host
                .logs()
                .into_iter()
                .find(|l| l.category == combat_log_category::SAVE)
                .expect("knockback save log");
            assert_eq!(save_log.args[2], 20, "Power Attack Knockback DC = 12 + 2*4");
            assert_eq!(save_log.args[3], 0, "save failed");
        } else {
            // TSL Master Power Blast: (1 + 12) * 3 = 39; DC = 12 + 2*3 = 18.
            assert_eq!(blows[0].damage, 39);
            assert!(
                host.temp_mods()
                    .iter()
                    .any(|m| m.flags & temp_mod_flags::KNOCKDOWN != 0),
                "TSL Power Blast crit must apply KNOCKDOWN on failed Fort save"
            );
            let save_log = host
                .logs()
                .into_iter()
                .find(|l| l.category == combat_log_category::SAVE)
                .expect("knockback save log");
            assert_eq!(save_log.args[2], 18, "Power Blast Knockback DC = 12 + 2*3");
        }
    }
}

#[test]
fn k1_vs_tsl_flurry_and_rapid_shot_table() {
    let Some(art) = built() else { return };
    let mut guest = load_sim_guest(art);

    let cases = [
        // (game, ranged, feat_row, expected_atk_pen, expected_def_pen)
        (K1, false, 11u16, -4, -4),
        (K1, false, 91, -2, -2),
        (K1, false, 53, -1, -1),
        (K1, true, 30, -4, -4),
        (K1, true, 92, -2, -2),
        (K1, true, 26, -1, -1),
        (TSL, false, 11, -4, -2),
        (TSL, false, 91, -2, -1),
        (TSL, false, 53, 0, 0),
        (TSL, true, 30, -4, -2),
        (TSL, true, 92, -2, -1),
        (TSL, true, 26, 0, -1),
    ];
    for (game, ranged, feat_row, atk_pen, def_pen) in cases {
        let mut host = MockSimHost::new();
        let mut att = fighter(
            1,
            true,
            [0.0, 0.0, 0.0],
            if ranged {
                blaster_weapon()
            } else {
                melee_weapon(false)
            },
        );
        att.feats.insert(feat_row);
        let def = fighter(
            2,
            false,
            [if ranged { 15.0 } else { 1.0 }, 0.0, 0.0],
            melee_weapon(false),
        );
        host.actors.insert(1, att);
        host.actors.insert(2, def);
        host.set_rolls(&[10, 0, 10, 0]);
        run_one_round(&mut guest, &mut host, game, Some(feat_row), 1000);

        let blows = host.blows();
        assert_eq!(
            blows.len(),
            2,
            "Flurry/Rapid Shot must grant exactly +1 extra attack (=2 total) on all tiers (game={game} feat={feat_row})"
        );
        assert_eq!(
            blows[0].roll_bonus,
            10 + atk_pen,
            "game={game} feat={feat_row}"
        );
        let ac_delta = host
            .temp_mods()
            .into_iter()
            .map(|m| i32::from(m.ac_delta))
            .sum::<i32>();
        assert_eq!(ac_delta, def_pen, "game={game} feat={feat_row}");
    }
}

#[test]
fn crit_strike_sniper_shot_threat_defense_and_stun_dc_knob() {
    let Some(art) = built() else { return };
    let mut guest = load_sim_guest(art);

    // 1. Threat range stacking with Keen: W_0 = 2, Keen -> crit_threat = 4,
    // Master Critical Strike (rank 3) -> 4 + 3*2 = 10 -> threatens on d20 >= 11!
    // Also verifies TSL Master Crit Strike has 0 defense penalty while K1 Master has -5!
    for (game, expected_def_pen) in [(K1, -5), (TSL, 0)] {
        let mut host = MockSimHost::new();
        let mut saber = melee_weapon(true);
        saber.weapon_flags |= weapon_flags::KEEN;
        saber.crit_threat = 4; // Keen doubled W_0=2 -> 4
        let mut att = fighter(1, true, [0.0, 0.0, 0.0], saber);
        att.feats.insert(81); // Master Critical Strike
        let def = fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false));
        host.actors.insert(1, att);
        host.actors.insert(2, def);
        // d20 = 11 (raw 10) threatens! Confirm d20 = 15 (raw 14) confirms!
        host.set_rolls(&[10, 14, 0, 19]);
        run_one_round(&mut guest, &mut host, game, Some(81), 1000);
        let blows = host.blows();
        assert_eq!(blows.len(), 1);
        assert_eq!(
            blows[0].outcome, 2,
            "d20=11 must threaten & confirm with Keen + Master Crit Strike (W=10)"
        );
        let ac_delta: i32 = host.temp_mods().iter().map(|m| i32::from(m.ac_delta)).sum();
        assert_eq!(ac_delta, expected_def_pen, "game={game}");
    }

    // 2. Stun triggers on a NORMAL hit (non-crit!) and respects `[settings.crit_stun_dc_base]`:
    // level 10 + INT 4 = DC 14 (base "0") vs DC 24 (base "10").
    for (dc_base, expected_dc, expect_stun) in [("0", 14, false), ("10", 24, true)] {
        let mut host = MockSimHost::new();
        host.settings.insert(
            "crit_stun_dc_base".into(),
            SimSettingValue::String(dc_base.into()),
        );
        let mut att = fighter(1, true, [0.0, 0.0, 0.0], blaster_weapon());
        att.sheet.level_total = 10;
        att.sheet.ability_mods[3] = 4; // INT +4
        att.feats.insert(31); // Sniper Shot I (threat width 2 -> only 19-20)
        let mut def = fighter(2, false, [15.0, 0.0, 0.0], melee_weapon(false));
        def.sheet.saves[0] = 6; // Fortitude +6
        host.actors.insert(1, att);
        host.actors.insert(2, def);
        // Attack d20 = 10 (raw 9 -> normal hit, NOT a crit!); damage 1d1 (raw 0);
        // Fortitude save d20 = 10 (raw 9 -> 10 + 6 = 16: passes DC 14, fails DC 24!).
        host.set_rolls(&[9, 0, 9]);
        run_one_round(&mut guest, &mut host, TSL, Some(31), 1000);

        let blows = host.blows();
        assert_eq!(blows[0].outcome, 1, "must be a normal non-crit hit");
        let save_log = host
            .logs()
            .into_iter()
            .find(|l| l.category == combat_log_category::SAVE)
            .expect("stun save log on normal hit");
        assert_eq!(save_log.args[2], expected_dc, "dc_base={dc_base}");
        let stunned = host
            .temp_mods()
            .iter()
            .any(|m| m.flags & temp_mod_flags::STUN != 0 && m.expires_ms == 6000);
        assert_eq!(stunned, expect_stun, "dc_base={dc_base}");
    }
}

#[test]
fn force_jump_leap_opening_bonuses_and_sneak_eligibility() {
    let Some(art) = built() else { return };
    let mut guest = load_sim_guest(art);

    // A target with Uncanny Dodge takes no Sneak Attack from the leap.
    for uncanny in [false, true] {
        let mut host = MockSimHost::new();
        let mut att = fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(true));
        att.feats.insert(103); // Master Force Jump (+4 atk, +4 dmg)
        att.sheet.sneak_attack_dice = 3; // 3d6 Sneak Attack
        let mut def = fighter(2, false, [15.0, 0.0, 0.0], melee_weapon(false));
        if uncanny {
            def.sheet.sheet_flags |= sheet_flags::UNCANNY_DODGE;
        }
        host.actors.insert(1, att);
        host.actors.insert(2, def);
        host.activate_mode(&mut guest, K1, 1000);
        host.action(&mut guest, 1, 2, TAG_QUEUE_PUSH, &attack_payload(2));
        host.cmds.clear();

        // At 15 m with LOS + lightsaber + Force Jump -> emits ForceLeap!
        host.tick(&mut guest, K1, 1000, true);
        assert!(
            host.cmds.iter().any(
                |c| matches!(c, ValidatedSimCmd::ForceLeap(l) if l.actor == 1 && l.target == 2)
            ),
            "expected ForceLeap at 15 m"
        );

        // Move attacker to melee landing spot and finish the opening leap round.
        host.actors.get_mut(&1).unwrap().summary.pos_m = [14.0, 0.0, 0.0];
        host.cmds.clear();
        // d20 = 10 (raw 9), weapon 1d1 (raw 0), 3d6 sneak = 3*4 = 12 (raw 3,3,3).
        host.set_rolls(&[9, 0, 3, 3, 3]);
        host.tick(&mut guest, K1, 1008, true);
        host.tick(&mut guest, K1, 2600, true);

        let blows = host.blows();
        assert_eq!(blows.len(), 1);
        assert_eq!(
            blows[0].roll_bonus, 14,
            "BAB 10 + 4 Force Jump opening attack bonus"
        );
        assert_eq!(
            blows[0].flags & blow_flags::SNEAK_APPLIED != 0,
            !uncanny,
            "the leap is a Sneak Attack on an aware, front-facing target unless it has Uncanny Dodge"
        );
        // Damage = 1 (weapon) + 4 (Master Force Jump) + 12 (3d6 Sneak) = 17.
        assert_eq!(blows[0].damage, if uncanny { 5 } else { 17 });
    }
}

#[test]
fn passive_feats_close_combat_precise_shot_dueling_twf_finesse() {
    let Some(art) = built() else { return };
    let mut guest = load_sim_guest(art);

    // 1. Melee-vs-ranged (+10 K1; +6 / +4 / +2 TSL by defender Close Combat rank).
    for (game, def_cc, expected_bonus) in [(K1, 0, 10), (TSL, 0, 6), (TSL, 1, 4), (TSL, 2, 2)] {
        let mut host = MockSimHost::new();
        let att = fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(false));
        let mut def = fighter(2, false, [1.0, 0.0, 0.0], blaster_weapon());
        def.sheet.close_combat_rank = def_cc;
        host.actors.insert(1, att);
        host.actors.insert(2, def);
        host.set_rolls(&[9, 0]);
        run_one_round(&mut guest, &mut host, game, None, 1000);
        assert_eq!(
            host.blows()[0].roll_bonus,
            10 + expected_bonus,
            "melee-vs-ranged game={game} def_cc={def_cc}"
        );
    }

    // 2. Close proximity ranged (<= 10 m): +10 K1; 0 / +1 / +2 TSL by attacker Close Combat.
    for (game, att_cc, expected_bonus) in [(K1, 0, 10), (TSL, 0, 0), (TSL, 1, 1), (TSL, 2, 2)] {
        let mut host = MockSimHost::new();
        let mut att = fighter(1, true, [0.0, 0.0, 0.0], blaster_weapon());
        att.sheet.close_combat_rank = att_cc;
        let def = fighter(2, false, [5.0, 0.0, 0.0], melee_weapon(false));
        host.actors.insert(1, att);
        host.actors.insert(2, def);
        host.set_rolls(&[9, 0]);
        run_one_round(&mut guest, &mut host, game, None, 1000);
        assert_eq!(
            host.blows()[0].roll_bonus,
            10 + expected_bonus,
            "close-ranged game={game} att_cc={att_cc}"
        );
    }

    // 3. TSL Precise Shot V (+8 ranged damage), Dueling III (+3), Superior TWF III (+2/+1),
    // Weapon Focus (+1), Superior Weapon Focus III (+3), Specialization (+2 dmg), Finesse.
    {
        let mut host = MockSimHost::new();
        let mut att = fighter(1, true, [0.0, 0.0, 0.0], blaster_weapon());
        att.feats.insert(244); // Precise Shot V (+8 damage)
        let def = fighter(2, false, [15.0, 0.0, 0.0], melee_weapon(false));
        host.actors.insert(1, att);
        host.actors.insert(2, def);
        host.set_rolls(&[9, 0]);
        run_one_round(&mut guest, &mut host, TSL, None, 1000);
        assert_eq!(host.blows()[0].damage, 1 + 8, "Precise Shot V adds +8 dmg");
    }
    {
        // K1 lightsaber auto-Finesse DEX (+5) vs TSL lightsaber without Finesse feat uses STR (+1).
        for (game, has_finesse, expected_ab) in [(K1, false, 15), (TSL, false, 11), (TSL, true, 15)]
        {
            let mut host = MockSimHost::new();
            let mut att = fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(true));
            att.sheet.ability_mods[0] = 1; // STR +1
            att.sheet.ability_mods[1] = 5; // DEX +5
            if has_finesse {
                att.sheet.sheet_flags |= sheet_flags::FINESSE_LIGHTSABER;
            }
            let def = fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false));
            host.actors.insert(1, att);
            host.actors.insert(2, def);
            host.set_rolls(&[9, 0]);
            run_one_round(&mut guest, &mut host, game, None, 1000);
            assert_eq!(
                host.blows()[0].roll_bonus,
                expected_ab,
                "finesse game={game} has_finesse={has_finesse}"
            );
        }
    }
    {
        // Dual-wield + Master TWF + Balanced off-hand + TSL Superior TWF III (+2 main, +1 off):
        // Main: BAB 10 + 0 (Master TWF balanced) + 2 (Sup TWF III) = +12.
        // Off:  BAB 10 - 2 (Master TWF) + 1 (Sup TWF III) = +9.
        let mut host = MockSimHost::new();
        let mut att = fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(true));
        let mut off = melee_weapon(true);
        off.weapon_flags |= weapon_flags::BALANCED;
        att.sheet.weapons[1] = off;
        att.sheet.twf_rank = 3;
        att.sheet.superior_twf_rank = 3;
        let def = fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false));
        host.actors.insert(1, att);
        host.actors.insert(2, def);
        host.set_rolls(&[9, 0, 9, 0]);
        run_one_round(&mut guest, &mut host, TSL, None, 1000);
        let blows = host.blows();
        assert_eq!(blows.len(), 2);
        assert_eq!(blows[0].roll_bonus, 12, "main hand TWF+Superior TWF III");
        assert_eq!(blows[1].roll_bonus, 9, "off hand TWF+Superior TWF III");
    }
}

// ============================================================================
// Pillar 2: Exact APR Caps & Speed / Fury / Juyo Stacking
// ============================================================================

#[test]
fn apr_caps_speed_fury_exclusion_juyo_and_k1_ranged_quirk() {
    let Some(art) = built() else { return };
    let mut guest = load_sim_guest(art);

    // 1. K1 cap = 5 APR (4 main + 1 off) even if extra_attacks tries to stack Speed + Fury (4).
    {
        let mut host = MockSimHost::new();
        let mut att = fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(true));
        att.sheet.weapons[1] = melee_weapon(true);
        att.sheet.extra_attacks = 4; // Speed (+2) + Fury (+2) -> mutually exclusive, max +2!
        att.sheet.tsl_form = 264; // Juyo ignored in K1!
        att.feats.insert(53); // Master Flurry (+1)
        let def = fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false));
        host.actors.insert(1, att);
        host.actors.insert(2, def);
        host.fallback_rng = 10;
        run_one_round(&mut guest, &mut host, K1, Some(53), 1000);
        assert_eq!(host.blows().len(), 5, "K1 hard cap must be 5 APR (4+1)");
    }

    // 2. TSL cap = 6 APR (5 main + 1 off): 1 base + 2 Speed/Fury + 1 Flurry + 1 Juyo + 1 off = 6!
    {
        let mut host = MockSimHost::new();
        let mut att = fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(true));
        att.sheet.weapons[1] = melee_weapon(true);
        att.sheet.extra_attacks = 4; // Mutually exclusive Speed/Fury -> clamped to +2
        att.sheet.tsl_form = 264; // Juyo (+1 main-hand APR in TSL with lightsaber)
        att.feats.insert(53); // Master Flurry (+1)
        let def = fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false));
        host.actors.insert(1, att);
        host.actors.insert(2, def);
        host.fallback_rng = 10;
        run_one_round(&mut guest, &mut host, TSL, Some(53), 1000);
        assert_eq!(
            host.blows().len(),
            6,
            "TSL cap with Speed + Flurry + Juyo + Dual-Wield must be 6 APR (5+1)"
        );
    }

    // 3. Single-handed Speed + Fury mutual exclusion (without Flurry or Juyo):
    // extra_attacks = 4 must NOT exceed 1 base + 2 = 3 APR!
    {
        let mut host = MockSimHost::new();
        let mut att = fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(false));
        att.sheet.extra_attacks = 4;
        let def = fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false));
        host.actors.insert(1, att);
        host.actors.insert(2, def);
        host.fallback_rng = 10;
        run_one_round(&mut guest, &mut host, TSL, None, 1000);
        assert_eq!(
            host.blows().len(),
            3,
            "Speed & Fury must be mutually exclusive (1 base + 2 highest = 3 APR)"
        );
    }

    // 4. K1 Force Speed + Power Blast / Sniper Shot quirk (0 extra attacks in K1, +2 in TSL!).
    for (game, feat_row, expected_apr) in [
        (K1, 29u16, 1), // K1 Power Blast + Master Speed -> 1 APR
        (K1, 31, 1),    // K1 Sniper Shot + Master Speed -> 1 APR
        (K1, 30, 4),    // K1 Rapid Shot + Master Speed -> 1 + 2 + 1 = 4 APR (works!)
        (TSL, 29, 3),   // TSL Power Blast + Master Speed -> 1 + 2 = 3 APR (fixed!)
        (TSL, 31, 3),   // TSL Sniper Shot + Master Speed -> 1 + 2 = 3 APR (fixed!)
    ] {
        let mut host = MockSimHost::new();
        let mut att = fighter(1, true, [0.0, 0.0, 0.0], blaster_weapon());
        att.sheet.extra_attacks = 2; // Master Speed
        att.feats.insert(feat_row);
        let def = fighter(2, false, [15.0, 0.0, 0.0], melee_weapon(false));
        host.actors.insert(1, att);
        host.actors.insert(2, def);
        host.fallback_rng = 10;
        run_one_round(&mut guest, &mut host, game, Some(feat_row), 1000);
        assert_eq!(
            host.blows().len(),
            expected_apr,
            "Speed quirk check game={game} feat={feat_row}"
        );
    }
}

// ============================================================================
// Pillar 3: Blaster Bolt Deflection (BBD), Reflection & Sneak Attack
// ============================================================================

#[test]
fn bbd_deflect_reflect_and_precise_shot_penalty() {
    let Some(art) = built() else { return };
    let mut guest = load_sim_guest(art);

    // 1. Deflect (beats AttackTotal by < 10): Outcome::Deflected (5), BlasterDeflect exchange,
    // DEFLECT log (reflected=0), DEFLECT feedback, NO return blow to shooter.
    {
        let mut host = MockSimHost::new();
        let att = fighter(1, true, [0.0, 0.0, 0.0], blaster_weapon());
        let mut def = fighter(2, false, [15.0, 0.0, 0.0], melee_weapon(true));
        def.sheet.bab = 10;
        def.feats.insert(24); // Master Jedi Defense (+6)
        host.actors.insert(1, att);
        host.actors.insert(2, def);
        // Attack d20 = 10 (raw 9) + AB 10 = 20.
        // BBD d20 = 10 (raw 9) + BAB 10 + JD 6 = 26 (>= 20, < 30 -> Deflect!).
        host.set_rolls(&[9, 9]);
        run_one_round(&mut guest, &mut host, TSL, None, 1000);

        let blows = host.blows();
        assert_eq!(blows.len(), 1, "deflect must not deal return blow");
        assert_eq!(blows[0].outcome, 5, "Outcome::Deflected");
        assert_eq!(blows[0].damage, 0);
        assert!(
            host.exchanges().iter().any(|e| {
                e.flags & (exchange_flags::RANGED_BOLT | exchange_flags::ANSWER_GUARD)
                    == (exchange_flags::RANGED_BOLT | exchange_flags::ANSWER_GUARD)
            }),
            "expected BlasterDeflect exchange flags"
        );
        let dlog = host
            .logs()
            .into_iter()
            .find(|l| l.category == combat_log_category::DEFLECT)
            .expect("deflect log");
        assert_eq!(dlog.args[2], 0, "reflected == 0");
        assert!(
            host.feedbacks()
                .iter()
                .any(|f| f.entity == 2 && f.feedback_kind == feedback_kind::DEFLECT)
        );
    }

    // 2. Reflect (beats AttackTotal by >= 10): Deflected on defender + return blow to shooter!
    {
        let mut host = MockSimHost::new();
        let mut blaster = blaster_weapon();
        blaster.damage_bonus = 7; // 1d1 + 7 = 8 reflected damage
        let att = fighter(1, true, [0.0, 0.0, 0.0], blaster);
        let mut def = fighter(2, false, [15.0, 0.0, 0.0], melee_weapon(true));
        def.sheet.bab = 10;
        def.sheet.tsl_form = 260; // Soresu (+4 BBD)
        def.feats.insert(24); // Master Jedi Defense (+6)
        host.actors.insert(1, att);
        host.actors.insert(2, def);
        // Attack d20 = 5 (raw 4) + AB 10 = 15 (hits defense 10 + 2 Soresu = 12).
        // BBD d20 = 10 (raw 9) + BAB 10 + JD 6 + Soresu 4 = 30 (>= 15 + 10 = 25 -> Reflect!).
        host.set_rolls(&[4, 9, 0]);
        run_one_round(&mut guest, &mut host, TSL, None, 1000);

        let blows = host.blows();
        assert_eq!(blows.len(), 2, "reflect must emit deflect + return blow");
        assert_eq!(blows[0].target, 2);
        assert_eq!(blows[0].outcome, 5);
        assert_eq!(blows[1].attacker, 2);
        assert_eq!(blows[1].target, 1);
        assert_eq!(blows[1].outcome, 1);
        assert_eq!(blows[1].damage, 8, "reflected shooter weapon damage");
        let dlog = host
            .logs()
            .into_iter()
            .find(|l| l.category == combat_log_category::DEFLECT)
            .expect("reflect log");
        assert_eq!(dlog.args[2], 1, "reflected == 1");
    }

    // 3. A reflected bolt hits the shooter's energy shield: the shield absorbs
    // up to its per-hit cap and loses that many points.
    {
        let mut host = MockSimHost::new();
        let mut blaster = blaster_weapon();
        blaster.damage_bonus = 7; // 1d1 + 7 = 8 reflected damage
        let mut att = fighter(1, true, [0.0, 0.0, 0.0], blaster);
        att.summary.actor_flags |= actor_flags::SHIELD_ACTIVE;
        att.sheet.shield_damage_type_mask = 1 << 3;
        att.sheet.shield_remaining = 30;
        att.sheet.shield_resist = 5;
        let mut def = fighter(2, false, [15.0, 0.0, 0.0], melee_weapon(true));
        def.sheet.bab = 10;
        def.sheet.tsl_form = 260; // Soresu (+4 BBD)
        def.feats.insert(24); // Master Jedi Defense (+6)
        host.actors.insert(1, att);
        host.actors.insert(2, def);
        host.set_rolls(&[4, 9, 0]);
        run_one_round(&mut guest, &mut host, TSL, None, 1000);
        let back = host.blows()[1];
        assert_eq!((back.attacker, back.target), (2, 1));
        assert_eq!(
            back.damage, 3,
            "8 reflected damage, 5 absorbed by the shield"
        );
        assert_eq!(back.shield_drain, 5, "the shield loses what it absorbed");
    }

    // 4. Precise Shot V (-10 enemy deflection) breaks through a deflection!
    {
        let mut host = MockSimHost::new();
        let mut att = fighter(1, true, [0.0, 0.0, 0.0], blaster_weapon());
        att.feats.insert(244); // Precise Shot V (-10 BBD)
        let mut def = fighter(2, false, [15.0, 0.0, 0.0], melee_weapon(true));
        def.sheet.bab = 10;
        def.feats.insert(24); // Master Jedi Defense (+6)
        host.actors.insert(1, att);
        host.actors.insert(2, def);
        // Attack d20 = 10 (raw 9) + AB 10 = 20.
        // BBD d20 = 10 (raw 9) + BAB 10 + JD 6 - 10 Precise Shot V = 16 (< 20 -> HIT!).
        host.set_rolls(&[9, 9, 0]);
        run_one_round(&mut guest, &mut host, TSL, None, 1000);
        assert_eq!(host.blows()[0].outcome, 1, "Precise Shot V defeats BBD");
    }
}

#[test]
fn sneak_attack_all_conditions_uncanny_dodge_and_immunity() {
    let Some(art) = built() else { return };
    let mut guest = load_sim_guest(art);

    // Helper: runs a single attack with 3d6 Sneak Attack (rigged each d6 = 4 -> +12 dmg).
    let run_sneak =
        |guest: &mut SimGuest, setup: &dyn Fn(&mut MockActor, &mut MockActor)| -> bool {
            let mut host = MockSimHost::new();
            let mut att = fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(false));
            att.sheet.sneak_attack_dice = 3;
            let mut def = fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false));
            def.summary.yaw_deg = 180.0; // Facing attacker (-X) by default
            def.summary.target_id = 1;
            setup(&mut att, &mut def);
            host.actors.insert(1, att);
            host.actors.insert(2, def);
            host.set_rolls(&[9, 0, 3, 3, 3]);
            run_one_round(guest, &mut host, TSL, None, 1000);
            let b = host.blows()[0];
            let applied = b.flags & blow_flags::SNEAK_APPLIED != 0;
            if applied {
                assert_eq!(b.damage, 1 + 12, "3d6 Sneak Attack must add +12 damage");
            } else {
                assert_eq!(b.damage, 1, "no Sneak Attack damage");
            }
            applied
        };

    // Baseline (front-facing, aware, not stealthed, not stunned): NO sneak.
    assert!(!run_sneak(&mut guest, &|_, _| {}));
    // 1. Stealthed attacker: YES sneak.
    assert!(run_sneak(&mut guest, &|att, _| {
        att.sheet.sheet_flags |= sheet_flags::STEALTH_ACTIVE;
    }));
    // 2. Incapacitated (stunned) target: YES sneak.
    assert!(run_sneak(&mut guest, &|_, def| {
        def.summary.cc_flags |= cc_flags::STUNNED;
    }));
    // 3. Unaware target (combat_until_ms == 0): YES sneak.
    assert!(run_sneak(&mut guest, &|_, def| {
        def.summary.combat_until_ms = 0;
    }));
    // 4. Flanking from rear 90° arc (defender facing +X away from attacker at 0,0, targeting someone else): YES sneak.
    assert!(run_sneak(&mut guest, &|_, def| {
        def.summary.yaw_deg = 0.0;
        def.summary.target_id = 99;
    }));
    // 4b. Rear arc, but the target fights nobody (aware, no target): NO sneak.
    assert!(!run_sneak(&mut guest, &|_, def| {
        def.summary.yaw_deg = 0.0;
        def.summary.target_id = NO_ID;
    }));
    // 5. Rear-arc flanking negated by Uncanny Dodge: NO sneak.
    assert!(!run_sneak(&mut guest, &|_, def| {
        def.summary.yaw_deg = 0.0;
        def.summary.target_id = 99;
        def.sheet.sheet_flags |= sheet_flags::UNCANNY_DODGE;
    }));
    // 6. Ranged > 10 m blocks Sneak Attack even when target is stunned.
    assert!(!run_sneak(&mut guest, &|att, def| {
        att.sheet.weapons[0] = blaster_weapon();
        att.summary.main_range_m = 20.0;
        def.summary.pos_m = [15.0, 0.0, 0.0];
        def.summary.cc_flags |= cc_flags::STUNNED;
    }));
    // 7. Sneak Immunity blocks Sneak Attack even when stunned.
    assert!(!run_sneak(&mut guest, &|_, def| {
        def.summary.cc_flags |= cc_flags::STUNNED;
        def.sheet.immunity_mask |= 1u64 << 30;
    }));
}

// ============================================================================
// Pillar 4: All 7 TSL Lightsaber Forms & 4 Force Forms + Saves-vs-FP Inversion
// ============================================================================

#[test]
fn all_seven_saber_forms_four_force_forms_and_saves_vs_fp_inversion() {
    let Some(art) = built() else { return };
    let mut guest = load_sim_guest(art);

    // 1. All 7 Lightsaber Forms (258..=264): attack, defense (vs target / vs others),
    // damage (Makashi +3), crit mult (Shien +1x), extra APR (Juyo +1).
    let saber_table = [
        // (form_row, atk_vs_non_saber, atk_vs_saber, def_vs_target, def_vs_other, extra_dmg, expected_apr)
        (258u16, 1, 1, 0, 3, 0, 1), // Shii-Cho
        (259, 0, 3, 0, 0, 3, 1),    // Makashi
        (260, 0, 0, 2, 0, 0, 1),    // Soresu
        (261, 0, 0, 3, -2, 0, 1),   // Ataru
        (262, 2, 2, -5, 0, 0, 1),   // Shien
        (263, 1, 1, 1, 1, 0, 1),    // Niman
        (264, 0, 0, -2, -4, 0, 2),  // Juyo (+1 APR)
    ];
    for (form, atk_plain, atk_saber, def_tgt, def_other, extra_dmg, expected_apr) in saber_table {
        // Attacker in `form` vs plain melee defender & saber defender.
        for (def_saber, expected_atk) in [(false, atk_plain), (true, atk_saber)] {
            let mut host = MockSimHost::new();
            let mut att = fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(true));
            att.sheet.tsl_form = form;
            let def = fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(def_saber));
            host.actors.insert(1, att);
            host.actors.insert(2, def);
            host.set_rolls(&[9, 0, 9, 0]);
            run_one_round(&mut guest, &mut host, TSL, None, 1000);
            let blows = host.blows();
            assert_eq!(blows.len(), expected_apr, "form={form} APR");
            assert_eq!(
                blows[0].roll_bonus,
                10 + expected_atk,
                "form={form} def_saber={def_saber}"
            );
            assert_eq!(blows[0].damage, 1 + extra_dmg, "form={form} dmg");
        }

        // Defender in `form` when targeting attacker (`targeted=true`) vs another (`targeted=false`).
        for (targeted, expected_def_delta) in [(true, def_tgt), (false, def_other)] {
            let mut host = MockSimHost::new();
            let att = fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(false));
            let mut def = fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(true));
            def.sheet.defense = 15;
            def.sheet.tsl_form = form;
            def.summary.target_id = if targeted { 1 } else { 99 };
            host.actors.insert(1, att);
            host.actors.insert(2, def);
            host.set_rolls(&[14, 0]);
            run_one_round(&mut guest, &mut host, TSL, None, 1000);
            assert_eq!(
                host.blows()[0].target_dc,
                15 + expected_def_delta,
                "form={form} targeted={targeted}"
            );
        }
    }

    // 2. Shien (+1x crit mult -> 3x), Ataru (+1 threat -> threatens on 18), Soresu (-1 threat -> only 20),
    // and Juyo (+4 crit confirm).
    {
        let mut host = MockSimHost::new();
        let mut att = fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(true));
        att.sheet.tsl_form = 262; // Shien (+1x crit mult)
        let def = fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false));
        host.actors.insert(1, att);
        host.actors.insert(2, def);
        host.set_rolls(&[19, 14, 0]);
        run_one_round(&mut guest, &mut host, TSL, None, 1000);
        assert_eq!(host.blows()[0].damage, 3, "Shien crit mult 2+1 = 3x");
    }
    {
        // Juyo +4 confirm: AB 10, defense 24 -> d20=20 hits & threatens;
        // confirm d20=10 (raw 9) + 10 AB + 4 Juyo = 24 >= 24 confirms!
        let mut host = MockSimHost::new();
        let mut att = fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(true));
        att.sheet.tsl_form = 264; // Juyo
        let mut def = fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false));
        def.sheet.defense = 24;
        host.actors.insert(1, att);
        host.actors.insert(2, def);
        host.set_rolls(&[19, 9, 0, 1, 0]);
        run_one_round(&mut guest, &mut host, TSL, None, 1000);
        assert_eq!(host.blows()[0].outcome, 2, "Juyo +4 confirms critical");
    }

    // 3. All 4 Force Forms (265..=268) + TSL Saves-vs-Force-Powers DC inversion!
    // Base DC = 5 + level(10) + WIS(2) + CHA(1) = 18.
    let force_cases = [
        // (caster_form, target_form, expected_eff_dc, expected_fp_pct, expected_dmg_pct, expected_dur_pct)
        (265u16, 0u16, 18, 100, 130, 100), // Force Channel (+30% dmg, 100% FP)
        (266, 0, 18, 120, 130, 100),       // Force Potency (+30% dmg, 120% FP)
        (267, 0, 18, 100, 100, 100),       // Force Affinity (combat FP regen 0.6x)
        (268, 0, 20, 120, 100, 150),       // Force Mastery (+2 DC, 120% FP, +50% dur)
        // Saves-vs-FP DC inversion:
        // Target in Makashi (+2 Saves vs FP) LOWERS incoming DC by 2 (18 -> 16)!
        (0, 259, 16, 100, 100, 100),
        // Target in Force Channel (+2 Saves vs FP) LOWERS incoming DC by 2 (18 -> 16)!
        (0, 265, 16, 100, 100, 100),
        // Target in Juyo (-4 Saves vs FP) RAISES incoming DC by 4 (18 -> 22)!
        (0, 264, 22, 100, 100, 100),
        // Caster in Force Mastery (+2) vs target in Force Potency (-4 Saves vs FP) -> 18 + 2 + 4 = 24!
        (268, 266, 24, 120, 100, 150),
    ];
    for (caster_form, target_form, eff_dc, fp_pct, dmg_pct, dur_pct) in force_cases {
        let mut host = MockSimHost::new();
        let mut caster = fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(true));
        caster.sheet.level_total = 10;
        caster.sheet.ability_mods[4] = 2; // WIS +2
        caster.sheet.ability_mods[5] = 1; // CHA +1
        caster.sheet.tsl_form = caster_form;
        let mut target = fighter(2, false, [5.0, 0.0, 0.0], melee_weapon(true));
        target.sheet.tsl_form = target_form;
        host.actors.insert(1, caster);
        host.actors.insert(2, target);
        host.activate_mode(&mut guest, TSL, 1000);
        host.action(&mut guest, 1, 2, TAG_USE_POWER, &power_payload(35, 2));
        host.cmds.clear();
        host.tick(&mut guest, TSL, 1000, true);

        let log = host
            .logs()
            .into_iter()
            .find(|l| l.category == combat_log_category::STATUS && l.strref_or_key == 11)
            .expect("FORCE_CAST status log");
        assert_eq!(log.args[1], 18, "base DC");
        assert_eq!(
            log.args[2], eff_dc,
            "caster_form={caster_form} target_form={target_form} DC inversion"
        );
        assert_eq!(log.args[3], fp_pct, "fp_cost_pct");
        assert_eq!(log.args[4], dmg_pct, "force_damage_pct");
        assert_eq!(log.args[5], dur_pct, "force_duration_pct");
    }
}

// ============================================================================
// Pillar 5: All 7 KOTOR Autopause Triggers & Exact View Banners
// ============================================================================

#[test]
fn all_seven_autopause_triggers_and_view_banners() {
    let Some(art) = built() else { return };
    let mut guest = load_sim_guest(art);

    // Trigger 1: Enemy Sighted (reason 1).
    {
        let mut host = MockSimHost::new();
        host.settings.insert(
            "autopause_enemy_sighted".into(),
            SimSettingValue::Bool(true),
        );
        host.actors
            .insert(1, fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(false)));
        // Spawn enemy outside sight (50 m) during mode_change, then move within 10 m.
        host.actors
            .insert(2, fighter(2, false, [50.0, 0.0, 0.0], melee_weapon(false)));
        host.activate_mode(&mut guest, TSL, 1000);
        host.actors.get_mut(&2).unwrap().summary.pos_m = [10.0, 0.0, 0.0];
        host.tick(&mut guest, TSL, 1008, true);
        assert!(host.pauses().iter().any(|p| p.reason_tag == 1));
    }

    // Trigger 2: Party Member Downed (reason 4).
    {
        let mut host = MockSimHost::new();
        host.settings
            .insert("autopause_party_down".into(), SimSettingValue::Bool(true));
        host.actors
            .insert(1, fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(false)));
        host.activate_mode(&mut guest, TSL, 1000);
        host.actors.get_mut(&1).unwrap().summary.life = 2; // Downed
        host.tick(&mut guest, TSL, 1008, true);
        assert!(host.pauses().iter().any(|p| p.reason_tag == 4));
    }

    // Trigger 3: End of Combat Round (reason 2).
    {
        let mut host = MockSimHost::new();
        host.settings
            .insert("autopause_round_end".into(), SimSettingValue::Bool(true));
        host.actors
            .insert(1, fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(false)));
        host.actors
            .insert(2, fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false)));
        host.set_rolls(&[9, 0]);
        run_one_round(&mut guest, &mut host, TSL, None, 1000);
        host.cmds.clear();
        host.tick(&mut guest, TSL, 4000, true);
        assert!(host.pauses().iter().any(|p| p.reason_tag == 2));
    }

    // Trigger 4: Mine Sighted (reason 3, default ON).
    {
        let mut host = MockSimHost::new();
        host.actors
            .insert(1, fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(false)));
        host.activate_mode(&mut guest, TSL, 1000);
        host.action(&mut guest, 1, NO_ID, TAG_MINE_SIGHTED, &77u32.to_le_bytes());
        assert!(host.pauses().iter().any(|p| p.reason_tag == 3));
    }

    // Trigger 5: Target Defeated / New Target (reason 5).
    {
        let mut host = MockSimHost::new();
        host.settings.insert(
            "autopause_target_defeated".into(),
            SimSettingValue::Bool(true),
        );
        host.actors
            .insert(1, fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(false)));
        host.actors
            .insert(2, fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false)));
        host.settings
            .insert("auto_requeue".into(), SimSettingValue::Bool(true));
        host.actors
            .insert(3, fighter(3, false, [3.0, 0.0, 0.0], melee_weapon(false)));
        host.set_rolls(&[9, 0]);
        run_one_round(&mut guest, &mut host, TSL, None, 1000);
        host.cmds.clear();
        host.actors.get_mut(&2).unwrap().summary.life = 1; // Target defeated
        host.tick(&mut guest, TSL, 2700, true);
        assert!(host.pauses().iter().any(|p| p.reason_tag == 5));
        // The next round picks the next hostile without a second pause for
        // the same defeat.
        host.cmds.clear();
        host.tick(&mut guest, TSL, 4000, true);
        assert!(!host.pauses().iter().any(|p| p.reason_tag == 5));
    }

    // Trigger 6: Weapon Ineffective (reason 6, 100% immunity -> 0 damage on hit).
    {
        let mut host = MockSimHost::new();
        host.settings.insert(
            "autopause_weapon_ineffective".into(),
            SimSettingValue::Bool(true),
        );
        host.actors
            .insert(1, fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(false)));
        let mut def = fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false));
        def.sheet.damage_immunity_pct[0] = 100; // 100% immune to bludgeoning
        host.actors.insert(2, def);
        host.set_rolls(&[9, 0]);
        run_one_round(&mut guest, &mut host, TSL, None, 1000);
        assert!(host.pauses().iter().any(|p| p.reason_tag == 6));
        assert!(
            host.feedbacks()
                .iter()
                .any(|f| f.entity == 2 && f.feedback_kind == feedback_kind::IMMUNITY)
        );
        // A second ineffective round on the same target shows the immunity
        // but does not pause again. The defender's own round began at
        // 2600 ms, so the melee stagger holds the attacker's second round
        // until 4100 ms.
        host.cmds.clear();
        host.action(&mut guest, 1, 2, TAG_QUEUE_PUSH, &attack_payload(2));
        host.set_rolls(&[9, 0]);
        for now_ms in [4000, 4200, 5800] {
            host.tick(&mut guest, TSL, now_ms, true);
        }
        assert!(
            host.feedbacks()
                .iter()
                .any(|f| f.entity == 2 && f.feedback_kind == feedback_kind::IMMUNITY)
        );
        assert!(!host.pauses().iter().any(|p| p.reason_tag == 6));
    }

    // Trigger 7: Party Member Injured <= 25% HP (reason 7).
    {
        let mut host = MockSimHost::new();
        host.settings.insert(
            "autopause_party_injured".into(),
            SimSettingValue::Bool(true),
        );
        host.actors
            .insert(1, fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(false)));
        host.activate_mode(&mut guest, TSL, 1000);
        host.actors.get_mut(&1).unwrap().summary.hp = 2500; // 25% of 10000
        host.tick(&mut guest, TSL, 1008, true);
        assert!(host.pauses().iter().any(|p| p.reason_tag == 7));
        // Does not re-fire while still injured.
        host.cmds.clear();
        host.tick(&mut guest, TSL, 1016, true);
        assert!(host.pauses().is_empty());

        // A party member who is already injured when the mode turns on does
        // not pause the game.
        let mut host = MockSimHost::new();
        host.settings.insert(
            "autopause_party_injured".into(),
            SimSettingValue::Bool(true),
        );
        let mut hurt = fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(false));
        hurt.summary.hp = 2000;
        host.actors.insert(1, hurt);
        host.activate_mode(&mut guest, TSL, 1000);
        host.tick(&mut guest, TSL, 1008, true);
        assert!(host.pauses().is_empty());
    }

    // Verify View WASM displays the exact banner for ALL 7 triggers + manual pause!
    let mut view = load_view_guest(art);
    let banners = [
        (1u16, "PAUSED: Enemy Sighted"),
        (2, "PAUSED: End of Combat Round"),
        (3, "PAUSED: Mine Sighted"),
        (4, "PAUSED: Party Member Downed"),
        (5, "PAUSED: Target Defeated"),
        (6, "PAUSED: Weapon Ineffective"),
        (7, "PAUSED: Party Member Injured"),
        (100, "PAUSED"),
    ];
    for (idx, &(reason, expected_banner)) in banners.iter().enumerate() {
        let mut input = ViewFrameInput {
            sim_tick: 10 + idx as u64,
            info: ViewFrameInfo {
                view_ms: 1000,
                own_entity: 1,
                flags: frame_flags::PAUSED,
                ..Default::default()
            },
            notices: vec![(
                MOD_ID.to_string(),
                0xFF03,
                vec![reason as u8, (reason >> 8) as u8, 0xFF, 0],
            )],
            mode_active_mods: BTreeSet::from([MOD_ID.to_string()]),
            ..Default::default()
        };
        input.pointer.flags = pointer_flags::IN_WINDOW;
        let ViewStepResult::Ok(out) = view.step(Arc::new(input)) else {
            panic!("view step failed");
        };
        assert_eq!(
            out.bus_writes.get("banner"),
            Some(&ViewBusValue::Text(expected_banner.to_string())),
            "reason={reason}"
        );
    }
}

// ============================================================================
// Pillar 6: Detailed Combat Log, K1+TSL Manifests & HUDs, Real Icons & Gamepad
// ============================================================================

#[test]
fn detailed_combat_log_formatting_via_session_formatter() {
    let Some(art) = built() else { return };
    let mut guest = load_sim_guest(art);

    let names = |id: SimId| match id.0 {
        1 => "Carth".to_string(),
        2 => "Sith Trooper".to_string(),
        _ => format!("Actor {}", id.0),
    };
    let no_tlk = |_: u32| None;
    let format_all = |host: &MockSimHost| -> Vec<String> {
        host.logs()
            .into_iter()
            .map(|c| {
                let entry = ModCombatLogEntry {
                    mod_index: 0,
                    at_ms: 1000,
                    category: c.category,
                    actor: c.actor,
                    target: c.target,
                    strref_or_key: c.strref_or_key,
                    args: c.args,
                };
                format_mod_combat_log(&entry, &names, &no_tlk)
            })
            .collect()
    };

    // 1. Miss must format as "Miss" (NOT "Hit"!).
    {
        let mut host = MockSimHost::new();
        host.actors
            .insert(1, fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(false)));
        let mut def = fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false));
        def.sheet.defense = 25;
        host.actors.insert(2, def);
        host.set_rolls(&[4]); // d20 = 5 + 10 = 15 < 25 -> Miss
        run_one_round(&mut guest, &mut host, TSL, None, 1000);
        let lines = format_all(&host);
        assert!(
            lines
                .iter()
                .any(|l| l.contains("Carth attacks Sith Trooper: Miss (5 +10 = 15 vs Defense 25)")),
            "miss line: {lines:?}"
        );
    }

    // 2. Hit with Energy Shield absorption + Critical Hit + Save logs.
    {
        let mut host = MockSimHost::new();
        let mut att = fighter(1, true, [0.0, 0.0, 0.0], melee_weapon(false));
        att.sheet.weapons[0].damage_bonus = 9; // 1d1 + 9 = 10 -> crit x2 = 20
        att.feats.insert(8); // Critical Strike I
        let mut def = fighter(2, false, [1.0, 0.0, 0.0], melee_weapon(false));
        def.summary.actor_flags |= actor_flags::SHIELD_ACTIVE;
        def.sheet.shield_damage_type_mask = 1 << 0;
        def.sheet.shield_remaining = 30;
        def.sheet.shield_resist = 15;
        host.actors.insert(1, att);
        host.actors.insert(2, def);
        // Attack d20 = 20 (raw 19), confirm d20 = 15 (raw 14), damage 1d1 (raw 0),
        // Fort save d20 = 15 (raw 14 -> Saved!).
        host.set_rolls(&[19, 14, 0, 14]);
        run_one_round(&mut guest, &mut host, TSL, Some(8), 1000);
        let lines = format_all(&host);
        assert!(
            lines.iter().any(|l| l.contains(
                "Carth attacks Sith Trooper: Hit (20 +10 = 30 vs Defense 10) - 5 damage"
            )),
            "attack line: {lines:?}"
        );
        assert!(
            lines
                .iter()
                .any(|l| l.contains("Carth scored a critical hit on Sith Trooper: 5 damage")),
            "crit line: {lines:?}"
        );
        assert!(
            lines
                .iter()
                .any(|l| l
                    .contains("Sith Trooper's energy shield absorbed 15 damage (15 remaining)")),
            "shield line: {lines:?}"
        );
        assert!(
            lines
                .iter()
                .any(|l| l.contains("Sith Trooper saving throw: Saved (15 +0 = 15 vs DC 10)")),
            "save line: {lines:?}"
        );
    }
}

#[test]
fn dual_k1_tsl_manifests_stock_huds_real_icons_and_gamepad_controls() {
    let Some(art) = built() else { return };
    let ws = approved_tests::workspace();

    // 1. Verify K1 package shares WASM crates without duplicating `wasm/` or `view_wasm/`.
    assert!(!ws.join("mods/kotor-classic-rtwp-k1/wasm").exists());
    assert!(!ws.join("mods/kotor-classic-rtwp-k1/view_wasm").exists());

    // 2. Both manifests parse cleanly, declare all 7 autopause settings, and pack into `.kjkmod`.
    let tsl_manifest =
        ModManifest::from_file(&art.tsl_root.join("mod.toml")).expect("TSL manifest");
    let k1_manifest = ModManifest::from_file(&art.k1_root.join("mod.toml")).expect("K1 manifest");
    assert_eq!(tsl_manifest.id, MOD_ID);
    assert_eq!(k1_manifest.id, MOD_ID);
    assert_eq!(tsl_manifest.game, Game::Kotor2);
    assert_eq!(k1_manifest.game, Game::Kotor1);
    for manifest in [&tsl_manifest, &k1_manifest] {
        let keys: BTreeSet<&str> = manifest.settings.iter().map(|s| s.key.as_str()).collect();
        for key in [
            "autopause_enemy_sighted",
            "autopause_party_down",
            "autopause_round_end",
            "autopause_mine_sighted",
            "autopause_target_defeated",
            "autopause_weapon_ineffective",
            "autopause_party_injured",
            "crit_stun_dc_base",
        ] {
            assert!(keys.contains(key), "missing setting {key}");
        }
    }
    // Verify K1 `.kjkmod` roundtrips cleanly.
    let k1_files: Vec<(String, Vec<u8>)> = MOD_FILES
        .iter()
        .chain(&[SIM_MODULE, VIEW_MODULE])
        .map(|f| {
            (
                f.to_string(),
                std::fs::read(art.k1_root.join(f)).expect("read"),
            )
        })
        .collect();
    let packed = KjkmArchive::pack_entries(&k1_files, Compression::Deflate).expect("pack k1");
    let k1_pkg_path = art.k1_root.with_file_name("classic_rtwp_k1.kjkmod");
    std::fs::write(&k1_pkg_path, packed).expect("write k1 pkg");
    let k1_pkg = ModSource::open(&k1_pkg_path).expect("open k1 pkg");
    assert_eq!(k1_pkg.manifest().expect("k1 packed manifest"), k1_manifest);

    // 3. Apply K1 3-slot and TSL 6-slot HUD layers directly to real stock game installs if present.
    let discovery = approved_tests::discovery();
    let mut ui_tokens = (**ui::tokens::UiTokens::embedded()).clone();
    ui_tokens
        .apply_override_json(
            MOD_ID,
            &std::fs::read_to_string(art.tsl_root.join("ui/tokens.json")).expect("tokens"),
            &mut BTreeMap::new(),
            &mut Vec::new(),
        )
        .expect("tokens apply");
    for (game, layout_resref, layer_path) in [
        (
            Game::Kotor1,
            "mipc28x6",
            art.k1_root.join("ui/mipc28x6.toml"),
        ),
        (
            Game::Kotor2,
            "mipc28x6_p",
            art.tsl_root.join("ui/mipc28x6.toml"),
        ),
    ] {
        if discovery.get(game).is_none() {
            continue;
        }
        let assets = ui::assets::GuiAssets::open(&discovery, game).expect("open install");
        let mut stock_gui = assets.layout(layout_resref).expect("load stock hud");
        let (conflicts, errors) = ui::layout_files::apply_mod_layers(
            &mut stock_gui,
            "mipc28x6",
            &[(MOD_ID, layer_path.as_path())],
            &ui_tokens.as_layout_tokens(),
            &mut |name| Err(format!("no part {name}")),
        );
        assert!(conflicts.is_empty(), "{}: {conflicts:?}", game.key());
        assert!(errors.is_empty(), "{}: {errors:?}", game.key());
    }

    // 4. Real KOTOR icons in queue slots, target block, K1 3-slot vs TSL 6-slot action bar,
    // right-click/wheel cycling, Mine Sighted view pick, and pause-safe Xbox gamepad controls!
    let mut view = load_view_guest(art);
    let step_view = |view: &mut ViewGuest, input: ViewFrameInput| -> ViewFrameOutput {
        match view.step(Arc::new(input)) {
            ViewStepResult::Ok(o) => o,
            ViewStepResult::Fault(f) => panic!("view fault: {f}"),
            ViewStepResult::Disabled => panic!("view disabled"),
        }
    };

    let make_hud = |is_tsl: bool| {
        let mut hud = vec![0u8; 32];
        hud[0] = 1;
        hud[1] = 1 | (u8::from(is_tsl) << 2);
        hud[2] = 4;
        // Slot 0: Flurry (kind=2, row=11 -> i_flurry01 / if_flurry01)
        hud[4] = 2;
        hud[8..10].copy_from_slice(&11u16.to_le_bytes());
        // Slot 1: Force Lightning (kind=3, row=35 -> ip_lightning)
        hud[5] = 3;
        hud[10..12].copy_from_slice(&35u16.to_le_bytes());
        // Slot 2: Medpac (kind=4, row=1 -> ii_medeqpmnt_002)
        hud[6] = 4;
        hud[12..14].copy_from_slice(&1u16.to_le_bytes());
        // Slot 3: Unknown power (kind=3, row=999 -> fallback gui_mp_useu)
        hud[7] = 3;
        hud[14..16].copy_from_slice(&999u16.to_le_bytes());
        hud
    };

    let entities = vec![
        ViewEntity {
            id: 1,
            flags: entity_flags::ALIVE | entity_flags::FIGHTER | entity_flags::PARTY,
            ..Default::default()
        },
        ViewEntity {
            id: 20,
            flags: entity_flags::ALIVE | entity_flags::FIGHTER | entity_flags::HOSTILE,
            pos: [5.0, 0.0, 0.0],
            ..Default::default()
        },
        ViewEntity {
            id: 30,
            flags: entity_flags::ALIVE | entity_flags::FIGHTER | entity_flags::HOSTILE,
            pos: [8.0, 2.0, 0.0],
            ..Default::default()
        },
    ];
    let projector = Arc::new(|p: [f32; 3]| {
        Some(ViewScreenPoint {
            x: 100.0 + p[0] * 10.0,
            y: 200.0,
            nx: 0.5,
            ny: 0.5,
            depth: 5.0,
            flags: screen_flags::IN_FRONT | screen_flags::ON_SCREEN,
        })
    });

    // Frame 1 (K1, paused): check real icons + K1 3-slot action bar (slots 3..5 cleared).
    let mut f1 = ViewFrameInput {
        sim_tick: 1,
        info: ViewFrameInfo {
            view_ms: 1000,
            own_entity: 1,
            target_entity: 20,
            entity_count: 3,
            flags: frame_flags::PAUSED,
            ..Default::default()
        },
        entities: entities.clone(),
        components: BTreeMap::from([(
            format!("{MOD_ID}:rtwp_hud_sync"),
            vec![(1, make_hud(false))],
        )]),
        projector: Some(projector.clone()),
        mode_active_mods: BTreeSet::from([MOD_ID.to_string()]),
        ..Default::default()
    };
    f1.pointer.flags = pointer_flags::IN_WINDOW;
    let out1 = step_view(&mut view, f1);
    let icon = |s: &str| ViewBusValue::Icon(Some(s.to_string()));
    assert_eq!(out1.bus_writes.get("queue0"), Some(&icon("i_flurry01")));
    assert_eq!(out1.bus_writes.get("queue1"), Some(&icon("ip_lightning")));
    assert_eq!(
        out1.bus_writes.get("queue2"),
        Some(&icon("ii_medeqpmnt_002"))
    );
    assert_eq!(
        out1.bus_writes.get("queue3"),
        Some(&icon(cursor_icon::USE)),
        "unmapped power row safely falls back to gui_mp_useu"
    );
    assert_eq!(out1.bus_writes.get("target_slot0"), Some(&icon("i_attack")));
    assert_eq!(out1.bus_writes.get("action_slot0"), Some(&icon("ip_heal")));
    assert_eq!(
        out1.bus_writes.get("action_slot1"),
        Some(&icon("ii_medeqpmnt_002"))
    );
    assert_eq!(
        out1.bus_writes.get("action_slot2"),
        Some(&icon("ii_adrnaline_001"))
    );
    assert_eq!(
        out1.bus_writes.get("action_slot3"),
        Some(&ViewBusValue::Icon(None)),
        "K1 hides TSL action slots 3..5"
    );

    // Frame 2 (TSL, paused): RB bumper cycles target 20 -> 30, DPadDown cycles col 0 -> Flurry,
    // and A queues Flurry onto soft-locked target 30 while paused!
    let mut f2 = ViewFrameInput {
        sim_tick: 2,
        info: ViewFrameInfo {
            view_ms: 1000,
            own_entity: 1,
            target_entity: 20,
            entity_count: 3,
            flags: frame_flags::PAUSED,
            ..Default::default()
        },
        entities: entities.clone(),
        components: BTreeMap::from([(
            format!("{MOD_ID}:rtwp_hud_sync"),
            vec![(1, make_hud(true))],
        )]),
        view_inputs: ViewInputState {
            pressed_mask: (1 << 1) | (1 << 5) | (1 << 6), // RB + DPadDown + A
            ..Default::default()
        },
        projector: Some(projector.clone()),
        mode_active_mods: BTreeSet::from([MOD_ID.to_string()]),
        ..Default::default()
    };
    f2.pointer.flags = pointer_flags::IN_WINDOW;
    let out2 = step_view(&mut view, f2);
    assert_eq!(
        out2.bus_writes.get("target_slot0"),
        Some(&icon("if_flurry01"))
    );
    assert_eq!(
        out2.bus_writes.get("action_slot5"),
        Some(&icon("ifrm_saber01"))
    );
    // Soft-lock reticle tracks newly cycled hostile 30 (x = 100 + 8*10 = 180).
    assert_eq!(
        out2.bus_writes.get("reticle"),
        Some(&ViewBusValue::Vec2 {
            x: 180.0,
            y: 200.0,
            visible: true
        })
    );
    assert!(
        out2.actions
            .iter()
            .any(|a| a.input_id == "set_target" && a.payload == 30u32.to_le_bytes()),
        "RB bumper must cycle soft-lock target to 30"
    );
    assert!(
        out2.actions
            .iter()
            .any(|a| a.input_id == "use_feat" && a.payload == feat_payload(11, 30)),
        "A button must queue cycled Flurry (11) onto soft-locked target 30 while paused"
    );

    // Frame 3: B button cancels front queued action, and right-clicking target_slot0 cycles Flurry -> Power Attack;
    // hovering a detected mine emits `mine_sighted`!
    let mut f3 = ViewFrameInput {
        sim_tick: 3,
        info: ViewFrameInfo {
            view_ms: 1000,
            own_entity: 1,
            target_entity: 30,
            entity_count: 3,
            flags: frame_flags::PAUSED,
            ..Default::default()
        },
        entities,
        components: BTreeMap::from([(
            format!("{MOD_ID}:rtwp_hud_sync"),
            vec![(1, make_hud(true))],
        )]),
        view_inputs: ViewInputState {
            pressed_mask: 1 << 7, // B cancel
            ..Default::default()
        },
        ui_events_by_mod: BTreeMap::from([(
            MOD_ID.to_string(),
            vec![
                ViewUiEvent::new(ui_event_kind::RIGHT_CLICK, "rtwp_target_slot", 0),
                ViewUiEvent::new(ui_event_kind::WHEEL_DOWN, "rtwp_action_slot", 5),
            ],
        )]),
        world_picker: Some(Arc::new(|_: f32, _: f32, _: f32| WorldPickResult {
            hit_kind: pick_kind::MINE,
            entity_id: 55,
            object_kind: pick_object_kind::TRIGGER,
            flags: pick_flags::HOSTILE,
            ..Default::default()
        })),
        projector: Some(projector),
        mode_active_mods: BTreeSet::from([MOD_ID.to_string()]),
        ..Default::default()
    };
    f3.pointer.flags = pointer_flags::IN_WINDOW;
    let out3 = step_view(&mut view, f3);
    assert_eq!(
        out3.bus_writes.get("target_slot0"),
        Some(&icon("if_pattack01"))
    );
    assert_eq!(
        out3.bus_writes.get("action_slot5"),
        Some(&icon("ifrm_saber02"))
    );
    assert!(
        out3.actions
            .iter()
            .any(|a| a.input_id == "queue_cancel" && a.payload == [0])
    );
    assert!(
        out3.actions
            .iter()
            .any(|a| a.input_id == "mine_sighted" && a.payload == 55u32.to_le_bytes())
    );

    // 5. Every icon of the queue, the target menu and the action bar is a
    // texture of the game that shows it (`feat.2da`, `spells.2da` and the
    // item templates of the engine's HUD), when that game is installed.
    let slot_key = |key: &str| {
        ["queue", "target_slot", "action_slot"]
            .iter()
            .any(|prefix| key.starts_with(prefix))
    };
    for (game, outs) in [
        (Game::Kotor1, [&out1].as_slice()),
        (Game::Kotor2, &[&out2, &out3]),
    ] {
        if discovery.get(game).is_none() {
            continue;
        }
        let assets = ui::assets::GuiAssets::open(&discovery, game).expect("open install");
        for (key, value) in outs.iter().flat_map(|out| &out.bus_writes) {
            if let (true, ViewBusValue::Icon(Some(name))) = (slot_key(key), value) {
                let textures = [fmt_odyssey::ResType::TPC, fmt_odyssey::ResType::TGA];
                assert!(
                    assets.resolver().find_any(name, &textures).is_some(),
                    "{}: {key} shows {name}, which the game does not have",
                    game.key()
                );
            }
        }
    }

    // 6. Each mine is reported once, also after more mines than the view
    // module remembers (16): the 17th mine replaces the oldest one.
    let mut hover_mine = |tick: u64, mine: u32| -> bool {
        let mut input = ViewFrameInput {
            sim_tick: tick,
            info: ViewFrameInfo {
                view_ms: 1000,
                own_entity: 1,
                flags: frame_flags::PAUSED,
                ..Default::default()
            },
            world_picker: Some(Arc::new(move |_: f32, _: f32, _: f32| WorldPickResult {
                hit_kind: pick_kind::MINE,
                entity_id: mine,
                object_kind: pick_object_kind::TRIGGER,
                flags: pick_flags::HOSTILE,
                ..Default::default()
            })),
            mode_active_mods: BTreeSet::from([MOD_ID.to_string()]),
            ..Default::default()
        };
        input.pointer.flags = pointer_flags::IN_WINDOW;
        step_view(&mut view, input)
            .actions
            .iter()
            .any(|a| a.input_id == "mine_sighted")
    };
    for (n, mine) in (100..117).enumerate() {
        assert!(
            hover_mine(10 + n as u64, mine),
            "new mine {mine} is reported"
        );
    }
    assert!(!hover_mine(40, 116), "the 17th mine is not reported again");
    assert!(!hover_mine(41, 116), "nor on the next frame");
}

// ============================================================================
// Pillar 7: Determinism Across Save/Load & Live Mid-Combat Mode Switch
// ============================================================================

#[test]
fn determinism_save_load_and_live_mid_combat_switch() {
    let Some(art) = built() else { return };
    let solved = vec![SolvedMod {
        manifest: ModManifest::from_file(&art.tsl_root.join("mod.toml")).expect("manifest"),
        root: art.tsl_root.clone(),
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
        &std::fs::read_to_string(art.tsl_root.join("rules/rtwp.toml")).expect("rules"),
        MOD_ID,
    )
    .expect("apply rules");
    let mods: Arc<dyn ModHooks> = Arc::new(
        mod_hooks::hooks_of_full(&book, &modules, &|_, _| None, [9; 32], &inputs, &components)
            .expect("hooks")
            .with_state_metadata(kv, Vec::new())
            .with_mod_settings(mod_hooks::resolve_settings_with_indices(&solved, &indices)),
    );

    let step_one =
        |world: &mut SimWorld, tick: &mut u64, last: &mut Snapshot, act: Option<Action>| {
            *tick += 1;
            let dt = TickRate::default().msec(*tick);
            let mut inp = TickInput::default();
            if let Some(a) = act {
                inp.act(Seat(0), a);
            } else if last.paused_by.is_some() {
                inp.act(Seat(0), Action::Resume);
            }
            *last = step(world, *tick, &inp, dt, StepReason::Authority);
        };

    let (level, start): (Level, Snapshot) = sim::timing::crowd(6, true, 0);
    let mut wa = SimWorld::from_snapshot(&start, level.clone().with_mods(Some(Arc::clone(&mods))))
        .expect("wa");
    let mut wb = SimWorld::from_snapshot(&start, level.clone().with_mods(Some(Arc::clone(&mods))))
        .expect("wb");
    let (mut ta, mut tb) = (start.tick, start.tick);
    let (mut la, mut lb) = (start.clone(), start.clone());

    // Live switch into RTwP mid-fight and verify twin runs stay bit-identical.
    let on = Action::SetModMode {
        mod_index: 0,
        active: true,
    };
    step_one(&mut wa, &mut ta, &mut la, Some(on.clone()));
    step_one(&mut wb, &mut tb, &mut lb, Some(on));
    for _ in 0..300 {
        step_one(&mut wa, &mut ta, &mut la, None);
        step_one(&mut wb, &mut tb, &mut lb, None);
        assert_eq!(la.hash(), lb.hash(), "twin determinism at tick {ta}");
    }

    // Settle in-flight transient nav goals before snapshot restore check.
    for _ in 0..200 {
        if !la
            .entities
            .iter()
            .any(|e| e.fighter.is_some_and(|f| f.mind.moving))
        {
            break;
        }
        step_one(&mut wa, &mut ta, &mut la, None);
    }
    let saved = la.clone();
    let mut restored =
        SimWorld::from_snapshot(&saved, level.clone().with_mods(Some(mods))).expect("restored");
    let mut tr = saved.tick;
    let mut lr = saved;
    for _ in 0..150 {
        step_one(&mut wa, &mut ta, &mut la, None);
        step_one(&mut restored, &mut tr, &mut lr, None);
        assert_eq!(la.hash(), lr.hash(), "save/load determinism at tick {ta}");
    }

    // Live switch back to JA/Advanced mid-combat preserves HP and clears rows cleanly.
    let hp_before: Vec<_> = la
        .entities
        .iter()
        .map(|e| e.fighter.map(|f| f.hp))
        .collect();
    step_one(
        &mut wa,
        &mut ta,
        &mut la,
        Some(Action::SetModMode {
            mod_index: 0,
            active: false,
        }),
    );
    assert!(la.active_sim_modes.is_empty());
    assert!(la.paused_by.is_none());
    let hp_after: Vec<_> = la
        .entities
        .iter()
        .map(|e| e.fighter.map(|f| f.hp))
        .collect();
    assert_eq!(hp_before, hp_after);
    assert_eq!(wa.mod_components().table_len(usize::from(COMP_ACTOR)), 0);
}
