//! The common mods, and how the import finds them in a save and in kjk's
//! install (`docs/vanilla-save-import-plan.md`, "Mods", and
//! `docs/VANILLA-SAVES.md`, "Mods").
//!
//! The game writes every global of its `globalcat.2da` into a save, so the
//! global names show the mods that add globals. Each side, the save's game
//! and kjk's install, gets a fingerprint: the known mods it shows, with the
//! evidence for each.
//!
//! - TSLRCM shows by its 67 globals and its 9 modules. How many of the 67 a
//!   side has tells its version as far as globals can: older versions add
//!   fewer.
//! - M4-78EP shows by its 68 globals and its modules `801dro` to `809dro`.
//! - K1CP shows by its global `K1CP_XOR_SPAWNED` from version 1.10.0 on.
//!   Every version names its own scripts, templates and object tags with
//!   `cp_`. A save older than 1.10.0 shows K1CP when a module it keeps
//!   names one of them. An install shows it by those scripts in its
//!   override folder.
//! - K1R shows by its globals, which all start with `K1R_`, by the 6 game
//!   globals it renames, and by its 3 modules. Version 1.2 has none of
//!   the older versions' `K1R_CRA_CRYST`, and its `K1R_JOLEE_FIGHT` is a
//!   number, not a boolean.
//!
//! kjk loads the mods of the game folder and, for KOTOR 2, the Steam
//! Workshop items the player subscribed to (`vfs::Install::workshop_items`).
//! kjk itself names no mod, so the install is fingerprinted from what kjk
//! reads, as a save is: its global table, its modules, the scripts in its
//! override folders, and the Workshop items it loads. A Workshop item's id
//! names its mod for certain, but only with the mod's globals or modules
//! does it count as the mod.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use fmt_odyssey::gff::{GffStruct, GffValue};
use fmt_odyssey::save::VanillaSave;
use sim::module::Global;
use vfs::Game;

use crate::install::Install;
use crate::report::{Fact, Report};

/// A mod the import knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Known {
    Tslrcm,
    M478ep,
    K1cp,
    K1r,
}

impl Known {
    pub const ALL: [Known; 4] = [Known::Tslrcm, Known::M478ep, Known::K1cp, Known::K1r];

