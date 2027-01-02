//! Open screens, one over another, and the focus on the top one.
//!
//! - The focus moves along a control's `MOVETO` links (by `ID`); where a
//!   direction has none, to the nearest focusable control that way.
//! - A focused list box takes up and down itself, row by row, keeping the
//!   row in view, and in a chain row (KOTOR's feat flow) left and right
//!   cell by cell; activating it activates the row.
//! - The pointer focuses what it is over (through the window's scaling),
//!   in a chain row the cell it is over, and a click activates it (a
//!   second soon after on the same place is a double click); a click on no
//!   control is the screen's (the map page's picture); the wheel scrolls
//!   the list under it.
//! - Typed text goes to the focused control when the screen edits it.
//! - The focus pulses 0.2 to 1 and back in 1.6 s; a pulsing border (the
//!   HUD's level-up mark) 1 to 0.4 and back in 1.5 s, as KOTOR's.
//! - Back closes the screen unless it says otherwise; opening and closing
//!   screens the stack does itself, other intents leave it.
//! - A popup (a root smaller than its frame) over other screens darkens
//!   them.
//! - A list whose rows roll (the credits) rises with the frames' time; the
//!   screen hears when its last row has gone.
//! - A screen may move in or out (`Screen::motion`, the graphics menu's
//!   datapad). While it moves, the stack takes no click or pointer move for
//!   it. A key pressed while it arrives is kept and handled once the move
//!   ends. A key pressed while it leaves for the screen under it is kept,
//!   and that screen handles it once the move ends. A key pressed while it
//!   leaves for play is dropped. A press of a control by its name made
//!   while the screen leaves goes with the screen. Kept keys are handled
//!   one a frame, before any press, and a click while they are handled is
//!   dropped. A press waits for the next frame once a key, a click or
//!   another press has opened or closed a screen.
//! - A double click on a list's row presses the screen's button for it
//!   (`Screen::primary`).
//! - The controls sound as K1's (`GuiSound`): a click clicks, the focus
//!   or a list's cursor coming to a control enters.

use std::collections::{BTreeMap, HashMap};
use std::ops::{Deref, DerefMut};
use std::sync::Mutex;

use fmt_odyssey::gui::{Control, Gui, Kind, Rect};

use crate::assets::Assets;
use crate::draw::{
    DrawList, MenuWidth, Quad, Sizing, SmallFonts, TextScale, Textures, fit, fit_placed,
    image_aspect, sized, window_to_layout,
};
use crate::edit::EditBox;
use crate::input::{Key, UiInput};
use crate::intent::{GuiSound, Intent};
use crate::layout_files::Dock;
use crate::motion::{Motion, Move};
use crate::paint::{
    ControlState, Hint, ListView, Painter, Palette, arrow_at, flow_cell_at, proto_height, row_tall,
    rows_that_fit,
};
use crate::rest::Rest;
use crate::skin::Source;
use crate::strings;
use crate::vm::ViewModel;

/// A screen's name (`main_menu`, `inventory`, …).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ScreenId(pub &'static str);

/// How a list box responds to pointer hover and clicks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ListMode {
    /// Click-to-select list (saves, inventory, store, journal, equip items,
    /// chargen feats): hovering washes the row without changing selection;
    /// clicking selects it; double-clicking or primary button commits.
    #[default]
    Select,
    /// Instant hover-follows-highlight list (dialog replies, container loot,
    /// computer terminal, key mapping, options): hovering moves highlight and
    /// sounds Entered; single click activates immediately.
    Instant,
    /// Display/scroll-only list: pointer hover does not alter selection.
    Scroll,
}

/// One KOTOR layout and what its controls mean.
pub trait Screen: Send + Sync {
    fn id(&self) -> ScreenId;
    /// The layout's resource name, without `.gui`.
    fn layout(&self) -> &str;
    /// How a control shows this frame (the stack adds the focus).
    fn state(&self, _control: &Control, _vm: &ViewModel) -> ControlState {
        ControlState::default()
    }
    /// Whether the stack keeps what `state` gives for the rest of the frame,
    /// until the screen is changed (`Remembering`): for a screen whose rows take long
    /// to make, as the stack asks for a list's about ten times a frame.
    /// Such a screen changes nothing `state` shows where it answers none or
    /// false to `reshapes`, `lists_anew`, `cursor_to`, `jump_to`, `focus_to` or
    /// `reset_lists`, nor in `pointer` and `stick` while both are at rest.
    fn keeps_states(&self) -> bool {
        false
    }
    /// The pad's button just pressed, whose picture beside a box lights.
    fn pushed(&self) -> Option<&crate::screens::section_filter::Pressed<&'static str>> {
        None
    }
    /// Whether nothing of the screen moves by itself now but the focus's pulse:
    /// no note runs out, nothing eases. While nothing happens the stack then
    /// shows what it drew last (`rest`), and calls nothing of the screen.
    fn still(&self) -> bool {
        false
    }
    /// How the list box `list` responds to pointer hover and clicks.
    fn list_mode(&self, _list: &str) -> ListMode {
        ListMode::Select
    }
    /// A control was activated.
    fn press(&mut self, tag: &str, vm: &ViewModel, out: &mut Vec<Intent>);
    /// A list box's row was activated.
    fn row(&mut self, _list: &str, _index: usize, _vm: &ViewModel, _out: &mut Vec<Intent>) {}
    /// A click on row `index`'s words beside its boxes (`paint::on_aside`,
    /// a gun note), in place of `row`. True when the screen took it.
    fn aside(
        &mut self,
        _list: &str,
        _index: usize,
        _vm: &ViewModel,
        _out: &mut Vec<Intent>,
    ) -> bool {
        false
    }
    /// A click on row `index`'s value words at its right end, on a row with
    /// no boxes (`paint::on_value`: "Guns" on the gun switch), in place
    /// of `row`. True when the screen took it.
    fn value(
        &mut self,
        _list: &str,
        _index: usize,
        _vm: &ViewModel,
        _out: &mut Vec<Intent>,
    ) -> bool {
        false
    }
    /// A list box's selected row changed to `index`.
    fn select(&mut self, _list: &str, _index: usize, _vm: &ViewModel) {}
    /// A list box's selected cell changed to `cell` of row `index`.
    fn select_cell(&mut self, _list: &str, _index: usize, _cell: usize, _vm: &ViewModel) {}
    /// The pointer hovered cell `cell` of row `index` in a chain list without
    /// changing its chosen selection.
    fn hover_cell(&mut self, _list: &str, _index: usize, _cell: usize, _vm: &ViewModel) {}
    /// A click on the minus arrow (`back`) or the plus arrow of the control
    /// `tag`, whose state has arrows (`ControlState::arrows`).
    fn arrow(&mut self, _tag: &str, _back: bool, _vm: &ViewModel, _out: &mut Vec<Intent>) {}
    /// A click, before the stack acts on it; true when the screen took it
    /// (a line that a click skips).
    fn clicked(&mut self, _vm: &ViewModel, _out: &mut Vec<Intent>) -> bool {
        false
    }
    /// The focus left the list `list` (the pointer went to another control):
    /// what it only pointed at is read no more.
    fn left(&mut self, _list: &str) {}
    /// A second click on `tag` (the list row or the button the first one
    /// chose or pressed), soon after the first.
    fn double(&mut self, _tag: &str, _vm: &ViewModel, _out: &mut Vec<Intent>) {}
    /// The button a double click on a row of the list `list` presses, the
    /// row chosen by its first click (Buy on a store's row, Equip on an
    /// item's): heard after `double`, unless the button is disabled.
    fn primary(&self, _list: &str) -> Option<&'static str> {
        None
    }
    /// Shown by the game, not opened by the player (the loading screen):
    /// not heard opening or closing.
    fn quiet(&self) -> bool {
        false
    }
    /// The sound a click on the button or list `tag` makes: the default
    /// click, unless the game gives that button a sound of its own.
    fn click_sound(&self, _tag: &str) -> GuiSound {
        GuiSound::Clicked
    }
    /// Back (Escape, gamepad B).
    fn back(&mut self, out: &mut Vec<Intent>) {
        out.push(Intent::Close);
    }
    /// Whether Back throws away what changed on it (its hint says Cancel),
    /// not keeps it.
    fn cancels(&self) -> bool {
        false
    }
    /// The button whose words the pad's hint for Back shows, when Back does
    /// what that button does. None shows Back or Cancel (`cancels`).
    fn back_button(&self) -> Option<&str> {
        None
    }
    /// The button a pad's Menu presses: its OK, Done or Accept; none found
    /// (`ACCEPTS`), Menu closes it as Back does.
    fn accept(&self) -> Option<&str> {
        None
    }
    /// The button a pad's Y presses: its second (`SECONDS`, Default).
    fn second(&self) -> Option<&str> {
        None
    }
    /// The page's own tabs, in order (an item filter's buttons, a log's):
    /// the bumpers step through them where the screen has no menu bar,
    /// the triggers where it has.
    fn tabs(&self) -> Vec<&'static str> {
        Vec::new()
    }
    /// Whether it is under the menu bar, whose tabs the bumpers step.
    fn tab_bar(&self, _vm: &ViewModel) -> bool {
        false
    }
    /// What the hints name the pad's A while `focus` has the focus, where
    /// Select says too little (the presets' Apply preset or Save as
    /// preset). Empty words leave A out of the hints: A does nothing there
    /// (the presets' Apply of the preset in use).
    fn select_hint(&self, _focus: &str, _vm: &ViewModel) -> Option<String> {
        None
    }
    /// Hints of the screen's own, after its face buttons' (A, X, Y) and
    /// before Back, so that the bar reads A, X, Y, then the others, then
    /// Back and the tabs, as a screen's own hints do (`pad_hints`): each a
    /// button (its
    /// name in the settings, `Select`), what it does, and shorter words
    /// for that (`Hint::shorter`).
    fn more_hints(&self, _vm: &ViewModel) -> Vec<Hint> {
        Vec::new()
    }
    /// Words of the screen's own at its foot while the keys play, on the
    /// hint bar's band where the pad's hints stand, so that they read over
    /// the frame's art as the pad's do (the Layout tab's controller type).
    /// A hint here names no buttons.
    fn key_hints(&self, _vm: &ViewModel) -> Vec<Hint> {
        Vec::new()
    }
    /// Whether every button of the pad is the screen's own to read, as
    /// they are while the key entry waits for one to bind. The hint bar
    /// then names none: A would not select and B would not go back.
    fn takes_every_button(&self) -> bool {
        false
    }
    /// The button a pad's X presses on it in place of a double click (a
    /// container's Take all), when it is usable.
    fn pad_x(&self) -> Option<&str> {
        None
    }
    /// A click on row `index` of the list `list` other than a plain left
    /// click (`RowClick`): on a save's row, a right click bookmarks the
    /// save, a middle click renames it, and a Ctrl+click picks it. True
    /// when the screen took it.
    fn other_click(
        &mut self,
        _list: &str,
        _index: usize,
        _click: RowClick,
        _vm: &ViewModel,
        _out: &mut Vec<Intent>,
    ) -> bool {
        false
    }
    /// Whether the list `list` draws its cursor's row as focused while the
    /// pad or the keys move the focus and the list has it. The player then
    /// sees the focus come to the list, also when the cursor's row is the
    /// row already chosen.
    fn shows_cursor(&self, _list: &str) -> bool {
        false
    }
    /// The pad's hints for the buttons that the screen takes itself in
    /// `key` (X, Y and the pad's View button), each as its buttons and its
    /// words. None keeps the stack's own hints for X and Y. Some drops
    /// those and shows these after the hint for A.
    fn pad_hints(&self, _vm: &ViewModel) -> Option<Vec<(&'static [&'static str], Vec<u8>)>> {
        None
    }
    /// Shorter words for a hint of `pad_hints`, in turn, where the bar has
    /// no room for `words` (`Hint::shorter`).
    fn pad_hint_shorter(&self, _words: &[u8]) -> Vec<Vec<u8>> {
        Vec::new()
    }
    /// How far a hold of the pad's Y has gone, 0 to 1, while it is held
    /// for something done at the hold's end (`pad_menu::Hold`): the
    /// hints ring Y's picture.
    fn held(&self) -> Option<f32> {
        None
    }
    /// The pad's button `held` is a hold of, by its settings name: Y
    /// ("North") but where the screen holds another (a question's A).
    fn held_button(&self) -> &'static str {
        "North"
    }
    /// A note at the hint bar's left end, and how opaque it is (fading as
    /// it goes): a save's on the controller menu's tabs.
    fn hint_note(&self) -> Option<(Vec<u8>, f32)> {
        None
    }
    /// The hints along its foot while no pad plays, for what the mouse and
    /// the keys do on it that no button of its own shows (a save's
    /// bookmark, its rename): each the input's icon, drawn in the pad's
    /// buttons' look (`icons::RIGHT_CLICK`), and its words. None shows no
    /// hints.
    fn mouse_hints(&self, _vm: &ViewModel) -> Option<Vec<(&'static str, Vec<u8>)>> {
        None
    }
    /// Whether the list `list` chooses its row as the cursor moves to it
    /// (`select`: the save picked): Activate on a row then does its
    /// primary (Load), as a double click does, not choose it again.
    fn activates_primary(&self, _list: &str) -> bool {
        false
    }
    /// The button whose words name a double click on `tag` when it is no
    /// list (a party slot's Add), for the pad's hint.
    fn double_button(&self, _tag: &str) -> Option<&'static str> {
        None
    }
    /// The list that the scroll keys (Page Up, Page Down and the right
    /// stick) always scroll on this screen, whatever has the focus. With
    /// none, they scroll the focused list when it overflows, else the first
    /// read list that does.
    fn scrolls(&self) -> Option<&str> {
        None
    }
    /// A key before the stack handles it; true when the screen used it.
    fn key(&mut self, _key: Key, _vm: &ViewModel, _out: &mut Vec<Intent>) -> bool {
        false
    }
    /// The text a control edits, when it is an edit box.
    fn edit(&mut self, _tag: &str) -> Option<&mut EditBox> {
        None
    }
    /// The focus moved to `tag` (a description to show for it).
    fn focused(&mut self, _tag: &str, _vm: &ViewModel) {}
    /// A slider moved to `value` (0 to 1).
    fn slide(&mut self, _tag: &str, _value: f32, _out: &mut Vec<Intent>) {}
    /// A key pressed, by name, before anything else sees it; true when the
    /// screen took it (and with it the frame's keys).
    fn raw(&mut self, _key: &str, _vm: &ViewModel, _out: &mut Vec<Intent>) -> bool {
        false
    }
    /// Whether the press `raw` just took leaves the frame's others to it too: the
    /// key entry's button waiting, which both sticks clicked at once are.
    fn raw_more(&self) -> bool {
        false
    }
    /// The edit box that takes typing whatever is focused (KOTOR's
    /// `EDITBOX` is a label).
    fn typing(&self) -> Option<&str> {
        None
    }
    /// A layout drawn under this one, its controls this screen's too (the
    /// in-game menu bar).
    fn under(&self) -> Option<&str> {
        None
    }
    /// The window's size in pixels, each frame before the stack loads the
    /// screen's layout. A screen that draws another layout in a window of
    /// another shape (the graphics menu, which leaves its datapad on a 4:3
    /// window) changes what `layout` gives here.
    fn window(&mut self, _window: (f32, f32), _vm: &ViewModel) {}
    /// Its focus stays on the control it was on when `reshapes` shapes its
    /// layout again (where the control is still there and may take it).
    fn reshape_keeps_focus(&self) -> bool {
        false
    }
    /// Adjusts the layout once it is loaded (a box grown for its text).
    fn shape(&self, _gui: &mut Gui) {}
    /// Like [`Self::shape`], with access to the active runtime UI tokens.
    fn shape_with_tokens(&self, gui: &mut Gui, _tokens: &crate::tokens::UiTokens) {
        self.shape(gui);
    }
    /// True when the screen's view changed what `shape` makes (the action
    /// bar setup page's icon grid, laid out for the icons it shows). The
    /// stack then loads and shapes the layout again, and the screen's first
    /// focus (`first_focus`) takes the focus again, because the controls are
    /// new. The stack asks once a frame, so the screen says it once.
    fn reshapes(&mut self) -> bool {
        false
    }
    /// The pointer this frame, for a screen that drags things with it (the
    /// action bar setup page). The stack calls it every frame the screen is
    /// on top. It comes before the frame's keys, before the pointer moves the
    /// focus, and before a click presses anything.
    fn pointer(&mut self, _pointer: Pointer<'_>, _vm: &ViewModel, _out: &mut Vec<Intent>) {}
    /// The right stick's sideways push (`UiInput::turn`) for `dt` seconds,
    /// each frame the screen is on top.
    fn stick(&mut self, _turn: f32, _dt: f32, _vm: &ViewModel) {}
    /// Measures or adjusts the layout as it was read and shaped, before the
    /// stack stretches it to the window. The stack calls it once for each
    /// layout it loads (the Feedback page's rows made taller, the controls
    /// under the equip page's description box noted).
    fn fit_read(&mut self, _gui: &mut Gui, _textures: &mut dyn Textures, _source: Source) {}
    /// Adjusts the layout at the size it is drawn, measuring its words in
    /// the fonts `source` draws with (a message box grown to them). The
    /// stack calls it after every stretch of a layout it stretches, and
    /// once after `fit_read` for a layout it does not stretch.
    fn fit_drawn(&mut self, _gui: &mut Gui, _textures: &mut dyn Textures, _source: Source) {}
    /// The control focused when the screen opens.
    fn first_focus(&self) -> Option<&str> {
        None
    }
    /// The controls to focus when the screen opens over `vm`, best first:
    /// the stack takes the first one shown and enabled, and passes over an
    /// empty list unless it is the last. By default `first_focus` alone.
    fn first_focuses(&self, _vm: &ViewModel) -> Vec<String> {
        self.first_focus().map(str::to_string).into_iter().collect()
    }
    /// Whether its lists show other rows than when last asked (one slot's
    /// list after another's): their cursors start at the top again.
    fn lists_anew(&mut self) -> bool {
        false
    }
    /// Where the pad or the keys go from the control `from` by `key`, when
    /// the screen sends them into one of its lists rather than to the
    /// nearest control that way: the list's tag, and its last row (true)
    /// or its first (false). With the list empty the focus stays. A tag
    /// that names no list (a button) takes the focus itself. A list is
    /// asked about its own tag when its cursor can go no further that way.
    /// The mouse, which picks its own row, is not asked.
    fn list_entry(&self, _from: &str, _key: Key) -> Option<(&'static str, bool)> {
        None
    }
    /// A list whose cursor the screen puts on a row of its own (the
    /// inventory opened on a datapad): the list takes the focus with its
    /// cursor there. Asked each frame; `None` once it has said.
    fn cursor_to(&mut self, _vm: &ViewModel) -> Option<(&'static str, usize)> {
        None
    }
    /// A list the screen scrolls to a place of its own (a section's
    /// heading, `section_filter`): the list's tag, the row to show at its
    /// top, and the row its cursor goes to, which takes the focus. Asked
    /// each frame; `None` once it has said.
    fn jump_to(&mut self, _vm: &ViewModel) -> Option<(&'static str, usize, usize)> {
        None
    }
    /// Where each of its lists is scrolled to: the row at its top and the
    /// cursor's row, told each frame before `window`.
    fn list_scrolled(&mut self, _list: &str, _first: usize, _row: usize) {}
    /// The control the screen wants the focus on now, by its tag. The stack
    /// asks each frame, before the frame's input, and moves the focus there
    /// when the layout has that control.
    fn focus_to(&mut self, _vm: &ViewModel) -> Option<String> {
        None
    }
    /// Whether the control `tag`, which is shown and enabled, may take the
    /// focus (from the keys, the pad or the pointer) and be pressed. False
    /// for a control that only shows something (the opponent's cards at the
    /// pazaak table), or one the player must not press by accident now.
    fn takes_focus(&self, _tag: &str, _vm: &ViewModel) -> bool {
        true
    }
    /// Whether moving the focus passes the control `tag` by, though the pointer
    /// takes it: one a pad has a button for (the controller menu's tabs, by the
    /// bumpers).
    fn passed_by(&self, _tag: &str, _vm: &ViewModel) -> bool {
        false
    }
    /// Whether Up and Down go round at the ends of the screen's controls.
    /// When nothing takes the focus that way, Up on the top control moves
    /// the focus to the bottom one, and Down on the bottom control moves it
    /// to the top one. The title screen's buttons go round so.
    fn focus_wraps(&self) -> bool {
        false
    }
    /// Called when the stack rewinds this screen (`Stack::rewind`) because
    /// the data behind it changed (for example saves deleted or refreshed).
    fn rewind(&mut self) {}
    /// Whether the stack should reset this screen's list scroll and cursor
    /// positions on this step (for example after switching save character
    /// groups). Checked and cleared once per step.
    fn reset_lists(&mut self) -> bool {
        false
    }
    /// A rolling list's last row has gone (`ListView::roll`); heard each
    /// frame from then on.
    fn rolled(&mut self, _list: &str, _out: &mut Vec<Intent>) {}
    /// A click at `at` (layout pixels, as its controls' extents) on none of
    /// its controls that take one (the map page's picture).
    fn click(&mut self, _gui: &Gui, _at: [f32; 2], _textures: &mut dyn Textures, _vm: &ViewModel) {}
    /// Quads of its own over its layout's controls (the map page's picture
    /// and what lies on it), placed by the layout.
    fn quads(&self, _gui: &Gui, _vm: &ViewModel, _painter: &mut Painter) -> Vec<Quad> {
        Vec::new()
    }
    /// Moves the screen's own animations on by `dt` seconds, while it is
    /// the top screen. `focus` is the control focused at the end of the
    /// last frame. The stack calls this before it takes the frame's input,
    /// so a focus that moves in a frame starts to show in the next frame,
    /// as KOTOR 2's growing class tiles do.
    fn animate(&mut self, _dt: f32, _focus: Option<&str>) {}
    /// The controls that the screen draws larger than the layout has them
    /// now (KOTOR 2's class tiles), each with how far it has grown. The
    /// stack draws them and tests the pointer against them at that size.
    fn grown(&self) -> Vec<(&'static str, Grow)> {
        Vec::new()
    }
    /// The stack opened it, `over` another screen or over nothing (a
    /// console's `ui open`, a catalogue's story).
    fn opened(&mut self, _over: bool) {}
    /// Another screen stands over it this frame, which takes the input: a
    /// press held on it (a hold of the pad's Y) is over, as its letting go
    /// goes to the screen on top.
    fn covered(&mut self) {}
    /// What the player chose earlier in this visit to the menus. The stack
    /// gives it when the screen opens and each frame before `window`.
    fn recall(&mut self, _visit: &Visit) {}
    /// Moves the screen's move in or out on by `dt` seconds, while it is
    /// the top screen, and pushes into `out` what the screen does once the
    /// move ends (closing itself).
    fn advance(&mut self, _dt: f32, _out: &mut Vec<Intent>) {}
    /// How the screen is drawn this frame while it moves in or out
    /// (`crate::motion`). None while it stands still. The stack takes no
    /// input for it while it moves.
    fn motion(&self) -> Option<Motion> {
        None
    }
}

