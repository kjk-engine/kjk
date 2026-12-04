//! What kjk's own layout files give a control besides KOTOR's fields
//! (docs/UI-LAYOUTS.md, "The fields of a control"), the sizes of words, and
//! the registry of screens.

use std::sync::Arc;

use asset_odyssey::font::Font;
use fmt_odyssey::gui::{Control, Gui, Kind, Own, Rect, Text};
use fmt_odyssey::txi::Txi;

use super::formats::GRID;
use super::menus::keys;
use super::paint::Fake;
use super::{Check, check, expect};
use crate::draw::{DrawList, Mark, Sizing, TextureId, Textures};
use crate::edit::EditBox;
use crate::intent::Intent;
use crate::layout_files::{Tokens, parse, standalone_gui};
use crate::screen::{Screen, ScreenId, Stack};
use crate::skin::Source;
use crate::vm::ViewModel;

pub fn all() -> Vec<Check> {
    vec![
        check("layout_own_fields", own_fields()),
        check("text_size_sharp", text_size()),
        check("lit_prompt_hint", lit_prompt_hint()),
        check("screen_registry", registry()),
        check("story_steps", story_steps()),
    ]
}

fn built(text: &str) -> Result<Gui, String> {
    let tokens = Tokens::read()?;
    let file = parse("probe.toml", text, &tokens)?;
    standalone_gui(
        "probe.toml",
        &file,
        &tokens,
        &mut |_| Err("no parts".into()),
    )
}

/// The fields are read and numbered in a repeat, and a wrong one is
/// refused with its reason.
fn own_fields() -> Result<String, String> {
    let gui = built(
        r##"
layout = "probe"

[[control]]
tag = "EDIT"
kind = "label"
font = "fnt_d16x16"
hint = "Search"
hint_color = "#808080"
pulse = false

[[control]]
tag = "LBL_PAD"
kind = "label"
prompt = "LeftTrigger"

[[repeat]]
count = 2
step = [0, 20]

[[repeat.control]]
tag = "SLI_ROW#"
kind = "slider"
top = 10

[[repeat.control]]
tag = "LBL_BAND#"
kind = "label"
top = 10
text = "Row"
text_size = 1.5
lit_by = ["SLI_ROW#", "EDIT"]
lit_as = "chosen"
"##,
    )?;
    let own = |tag: &str| gui.find(tag).map(|control| control.own.clone());
    let band = own("LBL_BAND1").ok_or("no LBL_BAND1")?;
    expect(
        "the band's own fields",
        band.lit_by == ["SLI_ROW1", "EDIT"] && band.lit_as_chosen && band.text_size == Some(1.5),
    )?;
    let edit = own("EDIT").ok_or("no EDIT")?;
    expect(
        "the edit box's hint and pulse",
        edit.hint.as_deref() == Some(b"Search".as_slice())
            && edit.hint_color == Some([128.0 / 255.0; 3])
            && edit.pulse == Some(false),
    )?;
    expect(
        "the pad prompt",
        own("LBL_PAD").and_then(|own| own.prompt).as_deref() == Some("LeftTrigger"),
    )?;
    let control = |fields: &str| {
        format!("layout = \"probe\"\n[[control]]\ntag = \"A\"\nkind = \"label\"\n{fields}\n")
    };
    for (fields, why) in [
        ("text_size = 9", "text_size"),
        ("prompt = \"Bogus\"", "names no pad button"),
        ("lit_by = \"NOWHERE\"", "lit_by names NOWHERE"),
        ("lit_as = \"glowing\"", "focused or chosen"),
    ] {
        match built(&control(fields)) {
            Err(error) if error.contains(why) => {}
            Err(error) => return Err(format!("{fields}: refused as {error}")),
            Ok(_) => return Err(format!("{fields}: not refused")),
        }
    }
    Ok("read, numbered and refused as written".into())
}

