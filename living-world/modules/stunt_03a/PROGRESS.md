# Progress — `stunt_03a` (m40ad)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 13 |
| Active choreography assigned | 13 |
| `do_not_touch` | 0 |
| `pair_conversation` pairs formed | 1 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK stunt_03a (13 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_darthmalak` | Darth Malak | `pair_conversation` | tense | Darth Malak confronts Admiral Saul Kar on the bridge about the order to destroy Taris. |
| `c01_admrlsaulkar` | Admiral Saul Kar | `pair_conversation` | tense | Admiral Saul Kar answers Darth Malak's order to destroy Taris and protests the cost to the civilians. |
| `c02_g_sithcomm01` | Sith Lieutenant | `guard_watch` | focused | An armed Sith Lieutenant stands posted near the captains' cluster on the bridge. |
| `c03_g_sithcomm01` | Sith Lieutenant | `guard_watch` | tense | An armed Sith Lieutenant keeps watch at a lone post in the far corner of the bridge room. |
| `c04_g_sithcomm01` | Sith Lieutenant | `guard_watch` | casual | An armed Sith Lieutenant stands his post at the opposite side of the bridge room. |
| `c05_g_sithcomm01` | Sith Lieutenant | `guard_watch` | subdued | An armed Sith Lieutenant watches quietly from a post along the bridge room's edge. |
| `c06_sithcomf1` | Sith Commoner1 | `casual_idle_variety` | subdued | A Sith commoner stands quietly among the posted officers on the bridge. |
| `c07_sithcomm1` | Sith Commoner1 | `casual_idle_variety` | casual | A Sith commoner waits among the officers without drawing attention. |
| `c08_sithlieutenant1` | Sith Lieutenant1 | `guard_watch` | casual | An armed Sith Lieutenant stands posted beside the captains in the bridge cluster. |
| `c09_sithlieutenant2` | Sith Lieutenant2 | `guard_watch` | subdued | An armed Sith Lieutenant keeps his post quietly inside the officers' cluster. |
| `c10_sithcaptain1` | Sith Captain1 | `guard_watch` | tense | Sith Captain1 stands armed at the head of the officers' cluster on the bridge. |
| `c11_sithcaptain2` | Sith Captain2 | `guard_watch` | focused | Sith Captain2 stands armed beside Captain1 and watches the bridge. |
| `c12_sithcommoner4` | Sith Commoner4 | `casual_idle_variety` | subdued | A Sith commoner stands quietly at the edge of the officers' cluster. |

## Flagged for Neon

- Darth Malak and Admiral Saul Kar stand 2.2 m apart but are not facing each other, and the
  sheet lists them as different factions. They were paired anyway because their dialogue is a
  single two-person confrontation about destroying Taris. Worth a visual check.
- The module has no placeables at all, so no prop, seat, or console presets were possible.
- The five armed Sith officers in the dense bridge cluster were spread across four tones to
  keep the crowd-uniformity rule clear; the three unarmed commoners got plain idles.
