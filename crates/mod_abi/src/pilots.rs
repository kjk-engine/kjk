//! The functions of `kjk.vehicle@1` that think for AI pilots, AI gunners and missiles.
//!
//! All four run only on the host. Each one gets everybody of the mod who has a turn in one call.
//! The host flies the ships, aims the guns and turns the missiles. The functions only say what
//! they want.
//!
//! `kjk_pilot_plan` says what AI pilots do next. It is called for pilots whose record names a
//! planner of the mod (`[vehicle.planners.<name>]`), some times in a second. It can read the
//! campaign and the vehicles, and it can call services and change things as `kjk_part_tick` can.
//!
//! The other three only calculate. They have no access to stored values, vehicles, events or
//! random numbers. They get what they need in their arguments, and the same arguments must give
//! the same answer.
//!
//! * `kjk_pilot_decide` says whether an AI pilot fights on, flees, throws its cargo away,
//!   surrenders or calls for help. The host also asks it for fights that no player sees.
//! * `kjk_turret_choose` picks the targets of AI gunners.
//! * `kjk_missile_guide` says in which direction guided missiles turn.

use crate::NO_ID;

/// The function that says what AI pilots do next.
pub const EXPORT_PILOT_PLAN: &str = "kjk_pilot_plan";
/// The function that says what AI pilots do about a fight as a whole.
pub const EXPORT_PILOT_DECIDE: &str = "kjk_pilot_decide";
/// The function that picks the targets of AI gunners.
pub const EXPORT_TURRET_CHOOSE: &str = "kjk_turret_choose";
/// The function that guides missiles.
pub const EXPORT_MISSILE_GUIDE: &str = "kjk_missile_guide";

/// The fuel of one call of `kjk_pilot_plan`.
pub const PLAN_FUEL: u64 = 250_000;
/// The fuel of one call of each of the other three functions.
pub const PURE_FUEL: u64 = 100_000;

/// How many planners, functions for choices, gunners and guides one mod can have. It holds for
/// each kind on its own.
pub const MOST_PILOT_HOOKS: usize = 32;
/// The most pilots of one call of `kjk_pilot_plan`.
pub const MOST_PLANS_OF_CALL: usize = 32;
/// The most pilots of one call of `kjk_pilot_decide`.
pub const MOST_CHOICES_OF_CALL: usize = 64;
/// The most gunners of one call of `kjk_turret_choose`.
pub const MOST_GUNNERS_OF_CALL: usize = 32;
/// The most enemies that one gunner can choose from. When there are more, the nearest ones
/// count.
pub const MOST_PREY_OF_GUNNER: usize = 64;
/// The most missiles of one call of `kjk_missile_guide`.
pub const MOST_MISSILES_OF_CALL: usize = 44;

/// What a planner wants ([`Plan::plan`]).
pub mod plan {
    /// The pilot carries out the order that it has.
    pub const AS_TOLD: u32 = 0;
    /// It attacks the enemies that it finds.
    pub const FREE: u32 = 1;
    /// It keeps its place in its squad and attacks nobody. Without a squad it does what it is
    /// told.
    pub const FOLLOW: u32 = 2;
    /// It attacks the vehicle [`super::Plan::target`] and nobody else.
    pub const ATTACK: u32 = 3;
    /// It goes to the place [`super::Plan::at`], stays there and attacks nobody.
    pub const HOLD: u32 = 4;
    /// It goes to the place [`super::Plan::at`], and it attacks the enemies that it finds on
    /// its way.
    pub const GO: u32 = 5;
}

/// The bits of [`PlanRow::state`].
pub mod plan_state {
    /// The pilot flees from its enemies.
    pub const FLEES: u32 = 1 << 0;
    /// It has called for help in this fight.
    pub const CALLED: u32 = 1 << 1;
    /// It has goods that others may want.
    pub const CARGO: u32 = 1 << 2;
    /// It has goods that it took from somebody else.
    pub const LOOT: u32 = 1 << 3;
    /// A missile follows the vehicle.
    pub const HUNTED: u32 = 1 << 4;
    /// It fights for the players' party.
    pub const PARTY: u32 = 1 << 5;
}

