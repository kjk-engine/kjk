//! Persistent state of an isolated, single-player Sandbox session.

use std::collections::{BTreeMap, BTreeSet};

use crate::wire::{DecodeError, Reader, Writer};

/// A character's build before taking a level, including unspent skill points.
pub type LevelCheckpoint = (crate::combat::Sheet, crate::levels::Career, u8);

/// AI controls shared by the roster, existing actors and the copied tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NpcSettings {
    /// Whether this NPC may run its combat AI.
    pub ai: bool,
    /// Whether a hostile NPC may choose the party as its target.
    pub target_player: bool,
}

/// The NPC build and settings copied into a seat's tool.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolSelection {
    /// Operation copied to the tool.
    pub operation: Operation,
    /// Whether a newly spawned NPC starts hostile.
    pub hostile: bool,
    /// Current AI and party targeting controls.
    pub settings: NpcSettings,
}

/// A native creature build and its independently selected visual template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spawn {
    pub template: String,
    pub appearance: Option<String>,
}

/// The NPC's weapon selection, including an optional off hand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Weapons {
    Default,
    Single(String),
    Dual {
        main: Option<String>,
        off: Option<String>,
    },
}

/// A customization to apply to a spawned NPC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Customization {
    pub hp: u16,
    pub fp: u16,
    pub feats: Vec<u16>,
    pub powers: Vec<u16>,
    pub weapons: Weapons,
    pub hostility: Hostility,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hostility {
    Keep,
    Friendly,
    Hostile,
}

/// What a trigger press is intended to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Operation {
    Spawn(Spawn),
    Customize(Customization),
    Delete,
}

impl Spawn {
    pub(crate) fn encode(&self, out: &mut Writer) {
        out.string(&self.template);
        out.u8(u8::from(self.appearance.is_some()));
        if let Some(appearance) = &self.appearance {
            out.string(appearance);
        }
    }

    pub(crate) fn decode(input: &mut Reader) -> Result<Self, DecodeError> {
        Ok(Self {
            template: input.string()?,
            appearance: read_optional(input)?,
        })
    }
}

fn write_optional(out: &mut Writer, text: Option<&str>) {
    out.u8(u8::from(text.is_some()));
    if let Some(text) = text {
        out.string(text);
    }
}

fn read_optional(input: &mut Reader) -> Result<Option<String>, DecodeError> {
    if input.u8()? != 0 {
        Ok(Some(input.string()?))
    } else {
        Ok(None)
    }
}

impl Customization {
    pub(crate) fn encode(&self, out: &mut Writer) {
        out.u16(self.hp);
        out.u16(self.fp);
        for rows in [&self.feats, &self.powers] {
            out.u32(rows.len() as u32);
            for row in rows {
                out.u16(*row);
            }
        }
        match &self.weapons {
            Weapons::Default => out.u8(0),
            Weapons::Single(main) => {
                out.u8(1);
                out.string(main);
            }
            Weapons::Dual { main, off } => {
                out.u8(2);
                write_optional(out, main.as_deref());
                write_optional(out, off.as_deref());
            }
        }
        out.u8(match self.hostility {
            Hostility::Keep => 0,
            Hostility::Friendly => 1,
            Hostility::Hostile => 2,
        });
    }

    pub(crate) fn decode(input: &mut Reader) -> Result<Self, DecodeError> {
        let hp = input.u16()?;
        let fp = input.u16()?;
        let mut rows = || {
            (0..input.u32()?)
                .map(|_| input.u16())
                .collect::<Result<Vec<_>, _>>()
        };
        let feats = rows()?;
        let powers = rows()?;
        let weapons = match input.u8()? {
            0 => Weapons::Default,
            1 => Weapons::Single(input.string()?),
            2 => Weapons::Dual {
                main: read_optional(input)?,
                off: read_optional(input)?,
            },
            _ => return Err(input.invalid("Sandbox weapon selection", input.at() - 1)),
        };
        let hostility = match input.u8()? {
            0 => Hostility::Keep,
            1 => Hostility::Friendly,
            2 => Hostility::Hostile,
            _ => return Err(input.invalid("Sandbox hostility", input.at() - 1)),
        };
        Ok(Self {
            hp,
            fp,
            feats,
            powers,
            weapons,
            hostility,
        })
    }
}

impl Operation {
    pub(crate) fn encode(&self, out: &mut Writer) {
        match self {
            Self::Spawn(spawn) => {
                out.u8(0);
                spawn.encode(out);
            }
            Self::Customize(customization) => {
                out.u8(1);
                customization.encode(out);
            }
            Self::Delete => out.u8(2),
        }
    }

