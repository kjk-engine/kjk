//! The cinematic conversation in `kjk play` (render side only: it reads the
//! presented snapshots' conversations, `Snapshot::talk`):
//!
//! - KOTOR's conversation screen (`ui::screens::dialog`, drawn by
//!   `ui_view`): the line, developer notes (`{…}`) left out and `<CUSTOMn>`
//!   tokens filled in, in the bottom bar while it plays, in the top bar
//!   with the replies below once it has played;
//! - the player's way through it (`ReplyInput`, sent by
//!   `sim_host::Controls`), as reone's: while the line plays, a left
//!   click anywhere, Enter or Space ends it (where the conversation allows
//!   it); on the player's turn, hovering or Up and Down highlight a reply,
//!   a click on one, Enter or Space takes the highlighted one, 1 to 9 take
//!   theirs. The pointer is free while the player is in a conversation; a
//!   screen open over it (the menu) takes the input instead;
//! - in a session of more than one seat, the reply highlighted pointed at
//!   (`Pick::Point`) and the names of the seats pointing at each reply
//!   beside it; any player driving a body answers, the first answer
//!   taking the line, but a guest only points at the replies the host
//!   takes (the story's, `dialogue::story`), drawn faded (I30 P6), and
//!   picking one in its own conversation asks the host in (R5);
//! - in such a session, the Leave row under the replies and its key (L
//!   unless rebound) while the player may leave (`leave`, R6): its own
//!   conversation ends, one it joined goes on without it;
//! - in such a session, the reply a player took shown in the bottom bar as
//!   "Name: words" before it runs (`Conversation::chosen`, issue 637); a
//!   click, Enter or Space skips it once it has shown a moment;
//! - this player's "Join nearby conversations" option, and whether a screen
//!   is open here, told to the host as they change and again each time
//!   this game joins it (`talk_options`, issue 636);
//! - the host's request card (R5, `ui::screens::dialog::Dialog::card`)
//!   while a guest asks it in, talking or not: Y lets the first in, N ends
//!   its conversation (unless rebound; `Action::Request`);
//! - a watching seat sees the conversation holding the party member its
//!   camera follows, else a party one (`shown`);
//! - the line's voice from its speaker (`Sound`, else `VO_ResRef`, as the
//!   install has them; KOTOR's MP3s behind a RIFF header are unwrapped),
//!   cued at the moment the line was shown; a line cut short silences it;
//! - the speaker's lips: its head (else its body, one made with its face,
//!   `mouth_clip`) plays its `talk` clip as sixteen mouth
//!   shapes spaced evenly over the clip, the line's LIP keys picking two
//!   and the blend between them as the voice goes (reone's reading),
//!   held at the first and last keys; the head rests when the line ends.
//!   A profile model can opt into the human speech rig in `speech`.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

use asset_odyssey::anim::AnimationIr;
use asset_odyssey::model::ModelIr;
use audio::{Channel, Clip};
use bevy::input::gamepad::GamepadButton;
use bevy::input::mouse::{MouseScrollUnit, MouseWheel};
use bevy::prelude::*;
use bevy::tasks::{IoTaskPool, Task, TaskPool, block_on, poll_once};
use fmt_odyssey::ResType;
use fmt_odyssey::dlg::Node;
use fmt_odyssey::lip::{self, Lip};
use fmt_odyssey::tlk::Tlk;
use script_ncs::vm::ObjectId;
use sim::action::Action;
use sim::script::dialogue::{Conversation, Pick, Told};
use sim::{Kind, SimId, Snapshot};
use ui::vm::{DialogView, RequestsView};
use vfs::resolver::Resolver;
use vfs::{Discovery, Game};

use crate::input_devices::{Echoes, Source};
use crate::lifecycle::Installer;
use crate::made::Made;
use crate::pad::{PadPresses, Prompts};
use crate::scene::{Animator, DormantCell, PrimaryScene, SceneModel};
use crate::settings::{Action as KeyAction, KeyMap};
use crate::sim_host::{AuthoritySnapshot, OwnSeat, PresentedSnapshot, SceneSwap, view_ms};
use crate::sound::{Added, Cue, Cues, Forget, Hush, HushAll};
use crate::ui_view::{Ui, UiOpen};

const DIGITS: [(KeyCode, KeyCode); 9] = [
    (KeyCode::Digit1, KeyCode::Numpad1),
    (KeyCode::Digit2, KeyCode::Numpad2),
    (KeyCode::Digit3, KeyCode::Numpad3),
    (KeyCode::Digit4, KeyCode::Numpad4),
    (KeyCode::Digit5, KeyCode::Numpad5),
    (KeyCode::Digit6, KeyCode::Numpad6),
    (KeyCode::Digit7, KeyCode::Numpad7),
    (KeyCode::Digit8, KeyCode::Numpad8),
    (KeyCode::Digit9, KeyCode::Numpad9),
];
pub(crate) const CONFIRM: [KeyCode; 3] = [KeyCode::Enter, KeyCode::NumpadEnter, KeyCode::Space];

/// What a press does in a conversation, as `Echoes` tells a press from its
/// echo: confirm (an answer, or a skip), leave, or a move of the highlight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reply {
    Confirm,
    Leave,
    Up,
    Down,
}

/// Whether the conversation screen reads `key` itself: a reply's number,
/// a key that picks the reply in focus or moves on the line (`CONFIRM`),
/// and the arrows that move the focus.
pub(crate) fn reads(key: KeyCode) -> bool {
    DIGITS
        .iter()
        .any(|(digit, pad)| key == *digit || key == *pad)
        || CONFIRM.contains(&key)
        || [KeyCode::ArrowUp, KeyCode::ArrowDown].contains(&key)
}

/// The player's way through the screen: whether it is in a conversation,
/// the reply highlighted, and an answer made and not yet sent
/// (`sim_host::Controls` takes it); in a session of more than one seat,
/// the reply last pointed at, the line last answered (a line is its
/// conversation and when it was shown), which takes no more, and the
/// line's replies this player only points at (`host_only`). The lines are
/// forgotten when no conversation shows. A save loaded in place numbers
/// its conversations and sets its clock back to the save's, so a line
/// remembered from before the load could match a new one.
#[derive(Resource, Default)]
pub struct ReplyInput {
    pub active: bool,
    pub focus: u8,
    pub scroll: usize,
    pub pick: Option<Pick>,
    /// The line (its conversation, entry and the moment it was shown) that
    /// this player's last skip ends: its voice stops at once (`show`).
    skipped: Option<(u32, u32, u64)>,
    line: Option<Line>,
    wheel_accum: f32,
    pointed: Option<(Line, u8)>,
    answered: Option<Line>,
    host_only: Option<(Offer, Vec<bool>)>,
}

/// A line: its conversation, and when it was shown.
type Line = (u32, u64);

/// The replies a line offers: the line, and the replies themselves. A line
/// is shown with none and offers them once it has played, or once a party
/// member it waited on is free, so what is worked out for its replies is
/// worked out anew when they change.
#[derive(Debug, PartialEq)]
pub(crate) struct Offer {
    line: Line,
    replies: Vec<u32>,
}

impl Offer {
    pub(crate) fn of(talk: &Conversation) -> Offer {
        Offer {
            line: (talk.id, talk.shown_ms),
            replies: talk.replies.clone(),
        }
    }

    /// Whether `talk` still offers these.
    pub(crate) fn is(&self, talk: &Conversation) -> bool {
        self.line == (talk.id, talk.shown_ms) && self.replies == talk.replies
    }
}

impl ReplyInput {
    /// The replies of the line `talk` shows that this player only points
    /// at, as last worked out for them (`answer` works it out once an
    /// offer).
    fn host_only(&self, talk: &Conversation) -> &[bool] {
        match &self.host_only {
            Some((offer, only)) if offer.is(talk) => only,
            _ => &[],
        }
    }
}

/// The talk table, read once; the install, for each module's voices and
/// lips.
pub struct Setup {
    tlk: Option<Arc<Tlk>>,
    install: Option<Arc<Installer>>,
}

/// `game`'s talk table (it may be missing: the screen then shows no
/// words), from `installer` (the stage's, its talk table already read by
/// the plan), else from an installer opened here.
pub fn load(discovery: &Discovery, game: Game, installer: Option<Arc<Installer>>) -> Setup {
    let install = installer.or_else(|| {
        let anims = Arc::new(sim::motion::AnimTable::stand_in());
        Installer::new(discovery, game, anims).ok().map(Arc::new)
    });
    let tlk = install
        .as_ref()
        .and_then(|install| install.base_resolver().ok())
        .and_then(|resolver| resolver.talk.get());
    Setup { tlk, install }
}

impl Setup {
    /// The install's base resolver, if it opened.
    pub fn base(&self) -> Option<&Resolver> {
        self.install.as_ref()?.base_resolver().ok()
    }
}

/// The conversation screen's systems; its setup comes with a session's
/// HUD (`install`).
pub struct DialogueViewPlugin;

/// The conversation freeing the pointer as it starts and holding it as it
/// ends (`answer`): the pad's hiding comes after (`sim_host::pad_hides_pointer`).
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Answered;

/// A session's conversation screen, put into `app`.
pub fn install(app: &mut World, setup: Setup) {
    app.insert_resource(Screen {
        tlk: setup.tlk,
        showing: None,
        marks: None,
        install: setup.install,
        module: None,
        voiced: VecDeque::new(),
        speaking: None,
        lip: None,
        pending_voice: None,
        warned_voices: BTreeSet::new(),
        face: None,
        glow_line: None,
        models: BTreeMap::new(),
        chunks: SubtitleChunks::default(),
    });
}

/// Removes dialogue session resources and resets dialogue state on return to
/// the main menu.
pub(crate) fn uninstall(world: &mut World) {
    world.remove_resource::<Screen>();
    if let Some(mut r) = world.get_resource_mut::<ReplyInput>() {
        *r = ReplyInput::default();
    }
    if let Some(mut r) = world.get_resource_mut::<Watching>() {
        *r = Watching::default();
    }
    if let Some(mut r) = world.get_resource_mut::<Called>() {
        *r = Called::default();
    }
    if let Some(mut r) = world.get_resource_mut::<SendTalkOptions>() {
        r.0 = true;
    }
    if let Some(mut r) = world.get_resource_mut::<TalkOptionsSent>() {
        r.0 = None;
    }
    if let Some(mut r) = world.get_resource_mut::<DialogueLogState>() {
        *r = DialogueLogState::default();
    }
}

#[derive(Resource, Default)]
struct TalkOptionsSent(Option<(bool, bool, u32)>);

#[derive(Resource, Default)]
struct DialogueLogState {
    logged: Option<(u32, u32, bool)>,
    logged_pick: LoggedPick,
}

impl Plugin for DialogueViewPlugin {
    fn build(&self, app: &mut App) {
        let in_play = resource_exists::<PresentedSnapshot>;
        app.init_resource::<ReplyInput>()
            .init_resource::<Watching>()
            .init_resource::<Called>()
            .init_resource::<SendTalkOptions>()
            .init_resource::<TalkOptionsSent>()
            .init_resource::<DialogueLogState>()
            .init_resource::<crate::scene::Spoken>()
            .add_systems(
                Update,
                // Photo mode takes the conversation's keys and pointer.
                (
                    // Before the pages list the items by name.
                    item_words.before(crate::character::Viewed),
                    answer.run_if(crate::photo_mode::off).in_set(Answered),
                    requests_keys,
                    note_asked,
                    talk_options,
                    show,
                )
                    .chain()
                    .run_if(in_play)
                    .before(crate::ui_view::Stepped),
            )
            .add_systems(
                PostUpdate,
                // The mouth over the face its body's clips posed (`face`).
                lips.run_if(in_play)
                    .in_set(crate::loose_parts::PosesBones)
                    .after(crate::play_view::Drawn)
                    .before(crate::scene::OwnFxPosed)
                    .before(bevy::transform::TransformSystems::Propagate),
            );
    }
}

