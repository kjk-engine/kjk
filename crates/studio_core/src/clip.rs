//! Objects copied out of a project and pasted into another, or into the
//! same one (`docs/modding-sdk/studio/GUIDE.md`).
//!
//! A copy (`Clip::of`) holds what is selected: each object's GIT entry as
//! the project has it, the templates of the project's own that they use,
//! and the props, panels, collision boxes, ambient effects, lamps and
//! lights placed by hand (`level_data::area::AreaFile`).

use fmt_odyssey::ResType;
use fmt_odyssey::gff::{Gff, GffStruct};
use level_data::area::{AreaFile, EntryKind};

use crate::editor::Target;
use crate::git::{self, Kind};
use crate::project::Project;
use crate::template::Template;

/// The first line of a copy.
pub const HEAD: &str = "kjk studio copy 1";
/// The line between a copy's own fields and its level-data area entries.
const AREA_MARK: &str = "# studio-area";

/// What was copied.
#[derive(Debug, Clone, PartialEq)]
pub struct Clip {
    pub game: String,
    /// The middle of what was copied, in metres.
    pub centre: [f32; 3],
    /// The objects' GIT entries, each by its kind.
    pub entries: Vec<(Kind, GffStruct)>,
    /// The project's own templates they use, by name.
    pub templates: Vec<(String, Template)>,
    /// The props, panels, boxes, effects, lamps and lights.
    pub area: AreaFile,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(text: &str) -> Result<Vec<u8>, String> {
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        return Err("a copy's bytes are not hexadecimal".into());
    }
    (0..text.len() / 2)
        .map(|at| {
            u8::from_str_radix(&text[at * 2..at * 2 + 2], 16)
                .map_err(|_| "a copy's bytes are not hexadecimal".to_string())
        })
        .collect()
}

fn read_triple(item: Option<&toml_edit::Item>) -> Option<[f32; 3]> {
    let arr = item?.as_array()?;
    if arr.len() != 3 {
        return None;
    }
    let mut out = [0.0f32; 3];
    for (slot, val) in out.iter_mut().zip(arr.iter()) {
        let num = val
            .as_float()
            .or_else(|| val.as_integer().map(|v| v as f64))? as f32;
        if !num.is_finite() {
            return None;
        }
        *slot = num;
    }
    Some(out)
}

impl Clip {
    /// A copy of `targets` of `project`, round `centre`. Targets that are
    /// not things placed in the level (the entry, a room, a fitted light,
    /// the sun) are left out.
    pub fn of(project: &Project, targets: &[Target], centre: [f32; 3]) -> Clip {
        let mut clip = Clip {
            game: project.game.clone(),
            centre,
            entries: Vec::new(),
            templates: Vec::new(),
            area: AreaFile {
                module: "clip".to_string(),
                ..AreaFile::default()
            },
        };
        for target in targets {
            match *target {
                Target::Object(kind, index) => {
                    let Some(item) = git::item(&project.git, kind, index) else {
                        continue;
                    };
                    let entry = git::entry_at(&project.git, kind, index);
                    if let Some(made) = entry.and_then(|entry| {
                        project
                            .templates
                            .get(&entry.template)
                            .map(|made| (entry.template, made))
                    }) && !clip.templates.iter().any(|(name, _)| *name == made.0)
                    {
                        clip.templates.push((made.0, made.1.clone()));
                    }
                    clip.entries.push((kind, item.clone()));
                }
                Target::Prop(at) => clip
                    .area
                    .props
                    .extend(project.area_file.props.get(at).cloned()),
                Target::Panel(at) => clip
                    .area
                    .panels
                    .extend(project.area_file.panels.get(at).cloned()),
                Target::Box(at) => clip
                    .area
                    .boxes
                    .extend(project.area_file.boxes.get(at).cloned()),
                Target::Lamp(at) => clip
                    .area
                    .lamps
                    .extend(project.area_file.lamps.get(at).cloned()),
                Target::Effect(at) => clip
                    .area
                    .effects
                    .extend(project.area_file.effects.get(at).cloned()),
                Target::Light(at) => clip
                    .area
                    .lights
                    .extend(project.area_file.lights.get(at).cloned()),
                Target::Room(_) | Target::Entry | Target::Fitted(_) | Target::Sun => {}
            }
        }
        clip
    }

