//! Editor JSON facts, selection descriptions, and audio preview commands.

#[allow(unused_imports)]
use super::*;

pub(crate) fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Creature => "creature",
        Kind::Door => "door",
        Kind::Placeable => "placeable",
        Kind::Trigger => "trigger",
        Kind::Waypoint => "waypoint",
        Kind::Sound => "sound",
        Kind::Encounter => "encounter",
        Kind::Store => "store",
    }
}

/// What the panel and a dump say about a target.
pub(crate) fn describe(state: &EditorState, target: Target) -> serde_json::Value {
    let placement = state.editor.placement(target);
    let (position, facing) = placement.unwrap_or(([0.0; 3], 0.0));
    match target {
        Target::Object(kind, index) => {
            let entry = state.editor.entry(kind, index);
            // What its template makes it do.
            let behaviour = entry.as_ref().and_then(|entry| {
                let gff = state.behaviour_source(kind, entry)?;
                let own = state.editor.project.templates.get(&entry.template);
                let scripts: BTreeMap<String, String> = studio_core::template::scripts(&gff)
                    .into_iter()
                    .filter(|(_, script)| !script.is_empty())
                    .collect();
                // Every event it has, set or not, and the numbers the
                // editor changes of it (a door's lock, a creature's
                // faction and attributes), each by its field.
                let events: Vec<String> = studio_core::template::scripts(&gff)
                    .into_iter()
                    .map(|(event, _)| event)
                    .collect();
                let restype = studio_core::template::restype(kind).unwrap_or(match kind {
                    Kind::Door => ResType::UTD,
                    _ => ResType::UTW,
                });
                let numbers: BTreeMap<&str, f64> = studio_core::fields::numbers(restype)
                    .iter()
                    .filter_map(|number| {
                        Some((
                            number.label,
                            studio_core::fields::number_of(&gff, number.label)?,
                        ))
                    })
                    .collect();
                Some(serde_json::json!({
                    "project_template": own.is_some(),
                    "copied_from": own.map(|made| made.from.clone()),
                    "scripts": scripts,
                    "events": events,
                    "numbers": numbers,
                    "useable": studio_core::template::flag(&gff, "Useable"),
                    "holds_items": studio_core::template::flag(&gff, "HasInventory"),
                    "items": studio_core::template::items(&gff),
                }))
            });
            serde_json::json!({
                "kind": kind_name(kind),
                "index": index,
                "template": entry.as_ref().map(|e| e.template.clone()),
                "tag": entry.as_ref().map(|e| state.tag_of(e)),
                "position": position,
                "facing": facing,
                "editable": EDITABLE.contains(&kind),
                "behaviour": behaviour,
                "links": crate::links::described(state, kind, index),
            })
        }
        Target::Prop(at) => {
            let prop = state.editor.project.area_file.props.get(at);
            let bounds = prop.and_then(|prop| {
                let model = state.prop_models.get(&prop.key())?.as_ref().ok()?;
                let (sin, cos) = collision::trig::sin_cos_deg(prop.yaw);
                let unit = match prop.source {
                    level_data::area::Source::Ja => collision::UNIT,
                    level_data::area::Source::Kotor => 1.0,
                };
                let points = model.ir.meshes.iter().flat_map(|mesh| &mesh.positions);
                kjk_game::scene::span(points.map(|point| {
                    let [x, y, z] = point.map(|value| value * prop.scale / unit);
                    Vec3::new(
                        prop.position[0] + x * cos - y * sin,
                        prop.position[1] + x * sin + y * cos,
                        prop.position[2] + z,
                    )
                }))
                .map(|(low, high)| [low.to_array(), high.to_array()])
            });
            serde_json::json!({
                "bounds": bounds,
                "kind": "prop",
                "source": prop.map(|p| match p.source {
                    level_data::area::Source::Ja => "jedi-academy",
                    level_data::area::Source::Kotor => "kotor",
                }),
                "index": at,
                "name": prop.map(|p| p.name.clone()),
                "model": prop.map(|p| p.model.clone()),
                "scale": prop.map(|p| p.scale),
                "solid": prop.map(|p| p.solid),
                "position": position,
                "facing": facing,
            })
        }
        Target::Panel(at) => {
            let panel = state.editor.project.area_file.panels.get(at);
            serde_json::json!({
                "kind": "panel",
                "index": at,
                "name": panel.map(|p| p.name.clone()),
                "texture": panel.map(|p| p.texture.clone()),
                "size": panel.map(|p| p.size),
                "tile": panel.map(|p| p.tile),
                "offset": panel.map(|p| p.offset),
                "scale": panel.map(|p| p.scale),
                "solid": panel.map(|p| p.solid),
                "position": position,
                "facing": facing,
            })
        }
        Target::Box(at) => {
            let shape = state.editor.project.area_file.boxes.get(at);
            serde_json::json!({
                "kind": "box",
                "index": at,
                "name": shape.map(|b| b.name.clone()),
                "size": shape.map(|b| b.size),
                "role": shape.map(|b| b.role.word()),
                "position": position,
                "facing": facing,
            })
        }
        Target::Room(at) => {
            let project = &state.editor.project;
            let room = project.map.as_ref().and_then(|map| map.rooms.get(at));
            serde_json::json!({
                "kind": "room",
                "index": at,
                "name": map_build::kotor::room_name(&project.module, at),
                "model": room.map(|room| map_build::kotor::source_model(&room.source)),
                "from": room.map(|room| room.from),
                "position": position,
                "facing": facing,
            })
        }
        Target::Entry => serde_json::json!({
            "kind": "entry",
            "position": position,
            "facing": facing,
        }),
        Target::Light(at) => {
            let light = state.editor.project.area_file.lights.get(at);
            serde_json::json!({
                "kind": "light",
                "index": at,
                "position": position,
                "colour": light.map(|l| l.colour),
                "radius": light.map(|l| l.radius),
                "aim": light.map(|l| l.aim),
                "cone": light.map(|l| l.cone),
                "half": light.map(|l| l.half),
                "reason": light.map(|l| l.reason.clone()),
            })
        }
        Target::Sun => {
            let sun = state.editor.sun();
            let middle = state.editor.level_middle;
            let seen = sun.as_ref().map(|sun| sun_seen_from(sun, middle));
            serde_json::json!({
                "kind": "sun",
                "the_projects": state.editor.project.area_file.sun.is_some(),
                "at": sun.as_ref().map(|sun| sun.at),
                "bearing": seen.map(|seen| seen.0),
                "height": seen.map(|seen| seen.1),
                "distance": seen.map(|seen| seen.2),
                "colour": sun.as_ref().map(|sun| sun.colour),
                "multiplier": sun.as_ref().map(|sun| sun.multiplier),
                "radius": sun.as_ref().map(|sun| sun.radius),
                "level_middle": middle,
            })
        }
        Target::Lamp(at) => {
            let lamp = state.editor.project.area_file.lamps.get(at);
            let drawn = (state.drawn.things.iter())
                .any(|(target, models)| *target == Target::Lamp(at) && !models.is_empty());
            serde_json::json!({
                "kind": "lamp",
                "index": at,
                "position": position,
                "facing": facing,
                "model": lamp.map(|l| l.model.clone()),
                "mesh": lamp.map(|l| l.mesh.clone()),
                "on": lamp.map(|l| l.on.word()),
                "reason": lamp.map(|l| l.reason.clone()),
                "drawn": drawn,
            })
        }
        Target::Effect(at) => {
            let effect = state.editor.project.area_file.effects.get(at);
            serde_json::json!({
                "kind": "effect",
                "index": at,
                "name": effect.map(|e| e.name.clone()),
                "effect": effect.map(|e| e.effect.clone()),
                "pitch": effect.map(|e| e.pitch),
                "every": effect.map(|e| e.every),
                "position": position,
                "facing": facing,
            })
        }
        Target::Fitted(at) => {
            let seen = state.editor.seen_lights.get(at);
            serde_json::json!({
                "kind": "fitted light",
                "index": at,
                "position": position,
                "source": seen.map(|(_, source)| source.clone()),
                "colour": seen.map(|(l, _)| l.colour),
                "radius": seen.map(|(l, _)| l.radius),
            })
        }
    }
}

