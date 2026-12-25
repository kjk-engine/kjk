//! Controls that something sets on a face for a while, and the expressions
//! made of them.

/// How a control comes and goes (seconds).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fade {
    /// How long it takes to reach its strength.
    pub rise: f32,
    /// How long it stays there. `f32::INFINITY` keeps it until it is set
    /// again or cleared.
    pub hold: f32,
    /// How long it takes to fade out.
    pub fall: f32,
}

impl Default for Fade {
    /// Rises in 0.25 seconds, stays, and fades out in 0.35 seconds.
    fn default() -> Self {
        Fade {
            rise: 0.25,
            hold: f32::INFINITY,
            fall: 0.35,
        }
    }
}

impl Fade {
    /// The usual fades with `seconds` at full strength between them.
    pub fn held(seconds: f32) -> Self {
        Fade {
            hold: seconds.max(0.0),
            ..Fade::default()
        }
    }
}

/// When one control moves while an expression comes and goes, as shares of
/// the expression's rise and of its fall.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Beat {
    pub rise: (f32, f32),
    pub fall: (f32, f32),
    /// How much further than its strength it goes at the end of the rise, as a
    /// share of that strength. It then settles in `SETTLES_S`.
    pub swell: f32,
    /// How much of its fall is a slow end, from 0 to 1. At 1 it loses 80% of
    /// its strength in the first half.
    pub tail: f32,
}

/// The seconds in which a control settles after it went too far.
const SETTLES_S: f32 = 0.5;

impl Beat {
    /// Moves from the first moment to the last.
    pub const WHOLE: Beat = Beat {
        rise: (0.0, 1.0),
        fall: (0.0, 1.0),
        swell: 0.0,
        tail: 0.0,
    };
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// One control's strength over time. It always moves on from the strength it
/// has, so setting it again never makes the face jump.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Cue {
    from: f32,
    to: f32,
    age: f32,
    /// How long it keeps the strength it had before it moves.
    wait: f32,
    rise: f32,
    hold: f32,
    fall: f32,
    swell: f32,
    tail: f32,
}

impl Cue {
    /// Moves to strength `to` (0 to 1) as `fade` says.
    pub fn set(&mut self, to: f32, fade: Fade) {
        self.play(to, fade, Beat::WHOLE);
    }

    /// Moves to strength `to` (0 to 1) in its own `beat` of `fade`.
    pub fn play(&mut self, to: f32, fade: Fade, beat: Beat) {
        let plain = |seconds: f32| if seconds > 0.0 { seconds } else { 0.0 };
        let (rise, hold, fall) = (plain(fade.rise), plain(fade.hold), plain(fade.fall));
        *self = Cue {
            from: self.level(),
            to: if to.is_finite() {
                to.clamp(0.0, 1.0)
            } else {
                0.0
            },
            age: 0.0,
            wait: beat.rise.0 * rise,
            rise: (beat.rise.1 - beat.rise.0) * rise,
            hold: hold + (1.0 - beat.rise.1) * rise + beat.fall.0 * fall,
            fall: (beat.fall.1 - beat.fall.0) * fall,
            swell: beat.swell,
            tail: beat.tail,
        };
    }

    /// How much of its strength is gone after `share` of its fall.
    fn gone(&self, share: f32) -> f32 {
        let share = share.clamp(0.0, 1.0);
        smooth(1.0 - (1.0 - share).powf(1.0 + 0.8 * self.tail))
    }

    /// Fades out in `seconds`.
    pub fn release(&mut self, seconds: f32) {
        self.let_go(seconds, Beat::WHOLE);
    }

    /// Fades out in its own `beat` of a fall that takes `seconds`.
    pub fn let_go(&mut self, seconds: f32, beat: Beat) {
        if self.active() {
            let fade = Fade {
                rise: seconds,
                hold: 0.0,
                fall: 0.0,
            };
            let beat = Beat {
                rise: beat.fall,
                ..beat
            };
            self.play(0.0, fade, beat);
        }
    }

    /// Whether it has or will have any strength.
    pub fn active(&self) -> bool {
        (self.from != 0.0 || self.to != 0.0)
            && self.age <= self.wait + self.rise + self.hold + self.fall
    }

