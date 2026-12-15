//! The probes of a chosen feat attack (`combat::picks`), on the proving
//! ground, no install:
//! - the next-feat action moves a gun round the lines known, the first known
//!   first, and its alternate takes the choice; each gun type keeps its own;
//! - one line known leaves nothing to cycle; a single blade has no choice;
//! - a melee feat attack chosen on the action bar switches a single blade's
//!   style, and two blades take it as their choice as before;
//! - two blades and a double-bladed weapon carry none until one is chosen,
//!   each known line in turn, then none, each its own; only the lines known;
//! - a blow carries the chosen line's feat, and only Flurry's attacks faster;
//! - a single blade in the fast style deals more with Flurry, by rank;
//! - a script's talent chooses its line, one known, one the weapon takes;
//! - with every rank known, the HUD shows each line's highest rank;
//! - the choices come back from a snapshot, and from an old one as none;
//! - the action comes back whole from its bytes.

use super::SimWorld;
use crate::action::Action;
use crate::combat::Sheet;
use crate::combat::bar::FeatLine;
use crate::combat::picks::{Melee, Picks, PicksWire as _, Shown};
use crate::combat::saber::{Kit, Style};
use crate::combat::sheet::{Blaster, Delivery, SaberShape, Weapon, feats};
use crate::combat::specials::Special;
use crate::input::{Command, Seat, TickInput};
use crate::probe::{Checks, check};
use crate::wire::{Reader, Writer};
use crate::{StepReason, WorldConfig};
use rules::saber_moves::styles;

/// The dev soldier's weapon, as `delivery` in the hands `hands`.
pub(crate) fn holding(delivery: Delivery, hands: usize, known: &[u16]) -> Sheet {
    let mut sheet = Sheet::dev_soldier();
    let mut weapon: Weapon = sheet.main_weapon();
    weapon.delivery = delivery;
    weapon.proficiency = None;
    sheet.weapons = [Some(weapon), (hands > 1).then_some(weapon)];
    sheet.feats = known.iter().fold(sheet.feats, |rows, row| rows.with(*row));
    sheet
}

const GUN_LINES: [u16; 3] = [
    feats::POWER_BLAST[0],
    feats::RAPID_SHOT[0],
    feats::SNIPER_SHOT[0],
];
const BLADE_LINES: [u16; 3] = [
    feats::POWER_ATTACK[0],
    feats::CRITICAL_STRIKE[0],
    feats::FLURRY[0],
];

fn dual(known: &[u16]) -> Sheet {
    holding(Delivery::Saber(SaberShape::Single), 2, known)
}

fn staff(known: &[u16]) -> Sheet {
    holding(Delivery::Saber(SaberShape::Staff), 1, known)
}

fn pistol(known: &[u16]) -> Sheet {
    holding(Delivery::Blaster(Blaster::Pistol), 1, known)
}

/// The next-feat action, through the world: the special after each press.
fn gun_cycle() -> Result<String, String> {
    // Seats' actions run with the scripts' step: a library, here an empty one.
    let library = crate::probe::library::<String>("void ActionWait(float fSeconds);", []);
    let level = crate::determinism::proving_ground().with_scripts(library);
    let config = WorldConfig {
        sheet: pistol(&GUN_LINES),
        ..WorldConfig::one_seat()
    };
    let mut world = SimWorld::new(config, level).map_err(|error| error.to_string())?;
    let mut seen = Vec::new();
    for tick in 1..=4 {
        let mut input = TickInput::default();
        input.insert(Seat(0), Command::default());
        if tick > 1 {
            input.act(Seat(0), Action::NextFeat { hand: 0 });
        }
        let snapshot = crate::step(&mut world, tick, &input, 8, StepReason::Authority);
        let sheet = snapshot.body(Seat(0)).and_then(|body| body.sheet);
        seen.push(sheet.and_then(|sheet| Special::of(&sheet, Blaster::Pistol)));
    }
    let want = [
        Special::PowerBlast(1),
        Special::RapidShot(1),
        Special::SniperShot(1),
        Special::PowerBlast(1),
    ]
    .map(Some);
    check(seen == want, format!("{seen:?}"))
}

