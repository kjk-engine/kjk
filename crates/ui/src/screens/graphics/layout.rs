//! How the graphics menu fits its words: the tabs, the buttons along the
//! bottom and the room under the description, at every text size.

use super::*;

/// The buttons along the bottom, left to right, and the longest words each
/// may show. The page has no Quit.
pub(super) const BUTTONS: [(&str, &[&str]); 4] = [
    (BACK, &[strings::BACK, strings::BACK_TO_MENU]),
    ("BTN_DEFAULT", &[strings::DEFAULTS]),
    ("BTN_APPLY", &[strings::APPLY]),
    ("BTN_QUIT", &[strings::QUIT]),
];

/// The button at the right end of the header, and the longest words it may
/// show.
pub(super) const VIEW_BUTTON: (&str, &[&str]) =
    ("BTN_VIEW", &[strings::FULLSCREEN, strings::VIEW_IN_GAME]);

/// The width, in layout pixels, that `words` need on the button `tag` of
/// `gui`: the widest of them in the button's font, with the frame's border
/// each side, inside which the words are drawn. None when the button or
/// its font is missing.
pub(super) fn needed(
    gui: &Gui,
    textures: &mut dyn Textures,
    source: Source,
    tag: &str,
    words: &[&str],
) -> Option<f32> {
    let (font, room) = font_and_room(gui, textures, source, tag)?;
    Some(
        words
            .iter()
            .map(|words| font.measure(words.as_bytes()) + room)
            .fold(0.0_f32, f32::max),
    )
}

/// The font of the button `tag` of `gui`, and the width its frame's border
/// takes each side of its words, in layout pixels. None when the button or
/// its font is missing.
pub(super) fn font_and_room(
    gui: &Gui,
    textures: &mut dyn Textures,
    source: Source,
    tag: &str,
) -> Option<(std::sync::Arc<asset_odyssey::font::Font>, f32)> {
    let control = gui.find(tag)?;
    let font = (control.text.as_ref())
        .and_then(|text| textures.font(source, &text.font))
        .map(|(_, font)| font)?;
    let border = (control.border.as_ref()).map_or(0.0, |border| {
        border.dimension.max(0) as f32 * textures.sizing().pixel
    });
    Some((font, 2.0 * border + 2.0))
}

/// Makes the tabs as wide as their names. The page does it only where a
/// layout's tab is narrower than its name, and the datapad always does it.
/// The tabs keep the span and the gaps of the layout's tabs. Each tab is as
/// wide as its name, with the same room on each side of it. Where the names
/// are wider than the span, the tabs share the span by their names' widths.
/// A name still too wide for its tab wraps, and the tabs grow down until
/// every line of it shows. The boxes under the tabs then move down by as
/// much, and the rows' box and the description's box lose that much
/// height.
pub(super) fn fit_tabs(gui: &mut Gui, textures: &mut dyn Textures, source: Source, view: View) {
    let shown: Vec<(&str, &str, Rect, f32)> = TABS
        .iter()
        .filter_map(|(tag, words, _)| {
            let extent = gui.find(tag)?.extent;
            Some((
                *tag,
                *words,
                extent,
                needed(gui, textures, source, tag, &[words])?,
            ))
        })
        .collect();
    let (Some(&(.., first, _)), Some(&(.., last, _))) = (shown.first(), shown.last()) else {
        return;
    };
    if shown.len() < 2
        || (view != View::Datapad
            && shown
                .iter()
                .all(|(.., extent, need)| extent.width as f32 >= *need))
    {
        return;
    }
    let gaps = (shown.len() - 1) as f32;
    let gap = (shown[1].2.left - first.left - first.width).max(0) as f32;
    let span = (last.left + last.width - first.left) as f32 - gaps * gap;
    let needs: f32 = shown.iter().map(|(.., need)| need).sum();
    let widths: Vec<f32> = shown
        .iter()
        .map(|(.., need)| {
            if needs <= span {
                need + (span - needs) / shown.len() as f32
            } else {
                need * span / needs
            }
        })
        .collect();
    let mut tall = first.height as f32;
    let mut at = first.left as f32;
    for ((tag, words, ..), width) in shown.iter().zip(&widths) {
        if let Some((font, room)) = font_and_room(gui, textures, source, tag) {
            let lines = crate::paint::wrap(&font, words.as_bytes(), width - room).len();
            if lines > 1 {
                tall = tall.max(lines as f32 * font.line_height());
            }
        }
        if let Some(control) = crate::layout_files::find_mut(&mut gui.controls, tag) {
            control.extent.left = at.round() as i32;
            control.extent.width = (at + width).round() as i32 - control.extent.left;
        }
        at += width + gap;
    }
    let grown = (tall.ceil() as i32 - first.height).max(0);
    if grown == 0 {
        return;
    }
    let bottom = first.top + first.height;
    for (tag, ..) in &shown {
        if let Some(control) = crate::layout_files::find_mut(&mut gui.controls, tag) {
            control.extent.height += grown;
        }
    }
    let below = |control: &Control| control.extent.top >= bottom;
    for tag in ["LBL_BAR1", "LBL_BAR2", "BTN_ROW0", "BTN_ROW1"] {
        if let Some(control) = crate::layout_files::find_mut(&mut gui.controls, tag)
            && below(control)
        {
            control.extent.top += grown;
        }
    }
    // A description under the row box keeps its place, since the row box
    // keeps its bottom.
    let rows_end = crate::layout_files::find_mut(&mut gui.controls, ROW_BOX)
        .map(|rows| rows.extent.top + rows.extent.height);
    for tag in [ROW_BOX, DESCRIPTION] {
        if let Some(control) = crate::layout_files::find_mut(&mut gui.controls, tag)
            && below(control)
            && (tag == ROW_BOX || rows_end.is_none_or(|end| control.extent.top < end))
        {
            control.extent.top += grown;
            control.extent.height -= grown;
        }
    }
}

