//! What reaches the screens in a frame, whatever the device: keys,
//! gamepad buttons and the pointer, already turned into the same few
//! moves.

/// One move of the focus or the open screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    /// Enter, gamepad A.
    Activate,
    /// Escape, gamepad B or Start.
    Back,
    /// A double click on what has the focus (a list row's `Screen::primary`:
    /// buy, use, equip, load; a party slot's add or remove), gamepad X.
    Primary,
    /// The menu bar's next and previous tab (gamepad RB and LB); a screen
    /// with no menu bar, its own tabs.
    NextTab,
    PrevTab,
    /// The page's own tabs (gamepad RT and LT): an item filter, a log.
    NextPage,
    PrevPage,
    /// The screen's OK, Done or Accept (gamepad Menu); one with none closes.
    Accept,
    /// The screen's second button (gamepad Y): Default, Take all. On an
    /// in-game page with no use of its own for it, the next party member.
    Second,
    /// The screen's third button (gamepad View, which some pads call Back,
    /// Select or Share): a save's rename. A screen with no use for it
    /// leaves it.
    Third,
    /// Ctrl+A on the keyboard: every item of a list picked, where a screen
    /// picks items (the save screens' select mode). A screen with no use
    /// for it leaves it.
    SelectAll,
    ScrollUp,
    ScrollDown,
    Backspace,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UiInput {
    pub keys: Vec<Key>,
    /// Characters typed this frame.
    pub text: String,
    /// The keys pressed this frame by name (`KeyW`), for binding them.
    pub raw: Vec<String>,
    /// Where the pointer is, in window pixels.
    pub pointer: Option<[f32; 2]>,
    /// The pointer moved this frame.
    pub moved: bool,
    /// The main button was pressed this frame.
    pub click: bool,
    /// The main button is held down (a drag goes on while it is).
    pub held: bool,
    /// Ctrl is held down: a click with it on a save's row picks the save.
    pub ctrl: bool,
    /// Wheel notches, up positive.
    pub wheel: f32,
    /// The right stick's sideways push, from -1 (left) to 1 (right), and 0
    /// inside its dead zone, or the triggers' pull where it is the stronger
    /// (the right trigger as a push to the right). A screen may turn
    /// something with it (`Screen::stick`).
    pub turn: f32,
    /// The window's size in its logical pixels (macOS's points), which the
    /// screens are laid out in.
    pub window: (f32, f32),
    /// How many of the display's physical pixels each logical pixel of the
    /// window takes: 2 on a Retina Mac, 1 on most other displays. KOTOR 2
    /// sizes its text and its borders' corners in physical pixels
    /// (`draw::Sizing::physical`).
    pub scale_factor: f32,
    /// Seconds since the last frame.
    pub dt: f32,
}

impl UiInput {
    /// Whether the player does anything this frame.
    pub fn acts(&self) -> bool {
        !(self.keys.is_empty() && self.raw.is_empty() && self.text.is_empty())
            || self.moved
            || self.click
            || self.held
            || self.wheel != 0.0
            || self.turn != 0.0
    }
}

impl Default for UiInput {
    fn default() -> UiInput {
        UiInput {
            keys: Vec::new(),
            text: String::new(),
            raw: Vec::new(),
            pointer: None,
            moved: false,
            click: false,
            held: false,
            ctrl: false,
            wheel: 0.0,
            turn: 0.0,
            window: (0.0, 0.0),
            scale_factor: 1.0,
            dt: 0.0,
        }
    }
}
