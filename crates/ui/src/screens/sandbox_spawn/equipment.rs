//! Weapon and ability rows for the NPC editor.
use super::*;
impl Menu {
    pub(super) fn weapon_choices<'a>(
        &'a self,
        vm: &'a ViewModel,
        hand: usize,
    ) -> impl Iterator<Item = (usize, &'a WeaponChoice)> + 'a {
        let dual = self.edits.dual;
        let main = self.weapons[0]
            .and_then(|index| vm.sandbox.weapons.get(index))
            .map(|weapon| &weapon.partners);
        vm.sandbox
            .weapons
            .iter()
            .enumerate()
            .filter(move |(_, weapon)| {
                if !self.weapon_filter.is_empty()
                    && !weapon.name.to_lowercase().contains(&self.weapon_filter)
                {
                    return false;
                }
                !dual
                    || (weapon.dual.is_some()
                        && (hand == 0
                            || (weapon.off
                                && main.as_ref().is_none_or(|groups| {
                                    weapon.dual.is_some_and(|group| groups.contains(&group))
                                }))))
            })
    }

    pub(super) fn weapon_row(&self, vm: &ViewModel, hand: usize) -> ControlState {
        let selected = self
            .weapon_choices(vm, hand)
            .position(|(index, _)| self.weapons[hand] == Some(index));
        let default = if !self.edits.dual {
            words::CREATURE_DEFAULT
        } else {
            words::NONE
        };
        ability_options(
            std::iter::once(Row {
                text: crate::strings::bytes(default),
                ..Row::default()
            })
            .chain(self.weapon_choices(vm, hand).map(|(_, weapon)| Row {
                text: crate::strings::bytes(&weapon.name),
                icon: Some(weapon.icon.clone()),
                ..Row::default()
            })),
            selected.map_or(0, |index| index + 1),
        )
    }

    pub(super) fn colour_choices<'a>(
        &self,
        vm: &'a ViewModel,
        hand: usize,
    ) -> &'a [(String, String)] {
        self.weapons[hand]
            .and_then(|index| vm.sandbox.weapons.get(index))
            .map_or(&[], |weapon| weapon.colours.as_slice())
    }

    pub(super) fn template<'a>(&self, vm: &'a ViewModel, hand: usize) -> &'a str {
        self.weapons[hand]
            .and_then(|index| vm.sandbox.weapons.get(index))
            .map_or("", |weapon| {
                self.edits.colours[hand]
                    .checked_sub(1)
                    .and_then(|index| weapon.colours.get(index))
                    .map_or(weapon.template.as_str(), |(template, _)| template.as_str())
            })
    }
}

pub(super) fn ability_options(rows: impl Iterator<Item = Row>, selected: usize) -> ControlState {
    super::super::sandbox::selection(rows, Some(selected), false)
}

pub(super) fn ability_row(choice: &AbilityChoice) -> Row {
    // Keep the distinguishing part of long feat names in the narrow list.
    // The line below the search fields retains the full localized name.
    let name = choice
        .name
        .replace("Proficiency:", "Prof.")
        .replace("Specialization:", "Spec.");
    Row {
        text: crate::strings::bytes(&name),
        icon: choice.icon.clone(),
        ..Row::default()
    }
}
