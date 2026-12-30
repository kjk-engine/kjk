//! The power, the heat and the effects of the parts of a craft.
//!
//! A reactor is a part with `power_output`. A craft with one has power that its
//! parts have to share. Every part belongs to one of four channels ([`Channel`]),
//! and the crew says with 16 pips which channels go first. A craft without a
//! reactor has as much power as it needs.
//!
//! A channel gets a share of the power as large as its share of the pips. What it
//! does not need goes to the channels that have too little. When that is still not
//! enough, the parts of the channel with the smallest `priority` stop, and of these the last
//! ones first. More pips also make a channel work
//! better than usual, and fewer make it work worse.
//!
//! All of this follows from [`CraftSystems`], which every client has. A client that
//! runs ahead of the host therefore gets the same numbers.

use sim_core::craft::{Stat, part_state};
use sim_core::math::{fclamp, fmax, fmin};
use sim_world::craft::{
    ControlFrame, CraftStats, CraftSystems, FittedPart, MAX_PARTS, MOST_PIPS, vehicle_buttons,
};

use crate::catalog::{PartDef, VehicleCatalog, VehicleDef};
use crate::records::ActiveRecord;
use crate::sensors::Senses;

/// How many pips a craft has.
const PIPS: u32 = 16;

/// The pips of a new craft, in the order of [`Channel`].
pub const BALANCED: [u8; 4] = [4; 4];

/// The kind of a part that pushes the vehicle. A vehicle without such a part has
/// its engines built in, and nothing can break them alone.
const ENGINE: &str = "engine";

/// A part that is this hot stops until it has cooled down, in thousandths.
const TOO_HOT: i64 = 1_000;

/// What shares the power of a craft.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    Engines,
    Shields,
    Weapons,
    /// The sensors and everything else.
    Systems,
}

impl Channel {
    pub const ALL: [Self; 4] = [Self::Engines, Self::Shields, Self::Weapons, Self::Systems];

    /// The channel that a part of this kind belongs to.
    pub fn of(kind: &str) -> Self {
        match kind {
            ENGINE | "booster" | "repulsor" => Self::Engines,
            "shield" => Self::Shields,
            "weapon" => Self::Weapons,
            _ => Self::Systems,
        }
    }

    /// The name that the player reads.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Engines => "engines",
            Self::Shields => "shields",
            Self::Weapons => "weapons",
            Self::Systems => "systems",
        }
    }
}

/// The numbers of the rulebook about parts (`data/rules/vehicles.toml`). The default
/// changes nothing. It is good for a new craft, whose parts are whole and cold.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PartRules {
    /// A part with fewer than so many thousandths of its points works worse.
    pub worn_at: u16,
    /// How many times as long a jump takes with a drive that is about to break.
    pub worn_jump: f32,
    /// How much better a channel works with 8 pips than with 4, and how much worse
    /// with none, in the order of [`Channel`].
    pub gain: [f32; 4],
    /// The pips of a channel that goes first. The others share the rest.
    pub favoured: u8,
    /// How much of its heat a part loses in a second, in thousandths of what it can
    /// take.
    pub cool_per_s: u32,
    /// A part that got too hot works again when it is no hotter than this.
    pub cooled_at: u16,
    /// How many times as fast a craft is with an afterburner burst, and how many
    /// times as hard its engines push.
    pub burst: [f32; 2],
    /// How many times as fast an overcharged shield gets its points back.
    pub overcharge: f32,
    /// How much of its signature a cloaked craft keeps.
    pub cloaked: f32,
    /// How much of its turn rates a craft loses when none of its engines works.
    pub turn_lost: f32,
    /// How fast the engines on one side turn a craft by themselves at full thrust when
    /// those on the other side do not work, as a share of its turn rate.
    pub pull: f32,
}

impl Default for PartRules {
    fn default() -> Self {
        Self {
            worn_at: 0,
            worn_jump: 1.0,
            gain: [0.0; 4],
            favoured: BALANCED[0],
            cool_per_s: 0,
            cooled_at: 0,
            burst: [1.0; 2],
            overcharge: 1.0,
            cloaked: 1.0,
            turn_lost: 0.0,
            pull: 0.0,
        }
    }
}

