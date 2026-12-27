//! The Immersive conversation style ("Conversation Style" on the Interface
//! page): what is said and the player's replies, drawn over the world with
//! no black bars and no box.
//!
//! - The line said is a subtitle in the lower middle of the window, its
//!   speaker's name small above it in a colour of its own. A line of text
//!   has about 60 characters.
//! - The replies stand to the right of the middle, over the subtitle, so the
//!   speaker's face stays in view. The highlighted one is bright and has a
//!   bar at its left. The others are dimmer. A skill tag, such as
//!   `[Persuade]`, has a colour of its own.
//! - A list that does not fit whole scrolls, and a thin bar at its right
//!   shows which part of it is in view.
//! - They fade in one after another. The one the player takes stays a moment
//!   longer than the others (`Clock`).
//! - Barks near the player are drawn as the same subtitles, one over the
//!   other, over the HUD.
//! - Every letter has a thin dark edge, and a soft shadow lies behind the
//!   words, so they read in front of a bright sign.
//!
//! The sizes and the colours are design tokens (`dialog.immersive`,
//! `color.immersive`). The replies are placed as the original screen's are
//! (`dialog::Placed`), so the pointer, the keys and a pad work the same way.

use std::sync::Arc;

use asset_odyssey::font::Font;
use fmt_odyssey::gui::{Gui, Kind, Rect, align};

use super::dialog::{Placed, leave_row, scrolled};
use crate::draw::{DrawList, Quad, Sizing, Textures, rounded, sized};
use crate::paint::{NUMBER_FONT, Painter, font_at, rgba, wrap};
use crate::skin::Source;
use crate::tokens::UiTokens;
use crate::vm::{DialogView, ImmersiveView, SpokenView};

/// The height of the frame everything here is placed in, for a window of any
/// size: the tokens' lengths are pixels of a window this high.
const TALL: f32 = 1080.0;
/// Where the replies start, as a share of the frame's width, and the room
/// they leave at its right.
const REPLIES_LEFT: f32 = 0.6;
const REPLIES_RIGHT: f32 = 40.0;
/// The replies grow upward no farther than this from the frame's top.
const REPLIES_TOP: f32 = 170.0;
/// The room between the replies and the subtitle, between two replies and
/// between two barks.
const OVER_SUBTITLE: f32 = 36.0;
const ROW_GAP: i32 = 12;
const BARK_GAP: f32 = 22.0;
/// The room for a reply's number, in line heights.
const NUMBER: f32 = 1.1;
/// The bar at the left of the highlighted reply: its width and how far it
/// stands from the number.
const BAR: [f32; 2] = [5.0, 18.0];
/// The room the names of the other players keep at the replies' right.
const MARKS: f32 = 200.0;
/// The bar at the right of a list that does not fit whole, which shows the
/// part of it in view: its width and how far it stands from the list.
const SCROLL: [f32; 2] = [4.0, 16.0];
/// How far the dark edge round a letter reaches, and how dark it is.
const EDGE: f32 = 1.6;
const EDGE_ALPHA: f32 = 0.5;
/// How far the soft shadow reaches past the words, across and up and down,
/// and how many steps it fades in.
const SHADE_REACH: [f32; 2] = [110.0, 64.0];
const SHADE_STEPS: usize = 28;
/// Letters as common as in ordinary text, to know how wide a line of so many
/// characters is.
const SAMPLE: &[u8] = b"the player reads this line of ordinary words";

/// How long a new line takes to fade in, and the last one to fade out, how
/// long a reply takes to fade in, and how long after a reply the next one
/// starts (seconds).
const LINE_IN_S: f32 = 0.15;
const LINE_OUT_S: f32 = 0.2;
const REPLY_IN_S: f32 = 0.16;
const REPLY_AFTER_S: f32 = 0.05;
/// How long the replies not taken take to fade out, and how long the taken
/// one stays before it does.
const REPLY_OUT_S: f32 = 0.18;
const TAKEN_S: f32 = 0.45;

/// Follows a conversation from frame to frame and says how far its line and
/// its replies are faded in (`ImmersiveView`).
#[derive(Debug, Default)]
pub struct Clock {
    seen: Option<DialogView>,
    /// The line said last, how long it has been said and how long it has
    /// been over.
    line: Option<SpokenView>,
    line_s: f32,
    over_s: f32,
    replies_s: f32,
    /// The replies answered, the one taken and how long ago.
    answered: Option<(DialogView, Option<u8>, f32)>,
}