/// The buttons along the bottom made as wide as their words where the
/// layout's are narrower. The first keeps its left edge. The row may then
/// spread as wide as the header (`LBL_HEADER`, else `LBL_TITLE`), and a
/// last button that ends
/// at the header's right edge keeps that edge. Where the row is then too
/// wide, the gaps between the buttons shrink first, then the buttons wider
/// than their words give up their spare width. Where the words are still
/// too wide, the buttons share the width by their words' widths.
///
/// On the datapad the buttons fill the header's width with the
/// layout's gaps and are equally wide. A button whose words need more is
/// as wide as they need, and the others share what is left equally. Only
/// where that leaves a button too narrow for its words does the rule above
/// apply.
pub(super) fn fit_buttons(gui: &mut Gui, textures: &mut dyn Textures, source: Source, view: View) {
    let shown: Vec<(&str, Rect, f32)> = BUTTONS
        .iter()
        .filter_map(|(tag, words)| {
            let extent = gui.find(tag)?.extent;
            Some((*tag, extent, needed(gui, textures, source, tag, words)?))
        })
        .collect();
    let (Some(&(_, first, _)), Some(&(_, last, _))) = (shown.first(), shown.last()) else {
        return;
    };
    if shown.len() < 2
        || (view != View::Datapad
            && shown
                .iter()
                .all(|(_, extent, need)| extent.width as f32 >= *need))
    {
        return;
    }
    let ends = |rect: Rect| (rect.left + rect.width) as f32;
    let header = (gui.find(HEADER).or_else(|| gui.find(TITLE))).map_or(ends(last), |title| {
        ends(title.extent) - (first.left - title.extent.left) as f32
    });
    if view == View::Datapad
        && let Some(widths) = shared(&shown, header - first.left as f32)
    {
        let gap = (shown[1].1.left - first.left - first.width) as f32;
        let mut at = first.left as f32;
        for ((tag, ..), width) in shown.iter().zip(&widths) {
            if let Some(control) = crate::layout_files::find_mut(&mut gui.controls, tag) {
                control.extent.left = at.round() as i32;
                control.extent.width = (at + width).round() as i32 - control.extent.left;
            }
            at += width + gap;
        }
        return;
    }
    let (left, right) = (first.left as f32, header.max(ends(last)));
    let flush = (ends(last) - header).abs() <= 2.0;
    let gaps = (shown.len() - 1) as f32;
    let gap = ((shown[1].1.left - first.left - first.width) as f32).max(GAP);
    let mut widths: Vec<f32> = (shown.iter())
        .map(|(_, extent, need)| need.max(extent.width as f32))
        .collect();
    let gap = if widths.iter().sum::<f32>() + gaps * gap > right - left {
        GAP
    } else {
        gap
    };
    let over = widths.iter().sum::<f32>() + gaps * gap - (right - left);
    let spare: Vec<f32> = (widths.iter().zip(&shown))
        .map(|(width, (.., need))| (width - need).max(0.0))
        .collect();
    let spared: f32 = spare.iter().sum();
    if over > 0.0 && spared > 0.0 {
        let given = (over / spared).min(1.0);
        for (width, spare) in widths.iter_mut().zip(&spare) {
            *width -= spare * given;
        }
    }
    let total: f32 = widths.iter().sum::<f32>() + gaps * gap;
    if total > right - left {
        let share = (right - left - gaps * gap) / widths.iter().sum::<f32>();
        widths = widths.iter().map(|width| width * share).collect();
    }
    let mut at = left;
    for (place, ((tag, ..), width)) in shown.iter().zip(&widths).enumerate() {
        let start = if flush && place + 1 == shown.len() {
            right - width
        } else {
            at
        };
        at = start + width + gap;
        if let Some(control) = crate::layout_files::find_mut(&mut gui.controls, tag) {
            control.extent = Rect {
                left: start.round() as i32,
                top: first.top,
                width: width.round() as i32,
                height: first.height,
            };
        }
    }
}

