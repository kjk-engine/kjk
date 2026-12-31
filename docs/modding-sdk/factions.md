# Factions, reputation and who fights whom

This guide is for mods that add guilds, armies, gangs, wanted players, duels or wars between
groups of players. The functions belong to the interface `kjk.faction@1`. Scripts
(`tier2-spec.md`) and WebAssembly modules (`tier3-spec.md`) share them.

- A faction is a record that a mod adds. It has ranks.
- A character can be a member of up to 8 factions.
- Each faction remembers the fame and the infamy of each character.
- A mod can start a duel, a war, a truce or a bounty between two sides.
- A mod can put the players into groups that fight each other.
- A mod can make safe zones, protect characters of its story, and disguise a character.

The game asks one rule who fights whom. Characters, turrets, squads, missiles, the lock-on, the
colours on the screen and the damage all use it. In KOTOR and TSL without such a mod nothing
changes.

## A faction as a record

A faction is a record of the kind `faction` in a file `records/*.rec.toml`. The mod needs
`records = true` under `[capabilities]`.

```toml
schema = 1
[[records]]
record = "city:faction/watch"
[records.fields]
name = "City Watch"
attack_at_infamy = 600
friendly_at_fame = 250
can_pardon = true
default_relations = { "city:faction/smugglers" = -800 }

[records.fields.ranks.recruit]
rank = 0
title = "Recruit"

[records.fields.ranks.captain]
rank = 1
title = "Captain"
min_fame = 500
max_infamy = 100
```

| Field | Meaning |
|---|---|
| `name`, `icon`, `tags` | The name and the picture that players see, and words by which mods can sort factions. |
| `attack_at_infamy` | The members attack a character on sight whose infamy has reached this number and is higher than the fame. Without this field they never attack because of infamy. |
| `friendly_at_fame` | The members are friends of a character whose fame has reached this number. |
| `infamy_decay_per_day` | How much infamy the faction forgets in each day on the campaign's clock. The default is 0. |
| `can_pardon` | Whether `pardon` works for this faction. |
| `territory` | The places that the faction rules, as a list. Each is the name of an area, such as `"tar_m02aa"`, or the id of a star system. When the faction looks for somebody who is in one of these places, everybody there may attack that character. |
| `default_relations` | What the faction thinks of other factions, from -1000 to 1000. At -500 and below they are enemies. At 500 and above they are friends. When both factions name each other, the lower number counts. |
| `ranks` | The ranks. Each has a name of its own, so another mod can change one rank and leave the others as they are. |
| `game_faction` | The faction stands for this row of the game's own table `repute.2da`. Every character of that row is a member. |

A rank has these fields.

| Field | Meaning |
|---|---|
| `rank` | The number of the rank. A higher rank has a higher number. |
| `title` | The title that players see. |
| `min_fame`, `max_infamy` | What a character needs for the rank. |

Every faction of KOTOR and TSL has a record too. Their ids begin with `kjk.kotor:faction/`, and
the names are those of the rows of `repute.2da` in small letters.

- Both games have `player`, `hostile_1`, `friendly_1`, `hostile_2`, `friendly_2`, `neutral`,
  `insane`, `ptat_tuskan`, `glb_xor`, `surrender_1`, `surrender_2`, `predator`, `prey`, `trap`,
  `endar_spire`, `rancor`, `gizka_1`, `gizka_2`, `czerka`, `zone_controller` and `sacrifice`.
- Only TSL has members of `self_loathing`, `one_on_one` and `party_puppet`.

A mod can name them in `default_relations`. How they stand to each other is still decided by the
game's table and by the scripts of the area.

`kjk mod check` names every faction and every rank that does not exist.

## Reading

`who` is the number of a character or a vehicle. `faction` is the id of the record as a text, and
in a module it is `name_number` of the id. An owner is written as in `campaign.md`, section
"Owners". The owner `"faction:city:faction/watch"` stands for all members of that faction.

