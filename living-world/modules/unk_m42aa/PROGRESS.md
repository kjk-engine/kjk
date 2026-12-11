# Progress — `unk_m42aa` (Unknown World - Elder Settlement)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 28 |
| Active choreography assigned | 20 |
| `do_not_touch` | 8 |
| `pair_conversation` pairs formed | 1 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK unk_m42aa (28 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| c00_unk42_redelder | Elder Councillor | casual_idle_variety | focused | An Elder Councillor stands in the settlement and sees Revan off toward the Temple. |
| c08_unk42_redelder3 | Elder Councillor | casual_idle_variety | casual | An Elder Councillor mingles calmly with the other councillors. |
| c09_unk42_redelder2 | Elder Councillor | casual_idle_variety | subdued | An Elder Councillor keeps a quiet, collected presence among the elders. |
| c02_unk42_breed01 | Rakatan Warrior | guard_watch | tense | An armed Rakatan warrior stands watch beside the cage he was held in. |
| c03_unk42_breed02 | Rakatan Warrior | guard_watch | focused | An armed Rakatan warrior keeps a watchful post beside the empty cage. |
| c04_unk42_breed03 | Rakatan Warrior | guard_watch | subdued | An armed Rakatan warrior stands calmly beside his cage. |
| c05_unk42_rakbreed01 | Researcher Ll'awa | casual_idle_variety | focused | Researcher Ll'awa stands attentively in the settlement after greeting Revan. |
| c06_unk42_rakbreed02 | Elder Researcher | pair_conversation | focused | An Elder Researcher talks over the Temple data with a fellow Elder Researcher. |
| c07_unk42_rakbreed03 | Elder Researcher | pair_conversation | focused | An Elder Researcher discusses the new data with a fellow Elder Researcher. |
| c10_rakata | Elder Rakata | casual_idle_variety | lively | An Elder Rakata goes about the settlement with hopeful energy. |
| c11_rakata | Elder Rakata | casual_idle_variety | casual | An Elder Rakata moves through the settlement at a relaxed pace. |
| c12_rakata | Elder Rakata | casual_idle_variety | focused | An Elder Rakata tends to his work near the elder droid. |
| c13_rakata | Elder Rakata | casual_idle_variety | subdued | An Elder Rakata keeps a calm, quiet presence in the settlement. |
| c14_rakata | Elder Rakata | casual_idle_variety | casual | An Elder Rakata stands near the food stores at an easy pace. |
| c15_rakata | Elder Rakata | sit_relax | subdued | An Elder Rakata rests on a Rakata bench beside the stored jars. |
| c16_rakata | Elder Rakata | casual_idle_variety | lively | An Elder Rakata stands near the Rakata flag with hopeful energy. |
| c17_rakata | Elder Rakata | casual_idle_variety | focused | An Elder Rakata keeps an attentive presence beside the flag. |
| c18_rakata | Elder Rakata | casual_idle_variety | casual | An Elder Rakata stands at ease near the Rakata flag. |
| c19_rakata | Elder Rakata | casual_idle_variety | subdued | An Elder Rakata keeps a calm, quiet presence in the settlement. |
| c20_rakata | Elder Rakata | casual_idle_variety | lively | An Elder Rakata moves through the settlement with hopeful energy. |

## Flagged for Neon

- The three Rakatan Warriors stand beside cages, and their dialogue spans three states: pleading to be released ("Release us!"), hostile ("the wrath of the Rakata will consume you"), and freed ("Thank you for saving me"). They were given guard_watch because they are armed warriors, but the caged-versus-freed ambiguity may warrant a different treatment.
- The three Elder Councillors (c00, c08, c09) stand 3.6 m and 3.7 m from each other, just outside the 3.5 m pair range, so no conversation pair was formed among them.
- The two Elder Researchers (c06, c07) face each other at 1.4 m and form the module's one conversation pair.
- Keeper Orsaa and the three Elder Worshippers are scripted, and the four Elder Droids are non-humanoid, so all eight stay do_not_touch.
- The Elder Rakata c15 rests on a Rakata bench 2.1 m away, which is inside the 2.5 m sit_relax range.
