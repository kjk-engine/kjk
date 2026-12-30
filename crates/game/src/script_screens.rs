//! The screens the games' scripts open for this player (the GUI natives,
//! `sim::notice::Screen`, from the host), opened over whatever is open:
//!
//! - not a store (`OpenStore`): `merchant` opens it when the trade is in
//!   the snapshot; nor pazaak (`PlayPazaak`): `pazaak_view` follows the
//!   snapshot's match;
//! - the upgrade bench (`ShowUpgradeScreen`), at its choice of kind; TSL's
//!   with item creation (`workbench_view`) there, or at the workbench when
//!   upgrading is disabled; TSL's lab station (`ShowChemicalUpgradeScreen`)
//!   at its own screen;
//! - level-up (`ShowLevelUpGUI`): the character's next level in its class
//!   (a companion's from its template, else the class made in creation,
//!   else the first);
//! - party selection (`ShowPartySelectionGUI`, or the table the host
//!   tells when the party screen opens in play, asked with
//!   `Action::ShowParty`): each available companion's portrait and name
//!   from its template; the message box (its strref), the fall;
//! - a movie (`PlayMovie`, TSL's `PlayMovieQueue`): it plays over
//!   everything (`movie_view`);
//! - a tutorial window (`ShowTutorialWindow`: its row's pages, unless this
//!   player's "Tutorial Popups" option is off) and TSL's datapad
//!   (`DisplayDatapad`: its item's words), a message box of pages;
//! - the galaxy map (`ShowGalaxyMap`): the planets it shows from
//!   `planetary.2da`, the host's to travel from (I30 P6);
//! - the credits (`StartCreditSequence`, `credits.2da`);
//! - the game over (`EndGame` without its death screen): the main menu, or
//!   the credits' end when they roll.
//!
//! The credits and the game over wait for the movies before them.
//!
//! Level-up waits a frame for the character's view (`character`).

use std::sync::Arc;

use bevy::prelude::*;
use sim::InternId;
use sim::notice::{NPCS, Roster, Screen};
use space_api::{ShownText, UniverseCatalog};
use ui::assets::GuiAssets;
use ui::draw::Textures;
use ui::screens::action_bar::ActionBar;
use ui::screens::tab::Page;
use ui::skin::Source;
use ui::vm::{
    CharacterView, CompanionView, GalaxyView, LevelUpView, MapSite, PartySelectionView, PicksView,
    PlanetView,
};

use crate::character::Made;
use crate::ui_view::{Ui, UiIntents};

/// Screens the host opened for this player, not yet open.
#[derive(Resource, Default)]
pub struct Shown(pub Vec<Screen>);

/// Runs once the screens that the host asked for are open.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct Opened;

pub struct ScriptScreensPlugin;

impl Plugin for ScriptScreensPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Shown>()
            .init_resource::<crate::movie_view::Movies>()
            .add_systems(
                Update,
                (
                    crate::ui_view::fall.before(crate::character::Viewed),
                    open.in_set(Opened)
                        .after(crate::character::Viewed)
                        .before(crate::ui_view::Stepped),
                ),
            );
    }
}