    pub fn advance(&mut self, seconds: f32) {
        if self.active() {
            self.age += seconds.max(0.0);
        } else {
            *self = Cue::default();
        }
    }

    /// Its strength now.
    pub fn level(&self) -> f32 {
        if !self.active() {
            return 0.0;
        }
        let age = self.age - self.wait;
        if age < 0.0 {
            return self.from;
        }
        if age < self.rise {
            let share = age / self.rise;
            if self.to == 0.0 {
                return self.from * (1.0 - self.gone(share));
            }
            let over = self.to * self.swell * smooth(2.0 * share - 1.0);
            return self.from + (self.to - self.from) * smooth(share) + over;
        }
        let settled = smooth((age - self.rise) / SETTLES_S);
        let to = self.to * (1.0 + self.swell * (1.0 - settled));
        let falling = age - self.rise - self.hold;
        if falling <= 0.0 {
            return to;
        }
        if self.fall <= 0.0 {
            return 0.0;
        }
        to * (1.0 - self.gone(falling / self.fall))
    }
}

const fn beat(from: f32, to: f32, fall_from: f32, fall_to: f32) -> Beat {
    Beat {
        rise: (from, to),
        fall: (fall_from, fall_to),
        swell: 0.0,
        tail: 1.0,
    }
}

/// An expression made of controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Emotion {
    /// A warm smile with closed lips.
    Smile,
    /// A small smile of the mouth alone, which leaves the eyes out.
    Polite,
    /// A smile held back by pressed lips, with the eyes cast down.
    Shy,
    /// A smile of one side of the mouth.
    Smirk,
    /// An open smile that shows the upper teeth.
    Happy,
    /// The widest smile, with narrow eyes.
    Grin,
    Laughing,
    Sad,
    Angry,
    Afraid,
    Surprised,
    Disgusted,
    Contempt,
    Pain,
}