/// What a part does when its key is pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    /// The craft is faster and speeds up harder for a while.
    AfterburnerBurst,
    /// The shields charge faster, also right after a hit.
    ShieldOvercharge,
    /// Missiles that follow the craft can lose it, and no new one gets locked on it.
    Chaff,
    /// The craft jams the seekers around it. Missiles that follow a craft of its side can lose it,
    /// and the enemies in reach can lock no missile.
    Ecm,
    /// The sensors of others find the craft only from close by.
    SensorCloak,
    /// The craft pulls another one to its dock port and holds it there.
    TractorBeam,
    /// The craft takes hold of a wreck, an empty ship or an object and tows it, or it lets that
    /// one go.
    TowLine,
    /// Nothing by itself. The hook of a mod that the part names does the work.
    Hook,
}

/// The effects by their names in a record.
const EFFECTS: [(&str, Effect); 8] = [
    ("afterburner_burst", Effect::AfterburnerBurst),
    ("shield_overcharge", Effect::ShieldOvercharge),
    ("chaff", Effect::Chaff),
    ("ecm", Effect::Ecm),
    ("sensor_cloak", Effect::SensorCloak),
    ("tractor_beam", Effect::TractorBeam),
    ("tow_line", Effect::TowLine),
    ("hook", Effect::Hook),
];

/// The shortest rest after an effect that a hook works out. The host knows by this time in which
/// tick the effect ended.
const LEAST_REST_MS: u32 = 100;

/// The keys that start an effect, by their names in a record.
const SLOTS: [(&str, u16); 4] = [
    ("boost", vehicle_buttons::BOOST),
    ("special", vehicle_buttons::SPECIAL),
    ("countermeasures", vehicle_buttons::COUNTERMEASURES),
    ("jump", vehicle_buttons::JUMP),
];

/// A checked [`ActiveRecord`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActiveDef {
    pub effect: Effect,
    /// The key that starts it, as a bit of `sim_world::craft::vehicle_buttons`.
    pub button: u16,
    pub duration_ms: u16,
    pub cooldown_ms: u16,
    /// How hot one use makes the part, in thousandths of what it can take.
    pub heat: u16,
    /// What a tractor beam can do. Other effects have none.
    pub beam: Option<Beam>,
    /// What a tow line can do. Other effects have none.
    pub line: Option<TowLine>,
    /// How far a jammer reaches, in metres. Other effects have none.
    pub jam_m: Option<u16>,
}

/// What a tractor beam can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Beam {
    /// How far from the dock port it takes hold of a craft, in metres.
    pub reach_m: u16,
    /// How fast it pulls, in metres per second.
    pub pull_m_s: u16,
}

/// What a tow line can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TowLine {
    /// How far away it takes hold of a craft, in metres.
    pub reach_m: u16,
    /// How fast it draws the craft in, in metres per second.
    pub pull_m_s: u16,
    /// How much room it leaves between the two crafts, in metres.
    pub length_m: u16,
    /// How much force it can do, in kilonewtons.
    pub strength_kn: u32,
}

