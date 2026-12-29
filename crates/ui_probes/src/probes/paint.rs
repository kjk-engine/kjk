//! Borders, text, lists and states painted as KOTOR draws them.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use asset_odyssey::font::Font;
use fmt_odyssey::gui::{Border, Control, Gui, Kind, Rect, Text};
use fmt_odyssey::txi::Txi;

use super::formats::GRID;
use super::{Check, check, expect, near};
use crate::draw::{DrawList, Sizing, TextureId, Textures};
use crate::paint::{ControlState, Look, Painter, Palette, rows_that_fit};
use crate::skin::Source;

/// Every name resolves except those starting `missing`; the font `grid`
/// is the 2 × 2 test font. The layouts named in `mods` are a mod's.
pub(super) struct Fake {
    pub(super) names: BTreeMap<String, TextureId>,
    pub(super) font: Arc<Font>,
    pub(super) layouts: BTreeMap<&'static str, Gui>,
    pub(super) mods: BTreeSet<&'static str>,
    /// The text size of each sizing set (`Textures::set_sizing`), in order.
    /// The first is the one the stack's step set. The fake draws every text
    /// at its own size whatever it is told.
    pub(super) text_scales: Vec<f32>,
    /// The font letter of the sizing last set.
    pub(super) font_suffix: Option<char>,
    /// The player's text scale of the sizing last set (`Sizing::scale`).
    pub(super) text_scale: f32,
    /// The text size and the physical pixel `Textures::sizing` answers. The
    /// text size is 1 unless a probe sets it, because the sizings set are
    /// recorded in `text_scales` and their text sizes are not kept. The
    /// pixel is the one of the sizing last set, which the painter draws
    /// borders with, or what a probe sets.
    pub(super) scales: (f32, f32),
    /// The words of each strref a probe gives (`Textures::text`); every
    /// other strref has none.
    pub(super) texts: BTreeMap<u32, Vec<u8>>,
    /// More font names that the test font answers for, which a probe adds
    /// (the console's own font).
    pub(super) fonts: BTreeSet<&'static str>,
    /// Whether the skin's art is recoloured, as it is over a K1 campaign
    /// (`Textures::recoloured`). It is not unless a probe sets it.
    pub(super) recoloured_skin: bool,
    /// Every texture asked for, with the source it was read from, in order.
    pub(super) asked: Vec<(Source, String)>,
    /// More texture names the art lacks, which a probe adds (beside every
    /// name starting "missing").
    pub(super) missing: BTreeSet<&'static str>,
}

impl Fake {
    pub(super) fn new() -> Fake {
        let font = Font::from_txi("grid", &Txi::parse(GRID.as_bytes()), 32, 32)
            .expect("the test font reads");
        Fake {
            names: BTreeMap::new(),
            font: Arc::new(font),
            layouts: BTreeMap::new(),
            mods: BTreeSet::new(),
            text_scales: Vec::new(),
            font_suffix: None,
            text_scale: 1.0,
            scales: (1.0, 1.0),
            texts: BTreeMap::new(),
            fonts: BTreeSet::new(),
            recoloured_skin: false,
            asked: Vec::new(),
            missing: BTreeSet::new(),
        }
    }

    /// The name texture `id` was asked for by, if any.
    pub(super) fn named(&self, id: TextureId) -> Option<String> {
        self.names
            .iter()
            .find_map(|(name, of)| (*of == id).then(|| name.clone()))
    }
}

impl Textures for Fake {
    fn texture(&mut self, source: Source, name: &str) -> Option<TextureId> {
        self.asked.push((source, name.to_string()));
        if name.starts_with("missing") || self.missing.contains(name) {
            return None;
        }
        let next = TextureId(self.names.len() as u32 + 1);
        Some(*self.names.entry(name.to_string()).or_insert(next))
    }

    fn size(&self, _: TextureId) -> (u32, u32) {
        (16, 16)
    }

    fn additive(&self, _: TextureId) -> bool {
        false
    }

    fn font(&mut self, _: Source, name: &str) -> Option<(TextureId, Arc<Font>)> {
        // The floating words' own font too (`kjk_game::screens::floaty`).
        (matches!(name, "grid" | "fnt_d16x16") || self.fonts.contains(name))
            .then(|| (TextureId(99), self.font.clone()))
    }

    fn text(&self, _: Source, strref: u32) -> Option<Vec<u8>> {
        self.texts.get(&strref).cloned()
    }

    fn sizing(&self) -> Sizing {
        Sizing {
            text: self.scales.0,
            pixel: self.scales.1,
            suffix: self.font_suffix,
            scale: self.text_scale,
        }
    }