/// What the player chose earlier in one visit to the menus, from the first
/// screen opened to the last one closed, for each screen by its name. The
/// stack forgets the pages chosen when the last screen closes. The tabs
/// last until the game closes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Visit {
    /// The screens whose full-screen page the player chose over their
    /// datapad (`screens::graphics`).
    pages: std::collections::BTreeSet<&'static str>,
    /// The tab that was open last on each screen with tabs.
    tabs: std::collections::BTreeMap<&'static str, usize>,
}

impl Visit {
    /// Whether the player chose `screen`'s full-screen page over its
    /// datapad.
    pub fn page(&self, screen: &str) -> bool {
        self.pages.contains(screen)
    }

    /// The tab that was open last on `screen`, or its first.
    pub fn tab(&self, screen: &str) -> usize {
        self.tabs.get(screen).copied().unwrap_or(0)
    }

    /// Notes what the player chose on a screen (`Remembered`).
    pub fn remember(&mut self, chose: Remembered) {
        if chose.page {
            self.pages.insert(chose.screen);
        } else {
            self.pages.remove(chose.screen);
        }
        if chose.tab == 0 {
            self.tabs.remove(chose.screen);
        } else {
            self.tabs.insert(chose.screen, chose.tab);
        }
    }

    /// The visit after the last screen closed: only the tabs are kept.
    fn ended(&self) -> Visit {
        Visit {
            tabs: self.tabs.clone(),
            ..Visit::default()
        }
    }
}

/// What the player chose on one screen in a visit to the menus
/// (`Intent::Remember`): its full-screen page or its datapad, and its tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Remembered {
    pub screen: &'static str,
    pub page: bool,
    pub tab: usize,
}

/// The pointer in a frame, as a screen that drags hears it
/// (`Screen::pointer`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pointer<'a> {
    /// Where the pointer is, in layout pixels as the controls' extents.
    pub at: Option<[f32; 2]>,
    /// The focusable control under the pointer.
    pub under: Option<&'a str>,
    /// The pointer moved this frame. A pointer resting in the window is
    /// still there each frame, so a screen that follows the pointer only
    /// does so when it moved.
    pub moved: bool,
    /// The main button was pressed this frame.
    pub press: bool,
    /// The main button is held down.
    pub held: bool,
    /// The wheel's notches this frame, up positive.
    pub notches: f32,
}

/// How far a control has grown beyond its extent in the layout
/// (`Screen::grown`). It grows about its centre, by the same amount on
/// every side. The amounts are pixels of the layout as it was read. When
/// KOTOR 2's stretch widens the layout (`stretch`), they widen with it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Grow {
    /// How far each side has moved out now.
    pub by: f32,
    /// How far each side moves out at the most. A 3D view's image is made
    /// at that size (`ControlState::scene_size`), so that the view is not
    /// read again while the control grows.
    pub most: f32,
}

/// Where a list box's view and cursor are.
#[derive(Debug, Clone, Copy, Default)]
struct Cursor {
    first: usize,
    row: usize,
    /// The cell of a chain row.
    cell: usize,
    /// How far a rolling list's rows have risen (layout pixels).
    risen: f32,
    /// The player scrolled it: a list that follows its end stays put.
    pinned: bool,
    /// How far into row `first` a list scrolled by lines is (layout
    /// pixels; `Reach::lines`).
    offset: i32,
    /// The words a list scrolled by lines last showed: other words (another
    /// item's description) start again from their top.
    words: u64,
}

/// How far a list scrolls, and where it is: by rows; or, a fitted list
/// that is read rather than chosen (an item's description, a message,
/// often one row taller than the list), by its text's lines, in layout
/// pixels (`lines`, each row's height and the gap after it).
struct Reach {
    count: usize,
    shown: usize,
    /// The furthest it goes.
    last: usize,
    at: usize,
    /// One step of the wheel or a scroll key.
    step: usize,
    lines: Option<Vec<i32>>,
}

/// What the pointer is currently hovering on the top screen.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Hover {
    tag: String,
    row: Option<(usize, usize)>,
}

/// A screen with what its controls' `state` gave this frame, by tag and place
/// (`Screen::keeps_states`). Any use of the screen that may change it forgets
/// them, and so does the frame's end.
struct Remembering {
    screen: Box<dyn Screen>,
    /// None outside a step, whose view model may be another.
    states: Mutex<Option<HashMap<String, (Rect, ControlState)>>>,
}

impl Remembering {
    /// Starts (`on`) or ends keeping them, with none kept.
    fn keep(&mut self, on: bool) {
        let states = (on && self.screen.keeps_states()).then(HashMap::new);
        self.states = Mutex::new(states);
    }

    /// What `ask` takes from the screen: nothing taken (none, or false) is
    /// nothing changed in it, and the states stay kept.
    fn polled<T: Default + PartialEq>(&mut self, ask: impl FnOnce(&mut dyn Screen) -> T) -> T {
        let told = ask(&mut *self.screen);
        if told != T::default() {
            self.forget();
        }
        told
    }

    fn state(&self, control: &Control, vm: &ViewModel) -> ControlState {
        let kept = || self.states.lock().ok();
        if let Some((place, state)) = kept()
            .as_ref()
            .and_then(|states| states.as_ref()?.get(&control.tag))
            && *place == control.extent
        {
            return state.clone();
        }
        let mut state = self.screen.state(control, vm);
        if let Some(pushed) = self.screen.pushed() {
            pushed.light(&mut state, vm);
        }
        if let Some(states) = kept().as_mut().and_then(|states| states.as_mut()) {
            states.insert(control.tag.clone(), (control.extent, state.clone()));
        }
        state
    }

    /// `Screen::edit`: a control with no text to type in changes nothing.
    fn edit(&mut self, tag: &str) -> Option<&mut EditBox> {
        self.screen.edit(tag)?;
        self.forget();
        self.screen.edit(tag)
    }

    /// Forgets them: the screen changed.
    fn forget(&mut self) {
        if let Ok(Some(states)) = self.states.get_mut() {
            states.clear();
        }
    }
}

impl Deref for Remembering {
    type Target = dyn Screen;
    fn deref(&self) -> &Self::Target {
        &*self.screen
    }
}

impl DerefMut for Remembering {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.forget();
        &mut *self.screen
    }
}

struct Entry {
    screen: Remembering,
    gui: Option<Gui>,
    /// Where `gui` was read.
    source: Source,
    /// The layouts `gui` was loaded from (the screen's, and the one under
    /// it): a screen that changes them is loaded again.
    loaded: (String, Option<String>),
    /// How many times its font's size text was drawn when `gui` was loaded
    /// (`Sizing::text` over `Sizing::pixel`). A layout fitted to its text
    /// when it is read (`Screen::fit_read`) is loaded again when this
    /// changes: the player changed the text scale, or the window crossed a
    /// width where KOTOR 2's text grows.
    text_size: f32,
    /// Set when the layout is a full-screen one (`full_screen`) or one of
    /// KOTOR 2's popups (`popup`): `gui` is then stretched to the window
    /// from it (`stretch`).
    stretched: Option<Stretched>,
    /// Whether the layout is one of KOTOR 2's popups (`popup_named`), as
    /// it was read. It is decided before the layout is stretched, because
    /// `popup` tests the layout against KOTOR 2's 800 × 600 frame. In a wide
    /// window the stretch makes the frame larger, and a centred popup such
    /// as the message box can then reach past 800 across.
    popup: bool,
    /// How much wider and taller `stretch` made the layout than it was
    /// read: (1, 1) when it was not stretched.
    stretch: (f32, f32),
    /// Where its layout file places it in the window, when it says
    /// (`layout_files::Dock`).
    dock: Option<Dock>,
    /// The shares of the window's width and height that a popup over a
    /// docked screen is centred on. They are the middle of that screen's
    /// glass, and are set at each step.
    beside: Option<[f32; 2]>,
    /// `gui` as drawn and hit this frame, with the controls the screen
    /// grows (`Screen::grown`) at their size now; none when it grows none.
    drawn: Option<Gui>,
    /// The extent each control the screen grows has at its largest.
    largest: BTreeMap<&'static str, Rect>,
    focus: Option<String>,
    /// The player has pressed a key, clicked, scrolled or moved the pointer
    /// over the screen since it opened. Until then the focus is chosen
    /// again each frame (`Screen::first_focuses`), so that a control whose
    /// state comes a frame late (a member's sheet) is still the one the
    /// screen opens on.
    touched: bool,
    hovered: Option<Hover>,
    nav: bool,
    lists: BTreeMap<String, Cursor>,
    /// The last click: its control, row and cell, and when.
    clicked: Option<((String, usize, usize), f32)>,
    /// The list whose scrollbar's thumb the pointer drags, and where on
    /// the thumb it took hold (layout pixels from its top).
    dragged: Option<(String, f32)>,
    /// The list whose scrollbar arrow the pointer holds down, so holding
    /// keeps scrolling after the initial delay.
    held_arrow: Option<HeldArrow>,
    clock: f32,
}

/// A scrollbar arrow held down by the pointer (`Entry::held_arrow`): the
/// list's tag, direction (`-1` up, `1` down) and seconds until the next step.
struct HeldArrow {
    tag: String,
    by: i32,
    next: f32,
}

/// A full-screen layout or a popup as read and shaped (`Screen::fit_read`),
/// kept to be stretched again when the window's size or the Interface
/// settings change;
/// and the placement it was last stretched for (none yet when it was just
/// read).
struct Stretched {
    read: Gui,
    placed: Option<Placement>,
    /// Its pictures may keep their shape: it is the game's own layout, not
    /// a mod's (`stretch`).
    pictures: bool,
    /// It is a popup that KOTOR 2 centres in the window (`CENTRED`).
    centred: bool,
}

/// What a full-screen layout is stretched for: a window of `window` pixels,
/// and kjk's Interface settings, the menu's width and whether the game's
/// own pictures keep their shape (`draw::IMAGE_ASPECT`).
#[derive(Clone, Copy, PartialEq)]
struct Placement {
    window: (f32, f32),
    width: MenuWidth,
    pictures: bool,
}

impl Placement {
    /// The placement in a window of `window` pixels with the settings `vm`
    /// has now; each setting that is unset has its default.
    fn of(vm: &ViewModel, window: (f32, f32)) -> Placement {
        let setting = |key: &str| vm.settings.get(key).map(String::as_str);
        Placement {
            window,
            width: setting(MenuWidth::SETTING).map_or(MenuWidth::default(), MenuWidth::named),
            pictures: image_aspect(&vm.settings),
        }
    }

    /// How much `stretch` widens and heightens a full-screen layout. The
    /// stretched frame is a whole number of layout pixels, rounded down, so
    /// that `fit` keeps kjk's scale. With `MenuWidth::UpTo16x9` it is no
    /// wider than 16:9, and `fit` centres it in a wider window. With
    /// `MenuWidth::Kept` the layout keeps its own size, which `fit` scales
    /// evenly.
    fn stretch_by(self) -> (f32, f32) {
        let scale = crate::draw::scale(self.window);
        let tall = (self.window.1 / scale).floor();
        let wide = (self.window.0 / scale).floor();
        let wide = match self.width {
            MenuWidth::Fill => wide,
            MenuWidth::UpTo16x9 => wide.min((tall * 16.0 / 9.0).floor()),
            MenuWidth::Kept => return (1.0, 1.0),
        };
        (wide / KOTOR2_FRAME.0 as f32, tall / KOTOR2_FRAME.1 as f32)
    }

    /// Whether a full-screen layout may be narrower or shorter than the
    /// window, with black bars beside it: then nothing of it is drawn past
    /// its frame.
    fn barred(self) -> bool {
        self.width != MenuWidth::Fill
    }
}

/// What a frame of the stack gives the game.
#[derive(Debug, Default)]
pub struct Frame {
    /// One list per open screen, bottom first.
    pub layers: Vec<DrawList>,
    /// A page drawn over the layers while a screen moves in or out
    /// (`Screen::motion`): the page it arrives from, fading out, or the
    /// screen under it it leaves for, fading in.
    pub over: Option<DrawList>,
    pub intents: Vec<Intent>,
    /// The interface sounds this frame made (`GuiSound`), in order.
    pub sounds: Vec<GuiSound>,
    /// What did not resolve (layouts, textures, fonts).
    pub refusals: Vec<String>,
}

/// What Back did (`Stack::back`): the screens open after it, top last, and
/// the intents it raised.
pub struct Back {
    pub screens: Vec<ScreenId>,
    pub intents: Vec<Intent>,
}

pub type Factory = fn(&str, &ViewModel) -> Option<Box<dyn Screen>>;

pub struct Stack {
    entries: Vec<Entry>,
    factory: Factory,
    clock: f32,
    pub palette: Palette,
    /// The screens are over a live world: it is dimmed under them.
    pub veil_world: bool,
    /// Tags to activate next frame (the console's `ui press`).
    presses: Vec<String>,
    /// Tags to activate later, with the stack's clock at which each is
    /// activated (`press_at`).
    later: Vec<(String, f32)>,
    /// List rows to click next frame, and how many times each: once for a
    /// click, twice for the console's `ui double`.
    row_clicks: Vec<(String, usize, usize)>,
    /// Wheel motion not yet a whole notch (a trackpad's small steps).
    wheel: f32,
    /// The player is down (`fell`).
    down: bool,
    /// A screen as big as its frame was open after the last step.
    covered: bool,
    /// Its frames' layers carry each control's mark (`Stack::mark_controls`).
    marked: bool,
    /// What the player chose in this visit to the menus (`Visit`).
    visit: Visit,
    /// The window's size at the last step, for a screen opened between
    /// steps (`Screen::window`).
    window: (f32, f32),
    /// How the top screen moves this frame, while it moves (`Screen::motion`).
    motion: Option<Motion>,
    /// The keys pressed while the top screen moved, for once it stops.
    held: Vec<Key>,
    /// The page the top screen arrives from, as drawn the frame its move
    /// began (`Move::Arrive`'s `from_page`).
    before: Option<DrawList>,
    /// What the screens drew, while they are at rest.
    rest: Rest,
}

const PULSE: f32 = 1.6;
/// How soon after a click another on the same place is a double click (s).
const DOUBLE_CLICK: f32 = 0.4;
/// A held scrollbar arrow waits this long before repeating, then steps at
/// `ARROW_REPEAT` (matching `ui_input`'s D-pad / stick repeat).
pub(crate) const ARROW_FIRST_REPEAT: f32 = 0.35;
pub(crate) const ARROW_REPEAT: f32 = 0.12;
/// A pulsing border's lowest alpha, and how long it takes to get there.
const PULSING_LOW: f32 = 0.4;
const PULSING_HALF: f32 = 0.75;
/// How far a key moves a slider.
const SLIDE: f32 = 0.05;
/// The longest step, in seconds, that a screen moving in or out moves by
/// in one frame (`Screen::advance`). A slow frame, such as the one that
/// draws the world when the datapad arrives, then holds the move back
/// rather than skipping part of it.
const MOTION_STEP: f32 = 0.05;
/// How dark what is under a popup gets, and the live world under the
/// in-game screens.
const VEIL: f32 = 0.8;
const WORLD_VEIL: f32 = 0.75;
/// How far past its frame, in layout pixels, a screen's veil reaches.
const VEIL_REACH: f32 = 16384.0;

fn focusable(control: &Control) -> bool {
    matches!(
        control.kind,
        Kind::Button | Kind::CheckBox | Kind::Slider | Kind::ListBox
    )
}

/// `control` moved by `dx` and `dy`, with what is in it, its rows and its
/// scroll bar.
pub(crate) fn shift(control: &mut Control, dx: i32, dy: i32) {
    control.extent.left += dx;
    control.extent.top += dy;
    for inner in control
        .children
        .iter_mut()
        .chain(control.proto.as_deref_mut())
        .chain(control.scrollbar.as_deref_mut())
    {
        shift(inner, dx, dy);
    }
}

/// `under`'s controls put first among `gui`'s, placed from `gui`'s root.
fn beneath(gui: &mut Gui, under: Gui) {
    let dx = under.extent.left - gui.extent.left;
    let dy = under.extent.top - gui.extent.top;
    // Its root's frame too, as a panel of its own.
    let root = Control {
        kind: Kind::Panel,
        id: -2,
        tag: under.tag,
        parent: -1,
        extent: Rect {
            left: 0,
            top: 0,
            ..under.extent
        },
        border: under.border,
        color: under.color,
        alpha: under.alpha,
        ..Control::default()
    };
    // Both layouts number their controls from 0, and a control's `MOVETO`
    // links name others by that number. KOTOR 2's menu bar numbers its Map
    // tab 14, and its options page numbers Load Game 14 too. Unless the
    // numbers differ, the page's Up from Gameplay leads to the Map tab.
    // `under`'s numbers move past `gui`'s, links and all.
    let past = gui.walk().map(|control| control.id).max().unwrap_or(-1) + 1;
    fn renumber(control: &mut Control, past: i32) {
        let moved = |id: &mut i32| {
            if *id >= 0 {
                *id += past;
            }
        };
        moved(&mut control.id);
        if let Some(links) = control.moveto.as_mut() {
            for link in [
                &mut links.up,
                &mut links.down,
                &mut links.left,
                &mut links.right,
            ] {
                moved(link);
            }
        }
        for inner in control
            .children
            .iter_mut()
            .chain(control.proto.as_deref_mut())
            .chain(control.scrollbar.as_deref_mut())
        {
            renumber(inner, past);
        }
    }
    let mut controls = vec![root];
    controls.extend(under.controls);
    for control in &mut controls[1..] {
        renumber(control, past);
    }
    for control in &mut controls {
        shift(control, dx, dy);
    }
    controls.append(&mut gui.controls);
    gui.controls = controls;
}

/// The frame KOTOR 2's full-screen layouts are made for.
const KOTOR2_FRAME: (i32, i32) = (800, 600);

/// The colour the hint bar writes its words in for layout `gui`: the
/// colour the layout writes its buttons' words in (not an icon's), passing
/// over a button whose words are lit in the highlight colour
/// (`skin::is_hilight`), as the journal's are, so that every screen's hints
/// share the interface's colour. `None` (the palette's base colour) where
/// no button's words have a colour of their own.
pub fn hint_tint(gui: &Gui) -> Option<[f32; 3]> {
    gui.walk()
        .filter(|control| control.kind == Kind::Button)
        .filter_map(|control| control.text.as_ref())
        .filter(|text| text.strref.is_some() || !text.text.is_empty())
        .map(|text| text.color)
        .find(|color| !color.is_some_and(crate::skin::is_hilight))
        .flatten()
}

/// Whether `gui` is a full-screen layout of KOTOR 2's: its root fills the
/// 800 × 600 frame. Popups (smaller roots) and KOTOR 1's 640 × 480 layouts
/// are not.
fn full_screen(gui: &Gui) -> bool {
    gui.frame() == KOTOR2_FRAME
        && gui.extent.width >= KOTOR2_FRAME.0
        && gui.extent.height >= KOTOR2_FRAME.1
}

