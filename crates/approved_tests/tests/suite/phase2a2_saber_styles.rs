//! Lightsaber styles for mods (`sim::combat::saber::styles`,
//! `docs/modding-sdk/tier1-spec.md`, section 6). These tests need no game
//! data and no `rig` feature. The probe group "saber styles" runs the styles
//! in real duels.

use combat_action::sabers::exchange::{
    Exchange, Guard, PLAIN_BLOCK_COST, Side, Took, resolve_with_rules,
};
use combat_action::sabers::sweep::SwingActionExt as _;
use record::{ModManifest, parse_style_toml, styles_allowed};
use sim::SimId;
use sim::combat::saber::Style;
use sim::combat::saber::moves::Move;
use sim::combat::saber::styles::{ModStyle, ModStyles, Who};
use sim::combat::saber::sweep::Swing;
use sim::hooks::{HookKey, HookList, MoveMod, MoveSite, SaberMove};
use sim::skeleton::stance::{SEQUENCES, StanceSet, StanceSets};
use sim::{SimWorld, WorldConfig};

/// A side of an exchange with `points` block points that guards by `guard`.
/// Its swing would hit one time in two and is no critical hit, so a block
/// against it spends exactly the block's base cost.
fn side(points: i32, guard: Guard, block_cost_permille: u32) -> Side {
    Side {
        npc: false,
        points,
        chance: 500,
        critical: false,
        heavy: false,
        heavy_break: false,
        power: 1,
        attacking: false,
        faking: false,
        kata: false,
        unblockable: false,
        lunge: false,
        super_break: false,
        guard,
        block_cost_permille,
    }
}

/// What the blocker's side of an exchange came to: its block points moved,
/// what it plays, whether its block was empty and whether the blow was
/// stopped.
type Blocker = (i32, Took, bool, bool);

fn blocker(x: &Exchange) -> Blocker {
    (x.points[1], x.took[1], x.emptied, x.stopped)
}

/// The blocker's block cost factor decides the block inside the exchange.
/// The rule book here has no tired mark, and a held block's base cost is 5
/// points (`duel.block.held`). A factor of 500 makes a block of 4 points
/// against that base a parry that spends 2 points, not an empty block. A
/// factor of 2000 makes a block of 6 points an empty block, which leaves the
/// blocker with `duel.meters.broken_to` (30) points. A block whose cost is 1
/// point still spends 1 point at a factor of 500. An unblockable blow, a
/// blow at a fighter who does not guard and two swings that meet cost the
/// blocker the same points whatever its factor. With a factor of 1000 every
/// exchange is the same as before. (proposed 2026-12-06, awaiting approval)
#[test]
fn block_cost_decides_the_exchange() {
    approved_tests::init_stage_plugins();
    let mut book = rules::RuleBook::defaults();
    book.duel.meters.tired = 0;
    let broken_to = book.duel.meters.broken_to;
    let block = book.duel.block.clone();
    assert_eq!(block.held, 5);

    /// One exchange: the block's base cost, the blocker's points, its
    /// guard and factor, the attacker's swing (unblockable, both swinging)
    /// and what the blocker comes to.
    struct Case {
        what: &'static str,
        held: i32,
        points: i32,
        guard: Guard,
        permille: u32,
        unblockable: bool,
        met: bool,
        want: Blocker,
    }
    let case = |what, points, guard, permille, want| Case {
        what,
        held: block.held,
        points,
        guard,
        permille,
        unblockable: false,
        met: false,
        want,
    };
    let cases = [
        case(
            "half cost, 4 points",
            4,
            Guard::Held,
            500,
            (-2, Took::WearyParry, false, true),
        ),
        case(
            "plain cost, 4 points",
            4,
            Guard::Held,
            PLAIN_BLOCK_COST,
            (broken_to - 4, Took::Stagger, true, true),
        ),
        case(
            "double cost, 6 points",
            6,
            Guard::Held,
            2000,
            (broken_to - 6, Took::Stagger, true, true),
        ),
        case(
            "plain cost, 6 points",
            6,
            Guard::Held,
            PLAIN_BLOCK_COST,
            (-5, Took::WearyParry, false, true),
        ),
        case(
            "double cost, 80 points",
            80,
            Guard::Held,
            2000,
            (-10, Took::Parry, false, true),
        ),
        Case {
            held: 1,
            ..case(
                "half of a 1-point block",
                80,
                Guard::Held,
                500,
                (-1, Took::Parry, false, true),
            )
        },
        Case {
            unblockable: true,
            ..case(
                "unblockable blow",
                80,
                Guard::Held,
                500,
                (-block.unblockable, Took::KnockedAside, false, false),
            )
        },
        case(
            "no guard",
            80,
            Guard::None,
            500,
            (-block.unblocked, Took::Nothing, false, false),
        ),
        Case {
            met: true,
            ..case(
                "both swing",
                80,
                Guard::Held,
                500,
                (-block.blocked, Took::AttackBounce, false, true),
            )
        },
    ];
    for case in cases {
        let mut book = book.clone();
        book.duel.block.held = case.held;
        let a = Side {
            unblockable: case.unblockable,
            attacking: true,
            ..side(80, Guard::None, PLAIN_BLOCK_COST)
        };
        let d = Side {
            attacking: case.met,
            ..side(case.points, case.guard, case.permille)
        };
        let x = resolve_with_rules(&a, &d, case.met, &book);
        assert_eq!(blocker(&x), case.want, "{}", case.what);
    }
}