    /// Whether it holds nothing: none of what `of` copies.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
            && self.area.props.is_empty()
            && self.area.panels.is_empty()
            && self.area.boxes.is_empty()
            && self.area.effects.is_empty()
            && self.area.lamps.is_empty()
            && self.area.lights.is_empty()
    }

    /// The copy as text.
    pub fn write(&self) -> String {
        let mut git = git::empty();
        let mut kinds = Vec::new();
        for (kind, item) in &self.entries {
            git::push(&mut git, *kind, item.clone());
            kinds.push(crate::quoted(kind_word(*kind)));
        }
        let mut out = format!(
            "{HEAD}\ngame = {}\ncentre = [{:?}, {:?}, {:?}]\nkinds = [{}]\ngit = \"{}\"\n",
            crate::quoted(&self.game),
            self.centre[0],
            self.centre[1],
            self.centre[2],
            kinds.join(", "),
            hex(&git.write()),
        );
        for (name, made) in &self.templates {
            out.push_str(&format!(
                "\n[[template]]\nname = {}\nkind = {}\nfrom = {}\ngff = \"{}\"\n",
                crate::quoted(name),
                crate::quoted(crate::template::extension(made.restype)),
                crate::quoted(&made.from),
                hex(&made.gff.write()),
            ));
        }
        let mut area = self.area.clone();
        if area.module.is_empty() {
            area.module = "clip".to_string();
        }
        out.push_str(&format!("\n{AREA_MARK}\n{}", area.write()));
        out
    }

    /// Reads a copy produced by `write`.
    pub fn read(text: &str) -> Result<Clip, String> {
        let text = text.replace("\r\n", "\n");
        let rest = text
            .strip_prefix(HEAD)
            .ok_or("this is not a copy of kjk Studio objects")?;
        let (fields, area_src) = rest.split_once(AREA_MARK).unwrap_or((rest, ""));
        let document: toml_edit::DocumentMut = fields
            .parse()
            .map_err(|error| format!("the copy does not read: {error}"))?;
        let text_of = |key: &str| {
            document
                .get(key)
                .and_then(toml_edit::Item::as_str)
                .map(str::to_string)
                .ok_or(format!("the copy has no {key}"))
        };
        let centre = read_triple(document.get("centre"))
            .ok_or("the copy has no centre of three finite numbers")?;
        let kinds: Vec<Kind> = document
            .get("kinds")
            .and_then(toml_edit::Item::as_array)
            .map(|values| {
                values
                    .iter()
                    .filter_map(|value| kind_of(value.as_str()?))
                    .collect()
            })
            .unwrap_or_else(Vec::new);
        let git = Gff::parse(&unhex(&text_of("git")?)?)
            .map_err(|error| format!("the copy's objects do not read: {error}"))?;
        let mut taken: std::collections::BTreeMap<Kind, usize> = std::collections::BTreeMap::new();
        let mut entries = Vec::new();
        for kind in kinds {
            let at = taken.entry(kind).or_insert(0);
            let item = git::item(&git, kind, *at)
                .ok_or("the copy names more objects than it holds")?
                .clone();
            *at += 1;
            entries.push((kind, item));
        }
        let mut templates = Vec::new();
        if let Some(tables) = document
            .get("template")
            .and_then(toml_edit::Item::as_array_of_tables)
        {
            for table in tables {
                let field = |key: &str| {
                    table
                        .get(key)
                        .and_then(toml_edit::Item::as_str)
                        .map(str::to_string)
                        .ok_or(format!("a copied template has no {key}"))
                };
                let extension = field("kind")?;
                let restype = crate::template::TYPES
                    .iter()
                    .find(|(_, of)| *of == extension)
                    .map(|(restype, _)| *restype)
                    .ok_or(format!("{extension} is not a template's kind"))?;
                let gff = Gff::parse(&unhex(&field("gff")?)?)
                    .map_err(|error| format!("a copied template does not read: {error}"))?;
                let name = field("name")?.to_ascii_lowercase();
                let from = field("from")?.to_ascii_lowercase();
                let named = [Some(&name), Some(&from).filter(|from| !from.is_empty())];
                if let Some(wrong) = named
                    .into_iter()
                    .flatten()
                    .find(|name| !crate::resource_name(name))
                {
                    return Err(format!(
                        "Invalid template name {wrong:?} in pasted data: use 1–16 letters, \
                         digits, _, -, +, or !."
                    ));
                }
                templates.push((name, Template { restype, from, gff }));
            }
        }
        let area = if area_src.trim().is_empty() {
            AreaFile {
                module: "clip".to_string(),
                ..AreaFile::default()
            }
        } else {
            AreaFile::parse(area_src)?
        };
        Ok(Clip {
            game: text_of("game")?,
            centre,
            entries,
            templates,
            area,
        })
    }
}