/// Whether `gui` is a popup of KOTOR 2's: its root is smaller than its
/// frame, and the frame is no larger than KOTOR 2's 800 × 600 (a message
/// box, the save name box, the container). KOTOR 2 places a popup in the
/// same 800 × 600 frame as its full-screen layouts, though most of its
/// popups were made for KOTOR 1's 640 × 480 one (`stretch`).
///
/// A layout whose root fills a 640 × 480 frame is not a popup by its shape.
/// These are KOTOR 1's full-screen layouts (the galaxy map the campaign
/// draws itself), which keep kjk's placement, scaled evenly and centred.
/// KOTOR 2's pazaak wager box has the same shape, so it is named in
/// `FRAMED` and is a popup by its name (`popup_named`).
fn popup(gui: &Gui) -> bool {
    let (width, height) = gui.frame();
    width <= KOTOR2_FRAME.0
        && height <= KOTOR2_FRAME.1
        && (gui.extent.width < width || gui.extent.height < height)
}

/// The popups whose root fills a whole 640 × 480 frame, by their layouts'
/// names here: the pazaak wager box. KOTOR 2 stretches such a popup in its
/// 800 × 600 frame like any other, root and all, and does not centre it.
/// Its 640 × 480 root then fills four fifths of the window from the top
/// left corner, and the box, which sits in the middle of that root, is
/// drawn up and to the left of the window's middle.
const FRAMED: &[&str] = &["pazaakwager"];

/// Whether the layout `gui`, named `name`, is placed as a popup: by its
/// shape (`popup`), or by its name (`FRAMED`).
fn popup_named(gui: &Gui, name: &str) -> bool {
    popup(gui) || FRAMED.contains(&name)
}

/// The popups KOTOR 2's executable centres in the window once it has
/// stretched them (`stretch`), by their layouts' names here: the message
/// box (its question and message layout, and the datapad's), the save
/// name box, the container, the skill information box
/// and the debug menus.
const CENTRED: &[&str] = &[
    "confirm",
    "datapad",
    "savename",
    "container",
    "skillinfo",
    "debug",
];

/// The frame a layout stretched `by` (`stretch`) is drawn in, in its own
/// pixels: KOTOR 2's 800 × 600 frame stretched.
fn stretched_frame(by: (f32, f32)) -> (i32, i32) {
    let mut frame = Rect {
        left: 0,
        top: 0,
        width: KOTOR2_FRAME.0,
        height: KOTOR2_FRAME.1,
    };
    stretched(&mut frame, by);
    (frame.width, frame.height)
}

/// A full-screen layout or a popup placed as KOTOR 2 places it in a window
/// of `placed.window` pixels: stretched to the window's shape. KOTOR 2's
/// executable makes every screen layout for an 800 × 600 frame. It
/// multiplies the left and width of each panel and of each control on it
/// by the window's width over 800, and their tops and heights by the
/// window's height over 600.
///
/// Here every extent (the root's, every control's, nested ones, list rows'
/// and scrollbars') is multiplied so that the frame becomes the window's
/// shape at kjk's scale (`draw::scale`). `fit` then fills the window with
/// the frame edge to edge, so drawing and hit tests, which both place the
/// layout through `fit`, see the same stretched layout. Text and borders
/// keep their sizes in the display's pixels, as in KOTOR 2
/// (`Sizing::physical`).
///
/// A popup (`popup_named`) is stretched in the same frame, its root's place
/// and size included. KOTOR 2 does this to every popup but the conversation
/// box, which it does not stretch at all. Most popups' layouts were made
/// for a 640 × 480 frame, so KOTOR 2 then moves some of them to the
/// middle of the window (`centred`, the popups in `CENTRED`). The others
/// stay where the stretch puts them. KOTOR 2 scales only the size of four
/// panels, not their place: the container and three of character
/// creation's. Their layouts start at the frame's top left corner, so that
/// comes to the same thing here.
///
/// kjk's Interface option "Menu width" (`placed.width`) may stretch the
/// frame less (`Placement::stretch_by`): no wider than 16:9, or not at all.
/// `fit` then centres the frame, and the stack draws black bars beside it.
/// A popup over such a menu is stretched and centred in that same frame.
///
/// With `own` (the game's own layout, not a mod's) and the Interface option
/// "Maintain image aspect ratio" on (`placed.pictures`), the pictures then
/// keep their shape (`kept_in_shape`), and so do the pieces of art that
/// pictures sit on (`pieces`). That is kjk's deliberate change. A mod's
/// layout is always stretched plainly, as KOTOR 2 does, because widescreen
/// mods are made for the plain stretch.
fn stretch(gui: &mut Gui, placed: Placement, own: bool, centred: bool) {
    /// `kept` is `None` for a list's rows and scrollbar, which are never
    /// pictures, and when no picture keeps its shape.
    fn walk(control: &mut Control, by: (f32, f32), kept: Option<&Kept>) {
        let read = control.extent;
        stretched(&mut control.extent, by);
        if let Some(anchor) = kept.and_then(|kept| kept.anchor(control, read)) {
            control.extent = kept_in_shape(read, anchor, by);
        }
        for inner in &mut control.children {
            walk(inner, by, kept);
        }
        for inner in control
            .proto
            .as_deref_mut()
            .into_iter()
            .chain(control.scrollbar.as_deref_mut())
        {
            walk(inner, by, None);
        }
    }
    let by = placed.stretch_by();
    let kept = (own && placed.pictures).then(|| Kept::of(gui));
    stretched(&mut gui.extent, by);
    for control in &mut gui.controls {
        walk(control, by, kept.as_ref());
    }
    if centred {
        let (width, height) = stretched_frame(by);
        gui.extent.left = (width - gui.extent.width) / 2;
        gui.extent.top = (height - gui.extent.height) / 2;
    }
}

/// `rect` multiplied across by `by.0` and down by `by.1`, as KOTOR 2
/// stretches a layout. Each edge is rounded to a whole pixel on its own, so
/// that controls which meet in the layout still meet when stretched.
pub(crate) fn stretched(rect: &mut Rect, by: (f32, f32)) {
    let edge = |at: i32, by: f32| (at as f32 * by).round() as i32;
    let (right, bottom) = (rect.left + rect.width, rect.top + rect.height);
    rect.left = edge(rect.left, by.0);
    rect.top = edge(rect.top, by.1);
    rect.width = edge(right, by.0) - rect.left;
    rect.height = edge(bottom, by.1) - rect.top;
}

/// `extent` grown about its centre by `by` pixels of the layout as read on
/// every side, at the layout's `stretch` (`Grow`).
pub(crate) fn grown_extent(extent: Rect, by: f32, stretch: (f32, f32)) -> Rect {
    let (dx, dy) = (
        (by * stretch.0).round() as i32,
        (by * stretch.1).round() as i32,
    );
    Rect {
        left: extent.left - dx,
        top: extent.top - dy,
        width: extent.width + 2 * dx,
        height: extent.height + 2 * dy,
    }
}

/// How much longer than it is wide a fill-only picture may be and still
/// keep its shape (`is_picture`). A longer one is a strip of art (a bar, a
/// bevel, a frame's backing) that runs between other controls and is
/// stretched with them, unless it is a panel that pictures sit on
/// (`pieces`).
const STRIP: i32 = 2;

/// Whether `control` is a list, a list's scrollbar, a slider or a progress
/// bar. Its rows and thumb are laid out from its stretched extent, so it is
/// never kept in shape.
fn listed(control: &Control) -> bool {
    matches!(
        control.kind,
        Kind::ListBox | Kind::ScrollBar | Kind::Slider | Kind::Progress
    )
}

/// The art of `control`, of extent `read` in its 800 × 600 layout. It is
/// `None` when the control has words, is `listed`, covers the whole frame
/// (a backdrop) or has no size. Otherwise it says whether the art is a fill
/// image alone, with no corner or edge art.
fn art(control: &Control, read: Rect) -> Option<bool> {
    let worded = control
        .text
        .as_ref()
        .is_some_and(|text| !text.text.is_empty() || text.strref.is_some());
    let backdrop = read.width >= KOTOR2_FRAME.0 && read.height >= KOTOR2_FRAME.1;
    if worded || listed(control) || backdrop || read.width <= 0 || read.height <= 0 {
        return None;
    }
    let border = control.border.as_ref();
    let filled = border.is_some_and(|border| !crate::paint::none(&border.fill));
    let framed = border.is_some_and(|border| {
        !crate::paint::none(&border.corner) || !crate::paint::none(&border.edge)
    });
    Some(filled && !framed)
}

/// Whether `control`, of extent `read` in its 800 × 600 layout, is drawn as
/// a picture (`kept_in_shape`). A picture has no words, is not `listed`,
/// and does not cover the whole frame (a backdrop). It is then one of
/// these:
/// - a square: an icon, a portrait, a logo, or a square button framed
///   round an icon;
/// - a 3D view (`LBL_3D...`);
/// - a fill image with no corner or edge art, at most `STRIP` times as long
///   as it is wide.
///
/// A bordered box, a list, a button with tiled edges and words, a label of
/// words and a strip of art stay stretched.
pub(crate) fn is_picture(control: &Control, read: Rect) -> bool {
    art(control, read).is_some_and(|fill_only| {
        let (long, short) = (read.width.max(read.height), read.width.min(read.height));
        read.width == read.height
            || control.tag.starts_with("LBL_3D")
            || (fill_only && long <= STRIP * short)
    })
}

/// How much longer than it is wide a strip of art may be and still carry
/// the pictures on it as one piece (`pieces`). The equip screen's slot
/// diagram is 2.9 times as long as it is wide. A longer strip is a bar,
/// such as the one under the equip screen's party member, which is 9.6
/// times as long. A bar stays stretched under the controls along it, as
/// they are made to spread along it.
const PANEL: i32 = 4;

/// Whether `control`, of extent `read`, is a panel of art that pictures may
/// sit on: a fill image alone, too long to be a picture (`STRIP`) but no
/// longer than `PANEL` allows.
fn is_panel(control: &Control, read: Rect) -> bool {
    let (long, short) = (read.width.max(read.height), read.width.min(read.height));
    art(control, read) == Some(true) && !is_picture(control, read) && long <= PANEL * short
}

/// Whether `inner` lies wholly within `outer`.
fn within(inner: Rect, outer: Rect) -> bool {
    outer.left <= inner.left
        && outer.top <= inner.top
        && outer.left + outer.width >= inner.left + inner.width
        && outer.top + outer.height >= inner.top + inner.height
}

/// How far apart, in layout pixels, two pictures may stand and still be
/// one piece with the art they sit on (`pieces`). KOTOR 2's equip slots
/// stand 5 to 7 pixels apart.
const NEAR: i32 = 8;

/// Whether `a` and `b` overlap or stand at most `NEAR` pixels apart, across
/// and down.
fn near(a: Rect, b: Rect) -> bool {
    let apart = |a_start: i32, a_size: i32, b_start: i32, b_size: i32| {
        a_start.max(b_start) - (a_start + a_size).min(b_start + b_size)
    };
    apart(a.left, a.width, b.left, b.width) <= NEAR
        && apart(a.top, a.height, b.top, b.height) <= NEAR
}

/// The extent that holds all of `rects`.
fn bounds(rects: &[Rect]) -> Rect {
    let left = rects.iter().map(|rect| rect.left).min().unwrap_or(0);
    let top = rects.iter().map(|rect| rect.top).min().unwrap_or(0);
    let right = rects
        .iter()
        .map(|rect| rect.left + rect.width)
        .max()
        .unwrap_or(0);
    let bottom = rects
        .iter()
        .map(|rect| rect.top + rect.height)
        .max()
        .unwrap_or(0);
    Rect {
        left,
        top,
        width: right - left,
        height: bottom - top,
    }
}

/// The pieces of art in `gui` (as read) that keep their shape as one, each
/// as the extent that holds it. A piece starts from a panel of art
/// (`is_panel`) that a picture of `pictures` lies within, such as the
/// equip screen's diagram under its weapon slots. The pictures near it
/// (`near`) join the piece, and so do the pictures near those in turn,
/// such as the slots above and below the diagram.
///
/// If the panel alone kept its shape, the slots in it would follow it and
/// leave the columns of slots above and below them. If it were stretched,
/// the slots kept in shape would no longer fill the outlines it draws for
/// them. As one piece, the art, its slots and the words written on it all
/// keep their places in it.
fn pieces(gui: &Gui, pictures: &[Rect]) -> Vec<Rect> {
    gui.walk()
        .filter(|control| is_panel(control, control.extent))
        .map(|panel| panel.extent)
        .filter(|&panel| pictures.iter().any(|&picture| within(picture, panel)))
        .map(|panel| {
            let mut piece = vec![panel];
            while let Some(&next) = pictures.iter().find(|&&picture| {
                !piece.contains(&picture) && piece.iter().any(|&member| near(picture, member))
            }) {
                piece.push(next);
            }
            bounds(&piece)
        })
        .collect()
}

/// What keeps its shape in a stretched layout (`stretch`): the extents of
/// its pictures (`is_picture`) and of its pieces of art (`pieces`), as
/// read.
struct Kept {
    pictures: Vec<Rect>,
    pieces: Vec<Rect>,
}

impl Kept {
    fn of(gui: &Gui) -> Kept {
        let pictures: Vec<Rect> = gui
            .walk()
            .filter(|control| is_picture(control, control.extent))
            .map(|control| control.extent)
            .collect();
        let pieces = pieces(gui, &pictures);
        Kept { pictures, pieces }
    }

    /// What `control`, of extent `read`, keeps its shape about, if it keeps
    /// it. Everything within a piece of art keeps its place in the piece,
    /// words included, but for a list. A picture elsewhere keeps its place
    /// in the largest picture it lies within (an icon on a portrait, the
    /// headgear eye on its slot), or else its own centre.
    fn anchor(&self, control: &Control, read: Rect) -> Option<Rect> {
        if let Some(&piece) = self.pieces.iter().find(|&&piece| within(read, piece))
            && !listed(control)
        {
            return Some(piece);
        }
        is_picture(control, read).then(|| {
            self.pictures
                .iter()
                .filter(|&&outer| within(read, outer))
                .max_by_key(|outer| outer.width * outer.height)
                .copied()
                .unwrap_or(read)
        })
    }
}

/// Where a picture of extent `read` (in its 800 × 600 layout) is drawn in a
/// layout stretched `by` (`stretch`). This is kjk's deliberate change from
/// KOTOR 2, modelled on the popular "Widescreen UI Fix" mod: KOTOR 2
/// stretches a square picture to the window's shape, so at 16:9 it is a
/// third wider than it is tall. The mod keeps KOTOR 2's stretch but writes
/// each picture narrower in its layouts so that it comes out in shape: by
/// 0.75 at 16:9 (4:3 over 16:9). The menu bar's tab buttons go from 44 × 44
/// to 33 × 44, the party selection's portraits from 80 × 80 to 60 × 80, and
/// the main menu's logo from 330 × 330 to 248 × 330.
///
/// Here a picture is scaled evenly by the smaller of the two stretches, so
/// it keeps its own width to height and fits where the stretch would put
/// it. It is scaled about `anchor`, the extent it keeps its place in
/// (`Kept::anchor`), as read. That extent's centre stays where the stretch
/// puts it. For a picture on its own, the anchor is the picture itself.
fn kept_in_shape(read: Rect, anchor: Rect, by: (f32, f32)) -> Rect {
    let centre = |rect: Rect| {
        [
            rect.left as f32 + rect.width as f32 / 2.0,
            rect.top as f32 + rect.height as f32 / 2.0,
        ]
    };
    let even = by.0.min(by.1);
    let [ax, ay] = centre(anchor);
    let [cx, cy] = centre(read);
    let (x, y) = (ax * by.0 + (cx - ax) * even, ay * by.1 + (cy - ay) * even);
    let (width, height) = (read.width as f32 * even, read.height as f32 * even);
    let left = (x - width / 2.0).round() as i32;
    let top = (y - height / 2.0).round() as i32;
    Rect {
        left,
        top,
        width: (x + width / 2.0).round() as i32 - left,
        height: (y + height / 2.0).round() as i32 - top,
    }
}

/// Where `key` moves the focus from `from` among `targets`: along the
/// control's `MOVETO` link, else to the nearest target that way.
fn toward<'g>(from: &Control, targets: &[&'g Control], key: Key) -> Option<&'g Control> {
    let linked = from.moveto.map(|links| match key {
        Key::Up => links.up,
        Key::Down => links.down,
        Key::Left => links.left,
        _ => links.right,
    });
    if let Some(id) = linked.filter(|id| *id >= 0)
        && let Some(to) = targets.iter().find(|control| control.id == id)
    {
        return Some(to);
    }
    let direction = match key {
        Key::Up => [0.0, -1.0],
        Key::Down => [0.0, 1.0],
        Key::Left => [-1.0, 0.0],
        _ => [1.0, 0.0],
    };
    let [x, y] = centre(from);
    targets
        .iter()
        .filter(|control| control.tag != from.tag)
        .filter_map(|control| {
            let [cx, cy] = centre(control);
            let (dx, dy) = (cx - x, cy - y);
            let along = dx * direction[0] + dy * direction[1];
            let across = (dx * direction[1] - dy * direction[0]).abs();
            (along > 0.0).then_some((along + 2.0 * across, *control))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, control)| control)
}

/// Where Up or Down moves the focus from `from` round the end, when nothing
/// is that way (`Screen::focus_wraps`). Up goes to the target farthest
/// down, and Down to the target farthest up, each nearest across among
/// those. Left and Right never go round.
fn round<'g>(from: &Control, targets: &[&'g Control], key: Key) -> Option<&'g Control> {
    let back = match key {
        Key::Up => 1.0,
        Key::Down => -1.0,
        _ => return None,
    };
    let [x, y] = centre(from);
    targets
        .iter()
        .filter(|control| control.tag != from.tag)
        .filter_map(|control| {
            let [cx, cy] = centre(control);
            let far = (cy - y) * back;
            (far > 0.0).then_some((far - 2.0 * (cx - x).abs(), *control))
        })
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, control)| control)
}

/// A control's tag, and the tags of the controls that up, down, left and
/// right move the focus to from it.
pub type FocusLink = (String, [Option<String>; 4]);

/// Where up, down, left and right move the focus from each of `targets`,
/// by tag, in that order. A list box takes up and down itself row by row
/// before these apply.
fn links_among(targets: &[&Control]) -> Vec<FocusLink> {
    let keys = [Key::Up, Key::Down, Key::Left, Key::Right];
    targets
        .iter()
        .map(|from| {
            let to = keys.map(|key| toward(from, targets, key).map(|to| to.tag.clone()));
            (from.tag.clone(), to)
        })
        .collect()
}

/// The focus links (`links_among`) of a layout at rest: every control
/// the focus can rest on, none hidden or disabled.
pub fn layout_links(gui: &Gui) -> Vec<FocusLink> {
    let targets: Vec<&Control> = gui.walk().filter(|control| focusable(control)).collect();
    links_among(&targets)
}

fn centre(control: &Control) -> [f32; 2] {
    let e = control.extent;
    [
        e.left as f32 + e.width as f32 / 2.0,
        e.top as f32 + e.height as f32 / 2.0,
    ]
}

fn contains(control: &Control, at: [f32; 2]) -> bool {
    let e = control.extent;
    at[0] >= e.left as f32
        && at[0] <= (e.left + e.width) as f32
        && at[1] >= e.top as f32
        && at[1] <= (e.top + e.height) as f32
}

impl Stack {
    pub fn new(factory: Factory) -> Stack {
        Stack {
            entries: Vec::new(),
            factory,
            clock: 0.0,
            palette: Palette::k1(),
            veil_world: false,
            presses: Vec::new(),
            later: Vec::new(),
            row_clicks: Vec::new(),
            wheel: 0.0,
            down: false,
            covered: false,
            marked: false,
            visit: Visit::default(),
            window: (1920.0, 1080.0),
            motion: None,
            held: Vec::new(),
            before: None,
            rest: Rest::default(),
        }
    }

    /// Whether the player is down, each frame: falling closes every
    /// screen, once; what opens while down (the fall's own panel, the
    /// options) stays.
    pub fn fell(&mut self, down: bool) {
        if down && !self.down {
            self.clear();
        }
        self.down = down;
    }

    pub fn push(&mut self, screen: Box<dyn Screen>) {
        self.rest.end();
        self.entries.push(Entry {
            screen: Remembering {
                screen,
                states: Mutex::new(None),
            },
            gui: None,
            source: Source::Campaign,
            loaded: (String::new(), None),
            text_size: 0.0,
            stretched: None,
            popup: false,
            stretch: (1.0, 1.0),
            dock: None,
            beside: None,
            drawn: None,
            largest: BTreeMap::new(),
            focus: None,
            touched: false,
            hovered: None,
            nav: true,
            lists: BTreeMap::new(),
            clicked: None,
            dragged: None,
            held_arrow: None,
            clock: 0.0,
        });
    }

    pub fn pop(&mut self) {
        self.rest.end();
        self.entries.pop();
        self.forget_if_closed();
    }

    pub fn clear(&mut self) {
        self.rest.end();
        self.entries.clear();
        self.forget_if_closed();
    }

