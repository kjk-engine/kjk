//! kjk's own types of design token, which the W3C format has no type for
//! (docs/UI-LAYOUTS.md, "Design tokens"). Each is a group of
//! `data/ui/tokens.json` whose tokens carry an extension of that name. A
//! token's `$value` is the name of the KOTOR resource it stands for, as a
//! font token's is. The build script and `layout_files::Tokens` both read
//! the tokens through this file, so a token is checked the same way in both.

/// A group of kjk's own type, and the extension each of its tokens carries.
pub const TYPES: [(&str, &str); 3] = [
    ("texture", "com.kjk.texture"),
    ("border", "com.kjk.nineSlice"),
    ("sound", "com.kjk.sound"),
];

/// A token of one of kjk's own types, as its extension gives it.
#[derive(Debug, Clone, PartialEq)]
pub enum Token {
    /// A texture, by its name.
    Texture(String),
    /// A nine-slice border: the texture of its corners, the texture of its
    /// edges, and how wide the corner and edge art is, in layout pixels.
    NineSlice {
        corner: String,
        edge: String,
        width: i32,
    },
    /// A sound, by its name.
    Sound(String),
}

/// The token `name` of the group `group`, read and checked. Its extension
/// must hold every field of its type, each name must be a KOTOR resource
/// name, and the token's `$value` must be the name its extension holds (the
/// edge's, for a border).
pub fn read(group: &str, name: &str, token: &serde_json::Value) -> Result<Token, String> {
    let (_, extension) = TYPES
        .iter()
        .find(|(each, _)| *each == group)
        .ok_or(format!("{name}: {group} is not one of kjk's own types"))?;
    let fields = &token["$extensions"][*extension];
    if !fields.is_object() {
        return Err(format!(
            "{name}: a {group} token holds its fields in `{extension}`"
        ));
    }
    let resource = |field: &str| -> Result<String, String> {
        let value = fields[field]
            .as_str()
            .ok_or(format!("{name}: `{extension}` has no `{field}`"))?;
        match is_resource(value) {
            true => Ok(value.to_string()),
            false => Err(format!(
                "{name}: {value:?} is not a resource name, which is 1 to 16 lower case letters, digits and _"
            )),
        }
    };
    let (typed, shown) = match group {
        "texture" => {
            let texture = resource("texture")?;
            (Token::Texture(texture.clone()), texture)
        }
        "border" => {
            let (corner, edge) = (resource("corner")?, resource("edge")?);
            let width = fields["width"]
                .as_i64()
                .filter(|width| (1..=256).contains(width))
                .ok_or(format!(
                    "{name}: a border's `width` is a whole number from 1 to 256"
                ))?;
            let width = width as i32;
            (
                Token::NineSlice {
                    corner,
                    edge: edge.clone(),
                    width,
                },
                edge,
            )
        }
        _ => {
            let sound = resource("sound")?;
            (Token::Sound(sound.clone()), sound)
        }
    };
    match token["$value"].as_str() == Some(shown.as_str()) {
        true => Ok(typed),
        false => Err(format!(
            "{name}: its `$value` is {shown:?}, as `{extension}` gives it"
        )),
    }
}

/// Whether `name` is a KOTOR resource name as kjk writes one.
fn is_resource(name: &str) -> bool {
    (1..=16).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

/// Every token of kjk's own types in the tokens file `json`, with its group
/// and its name in the group, read and checked.
pub fn all(json: &serde_json::Value) -> Result<Vec<(&'static str, String, Token)>, String> {
    let mut tokens = Vec::new();
    for (group, _) in TYPES {
        let Some(map) = json[group].as_object() else {
            continue;
        };
        for (key, token) in map.iter().filter(|(key, _)| !key.starts_with('$')) {
            let name = format!("{group}.{key}");
            tokens.push((group, key.clone(), read(group, &name, token)?));
        }
    }
    Ok(tokens)
}
