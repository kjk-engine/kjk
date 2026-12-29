//! A screen opened on stand-in data, or on a capture of play, and taken
//! through a story's steps (`kjk gui screen --step`, docs/UI-CATALOGUE.md).
//! The shell's catalogue verbs draw what this stages, and the in-game
//! catalogue shows it.

use ui::assets::GuiAssets;
use ui::catalogue::{Banner, Lobby, Size, Stage, Step};
use ui::icons::Kind;
use ui::over_play::Shown;
use ui::render::Render;
use vfs::{Discovery, Game};

/// What a story stages on one game: the screen as `crate::screens::open` names it
/// (or `ui::catalogue::PLAY`), the steps taken on it, the session's error
/// the message screen shows, and the capture of play it starts from
/// (`data/ui/captures`) instead of stand-ins.
pub struct Scene {
    pub game: Game,
    pub screen: String,
    pub steps: Vec<Step>,
    pub error: Option<String>,
    pub capture: Option<String>,
}

impl Scene {
    /// `story` on `game`, played with `input` at `size`: the input's own
    /// steps (`Input::steps`) and then the story's, from the story's
    /// capture for that game and input or from stand-ins. It fails when the
    /// story is not drawn so (`Story::capture_for`).
    pub fn of(
        story: &ui::catalogue::Story,
        game: Game,
        input: ui::catalogue::Input,
        size: Size,
    ) -> Result<Scene, String> {
        let capture = story.capture_for(game, input).ok_or(format!(
            "{}: no capture on {} with the {}",
            story.name,
            game.key(),
            input.name()
        ))?;
        let mut steps = input.steps(size);
        steps.extend(story.steps.iter().cloned());
        Ok(Scene {
            game,
            screen: story.screen.clone(),
            steps,
            error: story.error.clone(),
            capture: capture.map(str::to_string),
        })
    }
}

/// A screen as a story left it: the stack it is open in, the view model
/// it is drawn from, and the assets it draws with.
pub struct Staged {
    scene: Scene,
    size: Size,
    assets: GuiAssets,
    vm: ui::vm::ViewModel,
    stack: ui::screen::Stack,
    /// A frame of input with nothing pressed, in the stack's window.
    quiet: ui::input::UiInput,
    /// Where the pointer is: the window's middle until `point` moves it.
    pointer: [f32; 2],
    /// How many times a step changed `vm.settings`. What is drawn over
    /// play keeps its pictures until this changes
    /// (`ui::hud_layer::Frame::settings`).
    settings: u32,
    /// What is drawn over play, for the story screen `play`
    /// (`ui::catalogue::PLAY`).
    over: Option<ui::over_play::OverPlay>,
    /// Photo mode's corner lines, after the step `photo on`.
    photo: Option<ui::screens::photo::Lines>,
    /// The kind of pad the step `pad` played with.
    pad: Kind,
}

/// A staged frame after the owner's input: its layers, and what the screens
/// made of the input.
pub struct Live {
    pub shown: Vec<Shown>,
    pub sounds: Vec<ui::intent::GuiSound>,
    pub intents: Vec<ui::intent::Intent>,
    pub refusals: Vec<String>,
}

/// `scene` opened as play opens it, in a window of `size`, and its steps
/// taken in turn.
pub fn stage(discovery: &Discovery, scene: Scene, size: Size) -> Result<Staged, String> {
    stage_with(None, discovery, scene, size)
}

/// `stage`, with the assets of the games in `kept` used again, when it
/// has them for the scene's game.
pub fn stage_with(
    kept: Option<&mut Kept>,
    discovery: &Discovery,
    scene: Scene,
    size: Size,
) -> Result<Staged, String> {
    let steps = scene.steps.clone();
    let mut kept = kept;
    let mut staged = Staged::open_with(kept.as_deref_mut(), discovery, scene, size)?;
    for step in &steps {
        if let Err(why) = staged.step(discovery, step) {
            if let Some(kept) = kept {
                kept.keep(staged);
            }
            return Err(why);
        }
    }
    Ok(staged)
}

/// The assets of each game that a program staging many stories keeps
/// between them, so that a story of a game it has shown before does not
/// load them again: their textures, fonts, tables and the items looked up.
/// The staged screen in use owns its assets. `Kept::reclaim` takes them
/// back from it, before the next story is staged.
#[derive(Default)]
pub struct Kept {
    spare: std::collections::HashMap<Game, GuiAssets>,
}

impl Kept {
    /// The assets of `staged` taken into the keep, for the next staging to
    /// use. Until `staged` is replaced, or `restore`d, it draws with empty
    /// assets of its game.
    pub fn reclaim(&mut self, discovery: &Discovery, staged: &mut Staged) -> Result<(), String> {
        let install = crate::installs::open(discovery, staged.scene.game)?;
        let empty = GuiAssets::with(
            staged.scene.game,
            install.index.clone(),
            install.base()?.clone(),
        );
        let assets = std::mem::replace(&mut staged.assets, empty);
        self.spare.insert(staged.scene.game, assets);
        Ok(())
    }

    /// The assets of `staged`, which failed to stage, taken into the keep.
    pub fn keep(&mut self, staged: Staged) {
        self.spare.insert(staged.scene.game, staged.assets);
    }

