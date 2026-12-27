//! What `kjk mod try` does in the game. The child process of the command
//! ([`crate::child_run`]) reads the job, decides which runs of the game show
//! the mod, and starts the first of them.

use std::path::{Path, PathBuf};

use asset_odyssey::creature::Tables;
use asset_odyssey::module::Source as _;
use fmt_odyssey::ResType;
use fmt_odyssey::gff::Gff;
use kjk_game::installs::Install;
use kjk_game::profile::LoadedProfile;
use kjk_game::viewer::ResolverSource;
use mod_manager::untrusted;
use record::RecordId;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use vfs::{Discovery, Game};

use crate::by_hand::{parse_global, parse_item};
use crate::mod_checks::{Checked, ItemLook, Opened};
use crate::mod_names::{self, Placed};
use crate::mod_scene::Picture;
use crate::{speed_try, talk_run};

/// The files in the folder of a trial with what the child process does and
/// with what it decided.
pub const JOB: &str = "job.json";
pub const PLAN: &str = "plan.json";

/// The name of the close-up picture of the item in the hand.
pub const CLOSE_UP: &str = "hand";

/// How the names of the pictures of a new game begin.
pub const NEW_GAME_SHOT: &str = "new-game-";

/// The item in what a picture shows, when its template has no ordinary name.
const ITEM: &str = "The item";
const ITEMS: &str = "The two items";

/// The size of the pictures.
const SIZE: &str = "960x600";

/// The enemy in the test area, which both games have.
const ENEMY: &str = "g_sithtroop01";

/// How long a conversation may last, in seconds of the game's time, and how
/// long its scripts may go on after it, in milliseconds.
const TALK_SECONDS: u64 = 600;
const AFTER_TALK_MS: u64 = 2000;

/// How long a script may go on after it ran, in seconds.
const SCRIPT_SECONDS: f32 = 3.0;

/// The most pictures of the replies in a conversation.
const MOST_REPLIES: usize = 4;

/// The most things of a mod in an area that get pictures.
const MOST_THINGS: usize = 4;

/// What to try. Without a wish, kjk tries the first thing that the mod adds,
/// or starts a new game when it cannot tell what to show.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrialWish {
    /// Items for the player, as TEMPLATE or TEMPLATE=COUNT. The player wears
    /// or holds the first one. When the first two are weapons for one hand,
    /// the player holds one in each hand.
    pub give: Vec<String>,
    /// The Force power that the player casts, by its label or its row in
    /// `spells.2da`.
    pub power: Option<String>,
    /// The tag of the character or the object that the player talks to.
    pub talk: Option<String>,
    /// The player's replies, by their place among those offered, from 1.
    pub picks: Vec<u8>,
    /// The journal entries that quests have at the start, as TAG=ENTRY.
    pub quests: Vec<String>,
    /// The script to run.
    pub script: Option<String>,
    /// The tag of the object that the script runs for. The player is the
    /// default.
    pub on: Option<String>,
    /// The module in which the trial takes place.
    pub module: Option<String>,
    /// Whether to show the main menu and the other screens.
    pub menus: bool,
    /// Where the game starts, when the wish names nothing else to show.
    pub start: Option<Start>,
}

/// Where the game of a trial starts. The names are those of
/// [`mod_manager::projects::STARTS`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum Start {
    /// A new game, with the scripts of the mod
    NewGame,
    /// A small area with an enemy, where the character has the first item or
    /// Force power of the mod
    TestArea,
}

/// What the child process does, as its parent writes it.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Job {
    /// The folder of the mod.
    pub mod_dir: PathBuf,
    /// Whether a person plays in a window. There are no pictures then.
    #[serde(default)]
    pub window: bool,
    /// Whether an MCP client asks. It has arguments, and the command line has
    /// options.
    #[serde(default)]
    pub mcp: bool,
    #[serde(default, flatten)]
    pub wish: TrialWish,
}

/// What the child process decided, and what a script or a conversation did.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Plan {
    /// What the trial shows, in a sentence.
    pub tried: String,
    /// The runs of the game, one after the other.
    pub runs: Vec<GameRun>,
    /// The lines of a conversation, or what a script called.
    pub said: Vec<String>,
    pub notes: Vec<String>,
    /// Why a script or a conversation did not run as it should.
    pub failure: Option<String>,
}

/// One run of the game.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct GameRun {
    /// The arguments of this program, without the profile.
    pub args: Vec<String>,
    /// The pictures that the run makes, in their order.
    pub pictures: Vec<Picture>,
}

/// The script of a run and the pictures that it takes.
#[derive(Default)]
struct Script {
    commands: Vec<String>,
    pictures: Vec<Picture>,
}

impl Script {
    /// Adds console commands with a semicolon between them.
    fn run(&mut self, commands: impl Into<String>) -> &mut Script {
        self.commands.push(commands.into());
        self
    }

