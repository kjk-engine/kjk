//! Writes a character as files for the game.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use asset_odyssey::model::file_name;
use vfs::resolver::Resolver;

use super::bank::{Bank, BankSum, Side};
use super::file::{self, Person};
use super::hair::{Style, StyleKind};
use super::look::Library;
use super::pictures::Painter;
use super::regions::Regions;
use super::{Creator, glb, model, weigh};
use crate::character::CharacterState;
use crate::state::EditorState;

/// The names of the files that a bake writes. An empty name is the one that
/// `Names::of` gives.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Names {
    /// The mod folder. An empty text is the mod that is open.
    pub(super) folder: String,
    pub(super) body: String,
    pub(super) head: String,
    /// The start of the names of the textures.
    pub(super) textures: String,
}

/// The words before the values of a bake command.
const KEYS: [&str; 4] = ["folder", "body", "head", "tex"];

impl Names {
    /// The names for a character without others.
    pub(super) fn of(id: &str) -> Self {
        let cut = |most: usize| id.get(..most.min(id.len())).unwrap_or(id);
        Self {
            folder: String::new(),
            body: format!("{}b", cut(10)),
            head: format!("{}h", cut(10)),
            textures: cut(10).to_string(),
        }
    }

    fn parts(&mut self) -> [&mut String; 4] {
        [
            &mut self.folder,
            &mut self.body,
            &mut self.head,
            &mut self.textures,
        ]
    }

    /// The command that bakes a character with these names.
    pub(super) fn words(&self, id: &str) -> Vec<String> {
        let mut words = vec!["bake".to_string(), id.to_string()];
        let mut names = self.clone();
        for (key, value) in KEYS.iter().zip(names.parts()) {
            if !value.trim().is_empty() {
                words.push(format!("{key}={}", value.trim()));
            }
        }
        words
    }

    /// Reads the words after the character's name. A folder may have spaces.
    pub(super) fn read(id: &str, words: &[&str]) -> Result<Self, String> {
        let mut names = Self::default();
        let mut last = 0;
        for word in words {
            let key = word.split_once('=').and_then(|(key, value)| {
                Some((KEYS.iter().position(|known| *known == key)?, value))
            });
            let part = &mut names.parts();
            match key {
                Some((at, value)) => {
                    last = at;
                    value.clone_into(part[at]);
                }
                None => {
                    if !part[last].is_empty() {
                        part[last].push(' ');
                    }
                    part[last].push_str(word);
                }
            }
        }
        let mut plain = Self::of(id);
        for (name, plain) in names.parts().into_iter().zip(plain.parts()) {
            if name.is_empty() {
                name.clone_from(plain);
            }
            if plain.is_empty() {
                continue;
            }
            *name = name.to_ascii_lowercase();
        }
        for (what, name, most) in [
            ("body", &names.body, 11),
            ("head", &names.head, 11),
            ("texture", &names.textures, 10),
        ] {
            let good =
                (name.bytes()).all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
            if !good || name.len() > most {
                return Err(format!(
                    "\"{name}\" cannot be the {what} name. It must have at most {most} small \
                     letters, digits and underscores."
                ));
            }
        }
        if names.body == names.head {
            return Err("The body and the head need two different names.".into());
        }
        Ok(names)
    }
}

/// What a finished bake wrote.
#[derive(Debug, Clone, Default)]
pub(crate) struct Report {
    pub(crate) folder: PathBuf,
    pub(crate) files: Vec<String>,
    pub(crate) seconds: f32,
    pub(crate) notes: Vec<String>,
}

impl Report {
    pub(crate) fn text(&self) -> String {
        let mut text = format!(
            "Wrote {} files into {} in {:.1} seconds.",
            self.files.len(),
            self.folder.display(),
            self.seconds
        );
        for note in &self.notes {
            text.push(' ');
            text.push_str(note);
        }
        text
    }
}

/// A bake that runs on its own thread.
pub(crate) struct Running {
    done: Mutex<Receiver<Result<Report, String>>>,
}

impl Creator {
    /// Takes the result of a bake that has finished.
    pub(super) fn end_bake(&mut self) -> Option<Result<Report, String>> {
        let running = self.bake.as_ref()?;
        let done = running.done.lock().unwrap_or_else(PoisonError::into_inner);
        let result = match done.try_recv() {
            Ok(result) => result,
            Err(std::sync::mpsc::TryRecvError::Empty) => return None,
            Err(_) => Err("The bake stopped before it was finished.".into()),
        };
        drop(done);
        self.bake = None;
        self.baked = Some(result.clone());
        Some(result)
    }
}

/// Everything that a bake needs, so that the character can be changed while it
/// runs.
struct Order {
    names: Names,
    folder: PathBuf,
    person: Person,
    bank: Arc<Bank>,
    regions: Arc<Regions>,
    weights: Vec<f32>,
    clothes: model::Clothes,
    library: Library,
    /// The files of the hair and the beard that are worn.
    styles: Vec<PathBuf>,
    resolver: Resolver,
    /// The models that the character is made from.
    body: String,
    head: String,
}

