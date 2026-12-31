//! `kjk mod guide` prints the documents about making mods. The program has
//! them in itself, because a player has kjk and not its source code. The
//! numbers of the rules come from the rulebook that the game plays by.

use std::fmt::Write as _;

use mod_manager::{Error, Result, own};
use rules::{Entry, Kind};
use serde::Serialize;

use crate::mod_templates::{self, Lesson};

/// The longest document that a guide prints whole, in bytes. A longer one
/// needs a section, and a longer section names its smaller parts.
const WHOLE: usize = 16 * 1024;

/// The most rules that one search prints.
const MOST_RULES: usize = 25;

/// Where the text of a guide comes from.
enum Source {
    /// A document, and the name of its file.
    Document(&'static str, &'static str),
    /// The rulebook.
    Rules,
    /// The lessons about the templates of `kjk mod new`.
    Templates,
}

struct Topic {
    name: &'static str,
    about: &'static str,
    source: Source,
}

/// A topic with the document `$file`, a path in kjk's source code.
macro_rules! document {
    ($name:literal, $about:literal, $file:literal) => {
        Topic {
            name: $name,
            about: $about,
            source: Source::Document(include_str!(concat!("../../../", $file)), $file),
        }
    };
}

static TOPICS: [Topic; 23] = [
    document!(
        "skill",
        "The rules and the way of working for an AI that changes or makes mods",
        "skills/kjk-mods/SKILL.md"
    ),
    document!(
        "making-a-mod",
        "How to make a mod, check it, draw it, try it and share it, and what each template makes",
        "docs/modding-sdk/making-a-mod.md"
    ),
    Topic {
        name: "templates",
        about: "What to change first in a mod from each template of `kjk mod new`, with examples",
        source: Source::Templates,
    },
    document!(
        "models",
        "Models, lightsabers with their blades, and pictures",
        "docs/modding-sdk/models-and-pictures.md"
    ),
    document!(
        "records",
        "Every file of a mod without code, such as mod.toml, changes to tables and files, Force powers, lightsaber styles, texts, scripts and areas",
        "docs/modding-sdk/tier1-spec.md"
    ),
    document!(
        "vehicles",
        "Vehicles, ships and animals to ride, with their seats, guns, parts, rooms and pilots, and fights between ships",
        "docs/VEHICLES.md"
    ),
    document!(
        "star-systems",
        "Star systems, planets, stations, landing sites, and how ships travel between them",
        "docs/STAR-SYSTEMS.md"
    ),
    document!(
        "scripts",
        "Scripts that react to what happens in the game, with every event and function",
        "docs/modding-sdk/tier2-spec.md"
    ),
    document!(
        "campaign",
        "Tables that a mod keeps in the save, trades, the clock of the game, and new creatures",
        "docs/modding-sdk/campaign.md"
    ),
    document!(
        "factions",
        "Factions with ranks, fame and infamy, duels, wars, bounties and safe zones",
        "docs/modding-sdk/factions.md"
    ),
    document!(
        "interactions",
        "Moves of two characters, unconscious characters, stealth and noises",
        "docs/modding-sdk/interactions.md"
    ),
    document!(
        "screens",
        "Screens of a mod with tables and buttons",
        "docs/modding-sdk/screens.md"
    ),
    document!(
        "animations",
        "Animations for moves of two characters and for the seats of vehicles",
        "docs/modding-sdk/animations.md"
    ),
    document!(
        "vehicle-scripts",
        "The functions for vehicles and ships in the NWScript files of KOTOR mods",
        "docs/modding-sdk/vehicle-scripts.md"
    ),
    document!(
        "event-log",
        "How to list everything that happened in a recorded game",
        "docs/modding-sdk/event-log.md"
    ),
    Topic {
        name: "rules",
        about: "Every number of the rules that a mod can change, such as the damage of lightsabers",
        source: Source::Rules,
    },
    document!(
        "menus",
        "The colours, the fonts and the layouts of the menus",
        "docs/UI-LAYOUTS.md"
    ),
    document!(
        "menu-parts",
        "The sliders, bars and other parts that a layout of a menu can place",
        "docs/UI-COMPONENTS.md"
    ),
    document!(
        "features",
        "Settings of a mod, its keys, its combat mode, its data in saves, co-op, and the mods that work with kjk",
        "docs/MODS.md"
    ),
    document!(
        "code",
        "WebAssembly that changes how the game works",
        "docs/modding-sdk/tier3-spec.md"
    ),
    document!(
        "hooks",
        "The functions of WebAssembly that kjk can call, and their data",
        "docs/WASM.md"
    ),
    document!(
        "studio",
        "kjk Studio, areas, new maps and baked light",
        "docs/modding-sdk/studio/GUIDE.md"
    ),
    document!(
        "studio-commands",
        "How an AI works in kjk Studio, and every command of Studio",
        "docs/modding-sdk/studio/AGENT.md"
    ),
];