/// What a pilot does about a fight as a whole.
pub mod choice {
    pub const FIGHT: u32 = 0;
    /// It flies away from its enemies.
    pub const FLEE: u32 = 1;
    /// It throws its goods away, so that the enemies stop to take them.
    pub const DROP_CARGO: u32 = 2;
    /// It gives up. Nobody attacks it any more, and it does not fight again.
    pub const SURRENDER: u32 = 3;
    /// Friends who have nothing to do come and attack its enemy.
    pub const CALL_FOR_HELP: u32 = 4;
    /// What the engine would choose with the numbers of the pilot's record.
    pub const BY_RECORD: u32 = 5;
}

/// The bits of [`ChoiceRow::state`].
pub mod choice_state {
    /// The ship has goods that others may want.
    pub const CARGO: u32 = 1 << 0;
    /// It has goods that it took from somebody else.
    pub const LOOT: u32 = 1 << 1;
    /// Somebody could come to help who attacks nobody yet.
    pub const FRIENDS: u32 = 1 << 2;
    /// It has called for help in this fight.
    pub const CALLED: u32 = 1 << 3;
}

/// The head of the input of `kjk_pilot_plan`. [`Self::rows`] of [`PlanRow`] follow it.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PlansCtx {
    pub now_ms: u64,
    pub tick: u64,
    pub rows: u32,
    pub reserved: u32,
}

/// An AI pilot who has a turn.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PlanRow {
    /// The record of the pilot, as `crate::campaign::name_number` of its name.
    pub pilot: u64,
    /// The vehicle that it flies.
    pub craft: u32,
    /// Which planner of the mod it is, as `crate::interop::method` of its name in `mod.toml`.
    pub planner: u32,
    /// What it was told to do: one of [`crate::vehicle::order`].
    pub order: u32,
    /// The vehicle that it was told to attack, or [`NO_ID`].
    pub order_target: u32,
    /// The place that it was told to go to, in metres from the origin of the cell.
    pub order_at: [f32; 3],
    /// The vehicle that leads its squad, or [`NO_ID`].
    pub leader: u32,
    /// The vehicle that it attacks now, or [`NO_ID`].
    pub target: u32,
    /// Bits of [`plan_state`].
    pub state: u32,
    /// The share of its hull points that is left, from 0 to 1.
    pub hull: f32,
    /// How strong the vehicle is. `read_craft_contacts` gives the same number for others.
    pub strength: f32,
    /// What the planner answered last: one of [`plan`].
    pub plan: u32,
    /// For how much time this turn stands.
    pub since_ms: u32,
}

/// What the planner wants a pilot to do until its next turn.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plan {
    /// One of [`plan`].
    pub plan: u32,
    /// The vehicle to attack. Only [`plan::ATTACK`] reads it.
    pub target: u32,
    /// A place in metres from the origin of the cell. Only [`plan::HOLD`] and [`plan::GO`] read
    /// it.
    pub at: [f32; 3],
    pub reserved: u32,
}

impl Default for Plan {
    fn default() -> Self {
        Self::AS_TOLD
    }
}

impl Plan {
    /// The pilot carries out the order that it has.
    pub const AS_TOLD: Self = Self::of(plan::AS_TOLD);

    const fn of(plan: u32) -> Self {
        Self {
            plan,
            target: NO_ID,
            at: [0.0; 3],
            reserved: 0,
        }
    }

    /// The pilot attacks the enemies that it finds.
    pub const fn free() -> Self {
        Self::of(plan::FREE)
    }

    /// It keeps its place in its squad and attacks nobody.
    pub const fn follow() -> Self {
        Self::of(plan::FOLLOW)
    }

    /// It attacks the vehicle `target` and nobody else.
    pub const fn attack(target: u32) -> Self {
        Self {
            target,
            ..Self::of(plan::ATTACK)
        }
    }

    /// It goes to `at`, stays there and attacks nobody.
    pub const fn hold(at: [f32; 3]) -> Self {
        Self {
            at,
            ..Self::of(plan::HOLD)
        }
    }

    /// It goes to `at` and attacks the enemies that it finds on its way.
    pub const fn go(at: [f32; 3]) -> Self {
        Self {
            at,
            ..Self::of(plan::GO)
        }
    }
}

/// The head of the input of `kjk_pilot_decide`. [`Self::rows`] of [`ChoiceRow`] follow it.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ChoicesCtx {
    pub rows: u32,
    pub reserved: u32,
}