impl Emotion {
    pub const ALL: [Emotion; 14] = [
        Emotion::Smile,
        Emotion::Polite,
        Emotion::Shy,
        Emotion::Smirk,
        Emotion::Happy,
        Emotion::Grin,
        Emotion::Laughing,
        Emotion::Sad,
        Emotion::Angry,
        Emotion::Afraid,
        Emotion::Surprised,
        Emotion::Disgusted,
        Emotion::Contempt,
        Emotion::Pain,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Emotion::Smile => "smile",
            Emotion::Polite => "polite",
            Emotion::Shy => "shy",
            Emotion::Smirk => "smirk",
            Emotion::Happy => "happy",
            Emotion::Grin => "grin",
            Emotion::Laughing => "laughing",
            Emotion::Sad => "sad",
            Emotion::Angry => "angry",
            Emotion::Afraid => "afraid",
            Emotion::Surprised => "surprised",
            Emotion::Disgusted => "disgusted",
            Emotion::Contempt => "contempt",
            Emotion::Pain => "pain",
        }
    }

    /// The expression called `name`, whatever its case. The nouns `fear`,
    /// `surprise`, `disgust`, `anger` and `laugh` are understood too.
    pub fn named(name: &str) -> Option<Emotion> {
        let name = name.to_ascii_lowercase();
        let name = match name.as_str() {
            "fear" => "afraid",
            "surprise" => "surprised",
            "disgust" => "disgusted",
            "anger" => "angry",
            "laugh" => "laughing",
            other => other,
        };
        Emotion::ALL
            .into_iter()
            .find(|emotion| emotion.name() == name)
    }

    /// The controls it is made of and the strength of each. A name without
    /// its side (`cheek_raiser`) stands for the left and the right one.
    pub fn controls(self) -> &'static [(&'static str, f32)] {
        match self {
            // All of them are fitted to films of at least six people for each
            // expression (docs/FACE.md). What counts is how the parts of
            // their faces moved away from their calm faces.
            // The pull of the lip corners is a movement of the whole face. It
            // lifts the cheeks, widens the nostrils, lowers the chin and
            // narrows the eyes. Brows that stay low make a smile stern, and
            // upper lids that come down hide the light in the eyes, so both
            // rise a little.
            Emotion::Smile => &[
                ("lip_corner_puller", 0.69),
                ("dimpler", 0.09),
                ("cheek_raiser", 0.25),
                ("inner_brow_raiser", 0.11),
                ("outer_brow_raiser", 0.23),
                ("chin_raiser_b", 0.18),
            ],
            Emotion::Polite => &[
                ("lip_corner_puller", 0.37),
                ("dimpler", 0.45),
                ("inner_brow_raiser", 0.06),
                ("outer_brow_raiser", 0.05),
                ("chin_raiser_b", 0.3),
            ],
            Emotion::Shy => &[
                ("lip_corner_puller", 0.75),
                ("dimpler", 0.15),
                ("cheek_raiser", 0.38),
                ("lid_tightener", 0.06),
                ("eyes_look_down", 0.5),
                ("nose_wrinkler", 0.12),
                ("lip_pressor", 0.36),
                ("upper_lip_raiser", 0.32),
                ("lips_toward", 0.16),
                ("chin_raiser_b", 0.12),
            ],
            Emotion::Smirk => &[
                ("lip_corner_puller_l", 0.68),
                ("lip_corner_puller_r", 0.2),
                ("dimpler_l", 0.32),
                ("dimpler_r", 0.15),
                ("cheek_raiser_l", 0.16),
                ("lid_tightener_l", 0.12),
                ("outer_brow_raiser_l", 0.41),
                ("outer_brow_raiser_r", 0.04),
            ],
            // The lower lip follows the edge of the upper teeth, so neither the
            // lower teeth nor a dark gap shows. The upper lip stops at the
            // gums.
            Emotion::Happy => &[
                ("lip_corner_puller", 0.95),
                ("dimpler", 0.28),
                ("lip_stretcher", 0.5),
                ("lower_lip_depressor", 0.61),
                ("upper_lip_raiser", 0.22),
                ("cheek_raiser", 0.52),
                ("upper_lid_raiser", 0.08),
                ("inner_brow_raiser", 0.11),
                ("outer_brow_raiser", 0.1),
            ],
            Emotion::Grin => &[
                ("lip_corner_puller", 0.96),
                ("dimpler", 0.28),
                ("lip_stretcher", 0.4),
                ("lower_lip_depressor", 0.45),
                ("jaw_drop", 0.05),
                ("upper_lip_raiser", 0.11),
                ("cheek_raiser", 0.78),
                ("lid_tightener", 0.2),
                ("upper_lid_raiser", 0.16),
                ("inner_brow_raiser", 0.04),
            ],
            Emotion::Laughing => &[
                ("lip_corner_puller", 0.74),
                ("dimpler", 0.32),
                ("lip_stretcher", 0.18),
                ("lower_lip_depressor", 0.38),
                ("upper_lip_raiser", 0.08),
                ("jaw_drop", 0.2),
                ("cheek_raiser", 0.76),
                ("lid_tightener", 0.07),
                ("inner_brow_raiser", 0.24),
                ("outer_brow_raiser", 0.32),
                ("nose_wrinkler", 0.12),
            ],
            Emotion::Sad => &[
                ("lip_corner_depressor", 0.48),
                ("lip_pressor", 0.24),
                ("lip_stretcher", 0.1),
                ("cheek_raiser", 0.06),
                ("lid_tightener", 0.2),
                ("eyes_closed", 0.1),
                ("eyes_look_down", 0.3),
                ("inner_brow_raiser", 1.0),
                ("brow_lowerer", 0.28),
                ("chin_raiser_b", 0.28),
            ],
            Emotion::Angry => &[
                ("lip_corner_depressor", 0.25),
                ("cheek_raiser", 0.04),
                ("lid_tightener", 0.38),
                ("upper_lid_raiser", 0.11),
                ("brow_lowerer", 0.7),
                ("nose_wrinkler", 0.18),
                ("lip_pressor", 0.5),
                ("lip_tightener", 0.2),
                ("lip_pucker", 0.08),
                ("chin_raiser_b", 0.2),
            ],
            Emotion::Afraid => &[
                ("lip_stretcher", 0.35),
                ("lower_lip_depressor", 0.28),
                ("upper_lip_raiser", 0.2),
                ("jaw_drop", 0.26),
                ("lid_tightener", 0.07),
                ("upper_lid_raiser", 0.9),
                ("inner_brow_raiser", 1.0),
                ("outer_brow_raiser", 0.85),
                ("brow_lowerer", 0.25),
            ],
            Emotion::Surprised => &[
                ("jaw_drop", 0.55),
                ("upper_lid_raiser", 0.9),
                ("inner_brow_raiser", 0.9),
                ("outer_brow_raiser", 0.95),
            ],
            Emotion::Disgusted => &[
                ("lip_stretcher", 0.22),
                ("upper_lip_raiser", 0.33),
                ("cheek_raiser", 0.27),
                ("eyes_closed", 0.33),
                ("brow_lowerer", 0.47),
                ("nose_wrinkler", 0.49),
                ("chin_raiser_b", 0.12),
            ],
            Emotion::Contempt => &[
                ("lip_corner_puller_l", 0.33),
                ("dimpler_l", 0.45),
                ("dimpler_r", 0.15),
                ("upper_lip_raiser_l", 0.25),
                ("brow_lowerer_r", 0.3),
                ("nose_wrinkler_l", 0.25),
                ("lip_pressor_r", 0.3),
                ("chin_raiser_b", 0.35),
            ],
            Emotion::Pain => &[
                ("lip_corner_puller", 0.27),
                ("lip_stretcher", 0.24),
                ("lower_lip_depressor", 0.36),
                ("upper_lip_raiser", 0.31),
                ("cheek_raiser", 0.73),
                ("eyes_closed", 0.7),
                ("brow_lowerer", 0.59),
                ("nose_wrinkler", 0.36),
                ("chin_raiser_t", 0.04),
            ],
        }
    }

    /// How the head goes with it (degrees: turned aside, up, and tilted).
    /// The first and the last go to the side that the character likes.
    pub fn head(self) -> [f32; 3] {
        match self {
            Emotion::Smile => [0.0, 0.8, 2.2],
            Emotion::Polite => [0.0, -2.0, 0.5],
            Emotion::Shy => [5.0, -6.0, 4.0],
            Emotion::Smirk => [3.0, 1.0, 3.0],
            Emotion::Happy => [0.0, 1.2, 2.8],
            Emotion::Grin => [0.0, 1.5, 2.4],
            Emotion::Laughing => [2.0, 5.0, 3.0],
            Emotion::Sad => [-3.0, -6.0, 3.0],
            Emotion::Angry => [0.0, -4.0, 0.0],
            Emotion::Afraid => [4.0, 2.0, 2.0],
            Emotion::Surprised => [0.0, 3.0, 0.0],
            Emotion::Disgusted => [6.0, 2.5, 2.0],
            Emotion::Contempt => [4.0, 4.0, 2.0],
            Emotion::Pain => [3.0, -5.0, 4.0],
        }
    }

    /// Whether it is one of the smiles, whose parts move one after another.
    pub fn smiles(self) -> bool {
        matches!(
            self,
            Emotion::Smile
                | Emotion::Polite
                | Emotion::Shy
                | Emotion::Smirk
                | Emotion::Happy
                | Emotion::Grin
                | Emotion::Laughing
        )
    }

    /// How fast it comes and goes on a living face. It stays until something
    /// else is shown. The times are those of filmed people. A smile that is
    /// felt fades slowly, and a polite one is dropped sooner.
    pub fn fade(self) -> Fade {
        let (rise, fall) = match self {
            Emotion::Smile => (0.85, 2.6),
            Emotion::Polite => (0.6, 2.2),
            Emotion::Shy => (1.1, 2.3),
            Emotion::Smirk => (0.95, 1.6),
            Emotion::Happy => (0.95, 2.8),
            Emotion::Grin => (1.0, 2.6),
            Emotion::Laughing => (1.1, 4.0),
            Emotion::Sad => (1.3, 1.8),
            Emotion::Angry => (0.55, 1.2),
            Emotion::Afraid => (0.7, 2.1),
            Emotion::Surprised => (0.55, 1.1),
            Emotion::Disgusted => (0.75, 1.5),
            Emotion::Contempt => (1.1, 1.8),
            Emotion::Pain => (0.45, 1.2),
        };
        Fade {
            rise,
            hold: f32::INFINITY,
            fall,
        }
    }

    /// When `control` moves within the rise and the fall. A smile begins with
    /// a short lift of the brows, as people greet each other, and at the
    /// corners of the mouth. The cheeks and the eyes follow, and the lips part
    /// last. The lower lip goes a little too far at first and then settles. A
    /// smile ends the other way round.
    pub fn beat(self, control: &str) -> Beat {
        if !self.smiles() {
            return self.grave_beat(control);
        }
        const fn over(swell: f32, beat: Beat) -> Beat {
            Beat { swell, ..beat }
        }
        const BEATS: [(&str, Beat); 11] = [
            // The eyes keep smiling for a moment after the mouth has let go.
            ("cheek_raiser", over(0.07, beat(0.08, 0.98, 0.28, 1.0))),
            ("dimpler", beat(0.1, 0.94, 0.08, 0.92)),
            ("upper_lid_raiser", over(0.3, beat(0.0, 0.7, 0.1, 0.9))),
            ("lid_tightener", beat(0.2, 1.0, 0.25, 1.0)),
            ("inner_brow_raiser", over(0.8, beat(0.0, 0.6, 0.1, 0.9))),
            ("outer_brow_raiser", over(0.8, beat(0.0, 0.6, 0.1, 0.9))),
            (
                "lower_lip_depressor",
                over(0.07, beat(0.32, 0.96, 0.0, 0.55)),
            ),
            ("upper_lip_raiser", beat(0.2, 0.88, 0.04, 0.68)),
            ("lip_stretcher", beat(0.25, 0.92, 0.04, 0.72)),
            ("jaw_drop", beat(0.34, 0.95, 0.0, 0.58)),
            ("lip_pressor", beat(0.0, 0.6, 0.2, 1.0)),
        ];
        let mut beat = (BEATS.iter())
            .find(|(name, _)| control.starts_with(name))
            .map_or(beat(0.0, 0.9, 0.13, 1.0), |(_, beat)| *beat);
        // A laugh dies away in a smile, so the mouth shuts long before the
        // corners and the cheeks let go.
        let parts = ["jaw_", "lower_lip", "upper_lip", "lip_stretcher"];
        if self == Emotion::Laughing && parts.iter().any(|part| control.starts_with(part)) {
            beat.fall.1 *= 0.8;
        }
        beat
    }

    /// The same for the expressions that are no smiles. In films of people the
    /// lids move first. The brows come with them in anger and disdain, and
    /// after the mouth in sorrow.
    fn grave_beat(self, control: &str) -> Beat {
        let is = |names: &[&str]| names.iter().any(|name| control.starts_with(name));
        let lids = is(&["upper_lid", "lid_tight", "eyes_"]);
        let brows = is(&["brow_", "inner_brow", "outer_brow"]);
        let late = is(&["chin_", "jaw_", "lower_lip", "cheek_"]);
        let (from, to) = match self {
            Emotion::Sad if lids => (0.0, 0.75),
            Emotion::Sad if brows => (0.12, 1.0),
            Emotion::Sad if late => (0.14, 1.0),
            Emotion::Sad => (0.3, 1.0),
            Emotion::Contempt if lids || brows => (0.0, 0.65),
            Emotion::Contempt if late => (0.2, 1.0),
            Emotion::Contempt => (0.12, 0.95),
            Emotion::Angry if lids || brows => (0.0, 0.85),
            Emotion::Angry => (0.14, 1.0),
            // Closing eyes push the cheeks up, so they must not come early.
            Emotion::Pain if lids => (0.1, 0.95),
            _ if lids => (0.0, 0.8),
            Emotion::Pain if is(&["cheek_"]) => (0.42, 1.0),
            _ if late => (0.1, 1.0),
            _ => (0.05, 0.95),
        };
        Beat {
            rise: (from, to),
            // What came first goes last.
            fall: (1.0 - to, 1.0 - 0.5 * from),
            swell: if lids && self == Emotion::Surprised {
                0.12
            } else {
                0.0
            },
            tail: 0.5,
        }
    }

    /// How strong it makes `control`, a full name such as `cheek_raiser_l`.
    pub fn strength(self, control: &str) -> f32 {
        let both = control
            .strip_suffix("_l")
            .or_else(|| control.strip_suffix("_r"));
        (self.controls().iter())
            .find(|(name, _)| *name == control || Some(*name) == both)
            .map_or(0.0, |(_, strength)| *strength)
    }
}