    fn set_sizing(&mut self, sizing: Sizing) {
        self.text_scales.push(sizing.text);
        self.scales.1 = sizing.pixel;
        self.font_suffix = sizing.suffix;
        self.text_scale = sizing.scale;
    }

    fn recoloured(&self, source: Source) -> bool {
        self.recoloured_skin && source == Source::Skin
    }
}

impl crate::assets::Assets for Fake {
    fn layout(&mut self, name: &str) -> Result<(Gui, Source), String> {
        self.layouts
            .get(name)
            .cloned()
            .map(|gui| (gui, Source::Skin))
            .ok_or(format!("{name}: none"))
    }

    fn layout_in(&mut self, name: &str, _: Source) -> Result<Gui, String> {
        self.layout(name).map(|(gui, _)| gui)
    }

    fn layout_is_mod(&self, name: &str, _: Source) -> bool {
        self.mods.contains(name)
    }
}

fn frame(corner: &str) -> Border {
    Border {
        corner: corner.into(),
        edge: "e".into(),
        fill: "f".into(),
        dimension: 4,
        color: Some([1.0; 3]),
        ..Border::default()
    }
}

pub(super) fn button(tag: &str, rect: [i32; 4], words: &[u8]) -> Control {
    Control {
        kind: Kind::Button,
        tag: tag.into(),
        extent: Rect {
            left: rect[0],
            top: rect[1],
            width: rect[2],
            height: rect[3],
        },
        text: Some(Text {
            font: "grid".into(),
            text: words.to_vec(),
            alignment: 9,
            color: Some([0.0, 0.5, 1.0]),
            ..Text::default()
        }),
        ..Control::default()
    }
}

fn inside(rect: [f32; 4], within: [f32; 4]) -> bool {
    rect[0] >= within[0] - 1e-3
        && rect[1] >= within[1] - 1e-3
        && rect[0] + rect[2] <= within[0] + within[2] + 1e-3
        && rect[1] + rect[3] <= within[1] + within[3] + 1e-3
}

/// A toggle with no words is a picture over its whole box, as KOTOR 2 draws
/// the HUD's weapon swap, solo and stealth buttons (issue 293). One with
/// words is a check box, its mark half the box tall at its left.
pub(super) fn toggle_pictures() -> Vec<Check> {
    let mut fake = Fake::new();
    let mut painter = Painter::new(&mut fake, Palette::k1());
    let picture = |words: &[u8]| Control {
        kind: Kind::CheckBox,
        border: Some(Border {
            fill: "i_swtchwpn1_p".into(),
            ..Border::default()
        }),
        ..button("BTN_SWAPWEAPONS", [0, 0, 36, 36], words)
    };
    let mut drawn = |control: Control| {
        let mut out = DrawList::default();
        painter.control(&control, &ControlState::default(), &mut out);
        out.quads.first().map(|quad| quad.rect)
    };
    let (wordless, worded) = (drawn(picture(b"")), drawn(picture(b"Subtitles")));
    vec![check("toggle_pictures", {
        expect(
            &format!("a toggle without words fills its box: {wordless:?}"),
            wordless == Some([0.0, 0.0, 36.0, 36.0]),
        )
        .and_then(|()| {
            expect(
                &format!("a toggle with words has a mark half as tall: {worded:?}"),
                worded.is_some_and(|rect| rect[3] == 18.0),
            )
        })
        .map(|()| "a wordless toggle's picture fills it, a worded one's is a mark".into())
    })]
}

