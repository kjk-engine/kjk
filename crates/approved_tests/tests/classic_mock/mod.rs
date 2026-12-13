//! The mock host and the built Classic mod that the Classic mode's
//! approved tests share (`phase5_6_k1_tsl_parity` and
//! `phase5_8_parity_combat`). The host answers the module's imports from a
//! table of characters, and records every command the module sends.

#![allow(dead_code, unused_imports)]

pub use std::collections::{BTreeMap, BTreeSet, VecDeque};
pub use std::path::{Path, PathBuf};
pub use std::sync::{Arc, OnceLock};

pub use combat_api::{CombatMode, CombatWorld};
pub use combat_rtwp::ClassicMode;
pub use mod_abi::NO_ID;
pub use mod_abi::sim_v7::{
    CombatSheetView, CombatStepCtx, CombatantEntry, ConsumableEntry, ModeChangeCtx,
    RoundAnimResult, ScriptQueueHead, SimActorSummary, WeaponView, actor_flags, blow_flags,
    cc_flags, combat_ctx_flags, combat_log_category, combatant_flags, exchange_flags,
    feedback_kind, relation, sheet_flags, temp_mod_flags, weapon_flags, weapon_flags_ext,
};
#[cfg(feature = "wasm")]
pub use mod_abi::view::{
    ViewEntity, ViewFrameInfo, ViewInputState, ViewScreenPoint, ViewUiEvent, WorldPickResult,
    cursor_icon, entity_flags, frame_flags, pick_flags, pick_kind, pick_object_kind, pointer_flags,
    screen_flags, ui_event_kind,
};
pub use record::pkg::{Compression, KjkmArchive, ModSource};
pub use record::{ModManifest, SolvedMod};
pub use session::combat_mode::format_mod_combat_log;
pub use session::mod_hooks;
pub use sim::action::Action;
pub use sim::hooks::{
    ActionCtx, CombatTickHook, EffectCmds, ModAction, ModCombatLogEntry, ModHooks, ModeChangeHook,
    SimSettingValue, SimV7Host, ValidatedSimCmd,
};
pub use sim::{Level, Seat, SimId, SimWorld, Snapshot, StepReason, TickInput, TickRate, step};
pub use vfs::Game;
#[cfg(feature = "wasm")]
pub use wasm_host::{
    CompiledView, Guest, GuestHandle, Host, ViewBusValue, ViewFrameInput, ViewFrameOutput,
    ViewGuest, ViewGuestConfig, ViewStepResult, WasmCombatTick, WasmModAction, WasmModeChange,
    validate, validate_view,
};

pub const MOD_ID: &str = combat_rtwp::MOD_ID;
pub const VIEW_MODULE: &str = "kotor_classic_rtwp_view.wasm";

pub const K1: u8 = 0;
pub const TSL: u8 = 1;

pub const COMP_ACTOR: u16 = 0;
pub const TAG_QUEUE_PUSH: u16 = 1;
pub const TAG_USE_POWER: u16 = 9;
pub const TAG_USE_FEAT: u16 = 10;
pub const TAG_MINE_SIGHTED: u16 = 11;

pub const MOD_FILES: [&str; 6] = [
    "mod.toml",
    "rules/rtwp.toml",
    "text/strings.toml",
    "ui/mipc28x6.toml",
    "ui/tokens.json",
    "scripts/rtwp_events.rhai",
];

pub fn tsl_mod_root() -> PathBuf {
    approved_tests::workspace().join("mods/kotor-classic-rtwp")
}

pub fn k1_mod_root() -> PathBuf {
    approved_tests::workspace().join("mods/kotor-classic-rtwp-k1")
}

pub struct SimGuest(pub ClassicMode);

pub fn load_sim_guest() -> SimGuest {
    SimGuest(ClassicMode::from_numbers(&[
        3000.0, 1500.0, 8000.0, 20.0, 5.0, 6.0, 999.0, 30.0, 10000.0, 5000.0, 1000.0,
    ]))
}

#[cfg(feature = "wasm")]
pub struct BuiltViewArtifacts {
    pub view_wasm: PathBuf,
    pub tsl_root: PathBuf,
    pub k1_root: PathBuf,
}