/// Textures whose one font is drawn at the sizing's text size, as the
/// game's assets draw it. Its "b" sheet is twice the "a" sheet's size.
struct Sized {
    sizing: Sizing,
    font: Font,
}

impl Textures for Sized {
    fn texture(&mut self, _: Source, _: &str) -> Option<TextureId> {
        Some(TextureId(1))
    }

    fn size(&self, _: TextureId) -> (u32, u32) {
        (32, 32)
    }

    fn additive(&self, _: TextureId) -> bool {
        false
    }

    fn font(&mut self, _: Source, _: &str) -> Option<(TextureId, Arc<Font>)> {
        let sheet = if self.sizing.suffix == Some('b') {
            2.0
        } else {
            1.0
        };
        let id = TextureId(sheet as u32);
        Some((id, Arc::new(self.font.scaled(self.sizing.text * sheet))))
    }

    fn text(&self, _: Source, _: u32) -> Option<Vec<u8>> {
        None
    }

    fn sizing(&self) -> Sizing {
        self.sizing
    }

    fn set_sizing(&mut self, sizing: Sizing) {
        self.sizing = sizing;
    }
}

/// A size of words is a whole number of the display's pixels tall, and a
/// font drawn above its size where the small sheet is read is read from the
/// large one. The textures' sizing is as it was after.
fn text_size() -> Result<String, String> {
    let font = Font::from_txi("grid", &Txi::parse(GRID.as_bytes()), 32, 32)
        .map_err(|error| format!("the test font: {error:?}"))?;
    let sizing = Sizing {
        text: 1.0 / 1.5,
        pixel: 1.0 / 1.5,
        suffix: Some('a'),
        scale: 1.0,
    };
    let mut textures = Sized { sizing, font };
    let own = textures
        .font(Source::Skin, "grid")
        .ok_or("no font")?
        .1
        .height;
    let mut detail = Vec::new();
    for size in [1.3, 1.5, 2.0, 0.8] {
        let (id, drawn) = crate::paint::font_at(&mut textures, Source::Skin, "grid", size)
            .ok_or("no sized font")?;
        let physical = drawn.height / sizing.pixel;
        expect(
            &format!("size {size}: {physical} physical pixels tall"),
            (physical - physical.round()).abs() < 1e-3
                && (drawn.height - own * size).abs() <= sizing.pixel / 2.0 + 1e-3,
        )?;
        let large = id == TextureId(2);
        expect(
            &format!("size {size}: the large sheet read {large}"),
            large == (size > 1.0),
        )?;
        expect("the sizing put back", textures.sizing == sizing)?;
        detail.push(format!("{size}: {physical} px"));
    }
    Ok(detail.join(", "))
}

/// A screen of one edit box, as the stack drives it.
struct Typing {
    edit: EditBox,
}

impl Screen for Typing {
    fn id(&self) -> ScreenId {
        ScreenId("typing")
    }

    fn layout(&self) -> &str {
        "probe_own"
    }

    fn press(&mut self, _: &str, _: &ViewModel, _: &mut Vec<Intent>) {}

    fn edit(&mut self, tag: &str) -> Option<&mut EditBox> {
        (tag == "EDIT").then_some(&mut self.edit)
    }

    fn typing(&self) -> Option<&str> {
        Some("EDIT")
    }

    fn first_focus(&self) -> Option<&str> {
        Some("EDIT")
    }
}