    /// The assets `reclaim` took from `staged` given back to it, when
    /// staging the next story failed.
    pub fn restore(&mut self, staged: &mut Staged) {
        if let Some(assets) = self.spare.remove(&staged.scene.game) {
            staged.assets = assets;
        }
    }
}

/// The index of `game`'s talk table (`ui::catalogue::TalkIndex`), made once
/// for the program: it takes about as long as a story's whole staging.
fn talk_index(game: Game, tlk: &fmt_odyssey::tlk::Tlk) -> std::sync::Arc<ui::catalogue::TalkIndex> {
    use std::sync::{Arc, Mutex, OnceLock};
    static INDEXES: OnceLock<
        Mutex<std::collections::HashMap<Game, Arc<ui::catalogue::TalkIndex>>>,
    > = OnceLock::new();
    let mut indexes = INDEXES
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    indexes
        .entry(game)
        .or_insert_with(|| Arc::new(ui::catalogue::TalkIndex::new(tlk)))
        .clone()
}

impl Staged {
    /// The party selection's stand-in companions given their bodies, which
    /// the in-game catalogue's 3D view draws. `kjk gui story` does not call
    /// this, because its pictures show a 3D view as a white box, and the
    /// party screen shows none without a body.
    pub fn name_models(&mut self) {
        let roster = stand_in_roster(self.scene.game, true);
        let Some(party) = self.vm.party_selection.as_mut() else {
            return;
        };
        for (npc, template) in roster {
            let Some(Some(companion)) = party.companions.get_mut(usize::from(npc)) else {
                continue;
            };
            if companion.appearance.is_none() {
                companion.appearance = self.assets.appearance_of(template);
                companion.armour = self.assets.armour_of(template);
            }
        }
    }

    /// The screen opened, before any step but `level`, which sets the
    /// member before the screen opens. The view model is that of the
    /// scene's capture, or else what the game fills for the screen
    /// (character creation's choices, the session's error for `message`).
    pub fn open(discovery: &Discovery, scene: Scene, size: Size) -> Result<Staged, String> {
        Staged::open_with(None, discovery, scene, size)
    }

    /// `open`, with the assets of the scene's game that `kept` holds used
    /// again.
    pub fn open_with(
        kept: Option<&mut Kept>,
        discovery: &Discovery,
        scene: Scene,
        size: Size,
    ) -> Result<Staged, String> {
        let game = scene.game;
        // The data as play opens it: KOTOR 1's with KOTOR 2's powers and
        // feats lent.
        let mut kept = kept;
        let kept_assets = kept
            .as_deref_mut()
            .and_then(|kept| kept.spare.remove(&game));
        let mut assets = match kept_assets {
            Some(assets) => assets,
            None => {
                let install = crate::installs::open(discovery, game)?;
                let assets = GuiAssets::with(game, install.index.clone(), install.base()?.clone());
                crate::screens::skinned(assets, discovery)?
            }
        };
        // A story that fails to open gives the assets back to the keep.
        let opened = (|| -> Result<_, String> {
            let vm = match &scene.capture {
                Some(name) => {
                    let tlk = assets
                        .talk()
                        .ok_or("no talk table to read a capture's words from")?;
                    let index = talk_index(game, tlk);
                    let talk = ui::catalogue::TalkTable::with(tlk, &index);
                    ui::catalogue::read_capture(&ui::catalogue::captures(), name, &talk)?.view
                }
                None => stand_ins(discovery, &scene, &mut assets)?,
            };
            let mut vm = vm;
            // A capture keeps no window modes, because they belong to the
            // machine and not to the moment of play. The stand-ins' modes
            // are shown instead.
            if vm.displays.is_empty() {
                vm.displays = stand_in_displays();
            }
            vm.settings
                .entry(ui::layout_files::OVERRIDES.to_string())
                .or_insert_with(|| "true".to_string());
            let mut stack = ui::screen::Stack::new(ui::screens::open);
            // The campaign's palette, as the game sets it (`UiViewPlugin`).
            stack.palette = ui::paint::Palette::of(assets.game);
            stack.mark_controls();
            let play = scene.screen == ui::catalogue::PLAY;
            if !play && !stack.open(&scene.screen, &vm) {
                return Err(format!("{}: no such screen", scene.screen));
            }
            let window = size.window();
            let quiet = ui::input::UiInput {
                window,
                scale_factor: size.factor,
                dt: 0.016,
                ..ui::input::UiInput::default()
            };
            let first = stack.step(&mut assets, &vm, &quiet);
            if !play && stack.screens().next().is_none() && !first.refusals.is_empty() {
                return Err(format!("{}: {}", scene.screen, first.refusals.join("; ")));
            }
            Ok((vm, stack, quiet, window, play))
        })();
        let (vm, stack, quiet, window, play) = match opened {
            Ok(opened) => opened,
            Err(why) => {
                if let Some(kept) = kept {
                    kept.spare.insert(game, assets);
                }
                return Err(why);
            }
        };
        Ok(Staged {
            scene,
            size,
            assets,
            vm,
            stack,
            quiet,
            pointer: [window.0 / 2.0, window.1 / 2.0],
            settings: 0,
            over: play.then(ui::over_play::OverPlay::default),
            photo: None,
            pad: Kind::Xbox,
        })
    }

