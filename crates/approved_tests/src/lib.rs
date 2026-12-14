//! The owner-approved test scenarios (`tests/approved.rs`), and what they
//! share: the workspace's paths, the game installs `.env` names, and the
//! hash the workflows pin. Only a scenario the owner approved by name
//! lives here (AGENT.md); `docs/TESTS.md` says what each checks.
//!
//! Nothing here depends on Bevy, so `cargo test -p approved_tests` builds
//! the sim, the collision and their readers alone. The rig's timelines
//! need kjk's library: `--features rig`.

pub mod sim_areas;
pub mod studio_fixture;

use std::collections::HashMap;
use std::path::PathBuf;

use asset_odyssey::module::Source;
use fmt_odyssey::ResType;
use vfs::resolver::{Resolver, TextureQuality};
use vfs::{DirIndex, Discovery, Game};

/// The workspace root.
pub fn workspace() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The built-in stage plugins, the same list the launcher registers.
pub fn stage_plugins() -> std::sync::Arc<[std::sync::Arc<dyn sim::StagePlugin>]> {
    static PLUGINS: std::sync::OnceLock<std::sync::Arc<[std::sync::Arc<dyn sim::StagePlugin>]>> =
        std::sync::OnceLock::new();
    std::sync::Arc::clone(PLUGINS.get_or_init(|| {
        std::sync::Arc::from([std::sync::Arc::new(combat_action::CombatActionPlugin)
            as std::sync::Arc<dyn sim::StagePlugin>])
    }))
}

/// Sets the built-in stage plugins as the process default, for tests and
/// tools that build worlds through code that doesn't take a level from
/// [`arena`] or [`proving_ground`].
pub fn init_stage_plugins() {
    sim::set_default_stage_plugins(stage_plugins());
}

/// `sim::Level::arena()` with the built-in stage plugins.
pub fn arena() -> sim::Level {
    sim::Level::arena().with_stage_plugins(stage_plugins())
}

/// `sim::determinism::proving_ground()` with the built-in stage plugins.
pub fn proving_ground() -> sim::Level {
    sim::determinism::proving_ground().with_stage_plugins(stage_plugins())
}

/// `KEY=VALUE` lines of the workspace's `.env` (as kjk reads it); empty
/// when there is none.
fn dotenv() -> HashMap<String, String> {
    let Ok(text) = std::fs::read_to_string(workspace().join(".env")) else {
        return HashMap::new();
    };
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| {
            let value = value.trim();
            let value = value
                .strip_prefix('"')
                .and_then(|inner| inner.strip_suffix('"'))
                .unwrap_or(value);
            (key.trim().to_string(), value.to_string())
        })
        .collect()
}

/// The game installs, found as kjk finds them: the environment first,
/// then `.env`, then the usual places. The scenarios were approved on the
/// games' own data, so they play the game folders alone, without the
/// Steam Workshop items a player subscribed to (TSLRCM's 907mal.mod has a
/// script that is source text, which `script_vm` rightly refuses), unless
/// `KJK_WORKSHOP` says otherwise, as in every build with the verbs.
pub fn discovery() -> Discovery {
    let env_file = dotenv();
    vfs::discover(|name| {
        std::env::var(name)
            .ok()
            .or_else(|| env_file.get(name).cloned())
            .or_else(|| (name == vfs::WORKSHOP_VAR).then(|| "off".to_string()))
    })
}