#[cfg(feature = "wasm")]
pub fn built_view() -> Option<&'static BuiltViewArtifacts> {
    static BUILT: OnceLock<Option<BuiltViewArtifacts>> = OnceLock::new();
    BUILT
        .get_or_init(|| {
            let tsl_src = tsl_mod_root();
            let k1_src = k1_mod_root();
            let scratch = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("classic-rtwp-56");
            let target = scratch.join("target");
            let modules = approved_tests::build_wasm(&tsl_src.join("view_wasm"), &target)?;

            let copy_pkg = |src: &Path, dst: &Path| {
                for file in MOD_FILES {
                    let from = src.join(file);
                    let to = dst.join(file);
                    std::fs::create_dir_all(to.parent().expect("parent")).expect("mkdir");
                    std::fs::copy(&from, &to).unwrap_or_else(|e| panic!("{}: {e}", from.display()));
                }
                std::fs::copy(modules.join(VIEW_MODULE), dst.join(VIEW_MODULE)).expect("copy wasm");
            };
            let tsl_root = scratch.join("tsl");
            let k1_root = scratch.join("k1");
            copy_pkg(&tsl_src, &tsl_root);
            copy_pkg(&k1_src, &k1_root);
            Some(BuiltViewArtifacts {
                view_wasm: modules.join(VIEW_MODULE),
                tsl_root,
                k1_root,
            })
        })
        .as_ref()
}

