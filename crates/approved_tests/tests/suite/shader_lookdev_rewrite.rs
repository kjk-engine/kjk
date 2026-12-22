//! The look-dev rewrite of a WESL module's text (`crates/shader_lookdev`,
//! docs/MAIN-SHADER.md, "In a look-dev build"). These are unit tests of a
//! text rewriter: each gives it a small piece of WESL and checks the text it
//! gives back, or the reason it refuses. They moved here from the rewrite's
//! own file when it left the copied `bevy_shader`, since a test of a crate
//! in `crates/` lives only in this crate. Three of them run the rewrite
//! behind the copied shader cache's hook, as the game sets it, and check
//! which pipelines an edit queues. The last two check that an edit after a
//! save that does not parse is compared with the last save that parsed.
//!
//! Proposed 2026-12-16, awaiting approval. The maintainer may approve each
//! test, or ask for the rewrite to be tested another way.

use bevy_asset::{AssetId, uuid::Uuid};
use bevy_shader::{Shader, ShaderCache, ShaderCacheSource, ShaderDefVal, SourceHook};
use shader_lookdev::{
    Edited, Edits, Feature, Features, GlobalDeclarationNode, Lookdev, ModulePath, NumberTable,
    Rewriter, SoftSwitch, numbers_of, soften, without_comments,
};
use std::sync::Arc;
use wesl::syntax::TranslationUnit;

fn lookdev() -> Lookdev {
    Lookdev {
        root: "kjk::main".into(),
        home: "kjk::bindings".into(),
        soft: vec![
            SoftSwitch {
                name: "EDGE".into(),
                test: "(kjk::bindings::params.bits & 1u) != 0u".into(),
                when: None,
            },
            SoftSwitch {
                name: "TRIM".into(),
                test: "(kjk::bindings::params.bits & 2u) != 0u".into(),
                when: None,
            },
        ],
        numbers: None,
    }
}

fn features(on: &[&str]) -> Features {
    let mut features = Features::default();
    for name in on {
        features.flags.insert(name.to_string(), Feature::Enable);
    }
    features
}

/// A rewrite with a table of numbers and no soft switch, which leaves the
/// links of other roots than `kjk::main` as they are.
fn numbered() -> Rewriter {
    let rewriter = Rewriter::new();
    rewriter.set(Some(Lookdev {
        numbers: Some(NumberTable {
            array: "kjk::bindings::values".into(),
            first: 64,
            len: 16 * 1024,
            when: "LOOKDEV".into(),
        }),
        ..lookdev()
    }));
    rewriter
}

fn path(module: &str) -> ModulePath {
    module.parse().expect("a module path")
}

/// `source` rewritten with both soft switches on and the switches `on`.
fn soft(source: &str, on: &[&str]) -> Result<Option<String>, String> {
    let mut on = on.to_vec();
    on.extend(["EDGE", "TRIM"]);
    soften(source, "kjk::main", &lookdev(), &features(&on))
}

#[test]
fn statements_become_run_time_tests() {
    let source = "fn f() -> f32 {\n    var x = 1.0;\n@if(EDGE) {\n    x = 2.0;\n} @else {\n    x = 3.0;\n}\n    return x;\n}\n";
    let text = soft(source, &["EDGE", "TRIM"]).unwrap().unwrap();
    assert_eq!(
        text,
        "fn f() -> f32 {\n    var x = 1.0;\nif (((kjk::bindings::params.bits & 1u) != 0u)) {\n    x = 2.0;\n} else {\n    x = 3.0;\n}\n    return x;\n return f32(); }\n"
    );
    assert_eq!(text.lines().count(), source.lines().count());
    // The result still parses.
    text.parse::<TranslationUnit>().unwrap();
}

#[test]
fn a_switch_whose_test_cannot_be_read_is_off() {
    let mut gated = lookdev();
    gated.soft[0].when = Some("LOOKDEV".into());
    let source = "fn f() -> f32 {\n    var x = 1.0;\n    @if(EDGE) {\n        x = 2.0;\n    }\n    return x;\n}\n";
    let text = soften(source, "kjk::main", &gated, &features(&["EDGE"]))
        .unwrap()
        .unwrap();
    assert!(text.contains("(false)"), "{text}");
    let text = soften(source, "kjk::main", &gated, &features(&["EDGE", "LOOKDEV"]))
        .unwrap()
        .unwrap();
    assert!(text.contains("params.bits & 1u"), "{text}");
}