    /// The visit to the menus ends when the last screen closes, and what
    /// the player chose in it is forgotten (`Visit`).
    fn forget_if_closed(&mut self) {
        if self.entries.is_empty() {
            self.visit = self.visit.ended();
            self.motion = None;
            self.held.clear();
            self.before = None;
            self.later.clear();
            self.presses.clear();
            self.row_clicks.clear();
        }
    }

    /// What the player chose in this visit to the menus.
    pub fn visit(&self) -> &Visit {
        &self.visit
    }

    /// How the top screen moves in or out this frame, while it moves
    /// (`crate::motion`).
    pub fn motion(&self) -> Option<Motion> {
        self.motion
    }

    /// Whether a screen named `name` is open.
    pub fn has(&self, name: &str) -> bool {
        self.screens().any(|screen| screen.0 == name)
    }

    /// Closes the screens named `name`, wherever they are in the stack;
    /// those over them stay.
    pub fn close(&mut self, name: &str) {
        let open = self.entries.len();
        self.entries.retain(|entry| entry.screen.id().0 != name);
        if self.entries.len() != open {
            self.rest.end();
        }
        self.forget_if_closed();
    }

    /// The screen named `name` open when `want`, closed when not (as
    /// `close`), whatever else is open.
    pub fn sync(&mut self, name: &str, want: bool, vm: &ViewModel) {
        match (want, self.has(name)) {
            (true, false) => {
                self.open(name, vm);
            }
            (false, true) => self.close(name),
            _ => {}
        }
    }

    /// The screen named `name` starts over: its focus and its lists' rows
    /// as when it opened (what it shows changed under it).
    pub fn rewind(&mut self, name: &str) {
        for entry in &mut self.entries {
            if entry.screen.id().0 == name {
                self.rest.end();
                entry.focus = None;
                entry.hovered = None;
                entry.nav = true;
                entry.lists.clear();
                entry.screen.rewind();
            }
        }
    }

    /// Opens `name` through the factory; false when there is no such
    /// screen.
    pub fn open(&mut self, name: &str, vm: &ViewModel) -> bool {
        match (self.factory)(name, vm) {
            Some(mut screen) => {
                screen.opened(self.is_open());
                screen.recall(&self.visit);
                screen.window(self.window, vm);
                self.push(screen);
                true
            }
            None => false,
        }
    }

    /// The top screen given way to `name`; false (and nothing changed)
    /// when there is no such screen.
    pub fn switch(&mut self, name: &str, vm: &ViewModel) -> bool {
        match (self.factory)(name, vm) {
            Some(mut screen) => {
                self.entries.pop();
                screen.opened(self.is_open());
                screen.recall(&self.visit);
                screen.window(self.window, vm);
                self.push(screen);
                true
            }
            None => false,
        }
    }

    /// The stack's time (s), for what moves with it.
    pub fn clock(&self) -> f32 {
        self.clock
    }

    pub fn top(&self) -> Option<ScreenId> {
        self.entries.last().map(|entry| entry.screen.id())
    }

    /// How far the top screen's hold of the pad's Y has gone, 0 to 1,
    /// while it is held (`Screen::held`): the game rumbles the pad with it.
    pub fn held(&self) -> Option<f32> {
        self.entries.last()?.screen.held()
    }

    /// The pad's button the top screen's hold is of (`Screen::held_button`).
    pub fn held_button(&self) -> Option<&'static str> {
        Some(self.entries.last()?.screen.held_button())
    }

    pub fn screens(&self) -> impl Iterator<Item = ScreenId> {
        self.entries.iter().map(|entry| entry.screen.id())
    }

    /// Each open screen's layout, bottom first, as `Frame::layers` are.
    pub fn layouts(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|entry| entry.screen.layout())
    }

    pub fn is_open(&self) -> bool {
        !self.entries.is_empty()
    }

    pub fn focused(&self) -> Option<&str> {
        let entry = self.entries.last()?;
        if entry.nav {
            entry.focus.as_deref()
        } else {
            entry
                .hovered
                .as_ref()
                .map(|hover| hover.tag.as_str())
                .or(entry.focus.as_deref())
        }
    }

    pub fn hovered(&self) -> Option<&str> {
        self.entries
            .last()?
            .hovered
            .as_ref()
            .map(|hover| hover.tag.as_str())
    }

    pub fn hovered_row(&self) -> Option<(&str, usize)> {
        let hover = self.entries.last()?.hovered.as_ref()?;
        Some((hover.tag.as_str(), hover.row?.0))
    }

    /// Whether the top screen's typing goes into an edit box (a name, an
    /// address): a pad's player needs a keyboard on the screen there.
    pub fn typing(&mut self) -> bool {
        let Some(entry) = self.entries.last_mut() else {
            return false;
        };
        let Some(tag) = entry.typing_tag() else {
            return false;
        };
        entry.screen.edit(&tag).is_some()
    }

    /// The text the top screen's control `tag` edits.
    pub fn edited(&mut self, tag: &str) -> Option<Vec<u8>> {
        let entry = self.entries.last_mut()?;
        entry.screen.edit(tag).map(|edit| edit.text.clone())
    }

    /// The focus links (`links_among`) of the top screen as it is now.
    pub fn focus_links(&self, vm: &ViewModel) -> Vec<FocusLink> {
        let Some(entry) = self.entries.last() else {
            return Vec::new();
        };
        let Some(gui) = entry.shown() else {
            return Vec::new();
        };
        links_among(&entry.focusables(gui, vm))
    }

    /// Carries out the screens' `intents` of one frame. The stack's own
    /// (open, swap, close, a sound) change the stack or go to `frame`'s
    /// sounds, and the others go to `frame.intents` for the game.
    ///
    /// A screen that a game built on kjk leaves out (`ViewModel::shut`)
    /// neither opens nor is swapped to here, whichever screen's button,
    /// tab or key asked for it. The refusal goes to `frame.refusals`. A
    /// screen the game itself opens (`Stack::open`) is not checked.
    ///
    /// `step` is the only caller in play. The method is public so that the
    /// probes (`kjk sim probes`, group "in-game screens") can run a screen's
    /// intents through the same code without a window or a frame.
    pub fn follow(&mut self, intents: Vec<Intent>, vm: &ViewModel, frame: &mut Frame) {
        for intent in intents {
            match intent {
                Intent::Open(name) | Intent::Swap(name) if vm.shut(name) => {
                    frame.refusals.push(format!("screen {name} left out"));
                }
                Intent::SwapFor(name, what) if vm.shut(name) => {
                    frame
                        .refusals
                        .push(format!("screen {name} for {what} left out"));
                }
                Intent::OpenFor(name, what) if vm.shut(name) => {
                    frame
                        .refusals
                        .push(format!("screen {name} for {what} left out"));
                }
                Intent::Open(name) => {
                    if !self.open(name, vm) {
                        frame.refusals.push(format!("screen {name}"));
                    }
                }
                Intent::OpenFor(name, what) => {
                    if !self.open(&format!("{name}:{what}"), vm) {
                        frame.refusals.push(format!("screen {name} for {what}"));
                    }
                }
                Intent::Close => self.pop(),
                Intent::Swap(name) => {
                    if !self.switch(name, vm) {
                        frame.refusals.push(format!("screen {name}"));
                    }
                }
                Intent::SwapFor(name, what) => {
                    if !self.switch(&format!("{name}:{what}"), vm) {
                        frame.refusals.push(format!("screen {name} for {what}"));
                    }
                }
                Intent::CloseAll => self.clear(),
                Intent::Remember(chose) => self.visit.remember(chose),
                Intent::Sound(sound) => frame.sounds.push(sound),
                other => frame.intents.push(other),
            }
        }
    }

    /// Back pressed on the top screen for one frame of `quiet` input. The
    /// stack is left as Back left it.
    pub fn back(&mut self, assets: &mut dyn Assets, vm: &ViewModel, quiet: &UiInput) -> Back {
        let pressed = UiInput {
            keys: vec![Key::Back],
            ..quiet.clone()
        };
        let frame = self.step(assets, vm, &pressed);
        Back {
            screens: self.screens().collect(),
            intents: frame.intents,
        }
    }

    /// Activates `tag` on the top screen next frame. With no screen open,
    /// nothing takes the press, and it is dropped. Returns whether the press
    /// was kept.
    pub fn press(&mut self, tag: &str) -> bool {
        if self.entries.is_empty() {
            return false;
        }
        self.presses.push(tag.to_string());
        true
    }

    /// Activates `tag` on the top screen once `seconds` have passed. With no
    /// screen open, the press is dropped, as `press` drops it.
    pub fn press_after(&mut self, tag: &str, seconds: f32) -> bool {
        if self.entries.is_empty() {
            return false;
        }
        self.later.push((tag.to_string(), self.clock + seconds));
        true
    }

    /// Double-clicks row `row` of the top screen's list `tag` next frame,
    /// as two clicks on it soon after each other.
    pub fn double(&mut self, tag: &str, row: usize) {
        self.row_clicks.push((tag.to_string(), row, 2));
    }

    /// Clicks row `row` of the top screen's list `tag` next frame, as one
    /// click on it.
    pub fn click_row(&mut self, tag: &str, row: usize) {
        self.row_clicks.push((tag.to_string(), row, 1));
    }

    /// How the top screen shows `tag` now, before the focus.
    pub fn state_of(&self, tag: &str, vm: &ViewModel) -> Option<ControlState> {
        let entry = self.entries.last()?;
        let control = entry.gui.as_ref()?.find(tag)?;
        Some(entry.state(control, vm))
    }

    /// The first row the top screen's list `tag` shows, and its cursor row.
    /// The row the top screen's list `tag` draws as focused, when it is a
    /// list of the select kind that shows its cursor
    /// (`Screen::shows_cursor`).
    pub fn cursor_shown(&self, tag: &str) -> Option<usize> {
        let entry = self.entries.last()?;
        let row = entry.lists.get(tag).map_or(0, |cursor| cursor.row);
        entry.cursor_row(tag, entry.active_tag() == Some(tag), Some(row))
    }

    pub fn list_at(&self, tag: &str) -> Option<(usize, usize)> {
        let cursor = self.entries.last()?.lists.get(tag)?;
        Some((cursor.first, cursor.row))
    }

    /// The first row shown and the cursor row of the list `tag` of the
    /// screen at place `at` from the bottom of the stack.
    pub fn list_at_in(&self, at: usize, tag: &str) -> Option<(usize, usize)> {
        let cursor = self.entries.get(at)?.lists.get(tag)?;
        Some((cursor.first, cursor.row))
    }

    /// How far into its first shown row the top screen's list `tag` is
    /// scrolled, in layout pixels, when it is scrolled by lines.
    pub fn list_offset(&self, tag: &str) -> Option<i32> {
        Some(self.entries.last()?.lists.get(tag)?.offset)
    }

    /// Where `tag` sits in the top screen's layout, as shaped and drawn
    /// (grown, `Screen::grown`).
    pub fn extent_of(&self, tag: &str) -> Option<fmt_odyssey::gui::Rect> {
        Some(self.entries.last()?.shown()?.find(tag)?.extent)
    }

    /// The note the top screen shows at the hint bar's left end
    /// (`Screen::hint_note`).
    pub fn hint_note(&self) -> Option<(Vec<u8>, f32)> {
        self.entries.last()?.screen.hint_note()
    }

    /// The top screen's layout, as shaped and drawn.
    pub fn layout_shown(&self) -> Option<&Gui> {
        self.entries.last()?.shown()
    }

    /// The control `tag` of the top screen's layout, as shaped and drawn.
    pub fn control_of(&self, tag: &str) -> Option<fmt_odyssey::gui::Control> {
        self.entries.last()?.shown()?.find(tag).cloned()
    }

    /// The middle of `tag` in the top screen's layout, in the pixels of a
    /// window `window` pixels big, as the screen is drawn and hit there.
    pub fn middle_of(&self, tag: &str, window: (f32, f32)) -> Option<[f32; 2]> {
        let entry = self.entries.last()?;
        let gui = entry.shown()?;
        let (width, height) = entry.frame(gui);
        let (scale, [x, y]) = entry.placed(window, (width as f32, height as f32));
        let extent = gui.find(tag)?.extent;
        let middle = [
            (gui.extent.left + extent.left) as f32 + extent.width as f32 / 2.0,
            (gui.extent.top + extent.top) as f32 + extent.height as f32 / 2.0,
        ];
        Some([x + middle[0] * scale, y + middle[1] * scale])
    }

    /// The pad's hints for the top screen as its bar shows them.
    pub fn hints(&self, assets: &mut dyn Assets, vm: &ViewModel) -> Vec<Hint> {
        let Some(entry) = self.entries.last() else {
            return Vec::new();
        };
        let Some(gui) = entry.shown() else {
            return Vec::new();
        };
        let mut painter = Painter::new(assets, self.palette);
        painter.source = entry.source;
        entry.hints(gui, vm, &painter)
    }

    /// The top screen's words at its foot while the keys play
    /// (`Screen::key_hints`).
    pub fn key_hints(&self, vm: &ViewModel) -> Vec<Hint> {
        (self.entries.last()).map_or_else(Vec::new, |entry| entry.screen.key_hints(vm))
    }

    /// The hints along the top screen's foot as drawn: the pad's while a
    /// pad plays, else the mouse's and the keys' (`Screen::mouse_hints`).
    pub fn foot_hints(&self, assets: &mut dyn Assets, vm: &ViewModel) -> Vec<Hint> {
        let Some(entry) = self.entries.last() else {
            return Vec::new();
        };
        let Some(gui) = entry.shown() else {
            return Vec::new();
        };
        let mut painter = Painter::new(assets, self.palette);
        painter.source = entry.source;
        entry.foot_hints(gui, vm, &painter)
    }

    /// The text the top screen gives `tag`, when it gives one.
    pub fn text_of(&self, tag: &str, vm: &ViewModel) -> Option<Vec<u8>> {
        self.state_of(tag, vm)?.text
    }

    pub fn hidden(&self, tag: &str, vm: &ViewModel) -> bool {
        self.state_of(tag, vm).is_some_and(|state| state.hidden)
    }

    /// The control of the top screen's layout under the pointer, focusable
    /// or not.
    pub fn under_pointer(&self, vm: &ViewModel, input: &UiInput) -> Option<String> {
        let entry = self.entries.last()?;
        let gui = entry.shown()?;
        let (width, height) = entry.frame(gui);
        let size = (width as f32, height as f32);
        let at = window_to_layout(entry.placed(input.window, size), size, input.pointer?)?;
        let at = [
            at[0] - gui.extent.left as f32,
            at[1] - gui.extent.top as f32,
        ];
        let _ = vm;
        gui.walk()
            .filter(|control| contains(control, at))
            .last()
            .map(|control| control.tag.clone())
    }

    /// The focus's alpha now.
    pub fn pulse(&self) -> f32 {
        Stack::pulse_at(self.clock)
    }

    fn pulse_at(clock: f32) -> f32 {
        let phase = (clock % PULSE) / PULSE;
        let rise = if phase < 0.5 {
            phase * 2.0
        } else {
            2.0 - phase * 2.0
        };
        0.2 + 0.8 * rise
    }

    /// From now on each control drawn leaves a mark for a control tree
    /// (`DrawList::marks`), as the headless renders want.
    pub fn mark_controls(&mut self) {
        self.marked = true;
    }

    /// What this frame's painters paint with: the palette, the pulse and
    /// the marks (`crate::paint::Brush`).
    pub fn brush(&self) -> crate::paint::Brush {
        crate::paint::Brush::new(self.palette, self.pulsing(), self.marked)
    }

    /// A pulsing border's alpha now (`ControlState::pulsing`): KOTOR's, 1
    /// down to 0.4 and back up, 0.75 s each way.
    pub fn pulsing(&self) -> f32 {
        Stack::pulsing_at(self.clock)
    }

    fn pulsing_at(clock: f32) -> f32 {
        let phase = (clock % (2.0 * PULSING_HALF)) / PULSING_HALF;
        let fall = if phase < 1.0 { phase } else { 2.0 - phase };
        1.0 - (1.0 - PULSING_LOW) * fall
    }

    /// Whether a screen as big as its frame (not a popup, not one the game
    /// shows by itself) is open.
    pub fn covers_world(&self) -> bool {
        !self.top_docked() && self.has_full_screen()
    }

    /// How wide, in window pixels, the docked screen is in a window of
    /// `window` pixels (`docked`). None when no screen is docked.
    pub fn docked_width(&self, window: (f32, f32)) -> Option<f32> {
        let entry = &self.entries[self.docked()?];
        let (width, height) = entry.frame(entry.gui.as_ref()?);
        let (scale, _) = fit(window, (width as f32, height as f32));
        Some(width as f32 * scale)
    }

    /// The place in the stack of the screen docked to an edge of the window,
    /// with the world visible beside it (`layout_files::Dock`): the top
    /// screen, or the one under the popups on top. None when that screen
    /// is not docked.
    fn docked(&self) -> Option<usize> {
        let at = self.entries.iter().rposition(|entry| {
            entry.dock.is_some()
                || entry.gui.as_ref().is_some_and(|gui| {
                    let (width, height) = entry.frame(gui);
                    gui.extent.width >= width && gui.extent.height >= height
                })
        })?;
        self.entries[at].dock.is_some().then_some(at)
    }

    fn top_docked(&self) -> bool {
        self.docked().is_some()
    }

    /// Whether a screen as big as its frame (not a popup, not one the game
    /// shows by itself) is open. A docked top screen leaves the world in
    /// view, and nothing under it is drawn.
    /// Whether a screen as big as its frame is open, docked or not.
    fn has_full_screen(&self) -> bool {
        self.entries.iter().any(|entry| {
            !entry.screen.quiet()
                && entry.gui.as_ref().is_some_and(|gui| {
                    let (width, height) = entry.frame(gui);
                    gui.extent.width >= width && gui.extent.height >= height
                })
        })
    }

    /// Loads the layout of each screen that has none yet, a full-screen one
    /// or a popup stretched for `placed` (`stretch`), and with `prune`
    /// closes those whose layout does not load (a screen opened this frame
    /// waits for the next). A stretched layout is stretched again when the
    /// window's size or the Interface settings change. A layout is loaded
    /// again when the text size changes, with its screen's focus and its
    /// lists' cursors kept.
    fn load(
        &mut self,
        assets: &mut dyn Assets,
        vm: &ViewModel,
        placed: Placement,
        frame: &mut Frame,
        prune: bool,
    ) {
        let sizing = assets.sizing();
        let text_size = sizing.text / sizing.pixel.max(f32::EPSILON);
        for entry in &mut self.entries {
            let wanted = (
                entry.screen.layout().to_string(),
                entry.screen.under().map(str::to_string),
            );
            if entry.loaded != wanted {
                entry.gui = None;
                entry.stretched = None;
                entry.focus = None;
                entry.hovered = None;
                entry.nav = true;
                entry.lists.clear();
                entry.loaded = wanted;
            }
            if entry.gui.is_some() && entry.screen.polled(|screen| screen.reshapes()) {
                // The controls are new, so the screen's first focus is
                // taken again (it may not have been there before), unless
                // the screen keeps it.
                entry.gui = None;
                entry.stretched = None;
                if !entry.screen.reshape_keeps_focus() {
                    entry.focus = None;
                }
                entry.hovered = None;
                entry.nav = true;
            }
            if entry.gui.is_some() && entry.text_size != text_size {
                entry.gui = None;
                entry.stretched = None;
            }
            if entry.gui.is_none() {
                entry.text_size = text_size;
                match assets.placed_layout(entry.screen.layout()) {
                    Ok((mut gui, source, dock)) => {
                        match entry
                            .screen
                            .under()
                            .map(|name| assets.layout_in(name, source))
                        {
                            Some(Ok(under)) => beneath(&mut gui, under),
                            Some(Err(why)) => frame.refusals.push(format!("layout {why}")),
                            None => {}
                        }
                        entry.screen.shape_with_tokens(&mut gui, assets.tokens());
                        entry.dock = dock;
                        // The conversation is drawn outside the stack, and
                        // KOTOR 2 does not stretch its box either.
                        let name = entry.screen.layout();
                        let popup = popup_named(&gui, name);
                        entry.popup = popup;
                        let stretches =
                            name != crate::screens::dialog::LAYOUT && (full_screen(&gui) || popup);
                        let centred = popup && CENTRED.contains(&name);
                        let pictures = !assets.layout_is_mod(name, source);
                        entry.screen.fit_read(&mut gui, assets, source);
                        entry.stretched = stretches.then(|| Stretched {
                            read: gui.clone(),
                            placed: None,
                            pictures,
                            centred,
                        });
                        // A layout that is not stretched is drawn at the
                        // size it was read. A stretched one is fitted below,
                        // each time it is stretched.
                        if !stretches {
                            entry.screen.fit_drawn(&mut gui, assets, source);
                        }
                        entry.gui = Some(gui);
                        entry.source = source;
                    }
                    Err(why) => frame.refusals.push(format!("layout {why}")),
                }
            }
            if let Some(stretched) = &mut entry.stretched
                && stretched.placed != Some(placed)
            {
                let mut gui = stretched.read.clone();
                stretch(&mut gui, placed, stretched.pictures, stretched.centred);
                // A layout that grows to its words (the message box) is
                // fitted at the size it is drawn, as KOTOR 2's message box
                // grows after its stretch. Its words wrap to the width they
                // are drawn in, and its rows are as tall as their words
                // rather than stretched. Growth fitted before the stretch
                // would be stretched as well, and growth never shrinks.
                entry.screen.fit_drawn(&mut gui, assets, entry.source);
                entry.gui = Some(gui);
                stretched.placed = Some(placed);
            }
            entry.stretch = match &entry.stretched {
                Some(_) => placed.stretch_by(),
                None => (1.0, 1.0),
            };
            if let Some((gui, read)) = entry.take_shown() {
                if entry.screen.polled(|screen| screen.lists_anew()) {
                    entry.lists.clear();
                }
                entry.sync_lists(&gui, vm);
                entry.put_back((gui, read));
            }
        }
        // A screen whose layout does not load closes at once: it would
        // draw nothing and take every key.
        if prune {
            self.entries.retain(|entry| entry.gui.is_some());
        }
    }

    /// A frame of the stack. Its words are KOTOR 2's size: a font pixel
    /// Aspyr's text size in the display's physical pixels however large the
    /// window draws the frames (`Sizing::physical`), as KOTOR 2 draws them.
    /// Fonts are read from the sheets KOTOR 2 picks for the window's
    /// physical width and the "Use Small Fonts" setting (`SmallFonts`), here
    /// and in what is drawn outside the stack after it. kjk's text scale
    /// (`TextScale`) multiplies the size of the words, here and outside the
    /// stack too.
    pub fn step(&mut self, assets: &mut dyn Assets, vm: &ViewModel, input: &UiInput) -> Frame {
        let overrides = crate::draw::kjk_option(&vm.settings, crate::layout_files::OVERRIDES);
        if assets.set_overrides(overrides) {
            for entry in &mut self.entries {
                entry.gui = None;
                entry.stretched = None;
            }
            self.rest.end();
        }
        let window = input.window;
        let small = vm
            .settings
            .get(SmallFonts::SETTING)
            .map_or(SmallFonts::Auto, |value| SmallFonts::named(value));
        let scale = crate::draw::scale(window);
        let text_scale = TextScale::of(&vm.settings);
        let sizing = Sizing::physical(window, input.scale_factor, scale, small, text_scale);
        let before = assets.sizing();
        let from = self.quiet(input).then(|| crate::rest::From {
            input: UiInput {
                dt: 0.0,
                ..input.clone()
            },
            sizing,
            palette: self.palette,
            veiled: self.veil_world,
            generation: assets.generation(),
            vm,
        });
        let pulses = |clock: f32| [Stack::pulse_at(clock), Stack::pulsing_at(clock)];
        if let Some(layers) =
            (from.as_ref()).and_then(|from| self.rest.layers(from, pulses(self.clock + input.dt)))
        {
            self.clock += input.dt;
            assets.set_sizing(before.outside(sizing));
            return Frame {
                layers,
                ..Frame::default()
            };
        }
        for entry in &mut self.entries {
            entry.screen.keep(true);
        }
        let frame = sized(assets, sizing, |assets| self.step_at(assets, vm, input));
        for entry in &mut self.entries {
            entry.screen.keep(false);
        }
        // Nothing asked for, moved or refused, and no timer started meanwhile.
        match from {
            Some(from)
                if self.quiet(input)
                    && frame.over.is_none()
                    && frame.intents.is_empty()
                    && frame.sounds.is_empty()
                    && frame.refusals.is_empty() =>
            {
                self.rest.note(&from, &frame.layers, pulses(self.clock));
            }
            _ => self.rest.end(),
        }
        // The font letter and the text scale stay for what is drawn outside
        // the stack.
        assets.set_sizing(before.outside(sizing));
        frame
    }

    /// Whether the last frame shown was one drawn before (`rest`).
    pub fn resting(&self) -> bool {
        self.rest.found()
    }

    /// Whether nothing happens to the screens this frame: no input, nothing
    /// asked for or due, no text typed, and nothing moving (`Screen::still`).
    fn quiet(&mut self, input: &UiInput) -> bool {
        !input.acts()
            && self.presses.is_empty()
            && self.row_clicks.is_empty()
            && self.later.is_empty()
            && self.held.is_empty()
            && self.motion.is_none()
            && !self.typing()
            && (self.entries.last())
                .is_some_and(|entry| entry.screen.still() && entry.screen.held().is_none())
    }

    fn step_at(&mut self, assets: &mut dyn Assets, vm: &ViewModel, input: &UiInput) -> Frame {
        self.clock += input.dt;
        self.window = input.window;
        let clock = self.clock;
        let (due, later) = std::mem::take(&mut self.later)
            .into_iter()
            .partition(|(_, at)| *at <= clock);
        self.later = later;
        self.presses
            .extend(due.into_iter().map(|(tag, _): (String, f32)| tag));
        let mut frame = Frame::default();
        let placed = Placement::of(vm, input.window);
        let visit = self.visit.clone();
        let covered = self.entries.len().saturating_sub(1);
        for (at, entry) in self.entries.iter_mut().enumerate() {
            if at < covered {
                entry.screen.covered();
            }
            entry.screen.recall(&visit);
            for (tag, cursor) in &entry.lists {
                entry.screen.list_scrolled(tag, cursor.first, cursor.row);
            }
            entry.screen.window(input.window, vm);
        }
        self.load(assets, vm, placed, &mut frame, true);
        let mut intents = Vec::new();
        // Once after an update made the controller's bindings Default, a
        // box over the main menu says so (`pad_menu::original_notice`).
        if self.top().is_some_and(|top| top.0 == "main_menu") {
            intents.extend(crate::screens::pad_menu::original_notice(vm));
        }
        self.wheel += input.wheel;
        let notches = self.wheel.trunc();
        self.wheel -= notches;
        if let Some(entry) = self.entries.last_mut() {
            entry.clock = self.clock;
            entry.regrow();
            let moving = entry.screen.motion();
            entry
                .screen
                .advance(input.dt.min(MOTION_STEP), &mut intents);
            // A screen that opens another by itself (the box that names a preset
            // just saved), or under the main menu's box after an update, takes
            // none of the frame's input: it was not meant for the one opening,
            // and must not open a second beside it.
            let opens = intents.iter().any(Intent::moves);
            // A screen that its move closes this frame takes none of its
            // input. Keys kept during the move back to the screen under it
            // are then that screen's.
            let closing = moving.filter(|motion| motion.kind.closes());
            match entry.screen.motion().or(closing) {
                None if opens => {
                    self.presses.clear();
                    self.row_clicks.clear();
                }
                Some(motion) => {
                    if motion.kind != Move::ToPlay {
                        self.held.extend(input.keys.iter().cloned());
                    }
                    // Presses and row clicks name the closing screen's
                    // controls, so they go with it.
                    if closing.is_some() && entry.screen.motion().is_none() {
                        self.presses.clear();
                        self.row_clicks.clear();
                    }
                }
                None => {
                    // Keys kept through a move are handled one a frame,
                    // before any press or click, so each reaches the screen
                    // the one before left on top. A click then is dropped,
                    // as during the move.
                    let with_held;
                    let (input, presses, row_clicks) = if self.held.is_empty() {
                        (
                            input,
                            std::mem::take(&mut self.presses),
                            std::mem::take(&mut self.row_clicks),
                        )
                    } else {
                        let first = self.held.remove(0);
                        self.held.extend(input.keys.iter().cloned());
                        with_held = UiInput {
                            keys: vec![first],
                            text: String::new(),
                            raw: Vec::new(),
                            click: false,
                            ..input.clone()
                        };
                        (&with_held, Vec::new(), Vec::new())
                    };
                    let pressed = entry.handle(
                        assets,
                        vm,
                        input,
                        notches,
                        (&presses, &row_clicks),
                        &mut intents,
                    );
                    self.presses.splice(0..0, presses.into_iter().skip(pressed));
                    // As KOTOR 2's panels draw after the frame's input, the
                    // screen moves with the focus the input left.
                    let active = entry.active_tag().map(str::to_string);
                    entry.screen.animate(input.dt, active.as_deref());
                }
            }
        }
        self.follow(intents, vm, &mut frame);
        // A screen opened or swapped to this frame is drawn this frame: a
        // tab's swap must not show the world between.
        self.load(assets, vm, placed, &mut frame, false);
        self.motion = self.entries.last().and_then(|entry| entry.screen.motion());
        if self.motion.is_none() {
            self.before = None;
        }
        // KOTOR's in-game screens over the world: the first one opened and
        // the last one closed are heard. The datapad docked over the options
        // page counts as a menu still open.
        let covered = self.has_full_screen();
        if covered != self.covered && self.veil_world {
            frame.sounds.push(if covered {
                GuiSound::PanelAdded
            } else {
                GuiSound::PanelRemoved
            });
        }
        self.covered = covered;
        let (pulse, brush) = (self.pulse(), self.brush());
        let blink = self.clock % 1.0 < 0.5;
        let count = self.entries.len();
        let stepped = assets.sizing();
        let docked = self.docked();
        let beside = self
            .docked_width(input.window)
            .map(|width| [width / 2.0 / input.window.0.max(1.0), 0.5]);
        let motion = self.motion;
        let from_page =
            motion.is_some_and(|motion| motion.kind == Move::Arrive { from_page: true });
        // The screen right under a moving docked screen fades over it. That
        // is the options page it arrives from or leaves for.
        let fading = motion
            .filter(|motion| motion.page > 0.0 && !from_page)
            .and(docked)
            .and_then(|docked| docked.checked_sub(1));
        // The docked screen's glass, in window pixels, and the radius of
        // its corners, once it is drawn.
        let mut glass: Option<([f32; 4], f32)> = None;
        for (at, entry) in self.entries.iter_mut().enumerate() {
            entry.beside = beside.filter(|_| docked.is_some_and(|docked| at > docked));
            // A popup over a datapad is centred on the datapad's screen.
            if let (Some(_), Some(([x, y, w, h], _))) = (entry.beside, glass) {
                entry.beside = Some([
                    (x + w / 2.0) / input.window.0.max(1.0),
                    (y + h / 2.0) / input.window.1.max(1.0),
                ]);
            }
            // Under a docked screen the world shows, not the screens under it.
            if docked.is_some_and(|docked| at < docked) && fading != Some(at) {
                frame.layers.push(DrawList::default());
                continue;
            }
            // A press this frame may have loaded another layout, or changed
            // what the screen grows.
            entry.regrow();
            let mut out = DrawList::default();
            let size = entry.gui.as_ref().map(|gui| {
                let (width, height) = entry.frame(gui);
                (width as f32, height as f32)
            });
            // Each layout is drawn with a physical pixel of its own frame's
            // scale. Its text stays the size the step set, which reads the
            // window's scale.
            let pixel = size.map_or(stepped.pixel, |size| {
                let (scale, _) = fit(input.window, size);
                stepped.at(input.window, input.scale_factor, scale).pixel
            });
            assets.set_sizing(Sizing { pixel, ..stepped });
            let mut painter = brush.painter(assets, entry.source);
            painter.bus = Some(&vm.bus);
            painter.pulse = pulse;
            // A menu's descriptions show their scroll bars at all times. A
            // popup's message shows its bar only while it does not fit. The
            // layout is a popup as it was read (`Entry::popup`). Tested on
            // the stretched layout, the message box failed the test in a
            // 16:9 window, because its right edge stood past 800. Its
            // message then showed a scroll bar though all its words fit.
            painter.menu = entry.gui.is_some() && !entry.popup;
            entry.draw(vm, at + 1 == count, blink, &mut painter, &mut out);
            out.left = entry.dock == Some(Dock::Left);
            out.centre = entry.beside;
            if docked == Some(at)
                && let (Some(screen), Some(size)) = (out.glass, size)
            {
                let (scale, [x, y]) = fit_placed(input.window, size, out.left, None);
                let [left, top, width, height] = screen.rect;
                glass = Some((
                    [
                        x + left * scale,
                        y + top * scale,
                        width * scale,
                        height * scale,
                    ],
                    screen.radius * scale,
                ));
            }
            // A menu narrower or shorter than the window has black bars
            // beside it, and nothing of it shows on them. Nor does anything
            // of a popup stretched in the same frame.
            let barred = size.filter(|&size| {
                let (_, [x, y]) = fit(input.window, size);
                entry.stretched.is_some() && placed.barred() && (x >= 1.0 || y >= 1.0)
            });
            if let Some(size) = barred {
                kept_in_frame(&mut out, size);
            }
            // A docked screen has no veil, so the world shows beside it.
            if let (Some(gui), Some((w, h)), None) = (&entry.gui, size, entry.dock) {
                // Past the frame, to the window's edges whatever its shape
                // and size: a frame is drawn at its own size, so a window
                // can be many frames wide. A popup's veil over a menu with
                // black bars stays on the menu.
                let veil = |reach: f32| [-reach, -reach, w + 2.0 * reach, h + 2.0 * reach];
                let popup = (gui.extent.width as f32) < w || (gui.extent.height as f32) < h;
                if !popup {
                    // KOTOR 2's frame is opaque: black bars beside it in a
                    // window wider (or taller) than the frame.
                    out.quads
                        .insert(0, Quad::solid(veil(VEIL_REACH), [0.0, 0.0, 0.0, 1.0]));
                } else if at > 0 && at + 1 == count {
                    let reach = if barred.is_some() { 0.0 } else { VEIL_REACH };
                    // Over a datapad the veil covers its screen only, to the
                    // rounded corners of its glass, so its frame and the
                    // world beside it stay as bright.
                    let quads = match (entry.beside, glass) {
                        (Some(_), Some(([left, top, width, height], radius))) => {
                            let (scale, [x, y]) =
                                fit_placed(input.window, (w, h), false, entry.beside);
                            crate::draw::rounded(
                                [
                                    (left - x) / scale,
                                    (top - y) / scale,
                                    width / scale,
                                    height / scale,
                                ],
                                radius / scale,
                                1.0 / scale,
                                [0.0, 0.0, 0.0, VEIL],
                            )
                        }
                        _ => vec![Quad::solid(veil(reach), [0.0, 0.0, 0.0, VEIL])],
                    };
                    out.quads.splice(0..0, quads);
                } else if at == 0 && self.veil_world {
                    out.quads.insert(
                        0,
                        Quad::solid(veil(VEIL_REACH), [0.0, 0.0, 0.0, WORLD_VEIL]),
                    );
                }
            }
            // The pad's hints over the top screen while a pad plays; else
            // the screen's own words on the same band (`Screen::key_hints`)
            // and the mouse's and the keys', on a screen that has some.
            if at + 1 == count
                && let (Some(gui), Some(size)) = (entry.shown(), size)
                && let hints = entry.foot_hints(gui, vm, &painter)
                && (!hints.is_empty() || entry.screen.hint_note().is_some())
            {
                let tint = hint_tint(gui);
                let reach = if barred.is_some() || entry.dock.is_some() {
                    0.0
                } else {
                    VEIL_REACH
                };
                // A docked screen's hints run along the whole window's
                // foot, over the world beside it, so that they fit.
                let size = match (entry.dock, size) {
                    (Some(_), (width, height)) => (
                        width.max(input.window.0 * height / input.window.1.max(1.0)),
                        height,
                    ),
                    (None, size) => size,
                };
                let note = entry.screen.hint_note();
                painter.hint_bar(
                    (&vm.pad_kind, tint),
                    (
                        &hints,
                        note.as_ref()
                            .map(|(words, alpha)| (words.as_slice(), *alpha)),
                    ),
                    size,
                    reach,
                    &mut out,
                );
            }
            frame.refusals.append(&mut painter.refusals);
            if let Some(motion) = motion {
                if docked == Some(at) {
                    crate::motion::place(&mut out, &motion);
                }
                if from_page && at + 1 == count && self.before.is_none() {
                    self.before = Some(out.clone());
                }
                if fading == Some(at) {
                    crate::motion::fade(&mut out, motion.page);
                    frame.over = Some(out);
                    frame.layers.push(DrawList::default());
                    continue;
                }
            }
            frame.layers.push(out);
        }
        // The page the docked screen arrives from, as it was drawn the
        // frame the move began, fading over it.
        if let (Some(motion), Some(before)) = (motion, &self.before)
            && docked.is_some_and(|docked| docked + 1 == count)
            && motion.page > 0.0
        {
            let mut over = before.clone();
            crate::motion::fade(&mut over, motion.page);
            frame.over = Some(over);
        }
        assets.set_sizing(stepped);
        frame
    }
}