/// How a fight stands for one AI pilot.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ChoiceRow {
    /// The record of the pilot, as `crate::campaign::name_number` of its name.
    pub pilot: u64,
    /// Which function of the mod it is, as `crate::interop::method` of its name in the list
    /// `choices` in `mod.toml`.
    pub choices: u32,
    /// What the pilot chose last: one of [`choice`].
    pub now: u32,
    /// The share of its hull points that is left, from 0 to 1.
    pub hull: f32,
    /// How strong its own side is, as a share of both sides together. With 0.5 both are equally
    /// strong.
    pub odds: f32,
    /// How fast it is with its boost, compared with the fastest enemy. With 1 both are equally
    /// fast.
    pub speed: f32,
    /// Bits of [`choice_state`].
    pub state: u32,
}

/// The head of the input of `kjk_turret_choose`. [`Self::rows`] of [`GunnerRow`] follow it, and
/// after them [`Self::prey`] of [`PreyRow`].
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GunnersCtx {
    pub rows: u32,
    pub prey: u32,
}

/// An AI gunner who picks a target.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GunnerRow {
    /// The record of the gunner, as `crate::campaign::name_number` of its name.
    pub gunner: u64,
    /// Which function of the mod it is, as `crate::interop::method` of its name in the list
    /// `gunners` in `mod.toml`.
    pub policy: u32,
    /// The vehicle of the gunner.
    pub craft: u32,
    /// The target that it has now, or [`NO_ID`].
    pub now: u32,
    /// Where its enemies begin in the list of [`PreyRow`], and how many they are.
    pub first: u32,
    pub count: u32,
    pub reserved: u32,
}

/// An enemy that a gunner can hit now.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PreyRow {
    pub craft: u32,
    /// How far away it is. 1 is as far as the gunner fires.
    pub far_share: f32,
    /// The share of its hull points that is left, from 0 to 1.
    pub hull_share: f32,
    /// 1 when its pilot attacks the vehicle of the gunner.
    pub attacks_us: u32,
}

/// The head of the input of `kjk_missile_guide`. [`Self::rows`] of [`GuideRow`] follow it.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GuidesCtx {
    pub now_ms: u64,
    /// The length of the tick in milliseconds.
    pub msec: u32,
    pub rows: u32,
}

/// A missile in flight.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct GuideRow {
    /// The record of the guidance, as `crate::campaign::name_number` of its name.
    pub guidance: u64,
    pub missile: u32,
    /// Which function of the mod it is, as `crate::interop::method` of its name in the list
    /// `guides` in `mod.toml`.
    pub guide: u32,
    /// The vehicle that fired it.
    pub shooter: u32,
    /// The vehicle that it follows, or [`NO_ID`] when it has lost it or never had one.
    pub target: u32,
    /// How long it has been flying.
    pub age_ms: u32,
    /// The way from the missile to its target in metres, along the axes of the cell. It is 0
    /// without a target.
    pub to: [f32; 3],
    /// The velocities of the missile and of its target in metres per second.
    pub vel: [f32; 3],
    pub target_vel: [f32; 3],
    /// How fast the missile can turn, and how far from its nose it can see its target.
    pub turn_deg_s: f32,
    pub seeker_deg: f32,
}

/// Where a missile turns.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct GuideWay {
    /// The direction in which it wants to fly, along the axes of the cell and with any length. The
    /// host turns it there as fast as it can turn. With three zeros it flies straight on.
    pub way: [f32; 3],
    /// 1 when the missile loses its target. It then flies straight on for good, unless this
    /// function turns it.
    pub is_lost: u32,
}

impl GuideWay {
    /// The missile flies straight on.
    pub const STRAIGHT: Self = Self {
        way: [0.0; 3],
        is_lost: 0,
    };

    /// It turns to the direction `way`.
    pub const fn toward(way: [f32; 3]) -> Self {
        Self { way, is_lost: 0 }
    }

    /// It loses its target and flies straight on.
    pub const fn lost() -> Self {
        Self {
            way: [0.0; 3],
            is_lost: 1,
        }
    }
}

/// The work of a call of one of these functions: rows with a question each, and the place for
/// their answers.
pub struct Asked<'a, C, R, A> {
    pub ctx: C,
    pub rows: &'a [R],
    out: &'a mut [A],
}