pub(crate) fn publish(state: Res<EditorState>, mut facts: ResMut<DumpFacts>) {
    if !facts.wanted() {
        return;
    }
    facts.0.insert("editor".into(), facts_of(&state));
}

/// Everything a dump says of the editor (its `editor` fact), which the
/// command `level` writes too: the project, every object, the
/// selection, the props and boxes, the lighting, the navigation mesh, the
/// scripts and conversations, the messages and the project's problems.
pub(crate) fn facts_of(state: &EditorState) -> serde_json::Value {
    let project = &state.editor.project;
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    let entries = state.editor.entries();
    for entry in &entries {
        *counts.entry(kind_name(entry.kind)).or_insert(0) += 1;
    }
    let objects: Vec<serde_json::Value> = entries
        .iter()
        .map(|entry| {
            serde_json::json!({
                "kind": kind_name(entry.kind),
                "index": entry.index,
                "template": entry.template,
                "tag": state.tag_of(entry),
                "position": entry.position,
                "facing": entry.facing,
            })
        })
        .collect();
    // The project's own quests, each with its entries.
    let project_quests: Vec<serde_json::Value> = {
        let jrl = journal(state);
        (studio_core::journal::tags(&jrl).iter())
            .filter(|tag| own_quest(state, tag))
            .filter_map(|tag| shown_quest(state, &jrl, tag))
            .map(|(tag, name, entries)| {
                let entries: Vec<serde_json::Value> = (entries.iter())
                    .map(|(number, text, closes)| {
                        serde_json::json!({
                            "number": number,
                            "text": text,
                            "closes_the_quest": closes,
                        })
                    })
                    .collect();
                serde_json::json!({"tag": tag, "name": name, "entries": entries})
            })
            .collect()
    };
    serde_json::json!({
            "project": project.name,
            "folder": project.folder,
            "game": project.game,
            "module": project.module,
            "area": project.area,
            "unsaved": state.unsaved(),
            "undo": state.editor.undo_depth(),
            "redo": state.editor.redo_depth(),
            "counts": counts,
            "objects": objects,
            "selected": state.editor.selected.map(|target| describe(state, target)),
            "props": (0..project.area_file.props.len()).map(|at| describe(state, Target::Prop(at))).collect::<Vec<_>>(),
            "boxes": (0..project.area_file.boxes.len()).map(|at| describe(state, Target::Box(at))).collect::<Vec<_>>(),
            "lighting": {
                "view": format!("{:?}", state.light_view),
                "play_lighting": state.play_lighting.unwrap_or("options"),
                "bake": state.bake.as_ref().map(|bake| bake.display().to_string()),
                "placed": (0..project.area_file.lights.len()).map(|at| describe(state, Target::Light(at))).collect::<Vec<_>>(),
                "lamps": (0..project.area_file.lamps.len()).map(|at| describe(state, Target::Lamp(at))).collect::<Vec<_>>(),
                "sun": describe(state, Target::Sun),
                "lamps_offered": state.lamp_library.found.len(),
                "fitted": state.editor.seen_lights.len(),
                "fitted_by_source": state.editor.seen_lights.iter().fold(BTreeMap::<String, usize>::new(), |mut counts, (_, source)| {
                    *counts.entry(source.clone()).or_insert(0) += 1;
                    counts
                }),
                "light_data": state.setup.light_data.as_ref().map(|folder| folder.display().to_string()),
            },
            "nav": state.nav_facts.as_ref().map(|nav| serde_json::json!({
                "faces": nav.faces,
                "islands": nav.islands,
                "portals": nav.portals,
                "from": nav.from,
                "apart": nav.apart,
                "entry_off": nav.entry_off,
                "by_links": nav.by_links,
                "links": nav.links.iter().map(|check| match check {
                    Ok(info) => match &info.speed_warning {
                        Some(warn) => format!("crossed (min {:.1} m/s; warning: {warn})", info.min_speed_mps),
                        None => "crossed".to_string(),
                    },
                    Err(why) => why.clone(),
                }).collect::<Vec<_>>(),
                "link_checks": nav.links.iter().map(|check| match check {
                    Ok(info) => serde_json::json!({
                        "ok": true,
                        "min_speed_mps": (info.min_speed_mps * 100.0).round() / 100.0,
                        "reverse_min_speed_mps": info.reverse_min_speed_mps.map(|s| (s * 100.0).round() / 100.0),
                        "warning": info.speed_warning,
                    }),
                    Err(why) => serde_json::json!({
                        "ok": false,
                        "error": why,
                    }),
                }).collect::<Vec<_>>(),
            })),
            "echo": {
                "overlay": state.show_echo,
                "rooms": state.room_echoes.iter().map(|(room, kind)| serde_json::json!({
                    "room": room,
                    "kind": kind,
                    "name": kjk_game::sound::room::name(*kind),
                })).collect::<Vec<_>>(),
            },
            "listener": crate::hearing::facts(state),
            "carry": {
                "overlay": state.show_carry,
                "faces": state.hearing.carried,
            },
            "prop_models": state.prop_models.iter().map(|(path, read)| match read {
                Ok(model) => serde_json::json!({
                    "model": path,
                    "meshes": model.ir.meshes.iter().map(|mesh| mesh.texture.clone()).collect::<Vec<_>>(),
                    "textures": model.textures.iter().map(|(name, texture)| {
                        let texels = texture.mips.first().map_or(&[][..], Vec::as_slice);
                        let mean = texels.as_chunks::<4>().0.iter().fold([0u64; 3], |sum, t| [sum[0] + u64::from(t[0]), sum[1] + u64::from(t[1]), sum[2] + u64::from(t[2])]);
                        let count = (texels.len() / 4).max(1) as u64;
                        serde_json::json!({"name": name, "size": [texture.width, texture.height], "mean": mean.map(|c| c / count)})
                    }).collect::<Vec<_>>(),
                }),
                Err(why) => serde_json::json!({"model": path, "error": why}),
            }).collect::<Vec<_>>(),
            "drawn_props": state.drawn.things.iter().filter(|(t, models)| matches!(t, Target::Prop(_)) && !models.is_empty()).count(),
            "collision_overlay": state.drawn.overlay.is_some(),
            "templates": { "placeables": state.setup.placeables.len(), "creatures": state.setup.creatures.len(), "ja_models": state.setup.models.len() },
            "messages": state.messages,
            "audit": state.audit,
            "redraws": state.redraws,
            "keys": crate::keys::facts(&state.keys.map),
            "timings": {
                "frame_ms": (state.timings.frame_ms * 10.0).round() / 10.0,
                "frame_worst_ms": (state.timings.frame_worst_ms * 10.0).round() / 10.0,
                "redraw_ms": state.timings.redraw_ms.round(),
            },
            "problems": crate::problems::texts(state),
            "conversations": project.conversations.keys().collect::<Vec<_>>(),
            "project_items": project.templates.iter()
                .filter(|(_, made)| made.restype == ResType::UTI)
                .map(|(name, made)| {
                    let (shown, text) = studio_core::items::shown(&made.gff);
                    serde_json::json!({
                        "name": name,
                        "copied_from": made.from,
                        "shown": shown,
                        "text": text,
                        "properties": properties_shown(state, &made.gff),
                    })
                })
                .collect::<Vec<_>>(),
            "project_journal": project.templates.contains_key(studio_core::journal::NAME),
            "project_quests": project_quests,
            "project_scripts": state.own_scripts(),
            "script_errors": state.script_errors,
            "sky_problems": crate::workspace::sky_problems(state).collect::<Vec<_>>(),
            "nav_links": project.area_file.links.iter().map(|link| serde_json::json!({
                "kind": format!("{:?}", link.kind),
                "from": link.from,
                "to": link.to,
            })).collect::<Vec<_>>(),
            "room_levels": project.levels,
            "other_areas": project.others.keys().collect::<Vec<_>>(),
            "levels_of_the_project": project.level_list(),
    })
}