/// `out` kept inside a frame of `size` layout pixels: its wide 3D views as
/// wide as the frame, and each quad that reaches past the frame clipped to
/// it. A menu with black bars beside it (`Placement::barred`) draws nothing
/// on them.
fn kept_in_frame(out: &mut DrawList, size: (f32, f32)) {
    out.wide.clear();
    for quad in &mut out.quads {
        let [x, y, w, h] = quad.clip.unwrap_or(quad.rect);
        if x >= 0.0 && y >= 0.0 && x + w <= size.0 && y + h <= size.1 {
            continue;
        }
        let (left, top) = (x.max(0.0), y.max(0.0));
        let (right, bottom) = ((x + w).min(size.0), (y + h).min(size.1));
        quad.clip = Some([left, top, (right - left).max(0.0), (bottom - top).max(0.0)]);
    }
}

/// The left mouse button's raw name (`UiInput::raw`).
const LEFT_CLICK: &str = "MouseLeft";
/// The right mouse button's name among a frame's raw keys.
const RIGHT_CLICK: &str = "MouseRight";
/// The middle button's press by name, as the game gives it (`UiInput::raw`).
const MIDDLE_CLICK: &str = "MouseMiddle";

/// A click on a list's row other than a plain left click
/// (`Screen::other_click`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowClick {
    /// The right button.
    Right,
    /// The middle button, the mouse wheel pressed.
    Middle,
    /// The left button with Ctrl held.
    CtrlLeft,
}

/// A screen's OK or Done, as KOTOR's layouts name them, for the pad's
/// Menu where the screen names none (`Screen::accept`; not `BTN_ACCEPT`,
/// which is the party's Add).
const ACCEPTS: &[&str] = &["BTN_OK", "BTN_DONE"];
/// Its second button, for the pad's Y (`Screen::second`).
const SECONDS: &[&str] = &["BTN_DEFAULT"];

/// A list fitted to its text (a message) is read, not chosen.
fn read(control: &Control, state: &ControlState) -> bool {
    state.list.as_ref().map_or(
        control.kind == Kind::ListBox && state.strref.is_some(),
        |list| list.fit && !list.pick,
    )
}

impl Entry {
    fn state(&self, control: &Control, vm: &ViewModel) -> ControlState {
        let mut state = self.screen.state(control, vm);
        vm.bus.apply_bindings(control, &mut state);
        state
    }

    /// Its layout as drawn and hit this frame: grown where its screen grows
    /// controls (`drawn`), else as read.
    fn shown(&self) -> Option<&Gui> {
        self.drawn.as_ref().or(self.gui.as_ref())
    }

    /// Where its layout's frame of `size` sits in a window of `window`
    /// pixels: its scale and its top left corner (`draw::fit_at`).
    fn placed(&self, window: (f32, f32), size: (f32, f32)) -> (f32, [f32; 2]) {
        fit_placed(window, size, self.dock == Some(Dock::Left), self.beside)
    }

    /// The frame its layout `gui` is drawn and hit in, in the layout's
    /// pixels. A stretched layout's is KOTOR 2's 800 × 600 frame stretched
    /// (`stretched_frame`), which a stretched popup's root lies inside.
    /// Any other layout's is its own (`Gui::frame`).
    fn frame(&self, gui: &Gui) -> (i32, i32) {
        match self.stretched {
            Some(_) => stretched_frame(self.stretch),
            None => gui.frame(),
        }
    }

    /// Grows the controls its screen grows now (`Screen::grown`) in a copy
    /// of its layout (`drawn`), at the layout's stretch, and notes how large
    /// each one gets (`largest`). A grown control's children stay where the
    /// layout has them.
    fn regrow(&mut self) {
        let grows = self.screen.grown();
        self.largest.clear();
        self.drawn = None;
        let Some(gui) = self.gui.as_ref().filter(|_| !grows.is_empty()) else {
            return;
        };
        let mut drawn = gui.clone();
        let mut controls: Vec<&mut Control> = drawn.controls.iter_mut().collect();
        while let Some(control) = controls.pop() {
            if let Some((tag, grow)) = grows.iter().find(|(tag, _)| control.tag == *tag) {
                let read = control.extent;
                self.largest
                    .insert(*tag, grown_extent(read, grow.most, self.stretch));
                control.extent = grown_extent(read, grow.by, self.stretch);
            }
            controls.extend(control.children.iter_mut());
        }
        self.drawn = Some(drawn);
    }

    /// Takes its layout as drawn this frame (`shown`) out of it, with the
    /// layout as read when the two differ, to be put back (`put_back`).
    fn take_shown(&mut self) -> Option<(Gui, Option<Gui>)> {
        let gui = self.gui.take()?;
        Some(match self.drawn.take() {
            Some(drawn) => (drawn, Some(gui)),
            None => (gui, None),
        })
    }

    fn put_back(&mut self, (shown, read): (Gui, Option<Gui>)) {
        match read {
            Some(read) => {
                self.drawn = Some(shown);
                self.gui = Some(read);
            }
            None => self.gui = Some(shown),
        }
    }

