//! What a story is staged on: the stack and its view model as the steps
//! change them, and what only the game knows (`Source`).

use crate::icons::Kind;
use crate::input::UiInput;
use crate::screen::Stack;
use crate::vm::{
    CharacterView, ChargenView, DisplayChoice, LobbyView, OverheadView, PartySelectionView,
    RequestsView, ViewModel, WorkbenchView,
};

/// What a story needs that only the game knows: the game's assets, and
/// stand-in view models made from the game's tables and rules. A screen's
/// stand-ins (`screens::Registered::stand_in`) and the steps ask for them.
/// The game crate implements it once (`kjk_game::story_stage`).
pub trait Source {
    /// The assets the screens draw with.
    fn assets(&mut self) -> &mut dyn crate::assets::Assets;
    fn game(&self) -> vfs::Game;
    /// An item's name, icon and description, by its template.
    fn item(&mut self, template: &str) -> Option<crate::assets::ItemLook>;
    /// Character creation's choices, read from the game's tables.
    fn chargen(&mut self) -> ChargenView;
    /// The workbench a script opens, or the lab station with `lab`, and
    /// what it can make.
    fn workbench(&mut self, lab: bool) -> WorkbenchView;
    /// The party member the character page shows.
    fn member(&mut self) -> CharacterView;
    /// The stance sets offered, by folder and title.
    fn stances(&mut self) -> Vec<(String, String)>;
    /// The title of the stance set in `folder`.
    fn stance_title(&mut self, folder: &str) -> String;
    /// The lines of the game's credits.
    fn credits(&mut self) -> Vec<Vec<u8>>;
    /// The window sizes a display offers.
    fn displays(&mut self) -> Vec<DisplayChoice>;
    /// The party selection a script opens, with every companion of KOTOR 2
    /// available when `all`.
    fn party(&mut self, all: bool) -> PartySelectionView;
    /// The lobby `lobby` names.
    fn lobby(&mut self, lobby: &Lobby) -> Result<LobbyView, String>;
    /// The bars over two enemies' heads.
    fn duel_bars(&mut self) -> Vec<OverheadView>;
    /// The host's request card, with the keys of `pad` while a pad plays.
    fn requests(&mut self, pad: Option<Kind>) -> RequestsView;
    /// The words of the banner over every screen.
    fn banner(&mut self, banner: Banner) -> String;
    /// Photo mode's corner lines as it first shows them, with the keys of
    /// `pad` while a pad plays.
    fn photo_lines(&mut self, pad: Option<Kind>) -> crate::screens::photo::Lines;
    /// Each button's name in the settings and as `pad` names it.
    fn pad_names(&mut self, pad: Kind) -> Result<Vec<(String, String)>, String>;
    /// `vm`'s member, for the character page and the level-up screen: a
    /// character of the `classes.2da` row `class` at `level`, who has the
    /// experience for the next level.
    fn level(&mut self, vm: &mut ViewModel, class: u8, level: u8) -> Result<(), String>;
}

/// A lobby the lobby screen shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lobby {
    /// The host's view, where the host plays the main character.
    Host,
    /// A guest's view.
    Guest,
    /// The host's view, where the first guest plays the main character.
    Hero,
    /// The first guest's view, where that guest plays the main character.
    HeroGuest,
    /// Every companion of KOTOR 2 recruited, as a mod makes them.
    All,
    /// A guest's view, where the guest flies a remote droid.
    Droid,
    /// The host's view of the save of this id in the saves folder.
    Save(String),
    /// The host's view of the checkpoint at this path.
    Checkpoint(String),
}

/// The banner over every screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Banner {
    /// A break the second player called.
    Break,
    /// A ready check the second player asked for, the third not ready.
    Ready,
}

/// A staged screen, as a step changes it.
pub struct Stage<'a> {
    pub source: &'a mut dyn Source,
    pub vm: &'a mut ViewModel,
    pub stack: &'a mut Stack,
    /// A frame of input with nothing pressed, in the stack's window.
    pub quiet: &'a UiInput,
    /// Where the pointer is.
    pub pointer: &'a mut [f32; 2],
    /// How many times a step changed `vm.settings`. What is drawn over play
    /// keeps its pictures until this changes (`hud_layer::Frame::settings`).
    pub settings: &'a mut u32,
    /// Photo mode's corner lines, after the step `photo on`.
    pub photo: &'a mut Option<crate::screens::photo::Lines>,
    /// The kind of pad the step `pad` played with.
    pub pad: &'a mut Kind,
}

impl Stage<'_> {
    /// The pad in use while one plays.
    pub fn playing(&self) -> Option<Kind> {
        self.vm.pad_playing.then_some(*self.pad)
    }
}
