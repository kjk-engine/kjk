//! A page at rest: one that nothing happens to is drawn once and shown again
//! each frame, with only its pulses going on (`Pulses`).
//!
//! The stack finds a page at rest where the player does nothing, no timer of
//! the page's runs (`Screen::still`) and two frames made in full came out the
//! same but for quads that pulse (`Rest::note`). It stays so while all that the
//! frame is made of is as it was (`From`). Anything else makes it in full.

use crate::draw::{DrawList, Quad, Sizing};
use crate::input::UiInput;
use crate::paint::Palette;
use crate::vm::ViewModel;

/// What a frame is made of besides the screens.
#[derive(Clone, PartialEq)]
pub struct From<V> {
    /// The input, its time left out.
    pub input: UiInput,
    pub sizing: Sizing,
    pub palette: Palette,
    /// The screens are over a live world.
    pub veiled: bool,
    /// The assets' (`Assets::generation`).
    pub generation: (u64, u32),
    pub vm: V,
}

impl From<&ViewModel> {
    fn is(&self, last: &From<ViewModel>) -> bool {
        self.input == last.input
            && self.sizing == last.sizing
            && self.palette == last.palette
            && self.veiled == last.veiled
            && self.generation == last.generation
            && *self.vm == last.vm
    }

    fn kept(&self) -> From<ViewModel> {
        From {
            input: self.input.clone(),
            sizing: self.sizing,
            palette: self.palette,
            veiled: self.veiled,
            generation: self.generation,
            vm: self.vm.clone(),
        }
    }
}

/// The two alphas that go up and down by themselves: the focus's
/// (`Painter::pulse`) and a border's or a scroll arrow's (`Brush::pulsing`).
pub type Pulses = [f32; 2];
/// How far each has to move between two frames to tell what pulses with it.
const APART: f32 = 0.02;
/// How far a quad's alpha may be from its pulse's.
const NEAR: f32 = 0.0005;

/// The last frame made in full while nothing happened.
#[derive(Default)]
pub struct Rest {
    kept: Option<Kept>,
    /// How many times in a row the menus' values had changed when a frame was
    /// to be kept, up to `MISSES`, and how many frames are not to be: where
    /// they change each frame (co-op's world going on behind a menu), a copy of
    /// them all each frame would be for nothing.
    misses: u32,
    skip: u32,
}

const MISSES: u32 = 4;

struct Kept {
    from: From<ViewModel>,
    layers: Vec<DrawList>,
    /// The pulses they were drawn at.
    at: Pulses,
    /// None until a second frame came out the same.
    pulsing: Option<Vec<Pulsing>>,
}

/// A quad that pulses: its layer and place, which pulse it has, and its alpha
/// at a pulse of 1.
struct Pulsing {
    layer: usize,
    quad: usize,
    with: usize,
    alpha: f32,
}

impl Rest {
    /// Whether a page was found at rest and nothing ended it since.
    pub fn found(&self) -> bool {
        (self.kept.as_ref()).is_some_and(|kept| kept.pulsing.is_some())
    }

    pub fn end(&mut self) {
        self.kept = None;
        self.skip = 0;
    }

    /// The frame's layers at the pulses `at`, where the page is at rest.
    pub fn layers(&self, from: &From<&ViewModel>, at: Pulses) -> Option<Vec<DrawList>> {
        let kept = self.kept.as_ref()?;
        let pulsing = kept.pulsing.as_ref()?;
        if !from.is(&kept.from) {
            return None;
        }
        let mut layers = kept.layers.clone();
        for one in pulsing {
            layers[one.layer].quads[one.quad].color[3] = one.alpha * at[one.with];
        }
        Some(layers)
    }

    /// Notes `layers`, made in full at the pulses `at` while nothing happened.
    pub fn note(&mut self, from: &From<&ViewModel>, layers: &[DrawList], at: Pulses) {
        // Let go at once where anything changed, kept again or not: the screens
        // may not be as they were even once it changes back.
        if self.kept.take_if(|kept| !from.is(&kept.from)).is_some() {
            self.misses = (self.misses + 1).min(MISSES);
            self.skip = (1 << self.misses) - 2;
        }
        if self.skip > 0 {
            self.skip -= 1;
            return;
        }
        if let Some(kept) = &mut self.kept {
            // At the same pulses nothing tells the quads that pulse from the rest.
            if (at.iter().zip(kept.at)).any(|(now, last)| (now - last).abs() < APART) {
                return;
            }
            self.misses = 0;
            kept.pulsing = pulsing((&kept.layers, kept.at), (layers, at));
            if kept.pulsing.is_none() {
                kept.layers = layers.to_vec();
                kept.at = at;
            }
            return;
        }
        self.kept = Some(Kept {
            from: from.kept(),
            layers: layers.to_vec(),
            at,
            pulsing: None,
        });
    }
}

/// The quads that pulse, where two frames are the same but for them.
fn pulsing(
    (last, before): (&[DrawList], Pulses),
    (now, at): (&[DrawList], Pulses),
) -> Option<Vec<Pulsing>> {
    let bare = |list: &DrawList| DrawList {
        quads: Vec::new(),
        ..list.clone()
    };
    let mut found = Vec::new();
    if last.len() != now.len() {
        return None;
    }
    for (layer, (last, now)) in last.iter().zip(now).enumerate() {
        if last.quads.len() != now.quads.len() || bare(last) != bare(now) {
            return None;
        }
        for (quad, (last, now)) in last.quads.iter().zip(&now.quads).enumerate() {
            if last == now {
                continue;
            }
            let mut color = last.color;
            color[3] = now.color[3];
            if (Quad { color, ..*last }) != *now {
                return None;
            }
            let full = |with: usize| last.color[3] / before[with];
            let mut fits =
                (0..at.len()).filter(|with| (full(*with) * at[*with] - now.color[3]).abs() < NEAR);
            // One it surely has: with both fitting, the next frame may tell.
            let (Some(with), None) = (fits.next(), fits.next()) else {
                return None;
            };
            found.push(Pulsing {
                layer,
                quad,
                with,
                alpha: full(with),
            });
        }
    }
    Some(found)
}
