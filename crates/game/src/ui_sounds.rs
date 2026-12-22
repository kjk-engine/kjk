//! KOTOR's interface sounds.
//!
//! - The screens' (`ui::intent::GuiSound`, `Frame::sounds`), each its
//!   `guisounds.2da` row's `soundresref` (the row found by its label), as
//!   K1's executable plays them: every button and list row (its controls
//!   are buttons) clicks `Clicked_Default`, a check box `Checkbox_Check`;
//!   the focus or the pointer coming to one `Entered_Default`; the first
//!   in-game screen opened `Fullscreen_Panel_Added`, the last closed
//!   `…_Removed`; the store's purchase `Inventory_Add`, sale
//!   `Inventory_Drop`; the equip screen's item worn `Inventory_Select`,
//!   taken off `Inventory_Drop`; and a party member come to a level
//!   `Level_Up_Notify` (the HUD's mark lit). Heard at once, alike
//!   everywhere, over a break or a movie too (`sound::Now`); the files read
//!   from the screens' install as first played, so the menu has them.
//!
//! - The journal (`guisounds.2da`): `Quest_New_Notify` (`gui_quest`) as a
//!   quest moves on, `Quest_Complete_Notify` (`gui_complete`) as it reaches
//!   an end entry (`progress`).
//! - A skill's use (K1's exe, as a creature plays the engine's animation):
//!   `gui_lockpick` for Security on a door or a container (`unlockdr`,
//!   `unlockcntr`), `gui_minedisarm` for disarming or recovering a mine,
//!   `gui_minearm` for setting one (`skills`).
//! - Pazaak (K1's exe, `mgs_*`): a main-deck card drawn, a side card
//!   played, the player's turn, a set and the match won or lost
//!   (`pazaak_view`).
//!
//! KOTOR's sounds are named `k1/<resref>` (`sound::load_kotor`).

use std::collections::BTreeMap;

use audio::Falloff;
use bevy::prelude::*;
use sim::{Presented, SimId};

use crate::sim_host::{PresentedSnapshot, view_ms};
use crate::sound::{Added, Cue, Cues, Now};
use crate::ui_view::Ui;
use ui::intent::GuiSound;

pub fn quest_new(tokens: &ui::tokens::UiTokens) -> &str {
    tokens.sound("quest-new")
}
pub fn quest_complete(tokens: &ui::tokens::UiTokens) -> &str {
    tokens.sound("quest-complete")
}
const LOCKPICK: &str = "gui_lockpick";
const MINE_DISARM: &str = "gui_minedisarm";
const MINE_ARM: &str = "gui_minearm";
pub fn pazaak_draw(tokens: &ui::tokens::UiTokens) -> &str {
    tokens.sound("pazaak-draw")
}
pub fn pazaak_side(tokens: &ui::tokens::UiTokens) -> &str {
    tokens.sound("pazaak-side")
}
pub fn pazaak_turn(tokens: &ui::tokens::UiTokens) -> &str {
    tokens.sound("pazaak-turn")
}
pub fn pazaak_set_won(tokens: &ui::tokens::UiTokens) -> &str {
    tokens.sound("pazaak-set-won")
}
pub fn pazaak_set_lost(tokens: &ui::tokens::UiTokens) -> &str {
    tokens.sound("pazaak-set-lost")
}
pub fn pazaak_match_won(tokens: &ui::tokens::UiTokens) -> &str {
    tokens.sound("pazaak-match-won")
}
pub fn pazaak_match_lost(tokens: &ui::tokens::UiTokens) -> &str {
    tokens.sound("pazaak-match-lost")
}

/// The active runtime UI tokens on `ui`, falling back to embedded defaults
/// when screen assets have not opened yet.
pub(crate) fn active_tokens(ui: Option<&Ui>) -> &ui::tokens::UiTokens {
    ui.and_then(|ui| ui.assets.as_ref())
        .map_or_else(|| ui::tokens::UiTokens::embedded().as_ref(), |a| a.tokens())
}

/// The engine's skill animations and the sound each plays.
const SKILLS: [(u16, &str); 5] = [
    (sim::locks::animations::DOOR, LOCKPICK),
    (sim::locks::animations::PLACEABLE, LOCKPICK),
    (sim::traps::animations::DISARM, MINE_DISARM),
    (sim::traps::animations::RECOVER, MINE_DISARM),
    (sim::traps::animations::SET, MINE_ARM),
];

/// An animation begun longer ago than this (ms) is not sounded: one seen
/// first on a load or a join.
const FRESH_MS: u64 = 500;

/// The resrefs this plays for the active `tokens`, for the bank.
pub fn resrefs(tokens: &ui::tokens::UiTokens) -> Vec<String> {
    let mut resrefs: Vec<String> = [
        quest_new(tokens),
        quest_complete(tokens),
        pazaak_draw(tokens),
        pazaak_side(tokens),
        pazaak_turn(tokens),
        pazaak_set_won(tokens),
        pazaak_set_lost(tokens),
        pazaak_match_won(tokens),
        pazaak_match_lost(tokens),
    ]
    .into_iter()
    .filter(|name| !name.is_empty())
    .map(str::to_string)
    .collect();
    resrefs.extend(SKILLS.iter().map(|(_, sound)| (*sound).to_string()));
    resrefs.sort();
    resrefs.dedup();
    resrefs
}

/// `resref` heard now, wherever the listener is, alike in both ears.
pub fn cue(presented: &Presented, resref: &str) -> Cue {
    Cue {
        falloff: Falloff::Unplaced,
        ..Cue::at(
            format!("k1/{resref}"),
            Vec3::ZERO,
            view_ms(presented) as f32,
        )
    }
}