    /// Takes the picture `name` of the frame as it is.
    fn shot(&mut self, name: &str, shows: impl Into<String>) -> &mut Script {
        self.pictures.push(Picture {
            file: format!("{name}.png"),
            shows: shows.into(),
        });
        self.run(format!("wait 5f; screenshot {name}"))
    }

    /// Lets the world go on to the step `tick` and stops it there, so that a
    /// picture shows the same moment on every computer.
    fn until(&mut self, tick: u32) -> &mut Script {
        self.run(format!("tick {tick}"))
    }

    /// Takes the picture `name` with the camera at `at`, which is a place,
    /// two angles and the angle of view.
    fn from(&mut self, at: &str, name: &str, shows: impl Into<String>) -> &mut Script {
        self.run(format!("camera {at}")).shot(name, shows)
    }
}

/// What a trial shows.
enum Subject {
    Script(String),
    Talk { tag: String, module: String },
    Power(String),
    Item(String),
    Area(String),
    Menus,
    NewGame,
    Fight,
}

/// Decides what the trial shows. The mod of the job is one of the mods of
/// `profile`. A script or a conversation runs here, without the game's
/// graphics.
pub fn plan(job: &Job, profile: &LoadedProfile, discovery: &Discovery) -> Result<Plan, String> {
    let opened = Opened::open(&job.mod_dir, profile, discovery)?;
    let mut trial = Trial {
        job,
        wish: &job.wish,
        checked: &opened.checked(),
        install: &opened.install,
        discovery,
        profile,
        source: ResolverSource(opened.install.base()?),
        tables: Tables::default(),
        action: cfg!(feature = "combat-action") && discovery.get(Game::JediAcademy).is_some(),
        plan: Plan::default(),
    };
    trial.decide()?;
    Ok(trial.plan)
}

struct Trial<'a> {
    job: &'a Job,
    wish: &'a TrialWish,
    checked: &'a Checked<'a>,
    install: &'a Install,
    discovery: &'a Discovery,
    profile: &'a LoadedProfile,
    source: ResolverSource<'a>,
    tables: Tables,
    /// Whether the fights are those of Jedi Academy. Without that game they
    /// are KOTOR's own.
    action: bool,
    plan: Plan,
}

