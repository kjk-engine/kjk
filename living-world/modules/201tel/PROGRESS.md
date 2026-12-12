# Progress — `201tel` (Citadel Station - Dock Module)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 20 |
| Active choreography assigned | 8 |
| `do_not_touch` | 12 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK 201tel (20 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_baycontrol` | Bay Control | `work_console` | focused | Bay Control attends the bay control computer panel and holds visitors in place while Lieutenant Dol Grenn is awaited. |
| `c07_201_tsf_ith` | TSF Officer{Ithorian Guard} | `guard_watch` | subdued | The Ithorian TSF guard keeps watch after the commotion over the restoration project droid has passed. |
| `c08_tsfdockguard2` | TSF Officer{Dock Guard} | `guard_watch` | tense | The TSF dock guard watches the off-limits dock while the ongoing TSF investigation is underway. |
| `c09_dockduros` | Duros{Dock} | `merchant_attend` | casual | The Duros dock attendant tends the desk of Czerka's Docking Bay 3 and sends visitors along. |
| `c10_ith_bay` | Ithorian Bay Control | `casual_idle_variety` | subdued | The Ithorian bay control operator stands at his control panel and devotes his attention to running the docking bay. |
| `c11_duros_bay` | Bay Control{Duros} | `work_console` | tense | The Duros bay controller works the bay control panel and is short with visitors because of a tight schedule. |
| `c13_tsfdockguard2` | TSF Officer{Dock Guard} | `guard_watch` | focused | The second TSF dock guard stands watch at the restricted docking bay. |
| `c14_czerka_dock` | Czerka Officer{Dock} | `guard_watch` | focused | The Czerka officer stands watch at the private docking bay and checks visitors for authorization. |

## Flagged for Neon

- `c10_ith_bay` is a non-humanoid Ithorian, but as a prominent stationary bay control
  operator with dialogue he earned the `casual_idle_variety` exception rather than staying
  `do_not_touch`.
- The two TSF dock guards (`c08_tsfdockguard2` and `c13_tsfdockguard2`) stand about 2.9 m
  apart but are not mutually facing, so they were left as separate guard watches instead of
  being forced into a pair.
- No corpses among the eligible NPCs. All twelve `do_not_touch` entries are script-locked
  travelers, droids, and Ithorians.