fn kind_word(kind: Kind) -> &'static str {
    match kind {
        Kind::Creature => "creature",
        Kind::Placeable => "placeable",
        Kind::Door => "door",
        Kind::Waypoint => "waypoint",
        Kind::Trigger => "trigger",
        Kind::Sound => "sound",
        Kind::Encounter => "encounter",
        Kind::Store => "store",
    }
}

fn kind_of(word: &str) -> Option<Kind> {
    Kind::ALL.into_iter().find(|kind| kind_word(*kind) == word)
}

/// The template field a GIT entry of `kind` names its template by.
fn template_label(kind: Kind) -> &'static str {
    if kind == Kind::Store {
        "ResRef"
    } else {
        "TemplateResRef"
    }
}

/// Puts `clip` into `project` with its middle at `at`: the targets added,
/// in the order the copy holds them. `taken` says whether the install has
/// a template of a name, which a pasted template must not take.
pub fn paste(
    project: &mut Project,
    clip: &Clip,
    at: [f32; 3],
    taken: &dyn Fn(&str) -> bool,
) -> Result<Vec<Target>, String> {
    if !clip.game.eq_ignore_ascii_case(&project.game) {
        return Err(format!(
            "the copy is of {}'s objects, and this project is of {}",
            clip.game, project.game
        ));
    }
    if clip.is_empty() {
        return Err("the copy holds nothing".into());
    }
    if !at.iter().all(|v| v.is_finite()) || !clip.centre.iter().all(|v| v.is_finite()) {
        return Err("paste coordinates must be finite".into());
    }
    // Finding 70: validate area entries before mutating the project.
    let mut validated = clip.area.clone();
    if validated.module.is_empty() {
        validated.module = "clip".to_string();
    }
    validated.check()?;

    let by: [f32; 3] = std::array::from_fn(|axis| at[axis] - clip.centre[axis]);
    let moved =
        |point: [f32; 3]| -> [f32; 3] { std::array::from_fn(|axis| point[axis] + by[axis]) };

    let mut renamed: std::collections::BTreeMap<String, String> = std::collections::BTreeMap::new();
    for (name, made) in &clip.templates {
        let lower = name.to_ascii_lowercase();
        match project.templates.get(&lower) {
            Some(had) if had.restype == made.restype && had.gff == made.gff => {}
            _ if taken(&lower) || project.templates.contains_key(&lower) => {
                let templates = &project.templates;
                let fresh = crate::template::fresh_name(&made.from.to_ascii_lowercase(), |cand| {
                    templates.contains_key(cand)
                        || taken(cand)
                        || clip
                            .templates
                            .iter()
                            .any(|(other, _)| other.eq_ignore_ascii_case(cand))
                });
                let mut inserted = made.clone();
                inserted.from = inserted.from.to_ascii_lowercase();
                project.templates.insert(fresh.clone(), inserted);
                renamed.insert(lower, fresh);
            }
            _ => {
                let mut inserted = made.clone();
                inserted.from = inserted.from.to_ascii_lowercase();
                project.templates.insert(lower, inserted);
            }
        }
    }
    let mut added = Vec::new();
    for (kind, item) in &clip.entries {
        let mut item = item.clone();
        let label = template_label(*kind);
        if let Some(name) = item.resref(label).map(|name| name.to_ascii_lowercase())
            && let Some(fresh) = renamed.get(&name)
        {
            git::set_field(
                &mut item,
                label,
                fmt_odyssey::gff::GffValue::ResRef(fresh.clone().into_bytes()),
            );
        }
        let index = git::push(&mut project.git, *kind, item);
        let entry =
            git::entry_at(&project.git, *kind, index).ok_or("a pasted object does not read")?;
        let next_pos = moved(entry.position);
        if !next_pos.iter().all(|v| v.is_finite()) {
            return Err("pasted object position is not finite".into());
        }
        git::set_position(&mut project.git, *kind, index, next_pos);
        added.push(Target::Object(*kind, index));
    }
    for prop in &clip.area.props {
        let mut prop = prop.clone();
        prop.position = moved(prop.position);
        if prop.name.is_empty()
            || project
                .area_file
                .props
                .iter()
                .any(|had| had.name == prop.name)
        {
            prop.name = project.fresh_entry_name(EntryKind::Prop, "prop");
        }
        project.area_file.props.push(prop);
        added.push(Target::Prop(project.area_file.props.len() - 1));
    }
    for panel in &clip.area.panels {
        let mut panel = panel.clone();
        panel.position = moved(panel.position);
        if panel.name.is_empty()
            || project
                .area_file
                .panels
                .iter()
                .any(|had| had.name == panel.name)
        {
            panel.name = project.fresh_entry_name(EntryKind::Panel, "panel");
        }
        project.area_file.panels.push(panel);
        added.push(Target::Panel(project.area_file.panels.len() - 1));
    }
    for shape in &clip.area.boxes {
        let mut shape = shape.clone();
        shape.centre = moved(shape.centre);
        if shape.name.is_empty()
            || project
                .area_file
                .boxes
                .iter()
                .any(|had| had.name == shape.name)
        {
            shape.name = project.fresh_entry_name(EntryKind::Box, "box");
        }
        project.area_file.boxes.push(shape);
        added.push(Target::Box(project.area_file.boxes.len() - 1));
    }
    for effect in &clip.area.effects {
        let mut effect = effect.clone();
        effect.at = moved(effect.at);
        if effect.name.is_empty()
            || project
                .area_file
                .effects
                .iter()
                .any(|had| had.name == effect.name)
        {
            effect.name = project.fresh_entry_name(EntryKind::Effect, "effect");
        }
        project.area_file.effects.push(effect);
        added.push(Target::Effect(project.area_file.effects.len() - 1));
    }
    for lamp in &clip.area.lamps {
        let mut lamp = lamp.clone();
        lamp.at = moved(lamp.at);
        if lamp.name.is_empty()
            || project
                .area_file
                .lamps
                .iter()
                .any(|had| had.name == lamp.name)
        {
            lamp.name = project.fresh_entry_name(EntryKind::Lamp, "lamp");
        }
        project.area_file.lamps.push(lamp);
        added.push(Target::Lamp(project.area_file.lamps.len() - 1));
    }
    for light in &clip.area.lights {
        let mut light = light.clone();
        light.at = moved(light.at);
        if light.name.is_empty()
            || project
                .area_file
                .lights
                .iter()
                .any(|had| had.name == light.name)
        {
            light.name = project.fresh_entry_name(EntryKind::Light, "light");
        }
        project.area_file.lights.push(light);
        added.push(Target::Light(project.area_file.lights.len() - 1));
    }
    Ok(added)
}

/// The restype of a template a GIT entry of `kind` names, for a check that
/// the install has it.
pub fn template_type(kind: Kind) -> Option<ResType> {
    crate::template::restype(kind)
}