impl ActiveDef {
    /// Checks a record. An error has the field and says what is wrong.
    pub(crate) fn checked(record: &ActiveRecord) -> Result<Self, (&'static str, String)> {
        let of = |name: &str, all: &[&str]| {
            let names = record_types::listed(all);
            format!("`{name}` is not known. The names are {names}")
        };
        let effect = (EFFECTS.iter())
            .find(|(name, _)| *name == record.effect)
            .ok_or_else(|| ("effect", of(&record.effect, &EFFECTS.map(|(name, _)| name))))?;
        let slot = (SLOTS.iter())
            .find(|(name, _)| *name == record.slot)
            .ok_or_else(|| ("slot", of(&record.slot, &SLOTS.map(|(name, _)| name))))?;
        let both = record.duration_ms.saturating_add(record.cooldown_ms);
        if both > u32::from(u16::MAX) || record.duration_ms == 0 {
            return Err((
                "duration_ms",
                format!(
                    "it is {}. It has to be more than 0, and together with `cooldown_ms` it can be {} at most",
                    record.duration_ms,
                    u16::MAX
                ),
            ));
        }
        if effect.1 == Effect::Hook && record.cooldown_ms < LEAST_REST_MS {
            let says = format!(
                "it is {}, and an effect of a mod needs {LEAST_REST_MS} at least",
                record.cooldown_ms
            );
            return Err(("cooldown_ms", says));
        }
        let heat = (0..=100).contains(&record.heat_cost);
        if !heat {
            let says = format!("it is {}, and it goes from 0 to 100", record.heat_cost);
            return Err(("heat_cost", says));
        }
        if record.power_draw < 0 {
            let says = format!("it is {} and cannot be less than 0", record.power_draw);
            return Err(("power_draw", says));
        }
        let is_line = effect.1 == Effect::TowLine;
        let pulls = is_line || effect.1 == Effect::TractorBeam;
        let jams = effect.1 == Effect::Ecm;
        let numbers = [
            ("reach_m", record.reach_m.map(u32::from), pulls || jams),
            ("pull_m_s", record.pull_m_s.map(u32::from), pulls),
            ("length_m", record.length_m.map(u32::from), is_line),
            ("strength_kn", record.strength_kn, is_line),
        ];
        for (field, value, has) in numbers {
            let says = match value {
                None | Some(0) if has && is_line => "a tow line needs a number above 0 here",
                None | Some(0) if has && jams => "a jammer needs a number above 0 here",
                None | Some(0) if has => "a tractor beam needs a number above 0 here",
                Some(_) if !has && pulls => "only the effect `tow_line` has this number",
                Some(_) if !has && field == "reach_m" => {
                    "only the effects `tractor_beam`, `tow_line` and `ecm` have this number"
                }
                Some(_) if !has => {
                    "only the effects `tractor_beam` and `tow_line` have this number"
                }
                _ => continue,
            };
            return Err((field, says.to_string()));
        }
        let pull = record.reach_m.zip(record.pull_m_s);
        let rest = record.length_m.zip(record.strength_kn);
        Ok(Self {
            beam: (pull.filter(|_| !is_line)).map(|(reach_m, pull_m_s)| Beam { reach_m, pull_m_s }),
            line: pull
                .zip(rest)
                .map(|((reach_m, pull_m_s), (length_m, strength_kn))| TowLine {
                    reach_m,
                    pull_m_s,
                    length_m,
                    strength_kn,
                }),
            jam_m: record.reach_m.filter(|_| jams),
            effect: effect.1,
            button: slot.1,
            duration_ms: record.duration_ms as u16,
            cooldown_ms: record.cooldown_ms as u16,
            heat: record.heat_cost as u16 * 10,
        })
    }

    /// Whether the effect of `part` began or ended in the tick of `msec` that has just run the
    /// parts, as bits of `sim_core::craft::part_state`.
    pub fn turned(&self, part: &FittedPart, msec: u32) -> u32 {
        let [wait, rest, whole] = [
            u32::from(part.wait_ms),
            u32::from(self.cooldown_ms),
            u32::from(self.duration_ms) + u32::from(self.cooldown_ms),
        ];
        if wait == whole {
            part_state::BEGAN
        } else if wait <= rest && wait + msec > rest {
            part_state::ENDED
        } else {
            0
        }
    }

    /// Whether the effect of `part` lasts now. [`FittedPart::wait_ms`] counts the
    /// rest of the effect and then the time until the part can be used again.
    pub const fn lasts(&self, part: &FittedPart) -> bool {
        part.wait_ms > self.cooldown_ms
    }
}

/// The power of a craft and which of its parts work with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Supply {
    /// How much the reactors make. None stands for a craft without a reactor.
    pub output: Option<u32>,
    /// How much the parts of each channel need.
    pub draw: [u32; 4],
    /// The parts that work, as bits by their place in the list.
    works: u128,
    /// The pips that count. Without a reactor that works they are 0.
    pips: [u8; 4],
}

impl Supply {
    /// Whether the part at this place of the list works. It is switched on, it has
    /// points left, it is not too hot, and there is enough power for it.
    pub const fn works(&self, nth: usize) -> bool {
        self.works & 1 << nth != 0
    }

    /// How many times as well as usual `channel` works with its pips. Without a
    /// reactor it works as usual, and with a reactor that makes no power it works as
    /// with no pips.
    pub fn boosted(&self, channel: Channel, rules: &PartRules) -> f32 {
        if self.output.is_none() {
            return 1.0;
        }
        let pips = f32::from(self.pips[channel as usize]);
        let usual = f32::from(BALANCED[0]);
        fmax(
            1.0 + rules.gain[channel as usize] * (pips - usual) / usual,
            0.0,
        )
    }
}

/// The engines of a craft and how much of their work they do.
#[derive(Debug, Default)]
struct Engines {
    /// How far each one is to the left and above, in metres from the middle of the craft,
    /// and how much of its work it does, from 0 to 1.
    all: Vec<([f32; 2], f32)>,
}

impl Engines {
    fn add(&mut self, at: [f32; 3], works: f32) {
        self.all.push(([at[1], at[2]], works));
    }