/// Builds the WASM crates of the cargo workspace in `folder` (a test
/// guest's or a mod's) with `cargo build --release --locked --target
/// wasm32-unknown-unknown` into `target_dir`, and returns the folder of the
/// built modules. When the target is not installed, it says why, and a test
/// passes without running unless `KJK_WASM_TESTS=required` is set, which
/// the workflow `wasm-determinism` sets. A build that fails panics.
pub fn build_wasm(folder: &std::path::Path, target_dir: &std::path::Path) -> Option<PathBuf> {
    let missing = || -> Option<String> {
        let sysroot = std::process::Command::new("rustc")
            .args(["--print", "sysroot"])
            .output();
        let Ok(sysroot) = sysroot else {
            return Some("rustc could not be run".to_string());
        };
        let sysroot = PathBuf::from(String::from_utf8_lossy(&sysroot.stdout).trim());
        (!sysroot.join("lib/rustlib/wasm32-unknown-unknown").is_dir()).then(|| {
            "the Rust target wasm32-unknown-unknown is not installed \
             (rustup target add wasm32-unknown-unknown)"
                .to_string()
        })
    };
    if let Some(why) = missing() {
        if std::env::var("KJK_WASM_TESTS").as_deref() == Ok("required") {
            panic!("the WASM tests are required here, and {why}");
        }
        eprintln!("skipped: {why}");
        return None;
    }
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());
    // The crates' link options are in their `.cargo/config.toml`, which
    // cargo reads from the folder it runs in. A `RUSTFLAGS` of the outer
    // build would replace them, so it is removed.
    let built = std::process::Command::new(cargo)
        .current_dir(folder)
        .args([
            "build",
            "--release",
            "--locked",
            "--target",
            "wasm32-unknown-unknown",
        ])
        .arg("--target-dir")
        .arg(target_dir)
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .env_remove("CARGO_BUILD_RUSTFLAGS")
        .output()
        .expect("cargo runs");
    assert!(
        built.status.success(),
        "{} did not build:\n{}",
        folder.display(),
        String::from_utf8_lossy(&built.stderr)
    );
    Some(target_dir.join("wasm32-unknown-unknown/release"))
}

/// The bytes of the test guest `name` from `crates/wasm_host/guests`, or
/// `None` where the guests cannot be built (`build_wasm`). The guests are
/// built once per test binary into `scratch`, the binary's
/// `CARGO_TARGET_TMPDIR`.
pub fn test_guest(scratch: &str, name: &str) -> Option<Vec<u8>> {
    static BUILT: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    let dir = BUILT
        .get_or_init(|| {
            build_wasm(
                &workspace().join("crates/wasm_host/guests"),
                &PathBuf::from(scratch).join("wasm-guests"),
            )
        })
        .as_ref()?;
    Some(std::fs::read(dir.join(format!("{name}.wasm"))).expect("a built guest"))
}

/// The module of the sample mod Sith Bleed, built from
/// `samples/mods/sith-bleed/wasm` once per test binary into `scratch`, the
/// binary's `CARGO_TARGET_TMPDIR`, or `None` where it cannot be built
/// (`build_wasm`).
pub fn sith_bleed_module(scratch: &str) -> Option<Vec<u8>> {
    static BUILT: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    let dir = BUILT
        .get_or_init(|| {
            build_wasm(
                &workspace().join("samples/mods/sith-bleed/wasm"),
                &PathBuf::from(scratch).join("wasm-mods"),
            )
        })
        .as_ref()?;
    Some(std::fs::read(dir.join("sith_bleed.wasm")).expect("the built module"))
}

/// The presentation view WASM module of `samples/mods/sith-bleed-hud`, built
/// once per test binary into `scratch` (`CARGO_TARGET_TMPDIR`), or `None` when
/// `wasm32-unknown-unknown` is not installed (`build_wasm`).
pub fn sith_bleed_hud_module(scratch: &str) -> Option<Vec<u8>> {
    static BUILT: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    let dir = BUILT
        .get_or_init(|| {
            build_wasm(
                &workspace().join("samples/mods/sith-bleed-hud/wasm"),
                &PathBuf::from(scratch).join("wasm-view-mods"),
            )
        })
        .as_ref()?;
    Some(std::fs::read(dir.join("sith_bleed_hud.wasm")).expect("the built view module"))
}

/// The View ABI v2 module of `samples/mods/target-lock-on`, built once per test
/// binary into `scratch` (`CARGO_TARGET_TMPDIR`), or `None` when
/// `wasm32-unknown-unknown` is not installed (`build_wasm`).
pub fn target_lock_on_module(scratch: &str) -> Option<Vec<u8>> {
    static BUILT: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    let dir = BUILT
        .get_or_init(|| {
            build_wasm(
                &workspace().join("samples/mods/target-lock-on/wasm"),
                &PathBuf::from(scratch).join("wasm-view-mods"),
            )
        })
        .as_ref()?;
    Some(
        std::fs::read(dir.join("target_lock_on_view.wasm"))
            .expect("the built target lock-on view module"),
    )
}

/// The sim WASM module of `samples/mods/saber-blaster-stance`, built once per
/// test binary into `scratch` (`CARGO_TARGET_TMPDIR`), or `None` when
/// `wasm32-unknown-unknown` is not installed (`build_wasm`).
pub fn saber_blaster_stance_sim_module(scratch: &str) -> Option<Vec<u8>> {
    static BUILT: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    let dir = BUILT
        .get_or_init(|| {
            build_wasm(
                &workspace().join("samples/mods/saber-blaster-stance/wasm"),
                &PathBuf::from(scratch).join("wasm-mods"),
            )
        })
        .as_ref()?;
    Some(
        std::fs::read(dir.join("saber_blaster_stance.wasm"))
            .expect("the built saber-blaster-stance sim module"),
    )
}

