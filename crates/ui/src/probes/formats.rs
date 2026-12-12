//! Layouts and fonts parsed from data written here.

use asset_odyssey::font::{Font, FontError};
use fmt_odyssey::gff::{Gff, GffField, GffStruct, GffValue};
use fmt_odyssey::gui::{Gui, Kind};
use fmt_odyssey::txi::Txi;

use super::{Check, check, expect, near};

pub(super) fn field(label: &str, value: GffValue) -> GffField {
    GffField {
        label: label.as_bytes().to_vec(),
        value,
    }
}

pub(super) fn record(fields: Vec<GffField>) -> GffStruct {
    GffStruct { id: 0, fields }
}

pub(super) fn int(label: &str, value: i32) -> GffField {
    field(label, GffValue::Int(value))
}

pub(super) fn text(label: &str, value: &str) -> GffField {
    field(label, GffValue::String(value.as_bytes().to_vec()))
}

pub(super) fn resref(label: &str, value: &str) -> GffField {
    field(label, GffValue::ResRef(value.as_bytes().to_vec()))
}

pub(super) fn vector(label: &str, value: [f32; 3]) -> GffField {
    field(label, GffValue::Vector(value.map(f32::to_bits)))
}

pub(super) fn extent(left: i32, top: i32, width: i32, height: i32) -> GffField {
    field(
        "EXTENT",
        GffValue::Struct(Box::new(record(vec![
            int("LEFT", left),
            int("TOP", top),
            int("WIDTH", width),
            int("HEIGHT", height),
        ]))),
    )
}

pub(super) fn border(label: &str, corner: &str, dimension: i32) -> GffField {
    field(
        label,
        GffValue::Struct(Box::new(record(vec![
            resref("CORNER", corner),
            resref("EDGE", "Edge"),
            resref("FILL", ""),
            int("FILLSTYLE", 2),
            int("DIMENSION", dimension),
            int("INNEROFFSET", 0),
            vector("COLOR", [1.0, 1.0, 1.0]),
            field("PULSING", GffValue::Byte(0)),
        ]))),
    )
}

pub(super) fn caption(strref: u32, alignment: i32, pulsing: u8) -> GffField {
    field(
        "TEXT",
        GffValue::Struct(Box::new(record(vec![
            int("ALIGNMENT", alignment),
            vector("COLOR", [0.0, 0.5, 1.0]),
            resref("FONT", "DialogFont16x16"),
            text("TEXT", ""),
            field("STRREF", GffValue::Dword(strref)),
            field("PULSING", GffValue::Byte(pulsing)),
        ]))),
    )
}

pub(super) fn moveto(up: i32, down: i32, left: i32, right: i32) -> GffField {
    field(
        "MOVETO",
        GffValue::Struct(Box::new(record(vec![
            int("UP", up),
            int("DOWN", down),
            int("LEFT", left),
            int("RIGHT", right),
        ]))),
    )
}

pub(super) fn control(kind: i32, id: i32, tag: &str, mut more: Vec<GffField>) -> GffStruct {
    let mut fields = vec![
        int("CONTROLTYPE", kind),
        int("ID", id),
        text("TAG", tag),
        int("Obj_ParentID", -1),
        extent(10, 20, 100, 30),
    ];
    fields.append(&mut more);
    record(fields)
}

pub(super) fn layout(controls: Vec<GffStruct>, root_extent: bool) -> Gff {
    let mut fields = vec![int("CONTROLTYPE", 2), text("TAG", "TGuiPanel")];
    if root_extent {
        fields.push(extent(0, 0, 640, 480));
    }
    fields.push(field("CONTROLS", GffValue::List(controls)));
    Gff {
        file_type: *b"GUI ",
        root: record(fields),
    }
}

