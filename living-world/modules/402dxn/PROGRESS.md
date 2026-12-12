# Progress — `402dxn` (Dxun - Jungle)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 40 |
| Active choreography assigned | 3 |
| `do_not_touch` | 37 |
| `pair_conversation` pairs formed | 1 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK 402dxn (40 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c03_kelborn` | Kelborn | `guard_watch` | `tense` | Kelborn is a Republic soldier holding the jungle perimeter, and he keeps watch for the Omnitskidi scouts he has been fighting. |
| `c36_tobin` | Colonel Tobin | `pair_conversation` | `tense` | Colonel Tobin stands face to face with his captain and gives him orders about the Jedi and their ally. |
| `c37_cs_capt` | Captain{Cut Scene} | `pair_conversation` | `tense` | The captain listens to Colonel Tobin's orders while standing right in front of him. |

## Flagged for Neon

- Two eligible NPCs are corpses and stay `do_not_touch`: the dead scout (`c38_om_scout_dead`,
  a humanoid body with no dialogue, 1.3 m from Kelborn) and the Dead Mandalorian
  (`c34_dead_mandy`, a humanoid body with no dialogue whose own body doubles as a salvage
  container 0.1 m away). Per the corpse rule they are left to the engine.
- The Captain (`c37_cs_capt`) is a cutscene figure ("Captain{Cut Scene}") with no dialogue of
  its own. It is tagged `[ELIGIBLE]` and stands mutually facing Colonel Tobin at 1.7 m, so I
  paired the two for Tobin's order-giving. If the engine drives this captain only inside a
  cutscene, Neon may prefer to leave it `do_not_touch`.
- The rest of the module is locked or non-humanoid: 30 `[NON-HUMANOID]` creatures and droids
  (maalorass beasts, Cannok droids, young Boma, turrets, a tank droid), 5 `[LOCK:SCRIPTED]`
  figures (Kumus, Zakkeg, and three quest Young Boma), and the two corpses above. Only three
  NPCs are active, which is honest for a jungle module dominated by beasts and droids.