    /// The controls the focus can rest on, in layout order.
    fn focusables<'g>(&self, gui: &'g Gui, vm: &ViewModel) -> Vec<&'g Control> {
        gui.walk()
            .filter(|control| focusable(control))
            .filter(|control| {
                let state = self.state(control, vm);
                !state.hidden
                    && !state.disabled
                    && !read(control, &state)
                    && self.screen.takes_focus(&control.tag, vm)
            })
            .collect()
    }

    /// The row a list of the select kind draws as focused: its cursor's
    /// row (`row`) while the pad or the keys move the focus and the list
    /// has it (`focused`), where the screen shows the cursor
    /// (`Screen::shows_cursor`).
    fn cursor_row(&self, tag: &str, focused: bool, row: Option<usize>) -> Option<usize> {
        (self.nav && focused && self.screen.shows_cursor(tag))
            .then_some(row)
            .flatten()
    }

    /// Whether `tag` is one of the menu bar's tabs over an in-game page
    /// (`tabs::TABS`), or one its screen has moving pass by
    /// (`Screen::passed_by`). The pad and the keys never step to them, and the
    /// focus never starts on one: the bumpers turn the pages. The mouse
    /// still clicks them.
    fn bar_tab(&self, tag: &str, vm: &ViewModel) -> bool {
        self.screen.passed_by(tag, vm)
            || (self.screen.tab_bar(vm)
                && (crate::screens::tabs::TABS.iter()).any(|(button, _, _)| *button == tag))
    }

    fn active_tag(&self) -> Option<&str> {
        if self.nav {
            self.focus.as_deref()
        } else {
            self.hovered.as_ref().map(|hover| hover.tag.as_str())
        }
    }

    fn instant_row(&self, gui: &Gui) -> Option<(String, usize)> {
        let tag = self.active_tag()?;
        let is_instant = gui.find(tag).is_some_and(|c| c.kind == Kind::ListBox)
            && self.screen.list_mode(tag) == ListMode::Instant;
        if !is_instant {
            return None;
        }
        let row = if self.nav {
            self.lists.get(tag).map_or(0, |cursor| cursor.row)
        } else {
            self.hovered.as_ref()?.row?.0
        };
        Some((tag.to_string(), row))
    }

    fn handle(
        &mut self,
        textures: &mut dyn Textures,
        vm: &ViewModel,
        input: &UiInput,
        notches: f32,
        (presses, row_clicks): (&[String], &[(String, usize, usize)]),
        out: &mut Vec<Intent>,
    ) -> usize {
        let Some((gui, read)) = self.take_shown() else {
            return presses.len();
        };
        if self.screen.polled(|screen| screen.lists_anew()) {
            self.lists.clear();
        }
        self.sync_lists(&gui, vm);
        self.normalize_list_cursors(&gui, vm);
        if let Some((tag, row)) = self.screen.polled(|screen| screen.cursor_to(vm))
            && let Some((count, shown)) = self.rows(&gui, vm, tag)
            && row < count
            && !self.is_section(&gui, vm, tag, row)
        {
            // The screen's own choice of focus stands from now on.
            self.touched = true;
            self.focus = Some(tag.to_string());
            self.nav = true;
            self.hovered = None;
            let cursor = self.lists.entry(tag.to_string()).or_default();
            cursor.row = row;
            Entry::keep_in_view(cursor, shown);
            if self.screen.list_mode(tag) != ListMode::Scroll {
                self.screen.select(tag, row, vm);
            }
        }
        if let Some((tag, first, row)) = self.screen.polled(|screen| screen.jump_to(vm))
            && let Some((count, shown)) = self.rows(&gui, vm, tag)
            && row < count
        {
            self.touched = true;
            self.focus = Some(tag.to_string());
            self.nav = true;
            self.hovered = None;
            let cursor = self.lists.entry(tag.to_string()).or_default();
            cursor.row = row;
            cursor.first = first.min(count.saturating_sub(shown));
            Entry::keep_in_view(cursor, shown);
            if self.screen.list_mode(tag) != ListMode::Scroll {
                self.screen.select(tag, row, vm);
            }
        }
        // The focus as it was before the screen's own move of it, so that
        // the screen is told of that move too (`Screen::focused`).
        let before = self.active_tag().map(str::to_string);
        let before_focus = self.focus.clone();
        let before_instant = self.instant_row(&gui);
        if let Some(tag) = self.screen.polled(|screen| screen.focus_to(vm))
            && gui.find(&tag).is_some()
        {
            self.touched = true;
            self.focus = Some(tag);
            self.nav = true;
            self.hovered = None;
        }
        let rows: BTreeMap<String, (usize, usize)> = self
            .lists
            .iter()
            .map(|(tag, cursor)| (tag.clone(), (cursor.row, cursor.cell)))
            .collect();
        let start = out.len();
        let pressed = self.respond(&gui, textures, vm, input, notches, presses, out);
        for (tag, row, clicks) in row_clicks {
            self.click_row(&gui, vm, tag, (*row, *clicks), out);
        }
        self.roll(&gui, textures, vm, input.dt, out);
        let after = self.active_tag().map(str::to_string);
        let after_instant = self.instant_row(&gui);
        // KOTOR's controls sound Entered as focus/hover enters a button or an
        // Instant list row, or as keyboard/pad navigation moves through any
        // list — never on screen open, empty space, or Select/Scroll row hover.
        // The focus first chosen again as the screen opens (`touched`) moves
        // silently: the player has done nothing yet.
        let entered = if !self.touched {
            false
        } else if self.nav {
            (before_focus.is_some() && self.focus != before_focus)
                || (before.is_some() && after != before)
                || self
                    .lists
                    .iter()
                    .any(|(tag, cursor)| rows.get(tag).map_or(0, |(row, _)| *row) != cursor.row)
        } else {
            let enter_new_control = after != before
                && after.as_deref().is_some_and(|tag| {
                    !gui.find(tag).is_some_and(|c| c.kind == Kind::ListBox)
                        || self.screen.list_mode(tag) == ListMode::Instant
                });
            let enter_instant_row = after_instant.is_some() && after_instant != before_instant;
            enter_new_control || enter_instant_row
        };
        if entered {
            out.insert(start, Intent::Sound(GuiSound::Entered));
        }
        if after != before {
            if let Some(tag) = &before {
                self.screen.left(tag);
            }
            if let Some(tag) = &after {
                self.screen.focused(tag, vm);
                if self.nav
                    && let Some(cursor) = self.lists.get(tag)
                    && self.screen.list_mode(tag) != ListMode::Scroll
                {
                    self.screen.select(tag, cursor.row, vm);
                    self.screen.select_cell(tag, cursor.row, cursor.cell, vm);
                }
            }
        }
        if self.screen.polled(|screen| screen.lists_anew()) {
            self.lists.clear();
        }
        self.sync_lists(&gui, vm);
        self.put_back((gui, read));
        pressed
    }

    #[allow(clippy::too_many_arguments)]
    fn respond(
        &mut self,
        gui: &Gui,
        textures: &mut dyn Textures,
        vm: &ViewModel,
        input: &UiInput,
        notches: f32,
        presses: &[String],
        out: &mut Vec<Intent>,
    ) -> usize {
        self.forget_scrolled(gui, vm);
        let targets = self.focusables(gui, vm);
        let valid = |tag: &str| targets.iter().any(|control| control.tag == tag);
        // A control the pointer rests on that has hidden since (a box's
        // answer took it away) is no longer pointed at: else the next key
        // would put the focus on it.
        if self
            .hovered
            .as_ref()
            .is_some_and(|hover| !valid(&hover.tag))
        {
            self.hovered = None;
        }
        // A button held down from the screen before (the click on a tab that
        // swapped to this one) is not the player acting here.
        self.touched |= !input.keys.is_empty()
            || !input.raw.is_empty()
            || !input.text.is_empty()
            || input.moved
            || input.click
            || notches != 0.0
            || !presses.is_empty();
        if !self.touched || !self.focus.as_deref().is_some_and(valid) {
            let wanted = self.screen.first_focuses(vm);
            let last = wanted.len().saturating_sub(1);
            let empty = |tag: &str| self.rows(gui, vm, tag).is_some_and(|(rows, _)| rows == 0);
            self.focus = (wanted.iter().enumerate())
                .find(|(at, tag)| valid(tag) && (*at == last || !empty(tag)))
                .map(|(_, tag)| tag.to_string())
                .or_else(|| {
                    (targets.iter())
                        .find(|control| !self.bar_tab(&control.tag, vm))
                        .map(|control| control.tag.clone())
                });
        }
        let origin = [gui.extent.left as f32, gui.extent.top as f32];
        let (width, height) = self.frame(gui);
        let size = (width as f32, height as f32);
        let pointed = input.pointer.and_then(|point| {
            let at = window_to_layout(self.placed(input.window, size), size, point)?;
            Some([at[0] - origin[0], at[1] - origin[1]])
        });
        let under = pointed.and_then(|at| {
            let control = targets.iter().rev().find(|control| contains(control, at))?;
            Some((control.tag.clone(), at))
        });
        let pointer = Pointer {
            at: pointed,
            under: under.as_ref().map(|(tag, _)| tag.as_str()),
            moved: input.moved,
            press: input.click,
            held: input.held,
            notches,
        };
        // A pointer and a stick at rest change nothing.
        let told = out.len();
        self.screen.polled(|screen| {
            screen.pointer(pointer, vm, out);
            screen.stick(input.turn, input.dt, vm);
            input.acts() || notches != 0.0 || out.len() != told
        });
        // A right click, a middle click or a Ctrl+click on a list's row is
        // the row's own (a save bookmarked, renamed or picked), where the
        // screen takes it.
        let click = if input.raw.iter().any(|key| key == RIGHT_CLICK) {
            Some(RowClick::Right)
        } else if input.raw.iter().any(|key| key == MIDDLE_CLICK) {
            Some(RowClick::Middle)
        } else if input.click && input.ctrl {
            Some(RowClick::CtrlLeft)
        } else {
            None
        };
        if let Some(click) = click
            && let Some((tag, at)) = &under
            && gui
                .find(tag)
                .is_some_and(|control| control.kind == Kind::ListBox)
            && let Some((row, _)) = self.row_at(gui, textures, vm, tag, *at)
            && self.screen.other_click(tag, row, click, vm, out)
        {
            return presses.len();
        }
        // A left click on a control is the control's, not a press to bind.
        let raw = input
            .raw
            .iter()
            .filter(|key| !(key.as_str() == LEFT_CLICK && under.is_some()));
        let mut took = false;
        for key in raw {
            took |= self.screen.raw(key, vm, out);
            if took && !self.screen.raw_more() {
                break;
            }
        }
        if took {
            return presses.len();
        }
        if input.moved && self.dragged.is_none() && self.held_arrow.is_none() {
            self.nav = false;
            match &under {
                Some((tag, at))
                    if gui
                        .find(tag)
                        .is_some_and(|control| control.kind == Kind::ListBox) =>
                {
                    match self.row_at(gui, textures, vm, tag, *at) {
                        Some((row, cell)) => {
                            let mode = self.screen.list_mode(tag);
                            self.hovered = Some(Hover {
                                tag: tag.clone(),
                                row: Some((row, cell)),
                            });
                            let cells = self.cells(gui, vm, tag, row);
                            if mode == ListMode::Instant {
                                self.focus = Some(tag.clone());
                                let cursor = self.lists.entry(tag.clone()).or_default();
                                let changed = (cursor.row, cursor.cell) != (row, cell);
                                cursor.row = row;
                                cursor.cell = cell;
                                if changed {
                                    self.screen.select(tag, row, vm);
                                    self.screen.select_cell(tag, row, cell, vm);
                                }
                            } else if mode == ListMode::Select && cells > 0 {
                                self.focus = Some(tag.clone());
                                let cursor = self.lists.entry(tag.clone()).or_default();
                                cursor.row = row;
                                cursor.cell = cell;
                                self.screen.hover_cell(tag, row, cell, vm);
                            }
                        }
                        None => self.hovered = None,
                    }
                }
                Some((tag, _)) => {
                    self.hovered = Some(Hover {
                        tag: tag.clone(),
                        row: None,
                    });
                }
                None => self.hovered = None,
            }
        }
        if !input.keys.is_empty() {
            self.nav = true;
            if let Some(hover) = self.hovered.take()
                && (!gui
                    .find(&hover.tag)
                    .is_some_and(|control| control.kind == Kind::ListBox)
                    || self.screen.list_mode(&hover.tag) == ListMode::Instant)
            {
                self.focus = Some(hover.tag);
            }
        }
        for key in &input.keys {
            if self.screen.key(*key, vm, out) {
                if self.screen.polled(|screen| screen.reset_lists()) {
                    self.lists.clear();
                }
                continue;
            }
            match key {
                Key::Left | Key::Right if self.slide_by(gui, vm, *key, out) => {}
                Key::Up | Key::Down | Key::Left | Key::Right => {
                    if !self.list_step(gui, textures, vm, *key) {
                        self.move_focus(gui, vm, &targets, *key);
                    }
                }
                Key::Activate => match self
                    .focus
                    .clone()
                    .filter(|tag| self.screen.activates_primary(tag))
                {
                    Some(tag) => {
                        let row = self.lists.get(&tag).map_or(0, |cursor| cursor.row);
                        self.click_row(gui, vm, &tag, (row, 2), out);
                        self.clicked = None;
                    }
                    None => {
                        self.sound_click(gui, out);
                        self.activate(gui, vm, out);
                    }
                },
                Key::Back => self.screen.back(out),
                Key::Accept => match self.button(gui, vm, self.screen.accept(), ACCEPTS) {
                    Some(tag) => self.press_button(gui, vm, &tag, out),
                    None => self.screen.back(out),
                },
                Key::Second => {
                    if let Some(tag) = self.button(gui, vm, self.screen.second(), SECONDS) {
                        self.press_button(gui, vm, &tag, out);
                    }
                }
                // Two clicks on what has the focus: a list's row (buy, use,
                // equip) or a control (a party slot: add or remove it).
                Key::Primary => {
                    if let Some(tag) = self.button(gui, vm, self.screen.pad_x(), &[]) {
                        self.press_button(gui, vm, &tag, out);
                    } else if let Some(tag) = self.focus.clone() {
                        if self.rows(gui, vm, &tag).is_some() {
                            let row = self.lists.get(&tag).map_or(0, |cursor| cursor.row);
                            self.click_row(gui, vm, &tag, (row, 2), out);
                        } else {
                            self.activate(gui, vm, out);
                            self.screen.double(&tag, vm, out);
                        }
                        // Both its clicks spent: a click after it is a first.
                        self.clicked = None;
                    }
                }
                Key::ScrollUp | Key::ScrollDown => {
                    let by = if *key == Key::ScrollUp { -1 } else { 1 };
                    let read = match self.screen.scrolls() {
                        Some(tag) => Some(tag.to_owned()),
                        None => self.read_list(gui, textures, vm),
                    };
                    self.scroll(gui, textures, vm, read.as_deref(), by);
                }
                Key::Backspace => {
                    if let Some(tag) = self.typing_tag()
                        && let Some(edit) = self.screen.edit(&tag)
                    {
                        edit.backspace();
                    }
                }
                // The bumpers step the page's own tabs where no menu bar
                // took them (`Tab`), the triggers always.
                Key::NextTab | Key::PrevTab => {
                    let by = if *key == Key::NextTab { 1 } else { -1 };
                    self.step_tab(gui, vm, by, out);
                }
                Key::NextPage => self.step_tab(gui, vm, 1, out),
                Key::PrevPage => self.step_tab(gui, vm, -1, out),
                // Only a screen that has a use for the View button or for
                // Ctrl+A takes it (`Screen::key`).
                Key::Third | Key::SelectAll => {}
            }
        }
        if !input.text.is_empty()
            && let Some(tag) = self.typing_tag()
            && let Some(edit) = self.screen.edit(&tag)
        {
            edit.type_text(&input.text, textures.code_page());
        }
        // The wheel scrolls the list under the pointer, read (a message)
        // or chosen.
        let wheeled = pointed.filter(|_| notches != 0.0).and_then(|at| {
            gui.walk()
                .filter(|control| control.kind == Kind::ListBox && contains(control, at))
                .filter(|control| !self.state(control, vm).hidden)
                .last()
        });
        if let Some(list) = wheeled {
            self.scroll(gui, textures, vm, Some(list.tag.as_str()), -notches as i32);
        }
        // A press on a scrollbar's track takes its thumb (where it was hit,
        // else by its middle), which follows the pointer while held. A press
        // on either of its arrows scrolls one step, and repeats while held
        // over that arrow.
        if !input.held {
            self.dragged = None;
            self.held_arrow = None;
        }
        let mut took_arrow = false;
        if input.click
            && let Some(at) = pointed
        {
            self.dragged = self.grab_thumb(gui, textures, vm, at);
            self.held_arrow = None;
            if self.dragged.is_none()
                && let Some((tag, by)) = self.hit_arrow(gui, textures, vm, at)
            {
                self.scroll(gui, textures, vm, Some(&tag), by);
                out.push(Intent::Sound(self.screen.click_sound(&tag)));
                took_arrow = true;
                if input.held {
                    self.held_arrow = Some(HeldArrow {
                        tag,
                        by,
                        next: ARROW_FIRST_REPEAT,
                    });
                }
            }
        } else if input.held
            && let Some((tag, by)) = self
                .held_arrow
                .as_ref()
                .map(|held| (held.tag.clone(), held.by))
            && pointed
                .and_then(|at| self.hit_arrow(gui, textures, vm, at))
                .is_some_and(|hit| hit.0 == tag && hit.1 == by)
        {
            let mut steps = 0;
            if let Some(held) = self.held_arrow.as_mut() {
                held.next -= input.dt;
                while held.next <= 0.0 {
                    steps += 1;
                    held.next += ARROW_REPEAT;
                }
            }
            if steps > 0 {
                self.scroll(gui, textures, vm, Some(&tag), by * steps);
            }
        }
        if let (Some((tag, grab)), Some(at)) = (self.dragged.clone(), pointed) {
            self.drag_thumb(gui, textures, vm, &tag, at[1] - grab);
        }
        let click = input.click && self.dragged.is_none() && !took_arrow;
        if click
            && under.is_none()
            && let Some(at) = pointed
        {
            self.screen.click(gui, at, textures, vm);
        }
        if click
            && !self.screen.clicked(vm, out)
            && let Some((tag, at)) = under
        {
            let control = gui.find(&tag);
            match control.map(|c| c.kind) {
                Some(Kind::Slider) => {
                    self.focus = Some(tag.clone());
                    self.hovered = Some(Hover {
                        tag: tag.clone(),
                        row: None,
                    });
                    let e = control.expect("slider").extent;
                    let value = (at[0] - e.left as f32) / e.width.max(1) as f32;
                    self.screen.slide(&tag, value.clamp(0.0, 1.0), out);
                }
                Some(Kind::ListBox) => {
                    if let Some((row, cell)) = self.row_at(gui, textures, vm, &tag, at) {
                        self.focus = Some(tag.clone());
                        self.hovered = Some(Hover {
                            tag: tag.clone(),
                            row: Some((row, cell)),
                        });
                        if let Some((_, shown)) = self.rows(gui, vm, &tag) {
                            let cursor = self.lists.entry(tag.clone()).or_default();
                            cursor.row = row;
                            cursor.cell = cell;
                            Entry::keep_in_view(cursor, shown);
                        }
                        let mode = self.screen.list_mode(&tag);
                        if mode != ListMode::Scroll {
                            self.screen.select(&tag, row, vm);
                            self.screen.select_cell(&tag, row, cell, vm);
                        }
                        self.sound_click(gui, out);
                        let aside = mode != ListMode::Scroll
                            && self.on_part(
                                gui,
                                textures,
                                vm,
                                &tag,
                                (row, at),
                                crate::paint::on_aside,
                            )
                            && self.screen.aside(&tag, row, vm, out);
                        let value = mode != ListMode::Scroll
                            && !aside
                            && self.on_part(
                                gui,
                                textures,
                                vm,
                                &tag,
                                (row, at),
                                crate::paint::on_value,
                            )
                            && self.screen.value(&tag, row, vm, out);
                        if mode != ListMode::Scroll && !aside && !value {
                            self.screen.row(&tag, row, vm, out);
                        }
                        self.double_click(gui, vm, &tag, out);
                    }
                }
                _ => {
                    self.focus = Some(tag.clone());
                    self.hovered = Some(Hover {
                        tag: tag.clone(),
                        row: None,
                    });
                    self.sound_click(gui, out);
                    // A control with arrows: a click on one steps back or
                    // on, anywhere else presses it.
                    let part = control
                        .filter(|control| self.state(control, vm).arrows)
                        .map_or(0, |control| crate::paint::button_arrow_at(control, at[0]));
                    if part == 0 {
                        self.activate(gui, vm, out);
                        self.double_click(gui, vm, &tag, out);
                    } else {
                        self.screen
                            .arrow(&tag, part == crate::paint::ROW_MINUS, vm, out);
                    }
                }
            }
        }
        // A press waits for the next frame once this frame has opened or
        // closed a screen, so that it reaches the screen then on top.
        for (at, tag) in presses.iter().enumerate() {
            if out.iter().any(changes_screens) {
                return at;
            }
            if gui.find(tag).is_some() {
                self.focus = Some(tag.clone());
                self.nav = true;
                self.hovered = None;
                self.sound_click(gui, out);
                self.activate(gui, vm, out);
                if self.screen.polled(|screen| screen.reset_lists()) {
                    self.lists.clear();
                }
            }
        }
        if self.screen.polled(|screen| screen.reset_lists()) {
            self.lists.clear();
        }
        presses.len()
    }

    /// A click on `tag` after the one before it on the same row and cell:
    /// the screen hears a double click, and a list's row presses the
    /// screen's button for it (`Screen::primary`).
    fn double_click(&mut self, gui: &Gui, vm: &ViewModel, tag: &str, out: &mut Vec<Intent>) {
        let (row, cell) = self
            .lists
            .get(tag)
            .map_or((0, 0), |cursor| (cursor.row, cursor.cell));
        let place = (tag.to_string(), row, cell);
        match self.clicked.take() {
            Some((last, when)) if last == place && self.clock - when <= DOUBLE_CLICK => {
                self.screen.double(tag, vm, out);
                let button = self.screen.primary(tag).filter(|button| {
                    gui.find(button)
                        .is_some_and(|control| !self.state(control, vm).disabled)
                });
                if let Some(button) = button {
                    self.screen.press(button, vm, out);
                }
            }
            _ => self.clicked = Some((place, self.clock)),
        }
    }

    /// `clicks` clicks on row `row` of the list `tag`, as the pointer makes
    /// them (the console's `ui double` makes two).
    fn click_row(
        &mut self,
        gui: &Gui,
        vm: &ViewModel,
        tag: &str,
        (row, clicks): (usize, usize),
        out: &mut Vec<Intent>,
    ) {
        let Some((count, shown)) = self.rows(gui, vm, tag) else {
            return;
        };
        if row >= count || self.is_section(gui, vm, tag, row) {
            return;
        }
        self.focus = Some(tag.to_string());
        let cursor = self.lists.entry(tag.to_string()).or_default();
        cursor.row = row;
        Entry::keep_in_view(cursor, shown);
        for _ in 0..clicks {
            let before = out.len();
            self.sound_click(gui, out);
            self.activate(gui, vm, out);
            self.double_click(gui, vm, tag, out);
            // A click that opens or closes a screen leaves no row under a
            // second click. Without this, two clicks at once on a row that
            // opens a box (the pad's X on a binding) open the box twice.
            if out[before..].iter().any(Intent::moves) {
                break;
            }
        }
    }

    /// The focused control's click: a check box's, else a button's or a
    /// list row's (`guisounds.2da`, as KOTOR's controls are made).
    fn sound_click(&self, gui: &Gui, out: &mut Vec<Intent>) {
        let kind = self
            .focus
            .as_deref()
            .and_then(|tag| gui.find(tag))
            .map(|control| control.kind);
        match kind {
            Some(Kind::CheckBox) => out.push(Intent::Sound(GuiSound::Check)),
            Some(Kind::Button | Kind::ListBox) => {
                let tag = self.focus.as_deref().unwrap_or("");
                out.push(Intent::Sound(self.screen.click_sound(tag)));
            }
            _ => {}
        }
    }

    /// Fitted lists whose rows roll rise by `dt`'s share; the screen hears
    /// of each whose last row has gone above it.
    fn roll(
        &mut self,
        gui: &Gui,
        textures: &mut dyn Textures,
        vm: &ViewModel,
        dt: f32,
        out: &mut Vec<Intent>,
    ) {
        for list in gui.walk().filter(|control| control.kind == Kind::ListBox) {
            let Some(speed) = self.state(list, vm).list.and_then(|view| view.roll) else {
                continue;
            };
            let Some((heights, _)) = self.fitted(gui, textures, vm, &list.tag) else {
                continue;
            };
            let cursor = self.lists.entry(list.tag.clone()).or_default();
            cursor.risen += dt * speed;
            if cursor.risen >= (heights.iter().sum::<i32>() + list.extent.height) as f32 {
                self.screen.rolled(&list.tag, out);
            }
        }
    }

    /// Left and right on a focused slider: a twentieth of its way.
    fn slide_by(&mut self, gui: &Gui, vm: &ViewModel, key: Key, out: &mut Vec<Intent>) -> bool {
        let Some(tag) = self.focus.clone() else {
            return false;
        };
        let Some(slider) = gui
            .find(&tag)
            .filter(|control| control.kind == Kind::Slider)
        else {
            return false;
        };
        let now = self.state(slider, vm).value.unwrap_or(0.0);
        let step = if key == Key::Right { SLIDE } else { -SLIDE };
        self.screen.slide(&tag, (now + step).clamp(0.0, 1.0), out);
        true
    }

    /// Where typing goes: the screen's typing target, else the focus.
    fn typing_tag(&self) -> Option<String> {
        self.screen
            .typing()
            .map(str::to_string)
            .or_else(|| self.focus.clone())
    }

    /// A list box's rows as the screen shows them.
    fn view(&self, gui: &Gui, vm: &ViewModel, tag: &str) -> Option<(Control, Option<ListView>)> {
        let control = gui
            .find(tag)
            .filter(|control| control.kind == Kind::ListBox)?;
        Some((control.clone(), self.state(control, vm).list))
    }

    /// A list box's `ListView` as the screen shows it.
    fn list_view(&self, gui: &Gui, vm: &ViewModel, tag: &str) -> Option<ListView> {
        self.view(gui, vm, tag).and_then(|(_, view)| view)
    }

    /// Whether row `row` of list `tag` is a non-interactive section header.
    fn is_section(&self, gui: &Gui, vm: &ViewModel, tag: &str, row: usize) -> bool {
        self.list_view(gui, vm, tag)
            .and_then(|view| view.rows.get(row).map(|row| row.section))
            .unwrap_or(false)
    }

    /// Ensures no list cursor rests on a non-interactive section header row.
    fn normalize_list_cursors(&mut self, gui: &Gui, vm: &ViewModel) {
        for control in gui.walk().filter(|control| control.kind == Kind::ListBox) {
            let Some(view) = self.state(control, vm).list else {
                continue;
            };
            if view.fit && !view.pick {
                continue;
            }
            let current = self.lists.get(&control.tag).map_or(0, |cursor| cursor.row);
            if view.rows.get(current).is_none_or(|row| row.section)
                && let Some(first_row) = view.rows.iter().position(|row| !row.section)
            {
                let shown = rows_that_fit(control, Some(&view)).max(1);
                let cursor = self.lists.entry(control.tag.clone()).or_default();
                cursor.row = first_row;
                Entry::keep_in_view(cursor, shown);
            }
        }
    }

    /// Synchronizes list cursors with the screen's selection state. Non-empty
    /// `Select` lists (excluding chain-cell charts) default to row `0` when
    /// nothing valid is selected, and keep their cursor on the selected row.
    fn sync_lists(&mut self, gui: &Gui, vm: &ViewModel) {
        for control in gui.walk().filter(|control| control.kind == Kind::ListBox) {
            let state = self.state(control, vm);
            if read(control, &state) {
                continue;
            }
            let Some(view) = state.list else {
                continue;
            };
            let count = view.rows.len();
            if count == 0 {
                continue;
            }
            let mode = self.screen.list_mode(&control.tag);
            let is_chain = view.rows.iter().any(|row| !row.cells.is_empty());
            let existed = self.lists.contains_key(&control.tag);
            if mode == ListMode::Select && !is_chain {
                match view.selected {
                    None => {
                        if !existed {
                            self.screen.select(&control.tag, 0, vm);
                            self.lists.entry(control.tag.clone()).or_default();
                        }
                    }
                    Some(sel) if sel >= count => {
                        let clamped = count - 1;
                        self.screen.select(&control.tag, clamped, vm);
                        let shown = rows_that_fit(control, Some(&view)).max(1);
                        let cursor = self.lists.entry(control.tag.clone()).or_default();
                        cursor.row = clamped;
                        Entry::keep_in_view(cursor, shown);
                    }
                    Some(row) => {
                        let shown = rows_that_fit(control, Some(&view)).max(1);
                        let cursor = self.lists.entry(control.tag.clone()).or_default();
                        if !existed || cursor.row != row {
                            cursor.row = row;
                            Entry::keep_in_view(cursor, shown);
                        }
                    }
                }
            } else if let Some(cursor) = self.lists.get_mut(&control.tag) {
                cursor.row = cursor.row.min(count - 1);
            }
        }
    }

    fn rows(&self, gui: &Gui, vm: &ViewModel, tag: &str) -> Option<(usize, usize)> {
        let (control, view) = self.view(gui, vm, tag)?;
        let count = view.as_ref().map_or(0, |list| list.rows.len());
        Some((count, rows_that_fit(&control, view.as_ref()).max(1)))
    }

    /// How many cells row `row` of a list has (none but in a chain row, or
    /// a row of a binding's boxes, `Row::boxes`).
    fn cells(&self, gui: &Gui, vm: &ViewModel, tag: &str, row: usize) -> usize {
        self.view(gui, vm, tag)
            .and_then(|(_, view)| {
                let row = view?.rows.into_iter().nth(row)?;
                Some(row.cells.len().max(row.boxes.len()))
            })
            .unwrap_or(0)
    }

    fn keep_in_view(cursor: &mut Cursor, shown: usize) {
        if cursor.row < cursor.first {
            cursor.first = cursor.row;
        } else if cursor.row >= cursor.first + shown {
            cursor.first = cursor.row + 1 - shown;
        }
    }

    /// Up and down inside a focused list; false when the key is not the
    /// list's (another direction, an empty list, or past its end).
    fn list_step(
        &mut self,
        gui: &Gui,
        textures: &mut dyn Textures,
        vm: &ViewModel,
        key: Key,
    ) -> bool {
        let Some(tag) = self.focus.clone() else {
            return false;
        };
        let Some((count, shown)) = self.rows(gui, vm, &tag) else {
            return false;
        };
        let view = self.list_view(gui, vm, &tag);
        let is_section = |row: usize| {
            view.as_ref()
                .and_then(|view| view.rows.get(row))
                .is_some_and(|row| row.section)
        };
        let fitted = self.fitted(gui, textures, vm, &tag);
        // A cursor the list has shrunk under (its rows changed since it
        // moved) steps from the list's last row.
        let mut at = self.lists.get(&tag).copied().unwrap_or(Cursor::default());
        at.row = at.row.min(count.saturating_sub(1));
        at.first = at.first.min(at.row);
        let cells = self.cells(gui, vm, &tag, at.row);
        let next_cells = |row: usize| self.cells(gui, vm, &tag, row);
        let (next, cell) = match key {
            Key::Up => {
                let Some(prev) = (0..at.row).rev().find(|&row| !is_section(row)) else {
                    return false;
                };
                (prev, at.cell.min(next_cells(prev).max(1) - 1))
            }
            Key::Down => {
                let Some(next) = (at.row + 1..count).find(|&row| !is_section(row)) else {
                    return false;
                };
                (next, at.cell.min(next_cells(next).max(1) - 1))
            }
            Key::Left if at.cell > 0 => (at.row, at.cell - 1),
            Key::Right if at.cell + 1 < cells => (at.row, at.cell + 1),
            _ => return false,
        };
        let has_cells = cells > 0 || next_cells(next) > 0;
        let cursor = self.lists.entry(tag.clone()).or_default();
        cursor.row = next;
        cursor.cell = cell;
        match fitted {
            // Rows as tall as their words: from the first shown, as many
            // as the list's height holds.
            Some((heights, room)) => {
                cursor.first = cursor.first.min(cursor.row);
                while cursor.first < cursor.row
                    && heights[cursor.first..=cursor.row].iter().sum::<i32>() > room
                {
                    cursor.first += 1;
                }
            }
            None => {
                Entry::keep_in_view(cursor, shown);
                if cursor.first > 0
                    && cursor.row < shown
                    && view
                        .as_ref()
                        .is_some_and(|view| (0..cursor.row).all(|i| view.rows[i].section))
                {
                    cursor.first = 0;
                }
            }
        }
        if self.screen.list_mode(&tag) != ListMode::Scroll {
            if has_cells {
                self.screen.hover_cell(&tag, next, cell, vm);
            }
            self.screen.select(&tag, next, vm);
            self.screen.select_cell(&tag, next, cell, vm);
        }
        true
    }

    /// A list's rows as the painter draws them: the screen's rows, else
    /// its words (a strref) as one fitted row.
    fn view_of(
        &self,
        list: &Control,
        vm: &ViewModel,
        textures: &dyn Textures,
    ) -> Option<crate::paint::ListView> {
        let state = self.state(list, vm);
        match state.list {
            Some(view) => Some(view),
            None => crate::paint::words_view(textures, &state),
        }
    }

    /// A fitted list's rows' heights with the gap after each, and the
    /// height they are shown in; none for a list of fixed rows.
    fn fitted(
        &self,
        gui: &Gui,
        textures: &mut dyn Textures,
        vm: &ViewModel,
        tag: &str,
    ) -> Option<(Vec<i32>, i32)> {
        let list = gui
            .find(tag)
            .filter(|control| control.kind == Kind::ListBox)?;
        let proto = list.proto.as_deref()?;
        let view = self.view_of(list, vm, textures).filter(|view| view.fit)?;
        let (proto, room) = if !view.reads() {
            (
                proto.clone(),
                list.extent.top + list.extent.height - proto.extent.top,
            )
        } else {
            crate::paint::read_proto(textures, self.source, list, proto, &view)
        };
        let heights = view
            .rows
            .iter()
            .map(|row| row_tall(textures, self.source, &proto, row) + list.padding)
            .collect();
        Some((heights, room))
    }

    /// The list whose scrollbar arrow is at `at` (layout pixels), with its
    /// scroll direction (`-1` for the top arrow, `1` for the bottom arrow).
    fn hit_arrow(
        &self,
        gui: &Gui,
        textures: &mut dyn Textures,
        vm: &ViewModel,
        at: [f32; 2],
    ) -> Option<(String, i32)> {
        gui.walk()
            .filter(|control| control.kind == Kind::ListBox && !self.state(control, vm).hidden)
            .find_map(|list| {
                let bar = list.scrollbar.as_deref()?;
                let reach = self.reach(gui, textures, vm, &list.tag)?;
                if reach.last == 0 {
                    return None;
                }
                let [left, top, width, height] = crate::paint::rect_of(bar);
                if !(left..left + width).contains(&at[0]) {
                    return None;
                }
                let arrow = crate::paint::bar_parts(textures, self.source, bar).arrow;
                if arrow <= 0.0 {
                    return None;
                }
                if (top..top + arrow).contains(&at[1]) {
                    Some((list.tag.clone(), -1))
                } else if (top + height - arrow..top + height).contains(&at[1]) {
                    Some((list.tag.clone(), 1))
                } else {
                    None
                }
            })
    }

    /// The list whose scrollbar's track is at `at` (layout pixels), with
    /// where its thumb is held: where the press is on it, else its middle.
    fn grab_thumb(
        &self,
        gui: &Gui,
        textures: &mut dyn Textures,
        vm: &ViewModel,
        at: [f32; 2],
    ) -> Option<(String, f32)> {
        gui.walk()
            .filter(|control| control.kind == Kind::ListBox && !self.state(control, vm).hidden)
            .find_map(|list| {
                let bar = list.scrollbar.as_deref()?;
                let Reach {
                    count,
                    shown,
                    last,
                    at: first,
                    ..
                } = self.reach(gui, textures, vm, &list.tag)?;
                if last == 0 {
                    return None;
                }
                let (top, track, size) =
                    crate::paint::thumb_track(textures, self.source, bar, count, shown);
                let [left, _, width, _] = crate::paint::rect_of(bar);
                let across = (left..left + width).contains(&at[0]);
                if !across || !(top..top + track).contains(&at[1]) {
                    return None;
                }
                let thumb = top + (track - size) * first as f32 / last as f32;
                let on = (thumb..thumb + size).contains(&at[1]);
                Some((
                    list.tag.clone(),
                    if on { at[1] - thumb } else { size / 2.0 },
                ))
            })
    }

    /// The list `tag` scrolled so its thumb's top is at `y` (layout pixels).
    fn drag_thumb(
        &mut self,
        gui: &Gui,
        textures: &mut dyn Textures,
        vm: &ViewModel,
        tag: &str,
        y: f32,
    ) {
        let Some(bar) = gui.find(tag).and_then(|list| list.scrollbar.clone()) else {
            return;
        };
        let Some(reach) = self
            .reach(gui, textures, vm, tag)
            .filter(|reach| reach.last > 0)
        else {
            return;
        };
        let (top, track, size) =
            crate::paint::thumb_track(textures, self.source, &bar, reach.count, reach.shown);
        let along = ((y - top) / (track - size).max(1.0)).clamp(0.0, 1.0);
        let to = (along * reach.last as f32).round() as usize;
        if to != reach.at {
            self.place(tag, &reach, to);
        }
    }

    /// How far list `tag` scrolls, and where it is (`Reach`).
    fn reach(
        &self,
        gui: &Gui,
        textures: &mut dyn Textures,
        vm: &ViewModel,
        tag: &str,
    ) -> Option<Reach> {
        let cursor = self.lists.get(tag).copied().unwrap_or(Cursor::default());
        let list = gui.find(tag)?;
        let view = self.view_of(list, vm, textures);
        let by_lines = view.as_ref().is_some_and(ListView::reads);
        if by_lines && let Some((heights, room)) = self.fitted(gui, textures, vm, tag) {
            let total = (heights.iter().sum::<i32>() - list.padding).max(0);
            let above: i32 = heights.iter().take(cursor.first).sum();
            let line = list
                .proto
                .as_deref()
                .and_then(|proto| proto.text.as_ref())
                .and_then(|words| textures.font(self.source, &words.font))
                .map_or(1, |(_, font)| font.line_height().ceil() as i32);
            let last = (total - room).max(0) as usize;
            return Some(Reach {
                count: total as usize,
                shown: room.max(0) as usize,
                last,
                at: ((above + cursor.offset).max(0) as usize).min(last),
                step: line.max(1) as usize,
                lines: Some(heights),
            });
        }
        let (count, shown, last) = self.span(gui, textures, vm, tag, cursor.first)?;
        Some(Reach {
            count,
            shown,
            last,
            at: cursor.first.min(last),
            step: 1,
            lines: None,
        })
    }

    /// List `tag` scrolled to `to` (`Reach::at`'s units).
    fn place(&mut self, tag: &str, reach: &Reach, to: usize) {
        let to = to.min(reach.last);
        let cursor = self.lists.entry(tag.to_string()).or_default();
        if let Some(heights) = &reach.lines {
            // The row the line is in, and how far into it.
            let mut left = to as i32;
            let mut first = 0;
            while first + 1 < heights.len() && left >= heights[first] {
                left -= heights[first];
                first += 1;
            }
            cursor.first = first;
            cursor.offset = left;
            return;
        }
        // KOTOR 2's wheel, scroll arrows and thumb move the rows only: the
        // selected row stays chosen, out of sight if need be.
        cursor.first = to;
    }

    /// A list scrolled by lines starts again from its top when it shows
    /// other words (the next item's description), unless it follows its
    /// end (a log, which keeps where the player scrolled it).
    fn forget_scrolled(&mut self, gui: &Gui, vm: &ViewModel) {
        use std::hash::{Hash, Hasher};
        for control in gui.walk().filter(|control| control.kind == Kind::ListBox) {
            let Some(view) = self.state(control, vm).list else {
                continue;
            };
            if !view.fit || view.pick || view.follow || view.roll.is_some() {
                continue;
            }
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            for row in &view.rows {
                row.text.hash(&mut hasher);
            }
            let words = hasher.finish();
            let cursor = self.lists.entry(control.tag.clone()).or_default();
            if cursor.words != words {
                cursor.words = words;
                cursor.first = 0;
                cursor.offset = 0;
            }
        }
    }

    /// A list's row count, how many rows show from row `first`, and the
    /// furthest it scrolls (the first row of its last rows shown whole). A
    /// fitted list's rows are as tall as their words, as the painter draws
    /// them; any other's are its prototype's.
    fn span(
        &self,
        gui: &Gui,
        textures: &mut dyn Textures,
        vm: &ViewModel,
        tag: &str,
        first: usize,
    ) -> Option<(usize, usize, usize)> {
        let (count, shown) = self.rows(gui, vm, tag)?;
        let Some((heights, room)) = self.fitted(gui, textures, vm, tag) else {
            return Some((count, shown, count.saturating_sub(shown)));
        };
        let padding = gui.find(tag).map_or(0, |list| list.padding);
        // How many of these rows, in turn, are whole in the list (at
        // least one).
        let whole = |rows: &mut dyn Iterator<Item = &i32>| {
            let mut used = 0;
            rows.take_while(|height| {
                used += **height;
                used - padding <= room
            })
            .count()
            .max(1)
        };
        let last = count.saturating_sub(whole(&mut heights.iter().rev()));
        let from = first.min(last);
        Some((count, whole(&mut heights[from..].iter()), last))
    }

    /// The list the scroll keys move when the focus is on none that
    /// overflows: the first shown text read rather than chosen (an item's
    /// description, a message, `read`) that does, which the focus never
    /// rests on. None scrolls the focused list.
    fn read_list(&self, gui: &Gui, textures: &mut dyn Textures, vm: &ViewModel) -> Option<String> {
        let mut overflows = |tag: &str| {
            self.reach(gui, textures, vm, tag)
                .is_some_and(|reach| reach.last > 0)
        };
        if self.focus.as_deref().is_some_and(&mut overflows) {
            return None;
        }
        gui.walk()
            .filter(|control| control.kind == Kind::ListBox)
            .filter(|control| {
                let state = self.state(control, vm);
                !state.hidden && read(control, &state)
            })
            .find(|control| overflows(&control.tag))
            .map(|control| control.tag.clone())
    }

    /// Whether `tag` is a control of its layout shown and usable.
    fn usable(&self, gui: &Gui, vm: &ViewModel, tag: &str) -> bool {
        gui.find(tag).is_some_and(|control| {
            let state = self.state(control, vm);
            !state.hidden && !state.disabled
        })
    }

    /// The button the screen names (`chosen`), else the first of
    /// `usual` its layout has, when it is usable.
    fn button(
        &self,
        gui: &Gui,
        vm: &ViewModel,
        chosen: Option<&str>,
        usual: &[&str],
    ) -> Option<String> {
        let tag = match chosen {
            Some(tag) => Some(tag),
            None => usual.iter().copied().find(|tag| gui.find(tag).is_some()),
        };
        // As the layout spells it (`Gui::find` takes either case).
        tag.filter(|tag| self.usable(gui, vm, tag))
            .and_then(|tag| gui.find(tag))
            .map(|control| control.tag.clone())
    }

    /// `tag` pressed as a click on it presses it.
    fn press_button(&mut self, gui: &Gui, vm: &ViewModel, tag: &str, out: &mut Vec<Intent>) {
        self.focus = Some(tag.to_string());
        self.sound_click(gui, out);
        self.activate(gui, vm, out);
    }

    /// The page's tab `by` on from the chosen one (shown selected; the
    /// first when none is), around.
    fn step_tab(&mut self, gui: &Gui, vm: &ViewModel, by: i32, out: &mut Vec<Intent>) {
        let tabs: Vec<&str> = self
            .screen
            .tabs()
            .into_iter()
            .filter(|tag| self.usable(gui, vm, tag))
            .collect();
        if tabs.is_empty() {
            return;
        }
        let chosen = tabs
            .iter()
            .position(|tag| {
                gui.find(tag)
                    .is_some_and(|control| self.state(control, vm).selected)
            })
            .unwrap_or(0);
        let next = tabs[(chosen as i32 + by).rem_euclid(tabs.len() as i32) as usize];
        let kept = self
            .focus
            .clone()
            .filter(|tag| !tabs.contains(&tag.as_str()));
        self.press_button(gui, vm, next, out);
        // The highlight stays where it was, unless it was on the tabs
        // themselves: a list it was on starts again from its first row (its
        // rows are the new tab's), and an empty one gives it up to the
        // screen's first choice.
        let Some(tag) = kept else {
            return;
        };
        self.focus = Some(tag.clone());
        let Some((count, shown)) = self.rows(gui, vm, &tag) else {
            return;
        };
        if count == 0 {
            let targets = self.focusables(gui, vm);
            let empty = |tag: &str| self.rows(gui, vm, tag).is_some_and(|(rows, _)| rows == 0);
            self.focus = (self.screen.first_focuses(vm).into_iter())
                .find(|tag| targets.iter().any(|control| control.tag == *tag) && !empty(tag));
            return;
        }
        let row = (0..count)
            .find(|&row| !self.is_section(gui, vm, &tag, row))
            .unwrap_or(0);
        let mut cursor = Cursor {
            row,
            ..Cursor::default()
        };
        Entry::keep_in_view(&mut cursor, shown);
        self.lists.insert(tag.clone(), cursor);
        if self.screen.list_mode(&tag) != ListMode::Scroll {
            self.screen.select(&tag, row, vm);
        }
    }

    /// The hints along the screen's foot: the pad's while a pad plays,
    /// else the screen's own for the mouse and the keys
    /// (`Screen::mouse_hints`), where it has some.
    fn foot_hints(&self, gui: &Gui, vm: &ViewModel, painter: &Painter) -> Vec<Hint> {
        if vm.pad_playing {
            return self.hints(gui, vm, painter);
        }
        let mut hints = self.screen.key_hints(vm);
        hints.extend(
            (self.screen.mouse_hints(vm).into_iter().flatten()).map(|(input, words)| Hint {
                buttons: Vec::new(),
                inputs: vec![input],
                words,
                shorter: Vec::new(),
                progress: None,
            }),
        );
        hints
    }

    /// The pad's hints for what has the focus and the screen: select, its
    /// row's or slot's double click, its second, back or cancel, its
    /// accept, and its tabs; each named by its button's own words.
    fn hints(&self, gui: &Gui, vm: &ViewModel, painter: &Painter) -> Vec<Hint> {
        // A button's words, with the shorter words it has for a narrow
        // box (`ControlState::shorter`), which the bar takes where it is
        // narrow too.
        let words = |tag: &str| {
            let control = gui.find(tag)?;
            let state = self.state(control, vm);
            let words = painter.words(control, &state);
            (!words.is_empty()).then_some((words, state.shorter))
        };
        let hint = |buttons: &[&'static str], (words, shorter): (Vec<u8>, Vec<Vec<u8>>)| Hint {
            buttons: buttons.to_vec(),
            inputs: Vec::new(),
            words,
            shorter,
            progress: None,
        };
        let mut hints = Vec::new();
        if self.screen.takes_every_button() {
            return hints;
        }
        // What A does to the focus, with the focused button's shorter
        // words where it names it by its words.
        let select = || {
            let named =
                (self.focus.as_deref()).and_then(|focus| self.screen.select_hint(focus, vm));
            let named = strings::bytes(named.as_deref().unwrap_or(strings::SELECT));
            let shorter = (self.focus.as_deref())
                .and_then(words)
                .filter(|(words, _)| *words == named)
                .map_or_else(Vec::new, |(_, shorter)| shorter);
            // Else the screen's own shorter words for it, as for its other
            // hints ("Set under Any weapon.", `pad_hint_shorter`).
            let shorter = if shorter.is_empty() {
                self.screen.pad_hint_shorter(&named)
            } else {
                shorter
            };
            (named, shorter)
        };
        if let Some(words) = self
            .button(gui, vm, self.screen.pad_x(), &[])
            .and_then(|tag| words(&tag))
        {
            hints.push(hint(&["South"], select()));
            hints.push(hint(&["West"], words));
        } else if let Some(focus) = &self.focus {
            let double = self
                .screen
                .primary(focus)
                .or_else(|| self.screen.double_button(focus))
                .filter(|tag| self.usable(gui, vm, tag))
                .and_then(words);
            // A row chosen by the cursor: A does its primary, X no more.
            match double {
                Some(words) if self.screen.activates_primary(focus) => {
                    hints.push(hint(&["South"], words));
                }
                double => {
                    hints.push(hint(&["South"], select()));
                    hints.extend(double.map(|words| hint(&["West"], words)));
                }
            }
        }
        if let Some(words) = self
            .button(gui, vm, self.screen.second(), SECONDS)
            .and_then(|tag| words(&tag))
        {
            hints.push(hint(&["North"], words));
        }
        let back = self
            .button(gui, vm, self.screen.back_button(), &[])
            .and_then(|tag| words(&tag))
            .unwrap_or_else(|| {
                let back = if self.screen.cancels() {
                    strings::CANCEL
                } else {
                    strings::BACK
                };
                (strings::bytes(back), Vec::new())
            });
        hints.extend(self.screen.more_hints(vm));
        hints.push(hint(&["East"], back));
        if let Some(words) = self
            .button(gui, vm, self.screen.accept(), ACCEPTS)
            .and_then(|tag| words(&tag))
        {
            hints.push(hint(&["Start"], words));
        }
        if let Some(own) = self.screen.pad_hints(vm) {
            hints.retain(|hint| hint.buttons != ["West"] && hint.buttons != ["North"]);
            let after_a = hints
                .iter()
                .position(|hint| hint.buttons == ["South"])
                .map_or(0, |at| at + 1);
            for (at, (buttons, words)) in own.into_iter().enumerate() {
                let shorter = self.screen.pad_hint_shorter(&words);
                hints.insert(after_a + at, hint(buttons, (words, shorter)));
            }
        }
        // A that does nothing on the focus (`Screen::select_hint`'s empty
        // words) is not hinted.
        hints.retain(|hint| hint.buttons != ["South"] || !hint.words.is_empty());
        // A hold of Y under way rings its picture (`Screen::held`): the
        // last hint for Y, which names the hold where a tap does more (or
        // for the button the screen holds, `Screen::held_button`).
        let held_button = self.screen.held_button();
        if let Some(progress) = self.screen.held()
            && let Some(hint) = hints
                .iter_mut()
                .rev()
                .find(|hint| hint.buttons == [held_button])
        {
            hint.progress = Some(progress);
        }
        let bar = self.screen.tab_bar(vm);
        if bar {
            hints.push(hint(
                &["LeftTrigger", "RightTrigger"],
                (strings::bytes(strings::MENU), Vec::new()),
            ));
        }
        if !self.screen.tabs().is_empty() {
            let pair: &[&'static str] = if bar {
                &["LeftTrigger2", "RightTrigger2"]
            } else {
                &["LeftTrigger", "RightTrigger"]
            };
            hints.push(hint(pair, (strings::bytes(strings::TABS), Vec::new())));
        }
        hints
    }

    fn scroll(
        &mut self,
        gui: &Gui,
        textures: &mut dyn Textures,
        vm: &ViewModel,
        tag: Option<&str>,
        by: i32,
    ) {
        let Some(tag) = tag.map(str::to_string).or_else(|| self.focus.clone()) else {
            return;
        };
        let Some(reach) = self.reach(gui, textures, vm, &tag) else {
            return;
        };
        let follows = self
            .view(gui, vm, &tag)
            .and_then(|(_, view)| view)
            .is_some_and(|view| view.follow);
        let cursor = self.lists.entry(tag.clone()).or_default();
        // Scrolling a list that followed its end starts from there.
        let from = if follows && !cursor.pinned {
            cursor.pinned = true;
            reach.last
        } else {
            reach.at
        };
        let to = (from as i64 + i64::from(by) * reach.step as i64).clamp(0, reach.last as i64);
        self.place(&tag, &reach, to as usize);
    }

    /// Whether `at` is on a part of row `row` of the list `tag`, as `on` tells
    /// it by how far across `at` is: its words beside its boxes
    /// (`paint::on_aside`), or its value's words (`paint::on_value`).
    fn on_part(
        &self,
        gui: &Gui,
        textures: &mut dyn Textures,
        vm: &ViewModel,
        tag: &str,
        (row, at): (usize, [f32; 2]),
        on: fn(&mut dyn Textures, Source, &Control, &crate::paint::Row, f32) -> bool,
    ) -> bool {
        let Some(proto) = gui.find(tag).and_then(|list| list.proto.as_deref()) else {
            return false;
        };
        let view = self.view(gui, vm, tag).and_then(|(_, view)| view);
        (view.as_ref().and_then(|view| view.rows.get(row)))
            .is_some_and(|shown| on(textures, self.source, proto, shown, at[0]))
    }

    /// Pure hit-test returning `(row, cell)` at layout coordinate `at` inside
    /// list `tag`, excluding section headers, the scrollbar, and empty space
    /// below existing or visible rows.
    fn row_at(
        &self,
        gui: &Gui,
        textures: &mut dyn Textures,
        vm: &ViewModel,
        tag: &str,
        at: [f32; 2],
    ) -> Option<(usize, usize)> {
        let list = gui
            .find(tag)
            .filter(|control| control.kind == Kind::ListBox)?;
        if list
            .scrollbar
            .as_deref()
            .is_some_and(|bar| contains(bar, at))
        {
            return None;
        }
        let proto = list.proto.as_deref()?;
        let (count, shown) = self.rows(gui, vm, tag)?;
        if count == 0 {
            return None;
        }
        let view = self.view(gui, vm, tag).and_then(|(_, view)| view);
        let height = proto_height(proto, view.as_ref());
        let below = at[1] - proto.extent.top as f32;
        if below < 0.0 {
            return None;
        }
        let first = self
            .lists
            .get(tag)
            .map_or(0, |cursor| cursor.first)
            .min(count - 1);
        let fitted = self.fitted(gui, textures, vm, tag);
        let row = match fitted {
            Some((heights, room)) => {
                let mut top = 0.0;
                let offset = heights.iter().skip(first).position(|height| {
                    let start = top;
                    top += *height as f32;
                    below < top && start < room as f32
                })?;
                first + offset
            }
            None => {
                let step = (height + list.padding).max(1) as f32;
                let offset = (below / step).floor() as usize;
                if offset >= shown {
                    return None;
                }
                first + offset
            }
        };
        if row >= count {
            return None;
        }
        let shown_row = view.as_ref().and_then(|view| view.rows.get(row));
        if shown_row.is_some_and(|row| row.section) {
            return None;
        }
        let cells = shown_row.map_or(0, |row| row.cells.len());
        let cell = if cells > 0 {
            flow_cell_at(proto, at[0], cells)
        } else if let Some(row) = shown_row.filter(|row| !row.boxes.is_empty()) {
            crate::paint::box_at(textures, self.source, proto, row, at[0])
        } else if shown_row.is_some_and(|row| row.arrows) {
            arrow_at(proto, at[0])
        } else {
            0
        };
        Some((row, cell))
    }

    fn move_focus(&mut self, gui: &Gui, vm: &ViewModel, targets: &[&Control], key: Key) {
        let Some(from) = self.focus.as_deref().and_then(|tag| gui.find(tag)) else {
            return;
        };
        let entry = self
            .screen
            .list_entry(&from.tag, key)
            .filter(|(to, _)| targets.iter().any(|control| control.tag == *to));
        // A control named that is no list takes the focus itself (a list
        // whose focus goes round, `SaveAs`, sends its first row's Up to the
        // button after it).
        if let Some((to, _)) = entry
            && self.rows(gui, vm, to).is_none()
        {
            self.focus = Some(to.to_string());
            return;
        }
        if let Some((list, last)) = entry
            && let Some((count, shown)) = self.rows(gui, vm, list)
        {
            // The first or last row that is not a section's heading. An
            // empty list (or one of headings alone) has no row to light: the
            // focus stays.
            let mut rows = (0..count).filter(|&row| !self.is_section(gui, vm, list, row));
            let row = if last { rows.next_back() } else { rows.next() };
            let Some(row) = row else {
                return;
            };
            let mut cursor = Cursor {
                row,
                ..Cursor::default()
            };
            Entry::keep_in_view(&mut cursor, shown);
            self.lists.insert(list.to_string(), cursor);
            self.focus = Some(list.to_string());
            return;
        }
        let steps: Vec<&Control> = (targets.iter().copied())
            .filter(|control| !self.bar_tab(&control.tag, vm))
            .collect();
        let to = toward(from, &steps, key).or_else(|| {
            (self.screen.focus_wraps())
                .then(|| round(from, &steps, key))
                .flatten()
        });
        if let Some(to) = to {
            self.focus = Some(to.tag.clone());
        }
    }

    fn activate(&mut self, gui: &Gui, vm: &ViewModel, out: &mut Vec<Intent>) {
        let Some(tag) = self.focus.clone() else {
            return;
        };
        match self.rows(gui, vm, &tag) {
            Some((count, _)) if count > 0 => {
                let row = self
                    .lists
                    .get(&tag)
                    .map_or(0, |cursor| cursor.row)
                    .min(count - 1);
                if !self.is_section(gui, vm, &tag, row)
                    && self.screen.list_mode(&tag) != ListMode::Scroll
                {
                    // The screen knows the cell before it hears the row.
                    let cell = self.lists.get(&tag).map_or(0, |cursor| cursor.cell);
                    self.screen.select(&tag, row, vm);
                    self.screen.select_cell(&tag, row, cell, vm);
                    self.screen.row(&tag, row, vm, out);
                }
            }
            Some(_) => {}
            None => {
                if let Some(spec) = gui
                    .find(&tag)
                    .and_then(|control| control.own.on_press.as_deref())
                    && let Some((mod_id, input_id)) = crate::bus::parse_mod_input(spec)
                {
                    out.push(Intent::Game(crate::intent::GameAction::ModInput {
                        mod_id,
                        input_id,
                    }));
                }
                self.screen.press(&tag, vm, out);
            }
        }
    }

    fn draw(
        &mut self,
        vm: &ViewModel,
        top: bool,
        blink: bool,
        painter: &mut Painter,
        out: &mut DrawList,
    ) {
        let Some((gui, read)) = self.take_shown() else {
            return;
        };
        self.paint(&gui, vm, top, blink, painter, out);
        self.put_back((gui, read));
    }

    fn paint(
        &mut self,
        gui: &Gui,
        vm: &ViewModel,
        top: bool,
        blink: bool,
        painter: &mut Painter,
        out: &mut DrawList,
    ) {
        let mut states: BTreeMap<String, ControlState> = BTreeMap::new();
        let root = Control {
            kind: Kind::Panel,
            tag: gui.tag.clone(),
            ..Control::default()
        };
        states.insert(gui.tag.clone(), self.state(&root, vm));
        let visual = self.active_tag().map(str::to_string);
        for control in gui.walk() {
            let mut state = self.state(control, vm);
            if state.scene.is_some()
                && let Some(largest) = self.largest.get(control.tag.as_str())
            {
                state.scene_size = Some([largest.width as f32, largest.height as f32]);
            }
            let focused = top && visual.as_deref() == Some(control.tag.as_str());
            state.focused = focused && control.kind != Kind::ListBox;
            let own = &control.own;
            let lit = top
                && (self.focus.as_deref()).is_some_and(|focus| {
                    (own.lit_by.iter()).any(|tag| tag.eq_ignore_ascii_case(focus))
                });
            if lit && own.lit_as_chosen {
                state.selected = true;
            } else if lit {
                state.focused = true;
            }
            if let Some(prompt) = &own.prompt {
                if vm.pad_playing {
                    state.fill = Some(crate::icons::pad_texture(&vm.pad_kind, prompt));
                } else {
                    state.hidden = true;
                }
            }
            if let Some(list) = &mut state.list {
                let cursor = self
                    .lists
                    .get(&control.tag)
                    .copied()
                    .unwrap_or(Cursor::default());
                list.first = cursor.first.min(list.rows.len().saturating_sub(1));
                list.follow &= !cursor.pinned;
                let clamped_row = cursor.row.min(list.rows.len().saturating_sub(1));
                let safe_row = if list.rows.get(clamped_row).is_some_and(|row| row.section) {
                    list.rows.iter().position(|row| !row.section)
                } else {
                    (!list.rows.is_empty()).then_some(clamped_row)
                };
                let hover_at = if top && !self.nav {
                    self.hovered
                        .as_ref()
                        .filter(|hover| hover.tag == control.tag)
                        .and_then(|hover| hover.row)
                        .filter(|(row, _)| list.rows.get(*row).is_none_or(|r| !r.section))
                } else {
                    None
                };
                match self.screen.list_mode(&control.tag) {
                    ListMode::Instant => {
                        list.focused = if self.nav {
                            focused.then_some(safe_row).flatten()
                        } else {
                            hover_at.map(|(row, _)| row)
                        };
                    }
                    ListMode::Select => {
                        list.focused = self.cursor_row(&control.tag, focused, safe_row);
                        if list.hover.is_none() {
                            list.hover = hover_at;
                        }
                    }
                    ListMode::Scroll => {
                        list.focused = None;
                        list.hover = None;
                    }
                }
                if list.roll.is_some() {
                    list.offset = cursor.risen as i32 - control.extent.height;
                } else if list.fit && !list.pick && !list.follow {
                    list.offset = cursor.offset;
                }
            }
            let typing = top && self.typing_tag().as_deref() == Some(control.tag.as_str());
            if let Some(edit) = self.screen.edit(&control.tag) {
                state.empty = edit.text.is_empty();
                state.look.tail = typing;
                let mut text = edit.text.clone();
                if typing && blink {
                    text.push(b'_');
                }
                state.text = Some(text);
            }
            states.insert(control.tag.clone(), state);
        }
        let blank = ControlState::default();
        painter.layout(
            gui,
            &|control| states.get(&control.tag).cloned().unwrap_or(blank.clone()),
            out,
        );
        let (width, height) = self.frame(gui);
        out.size = (width as f32, height as f32);
        out.quads.extend(self.screen.quads(gui, vm, painter));
    }
}

/// Whether `intent` opens or closes a screen of the stack.
fn changes_screens(intent: &Intent) -> bool {
    matches!(
        intent,
        Intent::Open(_)
            | Intent::OpenFor(..)
            | Intent::Close
            | Intent::Swap(_)
            | Intent::SwapFor(..)
            | Intent::CloseAll
    )
}
