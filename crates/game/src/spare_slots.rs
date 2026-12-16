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