| In a script | In a module (`mod_abi::faction::faction`) | What it gives |
|---|---|---|
| `faction_reputation(owner, faction)` | `reputation(owner, faction)` | The fame and the infamy, each from 0 to 1000. A script gets a map with `fame` and `infamy`. |
| `faction_relation(a, b)` | `relation(a, b)` | What two factions think of each other now, from -1000 to 1000. |
| `faction_rank(who, faction)` | `rank(who, faction)` | The rank of a member. A script gets `()` when the character is no member. |
| `list_actor_factions(who)` | `of_character(who, rows)` | All factions of a character, each with `faction` and `rank`. |
| `relation_of(a, b)` | `regard(a, b)` | How one character or vehicle stands to another one. It is `itself`, `friend`, `neutral` or `enemy`. |
| `may_hurt(a, b)` | `may_hurt(a, b)` | Whether an attack of `a` that is meant for `b` does damage. This is another question than `relation_of`. Anybody may hurt a wanted player in the territory of the faction, but a trader there is still `neutral`. |
| `list_agreements(owner)` | `agreements(owner, skip, rows)` | The agreements in which an owner is a side. |
| `read_wanted(owner, faction)` | `wanted(owner, faction)` | The bounty that a faction offers for somebody, or nothing. "Wanted characters" below says what a character gets whose group is wanted. |
| `read_group(who)` | `group(who)` | The group of a player's character. |

## Changing

A mod asks for a change, and the game carries it out at the end of the tick. When the game refuses
it, the mod receives `change.refused` with `change=faction`, the name of the request as `request`
and a `reason` (`campaign.md`, "A mod asks and the game decides").

| In a script | In a module | What it does |
|---|---|---|
| `add_reputation(owner, faction, fame, infamy)` | `add_reputation_of(...)` | Changes both numbers. A change can be negative. |
| `add_fame(owner, faction, amount)` | `add_fame(...)` | Changes only the fame. |
| `add_infamy(owner, faction, amount)` | `add_infamy(...)` | Changes only the infamy. |
| `pardon(owner, faction)` | `pardon(...)` | The faction forgets all infamy. The record needs `can_pardon = true`. |
| `set_faction_relation(a, b, relation)` | `set_relation(...)` | Sets what two factions think of each other. |
| `add_faction_membership(who, faction, rank)` | `join(...)` | The character joins with this rank. |
| `set_faction_rank(who, faction, rank)` | `set_rank(...)` | A member gets another rank. |
| `remove_faction_membership(who, faction)` | `leave(...)` | The character leaves. |
| `start_agreement(number, kind, a, b, ends)` | `start(...)` | Starts an agreement of two sides. |
| `end_agreement(number)` | `end(number)` | Ends an agreement of this mod. |
| `set_wanted(owner, faction, bounty)` | `set_wanted(...)` | The members of the faction attack the owner. |
| `clear_wanted(owner, faction)` | `clear_wanted(...)` | They no longer look for the owner. |
| `set_group(who, group)` | `set_group(...)` | Puts a player's character into a group. Group 0 is the party. The highest number is 16,777,214. The reason is `group` when the number is higher. |
| `set_safe_zone(who, metres)` | `set_safe_zone(...)` | Nobody can hurt anybody within this distance of a character, a thing or a vehicle. With 0 metres the safe zone ends. |
| `set_protected(who, on)` | `set_protected(...)` | The story protects a character or a vehicle. Nobody can hurt it, and it can hurt nobody. With `false` that ends. |
| `set_disguise(who, faction)` | `set_disguise(...)` | Others take a character for a member of this faction. |
| `clear_disguise(who)` | `clear_disguise(...)` | The disguise ends. |
| `create_faction(id, title, like)` | `create(...)` | Makes a faction while the game runs, for example a guild of players. It has the ranks and the rules of the record `like`. The id has to begin with `my_mod:faction/`. |
| `remove_faction(faction)` | `remove(...)` | Removes a faction that this mod made. Its money disappears with it. |