/// Each gun type keeps its own choice. A gun type with no choice takes the
/// first line known, whatever the type. A line lost falls back to the first
/// line still known.
fn gun_types_apart() -> Result<String, String> {
    let mut sheet = pistol(&GUN_LINES);
    Picks::next(&mut sheet, 0);
    let pistol_now = Special::of(&sheet, Blaster::Pistol);
    let rifle_now = Special::of(&sheet, Blaster::Rifle);
    let mut forgot = sheet;
    forgot.feats = pistol(&[GUN_LINES[0]]).feats;
    let fell_back = Special::of(&forgot, Blaster::Pistol);
    check(
        pistol_now == Some(Special::RapidShot(1))
            && rifle_now == Some(Special::PowerBlast(1))
            && fell_back == Some(Special::PowerBlast(1)),
        format!("pistol {pistol_now:?}, rifle {rifle_now:?}, line lost {fell_back:?}"),
    )
}

/// Nothing to cycle: one gun line known, or a single blade whatever it knows.
fn nothing_to_cycle() -> Result<String, String> {
    let mut one = pistol(&[GUN_LINES[1]]);
    let mut single = holding(Delivery::Saber(SaberShape::Single), 1, &BLADE_LINES);
    let moved = [Picks::next(&mut one, 0), Picks::next(&mut single, 0)];
    let shown = [Picks::shown(&one, 0), Picks::shown(&single, 0)];
    check(
        moved == [false, false] && shown == [None, None],
        format!("moved {moved:?}, shown {shown:?}"),
    )
}

/// How many steps of 8 ms the bar probe waits after a choice: longer than
/// any weapon timer the proving ground's fighter runs.
const SETTLE_STEPS: u32 = 150;

/// A fighter's style and the two blades' feat choice.
type StyleAndChoice = (Option<Style>, [Melee; 2]);

/// The style and the two blades' feat choice after each feat attack chosen
/// on the action bar (`Action::Feat`), through the world, the first before
/// any choice.
fn bar_choices(sheet: Sheet, lines: &[FeatLine]) -> Result<Vec<StyleAndChoice>, String> {
    let library = crate::probe::library::<String>("void ActionWait(float fSeconds);", []);
    let level = crate::determinism::proving_ground().with_scripts(library);
    let config = WorldConfig {
        sheet,
        ..WorldConfig::one_seat()
    };
    let mut world = SimWorld::new(config, level).map_err(|error| error.to_string())?;
    let mut tick = 0;
    let mut seen = Vec::new();
    for line in std::iter::once(None).chain(lines.iter().copied().map(Some)) {
        let mut snapshot = None;
        for at in 0..SETTLE_STEPS {
            tick += 1;
            let mut input = TickInput::default();
            input.insert(Seat(0), Command::default());
            if let Some(line) = line.filter(|_| at == 0) {
                input.act(Seat(0), Action::Feat { hand: 0, line });
            }
            snapshot = Some(crate::step(
                &mut world,
                tick,
                &input,
                8,
                StepReason::Authority,
            ));
        }
        let body = snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.body(Seat(0)));
        let style = body
            .and_then(|body| body.fighter)
            .and_then(|fighter| fighter.saber.style);
        let picks = body
            .and_then(|body| body.sheet)
            .map(|sheet| sheet.picks.blades());
        seen.push((style, picks.ok_or("no sheet")?));
    }
    Ok(seen)
}

