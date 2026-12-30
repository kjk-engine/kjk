//! The crate's probes (`kjk sim probes`).

use super::*;
use crate::story::StoryCharacter;
use sim::probe::check;

mod flags;
mod objects;
mod schema_2;

/// A refusal case: its name, the refusal expected, the change made.
type Case<'a> = (
    &'static str,
    Option<&'a str>,
    &'a dyn Fn(&mut sim::Snapshot),
);

/// The proving ground with Carth standing by the entry: a creature named
/// as a guest's companion is.
fn with_carth() -> Result<sim::Level, String> {
    let ground = sim::determinism::proving_ground();
    let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
    let carth = sim::module::ObjectData {
        name: "Carth".into(),
        ..sim::module::ObjectData::unknown("carth", data.entry.position, 0.0)
    };
    data.placements.push(sim::module::Placement::Own(carth));
    Ok(ground.with_module(data))
}

/// `refusal` on a quiet moment and on each thing that refuses a save, made
/// on the proving ground with Carth (`with_carth`; `kjk sim probes`, group
/// "save refusals").
pub fn refusal_probes() -> Vec<(&'static str, Result<String, String>)> {
    let made = with_carth().and_then(|level| {
        let mut world = sim::SimWorld::new(sim::WorldConfig::one_seat(), level.clone())
            .map_err(|why| why.to_string())?;
        Ok((world.snapshot(), level))
    });
    let (quiet, level) = match made {
        Ok(made) => made,
        Err(why) => return vec![("refusal_world", Err(why))],
    };
    let seat = sim::Seat(0);
    let with = |change: &dyn Fn(&mut sim::Snapshot)| {
        let mut snapshot = quiet.clone();
        change(&mut snapshot);
        refusal(&snapshot, seat, &level)
    };
    // A match `player` plays (`sim::pazaak::Match::player`).
    let table = |player: u32| {
        let deck = [sim::pazaak::Card::of(7).expect("+1"); sim::pazaak::SIDE_DECK];
        let new = sim::pazaak::Match::new(deck, Vec::new(), (0, 0), false, (String::new(), 0));
        sim::pazaak::Match { player, ..new }
    };
    // A player's own conversation `listener` stands in.
    let talk = |listener: u32| {
        let mut own = sim::probe::conversation();
        own.listener.0 = listener;
        own.joined.clear();
        own.party = false;
        own
    };
    let own = quiet.body(seat).map_or(0, |body| body.id.0);
    let objects = sim::Instances::in_snapshot(&level, &quiet);
    let carth = quiet
        .entities
        .iter()
        .find(|entity| {
            objects
                .of_entity(entity)
                .is_some_and(|facts| facts.name == "Carth")
        })
        .map_or(0, |entity| entity.id.0);
    // Carth driven by a second seat, as a guest's companion is.
    let guest = |s: &mut sim::Snapshot, carth: u32| {
        s.seats_held = 2;
        let fighter = s
            .entities
            .iter_mut()
            .find(|e| e.id.0 == carth)
            .and_then(|e| e.fighter.as_mut());
        if let Some(fighter) = fighter {
            fighter.mind.driver = Some(sim::Seat(1));
        }
    };
    let cases: [Case<'_>; 14] = [
        ("refusal_quiet", None, &|_| {}),
        (
            "refusal_in_combat",
            Some("You cannot save during combat."),
            &|s| s.in_combat = true,
        ),
        ("refusal_combat_timer_alone", None, &|s| {
            let now = s.time_ms;
            for fighter in s.entities.iter_mut().filter_map(|e| e.fighter.as_mut()) {
                fighter.combat_until = now + 1000;
            }
        }),
        (
            "refusal_break",
            Some("You cannot save during a break."),
            &|s| s.paused_by = Some(sim::Seat(1)),
        ),
        (
            "refusal_ready_check",
            Some("You cannot save while the party waits at an exit."),
            &|s| {
                s.ready = Some(sim::ReadyCheck {
                    module: "probe_b".into(),
                    tag: "exit".into(),
                    via: sim::SimId(0),
                    asked_by: sim::Seat(0),
                    ready: 1,
                    since_ms: s.time_ms,
                })
            },
        ),
        (
            "refusal_minigame",
            Some("You cannot save during a minigame."),
            &|s| {
                let rules = sim::minigame::Rules::bare(sim::minigame::Kind::Turret);
                s.minigame = Some(sim::minigame::Course::new(&rules));
            },
        ),
        (
            "refusal_pazaak",
            Some("You cannot save during a minigame."),
            &|s| s.pazaak = vec![table(own)],
        ),
        // Another player's match or conversation (R11): anyone's refuses,
        // in its body's name; one with no name as the saving seat's own.
        (
            "refusal_pazaak_other",
            Some("Carth is playing pazaak."),
            &|s| s.pazaak = vec![table(carth)],
        ),
        (
            "refusal_pazaak_unnamed",
            Some("You cannot save during a minigame."),
            &|s| s.pazaak = vec![table(own + 1000)],
        ),
        (
            "refusal_talk_own",
            Some("You cannot save during a conversation."),
            &|s| s.talk.conversations = vec![talk(own)],
        ),
        (
            "save_refusal_names",
            Some("Carth is in a conversation."),
            &|s| {
                guest(s, carth);
                s.talk.conversations = vec![talk(carth)];
            },
        ),
        // Two others talking, Carth no seat's: in KOTOR's words.
        (
            "refusal_talk_npcs",
            Some("You cannot save during a conversation."),
            &|s| s.talk.conversations = vec![talk(carth)],
        ),
        (
            "refusal_talk_party",
            Some("You cannot save during a conversation."),
            &|s| {
                s.talk.conversations = vec![sim::script::dialogue::Conversation {
                    party: true,
                    ..talk(carth)
                }]
            },
        ),
        (
            "refusal_down",
            Some("You cannot save while you are down."),
            &|s| {
                if let Some(fighter) = s
                    .entities
                    .iter_mut()
                    .find(|e| e.kind == sim::Kind::Avatar(sim::PcSlot(0)))
                    .and_then(|e| e.fighter.as_mut())
                {
                    fighter.life = sim::combat::fighter::Life::Dead;
                }
            },
        ),
    ];
    let rules = sim::arena::Rules {
        respawn: [0.0; 3],
        yaw: 0.0,
        pit: -100.0,
        respawn_ms: 3000,
        terminal: None,
    };
    let arena = refusal(&quiet, seat, &level.clone().with_arena(rules));
    let arena_check = (
        "refusal_arena",
        if arena.as_deref() == Some(ARENA) {
            Ok(format!("{arena:?}"))
        } else {
            Err(format!("{arena:?}"))
        },
    );
    cases
        .into_iter()
        .map(|(name, expect, change)| {
            let got = with(change);
            let detail = format!("{got:?}");
            (
                name,
                if got.as_deref() == expect {
                    Ok(detail)
                } else {
                    Err(detail)
                },
            )
        })
        .chain([arena_check])
        .collect()
}

