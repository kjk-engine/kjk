//! Editor command parsing, CommandBus delegation, and undo/redo entry points.

#[allow(unused_imports)]
use mod_manager::issues::count;

use super::*;
use crate::run::Job;

/// How close two room seams must be to snap (metres).
pub(super) const SEAM_REACH: f32 = 2.0;

/// The walkmesh of the new map's room `at`, moved to where the map places
/// it; `None` for a room the install has no walkmesh of.
pub(crate) fn room_walkmesh(state: &EditorState, at: usize) -> Option<fmt_odyssey::bwm::Walkmesh> {
    let room = state.editor.project.map.as_ref()?.rooms.get(at)?;
    let model = map_build::kotor::source_model(&room.source);
    let bytes = state.setup.resolver.read(&model, ResType::WOK)?;
    let walkmesh = fmt_odyssey::bwm::Walkmesh::parse(&bytes).ok()?;
    Some(map_build::kotor::placed_walkmesh(room, &walkmesh))
}

/// Moves the new map's room `at` so that an edge of its floor meets the
/// nearest edge of another room's (`map_build::kotor::seam_offset`), as a
/// part of the last edit when `continuing`. False when no seam is near.
pub(crate) fn snap_to_seam(state: &mut EditorState, at: usize, continuing: bool) -> bool {
    let Some(moving) = room_walkmesh(state, at) else {
        return false;
    };
    let rooms = state
        .editor
        .project
        .map
        .as_ref()
        .map_or(0, |map| map.rooms.len());
    let others: Vec<_> = (0..rooms)
        .filter(|&other| other != at)
        .filter_map(|other| room_walkmesh(state, other))
        .collect();
    let Some(by) = map_build::kotor::seam_offset(&moving, &others, SEAM_REACH) else {
        return false;
    };
    let Some((position, _)) = state.editor.placement(Target::Room(at)) else {
        return false;
    };
    let to = std::array::from_fn(|axis| position[axis] + by[axis]);
    let edit = Edit::Move(Target::Room(at), to);
    if continuing {
        state.apply_continuing(edit);
    } else {
        state.apply(edit);
    }
    true
}

/// Adds the install's room `model` to the new map so that its floor's
/// middle stands at `at` (`library` says where its own area places it).
pub(crate) fn add_room(state: &mut EditorState, model: &str, at: [f32; 3]) -> Result<(), String> {
    if state.editor.project.map.is_none() {
        return Err("Only a new map has rooms.".into());
    }
    let found = state
        .setup
        .rooms
        .iter()
        .find(|room| room.model.eq_ignore_ascii_case(model))
        .cloned()
        .ok_or(format!("the install has no room {model}"))?;
    let (middle, low) = state
        .setup
        .resolver
        .read(&found.model, ResType::WOK)
        .and_then(|bytes| fmt_odyssey::bwm::Walkmesh::parse(&bytes).ok())
        .and_then(|walkmesh| {
            let points = walkmesh
                .vertices
                .iter()
                .map(|point| Vec3::from_array(*point));
            kjk_game::scene::span(points)
        })
        .map_or(
            (Vec3::from_array(found.from), found.from[2]),
            |(low, high)| ((low + high) * 0.5, low.z),
        );
    let offset = middle - Vec3::from_array(found.from);
    let position = [
        at[0] - offset.x,
        at[1] - offset.y,
        at[2] - (low - found.from[2]),
    ];
    let source = match &found.ja {
        Some(ja) => level_data::map::RoomSource::Ja {
            level: ja.level.clone(),
            room: ja.room.clone(),
        },
        None => level_data::map::RoomSource::Kotor {
            model: found.model.clone(),
        },
    };
    state.apply(Edit::AddRoom(level_data::map::MapRoom {
        source,
        from: found.from,
        position,
        yaw: 0.0,
        dry: false,
    }));
    Ok(())
}

/// Adds the install's room `model` to the new map at the place its own
/// level's layout gives it.
pub(crate) fn add_room_home(state: &mut EditorState, model: &str) -> Result<(), String> {
    if state.editor.project.map.is_none() {
        return Err("Only a new map has rooms.".into());
    }
    let found = (state.setup.rooms.iter())
        .find(|room| room.model.eq_ignore_ascii_case(model))
        .cloned()
        .ok_or(format!("the install has no room {model}"))?;
    let source = match &found.ja {
        Some(ja) => level_data::map::RoomSource::Ja {
            level: ja.level.clone(),
            room: ja.room.clone(),
        },
        None => level_data::map::RoomSource::Kotor {
            model: found.model.clone(),
        },
    };
    state.apply(Edit::AddRoom(level_data::map::MapRoom {
        source,
        from: found.from,
        position: found.from,
        yaw: 0.0,
        dry: false,
    }));
    Ok(())
}

/// A finite number a command names.
pub(crate) fn number(word: &str) -> Result<f32, String> {
    word.parse::<f32>()
        .ok()
        .filter(|value| value.is_finite())
        .ok_or(format!("{word:?} is not a number"))
}

pub(crate) fn point(words: &[&str]) -> Result<[f32; 3], String> {
    match words {
        [x, y, z] => Ok([number(x)?, number(y)?, number(z)?]),
        _ => Err("a point is three numbers: x y z".into()),
    }
}

pub(super) fn kind_named(word: &str) -> Option<Kind> {
    match word {
        "placeable" => Some(Kind::Placeable),
        "creature" => Some(Kind::Creature),
        "door" => Some(Kind::Door),
        "waypoint" => Some(Kind::Waypoint),
        "trigger" => Some(Kind::Trigger),
        "sound" => Some(Kind::Sound),
        "store" => Some(Kind::Store),
        "encounter" => Some(Kind::Encounter),
        _ => None,
    }
}

impl EditSetup {
    /// The install's templates of a kind the editor adds.
    pub(crate) fn templates_of(&self, kind: Kind) -> &[String] {
        match kind {
            Kind::Placeable => &self.placeables,
            Kind::Creature => &self.creatures,
            Kind::Door => &self.doors,
            Kind::Waypoint => &self.waypoints,
            Kind::Trigger => &self.triggers,
            Kind::Sound => &self.sounds,
            Kind::Store => &self.stores,
            Kind::Encounter => &self.encounters,
        }
    }
}

/// Adds an object of `kind` made from the install's `template` at
/// `position`. A kind read whole from its GIT entry (a waypoint) takes the
/// template's own fields into its entry.
pub(crate) fn add_object(
    state: &mut EditorState,
    kind: Kind,
    template: &str,
    position: [f32; 3],
) -> Result<(), String> {
    let template = template.to_ascii_lowercase();
    if !ADDABLE.contains(&kind) {
        return Err(format!("a {} cannot be added", kind_name(kind)));
    }
    let restype = kind_restype(kind);
    let whole = studio_core::template::whole(kind);
    let here = (state.setup.templates_of(kind).binary_search(&template)).is_ok()
        || (state.editor.project.templates.get(&template))
            .is_some_and(|made| made.restype == restype);
    // A template only another level of the game has is copied into the
    // project with what it names (`elsewhere`).
    let mut edits = Vec::new();
    let mut read = None;
    let mut copied = None;
    if !here {
        let mut import = crate::elsewhere::import(state, &template, restype, !whole).ok_or(
            format!("the game has no {} template {template}", kind_name(kind)),
        )??;
        edits = std::mem::take(&mut import.edits);
        read = Some(import.gff.clone());
        copied = Some(import);
    }
    let base = if whole {
        let gff = read
            .or_else(|| state.template_gff(&template, restype))
            .ok_or(format!("the template {template} does not read"))?;
        Some(gff.root)
    } else {
        None
    };
    edits.push(Edit::AddObject {
        kind,
        template: template.clone(),
        position,
        facing: 0.0,
        base,
    });
    let imported = edits.len() > 1;
    let before = state.editor.changes();
    state.apply_many(edits);
    // A refused add changed nothing and has said why (`refuse`). What
    // follows is for the new object. It ran after a refused add too, with
    // the thing selected before: a door selected was put in a doorway, and
    // the selection was cut down to its last thing.
    if state.editor.changes() == before {
        return Ok(());
    }
    if let Some(import) = copied {
        let (items, conversations, creatures, scripts) = import.with;
        state.sync_brought_scripts();
        state.say(format!(
            "Imported \"{template}\" from {} ({}, {}, {}, {}).",
            import.module,
            count(items, "item"),
            count(conversations, "conversation"),
            count(creatures, "creature"),
            count(scripts, "script"),
        ));
    }
    // A door added near a doorway of the layout stands in it.
    if kind == Kind::Door
        && let Some(added) = state.editor.selection().last().copied()
        && let Ok(Some(at)) = snap_door(state, added, DOOR_REACH, true)
    {
        state.say(format!(
            "Snapped door to doorway ({:.2}, {:.2}, {:.2}).",
            at[0], at[1], at[2]
        ));
    }
    // The new object alone is selected, as after any add: the edits that
    // copied its template kept what was selected before among the
    // selection, and a `tag` after the add would have named that instead.
    if imported && let Some(added) = state.editor.selection().last().copied() {
        state.editor.select(Some(added), false);
    }
    Ok(())
}

/// A text of several lines that a field of the window sets: an item's
/// description, or a quest entry's text with whether the entry closes the
/// quest.
///
/// The window hands these over as they are (`take_typed`). It sent them as
/// commands, and a command's words are split at every space and line
/// break, so a text of several paragraphs came out as one line.
pub(crate) enum TypedText {
    ItemName(String),
    ItemText(String),
    ItemCost(String),
    QuestEntry { tag: String, id: u32, end: bool },
    PanelTexture(usize),
}

/// Sets `text` as what `what` names. The commands `item text` and `quest
/// entry` set theirs here too.
pub(super) fn set_typed(
    state: &mut EditorState,
    what: TypedText,
    text: &str,
) -> Result<(), String> {
    match what {
        TypedText::ItemName(name) => change_item(
            state,
            &name,
            studio_core::items::ItemChange::Name(text.to_string()),
        ),
        TypedText::ItemText(name) => change_item(
            state,
            &name,
            studio_core::items::ItemChange::Text(text.to_string()),
        ),
        TypedText::ItemCost(name) => {
            let value: f64 = text
                .trim()
                .parse()
                .map_err(|_| format!("{text:?} is not a number"))?;
            change_item(
                state,
                &name,
                studio_core::items::ItemChange::Number("Cost".to_string(), value),
            )
        }
        TypedText::QuestEntry { tag, id, end } => {
            let mut jrl = journal_to_change(state, &tag)?;
            studio_core::journal::set_entry(&mut jrl, &tag, id, text, end)?;
            set_journal(state, jrl, &tag);
            Ok(())
        }
        TypedText::PanelTexture(at) => {
            let mut panel = state
                .editor
                .project
                .area_file
                .panels
                .get(at)
                .cloned()
                .ok_or("the selected panel is gone")?;
            let texture = known_texture(state, text.trim())?;
            panel.texture = texture;
            state.apply(Edit::SetPanel(at, panel));
            Ok(())
        }
    }
}