/// The area's music and ambient sound that the editor plays (`listen`):
/// each one's field in the area's settings, its volume's field, and how
/// the editor names it.
pub(crate) const HEARD_SLOTS: [(&str, Option<&str>, &str); 5] = [
    ("MusicDay", None, "The music by day"),
    ("MusicNight", None, "The music by night"),
    ("MusicBattle", None, "The music in battle"),
    (
        "AmbientSndDay",
        Some("AmbientSndDayVol"),
        "The ambient sound by day",
    ),
    (
        "AmbientSndNight",
        Some("AmbientSndNitVol"),
        "The ambient sound by night",
    ),
];

/// Plays the area's music or ambient sound of the field `label`
/// (`HEARD_SLOTS`) at the area's volume.
pub(crate) fn listen_area(state: &mut EditorState, label: &str) -> Result<(), String> {
    use kjk_game::ambience::Hear;
    let (_, volume, shown) = (HEARD_SLOTS.iter())
        .find(|(field, ..)| *field == label)
        .ok_or_else(|| format!("{label} is not the area's music or ambient sound"))?;
    let git = &state.editor.project.git;
    let row = studio_core::settings::property(git, label);
    let row =
        u16::try_from(row).map_err(|_| format!("{shown} is row {row}, which no table has"))?;
    let heard = match volume {
        None => Hear::Music(row),
        Some(volume) => Hear::Ambient(
            row,
            studio_core::settings::property(git, volume).min(127) as u8,
        ),
    };
    listen(state, label.to_string(), shown, (&heard, None))
}

