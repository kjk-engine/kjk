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
    rise: f32,
    hold: f32,
    fall: f32,
}

impl Cue {
    /// Moves to strength `to` (0 to 1) as `fade` says.
    pub fn set(&mut self, to: f32, fade: Fade) {
        let plain = |seconds: f32| if seconds > 0.0 { seconds } else { 0.0 };
        *self = Cue {
            from: self.level(),
            to: if to.is_finite() {
                to.clamp(0.0, 1.0)
            } else {
                0.0
            },
            age: 0.0,
            rise: plain(fade.rise),
            hold: plain(fade.hold),
            fall: plain(fade.fall),
        };
    }

    /// Fades out in `seconds`.
    pub fn release(&mut self, seconds: f32) {
        if self.active() {
            self.set(
                0.0,
                Fade {
                    rise: seconds,
                    hold: 0.0,
                    fall: 0.0,
                },
            );
        }
    }

    /// Whether it has or will have any strength.
    pub fn active(&self) -> bool {
        (self.from != 0.0 || self.to != 0.0) && self.age <= self.rise + self.hold + self.fall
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
        if self.age < self.rise {
            return self.from + (self.to - self.from) * smooth(self.age / self.rise);
        }
        let falling = self.age - self.rise - self.hold;
        if falling <= 0.0 {
            return self.to;
        }
        if self.fall <= 0.0 {
            return 0.0;
        }
        self.to * (1.0 - smooth(falling / self.fall))
    }
}

/// An expression made of controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Emotion {
    Smile,
    Happy,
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
    pub const ALL: [Emotion; 10] = [
        Emotion::Smile,
        Emotion::Happy,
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
            Emotion::Happy => "happy",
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
            Emotion::Smile => &[
                ("lip_corner_puller", 0.6),
                ("dimpler", 0.35),
                ("cheek_raiser", 0.6),
                ("lid_tightener", 0.3),
                ("eyes_closed", 0.05),
                ("inner_brow_raiser", 0.2),
                ("outer_brow_raiser", 0.12),
                ("chin_raiser_b", 0.1),
                ("lip_pressor", 0.15),
            ],
            // Fitted to how wide and how far open the mouth is in photographs
            // of smiles. The lower lip goes down as the corners go up, and the
            // upper lip stops at the gums.
            Emotion::Happy => &[
                ("lip_corner_puller", 0.95),
                ("dimpler", 0.4),
                ("lip_stretcher", 0.1),
                ("lower_lip_depressor", 0.75),
                ("upper_lip_raiser", 0.08),
                ("cheek_raiser", 0.9),
                ("lid_tightener", 0.45),
                ("eyes_closed", 0.08),
                ("inner_brow_raiser", 0.2),
                ("outer_brow_raiser", 0.2),
            ],
            Emotion::Laughing => &[
                ("lip_corner_puller", 0.95),
                ("dimpler", 0.45),
                ("lower_lip_depressor", 0.9),
                ("upper_lip_raiser", 0.05),
                ("jaw_drop", 0.16),
                ("cheek_raiser", 1.0),
                ("lid_tightener", 0.65),
                ("eyes_closed", 0.15),
                ("inner_brow_raiser", 0.3),
                ("outer_brow_raiser", 0.25),
            ],
            Emotion::Sad => &[
                ("inner_brow_raiser", 0.75),
                ("brow_lowerer", 0.35),
                ("lip_corner_depressor", 0.6),
                ("chin_raiser_b", 0.3),
                ("chin_raiser_t", 0.2),
                ("eyes_closed", 0.12),
            ],
            Emotion::Angry => &[
                ("brow_lowerer", 1.0),
                ("lid_tightener", 0.4),
                ("upper_lid_raiser", 0.5),
                ("nose_wrinkler", 0.55),
                ("lip_tightener", 0.3),
                ("lip_pressor", 0.5),
                ("lip_corner_depressor", 0.35),
                ("chin_raiser_b", 0.3),
            ],
            Emotion::Afraid => &[
                ("inner_brow_raiser", 0.8),
                ("outer_brow_raiser", 0.45),
                ("brow_lowerer", 0.35),
                ("upper_lid_raiser", 0.75),
                ("lid_tightener", 0.2),
                ("lip_stretcher", 0.55),
                ("jaw_drop", 0.15),
            ],
            Emotion::Surprised => &[
                ("inner_brow_raiser", 0.85),
                ("outer_brow_raiser", 0.85),
                ("upper_lid_raiser", 0.6),
                ("jaw_drop", 0.4),
            ],
            Emotion::Disgusted => &[
                ("nose_wrinkler", 0.75),
                ("upper_lip_raiser", 0.55),
                ("brow_lowerer", 0.35),
                ("cheek_raiser", 0.3),
                ("lip_corner_depressor", 0.3),
                ("chin_raiser_b", 0.25),
            ],
            Emotion::Contempt => &[
                ("lip_corner_puller_l", 0.4),
                ("dimpler_l", 0.55),
                ("cheek_raiser_l", 0.15),
                ("lid_tightener", 0.2),
            ],
            Emotion::Pain => &[
                ("brow_lowerer", 0.75),
                ("cheek_raiser", 0.6),
                ("lid_tightener", 0.6),
                ("eyes_closed", 0.35),
                ("nose_wrinkler", 0.4),
                ("upper_lip_raiser", 0.35),
                ("lip_stretcher", 0.3),
                ("jaw_drop", 0.1),
            ],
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
