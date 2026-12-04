//! The tokens of kjk's own types in `data/ui/tokens.json` (`token_types`):
//! KOTOR's textures, nine-slice borders and sounds that the code names by
//! their use. The build script writes a constant for each token.

use fmt_odyssey::gui::Border;

/// A nine-slice border (`com.kjk.nineSlice`): the texture of its corners,
/// the texture of its edges, and how wide their art is, in layout pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NineSlice {
    pub corner: &'static str,
    pub edge: &'static str,
    pub width: i32,
}

impl NineSlice {
    /// A KOTOR border drawn with these corners and edges, and nothing else
    /// set.
    pub fn border(self) -> Border {
        Border {
            corner: self.corner.into(),
            edge: self.edge.into(),
            dimension: self.width,
            ..Border::default()
        }
    }
}

include!(concat!(env!("OUT_DIR"), "/own_tokens.rs"));