/// Spherical coordinates of `sun` seen from `middle`: `(bearing_deg, height_deg, distance)`.
pub(crate) fn sun_seen_from(sun: &studio_core::Sun, middle: [f32; 3]) -> (f32, f32, f32) {
    let [x, y, z] = std::array::from_fn(|axis| sun.at[axis] - middle[axis]);
    let flat = (x * x + y * y).sqrt();
    (
        y.atan2(x).to_degrees(),
        z.atan2(flat).to_degrees(),
        (flat * flat + z * z).sqrt(),
    )
}

/// Returns `sun` positioned at `(bearing_deg, height_deg, distance)` from `middle`.
pub(crate) fn sun_placed(
    sun: &studio_core::Sun,
    middle: [f32; 3],
    (bearing, height, distance): (f32, f32, f32),
) -> studio_core::Sun {
    let (bearing_sin, bearing_cos) = collision::trig::sin_cos_deg(bearing);
    let (height_sin, height_cos) = collision::trig::sin_cos_deg(height.clamp(-89.9, 89.9));
    let flat = distance * height_cos;
    studio_core::Sun {
        at: [
            middle[0] + flat * bearing_cos,
            middle[1] + flat * bearing_sin,
            middle[2] + distance * height_sin,
        ],
        ..sun.clone()
    }
}

/// Returns a unique area entry name prefixed with `<mod-id>.<prefix>-<n>` per
/// decision D19 so stacked mods never collide by name.
pub(super) fn free_area_name(
    project: &studio_core::Project,
    kind: studio_core::EntryKind,
    prefix: &str,
) -> String {
    project.fresh_entry_name(kind, prefix)
}

pub(super) fn normalize_effect_path(input: &str) -> String {
    let trimmed = input.trim().replace('\\', "/").to_ascii_lowercase();
    let with_prefix = if trimmed.starts_with("effects/") {
        trimmed
    } else {
        format!("effects/{trimmed}")
    };
    if with_prefix.ends_with(".efx") {
        with_prefix
    } else {
        format!("{with_prefix}.efx")
    }
}

/// Sets the texts the window's fields took in this frame, and says why one
/// was not set.
pub(crate) fn take_typed(state: &mut EditorState, typed: Vec<(TypedText, String)>) {
    for (what, text) in typed {
        if let Err(why) = set_typed(state, what, &text)
            // A refused edit has said why already (`EditorState::refuse`).
            && state.messages.last() != Some(&why)
        {
            state.say(why);
        }
    }
}

/// Runs one `edit` command (`docs/LEVEL-EDIT.md`). Keys run the same
/// commands.
pub(crate) fn run(
    state: &mut EditorState,
    words: &[&str],
    cameras: &Query<(&Camera, &GlobalTransform), With<FlyCamera>>,
) {
    if let Err(why) = command(state, words, cameras) {
        // A refused edit has said why already (`EditorState::refuse`).
        if state.messages.last() != Some(&why) {
            state.say(format!("edit {}: {why}", words.join(" ")));
        }
    }
}

/// The object a command names by its kind's word and its place in that
/// kind's list, from 0.
pub(super) fn object_at(state: &EditorState, kind: &str, n: &str) -> Result<Target, String> {
    let kind = kind_named(kind).ok_or(format!("{kind:?} is not a kind of object"))?;
    let at: usize = n.parse().map_err(|_| format!("{n:?} is not a number"))?;
    if state.editor.entry(kind, at).is_none() {
        return Err(format!("there is no {} {at}", kind_name(kind)));
    }
    Ok(Target::Object(kind, at))
}

pub(super) fn selected(state: &EditorState) -> Result<Target, String> {
    state.editor.selected.ok_or("nothing is selected".into())
}

/// Runs one `edit` command and answers how it went: an edit the project
/// refused (a sun's colour below 0, a box too small) is an error here, not
/// only a message.
pub(crate) fn command(
    state: &mut EditorState,
    words: &[&str],
    cameras: &Query<(&Camera, &GlobalTransform), With<FlyCamera>>,
) -> Result<(), String> {
    state.refused = None;
    let done = command_words(state, words, cameras).and_then(|()| match state.refused.take() {
        Some(why) => Err(why),
        None => Ok(()),
    });
    // A command that did nothing says why over the view too.
    if let Err(why) = &done {
        state.refusal = Some((std::time::Instant::now(), why.clone()));
    }
    done
}

/// The effects of Jedi Academy whose names have `text`.
pub(crate) fn effects_named(state: &EditorState, text: &str) -> Vec<String> {
    let text = text.to_ascii_lowercase();
    (state.setup.effects.iter())
        .filter(|path| path.contains(text.as_str()))
        .cloned()
        .collect()
}

/// Looks for the lamps of the game's rooms, for `lamp_library.found`.
pub(crate) fn find_lamps(state: &mut EditorState) {
    let rooms = state.setup.rooms.iter().map(|room| room.model.clone());
    state.lamp_library.start(&state.setup.resolver, rooms);
    let game = state.setup.game.key();
    state.lamp_library.finish(&state.setup.resolver, game);
}

/// Undoes the last edit through `CommandBus`, syncing script drafts and marking
/// conversation markers stale (findings 48 and 88).
pub(crate) fn undo(state: &mut EditorState) -> Result<(), String> {
    let source = if state.from_link {
        studio_core::bus::CommandSource::AgentLink
    } else {
        state.active_source
    };
    state
        .bus
        .dispatch(&mut state.editor, source, studio_core::bus::Command::Undo)?;
    state.sync_drafts_from_editor();
    state.talks_stale = true;
    state.quiet = 0;
    Ok(())
}

/// Redoes the last undone edit through `CommandBus`, syncing script drafts and
/// marking conversation markers stale (findings 48 and 88).
pub(crate) fn redo(state: &mut EditorState) -> Result<(), String> {
    let source = if state.from_link {
        studio_core::bus::CommandSource::AgentLink
    } else {
        state.active_source
    };
    state
        .bus
        .dispatch(&mut state.editor, source, studio_core::bus::Command::Redo)?;
    state.sync_drafts_from_editor();
    state.talks_stale = true;
    state.quiet = 0;
    Ok(())
}