/// The widths of `shown`'s buttons when they fill `span` with the gaps the
/// first two have between them: equal, but where a button's words need
/// more it is as wide as they need, and the rest share what is left. None
/// when that leaves one too narrow for its words.
pub(super) fn shared(shown: &[(&str, Rect, f32)], span: f32) -> Option<Vec<f32>> {
    let gap = (shown[1].1.left - shown[0].1.left - shown[0].1.width) as f32;
    let room = span - (shown.len() - 1) as f32 * gap;
    let mut grown = vec![false; shown.len()];
    loop {
        let fixed: f32 = (shown.iter().zip(&grown))
            .filter(|(_, grown)| **grown)
            .map(|((.., need), _)| need)
            .sum();
        let rest = grown.iter().filter(|grown| !**grown).count();
        if rest == 0 {
            return None;
        }
        let share = ((room - fixed) / rest as f32).floor();
        let mut more = false;
        for ((.., need), grown) in shown.iter().zip(&mut grown) {
            if !*grown && *need > share {
                *grown = true;
                more = true;
            }
        }
        if !more {
            // The buttons that share are whole layout pixels wide, and a
            // grown one takes what is left over.
            let mut left = room - fixed - share * rest as f32;
            return Some(
                (shown.iter().zip(&grown))
                    .map(|((.., need), grown)| {
                        if *grown {
                            need + std::mem::take(&mut left)
                        } else {
                            share
                        }
                    })
                    .collect(),
            );
        }
    }
}

/// The header's button made as wide as its words where the layout's is
/// narrower. It keeps its right edge.
pub(super) fn fit_view_button(gui: &mut Gui, textures: &mut dyn Textures, source: Source) {
    let (tag, words) = VIEW_BUTTON;
    let Some(need) = needed(gui, textures, source, tag, words) else {
        return;
    };
    let Some(control) = crate::layout_files::find_mut(&mut gui.controls, tag) else {
        return;
    };
    let need = need.ceil() as i32;
    if control.extent.width < need {
        control.extent.left -= need - control.extent.width;
        control.extent.width = need;
    }
}

/// What `fit_under` made of the boxes: the rows' box's height, and for the
/// description's words the width its scroll bar takes and the room under
/// them (`ListView::bar_room` and `ListView::foot`).
#[derive(Clone, Copy, Default)]
pub(super) struct Under {
    pub(super) rows: i32,
    pub(super) bar: i32,
    pub(super) foot: i32,
}

/// Lays out the rows' box and the description's box under it, as the
/// datapad has them. The rows' box keeps as much room under its last row
/// shown as over its first row, which is `row`'s distance from its top.
/// The description's box keeps its gap to the rows' box and keeps its
/// bottom. It takes the height that the rows' box gives up. The
/// description's words start as far inside its box as a row's name starts
/// inside the rows' box (`name_left`). That room is the same on each side,
/// at the top and at the bottom. The description's scroll bar is as far
/// inside its box as the rows are inside theirs, at the top, the right and
/// the bottom. The words give up the scroll bar's room only while they
/// scroll.
pub(super) fn fit_under(
    gui: &mut Gui,
    boxed: Rect,
    desc: Rect,
    row: Rect,
    name_left: i32,
    (shown, step, height): (usize, i32, i32),
    pixel: f32,
) -> Under {
    let pad = (row.top - boxed.top).max(0);
    let rows = (2 * pad + shown as i32 * step - (step - height)).min(boxed.height);
    if let Some(control) = crate::layout_files::find_mut(&mut gui.controls, ROW_BOX) {
        control.extent.height = rows;
    }
    let top = boxed.top + rows + (desc.top - boxed.top - boxed.height);
    let bottom = desc.top + desc.height;
    let inset = name_left - boxed.left;
    let mut under = Under {
        rows,
        bar: 0,
        foot: 0,
    };
    let Some(control) = crate::layout_files::find_mut(&mut gui.controls, DESCRIPTION) else {
        return under;
    };
    control.extent.top = top;
    control.extent.height = bottom - top;
    let right = control.extent.left + control.extent.width;
    let bar = control.scrollbar.as_deref_mut().map(|bar| {
        bar.extent = Rect {
            left: right - pad - bar.extent.width,
            top: top + pad,
            width: bar.extent.width,
            height: bottom - top - 2 * pad,
        };
        bar.extent.left
    });
    if let Some(proto) = control.proto.as_deref_mut() {
        let border = (proto.border.as_ref()).map_or(0, |border| {
            (border.dimension.max(0) as f32 * pixel).round() as i32
        });
        proto.extent.left = desc.left + inset - border;
        proto.extent.top = top + inset - border;
        let end = bar.unwrap_or(right);
        proto.extent.width = end - inset + border - proto.extent.left;
        under.bar = right - end;
        under.foot = inset - border;
    }
    under
}
