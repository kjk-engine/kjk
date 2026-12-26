//! Checks of the sample mod `samples/mods/stealth-takedown`: a character in stealth surprises an
//! enemy from behind, in real-time combat and in Classic combat.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use kjk_anim::AnimCatalog;
use mod_abi::view::{ViewEntity, entity_flags};
use sim::action::Action;
use sim::combat::Sheet;
use sim::combat::sheet::{flags, skills};
use sim::interact_probes::{Post, Stage};
use sim::probe::{Checks, check};
use sim::{Command, Level, WorldConfig, buttons};
use sim_core::SimId;

use crate::interop_probes::{SAMPLES, Scratch, Screen, opened};

const ID: &str = "stealth-takedown";
/// The numbers of the two keys in `mod.toml`.
const CHOKE: u16 = 1;
const ASSASSINATE: u16 = 2;
/// Ticks of 8 ms.
const TICKS_A_SECOND: u32 = 125;

/// The built modules of the sample.
pub struct Modules {
    pub rules: PathBuf,
    pub view: PathBuf,
}

/// What the program that runs the checks adds to a level: its stage plugins and its combat modes.
pub type Combat = fn(Level) -> Level;

/// What the checks share.
struct Bench<'a> {
    modules: &'a Modules,
    combat: Combat,
}

/// The file with the animations of the sample.
const MOVES: &str = "records/moves.rec.toml";

/// The animations of the sample.
fn animations(root: &Path) -> Result<AnimCatalog, String> {
    let text = std::fs::read_to_string(root.join(MOVES)).map_err(|why| why.to_string())?;
    let records = record::parse_record_toml(&text, MOVES)?;
    let own = record::ContentRecords::default().with(&[(ID.to_string(), records)])?;
    record::animations(&own).map_err(|problems| record::list_problems(&problems))
}

/// The sample in a folder of its own with its built modules.
fn sample(scratch: &Scratch, modules: &Modules) -> Result<PathBuf, String> {
    let from = Path::new(SAMPLES).join(ID);
    let to = scratch.folder().join(ID);
    let files = [
        ("mod.toml", from.join("mod.toml")),
        ("ui/mipc28x6.toml", from.join("ui/mipc28x6.toml")),
        (MOVES, from.join(MOVES)),
        ("stealth_takedown.wasm", modules.rules.clone()),
        ("stealth_takedown_view.wasm", modules.view.clone()),
    ];
    for folder in ["ui", "records"] {
        std::fs::create_dir_all(to.join(folder)).map_err(|why| why.to_string())?;
    }
    for (name, file) in files {
        let bytes = std::fs::read(&file).map_err(|why| format!("{}: {why}", file.display()))?;
        std::fs::write(to.join(name), bytes).map_err(|why| why.to_string())?;
    }
    Ok(to)
}

/// A player with a stealth unit, the guards, and the mod.
struct Night {
    stage: Stage,
    screen: Screen,
    posts: Vec<Post>,
    player: SimId,
    // The modules are read from it.
    _scratch: Scratch,
}

/// Where the player hides: behind the first guard, 1.4 m away, and both look the same way.
const HIDDEN: [f32; 2] = [-4.0, 0.0];

/// An enemy who looks along the first axis, with more flags of its sheet.
fn guard(at: [f32; 2], flags: u16) -> Post {
    Post {
        at,
        is_enemy: true,
        flags,
        ..Post::default()
    }
}

/// The guard in front of the player.
fn first() -> Post {
    guard([-2.6, 0.0], 0)
}

impl Night {
    fn new(bench: &Bench<'_>, posts: &[Post], is_classic: bool) -> Result<Self, String> {
        let scratch = Scratch::new("takedown")?;
        let root = sample(&scratch, bench.modules)?;
        let mods = Arc::new(opened(std::slice::from_ref(&root))?);
        let mut sheet = Sheet::dev_soldier();
        sheet.flags |= flags::STEALTH_UNIT;
        sheet.skills[skills::STEALTH] = 20;
        let config = WorldConfig {
            sheet,
            ..WorldConfig::one_seat()
        };
        let animations = Arc::new(animations(&root)?);
        let stage = Stage::with_mods(config, mods, posts, |level| {
            (bench.combat)(level).with_animations(animations)
        })?;
        let player = stage.game.players[0];
        let mut night = Self {
            stage,
            screen: Screen::of(&root)?,
            posts: posts.to_vec(),
            player,
            _scratch: scratch,
        };
        // Far away from everybody, the player turns on the stealth unit.
        night.stage.put(player, [-6.5, -5.0], 0.0);
        night.stage.game.step_with([], |_| Command {
            buttons: buttons::STEALTH,
            ..Command::default()
        });
        night.stage.game.steps(2);
        if !night.is_hidden() {
            return Err("the player cannot hide".to_string());
        }
        if is_classic {
            night.turn_on_classic()?;
        }
        night.stage.put(player, HIDDEN, 0.0);
        night.stage.game.steps(30);
        Ok(night)
    }

