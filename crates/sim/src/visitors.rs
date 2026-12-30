//! Those in a cell who came from another cell.
//!
//! A snapshot only names the template of an object ([`crate::Instances`]). The
//! level of a cell lacks the templates of another module, so whatever keeps or
//! sends a cell needs the facts of its visitors beside its snapshot. [`Visitors`]
//! has them, and has one byte form.

use std::sync::Arc;

use sim_core::SimId;
use sim_world::Bulk;
use sim_world::object::{
    Body, Encounter, EncounterCreature, EncounterPoint, HeldItem, Link, Lock, MapNote, ObjectData,
    ObjectKind, Opens, Senses, StoreTerms, Strike, Toughness, Trap, Ways,
};

use crate::combat::sheet::Sheet;
use crate::module::StrikeWire;
use crate::snapshot::{decode_sheet, encode_sheet};
use crate::wire::{DecodeError, Reader, Versions, Writer};

/// How many visitors one cell has at most, with the free numbers among them.
/// Nobody else comes in until one of them has left.
pub const MAX_VISITORS: usize = 4_096;

/// How many bytes the visitors of one cell take at most in what is read. A
/// creature takes about 1 KiB.
pub const MAX_VISITOR_BYTES: usize = 32 << 20;

/// One object of a cell that came from another cell.
#[derive(Debug, Clone, PartialEq)]
pub struct Visitor {
    /// Its number among the objects of the cell.
    pub number: u32,
    /// Who it is. It is nobody once that one has left. The number is free then,
    /// and the next visitor gets it.
    pub who: Option<SimId>,
    /// `None` when it was made from a template that its first level lacked.
    pub facts: Option<Arc<ObjectData>>,
}

/// The visitors of one cell, and who of the cell is a visitor elsewhere.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Visitors {
    /// In the order of their numbers.
    pub here: Vec<Visitor>,
    /// The objects of this cell's module that left it, with their numbers, in the
    /// order of their ids. Each gets its number again when it comes back.
    pub away: Vec<(SimId, u32)>,
}

impl Visitors {
    pub fn is_empty(&self) -> bool {
        self.here.is_empty() && self.away.is_empty()
    }

    /// Whether all who are in the cell according to `other` are among these, with
    /// the same numbers and facts.
    pub(crate) fn have_all_of(&self, other: &Visitors) -> bool {
        other.here.iter().all(|visitor| {
            let found = (self.here).binary_search_by_key(&visitor.number, |own| own.number);
            found.is_ok_and(|at| self.here[at] == *visitor)
        })
    }

    /// The visitors with all of their facts. There are no bytes when nobody
    /// came or left.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Writer::default();
        if !self.is_empty() {
            self.write(&mut out);
        }
        out.0
    }

    /// Reads what [`Self::encode`] of this build wrote.
    pub fn decode(bytes: &[u8]) -> Result<Self, DecodeError> {
        Self::decode_as(bytes, Versions::THIS_BUILD)
    }

    /// [`Self::decode`] for the bytes of a build with other formats.
    pub(crate) fn decode_as(bytes: &[u8], versions: Versions) -> Result<Self, DecodeError> {
        let mut input = Reader::new("Visitors", bytes).with_versions(versions);
        input.within("the size in bytes", bytes.len(), 0..=MAX_VISITOR_BYTES, 0)?;
        if bytes.is_empty() {
            return Ok(Self::default());
        }
        let visitors = Self::read(&mut input)?;
        let count = visitors.here.len();
        input.within("the number of visitors", count, 0..=MAX_VISITORS, 0)?;
        let ordered = visitors.here.is_sorted_by(|a, b| a.number < b.number)
            && visitors.away.is_sorted_by(|a, b| a.0 < b.0);
        if visitors.is_empty() || !ordered {
            return Err(input.invalid("order of the visitors", 0));
        }
        input.finish()?;
        Ok(visitors)
    }
}

/// A value with one byte form. When a type gets another field, the snapshot
/// format gets a bump and its `read` asks `Reader::since`.
trait Bytes: Sized {
    fn write(&self, out: &mut Writer);
    fn read(input: &mut Reader) -> Result<Self, DecodeError>;
}

/// The byte forms of types that a `Writer` and a `Reader` know.
macro_rules! known {
    ($($type:ty: $write:expr, $read:expr;)+) => {$(
        impl Bytes for $type {
            fn write(&self, out: &mut Writer) {
                $write(out, self)
            }

            fn read(input: &mut Reader) -> Result<Self, DecodeError> {
                $read(input)
            }
        }
    )+};
}

known! {
    u8: |out: &mut Writer, value: &u8| out.u8(*value), |input: &mut Reader| input.u8();
    i8: |out: &mut Writer, value: &i8| out.i8(*value), |input: &mut Reader| input.i8();
    u16: |out: &mut Writer, value: &u16| out.u16(*value), |input: &mut Reader| input.u16();
    u32: |out: &mut Writer, value: &u32| out.u32(*value), |input: &mut Reader| input.u32();
    i32: |out: &mut Writer, value: &i32| out.u32(*value as u32),
        |input: &mut Reader| Ok(input.u32()? as i32);
    f32: |out: &mut Writer, value: &f32| out.f32(*value), |input: &mut Reader| input.f32();
    bool: |out: &mut Writer, value: &bool| out.u8(u8::from(*value)), read_bool;
    String: |out: &mut Writer, value: &String| out.string(value), |input: &mut Reader| input.string();
    SimId: |out: &mut Writer, value: &SimId| out.u32(value.0), |input: &mut Reader| Ok(SimId(input.u32()?));
    Sheet: |out: &mut Writer, value: &Sheet| encode_sheet(value, out), decode_sheet;
    Strike: |out: &mut Writer, value: &Strike| StrikeWire::encode(value, out), <Strike as StrikeWire>::decode;
}