pub(super) fn layouts() -> Vec<Check> {
    let button = control(
        6,
        3,
        "BTN_A",
        vec![
            border("BORDER", "Corner", 4),
            border("HILIGHT", "Lit", 6),
            caption(42, 18, 1),
            moveto(-1, 4, -1, -1),
            vector("COLOR", [-1.0, -1.0, -1.0]),
            int("FOO", 7),
        ],
    );
    let list = control(
        11,
        4,
        "LB_ITEMS",
        vec![
            border("BORDER", "", 4),
            field(
                "PROTOITEM",
                GffValue::Struct(Box::new(control(
                    6,
                    -1,
                    "PROTOITEM",
                    vec![caption(u32::MAX, 18, 0)],
                ))),
            ),
            field(
                "SCROLLBAR",
                GffValue::Struct(Box::new(control(9, -1, "SCROLLBAR", vec![]))),
            ),
            field("LEFTSCROLLBAR", GffValue::Byte(1)),
            int("PADDING", 5),
        ],
    );
    let odd = control(42, 5, "ODD", vec![]);
    let parsed = Gui::from_gff(&layout(vec![button, list, odd], true));
    vec![
        check(
            "gui_tree",
            parsed
                .as_ref()
                .map_err(ToString::to_string)
                .and_then(|gui| {
                    let button = gui.find("BTN_A").ok_or("no BTN_A")?;
                    expect("the root's tag", gui.tag == "TGuiPanel")?;
                    expect("the root's extent", gui.extent.width == 640)?;
                    expect("a button", button.kind == Kind::Button)?;
                    expect("its id", button.id == 3)?;
                    expect(
                        "its extent",
                        button.extent.left == 10 && button.extent.height == 30,
                    )?;
                    let edge = button.border.as_ref().ok_or("no border")?;
                    expect(
                        "resrefs lowercased",
                        edge.corner == "corner" && edge.edge == "edge",
                    )?;
                    expect(
                        "the border's size",
                        edge.dimension == 4 && edge.fill_style == 2,
                    )?;
                    let lit = button.hilight.as_ref().ok_or("no hilight")?;
                    expect("the hilight", lit.corner == "lit" && lit.dimension == 6)?;
                    let words = button.text.as_ref().ok_or("no text")?;
                    expect("the strref", words.strref == Some(42))?;
                    expect("the font", words.font == "dialogfont16x16")?;
                    expect(
                        "alignment and pulse",
                        words.alignment == 18 && words.pulsing,
                    )?;
                    let links = button.moveto.ok_or("no MOVETO")?;
                    expect("MOVETO", links.down == 4 && links.up == -1)?;
                    expect("COLOR -1 is none", button.color.is_none())?;
                    Ok(format!("{} controls", gui.walk().count()))
                }),
        ),
        check(
            "gui_listbox",
            parsed
                .as_ref()
                .map_err(ToString::to_string)
                .and_then(|gui| {
                    let list = gui.find("LB_ITEMS").ok_or("no LB_ITEMS")?;
                    expect("a list box", list.kind == Kind::ListBox)?;
                    let proto = list.proto.as_ref().ok_or("no PROTOITEM")?;
                    expect("its prototype", proto.kind == Kind::Button)?;
                    let words = proto.text.as_ref().ok_or("no prototype text")?;
                    expect("no strref", words.strref.is_none())?;
                    let bar = list.scrollbar.as_ref().ok_or("no SCROLLBAR")?;
                    expect("its scroll bar", bar.kind == Kind::ScrollBar)?;
                    expect("left and padded", list.left_scrollbar && list.padding == 5)?;
                    Ok("prototype, scroll bar".into())
                }),
        ),
        check(
            "gui_unknown_kind",
            parsed
                .as_ref()
                .map_err(ToString::to_string)
                .and_then(|gui| {
                    let odd = gui.find("ODD").ok_or("no ODD")?;
                    expect("kept as Other", odd.kind == Kind::Other(42))?;
                    Ok("Other(42)".into())
                }),
        ),
        check(
            "gui_unread",
            parsed
                .as_ref()
                .map_err(ToString::to_string)
                .and_then(|gui| {
                    expect(
                        &format!("FOO listed: {:?}", gui.unread),
                        gui.unread.iter().any(|label| label == "BTN_A.FOO"),
                    )?;
                    Ok(format!("{} unread", gui.unread.len()))
                }),
        ),
        check(
            "gui_missing_extent",
            match Gui::from_gff(&layout(vec![], false)) {
                Ok(_) => Err("a layout without an extent parsed".into()),
                Err(error) => Ok(error.to_string()),
            },
        ),
    ]
}

