//! The datapad that the graphics menu sits in during play
//! (https://github.com/kjk-engine/roadmap/issues/27). Its body is kjk's own
//! art, a 3D model rendered by `crates/ui/art/datapad/frame3d.py`, in
//! KOTOR 1's blue on a KOTOR 1 campaign and KOTOR 2's brown on a KOTOR 2
//! campaign. It is the one approved exception to rule K-8 of
//! docs/UI-GUIDELINES.md. Everything inside its screen is drawn from KOTOR's
//! own art by the layout's other controls.
//!
//! A layout places the datapad twice over the same box, which is as tall as
//! the datapad is drawn: first with `part = "back"`, which draws the shadow
//! the datapad throws to its right and the screen's dark glass, and last
//! with `part = "front"`, which draws the screen's tint, its darker edges,
//! its scan lines and its glares over the menu, and then the body, whose
//! rounded opening cuts the menu to the screen's corners.
//!
//! The pictures it draws are made textures (`icons::MADE`) named from
//! `PREFIX`. The body is read from a render at twice the size for a 1080p
//! window and scaled to the window's pixels, so it is sharp at every size.

use std::sync::{Arc, Mutex};

use fmt_odyssey::gui::{Component as Placed, Control};

use super::{Component, Opt};
use crate::draw::{DrawList, Glass, Quad};
use crate::paint::{ControlState, Painter, rect_of};

pub struct Datapad;

/// The narrowest window, as its width over its height, that the datapad is
/// drawn in. A narrower one, such as a 4:3 window, leaves too little of the
/// world beside it, so the menu is the page there.
const DATAPAD_SHAPE: f32 = 1.5;

/// Whether a screen drawn in the datapad, such as the graphics menu, docks
/// as the datapad beside the world on a
/// window of `window` pixels: the window is at least `DATAPAD_SHAPE` wide,
/// and no conversation or cutscene holds the screen. A window with no
/// height, as one not yet sized, has no datapad.
pub fn docks(window: (f32, f32), vm: &crate::vm::ViewModel) -> bool {
    window.1 > 0.0 && window.0 >= window.1 * DATAPAD_SHAPE && vm.dialog.is_none() && !vm.camera_feed
}

/// The start of the names of the datapad's made textures.
pub const PREFIX: &str = "kjk_datapad_";

/// The render of the body, for a window 2160 pixels high. The pictures are in
/// a function and not in a `const`, because the compiler writes the value of a
/// `const` into the crate's metadata as well, as text four times as long as
/// the file. That made each compiled copy of this crate 68 MB larger.
fn body_png(recoloured: bool) -> &'static [u8] {
    if recoloured {
        include_bytes!("../../art/datapad/datapad-k1.png")
    } else {
        include_bytes!("../../art/datapad/datapad-tsl.png")
    }
}

/// The body's picture for a 1080p window: its size, the screen's opening
/// in it (left, top, right, bottom), and the radius of the opening's
/// corners, in its pixels (`crates/ui/art/datapad/README.md`). The body
/// drawn over the screen cuts what lies under the opening's corners.
pub const BODY: [f32; 2] = [1162.0, 1080.0];
pub const OPENING: [f32; 4] = [110.0, 64.0, 1066.0, 988.0];
const CORNER: f32 = 44.0;
/// Where the body's front face ends, in the same pixels. The side wall is
/// to its right.
const FACE: f32 = 1126.0;

/// The scan lines: one line of black at this alpha every `LINE_EVERY`
/// pixels of the window.
const LINE_ALPHA: f32 = 0.2;
const LINE_EVERY: u32 = 3;
/// The glares in the corners: each an ellipse of white, its radii in pixels
/// of a 1080p window, its centre as shares of the screen's width and
/// height, and its alpha at the centre. The top ones are brighter.
const GLARES: [([f32; 2], [f32; 2], f32); 4] = [
    ([170.0, 100.0], [0.11, 0.09], 0.10),
    ([170.0, 100.0], [0.89, 0.09], 0.10),
    ([170.0, 84.0], [0.11, 0.93], 0.07),
    ([170.0, 84.0], [0.89, 0.93], 0.07),
];
/// The darker edges: black up to this alpha at the screen's edges.
const EDGE_ALPHA: f32 = 0.35;
/// The shadow to the body's right: how far it reaches, in pixels of a
/// 1080p window, past the body's face, and its alpha there.
const SHADOW_REACH: f32 = 64.0;
const SHADOW_ALPHA: f32 = 0.7;

