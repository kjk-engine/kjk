//! The UI catalogue: every screen module's stories, and the sizes and
//! inputs each story is drawn at (docs/UI-GUIDELINES.md). A story is a named
//! state of a screen, reached by the steps `kjk gui screen --step` takes.
//! Each module of `screens` has a story file of its own name in
//! `data/ui/stories`, which the approved test `ui_catalogue` checks. A story
//! may start from a capture of play (`data/ui/captures`): what the stories
//! draw of the view model at one moment of a real run, which the console's
//! `ui capture NAME [FOLDER]` writes.

mod capture;
mod check;
mod stage;
mod step;
mod story;
mod talk;

pub use capture::{Capture, capture_folder, read_capture, write_capture};
pub use check::{Problem, check};
pub use stage::{Banner, Lobby, Source, Stage};
pub use step::{Form, MOVES, STEPS, Step};
pub use story::{Status, Stories, Story, parse, read_all, slug};
pub use talk::{StandInTalk, Talk, TalkIndex, TalkLine, TalkTable, game_words};

include!(concat!(env!("OUT_DIR"), "/screen_modules.rs"));

/// The folder of the story files, from the repository's root.
pub const STORIES: &str = "data/ui/stories";

/// The folder of the captures of play, from the repository's root.
pub const CAPTURES: &str = "data/ui/captures";

/// The screen a story names to show what is drawn over play: KOTOR's HUD,
/// its floating target block, the power wheel and the banner
/// (`crate::hud_layer`). They are drawn outside the screen stack.
pub const PLAY: &str = "play";

/// The story files' folder in the checkout this was built from: the
/// catalogue is a tool of the repository, not of a player's build.
pub fn folder() -> std::path::PathBuf {
    root().join(STORIES)
}

/// The captures' folder in the checkout this was built from.
pub fn captures() -> std::path::PathBuf {
    root().join(CAPTURES)
}

/// The root of the checkout this was built from.
pub fn root() -> std::path::PathBuf {
    let crate_folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    crate_folder
        .parent()
        .and_then(std::path::Path::parent)
        .unwrap_or(crate_folder)
        .to_path_buf()
}

/// A screen size the catalogue draws: its picture's size in the display's
/// physical pixels, and the display's physical pixels to each logical one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Size {
    pub name: &'static str,
    pub pixels: (u32, u32),
    pub factor: f32,
}

impl Size {
    /// The window the screens are stepped in, in logical pixels.
    pub fn window(self) -> (f32, f32) {
        (
            self.pixels.0 as f32 / self.factor,
            self.pixels.1 as f32 / self.factor,
        )
    }

    pub fn named(name: &str) -> Option<Size> {
        SIZES.into_iter().find(|size| size.name == name)
    }
}

/// The five sizes of docs/UI-GUIDELINES.md.
pub const SIZES: [Size; 5] = [
    Size {
        name: "deck",
        pixels: (1280, 800),
        factor: 1.0,
    },
    Size {
        name: "1080p",
        pixels: (1920, 1080),
        factor: 1.0,
    },
    Size {
        name: "4k",
        pixels: (3840, 2160),
        factor: 1.0,
    },
    Size {
        name: "4x3",
        pixels: (1440, 1080),
        factor: 1.0,
    },
    Size {
        name: "ultrawide",
        pixels: (3440, 1440),
        factor: 1.0,
    },
];

impl std::str::FromStr for Size {
    type Err = String;

    fn from_str(name: &str) -> Result<Size, String> {
        Size::named(name).ok_or_else(|| {
            let names: Vec<&str> = SIZES.iter().map(|size| size.name).collect();
            format!("{name}: not a size, which is one of {}", names.join(", "))
        })
    }
}

/// What a story is played with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    /// A controller, its hints shown.
    Pad,
    /// The mouse and the keyboard.
    Mouse,
}

impl Input {
    pub const ALL: [Input; 2] = [Input::Pad, Input::Mouse];

    pub fn name(self) -> &'static str {
        match self {
            Input::Pad => "pad",
            Input::Mouse => "mouse",
        }
    }

    pub fn named(name: &str) -> Option<Input> {
        Input::ALL.into_iter().find(|input| input.name() == name)
    }

    /// The steps that set the input up before a story's own, at `size`: a
    /// controller's glyphs are the Steam Deck's on the Deck, else an Xbox
    /// pad's.
    pub fn steps(self, size: Size) -> Vec<Step> {
        use crate::icons::Kind;
        match self {
            Input::Pad if size.name == "deck" => vec![Step::pad(Kind::Deck)],
            Input::Pad => vec![Step::pad(Kind::Xbox)],
            Input::Mouse => Vec::new(),
        }
    }
}

impl std::str::FromStr for Input {
    type Err = String;

    fn from_str(name: &str) -> Result<Input, String> {
        Input::named(name).ok_or(format!("{name}: pad or mouse"))
    }
}

/// The games a story is drawn on, all of them unless it names some.
pub const GAMES: [vfs::Game; 2] = [vfs::Game::Kotor1, vfs::Game::Kotor2];

/// The game of `GAMES` that `key` names (`k1`, `tsl`).
pub fn game(key: &str) -> Result<vfs::Game, String> {
    (vfs::Game::from_key(key).filter(|game| GAMES.contains(game)))
        .ok_or(format!("{key}: not k1 or tsl"))
}

/// `error` named with the file or folder it came from.
pub fn why(path: &std::path::Path, error: impl std::fmt::Display) -> String {
    format!("{}: {error}", path.display())
}
