//! What a save from before a change needs beyond reading its old layout:
//! a value whose meaning changed, converted once the whole save is decoded,
//! so the rest of the sim sees only this build's (`bumps/README.md`).

use crate::combat::sheet::SheetSimExt as _;
use crate::module::ObjectData;
use crate::save::Save;
use crate::wire::{DecodeError, Versions};

/// `save`, decoded from `versions` of the stored formats, made this
/// build's. The companions' templates kept in its party table
/// (`Npc::template_data`) are re-encoded in this build's layout on every
/// load. Their sheets follow the snapshot version, which moves more often
/// than the pack version, so a template left as it was would be written
/// back under a newer snapshot version than its layout.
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
    let old_force = versions.snapshot < crate::since::snapshot::PHASE5_9G_FORCE_RULES.1
        || versions.save < crate::since::save::PHASE5_9G_FORCE_RULES.1;
    if old_force {
        for entity in &mut save.snapshot.entities {
            let Some(sheet) = entity.sheet.as_mut() else {
                continue;
            };
            if matches!(entity.kind, crate::Kind::Avatar(_)) {
                sheet.flags |= crate::combat::sheet::flags::PLAYER_CHARACTER;
            }
            if sheet.force_levels == [0; 4]
                && let Some(career) = save.script.careers.get(&entity.id.0)
            {
                sheet.force_levels = crate::combat::Sheet::force_levels_of(career, None);
            }
        }
    }
    for npc in save.script.party.available.values_mut() {
        let Some(bytes) = &npc.template_data else {
            continue;
        };
        // A read that ends on the last byte in the save's own layout, then
        // one in the layout rc.2 may have left (`before_launcher_slot`),
        // then the save's own layout read as it always was.
        let facts = crate::pack::whole_creature_of(bytes, versions)
            .or_else(|error| before_launcher_slot(bytes, versions).ok_or(error))
            .or_else(|_| crate::pack::creature_of(bytes, versions))?;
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
        if old_force
            && let Some(kept) = npc.kept.as_mut()
            && kept.sheet.force_levels == [0; 4]
        {
            let classes = save
                .script
                .careers
                .get(&kept.from)
                .map(|c| &c[..])
                .unwrap_or(&facts.classes[..]);
            kept.sheet.force_levels = crate::combat::Sheet::force_levels_of(classes, None);
        }
        npc.template_data = Some(crate::pack::creature_bytes(&facts).into());
    }
    Ok(())
}

/// A kept companion's template that v0.25.0-rc.2 saved unchanged from a
/// save of v0.25.0-rc.1. Its sheet has the layout from before the Wrist
/// Launcher's item slot (`since::snapshot::DISCORD_COMBAT_FORCE_RULES_2026_12_05`),
/// but the save's snapshot version is newer. That build re-encoded the
/// templates only when their pack version was older, and the slot did not
/// raise the pack version. The template counts as this layout only if the
/// read ends on its last byte.
fn before_launcher_slot(bytes: &[u8], versions: Versions) -> Option<ObjectData> {
    let slot = crate::since::snapshot::DISCORD_COMBAT_FORCE_RULES_2026_12_05.1;
    if versions.snapshot < slot {
        return None;
    }
    let before = Versions {
        snapshot: slot - 1,
        ..versions
    };
    crate::pack::whole_creature_of(bytes, before).ok()
}