/// System set containing the system that drains [`Heard`] and plays GUI sounds.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct UiSoundsPlayed;

pub struct UiSoundsPlugin;

impl Plugin for UiSoundsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Heard>().add_systems(
            Update,
            (
                skills,
                (level_up, screens.in_set(UiSoundsPlayed))
                    .chain()
                    .after(crate::ui_view::Stepped),
            ),
        );
    }
}

/// The screens' sounds this frame (`ui_view` gathers them).
#[derive(Resource, Default)]
pub struct Heard(pub Vec<GuiSound>);

/// A level-up mark lit where none was: `Level_Up_Notify`.
fn level_up(ui: Res<Ui>, mut heard: ResMut<Heard>, mut lit: Local<bool>) {
    let now = ui.vm.hud.is_some() && ui.vm.party.iter().any(|member| member.may_level);
    if now && !*lit {
        heard.0.push(GuiSound::LevelUp);
    }
    *lit = now;
}

/// What a sound's label names (`guisounds.2da`), read once per game, and each
/// sound's clip, read once per game.
#[derive(Default)]
pub(crate) struct Rows {
    game: Option<vfs::Game>,
    resrefs: BTreeMap<GuiSound, Option<String>>,
    /// The clips read, by resref. None for one that could not be read.
    clips: BTreeMap<String, Option<audio::Clip>>,
}

/// The screens' sounds, played now.
pub(crate) fn screens(
    mut ui: ResMut<Ui>,
    mut heard: ResMut<Heard>,
    (mut now, mut added): (ResMut<Now>, ResMut<Added>),
    mut rows: Local<Rows>,
) {
    if heard.0.is_empty() {
        return;
    }
    let Some(assets) = ui.assets.as_mut() else {
        heard.0.clear();
        return;
    };
    play(assets, heard.0.drain(..), (&mut now, &mut added), &mut rows);
}

/// `sounds` played now. Each sound's clip is read from `assets`' install
/// the first time it plays, and goes into the bank every time it plays.
/// The bank is made anew when a game starts or a save loads
/// (`sound::install`), so a clip put there only once, the first time it
/// played in the main menu, was gone in the game, and the buttons there
/// were silent.
pub(crate) fn play(
    assets: &mut ui::assets::GuiAssets,
    sounds: impl Iterator<Item = GuiSound>,
    (now, added): (&mut Now, &mut Added),
    rows: &mut Rows,
) {
    if rows.game != Some(assets.game) {
        rows.game = Some(assets.game);
        rows.resrefs.clear();
        rows.clips.clear();
    }
    for sound in sounds {
        let resref = rows
            .resrefs
            .entry(sound)
            .or_insert_with(|| guisound(assets, sound.label()));
        let Some(resref) = resref.clone() else {
            continue;
        };
        let clip = rows.clips.entry(resref.clone()).or_insert_with(|| {
            let clip = crate::sound::kotor_file(assets.resolver(), &resref)
                .map(|bytes| audio::Clip::kotor(&bytes))
                .and_then(Result::ok);
            if clip.is_none() {
                warn!(target: "sound", "interface sound {resref} not read");
            }
            clip
        });
        let Some(clip) = clip else {
            continue;
        };
        let name = format!("k1/{resref}");
        added.0.push((name.clone(), clip.clone()));
        now.0.push(name.into());
    }
}

/// The `soundresref` of `guisounds.2da`'s row labelled `label`.
fn guisound(assets: &mut ui::assets::GuiAssets, label: &str) -> Option<String> {
    const TABLE: &str = "guisounds";
    let row = (0..assets.rows(TABLE)).find(|&row| {
        assets
            .cell(TABLE, row, "label")
            .is_some_and(|cell| cell.eq_ignore_ascii_case(label))
    })?;
    assets
        .cell(TABLE, row, "soundresref")
        .map(|resref| resref.to_ascii_lowercase())
}

/// Clears queued UI sounds when the sound bank is replaced or torn down.
pub(crate) fn reset_bank(world: &mut World) {
    if let Some(mut heard) = world.get_resource_mut::<Heard>() {
        heard.0.clear();
    }
}

/// A skill's sound where its user is, once as its animation begins.
fn skills(
    presented: Option<Res<PresentedSnapshot>>,
    cues: Option<ResMut<Cues>>,
    mut heard: Local<BTreeMap<SimId, u64>>,
) {
    let (Some(presented), Some(mut cues)) = (presented, cues) else {
        heard.clear();
        return;
    };
    let current = presented.0.current();
    let now = current.time_ms;
    heard.retain(|_, since| now < since.saturating_add(10_000));
    for entity in &current.entities {
        let Some(acting) = entity.fighter.and_then(|fighter| fighter.acting) else {
            continue;
        };
        let Some((_, sound)) = SKILLS
            .iter()
            .find(|(animation, _)| *animation == acting.animation)
        else {
            continue;
        };
        if !acting.playing(now)
            || now.saturating_sub(acting.since) > FRESH_MS
            || heard.get(&entity.id) == Some(&acting.since)
        {
            continue;
        }
        heard.insert(entity.id, acting.since);
        cues.0.push(Cue {
            entity: Some(entity.id),
            ..Cue::at(
                format!("k1/{sound}"),
                Vec3::from_array(entity.position) / asset_ja::UNIT,
                acting.since as f32,
            )
        });
    }
}
