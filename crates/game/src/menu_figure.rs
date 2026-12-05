//! Who stands on the main menu, by what was played last (`docs/UI.md`,
//! "The main menu").
//!
//! - A KOTOR 1 game: Malak (`mainmenu`), on KOTOR 2's screens in KOTOR 1's
//!   colours.
//! - A KOTOR 2 game: the Sith Lord of the story so far, in its own colours.
//!   KOTOR 2 keeps a number for it outside its saves, taken from the
//!   story's global `GBL_MAIN_SITH_LORD`, and stands that model there:
//!   0 Sion (`mainmenu01`, set in `001EBO` `a_bet3m4` and `101PER` `101awake`,
//!   and default), 1 `mainmenu02` (which TSLRCM replaces with Nihilus and
//!   the dancing Twi'leks and Cannok and sets in `k_align_movie` once
//!   `GBL_GAME_COMPLETE > 2`), 2 Nihilus (`mainmenu03`, set in
//!   `k_align_movie` when `GBL_GAME_COMPLETE <= 2`), 3 Kreia (`mainmenu04`,
//!   set in `262TEL` `atrend3` for light or neutral), 4 the player's own
//!   dark-side character on an empty stage (`mainmenu05`, set in `262TEL`
//!   `atrend3` for dark side), and 5 `mainmenu06` (Nihilus with the dancing
//!   Twi'leks and Cannok, set by vanilla `k_align_movie` once
//!   `GBL_GAME_COMPLETE > 2`); any other number Sion. After a game won,
//!   the player's own character stands there after a dark-side end and
//!   Kreia after a light-side one.
//! - KOTOR 2's completion count persists across playthroughs in
//!   `played.json` (`tsl_completed`, matching `GameCompleted` in
//!   `swkotor2.ini`) and seeds `GBL_GAME_COMPLETE` on new KOTOR 2 games.
//!
//! What was played last is the newer of the newest save (a player's own,
//! or a copy of a host's it received) and the note every machine keeps of
//! the module it last played, how its game was won, and the completion
//! count (`saves::Played`): a guest who never saves is kept up to date too.
//! The story's number is the newest save's of that game (its story, else
//! its world: a host's copies carry no story). With nothing played, KOTOR 1's.

use std::path::Path;

use bevy::prelude::World;
use saves::{Meta, Played, Story, Winner};
use vfs::Game;

/// KOTOR 1's main menu model: Malak.
const MALAK: &str = "mainmenu";
/// KOTOR 2's menu models by the lord's number (`GBL_MAIN_SITH_LORD`).
const LORDS: [&str; 6] = [
    "mainmenu01",
    "mainmenu02",
    "mainmenu03",
    "mainmenu04",
    "mainmenu05",
    "mainmenu06",
];
const LORD_GLOBAL: &str = "GBL_MAIN_SITH_LORD";
pub const GAME_COMPLETE_GLOBAL: &str = "GBL_GAME_COMPLETE";
const SION: usize = 0;
const KREIA: usize = 3;
/// The player's own character, on `LORDS[EXILE]`'s empty stage.
const EXILE: usize = 4;
/// Names a menu model to stand there whatever the saves say (a screen's
/// check, a screenshot).
const OVERRIDE: &str = "KJK_MENU_FIGURE";

/// The player's character as it stands on the menu: its `appearance.2da`
/// row, the armour it wears (none: its own clothes) and its alignment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exile {
    pub appearance: u16,
    pub armour: Option<String>,
    pub good_evil: u8,
}

/// What the main menu shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Figure {
    /// The menu model, in the campaign's data.
    pub model: String,
    /// Stands on the model's empty stage (`mainmenu05`).
    pub exile: Option<Exile>,
}

/// Where a KOTOR 2 game stands, as the menu reads it.
struct Progress {
    /// The story's `GBL_MAIN_SITH_LORD`, where a save of it tells it.
    lord: Option<i32>,
    /// The player's character from the newest KOTOR 2 save, for `mainmenu05`
    /// once `262TEL` `atrend3` sets `GBL_MAIN_SITH_LORD = 4`.
    exile: Option<Exile>,
    /// The player's own character as the game was won.
    won: Option<Winner>,
}

