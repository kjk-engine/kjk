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
use crate::combat::idle::{Acting, ActingWire as _};
use crate::wire::{DecodeError, Reader, Writer, read_fixed, write_fixed};

pub use sim_world::combat::gesture::{Gesture, lying, posture};

pub(crate) trait GestureWire {
    fn encode(&self, out: &mut Writer);
    fn decode(input: &mut Reader) -> Result<Gesture, DecodeError>;
    fn encode_on(gesture: Option<&Gesture>, out: &mut Writer);
    fn decode_on(input: &mut Reader) -> Result<Option<Gesture>, DecodeError>;
}

impl GestureWire for Gesture {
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
    fn encode_on(gesture: Option<&Gesture>, out: &mut Writer) {
        write_fixed(out, gesture, &Gesture::BLANK, Gesture::encode);
    }

    fn decode_on(input: &mut Reader) -> Result<Option<Gesture>, DecodeError> {
        read_fixed(input, &Gesture::BLANK, Gesture::decode, "gesture flag")
    }
}

pub(crate) trait FighterGestureExt {
    fn gesture(&mut self, play: (u16, u32), talk: u32, now: u64);
    fn end_gesture(&mut self, over: bool);
}

impl FighterGestureExt for Fighter {
    /// Conversation `talk`'s line has the body play `animation` for `ms`
    /// (`u32::MAX`: a loop, until a line ends it) from `now`. A loop the body
    /// already plays goes on unbroken, whether a script or an earlier line
    /// began it. Anything else begins anew over what the body played,
    /// which `Gesture` keeps.
    fn gesture(&mut self, (animation, ms): (u16, u32), talk: u32, now: u64) {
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
    fn end_gesture(&mut self, over: bool) {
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
