//! What a control tree is made from (`kjk gui screen`): each control's
//! mark with its words, and where the focus moves from each control. And
//! the design tokens the palettes must match (`data/ui/tokens.json`).

use fmt_odyssey::gui::{Gui, MoveTo, Rect};

use super::paint::{Fake, button};
use super::{Check, check, expect};
use crate::draw::DrawList;
use crate::paint::{Brush, ControlState, Painter, Palette};
use crate::screen::layout_links;
use crate::skin::Source;

fn layout(left: i32, top: i32, controls: Vec<fmt_odyssey::gui::Control>) -> Gui {
    Gui {
        tag: "ROOT".into(),
        extent: Rect {
            left,
            top,
            width: 400,
            height: 300,
        },
        border: None,
        color: None,
        alpha: None,
        controls,
        unread: Vec::new(),
    }
}

pub(super) fn all() -> Vec<Check> {
    let mut fake = Fake::new();
    let gui = layout(
        100,
        50,
        vec![
            button("BTN_A", [10, 20, 80, 30], b"OK"),
            button("BTN_B", [200, 20, 80, 30], b""),
        ],
    );
    let mut marked = DrawList::default();
    let mut painter = Brush::new(Palette::k1(), 1.0, true).painter(&mut fake, Source::Campaign);
    painter.layout(&gui, &|_| ControlState::default(), &mut marked);
    let mut plain = DrawList::default();
    let mut painter = Painter::new(&mut fake, Palette::k1());
    painter.layout(&gui, &|_| ControlState::default(), &mut plain);

    let mut a = button("BTN_A", [0, 0, 50, 30], b"");
    a.id = 1;
    let mut b = button("BTN_B", [100, 0, 50, 30], b"");
    b.id = 2;
    let mut c = button("BTN_C", [0, 100, 50, 30], b"");
    c.id = 3;
    c.moveto = Some(MoveTo {
        up: 2,
        down: -1,
        left: -1,
        right: -1,
    });
    let links = layout_links(&layout(0, 0, vec![a, b, c]));
    let to = |from: &str| {
        links
            .iter()
            .find(|(tag, _)| tag == from)
            .map(|(_, to)| to.clone())
    };
    let some = |tag: &str| Some(tag.to_string());
    vec![
        check("tree_marks", {
            let tags: Vec<&str> = marked.marks.iter().map(|mark| mark.tag.as_str()).collect();
            let a = marked.marks.iter().find(|mark| mark.tag == "BTN_A");
            let words = a.and_then(|mark| mark.words.first());
            (|| {
                expect(
                    "the root and both buttons leave a mark each",
                    tags == ["ROOT", "BTN_A", "BTN_B"],
                )?;
                expect(
                    "a mark sits where its control was drawn, past the root's corner",
                    a.is_some_and(|mark| mark.rect == [110.0, 70.0, 80.0, 30.0]),
                )?;
                expect(
                    "a mark holds the words its control set, where they were set",
                    words.is_some_and(|words| {
                        words.bytes == b"OK" && words.font_name == "grid" && words.rect[0] >= 110.0
                    }),
                )?;
                expect(
                    "a painter not asked for marks leaves none",
                    plain.marks.is_empty(),
                )?;
                expect("marks change nothing drawn", plain.quads == marked.quads)?;
                Ok(format!("{tags:?}"))
            })()
        }),
        check("tree_body_height", tree_body_height()),
        check("raster_threads", raster_threads(&marked, &gui)),
        check("tree_focus_links", {
            (|| {
                expect(
                    "with no MOVETO the focus goes to the nearest control that way",
                    to("BTN_A") == Some([None, some("BTN_C"), None, some("BTN_B")]),
                )?;
                expect(
                    "a MOVETO link wins over the nearest control",
                    to("BTN_C").is_some_and(|to| to[0] == some("BTN_B")),
                )?;
                Ok(format!("{links:?}"))
            })()
        }),
    ]
}

/// A body height counts only the rows that stand out from the background,
/// so a dark outline counts on a light background and not on a dark one.
fn tree_body_height() -> Result<String, String> {
    use crate::render::{contrast, ink_rows};
    let (black, grey, white) = ([0u8; 3], [128u8; 3], [255u8; 3]);
    let strip: Vec<u8> = [black, black, white, white, white, black, black]
        .iter()
        .flat_map(|&[r, g, b]| [r, g, b, 255])
        .collect();
    expect(
        "black on white has WCAG's contrast of 21 to 1",
        (contrast(black, white) - 21.0).abs() < 0.01,
    )?;
    let on_black = ink_rows(&strip, 1, black);
    let on_grey = ink_rows(&strip, 1, grey);
    expect(
        &format!("on black, only the 3 white rows count, not {on_black:?}"),
        on_black == Some(3),
    )?;
    expect(
        &format!("on grey, the outline counts too: 7 rows, not {on_grey:?}"),
        on_grey == Some(7),
    )?;
    expect(
        "a strip of the background's own colour has no body",
        ink_rows(&[0, 0, 0, 255], 1, black).is_none(),
    )?;
    Ok(format!("{on_black:?} rows on black, {on_grey:?} on grey"))
}

