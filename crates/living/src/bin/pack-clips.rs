//! Binds a folder of clips (`tools/life_clips`, `Clip.export`) into a mod's
//! `living/clips.bin`: `pack-clips FOLDER OUT [NAME...]`. Each clip NAME is
//! bound a second time as `NAME_over`, on the upper body alone, for those
//! who walk on meanwhile.

use std::path::Path;

use living::book::{Book, Page};
use serde_json::Value;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = match args.as_slice() {
        [from, out, over @ ..] => pack(Path::new(from), Path::new(out), over),
        _ => Err("usage: pack-clips FOLDER OUT [NAME...]".into()),
    };
    if let Err(why) = done {
        eprintln!("{why}");
        std::process::exit(1);
    }
}

fn pack(from: &Path, out: &Path, over: &[String]) -> Result<(), String> {
    let mut pages = Vec::new();
    let files = std::fs::read_dir(from).map_err(|why| format!("{}: {why}", from.display()))?;
    for path in files.flatten().map(|file| file.path()) {
        if path.extension().is_none_or(|kind| kind != "json") {
            continue;
        }
        let read = || -> Result<Value, String> {
            let text = std::fs::read_to_string(&path).map_err(|why| why.to_string())?;
            serde_json::from_str(&text).map_err(|why| why.to_string())
        };
        let mut clip = read().map_err(|why| format!("{}: {why}", path.display()))?;
        let own = Page::of(&clip).ok_or_else(|| format!("{}: not a clip", path.display()))?;
        if over.contains(&own.entry.name) {
            clip["name"] = format!("{}_over", own.entry.name).into();
            clip["upper"] = true.into();
            pages.extend(Page::of(&clip));
        }
        pages.push(own);
    }
    let count = pages.len();
    let file = Book::bind(pages);
    Book::read(&file)?;
    if let Some(folder) = out.parent() {
        std::fs::create_dir_all(folder).map_err(|why| why.to_string())?;
    }
    std::fs::write(out, &file).map_err(|why| format!("{}: {why}", out.display()))?;
    println!("{count} clips, {} KB", file.len() / 1024);
    Ok(())
}
