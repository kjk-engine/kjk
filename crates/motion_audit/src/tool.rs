//! What `kjk anim retarget` and `kjk anim audit --bodies` do. The program
//! hands these functions to kjk's library, which reads the arguments
//! (`kjk::body_verbs`).

use std::path::{Path, PathBuf};

use anim_retarget::fit::Ready;
use anim_retarget::list::{self, Entry};
use anim_retarget::{Clip, Target, write};
use body_motion::pose::Skeleton;
use fmt_odyssey::ResType;
use fmt_odyssey::mdl::Model;
use fmt_odyssey::mdl_write::GameTarget;
use vfs::Game;

use crate::run::{self, Body, Order, Record, erased::Word as _};
use crate::source::Install;
use crate::weapon::Held;
use crate::{looked, report};

fn installs() -> vfs::Discovery {
    vfs::discover(|name| {
        let set = std::env::var(name).ok();
        set.or_else(|| (name == vfs::WORKSHOP_VAR).then(|| "off".to_string()))
    })
}

/// The skeleton that clips are turned into: the retail body that KOTOR's own
/// clips were made for, with its ready stances for what the hands hold.
pub fn target(install: &Install, body: &Body) -> Result<Target, String> {
    let ir = install.need(&body.original)?;
    let head = Skeleton::of(&install.need(&body.original_head)?);
    let mut target = Target::new(Skeleton::of(&ir), Some(&head))?;
    let chain = install.clips(&ir)?;
    for held in Held::ARMED {
        if let Some((_, clip)) = chain.get(&format!("g{}r1", held.wield())) {
            target.ready.push(Ready::of(&held.word(), &ir, clip));
        }
    }
    Ok(target)
}

/// A body's own file as KOTOR's format has it.
pub fn raw(install: &Install, name: &str) -> Result<Model, String> {
    let (mdl, mdx) = files(install, name)?;
    Model::parse(&mdl, &mdx).map_err(|e| format!("{name}.mdl: {e}"))
}

fn files(install: &Install, name: &str) -> Result<(Vec<u8>, Vec<u8>), String> {
    let mdl = install.resolver.read(name, ResType::MDL);
    let mdl = mdl.ok_or_else(|| format!("{}: there is no model {name}", install.game.key()))?;
    Ok((
        mdl,
        install
            .resolver
            .read(name, ResType::MDX)
            .unwrap_or(Vec::new()),
    ))
}

/// What `kjk anim retarget` was asked for.
#[derive(Debug, Clone, Default)]
pub struct Retarget {
    /// The clips, and the folder that their files' names start from.
    pub clips: Vec<Entry>,
    pub from: PathBuf,
    /// Turn every clip of each file, and not only its first.
    pub every: bool,
    pub man: bool,
    /// The folder for the new model.
    pub out: PathBuf,
    /// The new model's name.
    pub model: Option<String>,
    /// The body that is to play the clips. Its copy in `out` has the new
    /// model as its supermodel.
    pub wearer: Option<String>,
    pub mods: Vec<PathBuf>,
}

/// Reads a list of clips (`anim_retarget::list`).
pub fn listed(path: &Path) -> Result<Vec<Entry>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    list::read(&text)
}

/// Turns clips made for other skeletons into a KOTOR model that holds them,
/// and says a line about each.
pub fn retarget(wanted: &Retarget, tell: &dyn Fn(&str)) -> Result<(), String> {
    let install = Install::open(&installs(), Game::Kotor1, &wanted.mods)?;
    let body = if wanted.man {
        Body::man()
    } else {
        Body::woman()
    };
    let target = target(&install, &body)?;
    let open =
        |file: &str| std::fs::read(wanted.from.join(file)).map_err(|e| format!("{file}: {e}"));
    let mut asked = Vec::new();
    for entry in &wanted.clips {
        if wanted.every && entry.clip.is_none() {
            for clip in anim_retarget::clips(&entry.file, &open(&entry.file)?)? {
                asked.push(Entry {
                    name: short(&clip),
                    clip: Some(clip),
                    ..entry.clone()
                });
            }
        } else {
            asked.push(entry.clone());
        }
    }
    let mut made: Vec<Clip> = Vec::new();
    for entry in &asked {
        if made
            .iter()
            .any(|clip| clip.name.eq_ignore_ascii_case(&entry.name))
        {
            return Err(format!("two clips have the name {}", entry.name));
        }
        match anim_retarget::make(entry, &open, &target) {
            Ok(clip) => {
                tell(&said(&clip));
                made.push(clip);
            }
            Err(error) => tell(&format!("{}: left out. {error}", entry.name)),
        }
    }
    if made.is_empty() {
        return Err("no clip could be turned".into());
    }

    let name = wanted.model.clone().unwrap_or_else(|| {
        if wanted.man {
            "kjk_moves_m"
        } else {
            "kjk_moves_f"
        }
        .into()
    });
    let of_body = raw(&install, &body.original)?;
    let wearer = wanted
        .wearer
        .as_deref()
        .map(|w| Ok::<_, String>((w, files(&install, w)?)))
        .transpose()?;
    let above = match &wearer {
        Some((w, (mdl, mdx))) => {
            Model::parse(mdl, mdx)
                .map_err(|e| format!("{w}.mdl: {e}"))?
                .supermodel
        }
        None => of_body.supermodel.clone(),
    };
    let (mdl, mdx) = write::write(&name, above.as_deref(), &of_body, &made, GameTarget::Kotor1)?;
    Model::parse(&mdl, &mdx).map_err(|e| format!("the new model cannot be read back: {e}"))?;
    std::fs::create_dir_all(&wanted.out).map_err(|e| format!("{}: {e}", wanted.out.display()))?;
    let save = |file: String, bytes: &[u8]| {
        let path = wanted.out.join(file);
        std::fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))
    };
    save(format!("{name}.mdl"), &mdl)?;
    save(format!("{name}.mdx"), &mdx)?;
    tell(&format!(
        "{} clips are in {}, whose supermodel is {}",
        made.len(),
        wanted.out.join(format!("{name}.mdl")).display(),
        above.as_deref().unwrap_or("none")
    ));
    if let Some((w, (mdl, mdx))) = &wearer {
        save(format!("{w}.mdl"), &under(mdl, mdx, &name)?)?;
        save(format!("{w}.mdx"), mdx)?;
        tell(&format!(
            "{w} has {name} as its supermodel now, in the same folder"
        ));
    }
    Ok(())
}

