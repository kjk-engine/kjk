//! A project's own quests: the games' journal (`global.jrl`) with quests
//! added to it.
//!
//! The games keep every quest in one file. A quest is a category of it: its
//! tag, the name the journal shows, and its entries, each a number and a
//! text. A script or a conversation adds an entry by the quest's tag and
//! the entry's number (`AddJournalQuestEntry`), and an entry marked as the
//! end closes the quest.
//!
//! The file is one for the whole game, so two mods that each brought one
//! would take each other's place. A project therefore saves only its own
//! quests (`Project::own_quest_tags`), as records in `records/quests.rec.toml`
//! (`write_quests_rec`), and kjk adds them to the game's journal when it loads
//! the mod. The original games do not read that file.
//!
//! A record adds a whole quest. When the game has a quest of that tag, the
//! record takes the place of all of it. A record cannot change one entry of a
//! quest, so Studio shows the game's quests and does not change them.

use fmt_odyssey::gff::{Gff, GffField, GffStruct, GffValue, LocString};

/// The name the journal has among the games' files and a project's
/// templates.
pub const NAME: &str = "global";

fn field(label: &str, value: GffValue) -> GffField {
    GffField {
        label: label.as_bytes().to_vec(),
        value,
    }
}

fn set(item: &mut GffStruct, label: &str, value: GffValue) {
    match item
        .fields
        .iter_mut()
        .rev()
        .find(|field| field.label == label.as_bytes())
    {
        Some(field) => field.value = value,
        None => item.fields.push(self::field(label, value)),
    }
}

/// The list `label` of `item`, made where it has none.
fn list<'a>(item: &'a mut GffStruct, label: &str) -> &'a mut Vec<GffStruct> {
    let at = match item
        .fields
        .iter()
        .position(|field| field.label == label.as_bytes())
    {
        Some(at) => at,
        None => {
            item.fields.push(field(label, GffValue::List(Vec::new())));
            item.fields.len() - 1
        }
    };
    let slot = &mut item.fields[at];
    if !matches!(slot.value, GffValue::List(_)) {
        slot.value = GffValue::List(Vec::new());
    }
    match &mut slot.value {
        GffValue::List(items) => items,
        _ => unreachable!("set to a list above"),
    }
}

/// What a text key has in the place of the language. A record can name a line of
/// a mod's `text/*.toml` files by its key, such as `@my-mod.title`, and the line
/// gets its number when the game loads the mod. Studio shows the key as the
/// text, and a save writes it as a key again.
const TEXT_KEY: u32 = u32::MAX;

/// A text of the project's own, with no line of the talk table. A text key is
/// kept as a key, so the game shows the line that it names.
fn own_text(text: &str) -> GffValue {
    GffValue::LocString(own_string(text))
}

fn own_string(text: &str) -> LocString {
    let language = record::text_key(text).map_or(0, |_| TEXT_KEY);
    LocString {
        strref: u32::MAX,
        strings: vec![(language, crate::game_bytes(text))],
    }
}

fn text_of(item: &GffStruct, label: &str) -> String {
    text_or(item, label, &|_| None)
}

/// The text `label` of `item`, else the line of the talk table that it names,
/// which `talk` reads.
fn text_or(item: &GffStruct, label: &str, talk: &dyn Fn(u32) -> Option<String>) -> String {
    let Some(text) = item.locstring(label) else {
        return String::new();
    };
    match text.strings.first() {
        Some((_, bytes)) => crate::game_text(bytes),
        None => talk(text.strref).unwrap_or_else(String::new),
    }
}

fn tag_of(category: &GffStruct) -> String {
    category
        .resref("Tag")
        .or_else(|| {
            category
                .bytes("Tag")
                .map(|tag| String::from_utf8_lossy(tag).into_owned())
        })
        .unwrap_or_else(String::new)
}

/// Whether a quest is a project's own: it names itself. The games' own
/// quests take their names from the talk table.
fn own(category: &GffStruct) -> bool {
    (category.locstring("Name"))
        .is_some_and(|name| name.strref == u32::MAX && !name.strings.is_empty())
}

/// A journal of the project's own quests alone, out of `jrl`. `None` when
/// it has none.
pub fn own_quests(jrl: &Gff) -> Option<Gff> {
    let quests: Vec<GffStruct> = (jrl.root.list("Categories").iter())
        .filter(|category| own(category))
        .cloned()
        .collect();
    if quests.is_empty() {
        return None;
    }
    let mut made = empty();
    *list(&mut made.root, "Categories") = quests;
    Some(made)
}