    /// The frame as it stands, drawn at the scene's size, with what Back
    /// does on its top screen. Back is taken last, so the stack is left
    /// as Back left it.
    pub fn render(&mut self) -> Render<'_> {
        let layers = self.frame();
        let scene = &self.scene;
        let mut shown = serde_json::json!({
            "game": scene.game.key(),
            "screen": scene.screen,
            "steps": scene.steps.iter().map(ToString::to_string).collect::<Vec<_>>(),
            "scale_factor": self.size.factor,
        });
        if let Some(capture) = &scene.capture {
            shown["capture"] = capture.as_str().into();
        }
        Render::stacked(
            &mut self.assets,
            (&mut self.stack, &self.vm, &self.quiet),
            layers,
            shown,
            self.size.pixels,
        )
    }

    pub fn game(&self) -> Game {
        self.scene.game
    }

    pub fn stack(&self) -> &ui::screen::Stack {
        &self.stack
    }

    /// The stack, to drive by hand, and the view model it draws from.
    pub fn stack_mut(&mut self) -> (&mut ui::screen::Stack, &ui::vm::ViewModel) {
        (&mut self.stack, &self.vm)
    }

    pub fn vm(&self) -> &ui::vm::ViewModel {
        &self.vm
    }

    /// The view model, for a driver that keeps it up to date itself.
    pub fn vm_mut(&mut self) -> &mut ui::vm::ViewModel {
        &mut self.vm
    }

    /// The frame as it stands, drawn at the scene's size. Back is not
    /// taken, so the stack is left as it is.
    pub fn shot(&mut self) -> Render<'_> {
        let layers = self.quiet_frame().shown;
        let links = self.stack.focus_links(&self.vm);
        let focus = self.stack.focused().map(str::to_string);
        Render::unstacked(
            &self.assets,
            layers,
            serde_json::json!({ "game": self.scene.game.key() }),
            self.size.pixels,
            (links, focus),
        )
    }

    pub fn assets(&self) -> &GuiAssets {
        &self.assets
    }

    pub fn assets_mut(&mut self) -> &mut GuiAssets {
        &mut self.assets
    }

    /// Whether the scene is the story screen `play`, what is drawn over
    /// play.
    pub fn is_play(&self) -> bool {
        self.over.is_some()
    }

    /// The control tree of `layers`, a frame of this stack that `live`
    /// drew, as `shown` names it. Back is not taken, so the stack is left
    /// as it is.
    pub fn tree(&self, layers: Vec<Shown>, shown: serde_json::Value) -> serde_json::Value {
        let links = self.stack.focus_links(&self.vm);
        let focus = self.stack.focused().map(str::to_string);
        Render::unstacked(
            &self.assets,
            layers,
            shown,
            self.size.pixels,
            (links, focus),
        )
        .tree()
    }

    /// The setting `key` set to `value` in the view model, which draws
    /// what stands over play again.
    pub fn set_setting(&mut self, key: &str, value: String) {
        self.vm.settings.insert(key.to_string(), value);
        self.settings += 1;
    }

    /// The frame as it stands, bottom layer first. What a screen refused
    /// to draw is printed.
    pub fn frame(&mut self) -> Vec<Shown> {
        let frame = self.quiet_frame();
        for why in &frame.refusals {
            outln!("refused: {why}");
        }
        frame.shown
    }

    /// The frame after a frame of input with nothing pressed.
    pub fn quiet_frame(&mut self) -> Live {
        let quiet = self.quiet.clone();
        self.live(&quiet)
    }

    /// The stack's window changed to the one of `size`. The pointer keeps
    /// its place relative to the window.
    pub fn set_size(&mut self, size: Size) {
        let (old, new) = (self.size.window(), size.window());
        self.pointer = [
            self.pointer[0] * new.0 / old.0,
            self.pointer[1] * new.1 / old.1,
        ];
        self.quiet.window = new;
        self.quiet.scale_factor = size.factor;
        self.size = size;
    }

    /// The frame after `input`, which the catalogue in the game gives it
    /// (what the owner's mouse, keys and pad did, in the stack's window),
    /// as a frame of play stacks it (`ui::over_play::OverPlay::compose`):
    /// what is drawn over play, the screens of the stack and what stands
    /// over them.
    pub fn live(&mut self, input: &ui::input::UiInput) -> Live {
        let frame = self.stack.step(&mut self.assets, &self.vm, input);
        let screens = self.stack.screens().zip(self.stack.layouts());
        let screens = (screens.zip(frame.layers))
            .map(|((screen, layout), list)| Shown {
                role: ui::over_play::LayerRole::Screen,
                screen: screen.0.to_string(),
                layout: layout.to_string(),
                list,
            })
            .collect();
        let shown = match self.over.as_mut() {
            None => screens,
            Some(over) => {
                let mut drawing = ui::hud_layer::Frame {
                    assets: &mut self.assets,
                    vm: &self.vm,
                    brush: self.stack.brush(),
                    scale_factor: input.scale_factor,
                    settings: self.settings,
                };
                let state = ui::over_play::PlayState {
                    talking: self.vm.dialog.is_some(),
                    photo: self.photo.as_ref(),
                    corner: ui::draw::kjk_option(&self.vm.settings, ui::draw::CORNER_NOTICES),
                    clock: self.stack.clock(),
                    ..ui::over_play::PlayState::default()
                };
                over.compose(&mut drawing, input.window, state, screens)
                    .layers
            }
        };
        Live {
            shown,
            sounds: frame.sounds,
            intents: frame.intents,
            refusals: frame.refusals,
        }
    }

    /// `step` taken, and a quiet frame after it. A raw press and a screen
    /// move print the intents they raised, and a screen move prints where
    /// it left the focus.
    pub fn step(&mut self, discovery: &Discovery, step: &Step) -> Result<(), String> {
        let Staged {
            assets,
            vm,
            stack,
            quiet,
            pointer,
            settings,
            photo,
            pad,
            ..
        } = self;
        let mut source = Known { discovery, assets };
        let fed = step.take(&mut Stage {
            source: &mut source,
            vm,
            stack,
            quiet,
            pointer,
            settings,
            photo,
            pad,
        })?;
        let (assets, quiet) = (source.assets, &*quiet);
        if let Some(fed) = fed {
            let frame = stack.step(assets, vm, &fed);
            if matches!(step.verb(), "raw" | "key") {
                for intent in frame.intents {
                    outln!("{step}: {intent:?}");
                }
            }
            // Where a move left the focus, so that a check can follow a
            // pad's player across the screen.
            if step.verb() == "key" {
                outln!("{step}: focus {}", stack.focused().unwrap_or("none"));
            }
        }
        let frame = stack.step(assets, vm, quiet);
        for intent in frame.intents {
            outln!("{step}: {intent:?}");
        }
        Ok(())
    }
}