/// The view WASM module of `samples/mods/saber-blaster-stance`, built once per
/// test binary into `scratch` (`CARGO_TARGET_TMPDIR`), or `None` when
/// `wasm32-unknown-unknown` is not installed (`build_wasm`).
pub fn saber_blaster_stance_view_module(scratch: &str) -> Option<Vec<u8>> {
    static BUILT: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    let dir = BUILT
        .get_or_init(|| {
            build_wasm(
                &workspace().join("samples/mods/saber-blaster-stance/view_wasm"),
                &PathBuf::from(scratch).join("wasm-view-mods"),
            )
        })
        .as_ref()?;
    Some(
        std::fs::read(dir.join("saber_blaster_stance_view.wasm"))
            .expect("the built saber-blaster-stance view module"),
    )
}

/// The Sim ABI v5 (`kjk_move_tick`) WASM module of `samples/mods/mandalorian-jetpack`,
/// built once per test binary into `scratch` (`CARGO_TARGET_TMPDIR`), or `None` when
/// `wasm32-unknown-unknown` is not installed (`build_wasm`).
pub fn mandalorian_jetpack_sim_module(scratch: &str) -> Option<Vec<u8>> {
    static BUILT: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    let dir = BUILT
        .get_or_init(|| {
            build_wasm(
                &workspace().join("samples/mods/mandalorian-jetpack/wasm"),
                &PathBuf::from(scratch).join("wasm-mods"),
            )
        })
        .as_ref()?;
    Some(
        std::fs::read(dir.join("mandalorian_jetpack.wasm"))
            .expect("the built mandalorian-jetpack sim module"),
    )
}

/// The View WASM module of `samples/mods/mandalorian-jetpack`, built once per
/// test binary into `scratch` (`CARGO_TARGET_TMPDIR`), or `None` when
/// `wasm32-unknown-unknown` is not installed (`build_wasm`).
pub fn mandalorian_jetpack_view_module(scratch: &str) -> Option<Vec<u8>> {
    static BUILT: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    let dir = BUILT
        .get_or_init(|| {
            build_wasm(
                &workspace().join("samples/mods/mandalorian-jetpack/view_wasm"),
                &PathBuf::from(scratch).join("wasm-view-mods"),
            )
        })
        .as_ref()?;
    Some(
        std::fs::read(dir.join("mandalorian_jetpack_view.wasm"))
            .expect("the built mandalorian-jetpack view module"),
    )
}