#[test]
fn block_comments_nest() {
    assert_eq!(without_comments("a /* x /* y */ z */ b"), "a  b");
    assert_eq!(without_comments("a /*/ x */ b"), "a  b");
}

#[test]
fn a_field_is_not_a_local_name() {
    let source = "fn f(colour: vec4<f32>) -> f32 {\n    @if(EDGE) {\n        let a = 1.0;\n    }\n    return colour.a;\n}\n";
    let text = soft(source, &[]).unwrap().unwrap();
    assert!(!text.contains("select("), "{text}");
}

#[test]
fn a_call_in_a_branch_without_else_does_not_move() {
    let source = "fn helper() -> f32 { return 1.0; }\nfn f() -> f32 {\n    @if(EDGE) {\n        let x = helper();\n    }\n    return x;\n}\n";
    let why = soft(source, &[]).unwrap_err();
    assert!(why.contains("every path"), "{why}");
}

#[test]
fn a_matrix_is_not_picked_by_select() {
    let source = "fn f() -> mat2x2<f32> {\n    @if(EDGE) {\n        let m = mat2x2<f32>(1.0, 0.0, 0.0, 1.0);\n    } @else {\n        let m = mat2x2<f32>(2.0, 0.0, 0.0, 2.0);\n    }\n    return m;\n}\n";
    let why = soft(source, &[]).unwrap_err();
    assert!(why.contains("select"), "{why}");
}

#[test]
fn attributes_over_several_lines_keep_the_line_numbers() {
    let source = "fn f() -> f32 {\n    var x = 1.0;\n    @if(\n        EDGE\n    ) {\n        x = 2.0;\n    }\n    @if(\n        TRIM\n    )\n    x = 3.0;\n    return x;\n}\n";
    let text = soft(source, &[]).unwrap().unwrap();
    assert_eq!(text.lines().count(), source.lines().count(), "{text}");
    let source = "fn f() -> f32 {\n    @if(\n        EDGE\n    )\n    let x = 2.0;\n    @else\n    let x = 3.0;\n    return x;\n}\n";
    let text = soft(source, &[]).unwrap().unwrap();
    assert_eq!(text.lines().count(), source.lines().count(), "{text}");
    assert!(
        text.trim_end().ends_with("return x;\n}") || text.contains("    return x;"),
        "{text}"
    );
}

#[test]
fn a_comment_in_a_moved_value_goes() {
    let source = "fn f() -> f32 {\n    @if(EDGE) {\n        let x = 1.0 + // one\n            2.0;\n    } @else {\n        let x = 3.0;\n    }\n    return x;\n}\n";
    let text = soft(source, &[]).unwrap().unwrap();
    assert!(!text.contains("// one"), "{text}");
    text.parse::<TranslationUnit>().unwrap();
}

#[test]
fn a_value_does_not_move_above_a_call_that_may_write_it() {
    let source = "var<private> film: vec2<f32>;\nfn wet() { film = vec2<f32>(1.0); }\nfn f() -> f32 {\n    @if(EDGE) {\n        wet();\n        let x = film.x;\n    } @else {\n        let x = 0.0;\n    }\n    return x;\n}\n";
    let why = soft(source, &[]).unwrap_err();
    assert!(why.contains("calls `wet` before it"), "{why}");
}

#[test]
fn a_value_moves_above_statements_that_only_read_what_it_reads() {
    let source = "fn f(p: vec2<f32>) -> f32 {\n    var out = 0.0;\n    @if(EDGE) {\n        out = p.y;\n        let x = p.x;\n    } @else {\n        let x = 0.0;\n    }\n    return x + out;\n}\n";
    let text = soft(source, &[]).unwrap().unwrap();
    assert!(text.contains("select(0.0, p.x, "), "{text}");
}