    /// The mod's full name, then the short name players know it by. It
    /// starts in lowercase where the name does not begin a title, so it
    /// reads inside a sentence.
    pub fn name(self) -> &'static str {
        match self {
            Known::Tslrcm => "The Sith Lords Restored Content Mod (TSLRCM)",
            Known::M478ep => "the M4-78 Enhancement Project (M4-78EP)",
            Known::K1cp => "the KOTOR 1 Community Patch (K1CP)",
            Known::K1r => "KOTOR 1 Restoration (K1R)",
        }
    }

    /// The short name, such as `TSLRCM`.
    pub fn short(self) -> &'static str {
        match self {
            Known::Tslrcm => "TSLRCM",
            Known::M478ep => "M4-78EP",
            Known::K1cp => "K1CP",
            Known::K1r => "K1R",
        }
    }

    pub fn game(self) -> Game {
        self.facts().game
    }

    /// The mod this mod needs installed under it: M4-78EP needs TSLRCM.
    pub fn needs(self) -> Option<Known> {
        (self == Known::M478ep).then_some(Known::Tslrcm)
    }

    /// Whether players can get the mod as a Steam Workshop item, which kjk
    /// loads for KOTOR 2.
    pub fn on_workshop(self) -> bool {
        !self.facts().workshop.is_empty()
    }

    /// The name prefix of the mod's own scripts and templates, where it
    /// has one: K1CP's `cp_`.
    pub fn prefix(self) -> Option<&'static str> {
        self.facts().prefix
    }

    /// The known mod of `game` whose own resources are named as `name` is.
    pub fn by_prefix(game: Game, name: &str) -> Option<Known> {
        let name = name.to_ascii_lowercase();
        Known::of(game).find(|known| known.prefix().is_some_and(|it| name.starts_with(it)))
    }

    /// The known mods of `game`.
    pub fn of(game: Game) -> impl Iterator<Item = Known> {
        Known::ALL
            .into_iter()
            .filter(move |known| known.game() == game)
    }

    /// Whether the mod adds global `name`, in any version.
    pub fn adds(self, name: &str) -> bool {
        let facts = self.facts();
        let name = name.to_ascii_lowercase();
        facts
            .globals
            .iter()
            .any(|global| global.eq_ignore_ascii_case(&name))
            || facts.prefixes.iter().any(|prefix| name.starts_with(prefix))
    }

    /// Whether the mod renames the game's own global `name` away, so a save
    /// of the mod lacks it.
    pub fn renames(self, name: &str) -> bool {
        self.facts()
            .renamed
            .iter()
            .any(|global| global.eq_ignore_ascii_case(name))
    }

    /// The globals the mod's newest known version adds, as its table
    /// spells them. K1R adds more, which its prefix `K1R_` finds.
    pub fn globals(self) -> &'static [&'static str] {
        self.facts().globals
    }

    /// The game's own globals the mod renames away.
    pub fn renamed_globals(self) -> &'static [&'static str] {
        self.facts().renamed
    }

    /// The modules the mod adds.
    pub fn modules(self) -> &'static [&'static str] {
        self.facts().modules
    }

    /// Whether the mod adds module `name`.
    pub fn adds_module(self, name: &str) -> bool {
        self.facts()
            .modules
            .iter()
            .any(|module| module.eq_ignore_ascii_case(name))
    }

    /// Global `name` as the mod's table spells it, where the table has it.
    fn spelled(self, name: &str) -> String {
        self.facts()
            .globals
            .iter()
            .chain(self.facts().renamed)
            .find(|global| global.eq_ignore_ascii_case(name))
            .map_or_else(|| name.to_string(), |global| global.to_string())
    }

    fn facts(self) -> &'static Mod {
        match self {
            Known::Tslrcm => &TSLRCM,
            Known::M478ep => &M478EP,
            Known::K1cp => &K1CP,
            Known::K1r => &K1R,
        }
    }
}

impl fmt::Display for Known {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.short())
    }
}

/// What a mod changes that a save or an install shows.
struct Mod {
    game: Game,
    /// The globals its newest known version adds, as its table spells
    /// them.
    globals: &'static [&'static str],
    /// The name prefixes, lowercase, of globals any of its versions adds.
    prefixes: &'static [&'static str],
    /// The game's own globals it renames away.
    renamed: &'static [&'static str],
    /// The modules it adds.
    modules: &'static [&'static str],
    /// Its Steam Workshop items.
    workshop: &'static [u64],
    /// The name prefix of its own scripts and templates, lowercase.
    prefix: Option<&'static str>,
}

