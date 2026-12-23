//! Unified command bus shared by kjk Studio's GUI shell, `--cmds` script
//! runner, and AI access (plan section 5.12, findings 46, 47, 48).
//!
//! Every edit—whether triggered by a toolbar button, a `--cmds` line, or
//! a command of an AI—passes through [`CommandBus::dispatch`],
//! producing identical editor state and undo history.

use std::collections::BTreeMap;

use level_data::area::{
    BoxRole, CollisionBox, EntryKind, Fixture, Lamp, Light, LinkKind, NavLink, Prop, Source, Sun,
};

use crate::agent_link::AgentLinkState;
use crate::area::{effect_path, new_effect, new_lamp, new_panel, role_from_word};
use crate::blocks::{self, Block};
use crate::editor::{Edit, Editor, Install, Target};
use crate::git::Kind;
use crate::project::Project;
use crate::template;

/// Origin of a Studio command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandSource {
    /// Interactive GUI action from kjk Studio's window.
    Window,
    /// Non-interactive `--cmds` script line.
    Script,
    /// A command of an AI, through MCP or through the inbox.
    AgentLink,
}

/// A Studio command dispatched through [`CommandBus`].
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Applies a single `Edit`.
    Edit(Edit),
    /// Applies several `Edit`s atomically as one undo step.
    EditMany(Vec<Edit>),
    /// Selects a target (or clears selection when `None`).
    Select { target: Option<Target>, add: bool },
    /// Replaces the entire selection.
    SelectAll(Vec<Target>),
    /// Moves all movable selected targets by an offset in metres.
    MoveSelectedBy([f32; 3]),
    /// Moves the primary selected target to an absolute position.
    MoveSelectedTo([f32; 3]),
    /// Sets the facing/yaw of the primary selected target in degrees.
    TurnSelectedTo(f32),
    /// Resizes the primary selected collision box.
    ResizeSelected([f32; 3]),
    /// Scales the primary selected prop or panel.
    ScaleSelected(f32),
    /// Changes the role of the primary selected collision box.
    RoleSelected(BoxRole),
    /// Duplicates all duplicable selected targets.
    DuplicateSelected,
    /// Deletes all deletable selected targets.
    DeleteSelected,
    /// Undoes the last undo step.
    Undo,
    /// Redoes the last undone step.
    Redo,
    /// Saves the project to disk and ends the current edit run.
    Save,
    /// Opens an undo batch (1 batch = 1 undo step, finding 47).
    BeginBatch,
    /// Closes the open undo batch and collapses its edits into one undo step.
    EndBatch,
    /// Updates or removes a script draft through undo (finding 48).
    SetDraft {
        name: String,
        source: Option<String>,
    },
    /// Replaces project content and script drafts from recovery through undo
    /// (finding 48).
    ReplaceRecovered {
        project: Box<Project>,
        drafts: BTreeMap<String, String>,
    },
    /// Writes logic-block script source to a draft AND binds it on an object's
    /// template event atomically in one undo step (finding 48).
    SetBlocks {
        target: Target,
        event: String,
        script_name: String,
        blocks: Vec<Block>,
    },
    /// Applies a template change to `target` using an install reader.
    ChangeTemplate {
        target: Target,
        change: template::Change,
    },
}

/// Result returned after successfully dispatching a command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandOutcome {
    pub message: String,
    pub state_id: u64,
    pub changes: u64,
}

/// Unified dispatcher holding the per-session batch state of AI access
/// (zero global state).
#[derive(Debug, Clone, Default)]
pub struct CommandBus {
    pub agent: AgentLinkState,
    script_batch_start: Option<u64>,
}

impl CommandBus {
    pub fn new(keep_inbox: bool) -> CommandBus {
        CommandBus {
            agent: AgentLinkState::new(keep_inbox),
            script_batch_start: None,
        }
    }

    /// Dispatches `command` without an install template reader.
    pub fn dispatch(
        &mut self,
        editor: &mut Editor,
        source: CommandSource,
        command: Command,
    ) -> Result<CommandOutcome, String> {
        let no_read = |_: &str, _: fmt_odyssey::ResType| None;
        let no_taken = |_: &str| false;
        self.dispatch_with_install(editor, source, command, (&no_read, &no_taken))
    }

