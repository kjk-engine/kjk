//! Per-character weapon feat-line and item-key choices (`Picks`, `Melee`, `Shown`).

use crate::combat::bar::FeatLine;
use crate::combat::items::{self, Carried, KINDS, Shelf, Use};
use crate::combat::sheet::{Blaster, Sheet, feats};
use crate::combat::specials::Special;
use crate::saber::{Held, Kit, Style};

/// How many gun types there are (`Blaster`).
pub const GUNS: usize = 7;

/// Bit in `Picks::player` for a single blade whose style was picked by the
/// player on the action bar (`Picks::set`).
const SINGLE_BLADE_BIT: u16 = 1 << (GUNS + 3);

/// A melee feat line two blades or a double-bladed weapon carry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Melee {
    #[default]
    None,
    Power,
    Critical,
    Flurry,
}

impl Melee {
    const LINES: [Melee; 3] = [Melee::Power, Melee::Critical, Melee::Flurry];

    #[inline]
    pub fn fist_style(self) -> usize {
        match self {
            Melee::Flurry => 0,
            Melee::Power => 2,
            Melee::None | Melee::Critical => 1,
        }
    }

    fn rows(self) -> &'static [u16] {
        match self {
            Melee::None => &[],
            Melee::Power => &feats::POWER_ATTACK,
            Melee::Critical => &feats::CRITICAL_STRIKE,
            Melee::Flurry => &feats::FLURRY_RANKS,
        }
    }

    fn held(self, sheet: &Sheet) -> Option<u16> {
        self.rows()
            .iter()
            .rev()
            .copied()
            .find(|row| sheet.knows(*row))
    }

    #[inline]
    pub fn from_code(code: u8) -> Option<Melee> {
        match code {
            0 => Some(Melee::None),
            1 => Some(Melee::Power),
            2 => Some(Melee::Critical),
            3 => Some(Melee::Flurry),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    Gun(Blaster),
    Blades(usize),
    Hands,
}

impl Slot {
    fn bit(self) -> u16 {
        let at = match self {
            Slot::Gun(blaster) => blaster as usize,
            Slot::Blades(at) => GUNS + at,
            Slot::Hands => GUNS + 2,
        };
        1 << at
    }
}

fn slot(sheet: &Sheet, hand: u8) -> Option<Slot> {
    let kit = Kit::of(sheet);
    match kit.held(hand) {
        Held::Blaster(gun) => Some(Slot::Gun(gun.blaster)),
        Held::Blade(_) => match kit.forced_style(hand)? {
            Style::Dual => Some(Slot::Blades(0)),
            Style::Staff => Some(Slot::Blades(1)),
            _ => None,
        },
        Held::Other => Some(Slot::Hands),
        Held::Nothing => None,
    }
}

#[inline]
pub fn single_blade(sheet: &Sheet, hand: u8) -> bool {
    let kit = Kit::of(sheet);
    kit.blade(hand).is_some() && kit.forced_style(hand).is_none()
}

#[inline]
pub fn chooses_melee(sheet: &Sheet, hand: u8) -> Option<bool> {
    slot(sheet, hand).map(|slot| !matches!(slot, Slot::Gun(_)))
}

#[inline]
pub fn style_of(line: FeatLine) -> Option<Style> {
    match line {
        FeatLine::Flurry => Some(Style::Fast),
        FeatLine::CriticalStrike => Some(Style::Medium),
        FeatLine::PowerAttack => Some(Style::Strong),
        FeatLine::PowerBlast
        | FeatLine::RapidShot
        | FeatLine::SniperShot
        | FeatLine::ShieldBreaker => None,
    }
}

/// What the weapon in a hand carries now, for the HUD.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shown {
    Feat(u16),
    Nothing,
}

/// A character's choices.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Picks {
    pub guns: [u8; GUNS],
    pub blades: [Melee; 2],
    pub hands: Melee,
    pub items: [Option<u16>; Shelf::ALL.len()],
    pub player: u16,
    /// The `traps.2da` row of the mine kit the player picked for the mine
    /// key, as both games' mine menu lists each kit (`traps::chosen_kit`).
    /// None lays the deadliest kit the character can set.
    pub mine: Option<u8>,
}

impl Picks {
    #[inline]
    pub fn gun(&self, blaster: Blaster) -> Option<usize> {
        usize::from(self.guns[blaster as usize]).checked_sub(1)
    }