/// The native copy of Sith Bleed's damage hook, as the probe group `sith
/// bleed` registers it: writes `[components.bleed]` on a `SourceKind::Script`
/// hit with `spell == row`, and scales lightsaber hits by `bonus` percent while
/// the target holds a live `[components.bleed]` row.
pub fn sith_bleed_native(bonus: u32, row: u16) -> impl sim_core::hooks::DamageHook {
    use sim_core::hooks::{
        CompRowRef, CompWrite, DamageCtx, DamageHook, DamageMod, DeliveryKind, LastingView,
        SourceKind, read_u64_le, write_u64_le,
    };
    struct NativeBleed {
        bonus: u32,
        row: u16,
    }
    impl DamageHook for NativeBleed {
        fn on_damage(&self, _ev: &DamageCtx, _effects: &[LastingView], _acc: &mut DamageMod) {}
        fn on_damage_with_components(
            &self,
            ev: &DamageCtx,
            _effects: &[LastingView],
            comp_rows: &[CompRowRef<'_>],
            acc: &mut DamageMod,
            writes: &mut Vec<CompWrite>,
        ) {
            if ev.source == SourceKind::Script && ev.spell == self.row {
                let mut buf = [0u8; 8];
                write_u64_le(&mut buf, 0, ev.now_ms.saturating_add(12_000));
                writes.push(CompWrite::Set {
                    comp_index: 0,
                    bytes: buf.to_vec(),
                });
                return;
            }
            if ev.delivery != DeliveryKind::Lightsaber {
                return;
            }
            let bleeds = comp_rows
                .iter()
                .find(|r| r.entity == ev.target && r.comp_index == 0)
                .and_then(|r| read_u64_le(r.bytes, 0))
                .is_some_and(|end_ms| ev.now_ms < end_ms);
            if bleeds {
                acc.scale_percent(100 + self.bonus);
            }
        }
    }
    NativeBleed { bonus, row }
}

/// The pinned sim hash (`bumps/SIM_HASH`).
pub fn pinned_hash() -> Result<String, String> {
    bumps::pinned_hash(&workspace())
}

/// The branch's bump files that leave the hash's pin to the merge
/// (`bumps/README.md`): the sim moving on purpose, or the snapshot's
/// version.
pub fn hash_left_to_merge() -> Result<Vec<String>, String> {
    Ok(bumps::pending(&workspace())?
        .into_iter()
        .filter(bumps::Bump::moves_hash)
        .map(|bump| {
            let name = bump.path.file_name().unwrap_or(bump.path.as_os_str());
            format!("{}/{}", bumps::DIR, name.to_string_lossy())
        })
        .collect())
}

/// Whether a pending bump file moves a format saves hold (`save`,
/// `snapshot`, `pack`): the branch is then at main + 1, and its fixture is
/// written at the merge's pin (`sim::fixtures`).
pub fn stored_bumps_pending() -> bool {
    bumps::pending(&workspace())
        .expect("the bump files read")
        .iter()
        .flat_map(|bump| &bump.formats)
        .any(|(name, _)| matches!(*name, "save" | "snapshot" | "pack"))
}

/// A KOTOR resolver as a module reader's `Source`.
pub struct ResolverSource(pub Resolver);

impl Source for ResolverSource {
    fn read(&self, resref: &str, restype: ResType) -> Option<Vec<u8>> {
        self.0.find(resref, restype)?.location.read().ok()
    }

    fn lent_script(&self, resref: &str) -> bool {
        vfs::lent::lent_script(&self.0, resref)
    }

    fn door_tag_from_git(&self) -> bool {
        self.0.game == vfs::Game::Kotor2
    }

    fn power_shapes(&self) -> Vec<(String, String, u8)> {
        self.0.power_shape_rows()
    }

    fn saber_styles(&self) -> Vec<asset_odyssey::module::StyleRow> {
        self.0
            .saber_styles()
            .iter()
            .map(|s| asset_odyssey::module::StyleRow {
                id: s.id.clone(),
                base: s.base.clone(),
                skeleton: s.skeleton.clone(),
                moves: [
                    s.damage_permille,
                    s.swing_time_permille,
                    s.block_cost_permille,
                ],
                player: s.player,
                templates: s.templates.clone(),
                tags: s.tags.clone(),
                unlock_feats: s.unlock_feats.clone(),
                display_name: s.display_name.clone(),
                hud_color: s.hud_color,
                by: s.by.clone(),
                load_index: s.load_index,
            })
            .collect()
    }

    fn lent_icon_map(&self) -> std::collections::BTreeMap<u16, u16> {
        self.0.lent_icon_map()
    }

    fn exists(&self, resref: &str, restype: ResType) -> bool {
        self.0.find(resref, restype).is_some()
    }
    fn names(&self, restype: ResType) -> Vec<String> {
        self.0.names(restype)
    }

    fn own_names(&self, restype: ResType) -> Vec<String> {
        self.0.module_names(restype)
    }

    fn override_names(&self, restype: ResType) -> Vec<String> {
        self.0.override_names(restype)
    }

    fn voice(&self, resref: &str) -> Option<Vec<u8>> {
        self.0.voice(resref)?.read().ok()
    }

    fn talk(&self) -> Option<std::sync::Arc<fmt_odyssey::tlk::Tlk>> {
        self.0.talk.get()
    }
}

/// `module` of `game` opened as kjk opens it, or why not (no install).
pub fn module_source(
    discovery: &Discovery,
    game: Game,
    module: &str,
) -> Result<ResolverSource, String> {
    let install = discovery.get(game).ok_or(format!(
        "{}: not found (set {} in .env)",
        game.key(),
        game.env_var()
    ))?;
    let index = DirIndex::of_install(install).map_err(|error| error.to_string())?;
    Resolver::open(game, &index, Some(module), TextureQuality::High)
        .map(ResolverSource)
        .map_err(|error| error.to_string())
}

#[cfg(feature = "rig")]
type MockProjector = Box<dyn Fn([f32; 3]) -> Option<mod_abi::view::ViewScreenPoint>>;

/// Configurable mock implementation of [`kjk_game::rtwp::ClassicFrameHost`] for
/// approved tests that exercise the native Classic HUD cursor, reticles and
/// gamepad controls.
#[cfg(feature = "rig")]
#[derive(Default)]
pub struct MockClassicHost {
    pub entities: Vec<mod_abi::view::ViewEntity>,
    pub pick: Option<mod_abi::view::WorldPickResult>,
    pub project_fn: Option<MockProjector>,
    pub reticle_points: std::collections::BTreeMap<u32, [f32; 3]>,
    pub los: bool,
}

#[cfg(feature = "rig")]
impl MockClassicHost {
    pub fn with_los(mut self, los: bool) -> Self {
        self.los = los;
        self
    }

    pub fn with_projector(
        mut self,
        f: impl Fn([f32; 3]) -> Option<mod_abi::view::ViewScreenPoint> + 'static,
    ) -> Self {
        self.project_fn = Some(Box::new(f));
        self
    }
}

#[cfg(feature = "rig")]
impl kjk_game::rtwp::ClassicFrameHost for MockClassicHost {
    fn entity(&self, id: u32) -> Option<mod_abi::view::ViewEntity> {
        self.entities.iter().find(|e| e.id == id).copied()
    }

    fn entities(&self) -> &[mod_abi::view::ViewEntity] {
        &self.entities
    }

    fn pick_world(&self, _x: f32, _y: f32, _max_m: f32) -> Option<mod_abi::view::WorldPickResult> {
        self.pick
    }

    fn project_to_screen(&self, point: [f32; 3]) -> Option<mod_abi::view::ViewScreenPoint> {
        self.project_fn.as_ref().and_then(|f| f(point))
    }

    fn reticle_point(&self, entity_id: u32) -> Option<[f32; 3]> {
        self.reticle_points.get(&entity_id).copied()
    }

    fn has_los(&self, _a: [f32; 3], _b: [f32; 3]) -> bool {
        self.los
    }
}

/// Bridges a [`combat_api::CombatWorld`] into [`sim::hooks::SimV7Host`] for
/// test combat modes that assert against the Sim ABI v7 trait.
struct TestCombatWorldSimV7Bridge<'a> {
    world: &'a mut dyn combat_api::CombatWorld,
    mod_index: u32,
}