The game keeps at most 16,384 entries of each kind. The kinds are the reputations, the relations,
the memberships, the bounties, the safe zones, the protected characters and the disguises. It
refuses one more entry with the reason `full`. An entry that is there already can still change.
When the owner is a faction that does not exist, the reason is `name`.

A faction that is removed leaves nothing behind. The money in its purse disappears. The same goes
for the money that a waiting trade would pay to the faction or give back to it. A faction that a
mod makes later with the same id begins without money. A mod that wants to keep the money moves
it to another owner with a trade, and removes the faction when the trade was accepted.

The save keeps all of this. A ship that flies to another server takes the memberships, the
reputation and the marks of the characters on board with it.

### Wanted characters

`set_wanted` marks a character, a vehicle, a group or a whole faction. The members of the faction
that looks for them attack everybody whom the mark is for. For a group this is every player's
character in the group, and for a faction it is every member. `read_wanted` answers for a character
in the same way.

- A character with a mark of its own gets the bounty of that mark.
- A character without one gets the highest bounty among the marks of its group and its factions.
- A character in disguise gets nothing, because the members of the faction do not know who it is.
  They do not attack it either.

For a group or a faction `read_wanted` gives only the mark of that group or faction.

### Characters in several areas

A system of a mod works for all areas that run (`campaign.md`). It can ask how two characters in
different areas stand to each other, and it can start an agreement between them. A bounty, a hunt
or a war between them counts as soon as they meet. A duel of two characters in different areas
starts and ends at once, and the reason is `place`. An event handler sees only the area of its
event, but the agreements that it asks for can also name characters in the other areas.

These are the reasons that only this interface has.

| Word | Meaning |
|---|---|
| `rank` | The faction has no such rank. |
| `reputation` | The fame of the character is too low for the rank, or the infamy is too high. |
| `member` | The character is no member, or is one already. |
| `number` | The mod has an agreement with this number already, or it has none. |
| `group` | The number of the group is too high. |

## Agreements

An agreement is a rule for two sides that comes before their factions. A side is a character, a
vehicle, a group or a faction.

| `kind` | The two sides |
|---|---|
| `duel`, `war`, `boarding`, `hunt` | They are enemies. |
| `truce` | They are friends. |
| `bounty` | The first side hunts the second one. Only the first side may attack, and the second one may fight back. The second side does not attack on sight. A bounty does not count between two players of the same group. |

The mod decides what the words mean for the players. The rules about helpers and about the
players' answers below are only for a duel and a war.

`ends` is a map, and it can be left out. An agreement without it runs until the mod ends it.

| Field | The agreement ends |
|---|---|
| `seconds` | after this time on the campaign's clock |
| `metres` | when the two characters are farther from each other |
| `health_percent` | when one of the two characters has less than this part of its vitality |

Some agreements end by themselves even without `ends`.

- An agreement ends when a character who is a side dies.
- A duel of two characters ends when they are no longer in the same area.
- A duel or a war ends when a side gives up.

```rhai
// Two players of one group fight until one of them has less than 10% of the vitality.
fn begins(challenger, other) {
    start_agreement(1, "duel", challenger, other, #{
        seconds: 120, metres: 30, health_percent: 10,
    });
}
```

The event `relation.agreement.ended` says why it ended. The reason is `time`, `distance`, `place`,
`health`, `death`, `surrender`, `faction`, or the id of the mod that ended it. `faction` means that
a mod removed the faction that was one of the sides. The fact `loser` is `side_a` or `side_b`. It
is there when one side died, fell below the vitality or gave up.

### The players accept a duel or a war

When both sides have players, all of these players have to accept a duel or a war before it
starts. For a group this is every player of the group. For a vehicle it is every player aboard, in
a seat or on foot in the rooms of a ship.
Whoever joins a faction accepts its wars with that, so nobody is asked for a faction. A duel with
an NPC starts at once.

- The mod receives `relation.agreement.asked` in the place of `relation.agreement.started`.
- Each player sees the question on the screen. The keys that accept or end a call to a
  conversation answer it. The console commands `challenge accept` and `challenge refuse` do the
  same.
