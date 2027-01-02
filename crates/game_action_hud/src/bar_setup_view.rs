//! The action bar setup screen's view (`ui::screens::action_bar::ActionBar`).
//! While the screen is open, the view holds the bar of the party member the
//! menu shows, and everything that member can put on it
//! (`sim::combat::bar::assignable`). The icons, names and counts are the
//! ones the HUD and the power wheel show (`hud::setup_slots`,
//! `hud::bar_entry`).
//!
//! The screen's edits go to the host as `sim::action::Action::Bar`
//! (`edit_of`). The host refuses an edit for a member this player does not
//! dress, as it refuses equipping one.

use bevy::prelude::*;
use kjk_game::hud_api::{
    ActiveRules, BAR, OwnSeat, PresentedSnapshot, Prompts, SceneSwap, Ui, UiStepped,
};
use sim::Snapshot;
use sim::combat::bar::{Content, Rules};
use sim::combat::items::Shelf;
use ui::intent::BarContent;
use ui::screens::tab::Page;
use ui::vm::BarSetupView;

use crate::bar_hud::{Stock, bar_description, bar_entry, chosen_items, laid_kit, setup_slots};
use crate::bar_view::Means;
use crate::pick_view::Picking;

pub struct BarSetupViewPlugin;

impl Plugin for BarSetupViewPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, show.before(UiStepped));
    }
}

/// The screen's name for `content`.
fn named(content: Content) -> BarContent {
    match content {
        Content::Power(row) => BarContent::Power(row),
        Content::Item(shelf) => BarContent::Item(shelf as u8),
        Content::Mine => BarContent::Mine,
        Content::Feat(line) => BarContent::Feat(line as u8),
        Content::Stealth => BarContent::Stealth,
        Content::Device(row) => BarContent::Device(row),
    }
}

/// The name the info box uses for each kind of item, by `Shelf`. No line of
/// either game names these kinds, so these are kjk's own words.
const KIND_NAMES: [&str; 5] = [
    "Medpacs",
    "Stims",
    "Energy shields",
    "Grenades",
    "Wrist launcher",
];

/// What the info box says of a kind of item after the item's name, when the
/// character carries two or more different items of the kind. It names the
/// keyboard's way and the controller's way to choose (`pick_view`): the
/// item steps, which the player may bind elsewhere, by their names.
const CHOOSE_ANOTHER: &str = "Hold the slot's key and turn the mouse wheel to choose another \
    one. On a controller, hold the slot's buttons and press Previous item or Next item (left \
    or right on the D-pad by default).";

/// Makes `entry`, which shows the item that a kind's slot uses now, tell of
/// the kind instead: the kind's name as its title, then a sentence that
/// names the item the slot uses, how to choose another one when the
/// character carries `several` different items of the kind, and the item's
/// own description.
fn told_as_kind(entry: &mut ui::vm::WheelEntry, shelf: Shelf, several: bool) {
    let item = std::mem::replace(&mut entry.name, KIND_NAMES[shelf as usize].into());
    let mut told = Vec::new();
    if !item.is_empty() {
        told.extend_from_slice(b"The slot uses ");
        told.extend_from_slice(&item);
        told.push(b'.');
    }
    if several {
        if !told.is_empty() {
            told.push(b' ');
        }
        told.extend_from_slice(CHOOSE_ANOTHER.as_bytes());
    }
    if !entry.description.is_empty() {
        if !told.is_empty() {
            told.extend_from_slice(b"\n\n");
        }
        told.append(&mut entry.description);
    }
    entry.description = told;
}

