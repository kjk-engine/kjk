//! WASM mods in mod profiles (`docs/WASM.md`, `docs/MODS.md`). These tests
//! need no game data.
//!
//! Sith Bleed's lightsaber damage hook is Rust source in
//! `samples/mods/sith-bleed/wasm`. The test builds it with
//! `approved_tests::build_wasm`, which skips with a message where the
//! target `wasm32-unknown-unknown` is not installed. The probe group
//! `sith bleed` loads the same module through a real profile on a KOTOR 2
//! install.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Arc;

use net::handshake::Refusal;
use record::ModManifest;
use sim::combat::Sheet;
use sim::hooks::{Hooks, ModHooks};
use sim::{
    Level, Recorder, Recording, SimWorld, StepReason, TickInput, TickRate, WorldConfig, step,
};
use sim_core::hooks::wasm::{MOST_INIT_NUMBERS, init_numbers, put_init_numbers};
use sim_core::hooks::{DamageCtx, DamageHook, DamageMod, DeliveryKind, LastingView, SourceKind};
use wasm_host::{Guest, GuestHandle, Host, WasmDamageHook, validate};

/// The power's row of Sith Bleed on a clean KOTOR 2 install.
const ROW: u16 = 282;

/// The sample mod's module, built once per run, or `None` where it cannot be
/// built.
fn sith_bleed_bytes() -> Option<Vec<u8>> {
    static BUILT: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    let dir = BUILT
        .get_or_init(|| {
            approved_tests::build_wasm(
                &approved_tests::workspace().join("samples/mods/sith-bleed/wasm"),
                &PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("wasm-mods"),
            )
        })
        .as_ref()?;
    Some(std::fs::read(dir.join("sith_bleed.wasm")).expect("the built module"))
}

/// The module loaded with the init numbers `numbers`.
fn loaded(host: &Host, bytes: &[u8], numbers: &[f64]) -> GuestHandle {
    let validated = validate("sith-bleed", bytes).expect("the sample's module is valid");
    assert_eq!(validated.hooks(), ["kjk_on_damage"]);
    GuestHandle::new(Guest::load_with(host, &validated, numbers).expect("the module loads"))
}

/// The native copy of the hook, as `sith_bleed_probes` registers it.
fn native(bonus: u32, row: u16) -> impl DamageHook {
    move |ev: &DamageCtx, effects: &[LastingView], acc: &mut DamageMod| {
        if ev.delivery == DeliveryKind::Lightsaber
            && effects.iter().any(|lasting| lasting.spell == row)
        {
            acc.scale_percent(100 + bonus);
        }
    }
}