#[derive(Resource)]
pub(crate) struct Screen {
    pub(crate) tlk: Option<Arc<Tlk>>,
    /// The line shown (conversation, entry, when, whether its reply is
    /// taken by itself), so its voice is cued once.
    showing: Option<(u32, u32, u64, bool)>,
    /// The seats' marks (the conversation, the line shown, the marks) and
    /// their names by reply, as last shown.
    marks: Option<(Marked, Names)>,
    install: Option<Arc<Installer>>,
    /// The module's resolver (its voices' lips), by scene swap.
    module: Option<(u32, Resolver)>,
    /// Voices read into the sound bank, the oldest first (`VOICES_KEPT`),
    /// and who speaks the one playing.
    voiced: VecDeque<crate::speech::Voice>,
    speaking: Option<SimId>,
    /// The line's mouth shapes, from when it was shown (ms).
    lip: Option<(Lip, u64, String)>,
    /// In-flight background read + decode for the active line's voice/lip.
    pending_voice: Option<PendingVoice>,
    /// Voice keys already logged as missing/undecodable this session.
    warned_voices: BTreeSet<String>,
    /// The speaker's mouth posed with its `talk` clip.
    face: Option<Face>,
    /// The line that keyed its speaker's glow last, until it has ended.
    glow_line: Option<GlowLine>,
    models: BTreeMap<String, Option<ModelIr>>,
    chunks: SubtitleChunks,
}

const MAX_SUBTITLE_CHUNKS: usize = 8;

/// Splits a dialogue subtitle on `##` break markers into queued display
/// segments when the string has between 2 and `MAX_SUBTITLE_CHUNKS` segments.
fn split_subtitle_chunks(raw: &[u8]) -> Option<Vec<Vec<u8>>> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i + 1 < raw.len() {
        if &raw[i..i + 2] == b"##" {
            parts.push(raw[start..i].trim_ascii().to_vec());
            i += 2;
            start = i;
        } else {
            i += 1;
        }
    }
    if start == 0 {
        return None;
    }
    parts.push(raw[start..].trim_ascii().to_vec());
    if (2..=MAX_SUBTITLE_CHUNKS).contains(&parts.len()) {
        Some(parts)
    } else {
        None
    }
}

/// Per-conversation queue of subtitle segments split at `##` break markers so
/// follow-up silent entries advance through the remaining segments.
#[derive(Default)]
struct SubtitleChunks {
    conversation: Option<u32>,
    line: Option<(u32, u32, u64)>,
    current: Option<Vec<u8>>,
    remaining: VecDeque<Vec<u8>>,
}

impl SubtitleChunks {
    fn clear(&mut self) {
        self.conversation = None;
        self.line = None;
        self.current = None;
        self.remaining.clear();
    }

    fn resolve(&mut self, talk_id: u32, entry: u32, shown_ms: u64, raw: &[u8]) -> Vec<u8> {
        let key = (talk_id, entry, shown_ms);
        if self.line == Some(key)
            && let Some(current) = &self.current
        {
            return current.clone();
        }
        if self.conversation != Some(talk_id) {
            self.clear();
            self.conversation = Some(talk_id);
        }
        self.line = Some(key);
        let next = if let Some(queued) = self.remaining.pop_front() {
            queued
        } else if let Some(parts) = split_subtitle_chunks(raw) {
            let mut iter = parts.into_iter();
            match iter.next() {
                Some(first) => {
                    self.remaining.extend(iter);
                    first
                }
                None => raw.to_vec(),
            }
        } else {
            raw.to_vec()
        };
        self.current = Some(next.clone());
        next
    }
}

struct PendingVoice {
    key: (u32, u32, u64, bool),
    speaker: SimId,
    speaker_pos: Vec3,
    shown_ms: u64,
    cue: String,
    name: String,
    load_clip: bool,
    task: Task<(Option<Clip>, Option<Lip>)>,
}

/// Stops any active or in-flight line voice and clears lip-sync state.
fn stop_active_line(screen: &mut Screen, hush: &mut Vec<(SimId, Channel)>) {
    if let Some(was) = screen.speaking.take() {
        hush.push((was, Channel::Voice));
    }
    screen.lip = None;
    screen.pending_voice = None;
}

fn authority_or_presented<'a>(
    authority: Option<&'a AuthoritySnapshot>,
    presented: &'a PresentedSnapshot,
) -> &'a Snapshot {
    authority.map_or_else(|| presented.0.current(), |snap| snap.0.as_ref())
}

/// A speaker's head and its `talk` clip bound to it.
struct Face {
    speaker: SimId,
    /// The body the speaker is drawn in (`drawn_body`), its head the one
    /// `talk` poses: bound again when it changes (armour put on).
    body: Option<usize>,
    /// Its head's talk clip; looked for again while there is none and the
    /// scene gains models (a creature made in play spawns frames after it
    /// came, `made`).
    talk: Option<(Animator, Option<crate::speech::Rig>)>,
    models: usize,
    /// The head's pose is the clip's (not its rest's).
    posed: bool,
    /// Its body's `talk` clip, where that keys a glow. Such a clip need not
    /// move a node (the spyder droid's).
    glow: Option<Arc<AnimationIr>>,
}

/// The voiced line that keys a speaker's glow: the body, its `talk` clip,
/// when the line began (sim ms), its length (s) and its last mouth shape.
struct GlowLine {
    body: usize,
    clip: Arc<AnimationIr>,
    from: u64,
    length: f32,
    last: u8,
}

impl GlowLine {
    fn shapes(&self, (a, b, blend): (u8, u8, f32)) -> crate::scene::SpokenShapes {
        let moment = |shape: u8| Lip::clip_share(shape) * self.clip.length;
        crate::scene::SpokenShapes {
            body: self.body,
            clip: self.clip.clone(),
            moments: (moment(a), moment(b)),
            blend,
        }
    }
}

/// How the line that `screen` speaks keys its speaker's glow at `now` (sim
/// ms). A line that has played to its end keys its last shape once, as the
/// executable does. One that was skipped leaves the glow where it was.
fn spoken_glow(screen: &mut Screen, now: f64) -> Option<crate::scene::SpokenShapes> {
    let since = |from: u64| ((now - from as f64) / 1000.0) as f32;
    let speaking = screen.lip.as_ref().and_then(|(lip, from, _)| {
        let face = screen.face.as_ref()?;
        let at = since(*from);
        let line = GlowLine {
            body: face.body?,
            clip: face.glow.clone()?,
            from: *from,
            length: lip.length,
            last: lip.keys.last()?.1,
        };
        (at >= 0.0 && at <= lip.length).then(|| (line.shapes(lip.shapes_at(at)), line))
    });
    if let Some((shapes, line)) = speaking {
        screen.glow_line = Some(line);
        return Some(shapes);
    }
    let line = screen.glow_line.take()?;
    (since(line.from) >= line.length).then(|| line.shapes((line.last, line.last, 0.0)))
}

/// A node's text as the game's bytes: its own string, else its strref's
/// (`strref`'s words); developer notes (`{…}`) out, `<CUSTOMn>` filled in.
pub(crate) fn node_text(
    node: &Node,
    strref: &dyn Fn(u32) -> Option<Vec<u8>>,
    fill: Fill,
) -> Vec<u8> {
    let raw = match node.text.strings.first() {
        Some((_, own)) if !own.is_empty() => own.clone(),
        _ => strref(node.text.strref).unwrap_or_else(Vec::new),
    };
    said(&raw, fill)
}

/// What a line's tokens are filled with: the scripts' custom tokens, and
/// the player it is said to, if one (`player_token`).
#[derive(Clone, Copy)]
pub(crate) struct Fill<'a> {
    pub told: &'a Told,
    pub pc: Option<&'a sim::persona::Persona>,
}

