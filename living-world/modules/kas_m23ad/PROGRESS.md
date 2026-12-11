# Progress — `kas_m23ad` (Kashyyyk - Hall of the Chieftain)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 9 |
| Active choreography assigned | 9 |
| `do_not_touch` | 0 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK kas_m23ad (9 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_kas23_chuunda_01` | Chuundar | `guard_watch` | tense | The chieftain holds the hall and reminds everyone what opposing him cost. |
| `c01_kas23_gorwook_01` | Gorwooken | `casual_idle_variety` | subdued | An advisor waits quietly at court beside the Czerka guard. |
| `c02_zaalbar` | Zaalbar | `guard_watch` | focused | Stands armed beside Chuundar after delivering news of Freyyr's death. |
| `c03_kas23_czerkaloy` | Czerka Guard | `guard_watch` | tense | An occupier watching his surroundings among the Wookiees. |
| `c04_kas23_wookguard2` | Wookiee Guard | `guard_watch` | tense | Posts beside his fellow guard 1.6 m away, watching the room. |
| `c05_kas23_wookguard2` | Wookiee Guard | `guard_watch` | focused | Keeps the hall orderly beside the storage bins. |
| `c06_kas23_wookguard` | Wookiee Guard | `guard_watch` | casual | Holds a relaxed post near the wicker bins. |
| `c07_kas23_wookguard` | Wookiee Guard | `guard_watch` | casual | Stands his post 1.6 m from his fellow guard. |
| `c08_kas23_czerkaloy` | Czerka Guard | `guard_watch` | casual | Stands beside Gorwooken 2.7 m away, watching the court. |

Every NPC in this module is active: no script locks, no non-humanoids. No two NPCs are
mutually facing, so no pairs formed; the guards post side by side with varied tones instead.

## Flagged for Neon

- Nobody in the hall faces anybody else, so the whole module is posted side by side. Neon
  should confirm the eight guard watches and the chieftain read as a busy hall rather than
  a row of frozen figures.