- The duel starts with the last answer, and then the mod receives `relation.agreement.started`.
- When a player refuses, or when somebody has not answered after 60 seconds, the duel does not start.
  The mod receives `relation.agreement.refused`. The 60 seconds are the rule
  `world.factions.answer_ms`.
- `end_agreement` takes the question back.

With `agreements = "free"` under `[session]` the game asks nobody.

### Giving up

A player gives up with the console command `challenge giveup`. The side of that player loses the
duel or the war. A group loses when all of its players gave up. A vehicle loses when all players
aboard gave up, and a player in the rooms of a ship is one of them. A war between factions cannot be
given up.

### Helpers

A third character can help one side of a duel or a war. It heals somebody on that side or helps
somebody up, or it attacks somebody on the other side. The key `helpers` under `[session]` says
what happens then.

| `helpers` | What happens |
|---|---|
| `"free"` | Nothing. |
| `"joins"` | The helper joins that side, and the other side can attack it. The helper leaves the fight when its player gives up. The mod receives `relation.agreement.helper`. |
| `"refused"` | The help does nothing. An attack from outside does no damage. |

## Groups of players

Every player is in group 0 at first, which is the party of KOTOR. Players in the same group are
friends. How players in different groups stand to each other is a rule of the project.

```toml
[session]
players = "friends"
attack_mark_s = 60

[session.belongs_to]
reputation = "character"
```

`"neutral"` means that players in different groups do not count as enemies, but their attacks do
damage. With `"friends"` their attacks do no damage.

A group also has its own purse, its own pack and its own experience, as long as these belong to the
group (`[session.belongs_to]`). A player who joins a group brings nothing along. The last player who
leaves a group takes everything along. `campaign.md` has the complete rules under "Things of a
group".

These keys belong to the section `[session]`, which only one mod of a profile can have
(`campaign.md`, "The rules of a project").

| Key | Values | Meaning |
|---|---|---|
| `players` | `"friends"`, `"neutral"` or `"enemies"` | How players in different groups stand to each other when nothing else decides it. The default is `"friends"`. |
| `attack_mark_s` | 1 to 3,600 | A character who attacks somebody who was no enemy is an enemy of the victim, of its faction and of its group for this many seconds. Each new attack begins the time again. Without this key there is no such mark. |
| `reputation` | `"character"`, `"group"` or `"world"` | Whether a player's character has a reputation of its own, shares it with the group, or shares it with all players. The default is `"group"`, as in KOTOR. |

## Which rule decides

The first rule in this list that fits decides how two characters stand to each other.

1. Nobody can hurt a character in a safe zone, a character that the story protects, or a character
   in a private conversation (`conversations = "private"` in `campaign.md`). These characters can
   hurt nobody either.
2. An agreement between them decides. When there are several, the newest one counts. A bounty comes
   later.
3. Two players in the same group are friends.
4. They are enemies when at least one of these things is true.
   - One of them hunts the other one for a bounty. The target only fights back.
   - A faction of one of them wants the other one.
   - One of them attacked the other one, its faction or its group, and the mark still counts.
   - Two of their factions are enemies. The factions of the game count as well.
   - The infamy of one of them with a faction of the other one is high enough for an attack.
5. When a faction looks for one of them and this place is its territory, an attack does damage. They
   do not attack each other on sight.
6. They are friends when they have a faction in common, when two of their factions are friends, or
   when the fame of one of them with a faction of the other one is high enough.
7. For two players in different groups the key `players` decides. A crate of the project can decide
   it in the place of the key (`docs/SIM.md`, `NativeHooks::players`).
8. Two others leave each other alone.

An attack that a bounty or a territory allows makes nobody an enemy, so it gives no mark of
`attack_mark_s`.

Two characters who have nothing but a faction of the game stand to each other as in KOTOR.

A vehicle is on the side of the characters in its seats.