/// TSLRCM 1.8.6, as its Steam Workshop copy has it.
static TSLRCM: Mod = Mod {
    game: Game::Kotor2,
    globals: &[
        "262TEL_Hand_Send",
        "CUT_BAO_G0T0_3",
        "CUT_DXUN_REPAIR",
        "CUT_HK47_VS_HK50",
        "000_Atton_Forms",
        "000_Atton_Learn",
        "000_Bao_Learn",
        "000_Bao_Mand_PC",
        "000_Before_Visas_Trn",
        "000_Chano_Dead",
        "000_Clans_Gath",
        "000_Disciple_Found",
        "000_Duel_Fail_2",
        "000_Hand_Jedi_Align",
        "000_HK47_Memory",
        "000_HK_50_Encounter",
        "000_HK_Part",
        "000_HK_Torture",
        "000_Kaevee_Dead",
        "000_Lairgrek_Dead",
        "000_Mand_Dead",
        "000_Mira_Forms",
        "000_Mira_Learn",
        "000_Remote_Dead",
        "000_SkillBest_lvl",
        "000_SkillWorst_lvl",
        "000_T1N1_Dead",
        "000_T3_Astro_Fix",
        "000_Visas_Forms",
        "000_Visas_Learn",
        "003_Bao_FightTech",
        "003_Bao_Forms",
        "003_Bao_Techn",
        "003_Bao_Training",
        "003_Mand_Ship",
        "003_Mand_Trg",
        "003_PC_Died_Vis",
        "003_Visas_Training",
        "003_Visas_Trn_Won",
        "201TEL_HK50_Spawn",
        "262_Sis_Dead",
        "262TEL_HK_Factory",
        "262TEL_Sis_Stun",
        "298TEL_Droid_Cut",
        "299TEL_HK50_Core",
        "299TEL_HK51_Active",
        "299TEL_HK51_Core",
        "300_zbyl_refix",
        "301_Bao_Tienn",
        "301NAR_HK_Spawn",
        "303NAR_HK_Spawn",
        "306NAR_Zhug",
        "401_DXN_Repair",
        "501OND_HK_Spawn",
        "503_INF_Visa",
        "512OND_Bst",
        "512OND_Citi",
        "512OND_Salv",
        "512OND_Thug",
        "601DAN_Battle_Start",
        "601DAN_Door_Chose",
        "601DAN_HK50_Spawn",
        "650DAN_Masters_Dead",
        "903_Atton_Sion",
        "906_Atton_Free",
        "906_HandDisc_Free",
        "906_Visas_Free",
    ],
    prefixes: &[],
    renamed: &[],
    modules: &[
        "012ebo", "225tel", "235tel", "298tel", "299tel", "307nar", "350nar", "908mal", "909mal",
    ],
    workshop: &[485_537_937],
    prefix: None,
};

/// M4-78EP, as the 67 saves with its globals show it. Its Steam Workshop
/// item is 485560877.
static M478EP: Mod = Mod {
    game: Game::Kotor2,
    globals: &[
        "801DRO_FIRST_ENTER",
        "000_Kaah_Dead",
        "000_M478_Army",
        "000_M478_Found",
        "000_T3_worked",
        "000_Vash_Dead",
        "221_Droid_Pet",
        "705KOR_CUTSCENE",
        "800_ENV_open",
        "800_partsquest",
        "800_rapidtransit",
        "800_Telos_Fuel",
        "800DRO_M478_Active",
        "802_c2dead",
        "802_InfoUnit",
        "802_SithDroid_Quest",
        "802DRO_3Items",
        "802DRO_GasLeak",
        "803_ans1",
        "8045_Alt",
        "804_DesDead",
        "804_Export_Bad",
        "804_holo",
        "804_I101",
        "804_I101_lie",
        "804_Loading",
        "804_missdro",
        "804_missdro_q",
        "804_Persuaded",
        "804_RDdead",
        "804_RoboZombie",
        "804_RougeEmpl",
        "804_Rumour",
        "804_Telos_Export",
        "804DRO_mtn_scene",
        "804DRO_PartFound",
        "805_M4_status",
        "805_mute",
        "809DRO_IS18_Talk",
        "DESdone",
        "env_quest01",
        "I101_know",
        "k_powercore_check",
        "M478_Cons_report",
        "M478_Console_01",
        "M478_Console_03",
        "M478_Console_40",
        "M478_Console_41",
        "M478_Console_42",
        "M478_Console_43",
        "M478_Console_44",
        "M478_Console_51",
        "M478_Console_52",
        "M478_Console_53",
        "M478_Console_54",
        "M478_Console_56",
        "M478_Console_57",
        "M478_Console_59",
        "M478_HiddenEnding",
        "RD_done",
        "Station1",
        "Station2",
        "Station3",
        "Station4",
        "TesterDied",
        "TesterDone",
        "TestFight",
        "TestingAccess",
    ],
    prefixes: &[],
    renamed: &[],
    modules: &[
        "801dro", "802dro", "803dro", "804dro", "805dro", "806dro", "807dro", "808dro", "809dro",
    ],
    workshop: &[485_560_877],
    prefix: None,
};

