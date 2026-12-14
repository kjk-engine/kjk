//! `m5`: the blade wielder's pacing equivalence trace.
//!
//! `m4` (real-time saber rules) lives in `launcher::trace_m4` so `sim` does
//! not depend on `combat_action`.

use super::movement::Gen;
use super::record::{Record, Trace};
use super::scenario::{Scenario, float, int, pairs};
use crate::combat::pace::{self, Arms as FoeArms, Dice, Keys, Pace, PaceWire as _, Sight, Tier};
use crate::snapshot::SimId;
use crate::wire::{Reader, Writer};

/// A foe made up for a think.
fn sight(g: &mut Gen, now: u64) -> Sight {
    Sight {
        foe: SimId(g.below(3) + 1),
        gap: g.range(-20.0, 400.0),
        in_view: g.chance(0.8),
        closing: g.chance(0.6).then(|| g.range(-300.0, 300.0)),
        arms: match g.below(5) {
            0 => FoeArms::Gun {
                firing: g.chance(0.5),
            },
            1 => FoeArms::Other,
            _ => FoeArms::Saber { lit: g.chance(0.9) },
        },
        swinging: g.chance(0.3),
        grounded: g.chance(0.85),
        moving: g.chance(0.5),
        coming: g.range(-1.0, 1.0),
        facing: g.range(-1.0, 1.0),
        busy: g.chance(0.25),
        ally: g.chance(0.2),
        duel: false,
        ranged: false,
        receding: false,
        blocking: false,
        tired: false,
        reeling: false,
        facing_away: false,
        special: false,
        foe_bounced: false,
        own_points: 100,
        tier: Tier::Ordinary,
        own_lock: false,
        own_ducked: false,
        own_ready: true,
        own_free: true,
        own_kicking: false,
        style: None,
        kata_cost: Some(25),
        lunge_cost: 25,
        knows_push: false,
        push_reach: 0.0,
        aware: true,
        own_swinging: false,
        other_charging: false,
        deflects: false,
        shot_at: 0,
        bolt_incoming: false,
        health: g.range(0.0, 100.0),
        saber_move: g.below(162) as u8,
        bounced: g.chance(0.1),
        broken: g.chance(0.05),
        parried: g.chance(0.1),
        pain_until: now + u64::from(g.below(800)),
        veteran: false,
        restrained: false,
        older: 0,
        pool: 0,
        side_cost: 10,
        can_jump: true,
        grenade: None,
        own_running: false,
        own_rolling: false,
        own_drawn: true,
        foe_away: 0.0,
        foe_around: 0.0,
        foe_disabled: false,
        foe_hit_at: 0,
    }
}

fn sight_fields(r: &mut Record, s: &Sight) {
    r.i("foe", s.foe.0)
        .f("gap", s.gap)
        .b("in_view", s.in_view)
        .d("closing", &s.closing.map(f32::to_bits))
        .d("arms", &s.arms)
        .b("swinging", s.swinging)
        .b("grounded", s.grounded)
        .b("moving", s.moving)
        .f("coming", s.coming)
        .f("facing", s.facing)
        .b("busy", s.busy)
        .b("ally", s.ally)
        .f("health", s.health)
        .i("smv", s.saber_move)
        .b("bounced", s.bounced)
        .b("broken", s.broken)
        .b("parried", s.parried)
        .i("pain", s.pain_until);
}

/// A foe held to the script's `key=value`s think after think (the rest
/// made up each think), and how the duel runs.
#[derive(Default)]
struct Script {
    fixed: Vec<(String, String)>,
    /// Added to the gap each think, from the script's or the first gap.
    approach: Option<f32>,
    /// Each think this long after the last, not mostly `THINK_MS`.
    step: Option<u64>,
    /// The clear sides' mask, not one made up each think.
    mask: Option<u32>,
    /// The pace begins with every field made up (timers about now).
    scramble: bool,
    /// The keys `finish` is given carry a side key now and then.
    sides: bool,
    /// The pace begins with this aggression, rating this foe (its id + 1),
    /// roaming this many ms more.
    aggression: Option<i8>,
    rated: Option<u32>,
    roam: Option<u64>,
}

impl Script {
    fn of(words: &[String]) -> Result<Script, String> {
        let mut script = Script::default();
        for (key, value) in pairs(words) {
            match key {
                "approach" => script.approach = Some(float(value)?),
                "step" => script.step = Some(int(value)?),
                "mask" => script.mask = Some(int(value)?),
                "scramble" => script.scramble = value == "1",
                "sides" => script.sides = value == "1",
                "aggression" => script.aggression = Some(int(value)?),
                "rated" => script.rated = Some(int(value)?),
                "roam" => script.roam = Some(int(value)?),
                _ => script.fixed.push((key.to_string(), value.to_string())),
            }
        }
        Ok(script)
    }