/// The melee feat attacks chosen on the action bar. With one blade, Flurry,
/// Power Attack and Critical Strike switch it to the fast, strong and
/// medium style, and the feat choice stays empty. A feat the character
/// does not know changes nothing. With two blades each choice is taken as
/// the pair's feat attack as before, and the pair keeps the dual style.
fn bar_feat_styles() -> Result<String, String> {
    let lines = [
        FeatLine::Flurry,
        FeatLine::PowerAttack,
        FeatLine::CriticalStrike,
    ];
    let single = holding(Delivery::Saber(SaberShape::Single), 1, &BLADE_LINES);
    let one = bar_choices(single, &lines)?;
    let none = [Melee::None; 2];
    let one_want = [
        (Some(Style::Medium), none),
        (Some(Style::Fast), none),
        (Some(Style::Strong), none),
        (Some(Style::Medium), none),
    ];
    let unknown = holding(Delivery::Saber(SaberShape::Single), 1, &BLADE_LINES[1..2]);
    let refused = bar_choices(unknown, &[FeatLine::Flurry])?;
    let refused_want = [(Some(Style::Medium), none), (Some(Style::Medium), none)];
    let pair = bar_choices(dual(&BLADE_LINES), &lines)?;
    let chose = |melee| (Some(Style::Dual), [melee, Melee::None]);
    let pair_want = [
        chose(Melee::None),
        chose(Melee::Flurry),
        chose(Melee::Power),
        chose(Melee::Critical),
    ];
    check(
        one == one_want && refused == refused_want && pair == pair_want,
        format!("one blade {one:?}; Flurry not known {refused:?}; two blades {pair:?}"),
    )
}

/// The blade lines in turn, then none; each weapon's its own.
fn blade_cycle() -> Result<String, String> {
    let lines = |make: fn(&[u16]) -> Sheet, known: &[u16], at: usize| {
        let mut sheet = make(known);
        let mut seen = vec![sheet.picks.blades()[at]];
        for _ in 0..4 {
            Picks::next(&mut sheet, 0);
            seen.push(sheet.picks.blades()[at]);
        }
        seen
    };
    let every = [
        Melee::None,
        Melee::Power,
        Melee::Critical,
        Melee::Flurry,
        Melee::None,
    ];
    let (pair, two) = (lines(dual, &BLADE_LINES, 0), lines(staff, &BLADE_LINES, 1));
    let some = lines(dual, &BLADE_LINES[1..2], 0);
    let some_want = [
        Melee::None,
        Melee::Critical,
        Melee::None,
        Melee::Critical,
        Melee::None,
    ];
    let mut apart = dual(&BLADE_LINES);
    Picks::next(&mut apart, 0);
    let none_known = lines(dual, &[], 0);
    check(
        pair == every
            && two == every
            && some == some_want
            && apart.picks.blades()[1] == Melee::None
            && none_known == [Melee::None; 5],
        format!("dual {pair:?}, staff {two:?}, critical alone {some:?}, none known {none_known:?}"),
    )
}

/// A quick blow's cadence (ms), well under a whole roll's.
const QUICK_MS: u32 = 300;

/// A blow carries the line chosen; only Flurry's attacks faster. Two blades
/// or a double-bladed one carrying Flurry swing `FLURRY_SPEED` faster, a
/// quick blow counts its cadence that much over, and one after a pause
/// counts a whole roll, no more (issue 481).
fn blows_carry() -> Result<String, String> {
    let chosen = |presses: usize, style: Style, make: fn(&[u16]) -> Sheet| {
        let mut sheet = make(&BLADE_LINES);
        for _ in 0..presses {
            Picks::next(&mut sheet, 0);
        }
        let kit = Kit::of(&sheet);
        (
            kit.swing(style, sheet.main_weapon(), crate::combat::passive::Game::K1),
            (
                kit.paced(style, QUICK_MS),
                kit.paced(style, WHOLE),
                kit.attack_speed(style),
            ),
            sheet.main_weapon(),
        )
    };
    let mut wrong = Vec::new();
    let plain = (QUICK_MS, WHOLE, 1000);
    let quick_flurry = QUICK_MS * u32::from(styles::FLURRY_SPEED[0]) / 1000;
    for (style, make) in [
        (Style::Dual, dual as fn(&[u16]) -> Sheet),
        (Style::Staff, staff),
    ] {
        let (none, none_pace, base) = chosen(0, style, make);
        let (power, power_pace, _) = chosen(1, style, make);
        let (critical, critical_pace, _) = chosen(2, style, make);
        let (flurry, flurry_pace, _) = chosen(3, style, make);
        let right = none == base
            && none_pace == plain
            && power.damage_bonus == base.damage_bonus + styles::POWER_ATTACK[0]
            && power.attack_bonus == base.attack_bonus - styles::POWER_ATTACK_PENALTY
            && power_pace == plain
            && critical.crit_threat == base.crit_threat.max(1) * styles::CRITICAL_THREAT
            && critical_pace == plain
            && flurry.attack_bonus == base.attack_bonus - styles::FLURRY_PENALTY[0]
            && flurry_pace == (quick_flurry, WHOLE, styles::FLURRY_SPEED[0]);
        if !right {
            wrong.push(format!("{} {flurry_pace:?}", style.name()));
        }
    }
    let unfeated = Kit::default();
    let strong_whole = WHOLE * u32::from(styles::STRONG_DAMAGE) / 1000;
    check(
        wrong.is_empty()
            && unfeated.paced(Style::Fast, QUICK_MS) == QUICK_MS
            && unfeated.paced(Style::Medium, WHOLE) == WHOLE
            && unfeated.paced(Style::Strong, WHOLE) == strong_whole,
        format!("wrong: {wrong:?}"),
    )
}

