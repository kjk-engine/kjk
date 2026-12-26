//! The installs, the bodies and the clips that the audit measures.

use std::collections::BTreeMap;
use std::path::PathBuf;

use asset_odyssey::anim::AnimationIr;
use asset_odyssey::model::ModelIr;
use fmt_odyssey::ResType;
use fmt_odyssey::mdl::Model;
use vfs::resolver::{Resolver, TextureQuality};
use vfs::{DirIndex, Discovery, Game};

/// One of the two KOTOR games with mod folders laid over it.
pub struct Install {
    pub game: Game,
    pub resolver: Resolver,
}

impl Install {
    pub fn open(discovery: &Discovery, game: Game, mods: &[PathBuf]) -> Result<Install, String> {
        let install = discovery
            .get(game)
            .ok_or_else(|| format!("{}: not found (set {})", game.key(), game.env_var()))?;
        let index = DirIndex::of_install(install).map_err(|e| e.to_string())?;
        let mut toml = format!(
            "schema_version = 1\nname = \"audit\"\ngame = \"{}\"\n",
            game.key()
        );
        for (i, dir) in mods.iter().enumerate() {
            let path = std::fs::canonicalize(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            toml.push_str(&format!(
                "\n[[layers]]\nname = \"mod-{i}\"\nkind = \"mod_folder\"\npath = {:?}\n",
                path.to_string_lossy()
            ));
        }
        let profile = vfs::profile::Profile::from_toml(&toml)?;
        let mount = vfs::profile::ProfileMount::stage(profile, None, &install.data_root, None)
            .map_err(|e| e.to_string())?;
        let resolver = Resolver::base_with_profile(game, &index, TextureQuality::High, &mount)
            .map_err(|e| e.to_string())?;
        Ok(Install { game, resolver })
    }

    /// The model `name`, or `None` when the game has none by that name.
    pub fn model(&self, name: &str) -> Result<Option<ModelIr>, String> {
        let Some(mdl) = self.resolver.read(name, ResType::MDL) else {
            return Ok(None);
        };
        let mdx = (self.resolver.read(name, ResType::MDX)).unwrap_or(Vec::new());
        Model::parse(&mdl, &mdx)
            .map(|model| Some(ModelIr::from_model(&model)))
            .map_err(|e| format!("{name}.mdl: {e}"))
    }

    pub fn need(&self, name: &str) -> Result<ModelIr, String> {
        self.model(name)?
            .ok_or_else(|| format!("{}: there is no model {name}", self.game.key()))
    }

    /// Every clip that `body` finds in its own file and up its chain of
    /// supermodels, by name, with the model that holds it. The first model
    /// that has a clip wins, as in the game.
    pub fn clips(&self, body: &ModelIr) -> Result<BTreeMap<String, (String, AnimationIr)>, String> {
        let mut found = BTreeMap::new();
        let mut seen = Vec::new();
        let mut next = Some(body.clone());
        while let Some(model) = next.take() {
            let name = model.name.to_ascii_lowercase();
            if seen.contains(&name) {
                break;
            }
            seen.push(name.clone());
            for clip in &model.animations {
                found
                    .entry(clip.name.to_ascii_lowercase())
                    .or_insert_with(|| (name.clone(), clip.clone()));
            }
            let above = model
                .supermodel
                .as_deref()
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty() && s != "null");
            if let Some(above) = above {
                next = self.model(&above)?;
            }
        }
        Ok(found)
    }
}

/// Whether a model has the nodes of a KOTOR humanoid.
pub fn humanoid(ir: &ModelIr) -> bool {
    asset_ja::rig::is_humanoid(ir)
}
