//! What a save from before a change needs beyond reading its old layout:
//! a value whose meaning changed, converted once the whole save is decoded,
//! so the rest of the sim sees only this build's (`bumps/README.md`).

use crate::save::Save;
use crate::wire::{DecodeError, Versions};

/// `save`, decoded from `versions` of the stored formats, made this
/// build's: the companions' templates kept in its party table
/// (`Npc::template_data`), written in its pack version, re-encoded in this
/// build's.
pub(crate) fn save(save: &mut Save, versions: Versions) -> Result<(), DecodeError> {
    let pack = versions.pack;
    if !(crate::pack::OLDEST..=crate::pack::VERSION).contains(&pack) {
        return Err(DecodeError::Version {
            format: "a save's templates",
            found: pack,
        });
    }
    let old_rules = versions.snapshot
        < crate::since::snapshot::DISCORD_COMBAT_FORCE_RULES_2026_12_05.1
        || versions.save < crate::since::save::DISCORD_COMBAT_FORCE_RULES_2026_12_05.1;
    if old_rules {
        for entity in &mut save.snapshot.entities {
            let Some(sheet) = entity.sheet.as_mut() else {
                continue;
            };
            sheet.picks.migrate_launcher_pick(&sheet.items);
            let tsl = sheet.flags & crate::combat::sheet::flags::TSL != 0;
            let leader = entity.fighter.is_some_and(|f| f.mind.leader.is_some());
            match entity.kind {
                crate::Kind::Avatar(_) => {
                    sheet.mastery |= crate::combat::sheet::mastery::ELIGIBLE;
                }
                crate::Kind::Object(crate::module::ObjectKind::Creature, _) if leader && tsl => {
                    sheet.mastery |= crate::combat::sheet::mastery::ELIGIBLE;
                }
                _ => {}
            }
            if let Some(career) = save.script.careers.get(&entity.id.0) {
                sheet.mastery = crate::combat::sheet::mastery::with_classes(sheet.mastery, career);
            }
        }
    }
    for npc in save.script.party.available.values_mut() {
        let Some(bytes) = &npc.template_data else {
            continue;
        };
        let facts = crate::pack::creature_of(bytes, versions)?;
        if old_rules && let Some(kept) = npc.kept.as_mut() {
            kept.sheet.picks.migrate_launcher_pick(&kept.sheet.items);
            if kept.sheet.flags & crate::combat::sheet::flags::TSL != 0 {
                kept.sheet.mastery |= crate::combat::sheet::mastery::ELIGIBLE;
            }
            let classes = save
                .script
                .careers
                .get(&kept.from)
                .map(|c| &c[..])
                .unwrap_or(&facts.classes[..]);
            kept.sheet.mastery =
                crate::combat::sheet::mastery::with_classes(kept.sheet.mastery, classes);
        }
        if pack < crate::pack::VERSION {
            npc.template_data = Some(crate::pack::creature_bytes(&facts).into());
        }
    }
    Ok(())
}
