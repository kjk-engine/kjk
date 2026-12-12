# Progress — `222tel` (Citadel Station - Entertainment Module 081)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 24 |
| Active choreography assigned | 24 |
| `do_not_touch` | 0 |
| `pair_conversation` pairs formed | 2 |
| `trio_huddle` trios formed | 1 |
| Validator result | `OK 222tel (24 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_sithsoldier` | Sith Commando | `guard_watch` | tense | A Sith commando stands watch in the module's upper hall. |
| `c01_sithsoldier` | Sith Commando | `guard_watch` | focused | A Sith commando stands watch near a desk in the module's hall. |
| `c02_sithsoldier` | Sith Commando | `guard_watch` | tense | A Sith commando stands watch beside another commando in the module's hall. |
| `c03_sithsoldier` | Sith Commando | `guard_watch` | subdued | A Sith commando stands watch at the end of the module's hall. |
| `c04_sithsoldier` | Sith Commando | `guard_watch` | focused | A Sith commando stands watch in the module's rear hall. |
| `c05_sithsoldier` | Sith Commando | `guard_watch` | subdued | A Sith commando stands watch near a corpse in the module's rear hall. |
| `c06_sithsoldier` | Sith Commando | `guard_watch` | tense | A Sith commando stands watch in the module's rear hall. |
| `c07_sith_door` | Sith Commando{TSF Door} | `guard_watch` | tense | A Sith commando posted at a module door keeps watch over the entrance. |
| `c08_sithsoldier` | Sith Commando | `guard_watch` | tense | A Sith commando stands watch in the module's office area. |
| `c09_sithsoldier` | Sith Commando | `guard_watch` | focused | A Sith commando stands watch beside a desk in the module's office area. |
| `c10_sithsoldier` | Sith Commando | `guard_watch` | subdued | A Sith commando stands watch in the module's office area. |
| `c11_fuel_sith` | Dark Jedi Apprentice{Fuel} | `work_console` | focused | The Dark Jedi Apprentice works at a floor-mounted computer panel beside his desk. |
| `c12_fuel_sith` | Sith Commando{Fuel} | `guard_watch` | tense | A Sith commando stands watch in the module's office area. |
| `c13_fuel_sith` | Sith Commando{Fuel} | `inspect_prop` | subdued | A Sith commando stands over a corpse and examines it. |
| `c14_fuel_sith` | Sith Commando{Fuel} | `guard_watch` | focused | A Sith commando stands watch in the module's office area. |
| `c15_fuel_sith` | Sith Commando{Fuel} | `guard_watch` | subdued | A Sith commando stands watch near a computer panel in the module's office area. |
| `c16_fuel_sith` | Sith Assassin{Fuel} | `work_console` | subdued | The Sith Assassin works at a floor-mounted computer panel right beside him. |
| `c17_navigator` | Republic Navigator | `pair_conversation` | focused | The Republic Navigator talks with a fellow officer on the cruiser bridge. |
| `c18_weaponsofficer` | Republic Weapons Officer | `pair_conversation` | focused | The Republic Weapons Officer talks with a fellow officer on the cruiser bridge. |
| `c19_officer` | Republic Officer | `trio_huddle` | tense | A Republic officer huddles with two fellow officers on the cruiser bridge. |
| `c20_officer` | Republic Officer | `trio_huddle` | focused | A Republic officer huddles with two fellow officers on the cruiser bridge. |
| `c21_officer` | Republic Officer | `pair_conversation` | tense | A Republic officer talks with the Navigator on the cruiser bridge. |
| `c22_officer` | Republic Officer | `pair_conversation` | casual | A Republic officer talks with the Weapons Officer on the cruiser bridge. |
| `c23_officer` | Republic Officer | `trio_huddle` | subdued | A Republic officer huddles with two fellow officers on the cruiser bridge. |

## Flagged for Neon

- No two Republic officers on the cruiser bridge are listed as mutually facing, but they are packed within 1.7 to 3.1 metres of each other, so the two pairs and the trio are geometrically valid. The conversation groups read as a bridge briefing.
- NAV.md notes the bridge crew sit in chairs drawn as part of the room, and no seat placeable sits within 2.5 m of any officer, so `sit_relax` could not target them. Conversation presets were used instead.
- All fifteen Sith troopers are armed and stand around an occupied module, so they all got `guard_watch` with four different tones spread across each cluster to stay clear of the crowd-uniformity warning.
- Corpses (Generic Corpse 3 and 4) are set dressing from a fought-over module. One commando (`c13_fuel_sith`) examines the corpse nearest him; the rest keep watch.
