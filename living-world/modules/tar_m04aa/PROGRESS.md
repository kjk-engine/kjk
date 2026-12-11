# Progress — `tar_m04aa` (Taris - Undercity)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 43 |
| Active choreography assigned | 17 |
| `do_not_touch` | 26 |
| `pair_conversation` pairs formed | 1 |
| `trio_huddle` trios formed | 1 |
| Validator result | `OK tar_m04aa (43 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_outcastman041` | Outcast Beggar | `casual_idle_variety` | subdued | Keeps a subdued idle among the poor of the Undercity. |
| `c01_outcastman042` | Outcast Beggar | `casual_idle_variety` | casual | Keeps a casual idle beside his fellow beggar. |
| `c02_outcastwom44` | Outcast Healer | `casual_idle_variety` | focused | Keeps a focused idle while warning up-worlders about the suffering beyond the gate. |
| `c03_rakghoulvic00` | Infected Outcast | `trio_huddle` | subdued | Huddles with two other infected outcasts in subdued suffering while waiting for a cure. |
| `c04_rakghoulvic01` | Infected Outcast | `trio_huddle` | subdued | Huddles with two other infected outcasts in subdued suffering. |
| `c05_rakghoulvic02` | Infected Outcast | `trio_huddle` | subdued | Huddles with two other infected outcasts in subdued suffering. |
| `c06_infectedoutcastm` | Infected Outcast | `injured_or_exhausted` | subdued | Lies weakened and asks the up-worlder for the cure in a weary tone. |
| `c07_infectedoutcastf` | Infected Outcast | `injured_or_exhausted` | tense | Suffers in a tense, anguished tone while asking whether the cure has come. |
| `c08_gendar041` | Gendar | `casual_idle_variety` | casual | The village leader keeps a casual idle as he welcomes up-worlders. |
| `c09_rukil04` | Rukil | `casual_idle_variety` | lively | The village prophet keeps a lively idle as he preaches about the Promised Land. |
| `c13_outcastwoman043` | Hester | `pair_conversation` | subdued | Faces the gate guard and exchanges a subdued conversation about Hendar's fate. |
| `c14_outcastman045` | Gate Guard | `pair_conversation` | subdued | Faces Hester and exchanges a subdued conversation about Hendar's fate. |
| `c21_igear` | Igear | `merchant_attend` | casual | The Undercity shopkeeper attends his merchant post among his crates and urns. |
| `c22_outcastshaleena` | Shaleena | `casual_idle_variety` | subdued | A skeptical outcast keeps a subdued idle in the Undercity. |
| `c23_tar04_sithcomm0` | Sith Patrol Leader | `guard_watch` | tense | Keeps a tense watch over the restricted area of the Undercity. |
| `c24_tar04_sithtrooper0` | Sith Trooper | `guard_watch` | focused | Keeps a focused watch in the restricted area. |
| `c25_tar04_sithtrooper0` | Sith Trooper | `guard_watch` | tense | Keeps a tense watch in the restricted area. |

## Flagged for Neon

- The three infected outcasts (`c03`, `c04`, `c05`) sit within 3.1 m of each other and form
  the module's `trio_huddle`, while the two farther infected outcasts (`c06`, `c07`) get
  `injured_or_exhausted` individually. All five are sick, so the trio uses a subdued tone to
  match the huddle of suffering rather than an active conversation.
- Hester and the Gate Guard face each other at 2.03 m and form the module's single
  `pair_conversation`. Their exchange is about Hendar's death, so the tone is subdued.
- Gendar (village leader) and Rukil (village prophet) have no role-specific preset, so they
  get `casual_idle_variety` with distinct tones. Igear is the only true merchant and gets
  `merchant_attend`.
- The two outcast beggars share dialogue with Shaleena in the scene dump, but each is given
  a separate idle rather than a pair, since they stand 3.17 m apart and are not facing.