/// The textures, by what follows `PREFIX` in their names.
const GLARE: &str = "glare";
const EDGES: &str = "edges";
const SHADOW: &str = "shadow";
const TINT: &str = "tint";
pub const LINES: &str = "lines_";
pub const BODY_NAME: &str = "body_";

impl Component for Datapad {
    fn name(&self) -> &'static str {
        "datapad"
    }

    fn options(&self) -> &'static [Opt] {
        &[Opt {
            name: "part",
            sets: "what it draws: `back` (the shadow and the screen's glass, placed before the menu) or `front` (the screen's effect and the body, placed after the menu)",
            read: |value, _| match value.as_str() {
                Some(part @ ("back" | "front")) => Ok(part.to_string()),
                _ => Err("a part is `back` or `front`".to_string()),
            },
        }]
    }

    fn paint(
        &self,
        control: &Control,
        placed: &Placed,
        _state: &ControlState,
        painter: &mut Painter,
        out: &mut DrawList,
    ) {
        let [left, top, _, height] = rect_of(control);
        // Layout pixels to one pixel of the 1080p body.
        let unit = height / BODY[1];
        let at = |x: f32, y: f32| [left + x * unit, top + y * unit];
        let [x0, y0] = at(OPENING[0], OPENING[1]);
        let [x1, y1] = at(OPENING[2], OPENING[3]);
        let screen = [x0, y0, x1 - x0, y1 - y0];
        // The window's pixels to a layout pixel.
        let pixel = painter.textures.sizing().pixel.max(f32::EPSILON);
        let source = painter.source;
        let mut made = |name: &str| painter.textures.texture(source, &format!("{PREFIX}{name}"));
        if placed.option("part") == Some("back") {
            if let Some(shadow) = made(SHADOW) {
                let [face, _] = at(FACE, 0.0);
                out.quads.push(Quad::image(
                    [face, top, SHADOW_REACH * unit, height],
                    shadow,
                    [0.0, 0.0, 0.0, SHADOW_ALPHA],
                ));
            }
            out.quads
                .push(Quad::solid(screen, painter.textures.tokens().datapad_glass));
            out.glass = Some(Glass {
                quads: (out.quads.len(), out.quads.len()),
                rect: screen,
                radius: CORNER * unit,
                glow: painter.palette.base,
            });
            return;
        }
        if let Some(glass) = &mut out.glass {
            glass.quads.1 = out.quads.len();
        }
        if let Some(tint) = made(TINT) {
            out.quads.push(Quad::image(screen, tint, [1.0; 4]));
        }
        if let Some(edges) = made(EDGES) {
            out.quads
                .push(Quad::image(screen, edges, [0.0, 0.0, 0.0, 1.0]));
        }
        let lines_high = (screen[3] / pixel).round().max(1.0) as u32;
        if let Some(lines) = made(&format!("{LINES}{lines_high}")) {
            out.quads
                .push(Quad::image(screen, lines, [0.0, 0.0, 0.0, 1.0]));
        }
        if let Some(glare) = made(GLARE) {
            for ([across, down], [x, y], alpha) in GLARES {
                let centre = [x0 + screen[2] * x, y0 + screen[3] * y];
                let (across, down) = (across * unit, down * unit);
                out.quads.push(Quad {
                    clip: Some(screen),
                    ..Quad::image(
                        [
                            centre[0] - across,
                            centre[1] - down,
                            2.0 * across,
                            2.0 * down,
                        ],
                        glare,
                        [1.0, 1.0, 1.0, alpha],
                    )
                });
            }
        }
        let body_high = (height / pixel).round().max(1.0) as u32;
        if let Some(body) = made(&format!("{BODY_NAME}{body_high}")) {
            out.quads.push(Quad::image(
                [left, top, BODY[0] * unit, height],
                body,
                [1.0; 4],
            ));
        }
    }
}

/// The made texture `name` names, for the datapad (`icons::MADE`): its
/// width, its height and its RGBA bytes. `recoloured` is set on a KOTOR 1
/// campaign. A body is made from its render each time. The game's own
/// assets keep the render while the options pages are open (`Cache`).
pub fn made(name: &str, recoloured: bool) -> Option<crate::icons::Drawn> {
    Cache::default().made(name, recoloured)
}

