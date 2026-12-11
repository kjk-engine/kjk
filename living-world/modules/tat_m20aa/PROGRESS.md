# Progress — `tat_m20aa` (Tatooine - Sand People Enclave)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 29 |
| Active choreography assigned | 9 |
| `do_not_touch` | 20 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK tat_m20aa (29 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| c09_tat20_09first_01 | Sand People Guard | guard_watch | tense | A SandPeople guard stands watch at the enclave, alert to the player. |
| c12_tat20_09warr_03 | Sand People Warrior | guard_watch | focused | An armed SandPeople warrior stands watch over the enclave grounds. |
| c13_tat20_09warr_05 | Sand People Warrior | guard_watch | subdued | An armed SandPeople warrior holds a quiet, watchful post. |
| c14_tat20_09warr_02 | Sand People Warrior | guard_watch | focused | An armed SandPeople warrior stands watch near the edge of the enclave. |
| c16_tat20_09warr_06 | Sand People Warrior | guard_watch | tense | An armed SandPeople warrior keeps a tense watch over the enclave. |
| c23_tat20_09warr_07 | Sand People Warrior | guard_watch | focused | An armed SandPeople warrior stands watch beside the enclave's stored goods. |
| c24_tat20_09warr_07 | Sand People Warrior | guard_watch | tense | An armed SandPeople warrior stands watch near the Chieftain's area. |
| c25_tat20_09warr_07 | Sand People Warrior | guard_watch | subdued | An armed SandPeople warrior holds a quiet watchful post. |
| c26_tat20_09warr_07 | Sand People Warrior | guard_watch | focused | An armed SandPeople warrior stands watch near another warrior. |

## Flagged for Neon

- The three Jawas and the two Bantha are non-humanoid or scripted beasts, so they stay do_not_touch.
- The SandPeople Chieftain, the SandPeople Females, and the remaining SandPeople Warriors are scripted, so they stay do_not_touch.
- All nine eligible SandPeople are armed posted enforcers, so guard_watch was chosen for each. Tones were varied across the enclave to avoid a uniform crowd.
- The warriors c23 and c24 stand beside household props (clay urns, wicker bins, baskets). inspect_prop on those props was considered, but guard_watch was kept because their dialogue marks them as posted guards who ignore the player.
- The only eligible pair within 5 m is c25 and c26 at 4.8 m. They were given different tones, so the crowd uniformity rule does not fire.