/// The names of the topics.
pub fn topics() -> impl Iterator<Item = &'static str> {
    TOPICS.iter().map(|topic| topic.name)
}

/// A part of a guide that somebody can ask for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Section {
    /// What to ask for. It is a number, the name of a part of the rules, or
    /// the heading of a part of a long section.
    pub section: String,
    pub title: String,
}

/// The fields of a [`GuideAnswer`] with the text of kjk's own guides.
pub const KEPT: &[&str] = &["text", "sections"];

/// The answer of `kjk mod guide`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct GuideAnswer {
    /// The topic, unless the answer lists the topics.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub topic: Option<&'static str>,
    /// The text as Markdown.
    pub text: String,
    /// The sections of the guide, when the answer has only a part of it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sections: Vec<Section>,
}

/// The guide about `topic`, or the list of the topics. `section` picks a part
/// of it by the number or the words of its heading, or a smaller part by the
/// words of a heading inside a section. For the rules, it picks a
/// part of the rulebook, or the rules that have all of its words.
pub fn guide(topic: Option<&str>, section: Option<&str>) -> Result<GuideAnswer> {
    let Some(named) = topic else {
        let list = TOPICS.iter().map(|topic| {
            let Topic { name, about, .. } = topic;
            format!("- `kjk mod guide {name}`: {about}.\n")
        });
        return Ok(GuideAnswer {
            topic: None,
            text: format!(
                "The guides for makers of mods:\n\n{}",
                list.collect::<String>()
            ),
            sections: Vec::new(),
        });
    };
    let named = named.trim().to_ascii_lowercase();
    let topic = TOPICS.iter().find(|topic| topic.name == named);
    let topic = topic.ok_or_else(|| {
        let names: Vec<&str> = topics().collect();
        Error::bad(own!("kjk has no guide with the name {named}."))
            .hint(own!("the guides are {}", names.join(", "); &names.join(", ")))
    })?;
    let section = section.map(str::trim).filter(|section| !section.is_empty());
    let (text, sections) = match topic.source {
        Source::Document(text, _) => document(topic.name, without_header(text), section)?,
        Source::Rules => rulebook(section)?,
        Source::Templates => templates(section)?,
    };
    Ok(GuideAnswer {
        topic: Some(topic.name),
        text,
        sections,
    })
}

/// How to read one section of the guide `topic`.
fn how(topic: &str, example: &str) -> String {
    format!(
        "This guide is long, so kjk prints one section at a time. `kjk mod guide {topic} {example}` prints section {example}."
    )
}

fn no_section(topic: &str, section: &str) -> Error {
    Error::bad(own!("The guide {topic} has no section {section}."))
        .hint(own!("kjk mod guide {topic} lists the sections"))
}

/// The document `text`, or the part of it that `section` names.
fn document(
    topic: &str,
    text: &'static str,
    section: Option<&str>,
) -> Result<(String, Vec<Section>)> {
    let parts = parts(text, "## ");
    let sections = || -> Vec<Section> {
        let numbered = parts.iter().enumerate().skip(1);
        numbered
            .map(|(number, (title, _))| Section {
                section: number.to_string(),
                title: title.to_string(),
            })
            .collect()
    };
    if let Some(section) = section {
        let found = match section.parse::<usize>() {
            Ok(number) => parts.get(number).copied().filter(|_| number > 0),
            Err(_) => with_words(&parts, section),
        };
        let (_, text) = found.ok_or_else(|| no_section(topic, section))?;
        return Ok(section_of(topic, text));
    }
    if text.len() <= WHOLE {
        return Ok((for_players(text), Vec::new()));
    }
    let sections = sections();
    let mut short = for_players(parts[0].1);
    let _ = write!(short, "\n\n{}\n\n", how(topic, "2"));
    for Section { section, title } in &sections {
        let _ = writeln!(short, "- {section}. {title}");
    }
    Ok((short, sections))
}

