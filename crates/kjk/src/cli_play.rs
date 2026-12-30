//! `kjk play`: its flags and its run, and the sheet `--class` names (also
//! `kjk host`'s).

use std::process::ExitCode;

use crate::{by_hand, discover, installs, launch, persona, play, play_view};

#[derive(clap::Args)]
pub(crate) struct PlayArgs {
    #[command(flatten)]
    start: Start,
    /// Each seat's KOTOR body model in turn (a comma list), `ja` for
    /// JA's own player model, or `roster` for the party's bodies
    /// (`play::ROSTER`: Carth, Bastila, Canderous, …); by default each
    /// seat's player as made (`--made`) or given (a player portrait's
    /// body), dressed in the body armour it wears
    #[arg(long, default_value = "")]
    body: String,
    /// Each body's KOTOR head model (a comma list); a party body's own
    /// by default
    #[arg(long, default_value = "")]
    head: String,
    /// Scripted input instead of the keyboard (see `moves.rs`), or a
    /// named script: `course`
    #[arg(long)]
    moves: Option<String>,
    /// `third` (JA's camera), `first` (the player's own eyes; F1 turns
    /// between them), `side` to film the gait from 3 m, `arc` the same
    /// at a fixed height (a jump's arc), `flank` 3 m off the player's
    /// right as it faces (a duel filmed with `--aim`)
    #[arg(long)]
    camera: Option<String>,
    /// Reproduce the jolting reference quirks (QUIRKS.md): playback's
    /// (Q-0003, Q-0004, Q-0010, Q-0017, Q-0028), the look's (Q-0012 to
    /// Q-0014) and the camera's (Q-0016)
    #[arg(long)]
    quirks: bool,
    /// Write the body's pelvis, head, hands, feet, chest, shoulders and
    /// elbows every frame (CSV; the nodes the body has)
    #[arg(long)]
    trace: Option<std::path::PathBuf>,
    /// Turn the first module's creatures with this tag hostile before
    /// it is installed (repeatable)
    #[arg(long)]
    hostile: Vec<String>,
    /// Turn the first module's creatures with this tag to the player's
    /// side before it is installed (repeatable)
    #[arg(long)]
    ally: Vec<String>,
    /// Every player's sheet until the party table: `soldier` (a level-1
    /// soldier), `droid` (the soldier as a droid: what droids alone
    /// use, their utility items and shields), `jedi` (a level-6
    /// Guardian who knows every power the sim maps) or `master` (the
    /// same Jedi, who also throws its saber: Advanced Throw
    /// Lightsaber); `:N` sets its Jedi Defense tier (0
    /// to 3), e.g. `jedi:3`; `@ROW` puts the blaster of that
    /// `baseitems.2da` row in its first hand, e.g. `soldier@77`.
    /// A `soldier`, `jedi` or `master` without `@ROW` and without
    /// `--made` plays the test character, except on an arena. The test
    /// character has the face with long swept-back hair and wears a Jedi
    /// robe. It holds a lightsaber, and a blaster pistol waits in its
    /// second weapon set (B swaps to it). A run with the Classic combat
    /// mod plays K1's own level-1 soldier instead of the plain `soldier`,
    /// made by quick creation (`soldier:1` keeps the developer soldier)
    #[arg(long, default_value = "soldier")]
    class: String,
    /// Commands to run, e.g. 'anim 2.5; screenshot run; quit'
    #[arg(long)]
    cmds: Option<String>,
    #[arg(long)]
    headless: bool,
    /// Draw the sim's blades (green) beside the drawn ones, and the
    /// gaps between their tips (yellow), measured into the dumps and
    /// `blade-gap.csv`
    #[arg(long)]
    sim_blades: bool,
    /// Write the saber animation audit's log of the player, one JSON object
    /// per frame. Each frame holds the sequences the sim and the drawn body
    /// play. It also holds the drawn body's nodes, the matching JA bones,
    /// and each blade in hand three ways: as drawn, as JA's skeleton holds
    /// it and as the sim has it. It writes nothing with `--replay`
    #[arg(long)]
    audit_log: Option<std::path::PathBuf>,
    /// Play this recording back on its own stage and seats (a probe's
    /// bout, `kjk combat duel`'s `*.kjkr`; a session's `inputs.kjkr`
    /// made off a module) instead of `--stage` and `--moves`
    #[arg(long)]
    replay: Option<std::path::PathBuf>,
    /// Watch `--replay` from this seat's player (0 by default): the
    /// other side of a probe's bout
    #[arg(long, default_value_t = 0, requires = "replay")]
    seat: u8,
    /// Turn the scripted player's view, every tick, to the chest of the
    /// nearest creature with this tag, the living first, then the body:
    /// fights that hit, and the camera on the fall, for filming them.
    /// `race` or `turrets`: the playthrough's bot plays the minigame
    #[arg(long)]
    aim: Option<String>,
    /// The saber rules this run plays by, over the setting: `ja` (Jedi
    /// Academy's) or `advanced` (kjk's Advanced rules; docs/SABER-RULES.md)
    #[arg(long, value_parser = parse_saber_rules)]
    saber_rules: Option<sim::combat::saber::SaberRules>,
    /// The combat mode this run starts in, over the setting: `classic`, `ja`,
    /// `advanced`, or a registered combat mode id
    #[arg(long)]
    combat_mode: Option<String>,
    /// The journal entry that a quest has reached before the first step,
    /// TAG=ENTRY; repeatable. TAG is the quest's tag and ENTRY is the ID of
    /// the entry
    #[arg(long = "quest", value_parser = by_hand::parse_global)]
    quests: Vec<(String, i32)>,
}