/// The made texture `name` names, other than a body.
fn made_plain(name: &str, recoloured: bool) -> Option<crate::icons::Drawn> {
    if let Some(high) = name.strip_prefix(LINES) {
        let high: u32 = high.parse().ok().filter(|high| (1..=8640).contains(high))?;
        let rows = (0..high).flat_map(|row| {
            let alpha = if row % LINE_EVERY == 0 {
                LINE_ALPHA
            } else {
                0.0
            };
            [255, 255, 255, byte(alpha)]
        });
        return Some((1, high, rows.collect()));
    }
    match name {
        TINT => {
            let tokens = crate::tokens::UiTokens::embedded();
            let tint = if recoloured {
                tokens.datapad_tint_k1
            } else {
                tokens.datapad_tint_tsl
            };
            Some((1, 1, tint.map(byte).to_vec()))
        }
        GLARE => Some(soft(64, 64, |x, y| {
            let distance = (x * x + y * y).sqrt();
            (1.0 - distance).max(0.0)
        })),
        EDGES => Some(soft(128, 128, |x, y| {
            // The CSS of the approved design: an ellipse three quarters of
            // the screen's width and height across, clear to 55% of the way
            // out, then darker to its edge and past it.
            let distance = (x * x + y * y).sqrt() / 0.75;
            EDGE_ALPHA * ((distance - 0.55) / 0.45).clamp(0.0, 1.0)
        })),
        SHADOW => Some(soft(64, 1, |x, _| {
            let out = (x + 1.0) / 2.0;
            (1.0 - out).powi(2)
        })),
        _ => None,
    }
}