/// Adds the quests of `more` to `jrl`. A quest whose tag `jrl` has already
/// is left out, and its tag is returned.
pub fn merge(jrl: &mut Gff, more: &Gff) -> Vec<String> {
    let mut had: Vec<String> = tags(jrl)
        .into_iter()
        .map(|tag| tag.to_ascii_lowercase())
        .collect();
    let mut twice = Vec::new();
    for category in more.root.list("Categories") {
        let tag = tag_of(category).to_ascii_lowercase();
        if had.contains(&tag) {
            twice.push(tag);
            continue;
        }
        had.push(tag);
        list(&mut jrl.root, "Categories").push(category.clone());
    }
    twice
}

/// Why `tag` cannot be a quest's tag, if it cannot.
pub fn tag_problem(tag: &str) -> Option<String> {
    let fits = !tag.is_empty()
        && tag.len() <= crate::git::TAG_LEN
        && tag
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_');
    (!fits).then(|| {
        format!(
            "Quest tag must be 1–{} chars (letters, digits, _).",
            crate::git::TAG_LEN
        )
    })
}

/// An empty journal, for a game that has none.
pub fn empty() -> Gff {
    Gff {
        file_type: *b"JRL ",
        root: GffStruct {
            id: u32::MAX,
            fields: vec![field("Categories", GffValue::List(Vec::new()))],
        },
    }
}

fn category_mut<'a>(jrl: &'a mut Gff, tag: &str) -> Option<&'a mut GffStruct> {
    list(&mut jrl.root, "Categories")
        .iter_mut()
        .find(|category| tag_of(category).eq_ignore_ascii_case(tag))
}

/// Adds the quest `tag` to the journal, named `name`, with no entry yet.
/// Refused when the journal has a quest of that tag.
pub fn add_quest(jrl: &mut Gff, tag: &str, name: &str) -> Result<(), String> {
    if let Some(problem) = tag_problem(tag) {
        return Err(problem);
    }
    if name.is_empty() {
        return Err("Quest title cannot be empty.".into());
    }
    if category_mut(jrl, tag).is_some() {
        return Err(format!("Quest \"{tag}\" already exists."));
    }
    let categories = list(&mut jrl.root, "Categories");
    let id = categories.len() as u32;
    categories.push(GffStruct {
        id,
        fields: vec![
            field("Name", own_text(name)),
            field("Tag", GffValue::String(tag.as_bytes().to_vec())),
            field("Priority", GffValue::Dword(4)),
            field("PlanetID", GffValue::Int(-1)),
            field("PlotIndex", GffValue::Int(-1)),
            field("Comment", GffValue::String(Vec::new())),
            field("EntryList", GffValue::List(Vec::new())),
        ],
    });
    Ok(())
}

/// Sets the entry `id` of the quest `tag`: its text, and whether it closes
/// the quest. An entry the quest does not have yet is added, and the
/// entries are kept in the order of their numbers. A text that stays as it is
/// can still be a line of the talk table.
pub fn set_entry(jrl: &mut Gff, tag: &str, id: u32, text: &str, end: bool) -> Result<(), String> {
    if text.is_empty() {
        return Err("Journal entry text cannot be empty.".into());
    }
    let category =
        category_mut(jrl, tag).ok_or_else(|| format!("the journal has no quest {tag}"))?;
    let entries = list(category, "EntryList");
    let numbered = |entry: &GffStruct| entry.int("ID").map(|n| n as u32);
    match entries.iter_mut().find(|entry| numbered(entry) == Some(id)) {
        Some(entry) => {
            if text_of(entry, "Text") != text {
                set(entry, "Text", own_text(text));
            }
            set(entry, "End", GffValue::Word(u16::from(end)));
        }
        None => {
            entries.push(GffStruct {
                id: 0,
                fields: vec![
                    field("ID", GffValue::Dword(id)),
                    field("Text", own_text(text)),
                    field("End", GffValue::Word(u16::from(end))),
                    field("XP_Percentage", GffValue::Float(0f32.to_bits())),
                ],
            });
            entries.sort_by_key(|entry| numbered(entry).unwrap_or(u32::MAX));
            for (at, entry) in entries.iter_mut().enumerate() {
                entry.id = at as u32;
            }
        }
    }
    Ok(())
}

