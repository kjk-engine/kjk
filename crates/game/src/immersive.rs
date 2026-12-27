//! The Immersive conversation style in play ("Conversation Style" on the
//! Interface page, or `kjk --conversation-style`). It changes only what this
//! player's own screen shows, so partners of a co-op session may each have
//! their own style, and a recording replays the same with either.
//!
//! - `dialogue_view` tells it each frame how the conversation stands
//!   (`Immersive::follow`), and takes from it how far the line and the
//!   replies are faded in (`ui::screens::subtitles::Clock`).
//! - The HUD fades out as a conversation starts and in again as it ends
//!   (`Immersive::dimmed`, `ui_view`).
//! - While a line plays, the mouse is held and turns the view a little to
//!   the sides, and so does the right stick (`look`). The view swings back
//!   when the player lets go. While the replies are up, the pointer is free
//!   to pick one (`Immersive::holds_mouse`, `sim_host::grab_cursor`).
//! - The camera stands over the player's shoulder, or looks through the
//!   player's own eyes when the player plays in first person
//!   (`immersive_camera`). The view key changes between them in the middle of
//!   a conversation too.
//! - Barks near the player are subtitles too (`bark_view`).
//!
//! A computer's screen is the same in both styles.

use bevy::input::mouse::AccumulatedMouseMotion;
use bevy::prelude::*;
use bevy::window::{CursorOptions, PrimaryWindow};
use ui::draw::ConversationStyle;
use ui::screens::subtitles::Clock;
use ui::vm::{DialogView, ImmersiveView, SpokenView};

use crate::pad::{PadFeel, Pads};
use crate::settings::MouseFeel;
use crate::sim_host::{grabbed, mouse_look};

/// The environment variable that plays one run in the conversation style it
/// names, `original` or `immersive`, whatever the options hold. `kjk
/// --conversation-style` sets it. The settings file is not changed.
pub const STYLE_VAR: &str = "KJK_CONVERSATION_STYLE";

/// How long the HUD takes to fade out as a conversation starts, and in
/// again as it ends (seconds).
const HUD_S: f32 = 0.25;
/// How far the player looks to a side and up or down while a line plays
/// (degrees).
const LOOK: Vec2 = Vec2::new(20.0, 10.0);
/// How long the view stays turned after the mouse last moved, and how long
/// it takes to follow the mouse or the stick and to swing back (seconds).
const LOOK_KEPT_S: f32 = 0.5;
const LOOK_TURN_S: f32 = 0.12;

/// How the conversation on this player's screen stands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Talk {
    #[default]
    None,
    /// At a computer, whose screen is the same in both styles.
    Computer,
    /// A line plays.
    Line,
    /// The replies are up.
    Replies,
}

/// What the style keeps from frame to frame.
#[derive(Resource, Default)]
pub(crate) struct Immersive {
    /// Whether the style is in use.
    pub on: bool,
    talk: Talk,
    /// How far the HUD is faded out.
    dimmed: f32,
    clock: Clock,
    /// Where the player looks to while a line plays (yaw to the left, pitch
    /// down), how long since the mouse asked for it, and how far the view is
    /// turned.
    aim: Vec2,
    still_s: f32,
    pub look: Vec2,
}

/// The style in use: the one `STYLE_VAR` names, else the option's.
fn style(ui: &ui::vm::ViewModel) -> ConversationStyle {
    static FORCED: std::sync::LazyLock<Option<String>> =
        std::sync::LazyLock::new(|| std::env::var(STYLE_VAR).ok());
    let chosen = (FORCED.as_ref()).or_else(|| ui.settings.get(ConversationStyle::SETTING));
    chosen.map_or_else(ConversationStyle::default, |value| {
        ConversationStyle::named(value)
    })
}

impl Immersive {
    /// Takes how the conversation stands this frame, `seconds` after the
    /// last.
    pub fn follow(&mut self, ui: &ui::vm::ViewModel, talk: Talk, seconds: f32) {
        self.on = style(ui) == ConversationStyle::Immersive;
        self.talk = talk;
        let step = seconds / HUD_S;
        let covered = matches!(talk, Talk::Line | Talk::Replies);
        self.dimmed = (self.dimmed + if covered { step } else { -step }).clamp(0.0, 1.0);
    }

    /// The conversation as this frame shows it, none in the Original style
    /// (`Clock::step`).
    pub fn shown(
        &mut self,
        view: Option<&DialogView>,
        line: Option<SpokenView>,
        taken: Option<u8>,
        seconds: f32,
    ) -> Option<ImmersiveView> {
        if !self.on {
            self.clock = Clock::default();
            return None;
        }
        let shown = self.clock.step(view, line, taken, seconds);
        let any = view.is_some() || shown.line.is_some() || shown.answered.is_some();
        any.then_some(shown)
    }

    /// Whether a conversation shows, at a computer or not.
    pub fn talking(&self) -> bool {
        self.talk != Talk::None
    }

    /// How far the HUD is faded out, from 0 to 1. `None` where a
    /// conversation covers it at once, as in the Original style and at a
    /// computer.
    pub fn dimmed(&self) -> Option<f32> {
        (self.on && self.talk != Talk::Computer).then_some(self.dimmed)
    }