    /// How much of their work all of them do together. A craft without a part of this kind
    /// has its engines built in, and these always work.
    fn working(&self) -> f32 {
        if self.all.is_empty() {
            return 1.0;
        }
        self.all.iter().map(|(_, works)| works).sum::<f32>() / self.all.len() as f32
    }

    /// How much the engines turn the nose up and to the left, from -1 to 1. It is 1 when
    /// every engine below or on the right side works and none of the others does. Then the
    /// craft turns towards the engines that are broken.
    fn lopsided(&self) -> [f32; 2] {
        let count = fmax(self.all.len() as f32, 1.0);
        let turn = |axis: usize| {
            let middle = self.all.iter().map(|(at, _)| at[axis]).sum::<f32>() / count;
            let (mut push, mut arms) = (0.0, 0.0);
            for (at, works) in &self.all {
                let arm = at[axis] - middle;
                push -= arm * works;
                arms += arm.abs();
            }
            // Engines that are all in one line cannot turn the craft.
            if arms > 0.01 { 2.0 * push / arms } else { 0.0 }
        };
        [turn(1), turn(0)]
    }
}

/// Whether nothing but a lack of power keeps `part` from working.
const fn is_able(part: &FittedPart) -> bool {
    part.on && part.integrity > 0 && !part.hot
}

/// How much of its work a part with this `integrity` does, as a share of two whole
/// numbers.
pub(crate) const fn whole(integrity: u16, worn_at: u16) -> [u16; 2] {
    if integrity < worn_at {
        [integrity, worn_at]
    } else {
        [1, 1]
    }
}

/// [`whole`] as a number from 0 to 1.
fn share(integrity: u16, worn_at: u16) -> f32 {
    let [part, of] = whole(integrity, worn_at);
    f32::from(part) / f32::from(of)
}

/// What a clock with `per_s` whole units in a second counts in the last `msec`. So
/// nothing gets lost when a tick is shorter than one unit.
fn counted(per_s: i64, now_ms: u64, msec: u32) -> i64 {
    let now_ms = i64::try_from(now_ms).unwrap_or(i64::MAX / 1_000_000);
    let until = |ms: i64| (ms * per_s).div_euclid(1_000);
    until(now_ms) - until(now_ms - i64::from(msec))
}

impl VehicleCatalog {
    /// How much power a craft with these parts has, and which of them work.
    pub fn supply(&self, systems: &CraftSystems, rules: &PartRules) -> Supply {
        let mut supply = Supply::default();
        for (nth, fitted) in systems.parts.iter().take(MAX_PARTS).enumerate() {
            let Some(part) = self.part(fitted.part) else {
                continue;
            };
            let is_able = is_able(fitted) && self.is_carried(systems, fitted.hardpoint);
            if part.output > 0 {
                let [share, of] = whole(fitted.integrity, rules.worn_at);
                let own = u32::from(is_able) * part.output * u32::from(share) / u32::from(of);
                supply.output = Some(supply.output.unwrap_or(0) + own);
                if is_able {
                    supply.pips = systems.pips;
                }
            }
            if is_able {
                supply.works |= 1 << nth;
                supply.draw[part.channel as usize] += part.draw(fitted);
            }
        }
        let Some(output) = supply.output else {
            return supply;
        };
        let shares = systems.pips.map(|pips| output * u32::from(pips) / PIPS);
        let mut given: [u32; 4] =
            std::array::from_fn(|channel| shares[channel].min(supply.draw[channel]));
        let mut spare = output.saturating_sub(given.iter().sum());
        let mut order = [0, 1, 2, 3];
        order.sort_by_key(|channel| std::cmp::Reverse(systems.pips[*channel]));
        for channel in order {
            let more = spare.min(supply.draw[channel] - given[channel]);
            given[channel] += more;
            spare -= more;
        }
        if given == supply.draw {
            return supply;
        }
        let mut served: Vec<(usize, &FittedPart, &PartDef)> =
            (systems.parts.iter().take(MAX_PARTS).enumerate())
                .filter(|(nth, _)| supply.works(*nth))
                .filter_map(|(nth, fitted)| Some((nth, fitted, self.part(fitted.part)?)))
                .collect();
        // Those with the same priority stay in the order of the hardpoints.
        served.sort_by_key(|(.., part)| std::cmp::Reverse(part.record.priority));
        for (nth, fitted, part) in served {
            let (left, draw) = (&mut given[part.channel as usize], part.draw(fitted));
            if draw <= *left {
                *left -= draw;
            } else {
                supply.works &= !(1 << nth);
            }
        }
        supply
    }