/// Four glyphs in a 2 × 2 grid on a 32 × 32 sheet, 16 px tall, with a
/// pixel of spacing after each and two between lines.
pub(super) const GRID: &str = "numchars 4
fontheight 0.16
spacingR 0.01
spacingB 0.02
upperleftcoords 4
0 1 0
0.5 1 0
0 0.5 0
0.5 0.5 0
lowerrightcoords 4
0.5 0.5 0
1 0.5 0
0.5 0 0
1 0 0
";

pub(super) fn fonts() -> Vec<Check> {
    let grid = Font::from_txi("grid", &Txi::parse(GRID.as_bytes()), 32, 32);
    vec![
        check(
            "font_glyphs",
            grid.as_ref()
                .map_err(|e| format!("{e:?}"))
                .and_then(|font| {
                    expect("four glyphs", font.glyphs.len() == 4)?;
                    let last = &font.glyphs[3];
                    expect(
                        &format!("glyph 3's uv, upright: {:?}", last.uv),
                        last.uv == [0.5, 0.5, 1.0, 1.0],
                    )?;
                    expect(
                        "16 px square",
                        near(last.width, 16.0) && near(last.height, 16.0),
                    )?;
                    expect("line pitch 18", near(font.line_height(), 18.0))?;
                    Ok("2 × 2 grid".into())
                }),
        ),
        check(
            "font_measure",
            grid.as_ref()
                .map_err(|e| format!("{e:?}"))
                .and_then(|font| {
                    let two = font.measure(&[0, 1]);
                    expect(
                        &format!("two glyphs measure 34, not {two}"),
                        near(two, 34.0),
                    )?;
                    let missing = font.advance(9);
                    expect(
                        &format!("a byte past the table advances by spacingR, not {missing}"),
                        near(missing, 1.0),
                    )?;
                    Ok(format!("{two} px"))
                }),
        ),
        check(
            "font_without_table",
            match Font::from_txi("plain", &Txi::parse(b"fontheight 0.16"), 32, 32) {
                Err(FontError::NoGlyphTable) => Ok("refused".into()),
                other => Err(format!("{other:?}")),
            },
        ),
    ]
}

/// A Windows executable made here, with one cursor group (group 1) of one
/// cursor picture, as the games' executables hold their arrow. The picture
/// is 2 by 2 pixels at 8 bits a pixel, with a palette of red and blue, its
/// rows from the bottom, and a mask that clears its top right pixel. Its
/// hotspot is (1, 0).
fn tiny_exe() -> Vec<u8> {
    let le16 = |value: u16| value.to_le_bytes();
    let le32 = |value: u32| value.to_le_bytes();
    let mut picture = Vec::new();
    picture.extend(le16(1));
    picture.extend(le16(0));
    for value in [40u32, 2, 4] {
        picture.extend(le32(value));
    }
    picture.extend(le16(1));
    picture.extend(le16(8));
    for value in [0u32, 0, 0, 0, 2, 0] {
        picture.extend(le32(value));
    }
    // Red, then blue (blue, green, red, nothing).
    picture.extend([0, 0, 255, 0, 255, 0, 0, 0]);
    // The colours, the bottom row first: blue, blue; then red, red.
    picture.extend([1, 1, 0, 0, 0, 0, 0, 0]);
    // The mask, the bottom row first: nothing clear; then the right pixel.
    picture.extend([0, 0, 0, 0, 0b0100_0000, 0, 0, 0]);
    let mut group = Vec::new();
    for value in [0u16, 2, 1, 2, 4, 1, 8] {
        group.extend(le16(value));
    }
    group.extend(le32(picture.len() as u32));
    group.extend(le16(1));
    // The resource section, at address 0x1000 and at 0x200 in the file.
    let base = 0x1000u32;
    let directory = |entries: &[(u32, u32)]| {
        let mut bytes = vec![0u8; 12];
        bytes.extend(le16(0));
        bytes.extend(le16(entries.len() as u16));
        for (id, to) in entries {
            bytes.extend(le32(*id));
            bytes.extend(le32(*to));
        }
        bytes
    };
    let high = 0x8000_0000u32;
    let mut section = directory(&[(1, high | 0x20), (12, high | 0x50)]);
    section.extend(directory(&[(1, high | 0x38)]));
    section.extend(directory(&[(1033, 0x80)]));
    section.extend(directory(&[(1, high | 0x68)]));
    section.extend(directory(&[(1033, 0x90)]));
    for (at, size) in [(0xa0, picture.len()), (0xa0 + picture.len(), group.len())] {
        section.extend(le32(base + at as u32));
        section.extend(le32(size as u32));
        section.extend([0; 8]);
    }
    section.extend(&picture);
    section.extend(&group);
    let mut exe = vec![0u8; 0x200];
    exe[..2].copy_from_slice(b"MZ");
    exe[0x3c..0x40].copy_from_slice(&le32(0x40));
    exe[0x40..0x44].copy_from_slice(b"PE\0\0");
    exe[0x46..0x48].copy_from_slice(&le16(1));
    exe[0x54..0x56].copy_from_slice(&le16(224));
    let optional = 0x58;
    exe[optional..optional + 2].copy_from_slice(&le16(0x10b));
    exe[optional + 92..optional + 96].copy_from_slice(&le32(16));
    exe[optional + 112..optional + 116].copy_from_slice(&le32(base));
    exe[optional + 116..optional + 120].copy_from_slice(&le32(section.len() as u32));
    let header = optional + 224;
    exe[header..header + 6].copy_from_slice(b".rsrc\0");
    for (at, value) in [
        (8, section.len() as u32),
        (12, base),
        (16, section.len() as u32),
        (20, 0x200),
    ] {
        exe[header + at..header + at + 4].copy_from_slice(&le32(value));
    }
    exe.extend(section);
    exe
}

