//! Rest and scripted acting animation types carried on `Fighter`.

/// What a rest is measured from.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rest {
    pub since: u64,
    pub open: bool,
    pub hp: i32,
    pub view: [f32; 3],
}

impl Rest {
    pub fn encode(&self, out: &mut sim_core::wire::Writer) {
        out.u64(self.since);
        out.u8(u8::from(self.open));
        out.u32(self.hp as u32);
        for v in self.view {
            out.f32(v);
        }
    }

    pub fn decode(
        input: &mut sim_core::wire::ByteReader<'_>,
    ) -> Result<Rest, sim_core::wire::DecodeError> {
        Ok(Rest {
            since: input.u64()?,
            open: input.u8()? != 0,
            hp: input.u32()? as i32,
            view: [input.f32()?, input.f32()?, input.f32()?],
        })
    }
}

/// The first fire-and-forget `ANIMATION_…` constant: those below loop.
pub const FIRE_AND_FORGET: u16 = 100;

/// Where the animations by `animations.2da` row that loop are numbered from.
pub const LOOPED_ROWS: u16 = 20_000;

/// `ANIMATION_LOOPING_DEAD`: death clip constant (`combat::death::DIE`).
pub const DIE: u16 = 10_080;

/// The clips of a living area's people (`living::Book`) are numbered from
/// here: those played once and those that loop, a thousand of each, first
/// those that move the whole body, then those over the upper body alone.
pub const LIFE_ONCE: u16 = 16_000;
pub const LIFE_LOOP: u16 = 26_000;
/// From a whole body's clip to the upper body's.
pub const LIFE_OVER: u16 = 1_000;

/// How long (ms) a living area's clip is played that somebody dies in
/// (`Acting::dies`): longer than anybody lies there.
pub const DIES_IN: u32 = u32::MAX - 1;

/// Whether `animation` is a living area's clip.
#[inline]
pub fn of_life(animation: u16) -> bool {
    let within = |from: u16| (from..from + 2 * LIFE_OVER).contains(&animation);
    within(LIFE_ONCE) || within(LIFE_LOOP)
}

/// Whether `animation` is a living area's clip over the upper body alone:
/// the body walks on under it.
#[inline]
pub fn over_a_walk(animation: u16) -> bool {
    of_life(animation) && (animation / LIFE_OVER) % 2 == 1
}

/// What started an [`Acting`] clip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ActingOrigin {
    #[default]
    Script = 0,
    Combat = 1,
    Skill = 2,
}

impl ActingOrigin {
    #[inline]
    pub fn code(self) -> u8 {
        self as u8
    }

    pub fn decode(
        input: &mut sim_core::wire::ByteReader<'_>,
    ) -> Result<Self, sim_core::wire::DecodeError> {
        let at = input.at();
        match input.u8()? {
            0 => Ok(ActingOrigin::Script),
            1 => Ok(ActingOrigin::Combat),
            2 => Ok(ActingOrigin::Skill),
            _ => Err(input.invalid("acting origin", at)),
        }
    }
}

/// An animation a script plays on a character (`ActionPlayAnimation`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Acting {
    pub animation: u16,
    pub since: u64,
    pub ms: u32,
    pub origin: ActingOrigin,
}

impl Acting {
    #[inline]
    pub fn playing(&self, now: u64) -> bool {
        now < self.since.saturating_add(u64::from(self.ms))
    }

    /// Whether somebody dies in this clip where they are: it plays on after
    /// their death, and its last frame stays.
    #[inline]
    pub fn dies(self) -> bool {
        self.animation == DIE || (of_life(self.animation) && self.ms == DIES_IN)
    }

    #[inline]
    pub fn outlives_a_clear(self) -> bool {
        self.dies() || self.ms == u32::MAX
    }

    #[inline]
    pub fn outlives_combat_clear(self) -> bool {
        self.outlives_a_clear() || matches!(self.origin, ActingOrigin::Script | ActingOrigin::Skill)
    }
}