/// Joins command words into a single line suitable for `studio_core::bus::parse_line`,
/// quoting any word that contains whitespace or double quotes.
pub(super) fn quote_bus_line(words: &[&str]) -> String {
    words
        .iter()
        .map(|w| {
            if w.is_empty() || w.chars().any(|c| c.is_whitespace() || c == '"') {
                format!("\"{}\"", w.replace('"', "\\\""))
            } else {
                (*w).to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Delegates canonical `studio_core::bus` editing commands (`add box`, `add prop`,
/// `add panel`, `add link`, numeric `add light`, `resize`, `remove`, `draft`,
/// `sun reset`, and 8-arg `sun`) to `studio_core::bus::parse_line` and `CommandBus`.
pub(super) fn try_bus_command(
    state: &mut EditorState,
    words: &[&str],
) -> Option<Result<(), String>> {
    let is_bus_grammar = match words {
        ["add", "box" | "prop" | "panel" | "link", ..] => true,
        ["add", "light", first, rest @ ..] if rest.len() == 6 && first.parse::<f32>().is_ok() => {
            true
        }
        ["resize" | "remove" | "draft", ..] => true,
        ["sun", "reset"] => true,
        ["sun", rest @ ..] if rest.len() == 8 && rest[0].parse::<f32>().is_ok() => true,
        _ => false,
    };
    if !is_bus_grammar {
        return None;
    }
    let line = quote_bus_line(words);
    let parsed = match studio_core::bus::parse_line(&line) {
        Ok(Some(cmd)) => cmd,
        Ok(None) => return Some(Ok(())),
        Err(why) => return Some(Err(why)),
    };
    let sync_drafts = matches!(
        parsed,
        studio_core::bus::Command::SetDraft { .. }
            | studio_core::bus::Command::Undo
            | studio_core::bus::Command::Redo
    );
    let source = if state.from_link {
        studio_core::bus::CommandSource::AgentLink
    } else {
        state.active_source
    };
    match state.bus.dispatch(&mut state.editor, source, parsed) {
        Ok(outcome) => {
            if sync_drafts {
                state.sync_drafts_from_editor();
            }
            if !outcome.message.is_empty() {
                state.answer = Some(outcome.message);
            }
            state.quiet = 0;
            Some(Ok(()))
        }
        Err(why) => Some(Err(why)),
    }
}

pub(super) fn command_words(
    state: &mut EditorState,
    words: &[&str],
    cameras: &Query<(&Camera, &GlobalTransform), With<FlyCamera>>,
) -> Result<(), String> {
    if let Some(res) = try_bus_command(state, words) {
        return res;
    }
    match words {
        ["select", "prop", n] => {
            let at: usize = n.parse().map_err(|_| format!("{n:?} is not a number"))?;
            if at >= state.editor.project.area_file.props.len() {
                return Err(format!("there is no prop {at}"));
            }
            state.editor.select(Some(Target::Prop(at)), false);
        }
        ["select", "panel", n] => {
            let at: usize = n.parse().map_err(|_| format!("{n:?} is not a number"))?;
            if at >= state.editor.project.area_file.panels.len() {
                return Err(format!("there is no panel {at}"));
            }
            state.editor.select(Some(Target::Panel(at)), false);
        }
        ["select", "box", n] => {
            let at: usize = n.parse().map_err(|_| format!("{n:?} is not a number"))?;
            if at >= state.editor.project.area_file.boxes.len() {
                return Err(format!("there is no box {at}"));
            }
            state.editor.select(Some(Target::Box(at)), false);
        }
        ["select", "room", n] => {
            let at: usize = n.parse().map_err(|_| format!("{n:?} is not a number"))?;
            let rooms = state
                .editor
                .project
                .map
                .as_ref()
                .map_or(0, |map| map.rooms.len());
            if at >= rooms {
                return Err(format!("there is no room {at}"));
            }
            state.editor.select(Some(Target::Room(at)), false);
        }
        ["select", "sun"] => state.editor.select(Some(Target::Sun), false),
        ["sky", rest @ ..] => {
            let said = crate::sky::command(state, rest)?;
            state.answer = Some(said);
        }
        ["sun", "game"] => state.apply(Edit::SetSun(None)),
        ["sun", field, rest @ ..] => {
            let middle = state.editor.level_middle;
            let mut sun = state.editor.sun().unwrap_or_else(|| studio_core::Sun {
                at: [middle[0], middle[1], middle[2] + 500.0],
                colour: [1.0; 3],
                multiplier: 1.0,
                radius: 2000.0,
            });
            let numbers: Vec<f32> = rest
                .iter()
                .map(|word| number(word))
                .collect::<Result<_, _>>()?;
            let (bearing, height, distance) = sun_seen_from(&sun, middle);
            match (*field, numbers.as_slice()) {
                ("add", []) => {}
                ("bearing", [degrees]) => {
                    sun = sun_placed(&sun, middle, (*degrees, height, distance));
                }
                ("height", [degrees]) => {
                    sun = sun_placed(&sun, middle, (bearing, *degrees, distance));
                }
                ("colour", [r, g, b]) => sun.colour = [*r, *g, *b],
                ("multiplier", [value]) => sun.multiplier = *value,
                ("radius", [value]) => sun.radius = *value,
                _ => {
                    return Err(
                        "sun add, sun bearing DEGREES, sun height DEGREES, sun colour R G B, sun multiplier M, sun radius METRES or sun game"
                            .into(),
                    );
                }
            }
            state.apply(Edit::SetSun(Some(sun)));
        }
        ["select", "entry"] => {
            if state.editor.project.map.is_none() {
                return Err("only a new map has an entry".into());
            }
            state.editor.select(Some(Target::Entry), false);
        }
        ["select", "none"] | ["deselect"] => state.editor.select(None, false),
        ["drop"] => drop_to_floor(state)?,
        // The selection moved along the line from the camera through its
        // middle: away from the camera by METRES, nearer by a negative
        // number. The mouse wheel does this during a free move.
        ["push", metres] => {
            let metres = number(metres)?;
            let eye = eye_in_game(cameras).ok_or("there is no camera")?;
            let middle = state
                .editor
                .selection_centre()
                .ok_or("nothing is selected")?;
            let to = Vec3::from_array(middle) - eye;
            if to.length() < 1e-3 {
                return Err("the selection is at the camera".into());
            }
            let share = f64::from(((to.length() + metres) / to.length()).max(0.0));
            let moved = along_view(eye.as_dvec3(), Vec3::from_array(middle).as_dvec3(), share);
            let by = (moved.as_vec3() - Vec3::from_array(middle)).to_array();
            state.apply_many(state.editor.moves_by(by));
        }
        // Viewer mode: only the view, with no panel or editor overlay.
        ["viewer", on @ ("on" | "off" | "toggle")] => {
            let on = match *on {
                "on" => true,
                "off" => false,
                _ => !state.viewer,
            };
            state.set_viewer(on);
        }
        ["markers", kind, on @ ("on" | "off")] => {
            let kinds: Vec<Kind> = match *kind {
                "all" => Kind::ALL.to_vec(),
                kind => vec![kind_named(kind).ok_or("markers takes a kind of object, or all")?],
            };
            for kind in kinds {
                state.hidden.retain(|hidden| *hidden != kind);
                if *on == "off" {
                    state.hidden.push(kind);
                }
            }
        }
        // Pack the mod folder into a `.kjkmod` archive via `kjk mod pack`
        // after checking size / archive limits (`studio_core::export`, D9).
        ["export", folder @ ..] => {
            command(state, &["save"], cameras)?;
            let project_folder = state.editor.project.folder.clone();
            let mod_id = state.editor.project.id.clone();
            let project_name = state.editor.project.name.clone();
            let plan = studio_core::export::plan_export(&project_folder)?;
            for warning in &plan.warnings {
                state.say(warning.clone());
            }
            if !plan.errors.is_empty() {
                return Err(plan.errors.join("; "));
            }
            let out_path = match folder {
                [] => studio_core::studio_folder(|var| std::env::var(var).ok())
                    .ok_or("kjk's folder is not known: name a destination file to export to")?
                    .join("exports")
                    .join(format!("{mod_id}.kjkmod")),
                words => {
                    let chosen = link_path(state, &words.join(" "), agent_link::Use::Export)?;
                    if chosen
                        .extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("kjkmod"))
                    {
                        chosen
                    } else {
                        chosen.join(format!("{mod_id}.kjkmod"))
                    }
                }
            };
            if let Some(parent) = out_path.parent().filter(|p| !p.as_os_str().is_empty()) {
                std::fs::create_dir_all(parent)
                    .map_err(|err| format!("creating {}: {err}", parent.display()))?;
            }
            let mut pack = std::process::Command::new(&state.setup.program);
            pack.args(["mod", "pack"])
                .arg(&project_folder)
                .arg("--out")
                .arg(&out_path);
            let signing_key = configured_signing_key();
            if let Some(key) = &signing_key {
                pack.arg("--key").arg(key);
            }
            let output = crate::child::output(pack)
                .map_err(|err| format!("kjk mod pack did not start: {err}"))?;
            if !output.status.success() {
                let err_msg = String::from_utf8_lossy(&output.stderr);
                let out_msg = String::from_utf8_lossy(&output.stdout);
                return Err(format!(
                    "kjk mod pack failed: {}{}",
                    err_msg.trim(),
                    out_msg.trim()
                ));
            }
            let verb = if signing_key.is_some() {
                "Packed and signed"
            } else {
                "Packed"
            };
            let said = format!(
                "{verb} mod \"{project_name}\" ({} files, {:.1} MiB) to {}.",
                plan.entries.len(),
                plan.total_bytes as f64 / (1024.0 * 1024.0),
                out_path.display(),
            );
            state.say(said.clone());
            state.answer = Some(said);
        }
        // The version an exported mod says it is: kept in `project.toml`,
        // so the project is saved with it.
        ["mod", "version"] => {
            let project = &state.editor.project;
            let said = format!("{} is version {}", project.name, project.version);
            state.say(said.clone());
            state.answer = Some(said);
        }
        ["mod", "version", version] => {
            let fits = !version.is_empty()
                && version.len() <= 24
                && (version.bytes()).all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
            if !fits {
                return Err(format!(
                    "{version:?}: a version is 1 to 24 letters, digits, dots, - and _"
                ));
            }
            let previous =
                std::mem::replace(&mut state.editor.project.version, version.to_string());
            if let Err(err) = command(state, &["save"], cameras) {
                // Another file can be the reason that the save failed.
                if state.editor.project.saved_version().as_deref() != Some(version) {
                    state.editor.project.version = previous;
                }
                return Err(err);
            }
        }
        ["recover"] => crate::recover::take(state)?,
        ["recover", "discard"] => crate::recover::discard(state)?,
        // The recovery copy written now, not at its next turn.
        ["recover", "write"] => {
            if state.recovery.is_some() {
                return Err("a recovery copy waits to be taken or discarded first".into());
            }
            let folder = crate::recover::write(state)?;
            state.say(format!("recovery copy written to {}", folder.display()));
        }
        // An object by its kind and its place in that kind's list, for one
        // whose tag names another object first, or has a space in it.
        ["select", kind, n] if kind_named(kind).is_some() => {
            let target = object_at(state, kind, n)?;
            state.editor.select(Some(target), false);
        }
        ["select", "more", kind, n] if kind_named(kind).is_some() => {
            let target = object_at(state, kind, n)?;
            if !state.editor.selection().contains(&target) {
                state.editor.select(Some(target), true);
            }
        }
        ["select", "more", tag] => {
            let found = state
                .editor
                .entries()
                .into_iter()
                .find(|entry| state.tag_of(entry).eq_ignore_ascii_case(tag))
                .ok_or(format!("no object is tagged {tag}"))?;
            let target = Target::Object(found.kind, found.index);
            if !state.editor.selection().contains(&target) {
                state.editor.select(Some(target), true);
            }
        }
        ["select", tag] => {
            let tags: Vec<(Entry, String)> = state
                .editor
                .entries()
                .into_iter()
                .map(|entry| {
                    let tag = state.tag_of(&entry);
                    (entry, tag)
                })
                .collect();
            let found = tags
                .iter()
                .find(|(_, own)| own.eq_ignore_ascii_case(tag))
                .ok_or(format!("no object is tagged {tag}"))?;
            state
                .editor
                .select(Some(Target::Object(found.0.kind, found.0.index)), false);
        }
        ["copy"] => {
            state.copied = Some(copy_text(state)?);
        }
        ["copy", "to", path @ ..] => {
            // Finding 88: reject empty destination path.
            let joined = path.join(" ");
            if joined.trim().is_empty() {
                return Err("copy to requires a destination file path".into());
            }
            let path = link_path(state, &joined, agent_link::Use::Write)?;
            std::fs::write(&path, copy_text(state)?)
                .map_err(|error| format!("{}: {error}", path.display()))?;
            state.say(format!("Copied to {}.", path.display()));
        }
        ["paste", "from", path @ ..] => {
            let path = link_path(state, &path.join(" "), agent_link::Use::Read)?;
            let text = std::fs::read_to_string(&path)
                .map_err(|error| format!("{}: {error}", path.display()))?;
            paste(state, &text, cameras)?;
        }
        ["move", "by", dx, dy, dz] => {
            let by = point(&[dx, dy, dz])?;
            let moves = state.editor.moves_by(by);
            state.apply_many(moves);
        }
        ["move", rest @ ..] => {
            let target = selected(state)?;
            state.apply(Edit::Move(target, point(rest)?));
        }
        ["nudge", rest @ ..] => {
            let target = selected(state)?;
            let by = point(rest)?;
            let (at, _) = state
                .editor
                .placement(target)
                .ok_or("the selection is gone")?;
            state.apply(Edit::Move(target, [0, 1, 2].map(|i| at[i] + by[i])));
        }
        ["turn", degrees] => {
            let target = selected(state)?;
            state.apply(Edit::Turn(target, number(degrees)?));
        }
        // The selected door put in the nearest doorway of the layout, as
        // far away as it may be, facing as the doorway does.
        ["snap", "door"] => {
            let target = selected(state)?;
            let at = snap_door(state, target, f32::MAX, false)?
                .ok_or("the level's layout names no doorway")?;
            state.answer = Some(format!("{:.2} {:.2} {:.2}", at[0], at[1], at[2]));
        }
        // The selected thing lined up with a thing near it (`align_selected`).
        ["align"] => {
            if !align_selected(state, ALIGN_REACH * 4.0, false)? {
                return Err("No nearby object to align with.".into());
            }
        }
        // How far two things or places are apart. Each is named as `select`
        // names a thing, or is a place: X Y Z.
        ["measure", rest @ ..] => {
            let at = rest
                .iter()
                .position(|word| *word == "to")
                .ok_or("measure takes two things or places: measure A to B")?;
            let (from, to) = (&rest[..at], &rest[at + 1..]);
            let (a, b) = (
                place_named(state, from, cameras)?,
                place_named(state, to, cameras)?,
            );
            let flat = ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt();
            let all = (flat.powi(2) + (a[2] - b[2]).powi(2)).sqrt();
            let said = format!(
                "{all:.2} m apart: {flat:.2} m along the floor, {:.2} m up",
                b[2] - a[2]
            );
            state.say(said.clone());
            state.answer = Some(said);
        }
        ["scale", scale] => match selected(state)? {
            Target::Prop(at) => state.apply(Edit::Scale(at, number(scale)?)),
            _ => return Err("only a prop has a scale".into()),
        },
        ["size", rest @ ..] => match selected(state)? {
            Target::Box(at) => state.apply(Edit::Resize(at, point(rest)?)),
            _ => return Err("only a box has a size".into()),
        },
        // Several selected: each is copied, or deleted, as one edit.
        ["duplicate"] => {
            if state.editor.selection().len() > 1 {
                state.apply_many(state.editor.duplicates());
            } else {
                let target = selected(state)?;
                state.apply(Edit::Duplicate(target));
            }
        }
        ["delete"] => {
            if state.editor.selection().len() > 1 {
                let deletes = state.editor.deletes();
                state.apply_many(deletes);
            } else {
                let target = selected(state)?;
                state.apply(Edit::Delete(target));
            }
        }
        ["turn", "by", degrees] => {
            let degrees = number(degrees)?;
            let centre = state
                .editor
                .selection_centre()
                .ok_or("nothing is selected")?;
            let turns =
                state
                    .editor
                    .turns_round(centre, degrees, collision::trig::sin_cos_deg(degrees));
            state.apply_many(turns);
        }
        ["undo"] => undo(state)?,
        ["redo"] => redo(state)?,
        ["add", "light", shape, rest @ ..] => {
            let at = match rest {
                [] => place_point(state, cameras),
                rest => point(rest)?,
            };
            let light =
                light_shape(shape, at).ok_or("add light takes point, spot, panel or strip")?;
            state.apply(Edit::AddLight(light));
        }
        ["add", "lamp", model, rest @ ..] => {
            // `-` names no mesh: the whole model.
            let (mesh, rest) = match rest {
                [mesh, rest @ ..] if mesh.parse::<f32>().is_err() => (*mesh, rest),
                rest => ("-", rest),
            };
            let at = match rest {
                [] => place_point(state, cameras),
                rest => point(rest)?,
            };
            let mesh = if mesh == "-" { "" } else { mesh };
            let name = free_area_name(&state.editor.project, studio_core::EntryKind::Lamp, "lamp");
            add_lamp(
                state,
                studio_core::Lamp {
                    name,
                    model: model.to_ascii_lowercase(),
                    mesh: mesh.to_ascii_lowercase(),
                    on: Fixture::Room,
                    at,
                    yaw: 0.0,
                    pitch: 0.0,
                    roll: 0.0,
                    reason: String::new(),
                },
            )?;
        }
        ["add", "effect", effect, rest @ ..] => {
            let at = match rest {
                [] => place_point(state, cameras),
                rest => point(rest)?,
            };
            add_effect(state, effect, at)?;
        }
        ["select", "effect", n] => {
            let at: usize = n.parse().map_err(|_| format!("{n:?} is not a number"))?;
            if at >= state.editor.project.area_file.effects.len() {
                return Err(format!("there is no effect {at}"));
            }
            state.editor.select(Some(Target::Effect(at)), false);
        }
        ["effect", field, rest @ ..] => {
            let Target::Effect(at) = selected(state)? else {
                return Err("select an effect first".into());
            };
            let effects = &state.editor.project.area_file.effects;
            let mut effect = effects.get(at).cloned().ok_or("Effect no longer exists.")?;
            let value = |words: &[&str]| -> Result<f32, String> {
                match words {
                    [word] => word
                        .parse::<f32>()
                        .ok()
                        .filter(|value| value.is_finite())
                        .ok_or(format!("{word:?} is not a number")),
                    _ => Err("give one number".into()),
                }
            };
            match (*field, rest) {
                ("pitch", words) => effect.pitch = value(words)?,
                ("every", words) => effect.every = value(words)?,
                ("file", [file]) => {
                    effect.effect = normalize_effect_path(file);
                    known_effect(state, &effect.effect)?;
                }
                _ => {
                    return Err(
                        "effect pitch DEGREES, effect every SECONDS or effect file PATH".into(),
                    );
                }
            }
            state.apply(Edit::SetEffect(at, effect));
        }
        ["listen", rest @ ..] => listen_command(state, rest)?,
        ["listener", rest @ ..] => {
            let eye = eye_in_game(cameras);
            crate::hearing::command(state, rest, eye)?;
        }
        ["effects", "list", rest @ ..] => {
            let found = effects_named(state, &rest.join(" "));
            state.say(format!("{} effects", found.len()));
            for path in found {
                state.say(path);
            }
        }
        ["select", "lamp", n] => {
            let at: usize = n.parse().map_err(|_| format!("{n:?} is not a number"))?;
            if at >= state.editor.project.area_file.lamps.len() {
                return Err(format!("there is no lamp {at}"));
            }
            state.editor.select(Some(Target::Lamp(at)), false);
        }
        ["lamp", field, rest @ ..] => {
            let Target::Lamp(at) = selected(state)? else {
                return Err("select a lamp first".into());
            };
            let lamps = &state.editor.project.area_file.lamps;
            let mut lamp = lamps.get(at).cloned().ok_or("Lamp no longer exists.")?;
            match (*field, rest) {
                ("kind", [on @ ("room" | "placeable")]) => {
                    lamp.on = if *on == "placeable" {
                        Fixture::Placeable
                    } else {
                        Fixture::Room
                    };
                }
                ("reason", words) => lamp.reason = words.join(" "),
                (turn @ ("pitch" | "roll"), [degrees]) => {
                    let degrees: f32 = degrees
                        .parse()
                        .ok()
                        .filter(|degrees: &f32| degrees.is_finite())
                        .ok_or(format!("{degrees:?} is not a number of degrees"))?;
                    if turn == "pitch" {
                        lamp.pitch = degrees;
                    } else {
                        lamp.roll = degrees;
                    }
                }
                _ => {
                    return Err(
                        "lamp kind room|placeable, lamp pitch DEGREES, lamp roll DEGREES or lamp reason TEXT"
                            .into(),
                    );
                }
            }
            state.apply(Edit::SetLamp(at, lamp));
        }
        ["lamps", "list"] => {
            find_lamps(state);
            let lines: Vec<String> = (state.lamp_library.found.iter())
                .map(|lamp| {
                    let mesh = if lamp.mesh.is_empty() {
                        "-"
                    } else {
                        &lamp.mesh
                    };
                    format!("lamp {} {mesh} ({})", lamp.model, lamp.texture)
                })
                .collect();
            state.say(format!("{} lamps to place", lines.len()));
            for line in lines {
                state.say(line);
            }
        }
        // A room where its own level has it: rooms of one level then fit
        // together as they do there.
        ["add", "room", model, "home"] => add_room_home(state, model)?,
        ["add", "room", model, rest @ ..] => {
            let at = match rest {
                [] => place_point(state, cameras),
                rest => point(rest)?,
            };
            add_room(state, model, at)?;
        }
        ["seam"] => {
            let Target::Room(at) = selected(state)? else {
                return Err("Only rooms can snap to seams.".into());
            };
            if !snap_to_seam(state, at, false) {
                return Err(format!("No adjacent room edge within {SEAM_REACH} m."));
            }
        }
        ["entry", rest @ ..] => {
            let at = match rest {
                [] => place_point(state, cameras),
                rest => point(rest)?,
            };
            state.apply(Edit::Move(Target::Entry, at));
        }
        ["add", kind, template, rest @ ..] => {
            let kind = kind_named(kind).ok_or(
                "add takes placeable, creature, door, waypoint, trigger, sound, store or encounter",
            )?;
            let position = match rest {
                [] => place_point(state, cameras),
                rest => point(rest)?,
            };
            add_object(state, kind, template, position)?;
        }
        ["tag", tag] => {
            let target = selected(state)?;
            state.change_template(target, Change::Tag(tag.to_string()));
        }
        ["prop", model, rest @ ..] => {
            let model = fmt_ja::game_path(model);
            if !state.setup.models.contains(&model) {
                let known = state
                    .setup
                    .ja
                    .as_ref()
                    .is_some_and(|stack| stack.base().contains_key(model.as_str()));
                if !known {
                    return Err(format!("Jedi Academy's archives have no {model}"));
                }
            }
            let (position, scale) = match rest {
                [] => (place_point(state, cameras), 1.0),
                [x, y, z] => (point(&[x, y, z])?, 1.0),
                [x, y, z, scale] => (point(&[x, y, z])?, number(scale)?),
                _ => return Err("prop takes a model, then x y z and a scale".into()),
            };
            let name = free_area_name(&state.editor.project, studio_core::EntryKind::Prop, "prop");
            state.apply(Edit::AddProp(Prop {
                name,
                source: level_data::area::Source::Ja,
                model,
                position,
                yaw: 0.0,
                scale,
                solid: true,
                bounds: None,
            }));
        }
        ["kotor-prop", model, rest @ ..] => {
            let (position, scale) = match rest {
                [] => (place_point(state, cameras), 1.0),
                [x, y, z] => (point(&[x, y, z])?, 1.0),
                [x, y, z, scale] => (point(&[x, y, z])?, number(scale)?),
                _ => return Err("kotor-prop takes a model, then x y z and a scale".into()),
            };
            add_kotor_prop(state, model, position, scale)?;
        }
        // A new panel that takes the texture of the surface it is placed on.
        ["panel"] => {
            let at = place_point(state, cameras);
            state.pending_match = Some(PanelMatch::New(at));
        }
        ["panel", "at", x, y, z] => {
            state.pending_match = Some(PanelMatch::New(point(&[x, y, z])?));
        }
        ["panel", "match"] => {
            let (at, _) = selected_panel(state)?;
            state.pending_match = Some(PanelMatch::Of(at));
        }
        ["panel", "texture", texture] => {
            let (at, mut panel) = selected_panel(state)?;
            panel.texture = known_texture(state, texture)?;
            state.apply(Edit::SetPanel(at, panel));
        }
        ["panel", "size", x, y, z] => {
            let (at, mut panel) = selected_panel(state)?;
            panel.size = point(&[x, y, z])?;
            state.apply(Edit::SetPanel(at, panel));
        }
        ["panel", "tile", tile] => {
            let (at, mut panel) = selected_panel(state)?;
            panel.tile = number(tile)?;
            state.apply(Edit::SetPanel(at, panel));
        }
        ["panel", "offset", u, v] => {
            let (at, mut panel) = selected_panel(state)?;
            panel.offset = [number(u)?, number(v)?];
            state.apply(Edit::SetPanel(at, panel));
        }
        // A new panel with a texture named here, matched to nothing.
        ["panel", texture, x, y, z] => {
            let texture = known_texture(state, texture)?;
            let name = free_area_name(
                &state.editor.project,
                studio_core::EntryKind::Panel,
                "panel",
            );
            let (size, tile) = studio_core::area::NEW_PANEL;
            state.apply(Edit::AddPanel(level_data::area::Panel {
                name,
                texture,
                position: point(&[x, y, z])?,
                size,
                yaw: 0.0,
                scale: 1.0,
                tile,
                offset: [0.0; 2],
                solid: true,
            }));
        }
        ["panel", ..] => {
            return Err(
                "panel takes nothing, at X Y Z, match, texture NAME, size X Y Z, tile M, \
                 offset U V, or a texture and x y z"
                    .into(),
            );
        }
        ["solid", on @ ("on" | "off")] => match selected(state)? {
            Target::Prop(at) => {
                let mut prop = (state.editor.project.area_file.props.get(at).cloned())
                    .ok_or("the selected prop is gone")?;
                prop.solid = *on == "on";
                state.apply(Edit::SetProp(at, prop));
            }
            Target::Panel(at) => {
                let mut panel = (state.editor.project.area_file.panels.get(at).cloned())
                    .ok_or("the selected panel is gone")?;
                panel.solid = *on == "on";
                state.apply(Edit::SetPanel(at, panel));
            }
            _ => return Err("only a prop or panel is solid or not".into()),
        },
        ["box", rest @ ..] => {
            let (centre, size, yaw) = match rest {
                [] => {
                    let mut at = place_point(state, cameras);
                    at[2] += NEW_BOX[2] * 0.5;
                    (at, NEW_BOX, 0.0)
                }
                [cx, cy, cz, sx, sy, sz] => (point(&[cx, cy, cz])?, point(&[sx, sy, sz])?, 0.0),
                [cx, cy, cz, sx, sy, sz, yaw] => {
                    (point(&[cx, cy, cz])?, point(&[sx, sy, sz])?, number(yaw)?)
                }
                _ => return Err("box takes a centre, a size and a yaw".into()),
            };
            let name = free_area_name(&state.editor.project, studio_core::EntryKind::Box, "box");
            state.apply(Edit::AddBox(CollisionBox {
                name,
                centre,
                size,
                yaw,
                role: BoxRole::Solid,
            }));
        }
        ["role", word] => {
            let Target::Box(at) = selected(state)? else {
                return Err("only a box has a role".into());
            };
            let role = match *word {
                "solid" => BoxRole::Solid,
                "walkable" => BoxRole::Walkable,
                "block" => BoxRole::Block,
                "floor" => BoxRole::Floor,
                _ => return Err("role takes solid, walkable, block or floor".into()),
            };
            state.apply(Edit::Role(at, role));
        }
        ["lighting", word] => {
            let value = kjk_game::rolloff::force(word)?;
            kjk_game::lighting_bakes::note_picked(
                value == kjk_game::lighting_bakes::SETTING_VALUE,
                true,
            );
            // Under Classic the game keeps mod lights and bakes off (D23),
            // so the view shows what a player under Classic sees.
            if value == "classic" {
                state.light_view = kjk_game::light_mode::Mode::Off;
            }
            // Under Enhanced Lightmaps a player sees the area's bake, so the
            // view shows it too: Studio's newest bake, else the mods' bake.
            if value == kjk_game::lighting_bakes::SETTING_VALUE {
                state.light_view = kjk_game::light_mode::Mode::Baked;
                if state.bake.is_none() {
                    state.bake = state.setup.bakes.first().cloned();
                }
            }
            state.reload_asked = true;
            state.quiet = SETTLE_FRAMES;
            state.say(format!(
                "lighting: {value}; the area is drawn again with it"
            ));
        }
        ["light", "view", view, rest @ ..] => {
            use kjk_game::light_mode::Mode;
            let next_mode = match *view {
                "game" => Mode::Off,
                "live" => Mode::Live,
                "lamps" => Mode::LampsOnly,
                "baked" => Mode::Baked,
                _ => return Err("light view takes game, live, lamps or baked".into()),
            };
            // Finding 88: validate `link_path` before mutating `state.light_view`.
            let next_bake = if !rest.is_empty() {
                Some(link_path(state, &rest.join(" "), agent_link::Use::Bake)?)
            } else {
                None
            };
            state.light_view = next_mode;
            if let Some(bake) = next_bake {
                state.bake = Some(bake);
            } else if state.light_view == Mode::Baked && state.bake.is_none() {
                state.bake = state.setup.bakes.first().cloned();
                if state.bake.is_none() {
                    state.say("no bake of this area was found; name its folder");
                }
            }
            state.quiet = SETTLE_FRAMES;
        }
        ["lights", on @ ("on" | "off")] => {
            state.show_lights = *on == "on";
            state.quiet = SETTLE_FRAMES;
        }
        ["lights", "own", "on" | "true"] => {
            state.apply(Edit::SetOwnLights(Some(true)));
            state.say("Replacing built-in lights with this mod's lights (own_lights = true).");
        }
        ["lights", "own", "off" | "false" | "reset"] => {
            state.apply(Edit::SetOwnLights(None));
            state.say("Adding this mod's lights to built-in lights (own_lights unset).");
        }
        ["select", "light", n] => {
            let at: usize = n.parse().map_err(|_| format!("{n:?} is not a number"))?;
            if at >= state.editor.project.area_file.lights.len() {
                return Err(format!("there is no placed light {at}"));
            }
            state.editor.select(Some(Target::Light(at)), false);
        }
        ["select", "fitted", n] => {
            let at: usize = n.parse().map_err(|_| format!("{n:?} is not a number"))?;
            if at >= state.editor.seen_lights.len() {
                return Err(format!(
                    "there is no fitted light {at} (are the lights drawn?)"
                ));
            }
            state.editor.select(Some(Target::Fitted(at)), false);
        }
        ["light", "copy"] => {
            let Target::Fitted(at) = selected(state)? else {
                return Err("only a fitted light is copied as a placed light".into());
            };
            // The list is made again with every drawing, and is empty
            // while the lights are not shown.
            let seen = state.editor.seen_lights.get(at).cloned();
            let (mut light, source) = seen
                .ok_or("Light is not available while lights are hidden. Show the lights again.")?;
            light.reason = format!("Copied from the fitted light of {source}.");
            state.apply(Edit::AddLight(light));
        }
        [
            "light",
            field @ ("colour" | "radius" | "cone" | "strip" | "reason"),
            rest @ ..,
        ] => {
            let Target::Light(at) = selected(state)? else {
                return Err("only a light placed by hand is changed".into());
            };
            let lights = &state.editor.project.area_file.lights;
            let mut light = lights.get(at).cloned().ok_or("the light is gone")?;
            match (*field, rest) {
                ("colour", [r, g, b]) => light.colour = [number(r)?, number(g)?, number(b)?],
                ("radius", [r]) => light.radius = number(r)?,
                ("cone", [c]) => {
                    light.cone = number(c)?;
                    if light.cone > 0.0 && light.aim == [0.0; 3] {
                        light.aim = [0.0, 0.0, -1.0];
                    }
                }
                ("strip", [half]) => {
                    light.half = number(half)?;
                    if light.half > 0.0 && light.way == [0.0; 3] {
                        light.way = [1.0, 0.0, 0.0];
                    }
                }
                ("reason", words) => light.reason = words.join(" "),
                _ => {
                    return Err(
                        "light colour R G B, radius R, cone C, strip HALF or reason TEXT".into(),
                    );
                }
            }
            state.apply(Edit::SetLight(at, light));
        }
        ["kind", field, rest @ ..] => {
            fn ensure_shine(kind: &mut studio_core::LightKind) -> &mut level_data::kinds::Shine {
                kind.shine.get_or_insert_with(|| level_data::kinds::Shine {
                    form: "faint".into(),
                    colour: [1.0; 3],
                    reach: 3.0,
                    strength: 0.5,
                    cone: 0.2,
                    line: false,
                    gather: false,
                    off: None,
                    bright: false,
                    longest: None,
                    tint: false,
                    always: false,
                    grow: false,
                    dark: false,
                    lift: None,
                    door: false,
                })
            }
            let mut kind = selected_kind(state)?;
            match (*field, rest) {
                ("strength", [s]) => ensure_shine(&mut kind).strength = number(s)?,
                ("reach", [r]) => ensure_shine(&mut kind).reach = number(r)?,
                ("colour", [r, g, b]) => {
                    ensure_shine(&mut kind).colour = [number(r)?, number(g)?, number(b)?];
                }
                ("cone", [c]) => ensure_shine(&mut kind).cone = number(c)?,
                ("lamp", [on @ ("on" | "off")]) => {
                    if *on == "on" {
                        let _ = ensure_shine(&mut kind);
                    } else {
                        kind.shine = None;
                    }
                }
                ("reason", words) => kind.reason = words.join(" "),
                _ => {
                    return Err(
                        "kind strength S, reach R, colour R G B, cone C, lamp on|off or reason TEXT"
                            .into(),
                    );
                }
            }
            set_kind(state, kind);
        }
        ["level", room, level] => {
            let level = match *level {
                "none" => None,
                level => Some(number(level)?),
            };
            state.apply(Edit::SetLevel(room.to_string(), level));
        }
        ["bake"] | ["bake", "renew"] | ["audit"] if !state.setup.tools => {
            return Err(NO_TOOLS.into());
        }
        // `bake renew` bakes and keeps the new bake in the project when it
        // is done: a stale kept bake made again in one step.
        ["bake"] | ["bake", "renew"] => {
            if state.bake_job.is_some() || state.bake_request.is_some() {
                return Err("a bake is running".into());
            }
            command(state, &["save"], cameras)?;
            state.bake_from = Some(light_digest(state));
            state.bake_renew = words.len() == 2;
            state.bake_request = Some(crate::bake::label_now());
            state.quiet = SETTLE_FRAMES;
        }
        // The bake the view shows kept in the project, where play with the
        // project finds it; and the project's bake taken out again.
        ["bake", "keep"] => keep_shown_bake(state)?,
        ["bake", "drop"] => {
            let project = &state.editor.project;
            let kept = studio_core::project::kept_bake_path(&project.folder, &project.module);
            if !kept.is_dir() {
                return Err("the project keeps no bake of this level".into());
            }
            let made_from = made_from_path(&project.folder, &project.module);
            mod_files::check(&project.folder, &made_from, mod_files::To::Change)?;
            mod_files::remove_dir(&project.folder, &kept)?;
            if made_from.is_file() {
                mod_files::remove_file(&project.folder, &made_from)?;
            }
            forget_bake(state);
            state.setup.bakes.retain(|had| *had != kept);
            if state.bake.as_ref() == Some(&kept) {
                state.bake = state.setup.bakes.first().cloned();
                if state.bake.is_none() {
                    state.light_view = kjk_game::light_mode::Mode::Off;
                }
            }
            state.say("Removed saved bake from project.");
        }
        ["bake", "compare"] => {
            let [newest, before, ..] = state.setup.bakes.as_slice() else {
                return Err("there are not two bakes of this area to compare".into());
            };
            let other = if state.bake.as_ref() == Some(newest) {
                before.clone()
            } else {
                newest.clone()
            };
            state.say(format!("showing the bake {}", other.display()));
            state.bake = Some(other);
            state.light_view = kjk_game::light_mode::Mode::Baked;
        }
        ["walk"] => {
            command(state, &["save"], cameras)?;
            walk(state, None)?;
        }
        ["walk", "here"] => {
            let spot = view_spot(state, cameras)?;
            command(state, &["save"], cameras)?;
            walk(state, Some(spot))?;
        }
        ["nav", on @ ("on" | "off")] => {
            state.show_nav = *on == "on";
            state.quiet = SETTLE_FRAMES;
        }
        ["outline", rest @ ..] => {
            let target = selected(state)?;
            let Target::Object(kind @ (Kind::Trigger | Kind::Encounter), index) = target else {
                return Err("select a trigger or an encounter".into());
            };
            let z = state
                .editor
                .entry(kind, index)
                .map_or(0.0, |entry| entry.position[2]);
            if rest.len() < 6 || rest.len() % 2 != 0 {
                return Err("an outline is three or more points, X Y each".into());
            }
            let points = rest
                .chunks(2)
                .map(|pair| Ok([number(pair[0])?, number(pair[1])?, z]))
                .collect::<Result<Vec<_>, String>>()?;
            state.apply(Edit::Outline(target, points));
        }
        ["area", rest @ ..] => area_command(state, rest)?,
        ["talk", name] => {
            let target = selected(state)?;
            let name = if *name == "-" { "" } else { name };
            state.change_template(target, Change::Conversation(name.to_ascii_lowercase()));
        }
        ["conversation", rest @ ..] => conversation_command(state, rest, cameras)?,
        ["keys", rest @ ..] => crate::keys::command(state, rest)?,
        ["blocks", event, "clear"] => {
            let target = selected(state)?;
            set_blocks(state, target, event, Vec::new())?;
        }
        ["blocks", event, "remove", n] => {
            let target = selected(state)?;
            let mut blocks = event_blocks(state, target, event)?
                .1
                .unwrap_or_else(Vec::new);
            let n: usize = n
                .parse()
                .map_err(|_| format!("{n:?} is not a block's place"))?;
            if n == 0 || n > blocks.len() {
                return Err(format!("there is no block {n}"));
            }
            blocks.remove(n - 1);
            set_blocks(state, target, event, blocks)?;
        }
        ["blocks", event, "add", key, values @ ..] => {
            let target = selected(state)?;
            let kind = studio_core::blocks::kind(key).ok_or_else(|| {
                let kinds: Vec<&str> = (studio_core::blocks::KINDS.iter())
                    .map(|kind| kind.key)
                    .collect();
                format!(
                    "{key:?} is not a kind of block: the kinds are {}",
                    kinds.join(", ")
                )
            })?;
            let mut block = studio_core::blocks::Block::new(kind);
            for (slot, value) in block.values.iter_mut().zip(values.iter()) {
                *slot = value.to_string();
            }
            let mut blocks = event_blocks(state, target, event)?
                .1
                .unwrap_or_else(Vec::new);
            blocks.push(block);
            set_blocks(state, target, event, blocks)?;
        }
        ["link", "none"] => link(state, "", "")?,
        ["link", module] => link(state, module, "")?,
        ["link", module, tag] => link(state, module, tag)?,
        ["entrance", "drop", area] => state.apply(Edit::DropOther(area.to_string())),
        // A new trigger in another level that leads into this one.
        ["entrance", "add", module, template, x, y, z, rest @ ..] => {
            let at = point(&[x, y, z])?;
            entrance_add(state, module, template, at, rest)?;
        }
        ["entrance", module, kind, index] => {
            entrance(state, module, (kind, index), "")?;
        }
        ["entrance", module, kind, index, tag] => {
            entrance(state, module, (kind, index), tag)?;
        }
        // A script's whole text, from a file: for an agent, which cannot
        // type in the viewer.
        //
        // The file is UTF-8, or in the games' code page, every byte one
        // character, as a script's own file is (`draft_of`). It was read
        // as UTF-8 alone, so a letter such as "ä" in a file of the games'
        // code page became a character no script holds, and a save wrote
        // it as `?`.
        ["script", "text", name, path @ ..] if !path.is_empty() => {
            let name = name.to_ascii_lowercase();
            let path = link_path(state, &path.join(" "), agent_link::Use::Read)?;
            let bytes =
                std::fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))?;
            let text = match String::from_utf8(bytes) {
                Ok(text) => text,
                Err(other) => other.into_bytes().into_iter().map(char::from).collect(),
            };
            let text = text.replace("\r\n", "\n");
            if let Some(problem) = crate::script_edit::name_problem(&name) {
                return Err(problem);
            }
            put_draft(state, &name, text);
            state.say(format!(
                "Loaded text from {} into {name}. Save to write and compile it.",
                path.display()
            ));
            state.pending_ui.push(vec!["view".into(), name]);
        }
        ["script", "new", name] => new_script(state, name, false)?,
        ["script", "new", name, "conditional"] => new_script(state, name, true)?,
        ["script", "edit", name] => {
            let name = name.to_ascii_lowercase();
            state.draft_of(&name)?;
            state.pending_ui.push(vec!["view".into(), name]);
        }
        ["script", "write"] => write_whole_drafts(state)?,
        ["script", "compile"] => {
            write_whole_drafts(state)?;
            compile_scripts(state);
        }
        // Finding 57: accept multi-word object tags containing spaces.
        ["script", kind @ ("try" | "debug"), name, tag @ ..] => {
            let debug = *kind == "debug";
            let joined = tag.join(" ");
            let on = (!joined.is_empty()).then_some(joined.as_str());
            try_script(state, name, on, debug, cameras)?;
        }
        ["script", label, script] => {
            let target = selected(state)?;
            let script = if *script == "-" { "" } else { script };
            state.change_template(
                target,
                Change::Script(label.to_string(), script.to_string()),
            );
        }
        [
            "flag",
            flag @ ("useable" | "inventory"),
            on @ ("on" | "off"),
        ] => {
            let target = selected(state)?;
            let label = if *flag == "useable" {
                "Useable"
            } else {
                "HasInventory"
            };
            state.change_template(target, Change::Flag(label.to_string(), *on == "on"));
        }
        // The project's own items (`studio_core::items`): a copy of one of
        // the game's, with a name and a text of its own.
        ["item", "new", name, base] => {
            let (name, base) = (name.to_ascii_lowercase(), base.to_ascii_lowercase());
            if let Some(problem) = studio_core::items::name_problem(&name) {
                return Err(problem);
            }
            if state.editor.project.templates.contains_key(&name)
                || state.setup.resolver.find(&name, ResType::UTI).is_some()
            {
                return Err(format!("there is an item named {name} already"));
            }
            let gff = match (state.setup.resolver.read(&base, ResType::UTI))
                .and_then(|bytes| fmt_odyssey::gff::Gff::parse(&bytes).ok())
            {
                Some(gff) => gff,
                // An item only another level of the game has.
                None => {
                    crate::elsewhere::import(state, &base, ResType::UTI, false)
                        .ok_or(format!("the game has no item {base} to copy"))??
                        .gff
                }
            };
            let mut gff = studio_core::items::new_item(&gff, &name)?;
            studio_core::items::note_base(&mut gff, &base);
            state.apply(Edit::SetTemplate {
                name: name.clone(),
                template: Box::new(studio_core::Template {
                    restype: ResType::UTI,
                    from: base.clone(),
                    gff,
                }),
            });
            state.say(format!("new item {name}, a copy of {base}"));
        }
        ["item", what @ ("name" | "text"), name, words @ ..] => {
            let text = words.join(" ");
            if *what == "name" {
                change_item(state, name, studio_core::items::ItemChange::Name(text))?;
            } else {
                set_typed(state, TypedText::ItemText(name.to_string()), &text)?;
            }
        }
        ["item", "tag", name, tag] => {
            change_item(
                state,
                name,
                studio_core::items::ItemChange::Tag(tag.to_string()),
            )?;
        }
        ["item", "number", name, label, value] => {
            let value = f64::from(number(value)?);
            change_item(
                state,
                name,
                studio_core::items::ItemChange::Number(label.to_string(), value),
            )?;
        }
        ["item", "drop", name] => {
            own_item(state, name)?;
            state.apply(Edit::DropTemplate(name.to_ascii_lowercase()));
        }
        // What one of the project's items does (`studio_core::item_props`).
        [
            "item",
            "property",
            name,
            "add",
            row,
            subtype,
            value,
            rest @ ..,
        ] => {
            let param = match rest {
                [] => 0,
                [param] => row_number(param)?,
                _ => return Err("item property NAME add ROW SUBTYPE VALUE [PARAM]".into()),
            };
            let property = property_of(
                state,
                row_number(row)?,
                row_number(subtype)?,
                row_number(value)?,
                param,
            )?;
            let mut item = own_item(state, name)?;
            studio_core::item_props::add(&mut item.gff, property);
            let shown = property_shown(state, &property);
            state.apply(Edit::SetTemplate {
                name: name.to_ascii_lowercase(),
                template: Box::new(item),
            });
            state.say(format!("{name} has {shown}"));
        }
        ["item", "property", name, "remove", at] => {
            let mut item = own_item(state, name)?;
            studio_core::item_props::remove(&mut item.gff, usize::from(row_number(at)?))?;
            state.apply(Edit::SetTemplate {
                name: name.to_ascii_lowercase(),
                template: Box::new(item),
            });
        }
        ["item", "property", name, "clear"] => {
            let mut item = own_item(state, name)?;
            studio_core::item_props::clear(&mut item.gff);
            state.apply(Edit::SetTemplate {
                name: name.to_ascii_lowercase(),
                template: Box::new(item),
            });
        }
        ["item", "properties", name] => {
            let item = own_item(state, name)?;
            let shown = properties_shown(state, &item.gff);
            let said = if shown.is_empty() {
                format!("{name} has no properties")
            } else {
                format!("{name} has {}", shown.join("; "))
            };
            state.say(said.clone());
            state.answer = Some(said);
        }
        // The project's own quests (`studio_core::journal`).
        ["quest", "new", tag, name @ ..] => {
            let mut jrl = journal(state);
            studio_core::journal::add_quest(&mut jrl, tag, &name.join(" "))?;
            set_journal(state, jrl, tag);
        }
        ["quest", how @ ("entry" | "end"), tag, n, text @ ..] => {
            let id: u32 = n
                .parse()
                .map_err(|_| format!("{n:?} is not an entry's number"))?;
            let entry = TypedText::QuestEntry {
                tag: tag.to_string(),
                id,
                end: *how == "end",
            };
            set_typed(state, entry, &text.join(" "))?;
        }
        ["quest", "drop", tag] => {
            let mut jrl = journal_to_change(state, tag)?;
            studio_core::journal::drop_quest(&mut jrl, tag)?;
            set_journal(state, jrl, tag);
        }
        ["quest", "show", tag] => {
            let (tag, name, entries) = shown_quest(state, &journal(state), tag)
                .ok_or(format!("the journal has no quest {tag}"))?;
            state.say(format!("quest {tag}: {name}, {} entries", entries.len()));
            let mut listed = Vec::new();
            for (id, text, end) in entries {
                let closes = if end { ", closes the quest" } else { "" };
                state.say(format!("  {id}{closes}: {text}"));
                listed.push(format!("{id}{closes}: {text}"));
            }
            state.answer = Some(format!("quest {tag}: {name}; {}", listed.join("; ")));
            for line in crate::quest_links::described(state, &tag) {
                state.say(format!("  {line}"));
            }
        }
        ["quest", "script", tag, n] => {
            let id: u32 = n
                .parse()
                .map_err(|_| format!("{n:?} is not an entry's number"))?;
            let (tag, _, entries) = shown_quest(state, &journal(state), tag)
                .ok_or(format!("the journal has no quest {tag}"))?;
            let (_, text, end) = (entries.iter())
                .find(|(had, _, _)| *had == id)
                .ok_or(format!("the quest {tag} has no entry {id}"))?;
            let name = quest_script_name(state, &tag, id)?;
            let text = studio_core::journal::entry_script(&name, &tag, id, text, *end);
            add_script(state, &name, text)?;
        }
        ["item", "add", item] => {
            let target = selected(state)?;
            state.change_template(target, Change::AddItem(item.to_ascii_lowercase()));
        }
        // The items whose file name or in-game name holds TEXT, the best
        // first, as the search-and-pick fields list them (`choose`).
        ["item", "find", words @ ..] if !words.is_empty() => {
            let typed = words.join(" ");
            let all = crate::choose::items(state);
            let found: Vec<String> = crate::choose::ranked(&all, &typed)
                .into_iter()
                .take(10)
                .map(|choice| {
                    if choice.name.is_empty() {
                        choice.value.clone()
                    } else {
                        format!("{} ({}, {})", choice.value, choice.name, choice.note)
                    }
                })
                .collect();
            let said = if found.is_empty() {
                format!("no item holds {typed:?}")
            } else {
                found.join("; ")
            };
            state.say(said.clone());
            state.answer = Some(said);
        }
        // An item given to the selected creature, store or placeable. A
        // placeable that holds no items is made a container first.
        ["item", "give", item] => {
            let item = item.to_ascii_lowercase();
            if !crate::choose::item_known(state, &item) {
                return Err(format!("there is no item {item}"));
            }
            let target = selected(state)?;
            let Target::Object(kind @ (Kind::Creature | Kind::Placeable | Kind::Store), index) =
                target
            else {
                return Err("only a creature, a store or a placeable is given items".into());
            };
            if kind == Kind::Placeable {
                let holds = (state.editor.entry(kind, index))
                    .and_then(|entry| state.behaviour_source(kind, &entry))
                    .and_then(|gff| studio_core::template::flag(&gff, "HasInventory"))
                    .unwrap_or(false);
                if !holds {
                    state.change_template(target, Change::Flag("HasInventory".into(), true));
                }
            }
            state.change_template(target, Change::AddItem(item.clone()));
            state.say(format!("gave {item}"));
        }
        ["item", "remove", at] => {
            let target = selected(state)?;
            let at: usize = at.parse().map_err(|_| format!("{at:?} is not a number"))?;
            state.change_template(target, Change::RemoveItem(at));
        }
        // The selected creature made as tough as another: it takes that
        // creature's classes, feats, attributes and hit points
        // (`studio_core::fields::FIGHT`) and keeps its own name, look,
        // faction, scripts and equipment.
        ["fights", "like", template] => {
            let target = selected(state)?;
            let name = template.to_ascii_lowercase();
            let other = match state.template_gff(&name, ResType::UTC) {
                Some(gff) => gff,
                None => {
                    crate::elsewhere::import(state, &name, ResType::UTC, false)
                        .ok_or(format!("the game has no creature template {name}"))??
                        .gff
                }
            };
            let level: u32 = (studio_core::fields::classes(&other).iter())
                .map(|(_, levels, _)| u32::from(*levels))
                .sum();
            let hit_points = other.root.int("MaxHitPoints").unwrap_or(0);
            state.change_template(
                target,
                Change::Field(studio_core::fields::FieldChange::Like(Box::new(other.root))),
            );
            state.say(format!(
                "Copied combat stats from \"{name}\" (level {level}, {hit_points} HP)."
            ));
        }
        [
            "number" | "name" | "class" | "feat" | "power" | "skill" | "equip" | "spawn"
            | "spawnpoint",
            ..,
        ]
        | ["item", _, "drops" | "infinite", _] => field_command(state, words)?,
        ["navlink", kind @ ("jump" | "drop"), x1, y1, z1, x2, y2, z2] => {
            let kind = if *kind == "jump" {
                studio_core::LinkKind::Jump
            } else {
                studio_core::LinkKind::Drop
            };
            let name = free_area_name(&state.editor.project, studio_core::EntryKind::Link, "link");
            state.apply(Edit::AddLink(studio_core::area::NavLink {
                name,
                kind,
                from: [number(x1)?, number(y1)?, number(z1)?],
                to: [number(x2)?, number(y2)?, number(z2)?],
            }));
        }
        ["navlink", "remove", at] => {
            let at: usize = at.parse().map_err(|_| format!("{at:?} is not a number"))?;
            state.apply(Edit::RemoveLink(at));
        }
        ["echo", on @ ("on" | "off")] => {
            state.show_echo = *on == "on";
            state.quiet = SETTLE_FRAMES;
        }
        ["carry", on @ ("on" | "off")] => {
            state.show_carry = *on == "on";
            state.quiet = SETTLE_FRAMES;
        }
        ["collision", on @ ("on" | "off")] => {
            state.show_collision = *on == "on";
            state.quiet = SETTLE_FRAMES;
        }
        ["save"] => save(state)?,
        ["play"] => {
            command(state, &["save"], cameras)?;
            play(state, None)?;
        }
        ["play", "here"] => {
            let spot = view_spot(state, cameras)?;
            command(state, &["save"], cameras)?;
            play(state, Some(spot))?;
        }
        ["play", "lighting", word] => {
            state.play_lighting = crate::play_lighting::of_word(word)?;
            crate::play_lighting::save(state.play_lighting)?;
            let choice = crate::play_lighting::choice(state.play_lighting);
            state.say(format!("play lighting: {}. {}", choice.name, choice.hint));
        }
        ["play", "profile", name] => {
            let said = crate::test_play::choose(&mut state.editor.project, name)?;
            state.look.again();
            state.say(said);
            // The old choice can be the reason that Studio left mods out.
            if state.setup.left_out.is_some() {
                open_install_again(state);
            }
        }
        // The audit takes a while, so it runs on a thread of its own and
        // `redraw` shows its result when it ends.
        ["audit"] => {
            if state.audit_job.is_some() {
                return Err("an audit is running".into());
            }
            command(state, &["save"], cameras)?;
            let project = &state.editor.project;
            let profile = crate::test_play::write_work_profile(project)?;
            let mut audit = std::process::Command::new(&state.setup.program);
            audit.arg(crate::child::profile_arg(&profile));
            audit.args(["collision", "audit", "--", &project.game, &project.module]);
            let result = AuditResult::default();
            let slot = result.clone();
            std::thread::spawn(move || {
                let output = crate::child::output(audit)
                    .map_err(|error| format!("kjk collision audit did not start: {error}"));
                if let Ok(mut slot) = slot.lock() {
                    *slot = Some(output);
                }
            });
            state.audit_job = Some((std::time::Instant::now(), result));
            state.say("the audit started");
        }
        ["distance", what @ ("inspect" | "check")] => {
            command(state, &["save"], cameras)?;
            let what = if *what == "check" { "check" } else { "inspect" };
            crate::distance::start(state, what)?;
        }
        ["heat", rest @ ..] => {
            let said = crate::look_tables::command(state, &crate::look_tables::HEAT, rest)?;
            state.answer = Some(said);
        }
        ["eyes", rest @ ..] => {
            let said = crate::look_tables::command(state, &crate::look_tables::EYES, rest)?;
            state.answer = Some(said);
        }
        ["distance", rest @ ..] => {
            let said = crate::far_haze::command(state, rest)?;
            state.answer = Some(said);
        }
        _ => return Err("Unknown edit command.".into()),
    }
    Ok(())
}

/// Shows the result of an audit that ended: its lines kept for the details
/// panel and the dump, and its summary said.
pub(super) fn finish_audit(state: &mut EditorState, output: &std::process::Output, seconds: u64) {
    let text = String::from_utf8_lossy(&output.stdout);
    state.audit = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(str::to_string)
        .collect();
    // Each reach's line ends "... N regions: E escapes, P perches, ...".
    let count = |line: &str, word: &str| {
        line.split(',').find_map(|part| {
            part.trim()
                .strip_suffix(word)?
                .rsplit(' ')
                .next()?
                .parse::<usize>()
                .ok()
        })
    };
    let reaches: Vec<String> = state
        .audit
        .iter()
        .filter(|line| {
            let line = line.trim_start();
            ["walk ", "jump ", "force "]
                .iter()
                .any(|reach| line.starts_with(reach))
        })
        .cloned()
        .collect();
    let most = |word: &str| {
        reaches
            .iter()
            .filter_map(|line| count(line, word))
            .max()
            .unwrap_or(0)
    };
    let (escapes, perches) = (most(" escapes"), most(" perches"));
    if !output.status.success() && reaches.is_empty() {
        let why = String::from_utf8_lossy(&output.stderr);
        state.end(Job::Audit, Err(format!("the audit failed: {}", why.trim())));
        return;
    }
    let says = format!(
        "Audit finished ({seconds} s): {escapes} escape regions, {perches} off-walkmesh perches."
    );
    state.end(Job::Audit, Ok(says));
}

/// Starts a bake of the area from `scene`'s lights (`bake`): its dump is
/// written first, then `kjk detail-bake` runs on a thread of its own.
pub(super) fn start_bake(
    state: &EditorState,
    scene: &LoadedScene,
    label: String,
) -> Result<crate::bake::BakeJob, String> {
    let project = &state.editor.project;
    let light_data = (state.setup.light_data.clone())
        .ok_or("no light data folder was found (set KJK_LIGHT_DATA)")?;
    let light_kinds = crate::light_kinds_of(&state.setup.program)
        .ok_or("no folder for bakes was found: set KJK_HOME")?;
    let folder = crate::bake::folder_of(&light_kinds, &project.module);
    std::fs::create_dir_all(&folder).map_err(|error| format!("{}: {error}", folder.display()))?;
    let dump = folder.join(format!("lights-{label}.txt"));
    game_render::fitted_lights::dump_lights(scene, &dump.to_string_lossy());
    if !dump.is_file() {
        return Err(format!(
            "the lights' dump {} was not written",
            dump.display()
        ));
    }
    // The area's light file sets its bake in its `[bake]` table, before
    // `bake.toml`'s entry for the module. It is read again now, so a light
    // file changed since the scene was drawn bakes as it is now. A light
    // file that does not read or parse stops the bake, where the drawing
    // keeps its last good text.
    let mut area_data = (*scene.area_data).clone();
    let _ = area_data.reload();
    if let Some(why) = area_data.light_problem() {
        return Err(format!("The bake did not start, because the {why}"));
    }
    let light_file = area_data.light_file();
    let bake_toml = match std::fs::read_to_string(light_data.join("bake.toml")) {
        Ok(text) => text,
        Err(_)
            if light_file
                .and_then(studio_core::levels::light_file_entry)
                .is_some() =>
        {
            String::new()
        }
        Err(error) => return Err(format!("bake.toml: {error}")),
    };
    let mut entry = studio_core::levels::module_entry(light_file, &bake_toml, &project.module);
    if let Some(problem) = entry.problems.first() {
        return Err(format!(
            "the bake settings of {}: {problem}",
            project.module
        ));
    }
    // A sky file owns the area's suns and its soft light.
    let sky = area_data.sky();
    if let Some(sky) = &sky {
        entry.sun_args = sky.bake_args();
    }
    // A module whose entry sets no sun takes the sun the project sets for
    // its area, seen from the middle of its floors. A new map's sun lit
    // its characters and none of its bake, and the owner's snowfield came
    // out of the bake evenly grey (24 November 2026).
    if entry.sun_args.is_none()
        && sky.is_none()
        && let Some(sun) = state.editor.sun()
    {
        let (low, high) = (scene.rooms.iter())
            .flat_map(|room| room.floor.iter().flatten())
            .fold(([f32::MAX; 3], [f32::MIN; 3]), |(low, high), p| {
                (
                    std::array::from_fn(|axis| low[axis].min(p[axis])),
                    std::array::from_fn(|axis| high[axis].max(p[axis])),
                )
            });
        if low[0] <= high[0] {
            let middle = std::array::from_fn(|axis| (low[axis] + high[axis]) / 2.0);
            entry.sun_args = studio_core::levels::project_sun_args(&sun, middle);
        }
    }
    let profile = crate::test_play::write_work_profile(project)?;
    Ok(crate::bake::BakeJob::start(crate::bake::Plan {
        program: state.setup.program.clone(),
        profile,
        project: project.name.clone(),
        module: project.module.clone(),
        game: project.game.clone(),
        light_data,
        own_levels: levels_own(state).then(|| project.levels.clone()),
        entry,
        folder,
        label,
        dump,
    }))
}

/// The kind of fitting of the selected light the game places (a fitted
/// light): as the editor has changed it, else as the light data holds it,
/// else the general rules' faint light for a texture the data does not
/// name.
pub(crate) fn selected_kind(state: &EditorState) -> Result<studio_core::LightKind, String> {
    let Target::Fitted(at) = selected(state)? else {
        return Err("Only fitted lights have a fitting type.".into());
    };
    let (_, texture) = state
        .editor
        .seen_lights
        .get(at)
        .ok_or("the light is gone")?;
    if texture == "hidden lamp" {
        return Err("Hidden room lamps have no fitting type.".into());
    }
    let on = if state
        .editor
        .seen_on_placeable
        .get(at)
        .copied()
        .unwrap_or(false)
    {
        Fixture::Placeable
    } else {
        Fixture::Room
    };
    kind_of(state, texture, on)
}

/// The kind `texture` (on placeables or rooms) as the editor has it.
pub(crate) fn kind_of(
    state: &EditorState,
    texture: &str,
    on: Fixture,
) -> Result<studio_core::LightKind, String> {
    if let Some(kind) = (state.editor.project.kinds)
        .iter()
        .find(|kind| kind.texture.eq_ignore_ascii_case(texture) && kind.on == on)
    {
        return Ok(kind.clone());
    }
    if let Some(kind) = (state.editor.project.lower_kinds)
        .iter()
        .find(|kind| kind.texture.eq_ignore_ascii_case(texture) && kind.on == on)
    {
        return Ok(kind.clone());
    }
    Ok(shipped_kind(state, texture, on))
}

/// The kind `texture` (on placeables or rooms) as kjk's built-in light data
/// holds it, falling back to a default faint light.
pub(super) fn shipped_kind(
    state: &EditorState,
    texture: &str,
    on: Fixture,
) -> studio_core::LightKind {
    shipped_kind_for(&state.editor.project.game, texture, on).unwrap_or_else(|| {
        studio_core::LightKind {
            texture: texture.to_ascii_lowercase(),
            on,
            shine: Some(level_data::kinds::Shine {
                form: "faint".into(),
                colour: [1.0; 3],
                reach: 3.0,
                strength: 0.5,
                cone: 0.2,
                line: false,
                gather: false,
                off: None,
                bright: false,
                longest: None,
                tint: false,
                always: false,
                grow: false,
                dark: false,
                lift: None,
                door: false,
            }),
            reason: String::new(),
        }
    })
}

/// Changes a kind of fitting (`Edit::SetKind`), keeping how the light data
/// held it the first time, for the view to show again on undo.
pub(crate) fn set_kind(state: &mut EditorState, kind: studio_core::LightKind) {
    keep_kind_original(state, &kind);
    state.apply(Edit::SetKind(kind));
}

/// `set_kind` for a change the window makes: its numbers, its colour and
/// its reason are changed a frame or a letter at a time, so those changes
/// are a run named by the kind (`apply_run`).
pub(crate) fn set_kind_run(state: &mut EditorState, kind: studio_core::LightKind) {
    keep_kind_original(state, &kind);
    let key = format!("kind {} {}", kind.texture, kind.on.word());
    state.apply_run(&key, Edit::SetKind(kind));
}

/// Keeps how the light data held `kind` before its first change (finding 45).
pub(super) fn keep_kind_original(state: &mut EditorState, kind: &studio_core::LightKind) {
    let key = (kind.texture.to_ascii_lowercase(), kind.on);
    if !state.kind_originals.contains_key(&key) {
        let original = shipped_kind_for(&state.editor.project.game, &kind.texture, kind.on);
        state.kind_originals.insert(key, original);
    }
}

/// A light placed by hand of a ready shape at `at`: a lamp that shines all
/// ways, a spotlight straight down, a panel's light that shines along +X,
/// or a strip 1 m long each way along X.
pub(crate) fn light_shape(shape: &str, at: [f32; 3]) -> Option<studio_core::Light> {
    let base = studio_core::Light {
        name: String::new(),
        at,
        colour: [1.0, 0.95, 0.85],
        radius: 6.0,
        aim: [0.0; 3],
        cone: 0.0,
        way: [0.0; 3],
        half: 0.0,
        texture: String::new(),
        reason: String::new(),
    };
    Some(match shape {
        "point" => base,
        "spot" => studio_core::Light {
            aim: [0.0, 0.0, -1.0],
            cone: 0.7,
            ..base
        },
        "panel" => studio_core::Light {
            aim: [1.0, 0.0, 0.0],
            cone: 0.2,
            radius: 3.0,
            ..base
        },
        "strip" => studio_core::Light {
            way: [1.0, 0.0, 0.0],
            half: 1.0,
            ..base
        },
        _ => return None,
    })
}

/// Whether Jedi Academy has the effect file `path`; it is refused when the
/// game is not found or lacks it.
pub(super) fn known_effect(state: &EditorState, path: &str) -> Result<(), String> {
    if state.setup.ja.is_none() {
        return Err("Jedi Academy is not installed: its effects cannot be placed".into());
    }
    if !state.setup.effects.iter().any(|known| known == path) {
        return Err(format!(
            "Jedi Academy has no effect {path}: effects list names them"
        ));
    }
    Ok(())
}

/// Adds Jedi Academy's ambient effect `effect` (a path, `env/fire` or
/// `effects/env/fire.efx`) at `at`, pointing up.
pub(crate) fn add_effect(
    state: &mut EditorState,
    effect: &str,
    at: [f32; 3],
) -> Result<(), String> {
    let path = normalize_effect_path(effect);
    known_effect(state, &path)?;
    let name = free_area_name(
        &state.editor.project,
        studio_core::EntryKind::Effect,
        "effect",
    );
    state.apply(Edit::AddEffect(studio_core::area::Effect {
        name,
        source: level_data::area::Source::Ja,
        effect: path,
        at,
        yaw: 0.0,
        pitch: 90.0,
        every: 2.0,
    }));
    Ok(())
}

pub(crate) fn add_lamp(state: &mut EditorState, mut lamp: studio_core::Lamp) -> Result<(), String> {
    if lamp.name.is_empty() {
        lamp.name = free_area_name(&state.editor.project, studio_core::EntryKind::Lamp, "lamp");
    }
    kjk_game::lamps::model(&state.setup.resolver, &lamp)?;
    state.apply(Edit::AddLamp(lamp));
    Ok(())
}