/// A whole roll's cadence (ms): a blow after a pause.
const WHOLE: u32 = crate::combat::damage::WHOLE_CADENCE_MS;

/// A single blade in the fast style with Flurry, at each rank, deals
/// `FAST_DAMAGE` of each blow, quick or after a pause, and attacks no
/// faster; in the medium style it deals each blow as it is. The strong
/// style counts up to `STRONG_TIME_MS` of time between attacks, the others
/// a whole roll's (issue 481).
fn fast_style_damage() -> Result<String, String> {
    let ranks = [1u8, 2, 3];
    let mut wrong = Vec::new();
    for (rank, flurry) in ranks.into_iter().enumerate() {
        let kit = Kit {
            flurry,
            ..Kit::default()
        };
        let times = u32::from(styles::FAST_DAMAGE[rank]);
        let got = [
            kit.paced(Style::Fast, QUICK_MS),
            kit.paced(Style::Fast, WHOLE),
            kit.paced(Style::Medium, QUICK_MS),
            u32::from(kit.attack_speed(Style::Fast)),
        ];
        let want = [
            QUICK_MS * times / 1000,
            WHOLE * times / 1000,
            QUICK_MS,
            1000,
        ];
        if got != want {
            wrong.push(format!("rank {rank}: {got:?}, wanted {want:?}"));
        }
    }
    let longest = [
        Style::Fast,
        Style::Medium,
        Style::Strong,
        Style::Dual,
        Style::Staff,
    ]
    .map(|style| Kit::whole_ms(Some(style)));
    let longest_want = [WHOLE, WHOLE, styles::STRONG_TIME_MS, WHOLE, WHOLE];
    check(
        wrong.is_empty() && longest == longest_want,
        format!("wrong: {wrong:?}; longest time counted by style {longest:?}"),
    )
}

/// A script's talent chooses a line the weapon takes and the sheet holds,
/// if none is chosen: a choice made stands, and a gun's own line needs none.
fn talent_chooses() -> Result<String, String> {
    let mut blades = dual(&BLADE_LINES[..1]);
    let taken = Picks::choose(&mut blades, 0, BLADE_LINES[0]);
    let again = Picks::choose(&mut blades, 0, BLADE_LINES[0]);
    let unknown = Picks::choose(&mut blades, 0, BLADE_LINES[2]);
    let gun_row = Picks::choose(&mut blades, 0, GUN_LINES[1]);
    let mut gun = pistol(&GUN_LINES);
    let own_line = Picks::choose(&mut gun, 0, GUN_LINES[0]);
    let gun_taken = Picks::choose(&mut gun, 0, GUN_LINES[2]);
    let overruled = Picks::choose(&mut gun, 0, GUN_LINES[1]);
    let mut player_chose = dual(&BLADE_LINES);
    Picks::next(&mut player_chose, 0);
    let blade_overruled = Picks::choose(&mut player_chose, 0, BLADE_LINES[2]);
    let mut single = holding(Delivery::Saber(SaberShape::Single), 1, &BLADE_LINES);
    let single_taken = Picks::choose(&mut single, 0, BLADE_LINES[0]);
    check(
        taken
            && !again
            && !unknown
            && !gun_row
            && blades.picks.blades()[0] == Melee::Power
            && !own_line
            && gun_taken
            && !overruled
            && !blade_overruled
            && Special::of(&gun, Blaster::Pistol) == Some(Special::SniperShot(1))
            && !single_taken,
        format!(
            "taken {taken}, again {again}, unknown {unknown}, gun row {gun_row}, own line {own_line}, gun {gun_taken}, overruled {overruled} {blade_overruled}, single {single_taken}"
        ),
    )
}