/// Takes the quest `tag` out of the journal.
pub fn drop_quest(jrl: &mut Gff, tag: &str) -> Result<(), String> {
    let categories = list(&mut jrl.root, "Categories");
    let at = categories
        .iter()
        .position(|category| tag_of(category).eq_ignore_ascii_case(tag))
        .ok_or_else(|| format!("the journal has no quest {tag}"))?;
    categories.remove(at);
    Ok(())
}

/// One quest as the editor says it: its tag, its name, and each entry's
/// number, text and whether it closes the quest.
pub type Shown = (String, String, Vec<(u32, String, bool)>);

/// The quest tag of a `global.jrl` category struct.
pub fn category_tag(category: &GffStruct) -> String {
    tag_of(category)
}

/// Finds a quest category in `jrl` by case-insensitive tag.
pub fn category_by_tag<'a>(jrl: &'a Gff, tag: &str) -> Option<&'a GffStruct> {
    jrl.root
        .list("Categories")
        .iter()
        .find(|category| tag_of(category).eq_ignore_ascii_case(tag))
}

/// Replaces an existing quest with the same tag or appends `category` to
/// `jrl`, returning whether an earlier quest was replaced.
pub fn upsert_category(jrl: &mut Gff, category: GffStruct) -> bool {
    let tag = tag_of(&category);
    let categories = list(&mut jrl.root, "Categories");
    if let Some(slot) = categories
        .iter_mut()
        .find(|existing| tag_of(existing).eq_ignore_ascii_case(&tag))
    {
        *slot = category;
        true
    } else {
        categories.push(category);
        false
    }
}

/// The record of `game`'s journal.
pub fn record_of(game: &str) -> String {
    format!("{game}:override/jrl/global")
}

/// Serializes `categories` (the project's own quests and its edits of game
/// quests) into a valid Tier-1 `records/quests.rec.toml` document for
/// `game` (`"k1"` or `"tsl"`).
pub fn write_quests_rec(game: &str, categories: &[GffStruct]) -> String {
    let mut out = format!(
        "record = {}\n\n[fields.Categories]\nadd = [\n",
        crate::quoted(&record_of(game))
    );
    for category in categories {
        let tag = tag_of(category);
        let name = category.locstring("Name");
        let priority = category.int("Priority").unwrap_or(4);
        let planet = category.int("PlanetID").unwrap_or(-1);
        let plot = category.int("PlotIndex").unwrap_or(-1);
        let comment = category
            .bytes("Comment")
            .map(crate::game_text)
            .unwrap_or_else(String::new);
        out.push_str("  { ");
        out.push_str(&format!("Tag = {}", crate::quoted(&tag)));
        out.push_str(&format!(", Name = {}", format_locstring(name)));
        out.push_str(&format!(
            ", Priority = {priority}, PlanetID = {planet}, PlotIndex = {plot}"
        ));
        if !comment.is_empty() {
            out.push_str(&format!(", Comment = {}", crate::quoted(&comment)));
        }
        out.push_str(", EntryList = [");
        for (idx, entry) in category.list("EntryList").iter().enumerate() {
            if idx > 0 {
                out.push_str(", ");
            }
            let id = entry.int("ID").unwrap_or(0);
            let text = entry.locstring("Text");
            let end = entry.int("End").unwrap_or(0);
            let xp = entry.float("XP_Percentage").unwrap_or(0.0);
            out.push_str(&format!(
                "{{ ID = {id}, Text = {}, End = {end}, XP_Percentage = {xp:?} }}",
                format_locstring(text)
            ));
        }
        out.push_str("] },\n");
    }
    out.push_str("]\n");
    out
}

fn format_locstring(loc: Option<&LocString>) -> String {
    let Some(loc) = loc else {
        return "{ text = \"\" }".to_string();
    };
    let quoted = |key: bool| {
        let mut strings = loc.strings.iter();
        let (_, bytes) = strings.find(|(language, _)| (*language == TEXT_KEY) == key)?;
        Some(crate::quoted(&crate::game_text(bytes)))
    };
    let number = (loc.strref != u32::MAX).then(|| loc.strref.to_string());
    match (quoted(true).or(number), quoted(false)) {
        (Some(line), Some(text)) => format!("{{ strref = {line}, text = {text} }}"),
        (Some(line), None) => format!("{{ strref = {line} }}"),
        (None, Some(text)) => format!("{{ text = {text} }}"),
        (None, None) => "{ text = \"\" }".to_string(),
    }
}