    /// Dispatches `command` with `install` template callbacks.
    pub fn dispatch_with_install(
        &mut self,
        editor: &mut Editor,
        source: CommandSource,
        command: Command,
        install: Install<'_>,
    ) -> Result<CommandOutcome, String> {
        if source == CommandSource::AgentLink {
            if matches!(command, Command::ReplaceRecovered { .. }) {
                let err = crate::agent_link::NO_RECOVERY.to_string();
                self.agent.record_error(&err);
                return Err(err);
            }
            if !matches!(command, Command::EndBatch)
                && self.agent.batch_start.is_some()
                && let Some(err) = &self.agent.stopped
            {
                return Err(format!(
                    "Skipped because an earlier command in this batch failed: {err}"
                ));
            }
        }

        let result = self.execute(editor, source, command, install);
        if let Err(ref err) = result
            && source == CommandSource::AgentLink
        {
            self.agent.record_error(err);
        }
        result
    }

    /// Parses and runs a `--cmds` script line through the command bus.
    pub fn run_script_line(
        &mut self,
        editor: &mut Editor,
        line: &str,
    ) -> Result<Option<CommandOutcome>, String> {
        let Some(cmd) = parse_line(line)? else {
            return Ok(None);
        };
        self.dispatch(editor, CommandSource::Script, cmd).map(Some)
    }

