//! Profile slugs and mod IDs that are safe as file names on every system.

/// The longest slug, in bytes.
pub const MAX_LEN: usize = 64;

/// Names that Windows keeps for devices. A file with one of them as its
/// name, with any extension, cannot be made there.
const RESERVED: [&str; 22] = [
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// Whether Windows keeps `name` for a device. The part before the first dot
/// decides, in any case, so `con`, `NUL.txt` and `aux.fix` are all kept.
pub fn reserved(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").trim_end();
    RESERVED
        .iter()
        .any(|reserved| reserved.eq_ignore_ascii_case(stem))
}

/// `text` without a leading or trailing `-` or `.`, cut to at most `most`
/// bytes. Every character of a slug is ASCII, so a byte is a character.
fn clip(text: &str, most: usize) -> String {
    text.trim_matches(['-', '.'])
        .chars()
        .take(most)
        .collect::<String>()
        .trim_end_matches(['-', '.'])
        .to_string()
}

/// A slug made from `title`. It has only lower-case ASCII letters, digits,
/// `.`, `-` and `_`. Every other run of characters becomes one `-`. It never
/// starts or ends with `-` or `.`, it is at most 64 bytes long, and it is
/// never a Windows device name. An empty result becomes `fallback`.
pub fn slug(title: &str, fallback: &str) -> String {
    let mut out = String::new();
    for ch in title.chars() {
        let ch = ch.to_ascii_lowercase();
        if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_') {
            out.push(ch);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let mut out = clip(&out, MAX_LEN);
    if out.is_empty() {
        out = fallback.to_string();
    }
    if reserved(&out) {
        let stem = out.split('.').next().unwrap_or("").len();
        out.insert(stem, '_');
        // The extra byte can make the slug one byte too long.
        out = clip(&out, MAX_LEN);
    }
    out
}

/// The slug `base` with `-<suffix>` added. The base is cut so that the
/// whole slug still fits in 64 bytes.
pub fn with_suffix(base: &str, suffix: &str) -> String {
    let room = MAX_LEN.saturating_sub(suffix.len() + 1);
    format!("{}-{suffix}", clip(base, room))
}

/// Whether `text` is already a slug, so that it can name a file as it is.
pub fn is_slug(text: &str) -> bool {
    !text.is_empty() && slug(text, "") == text
}

/// The slug that `path` names, when it is a bare slug: one word that is a
/// slug, such as `default-tsl` or `tslrcm-1.8.6`, and that is no file here.
/// A slug may have dots, so a dot does not make it a file name. A name that
/// ends in `.toml` is always a file name.
pub fn named_by(path: &std::path::Path) -> Option<String> {
    let text = path.to_str()?;
    let bare = path.components().count() == 1
        && is_slug(text)
        && !text.ends_with(".toml")
        && !path.exists();
    bare.then(|| text.to_string())
}