    /// How many times as long as usual a craft with these parts takes to jump to another star
    /// system. A craft without a drive that works cannot jump. A damaged drive takes longer
    /// ([`PartRules::worn_jump`]).
    pub fn jump_time(&self, systems: &CraftSystems, rules: &PartRules) -> Option<f32> {
        let supply = self.supply(systems, rules);
        (systems.parts.iter().take(MAX_PARTS).enumerate())
            .filter(|(nth, _)| supply.works(*nth))
            .filter_map(|(_, fitted)| {
                let usual = self.part(fitted.part)?.record.jump_drive?;
                let whole = share(fitted.integrity, rules.worn_at);
                Some(usual * (rules.worn_jump - (rules.worn_jump - 1.0) * whole))
            })
            .reduce(|a, b| if b < a { b } else { a })
            .map(|times| times * self.times(systems, Some(&supply), Stat::JumpTime, rules))
    }

    /// Whether a craft with these parts has a jump drive, also when the drive does not work.
    pub fn has_jump_drive(&self, systems: &CraftSystems) -> bool {
        (systems
            .parts
            .iter()
            .filter_map(|fitted| self.part(fitted.part)))
        .any(|part| part.record.jump_drive.is_some())
    }

    /// Whether `effect` lasts on a craft with these parts.
    pub fn has_effect(&self, systems: &CraftSystems, effect: Effect) -> bool {
        self.lasting(systems).any(|active| active.effect == effect)
    }

    /// The effects that last on a craft with these parts.
    fn lasting(&self, systems: &CraftSystems) -> impl Iterator<Item = ActiveDef> {
        // The time of an effect is part of the time that its part still waits.
        (systems.parts.iter().filter(|fitted| fitted.wait_ms > 0)).filter_map(|fitted| {
            let active = self.part(fitted.part).and_then(|part| part.active);
            active.filter(|active| active.lasts(fitted))
        })
    }

    /// The tractor beam that a craft with these parts has switched on. A beam whose part is
    /// destroyed has ended.
    pub fn beam(&self, systems: &CraftSystems) -> Option<Beam> {
        self.lasting(systems).find_map(|active| active.beam)
    }

    /// How far the jammers reach that a craft with these parts has switched on, in metres.
    pub fn jams(&self, systems: &CraftSystems) -> Option<u16> {
        self.lasting(systems)
            .filter_map(|active| active.jam_m)
            .max()
    }

    /// The tow line of a craft with these parts, if it has one that is whole enough and switched
    /// on.
    pub fn tow_line(&self, systems: &CraftSystems) -> Option<TowLine> {
        let fitted = systems.parts.iter();
        let mut works = fitted.filter(|fitted| fitted.on && fitted.integrity > 0);
        works.find_map(|fitted| self.part(fitted.part)?.active?.line)
    }

    /// Whether the pilot of a craft with these parts pressed the key for its tow line in the tick
    /// of `msec` that has just run the parts.
    pub fn throws_line(&self, systems: &CraftSystems, msec: u32) -> bool {
        (systems.parts.iter().filter(|fitted| fitted.wait_ms > 0)).any(|fitted| {
            let active = self.part(fitted.part).and_then(|part| part.active);
            active.is_some_and(|active| {
                active.line.is_some() && active.turned(fitted, msec) == part_state::BEGAN
            })
        })
    }

    /// Switches the tractor beam of a craft with these parts off. The part has to wait as
    /// long as after every use.
    pub fn end_beam(&self, systems: &mut CraftSystems) {
        for fitted in &mut systems.parts {
            let active = self.part(fitted.part).and_then(|part| part.active);
            let beam = active.filter(|active| active.beam.is_some() && active.lasts(fitted));
            if let Some(active) = beam {
                fitted.wait_ms = active.cooldown_ms;
            }
        }
    }

