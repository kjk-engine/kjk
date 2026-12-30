# The kind `merchant` of the template `conversation`

The template `conversation` with `--kind merchant` makes a mod with a merchant who has a shop. The merchant's name is Daro Venn. He stands near the entrance of the South Apartments on Taris in KOTOR, and near the entrance of Dock Module 126 on Citadel Station in KOTOR II. His shop sells medpacs and buys what the player wants to sell.

## The files

| File | What it does |
| --- | --- |
| `records/character.rec.toml` | The character: his name, his looks and the place where he stands. |
| `records/conversation.rec.toml` | Everything that he and the player can say. |
| `records/shop.rec.toml` | The shop: its goods and its prices. |
| `override/my_mod_shop.nss` | A script that a line of the conversation runs. It opens the shop. |

kjk compiles the `.nss` file when it loads the mod.

## What to change first

1. The goods in `records/shop.rec.toml`. `kjk mod find items "blaster pistol" --game k1` finds the templates of the items of KOTOR, and `--game tsl` finds those of KOTOR II.
2. The lines in `records/conversation.rec.toml`.
3. The character's name and looks in `records/character.rec.toml`.
4. The place. It is the second record in `records/character.rec.toml`.

The shop can also sell an item of the mod itself. `kjk mod new my-blaster --template item --kind pistol --game k1 --no-add` makes a second mod with such an item. Copy its folders `models` and `textures` and its file `records/item.rec.toml` into the merchant's mod, and write the item's template into `records/shop.rec.toml`. `kjk mod guide records shops` describes every field of a shop.

## See the result

This command runs the conversation without a window. The player asks for the goods, and the last picture shows the shop.

```sh
kjk mod try . --talk my_mod --picks 1
```