/// The cursors of a game's executable (`fmt_odyssey::exe_cursor`), read
/// from `tiny_exe`: group 1 is 2 by 2 pixels with its hotspot at (1, 0),
/// its top row red with the right pixel clear, its bottom row blue. A group
/// the executable lacks is none, and bytes that are not an executable are
/// refused.
pub(super) fn exe_cursor() -> Vec<Check> {
    use fmt_odyssey::exe_cursor::{cursor, cursors};
    let exe = tiny_exe();
    let read = cursor(&exe, 1);
    let both = cursors(&exe, &[1, 2]);
    let (red, clear, blue) = ([255, 0, 0, 255], [255, 0, 0, 0], [0, 0, 255, 255]);
    let wanted: Vec<u8> = [red, clear, blue, blue].concat();
    // Edge-case heights: i32::MIN must not panic, and odd/1 height must be refused.
    let with_tall = |tall: i32| {
        let mut bad = exe.clone();
        // Bitmap height lives at section start (0x200) + 0xa0 + 4 (hotspot) + 8.
        bad[0x200 + 0xa0 + 12..0x200 + 0xa0 + 16].copy_from_slice(&tall.to_le_bytes());
        cursor(&bad, 1).is_err()
    };
    vec![check("exe_cursor", {
        match &read {
            Ok(Some(found)) => expect(
                &format!(
                    "{} by {}, hotspot {:?}, pixels {:?}",
                    found.width, found.height, found.hotspot, found.rgba
                ),
                (found.width, found.height, found.hotspot) == (2, 2, (1, 0))
                    && found.rgba == wanted,
            ),
            other => Err(format!("group 1 read as {other:?}")),
        }
        .and_then(|()| {
            expect(
                "cursors reads multiple groups in one pass",
                matches!(&both, Ok(list) if list.len() == 2 && list[0].is_some() && list[1].is_none()),
            )
        })
        .and_then(|()| {
            expect(
                "a missing group is none",
                matches!(cursor(&exe, 2), Ok(None)),
            )
        })
        .and_then(|()| {
            expect(
                "bytes that are not an executable are refused",
                cursor(b"not an executable at all", 1).is_err(),
            )
        })
        .and_then(|()| {
            expect(
                "i32::MIN and odd heights are refused without panicking",
                with_tall(i32::MIN) && with_tall(1),
            )
        })
        .map(|()| "the picture, its hotspot and its clear pixel".into())
    })]
}