/// The part among `sections` whose heading is `words`, or has them. A part of
/// a section has a heading too. The larger parts come first.
fn with_words<'t>(sections: &[(&'t str, &'t str)], words: &str) -> Option<(&'t str, &'t str)> {
    // A heading can have the marks of code, and nobody has to write them.
    let bare = |text: &str| text.to_lowercase().replace('`', "");
    let wanted = bare(words);
    let mut all: Vec<_> = sections.iter().skip(1).copied().collect();
    let mut larger = all.clone();
    for mark in SMALLER {
        let below = larger.iter().flat_map(|(_, text)| parts_below(text, mark));
        larger = below.collect();
        all.extend(&larger);
    }
    let named = |same: fn(&str, &str) -> bool| {
        let mut all = all.iter();
        all.find(|(title, _)| same(&bare(title), &wanted)).copied()
    };
    named(|title, wanted| title == wanted).or_else(|| named(|title, wanted| title.contains(wanted)))
}

/// The starts of the headings below a section, from the largest one.
const SMALLER: [&str; 2] = ["### ", "#### "];

/// The parts of `text` whose headings start with `mark`.
fn parts_below<'t>(text: &'t str, mark: &str) -> impl Iterator<Item = (&'t str, &'t str)> {
    parts(text, mark).into_iter().skip(1)
}

/// The section `text` of the guide `topic`. A section that is longer than
/// [`WHOLE`] ends after the last smaller part that fits, and then it lists the
/// others. A long section without smaller parts is whole.
fn section_of(topic: &str, text: &str) -> (String, Vec<Section>) {
    let marks = SMALLER.iter().filter(|mark| !text.starts_with(**mark));
    let mut smaller = marks.map(|mark| parts(text, mark));
    let smaller = smaller.find(|parts| parts.len() > 1);
    let Some(smaller) = smaller.filter(|_| text.len() > WHOLE) else {
        return (for_players(text), Vec::new());
    };
    let mut end = smaller[0].1.len();
    let mut left = smaller.iter().skip(1).peekable();
    while let Some((_, part)) = left.next_if(|(_, part)| end + part.len() <= WHOLE) {
        end += part.len();
    }
    let sections: Vec<Section> = left
        .map(|(title, _)| Section {
            section: title.replace('`', ""),
            title: title.to_string(),
        })
        .collect();
    let mut short = for_players(&text[..end]);
    if let Some(Section { section, .. }) = sections.first() {
        let _ = write!(
            short,
            "\n\nThis section is long, and it has more parts. `kjk mod guide {topic} \"{section}\"` prints the first one of them:\n\n"
        );
    }
    for Section { title, .. } in &sections {
        let _ = writeln!(short, "- {title}");
    }
    (short, sections)
}

/// `text` without the lines between `---` at the start of a skill, which are
/// for AI programs.
fn without_header(text: &str) -> &str {
    let header = text.strip_prefix("---\n");
    let body = header.and_then(|text| text.split_once("\n---\n"));
    body.map_or(text, |(_, body)| body.trim_start())
}

/// The part of `text` before its first heading that starts with `mark`,
/// and then each such heading, without a number of its own, with the text below
/// it.
fn parts<'t>(text: &'t str, mark: &str) -> Vec<(&'t str, &'t str)> {
    let mut starts = vec![("", 0)];
    let (mut at, mut in_code) = (0, false);
    for line in text.split_inclusive('\n') {
        if line.starts_with("```") {
            in_code = !in_code;
        }
        if let Some(title) = line.strip_prefix(mark).filter(|_| !in_code) {
            let title = title.trim();
            let bare = title.trim_start_matches(|c: char| c.is_ascii_digit());
            starts.push((bare.strip_prefix(". ").unwrap_or(title), at));
        }
        at += line.len();
    }
    let ends = starts.iter().skip(1).map(|(_, start)| *start);
    let ends: Vec<usize> = ends.chain([text.len()]).collect();
    let part = |((title, start), end): (&(_, usize), usize)| (*title, &text[*start..end]);
    starts.iter().zip(ends).map(part).collect()
}

/// `text` for somebody who has kjk and not its source code. A link to another
/// guide becomes the command that prints it. Any other link keeps its words.
fn for_players(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(middle) = rest.find("](") {
        let target = &rest[middle + 2..];
        let (Some(open), Some(end)) = (rest[..middle].rfind('['), target.find(')')) else {
            out.push_str(&rest[..middle + 2]);
            rest = target;
            continue;
        };
        let (words, target) = (&rest[open + 1..middle], &target[..end]);
        out.push_str(&rest[..open]);
        let topic = topic_of(target).filter(|_| !target.starts_with("http"));
        // The words of a link can be the name of the file.
        let of_file = topic.is_some() && topic == topic_of(words.trim_matches('`'));
        if !of_file {
            out.push_str(words);
        }
        match topic {
            Some(topic) if of_file => {
                let _ = write!(out, "`kjk mod guide {topic}`");
            }
            Some(topic) => {
                let _ = write!(out, " (`kjk mod guide {topic}`)");
            }
            None if target.starts_with("http") => {
                let _ = write!(out, " ({target})");
            }
            None => {}
        }
        rest = &rest[middle + 2 + end + 1..];
    }
    out.push_str(rest);
    for topic in &TOPICS {
        if let Source::Document(_, file) = topic.source {
            let command = format!("kjk mod guide {}", topic.name);
            out = out.replace(file, &command).replace(name_of(file), &command);
        }
    }
    let out = out.replace("docs/RULEBOOK.md", "kjk mod guide rules");
    with_notes(out.trim_end())
}