fn own_layout() -> Gui {
    let label = |tag: &str, top: i32, own: Own| Control {
        kind: Kind::Label,
        id: top,
        tag: tag.into(),
        parent: -1,
        extent: Rect {
            left: 10,
            top,
            width: 200,
            height: 20,
        },
        text: Some(Text {
            font: "grid".into(),
            ..Text::default()
        }),
        own,
        ..Control::default()
    };
    let edit = Control {
        kind: Kind::Button,
        ..label(
            "EDIT",
            0,
            Own {
                hint: Some(b"Search".to_vec()),
                ..Own::default()
            },
        )
    };
    Gui {
        tag: "probe_own".into(),
        extent: Rect {
            left: 0,
            top: 0,
            width: 800,
            height: 600,
        },
        border: None,
        color: None,
        alpha: None,
        controls: vec![
            edit,
            label(
                "LBL_FRAME",
                30,
                Own {
                    lit_by: vec!["EDIT".into()],
                    ..Own::default()
                },
            ),
            label(
                "LBL_DARK",
                60,
                Own {
                    lit_by: vec!["NOT_FOCUSED".into()],
                    ..Own::default()
                },
            ),
            label(
                "LBL_PAD",
                90,
                Own {
                    prompt: Some("LeftTrigger".into()),
                    ..Own::default()
                },
            ),
        ],
        unread: Vec::new(),
    }
}

fn typing(_: &str, _: &ViewModel) -> Option<Box<dyn Screen>> {
    Some(Box::new(Typing {
        edit: EditBox::new(20),
    }))
}

/// The stack lights a control by another's focus, shows a pad's button only
/// while a pad plays, and shows an empty edit box's hint.
fn lit_prompt_hint() -> Result<String, String> {
    let mut assets = Fake::new();
    assets.layouts.insert("probe_own", own_layout());
    let mut stack = Stack::new(typing);
    stack.mark_controls();
    let mouse = ViewModel::default();
    stack.open("typing", &mouse);
    let drawn = |stack: &mut Stack, assets: &mut Fake, vm: &ViewModel| -> DrawList {
        let frame = stack.step(assets, vm, &keys(&[]));
        frame
            .layers
            .last()
            .cloned()
            .unwrap_or_else(DrawList::default)
    };
    let mark = |list: &DrawList, tag: &str| -> Option<Mark> {
        list.marks.iter().find(|mark| mark.tag == tag).cloned()
    };
    let said = |mark: &Mark| -> Vec<String> {
        (mark.words.iter())
            .map(|words| String::from_utf8_lossy(&words.bytes).into_owned())
            .collect()
    };
    let list = drawn(&mut stack, &mut assets, &mouse);
    expect(
        "the frame lit by the edit box's focus",
        mark(&list, "LBL_FRAME").is_some_and(|mark| mark.focused),
    )?;
    expect(
        "the frame lit by another control is not lit",
        mark(&list, "LBL_DARK").is_some_and(|mark| !mark.focused),
    )?;
    expect(
        "no pad button with the mouse",
        mark(&list, "LBL_PAD").is_none(),
    )?;
    let edit = mark(&list, "EDIT").ok_or("no edit box drawn")?;
    expect(
        &format!("the empty box's hint shown ({:?})", said(&edit)),
        said(&edit).iter().any(|words| words == "Search"),
    )?;
    let pad = ViewModel {
        pad_playing: true,
        pad_kind: "playstation".into(),
        ..ViewModel::default()
    };
    let list = drawn(&mut stack, &mut assets, &pad);
    let shown = mark(&list, "LBL_PAD").ok_or("no pad button with a pad")?;
    let pictures: Vec<String> = (list.quads.iter())
        .filter(|quad| {
            let [x, y, ..] = quad.rect;
            x >= shown.rect[0] && y >= shown.rect[1] && y < shown.rect[1] + shown.rect[3]
        })
        .filter_map(|quad| assets.named(quad.texture))
        .collect();
    expect(
        &format!("the pad's own button drawn ({pictures:?})"),
        pictures.contains(&crate::icons::pad_texture("playstation", "LeftTrigger")),
    )?;
    stack.step(
        &mut assets,
        &mouse,
        &crate::input::UiInput {
            text: "ab".into(),
            ..keys(&[])
        },
    );
    let list = drawn(&mut stack, &mut assets, &mouse);
    let edit = mark(&list, "EDIT").ok_or("no edit box drawn")?;
    expect(
        &format!("no hint over typed words ({:?})", said(&edit)),
        !said(&edit).iter().any(|words| words == "Search"),
    )?;
    Ok("lit, prompted and hinted".into())
}

