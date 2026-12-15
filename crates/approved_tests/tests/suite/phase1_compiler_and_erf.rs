use std::sync::Arc;

use fmt_odyssey::ResType;
use fmt_odyssey::erf::{Erf, ErfKind, write as erf_write};
use fmt_odyssey::ncs::Ncs;
use script_ncs::catalog::{Catalog, Routine};
use script_ncs::compile::compile;
use script_ncs::vm::{self, Host, ObjectId, Program, Routines, Value};

#[test]
fn erf_write_roundtrip_and_validation() {
    approved_tests::init_stage_plugins();
    let payload_ncs = b"NCS V1.0\x42\x00\x00\x00\x00\x08\x20\x00".to_vec();
    let payload_2da = b"2DA V2.0\r\n\r\n\tlabel\t\r\n0\tcustom_power\t\r\n".to_vec();
    let payload_utc = vec![0x47, 0x46, 0x46, 0x20, 0x56, 0x33, 0x2e, 0x32, 1, 2, 3, 4];

    let resources = vec![
        ("Mod_Script".to_string(), ResType::NCS, payload_ncs.clone()),
        ("spells".to_string(), ResType::TWO_DA, payload_2da.clone()),
        ("c_custom01".to_string(), ResType::UTC, payload_utc.clone()),
    ];

    for kind in [ErfKind::Erf, ErfKind::Mod, ErfKind::Sav, ErfKind::Hak] {
        let bytes_a = erf_write(kind, &resources).expect("erf_write succeeds");
        let bytes_b = erf_write(kind, &resources).expect("deterministic erf_write");
        assert_eq!(
            bytes_a, bytes_b,
            "erf_write must be deterministic for {kind:?}"
        );

        let parsed = Erf::parse(&bytes_a).expect("Erf::parse roundtrip");
        assert_eq!(parsed.kind, kind);
        assert_eq!(parsed.entries.len(), 3);

        assert_eq!(parsed.entries[0].resref, "mod_script");
        assert_eq!(parsed.entries[0].restype, ResType::NCS);
        let s0 = parsed.entries[0].offset as usize;
        let e0 = s0 + parsed.entries[0].size as usize;
        assert_eq!(&bytes_a[s0..e0], payload_ncs.as_slice());

        assert_eq!(parsed.entries[1].resref, "spells");
        assert_eq!(parsed.entries[1].restype, ResType::TWO_DA);
        let s1 = parsed.entries[1].offset as usize;
        let e1 = s1 + parsed.entries[1].size as usize;
        assert_eq!(&bytes_a[s1..e1], payload_2da.as_slice());

        assert_eq!(parsed.entries[2].resref, "c_custom01");
        assert_eq!(parsed.entries[2].restype, ResType::UTC);
        let s2 = parsed.entries[2].offset as usize;
        let e2 = s2 + parsed.entries[2].size as usize;
        assert_eq!(&bytes_a[s2..e2], payload_utc.as_slice());
    }

    // Error handling: empty, NUL-containing, overlong, non-ASCII resref, restype > u16, duplicate (resref, restype).
    assert!(erf_write(ErfKind::Mod, &[("".to_string(), ResType::NCS, vec![])]).is_err());
    assert!(erf_write(ErfKind::Mod, &[("ab\0x".to_string(), ResType::NCS, vec![])]).is_err());
    assert!(
        erf_write(
            ErfKind::Mod,
            &[("resref_longer_than_16".to_string(), ResType::NCS, vec![])]
        )
        .is_err()
    );
    assert!(erf_write(ErfKind::Mod, &[("café".to_string(), ResType::NCS, vec![])]).is_err());
    assert!(
        erf_write(
            ErfKind::Mod,
            &[(
                "valid".to_string(),
                ResType(u32::from(u16::MAX) + 1),
                vec![]
            )]
        )
        .is_err()
    );
    assert!(
        erf_write(
            ErfKind::Mod,
            &[
                ("SameName".to_string(), ResType::UTC, vec![1]),
                ("samename".to_string(), ResType::UTC, vec![2]),
            ]
        )
        .is_err()
    );
    // Same resref with different restypes is valid.
    assert!(
        erf_write(
            ErfKind::Mod,
            &[
                ("shared".to_string(), ResType::UTC, vec![1]),
                ("shared".to_string(), ResType::NCS, vec![2]),
            ]
        )
        .is_ok()
    );
}