/// Parses a `records/quests.rec.toml` file back into `GffStruct` quest
/// categories using `record::parse_record_toml`.
pub fn read_quests_rec(toml_src: &str, source_file: &str) -> Result<Vec<GffStruct>, String> {
    let patches = record::parse_record_toml(toml_src, source_file)?;
    let mut out = Vec::new();
    for patch in patches {
        let Some(op) = patch.fields.get("Categories") else {
            continue;
        };
        let record::FieldOp::ListMut { add, .. } = op else {
            return Err(format!(
                "{source_file}: `Categories` must be a list mutation"
            ));
        };
        for item in add {
            let record::FieldValue::Table(map) = item else {
                return Err(format!(
                    "{source_file}: every `Categories.add` item must be a table"
                ));
            };
            out.push(quest_from_record_table(map, source_file)?);
        }
    }
    Ok(out)
}

fn quest_from_record_table(
    map: &std::collections::BTreeMap<String, record::FieldValue>,
    source_file: &str,
) -> Result<GffStruct, String> {
    let tag = match map.get("Tag") {
        Some(record::FieldValue::Str(s)) => s.clone(),
        _ => return Err(format!("{source_file}: quest entry missing string `Tag`")),
    };
    let name = locstring_from_record_value(map.get("Name"), source_file, "Name")?;
    let priority = int_from_record_value(map.get("Priority")).unwrap_or(4) as u32;
    let planet = int_from_record_value(map.get("PlanetID")).unwrap_or(-1) as i32;
    let plot = int_from_record_value(map.get("PlotIndex")).unwrap_or(-1) as i32;
    let comment = match map.get("Comment") {
        Some(record::FieldValue::Str(s)) => crate::game_bytes(s),
        _ => Vec::new(),
    };
    let mut entries = Vec::new();
    if let Some(record::FieldValue::Array(items)) = map.get("EntryList") {
        for (idx, entry_val) in items.iter().enumerate() {
            let record::FieldValue::Table(emap) = entry_val else {
                return Err(format!(
                    "{source_file}: `EntryList` elements must be tables"
                ));
            };
            let id = int_from_record_value(emap.get("ID")).unwrap_or(0) as u32;
            let text = locstring_from_record_value(emap.get("Text"), source_file, "Text")?;
            let end = int_from_record_value(emap.get("End")).unwrap_or(0) as u16;
            let xp = match emap.get("XP_Percentage") {
                Some(record::FieldValue::Float(f)) => *f as f32,
                Some(record::FieldValue::Int(i)) => *i as f32,
                _ => 0.0,
            };
            entries.push(GffStruct {
                id: idx as u32,
                fields: vec![
                    field("ID", GffValue::Dword(id)),
                    field("Text", GffValue::LocString(text)),
                    field("End", GffValue::Word(end)),
                    field("XP_Percentage", GffValue::Float(xp.to_bits())),
                ],
            });
        }
    }
    Ok(GffStruct {
        id: 0,
        fields: vec![
            field("Name", GffValue::LocString(name)),
            field("Tag", GffValue::String(tag.as_bytes().to_vec())),
            field("Priority", GffValue::Dword(priority)),
            field("PlanetID", GffValue::Int(planet)),
            field("PlotIndex", GffValue::Int(plot)),
            field("Comment", GffValue::String(comment)),
            field("EntryList", GffValue::List(entries)),
        ],
    })
}

fn int_from_record_value(val: Option<&record::FieldValue>) -> Option<i64> {
    match val {
        Some(record::FieldValue::Int(i)) => Some(*i),
        Some(record::FieldValue::Bool(b)) => Some(i64::from(*b)),
        _ => None,
    }
}

fn locstring_from_record_value(
    val: Option<&record::FieldValue>,
    source_file: &str,
    label: &str,
) -> Result<LocString, String> {
    match val {
        Some(record::FieldValue::Str(s)) => Ok(own_string(s)),
        Some(record::FieldValue::Table(map)) => {
            let strref = int_from_record_value(map.get("strref"))
                .and_then(|v| u32::try_from(v).ok())
                .unwrap_or(u32::MAX);
            let mut strings = Vec::new();
            if let Some(record::FieldValue::Str(key)) = map.get("strref") {
                strings.push((TEXT_KEY, crate::game_bytes(key)));
            }
            if let Some(record::FieldValue::Str(s)) = map.get("text") {
                strings.push((0, crate::game_bytes(s)));
            }
            Ok(LocString { strref, strings })
        }
        None => Ok(LocString {
            strref: u32::MAX,
            strings: Vec::new(),
        }),
        _ => Err(format!("{source_file}: invalid `{label}` LocString value")),
    }
}