/// The bars over two enemies' heads (`duel_view`), to either side of the
/// window's middle: one hurt with most of its Stamina, one with little of
/// either, both of a level 8 character.
fn stand_in_overhead() -> Vec<ui::vm::OverheadView> {
    const HEALTH: [f32; 3] = [0.85, 0.16, 0.14];
    const POINTS: [[f32; 3]; 4] = [
        [0.32, 0.32, 0.32],
        [0.50, 0.50, 0.50],
        [0.68, 0.68, 0.68],
        [0.86, 0.86, 0.86],
    ];
    let bar = |share: f32, [r, g, b]: [f32; 3]| ui::vm::Bar {
        share,
        color: [r, g, b, 1.0],
    };
    let cap = sim::combat::saber::duel::standing::cap(8);
    [([0.4, 0.36], 0.8, cap), ([0.6, 0.34], 0.3, cap / 5)]
        .into_iter()
        .map(|(over, health, stamina)| {
            let band = rules::duel::hud::GAUGE_BANDS
                .iter()
                .position(|&under| stamina < under)
                .unwrap_or(rules::duel::hud::GAUGE_BANDS.len());
            let share = (f32::from(stamina) / f32::from(cap.max(1))).min(1.0);
            ui::vm::OverheadView {
                over,
                alpha: 1.0,
                bars: Some(ui::vm::DuelBars {
                    points: bar(share, POINTS[band]),
                }),
                health: bar(health, HEALTH),
            }
        })
        .collect()
}

/// The host's request card (`dialogue_view::requests`): the second player
/// asking the host into a conversation with the game's first companion,
/// with the keys of the input in use (`pad` while a pad plays).
fn stand_in_requests(
    assets: &mut GuiAssets,
    game: Game,
    pad: Option<crate::pad::PadKind>,
) -> ui::vm::RequestsView {
    use crate::settings::{Action, KeyMap};
    let template = stand_in_roster(game, false)[0].1;
    let owner = (assets.template_name(template, fmt_odyssey::ResType::UTC))
        .unwrap_or_else(|| template.as_bytes().to_vec());
    let shown = |action: Action| {
        let chord = crate::pad::PadMap::defaults().chord(action);
        match (pad, chord) {
            (Some(kind), Some(chord)) => kind.chord(chord).into_bytes(),
            _ => KeyMap::defaults().shown(action),
        }
    };
    ui::vm::RequestsView {
        asks: vec![(
            crate::party_calls::seat_name(sim::Seat(1)).into_bytes(),
            owner,
        )],
        computers: Vec::new(),
        accept: shown(Action::AcceptCall),
        end: shown(Action::EndCall),
        waiting: None,
    }
}

/// The banner over every screen (`party_calls::banner`) in a game of three
/// players: a break the second called, or a ready check the second asked
/// for to the Taris upper city (KOTOR 2's Telos crew quarters), the third
/// not ready.
fn stand_in_banner(banner: Banner, game: Game) -> String {
    use crate::party_calls::{ready_line, seat_name};
    let [first, second, third] = [0, 1, 2].map(|seat| seat_name(sim::Seat(seat)));
    match banner {
        Banner::Break => format!("Paused by {second}"),
        Banner::Ready => ready_line(
            &second,
            if game == Game::Kotor2 {
                "152har"
            } else {
                "tar_m02aa"
            },
            (&format!("{first}, {second}"), &third),
            false,
        ),
    }
}

/// `kind` the pad the view model's hints are drawn for.
fn padded(vm: &mut ui::vm::ViewModel, kind: crate::pad::PadKind) {
    vm.pad_kind = kind.key().to_string();
    vm.pad_names = kind.names();
}