impl Trial<'_> {
    fn game(&self) -> Game {
        self.checked.manifest.game
    }

    fn decide(&mut self) -> Result<(), String> {
        for given in &self.wish.give {
            let (template, _) = parse_item(given)?;
            if self.source.read(&template, ResType::UTI).is_none() {
                return Err(format!(
                    "Neither the mod nor the game has an item with the template {template}."
                ));
            }
        }
        match self.subject()? {
            Subject::Script(script) => self.script(&script)?,
            Subject::Talk { tag, module } => self.talk(&tag, &module)?,
            Subject::Power(power) => self.power(&power)?,
            Subject::Item(item) => self.item(&item)?,
            Subject::Area(module) => self.area(&module)?,
            Subject::Menus => self.menus(),
            Subject::NewGame => self.new_game(),
            Subject::Fight => self.fight(),
        }
        if !self.job.window && self.changes_movement()? {
            self.run()?;
        }
        Ok(())
    }

    /// Whether the mods of the trial change a rule of movement, or the table
    /// of the walking and running speeds.
    fn changes_movement(&self) -> Result<bool, String> {
        let (own, usual) = (&*self.profile.rules, &rules::DEFAULTS);
        if own.movement != usual.movement || own.walking != usual.walking {
            return Ok(true);
        }
        let game = kjk_game::installs::open(self.discovery, self.game())?;
        let speeds = |source: &ResolverSource| source.read("creaturespeed", ResType::TWO_DA);
        Ok(speeds(&self.source) != speeds(&ResolverSource(game.base()?)))
    }

    /// How fast the player's character runs with the mods and without them.
    fn run(&mut self) -> Result<(), String> {
        let measured = |profile| speed_try::speeds(self.discovery, self.game(), profile);
        let [with, without] = [measured(Some(self.profile))?, measured(None)?];
        let lines = [
            ("out of combat", with.out_of_combat, without.out_of_combat),
            ("in combat", with.in_combat, without.in_combat),
        ];
        self.plan.said.extend(lines.map(|(when, with, without)| {
            format!("The player's character runs {with:.2} metres per second {when}. Without the mod it is {without:.2}.")
        }));
        if (lines.iter()).all(|(_, with, without)| (with - without).abs() < 0.01) {
            self.plan.notes.push("The mod does not change how fast the player's character runs. That number is runrate in the row PC_Movement of creaturespeed.2da, and a record can change it.".into());
        }
        Ok(())
    }

    /// What the caller asked for, or else the first of these that the mod
    /// has: an item, a Force power, a character with a conversation, a change
    /// of an area, or a file for the menus. A mod that changes fights or the
    /// look of things is tried in a fight, and any other mod in a new game.
    fn subject(&mut self) -> Result<Subject, String> {
        let wish = self.wish;
        if wish.menus {
            if *wish
                != (TrialWish {
                    menus: true,
                    ..TrialWish::default()
                })
            {
                return Err("The menus are tried alone. Leave out the item, the power, the script, the module and the character to talk to.".into());
            }
            return Ok(Subject::Menus);
        }
        let started_alone = TrialWish {
            start: Some(Start::NewGame),
            ..TrialWish::default()
        };
        if wish.start == Some(Start::NewGame) {
            if *wish != started_alone {
                return Err("A new game is tried alone. Leave out the item, the power, the script, the module and the character to talk to.".into());
            }
            return Ok(Subject::NewGame);
        }
        if wish.start.is_some()
            && (wish.talk.is_some() || wish.script.is_some() || wish.module.is_some())
        {
            return Err("The test area shows an item, a Force power or a fight. Leave out the script, the module and the character to talk to.".into());
        }
        if let Some(script) = &wish.script {
            if wish.talk.is_some() || wish.power.is_some() || !wish.give.is_empty() {
                return Err("A script is tried alone. Leave out the item, the power and the character to talk to.".into());
            }
            return Ok(Subject::Script(script.clone()));
        }
        if let Some(tag) = &wish.talk {
            let module = self.module_with(tag)?;
            return Ok(Subject::Talk {
                tag: tag.clone(),
                module,
            });
        }
        if let Some(power) = &wish.power {
            return Ok(Subject::Power(power.clone()));
        }
        if let Some(item) = wish.give.first() {
            return Ok(Subject::Item(parse_item(item)?.0));
        }
        if let Some(module) = &wish.module {
            return Ok(Subject::Area(module.clone()));
        }
        let mut items = self.checked.templates(ResType::UTI).into_iter();
        let mut powers = self.new_powers().into_iter();
        let mut talkers = self.talkers().into_iter();
        let modules = self.modules();
        let menus = self.changes_menus();
        let first = if let Some(item) = items.next() {
            Subject::Item(item.template)
        } else if let Some(power) = powers.next() {
            Subject::Power(power)
        } else if wish.start == Some(Start::TestArea) {
            Subject::Fight
        } else if let Some((tag, module)) = talkers.next() {
            Subject::Talk { tag, module }
        } else if let Some(module) = modules.first() {
            Subject::Area(module.clone())
        } else if menus {
            Subject::Menus
        } else if self.changes_fights() {
            Subject::Fight
        } else {
            let how = match self.job.mcp {
                true => "with the argument talk, script or module",
                false => "with --talk, --script or --module",
            };
            self.plan.notes.push(format!(
                "kjk cannot tell where in the game the changes of this mod show, so it started a new game. Name a character, a script or an area {how} to see something else."
            ));
            Subject::NewGame
        };
        // What the caller could ask for too.
        let asked = |name, value| self.asked(name, value);
        let others = (items.map(|item| asked("give", json!([item.template]))))
            .chain(powers.map(|power| asked("power", json!(power))))
            .chain(talkers.map(|(tag, _)| asked("talk", json!(tag))))
            .chain(modules.iter().map(|module| asked("module", json!(module))))
            .filter(|_| !matches!(first, Subject::Area(_)))
            .chain((menus && !matches!(first, Subject::Menus)).then(|| asked("menus", json!(true))))
            .collect::<Vec<_>>();
        if !others.is_empty() {
            let what = match self.job.mcp {
                true => "arguments",
                false => "options",
            };
            self.plan.notes.push(format!(
                "The mod has more to try. Use one of these {what} to see it: {}.",
                others.join(", ")
            ));
        }
        Ok(first)
    }

    /// How the caller asks for `value` with the wish `name`: with an option
    /// such as `--talk zaalbar`, or over MCP with an argument such as
    /// `"talk": "zaalbar"`.
    fn asked(&self, name: &str, value: Value) -> String {
        if self.job.mcp {
            return format!("\"{name}\": {value}");
        }
        let words = match &value {
            Value::Array(values) => values.iter().filter_map(Value::as_str).collect(),
            one => Vec::from_iter(one.as_str()),
        };
        let option = format!("--{name}");
        [vec![option.as_str()], words].concat().join(" ")
    }

    /// The labels of the rows that the mod adds to the table of Force powers
    /// or changes in it.
    fn new_powers(&self) -> Vec<String> {
        (self.checked.patches.iter())
            .filter_map(|(_, patch)| match &patch.record {
                RecordId::TwoDa { table, label, .. } if table == "spells" => Some(label.clone()),
                _ => None,
            })
            .collect()
    }

    /// What the mod's records put into areas.
    fn placed(&self) -> Vec<Placed> {
        let patches = self.checked.patches.iter();
        patches
            .flat_map(|(_, patch)| mod_names::placed(patch))
            .collect()
    }

    /// The characters and objects that the mod puts into areas and that have
    /// a conversation: the tag of each, and its module.
    fn talkers(&self) -> Vec<(String, String)> {
        let talks = |placed: Placed| {
            let template = Gff::parse(&self.source.read(&placed.template, placed.kind)?).ok()?;
            let has = |field| template.root.resref(field).filter(|name| !name.is_empty());
            has("Conversation")?;
            Some((template.root.resref("Tag")?, placed.module))
        };
        self.placed().into_iter().filter_map(talks).collect()
    }

    /// The modules whose areas the mod changes.
    fn modules(&self) -> Vec<String> {
        let mut modules: Vec<String> = self.placed().into_iter().map(|one| one.module).collect();
        modules.extend(self.checked.area_files().into_iter().map(|(name, _)| name));
        let mut seen = std::collections::BTreeSet::new();
        modules.retain(|module| seen.insert(module.clone()));
        modules
    }

    /// The module with the character `tag`: the one that the caller named, or
    /// the one into which the mod puts the character.
    fn module_with(&self, tag: &str) -> Result<String, String> {
        if let Some(module) = &self.wish.module {
            return Ok(module.clone());
        }
        let own = (self.talkers().into_iter()).find(|(own, _)| own.eq_ignore_ascii_case(tag));
        own.map(|(_, module)| module)
            .or_else(|| self.modules().into_iter().next())
            .ok_or_else(|| {
                let module = match self.job.mcp {
                    true => "the argument module",
                    false => "--module",
                };
                format!("The mod puts nobody with the tag {tag} into an area. Name the module of the area with {module}.")
            })
    }

    /// Whether the mod changes the menus or the music.
    fn changes_menus(&self) -> bool {
        self.has_folder("ui") || self.has_folder("streammusic") || self.checked.has_type("gui")
    }

    /// Whether a fight shows something of the mod: a rule, a number of a table,
    /// a picture, a model or the code of a hook. A fight does not run the
    /// scripts and the conversations of a mod, so a mod with one of them is
    /// better seen in the game itself.
    fn changes_fights(&self) -> bool {
        let in_fights = (["rules", "wasm", "view_wasm"].iter())
            .any(|folder| self.has_folder(folder))
            || !self.checked.textures().is_empty()
            || !self.checked.models().is_empty()
            || (self.checked.patches.iter())
                .any(|(_, patch)| matches!(patch.record, RecordId::TwoDa { .. }));
        let in_story = (["nss", "ncs", "dlg", "mod"].iter()).any(|own| self.checked.has_type(own))
            || (self.checked.patches.iter()).any(|(_, patch)| {
                matches!(
                    patch.record,
                    RecordId::OverrideGff { .. } | RecordId::ModuleGff { .. }
                )
            });
        in_fights && !in_story
    }

    fn has_folder(&self, name: &str) -> bool {
        self.checked.dir.join(name).is_dir()
    }

    /// The options of `kjk play` with the test area as the stage.
    fn arena(&self) -> Vec<String> {
        // KOTOR II's rules and items come with one of its modules.
        let stage = match self.game() {
            Game::Kotor2 => "arena:001ebo",
            _ => "arena",
        };
        let mode = if self.action { "ja" } else { "classic" };
        words(&["play", "--stage", stage, "--combat-mode", mode])
    }

    /// Items that the player has at the start, as options of `kjk play`. The
    /// player does not hold or wear them.
    fn carried<'i>(&self, items: impl IntoIterator<Item = &'i String>) -> Vec<String> {
        let items = items.into_iter();
        items
            .flat_map(|item| ["--item".to_string(), item.clone()])
            .collect()
    }

    /// Adds a run of the game with `args`, and with `script` unless a person
    /// plays.
    fn game_run(&mut self, args: Vec<String>, script: Script) {
        if self.job.window {
            // A person plays the first run only.
            if self.plan.runs.is_empty() {
                self.plan.runs.push(GameRun {
                    args,
                    pictures: Vec::new(),
                });
            }
            return;
        }
        let Script {
            mut commands,
            pictures,
        } = script;
        commands.push("quit".into());
        let mut all = args;
        all.extend(words(&["--headless", "--size", SIZE, "--cmds"]));
        all.push(commands.join("; "));
        self.plan.runs.push(GameRun {
            args: all,
            pictures,
        });
    }

    fn item(&mut self, template: &str) -> Result<(), String> {
        let look = ItemLook::of(&self.source, template, &mut self.tables).ok_or_else(|| {
            format!("The game cannot use the item {template}, because its kind or its model is not in the game's tables.")
        })?;
        if look.slots == 0 || look.of_creature {
            return self.kept_item(template);
        }
        let mut items = (self.wish.give.iter())
            .map(|item| parse_item(item))
            .collect::<Result<Vec<_>, _>>()?;
        if let Some((_, count)) = items.first_mut() {
            *count = count.saturating_sub(1);
        }
        let mut worn = vec![template.to_string()];
        let second = items.iter_mut().find(|(name, count)| {
            let other = ItemLook::of(&self.source, name, &mut self.tables);
            *count > 0 && other.is_some_and(|other| look.pairs_with(&other))
        });
        if let Some((name, count)) = second {
            worn.push(name.clone());
            *count -= 1;
        }
        let rest: Vec<String> = (items.iter())
            .filter(|(_, count)| *count > 0)
            .map(|(name, count)| format!("{name}={count}"))
            .collect();
        let mut args = self.arena();
        args.extend(self.carried(&rest));
        args.extend((worn.iter()).flat_map(|item| ["--equip".to_string(), item.clone()]));
        if look.for_droids {
            args.extend(words(&["--class", "droid"]));
        }
        if look.in_hand {
            self.held_item(&worn, look.slots, args);
        } else {
            self.worn_item(template, look.slots, args);
        }
        Ok(())
    }

    /// The item in the hand of a character, or one item in each hand, first
    /// at rest and then in a fight.
    fn held_item(&mut self, held: &[String], slots: u32, args: Vec<String>) {
        let together = held.join(" and ");
        self.plan.tried = format!("A character in a test area fights with {together}.");
        let mut script = Script::default();
        script.run("wait world; god; ui hotkey hide_interface");
        if self.action {
            script.until(READY);
        } else {
            // The weapon is on the belt until a fight begins.
            script.run(format!(
                "wait 2s; spawn {ENEMY}; wait 30f; ui keys tap Space; wait 1200ms; clearfoes"
            ));
        }
        let plain = (held.iter()).all(|name| untrusted::checked_name(name).is_some());
        let (item, hands) = match held {
            [_] => (untrusted::name_or(&together, ITEM), "hand"),
            _ if plain => (&*together, "hands"),
            _ => (ITEMS, "hands"),
        };
        script
            .from(
                FRONT,
                "front",
                format!("{item} in the {hands}, from the front"),
            )
            .from(
                SIDE,
                "side",
                format!("{item} in the {hands}, from the side"),
            )
            .from(
                HAND,
                CLOSE_UP,
                format!("Close-up of the {hands} with {item}"),
            );
        let shows = format!("A fight with {item}");
        let mut portraits = args.clone();
        if self.action {
            portraits.extend(words(&["--moves", ATTACKS]));
            script.run(format!("spawn {ENEMY}; camera 2.8 -13.6 1.8 130 -10 60"));
            self.strikes(&mut script, &shows);
        }
        equip_screen(&mut script, slots);
        self.game_run(portraits, script);
        if !self.action {
            let mut script = Script::default();
            script
                .run("wait world; god; wait 2s")
                .run(CLASSIC_ATTACK)
                .run("ui hotkey hide_interface; camera 3.0 -10.4 1.7 155 -10 60; wait 1s");
            self.strikes(&mut script, &shows);
            self.game_run(args, script);
        }
    }

    /// Three pictures of a fight that has begun.
    fn strikes(&self, script: &mut Script, shows: &str) {
        for (nth, tick) in STRIKES.into_iter().enumerate() {
            if self.action {
                script.until(tick);
            } else {
                script.run("wait 700ms");
            }
            let nth = nth + 1;
            script.shot(&format!("fight-{nth}"), format!("{shows}, picture {nth}"));
        }
        if self.action {
            script.run("tick run");
        }
    }

    /// The item on the body of a character.
    fn worn_item(&mut self, template: &str, slots: u32, args: Vec<String>) {
        self.plan.tried = format!("A character in a test area wears {template}.");
        let item = untrusted::name_or(template, ITEM);
        let mut script = Script::default();
        script
            .run("wait world; ui hotkey hide_interface; wait 3500ms")
            .from(FRONT, "front", format!("{item}, from the front"))
            .from(SIDE, "side", format!("{item}, from the side"))
            .from(BACK, "back", format!("{item}, from behind"))
            .from(FACE, "face", format!("Close-up of {item}"));
        equip_screen(&mut script, slots);
        self.game_run(args, script);
    }

    /// An item that nobody can hold or wear, in the inventory.
    fn kept_item(&mut self, template: &str) -> Result<(), String> {
        self.plan.tried = format!("The player has {template} in the inventory.");
        self.plan.notes.push(format!(
            "A character cannot hold or wear {template}, so the pictures show it in the inventory only."
        ));
        let mut args = words(&["play", "--stage", self.home()]);
        let given = [template.to_string()];
        let items = if self.wish.give.is_empty() {
            &given[..]
        } else {
            &self.wish.give
        };
        args.extend(self.carried(items));
        let mut script = Script::default();
        script
            .run("wait world; wait 2s; ui open inventory; wait 10f")
            .shot("inventory", "The inventory");
        self.game_run(args, script);
        Ok(())
    }

    /// The module of the game in which a trial takes place that needs an area
    /// but none of its own.
    fn home(&self) -> &'static str {
        match self.game() {
            Game::Kotor2 => "201tel",
            _ => "tar_m02aa",
        }
    }

    /// A character who casts the Force power at an enemy.
    fn power(&mut self, power: &str) -> Result<(), String> {
        let table = (self.tables.get(&self.source, "spells"))
            .ok_or("The game has no table of Force powers.")?;
        let row = (power.parse::<usize>().ok())
            .filter(|row| *row < table.cells.len())
            .or_else(|| table.find("label", power))
            .ok_or_else(|| {
                format!("The table spells.2da has no Force power with the label {power}.")
            })?;
        let row = row.to_string();
        let mut args = self.arena();
        let jedi = ["--class", "jedi", "--force-points", "500", "--power", &row];
        args.extend(words(&jedi));
        args.extend(self.carried(&self.wish.give));
        let mut script = Script::default();
        script.run("wait world; god");
        if self.action {
            self.plan.tried = format!("A Jedi in a test area casts the Force power {power}.");
            args.extend(["--moves".to_string(), format!("3s; 0.6s force {row}; 60s")]);
            script
                .run("ui hotkey hide_interface")
                .until(READY)
                .run(format!("spawn {ENEMY}; camera 3.2 -12.6 1.9 137 -8 65"));
            for (nth, (tick, shows)) in CAST.into_iter().enumerate() {
                script.until(tick).shot(&format!("cast-{}", nth + 1), shows);
            }
            script.run("tick run; ui hotkey hide_interface");
        } else {
            self.plan.tried = format!("A Jedi in a test area knows the Force power {power}.");
            self.plan.notes.push(
                "The pictures do not show how the character casts the power, because the trial can do that only with Jedi Academy.".into(),
            );
            script.run("wait 2s");
        }
        script
            .run("ui open abilities; wait 10f; ui press BTN_POWERS; wait 10f")
            .run(format!("ui power {row}; wait 10f"))
            .shot(
                "powers",
                "The Force power in the list, with its icon, its name and its description",
            );
        self.game_run(args, script);
        Ok(())
    }

    /// A conversation: first every line without the game's graphics, and then
    /// pictures of the same conversation.
    fn talk(&mut self, tag: &str, module: &str) -> Result<(), String> {
        let quests = (self.wish.quests.iter())
            .map(|quest| parse_global(quest))
            .collect::<Result<Vec<_>, _>>()?;
        self.plan.tried = format!("The player talks to {tag} in the module {module}.");
        let mut args = words(&["play", "--stage", module, "--talk", tag]);
        args.extend(self.carried(&self.wish.give));
        args.extend(
            (self.wish.quests.iter()).flat_map(|quest| ["--quest".to_string(), quest.clone()]),
        );
        if self.job.window {
            self.game_run(args, Script::default());
            return Ok(());
        }
        let items = (self.wish.give.iter())
            .map(|item| parse_item(item))
            .collect::<Result<Vec<_>, _>>()?;
        let run = talk_run::Run {
            seconds: TALK_SECONDS,
            picks: self.wish.picks.clone(),
            quests,
            items,
            after_ms: Some(AFTER_TALK_MS),
            ..talk_run::Run::default()
        };
        let talked = talk_run::conversation(
            self.discovery,
            (self.game().key(), module),
            (None, tag),
            run,
            Some(self.profile),
        )?;
        self.plan.said = talked.lines;
        if !talked.well {
            self.plan.failure = Some("A script of the conversation stopped with a fault.".into());
        }
        let mut script = Script::default();
        script
            .run("wait world; wait 1500ms")
            .shot("talk", "The first line of the conversation");
        // The digits choose the first nine replies.
        let answers = talked.answers.iter().take_while(|answer| **answer <= 9);
        for (nth, answer) in answers.enumerate() {
            script.run("await /dialogue/answering == true 60s");
            if nth < MOST_REPLIES {
                let nth = nth + 1;
                script.shot(
                    &format!("replies-{nth}"),
                    format!("The replies that the player can choose in step {nth}"),
                );
            }
            script.run(format!("ui keys tap Digit{answer}; wait 1s"));
        }
        script.shot("end", "The game after the player's last reply");
        if talked.journal {
            script
                .run("ui open journal; wait 10f")
                .shot("journal", "The journal with the quest");
        }
        self.game_run(args, script);
        Ok(())
    }

    /// A script, without the game's graphics.
    fn script(&mut self, script: &str) -> Result<(), String> {
        let module = (self.wish.module.clone())
            .or_else(|| self.modules().into_iter().next())
            .unwrap_or_else(|| self.home().to_string());
        self.plan.tried = format!("The script {script} runs in the module {module}.");
        let on = self.wish.on.as_deref();
        let (well, said) = crate::script_try::tried_lines(
            self.discovery,
            (self.game().key(), &module, script),
            (on, SCRIPT_SECONDS),
            (None, crate::script_try::Trace::Own),
            Some(self.profile),
        )?;
        self.plan.said = said;
        if !well {
            self.plan.failure = Some("The script did not run, or it stopped with a fault.".into());
        }
        if self.job.window {
            let args = words(&["play", "--stage", &module, "--run", script]);
            self.game_run(args, Script::default());
        }
        Ok(())
    }

    /// The things that the mod puts into an area.
    fn area(&mut self, module: &str) -> Result<(), String> {
        self.plan.tried = format!("The player looks at the module {module}.");
        let entry = self.entry(module)?;
        let mut things: Vec<(String, [f32; 3])> = (self.placed().into_iter())
            .filter(|placed| placed.module == module)
            .map(|placed| (placed.template, placed.at))
            .collect();
        for (name, area) in self.checked.area_files() {
            if name == module {
                things.extend(area.places().map(|(name, at)| (name.to_string(), at)));
            }
        }
        if things.len() > MOST_THINGS {
            self.plan.notes.push(format!(
                "The mod puts {} things into the area. The pictures show the first {MOST_THINGS}.",
                things.len()
            ));
        }
        let mut script = Script::default();
        script
            .run("wait world; wait 1500ms")
            .shot("entry", "The place where the player comes into the area")
            .run("ui hotkey hide_interface");
        for (nth, (name, at)) in things.iter().take(MOST_THINGS).enumerate() {
            let general = format!("Thing {}", nth + 1);
            let thing = untrusted::name_or(name, &general);
            if thing == general {
                self.plan.said.push(format!("{general} is {name}."));
            }
            for (side, camera) in round(*at, entry).iter().enumerate() {
                script.from(
                    camera,
                    &format!("thing-{}-{}", nth + 1, side + 1),
                    format!("{thing}, from side {}", side + 1),
                );
            }
        }
        // Without the area's scripts, no scene starts and nobody attacks.
        let mut args = words(&["play", "--stage", module]);
        if !self.job.window {
            args.push("--walk".into());
        }
        self.game_run(args, script);
        Ok(())
    }

    /// The place where the player comes into the module.
    fn entry(&self, module: &str) -> Result<[f32; 3], String> {
        let resolver = self.install.resolver(Some(module))?;
        let info = (resolver.read("module", ResType::IFO))
            .and_then(|bytes| Gff::parse(&bytes).ok())
            .ok_or_else(|| {
                let game = mod_manager::issues::game_name(self.game());
                format!("{game} has no module with the name {module}.")
            })?;
        Ok(["Mod_Entry_X", "Mod_Entry_Y", "Mod_Entry_Z"]
            .map(|field| info.root.float(field).unwrap_or(0.0)))
    }

    /// The main menu, and the screens of a game.
    fn menus(&mut self) {
        self.plan.tried = "The game shows its main menu and its other screens.".into();
        if self.has_folder("streammusic") {
            self.plan.notes.push(
                "The main menu has no music in a trial without a window. kjk mod check says whether the game can play the file.".into(),
            );
        }
        let mut script = Script::default();
        script.run("wait 4s").shot("main-menu", "The main menu");
        let game = self.game().key();
        self.game_run(words(&["--game", game]), script);
        let mut script = Script::default();
        script
            .run("wait world; wait 2s")
            .shot("game", "The screen while the player plays");
        for (screen, shows) in SCREENS {
            script
                .run(format!("ui open {screen}; wait 10f"))
                .shot(screen, shows)
                .run("ui back; wait 5f");
        }
        let args = self.arena();
        self.game_run(args, script);
    }

    /// The start of a new game, where the scripts of the mod run. A person
    /// starts at the main menu, so that they make their character first.
    fn new_game(&mut self) {
        let game = self.game();
        if self.job.window {
            self.plan.tried = "The game opens its main menu, where a new game starts.".into();
            self.game_run(words(&["--game", game.key()]), Script::default());
            return;
        }
        let module = ui::intent::new_game_module(game);
        self.plan.tried = format!("A new game starts in the module {module}.");
        let mut script = Script::default();
        script.run("wait world");
        let mut before = 0;
        for (nth, second) in NEW_GAME_SHOTS.into_iter().enumerate() {
            script.run(format!("wait {}s", second - before)).shot(
                &format!("{NEW_GAME_SHOT}{}", nth + 1),
                format!("The new game after {second} seconds"),
            );
            before = second;
        }
        self.game_run(words(&["play", "--stage", module]), script);
    }

    /// A fight in the test area.
    fn fight(&mut self) {
        self.plan.tried = "A character in a test area fights an enemy.".into();
        if !self.checked.textures().is_empty() || !self.checked.models().is_empty() {
            self.plan.notes.push(
                "The trial does not show the mod's textures and models. kjk mod preview draws them.".into(),
            );
        }
        let mut args = self.arena();
        let mut script = Script::default();
        script
            .run("wait world; god; wait 2s")
            .shot("start", "The character before the fight");
        if self.action {
            args.extend(words(&["--moves", ATTACKS]));
            script.until(READY).run(format!("spawn {ENEMY}"));
        } else {
            script.run(CLASSIC_ATTACK).run("wait 1s");
        }
        self.strikes(&mut script, "The fight");
        script
            .run("ui open character; wait 10f")
            .shot("character", "The character sheet");
        self.game_run(args, script);
    }
}