impl Clock {
    /// The conversation `now` as it shows `dt` seconds after the last step.
    /// `taken` is the reply a player took of those shown at that step.
    /// `line` is what is said, with an opacity of 0: this sets it.
    pub fn step(
        &mut self,
        now: Option<&DialogView>,
        line: Option<SpokenView>,
        taken: Option<u8>,
        dt: f32,
    ) -> ImmersiveView {
        let before = self.seen.take();
        let offered = |view: Option<&DialogView>| view.is_some_and(|view| !view.replies.is_empty());
        if line.is_some() {
            let same = self.line == line && self.over_s == 0.0;
            self.line_s = if same { self.line_s + dt } else { 0.0 };
            self.over_s = 0.0;
            self.line = line;
        } else {
            self.over_s += dt;
            self.line.take_if(|_| self.over_s >= LINE_OUT_S);
        }
        self.replies_s = if offered(before.as_ref()) {
            self.replies_s + dt
        } else {
            0.0
        };
        if offered(now) {
            self.answered = None;
        } else if let Some(before) = before.filter(|view| !view.replies.is_empty()) {
            self.answered = Some((before, taken, 0.0));
        } else if let Some((.., ago)) = &mut self.answered {
            *ago += dt;
        }
        self.answered
            .take_if(|(.., ago)| *ago >= TAKEN_S + REPLY_OUT_S);
        self.seen = now.cloned();
        let in_by = |s: f32, length: f32| (s / length).clamp(0.0, 1.0);
        ImmersiveView {
            line: self.line.clone().map(|line| SpokenView {
                opacity: in_by(self.line_s, LINE_IN_S) * (1.0 - in_by(self.over_s, LINE_OUT_S)),
                ..line
            }),
            replies: now.map_or_else(Vec::new, |view| {
                (0..=view.replies.len())
                    .map(|nth| in_by(self.replies_s - nth as f32 * REPLY_AFTER_S, REPLY_IN_S))
                    .collect()
            }),
            answered: self.answered.as_ref().map(|(view, taken, ago)| {
                let out = |after: f32| 1.0 - in_by(ago - after, REPLY_OUT_S);
                let opacity = |nth| match *taken == u8::try_from(nth).ok() {
                    true => out(TAKEN_S),
                    false => out(0.0),
                };
                // The row after the replies is the one that leaves.
                (
                    view.clone(),
                    (0..=view.replies.len()).map(opacity).collect(),
                )
            }),
        }
    }
}

/// The style's numbers and colours, from the design tokens.
struct Look {
    text: f32,
    name: f32,
    characters: f32,
    bottom: f32,
    bark: f32,
    bark_bottom: f32,
    shade: f32,
    words: [f32; 3],
    player: [f32; 3],
    speaker: [f32; 3],
    reply: [f32; 3],
    tag: [f32; 3],
}

/// The words' font at one size: the size beside the font's own, and how wide
/// a character is on average.
struct Face {
    font: Arc<Font>,
    size: f32,
    pitch: f32,
    character: f32,
}

impl Look {
    fn of(tokens: &UiTokens) -> Look {
        let number = |key: &str| tokens.number(&format!("dialog.immersive.{key}"), 0.0);
        let colour = |key: &str| {
            let named = tokens.colours.get(&format!("color.immersive.{key}"));
            named.copied().unwrap_or([1.0; 3])
        };
        Look {
            text: number("text"),
            name: number("name"),
            characters: number("line-length"),
            bottom: number("bottom"),
            bark: number("bark"),
            bark_bottom: number("bark-bottom"),
            shade: number("shade"),
            words: colour("words"),
            player: colour("player"),
            speaker: colour("speaker"),
            reply: colour("reply"),
            tag: colour("tag"),
        }
    }

    /// The words' font at `by` times their size and the player's text scale.
    fn face(&self, textures: &mut dyn Textures, by: f32) -> Option<Face> {
        let (_, own) = textures.font(Source::Campaign, NUMBER_FONT)?;
        let size = self.text * by * textures.sizing().scale / own.line_height().max(1.0);
        let (_, font) = font_at(textures, Source::Campaign, NUMBER_FONT, size)?;
        Some(Face {
            size,
            pitch: font.line_height(),
            character: font.measure(SAMPLE) / SAMPLE.len() as f32,
            font,
        })
    }
}

/// The frame for a window of `window` pixels, and `sizing` with its text on
/// the display's physical pixels, `factor` to each of the window's.
fn framed(sizing: Sizing, window: (f32, f32), factor: f32) -> (Sizing, (f32, f32)) {
    let sizing = Sizing {
        pixel: TALL / (window.1 * factor).max(1.0),
        ..sizing
    };
    (sizing, (TALL * window.0 / window.1.max(1.0), TALL))
}

