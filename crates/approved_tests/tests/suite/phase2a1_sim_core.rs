//! The sim's core crate (`docs/SIM.md`, section "The core crate").
//!
//! The firewall tests read each manifest in `rules::audit::FIREWALLS` as
//! text. They do not run `cargo metadata`, because a Cargo command started
//! inside `cargo test` waits for the lock that the outer Cargo holds. The
//! other tests check the errors of `ByteReader` and of `SimRng::decode`.

use rules::audit::{FIREWALLS, WORKSPACE_MANIFEST, foreign_dependencies};
use sim_core::SimRng;
use sim_core::wire::{ByteReader, DecodeError, Writer};

fn read(path: &str) -> String {
    let path = approved_tests::workspace().join(path);
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// Two manifests (the crate's and the workspace's, or the firewall's crate
/// and the crate's), and the foreign dependency with its line, if any.
type Case = (&'static str, &'static str, Option<(&'static str, usize)>);

/// The foreign dependencies as pairs of name and line, for short cases.
fn foreign(manifest: &str, workspace: &str, allowed: &[&str]) -> Vec<(String, usize)> {
    foreign_dependencies(manifest, workspace, allowed)
        .unwrap_or_else(|error| panic!("{manifest:?} parses: {error}"))
        .into_iter()
        .map(|dependency| (dependency.name, dependency.line))
        .collect()
}

/// The real manifest of every crate with a firewall names only the
/// dependencies its firewall allows.
#[test]
fn firewalled_crates_name_only_allowed_dependencies() {
    approved_tests::init_stage_plugins();
    let workspace = read(WORKSPACE_MANIFEST);
    for firewall in FIREWALLS {
        assert_eq!(
            foreign_dependencies(&read(firewall.manifest), &workspace, firewall.allowed),
            Ok(Vec::new()),
            "{} may depend only on {:?}",
            firewall.manifest,
            firewall.allowed
        );
    }
}

/// `sim_core` may depend only on `mod_abi`, and `mod_abi` may depend on
/// nothing. Each firewall lets its allowed crates pass and refuses any other
/// crate, also one that `sim_core` itself may name.
#[test]
fn sim_core_and_mod_abi_firewalls() {
    approved_tests::init_stage_plugins();
    let allowed = |manifest: &str| {
        FIREWALLS
            .iter()
            .find(|firewall| firewall.manifest == manifest)
            .unwrap_or_else(|| panic!("{manifest} has a firewall"))
            .allowed
    };
    const SIM_CORE: &str = "crates/sim_core/Cargo.toml";
    const MOD_ABI: &str = "crates/mod_abi/Cargo.toml";
    assert_eq!(allowed(SIM_CORE), &["mod_abi"]);
    assert_eq!(allowed(MOD_ABI), &[] as &[&str]);
    let cases: [Case; 6] = [
        (SIM_CORE, "[dependencies]\nmod_abi.workspace = true\n", None),
        (
            SIM_CORE,
            "[dependencies]\nmod_abi.workspace = true\nbevy_ecs.workspace = true\n",
            Some(("bevy_ecs", 3)),
        ),
        (
            SIM_CORE,
            "[dependencies]\nmod_abi = { package = \"sim\", path = \"../sim\" }\n",
            Some(("sim", 2)),
        ),
        (MOD_ABI, "[dependencies]\n", None),
        (
            MOD_ABI,
            "[dependencies]\nsim_core.workspace = true\n",
            Some(("sim_core", 2)),
        ),
        (
            MOD_ABI,
            "[dev-dependencies]\nmod_abi_helper = \"1\"\n",
            Some(("mod_abi_helper", 2)),
        ),
    ];
    for (manifest, text, expected) in cases {
        let expected: Vec<(String, usize)> = expected
            .into_iter()
            .map(|(name, line)| (name.to_string(), line))
            .collect();
        assert_eq!(
            foreign(text, "", allowed(manifest)),
            expected,
            "{manifest}: {text:?}"
        );
    }
}

/// The check finds a foreign dependency in every form a manifest can write
/// one, with the line that names it. The allowed crate `blake3` passes
/// unless a `package` key renames another crate to it.
#[test]
fn firewall_finds_a_dependency_in_every_form() {
    approved_tests::init_stage_plugins();
    const ALLOWED: &[&str] = &["blake3"];
    const RENAMING_WORKSPACE: &str =
        "[workspace.dependencies]\nblake3 = { package = \"rules\", path = \"crates/rules\" }\n";
    let cases: [Case; 17] = [
        ("[dependencies]\nblake3 = \"1\"\n", "", None),
        ("[dependencies]\nblake3.workspace = true\n", "", None),
        (
            "[dependencies]\ncollision.workspace = true\n",
            "",
            Some(("collision", 2)),
        ),
        (
            "[dependencies]\nrules = { path = \"../rules\" }\n",
            "",
            Some(("rules", 2)),
        ),
        ("[dependencies]\n\"sim\" = \"0\"\n", "", Some(("sim", 2))),
        (
            "[dependencies.glam]\nversion = \"0.33\"\n",
            "",
            Some(("glam", 1)),
        ),
        (
            "[build-dependencies]\nbumps.workspace = true\n",
            "",
            Some(("bumps", 2)),
        ),
        (
            "[build_dependencies]\nbumps = \"0\"\n",
            "",
            Some(("bumps", 2)),
        ),
        (
            "[dev-dependencies]\nfmt_odyssey = \"0\"\n",
            "",
            Some(("fmt_odyssey", 2)),
        ),
        (
            "[dev_dependencies]\nfmt_odyssey = \"0\"\n",
            "",
            Some(("fmt_odyssey", 2)),
        ),
        (
            "[target.'cfg(windows)'.dependencies]\nscript_ncs.workspace = true\n",
            "",
            Some(("script_ncs", 2)),
        ),
        // The bypasses of the old line scanner, from the review of #1044.
        (
            "[dependencies]\nblake3 = { package = \"rules\", path = \"../rules\" }\n",
            "",
            Some(("rules", 2)),
        ),
        (
            "dependencies.rules.workspace = true\n",
            "",
            Some(("rules", 1)),
        ),
        (
            "[target.'cfg(all())']\ndependencies.rules = { path = \"../rules\" }\n",
            "",
            Some(("rules", 2)),
        ),
        (
            "[dependencies . rules]\npath = \"../rules\"\n",
            "",
            Some(("rules", 1)),
        ),
        (
            "[\"dependencies\"]\nrules = \"1\"\n",
            "",
            Some(("rules", 2)),
        ),
        (
            "[package]\nname = \"x\"\n\n[dependencies]\nblake3.workspace = true\n",
            RENAMING_WORKSPACE,
            Some(("rules", 5)),
        ),
    ];
    for (manifest, workspace, expected) in cases {
        let expected: Vec<(String, usize)> = expected
            .into_iter()
            .map(|(name, line)| (name.to_string(), line))
            .collect();
        assert_eq!(
            foreign(manifest, workspace, ALLOWED),
            expected,
            "{manifest:?}"
        );
    }
}

/// A manifest that is not valid TOML, or whose dependency or target table
/// is not a table, fails the check instead of passing it.
#[test]
fn firewall_refuses_what_it_cannot_read() {
    approved_tests::init_stage_plugins();
    for manifest in [
        "[dependencies\nrules = \"1\"\n",
        "dependencies = 5\n",
        "target = 1\n",
    ] {
        assert!(
            foreign_dependencies(manifest, "", &[]).is_err(),
            "{manifest:?} is refused"
        );
    }
    assert!(foreign_dependencies("", "[workspace", &[]).is_err());
}

/// Every error of `ByteReader` names the format and the place.
#[test]
fn byte_reader_reports_each_error() {
    approved_tests::init_stage_plugins();
    const FORMAT: &str = "test";
    let mut out = Writer::default();
    out.bytes(b"KJKT");
    out.u32(3);
    out.section(&[0xff, 0xfe]);
    let bytes = out.0;
    type Read = fn(&mut ByteReader) -> Result<(), DecodeError>;
    let cases: [(&str, Read, DecodeError); 6] = [
        (
            "wrong signature",
            |input| input.header(b"KJKX", 3),
            DecodeError::Signature {
                format: FORMAT,
                found: *b"KJKT",
            },
        ),
        (
            "version too new",
            |input| input.check(b"KJKT", 1, 2).map(|_| ()),
            DecodeError::Version {
                format: FORMAT,
                found: 3,
            },
        ),
        (
            "text not UTF-8",
            |input| {
                input.header(b"KJKT", 3)?;
                input.string().map(|_| ())
            },
            DecodeError::Invalid {
                format: FORMAT,
                what: "text (not UTF-8)",
                at: 8,
            },
        ),
        (
            "read past the end",
            |input| input.take(15).map(|_| ()),
            DecodeError::Truncated {
                format: FORMAT,
                needed: 15,
                len: 14,
            },
        ),
        (
            "length past usize",
            |input| {
                input.u8()?;
                input.take(usize::MAX).map(|_| ())
            },
            DecodeError::Truncated {
                format: FORMAT,
                needed: usize::MAX,
                len: 14,
            },
        ),
        (
            "bytes left over",
            |input| {
                input.header(b"KJKT", 3)?;
                input.u32()?;
                Ok(())
            },
            DecodeError::Trailing {
                format: FORMAT,
                extra: 2,
            },
        ),
    ];
    for (what, read, expected) in cases {
        let mut input = ByteReader::new(FORMAT, &bytes);
        let result = read(&mut input).and_then(|()| input.finish());
        assert_eq!(result, Err(expected), "{what}");
    }
    let mut input = ByteReader::new(FORMAT, &bytes);
    assert_eq!(input.check(b"KJKT", 1, 3), Ok(3));
}

/// `SimRng::decode` reads back what `encode` wrote, and refuses an even
/// stream and a short input.
#[test]
fn sim_rng_decodes_what_it_encodes() {
    approved_tests::init_stage_plugins();
    let mut rng = SimRng::new(7, 3);
    rng.next_u32();
    let mut out = Writer::default();
    rng.encode(&mut out);
    let mut input = ByteReader::new("rng", &out.0);
    assert_eq!(SimRng::decode(&mut input), Ok(rng));
    assert_eq!(input.finish(), Ok(()));

    let mut even = out.0.clone();
    even[8] &= !1;
    assert_eq!(
        SimRng::decode(&mut ByteReader::new("rng", &even)),
        Err(DecodeError::Invalid {
            format: "rng",
            what: "rng stream (even)",
            at: 0,
        })
    );
    assert_eq!(
        SimRng::decode(&mut ByteReader::new("rng", &out.0[..15])),
        Err(DecodeError::Truncated {
            format: "rng",
            needed: 16,
            len: 15,
        })
    );
}