impl<'a> Fill<'a> {
    /// For the player whose character is `pc` in `snapshot`, or whose seat
    /// drives it, else (no such seat, or one with no persona: a remote
    /// droid's) the first seat's: the executable fills the player's
    /// tokens from the party table's player whoever the line is said to and
    /// whoever the player controls (T3-M4 in TSL's prologue, "<FullName>'s
    /// fate"; Visas Marr asking "What happened with <FirstName>?" on Dxun
    /// while she leads).
    pub fn to(snapshot: &'a sim::Snapshot, pc: script_ncs::vm::ObjectId) -> Fill<'a> {
        let seat = snapshot
            .get(sim::SimId(pc.0))
            .and_then(|entity| match entity.kind {
                sim::Kind::Avatar(seat) => Some(seat),
                _ => entity.fighter?.mind.driver,
            });
        Fill::seat(snapshot, seat)
    }

    /// For the player in `seat`, else (no seat, or one with no persona) the
    /// first seat's.
    fn seat(snapshot: &'a sim::Snapshot, seat: Option<sim::Seat>) -> Fill<'a> {
        let persona = |seat| sim::persona::of(&snapshot.personas, seat);
        Fill {
            told: &snapshot.talk,
            pc: seat.and_then(persona).or_else(|| persona(sim::Seat(0))),
        }
    }

    /// For the first seat's player, the party's own. An object's name is the
    /// same for every player who sees it. The executable fills it from the
    /// party table's player, as it fills a line's tokens.
    pub fn party(snapshot: &'a sim::Snapshot) -> Fill<'a> {
        Fill::seat(snapshot, None)
    }
}

/// An object's name as the screens show it: the target label, a speaker, a
/// container's title, the message log. The braced designers' notes are left
/// out (`ui::strings::name`), and the player's tokens and `<CUSTOMn>` are
/// filled in as a line's are (`said`). TSL's kolto tanks on Peragus are
/// named "<FullName>'s Kolto Tank", and the game shows the player's name in
/// the token's place.
pub(crate) fn shown_name(name: &str, fill: Fill) -> Vec<u8> {
    said(&ui::strings::bytes(name), fill)
}

/// What the item cache fills names and descriptions with (`said`, as
/// `shown_name`), holding its own copy of what `fill` fills tokens with.
fn item_filler(fill: Fill) -> ui::assets::ItemWords {
    let told = Told {
        tokens: fill.told.tokens.clone(),
        ..Told::default()
    };
    let pc = fill.pc.cloned();
    Arc::new(move |text| {
        said(
            text,
            Fill {
                told: &told,
                pc: pc.as_ref(),
            },
        )
    })
}

/// Items' names and descriptions on every screen are filled as names are
/// shown (`shown_name`), for the party's player (`Fill::party`). The
/// screens read them from the assets' item cache, which reads every item
/// again when the player's name, gender or the custom tokens change.
fn item_words(
    presented: Res<PresentedSnapshot>,
    authority: Option<Res<AuthoritySnapshot>>,
    ui: Option<ResMut<Ui>>,
) {
    let Some(mut ui) = ui else {
        return;
    };
    let fill = Fill::party(authority_or_presented(authority.as_deref(), &presented));
    let key = format!(
        "{:?} {:?}",
        fill.pc.map(|pc| (&pc.name, pc.gender)),
        fill.told.tokens
    );
    let words = item_filler(fill);
    // The UI counts as changed only when the cache is read again, not every
    // frame.
    let changed = ui
        .bypass_change_detection()
        .assets
        .as_mut()
        .is_some_and(|assets| assets.fill_items(key, words));
    if changed {
        ui.set_changed();
    }
}

/// The game's own tokens of the player a line is said to, as its
/// `stringtokens.2da` names them (case and all): `<FullName>`,
/// `<FirstName>` and `<PlayerName>` its name, `<LastName>` nothing (a
/// player has a first name only), the highlight marks (`<StartAction>`,
/// `<StartCheck>`, `<StartHighlight>`, `</Start>`) nothing, a pair such as
/// `<man/woman>` or `<sir/madam>` the first for a man, the second for a
/// woman.
pub(crate) fn player_token(token: &str, pc: &sim::persona::Persona) -> Option<String> {
    match token {
        "FullName" | "FirstName" | "PlayerName" => Some(pc.name.clone()),
        "LastName" | "StartAction" | "StartCheck" | "StartHighlight" | "/Start" => {
            Some(String::new())
        }
        _ => {
            let (man, woman) = token.split_once('/')?;
            let pair = [man, woman];
            pair.iter()
                .all(|word| word.bytes().all(|b| b.is_ascii_alphabetic()))
                .then(|| pair[usize::from(pc.female())].to_string())
        }
    }
}

/// A line's words as shown: developer notes (`{…}`) out
/// (`fmt_odyssey::tlk::unbraced`), `<CUSTOMn>` and the player's tokens
/// (`player_token`) filled in, trimmed.
pub(crate) fn said(raw: &[u8], fill: Fill) -> Vec<u8> {
    said_with(raw, fill, &|_| None)
}

/// `said`, the tokens neither fills filled by `other` (the controls' in a
/// tutorial's words, `pad::Prompts::token`).
pub(crate) fn said_with(raw: &[u8], fill: Fill, other: &dyn Fn(&str) -> Option<String>) -> Vec<u8> {
    let raw = fmt_odyssey::tlk::unbraced(raw);
    let mut out = Vec::with_capacity(raw.len());
    let mut at = 0;
    while at < raw.len() {
        let rest = &raw[at..];
        match rest[0] {
            b'<' if rest.contains(&b'>') => {
                let end = rest.iter().position(|&b| b == b'>').expect("checked");
                let token = std::str::from_utf8(&rest[1..end]).unwrap_or("");
                let value = match token.strip_prefix("CUSTOM") {
                    Some(digits) => digits
                        .parse::<i32>()
                        .ok()
                        .and_then(|n| fill.told.tokens.get(&n).cloned()),
                    None => fill
                        .pc
                        .and_then(|pc| player_token(token, pc))
                        .or_else(|| other(token)),
                };
                match value {
                    Some(value) => out.extend(value.chars().map(|c| c as u32 as u8)),
                    None => out.extend_from_slice(&rest[..=end]),
                }
                at += end + 1;
                continue;
            }
            byte => out.push(byte),
        }
        at += 1;
    }
    let trimmed = out.trim_ascii();
    trimmed.to_vec()
}

/// Whether `talk`'s replies are offered now: its line has played and it
/// waits on the player (a reply that says nothing is taken by itself), and
/// no reply taken is shown before it runs (`Conversation::chosen`).
fn answering(talk: &Conversation) -> bool {
    talk.until_ms == u64::MAX && !talk.auto && !talk.replies.is_empty() && talk.chosen.is_none()
}

/// The words of the reply `talk` shows before it runs (issue 637), if it
/// shows one: its text, and who took it.
fn chosen_words(
    screen: &Screen,
    talk: &Conversation,
    swap: &SceneSwap,
    fill: Fill,
) -> Option<(ObjectId, Vec<u8>)> {
    let chosen = talk.chosen?;
    let dlg = swap.level.scripts()?.dialogue(&talk.dialog)?;
    let reply = talk.replies.get(usize::from(chosen.nth))?;
    let node = dlg.replies.get(*reply as usize)?;
    let tlk = screen.tlk.as_deref();
    let tlk = |strref| tlk?.text(strref).map(<[u8]>::to_vec);
    Some((chosen.by, node_text(node, &tlk, fill)))
}

/// The words of `talk`'s line and of the replies it offers, numbered, as
/// the game's bytes.
fn words(
    screen: &Screen,
    talk: &Conversation,
    swap: &SceneSwap,
    fill: Fill,
) -> (Vec<u8>, Vec<Vec<u8>>) {
    let Some(dlg) = swap
        .level
        .scripts()
        .and_then(|library| library.dialogue(&talk.dialog))
    else {
        return (Vec::new(), Vec::new());
    };
    let tlk = screen.tlk.as_deref();
    let tlk = |strref| tlk?.text(strref).map(<[u8]>::to_vec);
    let said = dlg
        .entries
        .get(talk.entry as usize)
        .map_or_else(Vec::new, |node| node_text(node, &tlk, fill));
    let replies = talk
        .replies
        .iter()
        .enumerate()
        .filter_map(|(n, reply)| {
            let node = dlg.replies.get(*reply as usize)?;
            Some(ui::strings::reply(n, &node_text(node, &tlk, fill)))
        })
        .collect();
    (said, replies)
}

/// By place, the replies of `talk` that `seat`'s player only points at
/// (I30 P6): none when it takes the story's replies itself
/// (`Snapshot::takes_story`: the conversation's player, or the host); else
/// the story's (`dialogue::story`), and every one for a seat with no body
/// (watching).
pub(crate) fn host_only(
    talk: &Conversation,
    snapshot: &Snapshot,
    seat: sim::Seat,
    swap: &SceneSwap,
) -> Vec<bool> {
    if snapshot.takes_story(seat, talk) {
        return Vec::new();
    }
    let body = snapshot.body(seat);
    let library = swap.level.scripts();
    let dlg = library.and_then(|library| Some((library, library.dialogue(&talk.dialog)?)));
    let story = |reply: u32| {
        dlg.is_some_and(|(library, dlg)| sim::script::dialogue::story(library, dlg, reply))
    };
    talk.replies
        .iter()
        .map(|reply| body.is_none() || story(*reply))
        .collect()
}

/// The body a watching seat's camera follows (I30 P3, P11; `play_view`),
/// none while the seat plays a standing body.
#[derive(Resource, Default)]
pub(crate) struct Watching(pub Option<SimId>);

/// The conversation `seat`'s screens show: the one its body stands in,
/// else a party one (`Snapshot::talk_for`); while it watches (`followed`,
/// the body its camera follows: `Watching`), the one holding that body,
/// else a party one.
pub(crate) fn shown(
    snapshot: &Snapshot,
    seat: sim::Seat,
    followed: Option<SimId>,
) -> Option<&Conversation> {
    match followed {
        Some(followed) => snapshot
            .talk
            .holding(ObjectId(followed.0))
            .or_else(|| snapshot.talk.party()),
        None => snapshot.talk_for(seat),
    }
}

/// What `id` is called on the screens: its template's name, a player's
/// persona's, else nothing; as names are shown (`shown_name`).
pub(crate) fn name_of(snapshot: &Snapshot, objects: &sim::Instances, id: ObjectId) -> Vec<u8> {
    let Some(entity) = snapshot.get(SimId(id.0)) else {
        return Vec::new();
    };
    let named = objects
        .of_entity(entity)
        .map(|facts| facts.name.clone())
        .filter(|name| !name.is_empty())
        .or_else(|| match entity.kind {
            Kind::Avatar(seat) => {
                sim::persona::of(&snapshot.personas, seat).map(|persona| persona.name.clone())
            }
            _ => None,
        });
    named.map_or_else(Vec::new, |name| shown_name(&name, Fill::party(snapshot)))
}

/// The conversations asking the host in (R5), in order, as the host's card
/// shows them: the asking guest's name and the NPC's, and the keys that
/// answer the first; none when none asks or this player is not the host.
fn requests(
    snapshot: &Snapshot,
    seat: sim::Seat,
    swap: &SceneSwap,
    map: &Prompts,
) -> Option<RequestsView> {
    let asking = asking(snapshot, seat);
    if asking.is_empty() {
        return None;
    }
    let objects = sim::Instances::in_snapshot(&swap.level, snapshot);
    let name = |id| name_of(snapshot, &objects, id);
    Some(RequestsView {
        asks: asking
            .iter()
            .map(|talk| (name(talk.asking), name(talk.owner)))
            .collect(),
        computers: asking
            .iter()
            .map(|talk| {
                (swap.level.scripts())
                    .and_then(|library| library.dialogue(&talk.dialog))
                    .is_some_and(|dlg| dlg.kind == fmt_odyssey::dlg::Kind::Computer)
            })
            .collect(),
        accept: map.shown(KeyAction::AcceptCall),
        end: map.shown(KeyAction::EndCall),
        waiting: snapshot.request_wait().map(|wait| match wait {
            sim::RequestWait::ReadyCheck => ui::strings::ANSWER_AFTER_READY,
            sim::RequestWait::Down => ui::strings::ANSWER_WHEN_UP,
            sim::RequestWait::InCombat => ui::strings::ANSWER_AFTER_COMBAT,
            sim::RequestWait::Talking => ui::strings::ANSWER_AFTER_TALK,
        }),
    })
}

/// The conversations asking the host in, in order, when `seat` is the
/// host's.
fn asking(snapshot: &Snapshot, seat: sim::Seat) -> Vec<&Conversation> {
    if seat != sim::Seat(0) {
        return Vec::new();
    }
    snapshot
        .talk
        .conversations
        .iter()
        .filter(|talk| talk.asking != ObjectId::INVALID)
        .collect()
}

/// The console's `ui accept` and `ui end` this frame (`ui_view`): the
/// request card's keys.
#[derive(Resource, Default)]
pub(crate) struct Called(pub Option<bool>);

/// The host's keys on the request card (R5), or the console's: accept or
/// end the first asking, as `Action::Request`, while no screen is open and
/// nothing keeps the answer waiting (`Snapshot::request_wait`).
fn requests_keys(
    actions: Option<Res<crate::pad::Actions>>,
    (presented, authority): (Res<PresentedSnapshot>, Option<Res<AuthoritySnapshot>>),
    (own, open): (Option<Res<OwnSeat>>, Option<Res<UiOpen>>),
    mut called: ResMut<Called>,
    outgoing: Option<ResMut<crate::loot::Outgoing>>,
) {
    let called = called.0.take();
    let (Some(own), Some(mut outgoing)) = (own, outgoing) else {
        return;
    };
    let snapshot = authority_or_presented(authority.as_deref(), &presented);
    // A ready check's key and the follow key are the request's by default,
    // and the sim drops an answer while the party fights or the host's own
    // conversation is locked: the keys wait meanwhile, as the card says.
    if snapshot.request_wait().is_some() {
        return;
    }
    let Some(first) = asking(snapshot, own.0).first().map(|talk| talk.id) else {
        return;
    };
    let actions = actions.filter(|_| open.is_none_or(|open| !open.0));
    let pressed = |action| {
        actions
            .as_ref()
            .is_some_and(|actions| actions.pressed(action))
    };
    for (key, accept) in [(KeyAction::AcceptCall, true), (KeyAction::EndCall, false)] {
        if pressed(key) || called == Some(accept) {
            outgoing.0.push(Action::Request {
                talk: first,
                accept,
            });
        }
    }
}

/// Notes for the pad whether a join request asks this player now, which
/// its answers' keys would answer (`pad::Asked`): the host's request card
/// is up and nothing keeps the answer waiting (`Snapshot::request_wait`).
/// While one does, the answers' chords win on their buttons over what
/// comes through the block. A ready check on is noted too.
fn note_asked(
    (presented, authority): (Res<PresentedSnapshot>, Option<Res<AuthoritySnapshot>>),
    own: Option<Res<OwnSeat>>,
    asked: Option<ResMut<crate::pad::Asked>>,
) {
    let Some(mut asked) = asked else {
        return;
    };
    let snapshot = authority_or_presented(authority.as_deref(), &presented);
    let now = crate::pad::Asked {
        request: own.is_some_and(|own| !asking(snapshot, own.0).is_empty())
            && snapshot.request_wait().is_none(),
        ready: snapshot.ready.is_some(),
    };
    if *asked != now {
        *asked = now;
    }
}

/// The host must hear this player's conversation options again: this game
/// joined it, or joined it again after a drop (`net_join`).
#[derive(Resource, Default)]
pub(crate) struct SendTalkOptions(pub bool);

/// Tells the host this player's "Join nearby conversations" option
/// (`Action::JoinTalks`) and whether a screen is open here
/// (`Action::Screen`), while more than one player plays. Each is sent as it
/// changes. Both are sent again when the host must hear them again: as
/// play starts or becomes shared, after every load or level change
/// (`SceneSwap::generation`), and on `SendTalkOptions`. A load sends them
/// again because a save keeps no screen open, and its saved option must not
/// stand in for this player's setting now. While a screen is open the host
/// counts this player as busy, so it joins no conversation by standing
/// near it.
fn talk_options(
    settings: Option<Res<crate::settings::Settings>>,
    open: Option<Res<UiOpen>>,
    (presented, authority): (Res<PresentedSnapshot>, Option<Res<AuthoritySnapshot>>),
    swap: Option<Res<SceneSwap>>,
    mut again: ResMut<SendTalkOptions>,
    outgoing: Option<ResMut<crate::loot::Outgoing>>,
    mut sent_res: ResMut<TalkOptionsSent>,
) {
    let sent = &mut sent_res.0;
    let Some(mut outgoing) = outgoing else {
        return;
    };
    if !authority_or_presented(authority.as_deref(), &presented).together() {
        *sent = None;
        return;
    }
    let join = settings.is_none_or(|settings| settings.on(ui::screens::options::JOIN_TALKS));
    let screen = open.is_some_and(|open| open.0);
    let generation = swap.map_or(0, |swap| swap.generation);
    let (joined, screened, seen) = sent.unwrap_or((join, screen, generation));
    let all = std::mem::take(&mut again.0) || sent.is_none() || seen != generation;
    if all || joined != join {
        outgoing.0.push(Action::JoinTalks(join));
    }
    if all || screened != screen {
        outgoing.0.push(Action::Screen(screen));
    }
    *sent = Some((join, screen, generation));
}

/// Whether `talk` is a computer's (its DLG's `ConversationType` 1): the
/// computer screen shows it (`terminal`), this screen only its voice.
pub(crate) fn computer(swap: &SceneSwap, talk: &Conversation) -> bool {
    swap.level
        .scripts()
        .and_then(|library| library.dialogue(&talk.dialog))
        .is_some_and(|dlg| dlg.kind == fmt_odyssey::dlg::Kind::Computer)
}

#[derive(Default)]
struct LoggedPick {
    generation: Option<u32>,
    seq: u32,
    chosen_reply: Option<(u32, u32)>,
}

#[allow(clippy::too_many_arguments)]
fn show(
    screen: Option<ResMut<Screen>>,
    (presented, authority): (Res<PresentedSnapshot>, Option<Res<AuthoritySnapshot>>),
    own: Option<Res<OwnSeat>>,
    swap: Option<Res<SceneSwap>>,
    ui: Option<ResMut<Ui>>,
    mut facts: ResMut<console::DumpFacts>,
    (mut cues, mut added, mut forget, mut hush): (
        ResMut<Cues>,
        ResMut<Added>,
        ResMut<Forget>,
        ResMut<Hush>,
    ),
    mut hush_all: ResMut<HushAll>,
    (input, watching, map): (Res<ReplyInput>, Res<Watching>, Prompts),
    mut log_state: ResMut<DialogueLogState>,
) {
    let DialogueLogState {
        logged,
        logged_pick,
    } = &mut *log_state;
    let (Some(mut screen), Some(own), Some(swap)) = (screen, own, swap) else {
        return;
    };
    let snapshot = authority_or_presented(authority.as_deref(), &presented);
    if logged_pick.generation != Some(swap.generation) {
        logged_pick.generation = Some(swap.generation);
        logged_pick.seq = snapshot.talk.picked.as_ref().map_or(0, |picked| picked.seq);
        logged_pick.chosen_reply = None;
        *logged = None;
    }
    let talk = shown(snapshot, own.0, watching.0);
    let leaves = talk.and_then(|talk| snapshot.may_leave(own.0, talk));
    let objects = sim::Instances::in_snapshot(&swap.level, snapshot);
    let entry_said = talk.filter(|talk| talk.shown_ms != 0).map(|talk| {
        let fill = Fill::to(snapshot, talk.pc);
        let (raw, _) = words(&screen, talk, &swap, fill);
        screen
            .chunks
            .resolve(talk.id, talk.entry, talk.shown_ms, &raw)
    });
    // The line said: the entry's, by its speaker, or the reply a player took
    // while it is shown before it runs, by that player's character.
    let line = talk.and_then(|talk| {
        let fill = Fill::to(snapshot, talk.pc);
        chosen_words(&screen, talk, &swap, fill)
            .or_else(|| entry_said.as_ref().map(|said| (talk.speaker, said.clone())))
    });
    let view = talk.filter(|talk| !computer(&swap, talk)).map(|talk| {
        let fill = Fill::to(snapshot, talk.pc);
        let (_, offered) = words(&screen, talk, &swap, fill);
        let said = match (talk.chosen, &line) {
            (Some(_), Some((by, said))) => match name_of(snapshot, &objects, *by) {
                who if who.is_empty() => said.clone(),
                who => [&who[..], b": ", said].concat(),
            },
            (_, line) => line
                .as_ref()
                .map_or_else(Vec::new, |(_, said)| said.clone()),
        };
        let speaker = line
            .as_ref()
            .map(|(by, _)| name_of(snapshot, &objects, *by))
            .filter(|who| !who.is_empty())
            .map(|who| fmt_odyssey::code_page(&who));
        let replies = if answering(talk) { offered } else { Vec::new() };
        let mut reply_tags = Vec::with_capacity(replies.len());
        let mut reply_bodies = Vec::with_capacity(replies.len());
        for reply in &replies {
            let full = fmt_odyssey::code_page(reply);
            let stripped = full
                .split_once(". ")
                .filter(|(n, _)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
                .map_or(full.as_str(), |(_, rest)| rest);
            let (tag, body) = ui::vm::parse_reply_tag(stripped);
            reply_tags.push(tag);
            reply_bodies.push(body);
        }
        // Any second seat, not `together` as the Leave row: a watching seat
        // sees the players' marks too.
        let shared = snapshot.seats() > 1;
        let marks = shared.then(|| marks(&mut screen, talk, snapshot, &swap, &mut facts));
        DialogView {
            said,
            replies,
            focus: input.focus,
            scroll: input.scroll,
            marks,
            host_only: input.host_only(talk).to_vec(),
            leave: leaves,
            leave_key: map.shown(KeyAction::LeaveTalk),
            speaker,
            reply_tags,
            reply_bodies,
        }
    });
    let requests = requests(snapshot, own.0, &swap, &map);
    let text = |bytes: &[u8]| bytes.iter().map(|&b| char::from(b)).collect::<String>();
    match &requests {
        Some(card) => {
            let asks: Vec<[String; 2]> = card
                .asks
                .iter()
                .map(|(name, npc)| [text(name), text(npc)])
                .collect();
            if facts.wanted() {
                facts.0.insert("requests".into(), serde_json::json!(asks));
            }
        }
        None => {
            facts.0.remove("requests");
        }
    }
    if let Some(mut ui) = ui {
        let push_line = |log: &mut Vec<String>, by: ObjectId, text: &[u8]| {
            if text.is_empty() {
                return;
            }
            let who = name_of(snapshot, &objects, by);
            let (who, text) = (fmt_odyssey::code_page(&who), fmt_odyssey::code_page(text));
            let formatted = if who.is_empty() {
                text
            } else {
                format!("{who}: {text}")
            };
            crate::message_log::push(log, formatted);
        };
        // Log any newly applied player reply (single-player immediate picks
        // skip `talk.chosen`, and may end the conversation on the same tick)
        // before logging the NPC's next entry so chronological order holds.
        match &snapshot.talk.picked {
            None => logged_pick.seq = 0,
            Some(picked) if picked.seq != logged_pick.seq => {
                logged_pick.seq = picked.seq;
                let from_chosen =
                    logged_pick.chosen_reply.take() == Some((picked.id, picked.reply));
                if !from_chosen
                    && let Some(dlg) = swap
                        .level
                        .scripts()
                        .and_then(|library| library.dialogue(&picked.dialog))
                        .filter(|dlg| dlg.kind != fmt_odyssey::dlg::Kind::Computer)
                    && let Some(node) = dlg.replies.get(picked.reply as usize)
                {
                    let tlk = screen.tlk.as_deref();
                    let tlk = |strref| tlk?.text(strref).map(<[u8]>::to_vec);
                    let text = node_text(node, &tlk, Fill::to(snapshot, picked.by));
                    push_line(&mut ui.vm.dialog_log, picked.by, &text);
                }
            }
            Some(_) => {}
        }
        // Each line said goes to the messages page's dialog log, once: an
        // entry, and a reply shown before it runs.
        let said = talk
            .zip(view.as_ref())
            .zip(line.as_ref())
            .map(|((talk, _), (by, said))| (talk, *by, said));
        match said {
            Some((talk, by, said))
                if *logged != Some((talk.id, talk.entry, talk.chosen.is_some())) =>
            {
                *logged = Some((talk.id, talk.entry, talk.chosen.is_some()));
                if talk.chosen.is_some() {
                    logged_pick.chosen_reply = talk
                        .chosen
                        .and_then(|chosen| talk.replies.get(usize::from(chosen.nth)))
                        .map(|reply| (talk.id, *reply));
                }
                push_line(&mut ui.vm.dialog_log, by, said);
            }
            None => *logged = None,
            Some(_) => {}
        }
        let page_size = ui.dialog_page_size();
        let vm = &mut ui.vm;
        vm.dialog = view;
        vm.bus
            .populate_dialog_with_page_size(vm.dialog.as_ref(), page_size);
        vm.requests = requests;
    }
    let Some(talk) = talk else {
        if screen.showing.take().is_some() {
            facts.0.remove("dialogue");
        }
        if screen.marks.take().is_some() {
            facts.0.remove("dialogue_marks");
        }
        screen.chunks.clear();
        stop_active_line(&mut screen, &mut hush.0);
        return;
    };
    // A line played or skipped: its voice and lips stop, including any
    // in-flight decode that has not yet started playing. A skip this player
    // sent that ends the line stops them at once, before the world has
    // ended the line and the next one arrives.
    if talk.until_ms == u64::MAX || input.skipped == Some((talk.id, talk.entry, talk.shown_ms)) {
        stop_active_line(&mut screen, &mut hush.0);
    }
    if let Some(mut pending) = screen.pending_voice.take() {
        match block_on(poll_once(&mut pending.task)) {
            Some((clip, lip)) if screen.showing == Some(pending.key) => {
                if let Some(clip) = clip {
                    if !screen
                        .voiced
                        .iter()
                        .any(|voiced| voiced.name == pending.name)
                    {
                        screen
                            .voiced
                            .push_back(crate::speech::Voice::new(pending.name.clone(), &clip));
                        added.0.push((pending.cue.clone(), clip));
                        while screen.voiced.len() > VOICES_KEPT {
                            let old = screen.voiced.pop_front().expect("more than kept");
                            forget.0.push(format!("vo/{}", old.name));
                        }
                    }
                    cues.0.push(Cue {
                        entity: Some(pending.speaker),
                        channel: Channel::Voice,
                        follows: true,
                        falloff: VOICE_FALLOFF,
                        ..Cue::at(pending.cue, pending.speaker_pos, pending.shown_ms as f32)
                    });
                    screen.speaking = Some(pending.speaker);
                    if let Some(fact) = facts.0.get_mut("dialogue") {
                        fact["voiced"] = serde_json::json!(true);
                    }
                } else if pending.load_clip
                    && screen
                        .warned_voices
                        .insert(format!("decode:{}", pending.name))
                {
                    warn!(
                        target: "sound",
                        dialog = %talk.dialog,
                        entry = talk.entry,
                        voice = %pending.name,
                        "dialogue voice failed to load or decode"
                    );
                }
                screen.lip = lip.map(|lip| (lip, pending.shown_ms, pending.name));
                if let Some(fact) = facts.0.get_mut("dialogue") {
                    fact["lip_keys"] =
                        serde_json::json!(screen.lip.as_ref().map(|(lip, ..)| lip.keys.len()));
                }
            }
            Some(_) => {}
            None => screen.pending_voice = Some(pending),
        }
    }
    let key = (talk.id, talk.entry, talk.shown_ms, talk.auto);
    if talk.shown_ms == 0 {
        screen.showing = Some(key);
        facts.0.remove("dialogue");
        return;
    }
    if screen.showing == Some(key) {
        if let Some(fact) = facts.0.get_mut("dialogue") {
            fact["answering"] = serde_json::json!(answering(talk));
            fact["host_only"] = serde_json::json!(input.host_only(talk));
            fact["leave"] = serde_json::json!(leaves);
        }
        return;
    }
    screen.showing = Some(key);
    // A conversation's line cuts off a bark's voice when it begins, as in
    // both games: the newest line is the one heard (`bark_view`).
    hush_all.0.push(Channel::Bark);
    // The line's voice and lips.
    let speaker = SimId(talk.speaker.0);
    let voice = swap.level.scripts().and_then(|library| {
        let dlg = library.dialogue(&talk.dialog)?;
        let node = dlg.entries.get(talk.entry as usize)?;
        let (name, _) = library.entry_voice(dlg, node, talk.voice_variant(talk.entry))?;
        let other = [node.sound.as_str(), node.vo.as_str()]
            .into_iter()
            .find(|n| *n != name && !n.is_empty());
        Some((name.into_owned(), other.map(str::to_string)))
    });
    // A voiceless line of a cut its camera model films (an animated cut or
    // not) is a shot under the voice before it (Zhar's training speech, the
    // sea floor survivor's death on Manaan): that voice and its lips play
    // on. Any other line stops them.
    let carried = voice.is_none()
        && swap
            .level
            .scripts()
            .and_then(|library| library.dialogue(&talk.dialog))
            .is_some_and(|dlg| dlg.animated_cut || !dlg.camera_model.is_empty());
    if !carried {
        stop_active_line(&mut screen, &mut hush.0);
    }
    if let (Some((name, other)), Some(resolver)) = (&voice, module_resolver(&mut screen, &swap)) {
        let already_voiced = screen.voiced.iter().any(|voiced| &voiced.name == name);
        let cue = format!("vo/{name}");
        let speaker_pos = speaker_at(snapshot, speaker);
        if already_voiced {
            // Unplaced, as reone and xoreos play a conversation's voice (a
            // speaker far from the shot, Taris's duel announcer, is heard);
            // in its speaker's voice slot, so a line skipped stops it.
            cues.0.push(Cue {
                entity: Some(speaker),
                channel: Channel::Voice,
                follows: true,
                falloff: VOICE_FALLOFF,
                ..Cue::at(cue.clone(), speaker_pos, talk.shown_ms as f32)
            });
            screen.speaking = Some(speaker);
        }
        let load_clip = !already_voiced;
        let shown_ms = talk.shown_ms;
        let task_name = name.clone();
        let resolver = resolver.clone();
        let other = other.clone();
        let task = on_voice_thread(move || {
            let _audio_io = rules::task_budget::enter_audio_io();
            let clip = if load_clip {
                voice_clip(&resolver, &task_name)
            } else {
                None
            };
            let lip = std::iter::once(task_name).chain(other).find_map(|entry| {
                let bytes = resolver.find(&entry, ResType::LIP)?.location.read().ok()?;
                Lip::parse(&bytes).ok()
            });
            (clip, lip)
        });
        screen.pending_voice = Some(PendingVoice {
            key,
            speaker,
            speaker_pos,
            shown_ms,
            cue,
            name: name.clone(),
            load_clip,
            task,
        });
    } else if voice.is_none()
        && let Some(candidates) = swap.level.scripts().and_then(|library| {
            let dlg = library.dialogue(&talk.dialog)?;
            let node = dlg.entries.get(talk.entry as usize)?;
            Some(
                [node.sound.as_str(), node.vo.as_str()]
                    .into_iter()
                    .filter(|n| !n.is_empty())
                    .map(str::to_string)
                    .collect::<Vec<_>>(),
            )
        })
        && let Some(resolver) = module_resolver(&mut screen, &swap)
    {
        for candidate in candidates {
            if resolver.voice(&candidate).is_some()
                && screen.warned_voices.insert(format!("library:{candidate}"))
            {
                warn!(
                    target: "sound",
                    dialog = %talk.dialog,
                    entry = talk.entry,
                    voice = %candidate,
                    "dialogue voice exists on disk but is missing from script library"
                );
            }
        }
    }
    let (_, replies) = words(&screen, talk, &swap, Fill::to(snapshot, talk.pc));
    let Some(said) = entry_said else {
        return;
    };
    facts.0.insert(
        "dialogue".into(),
        serde_json::json!({
            "dialog": talk.dialog, "entry": talk.entry,
            "said": text(&said),
            "replies": replies.iter().map(|reply| text(reply)).collect::<Vec<_>>(),
            "answering": answering(talk),
            "host_only": input.host_only(talk),
            "leave": leaves,
            "voiced": screen.speaking.is_some(),
            "lip_keys": screen.lip.as_ref().map(|(lip, ..)| lip.keys.len()),
        }),
    );
}

/// What the seats' marks were drawn for: the conversation, the line
/// shown, the marks.
type Marked = (u32, u64, BTreeMap<u8, u8>);
/// The names pointing at each reply pointed at, by its place.
type Names = Vec<(u8, Vec<u8>)>;

/// The seats' marks (I30 P6): for each reply pointed at, the names of
/// those pointing at it, the character a seat drives, else "Player N";
/// worked out and reported again when the marks or the line change. The
/// portrait waits: a creature's facts carry none yet.
fn marks(
    screen: &mut Screen,
    talk: &Conversation,
    snapshot: &Snapshot,
    swap: &SceneSwap,
    facts: &mut console::DumpFacts,
) -> Names {
    let now = (talk.id, talk.shown_ms, talk.marks.clone());
    if let Some((drawn, names)) = &screen.marks
        && *drawn == now
    {
        return names.clone();
    }
    let objects = sim::Instances::in_snapshot(&swap.level, snapshot);
    let name = |seat: u8| {
        snapshot
            .body(sim::Seat(seat))
            .and_then(|body| objects.of_entity(body))
            .map(|facts| facts.name.clone())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| format!("Player {}", u16::from(seat) + 1))
    };
    let listed: Vec<serde_json::Value> = talk
        .marks
        .iter()
        .map(|(&seat, &nth)| {
            serde_json::json!({"seat": seat, "reply": u16::from(nth) + 1, "by": name(seat)})
        })
        .collect();
    facts
        .0
        .insert("dialogue_marks".into(), serde_json::json!(listed));
    let mut by_reply: BTreeMap<u8, Vec<String>> = BTreeMap::new();
    for (&seat, &nth) in &talk.marks {
        by_reply.entry(nth).or_default().push(name(seat));
    }
    let names: Names = by_reply
        .into_iter()
        .map(|(nth, names)| {
            (
                nth,
                fmt_odyssey::code_page_bytes(&format!("< {}", names.join(", "))),
            )
        })
        .collect();
    screen.marks = Some((now, names.clone()));
    names
}

/// The player's input to the screen (see the module's docs): the pointer
/// freed while it talks and held again after, the highlight, an answer.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn answer(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    buttons: Option<Res<ButtonInput<MouseButton>>>,
    mut windows: Query<
        (&Window, &mut bevy::window::CursorOptions),
        With<bevy::window::PrimaryWindow>,
    >,
    (presented, authority): (Res<PresentedSnapshot>, Option<Res<AuthoritySnapshot>>),
    (own, swap, rules): (
        Option<Res<OwnSeat>>,
        Option<Res<SceneSwap>>,
        Option<Res<crate::profile::ActiveRules>>,
    ),
    watching: Res<Watching>,
    map: Option<Res<KeyMap>>,
    (mut ui, open, mut intents): (
        Option<ResMut<Ui>>,
        Option<Res<UiOpen>>,
        Option<ResMut<crate::ui_view::UiIntents>>,
    ),
    mut input: ResMut<ReplyInput>,
    (showing, overlay): (
        Option<Res<crate::movie_view::Showing>>,
        Option<Res<crate::reshade::Overlay>>,
    ),
    mut swallowed: ResMut<crate::swallow::Swallowed>,
    mut wheel: MessageReader<MouseWheel>,
    mut last: Local<Option<Vec2>>,
    pad: Res<PadPresses>,
    (reading, time, mut echoes): (
        Option<Res<crate::input_devices::Reading>>,
        Res<Time>,
        Local<Echoes<Reply>>,
    ),
) {
    echoes.tick(time.delta_secs());
    let Some(own) = own else {
        return;
    };
    let snapshot = authority_or_presented(authority.as_deref(), &presented);
    let talk = shown(snapshot, own.0, watching.0);
    let active = talk.is_some();
    // The line's replies this player only points at, once an offer.
    let shared = snapshot.seats() > 1;
    if let (Some(talk), Some(swap), true) = (talk, swap.as_deref(), shared)
        && (input.host_only.as_ref()).is_none_or(|(offer, _)| !offer.is(talk))
    {
        input.host_only = Some((Offer::of(talk), host_only(talk, snapshot, own.0, swap)));
    }
    if active != input.active {
        input.active = active;
        input.focus = 0;
        input.scroll = 0;
        input.wheel_accum = 0.0;
        if !active {
            input.line = None;
            input.skipped = None;
            input.pointed = None;
            input.answered = None;
            input.host_only = None;
        }
        // A conversation that ends while ReShade's overlay is open leaves the
        // cursor free. `grab_cursor` takes it again once the overlay closes.
        let overlay = overlay.is_some_and(|overlay| overlay.0);
        for (_, mut cursor) in windows.iter_mut().filter(|_| active || !overlay) {
            cursor.grab_mode = if active {
                bevy::window::CursorGrabMode::None
            } else {
                bevy::window::CursorGrabMode::Locked
            };
            cursor.visible = active;
        }
    }
    // A movie over the conversation, or a screen (the menu), takes the
    // keys and the pointer.
    let movie = showing.is_some_and(|showing| showing.0);
    let screen_open = open.is_some_and(|open| open.0);
    let (Some(talk), Some(keys), false, false) = (talk, keys, movie, screen_open) else {
        return;
    };
    if swap.as_deref().is_some_and(|swap| computer(swap, talk)) {
        return;
    }
    // A pad's A confirms, B leaves, the D-pad or the stick moves the
    // highlight (what it held is taken as the conversation lets it go,
    // `pad::sample`). One press heard from the keyboard and from a pad is
    // one press (`input_devices::Echoes`). `PadPresses` has already merged
    // the pads into one.
    let pads = Source::Pad(Entity::PLACEHOLDER);
    let mut once = |reply: Reply, by_keys: bool, by_pad: bool| {
        (by_keys && echoes.fresh(reply, Source::Keys)) | (by_pad && echoes.fresh(reply, pads))
    };
    let pressed = |codes: &[KeyCode]| codes.iter().any(|code| keys.just_pressed(*code));
    let confirmed = once(
        Reply::Confirm,
        pressed(&CONFIRM),
        pad.any(&[GamepadButton::South]),
    );
    let clicked = buttons
        .as_ref()
        .is_some_and(|b| b.just_pressed(MouseButton::Left));
    // What answers is not held into play when the conversation ends
    // (`swallow`).
    let take = |swallowed: &mut crate::swallow::Swallowed| {
        if let Some(buttons) = buttons.as_deref().filter(|_| clicked) {
            swallowed.button(MouseButton::Left, buttons);
        }
        for code in CONFIRM.iter().filter(|code| keys.just_pressed(**code)) {
            swallowed.key(*code, &keys);
        }
    };
    // The screen as it was last drawn, and the pointer in window pixels.
    let window_size = windows.iter().next().map(|(window, _)| window.size());
    // "Controller only" leaves the pointer out too, so a trackpad that
    // moves the mouse does not move the highlight.
    let pointing = reading.as_deref().is_none_or(|reading| reading.keys);
    let pointer = windows
        .iter()
        .filter(|_| pointing)
        .find_map(|(window, _)| Some((window.cursor_position()?, window.size())));
    let custom_dialog = ui
        .as_deref()
        .is_some_and(crate::ui_view::Ui::replaces_dialog);
    let placed = if custom_dialog {
        None
    } else {
        window_size.and_then(|size| {
            let placed = ui.as_deref_mut()?.dialog_placed((size.x, size.y))?;
            Some((placed, (size.x, size.y)))
        })
    };
    let pointer_hit = pointer.and_then(|(at, size)| {
        ui.as_deref_mut()?
            .dialog_hit_at((size.x, size.y), [at.x, at.y])
    });
    if clicked && let Some(ui::over_play::DialogHit::ModInput { mod_id, input_id }) = pointer_hit {
        if let Some(intents) = intents.as_deref_mut() {
            intents
                .0
                .push(ui::intent::Intent::Game(ui::intent::GameAction::ModInput {
                    mod_id,
                    input_id,
                }));
        }
        take(&mut swallowed);
        return;
    }
    // Leave (R6): its key at any time, or a click on its row/button, while the
    // conversation may be left.
    let map = map.as_deref().unwrap_or(KeyMap::defaults());
    let leave_key = map.key(KeyAction::LeaveTalk);
    let on_leave = pointer_hit == Some(ui::over_play::DialogHit::Leave);
    if snapshot.may_leave(own.0, talk) == Some(true)
        && (once(
            Reply::Leave,
            map.key_pressed(KeyAction::LeaveTalk, &keys),
            pad.any(&[GamepadButton::East]),
        ) || clicked && on_leave)
    {
        input.pick = Some(Pick::Leave);
        take(&mut swallowed);
        if let Some(key) = leave_key {
            swallowed.key(key, &keys);
        }
        return;
    }
    if !answering(talk) {
        input.focus = 0;
        input.scroll = 0;
        input.wheel_accum = 0.0;
        if clicked || confirmed || (clicked && pointer_hit == Some(ui::over_play::DialogHit::Skip))
        {
            input.pick = Some(Pick::Skip);
            // A skip the world will take stops the line's voice now, not
            // when the next line arrives (`show`). One it will not hear (a
            // conversation this seat only watches, or one a script has
            // paused while its camera moves) or will not let end the line
            // (an unskippable line) leaves the voice playing: the line
            // plays out as it would have.
            let skip_after_ms = rules
                .as_deref()
                .map_or(rules::DEFAULTS.dialogue.lines.skip_after_ms, |rules| {
                    rules.0.dialogue.lines.skip_after_ms
                });
            let ends = snapshot.hears_skip(own.0, talk)
                && swap
                    .as_deref()
                    .and_then(|swap| swap.level.scripts())
                    .is_some_and(|library| {
                        sim::script::dialogue::skip_ends_line(
                            library,
                            talk,
                            snapshot.time_ms,
                            skip_after_ms,
                        )
                    });
            if ends {
                input.skipped = Some((talk.id, talk.entry, talk.shown_ms));
            }
            take(&mut swallowed);
        }
        return;
    }
    // Answered, the line takes nothing more from this player: a point sent
    // after it would hide the answer from an authority yet to hear it.
    let line = (talk.id, talk.shown_ms);
    if input.line != Some(line) {
        input.line = Some(line);
        input.scroll = 0;
        input.wheel_accum = 0.0;
    }
    if input.answered == Some(line) {
        return;
    }
    if let Some((placed, _)) = &placed {
        input.scroll = input.scroll.min(placed.max_scroll);
        if placed.max_scroll > 0 {
            for event in wheel.read() {
                input.wheel_accum += match event.unit {
                    MouseScrollUnit::Line => event.y,
                    MouseScrollUnit::Pixel => event.y / 40.0,
                };
            }
            let notches = input.wheel_accum.trunc();
            input.wheel_accum -= notches;
            if notches != 0.0 {
                let delta = -notches as i32;
                input.scroll =
                    (input.scroll as i32 + delta).clamp(0, placed.max_scroll as i32) as usize;
            }
        } else {
            wheel.clear();
            input.wheel_accum = 0.0;
        }
    }
    let offered = talk.replies.len() as u8;
    let page_size = ui
        .as_deref_mut()
        .map_or(ui::bus::DEFAULT_DIALOG_PAGE_SIZE, Ui::dialog_page_size);
    // Turning-ring pagination for replacement radial wheels (`0`, shoulder
    // buttons, or clicking the centre hub when `offered > page_size`).
    let can_page = usize::from(offered) > page_size;
    let page_step = i32::from(
        (clicked && pointer_hit == Some(ui::over_play::DialogHit::PageNext))
            || (custom_dialog
                && can_page
                && (keys.just_pressed(KeyCode::Digit0)
                    || keys.just_pressed(KeyCode::Numpad0)
                    || pad.any(&[GamepadButton::RightTrigger]))),
    ) - i32::from(
        (clicked && pointer_hit == Some(ui::over_play::DialogHit::PagePrev))
            || (custom_dialog && can_page && pad.any(&[GamepadButton::LeftTrigger])),
    );
    if page_step != 0 && can_page {
        let pages = usize::from(offered).div_ceil(page_size);
        let cur_page = usize::from(input.focus) / page_size;
        let next_page = (cur_page as i32 + page_step).rem_euclid(pages as i32) as usize;
        input.focus = ((next_page * page_size).min(usize::from(offered) - 1)) as u8;
        take(&mut swallowed);
        return;
    }
    let down = once(
        Reply::Down,
        keys.just_pressed(KeyCode::ArrowDown),
        pad.any(&[GamepadButton::DPadDown]),
    );
    let up = once(
        Reply::Up,
        keys.just_pressed(KeyCode::ArrowUp),
        pad.any(&[GamepadButton::DPadUp]),
    );
    let step = i32::from(down) - i32::from(up) - pad.flick.y;
    input.focus = (i32::from(input.focus) + step).rem_euclid(i32::from(offered)) as u8;
    if step != 0
        && let Some((placed, _)) = &placed
    {
        input.scroll = placed.scroll_to(usize::from(input.focus));
    }
    // The reply under the pointer (from `OverPlay::dialog_hit_at`, which covers
    // both stock rows and replacement `ui/dialog.toml` radial wheels without
    // ever hit-testing hidden stock rows).
    let pointed = match pointer_hit {
        Some(ui::over_play::DialogHit::Reply(nth)) => Some(nth),
        _ => None,
    };
    let moved = pointer.map(|(at, _)| at) != *last;
    *last = pointer.map(|(at, _)| at);
    if let Some(nth) = pointed.filter(|nth| *nth < offered && moved) {
        input.focus = nth;
    }
    let digit = DIGITS
        .iter()
        .take(usize::from(offered))
        .position(|(top, pad)| keys.just_pressed(*top) || keys.just_pressed(*pad))
        .map(|nth| nth as u8);
    let nth = digit
        .or(pointed.filter(|_| clicked))
        .or_else(|| confirmed.then_some(input.focus))
        .filter(|nth| *nth < offered);
    if let Some(nth) = nth {
        take(&mut swallowed);
        commit_reply(&mut input, snapshot, own.0, talk, line, nth);
    } else if shared
        && (step != 0 || pointed.is_some() && moved)
        && input.pointed != Some((line, input.focus))
    {
        // The highlight moved by hand: the others see where.
        input.pick = Some(Pick::Point(input.focus));
        input.pointed = Some((line, input.focus));
    }
}

/// Commits a dialogue reply choice (from keyboard, gamepad, stock row click, or
/// replacement `ui/dialog.toml` / `radial_wheel` click), preserving co-op
/// `host_only` pointing and request-to-join parity.
fn commit_reply(
    input: &mut ReplyInput,
    snapshot: &sim::Snapshot,
    own: sim::Seat,
    talk: &sim::script::dialogue::Conversation,
    line: (u32, u64),
    nth: u8,
) {
    let only_points = input
        .host_only(talk)
        .get(usize::from(nth))
        .copied()
        .unwrap_or(false);
    if only_points {
        // A reply the host takes: this player suggests it; in its own
        // conversation, where no player character stands, it picks it,
        // which asks the host in (R5).
        input.pick = Some(if snapshot.asks_host(own, talk) {
            Pick::Reply(nth)
        } else {
            Pick::Point(nth)
        });
        input.pointed = Some((line, nth));
    } else {
        input.pick = Some(Pick::Reply(nth));
        input.answered = Some(line);
    }
}

impl Screen {
    /// The cue that plays voice `name` (a module's voiced line), its clip
    /// read into the sound bank when it is not there (`added`), the oldest
    /// past `VOICES_KEPT` taken out (`forget`; one playing plays on); none
    /// when the module has no such voice.
    pub(crate) fn voice_cue(
        &mut self,
        swap: &SceneSwap,
        name: &str,
        added: &mut Added,
        forget: &mut Forget,
    ) -> Option<String> {
        let cue = format!("vo/{name}");
        if !self.voiced.iter().any(|voiced| voiced.name == name) {
            let resolver = module_resolver(self, swap)?;
            let clip = voice_clip(&resolver, name)?;
            self.voiced
                .push_back(crate::speech::Voice::new(name.to_string(), &clip));
            added.0.push((cue.clone(), clip));
            while self.voiced.len() > VOICES_KEPT {
                let old = self.voiced.pop_front().expect("more than kept");
                forget.0.push(format!("vo/{}", old.name));
            }
        }
        Some(cue)
    }
}

/// Counts fallback main-thread archive opens in [`module_resolver`] (when
/// `swap.resolver` was not pre-opened off-thread). Used by M3-3 probes to prove
/// zero main-thread archive opening during module transitions.
static MAIN_THREAD_RESOLVER_OPENS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

/// Returns how many times `dialogue_view::module_resolver` fell back to opening
/// module archives on the main thread.
pub fn main_thread_resolver_opens() -> u64 {
    MAIN_THREAD_RESOLVER_OPENS.load(std::sync::atomic::Ordering::Relaxed)
}

/// The module's resolver for the scene swap shown, reused from the off-thread
/// `Prepared::resolver` handed in via `SceneSwap` without opening archives on
/// the main thread.
pub(crate) fn module_resolver(screen: &mut Screen, swap: &SceneSwap) -> Option<Resolver> {
    if let Some((generation, resolver)) = &screen.module
        && *generation == swap.generation
    {
        return Some(resolver.clone());
    }
    if let Some(resolver) = &swap.resolver {
        let cloned = (**resolver).clone();
        screen.models.clear();
        screen.module = Some((swap.generation, cloned.clone()));
        return Some(cloned);
    }
    let module = swap.level.module()?;
    MAIN_THREAD_RESOLVER_OPENS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let resolver = screen.install.as_ref()?.resolver(&module.name).ok()?;
    // What was read through another module's resources is not kept.
    screen.models.clear();
    screen.module = Some((swap.generation, resolver.clone()));
    Some(resolver)
}

/// Voiced lines kept read in the sound bank: a line is about a megabyte
/// decoded, and a game speaks thousands.
const VOICES_KEPT: usize = 16;

/// Reads a line's voice and lips with `read`, on a thread that builds no
/// shaders. The shaders are built on the threads of `AsyncComputeTaskPool`.
/// On a slow machine without a shader cache they keep all of those busy for
/// 40 seconds, and the lines spoken in that time had no voice (issue 1354).
fn on_voice_thread<T: Send + 'static>(read: impl FnOnce() -> T + Send + 'static) -> Task<T> {
    IoTaskPool::get_or_init(TaskPool::new).spawn(async move { read() })
}

/// A voiced line's clip (`Clip::kotor`).
fn voice_clip(resolver: &Resolver, name: &str) -> Option<Clip> {
    Clip::kotor(&resolver.voice(name)?.read().ok()?).ok()
}

/// Where a character or object is (units, as cues take places).
pub(crate) fn speaker_at(snapshot: &Snapshot, id: SimId) -> Vec3 {
    snapshot
        .entities
        .iter()
        .find(|entity| entity.id == id)
        .map_or(Vec3::ZERO, |entity| {
            Vec3::from_array(entity.position) / collision::UNIT
        })
}

/// The speaker's head, lip-synced to its line (see the module's docs).
fn lips(
    screen: Option<ResMut<Screen>>,
    presented: Res<PresentedSnapshot>,
    (own, watching): (Option<Res<OwnSeat>>, Res<Watching>),
    (primary, swap, made): (PrimaryScene, Res<SceneSwap>, Option<Res<Made>>),
    models: Query<(Entity, &SceneModel), Without<DormantCell>>,
    mut transforms: Query<&mut Transform>,
    (mut facts, mut spoken): (ResMut<console::DumpFacts>, ResMut<crate::scene::Spoken>),
) {
    spoken.0 = None;
    let (Some(mut screen), Some(own), Some(scene)) = (screen, own, primary.get()) else {
        return;
    };
    // The speaker's mouth as last bound and posed, for dumps.
    if let (Some(fact), Some(face)) = (facts.0.get_mut("dialogue"), screen.face.as_ref()) {
        fact["mouth"] = serde_json::json!({
            "speaker": face.speaker.0, "bound": face.talk.is_some(), "posed": face.posed,
            "coarticulation": face.talk.as_ref().is_some_and(|(_, rig)| rig.is_some()),
        });
    }
    let screen = &mut *screen;
    let snapshot = presented.0.current();
    let speaker = shown(snapshot, own.0, watching.0).map(|talk| SimId(talk.speaker.0));
    let body = speaker.and_then(|speaker| drawn_body(made.as_deref(), scene, snapshot, speaker));
    if screen.face.as_ref().map(|face| (face.speaker, face.body)) != speaker.map(|s| (s, body)) {
        if let Some(Face {
            talk: Some((talk, rig)),
            ..
        }) = screen.face.take()
        {
            talk.rest(&mut transforms);
            if let Some(rig) = rig {
                rig.rest(&mut transforms);
            }
        }
        screen.face = speaker.map(|speaker| Face {
            speaker,
            body,
            talk: None,
            models: 0,
            posed: false,
            glow: None,
        });
    }
    if let Some(face) = screen.face.as_ref()
        && let Some(body) = face.body
        && face.talk.is_none()
        && face.models != scene.models.len()
    {
        let count = scene.models.len();
        let talk = head_talk(screen, (scene, &swap), &models, body);
        let glow = body_glow(screen, (scene, &swap), body);
        if let Some(face) = screen.face.as_mut() {
            face.talk = talk;
            face.glow = glow;
            face.models = count;
        }
    }
    let now = view_ms(&presented.0);
    spoken.0 = spoken_glow(screen, now);
    let Some(face) = screen.face.as_mut() else {
        return;
    };
    let Some((talk, rig)) = &face.talk else {
        return;
    };
    let shapes = screen.lip.as_ref().and_then(|(lip, from, name)| {
        let at = ((now - *from as f64) / 1000.0) as f32;
        (at >= 0.0 && at <= lip.length).then_some((lip, at, name))
    });
    match shapes {
        Some((line, at, name)) => {
            if let Some(rig) = rig {
                let voice = screen
                    .voiced
                    .iter()
                    .find(|v| &v.name == name)
                    .map(|v| v.envelope());
                rig.pose(line, at, voice, &mut transforms);
            } else {
                let (a, b, blend) = line.shapes_at(at);
                let pose = |shape: u8| f32::from(shape) / f32::from(lip::SHAPES) * talk.length();
                talk.pose_from(pose(b), (talk, pose(a)), blend, &mut transforms);
            }
            face.posed = true;
        }
        None if face.posed => {
            talk.rest(&mut transforms);
            if let Some(rig) = rig {
                rig.rest(&mut transforms);
            }
            face.posed = false;
        }
        None => {}
    }
}

/// The body creature `speaker` is drawn in (a scene model): the one its
/// armour or a disguise dressed it in while it wears one (`made::guise`,
/// its own body hidden meanwhile), else its own.
fn drawn_body(
    made: Option<&Made>,
    scene: &crate::viewer::LoadedScene,
    snapshot: &Snapshot,
    speaker: SimId,
) -> Option<usize> {
    if let Some(guise) = made.and_then(|made| made.disguise(speaker)) {
        return Some(guise.body);
    }
    let entity = snapshot.entities.iter().find(|e| e.id == speaker)?;
    let Kind::Object(sim::module::ObjectKind::Creature, object) = entity.kind else {
        return None;
    };
    Some(
        scene
            .creature_views
            .iter()
            .find(|view| view.object == object)?
            .body,
    )
}

/// The mouth of a creature drawn in `body` with its `talk` clip bound, if it
/// has one, read through the module's resources.
fn head_talk(
    screen: &mut Screen,
    (scene, swap): (&crate::viewer::LoadedScene, &SceneSwap),
    models: &Query<(Entity, &SceneModel), Without<DormantCell>>,
    body: usize,
) -> Option<(Animator, Option<crate::speech::Rig>)> {
    let resolver = module_resolver(screen, swap)?;
    // What is hung on its head need not be one (a hood, a mask): the mouth is
    // the first of them with a `talk`, else the body's own (the Handmaiden's
    // face is in `p_handmaidenbb`).
    let hung = crate::face::hung(&scene.models, body);
    hung.chain(std::iter::once(body)).find_map(|mouth| {
        let nodes = &models
            .iter()
            .find(|(_, model)| model.index == mouth)?
            .1
            .nodes;
        let placed = &scene.models[mouth];
        let clip = mouth_clip(&mut screen.models, &resolver, &placed.ir)?;
        let animator = crate::scene::animator(placed, &clip, nodes)?;
        let rig = crate::model_file::load(&resolver, &placed.ir.name)
            .filter(|s| s.speech)
            .and_then(|_| crate::speech::Rig::bind(&placed.ir, nodes, &clip));
        Some((animator, rig))
    })
}

/// The `talk` clip of the speaker drawn in `body`, where it keys a
/// self-illumination. The executable plays the clip on the body as well as
/// on the head hung on it.
fn body_glow(
    screen: &mut Screen,
    (scene, swap): (&crate::viewer::LoadedScene, &SceneSwap),
    body: usize,
) -> Option<Arc<AnimationIr>> {
    let resolver = module_resolver(screen, swap)?;
    let ir = &scene.models[body].ir;
    let clip = crate::viewer::clip(&mut screen.models, &resolver, ir, MOUTH_CLIP).ok()??;
    let glows = (clip.settings.iter().flat_map(|node| &node.keys))
        .any(|(kind, _)| *kind == fmt_odyssey::mdl::CONTROLLER_SELF_ILLUM);
    glows.then_some(clip)
}

/// The clip a speaker's mouth plays its line's shapes on.
const MOUTH_CLIP: &str = "talk";

/// `mouth`'s `talk` clip (its model chain's), if it keys a node `mouth`
/// animates. The mouth is the speaker's hung head, else its body: a body
/// made with its face (`appearance.2da` `modeltype` F and no head, Calo
/// Nord's `n_calonord`) has the head's nodes itself, and plays the clip
/// its own chain has, as reone plays a speaker's `talk` on its body and
/// everything hung on it.
pub(crate) fn mouth_clip(
    cache: &mut BTreeMap<String, Option<ModelIr>>,
    resolver: &Resolver,
    mouth: &ModelIr,
) -> Option<Arc<AnimationIr>> {
    let clip = crate::viewer::clip(cache, resolver, mouth, MOUTH_CLIP).ok()??;
    clip.bind(mouth).iter().any(Option::is_some).then_some(clip)
}

/// Why a voiced line's speaker would not move its lips (`kjk dialogue
/// check`), its look's `head` (a model of its own) and `body` read, and
/// `Some(false)` when neither binds a `talk` (a droid: nothing moves in reone
/// either). The view's mouth (`head_talk`) is whichever of them binds one.
#[cfg(feature = "probes")]
pub fn lips_unmoved(
    cache: &mut BTreeMap<String, Option<ModelIr>>,
    resolver: &Resolver,
    (head, body): (Option<&ModelIr>, &ModelIr),
) -> Option<bool> {
    let mut binds = |model: &ModelIr| mouth_clip(cache, resolver, model).is_some();
    (!(head.is_some_and(&mut binds) || binds(body))).then_some(false)
}

/// How a line's voice falls off: unplaced, as reone and xoreos play a
/// conversation's voice (a speaker far from the shot, Taris's duel
/// announcer, is heard).
const VOICE_FALLOFF: audio::Falloff = audio::Falloff::Unplaced;

/// Why a line's voice `name` is not heard where it plays (`kjk dialogue
/// check`): its clip does not decode, or, cued as the view cues it at its
/// speaker `from` with the camera at `to` (game space, metres), it starts
/// out of earshot.
#[cfg(feature = "probes")]
pub fn voice_unheard(
    resolver: &Resolver,
    name: &str,
    (from, to): (Vec3, Vec3),
) -> Option<&'static str> {
    if voice_clip(resolver, name).is_none() {
        return Some("does not decode");
    }
    let listener = audio::Listener {
        origin: to / asset_ja::UNIT,
        right: Vec3::X,
        ..audio::Listener::default()
    };
    let emitter = audio::Emitter {
        at: from / asset_ja::UNIT,
        entity: Some(1),
        falloff: VOICE_FALLOFF,
    };
    let (left, right) = audio::spatial::gains(&listener, &emitter);
    (left == 0.0 && right == 0.0).then_some("unheard (out of earshot)")
}