/// The target menu's columns in the Classic mode (R22). Over a recoloured
/// skin, a column that asks for the campaign's own art reads its frame and
/// its highlight from the campaign, in the art's own colours. A plain
/// column reads them from the skin. A faded column is drawn at half
/// opacity and not in grey.
pub(super) fn target_column_frames() -> Vec<Check> {
    let mut fake = Fake::new();
    fake.recoloured_skin = true;
    let column = Control {
        border: Some(Border {
            fill: "lbl_miscroll_f".into(),
            color: Some([0.2, 0.8, 0.6]),
            ..Border::default()
        }),
        hilight: Some(Border {
            fill: "lbl_miscroll_hi".into(),
            color: Some([0.2, 0.8, 0.6]),
            ..Border::default()
        }),
        ..button("BTN_TARGET0", [0, 0, 35, 59], b"")
    };
    let mut drawn = |look: Look, focused: bool| {
        fake.asked.clear();
        let mut painter = Painter::new(&mut fake, Palette::k1());
        painter.source = Source::Skin;
        let mut out = DrawList::default();
        let state = ControlState {
            look,
            focused,
            ..ControlState::default()
        };
        painter.control(&column, &state, &mut out);
        let first = out.quads.first().map(|quad| (quad.color, quad.grey));
        (fake.asked.first().cloned(), first)
    };
    let own = Look {
        own_art: true,
        ..Look::default()
    };
    let faded = Look { faded: true, ..own };
    let campaign = |name: &str| Some((Source::Campaign, name.to_string()));
    let cases = [
        (
            "a plain frame",
            drawn(Look::default(), false),
            Some((Source::Skin, "lbl_miscroll_f".to_string())),
            None,
        ),
        (
            "K1's frame",
            drawn(own, false),
            campaign("lbl_miscroll_f"),
            Some(([1.0; 4], false)),
        ),
        (
            "K1's highlight",
            drawn(own, true),
            campaign("lbl_miscroll_hi"),
            Some(([1.0; 4], false)),
        ),
        (
            "an empty column",
            drawn(faded, false),
            campaign("lbl_miscroll_f"),
            Some(([1.0, 1.0, 1.0, 0.5], false)),
        ),
    ];
    let wrong: Vec<String> = (cases.iter())
        .filter(|(_, (asked, first), wanted, look)| {
            asked != wanted || look.is_some_and(|look| *first != Some(look))
        })
        .map(|(what, got, _, _)| format!("{what}: {got:?}"))
        .collect();
    vec![check("target_column_frames", {
        expect(&format!("{wrong:?}"), wrong.is_empty())
            .map(|()| "K1's own frames, and half opacity for an empty column".into())
    })]
}