/// Where a run starts, and the state it starts in, set by hand. `kjk play`
/// takes these options. `kjk original` takes the same ones, to start the
/// original game the same way.
#[derive(clap::Args, Clone, Default)]
pub(crate) struct Start {
    /// The stage: `course`, `duel` (two players facing off), a KOTOR 1
    /// module such as `end_m01aa`, `arena` (the grey-box arena), or
    /// `arena@MODULE`, the arena's Jedi and keys on a real area (lit
    /// `end_m01ab`, dark `lev_m40ac`: the combat lights' test beds), or
    /// `sandbox`, the same in the Star Forge's partly lit hall (the main
    /// menu options' Debug), with a terminal that edits the character, or
    /// `ja:LEVEL`, a Jedi Academy level such as `ja:t1_sour`, to walk in, or
    /// `rooms:SHIP`, the rooms inside of a ship such as `rooms:freighter`. `rooms:freighter@90`
    /// turns the ship by 90 degrees, so that the star shines through other windows. Or it is
    /// `port:PLANET`, the port on a planet such as `port:dantooine`. `port:dantooine@18` shows it at 18
    /// o'clock there, when the star goes down. Or it is `sky:BODY`, a planet, a moon, a star or a
    /// belt seen from space, such as `sky:grand_ammar`. `sky:grand_ammar@5@120` shows it from a
    /// distance of 5 radii and 120 degrees away from the middle of its day side. Or it is
    /// `wreck:SHIP`, a ship such as `wreck:freighter` that breaks up after 10 seconds.
    /// `ship:SHIP`, a ship such as `ship:leviathan` from outside.
    /// `fleet:BODY`, 64 ships and a station in front of a planet, such as `fleet:grand_ammar@5`.
    /// A third `@` with a number changes how many ships are there beside the first one.
    /// `kjk play`'s is `course` when it is left out
    #[arg(long)]
    pub(crate) stage: Option<String>,
    /// On a module stage: arrive at this door or waypoint (by tag)
    /// instead of the module's entry
    #[arg(long)]
    pub(crate) arrive: Option<String>,
    /// The place where the player stands at the start, on a module stage.
    /// It is X,Y,Z or X,Y,Z,FACING. X, Y and Z are the player's soles in
    /// game space, in metres. FACING is in degrees from +X, turning left,
    /// and is 0 when left out. A place with nowhere to stand is refused
    #[arg(long, value_parser = by_hand::parse_at)]
    pub(crate) at: Option<by_hand::Spot>,
    /// Play as a character made by quick creation:
    /// CLASS:PORTRAIT[:NAME], the class `soldier`, `scout` or
    /// `scoundrel` (K1's), `guardian`, `consular` or `sentinel` (TSL's
    /// Jedi), a player portrait (`portraits.2da`, e.g. `po_pfha2`):
    /// the class's recommended scores and skills, its first level as
    /// the game makes it (the sheet `--class` names is not used)
    #[arg(long, value_parser = parse_made)]
    pub(crate) made: Option<(u8, String, String)>,
    /// A script global set before the first step, NAME=NUMBER (a story's
    /// state by hand, until saves carry it); repeatable
    #[arg(long = "global", value_parser = by_hand::parse_global)]
    pub(crate) globals: Vec<(String, i32)>,
    /// A script of the first module run for the player at the end of
    /// the first step, by resref (a story's moment by hand: e.g.
    /// `k_ptar_carth01x` wakes Carth in `tar_m02aa`); repeatable
    #[arg(long = "run")]
    pub(crate) scripts: Vec<String>,
    /// The first module's creatures with this tag follow the player from
    /// the start, as party members (a party by hand, until saves carry
    /// one), into the next module too; repeatable
    #[arg(long = "follow")]
    pub(crate) followers: Vec<String>,
    /// The party's gold at the start (credits by hand, until saves
    /// load)
    #[arg(long)]
    pub(crate) gold: Option<i32>,
    /// The player's alignment at the start, 0 (dark) to 100 (light),
    /// as scripts' `SetGoodEvilValue` (the character sheet's backdrop)
    #[arg(long, value_parser = clap::value_parser!(u8).range(0..=100))]
    pub(crate) alignment: Option<u8>,
    /// The party's XP at the start (by hand, until saves load)
    #[arg(long)]
    pub(crate) xp: Option<i32>,
    /// Walk mode, for looking around a module without playing it. The
    /// module runs with none of its scripts, so no conversation, cutscene or
    /// trigger starts. Every creature is neutral, so no fight starts. The
    /// player stands at the arrival. The camera flies through walls and
    /// doors: WASD moves, E and Q go up and down, Shift goes faster, and the
    /// mouse looks. F12 still makes a bug report, which says where the
    /// camera is
    #[arg(long, conflicts_with = "replay")]
    pub(crate) walk: bool,
    #[command(flatten)]
    pub(crate) by_hand: Box<ByHand>,
}