/// The game played last; none before any was.
pub fn newest_campaign() -> Option<Game> {
    let root = crate::save_view::folder()?;
    let listing = saves::list(&root);
    let saved = listing.saves.first().map(|(id, meta)| {
        let game = game_of(meta, saves::read_story(&root, id).as_ref());
        (meta.saved, Some(game))
    });
    let played = played(&root).map(|played| (played.saved, Game::from_key(&played.game)));
    [saved, played]
        .into_iter()
        .flatten()
        .max_by_key(|(when, _)| *when)
        .and_then(|(_, game)| game)
}

/// The note of what was last played here (`saves::read_played`). A note
/// that does not read is told in the log and moved aside, and the menu goes
/// on as if nothing was played.
fn played(root: &Path) -> Option<Played> {
    saves::read_played(root)
        .inspect_err(|why| bevy::log::warn!(target: "saves", %why, "the note of what was played does not read"))
        .ok()
        .flatten()
}

/// A save's game: its meta's, else its story's, else the install its module
/// is in.
pub(crate) fn game_of(meta: &Meta, story: Option<&Story>) -> Game {
    meta.game
        .as_deref()
        .or(story.map(|story| story.game.as_str()))
        .and_then(Game::from_key)
        .unwrap_or_else(|| crate::installs::game_of_module(&crate::discover(), &meta.module))
}

/// The menu of `campaign` as what was played of it last leaves it.
pub fn of(campaign: Game) -> Figure {
    if let Ok(model) = std::env::var(OVERRIDE)
        && !model.is_empty()
    {
        return Figure { model, exile: None };
    }
    match campaign {
        Game::Kotor2 => {
            let root = crate::save_view::folder();
            lord(root.as_deref().and_then(progress))
        }
        _ => Figure {
            model: MALAK.into(),
            exile: None,
        },
    }
}

/// Where the KOTOR 2 game played last here stands: the newer of its newest
/// save and the note of what was played (a guest's game, a game won).
fn progress(root: &Path) -> Option<Progress> {
    let listing = saves::list(root);
    let saved = listing.saves.iter().find_map(|(id, meta)| {
        let story = saves::read_story(root, id);
        (game_of(meta, story.as_ref()) == Game::Kotor2).then_some((id, meta, story))
    });
    let (lord, exile) = saved.as_ref().map_or((None, None), |(id, _, story)| {
        save_progress(root, id, story.as_ref())
    });
    let played = played(root).filter(|played| Game::from_key(&played.game) == Some(Game::Kotor2));
    match (played, saved) {
        (Some(played), saved)
            if saved
                .as_ref()
                .is_none_or(|(_, meta, _)| played.saved >= meta.saved) =>
        {
            Some(Progress {
                lord,
                exile,
                won: played.won,
            })
        }
        (_, Some(_)) => Some(Progress {
            lord,
            exile,
            won: None,
        }),
        (_, None) => None,
    }
}

/// The story's `GBL_MAIN_SITH_LORD` and player character in save `id`: from
/// its story, else from its world.
fn save_progress(root: &Path, id: &str, story: Option<&Story>) -> (Option<i32>, Option<Exile>) {
    let find = |numbers: &std::collections::BTreeMap<String, i32>| {
        numbers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(LORD_GLOBAL))
            .map(|(_, number)| *number)
    };
    match story {
        Some(story) => {
            let lord = find(&story.globals.numbers);
            let exile = story
                .party
                .iter()
                .find(|character| character.seat == Some(0))
                .or_else(|| {
                    story
                        .party
                        .iter()
                        .find(|character| character.seat.is_some())
                })
                .and_then(|character| {
                    let seat = character.seat?;
                    let armour = story.items.get(&format!("player{seat}")).and_then(|items| {
                        items
                            .iter()
                            .find(|item| item.slot == Some(sim::inventory::slots::BODY))
                            .map(|item| item.template.clone())
                    });
                    Some(Exile {
                        appearance: character.appearance,
                        armour,
                        good_evil: character.alignment,
                    })
                });
            (lord, exile)
        }
        None => match saves::read(root, id) {
            Ok((save, _)) => {
                let lord = find(&save.script.numbers);
                let seat = sim::Seat(0);
                let exile =
                    sim::persona::dressed(&save.snapshot, seat).map(|(appearance, armour)| Exile {
                        appearance,
                        armour,
                        good_evil: save
                            .snapshot
                            .own(seat)
                            .and_then(|own| own.sheet.as_ref())
                            .map_or(sim::combat::sheet::NEUTRAL, |sheet| sheet.good_evil),
                    });
                (lord, exile)
            }
            Err(why) => {
                bevy::log::info!(target: "ui", %why, "the main menu reads no story from a save");
                (None, None)
            }
        },
    }
}

