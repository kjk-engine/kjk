//! A conversation line's gestures on a body (`AnimList`,
//! `script::Change::Gesture`), and what the body goes back to when one
//! ends.
//!
//! A body has one animation slot (`Fighter::acting`), which a script's
//! animation and a line's gesture both play in. A gesture takes the slot
//! over, and `Fighter::gesture` keeps what it went over: the loop a script
//! left the body in (`ActionPlayAnimation` with a duration of −1, such as
//! Atton sitting at the Ebon Hawk's helm or lying in a force cage), and a
//! lying or sitting gesture of the same conversation (`posture`). When the
//! gesture ends, the body plays that again.
//!
//! A gesture ends in three ways. A line that does not play it ends it,
//! unless it is a lying or sitting loop, which lasts through such lines. A
//! gesture played once ends when it has played out. Every gesture of a
//! conversation ends with the conversation, and the body then goes back to
//! the script's loop. Anything else that plays on the body (a script's
//! animation, a walk, a blow, a death) takes the slot, and the gesture and
//! what it went over are forgotten (`Gesture::shows`).

use crate::combat::Fighter;
use crate::combat::idle::{Acting, LOOPED_ROWS};
use crate::wire::{DecodeError, Reader, Writer, read_fixed, write_fixed};

/// The `ANIMATION_…` constants of the loops a body lies in: `LOOPING_SLEEP`,
/// `_PRONE`, `_DEAD` and `_DEAD3`.
const LYING: [u16; 4] = [22, 23, 26, 30];
/// The `animations.2da` rows of the same loops (`sleep`, `prone`, `dead`,
/// `dead3`) and of TSL's `talkprone`, which TSL's scripts and dialog rows
/// play by number (`LOOPED_ROWS` and the row).
const LYING_ROWS: [u16; 5] = [76, 79, 81, 375, 568];
/// The constants of the loops a body sits in: `LOOPING_SIT_AND_MEDITATE` and
/// the five chair sits, `SIT_CHAIR` to `SIT_CHAIR_COMP2`.
const SITTING: [u16; 6] = [35, 36, 37, 38, 39, 40];
/// Their rows: `meditatesit` and the chair loops `animloop01` to `animloop05`.
const SITTING_ROWS: [u16; 6] = [457, 316, 317, 318, 319, 320];

/// Whether `animation` is one of `constants`, or a looping row of `rows`.
fn one_of(animation: u16, constants: &[u16], rows: &[u16]) -> bool {
    constants.contains(&animation)
        || animation
            .checked_sub(LOOPED_ROWS)
            .is_some_and(|row| rows.contains(&row))
}

/// Whether `animation` is a loop a body lies down in.
pub fn lying(animation: u16) -> bool {
    one_of(animation, &LYING, &LYING_ROWS)
}

/// Whether `animation` is a loop a body lies or sits in. A conversation's
/// gesture of such a loop lasts through the lines that leave the body out.
pub fn posture(animation: u16) -> bool {
    lying(animation) || one_of(animation, &SITTING, &SITTING_ROWS)
}

/// A conversation line's gesture that its body plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gesture {
    /// The conversation whose line played it
    /// (`script::dialogue::Conversation::id`).
    pub talk: u32,
    /// The gesture as it began, the body's `Fighter::acting` while it
    /// plays: its animation, and since when (sim ms).
    pub animation: u16,
    pub since: u64,
    /// The lying or sitting gesture of the same conversation that it went
    /// over, which the body plays again while the conversation goes on.
    pub held: Option<Acting>,
    /// The loop a script left the body in, under them both, which the body
    /// plays again when the conversation ends.
    pub beneath: Option<Acting>,
}

impl Gesture {
    const BLANK: Gesture = Gesture {
        talk: 0,
        animation: 0,
        since: 0,
        held: None,
        beneath: None,
    };