/// A player's ranks and the party's items by hand (`kjk play`, `kjk
/// dialogue run`).
#[derive(clap::Args, Clone, Default)]
pub(crate) struct ByHand {
    /// Every player's rank in a skill, NAME=RANK (computer, demolitions,
    /// stealth, awareness, persuade, repair, security, treat); repeatable
    #[arg(long = "skill", value_parser = by_hand::parse_skill)]
    pub(crate) skills: Vec<(usize, u8)>,
    /// A feat every player knows from the start, by its `feat.2da` row
    /// (e.g. 197, KOTOR 2's Stealth Run, which KOTOR 1 is lent); repeatable.
    /// Like `--skill`, it applies to `--class`'s sheet, not to `--made`'s
    #[arg(long = "feat")]
    pub(crate) feats: Vec<u16>,
    /// A Force power every player knows from the start, by its `spells.2da`
    /// row as the game's data serves it (e.g. 282, a mod's power appended
    /// to KOTOR 2's table); repeatable. Like `--feat`, it applies to
    /// `--class`'s sheet, not to `--made`'s
    #[arg(long = "power")]
    pub(crate) powers: Vec<u16>,
    /// Every player's most Force points from the start, in whole points
    /// (a mod's power may cost more than a low-level Jedi's pool holds).
    /// Like `--power`, it applies to `--class`'s sheet, not to `--made`'s
    #[arg(long = "force-points")]
    pub(crate) force_points: Option<u16>,
    /// Items the party carries from the start, TEMPLATE or TEMPLATE=COUNT
    /// (e.g. g_i_progspike01=5); repeatable
    #[arg(long = "item", value_parser = by_hand::parse_item)]
    pub(crate) items: Vec<(String, u16)>,
    /// An item that the player wears from the start, by template (e.g.
    /// g_w_lghtsbr02); repeatable. A second one-handed weapon goes into the
    /// left hand
    #[arg(long = "equip")]
    pub(crate) equip: Vec<String>,
    /// The player talks to the object with this tag at the start, as
    /// using it would: stood 1.5 m from it first when farther than talking
    /// range, then its dialogue hook (a terminal's conversation)
    #[arg(long)]
    pub(crate) talk: Option<String>,
    /// The conversation that `--talk`'s object starts with the player, by
    /// resref, in place of its own. For example, `banter` is the party's
    /// banter
    #[arg(long, requires = "talk")]
    pub(crate) dialog: Option<String>,
    /// A companion made from this creature template joined to the party
    /// at the start, as the party selection screen leaves it (e.g.
    /// `p_cand`, Canderous); repeatable, two at most. `@ROW` puts the gun
    /// of that `baseitems.2da` row in its right hand, e.g. `p_mission@21`
    #[arg(long = "party")]
    pub(crate) party: Vec<String>,
}

