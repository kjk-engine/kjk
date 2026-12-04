//! Creature template portraits across modules (`GuiAssets::portrait_of`,
//! `GuiAssets::appearance_of`, `GuiAssets::armour_of`,
//! `GuiAssets::template_name`) and dark-side portrait fallback (`GuiAssets::portrait`).

use std::sync::Arc;

use fmt_odyssey::ResType;
use fmt_odyssey::gff::{Gff, GffField, GffStruct, GffValue, LocString};
use fmt_odyssey::twoda::TwoDa;
use vfs::resolver::{Resolver, TextureQuality};
use vfs::{DirIndex, Game, Install};

use super::{Check, check, expect};
use crate::assets::GuiAssets;

pub(super) fn all() -> Vec<Check> {
    vec![check(
        "module_creature_portrait",
        module_creature_portrait(),
    )]
}

fn rim(entries: &[(&str, ResType, &[u8])]) -> Vec<u8> {
    let header_len = 20usize;
    let record_len = 32usize;
    let table_offset = header_len;
    let mut data_offset = table_offset + entries.len() * record_len;
    let mut out = Vec::with_capacity(data_offset);
    out.extend_from_slice(b"RIM V1.0");
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    out.extend_from_slice(&(table_offset as u32).to_le_bytes());
    for (id, (resref, restype, data)) in entries.iter().enumerate() {
        let mut name = [0u8; 16];
        let bytes = resref.as_bytes();
        let copy_len = bytes.len().min(16);
        name[..copy_len].copy_from_slice(&bytes[..copy_len]);
        out.extend_from_slice(&name);
        out.extend_from_slice(&(restype.0 as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&(id as u32).to_le_bytes());
        out.extend_from_slice(&(data_offset as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        data_offset += data.len();
    }
    for (_, _, data) in entries {
        out.extend_from_slice(data);
    }
    out
}

fn tiny_tga() -> Vec<u8> {
    let mut tga = vec![0u8; 18 + 4];
    tga[2] = 2;
    tga[12..14].copy_from_slice(&1u16.to_le_bytes());
    tga[14..16].copy_from_slice(&1u16.to_le_bytes());
    tga[16] = 32;
    tga[17] = 8;
    tga[18..22].copy_from_slice(&[255, 255, 255, 255]);
    tga
}

fn bastila_utc() -> Vec<u8> {
    let gff = Gff {
        file_type: *b"UTC ",
        root: GffStruct {
            id: u32::MAX,
            fields: vec![
                GffField {
                    label: b"PortraitId".to_vec(),
                    value: GffValue::Word(0),
                },
                GffField {
                    label: b"Appearance_Type".to_vec(),
                    value: GffValue::Word(42),
                },
                GffField {
                    label: b"FirstName".to_vec(),
                    value: GffValue::LocString(LocString {
                        strref: u32::MAX,
                        strings: vec![(0, b"Bastila".to_vec())],
                    }),
                },
                GffField {
                    label: b"Equip_ItemList".to_vec(),
                    value: GffValue::List(vec![GffStruct {
                        id: 1 << 1,
                        fields: vec![GffField {
                            label: b"EquippedRes".to_vec(),
                            value: GffValue::ResRef(b"g_a_jedirobe01".to_vec()),
                        }],
                    }]),
                },
            ],
        },
    };
    gff.write()
}

fn module_creature_portrait() -> Result<String, String> {
    let root = std::env::temp_dir().join(format!("kjk-ui-portrait-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let result = (|| -> Result<String, String> {
        let over = root.join("override");
        let modules = root.join("modules");
        std::fs::create_dir_all(&over).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(&modules).map_err(|e| e.to_string())?;

        let mut key = vec![0u8; 64];
        key[..8].copy_from_slice(b"KEY V1  ");
        key[16..20].copy_from_slice(&64u32.to_le_bytes());
        key[20..24].copy_from_slice(&64u32.to_le_bytes());
        std::fs::write(root.join("chitin.key"), &key).map_err(|e| e.to_string())?;

        let portraits = TwoDa {
            columns: vec![
                b"baseresref".to_vec(),
                b"baseresrefe".to_vec(),
                b"baseresrefve".to_vec(),
                b"baseresrefvve".to_vec(),
                b"baseresrefvvve".to_vec(),
            ],
            row_labels: vec![b"0".to_vec()],
            cells: vec![vec![
                b"po_pbastila".to_vec(),
                b"po_pbastilae_missing".to_vec(),
                b"po_pbastilave".to_vec(),
                b"****".to_vec(),
                b"****".to_vec(),
            ]],
            column_separator: b'\t',
            row_separator: b'\t',
        };
        std::fs::write(over.join("portraits.2da"), portraits.write()).map_err(|e| e.to_string())?;
        let tga = tiny_tga();
        std::fs::write(over.join("po_pbastila.tga"), &tga).map_err(|e| e.to_string())?;
        std::fs::write(over.join("po_pbastilave.tga"), &tga).map_err(|e| e.to_string())?;

        let utc = bastila_utc();
        std::fs::write(
            modules.join("unk_m44ac.rim"),
            rim(&[("p_bastilla004", ResType::UTC, &utc)]),
        )
        .map_err(|e| e.to_string())?;
        std::fs::write(modules.join("sta_m45aa.rim"), rim(&[])).map_err(|e| e.to_string())?;

        let install = Install {
            game: Game::Kotor1,
            root: root.clone(),
            data_root: root.clone(),
            source: vfs::Source::GogDefault,
            store: vfs::Store::Unknown,
            markers: Vec::new(),
            workshop: false,
            ja_mod: None,
        };
        let index = Arc::new(DirIndex::of_install(&install).map_err(|e| e.to_string())?);
        let base = Resolver::base(Game::Kotor1, &index, TextureQuality::High)
            .map_err(|e| e.to_string())?;
        let mut assets = GuiAssets::with(Game::Kotor1, index, base);
        assets.enter_module("sta_m45aa");

        let p0 = assets.portrait_of("p_bastilla004", 0);
        let p1 = assets.portrait_of("p_bastilla004", 1);
        let p2 = assets.portrait_of("p_bastilla004", 2);
        let appearance = assets.appearance_of("p_bastilla004");
        let armour = assets.armour_of("p_bastilla004");
        let name = assets.template_name("p_bastilla004", ResType::UTC);

        expect(
            &format!(
                "p0={p0:?}, p1={p1:?}, p2={p2:?}, appearance={appearance:?}, armour={armour:?}, name={name:?}"
            ),
            p0.as_deref() == Some("po_pbastila")
                && p1.as_deref() == Some("po_pbastila")
                && p2.as_deref() == Some("po_pbastilave")
                && appearance == Some(42)
                && armour.as_deref() == Some("g_a_jedirobe01")
                && name.as_deref() == Some(b"Bastila".as_slice()),
        )?;
        Ok("module-only companion UTC resolves portrait, appearance, armour, and name from another module".into())
    })();
    let _ = std::fs::remove_dir_all(&root);
    result
}
