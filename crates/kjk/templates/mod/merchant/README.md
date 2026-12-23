# {{NAME}}

This mod adds a merchant with a shop to {{GAME_NAME}}. The merchant's name is Daro Venn, and he stands here: {{PLACE}}. His shop sells medpacs and buys what the player wants to sell. kjk made the mod from the template `conversation` with the kind `merchant`.

## The files

| File | What it does |
| --- | --- |
| `records/character.rec.toml` | The character: his name, his looks and the place where he stands. |
| `records/conversation.rec.toml` | Everything that he and the player can say. |
| `records/shop.rec.toml` | The shop: its goods and its prices. |
| `override/{{BASE}}_shop.nss` | A script that a line of the conversation runs. It opens the shop. |

kjk compiles the `.nss` file when it loads the mod.

## What to change first

1. The goods in `records/shop.rec.toml`. `kjk mod find items "blaster pistol" --game {{GAME}}` finds the templates of the game's items.
2. The lines in `records/conversation.rec.toml`.
3. The character's name and looks in `records/character.rec.toml`.
4. The place. It is the second record in `records/character.rec.toml`.

The shop can also sell an item of the mod itself. `kjk mod new my-blaster --template item --kind pistol --game {{GAME}} --no-add` makes a second mod with such an item. Copy its folders `models` and `textures` and its file `records/item.rec.toml` into this mod, and write the item's template into `records/shop.rec.toml`. `kjk mod guide records shops` describes every field of a shop.

## See the result

This command runs the conversation without a window. The player asks for the goods, and the last picture shows the shop.

```sh
kjk mod try {{HERE}} --talk {{BASE}} --picks 1
```