pub(super) fn all() -> Vec<Check> {
    let mut fake = Fake::new();
    let mut painter = Painter::new(&mut fake, Palette::k1());
    let mut nine = DrawList::default();
    painter.border(&frame("c"), [0.0, 0.0, 100.0, 50.0], [1.0; 4], &mut nine);
    let mut aligned = Vec::new();
    for (alignment, x, y) in [
        (9, 0.0, 0.0),
        (17, 0.0, 11.0),
        (18, 42.0, 11.0),
        (20, 83.0, 11.0),
        (10, 42.0, 0.0),
        (34, 42.0, 22.0),
    ] {
        let mut out = DrawList::default();
        painter.text(
            "grid",
            &[0],
            [0.0, 0.0, 100.0, 40.0],
            alignment,
            [1.0; 4],
            &mut out,
        );
        aligned.push((alignment, x, y, out.quads.first().map(|quad| quad.rect)));
    }
    let mut long = DrawList::default();
    painter.text(
        "grid",
        &[0; 30],
        [0.0, 0.0, 100.0, 40.0],
        9,
        [1.0; 4],
        &mut long,
    );
    let mut missing = DrawList::default();
    painter.border(
        &frame("missing_c"),
        [0.0, 0.0, 100.0, 50.0],
        [1.0; 4],
        &mut missing,
    );
    let refusals = painter.refusals.clone();
    let mut focused = DrawList::default();
    let state = ControlState {
        focused: true,
        ..ControlState::default()
    };
    painter.control(
        &button("BTN_A", [0, 0, 100, 40], &[0]),
        &state,
        &mut focused,
    );
    let popup = Gui {
        tag: "POPUP".into(),
        extent: Rect {
            left: 100,
            top: 50,
            width: 300,
            height: 200,
        },
        border: None,
        color: None,
        alpha: None,
        controls: vec![Control {
            border: Some(frame("c")),
            ..button("BTN_OK", [10, 10, 50, 20], b"")
        }],
        unread: Vec::new(),
    };
    let mut placed = DrawList::default();
    painter.layout(&popup, &|_| ControlState::default(), &mut placed);
    let backed = Gui {
        border: Some(frame("c")),
        ..popup.clone()
    };
    let mut backdrop = DrawList::default();
    painter.layout(&backed, &|_| ControlState::default(), &mut backdrop);
    let mut fitted = button("LB_MESSAGE", [0, 0, 100, 200], b"");
    fitted.kind = Kind::ListBox;
    fitted.proto = Some(Box::new(Control {
        kind: Kind::Label,
        ..button("PROTOITEM", [0, 0, 100, 18], b"")
    }));
    let essay = ControlState {
        list: Some(crate::paint::ListView {
            rows: vec![crate::paint::Row {
                text: vec![0; 15],
                ..crate::paint::Row::default()
            }],
            fit: true,
            ..crate::paint::ListView::default()
        }),
        ..ControlState::default()
    };
    let mut wrapped = DrawList::default();
    painter.control(&fitted, &essay, &mut wrapped);
    let lowest = wrapped
        .quads
        .iter()
        .map(|quad| quad.rect[1])
        .fold(0.0f32, f32::max);
    // The fake's thumb is square: a tall slider's is as wide as it.
    let thumbs: Vec<Option<[f32; 4]>> = [([0, 0, 200, 20], 0.5), ([0, 0, 64, 256], 0.75)]
        .into_iter()
        .map(|(rect, value)| {
            let slider = Control {
                kind: Kind::Slider,
                thumb: Some(fmt_odyssey::gui::Image {
                    image: "thumb".into(),
                    ..fmt_odyssey::gui::Image::default()
                }),
                ..button("SLD", rect, b"")
            };
            let state = ControlState {
                value: Some(value),
                ..ControlState::default()
            };
            let mut out = DrawList::default();
            painter.control(&slider, &state, &mut out);
            out.quads
                .iter()
                .find(|quad| quad.texture != TextureId(99))
                .map(|quad| quad.rect)
        })
        .collect();
    let mut list = button("LB_ITEMS", [0, 0, 200, 294], b"");
    list.kind = Kind::ListBox;
    list.padding = 5;
    list.proto = Some(Box::new(button("PROTOITEM", [0, 0, 200, 50], b"")));
    let mut inset_list = button("LB_INSET", [0, 20, 200, 360], b"");
    inset_list.kind = Kind::ListBox;
    inset_list.proto = Some(Box::new(button("PROTOITEM", [0, 40, 200, 24], b"")));
    vec![
        check("border_nine_slice", {
            let quads = &nine.quads;
            expect(
                &format!("nine quads, not {}", quads.len()),
                quads.len() == 9,
            )
            .and_then(|()| expect("the fill inside", quads[0].rect == [4.0, 4.0, 92.0, 42.0]))
            .and_then(|()| {
                expect(
                    "the left edge turned to face out",
                    quads[1].rect == [0.0, 4.0, 4.0, 42.0] && quads[1].turns == 3,
                )
            })
            .and_then(|()| {
                expect(
                    "the bottom edge mirrored",
                    quads[4].rect == [4.0, 46.0, 92.0, 4.0] && quads[4].uv == [0.0, 1.0, 1.0, 0.0],
                )
            })
            .and_then(|()| {
                expect(
                    "the bottom-right corner mirrored both ways",
                    quads[8].rect == [96.0, 46.0, 4.0, 4.0] && quads[8].uv == [1.0, 1.0, 0.0, 0.0],
                )
            })
            .map(|()| "fill, edges, corners".into())
        }),
        check("text_alignment", {
            aligned
                .iter()
                .try_for_each(|(alignment, x, y, rect)| match rect {
                    Some(rect) if near(rect[0], *x) && near(rect[1], *y) => Ok(()),
                    other => Err(format!("{alignment}: expected ({x}, {y}), drew {other:?}")),
                })
                .map(|()| "9, 17, 18, 20, 10, 34".into())
        }),
        check("text_clips", {
            let within = [0.0, 0.0, 100.0, 40.0];
            expect(
                &format!("ten glyphs on two lines, not {}", long.quads.len()),
                long.quads.len() == 10,
            )
            .and_then(|()| {
                expect(
                    "every glyph inside the box",
                    long.quads.iter().all(|quad| inside(quad.rect, within)),
                )
            })
            .map(|()| "wrapped, then cut at the box".into())
        }),
        check("unknown_texture_refused", {
            expect(
                &format!("one refusal: {refusals:?}"),
                refusals.iter().any(|why| why == "texture missing_c"),
            )
            .and_then(|()| expect("the fill still drawn", missing.quads.len() == 5))
            .map(|()| "refused, the rest drawn".into())
        }),
        check("focus_turns_yellow", {
            let glyph = focused
                .quads
                .iter()
                .find(|quad| quad.texture == TextureId(99));
            match glyph {
                Some(quad) if quad.color[..3] == Palette::k1().hilight => {
                    Ok("hilight colour".into())
                }
                other => Err(format!("{other:?}")),
            }
        }),
        check("layout_root_relative", {
            let fill = placed.quads.first().map(|quad| quad.rect);
            expect(
                &format!("the frame 640 × 480, not {:?}", placed.size),
                placed.size == (640.0, 480.0),
            )
            .and_then(|()| {
                expect(
                    &format!("the fill at 114, 64 (root 100, 50 + 10 + 4): {fill:?}"),
                    fill == Some([114.0, 64.0, 42.0, 12.0]),
                )
            })
            .map(|()| "children placed from the root".into())
        }),
        check("layout_root_border", {
            let first = backdrop.quads.first().map(|quad| quad.rect);
            expect(
                &format!("the root's fill first, inside its border: {first:?}"),
                first == Some([104.0, 54.0, 292.0, 192.0]),
            )
            .map(|()| "the root's own backdrop".into())
        }),
        check("list_fit_rows", {
            expect(
                &format!(
                    "fifteen glyphs, five a line, on three lines: {} quads, lowest at {lowest}",
                    wrapped.quads.len()
                ),
                wrapped.quads.len() == 15 && near(lowest, 36.0),
            )
            .map(|()| "a row as tall as its text".into())
        }),
        check("slider_thumbs", {
            expect(
                &format!("wide: 20 square, halfway along 180: {:?}", thumbs[0]),
                thumbs[0] == Some([90.0, 0.0, 20.0, 20.0]),
            )
            .and_then(|()| {
                expect(
                    &format!("tall: 64 square, a quarter down 192: {:?}", thumbs[1]),
                    thumbs[1] == Some([0.0, 48.0, 64.0, 64.0]),
                )
            })
            .map(|()| "along the slider's long side".into())
        }),
        check("list_rows_fit", {
            let rows = rows_that_fit(&list, None);
            let inset_rows = rows_that_fit(&inset_list, None);
            expect(&format!("5 rows of 50 + 5 in 294, not {rows}"), rows == 5)
                .and_then(|()| {
                    expect(
                        &format!("13 rows of 24 in 360 with 20px inset, not {inset_rows}"),
                        inset_rows == 13,
                    )
                })
                .map(|()| "5; inset 13".into())
        }),
    ]
}