/// The voice's probes (`kjk sim probes --only "conversation voice"`): a
/// line's voice is heard unplaced, wherever its speaker stands.
#[cfg(feature = "probes")]
pub fn voice_probes() -> sim::probe::Checks {
    use audio::{Emitter, Falloff, Listener};
    let listener = Listener {
        origin: Vec3::ZERO,
        right: Vec3::X,
        ..Listener::default()
    };
    // Taris's duel announcer, 91 m to the side of the ring's cameras.
    let far = Vec3::X * 91.0 / asset_ja::UNIT;
    let heard = |falloff| {
        audio::spatial::gains(
            &listener,
            &Emitter {
                at: far,
                entity: Some(7),
                falloff,
            },
        )
    };
    let (left, right) = heard(VOICE_FALLOFF);
    let placed = heard(Falloff::Normal);
    vec![(
        "a conversation's voice heard unplaced 91 m off",
        sim::probe::check(
            left > 0.0 && left == right && placed == (0.0, 0.0),
            format!("unplaced ({left}, {right}); placed {placed:?}"),
        ),
    )]
}

/// The names' probes (`kjk sim probes --only "shown names"`): an object's
/// name on the screens has the player's tokens filled in and its braced
/// notes left out (`shown_name`), and so has an item's name in the item
/// cache (`item_filler`). Tokens are matched by their exact case, as both
/// games' executables match them. Without a player the tokens stand as
/// they are.
#[cfg(feature = "probes")]
pub fn name_probes() -> sim::probe::Checks {
    let exile = sim::persona::Persona {
        seat: sim::Seat(0),
        appearance: 0,
        gender: sim::persona::FEMALE,
        portrait: 0,
        name: "Exile".into(),
    };
    let told = Told::default();
    let party = Fill {
        told: &told,
        pc: Some(&exile),
    };
    let alone = Fill {
        told: &told,
        pc: None,
    };
    let item = item_filler(party);
    [
        (
            "the player's name in a placeable's name",
            shown_name("<FullName>'s Kolto Tank", party),
            "Exile's Kolto Tank",
        ),
        (
            "a gender's pair in a name",
            shown_name("<his/her> Footlocker", party),
            "her Footlocker",
        ),
        (
            "braced notes left out",
            shown_name("Lift Controls{to 002EBO}", party),
            "Lift Controls",
        ),
        (
            "no player, the token kept",
            shown_name("<FullName>'s Kolto Tank", alone),
            "<FullName>'s Kolto Tank",
        ),
        (
            "the player's name in an item's name",
            item(b"<FullName>'s Starport Visa"),
            "Exile's Starport Visa",
        ),
        (
            "an item's sort key left out",
            item(b"<FullName> Crystal{01_VD}"),
            "Exile Crystal",
        ),
        (
            "a token in another case kept",
            shown_name("<fullname>", party),
            "<fullname>",
        ),
    ]
    .into_iter()
    .map(|(name, got, wanted)| {
        let got = fmt_odyssey::code_page(&got);
        (name, sim::probe::check(got == wanted, format!("{got:?}")))
    })
    .collect()
}

