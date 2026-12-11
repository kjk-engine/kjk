# Progress — `korr_m33aa` (Korriban - Dreshdae)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 30 |
| Active choreography assigned | 6 |
| `do_not_touch` | 24 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK korr_m33aa (30 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c01_kor33_czerkagrd` | Czerka Guard | `guard_watch` | tense | An armed soldier keeps a tense watch at the starport to protect Czerka interests. |
| `c04_kor33_lashowe` | Lashowe | `casual_idle_variety` | lively | A colonist points out the newcomers to his friends with a lively idle in the plaza. |
| `c07_kor33_czerkarep` | Czerka Representative | `work_console` | focused | Stands at the Inform 3 terminal, working it while passing on news about the academy and Edean. |
| `c20_lurze` | Lurze Kesh | `merchant_attend` | focused | A Rodian trader attends his post near the cantina sign while waiting on a long-overdue spice shipment. |
| `c21_kor33_bartender` | Mika Dorin | `merchant_attend` | casual | The cantina bartender attends her post while swapping colony rumors with the patrons. |
| `c25_kor33_toll` | Toll Apkar | `cantina_patron` | lively | A pazaak player keeps a lively presence beside his card table in the cantina area. |

## Flagged for Neon

- The Czerka Representative (`c07`) was assigned `work_console` against the Inform 3
  terminal at 2.39 m. The validator required an explicit `target_placeable_id`, which the
  spec now provides.
- Lurze Kesh (`c20`) is a trader waiting on a shipment rather than a shopkeeper, so he gets
  `merchant_attend` as the closest business-post preset.