    /// How far the sensors of a craft reach now, and how easy it is to find. `systems`
    /// come with what [`Self::supply`] says about them.
    pub fn senses(
        &self,
        vehicle: &VehicleDef,
        systems: Option<(&CraftSystems, &Supply)>,
        rules: &PartRules,
    ) -> Senses {
        let mut senses = Senses {
            sensors_m: vehicle.record.sensors_m,
            signature: vehicle.record.signature,
        };
        let Some((systems, supply)) = systems else {
            return senses;
        };
        senses.sensors_m *= supply.boosted(Channel::Systems, rules);
        for (nth, fitted) in systems.parts.iter().enumerate() {
            let Some(part) = (self.part(fitted.part))
                .filter(|part| supply.works(nth) && !part.record.tuning_deltas.is_empty())
            else {
                continue;
            };
            let whole = share(fitted.integrity, rules.worn_at);
            let times = |name: &str| {
                let by = part.record.tuning_deltas.get(name);
                by.map_or(1.0, |by| fmax(1.0 + (by - 1.0) * whole, 0.0))
            };
            senses.sensors_m *= times("sensors_mul");
            senses.signature *= times("signature_mul");
        }
        if self.has_effect(systems, Effect::SensorCloak) {
            senses.signature *= rules.cloaked;
        }
        let times = |stat| self.times(systems, Some(supply), stat, rules);
        senses.sensors_m *= times(Stat::Sensors);
        senses.signature *= times(Stat::Signature);
        senses
    }

    /// How many times as far as usual the shots of a craft stray: the parts that work with their
    /// `spread_mul`, then the mods and what the parts got by chance.
    pub fn spread(&self, systems: &CraftSystems, supply: &Supply, rules: &PartRules) -> f32 {
        let usual = self.times(systems, Some(supply), Stat::Spread, rules);
        (systems.parts.iter().enumerate())
            .filter(|(nth, _)| supply.works(*nth))
            .filter_map(|(_, fitted)| {
                let by = self
                    .part(fitted.part)?
                    .record
                    .tuning_deltas
                    .get("spread_mul")?;
                Some(1.0 + (by - 1.0) * share(fitted.integrity, rules.worn_at))
            })
            .fold(usual, |times, by| fmax(times * by, 0.0))
    }

    /// How many times as large as usual the mods and the rolled numbers of the parts make a
    /// number of the craft. All of them add up. `supply` says which of the parts work.
    pub(crate) fn times(
        &self,
        systems: &CraftSystems,
        supply: Option<&Supply>,
        stat: Stat,
        rules: &PartRules,
    ) -> f32 {
        let own = systems.times(stat);
        if !self.has_rolls {
            return own;
        }
        let rolled = (systems.parts.iter().take(MAX_PARTS).enumerate())
            .filter(|(nth, _)| supply.is_none_or(|supply| supply.works(*nth)))
            .filter_map(|(_, fitted)| Some((self.part(fitted.part)?, fitted)))
            .filter(|(part, _)| !part.rolled.is_empty())
            .map(|(part, fitted)| {
                let by: i32 = (part.rolls(fitted.instance))
                    .filter(|(rolled, _)| rolled.covers(stat))
                    .map(|(_, by)| i32::from(by))
                    .sum();
                by as f32 / 1_000.0 * share(fitted.integrity, rules.worn_at)
            })
            .sum::<f32>();
        // Without any mass a craft would speed up without end.
        fmax(own + rolled, if stat == Stat::Mass { 0.1 } else { 0.0 })
    }