    /// Classic combat pauses the game when an enemy comes into sight, so the player hides first.
    fn turn_on_classic(&mut self) -> Result<(), String> {
        let game = &mut self.stage.game;
        let modes = game.world.level().combat_modes();
        let mode = modes.entries().first().ok_or("there is no Classic mode")?;
        let mod_index = u16::try_from(mode.key().mod_index).map_err(|why| why.to_string())?;
        let turn_on = Action::SetModMode {
            mod_index,
            active: true,
        };
        game.step([(0, turn_on)]);
        game.steps(5);
        let active = &game.last.active_sim_modes;
        (active.contains(&mod_index).then_some(()))
            .ok_or(format!("the active modes are {active:?}"))
    }

    fn is_hidden(&self) -> bool {
        self.stage.fighter(self.player).covert.stealth
    }

    /// Whether the prompt is on the screen.
    fn is_prompted(&mut self) -> Result<bool, String> {
        let row = |who: SimId, is_hostile: bool, sheet: u16| {
            let (entity, fighter) = (self.stage.entity(who), self.stage.fighter(who));
            let bits = [
                (fighter.alive(), entity_flags::ALIVE),
                (is_hostile, entity_flags::HOSTILE),
                (fighter.covert.stealth, entity_flags::STEALTH),
                (sheet & flags::DROID != 0, entity_flags::DROID),
                (sheet & flags::KEPT != 0, entity_flags::PROTECTED),
            ];
            let bits = bits.iter().filter(|(is_so, _)| *is_so);
            ViewEntity {
                id: who.0,
                flags: bits.fold(entity_flags::FIGHTER, |all, (_, bit)| all | bit),
                pos: entity.position,
                yaw: entity.player.as_ref().map_or(0.0, |body| body.view[1]),
                ..Default::default()
            }
        };
        let guards = self.stage.guards.iter().zip(&self.posts);
        let guards = guards.filter(|(who, _)| self.state(**who) != "gone");
        let guards = guards.map(|(who, post)| row(*who, post.is_enemy, post.flags));
        let mut rows: Vec<ViewEntity> = guards.collect();
        rows.push(row(self.player, false, 0));
        rows.sort_unstable_by_key(|row| row.id);
        let last = &self.stage.game.last;
        self.screen.draw_characters(last, self.player, rows)?;
        Ok(self.screen.key("is_ready") == "true")
    }

    fn press(&mut self, tag: u16) {
        let key = Action::Mod {
            mod_index: 0,
            tag,
            payload: Vec::new(),
        };
        self.stage.game.step([(0, key)]);
    }

    /// How a character is, in a word. A body without anything to take disappears after a time.
    fn state(&self, who: SimId) -> &'static str {
        if self.stage.game.last.get(who).is_none() {
            return "gone";
        }
        let fighter = self.stage.fighter(who);
        match (
            fighter.lock.is_some(),
            fighter.unconscious(),
            fighter.alive(),
        ) {
            (_, true, _) => "unconscious",
            (_, _, false) => "dead",
            (true, _, true) => "held",
            (false, _, true) => "free",
        }
    }

    /// The name of the animation of the mod that a character plays, without its mod.
    fn animation(&self, who: SimId) -> String {
        let playing = self
            .stage
            .fighter(who)
            .acting
            .map(|acting| acting.animation);
        let level = self.stage.game.world.level();
        let def = (level.animations().iter()).find(|def| Some(def.number) == playing);
        let name = def.and_then(|def| def.name.rsplit('/').next());
        name.map_or_else(String::new, str::to_string)
    }

    /// How many characters have a component of the mod.
    fn at_work(&self) -> usize {
        let tables = self.stage.game.world.mod_components();
        tables.table_rows(0).map_or(0, <[_]>::len)
    }

    /// How many calls of the module went wrong.
    fn faults(&self) -> u64 {
        let costs = self.stage.game.world.mod_costs();
        let own = costs.into_iter().filter(|cost| cost.mod_id == ID);
        own.map(|cost| cost.cost.faults).sum()
    }
}

