//! Tests for milestone M5 of the mod manager: `kjk mod guide`, which prints
//! the guides for makers of mods.

use std::fs;
use std::path::{Path, PathBuf};

use kjk::mod_guide::{guide, topics};
use kjk::mod_tools::Tools;
use mod_manager::{mcp, readme};
use serde_json::{Value, json};

use crate::mod_manager_m1::kjk;
use crate::mod_manager_m2::Mcp;

/// The files in `folder`, with the folders below it.
fn files_in(folder: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).expect("a folder of the source code");
    let paths = entries.map(|entry| entry.expect("an entry").path());
    paths
        .flat_map(|path| match path.is_dir() {
            true => files_in(&path),
            false => vec![path],
        })
        .collect()
}

/// What a maker of mods reads, with its place: the templates, the skill, the
/// descriptions of the MCP tools, and the messages of the program.
fn read_by_makers() -> Vec<(String, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = files_in(&root.join("crates/kjk/templates"));
    files.push(root.join("skills/kjk-mods/SKILL.md"));
    let mut texts = Vec::new();
    for file in files {
        if let Ok(text) = fs::read_to_string(&file) {
            texts.push((file.display().to_string(), text));
        }
    }
    let kjk = kjk("guide-paths");
    let mut server = Mcp::new(&kjk, None).with_maker(&Tools);
    let tools = server.modern("tools/list", json!({}))["result"]["tools"].to_string();
    texts.push(("the MCP tools".into(), tools));
    let instructions = [mcp::INSTRUCTIONS, mcp::MAKING_INSTRUCTIONS].concat();
    texts.push(("the MCP instructions".into(), instructions));
    texts.push(("the README of the mods folder".into(), readme::TEXT.into()));
    // The messages are in the code. A comment is no message, and the guides
    // name their own files.
    for folder in ["mod_manager", "mod_assets", "record", "kjk"] {
        for file in files_in(&root.join("crates").join(folder).join("src")) {
            let name = file.file_name().expect("a name").to_string_lossy();
            let other = folder == "kjk" && !(name.contains("mod_") || name == "cli_manager.rs");
            if other || name == "mod_guide.rs" || name.contains("_probes") {
                continue;
            }
            let code = fs::read_to_string(&file).expect("the code");
            let lines = code.lines().filter(|line| {
                let line = line.trim_start();
                !(line.starts_with("//") && !line.starts_with("///"))
            });
            // The help of a command comes from the comments with three slashes.
            let help = name.starts_with("cli_");
            let lines = lines.filter(|line| help || !line.trim_start().starts_with("///"));
            let said: Vec<&str> = lines.collect();
            texts.push((file.display().to_string(), said.join("\n")));
        }
    }
    texts
}

/// A player has kjk and not its source code. Whatever kjk says to a maker of
/// mods names a guide and no path of the source code, and that guide exists.
#[test]
fn a_maker_never_needs_the_source_code() {
    let mut named = 0;
    for (place, text) in read_by_makers() {
        for path in ["docs/", "samples/", "crates/"] {
            let line = text.lines().find(|line| line.contains(path));
            assert_eq!(line, None, "{place}");
        }
        for command in text.split("kjk mod guide ").skip(1) {
            let end = command.find(['`', '\n', '{']);
            let closed = end.is_some_and(|end| command[end..].starts_with('`'));
            let command = command[..end.unwrap_or(command.len())].replace('\\', "");
            let (topic, rest) = command.split_once(' ').unwrap_or((&command, ""));
            let topic = topic.trim_end_matches(['"', '.', ',', ':']);
            if topic.is_empty() || topic.starts_with(['<', '[']) {
                continue;
            }
            // The section is a number, words in quotes, or one word at the end
            // of the command.
            let quoted = rest
                .strip_prefix('"')
                .and_then(|rest| rest.split('"').next());
            let word = rest.split(' ').next().filter(|word| !word.is_empty());
            let alone = |word: &&str| word.parse::<u8>().is_ok() || (closed && *word == rest);
            let section = quoted.or(word.filter(alone));
            let answer = guide(Some(topic), section);
            assert!(answer.is_ok(), "{place}: kjk mod guide {topic} {section:?}");
            named += 1;
        }
    }
    assert!(named > 10, "{named}");
}

