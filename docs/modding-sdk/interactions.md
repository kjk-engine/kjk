# Interactions between characters

This guide is for mods with stealth takedowns, hostage grabs, stun batons, pickpocketing or players
who help each other up. The functions belong to the interface `kjk.interact@1`. Scripts
(`tier2-spec.md`) and WebAssembly modules (`tier3-spec.md`) share them.

- Two characters can do a move together. Nothing else moves them meanwhile.
- A character can be unconscious. It is out of the fight, and it is not dead.
- A mod can hide a character, make a noise and deal a blow that nobody else notices.
- A mod does not replace the combat of the game. Everything here works in real-time combat and in
  Classic combat.

In KOTOR and TSL without such a mod nothing changes.

The sample `samples/mods/stealth-takedown` uses all of this.

## Reading

`who` is the number of a character.

| In a script | In a module (`mod_abi::interact::interact`) | What it gives |
|---|---|---|
| `list_near(who, metres)` | `near(who, metres, buffer)` | The characters within this distance, up to 100 metres. The nearest one comes first, and there are at most 64. Dead characters are among them, and `who` is not. |
| `read_actor_state(who)` | `state_of(who)` | Where a character is and how it is. See the next table. |
| `has_noticed(who, other)` | `has_noticed(who, other)` | Whether `who` sees `other` now. The game's rules for awareness and stealth decide. |
| `read_actor_hold(who)` | `hold_of(who)` | What holds a character. It gives nothing when the character is free and awake. |

`read_actor_state` gives nothing for a character that is not here. A script gets a map, and a
module gets a `StateRow`.

| In a script | In a module | Meaning |
|---|---|---|
| `x`, `y`, `z` | `at_m` | The place, in metres. |
| `yaw` | `yaw_deg` | Where the character looks, in degrees. |
| `vitality`, `most_vitality` | the same | The vitality that is left, and the most that it can be. |
| `alive` | `actor_state::ALIVE` | The character is awake and not dead. |
| `unconscious` | `actor_state::UNCONSCIOUS` | A mod made it unconscious. |
| `held` | `actor_state::HELD` | A move with another character holds it. |
| `stealth` | `actor_state::STEALTH` | It is in stealth. |
| `in_combat` | `actor_state::IN_COMBAT` | It is in a fight. |
| `protected` | `actor_state::PROTECTED` | The story needs it. Damage does nothing to it, or it always keeps 1 point of vitality. |
| `droid` | `actor_state::DROID` | It is a droid. |
| `beast` | `actor_state::BEAST` | Its body has no skeleton of a human, so the animations for humans do not fit. |

`read_actor_hold` has these fields.

| In a script | In a module | Meaning |
|---|---|---|
| `held`, `partner` | `partner` | The other character of the move. |
| `hold_left_ms` | the same | How long the move still goes on, in milliseconds. |
| `flags` | the same | What the move does to the two characters. |
| `is_mine` | the same | Whether this mod began the move. |
| `unconscious`, `unconscious_left_ms` | `faint_left_ms` | How long the character stays unconscious. |

## A move of two characters

A mod asks for a move with `begin_paired_action`. The game carries it out at the end of the tick.

```rhai
// The attacker stands 0.6 metres behind the target, and both look the same way.
begin_paired_action(#{
    actor: attacker,
    target: target,
    forward: -0.6,
    facing: "same_way",
    duration_ms: 1400,
    actor_animation: "stealth-takedown:anim/neck_hold",
    target_animation: "stealth-takedown:anim/held_by_neck",
    flags: ["lock_move", "lock_turn", "break_on_damage", "silent"],
});
```

A module calls `begin` with a `Move`. The two names in `animations` are for the actor and for the
target, and an empty name leaves a character in its pose. `offset_m` has the metres `forward`,
`left` and `up` in this order.

```rust
use mod_abi::interact::{PairFacing, hold_flags, interact};

fn grab(attacker: u32, target: u32) -> Result<(), i32> {
    interact::begin(&interact::Move {
        actor: attacker,
        target,
        offset_m: [-0.6, 0.0, 0.0],
        facing: PairFacing::SameWay,
        duration_ms: 1_400,
        animations: ["stealth-takedown:anim/neck_hold", "stealth-takedown:anim/held_by_neck"],
        flags: hold_flags::LOCK_MOVE | hold_flags::LOCK_TURN | hold_flags::SILENT,
    })
}
```

| Field | Meaning |
|---|---|
| `actor`, `target` | The two characters. The game moves the first one to its place beside the second one. |
| `forward`, `left`, `up` | Where the first character stands, in metres from the second one. `forward` goes to where the second one looks. When all three are left out, the first character stays where it is. |
| `facing` | `each_other`, `same_way` or `as_they_are`. |
| `duration_ms` | How long the move is. The most is 10,000 ms. |
| `actor_animation`, `target_animation` | The two animations. Without a name, a character keeps its pose. |
| `flags` | A list of the words in the next table. |

| Word | In a module (`hold_flags`) | What it does |
|---|---|---|
| `lock_move` | `LOCK_MOVE` | The two characters do not walk. |
| `lock_turn` | `LOCK_TURN` | They do not turn. |
| `invulnerable` | `INVULNERABLE` | Nobody hurts them, except each other and the mod. |
| `break_on_damage` | `BREAK_ON_DAMAGE` | The move ends when a third character hurts one of them. |
| `silent` | `SILENT` | The move is no attack, so nobody raises an alarm because of it. |

