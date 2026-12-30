//! Tests for milestone M6 of the mod manager: the table of kjk Studio's
//! commands fits the code, the guide and the tools for AIs.

use std::path::PathBuf;

use mod_manager::studio;
use serde_json::{Map, Value, json};
use studio_core::agent_link;
use studio_core::table::{self, Effect, Part, Row, Takes};
use studio_core::tools::{self, QUERIES, TOOLS};
use syn::visit::Visit;

use crate::mod_manager_m1::Temp;

fn repository() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

fn read(path: &str) -> String {
    let path = repository().join(path);
    std::fs::read_to_string(&path).unwrap_or_else(|why| panic!("{}: {why}", path.display()))
}

pub(crate) type Line = Vec<String>;

fn words(text: &str) -> Line {
    text.split_whitespace().map(str::to_string).collect()
}

/// The words that a value of a command can be.
fn values(part: &Part) -> Vec<Line> {
    match part {
        Part::Word(word) => vec![words(word)],
        Part::Value(_, Takes::Text) => vec![words("x")],
        Part::Value(_, Takes::Number | Takes::Whole) => vec![words("1")],
        Part::Value(_, Takes::OneOf(choices)) => choices.iter().map(|word| words(word)).collect(),
        Part::Rest("link") => vec![words("start 1"), words("line 1 1"), words("reply 1 1")],
        Part::Rest("points") => vec![words("1 1 1 1 1 1")],
        Part::Rest(_) => vec![words("x"), words("x x"), words("1 x 1"), words("1 1 1")],
        Part::Maybe(inner) => {
            let mut lines = vec![Vec::new()];
            lines.extend(lines_of(inner));
            lines
        }
    }
}

/// Every way to write the command with `parts`, with one example for each
/// free value.
fn lines_of(parts: &[Part]) -> Vec<Line> {
    parts.iter().fold(vec![Vec::new()], |lines, part| {
        lines_with(&lines, &values(part))
    })
}

/// Each of `lines` with each of `ways` behind it.
fn lines_with(lines: &[Line], ways: &[Line]) -> Vec<Line> {
    (lines.iter())
        .flat_map(|line| ways.iter().map(move |way| [&line[..], way].concat()))
        .collect()
}

/// Each row of the table with its example lines.
pub(crate) fn examples(character: bool) -> Vec<(&'static Row, Vec<Line>)> {
    table::rows(character)
        .map(|row| (row, lines_of(&table::parts(row.usage))))
        .collect()
}

fn as_words(line: &Line) -> Vec<&str> {
    line.iter().map(String::as_str).collect()
}

/// The table finds each command that it has, and never with a milder effect
/// than the row says. Studio refuses the player's commands from an AI, and
/// only those.
#[test]
fn the_table_finds_its_own_commands() {
    for (row, lines) in examples(true) {
        assert!(row.text.ends_with('.'), "{}: {}", row.usage, row.text);
        for line in lines {
            let line = as_words(&line);
            let known = table::find(&line, true).unwrap_or_else(|| panic!("{line:?}"));
            assert!(known.effect >= row.effect, "{line:?}: {:?}", known.effect);
            let players = row.effect == Effect::Player;
            assert_eq!(agent_link::refusal(&line).is_some(), players, "{line:?}");
            let listed = table::for_the_player().any(|own| own.usage == row.usage);
            assert_eq!(listed, players, "{line:?}");
        }
    }
    for line in ["", "sing", "move 1 2", "delete all", "select", "save as x"] {
        assert!(
            table::find(&as_words(&words(line)), true).is_none(),
            "{line}"
        );
    }
    let near = table::near(&["move", "1", "2"], false);
    assert_eq!(near, ["move <x> <y> <z>", "move by <dx> <dy> <dz>"]);
}

/// One word of a pattern in Studio's code.
#[derive(Clone, Debug)]
enum Piece {
    OneOf(Vec<String>),
    Any,
    Rest,
}