    /// Whether a player in first person looks through the own eyes in a
    /// conversation too.
    pub fn through_eyes(&self) -> bool {
        self.on && self.talk != Talk::Computer
    }

    /// Whether the mouse looks around in the conversation instead of moving
    /// a pointer. `None` where the conversation leaves the pointer free
    /// throughout.
    pub fn holds_mouse(&self) -> Option<bool> {
        self.on.then_some(self.talk == Talk::Line)
    }

    /// Turns the view for `seconds` while a line plays, and back when the
    /// player lets go. `mouse` is how far the mouse turned it (degrees, to
    /// the left and down) and `stick` how far the right stick is pushed the
    /// same ways, from -1 to 1.
    fn turn(&mut self, mouse: Vec2, stick: Vec2, seconds: f32) {
        self.still_s = if mouse == Vec2::ZERO {
            self.still_s + seconds
        } else {
            0.0
        };
        let listens = self.holds_mouse() == Some(true);
        self.aim = if listens && self.still_s <= LOOK_KEPT_S {
            (self.aim + mouse).clamp(-LOOK, LOOK)
        } else {
            Vec2::ZERO
        };
        let to = if listens && stick != Vec2::ZERO {
            (stick * LOOK).clamp(-LOOK, LOOK)
        } else {
            self.aim
        };
        let by = 1.0 - (-seconds / LOOK_TURN_S).exp();
        self.look = self.look.lerp(to, by);
    }
}

pub(crate) struct ImmersivePlugin;

impl Plugin for ImmersivePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Immersive>()
            .add_systems(Update, look.before(crate::ui_view::Stepped));
    }
}

/// Turns the view a little with the mouse or the right stick while a line
/// plays, and back (`Immersive::turn`).
fn look(
    mut immersive: ResMut<Immersive>,
    motion: Option<Res<AccumulatedMouseMotion>>,
    (mouse_feel, pad_feel): (Option<Res<MouseFeel>>, Option<Res<PadFeel>>),
    cursors: Query<&CursorOptions, With<PrimaryWindow>>,
    pads: Pads,
    time: Res<Time>,
) {
    let mouse = mouse_look(
        motion.as_deref(),
        mouse_feel.as_deref(),
        grabbed(cursors.iter()),
    );
    let stick: Vec2 = pads.iter().map(|(_, sticks)| sticks.right).sum();
    let inverted = pad_feel.is_some_and(|feel| feel.invert);
    let down = if inverted { stick.y } else { -stick.y };
    immersive.turn(
        Vec2::new(-mouse.x, mouse.y),
        Vec2::new(-stick.x, down),
        time.delta_secs(),
    );
}

/// The style's probes (`kjk sim probes --only "immersive conversation"`):
/// how far the view turns while a line plays, and how the HUD and the
/// replies fade.
#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    use sim::probe::check;
    const SECONDS: f32 = 1.0 / 60.0;
    let style = |talk| Immersive {
        on: true,
        talk,
        ..Immersive::default()
    };
    // Half a second with the mouse on its way, then a second and a half
    // without.
    let turned = |talk| {
        let mut immersive = style(talk);
        let mut run = |mouse, frames| {
            (0..frames).for_each(|_| immersive.turn(mouse, Vec2::ZERO, SECONDS));
            immersive.look
        };
        [run(Vec2::new(-3.0, 1.0), 30), run(Vec2::ZERO, 90)]
    };
    let [far, back] = turned(Talk::Line);
    let [replies, _] = turned(Talk::Replies);
    let mut ui = ui::vm::ViewModel::default();
    let mut faded = |name: &str| {
        let setting = ConversationStyle::SETTING.to_string();
        ui.settings.insert(setting, name.to_string());
        let mut immersive = Immersive::default();
        [Talk::Line, Talk::Computer, Talk::None].map(|talk| {
            immersive.follow(&ui, talk, HUD_S / 2.0);
            immersive.dimmed()
        })
    };
    let huds = [faded("immersive"), faded("original")];
    let offer = DialogView {
        replies: vec![b"1. Yes.".to_vec(), b"2. No.".to_vec()],
        ..DialogView::default()
    };
    let mut clock = Clock::default();
    clock.step(Some(&offer), None, None, SECONDS);
    clock.step(None, None, Some(1), SECONDS);
    let shown = clock.step(None, None, None, 0.3);
    let left = shown.answered.map(|(_, opacity)| opacity);
    vec![
        (
            "the view turns while a line plays, and swings back",
            check(
                far.distance(Vec2::new(-LOOK.x, LOOK.y)) < 1.0
                    && back.length() < 0.1
                    && replies == Vec2::ZERO,
                format!("turned {far}, then {back} when let go, and {replies} at the replies"),
            ),
        ),
        (
            "the HUD fades with a conversation in the Immersive style only",
            check(
                huds == [[Some(0.5), None, Some(0.0)], [None; 3]],
                format!("a line, a computer and play, Immersive and Original: {huds:?}"),
            ),
        ),
        (
            "the reply taken stays while the others fade out",
            check(
                left == Some(vec![0.0, 1.0]),
                format!("0.3 seconds after the second of two was taken: {left:?}"),
            ),
        ),
    ]
}