/// The view model of the scene's screen on stand-ins, as play fills it
/// for that screen, with the settings as play shows them
/// (`KJK_SETTINGS` names another).
fn stand_ins(
    discovery: &Discovery,
    scene: &Scene,
    assets: &mut GuiAssets,
) -> Result<ui::vm::ViewModel, String> {
    let movie_duels = discovery
        .get(Game::JediAcademy)
        .map_or(vfs::MovieDuels::Absent, vfs::Install::movie_duels_found);
    let mut vm = ui::vm::ViewModel {
        settings: crate::settings::Settings::load().values_shown(),
        movie_duels: movie_duels == vfs::MovieDuels::Installed,
        movie_duels_incomplete: matches!(movie_duels, vfs::MovieDuels::Incomplete { .. }),
        ..ui::vm::ViewModel::default()
    };
    vm.session.error = scene.error.clone();
    (vm.keys, vm.pad_keys) = crate::key_rows();
    vm.pad_preset = crate::settings::Settings::defaults()
        .pad_preset()
        .unwrap_or("")
        .to_string();
    vm.pad_presets = crate::settings::pad_preset_rows();
    padded(&mut vm, crate::pad::PadKind::Xbox);
    let mut source = Known { discovery, assets };
    ui::screens::stand_in(&scene.screen, &mut source, &mut vm)?;
    for step in &scene.steps {
        step.before(&mut source, &mut vm)?;
    }
    Ok(vm)
}

/// What only the game knows, for a story staged on `assets`.
struct Known<'a> {
    discovery: &'a Discovery,
    assets: &'a mut GuiAssets,
}

/// The pad of `kind`, as the game names its buttons.
fn pad_kind(kind: Kind) -> Result<crate::pad::PadKind, String> {
    crate::pad::PadKind::named(kind.key()).ok_or(format!("{}: no such pad here", kind.key()))
}

impl ui::catalogue::Source for Known<'_> {
    fn assets(&mut self) -> &mut dyn ui::assets::Assets {
        self.assets
    }

    fn game(&self) -> Game {
        self.assets.game
    }

    fn item(&mut self, template: &str) -> Option<ui::assets::ItemLook> {
        self.assets.item(template)
    }

    fn chargen(&mut self) -> ui::vm::ChargenView {
        crate::character::chargen(self.assets)
    }

    fn workbench(&mut self, lab: bool) -> ui::vm::WorkbenchView {
        stand_in_bench(self.assets, lab)
    }

    fn member(&mut self) -> ui::vm::CharacterView {
        stand_in_member()
    }

    fn stances(&mut self) -> Vec<(String, String)> {
        let folders = crate::stance_sets::offered_folders(self.discovery).unwrap_or_else(|why| {
            outln!("no stance sets offered: {why}");
            Vec::new()
        });
        folders
            .into_iter()
            .map(|folder| {
                let title = crate::stance_sets::title(&folder);
                (folder, title)
            })
            .collect()
    }

    fn stance_title(&mut self, folder: &str) -> String {
        crate::stance_sets::set_title(folder)
    }

    fn credits(&mut self) -> Vec<Vec<u8>> {
        crate::script_screens::credits(self.assets)
    }

    fn displays(&mut self) -> Vec<ui::vm::DisplayChoice> {
        stand_in_displays()
    }

    fn party(&mut self, all: bool) -> ui::vm::PartySelectionView {
        let game = self.assets.game;
        stand_in_party(self.assets, game, all)
    }

    fn lobby(&mut self, lobby: &Lobby) -> Result<ui::vm::LobbyView, String> {
        let game = self.assets.game;
        let assets = &mut *self.assets;
        Ok(match lobby {
            Lobby::Host => stand_in_lobby(assets, game, 0, 0, false),
            Lobby::Guest => stand_in_lobby(assets, game, 2, 0, false),
            Lobby::Hero => stand_in_lobby(assets, game, 0, 1, false),
            Lobby::HeroGuest => stand_in_lobby(assets, game, 1, 1, false),
            Lobby::All => stand_in_lobby(assets, game, 0, 0, true),
            Lobby::Droid => droid_lobby(assets, game),
            Lobby::Save(id) => saved_lobby(self.discovery, id.clone())?,
            Lobby::Checkpoint(path) => saved_lobby(self.discovery, checkpoint_save(game, path)?)?,
        })
    }

    fn duel_bars(&mut self) -> Vec<ui::vm::OverheadView> {
        stand_in_overhead()
    }

    fn requests(&mut self, pad: Option<Kind>) -> ui::vm::RequestsView {
        let game = self.assets.game;
        let pad = pad.and_then(|kind| pad_kind(kind).ok());
        stand_in_requests(self.assets, game, pad)
    }

    fn banner(&mut self, banner: Banner) -> String {
        stand_in_banner(banner, self.assets.game)
    }

    fn photo_lines(&mut self, pad: Option<Kind>) -> ui::screens::photo::Lines {
        let device = match pad {
            Some(kind) => {
                crate::pad::Device::Pad(pad_kind(kind).unwrap_or(crate::pad::PadKind::Xbox))
            }
            None => crate::pad::Device::Keys,
        };
        crate::photo_mode::first_lines(device)
    }

    fn pad_names(&mut self, pad: Kind) -> Result<Vec<(String, String)>, String> {
        Ok(pad_kind(pad)?.names())
    }

    fn level(&mut self, vm: &mut ui::vm::ViewModel, class: u8, level: u8) -> Result<(), String> {
        stand_in_level(vm, self.assets, class, level)
    }
}