/// A screen as the console's `ui script` names it (as a host would send
/// it): `upgrade`, `levelup`, `debugterminal`, `party` (no companions: `ui open party` in
/// play shows the host's table), `death`, `credits`, `end`, `box <strref>`,
/// `movie <name>`, `tutorial <row>`, `datapad <item template>`,
/// `galaxy <planet> [<available> <selectable> [<site>...]]` (rows by
/// commas: `galaxy 3 1,3,4 3,4`; else the planet alone, selectable; the
/// sites by the ids of their records).
pub fn parse(words: &[&str]) -> Option<Screen> {
    let rows = |listed: &str| -> Option<u32> {
        listed.split(',').try_fold(0u32, |bits, row| {
            Some(bits | 1u32.checked_shl(row.trim().parse().ok()?)?)
        })
    };
    Some(match words {
        ["upgrade"] => Screen::Upgrade { item: None },
        ["levelup"] => Screen::LevelUp,
        ["debugterminal"] => Screen::DebugTerminal,
        ["party"] => Screen::PartySelection(Roster::default()),
        ["death"] => Screen::Death,
        ["end"] => Screen::End,
        ["credits"] => Screen::Credits,
        ["box", strref] => Screen::MessageBox {
            strref: strref.parse().ok()?,
        },
        ["movie", name] => Screen::movie(name),
        ["tutorial", row] => Screen::Tutorial {
            row: row.parse().ok()?,
        },
        ["datapad", template] => Screen::Datapad {
            template: template.to_string(),
        },
        ["galaxy", planet, offered @ ..] => {
            let planet: u8 = planet.parse().ok()?;
            let (available, selectable, sites) = match offered {
                [] => {
                    let alone = 1u32.checked_shl(u32::from(planet))?;
                    (alone, alone, &[][..])
                }
                [available, selectable, sites @ ..] => (rows(available)?, rows(selectable)?, sites),
                _ => return None,
            };
            Screen::GalaxyMap {
                planet: Some(planet),
                available,
                selectable,
                sites: sites.iter().map(|site| InternId::of(site)).collect(),
            }
        }
        _ => return None,
    })
}

/// The screens a bench a script opened shows, while one is open.
const BENCHES: [&str; 3] = ["workbench", "chemical", "upgrade_select"];

/// The screen's name among the UI's.
fn name(screen: Screen) -> String {
    match screen {
        Screen::Store { .. } => "store".into(),
        Screen::Upgrade { .. } => "upgrade_select".into(),
        Screen::Workbench(bench) if bench.lab => "chemical".into(),
        Screen::Workbench(bench) if bench.upgrade => "upgrade_select".into(),
        Screen::Workbench(_) => "workbench".into(),
        Screen::LevelUp => "levelup".into(),
        Screen::PartySelection(_) => "party".into(),
        Screen::Death => "death".into(),
        // The game over opens none of its own (`open`).
        Screen::End | Screen::Credits => "credits".into(),
        Screen::MessageBox { strref } => format!("message_box:{strref}"),
        Screen::Movie { .. } => "movie".into(),
        Screen::GalaxyMap { .. } => "galaxymap".into(),
        Screen::Pazaak => "pazaak".into(),
        Screen::Tutorial { .. } | Screen::Datapad { .. } => "pages".into(),
        // No screen of its own yet: `open` warns of it.
        Screen::SwoopUpgrade => "swoopupgrade".into(),
        Screen::DebugTerminal => crate::debug_terminal::SCREEN.into(),
        // `crate::mod_screens` shows it.
        Screen::OfMod(_) => ui::screens::mod_screen::ModScreen::NAME.into(),
    }
}

/// The label of the `tutorial.2da` row both games show as a swoop race
/// starts, and the line of both games' talk tables that tells it to a
/// controller's player: "Press <abutton> to accelerate and shift gears. Use
/// the left thumbstick to avoid obstacles and hit accelerator pads." The
/// row's own line names the mouse's left button and the movement keys.
const SWOOP_RACE: &str = "start_swoop_race";
const SWOOP_RACE_PAD: u32 = 41877;

/// A tutorial window's pages: its `tutorial.2da` row's `Message_PC0` to
/// `Message_PC2` (K1's `Message0` to `2`) that have words. While a
/// controller plays (`pad`), the swoop race's row is the controller's line
/// (`SWOOP_RACE_PAD`). Its A button is the race's gear shift, so its token
/// is written as the minigame's shoot key, which shows the button bound to
/// Attack (`pad::Prompts::token`).
fn tutorial(assets: &mut GuiAssets, row: u8, pad: bool) -> Vec<Vec<u8>> {
    let row = usize::from(row);
    let race = assets.cell("tutorial", row, "label").as_deref() == Some(SWOOP_RACE);
    if let Some(line) = assets
        .text(Source::Campaign, SWOOP_RACE_PAD)
        .filter(|_| pad && race)
    {
        // The line stays in the game's code page: only the token changes.
        let (from, to) = (b"<abutton>".as_slice(), b"<MGshoot>".as_slice());
        let at = line.windows(from.len()).position(|part| part == from);
        let line = match at {
            Some(at) => [&line[..at], to, &line[at + from.len()..]].concat(),
            None => line,
        };
        return vec![line];
    }
    (0..3)
        .filter_map(|n| {
            assets
                .cell_text("tutorial", row, &format!("message_pc{n}"))
                .or_else(|| assets.cell_text("tutorial", row, &format!("message{n}")))
        })
        .filter(|words| !words.is_empty())
        .collect()
}

