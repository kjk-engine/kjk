# Progress — `lev_m40aa` (Leviathan - Prison Block)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 23 |
| Active choreography assigned | 17 |
| `do_not_touch` | 6 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 2 |
| Validator result | `OK lev_m40aa (23 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_saulkarath401` | Saul Karath | `casual_idle_variety` | subdued | Saul Karath is a captured officer held in the brig, and he stands quietly in his cell after the war turned against him. |
| `c12_bastila` | Bastila | `meditate` | subdued | Bastila is a Jedi held captive on the Leviathan, and she meditates in her cell to keep her composure after the torturer's work. |
| `c14_carth` | Carth | `injured_or_exhausted` | subdued | Carth was tortured aboard the Leviathan and stands weary in the brig, barely recognized by old acquaintances. |
| `c11_sithcomm` | Technician | `casual_idle_variety` | focused | The Sith communications technician stands at his post in a corridor, armed and attentive to his duties. |
| `c04_levrodian` | Rodian Prisoner | `casual_idle_variety` | lively | The Rodian prisoner chatters from his cell, eager to bargain for his freedom and offer an ICE breaker. |
| `c05_lev40_starguard` | Sith Trooper | `guard_watch` | tense | The Sith trooper keeps a tense watch at his post guarding the prison block. |
| `c06_lev40_starguard` | Sith Trooper | `guard_watch` | focused | The Sith trooper keeps a focused watch over the deck near the power conductors. |
| `c07_lev40_starguard` | Sith Trooper | `guard_watch` | focused | The Sith trooper stands a lone focused watch at his post on the ship's deck. |
| `c08_lev40_starguard` | Sith Trooper | `guard_watch` | tense | The Sith trooper keeps a tense watch beside his fellow trooper at the prison block post. |
| `c09_lev40_starguard` | Sith Trooper | `guard_watch` | casual | The Sith trooper keeps an easy watch at his post near the hangar, armed but unhurried. |
| `c01_sithcommander` | Sith Commander | `trio_huddle` | tense | The Sith commander huddles with two troopers over the capture of Bastila and Carth, alert for treachery. |
| `c02_sithtrooper1` | Sith Trooper | `trio_huddle` | tense | This trooper joins the commander's huddle, reporting on the prisoners taken aboard the Leviathan. |
| `c03_sithtrooper2` | Sith Trooper | `trio_huddle` | tense | This trooper joins the commander's huddle, reporting on the capture and the search for treachery. |
| `c17_lev40_idletech` | Technician | `trio_huddle` | focused | This technician huddles with two colleagues beside a zone console, conferring over work on the ship. |
| `c18_lev40_idletech` | Technician | `trio_huddle` | focused | This technician huddles with two colleagues beside a zone console, conferring over ship work. |
| `c19_lev40_idletech` | Technician | `trio_huddle` | focused | This technician huddles with two colleagues beside a zone console, conferring over ship work. |
| `c10_sithcomf` | Technician | `work_console` | focused | The Sith technician works at the brig terminal, monitoring the prison block. |

## Flagged for Neon

- Bastila (`c12_bastila`) gets `meditate` because she is a Jedi held in the brig. The
  torturer is scripted and stands more than five metres away, so the cell reads as quiet
  enough for a Jedi to meditate. Confidence is held at 0.65 as a judgment call.
- Carth (`c14_carth`) gets `injured_or_exhausted` from the torture context (he stands at
  the torture cage, and Saul Karath notes the months "have not been kind in your case").
  His own dialogue sample is empty, so this rests on scene context rather than a line that
  says "weary".
- Saul Karath (`c00_saulkarath401`) and the Rodian prisoner (`c04_levrodian`) are both
  caged characters given `casual_idle_variety` with distinct tones (subdued and lively).
  The Detention Terminal is 3.74 m from Saul, just past the 3.5 m `inspect_prop` range.
