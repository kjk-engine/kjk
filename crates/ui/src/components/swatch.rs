//! A colour swatch: a square of one colour inside the control's frame, such
//! as a skin tone or a hair colour to choose from. The colour is the
//! colour itself, so a KOTOR 1 campaign does not recolour it, while the
//! frame around it is recoloured with the rest of the layout.

use fmt_odyssey::gui::{Component as Placed, Control};

use super::{Component, Opt, colour_of, colour_text};
use crate::draw::{DrawList, Quad};
use crate::paint::{ControlState, Painter};

pub struct Swatch;

impl Component for Swatch {
    fn name(&self) -> &'static str {
        "swatch"
    }

    fn options(&self) -> &'static [Opt] {
        &[Opt {
            name: "color",
            sets: "the colour shown while the screen gives none (`ControlState::shown_colour`); without it nothing is shown",
            read: |value, tokens| tokens.colour(value).map(colour_text),
        }]
    }

    fn paint(
        &self,
        control: &Control,
        placed: &Placed,
        state: &ControlState,
        painter: &mut Painter,
        out: &mut DrawList,
    ) {
        let Some([r, g, b]) = state
            .shown_colour
            .or_else(|| placed.option("color").and_then(colour_of))
        else {
            return;
        };
        let rect = painter.inside_frame(control);
        out.quads.push(Quad::solid(rect, [r, g, b, 1.0]));
    }
}