fn piece(pat: &syn::Pat) -> Piece {
    match pat {
        syn::Pat::Lit(lit) => match &lit.lit {
            syn::Lit::Str(text) => Piece::OneOf(vec![text.value()]),
            _ => panic!("a pattern with a word that is no text"),
        },
        syn::Pat::Or(or) => Piece::OneOf(
            (or.cases.iter())
                .flat_map(|case| match piece(case) {
                    Piece::OneOf(words) => words,
                    other => panic!("a choice with {other:?}"),
                })
                .collect(),
        ),
        syn::Pat::Paren(paren) => piece(&paren.pat),
        syn::Pat::Ident(ident) => match &ident.subpat {
            Some((_, inner)) => piece(inner),
            None => Piece::Any,
        },
        syn::Pat::Rest(_) => Piece::Rest,
        _ => Piece::Any,
    }
}

fn fits(pattern: &[Piece], line: &[&str]) -> bool {
    match (pattern.split_first(), line.split_first()) {
        (None, None) => true,
        (Some((Piece::Rest, later)), _) => {
            (0..=line.len()).any(|taken| fits(later, &line[taken..]))
        }
        (Some((Piece::Any, later)), Some((_, line))) => fits(later, line),
        (Some((Piece::OneOf(words), later)), Some((word, line))) => {
            words.iter().any(|own| own == word) && fits(later, line)
        }
        _ => false,
    }
}

/// Whether the table has a command that `pattern` takes, with the same word in
/// each free place.
fn in_table(pattern: &[Piece]) -> bool {
    ["x", "1", "on"].into_iter().any(|word| {
        let some = words(word);
        let lines = pattern.iter().fold(vec![Vec::new()], |lines, piece| {
            let ways = match piece {
                Piece::OneOf(own) => own.iter().map(|own| words(own)).collect(),
                Piece::Any => vec![some.clone()],
                Piece::Rest => vec![Vec::new(), some.clone(), words(&format!("{word} {word}"))],
            };
            lines_with(&lines, &ways)
        });
        (lines.iter()).any(|line| table::find(&as_words(line), true).is_some())
    })
}

/// A piece of a pattern, with the names that the code uses for the words
/// there.
type Named = (Vec<String>, Piece);

fn slices(pat: &syn::Pat) -> Vec<Vec<Named>> {
    match pat {
        syn::Pat::Slice(slice) => {
            let named = |pat: &syn::Pat| (names_in(pat), piece(pat));
            vec![slice.elems.iter().map(named).collect()]
        }
        syn::Pat::Or(or) => or.cases.iter().flat_map(slices).collect(),
        syn::Pat::Paren(paren) => slices(&paren.pat),
        _ => Vec::new(),
    }
}

/// The names that a pattern makes.
fn names_in(pat: &syn::Pat) -> Vec<String> {
    struct Names(Vec<String>);
    impl<'ast> Visit<'ast> for Names {
        fn visit_pat_ident(&mut self, ident: &'ast syn::PatIdent) {
            self.0.push(ident.ident.to_string());
        }
    }
    let mut names = Names(Vec::new());
    names.visit_pat(pat);
    names.0
}

/// The name whose words an expression reads: `on` in `*on`, and `rest` in
/// `rest.iter().map(number).collect()?`.
fn read_from(expr: &syn::Expr) -> Option<String> {
    match expr {
        syn::Expr::Path(path) => path.path.get_ident().map(ToString::to_string),
        syn::Expr::Unary(unary) => read_from(&unary.expr),
        syn::Expr::Reference(reference) => read_from(&reference.expr),
        syn::Expr::Paren(paren) => read_from(&paren.expr),
        syn::Expr::Try(tried) => read_from(&tried.expr),
        syn::Expr::MethodCall(call) => read_from(&call.receiver),
        _ => None,
    }
}

/// Whether an arm only says what is wrong with the words.
fn refuses(body: &syn::Expr) -> bool {
    match body {
        syn::Expr::Return(back) => back.expr.as_deref().is_some_and(refuses),
        syn::Expr::Call(call) => {
            matches!(&*call.func, syn::Expr::Path(path) if path.path.is_ident("Err"))
        }
        syn::Expr::Block(block) => match &block.block.stmts[..] {
            [syn::Stmt::Expr(only, _)] => refuses(only),
            _ => false,
        },
        _ => false,
    }
}