/// A stance set named `name` with no sequences.
fn set(name: &str) -> StanceSet {
    StanceSet {
        name: name.to_string(),
        sequences: std::array::from_fn(|_| None),
        digest: [0; 32],
    }
}

/// A mod style of the medium style in a copy of the set "a", taken by `who`.
fn style(id: &str, who: Who, entry: u32) -> ModStyle {
    ModStyle {
        id: id.to_string(),
        base: Style::Medium,
        skeleton: "a".to_string(),
        moves: MoveMod::default(),
        who,
        key: HookKey {
            priority: 0,
            mod_index: 0,
            entry,
        },
        unlock_feat_rows: Vec::new(),
        display_name: None,
        hud_color: None,
    }
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| name.to_string()).collect()
}

/// A style's `who` row gives a character the style's set, number 2 after
/// the set "a". A style with `player = true` gives it to a player's
/// character. A style with `player = false` never gives it to a player's
/// character, even with a template `*` that matches any name. A tag pattern
/// gives it to an enemy with a matching tag. An empty name matches no
/// character. (proposed 2026-12-06, awaiting approval)
#[test]
fn who_picks_the_characters() {
    approved_tests::init_stage_plugins();
    assert_eq!(SEQUENCES, set("a").sequences.len());
    let base = StanceSets::new(vec![set("a")], Vec::new(), 1);
    // The who row, then (template, tag, player, the set wanted).
    type Named = (&'static str, &'static str, bool, u8);
    let cases: [(Who, &[Named]); 4] = [
        (
            Who {
                player: true,
                ..Who::default()
            },
            &[("", "", true, 2), ("n_guard", "guard_1", false, 1)],
        ),
        (
            Who {
                tags: names(&["*sith*"]),
                ..Who::default()
            },
            &[
                ("", "", true, 1),
                ("n_sith", "dark_sith_1", false, 2),
                ("n_guard", "", false, 1),
            ],
        ),
        (
            Who {
                templates: names(&["*"]),
                ..Who::default()
            },
            &[("", "", true, 1), ("n_guard", "", false, 2)],
        ),
        (
            Who {
                templates: names(&[""]),
                tags: names(&[" "]),
                ..Who::default()
            },
            &[
                ("", "", true, 1),
                ("", "", false, 1),
                ("n_guard", "", false, 1),
            ],
        ),
    ];
    for (who, named) in cases {
        let (sets, bound) = ModStyles::of([style("s", who.clone(), 0)]).bind(&base);
        assert_eq!(bound.len(), 1, "{who:?}");
        for &(template, tag, player, want) in named {
            let got = sets.row_for(template, tag, player);
            assert_eq!(got, want, "{who:?}: {template:?} {tag:?} player={player}");
        }
    }
}

/// Binding styles to sets that already have them changes nothing, so a
/// level given its styles twice is the same as a level given them once.
/// (proposed 2026-12-06, awaiting approval)
#[test]
fn binding_twice_is_binding_once() {
    approved_tests::init_stage_plugins();
    let base = StanceSets::new(vec![set("a"), set("b")], Vec::new(), 1);
    let player = Who {
        player: true,
        ..Who::default()
    };
    let styles = ModStyles::of([style("one", player.clone(), 0), style("two", player, 1)]);
    let once = styles.bind(&base);
    let twice = styles.bind(&once.0);
    assert_eq!(once.0.len(), 4);
    assert_eq!(once.0.digest(), twice.0.digest());
    assert_eq!(once.1, twice.1);
}

