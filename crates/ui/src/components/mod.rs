//! kjk's components: kinds of control written once here, which any layout
//! file places with `component = "NAME"` and sets up with an `options`
//! table, with no code in the screen that shows one
//! (docs/UI-COMPONENTS.md). A component starts as a control like any other,
//! from a `part` or a `kind`, so it keeps KOTOR's frame, font and sounds.
//! The component draws what KOTOR has no control for over that frame.

use fmt_odyssey::gui::{Component as Placed, Control};
use toml_edit::Item;

use crate::bus::UiDataBus;
use crate::draw::DrawList;
use crate::layout_files::Tokens;
use crate::paint::{ControlState, Painter};

pub mod datapad;
pub mod pad_diagram;
pub mod pad_shapes;
pub mod pad_words;
pub(crate) mod radial_wheel;
mod scroll;
pub mod slider;
mod swatch;

/// A kind of control that kjk adds to KOTOR's.
pub trait Component: Sync {
    /// The name a layout file gives it, as `component = "swatch"`.
    fn name(&self) -> &'static str;

    /// Each option, with what it sets and how a layout file's value of it
    /// reads.
    fn options(&self) -> &'static [Opt];

    /// Each number it reads from the screen by name
    /// (`ControlState::value_named`), with what it sets, for the docs.
    fn values(&self) -> &'static [(&'static str, &'static str)] {
        &[]
    }

    /// Whether it draws the whole control, so that the painter draws
    /// neither the control's frame nor a slider's thumb.
    fn draws_whole(&self, _placed: &Placed, _state: &ControlState) -> bool {
        false
    }

    /// The option `key` as a layout file writes it, written down as the
    /// control keeps it (`Placed::option`) by its entry in `options`, or
    /// why it is refused.
    fn read(&self, key: &str, value: &Item, tokens: &Tokens) -> Result<String, String> {
        match self.options().iter().find(|option| option.name == key) {
            Some(option) => (option.read)(value, tokens),
            None => {
                let options: Vec<&str> = self.options().iter().map(|option| option.name).collect();
                Err(format!(
                    "unknown option `{key}`; the options of a {} are {}",
                    self.name(),
                    options.join(", ")
                ))
            }
        }
    }

    /// What it draws over the control's frame and under its words, from
    /// its options and from what the screen's `state` gives this frame.
    fn paint(
        &self,
        control: &Control,
        placed: &Placed,
        state: &ControlState,
        painter: &mut Painter,
        out: &mut DrawList,
    );

    /// Bus-aware paint hook. Defaults to [`Component::paint`].
    fn paint_with_bus(
        &self,
        control: &Control,
        placed: &Placed,
        state: &ControlState,
        _bus: Option<&UiDataBus>,
        painter: &mut Painter,
        out: &mut DrawList,
    ) {
        self.paint(control, placed, state, painter, out);
    }

    /// Optional custom hit-test in layout coordinates, returning an `on_press`
    /// action string (such as `"@dialog:reply:0"` or `"<mod>:<input>"`).
    fn hit_test(
        &self,
        _control: &Control,
        _placed: &Placed,
        _bus: &UiDataBus,
        _point: [f32; 2],
    ) -> Option<String> {
        None
    }
}

/// An option of a component: its name in a layout file, what it sets, and
/// how its value reads into the text the control keeps.
pub struct Opt {
    pub name: &'static str,
    pub sets: &'static str,
    pub read: fn(&Item, &Tokens) -> Result<String, String>,
}

/// Every component, by name.
pub const ALL: [&dyn Component; 6] = [
    &datapad::Datapad,
    &pad_diagram::PadDiagram,
    &radial_wheel::RadialWheel,
    &scroll::Scroll,
    &slider::Slider,
    &swatch::Swatch,
];

pub fn named(name: &str) -> Option<&'static dyn Component> {
    ALL.into_iter().find(|component| component.name() == name)
}

/// The names of all the components, for errors.
pub fn names() -> String {
    ALL.map(|component| component.name()).join(", ")
}

/// Draws the component `control` is without a [`UiDataBus`].
pub fn paint(control: &Control, state: &ControlState, painter: &mut Painter, out: &mut DrawList) {
    paint_with_bus(control, state, None, painter, out);
}

/// Draws the component `control` is with optional [`UiDataBus`] access.
pub(crate) fn paint_with_bus(
    control: &Control,
    state: &ControlState,
    bus: Option<&UiDataBus>,
    painter: &mut Painter,
    out: &mut DrawList,
) {
    let Some(placed) = control.component.as_deref() else {
        return;
    };
    if let Some(component) = named(&placed.name) {
        component.paint_with_bus(control, placed, state, bus, painter, out);
    }
}

/// Whether the component `control` is draws the whole control
/// (`Component::draws_whole`).
pub(crate) fn draws_whole(control: &Control, state: &ControlState) -> bool {
    (control.component.as_deref())
        .is_some_and(|placed| named(&placed.name).is_some_and(|it| it.draws_whole(placed, state)))
}

/// Hit-tests the component `control` is against `point` (layout coordinates).
pub fn hit_test(control: &Control, bus: &UiDataBus, point: [f32; 2]) -> Option<String> {
    let placed = control.component.as_deref()?;
    let component = named(&placed.name)?;
    component.hit_test(control, placed, bus, point)
}

/// A colour as an option holds it: three numbers from 0 to 1.
pub(crate) fn colour_text([r, g, b]: [f32; 3]) -> String {
    format!("{r} {g} {b}")
}

pub(crate) fn colour_of(text: &str) -> Option<[f32; 3]> {
    let numbers: Vec<f32> = (text.split_whitespace())
        .filter_map(|n| n.parse().ok())
        .collect();
    match numbers[..] {
        [r, g, b] => Some([r, g, b]),
        _ => None,
    }
}
