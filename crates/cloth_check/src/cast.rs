//! Loads a hero body and puts outfits on it, from the files of a mod folder.

use std::collections::BTreeMap;
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use asset_odyssey::hooks::HEAD_HOOK;
use asset_odyssey::model::{MeshIr, ModelIr};
use character_gen::bank::{Bank, BankSum, Changes, Side};
use character_gen::cloth::{self, WornGuide};
use character_gen::dressing;
use character_gen::helper_joints::{self, HelperJoint};
use character_gen::shape::Bound;
use character_gen::wardrobe::{BodyFile, OutfitFile};
use glam::{Affine3A, Vec3};
use loose_wear::Model;
use loose_wear::dressed::BodySurface;
use loose_wear::skin::to_mat4;
use loose_wear::skull::Skull;

/// What the program is asked to dress.
pub struct Order<'a> {
    pub folder: &'a Path,
    /// `female` or `male`.
    pub body: &'a str,
    pub outfits: &'a [String],
    /// The file of the head model, which gives the head its shape. Without it, the head has
    /// the usual size.
    pub head: Option<&'a Path>,
    pub sliders: &'a BTreeMap<String, f32>,
}

/// A head as the pictures need it. The body model ends in an open neck, but in the game
/// nobody looks into it.
pub struct Head {
    /// The node that carries the head.
    hook: usize,
    points: Vec<(Vec3, Vec3)>,
    pub triangles: Vec<[u32; 3]>,
}

impl Head {
    fn of(ir: &ModelIr, skull: Skull) -> Option<Head> {
        let hook = ir.node_index(HEAD_HOOK)?;
        let rest = Affine3A::from_mat4(to_mat4(&ir.nodes[hook].world));
        let mesh = skull.mesh(rest.translation.into(), hook as u32);
        let back = rest.inverse();
        Some(Head {
            hook,
            points: (mesh.points.iter().zip(&mesh.normals))
                .map(|(p, n)| (back.transform_point3(*p), back.transform_vector3(*n)))
                .collect(),
            triangles: mesh.triangles,
        })
    }

    /// The points and normals in a pose of the skeleton.
    pub fn posed(&self, world: &[Affine3A]) -> Vec<(Vec3, Vec3)> {
        let place = world[self.hook];
        (self.points.iter())
            .map(|(p, n)| (place.transform_point3(*p), place.transform_vector3(*n)))
            .collect()
    }
}

/// A dressed body with its sliders.
pub struct Cast {
    pub head: Option<Head>,
    pub ir: ModelIr,
    /// The places of the meshes of each outfit.
    pub outfits: Vec<Range<usize>>,
    /// The helper joints of the outfits, which carry stiff plates such as knee guards.
    pub joints: Vec<HelperJoint>,
    /// By how many degrees the outfits turn the upper arms outward.
    pub arms_out: f32,
    pub guides: Vec<WornGuide>,
    pub model: Model,
    /// For each mesh, the triangles that the game draws on the full model.
    pub drawn: Vec<Vec<[u32; 3]>>,
    /// How long the parts of the work took, in milliseconds.
    pub cut_ms: f64,
    pub pattern_ms: f64,
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|why| format!("{}: {why}", path.display()))
}

fn model(folder: &Path, name: &str) -> Result<ModelIr, String> {
    model_at(&folder.join("override").join(format!("{name}.mdl")))
}

fn model_at(mdl: &Path) -> Result<ModelIr, String> {
    let parsed = fmt_odyssey::mdl::Model::parse(&read(mdl)?, &read(&mdl.with_extension("mdx"))?)
        .map_err(|why| format!("{}: {why}", mdl.display()))?;
    Ok(ModelIr::from_model(&parsed))
}

impl Cast {
    /// The meshes of the body without those of the outfits.
    pub fn skin(&self) -> Vec<MeshIr> {
        let worn = |at: usize| self.outfits.iter().any(|own| own.contains(&at));
        (self.ir.meshes.iter().enumerate())
            .filter(|(at, _)| !worn(*at))
            .map(|(_, mesh)| mesh.clone())
            .collect()
    }