/// The screen's view of the character `means` describes. `picking` holds
/// the item picks this player asked for that the host has not taken yet.
fn view(
    ui: &mut Ui,
    (snapshot, level, active): (&Snapshot, &sim::Level, Option<&ActiveRules>),
    (means, rules): (&Means, &Rules),
    picking: Option<&Picking>,
    prompts: &Prompts,
) -> BarSetupView {
    let identity = (means.me, &means.sheet, means.fighter);
    let (chosen, counts) = chosen_items(snapshot, identity, level.scripts(), picking);
    let mine = laid_kit(snapshot, level, (&means.sheet, means.fighter), active);
    let stock = Stock {
        chosen: &chosen,
        mine: mine.as_ref(),
        devices: &means.devices,
    };
    let labels = BAR
        .iter()
        .map(|key| {
            prompts
                .bound_label(*key)
                .unwrap_or(ui::vm::KeyLabel::default())
        })
        .collect();
    let mut view = BarSetupView {
        who: means.me.0,
        slots: setup_slots(ui, means, (stock, &counts), labels),
        keys: BAR.iter().map(|key| prompts.raw_key(*key)).collect(),
        contents: (means.sheet.bar.slots().iter())
            .map(|content| content.map(named))
            .collect(),
        ..BarSetupView::default()
    };
    // The slots a controller does not reach are left out while it plays
    // (`BarSlot::unreached`), and keep what they hold.
    for (slot, key) in view.slots.iter_mut().zip(BAR) {
        slot.unreached = !prompts.reaches(key);
    }
    for content in &means.assignable {
        let mut entry = bar_entry(ui, *content, means, stock);
        entry.description = bar_description(ui, *content, &means.sheet, stock);
        if let Content::Item(shelf) = content {
            let several = counts[*shelf as usize] >= 2;
            told_as_kind(&mut entry, *shelf, several);
        }
        let name = named(*content);
        match content {
            Content::Power(row) => {
                let hidden = means.sheet.bar.hidden(&means.sheet, rules, *row);
                view.powers.push((name, entry, hidden));
            }
            Content::Feat(_) => view.feats.push((name, entry)),
            _ => view.items.push((name, entry)),
        }
    }
    view
}

/// Fills the view-model's bar setup while the screen is open, for the party
/// member the menu shows. The dump's `bar_setup` fact holds what it shows.
#[allow(clippy::type_complexity)]
pub(crate) fn show(
    ui: Option<ResMut<Ui>>,
    (presented, own, swap, picking, active): (
        Option<Res<PresentedSnapshot>>,
        Option<Res<OwnSeat>>,
        Option<Res<SceneSwap>>,
        Option<Res<Picking>>,
        Option<Res<ActiveRules>>,
    ),
    prompts: Prompts,
    mut facts: ResMut<console::DumpFacts>,
) {
    let Some(mut ui) = ui else {
        return;
    };
    let ui = &mut *ui;
    let open = ui.stack.has(ui::screens::action_bar::ActionBar::NAME);
    let seen = presented.zip(own).zip(swap).filter(|_| open);
    let shown = seen.and_then(|((presented, own), swap)| {
        let snapshot = presented.0.current();
        let who = ui.vm.party.get(ui.vm.viewed)?.id;
        let body = snapshot.entities.iter().find(|entity| entity.id.0 == who)?;
        // Only the player's own body has picks the host has not taken yet.
        let own_body = snapshot.body(own.0).is_some_and(|mine| mine.id == body.id);
        let picking = picking.as_deref().filter(|_| own_body);
        crate::bar_view::with_bar_of(snapshot, body, &swap.level, |means, rules| {
            view(
                ui,
                (snapshot, &swap.level, active.as_deref()),
                (means, rules),
                picking,
                &prompts,
            )
        })
    });
    ui.vm.bar_setup = shown;
    if facts.wanted() {
        let fact = ui.vm.bar_setup.as_ref().map(|view| {
            let entry = |content: &BarContent, entry: &ui::vm::WheelEntry| {
                let name = String::from_utf8_lossy(&entry.name).into_owned();
                (
                    format!("{content:?}"),
                    entry.icon.clone(),
                    name,
                    entry.count,
                )
            };
            let powers: Vec<_> = (view.powers.iter())
                .map(|(content, shown, hidden)| (entry(content, shown), hidden))
                .collect();
            let others = |list: &[(BarContent, ui::vm::WheelEntry)]| {
                let entries = list.iter().map(|(content, shown)| entry(content, shown));
                entries.collect::<Vec<_>>()
            };
            serde_json::json!({
                "who": view.who,
                "slots": view.slots.iter().map(|slot| slot.icon.clone()).collect::<Vec<_>>(),
                "keys": view.keys,
                "powers": powers,
                "feats": others(&view.feats),
                "items": others(&view.items),
            })
        });
        facts
            .0
            .insert("bar_setup".into(), fact.unwrap_or(serde_json::Value::Null));
    }
}