/// KOTOR 2's menu for `progress`.
fn lord(progress: Option<Progress>) -> Figure {
    let (nth, exile) = match progress {
        None => (SION, None),
        Some(Progress {
            won: Some(winner), ..
        }) => {
            let dark = sim::combat::sheet::side(winner.alignment) == sim::combat::sheet::Side::Dark;
            if dark {
                (
                    EXILE,
                    Some(Exile {
                        appearance: winner.appearance,
                        armour: winner.armour,
                        good_evil: winner.alignment,
                    }),
                )
            } else {
                (KREIA, None)
            }
        }
        Some(progress) => {
            let nth = progress
                .lord
                .and_then(|number| usize::try_from(number).ok())
                .filter(|nth| *nth < LORDS.len())
                .unwrap_or(SION);
            let exile = (nth == EXILE).then_some(progress.exile).flatten();
            (nth, exile)
        }
    };
    let model = match nth {
        // The empty stage without a character to stand on it: Sion's.
        EXILE if exile.is_none() => LORDS[SION],
        nth => LORDS[nth],
    };
    Figure {
        model: model.into(),
        exile,
    }
}

/// How many times KOTOR 2 has been completed on this machine (`played.json`).
fn current_tsl_completed() -> u32 {
    crate::save_view::folder()
        .as_deref()
        .and_then(played)
        .map_or(0, |played| played.tsl_completed)
}

fn game_complete_globals(campaign: Option<Game>, completed: u32) -> Vec<(String, i32)> {
    if campaign == Some(Game::Kotor2) && completed > 0 {
        vec![(
            GAME_COMPLETE_GLOBAL.into(),
            i32::from(completed.min(i8::MAX as u32) as i8),
        )]
    } else {
        Vec::new()
    }
}

/// Script globals seeded on a new interactive game of `campaign`.
pub fn new_game_globals(campaign: Option<Game>) -> Vec<(String, i32)> {
    if campaign == Some(Game::Kotor2) {
        game_complete_globals(campaign, current_tsl_completed())
    } else {
        Vec::new()
    }
}

/// Keeps `played` as what was last played here.
fn keep(played: &Played) {
    let written = crate::save_view::folder()
        .ok_or_else(|| "no folder for saves here".to_string())
        .and_then(|root| saves::write_played(&root, played));
    if let Err(why) = written {
        bevy::log::warn!(target: "saves", %why, "what was played is not kept");
    }
}

/// Notes module `module` of game `game` (its key) as what is played here,
/// hosting or joined.
pub fn note_played(game: &str, module: &str) {
    keep(&Played {
        game: game.into(),
        module: module.into(),
        saved: saves::now(),
        won: None,
        tsl_completed: current_tsl_completed(),
    });
}

/// Notes the game played here won, with this player's own character as it
/// ended (its seat's in the presented world), hosting or joined.
pub fn note_won(world: &mut World) {
    let Some(seat) = world
        .get_resource::<crate::sim_host::OwnSeat>()
        .map(|own| own.0)
    else {
        return;
    };
    let Some(presented) = world.get_resource::<crate::sim_host::PresentedSnapshot>() else {
        return;
    };
    let snapshot = presented.0.current();
    let Some(place) = snapshot.place.as_ref() else {
        return;
    };
    let won = sim::persona::dressed(snapshot, seat).map(|(appearance, armour)| Winner {
        appearance,
        armour,
        alignment: snapshot
            .own(seat)
            .and_then(|own| own.sheet.as_ref())
            .map_or(sim::combat::sheet::NEUTRAL, |sheet| sheet.good_evil),
    });
    let prev = current_tsl_completed();
    let tsl_completed = if Game::from_key(&place.game) == Some(Game::Kotor2) {
        prev.saturating_add(1)
    } else {
        prev
    };
    bevy::log::info!(target: "saves", game = place.game, "the game won is kept for the main menu");
    keep(&Played {
        game: place.game.clone(),
        module: place.module.clone(),
        saved: saves::now(),
        won,
        tsl_completed,
    });
}