/// K1CP 1.10.0, as its `changes.ini` installs it.
static K1CP: Mod = Mod {
    game: Game::Kotor1,
    globals: &[K1CP_XOR_SPAWNED],
    prefixes: &[],
    renamed: &[],
    modules: &[],
    workshop: &[],
    prefix: Some("cp_"),
};

/// The global K1CP added in version 1.10.0.
pub const K1CP_XOR_SPAWNED: &str = "K1CP_XOR_SPAWNED";

/// K1R 1.2, as its archive installs it.
static K1R: Mod = Mod {
    game: Game::Kotor1,
    globals: &[
        "UNK_PUZM_STATE",
        "UNK_PUZM_TALK",
        "UNK_PUZS_STATE",
        "UNK_PUZS_TALK",
        "UNK_PUZB_TALK",
        "UNK_PUZB_DONE",
    ],
    prefixes: &["k1r_"],
    renamed: &[
        "UNK_PUZG_DONE",
        "UNK_PUZD_FINAL",
        "UNK_PUZD_STATE",
        "UNK_PUZE_FINAL",
        "UNK_PUZE_STATE",
        "UNK_PUZF_FINAL",
    ],
    modules: &["tar_m03ac", "stunt_56b", "k1r_paztourney"],
    workshop: &[],
    prefix: None,
};

/// How many globals K1R 1.2 adds, its 6 renamed ones among them.
const K1R_12_GLOBALS: usize = 59;
/// The global that only K1R before 1.2 adds.
const K1R_OLD_GLOBAL: &str = "k1r_cra_cryst";
/// The global K1R 1.2 made a number, which older versions have as a
/// boolean.
const K1R_JOLEE_FIGHT: &str = "k1r_jolee_fight";

/// A mod's version, as far as a fingerprint can tell it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Version {
    /// How many of the globals of the mod's newest known version the side
    /// has: TSLRCM's and M4-78EP's.
    Globals { found: usize, of: usize },
    /// K1CP 1.10.0 or later.
    K1cpSince110,
    /// K1CP before 1.10.0.
    K1cpBefore110,
    /// K1R 1.2.
    K1r12,
    /// K1R before 1.2.
    K1rBefore12,
    /// The evidence does not tell the version.
    Unknown,
}

impl Version {
    /// The version in words, after "had" or "has" and the mod's name.
    pub fn words(self) -> Option<String> {
        match self {
            Version::Globals { found, of } if found == of => Some(format!(
                "with all {of} of the global variables its newest version adds"
            )),
            Version::Globals { found, of } => Some(format!(
                "in an older version, with {found} of the {of} global variables its newest version adds"
            )),
            Version::K1cpSince110 => Some("in version 1.10.0 or later".to_string()),
            Version::K1cpBefore110 => Some("in a version older than 1.10.0".to_string()),
            Version::K1r12 => Some("in version 1.2".to_string()),
            Version::K1rBefore12 => Some("in a version older than 1.2".to_string()),
            Version::Unknown => None,
        }
    }
}

/// A known mod as one side shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub by: Known,
    pub version: Version,
    /// The mod's globals the side has, lowercase.
    pub globals: BTreeSet<String>,
    /// The mod's modules the side has.
    pub modules: BTreeSet<String>,
    /// How many of the mod's own scripts, templates and tags the side names
    /// (K1CP's).
    pub resources: usize,
    /// The mod's Steam Workshop item, when kjk loads it.
    pub workshop: Option<u64>,
}

impl Found {
    /// The evidence, in words.
    pub fn evidence(&self) -> String {
        let mut signs = Vec::new();
        if !self.globals.is_empty() {
            signs.push(format!("{} of its globals", self.globals.len()));
        }
        if !self.modules.is_empty() {
            let modules: Vec<&str> = self.modules.iter().map(String::as_str).collect();
            signs.push(format!(
                "{} {}",
                if modules.len() == 1 {
                    "its module"
                } else {
                    "its modules"
                },
                listed(&modules)
            ));
        }
        if self.resources > 0 {
            signs.push(format!(
                "{} of its own scripts, templates and tags",
                self.resources
            ));
        }
        if let Some(item) = self.workshop {
            signs.push(format!("Steam Workshop item {item}"));
        }
        listed(&signs)
    }
}