    pub(crate) fn decode(input: &mut Reader) -> Result<Self, DecodeError> {
        match input.u8()? {
            0 => Ok(Self::Spawn(Spawn::decode(input)?)),
            1 => Ok(Self::Customize(Customization::decode(input)?)),
            2 => Ok(Self::Delete),
            _ => Err(input.invalid("Sandbox tool operation", input.at() - 1)),
        }
    }

    pub(crate) fn order(&self, hostile: bool, settings: NpcSettings) -> crate::action::ArenaOrder {
        use crate::action::ArenaOrder;
        match self {
            Self::Spawn(spawn) => ArenaOrder::SandboxSpawn {
                spawn: spawn.clone(),
                hostile,
                ai: settings.ai,
                target_player: settings.target_player,
            },
            Self::Customize(customization) => ArenaOrder::SandboxCustomize(customization.clone()),
            Self::Delete => ArenaOrder::SandboxDelete,
        }
    }
}

impl ToolSelection {
    pub(crate) fn encode(&self, out: &mut Writer) {
        self.operation.encode(out);
        out.u8(u8::from(self.hostile)
            | (u8::from(self.settings.ai) << 1)
            | (u8::from(self.settings.target_player) << 2));
    }

    pub(crate) fn from_bits(operation: Operation, bits: u8) -> Self {
        Self {
            operation,
            hostile: bits & 1 != 0,
            settings: NpcSettings {
                ai: bits & 2 != 0,
                target_player: bits & 4 != 0,
            },
        }
    }

    pub(crate) fn decode(input: &mut Reader) -> Result<Self, DecodeError> {
        Ok(Self::from_bits(Operation::decode(input)?, input.u8()?))
    }
}

/// Stored only when the session is Sandbox.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct State {
    /// Progression checkpoints by character id.
    pub levels: BTreeMap<u32, Vec<LevelCheckpoint>>,
    /// Spawned NPC controls by actor id.
    pub actors: BTreeMap<u32, NpcSettings>,
    /// Copied tool selections by player seat.
    pub tools: BTreeMap<u8, ToolSelection>,
    /// Actors whose tool trigger is already held.
    pub held: BTreeSet<u32>,
    /// Flying actors and their last collision-free origin above the pit.
    pub flying: BTreeMap<u32, [f32; 3]>,
}

impl State {
    /// Report only a fresh trigger press. Release, death and unequipping rearm it.
    pub fn trigger(&mut self, actor: u32, active: bool) -> bool {
        if active {
            self.held.insert(actor)
        } else {
            self.held.remove(&actor);
            false
        }
    }

    /// Consume one actor's latest checkpoint, or their first for a full reset.
    pub fn rewind(&mut self, actor: u32, all: bool) -> Option<LevelCheckpoint> {
        let history = self.levels.get_mut(&actor)?;
        if all {
            history.drain(..).next()
        } else {
            history.pop()
        }
    }

    /// Whether an actor is currently flying.
    pub fn is_flying(&self, id: u32) -> bool {
        self.flying.contains_key(&id)
    }

    pub(crate) fn encode(&self, out: &mut Writer) {
        out.u32(self.levels.len() as u32);
        for (id, history) in &self.levels {
            out.u32(*id);
            out.u8(u8::try_from(history.len()).expect("Sandbox checkpoint count"));
            for (sheet, career, banked) in history {
                crate::snapshot::encode_sheet(sheet, out);
                out.u8(career.len() as u8);
                for (class, levels) in career {
                    out.u8(*class);
                    out.u8(*levels);
                }
                out.u8(*banked);
            }
        }
        out.u32(self.actors.len() as u32);
        for (id, settings) in &self.actors {
            out.u32(*id);
            out.u8(u8::from(settings.ai));
            out.u8(u8::from(settings.target_player));
        }
        out.u32(self.tools.len() as u32);
        for (seat, tool) in &self.tools {
            out.u8(*seat);
            tool.encode(out);
        }
        out.u32(self.held.len() as u32);
        for id in &self.held {
            out.u32(*id);
        }
        out.u32(self.flying.len() as u32);
        for (id, origin) in &self.flying {
            out.u32(*id);
            for axis in origin {
                out.f32(*axis);
            }
        }
    }