    /// `sight` with the script's fields; the gap after `k` thinks.
    fn apply(&self, sight: &mut Sight, now: u64, k: u64, first_gap: f32) -> Result<(), String> {
        let yes = |value: &str| value == "1";
        for (key, value) in &self.fixed {
            let value = value.as_str();
            match key.as_str() {
                "foe" => sight.foe = SimId(int(value)?),
                "gap" => sight.gap = float(value)?,
                "in_view" => sight.in_view = yes(value),
                "closing" => {
                    sight.closing = match value {
                        "none" => None,
                        v => Some(float(v)?),
                    }
                }
                "arms" => {
                    sight.arms = match value {
                        "saber" => FoeArms::Saber { lit: true },
                        "unlit" => FoeArms::Saber { lit: false },
                        "gun" => FoeArms::Gun { firing: false },
                        "firing" => FoeArms::Gun { firing: true },
                        "other" => FoeArms::Other,
                        other => return Err(format!("no foe arms {other}")),
                    }
                }
                "swinging" => sight.swinging = yes(value),
                "grounded" => sight.grounded = yes(value),
                "moving" => sight.moving = yes(value),
                "coming" => sight.coming = float(value)?,
                "facing" => sight.facing = float(value)?,
                "busy" => sight.busy = yes(value),
                // `flip`: a change of side every five thinks.
                "ally" if value == "flip" => sight.ally = (k / 5) % 2 == 1,
                "ally" => sight.ally = yes(value),
                "health" => sight.health = float(value)?,
                "smv" => sight.saber_move = int(value)?,
                "bounced" => sight.bounced = yes(value),
                "broken" => sight.broken = yes(value),
                "parried" => sight.parried = yes(value),
                // `+MS` after this think, or `MS` itself.
                "pain" => {
                    sight.pain_until = match value.strip_prefix('+') {
                        Some(after) => now + int::<u64>(after)?,
                        None => int(value)?,
                    }
                }
                other => return Err(format!("duel: no key {other}")),
            }
        }
        if let Some(approach) = self.approach {
            sight.gap = first_gap + approach * k as f32;
        }
        Ok(())
    }
}

/// A pace with every field made up, its timers about `now`.
fn scrambled(g: &mut Gen, now: u64) -> Pace {
    let time = |g: &mut Gen| match g.below(3) {
        0 => 0,
        1 => now.saturating_sub(u64::from(g.below(3000))),
        _ => now + u64::from(g.below(3000)),
    };
    let mut holds = [0; 6];
    for hold in &mut holds {
        *hold = time(g);
    }
    let mut again = [0; 4];
    for hold in &mut again {
        *hold = time(g);
    }
    Pace {
        keys: Keys {
            forward: g.pick(&[-127, 0, 127]),
            right: g.pick(&[-127, 0, 127]),
            walk: g.chance(0.3),
            attack: g.chance(0.3),
            up: g.pick(&[-1, 0, 1]),
            alt: g.chance(0.3),
            kick: g.chance(0.3),
        },
        hunting: g.chance(0.5),
        aggression: g.int(-6, 8) as i8,
        weighed: g.below(5),
        rise_due: time(g),
        circle_left_until: time(g),
        circle_right_until: time(g),
        circle_pause_until: time(g),
        walk_until: time(g),
        holds,
        again,
        guard_until: time(g),
        guard_review_until: time(g),
        seen_move: g.below(162) as u8,
        seen_pain: time(g),
        ..Pace::default()
    }
}

/// A pace's snapshot form, written and read back; and read from bytes
/// spoiled at one place.
fn pace_codec(g: &mut Gen, r: &mut Record, pace: &Pace) {
    let mut out = Writer::default();
    pace.encode_as(&mut out, true);
    let mut bytes = out.0;
    let mut input = Reader::new("pace", &bytes);
    r.hex("pace_bytes", &bytes)
        .b("pace_same", Pace::decode(&mut input).ok() == Some(*pace));
    match g.below(3) {
        0 => bytes[2] = g.int(8, 255) as u8,
        _ => bytes.truncate(g.below(bytes.len() as u32) as usize),
    }
    let mut input = Reader::new("pace", &bytes);
    let got = Pace::decode(&mut input);
    r.s(
        "pace_spoiled",
        &got.map_or_else(|e| e.to_string(), |p| format!("{p:?}")),
    );
}