fn read_bool(input: &mut Reader) -> Result<bool, DecodeError> {
    let at = input.at();
    match input.u8()? {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(input.invalid("yes or no", at)),
    }
}

impl<T: Bytes> Bytes for Option<T> {
    fn write(&self, out: &mut Writer) {
        self.is_some().write(out);
        if let Some(value) = self {
            value.write(out);
        }
    }

    fn read(input: &mut Reader) -> Result<Self, DecodeError> {
        read_bool(input)?.then(|| T::read(input)).transpose()
    }
}

impl<T: Bytes> Bytes for Vec<T> {
    fn write(&self, out: &mut Writer) {
        (self.len() as u32).write(out);
        for value in self {
            value.write(out);
        }
    }

    fn read(input: &mut Reader) -> Result<Self, DecodeError> {
        let at = input.at();
        let count = input.u32()? as usize;
        // Every value has at least one byte.
        let count = input.within("the length of a list", count, 0..=input.remaining(), at)?;
        (0..count).map(|_| T::read(input)).collect()
    }
}

impl<T: Bytes + Copy + Default, const N: usize> Bytes for [T; N] {
    fn write(&self, out: &mut Writer) {
        for value in self {
            value.write(out);
        }
    }

    fn read(input: &mut Reader) -> Result<Self, DecodeError> {
        let mut values = [T::default(); N];
        for value in &mut values {
            *value = T::read(input)?;
        }
        Ok(values)
    }
}

impl<A: Bytes, B: Bytes> Bytes for (A, B) {
    fn write(&self, out: &mut Writer) {
        self.0.write(out);
        self.1.write(out);
    }

    fn read(input: &mut Reader) -> Result<Self, DecodeError> {
        Ok((A::read(input)?, B::read(input)?))
    }
}

impl<T: Bytes> Bytes for Box<T> {
    fn write(&self, out: &mut Writer) {
        (**self).write(out);
    }

    fn read(input: &mut Reader) -> Result<Self, DecodeError> {
        T::read(input).map(Box::new)
    }
}

impl<T: Bytes> Bytes for Arc<T> {
    fn write(&self, out: &mut Writer) {
        (**self).write(out);
    }

    fn read(input: &mut Reader) -> Result<Self, DecodeError> {
        T::read(input).map(Arc::new)
    }
}

impl<T: Bytes + Clone> Bytes for Arc<[T]> {
    fn write(&self, out: &mut Writer) {
        self.to_vec().write(out);
    }

    fn read(input: &mut Reader) -> Result<Self, DecodeError> {
        Vec::read(input).map(Arc::from)
    }
}

/// The byte form of a struct is its fields in this order. A field that is
/// missing here does not compile.
macro_rules! fields {
    ($($type:ident { $($field:ident)+ })+) => {$(
        impl Bytes for $type {
            fn write(&self, out: &mut Writer) {
                let $type { $($field),+ } = self;
                $($field.write(out);)+
            }

            fn read(input: &mut Reader) -> Result<Self, DecodeError> {
                Ok($type { $($field: Bytes::read(input)?),+ })
            }
        }
    )+};
}

/// The byte form of an enum without values is the number of its variant. A
/// variant that is missing here does not compile.
macro_rules! variants {
    ($($type:ident { $($variant:ident)+ })+) => {$(
        impl Bytes for $type {
            fn write(&self, out: &mut Writer) {
                match self {
                    $($type::$variant)|+ => out.u8(*self as u8),
                }
            }

            fn read(input: &mut Reader) -> Result<Self, DecodeError> {
                let at = input.at();
                let number = input.u8()?;
                let mut all = [$($type::$variant),+].into_iter();
                let found = all.find(|variant| *variant as u8 == number);
                found.ok_or(input.invalid(stringify!($type), at))
            }
        }
    )+};
}

variants! {
    ObjectKind { Creature Door Placeable Trigger Waypoint Sound Encounter Store }
    Opens { Yes Locked Never }
    Ways { One FirstToFront FirstToBack }
}

fields! {
    Visitors { here away }
    Visitor { number who facts }
    ObjectData {
        kind tag cased_tag placed_tag template position yaw link geometry use_points transitions
        drawn opens state ways open_ms scripts conversation sheet senses classes gender subrace
        personal_space strike challenge multiplier_set name inventory container useable store lock
        hit_points toughness faction body trap map_note interruptable not_reorienting
        will_not_render portrait pitch_variation encounter spared_locks
    }
    Link { module tag destination }
    Bulk { min max }
    Senses { sight hearing }
    HeldItem { template stack slot droppable infinite }
    StoreTerms { markup markdown sells buys }
    Lock { lockable open_dc close_dc key key_required auto_remove_key rated }
    Toughness { hardness plot min_one_hp not_blastable hostile }
    Body {
        appearance size movement walk_mps run_mps head_arc_h bag destroy_ms fade_ms bulk
    }
    Trap {
        row detectable disarmable flagged one_shot detect_dc disarm_dc key auto_remove_key
    }
    MapNote { text enabled }
    Encounter {
        active reset reset_time_s respawns spawn_option max_creatures rec_creatures player_only
        difficulty creatures points
    }
    EncounterCreature { template cr single guaranteed }
    EncounterPoint { at orientation }
}
