use fmt_odyssey::ResType;
use fmt_odyssey::erf::{ErfKind, write as erf_write};
use fmt_odyssey::rim::{Rim, write as rim_write};
use fmt_odyssey::ssf::Ssf;
use fmt_odyssey::tlk::{
    SOUND_LENGTH_PRESENT, SOUND_PRESENT, TEXT_PRESENT, Tlk, TlkEntry, unbraced,
};
use std::collections::BTreeMap;

#[test]
fn tlk_write_and_append_roundtrip() {
    approved_tests::init_stage_plugins();
    let mut tlk = Tlk {
        language: 0,
        entries: vec![
            TlkEntry {
                flags: TEXT_PRESENT,
                sound: String::new(),
                volume_variance: 0,
                pitch_variance: 0,
                text: b"{dev note}Crystal, Rubat".to_vec(),
                sound_length: 0,
            },
            TlkEntry {
                flags: SOUND_PRESENT | SOUND_LENGTH_PRESENT,
                sound: "V_Sound01".to_string(),
                volume_variance: 2,
                pitch_variance: 3,
                text: Vec::new(),
                sound_length: 1.5f32.to_bits(),
            },
            TlkEntry {
                flags: TEXT_PRESENT | SOUND_PRESENT,
                sound: "vo_test".to_string(),
                volume_variance: 1,
                pitch_variance: 0,
                text: b"Force Crush".to_vec(),
                sound_length: 0,
            },
        ],
        lent: BTreeMap::new(),
    };

    let appended_idx = tlk.append(TlkEntry {
        flags: TEXT_PRESENT,
        sound: String::new(),
        volume_variance: 0,
        pitch_variance: 0,
        text: b"Appended Line".to_vec(),
        sound_length: 0,
    });
    assert_eq!(appended_idx, 3);

    let bytes_a = tlk.write().expect("Tlk::write succeeds");
    let bytes_b = tlk.write().expect("deterministic Tlk::write");
    assert_eq!(bytes_a, bytes_b, "Tlk::write must be deterministic");

    let parsed = Tlk::parse(&bytes_a).expect("Tlk::parse roundtrip");
    assert_eq!(parsed.language, 0);
    assert_eq!(parsed.entries.len(), 4);
    assert_eq!(parsed.text(0), Some(b"{dev note}Crystal, Rubat".as_slice()));
    assert_eq!(unbraced(parsed.text(0).unwrap()), b"Crystal, Rubat");
    assert_eq!(parsed.text(1), None);
    assert_eq!(parsed.entries[1].sound, "v_sound01");
    assert_eq!(parsed.entries[1].volume_variance, 2);
    assert_eq!(parsed.entries[1].pitch_variance, 3);
    assert_eq!(parsed.entries[1].sound_length, 1.5f32.to_bits());
    assert_eq!(parsed.text(2), Some(b"Force Crush".as_slice()));
    assert_eq!(parsed.text(3), Some(b"Appended Line".as_slice()));

    tlk.entries[1].sound = "v_sound01".to_string();
    assert_eq!(parsed, tlk);
}

#[test]
fn tlk_write_rejects_invalid_sound_resref() {
    approved_tests::init_stage_plugins();
    let make_tlk = |sound: &str| Tlk {
        language: 0,
        entries: vec![TlkEntry {
            flags: SOUND_PRESENT,
            sound: sound.to_string(),
            volume_variance: 0,
            pitch_variance: 0,
            text: Vec::new(),
            sound_length: 0,
        }],
        lent: BTreeMap::new(),
    };

    // Exact 16 ASCII bytes and empty string are valid.
    assert!(make_tlk("").write().is_ok());
    assert!(make_tlk("sound_16_chars_x").write().is_ok());

    // >16 bytes, non-ASCII, and embedded NUL are rejected.
    assert!(make_tlk("vo_extremely_long1").write().is_err());
    assert!(make_tlk("café_sound").write().is_err());
    assert!(make_tlk("bad\0sound").write().is_err());
}

#[test]
fn rim_write_roundtrip_and_validation() {
    approved_tests::init_stage_plugins();
    let area = b"ARE V3.2".to_vec();
    let script = b"NCS V1.0\x42\x00\x00\x00\x00\x08\x20\x00".to_vec();
    let creature = vec![0x47, 0x46, 0x46, 0x20, 1, 2, 3, 4];

    let resources = vec![
        ("m01aa".to_string(), ResType::ARE, area.clone()),
        ("K_Enter_Mod".to_string(), ResType::NCS, script.clone()),
        ("n_comm01".to_string(), ResType::UTC, creature.clone()),
    ];

    let bytes_a = rim_write(&resources).expect("rim::write succeeds");
    let bytes_b = rim_write(&resources).expect("deterministic rim::write");
    assert_eq!(bytes_a, bytes_b);

    let table_end = Rim::table_end(&bytes_a).expect("Rim::table_end");
    let parsed = Rim::parse(&bytes_a[..table_end]).expect("Rim::parse from table_end");
    assert_eq!(parsed.entries.len(), 3);

    let read_entry = |idx: usize| {
        let e = &parsed.entries[idx];
        let s = e.offset as usize;
        &bytes_a[s..s + e.size as usize]
    };
    assert_eq!(parsed.entries[0].resref, "m01aa");
    assert_eq!(parsed.entries[0].restype, ResType::ARE);
    assert_eq!(read_entry(0), area.as_slice());

    assert_eq!(parsed.entries[1].resref, "k_enter_mod");
    assert_eq!(parsed.entries[1].restype, ResType::NCS);
    assert_eq!(read_entry(1), script.as_slice());

    assert_eq!(parsed.entries[2].resref, "n_comm01");
    assert_eq!(parsed.entries[2].restype, ResType::UTC);
    assert_eq!(read_entry(2), creature.as_slice());

    // Empty RIM archive works cleanly.
    let empty_bytes = rim_write(&[]).expect("empty rim::write");
    let empty_parsed = Rim::parse(&empty_bytes).expect("empty Rim::parse");
    assert!(empty_parsed.entries.is_empty());

    // Validation errors: empty, NUL, >16, non-ASCII, restype > u16, duplicate.
    for invalid in [
        (String::new(), ResType::UTC, vec![]),
        ("bad\0name".to_string(), ResType::UTC, vec![]),
        ("too_long_for_resref".to_string(), ResType::UTC, vec![]),
        ("café".to_string(), ResType::UTC, vec![]),
        ("valid_name".to_string(), ResType(0x1_0000), vec![]),
    ] {
        assert!(
            rim_write(std::slice::from_ref(&invalid)).is_err(),
            "rim::write must reject {invalid:?}"
        );
        assert!(
            erf_write(ErfKind::Mod, std::slice::from_ref(&invalid)).is_err(),
            "erf::write must reject {invalid:?}"
        );
    }
    assert!(
        rim_write(&[
            ("Dup".to_string(), ResType::UTC, vec![1]),
            ("dup".to_string(), ResType::UTC, vec![2]),
        ])
        .is_err()
    );
}

#[test]
fn ssf_write_roundtrip() {
    approved_tests::init_stage_plugins();
    let mut strrefs = vec![u32::MAX; 28];
    strrefs[0] = 1234;
    strrefs[27] = 56789;
    let ssf = Ssf {
        offset: 12,
        strrefs,
    };
    let bytes = ssf.write();
    let parsed = Ssf::parse(&bytes).expect("Ssf::parse roundtrip");
    assert_eq!(parsed, ssf);
}