/// The places of the camera round the character in the test area, who stands
/// at (0, -12) and looks along +Y.
const FRONT: &str = "0.3 -9.3 1.3 -90 -4 50";
const SIDE: &str = "2.9 -11.6 1.3 180 -4 50";
const BACK: &str = "-0.3 -14.7 1.3 90 -4 50";
const HAND: &str = "0.5 -10.9 1.25 -120 -10 45";
const FACE: &str = "0.4 -10.6 1.6 -106 -8 45";

/// The player's input with Jedi Academy's rules. The first strike makes the
/// character light the lightsaber. The others begin after four seconds.
const ATTACKS: &str = "1200ms; 0.3s attack; 2.5s; 0.3s attack; 0.5s; 0.3s attack; 0.5s; 0.3s attack; 0.5s; 0.3s attack; 60s";

/// The step of the world, of which each lasts 8 ms, at which the character
/// stands still after the first strike.
const READY: u32 = 330;

/// The steps for the pictures of the strikes after that.
const STRIKES: [u32; 3] = [540, 600, 750];

/// The seconds of a new game that have a picture.
const NEW_GAME_SHOTS: [u32; 4] = [2, 8, 20, 40];

/// The steps for the pictures of a Force power. The character casts it from
/// step 375 on.
const CAST: [(u32, &str); 4] = [
    (345, "The character and the enemy before the power"),
    (390, "The power, right after the character casts it"),
    (420, "The power, a moment later"),
    (480, "The power, after that"),
];

