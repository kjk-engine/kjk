# Progress — `232tel` (Telos - Underground Base)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 45 |
| Active choreography assigned | 0 |
| `do_not_touch` | 45 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK 232tel (45 assignments, 0 warnings)` |

### Active assignments

No active assignments. Every NPC in this module is a corpse, a droid, a turret, or a scripted
figure, so the whole module stays `do_not_touch`.

## Flagged for Neon

- This module ends with zero active NPCs, and that is honest. The Underground Base is a
  crash site: the five eligible NPCs are all Czerka corpses (`c09`, `c10`, `c17`, `c33`,
  `c36`), humanoid bodies with no dialogue, so per the corpse rule they stay `do_not_touch`.
- Two corpses sit beside salvage packs (`c09` and `c36` are 1.2 m from a salvage pack, `c17`
  is 1.6 m away), so `inspect_prop` would be geometrically valid, but a corpse examining a
  prop reads oddly, so they stay untouched.
- The remaining 40 NPCs are locked: 38 are `[NON-HUMANOID]` (Telos turrets, military droids,
  a tank droid, and destroyed or inactive droid variants), and 2 are `[LOCK:SCRIPTED]` (the
  Czerka Salvage Crew `c43` and the Damaged HK Protocol Droid `c44`). All stay
  `do_not_touch`.