//! The firewall of the sim's core crate (`docs/SIM.md`, section "The core
//! crate"). `sim_core` may depend only on `bevy_ecs`, `blake3` and
//! `mod_abi`.
//!
//! The tests read `crates/sim_core/Cargo.toml` as text. They do not run
//! `cargo metadata`, because a Cargo command started inside `cargo test`
//! waits for the lock that the outer Cargo holds.

use rules::audit::{SIM_CORE_MANIFEST, foreign_core_dependencies};

/// The real manifest of `sim_core` names no dependency other than
/// `bevy_ecs`, `blake3` and `mod_abi`.
#[test]
fn sim_core_depends_only_on_bevy_ecs_blake3_and_mod_abi() {
    let path = approved_tests::workspace().join(SIM_CORE_MANIFEST);
    let manifest = std::fs::read_to_string(&path).expect("sim_core's manifest is readable");
    assert_eq!(
        foreign_core_dependencies(&manifest),
        Vec::<String>::new(),
        "sim_core may depend only on bevy_ecs, blake3 and mod_abi"
    );
}

/// The check finds a foreign dependency in every form a manifest can write
/// one, and lets the three allowed ones pass in each form.
#[test]
fn firewall_finds_a_dependency_in_every_table() {
    const ALLOWED: &str = "[dependencies]\nbevy_ecs.workspace = true\nblake3 = \"1\"\nmod_abi = { path = \"../mod_abi\" }\n";
    let cases = [
        ("[dependencies]\ncollision.workspace = true\n", "collision"),
        ("[dependencies]\nrules = { path = \"../rules\" }\n", "rules"),
        ("[dependencies]\n\"sim\" = \"0\"\n", "sim"),
        ("[dependencies.glam]\nversion = \"0.33\"\n", "glam"),
        ("[build-dependencies]\nbumps.workspace = true\n", "bumps"),
        (
            "[dev-dependencies]\nfmt_odyssey.workspace = true\n",
            "fmt_odyssey",
        ),
        (
            "[target.'cfg(windows)'.dependencies]\nscript_ncs.workspace = true\n",
            "script_ncs",
        ),
    ];
    assert_eq!(foreign_core_dependencies(ALLOWED), Vec::<String>::new());
    for (table, name) in cases {
        let manifest = format!("{ALLOWED}\n[lints]\nworkspace = true\n\n{table}");
        assert_eq!(
            foreign_core_dependencies(&manifest),
            vec![name.to_string()],
            "the dependency in {table:?}"
        );
    }
}