/// Every screen is registered once, opens by its name as the table says,
/// and asks the game for the stand-ins it needs. The options pages are
/// registered too. A screen's stand-ins and a step that needs the game ask
/// a `Source`, here one that records what it was asked.
fn registry() -> Result<String, String> {
    use crate::screens::{SCREENS, open, registered};
    let mut names: Vec<&str> = SCREENS.iter().map(|screen| screen.name).collect();
    names.sort();
    let count = names.len();
    names.dedup();
    expect("no screen registered twice", names.len() == count)?;
    let vm = ViewModel::default();
    for name in [
        "main_menu",
        "inventory",
        "inventory:0",
        "pages",
        "solo",
        "options",
        crate::feedback::PAGE,
    ] {
        expect(
            &format!("{name} opens"),
            registered(name).is_some() && open(name, &vm).is_some(),
        )?;
    }
    expect(
        "a screen of one name takes no words after it",
        open("main_menu:extra", &vm).is_none() && open("options:extra", &vm).is_none(),
    )?;
    expect(
        "an unknown screen opens nothing",
        open("nowhere", &vm).is_none(),
    )?;
    let asks = |name: &str| -> Result<Vec<String>, String> {
        let mut source = Asked::default();
        crate::screens::stand_in(name, &mut source, &mut ViewModel::default())?;
        Ok(source.asked)
    };
    expect(
        "character creation and level up get its tables",
        asks("chargen:solo")? == ["chargen"] && asks("levelup")? == ["chargen"],
    )?;
    expect(
        "the lab station is the chemical workbench",
        asks("chemical")? == ["workbench lab"] && asks("workbench")? == ["workbench"],
    )?;
    expect(
        "the main menu asks for nothing",
        asks("main_menu")?.is_empty(),
    )?;
    let mut source = Asked::default();
    let mut vm = ViewModel::default();
    crate::screens::stand_in("pazaak_game", &mut source, &mut vm)?;
    expect(
        "the pazaak table is filled beside its screen",
        source.asked.is_empty() && vm.pazaak.is_some(),
    )?;
    Ok(format!("{count} screens"))
}

/// Every form of `catalogue::STEPS` reads a step written with it and
/// writes the step back the same. A step of no form is refused with the
/// forms of its verb. A step that needs the game asks the stage's source,
/// and `level CLASS N` asks it before the screen opens.
fn story_steps() -> Result<String, String> {
    use crate::catalogue::{STEPS, Stage, Step};
    let sample = |token: &str| match token {
        "N" | "CLASS" => "3".to_string(),
        "X" | "Y" | "NOTCHES" => "-1.5".to_string(),
        "SECONDS" => "0.25".to_string(),
        "TEXT" => "two words".to_string(),
        place if place.chars().all(|ch| ch.is_ascii_uppercase()) => "BTN_OK".to_string(),
        choices => choices
            .split('|')
            .next_back()
            .unwrap_or(choices)
            .to_string(),
    };
    for form in STEPS {
        let text: Vec<String> = form.form.split(' ').map(sample).collect();
        let text = text.join(" ");
        let step: Step = text.parse()?;
        expect(&format!("{text} is written back"), step.to_string() == text)?;
    }
    let refused = "row BTN_OK many"
        .parse::<Step>()
        .err()
        .unwrap_or_else(String::new);
    expect(
        &format!("a bad row is refused with its form: {refused}"),
        refused.contains("`row TAG N`"),
    )?;
    expect(
        "a wait below 0 is refused",
        "wait -1".parse::<Step>().is_err(),
    )?;
    let mut source = Asked::default();
    let mut vm = ViewModel::default();
    let mut stack = Stack::new(crate::screens::open);
    let quiet = crate::input::UiInput::default();
    let (mut pointer, mut settings, mut photo) = ([0.0; 2], 0, None);
    let mut pad = crate::icons::Kind::Xbox;
    for text in ["lobby guest", "banner ready", "photo on", "pad deck"] {
        let step: Step = text.parse()?;
        step.take(&mut Stage {
            source: &mut source,
            vm: &mut vm,
            stack: &mut stack,
            quiet: &quiet,
            pointer: &mut pointer,
            settings: &mut settings,
            photo: &mut photo,
            pad: &mut pad,
        })?;
    }
    expect(
        &format!("the steps asked the source {:?}", source.asked),
        source.asked == ["lobby Guest", "banner Ready", "photo", "pad deck"]
            && vm.lobby.is_some()
            && photo.is_some()
            && pad == crate::icons::Kind::Deck
            && vm.pad_playing,
    )?;
    let level: Step = "level 3 4".parse()?;
    level.before(&mut source, &mut vm)?;
    expect(
        "level asks before the screen opens",
        source
            .asked
            .last()
            .is_some_and(|asked| asked == "level 3 4"),
    )?;
    Ok(format!("{} forms", STEPS.len()))
}