/// A reply's number, its words and how many of the words' bytes are its
/// skill tag, with the space after it.
fn parts(reply: &[u8]) -> (&[u8], &[u8], usize) {
    let digits = reply
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    let (number, words) = match reply[digits..].strip_prefix(b". ") {
        Some(words) if digits > 0 => (&reply[..digits], words),
        _ => (&reply[..0], reply),
    };
    let tag = match crate::vm::parse_reply_tag(&fmt_odyssey::code_page(words)).0 {
        Some(_) => words.iter().position(|&byte| byte == b']').map_or(0, |at| {
            let space = words.get(at + 1) == Some(&b' ');
            at + 1 + usize::from(space)
        }),
        None => 0,
    };
    (number, words, tag)
}

/// The room for the names of the other players at the replies' right.
fn marks_room(view: &DialogView) -> f32 {
    view.marks.as_ref().map_or(0.0, |_| MARKS)
}

/// The replies of `view` placed in a window of `window` pixels over a
/// subtitle of its line, in rows the pointer finds (`Placed::row_at`).
pub fn place(
    textures: &mut dyn Textures,
    view: &DialogView,
    window: (f32, f32),
    factor: f32,
) -> Option<Placed> {
    let (sizing, (wide, tall)) = framed(textures.sizing(), window, factor);
    sized(textures, sizing, |textures| {
        let look = Look::of(textures.tokens());
        let face = look.face(textures, 1.0)?;
        let left = (wide * REPLIES_LEFT + NUMBER * face.pitch).round();
        let width = (wide - REPLIES_RIGHT - marks_room(view) - left)
            .min(look.characters * face.character)
            .max(1.0);
        let answering = !view.replies.is_empty();
        let leave = leave_row(view).filter(|_| answering);
        let heights: Vec<i32> = (view.replies.iter().map(|reply| parts(reply).1))
            .chain(leave.as_deref())
            .map(|words| {
                let lines = wrap(&face.font, words, width).len().max(1);
                (lines as f32 * face.pitch).ceil() as i32 + ROW_GAP
            })
            .collect();
        let lines = wrap(&face.font, &view.said, look.characters * face.character).len();
        let subtitle = (lines as f32 + look.name) * face.pitch;
        let bottom = (tall - look.bottom - subtitle - OVER_SUBTITLE).round();
        let room = (bottom - REPLIES_TOP).max(face.pitch) as i32;
        let (max_scroll, first, visible) = scrolled(&heights, view.scroll, (room, ROW_GAP));
        let end = (first + visible).min(heights.len());
        let shown: i32 = heights[first..end].iter().sum();
        let mut at = bottom - shown as f32;
        let mut rows: Vec<[f32; 2]> = heights[first..end]
            .iter()
            .map(|&height| {
                let top = at;
                at += height as f32;
                [top, at]
            })
            .collect();
        let leave = (leave.filter(|_| end == heights.len())).and_then(|_| rows.pop());
        Some(Placed {
            gui: Gui {
                tag: "SUBTITLE".to_string(),
                extent: Rect {
                    left: 0,
                    top: 0,
                    width: wide.round() as i32,
                    height: tall as i32,
                },
                border: None,
                color: None,
                alpha: None,
                controls: Vec::new(),
                unread: Vec::new(),
            },
            bars: [[0.0, 0.0, wide, 0.0], [0.0, tall, wide, 0.0]],
            rows,
            across: [left - NUMBER * face.pitch, left + width],
            leave,
            first,
            visible,
            max_scroll,
            letterbox: 0.0,
            heights,
            room,
            padding: ROW_GAP,
        })
    })
}

/// What the style draws with: the painter, what it paints on, the shadows
/// behind all the words, and the frame's size.
struct Pen<'a, 'p> {
    painter: &'a mut Painter<'p>,
    out: &'a mut DrawList,
    shades: Vec<Quad>,
    look: Look,
    frame: (f32, f32),
}

impl Pen<'_, '_> {
    /// A soft shadow behind `rect`, darkest in it and gone `SHADE_REACH`
    /// from it. It is made of sheets of one darkness, each larger than the
    /// last, spaced so that it fades in and out without an edge.
    fn shade(&mut self, rect: [f32; 4], opacity: f32) {
        let whole = self.look.shade * opacity;
        let each = 1.0 - (1.0 - whole.clamp(0.0, 1.0)).powf(1.0 / SHADE_STEPS as f32);
        let [x, y, w, h] = rect;
        for step in 0..SHADE_STEPS {
            // Hermite's ease turned round: where it reaches this sheet's part.
            let part = (step as f32 + 0.5) / SHADE_STEPS as f32;
            let out = 0.5 - ((1.0 - 2.0 * part).asin() / 3.0).sin();
            let [across, down] = SHADE_REACH.map(|reach| reach * out);
            let grown = [x - across, y - down, w + 2.0 * across, h + 2.0 * down];
            let quads = rounded(grown, down.max(1.0), 4.0, rgba([0.0; 3], each));
            self.shades.extend(quads);
        }
    }