const SOURCE: &str = " in kjk's source code";

/// How the documents name a thing that a player does not have, and the note
/// that a guide has after such a name.
const NOT_FOR_PLAYERS: [(&str, &str); 6] = [
    ("docs/", SOURCE),
    ("crates/", SOURCE),
    ("samples/", SOURCE),
    ("skills/", SOURCE),
    ("data/", SOURCE),
    ("kjk gui ", " (only in a developer's build of kjk)"),
];

/// `text` with a note after each name of a thing that a player does not have.
/// Blocks of code stay as they are.
fn with_notes(text: &str) -> String {
    const CODE: &str = "```";
    let parts = text.split(CODE).enumerate();
    let noted = parts.map(|(number, part)| match number % 2 {
        0 => prose_with_notes(part),
        _ => part.to_string(),
    });
    noted.collect::<Vec<_>>().join(CODE)
}

/// [`with_notes`] for a text without blocks of code.
fn prose_with_notes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let first = |rest: &str| {
        let ends = NOT_FOR_PLAYERS.iter().flat_map(|(name, note)| {
            let places = rest.match_indices(name);
            places.filter_map(|(at, _)| Some((at, name_end(rest, at, name)?, *note)))
        });
        ends.min_by_key(|(at, ..)| *at)
    };
    while let Some((_, end, note)) = first(rest) {
        out.push_str(&rest[..end]);
        if !rest[end..].starts_with(note) {
            out.push_str(note);
        }
        rest = &rest[end..];
    }
    out + rest
}

/// Where the name ends that starts with `start` at the byte `at` of `text`. A
/// name between backticks ends after the second one. Any other name is a path
/// without spaces. The answer is `None` in the middle of a word or a path.
fn name_end(text: &str, at: usize, start: &str) -> Option<usize> {
    let before = text[..at].chars().next_back();
    if before == Some('`') {
        return Some(at + text[at..].find('`')? + 1);
    }
    let in_path = |c: char| c.is_ascii_alphanumeric() || "/._-".contains(c);
    if before.is_some_and(in_path) || !start.ends_with('/') {
        return None;
    }
    let path = text[at..].split(|c| !in_path(c)).next()?;
    let path = path.trim_end_matches('.');
    (path.len() > start.len()).then_some(at + path.len())
}

/// The name of the file at the path `file`.
fn name_of(file: &str) -> &str {
    file.rsplit('/').next().unwrap_or(file)
}

/// The topic whose document the link `target` names.
fn topic_of(target: &str) -> Option<&'static str> {
    let file = name_of(target.split('#').next()?);
    let has = |topic: &&Topic| match topic.source {
        Source::Document(_, own) => name_of(own) == file,
        Source::Rules => file == "RULEBOOK.md",
        Source::Templates => file == mod_templates::LESSON_FILE,
    };
    TOPICS.iter().find(has).map(|topic| topic.name)
}

/// The list of the lessons about the templates, or the lesson that `section`
/// names. A lesson has the name of its template. It also has a number in the
/// list, and the words of its heading and of its line in the list find it too.
fn templates(section: Option<&str>) -> Result<(String, Vec<Section>)> {
    let lessons = || mod_templates::lessons().zip(1..);
    if let Some(section) = section {
        let wanted = section.to_lowercase();
        let named = |name: &str, number: usize| name == wanted || number.to_string() == wanted;
        let has_words = |lesson: &Lesson| {
            let heading = lesson.text.lines().next().unwrap_or("");
            [heading, &lesson.about]
                .iter()
                .any(|text| text.to_lowercase().contains(&wanted))
        };
        let found = lessons()
            .find(|(lesson, number)| named(lesson.name, *number))
            .or_else(|| lessons().find(|(lesson, _)| has_words(lesson)));
        let (lesson, _) = found.ok_or_else(|| no_section("templates", section))?;
        let text = mod_templates::lesson_text(lesson.text, false);
        return Ok((for_players(&text), Vec::new()));
    }
    let sections: Vec<Section> = mod_templates::lessons()
        .map(|lesson| Section {
            section: lesson.name.to_string(),
            title: lesson.about,
        })
        .collect();
    let mut text = String::from(
        "`kjk mod new` makes a new mod from a template. kjk has a lesson about each template. It says what the files do, what to change first and how to see the result. `kjk mod guide templates saber` prints the lesson about the template `saber`. The file `TEMPLATE.md` in the folder of a new mod has the same text.\n\n",
    );
    for Section { section, title } in &sections {
        let _ = writeln!(text, "- `{section}`: {title}.");
    }
    Ok((text, sections))
}