#[test]
fn a_loop_variable_is_in_scope() {
    let source = "fn f() -> f32 {\n    var sum = 0.0;\n    for (var i = 0; i < 2; i++) {\n        @if(EDGE) {\n            var i = 5;\n        }\n        sum += f32(i);\n    }\n    return sum;\n}\n";
    let text = soft(source, &[]).unwrap().unwrap();
    assert!(text.contains("select(i, 5, "), "{text}");
}

#[test]
fn a_new_copy_of_an_outer_variable_that_is_written_later_does_not_move() {
    let source = "fn f() -> f32 {\n    var a = 1.0;\n    {\n        @if(EDGE) {\n            var a = 2.0;\n        }\n        a = a + 1.0;\n    }\n    return a;\n}\n";
    let why = soft(source, &[]).unwrap_err();
    assert!(why.contains("falls back"), "{why}");
}

#[test]
fn a_new_copy_of_an_outer_variable_written_after_an_opened_block_does_not_move() {
    let source = "fn f() -> f32 {\n    var a = 1.0;\n    @if(LIT) {\n        @if(EDGE) {\n            var a = 2.0;\n        }\n    }\n    a = a + 1.0;\n    return a;\n}\n";
    let why = soft(source, &["LIT"]).unwrap_err();
    assert!(why.contains("falls back"), "{why}");
}

#[test]
fn a_branch_the_variant_drops_is_not_walked() {
    let source = "fn helper() -> f32 { return 1.0; }\nfn f() -> f32 {\n    @if(HARD) {\n        @if(EDGE) {\n            let x = helper();\n        }\n        let y = x;\n    }\n    return 0.0;\n}\n@if(HARD) {\n    fn g() -> f32 {\n        @if(EDGE) {\n            let z = helper();\n        }\n        return z;\n    }\n}\n";
    let text = soft(source, &[]).unwrap();
    assert!(
        text.as_ref().is_none_or(|text| !text.contains("if (")),
        "{text:?}"
    );
}

#[test]
fn a_rewritten_function_ends_with_a_return() {
    let source = "fn f() -> vec4<f32> {\n@if(EDGE) {\n    return vec4<f32>(1.0);\n}\n@if(!EDGE) {\n    return vec4<f32>(0.0);\n}\n}\n";
    let text = soft(source, &[]).unwrap().unwrap();
    assert!(
        text.trim_end().ends_with(" return vec4<f32>(); }"),
        "{text}"
    );
    assert_eq!(text.lines().count(), source.lines().count());
    text.parse::<TranslationUnit>().unwrap();
}

#[test]
fn other_switches_keep_their_value() {
    let source = "fn f() {\n@if(EDGE && LIT) {\n    g();\n}\n@if(LIT) {\n    h();\n}\n}\n";
    let lit = soft(source, &["EDGE", "LIT"]).unwrap().unwrap();
    assert!(
        lit.contains("if (((kjk::bindings::params.bits & 1u) != 0u)) {"),
        "{lit}"
    );
    assert!(lit.contains("@if(LIT) {"), "{lit}");
    // Off, `LIT` decides the first chain, which WESL then removes.
    let unlit = soft(source, &["EDGE"]).unwrap();
    assert_eq!(unlit, None);
}

#[test]
fn a_single_statement_is_wrapped() {
    let source = "fn f() {\n    var x = 0.0;\n@if(!TRIM) x = 1.0;\n}\n";
    let text = soft(source, &[]).unwrap().unwrap();
    assert!(
        text.contains("if (!(((kjk::bindings::params.bits & 2u) != 0u))) { x = 1.0; }"),
        "{text}"
    );
}

#[test]
fn a_declaration_used_after_becomes_a_select() {
    let source = "fn f() -> f32 {\n@if(EDGE) {\n    let a = 2.0;\n} @else {\n    let a = 3.0;\n}\n    return a;\n}\n";
    let text = soft(source, &[]).unwrap().unwrap();
    assert!(
        text.contains("let a = select(3.0, 2.0, ((kjk::bindings::params.bits & 1u) != 0u));"),
        "{text}"
    );
    assert_eq!(text.lines().count(), source.lines().count());
}