/// What came of a takedown.
#[derive(Debug, PartialEq)]
struct Takedown {
    /// Whether the prompt was there before the key and after the takedown.
    prompts: [bool; 2],
    /// The player, the guard and the other guard, after 0.2 s, after 1.2 s and at the end.
    states: [[&'static str; 3]; 3],
    /// The animations of the player and the guard after 0.2 s.
    animations: [String; 2],
    /// How many characters had the component of the mod in the middle and at the end.
    at_work: [usize; 2],
    /// Whether the player is still in stealth, and in no fight.
    is_unseen: bool,
    /// How far the other guard walked in the 3 seconds after the takedown, in metres.
    walked: f32,
    faults: u64,
}

fn takedown(
    bench: &Bench<'_>,
    key: u16,
    is_classic: bool,
    is_reloaded: bool,
) -> Result<Takedown, String> {
    // The other guard stands 4 m away and looks away too.
    let posts = [first(), guard([-2.6, 4.0], 0)];
    let mut night = Night::new(bench, &posts, is_classic)?;
    let who = [night.player, night.stage.guards[0], night.stage.guards[1]];
    let before = night.is_prompted()?;
    let from = night.stage.entity(who[2]).position;
    night.press(key);
    night.stage.game.steps(TICKS_A_SECOND / 5);
    let early = who.map(|who| night.state(who));
    let work = night.at_work();
    let animations = [who[0], who[1]].map(|who| night.animation(who));
    if is_reloaded {
        night.stage.game.reload()?;
    }
    night.stage.game.steps(TICKS_A_SECOND);
    let late = who.map(|who| night.state(who));
    night.stage.game.steps(TICKS_A_SECOND * 3);
    let end = who.map(|who| night.state(who));
    let to = night.stage.entity(who[2]).position;
    let way = [0, 1].map(|axis| to[axis] - from[axis]);
    let fighter = night.stage.fighter(night.player);
    let is_unseen = night.is_hidden() && fighter.combat_until == 0;
    Ok(Takedown {
        prompts: [before, night.is_prompted()?],
        states: [early, late, end],
        animations,
        at_work: [work, night.at_work()],
        is_unseen,
        walked: (way[0] * way[0] + way[1] * way[1]).sqrt(),
        faults: night.faults(),
    })
}

/// A choke hold makes the enemy unconscious, and a guard 4 metres away does not hear it.
fn chokes(bench: &Bench<'_>, is_classic: bool) -> Result<String, String> {
    let whole = takedown(bench, CHOKE, is_classic, false)?;
    let is_same = takedown(bench, CHOKE, is_classic, true)? == whole;
    let is_right = whole.prompts == [true, false]
        && whole.states[0] == ["held", "held", "free"]
        && whole.animations == ["neck_hold", "held_by_neck"]
        && whole.states[1] == ["held", "unconscious", "free"]
        && whole.states[2] == ["free", "unconscious", "free"]
        && whole.at_work == [1, 0]
        && whole.is_unseen
        && whole.walked < 0.3
        && whole.faults == 0;
    check(
        is_right && is_same,
        format!("{whole:?}. A save in the middle changes nothing: {is_same}"),
    )
}

/// A kill is louder: the guard 4 metres away comes to look. The death of the target ends the move.
fn kills(bench: &Bench<'_>, is_classic: bool) -> Result<String, String> {
    let whole = takedown(bench, ASSASSINATE, is_classic, false)?;
    let is_right = whole.prompts == [true, false]
        && whole.states[0] == ["held", "held", "free"]
        && whole.states[1] == ["free", "dead", "free"]
        && whole.states[2][1] == "gone"
        && whole.at_work == [1, 0]
        && whole.walked > 1.0
        && whole.faults == 0;
    check(is_right, format!("{whole:?}"))
}

/// The keys do nothing against an enemy who looks at the player, a character who is no enemy, a
/// droid, a character that the story needs, an enemy too far away, and without stealth.
fn refuses(bench: &Bench<'_>) -> Result<String, String> {
    let facing = Post {
        yaw: 180.0,
        ..first()
    };
    let neutral = Post {
        is_enemy: false,
        ..first()
    };
    let cases = [
        ("looks at the player", facing, true),
        ("no enemy", neutral, true),
        ("a droid", guard([-2.6, 0.0], flags::DROID), true),
        (
            "the story needs it",
            guard([-2.6, 0.0], flags::MIN_ONE_HP),
            true,
        ),
        ("3 m away", guard([-1.0, 0.0], 0), true),
        ("no stealth", first(), false),
    ];
    let mut said = Vec::new();
    let mut is_right = true;
    for (what, post, is_in_stealth) in cases {
        let mut night = Night::new(bench, &[post], false)?;
        if !is_in_stealth {
            night.stage.game.step_with([], |_| Command {
                buttons: buttons::STEALTH,
                ..Command::default()
            });
        }
        let is_prompted = night.is_prompted()?;
        night.press(CHOKE);
        night.stage.game.steps(20);
        let state = night.state(night.stage.guards[0]);
        is_right &= state == "free" && !is_prompted && night.at_work() == 0 && night.faults() == 0;
        said.push(format!("{what}: {state}, prompt {is_prompted}"));
    }
    check(is_right, said.join(". "))
}

/// The checks of the sample. They belong to the group "mod interactions".
pub fn probes(modules: &Modules, combat: Combat) -> Checks {
    let bench = Bench { modules, combat };
    vec![
        ("a choke hold", chokes(&bench, false)),
        ("a choke hold in Classic combat", chokes(&bench, true)),
        ("a silent kill", kills(&bench, false)),
        ("a silent kill in Classic combat", kills(&bench, true)),
        ("no takedown", refuses(&bench)),
    ]
}