/// The quest `tag` of the journal, if it has it.
pub fn quest(jrl: &Gff, tag: &str) -> Option<Shown> {
    quest_with(jrl, tag, &|_| None)
}

/// The quest `tag` of the journal, if it has it. `talk` reads a line of the
/// talk table, which has the names and the texts of the game's quests.
pub fn quest_with(jrl: &Gff, tag: &str, talk: &dyn Fn(u32) -> Option<String>) -> Option<Shown> {
    let category = category_by_tag(jrl, tag)?;
    let entries = category
        .list("EntryList")
        .iter()
        .filter_map(|entry| {
            Some((
                entry.int("ID")? as u32,
                text_or(entry, "Text", talk),
                entry.int("End").unwrap_or(0) != 0,
            ))
        })
        .collect();
    Some((tag_of(category), text_or(category, "Name", talk), entries))
}

/// Every quest's tag in the journal, in the file's order.
pub fn tags(jrl: &Gff) -> Vec<String> {
    (jrl.root.list("Categories").iter()).map(tag_of).collect()
}

/// The quest entries the script `source` adds: each call of
/// `AddJournalQuestEntry` that writes out the quest's tag and the entry's
/// number, as the tag in lowercase and the number. A call in a comment
/// does not count, and neither does a call that takes its tag or its
/// number from a variable.
pub fn added_by_source(source: &str) -> Vec<(String, u32)> {
    const CALL: &str = "AddJournalQuestEntry";
    let code = without_comments(source);
    let mut added = Vec::new();
    let mut from = 0;
    while let Some(found) = code[from..].find(CALL) {
        let start = from + found;
        from = start + CALL.len();
        let before = code[..start].chars().next_back();
        if before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_') {
            continue;
        }
        let rest = code[from..].trim_start();
        let Some(rest) = rest.strip_prefix('(') else {
            continue;
        };
        let Some(rest) = rest.trim_start().strip_prefix('"') else {
            continue;
        };
        let Some(end) = rest.find('"') else {
            continue;
        };
        let tag = rest[..end].to_ascii_lowercase();
        let Some(rest) = rest[end + 1..].trim_start().strip_prefix(',') else {
            continue;
        };
        let rest = rest.trim_start();
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if let Ok(entry) = digits.parse::<u32>() {
            added.push((tag, entry));
        }
    }
    added
}

/// `source` with its comments made blank, its strings kept.
fn without_comments(source: &str) -> String {
    let chars: Vec<char> = source.chars().collect();
    let mut code = String::with_capacity(source.len());
    let mut at = 0;
    let mut in_string = false;
    while at < chars.len() {
        let c = chars[at];
        let next = chars.get(at + 1).copied();
        if in_string {
            code.push(c);
            if c == '\\' && next.is_some() {
                code.extend(next);
                at += 2;
                continue;
            }
            in_string = c != '"';
            at += 1;
        } else if c == '"' {
            in_string = true;
            code.push(c);
            at += 1;
        } else if c == '/' && next == Some('/') {
            while at < chars.len() && chars[at] != '\n' {
                at += 1;
            }
        } else if c == '/' && next == Some('*') {
            at += 2;
            while at < chars.len() && !(chars[at] == '*' && chars.get(at + 1) == Some(&'/')) {
                at += 1;
            }
            at += 2;
            code.push(' ');
        } else {
            code.push(c);
            at += 1;
        }
    }
    code
}

/// The text of a new script that adds the entry `entry` of the quest
/// `tag`, named `name`. `text` is the entry's text, and `end` says whether
/// the entry closes the quest. Comments say what the script does and that
/// an event has to run it.
pub fn entry_script(name: &str, tag: &str, entry: u32, text: &str, end: bool) -> String {
    let closes = if end {
        " This entry closes the quest."
    } else {
        ""
    };
    let text: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    format!(
        "// {name}\n\
         //\n\
         // Adds entry {entry} of the quest {tag} to the player's journal.{closes}\n\
         // The entry reads: \"{text}\"\n\
         //\n\
         // A script runs only when an event runs it. Give this script to an\n\
         // event of an object, such as a creature's OnDeath, a placeable's\n\
         // OnUsed or a trigger's OnEnter. Or give it to one of the level's\n\
         // scripts, OnEnter or OnHeartbeat, in the level panel. A quest does\n\
         // not go back to a lower entry, so running the script again does no\n\
         // harm.\n\
         \n\
         void main()\n\
         {{\n\
         \x20   AddJournalQuestEntry(\"{tag}\", {entry});\n\
         }}\n"
    )
}