#[test]
fn a_declaration_whose_value_reads_the_branch_is_refused() {
    let source = "fn f() -> f32 {\n@if(EDGE) {\n    let c = 1.0;\n    let a = c * 2.0;\n} @else {\n    let a = 3.0;\n}\n    return a;\n}\n";
    let error = soft(source, &[]).unwrap_err();
    assert!(error.starts_with("line 4:"), "{error}");
}

#[test]
fn a_declaration_used_after_moves_above_the_block() {
    let source = "fn f() -> f32 {\n    var b = 0.0;\n@if(EDGE) {\n    var a = 2.0;\n    b = a;\n    a = a * b;\n} @else {\n    let a = 3.0;\n}\n    return a + b;\n}\n";
    let text = soft(source, &[]).unwrap().unwrap();
    assert!(
        text.contains("var a = select(3.0, 2.0, ((kjk::bindings::params.bits & 1u) != 0u)); if ("),
        "{text}"
    );
    assert!(!text.contains("var a = 2.0"), "{text}");
    assert!(text.contains("b = a;"), "{text}");
    assert_eq!(text.lines().count(), source.lines().count());
    text.parse::<TranslationUnit>().unwrap();
}

#[test]
fn without_else_an_outer_name_is_the_fallback() {
    let source = "fn f() -> f32 {\n    var a = 1.0;\n    if true {\n@if(EDGE) {\n        let a = 2.0;\n}\n        return a;\n    }\n    return a;\n}\n";
    let text = soft(source, &[]).unwrap().unwrap();
    assert!(
        text.contains("let a = select(a, 2.0, ((kjk::bindings::params.bits & 1u) != 0u));"),
        "{text}"
    );
}

#[test]
fn a_constant_declared_after_other_statements_moves() {
    let source = "fn f() -> f32 {\n    var b = 0.0;\n@if(EDGE) {\n    b = 1.0;\n    var c = 1.0;\n    c = c + b;\n}\n    return c;\n}\n";
    let text = soft(source, &[]).unwrap().unwrap();
    assert!(text.contains("var c = 1.0; if ("), "{text}");
    let source = "fn f() -> f32 {\n    var b = 0.0;\n@if(EDGE) {\n    b = 1.0;\n    var c = b;\n}\n    return c;\n}\n";
    assert!(soft(source, &[]).is_err());
}

#[test]
fn a_declaration_seen_past_an_opened_block_moves() {
    let source = "fn f() -> f32 {\n@if(LIT) {\n@if(EDGE) {\n    var a = 0.0;\n    a = 1.0;\n}\n}\n    return a;\n}\n";
    let text = soft(source, &["LIT"]).unwrap().unwrap();
    assert!(text.contains("var a = 0.0; if ("), "{text}");
}

#[test]
fn a_name_declared_again_later_is_not_used() {
    let source = "fn f() -> f32 {\n@if(EDGE) {\n    let a = 2.0;\n    return a;\n}\n    if true {\n        let a = 4.0;\n        return a;\n    }\n    return 1.0;\n}\n";
    let text = soft(source, &[]).unwrap().unwrap();
    assert!(!text.contains("select"), "{text}");
}

#[test]
fn a_declaration_used_only_inside_stays() {
    let source = "fn f() -> f32 {\n    var b = 0.0;\n@if(EDGE) {\n    let a = 2.0;\n    b = a;\n}\n    return b;\n}\n";
    assert!(soft(source, &[]).unwrap().is_some());
}

#[test]
fn a_soft_switch_that_is_off_stays_a_switch() {
    let source = "fn f() {\n@if(EDGE) {\n    g();\n}\n}\n";
    let text = soften(source, "kjk::main", &lookdev(), &features(&["TRIM"])).unwrap();
    assert_eq!(text, None);
}