/// Every texture a probe draws, as one of two made pictures: a colour
/// gradient for the even ids, and a ring in a shape's alpha (a font's kind
/// of picture) for the odd ones.
struct Made([crate::raster::Pixels; 2]);

impl crate::render::Pictures for Made {
    fn pixels(&self, id: crate::draw::TextureId) -> Option<&crate::raster::Pixels> {
        Some(&self.0[(id.0 % 2) as usize])
    }
}

/// The CPU renderer draws a picture and a control tree on one thread the
/// same, to the byte, as on several. The frame's rows do not divide evenly
/// among the threads, and translucent, turned, clipped, additive and grey
/// quads, with textures enlarged and shrunk, cross the bands of rows.
fn raster_threads(marked: &DrawList, gui: &Gui) -> Result<String, String> {
    use crate::draw::{Quad, TextureId};
    use crate::raster::{Pixels, on_threads};
    use crate::render::Render;
    let side = 32u32;
    let made = |pixel: &dyn Fn(u32, u32) -> [u8; 4], shape: bool| Pixels {
        width: side,
        height: side,
        rgba: (0..side * side)
            .flat_map(|at| pixel(at % side, at / side))
            .collect(),
        shape,
    };
    let gradient = made(&|x, y| [(x * 8) as u8, (y * 8) as u8, 200, 255], false);
    let ring = made(
        &|x, y| {
            let (dx, dy) = (x as f32 - 15.5, y as f32 - 15.5);
            let alpha = if (8.0..14.0).contains(&(dx * dx + dy * dy).sqrt()) {
                255
            } else {
                0
            };
            [255, 255, 255, alpha]
        },
        true,
    );
    let pictures = Made([gradient, ring]);
    let mut list = marked.clone();
    list.quads.extend([
        Quad::image([0.0, 0.0, 640.0, 480.0], TextureId(2), [1.0, 1.0, 1.0, 0.6]),
        Quad::image(
            [20.0, 30.0, 12.0, 400.0],
            TextureId(3),
            [0.9, 0.3, 0.2, 1.0],
        ),
        Quad::image([60.0, 10.0, 8.0, 8.0], TextureId(2), [1.0; 4]),
        Quad {
            spin: 0.7,
            ..Quad::image(
                [150.0, 60.0, 300.0, 340.0],
                TextureId(4),
                [0.2, 0.8, 0.4, 0.5],
            )
        },
        Quad {
            clip: Some([100.0, 120.0, 400.0, 200.0]),
            turns: 1,
            ..Quad::image([80.0, 40.0, 480.0, 420.0], TextureId(5), [1.0; 4])
        },
        Quad {
            additive: true,
            ..Quad::solid([0.0, 100.0, 640.0, 260.0], [0.3, 0.1, 0.5, 0.4])
        },
        Quad {
            grey: true,
            ..Quad::image(
                [300.0, 0.0, 200.0, 480.0],
                TextureId(2),
                [1.0, 0.5, 0.2, 0.8],
            )
        },
    ]);
    let links = crate::screen::layout_links(gui);
    let render = Render::unstacked(
        &pictures,
        vec![crate::over_play::Shown {
            role: crate::over_play::LayerRole::Screen,
            screen: "probe".into(),
            layout: "probe".into(),
            list,
        }],
        serde_json::json!({ "probe": "raster_threads" }),
        (641, 397),
        (links, Some("BTN_A".to_string())),
    );
    let drawn = |threads: usize| on_threads(threads, || (render.rgba(), render.tree().to_string()));
    let (one, tree) = drawn(1);
    expect(
        "the picture is not blank",
        one.chunks(4).any(|pixel| pixel[..3] != [0, 0, 0]),
    )?;
    for threads in [2, 3, 7, 16] {
        let (rgba, many) = drawn(threads);
        expect(
            &format!("the picture on {threads} threads is the one on one thread"),
            rgba == one,
        )?;
        expect(
            &format!("the control tree on {threads} threads is the one on one thread"),
            many == tree,
        )?;
    }
    Ok(format!(
        "{} bytes of picture and {} of tree, on 1, 2, 3, 7 and 16 threads",
        one.len(),
        tree.len()
    ))
}