/// What the editor calls the sound object template `resref` while it plays
/// (`crate::listen::Listening::is`).
pub(crate) fn listen_key(resref: &str) -> String {
    format!("sound {}", resref.to_ascii_lowercase())
}

/// Plays the sound object template `resref` (the project's copy, else this
/// level's, else another level's) as it sounds next to the player.
pub(crate) fn listen_template(state: &mut EditorState, resref: &str) -> Result<(), String> {
    let (gff, from) = match state.template_gff(resref, ResType::UTS) {
        Some(gff) => (gff, None),
        None => match crate::elsewhere::read(state, resref, ResType::UTS) {
            Some((gff, module)) => (gff, Some(module)),
            None => {
                state.listening.stop();
                return Err(format!("The sound template {resref} does not read"));
            }
        },
    };
    let emitter = asset_odyssey::sound::Emitter::read(&gff.root);
    let shown = match from {
        Some(module) => format!("The sound {resref} of the level {module}"),
        None => format!("The sound {resref}"),
    };
    // The selected object is heard in its room.
    let stands = match state.editor.selected {
        Some(Target::Object(Kind::Sound, index)) => (state.editor.entry(Kind::Sound, index))
            .filter(|entry| entry.template.eq_ignore_ascii_case(resref))
            .map(|entry| (index, entry.position)),
        _ => None,
    };
    let heard = kjk_game::ambience::Hear::Object(emitter);
    listen(state, listen_key(resref), &shown, (&heard, stands))
}

