# Progress — `kas_m22aa` (Kashyyyk - Czerka Landing Port)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 16 |
| Active choreography assigned | 16 |
| `do_not_touch` | 0 |
| `pair_conversation` pairs formed | 1 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK kas_m22aa (16 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_kas22_czerkag_01` | Czerka Guard Captain | `guard_watch` | focused | The Czerka Guard Captain holds his post at the landing port and warns spacers about Katarn attacks. |
| `c01_kas22_czerkag_02` | Czerka Patrol Guard | `guard_watch` | tense | A Czerka patrol guard watches the landing port approach and shooes passing spacers along. |
| `c02_kas22_czerkag_03` | Czerka Patrol Guard | `guard_watch` | casual | A Czerka patrol guard stands his post near the liaison officer and keeps the area clear. |
| `c03_kas22_czerkag_04` | Czerka Patrol Guard | `guard_watch` | tense | A Czerka patrol guard keeps watch on the path toward the rebel speakers. |
| `c04_kas22_eli_01` | Eli Gand | `merchant_attend` | casual | Eli Gand attends his wares at the outpost and greets every customer who walks in. |
| `c05_kas22_dasol_01` | Matton Dasol | `merchant_attend` | tense | Matton Dasol, now the manager of Eli Gand's outpost, attends the business post while strained by his debt. |
| `c06_kas22_janos_01` | Janos Wertka | `casual_idle_variety` | lively | Janos Wertka hosts arriving ships at the landing port and invites them to his office in the information center. |
| `c07_kas22_czerkas_01` | Czerka Scientist | `casual_idle_variety` | tense | The Czerka scientist is busy packing and warns visitors that the guards are trigger-happy. |
| `c08_kas22_czerkam_01` | Czerka Merchant | `pair_conversation` | focused | Two Czerka merchants stand face to face and confer over the contracts they must decipher. |
| `c09_kas22_czerka2_01` | Czerka Guard | `guard_watch` | subdued | A Czerka guard stands by the captain and defers every question to him. |
| `c10_kas22_xczerka_01` | Junior Czerka Scientist | `work_console` | focused | The junior Czerka scientist works at the information terminal and keeps his mouth shut. |
| `c11_kas22_xglobal_01` | Czerka Liaison Officer | `casual_idle_variety` | tense | The Czerka liaison officer grumbles about the kolto deposit and the planet's kolto shortage. |
| `c12_kas22_xxpazaa_01` | Fodo Medoo | `inspect_prop` | casual | Fodo Medoo studies his pazaak cards between matches with the spacer. |
| `c13_kas22_xglobal_02` | Czerka Liaison Officer | `casual_idle_variety` | subdued | The Czerka liaison officer laments the kolto shortage in a subdued mood. |
| `c14_kas22_xglobal_03` | Czerka Liaison Officer | `casual_idle_variety` | tense | The Czerka liaison officer frets about the kolto deposit near the information terminal. |
| `c15_kas22_czerkam_01` | Czerka Merchant | `pair_conversation` | focused | The second Czerka merchant confers with his colleague about the contracts on their desks. |

## Flagged for Neon

- Janos Wertka is tagged [NON-HUMANOID] (an Ithorian), but he is the prominent stationary host
  of the landing port who greets arriving ships, so he was given `casual_idle_variety` under the
  brief's shopkeeper/organizer exception. Worth a second look in the vision pass.
- The two Czerka merchants (c08, c15) are the only mutually facing pair in the module and were
  paired as `pair_conversation`, even though the sheet lists them as different factions.
- Eli Gand and Matton Dasol stand 1.4 m apart but are not facing each other, so they were not
  paired; both got `merchant_attend` with distinct tones because Dasol has taken over the outpost.
