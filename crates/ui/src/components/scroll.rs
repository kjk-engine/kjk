//! The scroll bar of rows that are not a list box's: rows the screen lays
//! out as copies of a row, such as the graphics menu's. The control is a
//! copy of a KOTOR list box (`part = "optfeedback:LB_OPTIONS"`) drawn as a
//! panel, so it keeps the box's frame and its scroll bar's art. The screen
//! says how many rows there are, how many show and which is first, and
//! this draws KOTOR's scroll bar for them, as a list box draws its own.

use fmt_odyssey::gui::{Component as Placed, Control};

use super::{Component, Opt};
use crate::draw::DrawList;
use crate::paint::{ControlState, Painter};

pub struct Scroll;

impl Component for Scroll {
    fn name(&self) -> &'static str {
        "scroll"
    }

    fn options(&self) -> &'static [Opt] {
        &[]
    }

    fn values(&self) -> &'static [(&'static str, &'static str)] {
        &[
            ("count", "how many rows there are"),
            ("shown", "how many of them show at once"),
            ("first", "the first row shown, from 0"),
        ]
    }

    fn paint(
        &self,
        control: &Control,
        _placed: &Placed,
        state: &ControlState,
        painter: &mut Painter,
        out: &mut DrawList,
    ) {
        let Some(bar) = control.scrollbar.as_deref() else {
            return;
        };
        let number = |name: &str| state.value_named(name).unwrap_or(0.0).max(0.0) as usize;
        // The bar shows only while some rows do not show.
        painter.scrollbar(
            bar,
            (number("count"), number("shown"), number("first")),
            false,
            out,
        );
    }
}