/// The parts of the rulebook, or the rules that `section` names.
fn rulebook(section: Option<&str>) -> Result<(String, Vec<Section>)> {
    let Some(wanted) = section else {
        // Some parts of the rulebook only explain something.
        let has_rules = |entry: &&Entry| rules::under(entry.path).any(Entry::is_rule);
        let parts = rules::BOOK
            .iter()
            .filter(|entry| entry.depth <= 1 && !entry.is_rule())
            .filter(has_rules);
        let sections: Vec<Section> = parts
            .map(|entry| Section {
                section: entry.path.into(),
                title: entry.title.into(),
            })
            .collect();
        let mut text = String::from(
            "Each number of kjk's rules has a name, such as `force.pool.refill_ms`. A mod changes a number in a file of its folder `rules/`:\n\n```toml\n[force.pool]\nrefill_ms = 10000\n```\n\n`kjk mod check` says when a name is unknown, and it names the lowest and the highest value when a number is outside them.\n\n",
        );
        text.push_str("`kjk mod guide rules \"force points\"` prints the rules that have these words. The name of a part prints every rule in it, such as `kjk mod guide rules force.pool`. These are the parts:\n\n");
        for Section { section, title } in &sections {
            let _ = writeln!(text, "- `{section}`: {title}");
        }
        return Ok((text, sections));
    };
    let whole = wanted.to_lowercase();
    let rules = || rules::BOOK.iter().filter(|entry| entry.is_rule());
    let below = |entry: &&Entry| {
        let rest = entry.path.strip_prefix(whole.as_str());
        rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
    };
    let mut found: Vec<&Entry> = rules().filter(below).collect();
    let by_words = found.is_empty();
    if by_words {
        let words: Vec<&str> = whole.split_whitespace().collect();
        let fits = |text: &str| words.iter().all(|word| text.contains(word));
        let how_well = |entry: &Entry| {
            let name = format!("{} {}", entry.title, entry.path).to_lowercase();
            let all = format!("{name} {} {}", entry.summary, entry.detail).to_lowercase();
            [fits(&name), fits(&all)].iter().position(|fits| *fits)
        };
        let mut ranked: Vec<(usize, &Entry)> = rules()
            .filter_map(|entry| Some((how_well(entry)?, entry)))
            .collect();
        ranked.sort_by_key(|(rank, _)| *rank);
        found = ranked.into_iter().map(|(_, entry)| entry).collect();
    }
    if found.is_empty() {
        return Err(
            Error::bad(own!("The rules have nothing with the text {wanted}.")).hint(
                "kjk mod guide rules lists the parts of the rules, and fewer words find more",
            ),
        );
    }
    let (mut text, all) = (String::new(), found.len());
    if by_words {
        found.truncate(MOST_RULES);
    }
    for entry in &found {
        rule(&mut text, entry);
    }
    if found.len() < all {
        let _ = writeln!(
            text,
            "{} more rules have these words. Use more words to see fewer of them.",
            all - found.len()
        );
    }
    Ok((text.trim_end().to_string(), Vec::new()))
}

/// One rule, with its name in a file of a mod.
fn rule(out: &mut String, entry: &Entry) {
    let _ = writeln!(
        out,
        "**{}** is {}. In a mod: `{} = {}`\n",
        entry.title,
        entry.value(),
        entry.path,
        in_a_file(entry)
    );
    for text in [entry.summary, entry.detail] {
        if !text.is_empty() {
            let _ = writeln!(out, "{text}\n");
        }
    }
}

/// The value of a rule as a file of a mod writes it.
fn in_a_file(entry: &Entry) -> String {
    match entry.kind {
        Kind::Rule { array: true, .. } => format!("[{}]", entry.values.join(", ")),
        _ => entry.values.concat(),
    }
}