/// The known mods one side shows: the save's game, or kjk's install.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Fingerprint {
    /// In the order of `Known`.
    pub mods: Vec<Found>,
}

impl Fingerprint {
    /// The fingerprint of `game` from a side's globals and their kinds,
    /// its modules, the names of its resources and the Steam Workshop items
    /// kjk loads.
    pub fn of(
        game: Game,
        globals: &[(String, Global)],
        modules: &BTreeSet<String>,
        resources: &BTreeSet<String>,
        workshop: &[u64],
    ) -> Fingerprint {
        let mut mods = Vec::new();
        for by in Known::of(game) {
            let facts = by.facts();
            let found = Found {
                by,
                version: Version::Unknown,
                globals: globals
                    .iter()
                    .filter(|(name, _)| by.adds(name))
                    .map(|(name, _)| name.to_ascii_lowercase())
                    .collect(),
                modules: modules
                    .iter()
                    .filter(|module| by.adds_module(module))
                    .cloned()
                    .collect(),
                resources: facts.prefix.map_or(0, |prefix| {
                    resources
                        .iter()
                        .filter(|name| name.starts_with(prefix))
                        .count()
                }),
                workshop: workshop
                    .iter()
                    .copied()
                    .find(|item| facts.workshop.contains(item)),
            };
            if found.globals.is_empty() && found.modules.is_empty() && found.resources == 0 {
                continue;
            }
            let version = version(&found, globals);
            mods.push(Found { version, ..found });
        }
        Fingerprint { mods }
    }

    /// The fingerprint of the save's game. Without `GLOBALVARS.res` it
    /// rests on the modules alone.
    pub fn of_save(save: &VanillaSave, game: Game) -> Fingerprint {
        let mut globals: Vec<(String, Global)> = Vec::new();
        if let Ok(saved) = &save.globals {
            let mut named = |names: Vec<&String>, kind: Global| {
                globals.extend(names.into_iter().map(|name| (name.clone(), kind)));
            };
            named(
                saved.booleans.iter().map(|(name, _)| name).collect(),
                Global::Boolean,
            );
            named(
                saved.numbers.iter().map(|(name, _)| name).collect(),
                Global::Number,
            );
            named(
                saved.strings.iter().map(|(name, _)| name).collect(),
                Global::String,
            );
            named(
                saved.locations.iter().map(|(name, _)| name).collect(),
                Global::Location,
            );
        }
        let mut modules: BTreeSet<String> = save.game.as_ref().map_or(BTreeSet::new(), |game| {
            game.modules
                .iter()
                .map(|module| module.name.to_ascii_lowercase())
                .collect()
        });
        if let Ok(info) = &save.info
            && !info.last_module.is_empty()
        {
            modules.insert(info.last_module.to_ascii_lowercase());
        }
        Fingerprint::of(game, &globals, &modules, &resources(save, game), &[])
    }

    /// The fingerprint of kjk's install.
    pub fn of_install(install: &Install) -> Fingerprint {
        let globals: Vec<(String, Global)> = install
            .globals
            .iter()
            .map(|(name, kind)| (name.clone(), *kind))
            .collect();
        let modules: BTreeSet<String> = install
            .modules()
            .into_iter()
            .map(|module| module.to_ascii_lowercase())
            .collect();
        let scripts: BTreeSet<String> = install.sources.scripts.iter().cloned().collect();
        Fingerprint::of(
            install.game,
            &globals,
            &modules,
            &scripts,
            &install.sources.workshop,
        )
    }

    pub fn get(&self, by: Known) -> Option<&Found> {
        self.mods.iter().find(|found| found.by == by)
    }