/// The classes `--made` names, by `classes.2da` row: K1's creation's,
/// then TSL's Jedi.
const MADE_CLASSES: [&str; 6] = [
    "soldier",
    "scout",
    "scoundrel",
    "guardian",
    "consular",
    "sentinel",
];

/// The `classes.2da` row of K1's Soldier, the class a Classic run's player
/// starts as.
const CLASSIC_SOLDIER: u8 = 0;

/// Whether a run of `profile` starts in the Classic combat mode. A
/// non-switchable built-in mode providing KOTOR's HUD (`ui.kotor_hud`) always
/// starts in Classic mode; otherwise a switchable mode providing KOTOR's HUD
/// must be present and chosen by the Combat Mode option (`classic_chosen`).
fn classic_at_start(profile: Option<&kjk_game::profile::LoadedProfile>) -> bool {
    let modes = crate::builtin_combat_modes();
    if modes.entries().iter().any(|entry| {
        let desc = entry.description();
        !desc.switchable && desc.caps.contains(sim::hooks::ModeCaps::KOTOR_HUD)
    }) {
        return true;
    }
    let Some(mode) = kjk_game::combat_modes::CombatModeIds::hud_mode_of_with_modes(profile, &modes)
    else {
        return false;
    };
    classic_chosen(
        kjk_game::settings::Settings::load()
            .of_profile(profile)
            .values_shown(),
        kjk_game::combat_modes::combat_options_here(profile, &modes, &crate::discover()),
        &mode,
    )
}

/// Whether the Combat Mode option chooses the mode of the mod `mode`, with
/// the settings `settings` and the modes and installs that `combat`
/// describes. The session makes the same choice when it starts
/// (`combat_choice`). A setting that names no mode the session offers falls
/// back to the saber rules' mode, or to the first mod mode when Jedi Academy
/// is not installed.
pub(crate) fn classic_chosen(
    settings: std::collections::BTreeMap<String, String>,
    combat: ui::vm::CombatOptionsView,
    mode: &str,
) -> bool {
    let vm = ui::vm::ViewModel {
        settings,
        combat,
        ..ui::vm::ViewModel::default()
    };
    ui::screens::combat_options::combat_choice(&vm)
        == ui::screens::combat_options::CombatChoice::Mod(mode.to_string())
}

/// The character a run without `--made` plays, made by quick creation: its
/// class, its portrait and its name, as `--made` takes them.
///
/// A K1 run that starts in the Classic mode on a module stage starts with
/// K1's own level-1 soldier instead of the developer soldier that `--class
/// soldier` names. The game makes that soldier by quick creation from
/// `classes.2da` and the feats that `feat.2da` grants a soldier. The soldier
/// wears the first seat's default portrait, and wears and holds nothing, as
/// the original's player does at the start of the Endar Spire. The run keeps
/// the developer soldier when the player asks for any other class, plays on
/// an arena stage, or sets a skill, feat, power, Force points or alignment by
/// hand. A TSL run keeps TSL's normal start, because row 0 of TSL's
/// `classes.2da` is not one of TSL's player classes.
pub(crate) fn classic_start(
    classic: bool,
    k1: bool,
    arena: bool,
    class: &str,
    by_hand: bool,
) -> Option<(u8, String, String)> {
    (classic && k1 && !arena && class == "soldier" && !by_hand)
        .then(|| (CLASSIC_SOLDIER, String::new(), String::new()))
}

/// `--saber-rules`' name (`SaberRules::name`), held for the run over the
/// setting (`settings::hold_saber_rules`).
pub(crate) fn parse_saber_rules(text: &str) -> Result<sim::combat::saber::SaberRules, String> {
    sim::combat::saber::SaberRules::named(text).ok_or(format!("{text}: ja or advanced"))
}

