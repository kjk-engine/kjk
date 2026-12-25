//! Static AST guard over mixed-crate simulation-input files (`data/sim-inputs.json`).
//!
//! Pure simulation crates enforce their determinism rules through `clippy.toml`.
//! Mixed crates such as `asset_ja` and `game` also hold visual rendering code that
//! legitimately uses `glam` and platform `libm`, so their whole crate cannot ban
//! those APIs. This test parses every sim-input source file listed in
//! `data/sim-inputs.json` with `syn` and fails if any banned SIMD math type,
//! Ghoul2 visual evaluator, or platform-dependent transcendental call appears.

use syn::visit::{self, Visit};
use syn::{ExprMethodCall, ExprPath, ItemUse, Path, Type, UseTree};

const MANIFEST: &str = "data/sim-inputs.json";

const BANNED_METHODS: &[&str] = &[
    "sin", "cos", "tan", "asin", "acos", "atan", "atan2", "sin_cos", "sinh", "cosh", "tanh",
    "asinh", "acosh", "atanh", "exp", "exp2", "exp_m1", "ln", "ln_1p", "log", "log2", "log10",
    "powf", "powi", "cbrt", "hypot", "mul_add",
];

const BANNED_FLOAT_ASSOC: &[&str] = &["max", "min"];

fn is_banned_float_fn(name: &str) -> bool {
    BANNED_METHODS.contains(&name) || BANNED_FLOAT_ASSOC.contains(&name)
}

fn is_float_type_ident(ident: &str) -> bool {
    ident == "f32" || ident == "f64"
}

fn manifest_files(text: &str) -> Vec<String> {
    let value: serde_json::Value =
        serde_json::from_str(text).unwrap_or_else(|err| panic!("{MANIFEST}: {err}"));
    value["files"]
        .as_array()
        .unwrap_or_else(|| panic!("{MANIFEST}: expected a `files` array"))
        .iter()
        .map(|item| {
            item.as_str()
                .unwrap_or_else(|| panic!("{MANIFEST}: non-string entry in `files`"))
                .to_string()
        })
        .collect()
}

struct Scanner {
    file: String,
    violations: Vec<String>,
}

impl Scanner {
    fn check_path(&mut self, path: &Path) {
        let segments: Vec<String> = path
            .segments
            .iter()
            .map(|seg| seg.ident.to_string())
            .collect();
        if segments.iter().any(|seg| seg == "glam") {
            self.violations.push(format!(
                "{}: banned path `{}` (glam SIMD varies across x86_64 and aarch64)",
                self.file,
                segments.join("::")
            ));
        }
        for pair in segments.windows(2) {
            if pair[0] == "g2" && pair[1] == "Player" {
                self.violations.push(format!(
                    "{}: banned path `{}` (asset_ja::g2::Player uses glam SIMD; use session::ja_anims)",
                    self.file,
                    segments.join("::")
                ));
            }
        }
    }

    fn check_use_tree(&mut self, prefix: &mut Vec<String>, tree: &UseTree) {
        match tree {
            UseTree::Path(path) => {
                let ident = path.ident.to_string();
                if ident == "glam" {
                    self.violations.push(format!(
                        "{}: banned `use glam::...` (glam SIMD varies across x86_64 and aarch64)",
                        self.file
                    ));
                }
                prefix.push(ident);
                self.check_use_tree(prefix, &path.tree);
                prefix.pop();
            }
            UseTree::Name(name) => {
                let ident = name.ident.to_string();
                if ident == "glam" {
                    self.violations.push(format!(
                        "{}: banned `use glam` (glam SIMD varies across x86_64 and aarch64)",
                        self.file
                    ));
                }
                if ident == "Player" && prefix.last().is_some_and(|seg| seg == "g2") {
                    self.violations.push(format!(
                        "{}: banned `use ...::g2::Player` (uses glam SIMD; use session::ja_anims)",
                        self.file
                    ));
                }
            }
            UseTree::Rename(rename) => {
                let ident = rename.ident.to_string();
                if ident == "glam" {
                    self.violations
                        .push(format!("{}: banned `use glam as ...`", self.file));
                }
                if ident == "Player" && prefix.last().is_some_and(|seg| seg == "g2") {
                    self.violations.push(format!(
                        "{}: banned `use ...::g2::Player as ...`",
                        self.file
                    ));
                }
            }
            UseTree::Glob(_) => {
                if prefix.last().is_some_and(|seg| seg == "g2") {
                    self.violations.push(format!(
                        "{}: banned `use ...::g2::*` (imports g2::Player which uses glam SIMD; use session::ja_anims)",
                        self.file
                    ));
                }
            }
            UseTree::Group(group) => {
                for item in &group.items {
                    self.check_use_tree(prefix, item);
                }
            }
        }
    }
}

impl<'ast> Visit<'ast> for Scanner {
    fn visit_item_use(&mut self, node: &'ast ItemUse) {
        let mut prefix = Vec::new();
        self.check_use_tree(&mut prefix, &node.tree);
        visit::visit_item_use(self, node);
    }