    pub fn has(&self, by: Known) -> bool {
        self.get(by).is_some()
    }

    /// The known mods found, by their short names.
    pub fn names(&self) -> Vec<&'static str> {
        self.mods.iter().map(|found| found.by.short()).collect()
    }
}

/// The version `found` shows, with every global of its side and its kind.
fn version(found: &Found, globals: &[(String, Global)]) -> Version {
    match found.by {
        Known::Tslrcm | Known::M478ep if found.globals.is_empty() => Version::Unknown,
        Known::Tslrcm | Known::M478ep => Version::Globals {
            found: found.globals.len(),
            of: found.by.facts().globals.len(),
        },
        Known::K1cp
            if found
                .globals
                .contains(&K1CP_XOR_SPAWNED.to_ascii_lowercase()) =>
        {
            Version::K1cpSince110
        }
        Known::K1cp => Version::K1cpBefore110,
        Known::K1r if found.globals.is_empty() => Version::Unknown,
        Known::K1r => {
            let jolee_boolean = globals.iter().any(|(name, kind)| {
                name.eq_ignore_ascii_case(K1R_JOLEE_FIGHT) && *kind == Global::Boolean
            });
            if found.globals.contains(K1R_OLD_GLOBAL) || jolee_boolean {
                Version::K1rBefore12
            } else if found.globals.len() == K1R_12_GLOBALS {
                Version::K1r12
            } else {
                Version::Unknown
            }
        }
    }
}

/// The names of the resources and objects the save's kept modules use that
/// a known mod of `game` names as its own, lowercase: every resref and
/// every tag in their `Module.ifo`, `.git` and `.are`. K1CP gives its own
/// objects tags that start with `cp_`, such as `cp_ebo41_wallcmp`.
fn resources(save: &VanillaSave, game: Game) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let Ok(archive) = &save.game else {
        return found;
    };
    for module in &archive.modules {
        let Ok(module) = &module.archive else {
            continue;
        };
        let roots = [
            module.info.as_ref().ok().map(|info| &info.raw.root),
            module.git.as_ref().ok().map(|git| &git.raw.root),
            module.are.as_ref().ok().map(|are| &are.root),
        ];
        for root in roots.into_iter().flatten() {
            walk(root, game, &mut found);
        }
    }
    found
}

/// Adds every resref and tag under `node` that a known mod of `game` names
/// as its own. The GFF reader already bounds how deep a tree goes.
fn walk(node: &GffStruct, game: Game, found: &mut BTreeSet<String>) {
    for field in &node.fields {
        let name = match &field.value {
            GffValue::ResRef(bytes) => bytes,
            GffValue::String(bytes) if field.label == b"Tag" => bytes,
            GffValue::Struct(inner) => {
                walk(inner, game, found);
                continue;
            }
            GffValue::List(list) => {
                for inner in list {
                    walk(inner, game, found);
                }
                continue;
            }
            _ => continue,
        };
        let name = fmt_odyssey::code_page(name).to_ascii_lowercase();
        if Known::by_prefix(game, &name).is_some() {
            found.insert(name);
        }
    }
}

/// The known mod module `name` of `game` comes from, if one adds it.
pub fn of_module(game: Game, name: &str) -> Option<Known> {
    Known::of(game).find(|known| known.adds_module(name))
}

/// The known mod an install's layer of module `module` belongs to: the mod
/// that adds the module, the mod of the Steam Workshop item the layer is
/// in, or else the one known mod of the install that ships modules.
pub fn of_layer(install: &Fingerprint, game: Game, module: &str, layer: &str) -> Option<Known> {
    if let Some(by) = of_module(game, module) {
        return Some(by);
    }
    let item: Option<u64> = layer
        .strip_prefix("workshop/")
        .and_then(|rest| rest.split('/').next())
        .and_then(|id| id.parse().ok());
    if let Some(item) = item {
        return Known::of(game).find(|known| known.facts().workshop.contains(&item));
    }
    let shipping: Vec<Known> = install
        .mods
        .iter()
        .map(|found| found.by)
        .filter(|by| *by != Known::M478ep)
        .collect();
    match shipping.as_slice() {
        [only] => Some(*only),
        _ => None,
    }
}