#[test]
fn script_ncs_compile_and_run_mod_power_snippet() {
    approved_tests::init_stage_plugins();
    #[derive(Default)]
    struct CaptureHost {
        calls: Vec<(String, ObjectId, Vec<Value>)>,
    }

    impl Host for CaptureHost {
        fn action(
            &mut self,
            routine: &Routine,
            caller: ObjectId,
            args: Vec<Value>,
        ) -> Result<Value, String> {
            self.calls.push((routine.name.clone(), caller, args));
            Ok(Value::Int(0))
        }
    }

    let catalog_src = "\
void ApplyPowerRow(int nRow, int nAmount);
";
    let catalog = Arc::new(Catalog::parse(catalog_src).expect("parse minimal nwscript catalog"));
    let routines = Routines::new(Arc::clone(&catalog));

    // Simulates a post-TSLPatcher `#2DAMEMORY1#`-substituted `.nss` power script + include.
    let include_src = b"const int MY_POWER_ROW = 217;\n".to_vec();
    let source = b"\
#include \"mod_power_rows\"
void main() {
    ApplyPowerRow(MY_POWER_ROW, 42);
}
";
    let read_include =
        |name: &str| -> Option<Vec<u8>> { (name == "mod_power_rows").then(|| include_src.clone()) };

    let compiled =
        compile("k_mod_power", source, &read_include, &catalog).expect("compile mod .nss snippet");
    let raw_bytes = compiled.write();
    let reparsed = Ncs::parse(&raw_bytes).expect("parse compiled .ncs bytes");
    let program = Program::new(reparsed);

    let mut host = CaptureHost::default();
    let caller = ObjectId(7);
    vm::run(&program, &routines, caller, &mut host).expect("execute compiled mod script");

    assert_eq!(host.calls.len(), 1);
    assert_eq!(host.calls[0].0, "ApplyPowerRow");
    assert_eq!(host.calls[0].1, caller);
    assert_eq!(host.calls[0].2, vec![Value::Int(217), Value::Int(42)]);
}

fn minimal_catalog() -> Arc<Catalog> {
    Arc::new(
        Catalog::parse(
            "\
void RecordInt(int nVal);
void RecordStr(string sVal);
",
        )
        .expect("parse test catalog"),
    )
}

fn compile_ok(source: &[u8], read: &dyn Fn(&str) -> Option<Vec<u8>>) -> Vec<Value> {
    #[derive(Default)]
    struct CaptureHost {
        values: Vec<Value>,
    }

    impl Host for CaptureHost {
        fn action(
            &mut self,
            _routine: &Routine,
            _caller: ObjectId,
            args: Vec<Value>,
        ) -> Result<Value, String> {
            self.values.extend(args);
            Ok(Value::Int(0))
        }
    }

    let catalog = minimal_catalog();
    let routines = Routines::new(Arc::clone(&catalog));
    let compiled = compile("test_script", source, read, &catalog).expect("expected compile ok");
    let reparsed = Ncs::parse(&compiled.write()).expect("parse compiled .ncs");
    let program = Program::new(reparsed);
    let mut host = CaptureHost::default();
    vm::run(&program, &routines, ObjectId(1), &mut host).expect("run compiled script");
    host.values
}

#[test]
fn script_ncs_rejects_duplicate_and_self_containing_structs() {
    approved_tests::init_stage_plugins();
    let catalog = minimal_catalog();
    let none = |_: &str| None;

    let self_struct = b"struct A { int x; }; struct A { struct A y; }; void main() { struct A a; }";
    let err = compile("self_struct", self_struct, &none, &catalog).unwrap_err();
    assert!(
        err.what.contains("struct 'A' declared twice"),
        "unexpected error: {err}"
    );

    let dup_struct = b"struct B { int x; }; struct B { int z; }; void main() {}";
    let err = compile("dup_struct", dup_struct, &none, &catalog).unwrap_err();
    assert!(
        err.what.contains("struct 'B' declared twice"),
        "unexpected error: {err}"
    );
}

#[test]
fn script_ncs_rejects_deep_assignment_choose_and_postfix_chains() {
    approved_tests::init_stage_plugins();
    let catalog = minimal_catalog();
    let none = |_: &str| None;

    // Deep assignment chain: x = x = x = ...
    let mut assign_src = String::from("void main() { int x = 0; ");
    for _ in 0..1000 {
        assign_src.push_str("x = ");
    }
    assign_src.push_str("1; }");
    let err = compile("deep_assign", assign_src.as_bytes(), &none, &catalog).unwrap_err();
    assert!(
        err.what.contains("nested more than"),
        "unexpected error: {err}"
    );

    // Deep ternary chain: 1 ? 1 : 1 ? 1 : ...
    let mut choose_src = String::from("void main() { int x = ");
    for _ in 0..1000 {
        choose_src.push_str("1 ? 1 : ");
    }
    choose_src.push_str("0; }");
    let err = compile("deep_choose", choose_src.as_bytes(), &none, &catalog).unwrap_err();
    assert!(
        err.what.contains("nested more than"),
        "unexpected error: {err}"
    );

    // Deep postfix field chain on RHS and LHS: x.a.a.a...
    let mut rhs_src = String::from("struct S { int a; }; void main() { struct S x; int y = x");
    for _ in 0..300 {
        rhs_src.push_str(".a");
    }
    rhs_src.push_str("; }");
    let err = compile("deep_postfix_rhs", rhs_src.as_bytes(), &none, &catalog).unwrap_err();
    assert!(
        err.what.contains("postfix operations"),
        "unexpected error: {err}"
    );

    let mut lhs_src = String::from("struct S { int a; }; void main() { struct S x; x");
    for _ in 0..5000 {
        lhs_src.push_str(".a");
    }
    lhs_src.push_str(" = 1; }");
    let err = compile("deep_postfix_lhs", lhs_src.as_bytes(), &none, &catalog).unwrap_err();
    assert!(
        err.what.contains("postfix operations"),
        "unexpected error: {err}"
    );
}