/// `--made`'s CLASS:PORTRAIT[:NAME] (`classes.2da` rows 0 to 5).
pub(crate) fn parse_made(text: &str) -> Result<(u8, String, String), String> {
    let mut parts = text.splitn(3, ':');
    let named = parts.next().unwrap_or("");
    let class = MADE_CLASSES
        .iter()
        .position(|class| *class == named)
        .ok_or(format!("{named}: one of {}", MADE_CLASSES.join(", ")))? as u8;
    let portrait = parts
        .next()
        .filter(|portrait| !portrait.is_empty())
        .ok_or("CLASS:PORTRAIT[:NAME]")?;
    let name = parts.next().unwrap_or("");
    Ok((class, portrait.to_ascii_lowercase(), name.to_string()))
}

/// `kjk play`: the stage (or a recording) loaded while the window opens.
pub(crate) fn run(
    args: PlayArgs,
    size: (u32, u32),
    profile_flag: Option<&std::path::Path>,
    bake: Option<std::path::PathBuf>,
) -> ExitCode {
    let PlayArgs {
        start,
        body,
        head,
        moves,
        camera,
        quirks,
        trace,
        hostile,
        ally,
        class,
        cmds,
        headless,
        sim_blades,
        audit_log,
        replay,
        seat,
        aim,
        saber_rules,
        combat_mode,
        quests,
    } = args;
    let run_profile = match crate::cli_profile::load_flag_with_file(profile_flag) {
        Ok(loaded) => loaded,
        Err(code) => return code,
    };
    let profile = (run_profile.as_ref()).map(|(_, loaded)| std::sync::Arc::clone(loaded));
    let run_bake = bake.clone();
    let Start {
        stage,
        arrive,
        at,
        made,
        globals,
        scripts,
        followers,
        gold,
        alignment,
        xp,
        walk,
        by_hand,
    } = start;
    let stage = stage.unwrap_or_else(|| "course".to_string());
    if let Some(rules) = saber_rules {
        kjk_game::settings::hold_saber_rules(rules);
    }
    if let Some(requested) = combat_mode {
        let modes = crate::builtin_combat_modes();
        let resolved = if requested.eq_ignore_ascii_case("classic") {
            let Some(mode) = kjk_game::combat_modes::CombatModeIds::hud_mode_of_with_modes(
                profile.as_deref(),
                &modes,
            ) else {
                eprintln!(
                    "--combat-mode classic: this build has no built-in Classic combat mode and no profile mode provides it"
                );
                return ExitCode::from(2);
            };
            mode
        } else if requested.eq_ignore_ascii_case("ja") {
            #[cfg(not(feature = "combat-action"))]
            {
                eprintln!(
                    "--combat-mode ja: this build was compiled without real-time combat (`combat-action`)"
                );
                return ExitCode::from(2);
            }
            #[cfg(feature = "combat-action")]
            {
                if saber_rules.is_none() {
                    kjk_game::settings::hold_saber_rules(sim::combat::saber::SaberRules::Ja);
                }
                "ja".to_string()
            }
        } else if requested.eq_ignore_ascii_case("advanced") {
            #[cfg(not(feature = "combat-action"))]
            {
                eprintln!(
                    "--combat-mode advanced: this build was compiled without real-time combat (`combat-action`)"
                );
                return ExitCode::from(2);
            }
            #[cfg(feature = "combat-action")]
            {
                if saber_rules.is_none() {
                    kjk_game::settings::hold_saber_rules(
                        sim::combat::saber::SaberRules::DuelAdvanced,
                    );
                }
                "advanced".to_string()
            }
        } else {
            requested
        };
        kjk_game::settings::hold_combat_mode(resolved);
    }
    if walk {
        kjk_game::walk::hold();
    }
    let ByHand {
        skills,
        feats,
        powers,
        force_points,
        items,
        equip,
        talk,
        dialog,
        party,
    } = *by_hand;
    if replay.is_some() && at.is_some() {
        eprintln!("--at: a recording starts where it was made, so --replay takes no --at");
        return ExitCode::from(2);
    }
    let replay = match replay.map(|path| read_recording(&path)).transpose() {
        Ok(replay) => replay,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    if replay.is_some() && audit_log.is_some() {
        eprintln!("--audit-log writes nothing with --replay, so no log is made");
    }
    let camera = match camera.as_deref() {
        None => None,
        Some("third") => Some(play_view::CameraMode::Third),
        Some("first") => Some(play_view::CameraMode::First),
        Some("side") => Some(play_view::CameraMode::Side(3.0)),
        Some("arc") => Some(play_view::CameraMode::Arc(3.0)),
        Some("flank") => Some(play_view::CameraMode::Flank(3.0)),
        Some(other) => {
            eprintln!("--camera {other}: use third, first, side, arc or flank");
            return ExitCode::from(2);
        }
    };
    let bodies = match play::bodies(&body, &head) {
        Ok(bodies) => bodies,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::from(2);
        }
    };
    let arena = stage == "arena"
        || stage == "floors"
        || stage == "space"
        || stage.starts_with(kjk_game::stage::ROOMS)
        || stage.starts_with(kjk_game::stage::SKY)
        || stage.starts_with(kjk_game::stage::WRECK)
        || stage.starts_with(kjk_game::stage::FLEET)
        || stage.starts_with(kjk_game::stage::SHIP)
        || stage.starts_with(kjk_game::stage::HATCH)
        || stage == kjk_game::arena::SANDBOX
        || stage.starts_with("arena:")
        || stage.starts_with("arena@");
    let by_hand = !skills.is_empty()
        || !feats.is_empty()
        || !powers.is_empty()
        || force_points.is_some()
        || alignment.is_some();
    let k1 =
        installs::game_of_module_for(&discover(), &stage, profile.as_deref()) == vfs::Game::Kotor1;
    let made = made.or_else(|| {
        classic_start(
            classic_at_start(profile.as_deref()),
            k1,
            arena,
            &class,
            by_hand,
        )
    });
    // The player is the test character (`persona::Made::Kit`) unless a
    // character was made, the stage is an arena, `--class` is a droid, or
    // `@ROW` picked the weapon in hand.
    let kit = !arena && made.is_none() && kit_class(&class);
    let options = play::Options {
        aim: aim.as_deref(),
        stage: &stage,
        arrive: arrive.as_deref(),
        bodies,
        moves: moves.as_deref(),
        camera,
        quirks,
        trace: trace.as_deref(),
        hostile: &hostile,
        allies: &ally,
        seats: 1,
        guests: sim::Guests::Avatars,
        // The arena's own Jedi unless another class is asked for.
        sheet: match if arena {
            arena_sheet(&class)
        } else {
            player_sheet(&class).map(|sheet| if kit { kit_sheet(sheet) } else { sheet })
        } {
            Ok(sheet) => sim::combat::Sheet {
                good_evil: alignment.unwrap_or(sheet.good_evil),
                ..by_hand::with_force_points(
                    by_hand::with_powers(
                        by_hand::with_feats(by_hand::with_skills(sheet, &skills), &feats),
                        &powers,
                    ),
                    force_points,
                )
            },
            Err(error) => {
                eprintln!("{error}");
                return ExitCode::from(2);
            }
        },
        sim_blades,
        replay,
        seat,
        globals: &globals,
        quests: &quests,
        scripts: &scripts,
        followers: &followers,
        gold,
        xp,
        items: &items,
        equip: &equip,
        talk: by_hand::talk(talk, dialog),
        at,
        party: &party,
        save: None,
        inexact: None,
        story: None,
        made: made
            .as_ref()
            .map(|(class, portrait, name)| persona::Made::Quick {
                class: *class,
                portrait,
                name,
            })
            .or(kit.then_some(persona::Made::Kit)),
        profile,
        bake,
        combat_modes: crate::builtin_combat_modes(),
        force_stand_in: false,
    };
    // The flags for scripts and for the start of the world need the plain stage.
    let flies = kjk_game::own_host::has_travel(options.stage)
        && options.replay.is_none()
        && options.moves.is_none()
        && options.aim.is_none()
        && options.at.is_none()
        && options.talk.is_none()
        && options.hostile.is_empty()
        && options.allies.is_empty()
        && options.bodies.is_empty()
        && options.followers.is_empty()
        && options.party.is_empty()
        && options.scripts.is_empty()
        && audit_log.is_none();
    kjk_game::screens::open_screens(installs::game_of_module_for(
        &discover(),
        options.stage,
        options.profile.as_deref(),
    ));
    launch(
        cmds.as_deref().unwrap_or(""),
        headless,
        size,
        Some(options.stage),
        run_profile,
        run_bake,
        || {
            if flies {
                return fly(&options);
            }
            // The log of the animations reads the world of a game without flight.
            let loaded = match audit_log {
                Some(_) => play::load(&discover(), &options),
                None => {
                    let has_settings = !headless;
                    kjk_game::campaign_host::play_alone(
                        &discover(),
                        options,
                        None,
                        has_settings,
                        &|_| {},
                    )
                }
            };
            loaded.map(|mut loaded| {
                loaded.view.audit_log = audit_log;
                loaded
            })
        },
    )
}

