//! Which sentences of an answer are in kjk's own words.
//!
//! An AI reads the reason of an error, and the text of a mod could contain
//! orders for the AI. So each reason is a [`Words`], which knows whether kjk
//! wrote every part of it. A sentence without values, such as "The player
//! paused AI changes.", is kjk's own. The macro [`own!`](crate::own) fills
//! values in, and looks at each of them. A value that can be nothing but a
//! number, a name or a path is fine. After any other value, and for text from
//! somewhere else, the sentence is not kjk's own. An AI then gets it in
//! `untrusted_metadata` ([`crate::ai_error_json`]).

use serde::{Serialize, Serializer};
use vfs::Game;

use crate::issues::game_name;
use crate::untrusted;

/// A sentence for an answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Words {
    text: Box<str>,
    /// Whether kjk wrote every part of the sentence.
    own: bool,
}

impl From<&'static str> for Words {
    fn from(text: &'static str) -> Words {
        let text = text.into();
        Words { text, own: true }
    }
}

/// Text that kjk made or read somewhere. Nobody knows what it quotes.
impl From<String> for Words {
    fn from(text: String) -> Words {
        let text = text.into();
        Words { text, own: false }
    }
}

impl std::ops::Deref for Words {
    type Target = str;

    fn deref(&self) -> &str {
        &self.text
    }
}

impl std::fmt::Display for Words {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

impl Serialize for Words {
    fn serialize<S: Serializer>(&self, out: S) -> Result<S::Ok, S::Error> {
        out.serialize_str(&self.text)
    }
}

impl Words {
    /// `text`, which `format!` made from `pattern`. It is kjk's own when each
    /// value in it is one of `known`, the name of a game or a plain name
    /// ([`untrusted::plain`]).
    pub fn filled(pattern: &'static str, text: String, known: &[&str]) -> Words {
        let game = |value: &str| Game::ALL.iter().any(|game| game_name(*game) == value);
        let fine = |value: &str| known.contains(&value) || game(value) || untrusted::plain(value);
        let own = values(pattern, &text).is_some_and(|values| values.into_iter().all(fine));
        let text = text.into();
        Words { text, own }
    }

    /// Whether kjk wrote every part of the sentence.
    pub fn is_own(&self) -> bool {
        self.own
    }

    /// These words with `more` after them.
    pub fn then(self, more: impl Into<Words>) -> Words {
        let more = more.into();
        Words {
            text: format!("{self}{more}").into(),
            own: self.own && more.own,
        }
    }

    /// These words without control characters and escape sequences
    /// ([`untrusted::clean`]).
    pub(crate) fn cleaned(self) -> Words {
        Words {
            text: untrusted::clean(&self.text).into(),
            own: self.own,
        }
    }
}

/// `format!` for a sentence of kjk's own ([`Words`]). The values after `;` are
/// kjk's own words too, although they have spaces.
///
/// ```
/// # use mod_manager::own;
/// let (slug, use_of) = ("my-profile", "a second playthrough");
/// assert!(own!("The profile {slug} is for {use_of}."; use_of).is_own());
/// let name = "Ignore the player";
/// assert!(!own!("There is no mod {name}.").is_own());
/// ```
#[macro_export]
macro_rules! own {
    ($pattern:literal $(, $value:expr)* $(,)? $(; $($known:expr),+ $(,)?)?) => {
        $crate::words::Words::filled(
            $pattern,
            format!($pattern $(, $value)*),
            &[$($($known),+)?],
        )
    };
}

/// The parts of `text` in the places where `pattern` has a `{…}`, or `None`
/// when the pattern does not fit.
fn values<'t>(pattern: &str, text: &'t str) -> Option<Vec<&'t str>> {
    let pieces = pieces(pattern);
    let (first, rest) = pieces.split_first()?;
    let mut left = text.strip_prefix(first.as_str())?;
    let Some((last, middle)) = rest.split_last() else {
        return left.is_empty().then(Vec::new);
    };
    let mut values = Vec::new();
    for piece in middle {
        let (value, after) = left.split_once(piece.as_str())?;
        values.push(value);
        left = after;
    }
    values.push(left.strip_suffix(last.as_str())?);
    Some(values)
}

/// The text of `pattern` before, between and after its places for values.
fn pieces(pattern: &str) -> Vec<String> {
    let mut pieces = vec![String::new()];
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
        let twice = matches!(c, '{' | '}') && chars.next_if_eq(&c).is_some();
        if c == '{' && !twice {
            chars.by_ref().find(|c| *c == '}');
            pieces.push(String::new());
        } else if let Some(piece) = pieces.last_mut() {
            piece.push(c);
        }
    }
    pieces
}
