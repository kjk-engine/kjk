//! A body model and its supermodel chain's clips read from a KOTOR install,
//! as the game reads them, without the game.

use std::collections::BTreeMap;

use asset_odyssey::anim::AnimationIr;
use asset_odyssey::model::ModelIr;
use fmt_odyssey::ResType;
use fmt_odyssey::mdl::Model;
use vfs::Game;
use vfs::resolver::{Resolver, TextureQuality};

/// The models read so far, by name in lower case. A model that is not
/// there is `None`.
pub struct Models {
    pub game: Game,
    resolver: Resolver,
    read: BTreeMap<String, Option<ModelIr>>,
}

impl Models {
    /// The base resources of `game`'s install in `discovery`.
    pub fn open(discovery: &vfs::Discovery, game: Game) -> Result<Models, String> {
        let found = discovery
            .get(game)
            .ok_or_else(|| format!("{}: not found (set {})", game.key(), game.env_var()))?;
        let index = vfs::DirIndex::of_install(found).map_err(|why| why.to_string())?;
        let resolver =
            Resolver::base(game, &index, TextureQuality::High).map_err(|why| why.to_string())?;
        Ok(Models {
            game,
            resolver,
            read: BTreeMap::new(),
        })
    }

    /// Model `name`, or `None` when the install has none.
    pub fn get(&mut self, name: &str) -> Result<Option<&ModelIr>, String> {
        let key = name.to_ascii_lowercase();
        if !self.read.contains_key(&key) {
            let model = parsed(&self.resolver, &key, &mut vec![key.clone()])?
                .map(|parsed| ModelIr::from_model(&parsed));
            self.read.insert(key.clone(), model);
        }
        Ok(self.read[&key].as_ref())
    }

    /// The clips of `model` and of its supermodel chain, the model's own
    /// first. The chain stops at `null`, an empty name, a missing model, or
    /// a model already seen.
    pub fn chain_clips(&mut self, model: &ModelIr) -> Result<Vec<AnimationIr>, String> {
        let mut clips = model.animations.clone();
        let mut seen = vec![model.name.to_ascii_lowercase()];
        let mut next = next_supermodel(model, &mut seen);
        while let Some(name) = next {
            let Some(parent) = self.get(&name)? else {
                break;
            };
            clips.extend(parent.animations.iter().cloned());
            next = next_supermodel(parent, &mut seen);
        }
        Ok(clips)
    }
}

fn next_supermodel(model: &ModelIr, seen: &mut Vec<String>) -> Option<String> {
    let name = model.supermodel.as_deref()?.trim().to_ascii_lowercase();
    if name.is_empty() || name == "null" || seen.contains(&name) {
        return None;
    }
    seen.push(name.clone());
    Some(name)
}

/// Model `name`'s MDL and MDX as parsed, with the models its reference
/// nodes name, inside the chain of models (`chain`, lower case) whose
/// reference nodes led to it.
fn parsed(
    resolver: &Resolver,
    name: &str,
    chain: &mut Vec<String>,
) -> Result<Option<Model>, String> {
    let Some(found) = resolver.find(name, ResType::MDL) else {
        return Ok(None);
    };
    let mdl = found.location.read().map_err(|why| why.to_string())?;
    let mdx = resolver
        .find(name, ResType::MDX)
        .map(|mdx| mdx.location.read().map_err(|why| why.to_string()))
        .transpose()?
        .unwrap_or_else(Vec::new);
    let mut model = Model::parse(&mdl, &mdx).map_err(|why| format!("{name}.mdl: {why}"))?;
    model.attach_references(&mut |referenced| {
        let key = referenced.to_ascii_lowercase();
        if chain.contains(&key) {
            return None;
        }
        chain.push(key);
        let loaded = parsed(resolver, referenced, chain);
        chain.pop();
        loaded.unwrap_or_else(|why| {
            tracing::warn!("{name}: referenced model {referenced} is not read: {why}");
            None
        })
    });
    Ok(Some(model))
}