/// What the HUD is told.
fn shown() -> Result<String, String> {
    let mut blades = dual(&BLADE_LINES);
    let before = Picks::shown(&blades, 0);
    Picks::next(&mut blades, 0);
    let after = Picks::shown(&blades, 0);
    let gun = Picks::shown(&pistol(&GUN_LINES), 0);
    check(
        before == Some(Shown::Nothing)
            && after == Some(Shown::Feat(BLADE_LINES[0]))
            && gun == Some(Shown::Feat(GUN_LINES[0])),
        format!("before {before:?}, after {after:?}, gun {gun:?}"),
    )
}

/// Every rank of each melee line known: two blades and a double-bladed
/// weapon show the line's highest rank, Master Flurry among them (issue
/// 352), and a script's talent of that rank chooses its line.
fn highest_rank_shown() -> Result<String, String> {
    let chains: [(Melee, [u16; 3]); 3] = [
        (Melee::Power, feats::POWER_ATTACK),
        (Melee::Critical, feats::CRITICAL_STRIKE),
        (Melee::Flurry, feats::FLURRY_RANKS),
    ];
    let every: Vec<u16> = chains.iter().flat_map(|(_, rows)| *rows).collect();
    let mut wrong = Vec::new();
    for (make, at, weapon) in [
        (dual as fn(&[u16]) -> Sheet, 0, "dual"),
        (staff, 1, "staff"),
    ] {
        let mut sheet = make(&every);
        for (line, rows) in chains {
            Picks::next(&mut sheet, 0);
            let shown = Picks::shown(&sheet, 0);
            let mut talent = make(&every);
            let chose = Picks::choose(&mut talent, 0, rows[2]);
            if shown != Some(Shown::Feat(rows[2])) || !chose || talent.picks.blades()[at] != line {
                wrong.push(format!(
                    "{weapon} {line:?} shows {shown:?}, talent chose {chose}"
                ));
            }
        }
    }
    check(wrong.is_empty(), format!("wrong: {wrong:?}"))
}

/// The choices through their bytes, and the action through its.
fn round_trip() -> Result<String, String> {
    let mut sheet = pistol(&GUN_LINES);
    Picks::next(&mut sheet, 0);
    let mut out = Writer::default();
    sheet.picks.encode(&mut out);
    let got = Picks::decode(&mut Reader::new("picks", &out.0), true, true, true, true)
        .map_err(|e| format!("{e:?}"))?;
    let action = Action::NextFeat { hand: 1 };
    let back = Action::from_bytes(&action.to_bytes());
    check(
        got == sheet.picks && back == Ok(action),
        format!("sent {:?}, read {got:?}, action {back:?}", sheet.picks),
    )
}