/// Starts to write the edited character. `words` are the words after the
/// character's name.
pub(super) fn start(
    id: &str,
    words: &[&str],
    state: &mut EditorState,
    cs: &mut CharacterState,
) -> Result<String, String> {
    if !file::good_id(id) {
        return Err(format!(
            "\"{id}\" cannot be a character's name. Use 1 to 32 small letters, digits and \
             underscores."
        ));
    }
    let names = Names::read(id, words)?;
    if state.from_link && !names.folder.is_empty() {
        return Err("An AI bakes a character only into the open mod.".into());
    }
    let creator = &mut cs.creator;
    if creator.bake.is_some() {
        return Err("Another bake is still running.".into());
    }
    let folder = creator.folder(&names.folder)?;
    let rig = creator.rig.as_ref().ok_or("No character is loaded.")?;
    let body = rig
        .body
        .as_ref()
        .ok_or("The slider bank does not fit the body.")?;
    // A body that was put together has a key behind the name of its file.
    let (body, head) = (
        file_name(&body.bound.base.name),
        file_name(&rig.head.bound.base.name),
    );
    if [body, head]
        .iter()
        .any(|old| old.eq_ignore_ascii_case(&names.body) || old.eq_ignore_ascii_case(&names.head))
        && creator.mod_dir().is_some_and(|own| own == folder)
    {
        return Err(format!(
            "{body} and {head} are the plain models that every character is made from. Choose \
             other names, or another folder."
        ));
    }
    let mut person = creator.person().clone();
    id.clone_into(&mut person.id);
    let mut weights = Vec::new();
    let shown = creator.shown();
    weigh(&rig.bank, &shown, &mut weights);
    let clothes = model::Clothes {
        asked: rig.dressed.asked.clone(),
        body: rig.dressed.body.clone(),
        outfits: (rig.dressed.outfits.iter())
            .map(|(loaded, _)| Arc::clone(loaded))
            .collect(),
        hat: rig.dressed.hat.as_ref().map(|(hat, _)| Arc::clone(hat)),
    };
    let order = Order {
        body: body.to_ascii_lowercase(),
        head: head.to_ascii_lowercase(),
        bank: Arc::clone(&rig.bank),
        regions: Arc::clone(&rig.regions),
        weights,
        library: creator.library.clone(),
        clothes,
        styles: (StyleKind::ALL.iter())
            .filter_map(|kind| {
                (creator.styles.iter().chain(&creator.pressed))
                    .find(|style| style.id == *shown.look.style(*kind))
            })
            .map(|style| style.path.clone())
            .collect(),
        resolver: state.setup.resolver.clone(),
        folder,
        names,
        person,
    };
    let text = format!(
        "The bake of {id} into {} has started: body {}, head {}.",
        order.folder.display(),
        order.names.body,
        order.names.head
    );
    let (send, done) = channel();
    std::thread::Builder::new()
        .name("character bake".into())
        .spawn(move || {
            let _ = send.send(order.run());
        })
        .map_err(|e| format!("The bake could not start. {e}"))?;
    creator.bake = Some(Running {
        done: Mutex::new(done),
    });
    creator.baked = None;
    Ok(text)
}

impl Creator {
    /// The folder that a bake writes into. A name without a drive or a slash
    /// at its start is a mod beside the one that is open.
    fn folder(&self, name: &str) -> Result<PathBuf, String> {
        let own = self.mod_dir().ok_or("No mod folder is open.")?;
        let name = Path::new(name.trim());
        if name.as_os_str().is_empty() {
            return Ok(own.to_path_buf());
        }
        Ok(own.parent().unwrap_or(own).join(name))
    }
}