/// Every guide prints, whole or by its sections. A text names a file of the
/// source code only when it says that the file is there.
#[test]
fn every_guide_prints() {
    assert_eq!(topics().collect::<Vec<_>>(), mcp::GUIDES);
    let list = guide(None, None).expect("the topics").text;
    for topic in topics() {
        assert!(list.contains(&format!("`kjk mod guide {topic}`")), "{list}");
        let whole = guide(Some(topic), None).expect("a guide");
        assert!(!whole.text.starts_with("---"), "{topic}");
        // An AI reads at most about 25,000 tokens at once.
        assert!(whole.text.len() < 60_000, "{topic}: {}", whole.text.len());
        let mut texts = vec![whole.text];
        for one in &whole.sections {
            let part = guide(Some(topic), Some(&one.section)).expect("a section");
            assert!(part.text.len() > 20, "{topic} {}", one.section);
            texts.push(part.text);
            if topic != "rules" {
                let by_title = guide(Some(topic), Some(&one.title)).expect("a section");
                // The lesson about a template is a text of its own.
                let heading = if topic == "templates" { "# " } else { "## " };
                assert!(by_title.text.starts_with(heading), "{topic} {}", one.title);
            }
        }
        if topic == "rules" {
            continue;
        }
        for text in &texts {
            assert!(!text.contains("](") && !text.contains(".md)"), "{topic}");
            // The command of a guide takes the place of the name of its file.
            let twice = |other: &str| {
                text.contains(&format!("kjk mod guide {other} (`kjk mod guide {other}`)"))
            };
            assert!(
                !text.contains("/kjk mod guide") && !topics().any(twice),
                "{topic}"
            );
            for (name, note) in [
                ("`docs/", " in kjk's source code"),
                ("`kjk gui ", " (only in a developer's build of kjk)"),
            ] {
                for rest in text.split(name).skip(1) {
                    let after = rest.split_once('`').expect("the end of the name").1;
                    assert!(after.starts_with(note), "{topic}: {after}");
                }
            }
        }
    }
    // The list of the templates says what each of them makes.
    let list = guide(Some("templates"), None).expect("the templates").text;
    for lesson in kjk::mod_templates::lessons() {
        let line = format!("- `{}`: {}.\n", lesson.name, lesson.about);
        assert!(lesson.about.len() > 10 && list.contains(&line), "{line}");
    }
    for (topic, section, words) in [
        ("records", "power shapes", "[[power]]"),
        ("records", "5", "[[power]]"),
        ("records", "shops", "MarkUp"),
        ("records", "pushing and pulling", "EffectForcePushed"),
        ("models", "colours of blades", "w_lsabregold01"),
        ("skill", "error codes", "REV_CONFLICT"),
        ("rules", "running speed", "movement.ground.base_speed = "),
        ("rules", "movement.ground", "movement.ground.base_speed = "),
        (
            "rules",
            "movement.ground.base_speed",
            "movement.ground.base_speed = ",
        ),
    ] {
        let part = guide(Some(topic), Some(section)).expect(section);
        let one = part.text.lines().filter(|line| line.starts_with("## "));
        assert!(one.count() < 2, "{topic} {section} is one part");
        assert!(
            part.text.contains(words),
            "{topic} {section}: {}",
            part.text
        );
    }
    for (topic, section, hint) in [
        ("nothing", None, "making-a-mod"),
        ("records", Some("99"), "kjk mod guide records"),
        ("records", Some("0"), "kjk mod guide records"),
        ("rules", Some("qqq zzz"), "kjk mod guide rules"),
    ] {
        let refused = guide(Some(topic), section).expect_err("refused");
        let said = refused.hint.expect("a hint");
        assert!(said.contains(hint), "{topic} {section:?}: {said}");
    }
}

/// The guide writes each rule as a line that a mod can have.
#[test]
fn a_mod_can_have_every_rule_of_the_guide() {
    let parts = guide(Some("rules"), None).expect("the parts").sections;
    let chapters = parts.iter().filter(|part| !part.section.contains('.'));
    let mut lines: Vec<String> = Vec::new();
    for chapter in chapters {
        let text = guide(Some("rules"), Some(&chapter.section)).expect("the rules");
        let named = text.text.split("In a mod: `").skip(1);
        lines.extend(named.map(|rest| rest.split('`').next().unwrap_or(rest).to_string()));
    }
    let all = rules::BOOK.iter().filter(|entry| entry.is_rule()).count();
    assert_eq!(lines.len(), all);
    for line in lines {
        let mut book = rules::RuleBook::default();
        let applied = book.apply_toml(&line);
        assert_eq!(applied, Ok(1), "{line}");
        assert!(book.is_default(), "{line}");
    }
}

/// An AI gets the guides over MCP, also while it may only read.
#[test]
fn an_ai_reads_the_guides() {
    let kjk = kjk("guide-mcp");
    crate::mod_manager_m2::set_access(&kjk, "off");
    let mut mcp = Mcp::new(&kjk, None).with_maker(&Tools);
    let answer = |mcp: &mut Mcp, args: Value| mcp.call("guide", args)["structuredContent"].clone();
    let skill = answer(&mut mcp, json!({ "topic": "skill" }));
    assert_eq!(skill["topic"], "skill");
    assert!(
        skill["sections"]
            .as_array()
            .is_some_and(|all| !all.is_empty())
    );
    let making = answer(
        &mut mcp,
        json!({ "topic": "skill", "section": "making a mod" }),
    );
    let text = making["text"].as_str().expect("a text");
    assert!(text.contains("### The templates"), "{text}");
    let wrong = answer(&mut mcp, json!({ "topic": "skill", "section": "nothing" }));
    assert_eq!(wrong["error_code"], "BAD_REQUEST");
}