    #[inline]
    pub fn blades(&self) -> [Melee; 2] {
        self.blades
    }

    #[inline]
    pub fn hands(&self) -> Melee {
        self.hands
    }

    fn melee(&mut self, slot: Slot) -> Option<&mut Melee> {
        match slot {
            Slot::Blades(at) => self.blades.get_mut(at),
            Slot::Hands => Some(&mut self.hands),
            Slot::Gun(_) => None,
        }
    }

    #[inline]
    pub fn item(&self, shelf: Shelf) -> Option<u16> {
        self.items[shelf as usize]
    }

    pub fn remap_powers(&mut self, map: &mut impl FnMut(u16) -> Option<u16>) {
        for slot in &mut self.items {
            if let Some(row) = *slot {
                *slot = map(row);
            }
        }
    }

    pub fn pick_item(&mut self, row: u16, carried: &[Option<Carried>]) -> Option<Shelf> {
        let kind = (carried.iter().flatten())
            .find(|kind| kind.row == row)
            .map(|kind| kind.kind());
        let shelf = kind.or_else(|| items::use_of(row))?.shelf();
        self.items[shelf as usize] = Some(row);
        Some(shelf)
    }

    pub fn migrate_launcher_pick(&mut self, carried: &[Option<Carried>]) {
        let Some(row) = self.items[Shelf::Grenade as usize] else {
            return;
        };
        let is_launcher = items::use_of(row) == Some(Use::Launcher)
            || carried
                .iter()
                .flatten()
                .any(|kind| kind.row == row && kind.kind() == Use::Launcher);
        if is_launcher {
            if self.items[Shelf::Launcher as usize].is_none() {
                self.items[Shelf::Launcher as usize] = Some(row);
            }
            self.items[Shelf::Grenade as usize] = None;
        }
    }

    pub fn slotted(&self, kinds: &[Carried], droid: bool) -> Vec<Carried> {
        let on = |kind: &&Carried, shelf| kind.kind().shelf() == shelf;
        let heal =
            |kind: &&Carried| matches!(kind.kind(), Use::Heal { droid: kit, .. } if kit == droid);
        let mut kept: Vec<u16> = Shelf::ALL
            .into_iter()
            .filter_map(|shelf| {
                self.item(shelf)
                    .filter(|row| {
                        kinds
                            .iter()
                            .any(|known| known.row == *row && on(&known, shelf))
                    })
                    .or_else(|| {
                        kinds
                            .iter()
                            .find(|kind| on(kind, shelf) && heal(kind))
                            .map(|kind| kind.row)
                    })
                    .or_else(|| {
                        kinds
                            .iter()
                            .find(|kind| on(kind, shelf))
                            .map(|kind| kind.row)
                    })
            })
            .collect();
        for kind in kinds {
            if kept.len() < KINDS && !kept.contains(&kind.row) {
                kept.push(kind.row);
            }
        }
        kinds
            .iter()
            .filter(|kind| kept.contains(&kind.row))
            .copied()
            .collect()
    }

    pub fn next(sheet: &mut Sheet, hand: u8) -> bool {
        let before = sheet.picks;
        match slot(sheet, hand) {
            Some(Slot::Gun(blaster)) => {
                if let Some(line) = Special::next_line(sheet, blaster) {
                    sheet.picks.guns[blaster as usize] = line as u8 + 1;
                }
            }
            Some(melee @ (Slot::Blades(_) | Slot::Hands)) => {
                let known: Vec<Melee> = Melee::LINES
                    .into_iter()
                    .filter(|line| line.held(sheet).is_some())
                    .collect();
                if let Some(chosen) = sheet.picks.melee(melee) {
                    *chosen = match known.iter().position(|line| line == chosen) {
                        Some(at) => known.get(at + 1).copied().unwrap_or(Melee::None),
                        None => known.first().copied().unwrap_or(Melee::None),
                    };
                }
            }
            None => {}
        }
        let changed = sheet.picks != before;
        if let Some(slot) = slot(sheet, hand).filter(|_| changed) {
            sheet.picks.player |= slot.bit();
        }
        changed
    }

