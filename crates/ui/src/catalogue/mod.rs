//! The UI catalogue: every screen module's stories, and the sizes and
//! inputs each story is drawn at (docs/UI-GUIDELINES.md). A story is a named
//! state of a screen, reached by the steps `kjk gui screen --step` takes.
//! Each module of `screens` has a story file of its own name in
//! `data/ui/stories`, which the approved test `ui_catalogue` checks. A story
//! may start from a capture of play (`data/ui/captures`): what the stories
//! draw of the view model at one moment of a real run, which the console's
//! `ui capture NAME [FOLDER]` writes.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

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

/// The story files' folder in the checkout (`root`): the catalogue is a
/// tool of the repository, not of a player's build.
pub fn folder() -> PathBuf {
    root().join(STORIES)
}

/// The captures' folder in the checkout (`root`).
pub fn captures() -> PathBuf {
    root().join(CAPTURES)
}

/// The root of the checkout: the first folder with this crate in it above
/// the program itself, above the package that `cargo run` or `cargo test`
/// runs, or above the working folder. Without one, as in a player's build,
/// it is a folder that does not exist.
///
/// It is looked up while the program runs. If this crate were built with
/// the checkout's path in it, two worktrees could not use one compiled copy
/// of it, or of any crate that depends on it (docs/BUILD.md).
pub fn root() -> PathBuf {
    static ROOT: LazyLock<PathBuf> = LazyLock::new(|| {
        [
            std::env::current_exe().ok(),
            std::env::var_os("CARGO_MANIFEST_DIR").map(PathBuf::from),
            std::env::current_dir().ok(),
        ]
        .into_iter()
        .flatten()
        .find_map(|start| {
            start
                .ancestors()
                .find(|folder| folder.join("crates/ui/Cargo.toml").is_file())
                .map(Path::to_path_buf)
        })
        .unwrap_or_else(|| PathBuf::from("no-kjk-checkout-found"))
    });
    ROOT.clone()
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
