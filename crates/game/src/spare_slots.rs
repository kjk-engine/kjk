/// The spare slots of the look-dev build that the shader file `file` names
/// (docs/MAIN-SHADER.md, "Spare slots"): the module `kjk::lookdev` of the
/// spare values and textures, a spare switch (`LOOKDEV_` and a name), or
/// the look-dev bindings, which `odyssey_bindings.wesl` alone declares.
/// Comments count too. A shipped shader may name none of them.
pub fn spare_slots_in(file: &str, source: &str) -> Vec<&'static str> {
    let mut found = Vec::new();
    let mut names = vec!["kjk::lookdev", "LOOKDEV_"];
    if file != "odyssey_bindings.wesl" {
        names.extend(["lookdev_values", "lookdev_texture_", "lookdev_sampler"]);
    }
    for name in names {
        if source.contains(name) {
            found.push(name);
        }
    }
    found
}

/// The names `spare_slots_in` refuses in a shader of a rendering system in
/// a crate of its own, which never declares the look-dev bindings.
#[allow(dead_code)] // `build.rs` includes this file and checks the game's shaders only.
const SYSTEM_SPARE_SLOTS: [&str; 5] = [
    "kjk::lookdev",
    "LOOKDEV_",
    "lookdev_values",
    "lookdev_texture_",
    "lookdev_sampler",
];

/// Whether `source` names a spare slot of the look-dev build, as
/// `spare_slots_in` finds them in a system's shader. `system_shader!`
/// checks the text it builds into the program with it while the system's
/// crate compiles, so a players' build fails on such a shader.
#[allow(dead_code)] // `build.rs` includes this file and checks the game's shaders only.
pub const fn names_spare_slot(source: &str) -> bool {
    let text = source.as_bytes();
    let mut n = 0;
    while n < SYSTEM_SPARE_SLOTS.len() {
        let name = SYSTEM_SPARE_SLOTS[n].as_bytes();
        let mut at = 0;
        while at + name.len() <= text.len() {
            let mut k = 0;
            while k < name.len() && text[at + k] == name[k] {
                k += 1;
            }
            if k == name.len() {
                return true;
            }
            at += 1;
        }
        n += 1;
    }
    false
}