    /// Parses and runs a line of an AI through the command bus,
    /// enforcing [`AgentLinkState::allow_command`] before execution
    /// (finding 47).
    pub fn run_agent_line(
        &mut self,
        editor: &mut Editor,
        line: &str,
    ) -> Result<Option<CommandOutcome>, String> {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            return Ok(None);
        }
        let words: Vec<&str> = trimmed.split_whitespace().collect();
        let stripped = match words.first().copied() {
            Some("edit") => &words[1..],
            _ => &words[..],
        };
        if let Err(err) = self.agent.allow_command(stripped) {
            self.agent.record_error(&err);
            return Err(err);
        }
        let cmd = match parse_line(trimmed) {
            Ok(Some(cmd)) => cmd,
            Ok(None) => return Ok(None),
            Err(err) => {
                self.agent.record_error(&err);
                return Err(err);
            }
        };
        self.dispatch(editor, CommandSource::AgentLink, cmd)
            .map(Some)
    }

    fn execute(
        &mut self,
        editor: &mut Editor,
        source: CommandSource,
        command: Command,
        install: Install<'_>,
    ) -> Result<CommandOutcome, String> {
        let message = match command {
            Command::Edit(edit) => {
                editor.apply(edit)?;
                "applied edit".to_string()
            }
            Command::EditMany(edits) => {
                let count = edits.len();
                editor.apply_many(edits)?;
                format!("applied {count} edits")
            }
            Command::Select { target, add } => {
                editor.select(target, add);
                format!("selected {target:?}")
            }
            Command::SelectAll(targets) => {
                let count = targets.len();
                editor.select_all(targets);
                format!("selected {count} targets")
            }
            Command::MoveSelectedBy(delta) => {
                if !delta.iter().all(|v| v.is_finite()) {
                    return Err("a move offset must be finite".into());
                }
                let edits = editor.moves_by(delta);
                editor.apply_many(edits)?;
                "moved selection".to_string()
            }
            Command::MoveSelectedTo(to) => {
                let target = editor.selected.ok_or("nothing is selected")?;
                editor.apply(Edit::Move(target, to))?;
                "moved selected target".to_string()
            }
            Command::TurnSelectedTo(degrees) => {
                let target = editor.selected.ok_or("nothing is selected")?;
                editor.apply(Edit::Turn(target, degrees))?;
                "turned selected target".to_string()
            }
            Command::ResizeSelected(size) => {
                let Some(Target::Box(at)) = editor.selected else {
                    return Err("select a collision box to resize it".into());
                };
                editor.apply(Edit::Resize(at, size))?;
                "resized collision box".to_string()
            }
            Command::ScaleSelected(scale) => match editor.selected {
                Some(Target::Prop(at)) => {
                    editor.apply(Edit::Scale(at, scale))?;
                    "scaled prop".to_string()
                }
                Some(Target::Panel(at)) => {
                    editor.apply(Edit::ScalePanel(at, scale))?;
                    "scaled panel".to_string()
                }
                _ => return Err("select a prop or panel to scale it".into()),
            },
            Command::RoleSelected(role) => {
                let Some(Target::Box(at)) = editor.selected else {
                    return Err("select a collision box to change its role".into());
                };
                editor.apply(Edit::Role(at, role))?;
                format!("set box role to {}", role.word())
            }
            Command::DuplicateSelected => {
                let edits = editor.duplicates();
                editor.apply_many(edits)?;
                "duplicated selection".to_string()
            }
            Command::DeleteSelected => {
                let edits = editor.deletes();
                editor.apply_many(edits)?;
                "deleted selection".to_string()
            }
            Command::Undo => {
                if !editor.undo() {
                    return Err("nothing to undo".into());
                }
                "undid last edit".to_string()
            }
            Command::Redo => {
                if !editor.redo() {
                    return Err("nothing to redo".into());
                }
                "redid edit".to_string()
            }
            Command::Save => {
                let left = editor.save()?;
                if !left.is_empty() {
                    return Err(format!("Studio saved the other files. {}", left.join(" ")));
                }
                "saved project".to_string()
            }
            Command::BeginBatch => {
                match source {
                    CommandSource::AgentLink => {
                        let start = editor.state_id();
                        self.agent.begin_batch(start)?;
                        editor.begin_batch_undo();
                    }
                    CommandSource::Window | CommandSource::Script => {
                        if self.script_batch_start.is_some() {
                            return Err(
                                "A batch is already open; end it before starting another.".into()
                            );
                        }
                        let start = editor.begin_batch_undo();
                        self.script_batch_start = Some(start);
                    }
                }
                "started batch".to_string()
            }
            Command::EndBatch => {
                let (start, stopped) = match source {
                    CommandSource::AgentLink => self.agent.end_batch()?,
                    CommandSource::Window | CommandSource::Script => {
                        let start = self.script_batch_start.take().ok_or("No batch is open.")?;
                        (start, None)
                    }
                };
                let joined = editor.join_undo_since_id(start);
                if let Some(err) = stopped {
                    return Err(format!(
                        "Batch ended after error ({joined} edits joined): {err}"
                    ));
                }
                format!("ended batch ({joined} edits joined into one undo step)")
            }
            Command::SetDraft { name, source } => {
                editor.apply(Edit::SetDraft(name.clone(), source))?;
                format!("updated script draft {name}")
            }
            Command::ReplaceRecovered { project, drafts } => {
                let lighting = (project.kinds.clone(), project.levels.clone());
                editor.replace_content(*project, Some(lighting), Some(drafts));
                "applied recovery copy".to_string()
            }
            Command::SetBlocks {
                target,
                event,
                script_name,
                blocks,
            } => {
                // Finding 48: validate script name FIRST so an invalid name
                // leaves neither template mutations nor a stray redo step.
                let normalized_name = script_name.to_ascii_lowercase();
                if !crate::resource_name(&normalized_name) {
                    return Err(format!("{script_name:?} is not a valid script name"));
                }
                let start_id = editor.state_id();
                let source = blocks::write(&blocks);
                editor.change_template(
                    target,
                    &template::Change::Script(event, normalized_name.clone()),
                    install,
                )?;
                if let Err(err) =
                    editor.apply(Edit::SetDraft(normalized_name.clone(), Some(source)))
                {
                    editor.undo();
                    return Err(err);
                }
                editor.join_undo_since_id(start_id);
                format!("updated logic blocks for {normalized_name}")
            }
            Command::ChangeTemplate { target, change } => {
                editor.change_template(target, &change, install)?;
                "updated object template".to_string()
            }
        };
        Ok(CommandOutcome {
            message,
            state_id: editor.state_id(),
            changes: editor.changes(),
        })
    }
}