/// The character's next level in its class (a companion's, from its
/// template; else the class made in creation; else the first), from its
/// own scores and ranks now (the host's level is taken from those, its
/// items and effects left out).
pub(crate) fn level_up(me: &CharacterView, made: &Made) -> LevelUpView {
    let (class, picks) = me.next_level.clone().unwrap_or_else(|| {
        let class = me.class_row.or(made.0.as_ref().map(|made| made.class));
        (class.unwrap_or(0), PicksView::default())
    });
    LevelUpView {
        who: me.id,
        class,
        level: me.level.saturating_add(1),
        abilities: me.own_abilities,
        skills: me.own_skills,
        unspent: me.unspent,
        picks,
    }
}

const PLANETARY: &str = "planetary";

/// The words that a record gives, in the code page of the game.
fn words(assets: &mut GuiAssets, shown: &ShownText) -> Vec<u8> {
    words_or(shown, |line| assets.text(Source::Campaign, line))
}

/// The same, where `line` finds a line of the talk table.
pub(crate) fn words_or(shown: &ShownText, line: impl FnOnce(u32) -> Option<Vec<u8>>) -> Vec<u8> {
    match shown {
        ShownText::Text(text) => fmt_odyssey::written_bytes(text),
        ShownText::Line(number) => line(*number).unwrap_or(Vec::new()),
    }
}

/// The site `id` of the star systems as the galaxy map shows it, beside the
/// planets. Its model and its picture are those of its planet's look. A planet
/// without a picture has the one that the game itself gives to a place without.
fn site(assets: &mut GuiAssets, universe: &UniverseCatalog, id: InternId) -> Option<PlanetView> {
    let site = universe.site(id)?;
    let entry = site.record.galaxy_map.as_ref()?;
    let look = universe.look_of_site(site).map(|look| &look.record);
    let plain = match assets.game {
        vfs::Game::Kotor2 => "gal_m478_2",
        _ => "whitetarget",
    };
    let icon = look.and_then(|look| look.icon.as_deref()).unwrap_or(plain);
    Some(PlanetView {
        row: 0,
        site: Some(MapSite {
            id: site.name.clone(),
            at: entry.at,
        }),
        tag: format!("LBL_Planet_{}", site.name),
        name: match universe.site_name(site) {
            Some(name) => words(assets, name),
            None => Vec::new(),
        },
        description: words(assets, &entry.description),
        model: look.and_then(|look| look.model.clone()),
        icon: Some(icon.to_ascii_lowercase()),
        selectable: true,
    })
}

/// The galaxy map's planets (`planetary.2da` rows): those `available`, each
/// `selectable` or not (bit n: row n), opened on `current`. The name, the model
/// and the picture that a mod writes into the records of the star systems come
/// before those of the table. The `sites` of the star systems come after the
/// planets.
fn galaxy(
    assets: &mut GuiAssets,
    current: Option<u8>,
    (available, selectable): (u32, u32),
    (universe, sites): (&UniverseCatalog, &[InternId]),
    host: bool,
) -> GalaxyView {
    let mut planets: Vec<PlanetView> = (0..assets.rows(PLANETARY))
        .filter(|row| Screen::has_planet(available, *row))
        .filter_map(|row| {
            let number = u8::try_from(row).ok()?;
            let own = universe.map_row(number);
            // A mod's planet has its words in the cells themselves.
            let name = match own.and_then(|own| own.name.as_ref()) {
                Some(name) => words(assets, name),
                None => (assets.cell_text_or_written(PLANETARY, row, "name")).unwrap_or(Vec::new()),
            };
            Some(PlanetView {
                row: number,
                site: None,
                tag: assets.cell_as_written(PLANETARY, row, "guitag")?,
                name,
                description: assets
                    .cell_text_or_written(PLANETARY, row, "description")
                    .unwrap_or(Vec::new()),
                model: (own.and_then(|own| own.model.clone()))
                    .or_else(|| assets.cell(PLANETARY, row, "model")),
                icon: (own.and_then(|own| own.icon.as_ref()))
                    .map(|icon| icon.to_ascii_lowercase())
                    .or_else(|| assets.cell(PLANETARY, row, "icon")),
                selectable: Screen::has_planet(selectable, row),
            })
        })
        .collect();
    let sites = sites.iter().filter_map(|id| site(assets, universe, *id));
    planets.extend(sites);
    let buttons = (0..assets.rows(PLANETARY))
        .filter_map(|row| assets.cell_as_written(PLANETARY, row, "guitag"))
        .collect();
    GalaxyView {
        planets,
        buttons,
        current,
        host,
    }
}

