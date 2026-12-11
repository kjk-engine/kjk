# Progress — `korr_m35aa` (Korriban - Sith Academy)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 36 |
| Active choreography assigned | 3 |
| `do_not_touch` | 33 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK korr_m35aa (36 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c22_kor35_sithguard` | Sith Guard | `guard_watch` | focused | The Sith Guard controls the academy gate and admits only students accompanied by a Sith Master. |
| `c23_kor35_sithguard` | Sith Guard | `guard_watch` | tense | A second Sith Guard stands watch at another academy entrance and serves the Sith. |
| `c06_kor35_victim` | Sith Victim | `casual_idle_variety` | subdued | The Sith Victim idles inside a cage, imprisoned and unable to respond to visitors. |

## Flagged for Neon

- The Sith Victim's only dialogue line is a bracketed placeholder ("The Mandalorian is
  imprisoned and cannot respond."), so the subdued idle is a low-confidence reading of an
  imprisoned prisoner rather than a scripted character.
- The remaining 33 NPCs are all locked by script routines (teachers, dueling students,
  captives, and the other guards) and were left to the engine.