/// Binding mod styles keeps the pre-binding stance digest and base set IDs
/// unchanged, while the full set list and digest include the added style sets.
/// Co-op hosts and guests compare the base digest so a mod style does not
/// block joining. (proposed 2026-12-06, awaiting approval)
#[test]
fn binding_keeps_base_stance_fingerprint() {
    approved_tests::init_stage_plugins();
    let base = StanceSets::new(vec![set("a"), set("b")], Vec::new(), 1);
    let base_digest = base.digest();
    let base_ids = base.ids();
    assert_eq!(base.base_digest(), base_digest);
    assert_eq!(base.base_ids(), base_ids);

    let player = Who {
        player: true,
        ..Who::default()
    };
    let styles = ModStyles::of([style("form_zero", player, 0)]);
    let (bound, _) = styles.bind(&base);
    assert_eq!(bound.base_digest(), base_digest);
    assert_eq!(bound.base_ids(), base_ids);
    assert_ne!(bound.digest(), base_digest);
    assert_eq!(bound.ids().len(), 3);
    assert_eq!(bound.ids()[2].0, "a+form_zero");

    let (again, _) = styles.bind(&bound);
    assert_eq!(again.base_digest(), base_digest);
    assert_eq!(again.base_ids(), base_ids);
}

/// A copied stance set gets a digest that mixes in its new name, so two copies
/// differ from the base set and from each other. When a save made with a mod
/// style is fitted to the base sets without that mod, the missing style set is
/// reported as gone instead of matching the base set. (proposed 2026-12-06,
/// awaiting approval)
#[test]
fn copied_stance_set_has_distinct_digest_and_is_reported_gone() {
    approved_tests::init_stage_plugins();
    let base = StanceSets::new(vec![set("a"), set("b")], Vec::new(), 1);
    let first = base.copy_of("a", "a+form_zero".to_string()).unwrap();
    let second = base.copy_of("a", "a+other".to_string()).unwrap();
    assert_ne!(first.digest, base.set(1).unwrap().digest);
    assert_ne!(second.digest, base.set(1).unwrap().digest);
    assert_ne!(first.digest, second.digest);

    let player = Who {
        player: true,
        ..Who::default()
    };
    let (with_style, _) = ModStyles::of([style("form_zero", player, 0)]).bind(&base);
    let mut snapshot = SimWorld::new(WorldConfig::one_seat(), approved_tests::arena())
        .expect("arena world builds")
        .snapshot();
    let fighter = snapshot
        .entities
        .iter_mut()
        .find_map(|entity| entity.fighter.as_mut())
        .expect("arena has a player fighter");
    fighter.stance_set = 3;

    let gone = snapshot.fit_stances(&with_style.ids(), &base.ids(), 0);
    assert_eq!(gone, vec!["a+form_zero".to_string()]);
    let after = snapshot
        .entities
        .iter()
        .find_map(|entity| entity.fighter.as_ref())
        .expect("arena still has a player fighter");
    assert_eq!(after.stance_set, 0);
}

/// `Swing::begin_scaled` scales the elapsed time since the last attack and the
/// hold back by `swing_time_permille` before capping at `whole_ms`. Slower and
/// faster styles therefore receive the base style's cadence on chained swings,
/// and a zero factor is guarded without panicking. (proposed 2026-12-06,
/// awaiting approval)
#[test]
fn swing_begin_scaled_unscales_before_cap() {
    approved_tests::init_stage_plugins();
    let whole_ms = 750;
    let first = Swing::begin_scaled(
        &Swing::default(),
        Move::A_TL2BR,
        false,
        450,
        whole_ms,
        1000,
        1500,
    );
    assert_eq!(first.cadence_ms, whole_ms);

    // A 1.5x slower style chaining 600 ms after the previous attack (400 ms in
    // base time) gets 400 ms cadence, not 600 ms.
    let slow_chain = Swing::begin_scaled(&first, Move::A_BR2TL, false, 300, whole_ms, 1600, 1500);
    assert_eq!(slow_chain.cadence_ms, 400);

    // A 1.5x slower style chaining 900 ms after the previous attack (600 ms in
    // base time) is unscaled before the 750 ms cap, giving 600 ms.
    let slow_over_cap =
        Swing::begin_scaled(&first, Move::A_BR2TL, false, 300, whole_ms, 1900, 1500);
    assert_eq!(slow_over_cap.cadence_ms, 600);

    // A 0.6x faster style chaining 240 ms after the previous attack (400 ms in
    // base time) gets 400 ms cadence, not 240 ms.
    let fast_chain = Swing::begin_scaled(&first, Move::A_BR2TL, false, 120, whole_ms, 1240, 600);
    assert_eq!(fast_chain.cadence_ms, 400);

    // A 0.6x faster style starting a fresh attack 600 ms later (1000 ms in base
    // time) caps at 750 ms.
    let fast_fresh = Swing::begin_scaled(&first, Move::A_BR2TL, false, 120, whole_ms, 1600, 600);
    assert_eq!(fast_fresh.cadence_ms, whole_ms);

    // A zero factor is treated as unscaled and never divides by zero.
    let zero = Swing::begin_scaled(&first, Move::A_BR2TL, false, 200, whole_ms, 1200, 0);
    assert_eq!(zero.cadence_ms, 200);
}