impl<C, R, A> Asked<'_, C, R, A> {
    /// Answers each row with what `answer` says about it. Gives the result of the function.
    pub fn answer(self, mut answer: impl FnMut(&C, &R) -> A) -> i32 {
        for (row, out) in self.rows.iter().zip(self.out) {
            *out = answer(&self.ctx, row);
        }
        0
    }
}

/// Reads a head of the type `C`, its rows and the place for the answers.
///
/// # Safety
/// As in [`plans`]. `count` must give the number of rows that the host wrote.
pub(crate) unsafe fn asked<'a, C: Copy, R, A>(
    input: *const u8,
    output: *mut u8,
    count: impl Fn(&C) -> u32,
) -> Asked<'a, C, R, A> {
    // SAFETY: the host writes a head at `input`, aligned to 8, and then the rows. Every head is
    // a multiple of 8 bytes long. The host gives one answer for each row at `output`, aligned to
    // 8, and every pattern of bits is a valid answer.
    unsafe {
        let ctx = input.cast::<C>().read();
        let rows = count(&ctx) as usize;
        Asked {
            ctx,
            rows: core::slice::from_raw_parts(input.add(size_of::<C>()).cast(), rows),
            out: core::slice::from_raw_parts_mut(output.cast(), rows),
        }
    }
}

/// Reads the arguments of `kjk_pilot_plan`.
///
/// # Safety
/// The arguments must be the ones that the host gave to the function, and nothing else may refer
/// to the output while the result lives.
pub unsafe fn plans<'a>(input: *const u8, output: *mut u8) -> Asked<'a, PlansCtx, PlanRow, Plan> {
    // SAFETY: the caller keeps to what `asked` needs.
    unsafe { asked(input, output, |ctx: &PlansCtx| ctx.rows) }
}

/// Reads the arguments of `kjk_pilot_decide`. An answer is one of [`choice`].
///
/// # Safety
/// As in [`plans`].
pub unsafe fn choices<'a>(
    input: *const u8,
    output: *mut u8,
) -> Asked<'a, ChoicesCtx, ChoiceRow, u32> {
    // SAFETY: the caller keeps to what `asked` needs.
    unsafe { asked(input, output, |ctx: &ChoicesCtx| ctx.rows) }
}

/// Reads the arguments of `kjk_missile_guide`.
///
/// # Safety
/// As in [`plans`].
pub unsafe fn missiles<'a>(
    input: *const u8,
    output: *mut u8,
) -> Asked<'a, GuidesCtx, GuideRow, GuideWay> {
    // SAFETY: the caller keeps to what `asked` needs.
    unsafe { asked(input, output, |ctx: &GuidesCtx| ctx.rows) }
}

/// The gunners of a call of `kjk_turret_choose`.
pub struct Gunners<'a> {
    asked: Asked<'a, GunnersCtx, GunnerRow, u32>,
    prey: &'a [PreyRow],
}

/// Reads the arguments of `kjk_turret_choose`.
///
/// # Safety
/// As in [`plans`].
pub unsafe fn gunners<'a>(input: *const u8, output: *mut u8) -> Gunners<'a> {
    // SAFETY: the caller keeps to what `asked` needs, and the host writes `prey` rows after the
    // gunners.
    unsafe {
        let asked: Asked<'a, GunnersCtx, GunnerRow, u32> =
            asked(input, output, |ctx: &GunnersCtx| ctx.rows);
        let prey = asked.rows.as_ptr_range().end.cast();
        Gunners {
            prey: core::slice::from_raw_parts(prey, asked.ctx.prey as usize),
            asked,
        }
    }
}

impl Gunners<'_> {
    /// Gives each gunner the target that `choose` picks among the enemies that it can hit. With
    /// none it holds its fire. Gives the result of the function.
    pub fn answer(self, mut choose: impl FnMut(&GunnerRow, &[PreyRow]) -> Option<u32>) -> i32 {
        let prey = self.prey;
        self.asked.answer(|_, gunner| {
            let first = gunner.first as usize;
            let found = prey.get(first..first + gunner.count as usize);
            choose(gunner, found.unwrap_or(&[])).unwrap_or(NO_ID)
        })
    }
}