/// The combat AI's choice (`Picks::steer`) on each weapon, and the
/// player's mark that stops it. Each row is one case: the sheet, the feat
/// row the AI steers to, and whether the line changes. The AI's own choice
/// leaves no mark, so it may steer the same weapon again. The mark comes
/// back from its bytes, and old bytes read no mark.
fn steered() -> Result<String, String> {
    let picked = |mut sheet: Sheet| {
        Picks::next(&mut sheet, 0);
        sheet
    };
    let clicked = |mut sheet: Sheet| {
        Picks::set(&mut sheet, 0, FeatLine::PowerBlast);
        sheet
    };
    let steered_once = |mut sheet: Sheet, row: u16| {
        Picks::steer(&mut sheet, 0, row);
        sheet
    };
    let single = holding(Delivery::Saber(SaberShape::Single), 1, &BLADE_LINES);
    let cases: [(&str, Sheet, u16, bool); 11] = [
        ("two blades", dual(&BLADE_LINES), BLADE_LINES[2], true),
        ("a staff", staff(&BLADE_LINES), BLADE_LINES[0], true),
        ("a pistol", pistol(&GUN_LINES), GUN_LINES[2], true),
        (
            "a pistol's own line",
            pistol(&GUN_LINES),
            GUN_LINES[0],
            false,
        ),
        (
            "an unknown line",
            dual(&BLADE_LINES[..1]),
            BLADE_LINES[2],
            false,
        ),
        ("a single blade", single, BLADE_LINES[0], false),
        (
            "blades the player picked",
            picked(dual(&BLADE_LINES)),
            BLADE_LINES[2],
            false,
        ),
        (
            "a pistol the player picked",
            picked(pistol(&GUN_LINES)),
            GUN_LINES[2],
            false,
        ),
        (
            "a pistol whose line in use the player clicked",
            clicked(pistol(&GUN_LINES)),
            GUN_LINES[2],
            false,
        ),
        (
            "the line in use",
            steered_once(dual(&BLADE_LINES), BLADE_LINES[2]),
            BLADE_LINES[2],
            false,
        ),
        (
            "after the AI's own choice",
            steered_once(dual(&BLADE_LINES), BLADE_LINES[2]),
            BLADE_LINES[0],
            true,
        ),
    ];
    let mut wrong: Vec<String> = cases
        .into_iter()
        .filter_map(|(name, mut sheet, row, expected)| {
            let changed = Picks::steer(&mut sheet, 0, row);
            (changed != expected).then(|| format!("{name} changed {changed}"))
        })
        .collect();
    let marked = picked(dual(&BLADE_LINES));
    let mut out = Writer::default();
    marked.picks.encode(&mut out);
    let back = Picks::decode(&mut Reader::new("picks", &out.0), true, true, true, true);
    let mut old = Writer::default();
    marked.picks.encode_as(&mut old, false, false);
    let mut unmarked = marked;
    unmarked.picks = Picks::decode(&mut Reader::new("picks", &old.0), true, true, false, false)
        .map_err(|e| format!("{e:?}"))?;
    if back != Ok(marked.picks) {
        wrong.push(format!("read back {back:?}"));
    }
    if !Picks::steer(&mut unmarked, 0, BLADE_LINES[2]) {
        wrong.push("old bytes kept the player's mark".into());
    }
    // Clicking the line in use changes no line, but marks the slot.
    let mut gun = pistol(&GUN_LINES);
    let line_changed = Picks::set(&mut gun, 0, FeatLine::PowerBlast);
    if line_changed || !Picks::player_picked(&gun, 0) {
        wrong.push(format!("a click on the line in use changed {line_changed}"));
    }
    // Choosing a single-blade feat style on the action bar marks the single
    // blade so the AI keeps it, while `Picks::steer` still leaves single
    // blades alone.
    let mut single_picked = holding(Delivery::Saber(SaberShape::Single), 1, &BLADE_LINES);
    let _ = Picks::set(&mut single_picked, 0, FeatLine::Flurry);
    if !Picks::player_picked(&single_picked, 0) {
        wrong.push("single-blade action bar feat did not mark player_picked".into());
    }
    check(wrong.is_empty(), format!("wrong: {wrong:?}"))
}

/// The combat AI's feat lines through `Picks` (`kjk sim probes --only
/// "feat steering"`).
pub fn steer_probes() -> Checks {
    vec![("picks_steered", steered())]
}

pub fn probes() -> Checks {
    type Case = fn() -> Result<String, String>;
    let cases: [(&'static str, Case); 11] = [
        ("picks_gun_cycle", gun_cycle),
        ("picks_gun_types_apart", gun_types_apart),
        ("picks_nothing_to_cycle", nothing_to_cycle),
        ("picks_bar_feat_styles", bar_feat_styles),
        ("picks_blade_cycle", blade_cycle),
        ("picks_blows_carry", blows_carry),
        ("picks_fast_style_damage", fast_style_damage),
        ("picks_talent_chooses", talent_chooses),
        ("picks_hud_shown", shown),
        ("picks_highest_rank_shown", highest_rank_shown),
        ("picks_round_trip", round_trip),
    ];
    cases.into_iter().map(|(name, run)| (name, run())).collect()
}