    /// One line of words with its top at `rect`'s, each letter with a dark
    /// edge.
    fn ink(&mut self, face: &Face, words: &[u8], rect: [f32; 4], look: (i32, [f32; 3], f32)) {
        let (alignment, colour, opacity) = look;
        let [x, y, w, h] = rect;
        let font = (NUMBER_FONT, face.size);
        let edge = rgba([0.0; 3], EDGE_ALPHA * opacity);
        // The edge goes round the words by way of a list of its own, so a
        // control's mark holds the words once.
        let mut around = DrawList::default();
        for [dx, dy] in [[-EDGE, -EDGE], [EDGE, -EDGE], [EDGE, EDGE], [-EDGE, EDGE]] {
            let rect = [x + dx, y + dy, w, h];
            (self.painter).text_sized(font, words, rect, alignment, edge, &mut around);
        }
        self.out.quads.append(&mut around.quads);
        let colour = rgba(colour, opacity);
        (self.painter).text_sized(font, words, rect, alignment, colour, self.out);
    }

    /// `said` as a subtitle that ends `bottom` down the frame, its speaker's
    /// name over it. Returns its top.
    fn subtitle(&mut self, said: &SpokenView, bottom: f32) -> f32 {
        let textures = &mut *self.painter.textures;
        let faces = (self.look.face(textures, 1.0)).zip(self.look.face(textures, self.look.name));
        let Some((words, name)) = faces.filter(|_| !said.words.is_empty()) else {
            return bottom;
        };
        let width = self.look.characters * words.character;
        let lines = wrap(&words.font, &said.words, width);
        let widest = (lines.iter().map(|line| words.font.measure(line)))
            .fold(name.font.measure(&said.speaker), f32::max);
        let named = if said.speaker.is_empty() {
            0.0
        } else {
            name.pitch
        };
        let top = bottom - lines.len() as f32 * words.pitch - named;
        let left = (self.frame.0 - widest) / 2.0;
        self.shade([left, top, widest, bottom - top], said.opacity);
        let whole = [0.0, top, self.frame.0, bottom - top];
        let outer = self.painter.own("SUBTITLE", Kind::Label, whole, self.out);
        let colour = match said.player {
            true => self.look.player,
            false => self.look.speaker,
        };
        let centred = align::CENTRE | align::TOP;
        let row = |at: f32, face: &Face| [0.0, at, whole[2], face.pitch];
        let look = (centred, colour, said.opacity);
        self.ink(&name, &said.speaker, row(top, &name), look);
        for (nth, line) in lines.iter().enumerate() {
            let at = top + named + nth as f32 * words.pitch;
            let look = (centred, self.look.words, said.opacity);
            self.ink(&words, line, row(at, &words), look);
        }
        self.painter.close_own(outer);
        top
    }

