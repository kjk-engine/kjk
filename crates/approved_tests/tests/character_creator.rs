//! The character creator of Studio (`kjk_studio::creator`), with `--features
//! rig`: the slider bank, the guards, hair, skin, the character file, undo,
//! random faces, repro lines and the names of a bake.

use kjk_studio::creator_probes;

#[test]
fn bank_version_two_is_read() {
    creator_probes::bank_version_two_is_read();
}

#[test]
fn damaged_banks_are_refused() {
    creator_probes::damaged_banks_are_refused();
}

#[test]
fn sums_match_a_plain_sum() {
    creator_probes::sums_match_a_plain_sum();
}

#[test]
fn one_slider_adds_one_channel() {
    creator_probes::one_slider_adds_one_channel();
}

#[test]
fn guards_add_what_the_lowest_row_lacks() {
    creator_probes::guards_add_what_the_lowest_row_lacks();
}

#[test]
fn regions_take_their_own_faces() {
    creator_probes::regions_take_their_own_faces();
}

#[test]
fn face_file_follows_the_sliders() {
    creator_probes::face_file_follows_the_sliders();
}

#[test]
fn hair_follows_controls_and_skin() {
    creator_probes::hair_follows_controls_and_skin();
}

#[test]
fn beard_follows_its_own_bones() {
    creator_probes::beard_follows_its_own_bones();
}

#[test]
fn beard_paints_the_skin_below_it() {
    creator_probes::beard_paints_the_skin_below_it();
}

#[test]
fn skin_mix_follows_the_recipe() {
    creator_probes::skin_mix_follows_the_recipe();
}

#[test]
fn character_file_keeps_everything() {
    creator_probes::character_file_keeps_everything();
}

#[test]
fn undo_and_redo() {
    creator_probes::undo_and_redo();
}

#[test]
fn random_faces_repeat() {
    creator_probes::random_faces_repeat();
}

#[test]
fn repro_line_gives_the_character_back() {
    creator_probes::repro_line_gives_the_character_back();
}

#[test]
fn bake_names() {
    creator_probes::bake_names();
}

#[test]
#[ignore = "reads the banks and pictures of this computer; run by hand with KJK_CREATOR_REFERENCE, the folder that tools/creator_reference.py wrote"]
fn matches_the_python_tools() {
    let dir = std::env::var_os("KJK_CREATOR_REFERENCE").expect("KJK_CREATOR_REFERENCE");
    creator_probes::matches_the_python_tools(std::path::Path::new(&dir));
}