/// The story record (`story`, group "save story"):
/// - the kitchen sink's story has its party, journal, globals, galaxy and
///   the modules it visited by name;
/// - a module with a roster keeps it, and its destroyed objects, moved
///   doors and locals by origin key, one without keeps its spawns alone;
/// - of two doors alike and two creatures alike, the second's facts go to
///   the second after a placement is inserted before them, here and in a
///   module left entered again;
/// - the JSON round trip is equal, and a JSON without most fields reads;
/// - a slot write puts `story.json` in the folder and `story` in the
///   meta's formats; a slot without one, or with one that does not read,
///   has no story, and an older meta's formats read;
/// - an item the module lacks is restored from the lookup, else lost;
/// - a story restored and written again is the story (spec 4c), but for
///   its build, its time and the place within the 2 m snap, and for what
///   each case names as lost, each with why;
/// - where the loading screens' hints stand is kept in the story and
///   restored with it;
/// - a story without hints starts each at its first row;
/// - a new game starts every hint at its first row with no module visited;
/// - the hint rows go down their columns and start over at a blank cell,
///   and KOTOR 2's planets keep their own rows;
/// - what story schema 2 added is kept, restored and read from a story of
///   schema 1 (`schema_2`);
/// - the flags scripts set on creatures and characters are kept, restored
///   where kjk keeps each one, and read as none from a story without them
///   (`flags`);
/// - a story of a multi-PC save restored for a player alone holds one seat
///   and parks the guests' characters.
pub fn story_probes() -> sim::probe::Checks {
    let (level, save) = sim::fixtures::kitchen_sink();
    let story = Story::of(&save, &level);
    let root = std::env::temp_dir().join(format!("kjk-save-story-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let mut checks = vec![
        ("story_of_sink", of_sink(&story)),
        ("story_roster_module", roster_module(&level, &save)),
        ("story_companions_items", companions_items(&level, &save)),
        ("story_json_round_trip", json_round_trip(&story)),
        ("story_reads_few_fields", reads_few_fields()),
        ("story_written_with_slot", slot_write(&root, &story)),
        ("story_missing_is_none", missing_is_none(&root)),
        ("formats_without_story_read", old_formats()),
        ("story_restores_sink", restores_sink(&level, &save)),
        ("story_restores_guest_parked", restores_guest_parked()),
        ("story_guests_checked", story_guests_checked()),
        (
            "story_restores_roster_module",
            restores_roster_module(&level, &save),
        ),
        (
            "story_restores_left_and_here",
            restores_left_and_here(&save),
        ),
        (
            "story_companion_left_keeps_items",
            companion_left(&level, &save),
        ),
        (
            "story_restores_items_elsewhere",
            restores_items_elsewhere(&level, &save),
        ),
        (
            "story_restores_own_items",
            restores_own_items(&level, &save),
        ),
        ("story_item_carries_every_field", item_carries_every_field()),
        (
            "story_restores_item_fields",
            restores_item_fields(&level, &save),
        ),
        ("story_keeps_hints", keeps_hints(&level, &save)),
        (
            "story_without_hints_reads",
            reads_without_hints(&level, &save),
        ),
        ("new_game_has_no_hints_or_visits", new_game()),
        ("hint_rows_follow_the_original", hint_rows()),
        ("story_restores_twins_left", restores_twins_left(&save)),
        ("story_restores_twins_here", restores_twins_here(&save)),
        (
            "story_scales_creatures_by_pc_level",
            scales_creatures_by_pc_level(),
        ),
        ("story_seeds_missing_pc_globals", seeds_missing_pc_globals()),
    ];
    checks.extend(schema_2::checks());
    checks.extend(objects::checks());
    checks.extend(flags::checks());
    let _ = std::fs::remove_dir_all(&root);
    checks
}

fn of_sink(story: &Story) -> Result<String, String> {
    // Each name the sink's save holds, and what the story has of it.
    let named = [
        ("schema", story.schema == STORY_SCHEMA),
        (
            "number",
            story.globals.numbers.get("K_FIXTURE_NUMBER") == Some(&7),
        ),
        (
            "boolean",
            story.globals.booleans.get("K_FIXTURE_BOOLEAN") == Some(&true),
        ),
        (
            "string",
            story
                .globals
                .strings
                .get("K_FIXTURE_STRING")
                .map(String::as_str)
                == Some("kept"),
        ),
        (
            "place",
            story.globals.places.get("K_FIXTURE_PLACE") == Some(&([1.0, 2.0, 0.0], 90.0)),
        ),
        (
            "journal",
            story.journal == [("k_fixture_quest".to_string(), 20)],
        ),
        (
            "companion",
            story
                .party
                .iter()
                .any(|c| c.npc == Some(0) && c.template == "p_fixture"),
        ),
        ("player", story.party.iter().any(|c| c.seat == Some(0))),
        ("gold", story.gold == 250),
        ("components", (story.components, story.chemicals) == (4, 6)),
        (
            "galaxy",
            story.galaxy.available == [1, 2] && story.galaxy.selected == Some(1),
        ),
        (
            "unescapable",
            story.unescapable == [sim::determinism::GROUND],
        ),
        (
            "transit",
            story.transit.get(sim::determinism::GROUND) == Some(&true),
        ),
        (
            "left module",
            story
                .visited
                .get("proving_ground_left")
                .is_some_and(|m| m.spawns_ran),
        ),
        ("leader module", !story.place.module.is_empty()),
    ];
    let missing: Vec<&str> = named
        .iter()
        .filter(|(_, ok)| !ok)
        .map(|(name, _)| *name)
        .collect();
    check(missing.is_empty(), format!("missing: {missing:?}"))
}

/// The sink with a roster of a door, a placeable and a creature, and
/// objects of them in play: the door open and locked, the placeable
/// destroyed, the creature gone, a local on the door.
fn roster_save(save: &sim::Save) -> Result<sim::Save, String> {
    use sim::module::ObjectKind;
    let mut save = save.clone();
    let Some(proto) = save.snapshot.entities.first().copied() else {
        return Err("the sink has no entity".into());
    };
    save.snapshot.roster = Some(std::sync::Arc::new(vec![
        origin(ObjectKind::Door, "door_a"),
        origin(ObjectKind::Placeable, "plc_b"),
        origin(ObjectKind::Creature, "cre_c"),
        origin(ObjectKind::Creature, "cre_d"),
    ]));
    let made = |id, kind, number, state| sim::EntityState {
        id: sim::SimId(id),
        kind: sim::Kind::Object(kind, number),
        object: Some(state),
        ..proto
    };
    // A body lying dead (cre_d) is destroyed too.
    let mut dead = made(9_003, ObjectKind::Creature, 3, sim::ObjectState::default());
    let mut fighter = sim::combat::fighter::Fighter::fresh(10, 0);
    fighter.life = sim::combat::fighter::Life::Dead;
    dead.fighter = Some(fighter);
    let open_locked = sim::ObjectState {
        state: 1,
        lock: sim::lock::LOCKED,
        ..sim::ObjectState::default()
    };
    save.snapshot.entities.extend([
        made(9_001, ObjectKind::Door, 0, open_locked),
        made(9_002, ObjectKind::Placeable, 1, sim::ObjectState::GONE),
        dead,
    ]);
    save.script
        .locals
        .insert((sim::LocalOwnerKey::Entity(9_001), 1, 5), 7);
    Ok(save)
}

/// A hand-made roster's placement of `kind` and `template`, its tag the
/// template.
fn origin(kind: sim::module::ObjectKind, template: &str) -> sim::reconcile::Origin {
    sim::reconcile::Origin {
        kind,
        template: template.into(),
        tag: template.into(),
    }
}

fn roster_module(level: &sim::Level, save: &sim::Save) -> Result<String, String> {
    use sim::module::ObjectKind;
    let save = roster_save(save)?;
    let module = save
        .snapshot
        .place
        .as_ref()
        .map(|place| place.module.to_ascii_lowercase());
    let story = Story::of(&save, level);
    let key = |index, kind, template| story::OriginKey::of(index, &origin(kind, template));
    let door = key(0, ObjectKind::Door, "door_a");
    let kept = module.and_then(|module| story.visited.get(&module));
    let ok = kept.is_some_and(|kept| {
        kept.doors == [(door.clone(), 1, sim::lock::LOCKED)]
            && kept.destroyed
                == [
                    key(1, ObjectKind::Placeable, "plc_b"),
                    key(2, ObjectKind::Creature, "cre_c"),
                    key(3, ObjectKind::Creature, "cre_d"),
                ]
            && kept.locals == [(door.clone(), 1, 5, 7)]
    });
    check(ok, format!("{kept:?}"))
}

fn json_round_trip(story: &Story) -> Result<String, String> {
    let text = serde_json::to_string_pretty(story).map_err(|error| error.to_string())?;
    let back: Story = serde_json::from_str(&text).map_err(|error| error.to_string())?;
    check(back == *story, format!("{} bytes", text.len()))
}

fn reads_few_fields() -> Result<String, String> {
    let text = r#"{"schema":9,"future":{"a":1},"globals":{"numbers":{"N":2}},"party":[{"npc":3}]}"#;
    let story: Story = serde_json::from_str(text).map_err(|error| error.to_string())?;
    check(
        story.schema == 9
            && story.globals.numbers.get("N") == Some(&2)
            && story.party.len() == 1
            && story.visited.is_empty(),
        format!("{story:?}"),
    )
}

fn slot_write(root: &Path, story: &Story) -> Result<String, String> {
    let meta = Meta {
        build: Some("ab12cd34ef".into()),
        saved: 77,
        formats: Some(Formats {
            story: STORY_SCHEMA,
            ..Formats::default()
        }),
        ..Meta::default()
    };
    let id = write_encoded(root, Some("0001"), b"world", &meta, Some(story))?;
    let read = read_story(root, &id);
    let formats = read_meta(&root.join(&id))?
        .formats
        .map(|formats| formats.story);
    let stamped = Story {
        build: "ab12cd34ef".into(),
        saved: 77,
        ..story.clone()
    };
    check(
        root.join(&id).join(STORY).exists()
            && read.as_ref() == Some(&stamped)
            && formats == Some(STORY_SCHEMA),
        format!("{:?}", read.map(|story| (story.build, story.saved))),
    )
}

fn missing_is_none(root: &Path) -> Result<String, String> {
    let meta = Meta::default();
    write_encoded(root, Some("0002"), b"world", &meta, None)?;
    write_encoded(root, Some("0003"), b"world", &meta, Some(&Story::default()))?;
    std::fs::write(root.join("0003").join(STORY), "not json").map_err(|error| error.to_string())?;
    let found = ["0002", "0003", "0004", "../0001"].map(|id| read_story(root, id).is_some());
    check(found == [false; 4], format!("{found:?}"))
}

fn old_formats() -> Result<String, String> {
    let text = r#"{"name":"old","module":"m","area":"a","saved":1,"seats":1,"formats":{"save":59,"snapshot":72}}"#;
    let (meta, _) = parse_meta(text)?;
    check(
        meta.formats
            == Some(Formats {
                save: 59,
                snapshot: 72,
                story: 0,
            }),
        format!("{:?}", meta.formats),
    )
}

/// The sink with a player's equipped and carried items, an away companion
/// (`Kept`, no creature) holding gear, a career and XP under its old
/// creature's id, and a companion leading: each is in the story by name.
fn companions_items(level: &sim::Level, save: &sim::Save) -> Result<String, String> {
    use sim::inventory::Item;
    use sim::script::party::Kept;
    let mut save = save.clone();
    let Some(player) = save
        .snapshot
        .entities
        .iter()
        .find(|entity| matches!(entity.kind, sim::Kind::Avatar(_)))
        .map(|entity| entity.id.0)
    else {
        return Err("the sink has no player".into());
    };
    let item = |template: &str, holder, slot| Item {
        template: template.into(),
        holder,
        slot,
        stack: 1,
        charges: 0,
        droppable: true,
        plot: false,
        identified: true,
        infinite: false,
        non_equippable: false,
        upgrades: 0,
        fitted: Vec::new(),
    };
    let away = 777;
    let mut sheet = sim::combat::sheet::Sheet::commoner();
    sheet.feats.insert(5);
    for (id, item) in [
        (9_101, item("w_blade", player, Some(4))),
        (9_102, item("g_i_medpac", player, None)),
        (9_103, item("w_pistol", away, Some(4))),
        (9_104, item("g_i_belt", away, None)),
    ] {
        save.script.items.insert(id, item);
    }
    save.script.careers.insert(away, vec![(0, 3)]);
    save.script.xp.insert(away, 450);
    let companion = save.script.party.available.get_mut(&0);
    let Some(companion) = companion else {
        return Err("the sink has no companion".into());
    };
    companion.kept = Some(Kept {
        from: away,
        sheet,
        hp: 100,
        fp: 50,
        worn: None,
        look: sim::combat::Look::default(),
    });
    save.script.party.leader = Some(0);
    let story = Story::of(&save, level);
    let held = |who: &str| -> Vec<(&str, Option<u8>)> {
        story.items.get(who).map_or_else(Vec::new, |items| {
            items
                .iter()
                .map(|i| (i.template.as_str(), i.slot))
                .collect()
        })
    };
    let companion = story.party.iter().find(|c| c.npc == Some(0));
    let named = [
        (
            "player's items",
            held("player0") == [("w_blade", Some(4)), ("g_i_medpac", None)],
        ),
        (
            "away companion's items",
            held("npc0") == [("w_pistol", Some(4)), ("g_i_belt", None)],
        ),
        (
            "away companion's career, xp and feats",
            companion.is_some_and(|c| c.classes == [(0, 3)] && c.xp == 450 && c.feats == [5]),
        ),
        ("leader", story.leader == "npc0"),
    ];
    let missing: Vec<&str> = named
        .iter()
        .filter(|(_, ok)| !ok)
        .map(|(name, _)| *name)
        .collect();
    check(missing.is_empty(), format!("missing: {missing:?}"))
}

/// `world`, of `level`, as a save of it has it.
fn saved(world: &mut sim::SimWorld, level: &sim::Level) -> sim::Save {
    sim::Save {
        hz: sim::TICK_HZ,
        level: level.id(),
        snapshot: world.snapshot(),
        script: world.script_state().clone(),
        stances: world.stance_ids(),
        power_labels: world.power_labels(),
        feat_labels: world.feat_labels(),
        mods: world.saved_mods(),
    }
}

/// What a round trip leaves out of the comparison: what it is, why it
/// cannot come back, and the change that blanks it in both stories.
type Exclusion = (&'static str, &'static str, fn(&mut Story));

/// `story` restored in `level` for one seat and written again
/// (`Story::of`): equal to it but for `build`, `saved`, the place within
/// the 2 m snap and `excluded`, and what the restore said it lost holds
/// each of `lost` (a line's words).
fn round_trip(
    story: &Story,
    level: &sim::Level,
    excluded: &[Exclusion],
    lost: &[&str],
) -> Result<String, String> {
    let (mut world, said) = story.restore(level, 1, &|_| None)?;
    let (mut before, mut after) = (story.clone(), Story::of(&saved(&mut world, level), level));
    for (_, _, blank) in excluded {
        blank(&mut before);
        blank(&mut after);
    }
    let (differ, off) = before.compare(&after);
    let unsaid: Vec<&&str> = lost
        .iter()
        .filter(|words| !said.iter().any(|line| line.contains(**words)))
        .collect();
    let named: Vec<&str> = excluded.iter().map(|(what, _, _)| *what).collect();
    // The modules kept otherwise, as written before and after, to show
    // where a difference in "visited" is.
    let mut modules = Vec::new();
    if differ.contains(&"visited") {
        let names: std::collections::BTreeSet<&String> =
            before.visited.keys().chain(after.visited.keys()).collect();
        let both = names
            .into_iter()
            .map(|name| (name, before.visited.get(name), after.visited.get(name)));
        modules.extend(both.filter(|(_, was, is)| was != is));
    }
    check(
        differ.is_empty() && off <= story::PLACE_SLACK_M && unsaid.is_empty(),
        format!(
            "differ {differ:?}, place {off:.2} m off, lost {said:?}, unsaid {unsaid:?}, excluded {named:?}, modules apart {modules:?}"
        ),
    )
}

/// The story of a multi-PC save on the proving ground: a guest's character
/// in slot 1, played from seat 2, of player 21, its second class still to
/// pick.
fn guest_story() -> Result<(Story, sim::Level), String> {
    let level = sim::determinism::proving_ground();
    let config = sim::WorldConfig {
        seats: 4,
        guests: sim::Guests::PartyPcs,
        ..sim::WorldConfig::one_seat()
    };
    let mut world = sim::SimWorld::new(config, level.clone()).map_err(|why| why.to_string())?;
    let mut snapshot = world.snapshot();
    let mut guest = snapshot
        .avatar(sim::PcSlot(0))
        .cloned()
        .ok_or("no protagonist")?;
    guest.id = snapshot.take_id().ok_or("no id is left")?;
    guest.kind = sim::Kind::Avatar(sim::PcSlot(1));
    snapshot.entities.push(guest);
    snapshot.pc_roster.push(sim::PcEntry {
        slot: 1,
        player: sim::PlayerId(21),
        name: "guest".into(),
        seat: Some(sim::Seat(2)),
        doing: sim::PcDoing::Played,
        hidden: false,
        pending_tier: 1,
    });
    let save = sim::Save {
        hz: sim::TICK_HZ,
        level: level.id(),
        snapshot,
        script: world.script_state().clone(),
        stances: world.stance_ids(),
        power_labels: Vec::new(),
        feat_labels: Vec::new(),
        mods: Vec::new(),
    };
    Ok((Story::of(&save, &level), level))
}

/// A story of a multi-PC save restored for a player alone: the guest's
/// character holds no seat (`Story::seats`), so the world holds one, and it
/// comes back parked, bound to no seat, still its player's, its second
/// class still to pick.
fn restores_guest_parked() -> Result<String, String> {
    let (story, level) = guest_story()?;
    let seats = story.seats();
    let (mut restored, _) = story.restore(&level, 1, &|_| None)?;
    let after = restored.snapshot();
    let entry = after.pc_entry(1).cloned();
    let parked = entry.as_ref().is_some_and(|entry| {
        entry.doing == sim::PcDoing::Parked
            && entry.seat.is_none()
            && entry.player == sim::PlayerId(21)
            && entry.pending_tier == 1
    });
    let away = after
        .avatar(sim::PcSlot(1))
        .is_some_and(|body| after.away(body));
    check(
        seats == 1 && after.seats_held == 1 && after.multi_pc && parked && away,
        format!(
            "story seats {seats}, held {}, multi-PC {}, entry {entry:?}, out of the area {away}",
            after.seats_held, after.multi_pc
        ),
    )
}

/// A story's guests' characters and its multi-PC flag as a restore reads
/// them. A guest's character outside slots 1 to 3, two in one slot, and
/// two of one player are refused with an error. The flag is the story's
/// own: a multi-PC story whose only guest's character is gone stays
/// multi-PC, and a story of companions alone does not become one. A story
/// written before the flag and `co_pc` were kept, whose guest's character
/// has an owner's name, is read as multi-PC with that character parked.
fn story_guests_checked() -> Result<String, String> {
    let (story, level) = guest_story()?;
    let guest = |story: &Story| {
        (story.party.iter())
            .position(StoryCharacter::is_co_pc)
            .ok_or("no guest's character in the story")
    };
    type Spoil = fn(&mut Story, usize);
    let refused: [(&str, Spoil); 4] = [
        ("slot 0", |story, at| story.party[at].seat = Some(0)),
        ("slot 4", |story, at| story.party[at].seat = Some(4)),
        ("two in one slot", |story, at| {
            let twin = story.party[at].clone();
            story.party.push(StoryCharacter { player: 22, ..twin });
        }),
        ("two of one player", |story, at| {
            let twin = story.party[at].clone();
            story.party.push(StoryCharacter {
                seat: Some(2),
                ..twin
            });
        }),
    ];
    let mut lines = Vec::new();
    let mut ok = true;
    for (name, spoil) in refused {
        let mut bad = story.clone();
        spoil(&mut bad, guest(&story)?);
        let error = bad.restore(&level, 1, &|_| None).err();
        ok &= error.is_some();
        lines.push(format!("{name}: refused {error:?}"));
    }
    type Flagged = (&'static str, fn(&mut Story, usize), bool);
    let flags: [Flagged; 3] = [
        (
            "its guest gone",
            |story, at| {
                story.party.remove(at);
            },
            true,
        ),
        (
            "of companions alone",
            |story, at| {
                story.party.remove(at);
                story.multi_pc = Some(false);
            },
            false,
        ),
        (
            "written before the flag",
            |story, at| {
                let character = &mut story.party[at];
                character.co_pc = false;
                character.owner = std::mem::take(&mut character.player_name);
                character.player = 0;
                story.multi_pc = None;
            },
            true,
        ),
    ];
    for (name, change, want) in flags {
        let mut changed = story.clone();
        change(&mut changed, guest(&story)?);
        let (mut restored, _) = changed.restore(&level, 1, &|_| None)?;
        let after = restored.snapshot();
        let fine = after.multi_pc == want
            && (!want
                || after
                    .pc_roster
                    .iter()
                    .all(|e| e.doing == sim::PcDoing::Parked));
        ok &= fine;
        lines.push(format!("{name}: multi-PC {} {fine}", after.multi_pc));
    }
    check(ok, lines.join("; "))
}

fn restores_sink(level: &sim::Level, save: &sim::Save) -> Result<String, String> {
    round_trip(&Story::of(save, level), level, &[], &[])
}

fn restores_roster_module(level: &sim::Level, save: &sim::Save) -> Result<String, String> {
    let story = Story::of(&roster_save(save)?, level);
    let excluded: [Exclusion; 1] = [(
        "the module here's facts",
        "its roster is made by hand: none of its placements are the proving ground's, so the restore finds none of them",
        |story| {
            let here = story.place.module.to_ascii_lowercase();
            if let Some(kept) = story.visited.get_mut(&here) {
                (kept.roster, kept.destroyed, kept.doors, kept.locals) = Default::default();
            }
        },
    )];
    round_trip(&story, level, &excluded, &["no such placement here"])
}

/// A companion's creature in play, not a member and not kept, is listed in
/// the story by what it holds beyond her template's own goods: one that
/// never joined (a spawned creature holding only her template's belt) is
/// not; one dismissed carrying a non-template item (the player's) is.
fn companion_left(level: &sim::Level, save: &sim::Save) -> Result<String, String> {
    use sim::inventory::{Catalog, Held, Item, ItemFacts};
    use sim::module::ObjectData;
    let mut save = save.clone();
    let template = "p_fixture";
    let mut facts = ObjectData::unknown(template, [0.0; 3], 0.0);
    facts.inventory = vec![Held {
        template: "g_i_belt".into(),
        stack: 1,
        slot: None,
        droppable: true,
        infinite: false,
    }];
    let library = sim::probe::library_of([facts], Catalog::new([ItemFacts::plain("g_i_belt")]));
    let level = level.clone().with_scripts(library);
    let Some(player) = save
        .snapshot
        .entities
        .iter()
        .find(|entity| matches!(entity.kind, sim::Kind::Avatar(_)) && entity.sheet.is_some())
        .cloned()
    else {
        return Err("the sink has no player with a sheet".into());
    };
    // Her creature in play: a creature of the player's make, under her id.
    let id = 9_400;
    let mut body = player;
    (body.id, body.kind) = (
        sim::SimId(id),
        sim::Kind::Object(sim::module::ObjectKind::Creature, 0),
    );
    save.snapshot.entities.push(body);
    let item = |template: &str| Item {
        template: template.into(),
        holder: id,
        slot: None,
        stack: 1,
        charges: 0,
        droppable: true,
        plot: false,
        identified: true,
        infinite: false,
        non_equippable: false,
        upgrades: 0,
        fitted: Vec::new(),
    };
    save.script.items.insert(9_301, item("g_i_belt"));
    let party = &mut save.script.party;
    party.members.retain(|member| *member != 0);
    let Some(companion) = party.available.get_mut(&0) else {
        return Err("the sink has no companion".into());
    };
    (companion.kept, companion.object, companion.template) = (None, Some(id), template.into());
    let never_joined = Story::of(&save, &level).items.contains_key("npc0");
    save.script.items.insert(9_302, item("g_i_medpac"));
    let dismissed = Story::of(&save, &level).items.contains_key("npc0");
    check(
        !never_joined && dismissed,
        format!(
            "holding her template's goods only: listed {never_joined}; carrying another's: listed {dismissed}"
        ),
    )
}

/// An item the module's catalog lacks, in the party's pool: restored when
/// the lookup has it, a line of what was lost when it has none.
fn restores_items_elsewhere(level: &sim::Level, save: &sim::Save) -> Result<String, String> {
    const ITEM: &str = "fixture_elsewhere";
    let mut story = Story::of(save, level);
    story
        .items
        .entry("party".into())
        .or_default()
        .push(story::StoryItem {
            template: ITEM.into(),
            stack: 1,
            ..story::StoryItem::default()
        });
    let outcome = |lookup: story::ItemLookup| -> Result<(bool, bool), String> {
        let (world, said) = story.restore(level, 1, lookup)?;
        let held = world
            .script_state()
            .items
            .held_by(sim::inventory::PARTY)
            .any(|(_, item)| item.template == ITEM);
        Ok((held, said.iter().any(|line| line.contains(ITEM))))
    };
    let found = outcome(&|template| {
        (template == ITEM).then(|| sim::inventory::ItemFacts::plain(template))
    })?;
    let none = outcome(&|_| None)?;
    check(
        found == (true, false) && none == (false, true),
        format!("(held, said lost) with the lookup {found:?}, without {none:?}"),
    )
}

/// An item with every field set to something other than a default comes
/// back from its story entry as it was, on an item made from its template,
/// but for the holder, which the story leaves out on purpose. A field
/// `Item` gains and the story misses shows here.
fn item_carries_every_field() -> Result<String, String> {
    use sim::inventory::Item;
    let item = Item {
        template: "fixture_all".into(),
        holder: 7,
        slot: Some(4),
        stack: 3,
        charges: 6,
        droppable: false,
        plot: true,
        identified: false,
        infinite: true,
        non_equippable: true,
        upgrades: 5,
        fitted: vec!["fixture_part".into()],
    };
    let mut made = Item {
        template: "fixture_all".into(),
        holder: 9,
        slot: None,
        stack: 1,
        charges: 0,
        droppable: true,
        plot: false,
        identified: true,
        infinite: false,
        non_equippable: false,
        upgrades: 0,
        fitted: Vec::new(),
    };
    story::StoryItem::of(&item).apply(&mut made);
    let expected = Item { holder: 9, ..item };
    check(
        made == expected,
        format!("restored {made:?}, expected {expected:?}"),
    )
}

/// The party's pool holds stacks of one stackable item that differ in
/// upgrades or in charges, and an item a script made a plot item: each
/// comes back as it was.
fn restores_item_fields(level: &sim::Level, save: &sim::Save) -> Result<String, String> {
    use sim::inventory::{Item, ItemFacts, PARTY};
    let mut save = save.clone();
    let item = |template: &str, stack: u16, charges: u8, upgrades: u32| Item {
        template: template.into(),
        holder: PARTY,
        slot: None,
        stack,
        charges,
        droppable: true,
        plot: false,
        identified: true,
        infinite: false,
        non_equippable: false,
        upgrades,
        fitted: Vec::new(),
    };
    let mut plot = item("fixture_plain", 1, 0, 0);
    plot.plot = true;
    let mut stolen = item("fixture_plain", 1, 0, 0);
    (stolen.droppable, stolen.identified, stolen.non_equippable) = (false, false, true);
    save.script
        .items
        .insert(9_501, item("fixture_grenade", 3, 5, 0));
    save.script
        .items
        .insert(9_502, item("fixture_grenade", 2, 5, 1));
    save.script
        .items
        .insert(9_503, item("fixture_medpac", 4, 5, 0));
    save.script
        .items
        .insert(9_504, item("fixture_medpac", 2, 3, 0));
    save.script.items.insert(9_505, plot);
    save.script.items.insert(9_506, stolen);
    let story = Story::of(&save, level);
    let lookup = |template: &str| match template {
        "fixture_grenade" | "fixture_medpac" => Some(ItemFacts {
            stacking: 20,
            charges: 5,
            ..ItemFacts::plain(template)
        }),
        "fixture_plain" => Some(ItemFacts::plain(template)),
        _ => None,
    };
    let (mut world, _) = story.restore(level, 1, &lookup)?;
    let held = |template: &str| -> Vec<(u16, u8, u32, bool, bool, bool, bool)> {
        let mut all: Vec<_> = world
            .script_state()
            .items
            .held_by(PARTY)
            .filter(|(_, item)| item.template == template)
            .map(|(_, item)| {
                (
                    item.stack,
                    item.charges,
                    item.upgrades,
                    item.plot,
                    item.droppable,
                    item.identified,
                    item.non_equippable,
                )
            })
            .collect();
        all.sort();
        all
    };
    let grenades = held("fixture_grenade");
    let medpacs = held("fixture_medpac");
    let plain = held("fixture_plain");
    let detail = format!("grenades {grenades:?}; medpacs {medpacs:?}; plain {plain:?}");
    check(
        grenades.len() == 2
            && medpacs.len() == 2
            && plain.iter().any(|item| item.3)
            && plain.iter().any(|item| !item.4 && !item.5 && item.6),
        detail.clone(),
    )?;
    let again = sim::Save {
        hz: sim::TICK_HZ,
        level: level.id(),
        snapshot: world.snapshot(),
        script: world.script_state().clone(),
        stances: world.stance_ids(),
        power_labels: world.power_labels(),
        feat_labels: world.feat_labels(),
        mods: world.saved_mods(),
    };
    let sorted = |story: &Story| {
        let mut items = story.items.get("party").cloned().unwrap_or(Vec::new());
        items.sort_by_key(|item| format!("{item:?}"));
        items
    };
    let written = sorted(&Story::of(&again, level));
    if written != sorted(&story) {
        return Err(format!(
            "written again, the party's items differ: {written:?} against {:?}",
            sorted(&story)
        ));
    }
    let mut json = serde_json::to_value(&story).map_err(|error| error.to_string())?;
    for item in json["items"]
        .as_object_mut()
        .into_iter()
        .flat_map(|holders| holders.values_mut())
        .flat_map(|items| items.as_array_mut().into_iter().flatten())
    {
        if let Some(item) = item.as_object_mut() {
            for flag in ["plot", "droppable", "identified", "non_equippable"] {
                item.remove(flag);
            }
        }
    }
    let old: Story = serde_json::from_value(json).map_err(|error| error.to_string())?;
    let (world, _) = old.restore(level, 1, &|template: &str| {
        Some(ItemFacts {
            plot: true,
            ..ItemFacts::plain(template)
        })
    })?;
    let flags: Vec<_> = world
        .script_state()
        .items
        .held_by(PARTY)
        .filter(|(_, item)| item.template == "fixture_plain")
        .map(|(_, item)| {
            (
                item.plot,
                item.droppable,
                item.identified,
                item.non_equippable,
            )
        })
        .collect();
    check(
        !flags.is_empty()
            && flags
                .iter()
                .all(|flags| *flags == (true, true, true, false)),
        format!("{detail}; a story without the flags gives {flags:?}"),
    )
}

/// An item of the module's own (`own_template`) in the party's pool,
/// named in the story by its template and, as a story from before such
/// items were named for their module has it, by its bare resref: each
/// restored under the story's name, so the story comes back unchanged.
fn restores_own_items(level: &sim::Level, save: &sim::Save) -> Result<String, String> {
    use sim::inventory::{Catalog, ItemFacts, own_template};
    const RESREF: &str = "fixture_own";
    let own = own_template(RESREF, "fixture_module");
    if level.scripts().is_some() {
        return Err("the sink has scripts of its own".into());
    }
    let catalog = Catalog::new([ItemFacts::plain(&own)]);
    let level = level
        .clone()
        .with_scripts(sim::probe::library_of([], catalog));
    let excluded: [Exclusion; 1] = [(
        "the modules visited",
        "the sink's level is given scripts by hand, which its modules' kept facts were not written with",
        |story| story.visited.clear(),
    )];
    let mut out = Vec::new();
    for name in [own.as_str(), RESREF] {
        let mut story = Story::of(save, &level);
        story
            .items
            .entry("party".into())
            .or_default()
            .push(story::StoryItem {
                template: name.into(),
                stack: 1,
                plot: Some(false),
                droppable: Some(true),
                identified: Some(true),
                non_equippable: Some(false),
                ..story::StoryItem::default()
            });
        let named = |detail: String| format!("{name}: {detail}");
        out.push(
            round_trip(&story, &level, &excluded, &[])
                .map(named)
                .map_err(named)?,
        );
    }
    Ok(out.join("; "))
}

/// The key of the first placement of `kind` in `level`.
fn first_of(level: &sim::Level, kind: sim::module::ObjectKind) -> Option<story::OriginKey> {
    let placed = level.placed();
    let index = placed.iter().position(|facts| facts.kind == kind)?;
    let facts = &placed[index];
    let origin = sim::reconcile::Origin {
        kind,
        template: facts.template.clone(),
        tag: facts.tag.clone(),
    };
    Some(story::OriginKey::of(index as u32, &origin))
}

/// Here the proving ground with Carth: the gate open and locked with a
/// local, Carth destroyed. Left, the proving ground it was entered from:
/// its gate open and locked with a local, its way out destroyed. Restored
/// and written again, the story is itself; the module left entered again,
/// its gate stands at its placement open and locked with its local, its
/// way out gone.
fn restores_left_and_here(save: &sim::Save) -> Result<String, String> {
    use sim::module::ObjectKind;
    const LEFT: &str = "proving_ground_left";
    let (level, left) = (with_carth()?, sim::fixtures::left());
    let mut story = Story::of(save, &level);
    let here = story.place.module.to_ascii_lowercase();
    let (Some(gate), Some(carth), Some(left_gate), Some(way_out)) = (
        first_of(&level, ObjectKind::Door),
        first_of(&level, ObjectKind::Creature),
        first_of(&left, ObjectKind::Door),
        first_of(&left, ObjectKind::Trigger),
    ) else {
        return Err("the grounds lack a gate, Carth or a way out".into());
    };
    let open_locked = |key: &story::OriginKey| story::StoryModule {
        doors: vec![(key.clone(), 1, sim::lock::LOCKED)],
        locals: vec![(key.clone(), 1, 5, 7)],
        ..story::StoryModule::default()
    };
    // The proving ground has no scripts, so no spawns ran here; a module
    // left with its objects destroyed had its spawns run.
    story.visited.insert(
        here,
        story::StoryModule {
            destroyed: vec![carth],
            ..open_locked(&gate)
        },
    );
    story.visited.insert(
        LEFT.into(),
        story::StoryModule {
            spawns_ran: true,
            destroyed: vec![way_out.clone()],
            ..open_locked(&left_gate)
        },
    );
    let trip = round_trip(&story, &level, &[], &[])?;
    let (mut world, _) = story.restore(&level, 1, &|_| None)?;
    world
        .install(left.clone(), None)
        .map_err(|error| format!("entering the module left: {error}"))?;
    let snapshot = world.snapshot();
    let object = |key: &story::OriginKey| {
        snapshot.entities.iter().find(
            |entity| matches!(entity.kind, sim::Kind::Object(_, number) if number == key.index),
        )
    };
    let gate = object(&left_gate);
    let placed_at = left.placed()[left_gate.index as usize].position;
    let local = gate.and_then(|gate| {
        world
            .script_state()
            .locals
            .get(&(sim::LocalOwnerKey::Entity(gate.id.0), 1, 5))
            .copied()
    });
    let gate = gate.map(|gate| {
        let state = gate.object.unwrap_or(sim::ObjectState::GONE);
        (state.state, state.lock, gate.position == placed_at)
    });
    let gone =
        object(&way_out).is_none_or(|way_out| way_out.object == Some(sim::ObjectState::GONE));
    check(
        gate == Some((1, sim::lock::LOCKED, true)) && local == Some(7) && gone,
        format!(
            "{trip}; entered again: gate (state, lock, at its placement) {gate:?}, local {local:?}, way out gone {gone}"
        ),
    )
}

/// The tag and template of the two doors alike and of the two creatures
/// alike `with_twins` adds.
const TWIN_DOOR: &str = "door_twin";
const TWIN: &str = "n_twin";

/// `level` with two doors alike and two creatures alike at its end, each
/// pair the same template and tag; with a waypoint first when `moved`, so
/// every placement after it is one further on.
fn with_twins(level: &sim::Level, moved: bool) -> Result<sim::Level, String> {
    use sim::module::{ObjectData, ObjectKind, Placement};
    let mut data = (**level.module().ok_or("the ground has no module")?).clone();
    let [x, y, z] = data.entry.position;
    let twin = |kind, template: &str, dx: f32| {
        Placement::Own(ObjectData {
            kind,
            tag: template.into(),
            ..ObjectData::unknown(template, [x + dx, y + 2.0, z], 0.0)
        })
    };
    data.placements.extend([
        twin(ObjectKind::Door, TWIN_DOOR, -2.0),
        twin(ObjectKind::Door, TWIN_DOOR, 2.0),
        twin(ObjectKind::Creature, TWIN, -1.0),
        twin(ObjectKind::Creature, TWIN, 1.0),
    ]);
    if moved {
        let first = ObjectData {
            kind: ObjectKind::Waypoint,
            tag: "wp_first".into(),
            ..ObjectData::unknown("wp_first", [x, y, z], 0.0)
        };
        data.placements.insert(0, Placement::Own(first));
    }
    Ok(level.clone().with_module(data))
}

/// The story of `level`'s module (`with_twins`, not moved) as the save's
/// roster keeps it: the second twin door open, the second twin creature
/// destroyed, its roster the level's placements.
fn twins_kept(level: &sim::Level) -> story::StoryModule {
    use sim::module::ObjectKind;
    let roster = sim::reconcile::roster(level.placed());
    let second = |kind, template: &str| {
        let (index, origin) = roster
            .iter()
            .enumerate()
            .filter(|(_, origin)| origin.kind == kind && origin.template == template)
            .nth(1)?;
        Some(story::OriginKey::of(index as u32, origin))
    };
    story::StoryModule {
        spawns_ran: true,
        roster: roster.iter().map(story::StoryPlacement::of).collect(),
        doors: second(ObjectKind::Door, TWIN_DOOR)
            .map(|key| (key, 1, 0))
            .into_iter()
            .collect(),
        destroyed: second(ObjectKind::Creature, TWIN).into_iter().collect(),
        ..story::StoryModule::default()
    }
}

/// The twins of `level` as `snapshot` has them, in their order: each
/// door's state (none for one absent), then whether each creature is there.
fn twins_seen(level: &sim::Level, snapshot: &sim::Snapshot) -> (Vec<Option<u8>>, Vec<bool>) {
    use sim::module::ObjectKind;
    let numbers = |kind, template: &str| -> Vec<u32> {
        let placed = level.placed().iter().enumerate();
        placed
            .filter(|(_, facts)| facts.kind == kind && facts.template == template)
            .map(|(at, _)| at as u32)
            .collect()
    };
    let entity = |kind, number| {
        snapshot
            .entities
            .iter()
            .find(|entity| entity.kind == sim::Kind::Object(kind, number))
    };
    let doors = numbers(ObjectKind::Door, TWIN_DOOR)
        .into_iter()
        .map(|number| {
            entity(ObjectKind::Door, number)
                .and_then(|door| door.object)
                .map(|state| state.state)
        })
        .collect();
    let creatures = numbers(ObjectKind::Creature, TWIN)
        .into_iter()
        .map(|number| entity(ObjectKind::Creature, number).is_some())
        .collect();
    (doors, creatures)
}

/// The twins of `level` in `world` as they should be: the first door shut,
/// the second open; the first creature there, the second gone.
fn twins_right(
    level: &sim::Level,
    world: &mut sim::SimWorld,
    said: &[String],
) -> Result<String, String> {
    let seen = twins_seen(level, &world.snapshot());
    check(
        seen.0 == [Some(0), Some(1)] && seen.1 == [true, false],
        format!("twins (doors, creatures) {seen:?}; lost {said:?}"),
    )
}

/// A module left with two doors alike, only the second opened, and two
/// creatures alike, only the second killed: restored from the story's
/// roster and entered again with a placement inserted before them, the
/// second door is open and the second creature gone.
fn restores_twins_left(save: &sim::Save) -> Result<String, String> {
    const LEFT: &str = "proving_ground_left";
    let level = with_carth()?;
    let (left, moved) = (
        with_twins(&sim::fixtures::left(), false)?,
        with_twins(&sim::fixtures::left(), true)?,
    );
    let mut story = Story::of(save, &level);
    story.visited.insert(LEFT.into(), twins_kept(&left));
    let (mut world, said) = story.restore(&level, 1, &|_| None)?;
    world
        .install(moved.clone(), None)
        .map_err(|error| format!("entering the module left: {error}"))?;
    twins_right(&moved, &mut world, &said)
}

/// The module here with the same twins, restored in its data with a
/// placement inserted before them: the facts find the second of each.
fn restores_twins_here(save: &sim::Save) -> Result<String, String> {
    let level = with_carth()?;
    let (level, moved) = (with_twins(&level, false)?, with_twins(&level, true)?);
    let mut story = Story::of(save, &level);
    let here = story.place.module.to_ascii_lowercase();
    story.visited.insert(here, twins_kept(&level));
    let (mut world, said) = story.restore(&moved, 1, &|_| None)?;
    twins_right(&moved, &mut world, &said)
}

/// Hints as a save keeps them: three rows in, and a story counter of the
/// first planet and the fourth.
fn some_hints() -> sim::script::Hints {
    let mut hints = sim::script::Hints {
        gameplay: 3,
        ..sim::script::Hints::default()
    };
    hints.story[0] = 2;
    hints.story[3] = 5;
    hints
}

fn keeps_hints(level: &sim::Level, save: &sim::Save) -> Result<String, String> {
    let mut save = save.clone();
    save.script.hints = some_hints();
    let story = Story::of(&save, level);
    let text = serde_json::to_string(&story).map_err(|error| error.to_string())?;
    let back: Story = serde_json::from_str(&text).map_err(|error| error.to_string())?;
    let (mut world, _) = back.restore(level, 1, &|_| None)?;
    let bytes = save.encode();
    let decoded = sim::Save::decode(&bytes).map_err(|error| error.to_string())?;
    check(
        story.hints.gameplay == 3
            && story.hints.story.get(3) == Some(&5)
            && world.hints() == some_hints()
            && world.snapshot().visited(&story.place.module)
            && decoded.script.hints == some_hints(),
        format!("{:?}", world.hints()),
    )?;
    round_trip(&story, level, &[], &[])
}

fn reads_without_hints(level: &sim::Level, save: &sim::Save) -> Result<String, String> {
    let mut story = Story::of(save, level);
    let mut value = serde_json::to_value(&story).map_err(|error| error.to_string())?;
    value
        .as_object_mut()
        .and_then(|fields| fields.remove("hints"))
        .ok_or("the story has no hints field")?;
    story = serde_json::from_value(value).map_err(|error| error.to_string())?;
    let (world, _) = story.restore(level, 1, &|_| None)?;
    check(
        story.hints == story::StoryHints::default()
            && world.hints() == sim::script::Hints::default(),
        format!("{:?}", world.hints()),
    )
}

fn new_game() -> Result<String, String> {
    let (level, left) = (with_carth()?, sim::fixtures::left());
    let fresh = Story::default();
    let mut world = sim::SimWorld::new(sim::WorldConfig::one_seat(), level.clone())
        .map_err(|error| error.to_string())?;
    let here = world
        .snapshot()
        .place
        .as_ref()
        .map(|place| place.module.clone())
        .ok_or("the new world is in no module")?;
    let before = world.snapshot();
    let left_module = left
        .place()
        .map(|place| place.module.clone())
        .ok_or("the left ground is in no module")?;
    let others = !before.visited("a_module_never_entered");
    world
        .install(left.clone(), None)
        .map_err(|error| format!("entering the module left: {error}"))?;
    let after = world.snapshot();
    check(
        fresh.hints == story::StoryHints::default()
            && fresh.visited.is_empty()
            && world.hints() == sim::script::Hints::default()
            && others
            && !before.visited(&left_module)
            && before.visited(&here)
            && after.visited(&here)
            && after.visited(&left_module),
        format!("{:?}", world.hints()),
    )
}

/// A column's cells, as the table gives them: a number, or none.
fn cells(column: &[Option<i64>]) -> impl Fn(usize) -> Option<i64> + '_ {
    |row| column.get(row).copied().flatten()
}

fn hint_rows() -> Result<String, String> {
    use sim::script::Hints;
    let column = [Some(10), Some(11), None, Some(13)];
    let mut next = 0;
    let shown: Vec<Option<i64>> = (0..5)
        .map(|_| Hints::take_row(&mut next, cells(&column)))
        .collect();
    check(
        shown == [Some(10), Some(11), Some(10), Some(11), Some(10)] && next == 1,
        format!("a blank cell sends the column back to its first row: {shown:?}, next {next}"),
    )?;
    let empty = [None, Some(1)];
    let mut next = 5;
    let none = Hints::take_row(&mut next, cells(&empty));
    check(
        none.is_none() && next == 0,
        format!("a column with no first row gives nothing: {none:?}, next {next}"),
    )?;
    let areas = [Some(1), Some(2), Some(1), Some(2), Some(2)];
    let hints = [Some(101), Some(202), Some(103), Some(204), Some(205)];
    let (mut one, mut two) = (0, 0);
    let rows = areas.len();
    let ask = |planet, next: &mut u8| {
        Hints::take_planet_row(next, planet, rows, cells(&areas), cells(&hints))
    };
    let shown = [
        ask(1, &mut one),
        ask(2, &mut two),
        ask(1, &mut one),
        ask(1, &mut one),
    ];
    check(
        shown == [Some(101), Some(202), Some(103), Some(101)],
        format!("each planet goes down its own rows and starts over: {shown:?}"),
    )
}

/// Restoring a story with `G_PC_LEVEL` set scales placed creatures whose
/// template names an `autobalance.2da` row (`multiplier_set`), updating both
/// `max_hp` and `fighter.hp` rather than leaving them at the unscaled start.
fn scales_creatures_by_pc_level() -> Result<String, String> {
    use sim::combat::Sheet;
    use sim::combat::balance::Balance;
    use sim::module::{Global, ObjectData, Placement};
    let ground = sim::determinism::proving_ground();
    let mut data = (**ground.module().ok_or("the ground has no module")?).clone();
    data.globals.insert("g_pc_level".into(), Global::Number);
    let mut foe = ObjectData::unknown("scaled_foe", data.entry.position, 0.0);
    foe.tag = "scaled_foe".into();
    foe.multiplier_set = 1;
    foe.sheet = Some(Sheet {
        max_hp: 40,
        level: 4,
        ..Sheet::dev_soldier()
    });
    data.placements.push(Placement::Own(foe));
    let xp = sim::script::xp::Experience {
        balance: vec![
            Balance::default(),
            Balance {
                vitality: 0.5,
                level: 1.0,
                ..Balance::default()
            },
        ],
        ..Default::default()
    };
    let library =
        sim::script::Library::new(Default::default(), Default::default(), Default::default())
            .with_experience(xp);
    let level = ground.with_module(data).with_scripts(library);
    let mut story = Story {
        schema: STORY_SCHEMA,
        place: story::StoryPlace {
            module: level.place().ok_or("no place")?.module.clone(),
            ..Default::default()
        },
        ..Story::default()
    };
    story.globals.numbers.insert("G_PC_LEVEL".into(), 20);
    let (mut world, _) = story.restore(&level, 1, &|_| None)?;
    let snap = world.snapshot();
    let objects = sim::Instances::in_snapshot(&level, &snap);
    let ent = snap
        .entities
        .iter()
        .find(|entity| {
            objects
                .of_entity(entity)
                .is_some_and(|data| data.tag == "scaled_foe")
        })
        .ok_or("no scaled_foe")?;
    let max_hp = ent.sheet.map_or(0, |s| s.max_hp);
    let hp = ent.fighter.map_or(0, |f| f.hp);
    check(
        max_hp > 40 && hp == i32::from(max_hp) * 100,
        format!("restored scaled_foe max_hp={max_hp}, hp={hp}"),
    )
}

/// Restoring a story whose `globals.numbers` omits TSL's `G_PC_LEVEL` or
/// `G_PC_Align_Val` backfills them from seat 0's character when the module
/// declares them, preserves explicit values (including 0 for full dark side),
/// and adds neither on modules that do not declare them (KOTOR 1).
fn seeds_missing_pc_globals() -> Result<String, String> {
    use sim::module::Global;
    use sim::script::global;
    let ground = sim::determinism::proving_ground();
    let module_name = ground.place().ok_or("no place")?.module.clone();

    let mut tsl_data = (**ground.module().ok_or("the ground has no module")?).clone();
    tsl_data.globals.insert("g_pc_level".into(), Global::Number);
    tsl_data
        .globals
        .insert("g_pc_align_val".into(), Global::Number);
    let tsl_level = ground.clone().with_module(tsl_data);

    let mut k1_data = (**ground.module().ok_or("the ground has no module")?).clone();
    k1_data.globals.remove("g_pc_level");
    k1_data.globals.remove("g_pc_align_val");
    let k1_level = ground.with_module(k1_data);

    let base_story = Story {
        schema: STORY_SCHEMA,
        place: story::StoryPlace {
            module: module_name,
            ..Default::default()
        },
        party: vec![story::StoryCharacter {
            seat: Some(0),
            member: true,
            leader: true,
            level: 3,
            alignment: 50,
            max_hp: 12,
            hp: 1200,
            ..Default::default()
        }],
        ..Story::default()
    };

    // 1. Missing globals on TSL are backfilled from seat 0.
    let (tsl_world, _) = base_story.restore(&tsl_level, 1, &|_| None)?;
    let tsl_nums = &tsl_world.script_state().numbers;
    let backfilled = (
        global(tsl_nums, "G_PC_LEVEL").copied(),
        global(tsl_nums, "G_PC_Align_Val").copied(),
    );

    // 2. Explicit values (including 0 for full dark side, any case) are kept.
    let mut explicit = base_story.clone();
    explicit.globals.numbers.insert("g_pc_align_val".into(), 0);
    explicit.globals.numbers.insert("G_PC_LEVEL".into(), 12);
    let (explicit_world, _) = explicit.restore(&tsl_level, 1, &|_| None)?;
    let explicit_nums = &explicit_world.script_state().numbers;
    let preserved = (
        global(explicit_nums, "G_PC_LEVEL").copied(),
        global(explicit_nums, "G_PC_Align_Val").copied(),
    );

    // 3. K1 (neither global declared) adds nothing.
    let (k1_world, _) = base_story.restore(&k1_level, 1, &|_| None)?;
    let k1_nums = &k1_world.script_state().numbers;
    let k1_untouched = k1_nums.is_empty();

    check(
        backfilled == (Some(3), Some(50)) && preserved == (Some(12), Some(0)) && k1_untouched,
        format!("backfilled={backfilled:?} preserved={preserved:?} k1_numbers={k1_nums:?}"),
    )
}

/// The save screens' bookmarks, renames and the key that groups saves by
/// character (`kjk sim probes`, group "save bookmarks"):
/// - a bookmarked save keeps its bookmark when a save is written over it,
///   and loses it when the bookmark is taken away, after which its
///   `meta.json` has no bookmark field at all;
/// - a renamed save has its new name and keeps everything else, its
///   bookmark among it;
/// - a `meta.json` written before bookmarks reads as not bookmarked;
/// - a save's party portraits are read back in their order, and a save
///   with no party leaves them out of its `meta.json`;
/// - a character with a number is keyed by that number, so two characters
///   with the same name are told apart, and a renamed character is not;
/// - a character made before characters had numbers is keyed by what was
///   made, so two with the same name but different classes are told apart,
///   and the key read back from a `meta.json` is the key it was written
///   with.
pub fn bookmark_probes() -> sim::probe::Checks {
    let root = std::env::temp_dir().join(format!("kjk-save-bookmarks-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let checks = vec![
        ("bookmark_kept_over_a_write", bookmark_kept(&root)),
        ("rename_keeps_the_rest", rename_keeps_the_rest(&root)),
        ("meta_without_bookmark_reads", meta_without_bookmark()),
        ("party_portraits_kept", party_kept(&root)),
        ("character_keyed_by_number", keyed_by_number()),
        ("character_keyed_by_what_was_made", keyed_by_what_was_made()),
    ];
    let _ = std::fs::remove_dir_all(&root);
    checks
}

fn bookmark_kept(root: &Path) -> Result<String, String> {
    let first = Meta {
        name: "First".into(),
        ..Meta::default()
    };
    let id = write_encoded(root, Some("0001"), b"world", &first, None)?;
    bookmark(root, &id, true)?;
    let marked = read_meta(&root.join(&id))?.bookmarked;
    let second = Meta {
        name: "Second".into(),
        ..Meta::default()
    };
    write_encoded(root, Some(&id), b"world again", &second, None)?;
    let over = read_meta(&root.join(&id))?;
    bookmark(root, &id, false)?;
    let unmarked = read_meta(&root.join(&id))?.bookmarked;
    let text =
        std::fs::read_to_string(root.join(&id).join(META)).map_err(|error| error.to_string())?;
    check(
        marked
            && over.bookmarked
            && over.name == "Second"
            && !unmarked
            && !text.contains("bookmarked"),
        format!(
            "marked {marked}, written over {} as {:?}, unmarked {}",
            over.bookmarked, over.name, !unmarked
        ),
    )
}

fn rename_keeps_the_rest(root: &Path) -> Result<String, String> {
    let meta = Meta {
        name: "Upper City".into(),
        module: "tar_m02aa".into(),
        saved: 77,
        ..Meta::default()
    };
    let id = write_encoded(root, Some("0002"), b"world", &meta, None)?;
    bookmark(root, &id, true)?;
    rename(root, &id, "Before the swoop race")?;
    let renamed = read_meta(&root.join(&id))?;
    let world = std::fs::read(root.join(&id).join(WORLD)).map_err(|error| error.to_string())?;
    check(
        renamed.name == "Before the swoop race"
            && renamed.module == "tar_m02aa"
            && renamed.saved == 77
            && renamed.bookmarked
            && world == b"world",
        format!(
            "{:?}, {}, saved {}, bookmarked {}",
            renamed.name, renamed.module, renamed.saved, renamed.bookmarked
        ),
    )
}

fn party_kept(root: &Path) -> Result<String, String> {
    let party: Vec<String> = vec!["po_pmhc01".into(), "po_pcarth".into()];
    let with = Meta {
        name: "Upper City".into(),
        party: party.clone(),
        ..Meta::default()
    };
    let id = write_encoded(root, Some("0003"), b"world", &with, None)?;
    let read = read_meta(&root.join(&id))?;
    let without = Meta {
        name: "Lower City".into(),
        ..Meta::default()
    };
    let id = write_encoded(root, Some("0004"), b"world", &without, None)?;
    let text = std::fs::read_to_string(root.join(&id).join("meta.json"))
        .map_err(|error| error.to_string())?;
    check(
        read.party == party && !text.contains("party"),
        format!(
            "{:?}, the empty party left out {}",
            read.party,
            !text.contains("party")
        ),
    )
}

fn meta_without_bookmark() -> Result<String, String> {
    let text = r#"{"name":"old","module":"m","area":"a","saved":1,"seats":1}"#;
    let (meta, _) = parse_meta(text)?;
    check(!meta.bookmarked, format!("bookmarked {}", meta.bookmarked))
}

/// A character of class `class` named `name`, with the number `id`.
fn made(name: &str, class: u8, id: Option<u64>) -> CharacterDesc {
    CharacterDesc {
        class,
        female: false,
        portrait: "po_pmhc01".into(),
        abilities: [14; 6],
        skills: [0; 8],
        name: name.into(),
        feats: Vec::new(),
        id,
    }
}

fn keyed_by_number() -> Result<String, String> {
    let first = made("Revan", 0, Some(1));
    let second = made("Revan", 0, Some(2));
    let renamed = CharacterDesc {
        name: "Malak".into(),
        ..first.clone()
    };
    let keys = [&first, &second, &renamed].map(character_key);
    check(
        keys[0] != keys[1] && keys[0] == keys[2],
        format!("{keys:?}"),
    )
}

fn keyed_by_what_was_made() -> Result<String, String> {
    let soldier = made("Revan", 0, None);
    let scout = made("Revan", 1, None);
    let meta = Meta {
        character: Some(soldier.clone()),
        ..Meta::default()
    };
    let text = serde_json::to_string(&meta).map_err(|error| error.to_string())?;
    let (read, _) = parse_meta(&text)?;
    let back = read.character.as_ref().map(character_key);
    let keys = [character_key(&soldier), character_key(&scout)];
    check(
        keys[0] != keys[1] && back.as_deref() == Some(keys[0].as_str()),
        format!("{keys:?}, read back {back:?}"),
    )
}
