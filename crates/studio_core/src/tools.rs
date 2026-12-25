//! kjk Studio's typed MCP tools, made from the command table
//! ([`crate::table`]).
//!
//! A tool of [`TOOLS`] names the rows that it can run. Its arguments are the
//! values of those rows, with the same names and the same choices. A call
//! becomes the command lines that the inbox would take for the same work, so
//! there is one way to run everything.

use serde_json::{Map, Value, json};

use crate::table::{self, Effect, Part, Row, Takes};

/// A tool that runs commands with typed arguments.
#[derive(Clone, Copy, Debug)]
pub struct Tool {
    pub name: &'static str,
    pub text: &'static str,
    /// The rows of the table that the tool can run, by their usages. The call
    /// runs the first one that its arguments fit.
    pub runs: &'static [&'static str],
    /// Whether the tool takes `target` and selects it first.
    pub target: bool,
}

/// The typed tools of the commands that an AI uses most.
pub static TOOLS: [Tool; 8] = [
    Tool {
        name: "studio_select",
        text: "Selects one thing of the level in kjk Studio. With more, it adds the thing to the current selection.",
        runs: &[],
        target: true,
    },
    Tool {
        name: "studio_move",
        text: "Moves a thing in kjk Studio: to a place with x, y and z, or by a distance with dx, dy and dz. Without target it moves the selection.",
        runs: &["move <x:n> <y:n> <z:n>", "move by <dx:n> <dy:n> <dz:n>"],
        target: true,
    },
    Tool {
        name: "studio_turn",
        text: "Turns a thing in kjk Studio: to a direction with degrees, or by an angle with by. Without target it turns the selection.",
        runs: &["turn <degrees:n>", "turn by <by:n>"],
        target: true,
    },
    Tool {
        name: "studio_add",
        text: "Adds a thing to the level in kjk Studio and selects it: an object with kind and template, or a model that does nothing with source and model. Without a place, an object goes where the camera looks. studio_query with what catalog lists the templates.",
        runs: &[
            "add <kind:placeable|creature|door|waypoint|trigger|sound|store|encounter> <template> [<x:n> <y:n> <z:n>]",
            "add prop <source:kotor|ja> <model> <x:n> <y:n> <z:n>",
        ],
        target: false,
    },
    Tool {
        name: "studio_delete",
        text: "Deletes a thing from the level in kjk Studio. Without target it deletes the selection. studio_undo brings it back.",
        runs: &["delete"],
        target: true,
    },
    Tool {
        name: "studio_save",
        text: "Checks the open project and writes it to the mod's folder. When the player chose Ask first, only the player can save.",
        runs: &["save"],
        target: false,
    },
    Tool {
        name: "studio_undo",
        text: "Undoes the last undo step in kjk Studio, and answers who made it. The last step can be the player's own.",
        runs: &["undo"],
        target: false,
    },
    Tool {
        name: "studio_camera",
        text: "Moves the camera of kjk Studio: to a place with x, y, z, yaw and pitch, or in front of target or the selection.",
        runs: &["camera <x:n> <y:n> <z:n> <yaw:n> <pitch:n>", "frame"],
        target: true,
    },
];

/// The most that the tool `name` may change. Studio compares it with what a
/// line of the tool changes ([`crate::table::Known::effect`]) before the line
/// runs, so a tool that only answers questions never changes the project. The
/// lines of the inbox may do as much as the lines of `studio_run`.
pub fn most(name: &str) -> Effect {
    match name {
        "studio_run" => Effect::Writes,
        // These two change what the window shows, and nothing in the project.
        "studio_open" | "studio_shot" => Effect::View,
        _ => (TOOLS.iter())
            .find(|tool| tool.name == name)
            .map_or(Effect::Reads, Tool::effect),
    }
}

/// What each argument of a typed tool is.
const ABOUT: [(&str, &str); 16] = [
    (
        "target",
        "The thing: a tag such as MetalBox, or a kind and a number such as placeable 3. studio_query with what objects lists the things.",
    ),
    (
        "more",
        "Whether to add the thing to the current selection instead of replacing the selection.",
    ),
    ("x", "Metres along the X axis."),
    ("y", "Metres along the Y axis."),
    ("z", "Metres up."),
    ("dx", "How many metres to move along the X axis."),
    ("dy", "How many metres to move along the Y axis."),
    ("dz", "How many metres to move up."),
    (
        "degrees",
        "The direction in degrees, counterclockwise from +X.",
    ),
    ("by", "How many degrees to turn, counterclockwise."),
    ("kind", "The kind of the object."),
    (
        "template",
        "The template of the object, such as footlker001.",
    ),
    ("source", "The game that the model is from: kotor or ja."),
    ("model", "The name of the model."),
    (
        "yaw",
        "The direction of the camera in degrees, counterclockwise from +X.",
    ),
    (
        "pitch",
        "The tilt of the camera in degrees. A negative number looks down.",
    ),
];