/// The lines that `line` stands for when the words with the name `name` are
/// also what `pat` takes.
fn narrowed(line: &[Named], name: &str, pat: &syn::Pat) -> Vec<Vec<Named>> {
    let Some(at) = line
        .iter()
        .position(|(names, _)| names.iter().any(|own| own == name))
    else {
        return vec![line.to_vec()];
    };
    let with = |pieces: Vec<Named>| [&line[..at], &pieces[..], &line[at + 1..]].concat();
    match pat {
        syn::Pat::Or(or) => (or.cases.iter())
            .flat_map(|case| narrowed(line, name, case))
            .collect(),
        syn::Pat::Paren(paren) => narrowed(line, name, &paren.pat),
        syn::Pat::Ident(syn::PatIdent {
            subpat: Some((_, inner)),
            ..
        }) => narrowed(line, name, inner),
        syn::Pat::Lit(_) => vec![with(vec![(line[at].0.clone(), piece(pat))])],
        syn::Pat::Slice(_) => slices(pat).into_iter().map(with).collect(),
        _ => vec![line.to_vec()],
    }
}

/// The patterns of the commands in the function `name` of a file. A match on
/// words that an outer pattern has a name for narrows that pattern, so the
/// commands `sun add` and `sun colour` are found inside `["sun", field, rest
/// @ ..]`.
struct Arms<'a> {
    name: &'a str,
    inside: bool,
    /// The patterns of the arm that the visit is in.
    open: Vec<Vec<Named>>,
    /// Whether a match in this arm narrowed its patterns.
    narrower: bool,
    /// Each pattern, and whether no match narrows it.
    found: Vec<(Vec<Piece>, bool)>,
}

impl Arms<'_> {
    fn has_name(&self, name: &str) -> bool {
        (self.open.iter().flatten()).any(|(names, _)| names.iter().any(|own| own == name))
    }

    /// The patterns of `open` with one arm of a match on `on`. A match can be
    /// on several names at once.
    fn narrow(&self, on: &[Option<String>], pat: &syn::Pat) -> Vec<Vec<Named>> {
        let parts: Vec<&syn::Pat> = match pat {
            syn::Pat::Tuple(tuple) => tuple.elems.iter().collect(),
            pat => vec![pat],
        };
        if parts.len() != on.len() {
            return self.open.clone();
        }
        (on.iter().zip(parts)).fold(self.open.clone(), |lines, (name, pat)| match name {
            Some(name) => (lines.iter())
                .flat_map(|line| narrowed(line, name, pat))
                .collect(),
            None => lines,
        })
    }
}

impl<'ast> Visit<'ast> for Arms<'_> {
    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
        let outside = self.inside;
        self.inside = item.sig.ident == self.name;
        syn::visit::visit_item_fn(self, item);
        self.inside = outside;
        self.open.clear();
    }

    /// The words in a closure are not the words of the line.
    fn visit_expr_closure(&mut self, _: &'ast syn::ExprClosure) {}

    fn visit_local(&mut self, local: &'ast syn::Local) {
        syn::visit::visit_local(self, local);
        let Some(init) = local.init.as_ref().filter(|_| self.inside) else {
            return;
        };
        if self.open.is_empty() {
            self.open = slices(&local.pat);
            return;
        }
        // A name can stand for the same words in another form, or for
        // something new.
        let made = names_in(&local.pat);
        let from = read_from(&init.expr).filter(|_| made.len() == 1);
        for (names, _) in self.open.iter_mut().flatten() {
            let same = from.as_ref().is_some_and(|from| names.contains(from));
            names.retain(|name| !made.contains(name));
            if same {
                names.extend(made.iter().cloned());
            }
        }
    }

    fn visit_expr_match(&mut self, found: &'ast syn::ExprMatch) {
        let on: Vec<Option<String>> = match &*found.expr {
            syn::Expr::Tuple(tuple) => tuple.elems.iter().map(read_from).collect(),
            on => vec![read_from(on)],
        };
        let first = self.open.is_empty();
        let narrows = on.iter().flatten().any(|name| self.has_name(name));
        if !self.inside || !(first || narrows) {
            syn::visit::visit_expr_match(self, found);
            return;
        }
        let before = self.open.clone();
        let mut any = narrows;
        for arm in &found.arms {
            if narrows && refuses(&arm.body) {
                continue;
            }
            self.open = match first {
                true => slices(&arm.pat),
                false => self.narrow(&on, &arm.pat),
            };
            let lines = self.open.clone();
            any |= !lines.is_empty();
            self.narrower = false;
            self.visit_expr(&arm.body);
            let last = !self.narrower;
            let pieces = |line: Vec<Named>| line.into_iter().map(|(_, piece)| piece).collect();
            (self.found).extend(lines.into_iter().map(|line| (pieces(line), last)));
            self.open.clone_from(&before);
        }
        self.narrower = any;
    }
}