/// The space stage with a host of its own, so that its ships can leave it
/// (`kjk_game::own_host`).
fn fly(options: &play::Options<'_>) -> Result<play::Loaded, String> {
    use kjk_game::own_host::{Joins, Spec};
    let spec = Spec {
        joins: Joins::Nobody,
        sheet: options.sheet,
        conditions: crate::netem_conditions(None)?,
        profile: options.profile.as_ref(),
        combat_modes: &options.combat_modes,
        status: &|_| {},
    };
    let made = match options.made {
        Some(persona::Made::Quick {
            class,
            portrait,
            name,
        }) => Some((class, portrait, name)),
        _ => None,
    };
    let view = kjk_game::OwnView {
        sim_blades: options.sim_blades,
        trace: options.trace,
        made,
        outfit: by_hand::Outfit {
            globals: options.globals,
            quests: options.quests,
            gold: options.gold,
            xp: options.xp,
            items: options.items,
            equip: options.equip,
        },
        bake: options.bake.clone(),
    };
    kjk_game::own_host_session(&discover(), &spec, view, &|_| {})
}

/// The recording in the file at `path`.
pub(crate) fn read_recording(path: &std::path::Path) -> Result<sim::Recording, String> {
    let bytes = std::fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
    sim::Recording::from_file(&bytes).map_err(|error| format!("{}: {error}", path.display()))
}

