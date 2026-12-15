//! kjk's layout files read from text written here (docs/UI.md, "Layout
//! files").

use fmt_odyssey::gui::{Control, Gui, Kind, Rect};

use super::{Check, check, expect};
use crate::layout_files::{Numbered, Tokens, copy_of, parse, standalone_gui};

pub fn all() -> Vec<Check> {
    vec![
        check("layout_repeat", repeat()),
        check("layout_resized_list", resized_list()),
        check("layout_frames", frames()),
        check("layout_gui_fields", gui_fields()),
        check("layout_fields_documented", documented()),
        check("token_types", token_types()),
    ]
}

fn built(text: &str, parts: &Gui) -> Result<Gui, String> {
    let tokens = Tokens::read()?;
    let file = parse("probe.toml", text, &tokens)?;
    standalone_gui("probe.toml", &file, &tokens, &mut |_| Ok(parts.clone()))
}

fn rect(left: i32, top: i32, width: i32, height: i32) -> Rect {
    Rect {
        left,
        top,
        width,
        height,
    }
}

/// KOTOR's parts the probes copy: a button, and a list box with its row and
/// its scroll bar along its right edge.
fn parts() -> Gui {
    let button = Control {
        kind: Kind::Button,
        tag: "BTN".into(),
        extent: rect(0, 0, 100, 30),
        ..Control::default()
    };
    let list = Control {
        kind: Kind::ListBox,
        tag: "LB".into(),
        extent: rect(10, 10, 300, 364),
        proto: Some(Box::new(Control {
            kind: Kind::ProtoItem,
            extent: rect(10, 10, 280, 20),
            ..Control::default()
        })),
        scrollbar: Some(Box::new(Control {
            kind: Kind::ScrollBar,
            extent: rect(292, 10, 18, 364),
            ..Control::default()
        })),
        ..Control::default()
    };
    Gui {
        tag: "probe".into(),
        extent: rect(0, 0, 800, 600),
        border: None,
        color: None,
        alpha: None,
        controls: vec![button, list],
        unread: Vec::new(),
    }
}

/// A `[[repeat]]` builds the same layout as its copies written out, in the
/// file's order, with their numbered tags, places, words and links; and a
/// screen finds a copy and its row by `Numbered`.
fn repeat() -> Result<String, String> {
    let repeated = r##"
layout = "probe"

[[control]]
tag = "LBL_TITLE"
kind = "label"
text = "Title"

[[repeat]]
count = 3
step = [0, 22]

[[repeat.control]]
tag = "LBL_ROW#"
kind = "label"
left = 10
top = 40
text = ["One", "Two", "Three"]

[[repeat.control]]
tag = "BTN_ROW#"
part = "probe:BTN"
left = 120
top = 40
move_to = { left = "LBL_ROW#", down = "BTN_LAST" }

[[control]]
tag = "BTN_LAST"
part = "probe:BTN"
left = 120
top = 120
"##;
    let mut written = String::from(
        "layout = \"probe\"\n\n[[control]]\ntag = \"LBL_TITLE\"\nkind = \"label\"\ntext = \"Title\"\n",
    );
    for (copy, words) in ["One", "Two", "Three"].into_iter().enumerate() {
        let top = 40 + 22 * copy;
        written += &format!(
            "\n[[control]]\ntag = \"LBL_ROW{copy}\"\nkind = \"label\"\nleft = 10\ntop = {top}\ntext = \"{words}\"\n\
             \n[[control]]\ntag = \"BTN_ROW{copy}\"\npart = \"probe:BTN\"\nleft = 120\ntop = {top}\n\
             move_to = {{ left = \"LBL_ROW{copy}\", down = \"BTN_LAST\" }}\n"
        );
    }
    written += "\n[[control]]\ntag = \"BTN_LAST\"\npart = \"probe:BTN\"\nleft = 120\ntop = 120\n";
    let (a, b) = (built(repeated, &parts())?, built(&written, &parts())?);
    let tags: Vec<&str> = a.walk().map(|control| control.tag.as_str()).collect();
    expect(
        &format!("the repeat differs from its copies written out: {tags:?}"),
        a == b,
    )?;
    expect(
        &format!("the controls are in the file's order: {tags:?}"),
        tags == [
            "LBL_TITLE",
            "LBL_ROW0",
            "BTN_ROW0",
            "LBL_ROW1",
            "BTN_ROW1",
            "LBL_ROW2",
            "BTN_ROW2",
            "BTN_LAST",
        ],
    )?;
    let grid = r##"
layout = "probe"

[[repeat]]
count = 5
columns = 2
step = [110, 40]

[[repeat.control]]
tag = "BTN_CELL#"
part = "probe:BTN"
left = 0
top = 0
"##;
    let grid = built(grid, &parts())?;
    let at = |tag: &str| grid.find(tag).map(|control| control.extent);
    expect(
        "a grid of two columns puts copy 3 in the second column of the second line",
        at("BTN_CELL3") == Some(rect(110, 40, 100, 30))
            && at("BTN_CELL4") == Some(rect(0, 80, 100, 30)),
    )?;
    let refused = [
        (
            "[[repeat]]\ncount = 2\n[[repeat.control]]\ntag = \"LBL_ROW\"\nkind = \"label\"\n",
            "a `#`",
        ),
        (
            "[[repeat]]\ncount = 2\nstep = [0, 10]\n[[repeat.control]]\ntag = \"LBL_#\"\nkind = \"label\"\n",
            "writes its `top`",
        ),
        (
            "[[repeat]]\ncount = 2\n[[repeat.control]]\ntag = \"LBL_#\"\nkind = \"label\"\ntext = [\"a\"]\n",
            "one for each of the 2 copies",
        ),
    ];
    for (body, why) in refused {
        let text = format!("layout = \"probe\"\n{body}");
        match built(&text, &parts()) {
            Err(error) if error.contains(why) => {}
            other => return Err(format!("{body:?} should be refused ({why}): {other:?}")),
        }
    }
    let labels = Numbered::new("LBL_ROW#", 10);
    let slides = Numbered::new("SLI_ROW#_KNOB", 10);
    expect(
        "Numbered names and finds the copies",
        labels.tag(7) == "LBL_ROW7"
            && labels.tags().count() == 10
            && labels.copy("lbl_row9") == Some(9)
            && labels.copy("LBL_ROW10").is_none()
            && labels.copy("LBL_ROW01").is_none()
            && labels.copy("LBL_ROW").is_none()
            && slides.copy("SLI_ROW4_KNOB") == Some(4)
            && copy_of("SLI_ROW2_KNOB", &[labels, slides]) == Some((2, 1)),
    )?;
    Ok(format!(
        "{} controls as written out, a grid of 2 columns, 3 refusals, Numbered",
        tags.len()
    ))
}