    pub fn set(sheet: &mut Sheet, hand: u8, line: FeatLine) -> bool {
        let Some(row) = line.known(sheet).filter(|_| line.fits(sheet, hand)) else {
            return false;
        };
        let changed = Self::put(sheet, hand, row, true);
        if let Some(slot) = slot(sheet, hand) {
            sheet.picks.player |= slot.bit();
        } else if Self::switches_to(sheet, hand, line).is_some() {
            sheet.picks.player |= SINGLE_BLADE_BIT;
        }
        changed
    }

    #[inline]
    pub fn without_marks(self) -> Picks {
        Picks { player: 0, ..self }
    }

    pub fn player_picked(sheet: &Sheet, hand: u8) -> bool {
        let bit = slot(sheet, hand)
            .map(Slot::bit)
            .or_else(|| single_blade(sheet, hand).then_some(SINGLE_BLADE_BIT));
        bit.is_some_and(|bit| sheet.picks.player & bit != 0)
    }

    pub fn steer(sheet: &mut Sheet, hand: u8, row: u16) -> bool {
        !Self::player_picked(sheet, hand) && sheet.knows(row) && Self::put(sheet, hand, row, false)
    }

    fn put(sheet: &mut Sheet, hand: u8, row: u16, toggle: bool) -> bool {
        match slot(sheet, hand) {
            Some(Slot::Gun(blaster)) => {
                let Some(at) = Special::line_of(row) else {
                    return false;
                };
                if Special::of(sheet, blaster).map(Special::line) == Some(at) {
                    return false;
                }
                sheet.picks.guns[blaster as usize] = at as u8 + 1;
                true
            }
            Some(melee @ (Slot::Blades(_) | Slot::Hands)) => {
                let Some(wanted) = Melee::LINES
                    .into_iter()
                    .find(|melee| melee.rows().contains(&row))
                else {
                    return false;
                };
                let Some(chosen) = sheet.picks.melee(melee) else {
                    return false;
                };
                if *chosen == wanted && !toggle {
                    return false;
                }
                *chosen = if *chosen == wanted {
                    Melee::None
                } else {
                    wanted
                };
                true
            }
            None => false,
        }
    }

    #[inline]
    pub fn in_use(sheet: &Sheet, hand: u8) -> Option<FeatLine> {
        let row = match slot(sheet, hand)? {
            Slot::Gun(blaster) => Special::of(sheet, blaster)?.row(),
            melee => {
                let mut picks = sheet.picks;
                picks.melee(melee).copied()?.held(sheet)?
            }
        };
        FeatLine::of(row)
    }

    pub fn choose(sheet: &mut Sheet, hand: u8, row: u16) -> bool {
        let before = sheet.picks;
        match slot(sheet, hand) {
            Some(Slot::Gun(blaster)) if sheet.picks.gun(blaster).is_none() => {
                if let Some(line) = Special::line_of(row).filter(|line| {
                    Special::known(sheet, *line)
                        && Special::of(sheet, blaster).map(Special::line) != Some(*line)
                }) {
                    sheet.picks.guns[blaster as usize] = line as u8 + 1;
                }
            }
            Some(melee @ (Slot::Blades(_) | Slot::Hands)) => {
                let line = Melee::LINES
                    .into_iter()
                    .find(|line| line.rows().contains(&row))
                    .filter(|line| line.held(sheet).is_some());
                if let (Some(line), Some(chosen)) = (line, sheet.picks.melee(melee))
                    && *chosen == Melee::None
                {
                    *chosen = line;
                }
            }
            _ => {}
        }
        sheet.picks != before
    }

    #[inline]
    pub fn switches_to(sheet: &Sheet, hand: u8, line: FeatLine) -> Option<Style> {
        let style = style_of(line)?;
        line.known(sheet)?;
        let kit = Kit::of(sheet);
        let blade = kit.blade(hand).filter(|_| single_blade(sheet, hand))?;
        kit.singles(blade).contains(&style).then_some(style)
    }

    pub fn shown(sheet: &Sheet, hand: u8) -> Option<Shown> {
        match slot(sheet, hand)? {
            Slot::Gun(blaster) => {
                Special::next_line(sheet, blaster)?;
                Some(Shown::Feat(Special::of(sheet, blaster)?.row()))
            }
            melee => {
                let mut picks = sheet.picks;
                let chosen = picks.melee(melee).copied()?;
                Melee::LINES
                    .iter()
                    .any(|line| line.held(sheet).is_some())
                    .then(|| chosen.held(sheet).map_or(Shown::Nothing, Shown::Feat))
            }
        }
    }
}