A disguised character counts as a member of the faction of the disguise and of no other faction.
Its fame and its infamy do not count, and no faction finds it. Its group and its agreements still
count.

## Seats and dock ports for members

A seat of a vehicle and a dock port can have the fields `faction` and `rank` (`docs/VEHICLES.md`).
Only a member with at least this rank can sit down there. Only a ship with such a member on board
can dock there. A refused ship sends `space.dock.refused` with the reason `no_clearance`.

```toml
[records.fields.seats.pilot]
kind = "pilot"
at = [0.0, 0.0, 0.4]
channels = ["flight"]
faction = "city:faction/watch"
rank = "captain"
```

## A finished example

`samples/mods/faction-ledger` is a mod with three guilds. A player joins a guild, rises in it and
leaves it on a screen of the mod. `screens.md` explains how such a screen works. Merchants sell to
members for less, because the module of the mod asks for the rank in `kjk_price_quote`. The Dock
Guild has a speeder that only its members can use, and its members are enemies of the Smugglers.

## Events

| Topic | Characters | Facts |
|---|---|---|
| `faction.reputation.changed` | The character, if it is one. | `owner`, `group`, `owner_faction`, `faction`, `fame`, `infamy`, `old_fame`, `old_infamy`, `reason` |
| `faction.rank.changed` | The member. | `faction`, `rank`, `old_rank`, `reason` |
| `faction.membership.changed` | The character. | `faction`, `joined`, `rank`, `reason` |
| `faction.relation.changed` | | `faction_a`, `faction_b`, `relation`, `old_relation`, `reason` |
| `faction.created` | | `faction`, `title`, `reason` |
| `faction.removed` | | `faction`, `reason` |
| `faction.disguise.changed` | The character. | `disguised`, `reason`, and `faction` when the character is disguised now |
| `relation.agreement.asked`, `relation.agreement.started` | The two sides that are characters. | `kind`, `number`, `by`, `side_a`, `side_b`, `reason` |
| `relation.agreement.ended` | The two sides that are characters. | The same, and `loser` when one side lost. |
| `relation.agreement.refused` | The player who refused. | The same as `relation.agreement.started`. The `reason` is `refused`, `time` or the id of a mod. |
| `relation.agreement.helper` | The helper. | The same, and `side` and `joined`. The `reason` is `help` or `surrender`. |
| `relation.safe_zone.changed` | The middle of the zone. | `metres`, `reason` |
| `relation.protected.changed` | The character. | `protected`, `reason` |
| `relation.wanted.changed` | The character, if it is one. | `owner`, `group`, `owner_faction`, `faction`, `bounty`, `wanted`, `reason` |
| `relation.group.changed` | The player's character. | `group`, `old_group`, `reason` |
| `relation.group.defeated` | The first character of the group. | `group` |

`reason` is the id of the mod that asked for the change, or `time` when the game did it because
time passed. An agreement that ended also has the reasons under "Agreements" above.

`owner` says whose reputation or whose bounty changed. It is `character`, `group`, `faction` or
`world`. A vehicle with a bounty also has the word `character`. `group` is the number of the group,
and it is there only when the owner is a group.
`owner_faction` is the id of the faction, and it is there only when the owner is a faction.
`faction` is always the faction that thinks well or badly of the owner, or that looks for it.

`side_a` and `side_b` name the two sides of an agreement.

| A side | Text |
|---|---|
| A character or a vehicle | `holder:` and its number, such as `holder:7` |
| A group of players | `group:` and its number, such as `group:2` |
| A faction | `faction:` and its id, such as `faction:city:faction/guild` |

`start_agreement` takes `group:2` and `faction:city:faction/guild`, but it does not take
`holder:7`. A mod reads the number of a character or of a vehicle from the characters of the event
(`ctx.actors`).

## What the other players' games know

The host decides. Each player's game receives who fights whom among the characters in the area
where the player is, and only when that changes. It gives the same answers as the host, so the
colours on the screen are right at once. The numbers for fame and infamy stay on the host.