/// An alpha from 0 to 1 as a byte.
fn byte(alpha: f32) -> u8 {
    (alpha.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// A white texture of `width` by `height` whose alpha is `alpha` of each
/// pixel's centre, from -1 to 1 across and down.
fn soft(width: u32, height: u32, alpha: impl Fn(f32, f32) -> f32) -> crate::icons::Drawn {
    let at = |n: u32, of: u32| (n as f32 + 0.5) / of as f32 * 2.0 - 1.0;
    let bytes = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .flat_map(|(x, y)| [255, 255, 255, byte(alpha(at(x, width), at(y, height)))])
        .collect();
    (width, height, bytes)
}

/// A render decoded with its opening clear (`decode`).
type Render = Arc<(u32, u32, Vec<u8>)>;

/// What the datapad keeps of its body while the options pages are open
/// during play. The game's assets own one (`assets::GuiAssets`), and share
/// it with the thread that makes a body ahead.
#[derive(Clone, Default)]
pub struct Cache(Arc<Mutex<Kept>>);

#[derive(Default)]
struct Kept {
    /// Counts the times the body was let go (`release`). A body made ahead
    /// on another thread is kept only if none was let go since it began.
    released: u64,
    /// The render of one game's body, decoded. It is about 20 MB.
    render: Option<(bool, Render)>,
    /// A body made ahead of the datapad's first frame, for one game and
    /// one height (`prepare`).
    prepared: Option<(bool, u32, crate::icons::Drawn)>,
}

impl Cache {
    /// The made texture `name` names (`made`), a body made ahead or from
    /// the render kept.
    pub fn made(&self, name: &str, recoloured: bool) -> Option<crate::icons::Drawn> {
        let name = name.strip_prefix(PREFIX)?;
        match name.strip_prefix(BODY_NAME) {
            Some(high) => {
                let high: u32 = high
                    .parse()
                    .ok()
                    .filter(|high| (16..=8640).contains(high))?;
                self.body(recoloured, high)
            }
            None => made_plain(name, recoloured),
        }
    }

    /// Makes the body of a window `high` pixels high on another thread, so
    /// that the datapad's first frame does not wait for it. The game calls
    /// it when the options page opens during play. If the page closes
    /// before the body is made, the body and its render are not kept.
    pub fn prepare(&self, recoloured: bool, high: u32) {
        if !(16..=8640).contains(&high) {
            return;
        }
        let Some(released) = self.0.lock().ok().map(|kept| kept.released) else {
            return;
        };
        let cache = self.clone();
        std::thread::spawn(move || {
            if let Some(drawn) = cache.make_body(recoloured, high, Some(released))
                && let Ok(mut kept) = cache.0.lock()
                && kept.released == released
            {
                kept.prepared = Some((recoloured, high, drawn));
            }
        });
    }

    /// Lets go of the render and of a body made ahead and not drawn.
    pub fn release(&self) {
        if let Ok(mut kept) = self.0.lock() {
            kept.released += 1;
            kept.render = None;
            kept.prepared = None;
        }
    }

    /// The body for a window `high` pixels high, made ahead or made now.
    fn body(&self, recoloured: bool, high: u32) -> Option<crate::icons::Drawn> {
        let made_ahead = self.0.lock().ok().and_then(|mut kept| {
            kept.prepared
                .take_if(|(game, at, _)| *game == recoloured && *at == high)
                .map(|(_, _, drawn)| drawn)
        });
        made_ahead.or_else(|| self.make_body(recoloured, high, None))
    }

    /// The render scaled down, or up, to `high` pixels, its width in
    /// proportion. A body made ahead (`released`) is not made once the body
    /// was let go since it began.
    fn make_body(
        &self,
        recoloured: bool,
        high: u32,
        released: Option<u64>,
    ) -> Option<crate::icons::Drawn> {
        let let_go = |kept: &Kept| released.is_some_and(|released| released != kept.released);
        let kept_render = {
            let kept = self.0.lock().ok()?;
            if let_go(&kept) {
                return None;
            }
            kept.render
                .as_ref()
                .filter(|(game, _)| *game == recoloured)
                .map(|(_, render)| render.clone())
        };
        // The render is decoded without the lock held, so that the main
        // thread does not wait on it for a body made ahead.
        let render = match kept_render {
            Some(render) => render,
            None => {
                let render = Arc::new(decode(body_png(recoloured))?);
                let mut kept = self.0.lock().ok()?;
                if let_go(&kept) {
                    return None;
                }
                kept.render = Some((recoloured, render.clone()));
                render
            }
        };
        let (width, height, rgba) = &*render;
        let wide = ((*width as f32 * high as f32 / *height as f32).round() as u32).max(1);
        if (wide, high) == (*width, *height) {
            // At the render's own size the body is the render. The render
            // is let go rather than copied, and is decoded again if the
            // window's height changes.
            if let Ok(mut kept) = self.0.lock()
                && kept
                    .render
                    .as_ref()
                    .is_some_and(|(_, kept)| Arc::ptr_eq(kept, &render))
            {
                kept.render = None;
            }
            let (width, height, rgba) =
                Arc::try_unwrap(render).unwrap_or_else(|render| (*render).clone());
            return Some((width, height, rgba));
        }
        Some((wide, high, resample(rgba, (*width, *height), (wide, high))))
    }
}

/// The name of a mod's own render of the body, which a mod puts in the
/// game's override folder in place of kjk's (`body_from`).
pub const MOD_BODY: &str = "kjk_datapad_body";

/// The body for a window `high` pixels high, from a mod's own render
/// (`MOD_BODY`) `width` by `height` pixels. The render is drawn as kjk's
/// are, with the screen's opening at the same place in proportion, and
/// that opening is made clear.
pub fn body_from(width: u32, height: u32, mut rgba: Vec<u8>, high: u32) -> crate::icons::Drawn {
    open_screen(&mut rgba, width, height);
    let wide = ((width as f32 * high as f32 / height.max(1) as f32).round() as u32).max(1);
    (wide, high, resample(&rgba, (width, height), (wide, high)))
}

/// A render, its screen's opening made clear. The render draws the
/// opening black, and the menu shows through it.
fn decode(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Png).ok()?;
    let image = image.to_rgba8();
    let (width, height) = (image.width(), image.height());
    let mut rgba = image.into_raw();
    open_screen(&mut rgba, width, height);
    Some((width, height, rgba))
}

/// `rgba`, a render `width` by `height`, with the screen's opening clear:
/// each pixel's alpha lowered by how much of it lies inside the rounded
/// opening, so that its corners are smooth.
fn open_screen(rgba: &mut [u8], width: u32, height: u32) {
    let scale = height as f32 / BODY[1];
    let [x0, y0, x1, y1] = OPENING.map(|at| at * scale);
    let radius = CORNER * scale;
    // How far a point is outside the opening, in pixels. It is negative
    // inside.
    let outside = |x: f32, y: f32| {
        let dx = (x0 + radius - x).max(x - (x1 - radius)).max(0.0);
        let dy = (y0 + radius - y).max(y - (y1 - radius)).max(0.0);
        let corner = (dx * dx + dy * dy).sqrt() - radius;
        let edge = (x0 - x).max(x - x1).max(y0 - y).max(y - y1);
        if dx > 0.0 && dy > 0.0 { corner } else { edge }
    };
    let (left, right) = (x0.floor() as u32, (x1.ceil() as u32).min(width));
    let (top, bottom) = (y0.floor() as u32, (y1.ceil() as u32).min(height));
    for y in top..bottom {
        for x in left..right {
            let inside = (0.5 - outside(x as f32 + 0.5, y as f32 + 0.5)).clamp(0.0, 1.0);
            let at = ((y * width + x) * 4 + 3) as usize;
            rgba[at] = (rgba[at] as f32 * (1.0 - inside)).round() as u8;
        }
    }
}

/// `rgba` of size `from` scaled to `to`: each new pixel the average of the
/// old pixels it covers, each weighted by how much of it it covers, with
/// their colours weighted by their alpha so that the clear pixels around
/// the body do not darken its edge.
fn resample(rgba: &[u8], from: (u32, u32), to: (u32, u32)) -> Vec<u8> {
    let (sw, sh) = (from.0 as usize, from.1 as usize);
    let (dw, dh) = (to.0 as usize, to.1 as usize);
    // For each new pixel along an axis, the old pixels it covers and how
    // much of each.
    let spans = |old: usize, new: usize| -> Vec<Vec<(usize, f32)>> {
        let scale = old as f32 / new as f32;
        (0..new)
            .map(|at| {
                let (start, end) = (at as f32 * scale, (at + 1) as f32 * scale);
                let (start, end) = if scale < 1.0 {
                    // Larger: the old pixel under the centre, and its
                    // neighbour, by how near each is.
                    let centre = (start + end) / 2.0 - 0.5;
                    let low = centre.floor().clamp(0.0, (old - 1) as f32);
                    let high = (low + 1.0).min((old - 1) as f32);
                    let share = (centre - low).clamp(0.0, 1.0);
                    return vec![(low as usize, 1.0 - share), (high as usize, share)];
                } else {
                    (start, end)
                };
                let mut covered = Vec::new();
                let mut pixel = start.floor() as usize;
                while (pixel as f32) < end && pixel < old {
                    let over = end.min(pixel as f32 + 1.0) - start.max(pixel as f32);
                    if over > 0.0 {
                        covered.push((pixel, over / scale));
                    }
                    pixel += 1;
                }
                covered
            })
            .collect()
    };
    let across = spans(sw, dw);
    let down = spans(sh, dh);
    let premultiplied = |at: usize| {
        let alpha = rgba[at + 3] as f32 / 255.0;
        [
            rgba[at] as f32 * alpha,
            rgba[at + 1] as f32 * alpha,
            rgba[at + 2] as f32 * alpha,
            alpha,
        ]
    };
    let mut wide = vec![[0.0_f32; 4]; dw * sh];
    for y in 0..sh {
        for (x, covered) in across.iter().enumerate() {
            let mut sum = [0.0; 4];
            for &(old, weight) in covered {
                let pixel = premultiplied((y * sw + old) * 4);
                for channel in 0..4 {
                    sum[channel] += pixel[channel] * weight;
                }
            }
            wide[y * dw + x] = sum;
        }
    }
    let mut out = vec![0_u8; dw * dh * 4];
    for (y, covered) in down.iter().enumerate() {
        for x in 0..dw {
            let mut sum = [0.0; 4];
            for &(old, weight) in covered {
                let pixel = wide[old * dw + x];
                for channel in 0..4 {
                    sum[channel] += pixel[channel] * weight;
                }
            }
            let alpha = sum[3].clamp(0.0, 1.0);
            let at = (y * dw + x) * 4;
            for channel in 0..3 {
                let colour = if alpha > 0.0 {
                    sum[channel] / alpha
                } else {
                    0.0
                };
                out[at + channel] = colour.round().clamp(0.0, 255.0) as u8;
            }
            out[at + 3] = (alpha * 255.0).round() as u8;
        }
    }
    out
}

/// The datapad's textures are made: the body of each game at the heights
/// of the five catalogue sizes, as wide as its render's shape says, clear
/// in the screen's opening and solid on its metal; the scan lines one in
/// three; and each game's own tint.
pub(crate) fn probe() -> Result<String, String> {
    let alpha =
        |drawn: &crate::icons::Drawn, x: u32, y: u32| drawn.2[((y * drawn.0 + x) * 4 + 3) as usize];
    for recoloured in [true, false] {
        for high in [800, 1080, 1440, 2160] {
            let name = format!("{PREFIX}{BODY_NAME}{high}");
            let drawn = made(&name, recoloured).ok_or(format!("{name} is not made"))?;
            let wide = (BODY[0] * high as f32 / BODY[1]).round() as u32;
            if (drawn.0, drawn.1) != (wide, high) {
                return Err(format!(
                    "{name} is {} by {}, not {wide} by {high}",
                    drawn.0, drawn.1
                ));
            }
            let scale = high as f32 / BODY[1];
            let middle = (
                ((OPENING[0] + OPENING[2]) / 2.0 * scale) as u32,
                ((OPENING[1] + OPENING[3]) / 2.0 * scale) as u32,
            );
            let metal = (
                (OPENING[0] / 2.0 * scale) as u32,
                ((OPENING[1] + OPENING[3]) / 2.0 * scale) as u32,
            );
            if alpha(&drawn, middle.0, middle.1) != 0 || alpha(&drawn, metal.0, metal.1) != 255 {
                return Err(format!(
                    "{name} is not clear in its opening and solid on its metal"
                ));
            }
        }
    }
    let lines = made(&format!("{PREFIX}{LINES}9"), false).ok_or("no scan lines")?;
    let alphas: Vec<u8> = (0..9).map(|y| alpha(&lines, 0, y)).collect();
    if alphas != [51, 0, 0, 51, 0, 0, 51, 0, 0] {
        return Err(format!("the scan lines' alphas are {alphas:?}"));
    }
    let tint = |recoloured| made(&format!("{PREFIX}{TINT}"), recoloured).map(|drawn| drawn.2);
    if tint(true) == tint(false) {
        return Err("both games have the same tint".into());
    }
    Ok("the body of both games at four heights, the scan lines and the tints".into())
}

/// The datapad's cache under a prepare and a release at once, and under
/// several threads that make and let go of the body together: a body made
/// ahead is the body drawn, one let go before it was made is not kept,
/// and each body made is as high as asked.
pub fn cache_probe() -> Result<String, String> {
    let name = |high: u32| format!("{PREFIX}{BODY_NAME}{high}");
    let kept = |cache: &Cache| {
        cache
            .0
            .lock()
            .map(|kept| (kept.prepared.is_some(), kept.render.is_some()))
            .unwrap_or((false, false))
    };
    let wait = |cache: &Cache, until: fn((bool, bool)) -> bool| {
        (0..500).any(|_| {
            let done = until(kept(cache));
            if !done {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            done
        })
    };

    let ahead = Cache::default();
    ahead.prepare(false, 720);
    if !wait(&ahead, |(prepared, _)| prepared) {
        return Err("a body made ahead for 720 pixels was never kept".into());
    }
    let drawn = ahead
        .made(&name(720), false)
        .ok_or("no body for 720 pixels")?;
    if drawn.1 != 720 || kept(&ahead).0 {
        return Err(format!(
            "the body made ahead is {} high, and kept after it was drawn: {}",
            drawn.1,
            kept(&ahead).0
        ));
    }

    let let_go = Cache::default();
    let_go.prepare(true, 900);
    let_go.release();
    std::thread::sleep(std::time::Duration::from_secs(2));
    if kept(&let_go) != (false, false) {
        return Err(format!(
            "a body let go before it was made is kept: {:?}",
            kept(&let_go)
        ));
    }

    let shared = Cache::default();
    let threads: Vec<_> = (0..4)
        .map(|at| {
            let cache = shared.clone();
            std::thread::spawn(move || {
                (0..3)
                    .map(|round| {
                        if (at + round) % 2 == 0 {
                            cache.release();
                        }
                        cache
                            .made(&format!("{PREFIX}{BODY_NAME}540"), at % 2 == 0)
                            .map(|drawn| drawn.1)
                    })
                    .collect::<Vec<_>>()
            })
        })
        .collect();
    let heights: Vec<Option<u32>> = threads
        .into_iter()
        .flat_map(|thread| thread.join().unwrap_or_else(|_| vec![None]))
        .collect();
    if heights.iter().any(|high| *high != Some(540)) {
        return Err(format!(
            "bodies made on four threads at once are {heights:?} high"
        ));
    }
    Ok("a body made ahead is drawn, one let go is not kept, and four threads at once each get a body 540 high".into())
}