/// A save row's two lines, its name and when it was made, both show in a
/// row whose frame leaves room inside it for one line only
/// (`Look::over_frame`), as KOTOR 2's save rows show them. Without that
/// look, the second line is dropped.
pub(super) fn row_over_frame() -> Vec<Check> {
    let mut fake = Fake::new();
    // Letters 8 wide and 16 high, on lines 18 apart. A row 40 high with a
    // frame 10 deep has 20 inside it, room for one line.
    fake.font = Arc::new(Font {
        texture: "grid".into(),
        glyphs: vec![
            asset_odyssey::font::Glyph {
                uv: [0.0, 0.0, 1.0, 1.0],
                width: 8.0,
                height: 16.0,
            };
            256
        ],
        height: 16.0,
        spacing_r: 1.0,
        spacing_b: 2.0,
    });
    let mut painter = Painter::new(&mut fake, Palette::k1());
    let mut list = button("LB_GAMES", [0, 0, 200, 100], b"");
    list.kind = Kind::ListBox;
    list.proto = Some(Box::new(Control {
        border: Some(Border {
            dimension: 10,
            ..frame("c")
        }),
        ..button("PROTOITEM", [0, 0, 200, 40], b"")
    }));
    // The letters drawn in the row, and how many lines they stand on.
    let mut drawn = |over_frame: bool| {
        let state = ControlState {
            list: Some(crate::paint::ListView {
                rows: vec![crate::paint::Row {
                    text: b"aaaa\nbbbbbbbb".to_vec(),
                    look: crate::paint::Look {
                        over_frame,
                        ..crate::paint::Look::default()
                    },
                    ..crate::paint::Row::default()
                }],
                ..crate::paint::ListView::default()
            }),
            ..ControlState::default()
        };
        let mut out = DrawList::default();
        painter.control(&list, &state, &mut out);
        let letters: Vec<f32> = (out.quads.iter())
            .filter(|quad| quad.texture == TextureId(99))
            .map(|quad| quad.rect[1])
            .collect();
        let mut lines = letters.clone();
        lines.dedup();
        (letters.len(), lines.len())
    };
    let (plain, over) = (drawn(false), drawn(true));
    vec![check(
        "row_over_frame",
        expect(
            &format!("letters and lines {plain:?} inside the frame, {over:?} over it"),
            plain == (4, 1) && over == (12, 2),
        )
        .map(|()| "both lines over the frame, the first alone inside it".into()),
    )]
}