/// The party selection screen's table: each available companion's
/// portrait and name, by its template; its figure in what it wears now
/// (the table's), else what its template starts with. Its portrait is the
/// one the facts of its template name (`template_facts`, which are the
/// party table's kept creature where it keeps one), else its template
/// file's. Its portrait and figure follow its alignment
/// (`alignment_look`): its creature's as the table tells it, else, for a
/// companion never made, its template's.
fn party(
    assets: &mut GuiAssets,
    roster: &Roster,
    template_facts: &dyn Fn(&str) -> Option<std::sync::Arc<sim::module::ObjectData>>,
) -> PartySelectionView {
    let numbers = |bits: u16| -> Vec<u8> {
        (0..NPCS)
            .filter(|npc| Roster::has(bits, *npc))
            .map(|npc| npc as u8)
            .collect()
    };
    let choices = sim::script::party_choice::of_roster(roster);
    let companions = (0..NPCS)
        .map(|npc| {
            let template = roster.template(npc)?;
            let facts = template_facts(template);
            let alignment = roster
                .good_evil(npc)
                .or_else(|| Some(facts.as_ref()?.sheet?.good_evil));
            let step = alignment.map_or(0, |good_evil| {
                crate::alignment_look::in_game(assets.game, good_evil).step
            });
            let row = facts.as_ref().and_then(|facts| facts.portrait);
            Some(CompanionView {
                portrait: assets.creature_portrait(template, row, step),
                appearance: assets.appearance_of(template),
                good_evil: alignment,
                armour: match roster.worn(npc) {
                    Some(worn) => worn.map(str::to_string),
                    None => assets.armour_of(template),
                },
                name: assets
                    .template_name(template, fmt_odyssey::ResType::UTC)
                    .unwrap_or_else(|| template.as_bytes().to_vec()),
                // A forced companion is refused by the screen before this
                // is read, so only an open companion may be moved.
                selectable: choices.iter().any(|&(at, choice)| {
                    usize::from(at) == npc && choice == sim::script::party_choice::Choice::Open
                }),
            })
        })
        .collect();
    // The campaign's own layout's companion buttons (KOTOR 1's nine).
    let slots = assets
        .layout("partyselection")
        .or_else(|_| assets.layout(&ui::skin::moved("partyselection")))
        .map_or(NPCS, |gui| {
            gui.controls
                .iter()
                .filter(|control| control.tag.starts_with("BTN_NPC"))
                .count()
        });
    PartySelectionView {
        slots,
        companions,
        opening: roster.opening(),
        forced: numbers(roster.forced),
        open: roster.open,
        cancel: roster.cancel,
        change: party_change(assets.game, roster.refusal),
    }
}

/// KOTOR 2's talk-table lines for a party the screen opened in play may
/// not change: "You are unable to change your party at this time.", "You
/// cannot change your party while in combat." and "You cannot change your
/// party members while someone is unconscious."
const UNABLE_TO_CHANGE: u32 = 108_426;
const CHANGE_IN_COMBAT: u32 = 126_692;
const CHANGE_UNCONSCIOUS: u32 = 126_693;