    /// Whether `acting` is this gesture still in the body's slot: nothing
    /// else has played on the body since it began.
    pub fn shows(&self, acting: Option<Acting>) -> bool {
        acting
            .is_some_and(|acting| acting.animation == self.animation && acting.since == self.since)
    }

    fn encode(&self, out: &mut Writer) {
        out.u32(self.talk);
        out.u16(self.animation);
        out.u64(self.since);
        for acting in [&self.held, &self.beneath] {
            write_fixed(out, acting.as_ref(), &Acting::default(), Acting::encode);
        }
    }

    fn decode(input: &mut Reader) -> Result<Gesture, DecodeError> {
        let acting =
            |input: &mut Reader, what| read_fixed(input, &Acting::default(), Acting::decode, what);
        Ok(Gesture {
            talk: input.u32()?,
            animation: input.u16()?,
            since: input.u64()?,
            held: acting(input, "held gesture flag")?,
            beneath: acting(input, "loop beneath flag")?,
        })
    }

    /// A fighter's gesture, at one width whether it has one or not.
    pub(crate) fn encode_on(gesture: Option<&Gesture>, out: &mut Writer) {
        write_fixed(out, gesture, &Gesture::BLANK, Gesture::encode);
    }

    pub(crate) fn decode_on(input: &mut Reader) -> Result<Option<Gesture>, DecodeError> {
        read_fixed(input, &Gesture::BLANK, Gesture::decode, "gesture flag")
    }
}

impl Fighter {
    /// Conversation `talk`'s line has the body play `animation` for `ms`
    /// (`u32::MAX`: a loop, until a line ends it) from `now`. A loop the body
    /// already plays goes on unbroken, whether a script or an earlier line
    /// began it. Anything else begins anew over what the body played,
    /// which `Gesture` keeps.
    pub(crate) fn gesture(&mut self, (animation, ms): (u16, u32), talk: u32, now: u64) {
        let looping = |acting: &Acting| acting.ms == u32::MAX;
        let marked = self.gesture.filter(|gesture| gesture.shows(self.acting));
        let playing = self.acting.filter(|acting| acting.playing(now));
        if ms == u32::MAX
            && let Some(going) = playing.filter(|going| going.animation == animation)
        {
            self.acting = Some(Acting { ms, ..going });
            self.gesture = Some(match marked {
                Some(gesture) => Gesture { talk, ..gesture },
                None => Gesture {
                    talk,
                    animation,
                    since: going.since,
                    held: None,
                    beneath: Some(going).filter(looping),
                },
            });
            return;
        }
        let (held, beneath) = match marked {
            Some(over) => {
                match playing.filter(|acting| looping(acting) && posture(acting.animation)) {
                    Some(posture) => (Some(posture), over.beneath),
                    None => (over.held, over.beneath),
                }
            }
            None => (None, playing.filter(looping)),
        };
        self.acting = Some(Acting {
            animation,
            since: now,
            ms,
            origin: crate::combat::idle::ActingOrigin::Script,
        });
        self.gesture = Some(Gesture {
            talk,
            animation,
            since: now,
            held,
            beneath,
        });
    }

    /// The body's gesture ends, with its conversation when `over`. While the
    /// conversation goes on, the body plays the lying or sitting gesture it
    /// went over again. Otherwise it plays the script's loop beneath again.
    /// With neither, a loop stops, and a gesture played once is left to
    /// play out. A gesture that no longer shows is only forgotten.
    pub(crate) fn end_gesture(&mut self, over: bool) {
        let Some(gesture) = self
            .gesture
            .take()
            .filter(|gesture| gesture.shows(self.acting))
        else {
            return;
        };
        if !over && let Some(held) = gesture.held {
            self.acting = Some(held);
            self.gesture = Some(Gesture {
                animation: held.animation,
                since: held.since,
                held: None,
                ..gesture
            });
            return;
        }
        match gesture.beneath {
            Some(beneath) => self.acting = Some(beneath),
            None if self.acting.is_some_and(|acting| acting.ms == u32::MAX) => self.acting = None,
            None => {}
        }
    }
}