    /// Changes `stats` by what the parts, the crew and the cargo of a craft do now. The order
    /// is that of docs/VEHICLES.md, "How the numbers of a vehicle add up".
    pub(crate) fn tuned(
        &self,
        vehicle: &VehicleDef,
        mut stats: CraftStats,
        systems: &CraftSystems,
        rules: &PartRules,
    ) -> CraftStats {
        let supply = self.supply(systems, rules);
        let mut engines = Engines::default();
        for (nth, fitted) in systems.parts.iter().enumerate() {
            let Some(part) = self.part(fitted.part) else {
                continue;
            };
            stats.mass_kg += part.record.mass_kg;
            let whole = share(fitted.integrity, rules.worn_at);
            if part.record.kind == ENGINE {
                let place = vehicle.hardpoints.iter().find(|h| h.id == fitted.hardpoint);
                let at = place.map_or([0.0; 3], |place| place.record.at);
                engines.add(at, if supply.works(nth) { whole } else { 0.0 });
            }
            if !supply.works(nth) {
                continue;
            }
            for (name, by) in &part.record.tuning_deltas {
                change(&mut stats, name, *by, whole);
            }
        }
        let is_changed = self.has_rolls || !systems.effects.is_empty();
        let times = |stat| self.times(systems, Some(&supply), stat, rules);
        stats.turn = stats.turn.map(|turn| turn * stats.load.crew);
        if is_changed {
            stats.mass_kg *= times(Stat::Mass);
        }
        stats.mass_kg += stats.load.cargo_kg;
        // More mass on the same engines means less acceleration.
        let slower = vehicle.record.mass_kg / fmax(stats.mass_kg, 1.0);
        let power = supply.boosted(Channel::Engines, rules);
        let (mut speed, mut push) = (power, power * slower);
        let working = engines.working();
        push *= working;
        // The thrusters that turn the craft get their power from the engines too.
        let turns = power * (1.0 - rules.turn_lost * (1.0 - working));
        if self.has_effect(systems, Effect::AfterburnerBurst) {
            let [faster, harder] = rules.burst;
            speed *= faster;
            push *= harder;
        }
        // Neither the pips nor a burst change the brakes.
        let brakes = stats.thrust[1] * slower;
        stats.thrust = stats.thrust.map(|thrust| thrust * push);
        stats.thrust[1] = brakes;
        stats.turn = stats.turn.map(|turn| turn * turns);
        stats.top_speed *= speed;
        stats.boost_speed *= speed;
        if is_changed {
            for (thrust, stat) in stats.thrust.iter_mut().zip(Stat::OF_THRUST) {
                *thrust *= times(stat);
            }
            for (turn, stat) in stats.turn.iter_mut().zip(Stat::OF_TURN) {
                *turn *= times(stat);
            }
            stats.top_speed *= times(Stat::TopSpeed);
            stats.boost_speed *= times(Stat::BoostSpeed);
        }
        let [pitch, yaw, _] = stats.turn;
        let [up, left] = engines.lopsided();
        stats.pull = [up * pitch * rules.pull, left * yaw * rules.pull];
        within_limits(stats)
    }

    /// What the part number `nth` of a craft does now, as bits of
    /// `sim_core::craft::part_state`. `supply` is what [`Self::supply`] says about the parts.
    pub fn part_state(&self, fitted: &FittedPart, (supply, nth): (&Supply, usize)) -> u32 {
        let active = self.part(fitted.part).and_then(|part| part.active);
        let lasts = active.is_some_and(|active| active.lasts(fitted));
        [
            (supply.works(nth), part_state::WORKS),
            (lasts, part_state::ACTIVE),
            (fitted.on, part_state::ON),
            (fitted.hot, part_state::TOO_HOT),
        ]
        .iter()
        .filter(|(is, _)| *is)
        .fold(0, |bits, (_, bit)| bits | bit)
    }

    /// The pips after the crew asked for `first`, the channel that has to go first.
    /// Asking for it again brings the balance back.
    pub fn favoured(pips: [u8; 4], first: usize, rules: &PartRules) -> [u8; 4] {
        let most = rules.favoured.clamp(BALANCED[0], MOST_PIPS);
        let rest = PIPS as u8 - most;
        let mut wanted = [rest / 3; 4];
        // What cannot be divided by three goes to the first of the others.
        let others = (0..4).filter(|channel| *channel != first);
        for channel in others.take(usize::from(rest % 3)) {
            wanted[channel] += 1;
        }
        wanted[first] = most;
        if wanted == pips { BALANCED } else { wanted }
    }

    /// One tick of the parts of a craft: effects start and end, and parts get hot
    /// and cool down. `control` is what the crew does now.
    pub fn run_parts(
        &self,
        systems: &mut CraftSystems,
        control: &ControlFrame,
        (now_ms, msec): (u64, u32),
        rules: &PartRules,
    ) -> Ran {
        let mut ran = Ran::default();
        let works = self.supply(systems, rules);
        for nth in 0..systems.parts.len() {
            let own = systems.parts[nth];
            let Some(part) = self.part(own.part) else {
                continue;
            };
            let mut next = own;
            let mut heat = i64::from(own.heat);
            if let Some(active) = &part.active {
                let step = u16::try_from(msec).unwrap_or(u16::MAX);
                if active.lasts(&own) && !works.works(nth) {
                    next.wait_ms = active.cooldown_ms;
                } else if own.wait_ms > 0 {
                    next.wait_ms = own.wait_ms.saturating_sub(step);
                } else if works.works(nth)
                    && control.buttons & active.button != 0
                    && heat + i64::from(active.heat) <= TOO_HOT
                {
                    next.wait_ms = active.duration_ms + active.cooldown_ms;
                    heat += i64::from(active.heat);
                    ran.started.push(active.effect);
                }
            }
            if part.heat_per_s > 0 || heat > 0 || own.hot {
                let is_busy = works.works(nth) && part.is_busy(&next, control);
                let rate = i64::from(is_busy) * i64::from(part.heat_per_s);
                heat += counted(rate - i64::from(rules.cool_per_s), now_ms, msec);
                next.hot = heat >= TOO_HOT || own.hot && heat > i64::from(rules.cooled_at);
                next.heat = heat.clamp(0, TOO_HOT) as u16;
            }
            if next != own {
                systems.parts[nth] = next;
                ran.changed = true;
            }
        }
        ran
    }
}