    /// The replies of `view` where `placed` has them, each at its opacity.
    fn replies(&mut self, view: &DialogView, placed: &Placed, opacity: &[f32]) {
        let Some(face) = self.look.face(&mut *self.painter.textures, 1.0) else {
            return;
        };
        let opacity = |nth: usize| opacity.get(nth).copied().unwrap_or(0.0);
        let [left, right] = placed.across;
        let words_left = left + NUMBER * face.pitch;
        let spans: Vec<[f32; 2]> = placed.rows.iter().copied().chain(placed.leave).collect();
        let (Some([top, _]), Some([_, bottom])) = (spans.first(), spans.last()) else {
            return;
        };
        let darkest = (0..=view.replies.len()).map(opacity).fold(0.0, f32::max);
        let (top, tall) = (*top, bottom - top);
        self.shade([left, top, right - left, tall], darkest);
        if placed.max_scroll > 0 {
            let part = |rows: usize| tall * rows as f32 / placed.heights.len() as f32;
            let x = right + marks_room(view) + SCROLL[1];
            let bar = [x, top + part(placed.first), SCROLL[0], part(placed.visible)];
            let colour = rgba(self.look.reply, 0.7 * darkest);
            self.out.quads.push(Quad::solid(bar, colour));
        }
        let leave = leave_row(view).unwrap_or_else(Vec::new);
        for (row, [top, bottom]) in spans.into_iter().enumerate() {
            let nth = placed.first + row;
            let (number, words, tag) = match view.replies.get(nth) {
                Some(reply) => parts(reply),
                None => (&leave[..0], &leave[..], 0),
            };
            let lit = nth == usize::from(view.focus);
            let faded = match view.replies.get(nth) {
                Some(_) => view.host_only.get(nth) == Some(&true),
                None => view.leave == Some(false),
            };
            let opacity = opacity(nth) * if faded { 0.45 } else { 1.0 };
            let height = bottom - top - ROW_GAP as f32;
            let rect = [left, top, right - left, height];
            let tag_name = format!("REPLY_{nth}");
            let outer = (self.painter).own(&tag_name, Kind::Label, rect, self.out);
            let (colour, tagged) = match lit {
                true => (self.look.words, self.look.tag),
                false => (self.look.reply, self.look.tag.map(|part| part * 0.8)),
            };
            if lit {
                let bar = [left - BAR[1], top, BAR[0], height];
                let colour = rgba(self.look.tag, opacity);
                self.out.quads.push(Quad::solid(bar, colour));
            }
            let line = |at: f32, x: f32| [x, at, right - x + face.pitch, face.pitch];
            let flat = align::LEFT | align::TOP;
            self.ink(&face, number, line(top, left), (flat, colour, opacity));
            let mut tag = tag;
            for (nth, words) in wrap(&face.font, words, right - words_left)
                .iter()
                .enumerate()
            {
                let at = top + nth as f32 * face.pitch;
                let (skill, rest) = words.split_at(tag.min(words.len()));
                // The space a wrapped line loses is not in the next one.
                tag = tag.saturating_sub(words.len() + 1);
                let ink = (flat, tagged, opacity);
                self.ink(&face, skill, line(at, words_left), ink);
                let after = words_left + face.font.measure(skill);
                self.ink(&face, rest, line(at, after), (flat, colour, opacity));
            }
            let names = (view.marks.iter().flatten()).find(|(of, _)| usize::from(*of) == nth);
            if let Some((_, names)) = names {
                let beside = [right, top, MARKS, face.pitch];
                let look = (align::RIGHT | align::TOP, self.look.player, opacity);
                self.ink(&face, names, beside, look);
            }
            self.painter.close_own(outer);
        }
    }
}

/// Draws with `run` in the frame of a window of `window` pixels.
fn drawn(
    painter: &mut Painter,
    window: (f32, f32),
    factor: f32,
    run: impl FnOnce(&mut Pen),
) -> DrawList {
    let before = painter.textures.sizing();
    let (sizing, frame) = framed(before, window, factor);
    let mut out = DrawList {
        size: frame,
        fill: true,
        ..DrawList::default()
    };
    painter.textures.set_sizing(sizing);
    painter.source = Source::Campaign;
    let look = Look::of(painter.textures.tokens());
    let mut pen = Pen {
        painter: &mut *painter,
        out: &mut out,
        shades: Vec::new(),
        look,
        frame,
    };
    run(&mut pen);
    // One line's shadow must not darken the words of another.
    let shades = pen.shades;
    out.quads.splice(..0, shades);
    painter.textures.set_sizing(before);
    out
}

/// The conversation `view` as `immersive` shows it: the replies answered as
/// they fade out, the replies offered where `placed` has them, and the line.
pub fn conversation(
    painter: &mut Painter,
    (view, immersive): (Option<&DialogView>, &ImmersiveView),
    placed: Option<&Placed>,
    window: (f32, f32),
    factor: f32,
) -> DrawList {
    let gone = immersive.answered.as_ref().and_then(|(view, opacity)| {
        let placed = place(&mut *painter.textures, view, window, factor)?;
        Some((view, placed, opacity))
    });
    drawn(painter, window, factor, |pen| {
        if let Some((view, placed, opacity)) = &gone {
            pen.replies(view, placed, opacity);
        }
        if let Some((view, placed)) = view.zip(placed) {
            pen.replies(view, placed, &immersive.replies);
        }
        if let Some(line) = &immersive.line {
            pen.subtitle(line, pen.frame.1 - pen.look.bottom);
        }
    })
}

/// The barks near the player, the newest at the bottom.
pub fn barks(
    painter: &mut Painter,
    barks: &[SpokenView],
    window: (f32, f32),
    factor: f32,
) -> DrawList {
    drawn(painter, window, factor, |pen| {
        // Barks are said during play, so they cover less of it.
        pen.look.text *= pen.look.bark;
        let mut bottom = pen.frame.1 - pen.look.bark_bottom;
        for bark in barks.iter().rev() {
            bottom = pen.subtitle(bark, bottom) - BARK_GAP;
        }
    })
}