pub(super) fn listen(
    state: &mut EditorState,
    what: String,
    shown: &str,
    heard: (&kjk_game::ambience::Hear, Option<(usize, [f32; 3])>),
) -> Result<(), String> {
    let not_read = state
        .listening
        .play((what, shown), heard, &state.setup.resolver)
        .map_err(|why| format!("{shown} {why}"))?;
    state.hearing.here = false;
    let files = state.listening.file().unwrap_or("").to_string();
    state.say(format!("Playing {}: {files}", shown.to_lowercase()));
    if !not_read.is_empty() {
        state.say(format!("These files do not read: {}", not_read.join(", ")));
    }
    Ok(())
}

/// `edit listen ...`: plays the area's music or ambient sound, or a sound
/// object, for the user to hear, or stops it.
pub(super) fn listen_command(state: &mut EditorState, words: &[&str]) -> Result<(), String> {
    match words {
        ["stop"] => {
            state.listening.stop();
            state.say("Stopped playing");
            Ok(())
        }
        ["music", when] => listen_area(
            state,
            match *when {
                "day" => "MusicDay",
                "night" => "MusicNight",
                "battle" => "MusicBattle",
                _ => return Err("listen music takes day, night or battle".into()),
            },
        ),
        ["ambience", when] => listen_area(
            state,
            match *when {
                "day" => "AmbientSndDay",
                "night" => "AmbientSndNight",
                _ => return Err("listen ambience takes day or night".into()),
            },
        ),
        ["sound", resref] => listen_template(state, resref),
        [] | ["selected"] => {
            let Target::Object(Kind::Sound, index) = selected(state)? else {
                return Err("select a sound object first".into());
            };
            let entry = state
                .editor
                .entry(Kind::Sound, index)
                .ok_or("the selected sound object is gone")?;
            listen_template(state, &entry.template)
        }
        ["status"] => {
            let said = match (state.listening.shown(), state.listening.file()) {
                (Some(what), Some(file)) => format!("Playing {}: {file}", what.to_lowercase()),
                (Some(what), None) => {
                    format!("Playing {} (between clips)", what.to_lowercase())
                }
                _ => "Nothing is playing".to_string(),
            };
            state.say(said.clone());
            state.answer = Some(said);
            Ok(())
        }
        _ => Err(
            "listen takes music day|night|battle, ambience day|night, sound TEMPLATE, selected, status or stop"
                .into(),
        ),
    }
}