/// A `catalogue::Source` that records what it is asked, and gives empty
/// stand-ins.
#[derive(Default)]
pub(super) struct Asked {
    pub(super) asked: Vec<String>,
    assets: Option<Fake>,
}

impl Asked {
    fn ask<T: Default>(&mut self, what: &str) -> T {
        self.asked.push(what.to_string());
        T::default()
    }
}

impl crate::catalogue::Source for Asked {
    fn assets(&mut self) -> &mut dyn crate::assets::Assets {
        self.assets.get_or_insert_with(Fake::new)
    }

    fn game(&self) -> vfs::Game {
        vfs::Game::Kotor2
    }

    fn item(&mut self, template: &str) -> Option<crate::assets::ItemLook> {
        self.asked.push(format!("item {template}"));
        None
    }

    fn chargen(&mut self) -> crate::vm::ChargenView {
        self.ask("chargen")
    }

    fn workbench(&mut self, lab: bool) -> crate::vm::WorkbenchView {
        self.ask(if lab { "workbench lab" } else { "workbench" })
    }

    fn member(&mut self) -> crate::vm::CharacterView {
        self.ask("member")
    }

    fn stances(&mut self) -> Vec<(String, String)> {
        self.ask("stances")
    }

    fn stance_title(&mut self, folder: &str) -> String {
        self.ask(&format!("stance {folder}"))
    }

    fn credits(&mut self) -> Vec<Vec<u8>> {
        self.ask("credits")
    }

    fn displays(&mut self) -> Vec<crate::vm::DisplayChoice> {
        self.ask("displays")
    }

    fn party(&mut self, all: bool) -> crate::vm::PartySelectionView {
        self.ask(if all { "party all" } else { "party" })
    }

    fn lobby(&mut self, lobby: &crate::catalogue::Lobby) -> Result<crate::vm::LobbyView, String> {
        Ok(self.ask(&format!("lobby {lobby:?}")))
    }

    fn duel_bars(&mut self) -> Vec<crate::vm::OverheadView> {
        self.ask("duel bars")
    }

    fn requests(&mut self, _: Option<crate::icons::Kind>) -> crate::vm::RequestsView {
        self.ask("requests")
    }

    fn banner(&mut self, banner: crate::catalogue::Banner) -> String {
        self.ask(&format!("banner {banner:?}"))
    }

    fn photo_lines(&mut self, _: Option<crate::icons::Kind>) -> crate::screens::photo::Lines {
        self.asked.push("photo".into());
        crate::screens::photo::Lines {
            words: [Vec::new(), Vec::new()],
            alpha: 1.0,
        }
    }

    fn pad_names(&mut self, kind: crate::icons::Kind) -> Result<Vec<(String, String)>, String> {
        Ok(self.ask(&format!("pad {}", kind.key())))
    }

    fn level(&mut self, _: &mut ViewModel, class: u8, level: u8) -> Result<(), String> {
        self.asked.push(format!("level {class} {level}"));
        Ok(())
    }
}
