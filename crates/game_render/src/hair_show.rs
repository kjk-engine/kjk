//! Hides hair, to measure what it costs.
//!
//! `KJK_HAIR=off` hides every mesh that the hair shader draws: head hair,
//! beards, brows and lashes. `KJK_HAIR=cards` hides only the thin loose
//! strands, which are blended, and keeps the cards that are cut out. The perf
//! server can change it while the game runs (`live_env`).
//!
//! A character's shadow meshes are joined once, when the character arrives.
//! So the shadow of hair is only gone when the game starts with
//! `KJK_HAIR=off`.

use std::sync::OnceLock;

use bevy::camera::visibility::VisibilitySystems;
use bevy::prelude::*;
use kjk_game::live_env::{self, Cached};

/// Which hair is drawn.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
enum Show {
    #[default]
    All,
    Cards,
    Nothing,
}

impl Show {
    fn named(name: Option<&str>) -> Show {
        match name {
            Some("off") => Show::Nothing,
            Some("cards") => Show::Cards,
            _ => Show::All,
        }
    }

    fn hides(self, loose: bool) -> bool {
        match self {
            Show::All => false,
            Show::Cards => loose,
            Show::Nothing => true,
        }
    }
}

fn wanted() -> Show {
    static WANTED: Cached<Show> = Cached::new();
    WANTED.get(|| Show::named(live_env::var("KJK_HAIR").as_deref()))
}

/// Whether the game was started with `KJK_HAIR=off`.
pub(crate) fn never() -> bool {
    static NEVER: OnceLock<bool> = OnceLock::new();
    *NEVER.get_or_init(|| std::env::var("KJK_HAIR").is_ok_and(|value| value == "off"))
}

/// On a mesh that the hair shader draws.
#[derive(Component)]
pub(crate) struct HairMesh {
    /// Whether it is blended, as the thin loose strands are.
    loose: bool,
    /// What the mesh's visibility was before the switch hid it.
    before: Option<Visibility>,
}

impl HairMesh {
    pub(crate) fn new(loose: bool) -> Self {
        Self {
            loose,
            before: None,
        }
    }
}

pub struct HairShowPlugin;

impl Plugin for HairShowPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            switch.before(VisibilitySystems::VisibilityPropagate),
        );
    }
}

/// Hides and shows the hair as `KJK_HAIR` asks. It does nothing in a run
/// that never sets the switch.
fn switch(mut last: Local<Show>, mut hair: Query<(&mut HairMesh, &mut Visibility)>) {
    let show = wanted();
    if show == Show::All && *last == Show::All {
        return;
    }
    *last = show;
    for (mut mesh, mut visibility) in &mut hair {
        match (show.hides(mesh.loose), mesh.before) {
            (true, None) => {
                mesh.before = Some(*visibility);
                *visibility = Visibility::Hidden;
            }
            (false, Some(before)) => {
                mesh.before = None;
                *visibility = before;
            }
            _ => {}
        }
    }
}