    pub(crate) fn history(input: &mut Reader) -> Result<Vec<LevelCheckpoint>, DecodeError> {
        let mut history = Vec::new();
        for _ in 0..input.u8()? {
            let sheet = crate::snapshot::decode_sheet(input)?;
            let mut career = Vec::new();
            for _ in 0..input.u8()? {
                career.push((input.u8()?, input.u8()?));
            }
            history.push((sheet, career, input.u8()?));
        }
        Ok(history)
    }

    pub(crate) fn decode(input: &mut Reader) -> Result<Self, DecodeError> {
        let mut state = Self::default();
        for _ in 0..input.u32()? {
            state.levels.insert(input.u32()?, Self::history(input)?);
        }
        for _ in 0..input.u32()? {
            state.actors.insert(
                input.u32()?,
                NpcSettings {
                    ai: input.u8()? != 0,
                    target_player: input.u8()? != 0,
                },
            );
        }
        for _ in 0..input.u32()? {
            let seat = input.u8()?;
            let tool = ToolSelection::decode(input)?;
            state.tools.insert(seat, tool);
        }
        for _ in 0..input.u32()? {
            state.held.insert(input.u32()?);
        }
        {
            for _ in 0..input.u32()? {
                state
                    .flying
                    .insert(input.u32()?, [input.f32()?, input.f32()?, input.f32()?]);
            }
        }
        Ok(state)
    }
}

/// Original seat commands for Sandbox tools, captured before combat modes
/// consume their inputs. Rebuilt at the start of every simulation step.
#[derive(bevy_ecs::prelude::Resource, Default)]
pub(crate) struct Commands(pub BTreeMap<crate::Seat, crate::Command>);

/// Place an NPC only where the crosshair ray actually meets a floor.
pub fn crosshair_floor(
    world: &dyn collision::CollisionWorld,
    body: &crate::motion::MotionState,
    book: &rules::RuleBook,
) -> Option<[f32; 3]> {
    use crate::math::{angle_vectors, mad, scale};
    use collision::{Contents, Extents, UNIT};

    let start = scale(crate::combat::mind::crosshair(body), UNIT);
    let (forward, ..) = angle_vectors(body.view);
    let hit = world.trace(
        start,
        mad(start, book.interaction.sandbox.tool_reach, forward),
        &Extents::POINT,
        Contents::SOLID,
    );
    (hit.hit() && !hit.start_solid && hit.plane.normal[2] >= book.movement.ground.walkable_normal_z)
        .then_some(hit.end)
}

/// Validate a whole body at a picked floor point (metres). Return the
/// standing origin in motion units, keeping the horizontal aim unchanged.
/// Each occupied origin is in motion units with its radius in metres.
pub fn standing_position(
    world: &dyn collision::CollisionWorld,
    floor: [f32; 3],
    personal_space: f32,
    stood: &[([f32; 3], f32)],
    book: &rules::RuleBook,
) -> Option<[f32; 3]> {
    use crate::math::scale;
    let mut origin = scale(floor, 1.0 / collision::UNIT);
    origin[2] += collision::CONTACT_GAP / collision::UNIT - crate::motion::SOLE_Z;
    let shape = collision::Shape::Upright(collision::player::body_extents(
        book,
        crate::motion::STAND_HEIGHT,
    ));
    let fit = if world.fits(
        scale(origin, collision::UNIT),
        &shape,
        collision::Contents::PLAYER_SOLID,
    ) {
        Some(origin)
    } else {
        let point = scale(origin, collision::UNIT);
        // A point ray can hit a sloping floor below the outer edge
        // of a standing body. Settle the whole body at the same XY,
        // from no more than one normal step above that hit.
        let mut raised = point;
        raised[2] += book.movement.body.step_height * collision::UNIT;
        if !world.fits(raised, &shape, collision::Contents::PLAYER_SOLID) {
            return None;
        }
        let hit = world.sweep(raised, point, &shape, collision::Contents::PLAYER_SOLID);
        (!hit.start_solid
            && hit.hit()
            && hit.plane.normal[2] >= book.movement.ground.walkable_normal_z
            && world.fits(hit.end, &shape, collision::Contents::PLAYER_SOLID))
        .then(|| scale(hit.end, 1.0 / collision::UNIT))
    };
    let space = crate::world::strikes::humanoid_space_with_rules(personal_space, book);
    fit.filter(|origin| {
        stood.iter().all(|(other, theirs)| {
            let delta = crate::math::sub(*origin, *other);
            delta[2].abs() >= crate::motion::STAND_HEIGHT - crate::motion::SOLE_Z
                || crate::math::flat_length(delta) * collision::UNIT >= space + theirs
        })
    })
}