/// A read list that shows whole lines only (`ListView::whole_lines`), such
/// as the graphics menu's description, cuts no line through at its foot,
/// where the same list without it does.
pub(super) fn whole_lines() -> Vec<Check> {
    let mut fake = Fake::new();
    // Letters 8 wide and 16 high, on lines 18 apart, so that a list 50
    // high cuts its third line through.
    fake.font = Arc::new(Font {
        texture: "grid".into(),
        glyphs: vec![
            asset_odyssey::font::Glyph {
                uv: [0.0, 0.0, 1.0, 1.0],
                width: 8.0,
                height: 16.0,
            };
            256
        ],
        height: 16.0,
        spacing_r: 1.0,
        spacing_b: 2.0,
    });
    let mut painter = Painter::new(&mut fake, Palette::k1());
    let mut list = button("LB_DESC", [0, 0, 100, 50], b"");
    list.kind = Kind::ListBox;
    list.proto = Some(Box::new(Control {
        kind: Kind::Label,
        ..button("PROTOITEM", [0, 0, 100, 18], b"")
    }));
    // The glyphs that reach past the list's cut, and those cut through
    // by it.
    let mut cut = |whole_lines: bool| {
        let state = ControlState {
            list: Some(crate::paint::ListView {
                rows: vec![crate::paint::Row {
                    text: vec![b'a'; 2000],
                    ..crate::paint::Row::default()
                }],
                fit: true,
                whole_lines,
                ..crate::paint::ListView::default()
            }),
            ..ControlState::default()
        };
        let mut out = DrawList::default();
        painter.control(&list, &state, &mut out);
        out.quads
            .iter()
            .filter_map(|quad| {
                let clip = quad.clip?;
                let (top, bottom, end) =
                    (quad.rect[1], quad.rect[1] + quad.rect[3], clip[1] + clip[3]);
                (top < end - 0.01 && bottom > end + 0.01).then_some(top)
            })
            .count()
    };
    let (plain, whole) = (cut(false), cut(true));
    vec![check(
        "whole_lines",
        expect(
            &format!("{plain} glyphs cut through without whole lines, {whole} with them"),
            plain > 0 && whole == 0,
        )
        .map(|()| format!("{plain} glyphs cut through without whole lines, none with them")),
    )]
}

/// The shorter words a control offers (`ControlState::shorter`) are chosen
/// for the box its words are drawn in, inside its frame: "Stance: KOTOR
/// Jedi" wraps to two lines, which the button's whole box has room for but
/// the box inside its frame does not, so the button shows "KOTOR Jedi"
/// rather than "Stance:" alone, its second line cut off.
pub(super) fn shorter_words_inside_frame() -> Vec<Check> {
    let mut fake = Fake::new();
    // Letters 9 apart on lines 18 apart.
    fake.font = Arc::new(Font {
        texture: "grid".into(),
        glyphs: vec![
            asset_odyssey::font::Glyph {
                uv: [0.0, 0.0, 1.0, 1.0],
                width: 8.0,
                height: 16.0,
            };
            256
        ],
        height: 16.0,
        spacing_r: 1.0,
        spacing_b: 2.0,
    });
    // 120 × 40 in all, 100 × 20 inside a frame 10 wide: two lines of 13
    // letters in all, one of 11 inside.
    let control = Control {
        border: Some(Border {
            dimension: 10,
            ..Border::default()
        }),
        ..button("BTN_STANCE", [0, 0, 120, 40], b"")
    };
    let state = ControlState {
        text: Some(b"Stance: KOTOR Jedi".to_vec()),
        shorter: vec![b"KOTOR Jedi".to_vec()],
        ..ControlState::default()
    };
    let shown = Painter::new(&mut fake, Palette::k1()).shown_words(&control, &state);
    let shown = String::from_utf8_lossy(&shown).into_owned();
    vec![check("shorter_words_inside_frame", {
        expect(&format!("shown {shown:?}"), shown == "KOTOR Jedi")
            .map(|()| "the shorter words fit inside the frame".into())
    })]
}