/// A copied list box made shorter and narrower keeps its row and its scroll
/// bar inside it.
fn resized_list() -> Result<String, String> {
    let gui = built(
        "layout = \"probe\"\n[[control]]\ntag = \"LB_DESC\"\npart = \"probe:LB\"\nleft = 100\ntop = 200\nwidth = 200\nheight = 56\n",
        &parts(),
    )?;
    let list = gui.find("LB_DESC").ok_or("no list")?;
    let bar = list.scrollbar.as_deref().ok_or("no scroll bar")?.extent;
    let row = list.proto.as_deref().ok_or("no row")?.extent;
    expect(
        &format!("the scroll bar follows the box: {bar:?}"),
        bar == rect(282, 200, 18, 56),
    )?;
    expect(
        &format!("the row follows the box: {row:?}"),
        row == rect(100, 200, 180, 20),
    )?;
    Ok(format!("scroll bar {bar:?}, row {row:?}"))
}

/// `frames` changes each frame the control has, under the frame's own
/// fields, and adds none.
fn frames() -> Result<String, String> {
    use fmt_odyssey::gui::Border;
    let mut parts = parts();
    parts.controls[0].border = Some(Border {
        dimension: 12,
        ..Border::default()
    });
    parts.controls[0].hilight = Some(Border {
        dimension: 12,
        ..Border::default()
    });
    let gui = built(
        "layout = \"probe\"\n[[control]]\ntag = \"BTN_ICON\"\npart = \"probe:BTN\"\nframes = { dimension = 6 }\nhilight = { inner_offset = 2 }\n",
        &parts,
    )?;
    let button = gui.find("BTN_ICON").ok_or("no button")?;
    let dimension = |border: &Option<Border>| border.as_ref().map(|border| border.dimension);
    expect(
        "frames sets the dimension of the border and the hilight, and adds no selected frame",
        dimension(&button.border) == Some(6)
            && dimension(&button.hilight) == Some(6)
            && button.hilight.as_ref().is_some_and(|b| b.inner_offset == 2)
            && button.selected.is_none(),
    )?;
    Ok("dimension 6 on the two frames it has".into())
}