/// A blade wielder's pace over `thinks` thinks from `seed` against a foe
/// made up each think but for what `script` holds; the steps.
fn duel(
    seed: u64,
    thinks: u64,
    script: &Script,
    first: u64,
    trace: &mut Trace,
) -> Result<u64, String> {
    let mut g = Gen::new(seed, 0x6d35);
    let mut pace = Pace {
        aggression: g.int(-2, 6) as i8,
        ..Pace::default()
    };
    let id = SimId(g.below(50) + 1);
    let mut now = u64::from(g.below(100_000));
    if script.scramble {
        pace = scrambled(&mut g, now);
    }
    if let Some(aggression) = script.aggression {
        pace.aggression = aggression;
    }
    if let Some(rated) = script.rated {
        pace.weighed = rated;
    }
    if let Some(roam) = script.roam {
        pace.rise_due = now + roam;
    }
    let mut first_gap = None;
    let mut kept: Option<(u64, u8)> = None;
    for k in 0..thinks {
        now += match script.step {
            Some(step) => step,
            None if g.chance(0.9) => pace::THINK_MS,
            None => u64::from(g.below(2000)),
        };
        let mut s = sight(&mut g, now);
        // The foe's pain and move mostly as they were: its events then come
        // now and then, not every think.
        if let Some((pain, mv)) = kept.filter(|_| g.chance(0.85)) {
            s.pain_until = pain;
            s.saber_move = mv;
        }
        kept = Some((s.pain_until, s.saber_move));
        let gap = *first_gap.get_or_insert(s.gap);
        script.apply(&mut s, now, k, gap)?;
        let mask = script.mask.unwrap_or_else(|| g.u32());
        let clear = move |f: i8, r: i8| {
            let bit = (f.signum() + 1) * 3 + (r.signum() + 1);
            mask & (1 << bit) != 0
        };
        let stage_plugins = crate::default_stage_plugins();
        let action_mind = stage_plugins
            .iter()
            .find_map(|plugin| plugin.action_mind())
            .ok_or_else(|| "no ActionMind stage plugin registered".to_string())?;
        let mut dice = Dice::new(now, id);
        let mut r = Record::new(first + k, "think");
        r.i("now", now).i("id", id.0).i("mask", mask & 0x1ff);
        sight_fields(&mut r, &s);
        r.d("before", &pace);
        let (way, reaction) =
            action_mind.pace_decide(&mut pace, &s, now, &mut dice, &clear, &rules::DEFAULTS);
        let mut keys = match way {
            pace::Way::Advance => Keys {
                forward: 127,
                ..Keys::default()
            },
            pace::Way::Retreat => Keys {
                forward: -127,
                ..Keys::default()
            },
            pace::Way::Hold => Keys::default(),
        };
        if script.sides {
            // Keys as anyone might give them: any forward and right, small
            // ones among them, walking or attacking.
            if g.chance(0.3) {
                keys.right = g.pick(&[-127, 127, -128, -5, 3, 64]);
            }
            if g.chance(0.2) {
                keys.forward = g.pick(&[-128, -1, 2, 40, 127]);
            }
            keys.walk = g.chance(0.25);
            keys.attack = g.chance(0.25);
        }
        let (turn, from_foe) = (g.range(-90.0, 90.0), g.pick(&[-1.0, 1.0, 0.0]));
        r.d("way", &way).d("keys_in", &keys);
        let keys = action_mind.pace_finish(
            &mut pace,
            keys,
            &s,
            reaction,
            now,
            &mut dice,
            &clear,
            turn,
            from_foe,
            &rules::DEFAULTS,
        );
        r.f("turn", turn)
            .f("from_foe", from_foe)
            .d("keys", &keys)
            .d("after", &pace);
        if k % 50 == 0 {
            pace_codec(&mut g, &mut r, &pace);
        }
        trace.put(&r)?;
    }
    Ok(thinks)
}

pub fn run(scenario: &Scenario, trace: &mut Trace) -> Result<u64, String> {
    let mut step = 0;
    for line in &scenario.lines {
        let a = line.args();
        let word = |i: usize| -> Result<&str, String> {
            a.get(i)
                .map(String::as_str)
                .ok_or_else(|| format!("too few words: {}", line.place()))
        };
        match line.verb() {
            "duel" => {
                let script = Script::of(a.get(2..).unwrap_or(&[]))?;
                step += duel(int(word(0)?)?, int(word(1)?)?, &script, step, trace)?;
            }
            other => return Err(format!("no directive {other}: {}", line.place())),
        }
    }
    Ok(step)
}

/// `n` thinks for `seed`, in duels of up to 500.
pub fn random_m5(seed: u64, n: u64) -> Vec<Scenario> {
    let mut out = Vec::new();
    let mut left = n;
    let mut part = 0;
    while left > 0 {
        let count = left.min(500);
        let mut s = Scenario::new(format!("random-{seed}-{part}"));
        let mut words: Vec<String> = vec![
            "duel".into(),
            crate::rng::mix64(seed ^ (part << 32)).to_string(),
            count.to_string(),
        ];
        // Every third begun from a made-up pace, every other with side keys.
        if part % 3 == 0 {
            words.push("scramble=1".into());
        }
        if part % 2 == 0 {
            words.push("sides=1".into());
        }
        s.push_owned(words);
        out.push(s);
        left -= count;
        part += 1;
    }
    out
}