/// The arena's player for `--class`.
///
/// `soldier` gives the arena's own Jedi. `soldier@ROW,ROW` gives the same
/// Jedi with the guns those rows name, one in each hand, to try the guns'
/// feats with. `soldier@12,12` is a pair of pistols, and `soldier@77` is a
/// rifle. A `+` after the rows names the feat attack the gun takes. That
/// feat is `blast`, `rapid` or `sniper`, as in `soldier@77+sniper`. The
/// feat can also be `sneak`, which gives Sneak Attack I. `soldier+sneak`
/// keeps the lightsaber. Any other class gives the class's own sheet
/// (`player_sheet`).
fn arena_sheet(class: &str) -> Result<sim::combat::Sheet, String> {
    use sim::combat::sheet::feats;
    let (rows, feat) = match class.strip_prefix("soldier") {
        Some("") => ("", None),
        Some(rest) if rest.starts_with(['@', '+']) => {
            match rest.trim_start_matches('@').split_once('+') {
                Some((rows, feat)) => (rows, Some(feat)),
                None => (&rest[1..], None),
            }
        }
        // The duels' fighter (`duelist`) is built neutral. A creature that is
        // called in fights only the player's side, so on the arena the
        // duelist joins the player's faction, as the arena's own Jedi has.
        _ => {
            return player_sheet(class).map(|sheet| sim::combat::Sheet {
                faction: sim::combat::sheet::factions::PLAYER,
                ..sheet
            });
        }
    };
    let mut sheet = kjk_game::arena::sheet();
    for (hand, row) in rows
        .split(',')
        .filter(|row| !row.is_empty())
        .enumerate()
        .take(2)
    {
        sheet.weapons[hand] = player_sheet(&format!("soldier@{row}"))?.weapons[0];
    }
    if let Some(feat) = feat {
        let row = match feat {
            "blast" => feats::POWER_BLAST[0],
            "rapid" => feats::RAPID_SHOT[0],
            "sniper" => feats::SNIPER_SHOT[0],
            "sneak" => {
                sheet.feats = sheet.feats.with(feats::SNEAK_ATTACK[0]);
                return Ok(sheet);
            }
            _ => {
                return Err(format!(
                    "--class {class}: +blast, +rapid, +sniper or +sneak"
                ));
            }
        };
        sim::combat::picks::Picks::choose(&mut sheet, 0, row);
    }
    Ok(sheet)
}

/// Whether `--class` names a sheet the test character can play: `soldier`,
/// `jedi` or `master`, with or without a Jedi Defense tier, and with no
/// weapon picked by `@ROW`.
fn kit_class(class: &str) -> bool {
    !class.contains('@') && matches!(class.split(':').next(), Some("soldier" | "jedi" | "master"))
}