fn said(clip: &Clip) -> String {
    let mut line = format!("{}: {:.2} s", clip.name, clip.length());
    if clip.speed.length() > 0.05 {
        line += &format!(", goes {:.2} m each second", clip.speed.length());
    }
    if clip.mended > 0 {
        line += &format!(
            ", a foot was turned round in {} frames of the file and was repaired",
            clip.mended
        );
    }
    line
}

/// A clip's name in KOTOR: at most 31 letters, without spaces.
fn short(name: &str) -> String {
    let name = name.rsplit(['|', '/', ':']).next().unwrap_or(name);
    let plain = |c: char| {
        if c.is_ascii_alphanumeric() {
            c.to_ascii_lowercase()
        } else {
            '_'
        }
    };
    name.chars().map(plain).take(31).collect()
}

/// Where a model's file has the name of its supermodel: after the file's
/// header (12 bytes) and the geometry's (80).
const SUPERMODEL: std::ops::Range<usize> = 148..180;

/// A model's file with another supermodel, and nothing else changed.
fn under(mdl: &[u8], mdx: &[u8], name: &str) -> Result<Vec<u8>, String> {
    let mut bytes = mdl.to_vec();
    let field = bytes
        .get_mut(SUPERMODEL)
        .filter(|f| name.len() < f.len())
        .ok_or("the model's file is too short")?;
    field.fill(0);
    field[..name.len()].copy_from_slice(name.as_bytes());
    match Model::parse(&bytes, mdx)
        .map_err(|e| e.to_string())?
        .supermodel
    {
        Some(now) if now == name => Ok(bytes),
        now => Err(format!("the supermodel is {now:?} after the change")),
    }
}

/// What `kjk anim audit --bodies` was asked for.
#[derive(Debug, Clone, Default)]
pub struct Audit {
    /// The mod folders that have the new bodies.
    pub mods: Vec<PathBuf>,
    /// `k1`, `tsl`, `ja`, or all three.
    pub games: Vec<String>,
    pub only: Vec<String>,
    pub scenes: bool,
    pub modern: Option<PathBuf>,
    pub raw: bool,
    pub jobs: Option<usize>,
    pub out: PathBuf,
    /// The `bodies.json` of an earlier run.
    pub against: Option<PathBuf>,
}

/// Measures the clips on both new bodies, writes `bodies.json` and
/// `bodies.md`, and says whether every clip keeps its limits.
pub fn audit(wanted: &Audit, tell: &(dyn Fn(&str) + Sync)) -> Result<bool, String> {
    let order = Order {
        mods: wanted.mods.clone(),
        bodies: vec![Body::woman(), Body::man()],
        games: wanted.games.clone(),
        only: wanted.only.clone(),
        scenes: wanted.scenes,
        modern: wanted.modern.clone(),
        raw: wanted.raw,
        without: Vec::new(),
        hits: false,
        jobs: wanted
            .jobs
            .unwrap_or_else(|| std::thread::available_parallelism().map_or(4, usize::from)),
    };
    let earlier = wanted.against.as_deref().map(read).transpose()?;
    let mut records = run::run(&installs(), &order, tell)?;
    std::fs::create_dir_all(&wanted.out).map_err(|e| format!("{}: {e}", wanted.out.display()))?;
    let save = |file: &str, text: &str| {
        let path = wanted.out.join(file);
        std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))
    };
    save(
        "bodies.json",
        &serde_json::to_string(&records).map_err(|e| e.to_string())?,
    )?;
    looked::mark(&mut records)?;
    let text = match &earlier {
        Some(earlier) => report::plan(earlier, &records),
        None => format!("{}\n{}", report::checks(&records), report::groups(&records)),
    };
    save("bodies.md", &text)?;
    save("exceptions.md", &report::exceptions(&records))?;
    tell(&format!(
        "the results are in {}",
        wanted.out.join("bodies.md").display()
    ));
    println!("{}", report::checks(&records));
    Ok(records
        .iter()
        .all(|r| report::state(r) != report::State::Open))
}

pub fn read(path: &Path) -> Result<Vec<Record>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}