/// The sizes the resolution screen offers on a 1920 x 1080 screen at 60
/// Hz, the window at its first size (1280 x 720).
fn stand_in_displays() -> Vec<ui::vm::DisplayChoice> {
    let monitor = bevy::window::Monitor {
        name: None,
        physical_height: 1080,
        physical_width: 1920,
        physical_position: bevy::math::IVec2::ZERO,
        refresh_rate_millihertz: Some(60_000),
        scale_factor: 1.0,
        video_modes: Vec::new(),
    };
    crate::display::choices(&monitor, &bevy::window::Window::default(), false)
}

/// The save id the `lobby checkpoint PATH` step opens: the checkpoint at
/// `path` written into the saves folder (`KJK_SAVES`, a scratch folder in a
/// check) as the game's checkpoint save 99 (`tsl-99`), named by the
/// checkpoint's file name, so the lobby reads a copy.
fn checkpoint_save(game: Game, path: &str) -> Result<String, String> {
    let path = std::path::Path::new(path);
    let bytes = std::fs::read(path).map_err(|error| ui::catalogue::why(path, error))?;
    let name = (path.file_stem())
        .map(|stem| stem.to_string_lossy().into_owned())
        .ok_or(format!("{}: no file name", path.display()))?;
    let key = if game == Game::Kotor2 { "tsl" } else { "k1" };
    let id = saves::checkpoint_id(key, 99);
    let root = crate::save_view::folder().ok_or("no folder for saves here")?;
    saves::write_checkpoint(&root, &id, &bytes, (&name, &name), saves::now())?;
    Ok(id)
}

/// The host's view of the lobby on the save `id`, with two guests.
fn saved_lobby(discovery: &Discovery, id: String) -> Result<ui::vm::LobbyView, String> {
    let chosen = crate::lobby_host::choose(discovery, Some(id), None, None)?;
    let mut lobby = crate::lobby_host::lobby_of(&chosen, None);
    lobby.join("Mia".into());
    lobby.join("Kalle".into());
    outln!("lobby facts {}", lobby_facts(&chosen, &lobby));
    Ok(ui::vm::LobbyView {
        address: "192.168.1.20:7777".into(),
        join_code: Some("K4P-9TX".into()),
        steam: true,
        ..crate::lobby_host::view(&lobby, 0)
    })
}

/// What the lobby on a real save shows, as one line of JSON for the lobby's
/// checks (`cargo xtask lobby --sections`): the story's character in the
/// main character's place, each companion offered and its choice, what each
/// slot plays, how the save's party table marks the part of the story (the
/// companion the first seat is switched to, the companion leading, the
/// party's members and its puppets), the main character (`main_facts`),
/// and the companion leading once Start has written the lobby's party.
fn lobby_facts(chosen: &crate::lobby_host::Chosen, lobby: &session::lobby::Lobby) -> String {
    let text = |bytes: &[u8]| fmt_odyssey::code_page(bytes);
    let summary = &chosen.summary;
    let party = chosen.save.as_ref().map(|save| &save.script.party);
    let companions: Vec<serde_json::Value> = (lobby.companions.iter())
        .map(|companion| {
            serde_json::json!({
                "npc": companion.npc,
                "name": text(&companion.name),
                "choice": format!("{:?}", companion.choice),
            })
        })
        .collect();
    let slots: Vec<String> = (lobby.slots.iter())
        .map(|slot| {
            slot.as_ref()
                .map_or("empty".into(), |slot| format!("{:?}", slot.playing))
        })
        .collect();
    serde_json::json!({
        "save": text(&summary.save),
        "hero": text(&summary.hero),
        "hero_portrait": summary.hero_portrait,
        "hero_class": text(&summary.hero_class),
        "hero_level": summary.hero_level,
        "companions": companions,
        "slots": slots,
        "party": lobby.party(),
        "switched": party.and_then(|party| party.switched),
        "leader": party.and_then(|party| party.leader),
        "members": party.map(|party| party.members.clone()),
        "puppets": party.map(|party| party.puppets.keys().copied().collect::<Vec<u8>>()),
        "main": chosen.save.as_ref().map(main_facts),
        "start_leader": (chosen.save.as_ref())
            .and_then(|save| crate::lobby_host::started(save, lobby).ok())
            .map(|started| started.script.party.leader),
    })
    .to_string()
}

/// The main character as `save` holds it: whether its avatar is there,
/// whether it can be played (`lobby_host::main_playable`), and how far it
/// stands from the companion leading the party.
fn main_facts(save: &sim::Save) -> serde_json::Value {
    let snapshot = &save.snapshot;
    let own = snapshot.own(sim::Seat(0));
    let leader = (save.script.party.leader)
        .and_then(|npc| save.script.party.available.get(&npc)?.object)
        .and_then(|id| snapshot.get(sim::SimId(id)));
    let apart = own.zip(leader).map(|(own, leader)| {
        (0..3)
            .map(|axis| (own.position[axis] - leader.position[axis]).powi(2))
            .sum::<f32>()
            .sqrt()
    });
    serde_json::json!({
        "present": own.is_some(),
        "playable": crate::lobby_host::main_playable(save),
        "apart_m": apart,
    })
}