/// What an argument with this name is.
pub fn about(name: &str) -> Option<&'static str> {
    (ABOUT.iter())
        .find(|(own, _)| *own == name)
        .map(|(_, text)| *text)
}

/// The values of a usage, each with whether the command needs it.
fn values(parts: &[Part], needed: bool, found: &mut Vec<(&'static str, Takes, bool)>) {
    for part in parts {
        match part {
            Part::Word(_) => {}
            Part::Value(name, takes) => found.push((*name, takes.clone(), needed)),
            Part::Rest(name) => found.push((*name, Takes::Text, needed)),
            Part::Maybe(inner) => values(inner, false, found),
        }
    }
}

fn values_of(row: &Row) -> Vec<(&'static str, Takes, bool)> {
    let mut found = Vec::new();
    values(&table::parts(row.usage), true, &mut found);
    found
}

impl Tool {
    /// The rows that the tool runs. A test checks that each usage is in the
    /// table.
    pub fn rows(&self) -> Vec<&'static Row> {
        (self.runs.iter())
            .filter_map(|usage| table::rows(false).find(|row| row.usage == *usage))
            .collect()
    }

    /// The strictest effect of the commands that the tool runs.
    pub fn effect(&self) -> Effect {
        (self.rows().iter())
            .map(|row| row.effect)
            .max()
            .unwrap_or(Effect::View)
    }

    /// The properties of the tool's JSON Schema.
    pub fn properties(&self) -> Value {
        let mut properties = Map::new();
        let mut add = |name: &str, mut schema: Value| {
            if let Some(text) = about(name) {
                schema["description"] = json!(text);
            }
            properties.insert(name.to_string(), schema);
        };
        if self.target {
            add("target", json!({ "type": "string" }));
        }
        if self.runs.is_empty() {
            add("more", json!({ "type": "boolean" }));
        }
        for (name, takes, _) in self.rows().into_iter().flat_map(values_of) {
            add(
                name,
                match takes {
                    Takes::Text => json!({ "type": "string" }),
                    Takes::Number => json!({ "type": "number" }),
                    Takes::Whole => json!({ "type": "integer", "minimum": 0 }),
                    Takes::OneOf(words) => json!({ "type": "string", "enum": words }),
                },
            );
        }
        Value::Object(properties)
    }

    /// The arguments that every call needs.
    pub fn needed(&self) -> Vec<&'static str> {
        if self.runs.is_empty() {
            return vec!["target"];
        }
        let rows: Vec<_> = self.rows().into_iter().map(values_of).collect();
        let Some(first) = rows.first() else {
            return Vec::new();
        };
        (first.iter())
            .map(|(name, _, _)| *name)
            .filter(|name| {
                (rows.iter()).all(|row| row.iter().any(|(own, _, needed)| own == name && *needed))
            })
            .collect()
    }

    /// The command lines that a call with `args` runs, or a sentence that says
    /// what is wrong with the arguments.
    pub fn lines(&self, args: &Map<String, Value>) -> Result<Vec<String>, String> {
        let mut lines = Vec::new();
        if let Some(target) = args.get("target") {
            let more = args.get("more").and_then(Value::as_bool) == Some(true);
            let target = text_of("target", &Takes::Text, target)?;
            // `studio_query` lists each thing with its whole command.
            let words: Vec<&str> = (target.split_whitespace())
                .skip_while(|word| ["edit", "select"].contains(word))
                .collect();
            lines.push(format!(
                "select {}{}",
                if more { "more " } else { "" },
                words.join(" ")
            ));
        } else if self.runs.is_empty() {
            return Err(format!("The tool {} needs the argument target.", self.name));
        }
        let given: Vec<&String> = (args.keys())
            .filter(|name| !["target", "more"].contains(&name.as_str()))
            .collect();
        let rows = self.rows();
        if rows.is_empty() {
            return Ok(lines);
        }
        let takes_all = |row: &&&Row| {
            let values = values_of(row);
            (given.iter()).all(|name| values.iter().any(|(own, _, _)| own == name))
                && (values.iter()).all(|(name, _, needed)| !needed || args.contains_key(*name))
        };
        let Some(row) = rows.iter().find(takes_all) else {
            let ways: Vec<String> = (rows.iter())
                .map(|row| {
                    let names: Vec<&str> =
                        values_of(row).iter().map(|(name, _, _)| *name).collect();
                    match (names.is_empty(), self.target) {
                        (true, true) => "target, or no arguments".to_string(),
                        (true, false) => "no arguments".to_string(),
                        _ => names.join(", "),
                    }
                })
                .collect();
            return Err(format!(
                "These arguments do not fit together. The tool {} takes {}.",
                self.name,
                ways.join(", or ")
            ));
        };
        let mut words = Vec::new();
        write(&table::parts(row.usage), args, &mut words)?;
        lines.push(words.join(" "));
        Ok(lines)
    }
}