/// One entry of a lightsaber move site, in the order of the site's keys.
#[derive(Clone, Copy, Debug)]
enum Entry {
    /// A code hook that sets the damage factor.
    Sets(u32),
    /// A code hook that scales the damage factor.
    Scales(u32),
    /// A mod style with this damage factor.
    Style(u32),
}

/// The damage factor that the entries `entries` make of a medium fighter's
/// swing in set 3.
fn damage_of(entries: &[Entry]) -> Option<u32> {
    let mut hooks: HookList<dyn SaberMove> = HookList::new();
    let mut styles = Vec::new();
    for (at, entry) in entries.iter().enumerate() {
        let key = HookKey {
            priority: at as i32,
            mod_index: 0,
            entry: 0,
        };
        let scaled = |permille| MoveMod {
            damage_permille: permille,
            ..MoveMod::default()
        };
        let hook: Box<dyn SaberMove> = match *entry {
            Entry::Sets(permille) => Box::new(move |_: &_, out: &mut MoveMod| {
                out.damage_permille = permille;
            }),
            Entry::Scales(permille) => Box::new(move |_: &_, out: &mut MoveMod| {
                out.scale_by(scaled(permille));
            }),
            Entry::Style(permille) => {
                styles.push(sim::combat::saber::styles::Bound {
                    key,
                    set: 3,
                    style: Style::Medium as u8,
                    moves: scaled(permille),
                    unlock_bit: None,
                });
                continue;
            }
        };
        assert_eq!(hooks.insert(key, hook), Ok(()));
    }
    let unlocks = sim::combat::saber::styles::StyleUnlocks::new();
    let site = MoveSite {
        hooks: &hooks,
        styles: &styles,
        unlocks: &unlocks,
        input_ranges: &[],
        components: None,
    };
    site.eval(SimId(1), Some(Style::Medium), 3, Move::A_TL2BR, 0)
        .map(|moves| moves.damage_permille)
}

/// The site holds the factor between 500 and 2000 thousandths after every
/// entry, before the next entry runs. A hook that sets 4000 and a hook that
/// halves it end at 1000. A hook that sets 100 and a hook that doubles it
/// end at 1000. A style of 900 before a hook that sets 1200 ends at 1200,
/// and after it ends at 1080. A factor of 1000 gives nothing, because the
/// move plays as the base style's. (proposed 2026-12-06, awaiting approval)
#[test]
fn move_factors_are_held_after_every_entry() {
    approved_tests::init_stage_plugins();
    use Entry::{Scales, Sets};
    let cases: [(&[Entry], Option<u32>); 6] = [
        (&[Sets(4000), Scales(500)], None),
        (&[Sets(4000), Scales(600)], Some(1200)),
        (&[Sets(100), Scales(2000)], None),
        (&[Sets(100), Scales(1500)], Some(750)),
        (&[Entry::Style(900), Sets(1200)], Some(1200)),
        (&[Sets(1200), Entry::Style(900)], Some(1080)),
    ];
    for (entries, want) in cases {
        assert_eq!(damage_of(entries), want, "{entries:?}");
    }
}

/// `kjk mod check` and the loader read a mod's styles with
/// `parse_style_toml`. An empty or blank name in `who.templates` or
/// `who.tags` is refused. A mod for Jedi Academy may not have
/// `styles/*.toml` files. (proposed 2026-12-06, awaiting approval)
#[test]
fn style_files_are_checked() {
    approved_tests::init_stage_plugins();
    let file = |who: &str| {
        format!("[[style]]\nid = \"form_zero\"\nbase = \"medium\"\nskeleton = \"a\"\nwho = {who}\n")
    };
    let cases = [
        ("{ player = true }", true),
        ("{ tags = [\"*sith*\"] }", true),
        ("{ templates = [\"\"] }", false),
        ("{ templates = [\"  \"] }", false),
        ("{ player = true, tags = [\"\"] }", false),
        ("{ tags = [\"*sith*\", \"\\t\"] }", false),
    ];
    for (who, ok) in cases {
        let parsed = parse_style_toml(&file(who), "test.toml", "test");
        assert_eq!(parsed.is_ok(), ok, "{who}: {parsed:?}");
    }

    let manifest = |game: &str| {
        ModManifest::from_toml(&format!(
            "[mod]\nid = \"form-zero\"\nname = \"Form Zero\"\nversion = \"0.1.0\"\nengine_api = \"0.1\"\ngame = \"{game}\"\ntier = 1\n"
        ))
        .unwrap()
    };
    let files = ["styles/form-zero.toml".to_string()];
    let games = [
        ("k1", &files[..], true),
        ("tsl", &files[..], true),
        ("ja", &files[..], false),
        ("ja", &[][..], true),
    ];
    for (game, files, ok) in games {
        assert_eq!(styles_allowed(&manifest(game), files).is_ok(), ok, "{game}");
    }
}
