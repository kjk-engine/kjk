//! Feat attacks from the player's side (`sim::combat::picks`). In play with
//! no screen, conversation or movie up, the next-feat key moves on the feat
//! the weapon in hand carries (`Action::NextFeat`). An action bar slot that
//! holds a feat attack chooses it (`bar_view`, `Action::Feat`). Either way a
//! label over the slot names the feat attack now in use
//! (`pick_view::Picking::say`). The HUD shows the one in use (`hud`).

use bevy::prelude::*;
use sim::action::Action;
use sim::combat::picks::{Picks, Shown};
use sim::notice::Notice;

use kjk_game::hud_api::{
    Actions, BarUse, HudEventsDispatched, KeyAction, MovieShowing as Showing, Outgoing, OwnSeat,
    PresentedSnapshot, ReplyInput, SceneSwap, Ui, body_sheet, input_busy, words,
};

use crate::pick_view::{LabelOn, Picking};

pub struct FeatViewPlugin;

impl Plugin for FeatViewPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, feat_choice.after(HudEventsDispatched));
    }
}

#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn feat_choice(
    (actions, bar_use): (Option<Res<Actions>>, Option<Res<BarUse>>),
    // `leader_view::Busy` but the screens, which this names words with.
    (replies, showing): (Option<Res<ReplyInput>>, Option<Res<Showing>>),
    presented: Option<Res<PresentedSnapshot>>,
    own: Option<Res<OwnSeat>>,
    swap: Option<Res<SceneSwap>>,
    (outgoing, picking, ui): (
        Option<ResMut<Outgoing>>,
        Option<ResMut<Picking>>,
        Option<ResMut<Ui>>,
    ),
    time: Res<Time<Real>>,
) {
    let busy = input_busy(ui.as_deref(), replies.as_deref(), showing.as_deref());
    let next_feat = actions
        .as_ref()
        .is_some_and(|actions| actions.pressed(KeyAction::NextFeat));
    let style_key = actions
        .as_ref()
        .is_some_and(|actions| actions.pressed(KeyAction::SaberStyle));
    // The feat attack a bar slot chose this frame; `bar_view` sent it.
    let chosen = bar_use.and_then(|bar_use| {
        bar_use.actions.iter().find_map(|action| match action {
            Action::Feat { line, .. } => Some(*line),
            _ => None,
        })
    });
    if busy || (!next_feat && !style_key && chosen.is_none()) {
        return;
    }
    let (
        Some(presented),
        Some(own),
        Some(swap),
        Some(mut outgoing),
        Some(mut picking),
        Some(mut ui),
    ) = (presented, own, swap, outgoing, picking, ui)
    else {
        return;
    };
    let snapshot = presented.0.current();
    let Some((body, mut sheet)) = body_sheet(snapshot, own.0, &swap.level) else {
        return;
    };
    // A double blade with one lit fights as a single blade: its style is
    // its feat.
    let Some(hand) = body
        .fighter
        .as_ref()
        .filter(|fighter| !fighter.saber.second_off)
        .map(|fighter| fighter.hand)
    else {
        return;
    };
    // `[Saber style]` also cycles the unarmed martial style when bare-handed.
    let bare = sheet
        .weapons
        .get(usize::from(hand))
        .copied()
        .flatten()
        .is_none_or(|weapon| weapon.delivery == sim::combat::Delivery::Unarmed);
    if !next_feat && chosen.is_none() && !(style_key && bare) {
        return;
    }
    let changed = match chosen {
        Some(line) => Picks::set(&mut sheet, hand, line),
        None => Picks::next(&mut sheet, hand),
    };
    if !changed {
        return;
    }
    if chosen.is_none() {
        outgoing.0.push(Action::NextFeat { hand });
    }
    let said = match Picks::shown(&sheet, hand) {
        Some(Shown::Feat(row)) => ui
            .assets
            .as_mut()
            .and_then(|assets| assets.cell("feat", usize::from(row), "name"))
            .and_then(|strref| strref.parse().ok())
            .map(|strref| words(&Notice::Line(strref), Some(&mut ui))),
        _ => Some("No feat attack".to_string()),
    };
    if let Some(said) = said {
        picking.say(
            LabelOn::Feat,
            fmt_odyssey::code_page_bytes(&said),
            time.elapsed_secs(),
        );
    }
}