/// The companions a stand-in lobby lists, by party number and template, in
/// each game's party selection order.
const LOBBY_K1: &[(u8, &str)] = &[
    (0, "p_bastilla"),
    (1, "p_cand"),
    (2, "p_carth"),
    (3, "p_hk47"),
    (4, "p_jolee"),
    (5, "p_juhani"),
    (6, "p_mission"),
    (7, "p_t3m4"),
    (8, "p_zaalbar"),
];
const LOBBY_TSL: &[(u8, &str)] = &[
    (0, "p_atton"),
    (1, "p_baodur"),
    (2, "p_mand"),
    (3, "p_g0t0"),
    (4, "p_handmaiden"),
    (5, "p_hk47"),
    (6, "p_kreia"),
    (7, "p_mira"),
    (8, "p_t3m4"),
    (9, "p_visas"),
];
/// The two KOTOR 2 companions that take another's place, Hanharr (in
/// Mira's) and the Disciple (in the Handmaiden's). A mod can recruit them
/// beside the companions whose place they take.
const LOBBY_TSL_STAND_INS: &[(u8, &str)] = &[(10, "p_hanharr"), (11, "p_disciple")];

/// The companions a stand-in screen lists: the game's usual ten (nine in
/// KOTOR 1), and with `all` KOTOR 2's stand-ins too, as a mod that recruits
/// every companion makes them.
fn stand_in_roster(game: Game, all: bool) -> Vec<(u8, &'static str)> {
    match game {
        Game::Kotor2 if all => [LOBBY_TSL, LOBBY_TSL_STAND_INS].concat(),
        Game::Kotor2 => LOBBY_TSL.to_vec(),
        _ => LOBBY_K1.to_vec(),
    }
}

/// The table a script's party selection screen shows (`kjk gui screen
/// <game> party`, and the `party all` step for every companion of KOTOR 2
/// available): the game's companions by their own names and portraits,
/// the first and third picked.
fn stand_in_party(assets: &mut GuiAssets, game: Game, all: bool) -> ui::vm::PartySelectionView {
    let roster = stand_in_roster(game, all);
    let slots = if game == Game::Kotor2 { 12 } else { 9 };
    let mut companions = vec![None; slots];
    for &(npc, template) in &roster {
        companions[usize::from(npc)] = Some(ui::vm::CompanionView {
            portrait: assets.portrait_of(template, 0),
            appearance: None,
            armour: None,
            good_evil: None,
            name: (assets.template_name(template, fmt_odyssey::ResType::UTC))
                .unwrap_or_else(|| template.as_bytes().to_vec()),
            selectable: true,
        });
    }
    ui::vm::PartySelectionView {
        slots,
        companions,
        opening: vec![roster[0].0, roster[2].0],
        forced: Vec::new(),
        open: true,
        cancel: true,
        change: ui::vm::PartyChange::May,
    }
}

/// A lobby the lobby screen shows (`kjk gui screen <game> lobby`, the
/// `lobby guest` step for a guest's view, and the `lobby hero` and `lobby
/// hero guest` steps where the first guest plays the main character): the
/// game's companions by its own names and portraits, two guests who chose
/// the third and first, the fifth taken away by the story, the main
/// character played by slot `hero`, seen from slot `own`. With `all` (the
/// `lobby all` step) every companion of KOTOR 2 is recruited, as a mod
/// makes them, and none is taken away.
fn stand_in_lobby(
    assets: &mut GuiAssets,
    game: Game,
    own: usize,
    hero: usize,
    all: bool,
) -> ui::vm::LobbyView {
    use session::lobby::{Collision, Companion, Game as Played, Lobby, Summary};
    use sim::script::party_choice::Choice;
    let roster = stand_in_roster(game, all);
    let class = |assets: &mut GuiAssets, row: usize| {
        assets
            .cell_text("classes", row, "name")
            .unwrap_or_else(Vec::new)
    };
    let companions = (roster.iter().enumerate())
        .map(|(at, &(npc, template))| Companion {
            npc,
            name: (assets.template_name(template, fmt_odyssey::ResType::UTC))
                .unwrap_or_else(|| template.as_bytes().to_vec()),
            portrait: assets.portrait_of(template, 0).unwrap_or_else(String::new),
            class: class(assets, at % 3),
            level: 4,
            choice: if at == 4 && !all {
                Choice::Unavailable
            } else {
                Choice::Open
            },
        })
        .collect();
    let summary = Summary {
        save: b"Endar Spire".to_vec(),
        area: b"Command Module".to_vec(),
        game: if game == Game::Kotor2 {
            Played::Tsl
        } else {
            Played::K1
        },
        saved: 1_794_700_800,
        hero: b"Dax Tyrell".to_vec(),
        hero_class: class(assets, 0),
        hero_level: 4,
        // The game's first male player portrait (`portraits.2da`).
        hero_portrait: (0..assets.rows("portraits"))
            .find(|row| {
                (assets.cell("portraits", *row, "baseresref"))
                    .is_some_and(|name| name.to_ascii_lowercase().starts_with("po_pm"))
            })
            .and_then(|row| assets.portrait(row, 0))
            .unwrap_or_else(String::new),
    };
    let current = [roster[2].0, roster[0].0];
    let mut lobby = Lobby::new("Host".into(), "ja".into(), Collision::Limited);
    lobby.reset(summary, companions, &current);
    lobby.join("Mia".into());
    lobby.join("Kalle".into());
    lobby.choose(hero, session::lobby::Pick::Hero, true);
    lobby.ready(2, true);
    for slot in lobby.slots.iter_mut().skip(1).flatten() {
        slot.delay_ms = 32;
    }
    ui::vm::LobbyView {
        host: own == 0,
        address: "192.168.1.20:7777".into(),
        join_code: (own == 0).then(|| "K4P-9TX".into()),
        steam: own == 0,
        ..crate::lobby_host::view(&lobby, own)
    }
}