impl Order {
    fn run(&self) -> Result<Report, String> {
        let start = Instant::now();
        let mut report = Report {
            folder: self.folder.clone(),
            ..Report::default()
        };
        let mut sum = BankSum::new(&self.bank, Arc::clone(&self.regions));
        sum.set(&self.bank, &self.weights);
        let styles = (self.styles.iter())
            .map(|path| Ok([Style::read_level(path, 0)?, Style::read_level(path, 1)?]))
            .collect::<Result<Vec<_>, String>>()?;
        let painter = Painter {
            resolver: &self.resolver,
            library: &self.library,
            person: &self.person,
            body: &self.body,
            styles: (styles.iter())
                .map(|[style, _]| (style.kind, style.texture.as_str()))
                .collect(),
            new_body: &self.names.body,
            start: &self.names.textures,
        };
        let used = Mutex::new(BTreeSet::new());
        let texture = |old: &str| {
            let mut used = used.lock().unwrap_or_else(PoisonError::into_inner);
            used.insert(old.to_string());
            painter.name(old)
        };
        let make = |side: Side| {
            let is_head = side == Side::Head;
            let order = model::Order {
                resolver: &self.resolver,
                bank: &self.bank,
                sum: &sum,
                weights: &self.weights,
                clothes: &self.clothes,
                side,
                from: if is_head { &self.head } else { &self.body },
                name: if is_head {
                    &self.names.head
                } else {
                    &self.names.body
                },
                styles: if is_head { &styles } else { &[] },
                texture: &texture,
            };
            let mut notes = Vec::new();
            order.make(&mut notes).map(|made| (made, notes))
        };
        let (body, head) = std::thread::scope(|scope| {
            let body = scope.spawn(|| make(Side::Body));
            let head = make(Side::Head);
            let body = body
                .join()
                .unwrap_or_else(|_| Err("The body was not made.".into()));
            (body, head)
        });
        let ((body, notes), (head, more)) = (body?, head?);
        report.notes.extend(notes.into_iter().chain(more));

        let files = self.folder.join("override");
        for made in body.iter().chain(&head) {
            let path = files.join(format!("{}.mdl", made.name));
            let mdx = path.with_extension("mdx");
            odyssey_mdl::write_mdl_mdx_atomic(&path, &mdx, &made.mdl, &made.mdx)?;
            report
                .files
                .extend(["mdl", "mdx"].map(|e| format!("override/{}.{e}", made.name)));
        }
        let used = used.into_inner().unwrap_or_else(PoisonError::into_inner);
        let mut painted = painter.paint(&used, &files)?;
        painted.extend(painter.clothes(&used, &files)?);
        (report.files).extend(painted.into_iter().map(|file| format!("override/{file}")));
        self.write_settings(&sum, &mut report)?;
        if !self.clothes.asked.equipment.is_empty() {
            report.notes.push(
                "The equipment is in the character's file and not in the models, because the game \
                 hangs objects on a character itself."
                    .into(),
            );
        }

        let id = &self.person.id;
        let skin = painter.name(&format!("{}01", self.body));
        let start_of = &self.names.textures;
        let glb = glb::write(id, &body[0].ir, &head[0].ir, &files, &skin, start_of)?;
        self.write(&format!("characters/{id}.glb"), &glb, &mut report)?;
        let text = file::to_text(&self.person)?;
        self.write(
            &format!("characters/{id}.json"),
            text.as_bytes(),
            &mut report,
        )?;
        report.seconds = start.elapsed().as_secs_f32();
        Ok(report)
    }

    fn write(&self, name: &str, bytes: &[u8], report: &mut Report) -> Result<(), String> {
        odyssey_mdl::write_file_atomic(&self.folder.join(name), bytes)?;
        report.files.push(name.into());
        Ok(())
    }

    /// Writes the face file of the head, and the settings of both models.
    fn write_settings(&self, sum: &BankSum, report: &mut Report) -> Result<(), String> {
        let own = |name: &str, ending: &str| {
            let (_, bytes) = self.resolver.mod_file(&format!("models/{name}.{ending}"))?;
            bytes.ok()
        };
        for (old, new) in [
            (&self.body, &self.names.body),
            (&self.head, &self.names.head),
        ] {
            if let Some(bytes) = own(old, "toml") {
                self.write(&format!("models/{new}.toml"), &bytes, report)?;
            }
        }
        let Some(bytes) = own(&self.head, "kjkface") else {
            report.notes.push("The plain head has no face file.".into());
            return Ok(());
        };
        let failed = |e: String| format!("The face file could not be written. {e}");
        let base = kjk_game::face_rig::file::parse(&bytes).map_err(|e| failed(e.to_string()))?;
        let face = sum.face_file(&self.bank, &base);
        let rows = face.rows();
        let lines = |columns: &[f32]| -> Vec<Vec<f32>> {
            (0..rows)
                .map(|row| {
                    columns
                        .iter()
                        .skip(row)
                        .step_by(rows.max(1))
                        .copied()
                        .collect()
                })
                .collect()
        };
        let mut text: serde_json::Value =
            serde_json::from_slice(&bytes).map_err(|e| failed(e.to_string()))?;
        text["follow"] = short(&lines(&face.follow));
        text["control"] = short(&lines(&face.control));
        text["larger"] = face.larger.into();
        let text = serde_json::to_vec(&text).map_err(|e| failed(e.to_string()))?;
        kjk_game::face_rig::file::parse(&text).map_err(|e| failed(e.to_string()))?;
        self.write(
            &format!("models/{}.kjkface", self.names.head),
            &text,
            report,
        )
    }
}

/// Rows of numbers with seven decimals, which is a ten thousandth of a
/// millimetre. More decimals only make the file longer.
fn short(rows: &[Vec<f32>]) -> serde_json::Value {
    let number = |x: &f32| serde_json::Value::from((f64::from(*x) * 1e7).round() / 1e7);
    let row = |row: &Vec<f32>| serde_json::Value::Array(row.iter().map(number).collect());
    serde_json::Value::Array(rows.iter().map(row).collect())
}