/// Where Studio runs its commands: the file, the function, and the words that
/// an outer function took away.
const RUNS: [(&str, &str, &str); 12] = [
    ("kjk_studio/src/run.rs", "execute", ""),
    ("kjk_studio/src/state/commands.rs", "command_words", ""),
    ("kjk_studio/src/state/commands.rs", "try_bus_command", ""),
    ("kjk_studio/src/state/scripts.rs", "field_command", ""),
    (
        "kjk_studio/src/state/scripts.rs",
        "conversation_command",
        "conversation",
    ),
    ("kjk_studio/src/state/scripts.rs", "area_command", "area"),
    ("kjk_studio/src/state/facts.rs", "listen_command", "listen"),
    ("kjk_studio/src/keys.rs", "command", "keys"),
    ("kjk_studio/src/ui.rs", "ui_command", "ui"),
    ("kjk_studio/src/file.rs", "command", "ui"),
    ("kjk_studio/src/file.rs", "other_level", "ui file"),
    ("kjk_studio/src/character.rs", "handle_command", ""),
];

/// Patterns of the code that are no command: they answer how a command is
/// written, or they pass words on to a function that matches them.
const NO_COMMAND: [&str; 4] = ["panel ..", "ground ..", "floor ..", "_ .."];

fn shown(pattern: &[Piece]) -> String {
    let words: Vec<String> = (pattern.iter())
        .map(|piece| match piece {
            Piece::OneOf(words) => words.join("|"),
            Piece::Any => "_".to_string(),
            Piece::Rest => "..".to_string(),
        })
        .collect();
    words.join(" ")
}

fn arms_of(code: &str, function: &str, before: &str) -> Vec<(Vec<Piece>, bool)> {
    let code = syn::parse_file(code).expect("Rust code");
    let mut arms = Arms {
        name: function,
        inside: false,
        open: Vec::new(),
        narrower: false,
        found: Vec::new(),
    };
    arms.visit_file(&code);
    assert!(!arms.found.is_empty(), "no commands in {function}");
    for (pattern, _) in &mut arms.found {
        pattern.splice(
            0..0,
            words(before)
                .into_iter()
                .map(|word| Piece::OneOf(vec![word])),
        );
    }
    arms.found
}

/// The next test finds a command that only a match inside another match has,
/// and each of the ways to write a pattern.
#[test]
fn the_patterns_of_the_code_are_whole() {
    let code = r#"
        fn command(words: &[&str]) {
            match words {
                ["sun", field, rest @ ..] => {
                    let numbers: Vec<f32> = rest.iter().map(number).collect()?;
                    match (*field, numbers.as_slice()) {
                        ("add", []) => {}
                        ("height" | "width", [value]) => {}
                        _ => return Err("no".into()),
                    }
                }
                ["one"] | ["two", "three"] => {}
                ["lamp", rest @ ..] => {
                    let (mesh, rest) = match rest {
                        [mesh] => (mesh, rest),
                        rest => ("", rest),
                    };
                    match rest {
                        ["hidden"] => {}
                        _ => {}
                    }
                }
                _ => {}
            }
        }"#;
    let found: Vec<String> = (arms_of(code, "command", "").iter())
        .map(|(pattern, last)| format!("{}{}", shown(pattern), if *last { "" } else { " +" }))
        .collect();
    let wanted = [
        "sun add",
        "sun height _",
        "sun width _",
        "sun _ .. +",
        "one",
        "two three",
        "lamp _",
        "lamp ..",
        "lamp .. +",
    ];
    assert_eq!(found, wanted);
}