/// The commands that start a fight with KOTOR's own rules. The game pauses
/// when it sees an enemy, and a click on the enemy is an attack.
const CLASSIC_ATTACK: &str = "spawn g_sithtroop01; await /rtwp/paused == true 10s; ui cursor on g_sithtroop01 1.1; wait 6f; ui mouse tap left; wait 4f; ui keys tap Space; wait 4f";

/// The screens that the trial of a mod for the menus shows.
const SCREENS: [(&str, &str); 5] = [
    ("equip", "The equipment"),
    ("inventory", "The inventory"),
    ("character", "The character sheet"),
    ("journal", "The journal"),
    ("options", "The options"),
];

fn words(words: &[&str]) -> Vec<String> {
    words.iter().map(|word| word.to_string()).collect()
}

/// The equipment screen with the slot of an item for `slots`. The screen has
/// the item's name, picture, numbers and description.
fn equip_screen(script: &mut Script, slots: u32) {
    script.run("ui hotkey hide_interface; ui open equip; wait 10f");
    if let Some(button) = ui::screens::pages::slot_button(slots) {
        script.run(format!("ui press {button}; wait 10f"));
    }
    script.shot("equipment", "The equipment screen");
}

/// Three places of the camera round something at `at`. The first one is on
/// the side of `entry`, where the player comes from.
fn round(at: [f32; 3], entry: [f32; 3]) -> [String; 3] {
    /// How far away the camera is, how high over the thing it is, and how
    /// high over the thing's place it looks, in metres.
    const AWAY: f32 = 3.0;
    const HIGH: f32 = 1.7;
    const LOOKS: f32 = 0.7;
    let toward = (entry[1] - at[1]).atan2(entry[0] - at[0]).to_degrees();
    let pitch = -((HIGH - LOOKS) / AWAY).atan().to_degrees();
    [0.0, 120.0, -120.0].map(|turn| {
        let angle = toward + turn;
        let (sin, cos) = angle.to_radians().sin_cos();
        format!(
            "{:.2} {:.2} {:.2} {:.1} {pitch:.1} 60",
            at[0] + AWAY * cos,
            at[1] + AWAY * sin,
            at[2] + HIGH,
            angle + 180.0,
        )
    })
}

/// In the child process, the arguments with which this program goes on: those
/// of the run `run` of the trial in `folder`. The first run also decides what
/// all of them are. `None` means that the trial needs no such run.
pub fn arguments(
    folder: &Path,
    run: usize,
    profile: &LoadedProfile,
) -> Result<Option<Vec<String>>, String> {
    let read = |name: &str| std::fs::read(folder.join(name)).map_err(|error| error.to_string());
    let made: Result<Plan, String> = if run == 0 {
        let job: Job = serde_json::from_slice(&read(JOB)?).map_err(|error| error.to_string())?;
        let made = plan(&job, profile, &kjk_game::discover());
        let text = serde_json::to_vec_pretty(&made).map_err(|error| error.to_string())?;
        std::fs::write(folder.join(PLAN), text).map_err(|error| error.to_string())?;
        made
    } else {
        serde_json::from_slice(&read(PLAN)?).map_err(|error| error.to_string())?
    };
    Ok(made?.runs.into_iter().nth(run).map(|run| run.args))
}