/// A lobby whose save's party has one companion and no other recruited
/// (the Endar Spire with Trask): the first guest plays him and the second
/// flies a remote droid, seen from the second guest's slot.
fn droid_lobby(assets: &mut GuiAssets, game: Game) -> ui::vm::LobbyView {
    let mut view = stand_in_lobby(assets, game, 2, 0, false);
    view.companions.truncate(1);
    view.companions[0].state = ui::vm::LobbyCompanionState::Played {
        slot: 1,
        player: "Mia".into(),
    };
    if let Some(Some(slot)) = view.slots.get_mut(1) {
        slot.character = view.companions[0].name.clone();
        slot.portrait = view.companions[0].portrait.clone();
    }
    if let Some(Some(slot)) = view.slots.get_mut(2) {
        slot.character = ui::strings::bytes(ui::strings::LOBBY_DROID);
        slot.class_level.clear();
        slot.portrait = None;
        slot.droid = true;
    }
    if let Some(save) = view.save.as_mut() {
        save.party.truncate(2);
        save.party[1] = view.companions[0].name.clone();
    }
    view
}

/// The member the character page shows: the first seat's character, whose
/// stance may be picked, with level 1 and scores of 10.
fn stand_in_member() -> ui::vm::CharacterView {
    ui::vm::CharacterView {
        stance_setting: Some(crate::stance_sets::pick_setting("seat0")),
        level: 1,
        abilities: [10; 6],
        ..ui::vm::CharacterView::default()
    }
}

/// The member the character page shows and the level-up screen levels
/// (`level CLASS N`): a level `N` character of `CLASS` (a `classes.2da`
/// row) with the class's recommended scores and every feat the class grants
/// up to level `N`, who has the experience for level `N + 1`. The level-up
/// screen offers that level's picks as the game's levelling counts them.
fn stand_in_level(
    vm: &mut ui::vm::ViewModel,
    assets: &mut GuiAssets,
    class: u8,
    level: u8,
) -> Result<(), String> {
    let classes = session::classes::classes(&crate::viewer::ResolverSource(assets.resolver()));
    let of = classes
        .classes
        .get(usize::from(class))
        .ok_or(format!("classes.2da has no row {class}"))?;
    let mut sheet = sim::combat::Sheet {
        level,
        abilities: of.recommended,
        ..sim::combat::Sheet::commoner()
    };
    sheet.feats = Default::default();
    for &(_, feat) in of.granted.iter().filter(|(at, _)| *at <= level) {
        sheet.feats.insert(feat);
    }
    let career = vec![(class, level)];
    let picks = classes.picks(&sheet, &career, class).ok_or(format!(
        "class {class} offers no level {}",
        level.saturating_add(1)
    ))?;
    let name = assets
        .cell_text("classes", usize::from(class), "name")
        .unwrap_or_else(Default::default);
    vm.character = Some(ui::vm::CharacterView {
        class_row: Some(class),
        classes: vec![(name, level)],
        level,
        abilities: of.recommended,
        own_abilities: of.recommended,
        xp: classes.next(level).unwrap_or(0),
        next_xp: classes.next(level),
        may_level: true,
        ..stand_in_member()
    });
    vm.levelup = Some(ui::vm::LevelUpView {
        class,
        level: level.saturating_add(1),
        abilities: of.recommended,
        picks: crate::character::picks_view(assets, &picks),
        ..ui::vm::LevelUpView::default()
    });
    Ok(())
}

/// What the bench draws (`workbench_view::of`): TSL's prologue's table
/// (`tutitemcreate.2da`, what its garage workbench opens), or the lab
/// station's (`lab`), 12 components (chemicals), a stand-in maker with 4
/// ranks of each skill, carrying two guns, a vibroblade and medpacs.
fn stand_in_bench(assets: &mut GuiAssets, lab: bool) -> ui::vm::WorkbenchView {
    let source = crate::viewer::ResolverSource(assets.resolver());
    let shop = session::workshop::workshop(&source);
    let list = if lab {
        sim::inventory::workshop::LAB
    } else {
        "tutitemcreate"
    };
    let bench = sim::notice::Bench {
        item: None,
        maker: 0,
        upgrade: false,
        list: list.into(),
        lab,
        stock: 12,
    };
    let sheet = sim::combat::Sheet {
        skills: [4; 8],
        ..sim::combat::Sheet::commoner()
    };
    let item = |template: &str, stack| sim::inventory::Item {
        template: template.into(),
        holder: sim::inventory::PARTY,
        slot: None,
        stack,
        charges: 0,
        droppable: true,
        plot: false,
        identified: true,
        infinite: false,
        non_equippable: false,
        upgrades: 0,
        fitted: Vec::new(),
    };
    let carried = [
        item("w_blaste_03", 2),
        item("w_melee_02", 1),
        item("g_i_medeqpmnt01", 3),
    ];
    let carried: Vec<(u32, &sim::inventory::Item)> = carried
        .iter()
        .enumerate()
        .map(|(at, item)| (sim::inventory::FIRST_ITEM + at as u32, item))
        .collect();
    crate::workbench_view::of(
        assets,
        (&bench, &shop),
        (&sheet, &sheet),
        None,
        (&carried, false),
    )
}