/// KOTOR 1's talk-table lines for the same, as its map page shows them:
/// "That function is unavailable at this time.", "You must rejoin your
/// party first." and "That cannot be done while there are enemies
/// nearby."
const K1_UNAVAILABLE: u32 = 38_451;
const K1_REJOIN: u32 = 38_452;
const K1_ENEMIES_NEAR: u32 = 38_462;

/// Whether the party selection screen may change the party, as the host's
/// refusal says (`sim::notice::Refusal`), with `game`'s own line for the
/// reason.
fn party_change(game: vfs::Game, refusal: Option<sim::notice::Refusal>) -> ui::vm::PartyChange {
    use sim::notice::Refusal;
    use ui::vm::PartyChange;
    let k1 = game == vfs::Game::Kotor1;
    match refusal {
        None => PartyChange::May,
        Some(Refusal::LookOnly) => PartyChange::LookOnly,
        Some(Refusal::Unescapable) if k1 => PartyChange::Refused(K1_UNAVAILABLE),
        Some(Refusal::Unescapable) => PartyChange::Refused(UNABLE_TO_CHANGE),
        Some(Refusal::Combat) => PartyChange::Refused(CHANGE_IN_COMBAT),
        Some(Refusal::Unconscious) => PartyChange::Refused(CHANGE_UNCONSCIOUS),
        Some(Refusal::Apart) => PartyChange::Refused(K1_REJOIN),
        Some(Refusal::Foes) => PartyChange::Refused(K1_ENEMIES_NEAR),
    }
}

/// The credits: each `credits.2da` row's block of names, then, in a build
/// with DLSS, NVIDIA's (its licence: the SDK credited in the credits).
pub(crate) fn credits(assets: &mut GuiAssets) -> Vec<Vec<u8>> {
    (0..assets.rows("credits"))
        .filter_map(|row| assets.cell_text("credits", row, "name"))
        .chain(cfg!(dlss).then(|| ui::strings::bytes(ui::strings::DLSS_CREDITS)))
        .collect()
}

/// The open bench, the settings, and the presented snapshot and scene the
/// screens are told from.
type InPlay<'w> = (
    ResMut<'w, crate::workbench_view::OpenBench>,
    Option<Res<'w, crate::settings::Settings>>,
    Option<Res<'w, crate::sim_host::PresentedSnapshot>>,
    Option<Res<'w, crate::sim_host::SceneSwap>>,
);

#[derive(Default)]
struct OpenState {
    party_was_open: bool,
    in_game_was: bool,
    page_was: u8,
    bench_was_open: bool,
    credits_rolled: bool,
}