/// A hit's inputs: how it was struck, its damage, the power rows of the
/// target's running effects, and the factor earlier hooks left.
type Hit = (DeliveryKind, i32, &'static [u16], u32);

const HITS: [Hit; 8] = [
    (DeliveryKind::Lightsaber, 1234, &[ROW], 1000),
    (DeliveryKind::Lightsaber, 1234, &[], 1000),
    (DeliveryKind::Lightsaber, 900, &[5, ROW, 9], 2000),
    (DeliveryKind::Lightsaber, 0, &[ROW - 1, ROW + 1], 1000),
    (DeliveryKind::Lightsaber, i32::MAX, &[ROW; 126], 4000),
    (DeliveryKind::Blaster, 1234, &[ROW], 1000),
    (DeliveryKind::Melee, 500, &[ROW], 1000),
    (DeliveryKind::None, 400, &[ROW], 1000),
];

/// The init numbers the module is loaded with: the rule `saber_bonus` and
/// the row, as the host passes them, and the bonus and the row the native
/// hook gets for the same numbers. A number the host did not find is NaN.
const NUMBERS: [([f64; 2], (u32, u16)); 3] = [
    ([10.0, 282.0], (10, ROW)),
    ([25.0, 5.0], (25, 5)),
    ([f64::NAN, f64::NAN], (0, u16::MAX)),
];

/// The outputs of the module's damage hook for every hit of `HITS` with
/// each of `NUMBERS`, as text, after checking each against the native hook.
fn outputs(host: &Host, bytes: &[u8]) -> String {
    let mut out = String::new();
    for (numbers, (bonus, row)) in NUMBERS {
        let handle = loaded(host, bytes, &numbers);
        let wasm = WasmDamageHook::new(&handle).expect("the module exports the damage hook");
        let native = native(bonus, row);
        for (delivery, damage, spells, before) in HITS {
            let ctx = DamageCtx {
                now_ms: 40_000,
                attacker: 3,
                target: 4,
                damage,
                source: SourceKind::Weapon,
                delivery,
                damage_type: 1,
            };
            let effects: Vec<LastingView> = spells
                .iter()
                .map(|&spell| LastingView {
                    until: 52_000,
                    by: 3,
                    spell,
                    ..LastingView::default()
                })
                .collect();
            let start = DamageMod {
                scale_permille: before,
                ..DamageMod::default()
            };
            let (mut from_wasm, mut from_native) = (start, start);
            wasm.on_damage(&ctx, &effects, &mut from_wasm);
            native.on_damage(&ctx, &effects, &mut from_native);
            assert_eq!(
                from_wasm, from_native,
                "numbers {numbers:?}, hit {delivery:?} {damage} {spells:?} {before}"
            );
            let fuel = handle.with(|guest| guest.fuel_used());
            writeln!(
                out,
                "{numbers:?} {delivery:?} {damage} {} {before} -> {from_wasm:?} fuel {fuel}",
                spells.len()
            )
            .expect("a string takes any text");
        }
        assert_eq!(
            handle.faults(),
            0,
            "the module faulted: {:?}",
            handle.last_fault()
        );
    }
    out
}

/// Sith Bleed's module makes the same outputs as the native copy of its
/// hook for a fixed table of hits and init numbers. The outputs, the fuel
/// of each call and the module's bytes have pinned digests on every
/// system. The workflow `wasm-determinism` runs this on Linux, Windows and
/// macOS and compares the digests that it writes to `KJK_WASM_MOD_DIGESTS`.
/// (proposed 2026-12-05, awaiting approval)
#[test]
fn sith_bleed_module_matches_the_native_hook() {
    const OUTPUTS: &str = "ec0c39c4471f97628f373e9029ff68cde6871634d99955abf2ac6f5238e23154";
    const BINARY: &str = "b728861efd7ba893ea7edd69a6c3b422b3bb5fbe116a775e36b8f3428699cd8c";
    let Some(bytes) = sith_bleed_bytes() else {
        return;
    };
    let host = Host::with_cache(None).expect("the WASM engine");
    let outputs = outputs(&host, &bytes);
    let binary = blake3::hash(&bytes).to_hex().to_string();
    let digests = format!(
        "outputs {}\nbinary {binary}\n{outputs}",
        blake3::hash(outputs.as_bytes()).to_hex()
    );
    print!("{digests}");
    if let Ok(path) = std::env::var("KJK_WASM_MOD_DIGESTS") {
        std::fs::write(&path, &digests).expect("the digest file is written");
    }
    assert_eq!(
        blake3::hash(outputs.as_bytes()).to_hex().as_str(),
        OUTPUTS,
        "the outputs:\n{outputs}"
    );
    assert_eq!(
        binary,
        BINARY,
        "the module's bytes, {} of them",
        bytes.len()
    );
}

/// The init numbers a host writes at the start of a module's I/O buffer
/// read back the same, NaN included, and past `MOST_INIT_NUMBERS` the rest
/// are left out. (proposed 2026-12-05, awaiting approval)
#[test]
fn init_numbers_read_back() {
    let many: Vec<f64> = (0..MOST_INIT_NUMBERS + 3).map(|n| n as f64 * 0.5).collect();
    let cases: [&[f64]; 4] = [&[], &[10.0, 282.0], &[f64::NAN, -0.0, f64::INFINITY], &many];
    for numbers in cases {
        let mut buffer = [0xAB; sim_core::hooks::wasm::IO_BYTES];
        put_init_numbers(&mut buffer, numbers);
        let read: Vec<u64> = init_numbers(&buffer).map(f64::to_bits).collect();
        let kept: Vec<u64> = numbers
            .iter()
            .take(MOST_INIT_NUMBERS)
            .map(|n| n.to_bits())
            .collect();
        assert_eq!(read, kept, "{} numbers", numbers.len());
    }
    assert_eq!(record::MOST_WASM_NUMBERS, MOST_INIT_NUMBERS);
}

/// The start of every `mod.toml` in `WASM_SECTIONS`.
const HEAD: &str = "[mod]\nid = \"sith-bleed\"\nname = \"Sith Bleed\"\nversion = \"0.1.0\"\ngame = \"tsl\"\nengine_api = \"0.1\"\n\n";

/// A `mod.toml` after `HEAD`, and the words of its refusal (`None` for one
/// that reads).
const WASM_SECTIONS: [(&str, Option<&str>); 12] = [
    (
        "[capabilities]\nwasm = true\n[wasm]\nmodule = \"bleed.wasm\"\nrules = [\"saber_bonus\"]\nrows = [\"Spells.SITH_BLEED\"]\n[wasm.hooks]\nkjk_tick = 5\nkjk_on_damage = -1\n",
        None,
    ),
    ("[capabilities]\nwasm = true\n", Some("no `[wasm]` section")),
    (
        "[wasm]\nmodule = \"bleed.wasm\"\n[wasm.hooks]\nkjk_on_damage = 0\n",
        Some("`capabilities.wasm` is not true"),
    ),
    (
        "[capabilities]\nwasm = true\n[wasm]\nmodule = \"../bleed.wasm\"\n[wasm.hooks]\nkjk_on_damage = 0\n",
        Some("inside the mod's folder"),
    ),
    (
        "[capabilities]\nwasm = true\n[wasm]\nmodule = \"/bleed.wasm\"\n[wasm.hooks]\nkjk_on_damage = 0\n",
        Some("inside the mod's folder"),
    ),
    (
        "[capabilities]\nwasm = true\n[wasm]\nmodule = \"bleed.dll\"\n[wasm.hooks]\nkjk_on_damage = 0\n",
        Some("must be a `.wasm` file"),
    ),
    (
        "[capabilities]\nwasm = true\n[wasm]\nmodule = \"bleed.wasm\"\n",
        Some("must be a table of hook functions"),
    ),
    (
        "[capabilities]\nwasm = true\n[wasm]\nmodule = \"bleed.wasm\"\n[wasm.hooks]\n",
        Some("lists no hook function"),
    ),
    (
        "[capabilities]\nwasm = true\n[wasm]\nmodule = \"bleed.wasm\"\n[wasm.hooks]\nkjk_on_hit = 0\n",
        Some("unknown hook function `kjk_on_hit`"),
    ),
    (
        "[capabilities]\nwasm = true\n[wasm]\nmodule = \"bleed.wasm\"\n[wasm.hooks]\nkjk_on_damage = \"first\"\n",
        Some("must be an integer priority"),
    ),
    (
        "[capabilities]\nwasm = true\n[wasm]\nmodule = \"bleed.wasm\"\nrows = [\"SITH_BLEED\"]\n[wasm.hooks]\nkjk_on_damage = 0\n",
        Some("must be a table and a label"),
    ),
    (
        "[capabilities]\nwasm = true\n[wasm]\nmodule = \"bleed.wasm\"\nfile = \"x\"\n[wasm.hooks]\nkjk_on_damage = 0\n",
        Some("unknown key `file`"),
    ),
];

/// A `mod.toml`'s `[wasm]` section reads, with its hooks in the order of
/// `record::WASM_HOOKS` and its rows' tables in lower case. Each mistake in
/// `WASM_SECTIONS` is refused with words that name it. (proposed
/// 2026-12-05, awaiting approval)
#[test]
fn wasm_sections_are_read_or_refused() {
    for (body, refusal) in WASM_SECTIONS {
        let read = ModManifest::from_toml(&format!("{HEAD}{body}"));
        match refusal {
            None => {
                let wasm = read
                    .expect("the manifest reads")
                    .wasm
                    .expect("a `[wasm]` section");
                assert_eq!(wasm.module, "bleed.wasm");
                assert_eq!(
                    wasm.hooks,
                    [
                        ("kjk_on_damage".to_string(), -1),
                        ("kjk_tick".to_string(), 5)
                    ]
                );
                assert_eq!(wasm.rules, ["saber_bonus"]);
                assert_eq!(
                    wasm.rows,
                    [("spells".to_string(), "SITH_BLEED".to_string())]
                );
            }
            Some(words) => {
                let why = read.err().unwrap_or_else(|| panic!("{body} reads"));
                assert!(why.contains(words), "{body}: {why}");
            }
        }
    }
}

/// A level's mods with no hooks and the profile digest `0`.
struct Profiled([u8; 32]);

impl ModHooks for Profiled {
    fn hooks(&self) -> Hooks {
        Hooks::default()
    }

    fn digest(&self) -> [u8; 32] {
        self.0
    }
}

/// The arena, built with the profile of digest `digest`, or without one.
fn arena(digest: Option<u8>) -> Level {
    Level::arena().with_mods(digest.map(|byte| Arc::new(Profiled([byte; 32])) as Arc<dyn ModHooks>))
}

/// 30 ticks of the arena built with the profile `digest`, recorded.
fn recorded(digest: Option<u8>) -> Recording {
    let level = arena(digest);
    let cfg = WorldConfig {
        seed: 7,
        seats: 1,
        wanderers: 0,
        spawn: [0.0; 3],
        yaw: 90.0,
        sheet: Sheet::dev_soldier(),
        guests: sim::Guests::Avatars,
    };
    let mut world = SimWorld::new(cfg, level.clone()).expect("the arena");
    let rate = TickRate::default();
    let start = world.snapshot();
    let mut recorder = Recorder::new(rate.hz(), start.clone(), &level, 10, world.stance_ids());
    let input = TickInput::default();
    let mut last = start;
    for tick in last.tick + 1..=last.tick + 30 {
        last = step(
            &mut world,
            tick,
            &input,
            rate.msec(tick),
            StepReason::Authority,
        );
        recorder.record(rate.msec(tick), &input, &last);
    }
    recorder.finish(&last)
}

/// The profile a recording was made with, the profile of the level it is
/// replayed in, and the words of the refusal (`None` when it replays).
const REPLAYS: [(Option<u8>, Option<u8>, Option<&str>); 5] = [
    (None, None, None),
    (Some(1), Some(1), None),
    (Some(1), Some(2), Some("made with the mod profile 0101")),
    (
        Some(1),
        None,
        Some("this level was built with no mod profile"),
    ),
    (None, Some(2), Some("made with no mod profile")),
];

/// A recording names the digest of the profile its level was built with,
/// and still does after it is written and read back. A recording made
/// without a profile is written as it was before profiles were recorded:
/// the same bytes as one whose profile is not known. A replay in a level
/// built with another profile, or without the recording's, stops before
/// the first step and says why. (proposed 2026-12-05, awaiting approval)
#[test]
fn recordings_name_their_profile() {
    for (made, played, refusal) in REPLAYS {
        let recording = recorded(made);
        let bytes = recording.encode();
        let read = Recording::decode(&bytes).expect("the recording reads back");
        assert_eq!(read.profile, Some(made.map(|byte| [byte; 32])), "{made:?}");
        if made.is_none() {
            let unknown = Recording {
                profile: None,
                ..recording.clone()
            };
            assert_eq!(
                unknown.encode(),
                bytes,
                "a recording without a profile has the old bytes"
            );
        }
        let replayed = read.play(&arena(played));
        match refusal {
            None => assert_eq!(
                replayed.map(|end| end.hash()),
                Ok(read.end),
                "{made:?} in {played:?}"
            ),
            Some(words) => {
                let why = replayed
                    .err()
                    .and_then(|divergence| divergence.reason)
                    .unwrap_or_else(String::new);
                assert!(why.contains(words), "{made:?} in {played:?}: {why}");
            }
        }
    }
}

/// Groups of a refusal of a peer's game data, and the sentence that names
/// them.
const REFUSALS: [(&[&str], &str); 3] = [
    (
        &["wasm/sith-bleed"],
        "The WASM module of the mod sith-bleed differs.",
    ),
    (
        &["profile", "wasm/sith-bleed"],
        "The mod profile and WASM module of the mod sith-bleed differ.",
    ),
    (
        &["Override", "wasm/a", "wasm/b"],
        "The Override folder, WASM module of the mod a and WASM module of the mod b differ.",
    ),
];

/// A co-op host's refusal of a peer whose WASM modules differ names each
/// mod whose module differs. (proposed 2026-12-05, awaiting approval)
#[test]
fn refusals_name_the_mods_module() {
    for (groups, sentence) in REFUSALS {
        let refusal = Refusal::GameData {
            game: "tsl".to_string(),
            groups: groups.iter().map(ToString::to_string).collect(),
        };
        let text = refusal.to_string();
        assert!(text.contains(sentence), "{groups:?}: {text}");
    }
}
