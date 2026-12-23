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

type Line = Vec<String>;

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
fn examples(character: bool) -> Vec<(&'static Row, Vec<Line>)> {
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

/// The patterns of the commands in the function `name` of a file. A match
/// inside an arm belongs to the command of the arm. A match on `rest` comes
/// after the name of a conversation, which a line has before those words.
struct Arms<'a> {
    name: &'a str,
    inside: bool,
    /// Each arm of a match: the ways to write its pattern.
    found: Vec<Vec<Vec<Piece>>>,
}

fn slices(pat: &syn::Pat) -> Vec<Vec<Piece>> {
    match pat {
        syn::Pat::Slice(slice) => vec![slice.elems.iter().map(piece).collect()],
        syn::Pat::Or(or) => or.cases.iter().flat_map(slices).collect(),
        syn::Pat::Paren(paren) => slices(&paren.pat),
        _ => Vec::new(),
    }
}

impl<'ast> Visit<'ast> for Arms<'_> {
    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
        self.inside = item.sig.ident == self.name;
        syn::visit::visit_item_fn(self, item);
        self.inside = false;
    }

    fn visit_expr_match(&mut self, found: &'ast syn::ExprMatch) {
        let mut arms: Vec<_> = found.arms.iter().map(|arm| slices(&arm.pat)).collect();
        if matches!(&*found.expr, syn::Expr::Path(on) if on.path.is_ident("rest")) {
            for pattern in arms.iter_mut().flatten() {
                pattern.insert(0, Piece::Any);
            }
        }
        if self.inside && arms.iter().any(|arm| !arm.is_empty()) {
            self.found
                .extend(arms.into_iter().filter(|arm| !arm.is_empty()));
        } else {
            syn::visit::visit_expr_match(self, found);
        }
    }
}

/// Where Studio runs its commands: the file, the function, and the word that
/// an outer function took away.
const RUNS: [(&str, &str, &str); 11] = [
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
    ("kjk_studio/src/character.rs", "handle_command", ""),
];

/// Patterns of the code that are no command: they answer how a command is
/// written, or they pass words on to a function that matches them.
const NO_COMMAND: [&str; 3] = ["panel ..", "ground ..", "floor .."];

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

fn arms_of(file: &str, function: &str, before: &str) -> Vec<Vec<Vec<Piece>>> {
    let code = syn::parse_file(&read(&format!("crates/{file}"))).expect("Rust code");
    let mut arms = Arms {
        name: function,
        inside: false,
        found: Vec::new(),
    };
    arms.visit_file(&code);
    assert!(
        !arms.found.is_empty(),
        "{file} has no commands in {function}"
    );
    for pattern in arms.found.iter_mut().flatten() {
        if !before.is_empty() {
            pattern.insert(0, Piece::OneOf(vec![before.to_string()]));
        }
    }
    arms.found
}

/// The table and the code have the same commands. A command that somebody adds
/// to only one of them makes this test fail.
#[test]
fn the_table_has_every_command_of_the_code() {
    let passed_on: Vec<String> = (RUNS.iter())
        .filter(|(_, _, before)| !before.is_empty())
        .map(|(_, _, before)| format!("{before} .."))
        .collect();
    let arms: Vec<_> = (RUNS.into_iter())
        .flat_map(|(file, function, before)| arms_of(file, function, before))
        .filter(|arm| {
            (arm.iter()).all(|pattern| {
                let shown = shown(pattern);
                !passed_on.contains(&shown) && !NO_COMMAND.contains(&&*shown)
            })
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
            if !arms.iter().flatten().any(|pattern| fits(pattern, &line)) {
                wrong.push(format!("the code has no command {}", line.join(" ")));
            }
        }
    }
    for arm in &arms {
        let fits_a_row = (rows.iter())
            .flat_map(|(_, lines)| lines)
            .any(|line| arm.iter().any(|pattern| fits(pattern, &as_words(line))));
        if !fits_a_row && !arm.iter().any(|pattern| in_table(pattern)) {
            let arm: Vec<String> = arm.iter().map(|pattern| shown(pattern)).collect();
            wrong.push(format!("the table has no command {}", arm.join(" or ")));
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

/// Studio takes every file of the inbox in the order of their names. The files
/// that were written while AI access was off are renamed and never run.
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
    assert!(!agent_link::set_aside(folder, false).expect("nothing waits"));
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

    assert!(!agent_link::set_aside(folder, true).expect("keeps them"));
    assert_eq!(names(agent_link::inboxes(folder)), waiting);
    assert!(agent_link::set_aside(folder, false).expect("sets them aside"));
    assert_eq!(names(agent_link::inboxes(folder)), Vec::<String>::new());
    let mut left: Vec<PathBuf> = (std::fs::read_dir(folder).expect("reads").flatten())
        .map(|entry| entry.path())
        .collect();
    left.sort();
    assert_eq!(
        names(left),
        [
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
        ("details", None, "needs the argument of"),
        ("objects", Some("x"), "takes no argument of"),
    ] {
        let why = line(what, of).expect_err(what);
        assert!(why.contains(wanted), "{why}");
    }
}