impl sim::hooks::SimV7Host for TestCombatWorldSimV7Bridge<'_> {
    fn is_paused(&self) -> bool {
        self.world.is_paused()
    }

    fn list_active_combatants(&self, out: &mut Vec<mod_abi::sim_v7::CombatantEntry>) {
        out.clear();
        out.extend_from_slice(self.world.combatants());
    }

    fn read_actor_summary(&self, entity_id: u32) -> Option<mod_abi::sim_v7::SimActorSummary> {
        self.world.actor_summary(entity_id)
    }

    fn read_combat_sheet(&self, entity_id: u32) -> Option<mod_abi::sim_v7::CombatSheetView> {
        self.world.combat_sheet(entity_id)
    }

    fn has_feat(&self, entity_id: u32, feat_row: u16) -> Option<bool> {
        self.world.has_feat(entity_id, feat_row)
    }

    fn has_power(&self, entity_id: u32, spell_row: u16) -> Option<bool> {
        self.world.has_power(entity_id, spell_row)
    }

    fn query_inventory_consumables(
        &self,
        entity_id: u32,
        kind_filter: u8,
        out: &mut Vec<mod_abi::sim_v7::ConsumableEntry>,
    ) {
        self.world.consumables(entity_id, kind_filter, out);
    }

    fn check_relation(&self, a: u32, b: u32) -> Option<i32> {
        self.world.relation(a, b)
    }

    fn has_los(&self, a: u32, b: u32) -> Option<bool> {
        self.world.has_los(a, b)
    }

    fn has_seen(&self, observer: u32, other: u32) -> Option<bool> {
        self.world.has_seen(observer, other)
    }

    fn distance_m(&self, a: u32, b: u32) -> Option<f32> {
        self.world.distance_m(a, b)
    }

    fn query_round_anim(
        &self,
        attacker: u32,
        target: u32,
        feat_row: u16,
        answer: u8,
        variant_seed: u8,
    ) -> Option<mod_abi::sim_v7::RoundAnimResult> {
        self.world
            .round_anim(attacker, target, feat_row, answer, variant_seed)
    }

    fn read_script_queue_head(&self, entity_id: u32) -> Option<mod_abi::sim_v7::ScriptQueueHead> {
        self.world.script_queue_head(entity_id)
    }

    fn read_component(
        &self,
        mod_index: u32,
        entity_id: u32,
        comp_index: u16,
    ) -> Result<Option<Vec<u8>>, i32> {
        if mod_index != self.mod_index {
            return Err(mod_abi::wasm::SIM_ERR_PERMISSION);
        }
        self.world
            .read_component_bytes(entity_id, comp_index)
            .map(|opt| opt.map(<[u8]>::to_vec))
    }

    fn write_component(
        &mut self,
        mod_index: u32,
        entity_id: u32,
        comp_index: u16,
        bytes: Option<&[u8]>,
    ) -> Result<(), i32> {
        if mod_index != self.mod_index {
            return Err(mod_abi::wasm::SIM_ERR_PERMISSION);
        }
        match bytes {
            Some(bytes) => self
                .world
                .write_component_bytes(entity_id, comp_index, bytes),
            None => self.world.remove_component(entity_id, comp_index),
        }
    }

    fn rng_next_u32(&mut self, _mod_index: u32) -> u32 {
        self.world.rng_next_u32()
    }

    fn read_mod_setting(&self, _mod_index: u32, key: &str) -> Option<sim::hooks::SimSettingValue> {
        self.world.setting(key).cloned()
    }

    fn may_command(&self, actor: u32) -> bool {
        self.world.may_command(actor)
    }

    fn emit_sim_cmd(
        &mut self,
        _mod_index: u32,
        cmd: sim::hooks::ValidatedSimCmd,
    ) -> Result<(), i32> {
        self.world.emit(cmd)
    }
}