/// A list's scroll bar as KOTOR 2 draws it (`Painter::scrollbar`), for a
/// bar whose place is 16 wide and 200 tall, with a frame 4 deep, an arrow
/// picture and a thumb picture, all 16 by 16. The bar is drawn 12.8 wide,
/// from 101.6 across:
/// - shown at all times, with 3 rows that all show, the bar still shows.
///   Its frame stands between the arrows, from 12.8 to 187.2 down. The
///   thumb fills the track inside the frame, 4 in from each of its edges.
///   Both arrows show, the lower one upside down, at the pulsing alpha, and
///   they are kept as pulsing quads (`Painter::pulses`);
/// - with 20 rows, 5 of them showing from the 10th, the thumb is a quarter
///   of the track long, two thirds of the way down what it can move, and
///   both arrows still show;
/// - a list that shows no row has no bar;
/// - a bar that shows only while some rows do not show (words to read, such
///   as a popup's message) is not drawn while every row shows, and is drawn
///   while some do not.
pub(super) fn scroll_bar_look() -> Vec<Check> {
    use fmt_odyssey::gui::Image;
    let mut fake = Fake::new();
    let picture = |name: &str| Image {
        image: name.into(),
        ..Image::default()
    };
    let bar = Control {
        kind: Kind::ScrollBar,
        border: Some(frame("c")),
        dir: Some(picture("arrow")),
        thumb: Some(picture("thumb")),
        ..button("SCROLLBAR", [100, 0, 16, 200], b"")
    };
    let mut painter = Painter::new(&mut fake, Palette::k1());
    painter.pulsing = 0.6;
    let mut drawn = |rows: (usize, usize, usize), always: bool| {
        let mut out = DrawList::default();
        painter.pulses.clear();
        painter.scrollbar(&bar, rows, always, &mut out);
        (out, painter.pulses.clone())
    };
    let (fits, fits_pulses) = drawn((3, 3, 0), true);
    let (scrolls, _) = drawn((20, 5, 10), true);
    let (none, _) = drawn((3, 0, 0), true);
    let (empty, _) = drawn((0, 3, 0), true);
    let (read_fits, _) = drawn((3, 3, 0), false);
    let (read_scrolls, _) = drawn((20, 5, 10), false);
    let named = |out: &DrawList, name: &str| -> Vec<crate::draw::Quad> {
        (out.quads.iter())
            .filter(|quad| fake.named(quad.texture).as_deref() == Some(name))
            .cloned()
            .collect()
    };
    let close = |a: [f32; 4], b: [f32; 4]| (0..4).all(|at| near(a[at], b[at]));
    let arrows = named(&fits, "arrow");
    let edges = named(&fits, "e");
    let thumb = named(&fits, "thumb");
    let moved = named(&scrolls, "thumb");
    let arrows_scrolling = named(&scrolls, "arrow");
    vec![check("scroll_bar_look", {
        expect(
            &format!("two arrows, the lower upside down: {arrows:?}"),
            arrows.len() == 2
                && close(arrows[0].rect, [101.6, 0.0, 12.8, 12.8])
                && close(arrows[1].rect, [101.6, 187.2, 12.8, 12.8])
                && arrows[1].uv == [0.0, 1.0, 1.0, 0.0],
        )
        .and_then(|()| {
            expect(
                &format!("the arrows at the pulsing alpha, kept as pulsing: {fits_pulses:?}"),
                arrows.iter().all(|quad| near(quad.color[3], 0.6))
                    && fits_pulses.len() == 1
                    && fits_pulses[0].len() == 2,
            )
        })
        .and_then(|()| {
            expect(
                &format!("the frame between the arrows: {edges:?}"),
                edges.len() == 4
                    && edges.iter().all(|quad| {
                        quad.rect[1] >= 12.8 - 1e-3 && quad.rect[1] + quad.rect[3] <= 187.2 + 1e-3
                    }),
            )
        })
        .and_then(|()| {
            expect(
                &format!("the thumb fills the track while every row shows: {thumb:?}"),
                thumb.len() == 1 && close(thumb[0].rect, [105.6, 16.8, 4.8, 166.4]),
            )
        })
        .and_then(|()| {
            expect(
                &format!("a quarter long and two thirds down: {moved:?}"),
                moved.len() == 1 && close(moved[0].rect, [105.6, 100.0, 4.8, 41.6]),
            )
        })
        .and_then(|()| expect("both arrows while it scrolls", arrows_scrolling.len() == 2))
        .and_then(|()| {
            expect(
                "no bar for a list with no rows or showing no row",
                none.quads.is_empty() && empty.quads.is_empty(),
            )
        })
        .and_then(|()| {
            expect(
                &format!(
                    "words to read: no bar while they fit, {} quads while they do not",
                    read_scrolls.quads.len()
                ),
                read_fits.quads.is_empty() && read_scrolls.quads.len() == scrolls.quads.len(),
            )
        })
        .map(|()| {
            "frame between pulsing arrows, thumb in the frame, shown while all fit unless read"
                .into()
        })
    })]
}