/// Says what is wrong with the arguments `args` of the tool `name`, whose
/// JSON Schema is `schema`. It knows the parts of JSON Schema that Studio's
/// tools use.
pub fn check(name: &str, schema: &Value, args: &Map<String, Value>) -> Result<(), String> {
    let empty = Map::new();
    let properties = schema["properties"].as_object().unwrap_or(&empty);
    let needed = schema["required"].as_array().into_iter().flatten();
    if let Some(missing) = (needed.filter_map(Value::as_str)).find(|name| !args.contains_key(*name))
    {
        return Err(format!("The tool {name} needs the argument {missing}."));
    }
    for (argument, value) in args {
        let Some(takes) = properties.get(argument) else {
            let names: Vec<&str> = properties.keys().map(String::as_str).collect();
            let takes = if names.is_empty() {
                "It takes none.".to_string()
            } else {
                format!("It takes {}.", names.join(", "))
            };
            return Err(format!(
                "The tool {name} has no argument {argument}. {takes}"
            ));
        };
        if let Err(why) = fits(takes, value) {
            return Err(format!("The argument {argument} takes {why}."));
        }
    }
    Ok(())
}

/// Whether `value` is what `schema` takes. The error says what that is.
fn fits(schema: &Value, value: &Value) -> Result<(), String> {
    if let Some(words) = schema["enum"].as_array() {
        let words: Vec<&str> = words.iter().filter_map(Value::as_str).collect();
        let is_one = value.as_str().is_some_and(|word| words.contains(&word));
        return (is_one.then_some(())).ok_or_else(|| format!("one of {}", words.join(", ")));
    }
    let least = schema["minimum"].as_i64();
    let (right, takes) = match schema["type"].as_str() {
        Some("string") => (value.is_string(), "a text"),
        Some("boolean") => (value.is_boolean(), "true or false"),
        Some("number") => (value.is_number(), "a number"),
        Some("integer") => (
            value
                .as_i64()
                .is_some_and(|number| least.is_none_or(|least| number >= least)),
            "a whole number",
        ),
        Some("array") => (
            (value.as_array())
                .is_some_and(|list| list.iter().all(|one| fits(&schema["items"], one).is_ok())),
            "a list of texts",
        ),
        _ => (true, ""),
    };
    right.then_some(()).ok_or_else(|| match least {
        Some(least) => format!("{takes} of {least} or more"),
        None => takes.to_string(),
    })
}

/// Writes the words of a command with the values of `args`.
fn write(parts: &[Part], args: &Map<String, Value>, words: &mut Vec<String>) -> Result<(), String> {
    for part in parts {
        match part {
            Part::Word(word) => words.push((*word).to_string()),
            Part::Value(name, takes) => {
                let value = args
                    .get(*name)
                    .ok_or_else(|| format!("The argument {name} is missing."))?;
                words.push(word(&text_of(name, takes, value)?)?);
            }
            Part::Rest(name) => {
                if let Some(value) = args.get(*name) {
                    words.push(text_of(name, &Takes::Text, value)?);
                }
            }
            Part::Maybe(inner) => {
                let mut names = Vec::new();
                values(inner, true, &mut names);
                if names.iter().any(|(name, _, _)| args.contains_key(*name)) {
                    write(inner, args, words)?;
                }
            }
        }
    }
    Ok(())
}

/// The text of one argument in a command line.
fn text_of(name: &str, takes: &Takes, value: &Value) -> Result<String, String> {
    match takes {
        Takes::Number => (value.as_f64())
            .filter(|number| number.is_finite())
            .map(|number| number.to_string())
            .ok_or_else(|| format!("The argument {name} takes a number.")),
        Takes::Whole => (value.as_u64())
            .map(|number| number.to_string())
            .ok_or_else(|| format!("The argument {name} takes a whole number of 0 or more.")),
        Takes::OneOf(words) => (value.as_str())
            .filter(|word| words.contains(word))
            .map(str::to_string)
            .ok_or_else(|| format!("The argument {name} takes one of {}.", words.join(", "))),
        Takes::Text => (value.as_str())
            .map(str::trim)
            .filter(|text| !text.is_empty() && is_one_line(text))
            .map(str::to_string)
            .ok_or_else(|| {
                format!("The argument {name} takes a text on one line, without quotation marks.")
            }),
    }
}