impl PartDef {
    /// How much power the part needs in this state.
    fn draw(&self, fitted: &FittedPart) -> u32 {
        let own = self.record.active.as_ref();
        let lasts = self.active.is_some_and(|active| active.lasts(fitted));
        let more = own.filter(|_| lasts).map_or(0, |own| own.power_draw);
        u32::try_from(self.record.power_draw.saturating_add(more)).unwrap_or(0)
    }

    /// Whether the part works so hard that it gets hot. A gun does from a shot
    /// until it can fire again, a part with an effect while the effect lasts, and an
    /// engine while the pilot boosts. Any other part always does.
    fn is_busy(&self, fitted: &FittedPart, control: &ControlFrame) -> bool {
        if let Some(active) = &self.active {
            return active.lasts(fitted);
        }
        if self.record.gun.is_some() {
            return fitted.wait_ms > 0;
        }
        if self.channel == Channel::Engines {
            return control.buttons & vehicle_buttons::BOOST != 0 && control.translate[0] > 0;
        }
        true
    }
}

/// What the parts of a craft did in a tick.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Ran {
    /// The effects that started.
    pub started: Vec<Effect>,
    /// Whether any part is different now.
    pub changed: bool,
}

/// The names that `PartRecord::tuning_deltas` can have.
pub(crate) const DELTAS: [&str; 12] = [
    "mass_mul",
    "accel_mul",
    "accel_add_m_s2",
    "turn_mul",
    "turn_add_deg_s",
    "top_speed_mul",
    "top_speed_add_m_s",
    "boost_speed_mul",
    "boost_speed_add_m_s",
    "sensors_mul",
    "signature_mul",
    "spread_mul",
];

/// Changes `stats` by one entry of a part's `tuning_deltas`. A worn part does only
/// `whole` of it, from 0 to 1.
fn change(stats: &mut CraftStats, name: &str, by: f32, whole: f32) {
    let radians = std::f32::consts::PI / 180.0;
    let (times, more) = (fmax(1.0 + (by - 1.0) * whole, 0.0), by * whole);
    // What a vehicle cannot do at all stays that way.
    let add = |own: f32, more: f32| {
        if own > 0.0 {
            fmax(own + more, 0.0)
        } else {
            own
        }
    };
    match name {
        "mass_mul" => stats.mass_kg *= by,
        "accel_mul" => stats.thrust = stats.thrust.map(|thrust| thrust * times),
        "accel_add_m_s2" => stats.thrust = stats.thrust.map(|own| add(own, more)),
        "turn_mul" => stats.turn = stats.turn.map(|turn| turn * times),
        "turn_add_deg_s" => stats.turn = stats.turn.map(|own| add(own, more * radians)),
        "top_speed_mul" => stats.top_speed *= times,
        "top_speed_add_m_s" => stats.top_speed += more,
        "boost_speed_mul" => stats.boost_speed *= times,
        "boost_speed_add_m_s" => stats.boost_speed += more,
        _ => {}
    }
}

/// The limits of the engine for the numbers of a craft, whatever parts it has. A
/// craft beyond them would leave its cell in a moment or turn half around in a
/// tick.
pub(crate) fn within_limits(stats: CraftStats) -> CraftStats {
    const FASTEST: f32 = 20_000.0;
    const HARDEST: f32 = 2_000.0;
    const QUICKEST: f32 = 30.0;
    let within = |number: f32, most: f32| fmin(fmax(number, 0.0), most);
    CraftStats {
        mass_kg: fmax(stats.mass_kg, 1.0),
        thrust: stats.thrust.map(|thrust| within(thrust, HARDEST)),
        turn: stats.turn.map(|turn| within(turn, QUICKEST)),
        pull: stats.pull.map(|pull| fclamp(pull, -QUICKEST, QUICKEST)),
        top_speed: within(stats.top_speed, FASTEST),
        boost_speed: within(stats.boost_speed, FASTEST),
        load: stats.load,
    }
}
