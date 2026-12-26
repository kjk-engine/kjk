//! What mods ask for with `kjk.view_tables@1`: screens of their own, and the rows of the tables
//! on them.
//!
//! Every change is a [`ScreenRequest`], which the host carries out with the other requests of the
//! tick. `crate::campaign::Campaign::viewers` says who has a screen open.

pub use mod_abi::NO_ID;
pub use mod_abi::screens::{
    Cell, MOST_CELL_BYTES, MOST_CELLS, MOST_ICON_BYTES, MOST_NAME_BYTES, MOST_PAGE_BYTES,
    MOST_PAGE_ROWS, MOST_SCREEN_NAME_BYTES, MOST_TABLE_ROWS, Page, PageWriter, SCREENS_CAPABILITY,
    Viewer, is_name, screen_parts,
};

use crate::SimId;
use crate::cold_cx::KvValue;

/// A change that `kjk.view_tables@1` can ask for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScreenRequest {
    Open {
        who: SimId,
        /// The mod that has the screen, and the name of the screen, such as
        /// `my-mod:market_terminal`.
        screen: String,
        about: Option<SimId>,
    },
    Close {
        who: SimId,
    },
    /// The player sees a value on the screens of the mod.
    Value {
        who: SimId,
        key: String,
        value: KvValue,
    },
    /// The player gets rows of a table. The bytes are a [`Page`].
    Page {
        who: SimId,
        page: Box<[u8]>,
    },
}

impl ScreenRequest {
    /// The word for the request in the event `change.refused`.
    pub fn word(&self) -> &'static str {
        match self {
            Self::Open { .. } => "open",
            Self::Close { .. } => "close",
            Self::Value { .. } => "value",
            Self::Page { .. } => "page",
        }
    }

    /// The character of the player who sees the screen.
    pub fn who(&self) -> SimId {
        match self {
            Self::Open { who, .. }
            | Self::Close { who }
            | Self::Value { who, .. }
            | Self::Page { who, .. } => *who,
        }
    }
}

/// The whole name of a screen. A name without a mod, such as `market_terminal`, is a screen of
/// `mod_id` itself. `None` when it cannot be a name.
pub fn whole_name(mod_id: &str, name: &str) -> Option<String> {
    let whole = if name.contains(':') {
        name.to_string()
    } else {
        format!("{mod_id}:{name}")
    };
    screen_parts(&whole).is_some().then_some(whole)
}