/// Parses one text command line (from `--cmds` or an AI) into
/// a [`Command`]. Blank lines and `#` comments return `Ok(None)`.
pub fn parse_line(line: &str) -> Result<Option<Command>, String> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return Ok(None);
    }
    let words: Vec<&str> = trimmed.split_whitespace().collect();
    let words = match words.first().copied() {
        Some("edit") => &words[1..],
        _ => &words[..],
    };
    if words.is_empty() {
        return Ok(None);
    }
    let cmd = match words {
        ["begin"] => Command::BeginBatch,
        ["end"] => Command::EndBatch,
        ["undo"] => Command::Undo,
        ["redo"] => Command::Redo,
        ["save"] => Command::Save,
        ["duplicate"] => Command::DuplicateSelected,
        ["delete"] => Command::DeleteSelected,
        ["select", "none"] => Command::Select {
            target: None,
            add: false,
        },
        ["select", "sun"] => Command::Select {
            target: Some(Target::Sun),
            add: false,
        },
        ["select", "entry"] => Command::Select {
            target: Some(Target::Entry),
            add: false,
        },
        ["select", kind, idx] => {
            let idx = parse_usize(idx, "index")?;
            let target = match *kind {
                "prop" => Target::Prop(idx),
                "panel" => Target::Panel(idx),
                "box" => Target::Box(idx),
                "room" => Target::Room(idx),
                "light" => Target::Light(idx),
                "fitted" => Target::Fitted(idx),
                "lamp" => Target::Lamp(idx),
                "effect" => Target::Effect(idx),
                other => Target::Object(parse_kind(other)?, idx),
            };
            Command::Select {
                target: Some(target),
                add: false,
            }
        }
        ["move", "by", dx, dy, dz] => Command::MoveSelectedBy([
            parse_f32(dx, "dx")?,
            parse_f32(dy, "dy")?,
            parse_f32(dz, "dz")?,
        ]),
        ["move", x, y, z] => {
            Command::MoveSelectedTo([parse_f32(x, "x")?, parse_f32(y, "y")?, parse_f32(z, "z")?])
        }
        ["turn", degrees] => Command::TurnSelectedTo(parse_f32(degrees, "degrees")?),
        ["resize", sx, sy, sz] => Command::ResizeSelected([
            parse_f32(sx, "sx")?,
            parse_f32(sy, "sy")?,
            parse_f32(sz, "sz")?,
        ]),
        ["scale", factor] => Command::ScaleSelected(parse_f32(factor, "scale")?),
        ["role", word] => {
            let role = role_from_word(word).ok_or_else(|| {
                format!("unknown box role {word:?}: use solid, walkable, block, or floor")
            })?;
            Command::RoleSelected(role)
        }
        ["add", "box", x, y, z, sx, sy, sz] => Command::Edit(Edit::AddBox(CollisionBox {
            name: String::new(),
            centre: [parse_f32(x, "x")?, parse_f32(y, "y")?, parse_f32(z, "z")?],
            size: [
                parse_f32(sx, "sx")?,
                parse_f32(sy, "sy")?,
                parse_f32(sz, "sz")?,
            ],
            yaw: 0.0,
            role: BoxRole::Solid,
        })),
        ["add", "box", x, y, z, sx, sy, sz, yaw, role] => {
            let role = role_from_word(role).ok_or_else(|| format!("unknown box role {role:?}"))?;
            Command::Edit(Edit::AddBox(CollisionBox {
                name: String::new(),
                centre: [parse_f32(x, "x")?, parse_f32(y, "y")?, parse_f32(z, "z")?],
                size: [
                    parse_f32(sx, "sx")?,
                    parse_f32(sy, "sy")?,
                    parse_f32(sz, "sz")?,
                ],
                yaw: parse_f32(yaw, "yaw")?,
                role,
            }))
        }
        ["add", "prop", source, model, x, y, z] => {
            let source = match *source {
                "kotor" => Source::Kotor,
                "ja" => Source::Ja,
                other => return Err(format!("unknown prop source {other:?}: use kotor or ja")),
            };
            Command::Edit(Edit::AddProp(Prop {
                name: String::new(),
                source,
                model: model.to_ascii_lowercase(),
                position: [parse_f32(x, "x")?, parse_f32(y, "y")?, parse_f32(z, "z")?],
                yaw: 0.0,
                scale: 1.0,
                solid: false,
                bounds: None,
            }))
        }
        ["add", "panel", texture, x, y, z] => Command::Edit(Edit::AddPanel(new_panel(
            String::new(),
            texture,
            [parse_f32(x, "x")?, parse_f32(y, "y")?, parse_f32(z, "z")?],
        ))),
        ["add", "light", x, y, z, r, g, b, radius] => Command::Edit(Edit::AddLight(Light {
            name: String::new(),
            at: [parse_f32(x, "x")?, parse_f32(y, "y")?, parse_f32(z, "z")?],
            colour: [parse_f32(r, "r")?, parse_f32(g, "g")?, parse_f32(b, "b")?],
            radius: parse_f32(radius, "radius")?,
            aim: [0.0, 0.0, 0.0],
            cone: 0.0,
            way: [0.0, 0.0, 0.0],
            half: 0.0,
            texture: String::new(),
            reason: String::new(),
        })),
        ["add", "lamp", model, x, y, z] => Command::Edit(Edit::AddLamp(new_lamp(
            "",
            model,
            "",
            [parse_f32(x, "x")?, parse_f32(y, "y")?, parse_f32(z, "z")?],
        ))),
        ["add", "lamp", model, mesh, on, x, y, z] => {
            let on = match *on {
                "room" => Fixture::Room,
                "placeable" => Fixture::Placeable,
                other => return Err(format!("unknown lamp fixture {other:?}")),
            };
            Command::Edit(Edit::AddLamp(Lamp {
                name: String::new(),
                model: model.to_ascii_lowercase(),
                mesh: mesh.to_ascii_lowercase(),
                on,
                at: [parse_f32(x, "x")?, parse_f32(y, "y")?, parse_f32(z, "z")?],
                yaw: 0.0,
                pitch: 0.0,
                roll: 0.0,
                reason: String::new(),
            }))
        }
        ["add", "effect", path, x, y, z] => {
            let mut eff = new_effect(
                "",
                path,
                [parse_f32(x, "x")?, parse_f32(y, "y")?, parse_f32(z, "z")?],
            );
            eff.effect = effect_path(&eff.effect);
            Command::Edit(Edit::AddEffect(eff))
        }
        ["add", "link", kind, fx, fy, fz, tx, ty, tz] => {
            let kind = match *kind {
                "jump" => LinkKind::Jump,
                "drop" => LinkKind::Drop,
                other => return Err(format!("unknown link kind {other:?}: use jump or drop")),
            };
            Command::Edit(Edit::AddLink(NavLink {
                name: String::new(),
                kind,
                from: [
                    parse_f32(fx, "from.x")?,
                    parse_f32(fy, "from.y")?,
                    parse_f32(fz, "from.z")?,
                ],
                to: [
                    parse_f32(tx, "to.x")?,
                    parse_f32(ty, "to.y")?,
                    parse_f32(tz, "to.z")?,
                ],
            }))
        }
        ["lights", "own", "on" | "true"] => Command::Edit(Edit::SetOwnLights(Some(true))),
        ["lights", "own", "off" | "false" | "reset"] => Command::Edit(Edit::SetOwnLights(None)),
        ["sun", "reset"] => Command::Edit(Edit::SetSun(None)),
        ["sun", x, y, z, r, g, b, mult, radius] => Command::Edit(Edit::SetSun(Some(Sun {
            at: [parse_f32(x, "x")?, parse_f32(y, "y")?, parse_f32(z, "z")?],
            colour: [parse_f32(r, "r")?, parse_f32(g, "g")?, parse_f32(b, "b")?],
            multiplier: parse_f32(mult, "multiplier")?,
            radius: parse_f32(radius, "radius")?,
        }))),
        ["remove", kind, name] => {
            let kind = EntryKind::from_word(kind)
                .ok_or_else(|| format!("unknown area entry kind {kind:?}"))?;
            Command::Edit(Edit::RemoveAreaEntry(kind, (*name).to_string()))
        }
        ["draft", "clear", name] => Command::SetDraft {
            name: (*name).to_string(),
            source: None,
        },
        ["draft", name, rest @ ..] if !rest.is_empty() => Command::SetDraft {
            name: (*name).to_string(),
            source: Some(rest.join(" ")),
        },
        _ => return Err(format!("unknown command: {trimmed:?}")),
    };
    Ok(Some(cmd))
}

fn parse_f32(text: &str, label: &str) -> Result<f32, String> {
    let val: f32 = text
        .parse()
        .map_err(|_| format!("{label} {text:?} is not a number"))?;
    if !val.is_finite() {
        return Err(format!("{label} {text:?} must be finite"));
    }
    Ok(val)
}

fn parse_usize(text: &str, label: &str) -> Result<usize, String> {
    text.parse()
        .map_err(|_| format!("{label} {text:?} is not a non-negative integer"))
}

fn parse_kind(word: &str) -> Result<Kind, String> {
    match word {
        "creature" => Ok(Kind::Creature),
        "placeable" => Ok(Kind::Placeable),
        "door" => Ok(Kind::Door),
        "waypoint" => Ok(Kind::Waypoint),
        "trigger" => Ok(Kind::Trigger),
        "sound" => Ok(Kind::Sound),
        "encounter" => Ok(Kind::Encounter),
        "store" => Ok(Kind::Store),
        other => Err(format!("unknown object kind {other:?}")),
    }
}