fn open(
    (mut commands, mut shown): (Commands, ResMut<Shown>),
    made: Res<Made>,
    (mut ui, mut of_mods): (ResMut<Ui>, ResMut<crate::mod_screens::ModScreens>),
    mut movies: ResMut<crate::movie_view::Movies>,
    (showing, own, mut intents): (
        Option<Res<crate::movie_view::Showing>>,
        Option<Res<crate::sim_host::OwnSeat>>,
        ResMut<UiIntents>,
    ),
    (mut bench, settings, presented, swap): InPlay,
    (prompts, mut state): (crate::pad::Prompts, Local<OpenState>),
) {
    if own.is_none() {
        *state = OpenState::default();
    }
    let ui = &mut *ui;
    // A page's tokens: the scripts' and the player's as a line's
    // (`dialogue_view::said`), and the controls' as this player binds them.
    let filled = |pages: Vec<Vec<u8>>| -> Vec<Vec<u8>> {
        let Some(presented) = presented.as_ref() else {
            return pages;
        };
        let snapshot = presented.0.current();
        let seat = own.as_ref().map_or(sim::Seat(0), |own| own.0);
        let fill = crate::dialogue_view::Fill {
            told: &snapshot.talk,
            pc: sim::persona::of(&snapshot.personas, seat),
        };
        let bar = swap
            .as_ref()
            .and_then(|swap| crate::cast::body_sheet(snapshot, seat, &swap.level))
            .map(|(_, sheet)| sheet.bar);
        let token = |token: &str| prompts.token(token, bar.as_ref());
        pages
            .iter()
            .map(|page| crate::dialogue_view::said_with(page, fill, &token))
            .collect()
    };
    let party_shown = shown
        .0
        .iter()
        .any(|screen| matches!(screen, Screen::PartySelection(_)));
    let mut waiting = Vec::new();
    let showing = showing.is_some_and(|showing| showing.0);
    for screen in std::mem::take(&mut shown.0) {
        match screen {
            Screen::Movie { .. } => {
                if screen.rolls_credits() {
                    state.credits_rolled = true;
                }
                movies.0.extend(crate::movie_view::Queued::of(&screen));
                continue;
            }
            // This player's "Tutorial Popups" option off: none comes up.
            Screen::Tutorial { .. } if settings.as_ref().is_some_and(|s| !s.tutorials()) => {
                continue;
            }
            Screen::Tutorial { row } => {
                let Some(assets) = ui.assets.as_mut() else {
                    waiting.push(screen);
                    continue;
                };
                ui.vm.pages = filled(tutorial(assets, row, prompts.pad()));
                ui.vm.pages_datapad = false;
                ui.stack.close("pages");
            }
            Screen::Datapad { ref template } => {
                let Some(assets) = ui.assets.as_mut() else {
                    waiting.push(screen);
                    continue;
                };
                let words = assets.item(template).map(|item| item.description);
                ui.vm.pages = filled(words.into_iter().collect());
                ui.vm.pages_datapad = true;
                ui.stack.close("pages");
            }
            // After the movies before them (Taris's fall, then the menu).
            Screen::Credits | Screen::End
                if showing || !movies.0.is_empty() || ui.assets.is_none() =>
            {
                waiting.push(screen);
                continue;
            }
            Screen::Credits => {
                state.credits_rolled = true;
                if let Some(assets) = ui.assets.as_mut() {
                    ui.vm.credits = credits(assets);
                }
            }
            // Credits rolling, or waiting to, take the player there.
            Screen::End => {
                let won = state.credits_rolled
                    || waiting.contains(&Screen::Credits)
                    || ui.stack.has("credits");
                if won {
                    // Won: the main menu stands the game's end there next.
                    commands.queue(crate::menu_figure::note_won);
                }
                if !waiting.contains(&Screen::Credits) && !ui.stack.has("credits") {
                    state.credits_rolled = false;
                    info!(target: "ui", "the game is over");
                    intents.0.push(ui::intent::Intent::Session(
                        ui::intent::SessionIntent::ToMenu,
                    ));
                }
                continue;
            }
            Screen::GalaxyMap {
                planet,
                available,
                selectable,
                ref sites,
            } => {
                let Some(assets) = ui.assets.as_mut() else {
                    waiting.push(screen);
                    continue;
                };
                // The host is seat 0 (I30 P4); alone, the player is.
                let host = own.as_ref().is_none_or(|own| own.0 == sim::Seat(0));
                let universe = swap.as_ref().map(|swap| Arc::clone(swap.level.universe()));
                let universe = universe.unwrap_or_else(Default::default);
                ui.vm.galaxy = Some(galaxy(
                    assets,
                    planet,
                    (available, selectable),
                    (&universe, sites),
                    host,
                ));
                // A map shown again opens anew.
                ui.stack.close("galaxymap");
            }
            Screen::PartySelection(ref roster) => {
                let Some(assets) = ui.assets.as_mut() else {
                    waiting.push(screen);
                    continue;
                };
                // The facts of a companion's template: its portrait, and
                // the alignment of a companion never made.
                let template_facts = |template: &str| {
                    let level = &swap.as_ref()?.level;
                    level.template(sim::module::ObjectKind::Creature, template)
                };
                ui.vm.party_selection = Some(party(assets, roster, &template_facts));
                // The table told for the screen a player opened: it is
                // open already.
                if !roster.open && ui.stack.has("party") {
                    continue;
                }
                ui.stack.close("party");
            }
            Screen::Store { .. } | Screen::Pazaak => continue,
            Screen::OfMod(news) => {
                of_mods.wishes.push(crate::mod_screens::Wish::Host(news));
                continue;
            }
            // Told again after a breakdown or an item made: the bench open
            // moves its stock.
            Screen::Workbench(ref told) => {
                let Some(assets) = ui.assets.as_ref() else {
                    waiting.push(screen);
                    continue;
                };
                let again = bench.0.is_some() && BENCHES.iter().any(|open| ui.stack.has(open));
                bench.told(assets, told, again);
                if again {
                    continue;
                }
            }
            Screen::LevelUp => {
                let Some(me) = &ui.vm.character else {
                    waiting.push(screen);
                    continue;
                };
                ui.vm.levelup = Some(level_up(me, &made));
            }
            _ => {}
        }
        // A bench for one item opens on its slots.
        let name = match screen {
            Screen::Upgrade { item: Some(item) }
            | Screen::Workbench(sim::notice::Bench {
                item: Some(item),
                upgrade: true,
                ..
            }) if ui
                .vm
                .upgrades
                .iter()
                .any(|upgradable| upgradable.id == item) =>
            {
                format!("upgrade:{item}")
            }
            _ => name(screen),
        };
        info!(target: "ui", screen = %name, "a script opens");
        if !ui.stack.open(&name, &ui.vm) {
            warn!(target: "ui", screen = %name, "no such screen");
        }
    }
    shown.0 = waiting;
    if !BENCHES.iter().any(|open| ui.stack.has(open)) {
        bench.0 = None;
        ui.vm.workbench = None;
    }
    // The bench a script showed (its list, or one item's slots) closed: the
    // host lets what that script deferred after showing it run, as both
    // games' pause under it ends.
    let bench_open = BENCHES.iter().any(|open| ui.stack.has(open)) || ui.stack.has("upgrade");
    if state.bench_was_open && !bench_open {
        intents.0.push(ui::intent::Intent::Game(
            ui::intent::GameAction::ScreenClosed,
        ));
    }
    state.bench_was_open = bench_open;
    // The party screen a player opened in play asks the host for the
    // table; closed, the table told is let go.
    let party_open = ui.stack.has("party");
    if party_open && !state.party_was_open && !party_shown {
        intents
            .0
            .push(ui::intent::Intent::Game(ui::intent::GameAction::ShowParty));
    }
    if !party_open {
        ui.vm.party_selection = None;
    }
    state.party_was_open = party_open;
    // An in-game screen opening runs the game's screen script on the host,
    // as KOTOR runs it each time its in-game screens come up.
    let in_game = IN_GAME.iter().any(|screen| ui.stack.has(screen));
    if in_game && !state.in_game_was {
        intents.0.push(ui::intent::Intent::Game(
            ui::intent::GameAction::ScreenOpened,
        ));
    }
    state.in_game_was = in_game;
    // The page shown, as it shows, turns or closes: the host runs the
    // game's screen-change script on it (`GetSubScreenID`).
    let page = PAGES
        .iter()
        .find(|(screen, _)| ui.stack.has(screen))
        .map_or(0, |(_, page)| *page);
    if page != state.page_was {
        intents
            .0
            .push(ui::intent::Intent::Game(ui::intent::GameAction::SubScreen(
                page,
            )));
    }
    state.page_was = page;
}

/// The in-game GUI's pages by their `SUBSCREEN_ID_*` (both games'
/// `nwscript.nss`: `CGuiInGame`'s page plus one). The action bar setup is
/// kjk's own page under the abilities' tab, so scripts read it as the
/// abilities page.
const PAGES: [(&str, u8); 9] = [
    ("equip", 1),
    ("inventory", 2),
    ("character", 3),
    ("abilities", 4),
    (ActionBar::NAME, 4),
    ("map", 5),
    ("journal", 6),
    ("options_in_game", 7),
    ("messages", 8),
];

/// The in-game screens (KOTOR's in-game GUI): the menu's pages and the
/// party screen.
const IN_GAME: [&str; 10] = [
    "equip",
    "inventory",
    "character",
    "abilities",
    ActionBar::NAME,
    "messages",
    "map",
    "journal",
    "options_in_game",
    "party",
];
