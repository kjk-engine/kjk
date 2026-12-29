//! What the editor plays for its user to hear before they play the level:
//! the area's music and ambient sound, and a sound object's sounds. One
//! thing plays at a time. Each file plays to its end as a bed of the game's
//! mixer (`kjk_game::sound::Beds`), at the level the game plays it at
//! (`kjk_game::ambience::preview`). A sound object placed in the level is
//! heard with the echo of the room it stands in, as in play, unless that is
//! turned off (`Listening::dry`). With a listener in the level (`hearing`) it
//! is heard as it comes to them, from its side, in the room they are in.

use std::time::{Duration, Instant};

use bevy::prelude::*;
use kjk_game::ambience::{Hear, Preview};
use kjk_game::scene::{PrimaryScene, room_at_z};
use kjk_game::sound::{Beds, HeldRoom, Sounding};

use crate::state::EditorState;

/// What the editor plays now, if anything.
#[derive(Default)]
pub(crate) struct Listening {
    playing: Option<Playing>,
    /// Counts the files begun, so each one's bed has a name of its own and
    /// a file heard again begins anew.
    begun: u64,
    /// Sound objects are heard without their room's echo.
    pub(crate) dry: bool,
}

struct Playing {
    /// What the user asked to hear, as the panels name it (`Listening::is`).
    what: String,
    /// How the editor names it to the user.
    shown: String,
    preview: Preview,
    /// Which of the level's sound objects it is, and where it stands.
    stands: Option<(usize, [f32; 3])>,
    /// The file playing, or the one to play after the pause.
    at: usize,
    /// Its bed's name.
    name: String,
    /// The mixer has played it.
    heard: bool,
    /// The pause before the next file ends then.
    waits_until: Option<Instant>,
}

impl Listening {
    /// Whether `what` is playing.
    pub(crate) fn is(&self, what: &str) -> bool {
        self.playing
            .as_ref()
            .is_some_and(|playing| playing.what == what)
    }

    /// What is playing, as the panels name it.
    pub(crate) fn what(&self) -> Option<&str> {
        self.playing.as_ref().map(|playing| playing.what.as_str())
    }

    /// What is playing, as the editor names it to the user.
    pub(crate) fn shown(&self) -> Option<&str> {
        self.playing.as_ref().map(|playing| playing.shown.as_str())
    }

    pub(crate) fn stop(&mut self) {
        self.playing = None;
    }

    /// Plays `heard` in place of anything playing, read from `resolver`, as
    /// it sounds in the room where it `stands`.
    /// Returns the files that do not read, or why nothing plays (a phrase
    /// that follows the name of what was asked for).
    pub(crate) fn play(
        &mut self,
        (what, shown): (String, &str),
        (heard, stands): (&Hear, Option<(usize, [f32; 3])>),
        resolver: &vfs::resolver::Resolver,
    ) -> Result<Vec<String>, String> {
        self.playing = None;
        let preview = kjk_game::ambience::preview(resolver, heard);
        if preview.files.is_empty() {
            return Err(match preview.not_read.is_empty() {
                true => "has no audio clips".to_string(),
                false => format!("unreadable audio files: {}", preview.not_read.join(", ")),
            });
        }
        let not_read = preview.not_read.clone();
        self.begun += 1;
        self.playing = Some(Playing {
            what,
            shown: shown.to_string(),
            preview,
            stands,
            at: 0,
            name: format!("editor preview {}", self.begun),
            heard: false,
            waits_until: None,
        });
        Ok(not_read)
    }

    /// The seconds left before the next file, while the preview waits
    /// between two.
    pub(crate) fn waits(&self) -> Option<u64> {
        let until = self.playing.as_ref()?.waits_until?;
        Some(until.saturating_duration_since(Instant::now()).as_secs() + 1)
    }

    /// The file playing now, if one is.
    pub(crate) fn file(&self) -> Option<&str> {
        let playing = self.playing.as_ref()?;
        if playing.waits_until.is_some() {
            return None;
        }
        Some(playing.preview.files.get(playing.at)?.0.as_str())
    }
}

/// Keeps the file playing held in the mixer. When it has played to its
/// end, the next one starts after the pause, and after the last the
/// preview starts again or stops.
pub(crate) fn hold(
    mut state: ResMut<EditorState>,
    primary: PrimaryScene,
    beds: Option<ResMut<Beds>>,
    sounding: Option<Res<Sounding>>,
    room: Option<ResMut<HeldRoom>>,
) {
    let (Some(mut beds), Some(sounding), Some(mut room)) = (beds, sounding, room) else {
        return;
    };
    let object = state.listening.playing.as_ref().and_then(|p| p.stands);
    let (way, from) = crate::hearing::way_from(&state, object.map(|(index, _)| index));
    let ear = state.hearing.ear;
    let here = state.hearing.here;
    let listening = &mut state.listening;
    // The room it is heard in. Without one the last echo rings out.
    let stands = (object.map(|(_, stands)| stands))
        .filter(|_| !listening.dry)
        .and_then(|stands| ear.or(Some(stands)))
        .or(ear.filter(|_| here))
        .zip(primary.get())
        .and_then(|(at, scene)| {
            let stands = room_at_z(&scene.rooms, Vec3::from_array(at))?;
            scene.acoustics.get(stands).copied()
        });
    room.set_if_neq(HeldRoom(Some(stands.unwrap_or(kjk_game::sound::room::DRY))));
    let Some(playing) = &mut listening.playing else {
        return;
    };
    let now = Instant::now();
    if let Some(until) = playing.waits_until {
        if now < until {
            return;
        }
        playing.waits_until = None;
        listening.begun += 1;
        playing.name = format!("editor preview {}", listening.begun);
        playing.heard = false;
    }
    let sounds = sounding.0.contains(&playing.name);
    if sounds {
        playing.heard = true;
    } else if playing.heard {
        // Played to its end: the next file, after the pause.
        let next = playing.at + 1;
        if next < playing.preview.files.len() {
            playing.at = next;
        } else if playing.preview.again {
            playing.at = 0;
        } else {
            listening.playing = None;
            return;
        }
        playing.waits_until =
            Some(now + Duration::from_millis(u64::from(playing.preview.pause_ms)));
        return;
    }
    let (_, stream) = &playing.preview.files[playing.at];
    let mut bed = playing.preview.bed;
    // Music comes from nowhere, and stays as it is.
    if bed.way.is_some() {
        bed.way = Some(way);
        bed.at = from;
    }
    beds.0.push((playing.name.clone(), stream.clone(), bed));
}