/// Test [`combat_api::CombatMode`] adapter forwarding `tick` and `on_mode_change`
/// to Sim ABI v7 hook callbacks.
pub struct SimV7ModeAdapter {
    mod_index: u32,
    description: combat_api::ModeDescription,
    tick: Option<std::sync::Arc<dyn sim::hooks::CombatTickHook>>,
    mode_change: Option<std::sync::Arc<dyn sim::hooks::ModeChangeHook>>,
}

impl SimV7ModeAdapter {
    pub fn new(
        mod_index: u32,
        description: combat_api::ModeDescription,
        tick: Option<std::sync::Arc<dyn sim::hooks::CombatTickHook>>,
        mode_change: Option<std::sync::Arc<dyn sim::hooks::ModeChangeHook>>,
    ) -> Self {
        Self {
            mod_index,
            description,
            tick,
            mode_change,
        }
    }
}

impl combat_api::CombatMode for SimV7ModeAdapter {
    fn description(&self) -> combat_api::ModeDescription {
        self.description.clone()
    }

    fn tick(
        &mut self,
        ctx: &mod_abi::sim_v7::CombatStepCtx,
        world: &mut dyn combat_api::CombatWorld,
    ) {
        if let Some(tick) = &self.tick {
            let mut bridge = TestCombatWorldSimV7Bridge {
                world,
                mod_index: self.mod_index,
            };
            tick.combat_tick(ctx, &mut bridge);
        }
    }

    fn on_mode_change(
        &mut self,
        ctx: &mod_abi::sim_v7::ModeChangeCtx,
        is_active: bool,
        world: &mut dyn combat_api::CombatWorld,
    ) {
        if let Some(mode_change) = &self.mode_change {
            let mut bridge = TestCombatWorldSimV7Bridge {
                world,
                mod_index: self.mod_index,
            };
            mode_change.on_mode_change(ctx, is_active, &mut bridge);
        }
    }
}

/// Builds a [`combat_api::CombatModeRegistry`] with one [`SimV7ModeAdapter`] at `key`.
pub fn single_sim_v7_mode_registry(
    key: sim::hooks::HookKey,
    description: combat_api::ModeDescription,
    tick: Option<std::sync::Arc<dyn sim::hooks::CombatTickHook>>,
    mode_change: Option<std::sync::Arc<dyn sim::hooks::ModeChangeHook>>,
) -> combat_api::CombatModeRegistry {
    let mut builder = combat_api::CombatModeRegistry::builder();
    let mod_index = key.mod_index;
    let _ = builder.register(key, move || {
        Box::new(SimV7ModeAdapter::new(
            mod_index,
            description.clone(),
            tick.clone(),
            mode_change.clone(),
        ))
    });
    builder.build()
}