#[test]
fn an_armed_function_reads_its_numbers_from_the_table() {
    let source = "fn edge(x: f32) -> f32 {\n    const K = 2.0;\n    let y = x * 0.25 + K;\n    return max(y, -1.5);\n}\nfn other() -> f32 { return 3.0; }\n";
    let numbers = numbers_of(source).unwrap();
    assert_eq!(numbers[0].key, "edge#0");
    assert_eq!(numbers[0].values, vec![0.25, 1.5]);
    let rewriter = numbered();
    let module = "kjk::numbers_test";
    assert!(rewriter.arm(module, "edge#0", &numbers[0].values));
    let text = rewriter
        .rewrite(
            &path("kjk::main"),
            &path(module),
            source,
            &features(&["LOOKDEV"]),
        )
        .unwrap()
        .unwrap();
    let at = rewriter.place(module, "edge#0").unwrap().0;
    assert!(
        text.contains(&format!("x * kjk::bindings::values[{}] + K", 64 + at)),
        "{text}"
    );
    assert!(
        text.contains(&format!("max(y, -kjk::bindings::values[{}])", 65 + at)),
        "{text}"
    );
    assert!(text.contains("const K = 2.0;"), "{text}");
    assert!(text.contains("return 3.0;"), "{text}");
    text.parse::<TranslationUnit>().unwrap();
}

#[test]
fn a_number_edit_keeps_the_masked_text() {
    let before = numbers_of("fn edge(x: f32) -> f32 {\n    return x * 0.25;\n}\n").unwrap();
    let after =
        numbers_of("fn edge(x: f32) -> f32 {\n    // brighter\n    return x * 0.5;\n}\n").unwrap();
    assert_eq!(before[0].masked, after[0].masked);
    assert_ne!(before[0].values, after[0].values);
    let code = numbers_of("fn edge(x: f32) -> f32 {\n    return x + 0.5;\n}\n").unwrap();
    assert_ne!(before[0].masked, code[0].masked);
}

#[test]
fn writing_needs_the_same_count() {
    let rewriter = numbered();
    let module = "kjk::numbers_write";
    assert!(!rewriter.write(module, "f#0", &[1.0]));
    assert!(rewriter.arm(module, "f#0", &[1.0, 2.0]));
    assert!(rewriter.write(module, "f#0", &[3.0, 4.0]));
    assert!(!rewriter.write(module, "f#0", &[3.0]));
    let at = rewriter.place(module, "f#0").unwrap().0;
    let values = rewriter.take_table().unwrap();
    assert_eq!(&values[at..at + 2], &[3.0, 4.0]);
}

#[test]
fn negated_outside_a_function_is_refused() {
    let source = "@if(!EDGE) import kjk::other::{g};\nfn f() {}\n";
    assert!(soft(source, &[]).is_err());
    let source = "@if(EDGE) const A = 1.0;\n@else const A = 2.0;\nfn f() {}\n";
    assert!(soft(source, &[]).is_err());
    let source = "@if(EDGE) import kjk::other::{g};\nfn f() {}\n";
    assert_eq!(soft(source, &[]).unwrap(), None);
}

#[test]
fn the_home_module_reads_its_own_names() {
    let source = "fn f() {\n@if(EDGE) {\n    g();\n}\n}\n";
    let text = soften(source, "kjk::bindings", &lookdev(), &features(&["EDGE"]))
        .unwrap()
        .unwrap();
    assert!(text.contains("if (((params.bits & 1u) != 0u)) {"), "{text}");
}

#[test]
fn a_decided_link_drops_out() {
    let source =
        "fn f() {\n@if(LIT) {\n    a();\n} @elif(EDGE) {\n    b();\n} @else {\n    c();\n}\n}\n";
    // `LIT` off: the first link goes and the `@elif` leads.
    let text = soft(source, &[]).unwrap().unwrap();
    assert!(!text.contains("a();"), "{text}");
    assert!(
        text.contains("if (((kjk::bindings::params.bits & 1u) != 0u)) {"),
        "{text}"
    );
    assert!(text.contains("} else {"), "{text}");
    // `LIT` on: WESL keeps the first link alone.
    assert_eq!(soft(source, &["LIT"]).unwrap(), None);
}

/// The copied shader cache's hook, handing each module to a rewrite, as the
/// game's own hook does (`lookdev::Hook`).
pub(crate) struct Hook(pub(crate) Arc<Rewriter>);

impl SourceHook for Hook {
    fn rewrite(
        &self,
        root: &ModulePath,
        module: &ModulePath,
        source: &str,
        features: &Features,
    ) -> Result<Option<Arc<str>>, String> {
        self.0.rewrite(root, module, source, features)
    }