#[cfg(feature = "wasm")]
pub fn load_view_guest(art: &BuiltViewArtifacts) -> ViewGuest {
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
pub struct MockActor {
    pub side: u16,
    pub summary: SimActorSummary,
    pub sheet: CombatSheetView,
    pub feats: BTreeSet<u16>,
    pub powers: BTreeSet<u16>,
    pub consumables: Vec<ConsumableEntry>,
}

/// Defines one method of [`MockSimHost`] for each kind of command: the
/// commands of that kind that the module sent, in order.
macro_rules! sent_cmds {
    ($($name:ident: $variant:ident => $ty:ty;)*) => {
        $(
            pub fn $name(&self) -> Vec<$ty> {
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

pub struct MockSimHost {
    pub actors: BTreeMap<u32, MockActor>,
    pub components: BTreeMap<(u32, u16), Vec<u8>>,
    pub settings: BTreeMap<String, SimSettingValue>,
    pub rng_queue: VecDeque<u32>,
    pub fallback_rng: u32,
    pub cmds: Vec<ValidatedSimCmd>,
    pub los: bool,
    pub paused: bool,
    pub hit_ms: u16,
    /// How many conversations have started (`CombatStepCtx::conversations`).
    pub conversations: u32,
    /// The pairs (observer, other) in which the observer does not see the
    /// other. Every other pair sees each other.
    pub unseen: BTreeSet<(u32, u32)>,
    /// The difficulty of the combat ticks: 0 Easy, 1 Normal, 2 Difficult.
    pub difficulty: u8,
    /// The damage that the party and the enemies take, in percent of the
    /// normal damage.
    pub damage_pct: [u16; 2],
    /// Actor currently invoking `kjk_on_action` (used by `may_command`).
    pub caller_actor: Option<u32>,
    combatants_cache: Vec<CombatantEntry>,
}

impl MockSimHost {
    pub fn new() -> Self {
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
            conversations: 0,
            unseen: BTreeSet::new(),
            difficulty: 1,
            damage_pct: [100, 100],
            caller_actor: None,
            combatants_cache: Vec::new(),
        }
    }

    fn refresh_combatants(&mut self) {
        self.combatants_cache.clear();
        for (&id, a) in &self.actors {
            self.combatants_cache.push(CombatantEntry {
                entity_id: id,
                side_flags: a.side,
                faction: a.summary.faction,
                pad: 0,
            });
        }
    }

    pub fn set_rolls(&mut self, d20_or_die_raw: &[u32]) {
        self.rng_queue.clear();
        self.rng_queue.extend(d20_or_die_raw.iter().copied());
    }

    pub fn activate_mode(&mut self, guest: &mut SimGuest, game: u8, now_ms: u64) {
        self.refresh_combatants();
        let ctx = ModeChangeCtx {
            now_ms,
            tick: 1,
            mod_index: 0,
            is_active: 1,
            game,
            flags: 0,
        };
        guest.0.on_mode_change(&ctx, true, self);
        self.cmds.clear();
    }

    pub fn action(
        &mut self,
        guest: &mut SimGuest,
        actor: u32,
        target: u32,
        tag: u16,
        payload: &[u8],
    ) {
        self.action_at(guest, 1000, actor, target, tag, payload);
    }

    /// Runs one mod action at the time `now_ms`.
    pub fn action_at(
        &mut self,
        guest: &mut SimGuest,
        now_ms: u64,
        actor: u32,
        target: u32,
        tag: u16,
        payload: &[u8],
    ) {
        self.refresh_combatants();
        let caller_seat = self.actors.get(&actor).map_or(0, |a| a.summary.driver_seat);
        let ctx = ActionCtx {
            now_ms,
            actor,
            target,
            inputs: 0,
            tag,
            payload_len: payload.len() as u16,
            reserved: ActionCtx::encode_caller(caller_seat, self.paused),
        };
        self.caller_actor = Some(actor);
        guest.0.on_action(&ctx, payload, self);
        self.caller_actor = None;
    }

    pub fn tick(&mut self, guest: &mut SimGuest, game: u8, now_ms: u64, in_combat: bool) {
        let flags = if in_combat {
            combat_ctx_flags::IN_COMBAT
        } else {
            0
        };
        self.tick_with(guest, game, now_ms, flags, 8);
    }

    /// Runs one combat tick with the given context flags and frame length.
    /// A frame length of 0 is a tick while the game is paused.
    pub fn tick_with(
        &mut self,
        guest: &mut SimGuest,
        game: u8,
        now_ms: u64,
        flags: u32,
        dt_ms: u32,
    ) {
        self.refresh_combatants();
        let ctx = CombatStepCtx {
            now_ms,
            tick: now_ms / 8,
            dt_ms,
            flags,
            active_count: self.actors.len() as u16,
            game,
            difficulty: self.difficulty,
            friendly_fire: 0,
            pad: 0,
            party_damage_pct: self.damage_pct[0],
            enemy_damage_pct: self.damage_pct[1],
            pad2: 0,
            conversations: self.conversations,
        };
        guest.0.tick(&ctx, self);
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

    fn query_inventory_consumables(
        &self,
        actor: u32,
        kind_filter: u8,
        out: &mut Vec<ConsumableEntry>,
    ) {
        out.clear();
        let Some(a) = self.actors.get(&actor) else {
            return;
        };
        for c in &a.consumables {
            if kind_filter == 0 || c.kind == kind_filter {
                out.push(*c);
            }
        }
    }

    fn check_relation(&self, a: u32, b: u32) -> Option<i32> {
        if a == b {
            return Some(relation::ITSELF);
        }
        let sa = self.actors.get(&a)?.side;
        let sb = self.actors.get(&b)?.side;
        let a_party = sa & combatant_flags::PARTY != 0;
        let b_party = sb & combatant_flags::PARTY != 0;
        let a_hostile = sa & combatant_flags::HOSTILE != 0;
        let b_hostile = sb & combatant_flags::HOSTILE != 0;
        if (a_party && b_hostile) || (a_hostile && b_party) {
            Some(relation::HOSTILE)
        } else if (a_party && b_party) || (a_hostile && b_hostile) {
            Some(relation::PARTY)
        } else {
            Some(relation::OUTSIDER)
        }
    }

    fn has_los(&self, _: u32, _: u32) -> Option<bool> {
        Some(self.los)
    }

    fn has_seen(&self, observer: u32, other: u32) -> Option<bool> {
        Some(!self.unseen.contains(&(observer, other)))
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

    fn may_command(&self, actor: u32) -> bool {
        let Some(caller_id) = self.caller_actor else {
            return false;
        };
        if actor == caller_id {
            return true;
        }
        let caller_seat = self
            .actors
            .get(&caller_id)
            .map_or(0, |a| a.summary.driver_seat);
        caller_seat == 0
            && self.actors.get(&actor).is_some_and(|a| {
                a.side & combatant_flags::PARTY != 0 && a.summary.driver_seat == u8::MAX
            })
    }

    fn emit_sim_cmd(&mut self, _: u32, cmd: ValidatedSimCmd) -> Result<(), i32> {
        self.cmds.push(cmd);
        Ok(())
    }
}

impl CombatWorld for MockSimHost {
    fn is_paused(&self) -> bool {
        SimV7Host::is_paused(self)
    }

    fn combatants(&self) -> &[CombatantEntry] {
        &self.combatants_cache
    }

    fn actor_summary(&self, id: u32) -> Option<SimActorSummary> {
        self.read_actor_summary(id)
    }

    fn combat_sheet(&self, id: u32) -> Option<CombatSheetView> {
        self.read_combat_sheet(id)
    }

    fn has_feat(&self, id: u32, row: u16) -> Option<bool> {
        SimV7Host::has_feat(self, id, row)
    }

    fn has_power(&self, id: u32, row: u16) -> Option<bool> {
        SimV7Host::has_power(self, id, row)
    }

    fn consumables(&self, actor: u32, kind_filter: u8, out: &mut Vec<ConsumableEntry>) {
        self.query_inventory_consumables(actor, kind_filter, out);
    }

    fn relation(&self, a: u32, b: u32) -> Option<i32> {
        self.check_relation(a, b)
    }

    fn has_los(&self, a: u32, b: u32) -> Option<bool> {
        SimV7Host::has_los(self, a, b)
    }

    fn has_seen(&self, observer: u32, other: u32) -> Option<bool> {
        SimV7Host::has_seen(self, observer, other)
    }

    fn distance_m(&self, a: u32, b: u32) -> Option<f32> {
        SimV7Host::distance_m(self, a, b)
    }

    fn round_anim(
        &self,
        attacker: u32,
        target: u32,
        feat_row: u16,
        answer: u8,
        variant_seed: u8,
    ) -> Option<RoundAnimResult> {
        self.query_round_anim(attacker, target, feat_row, answer, variant_seed)
    }

    fn script_queue_head(&self, entity: u32) -> Option<ScriptQueueHead> {
        self.read_script_queue_head(entity)
    }

    fn read_component_bytes(&self, entity: u32, comp: u16) -> Result<Option<&[u8]>, i32> {
        Ok(self.components.get(&(entity, comp)).map(Vec::as_slice))
    }

    fn write_component_bytes(&mut self, entity: u32, comp: u16, bytes: &[u8]) -> Result<(), i32> {
        self.write_component(0, entity, comp, Some(bytes))
    }

    fn remove_component(&mut self, entity: u32, comp: u16) -> Result<(), i32> {
        self.write_component(0, entity, comp, None)
    }

    fn rng_next_u32(&mut self) -> u32 {
        SimV7Host::rng_next_u32(self, 0)
    }

    fn setting(&self, key: &str) -> Option<&SimSettingValue> {
        self.settings.get(key)
    }

    fn may_command(&self, actor: u32) -> bool {
        SimV7Host::may_command(self, actor)
    }

    fn emit(&mut self, cmd: ValidatedSimCmd) -> Result<(), i32> {
        self.emit_sim_cmd(0, cmd)
    }
}

pub fn melee_weapon(lightsaber: bool) -> WeaponView {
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

pub fn blaster_weapon() -> WeaponView {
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

pub fn fighter(id: u32, party: bool, pos_m: [f32; 3], main_weapon: WeaponView) -> MockActor {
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
        consumables: Vec::new(),
    }
}

pub fn feat_payload(row: u16, target: u32) -> Vec<u8> {
    let mut p = Vec::with_capacity(6);
    p.extend_from_slice(&row.to_le_bytes());
    p.extend_from_slice(&target.to_le_bytes());
    p
}

pub fn attack_payload(target: u32) -> Vec<u8> {
    let mut p = vec![0u8; 20];
    p[0] = 1;
    p[4..8].copy_from_slice(&target.to_le_bytes());
    p
}

pub fn power_payload(row: u16, target: u32) -> Vec<u8> {
    let mut p = vec![0u8; 18];
    p[0..2].copy_from_slice(&row.to_le_bytes());
    p[2..6].copy_from_slice(&target.to_le_bytes());
    p
}

/// Runs a single attack/feat round for actor `1` against actor `2` and delivers
/// all scheduled blows across the 1500 ms swing window.
pub fn run_one_round(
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
