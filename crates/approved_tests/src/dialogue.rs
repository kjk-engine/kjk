//! Dialogues that tests put together, without a file of the games.

use fmt_odyssey::dlg::{Call, Dlg, Kind, Link, Node, NodeFade};
use fmt_odyssey::gff::LocString;

/// A line with the voice file `vo` and the text number `strref`.
pub fn line(vo: &str, strref: u32) -> Node {
    Node {
        text: LocString {
            strref,
            strings: Vec::new(),
        },
        speaker: String::new(),
        listener: String::new(),
        script: Call::default(),
        script2: Call::default(),
        vo: vo.to_string(),
        sound: String::new(),
        delay: None,
        wait_flags: 0,
        camera_angle: 0,
        camera_id: -1,
        camera_animation: 0,
        camera_fov: 0.0,
        cam_height: 0.0,
        target_height: 0.0,
        cam_vid_effect: -1,
        fade: NodeFade::default(),
        quest: String::new(),
        quest_entry: 0,
        plot_index: -1,
        plot_xp: 0.0,
        anims: Vec::new(),
        unskippable: false,
        alien_race: 0,
        emotion: 0,
        links: Vec::new(),
    }
}

/// A link that is always taken.
pub fn link(index: u32) -> Link {
    Link {
        index,
        active: Call::default(),
        active2: Call::default(),
        logic: 0,
        not: false,
        not2: false,
        is_child: false,
    }
}

/// A dialogue that starts with the first of `entries`.
pub fn dialogue(entries: Vec<Node>, replies: Vec<Node>) -> Dlg {
    Dlg {
        entries,
        replies,
        starts: vec![link(0)],
        kind: Kind::Cinematic,
        computer: 0,
        skippable: true,
        on_end: String::new(),
        on_abort: String::new(),
        camera_model: String::new(),
        animated_cut: false,
        old_hit_check: false,
        unequip_items: false,
        unequip_headgear: false,
        stunts: Vec::new(),
        alien_race_owner: 0,
        ambient_track: String::new(),
    }
}
