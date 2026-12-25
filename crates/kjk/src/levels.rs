//! The levels a recording or save names, built here from this machine's
//! installs: the verbs' replays and loads, and `kjk report replay` (which a
//! player's build has too, so this is not behind `probes`).

use sim::Level;
use std::sync::Arc;

use kjk_game::lifecycle::Installer;

/// The level a snapshot is in (its module planned here, entered at its
/// entry, for `seats` players, its encounters for the players it was
/// planned for), checked to be the one the snapshot names.
#[cfg(feature = "probes")]
pub fn level_of_place(
    installer: &Installer,
    place: &sim::Place,
    seats: u8,
) -> Result<Level, String> {
    let level = planned(installer, place, seats)?;
    if level.digest() != place.digest {
        return Err(format!(
            "{}: the data here is not the data the snapshot was taken with",
            place.module
        ));
    }
    Ok(level)
}

/// The same, unchecked: whatever this install's data makes of it.
fn planned(installer: &Installer, place: &sim::Place, seats: u8) -> Result<Level, String> {
    let request = installer
        .request(&place.module, None, seats)
        .with_players(place.players);
    Ok(installer.prepare(&request, false)?.plan.level)
}

/// Installers by game, each made once (its base archives opened once),
/// with the JA skeleton's animation lengths loaded once for all of them.
#[derive(Default)]
pub(crate) struct Installers {
    anims: Option<Arc<sim::motion::AnimTable>>,
    made: Vec<Arc<Installer>>,
    /// The mod profile the installers stage, for the game it names.
    profile: Option<Arc<kjk_game::profile::LoadedProfile>>,
    /// The session has no Jedi Academy.
    odyssey_only: bool,
}

impl Installers {
    /// Installers that stage `profile` for the game it names, so the levels
    /// they build carry its mods (`sim::Level::with_mods`).
    #[cfg(feature = "probes")]
    pub(crate) fn with_profile(profile: Option<Arc<kjk_game::profile::LoadedProfile>>) -> Self {
        Installers {
            profile,
            ..Installers::default()
        }
    }

    /// The installers of a session with `assets`.
    #[cfg(feature = "probes")]
    pub(crate) fn of_session(assets: &kjk_game::stage::SessionAssets) -> Self {
        Installers {
            anims: Some(Arc::clone(&assets.anims)),
            profile: assets.profile.clone(),
            odyssey_only: !assets.ja_assets,
            ..Installers::default()
        }
    }

    fn anims(&mut self, discovery: &vfs::Discovery) -> Arc<sim::motion::AnimTable> {
        self.anims
            .get_or_insert_with(|| Arc::new(kjk_game::stage::anims(discovery).0))
            .clone()
    }

    /// The installer for `game` (`k1` or `tsl`).
    pub(crate) fn get(
        &mut self,
        discovery: &vfs::Discovery,
        game: &str,
    ) -> Result<Arc<Installer>, String> {
        let game = vfs::Game::from_key(game)
            .filter(|game| *game != vfs::Game::JediAcademy)
            .ok_or(format!("{game}: not a KOTOR game"))?;
        if let Some(made) = self.made.iter().find(|made| made.game == game) {
            return Ok(made.clone());
        }
        let anims = self.anims(discovery);
        let made = Arc::new(
            Installer::open_with_profile(discovery, game, anims, true, self.profile.as_deref())?
                .with_combat_modes(crate::builtin_combat_modes())
                .with_stage_plugins(crate::builtin_stage_plugins()),
        );
        made.set_odyssey_only(self.odyssey_only);
        self.made.push(made.clone());
        Ok(made)
    }

    /// The level a save or recording names, built here: the placeholder
    /// arena, the movement course, or its module, planned for `seats`
    /// players; refused unless it is the very level named
    /// (`LevelId::check`).
    #[cfg(feature = "probes")]
    pub(crate) fn level_named(
        &mut self,
        discovery: &vfs::Discovery,
        id: &sim::LevelId,
        place: Option<&sim::Place>,
        seats: u8,
    ) -> Result<Level, String> {
        let level = self.named_unchecked(discovery, id, place, seats)?;
        id.check(&level).map_err(|error| error.to_string())?;
        Ok(level)
    }

    /// The level `recording` starts in, built unchecked and then checked by
    /// `Recording::check_level`. The mod profile is checked before the
    /// level's data, so a recording made with other mods is refused with
    /// the profile's message.
    pub(crate) fn recording_level(
        &mut self,
        discovery: &vfs::Discovery,
        recording: &sim::Recording,
    ) -> Result<Level, String> {
        let level = self.level(
            discovery,
            &recording.level,
            recording.start.place.as_ref(),
            recording.start.seats(),
        )?;
        recording.check_level(&level)?;
        Ok(level)
    }

    /// `level_named` before its check.
    #[cfg(feature = "probes")]
    fn named_unchecked(
        &mut self,
        discovery: &vfs::Discovery,
        id: &sim::LevelId,
        place: Option<&sim::Place>,
        seats: u8,
    ) -> Result<Level, String> {
        match place {
            Some(place) => level_of_place(&*self.get(discovery, &place.game)?, place, seats),
            None => self.level(discovery, id, None, seats),
        }
    }

    /// The same, unchecked: the level this machine's data makes of it,
    /// which another edition or a mod makes differently.
    pub(crate) fn level(
        &mut self,
        discovery: &vfs::Discovery,
        id: &sim::LevelId,
        place: Option<&sim::Place>,
        seats: u8,
    ) -> Result<Level, String> {
        let level = match place {
            None if id.name == "arena" => Level::arena(),
            None if id.name == "course" => Level::new(
                "course",
                Arc::new(kjk_game::course::course()),
                self.anims(discovery),
            ),
            None if id.name == "duel" => kjk_game::stage::duel_level(self.anims(discovery)),
            None if id.name == "ring" => kjk_game::stage::ring(&self.anims(discovery)),
            None => return Err(format!("{}: no such level without a module", id.name)),
            Some(place) => self.module(discovery, place, seats)?,
        };
        let level = if !level.combat_modes().has_builtin_modes() {
            level.with_combat_modes(crate::builtin_combat_modes())
        } else {
            level
        };
        Ok(if level.explicit_stage_plugins().is_none() {
            level.with_stage_plugins(crate::builtin_stage_plugins())
        } else {
            level
        })
    }

    /// `place`'s module planned for `seats` players, whatever the data it
    /// was stamped with.
    pub(crate) fn module(
        &mut self,
        discovery: &vfs::Discovery,
        place: &sim::Place,
        seats: u8,
    ) -> Result<Level, String> {
        planned(&*self.get(discovery, &place.game)?, place, seats)
    }
}