/// Whether a command line can have `text` between quotation marks. Any other
/// text could end the word and begin new ones.
fn is_one_line(text: &str) -> bool {
    !text.contains(['"', '\n', '\r'])
}

/// `text` as exactly one word of a command line, in quotation marks when it
/// has a space. A text that cannot be one word is refused.
pub fn word(text: &str) -> Result<String, String> {
    if !is_one_line(text) {
        return Err(
            "A command cannot name anything that has a quotation mark or a line break in its name."
                .into(),
        );
    }
    Ok(if text.contains(char::is_whitespace) || text.is_empty() {
        format!("\"{text}\"")
    } else {
        text.to_string()
    })
}

/// The words of a command line. A part between double quotes is one word,
/// spaces and all, so a value can have a space in it. The word `edit` in
/// front, which `--cmds` needs, is left out.
pub fn words_of(line: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    let (mut quoted, mut any) = (false, false);
    for c in line.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any {
                    words.push(std::mem::take(&mut word));
                    any = false;
                }
            }
            c => {
                word.push(c);
                any = true;
            }
        }
    }
    if any {
        words.push(word);
    }
    if words.len() > 1 && words[0] == "edit" {
        words.remove(0);
    }
    words
}

/// What `studio_query` can answer.
#[derive(Clone, Copy, Debug)]
pub struct Query {
    /// The word for it in `what`.
    pub what: &'static str,
    /// The row that answers it. An empty text stands for the table itself.
    pub usage: &'static str,
    /// What `of` is, when the question needs it.
    pub of: &'static str,
}

/// Every question of `studio_query`.
pub static QUERIES: [Query; 16] = [
    query("commands", "", ""),
    query("objects", "list", ""),
    query("level", "level", ""),
    query("catalog", "catalog", ""),
    query(
        "details",
        "details <target...>",
        "the thing, such as MetalBox or placeable 3",
    ),
    query(
        "conversation",
        "conversation <name> show",
        "the name of the conversation",
    ),
    query("item_properties", "properties", ""),
    query(
        "floor",
        "floormap [<metres:n>]",
        "how many metres apart the places are",
    ),
    query(
        "surface_heights",
        "ground <x:n> <y:n>",
        "x and y, such as 12.5 -3",
    ),
    query(
        "floor_heights",
        "floor <x:n> <y:n>",
        "x and y, such as 12.5 -3",
    ),
    query(
        "distance",
        "measure <from...> to <to...>",
        "two things or places with to between them, such as MetalBox to placeable 3",
    ),
    query("lamps", "lamps list", ""),
    query("effects", "effects list [<text...>]", "a part of the name"),
    query(
        "find_items",
        "item find <text...>",
        "a part of the item's name",
    ),
    query(
        "item",
        "item properties <name>",
        "the name of an item of the project",
    ),
    query("quest", "quest show <tag>", "the tag of the quest"),
];

const fn query(what: &'static str, usage: &'static str, of: &'static str) -> Query {
    Query { what, usage, of }
}

impl Query {
    /// The command line that answers the question about `of`.
    pub fn line(&self, of: Option<&str>) -> Result<String, String> {
        let of = of.map(str::trim).filter(|of| !of.is_empty());
        if self.of.is_empty() && of.is_some() {
            return Err(format!(
                "The question {} does not take the argument \"of\".",
                self.what
            ));
        }
        let Some(row) = table::rows(false).find(|row| row.usage == self.usage) else {
            return Ok(String::new());
        };
        let parts = table::parts(self.usage);
        let own = |part: &Part| match part {
            Part::Word(word) => Some(*word),
            _ => None,
        };
        let mut words: Vec<&str> = parts.iter().map_while(own).collect();
        if let Some(of) = of {
            let mut after: Vec<&str> = parts.iter().rev().map_while(own).collect();
            after.reverse();
            // `of` stands in the place of all values. A question about one
            // name takes the whole text as that name.
            match &parts[words.len()..parts.len() - after.len()] {
                [Part::Value(..)] => words.push(of),
                _ => words.extend(of.split_whitespace()),
            }
            words.append(&mut after);
        }
        // The line is this question and no other command, whatever `of` says.
        if row.fit(&words).is_none() || of.is_some_and(|of| !is_one_line(of)) {
            return Err(match of {
                Some(_) => format!(
                    "The argument \"of\" does not fit the question {}. It must say {}.",
                    self.what, self.of
                ),
                None => format!(
                    "The question {} needs the argument \"of\". It must say {}.",
                    self.what, self.of
                ),
            });
        }
        let words: Result<Vec<String>, String> = words.into_iter().map(word).collect();
        Ok(words?.join(" "))
    }
}