/// Whether a voice is read within a second while shaders keep every thread
/// of `AsyncComputeTaskPool` busy.
#[cfg(feature = "probes")]
fn voice_read_beside_shaders() -> bool {
    use bevy::tasks::AsyncComputeTaskPool;
    use std::sync::{Arc, mpsc};
    let pool = AsyncComputeTaskPool::get_or_init(TaskPool::new);
    let built = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let shaders: Vec<_> = (0..pool.thread_num() * 2)
        .map(|_| {
            let built = built.clone();
            pool.spawn(async move {
                while !built.load(std::sync::atomic::Ordering::Acquire) {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
            })
        })
        .collect();
    let (sender, voice) = mpsc::channel();
    on_voice_thread(move || sender.send(())).detach();
    let read = voice
        .recv_timeout(std::time::Duration::from_secs(1))
        .is_ok();
    built.store(true, std::sync::atomic::Ordering::Release);
    for shader in shaders {
        block_on(shader);
    }
    read
}

/// Probes that `stop_active_line` cancels an in-flight `PendingVoice` decode
/// even before playback has started (`speaking` is `None`), and hushes a
/// speaking entity when playback has started.
#[cfg(feature = "probes")]
pub fn stop_line_probes() -> sim::probe::Checks {
    let test_screen = || Screen {
        tlk: None,
        showing: Some((1, 0, 100, false)),
        marks: None,
        install: None,
        module: None,
        voiced: VecDeque::new(),
        speaking: None,
        lip: Some((
            Lip {
                length: 1.0,
                keys: Vec::new(),
            },
            100,
            "test".into(),
        )),
        pending_voice: Some(PendingVoice {
            key: (1, 0, 100, false),
            speaker: SimId(42),
            speaker_pos: Vec3::ZERO,
            shown_ms: 100,
            cue: "vo/test".into(),
            name: "test".into(),
            load_clip: true,
            task: on_voice_thread(|| (None, None)),
        }),
        warned_voices: BTreeSet::new(),
        face: None,
        glow_line: None,
        models: BTreeMap::new(),
        chunks: SubtitleChunks::default(),
    };

    let mut pending_screen = test_screen();
    let mut pending_hush = Vec::new();
    stop_active_line(&mut pending_screen, &mut pending_hush);
    let pending_ok = pending_screen.pending_voice.is_none()
        && pending_screen.lip.is_none()
        && pending_hush.is_empty();

    let mut speaking_screen = test_screen();
    speaking_screen.speaking = Some(SimId(42));
    let mut speaking_hush = Vec::new();
    stop_active_line(&mut speaking_screen, &mut speaking_hush);
    let speaking_ok = speaking_screen.pending_voice.is_none()
        && speaking_screen.lip.is_none()
        && speaking_screen.speaking.is_none()
        && speaking_hush == vec![(SimId(42), Channel::Voice)];

    vec![
        ("voice read while every shader thread is busy", {
            let read = voice_read_beside_shaders();
            sim::probe::check(read, format!("read within a second: {read}"))
        }),
        (
            "stop_active_line cancels pending decode before playback starts",
            sim::probe::check(
                pending_ok,
                format!(
                    "pending={}, lip={}, hush={pending_hush:?}",
                    pending_screen.pending_voice.is_some(),
                    pending_screen.lip.is_some()
                ),
            ),
        ),
        (
            "stop_active_line hushes playing speaker",
            sim::probe::check(
                speaking_ok,
                format!(
                    "pending={}, lip={}, speaking={:?}, hush={speaking_hush:?}",
                    speaking_screen.pending_voice.is_some(),
                    speaking_screen.lip.is_some(),
                    speaking_screen.speaking,
                ),
            ),
        ),
    ]
}

/// Probes that `SubtitleChunks` splits `##` dialogue lines across silent
/// follow-up entries and resets on conversation changes.
#[cfg(feature = "probes")]
pub fn subtitle_chunk_probes() -> sim::probe::Checks {
    let s = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    let mut chunks = SubtitleChunks::default();
    let plain = chunks.resolve(1, 0, 100, b"A normal subtitle line.");

    chunks.clear();
    let e6 = chunks.resolve(2, 6, 200, b"First line.##Second line for silent follow-up.");
    let e7 = chunks.resolve(2, 7, 300, b"");
    let e8 = chunks.resolve(2, 8, 400, b"After queue drains.");

    chunks.clear();
    let b1 = chunks.resolve(3, 13, 100, b"Part 1 ##   ## Part 3 ## Part 4");
    let b2 = chunks.resolve(3, 14, 200, b"");
    let b3 = chunks.resolve(3, 15, 300, b"");
    let b4 = chunks.resolve(3, 16, 400, b"");

    chunks.clear();
    let frame1 = chunks.resolve(4, 0, 500, b"Head##Tail");
    let frame2 = chunks.resolve(4, 0, 500, b"Head##Tail");
    let frame3 = chunks.resolve(4, 1, 600, b"");

    chunks.clear();
    let _ = chunks.resolve(5, 0, 100, b"Alpha##Beta");
    chunks.clear();
    let after_clear = chunks.resolve(5, 1, 200, b"Fresh");
    let _ = chunks.resolve(6, 0, 100, b"ConvA##QueuedA");
    let switched = chunks.resolve(7, 0, 200, b"ConvB");

    chunks.clear();
    let nine = b"1##2##3##4##5##6##7##8##9";
    let nine_first = chunks.resolve(8, 0, 100, nine);
    let nine_next = chunks.resolve(8, 1, 200, b"After nine");

    vec![
        (
            "plain subtitle passes through unchanged",
            sim::probe::check(
                plain == b"A normal subtitle line.",
                format!("got {:?}", s(&plain)),
            ),
        ),
        (
            "two-part ## subtitle advances into silent follow-up entry",
            sim::probe::check(
                e6 == b"First line."
                    && e7 == b"Second line for silent follow-up."
                    && e8 == b"After queue drains.",
                format!("e6={:?}, e7={:?}, e8={:?}", s(&e6), s(&e7), s(&e8)),
            ),
        ),
        (
            "whitespace-only ## segment yields blank beat",
            sim::probe::check(
                b1 == b"Part 1" && b2.is_empty() && b3 == b"Part 3" && b4 == b"Part 4",
                format!(
                    "b1={:?}, b2={:?}, b3={:?}, b4={:?}",
                    s(&b1),
                    s(&b2),
                    s(&b3),
                    s(&b4)
                ),
            ),
        ),
        (
            "repeated calls for same entry stay on current chunk",
            sim::probe::check(
                frame1 == b"Head" && frame2 == b"Head" && frame3 == b"Tail",
                format!(
                    "frame1={:?}, frame2={:?}, frame3={:?}",
                    s(&frame1),
                    s(&frame2),
                    s(&frame3)
                ),
            ),
        ),
        (
            "clear and conversation change drop queued chunks",
            sim::probe::check(
                after_clear == b"Fresh" && switched == b"ConvB",
                format!(
                    "after_clear={:?}, switched={:?}",
                    s(&after_clear),
                    s(&switched)
                ),
            ),
        ),
        (
            "more than eight ## chunks remain unsplit",
            sim::probe::check(
                nine_first == nine && nine_next == b"After nine",
                format!(
                    "nine_first={:?}, nine_next={:?}",
                    s(&nine_first),
                    s(&nine_next)
                ),
            ),
        ),
    ]
}