#[test]
fn script_ncs_rejects_unbraced_skipped_declarations() {
    approved_tests::init_stage_plugins();
    let catalog = minimal_catalog();
    let none = |_: &str| None;

    let unbraced_cases = [
        b"void main() { if (1) int x = 1; }".as_slice(),
        b"void main() { if (1) {} else int x = 1; }".as_slice(),
        b"void main() { while (0) int x = 1; }".as_slice(),
        b"void main() { for (; 0; ) int x = 1; }".as_slice(),
        b"void main() { do int x = 1; while (0); }".as_slice(),
        b"void main() { switch (1) { case 1: int x = 5; break; case 2: break; } }".as_slice(),
    ];

    for (idx, src) in unbraced_cases.iter().enumerate() {
        let err = compile("unbraced", src, &none, &catalog)
            .expect_err(&format!("case {idx} unexpectedly compiled"));
        assert!(
            err.what.contains("{ ... }"),
            "case {idx} unexpected error: {err}"
        );
    }

    // Braced declarations inside switch/if/while work and keep stack balanced.
    let valid_switch = b"
void main() {
    int n = 2;
    switch (n) {
        case 1: {
            int x = 5;
            RecordInt(x);
            break;
        }
        case 2:
            break;
    }
    RecordInt(n);
}
";
    assert_eq!(compile_ok(valid_switch, &none), vec![Value::Int(2)]);
}

#[test]
fn script_ncs_rejects_duplicate_globals_and_duplicate_switch_default() {
    approved_tests::init_stage_plugins();
    let catalog = minimal_catalog();
    let none = |_: &str| None;

    let dup_global = b"int g = 1; int g = 2; void main() {}";
    let err = compile("dup_global", dup_global, &none, &catalog).unwrap_err();
    assert!(
        err.what.contains("global 'g' declared twice"),
        "unexpected error: {err}"
    );

    let dup_default = b"void main() { switch (1) { default: break; default: break; } }";
    let err = compile("dup_default", dup_default, &none, &catalog).unwrap_err();
    assert!(
        err.what.contains("more than one default"),
        "unexpected error: {err}"
    );
}

#[test]
fn script_ncs_strips_utf8_bom_and_preserves_include_line_numbers() {
    approved_tests::init_stage_plugins();
    let catalog = minimal_catalog();

    // Main file and include file both start with UTF-8 BOM.
    let mut include_with_bom = b"\xEF\xBB\xBF".to_vec();
    include_with_bom.extend_from_slice(b"const int BOM_VAL = 99;\n");

    let mut main_with_bom = b"\xEF\xBB\xBF".to_vec();
    main_with_bom.extend_from_slice(b"#include \"bom_inc\"\nvoid main() { RecordInt(BOM_VAL); }\n");

    let read_inc =
        |name: &str| -> Option<Vec<u8>> { (name == "bom_inc").then(|| include_with_bom.clone()) };
    assert_eq!(compile_ok(&main_with_bom, &read_inc), vec![Value::Int(99)]);

    // Missing include on line 4 reports line 4 (not line 0).
    let missing_inc = b"\n\n// comment on line 3\n#include \"does_not_exist\"\nvoid main() {}\n";
    let err = compile("main_script", missing_inc, &|_| None, &catalog).unwrap_err();
    assert_eq!(err.file, "main_script");
    assert_eq!(err.line, 4, "unexpected error: {err}");
    assert!(err.what.contains("does_not_exist"));
}

#[test]
fn script_ncs_integer_literal_bounds_and_string_hex_escapes() {
    approved_tests::init_stage_plugins();
    let catalog = minimal_catalog();
    let none = |_: &str| None;

    // Overflowing i32 integer literal is rejected.
    let overflow = b"void main() { int x = 5000000000; }";
    assert!(compile("overflow", overflow, &none, &catalog).is_err());

    let pos_i32_min = b"void main() { int x = 2147483648; }";
    assert!(compile("pos_i32_min", pos_i32_min, &none, &catalog).is_err());

    // Negated minimum i32 (-2147483648) is accepted both in expressions and #define.
    let neg_min = b"
#define MIN_DEF -2147483648
void main() {
    int a = -2147483648;
    RecordInt(a);
    RecordInt(MIN_DEF);
}
";
    assert_eq!(
        compile_ok(neg_min, &none),
        vec![Value::Int(i32::MIN), Value::Int(i32::MIN)]
    );

    // `\x+f` must not be parsed as 0x0f; valid `\x0f` still produces byte 0x0f.
    let esc_src = br#"
void main() {
    RecordStr("\x+f");
    RecordStr("\x0f");
}
"#;
    assert_eq!(
        compile_ok(esc_src, &none),
        vec![Value::String("x+f".into()), Value::String("\x0f".into()),]
    );
}