/// A question box's answers (`ListView::bar_while_scrolls`, as
/// `screens::pad_unsaved` sets them) show no scroll bar, arrows or thumb
/// while they all fit, and the bar while they do not. A list to pick
/// from without it shows its bar at all times, as before.
pub(super) fn question_bar() -> Vec<Check> {
    use fmt_odyssey::gui::Image;
    let mut fake = Fake::new();
    let picture = |name: &str| Image {
        image: name.into(),
        ..Image::default()
    };
    let mut list = button("LB_MESSAGE", [0, 0, 100, 120], b"");
    list.kind = Kind::ListBox;
    list.proto = Some(Box::new(Control {
        kind: Kind::Label,
        ..button("PROTOITEM", [0, 0, 100, 20], b"")
    }));
    list.scrollbar = Some(Box::new(Control {
        kind: Kind::ScrollBar,
        border: Some(frame("c")),
        dir: Some(picture("arrow")),
        thumb: Some(picture("thumb")),
        ..button("SCROLLBAR", [100, 0, 16, 120], b"")
    }));
    let mut painter = Painter::new(&mut fake, Palette::k1());
    let mut drawn = |rows: usize, quiet: bool| {
        let state = ControlState {
            list: Some(crate::paint::ListView {
                rows: (0..rows)
                    .map(|_| crate::paint::Row {
                        text: b"Answer".to_vec(),
                        ..crate::paint::Row::default()
                    })
                    .collect(),
                fit: true,
                pick: true,
                bar_while_scrolls: quiet,
                ..crate::paint::ListView::default()
            }),
            ..ControlState::default()
        };
        let mut out = DrawList::default();
        painter.control(&list, &state, &mut out);
        out
    };
    let outs = [drawn(3, true), drawn(30, true), drawn(3, false)];
    let parts: Vec<usize> = (outs.iter())
        .map(|out| {
            (out.quads.iter())
                .filter(|quad| {
                    matches!(fake.named(quad.texture).as_deref(), Some("arrow" | "thumb"))
                })
                .count()
        })
        .collect();
    vec![check(
        "question_box_bar",
        expect(
            &format!(
                "arrows and thumb drawn: a short question's {}, a long one's {}, an always-barred list's {}",
                parts[0], parts[1], parts[2]
            ),
            parts[0] == 0 && parts[1] == 3 && parts[2] == 3,
        )
        .map(|()| "a question box shows its scroll bar only while its answers scroll".into()),
    )]
}

/// A list box with a frame and a scroll bar inside its box at the right
/// (`Painter::list_frame`, `Painter::list`):
/// - the list's frame stops 1 before the bar's place, so the bar stands
///   outside the frame, while 20 rows scroll in it, and while its 3 rows
///   all show;
/// - while its 3 rows all show, the bar is not drawn, and while 20 rows
///   scroll, it is.
pub(super) fn list_frame_leaves_bar() -> Vec<Check> {
    use fmt_odyssey::gui::Image;
    let mut fake = Fake::new();
    let bar = Control {
        kind: Kind::ScrollBar,
        dir: Some(Image {
            image: "arrow".into(),
            ..Image::default()
        }),
        thumb: Some(Image {
            image: "thumb".into(),
            ..Image::default()
        }),
        ..button("SCROLLBAR", [180, 0, 16, 200], b"")
    };
    let list = Control {
        kind: Kind::ListBox,
        border: Some(frame("c")),
        proto: Some(Box::new(Control {
            kind: Kind::Label,
            ..button("PROTOITEM", [0, 0, 170, 20], b"")
        })),
        scrollbar: Some(Box::new(bar)),
        ..button("LB_GAMES", [0, 0, 200, 200], b"")
    };
    let mut painter = Painter::new(&mut fake, Palette::k1());
    let drawn = |painter: &mut Painter<'_>, rows: usize, read: bool| {
        let state = ControlState {
            list: Some(crate::paint::ListView {
                rows: (0..rows)
                    .map(|_| crate::paint::Row {
                        text: b"a".to_vec(),
                        ..crate::paint::Row::default()
                    })
                    .collect(),
                fit: read,
                ..crate::paint::ListView::default()
            }),
            ..ControlState::default()
        };
        let mut out = DrawList::default();
        painter.control(&list, &state, &mut out);
        out
    };
    let pick = drawn(&mut painter, 3, false);
    let fits = drawn(&mut painter, 3, true);
    let overflows = drawn(&mut painter, 20, true);
    painter.menu = true;
    let in_menu = drawn(&mut painter, 3, true);
    let right_edge = |out: &DrawList| {
        (out.quads.iter())
            .filter(|quad| fake.named(quad.texture).as_deref() == Some("c"))
            .map(|quad| quad.rect[0] + quad.rect[2])
            .fold(0.0f32, f32::max)
    };
    let arrows = |out: &DrawList| {
        (out.quads.iter())
            .filter(|quad| fake.named(quad.texture).as_deref() == Some("arrow"))
            .count()
    };
    let edges = [&pick, &fits, &overflows, &in_menu].map(right_edge);
    let shown = [&pick, &fits, &overflows, &in_menu].map(arrows);
    vec![check("list_frame_leaves_bar", {
        expect(
            &format!(
                "the frame's right edge for 3 rows to pick, 3 rows to read, 20 rows to read, and 3 rows to read in a menu: {edges:?}"
            ),
            near(edges[0], 179.0)
                && near(edges[1], 200.0)
                && near(edges[2], 179.0)
                && near(edges[3], 179.0),
        )
        .and_then(|()| {
            expect(
                &format!("the bar's arrows for the same lists: {shown:?}"),
                shown == [2, 0, 2, 2],
            )
        })
        .map(|()| {
            "the frame stops before the bar while it shows. Rows to pick and a menu's words always show it. Other words show it only while they do not fit".into()
        })
    })]
}