/// The `.gui` fields a file sets besides the common ones reach the control.
fn gui_fields() -> Result<String, String> {
    let gui = built(
        "layout = \"probe\"\n[[control]]\ntag = \"LB_LIST\"\npart = \"probe:LB\"\ncolor = \"#ff0000\"\nalpha = 0.5\nleft_scrollbar = true\nrow_height = 40\nvalue = [3, 10]\nthumb = \"UIBIT_THUMB\"\nstart_from_left = false\nprogress = { fill = \"bar\", inner_offset_y = 2 }\n",
        &parts(),
    )?;
    let list = gui.find("LB_LIST").ok_or("no list")?;
    expect(
        "colour, opacity, scroll bar side, row height, value, thumb, direction and fill reach the control",
        list.color == Some([1.0, 0.0, 0.0])
            && list.alpha == Some(0.5)
            && list.left_scrollbar
            && list
                .proto
                .as_ref()
                .is_some_and(|row| row.extent.height == 40)
            && list.value == Some((3, 10))
            && list
                .thumb
                .as_ref()
                .is_some_and(|thumb| thumb.image == "uibit_thumb")
            && list.start_from_left == Some(false)
            && list
                .progress
                .as_ref()
                .is_some_and(|bar| bar.fill == "bar" && bar.inner_offset_y == Some(2)),
    )?;
    Ok("8 fields".into())
}

/// Every field of a control (`layout_files::FIELDS`) and of a frame table
/// (`layout_files::BORDER_FIELDS`) is named in docs/UI-LAYOUTS.md, "The
/// fields of a control", so a new field cannot be left out of the docs.
fn documented() -> Result<String, String> {
    use crate::layout_files::{BORDER_FIELDS, FIELDS};
    let path = crate::catalogue::root().join("docs/UI-LAYOUTS.md");
    let text =
        std::fs::read_to_string(&path).map_err(|error| crate::catalogue::why(&path, error))?;
    let section = (text.split("### The fields of a control").nth(1))
        .and_then(|rest| rest.split("\n### ").next())
        .ok_or("docs/UI-LAYOUTS.md has no section \"The fields of a control\"")?;
    let names = (FIELDS.iter().map(|field| field.name)).chain(BORDER_FIELDS);
    let missing: Vec<&str> = names
        .filter(|name| {
            !section.contains(&format!("`{name}`")) && !section.contains(&format!("`{name} "))
        })
        .collect();
    expect(
        &format!("every field is named in the docs, but not {missing:?}"),
        missing.is_empty(),
    )?;
    Ok(format!(
        "{} fields of a control and {} of a frame",
        FIELDS.len(),
        BORDER_FIELDS.len()
    ))
}

/// The tokens file of the checkout reads, and copies of it with one token
/// of kjk's own types broken are refused, each with an error that names the
/// token.
fn token_types() -> Result<String, String> {
    let path = crate::catalogue::root().join("data/ui/tokens.json");
    let text =
        std::fs::read_to_string(&path).map_err(|error| crate::catalogue::why(&path, error))?;
    Tokens::parse(&text)?;
    let json: serde_json::Value = serde_json::from_str(&text).map_err(|error| error.to_string())?;
    let broken: [(&str, &str, &str, serde_json::Value); 7] = [
        (
            "texture",
            "arrow-minus",
            "/$extensions/com.kjk.texture/texture",
            "UIBIT_ARROW".into(),
        ),
        (
            "texture",
            "arrow-plus",
            "/$value",
            "uibit_arrowneg_p".into(),
        ),
        (
            "border",
            "rim",
            "/$extensions/com.kjk.nineSlice/width",
            0.into(),
        ),
        (
            "border",
            "rim",
            "/$extensions/com.kjk.nineSlice/corner",
            serde_json::Value::Null,
        ),
        (
            "border",
            "rim",
            "/$extensions/com.kjk.nineSlice/edge",
            "uibit_brdr_16we_far_too_long".into(),
        ),
        ("sound", "quest-new", "/$extensions", serde_json::json!({})),
        (
            "sound",
            "quest-complete",
            "/$extensions/com.kjk.sound/sound",
            7.into(),
        ),
    ];
    for (group, key, field, value) in &broken {
        let mut copy = json.clone();
        let place = copy
            .pointer_mut(&format!("/{group}/{key}{field}"))
            .ok_or(format!("tokens.json has no {group}.{key}{field}"))?;
        *place = value.clone();
        let name = format!("{group}.{key}");
        match Tokens::parse(&copy.to_string()) {
            Ok(_) => return Err(format!("{name} with {field} set to {value} was read")),
            Err(why) if !why.contains(&name) => {
                return Err(format!("{name} with {field} set to {value}: {why}"));
            }
            Err(_) => {}
        }
    }
    let own = crate::token_types::all(&json)?;
    Ok(format!(
        "{} tokens of kjk's own types read, {} broken copies refused",
        own.len(),
        broken.len()
    ))
}