/// `items` joined as a list in words: "a", "a and b", "a, b and c".
pub fn listed<T: AsRef<str>>(items: &[T]) -> String {
    match items {
        [] => String::new(),
        [only] => only.as_ref().to_string(),
        [rest @ .., last] => format!(
            "{} and {}",
            rest.iter()
                .map(AsRef::as_ref)
                .collect::<Vec<_>>()
                .join(", "),
            last.as_ref()
        ),
    }
}

/// The two fingerprints an import compares.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Compared {
    pub save: Fingerprint,
    pub install: Fingerprint,
}

/// Pushes the report's facts of the mods of the save's game and of kjk's
/// install. `undeclared` are the save's globals the install does not
/// declare, and `lacking` the install's globals the save lacks. Each goes
/// to the known mod that adds it, and the rest are reported as globals of
/// no known mod.
pub(crate) fn compare(
    game: Game,
    compared: &Compared,
    undeclared: Vec<String>,
    lacking: Vec<String>,
    report: &mut Report,
) {
    let (save, install) = (&compared.save, &compared.install);
    let mut undeclared: Vec<String> = undeclared;
    let mut lacking: Vec<String> = lacking;
    // Takes the names `of` claims out of `names`, as the mod spells them.
    let take = |names: &mut Vec<String>, by: Known, of: &dyn Fn(&str) -> bool| {
        let (claimed, rest): (Vec<String>, Vec<String>) =
            names.drain(..).partition(|name| of(name));
        *names = rest;
        let mut claimed: Vec<String> = claimed.iter().map(|name| by.spelled(name)).collect();
        claimed.sort_by_key(|name| name.to_ascii_lowercase());
        claimed
    };
    for by in Known::of(game) {
        let left_out = take(&mut undeclared, by, &|name| by.adds(name));
        let unset = take(&mut lacking, by, &|name| by.adds(name));
        let renamed = if save.has(by) && !install.has(by) {
            take(&mut lacking, by, &|name| by.renames(name))
        } else {
            Vec::new()
        };
        match (save.get(by), install.get(by)) {
            (Some(found), None) => report.push(Fact::SaveMod {
                by,
                version: found.version,
                globals: left_out,
                renamed,
            }),
            (None, Some(found)) => report.push(Fact::InstallMod {
                by,
                version: found.version,
                globals: unset.len(),
            }),
            (Some(saved), Some(installed)) => {
                if left_out.is_empty() && unset.is_empty() && saved.version == installed.version {
                    report.push(Fact::ModsMatch {
                        by,
                        version: saved.version,
                    });
                } else {
                    report.push(Fact::ModVersions {
                        by,
                        save: saved.version,
                        install: installed.version,
                        unset,
                        left_out,
                    });
                }
            }
            (None, None) => {}
        }
    }
    if !undeclared.is_empty() {
        report.push(Fact::UndeclaredGlobals { names: undeclared });
    }
    if !lacking.is_empty() {
        report.push(Fact::UnknownInstallGlobals {
            count: lacking.len(),
        });
    }
}

/// The placements that mods in kjk's install added or changed and that the
/// save's game did not have, collected module by module for one line of
/// the report for each mod.
#[derive(Debug, Default)]
pub(crate) struct Spared {
    by_mod: BTreeMap<Option<Known>, (Vec<String>, usize)>,
}

impl Spared {
    pub fn add(&mut self, by: Option<Known>, module: &str, count: usize) {
        if count == 0 {
            return;
        }
        let (modules, total) = self.by_mod.entry(by).or_default();
        modules.push(module.to_string());
        *total += count;
    }

    pub fn report(self, report: &mut Report) {
        for (by, (modules, count)) in self.by_mod {
            report.push(Fact::ModPlacements { by, modules, count });
        }
    }
}