    fn compared(
        &self,
        module: &str,
        source: &str,
        node: &GlobalDeclarationNode,
        earlier: usize,
    ) -> Option<String> {
        self.0.compared(module, source, node, earlier)
    }
}

/// A shader cache whose modules pass through `rewriter`, and which keeps
/// each linked text as its module.
fn cache(rewriter: &Arc<Rewriter>) -> ShaderCache<String, ()> {
    let mut cache = ShaderCache::new((), |_, source, _| match source {
        ShaderCacheSource::Wgsl(wgsl) => Ok(wgsl),
        ShaderCacheSource::SpirV(_) => panic!("the test shaders are WESL"),
    });
    cache.set_source_hook(Arc::new(Hook(rewriter.clone())));
    cache
}

fn id(n: u128) -> AssetId<Shader> {
    AssetId::Uuid {
        uuid: Uuid::from_u128(n),
    }
}

fn edge(on: bool) -> Vec<ShaderDefVal> {
    vec![ShaderDefVal::Bool("EDGE".into(), on)]
}

fn queued(mut pipelines: Vec<usize>) -> Vec<usize> {
    pipelines.sort_unstable();
    pipelines.dedup();
    pipelines
}

const ONE_FILE: &str = "
@if(EDGE) fn surface() -> f32 { return edge_light(); }
@if(!EDGE) fn surface() -> f32 { return 0.5; }
fn edge_light() -> f32 { return 0.25; }
fn soft_shadow() -> f32 { return 1.0; }
@fragment
fn fragment() -> @location(0) vec4<f32> { return vec4(surface() * soft_shadow()); }
";

#[test]
fn an_armed_function_compiles_once_then_takes_its_numbers_from_the_table() {
    let rewriter = Arc::new(numbered());
    let path = "shaders/armed.wesl";
    let module = "package::shaders::armed";
    let mut cache = cache(&rewriter);
    let main = id(1);
    cache.set_shader(main, Shader::from_wesl(ONE_FILE, path));
    cache.get(0, main, &edge(true)).unwrap();
    cache.get(1, main, &edge(false)).unwrap();
    let mut set = |text: String| {
        let queued = queued(cache.set_shader(main, Shader::from_wesl(text, path)));
        cache.get(0, main, &edge(true)).unwrap();
        cache.get(1, main, &edge(false)).unwrap();
        queued
    };

    // The first edit of a number arms the function and compiles it.
    assert!(rewriter.arm(module, "edge_light#0", &[0.3]));
    assert_eq!(
        set(ONE_FILE.replace("return 0.25;", "return 0.3;")),
        vec![0]
    );
    // Later edits of its numbers alone compile nothing.
    assert!(rewriter.write(module, "edge_light#0", &[0.35]));
    assert_eq!(
        set(ONE_FILE.replace("return 0.25;", "return 0.35;")),
        Vec::<usize>::new()
    );
    // An edit of its code compiles it again.
    assert_eq!(
        set(ONE_FILE.replace("return 0.25;", "return 0.35 * soft_shadow();")),
        vec![0]
    );
}

#[test]
fn an_armed_function_whose_numbers_were_all_zero_compiles_once() {
    let rewriter = Arc::new(numbered());
    let path = "shaders/zero.wesl";
    let module = "package::shaders::zero";
    let zero = ONE_FILE.replace("return 0.25;", "return 0.0;");
    let mut cache = cache(&rewriter);
    let main = id(1);
    cache.set_shader(main, Shader::from_wesl(zero.clone(), path));
    cache.get(0, main, &edge(true)).unwrap();
    cache.get(1, main, &edge(false)).unwrap();

    // Masked, the armed text is the unarmed one, yet the arming edit
    // must compile the function so that it reads the table.
    assert!(rewriter.arm(module, "edge_light#0", &[0.5]));
    let queued = queued(cache.set_shader(
        main,
        Shader::from_wesl(zero.replace("return 0.0;", "return 0.5;"), path),
    ));
    assert_eq!(queued, vec![0]);
}