    fn visit_expr_path(&mut self, node: &'ast ExprPath) {
        self.check_path(&node.path);
        let segments: Vec<String> = node
            .path
            .segments
            .iter()
            .map(|seg| seg.ident.to_string())
            .collect();
        if segments.len() >= 2 {
            let ty = &segments[segments.len() - 2];
            let method = &segments[segments.len() - 1];
            if is_float_type_ident(ty) && is_banned_float_fn(method) {
                self.violations.push(format!(
                    "{}: banned float call `{ty}::{method}` (platform libm or varying rounding/signed-zero; use collision::trig or sim_core::math)",
                    self.file
                ));
            }
        }
        if let Some(qself) = &node.qself
            && let Type::Path(tp) = qself.ty.as_ref()
            && tp.qself.is_none()
            && tp.path.segments.len() == 1
            && let Some(first_seg) = tp.path.segments.first()
        {
            let ty = first_seg.ident.to_string();
            if is_float_type_ident(&ty)
                && let Some(method) = segments.last()
                && is_banned_float_fn(method)
            {
                self.violations.push(format!(
                    "{}: banned float call `<{ty}>::{method}` (platform libm or varying rounding/signed-zero; use collision::trig or sim_core::math)",
                    self.file
                ));
            }
        }
        visit::visit_expr_path(self, node);
    }

    fn visit_type_path(&mut self, node: &'ast syn::TypePath) {
        self.check_path(&node.path);
        visit::visit_type_path(self, node);
    }

    fn visit_expr_method_call(&mut self, node: &'ast ExprMethodCall) {
        let name = node.method.to_string();
        if BANNED_METHODS.contains(&name.as_str()) {
            self.violations.push(format!(
                "{}: banned method call `.{name}(...)` (platform libm or varying rounding; use collision::trig or explicit multiplication)",
                self.file
            ));
        }
        visit::visit_expr_method_call(self, node);
    }
}

fn scan_source(label: &str, source: &str) -> Vec<String> {
    let syntax =
        syn::parse_file(source).unwrap_or_else(|err| panic!("{label}: parse failed: {err}"));
    let mut scanner = Scanner {
        file: label.to_string(),
        violations: Vec::new(),
    };
    scanner.visit_file(&syntax);
    scanner.violations
}

#[test]
fn sim_inputs_boundary_guard() {
    let root = approved_tests::workspace();
    let manifest_text = std::fs::read_to_string(root.join(MANIFEST))
        .unwrap_or_else(|err| panic!("{MANIFEST}: {err}"));
    let files = manifest_files(&manifest_text);
    assert!(
        !files.is_empty(),
        "{MANIFEST} must list at least one sim-input file"
    );

    let mut all_violations = Vec::new();
    for rel in &files {
        let path = root.join(rel);
        let source = std::fs::read_to_string(&path).unwrap_or_else(|err| panic!("{rel}: {err}"));
        all_violations.extend(scan_source(rel, &source));
    }
    assert!(
        all_violations.is_empty(),
        "sim-input boundary violations:\n{}",
        all_violations.join("\n")
    );
}

#[test]
fn sim_inputs_boundary_catches_banned_patterns() {
    let cases = [
        ("use glam::Quat;", "glam"),
        ("fn f() { let _ = glam::Vec3::ZERO; }", "glam"),
        ("use asset_ja::g2::Player;", "g2::Player"),
        (
            "fn f() { let _ = asset_ja::g2::Player::new; }",
            "g2::Player",
        ),
        ("fn f(x: f32) -> f32 { x.sin() }", ".sin("),
        ("fn f(x: f32) -> f32 { x.cos() }", ".cos("),
        ("fn f(y: f32, x: f32) -> f32 { y.atan2(x) }", ".atan2("),
        ("fn f(x: f32) -> f32 { x.powi(2) }", ".powi("),
        (
            "fn f(a: f32, b: f32, c: f32) -> f32 { a.mul_add(b, c) }",
            ".mul_add(",
        ),
        ("use asset_ja::g2::*;", "g2::*"),
        ("fn f(x: f32) -> f32 { f32::sin(x) }", "f32::sin"),
        (
            "fn f(y: f32, x: f32) -> f32 { f32::atan2(y, x) }",
            "f32::atan2",
        ),
        ("fn f(x: f32, y: f32) -> f32 { f32::max(x, y) }", "f32::max"),
        ("fn f(x: f64, y: f64) -> f64 { f64::min(x, y) }", "f64::min"),
        ("fn f(x: f32) -> f32 { <f32>::powi(x, 2) }", "<f32>::powi"),
        (
            "fn f(x: f64, y: f64) -> f64 { <f64>::max(x, y) }",
            "<f64>::max",
        ),
    ];
    for (snippet, expected) in cases {
        let found = scan_source("synthetic.rs", snippet);
        assert!(
            found.iter().any(|msg| msg.contains(expected)),
            "expected `{expected}` violation for `{snippet}`, got {found:?}"
        );
    }
}