#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    use sim::probe::check;

    let sample_exile = |good_evil: u8| Exile {
        appearance: 91,
        armour: Some("a_robe_01".into()),
        good_evil,
    };

    let defaults = {
        let got = lord(None);
        let want = Figure {
            model: "mainmenu01".into(),
            exile: None,
        };
        check(got == want, format!("{got:?}"))
    };

    let indices = {
        let mut mismatch = None;
        for (value, expected) in [
            (0, "mainmenu01"),
            (1, "mainmenu02"),
            (2, "mainmenu03"),
            (3, "mainmenu04"),
            (5, "mainmenu06"),
            (-1, "mainmenu01"),
            (6, "mainmenu01"),
        ] {
            let got = lord(Some(Progress {
                lord: Some(value),
                exile: None,
                won: None,
            }));
            let want = Figure {
                model: expected.into(),
                exile: None,
            };
            if got != want {
                mismatch = Some(format!(
                    "GBL_MAIN_SITH_LORD={value}: got {got:?}, want {want:?}"
                ));
                break;
            }
        }
        check(
            mismatch.is_none(),
            mismatch.unwrap_or_else(|| "0..=5 and out-of-range fallback matched".into()),
        )
    };

    let dark_exile = {
        let exile = sample_exile(15);
        let got = lord(Some(Progress {
            lord: Some(4),
            exile: Some(exile.clone()),
            won: None,
        }));
        let want = Figure {
            model: "mainmenu05".into(),
            exile: Some(exile),
        };
        check(got == want, format!("{got:?}"))
    };

    let missing_exile = {
        let got = lord(Some(Progress {
            lord: Some(4),
            exile: None,
            won: None,
        }));
        let want = Figure {
            model: "mainmenu01".into(),
            exile: None,
        };
        check(got == want, format!("{got:?}"))
    };

    let won_ends = {
        let dark = Winner {
            appearance: 92,
            armour: Some("a_robe_x02".into()),
            alignment: 10,
        };
        let got_dark = lord(Some(Progress {
            lord: Some(2),
            exile: None,
            won: Some(dark.clone()),
        }));
        let want_dark = Figure {
            model: "mainmenu05".into(),
            exile: Some(Exile {
                appearance: dark.appearance,
                armour: dark.armour,
                good_evil: dark.alignment,
            }),
        };

        let light = Winner {
            appearance: 93,
            armour: None,
            alignment: 90,
        };
        let got_light = lord(Some(Progress {
            lord: Some(2),
            exile: None,
            won: Some(light),
        }));
        let want_light = Figure {
            model: "mainmenu04".into(),
            exile: None,
        };
        check(
            got_dark == want_dark && got_light == want_light,
            format!("dark={got_dark:?}, light={got_light:?}"),
        )
    };

    let globals_seed = {
        let k1 = game_complete_globals(Some(Game::Kotor1), 5);
        let none = game_complete_globals(None, 5);
        let zero = game_complete_globals(Some(Game::Kotor2), 0);
        let three = game_complete_globals(Some(Game::Kotor2), 3);
        let clamped = game_complete_globals(Some(Game::Kotor2), 999);
        check(
            k1.is_empty()
                && none.is_empty()
                && zero.is_empty()
                && three == vec![("GBL_GAME_COMPLETE".into(), 3)]
                && clamped == vec![("GBL_GAME_COMPLETE".into(), 127)],
            format!("three={three:?}, clamped={clamped:?}"),
        )
    };

    vec![
        ("defaults_to_sion_before_anything_is_played", defaults),
        (
            "maps_gbl_main_sith_lord_indices_and_out_of_range_fallback",
            indices,
        ),
        (
            "dark_side_exile_from_save_shows_on_mainmenu05_before_winning",
            dark_exile,
        ),
        ("missing_exile_for_slot_4_falls_back_to_sion", missing_exile),
        ("won_game_selects_dark_exile_or_light_kreia", won_ends),
        (
            "game_complete_globals_seeds_kotor2_with_i8_clamp",
            globals_seed,
        ),
    ]
}