#[test]
fn two_apps_keep_their_armed_functions_apart() {
    let (one, two) = (Arc::new(numbered()), Arc::new(numbered()));
    let path = "shaders/apart.wesl";
    let module = "package::shaders::apart";
    let (mut first, mut second) = (cache(&one), cache(&two));
    let main = id(1);
    for cache in [&mut first, &mut second] {
        cache.set_shader(main, Shader::from_wesl(ONE_FILE, path));
        cache.get(0, main, &edge(true)).unwrap();
    }
    // Only the first app arms edge_light, so only its cache counts a
    // number edit of it as no change once the function reads the table.
    assert!(one.arm(module, "edge_light#0", &[0.3]));
    assert!(two.place(module, "edge_light#0").is_none());
    let edited = ONE_FILE.replace("return 0.25;", "return 0.3;");
    assert_eq!(
        queued(first.set_shader(main, Shader::from_wesl(edited.clone(), path))),
        vec![0]
    );
    assert_eq!(
        queued(second.set_shader(main, Shader::from_wesl(edited, path))),
        vec![0]
    );
    first.get(0, main, &edge(true)).unwrap();
    second.get(0, main, &edge(true)).unwrap();
    assert!(one.write(module, "edge_light#0", &[0.4]));
    let again = ONE_FILE.replace("return 0.25;", "return 0.4;");
    assert_eq!(
        queued(first.set_shader(main, Shader::from_wesl(again.clone(), path))),
        Vec::<usize>::new()
    );
    assert_eq!(
        queued(second.set_shader(main, Shader::from_wesl(again, path))),
        vec![0]
    );
}

/// The numbers of an armed function in the table, as the last edit left them.
fn table_numbers(rewriter: &Rewriter, module: &str, function: &str) -> Vec<f32> {
    let (at, len) = rewriter.place(module, function).expect("an armed function");
    let values = rewriter.take_table().expect("a table that changed");
    values[at..at + len].to_vec()
}

const EDGE: &str = "fn edge(x: f32) -> f32 {\n    return x * 0.25;\n}\n";

/// `edge` armed by a first edit of its number, from 0.25 to 0.5.
fn armed_edge(module: &str) -> (Rewriter, Edits) {
    let rewriter = numbered();
    let mut edits = Edits::default();
    let armed = EDGE.replace("0.25", "0.5");
    assert_eq!(
        edits.edited(&rewriter, module, "edge.wesl", EDGE, &armed),
        vec![Edited::Armed {
            function: "edge#0".into(),
            count: 1
        }]
    );
    let broken = EDGE.replace("x * 0.25;", "x * 0.5 +;");
    assert!(
        numbers_of(&broken).is_none(),
        "the broken save does not parse"
    );
    assert_eq!(
        edits.edited(&rewriter, module, "edge.wesl", &armed, &broken),
        vec![],
        "a save that does not parse changes nothing"
    );
    (rewriter, edits)
}

#[test]
fn a_number_edit_after_a_save_that_does_not_parse_is_written() {
    let module = "kjk::numbers_broken_write";
    let (rewriter, mut edits) = armed_edge(module);
    let broken = EDGE.replace("x * 0.25;", "x * 0.5 +;");
    let fixed = EDGE.replace("0.25", "0.75");
    assert_eq!(
        edits.edited(&rewriter, module, "edge.wesl", &broken, &fixed),
        vec![Edited::Written {
            function: "edge#0".into()
        }],
        "the fixed save is compared with the last save that parsed"
    );
    assert_eq!(table_numbers(&rewriter, module, "edge#0"), vec![0.75]);
}

#[test]
fn a_number_added_after_a_save_that_does_not_parse_arms_the_function_again() {
    let module = "kjk::numbers_broken_added";
    let (rewriter, mut edits) = armed_edge(module);
    let broken = EDGE.replace("x * 0.25;", "x * 0.5 +;");
    let fixed = EDGE.replace("x * 0.25;", "x * 0.75 + 0.1;");
    assert_eq!(
        edits.edited(&rewriter, module, "edge.wesl", &broken, &fixed),
        vec![Edited::ArmedAgain {
            function: "edge#0".into()
        }],
        "its code changed, so it is armed again with its two numbers"
    );
    assert_eq!(table_numbers(&rewriter, module, "edge#0"), vec![0.75, 0.1]);
}