/// `sheet` holding what the test character holds (`persona::Made::Kit`):
/// the Jedi's lightsaber in the right hand and nothing in the left. The
/// sheet's own weapons are a pair the game refuses, such as a blaster
/// pistol beside a vibroblade. The items the character is given replace
/// these weapons once the world is made.
fn kit_sheet(sheet: sim::combat::Sheet) -> sim::combat::Sheet {
    sim::combat::Sheet {
        weapons: [sim::combat::Sheet::dev_jedi().weapons[0], None],
        ..sheet
    }
}

/// The sheet `--class` names: `soldier`, `jedi` or `master`, after a colon
/// the Jedi Defense tier it has instead of its own (`jedi:3`), and after an
/// `@` the weapon (a `baseitems.2da` row) its first hand holds instead: a
/// blaster with the same numbers (`soldier@77`, a blaster rifle), a melee
/// weapon with a vibroblade's (1d10, slashing; `jedi@5`, a vibroblade).
pub(crate) fn player_sheet(class: &str) -> Result<sim::combat::Sheet, String> {
    // The duels' saber fighter (`saber_verbs::jedi`): `duelist` one saber
    // with every single-blade style, `@dual` two, `@staff` a staff; built
    // with the probes, which hold the duels.
    #[cfg(not(feature = "probes"))]
    if class.starts_with("duelist") {
        return Err(format!(
            "--class {class}: duelist needs the `probes` feature"
        ));
    }
    #[cfg(feature = "probes")]
    if let Some(set) = class.strip_prefix("duelist") {
        use sim::combat::saber::Style;
        let style = match set {
            "" => Style::Medium,
            "@dual" => Style::Dual,
            "@staff" => Style::Staff,
            _ => {
                return Err(format!(
                    "--class {class}: duelist, duelist@dual or duelist@staff"
                ));
            }
        };
        return Ok(crate::saber_verbs::jedi(
            crate::saber_verbs::weapons_for(style),
            100,
        ));
    }
    let usage = || {
        format!(
            "--class {class}: soldier, droid, jedi or master, then :0 to :3 for its Jedi Defense, \
             then @ and a blaster's or melee weapon's baseitems.2da row"
        )
    };
    let (class, blaster) = match class.split_once('@') {
        Some((class, row)) => {
            let row = row.parse::<u16>().map_err(|_| usage())?;
            let delivery = sim::combat::Delivery::of_base_item(row)
                .filter(|delivery| delivery.ranged() || *delivery == sim::combat::Delivery::Melee)
                .ok_or_else(usage)?;
            (class, Some((row, delivery)))
        }
        None => (class, None),
    };
    let (name, defence) = match class.split_once(':') {
        Some((name, tier)) => (
            name,
            Some(
                tier.parse::<usize>()
                    .ok()
                    .filter(|t| *t <= 3)
                    .ok_or_else(usage)?,
            ),
        ),
        None => (class, None),
    };
    let mut sheet = match name {
        "soldier" => sim::combat::Sheet::dev_soldier(),
        "droid" => sim::combat::Sheet {
            race: sim::combat::sheet::races::DROID,
            ..sim::combat::Sheet::dev_soldier()
        },
        "jedi" => sim::combat::Sheet::dev_jedi(),
        "master" => {
            let mut sheet = sim::combat::Sheet::dev_jedi();
            // Advanced Throw Lightsaber (`spells.2da` row 4).
            sheet.powers.insert(4);
            sheet
        }
        _ => return Err(usage()),
    };
    if let Some((row, delivery)) = blaster {
        let weapon = sheet.weapons[0].as_mut().ok_or_else(usage)?;
        if delivery.ranged() {
            weapon.base_item = row;
            weapon.delivery = delivery;
            weapon.reach_m = sim::combat::Weapon::reach_of(row);
            weapon.build = sim::combat::Weapon::build_of(row);
        } else {
            use sim::combat::sheet::{damage_types, feats};
            *weapon = sim::combat::Weapon::plain(
                row,
                1,
                10,
                (2, 2),
                damage_types::SLASHING,
                [
                    feats::PROFICIENCY_MELEE,
                    feats::WEAPON_FOCUS_MELEE,
                    feats::WEAPON_SPEC_MELEE,
                ],
            );
        }
    }
    Ok(match defence {
        Some(tier) => by_hand::with_defence(sheet, tier),
        None => sheet,
    })
}
