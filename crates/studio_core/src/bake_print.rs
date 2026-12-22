//! The texts of a mod's files as a bake that stays open for its area (`kjk
//! detail-bake --serve`) compares them, to tell whether it must open the
//! install and the module again before a request.

/// The text of an area file (`areas/<module>.toml` in a mod) as a bake
/// that stays open compares it, without its placed lights (`[[light]]`).
/// The bake takes the lights from each request's dump of them, so a lamp's
/// edit needs nothing else made again. It is empty where the file holds
/// nothing else but its schema and its module, as a file that kjk Studio
/// writes for a first lamp does. `None` where the text is not TOML.
pub fn area_file_print(text: &str) -> Option<String> {
    let mut document = text.parse::<toml_edit::DocumentMut>().ok()?;
    document.remove("light");
    let holds_more = (document.iter()).any(|(key, _)| key != "schema_version" && key != "module");
    Some(match holds_more {
        true => document.to_string(),
        false => String::new(),
    })
}

/// The text of a mod's `mod.toml` as a bake that stays open compares it,
/// without its `[capabilities]` table. kjk Studio sets the capabilities
/// from the files the mod holds, such as `areas` with its first area file,
/// and a mod whose capabilities do not match its files is refused when it
/// loads. The files themselves are compared, so the table adds nothing.
/// `None` where the text is not TOML.
pub fn manifest_print(text: &str) -> Option<String> {
    let mut document = text.parse::<toml_edit::DocumentMut>().ok()?;
    document.remove("capabilities");
    Some(document.to_string())
}