/// The table and the code have the same commands. A command that somebody adds
/// to only one of them makes this test fail.
#[test]
fn the_table_has_every_command_of_the_code() {
    let passed_on: Vec<String> = (RUNS.iter())
        .filter(|(_, _, before)| !before.is_empty())
        .map(|(_, _, before)| format!("{before} .."))
        .collect();
    let patterns: Vec<_> = (RUNS.into_iter())
        .flat_map(|(file, function, before)| {
            arms_of(&read(&format!("crates/{file}")), function, before)
        })
        .filter(|(pattern, _)| {
            let shown = shown(pattern);
            !passed_on.contains(&shown) && !NO_COMMAND.contains(&&*shown)
        })
        .collect();
    let rows = examples(true);
    let mut wrong = Vec::new();
    for (row, lines) in &rows {
        // The inbox runs these two itself.
        if ["begin", "end"].contains(&row.usage) {
            continue;
        }
        for line in lines {
            let line = as_words(line);
            let runs = |(pattern, last): &(Vec<Piece>, bool)| *last && fits(pattern, &line);
            if !patterns.iter().any(runs) {
                wrong.push(format!("the code has no command {}", line.join(" ")));
            }
        }
    }
    for (pattern, _) in &patterns {
        let fits_a_row = (rows.iter())
            .flat_map(|(_, lines)| lines)
            .any(|line| fits(pattern, &as_words(line)));
        if !fits_a_row && !in_table(pattern) {
            wrong.push(format!("the table has no command {}", shown(pattern)));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The guide before its generated part, that part, and the rest.
fn around_the_marks(text: &str) -> [&str; 3] {
    const FIRST: &str = "<!-- commands -->\n";
    let start = text.find(FIRST).expect("the first mark") + FIRST.len();
    let end = text
        .find("<!-- end of commands -->")
        .expect("the second mark");
    [&text[..start], &text[start..end], &text[end..]]
}

/// The guide lists the commands of the table. With `KJK_WRITE_GUIDE=1`, this
/// test writes the list into the guide.
#[test]
fn the_guide_lists_the_commands_of_the_table() {
    const GUIDE: &str = "docs/modding-sdk/studio/AGENT.md";
    let guide = read(GUIDE);
    let wanted = format!("\n{}\n", table::reference());
    let [before, listed, after] = around_the_marks(&guide);
    if std::env::var_os("KJK_WRITE_GUIDE").is_some() {
        std::fs::write(repository().join(GUIDE), [before, &wanted, after].concat())
            .expect("writes the guide");
        return;
    }
    assert_eq!(
        listed, wanted,
        "run this test with KJK_WRITE_GUIDE=1 to write the list into the guide"
    );
}

/// Each typed tool and each question runs commands of the table, and every
/// argument has a description.
#[test]
fn the_tools_run_commands_of_the_table() {
    for tool in &TOOLS {
        assert!(tool.name.starts_with(studio::PREFIX), "{}", tool.name);
        assert_eq!(tool.rows().len(), tool.runs.len(), "{}", tool.name);
        let properties = tool.properties();
        for (name, schema) in properties.as_object().expect("an object") {
            let text = schema["description"].as_str().unwrap_or("");
            assert!(text.ends_with('.'), "{} {name}: {text:?}", tool.name);
        }
    }
    for query in QUERIES.iter().filter(|query| !query.usage.is_empty()) {
        let row = table::rows(false).find(|row| row.usage == query.usage);
        let row = row.unwrap_or_else(|| panic!("{} is not in the table", query.usage));
        assert_eq!(row.effect, Effect::Reads, "{}", query.what);
    }
}

fn object(value: Value) -> Map<String, Value> {
    value.as_object().expect("an object").clone()
}

/// A call of a typed tool runs the lines that the inbox would take.
#[test]
fn a_typed_tool_makes_command_lines() {
    let lines = |name: &str, args: Value| {
        let tool = TOOLS.iter().find(|tool| tool.name == name).expect(name);
        let schema = studio::tool(name, "", false, tool.properties(), &tool.needed());
        let args = object(args);
        tools::check(name, &schema["inputSchema"], &args)?;
        let lines = tool.lines(&args)?;
        for line in &lines {
            let words = words(line);
            assert!(table::find(&as_words(&words), false).is_some(), "{line}");
        }
        Ok::<_, String>(lines)
    };
    let good: [(&str, Value, &[&str]); 13] = [
        (
            "studio_select",
            json!({ "target": "MetalBox" }),
            &["select MetalBox"],
        ),
        (
            "studio_select",
            json!({ "target": "edit select placeable 3", "more": true }),
            &["select more placeable 3"],
        ),
        (
            "studio_move",
            json!({ "x": 1, "y": -2.5, "z": 0 }),
            &["move 1 -2.5 0"],
        ),
        (
            "studio_move",
            json!({ "target": "MetalBox", "dx": 0, "dy": 0, "dz": 1 }),
            &["select MetalBox", "move by 0 0 1"],
        ),
        ("studio_turn", json!({ "degrees": 90 }), &["turn 90"]),
        ("studio_turn", json!({ "by": -15 }), &["turn by -15"]),
        (
            "studio_add",
            json!({ "kind": "placeable", "template": "footlker001" }),
            &["add placeable footlker001"],
        ),
        (
            "studio_add",
            json!({ "kind": "creature", "template": "n_x", "x": 1, "y": 2, "z": 3 }),
            &["add creature n_x 1 2 3"],
        ),
        (
            "studio_add",
            json!({ "source": "kotor", "model": "plc_x", "x": 1, "y": 2, "z": 3 }),
            &["add prop kotor plc_x 1 2 3"],
        ),
        (
            "studio_delete",
            json!({ "target": "prop 0" }),
            &["select prop 0", "delete"],
        ),
        ("studio_undo", json!({}), &["undo"]),
        (
            "studio_camera",
            json!({ "x": 1, "y": 2, "z": 3, "yaw": 90, "pitch": -10 }),
            &["camera 1 2 3 90 -10"],
        ),
        (
            "studio_camera",
            json!({ "target": "sun" }),
            &["select sun", "frame"],
        ),
    ];
    for (name, args, wanted) in good {
        assert_eq!(
            lines(name, args.clone()).expect(name),
            wanted,
            "{name} {args}"
        );
    }
    let bad = [
        ("studio_select", json!({}), "needs the argument target"),
        (
            "studio_select",
            json!({ "target": "a", "more": "yes" }),
            "true or false",
        ),
        (
            "studio_move",
            json!({ "x": 1, "y": 2 }),
            "do not fit together",
        ),
        (
            "studio_move",
            json!({ "x": 1, "y": 2, "z": 3, "dx": 1 }),
            "do not fit together",
        ),
        (
            "studio_move",
            json!({ "x": "1", "y": 2, "z": 3 }),
            "takes a number",
        ),
        ("studio_turn", json!({ "angle": 4 }), "no argument angle"),
        (
            "studio_add",
            json!({ "kind": "tree", "template": "x" }),
            "takes one of placeable",
        ),
        (
            "studio_add",
            json!({ "kind": "placeable", "template": "x\nui quit" }),
            "a text on one line",
        ),
        ("studio_undo", json!({ "all": true }), "It takes none."),
    ];
    for (name, args, wanted) in bad {
        let why = lines(name, args.clone()).expect_err(name);
        assert!(why.contains(wanted), "{name} {args}: {why}");
    }
}

/// The highest effect that each tool may have. A tool that only shows
/// something changes nothing in the project, and no tool does what only the
/// player does.
#[test]
fn each_tool_has_a_highest_effect() {
    for (tool, most) in [
        ("studio_status", Effect::Reads),
        ("studio_query", Effect::Reads),
        ("studio_shot", Effect::View),
        ("studio_open", Effect::View),
        ("studio_select", Effect::View),
        ("studio_camera", Effect::View),
        ("studio_undo", Effect::Edits),
        ("studio_move", Effect::Edits),
        ("studio_add", Effect::Edits),
        ("studio_delete", Effect::Edits),
        ("studio_save", Effect::Writes),
        ("studio_run", Effect::Writes),
    ] {
        assert_eq!(tools::most(tool), most, "{tool}");
    }
}

/// Studio takes every file of the inbox in the order of their names. The files
/// that were written while AI access was off are renamed and never run. A
/// folder or a link with the name of such a file is no file with lines.
#[test]
fn the_inbox_has_every_file_in_order() {
    let temp = Temp::new("m6-inbox");
    let folder = temp.0.as_path();
    let write = |names: &[&str]| {
        for name in names {
            std::fs::write(folder.join(name), "save\n").expect(name);
        }
    };
    let names = |files: Vec<PathBuf>| -> Vec<String> {
        let name = |file: &PathBuf| file.file_name().map(|name| name.to_string_lossy().into());
        files.iter().filter_map(name).collect()
    };
    write(&["inbox-old-1.txt", "inbox.tmp", "live.json", "my-inbox.txt"]);
    std::fs::create_dir(folder.join("inbox-0.txt")).expect("makes a folder");
    #[cfg(unix)]
    std::os::unix::fs::symlink(folder.join("live.json"), folder.join("inbox-00.txt"))
        .expect("makes a link");
    assert!(!agent_link::set_aside(folder).expect("nothing waits"));
    write(&[
        "inbox.txt",
        "inbox-10-2.txt",
        "inbox-10-1.txt",
        "inbox-9.txt",
    ]);
    let waiting = [
        "inbox-10-1.txt",
        "inbox-10-2.txt",
        "inbox-9.txt",
        "inbox.txt",
    ];
    assert_eq!(names(agent_link::inboxes(folder)), waiting);

    assert!(agent_link::set_aside(folder).expect("sets them aside"));
    assert_eq!(names(agent_link::inboxes(folder)), Vec::<String>::new());
    let mut left: Vec<PathBuf> = (std::fs::read_dir(folder).expect("reads").flatten())
        .map(|entry| entry.path())
        .filter(|path| !path.ends_with("inbox-00.txt"))
        .collect();
    left.sort();
    assert_eq!(
        names(left),
        [
            "inbox-0.txt",
            "inbox-old-10-1.txt",
            "inbox-old-10-2.txt",
            "inbox-old-9.txt",
            "inbox-old.txt",
            "inbox.tmp",
            "live.json",
            "my-inbox.txt",
        ]
    );
}

/// Studio moves a file of the inbox to `inbox.taken` before it runs the lines.
/// What an earlier Studio left there is removed. A folder with that name gets
/// another name, so the inbox goes on, and what is in the folder stays.
#[test]
fn something_with_the_name_inbox_taken_does_not_stop_the_inbox() {
    let temp = Temp::new("m6-inbox-taken");
    let folder = temp.0.as_path();
    let taken = || agent_link::taken(folder).expect("a free name");
    let free = folder.join("inbox.taken");
    assert_eq!(taken(), free);
    std::fs::write(&free, "save\n").expect("writes");
    assert_eq!(taken(), free);
    assert!(!free.exists());
    for n in 1..=2 {
        std::fs::create_dir(&free).expect("makes a folder");
        std::fs::write(free.join("mine.txt"), format!("{n}")).expect("writes");
        assert_eq!(taken(), free);
        assert!(!free.exists());
        let kept = folder.join(format!("inbox.taken-{n}")).join("mine.txt");
        let kept = std::fs::read_to_string(kept).expect("the folder's file");
        assert_eq!(kept, format!("{n}"));
    }
}

/// A question becomes the command line that answers it.
#[test]
fn a_question_makes_a_command_line() {
    let line = |what: &str, of: Option<&str>| {
        let query = QUERIES.iter().find(|query| query.what == what).expect(what);
        query.line(of)
    };
    for (what, of, wanted) in [
        ("commands", None, ""),
        ("objects", None, "list"),
        ("details", Some("placeable 3"), "details placeable 3"),
        ("conversation", Some("k_hbas"), "conversation k_hbas show"),
        ("floor", None, "floormap"),
        ("floor", Some("4"), "floormap 4"),
        ("floor_heights", Some("1 2"), "floor 1 2"),
        ("distance", Some("a to b"), "measure a to b"),
    ] {
        assert_eq!(line(what, of).as_deref(), Ok(wanted), "{what}");
    }
    for (what, of, wanted) in [
        ("details", None, "needs the argument \"of\""),
        ("objects", Some("x"), "does not take the argument \"of\""),
        ("floor", Some("4 5"), "does not fit the question floor"),
        (
            "floor_heights",
            Some("1 2 3"),
            "does not fit the question floor_heights",
        ),
        (
            "distance",
            Some("a b"),
            "does not fit the question distance",
        ),
    ] {
        let why = line(what, of).expect_err(what);
        assert!(why.contains(wanted), "{why}");
    }
}

/// A question stays the same question, whatever `of` says. A text of several
/// words made other commands before, such as `conversation x delete entry 0`.
#[test]
fn a_question_is_no_other_command() {
    let texts = [
        "a b",
        "x delete entry 0",
        "k_hbas text entry 0 hello",
        "x end",
        "1 2",
        "1 2 3",
        "a to b",
        "a to b; delete",
        "x\" delete \"y",
        "x\nsave",
        "x\rsave",
        "\"",
        "list",
        "edit undo",
        "x\u{2028}save",
    ];
    let mut ran = 0;
    for query in QUERIES.iter().filter(|query| !query.of.is_empty()) {
        for of in texts {
            let Ok(line) = query.line(Some(of)) else {
                continue;
            };
            ran += 1;
            let words = tools::words_of(&line);
            let known = table::find(&as_words(&words), false).unwrap_or_else(|| panic!("{line}"));
            assert_eq!(known.effect, Effect::Reads, "{} {of:?}: {line}", query.what);
            assert_eq!(
                known.row.usage, query.usage,
                "{} {of:?}: {line}",
                query.what
            );
            // The whole text is in the line. A name with spaces is one word.
            let said: String = words.concat();
            assert!(said.contains(&of.replace(char::is_whitespace, "")) || said.contains(of));
        }
    }
    assert!(ran > 20, "only {ran} questions made a line");
}

/// A text that a tool puts into a line comes out as the same one word, or the
/// tool refuses it.
#[test]
fn a_word_of_a_tool_stays_one_word() {
    for text in ["", "a", "a b", "é ü", "a\tb", " a ", "a\\", "a b\\", "edit"] {
        let line = format!("select {}", tools::word(text).expect(text));
        assert_eq!(tools::words_of(&line), ["select", text]);
    }
    for text in ["\"", "a\" b", "a\nb", "a\rb"] {
        assert!(tools::word(text).is_err(), "{text:?}");
    }
    let add = TOOLS.iter().find(|tool| tool.name == "studio_add");
    let args = |template: &str| object(json!({ "kind": "placeable", "template": template }));
    let lines = |template: &str| add.expect("studio_add").lines(&args(template));
    let made = lines("a 1 2 3").expect("a line");
    assert_eq!(made, ["add placeable \"a 1 2 3\""]);
    for template in ["a\" 1 2 3", "a\nundo"] {
        assert!(lines(template).is_err(), "{template:?}");
    }
}