    pub fn new(order: &Order) -> Result<Cast, String> {
        let gear = order.folder.join("mpfb_gear");
        let body =
            BodyFile::from_bytes(&read(&gear.join(format!("body_{}.kjkgear", order.body)))?)?;
        let morphs = match order.body {
            "male" => "mpfbm",
            _ => "mpfbf",
        };
        let bank = Bank::from_bytes(&read(
            &order
                .folder
                .join("mpfb_morphs")
                .join(format!("{morphs}.mpfbm")),
        )?)?;
        for id in order.sliders.keys() {
            if bank.slider(id).is_none() {
                let known: Vec<&str> = bank.sliders.iter().map(|s| s.id.as_str()).collect();
                return Err(format!(
                    "there is no slider {id}. There are {}",
                    known.join(", ")
                ));
            }
        }
        let mut ir = model(order.folder, &body.model)?;
        let (mut outfits, mut joints) = (Vec::new(), Vec::new());
        let mut files = Vec::new();
        for name in order.outfits {
            let file =
                OutfitFile::from_bytes(&read(&gear.join(format!("{name}.kjkgear")))?, &body)?;
            let own = model(order.folder, &file.info.model)?;
            let own_bank = Bank::from_bytes(&read(&gear.join(format!("{name}.mpfbm")))?)?;
            let (at, more) = helper_joints::add_outfit(&mut ir, &own, &file.info.joints)?;
            outfits.push(at);
            joints.extend(more);
            files.push((file, own, own_bank));
        }
        let base = Arc::new(ir.clone());
        let worn: Vec<_> = (files.iter().zip(&outfits))
            .map(|((file, own, _), at)| (file, own, at.clone()))
            .collect();
        let mut guides = cloth::worn_guides(&ir, &worn)?;
        let skull = match order.head {
            Some(path) => {
                let own = Skull::of(&model_at(path)?)
                    .ok_or_else(|| format!("{} has too few points", path.display()))?;
                println!("the head: {own:.3?}");
                own
            }
            None => Skull::default(),
        };
        let start = Instant::now();
        let surface = BodySurface::with_head(&ir, skull, &outfits, &guides)?;
        let cut_ms = start.elapsed().as_secs_f64() * 1e3;

        // The sliders, as the character creator moves them.
        let fit =
            (files.iter().find_map(|x| x.0.info.chest_fit.clone())).unwrap_or("supported".into());
        let mut weights = Vec::new();
        let named = format!("chest_fit:{fit}");
        bank.weights(
            order.sliders,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &[(&named, 1.0)],
            &mut weights,
        );
        let weight = |channel: &str| bank.channels.get(channel).map_or(0.0, |&at| weights[at]);
        for (own, body) in std::iter::once((&bank, true)).chain(files.iter().map(|x| (&x.2, false)))
        {
            let bound = Bound::on(own, Side::Body, Arc::clone(&base))
                .ok_or_else(|| format!("the slider bank {} does not fit", own.prefix))?;
            let mut mine = vec![0.0; own.channel_list.len()];
            for (channel, &at) in &own.channels {
                mine[at] = weight(channel);
            }
            let mut sum = BankSum::new(own, Arc::default());
            sum.set(own, if body { &weights } else { &mine });
            let changes = Changes {
                nodes: body,
                ..Changes::all(own)
            };
            bound.apply(own, &sum, &changes, &mut ir);
        }
        helper_joints::settle(&mut ir, &mut joints);
        cloth::shape_guides(&mut guides, weight);
        let mut pattern_ms = f64::MAX;
        for _ in 0..5 {
            let start = Instant::now();
            surface.garments(&ir, &guides)?;
            pattern_ms = pattern_ms.min(start.elapsed().as_secs_f64() * 1e3);
        }
        let model = Model::dressed(&ir, &guides, &surface).ok_or("the body has no loose cloth")?;
        let mut shown = ir.clone();
        let worn: Vec<_> = (files.iter().zip(&outfits))
            .map(|((file, ..), at)| (file, at.clone()))
            .collect();
        for note in dressing::hide(&mut shown, 0, &body, &worn)?.notes {
            eprintln!("{note}");
        }
        let drawn = (shown.meshes.iter())
            .map(|mesh| mesh.indices.as_chunks::<3>().0.to_vec())
            .collect();
        let arms_out = (files.iter().map(|x| x.0.info.arms_out)).fold(0.0, f32::max);
        Ok(Cast {
            head: Head::of(&ir, skull),
            ir,
            drawn,
            outfits,
            joints,
            arms_out,
            guides,
            model,
            cut_ms,
            pattern_ms,
        })
    }
}