A name of an animation has two parts. The id of an animation that a mod adds is such a name, for
example `my-mod:anim/grab` (`animations.md`). `ja:` is followed by the name of an animation of Jedi
Academy, such as `ja:BOTH_KYLE_PA_1`. `kotor:` is followed by a name from the game's table
`animations.2da`, such as `kotor:pause1`.

The two characters do nothing else during the move. They do not attack, use items or talk, and
their minds wait. The game checks a move before it begins.

- Both characters are alive, awake and free. None of them sits in a vehicle.
- They are at most 3 metres apart and see each other.
- The place for the first character is on the floor, and there is room for its body.

`cancel_actor_lock(who)` ends a move of the same mod for both characters. In a module this function
is `cancel(who)`.

## Work during a move

A move only holds the characters and plays the animations. The mod decides what happens in it.

A module names a component in its `mod.toml` and has the function `kjk_actor_tick`. The game calls
it in every tick for the characters that have the component. It does not call it at all while no
character has one.

```toml
[components.takedown]
size = 16
sync = "authority_only"

[wasm.hooks]
kjk_actor_tick = 0

[wasm.actors]
components = ["takedown"]
```

```rust
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_actor_tick(input: *const u8, _: u32, _: *mut u8, _: u32) -> i32 {
    // SAFETY: this is the argument of the host.
    let actors = unsafe { mod_abi::interact::actors(input) };
    for row in actors.rows {
        // `row.who` is the character, and `actors.ctx.now_ms` is the time.
    }
    0
}
```

`[wasm.actors]` can name 8 components. A call has at most 64 characters and 100,000 units of fuel.
When there are more characters, the game calls the function again in the same tick. To read a few
components of each of 64 characters can use up the fuel of a call. A module with much to read should
do a part of it in each tick, for example the characters whose number has the remainder `tick % 4`
when it is divided by 4. All mods
together have 400,000 units of fuel for this in a tick. The work that does not fit is left out in
this tick, and the console command `mods costs` counts it. Another mod is the first one in the next
tick, so all of them have turns.

The function can read and change the components and the values of the mod, and it can ask for
changes. It does not run while the game is paused.

A script has no such function. It uses the events `actor.held` and `actor.released`.

## Unconscious characters

`set_unconscious(who, duration_ms, wakes_on_damage)` makes a character fall. With a duration of 0
it lies there until a mod wakes it. `wake_actor(who)` wakes it. It also wakes a character of the
players that lies there after a defeat (`campaign.md`, "Defeat"). In a module these functions are
`set_unconscious(who, duration_ms, wakes_on_damage)` and `wake(who)`.

- It is no part of the fight. When the last enemy is unconscious, the fight is over.
- It does not count as killed. The script for its death does not run, and nobody gets experience
  points.
- A bag with the goods that it carries stands beside it, as it does after a death. The player can
  take them. What the character wears and holds stays on it, and so do the goods that it would
  never drop. A member of the party leaves no bag.
- With `wakes_on_damage` it wakes up when somebody hurts it. In each case damage can kill it.
- The game is not lost while a player is unconscious.

## Stealth, noise and silent blows

| In a script | In a module | What it does |
|---|---|---|
| `set_stealth(who, enabled, force)` | `set_stealth(who, enabled, force)` | The character begins to hide or stops. With `force` it can hide without a stealth unit and in the middle of a fight. |
| `emit_noise(source, x, y, z, metres)` | `make_noise(noise)` | Everybody within this distance hears the noise. The enemies of `source` go there to look, unless they are in a fight. The most is 100 metres. |
| `deal_blow(by, to, damage, silent)` | `deal_blow(by, to, damage, silent)` | A blow that always hits and does exactly this damage. It works against neutral characters too. Nobody raises an alarm because of a silent blow. |

Friends cannot hurt each other with `deal_blow` while friendly fire is off in the options.

## Events

| Topic | Characters | Facts |
|---|---|---|
| `actor.held` | The one who does the move, and the other one. | `mod`, `duration_ms` |
| `actor.released` | The same. | `reason`: `time`, `mod`, `damage`, or `partner` when one of the two died or left |
| `actor.unconscious` | The character, and the other one of the move that held it. | `mod`, `duration_ms` (`none` when it does not wake by itself) |
| `actor.woke` | The character. | `reason`: `time`, `damage` or `mod` |
| `actor.stealth.changed` | The character. | `mod`, `enabled` |
| `actor.heard` | The one who heard the noise, and the one who made it. | `mod`, `goes` (`true` when it goes to look) |

When the game refuses a change, the mod receives `change.refused` with `mod`, `change=interact`,
`request` and `reason`. The first actor of the event is the character that the change is about.
`campaign.md` lists the words for `request` under "A mod asks and the game decides".

| Reason | Meaning |
|---|---|
| `holder` | A character is not here, it is dead, or it is unconscious and cannot do this. |
| `held` | A move or a vehicle holds the character already, or another mod began the move. |
| `too_far` | The two characters are more than 3 metres apart. |
| `sight` | They do not see each other. |
| `room` | There is no floor or no room at the place of the first character. |
| `animation` | There is no animation with this name. |
| `rules` | The two are friends, and friendly fire is off. |
| `not_now` | The change makes no sense now. For example, the mod wants to wake a character that is awake. The same word comes when a move names one character twice, when its duration is not between 1 and 10,000 ms, when it puts the first character more than 3 metres away from the second one, or when a noise reaches farther than 100 metres. |

## Limits

- A save keeps moves, unconscious characters and everything else in the middle.
- In co-op every player sees the same move.
- An animation of a mod is only drawn. The game's rules for hits use the pose that the character
  had before the move.
